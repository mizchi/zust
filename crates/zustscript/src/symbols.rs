//! What an editor asks about a name: what it is (hover) and where it is declared (go to definition).
//!
//! The answers are the checker's own: it notes each name as it resolves it ([`crate::check::Notes`]), so there is no
//! second set of scoping rules here that could disagree with it. This file adds the declarations' text and places,
//! those of imported files included.

use crate::analysis::Sources;
use crate::ast::{Item, Member, Names, Only, Pos, TyS, WTy, is_prelude};
use crate::check::{Checker, Mention, Ty, What};
use crate::parse::Parser;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The names of a file, in order
#[derive(Default)]
pub struct Index(pub Vec<Name>);

#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub pos: Pos,
    /// in characters (a name is on one line)
    pub len: u32,
    /// its declaration as zustscript, with the comment above it
    pub text: String,
    /// (None: the language's)
    pub def: Option<Def>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Def {
    Here(Pos),
    /// in another file: its path, its text, and the place
    There(PathBuf, Arc<str>, Pos),
}

struct Decl {
    pos: Pos,
    code: String,
    doc: String,
    /// (its type at a use says more than the declaration)
    generic: bool,
    members: HashMap<String, (Pos, String)>,
}

/// The declarations of a file. Types and functions have names of their own
#[derive(Default)]
pub struct Decls {
    types: HashMap<String, Decl>,
    fns: HashMap<String, Decl>,
    /// each imported name, where it is written, and the file
    imports: Vec<(String, Pos, String)>,
    /// the generic parameters, by where they are declared: name, text
    params: HashMap<Pos, (String, String)>,
}

/// `items`: as parsed, before the imports are read
pub fn decls(items: &[Item], names: &Names, src: &str) -> Decls {
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out = Decls::default();
    for it in items {
        let (Item::Record { pos, .. } | Item::Enum { pos, .. } | Item::Fn { pos, .. } | Item::Extern { pos, .. } | Item::ExternType { pos, .. } | Item::Alias { pos, .. } | Item::WasmFn { pos, .. } | Item::NativeFn { pos, .. } | Item::ImportType { pos, .. }) = it else { continue };
        let Some(at) = names.item.get(pos) else { continue };
        if let Item::ImportType { names, from, .. } = it {
            out.imports.extend(names.iter().map(|(n, p)| (n.clone(), *p, from.clone())));
            continue;
        }
        let (is_type, name, mut d) = decl(it);
        let none = vec![];
        let (params, bounds) = match it {
            Item::Record { params, .. } | Item::Enum { params, .. } | Item::ExternType { params, .. } | Item::Alias { params, .. } | Item::Extern { generics: params, .. } => (params, &none),
            Item::Fn { generics, bounds, .. } => (generics, bounds),
            _ => (&vec![], &none),
        };
        for (p, at) in params.iter().zip(&at.params) {
            let bound = bounds.iter().find(|b| b.0 == *p).map_or(String::new(), |b| format!(": {}", b.1));
            out.params.insert(*at, (p.clone(), format!("{p}{bound} // a type parameter")));
        }
        d.pos = at.name;
        d.doc = doc(&lines, *pos);
        // (an extern type's members have their positions; the others' are in the parser's list, in order)
        let order: Vec<&String> = match it {
            Item::Record { fields, .. } => fields.iter().map(|f| &f.0).collect(),
            Item::Enum { variants, .. } => variants.iter().map(|v| &v.0).collect(),
            _ => vec![],
        };
        for (n, p) in order.into_iter().zip(&at.members) {
            if let Some(m) = d.members.get_mut(n) {
                m.0 = *p;
            }
        }
        if is_type { &mut out.types } else { &mut out.fns }.entry(name).or_insert(d);
    }
    out
}

/// The comment right above a declaration, as it is written
fn doc(lines: &[&str], pos: Pos) -> String {
    let mut k = (pos.line as usize).saturating_sub(1);
    let above = |k: usize| k.checked_sub(1).and_then(|k| lines.get(k)).map(|l| l.trim());
    while above(k).is_some_and(|l| l.starts_with('@')) {
        k -= 1;
    }
    let end = k;
    while above(k).is_some_and(|l| l.starts_with("//")) && end - k < 30 {
        k -= 1;
    }
    lines[k..end].iter().map(|l| format!("{}\n", l.trim())).collect()
}

/// An item's text, and its members' (without places)
fn decl(it: &Item) -> (bool, String, Decl) {
    let gen_ = |ps: &[String], bs: &[(String, String)]| {
        let ps: Vec<String> = ps.iter().map(|p| bs.iter().find(|b| b.0 == *p).map_or(p.clone(), |b| format!("{p}: {}", b.1))).collect();
        if ps.is_empty() { String::new() } else { format!("<{}>", ps.join(", ")) }
    };
    let ret = |r: String| if r == "()" { String::new() } else { format!(" -> {r}") };
    let list = |head: String, parts: Vec<String>, tail: &str| {
        let one = format!("{head}{{ {} }}{tail}", parts.join(", "));
        if one.chars().count() <= 90 { one } else { format!("{head}{{\n{}}}{tail}", parts.iter().map(|p| format!("  {p},\n")).collect::<String>()) }
    };
    let mut members = HashMap::new();
    let p0 = Pos::default();
    let (is_type, name, code, generic) = match it {
        Item::Record { name, params, fields, optional, .. } => {
            let fs: Vec<String> = fields
                .iter()
                .map(|(f, t)| match t {
                    TyS::Name(_, a, _) if optional.contains(f) => format!("{f}?: {}", ty(&a[0])),
                    t => format!("{f}: {}", ty(t)),
                })
                .collect();
            members.extend(fields.iter().zip(&fs).map(|(f, s)| (f.0.clone(), (p0, format!("{name}.{s}")))));
            (true, name, list(format!("type {name}{} = ", gen_(params, &[])), fs, ""), false)
        }
        Item::Alias { name, params, ty: t, .. } => (true, name, format!("type {name}{} = {}", gen_(params, &[]), ty(t)), false),
        Item::Enum { name, params, variants, from, shape, .. } => {
            // (the names of the fields and the tag in JS, where they are not the default)
            let ts = from.as_ref().and_then(|f| f.repr.as_ref());
            let js = ts.or(shape.as_ref().map(|s| &s.js));
            let named = |k: usize| ts.is_some() || shape.as_ref().is_some_and(|s| s.named[k]);
            let vs: Vec<String> = variants.iter().enumerate().map(|(k, (v, ts, r))| match js {
                Some(j) => {
                    let fs = match ts.is_empty() {
                        true => String::new(),
                        false if named(k) => format!(" {{ {} }}", j.fields[k].iter().zip(ts).map(|(f, t)| format!("{f}: {}", ty(t))).collect::<Vec<_>>().join(", ")),
                        false => format!("({})", tys(ts)),
                    };
                    format!("{v}{fs}{}", if j.tags[k] == *v { String::new() } else { format!(" = {:?}", j.tags[k]) })
                }
                None => format!("{v}{}{}", if ts.is_empty() && r.is_none() { String::new() } else { format!("({})", tys(ts)) }, r.as_ref().map_or(String::new(), |r| format!(" -> {}", ty(r)))),
            }).collect();
            let tag = js.and_then(|j| j.key.as_ref()).filter(|k| *k != "TAG").map_or(String::new(), |k| format!("@tag({k}) "));
            members.extend(variants.iter().zip(&vs).map(|(v, s)| (v.0.clone(), (p0, format!("{name}{}::{s}", gen_(params, &[]))))));
            (true, name, list(format!("{tag}enum {name}{} ", gen_(params, &[])), vs, ""), false)
        }
        Item::ExternType { name, module, params, members: ms, .. } => {
            let mut parts = vec![];
            for m in ms {
                let (n, pos, s, full) = match m {
                    Member::Prop { name: n, ty: t, pos, .. } => (n, pos, format!("{n}: {}", ty(t)), format!("{name}.{n}: {}", ty(t))),
                    Member::Method { name: n, args, ret: r, pos, .. } => (n, pos, format!("fn {n}({}){}", tys(args), ret(ty(r))), format!("fn {name}.{n}({}){}", tys(args), ret(ty(r)))),
                };
                parts.push(s);
                members.insert(n.clone(), (*pos, full));
            }
            let head = format!("extern {}type {name}{}", module.as_ref().map_or(String::new(), |m| format!("{m:?} ")), gen_(params, &[]));
            (true, name, if parts.is_empty() { head } else { list(format!("{head} "), parts, "") }, false)
        }
        Item::Fn { name, public, wasm, simd, only, is_async, generics, bounds, args, ret: r, .. } => {
            let head = [("@js ", *only == Some(Only::Js)), ("@native ", *only == Some(Only::Native)), ("@wasm ", *wasm), ("@simd ", *simd), ("export ", *public), ("async ", *is_async)].iter().filter(|h| h.1).map(|h| h.0).collect::<String>();
            let args: Vec<String> = args.iter().map(|(a, t)| if a == "self" { a.clone() } else { format!("{a}: {}", ty(t)) }).collect();
            (false, name, format!("{head}fn {}{}({}){}", name.replace('$', "::"), gen_(generics, bounds), args.join(", "), r.as_ref().map_or(String::new(), |r| ret(ty(r)))), !generics.is_empty())
        }
        Item::Extern { name, module, generics, args, ret: r, .. } => {
            let module = module.as_ref().map_or(String::new(), |m| format!("{m:?} "));
            (false, name, format!("extern {module}fn {name}{}({}){}", gen_(generics, &[]), tys(args), ret(ty(r))), !generics.is_empty())
        }
        Item::WasmFn { name, public, args, ret: r, .. } => {
            let args: Vec<String> = args.iter().map(|(a, t)| format!("{a}: {}", wty(t))).collect();
            (false, name, format!("{}wasm fn {name}({}){}", if *public { "export " } else { "" }, args.join(", "), ret(wty(r))), false)
        }
        Item::NativeFn { name, public, args, ret: r, .. } => {
            let args: Vec<String> = args.iter().map(|(a, t)| format!("{a}: {t}")).collect();
            (false, name, format!("{}native fn {name}({}){}", if *public { "export " } else { "" }, args.join(", "), ret(r.to_string())), false)
        }
        Item::ImportType { .. } | Item::WasmRaw(..) | Item::NativeRaw(..) => unreachable!("not a declaration of a name"),
    };
    (is_type, name.clone(), Decl { pos: p0, code, doc: String::new(), generic, members })
}

fn tys(ts: &[TyS]) -> String {
    ts.iter().map(ty).collect::<Vec<_>>().join(", ")
}

/// A function that is only known by its type: `fn area(D) -> f64`
pub fn ts_fn(it: &Item) -> Option<String> {
    let Item::Extern { name, generics, args, ret, .. } = it else { return None };
    let of = if generics.is_empty() { String::new() } else { format!("<{}>", generics.join(", ")) };
    Some(format!("fn {name}{of}({}) -> {}", tys(args), ty(ret)))
}

pub fn ty(t: &TyS) -> String {
    match t {
        TyS::Name(n, a, _) if a.is_empty() => n.clone(),
        TyS::Name(n, a, _) => format!("{n}<{}>", tys(a)),
        TyS::Tuple(ts) => format!("({}{})", tys(ts), if ts.len() == 1 { "," } else { "" }),
        TyS::Rec(fs) => format!("{{ {} }}", fs.iter().map(|(f, t, o, _)| format!("{f}{}: {}", if *o { "?" } else { "" }, ty(t))).collect::<Vec<_>>().join(", ")),
        TyS::Fn(a, r) => {
            // (one read from TS may have a pattern among its parameters)
            let named = a.iter().all(|a| !a.0.is_empty());
            let ps: Vec<String> = a.iter().map(|(n, t)| if named { format!("{n}: {}", ty(t)) } else { ty(t) }).collect();
            format!("({}) => {}", ps.join(", "), ty(r))
        }
        TyS::Unit => "()".into(),
    }
}

/// (in Rust's spelling, as a `wasm fn` is written)
fn wty(t: &WTy) -> String {
    match t {
        WTy::I32 => "i32".into(),
        WTy::U32 => "u32".into(),
        WTy::I64 => "i64".into(),
        WTy::F32 => "f32".into(),
        WTy::F64 => "f64".into(),
        WTy::Bool => "bool".into(),
        WTy::Unit => "()".into(),
        WTy::Slice(e) => format!("&[{}]", e.info().0),
        WTy::Vec(e) | WTy::TVec(e) => format!("Vec<{}>", e.info().0),
        WTy::Str => "&str".into(),
        WTy::String => "String".into(),
        WTy::Callback(a, r, owned) => {
            let f = format!("dyn Fn({}){}", a.iter().map(wty).collect::<Vec<_>>().join(", "), if **r == WTy::Unit { String::new() } else { format!(" -> {}", wty(r)) });
            if *owned { format!("Box<{f}>") } else { format!("&{f}") }
        }
        // (made for an `@wasm fn`, never written)
        WTy::Value(_) | WTy::Wire(..) => "_".into(),
    }
}

/// The declarations of the files a file imports, each read when a name of it is asked for
struct Files<'a> {
    base: &'a Path,
    sources: &'a Sources,
    zsc: HashMap<PathBuf, Option<(Arc<str>, Decls)>>,
}

impl Files<'_> {
    fn key(&self, from: &str) -> PathBuf {
        // (a standard module is no file)
        if crate::stdlib::is_std(from) { PathBuf::from(from) } else { self.sources.key(&self.base.join(from)) }
    }

    fn zsc(&mut self, path: &Path) -> Option<&(Arc<str>, Decls)> {
        let sources = self.sources;
        self.zsc
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                let src = match crate::stdlib::source_at(path) {
                    Some(src) => src.to_string(),
                    None => sources.read(path).ok()?,
                };
                let mut p = Parser::new(&src);
                let items = p.file_recovering().0;
                let ds = decls(&items, &p.names, &src);
                Some((src.into(), ds))
            })
            .as_ref()
    }
}

/// (its text, or that of the member asked for; its place)
pub type Found = (String, Option<Def>);

/// Finds declarations, in this file and those it imports
pub struct Finder<'a> {
    here: &'a Decls,
    files: Files<'a>,
    /// the types that came from other files, and the prelude's
    items: HashMap<&'a str, &'a Item>,
    /// the functions that came from TS files
    ts_fns: HashMap<&'a str, &'a Item>,
    memo: HashMap<(bool, String, String), Option<Found>>,
}

impl Finder<'_> {
    /// `member`: of a type, or ""
    pub fn find(&mut self, is_type: bool, name: &str, member: &str) -> Option<Found> {
        let k = (is_type, name.to_string(), member.to_string());
        if let Some(f) = self.memo.get(&k) {
            return f.clone();
        }
        let f = self.look(is_type, name, member);
        self.memo.insert(k, f.clone());
        f
    }

    fn look(&mut self, is_type: bool, name: &str, member: &str) -> Option<Found> {
        fn found(d: &Decl, member: &str, place: impl Fn(Pos) -> Def) -> Option<Found> {
            if member.is_empty() {
                return Some((format!("{}{}", d.doc, d.code), Some(place(d.pos))));
            }
            let (p, code) = d.members.get(member)?;
            Some((code.clone(), Some(place(*p))))
        }
        if let Some(d) = if is_type { &self.here.types } else { &self.here.fns }.get(name) {
            return found(d, member, Def::Here);
        }
        let item = is_type.then(|| self.items.get(name).copied()).flatten();
        let file = match item {
            Some(Item::Record { from: Some(f), .. } | Item::Enum { from: Some(f), .. } | Item::Alias { from: Some(f), .. }) => match &f.zsc {
                Some(z) => z.clone(),
                None => {
                    // (a TS file's: described as zustscript sees it, and found by its name)
                    let d = decl(item?).2;
                    let code = if member.is_empty() { d.code } else { d.members.get(member)?.1.clone() };
                    let def = crate::tsimport::declared_at(&f.path, name, self.files.sources).map(|(src, pos)| Def::There(f.path.clone(), src.into(), pos));
                    return Some((code, def));
                }
            },
            Some(Item::ExternType { origin: Some(o), .. }) => o.clone(),
            Some(Item::Enum { pos, .. }) if is_prelude(*pos) => {
                let d = decl(item?).2;
                return Some((if member.is_empty() { d.code } else { d.members.get(member)?.1.clone() }, None));
            }
            _ => {
                let from = &self.here.imports.iter().find(|i| i.0 == name)?.2;
                if !from.ends_with(".zsc") && !crate::stdlib::is_std(from) {
                    let it = self.ts_fns.get(name).filter(|_| !is_type && member.is_empty())?;
                    let path = self.files.key(from);
                    let def = crate::tsimport::declared_at(&path, name, self.files.sources).map(|(src, pos)| Def::There(path, src.into(), pos));
                    return Some((ts_fn(it)?, def));
                }
                self.files.key(from)
            }
        };
        let (src, ds) = self.files.zsc(&file)?;
        let d = if is_type { &ds.types } else { &ds.fns }.get(name)?;
        let f = found(d, member, |p| Def::There(file.clone(), src.clone(), p))?;
        // (no editor can open a standard module)
        Some(if crate::stdlib::source_at(&file).is_some() { (f.0, None) } else { f })
    }

    /// Is an imported name a type or a function: what the file it is imported from declares
    fn imported(&mut self, name: &str) -> Option<Found> {
        self.find(true, name, "").or_else(|| self.find(false, name, ""))
    }
}

/// `items`: the file's with its imports'
pub fn finder<'a>(here: &'a Decls, items: &'a [Item], base: &'a Path, sources: &'a Sources) -> Finder<'a> {
    let foreign = items.iter().filter_map(|it| match it {
        Item::Record { name, .. } | Item::Enum { name, .. } | Item::ExternType { name, .. } | Item::Alias { name, .. } => Some((name.as_str(), it)),
        _ => None,
    });
    let ts_fns = items.iter().filter_map(|it| match it {
        Item::Extern { name, zsc: None, .. } if !here.fns.contains_key(name) => Some((name.as_str(), it)),
        _ => None,
    });
    Finder { here, ts_fns: ts_fns.collect(), files: Files { base, sources, zsc: HashMap::new() }, items: foreign.collect(), memo: HashMap::new() }
}

/// The types and functions a `.zsc` file declares
pub fn declared_in(path: &Path, sources: &Sources) -> Vec<String> {
    let Ok(src) = sources.read(path) else { return vec![] };
    let mut p = Parser::new(&src);
    let items = p.file_recovering().0;
    let ds = decls(&items, &p.names, &src);
    ds.types.into_keys().chain(ds.fns.into_keys()).chain(ds.imports.into_iter().map(|i| i.0)).filter(|n| !n.contains('$')).collect()
}

/// A declaration's text, without its comment
pub fn code(it: &Item) -> String {
    decl(it).2.code
}

/// `fn head(A) -> B` for the type `(A) => B`
pub fn method(ck: &Checker, head: String, t: &Ty) -> String {
    let Ty::Fn(a, r) = t else { return format!("{head}: {}", holes(&ck.show(t))) };
    let a: Vec<String> = a.iter().map(|t| ck.show(t)).collect();
    let r = ck.show(r);
    let r = if r == "()" { String::new() } else { format!(" -> {r}") };
    format!("fn {head}{}", holes(&format!("({}){r}", a.join(", "))))
}

/// `items`: the file's with its imports'; `ck`: after the check
pub fn index(src: &str, here: &Decls, items: &[Item], ck: &Checker, base: &Path, sources: &Sources) -> Index {
    let Some(notes) = &ck.notes else { return Index::default() };
    let lines: Vec<&str> = src.split('\n').collect();
    let mut f = finder(here, items, base, sources);
    let show = |t: &Ty| holes(&ck.show(t));
    let method = |head: String, t: &Ty| method(ck, head, t);
    let mut out = vec![];
    let mut add = |pos: Pos, name: &str, text: String, def: Option<Def>| {
        // (a position the name is not at: that of the thing it was made from)
        if let Some(len) = written(&lines, pos, name) {
            out.push(Name { pos, len, text, def });
        }
    };
    for Mention { pos, name, what } in &notes.mentions {
        let (text, def) = match what {
            What::Local { def, head, ty } => (format!("{head}{name}: {}", show(ty)), Some(Def::Here(*def))),
            What::Param(def) => match def.and_then(|d| here.params.get(&d)) {
                Some((_, text)) => (text.clone(), def.map(Def::Here)),
                None => continue,
            },
            What::Type(n) => match f.find(true, n, "") {
                Some(x) => x,
                None => continue,
            },
            What::Variant(e, v) => match f.find(true, e, v) {
                Some(x) => x,
                None => continue,
            },
            What::Fn(n, t) => match f.find(false, n, "") {
                Some((text, def)) => {
                    let generic = here.fns.get(n).map_or(text.contains(&format!("fn {n}<")), |d| d.generic);
                    (if generic { format!("{text}\n// here: {}", show(t)) } else { text }, def)
                }
                None => (method(n.replace('$', "::"), t), None),
            },
            What::Member(owner, t) => {
                // (a TS type's member: at the type)
                let def = match owner {
                    Ty::Named(n, _) => f.find(true, n, name).and_then(|x| x.1),
                    _ => None,
                };
                (match t {
                    // (a record's field that holds a function is still a field)
                    Ty::Fn(..) if matches!(owner, Ty::Named(n, _) if ck.info.ext_types.contains_key(n)) => method(format!("{}.{name}", show(owner)), t),
                    _ => format!("{}.{name}: {}", show(owner), show(t)),
                }, def)
            }
            What::Builtin(recv, t) => (method(recv.as_ref().map_or(name.clone(), |r| format!("{}.{name}", show(r))), t), None),
        };
        add(*pos, name, text, def);
    }
    // the declarations' own names
    for (n, d) in here.types.iter().chain(&here.fns) {
        add(d.pos, n.rsplit('$').next().unwrap(), format!("{}{}", d.doc, d.code), Some(Def::Here(d.pos)));
        for (m, (p, code)) in &d.members {
            add(*p, m, code.clone(), Some(Def::Here(*p)));
        }
    }
    for (p, (n, text)) in &here.params {
        add(*p, n, text.clone(), Some(Def::Here(*p)));
    }
    for (n, p, _) in &here.imports {
        if let Some((text, def)) = f.imported(n) {
            add(*p, n, text, def);
        }
    }
    out.sort_by(|a, b| (a.pos.line, a.pos.col, &a.text).cmp(&(b.pos.line, b.pos.col, &b.text)));
    out.dedup();
    Index(out)
}

/// A type inference did not decide (`?12`) is `_`
pub fn holes(s: &str) -> String {
    let mut out = String::new();
    for (k, p) in s.split('?').enumerate() {
        if k > 0 {
            out.push('_');
        }
        out.push_str(if k == 0 { p } else { p.trim_start_matches(|c: char| c.is_ascii_digit()) });
    }
    out
}

/// The length of the name at `pos`, if it is `name` (or `Self`, which stands for it)
fn written(lines: &[&str], pos: Pos, name: &str) -> Option<u32> {
    let l = lines.get((pos.line as usize).checked_sub(1)?)?;
    let at = &l[l.char_indices().nth(pos.col as usize)?.0..];
    [name, "Self"].into_iter().find(|n| at.strip_prefix(n).is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_'))).map(|n| n.chars().count() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{STACK, Target, analyze};

    /// The language's words, and the types and bounds that nothing declares
    const WORDS: &str = "let mut fn if else match for in while loop return break continue type enum extern import from export pub async await js native wasm simd relaxed as true false perform handle impl _ i32 u32 i64 f32 f64 bool String Array Map Set Jsx Promise F64Array F32Array I32Array Num Integer Float Eq Ord Hash key";

    fn names(src: &str, path: &Path, sources: &Sources) -> Vec<Name> {
        analyze(src, path, sources, Target { index: true, ..Target::default() }).index.0
    }

    /// Every name in the examples has an answer, and every declaration found is a name that is its own declaration
    #[test]
    fn every_name_of_the_examples() {
        let run = || {
            for dir in ["examples", "tests", "tests/modules", "tests/records", "tests/aliases", "tests/ts_alias", "tests/ts_generic"] {
                for f in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)).unwrap() {
                    let f = f.unwrap().path();
                    if f.extension().is_none_or(|e| e != "zsc") {
                        continue;
                    }
                    let src = std::fs::read_to_string(&f).unwrap();
                    let a = analyze(&src, &f, &Sources::default(), Target { index: true, ..Target::default() });
                    if !a.ok() {
                        continue;
                    }
                    let got = a.index.0;
                    let at: std::collections::HashSet<Pos> = got.iter().map(|n| n.pos).collect();
                    for n in &got {
                        assert!(!n.text.split('?').skip(1).any(|t| t.starts_with(|c: char| c.is_ascii_digit())) || n.text.contains("//"), "{}:{}: {}", f.display(), n.pos.line, n.text);
                        if let Some(Def::Here(p)) = &n.def {
                            assert!(got.iter().any(|d| d.pos == *p && d.def == n.def), "{}:{}: {} is declared at {p}", f.display(), n.pos.line, n.text);
                        }
                    }
                    let lines: Vec<&str> = src.split('\n').collect();
                    for (p, w) in identifiers(&src) {
                        let l = lines[p.line as usize - 1];
                        let (before, after) = (&l[..l.char_indices().nth(p.col as usize).unwrap().0], &l[l.char_indices().nth(p.col as usize).unwrap().0 + w.len()..]);
                        // (an HTML tag and its attributes, the parameters of a declaration without a body, Rust types)
                        let other = before.ends_with(['<', '/']) || after.starts_with(['=', ':']) || l.contains("wasm fn");
                        assert!(at.contains(&p) || other || WORDS.split(' ').any(|k| k == w), "{}:{p}: no answer for `{w}`", f.display());
                    }
                }
            }
        };
        std::thread::scope(|s| std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, run).unwrap().join().unwrap());
    }

    /// (the name at each `^`, which marks the character above it)
    fn asked(src: &str) -> Vec<String> {
        let (mut code, mut marks) = (String::new(), vec![]);
        for l in src.lines() {
            if l.trim_start().starts_with('^') {
                let line = code.matches('\n').count() as u32;
                marks.extend(l.char_indices().filter(|c| c.1 == '^').map(|c| Pos { line, col: c.0 as u32 }));
            } else {
                code.push_str(l);
                code.push('\n');
            }
        }
        let got = names(&code, Path::new("/nonexistent/main.zsc"), &Sources::default());
        let show = |n: &Name| format!("{}{}", n.text.replace('\n', " / "), match &n.def {
            Some(Def::Here(p)) => format!(" @{p}"),
            Some(Def::There(..)) => " @?".into(),
            None => String::new(),
        });
        marks.iter().map(|m| got.iter().filter(|n| n.pos.line == m.line && n.pos.col <= m.col && m.col < n.pos.col + n.len).map(show).collect::<Vec<_>>().join(" & ")).collect()
    }

    #[test]
    fn locals_and_shadowing() {
        let got = asked("\
fn f(x: i32) -> i32 {
     ^
  let x = [x];
      ^    ^
  let mut n = 0;
  for x in x { n += x; }
      ^    ^   ^    ^
  let g = (y) => y + n;
           ^     ^
  match Some(x) { Some(x) => g(x[0]), None => n }
                       ^       ^              ^
}
");
        assert_eq!(got, ["fn f(x: i32) -> i32 @1:3", "x: i32 @1:5"][1..].iter().map(|s| s.to_string()).chain([
            "let x: Array<i32> @2:6", "x: i32 @1:5",
            "let x: i32 @4:6", "let x: Array<i32> @2:6", "let mut n: i32 @3:10", "let x: i32 @4:6",
            "y: i32 @5:11", "y: i32 @5:11",
            "let x: Array<i32> @6:23", "let x: Array<i32> @6:23", "let mut n: i32 @3:10",
        ].map(String::from)).collect::<Vec<_>>());
    }

    #[test]
    fn declarations_and_members() {
        let got = asked("\
// A point
type P<T> = { x: T, y: T }
     ^ ^         ^
enum Shape { Dot, Circle(P<f64>, f64) }
impl P<i32> {
  fn sum(self) -> i32 { self.x + self.y }
     ^    ^                  ^
}
/// Twice
/// it
fn twice<T: Num>(v: T) -> T { v + v }
fn g(s: Shape) -> f64 {
  match s { Shape::Circle(P { x, y: h }, _) => x + twice(h), Dot => 0.0 }
            ^      ^          ^  ^  ^              ^         ^
}
fn h() -> i32 { let p = P { x: 1, y: 2 }; [p.sum()].map((k) => k + 1).len() + p.x }
                        ^   ^                ^      ^                 ^         ^
");
        assert_eq!(got, [
            "// A point / type P<T> = { x: T, y: T } @2:5", "T // a type parameter @2:7", "T // a type parameter @2:7",
            "fn P::sum(self) -> i32 @5:5", "self: P<i32> @5:9", "P<i32>.x: i32 @2:14",
            "enum Shape { Dot, Circle(P<f64>, f64) } @3:5", "Shape::Circle(P<f64>, f64) @3:18",
            "P<f64>.x: f64 @2:14 & let x: f64 @11:30", "P<f64>.y: f64 @2:20", "let h: f64 @11:36",
            "/// Twice / /// it / fn twice<T: Num>(v: T) -> T / // here: (f64) => f64 @9:3", "Shape::Dot @3:13",
            "// A point / type P<T> = { x: T, y: T } @2:5", "P<i32>.x: i32 @2:14", "fn P::sum(self) -> i32 @5:5",
            "fn Array<i32>.map((i32) => i32) -> Array<i32>", "fn Array<i32>.len() -> i32", "P<i32>.x: i32 @2:14",
        ]);
    }

    #[test]
    fn aliases() {
        let got = asked("\
// Picks one
type OnPick = (id: Id, name: String) => ()
     ^             ^
type Id = i32
type Pair<T> = (T, T)
     ^    ^     ^
type Row = { on: OnPick, p: Pair<Id> }
                 ^          ^    ^
fn f(r: Row, g: OnPick) -> Pair<i32> { r.on(1, \"a\"); g(2, \"b\"); r.p }
                ^                        ^           ^            ^
");
        let on = "// Picks one / type OnPick = (id: Id, name: String) => () @2:5";
        assert_eq!(got, [
            on, "type Id = i32 @3:5",
            "type Pair<T> = (T, T) @4:5", "T // a type parameter @4:10", "T // a type parameter @4:10",
            on, "type Pair<T> = (T, T) @4:5", "type Id = i32 @3:5",
            on, "Row.on: (i32, String) => () @5:13", "g: (i32, String) => () @6:13", "Row.p: (i32, i32) @5:25",
        ]);
    }

    #[test]
    fn variants_with_named_fields() {
        let got = asked("\
@tag(kind) enum Shape { Circle { r: f64 } = \"circle\", Dot }
                ^       ^
fn grow(s: Shape) -> Shape {
  match s { Circle { r } => Shape::Circle { r: r * 2.0 }, Dot => Dot }
            ^        ^      ^      ^           ^
}
");
        let shape = "@tag(kind) enum Shape { Circle { r: f64 } = \"circle\", Dot } @1:16";
        let circle = "Shape::Circle { r: f64 } = \"circle\" @1:24";
        assert_eq!(got, [shape, circle, circle, "let r: f64 @3:21", shape, circle, "let r: f64 @3:21"]);
    }

    #[test]
    fn a_broken_file_answers_for_the_rest() {
        let got = asked("\
fn a() -> i32 { let }
fn b(s: String) -> i32 { let n = a(); let m = n; s.len() }
                             ^                ^  ^
");
        assert_eq!(got, ["let n: _ @2:29", "let n: _ @2:29", "s: String @2:5"]);
    }

    #[test]
    fn imported_names() {
        let mut s = Sources::default();
        let lib = "// (another line)\nimport { Deep } from \"./deep.zsc\";\n\n// The area\nexport fn area(d: Deep, r: f64) -> f64 { d.k * r }\n";
        s.open(Path::new("/nonexistent/lib.zsc"), lib.into());
        s.open(Path::new("/nonexistent/deep.zsc"), "\ntype Deep = { k: f64 }\n".into());
        s.open(Path::new("/nonexistent/m.ts"), "// ts\nexport interface User { name: string }\n".into());
        let src = "import { area } from \"./lib.zsc\";\nimport type { User } from \"./m.ts\";\nfn f(u: User) -> f64 { area(Deep { k: 1.0 }, 2.0) }\nfn g(u: User) -> String { u.name }\n";
        let got = names(src, Path::new("/nonexistent/main.zsc"), &s);
        let at = |line, col| {
            let n = got.iter().find(|n| n.pos == Pos { line, col }).unwrap_or_else(|| panic!("{line}:{col}: {got:?}"));
            let Some(Def::There(p, _, at)) = &n.def else { panic!("{n:?}") };
            format!("{} @{}:{at}", n.text, p.file_name().unwrap().to_str().unwrap())
        };
        let area = "// The area\nexport fn area(d: Deep, r: f64) -> f64 @lib.zsc:5:10";
        assert_eq!((at(1, 9), at(3, 23)), (area.into(), area.into()));
        assert_eq!((at(3, 28), at(3, 35)), ("type Deep = { k: f64 } @deep.zsc:2:5".into(), "Deep.k: f64 @deep.zsc:2:14".into()));
        assert_eq!((at(2, 14), at(4, 28)), ("type User = { name: String } @m.ts:2:17".into(), "User.name: String @m.ts:2:17".into()));
        // another name for a type
        s.open(Path::new("/nonexistent/al.zsc"), "import { Deep } from \"./deep.zsc\";\n// On a deep one\nexport type OnDeep = (d: Deep) => ()\n".into());
        let got = names("import { OnDeep } from \"./al.zsc\";\nfn f(on: OnDeep) -> () { }\n", Path::new("/nonexistent/main.zsc"), &s);
        for p in [Pos { line: 1, col: 9 }, Pos { line: 2, col: 9 }] {
            let n = got.iter().find(|n| n.pos == p).unwrap_or_else(|| panic!("{p}: {got:?}"));
            assert_eq!(n.text, "// On a deep one\ntype OnDeep = (d: Deep) => ()");
            assert!(matches!(&n.def, Some(Def::There(p, _, Pos { line: 3, col: 12 })) if p.ends_with("al.zsc")), "{n:?}");
        }
        // a TS file's
        s.open(Path::new("/nonexistent/id.ts"), "type Id = number;\nexport type OnId = (id: Id) => void;\n".into());
        let got = names("import { OnId } from \"./id.ts\";\nfn f(on: OnId) -> () { }\n", Path::new("/nonexistent/main.zsc"), &s);
        for p in [Pos { line: 1, col: 9 }, Pos { line: 2, col: 9 }] {
            let n = got.iter().find(|n| n.pos == p).unwrap_or_else(|| panic!("{p}: {got:?}"));
            assert_eq!(n.text, "type OnId = (id: f64) => ()");
            assert!(matches!(&n.def, Some(Def::There(p, _, Pos { line: 2, col: 12 })) if p.ends_with("id.ts")), "{n:?}");
        }
        // (with type parameters)
        s.open(Path::new("/nonexistent/page.ts"), "export type On<T = string> = (at: T) => void;\nexport interface Page<T> { items: T[]; on?: On<T>; keys: On }\nexport type Res<T> = { kind: \"ok\"; value: T } | { kind: \"none\" };\n".into());
        let src = "import { On, Page, Res } from \"./page.ts\";\nfn f(p: Page<f64>, on: On<i32>, r: Res<f64>) -> f64 { on(1); match r { Ok(v) => v, None => p.items[0] } }\n";
        let got = names(src, Path::new("/nonexistent/main.zsc"), &s);
        let at = |line: u32, col: u32| {
            let n = got.iter().find(|n| n.pos == Pos { line, col }).unwrap_or_else(|| panic!("{line}:{col}: {got:?}"));
            let Some(Def::There(p, _, pos)) = &n.def else { panic!("{n:?}") };
            assert!(p.ends_with("page.ts"), "{n:?}");
            format!("{} @{pos}", n.text)
        };
        assert_eq!((at(1, 9), at(2, 23)), ("type On<T> = (at: T) => () @1:12".into(), "type On<T> = (at: T) => () @1:12".into()));
        assert_eq!(at(2, 8), "type Page<T> = { items: Array<T>, on?: (at: T) => (), keys: (at: String) => () } @2:17");
        let res = "@tag(kind) enum Res<T> { Ok { value: T } = \"ok\", None = \"none\" } @3:12";
        assert_eq!((at(2, 35), at(2, 71)), (res.into(), "Res<T>::Ok { value: T } = \"ok\" @3:12".into()));
        assert_eq!(at(2, 93), "Page<f64>.items: Array<f64> @2:17");
        // a TS file's function
        s.open(Path::new("/nonexistent/f.ts"), "export const pick = <T>(xs: T[], n?: number): T | null => null;\n".into());
        let got = names("import { pick } from \"./f.ts\";\nfn f() -> Option<i32> { pick([1], None) }\n", Path::new("/nonexistent/main.zsc"), &s);
        let found: Vec<_> = got.iter().filter(|n| n.text.starts_with("fn pick")).map(|n| (n.pos.line, n.text.as_str(), matches!(&n.def, Some(Def::There(p, _, Pos { line: 1, col: 13 })) if p.ends_with("f.ts")))).collect();
        let text = "fn pick<T>(Array<T>, Option<f64>) -> Option<T>";
        let called = format!("{text}\n// here: (Array<i32>, Option<f64>) => Option<i32>");
        assert_eq!(found, [(1, text, true), (2, called.as_str(), true)]);
    }

    /// A standard module's function: its text and comment, and no place to go to
    #[test]
    fn standard_names() {
        let src = "import { now_ms } from \"std:time\";\n@native fn f() -> i64 { now_ms() }\n";
        let got = names(src, Path::new("/nonexistent/main.zsc"), &Sources::default());
        for (line, col) in [(1, 9), (2, 24)] {
            let n = got.iter().find(|n| n.pos == Pos { line, col }).unwrap_or_else(|| panic!("{line}:{col}: {got:?}"));
            assert_eq!((n.text.as_str(), &n.def), ("// The time since 1970\nexport native fn now_ms() -> i64", &None));
        }
    }

    fn identifiers(src: &str) -> Vec<(Pos, String)> {
        Parser::new(src).identifiers()
    }
}
