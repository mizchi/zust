//! E0038: a `dyn Trait` of a trait of the program's that is not dyn compatible, as rustc 1.100 reads it. A trait is
//! not, when:
//! - it requires `Self: Sized` (a supertrait `Sized`, or one of std's that does: `Clone`, `Copy`, `Default`, ..), or a
//!   supertrait of its own that is not dyn compatible;
//! - a supertrait names `Self` in its arguments (`trait Baz: Bar<Self>`), as `PartialEq` / `Eq` / `PartialOrd` / `Ord`
//!   do by default (not `PartialEq<Foo>`), or a where clause does (`where u32: Q<Self>`);
//! - it has an associated const, a generic associated type, or an associated type whose bounds name `Self`;
//! - it has a method (not exempted by `where Self: Sized`) without a receiver, with type or const parameters, with
//!   `Self` in a parameter or the result, or that is `async` / returns `impl Trait`.
//! Only the program's own traits are judged, and a name two of its traits share is left alone.

use crate::parse::{Bound, GArg, GParam, Generics, ItemKind, Path, Ty};
use std::collections::HashMap;

/// std traits that require `Self: Sized` or name `Self` as an argument: a trait with one as a supertrait is not dyn
/// compatible
const STD_INCOMPATIBLE: &[&str] = &["Sized", "Clone", "Copy", "Default", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "From", "Into", "FromStr"];

/// Whether a path names `Self` itself (`Self`, `Bar<Self>`), not a projection of it (`Self::Item`)
fn path_names_self(p: &Path) -> bool {
    path_names(p, "Self")
}

/// Whether a path names the type `n` itself (`n`, `Bar<n>`), not a projection of it (`n::Item`)
fn path_names(p: &Path, n: &str) -> bool {
    (p.segs.len() == 1 && p.segs[0].name == n)
        || p.segs.iter().any(|s| {
            s.args.iter().any(|a| match a {
                GArg::Ty(t) | GArg::Bind(_, t) => ty_names(t, n),
                _ => false,
            })
                || s.fn_args.as_ref().is_some_and(|(xs, r)| xs.iter().any(|t| ty_names(t, n)) || r.as_deref().is_some_and(|t| ty_names(t, n)))
        })
}

/// Whether a bound's trait arguments name `Self` (`Q<Self>`, `Fn(Self)`), its bindings' values aside
fn trait_args_name_self(p: &Path) -> bool {
    p.segs.last().is_some_and(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(t) if ty_names_self(t))) || s.fn_args.as_ref().is_some_and(|(xs, _)| xs.iter().any(ty_names_self)))
}

fn ty_names_self(t: &Ty) -> bool {
    ty_names(t, "Self")
}

fn ty_names(t: &Ty, n: &str) -> bool {
    match t {
        // (`<Self as Tr>::Item` is a projection: only its own arguments count)
        Ty::Path(Some(_), p) => p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(t) | GArg::Bind(_, t) if ty_names(t, n)))),
        Ty::Path(None, p) => path_names(p, n),
        Ty::Ref(_, _, i) | Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => ty_names(i, n),
        Ty::Tuple(ts) => ts.iter().any(|t| ty_names(t, n)),
        Ty::Fn(ps, r, _) => ps.iter().any(|t| ty_names(t, n)) || ty_names(r, n),
        Ty::Impl(bs) | Ty::Dyn(bs) => bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if path_names(p, n))),
        _ => false,
    }
}

/// A type alias of the program's: its type parameters, in order, and the type it stands for
type Alias = (Vec<String>, Ty);

/// Whether a type that names `Self` (ty_names_self) still does once each type alias of the program's in it is read as
/// what it stands for, as rustc reads it: `NewTree<Self>` of proptest's `type NewTree<S> = Result<<S as
/// Strategy>::Tree, Reason>` names only a projection of `Self`. `alias` gives the alias of a name, when the program has
/// exactly one
fn names_self_past_aliases(t: &Ty, alias: &dyn Fn(&str) -> Option<Alias>) -> bool {
    let past = |t: &Ty| ty_names_self(t) && names_self_past_aliases(t, alias);
    match t {
        Ty::Path(Some(_), p) => p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(t) | GArg::Bind(_, t) if past(t)))),
        Ty::Path(None, p) => {
            let Some((l, head)) = p.segs.split_last() else { return false };
            if p.segs.len() == 1 && l.name == "Self" {
                return true;
            }
            let seg_names = |s: &crate::parse::Seg| {
                s.fn_args.as_ref().is_some_and(|(xs, r)| xs.iter().any(ty_names_self) || r.as_deref().is_some_and(ty_names_self))
            };
            if head.iter().any(|s| seg_names(s) || s.args.iter().any(|a| matches!(a, GArg::Ty(t) | GArg::Bind(_, t) if past(t)))) {
                return true;
            }
            if seg_names(l) {
                return true;
            }
            // (an alias's argument that is `Self` itself names it only where the alias names that parameter itself,
            // not a projection of it; any other argument that names it is read through the aliases in it)
            let a = alias(&l.name);
            let is_self = |t: &Ty| matches!(t, Ty::Path(None, q) if q.segs.len() == 1 && q.segs[0].name == "Self" && q.segs[0].args.is_empty());
            let mut k = 0;
            l.args.iter().any(|g| match g {
                GArg::Ty(t) => {
                    let param = a.as_ref().and_then(|a| a.0.get(k).map(|n| (n, &a.1)));
                    k += 1;
                    match param {
                        Some((n, body)) if is_self(t) => ty_names(body, n),
                        _ => past(t),
                    }
                }
                GArg::Bind(_, t) => past(t),
                _ => false,
            })
        }
        Ty::Ref(_, _, i) | Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => past(i),
        Ty::Tuple(ts) => ts.iter().any(past),
        Ty::Fn(ps, r, _) => ps.iter().any(past) || past(r),
        Ty::Impl(bs) | Ty::Dyn(bs) => bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if path_names_self(p))),
        _ => false,
    }
}

fn last(p: &Path) -> &str {
    p.segs.last().map_or("", |s| s.name.as_str())
}

/// `where Self: Sized` among a fn's or trait's predicates, or `Self:` a trait of the program's that requires it
fn self_sized(g: &Generics, sized: &[String]) -> bool {
    g.preds.iter().any(|(t, bs)| {
        matches!(t, Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self")
            && bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if last(p) == "Sized" || sized.iter().any(|s| s == last(p))))
    })
}

/// Whether a trait's own definition makes it dyn incompatible, and the supertraits of the program's it names
fn own_reason(g: &Generics, supers: &[Bound], members: &[crate::parse::Item], sized: &[String], alias: &dyn Fn(&str) -> Option<Alias>) -> (bool, Vec<String>) {
    let mut named = vec![];
    if self_sized(g, sized) {
        return (true, named);
    }
    // A where predicate on Self declares the same supertrait edges
    // as the list following the trait name.
    let predicates = g.preds.iter().filter(|(t, _)| {
        matches!(t, Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self")
    }).flat_map(|(_, bs)| bs);
    for b in supers.iter().chain(predicates) {
        let Bound::Trait(_, p) = b else { continue };
        let n = last(p);
        // (std's comparison traits name `Self` only by default: `PartialEq<Foo>` is dyn compatible, traits/issue-26339.rs)
        let rhs = matches!(n, "PartialEq" | "PartialOrd") && p.segs.last().is_some_and(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(_))));
        // Supertrait *arguments* must not depend on a projection of Self.
        // Associated bindings and method signatures can use that projection.
        let projected_self = p.segs.iter().any(|seg| seg.args.iter().any(|arg| match arg {
            GArg::Ty(Ty::Path(Some(owner), _)) => matches!(&**owner, Ty::Path(None, path) if last(path) == "Self"),
            GArg::Ty(Ty::Path(None, path)) => path.segs.first().is_some_and(|seg| seg.name == "Self"),
            _ => false,
        }));
        if STD_INCOMPATIBLE.contains(&n) && !rhs || path_names_self(p) || projected_self {
            return (true, named);
        }
        named.push(n.to_string());
    }
    // (a where clause of the trait whose trait arguments name `Self` (`where u32: Q<Self>`), whatever its subject; not
    // a binding's value, as rustc's predicates_reference_self (traits/issue-38604.rs))
    if g.preds.iter().any(|(_, bs)| bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if trait_args_name_self(p)))) {
        return (true, named);
    }
    for m in members {
        match &m.kind {
            ItemKind::Const(..) => return (true, named),
            ItemKind::Type(_, tg, bs, _) => {
                if !self_sized(tg, sized) && (!tg.params.is_empty() || bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if path_names_self(p)))) {
                    return (true, named);
                }
            }
            ItemKind::Fn(sig, _) => {
                if self_sized(&sig.generics, sized) {
                    continue;
                }
                let generic = sig.generics.params.iter().any(|p| !matches!(p, GParam::Lifetime(_)));
                let impl_ret = sig.ret.as_ref().is_some_and(|r| matches!(r, Ty::Impl(_)));
                let names_self = |t: &Ty| ty_names_self(t) && names_self_past_aliases(t, alias);
                if sig.recv.is_none()
                    || generic
                    || sig.quals.iter().any(|q| q == "async")
                    || impl_ret
                    || sig.params.iter().any(|(_, t)| names_self(t))
                    || sig.ret.as_ref().is_some_and(names_self)
                {
                    return (true, named);
                }
            }
            _ => {}
        }
    }
    (false, named)
}

/// What check found of each trait's text, for the next check (an LSP edit, which changes no trait mostly): its name
/// and whether it requires `Sized` of its own, and its own reason with the traits that require `Sized` as they were
#[derive(Default)]
pub(crate) struct DynMemo {
    /// text → (name, requires `Sized`), None when it does not parse to an item
    head: crate::fxhash::FxMap<crate::key::Key, Option<(String, bool)>>,
    /// (text, the traits that require `Sized`) → own_reason
    reason: crate::fxhash::FxMap<(crate::key::Key, crate::key::Key), (bool, Vec<String>)>,
}

fn object_receiver(t: &Ty, name: &str) -> bool {
    match t {
        Ty::Dyn(bounds) => matches!(bounds.first(), Some(Bound::Trait(_, p)) if last(p) == name),
        Ty::Ref(_, _, inner) => object_receiver(inner, name),
        Ty::Path(None, p) if last(p) == "Box" => matches!(p.segs.last().and_then(|s| s.args.first()),
            Some(GArg::Ty(inner)) if object_receiver(inner, name)),
        _ => false,
    }
}

/// The first `dyn Trait` of a trait of the program's that is not dyn compatible: `line:1: msg`. `src` is the
/// prepared text, `items` the program's own items. memo: what the last check found of the same traits' texts
pub(super) fn check(src: &str, items: &[crate::lexer::SrcItem], external: &[bool], memo: &mut DynMemo) -> Option<String> {
    use crate::lexer::ItemKind as K;
    // (a program with no trait of its own, or no `dyn` in its own items, has nothing to judge: the prepared text holds
    // the prelude too, which is not read)
    if !items.iter().any(|it| it.kind == K::TraitHeader) || !items.iter().any(|it| src.get(it.start..it.end).is_some_and(|t| t.contains("dyn"))) {
        return None;
    }
    // (each trait whole: its header, its members, and the closing brace. Each header's last member, in one pass)
    let mut last_end: crate::fxhash::FxMap<u32, usize> = crate::fxhash::FxMap::default();
    for m in items {
        if let K::TraitMember(h) = m.kind {
            let e = last_end.entry(h).or_insert(m.end);
            *e = (*e).max(m.end);
        }
    }
    let mut texts: Vec<(crate::key::Key, String)> = vec![];
    for (h, it) in items.iter().enumerate() {
        if it.kind != K::TraitHeader {
            continue;
        }
        let end = last_end.get(&(h as u32)).copied().unwrap_or(it.end);
        let Some(text) = src.get(it.start..end) else { continue };
        let text = format!("{text}}}");
        let mut kh = crate::key::KeyHasher::new();
        kh.add(text.as_bytes());
        texts.push((kh.finish(), text));
    }
    // (the traits, parsed only when their text is new: their names and whether each requires `Sized`)
    let parse = |text: &str| crate::parse::parse_file(text).ok().and_then(|f| f.items.into_iter().next());
    let mut parsed_now: crate::fxhash::FxMap<crate::key::Key, crate::parse::Item> = crate::fxhash::FxMap::default();
    let mut head: crate::fxhash::FxMap<crate::key::Key, Option<(String, bool)>> = crate::fxhash::FxMap::default();
    let mut heads: Vec<(crate::key::Key, String, bool)> = vec![];
    for (k, text) in &texts {
        let h = match memo.head.get(k).or_else(|| head.get(k)) {
            Some(h) => h.clone(),
            None => {
                let item = parse(text);
                let h = item.as_ref().and_then(|i| match &i.kind {
                    ItemKind::Trait(n, _, supers, _) => Some((n.clone(), supers.iter().any(|b| matches!(b, Bound::Trait(_, p) if last(p) == "Sized")))),
                    _ => None,
                });
                if let Some(i) = item {
                    parsed_now.insert(*k, i);
                }
                h
            }
        };
        head.insert(*k, h.clone());
        if let Some((n, sz)) = h {
            heads.push((*k, n, sz));
        }
    }
    // (the traits that require `Sized` of their own: `Self:` one of them exempts a method as `Self: Sized` does)
    let sized: Vec<String> = heads.iter().filter(|h| h.2).map(|h| h.1.clone()).collect();
    let sized_key = {
        let mut kh = crate::key::KeyHasher::new();
        for n in &sized {
            kh.add(n.as_bytes());
            kh.add(&0u8);
        }
        kh.finish()
    };
    let mut reason: crate::fxhash::FxMap<(crate::key::Key, crate::key::Key), (bool, Vec<String>)> = crate::fxhash::FxMap::default();
    let mut reasons: Vec<(String, (bool, Vec<String>))> = vec![];
    // (the program's type alias of a name, when it has one alone: read for a method's signature that names `Self` in
    // an alias's arguments. A reason that read one is not kept for the next check, whose alias may be another)
    let read_alias = std::cell::Cell::new(false);
    let alias = |name: &str| -> Option<Alias> {
        read_alias.set(true);
        let mut found = None;
        for it in items.iter().filter(|it| it.kind == K::Normal) {
            let mut ids = it.idents.iter().filter_map(|&(a, b)| src.get(a as usize..b as usize));
            let kw = |w: &&str| matches!(*w, "type" | "fn" | "impl" | "mod" | "const" | "static" | "use" | "macro_rules" | "extern" | "struct" | "enum" | "trait" | "union");
            if ids.find(kw) != Some("type") || ids.next() != Some(name) {
                continue;
            }
            if found.is_some() {
                return None;
            }
            let item = parse(src.get(it.start..it.end)?)?;
            let ItemKind::Type(_, g, _, Some(t)) = item.kind else { return None };
            found = Some((g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.clone()) } else { None }).collect(), t));
        }
        found
    };
    for (k, n, _) in &heads {
        let r = match memo.reason.get(&(*k, sized_key)).or_else(|| reason.get(&(*k, sized_key))) {
            Some(r) => r.clone(),
            None => {
                let item = match parsed_now.remove(k) {
                    Some(i) => Some(i),
                    None => texts.iter().find(|t| t.0 == *k).and_then(|t| parse(&t.1)),
                };
                let Some(item) = item else { continue };
                let ItemKind::Trait(_, g, supers, members) = &item.kind else { continue };
                read_alias.set(false);
                let r = own_reason(g, supers, members, &sized, &alias);
                if read_alias.get() {
                    reasons.push((n.clone(), r));
                    continue;
                }
                r
            }
        };
        reason.insert((*k, sized_key), r.clone());
        reasons.push((n.clone(), r));
    }
    memo.head = head;
    memo.reason = reason;
    let mut traits: HashMap<String, Option<(bool, Vec<String>)>> = HashMap::new();
    for (name, r) in reasons {
        // (two traits of one name: neither is judged)
        traits.entry(name).and_modify(|e| *e = None).or_insert(Some(r));
    }
    if traits.is_empty() {
        return None;
    }
    // (through supertraits of the program's: a fixpoint)
    // (each trait that is not, with the one rustc names: the trait whose own definition makes it so, through its
    // supertraits: `dyn Child` of `trait Child: Super` names `Super`)
    let mut bad: HashMap<&str, &str> = traits.iter().filter_map(|(n, r)| r.as_ref().filter(|r| r.0).map(|_| (n.as_str(), n.as_str()))).collect();
    loop {
        let mut changed = false;
        for (n, r) in &traits {
            let Some((_, sup)) = r else { continue };
            if bad.contains_key(n.as_str()) {
                continue;
            }
            if let Some(c) = sup.iter().find_map(|s| bad.get(s.as_str()).copied()) {
                bad.insert(n.as_str(), c);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let lifetime_bounds = texts.iter().any(|(_, t)| t.contains('\'') && t.contains(':'));
    if bad.is_empty() && !lifetime_bounds {
        return None;
    }
    // Read trait declarations across the workspace, but only diagnose
    // uses in the crate currently being checked.
    for (it, ext) in items.iter().zip(external) {
        if *ext { continue; }
        let Some(text) = src.get(it.start..it.end) else { continue };
        if !text.contains("dyn") {
            continue;
        }
        let b = text.as_bytes();
        let toks = crate::lexer::tokenize(b);
        let tk = |k: usize| &text[toks[k].1..toks[k].2];
        for k in 0..toks.len() {
            if toks[k].0 != 0 || tk(k) != "dyn" {
                continue;
            }
            // (`dyn a::b::Name`: the last segment; `dyn for<'a> Name<..>` past its binder)
            let mut j = k + 1;
            if j + 1 < toks.len() && tk(j) == "for" && tk(j + 1) == "<" {
                j += 1;
                let mut depth = 0;
                while j < toks.len() {
                    match tk(j) {
                        "<" => depth += 1,
                        ">" => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            let mut name = None;
            while j < toks.len() && toks[j].0 == 0 {
                name = Some((tk(j), toks[j].1));
                if j + 2 < toks.len() && tk(j + 1) == ":" && tk(j + 2) == ":" {
                    j += 3;
                } else {
                    break;
                }
            }
            let Some((n, npos)) = name else { continue };
            // A bare field object has no containing reference from
            // which to inherit a lifetime. Explicit bounds take precedence.
            let j = j + 1;
            if lifetime_bounds && k > 0 && tk(k - 1) == ":" && j < toks.len() && tk(j) == "<"
                && matches!(it.kind, K::Normal)
                && (0..k).any(|i| tk(i) == "struct")
                && let Some(end) = (j+1..toks.len()).find(|&i| tk(i) == ">")
                && (end + 1 == toks.len() || matches!(tk(end + 1), "," | "}"))
            {
                let args: Vec<_> = (j + 1..end).filter(|&i| toks[i].0 == 0 && b[toks[i].1 - 1] == b'\'')
                    .map(|i| format!("'{}", tk(i))).collect();
                if args.len() > 1 && ambiguous_object_lifetime(n, args, &texts) {
                    let line = it.line + text[..toks[k].1].matches('\n').count();
                    return Some(format!("{line}:1: ambiguous lifetime bound, explicit lifetime bound required (E0227)"));
                }
            }
            if let Some(c) = bad.get(n) {
                // Resolving this impl header needs the dyn trait's associated
                // types. For a GAT the impl set is itself needed to decide
                // which bounds apply, so the cycle starts at the declaration.
                if it.kind == K::ImplHeader && *c == n
                    && let Some(ItemKind::Impl(_, Some((false, tr)), ty, _)) = parse(&format!("{text}}}")).map(|i| i.kind)
                    && last(&tr) == n && object_receiver(&ty, n)
                {
                    for ((_, text), header) in texts.iter().zip(items.iter().filter(|it| it.kind == K::TraitHeader)) {
                        let Some(ItemKind::Trait(owner, _, _, members)) = parse(text).map(|i| i.kind) else { continue };
                        if owner == n && members.iter().any(|item| matches!(&item.kind, ItemKind::Type(_, g, _, _)
                            if !g.params.is_empty() && !self_sized(g, &sized)))
                        {
                            return Some(format!("{}:1: cycle detected when finding trait impls of `{n}` (E0391)", header.line));
                        }
                    }
                }
                // An unused free type alias does not require its RHS to be
                // well formed. Keep checking associated types and uses.
                if matches!(it.kind, crate::lexer::ItemKind::Normal)
                    && let Some(ItemKind::Type(alias, _, _, Some(_))) = parse(text).map(|item| item.kind)
                    && !items.iter().any(|other| other.start != it.start && other.idents.iter().any(|&(start, end)| {
                        src.get(start as usize..end as usize) == Some(alias.as_str())
                    }))
                {
                    continue;
                }
                let line = it.line + b[..toks[k].1].iter().filter(|&&c| c == b'\n').count();
                // (at the `dyn`, as rustc; at the trait's name when a supertrait is the one that is not)
                let at = it.start + if *c == n { toks[k].1 } else { npos };
                let col = at - src[..at].rfind('\n').map_or(0, |p| p + 1) + 1;
                let name = crate::program::trait_short_name(c);
                return Some(format!("{line}:{col}: the trait `{name}` is not dyn compatible (E0038)"));
            }
        }
    }
    None
}

/// E0038 / E0191 of an object of std's async closure traits, which rustc 1.100 takes as no `dyn`: `dyn AsyncFn(..)`
/// and `dyn AsyncFnMut(..)` are not dyn compatible (AsyncFnMut's generic associated type `CallRefFuture`: rustc names
/// AsyncFnMut where it lowers a signature's types, the trait written where the type check lowers a body's, async-await/
/// async-fn/dyn-pos.rs), and `dyn AsyncFnOnce(..)` leaves its `CallOnceFuture` unbound (E0191, the trait shown as rustc
/// shows it). At the bound, from its `for<..>`. The first in the program's own items, unless one of them declares a
/// trait of the name
pub(super) fn async_fn_object(src: &str, orig: &str, items: &[crate::lexer::SrcItem]) -> Option<String> {
    const NAMES: [&str; 3] = ["AsyncFn", "AsyncFnMut", "AsyncFnOnce"];
    let end = items.last().map_or(0, |l| l.end.min(src.len()));
    if memchr::memmem::find(&src.as_bytes()[..end], b"AsyncFn").is_none() {
        return None;
    }
    // (a trait of the program's of one of the names: its `dyn` is the program's. By the tokens, `trait` and the name:
    // a string's `"trait AsyncFn"` declares none)
    let own = |n: &str| {
        items.iter().any(|it| {
            let text = &src[it.start..it.end.min(src.len())];
            memchr::memmem::find(text.as_bytes(), b"trait").is_some() && {
                let t = crate::lexer::tokenize(text.as_bytes());
                t.windows(2).any(|p| p[0].0 == 0 && p[1].0 == 0 && &text[p[0].1..p[0].2] == "trait" && &text[p[1].1..p[1].2] == n)
            }
        })
    };
    for it in items {
        let Some(text) = src.get(it.start..it.end) else { continue };
        if !text.contains("AsyncFn") || !text.contains("dyn") {
            continue;
        }
        let b = text.as_bytes();
        let t = crate::lexer::tokenize(b);
        let sym = |q: usize, c: u8| q < t.len() && t[q].0 == 1 && b[t[q].1] == c;
        let ident = |q: usize| q < t.len() && t[q].0 == 0 && !(t[q].1 > 0 && b[t[q].1 - 1] == b'\'');
        let w = |q: usize| if q < t.len() && t[q].0 == 0 { &text[t[q].1..t[q].2] } else { "" };
        // (the token that closes the `<` / `(` at q: the `>` of a `->` is none)
        let close = |q: usize| {
            let (o, c) = if sym(q, b'<') { (b'<', b'>') } else { (b'(', b')') };
            let mut d = 0i32;
            for r in q..t.len() {
                if sym(r, o) {
                    d += 1;
                } else if sym(r, c) && !(c == b'>' && r > 0 && sym(r - 1, b'-')) {
                    d -= 1;
                    if d == 0 {
                        return r;
                    }
                }
            }
            t.len()
        };
        // (a fn's body: from the first `{` past its name outside parentheses and brackets)
        let body = (0..t.len()).find(|&q| w(q) == "fn" && ident(q + 1)).and_then(|f| {
            let mut d = 0i32;
            (f..t.len()).find(|&q| {
                if sym(q, b'(') || sym(q, b'[') {
                    d += 1;
                } else if sym(q, b')') || sym(q, b']') {
                    d -= 1;
                }
                d == 0 && sym(q, b'{')
            })
        });
        for k in 0..t.len() {
            if w(k) != "dyn" || !ident(k) {
                continue;
            }
            // (the object's bounds, `+` between them: lifetimes, `?Sized`, paths with their `<..>` or `(..)`)
            let mut j = k + 1;
            while j < t.len() {
                let at = j;
                if t[j].0 == 0 && !ident(j) {
                    j += 1;
                } else if sym(j, b'(') {
                    j = close(j) + 1;
                } else {
                    if sym(j, b'?') {
                        j += 1;
                    }
                    let binder = (w(j) == "for" && sym(j + 1, b'<')).then(|| (j + 1, close(j + 1)));
                    if let Some((_, c)) = binder {
                        j = c + 1;
                    }
                    if sym(j, b':') && sym(j + 1, b':') {
                        j += 2;
                    }
                    if !ident(j) {
                        break;
                    }
                    while ident(j) && sym(j + 1, b':') && sym(j + 2, b':') && ident(j + 3) {
                        j += 3;
                    }
                    let name = w(j);
                    j += 1;
                    if sym(j, b'<') {
                        j = close(j) + 1;
                    } else if sym(j, b'(') {
                        let (open, shut) = (j, close(j));
                        if let Some(&n) = NAMES.iter().find(|&&n| n == name).filter(|&&n| !own(n)) {
                            let (line, col) = super::item_pos(src, orig, &crate::prep::hoist_marks(src), it, t[at].1);
                            if n == "AsyncFnOnce" {
                                let shown = shown_async_once(text, &t, binder, open, shut);
                                return Some(format!("{line}:{col}: the value of the associated type `CallOnceFuture` in `{shown}` must be specified (E0191)"));
                            }
                            let c = if body.is_some_and(|q| k > q) { n } else { "AsyncFnMut" };
                            return Some(format!("{line}:{col}: the trait `{c}` is not dyn compatible (E0038)"));
                        }
                        j = shut + 1;
                        // (`-> T`: to the next `+`, or where the object's type ends)
                        if sym(j, b'-') && sym(j + 1, b'>') {
                            j += 2;
                            let mut d = 0i32;
                            while j < t.len() {
                                if sym(j, b'<') || sym(j, b'(') || sym(j, b'[') {
                                    d += 1;
                                } else if (sym(j, b'>') && !sym(j - 1, b'-')) || sym(j, b')') || sym(j, b']') {
                                    d -= 1;
                                    if d < 0 {
                                        break;
                                    }
                                } else if d == 0 && (sym(j, b'+') || sym(j, b',') || sym(j, b';') || sym(j, b'=') || sym(j, b'{') || sym(j, b'|')) {
                                    break;
                                }
                                j += 1;
                            }
                        }
                    }
                }
                if !sym(j, b'+') {
                    break;
                }
                j += 1;
            }
        }
    }
    None
}

/// `AsyncFnOnce(..)` of the tokens open..=shut (its parentheses) as rustc shows it in E0191: each argument's paths by
/// their last segment, its anonymous lifetimes and those of its own `for<..>` (binder, the `<`..`>` tokens) named
/// `'a`, `'b`, .. in order, past the names of the others it writes, under a `for<..>` of those names. An argument with
/// a binder of its own (`fn(&u8)`, `dyn Fn(&u8)`) is shown as written
fn shown_async_once(text: &str, t: &[(u8, usize, usize)], binder: Option<(usize, usize)>, open: usize, shut: usize) -> String {
    let b = text.as_bytes();
    let sym = |q: usize, c: u8| q < t.len() && t[q].0 == 1 && b[t[q].1] == c;
    let lifetime = |q: usize| t[q].0 == 0 && t[q].1 > 0 && b[t[q].1 - 1] == b'\'';
    let w = |q: usize| &text[t[q].1..t[q].2];
    let bound: Vec<&str> = binder.map_or(vec![], |(a, z)| (a + 1..z).filter(|&q| lifetime(q)).map(w).collect());
    let nested = (open + 1..shut).any(|q| t[q].0 == 0 && !lifetime(q) && (matches!(w(q), "dyn" | "impl") || sym(q + 1, b'(') && (w(q) == "fn" || w(q).starts_with("Fn") || w(q).starts_with("AsyncFn"))));
    // (the names the arguments write that are no binder's: the fresh names pass them)
    let taken: Vec<&str> = (open + 1..shut).filter(|&q| lifetime(q) && !bound.contains(&w(q)) && w(q) != "_").map(w).collect();
    let mut names: Vec<String> = vec![];
    let mut of_bound: Vec<(&str, String)> = vec![];
    // (rustc's names: `'a` to `'z`, then `'z0`, `'z1`, ..)
    let fresh = |names: &mut Vec<String>| {
        let mut k = 0usize;
        loop {
            let n = if k < 26 { format!("'{}", (b'a' + k as u8) as char) } else { format!("'z{}", k - 26) };
            if !taken.contains(&&n[1..]) && !names.contains(&n) {
                names.push(n.clone());
                return n;
            }
            k += 1;
        }
    };
    let mut args: Vec<String> = vec![String::new()];
    let mut d = 0i32;
    let mut prev_word = false;
    let mut q = open + 1;
    while q < shut {
        let cur = args.last_mut().unwrap();
        let word = t[q].0 != 1;
        if word && prev_word {
            cur.push(' ');
        }
        prev_word = word;
        if t[q].0 == 1 {
            let c = b[t[q].1];
            match c {
                b'<' | b'(' | b'[' => d += 1,
                b'>' if !sym(q.wrapping_sub(1), b'-') => d -= 1,
                b')' | b']' => d -= 1,
                _ => {}
            }
            if c == b',' && d == 0 {
                args.push(String::new());
                prev_word = false;
                q += 1;
                continue;
            }
            match c {
                // (`(u8,)` as written)
                b',' if sym(q + 1, b')') => cur.push(','),
                b',' | b';' => {
                    cur.push(c as char);
                    cur.push(' ');
                    prev_word = false;
                }
                b'+' => cur.push_str(" + "),
                b'-' if sym(q + 1, b'>') => {
                    cur.push_str(" -> ");
                    q += 2;
                    continue;
                }
                _ => cur.push(c as char),
            }
            // (an anonymous reference's lifetime)
            if c == b'&' && !nested && !(q + 1 < shut && lifetime(q + 1)) {
                let n = fresh(&mut names);
                cur.push_str(&n);
                cur.push(' ');
            }
        } else if lifetime(q) {
            let l = w(q);
            if !nested && (l == "_" || bound.contains(&l)) {
                let n = if l == "_" {
                    fresh(&mut names)
                } else if let Some((_, n)) = of_bound.iter().find(|(o, _)| *o == l) {
                    n.clone()
                } else {
                    let n = fresh(&mut names);
                    of_bound.push((l, n.clone()));
                    n
                };
                cur.push_str(&n);
            } else {
                cur.push('\'');
                cur.push_str(l);
            }
        } else if t[q].0 == 0 && sym(q + 1, b':') && sym(q + 2, b':') && q + 3 < shut && t[q + 3].0 == 0 {
            // (a path by its last segment)
            q += 3;
            prev_word = false;
            continue;
        } else {
            cur.push_str(w(q));
        }
        q += 1;
    }
    if args.last().is_some_and(|a| a.is_empty()) {
        args.pop();
    }
    let args: Vec<String> = args.into_iter().map(|a| a.trim().replace("  ", " ")).collect();
    let binder = if names.is_empty() { String::new() } else { format!("for<{}> ", names.join(", ")) };
    format!("{binder}AsyncFnOnce({})", args.join(", "))
}

/// The start of a bare object in a trait impl header already known to
/// target a trait object. Skip higher-ranked binders and parentheses.
pub(super) fn bare_impl_target(text: &str) -> Option<(usize, &str)> {
    if !text.contains('+') { return None; }
    let tokens = crate::lexer::tokenize(text.as_bytes());
    let word = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &text[a..b]);
    let mut i = (0..tokens.len()).find(|&i| word(i) == "for" && word(i + 1) != "<")? + 1;
    while word(i) == "(" { i += 1; }
    let start = tokens.get(i)?.1;
    if word(i) == "dyn" { return None; }
    Some((start, word(i)))
}

/// In editions accepting bare trait objects a bound on an associated
/// type does not give that type a value for a qualified projection.
pub(super) fn bare_projection_error(src: &str, it: &crate::lexer::SrcItem) -> Option<String> {
    let text = &src[it.start..it.end];
    if !text.contains("::") || !text.contains('<') || !text.contains("as ") { return None; }
    let ts = crate::lexer::tokenize(text.as_bytes());
    let word = |i: usize| ts.get(i).map_or("", |&(_, a, b)| &text[a..b]);
    for i in 1..ts.len() {
        let required: &[&str] = match word(i) {
            "IntoIterator" => &["Item", "IntoIter"],
            "Iterator" => &["Item"],
            "Deref" => &["Target"],
            "Future" => &["Output"],
            _ => continue,
        };
        if word(i - 1) != "<" || word(i + 1) != "<" { continue; }
        let mut depth = 1;
        let mut bound = Vec::new();
        let mut j = i + 2;
        while j < ts.len() && depth > 0 {
            match word(j) {
                "<" => depth += 1,
                ">" => depth -= 1,
                "=" if depth == 1 => bound.push(word(j - 1)),
                _ => {}
            }
            j += 1;
        }
        if word(j) != ":" || word(j + 1) != ":" || word(j + 3) != "as" { continue; }
        if let Some(name) = required.iter().find(|name| !bound.contains(name)) {
            let line = it.line + text[..ts[i].1].matches('\n').count();
            let col = src[..it.start + ts[i].1].rsplit('\n').next()?.chars().count() + 1;
            return Some(format!("{line}:{col}: the value of the associated type `{name}` in `{}` must be specified (E0191)", word(i)));
        }
    }
    None
}

/// Determine the object lifetime defaults supplied by the trait and its
/// supertraits. Carry the actual lifetime arguments through each edge.
fn ambiguous_object_lifetime(
    name: &str, args: Vec<String>, texts: &[(crate::key::Key, String)],
) -> bool {
    let mut pending = vec![(name.to_string(), args)];
    let mut visited = Vec::new();
    let mut bounds = Vec::new();
    while let Some((name, args)) = pending.pop() {
        if visited.len() > 256 { return false; }
        if visited.iter().any(|(n, a)| n == &name && a == &args) { continue; }
        visited.push((name.clone(), args.clone()));
        for (_, text) in texts.iter().filter(|(_, text)| text.contains(&name)) {
            let Some(item) = crate::parse::parse_file(text).ok().and_then(|f| f.items.into_iter().next()) else { continue };
            let ItemKind::Trait(n, params, supers, _) = item.kind else { continue };
            if n != name { continue; }
            let map: Vec<_> = params.params.iter().filter_map(|p| match p {
                GParam::Lifetime(l) => Some(l), _ => None,
            }).zip(&args).collect();
            let resolve = |l: &String| {
                if l.trim_start_matches('\'') == "static" { Some(l.clone()) }
                else { map.iter().find(|(key, _)| *key == l).map(|(_, arg)| (*arg).clone()) }
            };
            for bound in supers {
                match bound {
                    Bound::Lifetime(l) => {
                        if let Some(value) = resolve(&l) {
                            if value.trim_start_matches('\'') == "static" { return false; }
                            if !bounds.contains(&value) { bounds.push(value); }
                        }
                    }
                    Bound::Trait(_, p) => {
                        if let Some(seg) = p.segs.last() {
                            let values = seg.args.iter().filter_map(|a| match a {
                                GArg::Lifetime(l) => resolve(l), _ => None,
                            }).collect();
                            pending.push((seg.name.clone(), values));
                        }
                    }
                }
            }
        }
    }
    bounds.len() > 1
}

/// A completely generic object impl covers every sized instantiation
/// of the principal trait. Do not compare erased lifetime arguments or
/// conditional impls, which need the full solver.
pub(super) fn overlapping_object_impl(
    prog: &crate::program::Program, src: &str, items: &[crate::lexer::SrcItem],
    sums: &[crate::types::Summary], ext: &[bool],
) -> Option<String> {
    let mut heads = HashMap::new();
    for ((it, sm), &external) in items.iter().zip(sums).zip(ext) {
        let Some(crate::types::TySyn::Dyn(object)) = &sm.impl_self_ty else { continue };
        let Some(tr) = &sm.impl_trait else { continue };
        if external || sm.impl_head.is_some() || sm.impl_trait_lts || !sm.impl_trait_args.is_empty()
            || object.contains(['\'', '+', '=']) || src[it.start..it.end].contains("where")
        {
            continue;
        }
        let Some((principal, args)) = crate::acg::dyn_type_arguments(object) else { continue };
        if args.is_empty() { continue; }
        let generic = !sm.impl_generics.is_empty();
        if generic {
            if args.len() != sm.impl_generics.len() || !sm.impl_generics.iter().all(|(name, bounds)| {
                bounds.is_empty() && args.contains(&name.as_str())
            }) {
                continue;
            }
        } else {
            let types = prog.dyn_arg_types(object);
            if types.len() != args.len() || types.iter().any(|t| t.is_unsized()) { continue; }
        }
        let key = (tr, principal, args.len());
        if let Some(&prev) = heads.get(&key) && (generic || prev) {
            return Some(format!("{}:1: conflicting implementations of trait `{tr}` for type `dyn {principal}` (E0119)", it.line));
        }
        heads.insert(key, generic);
    }
    None
}
