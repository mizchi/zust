//! Where each function runs, and what a build takes. `@js` and `@native` fix a function's side, `@wasm` and `@simd`
//! are Wasm; a function without an attribute runs where its caller does. Everything a function reaches must compile
//! for its side: the only call from one side to another is JS → `@wasm` / `@simd` / `wasm fn`, through the glue.

use crate::analysis::{Diag, Target, sorted};
use crate::ast::{EK, Expr, Item, Only, Pos};
use crate::check::{Callee, Info, subexprs};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Side {
    Js,
    Wasm,
    /// `@native`, and what it calls
    Native,
    /// the other functions of a Rust module (`--emit-rust`)
    Rust,
}

impl Side {
    fn of(it: &Item) -> Option<Side> {
        match it {
            Item::Fn { only: Some(Only::Js), .. } => Some(Side::Js),
            Item::Fn { only: Some(Only::Native), .. } => Some(Side::Native),
            Item::Fn { wasm, simd, .. } if *wasm || *simd => Some(Side::Wasm),
            _ => None,
        }
    }

    /// The side of an exported function without an attribute
    fn of_output(rust: bool) -> Side {
        if rust { Side::Rust } else { Side::Js }
    }

    fn compiled(self) -> &'static str {
        match self {
            Side::Js => "is compiled to JavaScript",
            Side::Wasm => "is compiled to Wasm",
            Side::Native => "is compiled to native code",
            Side::Rust => "is compiled to Rust",
        }
    }
}

enum Use {
    Fn(String),
    Extern(String),
    /// a `wasm fn`
    Raw(String),
    /// a `native fn`
    Native(String),
    Jsx,
}

/// What an expression refers to, in the order of the source (before and after [`crate::ast::desugar_methods`])
fn uses(e: &Expr, info: &Info, out: &mut Vec<(Pos, Use)>) {
    match &e.kind {
        EK::Var(n) => match info.callee.get(&e.id) {
            Some(Callee::Fn) => out.push((e.pos, Use::Fn(n.clone()))),
            Some(Callee::Extern(_)) => out.push((e.pos, Use::Extern(n.clone()))),
            Some(Callee::Wasm) => out.push((e.pos, Use::Raw(n.clone()))),
            Some(Callee::Native) => out.push((e.pos, Use::Native(n.clone()))),
            _ => {}
        },
        EK::Path(t, f) if matches!(info.callee.get(&e.id), Some(Callee::Fn)) => out.push((e.pos, Use::Fn(format!("{t}${f}")))),
        EK::Method(..) => {
            if let Some((f, _)) = info.method_fn.get(&e.id) {
                out.push((e.pos, Use::Fn(f.clone())));
            }
        }
        EK::Jsx(j) => {
            out.push((e.pos, Use::Jsx));
            if info.fns.contains_key(&j.tag) {
                out.push((j.pos, Use::Fn(j.tag.clone())));
            } else if info.externs.contains_key(&j.tag) {
                out.push((j.pos, Use::Extern(j.tag.clone())));
            }
        }
        _ => {}
    }
    for x in subexprs(e) {
        uses(x, info, out);
    }
}

struct Graph<'a> {
    fns: HashMap<&'a str, &'a Item>,
    uses: HashMap<&'a str, Vec<(Pos, Use)>>,
}

impl<'a> Graph<'a> {
    fn new(items: &'a [Item], info: &Info) -> Self {
        let mut g = Graph { fns: HashMap::new(), uses: HashMap::new() };
        for it in items {
            if let Item::Fn { name, body, .. } = it {
                let mut v = vec![];
                uses(body, info, &mut v);
                g.fns.insert(name, it);
                g.uses.insert(name, v);
            }
        }
        g
    }

    /// The functions `from` reach, themselves included, and the externs and `wasm fn`s these use
    fn reach<'s>(&'s self, from: impl IntoIterator<Item = &'s str>) -> HashSet<&'s str> {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut todo: Vec<&str> = from.into_iter().collect();
        while let Some(n) = todo.pop() {
            if !seen.insert(n) {
                continue;
            }
            for (_, u) in self.uses.get(n).into_iter().flatten() {
                match u {
                    Use::Fn(f) | Use::Extern(f) | Use::Raw(f) | Use::Native(f) => todo.push(f),
                    Use::Jsx => {}
                }
            }
        }
        seen
    }
}

fn shown(n: &str) -> String {
    n.replace('$', "::")
}

/// The calls that leave their side, each at its place with the way there. `info`: of a file without errors
pub fn check(items: &[Item], info: &Info, target: Target) -> Vec<Diag> {
    let g = Graph::new(items, info);
    // (all the roots at once, so the way shown is a shortest one)
    let mut from: HashMap<(&str, Side), Option<(&str, Side)>> = HashMap::new();
    let mut todo = VecDeque::new();
    for it in items {
        let Item::Fn { name, public, .. } = it else { continue };
        let root = if target.entries.is_empty() { *public || Side::of(it).is_some() } else { *public && target.entries.contains(name) };
        if root {
            let k = (name.as_str(), Side::of(it).unwrap_or(Side::of_output(target.rust)));
            from.insert(k, None);
            todo.push_back(k);
        }
    }
    let mut errors = vec![];
    while let Some(at @ (name, side)) = todo.pop_front() {
        let way = |last: &str| {
            let mut v = vec![shown(last), shown(name)];
            let mut k = at;
            while let Some(Some(p)) = from.get(&k) {
                v.push(shown(p.0));
                k = *p;
            }
            v.reverse();
            v.join(" → ")
        };
        let mut next = vec![];
        for (pos, u) in &g.uses[name] {
            let me = shown(name);
            let on = side.compiled();
            match u {
                Use::Extern(n) if side != Side::Js => {
                    let n = shown(n);
                    let what = if info.zsc_externs.contains(&n) { format!("`{n}` (imported from another module, so it is JS here):") } else { format!("`{n}`: it is a JavaScript function, and") };
                    errors.push((*pos, format!("calling {what} `{me}` {on} ({})", way(&n))));
                }
                Use::Native(n) if matches!(side, Side::Js | Side::Wasm) => errors.push((*pos, format!("`{n}` is a `native fn`, and `{me}` {on} ({}): only native code calls it", way(n)))),
                Use::Jsx if side != Side::Js => errors.push((*pos, format!("JSX is JavaScript's, and `{me}` {on} ({})", way("JSX")))),
                Use::Fn(n) => {
                    let Some((f, it)) = g.fns.get_key_value(n.as_str()) else { continue };
                    let Item::Fn { is_async, simd, wasm, .. } = it else { continue };
                    let to = Side::of(it);
                    let n = shown(f);
                    let refused = match (side, to) {
                        (Side::Js | Side::Wasm, Some(Side::Native)) => Some(format!("`{n}` is @native, and `{me}` {on} ({}): only native code calls it", way(f))),
                        (Side::Wasm | Side::Native | Side::Rust, Some(Side::Js)) => Some(format!("`{n}` is @js, and `{me}` {on} ({}): only JavaScript calls it", way(f))),
                        (Side::Native, Some(Side::Wasm)) if *simd => {
                            Some(format!("`{n}` is @simd (Wasm only), and `{me}` {on} ({}): write the loop in a function without @simd", way(f)))
                        }
                        (Side::Js, Some(Side::Wasm)) if *wasm && target.js_only => Some(format!("`{n}` is @wasm and requires the Rust backend ({}); remove @wasm to compile it as JavaScript", way(f))),
                        (Side::Wasm | Side::Native | Side::Rust, None) if *is_async => Some(format!("`{n}` is async (JavaScript only), and `{me}` {on} ({})", way(f))),
                        _ => None,
                    };
                    match refused {
                        Some(m) => errors.push((*pos, m)),
                        None => next.push((*f, to.unwrap_or(side))),
                    }
                }
                _ => {}
            }
        }
        for k in next {
            from.entry(k).or_insert_with(|| {
                todo.push_back(k);
                Some(at)
            });
        }
    }
    sorted(errors)
}

/// Keeps what the build takes, after [`crate::ast::desugar_methods`]. With `entries`, what they reach, and only they are
/// exported; without, everything but the other side's functions. Gives the exports (or entries) the output cannot hold:
/// a build refuses these, an editor does not ask
pub fn select(items: &mut Vec<Item>, info: &Info, entries: &[String], rust: bool) -> Vec<Diag> {
    let g = Graph::new(items, info);
    let other = |it: &Item| it.only() == Some(if rust { Only::Js } else { Only::Native }) || !rust && matches!(it, Item::NativeFn { .. });
    let mut errors = vec![];
    for it in items.iter() {
        if let Item::Fn { name, public: true, pos, .. } | Item::NativeFn { name, public: true, pos, .. } = it
            && other(it)
            && (entries.is_empty() || entries.contains(name))
        {
            let (attr, out) = if rust { ("@js", "a Rust module (--emit-rust)") } else { (if matches!(it, Item::NativeFn { .. }) { "a `native fn`" } else { "@native" }, "a JavaScript module") };
            let hint = if entries.is_empty() { ": choose what this build exports with --entry, or leave these out with --no-native-exports" } else { "" };
            errors.push((*pos, format!("`{}` is {attr}: {out} cannot export it{hint}", shown(name))));
        }
    }
    let mut drop: HashSet<String> = HashSet::new();
    let (mut raw, mut native) = (true, rust);
    if entries.is_empty() {
        let others: Vec<&str> = items.iter().filter(|it| other(it)).filter_map(|it| if let Item::Fn { name, .. } | Item::NativeFn { name, .. } = it { Some(name.as_str()) } else { None }).collect();
        if !others.is_empty() {
            let here = |it: &&Item| !other(it) && (Side::of(it).is_some() || matches!(it, Item::Fn { public: true, .. }));
            let kept = g.reach(g.fns.iter().filter(|(_, it)| here(it)).map(|x| *x.0));
            let theirs = g.reach(others.iter().copied());
            for (n, it) in &g.fns {
                // (an unused private function is kept, as in a file without attributes, unless it is the other side's)
                if other(it) || !kept.contains(n) && (theirs.contains(n) || g.reach([*n]).iter().any(|r| others.contains(r))) {
                    drop.insert(n.to_string());
                }
            }
        }
    } else {
        let kept = g.reach(entries.iter().map(|s| s.as_str()));
        // (the Rust of a `wasm fn` may use the file's other Rust items: all of them or none)
        raw = items.iter().any(|it| matches!(it, Item::WasmFn { name, .. } if kept.contains(name.as_str())));
        native &= items.iter().any(|it| matches!(it, Item::NativeFn { name, .. } if kept.contains(name.as_str())));
        for it in items.iter() {
            if let Item::Fn { name, .. } | Item::Extern { name, .. } = it
                && !kept.contains(name.as_str())
            {
                drop.insert(name.clone());
            }
        }
    }
    items.retain_mut(|it| match it {
        Item::Fn { name, public, .. } => {
            *public &= entries.is_empty() || entries.contains(name);
            !drop.contains(name)
        }
        Item::WasmFn { name, public, .. } => {
            *public &= entries.is_empty() || entries.contains(name);
            raw
        }
        Item::NativeFn { name, public, .. } => {
            *public &= entries.is_empty() || entries.contains(name);
            native
        }
        Item::NativeRaw(..) => native,
        Item::Extern { name, .. } => !drop.contains(name),
        Item::WasmRaw(..) => raw,
        _ => true,
    });
    sorted(errors)
}

/// The Rust of the file's native side: its `native fn`s, its `@native` functions and what they reach. None: it has none.
/// An output that leaves them out checks them too
pub fn native_module(items: &[Item], info: &Info) -> Result<Option<crate::lower::Module>, Vec<Diag>> {
    let native = |it: &Item| it.only() == Some(Only::Native) || matches!(it, Item::NativeFn { at: Some(_), .. } | Item::NativeRaw(..));
    if !items.iter().any(native) {
        return Ok(None);
    }
    let g = Graph::new(items, info);
    let kept = g.reach(items.iter().filter(|it| native(it)).filter_map(|it| if let Item::Fn { name, .. } | Item::NativeFn { name, .. } = it { Some(name.as_str()) } else { None }));
    let raw = items.iter().any(|it| matches!(it, Item::WasmFn { name, .. } if kept.contains(name.as_str())));
    let kept = |it: &&Item| match it {
        Item::Fn { name, .. } => kept.contains(name.as_str()),
        Item::WasmFn { .. } | Item::WasmRaw(..) => raw,
        _ => true,
    };
    let items: Vec<Item> = items.iter().filter(kept).cloned().collect();
    crate::lower::rust_module(&items, info).map(Some).map_err(sorted)
}

/// The errors of [`native_module`]
pub fn native_errors(items: &[Item], info: &Info) -> Vec<Diag> {
    native_module(items, info).err().unwrap_or_default()
}
