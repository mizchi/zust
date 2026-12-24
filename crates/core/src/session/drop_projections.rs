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

pub(super) fn check(prog: &Program, sums: &[Summary], src: &str, items: &[SrcItem], ext: &[bool]) -> Option<String> {
    let bytes = &src.as_bytes()[..items.last()?.end];
    let cow = memchr::memmem::find(bytes, b"Cow").is_some() && memchr::memmem::find(bytes, b"[").is_some();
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
            let slice_bound = cow && [Some(i), owner].into_iter().flatten().any(|j| text(j).contains("where") && text(j).contains('['));
            if !slice_bound && (fields.gat_bounds.is_empty() || !sig.generics.iter().any(|(_, bs)| bs.iter().any(|b| b.contains('=')))) { continue; }
            let Ok(Some(f)) = super::parse_fn(src, &items[i]) else { continue };
            let outer = owner.and_then(|h| header(text(h)));
            let mut generics = vec![&f.sig.generics];
            generics.extend(outer.as_ref());
            let env = Obligations::collect(prog, &sig.generics, &generics);
            if env.ambiguous.is_empty() && env.projections.is_empty() { continue; }
            for (k, ty) in std::iter::once(&sig.ret).chain(&sig.params).enumerate() {
                if let Some(e) = fields.check_type(ty, &env, &mut vec![]) {
                    let written = match (k, sig.has_self) {
                        (0, _) => f.sig.ret.as_ref(),
                        (1, true) => f.sig.recv_ty.as_ref(),
                        _ => f.sig.params.get(k - 1 - sig.has_self as usize).map(|p| &p.1),
                    };
                    let pos = written.and_then(crate::wf::pos_of).unwrap_or(f.declaration);
                    let line = items[i].line + (pos.line as usize).saturating_sub(1);
                    return Some(format!("{line}:{}: {e}", pos.col + 1));
                }
            }
        }
    }
    None
}
