//! Closure analysis (what src/closure.rs does), done on our own syntax tree (src/parse.rs).
//! The first step of the port off syn: closures in a body (preorder, in macro arguments too), free variables,
//! and whether a capture is used by value. tests/ast_closure.rs checks that the results match the syn version.
//! It depends on no external crate, so zustc itself can compile it.

use crate::macro_spans::MacroSpans;
use crate::parse::{Block, Expr, MacroArguments, Pat, Path, Pos, Stmt, TokKind, Ty, parse_expr_at_with_macro_spans, pos_at, tokenize};

/// Reads a macro's arguments (the text `( a , b )`) as `,`-separated expressions. None if they do not parse
pub fn macro_args(g: &str) -> Option<Vec<Expr>> {
    macro_args_at(g, Pos::default())
}

/// As macro_args, for macro path; a standard formatting macro's named arguments (`format!("{w}", w = x)`) given as
/// their values (x), not as assignments to the name
pub fn macro_value_args(path: &Path, g: &str) -> Option<Vec<Expr>> {
    let mut es = macro_args(g)?;
    if let Some(start) = format_string_at(path) {
        for x in es.iter_mut().skip(start + 1) {
            if let Some((_, v)) = format_named_arg(x) {
                *x = v.clone();
            }
        }
    }
    Some(es)
}

/// As macro_args; base is the source position of g (its opening bracket), so expressions get source positions
pub fn macro_args_at(g: &str, base: Pos) -> Option<Vec<Expr>> {
    macro_args_with_spans(g, base, None)
}

pub fn macro_args_in(g: &MacroArguments, base: Pos) -> Option<Vec<Expr>> {
    macro_args_with_spans(g, base, g.spans.as_deref())
}

fn macro_args_with_spans(g: &str, base: Pos, spans: Option<&MacroSpans>) -> Option<Vec<Expr>> {
    let inner = strip_delims(g)?;
    // (inner starts after g's first character (the opening bracket))
    let ioff = g.find(inner).unwrap_or(1);
    let mut out = Vec::new();
    if inner.trim().is_empty() {
        return Some(out);
    }
    // (split at `,`, then parse as expressions: a `,` inside brackets does not split)
    let parts = split_top_commas_at(inner)?;
    let mut i = 0;
    while i < parts.len() {
        let (off, part) = &parts[i];
        i += 1;
        if part.trim().is_empty() {
            continue;
        }
        let offset = ioff + off;
        let start = pos_at(g, offset, base);
        match parse_expr_at_with_macro_spans(part, start, spans.map(|s| (s, offset))) {
            Ok(e) => out.push(e),
            // (a `,` inside `<..>` (`f::<A, B>()`): join the parts that follow until they read as one expression)
            Err(_) => {
                let mut joined = part.clone();
                let mut got = None;
                while i < parts.len() {
                    joined.push(',');
                    joined.push_str(&parts[i].1);
                    i += 1;
                    if let Ok(e) = parse_expr_at_with_macro_spans(&joined, start, spans.map(|s| (s, offset))) {
                        got = Some(e);
                        break;
                    }
                }
                out.push(got?);
            }
        }
    }
    Some(out)
}

/// The arguments after the first n, as `(..)`: an argument does not end at a `,` inside `<..>`
/// (`assert!(S::<A, B>::ok(n), "{}", n)`), as macro_args joins it
pub fn macro_tail_after(g: &MacroArguments, n: usize, base: Pos) -> Option<(MacroArguments, Pos)> {
    let inner = strip_delims(g)?;
    let offset = g.find(inner)?;
    let parts = split_top_commas_at(inner)?;
    let mut start = 0;
    for _ in 0..n {
        let first = parts.get(start)?.0;
        let end = (start..parts.len().saturating_sub(1))
            .find(|&k| crate::parse::parse_expr(&inner[first..parts[k].0 + parts[k].1.len()]).is_ok())
            .unwrap_or(start);
        start = end + 1;
    }
    let rest = parts.get(start)?.0;
    // Replace the preceding comma with the opening delimiter. Reparsed
    // closures must retain the positions used when registering their bodies.
    let at = pos_at(g, offset + rest - 1, base);
    Some((g.rewrap(offset + rest, offset + inner.len(), "(", ")"), at))
}

fn strip_delims(g: &str) -> Option<&str> {
    let t = g.trim();
    let first = t.chars().next()?;
    let last = t.chars().last()?;
    if !matches!(first, '(' | '[' | '{') || !matches!(last, ')' | ']' | '}') || t.len() < 2 {
        return None;
    }
    Some(&t[1..t.len() - 1])
}

/// As split_top_commas, also returning each part's byte offset in s
fn split_top_commas_at(s: &str) -> Option<Vec<(usize, String)>> {
    let toks = tokenize(s).ok()?;
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0usize;
    for t in &toks {
        match t.kind {
            TokKind::Open => depth += 1,
            TokKind::Close => depth -= 1,
            TokKind::Punct if depth == 0 && t.text == "," => {
                parts.push((start, s[start..t.lo as usize].to_string()));
                start = t.lo as usize + 1;
            }
            _ => {}
        }
    }
    parts.push((start, s[start..].to_string()));
    Some(parts)
}

/// Splits at top-level `,` (by tokens: a `,` inside a string or char does not count)
fn split_top_commas(s: &str) -> Option<Vec<String>> {
    let toks = tokenize(s).ok()?;
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0usize;
    for t in &toks {
        match t.kind {
            TokKind::Open => depth += 1,
            TokKind::Close => depth -= 1,
            TokKind::Punct if depth == 0 && t.text == "," => {
                parts.push(s[start..t.lo as usize].to_string());
                start = t.lo as usize + 1;
            }
            _ => {}
        }
    }
    parts.push(s[start..].to_string());
    Some(parts)
}

/// The macro arguments that contain closures (only when a `|` token is present). `vec![x; n]` too
pub fn macro_exprs(g: &str) -> Vec<Expr> {
    macro_exprs_at(g, Pos::default())
}

/// As macro_exprs. base is g's position in the source
pub fn macro_exprs_at(g: &str, base: Pos) -> Vec<Expr> {
    macro_exprs_with_spans(g, base, None)
}

pub fn macro_exprs_in(g: &MacroArguments, base: Pos) -> Vec<Expr> {
    macro_exprs_with_spans(g, base, g.spans.as_deref())
}

fn macro_exprs_with_spans(g: &str, base: Pos, spans: Option<&MacroSpans>) -> Vec<Expr> {
    // Both closure forms have a literal introducer, so most macros need no token scan here.
    if !g.contains('|') && !g.contains("async") {
        return Vec::new();
    }
    let Ok(toks) = tokenize(g) else { return Vec::new() };
    // (an `async { .. }` block is a closure too, `__exr_async(|| ..)`: see parse's async_expr)
    if !toks.iter().any(|t| (t.kind == TokKind::Punct && t.text == "|") || (t.kind == TokKind::Ident && t.text == "async")) {
        return Vec::new();
    }
    if let Some(es) = macro_args_with_spans(g, base, spans) {
        return es;
    }
    // (`matches!(e, PAT if guard)`: the closures in the expression and the guard)
    if let Some((e, _, guard)) = matches_parts_with_spans(g, base, spans) {
        let mut out = vec![e];
        out.extend(guard);
        return out;
    }
    // (`vec![x; n]`: parsed as an array expression, at the original position)
    vec_body_with_spans(g, base, spans).into_iter().collect()
}

/// (e, PAT, guard) of `matches!(e, PAT if guard)`: one reading for type inference and codegen (same positions)
pub fn matches_parts(g: &str, base: Pos) -> Option<(Expr, Pat, Option<Expr>)> {
    matches_parts_with_spans(g, base, None)
}

pub fn matches_parts_in(g: &MacroArguments, base: Pos) -> Option<(Expr, Pat, Option<Expr>)> {
    matches_parts_with_spans(g, base, g.spans.as_deref())
}

fn matches_parts_with_spans(g: &str, base: Pos, spans: Option<&MacroSpans>) -> Option<(Expr, Pat, Option<Expr>)> {
    let inner = strip_delims(g)?;
    let ioff = g.find(inner).unwrap_or(1);
    let parts = split_top_commas_at(inner)?;
    if parts.len() < 2 {
        return None;
    }
    let first = ioff + parts[0].0;
    let e = parse_expr_at_with_macro_spans(&parts[0].1, pos_at(g, first, base), spans.map(|s| (s, first))).ok()?;
    let roff = parts[1].0;
    let offset = ioff + roff;
    let (p, guard) = crate::parse::parse_pat_guard_at_with_spans(&inner[roff..], pos_at(g, offset, base), spans.map(|s| (s, offset)))?;
    Some((e, p, guard))
}

/// `ready!(e)` (std::task): `match e { Poll::Ready(t) => t, Poll::Pending => return Poll::Pending }`, the argument at
/// its own positions and the arms at the argument's start. None if the arguments are not one expression
pub fn ready_match_in(g: &MacroArguments, base: Pos) -> Option<Expr> {
    // (std's takes `$e:expr` alone: no trailing comma)
    let inner = strip_delims(g)?;
    let mut args = macro_args_in(g, base)?;
    if args.len() != 1 || inner.trim_end().ends_with(',') {
        return None;
    }
    let x = args.pop()?;
    let at = pos_at(g, g.find(inner).unwrap_or(1), base);
    let arms = "match () { ::core::task::Poll::Ready(__exr_ready) => __exr_ready, ::core::task::Poll::Pending => return ::core::task::Poll::Pending }";
    match crate::parse::parse_expr_at(arms, at).ok()? {
        Expr::Match(_, arms) => Some(Expr::Match(Box::new(x), arms)),
        _ => None,
    }
}

/// A vec! argument list or repetition as an array expression, at the original positions.
pub fn vec_body_at(g: &str, base: Pos) -> Option<Expr> {
    vec_body_with_spans(g, base, None)
}

pub fn vec_body_in(g: &MacroArguments, base: Pos) -> Option<Expr> {
    vec_body_with_spans(g, base, g.spans.as_deref())
}

fn vec_body_with_spans(g: &str, base: Pos, spans: Option<&MacroSpans>) -> Option<Expr> {
    let inner = strip_delims(g)?;
    let offset = g.len() - g.trim_start().len();
    parse_expr_at_with_macro_spans(&format!("[{inner}]"), base, spans.map(|s| (s, offset))).ok()
}

/// The element and count of a `vec![x; n]` repetition.
pub fn vec_repeat_parts(g: &str, base: Pos) -> Option<(Expr, Expr)> {
    match vec_body_at(g, base)? {
        Expr::Repeat(x, n) => Some((*x, *n)),
        _ => None,
    }
}

/// Passes the child expressions to f in order (inside blocks and statements too, but not into items)
fn each_child(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    match e {
        Expr::Lit(_, _) | Expr::Path(..) | Expr::Continue(..) => {}
        Expr::Unary(_, x, _) | Expr::Try(x) | Expr::Paren(x) | Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::Field(x, _, _) | Expr::Cast(x, _) => f(x),
        Expr::Binary(_, l, r, _) | Expr::Assign(l, r, _) | Expr::AssignOp(_, l, r, _) | Expr::Index(l, r, _) | Expr::Repeat(l, r) => {
            f(l);
            f(r);
        }
        Expr::Call(x, a) => {
            f(x);
            for y in a {
                f(y);
            }
        }
        Expr::MethodCall(x, _, _, a, _) => {
            f(x);
            for y in a {
                f(y);
            }
        }
        Expr::Range(a, b, _) => {
            if let Some(a) = a {
                f(a);
            }
            if let Some(b) = b {
                f(b);
            }
        }
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => block_exprs(b, f),
        Expr::If(c, t, e) => {
            f(c);
            block_exprs(t, f);
            if let Some(e) = e {
                f(e);
            }
        }
        Expr::Let(_, x) => f(x),
        Expr::Match(x, arms) => {
            f(x);
            for a in arms {
                if let Some(g) = &a.guard {
                    f(g);
                }
                f(&a.body);
            }
        }
        Expr::While(_, c, b) => {
            f(c);
            block_exprs(b, f);
        }
        Expr::For(_, _, x, b) => {
            f(x);
            block_exprs(b, f);
        }
        Expr::Break(_, v, _) | Expr::Return(v, _) => {
            if let Some(v) = v {
                f(v);
            }
        }
        Expr::Closure(_, _, _, b, _) => f(b),
        Expr::Tuple(v) | Expr::Array(v) => {
            for y in v {
                f(y);
            }
        }
        Expr::Struct(_, fs, base) => {
            for x in fs {
                f(&x.1);
            }
            if let Some(b) = base {
                f(b);
            }
        }
        Expr::Macro(..) | Expr::StructRest(_) => {}
    }
}

/// Visit a block's expressions in the same order as the children of Expr::Block.
pub fn block_exprs(b: &Block, f: &mut dyn FnMut(&Expr)) {
    for s in &b.stmts {
        match s {
            Stmt::Let(_, _, init, els, ..) => {
                if let Some(e) = init {
                    f(e);
                }
                if let Some(b) = els {
                    block_exprs(b, f);
                }
            }
            Stmt::Expr(e, _) => f(e),
            Stmt::Item(_) => {}
        }
    }
}

/// The closure expressions in a body (in preorder, macro arguments included)
pub fn closures_of(b: &Block) -> Vec<Expr> {
    let mut out = Vec::new();
    block_exprs(b, &mut |e| collect_closures(e, &mut out));
    out
}

fn collect_closures(e: &Expr, out: &mut Vec<Expr>) {
    if let Expr::Closure(..) = e {
        out.push(e.clone());
    }
    if let Expr::Macro(_, g, sp) = e {
        for x in macro_exprs_in(g, sp.at) {
            collect_closures(&x, out);
        }
        return;
    }
    each_child(e, &mut |c| collect_closures(c, out));
}

/// In closures_of's order, whether each closure is written inside `unsafe { }` (its body is an unsafe context:
/// the others are checked for E0133)
pub fn closures_in_unsafe(b: &Block) -> Vec<bool> {
    let mut out = Vec::new();
    block_exprs(b, &mut |e| collect_in_unsafe(e, false, &mut out));
    out
}

fn collect_in_unsafe(e: &Expr, u: bool, out: &mut Vec<bool>) {
    if let Expr::Closure(..) = e {
        out.push(u);
    }
    if let Expr::Macro(_, g, sp) = e {
        for x in macro_exprs_in(g, sp.at) {
            collect_in_unsafe(&x, u, out);
        }
        return;
    }
    let u = u || matches!(e, Expr::Block(_, true, _));
    each_child(e, &mut |c| collect_in_unsafe(c, u, out));
}

/// The key a closure is looked up by through its expression's shape (the shape hash)
pub fn closure_key(e: &Expr) -> String {
    format!("#{:x}", expr_hash(e))
}

/// Each closure's place, in closures_of's order: one in the body has its address (Some); one in macro arguments
/// (reparsed, so with no fixed address) has None and the expression's Debug string
pub fn closure_slots(b: &Block) -> Vec<(Option<usize>, String)> {
    let mut out = Vec::new();
    block_exprs(b, &mut |e| collect_slots(e, &mut out));
    out
}

fn collect_slots(e: &Expr, out: &mut Vec<(Option<usize>, String)>) {
    if let Expr::Closure(..) = e {
        out.push((Some(e as *const Expr as usize), closure_key(e)));
    }
    if let Expr::Macro(_, g, sp) = e {
        let mut v = Vec::new();
        for x in macro_exprs_in(g, sp.at) {
            collect_closures(&x, &mut v);
        }
        for c in v {
            out.push((None, closure_key(&c)));
        }
        return;
    }
    each_child(e, &mut |c| collect_slots(c, out));
}

/// The names a pattern binds (a bare name starting with an uppercase letter is a path pattern)
pub fn pat_idents(p: &Pat, out: &mut Vec<String>) {
    pat_idents_in(p, false, out)
}

/// The names an irrefutable pattern (a `let` without `else`, a closure's parameter, a `for` pattern) binds: there a
/// bare uppercase name is a binding too (`let (FromA, _) = ..`), as a unit struct or const there is rare
fn irrefutable_pat_idents(p: &Pat, out: &mut Vec<String>) {
    pat_idents_in(p, true, out)
}

fn pat_idents_in(p: &Pat, upper: bool, out: &mut Vec<String>) {
    let pat_idents = |p: &Pat, out: &mut Vec<String>| pat_idents_in(p, upper, out);
    match p {
        Pat::Ident(r, m, n, sub) => {
            let path_like = !upper && n.starts_with(|c: char| c.is_ascii_uppercase()) && sub.is_none() && !*r && !*m;
            if !path_like {
                out.push(n.clone());
            }
            if let Some(s) = sub {
                pat_idents(s, out);
            }
        }
        Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Or(v, _) | Pat::Slice(v) => {
            for x in v {
                pat_idents(x, out);
            }
        }
        Pat::Struct(_, fs, _) => {
            for f in fs {
                pat_idents(&f.1, out);
            }
        }
        Pat::Ref(_, x) => pat_idents(x, out),
        _ => {}
    }
}

/// The names written directly in a format string's `{name}` / `{name:?}`
pub fn fmt_inline_names(f: &str) -> Vec<String> {
    let b = f.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{' {
            if b.get(i + 1) == Some(&b'{') {
                i += 2;
                continue;
            }
            let st = i + 1;
            let mut j = st;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            if j > st && !b[st].is_ascii_digit() && matches!(b.get(j), Some(b'}') | Some(b':')) {
                out.push(crate::parse::fmt_capture_ident(&f[st..j]).into_owned());
            }
            if b.get(j) == Some(&b':') {
                j += 1;
                while j < b.len() && b[j] != b'}' {
                    if !b[j].is_ascii_alphabetic() && b[j] != b'_' {
                        j += 1;
                        continue;
                    }
                    let start = j;
                    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                        j += 1;
                    }
                    if b.get(j) == Some(&b'$') {
                        out.push(crate::parse::fmt_capture_ident(&f[start..j]).into_owned());
                        j += 1;
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// A named format argument supplies a value without referring to a binding by its label.
fn format_named_arg(arg: &Expr) -> Option<(&str, &Expr)> {
    let Expr::Assign(left, value, _) = arg else { return None };
    let Expr::Path(None, path) = &**left else { return None };
    let [segment] = path.segs.as_slice() else { return None };
    if path.global || !segment.args.is_empty() {
        return None;
    }
    Some((segment.name.strip_prefix("r#").unwrap_or(&segment.name), value))
}

/// The contents of a string literal (`"..."` / `r#"..."#`; escapes left as they are)
fn str_lit_body(t: &str) -> Option<&str> {
    let t = t.strip_prefix('r').unwrap_or(t);
    let t = t.trim_matches('#');
    t.strip_prefix('"')?.strip_suffix('"')
}

pub(crate) struct ClosureCaptures {
    pub(crate) vars: Vec<String>,
    /// Captured names that still refer to a parameter of the enclosing function.
    pub(crate) fn_params: Vec<bool>,
    pub(crate) fake_reads: Vec<String>,
}

type CapturesByPosition = crate::fxhash::FxMap<Pos, ClosureCaptures>;

/// The local bindings used by each closure, limited to its enclosing lexical scopes.
pub(crate) fn local_closure_captures(body: &Block, params: Vec<String>) -> CapturesByPosition {
    let mut captures = CapturesByPosition::default();
    let mut walk = Free::new(params, false);
    walk.captures = Some(&mut captures);
    walk.block(body);
    captures
}

struct Free<'a> {
    scopes: Vec<Vec<String>>,
    out: Vec<String>,
    /// Where each name of `out` is first used
    at: Vec<Pos>,
    /// Count `let _ = s;` as a use of s (fake_reads)
    keep_wild: bool,
    /// When set, record captures at closure expressions instead of collecting free variables of this body.
    captures: Option<&'a mut CapturesByPosition>,
    let_value_paths: Option<&'a dyn Fn(&str) -> bool>,
}

impl Free<'_> {
    fn new(params: Vec<String>, keep_wild: bool) -> Self {
        Self { scopes: vec![params], out: Vec::new(), at: Vec::new(), keep_wild, captures: None, let_value_paths: None }
    }

    fn bound(&self, n: &str) -> bool {
        self.scopes.iter().any(|s| s.iter().any(|x| x == n))
    }
    fn bind(&mut self, p: &Pat) {
        let mut v = vec![];
        pat_idents(p, &mut v);
        self.scopes.last_mut().unwrap().extend(v);
    }
    fn bind_irrefutable(&mut self, p: &Pat) {
        let mut v = vec![];
        irrefutable_pat_idents(p, &mut v);
        self.scopes.last_mut().unwrap().extend(v);
    }
    fn name(&mut self, n: &str, at: Pos) {
        // (`_` as an expression is an inference hole (syn's Expr::Infer), not a variable)
        if self.captures.is_none() && n != "_" && !self.bound(n) && !self.out.iter().any(|x| x == n) {
            self.out.push(n.to_string());
            self.at.push(at);
        }
    }
    fn block(&mut self, b: &Block) {
        self.scopes.push(vec![]);
        for s in &b.stmts {
            match s {
                // (`let _ = s;` / `let _ = s.f;` reads no value: a closure does not capture s for it (edition 2021's
                // captures), so a `move` closure leaves s usable after it)
                Stmt::Let(Pat::Wild, None, Some(e), None, ..) if !self.keep_wild && wild_fake_reads() && wild_read_only(e) => {}
                Stmt::Let(p, _, init, els, ..) => {
                    if let Some(e) = init {
                        self.expr(e);
                    }
                    if let Some(b) = els {
                        self.block(b);
                    }
                    if let Some(is_value_path) = self.let_value_paths {
                        pattern_binding_names(p, is_value_path, self.scopes.last_mut().unwrap());
                    } else if els.is_some() {
                        self.bind(p);
                    } else {
                        self.bind_irrefutable(p);
                    }
                }
                Stmt::Expr(e, _) => self.expr(e),
                Stmt::Item(_) => {}
            }
        }
        self.scopes.pop();
    }
    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Path(None, p) => {
                if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() {
                    let n = p.segs[0].name.clone();
                    self.name(&n, p.pos);
                }
            }
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => self.block(b),
            Expr::Closure(_, ps, _, body, pos) => {
                if self.captures.is_some() {
                    let local = |names: Vec<String>| names.into_iter().filter(|n| self.bound(n)).collect();
                    let vars: Vec<_> = local(free_vars(e));
                    let fn_params = vars.iter().map(|n| {
                        self.scopes.iter().rposition(|scope| scope.contains(n)) == Some(0)
                    }).collect();
                    let capture = ClosureCaptures { vars, fn_params, fake_reads: local(fake_reads(e)) };
                    self.captures.as_deref_mut().unwrap().insert(*pos, capture);
                }
                self.scopes.push(vec![]);
                for (p, _) in ps {
                    self.bind_irrefutable(p);
                }
                self.expr(body);
                self.scopes.pop();
            }
            Expr::For(_, p, x, b) => {
                self.expr(x);
                self.scopes.push(vec![]);
                self.bind_irrefutable(p);
                self.block(b);
                self.scopes.pop();
            }
            Expr::Match(x, arms) => {
                self.expr(x);
                for a in arms {
                    self.scopes.push(vec![]);
                    self.bind(&a.pat);
                    if let Some(g) = &a.guard {
                        self.expr(g);
                    }
                    self.expr(&a.body);
                    self.scopes.pop();
                }
            }
            Expr::Let(p, x) => {
                self.expr(x);
                self.bind(p);
            }
            Expr::If(c, t, els) => {
                self.scopes.push(vec![]);
                self.expr(c);
                self.block(t);
                self.scopes.pop();
                if let Some(e) = els {
                    self.expr(e);
                }
            }
            Expr::While(_, c, b) => {
                self.scopes.push(vec![]);
                self.expr(c);
                self.block(b);
                self.scopes.pop();
            }
            Expr::Macro(mp, g, sp) if self.captures.is_some() => {
                // Use the same macro argument expressions as closures_of. A matches! guard has its own bindings.
                if mp.segs.last().is_some_and(|s| s.name == "matches") {
                    if let Some((arg, pat, Some(guard))) = matches_parts_in(g, sp.at) {
                        self.expr(&arg);
                        self.scopes.push(vec![]);
                        self.bind(&pat);
                        self.expr(&guard);
                        self.scopes.pop();
                        return;
                    }
                }
                for arg in macro_exprs_in(g, sp.at) {
                    self.expr(&arg);
                }
            }
            Expr::Macro(mp, g, sp) if mp.segs.last().is_some_and(|s| s.name == "matches") => {
                // `matches!(e, pat if guard)`: walk e and guard (the pattern binds only within the guard), with positions
                // from the macro arguments' position (matches_parts: read as type inference reads it)
                let Some((e, pat, guard)) = matches_parts_in(g, sp.at) else { return };
                self.expr(&e);
                if let Some(gd) = guard {
                    self.scopes.push(vec![]);
                    self.bind(&pat);
                    self.expr(&gd);
                    self.scopes.pop();
                }
            }
            // (`stringify!(self)`: its tokens are text, no use of a variable)
            Expr::Macro(mp, ..) if mp.segs.last().is_some_and(|s| s.name == "stringify") => {}
            Expr::Macro(path, g, sp) => {
                let args = macro_args_in(g, sp.at);
                // (`vec![x; n]`: its arguments are not a comma list. Read as the array `[x; n]`, so a closure's
                // `vec![0; self.n]` captures self)
                if args.is_none() && path.segs.last().is_some_and(|s| s.name == "vec") {
                    if let Some(body) = vec_body_in(g, sp.at) {
                        self.expr(&body);
                    }
                }
                if let Some(es) = args {
                    let format_start = format_string_at(path);
                    for (idx, x) in es.iter().enumerate() {
                        let explicit = format_start.is_some_and(|start| idx > start);
                        self.expr(if explicit { format_named_arg(x).map_or(x, |(_, value)| value) } else { x });
                    }
                    if let Some(start) = format_start {
                        if let Some(Expr::Lit(t, at)) = es.get(start) {
                            if let Some(body) = str_lit_body(t) {
                                for n in fmt_inline_names(body) {
                                    let key = n.strip_prefix("r#").unwrap_or(&n);
                                    if !es[start + 1..].iter().any(|arg| {
                                        format_named_arg(arg).is_some_and(|(name, _)| name == key)
                                    }) {
                                        self.name(&n, *at);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                let mut kids: Vec<Expr> = Vec::new();
                each_child(e, &mut |c| kids.push(c.clone()));
                for k in &kids {
                    self.expr(k);
                }
            }
        }
    }
}

thread_local! {
    /// Edition 2021 and later: `let _ = place;` in a closure captures nothing (the driver sets it for the program it
    /// analyzes; edition 2015 / 2018 capture the place's variable). Of the thread: an analysis runs on one thread,
    /// and two at once on two threads (tests) do not read each other's
    pub static WILD_FAKE_READS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

pub(crate) fn wild_fake_reads() -> bool {
    WILD_FAKE_READS.with(|c| c.get())
}

/// A place made of a variable and its fields (`s`, `s.f.g`, `(s)`): `let _ = place;` reads nothing of it
fn wild_read_only(e: &Expr) -> bool {
    match e {
        Expr::Paren(x) => wild_read_only(x),
        Expr::Field(b, ..) => wild_read_only(b),
        Expr::Path(None, p) => !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty(),
        _ => false,
    }
}

/// A closure's free variables (in order of use)
pub fn free_vars(c: &Expr) -> Vec<String> {
    let mut v = Free::new(Vec::new(), false);
    v.expr(c);
    v.out
}

/// free_vars with `let _ = place;` a use of the place's variable (the unused-variable lint: rustc counts it as one)
pub fn used_vars(c: &Expr) -> Vec<String> {
    let mut v = Free::new(Vec::new(), true);
    v.expr(c);
    v.out
}

/// used_vars, each with where it is first used free (the path that names it; for a name only a format string's
/// `{x}` names, the string)
pub fn used_vars_at(c: &Expr) -> Vec<(String, Pos)> {
    let mut v = Free::new(Vec::new(), true);
    v.expr(c);
    v.out.into_iter().zip(v.at).collect()
}

/// Free uses and their positions in a block, resolving bare names in let patterns.
pub fn block_used_vars_at(block: &Block, is_value_path: &dyn Fn(&str) -> bool) -> Vec<(String, Pos)> {
    let mut v = Free::new(Vec::new(), true);
    v.let_value_paths = Some(is_value_path);
    v.block(block);
    v.out.into_iter().zip(v.at).collect()
}

/// The variables closure c reads only by `let _ = place;`, which it does not capture: its body skips those `let`s
pub fn fake_reads(c: &Expr) -> Vec<String> {
    // (none before edition 2021, where such a `let` captures; and none without such a `let`, found without the two
    // walks of the body below: most closures have none)
    if !wild_fake_reads() || !has_wild_read(c) {
        return vec![];
    }
    let mut v = Free::new(Vec::new(), true);
    v.expr(c);
    let caps = free_vars(c);
    v.out.into_iter().filter(|n| !caps.contains(n)).collect()
}

/// The places of the `let _ = place;`s in e (in its `let .. else` blocks and the closures in it too)
pub fn wild_reads(e: &Expr, out: &mut Vec<Expr>) {
    fn block(b: &Block, out: &mut Vec<Expr>) {
        for s in &b.stmts {
            match s {
                Stmt::Let(Pat::Wild, None, Some(x), None, ..) if wild_read_only(x) => out.push(x.clone()),
                Stmt::Let(_, _, _, Some(els), ..) => {
                    block(els, out);
                    wild_reads(&Expr::Block(None, false, els.clone()), out);
                }
                _ => {}
            }
        }
    }
    if let Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) | Expr::If(_, b, _) | Expr::While(_, _, b) | Expr::For(_, _, _, b) = e {
        block(b, out);
    }
    each_child(e, &mut |x| wild_reads(x, out));
}

/// A `let _ = place;` somewhere in e (in a closure in it too)
fn has_wild_read(e: &Expr) -> bool {
    // (a `let .. else`'s block too, which the walk of the children does not enter)
    fn block(b: &Block) -> bool {
        b.stmts.iter().any(|s| match s {
            Stmt::Let(Pat::Wild, None, Some(x), None, ..) if wild_read_only(x) => true,
            Stmt::Let(_, _, _, Some(els), ..) => block(els) || has_wild_read(&Expr::Block(None, false, els.clone())),
            _ => false,
        })
    }
    let here = match e {
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) | Expr::If(_, b, _) | Expr::While(_, _, b) | Expr::For(_, _, _, b) => block(b),
        _ => false,
    };
    if here {
        return true;
    }
    let mut found = false;
    each_child(e, &mut |x| found = found || has_wild_read(x));
    found
}

/// The variable `let _ = place;` names, when the place is one of it and its fields (wild_read_only)
pub fn wild_root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Paren(x) | Expr::Field(x, ..) => wild_root(x),
        Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => Some(p.segs[0].name.as_str()),
        _ => None,
    }
}

/// The capture e names (a path that is one of caps)
/// e without the parentheses around it (`(b)`)
fn unparen(e: &Expr) -> &Expr {
    match e {
        Expr::Paren(x) => unparen(x),
        _ => e,
    }
}

fn cap_name<'c>(e: &Expr, caps: &'c [String]) -> Option<&'c str> {
    match e {
        Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => caps.iter().find(|c| **c == p.segs[0].name).map(|c| c.as_str()),
        _ => None,
    }
}

fn is_cap(e: &Expr, caps: &[String]) -> bool {
    match e {
        Expr::Path(None, p) => !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() && caps.iter().any(|c| *c == p.segs[0].name),
        _ => false,
    }
}

/// Whether `let p = cap;` (cap named by the str) moves cap, or a part of it, out: by default (binds_by_value) when p
/// binds a part by value; the type check knows which parts are Copy (`let (n, _) = pair;` with n an integer copies)
pub type MovesBy<'a> = &'a dyn Fn(&Pat, &str) -> bool;

fn by_value(p: &Pat, _: &str) -> bool {
    binds_by_value(p)
}

type TakesPlace<'a> = &'a dyn Fn(&Expr, &[String], Option<&Pat>) -> bool;

fn moves_in_assignee(e: &Expr, caps: &[String], takes: TakesPlace) -> bool {
    match e {
        Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().any(|x| moves_in_assignee(x, caps, takes)),
        Expr::Struct(_, fields, _) => fields.iter().any(|(_, x)| moves_in_assignee(x, caps, takes)),
        Expr::Paren(inner) => moves_in_assignee(inner, caps, takes),
        _ => moves_in(e, caps, takes),
    }
}

fn moves_in(e: &Expr, caps: &[String], takes: TakesPlace) -> bool {
    if caps.is_empty() {
        return false;
    }
    match e {
        // (a nested closure that owns the capture: `|| { let c = move || t.0 = ..; }` moves `t` into the outer
        // closure too)
        Expr::Closure(mv, ..) => {
            return if *mv { free_vars(e).iter().any(|n| caps.contains(n)) } else { moves_capture_places(e, caps, takes) };
        }
        // (the assignment itself is asked too: `*slot = cap` gives the capture away where its type is not `Copy`,
        // which only the typed test knows)
        Expr::Assign(place, value, _) => return takes(e, caps, None) || moves_in_assignee(place, caps, takes) || moves_in(value, caps, takes),
        Expr::MethodCall(..) | Expr::For(..) if takes(e, caps, None) => return true,
        Expr::Call(_, a) if takes(e, caps, None) || a.iter().any(|x| takes(x, caps, None)) => return true,
        // (an element of a tuple, an array or a struct literal, as an argument is: `.map(|v| (v, visitor))` (serde))
        Expr::Tuple(xs) | Expr::Array(xs) if xs.iter().any(|x| takes(x, caps, None)) => return true,
        Expr::Struct(_, fs, base) if base.is_some() && takes(e, caps, None) || fs.iter().any(|(_, x)| takes(x, caps, None)) => return true,
        // vec! moves each element, including the value cloned by its
        // repetition form. Reuse the ordinary array and tuple walk.
        Expr::Macro(path, args, pos) if path.segs.last().is_some_and(|s| s.name == "vec") => {
            return vec_body_in(args, pos.at).is_some_and(|body| {
                matches!(&body, Expr::Repeat(value, _) if takes(value, caps, None)) || moves_in(&body, caps, takes)
            });
        }
        Expr::Macro(path, args, pos) if path.segs.last().is_some_and(|s| matches!(s.name.as_str(), "print" | "println" | "eprint" | "eprintln" | "format" | "format_args" | "write" | "writeln" | "assert" | "assert_eq" | "assert_ne")) => {
            return macro_args_in(args, pos.at).is_some_and(|args| args.iter().any(|arg| moves_in(arg, caps, takes)));
        }
        Expr::Return(Some(v), _) if takes(v, caps, None) => return true,
        // (`c?` gives c to `Try::branch`, which takes it by value: a non-`move` async block's `child?` owns `child`
        // (tokio's `Command::output`, `async { child?.wait_with_output().await }`, #743))
        Expr::Try(x) if takes(x, caps, None) => return true,
        // Arithmetic and bitwise operators take their operands by value.
        // Comparisons borrow both sides, and compound assignments borrow the left.
        Expr::Binary(op, l, r, _) if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>")
            && (takes(l, caps, None) || takes(r, caps, None)) => return true,
        Expr::AssignOp(_, _, r, _) if takes(r, caps, None) => return true,
        Expr::Unary(op, x, _) if matches!(op.as_str(), "-" | "!") && takes(x, caps, None) => return true,
        Expr::Unary(op, _, _) if op == "await" && takes(e, caps, None) => return true,
        _ => {}
    }
    // (`let C(ref mut r, _) = c;` binds by reference: not a move)
    scoped_children(e, caps, &mut |c, cs, let_pat| let_pat.is_some_and(|p| takes(c, cs, Some(p))) || moves_in(c, cs, takes))
}

/// Whether the body of closure c moves one of caps by a `let` that binds it by value (`let bar = b;`). Not by passing
/// it: an argument of type `&mut T` is reborrowed, which the syntax does not tell. Not in a nested closure
pub fn let_moves_capture(c: &Expr, caps: &[String]) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    let mut caps = caps.to_vec();
    for (p, _) in ps {
        caps = unbound(&caps, p);
    }
    fn walk(e: &Expr, caps: &[String]) -> bool {
        if caps.is_empty() || matches!(e, Expr::Closure(..)) {
            return false;
        }
        scoped_children(e, caps, &mut |c, cs, let_pat| let_pat.is_some_and(|p| cap_name(unparen(c), cs).is_some() && binds_by_value(p)) || walk(c, cs))
    }
    walk(body, &caps)
}

/// The names of caps that p does not bind
fn unbound<S: AsRef<str> + Clone>(caps: &[S], p: &Pat) -> Vec<S> {
    let mut v = vec![];
    pat_idents(p, &mut v);
    caps.iter().filter(|c| !v.iter().any(|name| name == c.as_ref())).cloned().collect()
}

/// f on each child of e (until it returns true), with the captures a name in scope there still means: not one a
/// `let` before it in a block, or a pattern of the arm, loop, `if let` or closure it is in, binds again
/// (`let val = String::new(); drop(val);` moves the new val). A `let`'s initializer comes with its pattern
fn scoped_children<S: AsRef<str> + Clone>(e: &Expr, caps: &[S], f: &mut dyn FnMut(&Expr, &[S], Option<&Pat>) -> bool) -> bool {
    match e {
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => {
            let mut cur = caps.to_vec();
            for st in &b.stmts {
                match st {
                    Stmt::Let(p, _, init, els, ..) => {
                        if init.as_ref().is_some_and(|x| f(x, &cur, Some(p))) {
                            return true;
                        }
                        if els.as_ref().is_some_and(|eb| f(&Expr::Block(None, false, eb.clone()), &cur, None)) {
                            return true;
                        }
                        cur = unbound(&cur, p);
                    }
                    // (`a;`: the value is moved into the statement's temporary, as `let x = a;` binds it)
                    Stmt::Expr(x, true) if matches!(unparen(x), Expr::Path(None, p) if p.segs.len() == 1) => {
                        let tmp = Pat::Ident(false, false, "__stmt".to_string(), None);
                        if f(x, &cur, Some(&tmp)) {
                            return true;
                        }
                    }
                    Stmt::Expr(x, _) => {
                        if f(x, &cur, None) {
                            return true;
                        }
                    }
                    Stmt::Item(_) => {}
                }
            }
            false
        }
        Expr::Match(x, arms) => {
            // (the scrutinee comes with each arm's pattern, as a `let`'s initializer with its: `match cap { E::V(_, s)
            // => .. }` moves cap.1)
            if f(x, caps, None) || arms.iter().any(|a| f(x, caps, Some(&a.pat))) {
                return true;
            }
            arms.iter().any(|a| {
                let cs = unbound(caps, &a.pat);
                a.guard.as_ref().is_some_and(|g| f(g, &cs, None)) || f(&a.body, &cs, None)
            })
        }
        Expr::For(_, p, x, b) => f(x, caps, None) || f(&Expr::Block(None, false, b.clone()), &unbound(caps, p), None),
        // (`if let P = x { .. }` / `while let`: P's names are bound in the block)
        Expr::If(c, t, _) | Expr::While(_, c, t) if matches!(&**c, Expr::Let(..)) => {
            let Expr::Let(p, x) = &**c else { return false };
            let els = if let Expr::If(_, _, els) = e { els.as_deref() } else { None };
            f(x, caps, Some(p)) || f(&Expr::Block(None, false, t.clone()), &unbound(caps, p), None) || els.is_some_and(|x| f(x, caps, None))
        }
        Expr::Closure(_, ps, _, body, _) => {
            let mut cs = caps.to_vec();
            for (p, _) in ps {
                cs = unbound(&cs, p);
            }
            f(body, &cs, None)
        }
        _ => {
            let mut found = false;
            each_child_stmts(e, &mut |c| {
                if !found && f(c, caps, None) {
                    found = true;
                }
            });
            found
        }
    }
}

/// Visits children where `name` still refers to the captured binding.
pub fn each_capture_child(e: &Expr, name: &str, visit: &mut dyn FnMut(&Expr, Option<&Pat>)) {
    scoped_children(e, &[name], &mut |child, caps, pat| {
        if !caps.is_empty() {
            visit(child, pat);
        }
        false
    });
}

/// The captures the tail of a closure's body still means: not one a `let` of the body binds again
fn tail_caps(body: &Expr, caps: &[String]) -> Vec<String> {
    let mut cur = caps.to_vec();
    if let Expr::Block(_, _, b) = body {
        for st in &b.stmts {
            if let Stmt::Let(p, ..) = st {
                cur = unbound(&cur, p);
            }
        }
    }
    cur
}

/// As each_child, but also walks child blocks, to judge the right-hand sides of a block's lets (in moves_in)
fn each_child_stmts(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    match e {
        Expr::If(c, t, els) => {
            f(c);
            f(&Expr::Block(None, false, t.clone()));
            if let Some(x) = els {
                f(x);
            }
        }
        Expr::While(_, c, b) => {
            f(c);
            f(&Expr::Block(None, false, b.clone()));
        }
        Expr::For(_, _, x, b) => {
            f(x);
            f(&Expr::Block(None, false, b.clone()));
        }
        _ => each_child(e, f),
    }
}

/// Whether the closure calls the captured binding by name.
pub(crate) fn calls_capture(c: &Expr, name: &str) -> bool {
    fn walk(e: &Expr, caps: &[String], depth: u32) -> bool {
        if caps.is_empty() || depth > 64 {
            return false;
        }
        if matches!(e, Expr::Call(f, _) if is_cap(unparen(f), caps)) {
            return true;
        }
        scoped_children(e, caps, &mut |child, caps, _| walk(child, caps, depth + 1))
    }
    walk(c, &[name.to_string()], 0)
}

/// Whether the closure body uses a capture by value (call argument, body value, in `let y = x;`, `return x`)
pub fn moves_capture(c: &Expr, caps: &[String]) -> bool {
    moves_capture_by(c, caps, &by_value)
}

/// moves_capture, with what a `let` that destructures a capture moves decided by `by`
pub fn moves_capture_by(c: &Expr, caps: &[String], by: MovesBy) -> bool {
    moves_capture_places(c, caps, &|e, names, pat| match pat {
        Some(p) => cap_name(unparen(e), names).is_some_and(|n| by(p, n)),
        None => is_cap(e, names),
    })
}

/// Whether the closure moves a capture by name, through a by-value method on
/// a direct field, or by moving the contents of a Box. The caller supplies the
/// type information needed to distinguish moves from reads. The summary's `moved` leaves syntactic moves out where the closure also assigns a
/// capture (a `Copy` value so used is read, and the closure holds it by `&mut`); a value that is not `Copy` is
/// moved there too (`|| { core.n += 1; *slot = Some(core); }`)
pub fn gives_away(
    c: &Expr,
    n: &str,
    moves_by_name: bool,
    moves_on_await: bool,
    moves_box_contents: bool,
    pattern_moves: MovesBy,
    by_value: &dyn Fn(Option<&str>, Option<&str>) -> bool,
    update_moves: &dyn Fn(Option<&str>, &[(String, Expr)]) -> bool,
) -> bool {
    if !moves_by_name && !moves_on_await {
        return false;
    }
    let caps = [n.to_string()];
    let box_contents = |expr: &Expr, names: &[String]| {
        moves_box_contents && matches!(unparen(expr), Expr::Unary(op, inner, _)
            if op == "*" && is_cap(unparen(inner), names))
    };
    moves_by_name && moves_capture_by(c, &caps, pattern_moves)
        || moves_capture_places(c, &caps, &|e, names, pat| {
            if names.is_empty() {
                return false;
            }
            if box_contents(e, names) && pat.is_none_or(binds_by_value) {
                return true;
            }
            let named_or_boxed = |expr: &Expr| is_cap(unparen(expr), names) || box_contents(expr, names);
            match unparen(e) {
                Expr::Unary(op, future, _) if op == "await" => moves_on_await && named_or_boxed(future),
                _ if !moves_by_name => false,
                Expr::Field(..) if pat.is_none_or(binds_by_value) => {
                    capture_field_path(e, names).is_some_and(|(_, path, _)| by_value(Some(&path), None))
                }
                Expr::Struct(_, fields, Some(base)) => {
                    is_cap(unparen(base), names) && update_moves(None, fields)
                        || capture_field_path(base, names).is_some_and(|(_, path, _)| update_moves(Some(&path), fields))
                }
                Expr::Assign(_, v, _) => named_or_boxed(v),
                Expr::MethodCall(recv, m, _, args, _) => {
                    args.iter().any(named_or_boxed)
                        || named_or_boxed(recv) && by_value(None, Some(m))
                        || direct_capture_field(recv, names).is_some_and(|(_, field, _)| by_value(Some(field), Some(m)))
                }
                Expr::For(_, _, iterable, _) => named_or_boxed(iterable),
                _ => false,
            }
        })
}

/// The closure whose body an async closure's future runs: `async move |x| body` is `move |x| __exr_async(move ||
/// body)`, `async |x| body` `|x| __exr_async_args((x,), |(x,)| body)` (parse.rs's closure). Its call path starts at the
/// `async` keyword, before the pipes, where a closure returning an async block has its own after them
pub fn async_closure_inner(c: &Expr) -> Option<&Expr> {
    let Expr::Closure(_, _, _, body, pos) = c else { return None };
    let Expr::Call(f, args) = body.as_ref() else { return None };
    let Expr::Path(None, p) = f.as_ref() else { return None };
    let lowered = (p.pos.line, p.pos.col) < (pos.line, pos.col)
        && p.segs.len() == 1
        && p.segs[0].text.is_empty()
        && matches!(p.segs[0].name.as_str(), "__exr_async" | "__exr_async_args");
    args.last().filter(|a| lowered && matches!(a, Expr::Closure(..)))
}

/// As moves_capture_by, with a typed check for moving a capture or one of its fields.
pub fn moves_capture_places(c: &Expr, caps: &[String], takes: TakesPlace) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    // (not what the closure's parameters name)
    let mut caps = caps.to_vec();
    for (p, _) in ps {
        caps = unbound(&caps, p);
    }
    let tail = match &**body {
        Expr::Block(_, _, b) => b.stmts.last().and_then(|s| match s {
            Stmt::Expr(e, false) => Some(e),
            _ => None,
        }),
        e => Some(e),
    };
    if tail.is_some_and(|e| takes(e, &tail_caps(body, &caps), None)) {
        return true;
    }
    moves_in(body, &caps, takes)
}

fn direct_capture_field<'a, 'n>(expr: &'a Expr, names: &'n [String]) -> Option<(&'n str, &'a str, Pos)> {
    match unparen(expr) {
        Expr::Field(base, field, span) => Some((cap_name(unparen(base), names)?, field, span.at)),
        _ => None,
    }
}

/// A chain of fields of a captured binding (`s.a.b`, also `(s.a).b`): the binding, the fields' dotted path (`a.b`)
/// and the outermost field's position
fn capture_field_path<'n>(expr: &Expr, names: &'n [String]) -> Option<(&'n str, String, Pos)> {
    let Expr::Field(base, field, span) = unparen(expr) else { return None };
    let mut path = vec![field.as_str()];
    let mut base = unparen(base);
    while let Expr::Field(inner, field, _) = base {
        path.push(field);
        base = unparen(inner);
    }
    let name = cap_name(base, names)?;
    path.reverse();
    Some((name, path.join("."), span.at))
}

/// Whether the dotted field path lies within the selected one (`a.b` and `a.b.c` within `a.b`, `a.bc` not)
pub fn within_field_path(path: &str, selected: &str) -> bool {
    path.strip_prefix(selected).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The places a use moves out of a captured binding's fields, with the binding and each place's dotted path: of a
/// method call, its receiver where moves says the method takes it by value (`s.a.into_x()`) and the arguments
/// moves says are moved (`t.with(s.a.b)`: moves_in asks of the call, not of its arguments); else the use itself
/// where it is read by value and moves says its path moves (`f(s.a.b)`)
fn captured_field_uses<'n>(
    expr: &Expr,
    names: &'n [String],
    pat: Option<&Pat>,
    moves: &dyn Fn(&str, Option<&str>) -> bool,
) -> Vec<(&'n str, String)> {
    if let Expr::MethodCall(receiver, method, _, args, _) = unparen(expr) {
        let receiver = capture_field_path(receiver, names).filter(|(_, path, _)| moves(path, Some(method)));
        let args = args.iter().filter_map(|arg| capture_field_path(arg, names)).filter(|(_, path, _)| moves(path, None));
        return receiver.into_iter().chain(args).map(|(name, path, _)| (name, path)).collect();
    }
    capture_field_path(expr, names)
        .filter(|(_, path, _)| pat.is_none_or(binds_by_value) && moves(path, None))
        .map(|(name, path, _)| (name, path))
        .into_iter()
        .collect()
}

/// Whether the closure moves the selected field (a dotted path, `inner.zone`), or a part of it, through a value
/// use or a method receiver. moves decides for a place's path and the method it is the receiver of, if any
pub fn moves_capture_field(closure: &Expr, name: &str, field: &str, moves: &dyn Fn(&str, Option<&str>) -> bool) -> bool {
    moves_capture_places(closure, &[name.to_owned()], &|expr, names, pat| {
        captured_field_uses(expr, names, pat, moves).iter().any(|(_, actual)| within_field_path(actual, field))
    })
}

/// Visit the field paths (`a.b` of `s.a.b`) or an unsplittable use of each captured binding.
pub fn capture_fields(expr: &Expr, names: &[String], visit: &mut dyn FnMut(&str, Option<(&str, Pos)>)) {
    if names.is_empty() {
        return;
    } else if let Some((name, path, pos)) = capture_field_path(expr, names) {
        visit(name, Some((&path, pos)));
    } else if let Some(name) = cap_name(expr, names) {
        visit(name, None);
    } else if matches!(expr, Expr::Macro(..) | Expr::Closure(..)) {
        // These expressions have their own binding or expansion rules.
        for name in used_vars(expr).iter().filter(|name| names.contains(name)) {
            visit(name, None);
        }
    } else {
        scoped_children(expr, names, &mut |child, names, _| {
            capture_fields(child, names, visit);
            false
        });
    }
}

/// The closure's only expression is a method call on a field of its captured receiver.
pub fn direct_self_field_call(closure: &Expr) -> Option<(&str, &str)> {
    let Expr::Closure(_, _, _, body, _) = closure else { return None };
    let expr = match unparen(body) {
        Expr::Block(_, _, block) => match block.stmts.as_slice() {
            [Stmt::Expr(value, false)] => unparen(value),
            _ => return None,
        },
        expr => expr,
    };
    let Expr::MethodCall(receiver, method, _, _, _) = expr else { return None };
    let Expr::Field(base, field, _) = unparen(receiver) else { return None };
    let Expr::Path(None, path) = unparen(base) else { return None };
    let [segment] = path.segs.as_slice() else { return None };
    (!path.global && segment.name == "self" && segment.args.is_empty()).then_some((field, method))
}

/// For a read-only match of literals or slice shapes, the closure needs
/// a shared borrow of the matched place, even through a mutable reference.
fn match_reborrow(body: &Expr, name: &str) -> Option<&'static str> {
    let (x, arms) = match unparen(body) {
        Expr::Block(_, _, block) => match block.stmts.as_slice() {
            [Stmt::Expr(expr, _)] => return match_reborrow(expr, name),
            _ => return None,
        },
        Expr::Match(x, arms) => (x, arms),
        _ => return None,
    };
    let (root, projection) = match unparen(x) {
        Expr::Unary(op, inner, _) if op == "*" => (unparen(inner), "**"),
        other => (other, "*"),
    };
    let Expr::Path(None, path) = root else { return None };
    if path.global || path.segs.len() != 1 || path.segs[0].name != name { return None; }
    let mut read = false;
    for arm in arms {
        if arm.guard.is_some() || used_vars(&arm.body).iter().any(|id| id == name) { return None; }
        let p = match &arm.pat {
            Pat::Wild => continue,
            Pat::Ref(false, p) if projection == "**" => &**p,
            p if projection == "*" => p,
            _ => return None,
        };
        match p {
            Pat::Lit(_) | Pat::Range(..) => {}
            Pat::Slice(ps) if ps.iter().all(|p| matches!(p, Pat::Wild | Pat::Rest)) => {}
            _ => return None,
        }
        read = true;
    }
    read.then_some(projection)
}

fn remove_match_deref(body: &mut Expr) {
    match body {
        Expr::Paren(e) => remove_match_deref(e),
        Expr::Block(_, _, b) => if let [Stmt::Expr(e, _)] = b.stmts.as_mut_slice() { remove_match_deref(e); },
        Expr::Match(x, _) => {
            let mut operand = &mut **x;
            while let Expr::Paren(inner) = operand { operand = inner; }
            if let Expr::Unary(_, inner, _) = operand { *operand = (**inner).clone(); }
        }
        _ => {}
    }
}

/// A destructuring expression which uses the capture solely as its scrutinee.
/// The type checker must still prove the constructor irrefutable.
pub fn pattern_capture<'a>(body: &'a Expr, name: &str) -> Option<(&'a Path, usize, usize)> {
    let uses = |expr: &Expr| used_vars(expr).iter().any(|id| id == name);
    let (pat, value) = match unparen(body) {
        Expr::Block(_, _, block) => match block.stmts.as_slice() {
            [Stmt::Let(pat, None, Some(init), None, _)] => (pat, init),
            [Stmt::Expr(expr, _)] => return pattern_capture(expr, name),
            _ => return None,
        },
        Expr::Match(value, arms) => {
            let (arm, rest) = arms.split_first()?;
            if !matches!(arm.pat, Pat::TupleStruct(..)) { return None; }
            if !rest.iter().all(|a| matches!(a.pat, Pat::Wild))
                || arms.iter().any(|a| a.guard.is_some() || uses(&a.body)) {
                return None;
            }
            (&arm.pat, &**value)
        }
        Expr::If(cond, yes, no) => {
            let Expr::Let(pat, value) = &**cond else { return None };
            if !matches!(&**pat, Pat::TupleStruct(..)) { return None; }
            if no.as_deref().is_some_and(uses) || uses(&Expr::Block(None, false, yes.clone())) {
                return None;
            }
            (&**pat, &**value)
        }
        _ => return None,
    };
    let Expr::Path(None, path) = unparen(value) else { return None };
    if path.global || path.segs.len() != 1 || path.segs[0].name != name { return None; }
    let Pat::TupleStruct(ctor, fields) = pat else { return None };
    let mut bound = None;
    for (i, p) in fields.iter().enumerate() {
        match p {
            Pat::Wild => {}
            Pat::Ident(false, _, n, None) if bound.is_none() && n.starts_with(|c: char| c == '_' || c.is_lowercase()) => bound = Some(i),
            _ => return None,
        }
    }
    Some((ctor, fields.len(), bound?))
}

/// The lifted closure now takes just the selected field. Bind it directly
/// in place of the irrefutable constructor pattern.
fn project_pattern(body: &mut Expr, index: usize) {
    let pat = match body {
        Expr::Paren(inner) => return project_pattern(inner, index),
        Expr::Block(_, _, block) => match block.stmts.as_mut_slice() {
            [Stmt::Expr(expr, _)] => return project_pattern(expr, index),
            [Stmt::Let(pat, ..)] => pat,
            _ => return,
        },
        Expr::Match(_, arms) => &mut arms[0].pat,
        Expr::If(cond, ..) => match &mut **cond {
            Expr::Let(pat, _) => pat,
            _ => return,
        },
        _ => return,
    };
    if let Pat::TupleStruct(_, fields) = pat { *pat = fields.remove(index); }
}

/// Field paths (`a` of `s.a`, `a.b` of uses `s.a.b` alone) that account for every use of their respective
/// bindings, the longest that all of a binding's uses share, and could be used by value. The caller decides
/// which uses move the field.
pub(crate) fn owning_field_captures(closure: &Expr, captures: &[String]) -> Vec<(u64, String)> {
    let Expr::Closure(by_move, params, _, body, _) = closure else { return Vec::new() };
    if captures.is_empty() {
        return Vec::new();
    }
    let indexes: crate::fxhash::FxMap<_, _> = captures.iter().enumerate()
        .map(|(i, name)| (name.as_str(), i)).collect();
    let mut names = captures.to_vec();
    for (pat, _) in params {
        names = unbound(&names, pat);
    }
    let mut uses = vec![Vec::<String>::new(); captures.len()];
    let mut excluded = vec![false; captures.len()];
    capture_fields(body, &names, &mut |name, field| {
        let i = indexes[name];
        match field {
            Some((field, _)) => uses[i].push(field.to_owned()),
            None => excluded[i] = true,
        }
    });
    // (the one place a capture splits to, as edition 2021 captures places: the shortest path used where every
    // other use is within it (`a` of `s.a` and `s.a.b`, `a.b` of `s.a.b` alone). Uses of places beside each other
    // (`s.a.x` and `s.a.n`) are places of their own, which one capture cannot hold: not split. A `move` closure
    // splits at a first field all its uses share, as the place is cut at a dereference (`s.b.x` of a `Box` `b`
    // is `s.b`), which only the types tell)
    let candidates: Vec<Option<String>> = uses.iter().zip(&excluded).map(|(paths, &excluded)| {
        let shortest = paths.iter().min_by_key(|path| path.split('.').count()).filter(|_| !excluded)?;
        if *by_move {
            let first = shortest.split('.').next().unwrap_or(shortest);
            return paths.iter().all(|path| within_field_path(path, first)).then(|| first.to_owned());
        }
        paths.iter().all(|path| within_field_path(path, shortest)).then(|| shortest.clone())
    }).collect();
    let moved = vec![std::cell::Cell::new(*by_move); captures.len()];
    if !*by_move {
        names.retain(|name| {
            let i = indexes[name.as_str()];
            !excluded[i] && candidates[i].is_some()
        });
        moves_capture_places(closure, &names, &|expr, names, pat| {
            for (name, field) in captured_field_uses(expr, names, pat, &|_, _| true) {
                let i = indexes[name];
                if candidates[i].as_deref().is_some_and(|selected| within_field_path(&field, selected)) {
                    moved[i].set(true);
                }
            }
            false
        });
    }
    candidates.into_iter().enumerate().filter_map(|(i, field)| {
        if excluded[i] && !*by_move && let Some(path) = match_reborrow(body, &captures[i]) {
            return Some((i as u64, path.to_owned()));
        }
        if excluded[i] && let Some((_, _, index)) = pattern_capture(body, &captures[i]) {
            return Some((i as u64, index.to_string()));
        }
        let field = field?;
        if excluded[i] || !(moved[i].get()
            || captures[i] == "self" && direct_self_field_call(closure).is_some_and(|(receiver, _)| receiver == field))
        {
            return None;
        }
        Some((i as u64, field))
    }).collect()
}

/// The selected captures in a lifted body are locals of the field's type.
/// Replace just the references that were resolved to those captured bindings.
pub fn rewrite_capture_fields(body: &mut Block, fields: &[(String, String)]) {
    if fields.is_empty() {
        return;
    }
    let empty = Block { stmts: Vec::new(), spos: Default::default() };
    let mut expr = Expr::Block(None, false, std::mem::replace(body, empty));
    for (name, field) in fields {
        if field == "**" { remove_match_deref(&mut expr); }
        if let Ok(index) = field.parse::<usize>()
            && pattern_capture(&expr, name).is_some_and(|(_, _, i)| i == index)
        {
            project_pattern(&mut expr, index);
        }
    }
    let names: Vec<_> = fields.iter().map(|(name, _)| name.clone()).collect();
    let selected: crate::fxhash::FxMap<_, _> = fields.iter()
        .map(|(name, field)| (name.as_str(), field.as_str())).collect();
    // (each use of a selected field, or of a path within it (`s.a.b` of `a`), by its whole path and position:
    // how many of its outer fields stay where the use is rewritten)
    let mut found = Vec::new();
    capture_fields(&expr, &names, &mut |name, field| {
        if let Some((actual, pos)) = field
            && let Some((&name, &field)) = selected.get_key_value(name)
            && within_field_path(actual, field)
        {
            let keep = actual.split('.').count() - field.split('.').count();
            found.push((name.to_owned(), actual.to_owned(), pos, keep));
        }
    });
    let uses: Uses = found.into_iter().map(|(name, path, pos, keep)| ((name, path, pos), keep)).collect();

    type Uses = crate::fxhash::FxMap<(String, String, Pos), usize>;

    fn rewrite_block(block: &mut Block, uses: &Uses) {
        for stmt in &mut block.stmts {
            match stmt {
                Stmt::Let(_, _, init, els, ..) => {
                    if let Some(init) = init {
                        rewrite(init, uses);
                    }
                    if let Some(els) = els {
                        rewrite_block(els, uses);
                    }
                }
                Stmt::Expr(expr, _) => rewrite(expr, uses),
                Stmt::Item(_) => {}
            }
        }
    }

    fn unparen_mut(mut e: &mut Expr) -> &mut Expr {
        while let Expr::Paren(inner) = e {
            e = inner;
        }
        e
    }

    // (a chain of fields of a single-segment path: the path's name, the dotted fields and the outer one's position)
    fn chain(expr: &Expr) -> Option<(String, String, Pos)> {
        let Expr::Field(base, field, span) = expr else { return None };
        let mut path = vec![field.as_str()];
        let mut base = unparen(base);
        while let Expr::Field(inner, field, _) = base {
            path.push(field);
            base = unparen(inner);
        }
        let Expr::Path(None, root) = base else { return None };
        let [segment] = root.segs.as_slice() else { return None };
        path.reverse();
        Some((segment.name.clone(), path.join("."), span.at))
    }

    fn rewrite(expr: &mut Expr, uses: &Uses) {
        if let Some(&keep) = chain(expr).and_then(|key| uses.get(&key)) {
            // (the selected field's node becomes the binding: `s.a.b` of `a` is `s.b`)
            let mut node = expr;
            for _ in 0..keep {
                let Expr::Field(base, ..) = node else { unreachable!() };
                node = unparen_mut(base);
            }
            let mut root: &Expr = node;
            while let Expr::Field(base, ..) = root {
                root = unparen(base);
            }
            *node = root.clone();
            return;
        }
        let expr_at = |expr: &mut Box<Expr>| rewrite(expr, uses);
        let block_at = |block: &mut Block| rewrite_block(block, uses);
        match expr {
            Expr::Ref(_, e) | Expr::RawRef(_, e) | Expr::Unary(_, e, _) | Expr::Cast(e, _)
            | Expr::Try(e) | Expr::Paren(e) | Expr::Field(e, ..) | Expr::Let(_, e) => expr_at(e),
            Expr::Binary(_, l, r, _) | Expr::Assign(l, r, _) | Expr::AssignOp(_, l, r, _)
            | Expr::Index(l, r, _) | Expr::Repeat(l, r) => { expr_at(l); expr_at(r); }
            Expr::Call(e, args) | Expr::MethodCall(e, _, _, args, _) => {
                expr_at(e);
                args.iter_mut().for_each(|arg| rewrite(arg, uses));
            }
            Expr::Range(l, r, _) => l.iter_mut().chain(r).for_each(expr_at),
            Expr::Return(expr, _) | Expr::Break(_, expr, _) => expr.iter_mut().for_each(expr_at),
            Expr::Block(_, _, block) | Expr::Const(block) | Expr::Loop(_, block) => block_at(block),
            Expr::If(c, block, other) => {
                expr_at(c);
                block_at(block);
                other.iter_mut().for_each(expr_at);
            }
            Expr::While(_, c, block) | Expr::For(_, _, c, block) => { expr_at(c); block_at(block); }
            Expr::Match(e, arms) => {
                expr_at(e);
                for arm in arms {
                    if let Some(guard) = &mut arm.guard { rewrite(guard, uses); }
                    rewrite(&mut arm.body, uses);
                }
            }
            Expr::Tuple(values) | Expr::Array(values) => values.iter_mut().for_each(|e| rewrite(e, uses)),
            Expr::Struct(_, fields, base) => {
                fields.iter_mut().for_each(|(_, e)| rewrite(e, uses));
                base.iter_mut().for_each(expr_at);
            }
            Expr::Closure(..) | Expr::Macro(..) | Expr::Lit(..) | Expr::Path(..)
            | Expr::Continue(..) | Expr::StructRest(_) => {}
        }
    }

    rewrite(&mut expr, &uses);
    let Expr::Block(_, _, rewritten) = expr else { unreachable!() };
    *body = rewritten;
}

/// Where the body of closure c first moves one of caps out (what moves_capture finds), with that capture's name. Not
/// in a nested closure (its move is the nested closure's capture)
pub fn move_site(c: &Expr, caps: &[String]) -> Option<(String, Pos)> {
    move_site_by(c, caps, &by_value)
}

/// Find a projected move for an Fn/FnMut diagnostic when the captured
/// binding itself does not occur in a by-value position.
pub fn field_move_site(c: &Expr, caps: &[String], moves: &dyn Fn(&str, &str, Option<&Pat>) -> bool) -> Option<(String, Pos)> {
    let site = std::cell::Cell::new(None);
    moves_capture_places(c, caps, &|expr, names, pat| {
        if let Some((name, path, at)) = capture_field_path(expr, names)
            && moves(name, &path, pat)
        {
            site.set(Some((format!("{name}.{path}"), at)));
            return true;
        }
        false
    });
    site.into_inner()
}

/// move_site, with what a `let` that destructures a capture moves decided by `by` (see MovesBy)
pub fn move_site_by(c: &Expr, caps: &[String], by: MovesBy) -> Option<(String, Pos)> {
    let Expr::Closure(_, ps, _, body, _) = c else { return None };
    let mut caps = caps.to_vec();
    for (p, _) in ps {
        caps = unbound(&caps, p);
    }
    let tail = match &**body {
        Expr::Block(_, _, b) => b.stmts.last().and_then(|s| match s {
            Stmt::Expr(e, false) => Some(e),
            _ => None,
        }),
        e => Some(e),
    };
    tail.and_then(|e| cap_at(e, &tail_caps(body, &caps))).or_else(|| move_site_in(body, &caps, by))
}

fn cap_at(e: &Expr, caps: &[String]) -> Option<(String, Pos)> {
    match e {
        Expr::Path(None, p) if is_cap(e, caps) => Some((p.segs[0].name.clone(), p.pos)),
        _ => None,
    }
}

fn move_site_in(e: &Expr, caps: &[String], by: MovesBy) -> Option<(String, Pos)> {
    if caps.is_empty() {
        return None;
    }
    match e {
        // (a nested closure that takes one by value, a `move` one that captures it or one whose body moves it out
        // (`|| drop(v)`): it is moved into that closure where the closure is made. One that only borrows it does
        // not move it)
        Expr::Closure(true, _, _, _, at) => return free_vars(e).into_iter().find(|n| caps.contains(n)).map(|n| (n, *at)),
        Expr::Closure(false, _, _, _, at) => {
            return caps.iter().find(|n| moves_capture_by(e, std::slice::from_ref(*n), by)).map(|n| (n.clone(), *at));
        }
        Expr::Macro(path, args, pos) if path.segs.last().is_some_and(|s| s.name == "vec") => {
            let body = vec_body_in(args, pos.at)?;
            if let Expr::Repeat(value, _) = &body
                && let Some(site) = cap_at(unparen(value), caps)
            {
                return Some(site);
            }
            return move_site_in(&body, caps, by);
        }
        Expr::Call(_, a) | Expr::Array(a) | Expr::Tuple(a) => {
            if let Some(x) = a.iter().find_map(|x| cap_at(unparen(x), caps)) {
                return Some(x);
            }
        }
        Expr::Return(Some(v), _) => {
            if let Some(x) = cap_at(v, caps) {
                return Some(x);
            }
        }
        _ => {}
    }
    let mut found = None;
    scoped_children(e, caps, &mut |c, cs, let_pat| {
        found = let_pat.and_then(|p| cap_at(unparen(c), cs).filter(|(n, _)| by(p, n))).or_else(|| move_site_in(c, cs, by));
        found.is_some()
    });
    found
}

/// Passes the child expressions to f in order (the version for outside use)
/// Every use of the capture n in the closure c is through a deref of it: a method call's receiver (`n.m(..)`), a
/// field's or an index's base (`n.f`, `n[i]`), `*n`, a call's argument or callee (`f(n)`, `n()`). With n a shared
/// reference, edition 2021 captures `*n` by reference there (a reborrow of the referent, not a borrow of n), which is
/// n's value: copying n is the same. rustc reports E0373 for a closure that escapes only where it uses n itself
/// (`|| n`, `let x = n`, `(n, 1)`, `for _ in n`). Not where the closure binds a name n of its own
/// Whether closure c's body uses its capture n (a pinned future, `Pin<&mut F>`) only to poll it: `n.as_mut().poll(cx)`.
/// What the closure's result can hold of n is then only what a poll result holds, what the future holds, not the
/// loan of n itself (`poll_fn(|cx| { .. future.as_mut().poll(cx) .. })`)
pub fn pin_poll_uses_only(c: &Expr, n: &str) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) {
        return false;
    }
    let (mut ok, mut seen) = (true, false);
    pin_poll_walk(body, n, &mut ok, &mut seen, 0);
    ok && seen
}

fn pin_poll_walk(e: &Expr, n: &str, ok: &mut bool, seen: &mut bool, d: u32) {
    if !*ok {
        return;
    }
    if d > 64 {
        *ok = false;
        return;
    }
    match e {
        Expr::MethodCall(r, method, generics, args, _) if method == "poll" && generics.is_empty() && args.len() == 1 => {
            if let Expr::MethodCall(pin, as_mut, g2, a2, _) = unparen(r)
                && as_mut == "as_mut" && g2.is_empty() && a2.is_empty() && is_name(pin, n)
            {
                *seen = true;
            } else {
                pin_poll_walk(r, n, ok, seen, d + 1);
            }
            pin_poll_walk(&args[0], n, ok, seen, d + 1);
        }
        Expr::Macro(_, g, _) => {
            if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *ok = false;
            }
        }
        // (a closure inside that captures n again, `|| budget(|| future.as_mut().poll(&mut cx))`: under the same rule,
        // its result holds only poll results of n too; one that is itself the result cannot hold the loan unseen,
        // since its type holds a closure (holds_no_closure))
        Expr::Closure(_, ps, _, body, _) => {
            if !ps.iter().any(|(p, _)| pat_binds_name(p, n)) {
                pin_poll_walk(body, n, ok, seen, d + 1);
            }
        }
        x if is_name(x, n) => *ok = false,
        _ => each_child(e, &mut |c| pin_poll_walk(c, n, ok, seen, d + 1)),
    }
}

/// The methods closure c's body calls on its capture n (an iterator), when it uses n only to take items out of it:
/// `n.next()`, `n.by_ref().find(..)`, `(&mut n).skip(1).next()`, `for x in &mut n`. What the closure's result can hold of
/// n is then only what its items hold, not a loan of n. The caller checks that the methods are Iterator's
pub fn items_uses_only(c: &Expr, n: &str) -> Option<Vec<String>> {
    let Expr::Closure(_, ps, _, body, _) = c else { return None };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) {
        return None;
    }
    let (mut ok, mut methods) = (true, vec![]);
    items_walk(body, n, &mut ok, &mut methods, 0);
    (ok && !methods.is_empty()).then_some(methods)
}

/// Whether e is `&mut n` or `n.by_ref()`, or n itself (named), or an adapter of one that gives its items
/// (`n.by_ref().take(2)`): the adapters' arguments are walked
fn items_source(e: &Expr, n: &str, named: bool, ok: &mut bool, methods: &mut Vec<String>, d: u32) -> bool {
    match unparen(e) {
        Expr::Ref(true, x) => is_name(x, n),
        Expr::MethodCall(r, m, generics, args, _) if generics.is_empty() => {
            let found = match m.as_str() {
                "by_ref" => args.is_empty() && is_name(r, n),
                "take" | "skip" | "step_by" | "rev" | "fuse" | "enumerate" | "filter" | "take_while" | "skip_while" | "inspect" => {
                    items_source(r, n, false, ok, methods, d + 1)
                }
                _ => false,
            };
            if found {
                methods.push(m.clone());
                args.iter().for_each(|a| items_walk(a, n, ok, methods, d + 1));
            }
            found
        }
        x => named && is_name(x, n),
    }
}

fn items_walk(e: &Expr, n: &str, ok: &mut bool, methods: &mut Vec<String>, d: u32) {
    if !*ok {
        return;
    }
    if d > 64 {
        *ok = false;
        return;
    }
    match e {
        Expr::MethodCall(r, m, _, args, _)
            if matches!(m.as_str(), "next" | "next_back" | "nth" | "nth_back" | "find" | "rfind" | "last" | "max" | "min" | "max_by" | "min_by"
                | "max_by_key" | "min_by_key" | "reduce" | "count" | "any" | "all" | "position")
                && items_source(r, n, true, ok, methods, d) =>
        {
            methods.push(m.clone());
            args.iter().for_each(|a| items_walk(a, n, ok, methods, d + 1));
        }
        Expr::For(_, _, it, b) if items_source(it, n, false, ok, methods, d) => {
            methods.push("next".into());
            items_walk(&Expr::Block(None, false, b.clone()), n, ok, methods, d + 1);
        }
        Expr::Macro(_, g, _) => {
            if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *ok = false;
            }
        }
        Expr::Closure(_, ps, _, body, _) => {
            if !ps.iter().any(|(p, _)| pat_binds_name(p, n)) {
                items_walk(body, n, ok, methods, d + 1);
            }
        }
        x if is_name(x, n) => *ok = false,
        _ => each_child(e, &mut |c| items_walk(c, n, ok, methods, d + 1)),
    }
}

/// Whether closure c's body uses its capture n (a `Context`) only as the argument of polls, `x.poll(&mut n)` /
/// `x.poll(n)` (in closures inside it too): the caller checks that no `poll` of the program has a result that borrows
/// its context (a poll result then holds nothing of n)
pub fn poll_context_uses_only(c: &Expr, n: &str) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) {
        return false;
    }
    let (mut ok, mut seen) = (true, false);
    poll_context_walk(body, n, &mut ok, &mut seen, 0);
    ok && seen
}

fn poll_context_walk(e: &Expr, n: &str, ok: &mut bool, seen: &mut bool, d: u32) {
    if !*ok {
        return;
    }
    if d > 64 {
        *ok = false;
        return;
    }
    match e {
        Expr::MethodCall(r, method, generics, args, _) if method == "poll" && generics.is_empty() && args.len() == 1 => {
            let arg = match unparen(&args[0]) {
                Expr::Ref(true, x) => unparen(x),
                x => x,
            };
            if is_name(arg, n) {
                *seen = true;
            } else {
                poll_context_walk(&args[0], n, ok, seen, d + 1);
            }
            poll_context_walk(r, n, ok, seen, d + 1);
        }
        Expr::Macro(_, g, _) => {
            if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *ok = false;
            }
        }
        Expr::Closure(_, ps, _, body, _) => {
            if !ps.iter().any(|(p, _)| pat_binds_name(p, n)) {
                poll_context_walk(body, n, ok, seen, d + 1);
            }
        }
        x if is_name(x, n) => *ok = false,
        _ => each_child(e, &mut |c| poll_context_walk(c, n, ok, seen, d + 1)),
    }
}

/// Whether closure c's body uses its capture n only as a whole argument of calls of names, `f(core, n)` (in closures
/// inside it too): those calls as (callee, argument index, number of arguments)
pub fn call_arg_uses_only(c: &Expr, n: &str) -> Option<Vec<(String, usize, usize)>> {
    let Expr::Closure(_, ps, _, body, _) = c else { return None };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) {
        return None;
    }
    let (mut ok, mut calls) = (true, vec![]);
    call_arg_walk(body, n, &mut ok, &mut calls, 0);
    (ok && !calls.is_empty()).then_some(calls)
}

fn call_arg_walk(e: &Expr, n: &str, ok: &mut bool, calls: &mut Vec<(String, usize, usize)>, d: u32) {
    if !*ok {
        return;
    }
    if d > 64 {
        *ok = false;
        return;
    }
    match e {
        Expr::Call(f, args) if matches!(unparen(f), Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty()) => {
            let Expr::Path(None, p) = unparen(f) else { return };
            let callee = &p.segs[0].name;
            if callee == n {
                *ok = false;
                return;
            }
            for (i, a) in args.iter().enumerate() {
                if is_name(a, n) {
                    calls.push((callee.clone(), i, args.len()));
                } else {
                    call_arg_walk(a, n, ok, calls, d + 1);
                }
            }
        }
        Expr::Macro(_, g, _) => {
            if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *ok = false;
            }
        }
        Expr::Closure(_, ps, _, body, _) => {
            if !ps.iter().any(|(p, _)| pat_binds_name(p, n)) {
                call_arg_walk(body, n, ok, calls, d + 1);
            }
        }
        x if is_name(x, n) => *ok = false,
        _ => each_child(e, &mut |c| call_arg_walk(c, n, ok, calls, d + 1)),
    }
}

pub fn deref_uses_only(c: &Expr, n: &str) -> bool {
    deref_uses_only_by(c, n, None)
}

pub fn deref_uses_only_by(c: &Expr, n: &str, derefs_receiver: Option<&dyn Fn(&str) -> bool>) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) {
        return false;
    }
    let (mut ok, mut seen) = (true, false);
    deref_walk(body, n, derefs_receiver, false, &mut ok, &mut seen, 0);
    ok && seen
}

/// Whether closure c's body uses its capture n only as the collection of index reads taken by value, `v[i]` (the
/// caller checks that n's elements are of a Copy type): each is a copy of an element, which holds what n holds, not a
/// borrow of n. Not one borrowed (`&v[i]`), a method's receiver (`v[i].as_ref()`, which may borrow through the
/// auto-reference) but where copy says the call makes a copy of the element (Clone's `v[i].clone()`), a field's base,
/// matched or bound by a `let`, nor n otherwise (`v` in a macro), but as the receiver of a call whose value copy says
/// holds nothing of it (`v.len()`)
pub fn index_copy_uses_only(c: &Expr, n: &str, copy: &dyn Fn(&Expr) -> bool) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) || let_ref_of(body, n, &[], 0) {
        return false;
    }
    fn walk(e: &Expr, n: &str, copy: &dyn Fn(&Expr) -> bool, ok: &mut bool, seen: &mut bool, d: u32) {
        if !*ok {
            return;
        }
        if d > 64 {
            *ok = false;
            return;
        }
        let read = |x: &Expr| matches!(unparen(x), Expr::Index(b, _, _) if is_name(b, n));
        match e {
            Expr::Index(b, k, _) if is_name(b, n) => {
                *seen = true;
                walk(k, n, copy, ok, seen, d + 1);
            }
            Expr::MethodCall(x, _, _, args, _) if (read(x) || is_name(x, n)) && copy(e) => {
                if read(x) {
                    walk(x, n, copy, ok, seen, d + 1);
                }
                for a in args {
                    walk(a, n, copy, ok, seen, d + 1);
                }
            }
            Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::Field(x, _, _) | Expr::Let(_, x) | Expr::Match(x, _) if read(x) => *ok = false,
            Expr::MethodCall(x, ..) | Expr::Assign(x, ..) | Expr::AssignOp(_, x, ..) if read(x) => *ok = false,
            Expr::Macro(_, g, _) => {
                if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                    *ok = false;
                }
            }
            Expr::Closure(..) => {
                let mut inner = false;
                value_walk_any(e, n, &mut inner, d + 1);
                if inner {
                    *ok = false;
                }
            }
            x if is_name(x, n) => *ok = false,
            _ => each_child(e, &mut |c| walk(c, n, copy, ok, seen, d + 1)),
        }
    }
    let (mut ok, mut seen) = (true, false);
    walk(body, n, copy, &mut ok, &mut seen, 0);
    ok && seen
}

/// Whether closure c's body uses its capture n (the place n.fs) only as the root of the receiver of method calls
/// whose value goes nowhere, a statement's (`this.names.insert(k, v);`) or an `if` / `while` condition's (a `bool`),
/// and whose receiver's borrow no argument can be given (apart: the method's signature, which the caller judges: an
/// elided region of the receiver's that nothing else names), with n in none of the arguments. The closure's value
/// cannot then hold the capture's loan, whatever its type (schemars' `..cloned().unwrap_or_else(|| { if
/// this.used.contains(..) {..} this.used.insert(name.clone()); name })`, a `Cow<'static, str>`, then `this` used)
pub fn capture_discarded_calls_only(c: &Expr, n: &str, fs: &[String], apart: &dyn Fn(&Expr) -> bool) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) || let_ref_of(body, n, fs, 0) {
        return false;
    }
    let (mut ok, mut seen) = (true, false);
    discarded_walk(body, n, fs, false, apart, &mut ok, &mut seen, 0);
    ok && seen
}

/// discarded: e's value goes nowhere but a statement's end or a condition (a `bool`)
#[allow(clippy::too_many_arguments)]
fn discarded_walk(e: &Expr, n: &str, fs: &[String], discarded: bool, apart: &dyn Fn(&Expr) -> bool, ok: &mut bool, seen: &mut bool, d: u32) {
    if !*ok {
        return;
    }
    if d > 64 {
        *ok = false;
        return;
    }
    let d1 = d + 1;
    let cond = |c: &Expr, ok: &mut bool, seen: &mut bool| discarded_walk(c, n, fs, !matches!(unparen(c), Expr::Let(..)), apart, ok, seen, d1);
    match e {
        Expr::Paren(x) => discarded_walk(x, n, fs, discarded, apart, ok, seen, d1),
        Expr::MethodCall(recv, _, _, args, _) if rooted_at(recv, n, fs) => {
            *ok = discarded && field_place(recv, n, fs) && apart(e);
            *seen = true;
            for a in args {
                discarded_walk(a, n, fs, false, apart, ok, seen, d1);
            }
        }
        // (another field of n's, a capture of its own (edition 2021): not this one)
        Expr::Field(..) if disjoint_field(e, n, fs) => {}
        Expr::Block(_, _, b) | Expr::Const(b) => discarded_block(b, n, fs, discarded, apart, ok, seen, d1),
        Expr::Loop(_, b) => discarded_block(b, n, fs, true, apart, ok, seen, d1),
        Expr::If(c, t, els) => {
            cond(c, ok, seen);
            discarded_block(t, n, fs, discarded, apart, ok, seen, d1);
            if let Some(x) = els {
                discarded_walk(x, n, fs, discarded, apart, ok, seen, d1);
            }
        }
        Expr::While(_, c, b) => {
            cond(c, ok, seen);
            discarded_block(b, n, fs, true, apart, ok, seen, d1);
        }
        Expr::For(_, _, it, b) => {
            discarded_walk(it, n, fs, false, apart, ok, seen, d1);
            discarded_block(b, n, fs, true, apart, ok, seen, d1);
        }
        Expr::Match(x, arms) => {
            discarded_walk(x, n, fs, false, apart, ok, seen, d1);
            for a in arms {
                if let Some(g) = &a.guard {
                    cond(g, ok, seen);
                }
                discarded_walk(&a.body, n, fs, discarded, apart, ok, seen, d1);
            }
        }
        // (a `bool`'s operators, in a condition: `!this.used.contains(..) && ..`)
        Expr::Unary(op, x, _) if discarded && op == "!" => discarded_walk(x, n, fs, true, apart, ok, seen, d1),
        Expr::Binary(op, l, r, _) if discarded && matches!(op.as_str(), "&&" | "||") => {
            discarded_walk(l, n, fs, true, apart, ok, seen, d1);
            discarded_walk(r, n, fs, true, apart, ok, seen, d1);
        }
        Expr::Macro(_, g, _) => {
            if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *ok = false;
            }
        }
        Expr::Closure(..) => {
            let mut inner = false;
            value_walk_any(e, n, &mut inner, d1);
            if inner {
                *ok = false;
            }
        }
        x if is_name(x, n) => *ok = false,
        _ => each_child(e, &mut |c| discarded_walk(c, n, fs, false, apart, ok, seen, d1)),
    }
}

#[allow(clippy::too_many_arguments)]
fn discarded_block(b: &Block, n: &str, fs: &[String], discarded: bool, apart: &dyn Fn(&Expr) -> bool, ok: &mut bool, seen: &mut bool, d: u32) {
    let last = b.stmts.len().saturating_sub(1);
    for (i, s) in b.stmts.iter().enumerate() {
        match s {
            Stmt::Let(_, _, init, els, ..) => {
                if let Some(x) = init {
                    discarded_walk(x, n, fs, false, apart, ok, seen, d);
                }
                if let Some(b) = els {
                    discarded_block(b, n, fs, true, apart, ok, seen, d);
                }
            }
            Stmt::Expr(x, semi) => discarded_walk(x, n, fs, *semi || i != last || discarded, apart, ok, seen, d),
            Stmt::Item(_) => {}
        }
    }
}

/// e is a field of n that is not n.fs nor a part of it: `this.names` beside the capture `this.used`
fn disjoint_field(e: &Expr, n: &str, fs: &[String]) -> bool {
    let mut path: Vec<&str> = vec![];
    let mut b = e;
    loop {
        match b {
            Expr::Paren(x) => b = x,
            Expr::Field(x, f, _) => {
                path.push(f.as_str());
                b = x;
            }
            _ => break,
        }
    }
    path.reverse();
    is_name(b, n) && path.iter().zip(fs).any(|(a, f)| *a != f.as_str())
}

/// e is the place n.fs or a field of it (`this.used` of `this`), with no index nor deref written
fn field_place(e: &Expr, n: &str, fs: &[String]) -> bool {
    is_path(e, n, fs)
        || match e {
            Expr::Paren(x) | Expr::Field(x, _, _) => field_place(x, n, fs),
            _ => false,
        }
}

/// Whether closure c's body reads its capture n by value. Formatting consumed by
/// a print macro also creates no borrow that the closure's result can hold.
/// The capture is the place n.fs (edition 2021's disjoint fields, `self.s`).
pub fn value_uses_only(c: &Expr, n: &str, fs: &[String]) -> bool {
    capture_uses_only(c, n, fs, true, &|_, _| false)
}

#[derive(Clone, Copy)]
pub enum CaptureBorrow {
    Receiver,
    Argument(usize),
    MutableArgument(usize),
    ValueArgument(usize),
    Comparison,
    Callee,
}

/// A capture is read by value or borrowed by a call that cannot retain the borrow.
pub fn capture_uses_only(c: &Expr, n: &str, fs: &[String], by_value: bool, short_borrow: &dyn Fn(&Expr, CaptureBorrow) -> bool) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    let shadowed = |name: &str| ps.iter().any(|(p, _)| pat_binds_name(p, name)) || binds_name(body, name, 0);
    if shadowed(n) {
        return false;
    }
    // (nor the value of a `let` that binds by reference (`let ref x = n;`), which borrows it)
    if let_ref_of(body, n, fs, 0) {
        return false;
    }
    let short_borrow = |call: &Expr, i| {
        if !short_borrow(call, i) {
            return false;
        }
        if let CaptureBorrow::MutableArgument(_) | CaptureBorrow::ValueArgument(_) = i {
            // A resolved free function has no receiver. Check the callee
            // name for shadowing just as we do for method receivers.
            if matches!(i, CaptureBorrow::MutableArgument(_))
                && let Expr::Call(callee, _) = call
                && let Expr::Path(None, path) = unparen(callee)
            {
                return matches!(path.segs.as_slice(), [seg] if !path.global && !shadowed(&seg.name));
            }
            // A receiver resolved outside the closure must still name the same binding.
            let Expr::MethodCall(receiver, ..) = call else { return false };
            let mut place = unparen(receiver);
            if matches!(i, CaptureBorrow::ValueArgument(_)) {
                while let Expr::Field(parent, ..) = place { place = unparen(parent); }
            }
            let Expr::Path(None, path) = place else { return false };
            return matches!(path.segs.as_slice(), [seg] if !path.global && !shadowed(&seg.name)
                && !binds_name_or_item(body, &seg.name, 0, true) && seg.args.is_empty());
        }
        let Expr::Call(callee, _) = call else { return true };
        let Expr::Path(None, p) = unparen(callee) else { return false };
        p.segs.first().is_some_and(|seg| {
            p.global || (!ps.iter().any(|(p, _)| pat_binds_name(p, &seg.name)) && !binds_name_or_item(body, &seg.name, 0, true))
        })
    };
    let (mut ok, mut seen) = (true, false);
    value_walk(body, n, fs, by_value, &short_borrow, &mut ok, &mut seen, 0);
    ok && seen
}

/// Whether every borrow of the capture n.fs that closure c's body makes ends in the body, also one that a `let`, an
/// `if let`, a `match` or a `for` gives names (`if let Some(all) = &o.all { v = Some(all.clone()); }`): the borrow and
/// those names go only to calls that cannot keep it, by the types. `free` tells that an expression's type holds no
/// reference, with true not counting those it is itself behind (`&T`: nothing can be stored in the T); and `takes_any`
/// that a call is one of a fn item or a method that asks for no `'static`. For a capture whose own type holds no
/// reference, or is a shared reference to such a one: a copy of that goes anywhere
pub fn borrows_end_in_body(c: &Expr, n: &str, fs: &[String], free: &dyn Fn(&Expr, bool) -> bool, takes_any: &dyn Fn(&Expr) -> bool) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    if ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds_name(body, n, 0) {
        return false;
    }
    // (a callee resolved outside the closure must still name the same fn in it)
    let takes_any = |call: &Expr| {
        let shadowed = |name: &str| ps.iter().any(|(p, _)| pat_binds_name(p, name)) || binds_name_or_item(body, name, 0, true);
        let named = |callee: &Expr| matches!(unparen(callee), Expr::Path(None, p) if p.global || p.segs.first().is_some_and(|seg| !shadowed(&seg.name)));
        !matches!(call, Expr::Call(callee, _) if !named(callee)) && takes_any(call)
    };
    let mut ends = BorrowEnds { n, fs, free, takes_any: &takes_any, names: vec![] };
    // (a name is one of the borrow's anywhere in the body, also where another binding has it: that only asks for more)
    loop {
        let before = ends.names.len();
        let mut names = std::mem::take(&mut ends.names);
        ends.collect(body, &mut names, 0);
        names.sort_unstable();
        names.dedup();
        ends.names = names;
        if ends.names.len() == before {
            break;
        }
    }
    ends.value(body, 0)
}

/// borrows_end_in_body: the capture, and the names bound to what is borrowed of it
struct BorrowEnds<'a> {
    n: &'a str,
    fs: &'a [String],
    free: &'a dyn Fn(&Expr, bool) -> bool,
    takes_any: &'a dyn Fn(&Expr) -> bool,
    names: Vec<String>,
}

impl BorrowEnds<'_> {
    fn is_borrowed_name(&self, e: &Expr) -> bool {
        self.names.iter().any(|name| is_name(e, name))
    }

    /// e is the capture, a borrowed name, or a part of one
    fn place(&self, e: &Expr) -> bool {
        is_path(e, self.n, self.fs) || self.is_borrowed_name(e) || match e {
            Expr::Paren(x) | Expr::Field(x, _, _) | Expr::Index(x, _, _) => self.place(x),
            Expr::Unary(op, x, _) if op == "*" => self.place(x),
            _ => false,
        }
    }

    /// e is a place, a reference to one, or what a chain of calls on one gives (`o.all.as_ref()`), which may borrow it
    /// where its type can (not `o.names.len()`)
    fn borrowed(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Ref(_, x) => self.place(x),
            x @ Expr::MethodCall(receiver, ..) => self.borrowed(receiver) && !(self.free)(x, false),
            x => self.place(x),
        }
    }

    /// The names that the patterns of e's parts give to something borrowed
    fn collect(&self, e: &Expr, names: &mut Vec<String>, d: u32) {
        if d > 64 {
            return;
        }
        let mut bind = |x: &Expr, pats: &mut dyn Iterator<Item = &Pat>| {
            if self.borrowed(x) {
                pats.for_each(|p| pat_idents(p, names));
            }
        };
        match e {
            Expr::Let(p, x) | Expr::For(_, p, x, _) => bind(x, &mut std::iter::once(&**p)),
            Expr::Match(x, arms) => bind(x, &mut arms.iter().map(|arm| &arm.pat)),
            _ => {}
        }
        if let Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) | Expr::If(_, b, _) | Expr::While(_, _, b) | Expr::For(_, _, _, b) = e {
            self.collect_lets(b, &mut bind);
        }
        each_child(e, &mut |x| self.collect(x, names, d + 1));
    }

    fn collect_lets(&self, b: &Block, bind: &mut dyn FnMut(&Expr, &mut dyn Iterator<Item = &Pat>)) {
        for s in &b.stmts {
            if let Stmt::Let(p, _, init, els, ..) = s {
                if let Some(x) = init {
                    bind(x, &mut std::iter::once(p));
                }
                if let Some(b) = els {
                    self.collect_lets(b, bind);
                }
            }
        }
    }

    /// Whether e's value, which goes anywhere, holds none of the borrow, and its parts let none of it out
    fn value(&self, e: &Expr, d: u32) -> bool {
        if d > 64 {
            return false;
        }
        match e {
            Expr::Paren(x) => self.value(x, d + 1),
            Expr::Ref(_, x) | Expr::RawRef(_, x) if self.place(x) => false,
            // (a part read by value: a type with no reference in it has none in its parts)
            x if self.place(x) => !self.is_borrowed_name(x) && self.indices(x, d + 1),
            Expr::Field(..) if disjoint_field(e, self.n, self.fs) => true,
            Expr::MethodCall(..) | Expr::Call(..) => self.call(e, false, d + 1),
            Expr::Binary(op, l, r, _) => {
                let borrows = self.borrowed(l) || self.borrowed(r);
                (!borrows || matches!(op.as_str(), "==" | "!=" | "<" | ">" | "<=" | ">=") || (self.free)(e, false))
                    && self.operand(l, d + 1) && self.operand(r, d + 1)
            }
            Expr::Unary(_, x, _) if self.borrowed(x) => (self.free)(e, false) && self.operand(x, d + 1),
            Expr::Let(_, x) => self.operand(x, d + 1),
            Expr::Match(x, arms) => {
                self.operand(x, d + 1)
                    && arms.iter().all(|arm| arm.guard.as_ref().is_none_or(|g| self.value(g, d + 1)) && self.value(&arm.body, d + 1))
            }
            Expr::For(_, _, x, b) => self.operand(x, d + 1) && self.block(b, d + 1),
            Expr::While(_, c, b) => self.value(c, d + 1) && self.block(b, d + 1),
            Expr::If(c, t, els) => {
                self.value(c, d + 1) && self.block(t, d + 1) && els.as_ref().is_none_or(|x| self.value(x, d + 1))
            }
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => self.block(b, d + 1),
            Expr::Macro(path, args, pos) => {
                let named = |w: &str| w == self.n || self.names.iter().any(|name| name == w);
                if !args.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(named) {
                    return true;
                }
                // (a formatting macro takes its arguments by reference and keeps none)
                format_string_at(path).is_some() && !path.segs.last().is_some_and(|s| s.name.starts_with("format_args"))
                    && macro_args_in(args, pos.at).is_some_and(|es| {
                        es.iter().all(|x| self.operand(format_named_arg(x).map_or(x, |(_, value)| value), d + 1))
                    })
            }
            Expr::Closure(..) => {
                let mut found = false;
                for name in self.names.iter().map(String::as_str).chain([self.n]) {
                    value_walk_any(e, name, &mut found, d + 1);
                }
                !found
            }
            x if is_name(x, self.n) => false,
            _ => {
                let mut ok = true;
                each_child(e, &mut |x| ok = ok && self.value(x, d + 1));
                ok
            }
        }
    }

    fn block(&self, b: &Block, d: u32) -> bool {
        b.stmts.iter().all(|s| match s {
            Stmt::Let(_, _, init, els, ..) => {
                init.as_ref().is_none_or(|x| self.operand(x, d)) && els.as_ref().is_none_or(|b| self.block(b, d))
            }
            Stmt::Expr(x, _) => self.value(x, d),
            Stmt::Item(_) => true,
        })
    }

    /// The indices written in a place
    fn indices(&self, e: &Expr, d: u32) -> bool {
        match e {
            Expr::Paren(x) | Expr::Field(x, _, _) | Expr::Unary(_, x, _) => self.indices(x, d),
            Expr::Index(x, i, _) => self.indices(x, d) && self.value(i, d),
            _ => true,
        }
    }

    /// e where a borrow may go: a call's receiver or argument, or the value a pattern takes apart, whose names are
    /// followed
    fn operand(&self, e: &Expr, d: u32) -> bool {
        match unparen(e) {
            x if !self.borrowed(x) => self.value(x, d),
            Expr::Ref(_, x) => self.indices(x, d),
            x @ Expr::MethodCall(..) => self.call(x, true, d + 1),
            x => self.indices(x, d),
        }
    }

    /// A call: one given the borrow keeps it nowhere, as no other operand's type can hold it, nor its value's where
    /// that is not an operand itself (`chained`)
    fn call(&self, e: &Expr, chained: bool, d: u32) -> bool {
        let (receiver, args) = match e {
            Expr::Call(callee, args) => (None, (callee, args)),
            Expr::MethodCall(receiver, _, _, args, _) => (Some(receiver), (receiver, args)),
            _ => return false,
        };
        let (callee, args) = args;
        let operands = || receiver.into_iter().map(|x| &**x).chain(args);
        if d > 64 || !operands().all(|x| self.operand(x, d)) || receiver.is_none() && !self.value(callee, d) {
            return false;
        }
        !operands().any(|x| self.borrowed(x))
            || (self.takes_any)(e)
                && (chained || (self.free)(e, false))
                && operands().all(|x| self.borrowed(x) || (self.free)(x, true))
    }
}

/// Whether a block in e has a `let` that binds by `ref` / `ref mut` whose value is n or a part of it
fn let_ref_of(e: &Expr, n: &str, fs: &[String], d: u32) -> bool {
    if d > 64 {
        return true;
    }
    fn block(b: &crate::parse::Block, n: &str, fs: &[String], d: u32) -> bool {
        b.stmts.iter().any(|s| match s {
            Stmt::Let(p, _, init, els, ..) => {
                (init.as_ref().is_some_and(|x| rooted_at(x, n, fs)) && pat_binds_by_ref(p))
                    || init.as_ref().is_some_and(|x| let_ref_of(x, n, fs, d + 1))
                    || els.as_ref().is_some_and(|b| block(b, n, fs, d + 1))
            }
            Stmt::Expr(x, _) => let_ref_of(x, n, fs, d + 1),
            _ => false,
        })
    }
    match e {
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => block(b, n, fs, d),
        Expr::If(c, t, el) => let_ref_of(c, n, fs, d + 1) || block(t, n, fs, d) || el.as_ref().is_some_and(|x| let_ref_of(x, n, fs, d + 1)),
        Expr::While(_, c, b) => let_ref_of(c, n, fs, d + 1) || block(b, n, fs, d),
        Expr::For(_, _, it, b) => let_ref_of(it, n, fs, d + 1) || block(b, n, fs, d),
        _ => {
            let mut found = false;
            each_child(e, &mut |c| found = found || let_ref_of(c, n, fs, d + 1));
            found
        }
    }
}

/// Whether pattern p binds a name by `ref` / `ref mut`
fn pat_binds_by_ref(p: &Pat) -> bool {
    match p {
        Pat::Ident(by_ref, _, _, sub) => *by_ref || sub.as_deref().is_some_and(pat_binds_by_ref),
        Pat::Ref(_, q) => pat_binds_by_ref(q),
        Pat::Or(v, _) | Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) => v.iter().any(pat_binds_by_ref),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| pat_binds_by_ref(&f.1)),
        _ => false,
    }
}

/// e is the place n.fs, or a field or an index of it (`n.f`, `n[i]`)
fn rooted_at(e: &Expr, n: &str, fs: &[String]) -> bool {
    if is_path(e, n, fs) {
        return true;
    }
    match e {
        Expr::Paren(x) | Expr::Field(x, _, _) | Expr::Index(x, _, _) => rooted_at(x, n, fs),
        _ => false,
    }
}

/// e is the place n.fs (n where fs is empty)
fn is_path(e: &Expr, n: &str, fs: &[String]) -> bool {
    match (e, fs.split_last()) {
        (Expr::Paren(x), _) => is_path(x, n, fs),
        (Expr::Field(b, f, _), Some((last, rest))) => f == last && is_path(b, n, rest),
        (x, None) => is_name(x, n),
        _ => false,
    }
}

fn value_walk(e: &Expr, n: &str, fs: &[String], by_value: bool, short_borrow: &dyn Fn(&Expr, CaptureBorrow) -> bool, ok: &mut bool, seen: &mut bool, d: u32) {
    if !*ok {
        return;
    }
    if d > 64 {
        *ok = false;
        return;
    }
    match e {
        Expr::Ref(_, x) | Expr::RawRef(_, x) if rooted_at(x, n, fs) => *ok = false,
        // (a field read of a whole capture taken by value, before edition 2021 (`SvgDocument { data, start_glyph_id:
        // record.start_glyph_id }`, ttf-parser's): a copy of the field, as edition 2021's capture of the field is.
        // Its borrows (`&record.x`) and method receivers are matched above and below)
        Expr::Field(b, _, _) if by_value && fs.is_empty() && field_place(b, n, fs) => *seen = true,
        Expr::Field(b, _, _) | Expr::Index(b, _, _) if rooted_at(b, n, fs) => *ok = false,
        Expr::Unary(op, x, _) if op == "*" && rooted_at(x, n, fs) => *ok = false,
        Expr::Match(x, arms) if rooted_at(x, n, fs) && arms.iter().any(|arm| pat_binds_by_ref(&arm.pat)) => *ok = false,
        Expr::Let(pat, x) if rooted_at(x, n, fs) && pat_binds_by_ref(pat) => *ok = false,
        Expr::Macro(path, args, pos) if path.segs.last().is_some_and(|seg| seg.name == "matches")
            && short_borrow(e, CaptureBorrow::Comparison)
            && matches_parts_in(args, pos.at).is_some_and(|(expr, _, guard)| guard.is_none() && is_path(&expr, n, fs)) =>
        {
            *seen = true;
        }
        Expr::Binary(op, left, right, _) if matches!(op.as_str(), "==" | "!=")
            && (is_path(left, n, fs) || is_path(right, n, fs)) && short_borrow(e, CaptureBorrow::Comparison) =>
        {
            *seen = true;
            for operand in [left, right] {
                if !is_path(operand, n, fs) { value_walk(operand, n, fs, by_value, short_borrow, ok, seen, d + 1); }
            }
        }
        // A comparison closure may itself escape. Only look through a
        // call known to consume it and yield a boolean.
        Expr::MethodCall(receiver, method, _, args, _) if matches!(method.as_str(), "any" | "all")
            && let [Expr::Closure(_, params, _, body, _)] = args.as_slice()
            && let [(Pat::Ident(false, _, arg, None), _)] = params.as_slice()
            && let Expr::Binary(op, left, right, _) = unparen(body)
            && matches!(op.as_str(), "==" | "!=")
            && (is_name(left, arg) && is_path(right, n, fs) || is_path(left, n, fs) && is_name(right, arg))
            && short_borrow(e, CaptureBorrow::Comparison) =>
        {
            *seen = true;
            value_walk(receiver, n, fs, by_value, short_borrow, ok, seen, d + 1);
        }
        Expr::Macro(path, args, pos) => {
            if args.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                if let Some(arguments) = print_value_arguments(path, args, pos.at).filter(|_| by_value) {
                    *seen = true;
                    for argument in &arguments {
                        value_walk(argument, n, fs, by_value, short_borrow, ok, seen, d + 1);
                    }
                } else {
                    *ok = false;
                }
            }
        }
        Expr::Closure(_, params, _, body, _) if by_value
            && !params.iter().any(|(pat, _)| pat_binds_name(pat, n))
            && !binds_name(body, n, 0)
            && !let_ref_of(body, n, fs, 0) =>
        {
            // The capture remains part of the closure value. A copied result
            // can leave a nested closure without carrying that borrow.
            value_walk(body, n, fs, by_value, &|_, _| false, ok, seen, d + 1);
        }
        Expr::Closure(..) => {
            let mut inner = false;
            value_walk_any(e, n, &mut inner, d + 1);
            if inner {
                *ok = false;
            }
        }
        Expr::Call(callee, args) | Expr::MethodCall(callee, _, _, args, _) => {
            if matches!(e, Expr::Call(..)) && is_path(callee, n, fs) && short_borrow(e, CaptureBorrow::Callee) {
                *seen = true;
            } else if matches!(e, Expr::MethodCall(..)) && rooted_at(callee, n, fs) {
                *ok = is_path(callee, n, fs) && short_borrow(e, CaptureBorrow::Receiver);
                *seen |= *ok;
            } else {
                value_walk(callee, n, fs, by_value, short_borrow, ok, seen, d + 1);
            }
            for (i, arg) in args.iter().enumerate() {
                if is_path(arg, n, fs) && short_borrow(e, CaptureBorrow::ValueArgument(i)) {
                    *seen = true;
                } else if let Expr::Ref(mutable, x) = unparen(arg)
                    && is_path(x, n, fs)
                    && short_borrow(e, if *mutable { CaptureBorrow::MutableArgument(i) } else { CaptureBorrow::Argument(i) })
                {
                    *seen = true;
                } else {
                    value_walk(arg, n, fs, by_value, short_borrow, ok, seen, d + 1);
                }
            }
        }
        x if is_path(x, n, fs) => {
            *ok = by_value;
            *seen = true;
        }
        _ => each_child(e, &mut |c| value_walk(c, n, fs, by_value, short_borrow, ok, seen, d + 1)),
    }
}

/// The index of the format string among the arguments of a standard formatting macro (`format!`'s 0, `write!`'s 1,
/// `assert_eq!`'s 2), whose arguments from there on are taken by reference
fn format_string_at(path: &Path) -> Option<usize> {
    path.segs.last().and_then(|s| match s.name.as_str() {
        "print" | "println" | "eprint" | "eprintln" | "format" | "format_args" | "format_args_nl" | "panic"
        | "unimplemented" | "unreachable" | "todo" => Some(0),
        "write" | "writeln" | "assert" | "debug_assert" => Some(1),
        "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => Some(2),
        _ => None,
    })
}

/// Expand the temporary formatting arguments consumed by a standard print macro.
fn print_value_arguments(path: &Path, args: &MacroArguments, pos: Pos) -> Option<Vec<Expr>> {
    let standard_name = |path: &Path, names: &[&str]| match path.segs.as_slice() {
        [name] => !path.global && names.contains(&name.name.as_str()),
        [root, name] => matches!(root.name.as_str(), "core" | "std") && names.contains(&name.name.as_str()),
        _ => false,
    };
    if !standard_name(path, &["print", "println", "eprint", "eprintln"]) {
        return None;
    }
    let mut values = Vec::new();
    for argument in macro_args_in(args, pos)? {
        if let Expr::Macro(path, args, at) = unparen(&argument)
            && standard_name(path, &["format_args", "format_args_nl"])
        {
            values.extend(macro_args_in(args, at.at)?);
        } else {
            values.push(argument);
        }
    }
    Some(values)
}

/// Whether e names n anywhere
fn value_walk_any(e: &Expr, n: &str, found: &mut bool, d: u32) {
    if *found || d > 64 {
        *found = true;
        return;
    }
    match e {
        Expr::Macro(_, g, _) => {
            if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *found = true;
            }
        }
        x if is_name(x, n) => *found = true,
        _ => each_child(e, &mut |c| value_walk_any(c, n, found, d + 1)),
    }
}

fn is_name(e: &Expr, n: &str) -> bool {
    match e {
        Expr::Paren(x) => is_name(x, n),
        Expr::Path(None, p) => !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() && p.segs[0].name == n,
        _ => false,
    }
}

/// Uses of the fields of a record of shared references that need
/// only the pointees. A bare use of the record or field does not qualify.
pub fn deref_fields_only(c: &Expr, name: &str) -> bool {
    let Expr::Closure(_, ps, _, body, _) = c else { return false };
    if ps.iter().any(|(p, _)| pat_binds_name(p, name)) || binds_name(body, name, 0) {
        return false;
    }
    let (mut ok, mut seen) = (true, false);
    deref_walk(body, name, None, true, &mut ok, &mut seen, 0);
    ok && seen
}

fn deref_walk(e: &Expr, n: &str, derefs_receiver: Option<&dyn Fn(&str) -> bool>, fields: bool, ok: &mut bool, seen: &mut bool, d: u32) {
    if !*ok {
        return;
    }
    if d > 64 {
        *ok = false;
        return;
    }
    let slot = |x: &Expr, ok: &mut bool, seen: &mut bool| {
        if !fields && is_name(x, n) || fields && matches!(unparen(x), Expr::Field(base, ..) if is_name(base, n)) {
            *seen = true;
        } else {
            deref_walk(x, n, derefs_receiver, fields, ok, seen, d + 1);
        }
    };
    // A bare mutable reference passed as an argument can be moved into a generic parameter.
    let call_operand = |x: &Expr, ok: &mut bool, seen: &mut bool| {
        if fields || derefs_receiver.is_some() {
            deref_walk(x, n, derefs_receiver, fields, ok, seen, d + 1);
        } else {
            slot(x, ok, seen);
        }
    };
    match e {
        Expr::MethodCall(r, method, _, args, _) => {
            if is_name(r, n) && derefs_receiver.is_some_and(|derefs| !derefs(method)) {
                *ok = false;
                return;
            }
            slot(r, ok, seen);
            for a in args {
                call_operand(a, ok, seen);
            }
        }
        Expr::Call(f, args) => {
            call_operand(f, ok, seen);
            for a in args {
                call_operand(a, ok, seen);
            }
        }
        Expr::Field(b, _, _) => slot(b, ok, seen),
        Expr::Index(b, i, _) => {
            slot(b, ok, seen);
            deref_walk(i, n, derefs_receiver, fields, ok, seen, d + 1);
        }
        Expr::Unary(op, x, _) if op == "*" => slot(x, ok, seen),
        // A standard assertion with just a condition evaluates the expression as written.
        Expr::Macro(path, args, pos)
            if matches!(path.segs.as_slice(), [name] if !path.global && matches!(name.name.as_str(), "assert" | "debug_assert"))
                || matches!(path.segs.as_slice(), [root, name] if matches!(root.name.as_str(), "std" | "core")
                    && matches!(name.name.as_str(), "assert" | "debug_assert")) =>
        {
            if let Some(args) = macro_args_in(args, pos.at)
                && let [condition] = args.as_slice()
            {
                deref_walk(condition, n, derefs_receiver, fields, ok, seen, d + 1);
            } else if args.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *ok = false;
            }
        }
        // (a formatting macro's arguments, which it takes by reference: `format!("{}", h.0)` borrows `(*h).0`, through
        // the deref of h, where `format!("{}", h)` or `"{h}"` borrows h itself)
        // (parsed only where the macro's text names n: one that does not uses nothing of it)
        Expr::Macro(path, g, pos)
            if format_string_at(path).is_some() && g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) =>
        {
            let start = format_string_at(path).unwrap_or(0);
            let Some(es) = macro_args_in(g, pos.at).filter(|es| es.len() > start) else {
                *ok = false;
                return;
            };
            let named = |k: &str| es[start + 1..].iter().any(|a| format_named_arg(a).is_some_and(|(name, _)| name == k));
            for (i, x) in es.iter().enumerate() {
                let x = if i > start { format_named_arg(x).map_or(x, |(_, value)| value) } else { x };
                match x {
                    Expr::Lit(t, _) if i == start => {
                        if str_lit_body(t).is_some_and(|b| fmt_inline_names(b).iter().any(|k| k.strip_prefix("r#").unwrap_or(k) == n && !named(n))) {
                            *ok = false;
                        }
                    }
                    x if is_name(x, n) => *ok = false,
                    x => deref_walk(x, n, derefs_receiver, fields, ok, seen, d + 1),
                }
            }
        }
        // (a macro's arguments: the name in them, as a use of its own (`println!("{}", n)` borrows n))
        Expr::Macro(_, g, _) => {
            if g.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n) {
                *ok = false;
            }
        }
        x if is_name(x, n) => *ok = false,
        _ => each_child(e, &mut |c| deref_walk(c, n, derefs_receiver, fields, ok, seen, d + 1)),
    }
}

pub fn pat_binds_name_pub(p: &Pat, n: &str) -> bool {
    pat_binds_name(p, n)
}

fn pat_binds_name(p: &Pat, n: &str) -> bool {
    let mut v = vec![];
    pat_idents(p, &mut v);
    v.iter().any(|x| x == n)
}

/// A pattern in e (a `let`, a match arm, a `for`, a closure's parameter) binds the name n
pub fn binds_name(e: &Expr, n: &str, d: u32) -> bool {
    binds_name_or_item(e, n, d, false)
}

/// Whether a block may introduce another binding for the given name.
pub fn block_binds_name(b: &crate::parse::Block, n: &str) -> bool {
    block_binds(b, n, 0, true)
}

fn block_binds(b: &crate::parse::Block, n: &str, d: u32, items: bool) -> bool {
    if d > 64 {
        return true;
    }
    b.stmts.iter().any(|s| match s {
        Stmt::Let(p, _, init, els, ..) => pat_binds_name(p, n) || init.as_ref().is_some_and(|x| binds_name_or_item(x, n, d + 1, items))
            || els.as_ref().is_some_and(|b| block_binds(b, n, d + 1, items)),
        Stmt::Expr(x, _) => binds_name_or_item(x, n, d + 1, items),
        Stmt::Item(_) => items,
    })
}

fn binds_name_or_item(e: &Expr, n: &str, d: u32, items: bool) -> bool {
    if d > 64 {
        return true;
    }
    let block = |b: &crate::parse::Block| block_binds(b, n, d, items);
    let binds = |x: &Expr| binds_name_or_item(x, n, d + 1, items);
    match e {
        Expr::Closure(_, ps, _, b, _) => ps.iter().any(|(p, _)| pat_binds_name(p, n)) || binds(b),
        Expr::Let(p, x) => pat_binds_name(p, n) || binds(x),
        Expr::Match(x, arms) => {
            binds(x) || arms.iter().any(|a| pat_binds_name(&a.pat, n) || a.guard.as_ref().is_some_and(binds) || binds(&a.body))
        }
        Expr::For(_, p, it, b) => pat_binds_name(p, n) || binds(it) || block(b),
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => block(b),
        Expr::If(c, t, el) => binds(c) || block(t) || el.as_deref().is_some_and(binds),
        Expr::While(_, c, b) => binds(c) || block(b),
        _ => {
            let mut found = false;
            each_child(e, &mut |c| found = found || binds(c));
            found
        }
    }
}

/// An unexpanded macro can introduce an await, so it also prevents this proof, except a std macro whose arguments
/// cannot (std_macro_cannot_suspend).
pub fn may_suspend(block: &Block) -> bool {
    fn expr_may_suspend(expr: &Expr, depth: usize) -> bool {
        if depth == 0 || matches!(expr, Expr::Macro(path, args, _) if !std_macro_cannot_suspend(path, &args.text))
            || matches!(expr, Expr::Unary(op, ..) if op == "await")
        {
            return true;
        }
        let mut may_suspend = false;
        each_child(expr, &mut |child| may_suspend = may_suspend || expr_may_suspend(child, depth - 1));
        may_suspend
    }
    let mut may_suspend = false;
    block_exprs(block, &mut |expr| may_suspend = may_suspend || expr_may_suspend(expr, 64));
    may_suspend
}

/// A std macro left in the tree (a program's macro_rules are expanded before), `format!("{name}")`, whose arguments
/// name no `await` and invoke no macro (whose expansion could): it expands to no suspension point
fn std_macro_cannot_suspend(path: &crate::parse::Path, args: &str) -> bool {
    !path.global && path.segs.len() == 1
        && matches!(path.segs[0].name.as_str(), "format" | "format_args" | "print" | "println" | "eprint" | "eprintln" | "write"
            | "writeln" | "panic" | "assert" | "assert_eq" | "assert_ne" | "debug_assert" | "debug_assert_eq"
            | "debug_assert_ne" | "unreachable" | "todo" | "unimplemented" | "vec" | "matches")
        && !args.contains("await") && !args.contains('!')
}

pub fn each_child_pub(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    each_child(e, f)
}

/// Whether the body of the closure c calls a method of, or reads a field of, one of its parameters that is a plain
/// binding with no type written (`|x| x.count_ones()`, `|v| v.0`): rustc needs that parameter's type when it checks
/// the body, so one that only a later coercion gives it (to an object of a trait the program implements for
/// callables) is rustc's E0282
pub fn probes_untyped_param(c: &Expr) -> bool {
    fn probes(e: &Expr, names: &[&str]) -> bool {
        if let Expr::MethodCall(r, ..) | Expr::Field(r, ..) = e {
            let mut r = r.as_ref();
            while let Expr::Paren(x) = r {
                r = x;
            }
            if let Expr::Path(None, p) = r && let [seg] = p.segs.as_slice() && names.contains(&seg.name.as_str()) {
                return true;
            }
        }
        let mut found = false;
        each_child(e, &mut |x| found = found || probes(x, names));
        found
    }
    let Expr::Closure(_, params, _, body, _) = c else { return false };
    let names: Vec<&str> = params.iter().filter_map(|(p, t)| match p {
        Pat::Ident(_, _, name, None) if t.is_none() => Some(name.as_str()),
        _ => None,
    }).collect();
    !names.is_empty() && probes(body, &names)
}

fn assign_base(e: &Expr) -> Option<String> {
    match e {
        Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => Some(p.segs[0].name.clone()),
        Expr::Field(x, _, _) | Expr::Index(x, _, _) | Expr::Paren(x) | Expr::Unary(_, x, _) => assign_base(x),
        _ => None,
    }
}

fn assigns_in(e: &Expr, caps: &[String]) -> bool {
    match e {
        Expr::Closure(..) => return false,
        Expr::Assign(l, _, _) | Expr::AssignOp(_, l, _, _) if assign_base(l).is_some_and(|n| caps.iter().any(|c| *c == n)) => return true,
        _ => {}
    }
    let mut found = false;
    each_child(e, &mut |c| {
        if !found && assigns_in(c, caps) {
            found = true;
        }
    });
    found
}

// (an assignment to a place rooted at one of caps, or a `&mut` / `&raw mut` of one)
fn mutates_in(e: &Expr, caps: &[String]) -> bool {
    match e {
        Expr::Closure(..) => return false,
        Expr::Ref(true, x) | Expr::RawRef(true, x) if assign_base(x).is_some_and(|n| caps.iter().any(|c| *c == n)) => return true,
        _ => {}
    }
    if assigns_in(e, caps) {
        return true;
    }
    let mut found = false;
    each_child(e, &mut |c| {
        if !found && mutates_in(c, caps) {
            found = true;
        }
    });
    found
}

/// Whether the closure body assigns to the captured variable n or borrows it mutably, at its top level (`n = ..`,
/// `n.f += 1`, `*n = ..`, `&mut n`; not in a nested closure): a closure that holds n by reference holds a `&mut` of
/// it (or a unique borrow). A call of a `&mut self` method on it is not seen (it needs the type). Never where the body
/// binds the name again anywhere (`let mut n = ..; n = ..` is another variable's): the answer is then false, which
/// the auto traits take as "either kind", the rule that holds of both
pub fn mutates_capture(c: &Expr, n: &str) -> bool {
    let Expr::Closure(_, _, _, body, _) = c else { return false };
    !binds_name(body, n, 0) && mutates_in(body, &[n.to_string()])
}

/// Whether the closure body assigns to a captured variable (`r = ..` / `n += 1` / `v.x = ..`)
pub fn assigns_capture(c: &Expr, caps: &[String]) -> bool {
    let Expr::Closure(_, _, _, body, _) = c else { return false };
    assigns_in(body, caps)
}

/// A hash of an expression's shape (the tree's shape and positions; the same whenever the Debug output is)
pub fn expr_hash(e: &Expr) -> u64 {
    let mut h = EHash { h: 0xcbf2_9ce4_8422_2325, memo: false };
    let mut m = crate::fxhash::FxMap::default();
    h.expr_in(e, &mut m);
    h.h
}

/// The same hash, memoizing subexpression hashes by address (use only while the expression is alive)
pub fn expr_hash_memo(e: &Expr, memo: &mut crate::fxhash::FxMap<usize, u64>) -> u64 {
    let mut h = EHash { h: 0xcbf2_9ce4_8422_2325, memo: true };
    h.expr_in(e, memo);
    h.h
}

/// Hash mixed over a tree walk (subexpressions by their own hash, non-expression leaves by their Debug string)
/// (FNV-like: written without traits so zustc can compile it too)
struct EHash {
    h: u64,
    /// Whether to memoize subexpression hashes by address
    memo: bool,
}

impl EHash {
    fn n(&mut self, x: u64) {
        self.h = (self.h ^ x).wrapping_mul(0x0100_0000_01b3);
        self.h ^= self.h >> 29;
    }
    fn s(&mut self, s: &str) {
        for &b in s.as_bytes() {
            self.h = (self.h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        self.n(0xfe);
    }
    fn pos(&mut self, p: &crate::parse::Pos) {
        self.n(((p.line as u64) << 32) | p.col as u64);
    }
    fn span(&mut self, sp: &crate::parse::Span) {
        self.pos(&sp.start);
        self.pos(&sp.at);
    }
    fn ty(&mut self, t: &Ty) {
        let d = format!("{t:?}");
        self.s(&d);
    }
    fn pat(&mut self, p: &Pat) {
        let d = format!("{p:?}");
        self.s(&d);
    }
    fn path(&mut self, p: &Path) {
        self.n(p.global as u64);
        self.pos(&p.pos);
        self.n(p.segs.len() as u64);
        for sg in &p.segs {
            self.s(&sg.name);
            if !sg.args.is_empty() || sg.fn_args.is_some() {
                let d = format!("{:?}{:?}", sg.args, sg.fn_args);
                self.s(&d);
            }
        }
    }
    fn opt_s(&mut self, s: &Option<String>) {
        match s {
            Some(s) => self.s(s),
            None => self.n(0xfd),
        }
    }
    fn sub(&mut self, e: &Expr, memo: &mut crate::fxhash::FxMap<usize, u64>) {
        let k = e as *const Expr as usize;
        if self.memo {
            if let Some(&v) = memo.get(&k) {
                self.n(v);
                return;
            }
        }
        let mut c = EHash { h: 0xcbf2_9ce4_8422_2325, memo: self.memo };
        c.expr_in(e, memo);
        if self.memo {
            memo.insert(k, c.h);
        }
        self.n(c.h);
    }
    fn opt_e(&mut self, e: &Option<Box<Expr>>, memo: &mut crate::fxhash::FxMap<usize, u64>) {
        match e {
            Some(e) => self.sub(e, memo),
            None => self.n(0xfd),
        }
    }
    fn block(&mut self, b: &Block, memo: &mut crate::fxhash::FxMap<usize, u64>) {
        self.n(0xb0 + b.stmts.len() as u64);
        if let Some(edition) = b.spos.edition() {
            self.n(0xaffd);
            self.n(edition as u64);
        }
        if let Some(index) = b.spos.assignment_index() {
            self.n(0xaffe);
            self.n(index as u64);
        }
        for st in &b.stmts {
            match st {
                Stmt::Let(p, t, e, els, ..) => {
                    self.n(1);
                    self.pat(p);
                    match t {
                        Some(t) => self.ty(t),
                        None => self.n(0xfd),
                    }
                    match e {
                        Some(e) => self.sub(e, memo),
                        None => self.n(0xfd),
                    }
                    match els {
                        Some(b) => self.block(b, memo),
                        None => self.n(0xfd),
                    }
                }
                Stmt::Expr(e, semi) => {
                    self.n(2 + *semi as u64);
                    self.sub(e, memo);
                }
                Stmt::Item(it) => {
                    let d = format!("{it:?}");
                    self.s(&d);
                }
            }
        }
    }
    fn expr_in(&mut self, e: &Expr, memo: &mut crate::fxhash::FxMap<usize, u64>) {
        match e {
            Expr::Lit(l, p) => {
                self.n(1);
                self.s(l);
                self.pos(p);
            }
            Expr::Path(q, p) => {
                self.n(2);
                match q {
                    Some(t) => self.ty(t),
                    None => self.n(0xfd),
                }
                self.path(p);
            }
            Expr::Unary(o, x, sp) => {
                self.n(3);
                self.s(o);
                self.sub(x, memo);
                self.span(sp);
            }
            Expr::Binary(o, l, r, sp) => {
                self.n(4);
                self.s(o);
                self.sub(l, memo);
                self.sub(r, memo);
                self.span(sp);
            }
            Expr::Assign(l, r, _) => {
                self.n(5);
                self.sub(l, memo);
                self.sub(r, memo);
            }
            Expr::AssignOp(o, l, r, sp) => {
                self.n(6);
                self.s(o);
                self.sub(l, memo);
                self.sub(r, memo);
                self.span(sp);
            }
            Expr::Call(f, xs) => {
                self.n(7);
                self.sub(f, memo);
                self.n(xs.len() as u64);
                for x in xs {
                    self.sub(x, memo);
                }
            }
            Expr::MethodCall(r, m, ga, xs, sp) => {
                self.n(8);
                self.sub(r, memo);
                self.s(m);
                if !ga.is_empty() {
                    let d = format!("{ga:?}");
                    self.s(&d);
                }
                self.n(xs.len() as u64);
                for x in xs {
                    self.sub(x, memo);
                }
                self.span(sp);
            }
            Expr::Field(x, f, sp) => {
                self.n(9);
                self.sub(x, memo);
                self.s(f);
                self.span(sp);
            }
            Expr::Index(x, i, sp) => {
                self.n(10);
                self.sub(x, memo);
                self.sub(i, memo);
                self.span(sp);
            }
            Expr::Range(a, b, inc) => {
                self.n(11 + ((*inc as u64) << 8));
                self.opt_e(a, memo);
                self.opt_e(b, memo);
            }
            Expr::Ref(m, x) => {
                self.n(12 + ((*m as u64) << 8));
                self.sub(x, memo);
            }
            Expr::RawRef(m, x) => {
                self.n(13 + ((*m as u64) << 8));
                self.sub(x, memo);
            }
            Expr::Cast(x, t) => {
                self.n(14);
                self.sub(x, memo);
                self.ty(t);
            }
            Expr::Block(l, u, b) => {
                self.n(15 + ((*u as u64) << 8));
                self.opt_s(l);
                self.block(b, memo);
            }
            Expr::Const(b) => {
                self.n(16);
                self.block(b, memo);
            }
            Expr::If(c, t, f) => {
                self.n(17);
                self.sub(c, memo);
                self.block(t, memo);
                self.opt_e(f, memo);
            }
            Expr::Let(p, x) => {
                self.n(18);
                self.pat(p);
                self.sub(x, memo);
            }
            Expr::Match(x, arms) => {
                self.n(19);
                self.sub(x, memo);
                self.n(arms.len() as u64);
                for a in arms {
                    self.pat(&a.pat);
                    match &a.guard {
                        Some(g) => self.sub(g, memo),
                        None => self.n(0xfd),
                    }
                    self.sub(&a.body, memo);
                }
            }
            Expr::While(l, c, b) => {
                self.n(20);
                self.opt_s(l);
                self.sub(c, memo);
                self.block(b, memo);
            }
            Expr::Loop(l, b) => {
                self.n(21);
                self.opt_s(l);
                self.block(b, memo);
            }
            Expr::For(l, p, x, b) => {
                self.n(22);
                self.opt_s(l);
                self.pat(p);
                self.sub(x, memo);
                self.block(b, memo);
            }
            Expr::Break(l, x, _) => {
                self.n(23);
                self.opt_s(l);
                self.opt_e(x, memo);
            }
            Expr::Continue(l, _) => {
                self.n(24);
                self.opt_s(l);
            }
            Expr::Return(x, _) => {
                self.n(25);
                self.opt_e(x, memo);
            }
            Expr::Closure(mv, ps, rt, body, _) => {
                self.n(26 + ((*mv as u64) << 8));
                self.n(ps.len() as u64);
                for (p, t) in ps {
                    self.pat(p);
                    match t {
                        Some(t) => self.ty(t),
                        None => self.n(0xfd),
                    }
                }
                match rt {
                    Some(t) => self.ty(t),
                    None => self.n(0xfd),
                }
                self.sub(body, memo);
            }
            Expr::Tuple(xs) | Expr::Array(xs) => {
                self.n(if matches!(e, Expr::Tuple(..)) { 27 } else { 28 });
                self.n(xs.len() as u64);
                for x in xs {
                    self.sub(x, memo);
                }
            }
            Expr::Repeat(x, n) => {
                self.n(29);
                self.sub(x, memo);
                self.sub(n, memo);
            }
            Expr::Struct(p, fs, rest) => {
                self.n(30);
                self.path(p);
                self.n(fs.len() as u64);
                for (f, x) in fs {
                    self.s(f);
                    self.sub(x, memo);
                }
                self.opt_e(rest, memo);
            }
            Expr::Macro(p, g, sp) => {
                self.n(31);
                self.path(p);
                self.s(g);
                self.span(sp);
            }
            Expr::Try(x) => {
                self.n(32);
                self.sub(x, memo);
            }
            Expr::Paren(x) => {
                self.n(33);
                self.sub(x, memo);
            }
            Expr::StructRest(pos) => {
                self.n(34);
                self.pos(pos);
            }
        }
    }
}

/// The pattern binds a part of the value by value (`x`, `Some(x)`), not only by reference or not at all
/// Whether p binds a part of what it matches by `ref mut` (a mutable borrow of it)
pub fn binds_ref_mut(p: &Pat) -> bool {
    match p {
        Pat::Ident(by_ref, m, _, sub) => (*by_ref && *m) || sub.as_deref().is_some_and(binds_ref_mut),
        Pat::Ref(_, q) => binds_ref_mut(q),
        Pat::Or(v, _) | Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) => v.iter().any(binds_ref_mut),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| binds_ref_mut(&f.1)),
        _ => false,
    }
}

pub fn binds_by_value(p: &Pat) -> bool {
    match p {
        Pat::Ident(by_ref, _, n, sub) => {
            (!*by_ref && n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && n != "_") || sub.as_deref().is_some_and(binds_by_value)
        }
        Pat::Ref(_, q) => binds_by_value(q),
        Pat::Or(v, _) | Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) => v.iter().any(binds_by_value),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| binds_by_value(&f.1)),
        _ => false,
    }
}

/// Straight-line stores overwritten before the binding is read. Count a use
/// in any branch, closure or loop as a possible read. Only a direct assignment
/// to the local kills its old value, never a write through a place projection.
pub fn overwritten_locals(body: &Block) -> Vec<(Pos, String)> {
    let mut pending = crate::fxhash::FxMap::<String, Option<Pos>>::default();
    let mut dead = vec![];
    for stmt in &body.stmts {
        match stmt {
            Stmt::Let(pat, _, init, els, pos) => {
                if let Some(value) = init {
                    for name in used_vars(value) {
                        if let Some(store) = pending.get_mut(&name) { *store = None; }
                    }
                }
                if els.is_some() {
                    pending.clear();
                }
                let mut shadowed = vec![];
                pat_idents(pat, &mut shadowed);
                for name in shadowed {
                    pending.remove(&name);
                }
                if let Pat::Ident(false, true, name, None) = pat
                    && !name.starts_with('_')
                {
                    pending.insert(name.clone(), init.as_ref().map(|value| {
                        let at = crate::parse::expr_pos(value);
                        if at.line == 0 { *pos } else { at }
                    }));
                }
            }
            Stmt::Expr(Expr::Assign(lhs, rhs, _), _) if matches!(&**lhs, Expr::Path(None, _)) => {
                let Expr::Path(None, path) = &**lhs else { unreachable!() };
                for name in used_vars(rhs) {
                    if let Some(store) = pending.get_mut(&name) { *store = None; }
                }
                if let Some(name) = assign_base(lhs)
                    && let Some(store) = pending.get_mut(&name)
                    && let Some(pos) = store.replace(path.pos)
                {
                    dead.push((pos, name));
                }
            }
            Stmt::Expr(value, _) => {
                for name in used_vars(value) {
                    if let Some(store) = pending.get_mut(&name) { *store = None; }
                }
            }
            Stmt::Item(_) => {}
        }
    }
    dead
}

/// `#![deny(unused_variables)]`: the bindings (and parameters) that nothing after them reads, parameters first and
/// then in order, with the position of each one's `let` (None for a parameter). Names starting with `_` and the
/// compiler's own `__exr_` ones are not reported. The flag identifies a by-value `mut` binding.
pub fn unused_bindings(params: &[&Pat], body: &Block) -> Vec<(Option<Pos>, String, bool)> {
    fn names(p: &Pat, out: &mut Vec<(String, bool)>) {
        match p {
            Pat::Ident(r, m, n, sub) => {
                out.push((n.clone(), *m && !*r));
                if let Some(s) = sub {
                    names(s, out);
                }
            }
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Slice(ps) => ps.iter().for_each(|q| names(q, out)),
            Pat::Ref(_, q) => names(q, out),
            Pat::Struct(_, fs, _) => fs.iter().for_each(|(_, q)| names(q, out)),
            // (an or-pattern binds the same names in every alternative: the first's)
            Pat::Or(ps, _) => ps.iter().take(1).for_each(|q| names(q, out)),
            _ => {}
        }
    }
    fn reportable(n: &str) -> bool {
        !n.starts_with('_') && n.chars().next().is_some_and(|c| c.is_lowercase())
    }
    // (where an expression starts, when its first part says; else line 0)
    fn expr_pos(e: &Expr) -> Pos {
        match e {
            Expr::Path(_, p) => p.pos,
            Expr::Lit(_, p) => *p,
            Expr::Call(x, _) | Expr::Ref(_, x) | Expr::Paren(x) | Expr::Range(Some(x), _, _) => expr_pos(x),
            Expr::MethodCall(.., s) | Expr::Binary(.., s) | Expr::Field(_, _, s) | Expr::Macro(_, _, s) | Expr::Index(_, _, s) => s.start,
            _ => Pos::default(),
        }
    }
    fn block(b: &Block, found: &mut Vec<(Pos, String, bool)>) {
        for (i, s) in b.stmts.iter().enumerate() {
            if let Stmt::Let(p, _, init, els, pos) = s {
                let mut ns = vec![];
                names(p, &mut ns);
                if ns.iter().any(|(n, _)| reportable(n)) {
                    let rest = Expr::Block(None, false, Block { stmts: b.stmts[i + 1..].to_vec(), spos: b.spos.shifted(i + 1, -(i as isize + 1)) });
                    let fv = used_vars(&rest);
                    for (n, m) in ns.iter().filter(|(n, _)| reportable(n)) {
                        if !fv.contains(n) {
                            found.push((*pos, n.clone(), *m));
                        }
                    }
                }
                if let Some(e) = init {
                    expr(e, found);
                }
                if let Some(eb) = els {
                    block(eb, found);
                }
            } else if let Stmt::Expr(e, _) = s {
                expr(e, found);
            }
        }
    }
    // (the `let`s of a condition: `if let p = x && let q = y`)
    fn let_parts<'a>(c: &'a Expr, out: &mut Vec<(&'a Pat, &'a Expr)>) {
        match c {
            Expr::Let(p, x) => out.push((p, x)),
            Expr::Binary(op, l, r, _) if op == "&&" => {
                let_parts(l, out);
                let_parts(r, out);
            }
            _ => {}
        }
    }
    // (an `if let` / `while let` / guard's bindings that neither its condition nor `body` reads, at the scrutinee)
    fn cond_lets(c: &Expr, body: &dyn Fn() -> Vec<String>, found: &mut Vec<(Pos, String, bool)>) {
        let mut ls = vec![];
        let_parts(c, &mut ls);
        if ls.is_empty() {
            return;
        }
        let mut fv = body();
        fv.extend(used_vars(c));
        for (p, x) in ls {
            let mut ns = vec![];
            names(p, &mut ns);
            let at = Some(crate::parse::pat_pos(p)).filter(|q| q.line > 0).unwrap_or_else(|| expr_pos(x));
            if at.line > 0 {
                found.extend(ns.into_iter().filter(|(n, _)| reportable(n) && !fv.contains(n)).map(|(n, m)| (at, n, m)));
            }
        }
    }
    fn expr(e: &Expr, found: &mut Vec<(Pos, String, bool)>) {
        match e {
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => block(b, found),
            Expr::If(c, t, els) => {
                cond_lets(c, &|| used_vars(&Expr::Block(None, false, t.clone())), found);
                expr(c, found);
                block(t, found);
                if let Some(x) = els {
                    expr(x, found);
                }
            }
            Expr::While(_, c, b) => {
                cond_lets(c, &|| used_vars(&Expr::Block(None, false, b.clone())), found);
                expr(c, found);
                block(b, found);
            }
            Expr::For(_, p, x, b) => {
                expr(x, found);
                // (the loop's pattern: a binding the body never reads, at the iterator, on the `for`'s line)
                let mut ns = vec![];
                names(p, &mut ns);
                let fv = used_vars(&Expr::Block(None, false, b.clone()));
                let at = expr_pos(x);
                if at.line > 0 {
                    found.extend(ns.into_iter().filter(|(n, _)| reportable(n) && !fv.contains(n)).map(|(n, m)| (at, n, m)));
                }
                block(b, found);
            }
            // (a `match` arm's bindings its guard and body never read, at the arm's pattern)
            Expr::Match(x, arms) => {
                expr(x, found);
                for a in arms {
                    let mut ns = vec![];
                    names(&a.pat, &mut ns);
                    if ns.iter().any(|(n, _)| reportable(n)) {
                        let mut fv = used_vars(&a.body);
                        if let Some(g) = &a.guard {
                            fv.extend(used_vars(g));
                        }
                        found.extend(ns.into_iter().filter(|(n, _)| reportable(n) && !fv.contains(n)).map(|(n, m)| (a.pos, n, m)));
                    }
                    if let Some(g) = &a.guard {
                        cond_lets(g, &|| used_vars(&a.body), found);
                        expr(g, found);
                    }
                    expr(&a.body, found);
                }
            }
            // (a closure's parameters its body never reads, at the closure)
            Expr::Closure(_, ps, _, b, pos) => {
                let fv = used_vars(b);
                for (p, _) in ps {
                    let mut ns = vec![];
                    names(p, &mut ns);
                    found.extend(ns.into_iter().filter(|(n, _)| reportable(n) && !fv.contains(n)).map(|(n, m)| (*pos, n, m)));
                }
                expr(b, found);
            }
            Expr::Macro(..) => {}
            _ => each_child(e, &mut |c| expr(c, found)),
        }
    }
    let mut found = vec![];
    block(body, &mut found);
    let fv = used_vars(&Expr::Block(None, false, body.clone()));
    let mut ps = vec![];
    params.iter().for_each(|p| names(p, &mut ps));
    found.sort_by_key(|(p, _, _)| (p.line, p.col));
    ps.into_iter().filter(|(n, _)| reportable(n) && !fv.contains(n)).map(|(n, m)| (None, n, m)).chain(found.into_iter().map(|(p, n, m)| (Some(p), n, m))).collect()
}

/// Names a pattern binds, using known value paths to distinguish bare names.
pub fn pattern_binding_names(p: &Pat, is_value_path: &dyn Fn(&str) -> bool, out: &mut Vec<String>) {
    match p {
        Pat::Ident(r, m, n, sub) => {
            let path_like = sub.is_none() && !*r && !*m && is_value_path(n);
            if !path_like {
                out.push(n.clone());
            }
            if let Some(s) = sub {
                pattern_binding_names(s, is_value_path, out);
            }
        }
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Slice(ps) | Pat::Or(ps, _) =>
            ps.iter().for_each(|q| pattern_binding_names(q, is_value_path, out)),
        Pat::Ref(_, q) => pattern_binding_names(q, is_value_path, out),
        Pat::Struct(_, fs, _) => fs.iter().for_each(|(_, q)| pattern_binding_names(q, is_value_path, out)),
        _ => {}
    }
}

/// Every `let` binding with its statement's position, using known value paths to distinguish bare names.
pub fn let_bindings(body: &Block, is_value_path: &dyn Fn(&str) -> bool) -> Vec<(Pos, String)> {
    fn block(b: &Block, is_value_path: &dyn Fn(&str) -> bool, out: &mut Vec<(Pos, String)>) {
        for s in &b.stmts {
            match s {
                Stmt::Let(p, _, init, els, pos) => {
                    let mut ns = vec![];
                    pattern_binding_names(p, is_value_path, &mut ns);
                    out.extend(ns.into_iter().map(|n| (*pos, n)));
                    if let Some(e) = init {
                        expr(e, is_value_path, out);
                    }
                    if let Some(eb) = els {
                        block(eb, is_value_path, out);
                    }
                }
                Stmt::Expr(e, _) => expr(e, is_value_path, out),
                Stmt::Item(_) => {}
            }
        }
    }
    fn expr(e: &Expr, is_value_path: &dyn Fn(&str) -> bool, out: &mut Vec<(Pos, String)>) {
        match e {
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => block(b, is_value_path, out),
            Expr::If(c, t, els) => {
                expr(c, is_value_path, out);
                block(t, is_value_path, out);
                if let Some(x) = els {
                    expr(x, is_value_path, out);
                }
            }
            Expr::While(_, c, b) => {
                expr(c, is_value_path, out);
                block(b, is_value_path, out);
            }
            Expr::For(_, _, x, b) => {
                expr(x, is_value_path, out);
                block(b, is_value_path, out);
            }
            Expr::Macro(..) => {}
            _ => each_child(e, &mut |c| expr(c, is_value_path, out)),
        }
    }
    let mut out = vec![];
    block(body, is_value_path, &mut out);
    out
}

#[cfg(test)]
#[test]
fn destructuring_assignees_do_not_move_captures() {
    let captures = ["value".to_string()];
    for assignment in [
        "(value,) = (String::new(),)",
        "[value] = [String::new()]",
        "Field { value } = Field { value: String::new() }",
    ] {
        let closure = crate::parse::parse_expr(&format!("move || {{ {assignment}; }}")).unwrap();
        assert!(!moves_capture(&closure, &captures), "{assignment}");
    }
    let construction = crate::parse::parse_expr("move || Field { value }").unwrap();
    assert!(moves_capture(&construction, &captures));
}

#[cfg(test)]
#[test]
fn identifies_direct_field_capture_candidates() {
    for (source, expected) in [
        ("|| Constructor { field: state.endpoint }", Some("endpoint")),
        ("move || state.1.read()", Some("1")),
        ("|| { let saved = state.endpoint; let state = saved; state.other }", Some("endpoint")),
        ("|| state.endpoint.read()", Some("endpoint")),
        ("move || (state.first, state.second)", None),
        ("move || (state.first, state)", None),
        ("move || (state.first, format!(\"{state}\"))", None),
        ("move || (state.first, move || state.first)", None),
        ("move |state| state.first", None),
    ] {
        let closure = crate::parse::parse_expr(source).unwrap();
        let captures = owning_field_captures(&closure, &["state".into()]);
        assert_eq!(captures.first().map(|(_, field)| field.as_str()), expected, "{source}");
    }
    let method_call = crate::parse::parse_expr("|| state.endpoint.read()").unwrap();
    assert!(!moves_capture_field(&method_call, "state", "endpoint", &|_, method| method.is_none()));
    assert!(moves_capture_field(&method_call, "state", "endpoint", &|_, method| method.is_none_or(|name| name == "read")));

    let closure = crate::parse::parse_expr("|| (take(state.endpoint), other, pair.right)").unwrap();
    let captures = ["state".to_owned(), "other".to_owned(), "pair".to_owned()];
    assert_eq!(owning_field_captures(&closure, &captures), [(0, "endpoint".to_owned()), (2, "right".to_owned())]);
}

/// x86's unsigned `div` by inline assembly, num-bigint's div_wide: `asm!("div {0:r}", in(reg) d, inout("dx") hi =>
/// rem, inout("ax") lo => quotient, options(..))` (`{0:e}` for 32 bits). The dividend is rdx:rax (edx:eax), the
/// quotient goes to rax, the remainder to rdx. As Rust: a block that divides the wide value and assigns the two
/// places, which inference and the code generator both read in place of the call. None for any other assembly
pub fn asm_div(g: &str) -> Option<String> {
    let inner = strip_delims(g)?;
    let mut parts: Vec<String> = split_top_commas(inner)?.into_iter().map(|p| p.trim().to_string()).collect();
    if parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    let (template, operands) = parts.split_first()?;
    // (a macro_rules! call that gives the template, `div!()`, is expanded in parentheses and braces: `({ "div {0:r}" })`)
    let mut template = template.as_str();
    while let Some(t) = template.strip_prefix('(').and_then(|t| t.strip_suffix(')'))
        .or_else(|| template.strip_prefix('{').and_then(|t| t.strip_suffix('}')))
    {
        template = t.trim();
    }
    let template = template.strip_prefix('"')?.strip_suffix('"')?;
    let mut words = template.split_ascii_whitespace();
    if words.next()? != "div" {
        return None;
    }
    let (bits, out, wide) = match words.next()? {
        // (not a bare `{0}`, whose width is the operand's type, unknown here)
        "{0:r}" => (64, "u64", "u128"),
        "{0:e}" => (32, "u32", "u64"),
        _ => return None,
    };
    if words.next().is_some() {
        return None;
    }
    let (mut divisor, mut high, mut low) = (None, None, None);
    for (i, part) in operands.iter().enumerate() {
        if let Some(list) = part.strip_prefix("options") {
            let list = list.trim().strip_prefix('(')?.strip_suffix(')')?;
            // (a division writes the flags)
            if !list.split(',').map(str::trim).all(|o| matches!(o, "pure" | "nomem" | "nostack" | "readonly" | "")) {
                return None;
            }
            continue;
        }
        let (dir, rest) = part.split_once('(')?;
        let (class, expression) = rest.split_once(')')?;
        let expression = expression.trim();
        // (an operand with a block or a closure is no div_wide's; a bare `=>` below is the operand's arrow)
        if expression.contains(['{', '|']) || expression.is_empty() {
            return None;
        }
        match (dir.trim(), class.trim()) {
            ("in", "reg") if i == 0 && !expression.contains("=>") => divisor = Some(expression.to_string()),
            ("inout" | "inlateout", register) => {
                let (input, output) = expression.split_once("=>")?;
                let (input, output) = (input.trim().to_string(), output.trim().to_string());
                if input.is_empty() || output.is_empty() || output == "_" {
                    return None;
                }
                match register {
                    "\"dx\"" | "\"edx\"" | "\"rdx\"" if high.is_none() => high = Some((input, output)),
                    "\"ax\"" | "\"eax\"" | "\"rax\"" if low.is_none() => low = Some((input, output)),
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    let (d, (hi, rem), (lo, quotient)) = (divisor?, high?, low?);
    Some(format!(
        "{{ let __zust_asm_n = ((({hi}) as {out} as {wide}) << {bits}) | (({lo}) as {out} as {wide}); \
         let __zust_asm_d = ({d}) as {out} as {wide}; \
         {rem} = (__zust_asm_n % __zust_asm_d) as {out}; {quotient} = (__zust_asm_n / __zust_asm_d) as {out}; }}"
    ))
}

/// x86's SSE2 vector instructions by inline assembly on `xmm_reg` operands, constant_time_eq's `cmpeq_epi8`,
/// `and_si128` and `movemask_epi8` (`pcmpeqb {a}, {b}` with `a = inlateout(xmm_reg) a => c`, or the AVX form
/// `vpcmpeqb {c}, {a}, {b}` with `c = lateout(xmm_reg) c`; `pmovmskb {mask:e}, {a}` into a `reg`): the Rust block that
/// assigns the output the intrinsic of the same instruction gives, `{ c = _mm_cmpeq_epi8(a, b); }`, as the code
/// generator lowers it and inference reads it. Only `pure` and `nomem` ones, which touch nothing but their operands
pub fn asm_sse2(g: &str) -> Option<String> {
    let inner = strip_delims(g)?;
    let mut parts: Vec<String> = split_top_commas(inner)?.into_iter().map(|p| p.trim().to_string()).collect();
    if parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    let (template, operands) = parts.split_first()?;
    let template = template.strip_prefix('"')?.strip_suffix('"')?;
    let (instruction, written) = template.trim().split_once(char::is_whitespace)?;
    let (vex, base) = match instruction.strip_prefix('v') {
        Some(base) => (true, base),
        None => (false, instruction),
    };
    let intrinsic = match base {
        "pcmpeqb" => "_mm_cmpeq_epi8",
        "pcmpeqw" => "_mm_cmpeq_epi16",
        "pcmpeqd" => "_mm_cmpeq_epi32",
        "pand" => "_mm_and_si128",
        "por" => "_mm_or_si128",
        "pxor" => "_mm_xor_si128",
        "paddb" => "_mm_add_epi8",
        "psubb" => "_mm_sub_epi8",
        "pmovmskb" => "_mm_movemask_epi8",
        _ => return None,
    };
    // (each operand: its name (or position), whether it is read and written, its register class, and its input and
    // output expressions)
    struct Operand {
        name: String,
        input: Option<String>,
        output: Option<String>,
        xmm: bool,
    }
    let mut ops: Vec<Operand> = vec![];
    let mut pure = (false, false);
    for (i, part) in operands.iter().enumerate() {
        if let Some(list) = part.strip_prefix("options") {
            let list = list.trim().strip_prefix('(')?.strip_suffix(')')?;
            for o in list.split(',').map(str::trim) {
                match o {
                    "pure" => pure.0 = true,
                    "nomem" => pure.1 = true,
                    "nostack" | "preserves_flags" | "" => {}
                    _ => return None,
                }
            }
            continue;
        }
        let (name, rest) = match part.split_once('=') {
            Some((n, r)) if n.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !r.starts_with('>') => {
                (n.trim().to_string(), r.trim())
            }
            _ => (i.to_string(), part.as_str()),
        };
        let (dir, rest) = rest.split_once('(')?;
        let (class, expression) = rest.split_once(')')?;
        let expression = expression.trim();
        if expression.is_empty() || expression.contains(['{', '|', ';']) {
            return None;
        }
        let xmm = match class.trim() {
            "xmm_reg" => true,
            "reg" => false,
            _ => return None,
        };
        let (input, output) = match dir.trim() {
            "in" if !expression.contains("=>") => (Some(expression.to_string()), None),
            "out" | "lateout" if !expression.contains("=>") => (None, Some(expression.to_string())),
            "inout" | "inlateout" => match expression.split_once("=>") {
                Some((a, b)) => (Some(a.trim().to_string()), Some(b.trim().to_string())),
                None => (Some(expression.to_string()), Some(expression.to_string())),
            },
            _ => return None,
        };
        if output.as_deref().is_some_and(|o| o.is_empty() || o == "_") || input.as_deref().is_some_and(str::is_empty) {
            return None;
        }
        ops.push(Operand { name, input, output, xmm });
    }
    if pure != (true, true) {
        return None;
    }
    // (the template's operands, `{c}` / `{0}` / `{mask:e}`, in order)
    let refs: Vec<(&str, &str)> = written.split(',').map(|w| {
        let w = w.trim().strip_prefix('{')?.strip_suffix('}')?;
        Some(w.split_once(':').unwrap_or((w, "")))
    }).collect::<Option<_>>()?;
    let op = |r: &(&str, &str)| ops.iter().find(|o| o.name == r.0);
    let path = format!("::core::arch::x86_64::{intrinsic}");
    let (output, call) = match (base, vex, refs.as_slice()) {
        // (a mask of a vector's bytes' top bits, into a general register: `{mask:e}` or `{mask:r}`, or a bare one)
        ("pmovmskb", _, [d, s]) if matches!(d.1, "" | "e" | "r") && s.1.is_empty() => {
            let (d, s) = (op(d)?, op(s)?);
            if d.xmm || !s.xmm || d.input.is_some() || s.output.is_some() {
                return None;
            }
            (d.output.clone()?, format!("{path}({}) as _", s.input.clone()?))
        }
        ("pmovmskb", ..) => return None,
        // (the SSE2 form: the first operand is read and written)
        (_, false, [d, s]) if d.1.is_empty() && s.1.is_empty() => {
            let (d, s) = (op(d)?, op(s)?);
            if !d.xmm || !s.xmm || s.output.is_some() {
                return None;
            }
            (d.output.clone()?, format!("{path}({}, {})", d.input.clone()?, s.input.clone()?))
        }
        // (the AVX form: a destination written only, from the other two)
        (_, true, [d, a, b]) if d.1.is_empty() && a.1.is_empty() && b.1.is_empty() => {
            let (d, a, b) = (op(d)?, op(a)?, op(b)?);
            if !d.xmm || !a.xmm || !b.xmm || d.input.is_some() || a.output.is_some() || b.output.is_some() {
                return None;
            }
            (d.output.clone()?, format!("{path}({}, {})", a.input.clone()?, b.input.clone()?))
        }
        _ => return None,
    };
    // (every operand named in the template, once)
    if ops.iter().any(|o| refs.iter().filter(|r| r.0 == o.name).count() != 1) {
        return None;
    }
    Some(format!("{{ {output} = {call}; }}"))
}

/// The text of a string literal, `"..."` (with its escapes) or raw, `r#"..."#`: an inline assembly's template
fn asm_template_text(lit: &str) -> Option<String> {
    let lit = lit.trim();
    if let Some(raw) = lit.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let fence = "#".repeat(hashes);
        let body = raw[hashes..].strip_prefix('"')?.strip_suffix(&format!("\"{fence}"))?;
        return Some(body.to_string());
    }
    let body = lit.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            '0' => out.push('\0'),
            // (a line continuation: the newline and the next line's leading whitespace go)
            '\n' => {
                let rest: String = chars.collect();
                out.push_str(rest.trim_start());
                return Some(out);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// x86-64 integer instructions by inline assembly on `reg` operands, in Intel syntax, with numeric local labels and
/// jumps (lzma-rust2's decode_direct_bits_x86_64: `shl` / `lea` / `cmp` / `cmovs` .., a `jnz 2b` loop): a Rust block
/// that computes them on 64-bit values with the flags they set (ZF, SF, CF, OF), its basic blocks the arms of a loop
/// over a block counter; inference reads it and the code generator lowers it in place of the call. Only `pure` ones:
/// `nomem`, or `readonly` with loads alone. None for anything else (another register class, a register by its name,
/// a store, an instruction or an operand form it does not know)
pub fn asm_gpr(g: &str) -> Option<String> {
    let inner = strip_delims(g)?;
    let mut parts: Vec<String> = split_top_commas(inner)?.into_iter().map(|p| p.trim().to_string()).collect();
    if parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    let mut template = String::new();
    let mut k = 0;
    while let Some(text) = parts.get(k).and_then(|p| asm_template_text(p)) {
        template.push_str(&text);
        template.push('\n');
        k += 1;
    }
    if k == 0 {
        return None;
    }
    // (each operand: its name (or position), its input and output expressions, or the expression of a `const`)
    struct Operand {
        name: String,
        input: Option<String>,
        output: Option<String>,
        konst: Option<String>,
    }
    let mut ops: Vec<Operand> = vec![];
    let (mut pure, mut nomem, mut readonly) = (false, false, false);
    for part in &parts[k..] {
        if let Some(list) = part.strip_prefix("options") {
            let list = list.trim().strip_prefix('(')?.strip_suffix(')')?;
            for o in list.split(',').map(str::trim) {
                match o {
                    "pure" => pure = true,
                    "nomem" => nomem = true,
                    "readonly" => readonly = true,
                    "nostack" | "preserves_flags" | "" => {}
                    _ => return None,
                }
            }
            continue;
        }
        let (name, rest) = match part.split_once('=') {
            Some((n, r)) if n.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !r.starts_with('>') => {
                (n.trim().to_string(), r.trim())
            }
            _ => (ops.len().to_string(), part.as_str()),
        };
        if let Some(c) = rest.strip_prefix("const").filter(|c| c.starts_with(char::is_whitespace)) {
            ops.push(Operand { name, input: None, output: None, konst: Some(c.trim().to_string()) });
            continue;
        }
        let (dir, rest) = rest.split_once('(')?;
        let (class, expression) = rest.split_once(')')?;
        let expression = expression.trim();
        if class.trim() != "reg" || expression.is_empty() || expression.contains(['{', '|', ';']) {
            return None;
        }
        let place = |e: &str| (e.trim() != "_").then(|| e.trim().to_string());
        let (input, output) = match dir.trim() {
            "in" if !expression.contains("=>") => (Some(expression.to_string()), None),
            "out" | "lateout" if !expression.contains("=>") => (None, place(expression)),
            "inout" | "inlateout" => match expression.split_once("=>") {
                Some((a, b)) => (Some(a.trim().to_string()), place(b)),
                None => (Some(expression.to_string()), Some(expression.to_string())),
            },
            _ => return None,
        };
        if input.as_deref().is_some_and(|i| i.is_empty() || i == "_") {
            return None;
        }
        ops.push(Operand { name, input, output, konst: None });
    }
    if !pure || !(nomem || readonly) {
        return None;
    }
    // (an instruction's operand: a register operand at a width, an immediate (a literal or a `const` operand's
    // expression), memory of a size at an address (a sum of registers, scaled registers and immediates), a label)
    enum Arg {
        Reg(usize, u32),
        Imm(String),
        Mem(Option<u32>, String),
        Label(u32, bool),
    }
    let reg_or_imm = |text: &str| -> Option<Arg> {
        let t = text.trim();
        if let Some(body) = t.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
            let (name, modifier) = body.split_once(':').unwrap_or((body, ""));
            let i = ops.iter().position(|o| o.name == name)?;
            if let Some(c) = &ops[i].konst {
                return modifier.is_empty().then(|| Arg::Imm(format!("(({c}) as i64 as u64)")));
            }
            let width = match modifier {
                "" | "r" => 64,
                "e" => 32,
                _ => return None,
            };
            return Some(Arg::Reg(i, width));
        }
        let digits = t.replace('_', "");
        let value = match digits.strip_prefix("0x") {
            Some(hex) => i64::from_str_radix(hex, 16).ok()?,
            None => digits.parse::<i64>().ok()?,
        };
        Some(Arg::Imm(format!("({value}i64 as u64)")))
    };
    let parse_arg = |text: &str| -> Option<Arg> {
        let t = text.trim();
        let (size, rest) = match t.split_once(" ptr ") {
            Some((size, rest)) => (Some(match size.trim() {
                "byte" => 8,
                "word" => 16,
                "dword" => 32,
                "qword" => 64,
                _ => return None,
            }), rest.trim()),
            None => (None, t),
        };
        if let Some(address) = rest.strip_prefix('[').and_then(|a| a.strip_suffix(']')) {
            let mut sum = String::from("0u64");
            let spaced = address.replace('-', "+-");
            for term in spaced.split('+').map(str::trim).filter(|t| !t.is_empty()) {
                let (negative, term) = match term.strip_prefix('-') {
                    Some(t) => (true, t.trim()),
                    None => (false, term),
                };
                let (base, scale) = match term.split_once('*') {
                    Some((b, s)) => (b.trim(), Some(s.trim().parse::<u64>().ok()?)),
                    None => (term, None),
                };
                // (a 32-bit register too: `lea {r:e}, [{r:e} + 1]`, the address of its low half)
                let value = match reg_or_imm(base)? {
                    Arg::Reg(i, 64) => format!("__zxr{i}"),
                    Arg::Reg(i, _) => format!("(__zxr{i} & 0xffff_ffffu64)"),
                    Arg::Imm(v) => v,
                    _ => return None,
                };
                let value = match scale {
                    Some(s) => format!("({value}).wrapping_mul({s})"),
                    None => value,
                };
                sum = if negative { format!("({sum}).wrapping_sub({value})") } else { format!("({sum}).wrapping_add({value})") };
            }
            return Some(Arg::Mem(size, sum));
        }
        if size.is_some() {
            return None;
        }
        if let Some(n) = t.strip_suffix('b').or_else(|| t.strip_suffix('f')).and_then(|n| n.parse::<u32>().ok()) {
            return Some(Arg::Label(n, t.ends_with('f')));
        }
        reg_or_imm(t)
    };
    // (the template's items: a label's definition or an instruction)
    enum Item {
        Label(u32),
        Insn(String, Vec<Arg>),
    }
    let mut items = vec![];
    for line in template.lines() {
        let line = line.split("//").next().unwrap_or("").split('#').next().unwrap_or("");
        for stmt in line.split(';') {
            let mut stmt = stmt.trim();
            while let Some((label, rest)) = stmt.split_once(':').filter(|(l, _)| !l.is_empty() && l.trim().chars().all(|c| c.is_ascii_digit())) {
                items.push(Item::Label(label.trim().parse().ok()?));
                stmt = rest.trim();
            }
            if stmt.is_empty() {
                continue;
            }
            let (mnemonic, rest) = stmt.split_once(char::is_whitespace).unwrap_or((stmt, ""));
            let mut args = vec![];
            if !rest.trim().is_empty() {
                for a in rest.split(',') {
                    args.push(parse_arg(a)?);
                }
            }
            items.push(Item::Insn(mnemonic.to_ascii_lowercase(), args));
        }
    }
    // (each label's block: a new block at each definition)
    let mut block_of_item = vec![0usize; items.len()];
    let mut blocks = 1;
    for (i, item) in items.iter().enumerate() {
        if matches!(item, Item::Label(_)) {
            blocks += 1;
        }
        block_of_item[i] = blocks - 1;
    }
    let target = |at: usize, n: u32, forward: bool| -> Option<usize> {
        let found = if forward {
            (at + 1..items.len()).find(|&j| matches!(items[j], Item::Label(m) if m == n))
        } else {
            (0..at).rev().find(|&j| matches!(items[j], Item::Label(m) if m == n))
        };
        found.map(|j| block_of_item[j])
    };
    let mask = |w: u32| if w == 32 { "0xffff_ffffu64" } else { "u64::MAX" };
    let read = |a: &Arg, w: u32| -> Option<String> {
        Some(match a {
            Arg::Reg(i, rw) => if *rw == 32 { format!("(__zxr{i} & 0xffff_ffffu64)") } else { format!("__zxr{i}") },
            Arg::Imm(v) => format!("({v} & {})", mask(w)),
            Arg::Mem(size, address) => {
                if nomem {
                    return None;
                }
                match size.unwrap_or(w) {
                    8 => format!("(*(({address}) as *const u8) as u64)"),
                    16 => format!("(::core::ptr::read_unaligned(({address}) as *const u16) as u64)"),
                    32 => format!("(::core::ptr::read_unaligned(({address}) as *const u32) as u64)"),
                    64 => format!("::core::ptr::read_unaligned(({address}) as *const u64)"),
                    _ => return None,
                }
            }
            Arg::Label(..) => return None,
        })
    };
    let cond = |cc: &str| -> Option<&'static str> {
        Some(match cc {
            "e" | "z" => "__zxz",
            "ne" | "nz" => "!__zxz",
            "s" => "__zxs",
            "ns" => "!__zxs",
            "b" | "c" | "nae" => "__zxc",
            "ae" | "nb" | "nc" => "!__zxc",
            "a" | "nbe" => "(!__zxc && !__zxz)",
            "be" | "na" => "(__zxc || __zxz)",
            "l" | "nge" => "(__zxs != __zxo)",
            "ge" | "nl" => "(__zxs == __zxo)",
            "g" | "nle" => "(!__zxz && __zxs == __zxo)",
            "le" | "ng" => "(__zxz || __zxs != __zxo)",
            "o" => "__zxo",
            "no" => "!__zxo",
            _ => return None,
        })
    };
    let flags = |w: u32| format!("__zxz = __r == 0; __zxs = (__r >> {}) & 1 == 1;", w - 1);
    let mut arms: Vec<String> = vec![String::new(); blocks];
    let mut ended = vec![false; blocks];
    for (at, item) in items.iter().enumerate() {
        let Item::Insn(mnemonic, args) = item else { continue };
        let block = block_of_item[at];
        if ended[block] {
            // (after an unconditional jump, nothing reaches the rest of the block)
            continue;
        }
        let dest = |a: &Arg| match a {
            Arg::Reg(i, w) => Some((*i, *w)),
            _ => None,
        };
        let write = |i: usize, w: u32, v: &str| if w == 32 { format!("__zxr{i} = ({v}) & 0xffff_ffffu64;") } else { format!("__zxr{i} = {v};") };
        let m = mnemonic.as_str();
        let stmt = match (m, args.as_slice()) {
            ("nop", []) => String::new(),
            ("mov", [d, s]) => {
                let (i, w) = dest(d)?;
                write(i, w, &read(s, w)?)
            }
            ("movzx", [d, s @ Arg::Mem(Some(8 | 16), _)]) => {
                let (i, w) = dest(d)?;
                write(i, w, &read(s, w)?)
            }
            ("lea", [d, Arg::Mem(None, address)]) => {
                let (i, w) = dest(d)?;
                write(i, w, address)
            }
            ("add" | "sub" | "cmp" | "and" | "or" | "xor" | "test", [d, s]) => {
                let w = match (d, s) {
                    (Arg::Reg(_, w), _) => *w,
                    _ => return None,
                };
                if matches!(s, Arg::Reg(_, sw) if *sw != w) {
                    return None;
                }
                let (a, b) = (read(d, w)?, read(s, w)?);
                let top = w - 1;
                let body = match m {
                    "add" => format!("let __r = __a.wrapping_add(__b) & {mk}; __zxc = __r < __a; __zxo = ((__a ^ __r) & (__b ^ __r)) >> {top} & 1 == 1;", mk = mask(w)),
                    "sub" | "cmp" => format!("let __r = __a.wrapping_sub(__b) & {mk}; __zxc = __a < __b; __zxo = ((__a ^ __b) & (__a ^ __r)) >> {top} & 1 == 1;", mk = mask(w)),
                    "and" | "test" => "let __r = __a & __b; __zxc = false; __zxo = false;".to_string(),
                    "or" => "let __r = __a | __b; __zxc = false; __zxo = false;".to_string(),
                    _ => "let __r = __a ^ __b; __zxc = false; __zxo = false;".to_string(),
                };
                let store = if matches!(m, "cmp" | "test") { String::new() } else { write(dest(d)?.0, w, "__r") };
                format!("{{ let __a = {a}; let __b = {b}; {body} {} {store} }}", flags(w))
            }
            ("inc" | "dec" | "neg" | "not", [d]) => {
                let (i, w) = dest(d)?;
                let a = read(d, w)?;
                let min = format!("(1u64 << {})", w - 1);
                let body = match m {
                    "inc" => format!("let __r = __a.wrapping_add(1) & {mk}; __zxo = __r == {min}; {f}", mk = mask(w), f = flags(w)),
                    "dec" => format!("let __r = __a.wrapping_sub(1) & {mk}; __zxo = __a == {min}; {f}", mk = mask(w), f = flags(w)),
                    "neg" => format!("let __r = 0u64.wrapping_sub(__a) & {mk}; __zxc = __a != 0; __zxo = __a == {min}; {f}", mk = mask(w), f = flags(w)),
                    _ => format!("let __r = !__a & {mk};", mk = mask(w)),
                };
                format!("{{ let __a = {a}; {body} {} }}", write(i, w, "__r"))
            }
            ("shl" | "shr" | "sar", [d, c @ Arg::Imm(_)]) => {
                let (i, w) = dest(d)?;
                let a = read(d, w)?;
                let count = format!("({} & {})", read(c, 64)?, w - 1);
                let (shifted, carry, overflow) = match m {
                    "shl" => ("(__a << __c)".to_string(), format!("(__a >> ({w} - __c)) & 1 == 1"), format!("((__r >> {}) & 1 == 1) != __zxc", w - 1)),
                    "shr" => ("(__a >> __c)".to_string(), "(__a >> (__c - 1)) & 1 == 1".to_string(), format!("(__a >> {}) & 1 == 1", w - 1)),
                    _ => (
                        if w == 32 { "(((__a as u32 as i32) >> __c) as u32 as u64)".to_string() } else { "(((__a as i64) >> __c) as u64)".to_string() },
                        "(__a >> (__c - 1)) & 1 == 1".to_string(),
                        "false".to_string(),
                    ),
                };
                format!("{{ let __a = {a}; let __c = {count}; if __c != 0 {{ let __r = {shifted} & {mk}; __zxc = {carry}; __zxo = {overflow}; {f} {store} }} }}",
                    mk = mask(w), f = flags(w), store = write(i, w, "__r"))
            }
            (cmov, [d, s]) if cmov.starts_with("cmov") => {
                let cc = cond(&cmov[4..])?;
                let (i, w) = dest(d)?;
                if matches!(s, Arg::Reg(_, sw) if *sw != w) || matches!(s, Arg::Imm(_)) {
                    return None;
                }
                let (a, b) = (read(d, w)?, read(s, w)?);
                // (a 32-bit cmov writes the destination's upper half with zeros, moved or not)
                write(i, w, &format!("if {cc} {{ {b} }} else {{ {a} }}"))
            }
            ("jmp", [Arg::Label(n, forward)]) => {
                let t = target(at, *n, *forward)?;
                ended[block] = true;
                format!("__zxp = {t}; continue;")
            }
            (jcc, [Arg::Label(n, forward)]) if jcc.starts_with('j') => {
                let cc = cond(&jcc[1..])?;
                let t = target(at, *n, *forward)?;
                format!("if {cc} {{ __zxp = {t}; continue; }}")
            }
            _ => return None,
        };
        let code = &mut arms[block];
        code.push_str(&stmt);
        code.push(' ');
    }
    let mut out = String::from("{ ");
    for (i, o) in ops.iter().enumerate() {
        if o.konst.is_some() {
            continue;
        }
        match &o.input {
            Some(input) => out.push_str(&format!("let mut __zxr{i}: u64 = ({input}) as u64; ")),
            None => out.push_str(&format!("let mut __zxr{i}: u64 = 0; ")),
        }
    }
    out.push_str("let mut __zxz = false; let mut __zxs = false; let mut __zxc = false; let mut __zxo = false; let mut __zxp: usize = 0; loop { match __zxp { ");
    for (b, arm) in arms.iter().enumerate() {
        let next = if ended[b] { String::new() } else { format!("__zxp = {};", b + 1) };
        out.push_str(&format!("{b} => {{ {arm}{next} }} "));
    }
    out.push_str("_ => break, } } ");
    for (i, o) in ops.iter().enumerate() {
        if let Some(place) = &o.output {
            out.push_str(&format!("{place} = __zxr{i} as _; "));
        }
    }
    out.push_str("let _ = (__zxz, __zxs, __zxc, __zxo); }");
    Some(out)
}

/// The Rust block an inline assembly stands for, where zustc lowers it so (asm_div, asm_sse2, asm_gpr)
pub fn asm_rust(g: &str) -> Option<String> {
    asm_div(g).or_else(|| asm_sse2(g)).or_else(|| asm_gpr(g))
}
