//! Serialization of type syntax (TySyn) and summaries (Summary) (for the cache). Split out of front.rs: since it does not depend on syn,
//! The session can use it too, and zustc itself can compile it.

use crate::enc::{Enc, Rd};
use crate::types::TYS;
use crate::types::*;

impl Enc for TySyn {
    fn enc(&self, out: &mut Vec<u8>) {
        match self {
            TySyn::Prim(Ty::Vec(b)) => {
                out.push(35);
                (*b as u64).enc(out);
            }
            TySyn::Prim(Ty::ConstArg(n)) => {
                if let Ok(n) = u64::try_from(**n) {
                    out.push(36);
                    n.enc(out);
                } else {
                    out.push(38);
                    ((**n >> 64) as u64).enc(out);
                    (**n as u64).enc(out);
                }
            }
            TySyn::Prim(t) => out.push(TYS.iter().position(|x| x == t).unwrap() as u8),
            TySyn::Ref(m, i) => {
                out.push(20 + *m as u8);
                (**i).enc(out);
            }
            TySyn::Named(n) => {
                out.push(22);
                n.enc(out);
            }
            TySyn::App(n, a) => {
                out.push(23);
                n.enc(out);
                a.enc(out);
            }
            TySyn::Tuple(a) => {
                out.push(24);
                a.enc(out);
            }
            TySyn::Array(i, ArrLen::Lit(n)) => {
                out.push(25);
                (**i).enc(out);
                n.enc(out);
            }
            TySyn::Array(i, ArrLen::Const(c)) => {
                out.push(26);
                (**i).enc(out);
                c.enc(out);
            }
            TySyn::ConstExpr(text) => {
                out.push(37);
                text.enc(out);
            }
            TySyn::Slice(i) => {
                out.push(27);
                (**i).enc(out);
            }
            TySyn::Str => out.push(28),
            TySyn::Ptr(m, i) => {
                out.push(29 + *m as u8);
                (**i).enc(out);
            }
            TySyn::Dyn(n) => {
                out.push(31);
                n.enc(out);
            }
            TySyn::FnPtr(v, qualifiers) => {
                let tag = match (qualifiers.foreign_abi, qualifiers.is_unsafe) {
                    (false, false) => 32,
                    (true, false) => 39,
                    (false, true) => 40,
                    (true, true) => 41,
                };
                let tag = if qualifiers.variadic { tag | 0x40 } else { tag };
                out.push(if qualifiers.static_adt_output { tag | 0x80 } else { tag });
                v.enc(out);
            }
            TySyn::Assoc(b, n) => {
                out.push(33);
                (**b).enc(out);
                n.enc(out);
            }
            TySyn::Infer => out.push(34),
        }
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(match r.u8()? {
            c @ 0..18 => TySyn::Prim(TYS[c as usize]),
            c @ (20 | 21) => TySyn::Ref(c == 21, Box::new(TySyn::dec(r)?)),
            22 => TySyn::Named(String::dec(r)?),
            23 => TySyn::App(String::dec(r)?, Vec::dec(r)?),
            24 => TySyn::Tuple(Vec::dec(r)?),
            25 => TySyn::Array(Box::new(TySyn::dec(r)?), ArrLen::Lit(u64::dec(r)?)),
            26 => TySyn::Array(Box::new(TySyn::dec(r)?), ArrLen::Const(String::dec(r)?)),
            27 => TySyn::Slice(Box::new(TySyn::dec(r)?)),
            28 => TySyn::Str,
            c @ (29 | 30) => TySyn::Ptr(c == 30, Box::new(TySyn::dec(r)?)),
            31 => TySyn::Dyn(String::dec(r)?),
            tag if matches!(tag & 0x3f, 32 | 39..=41) => TySyn::FnPtr(Vec::dec(r)?, FnQualifiers {
                variadic: tag & 0x40 != 0, foreign_abi: matches!(tag & 0x3f, 39 | 41), is_unsafe: tag & 0x3f >= 40, static_adt_output: tag & 0x80 != 0,
            }),
            33 => TySyn::Assoc(Box::new(TySyn::dec(r)?), String::dec(r)?),
            34 => TySyn::Infer,
            35 => TySyn::Prim(Ty::Vec(u16::try_from(u64::dec(r)?).ok()?)),
            36 => TySyn::Prim(Ty::const_argument(u128::from(u64::dec(r)?))),
            37 => TySyn::ConstExpr(String::dec(r)?),
            38 => TySyn::Prim(Ty::const_argument((u128::from(u64::dec(r)?) << 64) | u128::from(u64::dec(r)?))),
            _ => return None,
        })
    }
}

impl Enc for VariantKind {
    fn enc(&self, out: &mut Vec<u8>) {
        out.push(*self as u8)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        [VariantKind::Unit, VariantKind::Tuple, VariantKind::Struct]
            .get(r.u8()? as usize)
            .copied()
    }
    fn is_empty_val(&self) -> bool {
        *self == VariantKind::Unit
    }
}

crate::enc_struct!(VariantSyn {
    name,
    kind,
    fields,
    discr,
    discr_src,
    is_default,
});
crate::enc_struct!(SigSyn {
    params,
    ret,
    symbol,
    is_extern,
    extern_rust,
    foreign_abi,
    target_features,
    async_no_suspend,
    variadic,
    is_main,
    impl_of,
    has_self,
    generics,
    argument_opaques,
    trait_of,
    has_body,
    impl_trait,
    self_ty,
    export,
    panic_handler,
    ret_from,
    is_unsafe,
    is_const,
    regions,
    preds,
    own_unsized,
    hr_outlives,
    track_caller,
    opaque_static,
    naked_win64,
});
crate::enc_struct!(RSigSyn { lts, slots, outlives, ty_outlives, outer, self_slots, derived, derived_ty, ret_proj });
crate::enc_struct!(RImplSyn { lts, self_slots, outlives, ty_outlives, free, wf_pairs, wf_vague, trait_lts, self_paths });
crate::enc_struct!(RHeadSyn { lts, self_slots, trait_lts, trait_args, outlives, ty_outlives });
crate::enc_struct!(Summary {
    fns,
    structs,
    unions,
    unit,
    non_exhaustive,
    reprs,
    const_fns,
    const_fn_tys,
    adt_err,
    impl_self,
    enums,
    trait_decl,
    trait_generics,
    impl_trait,
    derives,
    adt_generics,
    adt_bounds,
    adt_field_bounds,
    adt_signature_bounds,
    adt_unsized,
    adt_defaults,
    impl_generics,
    impl_self_ty,
    impl_self_path,
    impl_fn_quals,
    consts,
    statics,
    closures,
    assocs,
    aliases,
    alias_fixed_lts,
    alias_rcodes,
    const_regions,
    const_slots,
    where_types,
    impl_trait_args,
    impl_trait_lts,
    assoc_bounds,
    hdr_regions,
    impl_head,
    adt_regions,
    assoc_regions,
    ref_impl_fns,
    ref_impl_bad,
    ref_impl_unit_args,
    alias_lts,
    self_consts,
    assoc_const_decl,
    marker_args,
});
crate::enc_struct!(AdtFieldBounds { params });
crate::enc_struct!(RAdtSyn { lts, fields, outlives, ty_outlives });
crate::enc_struct!(AssocSyn {
    name,
    self_ty,
    generics,
    value,
});
crate::enc_struct!(ClosureSyn {
    name,
    generics,
    fields,
    sig,
    by_move,
    moved,
    ret_ann,
    n_parent,
    fake_reads,
    deref,
    mutated,
    param_caps,
    consumed_params,
    owning_fields,
    ignored_inputs,
});


impl Enc for (String, TySyn, String, bool) {
    fn enc(&self, out: &mut Vec<u8>) {
        self.0.enc(out);
        self.1.enc(out);
        self.2.enc(out);
        self.3.enc(out);
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some((
            String::dec(r)?,
            TySyn::dec(r)?,
            String::dec(r)?,
            bool::dec(r)?,
        ))
    }
}

/// For writing an instance's type arguments into the cache
pub fn put_ty(out: &mut Vec<u8>, t: &TySyn) {
    t.enc(out)
}

/// Reads one TySyn from d[*pos..]
pub fn read_ty(d: &[u8], pos: &mut usize) -> Option<TySyn> {
    let mut r = Rd { d, pos: *pos };
    let t = TySyn::dec(&mut r);
    *pos = r.pos;
    t
}

/// Where the TySyn at d[pos..] ends (read_ty's *pos after it), without making it. None where it is cut short
pub fn ty_end(d: &[u8], pos: usize) -> Option<usize> {
    fn text(r: &mut Rd) -> Option<()> {
        let n = r.varint()? as usize;
        r.take(n).map(|_| ())
    }
    fn list(r: &mut Rd) -> Option<()> {
        let n = r.varint()?;
        (0..n).try_for_each(|_| skip(r))
    }
    fn skip(r: &mut Rd) -> Option<()> {
        match r.u8()? {
            0..18 | 28 | 34 => Some(()),
            20 | 21 | 27 | 29 | 30 => skip(r),
            22 | 31 | 37 => text(r),
            23 => text(r).and_then(|_| list(r)),
            25 => skip(r).and_then(|_| r.varint()).map(|_| ()),
            26 | 33 => skip(r).and_then(|_| text(r)),
            35 | 36 => r.varint().map(|_| ()),
            38 => r.varint().and_then(|_| r.varint()).map(|_| ()),
            // (24, a tuple, and the fn pointers' tags)
            _ => list(r),
        }
    }
    let mut r = Rd { d, pos };
    skip(&mut r).map(|_| r.pos)
}

impl Summary {
    pub fn encode(&self, out: &mut Vec<u8>) {
        self.enc(out)
    }

    pub fn decode(d: &[u8]) -> Option<Summary> {
        Summary::dec(&mut Rd::new(d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ty_end stops where read_ty does, whatever follows, and finds a type cut short
    #[test]
    fn ty_end_is_read_tys() {
        let named = |n: &str| Box::new(TySyn::Named(n.to_string()));
        let qualifiers = |variadic, foreign_abi, is_unsafe, static_adt_output| FnQualifiers { variadic, foreign_abi, is_unsafe, static_adt_output };
        let mut all: Vec<TySyn> = TYS.iter().map(|&t| TySyn::Prim(t)).collect();
        all.extend([
            TySyn::Prim(Ty::Vec(256)),
            TySyn::Prim(Ty::const_argument(u128::from(u64::MAX))),
            TySyn::Prim(Ty::const_argument(u128::MAX - 1)),
            TySyn::Ref(false, named("Foo")),
            TySyn::Ref(true, Box::new(TySyn::Str)),
            TySyn::App("HashMap".into(), vec![*named("K"), TySyn::App("Vec".into(), vec![TySyn::Infer])]),
            TySyn::Tuple(vec![]),
            TySyn::Tuple(vec![*named("A"), TySyn::Str, *named("a name of more than 127 bytes ".repeat(9).as_str())]),
            TySyn::Array(named("T"), ArrLen::Lit(1 << 40)),
            TySyn::Array(named("T"), ArrLen::Const("N".into())),
            TySyn::ConstExpr("N + 1".into()),
            TySyn::Slice(named("u8")),
            TySyn::Ptr(false, named("P")),
            TySyn::Ptr(true, Box::new(TySyn::Slice(named("P")))),
            TySyn::Dyn("Iterator < Item = u8 >".into()),
            TySyn::Assoc(named("I"), "Item".into()),
            TySyn::Infer,
        ]);
        for bits in 0..16u8 {
            let q = qualifiers(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
            all.push(TySyn::FnPtr(vec![*named("X"), TySyn::Str], q));
        }
        for t in &all {
            let mut d = vec![7, 7];
            put_ty(&mut d, t);
            let end = d.len();
            for cut in 2..end {
                assert_eq!(ty_end(&d[..cut], 2), None, "{t:?} cut at {cut}");
            }
            d.extend([200, 3, 23, 0]);
            let mut pos = 2;
            assert_eq!(read_ty(&d, &mut pos).as_ref(), Some(t));
            assert_eq!((pos, ty_end(&d, 2)), (end, Some(end)), "{t:?}");
        }
    }
}
