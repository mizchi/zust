//! Which of a trait's impls with other arguments (`impl RangeBounds<T> for RangeInclusive<T>` beside `.. for
//! RangeInclusive<&T>`) a method call in a generic fn means: the one the fn's own bound names

use super::{has_hole, Program};
use crate::types::Ty;

impl Program {
    pub fn generic_impl_targs_match(&self, id: u32, receiver: Ty, patterns: &[Ty], actual: &[Ty]) -> bool {
        let sig = &self.sigs[id as usize];
        let mut solution = vec![None; sig.generics.len()];
        sig.self_ty.is_some_and(|template| self.match_ty_exact(template, receiver, &mut solution))
            && self.bind_impl_targs(id, patterns, actual, &mut solution)
            && self.impl_sized_args_fit(id, &solution)
    }

    pub fn bind_impl_targs(&self, id: u32, patterns: &[Ty], actual: &[Ty], solution: &mut [Option<Ty>]) -> bool {
        // A bound can spell a trailing argument that the impl leaves at
        // its default. Compare that default in the impl's parameter space.
        let mut expanded;
        let patterns = if patterns.len() < actual.len() {
            let sig = &self.sigs[id as usize];
            let (Some(tr), Some(subject)) = (sig.impl_trait.as_deref(), sig.self_ty) else { return false };
            let tr = tr.split('<').next().unwrap_or(tr).trim();
            if self.trait_parameters(tr).len() != actual.len() || !self.has_trait_type_defaults(tr) {
                return false;
            }
            expanded = patterns.to_vec();
            if self.fill_trait_type_defaults(tr, subject, &mut expanded).is_err() { return false; }
            &expanded[..]
        } else {
            patterns
        };
        patterns.len() == actual.len() && patterns.iter().zip(actual).all(|(&pattern, &ty)| {
            self.has_param(ty) || has_hole(self, ty) || self.match_ty_exact(pattern, ty, solution)
        })
    }

    /// Of impls of one trait with different arguments that a receiver fits, the one whose arguments are those of a
    /// bound of the fn checked on the receiver's type (a parameter's, or a where clause's): None when no bound, or
    /// none or more than one impl, tells
    /// (`root` is that fn, `params` its instance's types by the parameters' names)
    pub fn impl_by_caller_bound(
        &self, root: u32, params: &[(String, Ty)], cands: &[u32], at: Ty, owner: Option<&str>, fits: &dyn Fn(u32, Ty) -> bool,
    ) -> Option<u32> {
        let mut bare = at;
        if owner.is_none() {
            while let Ty::Ref(_, inner) = bare {
                bare = *inner;
            }
        }
        let base = |c: u32| {
            let t = self.sigs[c as usize].impl_trait.as_deref()?;
            let t = t.split('<').next().unwrap_or(t).trim();
            Some(t.rsplit("::").next().unwrap_or(t))
        };
        let fit: Vec<u32> = cands.iter().copied().filter(|&c| fits(c, at)).collect();
        let tr = base(*fit.first()?)?;
        if fit.len() < 2 || !fit.iter().all(|&c| base(c) == Some(tr)) {
            return None;
        }
        let sig = &self.sigs[root as usize];
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let types: Vec<Ty> = names.iter().map(|name| params.iter().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<_>>()?;
        // (the bounds on the receiver's type: of the parameters it is, and of the where clauses whose subject it is)
        let mut bounds: Vec<&str> = Vec::new();
        for ((name, bs), &t) in sig.generics.iter().zip(&types) {
            if t == bare && owner.is_none_or(|o| o == name) {
                bounds.extend(bs.iter().map(String::as_str));
            }
        }
        for (subject, qualifier, bs) in self.fn_preds.get(&root).into_iter().flatten() {
            if owner.is_some_and(|o| !matches!(subject, crate::types::TySyn::Named(n) if n == o)) {
                continue;
            }
            if self.pred_subject(subject, qualifier, sig, &names, &types) == Some(bare) {
                bounds.extend(bs.iter().map(String::as_str));
            }
        }
        let standard_borrow = matches!(tr, "Borrow" | "BorrowMut")
            && !self.tdb.user.contains("Borrow") && !self.tdb.user.contains("BorrowMut");
        let mut wanted: Vec<Vec<Ty>> = bounds
            .iter()
            .filter_map(|b| crate::ast_summary::bound_args(b))
            .filter(|(n, xs)| (n == tr || standard_borrow && tr == "Borrow" && n == "BorrowMut") && !xs.is_empty())
            .filter_map(|(_, xs)| xs.iter().map(|x| self.resolve_param_bound(x, &sig.generics, &names).ok().map(|x| self.subst(x, &types))).collect())
            .collect();
        if standard_borrow {
            wanted.dedup();
        }
        // (a bound of a std operator trait without its argument, `X: Add<Output = X>` beside `for<'a> Add<&'a X, Output
        // = X>` (crypto-primes' Monty): its Rhs is the default, Self, so the bounds name two impls, and the argument
        // chooses between them, `a.clone() + a` the one for X)
        let default_rhs = (super::op_trait_bit(tr) | super::op_assign_trait_bit(tr) != 0 || matches!(tr, "PartialEq" | "PartialOrd"))
            && !self.tdb.user.contains(tr)
            && bounds.iter().filter_map(|b| crate::ast_summary::bound_args(b)).any(|(n, xs)| n == tr && xs.is_empty());
        if default_rhs && wanted.iter().any(|w| w.as_slice() != [bare]) {
            return None;
        }
        let by_method = |wanted: &[Ty]| {
            let mut selected = fit.iter().copied().filter(|id| {
                self.impl_fn_targs.get(id).is_some_and(|args| args == wanted)
                    || self.generic_impl_fn_targs.get(id).is_some_and(|patterns| self.generic_impl_targs_match(*id, bare, patterns, wanted))
            });
            let id = selected.next()?;
            selected.next().is_none().then_some(id)
        };
        if wanted.is_empty() && !self.trait_super_args.is_empty() {
            // A concrete instantiation uses the trait arguments inherited from
            // its parameter bound, even when the type has several impls.
            let resolve = |bound: &str| {
                let (name, inner) = bound.split_once('<').unwrap_or((bound, ""));
                let args = super::written_type_args(inner.trim_end().strip_suffix('>').unwrap_or(inner));
                let written = self.super_written(name.trim(), &args, tr)?;
                let (_, args) = crate::ast_summary::bound_args(&written)?;
                args.iter().map(|arg| self.resolve_param_bound(arg, &sig.generics, &names).ok().map(|ty| self.subst(ty, &types))).collect::<Option<Vec<Ty>>>()
            };
            let mut inherited = bounds.iter().filter_map(|bound| resolve(bound));
            let wanted = inherited.next()?;
            if inherited.any(|args| args != wanted) { return None; }
            return by_method(&wanted);
        }
        let [wanted] = &wanted[..] else { return None };
        // The standard methods have no other arguments to disambiguate the borrowed type.
        // If the argument can itself select the impl, let overload resolution
        // check its type before using the enclosing bound.
        if (standard_borrow || fit.iter().all(|&id| self.sigs[id as usize].params.iter().skip(1).all(|&ty| !self.has_param(ty))))
            && let Some(method) = by_method(wanted)
        {
            return Some(method);
        }
        let heads = self.impl_targs.get(tr)?;
        let by_args = |c: u32| {
            let cs = &self.sigs[c as usize];
            let Some(st) = cs.self_ty else { return false };
            let mut sol = vec![None; cs.generics.len()];
            if !self.match_ty(st, bare, &mut sol) {
                return false;
            }
            let solved: Vec<Ty> = sol.iter().enumerate().map(|(k, s)| s.unwrap_or(Ty::Param(k as u8))).collect();
            let mut own = heads.iter().filter(|(hst, xs, _)| *hst == st && xs.len() == wanted.len());
            match (own.next(), own.next()) {
                (Some((_, xs, _)), None) => xs.iter().zip(wanted).all(|(&x, &w)| self.subst(x, &solved) == w),
                _ => false,
            }
        };
        let mut picked = fit.iter().copied().filter(|&c| by_args(c));
        match (picked.next(), picked.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }
}
