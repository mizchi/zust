//! Where each function runs, and what a build takes. `@js` and `@native` fix a function's side, `@wasm` and `@simd`
//! are Wasm; a function without an attribute runs where its caller does. Everything a function reaches must compile
//! for its side: the only call from one side to another is JS → `@wasm` / `@simd` / `wasm fn`, through the glue.

use crate::analysis::{Diag, Target, sorted};
use crate::ast::{EK, Expr, Item, Only, Pos};
use crate::check::{Callee, Info, subexprs};
use crate::link::{Files, Linked};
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

/// Does the file hold what runs in native code only
pub fn has_native(items: &[Item]) -> bool {
    items.iter().any(is_native)
}

fn is_native(it: &Item) -> bool {
    it.only() == Some(Only::Native) || matches!(it, Item::NativeFn { at: Some(_), .. } | Item::NativeRaw(..))
}

/// The calls that leave their side, each at its place with the way there. `info`: of a file without errors.
/// `files`: the file is linked with those it imports. Then what native code calls there is looked into; what JavaScript
/// calls is another module, checked when it is compiled
pub fn check(items: &[Item], info: &Info, target: Target, files: Option<&Files>) -> Vec<Diag> {
    let file = |pos: Pos| files.map_or(0, |f| f.of(pos));
    let g = Graph::new(items, info);
    // (all the roots at once, so the way shown is a shortest one)
    let mut from: HashMap<(&str, Side), Option<(&str, Side)>> = HashMap::new();
    let mut todo = VecDeque::new();
    for it in items {
        let Item::Fn { name, public, pos, .. } = it else { continue };
        if file(*pos) > 0 {
            continue;
        }
        let root = if target.entries.is_empty() { *public || Side::of(it).is_some() } else { *public && target.entries.contains(name) };
        if root {
            let k = (name.as_str(), Side::of(it).unwrap_or(Side::of_output(target.rust)));
            from.insert(k, None);
            todo.push_back(k);
        }
    }
    let native = |n: &str, me: &str, on: &str, way: &str| format!("`{n}` is @native, and `{me}` {on} ({way}): only native code calls it");
    let imported = |n: &str| format!("`{n}` (imported from another module, so it is JS here):");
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
                Use::Extern(n) if info.zsc_externs.get(n) == Some(&true) => errors.push((*pos, native(n, &me, on, &way(n)))),
                Use::Extern(n) if side != Side::Js => {
                    let n = shown(n);
                    let what = if info.zsc_externs.contains_key(&n) { imported(&n) } else { format!("`{n}`: it is a JavaScript function, and") };
                    errors.push((*pos, format!("calling {what} `{me}` {on} ({})", way(&n))));
                }
                Use::Native(n) if matches!(side, Side::Js | Side::Wasm) => errors.push((*pos, format!("`{n}` is a `native fn`, and `{me}` {on} ({}): only native code calls it", way(n)))),
                Use::Jsx if side != Side::Js => errors.push((*pos, format!("JSX is JavaScript's, and `{me}` {on} ({})", way("JSX")))),
                Use::Fn(n) => {
                    let Some((f, it)) = g.fns.get_key_value(n.as_str()) else { continue };
                    let Item::Fn { is_async, simd, wasm, pos: at_fn, .. } = it else { continue };
                    let other = file(*at_fn) != file(*pos);
                    let to = Side::of(it);
                    let n = shown(f);
                    let refused = match (side, to) {
                        (Side::Js | Side::Wasm, Some(Side::Native)) => Some(native(&n, &me, on, &way(f))),
                        (Side::Wasm, _) if other => Some(format!("calling {} `{me}` {on} ({})", imported(&n), way(f))),
                        (Side::Js, _) if other => continue,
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
/// a build refuses these, an editor does not ask. `files`: as for [`check`]
pub fn select(items: &mut Vec<Item>, info: &Info, entries: &[String], rust: bool, files: Option<&Files>) -> Vec<Diag> {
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
    let kept: Option<HashSet<String>> = files.map(|files| {
        let own = |it: &&Item| matches!(it, Item::Fn { name, pos, .. } if files.of(*pos) == 0 && !drop.contains(name));
        g.reach(items.iter().filter(own).filter_map(|it| if let Item::Fn { name, .. } = it { Some(name.as_str()) } else { None })).into_iter().map(|n| n.to_string()).collect()
    });
    if let (Some(files), Some(kept)) = (files, kept) {
        prune(items, files, &kept);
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

/// Leaves of the imported files what is in `kept`, with all the Rust of a file it is in
fn prune(items: &mut Vec<Item>, files: &Files, kept: &HashSet<String>) {
    let used: HashSet<usize> = items.iter().filter_map(|it| match it {
        Item::NativeFn { name, pos, .. } | Item::WasmFn { name, pos, .. } if kept.contains(name) => Some(files.of(*pos)),
        _ => None,
    }).collect();
    items.retain(|it| match it {
        Item::Fn { name, pos, .. } | Item::Extern { name, pos, .. } => files.of(*pos) == 0 || kept.contains(name),
        Item::NativeFn { pos, .. } | Item::WasmFn { pos, .. } | Item::NativeRaw(_, pos) | Item::WasmRaw(_, pos) => files.of(*pos) == 0 || used.contains(&files.of(*pos)),
        _ => true,
    });
}

/// The Rust of the file's native side: its `native fn`s, its `@native` functions and what they reach. None: it has none.
/// An output that leaves them out checks them too. (The errors' positions are the program's: see [`Files::split`])
pub fn native_module(l: &Linked) -> Result<Option<crate::lower::Module>, Vec<Diag>> {
    let native = |it: &&Item| matches!(it, Item::Fn { pos, .. } | Item::NativeFn { pos, .. } | Item::NativeRaw(_, pos) if l.files.of(*pos) == 0) && is_native(it);
    if !l.items.iter().any(|it| native(&it)) {
        return Ok(None);
    }
    let g = Graph::new(&l.items, &l.info);
    let kept = g.reach(l.items.iter().filter(native).filter_map(|it| if let Item::Fn { name, .. } | Item::NativeFn { name, .. } = it { Some(name.as_str()) } else { None }));
    let raw = l.items.iter().any(|it| matches!(it, Item::WasmFn { name, .. } if kept.contains(name.as_str())));
    let own = |it: &&Item| match it {
        Item::Fn { name, .. } => kept.contains(name.as_str()),
        Item::WasmFn { .. } | Item::WasmRaw(..) => raw,
        _ => true,
    };
    let mut items: Vec<Item> = l.items.iter().filter(own).cloned().collect();
    prune(&mut items, &l.files, &kept.iter().map(|n| n.to_string()).collect());
    crate::lower::rust_module(&items, &l.info, &l.files).map(Some).map_err(sorted)
}

/// The errors of [`native_module`], as an editor shows them: one in an imported file is at the import
pub fn native_errors(l: Option<&Linked>) -> Vec<Diag> {
    let Some(l) = l else { return vec![] };
    let (mut own, others) = l.files.split(native_module(l).err().unwrap_or_default());
    own.extend(others.iter().map(|(import, e)| (*import, e.at_import())));
    own
}
