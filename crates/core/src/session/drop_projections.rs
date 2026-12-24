//! Obligations that need the written type before field layout normalizes it.
//! In particular Cow<[T]> loses its ToOwned projection in the prelude and a
//! concrete GAT impl can erase constraints on its arguments.
use super::{FxMap, ItemKind, Program, SrcItem, Summary};
use crate::ast_summary::assoc_bindings;
use crate::ast_types::{gat_name, split_trait_assoc, tysyn};
use crate::parse::{self, Bound, GParam, Generics, ItemKind as Kind};
use crate::types::TySyn as T;

fn header(text: &str) -> Option<Generics> {
    let file = parse::parse_file(&format!("{} {{}}", text.trim_end().trim_end_matches('{'))).ok()?;
    match file.items.into_iter().next()?.kind {
        Kind::Impl(g, ..) => Some(g),
        _ => None,
    }
}

fn trait_name(s: &str) -> &str {
    s.split('<').next().unwrap_or(s).trim()
}

fn implies(prog: &Program, have: &str, need: &str) -> bool {
    have == need || have == "Copy" && need == "Clone"
        || prog.trait_marker_supers.get(have).is_some_and(|bs| bs.iter().any(|b| b == need))
}

#[derive(Default)]
struct Obligations {
    // Slice types with competing blanket Clone and slice ToOwned impls.
    ambiguous: Vec<T>,
    // Equalities whose RHS is another projection, plus its declared bounds.
    projections: Vec<(T, String, Vec<String>)>,
}

impl Obligations {
    fn collect(prog: &Program, params: &[(String, Vec<String>)], generics: &[&Generics]) -> Self {
        let mut out = Self::default();
        let predicates = || generics.iter().flat_map(|g| &g.preds);
        let known = |subject: &T| predicates().filter(|(ty, _)| tysyn(ty, None).as_ref() == Ok(subject))
            .flat_map(|(_, bs)| bs).filter_map(|b| match b {
                Bound::Trait(false, p) => p.segs.last().map(|s| s.name.clone()),
                _ => None,
            }).collect::<Vec<_>>();
        for (ty, _) in predicates() {
            if let Ok(t @ T::Slice(_)) = tysyn(ty, None) {
                let bs = known(&t);
                if bs.iter().any(|b| implies(prog, b, "Clone")) && !bs.iter().any(|b| b == "ToOwned") {
                    out.ambiguous.push(t);
                }
            }
        }
        for (param, bounds) in params {
            for bound in bounds.iter().filter(|b| b.contains('=')) {
                for (member, rhs) in assoc_bindings(bound) {
                    let T::Assoc(base, name) = &rhs else { continue };
                    let T::Named(other) = &**base else { continue };
                    let (name, qualified) = split_trait_assoc(name);
                    let Some((_, bs)) = params.iter().find(|(n, _)| n == other) else { continue };
                    let mut candidates = bs.iter().map(|b| trait_name(b)).filter(|tr| qualified.is_none_or(|q| q == *tr))
                        .filter_map(|tr| prog.assoc_bounds_of(tr, name).map(|decl| (tr, decl)));
                    let Some((tr, declared)) = candidates.next() else { continue };
                    if candidates.any(|(other, _)| other != tr) { continue; }
                    let mut available = declared.clone();
                    available.extend(known(&rhs));
                    out.projections.push((T::Assoc(Box::new(T::Named(param.clone())), member),
                        format!("<{other} as {tr}>::{name}"), available));
                }
            }
        }
        out
    }
}

struct Fields<'a> {
    prog: &'a Program,
    adts: FxMap<&'a str, &'a Summary>,
    gat_bounds: FxMap<(&'a str, &'a str), Vec<Vec<String>>>,
}

impl Fields<'_> {
    fn check_type(&self, t: &T, env: &Obligations, visited: &mut Vec<T>) -> Option<String> {
        if visited.len() >= 24 { return None; }
        match t {
            T::Tuple(args) => args.iter().find_map(|a| self.check_type(a, env, visited)),
            T::Array(_, crate::types::ArrLen::Lit(0)) => None,
            T::Array(el, _) => self.check_type(el, env, visited),
            T::App(name, args) if name == "Cow" && !self.adts.contains_key("Cow") && args.len() == 1 && env.ambiguous.contains(&args[0]) => {
                Some("type annotations needed: cannot determine the slice's associated `ToOwned::Owned` type (E0284)".into())
            }
            T::App(name, args) if !visited.contains(t) => {
                let def = self.adts.get(name.as_str())?;
                let (_, fields) = def.structs.iter().find(|(n, _)| n == name)?;
                visited.push(t.clone());
                for (_, field) in fields {
                    let actual = crate::program::subst_names_syn(field, &def.adt_generics, args, 0);
                    if let (T::Assoc(base, member), T::Assoc(instance, _)) = (field, &actual)
                        && let Some((gat, offset)) = gat_name(member)
                        && let (T::Tuple(written), T::Tuple(inst)) = (&**base, &**instance)
                        && let Some(T::Named(receiver)) = written.first()
                        && let Some((_, traits)) = def.adt_bounds.iter().find(|(n, _)| n == receiver)
                    {
                        for tr in traits {
                            let Some(required) = self.gat_bounds.get(&(trait_name(tr), gat)) else { continue };
                            for (arg, needs) in inst.iter().skip(1 + offset).zip(required) {
                                let Some((_, rhs, available)) = env.projections.iter().find(|(lhs, ..)| lhs == arg) else { continue };
                                for need in needs {
                                    if !available.iter().any(|have| implies(self.prog, have, need)) {
                                        return Some(format!("the trait bound `{rhs}: {need}` is not satisfied (E0277)"));
                                    }
                                }
                            }
                        }
                    }
                    if let Some(e) = self.check_type(&actual, env, visited) { return Some(e); }
                }
                None
            }
            _ => None,
        }
    }
}

fn signature_position(f: &super::ItemFn, index: usize, has_self: bool) -> parse::Pos {
    let written = match (index, has_self) {
        (0, _) => f.sig.ret.as_ref(),
        (1, true) => f.sig.recv_ty.as_ref(),
        _ => f.sig.params.get(index - 1 - has_self as usize).map(|p| &p.1),
    };
    written.and_then(crate::wf::pos_of).unwrap_or(f.declaration)
}

/// Check outlives obligations introduced by selecting an impl for a bounded
/// type argument. For example, Builder<Chain<A, B>> can require A::Error:
/// 'static even when Builder's only written requirement is Chain<A, B>: Task.
fn projected_outlives(prog: &Program, sums: &[Summary], src: &str, items: &[SrcItem], ext: &[bool]) -> Option<String> {
    let text = |i: usize| &src[items[i].start..items[i].end];
    let mut requirements = vec![];
    for (i, sm) in sums.iter().enumerate() {
        let (Some(tr), Some(T::App(base, args))) = (&sm.impl_trait, &sm.impl_self_ty) else { continue };
        if !sm.impl_trait_args.is_empty() || !text(i).contains("'static") { continue; }
        // A specialized or repeated argument could select another impl.
        if args.len() != sm.impl_generics.len() || !sm.impl_generics.iter().all(|(p, _)|
            args.iter().any(|a| matches!(a, T::Named(n) if n == p))) { continue; }
        let Some(g) = header(text(i)) else { continue };
        for (t, bounds) in &g.preds {
            if !bounds.iter().any(|b| matches!(b, Bound::Lifetime(l) if l == "'static")) { continue; }
            let Ok(T::Assoc(subject, member)) = tysyn(t, None) else { continue };
            let T::Named(param) = &*subject else { continue };
            let Some(k) = args.iter().position(|t| t == &*subject) else { continue };
            let Some((_, bs)) = sm.impl_generics.iter().find(|(n, _)| n == param) else { continue };
            let (name, qualified) = split_trait_assoc(&member);
            let mut providers = bs.iter().map(|b| trait_name(b)).filter(|t| qualified.is_none_or(|q| q == *t))
                .filter_map(|t| prog.assoc_bounds_of(t, name).map(|bs| (t, bs)));
            let Some((provider, declared)) = providers.next() else { continue };
            if providers.next().is_some() || declared.iter().any(|b| b == "'static") { continue; }
            requirements.push((trait_name(tr), base, k, provider, name.to_owned()));
        }
    }
    if requirements.is_empty() { return None; }
    let mut adts = FxMap::default();
    for sm in sums.iter().filter(|s| !s.adt_bounds.is_empty()) {
        for (name, _) in &sm.structs { adts.insert(name, sm); }
    }
    for (i, sm) in sums.iter().enumerate() {
        if ext.get(i) == Some(&true) { continue; }
        for (_, sig) in &sm.fns {
            if sig.generics.is_empty() || !sig.has_body { continue; }
            for (index, ty) in std::iter::once(&sig.ret).chain(&sig.params).enumerate() {
                let T::App(wrapper, args) = ty else { continue };
                let Some(def) = adts.get(wrapper) else { continue };
                for (generic, arg) in def.adt_generics.iter().zip(args) {
                    let T::App(base, actual) = arg else { continue };
                    let Some((_, bounds)) = def.adt_bounds.iter().find(|(param, _)| param == generic) else { continue };
                    for &(tr, owner, k, provider, ref name) in &requirements {
                        if owner != base || !bounds.iter().any(|b| b == tr) { continue; }
                        let Some(T::Named(param)) = actual.get(k) else { continue };
                        let Some((_, bs)) = sig.generics.iter().find(|(n, _)| n == param) else { continue };
                        if !bs.iter().any(|b| trait_name(b) == provider)
                            || bs.iter().any(|b| b == "'static" || b.contains('=') && assoc_bindings(b).iter().any(|(n, _)| n == name))
                        { continue; }
                        let Ok(Some(f)) = super::parse_fn(src, &items[i]) else { continue };
                        let outer = match items[i].kind {
                            ItemKind::ImplMember(h) => header(text(h as usize)),
                            _ => None,
                        };
                        let available = |g: &Generics| {
                            let static_bound = |bs: &[Bound]| bs.iter().any(|b| matches!(b, Bound::Lifetime(l) if l == "'static"));
                            // T: 'static also guarantees T::Item: 'static.
                            g.params.iter().any(|p| matches!(p, GParam::Ty(n, bs, _) if n == param && static_bound(bs)))
                                || g.preds.iter().any(|(t, bs)| match tysyn(t, None) {
                                    Ok(T::Named(n)) if &n == param => static_bound(bs),
                                    Ok(T::Assoc(subject, member)) if matches!(&*subject, T::Named(n) if n == param) => {
                                        let (field, source) = split_trait_assoc(&member);
                                        field == name && source.is_none_or(|tr| tr == provider) && static_bound(bs)
                                    }
                                    Ok(subject) if subject == *arg => bs.iter().any(|b| matches!(b, Bound::Trait(false, p)
                                        if p.segs.last().is_some_and(|s| s.name == tr))),
                                    _ => false,
                                })
                        };
                        if available(&f.sig.generics) || outer.as_ref().is_some_and(available) { continue; }
                        let pos = signature_position(&f, index, sig.has_self);
                        let line = items[i].line + (pos.line as usize).saturating_sub(1);
                        return Some(format!("{line}:{}: the associated type `<{param} as {provider}>::{name}` may not live long enough (E0310)", pos.col + 1));
                    }
                }
            }
        }
    }
    None
}

/// Follow an auto-trait's structural dependencies back to the field that
/// introduced a projection. Ordinary recursive types are coinductive. A
/// projection that requires its own impl to be selected first is not.
fn projection_cycle(prog: &Program, sums: &[Summary], src: &str, items: &[SrcItem], ext: &[bool]) -> Option<String> {
    use crate::types::Ty;
    use crate::ast_types::TARGS_PREFIX;

    fn reaches(p: &Program, ty: Ty, owner: u32, tr: &str, seen: &mut Vec<u32>) -> bool {
        match ty {
            Ty::Box(inner) | Ty::Array(inner, _) => reaches(p, *inner, owner, tr, seen),
            Ty::Struct(id) if !seen.contains(&id) && seen.len() < 64 => {
                if p.impls.contains(&(p.base_of(id), tr.to_owned())) { return false; }
                seen.push(id);
                id == owner || p.structs[id as usize].fields.iter().any(|f| reaches(p, f.1, owner, tr, seen))
            }
            _ => false,
        }
    }

    fn requires_field<'a>(p: &'a Program, owner: u32, subject: Ty, tr: &'a str, args: &[Ty], depth: usize) -> Option<&'a str> {
        if depth > 12 { return None; }
        if matches!(tr, "RefUnwindSafe" | "Send" | "Sync") && !p.user_traits.contains(tr) {
            // A direct auto bound on the projection impl can be assumed
            // coinductively. A separate trait obligation in the cycle cannot.
            return (depth > 1 && reaches(p, subject, owner, tr, &mut vec![])).then_some(tr);
        }
        let Some([clause]) = p.tdb.clauses.get(tr).map(Vec::as_slice) else { return None };
        let (Some(head), Some(params)) = (clause.self_ty, &clause.args) else { return None };
        let mut sol = vec![None; clause.n];
        if !clause.exact || !clause.where_ok || params.len() != args.len()
            || !p.match_ty_exact(head, subject, &mut sol)
            || !params.iter().zip(args).all(|(&formal, &actual)| p.match_ty_exact(formal, actual, &mut sol))
        { return None; }
        let Some(types) = sol.into_iter().collect::<Option<Vec<_>>>() else { return None };
        clause.body.iter().find_map(|pred| {
            let Ty::Param(k) = pred.ty else { return None };
            if pred.raw != pred.tr { return None; }
            requires_field(p, owner, types[k as usize], &pred.tr, &[], depth + 1)
        })
    }

    for (i, sm) in sums.iter().enumerate() {
        if ext.get(i) == Some(&true) || !sm.adt_generics.is_empty() { continue; }
        for (name, fields) in &sm.structs {
            for (k, (_, ty)) in fields.iter().enumerate() {
                let T::Assoc(tuple, member) = ty else { continue };
                let Some((tr, _)) = member.strip_prefix(TARGS_PREFIX).and_then(|s| s.split_once('#')) else { continue };
                let T::Tuple(parts) = &**tuple else { continue };
                let Some(&owner) = prog.struct_index.get(name) else { continue };
                let Ok(types) = parts.iter().map(|t| prog.resolve(t)).collect::<Result<Vec<_>, _>>() else { continue };
                let Some((&subject, args)) = types.split_first() else { continue };
                let Some(auto) = requires_field(prog, owner, subject, tr, args, 0) else { continue };
                let item = &items[i];
                let (l, c) = super::field_pos(&src[item.start..item.end], false, 0, k)?;
                return Some(format!("{}:{}: overflow evaluating the requirement `{name}: {auto}` (E0275)", item.line + l, c + 1));
            }
        }
    }
    None
}

pub(super) fn check(prog: &Program, sums: &[Summary], src: &str, items: &[SrcItem], ext: &[bool]) -> Option<String> {
    let bytes = &src.as_bytes()[..items.last()?.end];
    if !prog.assoc_bounds.is_empty() && memchr::memmem::find(bytes, b"'static").is_some()
        && let Some(error) = projected_outlives(prog, sums, src, items, ext)
    {
        return Some(error);
    }
    if !prog.assocs.is_empty() && !prog.tdb.clauses.is_empty()
        && let Some(error) = projection_cycle(prog, sums, src, items, ext)
    {
        return Some(error);
    }
    let cow = memchr::memchr(b'[', bytes).is_some() && memchr::memmem::find(bytes, b"Cow").is_some();
    if !cow && prog.gat_declared.is_empty() { return None; }
    let text = |i: usize| &src[items[i].start..items[i].end];
    let mut fields = Fields { prog, adts: FxMap::default(), gat_bounds: FxMap::default() };
    for (i, sm) in sums.iter().enumerate() {
        for (n, _) in &sm.structs { fields.adts.insert(n, sm); }
        for (tr, member, bs) in &sm.assoc_bounds {
            if bs.first().is_some_and(|b| b == "#gatdecl") && text(i).contains(':')
                && let Ok(file) = parse::parse_file(&format!("trait __G {{ {} }}", text(i)))
                && let Some(Kind::Trait(_, _, _, members)) = file.items.first().map(|it| &it.kind)
                && let Some(Kind::Type(_, g, ..)) = members.first().map(|it| &it.kind)
            {
                let bounds = g.params.iter().filter_map(|p| match p {
                    GParam::Ty(_, bs, _) => Some(bs.iter().filter_map(|b| match b {
                        Bound::Trait(false, path) => Some(parse::path_text(path)),
                        _ => None,
                    }).filter(|n| matches!(n.as_str(), "Copy" | "Clone") && !prog.user_traits.contains(n)).collect()),
                    _ => None,
                }).collect::<Vec<Vec<_>>>();
                if bounds.iter().any(|bs| !bs.is_empty()) { fields.gat_bounds.insert((tr, member), bounds); }
            }
        }
    }
    if !cow && fields.gat_bounds.is_empty() { return None; }
    for (i, sm) in sums.iter().enumerate() {
        if ext.get(i) == Some(&true) { continue; }
        for (_, sig) in &sm.fns {
            if !sig.has_body || sig.generics.is_empty() { continue; }
            let owner = if let ItemKind::ImplMember(h) = items[i].kind { Some(h as usize) } else { None };
            // The summary already records predicates on the function.
            // An impl header can also introduce a slice predicate. Check
            // the header before parsing the (potentially large) body.
            let slice_bound = cow && (sig.preds.iter().any(|(t, ..)| matches!(t, T::Slice(_)))
                || owner.is_some_and(|j| text(j).contains('[') && text(j).contains("where")
                    && header(text(j)).is_some_and(|g| g.preds.iter().any(|(ty, _)| matches!(ty, parse::Ty::Slice(_))))));
            if !slice_bound && (fields.gat_bounds.is_empty() || !sig.generics.iter().any(|(_, bs)| bs.iter().any(|b| b.contains('=')))) { continue; }
            let Ok(Some(f)) = super::parse_fn(src, &items[i]) else { continue };
            let outer = owner.and_then(|h| header(text(h)));
            let mut generics = vec![&f.sig.generics];
            generics.extend(outer.as_ref());
            let env = Obligations::collect(prog, &sig.generics, &generics);
            if env.ambiguous.is_empty() && env.projections.is_empty() { continue; }
            for (k, ty) in std::iter::once(&sig.ret).chain(&sig.params).enumerate() {
                if let Some(e) = fields.check_type(ty, &env, &mut vec![]) {
                    let pos = signature_position(&f, k, sig.has_self);
                    let line = items[i].line + (pos.line as usize).saturating_sub(1);
                    return Some(format!("{line}:{}: {e}", pos.col + 1));
                }
            }
        }
    }
    None
}
