//! `import { greet, Shape } from "./lib.zsc";`: the types and functions of another zustscript module.
//!
//! Each module is compiled on its own, as TS compiles each file: the other module is read, checked, and what is
//! imported comes in as
//! - its records and enums, each marked as coming from that module (`from`), so the `.d.ts` imports them
//!   (`import type { Shape } from "./lib.js"`) instead of declaring them again. The types they use come in too;
//! - its `export fn`s, as `extern fn`s of the module `./lib.js` (the JS that zsc writes for it): the JS output imports
//!   them, and the checker sees their signatures.
//!
//! A file with a native side is also linked with the modules it reaches, into one Rust program (link.rs): there an
//! import is the function itself, and `@native fn`s and `native fn`s can be imported too.
//!
//! Not yet: a function with a numeric bound (one JS function per numeric type), one that performs an effect (a
//! generator), a raw Rust `wasm fn`, and calling an imported function from an `@wasm fn` (an `extern` there is an
//! error already). A standard module (`"std:fs"`, stdlib.rs) is no file: its `native fn`s come in whole.
//! The specifier is the file's with `.zsc` replaced by `.js`: the modules are compiled into one
//! directory tree that mirrors the sources.

use crate::analysis::{Expanded, Sources};
use crate::ast::{Item, Member, NTy, Only, Pos, TsFrom, TyS, WTy, ZscFn};
use crate::check::Info;
use crate::tsimport::TsError;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Replaces each `import { .. } from "./x.zsc"` (and `import type` from one) by what it names. `stack`: the files
/// being read, to report a cycle. An import with an error brings what it can.
/// `typed`: the modules will be compiled with the file, to native code (their types are kept)
pub fn expand(items: Vec<Item>, base: &Path, stack: &mut Vec<PathBuf>, sources: &Sources, typed: bool) -> Expanded {
    let mut read = Read { modules: HashMap::new(), typed, sources };
    let mut out = expand_in(items, base, stack, &mut read);
    out.modules = read.modules.into_values().collect();
    out.modules.sort_by_key(|m| m.order);
    out
}

/// A chain of imports longer than this is an error (each module is read inside the one that imports it)
const MAX_CHAIN: usize = 100;

struct Read<'a> {
    /// every module read in this compilation, by canonical path: one reached through two importers is read and checked
    /// once
    modules: HashMap<PathBuf, Rc<Module>>,
    typed: bool,
    sources: &'a Sources,
}

fn expand_in(items: Vec<Item>, base: &Path, stack: &mut Vec<PathBuf>, read: &mut Read) -> Expanded {
    let mut out = vec![];
    let mut errs: Vec<TsError> = vec![];
    let mut failed = vec![];
    // (a type brought in once, even when two imports need it: by the file that defines it and its name)
    let mut done: BTreeSet<(PathBuf, String)> = BTreeSet::new();
    // (a bare input file name has an empty base: the current directory)
    let base = if base.as_os_str().is_empty() { Path::new(".") } else { base };
    let here = std::fs::canonicalize(base).unwrap_or(base.to_path_buf());
    for it in items {
        let Item::ImportType { names, from, values, pos } = &it else {
            out.push(it);
            continue;
        };
        if crate::stdlib::is_std(from) {
            failed.push((*pos, errs.len()));
            std_functions(names, from, *values, *pos, &mut out, &mut errs);
            continue;
        }
        if !from.ends_with(".zsc") {
            out.push(it);
            continue;
        }
        failed.push((*pos, errs.len()));
        if !from.starts_with("./") && !from.starts_with("../") {
            errs.push(TsError { file: None, pos: *pos, msg: format!("`{from}`: a module is imported by a relative path (`./lib.zsc`)") });
            continue;
        }
        let path = base.join(from);
        let key = read.sources.key(&path);
        if stack.contains(&key) {
            errs.push(TsError { file: None, pos: *pos, msg: format!("`{from}`: an import cycle (a module cannot import one that imports it)") });
            continue;
        }
        if stack.len() > MAX_CHAIN {
            errs.push(TsError { file: None, pos: *pos, msg: format!("`{from}`: a chain of more than {MAX_CHAIN} imports") });
            continue;
        }
        if !read.modules.contains_key(&key) {
            match Module::read(&path, &key, stack, read) {
                Ok(m) => {
                    read.modules.insert(key.clone(), Rc::new(m));
                }
                Err(mut e) => {
                    if e.is_empty() {
                        e.push(TsError { file: None, pos: *pos, msg: format!("{}: cannot be read", path.display()) });
                    }
                    // (an error that has no file of its own is the import's)
                    for x in &mut e {
                        if x.file.is_none() {
                            x.pos = *pos;
                        }
                    }
                    errs.extend(e);
                    continue;
                }
            }
        }
        let m = read.modules[&key].clone();
        let spec = format!("{}.js", from.strip_suffix(".zsc").unwrap());
        let mut types: Vec<String> = vec![];
        for (n, npos) in names {
            match m.find(n) {
                Some(Item::Record { .. }) | Some(Item::Enum { .. }) | Some(Item::ExternType { .. }) | Some(Item::Alias { .. }) => types.push(n.clone()),
                Some(Item::Fn { public: false, .. }) | Some(Item::WasmFn { public: false, .. }) | Some(Item::NativeFn { public: false, .. }) => {
                    errs.push(TsError { file: None, pos: *npos, msg: format!("`{from}` does not export `{n}` (write `export fn {n}` there)") });
                }
                Some(Item::Fn { .. }) | Some(Item::WasmFn { .. }) | Some(Item::NativeFn { .. }) if !values => {
                    errs.push(TsError { file: None, pos: *npos, msg: format!("`{n}` is a function: `import {{ {n} }} from \"{from}\";` (`import type` brings types only)") });
                }
                Some(Item::NativeFn { name, args, ret, .. }) => {
                    let args = args.iter().map(|a| written(&a.1, *npos)).collect();
                    let zsc = Some(ZscFn { file: key.clone(), native: true });
                    out.push(Item::Extern { name: name.clone(), module: Some(spec.clone()), generics: vec![], args, ret: written(ret, *npos), js: name.clone(), pos: *npos, zsc });
                }
                Some(Item::Fn { bounds, .. }) if !bounds.is_empty() => {
                    errs.push(TsError { file: None, pos: *npos, msg: format!("`{n}` has a numeric bound (one JS function per numeric type): it cannot be imported yet") });
                }
                Some(Item::Fn { name, .. }) if m.info.effects.get(name).is_some_and(|e| !e.is_empty()) => {
                    errs.push(TsError { file: None, pos: *npos, msg: format!("`{n}` performs an effect (a generator in JS): it cannot be imported yet") });
                }
                Some(Item::Fn { name, generics, args, ret, is_async, only, .. }) => {
                    let new = m.apart(generics);
                    let args: Vec<TyS> = args.iter().map(|(_, t)| m.unaliased(t, generics, &new)).collect();
                    let ret = ret.as_ref().map_or(TyS::Unit, |t| m.unaliased(t, generics, &new));
                    let generics = &new;
                    // (an `async fn`'s callers get a `Promise` of its result)
                    let ret = if *is_async { TyS::Name("Promise".into(), vec![ret], *npos) } else { ret };
                    for t in args.iter().chain([&ret]) {
                        uses(t, generics, &mut types);
                    }
                    out.push(Item::Extern { name: name.clone(), module: Some(spec.clone()), generics: generics.clone(), args, ret, js: crate::js::ident(name), pos: *npos, zsc: Some(ZscFn { file: key.clone(), native: *only == Some(Only::Native) }) });
                }
                Some(Item::WasmFn { .. }) => {
                    errs.push(TsError { file: None, pos: *npos, msg: format!("`{n}` is a Rust `wasm fn`: it cannot be imported yet (an `@wasm fn` can)") });
                }
                _ => errs.push(TsError { file: None, pos: *npos, msg: format!("`{from}` declares no type or function `{n}`") }),
            }
        }
        // the types, and the types they use (a record's fields, an enum's variants), whatever their names look
        // like: the module's declarations say which names are types. (An alias is only here when it is imported by name:
        // elsewhere it is the type it stands for, and two modules may each have a `type Id`)
        while let Some(n) = types.pop() {
            let Some(it) = m.find(&n) else { continue };
            // (the prelude's `Option` / `Result`: the importing module has its own, the same type)
            if let Item::Enum { pos, .. } = it
                && crate::ast::is_prelude(*pos)
            {
                continue;
            }
            // (an extern type is JS's: the same declaration here, and the types its members use)
            if let Item::ExternType { origin, .. } = it {
                let defined = origin.clone().unwrap_or(key.clone());
                if done.insert((defined.clone(), n.clone())) {
                    let mut it = it.clone();
                    m.unalias(&mut it);
                    let Item::ExternType { params, members, .. } = &it else { unreachable!() };
                    for m in members {
                        match m {
                            Member::Prop { ty, .. } => uses(ty, params, &mut types),
                            Member::Method { args, ret, .. } => args.iter().chain([ret]).for_each(|t| uses(t, params, &mut types)),
                        }
                    }
                    if let Item::ExternType { module: Some(spec), .. } = &mut it
                        && (spec.starts_with("./") || spec.starts_with("../"))
                    {
                        // (a relative module is the declaring file's: from here, another path)
                        // (its specifier is the module's that holds it: the declaring one, or one that imported it)
                        let dir = key.parent().unwrap_or(Path::new("/"));
                        *spec = relative(&here, &normalize(&dir.join(&*spec)));
                    }
                    if let Item::ExternType { origin, .. } = &mut it {
                        *origin = Some(defined);
                    }
                    out.push(it);
                }
                continue;
            }
            let mut it = it.clone();
            m.unalias(&mut it);
            let (Item::Record { from: f, .. } | Item::Enum { from: f, .. } | Item::Alias { from: f, .. }) = &mut it else { continue };
            // where the type is defined: this module, or the module or TS file it came from
            let defined = match f {
                Some(TsFrom { zsc: Some(z), .. }) => z.clone(),
                Some(t) => t.path.clone(),
                None => key.clone(),
            };
            if !done.insert((defined.clone(), n.clone())) {
                continue;
            }
            match f {
                // (a TS file's type stays that file's: its path is canonical)
                Some(TsFrom { zsc: None, .. }) => {}
                // (a zustscript module's: its JS from here, which differs from the specifier the importing module
                // wrote when that module is in another directory)
                _ => *f = Some(from_module(&here, &defined)),
            }
            match &it {
                Item::Record { params, fields, .. } => {
                    for (_, t) in fields {
                        uses(t, params, &mut types);
                    }
                }
                Item::Alias { params, ty, .. } => uses(ty, params, &mut types),
                Item::Enum { params, variants, .. } => {
                    for (_, ts, r) in variants {
                        for t in ts.iter().chain(r.iter()) {
                            uses(t, params, &mut types);
                        }
                    }
                }
                _ => {}
            }
            out.push(it);
        }
    }
    Expanded::new(out, errs, failed)
}

/// `import { read_text } from "std:fs"`: the functions named, as this file's own
fn std_functions(names: &[(String, Pos)], from: &str, values: bool, pos: Pos, out: &mut Vec<Item>, errs: &mut Vec<TsError>) {
    let items = match crate::stdlib::items(from) {
        Ok(items) => items,
        Err(msg) => return errs.push(TsError { file: None, pos, msg }),
    };
    for (n, npos) in names {
        let found = items.iter().find(|it| matches!(it, Item::NativeFn { name, .. } if name == n));
        match found.cloned() {
            None => errs.push(TsError { file: None, pos: *npos, msg: format!("`{from}` has no function `{n}`") }),
            Some(_) if !values => {
                errs.push(TsError { file: None, pos: *npos, msg: format!("`{n}` is a function: `import {{ {n} }} from \"{from}\";` (`import type` brings types only)") });
            }
            Some(mut it) => {
                // (not exported again; an error about it is at its name here)
                if let Item::NativeFn { public, pos, at, .. } = &mut it {
                    (*public, *pos, *at) = (false, *npos, None);
                }
                out.push(it);
            }
        }
    }
}

/// The mark of a type of the zustscript module `file`, used from the directory `here`: exported there (every type
/// is, in its `.d.ts`), in that module's JS shape (`repr: None`), and imported from its JS by a relative specifier
fn from_module(here: &Path, file: &Path) -> TsFrom {
    let rel = relative(here, file);
    let spec = format!("{}.js", rel.strip_suffix(".zsc").unwrap_or(&rel));
    TsFrom { path: PathBuf::from(spec), exported: true, members: vec![], nulls: vec![], text: String::new(), repr: None, zsc: Some(file.to_path_buf()) }
}

/// The specifier of `file` from the directory `here` (`./lib/x.zsc`, `../y.js`)
pub fn relative(here: &Path, file: &Path) -> String {
    let a: Vec<_> = here.components().collect();
    let b: Vec<_> = file.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".into(); a.len() - common];
    parts.extend(b[common..].iter().map(|c| c.as_os_str().to_string_lossy().to_string()));
    let rel = parts.join("/");
    if rel.starts_with("../") { rel } else { format!("./{rel}") }
}

/// `a/./b/../c` → `a/c` (a path that need not exist)
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// A type of a `native fn`, as zustscript writes it
fn written(t: &NTy, pos: Pos) -> TyS {
    let name = |n: &str, args: Vec<&NTy>| TyS::Name(n.into(), args.into_iter().map(|t| written(t, pos)).collect(), pos);
    match t {
        NTy::Scalar(WTy::Unit) => TyS::Unit,
        NTy::Scalar(_) => name(&t.to_string(), vec![]),
        NTy::Str(_) => name("String", vec![]),
        NTy::Array(t, _) => name("Array", vec![t]),
        NTy::Option(t) => name("Option", vec![t]),
        NTy::Result(t, e) => name("Result", vec![t, e]),
    }
}

impl Module {
    /// `it` with the type each alias of the module stands for in its place
    fn unalias(&self, it: &mut Item) {
        let (Item::Record { params, .. } | Item::Enum { params, .. } | Item::Alias { params, .. } | Item::ExternType { params, .. }) = it else { return };
        let new = self.apart(params);
        let old = std::mem::replace(params, new.clone());
        let types: Vec<&mut TyS> = match it {
            Item::Record { fields, .. } => fields.iter_mut().map(|f| &mut f.1).collect(),
            Item::Enum { variants, .. } => variants.iter_mut().flat_map(|v| v.1.iter_mut().chain(&mut v.2)).collect(),
            Item::Alias { ty, .. } => vec![ty],
            Item::ExternType { members, .. } => members
                .iter_mut()
                .flat_map(|m| match m {
                    Member::Prop { ty, .. } => vec![ty],
                    Member::Method { args, ret, .. } => args.iter_mut().chain([ret]).collect(),
                })
                .collect(),
            _ => vec![],
        };
        types.into_iter().for_each(|t| *t = self.unaliased(t, &old, &new));
    }

    /// Type parameters by names that no type has: an alias may stand for one with a type of the parameter's name in it
    /// (`type Pair<T> = (T, Row)`, used in `fn f<Row>(p: Pair<Row>)`)
    fn apart(&self, params: &[String]) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for (k, p) in params.iter().enumerate() {
            let mut n = p.clone();
            while self.find(&n).is_some() || n == "Map" || n == "Set" || out.contains(&n) || n != *p && params[k..].contains(&n) {
                n.push('_');
            }
            out.push(n);
        }
        out
    }

    /// `params`: the generic parameters in scope, `new`: their names in what it gives. (The checker has read the module:
    /// no alias is part of itself, and none is too large)
    fn unaliased(&self, t: &TyS, params: &[String], new: &[String]) -> TyS {
        // (`of`: what stands for each of the parameters)
        fn go(m: &Module, t: &TyS, params: &[String], of: &dyn Fn(usize, Pos) -> TyS) -> TyS {
            let all = |ts: &[TyS]| ts.iter().map(|t| go(m, t, params, of)).collect::<Vec<_>>();
            match t {
                TyS::Name(n, args, pos) => {
                    if let Some(k) = params.iter().position(|p| p == n) {
                        return of(k, *pos);
                    }
                    let args = all(args);
                    match m.find(n) {
                        Some(Item::Alias { params, ty, .. }) => go(m, ty, params, &|k, _| args[k].clone()),
                        _ => TyS::Name(n.clone(), args, *pos),
                    }
                }
                TyS::Tuple(ts) => TyS::Tuple(all(ts)),
                TyS::Rec(fs) => TyS::Rec(fs.iter().map(|(n, t, o, p)| (n.clone(), go(m, t, params, of), *o, *p)).collect()),
                TyS::Fn(a, r) => TyS::Fn(a.iter().map(|(n, t)| (n.clone(), go(m, t, params, of))).collect(), Box::new(go(m, r, params, of))),
                TyS::Unit => TyS::Unit,
            }
        }
        go(self, t, params, &|k, pos| TyS::Name(new[k].clone(), vec![], pos))
    }
}

/// The named types `t` uses (not its generic parameters, not the built-in ones)
fn uses(t: &TyS, params: &[String], out: &mut Vec<String>) {
    match t {
        TyS::Name(n, args, _) => {
            if !params.contains(n) {
                out.push(n.clone());
            }
            for a in args {
                uses(a, params, out);
            }
        }
        TyS::Tuple(ts) => ts.iter().for_each(|t| uses(t, params, out)),
        TyS::Rec(fs) => fs.iter().for_each(|f| uses(&f.1, params, out)),
        TyS::Fn(a, r) => {
            a.iter().for_each(|a| uses(&a.1, params, out));
            uses(r, params, out);
        }
        TyS::Unit => {}
    }
}

/// A module that is imported, without errors
pub struct Module {
    /// (canonical)
    pub key: PathBuf,
    /// as messages name it
    pub path: String,
    pub src: String,
    pub items: Vec<Item>,
    pub info: Info,
    /// (a module comes after those it imports)
    order: usize,
}

impl Module {
    /// Reads, expands and checks another module: an error in it is reported in its own file
    fn read(path: &Path, key: &Path, stack: &mut Vec<PathBuf>, read: &mut Read) -> Result<Module, Vec<TsError>> {
        let src = read.sources.read(path).map_err(|e| vec![TsError { file: None, pos: Pos { line: 1, col: 0 }, msg: format!("{}: {e}", path.display()) }])?;
        let file = path.display().to_string();
        let at = |pos: Pos, msg: String| TsError { file: Some((file.clone(), src.clone())), pos, msg };
        let mut parser = crate::parse::Parser::new(&src);
        let items = parser.file().map_err(|(p, m)| vec![at(p, m)])?;
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        stack.push(key.to_path_buf());
        let items = expand_in(items, &dir, stack, read).all();
        stack.pop();
        let items = items.map_err(|es| es.into_iter().map(|e| if e.file.is_some() { e } else { at(e.pos, e.msg) }).collect::<Vec<_>>())?;
        let items = crate::tsimport::expand(items, &dir, read.sources).all().map_err(|es| es.into_iter().map(|e| if e.file.is_some() { e } else { at(e.pos, e.msg) }).collect::<Vec<_>>())?;
        let mut items = crate::ast::with_prelude(items);
        let named = crate::variants::positional(&mut items, &mut parser.names);
        let mut ck = crate::check::Checker::new();
        ck.errors = named;
        ck.check_file(&items, read.typed);
        if !ck.errors.is_empty() {
            let mut es = ck.errors.clone();
            es.sort_by_key(|e| (e.0.line, e.0.col));
            es.dedup();
            return Err(es.into_iter().map(|(p, m)| at(p, m)).collect());
        }
        Ok(Module { key: key.to_path_buf(), path: file, src, items, info: ck.info, order: read.modules.len() })
    }

    fn find(&self, n: &str) -> Option<&Item> {
        self.items.iter().find(|it| match it {
            Item::Record { name, .. } | Item::Enum { name, .. } | Item::Fn { name, .. } | Item::WasmFn { name, .. } | Item::NativeFn { name, .. } | Item::ExternType { name, .. } | Item::Alias { name, .. } => name == n,
            _ => false,
        })
    }
}
