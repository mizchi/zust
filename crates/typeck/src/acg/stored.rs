//! What a method with a `&mut self` receiver may store in it of an argument of a type parameter of its own.
//!
//! A borrow in the argument reaches the receiver only by a region that the signature ties to it. Of `fn next_key<K:
//! Seed<'de>>(&mut self, seed: K)` that is the one the argument's impl of the bound names as the trait's: with
//! `impl<'de, 'm> Seed<'de> for Key<'m, 'de>`, 'de and not 'm. So in `map.next_key(Key { out: &mut key })` the loan of
//! key ends with the call, and only what key holds is the receiver's.

use super::borrowck::Src;
use super::*;
use crate::types::{R_STATIC, Ty};

/// What a receiver that keeps some regions of a struct's keeps of one of its fields
#[derive(Clone, Copy, PartialEq)]
enum Kept {
    Nothing,
    /// What a place of this type holds that the field refers to, and not the reference
    Behind(Ty),
    Value,
}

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
            let Some(mut tied) = self.tied_slots(id, k, Ty::Struct(at)) else { continue };
            let mut own = vec![];
            self.bk_direct(arg, &mut own);
            own.retain(|&s| srcs.contains(&s) && !args.iter().enumerate().any(|(j, other)| j != i && self.may_give(other, s)));
            if own.is_empty() {
                continue;
            }
            if !tied.contains(&true) {
                srcs.retain(|s| !own.contains(s));
                continue;
            }
            let Some(fields) = self.kept_of_fields(at, &mut tied) else { continue };
            // (the tied regions are only behind references that are not: whichever field a loan is in)
            if !fields.contains(&Kept::Value) {
                srcs.retain(|s| !own.contains(s));
                let mut behind = false;
                for field in &fields {
                    if let Kept::Behind(p) = *field {
                        own = vec![Src::Local(self.bk_copy_out_srcs(own, p))];
                        behind = true;
                    }
                }
                if behind {
                    srcs.extend(own);
                }
                continue;
            }
            // (else only a loan that is known to be made for a field of an untied region is not kept: `Key { out: &s, name:
            // first(&s) }` borrows s twice, once for each)
            let def = &prog.structs[at as usize];
            let parts: Vec<(Kept, Ty, &Expr)> = match strip_paren(arg) {
                Expr::Struct(_, given, None) => given.iter().filter_map(|(name, x)| {
                    let i = def.fields.iter().position(|f| f.0 == *name)?;
                    Some((fields[i], def.fields[i].1, x))
                }).collect(),
                Expr::Call(f, given) if given.len() == def.fields.len() && borrowck::is_ctor_path(prog, f) => {
                    given.iter().enumerate().map(|(i, x)| (fields[i], def.fields[i].1, x)).collect()
                }
                Expr::Call(f, given) => {
                    let Some(kept) = self.fn_item(f).and_then(|made_by| self.kept_of_params(made_by, at, &tied)) else { continue };
                    kept.into_iter().zip(given).map(|((kept, t), x)| (kept, t, x)).collect()
                }
                Expr::Path(None, path) => {
                    let Some(l) = ident_of(path).and_then(|n| self.bk_local_of(n)).filter(|&l| own.contains(&Src::Local(l))) else { continue };
                    let Some(known) = self.bk_known_fields(l, at) else { continue };
                    let kept: Option<Vec<Src>> = fields.iter().enumerate().filter(|(_, kept)| **kept != Kept::Nothing)
                        .map(|(i, _)| known.iter().find(|f| f.0 == i).map(|f| f.1)).collect();
                    if let Some(kept) = kept {
                        srcs.retain(|&s| s != Src::Local(l));
                        srcs.extend(kept);
                    }
                    continue;
                }
                _ => continue,
            };
            for (i, &(kept, t, x)) in parts.iter().enumerate() {
                if kept == Kept::Value {
                    continue;
                }
                let mut part = vec![];
                self.bk_direct_part(x, Some(t), &mut part);
                part.retain(|&s| own.contains(&s) && !parts.iter().enumerate().any(|(j, other)| j != i && other.0 != Kept::Nothing && self.may_give(other.2, s)));
                srcs.retain(|s| !part.contains(s));
                if let Kept::Behind(p) = kept
                    && !part.is_empty()
                {
                    srcs.push(Src::Local(self.bk_copy_out_srcs(part, p)));
                }
            }
        }
    }

    /// Whether the value of e may hold what src stands for. A loan is made for one expression; a local can be read where
    /// bk_direct does not follow it
    fn may_give(&self, e: &Expr, src: Src) -> bool {
        let mut held = vec![];
        self.bk_direct(e, &mut held);
        held.contains(&src) || match src {
            Src::Local(l) => borrowck::has_macro(e) || borrowck::mentions(e, &self.bk.locals[l as usize].name),
            Src::Loan(_) => false,
        }
    }

    /// What the one that keeps the tied regions of a value of the struct sid keeps of each of its fields; tied has the
    /// regions too that the struct declares or implies to outlive one. None: its fields' regions are not known
    fn kept_of_fields(&mut self, sid: u32, tied: &mut [bool]) -> Option<Vec<Kept>> {
        let prog = self.prog;
        let st = &prog.structs[sid as usize];
        let def = prog.adt_regions.get(&prog.base_of(sid))?;
        // (a type argument's regions are its own slots, after the struct's)
        if def.fields.len() != st.fields.len() || def.lts.len() != tied.len() {
            return None;
        }
        // (`struct Key<'m: 'de, 'de>`, and the 'm of a `&'de &'m str`)
        let named = |c: u8| (c as usize) < def.lts.len();
        let mut outlives = def.outlives.clone();
        for codes in &def.fields {
            for (i, &outer) in codes.iter().enumerate() {
                outlives.extend(codes[i + 1..].iter().map(|&inner| (inner, outer)).filter(|&(a, b)| named(a) && named(b)));
            }
        }
        while let Some(&(a, _)) = outlives.iter().find(|&&(a, b)| tied.get(b as usize) == Some(&true) && tied.get(a as usize) == Some(&false)) {
            tied[a as usize] = true;
        }
        let tied: Vec<u8> = (0..tied.len() as u8).filter(|&i| tied[i as usize]).collect();
        Some(def.fields.iter().zip(&st.fields).map(|(codes, f)| self.kept(f.1, codes, def.lts.len() as u8, &tied)).collect())
    }

    /// What is kept so of each of the arguments of the fn id, which gives a value of the struct sid, and its type
    fn kept_of_params(&mut self, id: u32, sid: u32, tied: &[bool]) -> Option<Vec<(Kept, Ty)>> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let rs = sig.regions.as_deref().filter(|rs| rs.slots.len() == sig.params.len() + 1 && rs.derived_ty.is_empty())?;
        let Ty::Struct(made) = sig.ret else { return None };
        let made_of = rs.slots.last()?.get(..tied.len()).filter(|codes| prog.base_of(made) == prog.base_of(sid) && codes.iter().all(|&c| c <= R_STATIC))?;
        let mut ties: Vec<u8> = made_of.iter().zip(tied).filter(|(_, tied)| **tied).map(|(&c, _)| c).collect();
        let outlives = || rs.outlives.iter().copied().chain(rs.derived.iter().map(|d| (d.1, d.2)));
        while let Some((a, _)) = outlives().find(|(a, b)| ties.contains(b) && !ties.contains(a)) {
            ties.push(a);
        }
        Some(sig.params.iter().zip(&rs.slots).map(|(&t, codes)| {
            (if prog.has_param(t) { Kept::Value } else { self.kept(t, codes, R_STATIC, &ties) }, t)
        }).collect())
    }

    /// What is kept of a value of the type t, whose regions are codes, by what keeps the regions ties of them: each code
    /// below names is a lifetime's
    fn kept(&mut self, t: Ty, codes: &[u8], names: u8, ties: &[u8]) -> Kept {
        use crate::types::{R_DYN_DEFAULT, R_ELIDED_ADT};
        let marker = matches!(t, Ty::Struct(s) if self.std_struct_name(s) == "PhantomData");
        if marker || !self.bk_ty(t).1 {
            return Kept::Nothing;
        }
        if codes.iter().any(|&c| c >= names && !matches!(c, R_STATIC | R_ELIDED_ADT | R_DYN_DEFAULT)) {
            return Kept::Value;
        }
        match t {
            _ if !codes.iter().any(|c| ties.contains(c)) => Kept::Nothing,
            Ty::Ref(_, p) if codes.first().is_some_and(|&c| c < names && !ties.contains(&c)) => Kept::Behind(*p),
            _ => Kept::Value,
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
}
