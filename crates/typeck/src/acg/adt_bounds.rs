//! The bounds the program's structs and enums put on their type parameters (`struct W<T: AsRef<str>>`), asked of what a
//! type gives them.

use super::{Cx, Program, Ty, has_hole};
use super::p1_expr::marker_surely_lacks;
use crate::traits::{Ans, SOLVED_NO, not_held, trait_name};

/// A bound of a struct's or an enum's parameter that a type's argument does not meet
pub(crate) struct Unmet {
    pub base: u32,
    /// the parameter's index
    pub param: u32,
    /// the error (E0277)
    pub message: String,
}

/// The error of the bound `b` of a parameter of the program's struct or enum base (or of a trait's: None), which a type
/// gives `t`, among all its arguments `args`: Some only where t surely does not meet it. Of a type that names a type
/// parameter's placeholder by the bounds of the generic fn it is in, whatever its parameters are (marked as the
/// solver's)
pub fn adt_bound_unmet(prog: &Program, base: Option<u32>, args: &[Ty], t: Ty, b: &str) -> Option<String> {
    let b = b.trim();
    let tr = trait_name(b);
    let names: Vec<&str> = base.map_or(vec![], |base| prog.structs[base as usize].generics.iter().map(String::as_str).collect());
    let own = prog.tdb.user.contains(tr);
    let bare = !b.contains(['<', '(']);
    // (`W<_>`, or an argument that a value has not told)
    if prog.has_param(t) || has_hole(prog, t) {
        return None;
    }
    // (a type parameter's placeholder, `W(t)` of an unbounded `t: T` for `struct W<T: Wf>`: by its bounds, which are its
    // whole environment (Insts::request's placeholder_lacks))
    if prog.is_placeholder_ty(t) && bare {
        let lacks = if own {
            prog.tdb.placeholder_lacks_own(prog, t, tr) && prog.tdb.excludes_rigid(prog, t, tr)
        } else {
            prog.tdb.placeholder_lacks(prog, t, tr)
        };
        if lacks {
            return Some(format!("the trait bound `{}: {}` is not satisfied {SOLVED_NO}", crate::traits::display_ty(prog, t), tr.replace("__u_", "")));
        }
    }
    if prog.names_placeholder(t, 0) {
        return prog.tdb.caller_lacks(prog, t, b, "", None, &names, args);
    }
    if args.iter().any(|&a| prog.names_placeholder(a, 0) && !bare) {
        return None;
    }
    let shown = || crate::traits::display_ty(prog, t);
    if own {
        // (one with another type than a binding's meets the trait: E0271, adt_output_mismatch's)
        if b.contains('=') {
            return None;
        }
        return (prog.tdb.holds_in(prog, t, b, &names, args) == Ans::No)
            .then(|| format!("the trait bound `{}: {}` is not satisfied (E0277)", shown(), crate::traits::display_name(&crate::traits::bound_text(b)).replace("__u_", "")));
    }
    // (std's marker traits, `struct AssertSync<T: Sync>` given a struct with a raw pointer field, or
    // `MustBeCopy<String>`: by what the type is made of)
    if marker_surely_lacks(prog, t, tr) || matches!(tr, "Fn" | "FnMut" | "FnOnce") && never_called(prog, t, 0) {
        return Some(format!("{} (E0277)", not_held(&shown(), b)));
    }
    let given = |syn: &crate::types::TySyn| prog.resolve_g(syn, &names).ok().map(|x| prog.subst(x, args)).filter(|&x| !prog.has_param(x));
    if let Some(failed) = prog.std_bound_fails(t, b, &given) {
        return Some(format!("{} (E0277)", not_held(&shown(), &failed)));
    }
    // (the trait it has, with another type for a binding: `W<Vec<u8>>` of `struct W<I: IntoIterator<Item = char>>`)
    if b.contains('=') && let Some((projection, want, got)) = prog.binding_mismatch(t, b, &names, args, None) {
        return Some(format!("type mismatch resolving `{projection} == {}`: it is `{}` (E0271)", prog.tn(want), prog.tn(got)));
    }
    None
}

/// Whether t is surely no fn, closure or fn object, nor a reference to one
fn never_called(prog: &Program, t: Ty, depth: u32) -> bool {
    match t {
        _ if depth > 8 || t.is_int() || t.is_float() => depth <= 8,
        Ty::Bool | Ty::Char | Ty::Str | Ty::Unit | Ty::Array(..) | Ty::Slice(_) => true,
        Ty::Ref(_, i) | Ty::Box(i) => never_called(prog, *i, depth + 1),
        Ty::Struct(sid) => {
            let base = prog.base_of(sid);
            prog.structs[sid as usize].placeholder.is_none() && !prog.is_closure(base) && !prog.structs[sid as usize].symbolic
                && !["Fn", "FnMut", "FnOnce"].iter().any(|tr| prog.impls.contains(&(base, tr.to_string())))
        }
        _ => false,
    }
}

impl Cx<'_> {
    /// A struct or enum of the program's in t (through its arguments, references, pointers, arrays and slices) whose
    /// parameter's bound (`struct NeedsBound<T: Bound>`) does not hold of what t gives the parameter
    pub(crate) fn unmet_adt_bound(&self, t: Ty, depth: u32) -> Option<Unmet> {
        let prog = self.prog;
        if depth > 8 || prog.adt_trait_bounds.is_empty() && prog.adt_signature_bounds.is_empty() {
            return None;
        }
        match t {
            Ty::Struct(sid) => {
                let sd = &prog.structs[sid as usize];
                let base = sd.base?;
                self.unmet_bound_of(base, &sd.args).or_else(|| sd.args.iter().find_map(|&a| self.unmet_adt_bound(a, depth + 1)))
            }
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.unmet_adt_bound(*i, depth + 1),
            _ => None,
        }
    }

    /// The first bound of the parameters of the program's struct or enum base that these arguments do not meet (one not
    /// told yet: a parameter)
    pub(crate) fn unmet_bound_of(&self, base: u32, args: &[Ty]) -> Option<Unmet> {
        let prog = self.prog;
        [&prog.adt_trait_bounds, &prog.adt_signature_bounds].into_iter().filter_map(|bounds| bounds.get(&base)).flatten().find_map(|(k, b)| {
            let message = adt_bound_unmet(prog, Some(base), args, *args.get(*k)?, b)?;
            Some(Unmet { base, param: *k as u32, message })
        })
    }
}
