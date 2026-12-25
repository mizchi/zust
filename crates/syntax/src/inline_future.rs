//! Inline frames for straight-line private async functions. Use the ordinary
//! stackful lowering for control flow, captures and unnameable child types.
use crate::lexer::{self, SrcItem};
use crate::macro_spans::MacroSpans;
use crate::parse::{self, Bound, Expr, FnSig, GArg, ItemKind, Pat, Stmt, Ty};
use std::collections::HashMap;

fn simple(t: &Ty) -> Option<&str> {
    let Ty::Path(None, p) = t else { return None };
    let [s] = &p.segs[..] else { return None };
    (!p.global && s.args.is_empty()).then_some(&s.name)
}

fn variable(e: &Expr) -> Option<&str> {
    let Expr::Path(None, p) = e else { return None };
    let [s] = &p.segs[..] else { return None };
    (!p.global && s.args.is_empty()).then_some(&s.name)
}

fn awaited(e: &Expr) -> Option<&Expr> {
    if let Expr::Unary(op, e, _) = e
        && op == "await"
    {
        Some(e)
    } else {
        None
    }
}

fn repeated(e: &Expr) -> Option<(&str, usize)> {
    let call = |e| match awaited(e)? {
        Expr::Call(f, a) if a.is_empty() => variable(f),
        _ => None,
    };
    let (mut e, mut n, mut fun) = (e, 1, None);
    while let Expr::Binary(op, left, right, _) = e {
        let f = call(right)?;
        if op != "+" || n >= 16 || fun.is_some_and(|other| f != other) {
            return None;
        }
        n += 1;
        fun = Some(f);
        e = left;
    }
    let f = call(e)?;
    fun.is_none_or(|other| other == f).then_some((f, n))
}

fn integer(t: &Ty) -> Option<&str> {
    let name = simple(t)?;
    matches!(
        name,
        "u8" | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
    )
    .then_some(name)
}

const POLL: &str = "fn poll(self: core::pin::Pin<&mut Self>, cx: &mut core::task::Context<'_>) -> core::task::Poll<Self::Output>";
const POLL_CHILD: &str =
    "match core::pin::Pin::new_unchecked(me.child.assume_init_mut()).poll(cx) {
    core::task::Poll::Pending => return core::task::Poll::Pending,
    core::task::Poll::Ready(v) => v
}";

// The child is constructed only once we have a pinned frame. A pending poll
// retains both its address and the instruction to resume at. Clear the tag
// before dropping in place, including when the child's destructor panics.
fn series(name: &str, child: &str, make: &str, output: &str, count: usize) -> String {
    let frame = format!("__ZustFrame_{name}");
    let mut fields = String::new();
    let mut init = String::new();
    let mut poll = String::new();
    for stage in 1..=count {
        let value = if stage == 1 {
            "v".to_owned()
        } else {
            format!("me.sum{} + v", stage - 1)
        };
        let advance = if stage == count {
            format!("return core::task::Poll::Ready({value});")
        } else {
            fields.push_str(&format!(", sum{stage}: {output}"));
            init.push_str(&format!(", sum{stage}: 0"));
            format!(
                "me.sum{stage} = {value}; me.child.write({make}()); me.state = {};",
                stage + 1
            )
        };
        poll.push_str(&format!(
            "if me.state == {stage} {{
            let v = {POLL_CHILD};
            me.state = 255;
            me.child.assume_init_drop();
            {advance}
        }}"
        ));
    }
    format!(
        "fn {name}() -> {frame} {{ {frame} {{ state: 0, child: core::mem::MaybeUninit::uninit(){init} }} }}
    struct {frame} {{ state: u8, child: core::mem::MaybeUninit<{child}>{fields} }}
    impl Drop for {frame} {{
        fn drop(&mut self) {{
            if self.state > 0 && self.state != 255 {{ unsafe {{ self.child.assume_init_drop(); }} }}
        }}
    }}
    impl core::future::Future for {frame} {{
        type Output = {output};
        {POLL} {{ unsafe {{
            let me = self.get_unchecked_mut();
            if me.state == 0 {{ me.state = 255; me.child.write({make}()); me.state = 1; }}
            {poll}
            panic!(\"poll after completion\")
        }} }}
    }}"
    )
}

// Only name storage for locals whose initializer has an explicit, known
// result type. Other cases continue through the ordinary async lowering.
fn empty_call(e: &Expr) -> Option<&str> {
    let Expr::Call(f, args) = e else { return None };
    args.is_empty().then(|| variable(f))?
}

fn constructor(e: &Expr, known: &HashMap<String, String>) -> Option<(String, String)> {
    let Expr::Call(f, args) = e else { return None };
    let Expr::Path(None, p) = &**f else {
        return None;
    };
    if p.global || !args.is_empty() || p.segs.iter().any(|s| !s.args.is_empty()) {
        return None;
    }
    let path = parse::path_text(p);
    Some((known.get(&path)?.clone(), format!("{path}()")))
}

// A named aggregate can consume suspended locals directly. Only translate
// moves, including single-argument tuple constructors around a move.
fn resume_value(e: &Expr, names: &[&str], known: &HashMap<String, String>) -> Option<String> {
    if let Some(name) = variable(e) {
        return names.contains(&name).then(|| name.to_owned());
    }
    if let Some((_, call)) = constructor(e, known) {
        return Some(call);
    }
    if let Expr::Call(f, args) = e
        && let [arg] = args.as_slice()
    {
        return Some(format!(
            "{}({})",
            variable(f)?,
            resume_value(arg, names, known)?
        ));
    }
    let Expr::Struct(path, fields, None) = e else {
        return None;
    };
    if path.global || path.segs.len() != 1 || !path.segs[0].args.is_empty() {
        return None;
    }
    let mut text = format!("{} {{", parse::path_text(path));
    for (field, value) in fields {
        text.push_str(&format!("{field}: {},", resume_value(value, names, known)?));
    }
    Some(text + "}")
}

fn calls(stmts: &[Stmt], dest: Option<&str>) -> Option<String> {
    let mut code = String::new();
    for stmt in stmts {
        let Stmt::Expr(e, true) = stmt else {
            return None;
        };
        let f = empty_call(e)?;
        if Some(f) == dest || matches!(f, "cx" | "me") || f.starts_with("__zust") {
            return None;
        }
        code.push_str(&format!("{f}();"));
    }
    Some(code)
}

// A single suspension with straight-line initialization and a final
// assignment or return. No storage for a declaration without a value.
// Keep the child pinned. Only move the other locals after the child dies.
fn suspended_locals(
    name: &str,
    body: &[Stmt],
    out: &Ty,
    known: &HashMap<String, String>,
) -> Option<String> {
    let frame = format!("__ZustFrame_{name}");
    let output = if matches!(out, Ty::Tuple(ts) if ts.is_empty()) {
        "()"
    } else {
        simple(out)?
    };
    let at = body
        .iter()
        .position(|s| matches!(s, Stmt::Expr(e, true) if awaited(e).is_some()))?;
    if at == 0 {
        return None;
    }
    let Stmt::Expr(await_expr, _) = &body[at] else {
        return None;
    };
    let make = empty_call(awaited(await_expr)?)?;
    if matches!(make, "cx" | "me") { return None }
    let child = known.get(make)?;
    let mut dest = None;
    let mut locals = Vec::new();
    let mut names = Vec::new();
    for stmt in &body[..at] {
        let Stmt::Let(Pat::Ident(false, false, local, None), None, init, None, _) = stmt else {
            return None;
        };
        if names.contains(&local.as_str())
            || dest == Some(local.as_str())
            || local == make
            || matches!(local.as_str(), "me" | "cx")
            || local.starts_with("__zust")
        {
            return None;
        }
        if let Some(e) = init {
            let (ty, call) = constructor(e, known)?;
            names.push(local.as_str());
            locals.push((local, ty, call));
        } else if dest.replace(local.as_str()).is_some() {
            return None;
        }
    }
    let tail = &body[at + 1..];
    let (before, value, after) = if let Some(dest) = dest {
        if output != "()" {
            return None;
        }
        let i = tail
            .iter()
            .position(|s| matches!(s, Stmt::Expr(Expr::Assign(..), true)))?;
        let Stmt::Expr(Expr::Assign(lhs, rhs, _), _) = &tail[i] else {
            return None;
        };
        if variable(lhs)? != dest {
            return None;
        }
        (
            calls(&tail[..i], Some(dest))?,
            resume_value(rhs, &names, known)?,
            calls(&tail[i + 1..], Some(dest))?,
        )
    } else {
        let (Stmt::Expr(e, false), before) = tail.split_last()? else {
            return None;
        };
        (
            calls(before, None)?,
            resume_value(e, &names, known)?,
            String::new(),
        )
    };
    let mut fields = String::new();
    let mut init = String::new();
    let mut prepare = String::new();
    let mut save = String::new();
    let mut resume = String::new();
    let mut cleanup = String::new();
    // Without calls after assignment the state tag tracks the whole
    // transfer. Otherwise maintain individual initialization flags for
    // the values on either side of the transfer, including on unwind.
    for (i, (local, ty, call)) in locals.iter().enumerate() {
        prepare.push_str(&format!("let {local} = {call};"));
        if after.is_empty() {
            fields.push_str(&format!(", slot{i}: core::mem::MaybeUninit<{ty}>"));
            init.push_str(&format!(", slot{i}: core::mem::MaybeUninit::uninit()"));
            save.push_str(&format!("me.slot{i}.write({local});"));
            resume.push_str(&format!(
                "let {local} = unsafe {{ me.slot{i}.assume_init_read() }};"
            ));
            cleanup.insert_str(0, &format!("self.slot{i}.assume_init_drop();"));
        } else {
            fields.insert_str(0, &format!(", slot{i}: Option<{ty}>"));
            init.push_str(&format!(", slot{i}: None"));
            save.push_str(&format!("me.slot{i} = Some({local});"));
            resume.push_str(&format!("let {local} = me.slot{i}.take().unwrap();"));
        }
    }
    let mut guard = String::new();
    let finish = if !after.is_empty() {
        fields.push_str(", assigned: bool");
        init.push_str(", assigned: false");
        guard = format!("struct {frame}_Guard<'a, T> {{ live: &'a mut bool, value: core::mem::MaybeUninit<T> }}
            impl<'a, T> Drop for {frame}_Guard<'a, T> {{
                fn drop(&mut self) {{
                    if *self.live {{ *self.live = false; unsafe {{ self.value.assume_init_drop(); }} }}
                }}
            }}");
        format!("let __zust_value = {value};
            me.assigned = true;
            let __zust_guard = {frame}_Guard {{ live: &mut me.assigned, value: core::mem::MaybeUninit::new(__zust_value) }};
            {after} core::task::Poll::Ready(())")
    } else if dest.is_some() {
        format!("let __zust_value = {value}; core::task::Poll::Ready(())")
    } else {
        format!("core::task::Poll::Ready({value})")
    };
    Some(format!(
        "{guard}
        fn {name}() -> {frame} {{ {frame} {{ state: 0, child: core::mem::MaybeUninit::uninit(){init} }} }}
        struct {frame} {{ state: u8, child: core::mem::MaybeUninit<{child}>{fields} }}
        impl Drop for {frame} {{
            fn drop(&mut self) {{ unsafe {{
                if self.state == 1 {{ self.child.assume_init_drop(); }}
                if self.state == 1 || self.state == 2 {{ {cleanup} }}
            }} }}
        }}
        impl core::future::Future for {frame} {{
            type Output = {output};
            {POLL} {{
                let me = unsafe {{ self.get_unchecked_mut() }};
                if me.state == 0 {{
                    me.state = 255; {prepare}
                    me.child.write({make}()); {save} me.state = 1;
                }}
                if me.state != 1 {{ panic!(\"poll after completion\"); }}
                unsafe {{ {POLL_CHILD} }};
                me.state = 2;
                unsafe {{ me.child.assume_init_drop(); }}
                {resume}
                me.state = 255;
                {before} {finish}
            }}
        }}"
    ))
}

// Track a source binding across calls that can unwind. Once transferred
// to a record or await slot the guard no longer owns its value.
fn move_guard(guard: &str) -> String {
    format!(
        "struct {guard}<'a, T> {{ value: core::mem::MaybeUninit<T>, live: &'a mut bool }}
        impl<'a, T> {guard}<'a, T> {{
            fn take(&mut self) -> T {{ *self.live = false; unsafe {{ self.value.assume_init_read() }} }}
        }}
        impl<'a, T> Drop for {guard}<'a, T> {{
            fn drop(&mut self) {{ if *self.live {{ unsafe {{ self.value.assume_init_drop(); }} }} }}
        }}"
    )
}

// Straight-line construction followed by an await of the last binding.
// Every earlier binding must be moved exactly once into the record or
// awaited in declaration order. Reject borrows, shadowing and side exits.
fn moved_frame(name: &str, body: &[Stmt], known: &HashMap<String, String>) -> Option<String> {
    let at = body.iter().position(|s| !matches!(s, Stmt::Let(..)))?;
    let first = body
        .iter()
        .position(|s| matches!(s, Stmt::Expr(e, _) if awaited(e).is_some()))?;
    let before = calls(&body[at..first], None)?;
    let result = if matches!(body.last(), Some(Stmt::Expr(_, true))) {
        "_"
    } else {
        "()"
    };
    let mut awaits = Vec::new();
    for stmt in &body[first..] {
        let Stmt::Expr(e, _) = stmt else { return None };
        awaits.push(variable(awaited(e)?)?);
    }
    let mut bindings = Vec::new();
    let mut consumed = Vec::new();
    let mut aggregate = false;
    for (i, stmt) in body[..at].iter().enumerate() {
        let Stmt::Let(Pat::Ident(false, false, local, None), None, Some(e), None, _) = stmt else {
            return None;
        };
        if matches!(local.as_str(), "cx" | "me" | "self")
            || local.starts_with("__zust")
            || bindings.iter().any(|&(n, _, _)| n == local.as_str())
        {
            return None;
        }
        let (ty, make) = if let Expr::Struct(p, fields, None) = e {
            if i + 1 != at || p.global || p.segs.len() != 1 || !p.segs[0].args.is_empty() {
                return None;
            }
            aggregate = true;
            for (_, value) in fields {
                let source = match value {
                    Expr::Call(f, args) if variable(f) == Some("Some") && args.len() == 1 => {
                        &args[0]
                    }
                    e => e,
                };
                consumed.push(variable(source)?);
            }
            (parse::path_text(p), resume_value(e, &consumed, known)?)
        } else {
            constructor(e, known)?
        };
        bindings.push((local.as_str(), ty, make));
    }
    if bindings
        .iter()
        .map(|b| b.0)
        .ne(consumed.iter().chain(&awaits).copied())
        || bindings.last()?.0 != *awaits.last()?
    {
        return None;
    }
    let frame = format!("__ZustFrame_{name}");
    let (last, child, _) = bindings.last()?;
    let mut prepare = String::new();
    for (local, _, make) in &bindings {
        prepare.push_str(&format!("let {local} = {make};"));
    }
    if awaits.len() != 1 {
        return (aggregate && before.is_empty() && !consumed.is_empty())
            .then(|| successive_moves(name, &bindings, consumed.len(), result));
    }
    // A call can unwind between construction and moving the local into
    // the await slot. One flag tracks the initialized value in this case.
    let (field, init, guards, start) = if !before.is_empty() && !aggregate {
        let guard = format!("{frame}_Guard");
        (", live: bool", ", live: false", move_guard(&guard),
            format!("let mut __zust_g = {guard} {{ value: core::mem::MaybeUninit::new({last}), live: &mut me.live }};
                *__zust_g.live = true; {before} me.child.write(__zust_g.take());"))
    } else {
        (
            "",
            "",
            String::new(),
            format!("{before} me.child.write({last});"),
        )
    };
    Some(format!(
        "{guards}
        fn {name}() -> {frame} {{ {frame} {{ state: 0, child: core::mem::MaybeUninit::uninit(){init} }} }}
        struct {frame} {{ state: u8, child: core::mem::MaybeUninit<{child}>{field} }}
        impl Drop for {frame} {{
            fn drop(&mut self) {{ if self.state == 1 {{ unsafe {{ self.child.assume_init_drop(); }} }} }}
        }}
        impl core::future::Future for {frame} {{
            type Output = ();
            {POLL} {{
                let me = unsafe {{ self.get_unchecked_mut() }};
                if me.state == 0 {{
                    me.state = 255; {prepare} {start} me.state = 1;
                }}
                if me.state != 1 {{ panic!(\"poll after completion\"); }}
                let {result} = unsafe {{ {POLL_CHILD} }};
                me.state = 255;
                unsafe {{ me.child.assume_init_drop(); }}
                core::task::Poll::Ready(())
            }}
        }}"
    ))
}

// The early futures are all live together. Once they finish, the last
// local can move from its saved slot into the same storage they occupied.
// No child changes address between polls.
fn successive_moves(
    name: &str,
    bindings: &[(&str, String, String)],
    inputs: usize,
    output: &str,
) -> String {
    let frame = format!("__ZustFrame_{name}");
    let phase = format!("{frame}_Phase");
    let guard = format!("{frame}_Guard");
    let guards = move_guard(&guard);
    let last = bindings.len() - 1;
    let (result, ty, make) = &bindings[last];
    let mut fields = String::new();
    let mut init = String::new();
    let mut prepare = String::new();
    let mut args = String::new();
    let mut slots = String::new();
    let mut pattern = String::new();
    let mut poll = String::new();
    let mut active = String::new();
    let mut waiting = String::new();
    for (i, (local, ty, make)) in bindings.iter().enumerate() {
        fields.push_str(&format!(", live{i}: bool"));
        init.push_str(&format!(", live{i}: false"));
        if i < inputs {
            // Source locals have separate unwind edges until they move
            // into the record. Keep the drop flags across constructor calls.
            prepare.push_str(&format!(
                "let mut __zust_g{i} = {guard} {{ value: core::mem::MaybeUninit::new({make}), live: &mut me.live{i} }};
                *__zust_g{i}.live = true;"
            ));
            continue;
        }
        if i == last {
            break;
        }
        prepare.push_str(&format!("let {local} = {make};"));
        args.push_str(&format!("core::mem::MaybeUninit::new({local}),"));
        slots.push_str(&format!("core::mem::MaybeUninit<{ty}>,"));
        pattern.push_str(&format!("__zust_s{i},"));
        let child = POLL_CHILD.replace("me.child", &format!("__zust_s{i}"));
        poll.push_str(&format!(
            "if me.live{i} {{
                unsafe {{ {child} }};
                me.live{i} = false;
                unsafe {{ __zust_s{i}.assume_init_drop(); }}
            }}"
        ));
        active.push_str(&format!(
            "if self.live{i} {{ self.live{i} = false; __zust_s{i}.assume_init_drop(); }} else "
        ));
        waiting.insert_str(
            0,
            &format!("if self.live{i} {{ __zust_s{i}.assume_init_drop(); }}"),
        );
    }
    for (i, (local, _, _)) in bindings[..inputs].iter().enumerate() {
        prepare.push_str(&format!("let {local} = __zust_g{i}.take();"));
    }
    prepare.push_str(&format!(
        "let {result} = {make}; me.saved.write({result});
        me.phase = {phase}::Early({args});"
    ));
    for i in inputs..=last {
        prepare.push_str(&format!("me.live{i} = true;"));
    }
    let child = POLL_CHILD.replace("me.child", "__zust_child");
    format!(
        "{guards}
        fn {name}() -> {frame} {{ {frame} {{ phase: {phase}::Start, saved: core::mem::MaybeUninit::uninit(){init} }} }}
        enum {phase} {{ Start, Early({slots}), Last(core::mem::MaybeUninit<{ty}>), Done }}
        struct {frame} {{ phase: {phase}, saved: core::mem::MaybeUninit<{ty}>{fields} }}
        impl Drop for {frame} {{
            fn drop(&mut self) {{ unsafe {{
                if let {phase}::Early({pattern}) = &mut self.phase {{
                    {active} {{}}
                    if self.live{last} {{ self.saved.assume_init_drop(); }}
                    {waiting}
                }}
                if let {phase}::Last(__zust_child) = &mut self.phase {{
                    if self.live{last} {{ __zust_child.assume_init_drop(); }}
                }}
            }} }}
        }}
        impl core::future::Future for {frame} {{
            type Output = ();
            {POLL} {{
                let me = unsafe {{ self.get_unchecked_mut() }};
                if let {phase}::Start = &me.phase {{
                    me.phase = {phase}::Done; {prepare}
                }}
                if let {phase}::Early({pattern}) = &mut me.phase {{
                    {poll}
                    me.phase = {phase}::Last(core::mem::MaybeUninit::new(unsafe {{ me.saved.assume_init_read() }}));
                }}
                if let {phase}::Last(__zust_child) = &mut me.phase {{
                    if !me.live{last} {{ panic!(\"poll after completion\"); }}
                    let {output} = unsafe {{ {child} }};
                    me.live{last} = false;
                    unsafe {{ __zust_child.assume_init_drop(); }}
                    me.phase = {phase}::Done;
                    return core::task::Poll::Ready(());
                }}
                panic!(\"poll after completion\")
            }}
        }}"
    )
}

fn frame(sig: &FnSig, body: &[Stmt], known: &HashMap<String, String>) -> Option<String> {
    let name = &sig.name;
    let frame = format!("__ZustFrame_{name}");
    let Ty::Path(None, ret) = sig.ret.as_ref()? else {
        return None;
    };
    let [GArg::Ty(out)] = &ret.segs.last()?.args[..] else {
        return None;
    };
    if sig.params.is_empty() && body.is_empty() && matches!(out, Ty::Tuple(ts) if ts.is_empty()) {
        return Some(format!(
            "fn {name}() -> {frame} {{ {frame}(false) }}
            struct {frame}(bool);
            impl core::future::Future for {frame} {{
                type Output = ();
                {POLL} {{
                    let me = unsafe {{ self.get_unchecked_mut() }};
                    if me.0 {{ panic!(\"poll after completion\"); }}
                    me.0 = true;
                    core::task::Poll::Ready(())
                }}
            }}"
        ));
    }
    if sig.params.is_empty() && matches!(body.first(), Some(Stmt::Let(..))) {
        if matches!(out, Ty::Tuple(ts) if ts.is_empty())
            && let Some(code) = moved_frame(name, body, known)
        {
            return Some(code);
        }
        return suspended_locals(name, body, out, known);
    }
    if let ([], [Stmt::Expr(e, false)]) = (&sig.params[..], body)
        && let Some((make, count)) = repeated(e)
        && let Some(child) = known.get(make)
    {
        return Some(series(name, child, make, integer(out)?, count));
    }
    if !matches!(out, Ty::Tuple(ts) if ts.is_empty()) {
        return None;
    }
    let [(Pat::Ident(false, false, arg, None), t)] = &sig.params[..] else {
        return None;
    };
    if body.is_empty()
        && let Ty::Array(el, n) = t
        && let Expr::Lit(n, _) = &**n
    {
        let ty = format!("[{}; {n}]", integer(el)?);
        return Some(format!(
            "fn {name}({arg}: {ty}) -> {frame} {{ {frame}(Some({arg})) }}
        struct {frame}(Option<{ty}>);
        impl core::future::Future for {frame} {{
            type Output = ();
            {POLL} {{
                let me = unsafe {{ self.get_unchecked_mut() }};
                me.0.take().unwrap();
                core::task::Poll::Ready(())
            }}
        }}"
        ));
    }
    let [Stmt::Expr(e, _)] = body else {
        return None;
    };
    let Ty::Impl(bounds) = t else { return None };
    let [Bound::Trait(false, path)] = &bounds[..] else {
        return None;
    };
    let last = path.segs.last()?;
    if last.name != "Future"
        || variable(awaited(e)?)? != arg
        || !matches!(&last.args[..], [GArg::Bind(a, Ty::Tuple(ts))] if a=="Output" && ts.is_empty())
    {
        return None;
    }
    let bound = parse::path_text(path);
    if !matches!(
        bound.split('<').next()?.trim(),
        "Future" | "core::future::Future" | "std::future::Future"
    ) {
        return None;
    }
    Some(format!(
        "fn {name}<F: {bound}>({arg}: F) -> {frame}<F> {{
        {frame} {{ input: Some({arg}), child: core::mem::MaybeUninit::uninit(), active: false }}
    }}
    struct {frame}<F> {{ input: Option<F>, child: core::mem::MaybeUninit<F>, active: bool }}
    impl<F> Drop for {frame}<F> {{
        fn drop(&mut self) {{ if self.active {{ unsafe {{ self.child.assume_init_drop(); }} }} }}
    }}
    impl<F: {bound}> core::future::Future for {frame}<F> {{
        type Output = ();
        {POLL} {{ unsafe {{
            let me = self.get_unchecked_mut();
            if !me.active {{ me.child.write(me.input.take().unwrap()); me.active = true; }}
            let result = {POLL_CHILD};
            me.active = false;
            me.child.assume_init_drop();
            core::task::Poll::Ready(result)
        }} }}
    }}"
    ))
}

pub(crate) fn lower(
    src: &str,
    items: &[SrcItem],
    spans: Option<&mut MacroSpans>,
) -> Option<String> {
    if !src.contains(".await")
        || src.contains("__ZustFrame_")
        || src.contains("#![no_std]")
        || src.contains("#![no_implicit_prelude]")
    {
        return None;
    }
    // A named child is required for inline storage. Only use definitions
    // already processed, so a recursive cycle cannot grow the frame.
    let mut known = HashMap::new();
    let mut edits = Vec::new();
    let mut replaced = String::new();
    let mut at = 0;
    for it in items {
        if let lexer::ItemKind::ImplMember(h) = it.kind {
            if !src[it.start..it.end].split('{').next()?.contains("Self") { continue }
            let header = &items[h as usize];
            let Some(ty) = src[header.start..header.end]
                .strip_prefix("impl ")
                .and_then(|s| s.trim_end().strip_suffix('{'))
                .map(str::trim)
            else {
                continue;
            };
            if ty.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && let Ok(file) = parse::parse_file(&src[it.start..it.end])
                && let [item] = &file.items[..]
                && let ItemKind::Fn(sig, _) = &item.kind
                && sig.quals.is_empty()
                && sig.params.is_empty()
                && sig.generics.params.is_empty()
                && sig.ret.as_ref().and_then(simple) == Some("Self")
            {
                known.insert(format!("{ty}::{}", sig.name), ty.to_owned());
            }
            continue;
        }
        if it.kind != lexer::ItemKind::Normal {
            continue;
        }
        let text = &src[it.start..it.end];
        if !text.starts_with("async fn ")
            && !(text.starts_with("fn ") && text.split('{').next()?.contains("->"))
        {
            continue;
        }
        let Ok(file) = parse::parse_file(text) else {
            continue;
        };
        let [item] = &file.items[..] else { continue };
        let ItemKind::Fn(sig, Some(block)) = &item.kind else {
            continue;
        };
        if !sig.generics.params.is_empty() || !sig.generics.preds.is_empty() {
            continue;
        }
        if sig.quals.is_empty()
            && sig.params.is_empty()
            && let Some(t) = sig.ret.as_ref().and_then(simple)
        {
            known.insert(sig.name.clone(), t.to_owned());
            continue;
        }
        if !matches!(&sig.quals[..], [q] if q=="async") || sig.name == "main" {
            continue;
        }
        let [Stmt::Expr(Expr::Call(_, args), false)] = &block.stmts[..] else {
            continue;
        };
        let [Expr::Closure(_, _, _, e, _)] = &args[..] else {
            continue;
        };
        let Expr::Block(_, _, b) = &**e else { continue };
        let Some(mut code) = frame(sig, parse::async_fn_inner(b), &known) else {
            continue;
        };
        known.insert(sig.name.clone(), format!("__ZustFrame_{}", sig.name));
        code = code.replace('\n', " ");
        code.extend(text.matches('\n').map(|_| '\n'));
        replaced.push_str(&src[at..it.start]);
        replaced.push_str(&code);
        edits.push((it.start, it.end, code.len()));
        at = it.end;
    }
    if edits.is_empty() {
        return None;
    }
    replaced.push_str(&src[at..]);
    if let Some(spans) = spans {
        spans.rewrite(edits.iter().copied());
    }
    lexer::note_rewrite(src.as_bytes(), replaced.as_bytes(), &edits);
    Some(replaced)
}
