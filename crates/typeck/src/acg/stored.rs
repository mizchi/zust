//! What a method with a `&mut self` receiver may store in it of an argument of a type parameter of its own.
//!
//! A borrow in the argument reaches the receiver only by a region that the signature ties to it. Of `fn next_key<K:
//! Seed<'de>>(&mut self, seed: K)` that is the one the argument's impl of the bound names as the trait's: with
//! `impl<'de, 'm> Seed<'de> for Key<'m, 'de>`, 'de and not 'm. So in `map.next_key(Key { out: &mut key })` the loan of
//! key ends with the call, and only what key holds is the receiver's.

use super::borrowck::Src;
use super::*;
use crate::types::{R_STATIC, Ty};

impl<'p> Cx<'p> {
    /// Takes out of srcs, what the arguments of a call of the method id hold, the loans that its bounds do not tie to
    /// the receiver
    pub(crate) fn keep_tied_sources(&mut self, id: u32, args: &[&Expr], srcs: &mut Vec<Src>) {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        for (i, arg) in args.iter().enumerate() {
            if srcs.is_empty() {
                return;
            }
            let Some(&Ty::Param(k)) = sig.params.get(i + 1) else { continue };
            if sig.self_ty.is_some_and(|t| prog.names_param(t, k)) {
                continue;
            }
            let Some(Ty::Struct(at)) = self.peek(arg) else { continue };
            let Some(tied) = self.tied_slots(id, k, Ty::Struct(at)) else { continue };
            let mut own = vec![];
            self.bk_direct(arg, &mut own);
            own.retain(|s| srcs.contains(s));
            for (j, other) in args.iter().enumerate() {
                if j != i {
                    let mut held = vec![];
                    self.bk_direct(other, &mut held);
                    own.retain(|s| !held.contains(s));
                }
            }
            if own.is_empty() {
                continue;
            }
            if !tied.contains(&true) {
                srcs.retain(|s| !own.contains(s));
                continue;
            }
            let pointees = self.untied_pointees(at, &tied);
            if pointees.is_empty() {
                continue;
            }
            srcs.retain(|s| !own.contains(s));
            for p in pointees {
                own = vec![Src::Local(self.bk_copy_out_srcs(own, p))];
            }
            srcs.extend(own);
        }
    }

    /// Whether what a call of the method id stores in the value of recv, a chain of method calls, may reach the place
    /// that the chain starts at: by a lifetime that the results of the chain's methods have of that place's type.
    /// `chart.mesh().label(&f)` with `fn mesh(&mut self) -> Mesh<'a, '_>` of a `Chart<'a>` and `fn label(&mut self, f: &'b
    /// dyn Fn())` of a `Mesh<'a, 'b>` keeps f as long as the borrow of chart that the mesh is, not in chart
    #[cold]
    #[inline(never)]
    pub(crate) fn reaches_start_of_chain(&self, recv: &Expr, id: u32) -> bool {
        use crate::types::R_UNKNOWN;
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let Some(rs) = sig.regions.as_deref().filter(|r| r.slots.len() == sig.params.len() + 1) else { return true };
        let mut codes = vec![];
        for (&t, slots) in sig.params.iter().zip(&rs.slots).skip(1) {
            let held = self.strip_refs(t);
            if !matches!(held, Ty::Dyn(_)) && prog.has_param(held) || slots.contains(&R_UNKNOWN) {
                return true;
            }
            codes.extend(slots.iter().copied().filter(|&c| c < R_STATIC));
        }
        let mut i = 0;
        while let Some(&c) = codes.get(i) {
            i += 1;
            for (a, b) in rs.outlives.iter().copied().chain(rs.derived.iter().map(|d| (d.1, d.2))) {
                if a == c && b < R_STATIC && !codes.contains(&b) {
                    codes.push(b);
                }
            }
        }
        // (the lifetimes, by their numbers, of the type that the method before was called on)
        let places = |slots: &[u8], codes: &[u8]| -> Vec<usize> { (0..slots.len()).filter(|&i| codes.contains(&slots[i])).collect() };
        let mut at = places(&rs.self_slots, &codes);
        let mut x = strip_paren(recv);
        for _ in 0..8 {
            let Expr::MethodCall(r, name, _, _, _) = x else { return true };
            let Some(Ty::Struct(on)) = self.peek(r).map(|t| self.strip_refs(t)) else { return true };
            let Some(sig) = prog.method(on, name).map(|m| &prog.sigs[m as usize]) else { return true };
            let Some(rs) = sig.regions.as_deref() else { return true };
            let (mut ret, mut refs) = (sig.ret, 0);
            while let Ty::Ref(_, t) = ret {
                (ret, refs) = (*t, refs + 1);
            }
            let Ty::Struct(made) = ret else { return true };
            let count = prog.adt_regions.get(&prog.base_of(made)).map_or(0, |r| r.lts.len());
            let Some(slots) = rs.slots.last().and_then(|s| s.get(refs..refs + count)) else { return true };
            if at.is_empty() || at.iter().any(|&i| slots.get(i).is_none_or(|&c| c == R_UNKNOWN)) {
                return true;
            }
            let named: Vec<u8> = at.iter().map(|&i| slots[i]).filter(|&c| c < rs.outer).collect();
            at = places(&rs.self_slots, &named);
            if at.is_empty() {
                return !named.is_empty();
            }
            x = strip_paren(r);
            if self.bk_place(x).is_some() {
                return true;
            }
        }
        true
    }

    /// Of each region of the type t, given for the type parameter k of the method id, whether k's bounds tie it to
    /// another of the signature's. None: not known
    fn tied_slots(&self, id: u32, k: u8, t: Ty) -> Option<Vec<bool>> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let (name, bounds) = sig.generics.get(k as usize)?;
        let regions = sig.regions.as_deref()?;
        if regions.ty_outlives.iter().any(|(n, _)| n == name) || prog.fn_preds.contains_key(&id) {
            return None;
        }
        let mut tied = vec![false; regionck::count(prog, t, 0)?];
        for b in bounds {
            let names_type = || sig.generics.iter().any(|(n, _)| b.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == n));
            if !named_lifetimes(b).any(|(_, l)| !matches!(l, "'_" | "'static")) && !names_type() {
                continue;
            }
            // (`K: Seed<'de, Value = &'de str>` ties what the value is made of)
            let tr = b.split('<').next()?.trim().rsplit("::").next()?;
            if b.contains('=') || b.starts_with("for") || !prog.user_traits.contains(tr) {
                return None;
            }
            let (clause, _) = prog.tdb.select_by_self(prog, t, tr)?;
            if clause.n != 0 {
                return None;
            }
            let Some(head) = clause.head.as_deref() else { continue };
            if head.self_slots.len() != tied.len() {
                return None;
            }
            let mut codes: Vec<u8> = head.trait_lts.iter().chain(head.trait_args.iter().flatten()).copied().collect();
            let mut i = 0;
            while let Some(&c) = codes.get(i) {
                i += 1;
                for &(a, b) in &head.outlives {
                    for (x, y) in [(a, b), (b, a)] {
                        if x == c && y != R_STATIC && !codes.contains(&y) {
                            codes.push(y);
                        }
                    }
                }
            }
            for (slot, code) in tied.iter_mut().zip(&head.self_slots) {
                *slot |= *code == R_STATIC || codes.contains(code);
            }
        }
        Some(tied)
    }

    /// The types that the references with an untied region in the fields of the struct sid point to, those that no tied
    /// region of it may be a reference to
    fn untied_pointees(&self, sid: u32, tied: &[bool]) -> Vec<Ty> {
        let prog = self.prog;
        let st = &prog.structs[sid as usize];
        let Some(def) = prog.adt_regions.get(&prog.base_of(sid)) else { return vec![] };
        // (a type argument's regions are its own slots, after the struct's)
        if def.fields.len() != st.fields.len() || def.lts.len() != tied.len() {
            return vec![];
        }
        let is_tied = |c: u8| tied.get(c as usize).copied().unwrap_or(true);
        let fields = || def.fields.iter().zip(&st.fields).map(|(codes, f)| (codes.as_slice(), f.1));
        let mut found = vec![];
        for (codes, t) in fields() {
            let Ty::Ref(_, p) = t else { continue };
            if codes.first().is_some_and(|&c| !is_tied(c)) && !found.contains(p) && !fields().any(|(codes, t)| match t {
                Ty::Ref(_, q) => codes.first().is_none_or(|&c| is_tied(c)) && self.may_refer(t, *p, &mut vec![])
                    || codes.iter().skip(1).any(|&c| is_tied(c)) && self.may_refer(*q, *p, &mut vec![]),
                _ => codes.iter().any(|&c| is_tied(c)) && self.may_refer(t, *p, &mut vec![]),
            }) {
                found.push(*p);
            }
        }
        found
    }

    /// Whether a value of the type t may hold a reference to a p
    fn may_refer(&self, t: Ty, p: Ty, seen: &mut Vec<u32>) -> bool {
        let prog = self.prog;
        match t {
            Ty::Ref(_, q) | Ty::Ptr(_, q) => {
                *q == p || match *q {
                    Ty::Str => matches!(p, Ty::Struct(s) if self.std_struct_name(s) == "String"),
                    Ty::Slice(e) => matches!(p, Ty::Array(x, _) if *x == *e)
                        || matches!(p, Ty::Struct(s) if self.std_struct_name(s) == "Vec" && prog.structs[s as usize].args.first() == Some(e)),
                    _ => false,
                } || self.may_refer(*q, p, seen)
            }
            Ty::Box(q) | Ty::Array(q, _) | Ty::Slice(q) => self.may_refer(*q, p, seen),
            Ty::Struct(sid) => {
                if seen.contains(&sid) {
                    return false;
                }
                seen.push(sid);
                let st = &prog.structs[sid as usize];
                prog.closure_of_struct.contains_key(&prog.base_of(sid))
                    || st.args.iter().any(|&a| self.may_refer(a, p, seen))
                    || st.fields.iter().any(|f| self.may_refer(f.1, p, seen))
                    || st.variants.iter().any(|v| v.fields.iter().any(|f| self.may_refer(f.1, p, seen)))
            }
            Ty::Dyn(_) | Ty::Param(_) | Ty::Assoc(_) | Ty::Fn(_) => true,
            _ => false,
        }
    }
}
