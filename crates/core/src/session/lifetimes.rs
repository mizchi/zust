//! Allow-by-default lifetime lints a crate may deny (for itself, or on a module, an impl or an item; also by their
//! group `rust_2018_idioms`, or at warn under `deny(warnings)`): elided_lifetimes_in_paths (a path in a fn's signature
//! to a type or a trait of the program's with lifetime parameters that writes none), redundant_lifetimes (a lifetime parameter
//! that the item's bounds and the well-formedness of its signature prove equal to an earlier one, or to 'static) and
//! explicit_outlives_requirements (an outlives bound of a struct, an enum or a union that rustc infers from its fields
//! anyway); and, of `impl Trait` results, impl_trait_overcaptures (group `rust_2024_compatibility`: before edition
//! 2024, one that edition 2024 would make capture a lifetime it does not capture now) and impl_trait_redundant_captures
//! (a `use<..>` that lists every parameter in scope). Looked at only where the source names one of them or the group.

use super::parens::{self, Levels, ScopedLevel};
use crate::fxhash::FxMap;
use crate::lexer::{ItemKind as SrcKind, SrcItem};
use crate::parse::{Bound, Fields, FnSig, GArg, GParam, Generics, ItemKind, Path, Seg, Ty};

const ELIDED: usize = 0;
const REDUNDANT: usize = 1;
const OUTLIVES: usize = 2;
const OVERCAPTURES: usize = 3;
const REDUNDANT_CAPTURES: usize = 4;
const LINTS: [(&str, &str); 5] = [
    ("elided_lifetimes_in_paths", "rust_2018_idioms"),
    ("redundant_lifetimes", "redundant_lifetimes"),
    ("explicit_outlives_requirements", "rust_2018_idioms"),
    ("impl_trait_overcaptures", "rust_2024_compatibility"),
    ("impl_trait_redundant_captures", "impl_trait_redundant_captures"),
];

/// Whether the source names one of the lints or their group: the gate before any work
pub(super) fn named(src0: &str) -> bool {
    src0.contains("_lifetimes")
        || src0.contains("explicit_outlives_requirements")
        || src0.contains("rust_2018_idioms")
        || src0.contains("impl_trait_")
        || src0.contains("rust_2024_compatibility")
}

/// A lint's levels the items' texts do not show: the crate's, and those of the modules, impls and traits around
struct Scope {
    lint: &'static str,
    group: &'static str,
    crate_levels: Levels,
    around: Vec<ScopedLevel>,
}

impl Scope {
    fn new(own0: &str, offset: usize, (lint, group): (&'static str, &'static str)) -> Option<Scope> {
        if !own0.contains(lint) && !own0.contains(group) {
            return None;
        }
        let crate_levels = parens::crate_levels_in_group(own0, lint, group, (0, false));
        let around = parens::levels_around_in_group(own0, offset, lint, group, true)?;
        Some(Scope { lint, group, crate_levels, around })
    }

    /// Whether the lint is denied for an item (its text, starting with its own attributes) at pos0 of the source as
    /// written
    fn denied(&self, text: &str, pos0: usize) -> bool {
        let mut at = self.crate_levels;
        parens::apply_surrounding(&mut at, &self.around, pos0);
        let attrs = super::leading_attrs(text);
        if attrs.contains(self.lint) || attrs.contains(self.group) || attrs.contains("warnings") {
            for (_, _, level, names) in super::lint_attrs_in_group(attrs, self.lint, self.group) {
                parens::apply(&mut at, level, names);
            }
        }
        parens::denied(at)
    }
}

/// What an outlives predicate is of: a lifetime (with its `'`), a type parameter, or another type
#[derive(Clone, PartialEq, Debug)]
enum Subj {
    Lt(String),
    Param(String),
    Other,
}

/// An outlives predicate of a struct's / enum's / union's header as written: in rustc's order, the parameters' own
/// bounds, then the where clause's. Offsets in the item's text
struct HPred {
    subj: Subj,
    inline: bool,
    /// Where rustc's span of it starts: an inline one at its `:`
    start: usize,
    /// Its bounds: the lifetime if it is one, where it starts and ends
    bounds: Vec<(Option<String>, usize, usize)>,
}

/// A struct's / enum's / union's header, read from its tokens
struct Header {
    /// (name, with its `'` for a lifetime; 0 a lifetime, 1 a type, 2 a const)
    params: Vec<(String, u8)>,
    preds: Vec<HPred>,
    /// Just past the generics' `>`
    generics_end: usize,
    /// The `where`
    where_at: Option<usize>,
    tuple: bool,
    /// Type parameters with a `?Sized` bound
    unsized_params: Vec<String>,
}

type Toks = Vec<(u8, usize, usize)>;

fn tk<'t>(text: &'t str, toks: &Toks, k: usize) -> &'t str {
    toks.get(k).map_or("", |t| &text[t.1..t.2])
}

fn is_lt(text: &str, toks: &Toks, k: usize) -> bool {
    toks.get(k).is_some_and(|t| t.0 == 0 && t.1 > 0 && text.as_bytes()[t.1 - 1] == b'\'')
}

/// The token past the bracket that the one at k opens (`<` counts, not `->`'s `>`)
fn close_of(text: &str, toks: &Toks, k: usize) -> usize {
    let mut d = 0i32;
    for j in k..toks.len() {
        match tk(text, toks, j) {
            "<" | "(" | "[" | "{" => d += 1,
            ">" if j > 0 && toks[j - 1].2 == toks[j].1 && matches!(tk(text, toks, j - 1), "-" | "=") => {}
            ">" | ")" | "]" | "}" => {
                d -= 1;
                if d == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

/// The tokens of a..b split at the `sep`s outside brackets
fn split_at(text: &str, toks: &Toks, a: usize, b: usize, sep: &str) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut from, mut j) = (a, a);
    while j < b {
        let t = tk(text, toks, j);
        if t == sep {
            out.push((from, j));
            from = j + 1;
            j += 1;
        } else if matches!(t, "<" | "(" | "[" | "{") {
            j = close_of(text, toks, j).min(b);
        } else {
            j += 1;
        }
    }
    out.push((from, b));
    out
}

/// A `:` at k that is not half of a `::`
fn single_colon(text: &str, toks: &Toks, k: usize) -> bool {
    tk(text, toks, k) == ":"
        && !(k + 1 < toks.len() && toks[k + 1].1 == toks[k].2 && tk(text, toks, k + 1) == ":")
        && !(k > 0 && toks[k - 1].2 == toks[k].1 && tk(text, toks, k - 1) == ":")
}

/// The bounds in tokens a..b: (the lifetime, start, end) of each; and whether one is `?Sized`
fn bounds_of(text: &str, toks: &Toks, a: usize, b: usize) -> (Vec<(Option<String>, usize, usize)>, bool) {
    let mut maybe_unsized = false;
    let mut out = vec![];
    if a >= b {
        return (out, false);
    }
    for (x, y) in split_at(text, toks, a, b, "+") {
        if x >= y {
            continue;
        }
        if y == x + 1 && is_lt(text, toks, x) {
            out.push((Some(format!("'{}", tk(text, toks, x))), toks[x].1 - 1, toks[x].2));
        } else {
            maybe_unsized |= tk(text, toks, x) == "?" && tk(text, toks, x + 1) == "Sized";
            out.push((None, toks[x].1, toks[y - 1].2));
        }
    }
    (out, maybe_unsized)
}

fn header(text: &str, toks: &Toks) -> Option<Header> {
    // (the keyword, outside the attributes' and the visibility's brackets)
    let mut k = 0;
    while k < toks.len() {
        match tk(text, toks, k) {
            "(" | "[" | "{" => k = close_of(text, toks, k),
            "struct" | "enum" | "union" if toks[k].0 == 0 => break,
            _ => k += 1,
        }
    }
    let is_struct = tk(text, toks, k) == "struct";
    k += 2;
    let mut h = Header { params: vec![], preds: vec![], generics_end: toks.get(k - 1)?.2, where_at: None, tuple: false, unsized_params: vec![] };
    let mut where_preds = vec![];
    if tk(text, toks, k) == "<" {
        let end = close_of(text, toks, k);
        h.generics_end = toks.get(end - 1)?.2;
        for (mut a, b) in split_at(text, toks, k + 1, end - 1, ",") {
            while tk(text, toks, a) == "#" && a < b {
                a = close_of(text, toks, a + 1);
            }
            if a >= b {
                continue;
            }
            if is_lt(text, toks, a) {
                let name = format!("'{}", tk(text, toks, a));
                if single_colon(text, toks, a + 1) && a + 1 < b {
                    let (bounds, _) = bounds_of(text, toks, a + 2, b);
                    h.preds.push(HPred { subj: Subj::Lt(name.clone()), inline: true, start: toks[a + 1].1, bounds });
                }
                h.params.push((name, 0));
            } else if tk(text, toks, a) == "const" {
                h.params.push((tk(text, toks, a + 1).to_string(), 2));
            } else {
                let name = tk(text, toks, a).to_string();
                if single_colon(text, toks, a + 1) && a + 1 < b {
                    let e = split_at(text, toks, a + 2, b, "=")[0].1;
                    let (bounds, maybe_unsized) = bounds_of(text, toks, a + 2, e);
                    if maybe_unsized {
                        h.unsized_params.push(name.clone());
                    }
                    h.preds.push(HPred { subj: Subj::Param(name.clone()), inline: true, start: toks[a + 1].1, bounds });
                }
                h.params.push((name, 1));
            }
        }
        k = end;
    }
    if is_struct && tk(text, toks, k) == "(" {
        h.tuple = true;
        k = close_of(text, toks, k);
    }
    if tk(text, toks, k) == "where" {
        h.where_at = Some(toks[k].1);
        let mut end = k + 1;
        while end < toks.len() && !matches!(tk(text, toks, end), "{" | ";") {
            end = if matches!(tk(text, toks, end), "<" | "(" | "[") { close_of(text, toks, end) } else { end + 1 };
        }
        for (a, b) in split_at(text, toks, k + 1, end.min(toks.len()), ",") {
            if a >= b {
                continue;
            }
            let s = if tk(text, toks, a) == "for" && tk(text, toks, a + 1) == "<" { close_of(text, toks, a + 1) } else { a };
            let Some(colon) = (s..b).find(|&j| single_colon(text, toks, j)) else { continue };
            let subj = if colon == s + 1 && is_lt(text, toks, s) {
                Subj::Lt(format!("'{}", tk(text, toks, s)))
            } else if colon == s + 1 && h.params.iter().any(|p| p.1 == 1 && p.0 == tk(text, toks, s)) {
                Subj::Param(tk(text, toks, s).to_string())
            } else {
                Subj::Other
            };
            let (bounds, maybe_unsized) = bounds_of(text, toks, colon + 1, b);
            if let (true, Subj::Param(p)) = (maybe_unsized, &subj) {
                h.unsized_params.push(p.clone());
            }
            let start = if is_lt(text, toks, a) { toks[a].1 - 1 } else { toks[a].1 };
            where_preds.push(HPred { subj, inline: false, start, bounds });
        }
    }
    h.preds.extend(where_preds);
    Some(h)
}

/// A predicate rustc infers for an ADT from its fields (`from`: the ADT and the predicate of its header it was
/// written as, where it comes from one, which does not make that predicate inferable: a recursive type,
/// explicit-outlives-recursive-119228.rs)
#[derive(Clone, Debug)]
struct Inferred {
    subj: Subj,
    region: String,
    from: Option<(u32, u32)>,
}

struct Adt {
    name: String,
    /// The item's index
    at: usize,
    h: Header,
    fields: Vec<Ty>,
    inferred: Vec<Inferred>,
}

/// The program's structs, enums and unions, and its type names
struct Model {
    adts: Vec<Adt>,
    /// The ADT of a name declared once
    adt_names: FxMap<String, usize>,
    /// The lifetime parameter count of each struct, enum, union, type alias and trait of the program by its name
    /// (u32::MAX: declared more than once)
    lts: FxMap<String, u32>,
    /// The program's type aliases: name, generics and type (None where the name is declared more than once)
    aliases: Vec<(String, Generics, Option<Ty>)>,
}

/// What a type's outlives reduce to (rustc's outlives components)
enum Comp {
    Region(String),
    Param(String),
}

/// Where types are looked at: the type parameters in scope and `Self`'s type
struct Cx<'m> {
    m: &'m Model,
    tparams: Vec<&'m str>,
    self_ty: Option<&'m Ty>,
}

impl Cx<'_> {
    fn param(&self, p: &Path) -> Option<String> {
        let [s] = p.segs.as_slice() else { return None };
        (s.args.is_empty() && self.tparams.contains(&s.name.as_str())).then(|| s.name.clone())
    }

    /// A projection (`T::Item`, `Self::Item`) or a type alias of the program's (expand: its type, which rustc sees):
    /// no components
    fn opaque(&self, p: &Path) -> bool {
        (p.segs.len() > 1 && (p.segs[0].name == "Self" || self.tparams.contains(&p.segs[0].name.as_str())))
            || p.segs.last().is_some_and(|s| self.m.aliases.iter().any(|a| a.0 == s.name))
    }

    /// The type a path to a type alias of the program's stands for, its arguments put in
    fn expand(&self, p: &Path) -> Option<Ty> {
        let s = p.segs.last()?;
        if self.tparams.contains(&p.segs[0].name.as_str()) || matches!(p.segs[0].name.as_str(), "std" | "core" | "alloc" | "Self") {
            return None;
        }
        let (_, g, t) = self.m.aliases.iter().find(|a| a.0 == s.name)?;
        let mut t = t.clone()?;
        let lts: Vec<(&str, &str)> = lifetimes(g).map(String::as_str).zip(s.args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l.as_str()) } else { None })).collect();
        let tys: Vec<(&str, &Ty)> = type_params(g).zip(s.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None })).collect();
        subst(&mut t, &lts, &tys, 0);
        Some(t)
    }

    fn adt_of(&self, p: &Path) -> Option<usize> {
        let s = p.segs.last()?;
        if matches!(p.segs[0].name.as_str(), "std" | "core" | "alloc") || self.param(p).is_some() || self.tparams.contains(&s.name.as_str()) {
            return None;
        }
        self.m.adt_names.get(&s.name).copied()
    }

    /// The components of t: the regions it names (not elided ones, bound where they are) and the type parameters in
    /// it, through references, pointers, arrays, tuples, fn pointers, trait objects and paths' arguments
    fn comps(&self, t: &Ty, out: &mut Vec<Comp>, d: u32) {
        if d > 24 {
            return;
        }
        match t {
            Ty::Ref(l, _, i) => {
                if let Some(l) = l {
                    out.push(Comp::Region(l.clone()));
                }
                self.comps(i, out, d + 1);
            }
            Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => self.comps(i, out, d + 1),
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.comps(t, out, d + 1)),
            Ty::Fn(ps, r, _) => {
                ps.iter().for_each(|t| self.comps(t, out, d + 1));
                self.comps(r, out, d + 1);
            }
            Ty::Dyn(bs) => {
                for b in bs {
                    match b {
                        Bound::Lifetime(l) => out.push(Comp::Region(l.clone())),
                        Bound::Trait(_, p) => self.arg_comps(p, out, d),
                    }
                }
            }
            Ty::Path(None, p) => {
                if let Some(n) = self.param(p) {
                    out.push(Comp::Param(n));
                } else if p.segs.len() == 1 && p.segs[0].name == "Self" {
                    if let Some(s) = self.self_ty {
                        self.comps(s, out, d + 1);
                    }
                } else if let Some(e) = self.expand(p) {
                    self.comps(&e, out, d + 1);
                } else if !self.opaque(p) {
                    self.arg_comps(p, out, d);
                }
            }
            _ => {}
        }
    }

    fn arg_comps(&self, p: &Path, out: &mut Vec<Comp>, d: u32) {
        for s in &p.segs {
            for a in &s.args {
                match a {
                    GArg::Lifetime(l) if l != "'_" => out.push(Comp::Region(l.clone())),
                    GArg::Ty(t) | GArg::Bind(_, t) => self.comps(t, out, d + 1),
                    _ => {}
                }
            }
            if let Some((ins, o)) = &s.fn_args {
                ins.iter().for_each(|t| self.comps(t, out, d + 1));
                if let Some(o) = o {
                    self.comps(o, out, d + 1);
                }
            }
        }
    }

    /// An ADT's predicate as instantiated by a path's arguments: what it is of and the region
    fn instantiate<'p>(&self, a: &Adt, p: &'p Path, subj: &Subj, region: &str) -> Option<(Result<String, &'p Ty>, String)> {
        let s = p.segs.last()?;
        let lts: Vec<&str> = s.args.iter().filter_map(|g| if let GArg::Lifetime(l) = g { Some(l.as_str()) } else { None }).collect();
        let tys: Vec<&Ty> = s.args.iter().filter_map(|g| if let GArg::Ty(t) = g { Some(t) } else { None }).collect();
        let lt = |r: &str| -> Option<String> {
            if r == "'static" {
                return Some(r.to_string());
            }
            let i = a.h.params.iter().filter(|p| p.1 == 0).position(|p| p.0 == r)?;
            lts.get(i).filter(|l| **l != "'_").map(|l| l.to_string())
        };
        let region = lt(region)?;
        let subj = match subj {
            Subj::Lt(l) => Ok(lt(l)?),
            Subj::Param(n) => Err(*tys.get(a.h.params.iter().filter(|p| p.1 == 1).position(|p| p.0 == *n)?)?),
            Subj::Other => return None,
        };
        Some((subj, region))
    }

    /// The outlives predicates of ADT j: its inferred ones (`inferred`), then those its header writes
    fn adt_preds(&self, j: usize, inferred: &[Inferred]) -> Vec<(Subj, String, Option<(u32, u32)>)> {
        let mut v: Vec<_> = inferred.iter().map(|i| (i.subj.clone(), i.region.clone(), i.from)).collect();
        for (k, hp) in self.m.adts[j].h.preds.iter().enumerate() {
            v.extend(hp.bounds.iter().filter_map(|b| b.0.clone()).map(|r| (hp.subj.clone(), r, Some((j as u32, k as u32)))));
        }
        v
    }
}

/// t with the lifetimes and the type parameters of lts and tys replaced (an alias's arguments)
fn subst(t: &mut Ty, lts: &[(&str, &str)], tys: &[(&str, &Ty)], d: u32) {
    if d > 24 {
        return;
    }
    let lt = |l: &mut String| {
        if let Some(x) = lts.iter().find(|x| x.0 == l.as_str()) {
            *l = x.1.to_string();
        }
    };
    match t {
        Ty::Ref(l, _, i) => {
            if let Some(l) = l {
                lt(l);
            }
            subst(i, lts, tys, d + 1);
        }
        Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => subst(i, lts, tys, d + 1),
        Ty::Tuple(ts) => ts.iter_mut().for_each(|t| subst(t, lts, tys, d + 1)),
        Ty::Fn(ps, r, _) => ps.iter_mut().chain(std::iter::once(&mut **r)).for_each(|t| subst(t, lts, tys, d + 1)),
        Ty::Impl(bs) | Ty::Dyn(bs) => {
            for b in bs {
                match b {
                    Bound::Lifetime(l) => lt(l),
                    Bound::Trait(_, p) => subst_path(p, lts, tys, d),
                }
            }
        }
        Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() && tys.iter().any(|x| x.0 == p.segs[0].name) => {
            if let Some(x) = tys.iter().find(|x| x.0 == p.segs[0].name) {
                *t = x.1.clone();
            }
        }
        Ty::Path(q, p) => {
            if let Some(q) = q {
                subst(q, lts, tys, d + 1);
            }
            subst_path(p, lts, tys, d);
        }
        _ => {}
    }
}

fn subst_path(p: &mut Path, lts: &[(&str, &str)], tys: &[(&str, &Ty)], d: u32) {
    for s in &mut p.segs {
        for a in &mut s.args {
            match a {
                GArg::Lifetime(l) => {
                    if let Some(x) = lts.iter().find(|x| x.0 == l.as_str()) {
                        *l = x.1.to_string();
                    }
                }
                GArg::Ty(t) | GArg::Bind(_, t) => subst(t, lts, tys, d + 1),
                _ => {}
            }
        }
        if let Some((ins, o)) = &mut s.fn_args {
            ins.iter_mut().chain(o.as_deref_mut()).for_each(|t| subst(t, lts, tys, d + 1));
        }
    }
}

/// rustc's insert_outlives_predicate for an ADT whose lifetimes are lts and type parameters cx.tparams: what (a
/// region or a type) must outlive the region, into out (once each, the first origin kept)
fn insert(cx: &Cx, lts: &[&str], what: Result<&str, &Ty>, region: &str, from: Option<(u32, u32)>, out: &mut Vec<Inferred>) {
    let free = |r: &str| r == "'static" || lts.contains(&r);
    if !free(region) {
        return;
    }
    let mut push = |subj: Subj| {
        if !out.iter().any(|i| i.subj == subj && i.region == region) {
            out.push(Inferred { subj, region: region.to_string(), from });
        }
    };
    match what {
        Ok(r) => {
            if free(r) {
                push(Subj::Lt(r.to_string()));
            }
        }
        Err(t) => {
            let mut cs = vec![];
            cx.comps(t, &mut cs, 0);
            for c in cs {
                match c {
                    Comp::Region(r) if free(&r) => push(Subj::Lt(r)),
                    Comp::Param(p) => push(Subj::Param(p)),
                    _ => {}
                }
            }
        }
    }
}

/// rustc's insert_required_predicates_to_be_wf over each type in t (`global`: what is inferred so far)
fn required(cx: &Cx, lts: &[&str], t: &Ty, global: &[Vec<Inferred>], out: &mut Vec<Inferred>, d: u32) {
    if d > 24 {
        return;
    }
    let path = |p: &Path, out: &mut Vec<Inferred>| {
        for s in &p.segs {
            for a in &s.args {
                if let GArg::Ty(t) | GArg::Bind(_, t) = a {
                    required(cx, lts, t, global, out, d + 1);
                }
            }
            if let Some((ins, o)) = &s.fn_args {
                ins.iter().chain(o.as_deref()).for_each(|t| required(cx, lts, t, global, out, d + 1));
            }
        }
    };
    match t {
        Ty::Ref(r, _, i) => {
            if let Some(r) = r {
                insert(cx, lts, Err(i), r, None, out);
            }
            required(cx, lts, i, global, out, d + 1);
        }
        Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => required(cx, lts, i, global, out, d + 1),
        Ty::Tuple(ts) => ts.iter().for_each(|t| required(cx, lts, t, global, out, d + 1)),
        Ty::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).for_each(|t| required(cx, lts, t, global, out, d + 1)),
        Ty::Dyn(bs) => bs.iter().for_each(|b| if let Bound::Trait(_, p) = b { path(p, out) }),
        Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self" => {
            if let Some(s) = cx.self_ty {
                required(cx, lts, s, global, out, d + 1);
            }
        }
        Ty::Path(None, p) if cx.expand(p).is_some() => {
            if let Some(e) = cx.expand(p) {
                required(cx, lts, &e, global, out, d + 1);
            }
        }
        Ty::Path(q, p) => {
            if let (None, Some(j)) = (q, cx.adt_of(p)) {
                let a = &cx.m.adts[j];
                for (subj, region, from) in cx.adt_preds(j, &global[j]) {
                    if let Some((what, region)) = cx.instantiate(a, p, &subj, &region) {
                        insert(cx, lts, what.as_ref().map(String::as_str).map_err(|t| *t), &region, from, out);
                    }
                }
            }
            if let Some(q) = q {
                required(cx, lts, q, global, out, d + 1);
            }
            path(p, out);
        }
        _ => {}
    }
}

impl Model {
    fn build(src: &str, items: &[SrcItem], parsed: &[Option<crate::parse::Item>]) -> Model {
        let mut m = Model { adts: vec![], adt_names: FxMap::default(), lts: FxMap::default(), aliases: vec![] };
        let mut identity = vec![];
        let count = |m: &mut Model, name: &str, g: &Generics| {
            let n = g.params.iter().filter(|p| matches!(p, GParam::Lifetime(_))).count() as u32;
            m.lts.entry(name.to_string()).and_modify(|c| *c = u32::MAX).or_insert(n);
        };
        let mut seen: FxMap<String, u32> = FxMap::default();
        for (at, (it, p)) in items.iter().zip(parsed).enumerate() {
            let Some(p) = p else { continue };
            let (name, g, fields): (&String, &Generics, Vec<&Ty>) = match &p.kind {
                ItemKind::Struct(n, g, f) | ItemKind::Union(n, g, f) => (n, g, field_tys(f)),
                ItemKind::Enum(n, g, vs) => (n, g, vs.iter().flat_map(|v| field_tys(&v.1)).collect()),
                ItemKind::Type(n, g, _, t) if it.kind == SrcKind::Normal => {
                    count(&mut m, n, g);
                    match m.aliases.iter_mut().find(|a| a.0 == *n) {
                        Some(a) => a.2 = None,
                        None => m.aliases.push((n.clone(), g.clone(), t.clone())),
                    }
                    continue;
                }
                ItemKind::Trait(n, g, _, _) => {
                    count(&mut m, n, g);
                    continue;
                }
                _ => continue,
            };
            count(&mut m, name, g);
            *seen.entry(name.clone()).or_default() += 1;
            let text = &src[it.start..it.end];
            let toks = crate::lexer::tokenize(text.as_bytes());
            let Some(h) = header(text, &toks) else { continue };
            // (`Self` in a field: the type with its own parameters)
            let args = g.params.iter().filter_map(|p| match p {
                GParam::Lifetime(l) => Some(GArg::Lifetime(l.clone())),
                GParam::Ty(n, ..) => Some(GArg::Ty(Ty::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n.clone(), args: vec![], fn_args: None, text: String::new() }], pos: Default::default() }))),
                GParam::Const(..) => None,
            });
            identity.push(Ty::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: name.clone(), args: args.collect(), fn_args: None, text: String::new() }], pos: Default::default() }));
            m.adts.push(Adt { name: name.clone(), at, h, fields: fields.into_iter().cloned().collect(), inferred: vec![] });
        }
        for (i, a) in m.adts.iter().enumerate() {
            if seen.get(&a.name) == Some(&1) {
                m.adt_names.insert(a.name.clone(), i);
            }
        }
        // (rustc's infer_predicates: each ADT's inferred predicates again, until none is added)
        let mut global: Vec<Vec<Inferred>> = vec![vec![]; m.adts.len()];
        for _ in 0..32 {
            let mut added = false;
            for i in 0..m.adts.len() {
                let a = &m.adts[i];
                let cx = Cx { m: &m, tparams: a.h.params.iter().filter(|p| p.1 == 1).map(|p| p.0.as_str()).collect(), self_ty: identity.get(i) };
                let lts: Vec<&str> = a.h.params.iter().filter(|p| p.1 == 0).map(|p| p.0.as_str()).collect();
                let mut req = vec![];
                for f in &a.fields {
                    required(&cx, &lts, f, &global, &mut req, 0);
                }
                if req.len() > global[i].len() {
                    global[i] = req;
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        for (a, g) in m.adts.iter_mut().zip(global) {
            a.inferred = g;
        }
        m
    }
}

fn field_tys(f: &Fields) -> Vec<&Ty> {
    match f {
        Fields::Unit => vec![],
        Fields::Tuple(ts) => ts.iter().collect(),
        Fields::Named(fs) => fs.iter().map(|f| &f.1).collect(),
    }
}

/// explicit_outlives_requirements for an ADT: where rustc's first span of its lint starts (the bounds' spans, a
/// predicate's, or the where clause's when all of it goes; ExplicitOutlivesRequirements::check_item)
fn explicit_outlives(i: usize, a: &Adt, external: impl Fn(usize) -> bool) -> Option<usize> {
    if a.inferred.is_empty() {
        return None;
    }
    let num_where = a.h.preds.iter().filter(|p| !p.inline).count();
    let (mut starts, mut where_starts, mut dropped_where, mut partial_inline) = (vec![], vec![], 0, false);
    for (k, p) in a.h.preds.iter().enumerate() {
        // (not a bound of a type parameter that may be unsized: it can set the default lifetime of a trait object
        // argument, lint/explicit-outlives-unsized-object-lifetime.rs)
        let relevant: Vec<&str> = match &p.subj {
            Subj::Param(n) if a.h.unsized_params.contains(n) => continue,
            Subj::Other => continue,
            s => a.inferred.iter().filter(|x| x.subj == *s && x.from != Some((i as u32, k as u32))).map(|x| x.region.as_str()).collect(),
        };
        if relevant.is_empty() {
            continue;
        }
        let inferable: Vec<usize> = (0..p.bounds.len())
            // A bound can come from a dependency even in a local template.
            .filter(|&j| !external(p.bounds[j].1) && p.bounds[j].0.as_deref().is_some_and(|l| l != "'static" && relevant.contains(&l) && a.h.params.iter().any(|q| q.1 == 0 && q.0 == l)))
            .collect();
        if inferable.len() == p.bounds.len() {
            if p.inline {
                starts.push(p.start);
            } else {
                dropped_where += 1;
                where_starts.push(p.start);
            }
        } else if let Some(&j) = inferable.first() {
            // (rustc's consolidate_outlives_bound_spans: from the first bound, or from the end of the one before)
            where_starts.push(if j == 0 { p.bounds[0].1 } else { p.bounds[j - 1].2 });
            partial_inline |= p.inline;
        }
    }
    if num_where > 0 && dropped_where == num_where && !partial_inline {
        starts.push(if a.h.tuple { a.h.where_at? } else { a.h.generics_end });
    } else {
        starts.extend(where_starts);
    }
    starts.into_iter().min()
}

/// The lifetimes a type names
fn names_in(t: &Ty, out: &mut Vec<String>) {
    match t {
        Ty::Ref(l, _, i) => {
            out.extend(l.iter().cloned());
            names_in(i, out);
        }
        Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => names_in(i, out),
        Ty::Tuple(ts) => ts.iter().for_each(|t| names_in(t, out)),
        Ty::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).for_each(|t| names_in(t, out)),
        Ty::Impl(bs) | Ty::Dyn(bs) => bounds_names(bs, out),
        Ty::Path(q, p) => {
            if let Some(q) = q {
                names_in(q, out);
            }
            path_names(p, out);
        }
        _ => {}
    }
}

fn path_names(p: &Path, out: &mut Vec<String>) {
    for s in &p.segs {
        for a in &s.args {
            match a {
                GArg::Lifetime(l) => out.push(l.clone()),
                GArg::Ty(t) | GArg::Bind(_, t) => names_in(t, out),
                _ => {}
            }
        }
        if let Some((ins, o)) = &s.fn_args {
            ins.iter().chain(o.as_deref()).for_each(|t| names_in(t, out));
        }
    }
}

fn bounds_names(bs: &[Bound], out: &mut Vec<String>) {
    for b in bs {
        match b {
            Bound::Lifetime(l) => out.push(l.clone()),
            Bound::Trait(_, p) => path_names(p, out),
        }
    }
}

/// t with a region of its own for each lifetime a fn's signature elides (`&T`, `'_`, `S` for `S<'a>`): not in a fn
/// pointer's or an `Fn(..)` bound's types, whose elided ones are theirs
fn name_elided(t: &mut Ty, m: &Model, k: &mut u32, bound: bool, d: u32) {
    if d > 24 {
        return;
    }
    let fresh = |k: &mut u32| {
        *k += 1;
        format!("'#{k}")
    };
    match t {
        Ty::Ref(l, _, i) => {
            if !bound && l.as_deref().is_none_or(|l| l == "'_") {
                *l = Some(fresh(k));
            }
            name_elided(i, m, k, bound, d + 1);
        }
        Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => name_elided(i, m, k, bound, d + 1),
        Ty::Tuple(ts) => ts.iter_mut().for_each(|t| name_elided(t, m, k, bound, d + 1)),
        Ty::Fn(ps, r, _) => ps.iter_mut().chain(std::iter::once(&mut **r)).for_each(|t| name_elided(t, m, k, true, d + 1)),
        Ty::Path(None, p) => {
            let n = p.segs.len();
            for (j, s) in p.segs.iter_mut().enumerate() {
                for a in s.args.iter_mut() {
                    match a {
                        GArg::Lifetime(l) if l == "'_" && !bound => *l = fresh(k),
                        GArg::Ty(t) | GArg::Bind(_, t) => name_elided(t, m, k, bound, d + 1),
                        _ => {}
                    }
                }
                if let Some((ins, o)) = &mut s.fn_args {
                    ins.iter_mut().chain(o.as_deref_mut()).for_each(|t| name_elided(t, m, k, true, d + 1));
                }
                if j + 1 == n && !bound && !s.args.iter().any(|a| matches!(a, GArg::Lifetime(_))) {
                    if let Some(&c) = m.adt_names.get(&s.name).and_then(|_| m.lts.get(&s.name)).filter(|&&c| c != u32::MAX) {
                        for _ in 0..c {
                            let l = fresh(k);
                            s.args.insert(0, GArg::Lifetime(l));
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// The outlives a type's well-formedness gives (rustc's implied bounds): (longer, shorter) region pairs, from its
/// references and the predicates of the program's ADTs it names
fn implied(cx: &Cx, t: &Ty, out: &mut Vec<(String, String)>, d: u32) {
    if d > 24 {
        return;
    }
    match t {
        Ty::Ref(r, _, i) => {
            if let Some(r) = r {
                let mut cs = vec![];
                cx.comps(i, &mut cs, 0);
                out.extend(cs.into_iter().filter_map(|c| if let Comp::Region(x) = c { Some((x, r.clone())) } else { None }));
            }
            implied(cx, i, out, d + 1);
        }
        Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => implied(cx, i, out, d + 1),
        Ty::Tuple(ts) => ts.iter().for_each(|t| implied(cx, t, out, d + 1)),
        // (a fn pointer's types too, but for what names its own regions, which are elided ones here, or another
        // binder's (not among the item's))
        Ty::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).for_each(|t| implied(cx, t, out, d + 1)),
        Ty::Path(None, p) => {
            if p.segs.len() == 1 && p.segs[0].name == "Self" {
                if let Some(s) = cx.self_ty {
                    implied(cx, s, out, d + 1);
                }
                return;
            }
            if let Some(e) = cx.expand(p) {
                return implied(cx, &e, out, d + 1);
            }
            if cx.param(p).is_some() || cx.opaque(p) {
                return;
            }
            if let Some(j) = cx.adt_of(p) {
                let a = &cx.m.adts[j];
                for (subj, region, _) in cx.adt_preds(j, &a.inferred) {
                    match cx.instantiate(a, p, &subj, &region) {
                        Some((Ok(x), r)) => out.push((x, r)),
                        Some((Err(t), r)) => {
                            let mut cs = vec![];
                            cx.comps(t, &mut cs, 0);
                            out.extend(cs.into_iter().filter_map(|c| if let Comp::Region(x) = c { Some((x, r.clone())) } else { None }));
                        }
                        None => {}
                    }
                }
            }
            for s in &p.segs {
                for a in &s.args {
                    if let GArg::Ty(t) = a {
                        implied(cx, t, out, d + 1);
                    }
                }
            }
        }
        _ => {}
    }
}

/// The region pairs (longer, shorter) of a where clause's outlives
fn written(cx: &Cx, g: &Generics, out: &mut Vec<(String, String)>) {
    for (t, bs) in &g.preds {
        for b in bs {
            let Bound::Lifetime(r) = b else { continue };
            match t {
                Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name.starts_with('\'') => out.push((p.segs[0].name.clone(), r.clone())),
                t => {
                    let mut cs = vec![];
                    cx.comps(t, &mut cs, 0);
                    out.extend(cs.into_iter().filter_map(|c| if let Comp::Region(x) = c { Some((x, r.clone())) } else { None }));
                }
            }
        }
    }
}

fn lifetimes(g: &Generics) -> impl Iterator<Item = &String> {
    g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l) } else { None })
}

fn type_params(g: &Generics) -> impl Iterator<Item = &str> {
    g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None })
}

/// redundant_lifetimes (rustc's lint_redundant_lifetimes): the first own lifetime parameter that the outlives
/// (`edges`, longer first) prove equal to one before it in rustc's order (`'static`, the parent's parameters, then the
/// item's early-bound ones, then its late-bound ones), and that one
fn redundant(lts: &[&str], own: &[&str], edges: &[(String, String)]) -> Option<(String, String)> {
    let mut names: Vec<&str> = lts.to_vec();
    for (a, b) in edges {
        for x in [a.as_str(), b.as_str()] {
            if !names.contains(&x) {
                names.push(x);
            }
        }
    }
    // (only the item's regions and those its signature elides)
    let known = |x: &str| lts.contains(&x) || x.starts_with("'#");
    let n = names.len();
    let idx = |x: &str| names.iter().position(|y| *y == x).unwrap_or(0);
    let mut outlives = vec![false; n * n];
    for i in 0..n {
        outlives[i * n + i] = true;
    }
    for (a, b) in edges.iter().filter(|(a, b)| known(a) && known(b)) {
        outlives[idx(a) * n + idx(b)] = true;
    }
    for k in 0..n {
        for i in 0..n {
            if outlives[i * n + k] {
                for j in 0..n {
                    if outlives[k * n + j] {
                        outlives[i * n + j] = true;
                    }
                }
            }
        }
    }
    // (rustc's sub_free_regions: a <= b, by b: 'static or b: a)
    let sub = |a: usize, b: usize| outlives[b * n] || outlives[b * n + a];
    let mut shadowed: Vec<usize> = vec![];
    for c in 0..lts.len() {
        if shadowed.contains(&c) {
            continue;
        }
        for v in c + 1..lts.len() {
            if own.contains(&lts[v]) && sub(c, v) && sub(v, c) {
                shadowed.push(v);
                return Some((lts[v].to_string(), lts[c].to_string()));
            }
        }
    }
    None
}

/// A fn's lifetime parameters in rustc's order: the early-bound ones (named in a bound, or in the result but not in
/// the parameters' types), then the late-bound ones
fn fn_lifetimes(sig: &FnSig) -> Vec<&str> {
    let g = &sig.generics;
    let mut bounded = vec![];
    for (t, bs) in &g.preds {
        match t {
            Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name.starts_with('\'') => bounded.push(p.segs[0].name.clone()),
            t => names_in(t, &mut bounded),
        }
        bounds_names(bs, &mut bounded);
    }
    for p in &g.params {
        if let GParam::Ty(_, bs, _) = p {
            bounds_names(bs, &mut bounded);
        }
    }
    let mut inputs = vec![];
    sig.recv_ty.iter().chain(sig.params.iter().map(|p| &p.1)).for_each(|t| names_in(t, &mut inputs));
    let mut output = vec![];
    if let Some(r) = &sig.ret {
        names_in(r, &mut output);
    }
    let early = |l: &String| bounded.contains(l) || (!inputs.contains(l) && output.contains(l));
    lifetimes(g).filter(|l| early(l)).chain(lifetimes(g).filter(|l| !early(l))).map(String::as_str).collect()
}

/// elided_lifetimes_in_paths: the paths in t to a type or a trait of the program's with lifetime parameters that
/// write none (in order; not in a qualified path). Where rustc cannot elide one it reports E0106 too
fn hidden<'t>(t: &'t Ty, m: &Model, tparams: &[&str], out: &mut Vec<&'t Path>, d: u32) {
    if d > 24 {
        return;
    }
    let path = |p: &'t Path, out: &mut Vec<&'t Path>| {
        let Some(s) = p.segs.last() else { return };
        let skip = matches!(p.segs[0].name.as_str(), "std" | "core" | "alloc" | "Self") || (p.segs.len() == 1 && tparams.contains(&s.name.as_str()));
        if !skip && s.fn_args.is_none() && !s.args.iter().any(|a| matches!(a, GArg::Lifetime(_))) && m.lts.get(&s.name).is_some_and(|&c| c > 0 && c != u32::MAX) {
            out.push(p);
        }
        for s in &p.segs {
            for a in &s.args {
                if let GArg::Ty(t) | GArg::Bind(_, t) = a {
                    hidden(t, m, tparams, out, d + 1);
                }
            }
            if let Some((ins, o)) = &s.fn_args {
                ins.iter().chain(o.as_deref()).for_each(|t| hidden(t, m, tparams, out, d + 1));
            }
        }
    };
    match t {
        Ty::Ref(_, _, i) | Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => hidden(i, m, tparams, out, d + 1),
        Ty::Tuple(ts) => ts.iter().for_each(|t| hidden(t, m, tparams, out, d + 1)),
        Ty::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).for_each(|t| hidden(t, m, tparams, out, d + 1)),
        Ty::Dyn(bs) | Ty::Impl(bs) => bs.iter().for_each(|b| if let Bound::Trait(_, p) = b { path(p, out) }),
        Ty::Path(None, p) => path(p, out),
        _ => {}
    }
}

/// Where a fn is: free or in an inherent impl, a trait, or a trait's impl (its trait's path)
#[derive(Clone, Copy)]
enum Place<'p> {
    Free,
    Trait,
    TraitImpl(&'p Path),
}

/// Whether a `use<..>` bound
fn is_use(b: &Bound) -> bool {
    matches!(b, Bound::Trait(_, p) if p.segs.len() == 1 && p.segs[0].name == "use" && !p.global)
}

/// Whether t elides a lifetime the elision rules of a fn's result give (`&T`, `'_`, `S` for `S<'a>`), also in an
/// `impl Trait`'s bounds: not in a fn pointer's or an `Fn(..)` bound's types, nor in a `use<..>`
fn elided_in(t: &Ty, m: &Model, d: u32) -> bool {
    if d > 24 {
        return false;
    }
    match t {
        Ty::Ref(l, _, i) => l.as_deref().is_none_or(|l| l == "'_") || elided_in(i, m, d + 1),
        Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => elided_in(i, m, d + 1),
        Ty::Tuple(ts) => ts.iter().any(|t| elided_in(t, m, d + 1)),
        Ty::Impl(bs) | Ty::Dyn(bs) => bs.iter().any(|b| match b {
            Bound::Lifetime(l) => l == "'_",
            Bound::Trait(_, p) => !is_use(b) && path_elides(p, m, false, d),
        }),
        Ty::Path(None, p) => path_elides(p, m, true, d),
        _ => false,
    }
}

fn path_elides(p: &Path, m: &Model, ty: bool, d: u32) -> bool {
    let n = p.segs.len();
    p.segs.iter().enumerate().any(|(j, s)| {
        s.args.iter().any(|a| match a {
            GArg::Lifetime(l) => l == "'_",
            GArg::Ty(t) | GArg::Bind(_, t) => elided_in(t, m, d + 1),
            _ => false,
        }) || (ty
            && j + 1 == n
            && s.fn_args.is_none()
            && !s.args.iter().any(|a| matches!(a, GArg::Lifetime(_)))
            && m.adt_names.contains_key(&s.name)
            && m.lts.get(&s.name).is_some_and(|&c| c > 0 && c != u32::MAX))
    })
}

/// The `impl Trait`s in t, outer ones first, each with the lifetimes of the binders around it (`impl for<'a>
/// Tr<'a, Output = impl Sized>`'s `'a`, named in the outer bound and not in scope)
fn opaques<'t>(t: &'t Ty, scope: &[String], binder: &[String], out: &mut Vec<(&'t [Bound], Vec<String>)>, d: u32) {
    if d > 24 {
        return;
    }
    let args = |p: &'t Path, binder: &[String], out: &mut Vec<(&'t [Bound], Vec<String>)>| {
        for s in &p.segs {
            for a in &s.args {
                if let GArg::Ty(t) | GArg::Bind(_, t) = a {
                    opaques(t, scope, binder, out, d + 1);
                }
            }
        }
    };
    match t {
        Ty::Ref(_, _, i) | Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => opaques(i, scope, binder, out, d + 1),
        Ty::Tuple(ts) => ts.iter().for_each(|t| opaques(t, scope, binder, out, d + 1)),
        Ty::Path(None, p) => args(p, binder, out),
        Ty::Impl(bs) => {
            out.push((bs, binder.to_vec()));
            for b in bs.iter().filter(|b| !is_use(b)) {
                let Bound::Trait(_, p) = b else { continue };
                let mut inner = binder.to_vec();
                let mut named = vec![];
                path_names(p, &mut named);
                for l in named {
                    if l != "'static" && l != "'_" && !scope.contains(&l) && !inner.contains(&l) {
                        inner.push(l);
                    }
                }
                args(p, &inner, out);
            }
        }
        _ => {}
    }
}

/// Whether lifetime l is in t where the fn's variance of it is not contravariant: under `&mut` or `*mut`, in a trait
/// object's or an `impl Trait`'s trait arguments, or in a fn pointer's types (Self: self_ty)
fn not_contravariant(t: &Ty, l: &str, inv: bool, self_ty: Option<&Ty>, d: u32) -> bool {
    if d > 24 {
        return false;
    }
    let mut names = vec![];
    match t {
        Ty::Ref(r, m, i) => (inv && r.as_deref() == Some(l)) || not_contravariant(i, l, inv || *m, self_ty, d + 1),
        Ty::Ptr(m, i) => not_contravariant(i, l, inv || *m, self_ty, d + 1),
        Ty::Slice(i) | Ty::Array(i, _) => not_contravariant(i, l, inv, self_ty, d + 1),
        Ty::Tuple(ts) => ts.iter().any(|t| not_contravariant(t, l, inv, self_ty, d + 1)),
        Ty::Fn(..) => {
            names_in(t, &mut names);
            names.iter().any(|n| n == l)
        }
        Ty::Impl(bs) | Ty::Dyn(bs) => bs.iter().any(|b| match b {
            Bound::Lifetime(r) => inv && r == l,
            Bound::Trait(_, p) => {
                path_names(p, &mut names);
                names.iter().any(|n| n == l)
            }
        }),
        Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self" => self_ty.is_some_and(|s| not_contravariant(s, l, inv, None, d + 1)),
        Ty::Path(q, p) => {
            let cell = p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "Cell" | "RefCell" | "UnsafeCell" | "Mutex" | "RwLock" | "OnceCell"));
            q.as_deref().is_some_and(|q| not_contravariant(q, l, true, self_ty, d + 1))
                || p.segs.iter().any(|s| {
                    s.args.iter().any(|a| match a {
                        GArg::Lifetime(r) => (inv || cell) && r == l,
                        GArg::Ty(t) => not_contravariant(t, l, inv || cell, self_ty, d + 1),
                        GArg::Bind(_, t) => not_contravariant(t, l, true, self_ty, d + 1),
                        _ => false,
                    }) || s.fn_args.as_ref().is_some_and(|(ins, o)| {
                        ins.iter().chain(o.as_deref()).any(|t| {
                            let mut v = vec![];
                            names_in(t, &mut v);
                            v.iter().any(|n| n == l)
                        })
                    })
                })
        }
        _ => false,
    }
}

/// impl_trait_overcaptures (lints.0, before edition 2024) and impl_trait_redundant_captures (lints.1) of a fn's
/// `impl Trait` results (rustc's impl_trait_overcaptures.rs), where the one first found fires: the path of the bound
/// it is reported at (the opaque's first trait bound, or its `use<..>`), whether that is the `use<..>`, and the message.
/// - overcaptures: an `impl Trait` without `use<..>`, of a free fn or an inherent impl's (a trait's or a trait impl's
///   captures every lifetime in scope), that does not capture a lifetime in scope. Before edition 2024 it captures
///   the lifetimes its bounds name; edition 2024 captures all of them, and the binders' around it. Left out, as rustc
///   does, where one it does capture is shorter than the lifetime (by the where clauses and the implied bounds of the
///   parameters' types: `impl<'tcx> Ctxt<'tcx> { fn compute(&self) -> impl Sized + '_ }`) and the fn's variance of
///   the lifetime is contravariant (only in the parameters' types, not under `&mut`)
/// - redundant captures: in edition 2024, or of a trait's method, a top-level `use<..>` that lists every lifetime, type
///   and const parameter in scope (`fn f(&self) -> impl Sized + use<'_>`)
fn captures<'s>(cx: &Cx, sig: &'s FnSig, pg: &Generics, self_ty: Option<&Ty>, place: Place, edition: u16, lints: (bool, bool)) -> Option<(&'s Path, bool, String)> {
    if !matches!(place, Place::Free) && !lints.1 {
        return None;
    }
    let ret = sig.ret.as_ref()?;
    // (the lifetimes in scope: the header's, its self type's elided ones, the fn's and its parameters' elided ones)
    let mut fresh = 0u32;
    let self_named = self_ty.map(|s| {
        let mut s = s.clone();
        name_elided(&mut s, cx.m, &mut fresh, false, 0);
        s
    });
    let mut scope: Vec<String> = lifetimes(pg).cloned().collect();
    let add = |t: &Ty, scope: &mut Vec<String>| {
        let mut v = vec![];
        names_in(t, &mut v);
        for l in v {
            if l.starts_with("'#") && !scope.contains(&l) {
                scope.push(l);
            }
        }
    };
    if let Some(s) = &self_named {
        add(s, &mut scope);
    }
    scope.extend(lifetimes(&sig.generics).cloned());
    let named = |t: &Ty, fresh: &mut u32| {
        let mut t = t.clone();
        name_elided(&mut t, cx.m, fresh, false, 0);
        t
    };
    let recv = sig.recv_ty.as_ref().map(|t| named(t, &mut fresh));
    let params: Vec<Ty> = sig.params.iter().map(|p| named(&p.1, &mut fresh)).collect();
    for t in recv.iter().chain(&params) {
        add(t, &mut scope);
    }
    // (the lifetime elision gives the result: the receiver's reference's, else the parameters' only one)
    let target = match &recv {
        Some(Ty::Ref(Some(l), ..)) => Some(l.clone()),
        _ => {
            let mut v: Vec<String> = vec![];
            for t in recv.iter().chain(&params) {
                names_in(t, &mut v);
            }
            v.dedup();
            v.sort();
            v.dedup();
            (v.len() == 1).then(|| v.remove(0))
        }
    };
    let async_fn = sig.quals.iter().any(|q| q == "async");
    // impl_trait_redundant_captures
    if lints.1 && !async_fn && (edition >= 2024 || matches!(place, Place::Trait)) {
        if let Ty::Impl(bs) = ret {
            if let Some(Bound::Trait(_, u)) = bs.iter().find(|b| is_use(b)) {
                let mut listed: Vec<String> = vec![];
                for a in &u.segs[0].args {
                    match a {
                        GArg::Lifetime(l) if l == "'_" => listed.extend(target.clone()),
                        GArg::Lifetime(l) => listed.push(l.clone()),
                        GArg::Ty(Ty::Path(None, q)) if q.segs.len() == 1 => listed.push(q.segs[0].name.clone()),
                        _ => {}
                    }
                }
                let consts = |g: &Generics| g.params.iter().filter_map(|p| if let GParam::Const(n, ..) = p { Some(n.clone()) } else { None }).collect::<Vec<_>>();
                let mut all: Vec<String> = scope.clone();
                all.extend(type_params(&sig.generics).chain(type_params(pg)).map(str::to_string));
                all.extend(consts(&sig.generics));
                all.extend(consts(pg));
                if matches!(place, Place::Trait) {
                    all.push("Self".into());
                }
                // (an `impl Trait` argument's type, or an elided lifetime of a trait impl's trait, no list can name)
                let apit = sig.params.iter().any(|p| {
                    let mut out = vec![];
                    opaques(&p.1, &scope, &[], &mut out, 0);
                    !out.is_empty()
                });
                let hidden = matches!(place, Place::TraitImpl(tr) if path_elides(tr, cx.m, true, 0));
                if !apit && !hidden && all.iter().all(|x| listed.contains(x)) {
                    return Some((u, true, "all possible in-scope parameters are already captured, so `use<...>` syntax is redundant".into()));
                }
            }
        }
    }
    // impl_trait_overcaptures
    if !lints.0 || !matches!(place, Place::Free) {
        return None;
    }
    let mut found = vec![];
    opaques(ret, &scope, &[], &mut found, 0);
    if found.is_empty() {
        return None;
    }
    // (the outlives the where clauses and the parameters' types give: longer, shorter)
    let cx = Cx { m: cx.m, tparams: cx.tparams.clone(), self_ty: self_named.as_ref() };
    let mut edges = vec![];
    written(&cx, &sig.generics, &mut edges);
    written(&cx, pg, &mut edges);
    for t in recv.iter().chain(&params) {
        implied(&cx, t, &mut edges, 0);
    }
    let outlives = |a: &str, b: &str| {
        let mut seen: Vec<&str> = vec![a];
        let mut k = 0;
        while k < seen.len() {
            let x = seen[k];
            if x == b {
                return true;
            }
            for (l, s) in &edges {
                if l == x && !seen.contains(&s.as_str()) {
                    seen.push(s);
                }
            }
            k += 1;
        }
        false
    };
    let mut output = vec![];
    names_in(ret, &mut output);
    if elided_in(ret, cx.m, 0) {
        output.extend(target.clone());
    }
    for (bs, binder) in found {
        if bs.iter().any(is_use) {
            continue;
        }
        let mut captured = vec![];
        bounds_names(bs, &mut captured);
        if elided_in(&Ty::Impl(bs.to_vec()), cx.m, 0) {
            captured.extend(target.clone());
        }
        captured.retain(|l| scope.contains(l));
        let contravariant = |l: &str| !output.iter().any(|o| o == l) && !recv.iter().chain(&params).any(|t| not_contravariant(t, l, false, self_named.as_ref(), 0));
        let missed = binder.iter().any(|l| !captured.contains(l))
            || scope.iter().any(|l| !captured.contains(l) && !(contravariant(l) && captured.iter().any(|c| outlives(l, c))));
        if missed {
            let Some(Bound::Trait(_, p)) = bs.iter().find(|b| matches!(b, Bound::Trait(..))) else { continue };
            let t = crate::parse::ty_text(&Ty::Impl(bs.to_vec()));
            return Some((p, false, format!("`{t}` will capture more lifetimes than possibly intended in edition 2024")));
        }
    }
    None
}

/// Where offset o of an item's text is in the source as written (l0: its lines' starts): at the same token of the
/// same tokens there (module flattening renames an item, `structs__Name` for `Name`, and drops its indentation), at its
/// start, its end or the `'` before it. None where they differ (what a macro wrote)
fn written_at(src: &str, src0: &str, l0: &[usize], it: &SrcItem, o: usize) -> Option<usize> {
    let text = &src[it.start..it.end];
    let a = crate::lexer::tokenize(text.as_bytes());
    let i = a.iter().position(|t| t.1 == o || t.2 == o || t.1 == o + 1)?;
    let from = *l0.get(it.line - 1)?;
    let mut end = (from + 2 * text.len() + 256).min(src0.len());
    while !src0.is_char_boundary(end) {
        end -= 1;
    }
    let w = &src0[from..end];
    let b = crate::lexer::tokenize(w.as_bytes());
    let same = |x: &str, y: &str| x == y || x.strip_suffix(y).is_some_and(|p| p.ends_with("__"));
    let n = a.len().min(i + 16);
    let j = (0..b.len().min(64)).find(|&j| j + n <= b.len() && (0..n).all(|k| same(&text[a[k].1..a[k].2], &w[b[j + k].1..b[j + k].2])))?;
    let t = b[j + i];
    Some(from + if a[i].1 == o { t.1 } else if a[i].2 == o { t.2 } else { t.1 - 1 })
}

/// The first of the lints where it is denied, in the crate's own items: `line:col: message`. `own0`: the crate's own
/// text as written, at `offset` in src0. `fixes`: SrcMap::sorted_fixes, whose shifts the column has, as src's are
#[allow(clippy::too_many_arguments)]
pub(super) fn first(src: &str, src0: &str, own0: &str, offset: usize, items: &[SrcItem], own_lines: usize, edition: u16, spans: Option<&crate::macro_spans::MacroSpans>, fixes: &[(u32, u32, i32)]) -> Option<String> {
    let scopes: Vec<Option<Scope>> = LINTS.iter().map(|&l| Scope::new(own0, offset, l)).collect();
    if scopes.iter().all(Option::is_none) {
        return None;
    }
    let l0: Vec<usize> = crate::session::line_starts(src0);
    // (where an offset of an item's text is in the source as written, else on its line in the item's text)
    let orig = |it: &SrcItem, o: usize| {
        written_at(src, src0, &l0, it, o).unwrap_or_else(|| {
            let text = &src[it.start..it.end];
            let ls = text[..o].rfind('\n').map_or(0, |k| k + 1);
            l0.get(it.line - 1 + text[..o].matches('\n').count()).map_or(0, |&s| s + o - ls)
        })
    };
    let report = |it: &SrcItem, o: usize, msg: &str| -> String {
        let text = &src[it.start..it.end];
        match written_at(src, src0, &l0, it, o) {
            Some(p) => {
                let line = l0.partition_point(|&s| s <= p);
                let col = crate::srcmap::lowered_col(fixes, line as u32, src0[l0[line - 1]..p].chars().count() as u32);
                format!("{line}:{}: {msg}", col + 1)
            }
            None => {
                let abs = it.start + o;
                let ls = src[..abs].rfind('\n').map_or(0, |k| k + 1);
                format!("{}:{}: {msg}", it.line + text[..o].matches('\n').count(), src[ls..abs].chars().count() + 1)
            }
        }
    };
    let denied: Vec<[bool; LINTS.len()]> = items
        .iter()
        .map(|it| {
            // (not a workspace dependency's, after the crate's own lines)
            if own_lines > 0 && it.line > own_lines {
                return [false; LINTS.len()];
            }
            let text = &src[it.start..it.end];
            let at = orig(it, super::leading_attrs(text).len());
            std::array::from_fn(|k| scopes[k].as_ref().is_some_and(|s| s.denied(text, at)))
        })
        .collect();
    if !denied.iter().any(|d| d.iter().any(|&x| x)) {
        return None;
    }
    let parsed: Vec<Option<crate::parse::Item>> = items
        .iter()
        .map(|it| {
            let text = &src[it.start..it.end];
            if text.contains("#[cfg") || text.contains("macro_rules") {
                return None;
            }
            let f = match it.kind {
                SrcKind::InnerAttr => return None,
                SrcKind::ImplHeader | SrcKind::TraitHeader => crate::parse::parse_file(&format!("{text}}}")),
                _ => crate::parse::parse_file(text),
            };
            f.ok()?.items.into_iter().next()
        })
        .collect();
    let m = Model::build(src, items, &parsed);
    let adt_at: FxMap<usize, usize> = m.adts.iter().enumerate().map(|(i, a)| (a.at, i)).collect();
    let none: Generics = Generics::default();
    for (k, it) in items.iter().enumerate() {
        let Some(item) = &parsed[k] else { continue };
        let text = &src[it.start..it.end];
        let toks = || crate::lexer::tokenize(text.as_bytes());
        // (the header an impl's or a trait's member is in: its generics and, an inherent impl's, its self type)
        let parent = match it.kind {
            SrcKind::ImplMember(h) | SrcKind::TraitMember(h) => parsed.get(h as usize).and_then(|p| p.as_ref()).map(|p| &p.kind),
            _ => None,
        };
        let (pg, self_ty, of_trait) = match parent {
            Some(ItemKind::Impl(g, tr, st, _)) => (g, Some(st), tr.is_some()),
            Some(ItemKind::Trait(_, g, _, _)) => (g, None, false),
            _ => (&none, None, false),
        };
        // impl_trait_overcaptures, impl_trait_redundant_captures
        if denied[k][OVERCAPTURES] || denied[k][REDUNDANT_CAPTURES] {
            if let ItemKind::Fn(sig, _) = &item.kind {
                let place = match parent {
                    Some(ItemKind::Trait(..)) => Place::Trait,
                    Some(ItemKind::Impl(_, Some((_, tr)), ..)) => Place::TraitImpl(tr),
                    _ => Place::Free,
                };
                let tparams: Vec<&str> = type_params(&sig.generics).chain(type_params(pg)).collect();
                let cx = Cx { m: &m, tparams, self_ty: None };
                let lints = (denied[k][OVERCAPTURES] && edition < 2024, denied[k][REDUNDANT_CAPTURES]);
                if let Some((p, use_bound, msg)) = captures(&cx, sig, pg, self_ty, place, edition, lints) {
                    let toks = toks();
                    let starts: Vec<usize> = crate::session::line_starts(text);
                    let o = starts.get((p.pos.line as usize).wrapping_sub(1)).and_then(|&ls| text[ls..].char_indices().nth(p.pos.col as usize).map(|(i, _)| ls + i));
                    // (rustc's span: the `use<..>`, or the `impl` of the opaque)
                    let arrow = toks.iter().position(|t| t.1 > 0 && &text[t.1..t.2] == ">" && text.as_bytes()[t.1 - 1] == b'-');
                    let at = match o {
                        Some(o) if use_bound => Some(o),
                        Some(o) => toks.iter().rev().find(|t| t.1 < o && &text[t.1..t.2] == "impl").map(|t| t.1),
                        None => arrow.and_then(|a| toks[a..].iter().find(|t| &text[t.1..t.2] == if use_bound { "use" } else { "impl" })).map(|t| t.1),
                    };
                    if let Some(at) = at.filter(|&at| arrow.is_some_and(|a| at > toks[a].1)) {
                        return Some(report(it, at, &msg));
                    }
                }
            }
        }
        // explicit_outlives_requirements
        if denied[k][OUTLIVES] {
            if let Some(&i) = adt_at.get(&k) {
                let external = |offset| spans.is_some_and(|spans| spans.token_origin(it.start + offset).external);
                if let Some(o) = explicit_outlives(i, &m.adts[i], external) {
                    return Some(report(it, o, "outlives requirements can be inferred"));
                }
            }
        }
        // redundant_lifetimes
        if denied[k][REDUNDANT] && text.contains('\'') && !of_trait {
            let g = match &item.kind {
                ItemKind::Fn(sig, _) => Some(&sig.generics),
                ItemKind::Struct(_, g, _) | ItemKind::Enum(_, g, _) | ItemKind::Union(_, g, _) | ItemKind::Impl(g, ..) | ItemKind::Trait(_, g, _, _) => Some(g),
                _ => None,
            };
            if let Some(g) = g.filter(|g| lifetimes(g).next().is_some()) {
                let tparams: Vec<&str> = type_params(g).chain(type_params(pg)).collect();
                let cx = Cx { m: &m, tparams, self_ty };
                let mut edges = vec![];
                written(&cx, g, &mut edges);
                written(&cx, pg, &mut edges);
                let own: Vec<&str> = match &item.kind {
                    ItemKind::Fn(sig, _) => fn_lifetimes(sig),
                    _ => lifetimes(g).map(String::as_str).collect(),
                };
                let mut fresh = 0;
                let mut wf: Vec<Ty> = vec![];
                match &item.kind {
                    ItemKind::Fn(sig, _) => {
                        wf.extend(sig.recv_ty.iter().chain(sig.params.iter().map(|p| &p.1)).chain(sig.ret.as_ref()).cloned());
                        wf.extend(self_ty.cloned());
                    }
                    ItemKind::Impl(_, tr, st, _) => {
                        wf.push(st.clone());
                        if let Some((_, p)) = tr {
                            wf.extend(p.segs.last().into_iter().flat_map(|s| s.args.iter()).filter_map(|a| if let GArg::Ty(t) = a { Some(t.clone()) } else { None }));
                        }
                    }
                    _ => {
                        if let Some(&i) = adt_at.get(&k) {
                            edges.extend(m.adts[i].inferred.iter().filter_map(|x| if let Subj::Lt(l) = &x.subj { Some((l.clone(), x.region.clone())) } else { None }));
                        }
                    }
                }
                for t in wf.iter_mut() {
                    name_elided(t, &m, &mut fresh, false, 0);
                }
                // (`Self` of an inherent impl's member, with its own elided lifetimes named)
                let named_self = self_ty.map(|s| {
                    let mut s = s.clone();
                    name_elided(&mut s, &m, &mut fresh, false, 0);
                    s
                });
                let cx = Cx { self_ty: named_self.as_ref(), ..cx };
                for t in &wf {
                    implied(&cx, t, &mut edges, 0);
                }
                let lts: Vec<&str> = std::iter::once("'static").chain(lifetimes(pg).map(String::as_str)).chain(own.iter().copied()).collect();
                if let Some((victim, _)) = redundant(&lts, &own, &edges) {
                    let toks = toks();
                    let skip = super::leading_attrs(text).len();
                    let name = &victim[1..];
                    if let Some(t) = toks.iter().find(|t| t.1 > skip && t.0 == 0 && &text[t.1..t.2] == name && text.as_bytes()[t.1 - 1] == b'\'') {
                        return Some(report(it, t.1 - 1, &format!("unnecessary lifetime parameter `{victim}`")));
                    }
                }
            }
        }
        // elided_lifetimes_in_paths
        if denied[k][ELIDED] {
            let ItemKind::Fn(sig, _) = &item.kind else { continue };
            if sig.quals.iter().any(|q| q == "async") {
                continue;
            }
            let tparams: Vec<&str> = type_params(&sig.generics).chain(type_params(pg)).collect();
            // (in its generics' bounds, its parameters' types and its result's)
            let g = &sig.generics;
            let in_params = g.params.iter().filter_map(|p| if let GParam::Ty(_, bs, _) = p { Some(bs) } else { None });
            let bounds: Vec<Ty> = in_params.chain(g.preds.iter().map(|p| &p.1)).map(|bs| Ty::Impl(bs.clone())).collect();
            let mut paths = vec![];
            for t in bounds.iter().chain(g.preds.iter().map(|p| &p.0)).chain(sig.params.iter().map(|p| &p.1)).chain(sig.ret.as_ref()) {
                hidden(t, &m, &tparams, &mut paths, 0);
            }
            let Some(p) = paths.iter().min_by_key(|p| (p.pos.line, p.pos.col)) else { continue };
            // (at the last segment's name, or its `<` where it has type arguments)
            let starts: Vec<usize> = crate::session::line_starts(text);
            let Some(&ls) = starts.get((p.pos.line as usize).wrapping_sub(1)) else { continue };
            let Some(o) = text[ls..].char_indices().nth(p.pos.col as usize).map(|(i, _)| ls + i) else { continue };
            let toks = toks();
            let Some(mut j) = toks.iter().position(|t| t.1 == o) else { continue };
            while tk(text, &toks, j) == ":" || (tk(text, &toks, j + 1) == ":" && tk(text, &toks, j + 2) == ":" && toks.get(j + 3).is_some_and(|t| t.0 == 0)) {
                j += if tk(text, &toks, j) == ":" { 1 } else { 3 };
            }
            let name = p.segs.last().map_or("", |s| s.name.as_str());
            if tk(text, &toks, j) != name {
                continue;
            }
            let at = if tk(text, &toks, j + 1) == "<" { toks[j + 1].1 } else { toks[j].1 };
            return Some(report(it, at, "hidden lifetime parameters in types are deprecated"));
        }
    }
    None
}
