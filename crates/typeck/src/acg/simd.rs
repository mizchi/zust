//! `core::arch::wasm32`'s SIMD intrinsics (issue #30): `v128` is a primitive here (`Ty::Vec(128)`, one IR value of
//! `Type::Vec(B128)`), and each intrinsic is lowered in place to one SIMD instruction of the IR (`VOp` with the
//! `Shape` its name gives: `f32x4_add` is `Add` on f32 lanes of 128 bits), or a few. Wider targets' intrinsics
//! (`core::arch::x86_64`'s `_mm256_add_ps`) would be the same instructions on a 256-bit shape. They are
//! not prelude functions: a program that names none of them pays nothing (#6), and there is no call per lane op.
//!
//! The names are rustc's (`f32x4_add`, `u8x16_shr`, `v128_load`, `i32x4_extract_lane::<N>`, the relaxed ones), and
//! so are the types: `v128` for vectors, the lane type for scalars, `u32` for shift amounts, `bool` for
//! `any_true` / `all_true`. A function of the program with the same name is called instead.

use super::*;
use crate::ir::{FloatCC, Lane, Shape, VBits, VOp};
use crate::parse::GArg;
use crate::simd_sig::{SArg, X86, simd_sig, split, x86_split};

/// A lane-shape prefix: (the 128-bit shape, unsigned)
fn shape(p: &str) -> Option<(Shape, bool)> {
    let (l, u) = match p {
        "i8x16" => (Lane::I8, false),
        "u8x16" => (Lane::I8, true),
        "i16x8" => (Lane::I16, false),
        "u16x8" => (Lane::I16, true),
        "i32x4" => (Lane::I32, false),
        "u32x4" => (Lane::I32, true),
        "i64x2" => (Lane::I64, false),
        "u64x2" => (Lane::I64, true),
        "f32x4" => (Lane::F32, false),
        "f64x2" => (Lane::F64, false),
        _ => return None,
    };
    Some((Shape::new(l, VBits::B128), u))
}

/// The memory access of a `v128_load8_lane` .. `v128_store64_lane` and the like: its shape from the width in the name
fn mem_shape(rest: &str) -> Shape {
    let bits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
    match bits.as_str() {
        "8" => Shape::I8X16,
        "16" => Shape::I16X8,
        "32" => Shape::I32X4,
        _ => Shape::I64X2,
    }
}

/// How its result is made from the operands
enum Plan {
    /// one op
    Op(Shape, VOp),
    /// a constructor: splat lane 0, replace the others
    Build(Shape),
    /// a load of the pointer (a lane, or 64 bits), then an op: splat / replace into zero / widen
    LoadSplat(Shape),
    LoadZero(Shape),
    LoadExtend(Shape, bool),
    /// `v128_load` / `v128_store`
    Load,
    Store,
    /// (vector, pointer): a lane from memory / to memory
    LoadLane(Shape, u8),
    StoreLane(Shape, u8),
    /// an x86 intrinsic (its const argument, if it has one)
    X86(u32),
    /// A cache hint. Evaluate its pointer without issuing a memory operation.
    Prefetch,
}

impl Cx<'_> {
    /// The lane index or shuffle index k of a call's const generic arguments (`::<3>`)
    fn simd_const(&mut self, seg: &crate::parse::Seg, k: usize, name: &str) -> R<u32> {
        // (a single name, written bare, as a type, or in braces: `::<_CMP_LT_OQ>`, `::<{ _CMP_LT_OQ }>`, `::<LANE>`)
        let single = |p: &Path| (p.segs.len() == 1 && p.segs[0].args.is_empty()).then(|| p.segs[0].name.clone());
        let path = match seg.args.get(k) {
            Some(GArg::Const(Expr::Path(None, p))) | Some(GArg::Ty(crate::parse::Ty::Path(None, p))) => Some(p),
            Some(GArg::Const(Expr::Block(None, false, b))) if b.stmts.len() == 1 => match &b.stmts[0] {
                crate::parse::Stmt::Expr(Expr::Path(None, p), false) => Some(p),
                _ => None,
            },
            _ => None,
        };
        let one = path.and_then(single);
        // (a const parameter of the function shadows the program's constants and the predicates: resolved below. A type
        // parameter is not a constant, also in braces: `::<{ T }>` with `T = [(); 1]`)
        if let Some(n) = &one {
            if self.env.params.iter().any(|p| &p.0 == n) && !self.const_param(n) {
                return err(SP, format!("`{name}`: const argument {} is not a constant", k + 1));
            }
        }
        let one = one.filter(|n| !self.env.params.iter().any(|p| &p.0 == n));
        let builtin_immediate = |constant| match name {
            "_mm_prefetch" => prefetch_hint(constant),
            "_mm_cvtps_ph" | "_mm256_cvtps_ph" => match constant {
                "_MM_FROUND_TO_NEAREST_INT" => Some(0),
                "_MM_FROUND_TO_NEG_INF" => Some(1),
                "_MM_FROUND_TO_POS_INF" => Some(2),
                "_MM_FROUND_TO_ZERO" => Some(3),
                "_MM_FROUND_CUR_DIRECTION" => Some(4),
                _ => None,
            },
            _ => None,
        };
        if let Some(n) = &one {
            if self.prog.const_index.contains_key(n) {
                // (a constant of the program's: its value, which must fit (not truncated to another lane))
                let v = self.prog.const_usize(n).or_else(|e| err(SP, e))?;
                return u32::try_from(v).or_else(|_| err(SP, format!("`{name}`: const argument {} is too large", k + 1)));
            }
            // (x86's comparison predicates by name: `_mm256_cmp_ps::<_CMP_LT_OQ>`)
            if let Some(v) = cmp_predicate(n) {
                return Ok(v);
            }
            if self.lookup(n).is_none() && let Some(v) = builtin_immediate(n.as_str()) {
                return Ok(v);
            }
        }
        if let Some([root, arch, cpu, hint]) = path.map(|p| p.segs.as_slice())
            && matches!(root.name.as_str(), "std" | "core")
            && arch.name == "arch"
            && matches!(cpu.name.as_str(), "x86" | "x86_64")
            && [root, arch, cpu, hint].iter().all(|s| s.args.is_empty() && s.fn_args.is_none())
            && let Some(v) = builtin_immediate(hint.name.as_str())
        {
            return Ok(v);
        }
        let ts = match seg.args.get(k) {
            Some(GArg::Const(e)) => crate::ast_types::const_arg_syn(e).or_else(|er| err(SP, er))?,
            // (a name written as a type: a const parameter. An array type is not an immediate: `::<[u8; 1]>`)
            // (only a const parameter's name: an alias of an array type is a type, `type A = [u8; 1]; ::<A>`)
            Some(GArg::Ty(t @ crate::parse::Ty::Path(None, p)))
                if p.segs.len() == 1 && p.segs[0].args.is_empty() && self.env.params.iter().any(|q| q.0 == p.segs[0].name) =>
            {
                match self.parse_ty(t)? {
                    // (a const parameter's value is a length on `()` (ast_types::const_arg_syn); a type parameter
                    // given an array type, `T = [u8; 1]`, is not one)
                    // (and the name must be declared `const` where the function says: a type parameter given
                    // `[(); 1]` has the same value)
                    Ty::Array(e, n) if *e == Ty::Unit && self.const_param(&p.segs[0].name) => return Ok(n),
                    Ty::ConstArg(n) if self.const_param(&p.segs[0].name) => {
                        return u32::try_from(*n).map_err(|_| format!("`{name}`: const argument {} is too large", k + 1));
                    }
                    _ => return err(SP, format!("`{name}`: const argument {} is not a constant", k + 1)),
                }
            }
            Some(GArg::Ty(_)) => return err(SP, format!("`{name}`: const argument {} is not a constant", k + 1)),
            _ => return err(SP, format!("`{name}` needs {} const argument(s): `{name}::<..>(..)`", k + 1)),
        };
        // (a constant past u32 is an error here, not truncated: `extract_lane::<4294967297>` is not lane 1. Array
        // lengths elsewhere keep their wrapping: `[u8; 4294967296]` may be declared and never used)
        let big = match &ts {
            crate::types::TySyn::Array(_, crate::types::ArrLen::Lit(n)) => *n > u32::MAX as u64,
            crate::types::TySyn::Array(_, crate::types::ArrLen::Const(c)) => {
                !self.env.params.iter().any(|p| &p.0 == c) && self.prog.const_usize(c).is_ok_and(|n| n > u32::MAX as u64)
            }
            _ => false,
        };
        if big {
            return err(SP, format!("`{name}`: const argument {} is too large", k + 1));
        }
        match self.resolve_body_ty(&ts).or_else(|er| err(SP, er))? {
            Ty::Array(_, n) => Ok(n),
            Ty::ConstArg(n) => u32::try_from(*n).map_err(|_| format!("`{name}`: const argument {} is too large", k + 1)),
            _ => err(SP, format!("`{name}`: const argument {} is not a constant", k + 1)),
        }
    }

    /// Whether a generic parameter of the function is a `const` one (its declared kind, `CONST_GENERIC`); a name the
    /// signature does not declare (an impl's) is taken as one
    fn const_param(&self, n: &str) -> bool {
        match self.prog.sigs.get(self.root as usize).and_then(|s| s.generics.iter().find(|g| g.0 == n)) {
            Some((_, bs)) => bs.iter().any(|b| b == crate::types::CONST_GENERIC),
            None => true,
        }
    }

    fn simd_lane(&mut self, seg: &crate::parse::Seg, l: Shape, name: &str) -> R<u8> {
        let n = self.simd_const(seg, 0, name)?;
        if n >= l.count() {
            return err(SP, format!("`{name}`: lane {n} is out of range (it has {} lanes)", l.count()));
        }
        Ok(n as u8)
    }

    /// A call of a `core::arch::wasm32` SIMD intrinsic, lowered in place (None: not one). The arguments and the
    /// result are crate::simd_sig's; the instruction is chosen here
    pub(crate) fn simd_call(&mut self, p: &Path, cargs: &[Expr]) -> R<Option<V>> {
        let last = p.segs.last().unwrap();
        let name = last.name.as_str();
        // (a local of that name (a closure, a fn pointer), a path the program's own function has (`Ops::_mm_add_ps`),
        // or a program's function of that name is called instead)
        if p.segs.len() == 1 && (self.lookup(name).is_some() || self.prog.const_index.contains_key(name)) {
            return Ok(None);
        }
        if !crate::simd_sig::arch_path(p.segs[..p.segs.len() - 1].iter().map(|s| s.name.as_str()), name) {
            return Ok(None);
        }
        if self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_some() || self.prog.index.contains_key(name) {
            return Ok(None);
        }
        let Some((args, ret)) = simd_sig(name) else {
            // (an x86 intrinsic's name that zustc does not have, rather than "cannot find")
            if x86_split(name).is_some() {
                return err(SP, format!("`{name}` is not one of the core::arch::x86_64 intrinsics zustc supports (tests/simd/README.md)"));
            }
            return Ok(None);
        };
        if name == "_mm256_zeroupper" {
            if !last.args.is_empty() || !cargs.is_empty() {
                return err(p.pos, format!("`{name}` takes no arguments"));
            }
            self.check_unsafe_op(name, p.pos)?;
            // Rust defines this as a hardware performance hint with no abstract-machine effect.
            return Ok(Some((None, Ty::Unit)));
        }
        // (the immediate as the last argument, `_mm256_shuffle_epi32(a, 0b_00_11_10_01)`: x86's intrinsics take it so
        //  too (`#[rustc_legacy_const_generics]`, chacha20 0.10's avx2 backend), as `::<IMM>(a)`)
        if x86_split(name).is_some() && last.args.is_empty() && cargs.len() == args.len() + 1 {
            let mut np = p.clone();
            let seg = np.segs.last_mut().unwrap();
            seg.args = vec![GArg::Const(cargs[cargs.len() - 1].clone())];
            return self.simd_call(&np, &cargs[..cargs.len() - 1]);
        }
        let (pre, rest) = split(name);
        let plan = if let Some(x) = x86_split(name) {
            if (x.op == "prefetch" || (x.op == "cvtps" && x.suffix == "ph")) && last.args.len() > 1 {
                return err(SP, format!("`{name}` takes one const argument"));
            }
            // (the const argument: a predicate, a lane, a shift, a half)
            let imm = if matches!(
                x.op,
                "cmp" | "extract" | "insert" | "slli" | "srli" | "srai" | "extractf128" | "extracti128" | "insertf128" | "inserti128" | "shufflelo" | "shufflehi"
                    | "alignr" | "blend" | "bslli" | "bsrli" | "permute" | "permute2f128" | "permute2x128" | "permute4x64" | "dp" | "prefetch" | "sha1rnds4" | "extracti32x4" | "clmulepi64"
                    | "aeskeygenassist"
            ) || (x.op == "shuffle" && x.suffix != "epi8")
                || (x.op == "cvtps" && x.suffix == "ph")
                || crate::simd_sig::x86_gather(x).is_some()
            {
                self.simd_const(last, 0, name)?
            } else {
                0
            };
            // (the immediates' ranges, as rustc's static asserts: a gather's scale 1, 2, 4 or 8; a comparison
            // predicate 5 bits; a 128-bit half 1 bit; the other immediates 8 bits)
            let max = match x.op {
                "cmp" => 31,
                "cvtps" if x.suffix == "ph" => 4,
                "sha1rnds4" => 3,
                "prefetch" => 7,
                "extractf128" | "extracti128" | "insertf128" | "inserti128" => 1,
                "insert" => if x.suffix == "epi64" { 1 } else { 3 },
                "extracti32x4" => 3,
                "extract" => u32::MAX,
                // (a blend's bits are its lanes': blend_pd 2, blend_ps / blend_epi32 / _mm256_blend_pd 4;
                // blend_epi16's 8 bits are each 128-bit half's)
                "blend" if x.suffix != "epi16" => {
                    let lanes = x.bits as u32 / if x.suffix == "pd" { 64 } else { 32 };
                    (1u32 << lanes.min(8)) - 1
                }
                _ => 255,
            };
            if crate::simd_sig::x86_gather(x).is_some() {
                if !matches!(imm, 1 | 2 | 4 | 8) {
                    return err(SP, format!("`{name}`: the scale must be 1, 2, 4 or 8, not {imm}"));
                }
            } else if imm > max {
                return err(SP, format!("`{name}`: the immediate {imm} is out of range (0..={max})"));
            }
            if x.op == "prefetch" { Plan::Prefetch } else { Plan::X86(imm) }
        } else if pre == "v128" {
            match rest {
                "not" => Plan::Op(Shape::I8X16, VOp::Not),
                "and" => Plan::Op(Shape::I8X16, VOp::And),
                "andnot" => Plan::Op(Shape::I8X16, VOp::AndNot),
                "or" => Plan::Op(Shape::I8X16, VOp::Or),
                "xor" => Plan::Op(Shape::I8X16, VOp::Xor),
                "bitselect" => Plan::Op(Shape::I8X16, VOp::Bitselect),
                "any_true" => Plan::Op(Shape::I8X16, VOp::AnyTrue),
                "load" => Plan::Load,
                "store" => Plan::Store,
                "load32_zero" | "load64_zero" => Plan::LoadZero(mem_shape(rest)),
                _ if rest.ends_with("_splat") => Plan::LoadSplat(mem_shape(rest)),
                _ => {
                    let l = mem_shape(rest);
                    let k = self.simd_lane(last, l, name)?;
                    if rest.starts_with("load") { Plan::LoadLane(l, k) } else { Plan::StoreLane(l, k) }
                }
            }
        } else {
            let Some((l, u)) = shape(pre) else { return Ok(None) };
            let cmp = |s: IntCC, uu: IntCC| if u { uu } else { s };
            // (the source shape's letter in `extend_low_u8x16` and the like: unsigned)
            let src_u = |s: &str| s.starts_with('u');
            let f = l.is_float();
            let o = match rest {
                // (a constructor: made a Build below)
                "" | "splat" => VOp::Splat,
                "extract_lane" => VOp::Extract(self.simd_lane(last, l, name)?),
                "replace_lane" => VOp::Replace(self.simd_lane(last, l, name)?),
                "shuffle" => {
                    let (n, w) = (l.count(), 16 / l.count());
                    let mut m = 0u128;
                    for k in 0..n {
                        let i = self.simd_const(last, k as usize, name)?;
                        if i >= 2 * n {
                            return err(SP, format!("`{name}`: index {i} is out of range (the two vectors have {} lanes)", 2 * n));
                        }
                        for j in 0..w {
                            m |= ((i * w + j) as u128) << (8 * (k * w + j));
                        }
                    }
                    VOp::Shuffle(m)
                }
                "swizzle" if l.lane == Lane::I8 => VOp::Swizzle,
                "relaxed_swizzle" if l.lane == Lane::I8 => VOp::RelaxedSwizzle,
                "eq" if f => VOp::Fcmp(FloatCC::Equal),
                "ne" if f => VOp::Fcmp(FloatCC::NotEqual),
                "lt" if f => VOp::Fcmp(FloatCC::LessThan),
                "gt" if f => VOp::Fcmp(FloatCC::GreaterThan),
                "le" if f => VOp::Fcmp(FloatCC::LessThanOrEqual),
                "ge" if f => VOp::Fcmp(FloatCC::GreaterThanOrEqual),
                "eq" => VOp::Icmp(IntCC::Equal),
                "ne" => VOp::Icmp(IntCC::NotEqual),
                "lt" => VOp::Icmp(cmp(IntCC::SignedLessThan, IntCC::UnsignedLessThan)),
                "gt" => VOp::Icmp(cmp(IntCC::SignedGreaterThan, IntCC::UnsignedGreaterThan)),
                "le" => VOp::Icmp(cmp(IntCC::SignedLessThanOrEqual, IntCC::UnsignedLessThanOrEqual)),
                "ge" => VOp::Icmp(cmp(IntCC::SignedGreaterThanOrEqual, IntCC::UnsignedGreaterThanOrEqual)),
                "add" => VOp::Add,
                "sub" => VOp::Sub,
                "mul" => VOp::Mul,
                "div" if f => VOp::Div,
                "neg" => VOp::Neg,
                "abs" => VOp::Abs,
                "sqrt" if f => VOp::Sqrt,
                "ceil" if f => VOp::Ceil,
                "floor" if f => VOp::Floor,
                "trunc" if f => VOp::Trunc,
                "nearest" if f => VOp::Nearest,
                "min" => VOp::Min(u),
                "max" => VOp::Max(u),
                "pmin" if f => VOp::Pmin,
                "pmax" if f => VOp::Pmax,
                "add_sat" => VOp::AddSat(u),
                "sub_sat" => VOp::SubSat(u),
                "avgr" => VOp::Avgr,
                "popcnt" if l.lane == Lane::I8 => VOp::Popcnt,
                "all_true" => VOp::AllTrue,
                "bitmask" => VOp::Bitmask,
                "shl" => VOp::Shl,
                "shr" => VOp::Shr(u),
                "q15mulr_sat" if l.lane == Lane::I16 => VOp::Q15MulrSat,
                "dot_i16x8" if l.lane == Lane::I32 => VOp::Dot,
                "narrow_i16x8" | "narrow_i32x4" => VOp::Narrow(u),
                "trunc_sat_f32x4" => VOp::FcvtToIntSat(false, u),
                "trunc_sat_f64x2_zero" => VOp::FcvtToIntSat(true, u),
                "convert_i32x4" | "convert_u32x4" if l.lane == Lane::F32 => VOp::FcvtFromInt(rest == "convert_u32x4"),
                "convert_low_i32x4" | "convert_low_u32x4" if l.lane == Lane::F64 => VOp::FcvtFromInt(rest == "convert_low_u32x4"),
                "demote_f64x2_zero" if l.lane == Lane::F32 => VOp::Demote,
                "promote_low_f32x4" if l.lane == Lane::F64 => VOp::Promote,
                "relaxed_trunc_f32x4" => VOp::RelaxedTrunc(false, u),
                "relaxed_trunc_f64x2_zero" => VOp::RelaxedTrunc(true, u),
                "relaxed_madd" if f => VOp::RelaxedMadd,
                "relaxed_nmadd" if f => VOp::RelaxedNmadd,
                "relaxed_min" if f => VOp::RelaxedMin,
                "relaxed_max" if f => VOp::RelaxedMax,
                "relaxed_laneselect" if !f => VOp::RelaxedLaneselect,
                "relaxed_q15mulr" if l.lane == Lane::I16 => VOp::RelaxedQ15Mulr,
                "relaxed_dot_i8x16_i7x16" if l.lane == Lane::I16 => VOp::RelaxedDot,
                "relaxed_dot_i8x16_i7x16_add" if l.lane == Lane::I32 => VOp::RelaxedDotAdd,
                _ => {
                    if let Some(s) = rest.strip_prefix("extend_low_") {
                        VOp::Extend(false, src_u(s))
                    } else if let Some(s) = rest.strip_prefix("extend_high_") {
                        VOp::Extend(true, src_u(s))
                    } else if let Some(s) = rest.strip_prefix("extmul_low_") {
                        VOp::ExtMul(false, src_u(s))
                    } else if let Some(s) = rest.strip_prefix("extmul_high_") {
                        VOp::ExtMul(true, src_u(s))
                    } else if let Some(s) = rest.strip_prefix("extadd_pairwise_") {
                        VOp::ExtAddPairwise(src_u(s))
                    } else if let Some(s) = rest.strip_prefix("load_extend_") {
                        VOp::Extend(false, src_u(s))
                    } else {
                        return Ok(None);
                    }
                }
            };
            // (the two that are not one op: a constructor, `i16x8_load_extend_i8x8` and the like)
            match o {
                VOp::Splat if rest.is_empty() => Plan::Build(l),
                VOp::Extend(_, u) if rest.starts_with("load_extend_") => Plan::LoadExtend(l, u),
                o => Plan::Op(l, o),
            }
        };
        if cargs.len() != args.len() {
            return err(SP, format!("`{name}` takes {} argument(s), found {}", args.len(), cargs.len()));
        }
        // Raw-pointer memory intrinsics need unsafe. Prefetch also requires an SSE target-feature context in Rust.
        if args.iter().any(|a| matches!(a, SArg::P(..))) {
            self.check_unsafe_op(name, p.pos)?;
        }
        let mut vals: Vec<Value> = vec![];
        let mut never = false;
        for (e, a) in cargs.iter().zip(&args) {
            let (x, t) = match *a {
                SArg::V(w) => {
                    let (x, t) = self.expr(e, Some(Ty::Vec(w)))?;
                    self.same(SP, t, Ty::Vec(w))?;
                    (x, t)
                }
                SArg::S(want) => {
                    let (x, t) = self.expr(e, Some(want))?;
                    self.same(SP, t, want)?;
                    (x, t)
                }
                SArg::P(want, mutable) => {
                    // (`*const T`: a `*mut T`, `&T` or `&mut T` coerces; `*mut T`: a `*mut T` or `&mut T`)
                    let (x, t) = self.expr(e, Some(Ty::Ptr(mutable, intern(want))))?;
                    let ok = match t {
                        Ty::Never => true,
                        Ty::Ptr(m, i) | Ty::Ref(m, i) => *i == want && (m || !mutable),
                        _ => false,
                    };
                    if !ok {
                        let w = self.prog.tn(Ty::Ptr(mutable, intern(want)));
                        return err(SP, format!("mismatched types: `{name}` takes `{w}`, found `{}`", self.prog.tn(t)));
                    }
                    (x, t)
                }
                SArg::R(want) => {
                    let r = Ty::Ref(false, intern(want));
                    let (x, t) = self.expr(e, Some(r))?;
                    if !matches!(t, Ty::Never) && !matches!(t, Ty::Ref(_, i) if *i == want) {
                        return err(SP, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(r), self.prog.tn(t)));
                    }
                    (x, t)
                }
            };
            match x {
                Some(x) => vals.push(x),
                None if t == Ty::Never => never = true,
                None => return err(SP, format!("`{name}`: an argument has no value")),
            }
        }
        if never {
            return Ok(Some((None, Ty::Never)));
        }
        let m = &mut self.b.m;
        let r = match plan {
            Plan::Prefetch => return Ok(Some((None, Ty::Unit))),
            Plan::X86(imm) => {
                let x = x86_split(name).unwrap();
                let before = m.ops.len();
                return match x86_emit(m, x, imm, &vals)? {
                    Some(r) => Ok(Some((Some(r), ret))),
                    // (a store: it recorded its instructions. One that recorded none is not supported:
                    // `_mm_maskstore_ss` is not `_mm_store_ss`)
                    None if ret == Ty::Unit && m.ops.len() > before => Ok(Some((None, Ty::Unit))),
                    None => err(SP, format!("`{name}` is not supported yet")),
                };
            }
            // (a bitmask is an i32 in the IR: u16 / u8 in Rust)
            Plan::Op(l, o @ VOp::Bitmask) => {
                let r = m.simd(l, o, &vals);
                m.ireduce(if l.lane == Lane::I8 { Type::I16 } else { Type::I8 }, r)
            }
            Plan::Op(l, o) => m.simd(l, o, &vals),
            Plan::Build(l) => {
                let mut x = m.simd(l, VOp::Splat, &vals[..1]);
                for (k, &a) in vals.iter().enumerate().skip(1) {
                    x = m.simd(l, VOp::Replace(k as u8), &[x, a]);
                }
                x
            }
            Plan::Load => m.load(Type::Vec(VBits::B128), vals[0], 0),
            Plan::Store => {
                m.store(vals[1], vals[0], 0);
                return Ok(Some((None, Ty::Unit)));
            }
            Plan::LoadSplat(l) => {
                let s = m.load(l.lane.ty(), vals[0], 0);
                m.simd(l, VOp::Splat, &[s])
            }
            Plan::LoadZero(l) => {
                let s = m.load(l.lane.ty(), vals[0], 0);
                let z = m.vconst(0);
                m.simd(l, VOp::Replace(0), &[z, s])
            }
            Plan::LoadExtend(l, u) => {
                let s = m.load(Type::I64, vals[0], 0);
                let x = m.simd(Shape::I64X2, VOp::Splat, &[s]);
                m.simd(l, VOp::Extend(false, u), &[x])
            }
            Plan::LoadLane(l, k) => {
                let s = m.load(l.lane.ty(), vals[1], 0);
                m.simd(l, VOp::Replace(k), &[vals[0], s])
            }
            Plan::StoreLane(l, k) => {
                let s = m.simd(l, VOp::Extract(k), &vals[..1]);
                m.store(s, vals[1], 0);
                return Ok(Some((None, Ty::Unit)));
            }
        };
        Ok(Some((Some(r), ret)))
    }
}

fn prefetch_hint(name: &str) -> Option<u32> {
    Some(match name {
        "_MM_HINT_NTA" => 0,
        "_MM_HINT_T2" => 1,
        "_MM_HINT_T1" => 2,
        "_MM_HINT_T0" => 3,
        "_MM_HINT_ET1" => 6,
        "_MM_HINT_ET0" => 7,
        _ => return None,
    })
}

/// An AVX comparison predicate's value (`_CMP_LT_OQ`)
fn cmp_predicate(n: &str) -> Option<u32> {
    const P: [&str; 32] = [
        "EQ_OQ", "LT_OS", "LE_OS", "UNORD_Q", "NEQ_UQ", "NLT_US", "NLE_US", "ORD_Q", "EQ_UQ", "NGE_US", "NGT_US", "FALSE_OQ", "NEQ_OQ", "GE_OS",
        "GT_OS", "TRUE_UQ", "EQ_OS", "LT_OQ", "LE_OQ", "UNORD_S", "NEQ_US", "NLT_UQ", "NLE_UQ", "ORD_S", "EQ_US", "NGE_UQ", "NGT_UQ", "FALSE_OS",
        "NEQ_OS", "GE_OQ", "GT_OQ", "TRUE_US",
    ];
    let k = n.strip_prefix("_CMP_")?;
    P.iter().position(|&p| p == k).map(|i| i as u32)
}

/// The lanes of an x86 suffix, as an IR lane type (unsigned)
fn x86_shape(suffix: &str, bits: u16) -> Option<(Shape, bool)> {
    let (l, u) = match suffix {
        "ps" | "ss" => (Lane::F32, false),
        "pd" | "sd" => (Lane::F64, false),
        "epi8" | "si128" | "si256" => (Lane::I8, false),
        "epu8" => (Lane::I8, true),
        "epi16" => (Lane::I16, false),
        "epu16" => (Lane::I16, true),
        "epi32" => (Lane::I32, false),
        "epu32" => (Lane::I32, true),
        "epi64" | "epi64x" => (Lane::I64, false),
        _ => return None,
    };
    Some((Shape::new(l, VBits::from_bits(bits as u32)?), u))
}

/// A vector of zeros
fn zero(m: &mut crate::ir::Recorder, w: VBits) -> Value {
    if w == VBits::B128 {
        return m.vconst(0);
    }
    let z = m.iconst(Type::I64, 0);
    m.simd(Shape::new(Lane::I64, w), VOp::Splat, &[z])
}

/// An x86 intrinsic in IR instructions (None: no value, or not supported). x86's semantics where they differ from
/// the IR's (wasm's): min / max (`a < b ? a : b`), shifts past the lane width, out-of-range float to int conversions
/// (0x80000000), and the instructions that work within each 128-bit half of a 256-bit vector (`packs`)
fn x86_emit(m: &mut crate::ir::Recorder, x: X86, imm: u32, v: &[Value]) -> R<Option<Value>> {
    let w = VBits::from_bits(x.bits as u32).unwrap();
    if let Some(g) = crate::simd_sig::x86_gather(x) {
        return Ok(Some(gather(m, g, imm, v)));
    }
    let half_conversion = match (x.op, x.suffix) {
        ("cvtph", "ps") => Some(VOp::X86HalfToFloat),
        ("cvtps", "ph") => Some(VOp::X86FloatToHalf(imm as u8)),
        _ => None,
    };
    if let Some(conversion) = half_conversion {
        return Ok(Some(m.simd(Shape::new(Lane::F32, w), conversion, v)));
    }
    // (`_mm512_broadcast_i32x4(a)`: the 128-bit vector in each of the four parts)
    if (x.op, x.suffix) == ("broadcast", "i32x4") && w == VBits::B512 {
        let pair = m.simd(Shape::new(Lane::I8, VBits::B256), VOp::Concat, &[v[0], v[0]]);
        return Ok(Some(m.simd(Shape::new(Lane::I8, w), VOp::Concat, &[pair, pair])));
    }
    // (the scalar forms, `_ss` / `_sd`: lane 0 only. A load reads one element into a vector of zeros, a store writes
    // one; arithmetic and compares put lane 0 of the packed result into a's lanes)
    // (the low 64 bits of a 128-bit vector: stored alone, or loaded into a vector of zeros)
    if matches!((x.op, x.suffix), ("storel" | "loadl", "epi64") | ("loadu", "si64")) {
        let sh = Shape::new(Lane::I64, w);
        if x.op == "storel" {
            let e = m.simd(sh, VOp::Extract(0), &[v[1]]);
            m.store(e, v[0], 0);
            return Ok(None);
        }
        let e = m.load(Lane::I64.ty(), v[0], 0);
        let z = zero(m, w);
        return Ok(Some(m.simd(sh, VOp::Replace(0), &[z, e])));
    }
    if matches!(x.suffix, "ss" | "sd") && x.op != "broadcast" {
        let sh = Shape::new(if x.suffix == "ss" { Lane::F32 } else { Lane::F64 }, w);
        let l = sh.lane;
        return Ok(match x.op {
            "load" | "loadu" => {
                let e = m.load(l.ty(), v[0], 0);
                let z = zero(m, w);
                Some(m.simd(sh, VOp::Replace(0), &[z, e]))
            }
            "store" | "storeu" => {
                let e = m.simd(sh, VOp::Extract(0), &[v[1]]);
                m.store(e, v[0], 0);
                None
            }
            "set" => {
                let z = zero(m, w);
                Some(m.simd(sh, VOp::Replace(0), &[z, v[0]]))
            }
            "move" => {
                let e = m.simd(sh, VOp::Extract(0), &[v[1]]);
                Some(m.simd(sh, VOp::Replace(0), &[v[0], e]))
            }
            "add" | "sub" | "mul" | "div" | "min" | "max" | "sqrt" | "floor" | "ceil" | "cmpeq" | "cmpneq" | "cmplt" | "cmple" | "cmpgt" | "cmpge" | "cmp" | "fmadd"
            | "fmsub" | "fnmadd" | "fnmsub" => {
                let packed = X86 { suffix: if x.suffix == "ss" { "ps" } else { "pd" }, ..x };
                // (`_mm_sqrt_sd(a, b)`, `_mm_floor_ss(a, b)`: of b's lane 0)
                let args = if matches!(x.op, "sqrt" | "floor" | "ceil") && v.len() == 2 { &v[1..] } else { v };
                let Some(p) = x86_emit(m, packed, imm, args)? else { return Ok(None) };
                let e = m.simd(sh, VOp::Extract(0), &[p]);
                Some(m.simd(sh, VOp::Replace(0), &[v[0], e]))
            }
            _ => None,
        });
    }
    let Some((sh, u)) = x86_shape(x.suffix, x.bits).or(match x.suffix {
        // (suffixes of results that are not vectors: cvtss_f32, cvtsi128_si32, set_m128)
        "f32" => Some((Shape::new(Lane::F32, w), false)),
        "f64" => Some((Shape::new(Lane::F64, w), false)),
        "si32" => Some((Shape::new(Lane::I32, w), false)),
        "si64" => Some((Shape::new(Lane::I64, w), false)),
        s if s.starts_with("m128") => Some((Shape::new(Lane::I8, w), false)),
        s if s.starts_with("ps") || s.starts_with("pd") || s.starts_with("si") || s == "epi128" => Some((Shape::new(Lane::I8, w), false)),
        _ => None,
    }) else {
        return Ok(None);
    };
    let l = sh.lane;
    let f = l.is_float();
    let lb = l.bits();
    let int = Shape::new(
        match l {
            Lane::F32 => Lane::I32,
            Lane::F64 => Lane::I64,
            l => l,
        },
        w,
    );
    let half = |m: &mut crate::ir::Recorder, a: Value, h: bool| m.simd(Shape::new(Lane::I8, w), VOp::Half(h), &[a]);
    // (a 128-bit vector as the low half of a 256-bit one, the high half a copy: for conversions that read the low half)
    let both = |m: &mut crate::ir::Recorder, a: Value| m.simd(Shape::new(Lane::I8, VBits::B256), VOp::Concat, &[a, a]);
    let r = match x.op {
        "loadu" | "load" | "lddqu" => m.load(Type::Vec(w), v[0], 0),
        // The intrinsic takes the high address first. The two halves
        // need not be adjacent, aligned or in increasing address order.
        "loadu2" => {
            let lo = m.load(Type::Vec(VBits::B128), v[1], 0);
            let hi = m.load(Type::Vec(VBits::B128), v[0], 0);
            m.simd(sh, VOp::Concat, &[lo, hi])
        }
        "storeu2" => {
            let lo = half(m, v[2], false);
            let hi = half(m, v[2], true);
            m.store(lo, v[1], 0);
            m.store(hi, v[0], 0);
            return Ok(None);
        }
        "storeu" | "store" => {
            m.store(v[1], v[0], 0);
            return Ok(None);
        }
        "setzero" => zero(m, w),
        "set1" => m.simd(sh, VOp::Splat, v),
        "set" | "setr" if x.suffix.starts_with("m128") => {
            let (lo, hi) = if x.op == "set" { (v[1], v[0]) } else { (v[0], v[1]) };
            m.simd(sh, VOp::Concat, &[lo, hi])
        }
        "set" | "setr" => {
            // (`set` takes the lanes from the highest down)
            let xs: Vec<Value> = if x.op == "set" { v.iter().rev().copied().collect() } else { v.to_vec() };
            let mut r = m.simd(sh, VOp::Splat, &xs[..1]);
            for (k, &a) in xs.iter().enumerate().skip(1) {
                r = m.simd(sh, VOp::Replace(k as u8), &[r, a]);
            }
            r
        }
        "sha1msg1" | "sha1msg2" | "sha1nexte" | "sha1rnds4" => sha1_emit(m, x.op, imm, v[0], v[1]),
        "sha256msg1" | "sha256msg2" | "sha256rnds2" => sha256_emit(m, x.op, v),
        "aesenc" | "aesenclast" | "aesdec" | "aesdeclast" | "aesimc" | "aeskeygenassist" => aes_emit(m, w, x.op, imm, v),
        "add" => m.simd(sh, VOp::Add, v),
        "sub" => m.simd(sh, VOp::Sub, v),
        // (pmuludq / pmuldq: the even 32-bit lanes (the low half of each 64-bit lane) widened and multiplied: they are
        // moved to the low half, and multiplied as the IR's ExtMul does)
        "mul" if l == Lane::I32 => {
            let n = sh.count();
            let sel: Vec<Option<(usize, u32)>> = (0..n).map(|i| if i < n / 2 { Some((0, 2 * i)) } else { None }).collect();
            let sel_b: Vec<Option<(usize, u32)>> = sel.iter().map(|e| e.map(|(_, x)| (1, x))).collect();
            let ws = [w, w];
            let ea = pick(m, w, v, &ws, 4, &sel);
            let eb = pick(m, w, v, &ws, 4, &sel_b);
            m.simd(Shape::new(Lane::I64, w), VOp::ExtMul(false, u), &[ea, eb])
        }
        "mul" | "mullo" if l != Lane::I8 => m.simd(sh, VOp::Mul, v),
        // (hadd: a0 + a1, a2 + a3, .., then b's pairs, within each 128-bit half; hadds / hsubs saturate)
        "hadd" | "hsub" | "hadds" | "hsubs" if matches!(l, Lane::I16 | Lane::I32 | Lane::F32 | Lane::F64) => {
            let es = l.bits() / 8;
            let half_n = 16 / es;
            let n = sh.count();
            let pair = |p: u32| -> Vec<Option<(usize, u32)>> {
                (0..n)
                    .map(|i| {
                        let (base, k) = (i / half_n * half_n, i % half_n);
                        if k < half_n / 2 { Some((0, base + 2 * k + p)) } else { Some((1, base + 2 * (k - half_n / 2) + p)) }
                    })
                    .collect()
            };
            let ws = [w, w];
            let ev = pick(m, w, v, &ws, es, &pair(0));
            let od = pick(m, w, v, &ws, es, &pair(1));
            let o = match x.op {
                "hadd" => VOp::Add,
                "hsub" => VOp::Sub,
                "hadds" if l == Lane::I16 => VOp::AddSat(false),
                "hsubs" if l == Lane::I16 => VOp::SubSat(false),
                _ => return Ok(None),
            };
            m.simd(sh, o, &[ev, od])
        }
        "div" if f => m.simd(sh, VOp::Div, v),
        "adds" => m.simd(sh, VOp::AddSat(u), v),
        "subs" => m.simd(sh, VOp::SubSat(u), v),
        "avg" => m.simd(sh, VOp::Avgr, v),
        // (minps: a < b ? a : b, the IR's pmin with the operands swapped; maxps: a > b ? a : b)
        "min" if f => m.simd(sh, VOp::Pmin, &[v[1], v[0]]),
        "max" if f => m.simd(sh, VOp::Pmax, &[v[1], v[0]]),
        "min" => m.simd(sh, VOp::Min(u), v),
        "max" => m.simd(sh, VOp::Max(u), v),
        "and" => m.simd(sh, VOp::And, v),
        "or" => m.simd(sh, VOp::Or, v),
        "xor" => m.simd(sh, VOp::Xor, v),
        "clmulepi64" => carryless_vector_multiply(m, w, v[0], v[1], imm),
        // (!a & b)
        "andnot" => m.simd(sh, VOp::AndNot, &[v[1], v[0]]),
        "sqrt" if f => m.simd(sh, VOp::Sqrt, v),
        "floor" if f => m.simd(sh, VOp::Floor, v),
        "ceil" if f => m.simd(sh, VOp::Ceil, v),
        // (an approximation, whose bits differ between CPUs: the quotient, within its error of 1.5 * 2^-12)
        "rcp" if x.suffix == "ps" => {
            let one = m.f32const(1.0);
            let ones = m.simd(sh, VOp::Splat, &[one]);
            m.simd(sh, VOp::Div, &[ones, v[0]])
        }
        "abs" if !f => m.simd(sh, VOp::Abs, v),
        "cmpeq" if f => m.simd(sh, VOp::Fcmp(FloatCC::Equal), v),
        "cmpneq" if f => m.simd(sh, VOp::Fcmp(FloatCC::NotEqual), v),
        "cmplt" if f => m.simd(sh, VOp::Fcmp(FloatCC::LessThan), v),
        "cmple" if f => m.simd(sh, VOp::Fcmp(FloatCC::LessThanOrEqual), v),
        "cmpgt" if f => m.simd(sh, VOp::Fcmp(FloatCC::GreaterThan), v),
        "cmpge" if f => m.simd(sh, VOp::Fcmp(FloatCC::GreaterThanOrEqual), v),
        "cmpeq" => m.simd(sh, VOp::Icmp(IntCC::Equal), v),
        "cmpgt" => m.simd(sh, VOp::Icmp(IntCC::SignedGreaterThan), v),
        "cmplt" => m.simd(sh, VOp::Icmp(IntCC::SignedLessThan), v),
        "cmp" if f => {
            // (the predicate's low 4 bits: signalling or quiet does not change the result)
            let c = |m: &mut crate::ir::Recorder, cc: FloatCC| m.simd(sh, VOp::Fcmp(cc), v);
            let not = |m: &mut crate::ir::Recorder, a: Value| m.simd(sh, VOp::Not, &[a]);
            match imm & 15 {
                0 => c(m, FloatCC::Equal),
                1 => c(m, FloatCC::LessThan),
                2 => c(m, FloatCC::LessThanOrEqual),
                3 => c(m, FloatCC::Unordered),
                4 => c(m, FloatCC::NotEqual),
                5 => {
                    let a = c(m, FloatCC::LessThan);
                    not(m, a)
                }
                6 => {
                    let a = c(m, FloatCC::LessThanOrEqual);
                    not(m, a)
                }
                7 => {
                    let a = c(m, FloatCC::Unordered);
                    not(m, a)
                }
                8 | 12 => {
                    // (equal or unordered; 12: its negation, ordered and not equal)
                    let (a, b) = (c(m, FloatCC::Equal), c(m, FloatCC::Unordered));
                    let r = m.simd(sh, VOp::Or, &[a, b]);
                    if imm & 15 == 12 { not(m, r) } else { r }
                }
                9 => {
                    let a = c(m, FloatCC::GreaterThanOrEqual);
                    not(m, a)
                }
                10 => {
                    let a = c(m, FloatCC::GreaterThan);
                    not(m, a)
                }
                11 => zero(m, w),
                13 => c(m, FloatCC::GreaterThanOrEqual),
                14 => c(m, FloatCC::GreaterThan),
                _ => {
                    let z = zero(m, w);
                    not(m, z)
                }
            }
        }
        "movemask" => m.simd(int, VOp::Bitmask, v),
        "testz" if f => {
            // (vtestps / vtestpd: the sign bits of a & b only)
            let a = m.simd(sh, VOp::And, v);
            let b = m.simd(int, VOp::Bitmask, &[a]);
            let z = m.icmp_imm(IntCC::Equal, b, 0);
            m.uextend(Type::I32, z)
        }
        "testz" => {
            let a = m.simd(sh, VOp::And, v);
            let t = m.simd(sh, VOp::AnyTrue, &[a]);
            let t = m.uextend(Type::I32, t);
            let one = m.iconst(Type::I32, 1);
            m.bxor(t, one)
        }
        "extract" => {
            if imm >= sh.count() {
                return err(SP, format!("lane {imm} is out of range (the vector has {} lanes)", sh.count()));
            }
            let e = m.simd(int, VOp::Extract(imm as u8), v);
            // (i8 / i16 lanes zero-extended to i32, as pextrb / pextrw)
            if lb < 32 { m.uextend(Type::I32, e) } else { e }
        }
        "insert" => m.simd(int, VOp::Replace(imm as u8), v),
        "cvtss" | "cvtsd" | "cvtsi128" | "cvtsi256" => m.simd(sh, VOp::Extract(0), v),
        "cvtsi32" | "cvtsi64" => {
            let lane = if x.op == "cvtsi32" { Lane::I32 } else { Lane::I64 };
            let z = zero(m, w);
            m.simd(Shape::new(lane, w), VOp::Replace(0), &[z, v[0]])
        }
        // (`_mm_slli_si128` is a byte shift: below)
        "slli" | "srli" | "srai" if !f && x.suffix.starts_with("epi") => {
            // (a shift by the lane width or more: 0, or every bit the sign)
            if imm >= lb && x.op != "srai" {
                zero(m, w)
            } else {
                let k = m.iconst(Type::I32, imm.min(lb - 1) as i64);
                let o = match x.op {
                    "slli" => VOp::Shl,
                    "srli" => VOp::Shr(true),
                    _ => VOp::Shr(false),
                };
                m.simd(sh, o, &[v[0], k])
            }
        }
        "blendv" => {
            // (b's lanes where the mask's top bit is set)
            let k = m.iconst(Type::I32, (lb - 1) as i64);
            let mask = m.simd(int, VOp::Shr(false), &[v[2], k]);
            m.simd(int, VOp::Bitselect, &[v[1], v[0], mask])
        }
        "fmadd" | "fmsub" | "fnmadd" | "fnmsub" if f => {
            let (mut a, b, mut c) = (v[0], v[1], v[2]);
            if x.op.starts_with("fn") {
                a = m.simd(sh, VOp::Neg, &[a]);
            }
            if x.op.ends_with("sub") {
                c = m.simd(sh, VOp::Neg, &[c]);
            }
            m.simd(sh, VOp::Fma, &[a, b, c])
        }
        "broadcast" => {
            let s = m.load(l.ty(), v[0], 0);
            m.simd(sh, VOp::Splat, &[s])
        }
        op if op.starts_with("cast") || op.starts_with("zext") => {
            let src = crate::simd_sig::x86_width(op).unwrap_or(x.bits);
            let dst = crate::simd_sig::x86_width(x.suffix).unwrap_or(x.bits);
            let mut value = v[0];
            let mut width = src;
            while width > dst {
                let shape = Shape::new(Lane::I8, VBits::from_bits(width as u32).unwrap());
                value = m.simd(shape, VOp::Half(false), &[value]);
                width /= 2;
            }
            // Zero-fill new lanes, including the unspecified lanes of widening casts.
            while width < dst {
                let zeros = zero(m, VBits::from_bits(width as u32).unwrap());
                width *= 2;
                let shape = Shape::new(Lane::I8, VBits::from_bits(width as u32).unwrap());
                value = m.simd(shape, VOp::Concat, &[value, zeros]);
            }
            value
        }
        "extractf128" | "extracti128" => half(m, v[0], imm & 1 == 1),
        "extracti32x4" => {
            let bank = half(m, v[0], imm & 2 != 0);
            m.simd(Shape::new(Lane::I32, VBits::B256), VOp::Half(imm & 1 != 0), &[bank])
        }
        "insertf128" | "inserti128" => {
            let s = Shape::new(Lane::I8, w);
            if imm & 1 == 1 {
                let lo = half(m, v[0], false);
                m.simd(s, VOp::Concat, &[lo, v[1]])
            } else {
                let hi = half(m, v[0], true);
                m.simd(s, VOp::Concat, &[v[1], hi])
            }
        }
        "cvtepi32" if x.suffix == "ps" => m.simd(sh, VOp::FcvtFromInt(false), v),
        "cvtepi32" | "cvtps" if x.suffix == "pd" => {
            let a = if w == VBits::B256 { both(m, v[0]) } else { v[0] };
            let o = if x.op == "cvtps" { VOp::Promote } else { VOp::FcvtFromInt(false) };
            m.simd(sh, o, &[a])
        }
        "cvtpd" if x.suffix == "ps" => {
            let d = m.simd(Shape::new(Lane::F32, w), VOp::Demote, v);
            if w == VBits::B256 { half(m, d, false) } else { d }
        }
        "cvttps" | "cvtps" if x.suffix == "epi32" => {
            // (x86: a NaN or a value out of range is 0x80000000; rounding is to the nearest for cvtps)
            let fs = Shape::new(Lane::F32, w);
            let a = if x.op == "cvtps" { m.simd(fs, VOp::Nearest, v) } else { v[0] };
            let r = m.simd(sh, VOp::FcvtToIntSat(false, false), &[a]);
            let nan = m.simd(fs, VOp::Fcmp(FloatCC::NotEqual), &[a, a]);
            let big = m.f32const(2147483648.0);
            let big = m.simd(fs, VOp::Splat, &[big]);
            let over = m.simd(fs, VOp::Fcmp(FloatCC::GreaterThanOrEqual), &[a, big]);
            let bad = m.simd(sh, VOp::Or, &[nan, over]);
            let k = m.iconst(Type::I32, i32::MIN as u32 as i64);
            let k = m.simd(sh, VOp::Splat, &[k]);
            m.simd(sh, VOp::Bitselect, &[k, r, bad])
        }
        "cvtepi8" | "cvtepu8" | "cvtepi16" | "cvtepu16" | "cvtepi32" | "cvtepu32" if !f => {
            // (only to lanes twice as wide: pmovsxbw, pmovzxwd, ..)
            let from: u32 = x.op[6..].parse().unwrap_or(0);
            if from * 2 != lb {
                return Ok(None);
            }
            let a = if w == VBits::B256 { both(m, v[0]) } else { v[0] };
            m.simd(sh, VOp::Extend(false, x.op.starts_with("cvtepu")), &[a])
        }
        "packs" | "packus" => {
            // (to lanes half as wide: epi16 -> i8, epi32 -> i16; on 256 bits within each 128-bit half)
            let nl = match l {
                Lane::I16 => Lane::I8,
                Lane::I32 => Lane::I16,
                _ => return Ok(None),
            };
            let o = VOp::Narrow(x.op == "packus");
            if w == VBits::B128 {
                m.simd(Shape::new(nl, w), o, v)
            } else {
                let (al, bl, ah, bh) = (half(m, v[0], false), half(m, v[1], false), half(m, v[0], true), half(m, v[1], true));
                let lo = m.simd(Shape::new(nl, VBits::B128), o, &[al, bl]);
                let hi = m.simd(Shape::new(nl, VBits::B128), o, &[ah, bh]);
                m.simd(Shape::new(nl, w), VOp::Concat, &[lo, hi])
            }
        }
        "madd" if l == Lane::I16 => m.simd(Shape::new(Lane::I32, w), VOp::Dot, v),
        "maskload" | "maskstore" => {
            // (lane by lane, without a branch: a lane the mask leaves out reads and writes a scratch slot instead of
            // memory, so an address past the end of an array is never touched)
            let li = int_lane(l);
            let n = sh.count();
            let es = li.bits() / 8;
            let scratch = m.create_stack_slot(8, 8);
            let dummy = m.stack_addr(scratch, 0);
            let mut r = zero(m, w);
            for i in 0..n {
                let mk = m.simd(Shape::new(li, w), VOp::Extract(i as u8), &[v[1]]);
                let on = m.icmp_imm(IntCC::SignedLessThan, mk, 0);
                let a = m.iadd_imm(v[0], (i * es) as i64);
                let a = m.select(on, a, dummy);
                if x.op == "maskload" {
                    let e = m.load(l.ty(), a, 0);
                    let z = zero_scalar(m, l);
                    let e = m.select(on, e, z);
                    r = m.simd(sh, VOp::Replace(i as u8), &[r, e]);
                } else {
                    let e = m.simd(sh, VOp::Extract(i as u8), &[v[2]]);
                    m.store(e, a, 0);
                }
            }
            if x.op == "maskstore" {
                return Ok(None);
            }
            r
        }
        "sll" | "srl" | "sra" if !f => {
            // (by the low 64 bits of the count: the lane width or more gives 0, or every bit the sign)
            let c = m.simd(Shape::I64X2, VOp::Extract(0), &[v[1]]);
            let over = m.icmp_imm(IntCC::UnsignedGreaterThanOrEqual, c, lb as i64);
            let k = m.ireduce(Type::I32, c);
            if x.op == "sra" {
                let top = m.iconst(Type::I32, (lb - 1) as i64);
                let k = m.select(over, top, k);
                m.simd(sh, VOp::Shr(false), &[v[0], k])
            } else {
                let o = if x.op == "sll" { VOp::Shl } else { VOp::Shr(true) };
                let r = m.simd(sh, o, &[v[0], k]);
                let z = zero(m, w);
                m.select(over, z, r)
            }
        }
        "sllv" | "srlv" | "srav" if matches!(l, Lane::I32 | Lane::I64) => {
            // (each lane by its own count, lane by lane: no vector instruction for it in the IR)
            let mut r = v[0];
            for i in 0..sh.count() {
                let a = m.simd(sh, VOp::Extract(i as u8), &[v[0]]);
                let c = m.simd(sh, VOp::Extract(i as u8), &[v[1]]);
                let over = m.icmp_imm(IntCC::UnsignedGreaterThanOrEqual, c, lb as i64);
                let e = match x.op {
                    "srav" => {
                        let top = m.iconst(l.ty(), (lb - 1) as i64);
                        let c = m.select(over, top, c);
                        m.sshr(a, c)
                    }
                    op => {
                        let s = if op == "sllv" { m.ishl(a, c) } else { m.ushr(a, c) };
                        let z = m.iconst(l.ty(), 0);
                        m.select(over, z, s)
                    }
                };
                r = m.simd(sh, VOp::Replace(i as u8), &[r, e]);
            }
            r
        }
        "mulhi" if l == Lane::I16 => {
            // (the high 16 bits of each 32-bit product: products of the low and high halves, their odd 16-bit parts)
            let s32 = Shape::new(Lane::I32, w);
            let lo = m.simd(s32, VOp::ExtMul(false, u), v);
            let hi = m.simd(s32, VOp::ExtMul(true, u), v);
            let n = sh.count();
            let sel: Vec<Option<(usize, u32)>> = (0..n).map(|i| if i < n / 2 { Some((0, 2 * i + 1)) } else { Some((1, 2 * (i - n / 2) + 1)) }).collect();
            pick(m, w, &[lo, hi], &[w, w], 2, &sel)
        }
        "mulhrs" if l == Lane::I16 => {
            // (pmulhrsw: q15mulr, but -32768 * -32768 wraps to -32768 where q15mulr_sat saturates)
            let r = m.simd(sh, VOp::Q15MulrSat, v);
            let k = m.iconst(Type::I16, 0x8000);
            let k = m.simd(sh, VOp::Splat, &[k]);
            let ea = m.simd(sh, VOp::Icmp(IntCC::Equal), &[v[0], k]);
            let eb = m.simd(sh, VOp::Icmp(IntCC::Equal), &[v[1], k]);
            let both = m.simd(sh, VOp::And, &[ea, eb]);
            m.simd(sh, VOp::Bitselect, &[k, r, both])
        }
        "sad" if x.suffix == "epu8" => {
            // (psadbw: |a - b| of each byte, summed over each 64-bit lane)
            let mx = m.simd(sh, VOp::Max(true), v);
            let mn = m.simd(sh, VOp::Min(true), v);
            let d = m.simd(sh, VOp::Sub, &[mx, mn]);
            let d = m.simd(Shape::new(Lane::I16, w), VOp::ExtAddPairwise(true), &[d]);
            let d = m.simd(Shape::new(Lane::I32, w), VOp::ExtAddPairwise(true), &[d]);
            m.simd(Shape::new(Lane::I64, w), VOp::ExtAddPairwise(true), &[d])
        }
        "maddubs" if x.suffix == "epi16" => {
            // (pmaddubsw: a's bytes unsigned times b's signed, adjacent pairs summed with signed saturation)
            let s8 = Shape::new(Lane::I16, w);
            let mut prods = vec![];
            for h in [false, true] {
                let a = m.simd(s8, VOp::Extend(h, true), &[v[0]]);
                let b = m.simd(s8, VOp::Extend(h, false), &[v[1]]);
                let p = m.simd(s8, VOp::Mul, &[a, b]);
                prods.push(m.simd(Shape::new(Lane::I32, w), VOp::ExtAddPairwise(false), &[p]));
            }
            m.simd(s8, VOp::Narrow(false), &prods)
        }
        "dp" if f => {
            // (dpps / dppd within each 128-bit half: the products imm's high bits select, summed in Intel's order
            // ((t3 + t2) + (t1 + t0); t1 + t0), into the lanes imm's low bits select, 0 elsewhere)
            let es = l.bits() / 8;
            let per = 16 / es;
            let n = sh.count();
            let mask = |m: &mut crate::ir::Recorder, f: &dyn Fn(u32) -> bool| -> Value {
                let li = int_lane(l);
                let one = m.iconst(li.ty(), -1);
                let mut r = zero(m, w);
                for i in 0..n {
                    if f(i % per) {
                        r = m.simd(Shape::new(li, w), VOp::Replace(i as u8), &[r, one]);
                    }
                }
                r
            };
            let lanes = |f: &dyn Fn(u32) -> u32| -> Vec<Option<(usize, u32)>> { (0..n).map(|i| Some((0, i / per * per + f(i % per)))).collect() };
            let t = m.simd(sh, VOp::Mul, v);
            let pm = mask(m, &|j| (imm >> (4 + j)) & 1 == 1);
            let t = m.simd(sh, VOp::And, &[t, pm]);
            let sum = if per == 4 {
                let x1 = pick(m, w, &[t], &[w], es, &lanes(&|k| [3, 1, 3, 1][k as usize]));
                let y1 = pick(m, w, &[t], &[w], es, &lanes(&|k| [2, 0, 2, 0][k as usize]));
                let s1 = m.simd(sh, VOp::Add, &[x1, y1]);
                let s2 = pick(m, w, &[s1], &[w], es, &lanes(&|_| 1));
                m.simd(sh, VOp::Add, &[s1, s2])
            } else {
                let x1 = pick(m, w, &[t], &[w], es, &lanes(&|_| 1));
                m.simd(sh, VOp::Add, &[x1, t])
            };
            let b = pick(m, w, &[sum], &[w], es, &lanes(&|_| 0));
            let dm = mask(m, &|j| (imm >> j) & 1 == 1);
            m.simd(sh, VOp::And, &[b, dm])
        }
        // (pshufb: a byte's index is its low 4 bits, or 0 when its top bit is set; within each 128-bit half)
        "shuffle" if x.suffix == "epi8" => {
            let k = m.iconst(Type::I8, 0x8F);
            let k = m.simd(Shape::new(Lane::I8, w), VOp::Splat, &[k]);
            let idx = m.simd(Shape::new(Lane::I8, w), VOp::And, &[v[1], k]);
            per_half(m, w, &[v[0], idx], |m, h| m.simd(Shape::I8X16, VOp::Swizzle, h))
        }
        // (vpermilps / vpermilpd by a vector: within each 128-bit half)
        "permutevar" if f => {
            let idx = lane_bytes(m, w, l, v[1], if l == Lane::F32 { 3 } else { 2 }, 0);
            per_half(m, w, &[v[0], idx], |m, h| m.simd(Shape::I8X16, VOp::Swizzle, h))
        }
        // (vpermd / vpermps: any of the 8 lanes)
        "permutevar8x32" if w == VBits::B256 => {
            let idx = lane_bytes(m, w, Lane::I32, v[1], 7, 0);
            let (alo, ahi) = (half(m, v[0], false), half(m, v[0], true));
            let k16 = m.iconst(Type::I8, 16);
            let k16 = m.simd(Shape::I8X16, VOp::Splat, &[k16]);
            let mut hs = vec![];
            for h in [false, true] {
                // (indices 0..15 from the low half, 16..31 from the high one: swizzle gives 0 past 15)
                let i = half(m, idx, h);
                let lo = m.simd(Shape::I8X16, VOp::Swizzle, &[alo, i]);
                let i2 = m.simd(Shape::I8X16, VOp::Sub, &[i, k16]);
                let hi = m.simd(Shape::I8X16, VOp::Swizzle, &[ahi, i2]);
                hs.push(m.simd(Shape::I8X16, VOp::Or, &[lo, hi]));
            }
            m.simd(Shape::new(Lane::I8, w), VOp::Concat, &hs)
        }
        op => {
            let Some((es, sel)) = shuffle_table(op, x.suffix, x.bits, imm) else { return Ok(None) };
            let widths: Vec<VBits> = (0..v.len()).map(|k| VBits::from_bits(crate::simd_sig::x86_arg_width(x, k) as u32).unwrap()).collect();
            pick(m, w, v, &widths, es, &sel)
        }
    };
    Ok(Some(r))
}

/// SHA-1's words are ordered from the highest lane to the lowest.
fn sha1_emit(m: &mut crate::ir::Recorder, op: &str, imm: u32, a: Value, b: Value) -> Value {
    let shape = Shape::new(Lane::I32, VBits::B128);
    let lane = |m: &mut crate::ir::Recorder, v, index| m.simd(shape, VOp::Extract(index), &[v]);
    let b3 = lane(m, b, 3);
    let a3 = lane(m, a, 3);
    if op == "sha1nexte" {
        let shift = m.iconst(Type::I32, 30);
        let e = m.rotl(a3, shift);
        let sum = m.iadd(e, b3);
        return m.simd(shape, VOp::Replace(3), &[b, sum]);
    }
    let a2 = lane(m, a, 2);
    let a1 = lane(m, a, 1);
    let a0 = lane(m, a, 0);
    let words = match op {
        "sha1msg1" => {
            let b2 = lane(m, b, 2);
            [m.bxor(a0, b2), m.bxor(a1, b3), m.bxor(a2, a0), m.bxor(a3, a1)]
        }
        "sha1msg2" => {
            let shift = m.iconst(Type::I32, 1);
            let b2 = lane(m, b, 2);
            let b1 = lane(m, b, 1);
            let b0 = lane(m, b, 0);
            let mut words = [a0, a1, a2, a3];
            for (index, previous) in [(3, b2), (2, b1), (1, b0)] {
                let mixed = m.bxor(words[index], previous);
                words[index] = m.rotl(mixed, shift);
            }
            let mixed = m.bxor(words[0], words[3]);
            words[0] = m.rotl(mixed, shift);
            words
        }
        "sha1rnds4" => {
            let [mut a, mut b_state, mut c, mut d] = [a3, a2, a1, a0];
            let mut e = m.iconst(Type::I32, 0);
            let constant = m.iconst(Type::I32, [0x5a82_7999, 0x6ed9_eba1, 0x8f1b_bcdc, 0xca62_c1d6][imm as usize]);
            let shift_a = m.iconst(Type::I32, 5);
            let shift_b = m.iconst(Type::I32, 30);
            for index in (0..4).rev() {
                let round = match imm {
                    0 => {
                        let mask = m.bxor(c, d);
                        let selected = m.band(b_state, mask);
                        m.bxor(d, selected)
                    }
                    2 => {
                        let common = m.band(b_state, c);
                        let either = m.bor(b_state, c);
                        let with_d = m.band(d, either);
                        m.bor(common, with_d)
                    }
                    _ => {
                        let pair = m.bxor(b_state, c);
                        m.bxor(pair, d)
                    }
                };
                let word = lane(m, b, index);
                let rotated = m.rotl(a, shift_a);
                let sum = m.iadd(rotated, round);
                let sum = m.iadd(sum, e);
                let sum = m.iadd(sum, word);
                e = d;
                d = c;
                c = m.rotl(b_state, shift_b);
                b_state = a;
                a = m.iadd(sum, constant);
            }
            [d, c, b_state, a]
        }
        _ => unreachable!(),
    };
    let mut result = m.simd(shape, VOp::Splat, &words[..1]);
    for (index, word) in words.into_iter().enumerate().skip(1) {
        result = m.simd(shape, VOp::Replace(index as u8), &[result, word]);
    }
    result
}

/// AES's S-box (`inverse`: its inverse): the multiplicative inverse in GF(2^8) (x^8 + x^4 + x^3 + x + 1), then the
/// affine map
fn aes_sbox(inverse: bool) -> [u8; 256] {
    let mul = |mut a: u8, mut b: u8| {
        let mut p = 0u8;
        while b != 0 {
            if b & 1 != 0 {
                p ^= a;
            }
            a = (a << 1) ^ if a & 0x80 != 0 { 0x1b } else { 0 };
            b >>= 1;
        }
        p
    };
    let mut table = [0u8; 256];
    for x in 0..=255u8 {
        // (x^254 = x^-1, and 0 for 0)
        let mut inv = 1u8;
        for _ in 0..254 {
            inv = mul(inv, x);
        }
        let s = inv ^ inv.rotate_left(1) ^ inv.rotate_left(2) ^ inv.rotate_left(3) ^ inv.rotate_left(4) ^ 0x63;
        if inverse {
            table[s as usize] = x;
        } else {
            table[x as usize] = s;
        }
    }
    table
}

/// AES-NI (`aesenc`, `aesenclast`, `aesdec`, `aesdeclast`, `aesimc`, `aeskeygenassist`; VAES's 256- and 512-bit forms
/// on each 128-bit part) in byte-lane instructions, as Intel defines them. The state's bytes are column-major (byte
/// `4c + r` is row r of column c). SubBytes is 16 swizzles of the table's 16-byte rows, each by the bytes less the
/// row's start (a byte outside the row gives an index of 16 or more, which swizzles to 0); ShiftRows a byte shuffle;
/// MixColumns `xtime(a ^ r1) ^ r1 ^ r2 ^ r3`, rk the column rotated by k rows; InvMixColumns MixColumns after
/// `a ^= xtime(xtime(a ^ r2))`
fn aes_emit(m: &mut crate::ir::Recorder, w: VBits, op: &str, imm: u32, v: &[Value]) -> Value {
    if let Some(half_width) = w.half().filter(|_| w != VBits::B128) {
        let s = Shape::new(Lane::I8, w);
        let mut parts = Vec::with_capacity(2);
        for high in [false, true] {
            let operands: Vec<Value> = v.iter().map(|&x| m.simd(s, VOp::Half(high), &[x])).collect();
            parts.push(aes_emit(m, half_width, op, imm, &operands));
        }
        return m.simd(s, VOp::Concat, &parts);
    }
    let bytes = Shape::I8X16;
    let shuffle = |m: &mut crate::ir::Recorder, a: Value, picks: [u8; 16]| m.simd(bytes, VOp::Shuffle(u128::from_le_bytes(picks)), &[a, a]);
    let sub_bytes = |m: &mut crate::ir::Recorder, a: Value, inverse: bool| {
        let table = aes_sbox(inverse);
        let mut r = None;
        for row in 0..16 {
            let entries = m.vconst(u128::from_le_bytes(table[16 * row..16 * row + 16].try_into().unwrap()));
            let index = if row == 0 {
                a
            } else {
                let start = m.vconst(u128::from_le_bytes([16 * row as u8; 16]));
                m.simd(bytes, VOp::Sub, &[a, start])
            };
            let picked = m.simd(bytes, VOp::Swizzle, &[entries, index]);
            r = Some(match r {
                Some(r) => m.simd(bytes, VOp::Or, &[r, picked]),
                None => picked,
            });
        }
        r.unwrap()
    };
    let rows = |k: usize| -> [u8; 16] { std::array::from_fn(|i| (i / 4 * 4 + (i % 4 + k) % 4) as u8) };
    // (2 * b in GF(2^8): b + b, and 0x1b where the top bit was set)
    let xtime = |m: &mut crate::ir::Recorder, a: Value| {
        let zero = m.vconst(0);
        let top = m.simd(bytes, VOp::Icmp(IntCC::SignedLessThan), &[a, zero]);
        let poly = m.vconst(u128::from_le_bytes([0x1b; 16]));
        let reduce = m.simd(bytes, VOp::And, &[top, poly]);
        let doubled = m.simd(bytes, VOp::Add, &[a, a]);
        m.simd(bytes, VOp::Xor, &[doubled, reduce])
    };
    let mix_columns = |m: &mut crate::ir::Recorder, a: Value| {
        let [r1, r2, r3] = [1, 2, 3].map(|k| shuffle(m, a, rows(k)));
        let pair = m.simd(bytes, VOp::Xor, &[a, r1]);
        let twice = xtime(m, pair);
        let rest = m.simd(bytes, VOp::Xor, &[r1, r2]);
        let rest = m.simd(bytes, VOp::Xor, &[rest, r3]);
        m.simd(bytes, VOp::Xor, &[twice, rest])
    };
    let inv_mix_columns = |m: &mut crate::ir::Recorder, a: Value| {
        let r2 = shuffle(m, a, rows(2));
        let pair = m.simd(bytes, VOp::Xor, &[a, r2]);
        let twice = xtime(m, pair);
        let four = xtime(m, twice);
        let a = m.simd(bytes, VOp::Xor, &[a, four]);
        mix_columns(m, a)
    };
    // (ShiftRows: row r of column c from column c + r; InvShiftRows from column c - r)
    let shift_rows = |inverse: bool| -> [u8; 16] {
        std::array::from_fn(|i| {
            let (c, r) = (i / 4, i % 4);
            let from = if inverse { (c + 4 - r) % 4 } else { (c + r) % 4 };
            (4 * from + r) as u8
        })
    };
    match op {
        "aesimc" => inv_mix_columns(m, v[0]),
        "aeskeygenassist" => {
            // ([SubWord(X1), RotWord(SubWord(X1)) ^ RCON, SubWord(X3), RotWord(SubWord(X3)) ^ RCON], X1 and X3 a's
            // 32-bit lanes 1 and 3, RotWord a rotation right by 8 bits)
            let s = sub_bytes(m, v[0], false);
            let picked = shuffle(m, s, [4, 5, 6, 7, 5, 6, 7, 4, 12, 13, 14, 15, 13, 14, 15, 12]);
            let rcon = m.vconst(((imm & 0xff) as u128) << 32 | ((imm & 0xff) as u128) << 96);
            m.simd(bytes, VOp::Xor, &[picked, rcon])
        }
        _ => {
            let decrypt = op.starts_with("aesdec");
            let shifted = shuffle(m, v[0], shift_rows(decrypt));
            let substituted = sub_bytes(m, shifted, decrypt);
            let mixed = match op {
                "aesenc" => mix_columns(m, substituted),
                "aesdec" => inv_mix_columns(m, substituted),
                _ => substituted,
            };
            m.simd(bytes, VOp::Xor, &[mixed, v[1]])
        }
    }
}

/// Emit the three SHA-256 operations in 32-bit lanes, with wrapping addition.
fn sha256_emit(m: &mut crate::ir::Recorder, op: &str, vectors: &[Value]) -> Value {
    let shape = Shape::new(Lane::I32, VBits::B128);
    let lane = |m: &mut crate::ir::Recorder, v, index| m.simd(shape, VOp::Extract(index), &[v]);
    let sigma = |m: &mut crate::ir::Recorder, word, [a, b, c]: [i64; 3], shift_last| {
        let a = m.iconst(Type::I32, a);
        let b = m.iconst(Type::I32, b);
        let c = m.iconst(Type::I32, c);
        let first = m.rotr(word, a);
        let second = m.rotr(word, b);
        let third = if shift_last { m.ushr(word, c) } else { m.rotr(word, c) };
        let pair = m.bxor(first, second);
        m.bxor(pair, third)
    };
    let [a0, a1, a2, a3] = [0, 1, 2, 3].map(|index| lane(m, vectors[0], index));
    let words = match op {
        "sha256msg1" => {
            let b0 = lane(m, vectors[1], 0);
            let words = [a0, a1, a2, a3];
            let next = [a1, a2, a3, b0];
            [0, 1, 2, 3].map(|i| {
                let term = sigma(m, next[i], [7, 18, 3], true);
                m.iadd(words[i], term)
            })
        }
        "sha256msg2" => {
            let b2 = lane(m, vectors[1], 2);
            let b3 = lane(m, vectors[1], 3);
            let term0 = sigma(m, b2, [17, 19, 10], true);
            let term1 = sigma(m, b3, [17, 19, 10], true);
            let w0 = m.iadd(a0, term0);
            let w1 = m.iadd(a1, term1);
            let term2 = sigma(m, w0, [17, 19, 10], true);
            let term3 = sigma(m, w1, [17, 19, 10], true);
            [w0, w1, m.iadd(a2, term2), m.iadd(a3, term3)]
        }
        "sha256rnds2" => {
            // The input registers hold CDGH and ABEF, with the first letter in the high lane.
            let [mut h, mut g, mut d, mut c] = [a0, a1, a2, a3];
            let [mut f, mut e, mut b, mut a] = [0, 1, 2, 3].map(|index| lane(m, vectors[1], index));
            for index in 0..2 {
                let word = lane(m, vectors[2], index);
                let difference = m.bxor(f, g);
                let selected = m.band(e, difference);
                let choose = m.bxor(g, selected);
                let e_term = sigma(m, e, [6, 11, 25], false);
                let sum = m.iadd(h, word);
                let sum = m.iadd(sum, choose);
                let first = m.iadd(sum, e_term);
                let common = m.band(a, b);
                let either = m.bor(a, b);
                let with_c = m.band(either, c);
                let majority = m.bor(common, with_c);
                let a_term = sigma(m, a, [2, 13, 22], false);
                let second = m.iadd(majority, a_term);
                let next_a = m.iadd(first, second);
                let next_e = m.iadd(first, d);
                h = g;
                g = f;
                f = e;
                e = next_e;
                d = c;
                c = b;
                b = a;
                a = next_a;
            }
            [f, e, b, a]
        }
        _ => unreachable!(),
    };
    let mut result = m.simd(shape, VOp::Splat, &words[..1]);
    for (index, word) in words.into_iter().enumerate().skip(1) {
        result = m.simd(shape, VOp::Replace(index as u8), &[result, word]);
    }
    result
}

/// Each 128-bit group contributes an independent 64-by-64-bit polynomial product.
fn carryless_vector_multiply(m: &mut crate::ir::Recorder, width: VBits, a: Value, b: Value, imm: u32) -> Value {
    let lanes = Shape::new(Lane::I64, width);
    let mut result = zero(m, width);
    for pair in 0..(width.bits() / 128) as u8 {
        let low = 2 * pair;
        let x = m.simd(lanes, VOp::Extract(low + (imm & 1) as u8), &[a]);
        let y = m.simd(lanes, VOp::Extract(low + ((imm >> 4) & 1) as u8), &[b]);
        let (lo, hi) = carryless_product(m, x, y);
        result = m.simd(lanes, VOp::Replace(low), &[result, lo]);
        result = m.simd(lanes, VOp::Replace(low + 1), &[result, hi]);
    }
    result
}

/// Multiply over GF(2) with a fixed number of iterations. XOR accumulates the selected partial products.
fn carryless_product(m: &mut crate::ir::Recorder, a: Value, b: Value) -> (Value, Value) {
    let loop_block = m.create_block();
    let done_block = m.create_block();
    let zero = m.iconst(Type::I64, 0);
    let one = m.iconst(Type::I64, 1);
    let top_bit = m.iconst(Type::I64, 63);
    let [lo, hi, shifted_lo, shifted_hi, bits, counter] =
        std::array::from_fn(|_| m.append_block_param(loop_block, Type::I64));
    let result_lo = m.append_block_param(done_block, Type::I64);
    let result_hi = m.append_block_param(done_block, Type::I64);
    m.jump(loop_block, &[zero, zero, a, zero, b, zero]);
    m.switch_to_block(loop_block);

    let bit = m.band(bits, one);
    let mask = m.ineg(bit);
    let selected_lo = m.band(shifted_lo, mask);
    let selected_hi = m.band(shifted_hi, mask);
    let lo = m.bxor(lo, selected_lo);
    let hi = m.bxor(hi, selected_hi);
    let carry = m.ushr(shifted_lo, top_bit);
    let shifted_lo = m.ishl(shifted_lo, one);
    let shifted_hi = m.ishl(shifted_hi, one);
    let shifted_hi = m.bor(shifted_hi, carry);
    let bits = m.ushr(bits, one);
    let counter = m.iadd_imm(counter, 1);
    let done = m.icmp_imm(IntCC::Equal, counter, 64);
    m.brif(done, done_block, &[lo, hi], loop_block, &[lo, hi, shifted_lo, shifted_hi, bits, counter]);
    m.switch_to_block(done_block);
    (result_lo, result_hi)
}

/// Applies f to each 128-bit half of the operands (all of width w) and joins the results
fn per_half(m: &mut crate::ir::Recorder, w: VBits, v: &[Value], f: impl Fn(&mut crate::ir::Recorder, &[Value]) -> Value) -> Value {
    if w == VBits::B128 {
        return f(m, v);
    }
    let mut hs = vec![];
    for h in [false, true] {
        let xs: Vec<Value> = v.iter().map(|&a| m.simd(Shape::new(Lane::I8, w), VOp::Half(h), &[a])).collect();
        hs.push(f(m, &xs));
    }
    m.simd(Shape::new(Lane::I8, w), VOp::Concat, &hs)
}

/// Byte indices for a swizzle from lane indices in `idx` (lanes of l): each lane's index (`& mask`, then `>> shift`
/// first) times the lane's bytes, plus 0, 1, .. in its bytes
fn lane_bytes(m: &mut crate::ir::Recorder, w: VBits, l: Lane, idx: Value, mask: i64, shift: u32) -> Value {
    let li = match l {
        Lane::F32 => Lane::I32,
        Lane::F64 => Lane::I64,
        l => l,
    };
    let s = Shape::new(li, w);
    let es = li.bits() / 8;
    let splat = |m: &mut crate::ir::Recorder, x: i64| {
        let k = m.iconst(li.ty(), x);
        m.simd(s, VOp::Splat, &[k])
    };
    let mut k = idx;
    // (vpermilpd's index is bit 1 of each 64-bit lane)
    let (mask, shift) = if li == Lane::I64 { (1, 1) } else { (mask, shift) };
    if shift > 0 {
        let a = m.iconst(Type::I32, shift as i64);
        k = m.simd(s, VOp::Shr(true), &[k, a]);
    }
    let mk = splat(m, mask);
    k = m.simd(s, VOp::And, &[k, mk]);
    let a = m.iconst(Type::I32, es.trailing_zeros() as i64);
    k = m.simd(s, VOp::Shl, &[k, a]);
    // (the byte index into each byte of the lane, then + 0, 1, ..)
    let (rep, offs): (i64, i64) = if es == 4 { (0x0101_0101, 0x0302_0100) } else { (0x0101_0101_0101_0101, 0x0706_0504_0302_0100) };
    let r = splat(m, rep);
    k = m.simd(s, VOp::Mul, &[k, r]);
    let o = splat(m, offs);
    m.simd(Shape::new(Lane::I8, w), VOp::Add, &[k, o])
}

/// An immediate shuffle as elements picked from the operands: (element bytes, for each result element its
/// (operand, element) or None for 0). Intel's definitions; the 256-bit forms of most work within each 128-bit half
fn shuffle_table(op: &str, suffix: &str, bits: u16, imm: u32) -> Option<(u32, Vec<Option<(usize, u32)>>)> {
    let es: u32 = match suffix {
        "ps" | "epi32" => 4,
        "pd" | "epi64" => 8,
        "epi16" => 2,
        "epi8" | "si128" | "si256" | "epi128" => 1,
        _ => return None,
    };
    // (a register broadcast's suffix names the result; its source is 128 bits)
    let n = bits as u32 / 8 / es;
    let m = 16 / es;
    let a = |e: u32| Some((0usize, e));
    let b = |e: u32| Some((1usize, e));
    let f2 = |k: u32| (imm >> (2 * k)) & 3;
    let mut out = vec![];
    for i in 0..n {
        let (base, k) = (i / m * m, i % m);
        out.push(match op {
            "shuffle" if es == 4 && suffix == "ps" => {
                if k < 2 { a(base + f2(k)) } else { b(base + f2(k)) }
            }
            "shuffle" if es == 8 => {
                let sel = (imm >> i) & 1;
                if k == 0 { a(base + sel) } else { b(base + sel) }
            }
            "shuffle" | "permute" if es == 4 => a(base + f2(k)),
            "permute" if es == 8 => a(base + ((imm >> i) & 1)),
            "shufflelo" if es == 2 => {
                if k < 4 { a(base + f2(k)) } else { a(base + k) }
            }
            "shufflehi" if es == 2 => {
                if k >= 4 { a(base + 4 + f2(k - 4)) } else { a(base + k) }
            }
            "unpacklo" | "unpackhi" => {
                let off = if op == "unpackhi" { m / 2 } else { 0 };
                if k % 2 == 0 { a(base + off + k / 2) } else { b(base + off + k / 2) }
            }
            "movehl" if bits == 128 => [b(2), b(3), a(2), a(3)][k as usize],
            "movelh" if bits == 128 => [a(0), a(1), b(0), b(1)][k as usize],
            "alignr" if es == 1 => {
                // (b's bytes, then a's, shifted down by imm)
                let j = k + imm;
                if j < 16 {
                    b(base + j)
                } else if j < 32 {
                    a(base + j - 16)
                } else {
                    None
                }
            }
            "blend" => {
                // (blend_epi16's 8 bits are each 128-bit half's)
                let bit = if es == 2 { k } else { i };
                if (imm >> bit) & 1 == 1 { b(i) } else { a(i) }
            }
            "slli" | "bslli" if es == 1 => {
                if k >= imm { a(base + k - imm) } else { None }
            }
            "srli" | "bsrli" if es == 1 => {
                if k + imm < 16 { a(base + k + imm) } else { None }
            }
            "moveldup" if es == 4 => a(base + (k & !1)),
            "movehdup" if es == 4 => a(base + (k | 1)),
            "movedup" if es == 8 => a(base),
            "permute2f128" | "permute2x128" if bits == 256 => {
                // (each result half: one of a's or b's halves, or 0)
                let c = (imm >> (4 * (i / m))) & 15;
                if c & 8 != 0 {
                    None
                } else {
                    Some(((c as usize & 3) / 2, (c & 1) * m + k))
                }
            }
            "permute4x64" if es == 8 && bits == 256 => a(f2(i)),
            "broadcastsi128" => a(i % 16),
            op if op.starts_with("broadcast") => a(0),
            _ => return None,
        });
    }
    Some((es, out))
}

/// The elements `sel` picked from the operands (`es` bytes each; operand k of width ws[k]), as a vector of width w:
/// one 128-bit byte shuffle per 128-bit half of the result, from the halves of the operands it reads
fn pick(m: &mut crate::ir::Recorder, w: VBits, v: &[Value], ws: &[VBits], es: u32, sel: &[Option<(usize, u32)>]) -> Value {
    // (the operands' 128-bit halves, in order)
    let mut halves: Vec<Value> = vec![];
    let mut first: Vec<usize> = vec![];
    for (k, &a) in v.iter().enumerate() {
        first.push(halves.len());
        if ws[k] == VBits::B128 {
            halves.push(a);
        } else {
            for h in [false, true] {
                halves.push(m.simd(Shape::new(Lane::I8, ws[k]), VOp::Half(h), &[a]));
            }
        }
    }
    let bytes: Vec<Option<(usize, u32)>> = sel
        .iter()
        .flat_map(|e| (0..es).map(move |j| e.map(|(k, el)| (k, el * es + j))))
        .map(|e| e.map(|(k, byte)| (first[k] + (byte / 16) as usize, byte % 16)))
        .collect();
    let mut parts = vec![];
    for c in bytes.chunks(16) {
        parts.push(pick128(m, &halves, c));
    }
    if parts.len() == 1 { parts[0] } else { m.simd(Shape::new(Lane::I8, w), VOp::Concat, &parts) }
}

/// 16 bytes from 128-bit vectors (half, byte), or 0: byte shuffles of two vectors at a time
fn pick128(m: &mut crate::ir::Recorder, halves: &[Value], c: &[Option<(usize, u32)>]) -> Value {
    let mut srcs: Vec<Option<usize>> = vec![];
    for e in c {
        let s = e.map(|(h, _)| h);
        if !srcs.contains(&s) {
            srcs.push(s);
        }
    }
    let zero = if srcs.contains(&None) { Some(m.vconst(0)) } else { None };
    let val = |s: Option<usize>| match s {
        Some(h) => halves[h],
        None => zero.unwrap(),
    };
    let byte = |e: &Option<(usize, u32)>| e.map(|(_, b)| b).unwrap_or(0);
    let src_of = |e: &Option<(usize, u32)>| e.map(|(h, _)| h);
    let mask = |f: &dyn Fn(usize) -> u32| -> u128 { (0..16).fold(0u128, |acc, i| acc | ((f(i) as u128) << (8 * i))) };
    if srcs.len() == 1 {
        let x = val(srcs[0]);
        let mk = mask(&|i| byte(&c[i]));
        return m.simd(Shape::I8X16, VOp::Shuffle(mk), &[x, x]);
    }
    // (the first two sources, then one more at a time: the bytes decided so far stay in place)
    let (s0, s1) = (srcs[0], srcs[1]);
    let mk = mask(&|i| if src_of(&c[i]) == s1 { 16 + byte(&c[i]) } else if src_of(&c[i]) == s0 { byte(&c[i]) } else { i as u32 });
    let (x0, x1) = (val(s0), val(s1));
    let mut acc = m.simd(Shape::I8X16, VOp::Shuffle(mk), &[x0, x1]);
    for &s in &srcs[2..] {
        let mk = mask(&|i| if src_of(&c[i]) == s { 16 + byte(&c[i]) } else { i as u32 });
        let x = val(s);
        acc = m.simd(Shape::I8X16, VOp::Shuffle(mk), &[acc, x]);
    }
    acc
}

fn int_lane(l: Lane) -> Lane {
    match l {
        Lane::F32 => Lane::I32,
        Lane::F64 => Lane::I64,
        l => l,
    }
}

/// a scalar 0 of a lane type
fn zero_scalar(m: &mut crate::ir::Recorder, l: Lane) -> Value {
    match l {
        Lane::F32 => m.f32const(0.0),
        Lane::F64 => m.f64const(0.0),
        l => m.iconst(l.ty(), 0),
    }
}

/// A gather, lane by lane: element i from p + index_i * scale (the index sign-extended). With a mask: only the
/// lanes whose mask's top bit is set, the others src's; a lane left out reads a scratch slot, not memory
fn gather(m: &mut crate::ir::Recorder, g: crate::simd_sig::Gather, scale: u32, v: &[Value]) -> Value {
    let el = if g.elem64 { Lane::I64 } else { Lane::I32 };
    let il = if g.idx64 { Lane::I64 } else { Lane::I32 };
    let rw = VBits::from_bits(g.res_bits as u32).unwrap();
    let iw = VBits::from_bits(g.idx_bits as u32).unwrap();
    let (src, p, idx, mask) = if g.mask { (Some(v[0]), v[1], v[2], Some(v[3])) } else { (None, v[0], v[1], None) };
    let rs = Shape::new(el, rw);
    let mut r = match src {
        Some(s) => s,
        None => zero(m, rw),
    };
    let dummy = mask.map(|_| {
        let s = m.create_stack_slot(8, 8);
        m.stack_addr(s, 0)
    });
    for i in 0..g.n {
        let k = m.simd(Shape::new(il, iw), VOp::Extract(i as u8), &[idx]);
        let k = if g.idx64 { k } else { m.sextend(Type::I64, k) };
        let s = m.iconst(Type::I64, scale as i64);
        let off = m.imul(k, s);
        let mut a = m.iadd(p, off);
        let mut on = None;
        if let (Some(mk), Some(d)) = (mask, dummy) {
            let e = m.simd(rs, VOp::Extract(i as u8), &[mk]);
            let c = m.icmp_imm(IntCC::SignedLessThan, e, 0);
            a = m.select(c, a, d);
            on = Some(c);
        }
        // (a scale below the element's size makes an address that need not be aligned to it: read it byte by byte)
        let e = if scale < el.bits() / 8 { load_bytes(m, el.ty(), a) } else { m.load(el.ty(), a, 0) };
        let e = match on {
            Some(c) => {
                let old = m.simd(rs, VOp::Extract(i as u8), &[r]);
                m.select(c, e, old)
            }
            None => e,
        };
        r = m.simd(rs, VOp::Replace(i as u8), &[r, e]);
    }
    // (an i64 gather of 32-bit elements: the lanes past the n it loads are 0, also with a mask (Intel: dst[MAX:..] := 0))
    for i in g.n..rs.count() {
        let z = m.iconst(el.ty(), 0);
        r = m.simd(rs, VOp::Replace(i as u8), &[r, z]);
    }
    r
}

/// An integer of type t read a byte at a time (an address that need not be aligned to t: the IR's loads are)
fn load_bytes(m: &mut crate::ir::Recorder, t: Type, a: Value) -> Value {
    let n = t.bytes();
    let mut r = m.iconst(t, 0);
    for j in 0..n {
        let b = m.load(Type::I8, a, j as i32);
        let b = m.uextend(t, b);
        let s = m.iconst(Type::I32, (8 * j) as i64);
        let b = m.ishl(b, s);
        r = m.bor(r, b);
    }
    r
}
