//! 関数 1 個分の型推論を自前の構文木 (src/parse.rs) の上で行う: infer.rs (syn の構文木を辿る) の移植。
//! 単一化器は src/solver.rs を共有する。外部クレートに依存しないので zustc 自身でもコンパイルできる。
//! tests/ast_infer.rs が全ファイルの関数で、注釈のない let の型が syn 版と同じになることを確かめる。
//! 結果の表のキーはこの構文木のノードのアドレス (let 文は Stmt、値を作る式は Expr)。

use crate::ast_closure;
use crate::parse::{Block, Expr, GArg, Pat, Path, Stmt, Ty as PTy};
use crate::program::{FnSig, PPath, Program, TupleArgument, TyEnv};
use crate::solver::{DeferredOpaque, Shape, Solver};
use crate::types::{Ty, TySyn, VariantKind, intern, intern_fn, FnTy};
use crate::program::{PathNesting, PathWrapper};

/// 注釈なし let と、値を作る式の型 (ノードのアドレス → 型)
pub type LetTypes = crate::fxhash::FxMap<usize, Ty>;

/// let 文の型のキー (文のアドレス + 1)。文の中の式 (初期値) が文と同じアドレスにあることがあるので、ずらして区別する
pub fn stmt_key(st: &Stmt) -> usize {
    st as *const Stmt as usize + 1
}




/// 推論結果: (let と式の型, 戻り値型, 引数の型)
pub type Full = (LetTypes, Option<Ty>, Vec<Option<Ty>>);

/// Whether successive built-in dereferences can reach a shared reference.
fn shared_ref_coerces(mut from: Ty, to: Ty) -> bool {
    let Ty::Ref(false, target) = to else { return false };
    while let Ty::Ref(_, inner) = from {
        if inner == target {
            return true;
        }
        from = *inner;
    }
    false
}

/// Whether a shared reference to a std owner of an unsized value (`&String`, `&Vec<T>`, `&Box<str>`, `&Arc<str>`,
/// `&Rc<[T]>`) coerces to a `&str` / `&[T]` by deref
fn deref_unsized_coerces(prog: &Program, from: Ty, to: Ty) -> bool {
    let (Ty::Ref(_, inner), Ty::Ref(false, target)) = (from, to) else { return false };
    if !matches!(*target, Ty::Str | Ty::Slice(_)) {
        return false;
    }
    match *inner {
        Ty::Box(b) => *b == *target,
        Ty::Struct(sid) => {
            let base = prog.base_of(sid);
            if prog.struct_item.get(base as usize).is_none_or(|&i| i < prog.prelude_from) {
                return false;
            }
            let first = prog.structs[sid as usize].args.first().copied();
            match prog.structs[base as usize].name.as_str() {
                "String" => *target == Ty::Str,
                "Vec" => matches!(*target, Ty::Slice(e) if first == Some(*e)),
                "Arc" | "Rc" => first == Some(*target),
                _ => false,
            }
        }
        _ => false,
    }
}

/// The unsigned integer type of an integer type's width (itself when unsigned): `unsigned_abs`'s
pub fn unsigned_of(t: Ty) -> Ty {
    match t {
        Ty::I8 => Ty::U8,
        Ty::I16 => Ty::U16,
        Ty::I32 => Ty::U32,
        Ty::I64 => Ty::U64,
        Ty::I128 => Ty::U128,
        Ty::Isize => Ty::Usize,
        t => t,
    }
}

/// The signed integer type of the same width (itself when signed).
pub fn signed_of(t: Ty) -> Ty {
    match t {
        Ty::U8 => Ty::I8,
        Ty::U16 => Ty::I16,
        Ty::U32 => Ty::I32,
        Ty::U64 => Ty::I64,
        Ty::U128 => Ty::I128,
        Ty::Usize => Ty::Isize,
        t => t,
    }
}

/// The methods the integer types have only as inherent ones (no std trait's of the name is implemented for them):
/// rustc's probe finds none of them for an `{integer}` receiver (E0689)
pub fn int_inherent_only(n: &str) -> bool {
    matches!(
        n,
        "pow" | "abs" | "signum" | "is_positive" | "is_negative" | "count_ones" | "count_zeros" | "leading_zeros"
            | "trailing_zeros" | "leading_ones" | "trailing_ones" | "rotate_left" | "rotate_right" | "swap_bytes"
            | "reverse_bits" | "to_be" | "to_le" | "to_be_bytes" | "to_le_bytes" | "to_ne_bytes" | "is_power_of_two"
            | "next_power_of_two" | "checked_next_power_of_two" | "abs_diff" | "isqrt" | "ilog" | "ilog2" | "ilog10"
            | "checked_ilog2" | "checked_ilog10" | "checked_add" | "checked_sub" | "checked_mul" | "checked_div"
            | "checked_rem" | "checked_neg" | "checked_shl" | "checked_shr" | "checked_abs" | "checked_pow"
            | "checked_div_euclid" | "checked_rem_euclid" | "wrapping_add" | "wrapping_sub" | "wrapping_mul"
            | "wrapping_div" | "wrapping_rem" | "wrapping_neg" | "wrapping_shl" | "wrapping_shr" | "wrapping_abs"
            | "wrapping_pow" | "saturating_add" | "saturating_sub" | "saturating_mul" | "saturating_div"
            | "saturating_pow" | "saturating_abs" | "saturating_neg" | "overflowing_add" | "overflowing_sub"
            | "overflowing_mul" | "overflowing_neg" | "overflowing_abs" | "overflowing_pow" | "overflowing_shl"
            | "overflowing_shr" | "unbounded_shl" | "unbounded_shr" | "rem_euclid" | "div_euclid" | "unsigned_abs" | "cast_signed" | "cast_unsigned"
            | "div_ceil" | "next_multiple_of" | "is_multiple_of"
    )
}

/// The methods the float types have only as inherent ones (their `max` / `min` / `clamp` too: they are not Ord):
/// rustc's probe finds none of them for a `{float}` receiver (E0689)
pub fn float_inherent_only(n: &str) -> bool {
    matches!(
        n,
        "sqrt" | "cbrt" | "powi" | "powf" | "floor" | "ceil" | "round" | "round_ties_even" | "trunc" | "fract"
            | "recip" | "abs" | "signum" | "copysign" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2"
            | "sin_cos" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "exp" | "exp2" | "exp_m1" | "ln"
            | "ln_1p" | "log" | "log10" | "log2" | "mul_add" | "hypot" | "to_degrees" | "to_radians" | "is_nan"
            | "is_finite" | "is_infinite" | "is_normal" | "is_subnormal" | "is_sign_positive" | "is_sign_negative"
            | "classify" | "to_bits" | "total_cmp" | "max" | "min" | "clamp" | "rem_euclid" | "div_euclid"
    )
}

/// The names of std's f64 constants acg reads as such where a `use` brings them in and nothing of the program's has the
/// name (`PI` of `use std::f64::consts::PI;`, acg's float_const_name)
pub fn std_float_const(n: &str) -> bool {
    matches!(
        n,
        "PI" | "E" | "TAU" | "SQRT_2" | "LN_2" | "LN_10" | "FRAC_PI_2" | "FRAC_PI_3" | "FRAC_PI_4" | "FRAC_PI_6" | "FRAC_1_SQRT_2"
            | "LOG2_E" | "LOG10_E" | "FRAC_PI_8" | "FRAC_1_PI" | "FRAC_2_PI" | "FRAC_2_SQRT_PI" | "LOG2_10" | "LOG10_2"
    )
}

/// 整数 / &str / 生ポインタの組み込みメソッド名 (infer.rs と同じ)
pub fn is_builtin_scalar_method(n: &str) -> bool {
    matches!(
        n,
        "wrapping_add"
            | "wrapping_sub"
            | "wrapping_mul"
            | "wrapping_neg"
            | "unsigned_abs"
            | "cast_unsigned"
            | "cast_signed"
            | "clamp"
            | "checked_add"
            | "checked_sub"
            | "checked_mul"
            | "checked_div"
            | "unchecked_add"
            | "unchecked_sub"
            | "unchecked_mul"
            | "ilog2"
            | "ilog10"
            | "checked_ilog10"
            | "wrapping_shl"
            | "wrapping_shr"
            | "unbounded_shl"
            | "unbounded_shr"
            | "checked_shl"
            | "checked_shr"
            | "overflowing_shl"
            | "overflowing_shr"
            | "checked_rem"
            | "checked_pow"
            | "wrapping_pow"
            | "saturating_pow"
            | "overflowing_pow"
            | "overflowing_add"
            | "overflowing_sub"
            | "overflowing_mul"
            | "rem_euclid"
            | "div_euclid"
            | "checked_div_euclid"
            | "checked_rem_euclid"
            | "saturating_mul"
            | "wrapping_div_euclid"
            | "wrapping_rem_euclid"
            | "overflowing_div_euclid"
            | "overflowing_rem_euclid"
            | "next_multiple_of"
            | "is_multiple_of"
            | "div_ceil"
            | "wrapping_add_signed"
            | "checked_add_signed"
            | "saturating_add_signed"
            | "wrapping_add_unsigned"
            | "wrapping_sub_unsigned"
            | "checked_add_unsigned"
            | "checked_sub_unsigned"
            | "next_power_of_two"
            | "checked_next_power_of_two"
            | "isqrt"
            | "checked_isqrt"
            | "ilog"
            | "checked_ilog"
            | "checked_ilog2"
            | "midpoint"
            | "saturating_div"
            | "checked_next_multiple_of"
            | "try_into"
            | "checked_abs"
            | "checked_neg"
            | "wrapping_abs"
            | "saturating_abs"
            | "saturating_neg"
            | "overflowing_neg"
            | "overflowing_abs"
            | "leading_ones"
            | "trailing_ones"
            | "saturating_add"
            | "saturating_sub"
            | "abs"
            | "pow"
            | "count_ones"
            | "count_zeros"
            | "leading_zeros"
            | "trailing_zeros"
            | "is_power_of_two"
            | "rotate_left"
            | "rotate_right"
            | "swap_bytes"
            | "to_be"
            | "to_le"
            | "signum"
            | "is_positive"
            | "is_negative"
            | "abs_diff"
            | "is_ascii_digit"
            | "is_ascii_alphabetic"
            | "is_ascii_uppercase"
            | "is_ascii_lowercase"
            | "to_ascii_uppercase"
            | "to_ascii_lowercase"
            | "is_ascii_whitespace"
            | "is_ascii_alphanumeric"
            | "is_ascii_hexdigit"
            | "is_ascii_punctuation"
            | "is_ascii_graphic"
            | "is_ascii_control"
            | "is_ascii"
            | "to_le_bytes"
            | "to_be_bytes"
            | "to_ne_bytes"
            | "as_bytes"
            | "as_ptr"
            | "is_null"
            | "read_volatile"
            | "write_volatile"
            | "offset"
            | "wrapping_offset"
            | "read_unaligned"
            | "write_unaligned"
    )
}

/// An operator trait's method by name, with its one operand (`Add::add` .. `Shr::shr`)
fn op_trait_method(n: &str, args: usize) -> bool {
    args == 1 && matches!(n, "add" | "sub" | "mul" | "div" | "rem" | "bitand" | "bitor" | "bitxor" | "shl" | "shr")
}

/// The argument type of a raw pointer's byte-offset method.
pub fn raw_ptr_byte_offset(name: &str) -> Option<Ty> {
    match name {
        "byte_add" | "byte_sub" | "wrapping_byte_add" | "wrapping_byte_sub" => Some(Ty::Usize),
        "byte_offset" | "wrapping_byte_offset" => Some(Ty::Isize),
        _ => None,
    }
}

/// A raw pointer's inherent methods that the code generator lowers itself (p4_methods): they come before a trait's
/// method of the name, as rustc's inherent methods do
fn raw_ptr_method(n: &str) -> bool {
    raw_ptr_byte_offset(n).is_some() || matches!(
        n,
        "add" | "sub" | "offset" | "offset_from" | "offset_from_unsigned" | "read" | "read_volatile" | "read_unaligned" | "write" | "write_volatile"
            | "write_unaligned" | "write_bytes"
    )
}

fn macro_name(p: &Path) -> &str {
    p.segs.last().map(|s| s.name.as_str()).unwrap_or("")
}

fn is_fmt_macro(p: &Path) -> bool {
    matches!(macro_name(p), "print" | "println" | "eprint" | "eprintln" | "write" | "writeln" | "format" | "panic")
}

fn diverging_macro(p: &Path) -> bool {
    matches!(macro_name(p), "panic" | "unreachable" | "todo" | "unimplemented")
}

/// 必ず発散する式 (`return` / `break` / `continue` / `panic!(..)`)
fn diverges(mut e: &Expr) -> bool {
    e = crate::program::strip_parens(e);
    // An expansion can wrap a return in a parenthesized block. A labelled
    // block can also complete through a break to its label.
    while let Expr::Block(None, _, block) = e {
        let Some(Stmt::Expr(tail, _)) = block.stmts.last() else { return false };
        e = crate::program::strip_parens(tail);
    }
    match e {
        Expr::Return(..) | Expr::Break(..) | Expr::Continue(..) => true,
        Expr::Macro(p, _, _) => diverging_macro(p),
        _ => false,
    }
}

/// 1 つの識別子だけのパス
/// Whether the only type parameters in t are written holes (`_`): `[_; 8]`, `Vec<_>`, or a type with none
fn params_are_holes(prog: &Program, t: Ty) -> bool {
    match t {
        Ty::Param(i) => i == crate::program::HOLE,
        Ty::Array(_, n) if n >= crate::types::CONST_LEN_BASE => false,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => params_are_holes(prog, *i),
        Ty::Struct(sid) => {
            let sd = &prog.structs[sid as usize];
            !sd.symbolic || (sd.placeholder.is_none() && !sd.args.is_empty() && sd.args.iter().all(|&a| params_are_holes(prog, a)))
        }
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).all(|&a| params_are_holes(prog, a)),
        _ => !prog.has_param(t),
    }
}

fn ident(p: &Path) -> Option<&str> {
    if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() && p.segs[0].fn_args.is_none() {
        Some(&p.segs[0].name)
    } else {
        None
    }
}

/// What a fn's body names of its own: its local bindings and its type parameters (never_param)
pub struct Closed<'a, F> {
    pub local: F,
    pub generics: &'a [(String, Vec<String>)],
}

impl<F: Fn(&str) -> bool> Closed<'_, F> {
    /// e names no local binding, no type parameter of the fn and no `Self`: it is made of literals, constants, unit
    /// structs, and calls of items and of their methods
    pub fn expr(&self, e: &Expr, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        let all = |xs: &[Expr]| xs.iter().all(|x| self.expr(x, depth + 1));
        match e {
            Expr::Lit(..) => true,
            Expr::Path(None, p) => self.path(p),
            Expr::Unary(_, i, _) | Expr::Ref(_, i) | Expr::Paren(i) | Expr::Field(i, ..) | Expr::Try(i) | Expr::Repeat(i, _) => self.expr(i, depth + 1),
            Expr::Binary(_, a, b, _) | Expr::Index(a, b, _) => self.expr(a, depth + 1) && self.expr(b, depth + 1),
            Expr::Call(f, args) => self.expr(f, depth + 1) && all(args),
            Expr::MethodCall(r, _, gargs, args, _) => gargs.is_empty() && self.expr(r, depth + 1) && all(args),
            Expr::Tuple(xs) | Expr::Array(xs) => all(xs),
            Expr::Struct(p, fields, rest) => {
                self.path(p) && fields.iter().all(|f| self.expr(&f.1, depth + 1)) && rest.as_ref().is_none_or(|r| self.expr(r, depth + 1))
            }
            Expr::Cast(i, t) => matches!(&**t, PTy::Path(None, p) if self.path(p)) && self.expr(i, depth + 1),
            _ => false,
        }
    }

    /// A path that is no local's name and whose segments and arguments name no type parameter of the fn, nor `Self`
    pub fn path(&self, p: &Path) -> bool {
        if let [one] = p.segs.as_slice()
            && one.args.is_empty()
            && (self.local)(&one.name)
        {
            return false;
        }
        p.segs.iter().all(|seg| self.text(if seg.text.is_empty() { &seg.name } else { &seg.text }))
    }

    pub fn text(&self, text: &str) -> bool {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_')).all(|w| w != "Self" && w != "self" && !self.generics.iter().any(|g| g.0 == w))
    }
}

/// The iterator of a call of Iterator's that gives an `Option` of its item (`i.next()`, `i.next_back()`, `i.last()`,
/// `i.nth(k)`, `i.find(f)`, `i.max()`), with no generic arguments, and of no trait of the program's
fn item_call<'e>(prog: &Program, e: &'e Expr) -> Option<&'e Expr> {
    let Expr::MethodCall(iterator, m, generic_args, args, _) = crate::program::strip_parens(e) else { return None };
    (generic_args.is_empty() && matches!((m.as_str(), args.len()), ("next" | "next_back" | "last" | "max" | "min", 0) | ("nth" | "nth_back" | "find", 1))
        && prog.user_trait_methods(m).is_empty())
        .then_some(&**iterator)
}

// Retain the spelling alongside the resolved type: OsString and String
// share their representation but have different method sets.
fn resolved_into_bound(prog: &Program, bounds: &[String], env: &TyEnv, edition: u16) -> Option<(Ty, TySyn)> {
    let mut candidates = bounds.iter().filter(|bound| crate::traits::trait_name(bound) == "Into");
    let (_, args) = crate::ast_summary::bound_args(candidates.next()?)?;
    if args.len() != 1 || candidates.next().is_some() {
        return None;
    }
    let written = args.into_iter().next()?;
    let target = prog.resolve_env_edition(&written, env, edition).ok()?;
    (!prog.has_param(target)).then_some((target, written))
}

fn into_bound_target(prog: &Program, bounds: &[String], env: &TyEnv, edition: u16) -> Option<Ty> {
    Some(resolved_into_bound(prog, bounds, env, edition)?.0)
}

fn path1(name: &str) -> Path {
    Path { call_origin: None, global: false, segs: vec![seg(name)], pos: Default::default() }
}

fn seg(name: &str) -> crate::parse::Seg {
    crate::parse::Seg { name: name.to_string(), args: vec![], fn_args: None, text: name.to_string() }
}

/// `Tr::m(recv, ..)` (`Tr::m(&recv, ..)` of a `&self` method) of the method call `recv.m(..)` at `at`
pub fn trait_path_call(tr: &str, method: &str, recv: &Expr, args: &[Expr], by_ref: bool, at: crate::parse::Span) -> Expr {
    let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
    let path = Path { call_origin: None, global: false, segs: vec![seg(tr), seg(method)], pos: at.at };
    let receiver = Box::new(recv.clone());
    let receiver = if by_ref { Expr::Ref(false, receiver) } else { Expr::Paren(receiver) };
    Expr::Call(Box::new(Expr::Path(None, path)), std::iter::once(receiver).chain(args.iter().cloned()).collect())
}

/// The receiver of the method call `Tr::m(a0, ..)` is written as, for a trait with an impl for references to a type
/// parameter (`impl<T: Tr> Tr for &T`), whose method m takes self as `kind` (`&self`: Some(false), `&mut self`:
/// Some(true), `self`: None): one whose method probe makes Self what the path call's is, a0's referent for a `&self` /
/// `&mut self` method (`&x` / `&*r` as `&self` of X, also of an `&mut` argument coerced to `&Self`), a0's type for `self`
/// (#144)
pub fn ufcs_ref_recv(a0: &Expr, kind: Option<bool>) -> Expr {
    let star = |e: &Expr| Expr::Unary("*".to_string(), Box::new(Expr::Paren(Box::new(e.clone()))), Default::default());
    match (kind, a0) {
        (Some(false), Expr::Ref(_, e)) => Expr::Ref(false, e.clone()),
        (Some(true), Expr::Ref(true, _)) => Expr::Paren(Box::new(a0.clone())),
        (Some(m), a) => Expr::Ref(m, Box::new(star(a))),
        (None, a) => Expr::Paren(Box::new(a.clone())),
    }
}

/// `it.flatten()` of an iterator whose Item is a type of the program's that is IntoIterator, not an iterator:
/// `it.map(S::into_iter).flatten()`, whose Item is an iterator, which the prelude's flatten takes (proc-macro2's
/// `streams.into_iter().flatten()` of its TokenStreams). The code generator lowers the same expression
pub fn flatten_into_iter(prog: &Program, recv: &Expr, s: &str) -> Expr {
    let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
    // (`<S as IntoIterator>::into_iter` where a type has another method of the name)
    let named = prog.std_path_beside_namesake("IntoIterator", "into_iter");
    let owner = named.then(|| Box::new(PTy::Path(None, path1(s))));
    let segs = vec![seg(if named { "IntoIterator" } else { s }), seg("into_iter")];
    let f = Expr::Path(owner, crate::parse::Path { call_origin: None, global: false, segs, pos: Default::default() });
    mcall(mcall(recv.clone(), "map", vec![f]), "flatten", vec![])
}

/// The type (its name) that flatten_into_iter maps through: t, a non-generic struct of the program's with an
/// `into_iter(self)` and no `next`
pub fn flatten_item_name(prog: &Program, t: Ty) -> Option<String> {
    let Ty::Struct(sid) = t else { return None };
    let base = prog.base_of(sid);
    let user = prog.struct_item.get(base as usize).is_some_and(|&i| i < prog.prelude_from);
    if !user || !prog.structs[base as usize].generics.is_empty() || prog.std_method(sid, "next").is_some() {
        return None;
    }
    let id = prog.std_method(sid, "into_iter")?;
    let sig = &prog.sigs[id as usize];
    (sig.has_self && sig.params.first() == Some(&t)).then(|| prog.structs[base as usize].name.clone())
}

/// Whether an inherent method takes precedence over the Iterator adapter.
pub fn has_inherent_flatten(prog: &Program, receiver: Ty) -> bool {
    let (sid, wrap) = match receiver {
        Ty::Struct(sid) => (sid, None),
        Ty::Ref(mutable, Ty::Struct(sid)) => (*sid, Some(mutable)),
        _ => return false,
    };
    let Some(id) = prog.self_method_at(sid, "flatten", wrap) else { return false };
    let sig = &prog.sigs[prog.inherent_overload_for(id, Ty::Struct(sid)) as usize];
    if sig.impl_trait.is_some()
        || !sig.self_ty.is_some_and(|ty| prog.match_ty(ty, Ty::Struct(sid), &mut vec![None; sig.generics.len()]))
    {
        return false;
    }
    let exact = match (wrap, sig.params.first()) {
        (Some(r), Some(Ty::Ref(m, _))) => r == *m,
        (None, Some(Ty::Struct(_) | Ty::Param(_))) => true,
        _ => false,
    };
    exact || prog.normalize(receiver, "Iterator", "Item").is_none()
}

fn mcall(recv: Expr, name: &str, args: Vec<Expr>) -> Expr {
    Expr::MethodCall(Box::new(Expr::Paren(Box::new(recv))), name.to_string(), vec![], args, crate::parse::Span::default())
}

/// 整数・浮動小数点のリテラルの (浮動小数点か, 接尾辞)
fn num_suffix(t: &str) -> (bool, String) {
    // (most literals have no `_`: no copy then)
    let s: std::borrow::Cow<str> = if t.contains('_') { t.chars().filter(|&c| c != '_').collect::<String>().into() } else { t.into() };
    let radix_prefix = s.starts_with("0x") || s.starts_with("0b") || s.starts_with("0o");
    if radix_prefix {
        let body = &s[2..];
        let pos = body.find(|c: char| c == 'i' || c == 'u').unwrap_or(body.len());
        return (false, body[pos..].to_string());
    }
    let pos = s.find(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E').unwrap_or(s.len());
    let (num, suf) = s.split_at(pos);
    let float = num.contains('.') || num.contains('e') || num.contains('E') || suf.starts_with('f');
    (float, suf.to_string())
}

#[derive(Clone, Copy, PartialEq)]
enum ExpectedSite {
    Expr(*const Expr),
    MethodReceiver(*const Expr),
}

#[derive(Clone, Copy)]
enum IntoSource {
    Value(u32),
    IteratorItem(u32),
}

struct PendingClosure {
    site: *const Expr,
    parameters: Vec<u32>,
    result: u32,
    adt_start: u32,
    captures: Box<[(String, u32)]>,
}

struct Inf<'p> {
    whole_captures: Vec<(u32, u32, crate::parse::Pos)>,
    edition: u16,
    s: Solver<'p>,
    pending: Vec<PendingClosure>,
    /// The tail expression required to satisfy this function's opaque bounds.
    opaque_tail: Option<(*const Expr, u32)>,
    opaque_receiver: Option<Box<OpaqueReceiver>>,
    opaque_call_types: Option<Box<Vec<OpaqueCallTypes>>>,
    /// TextTypes::open_integer_calls
    open_integer_calls: Vec<usize>,
    /// parse し直したマクロの引数など。後回しにしたクロージャ (pending) が指すので推論の終わりまで持っておく
    keep: Vec<Vec<Expr>>,
    /// 次の apply_recv に渡すメソッド呼び出しの turbofish
    turbofish: Option<*const Vec<GArg>>,
    /// (根の関数, 最初の番号, 本体): クロージャに出会ったら clo_ctx を作る
    clo_root: Option<(u32, u32, *const Block)>,
    source_origin: Option<(u32, u32)>,
    /// クロージャのキー (構文木の表示) → 前順の番号
    clo_keys: Option<crate::fxhash::FxMap<String, u32>>,
    /// マクロの引数を読んだもの (マクロのトークン列のテキストのアドレス → keep の番号)。コード生成も同じ構文木を使う
    margs: crate::fxhash::FxMap<usize, usize>,
    /// 型を記録した式 (テキストでも引けるようにする)
    exprs: Vec<(*const Expr, u32)>,
    future_operands: Vec<(usize, u32)>,
    /// 今見ているマクロの引数 (開き括弧) のソース上の位置: 引数を読み直した式の位置の基準
    mbase: crate::parse::Pos,
    /// the targets of the `AsRef<X>` bounds in scope (the function's and its root's): what `x.as_ref()` gives
    asref: Vec<String>,
    /// the same of the `AsMut<X>` bounds
    asmut: Vec<String>,
    /// root's type parameters' instances that have an `AsRef<X>` bound, with X: the bound a receiver of that type
    /// asks of, as the code generator's as_ref_target (`fn f<P: AsRef<Path>, B: AsRef<[u8]>>`, `b.as_ref()`)
    asref_of: Vec<(Ty, String)>,
    /// Conversion targets supplied by the caller's `Into` bounds on values or iterator items.
    into_of: Vec<(IntoSource, Ty)>,
    /// Values whose declared type or initializer identifies a standard Path, possibly inside wrappers.
    path_values: crate::fxhash::FxMap<u32, PathNesting>,
    // (the parameters whose written type is a slice, an array or a Vec of paths, `objs: &[&Path]`: a `for` loop's
    // binding over one is a path value, `obj.strip_prefix(dir)` std's Path::strip_prefix (cc))
    path_slice_vars: crate::fxhash::FxSet<u32>,
    path_to_owned_calls: Vec<u64>,
    path_callbacks: Vec<usize>,
    path_captures: crate::fxhash::FxMap<usize, Vec<String>>,
    path_ops: Vec<(crate::parse::Pos, u64)>,
    as_ref_text_results: crate::fxhash::FxMap<usize, crate::program::TextTarget>,
    os_texts: Option<Box<OsTextHints>>,
    /// `b.try_into()` of a `Box<[T]>`: (the Ok type's variable, T's), T taken from the Ok's `Box<[E; N]>` once the uses
    /// decide it (finish_box_try_into)
    box_try_into: Vec<(u32, u32)>,
    /// `Box::from(x)` of literals: (the box's variable, x's), their type taken from the `Box<[E]>` the uses decide
    boxed_from: Vec<(u32, u32)>,
    /// Vec receiver variables and the result variables of their Into calls.
    vec_into_conversions: Vec<(u32, u32)>,
    /// Unsuffixed integer receivers and the result variables of their Into calls.
    int_into_conversions: Vec<(u32, u32)>,
    /// A compound assignment's sides whose left no use had typed yet, `den *= i` (binary_vars): unified at the end of
    /// the body, where nothing else gave the left one
    open_assign_ops: Vec<(u32, u32)>,
    /// The prelude's `sum` / `product` of an iterator over numbers or references to them: (S's variable, the
    /// number's, the method call's position in the program's code) (sum_of_numbers, finish_sums, finish_open_sums)
    sums: Vec<(u32, u32, Option<(crate::parse::Pos, &'static str)>)>,
    /// Generic constructors and method owners not constrained by arguments.
    open_constructors: Vec<(u32, crate::parse::Pos)>,
    deferred_locals: Vec<(u32, bool, crate::parse::Pos)>,
    marker_records: Vec<(u32, crate::parse::Pos)>,
    open_calls: Vec<(u32, crate::parse::Pos)>,
    pending_trait_calls: Vec<(u32, Vec<u32>)>,
    pending_assignments: Vec<(u32, u32)>,
    repeat_copy: Vec<(u32, crate::parse::Pos)>,
    /// Default bindings and the iterator items projected from them before
    /// their type is known. A later assignment cannot resolve an earlier
    /// field or dereference operation on such a value.
    open_defaults: Vec<(u32, crate::parse::Pos)>,
    /// The first unresolved operation, reported after checking the body.
    ambiguity: Option<(crate::parse::Pos, String)>,
    /// the program's `let x = ..` / `let _ = ..` without a type, met once a sum was (the binding's variable, where
    /// `let` is): rustc's E0283 is at the binding whose type is the S nothing gives ("consider giving `x` a type")
    sum_lets: Vec<(u32, crate::parse::Pos)>,
    /// Operators with such an S as an operand, not unified while it is not given (the operator, its operands' and
    /// result's variables): sum_operands, link_sum_ops
    sum_ops: Vec<(Box<str>, u32, u32, u32)>,
    /// the first `-` / `!` of such an S (E0282, before any E0283 of the end of the fn): unary_sum
    unary_sum: Option<(crate::parse::Pos, String)>,
    /// Receivers of a program's generic struct with parameters left open, and the result variables of their Into calls
    /// (finish_adt_into_conversions)
    adt_into_conversions: Vec<(u32, u32)>,
    /// Method calls of one trait's impls for one Self that differ only in the trait's arguments and the result
    /// (`x.as_()` of num-traits' `AsPrimitive<u8> for u32`, `AsPrimitive<f32> for u32`, ..): the candidates and the
    /// result variable, which a later use decides (finish_result_overloads)
    result_overloads: Vec<(Vec<u32>, u32, Option<crate::parse::Pos>)>,
    /// Overload group, receiver, arguments and result of a call awaiting a receiver type.
    pending_methods: Vec<(u32, u32, Vec<u32>, u32)>,
    array_receivers: Vec<(u32, String)>,
    diverging_arguments: Vec<u32>,
    extend_map_items: Vec<(u32, u32)>,
    /// A Result's operand error and the surrounding function's error.
    try_errs: Vec<(u32, u32)>,
    /// A closure's result error and the operand error of a `?` met while that result's error was not known yet
    /// (`Ok(x?)`): the result's error is the operand's only if nothing else in the body gives it (`Err(Error::new())`
    /// in another arm converts the operand's error by From instead, darling's `Ok(inner.require_path_only()?)`)
    try_ret_defaults: Vec<(u32, u32)>,
    // The residual arm of a try expression diverges. Supply its fallback
    // only after the success type has had a chance to be constrained.
    try_outputs: Vec<u32>,
    /// A `char` conversion's success and error variables. The destination selects the error type.
    char_try_into: Vec<(u32, u32)>,
    /// An integer's `try_into()` in a program with its own `impl TryFrom<..> for X`, or a value's of a type of the
    /// program's: the success and error variables, TryFromIntError and the receiver's variable. The destination
    /// selects the error type: Infallible where the program's From or Into impl converts the receiver into it (std's
    /// blanket TryFrom of an Into), X's impl's `Error`, or TryFromIntError
    int_try_into: Vec<(u32, u32, u32, u32)>,
    /// An integer literal's `try_into()` whose type nothing else gives: the success variable and the literal's, for
    /// the end of the fn (std's one impl of TryFrom from an integer for a `NonZero<P>` is from P)
    lit_try_into: Vec<(u32, u32)>,
    /// `x as *const _` / `x as *mut _`: the pointee's variable and the operand's, for the end of the fn (rustc checks
    /// a cast last: the hole is the operand's pointee only where nothing else has said what it is)
    ptr_casts: Vec<(u32, u32)>,
    /// #144: the generic fn whose body this is (or a closure's in it), whose bindings' types gen_vars has
    gen_root: Option<u32>,
    /// What `self.borrow()` borrows in a default fn of a trait with a `Borrow<X>` supertrait
    /// (Program::supertrait_borrow)
    self_borrow: Option<Ty>,
    /// the bindings (their variables) whose types the generic body writes with a type parameter of gen_root's, as it
    /// writes them (a parameter `b: B`, `let r: &mut B`, a closure's capture of the fn's parameter): the code
    /// generator's gen_ty
    gen_vars: Vec<(u32, Ty)>,
    /// the bindings of iterators whose items the generic body writes (`let mut it = i.peekable();` of `i: I` with `I:
    /// Iterator`: `I::Item`), with whether an `enumerate` pairs them with their index: gen_iter_item
    gen_iter_vars: Vec<(u32, (Ty, bool))>,
    closure_param_bounds: crate::fxhash::FxMap<usize, Vec<(u8, u8)>>,
    /// The bindings (their variables) of a `let` whose value is no type parameter's of gen_root's (never_param)
    not_param_vars: crate::fxhash::FxSet<u32>,
    /// closures whose bodies are being inferred within the fn's: their calls are taken as on types of their own (the
    /// closure's body, inferred on its own with its gen_params_of, is what the code generator runs)
    clo_depth: u32,
    /// the receiver ref_impl_method inferred, for the lookup that takes the call over (not inferred twice)
    pre_recv: Option<(usize, u32)>,
    /// `x.into()` / `Into::into(x)` of an x whose type was not known yet, where a where clause bounds a type by Into:
    /// x's variable and the result's, which the end of the body gives the where clause's target (pred_into_target)
    pred_intos: Vec<(u32, u32)>,
    /// #360: prim_probe took the type's own method for the call method_call_rest is given next, so no impl of the
    /// program's traits (prim_method) takes it
    prim_own: bool,
    /// (method, trait) of a path call `Tr::m(x)` the method call it becomes keeps to (the code generator's
    /// explicit_traits)
    named_trait: Option<(String, String)>,
    /// Whether a trait of the program's has an impl for a slice or array type (or a reference to one), the only
    /// impls narrow_literal_elems picks from: asked at each method call, once
    user_seq_impls: Option<bool>,
    /// the body is the program's own code, not the prelude's (the code generator's user_code)
    user: bool,
    /// Of a fn's own body, not a closure's: whether the fn takes self, its parameters and the body, for the inference
    /// of the body with placeholders (infer_bound_calls)
    own_body: Option<(bool, *const [(Pat, PTy)], *const Block)>,
    /// The body is inferred with placeholders for the fn's type parameters: the calls bound_calls keeps, each with its
    /// receiver's variable
    rigid_calls: Option<Vec<(crate::parse::Pos, u64, String, u32)>>,
    /// The fn's bound_calls, once asked
    bound_calls: Option<Option<std::sync::Arc<crate::program::BoundCalls>>>,
    /// The address of the receiver of the last call that bound_calls has as no bound's method (bound_receiver)
    own_method_receiver: usize,
    /// The hash of own_body's block, once asked
    body_hash: Option<u64>,
    /// Earliest numeric method call that requires a concrete receiver during method lookup.
    ambiguous_numeric: Option<(crate::parse::Pos, String)>,
    /// Replay a candidate E0689 with constraints from preceding arguments and aggregate fields.
    ordered_arguments: bool,
    aggregate_expected: Option<(ExpectedSite, u32, Option<Ty>)>,
    /// A Cow and the collection it owns, inferred after the surrounding uses constrain the Cow.
    cow_collects: Vec<(u32, u32, usize)>,
    /// A `Cow::Borrowed(x)` whose x nothing typed yet: (the Cow, x, the variant, the constructor's struct), the
    /// prelude's Cow it is chosen at the end, by what the uses made of either
    cow_borrows: Vec<(u32, u32, usize, u32)>,
    /// Bare Cow::default calls whose borrowed type depends on later uses.
    cow_defaults: Vec<u32>,
    /// A Cow built from a local that nothing has typed yet, and that local: a closure's parameter that only its
    /// calls give a type to (`let v = |name| Cow::Borrowed(name); v("a")`, target-lexicon). The standard Cow's
    /// representation is chosen once the calls have typed it, as for `cow_collects`.
    cow_open_args: Vec<(u32, u32, usize)>,
}

impl<'p> std::ops::Deref for Inf<'p> {
    type Target = Solver<'p>;
    fn deref(&self) -> &Solver<'p> {
        &self.s
    }
}

impl<'p> std::ops::DerefMut for Inf<'p> {
    fn deref_mut(&mut self) -> &mut Solver<'p> {
        &mut self.s
    }
}

/// sig はこの関数のシグネチャ、env は `Self` と型パラメータ。params は引数のパターン (self を除く)
pub fn infer(prog: &Program, recv: bool, params: &[(Pat, PTy)], body: &Block, sig: &FnSig, env: &TyEnv) -> LetTypes {
    infer_ctx(prog, recv, params, body, sig, env, &[], Some(sig.ret), None).0
}

/// extra は最初からスコープにある変数 (クロージャのキャプチャ)。ret が None なら戻り値型も推論して返す
/// マクロの引数を読んだ構文木 (マクロのトークン列のテキストのアドレス → 引数)。型推論はこの構文木の上で記録する
pub type MacroArgs = crate::fxhash::FxMap<usize, Vec<Expr>>;

#[derive(Default)]
struct OsTextHints {
    options: crate::fxhash::FxMap<u32, crate::program::OsText>,
    values: crate::fxhash::FxMap<u32, crate::program::OsText>,
    calls: Vec<(crate::parse::Pos, u64)>,
}

/// 式の構文木のハッシュ → 型 (同じ形の式で型が違うものは None)。コード生成が複製した式の型を引くため
#[derive(Clone, Default)]
pub struct TextTypes {
    pub os_string_calls: Box<[(crate::parse::Pos, u64)]>,
    pub types: crate::fxhash::FxMap<u64, Option<Ty>>,
    pub path_to_owned: Vec<u64>,
    pub path_callbacks: Vec<usize>,
    pub path_captures: crate::fxhash::FxMap<usize, Vec<String>>,
    pub path_ops: Vec<(crate::parse::Pos, u64)>,
    /// Of a body inferred with placeholders for its fn's type parameters: Program::bound_calls
    pub bound_calls: Option<Box<crate::program::BoundCalls>>,
    pub as_ref_text_results: crate::fxhash::FxMap<usize, crate::program::TextTarget>,
    pub opaque_call_types: Option<Box<Vec<OpaqueCallTypes>>>,
    /// The method calls on an integer whose type no use had given yet, by a name std's integers have a method of too:
    /// a trait's of the program's (Program::integer_extension_trait), whatever type the integer has in the end
    pub open_integer_calls: Vec<usize>,
    pub future_operand_hints: Option<Box<crate::fxhash::FxMap<usize, Ty>>>,
    /// At a closure literal, pairs of callback input and the origin of its type in the enclosing fn's type parameters
    /// (an index, one's Item, or a reference to either: Program's closure_origin_ty, with the input's flags)
    pub closure_param_bounds: crate::fxhash::FxMap<usize, Vec<(u8, u8)>>,
    /// an error rustc gives at the end of the fn's type check, where no other error is (E0283 of a sum's S nothing
    /// gives: Inf::finish_open_sums): reported once the body's check passes
    pub ambiguity: Option<(crate::parse::Pos, String)>,
    pub higher_ranked_origin: Option<(crate::parse::Pos, String)>,
    /// In editions with whole-variable captures, a closure cannot be
    /// an argument of the type of a variable it captures.
    pub recursive_closure: Option<crate::parse::Pos>,
    /// Generic call and marker field that left its return type undetermined.
    /// Only refine an existing inference diagnostic at that call.
    pub marker_origin: Option<(crate::parse::Pos, crate::parse::Pos)>,
    /// Prefer an unannotated local over a partial array annotation in the same inference class.
    pub array_origin: Option<(crate::parse::Pos, crate::parse::Pos)>,
}

struct OpaqueReceiver {
    site: *const Expr,
    callee: u32,
    trait_name: String,
    arguments: Vec<Ty>,
}

/// Substitutions inferred from an opaque return bound at one call site.
#[derive(Clone)]
pub struct OpaqueCallTypes {
    pub site: usize,
    pub callee: u32,
    pub arguments: Vec<Option<Ty>>,
}

pub use crate::ast_closure::{expr_hash, expr_hash_memo};

#[allow(clippy::too_many_arguments)]
pub fn infer_ctx(
    prog: &Program,
    recv: bool,
    params: &[(Pat, PTy)],
    body: &Block,
    sig: &FnSig,
    env: &TyEnv,
    extra: &[(String, Ty)],
    ret: Option<Ty>,
    root: Option<(u32, u32)>,
) -> Full {
    infer_ctx_margs(prog, recv, params, body, sig, env, extra, ret, root, &[], None, None, false, &[]).0
}

/// infer_ctx of a fn whose result is written as an `impl Trait` (`written`): the bindings of its bounds constrain the
/// hidden type, as rustc's (`-> impl Iterator<Item = u32> { (0..).step_by(2) }` has u32 literals)
#[allow(clippy::too_many_arguments)]
pub fn infer_ctx_opaque(
    prog: &Program,
    recv: bool,
    params: &[(Pat, PTy)],
    body: &Block,
    sig: &FnSig,
    env: &TyEnv,
    ret: Option<Ty>,
    written: Option<&PTy>,
    root: Option<(u32, u32)>,
) -> Full {
    infer_block(prog, recv, params, body, (&sig.params, &sig.generics), env, &[], (ret, written), root, &[], false, None, false, &[]).0
}

/// infer_ctx と同じで、読んだマクロの引数も返す
#[allow(clippy::too_many_arguments)]
pub fn infer_ctx_margs(
    prog: &Program,
    recv: bool,
    params: &[(Pat, PTy)],
    body: &Block,
    sig: &FnSig,
    env: &TyEnv,
    extra: &[(String, Ty)],
    ret: Option<Ty>,
    root: Option<(u32, u32)>,
    gen_params: &[(String, Ty)],
    source_origin: Option<(u32, u32)>,
    written: Option<&PTy>,
    path_callback: bool,
    path_captures: &[String],
) -> (Full, MacroArgs, TextTypes, Option<(crate::parse::Pos, String)>) {
    // (a result written with an `impl Trait` in it, `-> Option<impl Iterator<Item = u32>>` too: its bindings
    // constrain the body's types, as the hidden type's inference has them, infer_ctx_opaque. The program's own fns
    // only: the prelude's are written with their literals' types)
    let written = written.filter(|ty| crate::ast_summary::has_impl(ty, 0) && root.is_some_and(|(fn_id, _)| prog.is_user_fn(fn_id)));
    let run = |ordered| infer_block(prog, recv, params, body, (&sig.params, &sig.generics), env, extra, (ret, written), root, gen_params, ordered, source_origin, path_callback, path_captures);
    let mut result = run(false);
    if result.3.is_some() { result.3 = run(true).3; }
    result
}

/// The concrete type before a static's pointee is coerced to a trait object.
pub fn const_pointee(prog: &Program, e: &Expr) -> Option<Ty> {
    let body = Block { stmts: vec![Stmt::Expr(e.clone(), false)], spos: Default::default() };
    let ((_, ty, _), _, _) = infer_const(prog, &TyEnv::default(), &body, None);
    ty
}

/// Infer the types within a constant initializer, with its own local bindings and expected type.
pub fn infer_const(prog: &Program, env: &TyEnv, body: &Block, want: Option<Ty>) -> (Full, MacroArgs, TextTypes) {
    let (inferred, margs, texts, _) = infer_block(prog, false, &[], body, (&[], &[]), env, &[], (want, None), None, &[], false, None, false, &[]);
    (inferred, margs, texts)
}

/// Infer local types for the interpreter of an already instantiated const function.
pub(crate) fn const_fn_locals(prog: &Program, env: &TyEnv, body: &Block, args: &[(String, Ty)], result: Ty) -> LetTypes {
    let ((locals, _, _), _, _, _) = infer_block(prog, false, &[], body, (&[], &[]), env, args, (Some(result), None), None, &[], false, None, false, &[]);
    locals
}

/// Infer an opaque return using the declared associated type equalities and call signature.
pub fn infer_opaque_return(
    prog: &Program,
    (recv, params, written): (bool, &[(Pat, PTy)], Option<&PTy>),
    body: &Block,
    sig: &FnSig,
    env: &TyEnv,
    expected: Option<Ty>,
    root: u32,
) -> Option<Ty> {
    // Callers from other modules can request an instance. Infer its body
    // with the private fields and trait methods in its defining scope.
    let _scope = prog.scope_guard(root);
    // Use Result<_, E> as the expected shape, but keep the original
    // Result<impl Iterator<Item = T>, E> to constrain the hidden iterator.
    let expected = expected.or_else(|| {
        let ty = written.filter(|ty| !matches!(ty, PTy::Impl(_)))?;
        prog.opaque_decl(ty, env)
    });
    infer_block(
        prog, recv, params, body,
        (&sig.params, &sig.generics), env, &[], (expected, written),
        Some((root, 0)), &[], false, None, false, &[],
    ).0.1
}

#[allow(clippy::too_many_arguments)]
fn infer_block(
    prog: &Program,
    recv: bool,
    params: &[(Pat, PTy)],
    body: &Block,
    (param_types, generics): (&[Ty], &[(String, Vec<String>)]),
    env: &TyEnv,
    extra: &[(String, Ty)],
    (ret, opaque): (Option<Ty>, Option<&PTy>),
    root: Option<(u32, u32)>,
    gen_params: &[(String, Ty)],
    ordered_arguments: bool,
    source_origin: Option<(u32, u32)>,
    path_callback: bool,
    path_captures: &[String],
) -> (Full, MacroArgs, TextTypes, Option<(crate::parse::Pos, String)>) {
    let clo_root = root.map(|(r, base)| (r, base, body as *const Block));
    // (inference outside the fn's compilation (an opaque return's) sees the trait imports its compilation sees)
    let source_origin = source_origin.or_else(|| root.and_then(|(id, _)| prog.trait_import_origin(id)));
    let edition = root.map_or(prog.edition, |(id, _)| prog.edition_of_fn(id));
    // (the targets of the `AsRef<X>` / `AsMut<X>` bounds; a bound is squeezed of white space only when it is one)
    let (mut asref, mut asmut): (Vec<String>, Vec<String>) = (vec![], vec![]);
    let mut as_targets = |g: &[(String, Vec<String>)]| {
        for b in g.iter().flat_map(|(_, bs)| bs.iter()) {
            let b = b.trim_start();
            let into = if b.starts_with("AsRef") {
                &mut asref
            } else if b.starts_with("AsMut") {
                &mut asmut
            } else {
                continue;
            };
            let b: String = b[5..].chars().filter(|c| !c.is_whitespace()).collect();
            if let Some(x) = b.strip_prefix('<').and_then(|x| x.strip_suffix('>')) {
                // (`AsRef<Path>` / `AsRef<OsStr>`: std's, which the prelude has as str)
                into.push(if prog.std_text_alias(x) { "str".to_string() } else { x.to_string() });
            }
        }
    };
    as_targets(generics);
    if let Some((r, _)) = root {
        as_targets(&prog.sigs[r as usize].generics);
    }
    // (#144: the bindings whose types the generic body writes with root's type parameters, the code generator's
    // gen_params_of)
    // (or, for the program's number-named trait methods (#306), a generic fn's lets of its type parameters, `let r =
    // T::ZERO;`, with no parameter of them; or, for a method a trait and an inherent impl share, any generic fn's
    // values of its type parameters, also in a closure of it: bound_receiver)
    let gen_root = root
        .filter(|r| !gen_params.is_empty() || (!(prog.num_trait_methods.is_empty() && prog.bound_inherent_methods.is_empty()) && prog.sigs.get(r.0 as usize).is_some_and(|s| !s.generics.is_empty())))
        .map(|r| r.0);
    let mut s = Inf {
        whole_captures: vec![],
        edition,
        s: Solver::new(prog, env),
        pending: vec![],
        opaque_tail: root.filter(|(id, base)| *base == 0 && prog.tdb.has_callable_signatures() && prog.opaque_return_bounds.contains_key(id))
            .and_then(|(id, _)| {
                let mut block = body;
                loop {
                    let Stmt::Expr(expr, false) = block.stmts.last()? else { return None };
                    match crate::program::strip_parens(expr) {
                        Expr::Block(None, false, inner) => block = inner,
                        Expr::Call(callee, _) => break Some((&**callee as *const Expr, id)),
                        tail @ (Expr::Closure(..) | Expr::Path(..)) => break Some((tail as *const Expr, id)),
                        _ => break None,
                    }
                }
            }),
        opaque_receiver: None,
        opaque_call_types: None,
        open_integer_calls: vec![],
        keep: vec![],
        turbofish: None,
        clo_root,
        source_origin,
        clo_keys: None,
        margs: Default::default(),
        exprs: vec![],
        future_operands: vec![],
        mbase: Default::default(),
        asref,
        asmut,
        asref_of: generics
            .iter()
            .chain(root.and_then(|r| prog.sigs.get(r.0 as usize)).map_or(&[][..], |sig| &sig.generics[..]))
            .flat_map(|(pn, bs)| bs.iter().map(move |b| (pn, b)))
            .filter_map(|(pn, b)| {
                let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
                let x = b.strip_prefix("AsRef<")?.strip_suffix('>')?.to_string();
                Some((env.params.iter().chain(gen_params).find(|(n, _)| n == pn)?.1, x))
            })
            .collect(),
        into_of: vec![],
        path_values: Default::default(),
        path_slice_vars: Default::default(),
        path_to_owned_calls: Vec::new(),
        path_callbacks: Vec::new(),
        path_captures: Default::default(),
        path_ops: Vec::new(),
        as_ref_text_results: Default::default(),
        os_texts: None,
        box_try_into: vec![],
        boxed_from: vec![],
        vec_into_conversions: vec![],
        int_into_conversions: vec![],
        open_assign_ops: vec![],
        sums: vec![],
        ambiguity: None,
        open_constructors: Vec::new(),
        deferred_locals: Vec::new(),
        marker_records: Vec::new(),
        open_calls: Vec::new(),
        pending_trait_calls: Vec::new(),
        pending_assignments: Vec::new(),
        repeat_copy: Vec::new(),
        open_defaults: Vec::new(),
        sum_ops: vec![],
        unary_sum: None,
        sum_lets: vec![],
        adt_into_conversions: vec![],
        pending_methods: vec![],
        result_overloads: vec![],
        array_receivers: vec![],
        diverging_arguments: vec![],
        extend_map_items: vec![],
        try_errs: vec![],
        try_ret_defaults: vec![],
        try_outputs: vec![],
        char_try_into: vec![],
        int_try_into: vec![],
        lit_try_into: vec![],
        ptr_casts: vec![],
        gen_root,
        self_borrow: root.and_then(|r| prog.supertrait_borrow(r.0, env)),
        gen_vars: vec![],
        gen_iter_vars: vec![],
        closure_param_bounds: Default::default(),
        not_param_vars: Default::default(),
        clo_depth: 0,
        pre_recv: None,
        pred_intos: vec![],
        prim_own: false,
        named_trait: None,
        user_seq_impls: None,
        own_body: root.filter(|&(_, base)| base == 0).map(|_| (recv, params as *const _, body as *const _)),
        rigid_calls: root.is_some_and(|(id, _)| env.params.iter().any(|&(_, t)| {
            matches!(t, Ty::Struct(sid) if prog.is_placeholder(sid) && prog.structs[sid as usize].placeholder_of.is_some_and(|(owner, _)| owner == id))
        })).then(Vec::new),
        bound_calls: None,
        own_method_receiver: 0,
        body_hash: None,
        ambiguous_numeric: None,
        ordered_arguments,
        aggregate_expected: None,
        cow_collects: vec![],
        cow_borrows: vec![],
        cow_defaults: vec![],
        cow_open_args: vec![],
        user: root.is_some_and(|r| prog.item_of.get(r.0 as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from)),
    };
    s.keep_gat_args = !env.params.is_empty() && prog.has_gats();
    // (the declared result of the fn an instance is of, whose generic associated types keep the arguments they drop)
    let declared = root.filter(|r| s.keep_gat_args && r.1 == 0 && ret.is_some_and(|t| !prog.has_param(t)))
        .and_then(|r| prog.sigs.get(r.0 as usize))
        .filter(|sig| prog.names_gat(sig.ret, 0));
    // (the fn's type parameters: in its own check, a projection of one names it as itself, `M::Output<u32>`;
    // the parameters in a closure's types are those of the call it is an argument of)
    let own_types = s.keep_gat_args && root.is_none_or(|r| r.1 == 0);
    let mut fn_vars: Vec<Option<u32>> = match root {
        Some(r) if own_types && let Some(sig) = prog.sigs.get(r.0 as usize) => {
            sig.generics.iter().map(|(name, _)| env.params.iter().find(|(n, _)| n == name).map(|&(_, t)| s.known(t))).collect()
        }
        _ => vec![],
    };
    s.ret = match ret {
        Some(_) if let Some(sig) = declared => s.known_g(sig.ret, &mut fn_vars),
        Some(t) if own_types && prog.has_param(t) => s.known_g(t, &mut fn_vars),
        Some(t) if prog.has_param(t) => s.known_g(t, &mut vec![]),
        Some(t) => s.known(t),
        None => s.var(),
    };
    for (n, t) in extra {
        let v = match s.keep_gat_args && prog.has_param(*t) {
            true if own_types => s.known_g(*t, &mut fn_vars),
            true => s.known_g(*t, &mut vec![]),
            false => s.known(*t),
        };
        s.scopes[0].push((n.clone(), v));
        if path_captures.contains(n) {
            s.path_values.insert(v, PathNesting::PATH);
        }
    }
    if prog.track_path_values
        && !extra.is_empty()
        && let Some((parent, next_closure)) = root
        && let Some(params) = prog.path_params.get(&parent)
        && let Some(index) = next_closure.checked_sub(1)
        && let Some(closure) = prog.closure_by.get(&(parent, index)).and_then(|id| prog.closures.get(id))
    {
        // A closure's environment stores the erased types of its captures.
        // Use the lexical binding tracked by the closure summary to recover Path.
        for (name, &param) in closure.captures.iter().zip(&closure.param_caps) {
            if param != 0 && params.contains(&(param as usize - 1)) && let Some(v) = s.lookup(name) {
                s.path_values.insert(v, PathNesting::PATH);
            }
        }
    }
    let mut pvars = vec![];
    let mut names: Vec<Option<String>> = vec![];
    if recv {
        names.push(Some("self".to_string()));
    }
    for (p, _) in params {
        names.push(match p {
            Pat::Ident(_, _, n, None) => Some(n.clone()),
            _ => None,
        });
    }
    // (a parameter's declared type too, `res: M::Output<u8>` in the instance of an M whose `Output<T>` is `()`)
    let declared_params = root.filter(|r| s.keep_gat_args && r.1 == 0)
        .and_then(|r| prog.sigs.get(r.0 as usize))
        .map_or(&[][..], |sig| &sig.params[..]);
    for (index, (name, &t)) in names.into_iter().zip(param_types).enumerate() {
        let Some(name) = name else {
            let v = s.var();
            pvars.push(v);
            continue;
        };
        let t = declared_params.get(index).copied().filter(|&declared| prog.names_gat(declared, 0)).unwrap_or(t);
        let v = match prog.has_param(t) {
            true if own_types => s.known_g(t, &mut fn_vars),
            true if s.keep_gat_args => s.known_g(t, &mut vec![]),
            true => s.var(),
            false => s.known(t),
        };
        pvars.push(v);
        s.scopes[0].push((name, v));
    }
    if prog.track_path_values {
        // The callback's one input follows the optional closure environment.
        if path_callback && let Some(&input) = pvars.last() {
            s.path_values.insert(input, PathNesting::PATH);
        }
        for ((pat, ty), &variable) in params.iter().zip(pvars.iter().skip(usize::from(recv))) {
            if matches!(pat, Pat::Ident(_, _, _, None)) {
                if let Some(path) = s.written_path_type(ty) {
                    s.path_values.insert(variable, path);
                } else if s.written_path_slice_type(ty) {
                    s.path_slice_vars.insert(variable);
                }
            }
        }
    }
    if prog.track_os_text() {
        if recv && root.is_some_and(|(id, _)| prog.os_string_receivers.contains(&id))
            && let Some(&receiver) = pvars.first()
        {
            s.set_os_text(receiver, crate::program::OsText::Owned);
        } else if recv && root.is_some_and(|(id, _)| prog.os_str_receivers.contains(&id))
            && let Some(&receiver) = pvars.first()
        {
            s.set_os_text(receiver, crate::program::OsText::Borrowed);
        }
        for ((pat, ty), &variable) in params.iter().zip(pvars.iter().skip(usize::from(recv))) {
            if matches!(pat, Pat::Ident(..)) {
                s.record_written_os_text(variable, ty);
            }
        }
    }
    for (n, t) in gen_params {
        if let Some(v) = s.lookup(n) {
            s.gen_vars.push((v, *t));
        }
    }
    use crate::traits::trait_name;
    let root_gens = root.map(|(r, _)| prog.sigs[r as usize].generics.as_slice()).unwrap_or(&[]);
    let generic_into = generics.iter().chain(root_gens)
        .any(|(_, bounds)| bounds.iter().any(|b| b.contains("Into") && trait_name(b) == "Into"));
    if generic_into || params.iter().any(|(_, t)| matches!(t, PTy::Impl(_))) {
        let generic_bounds = |name: &str| generics.iter().chain(root_gens).find(|g| g.0 == name).map(|(_, bs)| bs.as_slice());
        let into_target = |bounds: &[String]| into_bound_target(prog, bounds, env, edition);
        for ((pat, ty), &variable) in params.iter().zip(pvars.iter().skip(usize::from(recv))) {
            if !matches!(pat, Pat::Ident(_, _, _, None)) {
                continue;
            }
            let impl_bounds;
            let bounds = match ty {
                PTy::Path(None, path) => {
                    let [segment] = &path.segs[..] else { continue };
                    let Some(bounds) = generic_bounds(&segment.name) else { continue };
                    bounds
                }
                PTy::Impl(bounds) => {
                    let Ok(names) = crate::ast_summary::bound_names(bounds) else { continue };
                    impl_bounds = names;
                    &impl_bounds
                }
                _ => continue,
            };
            if let Some(target) = into_target(bounds) {
                s.into_of.push((IntoSource::Value(variable), target));
            }
            if !generic_into {
                continue;
            }
            let mut items = bounds.iter()
                .filter(|b| {
                    let name = trait_name(b);
                    matches!(name, "IntoIterator" | "Iterator") && !prog.user_traits.contains(name)
                })
                .flat_map(|b| crate::ast_summary::assoc_bindings(b))
                .filter(|(name, _)| name == "Item");
            if let Some((_, TySyn::Named(item))) = items.next()
                && items.all(|(_, ty)| matches!(ty, TySyn::Named(name) if name == item))
                && let Some(target) = generic_bounds(&item).and_then(into_target)
            {
                s.into_of.push((IntoSource::IteratorItem(variable), target));
            }
        }
    }
    let callable_hint = opaque.and_then(crate::ast_summary::opaque_callable_hint)
        .and_then(|ty| s.parse_ty(&ty));
    let expected = callable_hint.map(|ty| s.known(ty))
        .or_else(|| ret.filter(|ty| ordered_arguments || matches!(ty, Ty::Box(Ty::Dyn(_))) || matches!(body.stmts.last(),
            Some(Stmt::Expr(expr, false)) if s.opaque_method_syntax(expr)
        )).map(|_| s.ret));
    let tail = s.block_expected(body, expected);
    let ret = s.ret;
    s.unify(tail, ret);
    for (left, right) in std::mem::take(&mut s.open_assign_ops) {
        let root = s.find(left) as usize;
        if s.shape[root].is_none() && !s.int_lit[root] && !s.float_lit[root] {
            s.unify(left, right);
        }
    }
    // (the where clauses' Into targets before the `?`s' defaults: an async block's error type is then the target,
    // not the error of another `?` in it)
    for (source, result) in std::mem::take(&mut s.pred_intos) {
        let root = s.find(result) as usize;
        if s.shape[root].is_none()
            && let Some(target) = s.resolve(source).and_then(|t| s.pred_into_target(t))
        {
            let known = s.known(target);
            s.unify(result, known);
        }
    }
    for (result_error, error) in std::mem::take(&mut s.try_ret_defaults) {
        let root = s.find(result_error) as usize;
        if s.shape[root].is_none() && !s.int_lit[root] && !s.float_lit[root] {
            s.unify(result_error, error);
        } else {
            s.try_errs.push((error, result_error));
        }
    }
    if let Some(written) = opaque {
        s.constrain_opaque_return(ret, written);
    }
    for (array, tr) in std::mem::take(&mut s.array_receivers) {
        let root = s.find(array);
        let Some(Shape::Arr(element, n)) = s.shape[root as usize] else { continue };
        let len = if let Some(&v) = s.len_vars.get(&root) {
            let Some(Ty::Array(_, len)) = s.resolve(v) else { continue };
            len
        } else { n };
        if len >= crate::types::CONST_LEN_BASE { continue; }
        let mut candidates = prog.slice_impls.iter().filter(|(ty, name, _, _)| {
            *name == tr && matches!(ty, Ty::Array(_, n) if *n == len || *n >= crate::types::CONST_LEN_BASE)
        });
        if let (Some((Ty::Array(item, _), _, _, _)), None) = (candidates.next(), candidates.next())
            && !prog.has_param(**item)
        {
            let ty = s.known(**item);
            s.unify(element, ty);
        }
    }
    s.finish_box_try_into();
    s.finish_vec_into_conversions();
    s.finish_unsize();
    s.finish_pending_methods();
    s.finish_late_bounds();
    s.finish_open_bindings();
    s.s.finish_bound_hints(s.gen_root);
    s.finish_cow_borrows();
    s.finish_cow_collects();
    s.finish_cow_open_args();
    s.finish_collects();
    s.finish_sums();
    s.finish_assocs();
    if s.deferred_opaque.is_some() {
        s.finish_deferred_opaque(false);
    }
    if s.waiting_opaque.is_some() {
        s.finish_waiting_opaque();
    }
    s.finish_int_into_conversions();
    s.finish_adt_into_conversions();
    s.finish_result_overloads();
    s.finish_pending_methods();
    for (item, element) in std::mem::take(&mut s.extend_map_items) {
        s.extend_map_item(item, element);
    }
    for (pv, xv) in std::mem::take(&mut s.ptr_casts) {
        let p = s.find(pv);
        if s.shape[p as usize].is_some() || s.int_lit[p as usize] || s.float_lit[p as usize] {
            continue;
        }
        let x = s.find(xv);
        match s.shape[x as usize] {
            Some(Shape::Ref(_, i) | Shape::Ptr(_, i)) => s.unify(pv, i),
            Some(Shape::Known(Ty::Ref(_, i) | Ty::Ptr(_, i))) => {
                let k = s.known(*i);
                s.unify(pv, k);
            }
            // (casts are checked in the order they are written: one whose pointee nothing gives, `0 as *const _`,
            // is E0641 there, whatever a later cast would say (inference/order-dependent-cast-inference))
            _ => break,
        }
    }
    for (dst, error) in std::mem::take(&mut s.char_try_into) {
        if let Some(name) = s.resolve(dst).and_then(crate::types::char_to_int_error) {
            if let Some(&id) = s.prog.struct_index.get(name) {
                let known = s.known(Ty::Struct(id));
                s.unify(error, known);
            }
        }
    }
    // (`MemoryLimit::Bytes(50_000_000.try_into().unwrap())` of a `NonZeroU64` field (gif): the literal is a u64)
    for (dst, source) in std::mem::take(&mut s.lit_try_into) {
        let literal = s.find(source);
        if s.shape[literal as usize].is_some() || !s.int_lit[literal as usize] {
            continue;
        }
        if let Some(Ty::Struct(sid)) = s.resolve(dst)
            && let base = s.prog.base_of(sid)
            && crate::prelude::unrenamed(&s.prog.structs[base as usize].name) == "NonZero"
            && s.prog.struct_item.get(base as usize).is_some_and(|&item| item >= s.prog.std_items_from)
            && let &[inner] = s.prog.structs[sid as usize].args.as_slice()
            && inner.is_int()
        {
            let known = s.known(inner);
            s.unify(source, known);
        }
    }
    for (dst, error, int_error, source) in std::mem::take(&mut s.int_try_into) {
        let converts = !["From", "Into", "TryFrom", "TryInto"].iter().any(|t| s.prog.user_traits.contains(*t))
            && s.resolve(source).zip(s.resolve(dst)).is_some_and(|(a, b)| a != b && s.prog.program_converts(a, b));
        if converts && let Some(&infallible) = s.prog.struct_index.get("Infallible") {
            let known = s.known(Ty::Struct(infallible));
            s.unify(error, known);
            continue;
        }
        let own = match s.resolve(dst) {
            Some(t @ Ty::Struct(sid)) if s.prog.struct_item.get(s.prog.base_of(sid) as usize).is_some_and(|&i| i < s.prog.prelude_from) => {
                s.prog.assoc_of(t, "Error")
            }
            // (into one of std's types by the prelude's impl of std's, `CString::new(t)?.try_into()` into a String:
            // that impl's error, where one impl converts the two)
            Some(t @ Ty::Struct(_)) => s.resolve(source).and_then(|src| s.prog.std_try_into_via_try_from(src, t)).map(|(_, _, error)| error),
            // (into a number or a char by the program's impl for it, `impl TryFrom<Sign> for u8`: that impl's error,
            // `let r: Result<u8, _> = sign.try_into()`)
            Some(t) => s.resolve(source)
                .filter(|src| !(src.is_int() || src.is_float() || matches!(src, Ty::Bool | Ty::Char)))
                .and_then(|src| s.prog.assoc_of_targs(t, "TryFrom", &[src], "Error")),
            _ => None,
        };
        let known = s.known(own.unwrap_or(Ty::Struct(int_error)));
        s.unify(error, known);
    }
    s.finish_try_errs();
    if s.deferred_opaque.is_some() {
        s.finish_deferred_opaque(true);
    }
    s.finish_gen_fns();
    s.finish_open_sums();
    if s.user && let Some((var, ty)) = s.recursive_assignment {
        let hole = s.find(var);
        let owner = s.find(ty);
        // An unsuffixed number still has a numeric fallback. Comparing its
        // raw pointer with a reference can probe the recursive shape.
        if s.shape[hole as usize].is_none() && !s.int_lit[hole as usize] && !s.float_lit[hole as usize]
            && s.s.occurs(hole, owner, 0)
        {
            // A tuple can close a cycle through a nested closure's input.
            // Report the tuple use which would contain its own type.
            if matches!(s.shape[owner as usize], Some(Shape::Adt(id, ..)) if prog.is_tuple(id)) {
                for &(site, v) in &s.exprs {
                    if s.s.find(v) != owner { continue }
                    // SAFETY: as below, recorded expressions live throughout inference.
                    let expr = unsafe { &*site };
                    if !matches!(expr, Expr::Tuple(_)) { continue }
                    let at = crate::parse::expr_pos(expr);
                    if at.line == 0 { continue }
                    s.ambiguity.get_or_insert_with(|| (at, "mismatched types: recursive type with infinite size (E0308)".into()));
                    break;
                }
            }
            let target = match s.shape[owner as usize] {
                Some(Shape::Ptr(m, _)) => Some(if m { "*mut _" } else { "*const _" }.to_owned()),
                Some(Shape::Adt(id, _, 1)) => Some(format!("{}<_>", prog.structs[id as usize].name)),
                _ => None,
            };
            if let Some(target) = target {
                for &(site, v) in &s.exprs {
                    if !s.s.occurs(hole, v, 0) { continue; }
                    // SAFETY: as below, recorded expressions are kept through inference.
                    let expr = unsafe { &*site };
                    if matches!(expr, Expr::Path(..)) { continue; }
                    let at = crate::parse::expr_pos(expr);
                    if at.line == 0 { continue; }
                    s.ambiguity.get_or_insert_with(|| (at, format!("overflow assigning `_` to `{target}` (E0275)")));
                    break;
                }
            }
        }
    }
    // An argument that never evaluates only supplies a fallback.
    // Later uses of the aggregate have priority.
    for elem in std::mem::take(&mut s.diverging_arguments) {
        let root = s.find(elem) as usize;
        if s.shape[root].is_none() && !s.int_lit[root] && !s.float_lit[root] {
            s.shape[root] = Some(Shape::Known(Ty::Never));
        }
    }
    if let Some(unary) = s.unary_sum.take() {
        s.ambiguity = Some(unary);
    }
    for (id, args) in std::mem::take(&mut s.pending_trait_calls) {
        let sig = &prog.sigs[id as usize];
        let Some(receiver) = s.resolve(args[0]) else { continue };
        let Some(tr) = sig.trait_of.as_deref() else { continue };
        let holes = vec![Ty::Param(crate::program::HOLE); sig.generics.len() - 1];
        let Some(types) = prog.tdb.infer_bound_args(prog, receiver, tr, &holes) else { continue };
        let mut vars = std::iter::once(receiver).chain(types).map(|ty| Some(s.known(ty))).collect();
        for (&param, &arg) in sig.params.iter().zip(&args).skip(1) {
            let formal = s.known_g(param, &mut vars);
            s.unify_argument(arg, formal);
        }
    }
    for (l, r) in std::mem::take(&mut s.pending_assignments) {
        s.unify_assigned(l, r);
    }
    for (v, pos) in std::mem::take(&mut s.open_constructors) {
        if s.resolve(v).is_none() {
            s.ambiguity.get_or_insert_with(|| (pos, "type annotations needed (E0282)".into()));
        }
    }
    // The repeat obligation is lazy. It cannot supply a missing
    // receiver type to method lookup earlier in the body.
    for (element, _) in std::mem::take(&mut s.repeat_copy) {
        s.copy_hint(element);
    }
    // Check after assignments have constrained the captured locals.
    // A closure stored in a field of its own capture would recursively
    // contain its type, even when the capture is by reference.
    let recursive_closure = std::mem::take(&mut s.whole_captures).into_iter().find_map(|(v, start, pos)| {
        let root = s.find(v);
        let count = s.clo_info[&start].1.len();
        (0..count).any(|k| {
            let capture = s.clo_info[&start].1[k];
            s.s.occurs(root, capture, 0)
        }).then_some(pos)
    });
    let marker_origin = std::mem::take(&mut s.marker_records).into_iter().find_map(|(v, pos)| {
        let root = s.find(v);
        if s.resolve(root).is_some() { return None; }
        s.open_calls.iter().find_map(|&(call, path)| s.s.occurs(root, call, 0).then_some((path, pos)))
    });
    let mut partial = crate::fxhash::FxMap::default();
    let array_origin = std::mem::take(&mut s.deferred_locals).into_iter().find_map(|(v, written, pos)| {
        let root = s.find(v);
        if written {
            partial.entry(root).or_insert(pos);
            return None;
        }
        let &first = partial.get(&root)?;
        s.resolve(root).is_none().then_some((first, pos))
    });
    let lets = std::mem::take(&mut s.lets);
    let r = s.resolve(ret);
    let ps = pvars.into_iter().map(|v| s.resolve(v)).collect();
    for v in std::mem::take(&mut s.try_outputs) {
        let root = s.find(v) as usize;
        if s.shape[root].is_none() && !s.int_lit[root] && !s.float_lit[root] {
            s.shape[root] = Some(Shape::Known(if prog.edition < 2024 { Ty::Unit } else { Ty::Never }));
        }
    }
    let mut out = LetTypes::default();
    let mut open = false;
    for (k, v) in lets {
        if let Some(t) = s.resolve(v) {
            out.insert(k, t);
        } else {
            open = true;
        }
    }
    let higher_ranked_origin = if s.user && open { higher_ranked_origin(&mut s) } else { None };
    // Each expression may have been inferred several times. Visit the
    // last occurrence first, even when it did not resolve. Parents are
    // normally recorded last, so their hashes populate the child memo.
    let recs = std::mem::take(&mut s.exprs);
    let mut seen = crate::fxhash::FxSet::with_capacity_and_hasher(recs.len(), Default::default());
    let mut texts = crate::fxhash::FxMap::with_capacity_and_hasher(recs.len(), Default::default());
    let mut memo = crate::fxhash::FxMap::with_capacity_and_hasher(recs.len(), Default::default());
    for (e, v) in recs.into_iter().rev() {
        if !seen.insert(e as usize) { continue; }
        let Some(t) = s.resolve(v) else { continue };
        // SAFETY: recorded expressions are in the live body or keep.
        let h = memo.get(&(e as usize)).copied().unwrap_or_else(|| expr_hash_memo(unsafe { &*e }, &mut memo));
        let previous = texts.entry(h).or_insert(Some(t));
        if *previous != Some(t) { *previous = None; }
    }
    let mut margs = MacroArgs::default();
    let keep = std::mem::take(&mut s.keep);
    let mut keep: Vec<Option<Vec<Expr>>> = keep.into_iter().map(Some).collect();
    for (&g, &ki) in &s.margs {
        if let Some(v) = keep[ki].take() {
            margs.insert(g, v);
        }
    }
    // (残りも返す: 型の記録はこれらのアドレスも指すので、コード生成の間に同じアドレスが別の式に使われないようにする。
    //  キーは小さい番号 (アドレスにはならない))
    for (i, v) in keep.into_iter().enumerate() {
        if let Some(v) = v {
            margs.insert(i, v);
        }
    }
    let mut future_operand_hints = crate::fxhash::FxMap::default();
    for (site, operand) in std::mem::take(&mut s.future_operands) {
        if let Some(hint) = s.open_future_operand(operand) {
            future_operand_hints.insert(site, hint);
        } else {
            future_operand_hints.remove(&site);
        }
    }
    let bound_calls = s.rigid_calls.take().filter(|calls| !calls.is_empty()).map(|calls| {
        let mut kept = crate::program::BoundCalls::default();
        let mut untold = Vec::new();
        for (at, hash, name, receiver) in calls {
            let Some(t) = s.resolve(receiver) else { continue };
            let declaring = prog.bound_declaring(t, &name);
            // (a call inferred twice at two types, a macro's: neither)
            let previous = kept.entry((at, hash)).or_insert_with(|| declaring.clone());
            let differs = *previous != declaring;
            if differs { *previous = None; }
            if differs || !prog.guesses_bound(&name) { untold.push((at, hash)); }
        }
        // (that a call is no bound's method, only where one type tells it, for a name whose calls are guessed)
        for key in untold {
            if kept.get(&key).is_some_and(Option::is_none) { kept.remove(&key); }
        }
        Box::new(kept)
    });
    let texts = TextTypes {
        bound_calls,
        future_operand_hints: (!future_operand_hints.is_empty()).then(|| Box::new(future_operand_hints)),
        types: texts,
        path_to_owned: s.path_to_owned_calls,
        path_callbacks: s.path_callbacks,
        path_captures: s.path_captures,
        path_ops: s.path_ops,
        as_ref_text_results: s.as_ref_text_results,
        os_string_calls: s.os_texts.map_or_else(Box::default, |hints| hints.calls.into_boxed_slice()),
        opaque_call_types: s.opaque_call_types,
        open_integer_calls: s.open_integer_calls,
        closure_param_bounds: s.closure_param_bounds,
        ambiguity: s.ambiguity,
        higher_ranked_origin,
        recursive_closure,
        marker_origin,
        array_origin,
    };
    ((out, r, ps), margs, texts, s.ambiguous_numeric)
}

/// A pattern's identifier that may name a constant or a unit struct, not a binding: one that starts in upper case, as
/// written or after its modules (`serde_core__de__ignored_any__IgnoredAny`, the name a path through modules or
/// another crate's item has)
fn item_like_name(n: &str) -> bool {
    let b = n.as_bytes();
    if b.first().is_some_and(u8::is_ascii_uppercase) {
        return true;
    }
    // (what follows the last `__`; a loop over the bytes: this is asked of every binding)
    for i in (2..b.len()).rev() {
        if b[i - 1] == b'_' && b[i - 2] == b'_' {
            return b[i].is_ascii_uppercase();
        }
    }
    false
}

/// A remaining hole in a wrapper can come from a higher-ranked predicate.
/// Trace only unique impls, and use this to refine an existing inference
/// failure, never to decide whether a program type checks.
fn higher_ranked_origin(s: &mut Inf<'_>) -> Option<(crate::parse::Pos, String)> {
    let p = s.s.prog;
    if p.user_traits.is_empty() { return None }
    for &(site, v) in &s.exprs {
        // SAFETY: recorded expressions belong to the body or Inf::keep.
        let expr = unsafe { &*site };
        match expr {
            Expr::Call(f, args) => {
                let Expr::Path(None, path) = &**f else { continue };
                let Some(id) = p.fn_by_p(&PPath::of(path), s.s.self_sid) else { continue };
                let sig = &p.sigs[id as usize];
                for (&ty, arg) in sig.params.iter().zip(args) {
                    let Ty::Param(i) = ty else { continue };
                    let Some((_, bounds)) = sig.generics.get(i as usize) else { continue };
                    for bound in bounds {
                        let Some((tr, arg_ty)) = bound.split_once('<') else { continue };
                        let Some(rest) = arg_ty.trim_start().strip_prefix('&') else { continue };
                        let Some(lt) = rest.split_whitespace().next() else { continue };
                        if !lt.starts_with('\'') || matches!(lt, "'static" | "'_")
                            || sig.regions.as_ref().is_some_and(|r| r.lts.iter().any(|l| l == lt)) { continue }
                        let tr = tr.trim();
                        let Some(&(_, var)) = s.exprs.iter().rev().find(|(ptr, _)| std::ptr::eq(*ptr, arg)) else { continue };
                        if tied_trait_argument(&mut s.s, tr, var, 0) {
                            return Some((crate::parse::expr_pos(expr), format!("implementation of `{tr}` is not general enough")));
                        }
                    }
                }
            }
            Expr::MethodCall(_, method, _, _, span) if !p.assoc_regions.is_empty() && !p.assoc_param_fn_bounds.is_empty() => {
                let Some((base, start, len)) = inferred_struct(&mut s.s, v) else { continue };
                if len == 0 { continue }
                let name = &p.structs[base as usize].name;
                for (id, preds) in &p.fn_preds {
                    if p.names[*id as usize].rsplit("::").next() != Some(method.as_str()) { continue }
                    for (ty, _, bounds) in preds {
                        let TySyn::Ref(true, ty) = ty else { continue };
                        if !matches!(&**ty, TySyn::App(n, _) if n == name) { continue }
                        for tr in bounds {
                            if requires_fixed_item(&mut s.s, tr, base, start, len) {
                                return Some((span.at, format!("the method `{method}` exists, but its trait bounds were not satisfied (E0599)")));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn inferred_struct(s: &mut Solver<'_>, v: u32) -> Option<(u32, u32, u32)> {
    let root = s.find(v);
    match s.shape[root as usize] {
        Some(Shape::Adt(base, start, len)) => Some((base, start, len)),
        Some(Shape::Known(Ty::Struct(id))) if s.prog.structs[id as usize].args.is_empty() => Some((s.prog.base_of(id), 0, 0)),
        _ => None,
    }
}

fn wrapper_impl<'p>(p: &'p Program, tr: &str, base: u32, borrowed: bool) -> Option<(&'p crate::traits::Clause, u32)> {
    let mut matches = p.tdb.clauses.get(tr)?.iter().filter_map(|c| {
        let ty = c.self_ty?;
        let ty = if borrowed { let Ty::Ref(true, t) = ty else { return None }; *t } else { ty };
        let Ty::Struct(id) = ty else { return None };
        (p.base_of(id) == base).then_some((c, id))
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn wrapper_arg(s: &Solver<'_>, id: u32, start: u32, len: u32, ty: Ty) -> Option<u32> {
    let i = s.prog.structs[id as usize].args.iter().position(|&t| t == ty)?;
    (i < len as usize).then(|| s.adt_args[start as usize + i])
}

// A single fixed Self cannot supply Tr<&'a T> for every 'a if the
// impl equates 'a with a region in Self. Follow forwarding predicates.
fn tied_trait_argument(s: &mut Solver<'_>, tr: &str, v: u32, depth: usize) -> bool {
    if depth > 32 { return false }
    let Some((base, start, len)) = inferred_struct(s, v) else { return false };
    let Some((c, id)) = wrapper_impl(s.prog, tr, base, false) else { return false };
    match c.args.as_deref() {
        Some([Ty::Ref(..)]) => c.head.as_ref().is_some_and(|h| {
            h.trait_args.first().and_then(|a| a.first())
                .is_some_and(|r| (*r as usize) < h.lts.len() && h.self_slots.contains(r))
        }),
        Some([Ty::Param(_)]) => c.body.iter().any(|pred| {
            pred.tr == tr && pred.args == c.args && matches!(pred.ty, Ty::Param(_))
                && wrapper_arg(s, id, start, len, pred.ty).is_some_and(|inner| tied_trait_argument(s, tr, inner, depth + 1))
        }),
        _ => false,
    }
}

// A predicate for<'r> &'r mut S: Tr<Item = T> fixes T outside
// the binder. An identity callback preserves a borrow from S.
fn requires_fixed_item(s: &mut Solver<'_>, tr: &str, base: u32, start: u32, len: u32) -> bool {
    let Some((c, id)) = wrapper_impl(s.prog, tr, base, true) else { return false };
    for pred in &c.body {
        let Ty::Ref(true, inner) = pred.ty else { continue };
        if pred.tr != tr || !pred.hr.as_deref().is_some_and(|(_, lts)| !lts.is_empty()) { continue }
        let Some(source) = wrapper_arg(s, id, start, len, *inner) else { continue };
        for (name, ty) in &pred.eqs {
            if matches!(ty, Ty::Param(_)) && lending_item(s, tr, name, source, 0) { return true }
        }
    }
    false
}

fn lending_item(s: &mut Solver<'_>, tr: &str, name: &str, var: u32, depth: usize) -> bool {
    if depth > 32 { return false }
    let Some((base, start, len)) = inferred_struct(s, var) else { return false };
    let p = s.prog;
    let Some((c, id)) = wrapper_impl(p, tr, base, true) else { return false };
    let Some(i) = p.assocs.iter().position(|a| a.name == name && a.trait_name == tr && Some(a.self_ty) == c.self_ty) else {
        return false;
    };
    let item = p.assocs[i].value;
    if matches!(item, Ty::Ref(..)) {
        return p.assoc_regions.get(&(i as u32)).is_some_and(|(result, input, _, _)| {
            input.first().is_some_and(|r| result.first() == Some(r) && c.head.as_ref().is_some_and(|h| (*r as usize) < h.lts.len()))
        });
    }
    // The callback returns the impl's Item and consumes the projection
    // of the nested source. Compare resolved binders, not their spelling.
    for &(f, ref params, output) in p.assoc_param_fn_bounds.get(&(i as u32)).into_iter().flatten() {
        let Some([Ty::Assoc(input)]) = params.as_deref() else { continue };
        let Ty::Ref(true, source) = input.base else { continue };
        if output != item || input.name != name || !c.body.iter().any(|pred| pred.tr == tr && pred.ty == input.base) {
            continue;
        }
        let Some(var) = wrapper_arg(s, id, start, len, Ty::Param(f)) else { continue };
        let root = s.find(var);
        let Some(Shape::Clo(at, 1)) = s.shape[root as usize] else { continue };
        let arg = s.find(s.adt_args[at as usize]);
        if arg == s.find(s.adt_args[at as usize + 1]) && matches!(s.shape[arg as usize], Some(Shape::Ref(..)))
            && let Some(inner) = wrapper_arg(s, id, start, len, *source)
            && lending_item(s, tr, name, inner, depth + 1) { return true }
    }
    false
}

impl Inf<'_> {
    /// Merge an array reference and a slice reference at a control-flow join.
    fn branch_slice_meet(&mut self, a: u32, b: u32, array_lengths_agree: &mut bool) -> Option<u32> {
        if !*array_lengths_agree {
            return None;
        }
        let a_root = self.find(a);
        let b_root = self.find(b);
        let (Some(Shape::Ref(a_mut, a_inner)), Some(Shape::Ref(b_mut, b_inner))) =
            (self.shape[a_root as usize], self.shape[b_root as usize])
        else {
            return None;
        };
        let a_inner = self.find(a_inner);
        let b_inner = self.find(b_inner);
        let (array_element, slice_element, slice) = match (self.shape[a_inner as usize], self.shape[b_inner as usize]) {
            (Some(Shape::Arr(arr, _)), Some(Shape::Slc(slc))) if a_mut || !b_mut => (arr, slc, b),
            (Some(Shape::Slc(slc)), Some(Shape::Arr(arr, _))) if b_mut || !a_mut => (arr, slc, a),
            (Some(Shape::Arr(_, n)), Some(Shape::Arr(_, m))) => {
                // A later slice cannot retroactively make two incompatible array arms agree.
                *array_lengths_agree = n == m;
                return None;
            }
            _ => return None,
        };
        self.unify(array_element, slice_element);
        Some(slice)
    }

    /// Where an if's two branches meet when one is a reference to a std owner of an unsized value and the other one
    /// to that value (`&String` / `&Arc<str>` / `&Box<str>` beside `&str`, `&Vec<T>` beside `&[T]`), in either
    /// order: the unsized one, by deref coercion (rustc's CoerceMany)
    fn deref_unsized_meet(&mut self, a: u32, b: u32) -> Option<u32> {
        // (a cheap look first: both are references, as the shapes say; it is asked of every if with an else)
        let is_ref = |this: &mut Self, v: u32| {
            let r = this.find(v);
            matches!(this.shape[r as usize], Some(Shape::Ref(..) | Shape::Known(Ty::Ref(..))))
        };
        if !is_ref(self, a) || !is_ref(self, b) {
            return None;
        }
        let (ta, tb) = (self.resolve(a)?, self.resolve(b)?);
        if deref_unsized_coerces(self.prog, ta, tb) {
            return Some(b);
        }
        deref_unsized_coerces(self.prog, tb, ta).then_some(a)
    }

    fn finish_cow_borrows(&mut self) {
        for (result, argument, variant, constructor) in std::mem::take(&mut self.cow_borrows) {
            let sid = match self.resolve(result) {
                Some(ty @ Ty::Struct(_)) => self.prog.specialized_cow_variant(constructor, Some(ty)),
                _ => None,
            }
            .or_else(|| self.resolve(argument).and_then(|arg| self.prog.cow_variant_from_arg(constructor, variant, None, arg, true)))
            .unwrap_or(constructor);
            let inferred = self.adt_ctor(sid, Some(variant), vec![("0".to_string(), argument)]);
            self.unify(result, inferred);
        }
    }

    fn finish_cow_collects(&mut self) {
        for (result, collection, variant) in std::mem::take(&mut self.cow_collects) {
            let cow = self.prog.struct_index["Cow"];
            let string_cow = self.prog.struct_index["__CowStr"];
            let string = self.prog.struct_index.get("String").copied().map(Ty::Struct);
            let base = match self.resolve(result) {
                Some(Ty::Struct(id)) if id == string_cow => string_cow,
                Some(Ty::Struct(id)) if self.prog.base_of(id) == cow => cow,
                _ if self.resolve(collection).is_some_and(|ty| Some(ty) == string) => string_cow,
                _ => cow,
            };
            let inferred = self.adt_ctor(base, Some(variant), vec![("0".to_string(), collection)]);
            self.unify(result, inferred);
        }
    }

    fn finish_cow_open_args(&mut self) {
        for (result, argument, variant) in std::mem::take(&mut self.cow_open_args) {
            self.build_cow_open_arg(result, argument, variant);
        }
    }

    /// (once a call has typed the local, before a method of the Cow it returns is looked up: `v("b").into_owned()`)
    fn settle_cow_open_args(&mut self) {
        let open = std::mem::take(&mut self.cow_open_args);
        for (result, argument, variant) in open {
            let r = self.find(result) as usize;
            if self.shape[r].is_some() || self.resolve(argument).is_some() {
                self.build_cow_open_arg(result, argument, variant);
            } else {
                self.cow_open_args.push((result, argument, variant));
            }
        }
    }

    fn build_cow_open_arg(&mut self, result: u32, argument: u32, variant: usize) {
        let cow = self.prog.struct_index["Cow"];
        // (the representation the Cow's uses fixed, else the one its argument as the calls typed it selects)
        let root = self.find(result) as usize;
        let fixed = match self.shape[root] {
            Some(Shape::Known(Ty::Struct(id)) | Shape::Adt(id, _, _)) => Some(id),
            _ => None,
        }
        .filter(|&id| {
            let base = self.prog.base_of(id);
            base == cow
                || matches!(self.prog.structs[base as usize].name.as_str(), "__CowStr" | "__CowSized" | "__CowOwned" | "__CowPath" | "__CowOsStr")
        });
        let base = fixed
            .or_else(|| self.resolve(argument).and_then(|arg| self.prog.cow_variant_from_arg(cow, variant, None, arg, true)))
            .unwrap_or(cow);
        let inferred = self.adt_ctor(base, Some(variant), vec![("0".to_string(), argument)]);
        self.unify(result, inferred);
    }

    /// 書かれた型 (`Self` は env から)
    fn parse_ty(&self, t: &PTy) -> Option<Ty> {
        let ts = crate::ast_types::tysyn(t, Some(&TySyn::Named("Self".into()))).ok()?;
        // (a parameter's projection by its bound's trait and arguments, as typeck reads the body's types)
        let root = self.gen_root.or_else(|| self.clo_root.map(|root| root.0));
        let qualified = root.and_then(|f| self.prog.qualify_body_projections(&ts, &self.prog.sigs.get(f as usize)?.generics));
        self.prog.resolve_env_edition(qualified.as_ref().unwrap_or(&ts), self.env, self.edition).ok()
    }

    fn strip_refs_ty(mut t: Ty) -> Ty {
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        t
    }

    fn variant_by(&self, p: &Path) -> Option<(u32, usize)> {
        self.prog.variant_by_p(&PPath::of(p), self.self_sid)
    }

    /// A match can unsize a boxed arm to another arm's trait object.
    fn boxed_trait_arm(&mut self, a: u32, b: u32) -> Option<u32> {
        let (ar, br) = (self.find(a), self.find(b));
        let (Some(Shape::Bx(ap)), Some(Shape::Bx(bp))) = (self.shape[ar as usize], self.shape[br as usize]) else { return None };
        Some(if self.box_object_target(ap, bp)? == ap { a } else { b })
    }

    /// The variants in a match can select the destination of a concrete `From` conversion.
    fn match_into_type(&mut self, mut scrutinee: &Expr, arms: &[crate::parse::Arm], mark: usize) -> Option<Ty> {
        while let Expr::Paren(inner) = scrutinee {
            scrutinee = inner;
        }
        let Expr::MethodCall(receiver, method, generics, args, _) = scrutinee else { return None };
        if method != "into" || !generics.is_empty() || !args.is_empty()
            || self.prog.user_traits.contains("Into") || self.prog.user_traits.contains("From")
            || !self.prog.user_trait_methods(method).is_empty()
        {
            return None;
        }
        let receiver_id = receiver.as_ref() as *const Expr as usize;
        let source_var = self.lets[mark..].iter().rev().find(|&&(expr, _)| expr == receiver_id)?.1;
        let source = self.resolve(source_var)?;
        let receiver_base = Self::strip_refs_ty(source);
        // Leave ordinary method lookup in charge of receivers that can reach another `into`.
        if matches!(receiver_base, Ty::Box(_))
            || matches!(receiver_base, Ty::Struct(sid) if self.prog.self_method(sid, method).is_some() || self.prog.has_deref(sid))
            || self.prog.impl_targs.get("Into").into_iter().flatten().any(|(input, _, n)| {
                self.prog.match_ty_exact(*input, source, &mut vec![None; *n])
            })
        {
            return None;
        }
        let prog = self.prog;
        let family = |sid| {
            let base = prog.base_of(sid);
            if prog.struct_index.get("__CowStr") == Some(&base) {
                prog.struct_index.get("Cow").copied().unwrap_or(base)
            } else {
                base
            }
        };
        let enum_id = arms.iter().find_map(|arm| match &arm.pat {
            Pat::TupleStruct(path, _) | Pat::Struct(path, ..) | Pat::Path(path) => self.variant_by(path).map(|(sid, _)| family(sid)),
            _ => None,
        })?;
        if matches!(source, Ty::Struct(sid) if family(sid) == enum_id) {
            return None;
        }
        let mut found = None;
        for &id in prog.fns_named("from")? {
            let sig = &prog.sigs[id as usize];
            let (Ty::Struct(sid), [input]) = (sig.ret, sig.params.as_slice()) else { continue };
            if sig.impl_trait.as_deref() != Some("From") || sig.self_ty != Some(sig.ret) || family(sid) != enum_id {
                continue;
            }
            if sig.is_generic() && prog.match_ty_exact(*input, source, &mut vec![None; sig.generics.len()]) {
                return None;
            }
            if *input == source {
                if found.is_some_and(|other| other != sig.ret) {
                    return None;
                }
                found = Some(sig.ret);
            }
        }
        found
    }

    /// A variant of the value's enum that a fn's `use E::*` brings in over a type of that name the module imports
    /// (regex-automata's `PatternID { ref err, what }` of DeserializeErrorKind, `Look(ref look)` of HirKind): the
    /// path, one name, is the variant's or the type's whose flattened name ends with it
    fn variant_of_value(&mut self, p: &Path, v: u32) -> Option<(u32, usize)> {
        let [seg] = &p.segs[..] else { return None };
        let Some(Ty::Struct(x)) = self.resolve(v) else { return None };
        self.prog.structs[x as usize].variants.iter().position(|vd| !vd.fields.is_empty() && crate::program::names_variant(&seg.name, &vd.name)).map(|vi| (x, vi))
    }

    /// The type of `T::C`, a non-generic type's associated const (`StateID::ZERO`), where it is a struct's of the
    /// program's and names no parameter, or a number, bool or char (`State::BIT_BUF_SIZE: u8`, whose
    /// `.div_ceil(8)` is u8's, not an integer literal's i32 (zlib-rs))
    fn assoc_const_ty(&self, segs: &[&str]) -> Option<Ty> {
        let [.., owner, member] = segs else { return None };
        if owner.is_empty() || !self.prog.const_by_last.contains_key(*member) && !member.contains('#') {
            return None;
        }
        let ci = self.assoc_const_index(segs)?;
        let t = self.prog.consts[ci as usize].ty;
        (matches!(t, Ty::Struct(_) | Ty::Bool | Ty::Char) || t.is_int() || t.is_float()).then_some(t).filter(|&t| !self.prog.has_param(t))
    }

    /// The const `T::C` names: the type's own, or else the default of the one trait among its impls that has a const of
    /// the name (`S::C` with `trait Tr { const C: u8 = 6; } impl Tr for S {}`, as rustc's lookup finds it)
    fn assoc_const_index(&self, segs: &[&str]) -> Option<u32> {
        let [.., ty, c] = segs else { return None };
        if let Some(&ci) = self.prog.const_index.get(format!("{ty}::{c}").as_str()) {
            return Some(ci);
        }
        if !self.prog.const_by_last.contains_key(*c) {
            return None;
        }
        // (through an alias of the type, `R10p19::RADIX` of `type R10p19 = RADIX_10p19_u64;` (bigdecimal): the type's)
        let named;
        let ty = if self.prog.aliases.contains_key(*ty) {
            named = self.prog.prim_of_name(ty);
            if let Some(&ci) = self.prog.const_index.get(format!("{named}::{c}").as_str()) {
                return Some(ci);
            }
            named.as_str()
        } else {
            ty
        };
        let base = self.prog.base_of(*self.prog.struct_index.get(ty)?);
        let mut found = None;
        for (sid, tr) in &self.prog.impls {
            if *sid == base && let Some(&ci) = self.prog.const_index.get(format!("{tr}::{c}").as_str()) {
                if found.is_some_and(|f| f != ci) {
                    return None;
                }
                found = Some(ci);
            }
        }
        found
    }

    /// The type of a constant written as a path pattern past a type, `D::C` / `Self::C` (an impl's or a trait impl's
    /// associated const), `u8::MAX` / `char::MAX` (a primitive's) or `std::u8::MAX`: the scrutinee has that type, as
    /// rustc's, so `let n = 3; match n { D::C => .. }` with `const C: u8` makes n a u8 and not the literal's i32. (A
    /// type parameter's, `X::C`, is rustc's E0158 and is left alone.)
    fn pattern_const_ty(&self, p: &Path) -> Option<Ty> {
        if p.segs.len() < 2 || !p.segs.iter().all(|seg| seg.fn_args.is_none()) || !p.segs.last()?.args.is_empty() {
            return None;
        }
        // (`W::<u8>::C`, with type arguments: the const of one impl only, `impl W<u8> { const C: u8 }`; of more
        // (`impl W<u16> { const C: u16 }` beside it) the arguments choose, and it is left alone)
        if p.segs.iter().any(|seg| !seg.args.is_empty()) {
            let segs: Vec<&str> = p.segs.iter().map(|s| s.name.as_str()).collect();
            let ci = self.assoc_const_index(&segs).filter(|ci| !self.prog.const_group.contains_key(ci))?;
            let t = self.prog.consts[ci as usize].ty;
            return (t.is_int() || matches!(t, Ty::Bool | Ty::Char)).then_some(t);
        }
        if let Some(ci) = self.prog.std_const(p) {
            let t = self.prog.consts[ci as usize].ty;
            return (!self.prog.has_param(t)).then_some(t);
        }
        let mut segs: Vec<&str> = p.segs.iter().map(|s| s.name.as_str()).collect();
        if segs.len() > 2 && matches!(segs[0], "std" | "core") && Ty::prim(segs[1]).is_some() {
            segs.remove(0);
        }
        if segs.len() == 2 {
            let prim = Ty::from_suffix(segs[0]).or(if segs[0] == "char" { Some(Ty::Char) } else { None });
            if let Some(t) = prim {
                return match segs[1] {
                    "BITS" if t != Ty::Char => Some(Ty::U32),
                    c if c != "BITS" && crate::program::prim_assoc_const(t, c).is_some() => Some(t),
                    _ => None,
                };
            }
            if matches!(segs[0], "f32" | "f64") && matches!(segs[1], "MIN" | "MAX" | "EPSILON" | "MIN_POSITIVE" | "INFINITY" | "NEG_INFINITY") {
                return Some(if segs[0] == "f32" { Ty::F32 } else { Ty::F64 });
            }
            if segs[0] == "Self" {
                let it = self.env.self_ty.filter(|&t| !self.prog.has_param(t))?;
                let &ci = self.prog.const_index.get(format!("{}::{}", self.prog.tn(it), segs[1]).as_str())?;
                let t = self.prog.consts[ci as usize].ty;
                return (matches!(t, Ty::Struct(_) | Ty::Bool | Ty::Char) || t.is_int() || t.is_float()).then_some(t).filter(|&t| !self.prog.has_param(t));
            }
        }
        self.assoc_const_ty(&segs)
    }

    fn struct_by(&self, p: &Path) -> Option<u32> {
        self.prog.struct_by_p(&PPath::of(p), self.self_sid)
    }

    /// A pattern's path that writes type arguments (`P::<u16>(x, _)`): the value it matches is of that instance
    fn pat_turbofish(&mut self, v: u32, p: &Path, sid: u32) {
        // (a value of another instance (`S::<u16>(_)` matching `S(1u8)`) is then a mismatch where it is built)
        if p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(_) | GArg::Const(_)))) {
            if let Some(t) = self.variant_turbofish(p, sid) {
                self.unify_written(v, t);
            }
        }
    }

    /// v is the type t the program writes (a turbofish): t is its representative, whatever v's arguments are
    fn unify_written(&mut self, v: u32, t: Ty) {
        let k = self.known(t);
        self.written += 1;
        self.unify(v, k);
        self.written -= 1;
    }

    /// The struct a path with a turbofish on its last segment names (`S::<u32>`)
    fn struct_by_turbofish(&self, p: &Path) -> Option<u32> {
        let last = p.segs.last()?;
        if last.args.is_empty() || last.fn_args.is_some() {
            return None;
        }
        let mut pp = PPath::of(p);
        pp.segs.last_mut()?.args = false;
        self.prog.struct_by_p(&pp, self.self_sid)
    }

    /// The type of `<Q as Tr>::C`'s constant C: the one type every associated constant of that name has, when it
    /// names no type parameter
    fn qualified_const_ty(&self, p: &crate::parse::Path) -> Option<Ty> {
        let [.., last] = p.segs.as_slice() else { return None };
        if p.segs.len() < 2 || !last.args.is_empty() || last.fn_args.is_some() {
            return None;
        }
        let cs = self.prog.const_by_last.get(&last.name)?;
        let t = self.prog.consts[*cs.first()? as usize].ty;
        (cs.iter().all(|&c| self.prog.consts[c as usize].ty == t) && !self.prog.has_param(t)).then_some(t)
    }

    /// A fn named as a value (`f`, `S::new`): its fn pointer type
    fn fn_path_value(&mut self, p: &Path) -> u32 {
        // (`mem::transmute`, an intrinsic: no fn pointer type of its own (Solver::intrinsic_vals))
        // (std's own fn first, as the code generator takes it: `u16::from_le_bytes` beside num-traits' `impl FromBytes
        // for u16`, whose fn of the name takes a reference (gif))
        let id = self.prog.box_fn_value(p, self.clo_root.map(|r| r.0)).or_else(|| self.fn_by(p));
        // (a trait's provided fn without self through a type's path, `.map(Vec::<u8>::twice)`, also of a generic type
        // written without its arguments whose one impl's instance is its Self, `.map(Vec::twice)` of `impl ByteVec for
        // Vec<u8>` (Program::sole_impl_owner): its pointer type, where its signature does not name Self)
        if id.is_none() && !self.prog.user_traits.is_empty()
            && let Some(id) = self.provided_by_type_path(p)
            && let s = &self.prog.sigs[id as usize]
            && s.generics.len() == 1 && !s.has_self
            && s.params.iter().chain([&s.ret]).all(|&ty| !self.prog.has_param(ty))
        {
            let f = FnTy { variadic: s.variadic, static_adt_output: s.static_adt_output(), foreign_abi: s.foreign_abi, is_unsafe: s.pointer_is_unsafe(), params: s.pointer_params().to_vec(), ret: s.ret };
            return self.known(Ty::Fn(intern_fn(f)));
        }
        if id.is_some_and(|id| self.prog.names[id as usize] == "__core_transmute") {
            let v = self.var();
            self.intrinsic_vals.push(v);
            return v;
        }
        // (`St::mk` of an impl for any type, or a provided fn: as `<St>::mk`)
        if id.is_none() && p.segs.len() >= 2 && !self.prog.user_traits.is_empty()
            && let Some(id) = self.provided_by_type_path(p)
            && let Some(owner) = self.prog.path_self(p, self.env)
            && let Some(value) = self.owned_fn_value(id, owner)
        {
            return value;
        }
        // A written owner such as Punctuated::<LitInt, Comma> can fix a parser's function type.
        if let Some(id) = id
            && p.segs.iter().rev().nth(1).is_some_and(|owner| !owner.args.is_empty())
            && let Some(solved) = self.written_owner_parameters(id, p)
            && let Some(types) = solved.into_iter().collect::<Option<Vec<_>>>()
            && types.iter().all(|&ty| !self.prog.has_param(ty))
        {
            let sig = &self.prog.sigs[id as usize];
            let params = sig.params.iter().map(|&ty| self.prog.subst(ty, &types)).collect();
            let ret = self.prog.subst(sig.ret, &types);
            return self.known(Ty::Fn(intern_fn(FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params, ret })));
        }
        if !self.env.params.is_empty() && p.segs.len() == 2
            && let Some(callback) = self.bound_fn_value(None, p)
        {
            return callback;
        }
        if let Some(id) = id
            && let Some(variables) = self.alias_owner_parameters(id, p, &[])
        {
            return self.fn_value_with_args(id, variables);
        }
        // (`T::from` as a value, a From impl's fn: which impl, or std's reflexive `From<T> for T`, is the one its
        // argument fits, `.map(String::from)` of Strings or of `&str`s. A `fn(?) -> T` whose parameter the call
        // through it gives, as a generic fn's value (gen_fn_value); acg picks the fn (fn_value_with_owner))
        if let Some(id) = id
            && let [_, .., member] = p.segs.as_slice()
            && member.name == "from" && member.args.is_empty()
            && !self.prog.user_traits.contains("From")
            && let signature = &self.prog.sigs[id as usize]
            && !signature.is_generic() && signature.params.len() == 1 && !self.prog.has_param(signature.ret)
            && match signature.impl_trait.as_deref() {
                Some(name) => name.split('<').next() == Some("From"),
                // (the prelude's String has its conversions as one fn of its own)
                None => self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
                    && matches!(signature.ret, Ty::Struct(s) if self.prog.structs[s as usize].name == "String"),
            }
        {
            let ret = signature.ret;
            let v = self.var();
            let (param, ret) = (self.var(), self.known(ret));
            self.gen_fns.push((v, id, Some((vec![param], ret))));
            return v;
        }
        if !self.prog.self_ty_groups.is_empty() && let Some(id) = id
            && self.prog.sigs[id as usize].impl_trait.is_some()
            && let Some((base, decl, _)) = self.prog.trait_item_overloads(id, p)
        {
            let owner = self.open_static_owner(base);
            if self.user && self.prog.sigs[id as usize].has_self {
                self.open_constructors.push((owner, p.pos));
            }
            let mut variables = vec![Some(owner)];
            let sig = &self.prog.sigs[decl as usize];
            let pointer = FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params: sig.pointer_params().to_vec(), ret: sig.ret };
            return self.known_g(Ty::Fn(intern_fn(pointer)), &mut variables);
        }
        match id {
            Some(id) if !self.prog.const_index.contains_key(&p.segs.last().unwrap().name)
                && {
                    let signature = &self.prog.sigs[id as usize];
                    !signature.is_generic()
                        || self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
                            && signature.params.iter().chain([&signature.ret]).all(|&ty| !self.prog.has_param(ty))
                } =>
            {
                let s = &self.prog.sigs[id as usize];
                let f = intern_fn(FnTy { variadic: s.variadic, static_adt_output: s.static_adt_output(), foreign_abi: s.foreign_abi, is_unsafe: s.pointer_is_unsafe(), params: s.pointer_params().to_vec(), ret: s.ret });
                self.known(Ty::Fn(f))
            }
            // (a free generic fn with every type argument written (`id::<&'static u32>`): its instance's
            // pointer type, so that a call through it knows its arguments' types)
            Some(id) if self.prog.sigs[id as usize].impl_of.is_none() && self.prog.sigs[id as usize].trait_of.is_none() => {
                let ng = self.prog.sigs[id as usize].generics.len();
                let ts: Option<Vec<Ty>> = p.segs.last().map(|sg| sg.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).map(|t| self.parse_ty(t)).collect()).unwrap_or(None);
                match ts.filter(|ts| ts.len() == ng && ng > 0 && ts.iter().all(|&t| !self.prog.has_param(t))) {
                    Some(ts) => {
                        let s = &self.prog.sigs[id as usize];
                        let f = intern_fn(FnTy { variadic: s.variadic, static_adt_output: s.static_adt_output(), foreign_abi: s.foreign_abi, is_unsafe: s.pointer_is_unsafe(), params: s.params.iter().map(|&t| self.prog.subst(t, &ts)).collect(), ret: self.prog.subst(s.ret, &ts) });
                        self.known(Ty::Fn(f))
                    }
                    None => self.gen_fn_value(id, p),
                }
            }
            Some(id) => self.gen_fn_value(id, p),
            // (`Info::default` as a value of a type with no fn of the name (a derive's Default, std's): a `fn() -> Info`,
            // as acg takes it (path_value))
            None if p.segs.len() == 2 && p.segs[1].name == "default" && p.segs[1].args.is_empty() => {
                let syn = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: p.segs[..1].to_vec(), pos: p.pos });
                match self.parse_ty(&syn).filter(|&t| !self.prog.has_param(t) && self.prog.implements(t, "Default")) {
                    Some(t) => self.known(Ty::Fn(intern_fn(FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe: false, params: vec![], ret: t }))),
                    None => self.var(),
                }
            }
            // (`PI` of `use std::f64::consts::PI;` (or of a glob of the module), a name nothing of the program's is: std's
            // f64, as acg reads it (float_const_name), so `(PI / 6.0).sin()` is an f64's method, not a `{float}`'s (E0689))
            None if p.segs.len() == 1 && !p.global && p.segs[0].args.is_empty() && std_float_const(&p.segs[0].name) => self.known(Ty::F64),
            None => self.var(),
        }
    }

    /// A generic fn named as a value with no type arguments written (`map(Path::new)`): a variable that a call through
    /// it gives the instance's types (Solver::gen_fns). A trait method's receiver also constrains its `Self`.
    fn gen_fn_value(&mut self, id: u32, p: &Path) -> u32 {
        let v = self.var();
        let sig = &self.prog.sigs[id as usize];
        // (a trait's fn without self whose only type parameter is Self, `Word::broadcast` of `fn broadcast(k: u16) ->
        // Self`: the calls through it, and where their results go, give Self (#2142))
        let static_self = sig.trait_of.is_some() && !sig.has_self && sig.generics.len() == 1;
        if sig.is_generic() && (sig.trait_of.is_none() || sig.has_self || static_self) && p.segs.iter().all(|s| s.args.is_empty()) {
            self.gen_fns.push((v, id, None));
        }
        v
    }

    /// Explicit type arguments on an inherent associated call constrain its impl parameters.
    fn constrain_written_owner(&mut self, id: u32, path: &Path) {
        let Some(types) = self.written_owner_parameters(id, path) else { return self.written_trait_arguments(id, path) };
        for (index, ty) in types.into_iter().enumerate() {
            if let Some(ty) = ty {
                // A later use can solve a hole in the written owner.
                let value = if self.prog.has_param(ty) { self.s.known_g(ty, &mut vec![]) } else { self.known(ty) };
                self.pre_pv.push((index, value));
            }
        }
    }

    /// The arguments written after a trait's name in the path of its method, `AsRef::<Path>::as_ref(x)`, whose result
    /// is then a `&Path` whatever x's other impls of the trait give: the declaration's parameters after Self (camino)
    fn written_trait_arguments(&mut self, id: u32, path: &Path) {
        let prog = self.prog;
        let Some(trait_name) = &prog.sigs[id as usize].trait_of else { return };
        let [.., owner, _] = path.segs.as_slice() else { return };
        let parameters = prog.trait_parameters(trait_name);
        let arguments = owner.args.iter().filter(|argument| !matches!(argument, GArg::Lifetime(_) | GArg::Bind(..)));
        if parameters.is_empty() || arguments.clone().count() != parameters.len() {
            return;
        }
        for (index, argument) in arguments.enumerate() {
            if let GArg::Ty(ty) = argument && crate::ast_types::bool_arg(ty).is_none() {
                let value = self.ty_var(ty);
                self.pre_pv.push((index + 1, value));
            }
        }
    }

    fn alias_owner_parameters(&mut self, id: u32, path: &Path, written: &[(usize, u32)]) -> Option<Vec<Option<u32>>> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let owner = sig.self_ty.or_else(|| sig.trait_of.as_ref().map(|_| Ty::Param(0)))?;
        let (alias, count) = prog.inferred_alias_self(path, self.env, self.edition).or_else(|| self.concrete_alias_owner(path))?;
        let mut parameters = vec![None; sig.generics.len()];
        for &(index, variable) in written {
            if let Some(parameter) = parameters.get_mut(index) {
                *parameter = Some(variable);
            }
        }
        let alias = self.known_g(alias, &mut vec![None; count]);
        let actual = self.known_g(owner, &mut parameters);
        self.unify(alias, actual);
        Some(parameters)
    }

    /// The type a non-generic alias of a generic type's instance names, as the owner of an associated fn called
    /// through it: typed-path's `type Utf8WindowsPath = Utf8Path<Utf8WindowsEncoding>`, whose `Utf8WindowsPath::new(s)`
    /// gives the impl's `T`
    fn concrete_alias_owner(&self, path: &Path) -> Option<(Ty, usize)> {
        let prog = self.prog;
        let [prefix @ .., owner, _] = path.segs.as_slice() else { return None };
        if !owner.args.is_empty() || self.env.params.iter().any(|(parameter, _)| *parameter == owner.name) {
            return None;
        }
        if !prefix.is_empty() && prog.strip_mods_p(&PPath::of(path)).is_none_or(|p| p.segs.len() != 2) {
            return None;
        }
        prog.concrete_alias_instance(&owner.name, self.edition).map(|ty| (ty, 0))
    }

    fn written_owner_parameters(&self, id: u32, path: &Path) -> Option<Vec<Option<Ty>>> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        // (an impl's fn of a trait too, `W::<Uint<1>>::from(3)` of `impl<const N: usize> From<u64> for W<Uint<N>>`:
        // the impl the call picked is matched against the written owner the same way)
        if sig.has_self || sig.trait_of.is_some() {
            return None;
        }
        if let [.., owner, _] = path.segs.as_slice() && owner.args.is_empty()
            && prog.bare_alias_default_base(&owner.name).is_some()
        {
            return None;
        }
        let pattern = sig.self_ty?;
        let written = prog.path_self(path, self.env).filter(|&ty| params_are_holes(prog, ty))?;
        let mut solved = vec![None; sig.generics.len()];
        prog.match_ty_exact(pattern, written, &mut solved).then_some(solved)
    }

    /// The provided fn of a trait of the program's that the type a path names implements, `R64::put` of `trait Radix {
    /// fn put(n: &mut Self::Base) {..} }` and `impl Radix for R64 { type Base = u64; }`: the trait's declaration
    fn provided_by_type_path(&self, p: &Path) -> Option<u32> {
        let method = p.segs.last()?;
        if !method.args.is_empty() {
            return None;
        }
        // (or the one instance of a generic type written without its arguments that the trait's impls are for, bstr's
        // `Vec::from_path_lossy(path)` of `impl ByteVec for Vec<u8>` (Program::sole_impl_owner))
        let owner = self.prog.path_self(p, self.env).filter(|&ty| !self.prog.has_param(ty)).or_else(|| self.prog.sole_impl_owner(p, self.env))?;
        if let Some(id) = self.prog.wide_impl_fn(owner, None, &method.name, None) {
            return Some(id);
        }
        let id = match owner {
            Ty::Struct(sid) => match self.prog.default_method(sid, &method.name) {
                Some(id) => self.prog.scoped_type_fn(id, owner),
                // (of an impl for any type, `impl<T> Tr for T {}`)
                None => self.prog.trait_provided(owner, None, &method.name, None)?,
            },
            // (and a number's, `u16::one()`, or a box's: trait_provided)
            owner => self.prog.trait_provided(owner, None, &method.name, None)?,
        };
        let sig = &self.prog.sigs[id as usize];
        (sig.trait_of.as_ref().is_some_and(|tr| self.prog.user_traits.contains(tr.as_str())) && sig.has_body).then_some(id)
    }

    /// The fn that a qualified path names on the self type it writes, a type of any kind but a parameter (a struct, a
    /// tuple, an array, a number): `<(SectionKind, Vec<u8>)>::pem_slice_iter(pem)` of ureq, `<S as Obj>::one()`,
    /// `<[u8; 2]>::make(3)`. It is the type's own fn of that name (of the named trait's impl, where the path names a
    /// trait), or else the provided fn of the program's trait that the type implements (the named one), whose Self is
    /// the type (call's pre_pv). With argc arguments, where that is given. None where the type has type parameters, or nothing fits
    fn qualified_member(&self, q: &PTy, p: &Path, argc: Option<usize>) -> Option<(u32, Ty)> {
        use crate::program::PathTail;
        let (named, member) = match p.segs.as_slice() {
            [member] => (None, member),
            [tr, member] if tr.args.is_empty() => (Some(tr.name.as_str()), member),
            _ => return None,
        };
        // (not a projection's member, `<T as Tr>::Assoc::f()`, which the parser gives as `<<T as Tr>::Assoc>::f`)
        if p.global || !member.args.is_empty() || matches!(q, PTy::Path(Some(_), _)) {
            return None;
        }
        let prog = self.prog;
        let owner = self.parse_ty(q).filter(|&t| !prog.has_param(t))?;
        let base = |t: &str| t.split('<').next().unwrap_or(t).trim().path_tail().unwrap_or(t).to_string();
        let fits = |id: u32| argc.is_none_or(|n| prog.sigs[id as usize].params.len() == n);
        let own = match owner {
            Ty::Struct(sid) => prog.method(sid, &member.name),
            Ty::Ref(..) => None,
            t => prog.prim_method(t, &member.name),
        };
        // (of the fns of that name in impls for instances of the type, the one whose impl is for the type written:
        //  `<(u16, u16)>::make()` beside `impl Make for (u8, u8)`; none where two are)
        if let Some(own) = own {
            let mut group = prog.overloads.get(crate::program::overload_key(&prog.names[own as usize])).cloned().unwrap_or_default();
            if !group.contains(&own) {
                group.push(own);
            }
            let fit: Vec<u32> = group.into_iter().filter(|&id| {
                let sig = &prog.sigs[id as usize];
                let mut sol = vec![None; sig.generics.len()];
                fits(id)
                    && named.is_none_or(|tr| sig.impl_trait.as_deref().is_some_and(|t| base(t) == tr))
                    && sig.self_ty.is_some_and(|st| prog.match_ty(st, owner, &mut sol) && prog.arg_refs_agree(st, owner))
            }).collect();
            match fit.as_slice() {
                [id] => return Some((*id, owner)),
                [] => {}
                // (of two traits of one name, each in a module of its own, the one in scope)
                _ => return self.scoped_trait_impl(&fit).filter(|_| named.is_none()).map(|id| (id, owner)),
            }
        }
        if let Some(id) = prog.wide_impl_fn(owner, named, &member.name, argc) {
            return Some((id, owner));
        }
        let id = match (named, owner) {
            (None, Ty::Struct(sid)) => prog.default_method(sid, &member.name).filter(|&d| fits(d))?,
            _ => prog.trait_provided(owner, named, &member.name, argc)?,
        };
        let sig = &prog.sigs[id as usize];
        (sig.has_body && sig.trait_of.as_ref().is_some_and(|tr| prog.user_traits.contains(tr.as_str()))).then_some((id, owner))
    }

    fn fn_by(&self, p: &Path) -> Option<u32> {
        let Some(id) = self.prog.fn_by_p(&PPath::of(p), self.self_sid) else {
            return self.param_static_fn(p);
        };
        // (of inherent functions in impls for disjoint instances, the one of the self type the path names)
        Some(self.prog.fn_of_path_self(id, p, self.env))
    }

    /// `E::value_variants()` with E a type parameter of the instance inferred (`E` = a struct): the method of that
    /// struct's impls the path names, where exactly one of them is for it and its bounds hold
    fn param_static_fn(&self, p: &Path) -> Option<u32> {
        let [owner, member] = p.segs.as_slice() else { return None };
        if p.global || !owner.args.is_empty() {
            return None;
        }
        let ty = self.env.params.iter().find(|(g, _)| *g == owner.name)?.1;
        // (an impl for a reference, `impl<T: Tr> Tr for &T`: where the trait's declaration does not tell the result)
        if let Ty::Ref(..) = ty {
            let (decl, ..) = self.bound_static_fn(p).filter(|&(decl, ..)| self.rpitit_on_type(decl, ty))?;
            return self.prog.reference_impl_fn(ty, &member.name, self.prog.names[decl as usize].rsplit_once("::").map(|(tr, _)| tr));
        }
        let Ty::Struct(sid) = ty else { return None };
        if self.prog.is_placeholder(sid) {
            return None;
        }
        let id = self.prog.method(sid, &member.name)?;
        let overloads = self.prog.overloads.get(&self.prog.names[id as usize]);
        let fits: Vec<u32> = overloads.map(Vec::as_slice).unwrap_or(std::slice::from_ref(&id)).iter().copied().filter(|&id| {
            let sig = &self.prog.sigs[id as usize];
            let mut sol = vec![None; sig.generics.len()];
            sig.self_ty.is_some_and(|st| self.prog.match_ty(st, ty, &mut sol)) && self.prog.impl_bounds_hold(id, ty)
        }).collect();
        // (several of the same signature, as the fns of two traits' impls of one name, `String::json_schema` of
        // schemars' JsonSchema beside another trait's: any gives the types)
        let first = *fits.first()?;
        let same = |a: &crate::program::FnSig, b: &crate::program::FnSig| a.generics.is_empty() && b.generics.is_empty() && a.params == b.params && a.ret == b.ret;
        if fits.iter().all(|&other| same(&self.prog.sigs[first as usize], &self.prog.sigs[other as usize])) {
            return Some(first);
        }
        // (of other signatures, the one of the trait whose bound on the parameter declares the fn, `E::it(v)` with `E:
        // E1` of a type with E1's `it` and E2's (bound_static_fn))
        let (decl, _, _) = self.bound_static_fn(p)?;
        let base = |t: &str| t.split('<').next().unwrap_or(t).trim().rsplit("::").next().unwrap_or("").to_string();
        let tr = base(self.prog.names[decl as usize].rsplit_once("::")?.0);
        let mut of = fits.into_iter().filter(|&f| self.prog.sigs[f as usize].impl_trait.as_deref().is_some_and(|t| base(t) == tr));
        let one = of.next()?;
        of.next().is_none().then_some(one)
    }

    /// Whether id is a trait's declaration `fn f(..) -> impl Tr;` (its result a hidden associated type, or a placeholder;
    /// ast_summary) and owner, the type a parameter's path names it on, is a type of the program's, not a parameter
    /// or a placeholder: the result is that type's impl's
    fn rpitit_on_type(&self, id: u32, owner: Ty) -> bool {
        let sig = &self.prog.sigs[id as usize];
        let declared = sig.ret_from & (crate::types::OPAQUE_FROM | 1 << 63) == crate::types::OPAQUE_FROM;
        // (`-> Result<impl Tr, E>;`: the declaration's type stands as `()`, unlike the impl's method's)
        if sig.has_body || !declared && sig.ret != Ty::Unit || self.prog.has_param(owner) || self.prog.holds_placeholder(owner, 0) {
            return false;
        }
        let Some((tr, name)) = self.prog.names[id as usize].rsplit_once("::") else { return false };
        let opaque = |method: u32| self.prog.opaque_generic.contains_key(&method) || self.prog.sigs[method as usize].ret != Ty::Unit;
        match owner {
            Ty::Struct(sid) => declared || self.prog.method(sid, name).is_some_and(opaque),
            Ty::Ref(..) => self.prog.reference_impl_fn(owner, name, Some(tr)).is_some_and(|method| declared || opaque(method)),
            _ => false,
        }
    }

    /// An associated function supplied by a parameter's bound may have no method
    /// entry on its concrete type because the impl uses the trait's default.
    fn bound_static_fn(&self, path: &Path) -> Option<(u32, Ty, Vec<Ty>)> {
        self.bound_static_path(None, path)
    }

    // A trait bound supplies the parameter and return types of a callback
    // like T::array even when the owner is a primitive type. Leave a
    // method's own generic parameters to ordinary function item inference.
    fn bound_fn_value(&mut self, q: Option<&PTy>, p: &Path) -> Option<u32> {
        let (id, owner, args) = self.bound_static_path(q, p)?;
        let sig = &self.prog.sigs[id as usize];
        if sig.generics.len() != args.len() + 1 || self.rpitit_on_type(id, owner) {
            return None;
        }
        let vars = std::iter::once(owner).chain(args).map(|ty| Some(self.known(ty))).collect();
        Some(self.fn_value_with_args(id, vars))
    }

    /// The type of a program's fn that a qualified path names, as a value: `<S as Mk>::mk` in `x.unwrap_or_else(<S as
    /// Mk>::mk)` is a `fn() -> u8`
    fn qualified_fn_value(&mut self, q: &PTy, p: &Path) -> Option<u32> {
        let (id, owner) = self.qualified_member(q, p, None).filter(|&(id, _)| self.prog.is_user_fn(id))?;
        self.owned_fn_value(id, owner)
    }

    /// The type of fn id as a value, of an impl for owner or a trait's provided fn whose Self owner is
    fn owned_fn_value(&mut self, id: u32, owner: Ty) -> Option<u32> {
        let sig = &self.prog.sigs[id as usize];
        let mut sol = vec![None; sig.generics.len()];
        match sig.self_ty {
            Some(st) if sig.trait_of.is_none() => { self.prog.match_ty(st, owner, &mut sol); }
            _ => *sol.first_mut()? = Some(owner),
        }
        let vars = sol.into_iter().map(|t| t.filter(|&t| !self.prog.has_param(t)).map(|t| self.known(t))).collect();
        Some(self.fn_value_with_args(id, vars))
    }

    fn fn_value_with_args(&mut self, id: u32, mut vars: Vec<Option<u32>>) -> u32 {
        let sig = &self.prog.sigs[id as usize];
        let pointer = intern_fn(FnTy {
            variadic: sig.variadic,
            static_adt_output: sig.static_adt_output(),
            foreign_abi: sig.foreign_abi,
            is_unsafe: sig.pointer_is_unsafe(),
            params: sig.pointer_params().to_vec(),
            ret: sig.ret,
        });
        self.known_g(Ty::Fn(pointer), &mut vars)
    }

    fn bound_static_path(&self, q: Option<&PTy>, path: &Path) -> Option<(u32, Ty, Vec<Ty>)> {
        let [head, member] = path.segs.as_slice() else { return None };
        if path.global || !head.args.is_empty() || !member.args.is_empty() {
            return None;
        }
        let owner = match q {
            None => head,
            Some(PTy::Path(None, p)) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => &p.segs[0],
            _ => return None,
        };
        let ty = self.env.params.iter().find(|(name, _)| *name == owner.name)?.1;
        let root = self.gen_root.or_else(|| self.clo_root.map(|root| root.0))
            .or_else(|| self.clo_ctx.as_ref().map(|(root, _)| *root))?;
        let (_, bounds) = self.prog.sigs[root as usize].generics.iter().find(|(name, _)| *name == owner.name)?;
        let mut candidates = bounds.iter().filter_map(|bound| {
            let (name, arguments) = crate::ast_summary::bound_args(bound)?;
            if q.is_some() && (head.name != name || !arguments.is_empty()) { return None; }
            let matches = |&id: &u32| {
                let sig = &self.prog.sigs[id as usize];
                !sig.has_self && self.prog.names[id as usize].rsplit("::").next() == Some(&member.name)
            };
            if let Some(id) = self.prog.traits.get(&name).and_then(|ds| ds.iter().copied().find(matches)) {
                return Some((id, name, arguments));
            }
            // A method of an inherited bound needs its declaring trait's
            // arguments. Keep the method's own parameters open so later
            // uses of a destructured result can constrain the call.
            if !self.prog.trait_supers.contains_key(&name) { return None; }
            let mut inherited = self.prog.dyn_methods(&name).into_iter().filter(matches);
            let id = inherited.next()?;
            if inherited.next().is_some() { return None; }
            let owner = self.prog.sigs[id as usize].trait_of.as_ref()?;
            if self.prog.trait_parameters(owner).is_empty() {
                return Some((id, owner.clone(), vec![]));
            }
            let (_, rest) = bound.split_once('<').unwrap_or((bound, ""));
            let args = crate::program::written_type_args(rest.trim_end().strip_suffix('>').unwrap_or(rest));
            let written = self.prog.super_written(&name, &args, owner.rsplit("::").next()?)?;
            let (_, args) = crate::ast_summary::bound_args(&written)?;
            Some((id, owner.clone(), args))
        });
        let (id, name, arguments) = candidates.next()?;
        if candidates.next().is_some() || self.prog.trait_ngen.get(&name).copied().unwrap_or(1) != arguments.len() + 1 {
            return None;
        }
        let arguments = arguments.iter().map(|arg| self.prog.resolve_env_edition(arg, self.env, self.edition).ok()).collect::<Option<_>>()?;
        Some((id, ty, arguments))
    }

    /// `OM::Output::bind(f)`: the fn an associated type of a type parameter has by a bound the trait declares on it
    /// (`trait OutputMode { type Output: Mode; }`), as bound_static_fn. Only where generic associated types keep their
    /// arguments: the result is the declaration's, `<OM::Output as Mode>::Output<T>`, whose T an impl's may not name
    #[cold]
    fn projection_static_fn(&self, path: &Path) -> Option<(u32, Ty, Vec<Ty>)> {
        let [owner, assoc, member] = path.segs.as_slice() else { return None };
        if path.global || path.segs.iter().any(|s| !s.args.is_empty()) || !self.env.params.iter().any(|(name, _)| *name == owner.name) {
            return None;
        }
        let root = self.gen_root.or_else(|| self.clo_root.map(|root| root.0))
            .or_else(|| self.clo_ctx.as_ref().map(|(root, _)| *root))?;
        let (_, bounds) = self.prog.sigs[root as usize].generics.iter().find(|(name, _)| *name == owner.name)?;
        let mut candidates = bounds.iter()
            .filter_map(|bound| self.prog.assoc_bounds_of(&crate::ast_summary::bound_args(bound)?.0, &assoc.name))
            .flatten()
            .filter_map(|bound| {
                let (name, arguments) = crate::ast_summary::bound_args(bound)?;
                let id = self.prog.traits.get(&name)?.iter().copied().find(|&id| {
                    let sig = &self.prog.sigs[id as usize];
                    !sig.has_self && self.prog.names[id as usize].rsplit("::").next() == Some(&member.name)
                })?;
                (arguments.is_empty() && self.prog.trait_ngen.get(&name).copied().unwrap_or(1) == 1).then_some(id)
            });
        let id = candidates.next()?;
        if candidates.next().is_some() || !self.prog.names_gat(self.prog.sigs[id as usize].ret, 0) {
            return None;
        }
        let mut prefix = path.clone();
        prefix.segs.pop();
        Some((id, self.parse_ty(&PTy::Path(None, prefix))?, vec![]))
    }

    /// 自前の構文木のノードを keep に移して推論する (アドレスでは記録しない)
    fn expr_kept(&mut self, e: Expr, record: bool) -> u32 {
        let ki = self.keep.len();
        self.keep.push(vec![e]);
        let x: *const Expr = &self.keep[ki][0];
        if !record {
            self.no_record += 1;
        }
        // SAFETY: keep の要素は推論の終わりまで動かさない (外側の Vec が伸びても内側の要素は動かない)
        let v = self.expr(unsafe { &*x });
        if !record {
            self.no_record -= 1;
        }
        v
    }

    /// `None::<u32>` / `Option::<u32>::None`: 型引数を書いたバリアントの型
    fn variant_turbofish(&mut self, p: &Path, sid: u32) -> Option<Ty> {
        let args = p.segs.iter().rev().find(|s| !s.args.is_empty())?;
        let mut ts = vec![];
        for a in &args.args {
            match a {
                // (`Builder::<false, true>`: the parser reads a bool argument as a type's path)
                GArg::Ty(crate::parse::Ty::Path(None, tp))
                    if !tp.global && matches!(tp.segs.as_slice(), [s] if s.args.is_empty() && (s.name == "true" || s.name == "false")) =>
                {
                    let syn = crate::types::TySyn::Array(Box::new(crate::types::TySyn::Prim(Ty::Unit)), crate::types::ArrLen::Lit((tp.segs[0].name == "true") as u64));
                    ts.push(self.prog.resolve_env_edition(&syn, self.env, self.edition).ok()?);
                }
                GArg::Ty(t) => ts.push(self.parse_ty(t)?),
                // (a const argument, `OppOrder::<3, u32>`: `[(); 3]`, a const argument's form)
                GArg::Const(e) => {
                    let syn = crate::ast_types::const_arg_syn(e).ok()?;
                    ts.push(self.prog.resolve_env_edition(&syn, self.env, self.edition).ok()?);
                }
                _ => {}
            }
        }
        let base = self.prog.base_of(sid);
        // (`S::<u8>(1, 2)` of a `struct S<T, U = u8>`: the parameters left out take their defaults. Not where only
        // lifetimes are written, `S::<'_>(&x)`: its types are inferred)
        if !ts.is_empty() && ts.len() < self.prog.structs[base as usize].generics.len() {
            self.prog.fill_struct_defaults(base, &mut ts);
        }
        self.prog.instantiate(base, ts).ok().map(Ty::Struct)
    }

    /// prelude の helper `f(recv, args..)` の戻り値 (turbofish は型引数の前から)
    fn apply_helper(&mut self, id: u32, tf: &[GArg], args: Vec<u32>) -> u32 {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let (params, ret, ng) = (sig.params[1.min(sig.params.len())..].to_vec(), sig.ret, sig.generics.len());
        let mut pv: Vec<Option<u32>> = vec![None; ng];
        for (i, a) in tf.iter().enumerate().take(ng) {
            if let GArg::Ty(t) = a {
                if let Some(t) = self.parse_ty(t) {
                    pv[i] = Some(self.known(t));
                }
            }
        }
        for (a, p) in args.into_iter().zip(params) {
            if p == Ty::Ref(false, intern(Ty::Str)) {
                continue;
            }
            let k = self.known_g(p, &mut pv);
            self.unify(a, k);
        }
        self.unify_fn_bounds(&sig.generics, sig.self_ty, &mut pv);
        // A lowered helper still has its declared return type. In
        // particular, to_os_string returns an OsString whose push
        // takes another OsStr, unlike String::push(char).
        let result = self.known_g(ret, &mut pv);
        self.record_os_text_result(id, result);
        result
    }

    fn array_into_iter_type(&mut self, element: u32, len: u32) -> u32 {
        if let Some(&base) = self.prog.struct_index.get("__ArrayIntoIter") {
            let len = self.known(Ty::Array(intern(Ty::Unit), len));
            self.adt(base, vec![element, len])
        } else {
            let base = self.prog.struct_index["IntoIter"];
            self.adt(base, vec![element])
        }
    }

    /// The method that iterates v, a reference to a collection of std's whose element types may not be known yet (a
    /// number literal's): std's `impl IntoIterator for &Vec<T>` and the like, as Program::std_into_iter_assoc takes it
    /// of a known type
    fn open_collection_iter(&mut self, v: u32) -> Option<&'static str> {
        let root = self.find(v);
        let Some(Shape::Ref(mutable, inner)) = self.shape[root as usize] else { return None };
        let root = self.find(inner);
        let Some(Shape::Adt(base, ..)) = self.shape[root as usize] else { return None };
        if self.prog.struct_item.get(base as usize).is_none_or(|&item| item < self.prog.std_items_from) {
            return None;
        }
        let by_value = self.prog.method(base, "into_iter")
            .is_none_or(|id| !matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(..))));
        let name = if mutable { "iter_mut" } else { "iter" };
        (by_value && self.prog.method(base, "next").is_none()
            && (self.prog.method(base, name).is_some() || self.prog.structs[base as usize].name == "Vec"))
            .then_some(name)
    }

    /// Whether v is a reference to a slice or an array: Some(true) for a `&mut`
    fn sequence_reference(&mut self, v: u32) -> Option<bool> {
        let root = self.find(v);
        let (mutable, inner) = match self.shape[root as usize]? {
            Shape::Ref(mutable, inner) => {
                let root = self.find(inner);
                (mutable, self.shape[root as usize]?)
            }
            Shape::Known(Ty::Ref(mutable, inner)) => (mutable, Shape::Known(*inner)),
            _ => return None,
        };
        matches!(inner, Shape::Arr(..) | Shape::Slc(_) | Shape::Known(Ty::Array(..) | Ty::Slice(_))).then_some(mutable)
    }

    /// apply_helper for a slice helper of the prelude (`__exr_slice_splitn<T, F>(s: &[T], ..)`): its first type
    /// parameter is the receiver's element el
    fn apply_seq_helper(&mut self, id: u32, el: u32, args: Vec<u32>) -> u32 {
        let sig = &self.prog.sigs[id as usize];
        let (params, ret, ng) = (sig.params[1.min(sig.params.len())..].to_vec(), sig.ret, sig.generics.len());
        let mut pv: Vec<Option<u32>> = vec![None; ng];
        if let Some(p) = pv.first_mut() {
            *p = Some(el);
        }
        for (a, p) in args.into_iter().zip(params) {
            let k = self.known_g(p, &mut pv);
            self.unify(a, k);
        }
        // (a closure's parameter type through the bound, `F: FnMut(&T) -> bool`: `[1, 0, 2].splitn(2, |x: &u8| ..)`
        // makes the elements u8, as apply_recv does)
        let prog = self.prog;
        self.unify_fn_bounds(&prog.sigs[id as usize].generics, prog.sigs[id as usize].self_ty, &mut pv);
        self.int_lit_by_preds(id, &pv);
        self.known_g(ret, &mut pv)
    }

    /// The untyped integer / float literals in var's value set to the numeric types at the same places of `target`,
    /// where var has its shape (arrays of its length, the same ADT, tuples)
    #[cold]
    fn literal_target(&mut self, var: u32, target: Ty, depth: u32) {
        if depth > 8 {
            return;
        }
        let root = self.find(var);
        match self.shape[root as usize] {
            None => {
                if self.int_lit[root as usize] && target.is_int() || self.float_lit[root as usize] && target.is_float() {
                    let known = self.known(target);
                    self.unify(root, known);
                }
            }
            Some(Shape::Arr(element, n)) => {
                if let Ty::Array(inner, m) = target && m == n {
                    self.literal_target(element, *inner, depth + 1);
                }
            }
            Some(Shape::Adt(base, start, len)) => {
                let Ty::Struct(sid) = target else { return };
                let args = &self.prog.structs[sid as usize].args;
                if self.prog.base_of(sid) != base || args.len() != len as usize {
                    return;
                }
                let pairs: Vec<(u32, Ty)> = self.adt_vars_of(start, len).into_iter().zip(args.iter().copied()).collect();
                for (arg, ty) in pairs {
                    self.literal_target(arg, ty, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn constrain_opaque_return(&mut self, var: u32, written: &PTy) {
        use crate::parse::Bound;
        let root = self.find(var);
        match written {
            PTy::Impl(bounds) => {
                for bound in bounds {
                    let Bound::Trait(false, trait_path) = bound else { continue };
                    let Some(seg) = trait_path.segs.last() else { continue };
                    let names = seg.args.iter().filter_map(|arg| match arg {
                        GArg::Bind(name, ty) => Some((name, ty)),
                        _ => None,
                    });
                    let mut trait_args = Vec::new();
                    for arg in &seg.args {
                        match arg {
                            GArg::Bind(..) | GArg::Lifetime(_) => {}
                            GArg::Const(value) => {
                                let Some(value) = self.prog.eval_const(value, 0).ok().and_then(|v| u32::try_from(v).ok()) else { break };
                                trait_args.push(Ty::Array(intern(Ty::Unit), value));
                            }
                            GArg::Ty(ty) => {
                                let arg = self.ty_var(ty);
                                let Some(ty) = self.resolve(arg).filter(|_| self.known_in_full(arg, 0)) else { break };
                                trait_args.push(ty);
                            }
                        }
                    }
                    let count = seg.args.iter().filter(|arg| matches!(arg, GArg::Ty(_) | GArg::Const(_))).count();
                    if trait_args.len() != count {
                        continue;
                    }
                    // (`-> impl Into<[u8; 1]> { [99] }`: the untyped literals of the hidden type take X's numeric
                    // types where its shape is X's, as std's `impl<T> From<T> for T` is the impl rustc selects
                    // for them; `Some(1)` / `1` for an `Into<Option<u8>>` (`impl<T> From<T> for Option<T>`) too)
                    if seg.name == "Into" && let [target] = trait_args.as_slice()
                        && !self.prog.user_traits.contains("Into") && !self.prog.user_traits.contains("From")
                    {
                        let target = *target;
                        let root = self.find(var);
                        if self.shape[root as usize].is_none() && (self.int_lit[root as usize] || self.float_lit[root as usize])
                            && let Ty::Struct(sid) = target
                            && self.prog.struct_index.get("Option") == Some(&self.prog.base_of(sid))
                            && let [inner] = self.prog.structs[sid as usize].args.as_slice()
                        {
                            self.literal_target(var, *inner, 0);
                        } else if let Ty::Struct(sid) = target && self.prog.is_tuple(sid)
                            && let Some(Shape::Adt(base, _, _)) = self.shape[root as usize]
                            && base == self.prog.base_of(sid) && !self.known_in_full(var, 0)
                        {
                            // For a tuple of known arity, the identity conversion
                            // constrains each unknown component of the hidden type.
                            let expected = self.known(target);
                            self.unify(var, expected);
                        } else if !target.is_int() && !target.is_float() {
                            // (not a number's own: several numbers convert into one, `impl Into<u64>` of a literal
                            // is its fallback i32 (session's tail_number))
                            self.literal_target(var, target, 0);
                        }
                    }
                    for (name, ty) in names {
                        let assoc = if name == "Output" && trait_args.is_empty()
                            && !self.prog.user_traits.contains("Future")
                            && (seg.name == "Future" || self.prog.object_binding_owner(&seg.name, name) == Some("Future"))
                        {
                            self.s.future_output_var(var)
                        } else {
                            let owner = if name == "Item" && trait_args.is_empty() && !self.prog.user_traits.contains("Iterator")
                                && self.prog.bound_implies(&seg.name, &["Iterator"], false, 0)
                            {
                                "Iterator"
                            } else {
                                &seg.name
                            };
                            match self.projection_var(var, owner, &trait_args, name) {
                                // (std's `IntoIterator` of a collection whose element is not known yet, `-> impl
                                // IntoIterator<Item = u8> { None }`: its element, which the binding gives)
                                None if seg.name == "IntoIterator" && name == "Item" && trait_args.is_empty()
                                    && !self.prog.user_traits.contains("IntoIterator") => self.std_into_iter_item(var),
                                assoc => assoc,
                            }
                        };
                        if let Some(assoc) = assoc {
                            let expected = self.ty_var(ty);
                            self.unify(assoc, expected);
                            if matches!(ty, PTy::Tuple(_) | PTy::Impl(_)) {
                                self.constrain_opaque_return(assoc, ty);
                            }
                        }
                    }
                }
            }
            PTy::Tuple(types) => {
                if let Some(Shape::Adt(base, start, len)) = self.shape[root as usize]
                    && self.prog.is_tuple(base)
                {
                    for (ty, item) in types.iter().zip(self.adt_vars_of(start, len)) {
                        self.constrain_opaque_return(item, ty);
                    }
                }
            }
            PTy::Path(None, path) => {
                let Some(seg) = path.segs.last() else { return };
                let Some(Shape::Adt(base, start, len)) = self.shape[root as usize] else { return };
                if self.prog.struct_index.get(&seg.name).copied().or_else(|| self.prog.alias_renames_adt(&seg.name)) != Some(base) {
                    return;
                }
                let args = seg.args.iter().filter(|arg| matches!(arg, GArg::Ty(_) | GArg::Const(_)));
                let vars = self.adt_vars_of(start, len);
                for (arg, var) in args.zip(vars) {
                    if let GArg::Ty(ty) = arg {
                        self.constrain_opaque_return(var, ty);
                    }
                }
            }
            _ => {}
        }
    }

    /// The variable of the Item of std's `IntoIterator` for a value whose type has variables (`None`, `Vec::new()`,
    /// `HashSet::new()`, `Some(Vec::new())`, `std::iter::empty()`): an array's element, an iterator's own Item (std's
    /// `impl<I: Iterator> IntoIterator for I`, for an iterator of the program's too), else the Item of what a prelude
    /// collection's own `into_iter(self)` returns, its impl's parameters the collection's variables. Not another type
    /// of the program's, whose `into_iter` is no `IntoIterator` impl
    fn std_into_iter_item(&mut self, var: u32) -> Option<u32> {
        let root = self.find(var);
        let base = match self.shape[root as usize]? {
            Shape::Arr(element, _) => return Some(element),
            Shape::Adt(base, _, _) => base,
            _ => return None,
        };
        if !self.prog.user_traits.contains("Iterator")
            && let Some(item) = self.projection_var(var, "Iterator", &[], "Item")
        {
            return Some(item);
        }
        let prog = self.prog;
        if prog.struct_item.get(base as usize).is_some_and(|&item| item < prog.prelude_from) {
            return None;
        }
        if prog.std_method(base, "next").is_some() {
            return self.assoc_var(var, "Item");
        }
        let id = prog.std_method(base, "into_iter")?;
        let sig = &prog.sigs[id as usize];
        if sig.params.len() != 1 || matches!(sig.params[0], Ty::Ref(..)) {
            return None;
        }
        let ret = sig.ret;
        let mut pv = vec![None; sig.generics.len()];
        self.receiver_args(id, var, &mut pv);
        let iter = self.known_g(ret, &mut pv);
        self.assoc_var(iter, "Item")
    }

    fn apply(&mut self, callee: Option<u32>, args: Vec<u32>, skip: usize) -> u32 {
        self.apply_with(callee, args, skip, None, Vec::new())
    }

    /// A function argument is a coercion site. A unique tuple impl
    /// can determine the types of its numeric literals before fallback.
    fn tuple_argument(&mut self, sig: &FnSig, param: Ty, arg: u32) {
        let root = self.find(arg);
        let Some(Shape::Ref(_, inner)) = self.shape[root as usize] else { return };
        let value = self.find(inner);
        let Some(Shape::Adt(base, ..)) = self.shape[value as usize] else { return };
        if !self.prog.is_tuple(base) { return; }
        let tr = match param {
            Ty::Ref(_, Ty::Dyn(tr)) => crate::types::dyn_autos(tr).0,
            Ty::Ref(_, Ty::Param(i)) => {
                let Some((_, bounds)) = sig.generics.get(*i as usize) else { return };
                let [bound] = bounds.as_slice() else { return };
                bound.split('<').next().unwrap_or(bound).trim()
            }
            _ => return,
        };
        let Some(clauses) = self.prog.tdb.clauses.get(tr) else { return };
        let mut candidates = clauses.iter().filter(|c| {
            !matches!(c.self_ty, Some(Ty::Struct(s)) if self.prog.base_of(s) != base)
        });
        if let (Some(c), None) = (candidates.next(), candidates.next())
            && let Some(target @ Ty::Struct(_)) = c.self_ty && !self.prog.has_param(target)
        {
            self.literal_target(inner, target, 0);
        }
    }

    fn apply_with(&mut self, callee: Option<u32>, args: Vec<u32>, skip: usize, self_ty: Option<Ty>, pre: Vec<Option<u32>>) -> u32 {
        if let Some(id) = callee && skip == 0 && !args.is_empty() {
            let sig = &self.prog.sigs[id as usize];
            for (&param, &arg) in sig.params.iter().zip(&args) {
                if let Ty::Ref(_, Ty::Dyn(_) | Ty::Param(_)) = param {
                    self.tuple_argument(sig, param, arg);
                }
            }
        }
        let result = self.s.apply_with(callee, args, skip, self_ty, pre);
        if let Some(id) = callee {
            self.record_os_text_result(id, result);
            self.record_path_result(id, result);
        }
        result
    }

    /// The prelude's `sum` / `product` of an iterator over numbers or references to them (`&N`), with no turbofish:
    /// its S, a variable of its own. Its `Self: Iterator<Item = S>` would make S the item: `&N`, which no `Sum` impl
    /// of std's is for (a closure's body `|c| c.iter().sum()` collected into a `Vec<i32>` would yield `&i32`), or N,
    /// which rustc does not infer from the item either: std has `Sum<&N>` and `Sum<N>` for N, so only a later use
    /// says what S is, and nothing saying it is E0283 (`let x = v.iter().sum();` printed). finish_sums gives an
    /// untyped literal's N the S a later use gives where that is a number; finish_open_sums reports the S nothing
    /// gives. (One the program's `impl Sum<&i32> for Total` gives stays apart from the literal's N, which the impl
    /// does not say here.)
    /// With a turbofish of a number (`v.iter().sum::<i64>()`), an untyped literal's N of its kind is that number, std's
    /// one impl of `Sum<&X>` for it (`impl Sum<&i64> for i64`)
    fn sum_of_numbers(&mut self, id: u32, recv: u32, pv: &[Option<u32>]) -> Option<(usize, u32)> {
        let prog = self.prog;
        let name = prog.names[id as usize].as_str();
        if !matches!(name, "Iterator::sum" | "Iterator::product") || !prog.item_of[id as usize].is_some_and(|i| i >= prog.prelude_from) {
            return None;
        }
        let g = prog.sigs[id as usize].generics.iter().position(|x| x.0 == "S")?;
        let tr = if name == "Iterator::sum" { "Sum" } else { "Product" };
        let own_impl = || prog.sigs.iter().zip(&prog.item_of).any(|(sig, item)| {
            item.is_some_and(|i| i < prog.prelude_from)
                && sig.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next() == Some(tr))
        });
        if let Some(sv) = pv.get(g).copied().flatten() {
            let item = self.assoc_var(recv, "Item")?;
            let root = self.find(item);
            if let Some(Shape::Ref(false, n)) = self.shape[root as usize] {
                let (nr, sr) = (self.find(n) as usize, self.find(sv) as usize);
                if self.shape[nr].is_none()
                    && matches!(self.shape[sr], Some(Shape::Known(t)) if self.int_lit[nr] && t.is_int() || self.float_lit[nr] && t.is_float())
                    && !own_impl()
                {
                    self.unify(n, sv);
                }
            }
            return None;
        }
        let item = self.assoc_var(recv, "Item")?;
        let root = self.find(item) as usize;
        let number = match self.shape[root] {
            Some(Shape::Ref(false, n)) => n,
            Some(Shape::Known(Ty::Ref(false, t))) if t.is_int() || t.is_float() => self.known(*t),
            Some(Shape::Known(t)) if t.is_int() || t.is_float() => item,
            None if self.int_lit[root] || self.float_lit[root] => item,
            _ => return None,
        };
        let root = self.find(number) as usize;
        let fits = match self.shape[root] {
            Some(Shape::Known(t)) => t.is_int() || t.is_float(),
            None => self.int_lit[root] || self.float_lit[root],
            _ => false,
        };
        if !fits {
            return None;
        }
        let s = self.var();
        self.sums.push((s, number, None));
        Some((g, s))
    }

    /// An untyped literal's N where the later use left S a number (`let s: i64 = v.iter().sum()`): that number. Not where
    /// it is another type (`let s: String = v.iter().sum()`, E0277 at the call, not a literal of the Vec made a String).
    /// The S nothing gave yet: finish_open_sums, after the other ends of the fn
    fn finish_sums(&mut self) {
        if self.sums.is_empty() {
            return;
        }
        if !self.sum_ops.is_empty() {
            self.link_sum_ops(false);
        }
        let mut open = vec![];
        for (s, number, at) in std::mem::take(&mut self.sums) {
            let root = self.find(s) as usize;
            match self.shape[root] {
                None => open.push((s, number, at)),
                Some(Shape::Known(t)) if t.is_int() || t.is_float() => {
                    let n = self.find(number) as usize;
                    if self.shape[n].is_none() {
                        self.unify(s, number);
                    }
                }
                _ => {}
            }
        }
        self.sums = open;
    }

    /// The S of a sum still not known at the end of the fn (`let x = v.iter().sum(); println!("{x}")`, or one compared
    /// with a literal only, `s == 3`): rustc's E0283 "cannot infer type of the type parameter `S`", at the binding whose
    /// type S is where one is, else at the call; E0282 where `as` casts the sum. Then the number's, for the rest of the
    /// check
    fn finish_open_sums(&mut self) {
        if self.sums.is_empty() {
            if !self.sum_ops.is_empty() {
                self.link_sum_ops(true);
            }
            return;
        }
        let sums = std::mem::take(&mut self.sums);
        let lets = std::mem::take(&mut self.sum_lets);
        // (the binding of the S, where one is: before any S is given its number)
        let sites: Vec<_> = sums.iter().map(|&(s, _, at)| {
            let root = self.find(s);
            at.map(|(at, method)| (lets.iter().find(|&&(v, _)| self.find(v) == root && !method.contains(' ')).map_or(at, |&(_, p)| p), method))
        }).collect();
        for ((s, number, _), at) in sums.into_iter().zip(sites) {
            let root = self.find(s) as usize;
            match self.shape[root] {
                // (one an untyped literal's variable took, `total = v.iter().sum()` of a `let mut total = 0`: rustc's
                // integer variable, which std's one impl of an integer for `&N` (`Sum<&u8> for u8`) gives N)
                None if self.int_lit[root] || self.float_lit[root] => {
                    let n = self.find(number) as usize;
                    let int = match self.shape[n] {
                        Some(Shape::Known(t)) => t.is_int(),
                        _ => self.int_lit[n],
                    };
                    if int == self.int_lit[root] {
                        self.unify(s, number);
                    }
                }
                None => {
                    if let Some((at, method)) = at
                        && self.ambiguity.as_ref().is_none_or(|(first, _)| (at.line, at.col) < (first.line, first.col))
                    {
                        let (method, code) = match method.split_once(' ') {
                            Some((m, "as")) => (m, "E0282"),
                            Some((m, _)) => (m, "E0284"),
                            None => (method, "E0283"),
                        };
                        // (std's `fn sum<S>` and `fn product<P>`)
                        let param = if method == "product" { "P" } else { "S" };
                        let message = format!("type annotations needed: cannot infer type of the type parameter `{param}` declared on the method `{method}` ({code})");
                        self.ambiguity = Some((at, message));
                    }
                    self.unify(s, number);
                }
                Some(Shape::Known(t)) if t.is_int() || t.is_float() => {
                    let n = self.find(number) as usize;
                    if self.shape[n].is_none() {
                        self.unify(s, number);
                    }
                }
                _ => {}
            }
        }
        if !self.sum_ops.is_empty() {
            self.link_sum_ops(true);
        }
    }

    fn apply_recv(&mut self, callee: Option<u32>, args: Vec<u32>, recv: u32) -> u32 {
        let Some(id) = callee else { return self.var() };
        let sig = &self.prog.sigs[id as usize];
        let params = sig.params.get(1..).unwrap_or_default().to_vec();
        let ret = sig.ret;
        let mut pv: Vec<Option<u32>> = vec![None; sig.generics.len()];
        self.receiver_args(id, recv, &mut pv);
        for (a, p) in args.into_iter().zip(params) {
            let k = self.known_g(p, &mut pv);
            self.unify_argument(a, k);
            if let Ty::Param(parameter) = p
                && {
                    let root = self.find(a) as usize;
                    matches!(self.shape[root], Some(Shape::Adt(..)))
                }
                && sig.generics.get(parameter as usize).is_some_and(|(_, bounds)| {
                    bounds.iter().any(|bound| crate::traits::trait_name(bound) == "Into")
                })
            {
                self.defer_adt_conversion_bound(sig, parameter, a, &mut pv);
            }
        }
        // (a trait's default method: the impl for the receiver's type decides integer literals among its arguments)
        let prog = self.prog;
        if prog.sigs[id as usize].has_body
            && let Some(tr) = prog.sigs[id as usize].trait_of.as_deref()
        {
            self.int_lit_by_trait_of(recv, tr);
        }
        if let Some(tf) = self.turbofish.take() {
            // SAFETY: tf は推論の間生きている関数の構文木の中を指す
            let tf = unsafe { &*tf };
            if let Some(written) = self.written_call_args(id, tf, true) {
                for (i, v) in written {
                    match pv[i] {
                        Some(old) => self.unify(old, v),
                        None => pv[i] = Some(v),
                    }
                }
            }
        }
        let prog = self.prog;
        self.unify_fn_bounds(&prog.sigs[id as usize].generics, prog.sigs[id as usize].self_ty, &mut pv);
        self.int_lit_by_preds(id, &pv);
        let sum = self.sum_of_numbers(id, recv, &pv);
        // (the bound's S: a variable the item is, not the sum's S)
        let apart = sum.map(|(g, _)| {
            let v = self.var();
            pv[g] = Some(v);
            v
        });
        let open = self.unify_assoc_bounds(&prog.sigs[id as usize].generics, &mut pv);
        if let Some((g, s)) = sum {
            pv[g] = Some(s);
        }
        if ret == Ty::Param(crate::program::HOLE) && let Some(ty) = self.opaque_call_return(id, &pv) {
            self.late_bounds(id, pv);
            return self.known(ty);
        }
        let r = self.known_g(ret, &mut pv);
        self.keep_open_bindings(&prog.sigs[id as usize].generics, &pv, open);
        // (and from the late `Item = S` bound, which finish_late_bounds would unify before the later use gives S: the same
        // variable, the item already)
        if let (Some((g, _)), Some(v)) = (sum, apart) {
            pv[g] = Some(v);
        }
        self.record_path_result(id, r);
        if ret == Ty::Param(crate::program::HOLE) && self.defer != 0 {
            self.queue_opaque_call(id, r, &mut pv);
        }
        if prog.sigs[id as usize].generics.iter().any(|g| !g.1.is_empty()) || prog.fn_preds.contains_key(&id) {
            self.bound_hints.push((id, pv.clone()));
        }
        if self.prog.path_result_ok == Some(id)
            && let Some(path) = self.path_values.get(&recv).and_then(|path| path.unwrap(PathWrapper::Result))
            && let Some(option) = path.wrap(PathWrapper::Option)
        {
            self.path_values.insert(r, option);
        }
        self.late_bounds(id, pv);
        self.record_os_text_result(id, r);
        r
    }

    /// マクロの引数を読む (同じマクロは 1 回だけ。読んだ構文木はコード生成にも渡す)
    fn macro_args_kept(&mut self, g: &crate::parse::MacroArguments) -> Option<usize> {
        let k = g.as_ptr() as usize;
        if let Some(&ki) = self.margs.get(&k) {
            return Some(ki);
        }
        let args = ast_closure::macro_args_in(g, self.mbase)?;
        let ki = self.keep.len();
        self.keep.push(args);
        self.margs.insert(k, ki);
        Some(ki)
    }

    /// Infer each supplied formatting argument once. A named width or precision constrains
    /// its supplied expression to usize, or the captured local when no expression was supplied.
    /// The type of `write!(d, ..)` where d's type is known: what its writer's `write_fmt` (or `write_str`) returns, as
    /// the code generator calls it (`io::Result<()>` of an `io::Write`), so that a closure whose value it is has a
    /// return type (`(0..n).try_for_each(|_| write!(self, "{}", c))?` in codespan-reporting)
    /// (v: the destination's variable, from fmt_width_vars' one pass over the arguments)
    fn write_dest_result(&mut self, v: u32, g: &crate::parse::MacroArguments) -> Option<Ty> {
        // (`write!(v, ..)` of a `let mut v = Vec::new()` whose elements nothing else gives: the one impl of io::Write for a
        // Vec, std's `Vec<u8>`'s, gives them, as a call of `v.write_all(..)` does by the impl's self type)
        if self.resolve(v).is_none() {
            let d = self.deref_expr(v);
            let r = self.find(d);
            // (and of a `Cursor::new(Vec::new())`: the one of std's impls of io::Write for a Cursor that fits it,
            // `Cursor<Vec<u8>>`'s, not `Cursor<&mut Vec<u8>>`'s, `Cursor<&mut [u8]>`'s or `Cursor<Box<[u8]>>`'s)
            let p = self.prog;
            let owner = match self.shape[r as usize] {
                Some(Shape::Adt(b, _, 1)) if self.is_vec(b) => Some("Vec::write"),
                Some(Shape::Adt(b, _, 1)) if crate::prelude::unrenamed(&p.structs[b as usize].name) == "Cursor"
                    && p.struct_item.get(b as usize).is_some_and(|&item| item >= p.std_items_from) => Some("Cursor::write"),
                _ => None,
            };
            if let Some(owner) = owner {
                let mut impls: Vec<Ty> = p.index.get(owner).into_iter().chain(p.overloads.get(owner).into_iter().flatten())
                    .filter(|&&c| p.sigs[c as usize].impl_trait.as_deref().is_some_and(|t| t.trim() == "Write"))
                    .filter_map(|&c| p.sigs[c as usize].self_ty)
                    .filter(|&st| !p.has_param(st))
                    .collect();
                impls.dedup();
                impls.retain(|&st| self.fits(d, st, 0));
                if let [st] = impls[..] {
                    let k = self.known(st);
                    self.unify(d, k);
                }
            }
        }
        let mut t = self.resolve(v)?;
        while let Ty::Ref(_, inner) = t {
            t = *inner;
        }
        let Ty::Struct(sid) = t else { return None };
        // (`v.write_fmt(..)`, an inherent one of v's type too, but where the generic body has v's type as a parameter,
        // whose bound's it is)
        let own = self.prog.method(sid, "write_fmt").filter(|&id| self.prog.may_be_std_method(id, "write_fmt") || {
            let dest = self.macro_args_kept(g).and_then(|ki| self.gen_ty(self.keep[ki].first()?, 0));
            !matches!(dest.map(Self::strip_refs_ty), Some(Ty::Param(_)))
        });
        let id = own.or_else(|| self.prog.std_method(sid, "write_str")).or_else(|| self.prog.trait_fn_for("Write", "write_fmt", t))?;
        let ret = self.prog.sigs[id as usize].ret;
        (!self.prog.has_param(ret)).then_some(ret)
    }

    /// (returns the first argument's variable: `write!`'s destination, write_dest_result's)
    fn fmt_width_vars(&mut self, p: &crate::parse::Path, g: &crate::parse::MacroArguments) -> Option<u32> {
        let ki = self.macro_args_kept(g)?;
        let mut widths = Vec::new();
        let mut positions = Vec::new();
        let format_index = usize::from(matches!(macro_name(p), "write" | "writeln"));
        if g.contains(['$', '\\']) {
            let fmt = self.keep[ki].get(format_index).and_then(|e| match e {
                Expr::Lit(t, _) => crate::ast_consteval::str_lit(t).map(|(_, b)| b),
                _ => None,
            });
            if let Some(bytes) = fmt {
                let text = String::from_utf8_lossy(&bytes);
                let mut rest = text.as_ref();
                while let Some((_, field)) = rest.split_once('{') {
                    if let Some(escaped) = field.strip_prefix('{') {
                        rest = escaped;
                        continue;
                    }
                    let Some((field, after)) = field.split_once('}') else { break };
                    rest = after;
                    let Some((_, spec)) = field.split_once(':') else { continue };
                    for (i, _) in spec.match_indices('$') {
                        let before = &spec[..i];
                        let word = before.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("");
                        // Numeric counts refer to arguments after the format
                        // string, including arguments supplied by name.
                        if let Ok(index) = word.parse::<usize>() {
                            if let Some(at) = index.checked_add(format_index + 1) {
                                positions.push(at);
                            }
                            continue;
                        }
                        let name = word.trim_start_matches('0');
                        if !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) {
                            widths.push(name.to_string());
                        }
                    }
                }
            }
        }
        let mut args = vec![];
        for (i, arg) in self.keep[ki].iter().enumerate() {
            match arg {
                Expr::Lit(t, _) if t.starts_with('"') || t.starts_with("r\"") || t.starts_with("r#") => {}
                Expr::Assign(left, right, _) => {
                    let name = match &**left { Expr::Path(None, p) => ident(p), _ => None };
                    let name = name.map(|n| n.strip_prefix("r#").unwrap_or(n));
                    let is_width = name.is_some_and(|n| widths.iter().any(|w| w == n));
                    if is_width {
                        widths.retain(|w| Some(w.as_str()) != name);
                    }
                    args.push((&**right as *const Expr, is_width || positions.contains(&i)));
                }
                e => args.push((e as *const Expr, positions.contains(&i))),
            }
        }
        self.pos_record += 1;
        let mut first = None;
        for (arg, is_width) in args {
            // SAFETY: the cached argument trees stay allocated through inference.
            let v = self.expr(unsafe { &*arg });
            first.get_or_insert(v);
            if is_width {
                let u = self.known(Ty::Usize);
                self.unify(v, u);
            }
        }
        self.pos_record -= 1;
        for name in widths {
            if let Some(v) = self.lookup(&crate::parse::fmt_capture_ident(&name)) {
                let u = self.known(Ty::Usize);
                self.unify(v, u);
            }
        }
        first
    }

    /// The arguments of an assertion's message, from the one at `from` (its format string) on: inferred, recorded by
    /// position as format!'s are, for the code generator's panic of them (rav1e's `assert!(c, "u{}", 8 *
    /// size_of::<T>())`, the literal a usize by the call's result)
    fn message_args(&mut self, ki: usize, from: usize) {
        let args: Vec<*const Expr> = self.keep[ki].iter().skip(from + 1).map(|arg| match arg {
            Expr::Assign(_, right, _) => &**right as *const Expr,
            arg => arg as *const Expr,
        }).collect();
        self.pos_record += 1;
        for arg in args {
            // SAFETY: the cached argument trees stay allocated through inference.
            self.expr(unsafe { &*arg });
        }
        self.pos_record -= 1;
    }

    /// 書かれた型の型変数 (`Vec<_>` の `_` は新しい型変数)
    fn ty_var(&mut self, t: &PTy) -> u32 {
        // (`Box<_>`: Box is not a struct; its argument is a variable too)
        if let PTy::Path(None, p) = t {
            if let Some(last) = p.segs.last() {
                if last.name == "Box" && p.segs.len() == 1 && !self.prog.struct_index.contains_key("Box") {
                    if let [GArg::Ty(a)] = &last.args[..] {
                        if let Some(boxed_path) = self.prog.boxed_path_base
                            && self.parse_ty(t) == Some(Ty::Struct(boxed_path))
                        {
                            return self.known(Ty::Struct(boxed_path));
                        }
                        let i = self.ty_var(a);
                        return self.with(Shape::Bx(i));
                    }
                }
            }
        }
        // (a fn pointer type with holes, `fn(u32) -> _`: its parameters and result variables, which later uses decide
        // (`let y: u8 = x(22)`))
        fn infers(t: &PTy, depth: u32) -> bool {
            depth < 12
                && match t {
                    PTy::Infer => true,
                    PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => infers(i, depth + 1),
                    PTy::Tuple(v) => v.iter().any(|x| infers(x, depth + 1)),
                    PTy::Fn(ps, r, _) => ps.iter().any(|x| infers(x, depth + 1)) || infers(r, depth + 1),
                    PTy::Path(None, p) => p.segs.iter().flat_map(|s| s.args.iter()).any(|a| matches!(a, GArg::Ty(x) if infers(x, depth + 1))),
                    _ => false,
                }
        }
        if let PTy::Fn(ps, r, abi) = t {
            if ps.iter().chain(std::iter::once(&**r)).any(|x| infers(x, 0)) {
                let vs: Vec<u32> = ps.iter().chain(std::iter::once(&**r)).map(|x| self.ty_var(x)).collect();
                let st = self.adt_args.len() as u32;
                self.adt_args.extend(vs);
                return self.with(Shape::Fnp(st, ps.len() as u32, *abi));
            }
        }
        if let Some(k) = self.parse_ty(t) {
            return self.known(k);
        }
        match t {
            PTy::Infer => self.var(),
            PTy::Array(element, length) if crate::ast_types::infer_array_len(length) => {
                let element = self.ty_var(element);
                let length = self.var();
                self.array_with_len_var(element, crate::types::CONST_LEN_BASE, length)
            }
            PTy::Ref(_, m, i) => {
                let i = self.ty_var(i);
                self.with(Shape::Ref(*m, i))
            }
            PTy::Path(None, p) => {
                let Some(last) = p.segs.last() else { return self.var() };
                let base = self.prog.struct_index.get(&last.name).copied();
                match base {
                    Some(b) if !last.args.is_empty() => {
                        let mut args = vec![];
                        for a in &last.args {
                            if let GArg::Ty(t) = a {
                                args.push(self.ty_var(t));
                            }
                        }
                        self.adt(b, args)
                    }
                    _ => self.var(),
                }
            }
            PTy::Tuple(ts) => {
                let mut args = vec![];
                for t in ts {
                    args.push(self.ty_var(t));
                }
                let tb = self.prog.tuple_base(args.len());
                self.adt(tb, args)
            }
            // (`&[_]`: a slice of a new variable, so an array initializer coerces to it)
            PTy::Slice(i) => {
                let i = self.ty_var(i);
                self.with(Shape::Slc(i))
            }
            _ => self.var(),
        }
    }

    fn lit_var(&mut self, t: &str) -> u32 {
        if t == "true" || t == "false" {
            return self.known(Ty::Bool);
        }
        if t.starts_with("b'") {
            return self.known(Ty::U8);
        }
        if t.starts_with('\'') {
            return self.known(Ty::Char);
        }
        if t.starts_with("b\"") || t.starts_with("br") {
            let n = crate::ast_consteval::str_lit(t).map(|x| x.1.len()).unwrap_or(0);
            return self.known(Ty::Ref(false, intern(Ty::Array(intern(Ty::U8), n as u32))));
        }
        if t.starts_with('"') || t.starts_with('r') {
            return self.known(Ty::Ref(false, intern(Ty::Str)));
        }
        if !t.starts_with(|c: char| c.is_ascii_digit()) {
            return self.var();
        }
        let (float, suf) = num_suffix(t);
        if suf == "f32" {
            return self.known(Ty::F32);
        }
        if suf == "f64" {
            return self.known(Ty::F64);
        }
        if float {
            let v = self.var();
            self.float_lit[v as usize] = true;
            return v;
        }
        match Ty::from_suffix(&suf) {
            Some(t) => self.known(t),
            None => {
                let v = self.var();
                self.int_lit[v as usize] = true;
                v
            }
        }
    }

    fn closure_body(&mut self, c: &Expr, vs: &[u32], rv: u32) {
        let Expr::Closure(_, ps, _, body, _) = c else { return };
        self.scopes.push(vec![]);
        for (i, ((p, annotation), &v)) in ps.iter().zip(vs).enumerate() {
            let start = self.scopes.last().unwrap().len();
            // A concrete alias in an unannotated closure parameter fixes
            // its input, before a call can default its integer literals.
            if annotation.is_none()
                && let Pat::Struct(path, ..) = p
                && let [segment] = path.segs.as_slice()
                && segment.args.is_empty() && self.resolve(v).is_none()
                && self.prog.aliases.get(&segment.name).is_some_and(|(params, _)| params.is_empty())
                && let Some(ty @ Ty::Struct(_)) = self.parse_ty(&crate::parse::Ty::Path(None, path.clone()))
            {
                self.unify_written(v, ty);
            }
            if self.prog.track_path_values && let Some(path) = annotation.as_ref().and_then(|ty| self.written_path_type(ty)) {
                self.path_values.insert(v, path);
            }
            self.pat(p, v, None);
            let inferred = || self.closure_param_bounds.get(&(c as *const Expr as usize))?
                .iter().find(|&&(input, _)| (input & crate::program::CLOSURE_INPUT) as usize == i).copied();
            let written = match annotation {
                Some(ty) => self.gen_ann(ty),
                None => inferred().map(crate::program::closure_origin_ty),
            };
            if let Some(written) = written {
                self.written_pattern_bindings(p, written, start);
            }
        }
        let saved = self.ret;
        self.ret = rv;
        self.clo_depth += 1;
        let expected = if self.ordered_arguments { self.resolve(rv) } else { None };
        let b = self.expr_expected(body, expected);
        self.clo_depth -= 1;
        self.unify(b, rv);
        self.ret = saved;
        self.scopes.pop();
    }

    /// Equate the element types when the inferred result is a boxed slice.
    fn finish_vec_into_conversions(&mut self) {
        // A later conversion into Box<[Box<[T]>]> supplies the element
        // type of earlier rows pushed with row.into(). Propagate the
        // result type back toward those producers first.
        for (receiver, result) in std::mem::take(&mut self.vec_into_conversions).into_iter().rev() {
            let root = self.find(receiver);
            let Some(Shape::Adt(base, start, 1)) = self.shape[root as usize] else { continue };
            let element = self.adt_args[start as usize];
            if let Some(target) = self.box_slice_item(result) {
                self.unify(element, target);
                continue;
            }
            // In vec![(a.into(), b.into())].into(), the tuple shape can
            // distinguish From<Vec<(V, V)>> from From<Vec<V>>.
            let prog = self.prog;
            if self.resolve(element).is_some() || prog.user_traits.contains("Into") {
                continue;
            }
            let Some(dest @ Ty::Struct(_)) = self.resolve(result) else { continue };
            if prog.impl_targs.get("Into").into_iter().flatten().any(|(input, args, count)| {
                let [target] = args.as_slice() else { return true };
                let mut types = vec![None; *count];
                prog.match_ty_exact(*target, dest, &mut types)
                    && self.fits(receiver, prog.partial_subst(*input, &types), 0)
            }) {
                continue;
            }
            if let Some(Ty::Struct(source)) = self.unique_from_source(receiver, dest)
                && prog.base_of(source) == base
                && let [item] = prog.structs[source as usize].args.as_slice()
            {
                let known = self.known(*item);
                self.unify(element, known);
            }
        }
    }

    fn box_slice_item(&mut self, value: u32) -> Option<u32> {
        let root = self.find(value);
        match self.shape[root as usize] {
            Some(Shape::Known(Ty::Box(Ty::Slice(item)))) => Some(self.known(**item)),
            Some(Shape::Bx(boxed)) => {
                let boxed = self.find(boxed);
                match self.shape[boxed as usize] {
                    Some(Shape::Slc(item)) => Some(item),
                    Some(Shape::Known(Ty::Slice(item))) => Some(self.known(*item)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// A destination with one integer conversion supplies the type of an unsuffixed receiver.
    /// An integer literal's `.into()` that a written type makes a Box with its element open (`let x: Box<_> =
    /// 6.into()`): std's `impl<T> From<T> for Box<T>` is the one impl of From for the Box with an integer source, so
    /// the element is the literal, whose type the uses decide (`x.get()` with `impl Get for &isize` only:
    /// regions/rcvr-borrowed-to-region), not the i32 default
    #[cold]
    #[inline(never)]
    fn box_int_into(&mut self) {
        for i in 0..self.int_into_conversions.len() {
            let (receiver, result) = self.int_into_conversions[i];
            let root = self.find(receiver) as usize;
            if self.shape[root].is_some() || !self.int_lit[root] {
                continue;
            }
            let rr = self.find(result);
            if let Some(Shape::Bx(inner)) = self.shape[rr as usize] {
                let ir = self.find(inner) as usize;
                if self.shape[ir].is_none() && !self.int_lit[ir] && !self.float_lit[ir] {
                    self.unify(inner, receiver);
                }
            }
        }
    }

    fn finish_int_into_conversions(&mut self) {
        for (receiver, result) in std::mem::take(&mut self.int_into_conversions) {
            let root = self.find(receiver) as usize;
            if self.shape[root].is_some() || !self.int_lit[root] {
                continue;
            }
            if let Some(input) = self.resolve(result).and_then(|target| self.prog.unique_integer_from_source(target)) {
                let known = self.known(input);
                self.unify(receiver, known);
            }
        }
    }

    /// A result that no later use decided takes the candidate whose result a bound of the generic fn's on the
    /// receiver's type parameter names, as rustc's body sees it: the bound's trait argument where the trait declares
    /// the method to return it (`T: AsPrimitive<usize>` with `fn as_(self) -> T`, the instance's `src[0].as_() as f32`
    /// (moxcms)), or its binding of the associated type the trait declares it to return (`T: Conv<u8, Output = i32>`);
    /// else the first one's, as the call would have without a later use
    fn finish_result_overloads(&mut self) {
        let prog = self.prog;
        // (the generic fn's bounds as (the instance's type of their parameter, trait, its arguments, its bindings),
        // read once)
        type Bound = (Ty, String, Vec<Option<Ty>>, Vec<(String, Option<Ty>)>);
        let mut bounds: Option<Vec<Bound>> = None;
        for (mut cands, result, at) in std::mem::take(&mut self.result_overloads) {
            let root = self.find(result) as usize;
            let shape = self.shape[root];
            match shape {
                None => {}
                Some(Shape::Adt(..)) if self.resolve(result).is_none() => {
                    cands.retain(|&candidate| self.fits(result, prog.sigs[candidate as usize].ret, 0));
                    if cands.is_empty() {
                        continue;
                    }
                }
                _ => continue,
            }
            let env = self.env;
            let bounds = bounds.get_or_insert_with(|| {
                let Some(sig) = self.gen_root.and_then(|r| prog.sigs.get(r as usize)) else { return vec![] };
                let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
                let ty = |syn: &crate::types::TySyn| prog.resolve_g(syn, &names).ok().filter(|t| !prog.has_param(*t));
                sig.generics
                    .iter()
                    .filter_map(|(g, bs)| Some((env.params.iter().find(|(n, _)| n == g)?.1, bs)))
                    .flat_map(|(subject, bs)| bs.iter().map(move |b| (subject, b)))
                    .filter_map(|(subject, b)| {
                        let (tr, syns) = crate::ast_summary::bound_args(b)?;
                        let binds = crate::ast_summary::assoc_bindings(b).iter().map(|(n, syn)| (n.clone(), ty(syn))).collect();
                        Some((subject, tr, syns.iter().map(ty).collect(), binds))
                    })
                    .collect()
            });
            // (what the trait declares the method to return: its k-th type argument, or an associated type of Self)
            let declared = |c: u32| -> Option<Ty> {
                let sig = &prog.sigs[c as usize];
                let tr = sig.impl_trait.as_deref()?;
                let method = prog.names[c as usize].rsplit("::").next()?.split('#').next()?;
                let decl = prog.traits.get(tr)?.iter().find(|&&d| prog.names[d as usize].rsplit("::").next() == Some(method))?;
                Some(prog.sigs[*decl as usize].ret)
            };
            let named = |c: &u32| {
                let sig = &prog.sigs[*c as usize];
                let Some(t) = sig.impl_trait.as_deref() else { return false };
                let Some(decl) = declared(*c) else { return false };
                bounds.iter().any(|(subject, tr, args, binds)| {
                    Some(*subject) == sig.self_ty && tr.rsplit("::").next() == t.rsplit("::").next() && match decl {
                        // (the trait's parameters follow Self)
                        Ty::Param(k) if k >= 1 => args.get(k as usize - 1).copied().flatten() == Some(sig.ret),
                        Ty::Assoc(a) if a.base == Ty::Param(0) => binds.iter().any(|(n, b)| *n == a.name && *b == Some(sig.ret)),
                        _ => false,
                    }
                })
            };
            let mut by_bound = cands.iter().filter(|c| named(c));
            let pick = match (by_bound.next(), by_bound.next()) {
                (Some(&one), None) => one,
                _ => {
                    if cands.len() > 1 && let Some(pos) = at {
                        self.ambiguity.get_or_insert_with(|| (pos, "type annotations needed (E0283)".into()));
                    }
                    cands[0]
                }
            };
            let ret = prog.sigs[pick as usize].ret;
            let known = self.known(ret);
            self.unify(result, known);
        }
    }

    /// A method's Into bound can constrain an open type carried out of a pattern.
    #[cold]
    fn defer_adt_conversion_bound(&mut self, signature: &crate::program::FnSig, parameter: u8, source: u32, vars: &mut Vec<Option<u32>>) {
        let prog = self.prog;
        if prog.user_traits.contains("Into") || prog.user_traits.contains("From") || self.resolve(source).is_some() {
            return;
        }
        let mut bounds = signature.generics[parameter as usize].1.iter()
            .filter_map(|bound| crate::ast_summary::bound_args(bound))
            .filter(|(name, _)| name == "Into");
        let (Some((_, args)), None) = (bounds.next(), bounds.next()) else { return };
        let [target] = args.as_slice() else { return };
        let names: Vec<_> = signature.generics.iter().map(|(name, _)| name.as_str()).collect();
        if let Ok(target) = prog.resolve_impl_bound_ty(target, &names, &signature.generics, None) {
            let result = self.known_g(target, vars);
            self.adt_into_conversions.push((source, result));
        }
    }

    /// `x.into()` of a struct with a parameter left open, into the same struct: where no `From` impl of the destination
    /// takes the struct (or a parameter), only `impl<T> From<T> for T` applies, and the receiver is the destination
    fn finish_adt_into_conversions(&mut self) {
        for (receiver, result) in std::mem::take(&mut self.adt_into_conversions) {
            if self.unify_tuple_array(receiver, result) {
                continue;
            }
            let root = self.find(receiver) as usize;
            let Some(Shape::Adt(base, _, _)) = self.shape[root] else { continue };
            let Some(Ty::Struct(sid)) = self.resolve(result) else { continue };
            if self.prog.base_of(sid) != base {
                if self.prog.is_tuple(base) {
                    if let Some(from) = self.prog.std_method(sid, "from") {
                        self.constrain_tuple_conversion(from, receiver);
                    }
                } else if self.resolve(receiver).is_none() {
                    self.constrain_blanket_from(receiver, sid);
                }
                continue;
            }
            if self.resolve(receiver).is_some() {
                continue;
            }
            let prog = self.prog;
            let takes_it = |input: Ty, target: Ty, generics: usize| {
                let mut types = vec![None; generics];
                if !prog.match_ty_exact(target, Ty::Struct(sid), &mut types) {
                    return false;
                }
                let input = prog.partial_subst(input, &types);
                matches!(input, Ty::Param(_) | Ty::Assoc(_)) || matches!(input, Ty::Struct(s) if prog.base_of(s) == base)
            };
            if prog.impl_targs.get("Into").into_iter().flatten().any(|(input, args, generics)| {
                match args.as_slice() {
                    [target] => takes_it(*input, *target, *generics),
                    _ => true,
                }
            }) {
                continue;
            }
            let name = format!("{}::from", prog.structs[base as usize].name);
            let other = prog.index.get(&name).into_iter().chain(prog.overloads.get(&name).into_iter().flatten()).any(|&id| {
                let sig = &prog.sigs[id as usize];
                sig.impl_trait.as_deref() == Some("From")
                    && matches!(sig.params.as_slice(), [input] if takes_it(*input, sig.ret, sig.generics.len()))
            });
            if !other {
                self.unify(receiver, result);
            }
        }
    }

    /// `x.into()` of a struct with a parameter left open into another struct of the program whose one `From` impl is a
    /// blanket one, `impl<A, T> From<A> for AggregateFns<T> where A: Measure<T> + ComputeAggregation`
    /// (opentelemetry_sdk's `LastValue::new(limit).into()`): the bound at the destination's arguments, `Measure<T>`,
    /// picks the receiver's impl, `impl<T: Number> Measure<T> for LastValue<T>`, and its parameter
    #[cold]
    fn constrain_blanket_from(&mut self, receiver: u32, sid: u32) {
        let prog = self.prog;
        let name = format!("{}::from", prog.structs[prog.base_of(sid) as usize].name);
        let mut froms = prog.index.get(&name).into_iter().chain(prog.overloads.get(&name).into_iter().flatten())
            .filter(|&&id| prog.sigs[id as usize].impl_trait.as_deref().is_some_and(|tr| tr.split('<').next() == Some("From")));
        let (Some(&id), None) = (froms.next(), froms.next()) else { return };
        let sig = &prog.sigs[id as usize];
        let [Ty::Param(k)] = sig.params[..] else { return };
        let mut types = vec![None; sig.generics.len()];
        if !prog.match_ty_exact(sig.ret, Ty::Struct(sid), &mut types) {
            return;
        }
        let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let mut vars: Vec<Option<u32>> = types.into_iter().map(|ty| ty.map(|ty| self.known(ty))).collect();
        vars[k as usize] = Some(receiver);
        for bound in &sig.generics[k as usize].1 {
            let Some((tr, args)) = crate::ast_summary::bound_args(bound) else { continue };
            if args.is_empty() || !prog.user_traits.contains(&tr) || !prog.impl_targs.contains_key(&tr) {
                continue;
            }
            let Some(args) = args.iter().map(|arg| prog.resolve_impl_bound_ty(arg, &names, &sig.generics, None).ok())
                .collect::<Option<Vec<_>>>() else { continue };
            let arguments: Vec<_> = args.into_iter().map(|arg| self.known_g(arg, &mut vars)).collect();
            if self.hint_impl_args(receiver, &tr, &arguments, None, 0) {
                return;
            }
        }
    }

    /// Back-propagate numeric types from a uniquely applicable tuple conversion.
    fn constrain_tuple_conversion(&mut self, id: u32, source: u32) {
        let root = self.find(source);
        let Some(Shape::Adt(base, start, len)) = self.shape[root as usize] else { return };
        if !self.prog.is_tuple(base) {
            return;
        }
        let arguments = (start..start + len).map(|index| {
            let field = self.adt_args[index as usize];
            let root = self.find(field) as usize;
            match self.shape[root] {
                None if self.int_lit[root] => return Some(TupleArgument::Integer),
                Some(Shape::Arr(element, len)) => {
                    let element = self.find(element) as usize;
                    if len < crate::types::CONST_LEN_BASE && self.shape[element].is_none() && self.int_lit[element] {
                        return Some(TupleArgument::IntegerArray(len));
                    }
                }
                _ => {}
            }
            self.resolve(field).map(TupleArgument::Known)
        }).collect::<Option<Vec<_>>>();
        if let Some(arguments) = arguments
            && arguments.iter().any(|argument| !matches!(argument, TupleArgument::Known(_)))
            && let Some(input) = self.prog.tuple_conversion_source(id, &arguments)
        {
            let known = self.known(input);
            self.unify(source, known);
        }
    }

    /// The error in a Result, including the standard Poll residual wrappers.
    fn try_return_error(&mut self, result: u32, result_base: u32) -> Option<u32> {
        let nominal = |this: &mut Self, variable| {
            let root = this.find(variable);
            match this.shape[root as usize] {
                Some(Shape::Known(Ty::Struct(id))) => Some(this.prog.base_of(id)),
                Some(Shape::Adt(base, ..)) => Some(base),
                _ => None,
            }
        };
        let standard = |this: &Self, base, name| {
            this.prog.structs[base as usize].name == name
                && this.prog.struct_item.get(base as usize).is_some_and(|&item| item >= this.prog.std_items_from)
        };
        let mut value = result;
        let base = nominal(self, value)?;
        if standard(self, base, "Poll") {
            value = *self.adt_view(value, base).first()?;
            let payload = nominal(self, value)?;
            if standard(self, payload, "Option") {
                value = *self.adt_view(value, payload).first()?;
            }
        }
        (nominal(self, value) == Some(result_base)).then_some(())?;
        self.adt_view(value, result_base).get(1).copied()
    }

    fn finish_try_errs(&mut self) {
        for (error, result_error) in std::mem::take(&mut self.try_errs) {
            let root = self.find(error) as usize;
            let shape = self.shape[root];
            match shape {
                // Preserve the default for an unconstrained error, such as serde's
                // `missing_field("x")?` inside a function returning `Result<V, E>`.
                None if !self.int_lit[root] && !self.float_lit[root] => self.unify(error, result_error),
                // (a literal's error, `o.ok_or(1)?` in a fn of `Result<_, i8>`: of the one type of its kind that std's
                // `From` impls convert into i8 or u8 (or f32), the error's own. Into another (i64, f64), more than one
                // does, and the literal keeps its default, which `From<i32>` / `From<f64>` converts)
                None => {
                    let dest = self.resolve(result_error);
                    if self.int_lit[root] && matches!(dest, Some(Ty::I8 | Ty::U8)) || self.float_lit[root] && dest == Some(Ty::F32) {
                        self.unify(error, result_error);
                    }
                }
                Some(Shape::Adt(..)) => self.settle_open_try_error(error, result_error),
                _ => {}
            }
        }
    }

    /// The error of a `?`, an ADT not known in full, from the one type of its form that converts into the fn's error
    fn settle_open_try_error(&mut self, error: u32, result_error: u32) {
        let root = self.find(error) as usize;
        if matches!(self.shape[root], Some(Shape::Adt(..))) && self.resolve(error).is_none()
            && let Some(dest) = self.resolve(result_error)
            && let Some(source) = self.unique_from_source(error, dest)
        {
            let known = self.known(source);
            self.unify(error, known);
        }
    }

    /// The sole From source compatible with a partially known operand,
    /// including the reflexive conversion.
    fn unique_from_source(&mut self, operand: u32, dest: Ty) -> Option<Ty> {
        let prog = self.prog;
        if prog.has_param(dest) || prog.user_traits.contains("From") {
            return None;
        }
        let mut choice = self.fits(operand, dest, 0).then_some(dest);
        for &(target, ref inputs, count) in prog.impl_targs.get("From").into_iter().flatten() {
            let &[source] = inputs.as_slice() else { continue };
            let mut args = vec![None; count];
            if !prog.match_ty_exact(target, dest, &mut args) {
                continue;
            }
            let source = prog.partial_subst(source, &args);
            if !self.fits(operand, source, 0) {
                continue;
            }
            if prog.has_param(source) || choice.is_some_and(|chosen| chosen != source) {
                return None;
            }
            choice = Some(source);
        }
        choice
    }

    /// The element of each `Box<[T]>` try_into'd into a `Box<[E; N]>`: E (and of a slice into an `&[E; N]` or `[E; N]`)
    fn finish_box_try_into(&mut self) {
        for (t, el) in std::mem::take(&mut self.box_try_into) {
            self.settle_try_into(t, el);
        }
        // (and those of `Box::from(x)`, a boxed slice's)
        for (boxed, source) in std::mem::take(&mut self.boxed_from) {
            let root = self.find(boxed);
            let slice = match self.shape[root as usize] {
                Some(Shape::Bx(slice)) => slice,
                Some(Shape::Known(Ty::Box(slice))) => self.known(*slice),
                _ => continue,
            };
            self.boxed_elements(source, slice);
        }
    }

    /// finish_box_try_into of those whose array is known by now
    #[cold]
    #[inline(never)]
    fn ready_try_into(&mut self) {
        let mut conversions = std::mem::take(&mut self.box_try_into);
        conversions.retain(|&(t, el)| !self.settle_try_into(t, el));
        self.box_try_into = conversions;
    }

    /// The element el of what is try_into'd into t is t's, once t is an array, or a box of one or a reference to one.
    /// Whether it is
    fn settle_try_into(&mut self, t: u32, el: u32) -> bool {
        // (an array whose element is not known yet, `<[_; 2]>::try_from(v)`: its element variable itself)
        let r = self.find(t);
        let arr = match self.shape[r as usize] {
            Some(Shape::Arr(e, _)) => Some(e),
            Some(Shape::Bx(b) | Shape::Ref(_, b)) => {
                let rb = self.find(b);
                match self.shape[rb as usize] {
                    Some(Shape::Arr(e, _)) => Some(e),
                    _ => None,
                }
            }
            _ => None,
        };
        let e = match arr {
            Some(e) => e,
            None => match self.resolve(t) {
                Some(Ty::Box(Ty::Array(e, _)) | Ty::Ref(_, Ty::Array(e, _))) => self.known(**e),
                Some(Ty::Array(e, _)) => self.known(*e),
                _ => return false,
            },
        };
        self.unify(el, e);
        true
    }

    fn finish_closures(&mut self, mark: usize) {
        while self.pending.len() > mark {
            let pending = self.pending.remove(mark);
            // A block argument can leave its scope before an enclosing call
            // supplies the closure's parameter types.
            let captures = if let Some((id, variables, _, _)) = self.clo_info.get(&pending.adt_start) {
                self.prog.closures[id].captures.iter().zip(variables).filter_map(|(name, &variable)| {
                    (self.lookup(name) != Some(variable)).then(|| (name.clone(), variable))
                }).collect()
            } else {
                pending.captures.into_vec()
            };
            let restore_scope = !captures.is_empty();
            if restore_scope {
                self.scopes.push(captures);
            }
            let saved = std::mem::take(&mut self.defer);
            // SAFETY: the inference owns or borrows the expression until pending work is done.
            let closure = unsafe { &*pending.site };
            self.closure_body(closure, &pending.parameters, pending.result);
            self.defer = saved;
            if restore_scope {
                self.scopes.pop();
            }
        }
    }

    /// 識別子のパターンが unit バリアント (`None` など) なら、そのバリアント
    fn unit_variant_ident(&self, r: bool, m: bool, n: &str, sub: &Option<Box<Pat>>) -> Option<(u32, usize)> {
        if r || m || sub.is_some() {
            return None;
        }
        let (sid, vi) = self.prog.variant_by_p(&PPath::of(&path1(n)), None)?;
        (self.prog.structs[sid as usize].variants[vi].kind == VariantKind::Unit).then_some((sid, vi))
    }

    /// 識別子のパターンがリテラルの const (`MAX`) なら、そのリテラル
    fn const_lit(&self, r: bool, m: bool, n: &str, sub: &Option<Box<Pat>>) -> Option<String> {
        if r || m || sub.is_some() || !n.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        let &ci = self.prog.const_index.get(n)?;
        let c = &self.prog.consts[ci as usize];
        if c.stat.is_some() {
            return None;
        }
        match crate::parse::parse_expr(&c.expr).ok()? {
            Expr::Lit(t, _) => Some(t),
            _ => None,
        }
    }

    /// パターンを型変数 v に当て、束縛を今のスコープに入れる
    /// The unit struct a pattern's name is (`S` with `struct S;`), not a variant or a const
    fn unit_struct(&self, n: &str) -> Option<u32> {
        let sid = self.struct_by(&path1(n))?;
        let sd = &self.prog.structs[sid as usize];
        (!sd.is_enum && sd.fields.is_empty() && self.variant_by(&path1(n)).is_none() && !self.prog.const_index.contains_key(n)).then_some(sid)
    }

    fn pat(&mut self, pat: &Pat, v: u32, mode: Option<bool>) {
        match pat {
            Pat::Ident(r, m, n, sub) if self.unit_variant_ident(*r, *m, n, sub).is_some() => {
                let (sid, vi) = self.unit_variant_ident(*r, *m, n, sub).unwrap();
                let (v, _) = self.auto_deref(v, mode);
                // (パスでもう一度引く: self_sid つきの検索と同じ結果になる)
                let _ = (sid, vi);
                if let Some((sid, vi)) = self.variant_by(&path1(n)) {
                    self.pat_fields(v, sid, Some(vi));
                }
            }
            // A slice constant is a pattern of its declared type. Its byte
            // string initializer can have a narrower array type before coercion.
            Pat::Ident(false, false, n, None) if item_like_name(n)
                && self.lookup(n).is_none()
                && self.prog.const_index.get(n.as_str()).is_some_and(|&ci| {
                    let c = &self.prog.consts[ci as usize];
                    c.stat.is_none() && matches!(c.ty, Ty::Ref(_, Ty::Slice(_)))
                }) =>
            {
                let ty = self.prog.consts[self.prog.const_index[n.as_str()] as usize].ty;
                let k = self.known(ty);
                self.unify(v, k);
            }
            Pat::Ident(r, m, n, sub) if self.const_lit(*r, *m, n, sub).is_some() => {
                let t = self.const_lit(*r, *m, n, sub).unwrap();
                let (v, _) = self.auto_deref(v, mode);
                let e = self.lit_var(&t);
                self.unify(v, e);
            }
            // (a const that is not a literal (`const X: u64 = !0 as u16 as u64;`): the scrutinee has its type)
            Pat::Ident(false, false, n, None)
                if item_like_name(n)
                    && self.lookup(n).is_none()
                    && self.prog.const_index.get(n.as_str()).is_some_and(|&ci| self.prog.consts[ci as usize].stat.is_none()) =>
            {
                let ci = self.prog.const_index[n.as_str()];
                let t = self.prog.consts[ci as usize].ty;
                let (v, _) = self.auto_deref(v, mode);
                let k = self.known(t);
                self.unify(v, k);
            }
            // (a unit struct (`Some(S)` with `struct S;`): the scrutinee is S, the pattern binds nothing)
            Pat::Ident(false, false, n, None) if item_like_name(n) && self.lookup(n).is_none() && self.unit_struct(n).is_some() => {
                let sid = self.unit_struct(n).unwrap();
                let (v, _) = self.auto_deref(v, mode);
                self.pat_fields(v, sid, None);
            }
            Pat::Ident(r, m, n, sub) => {
                if let Some(sub) = sub {
                    self.pat(sub, v, mode);
                }
                let mode = if *r { Some(*m) } else { mode };
                let binding = self.bind_name(n.clone(), v, mode);
                if binding != v {
                    self.copy_path_type(v, binding);
                }
            }
            Pat::Ref(m, p) => {
                // (a scrutinee of no type yet is a reference: `match get() { &S => .. }`)
                let r = self.find(v);
                let i = if self.shape[r as usize].is_none() {
                    let i = self.var();
                    let rv = self.with(Shape::Ref(*m, i));
                    self.unify(v, rv);
                    i
                } else {
                    self.deref_var(v)
                };
                self.copy_path_type(v, i);
                self.pat(p, i, None);
            }
            Pat::Or(cs, _) => {
                // (the alternatives bind the same names, each of one type: `Ok(y) | Err(y)` makes the error type the
                // ok one. The first alternative's bindings are the names, the others' are unified with them)
                let n0 = self.scopes.last().map_or(0, |s| s.len());
                let mut n1 = None;
                for c in cs {
                    let k = self.scopes.last().map_or(0, |s| s.len());
                    self.pat(c, v, mode);
                    let Some(n1) = n1 else {
                        n1 = Some(self.scopes.last().map_or(0, |s| s.len()));
                        continue;
                    };
                    let Some(sc) = self.scopes.last_mut() else { continue };
                    let new: Vec<(String, u32)> = sc.drain(k.max(n1)..).collect();
                    for (n, x) in new {
                        if let Some(y) = self.scopes.last().and_then(|sc| sc[n0..n1].iter().find(|b| b.0 == n)).map(|b| b.1) {
                            // (not a `ref y` with a `y`: bindings of two modes are E0409, the type check's to report)
                            let refd = |me: &mut Self, v: u32| {
                                let r = me.find(v);
                                matches!(me.shape[r as usize], Some(Shape::Ref(..)))
                            };
                            if refd(self, x) == refd(self, y) {
                                self.unify(x, y);
                            }
                        }
                    }
                }
            }
            Pat::Lit(e) => {
                // (a string or byte string, a literal of a reference's type: rustc takes no reference off for it, so
                // `match &tag { b"NAME" => .. }` makes tag a `[u8; 4]`. Only a reference to a reference is taken off, as
                // the type check reports it)
                let refd = matches!(&**e, Expr::Lit(t, _) if t.starts_with(['"', 'r']) || t.starts_with("b\"") || t.starts_with("br"));
                // A qualified constant matches its value directly, including
                // any references in the constant's declared type.
                if matches!(e.as_ref(), Expr::Path(Some(_), _)) {
                    let value = self.expr(e);
                    self.unify(v, value);
                    return;
                }
                let (v, _) = if refd { self.deref_refs_to_ref(v, mode) } else { self.auto_deref(v, mode) };
                let e = match &**e {
                    Expr::Lit(t, _) => self.lit_var(t),
                    e => self.expr(e),
                };
                self.unify(v, e);
            }
            Pat::Range(a, b, _) => {
                let (v, _) = self.auto_deref(v, mode);
                for e in a.iter().chain(b.iter()) {
                    let e = self.expr(e);
                    self.unify(v, e);
                }
            }
            Pat::Path(p) => {
                let (v, _) = self.auto_deref(v, mode);
                if let Some((sid, vi)) = self.variant_by(p) {
                    self.pat_fields(v, sid, Some(vi));
                } else if let Some(sid) = self.struct_by(p).or_else(|| self.struct_by_turbofish(p)).filter(|&sid| {
                    let sd = &self.prog.structs[sid as usize];
                    !sd.is_enum && sd.fields.is_empty()
                }) {
                    self.pat_turbofish(v, p, sid);
                    self.pat_fields(v, sid, None);
                } else if let Some(ci) = self.prog.root_const(p) {
                    let ty = self.prog.consts[ci as usize].ty;
                    let value = self.known(ty);
                    self.unify(v, value);
                } else if let Some(ty) = self.pattern_const_ty(p) {
                    let value = self.known(ty);
                    self.unify(v, value);
                }
            }
            Pat::TupleStruct(p, elems) => {
                let option_path = self.path_values.get(&v).and_then(|path| path.unwrap(PathWrapper::Option));
                let option_text = self.os_texts.as_deref().and_then(|h| h.options.get(&v)).copied();
                let (v, mode) = self.auto_deref(v, mode);
                let fts: Vec<u32> = if let Some((sid, vi)) = self.variant_by(p).or_else(|| self.variant_of_value(p, v)) {
                    let value = self.resolve(v);
                    let sid = self.prog.specialized_cow_variant(sid, value).unwrap_or(sid);
                    self.pat_turbofish(v, p, sid);
                    let fields = self.pat_fields(v, sid, Some(vi));
                    if (option_path.is_some() || option_text.is_some())
                        && let [(_, payload)] = fields.as_slice()
                        && self.prog.structs[sid as usize].variants[vi].name == "Some"
                        && self.prog.struct_index.get("Option") == Some(&self.prog.base_of(sid))
                        && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&item| item >= self.prog.std_items_from)
                    {
                        if let Some(path) = option_path {
                            self.path_values.insert(*payload, path);
                        }
                        if let Some(kind) = option_text {
                            self.set_os_text(*payload, kind);
                        }
                    }
                    fields.into_iter().map(|f| f.1).collect()
                } else if let Some(sid) = self.struct_by(p).or_else(|| self.struct_by_turbofish(p)) {
                    self.pat_turbofish(v, p, sid);
                    self.pat_fields(v, sid, None).into_iter().map(|f| f.1).collect()
                } else {
                    return;
                };
                self.pat_elems(elems, &fts, mode);
            }
            // (`|()| 3`: the unit type, not the struct of an empty tuple (`E::<_>(|()| 3)` with `struct E<I>(fn(I) -> u8)`))
            Pat::Tuple(elems) if elems.is_empty() => {
                let (v, _) = self.auto_deref(v, mode);
                let u = self.known(Ty::Unit);
                self.unify(v, u);
            }
            Pat::Tuple(elems) => {
                let (v, mode) = self.auto_deref(v, mode);
                // (with a `..`, `(_, fut, ..)` of tokio's `join!`: the tuple the value is, whose arity the pattern
                // does not say; one not known yet is left to what the value's own type says later)
                let base = if elems.iter().any(|p| matches!(p, Pat::Rest)) {
                    let r = self.find(v);
                    let sid = match self.shape[r as usize] {
                        Some(Shape::Adt(sid, ..)) => sid,
                        Some(Shape::Known(Ty::Struct(sid))) => sid,
                        _ => return,
                    };
                    if !self.prog.is_tuple(sid) {
                        return;
                    }
                    self.prog.base_of(sid)
                } else {
                    self.prog.tuple_base(elems.len())
                };
                let fts: Vec<u32> = self.pat_fields(v, base, None).into_iter().map(|f| f.1).collect();
                self.pat_elems(elems, &fts, mode);
            }
            Pat::Struct(p, fps, _) => {
                let (v, mode) = self.auto_deref(v, mode);
                // (a unit variant has no fields: `Skip { iter, .. }` is the struct, even with `use E::*`'s variant `Skip`)
                let variant = self.variant_by(p).filter(|&(sid, vi)| fps.is_empty() || !self.prog.structs[sid as usize].variants[vi].fields.is_empty() || self.struct_by(p).is_none());
                let variant = variant.or_else(|| self.variant_of_value(p, v));
                let fields = if let Some((sid, vi)) = variant {
                    self.pat_turbofish(v, p, sid);
                    self.pat_fields(v, sid, Some(vi))
                } else if let Some(sid) = self.struct_by(p).or_else(|| self.struct_by_turbofish(p)) {
                    self.pat_turbofish(v, p, sid);
                    self.pat_fields(v, sid, None)
                } else if let Some(Ok((sid, arity))) = self.prog.generic_record_alias(p, self.env, self.edition) {
                    // A type written on a record pattern can constrain an
                    // earlier constructor through the alias's substitution.
                    let alias = self.known_g(Ty::Struct(sid), &mut vec![None; arity]);
                    self.written += 1;
                    self.unify(v, alias);
                    self.written -= 1;
                    self.pat_fields(v, sid, None)
                } else {
                    return;
                };
                for (name, fp) in fps {
                    if let Some(&(_, ft)) = fields.iter().find(|f| &f.0 == name) {
                        self.pat(fp, ft, mode);
                    }
                }
            }
            // `[a, b, rest @ ..]`: the elements take the element type; a binding of `..` is a slice of them
            Pat::Slice(elems) => {
                let (v, mode) = self.auto_deref(v, mode);
                let mut t = self.resolve(v);
                while let Some(Ty::Ref(_, i)) = t {
                    t = Some(*i);
                }
                let root = self.find(v);
                let exact = !elems.iter().any(|pattern| {
                    matches!(pattern, Pat::Rest)
                        || matches!(pattern, Pat::Ident(_, _, _, Some(rest)) if matches!(&**rest, Pat::Rest))
                });
                // A fixed slice pattern on an unconstrained scrutinee fixes its array length.
                // Share the element variable across bindings, including the temporaries
                // introduced by a destructuring assignment.
                if exact && self.shape[root as usize].is_none() {
                    let element = self.var();
                    let array = self.with(Shape::Arr(element, elems.len() as u32));
                    self.unify(v, array);
                }
                let root = self.find(v);
                if exact && let Some(length) = self.len_vars.get(&root).copied() {
                    let fixed = self.known(Ty::Array(intern(Ty::Unit), elems.len() as u32));
                    self.unify(length, fixed);
                }
                // (the element's variable first: `let v = [1, 2]; let [a, _] = v;` resolves v to `[i32; 2]` by the
                // literals' default, and a known i32 for the elements would not tell `let _: usize = a` or a `[D::C, _]`
                // with `const C: usize` back to the literals, as rustc's inference does)
                let elem = match (t, self.shape[root as usize]) {
                    (_, Some(Shape::Slc(e)) | Some(Shape::Arr(e, _))) => e,
                    (Some(Ty::Slice(e)) | Some(Ty::Array(e, _)), _) => self.known(*e),
                    _ => return,
                };
                for p in elems {
                    match p {
                        Pat::Rest => {}
                        Pat::Ident(_, _, _, Some(sub)) if matches!(&**sub, Pat::Rest) => {
                            // An array rest is another array, including when
                            // it has zero elements. Keep the element variable.
                            let count = match (t, self.shape[root as usize]) {
                                (Some(Ty::Array(_, n)), _) | (_, Some(Shape::Arr(_, n))) => n.checked_sub(elems.len() as u32 - 1),
                                _ => None,
                            };
                            let sl = self.with(count.map_or(Shape::Slc(elem), |n| Shape::Arr(elem, n)));
                            self.pat(p, sl, mode);
                        }
                        p => self.pat(p, elem, mode),
                    }
                }
            }
            _ => {}
        }
    }

    fn pat_elems(&mut self, elems: &[Pat], fts: &[u32], mode: Option<bool>) {
        let rest = elems.iter().position(|p| matches!(p, Pat::Rest));
        for (i, p) in elems.iter().enumerate() {
            let fi = match rest {
                Some(r) if i == r => continue,
                Some(r) if i > r => fts.len().wrapping_sub(elems.len() - i),
                _ => i,
            };
            if let Some(&ft) = fts.get(fi) {
                self.pat(p, ft, mode);
            }
        }
    }

    /// Preserve the written generic type of a binding when an owned value is destructured.
    #[cold]
    fn written_pattern_bindings(&mut self, pat: &Pat, ty: Ty, start: usize) {
        match (pat, ty) {
            (Pat::Ident(false, _, name, None), _) => {
                if let Some(&(_, variable)) = self.scopes.last().and_then(|scope| scope[start..].iter().rev().find(|(n, _)| n == name)) {
                    self.gen_vars.push((variable, ty));
                    if let (Some(root), Ty::Param(parameter)) = (self.gen_root, ty)
                        && let Some((_, bounds)) = self.prog.sigs[root as usize].generics.get(parameter as usize)
                        && let Some(target) = into_bound_target(self.prog, bounds, self.env, self.edition)
                    {
                        self.into_of.push((IntoSource::Value(variable), target));
                    }
                }
            }
            (Pat::Struct(_, patterns, _), Ty::Struct(id)) => {
                let base = &self.prog.structs[self.prog.base_of(id) as usize];
                let args = &self.prog.structs[id as usize].args;
                if base.variants.is_empty() && base.generics.len() == args.len() {
                    for (name, pat) in patterns {
                        if let Some((_, field, _)) = base.fields.iter().find(|(n, _, _)| n == name) {
                            let ty = self.prog.subst(*field, args);
                            self.written_pattern_bindings(pat, ty, start);
                        }
                    }
                }
            }
            (Pat::TupleStruct(path, patterns), Ty::Struct(id)) => {
                let base = self.prog.base_of(id);
                let Some((owner, variant)) = self.variant_by(path) else { return };
                if self.prog.base_of(owner) != base { return; }
                let fields = &self.prog.structs[base as usize].variants[variant].fields;
                let args = &self.prog.structs[id as usize].args;
                if patterns.len() == fields.len() && !patterns.iter().any(|pat| matches!(pat, Pat::Rest)) {
                    for (pat, (_, field, _)) in patterns.iter().zip(fields) {
                        let field = self.prog.subst(*field, args);
                        self.written_pattern_bindings(pat, field, start);
                    }
                }
            }
            (Pat::Tuple(patterns), Ty::Struct(id)) if self.prog.is_tuple(id) => {
                let args = &self.prog.structs[id as usize].args;
                if patterns.len() == args.len() && !patterns.iter().any(|p| matches!(p, Pat::Rest)) {
                    for (pat, &arg) in patterns.iter().zip(args) {
                        self.written_pattern_bindings(pat, arg, start);
                    }
                }
            }
            (Pat::Slice(patterns), Ty::Array(item, _)) => {
                for pat in patterns {
                    self.written_pattern_bindings(pat, *item, start);
                }
            }
            _ => {}
        }
    }

    fn block(&mut self, b: &Block) -> u32 {
        self.block_expected(b, None)
    }

    fn block_expected(&mut self, b: &Block, expected: Option<u32>) -> u32 {
        self.scopes.push(vec![]);
        let mut res = None;
        let n = b.stmts.len();
        for (i, st) in b.stmts.iter().enumerate() {
            // (the operators of a sum whose S an earlier statement gave, before the uses of their results)
            if !self.sum_ops.is_empty() {
                self.link_sum_ops(false);
            }
            match st {
                Stmt::Let(pat, ann_ty, init, otherwise, ..) => {
                    let ann_len = ann_ty.as_ref().and_then(|t| match t {
                        // A loop can break with references to arrays of
                        // different lengths. Keep the written slice target
                        // while inferring its element across all exits.
                        PTy::Ref(_, mutable, inner) if matches!(&**inner, PTy::Slice(t) if matches!(**t, PTy::Infer))
                            && matches!(init, Some(Expr::Loop(..))) =>
                        {
                            let elem = self.var();
                            let slice = self.with(Shape::Slc(elem));
                            Some(self.with(Shape::Ref(*mutable, slice)))
                        }
                        PTy::Array(_, n) if crate::ast_types::infer_array_len(n) => Some(self.ty_var(t)),
                        PTy::Array(inner, len) if matches!(**inner, PTy::Infer) => {
                            let Ty::Array(_, n) = self.parse_ty(&PTy::Array(Box::new(PTy::Tuple(vec![])), len.clone()))? else { return None };
                            let elem = self.var();
                            Some(self.with(Shape::Arr(elem, n)))
                        }
                        _ => None,
                    });
                    let ann = if ann_len.is_none() { ann_ty.as_ref().and_then(|t| self.parse_ty(t)) } else { None };
                    if !self.prog.as_ref_text_targets.is_empty() && ann == Some(Ty::Ref(false, intern(Ty::Str)))
                        && let (Some(written), Some(init)) = (ann_ty, init)
                        && let call @ Expr::MethodCall(_, method, generics, args, _) = crate::program::strip_parens(init)
                        && method == "as_ref" && generics.is_empty() && args.is_empty()
                        && let Ok(crate::types::TySyn::Ref(false, target)) = crate::ast_types::tysyn(written, None)
                        && let Some(target) = self.prog.text_target(&target)
                    {
                        self.as_ref_text_results.insert(call as *const Expr as usize, target);
                    }
                    // (an annotation with holes over a path call, `let r: Result<Label, _> = TryFrom::try_from(x);` of
                    // prost's enumeration getters: its written parts tell the call's Self apart, which the blanket
                    // `impl TryFrom<U> for T` would otherwise take as x's type)
                    let holes = ann_len.is_none() && !matches!(ann_ty, Some(PTy::Fn(..)))
                        && ann.is_none_or(|t| self.prog.has_param(t))
                        && ann_ty.as_ref().is_some_and(crate::ast_summary::has_infer)
                        && init.as_ref().is_some_and(|init| matches!(crate::program::strip_parens(init),
                            Expr::Call(f, _) if matches!(&**f, Expr::Path(None, p) if p.segs.len() >= 2)));
                    let v = match init {
                        Some(init) if let Some(array) = ann_len => {
                            let init = self.expr_expected_var(init, Some(array));
                            self.unify(array, init);
                            array
                        }
                        Some(init) if holes => {
                            let written = self.ty_var(ann_ty.as_ref().unwrap());
                            let init = self.expr_expected_var(init, Some(written));
                            self.unify(written, init);
                            written
                        }
                        // (`let d: DurationSigned = S::deserialize_as(de)?;`: the annotation is what the `?` gives,
                        // which tells a path call's impls apart (try_call_expected), whatever the mode)
                        Some(init) if let Some(t) = ann.filter(|&t| !self.prog.has_param(t))
                            && matches!(crate::program::strip_parens(init), Expr::Try(x)
                                if matches!(crate::program::strip_parens(x), Expr::Call(f, _) if matches!(&**f, Expr::Path(None, _)))) =>
                        {
                            let expected = self.known(t);
                            self.expr_expected_var(init, Some(expected))
                        }
                        // A qualified method used as a value has one signature shared
                        // by its binding and all calls through that binding.
                        Some(Expr::Path(Some(owner), p)) if ann.is_none() && let [tr, method] = p.segs.as_slice()
                            // A generic caller's own parameter is rigid. Leave those
                            // receivers to the qualified call checker and its bounds.
                            && method.args.is_empty()
                            && self.parse_ty(owner).is_some_and(|t| !self.prog.has_param(t))
                            && let Some(&id) = self.prog.traits.get(&tr.name).and_then(|ids| ids.iter().find(|&&id| {
                                self.prog.names[id as usize].rsplit("::").next() == Some(method.name.as_str())
                            }))
                            && let sig = &self.prog.sigs[id as usize]
                            && sig.has_self && !sig.generics.is_empty()
                        => {
                            let pointer = intern_fn(FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params: sig.pointer_params().to_vec(), ret: sig.ret });
                            let mut variables = vec![None; sig.generics.len()];
                            let args = tr.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None });
                            for (v, pt) in variables.iter_mut().zip(std::iter::once(&**owner).chain(args)) {
                                if let Some(t) = self.parse_ty(pt).filter(|&t| !self.prog.has_param(t)) {
                                    *v = Some(self.known(t));
                                }
                            }
                            self.known_g(Ty::Fn(pointer), &mut variables)
                        }
                        Some(init) => self.expr_expected(init, ann),
                        // (`let [b, c];`: an array of as many elements, which the bindings' uses decide)
                        None if ann_len.is_none() && ann.is_none() && let Pat::Slice(ps) = pat && !ps.iter().any(|p| matches!(p, Pat::Rest) || matches!(p, Pat::Ident(_, _, _, Some(_)))) => {
                            let el = self.var();
                            self.with(Shape::Arr(el, ps.len() as u32))
                        }
                        None => ann_len.unwrap_or_else(|| self.var()),
                    };
                    // (a fn pointer type with holes, `let x: fn(u32) -> _ = make();`: its parameters and result
                    // variables, which the uses decide (`let y: u8 = x(22)`))
                    let fn_holes = matches!(ann_ty, Some(PTy::Fn(..))) && ann.is_some_and(|t| self.prog.has_param(t));
                    let ann = if fn_holes {
                        let av = self.ty_var(ann_ty.as_ref().unwrap());
                        self.unify(v, av);
                        None
                    } else if holes {
                        None
                    } else {
                        ann
                    };
                    // (注釈が完全な型なら変数はその型: `let s: &[T] = &v;` の強制変換で初期値の型と違ってよい)
                    let v = match ann {
                        Some(t) => {
                            let k = self.known(t);
                            // Keep a concrete scrutinee's type. A mismatch belongs
                            // to the let-else statement, not the preceding binding.
                            let conflict = otherwise.is_some() && matches!(init, Some(Expr::Path(None, _)))
                                && !self.prog.has_param(t) && self.resolve(v).is_some_and(|ty| ty != t && !self.prog.has_param(ty));
                            if !conflict {
                                if matches!(t, Ty::Ref(_, Ty::Dyn(_))) {
                                    self.unify_assigned(k, v);
                                } else {
                                    self.unify(v, k);
                                }
                            }
                            // A slice binding keeps the written slice shape even when its element type is inferred
                            // from an initializer that borrows an array or Vec.
                            if self.prog.has_param(t) && !matches!(t, Ty::Ref(_, Ty::Slice(_))) { v } else { k }
                        }
                        // A diverging initializer may coerce to the type
                        // required by a later use of the binding.
                        None if ann_ty.is_none() && matches!(init, Some(Expr::Return(..))) => {
                            let hole = self.var();
                            self.diverging_arguments.push(hole);
                            hole
                        }
                        None => v,
                    };
                    if ann.is_some() && !self.int_into_conversions.is_empty() {
                        self.box_int_into();
                    }
                    // (`let [y, cb, cr]: &[_; 3] = data.try_into().unwrap();`: the slice's element, before the
                    // bindings' uses ask what they are)
                    if !self.box_try_into.is_empty() && ann_ty.as_ref().is_some_and(crate::ast_summary::has_infer) {
                        self.ready_try_into();
                    }
                    // A written collection shape determines its item before later uses
                    // can coerce it, including when `?` unwraps a fallible collect.
                    if !self.s.collects.is_empty() {
                        let mut call = init.as_ref();
                        while let Some(Expr::Paren(x) | Expr::Try(x)) = call {
                            call = Some(x);
                        }
                        if matches!(call, Some(Expr::MethodCall(_, m, tf, _, _))
                            if matches!(m.as_str(), "collect" | "unzip") && (ann.is_some() || !tf.is_empty()))
                        {
                            self.s.ready_collects();
                        }
                    }
                    if !self.s.partitions.is_empty() && matches!(init.as_ref(), Some(Expr::MethodCall(_, m, _, a, _)) if m == "partition" && a.len() == 1) {
                        self.s.ready_partitions();
                    }
                    if self.no_record == 0 {
                        self.lets.push((stmt_key(st), v));
                        if self.user && init.is_none() && (ann_ty.is_none() || ann_len.is_some())
                            && let Stmt::Let(Pat::Ident(..), .., at) = st
                        {
                            self.deferred_locals.push((v, ann_len.is_some(), *at));
                        }
                        if self.user && ann_ty.is_none() && let Some(Expr::Call(f, args)) = init
                            && args.is_empty() && let Expr::Path(None, path) = &**f
                        {
                            self.open_calls.push((v, path.pos));
                        }
                        if self.user && ann_ty.is_none() && matches!(pat, Pat::Ident(..))
                            && let Some(Expr::Call(f, args)) = init
                            && let Expr::Path(None, path) = &**f
                            && let Stmt::Let(.., at) = st
                        {
                            if args.is_empty() && matches!(path.segs.as_slice(), [.., tr, fun]
                                if tr.name == "Default" && tr.args.is_empty() && fun.name == "default")
                            {
                                self.open_defaults.push((v, *at));
                            } else if let [Expr::Path(None, field)] = args.as_slice()
                                && field.segs.last().is_some_and(|s| s.name == "PhantomData" && s.args.is_empty())
                                && let Some(sid) = self.struct_by(path)
                                && !self.prog.structs[sid as usize].generics.is_empty()
                            {
                                self.open_constructors.push((v, *at));
                            }
                        }
                        if !self.sums.is_empty() && ann.is_none() && self.user
                            && matches!(pat, Pat::Ident(false, _, _, None) | Pat::Wild)
                            && let Stmt::Let(.., at) = st
                        {
                            // (the pattern's, after `let `)
                            self.sum_lets.push((v, crate::parse::Pos { line: at.line, col: at.col + 4 }));
                        }
                    }
                    let written = if self.gen_root.is_some() && self.clo_depth == 0 {
                        match ann_ty {
                            Some(t) => self.gen_ann(t),
                            None => init.as_ref().and_then(|i| self.gen_ty(i, 0)),
                        }
                    } else {
                        None
                    };
                    // The else block sees the outer bindings and can constrain the function's return type.
                    if let Some(otherwise) = otherwise {
                        self.block(otherwise);
                    }
                    // (a written type's Path, also for a pattern that takes the value apart: `let Some(p):
                    // Option<Arc<Path>> = ..` binds a path behind the Arc)
                    if self.prog.track_path_values {
                        if matches!(pat, Pat::Ident(false, _, _, None)) && match ann_ty {
                            Some(ty) => self.written_path_slice_type(ty),
                            None => init.as_ref().is_some_and(|e| self.path_slice_value(e)),
                        } {
                            self.path_slice_vars.insert(v);
                        }
                        let path = match ann_ty {
                            Some(ty) => self.written_path_type(ty),
                            None if matches!(pat, Pat::Ident(false, _, _, None))
                                && init.as_ref().is_some_and(|e| self.path_value(e)) => Some(PathNesting::PATH),
                            None => None,
                        };
                        if let Some(path) = path {
                            self.path_values.insert(v, path);
                        }
                    }
                    // (the item of an iterator the generic body writes, found before the pattern binds its names, which
                    // may shadow the iterator's: `let mut i = i.peekable();`)
                    let let_item = match init {
                        Some(init) if written.is_none() && self.gen_root.is_some() && self.clo_depth == 0 && ann_ty.is_none() => {
                            self.let_iterator_item(pat, init)
                        }
                        _ => None,
                    };
                    let bindings_start = self.scopes.last().unwrap().len();
                    if !self.prog.bound_inherent_methods.is_empty() && self.gen_root.is_some() && written.is_none()
                        && matches!(pat, Pat::Ident(false, _, _, None))
                        && match ann_ty {
                            Some(ty) => self.names_no_param(&format!("{ty:?}")),
                            None => init.as_ref().is_some_and(|init| self.never_param(init, false)),
                        }
                    {
                        self.not_param_vars.insert(v);
                    }
                    match pat {
                        // (`let ref x = e;` binds a reference to e's value: as a pattern)
                        Pat::Ident(false, _, n, None) => {
                            if self.prog.track_os_text() && let Some(ty) = ann_ty {
                                self.record_written_os_text(v, ty);
                            }
                            self.scopes.last_mut().unwrap().push((n.clone(), v));
                            // (`let b = bar();` of a `bar() -> impl Into<X>`: `b.into()` is X, as for a parameter
                            // `b: impl Into<X>`)
                            if ann.is_none() && !self.prog.opaque_return_bounds.is_empty()
                                && let Some(init) = init
                                && let Some(target) = self.opaque_conversion_target(init, "Into")
                            {
                                self.into_of.push((IntoSource::Value(v), target));
                            }
                        }
                        p => self.pat(p, v, None),
                    }
                    if let Some(written) = written {
                        self.written_pattern_bindings(pat, written, bindings_start);
                    } else if let Some(item) = let_item {
                        self.written_let_items(pat, item, bindings_start);
                    }
                }
                Stmt::Expr(e, semi) => {
                    // (文の位置の `println!(..);` は syn では Stmt::Macro: 書式の変数だけ見る)
                    if let Expr::Macro(p, g, sp) = e {
                        self.mbase = sp.at;
                        if i + 1 == n && diverging_macro(p) {
                            // (a panic's format arguments still, as format!'s: `if x > m { panic!("{}", 8 *
                            // size_of::<u16>()); }`, the literal a usize by the call's result)
                            if is_fmt_macro(p) {
                                self.fmt_width_vars(p, g);
                            }
                            res = Some(self.var());
                            continue;
                        }
                        if *semi || i + 1 < n {
                            if is_fmt_macro(p) {
                                self.fmt_width_vars(p, g);
                            } else if matches!(macro_name(p), "assert" | "debug_assert" | "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" | "ready" | "vec") {
                                self.macro_expr(p, g);
                            }
                            continue;
                        }
                    }
                    let v = if i + 1 == n && !*semi && expected.is_some() {
                        if self.ordered_arguments {
                            self.expr_for_param(e, expected)
                        } else {
                            self.expr_expected_var(e, expected)
                        }
                    } else {
                        self.expr(e)
                    };
                    if i + 1 == n && !*semi {
                        res = Some(v);
                    }
                    if i + 1 == n && *semi && diverges(e) {
                        res = Some(self.var());
                    }
                }
                Stmt::Item(_) => {}
            }
        }
        self.scopes.pop();
        res.unwrap_or_else(|| self.known(Ty::Unit))
    }

    fn receiver_args(&mut self, id: u32, recv: u32, vars: &mut Vec<Option<u32>>) {
        let sig = &self.prog.sigs[id as usize];
        if sig.trait_of.is_some() {
            vars[0] = Some(recv);
            self.callable_default_args(id, vars);
        } else if let Some(st) = sig.self_ty {
            let k = self.known_g(st, vars);
            self.unify(k, recv);
            // (a receiver with an unsized tail, `RefCell<dyn Obs>` of `c.borrow_mut()`: the unification takes it as a
            // coercion's target, T left open (any type implementing Obs), but a receiver is not coerced: T is dyn Obs)
            // (only the unsized arguments, which that leaves open: another one is unified already, and the resolved
            // receiver has an open literal's default in it, `i32` for the A of `W<_, dyn Obs>` made with `a: 1`)
            let mut t = self.resolve(recv);
            while let Some(Ty::Ref(_, i) | Ty::Box(i)) = t {
                t = Some(*i);
            }
            if let Some(t) = t.filter(|t| t.is_dst_struct()) {
                let mut sol = vec![None; vars.len()];
                if self.prog.match_ty(st, t, &mut sol) {
                    for (p, s) in sol.into_iter().enumerate() {
                        if let Some(s) = s.filter(|s| matches!(s, Ty::Dyn(_) | Ty::Str | Ty::Slice(_)) || s.is_dst_struct()) {
                            let k = self.known(s);
                            match vars[p] {
                                Some(v) => self.unify(v, k),
                                None => vars[p] = Some(k),
                            }
                        }
                    }
                }
            }
        } else if self.prog.names[id as usize] == "__exr_array_map" {
            // (the free helper an array's `map` calls: its array parameter is the receiver, `[T; N]`)
            let p0 = sig.params[0];
            let k = self.known_g(p0, vars);
            self.unify(k, recv);
        }
    }

    /// A receiver with number literals or unknown types in it, of a method n that the program's traits give references
    /// (`impl Tr for &[u8]`): where one of the impls fits, rustc's probe makes the receiver what the impl is for
    /// (`[1, 2].n()` a `[u8; 2]`, `Some(1).n()` an `Option<u8>`)
    #[cold]
    #[inline(never)]
    fn narrow_to_ref_impl(&mut self, receiver: u32, n: &str) {
        let mut impls = None;
        let mut cur = receiver;
        for _ in 0..8 {
            let r = self.find(cur) as usize;
            match self.shape[r] {
                Some(Shape::Known(_)) => return,
                None if !self.int_lit[r] && !self.float_lit[r] => return,
                // (a method of the type's own is first: `v.len()` of a Vec beside `impl ReadRef for &[u8]`'s `len`)
                Some(Shape::Adt(base, ..)) if self.prog.self_method(base, n).is_some() => return,
                Some(Shape::Slc(_)) if crate::program::Program::std_inherent(Ty::Slice(&Ty::Unit), n) => return,
                _ => {}
            }
            if impls.is_none() {
                let Some(found) = self.prog.ref_self_impls(n) else { return };
                impls = Some(found);
            }
            let mut fitting = None;
            for &t in impls.iter().flatten() {
                let Ty::Ref(_, of) = t else { continue };
                if self.fits(cur, *of, 0) {
                    if self.prog.has_param(*of) || fitting.is_some_and(|x| x != *of) {
                        return;
                    }
                    fitting = Some(*of);
                }
            }
            if let Some(of) = fitting {
                let known = self.known(of);
                self.unify(cur, known);
                return;
            }
            cur = match self.shape[r] {
                Some(Shape::Ref(..) | Shape::Bx(_) | Shape::Adt(..)) => self.deref_var(cur),
                Some(Shape::Arr(element, _)) => self.with(Shape::Slc(element)),
                _ => return,
            };
        }
    }

    /// The one integer type a trait impl for a shared reference to which has the method n (`isize::__ref_n` of `impl
    /// Get for &isize`), or Never for two
    #[cold]
    #[inline(never)]
    fn int_ref_impl_hit(&self, n: &str) -> Option<Ty> {
        let rn = format!("__ref_{n}");
        let mut hit = None;
        for t in [Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::I128, Ty::Isize, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize] {
            let of_ref = self.prog.prim_method(t, &rn).is_some_and(|id| {
                let sig = &self.prog.sigs[id as usize];
                sig.impl_trait.is_some() && matches!(sig.self_ty, Some(Ty::Ref(false, i)) if *i == t)
            });
            if of_ref {
                hit = if hit.is_none() { Some(t) } else { Some(Ty::Never) };
            }
        }
        hit
    }

    /// The element of a receiver r that is a Vec, array or slice of number literals (through references), with the
    /// one element type the program's impls of a trait with the method n for slices or arrays of numbers take: rustc's
    /// probe unifies `{integer}` with it (`vec![300, 2].m()` with `impl M for [u16]` is a `Vec<u16>`, `[0; 2].m()` with
    /// `impl M for [u32; 2]` a `[u32; 2]`). Nothing where a generic impl of such a trait could take the element, the
    /// type has an inherent method of the name, or two element types fit
    #[cold]
    #[inline(never)]
    fn narrow_literal_elems(&mut self, r: u32, n: &str) {
        let mut v = self.find(r);
        for _ in 0..4 {
            let Some(Shape::Ref(_, i)) = self.shape[v as usize] else { break };
            v = self.find(i);
        }
        // (the element and whether the receiver is an array, which an impl for an array type alone takes)
        let (e, arr) = match self.shape[v as usize] {
            Some(Shape::Slc(e)) => (e, false),
            Some(Shape::Arr(e, _)) => (e, true),
            Some(Shape::Adt(b, start, 1)) if self.is_vec(b) && self.prog.self_method(b, n).is_none() => (self.adt_args[start as usize], false),
            _ => return,
        };
        let er = self.find(e) as usize;
        let (int, float) = (self.int_lit[er], self.float_lit[er]);
        if self.shape[er].is_some() || !(int || float) || crate::program::Program::std_inherent(Ty::Slice(&Ty::Unit), n) {
            return;
        }
        let has = |tr: &String| self.prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(n)));
        let pats = self.prog.slice_impl_pats.iter().map(|p| (p.0, &p.1)).chain(self.prog.ref_impl_pats.iter().map(|p| (p.0, &p.1)));
        let mut pick = None;
        for (pt, tr) in pats {
            let core = match pt {
                Ty::Ref(_, i) => *i,
                t => t,
            };
            let (x, of_arr) = match core {
                Ty::Slice(x) => (*x, false),
                Ty::Array(x, _) => (*x, true),
                _ => continue,
            };
            if of_arr && !arr || !has(tr) {
                continue;
            }
            if self.prog.has_param(x) {
                return;
            }
            if !self.prog.user_traits.contains(tr.as_str()) || !(int && x.is_int() || float && x.is_float()) {
                continue;
            }
            match pick {
                None => pick = Some(x),
                Some(p) if p == x => {}
                Some(_) => return,
            }
        }
        if let Some(x) = pick {
            let k = self.known(x);
            self.unify(e, k);
        }
    }

    #[inline]
    fn has_user_seq_impls(&mut self) -> bool {
        let p = self.prog;
        *self.user_seq_impls.get_or_insert_with(|| {
            p.slice_impl_pats.iter().map(|x| &x.1).chain(p.ref_impl_pats.iter().map(|x| &x.1)).any(|tr| p.user_traits.contains(tr.as_str()))
        })
    }

    /// The method `n` of a trait impl for a reference to the struct sid (`De::__ref_n`), and whether the reference
    /// is `&mut`
    #[cold]
    #[inline(never)]
    fn struct_ref_impl_method(&self, sid: u32, n: &str) -> Option<(u32, bool)> {
        // (asked of every method call on a struct that finds no method of its own: first whether any such impl is
        // for a reference to this struct)
        let base = self.prog.base_of(sid);
        let of_struct = |t: Ty| matches!(t, Ty::Ref(_, &Ty::Struct(s)) if self.prog.base_of(s) == base);
        if !self.prog.ref_impls.iter().any(|(t, _)| of_struct(*t)) && !self.prog.ref_impl_pats.iter().any(|p| of_struct(p.0)) {
            return None;
        }
        let id = self.prog.method(sid, &format!("__ref_{n}"))?;
        let sig = &self.prog.sigs[id as usize];
        match (sig.impl_trait.is_some(), sig.self_ty) {
            (true, Some(Ty::Ref(m, _))) => Some((id, m)),
            _ => None,
        }
    }

    /// A trait impl on a float or its autoref, as integer_trait_method's
    #[cold]
    fn float_trait_method(&self, method: &str) -> bool {
        self.prog.user_trait_methods(method).iter().any(|(tr, _)| {
            tr.is_empty() || [Ty::F32, Ty::F64].into_iter()
                .any(|t| self.prog.implements(t, tr) || [false, true].into_iter().any(|m| self.prog.implements(Ty::Ref(m, intern(t)), tr)))
        })
    }

    /// A trait impl on an integer or its autoref can resolve the call before integer fallback.
    fn integer_trait_method(&self, method: &str) -> bool {
        self.prog.user_trait_methods(method).iter().any(|(tr, _)| {
            // Generic declarations without a fixed receiver are left to ordinary method lookup.
            tr.is_empty() || [Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::I128, Ty::Isize, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize]
                .into_iter().any(|t| self.prog.implements(t, tr) || [false, true].into_iter().any(|m| self.prog.implements(Ty::Ref(m, intern(t)), tr)))
        })
    }

    fn expr_expected(&mut self, e: &Expr, expected: Option<Ty>) -> u32 {
        if !self.ordered_arguments && !(expected.is_some() && self.opaque_method_syntax(e)) {
            return self.expr(e);
        }
        let expected = expected.map(|t| self.known(t));
        self.expr_expected_var(e, expected)
    }

    #[inline]
    fn opaque_method_syntax(&self, expr: &Expr) -> bool {
        if !self.prog.tdb.has_callable_signatures() {
            return false;
        }
        let Expr::MethodCall(recv, _, _, _, _) = crate::program::strip_parens(expr) else { return false };
        let Expr::Call(_, args) = crate::program::strip_parens(recv) else { return false };
        args.iter().any(|arg| self.opaque_callback_in(arg, 0))
    }

    fn expr_expected_var(&mut self, e: &Expr, mut expected: Option<u32>) -> u32 {
        let mut x = e;
        loop {
            match x {
                Expr::Paren(a) => x = a,
                Expr::Ref(_, a) => {
                    let Some(v) = expected else { break };
                    let root = self.find(v);
                    let Some(Shape::Ref(_, inner)) = self.shape[root as usize] else { break };
                    x = a;
                    expected = Some(inner);
                }
                _ => break,
            }
        }
        let previous = self.aggregate_expected;
        let site = match x {
            Expr::MethodCall(recv, ..) => Some(ExpectedSite::MethodReceiver(recv.as_ref())),
            Expr::Tuple(_) | Expr::Array(_) | Expr::Repeat(..) | Expr::Struct(..) | Expr::Block(..) | Expr::Loop(..) | Expr::If(..) | Expr::Match(..) | Expr::Call(..) | Expr::Closure(..) | Expr::Try(..) => Some(ExpectedSite::Expr(x)),
            _ => None,
        };
        self.aggregate_expected = site.zip(expected).map(|(site, v)| (site, v, self.resolve(v)));
        let v = self.expr(e);
        self.aggregate_expected = previous;
        v
    }

    fn aggregate_type(&self, e: &Expr) -> Option<Ty> {
        self.aggregate_expected.filter(|(p, _, _)| *p == ExpectedSite::Expr(e)).and_then(|(_, _, t)| t)
    }

    fn aggregate_var(&self, e: &Expr) -> Option<u32> {
        self.aggregate_expected.filter(|(site, _, _)| *site == ExpectedSite::Expr(e)).map(|(_, v, _)| v)
    }

    fn opaque_closure_bound(&self, expr: &Expr) -> Option<(String, Vec<Ty>, Ty)> {
        let (site, owner) = self.opaque_tail?;
        if !std::ptr::eq(site, expr) {
            return None;
        }
        let prog = self.prog;
        let mut bounds = prog.opaque_return_bounds.get(&owner)?.iter().filter_map(|bound| {
            let (tr, args) = crate::ast_summary::bound_args(bound)?;
            let args: Vec<_> = args.iter().map(|arg| prog.resolve_env(arg, &self.env).ok()).collect::<Option<_>>()?;
            let signature = prog.tdb.closure_signature(prog, &tr, &args)?;
            Some((tr, args, signature))
        });
        let bound = bounds.next()?;
        bounds.next().is_none().then_some(bound)
    }

    // A generic function returned as impl Parser can take its inputs and
    // result from the unique callable blanket impl. Materialize this item
    // before trying to infer a forwarding wrapper's hidden return type.
    #[cold]
    fn hint_opaque_fn_item(&mut self, value: u32, hint: Ty) {
        let Ty::Fn(f) = hint else { return };
        if self.gen_fns.last().is_none_or(|&(v, _, _)| v != value) {
            return;
        }
        let Some((params, result)) = self.callable(value, f.params.len()) else { return };
        for (var, ty) in params.into_iter().zip(f.params.iter().copied()).chain([(result, f.ret)]) {
            let expected = self.known(ty);
            self.unify(var, expected);
        }
        let start = self.gen_fns.len() - 1;
        self.finish_gen_fns_from(start);
    }

    /// A call in an opaque return position can infer its type arguments from
    /// the trait it promises to its caller before checking a callable argument.
    #[cold]
    fn opaque_tail_call(&mut self, callee: &Expr, id: u32, args: &[Expr], written: &[GArg]) -> Option<u32> {
        if !args.iter().any(|arg| matches!(crate::program::strip_parens(arg), Expr::Closure(..) | Expr::Path(..) | Expr::MethodCall(..))) {
            return None;
        }
        let (tr, expected, _) = self.opaque_closure_bound(callee)?;
        self.opaque_bound_call(callee, id, args, written, &tr, &expected)
    }

    /// The X of the one `Tr<X>` bound (`Into<X>`, `AsRef<X>`) of the `impl Trait` result of the non-generic fn that
    /// a call names, where the program has no trait of that name (nor `From` for `Into`) and no method of the trait's
    #[cold]
    fn opaque_conversion_target(&self, recv: &Expr, trait_name: &str) -> Option<Ty> {
        let (id, target) = self.opaque_conversion(recv, trait_name)?;
        self.prog.sigs[id as usize].generics.is_empty().then_some(target)
    }

    /// opaque_conversion_target of any fn: the fn and X, with a generic fn's type parameters (of a call that gives
    /// all its arguments)
    #[cold]
    fn opaque_conversion(&self, recv: &Expr, trait_name: &str) -> Option<(u32, Ty)> {
        let prog = self.prog;
        if prog.user_traits.contains(trait_name) || trait_name == "Into" && prog.user_traits.contains("From")
            || !prog.user_trait_methods(if trait_name == "Into" { "into" } else { "as_ref" }).is_empty()
        {
            return None;
        }
        let Expr::Call(callee, args) = crate::program::strip_parens(recv) else { return None };
        let Expr::Path(None, path) = crate::program::strip_parens(callee) else { return None };
        if let [segment] = path.segs.as_slice() && self.lookup(&segment.name).is_some() {
            return None;
        }
        let id = self.fn_by(path)?;
        let sig = &prog.sigs[id as usize];
        if !sig.generics.is_empty() && (sig.params.len() != args.len() || sig.has_self) {
            return None;
        }
        let mut bounds = prog.opaque_return_bounds.get(&id)?.iter()
            .filter_map(|bound| crate::ast_summary::bound_args(bound)).filter(|(name, _)| name == trait_name);
        let (_, arguments) = bounds.next()?;
        if bounds.next().is_some() {
            return None;
        }
        let [argument] = arguments.as_slice() else { return None };
        let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        Some((id, prog.resolve_g(argument, &names).ok()?))
    }

    /// The one bound of the fn id's `impl Trait` result: its trait, arguments and bindings
    #[allow(clippy::type_complexity)]
    fn single_opaque_bound(&self, id: u32) -> Option<(String, Vec<crate::types::TySyn>, Vec<(String, crate::types::TySyn)>)> {
        let mut bounds = self.prog.opaque_return_bounds.get(&id)?.iter()
            .filter(|bound| !matches!(bound.as_str(), "Sized" | "Send" | "Sync" | "Unpin" | "UnwindSafe" | "RefUnwindSafe"));
        let bound = bounds.next()?;
        let (name, args) = crate::ast_summary::bound_args(bound)?;
        let bindings = if bound.contains('=') { crate::ast_summary::assoc_bindings(bound) } else { vec![] };
        bounds.next().is_none().then_some((name, args, bindings))
    }

    /// The one `Fn(A, ..) -> R` bound (FnMut, FnOnce) of a fn's `impl` result: its inputs, then its output (nom 7's
    /// `fn take<C, Input, Error>(count: C) -> impl Fn(Input) -> IResult<Input, Input, Error>`)
    fn single_opaque_fn_bound(&self, id: u32) -> Option<(String, Vec<crate::types::TySyn>)> {
        let mut bounds = self.prog.opaque_return_bounds.get(&id)?.iter()
            .filter(|bound| !matches!(bound.as_str(), "Sized" | "Send" | "Sync" | "Unpin" | "UnwindSafe" | "RefUnwindSafe") && !bound.starts_with('\''));
        let (name, mut inputs, output) = crate::ast_summary::parse_fn_bound(bounds.next()?)?;
        if bounds.next().is_some() {
            return None;
        }
        inputs.push(output);
        Some((name, inputs))
    }

    #[cold]
    fn remember_opaque_bound(&mut self, expr: &Expr, id: u32, result: u32, mut factory_args: Vec<Option<u32>>) {
        let site = match expr {
            Expr::Call(callee, _) if matches!(callee.as_ref(), Expr::Path(None, _)) => callee.as_ref(),
            Expr::MethodCall(..) => expr,
            _ => return,
        };
        // (a hidden type of a closure whose captures' types the fn's summary does not know (`let c =
        // count.to_usize(); move |i: Input| ..` of nom 7's `take`): its Fn bound's inputs and output, which a call of
        // the value or a bound of the trait's one callable blanket impl give the type arguments of (Solver::callable,
        // hint_impl_args), until the fn's type arguments make its hidden type (finish_deferred_opaque))
        let fn_bound = self.single_opaque_fn_bound(id);
        let callable = fn_bound.is_some();
        let bound = match fn_bound {
            Some((name, args)) => Some((name, args, vec![])),
            None => self.single_opaque_bound(id),
        };
        let Some((trait_name, arguments, bindings)) = bound else { return };
        let prog = self.prog;
        if !callable && (arguments.is_empty() || prog.trait_ngen.get(&trait_name) != Some(&(arguments.len() + 1))) {
            return;
        }
        let names: Vec<_> = prog.sigs[id as usize].generics.iter().map(|(name, _)| name.as_str()).collect();
        let Some(arguments) = arguments.iter().map(|arg| prog.resolve_g(arg, &names).ok()).collect::<Option<Vec<_>>>() else { return };
        let trait_args = arguments.into_iter().map(|ty| self.known_g(ty, &mut factory_args)).collect();
        let bindings = bindings.into_iter()
            .filter_map(|(name, ty)| Some((name, self.known_g(prog.resolve_g(&ty, &names).ok()?, &mut factory_args)))).collect();
        self.deferred_opaque.get_or_insert_with(|| Box::new(Vec::new())).push(DeferredOpaque {
            site: site as *const Expr as usize,
            callee: id, result, factory_args, trait_name, trait_args, bindings, callable,
        });
    }

    #[cold]
    fn finish_deferred_opaque(&mut self, final_pass: bool) {
        // (the error a `?` converts, `delimited(space0, tag("film"), line_ending).parse(input)?`: the E of nom's `Err<E>`)
        for k in 0..self.try_errs.len() {
            let (error, result_error) = self.try_errs[k];
            self.settle_open_try_error(error, result_error);
        }
        let Some(mut pending) = self.deferred_opaque.take() else { return };
        loop {
            let before = pending.len();
            // (a generic fn passed to the call, `preceded(space0, parser)`: its instance's type)
            self.finish_gen_fns();
            pending.retain(|call| {
                let Some(ty) = self.opaque_call_return(call.callee, &call.factory_args) else { return true };
                let inferred = call.factory_args.iter().map(|&var| var.and_then(|var| self.resolve(var))).collect();
                self.record_opaque_call_types(OpaqueCallTypes {
                    site: call.site, callee: call.callee, arguments: inferred,
                });
                let concrete = self.known(ty);
                self.unify(call.result, concrete);
                false
            });
            if pending.is_empty() || pending.len() == before {
                break;
            }
            // (the projections on those still open by their bounds)
            self.deferred_opaque = Some(pending);
            self.finish_assocs();
            pending = self.deferred_opaque.take().unwrap_or_default();
        }
        // Resolving the error of a question-mark expression can complete
        // a factory returning an opaque trait too, including a component
        // of a parser tuple. Keep the same inference variables until then.
        if !final_pass {
            if !pending.is_empty() {
                self.deferred_opaque = Some(pending);
            }
            return;
        }
        // A callback tuple can need the stream type to resolve one
        // of its function items. Keep arguments already fixed by the
        // surrounding calls even when the opaque result is still open.
        // Place these before any existing hints, which take precedence.
        let mut partial = Vec::new();
        for call in pending.iter().filter(|call| !call.callable) {
            let arguments: Vec<_> = call.factory_args.iter().map(|&var| var.and_then(|var| self.resolve(var))).collect();
            if arguments.iter().any(Option::is_some) {
                partial.push(OpaqueCallTypes { site: call.site, callee: call.callee, arguments });
            }
        }
        if !partial.is_empty() {
            let calls = self.opaque_call_types.get_or_insert_with(|| Box::new(Vec::new()));
            calls.splice(..0, partial);
        }
    }

    /// The results of `foo(7).into()` receivers, with the literals' types the conversion's expected type gave
    #[cold]
    fn finish_waiting_opaque(&mut self) {
        let Some(calls) = self.waiting_opaque.take() else { return };
        for (site, callee, result, arguments) in *calls {
            let Some(ty) = self.opaque_call_return(callee, &arguments) else { continue };
            if site != 0 {
                let inferred = arguments.iter().map(|&var| var.and_then(|var| self.resolve(var))).collect();
                self.record_opaque_call_types(OpaqueCallTypes { site, callee, arguments: inferred });
            }
            let concrete = self.known(ty);
            self.unify(result, concrete);
        }
    }

    // A method restricted to a particular instantiation, such as
    // Repeat<P, I, O, (), E>::fold, fixes an argument of the factory
    // even when an opaque callback keeps the receiver type open.
    #[cold]
    fn hint_factory_receiver(&mut self, factory: &Expr, fid: u32, method: u32) -> Option<()> {
        let p = self.prog;
        let sig = &p.sigs[method as usize];
        let f = &p.sigs[fid as usize];
        if sig.trait_of.is_some() || sig.impl_trait.is_some() || f.generics.is_empty() {
            return None;
        }
        let (Ty::Struct(owner), Ty::Struct(result)) = (sig.self_ty?, f.ret) else { return None };
        if p.base_of(owner) != p.base_of(result) { return None; }
        let site = factory as *const Expr as usize;
        if self.opaque_call_types.as_deref().is_some_and(|calls| calls.iter().any(|call| call.site == site)) {
            return None;
        }
        let mut solutions = Vec::new();
        for (&arg, &formal) in p.structs[owner as usize].args.iter().zip(&p.structs[result as usize].args) {
            if let Ty::Param(k) = formal && (k as usize) < f.generics.len() && !p.has_param(arg) {
                if solutions.is_empty() { solutions.resize(f.generics.len(), None); }
                if solutions[k as usize].is_some_and(|prev| prev != arg) { return None; }
                solutions[k as usize] = Some(arg);
            }
        }
        if !solutions.is_empty() {
            self.record_opaque_call_types(OpaqueCallTypes { site, callee: fid, arguments: solutions });
        }
        Some(())
    }

    fn record_opaque_call_types(&mut self, call: OpaqueCallTypes) {
        self.opaque_call_types.get_or_insert_with(|| Box::new(Vec::new())).push(call);
    }

    /// The one trait with the method name that a callable of the signature has by a blanket impl for callables, and the
    /// trait's arguments: nom's `char('-').parse(input)`, whose `impl FnMut(I) -> IResult<I, char, E>` is a `Parser<I>`
    #[cold]
    fn callable_opaque_trait(&mut self, (inputs, output): (Vec<u32>, u32), name: &str) -> Option<(String, Vec<u32>)> {
        let prog = self.prog;
        let mut traits = prog.user_traits.iter().filter_map(|tr| {
            let count = prog.trait_ngen.get(tr)?.checked_sub(1)?;
            prog.traits.get(tr)?.iter().any(|&id| prog.sigs[id as usize].has_self && prog.names[id as usize].rsplit("::").next() == Some(name)).then_some(())?;
            let (signature, head) = prog.tdb.callable_signature_template(tr, count)?;
            (signature.params.len() == inputs.len()).then_some((tr, signature, head))
        });
        let (Some((tr, signature, head)), None) = (traits.next(), traits.next()) else { return None };
        let mut vars = vec![];
        let args = head.iter().map(|&arg| self.known_g(arg, &mut vars)).collect();
        for (&formal, actual) in signature.params.iter().chain([&signature.ret]).zip(inputs.into_iter().chain([output])) {
            let formal = self.known_g(formal, &mut vars);
            self.unify(formal, actual);
        }
        Some((tr.clone(), args))
    }

    #[cold]
    fn deferred_opaque_method(&mut self, receiver: u32, name: &str, turbofish: &[GArg], args: &[Expr], expected: Option<u32>) -> Option<u32> {
        let prog = self.prog;
        let witness = self.opaque_witness(receiver)?;
        let (trait_name, trait_args) = if witness.callable {
            let mut inputs = witness.trait_args.clone();
            let output = inputs.pop()?;
            self.callable_opaque_trait((inputs, output), name)?
        } else {
            (witness.trait_name.clone(), witness.trait_args.clone())
        };
        if self.named_trait.as_ref().is_some_and(|(method, owner)| method == name && *owner != trait_name) {
            return None;
        }
        let mut methods = prog.traits.get(&trait_name)?.iter().copied().filter(|&id| {
            let sig = &prog.sigs[id as usize];
            sig.has_self && sig.params.len() == args.len() + 1
                && prog.names[id as usize].rsplit("::").next() == Some(name)
        });
        let (Some(id), None) = (methods.next(), methods.next()) else { return None };
        let mut vars: Vec<_> = std::iter::once(Some(receiver)).chain(trait_args.into_iter().map(Some)).collect();
        // (the method's own, `parser.process::<OutputM<Emit, Emit, Check>>(i)`)
        for arg in turbofish {
            let GArg::Ty(ty) = arg else { return None };
            vars.push(Some(self.ty_var(ty)));
        }
        let args = args.iter().map(|arg| self.expr(arg)).collect();
        let result = self.apply_with(Some(id), args, 1, None, vars);
        if let Some(expected) = expected {
            self.unify(result, expected);
        }
        Some(result)
    }

    // Only adapters whose result implements the same trait with unchanged
    // arguments can pass a callable hint on to their receiver. A mapping
    // adapter can have a different output type.
    #[cold]
    fn forwards_callable_bound(&self, tr: &str, name: &str) -> bool {
        let prog = self.prog;
        let Some(id) = prog.blanket_method(name) else { return false };
        let method = &prog.sigs[id as usize];
        if method.trait_of.as_deref() != Some(tr) || method.params.first() != Some(&Ty::Param(0)) {
            return false;
        }
        let Ty::Struct(result) = method.ret else { return false };
        let Some(clauses) = prog.tdb.clauses.get(tr) else { return false };
        let mut matches = clauses.iter().filter_map(|clause| {
            let Ty::Struct(subject) = clause.self_ty? else { return None };
            if prog.base_of(subject) != prog.base_of(result) { return None; }
            let mut sol = vec![None; clause.n];
            if !prog.match_ty_exact(Ty::Struct(subject), method.ret, &mut sol) { return None; }
            Some(clause.args.as_ref().is_some_and(|args| {
                prog.trait_ngen.get(tr) == Some(&(args.len() + 1)) && args.iter().enumerate().all(|(i, t)| {
                    matches!(*t, Ty::Param(k) if sol.get(k as usize) == Some(&Some(Ty::Param((i + 1) as u8))))
                })
            }))
        });
        matches.next() == Some(true) && matches.next().is_none()
    }

    // Given a combinator on a tuple, the individual callbacks can all
    // be bound to the same trait arguments as the opaque return type.
    // A concrete function item then supplies those arguments to its siblings.
    #[cold]
    fn opaque_tuple_items(&mut self, callee: &Expr, id: u32, items: &[Expr]) -> Option<()> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let [Ty::Param(index)] = sig.params.as_slice() else { return None };
        let (tr, formal, _) = self.single_opaque_bound(id)?;
        let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let expected = formal.iter().map(|arg| prog.resolve_g(arg, &names).ok()).collect::<Option<Vec<_>>>()?;
        let mut bounds = sig.generics.get(*index as usize)?.1.iter().filter_map(|bound| {
            let (name, args) = crate::ast_summary::bound_args(bound)?;
            let actual = args.iter().map(|arg| prog.resolve_g(arg, &names).ok()).collect::<Option<Vec<_>>>()?;
            (actual == expected).then_some(name)
        });
        let (Some(tuple_trait), None) = (bounds.next(), bounds.next()) else { return None };
        let base = prog.tuple_base(items.len());
        let mut clauses = prog.tdb.clauses.get(&tuple_trait)?.iter().filter_map(|clause| {
            let Ty::Struct(sid) = clause.self_ty? else { return None };
            (prog.base_of(sid) == base).then_some((sid, clause))
        });
        let (Some((sid, clause)), None) = (clauses.next(), clauses.next()) else { return None };
        let fields = &prog.structs[sid as usize].args;
        if fields.len() != items.len() || clause.args.is_none() || !fields.iter().all(|&field| {
            matches!(field, Ty::Param(_)) && clause.body.iter().any(|b| b.ty == field && b.tr == tr && b.args == clause.args)
        }) { return None; }
        let mut inferred = None;
        for item in items {
            let Expr::Path(None, path) = crate::program::strip_parens(item) else { continue };
            if ident(path).is_some_and(|name| self.lookup(name).is_some()) { continue; }
            let Some(f) = self.fn_by(path) else { continue };
            let func = &prog.sigs[f as usize];
            if func.is_generic() || func.pointer_is_unsafe() || func.variadic || func.foreign_abi { continue; }
            let pointer = Ty::Fn(intern_fn(FnTy {
                variadic: false, static_adt_output: func.static_adt_output(), foreign_abi: false, is_unsafe: false,
                params: func.pointer_params().to_vec(), ret: func.ret,
            }));
            let args = prog.tdb.callable_receiver_trait_args(prog, pointer, &tr, &vec![None; expected.len()])?;
            if inferred.as_ref().is_some_and(|a| a != &args) { return None; }
            inferred = Some(args);
        }
        let actual = inferred?;
        let solve = |id: u32, site: &Expr| {
            let (name, args, _) = self.single_opaque_bound(id)?;
            if name != tr || args.len() != actual.len() { return None; }
            let sig = &prog.sigs[id as usize];
            let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
            let mut arguments = vec![None; names.len()];
            for (arg, &ty) in args.iter().zip(&actual) {
                let formal = prog.partial_subst(prog.resolve_g(arg, &names).ok()?, &arguments);
                if !prog.match_ty_exact(formal, ty, &mut arguments) { return None; }
            }
            Some(OpaqueCallTypes { site: site as *const Expr as usize, callee: id, arguments })
        };
        let mut calls = vec![solve(id, callee)?];
        for item in items {
            if let Expr::Call(f, _) = crate::program::strip_parens(item)
                && let Expr::Path(None, path) = f.as_ref()
                && path.segs.last()?.args.is_empty()
                && !ident(path).is_some_and(|name| self.lookup(name).is_some())
                && let Some(inner) = self.fn_by(path)
                && let Some(hint) = solve(inner, f)
            {
                calls.push(hint);
            }
        }
        for call in calls { self.record_opaque_call_types(call); }
        Some(())
    }

    #[cold]
    fn opaque_bound_call(&mut self, callee: &Expr, id: u32, args: &[Expr], written: &[GArg], tr: &str, expected: &[Ty]) -> Option<u32> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        if sig.params.len() != args.len() || prog.overloads.contains_key(&prog.names[id as usize]) {
            return None;
        }
        let (name, formal, _) = self.single_opaque_bound(id)?;
        if name != tr || formal.len() != expected.len() {
            return None;
        }
        let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let mut types = vec![None; names.len()];
        for (i, var) in self.written_call_args(id, written, false).into_iter().flatten() {
            types[i] = self.resolve(var).filter(|&ty| !prog.has_param(ty));
        }
        for (formal, &actual) in formal.iter().zip(expected) {
            if !prog.match_ty_exact(prog.resolve_g(formal, &names).ok()?, actual, &mut types) {
                return None;
            }
        }
        let arguments = args.iter().zip(&sig.params).map(|(arg, &param)| {
            if let Expr::Call(f, _) = crate::program::strip_parens(arg)
                && let Expr::Path(None, path) = f.as_ref()
                && self.opaque_callback_in(arg, 0)
                && !ident(path).is_some_and(|name| self.lookup(name).is_some())
                && let Ty::Param(index) = param
                && let Some((_, bounds)) = sig.generics.get(index as usize)
                && let Some(inner) = self.fn_by(path)
                && let Some((target, ..)) = self.single_opaque_bound(inner)
            {
                let mut hints = bounds.iter().filter_map(|bound| {
                    let (tr, args) = crate::ast_summary::bound_args(bound)?;
                    if tr != target { return None; }
                    args.iter().map(|arg| {
                        let ty = prog.partial_subst(prog.resolve_g(arg, &names).ok()?, &types);
                        (!prog.has_param(ty)).then_some(ty)
                    }).collect::<Option<Vec<_>>>()
                });
                if let (Some(arguments), None) = (hints.next(), hints.next()) {
                    let prev = self.opaque_receiver.replace(Box::new(OpaqueReceiver {
                        site: f.as_ref(), callee: inner, trait_name: target, arguments,
                    }));
                    let v = self.expr(arg);
                    self.opaque_receiver = prev;
                    return v;
                }
            }
            if matches!(crate::program::strip_parens(arg), Expr::Closure(..) | Expr::Path(..) | Expr::MethodCall(..))
                && let Ty::Param(index) = param
                && let Some((_, bounds)) = sig.generics.get(index as usize)
            {
                let mut hints = bounds.iter().filter_map(|bound| {
                    let (tr, args) = crate::ast_summary::bound_args(bound)?;
                    let args = args.iter().map(|arg| {
                        let ty = prog.partial_subst(prog.resolve_g(arg, &names).ok()?, &types);
                        (!prog.has_param(ty)).then_some(ty)
                    }).collect::<Option<Vec<_>>>()?;
                    prog.tdb.closure_signature(prog, &tr, &args).map(|hint| (tr, hint))
                });
                if let (Some((tr, hint)), None) = (hints.next(), hints.next()) {
                    let var = self.known(hint);
                    if let Expr::MethodCall(recv, method, _, _, _) = crate::program::strip_parens(arg)
                        && let Expr::Path(None, path) = crate::program::strip_parens(recv)
                        && self.fn_by(path).is_some()
                        && self.forwards_callable_bound(&tr, method)
                    {
                        let receiver = self.expr(recv);
                        self.hint_opaque_fn_item(receiver, hint);
                        self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                    }
                    let actual = self.expr_expected_var(arg, Some(var));
                    if matches!(crate::program::strip_parens(arg), Expr::Path(..)) {
                        self.hint_opaque_fn_item(actual, hint);
                    }
                    return actual;
                }
            }
            self.expr(arg)
        }).collect();
        let pre = types.iter().map(|ty| ty.map(|ty| self.known(ty))).collect();
        self.record_opaque_call_types(OpaqueCallTypes {
            site: callee as *const Expr as usize, callee: id, arguments: types,
        });
        Some(self.apply_with(Some(id), arguments, 0, None, pre))
    }

    // A tuple of callbacks can also be wrapped in one or more
    // combinators before the method fixes the input and output.
    fn opaque_callback_in(&self, expr: &Expr, depth: u8) -> bool {
        if depth >= 8 { return false; }
        match crate::program::strip_parens(expr) {
            Expr::Closure(..) => true,
            Expr::Path(None, path) => matches!(path.segs.as_slice(), [owner, _] if self.prog.traits.contains_key(&owner.name)),
            Expr::Call(_, args) | Expr::Tuple(args) => args.iter().any(|a| self.opaque_callback_in(a, depth + 1)),
            _ => false,
        }
    }

    /// The method of a returned opaque trait supplies the types needed to infer
    /// a callback passed to the function that produces the receiver.
    #[cold]
    fn opaque_method_receiver(&mut self, recv: &Expr, name: &str, args: &[Expr], expected: u32) -> Option<u32> {
        let Expr::Call(callee, arguments) = crate::program::strip_parens(recv) else { return None };
        if !arguments.iter().any(|arg| self.opaque_callback_in(arg, 0)) {
            return None;
        }
        let Expr::Path(None, path) = callee.as_ref() else { return None };
        if ident(path).is_some_and(|name| self.lookup(name).is_some()) {
            return None;
        }
        let factory = self.fn_by(path)?;
        let (tr, formal, _) = self.single_opaque_bound(factory)?;
        if self.named_trait.as_ref().is_some_and(|(method, owner)| method == name && *owner != tr) {
            return None;
        }
        let prog = self.prog;
        let count = formal.len() + 1;
        let mut methods = prog.traits.get(&tr)?.iter().copied().filter(|&id| {
            let sig = &prog.sigs[id as usize];
            sig.has_self && sig.params.len() == args.len() + 1 && sig.generics.len() == count
                && prog.names[id as usize].rsplit("::").next() == Some(name)
        });
        let (Some(id), None) = (methods.next(), methods.next()) else { return None };
        let sig = &prog.sigs[id as usize];
        let mut types = vec![None; count];
        if !prog.match_ty_exact(sig.ret, self.resolve(expected)?, &mut types) {
            return None;
        }
        for (&parameter, argument) in sig.params.iter().skip(1).zip(args) {
            if let Some(ty) = self.opaque_method_argument(argument, 0)
                && !prog.match_ty_exact(parameter, ty, &mut types)
            {
                return None;
            }
        }
        let arguments = types.into_iter().skip(1).collect::<Option<Vec<_>>>()?;
        prog.tdb.closure_signature(prog, &tr, &arguments)?;
        let previous = self.opaque_receiver.replace(Box::new(OpaqueReceiver {
            site: callee.as_ref(), callee: factory, trait_name: tr, arguments,
        }));
        let receiver = self.expr(recv);
        self.opaque_receiver = previous;
        Some(receiver)
    }

    fn opaque_method_argument(&mut self, expr: &Expr, depth: u8) -> Option<Ty> {
        if depth >= 8 { return None; }
        match expr {
            Expr::Path(None, path) => {
                let variable = self.lookup(ident(path)?)?;
                self.known_in_full(variable, 0).then(|| self.resolve(variable)).flatten()
            }
            Expr::Paren(inner) => self.opaque_method_argument(inner, depth + 1),
            Expr::Ref(mutable, inner) => Some(Ty::Ref(*mutable, intern(self.opaque_method_argument(inner, depth + 1)?))),
            _ => None,
        }
    }

    /// The written type arguments occupy the callee's named slots. Const arguments
    /// also occupy a slot, while lifetimes and hidden impl Trait parameters do not.
    fn written_call_args(&mut self, id: u32, args: &[GArg], has_receiver: bool) -> Option<Vec<(usize, u32)>> {
        if !args.iter().any(|a| matches!(a, GArg::Ty(t) if crate::ast_types::bool_arg(t).is_none())) { return None; }
        let sig = &self.prog.sigs[id as usize];
        let named = sig.generics.iter().enumerate().filter(|(_, (n, _))| {
            !(n.starts_with("__impl") && n.len() > 6 && n.as_bytes()[6..].iter().all(u8::is_ascii_digit))
        }).map(|(i, _)| i);
        let args = args.iter().filter(|a| !matches!(a, GArg::Lifetime(_) | GArg::Bind(..)));
        let skip = if has_receiver || sig.self_ty.is_some() || sig.impl_of.is_some() {
            named.clone().count().saturating_sub(args.clone().count())
        } else { usize::from(sig.trait_of.is_some()) };
        let prog = self.prog;
        Some(named.skip(skip).zip(args).filter_map(|(i, a)| match a {
            GArg::Ty(t) if crate::ast_types::bool_arg(t).is_none() => {
                let v = self.ty_var(t);
                // (the prelude's `partition`: the turbofish writes `Vec<X>`, the parameter is X)
                if prog.sigs[id as usize].generics[i].0 == "__VecElem" && let Some(&vb) = prog.struct_index.get("Vec") {
                    let e = self.var();
                    let ve = self.adt(vb, vec![e]);
                    self.unify(v, ve);
                    return Some((i, e));
                }
                Some((i, v))
            }
            _ => None,
        }).collect())
    }

    /// Apply each known parameter before looking at the next argument. The normal inference
    /// path can unify them together; this ordering matters for the point of numeric lookup.
    fn argument_vars(&mut self, args: &[Expr], callee: Option<u32>, recv: Option<u32>, generics: &[GArg], callable: Option<u32>, expected: Option<u32>) -> Vec<u32> {
        if !self.ordered_arguments || args.is_empty() {
            return args.iter().map(|a| self.expr(a)).collect();
        }
        let prog = self.prog;
        // (by the group's name: a candidate's own may carry an overload suffix, `Big::pow#1`, which self_method_at gives)
        let params = if let Some(f) = callee.filter(|&f| !prog.overloads.contains_key(crate::program::overload_key(&prog.names[f as usize]))) {
            let sig = &prog.sigs[f as usize];
            let mut vars = vec![None; sig.generics.len()];
            if let Some(r) = recv { self.receiver_args(f, r, &mut vars); }
            if let Some(written) = self.written_call_args(f, generics, recv.is_some()) {
                for (i, v) in written {
                    if let Some(old) = vars[i] { self.unify(old, v); } else { vars[i] = Some(v); }
                }
            }
            // (not an expected type the result may be coerced to: `let r: Rc<W<dyn Tr>> = Rc::new(W { .. })`, whose
            // argument gives the T)
            if let Some(t) = expected.filter(|&t| !self.expects_unsized_struct_pointer(t)) {
                let ret = self.known_g(sig.ret, &mut vars);
                self.unify(ret, t);
            }
            sig.params.iter().skip(usize::from(recv.is_some())).map(|&t| self.known_g(t, &mut vars)).collect()
        } else if let Some((ps, ret)) = callable.and_then(|v| self.callable(v, args.len())) {
            if let Some(t) = expected { self.unify(ret, t); }
            ps
        } else { Vec::new() };
        args.iter().enumerate().map(|(i, a)| {
            let param = params.get(i).copied();
            self.expr_for_param(a, param)
        }).collect()
    }

    /// t is a pointer that may hold an unsized value (`Rc<T: ?Sized>`), to a struct with an unsized tail
    /// (`Rc<W<dyn Tr>>`): a value of it is often a pointer to the sized struct (`Rc<W<A>>`), coerced (CoerceUnsized)
    fn expects_unsized_struct_pointer(&mut self, t: u32) -> bool {
        let Some(Ty::Struct(i)) = self.resolve(t) else { return false };
        let prog = self.prog;
        let Some(may) = prog.unsized_params.get(&prog.base_of(i)) else { return false };
        !Ty::Struct(i).is_dst_struct()
            && prog.structs[i as usize].args.iter().enumerate().any(|(j, a)| a.is_dst_struct() && may.contains(&j))
    }

    /// Constructor fields share the same generic variables. A field can fix a type
    /// parameter for a later field, including when the constructor names a variant.
    fn constructor_fields(&mut self, p: &crate::parse::Path, sid: u32, vi: Option<usize>, expected: Option<u32>) -> Vec<(String, u32)> {
        if !self.ordered_arguments { return Vec::new(); }
        let v = expected.unwrap_or_else(|| self.var());
        if let Some(t) = self.variant_turbofish(p, sid) { self.unify_written(v, t); }
        self.pat_fields(v, sid, vi)
    }

    fn expr_for_param(&mut self, e: &Expr, param: Option<u32>) -> u32 {
        let v = if self.ordered_arguments { self.expr_expected_var(e, param) } else { self.expr(e) };
        if let Some(k) = param { self.unify_argument(v, k); }
        v
    }

    fn tuple_ctor_args(&mut self, p: &crate::parse::Path, sid: u32, vi: Option<usize>, expected: Option<u32>, args: &[Expr]) -> Vec<(String, u32)> {
        let fields = self.constructor_fields(p, sid, vi, expected);
        args.iter().enumerate().map(|(i, e)| {
            let param = fields.get(i).map(|f| f.1);
            let actual = self.expr_for_param(e, param);
            // The constructor itself still has its declared result
            // type when a field diverges, as in Some({ return; }).
            let argument = if diverges(e) {
                let coerced = self.var();
                self.diverging_arguments.push(coerced);
                coerced
            } else {
                actual
            };
            (i.to_string(), argument)
        }).collect()
    }

    /// 式の型変数。値を作る式 (リテラル・構築・呼び出し) は結果の型も記録する
    fn expr(&mut self, e: &Expr) -> u32 {
        if let Some((a, v)) = self.pre_recv {
            if a == e as *const Expr as usize {
                self.pre_recv = None;
                return v;
            }
        }
        let call = matches!(e, Expr::Call(..) | Expr::MethodCall(..));
        let mark = self.pending.len();
        let opaque_mark = self.pending_opaque.len();
        let late_mark = self.late.len();
        if call {
            self.defer += 1;
        }
        let frame = match e {
            Expr::Loop(l, _) => Some((l.clone(), false)),
            Expr::While(l, _, _) => Some((l.clone(), false)),
            Expr::For(l, _, _, _) => Some((l.clone(), false)),
            Expr::Block(Some(l), _, _) => Some((Some(l.clone()), true)),
            _ => None,
        };
        let v = match frame {
            None => self.expr_inner(e),
            Some((label, is_block)) => {
                let rv = self.aggregate_var(e).unwrap_or_else(|| self.var());
                self.brk.push((label, rv, is_block, false));
                let v = self.expr_inner(e);
                let (_, rv, _, broke) = self.brk.pop().unwrap();
                match e {
                    Expr::Loop(..) if !broke => self.known(Ty::Never),
                    Expr::Loop(..) => rv,
                    Expr::Block(..) if broke => {
                        if self.resolve(v) != Some(Ty::Never) {
                            self.unify(rv, v);
                        }
                        rv
                    }
                    _ => v,
                }
            }
        };
        if call {
            self.defer -= 1;
            let deferred = self.pending.len() > mark;
            self.finish_closures(mark);
            if !self.cow_open_args.is_empty() {
                self.settle_cow_open_args();
            }
            if deferred && (!self.fn_bound_waits.is_empty() || !self.async_out_waits.is_empty()) {
                self.finish_fn_bound_waits();
            }
            // (an associated type's bound of the call's generics, `U: __Flat<__FlatItem = B>` of `flat_map`: its U is
            // the closure's return, known only now its body is inferred. B is the call's item from here on, as rustc
            // has it before the next method's closure (`.filter(|key| !used.contains(key))`, whose `key` is a `&B`,
            // not its body's guess); finish_late_bounds sees it again at the end)
            if deferred && self.late.len() > late_mark {
                self.retry_late_bounds(late_mark);
            }
            for (id, mut args, result) in self.pending_opaque.split_off(opaque_mark) {
                let prog = self.prog;
                let sig = &prog.sigs[id as usize];
                self.unify_fn_bounds(&sig.generics, sig.self_ty, &mut args);
                if result == v && self.conversion_callee == Some(id) && self.opaque_waits_for_literals(id, &args) {
                    let site = match e { Expr::Call(callee, _) => callee.as_ref() as *const Expr as usize, _ => 0 };
                    self.waiting_opaque.get_or_insert_with(|| Box::new(Vec::new())).push((site, id, result, args));
                } else if let Some(ty) = self.opaque_call_return(id, &args) {
                    let concrete = self.known(ty);
                    self.unify(result, concrete);
                } else if result == v {
                    self.remember_opaque_bound(e, id, result, args);
                }
            }
        }
        if matches!(
            e,
            Expr::Lit(_, _)
                | Expr::Struct(..)
                | Expr::Call(..)
                | Expr::MethodCall(..)
                | Expr::Match(..)
                | Expr::If(..)
                | Expr::Path(..)
                | Expr::Macro(..)
                | Expr::Try(_)
                | Expr::Index(..)
                | Expr::Field(..)
                | Expr::Array(_)
                | Expr::Repeat(..)
                | Expr::Tuple(_)
                | Expr::Ref(..)
                | Expr::Unary(..)
                | Expr::Binary(..)
                | Expr::Cast(..)
        ) {
            if self.no_record == 0 || self.pos_record > 0 {
                self.lets.push((e as *const Expr as usize, v));
                self.exprs.push((e as *const Expr, v));
            }
        }
        v
    }

    /// The method `name` of sid's type that a call `x.name(..)` is of: std's trait's where the call names the trait or is in
    /// a fn of std (Program::std_method), the type's own else
    fn called_method(&self, sid: u32, name: &str) -> Option<u32> {
        let of_std = !self.user || self.named_trait.as_ref()
            .is_some_and(|(m, tr)| m == name && self.prog.std_path_beside_namesake(tr.rsplit("::").next().unwrap_or(tr), m));
        if of_std { self.prog.std_method(sid, name) } else { self.prog.method(sid, name) }
    }

    /// Whether the type of v is surely not Clone (acg's clone_call): a type of the program with no clone and no
    /// derive, or an instance with such an argument, but for the shared pointers
    fn not_clone(&mut self, v: u32, depth: u32) -> bool {
        if depth > 4 {
            return false;
        }
        let f = self.find(v);
        let (b, args) = match self.shape[f as usize] {
            // (a known instance: its arguments are known too)
            Some(Shape::Known(t @ (Ty::Struct(_) | Ty::Ref(true, _)))) => return self.prog.surely_not_clone(t, depth),
            Some(Shape::Ref(true, _)) => return true,
            Some(Shape::Adt(b, st, n)) => (b, Some((st, n))),
            _ => return false,
        };
        let own = self.prog.struct_item.get(b as usize).is_some_and(|&ii| ii < self.prog.prelude_from);
        // (a closure's Clone is its captures', which are not among the arguments here)
        let clone = if depth == 0 { self.prog.method(b, "clone") } else { self.prog.std_method(b, "clone") };
        if (own && clone.is_some()) || self.prog.is_closure(b) {
            return false;
        }
        let derived = self.prog.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == "Clone"));
        if own && !derived && !self.prog.implements(Ty::Struct(b), "Clone") {
            return true;
        }
        let Some((st, n)) = args.filter(|_| self.prog.clone_needs_args(b, own)) else { return false };
        (st..st + n).any(|k| {
            let a = self.adt_args[k as usize];
            self.not_clone(a, depth + 1)
        })
    }

    /// The right-hand side std's comparison trait tr (PartialEq / PartialOrd) is written with among the supertraits
    /// of the trait of object v, where it is written once (`trait A: PartialOrd<u8>`: `u8`)
    #[cold]
    fn dyn_cmp_rhs(&mut self, v: u32, tr: &str) -> Option<Ty> {
        let f = self.find(v);
        let d: &'static str = match self.shape[f as usize] {
            Some(Shape::Known(Ty::Dyn(d))) => d,
            Some(Shape::Known(Ty::Ref(_, Ty::Dyn(d)))) => d,
            _ => return None,
        };
        let obj = crate::types::dyn_autos(d).0;
        let (trn, written) = match obj.split_once('<') {
            Some((t, rest)) if !t.trim().contains(' ') && !t.trim().is_empty() => (t.trim(), rest.trim_end().strip_suffix('>').unwrap_or(rest)),
            _ => (obj.trim(), ""),
        };
        // (an object of std's trait itself, `dyn PartialEq<u8>`: its own argument)
        let w = if trn.rsplit("::").next() == Some(tr) {
            format!("{tr}<{written}>")
        } else {
            self.prog.super_written(trn, &crate::program::written_type_args(written), tr)?
        };
        let (_, rest) = w.split_once('<')?;
        let Ok(Expr::Cast(_, pt)) = crate::parse::parse_expr(&format!("0 as {}", rest.trim_end().strip_suffix('>')?)) else { return None };
        self.parse_ty(&pt).filter(|&t| !self.prog.has_param(t))
    }

    /// A literal's variable lit compared with object obj (`*a < x` with `let x = 1` and `trait A: PartialOrd<u8>`): the
    /// number the supertrait's right-hand side is, as the comparison needs
    fn object_literal(&mut self, obj: u32, lit: u32, tr: &str) {
        let f = self.find(lit) as usize;
        if self.shape[f].is_some() || !(self.int_lit[f] || self.float_lit[f]) {
            return;
        }
        if let Some(t) = self.dyn_cmp_rhs(obj, tr)
            && if self.int_lit[f] { t.is_int() } else { matches!(t, Ty::F32 | Ty::F64) }
        {
            let k = self.known(t);
            self.unify(lit, k);
        }
    }

    fn binary(&mut self, op: &str, le: &Expr, re: &Expr) -> u32 {
        let l = self.expr(le);
        let r = self.expr(re);
        if !self.sums.is_empty() && !matches!(op, "&&" | "||") && let Some(v) = self.sum_operands(op, l, r, re) {
            return v;
        }
        self.binary_vars(op, l, r)
    }

    /// A sum's S nothing gave yet (sum_of_numbers): not an untyped literal's either
    fn open_sum(&mut self, v: u32) -> bool {
        let root = self.find(v);
        if self.shape[root as usize].is_some() || self.int_lit[root as usize] || self.float_lit[root as usize] {
            return false;
        }
        (0..self.sums.len()).any(|i| {
            let s = self.sums[i].0;
            self.find(s) == root
        })
    }

    /// An operator with a sum's S nothing gave yet as an operand: rustc's `?S: Add<R>` / `L: Add<?S>` obligations,
    /// which do not unify the operands while S is not known (only a number on the left of a comparison picks its one
    /// impl's right-hand side, `3 == v.iter().sum()`, as does a type of the program's with one impl, cmp_rhs; one with
    /// several waits as the others). They are linked once a later use gives S (link_sum_ops); one
    /// never given is E0283 at the binding or the call (finish_open_sums), E0284 at the call where it is the right
    /// operand of a number's arithmetic (`1 + v.iter().sum()`, "cannot satisfy `<i32 as Add<_>>::Output == _`")
    #[cold]
    #[inline(never)]
    fn sum_operands(&mut self, op: &str, l: u32, r: u32, re: &Expr) -> Option<u32> {
        let cmp = matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=");
        let left = self.open_sum(l);
        let mut right = !left && self.open_sum(r);
        if right && cmp {
            match self.cmp_rhs(op, l) {
                Some(Some(t)) => {
                    let k = self.known(t);
                    self.unify(r, k);
                    right = false;
                }
                Some(None) => {}
                None => right = false,
            }
        }
        if !left && !right {
            return None;
        }
        let assign = !cmp && op.ends_with('=');
        if right && !assign && !cmp
            && let Expr::MethodCall(_, m, _, _, sp) = crate::program::strip_parens(re)
            && matches!(m.as_str(), "sum" | "product")
            && let Some(entry) = self.sums.iter_mut().rev().find(|e| e.2.is_some_and(|(p, _)| p == sp.at))
        {
            entry.2 = entry.2.map(|(p, m)| (p, if m == "sum" { "sum op" } else { "product op" }));
        }
        let out = if cmp {
            self.known(Ty::Bool)
        } else if assign {
            self.known(Ty::Unit)
        } else {
            self.var()
        };
        self.sum_ops.push((op.into(), l, r, out));
        Some(out)
    }

    /// The comparison `l == s` (`l < s` ..) of an l of a type of the program's, a sum's S on the right: the right-hand
    /// side of the type's one PartialEq (PartialOrd) impl, Some(Some(R)), which rustc takes for S (`k == s` of an `impl
    /// PartialEq<i32> for Key`); Some(None) where it has several, or one of a parameter. None where l is no such type, or
    /// is compared with itself only (a derive's), as any operands are
    fn cmp_rhs(&mut self, op: &str, l: u32) -> Option<Option<Ty>> {
        let mut t = self.resolve(l)?;
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        let Ty::Struct(sid) = t else { return None };
        let p = self.prog;
        let (m, tr, args) = if matches!(op, "==" | "!=") { ("eq", "PartialEq", &p.peq) } else { ("partial_cmp", "PartialOrd", &p.pord) };
        let b = p.base_of(sid);
        // (the impl for the type itself, `S::eq`, and those of the trait with an argument, `S::<PartialEq<i32>>::eq`)
        let prefix = format!("{}::<{tr}<", p.structs[b as usize].name);
        // (an impl whose self type is the left side's, or may be: not the impl for another instance, `PartialEq<i64>
        // for Key<u16>` of a `Key<u8>`; and of the trait, not an inherent `eq` of the type, `Key::eq(&self, &i64)`)
        let applies = |f: u32| p.sigs[f as usize].self_ty.is_none_or(|s| s == t || p.has_param(s));
        let of_trait = |f: u32| p.sigs[f as usize].impl_trait.as_deref().is_some_and(|x| x.split('<').next().map(str::trim) == Some(tr));
        let fns = p.method(sid, m).filter(|&f| of_trait(f)).into_iter().chain(args.iter().copied().filter(|&f| {
            let n = &p.names[f as usize];
            n.starts_with(&prefix) && n.rsplit("::").next() == Some(m)
        })).filter(|&f| applies(f));
        let mut rhs: Vec<Option<Ty>> = fns.map(|f| match p.sigs[f as usize].params.get(1) {
            Some(Ty::Ref(false, r)) if !p.has_param(**r) => Some(**r),
            _ => None,
        }).collect();
        let own = |r: &Option<Ty>| matches!(r, Some(Ty::Struct(x)) if p.base_of(*x) == b);
        if p.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == tr)) && !rhs.iter().any(own) {
            rhs.push(Some(t));
        }
        match rhs.as_slice() {
            [] => None,
            [r] if own(r) => None,
            [r] => Some(*r),
            _ => Some(None),
        }
    }

    /// `-` / `!` of a sum's S nothing gave yet (`-v.iter().sum()`, `-s` of a `let s = v.iter().sum();`): rustc's E0282,
    /// as the operator needs its operand's type there, whatever a later use gives. At the call, or at the binding whose
    /// type S is
    #[cold]
    #[inline(never)]
    fn unary_sum(&mut self, v: u32, x: &Expr) {
        let root = self.find(v);
        let Some((at, method)) = (0..self.sums.len()).find_map(|i| {
            let (s, _, at) = self.sums[i];
            (self.find(s) == root).then_some(at).flatten()
        }) else {
            return;
        };
        let direct = matches!(crate::program::strip_parens(x), Expr::MethodCall(_, m, _, _, sp) if sp.at == at && matches!(m.as_str(), "sum" | "product"));
        let binding = if direct {
            None
        } else {
            (0..self.sum_lets.len()).find_map(|i| {
                let (w, p) = self.sum_lets[i];
                (self.find(w) == root).then_some(p)
            })
        };
        let method = method.split(' ').next().unwrap_or(method);
        let param = if method == "product" { "P" } else { "S" };
        let message = format!("type annotations needed: cannot infer type of the type parameter `{param}` declared on the method `{method}` (E0282)");
        self.unary_sum = Some((binding.unwrap_or(at), message));
    }

    /// The operators of sum_operands whose S a use gave since (all: every one, once finish_open_sums gave the rest
    /// theirs): unified as any other
    #[cold]
    #[inline(never)]
    fn link_sum_ops(&mut self, all: bool) {
        loop {
            let waiting = self.sum_ops.len();
            for (op, l, r, out) in std::mem::take(&mut self.sum_ops) {
                if !all && (self.open_sum(l) || self.open_sum(r)) {
                    self.sum_ops.push((op, l, r, out));
                    continue;
                }
                let v = self.binary_vars(&op, l, r);
                self.unify(v, out);
            }
            // (one linked may give the S of one before it, `s3 = s2 + 1` that of `s4 = s3 * 2`: again, until none is)
            if self.sum_ops.is_empty() || self.sum_ops.len() == waiting {
                break;
            }
        }
    }

    /// The Item of a placeholder bounded by std's IntoIterator, while a body is inferred with placeholders
    fn rigid_item(&self, t: Ty) -> Option<Ty> {
        self.rigid_calls.as_ref()?;
        let Ty::Struct(sid) = t else { return None };
        self.prog.into_iter_item(sid)
    }

    /// The Output of an operator whose left side is a placeholder, by the bound of the operator's trait
    #[cold]
    fn rigid_operator(&mut self, op: &str, l: u32) -> Option<u32> {
        let tr = match op {
            "+" => "Add",
            "-" => "Sub",
            "*" => "Mul",
            "/" => "Div",
            "%" => "Rem",
            "&" => "BitAnd",
            "|" => "BitOr",
            "^" => "BitXor",
            "<<" => "Shl",
            ">>" => "Shr",
            "neg" => "Neg",
            "!" => "Not",
            _ => return None,
        };
        let Some(Ty::Struct(sid)) = self.resolve(l) else { return None };
        if !self.prog.is_placeholder(sid) {
            return None;
        }
        self.assoc_var(l, &format!("{}{tr}:Output", crate::ast_types::TRAIT_ASSOC))
    }

    fn operator_rhs_adt(&mut self, r: u32) -> bool {
        let root = self.find(r) as usize;
        matches!(self.shape[root], Some(Shape::Adt(..) | Shape::Known(Ty::Struct(_))))
    }

    #[cold]
    fn unique_primitive_operator(&mut self, op: &str, l: u32, r: u32) -> Option<(Ty, Ty, u32)> {
        let root = self.find(l) as usize;
        if self.shape[root].is_none() && !self.int_lit[root] && !self.float_lit[root] {
            return None;
        }
        let mut found = None;
        for &(lhs, rhs, operator, id) in &self.prog.primitive_binary_operators {
            if operator == op && self.fits(l, lhs, 0) && self.fits(r, rhs, 0) {
                if found.is_some() { return None }
                found = Some((lhs, rhs, id));
            }
        }
        found
    }

    /// (binary's own, inlined into it: a call of its own cost every operator of every program 0.05% of the check)
    #[inline(always)]
    fn binary_vars(&mut self, op: &str, l: u32, r: u32) -> u32 {
        let is_adt = |this: &mut Self, v: u32| {
            let mut t = this.resolve(v);
            while let Some(Ty::Ref(_, i)) = t {
                t = Some(*i);
            }
            matches!(t, Some(Ty::Struct(_)))
        };
        // A constructor such as C::new(2, 3) can already have a known
        // nominal type while its integer arguments still need context.
        if !self.prog.primitive_binary_operators.is_empty() && self.operator_rhs_adt(r)
            && let Some((lhs, rhs, id)) = self.unique_primitive_operator(op, l, r)
        {
            let left = self.known(lhs);
            self.unify(l, left);
            // (a generic impl's, `impl<O> Mul<F32<O>> for f32`: its parameters by the right operand)
            if self.prog.sigs[id as usize].is_generic() {
                return self.apply_recv(Some(id), vec![r], l);
            }
            let right = self.known(rhs);
            self.unify(r, right);
            let ret = self.prog.sigs[id as usize].ret;
            return self.known(ret);
        }
        let adt = is_adt(self, l) || is_adt(self, r);
        if adt && !self.prog.primitive_binary_operators.is_empty() && let Some(rhs) = self.resolve(r) {
            if let Some(lhs) = self.resolve(l) {
                if let Some(id) = self.prog.primitive_binary_operator(lhs, rhs, op) {
                    return self.apply_recv(Some(id), vec![r], l);
                }
            } else {
                let left = self.find(l) as usize;
                if self.int_lit[left] {
                    // The right operand determines the literal's type if it has one integer operator.
                    let mut candidates = self.prog.primitive_binary_operators.iter().filter(|&&(lhs, right, operator, _)| {
                        lhs.is_int() && right == rhs && operator == op
                    });
                    if let Some(&(lhs, _, _, id)) = candidates.next() && candidates.next().is_none() {
                        let ty = self.known(lhs);
                        self.unify(l, ty);
                        return self.apply_recv(Some(id), vec![r], l);
                    }
                }
            }
        }
        // (a side that is an object or a reference to one, `a == b` of an `a: &dyn Foo` and a `b: &i32` with `trait Foo:
        // PartialEq<i32>`: the sides as they are, not the number behind the other's reference)
        let object = |this: &mut Self, v: u32| {
            let f = this.find(v);
            match this.shape[f as usize] {
                Some(Shape::Known(Ty::Dyn(_) | Ty::Ref(_, Ty::Dyn(_)))) => true,
                Some(Shape::Ref(_, x)) => {
                    let fx = this.find(x);
                    matches!(this.shape[fx as usize], Some(Shape::Known(Ty::Dyn(_))))
                }
                _ => false,
            }
        };
        let cmp = matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=");
        let (l, r) = if adt || matches!(op, "&&" | "||" | "<<" | ">>" | "<<=" | ">>=") || cmp && (object(self, l) || object(self, r)) {
            (l, r)
        } else {
            (self.num_operand(l), self.num_operand(r))
        };
        if self.rigid_calls.is_some() && !cmp && let Some(output) = self.rigid_operator(op, l) {
            return output;
        }
        match op {
            "&&" | "||" => {
                let k = self.known(Ty::Bool);
                self.unify(l, k);
                self.unify(r, k);
                k
            }
            "==" | "!=" => {
                if adt && !self.prog.peq.is_empty()
                    && let (Some(lhs), Some(rhs)) = (self.resolve(l), self.resolve(r))
                    && self.prog.cross_instance_eq(lhs, rhs)
                {
                    return self.known(Ty::Bool);
                }
                let (fl, fr) = (self.find(l), self.find(r));
                // (an object against a value of another type, `*a == 1` of an `a: &dyn Foo` with `trait Foo:
                // PartialEq<i32>`: the supertrait's right-hand side, not one type)
                // (a literal's variable has no shape yet: a number all the same)
                let dynish = |s: Option<Shape>| matches!(s, Some(Shape::Known(Ty::Dyn(_))));
                let known = |this: &Self, f: u32| this.shape[f as usize].is_some() || this.int_lit[f as usize] || this.float_lit[f as usize];
                let (sl, sr) = (self.shape[fl as usize], self.shape[fr as usize]);
                // String has heterogeneous PartialEq impls. Leave an open closure
                // argument for its call sites, e.g. |name| field.name == name.
                if self.clo_depth != 0 && known(self, fl) != known(self, fr)
                    && let Some(Shape::Known(Ty::Struct(id))) = sl.or(sr)
                    && self.prog.structs[id as usize].name == "String"
                    && self.prog.is_prelude_ty(Ty::Struct(id))
                {
                    return self.known(Ty::Bool);
                }
                if known(self, fl) && known(self, fr) && dynish(sl) != dynish(sr) {
                    if dynish(sl) {
                        self.object_literal(l, r, "PartialEq");
                    }
                    return self.known(Ty::Bool);
                }
                match (sl, sr) {
                    (Some(Shape::Ref(_, x)), Some(s)) if !matches!(s, Shape::Ref(..)) => self.seq_unify(x, r),
                    (Some(s), Some(Shape::Ref(_, y))) if !matches!(s, Shape::Ref(..)) => self.seq_unify(l, y),
                    (Some(Shape::Ref(_, x)), Some(Shape::Ref(_, y))) => {
                        let (fx, fy) = (self.find(x), self.find(y));
                        let seqish =
                            |s: &Option<Shape>| matches!(s, Some(Shape::Slc(_) | Shape::Arr(..) | Shape::Known(Ty::Slice(_) | Ty::Array(..))));
                        let dynish = |s: &Option<Shape>| matches!(s, Some(Shape::Known(Ty::Dyn(_))));
                        // (an object against a value of another type, `a == &Foo` of an `a: &dyn A` with `trait A:
                        // PartialEq<Foo>`: the supertrait's right-hand side, not one type)
                        if dynish(&self.shape[fx as usize]) != dynish(&self.shape[fy as usize]) && known(self, fx) && known(self, fy) {
                            if dynish(&self.shape[fx as usize]) {
                                self.object_literal(x, y, "PartialEq");
                            }
                        } else if seqish(&self.shape[fx as usize]) && seqish(&self.shape[fy as usize]) {
                            self.seq_unify(x, y)
                        } else {
                            // PartialEq for references compares the referents.
                            // A borrowed Vec and a byte string share only their element.
                            self.seq_unify(l, r)
                        }
                    }
                    _ => self.seq_unify(l, r),
                }
                self.known(Ty::Bool)
            }
            "<" | "<=" | ">" | ">=" => {
                // (an object against a value of another type, `*b < Foo` of a `b: &dyn B` with `trait B:
                // PartialOrd<Foo>`: the supertrait's right-hand side, not one type)
                let dynish = |this: &mut Self, t: u32| {
                    let f = this.find(t);
                    match this.shape[f as usize] {
                        Some(Shape::Known(Ty::Dyn(_) | Ty::Ref(_, Ty::Dyn(_)))) => Some(true),
                        Some(Shape::Ref(_, x)) => {
                            let fx = this.find(x);
                            Some(matches!(this.shape[fx as usize], Some(Shape::Known(Ty::Dyn(_)))))
                        }
                        Some(_) => Some(false),
                        None => (this.int_lit[f as usize] || this.float_lit[f as usize]).then_some(false),
                    }
                };
                if let (Some(a), Some(b)) = (dynish(self, l), dynish(self, r))
                    && a != b
                {
                    if a {
                        self.object_literal(l, r, "PartialOrd");
                    }
                    return self.known(Ty::Bool);
                }
                self.unify(l, r);
                self.known(Ty::Bool)
            }
            // (the left operand's type, a number behind a reference dereferenced: `let _: u8 = &0 << 0;`)
            "<<" | ">>" if !adt => self.num_operand(l),
            // (a struct's, or a reference to one's: the impl's `shl` / `shr`, whose Output is the type, `impl Shl<u8> for
            // &S { type Output = u32; .. }`; the operands are not unified)
            "<<" | ">>" => {
                let m = if op == "<<" { "shl" } else { "shr" };
                let found = match self.resolve(l) {
                    Some(Ty::Struct(sid)) => self.prog.std_method(sid, m),
                    Some(Ty::Ref(_, Ty::Struct(sid))) => self.prog.method(*sid, &format!("__ref_{m}")),
                    _ => None,
                };
                // (of two impls, `Shl<u8>` and `Shl<u16>`, the one the right operand's type picks: while that is not
                // known (`let n = 9; S(1) << n`), neither's signature is taken, as code generation picks by it)
                let group = found.and_then(|id| self.prog.overloads.get(crate::program::overload_key(&self.prog.names[id as usize])));
                let found = match (found, group) {
                    (Some(_), Some(g)) if g.iter().filter(|&&c| self.prog.may_be_std_method(c, m)).nth(1).is_some() => {
                        let rt = self.resolve(r);
                        let fit: Vec<u32> = g
                            .iter()
                            .copied()
                            .filter(|&c| self.prog.may_be_std_method(c, m))
                            .filter(|&c| {
                                let sig = &self.prog.sigs[c as usize];
                                let mut sol = vec![None; sig.generics.len()];
                                rt.is_some_and(|t| sig.params.get(1).is_some_and(|&pt| self.prog.match_ty(pt, t, &mut sol)))
                            })
                            .collect();
                        match fit.as_slice() {
                            [c] => Some(*c),
                            _ => return self.var(),
                        }
                    }
                    _ => found,
                };
                match found {
                    Some(id) => self.apply_recv(Some(id), vec![r], l),
                    None => l,
                }
            }
            "<<=" | ">>=" if !adt => self.known(Ty::Unit),
            // (a struct's with impls for two right operands, `AddAssign<Saturating<u8>>` and `AddAssign<u8>` (std's
            // Saturating, #304), or four (std's Wrapping's `BitAndAssign<&u32>` and the others): the one the right
            // operand's type picks, an integer literal the one for a number; the operands are not unified, nor a
            // shift's at all)
            "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "&=" | "|=" | "<<=" | ">>=" => {
                let m = match op {
                    "+=" => "add_assign",
                    "-=" => "sub_assign",
                    "*=" => "mul_assign",
                    "/=" => "div_assign",
                    "%=" => "rem_assign",
                    "^=" => "bitxor_assign",
                    "&=" => "bitand_assign",
                    "|=" => "bitor_assign",
                    "<<=" => "shl_assign",
                    _ => "shr_assign",
                };
                // Only the string representation implements += &str.
                if op == "+=" && !self.cow_defaults.is_empty()
                    && let Some(&sid) = self.prog.struct_index.get("__CowStr")
                    && let Some(t) = self.resolve(r)
                    && (matches!(t, Ty::Ref(false, Ty::Str)) || t == Ty::Struct(sid))
                {
                    let root = self.find(l);
                    if self.shape[root as usize].is_none() && (0..self.cow_defaults.len()).any(|i| {
                        let value = self.cow_defaults[i];
                        self.find(value) == root
                    }) {
                        let string = self.known(Ty::Struct(sid));
                        self.unify(l, string);
                        return self.known(Ty::Unit);
                    }
                }
                let found = match self.resolve(l) {
                    Some(Ty::Struct(sid)) if adt => self.prog.std_method(sid, m),
                    _ => None,
                };
                let group = found.and_then(|id| self.prog.overloads.get(crate::program::overload_key(&self.prog.names[id as usize])));
                if let (Some(_), Some(g)) = (found, group) {
                    if g.len() > 1 {
                        let g: Vec<u32> = g.iter().copied().filter(|&c| self.prog.may_be_std_method(c, m)).collect();
                        let rt = self.resolve(r);
                        let mut pick: Vec<u32> = g
                            .iter()
                            .copied()
                            .filter(|&c| {
                                let sig = &self.prog.sigs[c as usize];
                                let Some(&pt) = sig.params.get(1) else { return false };
                                match rt {
                                    Some(t) => self.prog.match_ty(pt, t, &mut vec![None; sig.generics.len()]),
                                    None => !matches!(pt, Ty::Struct(_)),
                                }
                            })
                            .collect();
                        // (of none or two or more, a right operand with a literal in it, `&2` / `&Wrapping(2)` (whose
                        // resolved type has the literal's default i32, which `T` and `&T` both take, and `&usize` not): the
                        // one whose right side, with the impl's parameters the receiver's (`&u32` / `&Wrapping<u32>`), the
                        // operand may be)
                        if pick.len() != 1 && let Some(lt) = self.resolve(l) {
                            let concrete: Vec<(u32, Ty)> = (if pick.is_empty() { &g } else { &pick })
                                .iter()
                                .filter_map(|&c| {
                                    let sig = &self.prog.sigs[c as usize];
                                    let recv = match *sig.params.first()? {
                                        Ty::Ref(_, s) => *s,
                                        p0 => p0,
                                    };
                                    let mut sol = vec![None; sig.generics.len()];
                                    if !self.prog.match_ty(recv, lt, &mut sol) {
                                        return None;
                                    }
                                    let args = sol.into_iter().collect::<Option<Vec<Ty>>>()?;
                                    Some((c, self.prog.subst(*sig.params.get(1)?, &args)))
                                })
                                .collect();
                            let fitting: Vec<u32> = concrete.into_iter().filter(|&(_, pt)| self.fits(r, pt, 0)).map(|(c, _)| c).collect();
                            if let [c] = fitting.as_slice() {
                                pick = vec![*c];
                            }
                        }
                        if let [c] = pick.as_slice() {
                            self.apply_recv(Some(*c), vec![r], l);
                            return self.known(Ty::Unit);
                        }
                    }
                }
                if !matches!(op, "<<=" | ">>=") {
                    // (a left side no use typed yet, `den *= i` of a `let mut den = 1u8.into();` that a later `&mut
                    //  den` makes a BigUint (bigdecimal's exp.rs): rustc's `?T: MulAssign<u64>`, which does not make it
                    //  the right side's type. That waits for the end of the body (open_assign_ops))
                    let root = self.find(l) as usize;
                    if self.shape[root].is_none() && !self.int_lit[root] && !self.float_lit[root]
                        && self.resolve(r).is_some_and(|t| t.is_int() || t.is_float())
                    {
                        self.open_assign_ops.push((l, r));
                    } else {
                        self.unify(l, r);
                    }
                }
                self.known(Ty::Unit)
            }
            _ => {
                let m = match op {
                    "+" => "add",
                    "-" => "sub",
                    "*" => "mul",
                    "/" => "div",
                    "%" => "rem",
                    "&" => "bitand",
                    "|" => "bitor",
                    "^" => "bitxor",
                    _ => "",
                };
                let lt = self.resolve(l);
                let found = match lt {
                    Some(Ty::Struct(sid)) if !m.is_empty() => self.prog.std_method(sid, m).map(|id| (id, l)),
                    Some(Ty::Ref(_, Ty::Struct(sid))) if !m.is_empty() => self.prog.method(*sid, &format!("__ref_{m}")).map(|id| (id, l)),
                    None if !m.is_empty() => match self.resolve(r) {
                        Some(Ty::Ref(_, Ty::Struct(sid))) => self.prog.method(*sid, &format!("__ref_{m}")).map(|id| (id, l)),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((id, recv)) = found {
                    // (also of a reference's impls, `impl Add<&B> for &A` beside `impl Add<&A> for &A`: curve25519-dalek's
                    // `&EdwardsPoint + &AffineNielsPoint`, whose Output is another type)
                    let id = match lt {
                        Some(Ty::Struct(_) | Ty::Ref(_, Ty::Struct(_))) => self.pick_binop_overload(id, lt, r),
                        _ => id,
                    };
                    return self.apply_recv(Some(id), vec![r], recv);
                }
                self.unify(l, r);
                l
            }
        }
    }

    /// Of a struct's operator method with impls for several right operands or self types (typenum's `impl Sub<B1> for
    /// UInt<UTerm, B1>` beside `impl<Ul, Bl, Ur: Unsigned> Sub<Ur> for UInt<Ul, Bl>`), the one impl whose self type
    /// and right operand take the operands' types and whose parameters' bounds hold for them (#660)
    #[cold]
    #[inline(never)]
    fn pick_binop_overload(&mut self, id: u32, lt: Option<Ty>, r: u32) -> u32 {
        let prog = self.prog;
        let key = crate::program::overload_key(&prog.names[id as usize]);
        let Some(g) = prog.overloads.get(key).filter(|g| g.len() > 1) else {
            return id;
        };
        // (not another method of the name beside them, an inherent `add`)
        let own = key.rsplit("::").next().unwrap_or(key);
        let g = || g.iter().copied().filter(|&c| prog.may_be_std_method(c, own));
        let Some(lt) = lt else { return id };
        if prog.has_param(lt) {
            return id;
        }
        let bounds_hold = |sig: &crate::program::FnSig, sol: &[Option<Ty>]| {
            sig.generics.iter().zip(sol).all(|((_, bs), a)| a.is_none_or(|a| prog.has_param(a) || bs.iter().all(|b| prog.implements(a, b))))
        };
        if let Some(rt) = self.resolve(r) && !prog.has_param(rt) {
            let pick: Vec<u32> = g()
                .filter(|&c| {
                    let sig = &prog.sigs[c as usize];
                    let [p0, p1] = sig.params[..] else { return false };
                    let mut sol = vec![None; sig.generics.len()];
                    // (Self exactly: a `*const T` impl is not one for `&T`)
                    prog.match_ty_exact(p0, lt, &mut sol) && prog.match_ty(p1, rt, &mut sol) && bounds_hold(sig, &sol)
                })
                .collect();
            if let [c] = pick[..] {
                return c;
            }
        }
        // (none or two or more, a right operand with a literal in it, `w + &Wrapping(9)` (whose resolved type has the
        // literal's default i32): the one whose right side, with the impl's parameters the left operand's
        // (`&Wrapping<u8>`), the operand may be)
        let concrete: Vec<(u32, Ty)> = g()
            .filter_map(|c| {
                let sig = &prog.sigs[c as usize];
                let [p0, p1] = sig.params[..] else { return None };
                let mut sol = vec![None; sig.generics.len()];
                if !prog.match_ty_exact(p0, lt, &mut sol) || !bounds_hold(sig, &sol) {
                    return None;
                }
                let args = sol.into_iter().collect::<Option<Vec<Ty>>>()?;
                Some((c, prog.subst(p1, &args)))
            })
            .collect();
        let fitting: Vec<u32> = concrete.into_iter().filter(|&(_, pt)| self.fits(r, pt, 0)).map(|(c, _)| c).collect();
        match fitting[..] {
            [c] => c,
            _ => id,
        }
    }

    /// The type of `Vec::from(x)` (see `call`)
    #[cold]
    #[inline(never)]
    fn vec_from(&mut self, x: &Expr) -> u32 {
        let vb = self.prog.struct_index["Vec"];
        let a = self.expr(x);
        let el = match self.elem_of(a) {
            Some(e) => e,
            None => {
                let d = self.deref_expr(a);
                let r = self.find(d);
                let bytes = match self.shape[r as usize] {
                    Some(Shape::Known(Ty::Str)) => true,
                    Some(Shape::Known(Ty::Struct(sid))) => self.prog.structs[sid as usize].base.is_none() && self.prog.structs[sid as usize].name == "String",
                    _ => false,
                };
                let source = self.find(a);
                let deque = self.prog.struct_index.get("VecDeque").copied();
                match self.shape[source as usize] {
                    Some(Shape::Known(Ty::Struct(sid))) if Some(self.prog.base_of(sid)) == deque => {
                        let item = self.prog.structs[sid as usize].args.first().copied();
                        match item {
                            Some(item) => self.known(item),
                            None => self.var(),
                        }
                    }
                    Some(Shape::Adt(base, start, 1)) if Some(base) == deque => self.adt_args[start as usize],
                    _ if bytes => self.known(Ty::U8),
                    _ => self.var(),
                }
            }
        };
        self.adt(vb, vec![el])
    }

    /// `i32::pow(2, 10)` / `Trait::m(&x, a)` / `Ord::cmp(&a, &b)` / `HashMap::from([..])` などをメソッド呼び出しなどに
    /// 書き換えたもの (front.rs の prim_method_call と同じ規則)
    /// Whether the `from`s of the number type ty are all the prelude's `From` impls (`impl From<NonZero<usize>> for
    /// usize`), some of them: none is the program's (a From impl, or another trait's `from`, num-traits' NumCast)
    fn prelude_only_from(&self, ty: &str) -> bool {
        let key = format!("{ty}::from");
        let prelude = |i: u32| {
            self.prog.item_of.get(i as usize).copied().flatten().is_some_and(|it| it >= self.prog.prelude_from)
                && self.prog.sigs[i as usize].impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == "From")
        };
        match self.prog.overloads.get(key.as_str()) {
            Some(cs) => cs.iter().all(|&c| prelude(c)),
            None => self.prog.index.get(key.as_str()).is_some_and(|&i| prelude(i)),
        }
    }

    fn prim_method_call(&self, f: &Expr, args: &[Expr], num_arg: bool) -> Option<Expr> {
        let Expr::Path(None, p) = f else { return None };
        if args.is_empty() {
            return None;
        }
        // (std's `IntoIterator::into_iter(x)`, itertools' `izip!`: `x.into_iter()`, whose receiver keeps its `&`)
        if let ([owner, method], [source]) = (p.segs.as_slice(), args)
            && owner.name == "IntoIterator" && owner.args.is_empty()
            && method.name == "into_iter" && method.args.is_empty()
            && !self.prog.user_traits.contains("IntoIterator")
            && !self.prog.struct_index.contains_key("IntoIterator")
        {
            return Some(mcall(Expr::Paren(Box::new(source.clone())), "into_iter", vec![]));
        }
        let pp = PPath::of(p);
        {
            let q = self.prog.strip_mods_p(&pp).unwrap_or(pp.clone());
            if q.segs.len() == 2 && q.segs.iter().all(|s| !s.args) {
                let tr = &q.segs[0].name;
                let ms = &q.segs[1].name;
                if self.prog.keep_blanket_trait_path(tr) || self.prog.trait_method_shares_builtin_name(tr, ms) {
                    return None;
                }
                if let Some(ds) = self.prog.traits.get(tr) {
                    let selfm = ds
                        .iter()
                        .any(|&d| self.prog.sigs[d as usize].has_self && self.prog.names[d as usize].rsplit("::").next() == Some(ms.as_str()));
                    // (not of a trait implemented for `[T]` / `str` whose method has a name they have one of their
                    // own: `It::iter(s)` is the impl's, which `s.iter()` would not be. The path call is typed by the
                    // trait's method)
                    let on_seq = || {
                        (Program::std_inherent(Ty::Slice(intern(Ty::U8)), ms) || Program::std_inherent(Ty::Str, ms))
                            && self.prog.sigs.iter().any(|s| {
                                matches!(s.self_ty, Some(Ty::Slice(_) | Ty::Str))
                                    && s.impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim() == tr.as_str())
                            })
                    };
                    if selfm && !matches!(tr.as_str(), "Ord" | "PartialOrd" | "PartialEq" | "Eq") && !on_seq() {
                        // (a trait with an impl for references to a type parameter: the receiver as ufcs_ref_recv
                        // writes it, whose probe makes Self the path call's (#144))
                        let ref_tr = self.prog.ref_impls_of.contains_key(tr.as_str());
                        let recv = match &args[0] {
                            a if ref_tr => ufcs_ref_recv(a, self.prog.trait_recv_kind(tr, ms).flatten()),
                            a @ Expr::Ref(..) if self.prog.ufcs_keeps_ref(tr, ms) => Expr::Paren(Box::new(a.clone())),
                            Expr::Ref(_, e) => (**e).clone(),
                            a => a.clone(),
                        };
                        return Some(mcall(recv, ms, args[1..].to_vec()));
                    }
                }
            }
        }
        if p.segs.len() != 2 {
            return None;
        }
        let ty = p.segs[0].name.as_str();
        let m = p.segs[1].name.as_str();
        if matches!(ty, "Ord" | "PartialOrd" | "PartialEq" | "Eq") && args.len() == 2 {
            return Some(mcall(args[0].clone(), m, vec![args[1].clone()]));
        }
        let t = Ty::prim(ty)?;
        if t == Ty::Char || t == Ty::Bool {
            return None;
        }
        if m == "from" && args.len() == 1 && (self.fn_by(p).is_none() || num_arg || self.prog.prim_from_is_std(ty)) {
            return Some(Expr::Paren(Box::new(Expr::Cast(Box::new(Expr::Paren(Box::new(args[0].clone()))), Box::new(PTy::Path(None, path1(ty)))))));
        }
        if m.starts_with("from") || m.starts_with("try_from") || m == "default" || m == "new" {
            return None;
        }
        // (nor a trait's provided fn without self, exr's `u64::read_vec_le(read, n, ..)`: the first argument is no
        // receiver)
        if self.fn_by(p).is_some() || self.provided_by_type_path(p).is_some() {
            return None;
        }
        let recv = match &args[0] {
            Expr::Lit(_, _) => Expr::Cast(Box::new(args[0].clone()), Box::new(PTy::Path(None, path1(ty)))),
            a => a.clone(),
        };
        Some(mcall(recv, m, args[1..].to_vec()))
    }

    fn expr_inner(&mut self, e: &Expr) -> u32 {
        match e {
            Expr::Range(None, None, false) => match self.prog.range_full_ty() { Some(ty) => self.known(ty), None => self.var() },
            Expr::Range(a, b, incl) => {
                let name = if *incl {
                    "RangeInclusive"
                } else if b.is_none() {
                    "RangeFrom"
                } else {
                    "Range"
                };
                // (`..b` / `..=b` / `..`: RangeTo / RangeToInclusive / RangeFull, as the lowering makes them, when the
                // prelude has them)
                let name = match (a, b, *incl) {
                    (None, Some(_), false) if self.prog.struct_index.contains_key("RangeTo") => "RangeTo",
                    (None, Some(_), true) if self.prog.struct_index.contains_key("RangeToInclusive") => "RangeToInclusive",
                    _ => name,
                };
                let el = self.var();
                for x in a.iter().chain(b.iter()) {
                    let xv = self.expr(x);
                    self.unify(el, xv);
                }
                match self.prog.struct_index.get(name) {
                    Some(&b) => self.adt(b, vec![el]),
                    None => self.var(),
                }
            }
            Expr::Macro(p, g, sp) => {
                let saved = std::mem::replace(&mut self.mbase, sp.at);
                let r = self.macro_expr(p, g);
                self.mbase = saved;
                r
            }
            Expr::Lit(t, _) => self.lit_var(t),
            Expr::Paren(x) => self.expr(x),
            Expr::Try(x) => {
                let operand = match self.try_call_expected(e, x) {
                    Some(expected) => self.expr_expected_var(x, Some(expected)),
                    None => self.expr(x),
                };
                let (v, _) = self.auto_deref(operand, None);
                let r = self.find(v);
                let base = match self.shape[r as usize] {
                    Some(Shape::Known(Ty::Struct(sid))) => Some(self.prog.base_of(sid)),
                    Some(Shape::Adt(b, _, _)) => Some(b),
                    _ => None,
                };
                match base {
                    // (戻り値の型がまだ決まっていない (クロージャ): `Ok(a? + b?)` の Result のエラー型は `?` のものとする)
                    Some(b) if self.prog.structs[b as usize].name == "Result" => {
                        let vars = self.adt_view(v, b);
                        let ret0 = self.ret;
                        let r = self.find(ret0);
                        let unknown = match self.shape[r as usize] {
                            None => true,
                            Some(Shape::Adt(rb, st, len)) if rb == b => {
                                let e = self.adt_vars_of(st, len)[1];
                                let fe = self.find(e);
                                self.shape[fe as usize].is_none()
                            }
                            _ => false,
                        };
                        if unknown {
                            let ret = self.ret;
                            let rv = self.adt_view(ret, b);
                            self.try_ret_defaults.push((rv[1], vars[1]));
                        } else if let Some(error) = self.try_return_error(ret0, b) {
                            self.try_errs.push((vars[1], error));
                        }
                        self.try_outputs.push(vars[0]);
                        self.inherit_path_payload(operand, vars[0], PathWrapper::Result);
                        vars[0]
                    }
                    Some(b) if self.prog.structs[b as usize].name == "Option" => {
                        let payload = self.adt_view(v, b)[0];
                        self.try_outputs.push(payload);
                        self.inherit_path_payload(operand, payload, PathWrapper::Option);
                        payload
                    },
                    Some(b) if self.prog.structs[b as usize].name == "Poll" => {
                        match self.resolve(v).and_then(|ty| self.prog.poll_try_output(ty)) {
                            Some((output, _)) => self.known(output),
                            None => self.var(),
                        }
                    }
                    _ => self.var(),
                }
            }
            Expr::Tuple(xs) if xs.is_empty() => self.known(Ty::Unit),
            Expr::Tuple(xs) => {
                let base = self.prog.tuple_base(xs.len());
                let mut args = vec![];
                let fields = self.aggregate_var(e).map(|v| self.adt_view(v, base)).unwrap_or_default();
                for (i, x) in xs.iter().enumerate() {
                    let v = self.expr_for_param(x, fields.get(i).copied());
                    args.push((i.to_string(), v));
                }
                self.adt_ctor(base, None, args)
            }
            Expr::Array(xs) => {
                let expected = self.aggregate_var(e).and_then(|v| self.elem_of(v));
                let el = expected.unwrap_or_else(|| self.var());
                for x in xs {
                    let v = if self.ordered_arguments { self.expr_expected_var(x, Some(el)) } else { self.expr(x) };
                    // Keep the first tuple as the coercion target. In
                    // [(name, xs), (&owned, &[])], later fields can
                    // coerce to &str and &[T] without changing the target.
                    if matches!(x, Expr::Tuple(_)) {
                        self.unify(v, el);
                    } else {
                        self.unify(el, v);
                    }
                }
                self.with(Shape::Arr(el, xs.len() as u32))
            }
            Expr::Repeat(x, n) => {
                let element = self.aggregate_var(e).and_then(|v| {
                    let root = self.find(v);
                    match self.shape[root as usize] { Some(Shape::Arr(el, _)) => Some(el), _ => None }
                });
                let el = self.expr_for_param(x, element);
                if crate::ast_types::infer_array_len(n) {
                    let length = self.var();
                    return self.array_with_len_var(el, crate::types::CONST_LEN_BASE, length);
                }
                let n = match &**n {
                    Expr::Lit(t, _) if num_suffix(t).1.is_empty() && !num_suffix(t).0 => t.replace('_', "").parse::<u32>().ok(),
                    Expr::Lit(t, _) => {
                        let digits: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == '_').filter(|&c| c != '_').collect();
                        digits.parse::<u32>().ok()
                    }
                    // (a constant, `[0; SIZE]` with `const SIZE: usize = 2;` or `size_of::<u16>()`: its value, so the element
                    // keeps its type's link (bytes' `let mut buf = [0; SIZE]; self.copy_to_slice(&mut buf)`, #259))
                    x => self.prog.eval_const(x, 0).ok().and_then(|v| u32::try_from(v).ok()).or_else(|| {
                        let length = PTy::Array(Box::new(PTy::Tuple(vec![])), Box::new(x.clone()));
                        let Ty::Array(_, n) = self.parse_ty(&length)? else { return None };
                        (n < crate::types::CONST_LEN_BASE).then_some(n)
                    }),
                };
                // Only a count above one requires a Copy operand. Const
                // blocks are evaluated independently for every element.
                if n.is_some_and(|n| n > 1) && matches!(x.as_ref(), Expr::Call(..)) {
                    self.repeat_copy.push((el, crate::parse::expr_pos(x)));
                }
                match n {
                    Some(n) => self.with(Shape::Arr(el, n)),
                    None => self.var(),
                }
            }
            Expr::Index(base, ix, _) => self.index(base, ix),
            Expr::For(_, p, it, body) => self.for_loop(p, it, body),
            Expr::Block(_, _, b) => self.block_expected(b, self.aggregate_var(e)),
            // (a constant of a trait with parameters, `<S as Tr<A>>::C`)
            Expr::Path(q, p) if let Some(ty) = self.prog.trait_const_of_path(q.as_deref(), p, self.env, self.body_root()).and_then(|c| c.value_ty) => {
                self.known(ty)
            }
            // (and of a projection, `<T::A>::C`)
            Expr::Path(q @ Some(owner), p)
                if matches!(&**owner, PTy::Path(None, owner) if owner.segs.len() > 1)
                    && let Some(ty) = self.prog.any_trait_const_of_path(q.as_deref(), p, self.env, self.body_root()).and_then(|c| c.value_ty) =>
            {
                self.known(ty)
            }
            // (`T::BYTES` with T a type parameter: the type the impls' `BYTES` all have, `cur.add(2 * V::BYTES)`)
            Expr::Path(None, p)
                if p.segs.len() == 2 && (self.env.params.iter().any(|(g, _)| *g == p.segs[0].name) || p.segs[0].name == "Self") && self.prog.const_by_last.contains_key(&p.segs[1].name)
                    && self.variant_by(p).is_none() =>
            {
                let cs = &self.prog.const_by_last[&p.segs[1].name];
                // (the instance's own: `T::ZERO` with T = u8, of `impl Helper for u8 { const ZERO: Self = 0; }`, beside
                // the other impls' (#306))
                let inst = if p.segs[0].name == "Self" { self.env.self_ty } else { self.env.params.iter().find(|(g, _)| *g == p.segs[0].name).map(|g| g.1) };
                if let Some(&ci) = inst.filter(|t| !self.prog.has_param(*t)).and_then(|it| self.prog.const_index.get(format!("{}::{}", self.prog.tn(it), p.segs[1].name).as_str())) {
                    let t = self.prog.consts[ci as usize].ty;
                    if !self.prog.has_param(t) {
                        return self.known(t);
                    }
                }
                // (an integer's own, `Self::MIN` in clap_builder's `impl ValueParserFactory for u8`, where the name is
                // also NonZero's `MIN`: the integer, so `let start: i64 = Self::MIN.into();` takes `From<u8>`)
                if let Some(it) = inst.filter(|t| t.is_int()) {
                    match p.segs[1].name.as_str() {
                        "MIN" | "MAX" => return self.known(it),
                        "BITS" => return self.known(Ty::U32),
                        _ => {}
                    }
                }
                let t = self.prog.consts[cs[0] as usize].ty;
                if t.is_int() && cs.iter().all(|&c| self.prog.consts[c as usize].ty == t) {
                    self.known(t)
                } else {
                    self.var()
                }
            }
            Expr::Path(None, p)
                if p.segs.len() >= 2
                    || (p.segs.len() == 1 && self.lookup(&p.segs[0].name).is_none() && self.variant_by(p).is_some()) =>
            {
                match self.variant_by(p) {
                    Some((sid, vi)) => {
                        let v = self.adt_ctor(sid, Some(vi), vec![]);
                        if let Some(t) = self.variant_turbofish(p, sid) {
                            self.unify_written(v, t);
                        }
                        v
                    }
                    None if let Some(ci) = self.prog.root_const(p) => {
                        let ty = self.prog.consts[ci as usize].ty;
                        self.known(ty)
                    }
                    // (a constant of the prelude's at its std path, `std::env::consts::EXE_EXTENSION`: its type, so a
                    // method called on it is found (cc))
                    None if let Some(ci) = self.prog.std_const(p) && !self.prog.has_param(self.prog.consts[ci as usize].ty) => {
                        let t = self.prog.consts[ci as usize].ty;
                        self.known(t)
                    }
                    None => {
                        // `core::f32::NAN` and `std::f64::consts::PI` name primitive constants.
                        let path = match p.segs.as_slice() {
                            [root, primitive, _, ..] if matches!(root.name.as_str(), "std" | "core") && Ty::prim(&primitive.name).is_some() => &p.segs[1..],
                            path => path,
                        };
                        let first = path[0].name.as_str();
                        let second = path.get(1).map_or("", |segment| segment.name.as_str());
                        let tail = match path {
                            [.., owner, member] => [owner.name.as_str(), member.name.as_str()],
                            [member] => ["", member.name.as_str()],
                            [] => unreachable!(),
                        };
                        // (and an alias of an integer's, `Word::MAX` with crypto-bigint's `type Word = u64`: the
                        // integer's constant, so a method called on it is found with its arguments typed by it,
                        // `Word::MAX.ilog(radix.into())`)
                        let written = match (Ty::from_suffix(first).or((first == "char").then_some(Ty::Char)), path) {
                            (None, [owner, _]) if owner.args.is_empty() && self.prog.aliases.get(first).is_some_and(|(params, _)| params.is_empty()) => {
                                self.parse_ty(&PTy::Path(None, Path { segs: vec![owner.clone()], ..p.clone() })).filter(|t| t.is_int())
                            }
                            // (and a C type's, `c_int::MAX` of a `use core::ffi::c_int;`: `i32::count_ones(c_int::MAX)`)
                            (None, [owner, _]) if owner.args.is_empty() && first.starts_with("c_") && !self.prog.struct_index.contains_key(first) => {
                                crate::ast_types::ffi_alias(first).filter(|t| t.is_int())
                            }
                            (written, _) => written,
                        };
                        match written {
                            Some(t) if t.is_int() && p.segs.len() == 2 && second == "saturating_add"
                                && p.segs.iter().all(|seg| seg.args.is_empty()) && self.fn_by(p).is_none() =>
                            {
                                self.known(Ty::Fn(intern_fn(FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe: false, params: vec![t, t], ret: t })))
                            }
                            Some(_) if path.len() == 2 && second == "BITS" => self.known(Ty::U32),
                            // (`char::UNICODE_VERSION`: a `(u8, u8, u8)`)
                            Some(Ty::Char) if path.len() == 2 && second == "UNICODE_VERSION" => {
                                let base = self.prog.tuple_base(3);
                                let u = self.known(Ty::U8);
                                self.adt_ctor(base, None, (0..3).map(|i| (i.to_string(), u)).collect())
                            }
                            // A primitive's function paths fall through to function-item inference.
                            Some(t) if path.len() == 2 && crate::program::prim_assoc_const(t, second).is_some() => self.known(t),
                            // (`f32::consts::PI`: the float)
                            None if path.len() == 3 && matches!(first, "f32" | "f64") && second == "consts" => {
                                self.known(if first == "f32" { Ty::F32 } else { Ty::F64 })
                            }
                            // (a float's constants: `x == f32::NAN` makes `let x = 42.0;` an f32. std's only: a trait's
                            // `const TAG: f64` for f32 is read as declared)
                            None if path.len() == 2
                                && matches!(first, "f32" | "f64")
                                && matches!(
                                    second,
                                    "NAN" | "INFINITY" | "NEG_INFINITY" | "EPSILON" | "MIN" | "MAX" | "MIN_POSITIVE" | "RADIX" | "MANTISSA_DIGITS"
                                        | "DIGITS" | "MIN_EXP" | "MAX_EXP" | "MIN_10_EXP" | "MAX_10_EXP"
                                ) =>
                            {
                                let f = if first == "f32" { Ty::F32 } else { Ty::F64 };
                                self.known(match second {
                                    "RADIX" | "MANTISSA_DIGITS" | "DIGITS" => Ty::U32,
                                    "MIN_EXP" | "MAX_EXP" | "MIN_10_EXP" | "MAX_10_EXP" => Ty::I32,
                                    _ => f,
                                })
                            }
                            _ => {
                                // `StateID::ZERO` and other associated constants with known types.
                                if let Some(ty) = self.assoc_const_ty(&tail) {
                                    return self.known(ty);
                                }
                                // (a generic type's, its arguments written: `Uint::<2>::ZERO` / `Uint::<HALF>::ZERO` of
                                // `impl<const LIMBS: usize> Uint<LIMBS> { const ZERO: Self = .. }` is that instance's, so
                                // `l0.add(&z0.0)` with `let z0 = widening_mul(..)` learns the call's const arguments from it
                                // (crypto-bigint's karatsuba); or an alias of such an instance, `Pt::GENERATOR` of
                                // `type Pt = Point<P256>;`, as the left side of `Pt::GENERATOR * k` (p256))
                                if let [.., owner, member] = path
                                    && let instance = owner.args.is_empty().then(|| self.prog.concrete_alias_instance(&owner.name, self.edition)).flatten()
                                    && (!owner.args.is_empty() || instance.is_some())
                                    && let Some(ci) = match instance {
                                        Some(Ty::Struct(sid)) => {
                                            let base = &self.prog.structs[self.prog.base_of(sid) as usize].name;
                                            self.assoc_const_index(&[base, &member.name])
                                        }
                                        _ => self.assoc_const_index(&tail),
                                    }
                                    && let Some(decl) = self.prog.const_generics.get(&ci)
                                    && let Some(written) = instance.or_else(|| self.prog.path_self(p, self.env))
                                {
                                    let mut sol = vec![None; decl.params.len()];
                                    if let Some(value_ty) = decl.value_ty
                                        && self.prog.match_ty_exact(decl.self_ty, written, &mut sol)
                                        && sol.iter().all(Option::is_some)
                                    {
                                        let ty = self.prog.partial_subst(value_ty, &sol);
                                        return self.known(ty);
                                    }
                                }
                                // (and its arguments not written, of a constant of the type itself: `Uint::MAX` of
                                // `const MAX: Self`, an instance whose arguments a later use decides, so a method called
                                // on it is the type's (crypto-bigint's `mf.bitand(&Uint::MAX.shr_vartime(n))`))
                                if let [.., owner, _] = path
                                    && owner.args.is_empty()
                                    && let Some(ci) = self.assoc_const_index(&tail)
                                    && let Some(decl) = self.prog.const_generics.get(&ci)
                                    && decl.value_ty == Some(decl.self_ty)
                                    && let Ty::Struct(sid) = decl.self_ty
                                    && let Some(&base) = self.prog.struct_index.get(&owner.name)
                                    && self.prog.base_of(sid) == base
                                {
                                    let n = self.prog.structs[base as usize].generics.len();
                                    let vars = (0..n).map(|_| self.var()).collect();
                                    return self.adt(base, vars);
                                }
                                // Read a qualified unit constructor's written arguments before method lookup.
                                if !p.segs.last().unwrap().args.is_empty()
                                    && let Some(sid) = self.struct_by_turbofish(p)
                                    && !self.prog.structs[sid as usize].is_enum
                                    && self.prog.structs[sid as usize].fields.is_empty()
                                    && self.fn_by(p).is_none()
                                    && let Some(ty) = self.variant_turbofish(p, sid)
                                {
                                    return self.known(ty);
                                }
                                // (`std::marker::PhantomData` / `m::S`: a unit struct through a module path)
                                match self.prog.struct_index.get(crate::types::std_unit_name(&tail)).copied() {
                                    Some(sid)
                                        if !self.prog.structs[sid as usize].is_enum
                                            && self.prog.structs[sid as usize].fields.is_empty()
                                            && p.segs.iter().all(|s| s.args.is_empty()) =>
                                    {
                                        self.adt_ctor(sid, None, vec![])
                                    }
                                    // (`map(PathBuf::as_path)`, `it.map(TokenStream::unwrap_stable)`: a fn through its
                                    // type's or module's path, as a one-segment path's, so that a bound `F: FnMut(T) -> B`
                                    // learns B from it (proc-macro2's Extend<TokenStream>, which quote calls))
                                    _ => self.fn_path_value(p),
                                }
                            }
                        }
                    }
                }
            }
            Expr::Match(x, arms) => {
                let expected = self.aggregate_var(e);
                let mark = self.lets.len();
                let sv = self.expr(x);
                let root = self.find(sv);
                if self.shape[root as usize].is_none() && let Some(ty) = self.match_into_type(x, arms, mark) {
                    let known = self.known(ty);
                    self.unify(sv, known);
                }
                let mut r = self.var();
                let mut shared = Some(Ty::Never);
                let mut coerced = false;
                let mut array_lengths_agree = true;
                let written = self.gen_ty(x, 0).filter(|&ty| self.prog.has_param(ty));
                for arm in arms {
                    self.scopes.push(vec![]);
                    self.pat(&arm.pat, sv, None);
                    if let Some(written) = written {
                        self.written_pattern_bindings(&arm.pat, written, 0);
                    }
                    if let Some(g) = &arm.guard {
                        self.expr(g);
                    }
                    let next = self.expr_expected_var(&arm.body, expected);
                    if let Some(prev) = shared {
                        shared = self.resolve(next).and_then(|ty| match (prev, ty) {
                            (prev, Ty::Never) => Some(prev),
                            (Ty::Never, ty @ Ty::Ref(..)) => Some(ty),
                            (prev, ty) if prev == ty => Some(prev),
                            (prev, ty) if shared_ref_coerces(ty, prev) => {
                                coerced = true;
                                Some(prev)
                            }
                            (prev, ty) if shared_ref_coerces(prev, ty) => {
                                coerced = true;
                                Some(ty)
                            }
                            // (a `&String` / `&Arc<str>` / `&Box<str>` / `&Vec<T>` arm beside a `&str` / `&[T]` one, in
                            // either order: the unsized target, by deref coercion (rustc's CoerceMany), `match &opt {
                            // Some(s) => s, None => "none" }` with `opt: Option<Arc<str>>` (cc))
                            (prev, ty) if deref_unsized_coerces(self.prog, prev, ty) => {
                                coerced = true;
                                Some(ty)
                            }
                            (prev, ty) if deref_unsized_coerces(self.prog, ty, prev) => {
                                coerced = true;
                                Some(prev)
                            }
                            _ => None,
                        });
                    }
                    if let Some(result) = self.branch_slice_meet(r, next, &mut array_lengths_agree).or_else(|| self.boxed_trait_arm(r, next)) {
                        r = result;
                    } else {
                        self.unify(r, next);
                    }
                    self.scopes.pop();
                }
                // The match's common reference is independent of arm order.
                if coerced && let Some(ty) = shared {
                    return self.known(ty);
                }
                r
            }
            Expr::Let(p, x) => {
                let sv = self.expr(x);
                let start = self.scopes.last().map_or(0, Vec::len);
                // (`while let Some(a) = i.next()` of `i: I` with `I: Iterator`: a is an `I::Item`, whose bounds choose
                // `a.clone()`; found before the pattern binds, which may shadow i)
                let item = if self.gen_root.is_some() && self.clo_depth == 0 { self.let_iterator_item(p, x) } else { None };
                self.pat(p, sv, None);
                if let Some(item) = item {
                    self.written_let_items(p, item, start);
                }
                self.known(Ty::Bool)
            }
            Expr::Path(None, p) if ident(p).is_some_and(|id| self.lookup(id).is_none() && self.prog.const_index.contains_key(id)) => {
                let ci = self.prog.const_index[ident(p).unwrap()];
                let t = self.prog.consts[ci as usize].ty;
                self.known(t)
            }
            // (a trait's associated constant through a qualified path, `<() as Foo<'static>>::C`, as a value or a
            // pattern: the type its impls give it, when they all give one with no parameters)
            Expr::Path(Some(_), p) if let Some(t) = self.qualified_const_ty(p) => self.known(t),
            Expr::Path(Some(q), p) if !self.env.params.is_empty() && let Some(v) = self.bound_fn_value(Some(q), p) => v,
            Expr::Path(Some(q), p) if let Some(v) = self.qualified_fn_value(q, p) => v,
            Expr::Path(None, p) => match ident(p).and_then(|id| self.lookup(id)) {
                Some(v) => v,
                None if let Some(id) = ident(p) && crate::program::const_generic_value(self.env, id).is_some() => {
                    let ty = self.body_root().and_then(|root| self.prog.const_generic_type(root, id));
                    self.known(ty.unwrap_or(Ty::Usize))
                }
                // (a unit struct as a value: `T`, or with its arguments written, `Uwu::<N>`: that instance)
                None if self.struct_by(p).or_else(|| self.struct_by_turbofish(p)).is_some_and(|sid| {
                    let sd = &self.prog.structs[sid as usize];
                    !sd.is_enum && sd.fields.is_empty() && self.fn_by(p).is_none()
                }) =>
                {
                    let plain = self.struct_by(p);
                    let sid = plain.or_else(|| self.struct_by_turbofish(p)).unwrap();
                    match plain.is_none().then(|| self.variant_turbofish(p, sid)).flatten() {
                        Some(t) => self.known(t),
                        None => self.adt_ctor(sid, None, vec![]),
                    }
                }
                None => {
                    let value = self.fn_path_value(p);
                    if self.opaque_tail.is_some_and(|(site, _)| std::ptr::eq(site, e))
                        && let Some((_, _, hint)) = self.opaque_closure_bound(e)
                    {
                        self.hint_opaque_fn_item(value, hint);
                    }
                    value
                }
            },
            Expr::Unary(op, x, span) => {
                let v = self.expr(x);
                if op == "*" {
                    if self.open_default(v).is_some() {
                        self.ambiguity.get_or_insert_with(|| (span.start, "type annotations needed (E0282)".into()));
                    }
                    let target = self.deref_var(v);
                    if self.prog.track_path_values {
                        if let Some(path) = self.path_values.get(&v).copied() {
                            let root = self.find(v);
                            let nested = if path == PathNesting::PATH || matches!(self.shape[root as usize], Some(Shape::Ref(..))) {
                                Some(path)
                            } else {
                                path.unwrap(PathWrapper::Pointer)
                            };
                            if let Some(path) = nested {
                                self.path_values.insert(target, path);
                            }
                        } else if self.is_std_path_buf(v) {
                            self.path_values.insert(target, PathNesting::PATH);
                        }
                    }
                    self.propagate_os_text(v, target);
                    target
                } else if op == "await" {
                    let output = self.await_output(v, 0);
                    if output != v && (self.no_record == 0 || self.pos_record > 0)
                        && matches!(crate::program::strip_parens(x), Expr::Call(..) | Expr::MethodCall(..))
                    {
                        self.future_operands.push((x.as_ref() as *const Expr as usize, v));
                    }
                    output
                } else {
                    if !self.sums.is_empty() && matches!(op.as_str(), "-" | "!") && self.unary_sum.is_none() && self.open_sum(v) {
                        self.unary_sum(v, x);
                    }
                    // (`-&p` of `impl Neg for &FieldElement51`, `-s` of `impl Neg for S`: the impl's Output, as for a binary
                    // operator's, not the operand's type (curve25519-dalek's `&(-&constants::EDWARDS_D) * &u1.square()`))
                    let m = if op == "-" { "neg" } else { "not" };
                    if self.rigid_calls.is_some() && let Some(output) = self.rigid_operator(if op == "-" { "neg" } else { "!" }, v) {
                        return output;
                    }
                    let found = match self.resolve(v) {
                        Some(Ty::Struct(sid)) => self.prog.std_method(sid, m),
                        Some(Ty::Ref(_, Ty::Struct(sid))) => self.prog.method(*sid, &format!("__ref_{m}")),
                        _ => None,
                    };
                    let of_trait = |id: u32| {
                        let tr = if m == "neg" { "Neg" } else { "Not" };
                        self.prog.sigs[id as usize].impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next() == Some(tr))
                    };
                    if let Some(id) = found.filter(|&id| of_trait(id)) {
                        return self.apply_recv(Some(id), vec![], v);
                    }
                    // `-&x` / `!&b`: 数値・bool への参照は中身の型 (impl Neg for &i32)
                    let r = self.find(v);
                    match self.shape[r as usize] {
                        Some(Shape::Ref(_, i)) => {
                            let ri = self.find(i);
                            match self.shape[ri as usize] {
                                Some(Shape::Known(t)) if t.is_int() || t.is_float() || t == Ty::Bool => i,
                                _ => v,
                            }
                        }
                        Some(Shape::Known(Ty::Ref(_, t))) if t.is_int() || t.is_float() || *t == Ty::Bool => self.with(Shape::Known(*t)),
                        _ => v,
                    }
                }
            }
            Expr::Ref(m, x) => {
                let v = self.expr(x);
                let reference = self.with(Shape::Ref(*m, v));
                if let Some(&path) = self.path_values.get(&v) {
                    self.path_values.insert(reference, path);
                }
                self.propagate_os_text(v, reference);
                reference
            }
            Expr::RawRef(m, x) => {
                let v = self.expr(x);
                self.with(Shape::Ptr(*m, v))
            }
            Expr::Field(b, name, _) => {
                let b = self.expr(b);
                if let Some(at) = self.open_default(b) {
                    self.ambiguity.get_or_insert_with(|| (at, "type annotations needed (E0282)".into()));
                }
                let (value, path) = self.field(b, name);
                if let Some(path) = path {
                    self.path_values.insert(value, path);
                }
                value
            }
            Expr::Struct(p, fs, base) => {
                let variant = self.variant_by(p);
                let prog = self.prog;
                let direct = variant.is_none().then(|| {
                    self.struct_by(p).or_else(|| self.struct_by_turbofish(p)).or_else(|| match p.segs.as_slice() {
                        [seg] if seg.args.is_empty() => prog.alias_struct(&seg.name),
                        _ => None,
                    })
                }).flatten();
                let expected = self.aggregate_var(e);
                let v = if let Some((sid, vi)) = variant.map(|(s, v)| (s, Some(v))).or_else(|| direct.map(|s| (s, None))) {
                    let fields = self.constructor_fields(p, sid, vi, expected);
                    // (a closure of a parameter the struct bounds by its signature: its body once the fields after it
                    // have told the arguments, `Guard { f: |&len, s| .., data: 0, value: v }`)
                    let bounds = if vi.is_none() && fs.iter().any(|(_, x)| matches!(crate::program::strip_parens(x), Expr::Closure(..))) {
                        prog.adt_signature_bounds.get(&prog.base_of(sid))
                    } else {
                        None
                    };
                    let mark = self.pending.len();
                    self.defer += u32::from(bounds.is_some());
                    let args = fs.iter().map(|(name, expr)| {
                        let param = fields.iter().find(|(field, _)| field == name).map(|f| f.1);
                        (name.clone(), self.expr_for_param(expr, param))
                    }).collect();
                    let v = self.adt_ctor(sid, vi, args);
                    if let Some(bounds) = bounds {
                        self.unify_adt_closure_bounds(v, bounds);
                        self.defer -= 1;
                        if self.defer == 0 {
                            self.finish_closures(mark);
                        }
                    }
                    if vi.is_none() && let Some(t) = self.variant_turbofish(p, sid) {
                        self.unify_written(v, t);
                    }
                    v
                } else if let Some(Ok((sid, arity))) = prog.generic_record_alias(p, self.env, self.edition).or_else(|| {
                    // A concrete alias such as Matcher = MatchSet<Field> fixes
                    // the field types even when its initializer is a local.
                    let [name] = p.segs.as_slice() else { return None };
                    if !name.args.is_empty() || self.env.params.iter().any(|(n, _)| *n == name.name) {
                        return None;
                    }
                    let Ty::Struct(sid) = prog.concrete_alias_instance(&name.name, self.edition)? else { return None };
                    (!prog.structs[sid as usize].is_enum).then_some(Ok((sid, 0)))
                }) {
                    // One variable per alias parameter preserves equality between repeated arguments such as Pair<T, T>.
                    let mut params = vec![None; arity];
                    let v = self.known_g(Ty::Struct(sid), &mut params);
                    if let Some(expected) = expected {
                        self.unify(v, expected);
                    }
                    let fields = self.pat_fields(v, sid, None);
                    for (name, expr) in fs {
                        let param = fields.iter().find(|(field, _)| field == name).map(|f| f.1);
                        self.expr_for_param(expr, param);
                    }
                    v
                } else {
                    for (_, expr) in fs {
                        self.expr(expr);
                    }
                    self.var()
                };
                // (`S { a, ..base }`: the base is the struct's type, `..input.parse()?` of `fn parse<T: Parse>` a
                // TypeParam (syn's generics.rs))
                if let Some(b) = base {
                    let bv = self.expr(b);
                    self.unify(bv, v);
                }
                // A marker-only record can leave its type parameter open,
                // just like the corresponding tuple struct. Let uses of
                // the record constrain it before diagnosing the marker.
                if self.user && self.no_record == 0 && base.is_none()
                    && direct.is_some_and(|sid| !prog.structs[sid as usize].generics.is_empty())
                    && let [(_, Expr::Path(None, field))] = fs.as_slice()
                    && field.segs.last().is_some_and(|s| s.name == "PhantomData" && s.args.is_empty())
                {
                    self.marker_records.push((v, field.pos));
                }
                v
            }
            Expr::Binary(op, l, r, sp) if self.prog.track_path_values && matches!(op.as_str(), "==" | "!=" | "<" | ">" | "<=" | ">=") => {
                let left = self.expr(l);
                let right = self.expr(r);
                if (self.is_path(left) || self.path_value(l)) && (self.is_path(right) || self.path_value(r))
                    && (self.no_record == 0 || self.pos_record > 0)
                {
                    self.path_ops.push((sp.at, expr_hash(e)));
                }
                self.binary_vars(op, left, right)
            }
            Expr::Binary(op, l, r, _) => self.binary(op, l, r),
            // (構文木の AssignOp の演算子は `=` を除いたもの: `+=` は "+")
            Expr::AssignOp(op, l, r, _) => self.binary(&format!("{op}="), l, r),
            Expr::Assign(l, r, _) => {
                let l = self.expr(l);
                let expected = if self.ordered_arguments { self.resolve(l) } else { None };
                let r = self.expr_expected(r, expected);
                // Preserve distinct parameter types until impl selection.
                // Assignment permits coercion, so it cannot identify them.
                if !self.pending_trait_calls.is_empty() && self.resolve(l).is_none() && self.resolve(r).is_none()
                    && self.pending_trait_calls.iter().any(|(_, args)| args[1..].contains(&l) && args[1..].contains(&r))
                {
                    self.pending_assignments.push((l, r));
                } else {
                    self.unify_assigned(l, r);
                }
                self.known(Ty::Unit)
            }
            Expr::If(c, t, els) => {
                let expected = self.aggregate_var(e);
                self.scopes.push(vec![]);
                let condition = self.expr(c);
                let boolean = self.known(Ty::Bool);
                self.unify(condition, boolean);
                let t = self.block_expected(t, expected);
                self.scopes.pop();
                match els {
                    Some(x) => {
                        let x = self.expr_expected_var(x, expected);
                        // (a branch of a reference to a std owner beside one of its `&str` / `&[T]`, in either order:
                        // the unsized target, as for a match's arms)
                        if let Some(meet) = self.branch_slice_meet(t, x, &mut true).or_else(|| self.deref_unsized_meet(t, x)) {
                            return meet;
                        }
                        self.unify(t, x);
                        t
                    }
                    None => {
                        // (the block's value of an `if` without `else` is `()`, where nothing else gives it: `if CAP >
                        // MAX { [/*too large*/][CAP] }` (arrayvec's assert_capacity_limit_const!), whose empty array's
                        // element is then `()`)
                        let root = self.find(t);
                        if self.shape[root as usize].is_none() && !self.int_lit[root as usize] && !self.float_lit[root as usize] {
                            let unit = self.known(Ty::Unit);
                            self.unify(t, unit);
                        }
                        self.known(Ty::Unit)
                    }
                }
            }
            Expr::While(_, c, b) => {
                self.scopes.push(vec![]);
                let condition = self.expr(c);
                let boolean = self.known(Ty::Bool);
                self.unify(condition, boolean);
                self.block(b);
                self.scopes.pop();
                self.known(Ty::Unit)
            }
            Expr::Loop(_, b) => {
                self.block(b);
                self.known(Ty::Unit)
            }
            Expr::Return(x, _) => {
                if let Some(x) = x {
                    let expected = if self.ordered_arguments || self.opaque_method_syntax(x) {
                        let ret = self.ret;
                        self.resolve(ret)
                    } else {
                        None
                    };
                    let v = self.expr_expected(x, expected);
                    let ret = self.ret;
                    self.unify(v, ret);
                } else if self.clo_depth != 0 {
                    // A bare return determines the closure's result even
                    // inside a loop whose tail expression diverges.
                    let unit = self.known(Ty::Unit);
                    let ret = self.ret;
                    self.unify(unit, ret);
                }
                self.known(Ty::Never)
            }
            Expr::Break(label, x, _) => {
                let fi = self.brk.iter().rposition(|f| match label {
                    Some(n) => f.0.as_deref() == Some(n.as_str()),
                    None => !f.2,
                });
                let hint = fi.filter(|_| self.ordered_arguments).map(|i| self.brk[i].1);
                let v = x.as_ref().map(|x| self.expr_expected_var(x, hint));
                if let Some(fi) = fi {
                    self.brk[fi].3 = true;
                    let rv = self.brk[fi].1;
                    let v = v.unwrap_or_else(|| self.known(Ty::Unit));
                    // A slice exit can receive arrays of different lengths.
                    // Their elements still share the same inference variable.
                    let mut agree = true;
                    if let Some(slice) = self.branch_slice_meet(rv, v, &mut agree) {
                        self.brk[fi].1 = slice;
                    } else {
                        self.unify(rv, v);
                    }
                }
                self.known(Ty::Never)
            }
            Expr::Continue(..) => self.known(Ty::Never),
            Expr::Call(f, args) => {
                let result = self.call(f, args, self.aggregate_var(e));
                if !self.env.params.is_empty() && self.user && !args.is_empty()
                    && let Some(owner) = self.bound_self_return(f, args.len())
                {
                    return self.known(owner);
                }
                if self.prog.track_path_values && self.path_value(e) {
                    self.path_values.insert(result, PathNesting::PATH);
                }
                if self.prog.track_os_text() {
                    self.record_text_constructor(f, result);
                }
                result
            },
            Expr::Closure(..) => self.closure(e),
            Expr::MethodCall(recv, name, tf, args, sp) => {
                // (a value of `T::Assoc`, a `for`'s binding or a closure's parameter of a type parameter's type, whose
                // bound's method the instance's type has a namesake of)
                if self.user && self.named_trait.is_none() && !self.env.params.is_empty() && self.prog.bound_call_of(name, &self.env.params, self.body_root()) {
                    if self.rigid_calls.is_some() {
                        let receiver = self.expr(recv);
                        self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                        if let Some(calls) = &mut self.rigid_calls {
                            calls.push((sp.at, expr_hash(e), name.clone(), receiver));
                        }
                        // (beside std's of the name, whose call the lookup below would take: `x.clone()` of `T: Clone + Make`)
                        if let Some(result) = self.rigid_trait_call(receiver, name, tf, args) {
                            self.pre_recv = None;
                            return result;
                        }
                    } else if let Some(call) = self.bound_call(sp.at, e)
                        // (a trait with arguments, of a parameter the receiver's written type names: its bound's
                        // arguments choose the impl, below, but where an impl for a reference may be the one)
                        // (nor of a trait of one impl, which leaves them open)
                        && (call.bound.is_none() || self.prog.has_reference_method(name)
                            || self.prog.impl_targs.get(&call.tr).is_none_or(|impls| impls.len() == 1)
                            || !matches!(self.gen_ty(recv, 0).map(Self::strip_refs_ty), Some(Ty::Param(_))))
                    {
                        if !self.prog.user_traits.contains(&call.tr) {
                            if self.std_bound_beside_namesake(recv, name, &call) {
                                self.named_trait = Some((name.clone(), call.tr));
                            }
                        } else {
                            if let Some(result) = self.bound_trait_call(recv, name, tf, args, &call) {
                                return result;
                            }
                            self.named_trait = Some((name.clone(), call.tr));
                        }
                    }
                }
                // These integer inherent methods need the receiver's type before their arguments
                // or result can be used. A trait method may instead select a concrete integer impl.
                // (and the other methods integers or floats have only as inherent ones, `5.abs()`, `x.pow(2)` of `let x =
                // 5;`, `2.0.sqrt()`, a float's `max`: rustc's probe finds none for `{integer}` / `{float}`, E0689. Not
                // `1.max(2)`, Ord's)
                if self.user && sp.at.line != 0 && self.ambiguous_numeric.is_none() && self.named_trait.is_none()
                    && (int_inherent_only(name) || float_inherent_only(name))
                {
                    let r = self.expr(recv);
                    let rv = self.deref_expr(r);
                    let v = self.find(rv) as usize;
                    let integer = self.shape[v].is_none() && self.int_lit[v] && int_inherent_only(name);
                    // (`y.ilog()` of rav1e's `trait ILog` beside std's `ilog(base)`: the probe of an `{integer}` finds no
                    // method of its own, so the trait's is meant, whatever type a later use gives y)
                    if integer && tf.is_empty() && self.find(r) as usize == v
                        && let Some((tr, by_ref)) = self.prog.integer_extension_trait(name)
                    {
                        self.open_integer_calls.push(e as *const Expr as usize);
                        let call = trait_path_call(tr, name, recv, args, by_ref, *sp);
                        let ki = self.keep.len();
                        self.keep.push(vec![call]);
                        let call: *const Expr = &self.keep[ki][0];
                        // SAFETY: the kept expressions stay in place to the end of the inference
                        let call = unsafe { &*call };
                        if let Expr::Call(_, operands) = call
                            && let Some(Expr::Paren(receiver) | Expr::Ref(_, receiver)) = operands.first()
                        {
                            self.pre_recv = Some((receiver.as_ref() as *const Expr as usize, r));
                        }
                        self.pos_record += 1;
                        let result = self.expr(call);
                        self.pos_record -= 1;
                        return result;
                    }
                    if integer && !self.integer_trait_method(name) {
                        self.ambiguous_numeric = Some((sp.at, format!("can't call method `{name}` on ambiguous numeric type `{{integer}}` (E0689)")));
                    } else if self.shape[v].is_none() && self.float_lit[v] && float_inherent_only(name) && !self.float_trait_method(name) {
                        self.ambiguous_numeric = Some((sp.at, format!("can't call method `{name}` on ambiguous numeric type `{{float}}` (E0689)")));
                    }
                    self.pre_recv = Some((recv.as_ref() as *const Expr as usize, r));
                }
                // (Read's `take` of a reader, `file.take(5)` / `r.by_ref().take(5)`: the prelude's __IoTake of it, as the
                // call's type check makes it (p2_call), so a buffer the Take reads into is typed through it)
                // (a receiver of a type parameter (under references) reads by its written bounds, which implements
                // does not ask, and is not evaluated here when they name no Read, as method_call's of_param: quinn's
                // `r.take(len)` of an `r: &mut R` with `R: Buf` is Buf's, whose Self is `&mut R`)
                let param_reads = (name == "take").then(|| {
                    let mut g = self.gen_ty(recv, 0);
                    while let Some(Ty::Ref(_, inner)) = g {
                        g = Some(*inner);
                    }
                    match g {
                        Some(Ty::Param(k)) => Some(self.gen_root.and_then(|root| self.prog.sigs.get(root as usize)?.generics.get(k as usize)).is_some_and(|(_, bounds)| {
                            bounds.iter().any(|b| matches!(b.split('<').next().unwrap_or(b).trim().rsplit("::").next(), Some("Read" | "BufRead")))
                        })),
                        _ => None,
                    }
                }).flatten();
                if name == "take" && tf.is_empty() && self.named_trait.is_none() && param_reads != Some(false)
                    && let [limit] = args.as_slice()
                    && self.prog.index.contains_key("__exr_read_take")
                    && let Some(&base) = self.prog.struct_index.get("__IoTake")
                {
                    let receiver = self.expr(recv);
                    let reader = param_reads.unwrap_or(false) || self.resolve(receiver).is_some_and(|t| {
                        let prog = self.prog;
                        let mut own = t;
                        while let Ty::Ref(_, inner) = own {
                            own = *inner;
                        }
                        // (a `&mut R` reads when R does: implements takes std's `impl<R: Read> Read for &mut R` to hold
                        // of any R, and bytes' `Buf::take(self, usize)` of a `&mut BufList<T>` is no Read's)
                        let mut reader = t;
                        while let Ty::Ref(true, inner) = reader {
                            reader = *inner;
                        }
                        prog.implements(reader, "Read") && !prog.implements(t, "Iterator")
                            && !matches!(own, Ty::Struct(sid) if prog.self_method(sid, "take").is_some())
                    });
                    if reader {
                        let l = self.expr(limit);
                        let u = self.known(Ty::U64);
                        self.unify(l, u);
                        return self.adt(base, vec![receiver]);
                    }
                    self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                }
                // A shared OsStr extension can have the same name as an
                // inherent method of str, the type used for its storage.
                if !self.prog.os_str_receivers.is_empty() && self.named_trait.is_none()
                    && Program::std_inherent(Ty::Str, name)
                    && !self.prog.user_trait_methods(name).is_empty()
                {
                    let receiver = self.expr(recv);
                    self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                    if self.os_texts.as_ref().is_some_and(|hints| hints.values.contains_key(&receiver))
                    {
                        let selected = self.prog.os_str_extension(name);
                        if selected != Ok(None) && (self.no_record == 0 || self.pos_record > 0)
                            && let Some(hints) = self.os_texts.as_deref_mut()
                        {
                            hints.calls.push((sp.at, expr_hash(e)));
                        }
                        if let Ok(Some(id)) = selected && let Some(tr) = &self.prog.sigs[id as usize].impl_trait {
                            self.named_trait = Some((name.clone(), tr.clone()));
                            let result = self.method_call(recv, name, tf, args, sp.at);
                            self.record_os_text_result(id, result);
                            return result;
                        }
                    }
                }
                if let Some(push) = self.prog.os_string_push && self.named_trait.is_none() {
                    use crate::program::OsText;
                    if name == "push" && let [argument] = args.as_slice() {
                        let receiver = self.expr(recv);
                        let record = self.no_record == 0 || self.pos_record > 0;
                        if let Some(hints) = self.os_texts.as_deref_mut()
                            && hints.values.get(&receiver) == Some(&OsText::Owned)
                        {
                            if record {
                                hints.calls.push((sp.at, expr_hash(e)));
                            }
                            let value = self.expr(argument);
                            return self.apply_helper(push, tf, vec![value]);
                        }
                        self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                    }
                }
                if self.prog.track_os_text() && self.named_trait.is_none() && tf.is_empty() && args.is_empty() {
                    if name == "into_vec" && let Some(id) = self.prog.os_string_into_vec
                        && self.clo_root.is_some_and(|(root, _, _)| self.prog.os_string_ext_at(root, sp.at))
                    {
                        let receiver = self.expr(recv);
                        let record = self.no_record == 0 || self.pos_record > 0;
                        if let Some(hints) = self.os_texts.as_deref_mut()
                            && hints.values.get(&receiver) == Some(&crate::program::OsText::Owned)
                        {
                            if record {
                                hints.calls.push((sp.at, expr_hash(e)));
                            }
                            let ret = self.prog.sigs[id as usize].ret;
                            return self.known(ret);
                        }
                        self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                    }
                    if matches!(name.as_str(), "to_owned" | "clone") {
                        use crate::program::OsText;
                        let receiver = self.expr(recv);
                        self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                        if self.os_texts.as_deref().and_then(|hints| hints.values.get(&receiver))
                            .is_some_and(|kind| name == "to_owned" || *kind == OsText::Owned)
                        {
                            let result = self.method_call(recv, name, tf, args, sp.at);
                            self.set_os_text(result, OsText::Owned);
                            return result;
                        }
                    }
                }
                // (`p.parent().unwrap()`, `.expect(..)`: the path an Option or a Result of one holds, as `?` gives it, so
                // that its `to_owned()` is a PathBuf (clang-sys's `path.parent().unwrap().to_owned()`))
                if self.prog.track_path_values && matches!(name.as_str(), "unwrap" | "expect") && tf.is_empty()
                    && self.named_trait.is_none()
                {
                    let receiver = self.expr(recv);
                    self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                    let result = self.method_call(recv, name, tf, args, sp.at);
                    if let Some(path) = self.path_values.get(&receiver)
                        .and_then(|path| path.unwrap(PathWrapper::Option).or_else(|| path.unwrap(PathWrapper::Result)))
                    {
                        self.path_values.insert(result, path);
                    }
                    return result;
                }
                if self.prog.track_path_values && matches!(name.as_str(), "sort" | "sort_unstable")
                    && args.is_empty() && tf.is_empty() && self.named_trait.is_none()
                    && (self.no_record == 0 || self.pos_record > 0) && self.path_slice_value(recv)
                {
                    self.path_ops.push((sp.at, expr_hash(e)));
                }
                if self.prog.track_path_values && matches!(name.as_str(), "starts_with" | "ends_with")
                    && args.len() == 1 && self.named_trait.is_none()
                {
                    let receiver = self.expr(recv);
                    if self.is_path(receiver) || self.path_value(recv) {
                        if self.no_record == 0 || self.pos_record > 0 {
                            self.path_ops.push((sp.at, expr_hash(e)));
                        }
                        let _ = self.expr(&args[0]);
                        return self.known(Ty::Bool);
                    }
                    self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                }
                if let Some(id) = self.prog.path_to_owned
                    && name == "to_owned" && tf.is_empty() && args.is_empty()
                {
                    let path = self.path_value(recv);
                    let mut source = crate::program::strip_parens(recv);
                    while let Expr::Ref(_, inner) = source {
                        source = crate::program::strip_parens(inner);
                    }
                    let dereferenced = matches!(source, Expr::Unary(op, _, _) if op == "*");
                    if path || dereferenced || matches!(source, Expr::Field(..) | Expr::Try(..))
                        || matches!(source, Expr::MethodCall(_, name, _, _, _) if matches!(name.as_str(), "as_ref" | "unwrap" | "expect"))
                        || !self.prog.path_returns.is_empty() || !self.path_values.is_empty()
                    {
                        let receiver = self.expr(recv);
                        if path || self.is_path(receiver) {
                            let result = self.apply_helper(id, tf, Vec::new());
                            if self.no_record == 0 || self.pos_record > 0 {
                                self.path_to_owned_calls.push(expr_hash(e));
                            }
                            return result;
                        }
                        self.pre_recv = Some((recv.as_ref() as *const Expr as usize, receiver));
                    }
                }
                if !(matches!(name.as_str(), "sum" | "product") && tf.is_empty() && args.is_empty() && self.user && sp.at.line != 0) {
                    return self.method_call(recv, name, tf, args, sp.at);
                }
                // (this call's S, kept apart from the items by sum_of_numbers: E0283 here where nothing gives it.
                // The last inference of the call, as for the types recorded)
                let mark = self.sums.len();
                let result = self.method_call(recv, name, tf, args, sp.at);
                let last = self.sums.len().wrapping_sub(1);
                if self.sums.len() > mark && self.sums[last].2.is_none() && (self.no_record == 0 || self.pos_record > 0)
                    && { let s = self.sums[last].0; self.find(s) == self.find(result) }
                {
                    let at = (sp.at, if name == "sum" { "sum" } else { "product" });
                    for entry in &mut self.sums[..last] {
                        if entry.2.is_some_and(|(p, _)| p == sp.at) {
                            entry.2 = None;
                        }
                    }
                    self.sums[last].2 = Some(at);
                }
                result
            }
            Expr::Cast(x, t) => {
                let xv = self.expr(x);
                // The target of a cast gives no type information to a
                // binary operator on an unresolved sum or product.
                if !self.sum_ops.is_empty() && let Expr::Binary(_, _, _, sp) = crate::program::strip_parens(x)
                    && let Some((_, left, right, _)) = self.sum_ops.iter().rev().find(|(_, _, _, result)| *result == xv)
                {
                    let (left, right) = (*left, *right);
                    if let Some(operand) = [left, right].into_iter().find(|&v| self.open_sum(v)) {
                        let root = self.find(operand);
                        if let Some(i) = (0..self.sums.len()).find(|&i| {
                            let v = self.sums[i].0;
                            self.find(v) == root
                        }) {
                            let entry = &mut self.sums[i].2;
                            *entry = entry.map(|(_, m)| (sp.start, if m.starts_with("sum") { "sum as" } else { "product as" }));
                        }
                    }
                }
                // (a sum cast with `as`: the cast needs its type there, rustc's E0282 where nothing gave it)
                if let Expr::MethodCall(_, m, _, _, sp) = crate::program::strip_parens(x)
                    && matches!(m.as_str(), "sum" | "product")
                    && let Some(entry) = self.sums.iter_mut().rev().find(|e| e.2.is_some_and(|(p, _)| p == sp.at))
                {
                    entry.2 = entry.2.map(|(p, m)| (p, if m == "sum" { "sum as" } else { "product as" }));
                }
                match self.parse_ty(t) {
                    Some(t) => {
                        if matches!(t, Ty::Struct(_)) && self.prog.has_param(t) && params_are_holes(self.prog, t) {
                            let target = self.known(t);
                            self.unify(xv, target);
                            return target;
                        }
                        // An inferred slice cast and its operand have the same element type.
                        if let Ty::Ref(mutable, Ty::Slice(Ty::Param(crate::program::HOLE))) = t {
                            let element = self.elem_of(xv).unwrap_or_else(|| self.var());
                            let slice = self.with(Shape::Slc(element));
                            return self.with(Shape::Ref(mutable, slice));
                        }
                        // (`r as *const _` (parking_lot_core's `ts.as_ref().map(|ts_ref| ts_ref as *const _)`, passed
                        // only to a variadic `syscall`): a pointer to what the uses say, or to the operand's pointee)
                        if let Ty::Ptr(m, Ty::Param(crate::program::HOLE)) = t {
                            let pv = self.var();
                            self.ptr_casts.push((pv, xv));
                            return self.with(Shape::Ptr(m, pv));
                        }
                        // (`buf as *const [_]` (socket2's `&*(buf as *const [_] as *const [u8])`): a pointer to a
                        // slice of the operand's elements, when its type says them; else of what the uses say)
                        if let Ty::Ptr(m, Ty::Slice(Ty::Param(crate::program::HOLE))) = t {
                            let ev = self.var();
                            let r = self.find(xv);
                            let elem = match self.shape[r as usize] {
                                Some(Shape::Ref(_, i) | Shape::Ptr(_, i)) => {
                                    let i = self.find(i);
                                    match self.shape[i as usize] {
                                        Some(Shape::Slc(e) | Shape::Arr(e, _)) => Some(e),
                                        Some(Shape::Known(Ty::Slice(e) | Ty::Array(e, _))) => Some(self.known(*e)),
                                        _ => None,
                                    }
                                }
                                Some(Shape::Known(Ty::Ref(_, Ty::Slice(e) | Ty::Array(e, _)) | Ty::Ptr(_, Ty::Slice(e) | Ty::Array(e, _)))) => Some(self.known(**e)),
                                _ => None,
                            };
                            if let Some(e) = elem {
                                self.unify(ev, e);
                            }
                            let sv = self.with(Shape::Slc(ev));
                            return self.with(Shape::Ptr(m, sv));
                        }
                        // (`&data as *const *const ()` with `let data = ptr::null();`: the reference coerces to the
                        // pointer, so what it refers to is the pointer's pointee, when not known yet; not for a
                        // `*const dyn Trait`, which a reference to any type implementing it unsizes to)
                        let mut xe = &**x;
                        while let Expr::Paren(i) = xe {
                            xe = i;
                        }
                        if let (Ty::Ptr(_, pt), Expr::Ref(..)) = (t, xe) {
                            if matches!(*pt, Ty::Dyn(_)) {
                                return self.known(t);
                            }
                            let r = self.find(xv);
                            if let Some(Shape::Ref(_, i)) = self.shape[r as usize] {
                                if !self.known_in_full(i, 0) && !self.prog.has_param(*pt) {
                                    let k = self.known(*pt);
                                    self.unify(i, k);
                                }
                            }
                        }
                        self.known(t)
                    }
                    None => self.var(),
                }
            }
            _ => self.var(),
        }
    }

    fn macro_expr(&mut self, p: &Path, g: &crate::parse::MacroArguments) -> u32 {
        // (std's macros by their paths too, `alloc::vec![]` / `std::vec![]` (regex-automata's determinize state))
        let name = match &p.segs[..] {
            [s] => s.name.as_str(),
            [k, s] if matches!(k.name.as_str(), "std" | "alloc" | "core") => s.name.as_str(),
            // (and a crate's re-export of std's format_args, as the code generator takes it: log's
            // `$crate::__private_api::format_args!(..)`, whose arguments are typed as format_args!'s)
            [.., s] if s.name == "format_args" => "format_args",
            _ => "",
        };
        // These macros have the same inference as a raw borrow of the place.
        let pointer_macro = match p.segs.as_slice() {
            [name] => name.name.as_str(),
            [ptr, name] if ptr.name == "ptr" => name.name.as_str(),
            [root, ptr, name] if matches!(root.name.as_str(), "core" | "std") && ptr.name == "ptr" => name.name.as_str(),
            _ => "",
        };
        if matches!(pointer_macro, "addr_of" | "addr_of_mut") {
            // (kept for the code generator too, by the invocation, so that the place's own subexpressions have their
            // types there: `addr_of_mut!(*{ let head = q.head; q.head = q.head.wrapping_offset(1); head })`
            // (unsafe-libyaml's DEQUEUE), whose pointer method a text read again would have none for)
            let k = g.as_ptr() as usize;
            if !self.margs.contains_key(&k) {
                let Some(arguments) = ast_closure::macro_args_in(g, self.mbase) else { return self.var() };
                let [place] = arguments.as_slice() else { return self.var() };
                let ki = self.keep.len();
                self.keep.push(vec![Expr::RawRef(pointer_macro == "addr_of_mut", Box::new(place.clone()))]);
                self.margs.insert(k, ki);
            }
            let Some(&ki) = self.margs.get(&k) else { return self.var() };
            let x: *const Expr = &self.keep[ki][0];
            // SAFETY: keep の要素は推論の終わりまで動かさない
            return self.expr(unsafe { &*x });
        }
        // (x86's `div` by inline assembly, num-bigint's div_wide: the Rust block that divides and assigns the two
        //  places, as the code generator lowers it; recorded by position for it. Likewise an SSE2 instruction's, asm_sse2)
        if p.segs.last().is_some_and(|s| s.name == "asm")
            && let Some(src) = ast_closure::asm_rust(g)
            && let Ok(e) = crate::parse::parse_expr_at(&src, self.mbase)
        {
            self.pos_record += 1;
            let v = self.expr_kept(e, false);
            self.pos_record -= 1;
            return v;
        }
        // (`(column!(), line!())` beside `(0, 0)`: the literals are u32s too)
        if matches!(name, "line" | "column") {
            return self.known(Ty::U32);
        }
        // (`concat!("a", "b").to_string()`: a string literal's type, for the method's receiver)
        if matches!(name, "concat" | "stringify") {
            return self.known(Ty::Ref(false, intern(Ty::Str)));
        }
        // An unset variable leaves option_env! unexpanded. Preserve
        // its payload type for patterns and chained method calls.
        if name == "option_env"
            && let Some(&option) = self.prog.struct_index.get("Option")
            && let Ok(sid) = self.prog.instantiate(option, vec![Ty::Ref(false, intern(Ty::Str))])
        {
            return self.known(Ty::Struct(sid));
        }
        if name == "format" && self.prog.struct_index.contains_key("String") {
            self.fmt_width_vars(p, g);
            let ss = self.prog.struct_index["String"];
            return self.known(Ty::Struct(ss));
        }
        // (`format_args!(..)`: the prelude's Arguments, which the code generator makes of the formatted String)
        if name == "format_args" && self.prog.index.contains_key("__exr_fmt_arguments") {
            if let Some(&a) = self.prog.struct_index.get("Arguments") {
                self.fmt_width_vars(p, g);
                return self.known(Ty::Struct(a));
            }
        }
        if name == "dbg" {
            let Some(xs) = ast_closure::macro_args_in(g, self.mbase) else { return self.var() };
            // (`dbg!(a, b)`: the tuple of them)
            if xs.len() > 1 {
                let base = self.prog.tuple_base(xs.len());
                self.pos_record += 1;
                let args: Vec<(String, u32)> = xs.into_iter().enumerate().map(|(i, x)| (i.to_string(), self.expr_kept(x, false))).collect();
                self.pos_record -= 1;
                return self.adt_ctor(base, None, args);
            }
            let Some(x) = xs.into_iter().next() else { return self.var() };
            self.pos_record += 1;
            let v = self.expr_kept(x, false);
            self.pos_record -= 1;
            return v;
        }
        // Keep both desugarings for codegen. In particular, the operand
        // of try!(s.parse()) needs the inference entry for that exact tree.
        if matches!(name, "try" | "r#try" | "ready") {
            let k = g.as_ptr() as usize;
            if !self.margs.contains_key(&k) {
                let lowered = if name == "ready" {
                    ast_closure::ready_match_in(g, self.mbase)
                } else {
                    ast_closure::macro_args_in(g, self.mbase).and_then(|xs| xs.into_iter().next()).map(|x| Expr::Try(Box::new(x)))
                };
                if let Some(m) = lowered {
                    let ki = self.keep.len();
                    self.keep.push(vec![m]);
                    self.margs.insert(k, ki);
                }
            }
            let Some(&ki) = self.margs.get(&k) else { return self.var() };
            let x: *const Expr = &self.keep[ki][0];
            self.pos_record += 1;
            // SAFETY: keep の要素は推論の終わりまで動かさない
            let v = self.expr(unsafe { &*x });
            self.pos_record -= 1;
            return v;
        }
        if name == "matches" {
            // (コード生成も同じ構文木を使う: margs に入れて、そのアドレスで型を記録する)
            let k = g.as_ptr() as usize;
            if let Some((x, pat, guard)) = ast_closure::matches_parts_in(g, self.mbase) {
                let ki = *self.margs.entry(k).or_insert_with(|| {
                    let ki = self.keep.len();
                    let mut expressions = vec![x];
                    expressions.extend(guard);
                    self.keep.push(expressions);
                    ki
                });
                let x: *const Expr = &self.keep[ki][0];
                self.pos_record += 1;
                // SAFETY: keep の要素は推論の終わりまで動かさない
                let value = self.expr(unsafe { &*x });
                self.pos_record -= 1;
                // The pattern can constrain the scrutinee, for example
                // `Some([a, b])` sets the const length of `slice.last_chunk()`.
                let (referent, borrow) = self.auto_deref(value, None);
                let referent = self.find(referent);
                if borrow.is_some() && self.shape[referent as usize].is_none() {
                    // A borrowed scrutinee may need more dereferences once its
                    // referent is known, as with `Iterator::filter` on references.
                    return self.known(Ty::Bool);
                }
                self.scopes.push(vec![]);
                self.no_record += 1;
                let position_records = std::mem::take(&mut self.pos_record);
                self.pat(&pat, value, None);
                self.pos_record = position_records;
                self.no_record -= 1;
                // The guard sees the pattern bindings. Keep its expression
                // beside the scrutinee so lowering can reuse inferred types.
                if let Some(guard) = self.keep[ki].get(1).map(|g| g as *const Expr) {
                    // SAFETY: each entry of keep owns a stable expression buffer.
                    let condition = self.expr(unsafe { &*guard });
                    let boolean = self.known(Ty::Bool);
                    self.unify(condition, boolean);
                }
                self.scopes.pop();
            }
            return self.known(Ty::Bool);
        }
        if is_fmt_macro(p) {
            let first = self.fmt_width_vars(p, g);
            let unit = matches!(macro_name(p), "print" | "println" | "eprint" | "eprintln");
            if !unit && matches!(macro_name(p), "write" | "writeln") && let Some(t) = first.and_then(|v| self.write_dest_result(v, g)) {
                return self.known(t);
            }
            return if unit { self.known(Ty::Unit) } else { self.var() };
        }
        // (`assert_eq!(6, (0..3).map(|i| x[i]).sum::<u64>())`: both sides are inferred (`i` is a usize from the index),
        // recorded by position for the code generator, which reads the arguments again)
        if matches!(name, "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne") {
            let Some(ki) = self.macro_args_kept(g) else { return self.known(Ty::Unit) };
            if self.keep[ki].len() >= 2 {
                let (a, b): (*const Expr, *const Expr) = (&self.keep[ki][0], &self.keep[ki][1]);
                self.pos_record += 1;
                // SAFETY: keep の要素は推論の終わりまで動かさない
                let va = self.expr(unsafe { &*a });
                let vb = self.expr(unsafe { &*b });
                self.pos_record -= 1;
                // (a sum's S nothing gave yet on the left, `assert_eq!(v.iter().sum(), 3)`: the expansion's `*l == *r`,
                // which does not give it (sum_operands))
                if !self.sums.is_empty() && self.open_sum(va) {
                    let out = self.known(Ty::Bool);
                    self.sum_ops.push(("==".into(), va, vb, out));
                    return self.known(Ty::Unit);
                }
                // (unified unless both sides are calls: a generic call's result (`foo(&node)` with V from an associated
                // type) would take the other call's integer default (`Some(22)`). Unless one of them is of a type known
                // in full: `assert_eq!(map.get(&k), Some(&v))` makes `let v = 46;` a usize)
                let simple = |e: &Expr| !matches!(e, Expr::Call(..) | Expr::MethodCall(..));
                // SAFETY: as above
                // (as `==` does: `&[u8]` against `[1, 2, 3]` only makes the elements one type)
                let unify = simple(unsafe { &*a }) || simple(unsafe { &*b }) || self.known_in_full(va, 0) || self.known_in_full(vb, 0);
                // (an object against a value of another type, `assert_eq!(*f, 1)` of an `f: &dyn Foo` with `trait Foo:
                // PartialEq<i32>`, as `==` takes it)
                let (fa, fb) = (self.find(va), self.find(vb));
                let dynish = |s: Option<Shape>| matches!(s, Some(Shape::Known(Ty::Dyn(_))));
                let known = |this: &Self, f: u32| this.shape[f as usize].is_some() || this.int_lit[f as usize] || this.float_lit[f as usize];
                let object = known(self, fa) && known(self, fb) && dynish(self.shape[fa as usize]) != dynish(self.shape[fb as usize]);
                if unify && !object {
                    self.seq_unify(va, vb);
                } else if object && dynish(self.shape[fa as usize]) {
                    // (a literal's variable on the other side, `assert_eq!(*a, x)` with `let x = 1`: the supertrait's
                    // right-hand side, as `==` takes it)
                    self.object_literal(va, vb, "PartialEq");
                }
            }
            self.message_args(ki, 2);
            return self.known(Ty::Unit);
        }
        // (`assert!(a == e)`: the condition constrains its locals, `let e = 5;` is the type of `a`)
        if name == "assert" || name == "debug_assert" {
            // (recorded by position for the code generator, as assert_eq!'s arguments: `debug_assert!((1..=4).contains(&n))`
            // with `n: usize` has its range's parameter solved (base64, #305))
            let Some(ki) = self.macro_args_kept(g) else { return self.known(Ty::Unit) };
            let Some(x) = self.keep[ki].first().map(|x| x as *const Expr) else { return self.known(Ty::Unit) };
            self.pos_record += 1;
            // SAFETY: keep の要素は推論の終わりまで動かさない
            let v = self.expr(unsafe { &*x });
            self.pos_record -= 1;
            let b = self.known(Ty::Bool);
            self.unify(v, b);
            self.message_args(ki, 1);
            return self.known(Ty::Unit);
        }
        if name == "vec" && self.prog.struct_index.contains_key("Vec") {
            let el = self.var();
            let key = g.as_ptr() as usize;
            if !self.margs.contains_key(&key) {
                if let Some(body) = ast_closure::vec_body_in(g, self.mbase) {
                    self.margs.insert(key, self.keep.len());
                    self.keep.push(vec![body]);
                }
            }
            if let Some(&ki) = self.margs.get(&key) {
                // SAFETY: the argument tree stays in keep until it is transferred to codegen.
                let body: *const Expr = &self.keep[ki][0];
                self.pos_record += 1;
                match unsafe { &*body } {
                    Expr::Array(xs) => {
                        for x in xs {
                            let v = self.expr(x);
                            self.unify(el, v);
                        }
                    }
                    Expr::Repeat(x, count) => {
                        let v = self.expr(x);
                        self.unify(el, v);
                        let n = self.expr(count);
                        let usize_ty = self.known(Ty::Usize);
                        self.unify(n, usize_ty);
                    }
                    _ => {}
                }
                self.pos_record -= 1;
            }
            let vb = self.prog.struct_index["Vec"];
            return self.adt(vb, vec![el]);
        }
        self.var()
    }

    fn index(&mut self, base: &Expr, ix: &Expr) -> u32 {
        let mut b = self.expr(base);
        // (an Rc's or an Arc's index is what it points to's: `tokens[i..]` of a `&mut Arc<Vec<T>>` is a `[T]`)
        while let Some(pointee) = self.rc_pointee(b) {
            b = pointee;
        }
        // (a Range value, `s[r.clone()]` with `r: Range<usize>` (quick-xml, #304), indexes as the written range does)
        // (of a sequence or a string only: a type of the program's indexed by a Range is its own Index impl's)
        let mut pre_i = None;
        let maybe_range = matches!(ix, Expr::Path(..) | Expr::Field(..) | Expr::Call(..) | Expr::Block(..) | Expr::MethodCall(..) | Expr::Paren(..) | Expr::Unary(..));
        let range_val = maybe_range
            && {
                let d = self.deref_expr(b);
                let r = self.find(d);
                self.elem_of(b).is_some()
                    || match self.shape[r as usize] {
                        Some(Shape::Known(Ty::Str)) => true,
                        Some(Shape::Known(Ty::Struct(sid))) => self.prog.structs[sid as usize].base.is_none() && self.prog.structs[sid as usize].name == "String",
                        _ => false,
                    }
            }
            && {
                let v = self.expr(ix);
                pre_i = Some(v);
                self.is_range_value(v)
            };
        if matches!(ix, Expr::Range(..)) || range_val {
            if let Expr::Range(lo, hi, _) = ix {
                for x in lo.iter().chain(hi.iter()) {
                    let v = self.expr(x);
                    let k = self.known(Ty::Usize);
                    self.unify(v, k);
                }
            }
            let d = self.deref_expr(b);
            let r = self.find(d);
            let is_str = match self.shape[r as usize] {
                Some(Shape::Known(Ty::Str)) => true,
                Some(Shape::Known(Ty::Struct(sid))) => {
                    self.prog.structs[sid as usize].base.is_none() && self.prog.structs[sid as usize].name == "String"
                }
                _ => false,
            };
            if is_str {
                return self.known(Ty::Str);
            }
            // (a struct of the program's: its own Index impl for that range, `impl Index<RangeFull> for S { type Output
            // = [u64]; }`, or else the slice it derefs to, which a smallvec's `impl<A: Array, I: SliceIndex<[A::Item]>>
            // Index<I>` gives too (num-bigint-dig's `self.data[..] == [1]`, whose `1` is then a u64))
            if let Some(Expr::Range(lo, hi, incl)) = Some(ix)
                && let Some(base @ Ty::Struct(sid)) = self.resolve(d)
                && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&x| x < self.prog.prelude_from)
            {
                let want = match (lo.is_some(), hi.is_some(), *incl) {
                    (false, false, _) => "RangeFull",
                    (true, false, _) => "RangeFrom",
                    (false, true, false) => "RangeTo",
                    (false, true, true) => "RangeToInclusive",
                    (true, true, false) => "Range",
                    (true, true, true) => "RangeInclusive",
                };
                let prog = self.prog;
                let keyed = prog.fns_named("index").into_iter().flatten().filter_map(|&f| {
                    let sig = &prog.sigs[f as usize];
                    let key @ Ty::Struct(ks) = *sig.params.get(1)? else { return None };
                    (sig.impl_trait.as_deref() == Some("Index") && crate::prelude::unrenamed(&prog.structs[prog.base_of(ks) as usize].name) == want).then_some(key)
                });
                if let Some(out) = keyed.filter_map(|key| prog.index_method(base, key, "index")).map(|(_, _, out)| out).find(|&out| !prog.has_param(out)) {
                    return self.known(out);
                }
                if prog.deref_to_seq.contains(&prog.base_of(sid))
                    && let Some(method) = prog.std_method(sid, "deref")
                    && let seq @ (Ty::Slice(_) | Ty::Array(..)) = Self::strip_refs_ty(prog.sigs[method as usize].ret)
                {
                    // (and an array's, a slice of its element: `self.buf[a..][..n]` of blake3's `buf: Aligned64` with
                    // `impl Deref for Aligned64 { type Target = [u8; 64]; }` is a `[u8]`)
                    let seq = match seq { Ty::Array(element, _) => Ty::Slice(element), seq => seq };
                    if !prog.has_param(seq) {
                        return self.known(seq);
                    }
                    // (of a generic one, `impl<A: Array> Deref for SmallVec<A> { type Target = [A::Item]; }`: the
                    // instance's, as a method call's receiver steps through it)
                    let target = self.apply_recv(Some(method), vec![], d);
                    let target = self.deref_expr(target);
                    let tr = self.find(target);
                    match self.shape[tr as usize] {
                        Some(Shape::Slc(_)) => return target,
                        Some(Shape::Arr(element, _)) => return self.with(Shape::Slc(element)),
                        _ => {}
                    }
                }
                // (and a std Vec's, a slice of its element: `self.tokens[start..]` of globset's `struct Tokens(Vec<Token>)`
                // with `impl Deref for Tokens { type Target = Vec<Token>; }` is a `[Token]`)
                if let Some(method) = prog.std_method(sid, "deref")
                    && let Ty::Struct(v) = Self::strip_refs_ty(prog.sigs[method as usize].ret)
                    && self.is_vec(prog.base_of(v))
                    && prog.struct_item.get(prog.base_of(v) as usize).is_some_and(|&item| item >= prog.std_items_from)
                    && let [element] = prog.structs[v as usize].args.as_slice()
                    && !prog.has_param(*element)
                {
                    return self.known(Ty::Slice(intern(*element)));
                }
            }
            // (and of a `Cow<[T]>`, the slice it derefs to: `self.0[0 .. 256].try_into()` (data-encoding))
            return match self.elem_of(b).or_else(|| self.cow_elem(b)) {
                Some(e) => self.with(Shape::Slc(e)),
                None => self.var(),
            };
        }
        let d = self.deref_expr(b);
        let r = self.find(d);
        // A tuple of Bound values is also an index of collections such as IndexMap that implement Index themselves.
        if let Some(&helper) = self.prog.index.get("__exr_slice_bound_pair")
            && let Some(base @ Ty::Struct(_)) = self.resolve(d)
        {
            let key = self.prog.sigs[helper as usize].params[1];
            if let Some((_, _, output)) = self.prog.index_method(base, key, "index")
                && !self.prog.has_param(output) && self.only_bound_pair_index(base, key)
            {
                let i = pre_i.unwrap_or_else(|| self.expr(ix));
                if self.infer_slice_bound_pair(i) {
                    return self.known(output);
                }
                pre_i = Some(i);
            }
        }
        if let Some(Shape::Known(Ty::Struct(sid))) = self.shape[r as usize] {
            // (the program's impl for a prelude type that indexes by usize itself, `impl Index<K> for Vec<u32>`: only
            // for an index of the impl's key type, `self[1]` in it is the Vec's own; an `&Key` key's too)
            let base_prelude = self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&x| x >= self.prog.prelude_from);
            let prog = self.prog;
            let own_impl = |id: u32| prog.item_of.get(id as usize).copied().flatten().is_some_and(|x| x < prog.prelude_from);
            if let Some(first) = self.prog.std_method(sid, "index") {
                // (of several Index impls, the one whose key the index is: `d[1]` of `impl Index<Range<usize>> for S`
                // beside `impl Index<usize> for S` is the usize one's, whichever is written first; an unsuffixed integer
                // literal is the one integer key's)
                let mut id = first;
                let overloads = prog.overloads.get(&prog.names[first as usize])
                    .filter(|group| group.iter().filter(|&&c| prog.sigs[c as usize].has_self).nth(1).is_some());
                if let Some(group) = overloads {
                    let i = pre_i.unwrap_or_else(|| self.expr(ix));
                    pre_i = Some(i);
                    let key = |c: u32| prog.sigs[c as usize].params.get(1).copied();
                    let int_lit = matches!(ix, Expr::Lit(t, _) if t.bytes().all(|b| b.is_ascii_digit() || b == b'_'));
                    let it = self.resolve(i);
                    let mut fit = group.iter().copied().filter(|&c| {
                        prog.sigs[c as usize].has_self && match it {
                            // (an unsuffixed literal is an `i32` here until a key takes it)
                            _ if int_lit => key(c).is_some_and(|k| k.is_int()),
                            Some(t) => key(c) == Some(t),
                            None => false,
                        }
                    });
                    if let (Some(c), None) = (fit.next(), fit.next()) {
                        id = c;
                    }
                }
                if let Ty::Ref(_, out) = self.prog.sigs[id as usize].ret {
                    let pt = self.prog.sigs[id as usize].params.get(1).copied().filter(|&pt| !self.prog.has_param(pt));
                    // A unique Index<K> for Tree<T> constrains the key even when
                    // Output depends on T. Resolve it before defaulting to usize.
                    if self.prog.has_param(*out) && !base_prelude
                        && let Some(key) = pt
                        && overloads.is_none()
                        && let Some((found, _, output)) = prog.index_method(Ty::Struct(sid), key, "index")
                        && found == id && !prog.has_param(output) && !prog.mentions_assoc(output)
                    {
                        let i = pre_i.unwrap_or_else(|| self.expr(ix));
                        let k = self.known(key);
                        self.unify(i, k);
                        return self.known(output);
                    }
                    if !self.prog.has_param(*out) {
                        let i = pre_i.unwrap_or_else(|| self.expr(ix));
                        // (a usize index of the prelude type's own: not unified with the impl's key)
                        let own_index = base_prelude && own_impl(id) && self.resolve(i).is_none_or(|it| Some(it) != pt);
                        if !own_index {
                            if let Some(pt) = pt {
                                let k = self.known(pt);
                                self.unify(i, k);
                            }
                            return self.known(*out);
                        }
                        pre_i = Some(i);
                    }
                }
            }
        }
        let i = pre_i.unwrap_or_else(|| self.expr(ix));
        if self.prog.index.contains_key("__exr_slice_bound_pair") {
            let sequence = self.elem_of(b).map(|e| Shape::Slc(e)).or_else(|| match self.shape[r as usize] {
                Some(Shape::Known(Ty::Str)) => Some(Shape::Known(Ty::Str)),
                Some(Shape::Known(Ty::Struct(sid))) if self.prog.structs[sid as usize].name == "String" => Some(Shape::Known(Ty::Str)),
                _ => None,
            });
            if let Some(sequence) = sequence && self.infer_slice_bound_pair(i) {
                return self.with(sequence);
            }
        }
        // (an index of a struct of the program's into a Vec / slice / array, its own `impl<T> Index<StateID> for
        // Vec<T>` (aho-corasick, #259): the element, as the impl's `Output = T`; not a usize)
        if let Some(Ty::Struct(ks)) = self.resolve(i) {
            let ks0 = self.prog.base_of(ks);
            let own = self.prog.struct_item.get(ks0 as usize).is_some_and(|&x| x < self.prog.prelude_from);
            // A generic Index<K> can return K::Data. Match both operands
            // before defaulting the key to usize, even if no impl spells
            // this concrete key in its signature.
            if own && let Some(base) = self.resolve(d)
                && let Some((_, _, out)) = self.prog.index_method(base, Ty::Struct(ks), "index")
                && !self.prog.has_param(out) && !self.prog.mentions_assoc(out)
            {
                return self.known(out);
            }
            if own && self.prog.fns_named("index").is_some_and(|fs| fs.iter().any(|&f| self.prog.sigs[f as usize].params.get(1) == Some(&Ty::Struct(ks))))
                && let Some(e) = self.elem_of(b)
            {
                return e;
            }
        }
        // A range can index a slice reached through the receiver's Deref.
        if maybe_range
            && let Some(Ty::Struct(sid)) = self.resolve(d)
            && self.prog.deref_to_seq.contains(&self.prog.base_of(sid))
            && self.is_range_value(i)
            && let Some(method) = self.prog.std_method(sid, "deref")
            && let seq @ (Ty::Slice(_) | Ty::Str | Ty::Array(..)) = Self::strip_refs_ty(self.prog.sigs[method as usize].ret)
        {
            return self.known(match seq { Ty::Array(element, _) => Ty::Slice(element), seq => seq });
        }
        // (a Range value indexing a base whose type is not known yet, `(**self)[index]` through a Deref impl in an
        // instance of `impl<I: SliceIndex<[T]>> Index<I>` (smallvec): not a usize; the base's type decides later)
        if maybe_range && self.resolve(d).is_none() && self.is_range_value(i) {
            return self.var();
        }
        // (an index of a type parameter bounded by std's SliceIndex, in the generic body itself: a usize or a range,
        // by the instance; what it gives is the bound's `Output`, not known here)
        if let Some(Ty::Param(g)) = self.resolve(i)
            && self.gen_root.and_then(|f| self.prog.sigs[f as usize].generics.get(g as usize)).is_some_and(|(_, bs)| bs.iter().any(|b| b.trim_start().starts_with("SliceIndex<") || b.contains("::SliceIndex<")))
        {
            RANGE_VALUES.store(true, std::sync::atomic::Ordering::Relaxed);
            return self.var();
        }
        // (std's HashMap and BTreeMap by a reference, their `impl Index<&Q> for HashMap<K, V> where K: Borrow<Q>`: the
        // map's value, whatever Q is. Coherence leaves a program no impl of its own at a reference (rustc's E0119).
        // And a VecDeque by a usize: its element)
        let shape = self.shape[r as usize];
        let std_index = |prog: &Program, sid: u32| {
            let base = prog.base_of(sid) as usize;
            if prog.struct_item.get(base).is_none_or(|&item| item < prog.prelude_from) { return None; }
            match prog.structs[base].name.as_str() {
                "HashMap" | "BTreeMap" => Some(true),
                "VecDeque" => Some(false),
                _ => None,
            }
        };
        let args = match shape {
            Some(Shape::Adt(sid, start, count)) if count >= 1 => {
                std_index(self.prog, sid).map(|map| (map, self.adt_args[start as usize], self.adt_args[start as usize + (count > 1) as usize]))
            }
            Some(Shape::Known(Ty::Struct(sid))) if let Some(map) = std_index(self.prog, sid) => {
                let prog = self.prog;
                let args = &prog.structs[sid as usize].args;
                args.first().map(|&first| (map, self.known(first), self.known(args.get(1).copied().unwrap_or(first))))
            }
            _ => None,
        };
        let index = self.find(i) as usize;
        match args {
            Some((true, key, value)) if let Some(Shape::Ref(_, pointee)) = self.shape[index] => {
                // (an integer literal's reference: the key's integer type, `m[&1]` of a `HashMap<u8, V>`)
                let pointee = self.find(pointee);
                if self.shape[pointee as usize].is_none() && self.int_lit[pointee as usize] && self.resolve(key).is_some_and(|key| key.is_int()) {
                    self.unify(pointee, key);
                }
                return value;
            }
            Some((false, element, _)) if self.resolve(i).is_none_or(|index| index.is_int()) => {
                let k = self.known(Ty::Usize);
                self.unify(i, k);
                return element;
            }
            _ => {}
        }
        let k = self.known(Ty::Usize);
        self.unify(i, k);
        self.elem_of(b).or_else(|| self.deref_element(d)).unwrap_or_else(|| self.var())
    }

    /// The element of the slice or array a struct of the program's without an `Index` of its own derefs to:
    /// `stacks[i][0]` of arrayvec's `ArrayVec<ArrayVec<T, 9>, 7>` (rav1e)
    fn deref_element(&mut self, base: u32) -> Option<u32> {
        let root = self.find(base);
        let (Shape::Known(Ty::Struct(sid)) | Shape::Adt(sid, ..)) = self.shape[root as usize]? else { return None };
        let prog = self.prog;
        let def = prog.base_of(sid);
        if !prog.deref_to_seq.contains(&def)
            || prog.struct_item.get(def as usize).is_none_or(|&item| item >= prog.prelude_from)
            || prog.method(def, "index").is_some()
        {
            return None;
        }
        let method = prog.method(def, "deref")?;
        let target = self.apply_recv(Some(method), vec![], base);
        self.elem_of(target)
    }

    fn only_bound_pair_index(&self, base: Ty, key: Ty) -> bool {
        let prog = self.prog;
        prog.fns_named("index").into_iter().flatten().all(|&id| {
            let sig = &prog.sigs[id as usize];
            if sig.impl_trait.as_deref() != Some("Index") {
                return true;
            }
            let [Ty::Ref(_, receiver), other_key] = sig.params.as_slice() else { return true };
            let mut substitutions = vec![None; sig.generics.len()];
            if !prog.match_ty_exact(**receiver, base, &mut substitutions) {
                return true;
            }
            let other_key = prog.partial_subst(*other_key, &substitutions);
            if other_key == key {
                return true;
            }
            let Ty::Struct(tuple) = other_key else { return !matches!(other_key, Ty::Param(_) | Ty::Assoc(_)) };
            let def = &prog.structs[tuple as usize];
            !(prog.structs[prog.base_of(tuple) as usize].name == "#tuple2"
                && def.args.len() == 2
                && def.args.iter().all(|&ty| matches!(ty, Ty::Param(_) | Ty::Assoc(_)) || matches!(ty, Ty::Struct(bound) if prog.is_std_bound(bound))))
        })
    }

    fn infer_slice_bound_pair(&mut self, index: u32) -> bool {
        let root = self.find(index);
        let Some(Shape::Adt(tuple, start, 2)) = self.shape[root as usize] else {
            return self.resolve(index).is_some_and(|ty| self.prog.is_slice_bound_pair(ty));
        };
        if self.prog.structs[tuple as usize].name != "#tuple2" {
            return false;
        }
        let mut payloads = [None; 2];
        for (arg, payload) in [self.adt_args[start as usize], self.adt_args[start as usize + 1]].into_iter().zip(&mut payloads) {
            let arg = self.find(arg);
            match self.shape[arg as usize] {
                Some(Shape::Adt(bound, arg_start, 1)) if self.prog.is_std_bound(bound) => *payload = Some(self.adt_args[arg_start as usize]),
                Some(Shape::Known(Ty::Struct(bound))) if self.prog.is_std_bound(bound)
                    && self.prog.structs[bound as usize].args.as_slice() == [Ty::Usize] => {}
                _ => return false,
            }
        }
        let usize_ty = self.known(Ty::Usize);
        for payload in payloads.into_iter().flatten() {
            self.unify(payload, usize_ty);
        }
        true
    }

    /// The target of the `Into<X>` bound of the one type parameter of the generic fn's whose instance type the
    /// receiver's is, other than that type (found from the bindings the body writes with the parameter, gen_vars)
    fn param_into_target(&mut self, receiver: u32) -> Option<(Ty, TySyn)> {
        let root = self.gen_root?;
        let generics = &self.prog.sigs.get(root as usize)?.generics;
        if self.gen_vars.is_empty() || !generics.iter().any(|(_, bounds)| bounds.iter().any(|b| b.contains("Into"))) {
            return None;
        }
        let t = self.resolve(receiver).filter(|&t| !self.prog.has_param(t))?;
        let mut instance: Vec<Option<Ty>> = vec![None; generics.len()];
        for i in 0..self.gen_vars.len() {
            let (variable, written) = self.gen_vars[i];
            if let Some(actual) = self.resolve(variable).filter(|&a| !self.prog.has_param(a)) {
                let mut sol = vec![None; generics.len()];
                if self.prog.match_ty(written, actual, &mut sol) {
                    for (slot, found) in instance.iter_mut().zip(sol) {
                        if slot.is_none() {
                            *slot = found;
                        }
                    }
                }
            }
        }
        let mut targets = generics.iter().zip(&instance).filter(|&(_, it)| *it == Some(t))
            .filter_map(|((_, bounds), _)| resolved_into_bound(self.prog, bounds, self.env, self.edition));
        let target = targets.next()?;
        // (the bound's target the receiver's own type too: std's `impl<T> From<T> for T`, as rustc's body takes it,
        // `(*self).into()` of `T: Into<ItemId>` with T = ItemId, not a `From<_> for ItemId` impl's source)
        targets.next().is_none().then_some(target)
    }

    /// Whether a where clause of the fn's (or of its impl's header) bounds a type other than a parameter by Into
    fn pred_into_bounds(&self) -> bool {
        !self.prog.fn_preds.is_empty()
            && self.body_root().and_then(|root| self.prog.fn_preds.get(&root))
                .is_some_and(|preds| preds.iter().any(|(_, _, bounds)| bounds.iter().any(|bound| crate::traits::trait_name(bound) == "Into")))
    }

    /// The fn whose body this is (clo_root's, which clo_ctx takes at the first closure)
    fn body_root(&self) -> Option<u32> {
        self.clo_root.map(|(root, _, _)| root).or_else(|| self.clo_ctx.as_ref().map(|(root, _)| *root))
    }

    /// The target of the one `Into<X>` bound a where clause of the fn's (or of its impl's header) puts on t, a type
    /// other than a parameter (`where T::Error: Into<BoxError>`): X, which rustc's body takes for t's `into` before
    /// std's `impl<T> Into<T> for T` and the program's From impls
    fn pred_into_target(&self, t: Ty) -> Option<Ty> {
        let prog = self.prog;
        let root = self.body_root()?;
        let preds = prog.fn_preds.get(&root)?;
        let sig = prog.sigs.get(root as usize)?;
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let args: Vec<Ty> = names.iter()
            .map(|name| self.env.params.iter().find(|(parameter, _)| parameter == name).map(|(_, ty)| *ty))
            .collect::<Option<_>>()?;
        let mut found = None;
        for (subject, qualifier, bounds) in preds {
            let mut intos = bounds.iter().filter(|bound| crate::traits::trait_name(bound) == "Into");
            let (Some(bound), None) = (intos.next(), intos.next()) else { continue };
            // (or, in the body's own check, a projection of a placeholder: the placeholder's associated type,
            // `<T as Service<Uri>>::Error#` of `T::Error`)
            let subject = prog.pred_subject(subject, qualifier, sig, &names, &args).or_else(|| {
                let crate::types::TySyn::Assoc(base, name) = subject else { return None };
                let (name, _) = crate::ast_types::split_trait_assoc(name);
                let Ty::Struct(sid) = prog.subst(prog.resolve_g(base, &names).ok()?, &args) else { return None };
                prog.is_placeholder(sid).then(|| prog.assoc_placeholder(sid, name)).flatten().map(Ty::Struct)
            });
            if subject != Some(t) {
                continue;
            }
            let target = into_bound_target(prog, std::slice::from_ref(bound), self.env, self.edition)?;
            if found.is_some_and(|other| other != target) {
                return None;
            }
            found = Some(target);
        }
        found
    }

    fn into_target_for(&mut self, variable: u32, iterator_item: bool) -> Option<Ty> {
        let root = self.find(variable);
        let constraints = std::mem::take(&mut self.into_of);
        let mut targets = constraints.iter().filter_map(|&(source, target)| {
            let var = match (source, iterator_item) {
                (IntoSource::Value(var), false) | (IntoSource::IteratorItem(var), true) => var,
                _ => return None,
            };
            (self.find(var) == root).then_some(target)
        });
        let result = targets.next().filter(|target| targets.all(|other| other == *target));
        self.into_of = constraints;
        result
    }

    /// The type argument T of the prelude's Option or Result that v is (`by_ref`: borrowed by the loop, `&opt`) or that
    /// v references, with the borrow's mutability
    fn borrowed_option_arg(&mut self, v: u32, by_ref: Option<bool>) -> Option<(bool, u32)> {
        let (m, inner) = match by_ref {
            Some(m) => (m, v),
            None => {
                let r = self.find(v);
                let Some(Shape::Ref(m, inner)) = self.shape[r as usize] else { return None };
                (m, inner)
            }
        };
        let prelude = |cx: &Self, base: u32| {
            ["Option", "Result"].iter().any(|n| cx.prog.struct_index.get(*n) == Some(&base))
                && cx.prog.struct_item.get(base as usize).is_none_or(|&i| i >= cx.prog.prelude_from)
        };
        let r = self.find(inner);
        let arg = match self.shape[r as usize] {
            Some(Shape::Adt(base, start, len)) if len >= 1 && prelude(self, base) => self.adt_args[start as usize],
            Some(Shape::Known(Ty::Struct(sid))) if prelude(self, self.prog.base_of(sid)) => {
                let a = *self.prog.structs[sid as usize].args.first()?;
                self.known(a)
            }
            _ => return None,
        };
        Some((m, arg))
    }

    fn open_default(&mut self, v: u32) -> Option<crate::parse::Pos> {
        if self.open_defaults.is_empty() { return None; }
        let root = self.find(v);
        if self.shape[root as usize].is_some() { return None; }
        for i in 0..self.open_defaults.len() {
            let (other, at) = self.open_defaults[i];
            if self.find(other) == root { return Some(at); }
        }
        None
    }

    fn for_loop(&mut self, p: &Pat, it: &Expr, body: &Block) -> u32 {
        let mut e: &Expr = it;
        let mut adapters: Vec<String> = vec![];
        loop {
            match e {
                // (not a slice's `utf8_chunks()`, whose items are no elements of the slice: the iterable is the call)
                Expr::MethodCall(r, n, _, a, _) if a.is_empty() && n != "utf8_chunks" => {
                    adapters.push(n.clone());
                    e = r;
                }
                Expr::Paren(x) => e = x,
                _ => break,
            }
        }
        adapters.reverse();
        let mut iter_item = None;
        let mut into_target = None;
        let mut open_source = None;
        let item = if let Expr::Range(lo, hi, _) = e {
            let v = self.var();
            for x in lo.iter().chain(hi.iter()) {
                let xv = self.expr(x);
                self.unify(v, xv);
            }
            v
        } else {
            let (by_ref, base_e) = match e {
                Expr::Ref(m, x) => (Some(*m), &**x),
                _ => (None, e),
            };
            let bv = self.expr(base_e);
            open_source = self.open_default(bv);
            if !self.into_of.is_empty() && by_ref.is_none() && adapters.is_empty() {
                into_target = self.into_target_for(bv, true);
            }
            let mut mode = by_ref;
            if mode.is_none() {
                let r = self.find(bv);
                if let Some(Shape::Ref(m, _)) = self.shape[r as usize] {
                    mode = Some(m);
                }
            }
            for a in &adapters {
                match a.as_str() {
                    "iter" => mode = Some(false),
                    "iter_mut" => mode = Some(true),
                    "copied" | "cloned" => mode = None,
                    _ => {}
                }
            }
            // (a chain through a program trait's method, `v.iter().with_ids()` of an extension trait: its own
            // Item, not the base's element)
            let prog = self.prog;
            let user_adapter = |a: &String| {
                !matches!(a.as_str(), "iter" | "iter_mut" | "into_iter" | "copied" | "cloned")
                    && prog.user_traits.iter().any(|tr| {
                        prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| prog.names[d as usize].rsplit("::").next() == Some(a.as_str())))
                    })
            };
            // (its Item where the chain's type gives one; else the base's element, as without the adapter)
            let own_item = if adapters.iter().any(user_adapter) && self.elem_of(bv).is_some() {
                let fv = self.expr(it);
                let itv = self.assoc_var(fv, "Item").or_else(|| self.resolve(fv).and_then(|t| self.prog.assoc_of(t, "Item")).map(|t| self.known(t)));
                itv.filter(|&v| {
                    let r = self.find(v);
                    self.shape[r as usize].is_some()
                })
            } else {
                None
            };
            // A tuple pattern can select a generic adapter's item before
            // uses of its bindings constrain them (e.g. heterogeneous BitOr).
            let own_item = own_item.or_else(|| {
                let Pat::Tuple(parts) = p else { return None };
                let [adapter] = adapters.as_slice() else { return None };
                let Expr::MethodCall(_, _, tf, _, _) = it else { return None };
                if !tf.is_empty() || parts.is_empty() || parts.iter().any(|p| matches!(p, Pat::Rest)) { return None; }
                let sig = prog.tuple_adapter_signature(adapter)?;
                let source = self.resolve(bv)?;
                let base = prog.tuple_base(parts.len());
                let tuple = prog.instantiate(base, vec![Ty::Param(crate::program::HOLE); parts.len()]).ok()?;
                let item = prog.tuple_from_projection(Ty::Struct(tuple), sig, 1, &[Some(source), None])?;
                Some(self.known(item))
            });
            // (the base's element only through adapters that keep it, `v.iter().rev()`: not through `v.iter().flatten()`,
            // whose Item is the elements' own, `&u8` of a `Vec<Option<u8>>`, nor `keys`, `values` or `chars`)
            let keeps = adapters.iter().all(|a| matches!(a.as_str(), "iter" | "iter_mut" | "into_iter" | "copied" | "cloned" | "rev" | "enumerate"));
            match self.elem_of(bv).filter(|_| keeps) {
                _ if own_item.is_some() => {
                    iter_item = own_item;
                    self.var()
                }
                Some(el) => match mode {
                    Some(m) => self.with(Shape::Ref(m, el)),
                    None => el,
                },
                // (`for x in &opt` / `for x in &mut opt`, or of an `o: &Option<T>`: `&T` / `&mut T` of its argument, std's
                // `IntoIterator for &Option<T>` and `&Result<T, E>`, also while T is an untyped literal's, `&Some(1)`)
                None if adapters.is_empty() && let Some((m, a)) = self.borrowed_option_arg(bv, by_ref) => {
                    iter_item = Some(self.with(Shape::Ref(m, a)));
                    self.var()
                }
                None => {
                    let mut fv = if adapters.is_empty() { bv } else { self.expr(it) };
                    // (`iter` / `iter_mut` take the collection itself as their receiver, not the reference to it)
                    let owner = fv;
                    if adapters.is_empty() && let Some(mutable) = by_ref {
                        fv = self.with(Shape::Ref(mutable, fv));
                    }
                    let user_into = match self.resolve(fv) {
                        Some(t @ Ty::Ref(mutable, Ty::Struct(sid))) => self.prog.trait_fn_for("IntoIterator", "into_iter", t)
                            .map(|id| (id, fv))
                            .or_else(|| by_ref.and_then(|_| self.prog.method(*sid, if mutable { "iter_mut" } else { "iter" })).map(|id| (id, owner))),
                        Some(Ty::Struct(sid)) if self.prog.std_method(sid, "next").is_none() => self.prog.std_method(sid, "into_iter").map(|id| (id, fv)),
                        _ => None,
                    };
                    if let Some((id, recv)) = user_into {
                        fv = self.apply_recv(Some(id), vec![], recv);
                    }
                    let itv = match self.assoc_var(fv, "Item") {
                        Some(v) => v,
                        None => match self.resolve(fv).and_then(|t| self.prog.assoc_of(t, "Item").or_else(|| self.rigid_item(t))) {
                            Some(t) => self.known(t),
                            None => self.var(),
                        },
                    };
                    iter_item = Some(itv);
                    self.var()
                }
            }
        };
        let item = if let Some(itv) = iter_item {
            itv
        } else if adapters.iter().any(|a| a == "enumerate") {
            let base = self.prog.tuple_base(2);
            let u = self.known(Ty::Usize);
            self.adt(base, vec![u, item])
        } else {
            item
        };
        let written_item = if adapters.is_empty() && self.gen_root.is_some() && self.clo_depth == 0
            && let Some(Ty::Array(element, _)) = self.gen_ty(it, 0)
            && self.prog.has_param(*element)
        {
            Some(*element)
        } else {
            None
        };
        // (`for a in i` of `i: I` with `I: Iterator`, through adapters that keep the item: a is an `I::Item`)
        let iterator_item = (written_item.is_none() && self.gen_root.is_some() && self.clo_depth == 0)
            .then(|| self.gen_iter_item(it, 0)).flatten();
        self.scopes.push(vec![]);
        self.pat(p, item, None);
        if let Some(pos) = open_source {
            self.open_defaults.push((item, pos));
        }
        if let Some(written) = written_item {
            self.written_pattern_bindings(p, written, 0);
        }
        match (iterator_item, p) {
            (Some((written, false)), p) => self.written_pattern_bindings(p, written, 0),
            (Some((written, true)), Pat::Tuple(parts)) if parts.len() == 2 => self.written_pattern_bindings(&parts[1], written, 0),
            _ => {}
        }
        // Only a by-value binding of the whole item carries the item's Into bound.
        if let Some(target) = into_target
            && let Pat::Ident(false, _, name, None) = p
            && let Some(variable) = self.lookup(name)
        {
            self.into_of.push((IntoSource::Value(variable), target));
        }
        if self.prog.track_path_values
            && let Pat::Ident(_, _, n, None) = p
            && !self.path_slice_vars.is_empty()
            && self.path_slice_value(it)
            && let Some(v) = self.lookup(n)
        {
            self.path_values.insert(v, PathNesting::PATH);
        }
        self.block(body);
        self.scopes.pop();
        self.known(Ty::Unit)
    }

    /// The program defines no fn of p's last name that the path could name (a user's own `size_of`)
    fn fn_by_name_absent(&self, p: &crate::parse::Path) -> bool {
        let Some(n) = p.segs.last().map(|s| s.name.as_str()) else { return true };
        !self.prog.index.contains_key(n) || p.segs.len() >= 2
    }

    /// A static method on an associated type can constrain its argument
    /// expressions before the lowering resolves the call (`M::Wide::from_lanes`).
    #[cold]
    fn projection_call_signature(&self, path: &Path, args: &[Expr]) -> Option<(Vec<Option<Ty>>, Ty)> {
        let [owner, _, member] = path.segs.as_slice() else { return None };
        if path.global || !self.env.params.iter().any(|(name, _)| *name == owner.name) {
            return None;
        }
        let mut prefix = path.clone();
        prefix.segs.pop();
        self.projection_member_signature(&PTy::Path(None, prefix), member, None, args)
    }

    /// q names an associated type of a type parameter (`<T as Tr>::A` / `T::A`)
    fn names_projection(&self, q: &PTy) -> bool {
        match q {
            PTy::Path(Some(_), p) => !p.global && p.segs.len() == 2,
            PTy::Path(None, p) => {
                !p.global && p.segs.len() == 2 && self.env.params.iter().any(|(name, _)| *name == p.segs[0].name)
            }
            _ => false,
        }
    }

    /// The signature of the fn member of the type prefix names, an associated type's (`T::A` / `<T as Tr>::A`)
    fn projection_member_signature(&self, prefix: &PTy, member: &crate::parse::Seg, in_trait: Option<&str>, args: &[Expr]) -> Option<(Vec<Option<Ty>>, Ty)> {
        if !member.args.is_empty() {
            return None;
        }
        let ty @ Ty::Struct(sid) = self.parse_ty(prefix)? else { return None };
        // (with partial, a parameter whose type stays open, the associated type's own projection `&Self::Params`,
        // constrains nothing, while the return type still types the call)
        let instantiate = |id: u32, sol: &[Option<Ty>], partial: bool| {
            let sig = &self.prog.sigs[id as usize];
            if sig.has_self || sig.params.len() != args.len() {
                return None;
            }
            let ret = self.prog.partial_subst(sig.ret, sol);
            let params: Vec<_> = sig.params.iter().map(|&p| self.prog.partial_subst(p, sol)).collect();
            let open = |t: Ty| self.prog.has_param(t);
            let known = !open(ret) && (partial || !params.iter().any(|&t| open(t)));
            let array_lengths_fit = args.iter().zip(&params).all(|(arg, param)| {
                match (arg, param) {
                    (Expr::Array(items), Ty::Array(_, len)) => items.len() == *len as usize,
                    _ => true,
                }
            });
            (known && array_lengths_fit).then(|| (params.into_iter().map(|t| (!open(t)).then_some(t)).collect(), ret))
        };
        if !self.prog.is_placeholder(sid) {
            if in_trait.is_some() {
                return None;
            }
            let id = self.prog.method(sid, &member.name)?;
            let overloads = self.prog.overloads.get(&self.prog.names[id as usize]);
            let mut candidates = overloads.map(Vec::as_slice).unwrap_or(std::slice::from_ref(&id)).iter().filter_map(|&id| {
                let sig = &self.prog.sigs[id as usize];
                let mut sol = vec![None; sig.generics.len()];
                if !self.prog.match_ty(sig.self_ty?, ty, &mut sol) || !self.prog.impl_bounds_hold(id, ty) {
                    return None;
                }
                instantiate(id, &sol, self.keep_gat_args)
            });
            return match (candidates.next(), candidates.next()) {
                (Some(signature), None) => Some(signature),
                _ => None,
            };
        }
        let (parent, owning_bound, assoc) = self.prog.assoc_placeholder_of(sid)?;
        let split = |bound: &str| bound.split('<').next().unwrap_or(bound).trim().rsplit("::").next().unwrap_or("").to_string();
        let bounds = self.prog.assoc_bounds_of(&split(&owning_bound), &assoc)?;
        let env = TyEnv { self_ty: Some(Ty::Struct(parent)), self_sid: Some(parent), params: self.env.params.clone() };
        let mut selected = None;
        for bound in bounds {
            let tr = split(bound);
            let bound_args = bound.split_once('<').and_then(|(_, args)| args.trim_end().strip_suffix('>'))
                .map(crate::program::written_type_args).unwrap_or_default();
            for id in self.prog.dyn_methods(&tr) {
                let sig = &self.prog.sigs[id as usize];
                if sig.has_self || self.prog.names[id as usize].rsplit("::").next() != Some(&member.name) {
                    continue;
                }
                let declaring_trait = sig.trait_of.as_deref()?;
                if in_trait.is_some_and(|t| t != declaring_trait) {
                    continue;
                }
                let written: Vec<String> = bound_args.iter().map(|&a| a.to_string()).collect();
                let args = if declaring_trait == tr { written } else { self.prog.super_args(&tr, &written, declaring_trait, 0)? };
                if args.len() + 1 != sig.generics.len() { return None; }
                let mut sol = vec![Some(ty)];
                for arg in args {
                    let syn = crate::ast_summary::ty_of_text(&arg, Some(&TySyn::Named("Self".into())))?;
                    sol.push(Some(self.prog.resolve_env_edition(&syn, &env, self.edition).ok()?));
                }
                let candidate = instantiate(id, &sol, true)?;
                if selected.as_ref().is_some_and(|old| *old != candidate) { return None; }
                selected = Some(candidate);
            }
            // (std's `Default`, whose declaration the prelude may not load: `T::A::default()` of `type A: Default` is
            // the associated type's value; with arguments it is no such call, and the call's check reports them)
            if tr == "Default" && member.name == "default" && bound_args.is_empty() && args.is_empty() && !self.prog.traits.contains_key("Default") {
                let candidate = (vec![], ty);
                if selected.as_ref().is_some_and(|old| *old != candidate) { return None; }
                selected = Some(candidate);
            }
        }
        selected
    }

    /// In `factory(x)(y)`, y constrains the input of the returned Fn.
    /// Use only the public bound (including Fn supertraits), never the
    /// concrete closure hidden by the opaque return.
    #[cold]
    fn invoked_factory(&mut self, func: &Expr, args: &[Expr]) -> Option<OpaqueCallTypes> {
        let Expr::Call(head, _) = crate::program::strip_parens(func) else { return None };
        let Expr::Path(None, path) = head.as_ref() else { return None };
        if !path.segs.last()?.args.is_empty() { return None; }
        let callee = self.fn_by(path)?;
        let sig = &self.prog.sigs[callee as usize];
        let site = head.as_ref() as *const Expr as usize;
        if sig.generics.is_empty() || self.opaque_call_types.as_deref().is_some_and(|cs| cs.iter().any(|c| c.site == site)) {
            return None;
        }
        let mut bounds = self.prog.opaque_return_bounds.get(&callee)?.iter().filter_map(|b| {
            crate::ast_summary::parse_fn_bound(b)
                .or_else(|| self.prog.callable_super_text(b).and_then(|s| crate::ast_summary::parse_fn_bound(&s)))
        });
        let (_, params, _) = bounds.next()?;
        if params.len() != args.len() || bounds.next().is_some() { return None; }
        let names = sig.generics.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>();
        let mut arguments = vec![None; names.len()];
        for (param, arg) in params.iter().zip(args) {
            let formal = self.prog.resolve_bound_g(param, &names, sig.self_ty).ok()?;
            let actual = match arg {
                Expr::Tuple(items) if items.is_empty() => Ty::Unit,
                _ => self.opaque_method_argument(arg, 0)?,
            };
            if self.prog.has_param(actual) || actual == Ty::Never || !self.prog.match_ty_exact(formal, actual, &mut arguments) {
                return None;
            }
        }
        arguments.iter().any(Option::is_some).then_some(OpaqueCallTypes { site, callee, arguments })
    }

    /// A path call of a method returning Self uses the written owner, even
    /// when its first argument is a reference. An operator on the result
    /// must not infer Self from its other operand before method selection.
    #[cold]
    fn bound_self_return(&self, f: &Expr, arity: usize) -> Option<Ty> {
        let Expr::Path(qualified, path) = f else { return None };
        let [owner, member] = path.segs.as_slice() else { return None };
        let name = match qualified.as_deref() {
            Some(PTy::Path(None, p)) => ident(p)?,
            Some(_) => return None,
            None => &owner.name,
        };
        let ty = self.env.params.iter().find(|(n, _)| n == name)?.1;
        let returns_self = |d: u32| {
            let sig = &self.prog.sigs[d as usize];
            sig.has_self && sig.params.len() == arity && self.prog.names[d as usize].rsplit("::").next() == Some(member.name.as_str())
        };
        let mut methods = if qualified.is_some() {
            self.prog.dyn_methods(&owner.name)
        } else {
            let Ty::Struct(sid) = ty else { return None };
            let bounds = self.prog.structs[sid as usize].placeholder.as_ref()?;
            bounds.iter().flat_map(|b| self.prog.dyn_methods(b.split('<').next().unwrap_or(b).trim())).collect()
        };
        methods.retain(|&d| returns_self(d));
        (!methods.is_empty() && methods.iter().all(|&d| self.prog.sigs[d as usize].ret == Ty::Param(0))).then_some(ty)
    }

    /// Program::call_place_guard for a call at `at`, where the program declares traits in blocks
    #[inline]
    fn call_place(&self, at: crate::parse::Pos) -> Option<crate::program::CallPlaceGuard> {
        if self.prog.body_traits.is_empty() || !self.user || at.line == 0 {
            return None;
        }
        self.source_origin.map(|(line_base, first_col)| {
            self.prog.call_place_guard(line_base + at.line, at.col + if at.line == 1 { first_col } else { 0 })
        })
    }

    fn call(&mut self, f: &Expr, args: &[Expr], expected: Option<u32>) -> u32 {
        let _place = match f {
            Expr::Path(_, path) => self.call_place(path.pos),
            _ => None,
        };
        // (`T::m(..)` of `T: Tr<A>`: `<T as Tr<A>>::m(..)`)
        if let Expr::Path(None, path) = f && path.segs.len() == 2 && !self.env.params.is_empty()
            && let Some(qualified) = self.body_root().and_then(|root| self.prog.qualified_bound_path(path, root))
        {
            return self.call(&qualified, args, expected);
        }
        if matches!(f, Expr::Call(..)) && let Some(hint) = self.invoked_factory(f, args) {
            self.record_opaque_call_types(hint);
        }
        // A length annotation can select the unique element type of
        // a trait method's array receiver, even after the method call.
        if !self.prog.slice_impls.is_empty() && let Expr::Path(None, path) = f
            && let [owner, member] = path.segs.as_slice()
            && let Some(Expr::Ref(_, receiver)) = args.first()
            && let Expr::Path(None, local) = &**receiver
            && let Some(v) = ident(local).and_then(|name| self.lookup(name))
            && !self.prog.blanket_traits.contains(&owner.name)
            && self.prog.traits.get(&owner.name).is_some_and(|ids| ids.iter().any(|&id|
                self.prog.sigs[id as usize].has_self && self.prog.names[id as usize].rsplit("::").next() == Some(&member.name)))
        {
            self.array_receivers.push((v, owner.name.clone()));
        }
        // Keep a standard numeric alias's concrete type argument when
        // its constructor is written through std::num or core::num.
        if let Expr::Path(None, path) = f
            && let [root, module, owner, member] = path.segs.as_slice()
            && matches!(root.name.as_str(), "std" | "core") && module.name == "num"
            && root.args.is_empty() && module.args.is_empty()
            && self.prog.aliases.contains_key(&owner.name)
            && let Some(Ty::Struct(id)) = self.prog.path_self(path, self.env)
            && self.prog.is_prelude_ty(Ty::Struct(id))
        {
            let path = Path { global: false, segs: vec![owner.clone(), member.clone()], ..path.clone() };
            return self.call(&Expr::Path(None, path), args, expected);
        }
        if let (Expr::Path(None, path), [argument]) = (f, args)
            && self.prog.std_to_owned_path(path)
        {
            let value = self.expr(argument);
            if let Some(ty) = self.resolve(value) {
                if let Some(owned) = self.prog.to_owned_clone_target(ty) {
                    return self.known(owned);
                }
                if let Ty::Ref(_, target) = ty
                    && let Some(owned) = self.prog.assoc_of_trait(*target, "Owned", "ToOwned")
                {
                    return self.known(owned);
                }
            }
            return self.apply(self.fn_by(path), vec![value], 0);
        }
        // (`str::trim(s)` / `str::to_string(s)`: a method of `str` by the primitive's path, the method call on s, as
        // the code generator's; what `.map(str::trim)` is written as (ctors). Not `core::str`'s functions,
        // `str::from_utf8(b)`, nor a program's own `str` module's. And by an alias of str's path, `OsStr::len(s)` /
        // `OsStr::to_os_string(s)` (inotify's `.map(OsStr::to_os_string)`), where no fn of the path's is)
        if let (Expr::Path(None, p), [x, rest @ ..]) = (f, args) {
            if let [ty, m] = &p.segs[..] {
                let owner = || ty.name == "str" || self.prog.str_alias_method(&ty.name, &m.name) && self.fn_by(p).is_none();
                if ty.args.is_empty() && m.args.is_empty() && !p.global && !m.name.starts_with("from_") && owner() && !self.prog.index.contains_key(&format!("str::{}", m.name)) {
                    return self.method_call(x, &m.name, &vec![], rest, Default::default());
                }
            }
        }
        // (`ToString::to_string(x)` / `Clone::clone(&x)` of std's traits: the method call, as the code generator makes
        // it, so that a closure's result is the method's (`.map(ToString::to_string).count()`, which ctors writes as
        // `|v| ToString::to_string(v)`)
        if let (Expr::Path(None, p), [x]) = (f, args)
            && let [tr, m] = &p.segs[..]
            && !p.global && tr.args.is_empty() && m.args.is_empty()
            && matches!((tr.name.as_str(), m.name.as_str()), ("ToString", "to_string") | ("Clone", "clone"))
            && !self.prog.user_traits.contains(tr.name.as_str())
        {
            let recv = match x {
                Expr::Ref(false, inner) => &**inner,
                x => x,
            };
            // (beside the type's own method of the name, std's)
            if self.prog.std_path_beside_namesake(&tr.name, &m.name) {
                self.named_trait = Some((m.name.clone(), tr.name.clone()));
            }
            return self.method_call(recv, &m.name, &vec![], &[], Default::default());
        }
        // (`Id::to_string(&id)` / `Id::to_owned(&id)` of std's blanket impls by a type's path, which no impl's fn of
        // the program gives: the method call, as the code generator makes it (derived_ufcs))
        if let (Expr::Path(None, p), [x]) = (f, args)
            && let [ty, m] = &p.segs[..]
            && !p.global && m.args.is_empty()
            && matches!(m.name.as_str(), "to_string" | "to_owned")
            && self.prog.struct_index.contains_key(ty.name.as_str())
            && self.fn_by(p).is_none()
        {
            // (to_owned's of Clone: the path's type, of the argument `&Id`, as the impl's `&Self` makes it)
            if m.name == "to_owned" {
                let a = self.expr(x);
                let q = PTy::Path(None, Path { call_origin: None, global: false, segs: vec![ty.clone()], pos: p.pos });
                let s = self.ty_var(&q);
                let want = self.with(Shape::Ref(false, s));
                self.unify(a, want);
                return s;
            }
            let recv = match x {
                Expr::Ref(false, inner) => &**inner,
                x => x,
            };
            return self.method_call(recv, &m.name, &vec![], &[], Default::default());
        }
        // (`<u8 as Clone>::clone(&1)`: the literal is the self type's, as the method's `&Self` makes it in rustc; the
        // lowering's method call would leave it i32)
        if let (Expr::Path(Some(q), p), [x @ Expr::Ref(false, lit)]) = (f, args)
            && let [.., tr, m] = &p.segs[..]
            && tr.name == "Clone" && m.name == "clone" && tr.args.is_empty() && m.args.is_empty()
            && !self.prog.user_traits.contains("Clone")
            && matches!(&**lit, Expr::Lit(t, _) if t.starts_with(|c: char| c.is_ascii_digit()) && num_suffix(t).1.is_empty())
        {
            let a = self.expr(x);
            let s = self.ty_var(q);
            let want = self.with(Shape::Ref(false, s));
            self.unify(a, want);
            return s;
        }
        // (`<[T; N]>::try_from(v)` of a Vec: `v.try_into()` into that array (aho-corasick's buckets); also `<&[T;
        // N]>::try_from(&s[..N])` of a slice (chrono), and `<&mut [T; N]>::try_from(&mut s[..N])` (blake3))
        if let (Expr::Path(Some(q), p), [x]) = (f, args) {
            if (matches!(&**q, PTy::Array(..)) || matches!(&**q, PTy::Ref(_, _, a) if matches!(**a, PTy::Array(..)))) && p.segs.len() == 1 && p.segs[0].name == "try_from" && self.prog.struct_index.contains_key("Result") {
                // A slice conversion with an inferred element and a written
                // length still determines the array type before a later map.
                if let PTy::Array(element, length) = &**q
                    && matches!(**element, PTy::Infer)
                    && let Some(Ty::Array(_, n)) = self.parse_ty(&PTy::Array(Box::new(PTy::Tuple(vec![])), length.clone()))
                    && let Some(&error) = self.prog.struct_index.get("TryFromSliceError")
                {
                    let source = self.expr(x);
                    let array = self.deref_expr(source);
                    let root = self.find(array);
                    if matches!(self.shape[root as usize], Some(Shape::Slc(_) | Shape::Known(Ty::Slice(_))))
                        && let Some(item) = self.elem_of(array)
                    {
                        let target = self.with(Shape::Arr(item, n));
                        let error = self.known(Ty::Struct(error));
                        let result = self.prog.struct_index["Result"];
                        return self.adt(result, vec![target, error]);
                    }
                }
                let target = self.ty_var(q);
                let r = self.method_call(x, "try_into", &vec![], &[], Default::default());
                let rb = self.prog.struct_index["Result"];
                let ev = self.var();
                let want = self.adt(rb, vec![target, ev]);
                self.unify(r, want);
                return r;
            }
        }
        // (and through an alias of an array, `SignatureBytes::try_from(bytes)` with `type SignatureBytes = [u8;
        // Signature::BYTE_SIZE]` (ed25519) of a slice: that array or TryFromSliceError, as the lowering makes it)
        if let (Expr::Path(None, p), [x]) = (f, args)
            && let [owner, method] = p.segs.as_slice()
            && method.name == "try_from" && method.args.is_empty() && owner.args.is_empty()
            && self.prog.aliases.get(&owner.name).is_some_and(|(params, _)| params.is_empty())
            && !self.prog.tdb.user.contains("TryFrom")
            && let Some(array @ Ty::Array(..)) = self.parse_ty(&PTy::Path(None, Path { segs: vec![owner.clone()], ..p.clone() }))
            && let (Some(&result), Some(&error)) = (self.prog.struct_index.get("Result"), self.prog.struct_index.get("TryFromSliceError"))
        {
            let source = self.expr(x);
            let slice = self.deref_expr(source);
            let root = self.find(slice);
            if matches!(self.shape[root as usize], Some(Shape::Slc(_) | Shape::Known(Ty::Slice(_)))) {
                let target = self.known(array);
                let error = self.known(Ty::Struct(error));
                return self.adt(result, vec![target, error]);
            }
        }
        // (and `TryInto::<[u8; 4]>::try_into(c)` of a slice: the same, which a closure's result takes, image-webp's
        // `.map(|c| TryInto::<[u8; 4]>::try_into(c).unwrap())`)
        if let (Expr::Path(None, p), [x]) = (f, args)
            && let [prefix @ .., tr, method] = p.segs.as_slice()
            && tr.name == "TryInto" && method.name == "try_into" && method.args.is_empty()
            && crate::program::std_convert_prefix(prefix)
            && let [crate::parse::GArg::Ty(written)] = tr.args.as_slice()
            && !self.prog.tdb.user.contains("TryInto")
            && let Some(array @ Ty::Array(..)) = self.parse_ty(written)
            && let (Some(&result), Some(&error)) = (self.prog.struct_index.get("Result"), self.prog.struct_index.get("TryFromSliceError"))
        {
            let source = self.expr(x);
            let slice = self.deref_expr(source);
            let root = self.find(slice);
            if matches!(self.shape[root as usize], Some(Shape::Slc(_) | Shape::Known(Ty::Slice(_)))) {
                let target = self.known(array);
                let error = self.known(Ty::Struct(error));
                return self.adt(result, vec![target, error]);
            }
        }
        // (`u16::try_from(x)` of a number or a char: `x.try_into()` into that integer type, as the lowering makes it, so
        // that a method of its value is the integer's (flate2's `(u16::try_from(n).expect(..)).to_le_bytes()`). Not
        // where the program implements TryFrom for that type)
        if let (Expr::Path(None, p), [x]) = (f, args) {
            if p.segs.len() == 2 && p.segs[1].name == "try_from" && p.segs.iter().all(|s| s.args.is_empty()) && self.prog.struct_index.contains_key("Result") {
                if let Some(t) = Ty::from_suffix(&p.segs[0].name).filter(|t| t.is_int()) {
                    if !self.prog.index.contains_key(&format!("{}::try_from", p.segs[0].name)) {
                        let r = self.method_call(x, "try_into", &vec![], &[], Default::default());
                        let rb = self.prog.struct_index["Result"];
                        let (tv, ev) = (self.known(t), self.var());
                        let want = self.adt(rb, vec![tv, ev]);
                        self.unify(r, want);
                        return r;
                    }
                }
            }
        }
        // (`u32::try_into(x)` / `TryInto::try_into(x)` / `std::convert::TryInto::try_into(x)`, std's TryInto with no
        // target written: `x.try_into()`, whose target the uses decide, as the lowering makes it)
        if let (Expr::Path(None, p), [x]) = (f, args)
            && !p.global
            && let [prefix @ .., owner, m] = p.segs.as_slice()
            && m.name == "try_into"
            && p.segs.iter().all(|s| s.args.is_empty())
            && !self.prog.user_traits.contains("TryInto")
            && self.prog.struct_index.contains_key("Result")
            && match prefix {
                [] => (self.edition >= 2021 || self.prog.use_names.contains("TryInto"))
                    && (owner.name == "TryInto" || Ty::from_suffix(&owner.name).is_some_and(|t| t.is_int())
                        && !self.prog.index.contains_key(&format!("{}::try_into", owner.name))),
                [root, module] => matches!(root.name.as_str(), "core" | "std") && module.name == "convert" && owner.name == "TryInto",
                _ => false,
            }
            // (not where the program implements TryInto itself, `impl TryInto<W> for u16`: x's type is not known here)
            && (owner.name != "TryInto"
                || !self.prog.index.iter().any(|(k, &i)| k.ends_with("::try_into") && self.prog.is_user_fn(i)))
        {
            // (`u32::try_into(5)`: Self is the written integer type, the literal's)
            let a = self.expr(x);
            if let Some(t) = Ty::from_suffix(&owner.name).filter(|t| t.is_int() && prefix.is_empty()) {
                let k = self.known(t);
                self.unify(a, k);
            }
            self.pre_recv = Some((x as *const Expr as usize, a));
            let r = self.method_call(x, "try_into", &vec![], &[], Default::default());
            self.pre_recv = None;
            return r;
        }
        // (`TryFrom::try_from(x)` of an integer, std's TryFrom with no target written: `x.try_into()` as well, as the
        // lowering makes it (png's `let len: usize = TryFrom::try_from(header.len)?`))
        if let (Expr::Path(None, p), [x]) = (f, args)
            && !p.global
            && let [prefix @ .., owner, m] = p.segs.as_slice()
            && owner.name == "TryFrom" && m.name == "try_from"
            && p.segs.iter().all(|s| s.args.is_empty())
            && !self.prog.user_traits.contains("TryFrom")
            && self.prog.struct_index.contains_key("Result")
            && crate::program::std_convert_prefix(prefix)
            && (!prefix.is_empty() || self.edition >= 2021 || self.prog.use_names.contains("TryFrom"))
        {
            let a = self.expr(x);
            self.pre_recv = Some((x as *const Expr as usize, a));
            if self.resolve(a).is_some_and(|t| t.is_int()) {
                let r = self.method_call(x, "try_into", &vec![], &[], Default::default());
                self.pre_recv = None;
                return r;
            }
        }
        // (`Into::<U>::into(x)` / `<S as Into<U>>::into(x)`: U, the target the trait's argument names (ruzstd's
        // `<NonZeroUsize as Into<usize>>::into(x) - 1`))
        if let (Expr::Path(q, p), [x]) = (f, args)
            && let [prefix @ .., tr, m] = p.segs.as_slice()
            && crate::program::std_convert_prefix(prefix)
            && tr.name == "Into" && m.name == "into" && m.args.is_empty()
            && let [crate::parse::GArg::Ty(u)] = tr.args.as_slice()
            && !self.prog.user_traits.contains("Into")
        {
            // (the qualified source is the argument's type: `<u8 as Into<usize>>::into(7)`'s literal is a u8)
            let a = self.expr(x);
            if let Some(q) = q.as_deref() {
                let s = self.ty_var(q);
                self.unify(a, s);
            }
            return self.ty_var(u);
        }
        // (`Into::into(x)`, also the closure a path value `Into::into` is made (`map_err(Into::into)`), of an x whose
        // type a where clause bounds with one `Into<X>`: X, as for `x.into()`; for an x not known yet, at the end of the
        // body (pred_intos): hyper-timeout's `connecting.await.map_err(Into::into)?` with `T::Error: Into<BoxError>`,
        // in an async block whose error type its `?`s decide)
        if let (Expr::Path(None, p), [x]) = (f, args)
            && let [prefix @ .., tr, m] = p.segs.as_slice()
            && crate::program::std_convert_prefix(prefix)
            && tr.name == "Into" && m.name == "into" && tr.args.is_empty() && m.args.is_empty()
            && !self.prog.user_traits.contains("Into") && !self.prog.user_traits.contains("From")
            && self.pred_into_bounds()
        {
            let a = self.expr(x);
            match self.resolve(a) {
                Some(t) => {
                    if let Some(target) = self.pred_into_target(t) {
                        return self.known(target);
                    }
                    // (the call as it is: its argument inferred once)
                    self.pre_recv = Some((x as *const Expr as usize, a));
                }
                None => {
                    let result = self.var();
                    self.pred_intos.push((a, result));
                    return result;
                }
            }
        }
        // (`From::from(x)`: std's `From<T>::from(T) -> Self`, whose Self the uses decide, `let r = From::from(v); Ok(r)`
        // (untrusted's read_bytes, #316). The prelude's From declares `fn from(t: Self) -> Self`, which would make it
        // x's own type)
        if let (Expr::Path(None, p), [x]) = (f, args) {
            let n = p.segs.len();
            if n >= 2
                && p.segs.iter().all(|s| s.args.is_empty())
                && p.segs[n - 2].name == "From"
                && p.segs[n - 1].name == "from"
                && (n == 2 || matches!(p.segs[0].name.as_str(), "std" | "core"))
                && !self.prog.user_traits.contains("From")
            {
                let xv = self.expr(x);
                // (an unsuffixed number's, `From::from(1.0)` with `let _: f32 = r` later: its own type, which the use
                // decides for both, as the identity From of a number)
                let unsuffixed = |t: &str| t.starts_with(|c: char| c.is_ascii_digit()) && !t.starts_with("0x") && !t.contains(['i', 'u', 'f']);
                let num_lit = |e: &Expr| match e {
                    Expr::Lit(l, _) => unsuffixed(l),
                    Expr::Unary(op, y, _) => op == "-" && matches!(&**y, Expr::Lit(l, _) if unsuffixed(l)),
                    _ => false,
                };
                if num_lit(x) {
                    return xv;
                }
                return self.var();
            }
        }
        // (`(u64::pow)(x, n)`: the call of the path, as the acg reads it)
        if let Expr::Paren(_) = f {
            let mut inner: &Expr = f;
            while let Expr::Paren(x) = inner {
                inner = x;
            }
            if matches!(inner, Expr::Path(..)) {
                return self.call(inner, args, expected);
            }
        }
        // (`u32::max_value()`: the integer type's `MAX`, #265)
        if let Some((t, _)) = crate::parse::int_bound_call(f, args) {
            return self.known(t);
        }
        if let (Expr::Path(None, path), [receiver, subscript]) = (f, args)
            && let Some(mutable) = self.prog.std_index_call(path)
        {
            let argument = self.expr(receiver);
            if self.resolve(argument).is_some_and(|ty| self.prog.std_index_receiver(ty, mutable)) {
                let indexed = self.index(receiver, subscript);
                return self.with(Shape::Ref(mutable, indexed));
            }
        }
        // (`std::clone::Clone::clone(&x)`, `std::fmt::Write::write_str(&mut s, ..)`: as the call its last two segments
        // make, `Clone::clone(&x)` (#153))
        if let Expr::Path(None, p) = f {
            if let Some(k) = self.prog.std_trait_path_skip(p) {
                let tail = Expr::Path(None, crate::parse::Path { call_origin: None, global: false, segs: p.segs[k..].to_vec(), pos: p.pos });
                // (kept to the end of the inference: the call records its callee's address, read after it)
                let ki = self.keep.len();
                self.keep.push(vec![tail]);
                let f: *const Expr = &self.keep[ki][0];
                // SAFETY: keep の要素は推論の終わりまで動かさない (外側の Vec が伸びても内側の要素は動かない)
                return self.call(unsafe { &*f }, args, expected);
            }
        }
        // (`Word::from_ne_bytes(b)`, Word an alias of a primitive: `u64::from_ne_bytes(b)`, #265)
        if let Expr::Path(None, p) = f {
            if let Some(np) = self.prog.prim_alias_path(p, self.env) {
                let ki = self.keep.len();
                self.keep.push(vec![Expr::Path(None, np)]);
                let f: *const Expr = &self.keep[ki][0];
                // SAFETY: as above
                return self.call(unsafe { &*f }, args, expected);
            }
        }
        // (`Scalar::<C>::from_uint(x)`, Scalar an alias of a projection: `<<C as Arith>::Scalar>::from_uint(x)`)
        if let Expr::Path(q, p) = f && let Some(path) = self.prog.projection_alias_path(q.as_deref(), p) {
            let ki = self.keep.len();
            self.keep.push(vec![path]);
            let f: *const Expr = &self.keep[ki][0];
            // SAFETY: as above
            return self.call(unsafe { &*f }, args, expected);
        }
        // `HashMap::from([(1, 2), ..])`: 配列を Vec<要素> として `from(Vec)` を呼ぶ (syn 版は `vec![..]` に書き換える)
        // (by std's path too, `std::collections::HashMap::from([..])`, which names the same type)
        if let (Expr::Path(None, p), [Expr::Array(es)]) = (f, args) {
            if let [prefix @ .., owner, m] = p.segs.as_slice()
                && m.name == "from"
                && matches!(owner.name.as_str(), "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap" | "LinkedList")
                && (prefix.is_empty() || crate::program::std_module_prefix(prefix.iter().map(|s| (s.name.as_str(), s.args.is_empty()))))
                && self.prog.struct_index.contains_key("Vec")
            {
                let el = self.var();
                self.no_record += 1;
                for x in es {
                    let v = self.expr(x);
                    self.unify(el, v);
                }
                self.no_record -= 1;
                let vb = self.prog.struct_index["Vec"];
                let vv = self.adt(vb, vec![el]);
                let callee = self.fn_by(p);
                return self.apply(callee, vec![vv], 0);
            }
        }
        // (the path alone is rewritten: the argument is inferred, and recorded, as itself, so the type checker's copy of
        // it takes its records, bstr's `std::borrow::Cow::from(BString::from(vec![7u8]))` the From impl of a Vec)
        if let (Expr::Path(None, p), [_]) = (f, args)
            && let Some(path) = self.prog.qualified_cow_from(p)
        {
            let ki = self.keep.len();
            self.keep.push(vec![Expr::Path(None, path)]);
            let short: *const Expr = &self.keep[ki][0];
            // SAFETY: as expr_kept's, keep's elements stay where they are until the inference ends
            return self.call(unsafe { &*short }, args, None);
        }
        // (and through a type parameter that is one of them, `X::from(a)` with `X: From<[T; N]>` and X a VecDeque<T>:
        // the array as a Vec of its elements, as the code generator moves it into one)
        if let (Expr::Path(None, p), [x]) = (f, args)
            && let [owner, m] = p.segs.as_slice()
            && m.name == "from"
            && let Some(&(_, Ty::Struct(sid))) = self.env.params.iter().find(|(g, _)| *g == owner.name)
            && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from)
            && matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap" | "LinkedList")
            && let Some(&vb) = self.prog.struct_index.get("Vec")
        {
            let v = self.expr(x);
            if let Some(Ty::Array(e, _)) = self.resolve(v) {
                let el = self.known(*e);
                let vv = self.adt(vb, vec![el]);
                let callee = self.fn_by(p);
                return self.apply(callee, vec![vv], 0);
            }
        }
        // (`Cow::m(c, ..)` of a `Cow<str>`, a `Cow<Path>` or another form the prelude has as a type of its own: that
        // type's method, as `c.m(..)` takes it, not `Cow<[T]>`'s, which the path names, as the type checker's call
        // (proptest's `Cow::into_owned(source_path.clone())` of a `Cow<Path>`, whose PathBuf was a Vec's)
        if let (Expr::Path(None, p), Some((first, rest))) = (f, args.split_first())
            && !p.global && let [owner, m] = p.segs.as_slice()
            && owner.name == "Cow" && m.name != "from" && owner.args.is_empty() && m.args.is_empty()
            && let Some(&cow) = self.prog.struct_index.get("Cow") && self.prog.is_prelude_cow_slice(cow)
        {
            let a = self.expr(first);
            let mut root = self.find(a);
            while let Some(Shape::Ref(_, inner)) = self.shape[root as usize] {
                root = self.find(inner);
            }
            let form = match self.shape[root as usize] {
                Some(Shape::Known(Ty::Struct(id)) | Shape::Adt(id, _, _)) => Some(self.prog.base_of(id)),
                _ => None,
            };
            self.pre_recv = Some((first as *const Expr as usize, a));
            if let Some(form) = form
                && matches!(self.prog.structs[form as usize].name.as_str(), "__CowStr" | "__CowSized" | "__CowOwned" | "__CowPath" | "__CowOsStr")
                && self.prog.self_method(form, &m.name).is_some()
            {
                let r = self.method_call(first, &m.name, &vec![], rest, Default::default());
                self.pre_recv = None;
                return r;
            }
        }
        // (`Cow::from(s)` of a `&str`, a `&String` or a String: std's `Cow<str>`, the prelude's `__CowStr`, as the type
        // checker's call rewrites it. The prelude's `Cow<T>` is `Cow<[T]>`, whose From impls take a slice or a Vec, so a
        // closure returning the call had no type: `.map(|s| Cow::from(s.trim()))`, and `.map(Cow::from)`, which ctors
        // writes as `|v| Cow::from(v)`)
        if let (Expr::Path(None, p), [x]) = (f, args)
            && !p.global && let [owner, m] = p.segs.as_slice()
            && owner.name == "Cow" && m.name == "from" && owner.args.is_empty() && m.args.is_empty()
            && let Some(&cow) = self.prog.struct_index.get("Cow") && self.prog.is_prelude_cow_slice(cow)
            && let Some(&cow_str) = self.prog.struct_index.get("__CowStr")
            && self.prog.std_method(cow_str, "from").is_some()
            // (not where the use wants a `Cow<[T]>`, whose From impls take the argument and reject a str:
            // `let v: Vec<Cow<[u8]>> = it.map(|s| Cow::from(s)).collect()`)
            && expected.is_none_or(|e| {
                let root = self.find(e);
                !matches!(self.shape[root as usize], Some(Shape::Known(Ty::Struct(id)) | Shape::Adt(id, ..)) if self.prog.base_of(id) == cow)
            })
        {
            let string = self.prog.struct_index.get("String").copied();
            // (and a struct only the str's Cow's `from` takes (percent-encoding's `From<PercentEncode<'a>> for Cow<'a,
            // str>` beside its `From<PercentDecode<'a>> for Cow<'a, [u8]>`), so a method of the call's value is the
            // str's (tonic's `Cow::from(percent_encode(..)).as_bytes()`))
            let takes = |prog: &Program, owner: &str, source: Ty| {
                let key = format!("{owner}::from");
                let group = prog.overloads.get(&key).cloned().or_else(|| prog.index.get(&key).map(|&i| vec![i]));
                group.is_some_and(|g| g.iter().any(|&c| {
                    let sig = &prog.sigs[c as usize];
                    sig.params.len() == 1 && prog.match_ty_exact(sig.params[0], source, &mut vec![None; sig.generics.len()])
                }))
            };
            let prog = self.prog;
            let str_like = |t: Ty| match t {
                Ty::Ref(false, Ty::Str) => true,
                Ty::Struct(id) | Ty::Ref(false, &Ty::Struct(id)) if Some(id) == string => true,
                Ty::Struct(_) => !takes(prog, "Cow", t) && takes(prog, "__CowStr", t),
                _ => false,
            };
            // (a literal, a local, or a reference to or through one: read without inferring it, so that one of
            // another type takes the call's own path)
            fn plain(me: &mut Inf<'_>, x: &Expr) -> Option<Option<Ty>> {
                match crate::program::strip_parens(x) {
                    Expr::Lit(t, _) => t.starts_with('"').then_some(Some(Ty::Ref(false, intern(Ty::Str)))),
                    Expr::Path(None, xp) if xp.segs.len() == 1 && xp.segs[0].args.is_empty() => {
                        let v = me.lookup(&xp.segs[0].name)?;
                        Some(me.resolve(v))
                    }
                    Expr::Ref(false, inner) => Some(plain(me, inner)?.map(|t| Ty::Ref(false, intern(t)))),
                    Expr::Unary(op, inner, _) if op == "*" => Some(match plain(me, inner)? {
                        Some(Ty::Ref(_, t)) => Some(*t),
                        _ => None,
                    }),
                    _ => None,
                }
            }
            match plain(self, x) {
                Some(Some(t)) if str_like(t) => {
                    self.expr(x);
                    return self.known(Ty::Struct(cow_str));
                }
                Some(_) => {}
                None => {
                    let value = self.expr(x);
                    if self.resolve(value).is_some_and(str_like) {
                        return self.known(Ty::Struct(cow_str));
                    }
                    // (of another type: the call of the value, by a name bound to it, which the call's own path reads)
                    let mut name = p.segs[0].clone();
                    name.name = "\u{0}cow_from".into();
                    name.text = name.name.clone();
                    let mut local = p.clone();
                    local.segs = vec![name];
                    self.scopes.push(vec![(local.segs[0].name.clone(), value)]);
                    let call = Expr::Call(Box::new(f.clone()), vec![Expr::Path(None, local)]);
                    let result = self.expr_kept(call, false);
                    self.scopes.pop();
                    return result;
                }
            }
        }
        // `Vec::from(x)`: a Vec of x's elements (an array's or a slice's, through references, or a Vec's), or of u8s
        // (a `&str` / a String), as the code generator rewrites it
        if let (Expr::Path(None, p), [x]) = (f, args) {
            if p.segs.len() == 2 && p.segs[0].name == "Vec" && p.segs[1].name == "from" && self.prog.struct_index.contains_key("Vec") && self.fn_by(p).is_none() {
                let v = self.vec_from(x);
                // (`Vec::<u8>::from([1, 2])`: the turbofish's elements)
                if let Some(crate::parse::GArg::Ty(t)) = p.segs[0].args.first() {
                    let el = self.elem_of(v);
                    let tv = self.ty_var(t);
                    if let Some(el) = el {
                        self.unify(el, tv);
                    }
                }
                return v;
            }
        }
        // (`mem::size_of::<T>()` / `align_of` / `size_of_val(&x)`: usize, the code generator's intrinsics, so a literal
        // beside them (`3 + mem::size_of::<Foo>()`) is a usize too)
        if let Expr::Path(None, p) = f {
            let last = p.segs.last().map(|s| s.name.as_str());
            let mem_path = p.segs.len() == 1 || p.segs.iter().rev().nth(1).is_some_and(|s| s.name == "mem");
            if mem_path && matches!(last, Some("size_of" | "align_of" | "size_of_val" | "align_of_val" | "size_of_val_raw" | "align_of_val_raw")) && self.fn_by_name_absent(p) {
                for a in args {
                    self.expr(a);
                }
                return self.known(Ty::Usize);
            }
        }
        // (`TypeId::of::<T>()` / `any::type_name::<T>()`: a TypeId / a `&'static str`, which the code generator makes,
        // so a closure that returns one has its type: `|| TypeId::of::<T>()`)
        if let Expr::Path(None, p) = f
            && args.is_empty()
            && let [.., owner, last] = p.segs.as_slice()
            && matches!(last.args.as_slice(), [crate::parse::GArg::Ty(_)])
        {
            if last.name == "of" && owner.name == "TypeId" && owner.args.is_empty()
                && let Some(&id) = self.prog.struct_index.get("TypeId")
                && self.prog.struct_item.get(id as usize).is_some_and(|&i| i >= self.prog.prelude_from)
            {
                return self.known(Ty::Struct(id));
            }
        }
        if let Expr::Path(None, p) = f
            && args.is_empty()
            && let Some(last) = p.segs.last()
            && last.name == "type_name"
            && matches!(last.args.as_slice(), [crate::parse::GArg::Ty(_)])
            && (p.segs.len() == 1 || p.segs[p.segs.len() - 2].name == "any")
            && !self.prog.index.contains_key("type_name")
        {
            return self.known(Ty::Ref(false, intern(Ty::Str)));
        }
        // (`slice::from_raw_parts(p, n)` / `_mut` (`ptr::slice_from_raw_parts` too): a slice of p's pointee, so a
        // `p.cast()` without a turbofish points to what the use wants: hashbrown's
        // `slice::from_raw_parts_mut(self.ctrl.as_ptr().cast(), n)` of a `&mut [MaybeUninit<Tag>]`. And
        // `ptr::null::<T>()` likewise supplies the pointee for a method such as `wrapping_add`.
        // A dangling pointer or a pointer reconstructed from an address can infer the pointee from uses.
        if let Expr::Path(None, p) = f {
            let last = p.segs.last().map(|s| s.name.as_str()).unwrap_or("");
            let in_ptr = p.segs.len() == 1 || p.segs.iter().rev().nth(1).is_some_and(|s| s.name == "ptr");
            let in_slice = p.segs.len() == 1 || p.segs.iter().rev().nth(1).is_some_and(|s| s.name == "slice");
            let raw = matches!(last, "slice_from_raw_parts" | "slice_from_raw_parts_mut") && in_ptr;
            if (raw || (matches!(last, "from_raw_parts" | "from_raw_parts_mut") && in_slice)) && args.len() == 2 && self.fn_by_name_absent(p) {
                let m = last.ends_with("_mut");
                let e = self.var();
                let pv = self.with(crate::solver::Shape::Ptr(m, e));
                let av = self.expr(&args[0]);
                self.unify(av, pv);
                let nv = self.expr(&args[1]);
                let u = self.known(Ty::Usize);
                self.unify(nv, u);
                let sl = self.with(crate::solver::Shape::Slc(e));
                return if raw { self.with(crate::solver::Shape::Ptr(m, sl)) } else { self.with(crate::solver::Shape::Ref(m, sl)) };
            }
            // (`str::from_utf8_unchecked(b)` / `_mut`: the bytes as text, so what gives b its type is this call:
            // uuid's `let b = slice::from_raw_parts_mut(p.cast(), n); str::from_utf8_unchecked_mut(b)`)
            if matches!(last, "from_utf8_unchecked" | "from_utf8_unchecked_mut") && args.len() == 1
                && (p.segs.len() == 1 || p.segs.iter().rev().nth(1).is_some_and(|s| s.name == "str"))
                && (p.segs.len() != 1 || self.lookup(last).is_none())
                && self.fn_by(p).is_none_or(|id| {
                    self.prog.names[id as usize] == "__core_from_utf8_unchecked_mut"
                        && self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.prelude_from)
                })
            {
                let m = last.ends_with("_mut");
                let av = self.expr(&args[0]);
                let bv = self.known(Ty::Ref(m, intern(Ty::Slice(intern(Ty::U8)))));
                self.unify(av, bv);
                return self.known(Ty::Ref(m, intern(Ty::Str)));
            }
            // (with or without a turbofish: `let ok: Zst = *ptr::null();` takes the pointee from the use)
            let null = matches!(last, "null" | "null_mut") && args.is_empty() && p.segs.last().is_some_and(|s| {
                s.args.is_empty() || matches!(s.args.first(), Some(GArg::Ty(t)) if !matches!(t, PTy::Infer))
            })
                && (p.segs.len() != 1 || self.lookup(last).is_none())
                && self.prog.fn_by_p(&PPath::of(p), self.env.self_sid).is_none();
            if (null || matches!(last, "without_provenance" | "without_provenance_mut" | "with_exposed_provenance" | "with_exposed_provenance_mut" | "dangling" | "dangling_mut"))
                && in_ptr && self.fn_by_name_absent(p)
            {
                for a in args {
                    let av = self.expr(a);
                    let u = self.known(Ty::Usize);
                    self.unify(av, u);
                }
                let e = match p.segs.last().and_then(|s| s.args.first()) {
                    Some(crate::parse::GArg::Ty(t)) => self.ty_var(t),
                    _ => self.var(),
                };
                return self.with(crate::solver::Shape::Ptr(last.ends_with("_mut"), e));
            }
        }
        if let (Expr::Path(None, path), [arg]) = (f, args)
            && let Some((input, output)) = self.prog.signedness_cast_path(path)
        {
            let value = self.expr(arg);
            let ty = self.known(input);
            self.unify(value, ty);
            return self.known(output);
        }
        if let Expr::Path(None, path) = f
            && let Some((input, _, _)) = self.prog.unchecked_integer_path(path)
        {
            let ty = self.known(input);
            for arg in args {
                let value = self.expr(arg);
                self.unify(value, ty);
            }
            return ty;
        }
        // (`Self::from(block_size)` in an impl for a number, and `T::from(byte)` in a generic fn whose T is a number
        // here, are that number's `from`: cipher's `impl SeekNum for i32 { .. let bs = Self::from(block_size); .. }` and
        // cmov's `fn word_to_slice<T: From<u8> + ..>` (`*o |= T::from(byte) << (i * 8)`), beside the prelude's
        // `From<NonZero<i32>>`, which took the u8 as a NonZero. Only where every `from` of the number is a prelude From:
        // not num-traits' `T::from(BITS)` with `T: PrimInt`, NumCast's)
        let self_num = match (f, args) {
            (Expr::Path(None, p), [_]) if p.segs.len() == 2 && p.segs[1].name == "from" && p.segs.iter().all(|s| s.args.is_empty()) => {
                let g = p.segs[0].name.as_str();
                let inst = if g == "Self" { self.env.self_ty } else { self.env.params.iter().rev().find(|(n, _)| n == g).map(|p| p.1) };
                inst.filter(|t| t.is_int() || t.is_float()).map(|t| self.prog.tn(t)).filter(|n| self.prelude_only_from(n)).map(|n| {
                    let mut q = p.clone();
                    q.segs[0].name = n;
                    Expr::Path(None, q)
                })
            }
            _ => None,
        };
        let fq = self_num.as_ref().unwrap_or(f);
        // (`usize::from(byte)` beside a `From` impl of the program's or the prelude's for usize (its
        // `From<NonZero<usize>>`): a local that is a number, an integer literal's variable included, is the widening
        // cast still, so a later use fixes the literal's type (regex-automata's `for byte in 0..=255 {
        // map[usize::from(byte)]; DebugByte(byte) }`, byte a u8), as the type checker's num_arg)
        let num_arg = match (fq, args) {
            (Expr::Path(None, p), [Expr::Path(None, x)])
                if p.segs.len() == 2 && p.segs[1].name == "from" && x.segs.len() == 1 && x.segs[0].args.is_empty()
                    && Ty::prim(&p.segs[0].name).is_some_and(|t| t.is_int() || t.is_float()) =>
            {
                self.lookup(&x.segs[0].name).is_some_and(|v| {
                    let r = self.find(v) as usize;
                    match self.shape[r] {
                        Some(Shape::Known(a)) => a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char),
                        None => self.int_lit[r] || self.float_lit[r],
                        _ => false,
                    }
                })
            }
            _ => false,
        };
        // (and an argument of another form, `usize::from(buffer[0])` (block-buffer), where every `from` of the number is
        // one of the prelude's `From` impls (its `From<NonZero<usize>>`, which the program names): the call is the number
        // whichever impl the argument's type chooses, so the argument is left to its own type, as a cast's. The impl
        // indexed first's parameter made it a NonZero. The type checker chooses by that type (prim_method_call's num_arg),
        // a number's being the widening cast)
        let num_arg = num_arg
            || matches!((fq, args), (Expr::Path(None, p), [arg])
                if p.segs.len() == 2 && p.segs[1].name == "from" && p.segs.iter().all(|s| s.args.is_empty())
                    && !matches!(arg, Expr::Path(..))
                    && Ty::prim(&p.segs[0].name).is_some_and(|t| t.is_int() || t.is_float())
                    && self.prelude_only_from(&p.segs[0].name));
        if let Some(x) = self.prim_method_call(fq, args, num_arg) {
            // A default method's parameters can depend on the trait's
            // arguments even when the receiver is inferred later.
            if self.user && args.len() > 1 && let Expr::Path(None, p) = fq
                && let [tr, method] = p.segs.as_slice()
                && self.prog.tdb.user.contains(&tr.name)
                && let Some(&count) = self.prog.trait_ngen.get(&tr.name) && count > 1
                && let Some(&id) = self.prog.traits.get(&tr.name).into_iter().flatten().find(|&&id| {
                    let sig = &self.prog.sigs[id as usize];
                    sig.has_self && sig.has_body && sig.params.len() == args.len() && sig.params[0] == Ty::Param(0)
                        && sig.generics.len() == count && sig.ret == Ty::Unit
                        && self.prog.names[id as usize].rsplit("::").next() == Some(method.name.as_str())
                })
            {
                let vars = args.iter().map(|arg| self.expr(arg)).collect();
                self.pending_trait_calls.push((id, vars));
                return self.known(Ty::Unit);
            }
            // (`A::get(&&s)` of a trait with an impl for references: the method call it becomes is A's, which
            // ref_impl_method keeps to (as the code generator's explicit_traits))
            // (and of one of two traits that declare the method, `a::A::get(&s)` of an s that B gives a `get` too: the
            // method of the trait written (method_call_rest))
            if let Expr::Path(None, p) = f
                && let two_traits = p.segs.last().is_some_and(|m| self.prog.multi_trait_methods.contains(m.name.as_str()))
                && (two_traits || !self.prog.ref_dispatch.is_empty())
            {
                let pp = PPath::of(p);
                let q = self.prog.strip_mods_p(&pp).unwrap_or(pp);
                if let [tr, m] = q.segs.as_slice()
                    && (self.prog.ref_impls_of.contains_key(tr.name.as_str()) || two_traits && self.prog.user_traits.contains(tr.name.as_str()))
                {
                    self.named_trait = Some((m.name.clone(), tr.name.clone()));
                }
            }
            // (`Clone::clone(&w)` of std's trait beside the type's own `clone`: std's)
            if let Expr::Path(None, p) = f && let [.., tr, method] = p.segs.as_slice()
                && self.prog.std_path_beside_namesake(&tr.name, &method.name)
            {
                self.named_trait = Some((method.name.clone(), tr.name.clone()));
            }
            // (`u16::to_le_bytes(a)` / `u8::leading_zeros(t.0)` of an integer literal's value (`let a = 3;`): the
            // path's type, as the method's `self` makes it in rustc. The method call made of the path has the receiver's
            // own type, which left the literal i32: fax's `let (typ_num, val) = match val { Short(n) => (3, n as u32), ..
            // }; u16::to_le_bytes(typ_num)` was a mismatch, and `u8::leading_zeros(a)` of `let a = 1;` counted an i32's
            // zeros, 31. And of a value whose type nothing gave yet: `|x| u8::count_ones(x)`, `"5".parse().unwrap()` or
            // `Default::default()`, a u8 too, not a closure's i32 of `f(3)`. Not an integer literal's value given to a
            // float's method, E0308. The receiver's value is bound to a name the method call reads, as `\0cow_from` above)
            if let (Expr::Path(None, p), Expr::MethodCall(recv, method, tf, rest, at)) = (fq, &x)
                && let [owner, _] = p.segs.as_slice()
                && owner.args.is_empty()
                && let Some(t) = Ty::prim(&owner.name).filter(|t| t.is_int() || t.is_float())
                && !matches!(crate::program::strip_parens(recv), Expr::Cast(..))
                && let Some(receiver) = args.first()
            {
                // (the argument as written, which the records outlive: not its copy in x)
                let value = self.expr(receiver);
                let r = self.find(value) as usize;
                if self.shape[r].is_none() && !(t.is_int() && self.float_lit[r] || t.is_float() && self.int_lit[r]) {
                    let k = self.known(t);
                    self.unify(value, k);
                }
                let mut name = owner.clone();
                name.name = "\u{0}prim_recv".into();
                name.text = name.name.clone();
                let local = Path { call_origin: None, global: false, segs: vec![name], pos: p.pos };
                self.scopes.push(vec![(local.segs[0].name.clone(), value)]);
                let call = Expr::MethodCall(Box::new(Expr::Path(None, local)), method.clone(), tf.clone(), rest.clone(), *at);
                self.pos_record += 1;
                let v = self.expr_kept(call, false);
                self.pos_record -= 1;
                self.scopes.pop();
                return v;
            }
            self.pos_record += 1;
            let v = self.expr_kept(x, false);
            self.pos_record -= 1;
            return v;
        }
        if let Expr::Path(q, p) = f {
            // `S::default()` / `<S>::default()`: S
            if args.is_empty() && p.segs.last().is_some_and(|s| s.name == "default") {
                let pp = PPath::of(p);
                let k = match self.prog.strip_mods_p(&pp) {
                    Some(t) => p.segs.len() - t.segs.len(),
                    None => 0,
                };
                let rest = &p.segs[k..];
                if q.is_none()
                    && let Some((pattern, arity)) = self.prog.inferred_alias_self(p, self.env, self.edition)
                    && self.fn_by(p).is_none_or(|id| {
                        let sig = &self.prog.sigs[id as usize];
                        sig.trait_of.as_deref() == Some("Default") || sig.impl_trait.as_deref() == Some("Default")
                    })
                {
                    return self.known_g(pattern, &mut vec![None; arity]);
                }
                // The prelude uses different types for Cow<str> and Cow<[T]>.
                // A bare Cow::default() takes its representation from later uses.
                if q.is_none() && let [owner, _] = rest && owner.name == "Cow" && owner.args.is_empty()
                    && self.prog.struct_index.get("Cow").is_some_and(|&sid| self.prog.is_prelude_cow_slice(sid))
                {
                    let result = self.var();
                    self.cow_defaults.push(result);
                    return result;
                }
                // `Store::default()` is a value expression, so omitted type arguments can be inferred.
                if q.is_none()
                    && let [owner, method] = rest
                    && owner.args.is_empty() && method.args.is_empty()
                    && let Some(base) = self.prog.bare_default_base(&owner.name).or_else(|| {
                        let base = *self.prog.struct_index.get(&owner.name)?;
                        (!self.prog.structs[base as usize].generics.is_empty()
                            && self.prog.impl_selfs.contains_key(&(base, "Copy".to_owned()))).then_some(base)
                    })
                    && self.fn_by(p).is_none_or(|id| {
                        let sig = &self.prog.sigs[id as usize];
                        sig.trait_of.as_deref() == Some("Default") || sig.impl_trait.as_deref() == Some("Default")
                    })
                {
                    let count = self.prog.structs[base as usize].generics.len();
                    let args = (0..count).map(|_| self.var()).collect();
                    return self.adt(base, args);
                }
                let ty: Option<PTy> = match q {
                    Some(t) => Some((**t).clone()),
                    None if rest.len() == 2 && rest[0].name != "Default" => {
                        Some(PTy::Path(None, Path { call_origin: None, global: false, segs: vec![rest[0].clone()], pos: Default::default() }))
                    }
                    None => None,
                };
                if let Some(t) = ty.and_then(|t| self.parse_ty(&t)).filter(|&t| !self.prog.has_param(t)) {
                    return self.known(t);
                }
            }
            if q.is_none() {
                let segs = &p.segs;
                if segs.len() == 2 && args.len() == 1 && matches!(segs[1].name.as_str(), "from_le_bytes" | "from_be_bytes" | "from_ne_bytes") {
                    if let Some(t) = self.prog.numeric_associated_owner(&segs[0].name, self.clo_root.map(|r| r.0)) {
                        let a = self.expr(&args[0]);
                        let n = self.prog.size_align(t).0;
                        let k = self.known(Ty::Array(intern(Ty::U8), n));
                        self.unify(a, k);
                        return self.known(t);
                    }
                }
                // `u32::from_be(x)` / `from_le`
                if segs.len() == 2 && args.len() == 1 && matches!(segs[1].name.as_str(), "from_be" | "from_le") {
                    if let Some(t) = Ty::prim(&segs[0].name).filter(|t| t.is_int()) {
                        let a = self.expr(&args[0]);
                        let k = self.known(t);
                        self.unify(a, k);
                        return self.known(t);
                    }
                }
                // `core::arch::wasm32`'s SIMD intrinsics (`f32x4_add(a, b)`; acg lowers them in place)
                let last = &segs[segs.len() - 1].name;
                // (not a local of that name (a closure, a fn pointer), nor the program's function)
                let local = ident(p).is_some_and(|id| self.lookup(id).is_some());
                let arch = crate::simd_sig::arch_path(segs[..segs.len() - 1].iter().map(|s| s.name.as_str()), last);
                // (nor a tuple struct or variant of the program's: `struct f32x4(u64, u64, u64, u64)`)
                let ctor = self.variant_by(p).is_some() || self.struct_by(p).is_some();
                // (nor a constant or static of the program's: `const _mm_add_ps: fn(i32, i32) -> i32 = add;`)
                let konst = segs.len() == 1 && self.prog.const_index.contains_key(last.as_str());
                if crate::simd_sig::maybe_simd(last) && arch && !local && !ctor && !konst && self.fn_by(p).is_none() {
                    // (an x86 immediate, `_mm256_extract_epi64(v, 0)`'s lane, is the call's last argument and no
                    // parameter of the signature: acg takes it as a constant)
                    if let Some((ps, r)) = crate::simd_sig::simd_sig(last)
                        .filter(|(ps, _)| ps.len() == args.len() || (ps.len() + 1 == args.len() && crate::simd_sig::x86_split(last).is_some()))
                    {
                        if ps.len() < args.len() {
                            self.expr(&args[ps.len()]);
                        }
                        for (a, k) in args.iter().zip(ps) {
                            let av = self.expr(a);
                            match k {
                                crate::simd_sig::SArg::V(w) => {
                                    let kv = self.known(Ty::Vec(w));
                                    self.unify(av, kv);
                                }
                                crate::simd_sig::SArg::S(t) => {
                                    let kv = self.known(t);
                                    self.unify(av, kv);
                                }
                                crate::simd_sig::SArg::R(t) => {
                                    let kv = self.known(Ty::Ref(false, intern(t)));
                                    self.unify(av, kv);
                                }
                                // Infer the pointee of `p.cast()` or `p as *const _` from its use, including
                                // through a local. Keep the argument's mutability for coercion checking in acg.
                                crate::simd_sig::SArg::P(t, _) => {
                                    let root = self.find(av);
                                    if let Some(Shape::Ptr(_, pointee)) = self.shape[root as usize] {
                                        let i = self.find(pointee);
                                        if self.shape[i as usize].is_none() {
                                            let kv = self.known(t);
                                            self.unify(i, kv);
                                        }
                                    }
                                }
                            }
                        }
                        return self.known(r);
                    }
                }
                // `f64::from_bits(u)`
                if segs.len() == 2 && args.len() == 1 && segs[1].name == "from_bits" && matches!(segs[0].name.as_str(), "f64" | "f32") {
                    let a = self.expr(&args[0]);
                    let k = self.known(if segs[0].name == "f64" { Ty::U64 } else { Ty::U32 });
                    self.unify(a, k);
                    return self.known(if segs[0].name == "f64" { Ty::F64 } else { Ty::F32 });
                }
                if let Some((sid, vi)) = self.variant_by(p) {
                    let expected_type = expected.and_then(|value| self.resolve(value));
                    // (a local nothing has typed yet: a closure's parameter its calls type later)
                    if let [argument] = args
                        && expected_type.is_none_or(|ty| self.prog.has_param(ty))
                        && segs.iter().all(|seg| seg.args.is_empty())
                        && self.prog.is_prelude_cow_slice(self.prog.base_of(sid))
                        && let Expr::Path(None, local) = crate::program::strip_parens(argument)
                        && let [name] = local.segs.as_slice()
                        && name.args.is_empty()
                        && let Some(value) = self.lookup(&name.name)
                        && !self.is_path(value)
                        && {
                            let root = self.find(value) as usize;
                            self.shape[root].is_none() && !self.int_lit[root] && !self.float_lit[root]
                        }
                    {
                        let value = self.expr(argument);
                        let result = self.var();
                        if let Some(expected) = expected {
                            self.unify(result, expected);
                        }
                        self.cow_open_args.push((result, value, vi));
                        return result;
                    }
                    let sid = self.prog.specialized_cow_variant(sid, expected_type).or_else(|| {
                        let path_cow = self.prog.path_cow_constructor(sid)?;
                        if let [argument] = args
                            && expected_type.is_none_or(|ty| self.prog.has_param(ty))
                            && self.prog.structs[sid as usize].variants[vi].name == "Borrowed"
                            && segs.iter().all(|seg| seg.args.is_empty())
                            && self.path_value(argument)
                        {
                            return Some(path_cow);
                        }
                        None
                    }).unwrap_or(sid);
                    // An unannotated collect can produce String or Vec. The Cow's uses decide which field it is.
                    if let [argument] = args
                        && let Expr::MethodCall(_, method, types, values, _) = crate::program::strip_parens(argument)
                        && method == "collect" && types.is_empty() && values.is_empty()
                        && p.segs.iter().all(|seg| seg.args.is_empty())
                        && self.prog.struct_index.get("Cow") == Some(&self.prog.base_of(sid))
                        && self.prog.struct_index.contains_key("__CowStr")
                        && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&item| item >= self.prog.std_items_from)
                        && self.prog.structs[sid as usize].variants[vi].name == "Owned"
                    {
                        let collection = self.expr(argument);
                        let result = self.var();
                        if let Some(expected) = expected {
                            self.unify(result, expected);
                        }
                        self.cow_collects.push((result, collection, vi));
                        return result;
                    }
                    // (`Cow::Borrowed(name)` of a closure's parameter that only a later call types, target-lexicon's
                    // `let darwin_version = |name, target| .. Cow::Borrowed(name)` called with a `&'static str`:
                    // which of the prelude's Cows it is waits for what the uses make of it or of the argument)
                    if let [argument] = args
                        && segs.iter().all(|seg| seg.args.is_empty())
                        && expected_type.is_none_or(|ty| self.prog.has_param(ty))
                        && self.prog.is_prelude_cow_slice(self.prog.base_of(sid))
                        && self.prog.structs[sid as usize].variants[vi].name == "Borrowed"
                        && let Expr::Path(None, path) = crate::program::strip_parens(argument)
                        && let Some(local) = ident(path).and_then(|name| self.lookup(name))
                        && self.resolve(local).is_none()
                    {
                        let argument = self.expr(argument);
                        let result = self.var();
                        if let Some(expected) = expected {
                            self.unify(result, expected);
                        }
                        self.cow_borrows.push((result, argument, vi, sid));
                        return result;
                    }
                    let xs = self.tuple_ctor_args(p, sid, Some(vi), expected, args);
                    let sid = if self.prog.struct_index.get("Cow") == Some(&self.prog.base_of(sid)) {
                        let infer_sized = self.variant_turbofish(p, sid).is_none_or(|t| self.prog.has_param(t));
                        xs.first().and_then(|&(_, arg)| self.resolve(arg))
                            .and_then(|arg| self.prog.cow_variant_from_arg(sid, vi, expected_type, arg, infer_sized))
                            .unwrap_or(sid)
                    } else {
                        sid
                    };
                    // Preserve the borrowed Path behind Some even after its type erases to &str.
                    let nested = if self.prog.track_path_values && xs.len() == 1
                        && self.prog.struct_index.get("Option") == Some(&self.prog.base_of(sid))
                    {
                        self.path_values.get(&xs[0].1).and_then(|path| path.wrap(PathWrapper::Option))
                    } else { None };
                    let v = self.adt_ctor(sid, Some(vi), xs);
                    if let Some(path) = nested { self.path_values.insert(v, path); }
                    // A variant selected through Self constructs the enclosing impl's
                    // instance, even when its fields do not use every type parameter.
                    if let [owner, _] = segs.as_slice()
                        && owner.name == "Self"
                        && let Some(ty) = self.env.self_ty
                    {
                        let fixed = self.known(ty);
                        self.unify(v, fixed);
                    }
                    // Both an explicit turbofish and a concrete type alias
                    // name the full instance, even for fields absent from
                    // this variant (e.g. the error type of Element::Ok).
                    if p.segs.iter().any(|s| !s.args.is_empty()) {
                        if let Some(t) = self.variant_turbofish(p, sid) {
                            self.unify_written(v, t);
                        }
                    } else if p.segs.len() >= 2
                        && let Some((ty @ Ty::Struct(alias), _)) = self.concrete_alias_owner(p)
                        && self.prog.base_of(alias) == self.prog.base_of(sid)
                    {
                        self.unify_written(v, ty);
                    }
                    return v;
                }
                let local = ident(p).is_some_and(|id| self.lookup(id).is_some());
                if !local && self.fn_by(p).is_none() {
                    let plain = self.struct_by(p);
                    if let Some(sid) = plain.or_else(|| self.struct_by_turbofish(p)) {
                        let xs = self.tuple_ctor_args(p, sid, None, expected, args);
                        let v = self.adt_ctor(sid, None, xs);
                        // (`SomeStruct::<&u32>(&c)`: the instance the turbofish writes)
                        if plain.is_none() {
                            if let Some(t) = self.variant_turbofish(p, sid) {
                                self.unify_written(v, t);
                            }
                        }
                        return v;
                    }
                }
            }
        }
        // (`<_ as Bazoom<&u32>>::method(a, &b, c)`: the trait's arguments a qualified path writes are the trait's
        // parameters after Self (a const one's left out), and an argument of a parameter they give is of that type)
        // (a fn of a trait the program implements for a slice or an array, `<[T] as Cowable>::borrowed_from_parts(p, m)`
        // or, in metrics' `impl<T: Clone> Cowable for [T]`, `Self::borrowed_from_parts(p, m)`: the impl's, its type
        // parameters the owner's, so that its `*const [T]`'s `as_ref().unwrap().to_vec()` is the slice's)
        if let Expr::Path(q, p) = f
            && let [owner, member] = p.segs.as_slice()
            && !p.global && owner.args.is_empty() && member.args.is_empty()
            && let Some(st @ (Ty::Slice(_) | Ty::Array(..))) = match q {
                Some(q) => self.parse_ty(q),
                None if owner.name == "Self" && self.env.self_sid.is_none() => self.env.self_ty,
                None => None,
            }
            && let Some(id) = self.prog.prim_method(st, &member.name)
            && let sig = &self.prog.sigs[id as usize]
            && !sig.has_self && sig.params.len() == args.len()
            && sig.impl_trait.as_deref().is_some_and(|tr| q.is_none() || tr == owner.name)
            && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|item| item < self.prog.prelude_from)
        {
            let arguments = args.iter().map(|a| self.expr(a)).collect();
            return self.apply_with(Some(id), arguments, 0, Some(st), Vec::new());
        }
        if let Expr::Path(Some(q), p) = f {
            if let [tseg, mseg] = p.segs.as_slice() {
                let decl = self.prog.traits.get(&tseg.name).and_then(|ds| ds.iter().copied().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(mseg.name.as_str())));
                // In a closure inside an impl, a qualified call can supply
                // the return type even if its argument is still unknown.
                if tseg.args.is_empty() && mseg.args.is_empty()
                    && let Some(owner @ Ty::Struct(sid)) = self.parse_ty(q)
                    && !self.prog.has_param(owner)
                    && let Some(id) = self.prog.method(sid, &mseg.name)
                    && let sig = &self.prog.sigs[id as usize]
                    && !sig.has_self && sig.self_ty == Some(owner) && sig.generics.is_empty()
                    && sig.impl_trait.as_deref() == Some(tseg.name.as_str())
                    && sig.params.len() == args.len()
                {
                    let arguments = args.iter().map(|a| self.expr(a)).collect();
                    return self.apply(Some(id), arguments, 0);
                }
                let defaulted = self.prog.has_trait_type_defaults(&tseg.name) && self.prog.user_traits.contains(&tseg.name);
                if let (Some(d), false) = (decl, tseg.args.is_empty() && !defaulted) {
                    let sig = &self.prog.sigs[d as usize];
                    let mut sol: Vec<Option<Ty>> = vec![None; sig.generics.len()];
                    let known = |t: Ty| !self.prog.has_param(t);
                    if let (Some(s0), Some(t)) = (sol.first_mut(), self.parse_ty(q).filter(|&t| known(t))) {
                        *s0 = Some(t);
                    }
                    let tys = tseg.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None });
                    for (k, t) in tys.enumerate() {
                        if sig.generics.get(1 + k).is_some_and(|g| g.1.iter().any(|b| b == "__const")) {
                            continue;
                        }
                        if let (Some(x), Some(t)) = (sol.get_mut(1 + k), self.parse_ty(t).filter(|&t| known(t))) {
                            *x = Some(t);
                        }
                    }
                    // (the defaults of the parameters that are not written)
                    if defaulted && let Some(subject) = sol.first().copied().flatten()
                        && let given = tseg.args.iter().filter(|a| matches!(a, GArg::Ty(_) | GArg::Const(_))).count()
                        && let Some(mut all) = sol.get(1..=given).and_then(|known| known.iter().copied().collect::<Option<Vec<_>>>())
                        && self.prog.fill_trait_type_defaults(&tseg.name, subject, &mut all).is_ok()
                    {
                        sol.iter_mut().skip(1).zip(all).for_each(|(x, t)| *x = Some(t));
                    }
                    // (also where only const arguments are written, for a result that names no parameter)
                    if (sol.iter().skip(1).any(|x| x.is_some()) || sol.first().is_some_and(Option::is_some) && !self.prog.has_param(sig.ret))
                        && sig.params.len() == args.len()
                    {
                        let (ps, ret) = (sig.params.clone(), sig.ret);
                        // (Self's associated types of the impl these trait arguments select, where they are all known,
                        //  in the parameters as in the result)
                        let prog = self.prog;
                        let count = prog.trait_ngen.get(&tseg.name).copied().unwrap_or(0);
                        let all: Option<Vec<Ty>> = match sol.get(..count) {
                            Some(head) if count > 1 && head.iter().all(Option::is_some) => {
                                Some((0..sol.len()).map(|i| sol[i].unwrap_or(Ty::Param(i as u8))).collect())
                            }
                            _ => None,
                        };
                        let subst = |t: Ty| match &all {
                            Some(args) => prog.subst_self_projections(t, args, &tseg.name, &args[1..count]),
                            None => prog.partial_subst(t, &sol),
                        };
                        let avs: Vec<u32> = args.iter().map(|a| self.expr(a)).collect();
                        // (the fn's own parameters that the result names are open: `let (xs, ys) = <K as Tr<u8>>::items(x)`
                        //  of a `fn items<T>(..) -> (&[T], ..)` has the T that the uses of xs tell)
                        if all.is_some() && mseg.args.is_empty() && (count..sol.len()).any(|i| prog.names_param(ret, i as u8)) {
                            let mut vars = vec![None; sol.len()];
                            for (a, pt) in avs.into_iter().zip(ps) {
                                let param = self.known_g(subst(pt), &mut vars);
                                self.unify(a, param);
                            }
                            return self.known_g(subst(ret), &mut vars);
                        }
                        for (a, pt) in avs.into_iter().zip(ps) {
                            let pt = subst(pt);
                            if !prog.has_param(pt) {
                                let k = self.known(pt);
                                self.unify(a, k);
                            }
                        }
                        let ret = subst(ret);
                        return if prog.has_param(ret) { self.var() } else { self.known(ret) };
                    }
                }
            }
        }
        // A generic call uses its declared trait bound even when a blanket impl also supplies the same function name.
        // (not a declaration's `-> impl Tr` on a type, `E::iter_slice(..)` of an instance with E = LittleEndian
        // (bigdecimal): its result is the impl's method's, which the path finds as the type's, param_static_fn)
        if !self.env.params.is_empty()
            && let Expr::Path(None, path) = f
            && let Some((id, owner, types)) = self.bound_static_fn(path)
                .or_else(|| self.keep_gat_args.then(|| self.projection_static_fn(path))?)
            && self.prog.sigs[id as usize].params.len() == args.len()
            && !self.rpitit_on_type(id, owner)
        {
            let mut pre = vec![Some(self.known(owner))];
            pre.extend(types.into_iter().map(|ty| Some(self.known(ty))));
            let arguments = if self.ordered_arguments {
                let sig = &self.prog.sigs[id as usize];
                let mut vars = pre.clone();
                vars.resize(sig.generics.len(), None);
                if let Some(expected) = expected {
                    let ret = self.known_g(sig.ret, &mut vars);
                    self.unify(ret, expected);
                }
                args.iter().zip(&sig.params).map(|(arg, &ty)| {
                    let param = self.known_g(ty, &mut vars);
                    self.expr_for_param(arg, Some(param))
                }).collect()
            } else {
                args.iter().map(|arg| self.expr(arg)).collect()
            };
            return self.apply_with(Some(id), arguments, 0, None, pre);
        }
        let callee = match f {
            Expr::Path(None, p) if ident(p).is_some_and(|id| self.lookup(id).is_some()) => None,
            // The inherent Box conversion takes precedence over traits with an into_raw method.
            Expr::Path(None, p)
                if matches!(p.segs.as_slice(), [.., owner, method] if owner.name == "Box" && method.name == "into_raw")
                    && args.len() == 1
                    && !self.prog.struct_index.contains_key("Box") => None,
            Expr::Path(None, p) => self.fn_by(p),
            // (`<E>::identity()`, a qualified self type without a trait: `E::identity()`'s fn (curve25519-dalek's
            // `&<EdwardsPoint>::identity() + &table.select(x)`, whose operator impl is picked by the operands' types))
            Expr::Path(Some(q), p)
                if let [member] = p.segs.as_slice()
                    && let crate::parse::Ty::Path(None, owner) = &**q
                    && !owner.segs.is_empty()
                    && owner.segs.iter().all(|s| s.args.is_empty()) =>
            {
                let mut full = owner.clone();
                full.segs.push(member.clone());
                self.fn_by(&full).or_else(|| self.qualified_member(q, p, Some(args.len())).map(|(id, _)| id))
            }
            // (and of a self type of any other kind, and with a trait named: qualified_member)
            Expr::Path(Some(q), p) => self.qualified_member(q, p, Some(args.len())).map(|(id, _)| id),
            _ => None,
        };
        // (a trait's provided fn through a type's path, `R64::put(&mut c)` of `trait Radix { type Base; fn put(n: &mut
        //  Self::Base) {..} }` with `impl Radix for R64 { type Base = u64; }`, which no impl of R64's declares: the
        //  trait's, whose Self the type is (below))
        let callee = match (callee, f) {
            (None, Expr::Path(None, p)) if p.segs.len() >= 2 && !self.prog.user_traits.is_empty()
                && !ident(p).is_some_and(|n| self.lookup(n).is_some()) => self.provided_by_type_path(p),
            _ => callee,
        };
        if callee.is_none()
            && let Expr::Path(None, path) = f
            && let Some((base, id)) = self.prog.inferred_default_constructor(path)
        {
            let arguments = self.argument_vars(args, Some(id), None, &[], None, expected);
            let owner = if let Some(concrete) = self.prog.default_impl_owner(base, id) {
                self.known(concrete)
            } else {
                let parameters = (0..self.prog.structs[base as usize].generics.len()).map(|_| self.var()).collect();
                self.adt(base, parameters)
            };
            return self.apply_with(Some(id), arguments, 0, None, vec![Some(owner)]);
        }
        if callee.is_none()
            && let Expr::Path(q, p) = f
            && let Some((params, ret)) = match (q, p.segs.as_slice()) {
                (None, [_, _, _]) => self.projection_call_signature(p, args),
                // (and through a qualified path, `<T as UWith>::MontyForm::one(&p)` (crypto-primes' lucas.rs), which the
                // parser gives as the projection's `<<T as UWith>::MontyForm>::one`)
                (Some(q), [member]) if !p.global && matches!(&**q, PTy::Path(Some(_), _)) => self.projection_member_signature(q, member, None, args),
                // (and with the trait named, `<<T as UWith>::MontyForm as Monty>::one(&p)` / `<T::MontyForm as Monty>::one(&p)`)
                (Some(q), [tr, member]) if !p.global && tr.args.is_empty() && self.names_projection(q) => {
                    self.projection_member_signature(q, member, Some(&tr.name), args)
                }
                _ => None,
            }
        {
            for (arg, param) in args.iter().zip(params) {
                let var = param.map(|param| self.known(param));
                self.expr_for_param(arg, var);
            }
            return self.known(ret);
        }
        let generics = match f {
            Expr::Path(None, p) => p.segs.last().map_or(&[][..], |s| s.args.as_slice()),
            _ => &[],
        };
        if let [Expr::Tuple(items)] = args && generics.is_empty()
            && let Some(id) = callee && self.prog.opaque_return_bounds.contains_key(&id)
            && items.iter().any(|item| matches!(item, Expr::Call(..)) && self.opaque_callback_in(item, 0))
        {
            self.opaque_tuple_items(f, id, items);
        }
        if self.opaque_tail.is_some_and(|(site, _)| std::ptr::eq(site, f))
            && let Some(id) = callee
            && let Some(result) = self.opaque_tail_call(f, id, args, generics)
        {
            return result;
        }
        if let Some(id) = callee
            && self.opaque_receiver.as_ref().is_some_and(|bound| bound.callee == id && std::ptr::eq(bound.site, f))
            && let Some(bound) = self.opaque_receiver.take()
        {
            if let Some(result) = self.opaque_bound_call(f, id, args, generics, &bound.trait_name, &bound.arguments) {
                return result;
            }
        }
        let callable = if self.ordered_arguments && callee.is_none() {
            match f {
                Expr::Path(None, p) => ident(p).and_then(|n| self.lookup(n)),
                _ => Some(self.expr(f)),
            }
        } else { None };
        let avs = self.argument_vars(args, callee, None, generics, callable, expected);
        // An untyped closure can be called later. With several From
        // impls, the first one in the index does not determine the
        // closure input. Retain the known target until the caller
        // supplies the source (e.g. PathBuf::from beside From<Env>).
        if self.clo_depth != 0
            && let (Some(id), Expr::Path(None, path), [source]) = (callee, f, avs.as_slice())
            && matches!(path.segs.as_slice(), [.., _, method] if method.name == "from")
            && let root = self.find(*source) as usize
            && self.shape[root].is_none() && !self.int_lit[root] && !self.float_lit[root]
        {
            let prog = self.prog;
            let sig = &prog.sigs[id as usize];
            let name = crate::program::overload_key(&prog.names[id as usize]);
            if sig.impl_trait.as_deref() == Some("From") && !prog.has_param(sig.ret)
                && prog.overloads.get(name).is_some_and(|group| group.iter().any(|&candidate| {
                    let other = &prog.sigs[candidate as usize];
                    other.impl_trait.as_deref() == Some("From") && other.ret == sig.ret && other.params != sig.params
                }))
            {
                return self.known(sig.ret);
            }
        }
        if let (Some(id), [source]) = (callee, avs.as_slice())
            && self.prog.sigs[id as usize].impl_trait.as_deref() == Some("From")
        {
            self.constrain_tuple_conversion(id, *source);
        }
        if let (Some(id), Expr::Path(None, path)) = (callee, f)
            && !self.prog.self_ty_groups.is_empty()
            && !self.prog.sigs[id as usize].has_self
            && self.prog.sigs[id as usize].impl_trait.is_some()
            && let Some(result) = self.infer_static_trait_call(id, path, &avs)
        {
            return result;
        }
        // (`Name::try_from(bytes)` with `impl TryFrom<&str> for Name` beside `impl TryFrom<&[u8]> for Name`: the impl of
        // the argument's type)
        let callee = callee.map(|id| {
            let name = &self.prog.names[id as usize];
            if ["Arc::from", "Rc::from"].iter().any(|group| name == group || name.strip_prefix(group).is_some_and(|rest| rest.starts_with('#')))
                && let Expr::Path(None, path) = f
                && let [.., owner, _] = path.segs.as_slice()
                && owner.args.is_empty()
                && let [source] = &avs[..]
                && let Some(candidate) = self.pick_arc_from(id, *source, expected)
            {
                return candidate;
            }
            let id = self.pick_by_trait_args(id, &avs, 0);
            self.pick_by_expected_result(id, expected)
        });
        // (only where the path leaves the instance open, `NonZero::new(x)`: not `NonZeroU16::new(x)` of an alias, nor
        // `NonZero::<u16>::new(x)` or `Self::new(x)`, which name theirs)
        let open_instance = |prog: &Program, id: u32| match f {
            Expr::Path(None, path) => match path.segs.as_slice() {
                [.., owner, _] => owner.args.is_empty() && match prog.sigs[id as usize].self_ty {
                    Some(Ty::Struct(sid)) => prog.structs[prog.base_of(sid) as usize].name.rsplit("::").next() == Some(owner.name.as_str()),
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        };
        let callee = match callee.filter(|&id| open_instance(self.prog, id)).map(|id| self.instance_static_call(id, &avs, expected)) {
            Some(Some(Err(result))) => return result,
            Some(Some(Ok(id))) => Some(id),
            _ => callee,
        };
        if let [payload] = avs[..]
            && let Some((object, targets)) = crate::ast_closure::boxed_any_downcast(f)
            && !self.prog.struct_index.contains_key("Box")
            && let Some(&result) = self.prog.struct_index.get("Result")
        {
            let object = self.ty_var(object);
            let boxed = self.with(Shape::Bx(object));
            self.unify(payload, boxed);
            let target = match targets.first() {
                Some(GArg::Ty(target)) => self.ty_var(target),
                _ => self.var(),
            };
            let found = self.with(Shape::Bx(target));
            return self.adt(result, vec![found, boxed]);
        }
        if let Expr::Path(None, p) = f {
            let n = p.segs.len();
            if callee.is_none() && n >= 2 && p.segs[n - 2].name == "Box" && avs.len() == 1 {
                let arg = avs[0];
                match p.segs[n - 1].name.as_str() {
                    "clone" if !self.prog.struct_index.contains_key("Box") && p.segs[n - 1].args.is_empty() => {
                        if let Some((bx, _)) = self.box_parts(arg) {
                            return bx;
                        }
                        let inner = self.var();
                        let bx = self.with(Shape::Bx(inner));
                        let want = self.with(Shape::Ref(false, bx));
                        self.unify(arg, want);
                        return bx;
                    }
                    "new" => {
                        // (`Box::<u8>::new(1)`: the turbofish's type is the value's, its literal's too)
                        if let Some(GArg::Ty(t)) = p.segs[n - 2].args.first() {
                            let written = self.ty_var(t);
                            if !matches!(self.resolve(written), Some(Ty::Dyn(_) | Ty::Slice(_) | Ty::Str)) {
                                self.unify(arg, written);
                            }
                        }
                        let result = self.with(Shape::Bx(arg));
                        // Constrain each allocation independently. Once the arms
                        // meet, only one of them receives the outer expectation.
                        if let Some(target) = expected {
                            self.boxed_trait_arm(result, target);
                        }
                        return result;
                    }
                    // (`Box::<str>::from(s)`: the turbofish's Box, by whichever of std's `From` impls (the code
                    // generator's `Box::from`), also where nothing expects a Box of the argument (`SmallStr::from(..)`
                    // of jiff-core, whose type has several `From` impls, chooses its impl by it))
                    "from" if !self.prog.struct_index.contains_key("Box") => {
                        if let Some(GArg::Ty(t)) = p.segs[n - 2].args.first() {
                            let written = self.ty_var(t);
                            self.boxed_elements(arg, written);
                            return self.with(Shape::Bx(written));
                        }
                        // (`let c: Box<[u8]> = Box::from([1, 2])`: the literals are the elements of the slice that a
                        // later use boxes them into)
                        if let Some(element) = self.elem_of(arg)
                            && !self.known_in_full(element, 0)
                        {
                            let boxed = self.var();
                            self.boxed_from.push((boxed, arg));
                            return boxed;
                        }
                    }
                    operation @ ("into_raw" | "leak") if !self.prog.struct_index.contains_key("Box") => {
                        let pointee = self.var();
                        let boxed = self.with(Shape::Bx(pointee));
                        self.unify(arg, boxed);
                        // A later shared borrow only coerces that use of the reference returned by leak.
                        let result = if operation == "leak" { Shape::Ref(true, pointee) } else { Shape::Ptr(true, pointee) };
                        return self.with(result);
                    }
                    _ => {}
                }
            }
        }
        // (and qualified, `<Box<str> as From<&str>>::from(s)`)
        if let Expr::Path(Some(q), p) = f
            && avs.len() == 1
            && !self.prog.struct_index.contains_key("Box")
            && !self.prog.user_traits.contains("From")
            && let PTy::Path(None, qp) = &**q
            && let [.., owner] = qp.segs.as_slice()
            && owner.name == "Box"
            && let [GArg::Ty(t)] = owner.args.as_slice()
            && let [prefix @ .., tr, m] = p.segs.as_slice()
            && crate::program::std_convert_prefix(prefix)
            && tr.name == "From" && m.name == "from" && m.args.is_empty()
        {
            let written = self.ty_var(t);
            self.boxed_elements(avs[0], written);
            return self.with(Shape::Bx(written));
        }
        if let Some(pre) = callee.and_then(|id| self.written_call_args(id, generics, false)) {
            self.pre_pv = pre;
        } else if let Some(id) = callee
            && let Some(hint) = self.opaque_call_types.as_deref().and_then(|cs| cs.iter().rev().find(|c|
                c.callee == id && c.site == f as *const Expr as usize))
        {
            let types = hint.arguments.clone();
            self.pre_pv = types.into_iter().enumerate().filter_map(|(i, t)| Some((i, self.known(t?)))).collect();
        }
        // (a parameter that is a fn pointer over the callee's type parameters, `f: fn(T) -> T`, and an argument that
        // is a fn item that is not generic: its signature gives them, `spawn(1 + 40, double)` with `fn double(isize)`)
        if let Some(id) = callee {
            if let Expr::Path(None, p) = f && let [.., owner, _] = p.segs.as_slice() {
                if self.prog.aliases.contains_key(&owner.name) {
                    let written = std::mem::take(&mut self.pre_pv);
                    if let Some(params) = self.alias_owner_parameters(id, p, &written) {
                        self.pre_pv = params.into_iter().enumerate()
                            .filter_map(|(index, variable)| variable.map(|variable| (index, variable))).collect();
                    } else {
                        self.pre_pv = written;
                        // A fixed alias such as NonZeroU128 supplies the impl
                        // argument even without an explicit turbofish.
                        if !owner.args.is_empty() || self.prog.aliases.get(&owner.name).is_some_and(|(params, _)| params.is_empty()) {
                            self.constrain_written_owner(id, p);
                        }
                    }
                } else if !owner.args.is_empty()
                    // (`T::lookup(env)` of an instance with T = `Arr<J>`, `impl<U: Tr> Tr for Arr<U>`'s: U is J)
                    || self.prog.sigs[id as usize].is_generic() && self.env.params.iter().any(|(name, _)| *name == owner.name)
                    // (`Self::from_bytes(&array).into()`: the impl's own parameters are Self's, whatever is expected of the
                    // call's result (primefield's `&Array<u8, <MOD as MontyFieldParams<LIMBS>>::ByteSize>`))
                    || owner.name == "Self" && self.prog.sigs[id as usize].is_generic()
                {
                    self.constrain_written_owner(id, p);
                }
            }
            // (a trait's provided fn through a type's path, `R64::put(&mut c)` of `trait Radix { type Base; fn put(n: &mut
            //  Self::Base) {..} }` with `impl Radix for R64 { type Base = u64; }` (bigdecimal's
            //  `RADIX_10p19_u64::addassign_carry(&mut d0, &mut carry)`): Self is that type, whose impl's `Self::Base` the
            //  arguments' literals take, as rustc's)
            // (and through a qualified path, `<u16 as Obj>::one()`, `<(u8, u32)>::one()`: the type it writes)
            if self.prog.sigs[id as usize].trait_of.is_some()
                && !self.pre_pv.iter().any(|&(index, _)| index == 0)
                && let Some(owner) = match f {
                    Expr::Path(None, p) if p.segs.len() >= 2 => self.prog.path_self(p, self.env)
                        .filter(|&ty| (matches!(ty, Ty::Struct(_) | Ty::F32 | Ty::F64 | Ty::Bool | Ty::Char) || ty.is_int()) && !self.prog.has_param(ty))
                        // (or the one instance a bare generic type's impls give, `Vec::from_path_lossy(path)`)
                        .or_else(|| self.prog.sole_impl_owner(p, self.env)),
                    Expr::Path(Some(q), p) => self.qualified_member(q, p, Some(args.len())).filter(|&(found, _)| found == id).map(|(_, owner)| owner),
                    _ => None,
                }
            {
                let owner = self.known(owner);
                self.pre_pv.push((0, owner));
            }
            // (a qualified path's fn of an impl for the type written, generic over its parts: the impl's parameters
            //  are the written type's, `<(u16, u8)>::mk(1)` of `impl<T: From<u8>> Mk for (T, u8)` gives T = u16)
            // (and a plain path's of an impl for any type, `u8::mk()` of `impl<T> Mk for T`)
            if let Some(st) = self.prog.sigs[id as usize].self_ty.filter(|&st| self.prog.has_param(st))
                && let Some(owner) = match f {
                    Expr::Path(Some(q), p) => self.qualified_member(q, p, Some(args.len())).filter(|&(found, _)| found == id).map(|(_, owner)| owner),
                    Expr::Path(None, p) if matches!(st, Ty::Param(_)) && p.segs.len() >= 2 => self.prog.path_self(p, self.env).filter(|&ty| !self.prog.has_param(ty)),
                    _ => None,
                }
            {
                let mut sol = vec![None; self.prog.sigs[id as usize].generics.len()];
                if self.prog.match_ty(st, owner, &mut sol) {
                    for (k, t) in sol.into_iter().enumerate() {
                        if let Some(t) = t.filter(|&t| !self.prog.has_param(t)) && !self.pre_pv.iter().any(|x| x.0 == k) {
                            let v = self.known(t);
                            self.pre_pv.push((k, v));
                        }
                    }
                }
            }
            let sig = &self.prog.sigs[id as usize];
            let mut sol: Vec<Option<Ty>> = vec![None; sig.generics.len()];
            let mut any = false;
            for (a, &pt) in args.iter().zip(&sig.params) {
                if !matches!(pt, Ty::Fn(_)) || !self.prog.has_param(pt) {
                    continue;
                }
                let Expr::Path(None, ap) = a else { continue };
                if ident(ap).is_some_and(|n| self.lookup(n).is_some()) {
                    continue;
                }
                let Some(fid) = self.fn_by(ap) else { continue };
                let fs = &self.prog.sigs[fid as usize];
                if !fs.generics.is_empty() {
                    continue;
                }
                let ft = Ty::Fn(intern_fn(crate::types::FnTy { variadic: fs.variadic, static_adt_output: fs.static_adt_output(), foreign_abi: fs.foreign_abi, is_unsafe: fs.pointer_is_unsafe(), params: fs.pointer_params().to_vec(), ret: fs.ret }));
                any |= self.prog.match_ty(pt, ft, &mut sol);
            }
            if any {
                let known: Vec<(usize, Ty)> = sol.iter().enumerate().filter_map(|(k, t)| t.filter(|t| !self.prog.has_param(*t)).map(|t| (k, t))).collect();
                for (k, t) in known {
                    if !self.pre_pv.iter().any(|x| x.0 == k) {
                        let v = self.known(t);
                        self.pre_pv.push((k, v));
                    }
                }
            }
        }
        if callee.is_none() {
            let fv = callable.unwrap_or_else(|| self.expr(f));
            return match self.callable(fv, avs.len()) {
                Some((ps, r)) => {
                    for (a, p) in avs.into_iter().zip(ps) {
                        self.unify_argument(a, p);
                    }
                    r
                }
                None => self.var(),
            };
        }
        // (`id::<u32>(c)`: the turbofish's arguments are a free fn's generics, in order, as the lowering takes them
        // (turbofish_sol). Its types seed the inference; a const argument (`take::<u8, 1>`, `f::<true>()`) is not a
        // type, and its slot is left to the lowering)
        if let (Some(id), Expr::Path(None, p)) = (callee, f) {
            let sig = &self.prog.sigs[id as usize];
            // An executor returning F::Output can constrain a nested call
            // through the future's output even when F itself is still open.
            if let Ty::Assoc(projection) = sig.ret
                && let Ty::Param(parameter) = projection.base
                && let Some((_, bounds)) = sig.generics.get(parameter as usize)
                && !self.prog.user_traits.contains("Future")
                && (matches!(crate::ast_types::split_trait_assoc(&projection.name), ("Output", Some("Future")))
                    || projection.name == "Output" && matches!(bounds.as_slice(), [bound] if bound == "Future"))
                && (self.no_record == 0 || self.pos_record > 0)
            {
                for ((arg, &variable), &ty) in args.iter().zip(&avs).zip(&sig.params) {
                    if ty == Ty::Param(parameter) && matches!(crate::program::strip_parens(arg), Expr::Call(..) | Expr::MethodCall(..)) {
                        self.future_operands.push((arg as *const Expr as usize, variable));
                    }
                }
            }
            let free = sig.self_ty.is_none() && sig.impl_of.is_none() && sig.trait_of.is_none();
            let args: Vec<&GArg> = p.segs.last().map(|s| s.args.iter().filter(|a| !matches!(a, GArg::Lifetime(_))).collect()).unwrap_or_default();
            let ng = sig.generics.len();
            if free && !args.is_empty() && args.len() <= ng && args.iter().any(|a| matches!(a, GArg::Ty(t) if crate::ast_types::bool_arg(t).is_none())) {
                let mut pre = vec![None; ng];
                for (k, a) in args.iter().enumerate() {
                    if let GArg::Ty(t) = a {
                        if crate::ast_types::bool_arg(t).is_none() {
                            pre[k] = Some(self.ty_var(t));
                        }
                    }
                }
                return self.apply_with(callee, avs, 0, None, pre);
            }
        }
        self.apply(callee, avs, 0)
    }

    #[cold]
    fn infer_static_trait_call(&mut self, id: u32, path: &Path, args: &[u32]) -> Option<u32> {
        let prog = self.prog;
        let (base, decl, candidates) = prog.static_trait_overloads(id, path)?;
        if prog.sigs[decl as usize].params.len() != args.len() {
            return None;
        }
        let inputs: Vec<_> = args.iter().map(|&arg| {
            let root = self.find(arg) as usize;
            let integer = self.shape[root].is_none() && self.int_lit[root];
            let float = self.shape[root].is_none() && self.float_lit[root];
            let ty = if integer || float { None } else { self.resolve(arg) };
            (ty, integer, float)
        }).collect();
        let mut matches = candidates.iter().copied().filter(|&candidate| {
            prog.sigs[candidate as usize].params.iter().zip(&inputs).all(|(&param, &(actual, integer, float))| {
                if integer {
                    param.is_int()
                } else if float {
                    param.is_float()
                } else {
                    actual.is_none_or(|ty| ty == Ty::Never || prog.has_param(ty) || prog.match_ty_exact(param, ty, &mut []))
                }
            })
        });
        let first = matches.next()?;
        if matches.next().is_none() {
            return Some(self.apply(Some(first), args.to_vec(), 0));
        }
        let owner = self.open_static_owner(base);
        Some(self.apply_with(Some(decl), args.to_vec(), 0, None, vec![Some(owner)]))
    }

    fn open_static_owner(&mut self, base: u32) -> u32 {
        let parameters = (0..self.prog.structs[base as usize].generics.len()).map(|_| self.var()).collect();
        self.adt(base, parameters)
    }

    fn closure(&mut self, c: &Expr) -> u32 {
        let Expr::Closure(_, ps, ret, _, _) = c else { return self.var() };
        let n = ps.len() as u32;
        let expected = match self.aggregate_type(c).or_else(|| self.opaque_closure_bound(c).map(|(_, _, hint)| hint)) {
            Some(Ty::Fn(ft)) if ft.params.len() == ps.len() => Some(ft),
            _ => None,
        };
        let mut vs = vec![];
        for (i, (_, t)) in ps.iter().enumerate() {
            let v = match t {
                Some(t) => match self.parse_ty(t) {
                    Some(ty) if crate::ast_summary::has_infer(t) => self.known_g(ty, &mut vec![]),
                    Some(ty) => self.known(ty),
                    None => self.var(),
                },
                None => match expected { Some(ft) => self.known(ft.params[i]), None => self.var() },
            };
            vs.push(v);
        }
        let rv = match ret {
            Some(t) => match self.parse_ty(t) {
                Some(t) => self.known(t),
                None => self.var(),
            },
            None => match expected { Some(ft) => self.known(ft.ret), None => self.var() },
        };
        let all: Vec<u32> = vs.iter().copied().chain([rv]).collect();
        let st = self.adt_args.len() as u32;
        self.adt_args.extend(all);
        // (クロージャの struct を後で解けるように、キャプチャの型変数を覚えておく)
        if self.clo_ctx.is_none() {
            if let Some((r, base, b)) = self.clo_root.take() {
                let mut m = crate::fxhash::FxMap::default();
                let mut keys = crate::fxhash::FxMap::default();
                // SAFETY: b は推論の間生きている関数の本体を指す
                // (本体に書かれたクロージャはアドレスで、マクロの引数の中のものは式の文字列で引く)
                for (i, (a, t)) in ast_closure::closure_slots(unsafe { &*b }).into_iter().enumerate() {
                    if let Some(a) = a {
                        keys.insert(format!("@{a}"), base + i as u32);
                    }
                    keys.entry(t).or_insert(base + i as u32);
                }
                let _ = &mut m;
                self.clo_keys = Some(keys);
                self.clo_ctx = Some((r, m));
            }
        }
        let mut captures_registered = false;
        let k = self.clo_keys.as_ref().and_then(|ks| ks.get(&format!("@{}", c as *const Expr as usize)).or_else(|| ks.get(&ast_closure::closure_key(c))).copied());
        if let (Some((root, _)), Some(k)) = (&self.clo_ctx, k) {
            if let Some(&fid) = self.prog.closure_by.get(&(*root, k)) {
                if let Some(cd) = self.prog.closures.get(&fid) {
                    let caps: Option<Vec<u32>> = cd.captures.iter().map(|n| self.lookup(n)).collect();
                    let free: Vec<usize> = ps.iter().enumerate().filter(|(_, p)| p.1.as_ref().is_none_or(crate::ast_summary::has_infer)).map(|(i, _)| i).collect();
                    if let Some(caps) = caps {
                        // Path is lowered to str. Record the lexical binding before
                        // the closure environment loses that distinction.
                        if !self.path_values.is_empty() {
                            let paths: Vec<_> = cd.captures.iter().zip(&caps)
                                .filter(|(_, v)| self.is_path(**v)).map(|(name, _)| name.clone()).collect();
                            if !paths.is_empty() {
                                self.path_captures.insert(c as *const Expr as usize, paths);
                            }
                        }
                        // (and its captures whose types the generic body writes with a type parameter, not one of the
                        //  root's own parameters (ClosureDef::param_caps): an enclosing closure's input, `b` of `|b|
                        //  x.and_then(|p| b.checked_mul(&p))`, CLOSURE_CAPTURE)
                        if self.gen_root.is_some() && !self.gen_vars.is_empty() {
                            let origins: Vec<(u8, u8)> = caps.iter().enumerate().filter_map(|(slot, &v)| {
                                if cd.param_caps.get(slot).is_some_and(|&pc| pc != 0) { return None; }
                                let slot = u8::try_from(slot).ok().filter(|&slot| slot < crate::program::CLOSURE_CAPTURE)?;
                                let (flags, parameter) = match self.gen_vars.iter().rev().find(|g| g.0 == v)?.1 {
                                    Ty::Param(parameter) => (0, parameter),
                                    Ty::Ref(false, Ty::Param(parameter)) => (crate::program::REF_TO_ORIGIN, *parameter),
                                    Ty::Ref(true, Ty::Param(parameter)) => (crate::program::MUT_REF_TO_ORIGIN, *parameter),
                                    _ => return None,
                                };
                                Some((crate::program::CLOSURE_CAPTURE + slot | flags, parameter))
                            }).collect();
                            if !origins.is_empty() {
                                self.note_closure_origins(c, origins, true);
                            }
                        }
                        self.clo_info.insert(st, (fid, caps, free, c as *const Expr));
                        captures_registered = true;
                    }
                }
            }
        }
        if self.no_record == 0 || self.pos_record > 0 {
            for ((p, _), &v) in ps.iter().zip(&vs) {
                self.lets.push((p as *const Pat as usize, v));
            }
            self.lets.push((c as *const Expr as usize, rv));
        }
        if self.defer > 0 {
            let captures = if captures_registered {
                Box::default()
            } else {
                ast_closure::free_vars(c).into_iter().filter_map(|name| {
                    let variable = self.lookup(&name)?;
                    Some((name, variable))
                }).collect()
            };
            self.pending.push(PendingClosure { site: c, parameters: vs, result: rv, adt_start: st, captures });
        } else {
            self.closure_body(c, &vs, rv);
        }
        if self.prog.tdb.has_callable_signatures() && ast_closure::probes_untyped_param(c) {
            self.probing_closures.insert(st);
        }
        let v = self.with(Shape::Clo(st, n));
        if captures_registered && self.edition < 2021 && !self.clo_info[&st].1.is_empty()
            && let Expr::Closure(.., pos) = c
        {
            self.whole_captures.push((v, st, *pos));
        }
        v
    }

    /// Of the impls of one trait with different arguments for one type (`impl IpSub<Ipv4Addr> for Ipv4Addr` / `impl
    /// IpSub<u32> for Ipv4Addr`, `impl TryFrom<&str> for N` / `impl TryFrom<&[u8]> for N`), the one whose parameters
    /// after the first `skip` (a method call's receiver) take the arguments' types `avs`, when only one does; `id`
    /// otherwise. Not the group's first, whose result type the lowering would then expect
    /// `a.eq(&r)` / `a.ne(&r)` / `a.partial_cmp(&r)` of a struct with `impl PartialEq<R> for S` / `impl PartialOrd<R>
    /// for S` beside its own (`S::<PartialOrd<R>>::partial_cmp`, Program's peq / pord, not overloads of `S::eq`): the
    /// impl the argument's type `&R` picks, before the argument is unified with the plain impl's `&S` (bytes' BytesMut)
    fn pick_cmp_rhs_impl(&mut self, id: u32, n: &str, avs: &[u32]) -> u32 {
        let prog = self.prog;
        let (tr, m) = match n {
            "eq" | "ne" => ("PartialEq", "eq"),
            "partial_cmp" => ("PartialOrd", "partial_cmp"),
            _ => return id,
        };
        let fs = if tr == "PartialEq" { &prog.peq } else { &prog.pord };
        let s0 = &prog.sigs[id as usize];
        let (Some(st @ Ty::Struct(sid)), [a]) = (s0.self_ty, avs) else { return id };
        if fs.is_empty() || s0.impl_trait.as_deref() != Some(tr) {
            return id;
        }
        let Some(Ty::Ref(_, rhs)) = self.resolve(*a) else { return id };
        if *rhs == st || prog.has_param(*rhs) || prog.has_param(st) {
            return id;
        }
        let prefix = format!("{}::<{tr}<", prog.structs[prog.base_of(sid) as usize].name);
        let concrete = |f: &&u32| !prog.sigs[**f as usize].is_generic();
        fs.iter()
            .filter(concrete)
            .chain(fs.iter().filter(|f| !concrete(f)))
            .copied()
            .find(|&f| {
                let nm = &prog.names[f as usize];
                let sig = &prog.sigs[f as usize];
                let (Some(&Ty::Ref(_, ps)), Some(&Ty::Ref(_, pr))) = (sig.params.first(), sig.params.get(1)) else { return false };
                let mut sol = vec![None; sig.generics.len()];
                nm.starts_with(&prefix) && nm.rsplit("::").next() == Some(m)
                    && prog.match_ty(*ps, st, &mut sol) && prog.match_ty(*pr, *rhs, &mut sol)
                    && prog.refs_agree(*ps, st, 0) && prog.refs_agree(*pr, *rhs, 0)
            })
            .unwrap_or(id)
    }

    /// Resolve this overload before any candidate's parameter is unified with the argument.
    fn pick_arc_from(&mut self, id: u32, argument: u32, expected: Option<u32>) -> Option<u32> {
        let prog = self.prog;
        let Some(Ty::Struct(owner)) = prog.sigs[id as usize].self_ty else { return None };
        let base = prog.base_of(owner);
        if !prog.is_prelude_rc(base) {
            return None;
        }
        let candidates = prog.overloads.get(crate::program::overload_key(&prog.names[id as usize]))?;
        let source = self.resolve(argument).filter(|ty| !prog.has_param(*ty))?;
        let target = expected.and_then(|var| self.resolve(var)).filter(|ty| !prog.has_param(*ty));
        let fits = |candidate: u32| {
            let sig = &prog.sigs[candidate as usize];
            let (Ty::Struct(result), [input]) = (sig.ret, sig.params.as_slice()) else { return false };
            if prog.base_of(result) != base || sig.impl_trait.as_deref() != Some("From") {
                return false;
            }
            let mut solved = vec![None; sig.generics.len()];
            if !prog.match_ty_exact(*input, source, &mut solved) {
                return false;
            }
            if let Some(target) = target {
                return prog.match_ty_exact(sig.ret, target, &mut solved);
            }
            // Preserve the slice conversion while its destination is still inferred by later uses.
            matches!(prog.structs[result as usize].args.as_slice(), [Ty::Slice(_)])
        };
        let mut matching = candidates.iter().copied().filter(|&candidate| fits(candidate));
        let candidate = matching.next()?;
        matching.next().is_none().then_some(candidate)
    }

    /// The result of a method of a trait's impls for one Self that differ in the trait's arguments only, where more than one
    /// of them takes the arguments known so far (lebe's `impl<W: Write> WriteEndian<u8> for W` beside `WriteEndian<u16>`
    /// and the others, each `fn write_as_little_endian(&mut self, value: &T) -> Result<()>`): the result they all have
    fn open_trait_arg_overloads(&mut self, id: u32, avs: &[u32]) -> Option<Ty> {
        let prog = self.prog;
        let s0 = &prog.sigs[id as usize];
        let base = |c: u32| prog.sigs[c as usize].impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim());
        let tr = base(id)?;
        if !s0.has_self || prog.has_param(s0.ret) || s0.params.len() != avs.len() + 1 {
            return None;
        }
        let group = prog.overloads.get(prog.names[id as usize].split('#').next().unwrap_or("")).filter(|g| g.len() > 1)?;
        if !group.iter().all(|&c| {
            let s = &prog.sigs[c as usize];
            s.has_self && s.ret == s0.ret && s.params.len() == s0.params.len() && s.self_ty == s0.self_ty && base(c) == Some(tr)
        }) {
            return None;
        }
        // (an argument not known yet where the candidates' parameters differ)
        let open: Vec<usize> = (0..avs.len()).filter(|&i| {
            self.resolve(avs[i]).is_none() && group.iter().any(|&c| prog.sigs[c as usize].params[i + 1] != s0.params[i + 1])
        }).collect();
        if open.is_empty() {
            return None;
        }
        let mut taking = 0;
        for &c in group {
            let params = &prog.sigs[c as usize].params;
            if open.iter().all(|&i| self.fits(avs[i], params[i + 1], 0)) {
                taking += 1;
            }
        }
        (taking > 1).then_some(s0.ret)
    }

    fn pick_by_trait_args(&mut self, id: u32, avs: &[u32], skip: usize) -> u32 {
        let prog = self.prog;
        // (the overloads' name, which each candidate has, without its `#N` suffix: also of a tuple's, whose name starts
        // with `#tuple`, `impl Scale<f32> for (u8, u8)` beside `impl Scale<i32> for (u8, u8)`)
        // (a scan from the end only of a tuple's name: the first `#` of any other)
        let name = prog.names[id as usize].as_str();
        let key = if name.starts_with('#') {
            match name.rfind('#') {
                Some(i) if i > 0 && name[i + 1..].bytes().all(|b| b.is_ascii_digit()) => &name[..i],
                _ => name,
            }
        } else {
            crate::program::overload_key(name)
        };
        // (std has no inherent `from`: the prelude's `String::from(&str)` beside its `From` impls for String stands for
        // `From<&str>`'s, so that `String::from('c')` is From<char>'s)
        let from_group = skip == 0 && key.ends_with("::from");
        let prelude_inherent_from = |c: u32| {
            let sig = &prog.sigs[c as usize];
            from_group && sig.impl_trait.is_none() && !sig.has_self && sig.params.len() == 1
                && prog.item_of.get(c as usize).copied().flatten().is_some_and(|item| item >= prog.prelude_from)
        };
        let base = |c: u32| {
            prog.sigs[c as usize].impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim())
                .or_else(|| prelude_inherent_from(c).then_some("From"))
        };
        let s0 = &prog.sigs[id as usize];
        // (also, for a path call (no receiver), impls for other instances of the type: `Formatter::from(self)` with
        // `From<&ast::Error> for Formatter<ast::ErrorKind>` beside `From<&hir::Error> for Formatter<hir::ErrorKind>`
        // (regex-syntax's error.rs), the instance the argument picks)
        let same_ty = |t: Option<Ty>| {
            t == s0.self_ty
                || skip == 0 && matches!((t, s0.self_ty), (Some(Ty::Struct(a)), Some(Ty::Struct(b))) if prog.base_of(a) == prog.base_of(b))
        };
        let Some(group) = prog.overloads.get(key).filter(|c| c.len() > 1) else {
            return id;
        };
        // (the inherent `String::from(&str)` itself for a `&str`, the usual `String::from("..")`: no impl to look for)
        if prelude_inherent_from(id) && avs.first().is_some_and(|&a| matches!(self.resolve(a), Some(Ty::Ref(false, Ty::Str)))) {
            return id;
        }
        // (id's trait, asked only of a candidate that passes the cheaper tests)
        let base0 = std::cell::OnceCell::new();
        let base0 = || *base0.get_or_init(|| base(id));
        let same = |c: &u32| {
            let s = &prog.sigs[*c as usize];
            s.has_self == s0.has_self && same_ty(s.self_ty) && s.params.len() == s0.params.len() && base0().is_some() && base(*c) == base0()
        };
        // (of a method call whose method self_method_at found among a trait's impls, also beside an inherent method of
        // the name: that trait's impls for this Self, `self.data.pow(rhs)` of an `rhs: &u8` among num-bigint's
        // `Pow<&BigUint> for BigUint`, `Pow<&u8> ..` beside `BigUint::pow(&self, u32)`)
        let mine: Vec<u32>;
        let cands: &Vec<u32> = if group.iter().all(same) {
            group
        } else if skip == 1 && base0().is_some() {
            mine = group.iter().copied().filter(same).collect();
            if mine.len() < 2 {
                return id;
            }
            &mine
        } else {
            return id;
        };
        // (an integer literal not known yet, `r.end.saturating_sub(2)`: `{integer}`, which an integer parameter takes)
        let ats: Vec<(Option<Ty>, bool)> = avs
            .iter()
            .map(|&a| {
                let r = self.find(a);
                let lit = self.shape[r as usize].is_none() && self.int_lit[r as usize];
                (if lit { None } else { self.resolve(a) }, lit)
            })
            .collect();
        // (an argument known only in part, `vec![]`'s `Vec<_>`, by its shape: of bstr's `BString::from(vec![])`, the
        // `From<Vec<u8>>` alone, not `From<&str>` nor `From<[u8; N]>`)
        let partial: Vec<u32> = cands
            .iter()
            .copied()
            .filter(|&c| {
                let sig = &prog.sigs[c as usize];
                !sig.params.iter().skip(skip).zip(avs).zip(&ats).all(|((&pt, &a), &(t, lit))| lit || t.is_some() || self.fits(a, pt, 0))
            })
            .collect();
        // (and the bindings of the parameters' bounds hold for what they matched: of `impl Conv<u8> for S` and `impl
        // Conv<char> for S`, `S::conv(v)` is the one whose `I: IntoIterator<Item = ..>` v's Item is, as pick_overload's)
        let takes = |c: u32| {
            let sig = &prog.sigs[c as usize];
            let mut sol = vec![None; sig.generics.len()];
            let fit = !partial.contains(&c) && sig.params.iter().skip(skip).zip(&ats).all(|(&pt, &(a, lit))| match a {
                _ if lit => pt.is_int() || prog.has_param(pt),
                Some(t) => prog.has_param(t) || prog.match_ty(pt, t, &mut sol),
                None => true,
            });
            if !fit {
                return false;
            }
            // (a parameter not solved yet stands for itself: a binding that names it is not known, not a mismatch, and
            // the bounds of the solved ones are checked all the same: `w.conv(v)` with w: W<T>, T not known here)
            let args: Vec<Ty> = sol.iter().enumerate().map(|(k, s)| s.unwrap_or(Ty::Param(k as u8))).collect();
            let names: Vec<&str> = sig.generics.iter().map(|(n, _)| n.as_str()).collect();
            sig.generics.iter().zip(&sol).all(|((_, bs), a)| match a {
                Some(a) if !prog.has_param(*a) => bs.iter().all(|b| prog.bindings_fit(*a, b, &names, &args)),
                _ => true,
            })
        };
        let mut fit = cands.iter().copied().filter(|&c| takes(c));
        match (fit.next(), fit.next()) {
            (Some(one), None) => one,
            _ => id,
        }
    }

    /// The operand a `?` whose value is expected (`let d: DurationSigned = S::deserialize_as(de)?`) is expected to be,
    /// where it is a path call: the function's family (`Result<expected, _>` / `Option<expected>`), for
    /// pick_by_expected_result
    fn try_call_expected(&mut self, e: &Expr, operand: &Expr) -> Option<u32> {
        let expected = self.aggregate_var(e)?;
        if !matches!(crate::program::strip_parens(operand), Expr::Call(f, _) if matches!(&**f, Expr::Path(None, _))) {
            return None;
        }
        let ret = self.ret;
        let ret = self.find(ret);
        let base = match self.shape[ret as usize] {
            Some(Shape::Known(Ty::Struct(sid))) => self.prog.base_of(sid),
            Some(Shape::Adt(base, _, _)) => base,
            _ => return None,
        };
        let vars = match self.prog.structs[base as usize].name.as_str() {
            "Result" => vec![expected, self.var()],
            "Option" => vec![expected],
            _ => return None,
        };
        Some(self.adt(base, vars))
    }

    /// Of a path call's impls of one trait for the type the path names that its trait's arguments tell apart (`impl
    /// DeserializeAs<'de, Duration> for S` beside `impl DeserializeAs<'de, DurationSigned> for S`), the one whose result
    /// the expected type takes, as rustc infers the trait's arguments from it (serde_with's `let dur: DurationSigned =
    /// S::deserialize_as(deserializer)?`)
    fn pick_by_expected_result(&mut self, id: u32, expected: Option<u32>) -> u32 {
        let Some(expected) = expected else { return id };
        let prog = self.prog;
        let s0 = &prog.sigs[id as usize];
        let base = |c: u32| prog.sigs[c as usize].impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim());
        let root = self.find(expected);
        if s0.has_self || base(id).is_none() || self.shape[root as usize].is_none() {
            return id;
        }
        let Some(group) = prog.overloads.get(crate::program::overload_key(&prog.names[id as usize])).filter(|g| g.len() > 1) else {
            return id;
        };
        // (an impl for the type the path names, or for all its instances: `impl<F, S> DeserializeAs<'de, DurationSigned>
        // for DurationMilliSeconds<F, S>` beside `impl DeserializeAs<'de, Duration> for DurationMilliSeconds<u64, Strict>`)
        let same_self = |s: &crate::program::FnSig| s.self_ty == s0.self_ty || match (s.self_ty, s0.self_ty) {
            (Some(a @ Ty::Struct(x)), Some(b @ Ty::Struct(y))) if prog.base_of(x) == prog.base_of(y) => {
                prog.match_ty(a, b, &mut vec![None; s.generics.len()]) || prog.match_ty(b, a, &mut vec![None; s0.generics.len()])
            }
            _ => false,
        };
        let cands: Vec<u32> = group.iter().copied().filter(|&c| {
            let s = &prog.sigs[c as usize];
            !s.has_self && same_self(s) && base(c) == base(id) && s.params.len() == s0.params.len()
        }).collect();
        if cands.len() < 2 || !cands.contains(&id) {
            return id;
        }
        let fit: Vec<u32> = cands.into_iter().filter(|&c| self.fits(expected, prog.sigs[c as usize].ret, 0)).collect();
        match fit[..] {
            [one] => one,
            _ => id,
        }
    }

    /// Of the inherent fns without `self` of several instances of one type, `NonZero::new(5)` among std's `impl
    /// NonZero<u16> { const fn new(n: u16) -> Option<Self> }` and the like (none generic): the one the arguments and
    /// the expected result fit (Ok); while several do, a result open in the instance's argument (Err), which a later
    /// use or the literal's default settles, as the lowering then picks the impl by the argument (zip's
    /// `NonZero::new(0b0000_0000_0010_0001).unwrap()` for a `NonZero<u16>` field: else the first impl, `NonZero<char>`'s,
    /// took the literal). None where the call is no such fn's
    #[cold]
    #[inline(never)]
    fn instance_static_call(&mut self, id: u32, avs: &[u32], expected: Option<u32>) -> Option<Result<u32, u32>> {
        let prog = self.prog;
        let s0 = &prog.sigs[id as usize];
        let Some(Ty::Struct(own)) = s0.self_ty else { return None };
        if s0.has_self || s0.impl_trait.is_some() || s0.is_generic() || s0.params.len() != avs.len() {
            return None;
        }
        let group = prog.overloads.get(crate::program::overload_key(&prog.names[id as usize])).filter(|g| g.len() > 1)?;
        let base = prog.base_of(own);
        let instance = |c: u32| {
            let s = &prog.sigs[c as usize];
            match s.self_ty {
                Some(Ty::Struct(sid)) if !s.has_self && s.impl_trait.is_none() && !s.is_generic() && s.params.len() == s0.params.len() && prog.base_of(sid) == base => {
                    // (an instance of one argument, a type of no parts, `NonZero<u16>`)
                    match prog.structs[sid as usize].args.as_slice() {
                        [a] if !prog.has_param(*a) => Some(*a),
                        _ => None,
                    }
                }
                _ => None,
            }
        };
        let cands: Vec<(u32, Ty)> = group.iter().filter_map(|&c| instance(c).map(|a| (c, a))).collect();
        if cands.len() < 2 || !cands.iter().any(|&(c, _)| c == id) {
            return None;
        }
        let mut fit = vec![];
        for &(c, a) in &cands {
            let sig = &prog.sigs[c as usize];
            if avs.iter().zip(&sig.params).all(|(&v, &t)| self.fits(v, t, 0)) && expected.is_none_or(|e| self.fits(e, sig.ret, 0)) {
                fit.push((c, a));
            }
        }
        match fit.as_slice() {
            [] => None,
            [(c, _)] => Some(Ok(*c)),
            [(c, a), ..] => {
                // (the signature with the instance's argument a variable: `fn(X) -> Option<NonZero<X>>`)
                let x = self.var();
                let sig = &prog.sigs[*c as usize];
                let (params, ret) = (sig.params.clone(), sig.ret);
                for (&v, t) in avs.iter().zip(params) {
                    let pv = self.open_instance_ty(t, *a, x, 0);
                    self.unify(v, pv);
                }
                let r = self.open_instance_ty(ret, *a, x, 0);
                if let Some(e) = expected {
                    self.unify(r, e);
                }
                Some(Err(r))
            }
        }
    }

    /// t with each occurrence of a, in it or in its structs' arguments, the variable x
    fn open_instance_ty(&mut self, t: Ty, a: Ty, x: u32, depth: u32) -> u32 {
        if t == a {
            return x;
        }
        if depth < 8 && let Ty::Struct(sid) = t {
            let args = self.prog.structs[sid as usize].args.clone();
            if !args.is_empty() && self.prog.structs[sid as usize].base.is_some() {
                let vars = args.into_iter().map(|t| self.open_instance_ty(t, a, x, depth + 1)).collect();
                let base = self.prog.base_of(sid);
                return self.adt(base, vars);
            }
        }
        self.known(t)
    }

    /// A later use can identify a method's receiver. Link the result back
    /// to the original call, which may in turn settle another receiver.
    fn finish_pending_methods(&mut self) {
        let mut pending = std::mem::take(&mut self.pending_methods);
        while !pending.is_empty() {
            let before = pending.len();
            pending.retain_mut(|(group, recv, args, result)| {
                if !self.known_in_full(*recv, 0) { return true; }
                let Some(id) = self.pick_inherent_overload(*group, *recv) else { return true };
                let sig = &self.prog.sigs[id as usize];
                if sig.params.len() != args.len() + 1 || !sig.self_ty.is_some_and(|ty| self.fits(*recv, ty, 0)) {
                    return false;
                }
                let inferred = self.apply_recv(Some(id), std::mem::take(args), *recv);
                self.unify(*result, inferred);
                false
            });
            if pending.len() == before { break; }
        }
        self.pending_methods = pending;
    }

    /// apply_recv of id, or of the impls result_overloads_of gives, whose result a later use decides
    fn apply_recv_overloaded(&mut self, id: u32, avs: Vec<u32>, rv: u32) -> u32 {
        let Some(cands) = self.turbofish.is_none().then(|| self.result_overloads_of(id)).flatten() else {
            return self.apply_recv(Some(id), avs, rv);
        };
        // (the receiver and the arguments, which are the same for each)
        self.apply_recv(Some(id), avs, rv);
        // Keep the constructor shared by the candidates so that consumers such
        // as `?` can constrain the result's arguments before picking an impl.
        let result = self.overloaded_result_shape(&cands).unwrap_or_else(|| self.var());
        self.result_overloads.push((cands, result, None));
        result
    }

    fn overloaded_result_shape(&mut self, candidates: &[u32]) -> Option<u32> {
        let prog = self.prog;
        let result_struct = |id| match prog.sigs[id as usize].ret {
            Ty::Struct(sid) => Some(sid),
            _ => None,
        };
        let first = result_struct(*candidates.first()?)?;
        let base = prog.base_of(first);
        let args = &prog.structs[first as usize].args;
        if args.is_empty() || !candidates[1..].iter().all(|&id| {
            result_struct(id).is_some_and(|sid| prog.base_of(sid) == base && prog.structs[sid as usize].args.len() == args.len())
        }) {
            return None;
        }
        let vars = args.iter().enumerate().map(|(i, &arg)| {
            if candidates[1..].iter().all(|&id| prog.structs[result_struct(id).unwrap() as usize].args[i] == arg) {
                self.known(arg)
            } else {
                self.var()
            }
        }).collect();
        Some(self.adt(base, vars))
    }

    /// The impls of id's trait for id's Self whose methods of id's name differ only in the trait's arguments and the
    /// result, with the same generics and a concrete result for each (`AsPrimitive<u8> for u32`, `AsPrimitive<f32> for u32`):
    /// which of them a call is, only the use of its result tells
    fn result_overloads_of(&self, id: u32) -> Option<Vec<u32>> {
        let prog = self.prog;
        let s0 = &prog.sigs[id as usize];
        let tr = s0.impl_trait.as_deref()?;
        if !s0.has_self || prog.has_param(s0.ret) {
            return None;
        }
        let group = prog.overloads.get(crate::program::overload_key(&prog.names[id as usize]));
        let group = group?;
        let base = |t: &str| t.split('<').next().unwrap_or(t).trim().to_string();
        let cands: Vec<u32> = group
            .iter()
            .copied()
            .filter(|&c| {
                let s = &prog.sigs[c as usize];
                s.has_self && s.generics == s0.generics && s.self_ty == s0.self_ty && s.params == s0.params
                    && s.impl_trait.as_deref().is_some_and(|t| base(t) == base(tr)) && !prog.has_param(s.ret)
            })
            .collect();
        let ret = |k: usize| prog.sigs[cands[k] as usize].ret;
        let distinct = (0..cands.len()).all(|i| (0..i).all(|j| ret(i) != ret(j)));
        (cands.len() > 1 && distinct && cands.contains(&id)).then_some(cands)
    }

    /// Whether two or more of the trait impls `of_trait` (overloads of one method) are of traits of the program's for
    /// instances the receiver rv may yet be, by its shape (its numeric literals not settled)
    #[cold]
    #[inline(never)]
    fn user_impls_open(&mut self, of_trait: &[u32], rv: u32) -> bool {
        let p = self.prog;
        let user = |c: u32| p.sigs[c as usize].impl_trait.as_deref().is_some_and(|tr| p.user_traits.contains(tr.split('<').next().unwrap_or(tr).trim()));
        of_trait.iter().all(|&c| user(c))
            && of_trait.iter().filter(|&&c| p.sigs[c as usize].self_ty.is_some_and(|st| self.fits(rv, st, 0))).count() > 1
    }

    /// Of the inherent methods with `self` overloading `id` (Program's overloads: impls for other instances of the
    /// type), the one whose self type the receiver `rv` fits; `id` when it has none, None when the receiver does not
    /// tell them apart yet
    /// Program::trait_scopes at the fn being inferred (a closure's at its fn's): the traits of a colliding name in scope
    /// there, as the lowering's traits_in_scope. None in the prelude, or when no trait name collides
    fn traits_in_scope(&self) -> Option<&[String]> {
        if self.prog.trait_scopes.is_empty() || !self.user {
            return None;
        }
        let (root, _, _) = self.clo_root?;
        let ii = self.prog.item_of.get(root as usize).copied().flatten()?;
        self.prog.traits_at_item(ii)
    }

    /// Of impls of several traits that the receiver fits, the one whose trait is the one of its name in scope where the
    /// call is: two traits of one name for the type, each private to its module (ppmd-rust's ppmd7 and ppmd8 `trait
    /// Records` for `Memory<B>`, whose `stamp` gives a u16 and a u32), as the lowering's pick_overload takes it
    fn scoped_trait_impl(&self, fit: &[u32]) -> Option<u32> {
        if fit.len() < 2 {
            return None;
        }
        let visible = self.traits_in_scope()?;
        let p = self.prog;
        let named = |c: u32| p.sigs[c as usize].impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim());
        let mut seen = fit.iter().copied().filter(|&c| named(c).is_some_and(|t| visible.iter().any(|v| v == t)));
        let c = seen.next()?;
        seen.next().is_none().then_some(c)
    }

    fn pick_inherent_overload(&mut self, id: u32, rv: u32) -> Option<u32> {
        let p = self.prog;
        // (by the group's name: self_method may give an overload, `W::f#1`)
        let name = &p.names[id as usize];
        let Some(group) = p.overloads.get(crate::program::overload_key(name)) else { return Some(id) };
        let inh: Vec<u32> = group.iter().copied().filter(|&c| p.sigs[c as usize].has_self && p.sigs[c as usize].impl_trait.is_none() && p.sigs[c as usize].self_ty.is_some()).collect();
        if inh.len() < 2 || !inh.contains(&id) {
            // (impls of one trait for instances of the type (the prelude's `impl Read for Cursor<Vec<u8>>` and `.. for
            // Cursor<&[u8]>`): the one the receiver is, once it is known; else the first, as before)
            let of_trait: Vec<u32> = group.iter().copied().filter(|&c| p.sigs[c as usize].has_self && p.sigs[c as usize].impl_trait.is_some() && p.sigs[c as usize].self_ty.is_some()).collect();
            if of_trait.len() >= 2 && of_trait.contains(&id) {
                if let Some(t) = self.resolve(rv) {
                    let fit: Vec<u32> = of_trait
                        .iter()
                        .copied()
                        .filter(|&c| {
                            let sig = &p.sigs[c as usize];
                            let mut sol = vec![None; sig.generics.len()];
                            sig.self_ty.is_some_and(|st| p.match_ty(st, t, &mut sol) && p.arg_refs_agree(st, t))
                        })
                        .collect();
                    if let [c] = fit.as_slice() {
                        return Some(*c);
                    }
                    if let Some(c) = self.scoped_trait_impl(&fit) {
                        return Some(c);
                    }
                    // (impls of a trait of the program's for two instances the receiver may yet be, `v.m()` of `let v =
                    // vec![1]` with `impl M for Vec<u8>` and `.. for Vec<u16>` (resolve gives the literal's i32): not the
                    // first, which would make the literal a u8. A later use may still tell, as rustc's; else no impl is for
                    // the i32)
                    if fit.is_empty() && self.user_impls_open(&of_trait, rv) {
                        return None;
                    }
                }
                // (or, while it is known only in part, the one its shape fits: `Cursor::new([])`'s `Cursor<[_; 0]>` is the
                // `Cursor<[u8; N]>` impl's)
                else {
                    let fit: Vec<u32> = of_trait.iter().copied().filter(|&c| p.sigs[c as usize].self_ty.is_some_and(|st| self.fits(rv, st, 0))).collect();
                    if let [c] = fit.as_slice() {
                        return Some(*c);
                    }
                    if let Some(c) = self.scoped_trait_impl(&fit) {
                        return Some(c);
                    }
                    if self.user_impls_open(&of_trait, rv) {
                        return None;
                    }
                }
            }
            return Some(id);
        }
        let Some(t) = self.resolve(rv) else {
            // A known part of the receiver can already rule out every other impl.
            let mut candidates = inh.into_iter().filter(|&id| {
                p.sigs[id as usize].self_ty.is_some_and(|ty| self.fits(rv, ty, 0))
            });
            let id = candidates.next()?;
            return candidates.next().is_none().then_some(id);
        };
        let fit: Vec<u32> = inh
            .iter()
            .copied()
            .filter(|&c| {
                let sig = &p.sigs[c as usize];
                let mut sol = vec![None; sig.generics.len()];
                sig.self_ty.is_some_and(|st| p.match_ty(st, t, &mut sol) && p.impl_sized_args_fit(c, &sol) && p.arg_refs_agree(st, t))
            })
            .collect();
        match fit.as_slice() {
            [c] => Some(*c),
            _ => None,
        }
    }

    /// The declaration of method n that the bound of placeholder ps declares, with the type arguments of its
    /// signature's generics the bound gives: `Self` the placeholder, the trait's parameters the bound's arguments
    /// (when it has one bound of the trait). None where no bound's trait declares it
    fn placeholder_decl(&self, ps: u32, n: &str) -> Option<(u32, Vec<Option<Ty>>)> {
        let bs = self.prog.structs[ps as usize].placeholder.clone().unwrap_or_default();
        for b in &bs {
            let tr = b.split('<').next().unwrap_or(b).trim();
            let tail = format!("::{tr}");
            let Some(ds) = self.prog.traits.get(tr).or_else(|| self.prog.traits.iter().find(|(k, _)| k.ends_with(&tail)).map(|(_, v)| v)) else { continue };
            let Some(d) = ds.iter().copied().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(n) && self.prog.sigs[d as usize].has_self) else { continue };
            let mut sol: Vec<Option<Ty>> = vec![None; self.prog.sigs[d as usize].generics.len()];
            if let Some(s0) = sol.first_mut() {
                *s0 = Some(Ty::Struct(ps));
            }
            // (the bound's arguments, where it is the only bound of its trait)
            let same = bs.iter().filter(|x| x.split('<').next().unwrap_or(x).trim() == tr).count();
            if same == 1 && b.contains('<') {
                if let Ok(f) = crate::parse::parse_file(&format!("type __B = dyn {b};")) {
                    if let Some(crate::parse::ItemKind::Type(_, _, _, Some(PTy::Dyn(dbs)))) = f.items.first().map(|i| &i.kind) {
                        if let Some(crate::parse::Bound::Trait(_, p)) = dbs.first() {
                            let args: Vec<&PTy> = p.segs.last().map(|s| s.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect()).unwrap_or_default();
                            for (i, t) in args.into_iter().enumerate() {
                                if let (Some(slot), Some(t)) = (sol.get_mut(1 + i), self.parse_ty(t)) {
                                    *slot = Some(t);
                                }
                            }
                        }
                    }
                }
            }
            return Some((d, sol));
        }
        // (a supertrait's, where no bound's own trait declares it: `i.rev()` of `I: DoubleEndedIterator`, Iterator's
        // `rev`, a `Rev<I>`; the supertrait's parameters are variables. The iterator traits' by their declarations, which
        // the prelude may not load)
        let supers = |tr: &str| -> Vec<String> {
            match self.prog.trait_supers.get(tr) {
                Some(s) => s.clone(),
                None => crate::traits::iterator_supertraits(tr).unwrap_or_default().iter().map(|s| s.to_string()).collect(),
            }
        };
        // (by depth, each trait once: crypto-bigint's `Integer` has some 70 supertraits, and `x.ct_lt(..)` of
        // `x: C::Uint` with `Uint: FixedInteger` is the CtLt's of `trait FixedInteger: .. + Integer` with `trait Integer:
        // .. + CtLt + ..`, elliptic-curve's scalar/value.rs)
        for b in &bs {
            let tr = b.split('<').next().unwrap_or(b).trim();
            let mut pending: Vec<String> = supers(tr);
            let mut seen: Vec<String> = vec![tr.to_string()];
            let mut i = 0;
            while i < pending.len() && i < 256 {
                let sup = pending[i].split('<').next().unwrap_or(&pending[i]).trim().to_string();
                i += 1;
                if seen.contains(&sup) {
                    continue;
                }
                if let Some(d) = self.prog.traits.get(sup.as_str()).and_then(|ds| ds.iter().copied()
                    .find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(n) && self.prog.sigs[d as usize].has_self))
                {
                    let mut sol: Vec<Option<Ty>> = vec![None; self.prog.sigs[d as usize].generics.len()];
                    if let Some(s0) = sol.first_mut() {
                        *s0 = Some(Ty::Struct(ps));
                    }
                    return Some((d, sol));
                }
                pending.extend(supers(&sup));
                seen.push(sup);
            }
        }
        None
    }

    /// Keep both variables across method lookup. Autoderef alone
    /// would infer the inner value for a clone of the box.
    fn box_parts(&mut self, r: u32) -> Option<(u32, u32)> {
        let mut x = self.find(r);
        for _ in 0..8 {
            match self.shape[x as usize] {
                Some(Shape::Ref(_, i)) => x = self.find(i),
                Some(Shape::Bx(i)) => return Some((x, i)),
                Some(Shape::Known(t)) => {
                    let bx @ Ty::Box(inner) = Self::strip_refs_ty(t) else { return None };
                    return Some((self.known(bx), self.known(*inner)));
                }
                _ => return None,
            }
        }
        None
    }

    /// The variable of a `Box<str>` that r is, also behind references
    fn box_str_of(&mut self, r: u32) -> Option<u32> {
        let (bx, inner) = self.box_parts(r)?;
        let inner = self.find(inner);
        matches!(self.shape[inner as usize], Some(Shape::Known(Ty::Str))).then_some(bx)
    }

    /// The `Box<[T]>` that r is, also behind references
    fn box_slice_of(&mut self, r: u32) -> Option<u32> {
        let (bx, inner) = self.box_parts(r)?;
        let inner = self.find(inner);
        matches!(self.shape[inner as usize], Some(Shape::Slc(_) | Shape::Known(Ty::Slice(_)))).then_some(bx)
    }

    /// A method n with `self` of an impl for `Box<dyn tr>` (`impl MyTrait for Box<dyn O>`), where the receiver r is
    /// such a Box (also behind references)
    fn boxed_dyn_method(&mut self, r: u32, tr: &'static String, n: &str) -> Option<u32> {
        let mut x = self.find(r);
        for _ in 0..8 {
            match self.shape[x as usize] {
                Some(Shape::Ref(_, i)) => x = self.find(i),
                Some(Shape::Bx(_)) => {
                    let t = Ty::Box(crate::types::intern(Ty::Dyn(tr)));
                    return self.prog.prim_method(t, n).filter(|&d| self.prog.sigs[d as usize].has_self);
                }
                _ => return None,
            }
        }
        None
    }

    fn written_path_type(&self, ty: &PTy) -> Option<PathNesting> {
        self.prog.path_nesting(&crate::ast_types::tysyn(ty, None).ok()?, |name| {
            self.env.params.iter().any(|(param, _)| param == name)
                || self.gen_root.is_some_and(|id| self.prog.sigs[id as usize].generics.iter().any(|(param, _)| param == name))
        })
    }

    fn is_path(&self, value: u32) -> bool {
        self.path_values.get(&value) == Some(&PathNesting::PATH)
    }

    fn copy_path_type(&mut self, from: u32, to: u32) {
        if let Some(&path) = self.path_values.get(&from) {
            self.path_values.insert(to, path);
        }
    }

    /// The standard PathBuf dereferences to Path, whose internal type is str.
    fn is_std_path_buf(&mut self, value: u32) -> bool {
        let root = self.find(value);
        let sid = match self.shape[root as usize] {
            Some(Shape::Known(Ty::Struct(sid)) | Shape::Adt(sid, ..)) => self.prog.base_of(sid),
            _ => return false,
        };
        crate::prelude::unrenamed(&self.prog.structs[sid as usize].name) == "PathBuf"
            && self.prog.struct_item.get(sid as usize).is_some_and(|&item| item >= self.prog.std_items_from)
    }

    /// `&[&Path]`, `[&Path; N]`, `Vec<&Path>` (through references): the elements are paths
    fn written_path_slice_type(&self, ty: &PTy) -> bool {
        let Ok(mut ty) = crate::ast_types::tysyn(ty, None) else { return false };
        while let crate::types::TySyn::Ref(_, inner) = ty {
            ty = *inner;
        }
        match ty {
            crate::types::TySyn::Slice(e) | crate::types::TySyn::Array(e, _) => self.prog.std_path_type(&e),
            crate::types::TySyn::App(name, args) if name == "Vec" && args.len() == 1 => self.prog.std_path_type(&args[0]),
            _ => false,
        }
    }

    /// A value whose elements a `for` loop binds as paths: a path slice parameter, a reference to one, or its `iter()`
    fn path_slice_value(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Paren(inner) | Expr::Ref(_, inner) => self.path_slice_value(inner),
            Expr::Macro(p, g, _) if macro_name(p) == "vec" => self.margs.get(&(g.as_ptr() as usize))
                .and_then(|&key| self.keep[key].first()).is_some_and(|body| self.path_slice_value(body)),
            Expr::Array(items) => !items.is_empty() && items.iter().all(|item| self.path_value(item)),
            Expr::Repeat(value, _) => self.path_value(value),
            Expr::Path(None, path) if path.segs.len() == 1 => {
                self.lookup(&path.segs[0].name).is_some_and(|v| self.path_slice_vars.contains(&v))
            }
            Expr::MethodCall(recv, m, _, args, _) if m == "iter" && args.is_empty() => self.path_slice_value(recv),
            _ => false,
        }
    }

    fn inherit_path_payload(&mut self, source: u32, payload: u32, wrapper: PathWrapper) {
        if let Some(path) = self.path_values.get(&source).and_then(|path| path.unwrap(wrapper)) {
            self.path_values.insert(payload, path);
        }
    }

    /// Keep the written result type of the signature actually selected for the call.
    fn record_path_result(&mut self, id: u32, result: u32) {
        if self.prog.track_path_values {
            if self.prog.path_returns.contains(&id) {
                self.path_values.insert(result, PathNesting::PATH);
            } else if let Some(&path) = self.prog.path_wrapped_returns.get(&id) {
                self.path_values.insert(result, path);
            }
        }
    }

    fn set_os_text(&mut self, value: u32, kind: crate::program::OsText) {
        self.os_texts.get_or_insert_with(Box::default).values.insert(value, kind);
    }

    fn record_os_text_result(&mut self, id: u32, result: u32) {
        if self.prog.track_os_text() && let Some(&kind) = self.prog.os_text_returns.get(&id) {
            self.set_os_text(result, kind);
        }
    }

    fn record_written_os_text(&mut self, variable: u32, ty: &PTy) {
        let Ok(ty) = crate::ast_types::tysyn(ty, None) else { return };
        if let Some(kind) = self.prog.os_text_type(&ty) {
            self.set_os_text(variable, kind);
        } else if let TySyn::App(name, args) = &ty
            && matches!(name.as_str(), "Option" | "std::option::Option" | "core::option::Option")
            && let [inner] = args.as_slice()
            && let Some(kind) = self.prog.os_text_type(inner)
        {
            self.os_texts.get_or_insert_with(Box::default).options.insert(variable, kind);
        }
    }

    fn propagate_os_text(&mut self, from: u32, to: u32) {
        if let Some(hints) = self.os_texts.as_deref_mut()
            && let Some(&kind) = hints.values.get(&from)
        {
            hints.values.insert(to, kind);
        }
    }

    fn record_text_constructor(&mut self, callee: &Expr, result: u32) {
        use crate::program::OsText;
        let Expr::Path(None, path) = crate::program::strip_parens(callee) else { return };
        let [owner @ .., method] = path.segs.as_slice() else { return };
        if !matches!(method.name.as_str(), "new" | "from" | "from_vec" | "default" | "with_capacity") {
            return;
        }
        let prog = self.prog;
        if prog.os_string_owner(owner) {
            self.set_os_text(result, OsText::Owned);
        } else if let Some(hints) = self.os_texts.as_deref_mut()
            && hints.values.get(&result) == Some(&OsText::Owned)
            && match owner {
                [owner] => owner.name == "String"
                    && prog.struct_index.get("String").is_some_and(|&sid| {
                        prog.struct_item.get(sid as usize).is_some_and(|&item| item >= prog.std_items_from)
                    }),
                [root, module, owner] => matches!(root.name.as_str(), "std" | "alloc")
                    && module.name == "string" && owner.name == "String",
                _ => false,
            }
        {
            // An OsString From impl can share the lowered String::from entry.
            // A constructor's written owner determines the result's text kind.
            hints.values.remove(&result);
        }
    }

    fn path_value(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Paren(inner) | Expr::Ref(_, inner) => self.path_value(inner),
            Expr::Path(None, path) if path.segs.len() == 1 => {
                self.lookup(&path.segs[0].name).is_some_and(|v| self.is_path(v))
            }
            Expr::Call(callee, _) => {
                let Expr::Path(None, path) = callee.as_ref() else { return false };
                path.segs.iter().rev().nth(1).is_some_and(|segment| segment.name == "Path")
                    && self.fn_by(path).is_some_and(|id| self.prog.names[id as usize] == "__exr_path_new")
            }
            _ => false,
        }
    }

    /// Keep the trait arguments written on a generic receiver when method
    /// lookup selects a default body on its concrete instantiation. An impl
    /// for every argument would otherwise lose the caller's constraints.
    #[cold]
    fn hint_receiver_bound(&mut self, recv: &Expr, method: u32, args: &[u32]) -> Option<()> {
        let p = self.prog;
        let sig = &p.sigs[method as usize];
        let tr = sig.trait_of.as_deref()?;
        if !sig.has_body || *p.trait_ngen.get(tr)? <= 1 { return None }
        let Ty::Param(index) = Self::strip_refs_ty(self.gen_ty(recv, 0)?) else { return None };
        let caller = &p.sigs[self.gen_root? as usize];
        let mut bounds = caller.generics.get(index as usize)?.1.iter().filter(|b| crate::traits::trait_name(b) == tr);
        let (Some(bound), None) = (bounds.next(), bounds.next()) else { return None };
        let (_, actuals) = crate::ast_summary::bound_args(bound)?;
        let names: Vec<_> = caller.generics.iter().map(|(name, _)| name.as_str()).collect();
        let instance: Vec<_> = names.iter().map(|name| {
            self.env.params.iter().find(|(n, _)| n == name).map(|(_, ty)| *ty)
        }).collect::<Option<_>>()?;
        let mut types = vec![instance[index as usize]];
        for arg in &actuals {
            let formal = p.resolve_bound_g(arg, &names, caller.self_ty).ok()?;
            let ty = if let Ty::Assoc(a) = formal && let Ty::Param(k) = a.base {
                let (member, owner) = crate::ast_types::split_trait_assoc(&a.name);
                let mut candidates = caller.generics.get(k as usize)?.1.iter().filter_map(|b| {
                    let (source, inputs) = crate::ast_summary::bound_args(b)?;
                    if owner.is_some_and(|tr| tr != source) { return None }
                    let inputs = inputs.iter().map(|syn| Some(p.subst(p.resolve_bound_g(syn, &names, caller.self_ty).ok()?, &instance))).collect::<Option<Vec<_>>>()?;
                    p.tdb.infer_binding(p, instance[k as usize], &source, member, &inputs)
                });
                let (Some(value), None) = (candidates.next(), candidates.next()) else { return None };
                value
            } else { p.subst(formal, &instance) };
            if p.has_param(ty) { return None }
            types.push(ty);
        }
        if types.len() != sig.generics.len() { return None }
        for (&var, &param) in args.iter().zip(sig.params.get(1..)?) {
            let expected = self.known(p.subst(param, &types));
            self.unify_argument(var, expected);
        }
        Some(())
    }

    /// In a trait's default body, the declared Self inherits the active trait arguments.
    #[cold]
    fn enclosing_trait_call(
        &mut self, recv: &Expr, name: &str, written: &[GArg], args: &[Expr], named: Option<&str>, expected: Option<u32>,
    ) -> Option<u32> {
        let caller = &self.prog.sigs[self.gen_root? as usize];
        let tr = caller.trait_of.as_deref()?;
        let count = *self.prog.trait_ngen.get(tr)?;
        if count <= 1 || self.clo_depth != 0 || named.is_some_and(|named| named != tr)
            || self.gen_ty(recv, 0).map(Self::strip_refs_ty) != Some(Ty::Param(0))
        {
            return None;
        }
        let id = self.prog.traits.get(tr)?.iter().copied().find(|&id| {
            let sig = &self.prog.sigs[id as usize];
            sig.has_self && sig.params.len() == args.len() + 1
                && self.prog.names[id as usize].rsplit("::").next() == Some(name)
        })?;
        let (_, types) = self.default_trait_arguments(self.gen_root?)?;
        let written_args = self.written_call_args(id, written, true).unwrap_or_default();
        let mut variables: Vec<_> = types.iter().map(|&ty| Some(self.known(ty))).collect();
        variables.resize(self.prog.sigs[id as usize].generics.len(), None);
        for (index, var) in written_args {
            variables[index] = Some(var);
        }
        let receiver = self.expr(recv);
        let args = self.argument_vars(args, Some(id), Some(receiver), written, None, expected);
        Some(self.apply_with(Some(id), args, 1, types.first().copied(), variables))
    }

    /// The one element type of the impls for `[T]` / `[T; N]` of the program's traits that declare method n, if every
    /// impl of those traits for a slice or an array is of that element and none is a blanket impl
    #[cold]
    fn sequence_impl_element(&self, n: &str) -> Option<Ty> {
        let prog = self.prog;
        let traits: Vec<&String> = prog
            .user_traits
            .iter()
            .filter(|tr| prog.traits.get(*tr).is_some_and(|ds| ds.iter().any(|&d| prog.sigs[d as usize].has_self && crate::program::PathTail::path_tail(prog.names[d as usize].as_str()) == Some(n))))
            .collect();
        if traits.is_empty() {
            return None;
        }
        let mut element = None;
        for (id, sig) in prog.sigs.iter().enumerate() {
            let Some(tr) = sig.impl_trait.as_deref() else { continue };
            let tr = tr.split('<').next().unwrap_or(tr).trim();
            // (an impl's, not the trait's own declaration with its default body)
            if !traits.iter().any(|t| t.as_str() == tr) || prog.traits.get(tr).is_some_and(|ds| ds.contains(&(id as u32))) {
                continue;
            }
            match sig.self_ty {
                Some(Ty::Slice(e) | Ty::Array(e, _)) if !self.prog.has_param(*e) => {
                    if element.is_some_and(|x| x != *e) {
                        return None;
                    }
                    element = Some(*e);
                }
                Some(t) if self.prog.has_param(t) && matches!(t, Ty::Param(_)) => return None,
                _ => {}
            }
        }
        element
    }

    /// The target of `deref` / `deref_mut` (mutable) of a type parameter's value recv, a reference in this instance:
    /// `self.image.deref()` of an `image: I` with `I: Deref` is `<I as Deref>::deref`, whose target is what I points
    /// to, not what that type's own Deref gives (image's SubImage)
    fn param_deref_target(&mut self, recv: &Expr, receiver: u32, mutable: bool) -> Option<u32> {
        self.gen_root?;
        let root = self.find(receiver);
        let target = match self.shape[root as usize]? {
            Shape::Ref(m, target) if m || !mutable => target,
            Shape::Known(Ty::Ref(m, target)) if m || !mutable => self.known(*target),
            _ => return None,
        };
        matches!(self.declared_ty(recv), Some(Ty::Param(_))).then_some(target)
    }

    /// gen_ty of a value and of its fields by their structs' definitions, `self.inner.image` of an `inner: Inner<I>`
    fn declared_ty(&self, e: &Expr) -> Option<Ty> {
        let Expr::Field(owner, name, _) = crate::program::strip_parens(e) else { return self.gen_ty(e, 0) };
        let Ty::Struct(sid) = Self::strip_refs_ty(self.declared_ty(owner)?) else { return None };
        let instance = &self.prog.structs[sid as usize];
        if let Some(field) = instance.fields.iter().find(|field| field.0 == *name) {
            return Some(field.1);
        }
        let base = &self.prog.structs[instance.base? as usize];
        let field = base.fields.iter().find(|field| field.0 == *name)?;
        (instance.args.len() == base.generics.len()).then(|| self.prog.subst(field.1, &instance.args))
    }

    /// The target of std's `deref` / `deref_mut` (mutable) that a call on receiver v takes, typeck's std_deref_call: of a
    /// `&X` / `&mut X`, X's own when X is a reference, a Box or a String, else the reference's (X); of a Box<T> or a
    /// String, theirs. None where the receiver is not known that far, or another method is the one taken (a type with a
    /// `deref` of its own)
    fn std_deref_target(&mut self, v: u32, mutable: bool) -> Option<u32> {
        let string = self.prog.struct_index.get("String").copied();
        // (one step of std's impl: Box<T>'s T, String's str, a reference's pointee; a `&T` has no DerefMut)
        let step = |me: &mut Self, v: u32| -> Option<u32> {
            let r = me.find(v);
            match me.shape[r as usize]? {
                Shape::Bx(i) => Some(i),
                Shape::Ref(m, i) if m || !mutable => Some(i),
                Shape::Known(Ty::Box(y)) => Some(me.known(*y)),
                Shape::Known(Ty::Ref(m, y)) if m || !mutable => Some(me.known(*y)),
                Shape::Known(Ty::Struct(sid)) if Some(sid) == string => Some(me.known(Ty::Str)),
                _ => None,
            }
        };
        // (an X whose own methods have no `deref`)
        let no_deref = |me: &Self, sid: u32| {
            let base = me.prog.base_of(sid);
            Some(base) != string && me.prog.std_method(sid, "deref").is_none() && me.prog.std_method(sid, "deref_mut").is_none()
                && me.prog.std_method(base, "deref").is_none() && me.prog.structs[base as usize].name != "Pin"
                && !matches!(me.prog.structs[base as usize].name.as_str(), "Vec" | "Rc" | "Arc" | "Cow" | "Ref" | "RefMut")
        };
        // (not a placeholder of a library's generic fn: its bound's impl, `T: DerefMut`, is the one the call takes)
        let plain = |me: &mut Self, x: u32| -> bool {
            let r = me.find(x);
            match me.shape[r as usize] {
                Some(Shape::Known(t)) => match t {
                    Ty::Struct(sid) => no_deref(me, sid) && !me.prog.names_placeholder(t, 0),
                    Ty::Param(_) | Ty::Dyn(_) | Ty::Assoc(_) | Ty::Never | Ty::ConstArg(_) | Ty::Vec(_) | Ty::Box(_) | Ty::Ref(..) => false,
                    t => !me.prog.has_param(t),
                },
                Some(Shape::Adt(base, ..)) => no_deref(me, base) && !me.prog.is_placeholder(base),
                Some(Shape::Arr(..) | Shape::Slc(_) | Shape::Ptr(..) | Shape::Fnp(..)) => true,
                _ => false,
            }
        };
        let r = self.find(v);
        let (pointee, by_ref) = match self.shape[r as usize]? {
            Shape::Ref(m, x) => (Some(x), m || !mutable),
            Shape::Known(Ty::Ref(m, x)) => (Some(self.known(*x)), m || !mutable),
            _ => (None, false),
        };
        let target = match pointee {
            Some(_) if !by_ref => None,
            Some(x) => {
                let xr = self.find(x);
                let shared = matches!(self.shape[xr as usize], Some(Shape::Ref(false, _) | Shape::Known(Ty::Ref(false, _))));
                match step(self, x) {
                    Some(y) if !(mutable && shared) => Some(y),
                    Some(_) => None,
                    None if plain(self, x) => Some(x),
                    None => None,
                }
            }
            None => step(self, v),
        }?;
        // (not a placeholder of a library's generic fn through the references and Boxes, whose bound's impl the
        // lowering leaves to the method call's autoderef)
        let mut cur = target;
        loop {
            let r = self.find(cur);
            let sid = match self.shape[r as usize] {
                Some(Shape::Bx(i) | Shape::Ref(_, i)) => {
                    cur = i;
                    continue;
                }
                Some(Shape::Known(Ty::Box(y) | Ty::Ref(_, y))) => {
                    cur = self.known(*y);
                    continue;
                }
                Some(Shape::Known(Ty::Struct(sid))) => sid,
                Some(Shape::Adt(base, ..)) => base,
                _ => break,
            };
            if self.prog.is_placeholder(sid) {
                return None;
            }
            break;
        }
        Some(target)
    }

    fn method_call(&mut self, recv: &Expr, n: &str, tf: &Vec<GArg>, args: &[Expr], at: crate::parse::Pos) -> u32 {
        let _place = self.call_place(at);
        // (a callback of std's Option or Result, `x.and_then(|b| b.checked_mul(&p))` of `x: Option<T>`: its input is
        //  the receiver's T as written, so a method of T's bounds is the bound's, not the instance's inherent one; before
        //  the receiver's type is known, `T::try_from(b).ok().and_then(..)`)
        if self.gen_root.is_some() && !args.is_empty() && tf.is_empty() {
            self.note_wrapped_callback_bounds(recv, n, args);
        }
        // (`Cell::from_mut(s).as_slice_of_cells()` of a slice: a `&[Cell<T>]` over its elements, the lowering's
        // `__exr_cell_slice_of(s)`)
        if n == "as_slice_of_cells" && args.is_empty() && self.prog.index.contains_key("__exr_cell_slice_of") {
            if let (Some(x), Some(&cb)) = (cell_from_mut_arg(recv), self.prog.struct_index.get("Cell")) {
                let xv = self.expr(x);
                let d = self.deref_expr(xv);
                if let Some(el) = self.elem_of(d) {
                    let c = self.adt(cb, vec![el]);
                    let sl = self.with(Shape::Slc(c));
                    return self.with(Shape::Ref(false, sl));
                }
            }
        }
        // (a generic fn named as a receiver with no type arguments written, nom's `u8.map(|x| x as i8).parse(i)` of
        // `fn u8<I, E: ParseError<I>>(input: I) -> IResult<I, u8, E>`: its pointer type with a new variable for each type
        // parameter, which the method's impl (`impl<I, O, E, F: FnMut(I) -> IResult<I, O, E>> Parser<I, O, E> for F`)
        // and the calls after it decide, as a call through the value would (gen_fn_value))
        if let Expr::Path(None, p) = crate::program::strip_parens(recv)
            && p.segs.iter().all(|s| s.args.is_empty())
            && ident(p).is_none_or(|id| self.lookup(id).is_none() && !self.prog.const_index.contains_key(id))
            && let Some(id) = self.fn_by(p)
            && let sig = &self.prog.sigs[id as usize]
            && sig.is_generic() && sig.trait_of.is_none() && sig.impl_of.is_none() && sig.impl_trait.is_none()
            && !sig.is_extern
        {
            let pointer = intern_fn(FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params: sig.pointer_params().to_vec(), ret: sig.ret });
            let mut variables = vec![None; sig.generics.len()];
            let receiver = self.expr(recv);
            let shaped = self.known_g(Ty::Fn(pointer), &mut variables);
            self.unify(receiver, shaped);
            // (the method of the blanket impl for callables, whose Fn bound relates the pointer's types to the impl's)
            if let Some(id) = self.prog.blanket_method(n)
                && let method = &self.prog.sigs[id as usize]
                && method.has_self
                && let Some(Ty::Param(k)) = method.self_ty
                && method.generics.get(k as usize).is_some_and(|(_, bounds)| bounds.iter().any(|b| matches!(crate::traits::trait_name(b), "Fn" | "FnMut" | "FnOnce")))
            {
                let avs = self.argument_vars(args, Some(id), Some(receiver), tf, None, None);
                self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
                let result = self.apply_recv(Some(id), avs, receiver);
                self.turbofish = None;
                return result;
            }
            // (or a default method of the trait of that impl, nom's `Parser::map`: Self the pointer, the trait's arguments
            // what the impl's signature (`FnMut(I) -> IResult<I, O, E>`) makes them of the pointer's types)
            if tf.is_empty()
                && let Some(id) = self.prog.blanket_method(n)
                && let method = &self.prog.sigs[id as usize]
                && method.has_self && method.self_ty.is_none()
                && let Some(tr) = method.trait_of.as_deref()
                && let Some(&count) = self.prog.trait_ngen.get(tr)
                && count > 1 && method.generics.len() >= count
                && let Some((signature, template)) = self.prog.tdb.callable_signature_template(tr, count - 1)
                && let Some((inputs, output)) = self.callable(receiver, signature.params.len())
            {
                let prog = self.prog;
                let method = &prog.sigs[id as usize];
                let mut pv: Vec<Option<u32>> = vec![None; method.generics.len()];
                pv[0] = Some(receiver);
                let mut clause: Vec<Option<u32>> = vec![];
                for (j, &arg) in template.iter().enumerate() {
                    let Ty::Param(c) = arg else { continue };
                    let v = self.var();
                    pv[1 + j] = Some(v);
                    if clause.len() <= c as usize {
                        clause.resize(c as usize + 1, None);
                    }
                    clause[c as usize] = Some(v);
                }
                for (input, &ty) in inputs.into_iter().zip(&signature.params) {
                    let k = self.known_g(ty, &mut clause);
                    self.unify(input, k);
                }
                let k = self.known_g(signature.ret, &mut clause);
                self.unify(output, k);
                let avs = self.argument_vars(args, Some(id), Some(receiver), tf, None, None);
                for (a, &p) in avs.into_iter().zip(method.params.get(1..).unwrap_or_default()) {
                    let k = self.known_g(p, &mut pv);
                    self.unify_argument(a, k);
                }
                // Method parameters can occur only in a callback bound, e.g.
                // verify<F, T> with F: FnMut(&T) -> bool.
                self.unify_fn_bounds(&method.generics, method.self_ty, &mut pv);
                return self.known_g(method.ret, &mut pv);
            }
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
        }
        // (this call's, not one in its receiver or arguments)
        let named = self.named_trait.take().filter(|(m, _)| m == n).map(|(_, t)| t);
        // (`[].as_bstr()` of a program trait whose impls for sequences are of one element type, bstr's `ByteSlice for
        // [u8]` and `for [u8; N]`: an empty array of that element, as rustc's probe of `[_; 0]` finds the one impl)
        if let Expr::Array(elems) = crate::program::strip_parens(recv)
            && elems.is_empty()
            && let Some(element) = self.sequence_impl_element(n)
        {
            let rv = self.expr(recv);
            let d = self.deref_expr(rv);
            let root = self.find(d);
            if let Some(Shape::Arr(open, 0)) = self.shape[root as usize]
                && self.resolve(open).is_none()
            {
                let k = self.known(element);
                self.unify(open, k);
            }
            self.pre_recv = Some((recv as *const Expr as usize, rv));
        }
        if n == "try_into" && tf.is_empty() && args.is_empty()
            && named.as_deref().is_none_or(|name| name == "TryInto")
            && let Some(result) = self.try_into_bound_result(recv)
        {
            self.expr(recv);
            return self.known(result);
        }
        // (`b.deref()` of a Box, `r.deref()` of a `&i32`, `s.deref()` of a String: std's impls, a reference to the target,
        // as typeck's std_deref_call lowers them)
        let deref_trait = match n { "deref" => "Deref", "deref_mut" => "DerefMut", _ => "" };
        if !deref_trait.is_empty() && tf.is_empty() && args.is_empty()
            && named.as_deref().is_none_or(|name| name == deref_trait)
            && !self.prog.std_deref_hidden(deref_trait) && self.prog.blanket_method(n).is_none()
        {
            let mutable = n == "deref_mut";
            let receiver = self.expr(recv);
            if let Some(target) = self.param_deref_target(recv, receiver, mutable).or_else(|| self.std_deref_target(receiver, mutable)) {
                return self.with(Shape::Ref(mutable, target));
            }
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
        }
        let io_position = if self.user && named.is_none() && at.line != 0 && self.prog.has_scoped_io_method(n) {
            self.source_origin.map(|(line_base, first_col)| {
                let col = at.col + if at.line == 1 { first_col } else { 0 };
                self.prog.trait_import_position(line_base + at.line, col)
            })
        } else {
            None
        };
        if let Some(id) = self.prog.path_strip_prefix
            && n == "strip_prefix" && named.is_none()
            && let [prefix] = args
        {
            let receiver = self.expr(recv);
            if self.is_path(receiver) || self.path_value(recv) {
                let prefix = self.expr(prefix);
                let result = self.apply_helper(id, tf, vec![prefix]);
                self.record_path_result(id, result);
                return result;
            }
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
        }
        let expected = self.aggregate_expected.filter(|(site, _, _)| *site == ExpectedSite::MethodReceiver(recv)).map(|(_, v, _)| v);
        // Dispatch can inspect the receiver before method_call_rest.
        // Give it the concrete signature before that first inspection.
        if let Some(v) = expected && tf.is_empty() && matches!(recv, Expr::Call(..) | Expr::Paren(..))
            && self.prog.tdb.has_callable_signatures()
            && let Some(r) = self.opaque_method_receiver(recv, n, args, v)
        {
            self.pre_recv = Some((recv as *const Expr as usize, r));
        }
        if self.gen_root.is_some() && let Some(result) = self.enclosing_trait_call(recv, n, tf, args, named.as_deref(), expected) {
            return result;
        }
        // (`bar().into()` / `bar().as_ref()` of a fn whose result is `impl Into<X>` / `impl AsRef<X>`: X / `&X`, as
        // rustc knows the result by its bounds alone, not by the hidden type zustc puts in the fn's signature)
        if !self.prog.opaque_return_bounds.is_empty() && args.is_empty() && tf.is_empty()
            && let Some(trait_name) = match n { "into" => Some("Into"), "as_ref" => Some("AsRef"), _ => None }
            && named.as_deref().is_none_or(|name| name == trait_name)
        {
            if let Some((id, target)) = self.opaque_conversion(recv, trait_name) {
                if self.prog.sigs[id as usize].generics.is_empty() {
                    let _ = self.expr(recv);
                    return self.known(if n == "into" { target } else { Ty::Ref(false, intern(target)) });
                }
                // (of a generic fn's: X with the call's type arguments, the solver's last_opaque_call, whose untyped
                // literals wait for what X is expected to be (conversion_callee). The receiver is inferred once: the
                // lookup below takes it)
                self.last_opaque_call = None;
                let outer = self.conversion_callee.replace(id);
                let receiver = self.expr(recv);
                self.conversion_callee = outer;
                self.pre_recv = Some((recv as *const Expr as usize, receiver));
                if let Some((callee, mut arguments)) = self.last_opaque_call.take() && callee == id {
                    let target = self.known_g(target, &mut arguments);
                    let _ = self.expr(recv);
                    return if n == "into" { target } else { self.with(Shape::Ref(false, target)) };
                }
            }
        }
        if n == "into" && args.is_empty() && tf.is_empty()
            && named.as_deref().is_none_or(|name| name == "Into")
            && self.prog.user_trait_methods(n).is_empty()
            && !self.prog.user_traits.contains("Into") && !self.prog.user_traits.contains("From")
        {
            let receiver = self.expr(recv);
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
            // (in a generic fn's instance, a receiver of the type its one parameter with an `Into<X>` bound is: X, as
            // rustc's body takes the bound before std's `impl<T> Into<T> for T`, `xs.iter().map(|&x| x.into())
            // .sum::<f64>()` of `T: Into<f64>` with T = f32). Not of another conversion's result, nor of a value
            // written of a type that is no parameter: `p.into().into()` of `P: Into<Probability>` with P =
            // Probability, whose second `into` is Probability's, to the f64 its use takes (proptest's
            // `option::weighted`)
            let mut inner = recv;
            while let Expr::Paren(i) = inner {
                inner = i;
            }
            let converted = matches!(inner, Expr::MethodCall(_, m, g, a, _) if m == "into" && g.is_empty() && a.is_empty());
            if !converted && self.gen_ty(recv, 0).is_none_or(|g| matches!(Self::strip_refs_ty(g), Ty::Param(_)))
                && let Some((target, written)) = self.param_into_target(receiver)
            {
                let _ = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
                let result = self.known(target);
                if self.prog.track_os_text() && let Some(kind) = self.prog.os_text_type(&written) {
                    self.set_os_text(result, kind);
                }
                return result;
            }
            // (or of a type a where clause bounds with one `Into<X>`: X, the where clause before the other impls
            // (`fut.await.map_err(|e| e.into())?` of `C::Error: Into<BoxError>`); for a receiver not known yet, at
            // the end of the body (pred_intos)
            if self.pred_into_bounds() {
                match self.resolve(receiver) {
                    Some(t) => {
                        if let Some(target) = self.pred_into_target(t) {
                            let _ = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
                            return self.known(target);
                        }
                    }
                    None => {
                        let result = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
                        self.pred_intos.push((receiver, result));
                        return result;
                    }
                }
            }
            let root = self.find(receiver);
            if self.shape[root as usize].is_none() && self.int_lit[root as usize] && self.prog.impl_targs.contains_key("From") {
                let result = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
                self.int_into_conversions.push((receiver, result));
                return result;
            }
            if let Some(Shape::Adt(base, _, 1)) = self.shape[root as usize] && self.is_vec(base) {
                let method = self.prog.self_method(base, n);
                if method.is_none() {
                    let result = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
                    self.vec_into_conversions.push((receiver, result));
                    return result;
                }
                // An explicit Into must not fix an open Vec to its own
                // input while a From conversion to the same target fits.
                if let Some(id) = method
                    && let sig = &self.prog.sigs[id as usize]
                    && sig.impl_trait.as_deref().is_some_and(|tr| crate::traits::trait_name(tr) == "Into")
                    && self.resolve(receiver).is_none()
                    && let Some(input) = sig.self_ty && !self.prog.has_param(input)
                    && self.fits(receiver, input, 0)
                    && self.unique_from_source(receiver, sig.ret).is_some_and(|other| other != input)
                {
                    self.pre_recv = None;
                    let result = self.var();
                    self.vec_into_conversions.push((receiver, result));
                    return result;
                }
            }
            // (a struct of the program with a parameter left open, `pass_usize(x).into()` given where `ArgReg<'_, A2>`
            // is taken (rustix's syscall! arguments): finish_adt_into_conversions)
            // (or an array with one, `[1, 2].into()` as a `(u8, u8)`)
            let open = match self.shape[root as usize] {
                Some(Shape::Adt(base, _, count)) => {
                    count > 0 && !self.is_vec(base) && self.prog.self_method(base, n).is_none()
                        && (self.prog.is_tuple(base) || self.resolve(receiver).is_none())
                }
                Some(Shape::Arr(element, _)) => self.holds_int_lit(element, 0),
                _ => false,
            };
            if open {
                let result = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
                self.adt_into_conversions.push((receiver, result));
                return result;
            }
        }
        // A byte reader can implement the same extension trait for several
        // integer widths. Only the error type is common to all results. Leave
        // the success type open for constraints on the value after `?`.
        if args.is_empty() && tf.is_empty() && named.is_none()
            && let Some(&id) = self.prog.blanket.get(n)
            && self.prog.blanket_all.contains_key(n)
            && let sig = &self.prog.sigs[id as usize]
            && sig.generics.first().is_some_and(|(_, bs)| bs.iter().any(|b| b == "Read"))
            && let Ty::Struct(sid) = sig.ret
            && let Some(&result) = self.prog.struct_index.get("Result")
            && self.prog.base_of(sid) == result
            && let [_, error] = self.prog.structs[sid as usize].args.as_slice()
            && !self.prog.has_param(*error)
        {
            let r = self.expr(recv);
            if !matches!(self.resolve(r), Some(Ty::Ref(false, Ty::Slice(Ty::U8)))) {
                self.pre_recv = Some((recv as *const Expr as usize, r));
            } else {
                let error = self.known(*error);
                let value = self.var();
                return self.adt(result, vec![value, error]);
            }
        }
        // (#360: a receiver of a number, a char, a bool, a str, a slice or an array under references, beside a method of
        // the program's traits of the name: rustc's probe, Program::prim_probe, as the code generator's)
        let of_param = |this: &Self| {
            let mut g = this.gen_ty(recv, 0);
            while let Some(Ty::Ref(_, i)) = g {
                g = Some(*i);
            }
            matches!(g, Some(Ty::Param(_)))
        };
        if self.user && named.is_none() && self.prog.has_receiver_competition(n) && !of_param(self) {
            let receiver = self.expr(recv);
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
            if let Some(ty) = self.resolve(receiver)
                && let Some((id, derefs, borrow)) = self.prog.competing_receiver(ty, n, || {
                    let (line_base, first_col) = self.source_origin?;
                    let col = at.col + if at.line == 1 { first_col } else { 0 };
                    Some(self.prog.trait_import_position(line_base + at.line, col))
                })
                && let Some(result) = self.apply_pick(ty, id, derefs, borrow, tf, args, expected)
            {
                return result;
            }
        }
        // (a method of an impl for a reference, `impl Tr for &str`, which rustc's probe finds at a type the receiver
        // dereferences to)
        if self.user && named.is_none() && self.prog.has_ref_self_method(n) {
            let written = self.gen_ty(recv, 0);
            let bound = written.and_then(crate::program::refs_to_param);
            let receiver = self.expr(recv);
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
            self.narrow_to_ref_impl(receiver, n);
            if let Some(ty) = self.resolve(receiver)
                && (written.is_some() || !crate::program::reference_of_param(ty, &self.env.params, self.body_root().and_then(|root| self.prog.sigs.get(root as usize))))
                && let Some((id, derefs, borrow)) = self.prog.ref_self_pick(ty, n, bound)
                && let Some(result) = self.apply_pick(ty, id, derefs, borrow, tf, args, expected)
            {
                return result;
            }
        }
        // (a type of the program's beside std's trait of the name: rustc's probe chooses, of the traits in scope)
        if self.user && named.is_none() && at.line != 0 && self.prog.own_call_name(n) && !of_param(self) {
            let receiver = self.expr(recv);
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
            if let Some(ty) = self.resolve(receiver).filter(|&ty| self.env.params.is_empty() || !self.prog.has_base_args(ty)) {
                let found = self.prog.own_call_probe(ty, n, self.body_root(), || {
                    let (line_base, first_col) = self.source_origin?;
                    let col = at.col + if at.line == 1 { first_col } else { 0 };
                    Some(self.prog.trait_import_position(line_base + at.line, col))
                });
                match found {
                    Some(crate::program::OwnCall::Own(id, derefs, autoref)) => {
                        if let Some(result) = self.apply_pick(ty, id, derefs, autoref, tf, args, expected) {
                            return result;
                        }
                    }
                    // (std's `impl<T: Clone> ToOwned for T`: a clone)
                    Some(crate::program::OwnCall::Std("ToOwned", of)) if args.is_empty() && tf.is_empty() && !matches!(of, Ty::Str | Ty::Slice(_)) => {
                        self.named_trait = Some(("clone".to_string(), "Clone".to_string()));
                        return self.method_call(recv, "clone", tf, args, at);
                    }
                    // (the larger of two references: std's `impl<A: Ord> Ord for &A`)
                    Some(crate::program::OwnCall::Std("Ord", of)) if matches!(n, "max" | "min") && tf.is_empty()
                        && of == ty && matches!(ty, Ty::Ref(..)) && let [other] = args =>
                    {
                        self.pre_recv = None;
                        let given = self.expr(other);
                        self.unify(given, receiver);
                        return receiver;
                    }
                    Some(crate::program::OwnCall::Std(tr, _)) => {
                        self.named_trait = Some((n.to_string(), tr.to_string()));
                        return self.method_call(recv, n, tf, args, at);
                    }
                    _ => {}
                }
            }
        }
        // (the larger of two references, `a.max(b)` of an `a: &W`: std's `impl<A: Ord> Ord for &A`, at the receiver's
        // own step)
        if matches!(n, "max" | "min") && tf.is_empty() && let [other] = args
            && named.as_deref().is_none_or(|tr| tr == "Ord")
        {
            let receiver = self.expr(recv);
            if self.ref_is_ord(receiver, n) && self.prog.user_trait_methods(n).is_empty() {
                let given = self.expr(other);
                self.unify(given, receiver);
                return receiver;
            }
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
        }
        if self.user && named.is_none() && self.prog.has_scoped_scalar_method(n) && !of_param(self)
            && let Some((line_base, first_col)) = self.source_origin
            && at.line != 0
        {
            let receiver = self.expr(recv);
            self.pre_recv = Some((recv as *const Expr as usize, receiver));
            let col = at.col + if at.line == 1 { first_col } else { 0 };
            let position = self.prog.trait_import_position(line_base + at.line, col);
            if let Some(ty) = self.resolve(receiver).filter(|t| !self.prog.has_param(*t))
                && let Ok(Some(crate::program::PrimPick::Fn(id, derefs, autoref))) = self.prog.scoped_scalar_method(ty, n, position)
                && let Some(result) = self.apply_pick(ty, id, derefs, autoref, tf, args, expected)
            {
                return result;
            }
        }
        // (where no scope of colliding trait names covers the fn: a dependency's part has its own, of its crates whose
        // trait names collide, and the rest of the program none)
        let unscoped = self.prog.trait_scopes.is_empty() || self.clo_root.is_some() && self.traits_in_scope().is_none();
        if self.user && unscoped && !self.prog.user_trait_methods(n).is_empty() && !of_param(self) {
            let r = self.expr(recv);
            self.pre_recv = Some((recv as *const Expr as usize, r));
            // (the receiver's shape under its references, before resolving it whole: only a number's, a char's, a bool's,
            // a str's, a slice's or an array's (an integer or float literal's too) can be prim_probe's)
            let prim_like = |s: &mut Solver<'_>| {
                let mut v = s.find(r);
                for _ in 0..16 {
                    match s.shape[v as usize] {
                        Some(Shape::Ref(_, i)) => v = s.find(i),
                        Some(Shape::Known(mut t)) => {
                            while let Ty::Ref(_, i) = t {
                                t = *i;
                            }
                            return t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str | Ty::Slice(_) | Ty::Array(..));
                        }
                        Some(Shape::Arr(..) | Shape::Slc(_)) => return true,
                        None => return s.int_lit[v as usize] || s.float_lit[v as usize],
                        _ => return false,
                    }
                }
                false
            };
            // An unsuffixed float can select a unique extension trait before
            // defaulting to f64, including an impl for &f32 reached by autoref.
            let root = self.find(r) as usize;
            if self.float_lit[root] && self.shape[root].is_none() {
                let mut matches = [Ty::F32, Ty::F64].into_iter().filter(|&ty| {
                    matches!(self.prog.prim_probe(ty, n, named.as_deref()), Some(crate::program::PrimPick::Fn(..)))
                });
                if let Some(ty) = matches.next() && matches.next().is_none() {
                    let receiver = self.known(ty);
                    self.unify(r, receiver);
                }
            }
            if let Some(t) = if prim_like(&mut self.s) { self.resolve(r) } else { None }.filter(|t| !self.prog.has_param(*t)) {
                match self.prog.prim_probe(t, n, named.as_deref()) {
                    Some(crate::program::PrimPick::Fn(f, derefs, autoref)) => {
                        if let Some(v) = self.apply_pick(t, f, derefs, autoref, tf, args, expected) {
                            return v;
                        }
                    }
                    Some(crate::program::PrimPick::Own) => {
                        self.prim_own = true;
                        let v = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
                        self.pre_recv = None;
                        return v;
                    }
                    None => {}
                }
            }
        }
        // (a method of an impl for references to a type parameter that rustc's probe takes: that impl's fn, or the
        // trait's default with Self the reference, as the code generator's ref_impl_pick (#144))
        if !self.prog.ref_dispatch.is_empty() && self.prog.ref_dispatch.contains_key(n) {
            if let Some(r) = self.ref_impl_method(recv, n, tf, args, named.as_deref(), expected) {
                return r;
            }
            let r = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
            self.pre_recv = None;
            return r;
        }
        let result = self.method_call_rest(recv, n, tf, args, expected, io_position, named.as_deref());
        // In a concrete body no generic bound can select between results.
        // Defer reporting until all uses of the call have been inferred.
        let prog = self.prog;
        if self.user && self.env.params.is_empty() && named.is_none()
            && let Some((candidates, var, pos)) = self.result_overloads.last_mut()
            && *var == result
            && prog.sigs[candidates[0] as usize].impl_trait.as_deref()
                .is_some_and(|tr| prog.user_traits.contains(tr.split('<').next().unwrap_or(tr).trim()))
        {
            *pos = Some(at);
        }
        if self.prog.track_path_values && n == "as_ref" && args.is_empty() && tf.is_empty()
            && named.as_deref().is_none_or(|trait_name| trait_name == "AsRef")
            && self.path_as_ref_bound(recv)
        {
            self.path_values.insert(result, PathNesting::PATH);
        }
        result
    }

    /// Keep the nominal Path type of a parameter with a unique standard AsRef bound.
    fn path_as_ref_bound(&self, receiver: &Expr) -> bool {
        if self.prog.user_traits.contains("AsRef") {
            return false;
        }
        let Some(Ty::Param(index)) = self.gen_ty(receiver, 0).map(Self::strip_refs_ty) else { return false };
        let Some(root) = self.gen_root else { return false };
        let generics = &self.prog.sigs[root as usize].generics;
        let Some((_, bounds)) = generics.get(index as usize) else { return false };
        let mut targets = bounds.iter().filter_map(|bound| {
            let name = bound.split_once('<')?.0.trim().trim_start_matches("::");
            if !matches!(name, "AsRef" | "std::convert::AsRef" | "core::convert::AsRef") {
                return None;
            }
            crate::ast_summary::bound_args(bound).map(|(_, arguments)| arguments)
        });
        let is_path = |arguments: Vec<crate::types::TySyn>| {
            matches!(arguments.as_slice(), [target @ crate::types::TySyn::Named(name)]
                if !generics.iter().any(|(parameter, _)| parameter == name) && self.prog.std_path_type(target))
        };
        targets.next().is_some_and(is_path) && targets.all(is_path)
    }

    /// The written conversion bound determines the result before primitive method inference.
    #[cold]
    fn try_into_bound_result(&self, receiver: &Expr) -> Option<Ty> {
        use crate::types::TySyn;

        let prog = self.prog;
        if prog.user_traits.contains("TryInto") || prog.user_traits.contains("TryFrom")
            || (self.edition < 2021 && !prog.use_names.contains("TryInto"))
        {
            return None;
        }
        let Ty::Param(parameter) = self.gen_ty(receiver, 0)? else { return None };
        let sig = prog.sigs.get(self.gen_root? as usize)?;
        let (name, bounds) = sig.generics.get(parameter as usize)?;
        let mut target = None;
        for (trait_name, arguments) in bounds.iter().filter_map(|bound| crate::ast_summary::bound_args(bound)) {
            if trait_name.rsplit("::").next() != Some("TryInto") {
                continue;
            }
            let [argument] = arguments.as_slice() else { continue };
            if target.as_ref().is_some_and(|earlier| earlier != argument) {
                return None;
            }
            target = Some(argument.clone());
        }
        let target = target?;
        let projection = TySyn::Assoc(
            Box::new(TySyn::Tuple(vec![TySyn::Named(name.clone()), target.clone()])),
            format!("{}TryInto#Error", crate::ast_types::TARGS_PREFIX),
        );
        let result = TySyn::App("Result".to_string(), vec![target, projection]);
        prog.resolve_env_edition(&result, self.env, self.edition).ok()
    }

    /// Of the methods named n that the receiver's instance has (id, the one its lookup took, the others of its name, and
    /// a blanket impl's), the one of the trait that the bounds of the receiver's type parameter (gen_ty) declare it in,
    /// when that is another than id's and only one of them is of it
    #[cold]
    #[inline(never)]
    fn bound_trait_pick(&self, recv: &Expr, n: &str, id: u32) -> Option<u32> {
        let prog = self.prog;
        let mut g = self.gen_ty(recv, 0)?;
        while let Ty::Ref(_, i) = g {
            g = *i;
        }
        let Ty::Param(k) = g else { return None };
        let (_, bounds) = prog.sigs.get(self.gen_root? as usize)?.generics.get(k as usize)?;
        let short = |tr: &str| tr.split('<').next().unwrap_or(tr).trim().rsplit("::").next().unwrap_or(tr).to_string();
        let trait_of = |c: u32| prog.sigs[c as usize].impl_trait.as_deref().or(prog.sigs[c as usize].trait_of.as_deref()).map(short);
        // (the bound's trait that declares n, or whose supertrait does)
        let mut declaring = bounds.iter().filter_map(|b| {
            let tr = b.split('<').next().unwrap_or(b).trim();
            prog.dyn_methods(tr).into_iter().find(|&d| prog.names[d as usize].rsplit("::").next() == Some(n)).and_then(trait_of)
        });
        let want = declaring.next()?;
        if declaring.next().is_some() || trait_of(id).as_deref() == Some(want.as_str()) {
            return None;
        }
        let name = &prog.names[id as usize];
        let mut picks = std::iter::once(id)
            .chain(prog.overloads.get(name.split('#').next().unwrap_or(name)).into_iter().flatten().copied())
            .chain(prog.blanket_method(n))
            .filter(|&c| prog.sigs[c as usize].has_self && trait_of(c).as_deref() == Some(want.as_str()));
        let pick = picks.next()?;
        picks.all(|c| c == pick).then_some(pick)
    }

    /// Of the impls of the trait of id, a method of an impl of a generic trait, the one whose self type and trait arguments
    /// are the receiver's and those the bound of its type parameter (gen_ty) writes, where id's header does not give them
    /// (or its bounds fail of them, `impl<T: AsRef<Str>> Desc<Class> for T` beside `impl<T: AsRef<T>> Desc<T> for T` for
    /// Class itself (jni)) and one other's does
    #[cold]
    #[inline(never)]
    fn bound_targs_pick(&self, recv: &Expr, n: &str, id: u32) -> Option<u32> {
        let prog = self.prog;
        let generics = &prog.sigs.get(self.gen_root? as usize)?.generics;
        let k = if let Expr::Call(callee, args) = recv
            && let Some(Ty::Param(f)) = self.gen_ty(callee, 0)
            && let Some(k) = crate::ast_summary::callable_result_param(generics, f, args.len())
        {
            k
        } else {
            if self.clo_depth != 0 { return None; }
            let Ty::Param(k) = self.gen_ty(recv, 0)? else { return None };
            k as usize
        };
        prog.bound_impl_override(generics, &self.env, k, n, id)
    }

    /// The arguments of a call of id, a method of an impl of a generic trait with parameters its self type does not name,
    /// on a value of a type parameter (gen_ty): of the types that the trait's arguments of the parameter's bound give
    /// them, `f.call(&x)` of `F: for<'a> Tr<&'a isize>` at a type with an `impl<'a, T> Tr<&'a T>`, whose `let x = 3;`
    /// is an isize (the code generator's impl_args_from_caller_bound)
    fn arguments_by_bound(&mut self, recv: &Expr, id: u32, args: &[u32]) {
        if args.is_empty() || self.gen_root.is_none() || !self.prog.generic_impl_fn_targs.contains_key(&id) {
            return;
        }
        if let Some(params) = self.params_by_bound(recv, id) {
            for (&arg, param) in args.iter().zip(params) {
                if let Some(param) = param {
                    let param = self.known(param);
                    self.unify_argument(arg, param);
                }
            }
        }
    }

    /// arguments_by_bound's types, of the parameters after self that the bound's arguments tell and the receiver does not
    #[cold]
    fn params_by_bound(&self, recv: &Expr, id: u32) -> Option<Vec<Option<Ty>>> {
        let prog = self.prog;
        let Ty::Param(k) = Self::strip_refs_ty(self.gen_ty(recv, 0)?) else { return None };
        let generics = &prog.sigs.get(self.gen_root? as usize)?.generics;
        let sig = &prog.sigs[id as usize];
        let tr = crate::traits::trait_name(sig.impl_trait.as_deref()?);
        let mut written = generics.get(k as usize)?.1.iter()
            .filter(|bound| crate::ast_summary::bound_args(bound).is_some_and(|(name, _)| name.rsplit("::").next() == Some(tr)));
        let (Some(bound), None) = (written.next(), written.next()) else { return None };
        let names: Vec<&str> = generics.iter().map(|(name, _)| name.as_str()).collect();
        let types = names.iter().map(|name| self.env.params.iter().rev().find(|(n, _)| n == name).map(|&(_, ty)| ty)).collect::<Option<Vec<Ty>>>()?;
        let targs = prog.bound_targs(bound, &names, &types)?;
        let patterns = &prog.generic_impl_fn_targs[&id];
        let mut sol = vec![None; sig.generics.len()];
        if patterns.len() != targs.len() || !patterns.iter().zip(targs).all(|(&pattern, ty)| prog.match_ty_exact(pattern, ty, &mut sol)) {
            return None;
        }
        Some(sig.params.iter().skip(1).map(|&param| {
            let ty = prog.partial_subst(param, &sol);
            (ty != param && !prog.has_param(ty) && !prog.mentions_assoc(ty)).then_some(ty)
        }).collect())
    }

    /// method_call's for a method in Program::ref_dispatch: the probe's walk (Program::ref_impl_walk) of the receiver's
    /// type, of a type parameter as the generic body writes it (gen_ty) or of a type of its own. None where it takes
    /// another method, method_call_rest's (the receiver inferred is kept for it, pre_recv)
    #[cold]
    #[inline(never)]
    fn ref_impl_method(&mut self, recv: &Expr, n: &str, tf: &Vec<GArg>, args: &[Expr], named: Option<&str>, expected: Option<u32>) -> Option<u32> {
        let prog = self.prog;
        let all = prog.ref_dispatch.get(n)?;
        let r = self.expr(recv);
        self.pre_recv = Some((recv as *const Expr as usize, r));
        let t = self.resolve(r).filter(|t| !prog.has_param(*t))?;
        let g = if self.clo_depth == 0 { self.gen_ty(recv, 0) } else { None };
        let (mut param, mut k) = (None, 0usize);
        if let Some(mut g) = g {
            while let Ty::Ref(_, i) = g {
                g = *i;
                k += 1;
            }
            if let Ty::Param(i) = g {
                param = Some(i as usize);
            }
        }
        // (a receiver of a type of its own: only in the program's own code, where its traits are in scope, as the
        // code generator's ref_impl_pick)
        if param.is_none() && !self.user {
            return None;
        }
        let gens = self.gen_root.and_then(|r| prog.sigs.get(r as usize)).map(|s| s.generics.as_slice()).unwrap_or(&[]);
        let (f, derefs, autoref) = prog.ref_impl_walk(all, t, n, param, k, gens, named, &|x| prog.ref_own_method(x, n))?;
        if k == 0 && let Some(p) = param && prog.ref_pick_of_other_targs(f, t, p, gens, self.env) {
            return None;
        }
        self.apply_pick(t, f, derefs, autoref, tf, args, expected)
    }

    /// The call of fn f the probe took for a receiver of type t (inferred, in pre_recv), through its derefs and the
    /// autoref: its arguments inferred against f's signature, with Self what the adjusted receiver makes it
    fn apply_pick(&mut self, t: Ty, f: u32, derefs: usize, autoref: Option<bool>, tf: &Vec<GArg>, args: &[Expr], expected: Option<u32>) -> Option<u32> {
        let prog = self.prog;
        // (Self: the receiver through its derefs and the autoref, or what that points to for a `&self` / `&mut self`)
        let mut st = t;
        for _ in 0..derefs {
            st = prog.probe_step(st)?;
        }
        if let Some(m) = autoref {
            st = Ty::Ref(m, intern(st));
        }
        st = prog.unsized_receiver(f, st);
        if matches!(prog.recv_code(f), 1 | 2) {
            st = match st {
                Ty::Ref(_, i) => *i,
                _ => return None,
            };
        }
        self.pre_recv = None;
        let sv = self.known(st);
        let avs = self.argument_vars(args, Some(f), Some(sv), tf, None, expected);
        self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
        let r = self.apply_recv(Some(f), avs, sv);
        self.turbofish = None;
        Some(r)
    }

    /// Retain a shape such as `Fut<Vec<_>>` so lowering can finish the call's type arguments.
    fn open_future_operand(&mut self, operand: u32) -> Option<Ty> {
        if self.resolve(operand).is_some() {
            return None;
        }
        let Ty::Struct(sid) = self.future_operand_shape(operand, &mut 32)? else { return None };
        self.prog.structs[sid as usize].args.iter().any(|&arg| arg != Ty::Param(crate::program::HOLE))
            .then_some(Ty::Struct(sid))
    }

    fn future_operand_shape(&mut self, v: u32, budget: &mut u32) -> Option<Ty> {
        if let Some(ty) = self.resolve(v) {
            return Some(ty);
        }
        *budget = budget.checked_sub(1)?;
        let root = self.find(v);
        let Some(Shape::Adt(base, start, len)) = self.shape[root as usize] else { return None };
        let hole = Ty::Param(crate::program::HOLE);
        let args: Vec<_> = (start..start + len)
            .map(|i| self.future_operand_shape(self.adt_args[i as usize], budget).unwrap_or(hole))
            .collect();
        self.prog.instantiate(base, args).ok().map(Ty::Struct)
    }

    /// The value of `x.await` for x's variable v
    fn await_output(&mut self, v: u32, depth: u32) -> u32 {
        let r = self.find(v);
        match self.shape[r as usize] {
            // (std's Ready, and an `async` block's `__AsyncFut<T>` (its T maybe still to be inferred): T)
            Some(Shape::Adt(sid, start, len)) if self.prog.is_std_ready(sid) || self.prog.is_async_fut(sid) => self.adt_vars_of(start, len).first().copied().unwrap_or(v),
            // (`Pin<Box<F>>` (`Box::pin(fut)`) and `&mut F`: F's)
            Some(Shape::Adt(sid, start, len)) if depth < 4 && self.prog.is_prelude_pin(sid) => {
                let Some(a) = self.adt_vars_of(start, len).first().copied() else { return v };
                let ra = self.find(a);
                match self.shape[ra as usize] {
                    Some(Shape::Bx(i) | Shape::Ref(true, i)) => self.await_output(i, depth + 1),
                    _ => v,
                }
            }
            Some(Shape::Ref(true, i)) if depth < 4 => self.await_output(i, depth + 1),
            Some(Shape::Known(Ty::Struct(sid))) if self.prog.is_std_ready(sid) => self.prog.structs[sid as usize].args.first().copied().map_or(v, |t| self.known(t)),
            // (a future the program implements or gets, polled where it stands: its Output)
            Some(Shape::Known(t)) => self.prog.future_output(t)
                .or_else(|| self.prog.assoc_of_trait(t, "Output", "IntoFuture"))
                .map_or(v, |o| self.known(o)),
            // (a program's future whose arguments are still open (`Timeout<F::IntoFuture>` of a generic body, solved
            // later): its Output is no type known here, not the future itself)
            // (one whose arguments are variables, `JoinHandle<?T>` of `spawn(..)`: the impl's Output over them,
            // `Result<?T, JoinError>`, so that the value's type is the future's, not one a literal's default settles)
            Some(Shape::Adt(sid, _, _)) if self.prog.std_method(sid, "poll").is_some() => {
                let name = format!("{}Future:Output", crate::ast_types::TRAIT_ASSOC);
                self.assoc_var(v, &name).unwrap_or_else(|| self.var())
            }
            _ => v,
        }
    }

    /// The trait whose method the call e is in the generic body, with the steps its receiver is dereferenced by
    /// (Program::bound_calls). The body is inferred with placeholders once, at the first such call
    #[cold]
    fn bound_call(&mut self, at: crate::parse::Pos, e: &Expr) -> Option<crate::program::BoundCall> {
        let root = self.body_root()?;
        if self.prog.sigs.get(root as usize)?.generics.is_empty() {
            return None;
        }
        let key = (at, expr_hash(e));
        if let Some(call) = self.written_bound_call(root, key, e) {
            return Some(call);
        }
        if self.bound_calls.is_none() {
            self.bound_calls = Some(self.infer_bound_calls(root));
        }
        let call = self.bound_calls.as_ref()?.as_ref()?.get(&key)?.clone();
        if call.is_none() && let Expr::MethodCall(recv, ..) = e {
            self.own_method_receiver = &**recv as *const Expr as usize;
        }
        call
    }

    /// bound_call where the type the body writes of the receiver says it (gen_ty), without the inference of the body
    #[cold]
    fn written_bound_call(&mut self, root: u32, key: (crate::parse::Pos, u64), e: &Expr) -> Option<crate::program::BoundCall> {
        let Expr::MethodCall(recv, name, ..) = e else { return None };
        let (_, _, body) = self.own_body?;
        let mut place = &**recv;
        while let Expr::Paren(i) | Expr::Ref(_, i) | Expr::Unary(_, i, _) | Expr::Field(i, ..) | Expr::Index(i, ..) = place { place = i; }
        // (not of a binding with another's variable, as `y` of `let y = -x;` has x's where x is a number: gen_ty gives the
        // type of x)
        if let Expr::Path(None, p) = place && let [segment] = p.segs.as_slice() {
            let variable = self.lookup(&segment.name)?;
            if self.scopes.iter().flatten().any(|(name, other)| *other == variable && *name != segment.name) { return None; }
        }
        let ty = self.gen_ty(recv, 0)?;
        let call = self.prog.bound_declaring(self.prog.subst(ty, &self.prog.placeholder_args(root)), name)?;
        // SAFETY: the body outlives its inference.
        let hash = *self.body_hash.get_or_insert_with(|| crate::ast_closure::block_hash(unsafe { &*body }));
        self.prog.add_bound_calls(root, hash, std::iter::once((key, Some(call.clone()))).collect(), false);
        Some(call)
    }

    /// Whether the type the receiver of a call of a std bound's method dereferences to in this instance has another
    /// method of the name (Program::std_beside_namesake), so that the call must name its trait
    #[cold]
    fn std_bound_beside_namesake(&mut self, recv: &Expr, n: &str, call: &crate::program::BoundCall) -> bool {
        let mut receiver = self.expr(recv);
        self.pre_recv = Some((recv as *const Expr as usize, receiver));
        for _ in 0..call.steps + call.pointer as u8 { receiver = self.deref_var(receiver); }
        self.resolve(receiver).is_some_and(|ty| self.prog.std_beside_namesake(ty, n).is_some())
    }

    /// The call of a bound's method on the type the receiver dereferences to in this instance, by as many steps as in the
    /// generic body: not the type's own method of the name. None where the type is not known yet
    #[cold]
    fn bound_trait_call(&mut self, recv: &Expr, n: &str, tf: &Vec<GArg>, args: &[Expr], call: &crate::program::BoundCall) -> Option<u32> {
        let prog = self.prog;
        let tr = call.tr.as_str();
        let mut receiver = self.expr(recv);
        self.pre_recv = Some((recv as *const Expr as usize, receiver));
        for _ in 0..call.steps + call.pointer as u8 { receiver = self.deref_var(receiver); }
        let ty = self.resolve(receiver)?;
        if let Some(bound) = &call.bound {
            // (the trait's own declaration, at the bound's arguments)
            let mut arguments = prog.bound_arguments(self.body_root()?, bound, &self.env.params)?;
            prog.fill_trait_type_defaults(tr, ty, &mut arguments).ok()?;
            let own = prog.trait_ngen.get(tr).copied().unwrap_or(1);
            if arguments.len() + 1 != own { return None; }
            // (or the method of the one impl for them, whose result is not a projection of Self: several impls for Self may
            // each give the associated type its own type)
            let (id, types) = match prog.impl_method_for(ty, tr, &arguments, n) {
                Some(found) => found,
                None => (prog.trait_declaration(tr, n)?, std::iter::once(ty).chain(arguments).map(Some).collect()),
            };
            self.pre_recv = None;
            let mut variables: Vec<_> = types.into_iter().map(|ty| ty.map(|ty| self.known(ty))).collect();
            variables.resize(prog.sigs[id as usize].generics.len(), None);
            for (index, var) in self.written_call_args(id, tf, true).unwrap_or_default() {
                variables[index] = Some(var);
            }
            let avs = self.argument_vars(args, Some(id), Some(receiver), tf, None, None);
            return Some(self.apply_with(Some(id), avs, 1, Some(ty), variables));
        }
        let id = prog.trait_fn_for(tr, n, ty).or_else(|| prog.trait_declaration(tr, n).filter(|&d| prog.sigs[d as usize].has_body && prog.implements(ty, tr)))?;
        self.pre_recv = None;
        let avs = self.argument_vars(args, Some(id), Some(receiver), tf, None, None);
        let id = self.pick_by_trait_args(id, &avs, 1);
        if tf.is_empty() && self.result_overloads_of(id).is_some() {
            return Some(self.apply_recv_overloaded(id, avs, receiver));
        }
        self.turbofish = (!tf.is_empty()).then_some(tf as *const Vec<GArg>);
        let result = self.apply_recv(Some(id), avs, receiver);
        self.turbofish = None;
        Some(result)
    }

    /// The call of a bound's method on a placeholder, by the declaration of the trait bound_declaring finds: its result
    /// and what its arguments are (not of a trait with arguments of its own, which the bound gives)
    #[cold]
    fn rigid_trait_call(&mut self, mut receiver: u32, n: &str, tf: &Vec<GArg>, args: &[Expr]) -> Option<u32> {
        let prog = self.prog;
        let call = prog.bound_declaring(self.resolve(receiver)?, n)?;
        if call.bound.is_some() || !prog.user_traits.contains(&call.tr) { return None; }
        let id = prog.trait_declaration(&call.tr, n)?;
        for _ in 0..call.steps + call.pointer as u8 { receiver = self.deref_var(receiver); }
        let avs = self.argument_vars(args, Some(id), Some(receiver), tf, None, None);
        self.turbofish = (!tf.is_empty()).then_some(tf as *const Vec<GArg>);
        let result = self.apply_recv(Some(id), avs, receiver);
        self.turbofish = None;
        Some(result)
    }

    fn infer_bound_calls(&self, root: u32) -> Option<std::sync::Arc<crate::program::BoundCalls>> {
        let prog = self.prog;
        // (a closure's body: the fn's, whose own inference came first)
        let Some((recv, params, body)) = self.own_body else { return prog.bound_calls(root, None) };
        // SAFETY: the parameters and the body outlive the inference of the body.
        let (params, body) = unsafe { (&*params, &*body) };
        let hash = self.body_hash.unwrap_or_else(|| crate::ast_closure::block_hash(body));
        if let Some(calls) = prog.bound_calls(root, Some(hash)) {
            return Some(calls);
        }
        let sig = &prog.sigs[root as usize];
        let args = prog.placeholder_args(root);
        let mut env = self.env.clone();
        for ((name, _), &ty) in sig.generics.iter().zip(&args) {
            env.params.iter_mut().find(|(n, _)| n == name)?.1 = ty;
        }
        env.self_ty = sig.self_ty.map(|ty| prog.subst(ty, &args)).or_else(|| env.params.iter().find_map(|(name, ty)| (name == "Self").then_some(*ty)));
        env.self_sid = match env.self_ty { Some(Ty::Struct(sid)) => Some(sid), _ => None };
        let types: Vec<Ty> = sig.params.iter().map(|&ty| prog.subst(ty, &args)).collect();
        let ret = prog.subst(sig.ret, &args);
        let (_, _, texts, _) = infer_block(prog, recv, params, body, (&types, &sig.generics), &env, &[], (Some(ret), None),
            Some((root, 0)), &[], false, self.source_origin, false, &[]);
        Some(prog.add_bound_calls(root, hash, texts.bound_calls.map(|calls| *calls).unwrap_or_default(), true))
    }

    /// The type of e as the generic body writes it (the code generator's gen_ty): a binding gen_vars has, through `&`,
    /// `*` and the fields of such a value
    fn gen_ty(&self, e: &Expr, depth: u32) -> Option<Ty> {
        if depth > 8 {
            return None;
        }
        match e {
            Expr::Paren(i) => self.gen_ty(i, depth + 1),
            // (`T::ZERO`, a constant of a type parameter's bound: a value of T, as the code generator's gen_ty)
            Expr::Path(None, p) if p.segs.len() == 2 && p.segs.iter().all(|s| s.args.is_empty()) && p.segs[1].name.starts_with(|c: char| c.is_ascii_uppercase()) => {
                let gens = &self.prog.sigs.get(self.gen_root? as usize)?.generics;
                let i = gens.iter().position(|g| g.0 == p.segs[0].name && !g.1.is_empty())?;
                // (only a constant a trait of T's bounds declares of Self's type, `const ZERO: Self`; not `const N:
                // u32`, nor another trait's)
                self.prog.bound_const_is_self(&gens[i].1, &p.segs[1].name).then_some(Ty::Param(i as u8))
            }
            // (`D::new()`, an associated fn of a type parameter's bound whose result is Self: a value of D, as
            // `T::ZERO`; ed25519-dalek's `let mut h = CtxDigest::new();` of `CtxDigest: Digest`)
            Expr::Call(callee, _) if !self.prog.user_traits.is_empty() => {
                let Expr::Path(None, p) = &**callee else { return None };
                if p.segs.len() != 2 || !p.segs.iter().all(|s| s.args.is_empty()) {
                    return None;
                }
                let gens = &self.prog.sigs.get(self.gen_root? as usize)?.generics;
                let i = gens.iter().position(|g| g.0 == p.segs[0].name && !g.1.is_empty())?;
                let prog = self.prog;
                gens[i].1.iter().any(|b| {
                    let tr = b.split('<').next().unwrap_or(b).trim();
                    prog.tdb.user.contains(tr) && prog.dyn_methods(tr).into_iter().any(|d| {
                        let sig = &prog.sigs[d as usize];
                        !sig.has_self && sig.ret == Ty::Param(0) && prog.names[d as usize].rsplit("::").next() == Some(p.segs[1].name.as_str())
                    })
                }).then_some(Ty::Param(i as u8))
            }
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => {
                let v = self.lookup(&p.segs[0].name)?;
                self.gen_vars.iter().rev().find(|g| g.0 == v).map(|g| g.1)
            }
            Expr::Unary(op, i, _) if op == "*" => match self.gen_ty(i, depth + 1)? {
                Ty::Ref(_, t) => Some(*t),
                // (`**self` of a `self: &Box<T>`, and of the other types that dereference)
                ty @ (Ty::Box(_) | Ty::Struct(_)) => self.prog.probe_step(ty),
                _ => None,
            },
            Expr::Ref(m, i) => self.gen_ty(i, depth + 1).map(|t| Ty::Ref(*m, intern(t))),
            // (`i.next().unwrap()` / `.expect(..)` / `i.next()?` of an iterator of a type parameter: its item as written,
            // `I::Item`, as the code generator's)
            Expr::MethodCall(r, m, generic_args, arguments, _)
                if matches!((m.as_str(), arguments.len()), ("unwrap" | "unwrap_or_default" | "unwrap_unchecked", 0) | ("expect" | "unwrap_or" | "unwrap_or_else", 1)) && generic_args.is_empty() =>
            {
                match item_call(self.prog, r).and_then(|iterator| self.gen_iter_item(iterator, depth + 1)) {
                    Some((item, false)) => Some(item),
                    Some(_) => None,
                    None if matches!(m.as_str(), "unwrap" | "expect") => self.gen_wrapped_value(r, depth + 1),
                    None => None,
                }
            }
            Expr::Try(r) => match item_call(self.prog, r).and_then(|iterator| self.gen_iter_item(iterator, depth + 1)) {
                Some((item, false)) => Some(item),
                Some(_) => None,
                None => self.gen_wrapped_value(r, depth + 1),
            },
            // (an inherent method's declared result, `dwarf.reader()` of a `reader(&self) -> &R`, where the bound's
            // method and an inherent one share a name: the code generator's follows_declared_types)
            Expr::MethodCall(r, m, generic_args, arguments, _) if !self.prog.bound_inherent_methods.is_empty() && generic_args.is_empty() => {
                let receiver = Self::strip_refs_ty(self.gen_ty(r, depth + 1)?);
                self.prog.declared_inherent_result(receiver, m, arguments.len())
            }
            Expr::Field(b, f, _) => {
                let mut t = self.gen_ty(b, depth + 1)?;
                while let Ty::Ref(_, i) = t {
                    t = *i;
                }
                let Ty::Struct(sid) = t else { return None };
                let sd = &self.prog.structs[sid as usize];
                if let Some(x) = sd.fields.iter().find(|x| x.0 == *f) {
                    return Some(x.1);
                }
                // (an instance whose fields are not laid out: the definition's field, a type parameter of the
                // definition under references, as the code generator's)
                let base = &self.prog.structs[sd.base? as usize];
                let ft = base.fields.iter().find(|x| x.0 == *f)?.1;
                // (one of std's collections of them, `items: Vec<T>`: with the instance's arguments, as the code
                // generator's; or any type, where it follows the declared types)
                if sd.args.len() == base.generics.len() && !self.prog.bound_inherent_methods.is_empty() {
                    return Some(self.prog.subst(ft, &sd.args));
                }
                if sd.args.len() == base.generics.len() && matches!(ft, Ty::Struct(field) if self.prog.std_collection_output(field).is_some()) {
                    return Some(self.prog.subst(ft, &sd.args));
                }
                let mut refs = vec![];
                let mut b = ft;
                while let Ty::Ref(m, i) = b {
                    refs.push(m);
                    b = *i;
                }
                let Ty::Param(k) = b else { return None };
                let mut out = *sd.args.get(k as usize)?;
                for m in refs.into_iter().rev() {
                    out = Ty::Ref(m, intern(out));
                }
                Some(out)
            }
            // (an element of a slice, an array, or std's Vec or VecDeque of them, `v[0]` of `v: Vec<T>`, and a value of
            // std's HashMap or BTreeMap, `m[k]` of `m: &HashMap<K, V>`: their Index impls' Output, as the code generator's;
            // not a range's part)
            Expr::Index(b, k, _) if !matches!(&**k, Expr::Range(..)) => {
                let mut g = self.gen_ty(b, depth + 1)?;
                while let Ty::Ref(_, i) = g {
                    g = *i;
                }
                match g {
                    Ty::Slice(t) | Ty::Array(t, _) => Some(*t),
                    Ty::Struct(sid) => self.prog.std_collection_output(sid),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The value of an Option or a Result whose type the generic body declares, `self.attr(v)?` of an `attr(..) ->
    /// Result<R>`: its R (where the declared types are followed, bound_inherent_methods)
    fn gen_wrapped_value(&self, e: &Expr, depth: u32) -> Option<Ty> {
        let prog = self.prog;
        if prog.bound_inherent_methods.is_empty() {
            return None;
        }
        let Ty::Struct(sid) = self.gen_ty(crate::program::strip_parens(e), depth)? else { return None };
        (prog.is_prelude_struct(sid) && matches!(prog.structs[prog.base_of(sid) as usize].name.as_str(), "Option" | "Result"))
            .then(|| prog.structs[sid as usize].args.first().copied())?
    }

    /// The type parameter of gen_root's (its index) that the value e of a type in the instance is one of: by its type
    /// as the generic body writes it (gen_ty), or, where that is not known, the one parameter whose instance the type
    /// is and whose bounds declare the method, unless e is no parameter's value (never_param, or as the inference of the
    /// body with placeholders tells: `y.len()` of a `for y in &ys` with `ys: Vec<String>`, beside `T: Len` at String)
    fn bound_receiver(&self, e: &Expr, actual: Option<Ty>, method: &str) -> Option<usize> {
        let prog = self.prog;
        if let Some(written) = self.gen_ty(e, 0) {
            return match Self::strip_refs_ty(written) {
                Ty::Param(index) => Some(index as usize),
                _ => None,
            };
        }
        if self.own_method_receiver == e as *const Expr as usize {
            return None;
        }
        let actual @ Ty::Struct(_) = Self::strip_refs_ty(actual?) else { return None };
        let generics = &prog.sigs.get(self.gen_root? as usize)?.generics;
        let mut found = generics.iter().enumerate().filter(|(_, (name, bounds))| {
            self.env.params.iter().any(|(param, ty)| param == name && *ty == actual)
                && bounds.iter().any(|bound| {
                    let tr = bound.split('<').next().unwrap_or(bound).trim();
                    prog.user_traits.contains(tr) && prog.dyn_methods(tr).into_iter().any(|id| {
                        prog.sigs[id as usize].has_self && prog.names[id as usize].rsplit("::").next() == Some(method)
                    })
                })
        });
        let (index, _) = found.next()?;
        (found.next().is_none() && !self.never_param(e, true)).then_some(index)
    }

    /// e's value is no type parameter's in the generic body, whatever its type in the instance (the code generator's
    /// never_param)
    fn never_param(&self, e: &Expr, receiver: bool) -> bool {
        match crate::program::strip_parens(e) {
            Expr::Struct(..) | Expr::Lit(..) | Expr::Tuple(..) | Expr::Array(..) | Expr::Repeat(..) => true,
            Expr::Ref(_, i) => self.never_param(i, receiver),
            Expr::Call(f, _) if matches!(crate::program::strip_parens(f), Expr::Path(None, p)
                if self.fn_by(p).is_none() && (self.variant_by(p).is_some() || self.struct_by(p).is_some())) => true,
            Expr::Path(None, p) => match ident(p).and_then(|name| self.lookup(name)) {
                Some(variable) => self.not_param_vars.contains(&variable),
                None => self.closed().path(p),
            },
            e => receiver && self.closed().expr(e, 0),
        }
    }

    fn closed(&self) -> Closed<'_, impl Fn(&str) -> bool + '_> {
        Closed {
            local: |name: &str| self.lookup(name).is_some(),
            generics: self.gen_root.and_then(|root| self.prog.sigs.get(root as usize)).map_or(&[][..], |sig| &sig.generics),
        }
    }

    /// Whether the text of a type (or its tree's) names no type parameter of gen_root's, nor `Self`
    fn names_no_param(&self, text: &str) -> bool {
        self.closed().text(text)
    }

    /// The item, as the generic body writes it, of an iterator whose written type is a type parameter bounded by std's
    /// Iterator (`I::Item` of `i: I`, a T of `I: Iterator<Item = T>`), through `&mut`, the bindings of such iterators
    /// (gen_iter_vars) and the adapters that keep the item; with whether an `enumerate` pairs it with its index (the
    /// code generator's gen_iter_item)
    fn gen_iter_item(&self, e: &Expr, depth: u32) -> Option<(Ty, bool)> {
        let prog = self.prog;
        if depth > 8 || prog.user_traits.contains("Iterator") || prog.user_traits.contains("IntoIterator") {
            return None;
        }
        if let Expr::Path(None, path) = crate::program::strip_parens(e)
            && path.segs.len() == 1 && path.segs[0].args.is_empty()
            && let Some(variable) = self.lookup(&path.segs[0].name)
            && let Some(&(_, item)) = self.gen_iter_vars.iter().rev().find(|g| g.0 == variable)
        {
            return Some(item);
        }
        if let Expr::MethodCall(r, m, generic_args, args, _) = crate::program::strip_parens(e)
            && generic_args.is_empty()
        {
            if !prog.user_trait_methods(m).is_empty() {
                return None;
            }
            match (m.as_str(), args.len()) {
                // The slice's element remains the same parameter through
                // item-preserving adapters. The iterator borrows that element.
                ("iter", 0) => {
                    let Ty::Slice(item @ Ty::Param(_)) = Self::strip_refs_ty(self.gen_ty(r, depth + 1)?) else { return None };
                    return Some((Ty::Ref(false, item), false));
                }
                ("by_ref" | "rev" | "fuse" | "peekable" | "into_iter", 0)
                | ("skip" | "take" | "step_by" | "filter" | "skip_while" | "take_while" | "inspect", 1) => return self.gen_iter_item(r, depth + 1),
                ("enumerate", 0) => return match self.gen_iter_item(r, depth + 1)? {
                    (item, false) => Some((item, true)),
                    _ => None,
                },
                // (another call, of a written type: `i.clone()` of an `I: Iterator + Clone`)
                _ => {}
            }
        }
        let mut written = self.gen_ty(e, depth + 1)?;
        if let Ty::Ref(true, inner) = written {
            written = *inner;
        }
        // A parameter written as &mut Peekable<I> yields I::Item,
        // just as the expression it.peekable() does.
        if let Ty::Struct(id) = written {
            let base = prog.base_of(id);
            if prog.structs[base as usize].name == "Peekable"
                && prog.struct_item.get(base as usize).is_some_and(|&item| item >= prog.prelude_from)
            {
                written = *prog.structs[id as usize].args.first()?;
            }
        }
        let Ty::Param(k) = written else { return None };
        let generics = &prog.sigs.get(self.gen_root? as usize)?.generics;
        let (_, bounds) = generics.get(k as usize)?;
        let iterators: Vec<&String> = bounds.iter().filter(|b| prog.bound_implies(b, &["Iterator"], false, 0)).collect();
        if iterators.is_empty() {
            return None;
        }
        // (`I: Iterator<Item = T>` of a type parameter T: a T)
        let items: Vec<_> = iterators.iter().flat_map(|b| crate::ast_summary::assoc_bindings(b))
            .filter_map(|(name, ty)| (name == "Item").then_some(ty)).collect();
        match items.as_slice() {
            [] if !bounds.iter().any(|b| b.contains("Item")) => {}
            [item] => {
                let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
                return match prog.resolve_g(item, &names).ok()? {
                    item @ Ty::Param(_) => Some((item, false)),
                    _ => None,
                };
            }
            _ => return None,
        }
        Some((Ty::Assoc(crate::types::intern_assoc(crate::types::AssocTy { base: Ty::Param(k), name: "Item".into() })), false))
    }

    /// The written types of the bindings of a `let` (or an `if let` / `while let`) whose value the generic body takes
    /// from an iterator (gen_iter_item): `a` of `let Some(a) = i.next() else { .. }` is an `I::Item`, and `it` of `let
    /// mut it = i.peekable();` an iterator of them
    /// The item that a `let` of pattern pat binds from init (written_let_items): the payload of `Some(a)` matched
    /// against `i.next()`, or an iterator built from i (`let mut it = i.peekable();`). Found before the pattern binds
    /// its names, which may shadow the iterator's
    fn let_iterator_item(&self, pat: &Pat, init: &Expr) -> Option<(Ty, bool)> {
        match (pat, crate::program::strip_parens(init)) {
            (Pat::TupleStruct(path, items), init)
                if path.segs.last().is_some_and(|segment| segment.name == "Some") && items.len() == 1 =>
            {
                self.gen_iter_item(item_call(self.prog, init)?, 0).filter(|&(_, enumerated)| !enumerated)
            }
            (Pat::Ident(false, _, _, None), init) => self.gen_iter_item(init, 0),
            _ => None,
        }
    }

    /// Record the item let_iterator_item found for the bindings of pat, which start at start in the innermost scope
    fn written_let_items(&mut self, pat: &Pat, item: (Ty, bool), start: usize) {
        match pat {
            Pat::TupleStruct(_, items) if items.len() == 1 => self.written_pattern_bindings(&items[0], item.0, start),
            Pat::Ident(false, _, name, None) => {
                if let Some(&(_, variable)) = self.scopes.last().and_then(|scope| scope.get(start..)?.iter().rev().find(|(n, _)| n == name)) {
                    self.gen_iter_vars.push((variable, item));
                }
            }
            _ => {}
        }
    }

    /// A `let`'s annotation as the generic body writes it (the code generator's gen_ann): a type parameter of
    /// gen_root's under references
    fn gen_ann(&self, t: &PTy) -> Option<Ty> {
        let gens = &self.prog.sigs.get(self.gen_root? as usize)?.generics;
        match t {
            PTy::Ref(_, m, i) => Some(Ty::Ref(*m, intern(self.gen_ann(i)?))),
            PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => gens.iter().position(|g| g.0 == p.segs[0].name).map(|i| Ty::Param(i as u8)),
            // (a std collection of them, `Vec<T>`: Program::written_collection_ann)
            PTy::Path(None, p) if p.segs.last().is_some_and(|segment| !segment.args.is_empty()) => self.prog.written_collection_ann(t, gens),
            _ => None,
        }
    }

    /// Recover an iterator's item in the caller's generic environment when the
    /// receiver is a written binding or the result of an inherent method.
    #[cold]
    fn written_iterator_item(&self, iterator: &Expr) -> Option<u8> {
        let prog = self.prog;
        let written = if let Some(written) = self.gen_ty(iterator, 0) {
            written
        } else {
            let Expr::MethodCall(receiver, name, generics, args, _) = crate::program::strip_parens(iterator) else { return None };
            if !generics.is_empty() {
                return None;
            }
            if matches!(name.as_str(), "copied" | "cloned") && args.is_empty()
                && let Expr::MethodCall(sequence, iter, generics, arguments, _) = crate::program::strip_parens(receiver)
                && iter == "iter" && generics.is_empty() && arguments.is_empty()
                && prog.user_trait_methods(iter).is_empty() && prog.user_trait_methods(name).is_empty()
                // (or std's Vec or VecDeque of them, `self.v.iter().copied()` of a `v: Vec<B>`)
                && let Some(Ty::Param(parameter)) = match Self::strip_refs_ty(self.written_iterator_receiver(sequence, 0)?) {
                    Ty::Array(element, _) | Ty::Slice(element) => Some(*element),
                    Ty::Struct(sid) if matches!(prog.structs[prog.base_of(sid) as usize].name.as_str(), "Vec" | "VecDeque") => {
                        prog.std_collection_output(sid)
                    }
                    _ => None,
                }
            {
                return Some(parameter);
            }
            let receiver = Self::strip_refs_ty(self.written_iterator_receiver(receiver, 0)?);
            let Ty::Struct(sid) = receiver else { return None };
            let id = prog.self_method(sid, name)?;
            let sig = &prog.sigs[id as usize];
            if sig.trait_of.is_some() || sig.impl_trait.is_some()
                || prog.overloads.contains_key(crate::program::overload_key(&prog.names[id as usize]))
            {
                return None;
            }
            let solution = self.written_receiver_arguments(sig.self_ty?, receiver, sig.generics.len())?;
            if let Some(bounds) = prog.opaque_return_bounds.get(&id) {
                let names = sig.generics.iter().map(|parameter| parameter.0.as_str()).collect::<Vec<_>>();
                let item = bounds.iter()
                    .filter(|bound| crate::traits::trait_name(bound) == "Iterator")
                    .flat_map(|bound| crate::ast_summary::assoc_bindings(bound))
                    .find_map(|(name, ty)| (name == "Item").then_some(ty))?;
                let Ty::Param(parameter) = prog.subst(prog.resolve_g(&item, &names).ok()?, &solution) else { return None };
                return Some(parameter);
            }
            prog.subst(sig.ret, &solution)
        };
        if let Ty::Param(iterator) = Self::strip_refs_ty(written) {
            let parameters = &prog.sigs[self.gen_root? as usize].generics;
            let (_, bounds) = parameters.get(iterator as usize)?;
            let mut items = bounds.iter()
                .filter(|bound| {
                    let name = bound.split('<').next().unwrap_or(bound).trim().trim_start_matches("::");
                    matches!(name, "std::iter::Iterator" | "core::iter::Iterator")
                        || (name == "Iterator" && !prog.user_traits.contains("Iterator"))
                })
                .flat_map(|bound| crate::ast_summary::assoc_bindings(bound))
                .filter_map(|(name, ty)| (name == "Item").then_some(ty));
            let item = items.next()?;
            if items.next().is_some() {
                return None;
            }
            let names = parameters.iter().map(|parameter| parameter.0.as_str()).collect::<Vec<_>>();
            let Ty::Param(parameter) = prog.resolve_g(&item, &names).ok()? else { return None };
            return Some(parameter);
        }
        if !prog.has_param(written) {
            return None;
        }
        let mut items = prog.assocs.iter()
            .filter(|definition| definition.trait_name == "Iterator" && definition.name == "Item" && definition.ngat == 0)
            .filter_map(|definition| {
                let args = self.written_receiver_arguments(definition.self_ty, written, definition.ngen)?;
                Some(prog.subst(definition.value, &args))
            });
        let Ty::Param(parameter) = items.next()? else { return None };
        items.next().is_none().then_some(parameter)
    }

    /// note_iterator_callback_bounds' origin of the item of an iterator whose written type is a type parameter bounded
    /// by std's Iterator (gen_iter_item): the T of `I: Iterator<Item = T>`, or else I's Item (ITEM_OF_PARAM); not of an
    /// enumerate's pairs, whose pattern `(k, a)` the code generator binds in the closure's body
    /// (as the flags of the closure's input and the type parameter, closure_origin_ty's)
    fn written_item_origin(&self, receiver: &Expr) -> Option<(u8, u8)> {
        match self.gen_iter_item(receiver, 0)? {
            (Ty::Param(parameter), false) => Some((0, parameter)),
            (Ty::Ref(false, Ty::Param(parameter)), false) => Some((crate::program::REF_TO_ORIGIN, *parameter)),
            (Ty::Assoc(item), false) if item.name == "Item" => match item.base {
                Ty::Param(parameter) => Some((crate::program::ITEM_OF_PARAM, parameter)),
                _ => None,
            },
            _ => None,
        }
    }

    fn written_iterator_receiver(&self, expr: &Expr, depth: u8) -> Option<Ty> {
        if depth >= 8 {
            return None;
        }
        self.gen_ty(expr, 0).or_else(|| {
            // Symbolic instances do not always have their fields laid out.
            let Expr::Field(owner, field, _) = crate::program::strip_parens(expr) else { return None };
            let Ty::Struct(owner) = Self::strip_refs_ty(self.written_iterator_receiver(owner, depth + 1)?) else { return None };
            let prog = self.prog;
            let owner = &prog.structs[owner as usize];
            let base = &prog.structs[owner.base? as usize];
            let ty = base.fields.iter().find(|(name, _, _)| name == field)?.1;
            (owner.args.len() == base.generics.len()).then(|| prog.subst(ty, &owner.args))
        })
    }

    /// Whether the target of a std Rc / Arc receiver (variable rv) is a float, or a float literal's: such an Rc is
    /// not Ord, so its `max` / `min` / `clamp` are the float's own, through the deref
    fn rc_target_float(&mut self, rv: u32) -> bool {
        let root = self.find(rv);
        let target = match self.shape[root as usize] {
            Some(Shape::Adt(_, start, len)) if len >= 1 => Some(self.adt_vars_of(start, 1)[0]),
            _ => None,
        };
        match target {
            Some(v) => {
                let r = self.find(v);
                self.float_lit[r as usize] || self.resolve(v).is_some_and(|t| t.is_float())
            }
            None => matches!(self.shape[root as usize], Some(Shape::Known(Ty::Struct(sid)))
                if self.prog.structs[sid as usize].args.first().is_some_and(|t| t.is_float())),
        }
    }

    fn written_receiver_arguments(&self, template: Ty, receiver: Ty, count: usize) -> Option<Vec<Ty>> {
        let prog = self.prog;
        // Matching two identical types does not bind the type parameters inside
        // them. Each receiver parameter then maps to itself.
        if template == receiver {
            return (0..count).map(|index| {
                let parameter = u8::try_from(index).ok()?;
                prog.names_param(template, parameter).then_some(Ty::Param(parameter))
            }).collect();
        }
        let mut solution = vec![None; count];
        if !prog.match_ty_exact(template, receiver, &mut solution) {
            return None;
        }
        solution.into_iter().collect()
    }

    /// An inferred callback parameter of type Self::Item retains the same
    /// generic origin as the iterator's declared item type.
    /// (with a program's trait impl for a number, num_trait_methods, a type parameter the item is (written_iterator_item);
    /// in any program, an `I::Item` of a type parameter I bounded by std's Iterator, or the T of an `I: Iterator<Item =
    /// T>`, through the adapters that keep the item (gen_iter_item): `a.clone()` of `i.map(|a| a.clone())` with `I::Item:
    /// Clone` is an `I::Item`, the bound's clone, not what the instance's type has)
    #[cold]
    fn note_iterator_callback_bounds(&mut self, receiver: &Expr, sig: &FnSig, args: &[Expr]) {
        use crate::types::TySyn;

        if !args.iter().any(|argument| matches!(crate::program::strip_parens(argument), Expr::Closure(_, inputs, ..) if inputs.iter().any(|(_, annotation)| annotation.is_none()))) {
            return;
        }
        let mut item = None;
        for (&formal, argument) in sig.params.iter().skip(1).zip(args) {
            let Ty::Param(index) = formal else { continue };
            let callback = crate::program::strip_parens(argument);
            let Expr::Closure(_, inputs, _, _, _) = callback else { continue };
            let Some((_, bounds)) = sig.generics.get(index as usize) else { continue };
            let Some((_, parameters, _)) = bounds.iter().find_map(|bound| crate::ast_summary::parse_fn_bound(bound)) else { continue };
            let self_item = |formal: &TySyn| matches!(formal, TySyn::Assoc(base, name) if matches!(base.as_ref(), TySyn::Named(owner) if owner == "Self") && name == "Item");
            let origins = inputs.iter().zip(&parameters).enumerate().filter_map(|(i, ((_, annotation), formal))| {
                // (`Self::Item`, or `&Self::Item` of filter's, find's and the like: a reference to the item)
                let reference = match formal {
                    _ if annotation.is_some() => return None,
                    formal if self_item(formal) => 0,
                    TySyn::Ref(false, formal) if self_item(formal) => crate::program::REF_TO_ORIGIN,
                    _ => return None,
                };
                let (flags, parameter) = (*item.get_or_insert_with(|| {
                    let written = if self.prog.num_trait_methods.is_empty() { None } else { self.written_iterator_item(receiver) };
                    written.map(|parameter| (0, parameter)).or_else(|| self.written_item_origin(receiver))
                }))?;
                let input = u8::try_from(i).ok().filter(|&input| input < crate::program::CLOSURE_CAPTURE)?;
                if flags & reference != 0 { return None; }
                Some((input | flags | reference, parameter))
            }).collect::<Vec<_>>();
            if !origins.is_empty() {
                self.note_closure_origins(callback, origins, false);
            }
        }
    }

    /// closure_param_bounds of a closure: its inputs' (or its captures', CLOSURE_CAPTURE), in place of those noted
    /// before, beside the others
    fn note_closure_origins(&mut self, closure: &Expr, origins: Vec<(u8, u8)>, captures: bool) {
        let noted = self.closure_param_bounds.entry(closure as *const Expr as usize).or_default();
        noted.retain(|&(input, _)| ((input & crate::program::CLOSURE_INPUT) >= crate::program::CLOSURE_CAPTURE) != captures);
        noted.extend(origins);
    }

    /// The base and the type arguments, as the generic body writes them, of a value of std's Option or Result:
    /// a binding's (gen_ty), `r.ok()` / `r.err()` of such a Result, and `T::try_from(x)` of a bounded type parameter
    /// (std's TryFrom's: its error left unknown, as the unit)
    fn gen_wrapped(&self, e: &Expr, depth: u32) -> Option<(u32, Vec<Ty>)> {
        let prog = self.prog;
        let option = *prog.struct_index.get("Option")?;
        let result = *prog.struct_index.get("Result")?;
        if depth > 8 || prog.user_traits.contains("TryFrom") {
            return None;
        }
        match crate::program::strip_parens(e) {
            Expr::MethodCall(r, m, generic_args, arguments, _) if generic_args.is_empty() && arguments.is_empty() && matches!(m.as_str(), "ok" | "err") => {
                let (base, args) = self.gen_wrapped(r, depth + 1)?;
                if base != result || args.len() != 2 || !prog.user_trait_methods(m).is_empty() {
                    return None;
                }
                Some((option, vec![args[usize::from(m == "err")]]))
            }
            Expr::Call(callee, arguments) if arguments.len() == 1 => {
                let Expr::Path(None, p) = &**callee else { return None };
                let [owner, method] = p.segs.as_slice() else { return None };
                if method.name != "try_from" || !owner.args.is_empty() || !method.args.is_empty() || !prog.user_trait_methods("try_from").is_empty() {
                    return None;
                }
                // (std's TryFrom::try_from of a bounded type parameter, directly or through a trait of the program's)
                let generics = &prog.sigs.get(self.gen_root? as usize)?.generics;
                let i = generics.iter().position(|(name, bounds)| name == &owner.name && !bounds.is_empty())?;
                Some((result, vec![Ty::Param(i as u8), Ty::Unit]))
            }
            e => {
                let Ty::Struct(sid) = self.gen_ty(e, depth + 1)? else { return None };
                let sd = &prog.structs[sid as usize];
                let base = sd.base?;
                (base == option || base == result).then(|| (base, sd.args.clone()))
            }
        }
    }

    /// The inputs of a callback of a method of std's Option or Result (gen_wrapped) that are the receiver's type
    /// parameter as written, or a reference to it (closure_param_bounds, as note_iterator_callback_bounds)
    fn note_wrapped_callback_bounds(&mut self, receiver: &Expr, method: &str, args: &[Expr]) {
        use crate::types::TySyn;

        if !args.iter().any(|argument| matches!(crate::program::strip_parens(argument), Expr::Closure(_, inputs, ..) if inputs.iter().any(|(_, annotation)| annotation.is_none()))) {
            return;
        }
        let prog = self.prog;
        let Some((base, written)) = self.gen_wrapped(receiver, 0) else { return };
        let Some(id) = prog.self_method(base, method) else { return };
        let sig = &prog.sigs[id as usize];
        if sig.trait_of.is_some() || prog.item_of[id as usize].is_none_or(|item| item < prog.prelude_from) {
            return;
        }
        let (Some(owner), Some(Ty::Struct(self_sid))) = (sig.impl_of, sig.self_ty) else { return };
        let self_args = &prog.structs[self_sid as usize].args;
        if prog.base_of(owner) != base || self_args.len() != written.len() {
            return;
        }
        // (the impl's parameter of the name, `T` of `impl<T> Option<T>`: the receiver's argument in its place)
        let argument_of = |name: &str| -> Option<Ty> {
            let j = sig.generics.iter().position(|(g, _)| g == name)?;
            written.get(self_args.iter().position(|&a| a == Ty::Param(j as u8))?).copied()
        };
        for (&formal, argument) in sig.params.iter().skip(1).zip(args) {
            let Ty::Param(index) = formal else { continue };
            let callback = crate::program::strip_parens(argument);
            let Expr::Closure(_, inputs, _, _, _) = callback else { continue };
            let Some((_, bounds)) = sig.generics.get(index as usize) else { continue };
            let Some((_, parameters, _)) = bounds.iter().find_map(|bound| crate::ast_summary::parse_fn_bound(bound)) else { continue };
            let origins = inputs.iter().zip(&parameters).enumerate().filter_map(|(i, ((_, annotation), formal))| {
                if annotation.is_some() { return None; }
                let (ty, outer) = match formal {
                    TySyn::Named(name) => (argument_of(name)?, 0),
                    TySyn::Ref(false, inner) => match &**inner {
                        TySyn::Named(name) => (argument_of(name)?, crate::program::REF_TO_ORIGIN),
                        _ => return None,
                    },
                    _ => return None,
                };
                let (flags, parameter) = match ty {
                    Ty::Param(parameter) => (0, parameter),
                    Ty::Ref(false, Ty::Param(parameter)) if outer == 0 => (crate::program::REF_TO_ORIGIN, *parameter),
                    _ => return None,
                };
                let input = u8::try_from(i).ok().filter(|&input| input < crate::program::CLOSURE_CAPTURE)?;
                Some((input | flags | outer, parameter))
            }).collect::<Vec<_>>();
            if !origins.is_empty() {
                self.note_closure_origins(callback, origins, false);
            }
        }
    }

    /// An impl for Box<N> may take self: Box<Self>. If there is a
    /// single concrete boxed receiver, an unsuffixed integer inside
    /// the boxes takes its type from that impl before i32 fallback.
    #[cold]
    fn constrain_boxed_number(&mut self, r: u32, name: &str) {
        let mut root = self.find(r);
        let mut boxes = 0;
        while let Some(Shape::Bx(i)) = self.shape[root as usize] {
            root = self.find(i);
            boxes += 1;
        }
        if boxes < 2 || self.shape[root as usize].is_some() || !self.int_lit[root as usize] { return; }
        let Some(ids) = self.prog.fns_named(name) else { return };
        let mut candidates = ids.iter().filter_map(|&id| {
            let sig = &self.prog.sigs[id as usize];
            if !sig.has_self || sig.impl_trait.is_none() { return None; }
            let mut t = *sig.params.first()?;
            let mut depth = 0;
            while let Ty::Box(inner) = t { t = *inner; depth += 1; }
            (depth >= 2 && depth <= boxes && t.is_int()).then_some(t)
        });
        if let (Some(t), None) = (candidates.next(), candidates.next()) {
            let known = self.known(t);
            self.unify(root, known);
        }
    }

    fn method_call_rest(
        &mut self, recv: &Expr, n: &str, tf: &Vec<GArg>, args: &[Expr], expected: Option<u32>,
        io_position: Option<(u32, u32)>, named_trait: Option<&str>,
    ) -> u32 {
        // (this call's, not one in its receiver or arguments)
        let prim_own = std::mem::take(&mut self.prim_own);
        // (`it.flatten()` of the program's IntoIterator values: through their into_iter)
        if n == "flatten" && args.is_empty() {
            let r = self.expr(recv);
            let name = self.assoc_var(r, "Item").and_then(|v| self.resolve(v)).and_then(|t| flatten_item_name(self.prog, t));
            if let Some(name) = name
                && !self.resolve(r).is_some_and(|t| has_inherent_flatten(self.prog, t))
            {
                return self.expr_kept(flatten_into_iter(self.prog, recv, &name), true);
            }
            // (the receiver inferred once: the lookup below takes it)
            self.pre_recv = Some((recv as *const Expr as usize, r));
        }
        if n == "into" && args.is_empty() && tf.is_empty() && !self.into_of.is_empty()
            && let Expr::Path(None, p) = crate::program::strip_parens(recv)
            && let [segment] = &p.segs[..]
            && let Some(variable) = self.lookup(&segment.name)
            && let Some(target) = self.into_target_for(variable, false)
        {
            let _ = self.expr(recv);
            return self.known(target);
        }
        // (a Vec's `as_ref()` / `as_mut()`: `&[T]` / `&mut [T]` where the bounds in scope ask for slices alone, as the
        // code generator's (a Vec is AsRef<Vec<T>> / AsMut<Vec<T>> too))
        if matches!(n, "as_ref" | "as_mut") && args.is_empty() {
            let bs = if n == "as_ref" { &self.asref } else { &self.asmut };
            if !bs.is_empty() && bs.iter().all(|b| b.starts_with('[')) {
                let r = self.expr(recv);
                let rv = self.deref_expr(r);
                let root = self.find(rv);
                let vec = match self.shape[root as usize] {
                    Some(Shape::Known(Ty::Struct(sid))) => self.is_vec(self.prog.base_of(sid)),
                    Some(Shape::Adt(b, _, _)) => self.is_vec(b),
                    _ => false,
                };
                if let Some(el) = self.elem_of(r).filter(|_| vec) {
                    let sl = self.with(Shape::Slc(el));
                    return self.with(Shape::Ref(n == "as_mut", sl));
                }
            }
        }
        // (`s.as_ref()` on a `&str` / `String` (also through references, `&&str` of an `AsRef<str>` instance): `&str`,
        // or `&[u8]` where the bounds in scope ask for `AsRef<[u8]>` alone, as the code generator's as_ref gives)
        if n == "as_ref" && args.is_empty() {
            let r = self.expr(recv);
            // (a bound's target of the program's, `P: AsRef<Utf8Path<T>>` at a `&str`, a `String` or a `&[u8]`: that
            // type, as rustc's lookup in the generic body takes the bound's (typed-path's `path.as_ref().as_str()`))
            if tf.is_empty() && !self.asref_of.is_empty()
                && let Some(rt) = self.resolve(r)
                && let Some((_, x)) = self.asref_of.iter().find(|(p, _)| *p == rt || Self::strip_refs_ty(*p) == Self::strip_refs_ty(rt))
                && !self.prog.std_text_alias(x)
                && let Some((_, targets)) = crate::ast_summary::bound_args(&format!("AsRef<{x}>"))
                && let [target] = targets.as_slice()
                && let Ok(target @ Ty::Struct(_)) = self.prog.resolve_env_edition(target, self.env, self.edition)
                && !self.prog.has_param(target)
            {
                return self.known(Ty::Ref(false, intern(target)));
            }
            let rv = self.deref_expr(r);
            let root = self.find(rv);
            // (a struct of several AsRef impls at the instance of a parameter whose bound is `AsRef<X>` (crypto-bigint's
            // `other.as_ref()` of `Rhs: AsRef<UintRef>` at Rhs = Limb, which is AsRef<[Limb]> too): `&X`, as rustc takes
            // the method from the bound)
            if tf.is_empty()
                && let Some(t @ Ty::Struct(sid)) = self.resolve(rv)
                && let Some(id) = self.prog.std_method(sid, "as_ref")
                && self.prog.overloads.get(crate::program::overload_key(&self.prog.names[id as usize])).is_some_and(|g| g.len() > 1)
                && let [(_, x)] = self.asref_of.iter().filter(|(p, _)| Self::strip_refs_ty(*p) == t).collect::<Vec<_>>().as_slice()
                && let Ok(Expr::Cast(_, written)) = crate::parse::parse_expr(&format!("0 as {x}"))
                && let Some(target) = self.parse_ty(&written).filter(|&target| !self.prog.has_param(target))
            {
                return self.known(Ty::Ref(false, intern(target)));
            }
            if tf.is_empty() && let Some(Shape::Arr(element, 0)) = self.shape[root as usize] {
                let slice = self.with(Shape::Slc(element));
                return self.with(Shape::Ref(false, slice));
            }
            let string = self.prog.struct_index.get("String").copied();
            // (std's Cow, whose one AsRef is what it derefs to: `&str` of a `Cow<str>` (`__CowStr`), `&[T]` of a
            // `Cow<[T]>` (the prelude's `Cow<T>`))
            if let Some(Ty::Struct(sid)) = self.resolve(rv) {
                let b = self.prog.base_of(sid);
                let prelude = self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from);
                match self.prog.structs[b as usize].name.as_str() {
                    "__CowStr" if prelude => return self.known(Ty::Ref(false, intern(Ty::Str))),
                    "Cow" if prelude => {
                        if let Some(&e) = self.prog.structs[sid as usize].args.first() {
                            return self.known(Ty::Ref(false, intern(Ty::Slice(intern(e)))));
                        }
                    }
                    _ => {}
                }
            }
            // (std's PathBuf, whose AsRef<Path> / AsRef<OsStr> is its path, a str in the prelude, as the code generator's
            // `as_path()`: `p.as_ref().as_os_str().len()` of a `P: AsRef<Path>` at a PathBuf)
            if tf.is_empty() && !self.prog.user_traits.contains("AsRef") && self.prog.user_trait_methods("as_ref").is_empty()
                && self.is_std_path_buf(rv)
            {
                return self.known(Ty::Ref(false, intern(Ty::Str)));
            }
            let text = match self.resolve(rv) {
                Some(Ty::Str) => true,
                Some(Ty::Ref(_, t)) => matches!(Self::strip_refs_ty(*t), Ty::Str),
                Some(Ty::Struct(sid)) => Some(sid) == string,
                _ => false,
            };
            if text {
                // (the bound of the parameter of the receiver's type, where one is; else the bounds in scope)
                let rt = self.resolve(r);
                let own = rt.and_then(|t| self.asref_of.iter().find(|(p, _)| *p == t || Self::strip_refs_ty(*p) == Self::strip_refs_ty(t)));
                let bytes = match own {
                    Some((_, x)) => x == "[u8]",
                    None => self.asref.iter().any(|t| t == "[u8]") && !self.asref.iter().any(|t| t == "str"),
                };
                let t = if bytes { Ty::Slice(intern(Ty::U8)) } else { Ty::Str };
                return self.known(Ty::Ref(false, intern(t)));
            }
            // (a struct's, by the `AsRef<X>` bound of the parameter it is the instance of: `other.as_ref()` of `other:
            // &Rhs` with `Rhs: AsRef<UintRef> + ?Sized` at Rhs = UintRef, beside its `AsRef<[Limb]>` (crypto-bigint's
            // `impl<Rhs: ..> CtEq<Rhs> for UintRef`), as rustc's lookup in the generic body takes the bound's)
            if tf.is_empty()
                && let Some(t) = self.resolve(r).map(Self::strip_refs_ty)
                && matches!(t, Ty::Struct(_))
                && let Some((_, x)) = self.asref_of.iter().find(|(p, _)| Self::strip_refs_ty(*p) == t)
                && let Some((_, targets)) = crate::ast_summary::bound_args(&format!("AsRef<{x}>"))
                && let [target] = targets.as_slice()
                && let Ok(target) = self.prog.resolve_g(target, &[])
                && !self.prog.has_param(target)
            {
                return self.known(Ty::Ref(false, intern(target)));
            }
            // A wrapper that dereferences to [T] can use the slice's AsRef<[T]>.
            // An as_ref method on the wrapper itself takes precedence.
            if tf.is_empty() && !self.prog.user_traits.contains("AsRef")
                && let Some(t @ Ty::Struct(sid)) = self.resolve(rv)
                && self.prog.has_deref(sid) && self.called_method(sid, "as_ref").is_none()
                && let Some(slice @ Ty::Slice(_)) = self.prog.own_deref_target(t)
            {
                return self.known(Ty::Ref(false, intern(slice)));
            }
        }
        // The owning iterator's type carries the array length, including when the element type is still inferred.
        if n == "into_iter" && args.is_empty() && self.prog.struct_index.contains_key("IntoIter") {
            if let Expr::Array(xs) = recv {
                let element = self.var();
                for x in xs {
                    let value = self.expr(x);
                    self.unify(element, value);
                }
                return self.array_into_iter_type(element, xs.len() as u32);
            }
        }
        // `v.get(a..b)`: Option<&[T]>
        if (n == "get" || n == "get_mut")
            && (matches!(args.first(), Some(Expr::Range(..)))
                || matches!(args, [a] if matches!(a, Expr::Path(..) | Expr::Field(..) | Expr::MethodCall(..) | Expr::Paren(..) | Expr::Unary(..)) && {
                    let v = self.expr(a);
                    self.is_range_value(v)
                }))
            && {
                let r = self.expr(recv);
                self.elem_of(r).is_some()
            }
        {
            let r = self.expr(recv);
            let el = self.elem_of(r).unwrap();
            if let Some(Expr::Range(lo, hi, _)) = args.first() {
                for x in lo.iter().chain(hi.iter()) {
                    let v = self.expr(x);
                    let k = self.known(Ty::Usize);
                    self.unify(v, k);
                }
            }
            let sl = self.with(Shape::Slc(el));
            let rr = self.with(Shape::Ref(n == "get_mut", sl));
            return self.option_of(rr);
        }
        // (`v.index(r)` / `v.index_mut(r)` of a Vec with `r` a Range value, std's Index (pest's
        // `self.cache.index(range)`): `&[T]`, as `&v[r]`, which the lowering makes of it)
        if matches!(n, "index" | "index_mut") && named_trait.is_none() && tf.is_empty()
            && let [a] = args
            && matches!(a, Expr::Path(..) | Expr::Field(..) | Expr::MethodCall(..) | Expr::Paren(..) | Expr::Unary(..))
        {
            let r = self.expr(recv);
            let d = self.deref_expr(r);
            let root = self.find(d);
            let vec = match self.shape[root as usize] {
                Some(Shape::Known(Ty::Struct(sid))) => Some(sid),
                Some(Shape::Adt(b, _, _)) => Some(b),
                _ => None,
            };
            if vec.is_some_and(|sid| self.is_vec(self.prog.base_of(sid)) && self.prog.method(sid, n).is_none()) {
                let v = self.expr(a);
                if self.is_range_value(v) && let Some(el) = self.elem_of(d) {
                    let sl = self.with(Shape::Slc(el));
                    return self.with(Shape::Ref(n == "index_mut", sl));
                }
            }
        }
        // (a Vec's `try_into()`, into an array: `Result<[T; N], Vec<T>>`, its T the array's the uses decide
        // (finish_box_try_into))
        if n == "try_into" && args.is_empty() && self.prog.struct_index.contains_key("Result") {
            let r = self.expr(recv);
            let root = self.find(r);
            let vb = self.prog.struct_index.get("Vec").copied();
            let is_vec = match self.shape[root as usize] {
                Some(Shape::Adt(b, _, _)) => Some(b) == vb,
                Some(Shape::Known(Ty::Struct(sid))) => Some(self.prog.base_of(sid)) == vb,
                _ => false,
            };
            if is_vec {
                if let Some(el) = self.elem_of(r) {
                    let rb = self.prog.struct_index["Result"];
                    let t = self.var();
                    self.box_try_into.push((t, el));
                    return self.adt(rb, vec![t, r]);
                }
            }
        }
        // (a Vec's `drain(range)`: the lowering's `__drain`, a `vec::Drain<T>` (regex-syntax's `lits.as_mut().map(|lits|
        // lits.drain(..))`, a closure whose result nothing else tells))
        if n == "drain" && args.len() == 1 && matches!(&args[0], Expr::Range(..)) && self.prog.struct_index.contains_key("__VecDrain") {
            let r = self.expr(recv);
            let d = self.deref_expr(r);
            // Vec::drain is also available through a mutable guard. Keep the
            // iterator item tied to the guarded Vec while inferring collect().
            let vec = matches!(self.resolve(d), Some(Ty::Struct(sid)) if {
                let base = self.prog.base_of(sid);
                self.is_vec(base) || (self.is_guard(base)
                    && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from)
                    && matches!(self.prog.structs[sid as usize].args.first(), Some(Ty::Struct(inner)) if self.is_vec(self.prog.base_of(*inner))))
            });
            if let (true, Some(el)) = (vec, self.elem_of(d)) {
                if let Expr::Range(lo, hi, _) = &args[0] {
                    for x in lo.iter().chain(hi.iter()) {
                        let v = self.expr(x);
                        let k = self.known(Ty::Usize);
                        self.unify(v, k);
                    }
                }
                let ib = self.prog.struct_index["__VecDrain"];
                return self.adt(ib, vec![el]);
            }
        }
        // A computed Vec range uses the generic helper, whose RangeBounds
        // constraint supplies usize to e.g. `let r = 1..; v.drain(r)`.
        let n = if n == "drain" && args.len() == 1 && !matches!(crate::program::strip_parens(&args[0]), Expr::Range(..))
            && named_trait.is_none() && {
                let receiver = self.expr(recv);
                let d = self.deref_expr(receiver);
                matches!(self.resolve(d), Some(Ty::Struct(sid)) if self.is_vec(self.prog.base_of(sid)))
            }
        {
            "__drain_range"
        } else { n };
        // (`copy_within(a..=b, d)` of a slice, an array or a Vec: a range of usize and a usize, the range as written)
        // (of one a struct derefs to too: no other type std or the prelude has a method of the name)
        if n == "copy_within" && args.len() == 2 && {
            let r = self.expr(recv);
            self.elem_of(r).is_some() || {
                let d = self.deref_expr(r);
                matches!(self.resolve(d), Some(Ty::Struct(sid)) if self.prog.method(sid, "copy_within").is_none() && self.prog.std_method(sid, "deref").is_some())
            }
        } {
            let avs: Vec<u32> = args.iter().map(|a| self.expr(a)).collect();
            let mut a0 = &args[0];
            while let Expr::Paren(i) = a0 {
                a0 = i;
            }
            if let Expr::Range(lo, hi, _) = a0 {
                for x in lo.iter().chain(hi.iter()) {
                    let v = self.expr(x);
                    let k = self.known(Ty::Usize);
                    self.unify(v, k);
                }
            }
            let k = self.known(Ty::Usize);
            self.unify(avs[1], k);
            return self.known(Ty::Unit);
        }
        let r = self.expr(recv);
        // Match the view used by lowering before primitive method
        // inference can assign its fallback result to a closure body.
        if n == "borrow" && args.is_empty() && tf.is_empty()
            && let Some(receiver) = self.resolve(r)
            && let Some(target) = self.prog.reflexive_borrow_target(receiver)
        {
            return self.known(Ty::Ref(false, intern(target)));
        }
        if n == "borrow" && args.is_empty() && tf.is_empty() && let Some(target) = self.self_borrow
            && matches!(recv, Expr::Path(None, path) if matches!(path.segs.as_slice(), [s] if s.name == "self"))
        {
            return self.known(Ty::Ref(false, intern(target)));
        }
        // (a reference to a collection of std's whose elements are still open: `let t: Vec<&i64> = (&v).into_iter()
        // .collect();` of `let v = vec![1, 2, 3];` iterates by reference, not the collection's own into_iter)
        let n = if n == "into_iter" && args.is_empty() && named_trait.is_none() { self.open_collection_iter(r).unwrap_or(n) } else { n };
        // A method or function can also return an array. Use the receiver
        // inferred above so a nested method chain is visited only once.
        if n == "into_iter" && args.is_empty() && self.prog.struct_index.contains_key("IntoIter") {
            let root = self.find(r);
            if let Some(Shape::Arr(element, len)) = self.shape[root as usize] {
                return self.array_into_iter_type(element, len);
            }
            if let Some(Ty::Array(element, len)) = self.resolve(r) {
                let element = self.known(*element);
                return self.array_into_iter_type(element, len);
            }
            // (of a placeholder bounded by IntoIterator, some iterator of its items: the prelude's own by-value one)
            if self.rigid_calls.is_some() && let Some(item) = self.resolve(r).and_then(|t| self.rigid_item(t)) {
                let item = self.known(item);
                let base = self.prog.struct_index["IntoIter"];
                return self.adt(base, vec![item]);
            }
            let mut place = recv;
            while let Expr::Paren(inner) = place {
                place = inner;
            }
            if matches!(place, Expr::Path(..) | Expr::Field(..) | Expr::Index(..)) {
                // (a reference to a collection whose own into_iter takes it by value, `v.into_iter()` of `v: &Vec<T>`:
                // std's `impl IntoIterator for &Vec<T>`, the slice's iterator, not the Vec's by value (regex-automata's
                // `Properties::union(&props)` with `let mut it = props.into_iter().peekable()`))
                if let Some(t @ Ty::Ref(_, Ty::Struct(_))) = self.resolve(r) {
                    if let Some(it) = self.prog.std_into_iter_assoc(t, "IntoIter").filter(|&it| it != t) {
                        return self.known(it);
                    }
                }
            }
            // (an iterator's, std's `impl<I: Iterator> IntoIterator for I`: itself, `streams.into_iter().map(..)` of an
            // instance's `I = Once<T>` (proc-macro2's Extend<TokenStream>, which quote calls), `(1..4).into_iter()`)
            let root = self.find(r);
            let sid = match self.shape[root as usize] {
                Some(Shape::Known(Ty::Struct(sid))) => Some(sid),
                Some(Shape::Adt(b, _, _)) => Some(b),
                _ => None,
            };
            if sid.is_some_and(|sid| self.prog.std_method(sid, "next").is_some() && self.prog.std_method(sid, "into_iter").is_none()
                && (named_trait.is_some() || !self.prog.inherent_into_iter(sid, None)))
            {
                return r;
            }
        }
        // A repeat's Copy obligation is evaluated after method lookup.
        // A still unknown result extracted from its element needs a type
        // before we can choose a method on that result.
        if self.user && self.no_record == 0 && !self.repeat_copy.is_empty() && matches!(recv, Expr::Call(..)) {
            let root = self.find(r);
            if self.shape[root as usize].is_none() && !self.int_lit[root as usize] && !self.float_lit[root as usize] {
                for &(element, pos) in &self.repeat_copy {
                    if self.s.occurs(root, element, 0) {
                        self.ambiguity.get_or_insert_with(|| (pos, "type annotations needed (E0282)".into()));
                        break;
                    }
                }
            }
        }
        if self.user && self.no_record == 0
            && let Expr::Call(f, fields) = recv
            && let Expr::Path(None, path) = &**f
            && let [Expr::Path(None, field)] = fields.as_slice()
            && field.segs.last().is_some_and(|s| s.name == "PhantomData" && s.args.is_empty())
            && let Some(sid) = self.struct_by(path)
            && !self.prog.structs[sid as usize].generics.is_empty()
        {
            self.open_constructors.push((r, path.pos));
        }
        // Box<[T]>::into_vec preserves T for the rest of an iterator chain.
        if n == "into_vec" && args.is_empty() && tf.is_empty()
            && let Some(item) = self.box_slice_item(r)
            && let Some(&vec) = self.prog.struct_index.get("Vec")
        {
            return self.adt(vec, vec![item]);
        }
        let mut rv = self.deref_expr(r);
        if r != rv && named_trait.is_none()
            && let referent = self.find(rv)
            && matches!(self.shape[referent as usize], Some(Shape::Arr(..) | Shape::Known(Ty::Array(..))))
            && let Some(t @ Ty::Ref(_, Ty::Array(..))) = self.resolve(r)
            && !self.prog.ref_impl_defaults(n).is_empty()
            && let Ok(Some(id)) = self.prog.ref_self_default(t, n, None, |tr| !self.prog.ref_trait_hidden(tr))
            && self.prog.sigs[id as usize].params.first() == Some(&Ty::Param(0))
        {
            let avs = self.argument_vars(args, Some(id), Some(r), tf, None, expected);
            return self.apply_recv(Some(id), avs, r);
        }
        if r != rv && named_trait.is_none()
            && let referent = self.find(rv)
            && matches!(self.shape[referent as usize], Some(Shape::Known(Ty::Str)))
            && matches!(self.resolve(r), Some(Ty::Ref(false, Ty::Str)))
            && let Some(id) = self.prog.str_callable_default(n, args.len())
        {
            let avs = self.argument_vars(args, Some(id), Some(r), tf, None, expected);
            return self.apply_recv(Some(id), avs, r);
        }
        if self.deferred_opaque.is_some()
            && let Some(result) = self.deferred_opaque_method(rv, n, tf, args, expected)
        {
            return result;
        }
        let mut root = self.find(rv);
        if r != rv && self.shape[root as usize].is_none() && self.int_lit[root as usize] {
            self.constrain_boxed_number(r, n);
            root = self.find(rv);
        }
        if n == "push" && named_trait.is_none() && matches!(args, [arg] if diverges(arg)) {
            if let Some(Shape::Adt(base, start, 1)) = self.shape[root as usize]
                && self.is_vec(base) && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.std_items_from)
            {
                let element = self.adt_args[start as usize];
                self.diverging_arguments.push(element);
            }
        }
        // (a `&mut dyn Iterator` receiver is the reference itself, not the object auto_deref reaches: `objs.peekable()`'s
        // Self, by std's `impl<I: Iterator + ?Sized> Iterator for &mut I` (cc))
        let boxed = matches!(self.shape[root as usize], Some(Shape::Known(Ty::Dyn(_) | Ty::Box(Ty::Dyn(_)))))
            .then(|| if matches!(self.resolve(r), Some(Ty::Ref(true, Ty::Dyn(_)))) { r } else { self.auto_deref(r, None).0 });
        if n == "into_iter" && args.is_empty() && tf.is_empty() && named_trait.is_none()
            && boxed == Some(r) && self.resolve(r).is_some_and(|ty| self.prog.is_dyn_iterator_wrapper(ty))
        {
            return r;
        }
        if let Some(boxed) = boxed
            && let Some(t @ (Ty::Box(Ty::Dyn(_)) | Ty::Ref(true, Ty::Dyn(_)))) = self.resolve(boxed)
            && let Some(id) = self.prog.boxed_dyn_iterator_method(t, n)
            && (boxed == r || matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(..))))
        {
            let avs = self.argument_vars(args, Some(id), Some(boxed), tf, None, expected);
            self.turbofish = (!tf.is_empty()).then_some(tf as *const Vec<GArg>);
            let result = self.apply_recv(Some(id), avs, boxed);
            self.turbofish = None;
            // (the collection's elements from the item, as at the other `collect`s below: `let v: Vec<_> =
            // it.collect()` of `it: &mut dyn Iterator<Item = &str>`, then `v[0].len()`)
            if n == "collect" {
                self.s.queue_collect(rv, result, !tf.is_empty());
            }
            return result;
        }
        if n == "replace" && let [value] = args
            && let Some(Shape::Ptr(true, elem)) = self.shape[root as usize]
        {
            let value = self.expr(value);
            self.unify(elem, value);
            return elem;
        }
        // (a Vec, array or slice of number literals: the element type the program's impls for slices or arrays of
        // numbers take)
        if self.named_trait.is_none() && self.has_user_seq_impls() {
            self.narrow_literal_elems(r, n);
        }
        // (`r.to_owned()` with `r: &&X`: std's `impl<T: Clone> ToOwned for T` at `&X`, the receiver as it is, which
        // rustc's probe takes before any deref: the `&X`, as `r.clone()` (`s.to_owned()` of a `&&str` is a `&str`, not a
        // String). Not where the body writes the receiver's type with a type parameter, whose bounds choose. Of a `&&mut
        // X`, whose `&mut X` is not Clone, the impl at the receiver itself, by autoref: a copy of it, as `r.clone()`. Not of
        // a `&mut &X`, which the probe takes through the deref to X's ToOwned (`s.to_owned()` of an `iter_mut()`'s `&mut
        // &str` is a String))
        // ToOwned on an array copies the array before any slice unsizing.
        if n == "to_owned" && args.is_empty() && tf.is_empty() && self.named_trait.is_none()
            && self.prog.user_trait_methods(n).is_empty()
            && let Some(t @ Ty::Array(..) | Ty::Ref(_, &t @ Ty::Array(..))) = self.resolve(r)
            && !self.prog.has_param(t) && self.prog.implements(t, "Clone")
        {
            return self.known(t);
        }
        if n == "to_owned" && args.is_empty() && tf.is_empty() && self.named_trait.is_none()
            && self.prog.user_trait_methods(n).is_empty()
            && let Some(receiver @ Ty::Ref(false, inner @ Ty::Ref(mutable, _))) = self.resolve(r)
            && self.gen_ty(recv, 0).is_none()
        {
            return self.known(if *mutable { receiver } else { *inner });
        }
        // (a `Box<[T]>`'s, also behind references: std's `Clone for Box<[T]>` and the ToOwned of it give the Box, not the slice's to_vec)
        if args.is_empty() && matches!(n, "clone" | "to_owned") {
            if let Some(b) = self.box_slice_of(r) {
                return b;
            }
        }
        if let Some(Shape::Arr(el, _) | Shape::Slc(el)) = self.shape[root as usize] {
            return self.seq_method(r, el, n, tf, args);
        }
        if n == "clone" && args.is_empty() && self.prog.struct_index.contains_key("ManuallyDrop") {
            let declared = self.gen_root.zip(self.gen_ty(recv, 0));
            if let Some(t) = self.resolve(r).and_then(|t| self.prog.manually_drop_ref_clone(t, declared)) {
                return self.known(t);
            }
        }
        // (`r.clone()` with `r: &&X`: the `&X`, a copy of the reference rustc's probe takes at the receiver as it is; in
        // generic code what the written type's bounds choose (Program::ref_clone))
        if n == "clone" && args.is_empty() {
            if let Some(t @ Ty::Ref(..)) = self.resolve(r) {
                let declared = self.gen_root.zip(self.gen_ty(recv, 0));
                if self.prog.derived_clone_first(t) && let Ty::Ref(_, inner) = t { return self.known(*inner); }
                if let Some(t) = self.prog.ref_clone(t, declared) {
                    return self.known(t);
                }
            } else if let Some(t @ Ty::Struct(_)) = self.resolve(r) && self.prog.derived_clone_first(t) {
                return self.known(t);
            }
        }
        // (#315: a `Box<str>`'s own methods, also through references: `clone` / `to_owned` give the Box, `into_string` a
        // String, as the code generator's; the others are str's, through the deref below)
        if args.is_empty() && matches!(n, "clone" | "to_owned" | "into_string") {
            if let Some(b) = self.box_str_of(r) {
                if n != "into_string" {
                    return b;
                }
                if let Some(&ss) = self.prog.struct_index.get("String") {
                    return self.known(Ty::Struct(ss));
                }
            }
        }
        if n == "into_boxed_bytes" && args.is_empty() && self.box_str_of(r).is_some() {
            return self.known(Ty::Box(intern(Ty::Slice(intern(Ty::U8)))));
        }
        if args.is_empty() && tf.is_empty() && self.named_trait.is_none()
            && matches!(n, "clone" | "as_ref" | "as_mut")
            && let Some((bx, inner)) = self.box_parts(r)
        {
            if n != "clone" {
                return self.with(Shape::Ref(n == "as_mut", inner));
            }
            if !self.not_clone(inner, 0) && !self.resolve(inner).is_some_and(|ty| self.prog.lacks_clone_trait(ty)) {
                return bx;
            }
        }
        // (a scalar method's name on a struct without it that derefs (`self.as_bytes()` with `self: &Box<str>` and the
        // program's `impl<T: ?Sized> Deref for Box<T>`, allocator-api2's): the target's, as the deref steps below take
        // other methods)
        // TryInto is implemented for the original receiver by value via
        // TryFrom. Its destination can be learned later from the result.
        if is_builtin_scalar_method(n) && n != "try_into" {
            for _ in 0..4 {
                let sid = match self.shape[root as usize] {
                    Some(Shape::Known(Ty::Struct(sid))) => sid,
                    Some(Shape::Adt(b, _, _)) => b,
                    _ => break,
                };
                if self.prog.self_method(sid, n).is_some() {
                    break;
                }
                // (std's Rc / Arc's `clamp` is Ord's, at the pointer's step, `rc.clamp(Rc::new(1), Rc::new(9))`: not the
                // target number's, unless the target is a float, which is not Ord)
                if n == "clamp" && self.prog.is_prelude_rc(self.prog.base_of(sid)) && !self.rc_target_float(rv) {
                    break;
                }
                let Some(did) = self.prog.std_method(sid, "deref") else { break };
                let d = self.apply_recv(Some(did), vec![], rv);
                rv = self.deref_expr(d);
                root = self.find(rv);
            }
        }
        // (a scalar method's name on a `bool` / `()`, or a non-ASCII one on a `char`, which have none of them: a trait's
        // method the program implements for it, `true.saturating_mul(3)`, as any other method)
        let not_scalar = match self.shape[root as usize] {
            // A default trait method on a nominal receiver can have the
            // same name as a slice method, e.g. as_ptr returning *mut Self::Raw.
            Some(Shape::Known(Ty::Struct(_)) | Shape::Adt(..)) if n == "as_ptr" => true,
            // A rigid parameter gets its methods from its bounds, even when
            // the receiver entered a closure through an inferred parameter.
            Some(Shape::Known(Ty::Struct(sid))) if self.prog.is_placeholder(sid) => true,
            Some(Shape::Known(t)) if n == "is_multiple_of" => !t.is_int() || t.signed(),
            Some(Shape::Known(Ty::Bool | Ty::Unit)) => true,
            Some(Shape::Known(Ty::Char)) => !n.contains("ascii"),
            _ => false,
        };
        // (a value of a type parameter whose bound's trait has the method (`r.checked_mul(radix)` of `T: Helper`, #306):
        // the trait's, as the code generator's bound_method_call, not the number's own)
        let bound_trait = || {
            if !self.prog.num_trait_methods.contains(n) {
                return false;
            }
            let mut g = self.gen_ty(recv, 0);
            while let Some(Ty::Ref(_, i)) = g {
                g = Some(*i);
            }
            let Some(Ty::Param(i)) = g else { return false };
            let Some(gens) = self.gen_root.and_then(|r| self.prog.sigs.get(r as usize)).map(|s| &s.generics) else { return false };
            gens.get(i as usize).is_some_and(|(_, bs)| {
                bs.iter().any(|b| {
                    let tr = b.split('<').next().unwrap_or(b).trim();
                    // (its supertraits' too: `T: Child` with `trait Child: Base` and Base's `checked_mul`)
                    self.prog.dyn_methods(tr).iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(n))
                })
            })
        };
        if is_builtin_scalar_method(n) && !not_scalar && !bound_trait() {
            let mut avs = vec![];
            for a in args {
                avs.push(self.expr(a));
            }
            let sid = match self.shape[root as usize] {
                Some(Shape::Known(Ty::Struct(sid))) => Some(sid),
                Some(Shape::Adt(b, _, _)) => Some(b),
                _ => None,
            };
            // (not the type's own `try_into` where the call names std's TryInto)
            let of_std = named_trait.is_some_and(|tr| self.prog.std_path_beside_namesake(tr, n));
            if let Some(id) = sid.and_then(|s| self.prog.self_method(s, n)).filter(|&id| !of_std || self.prog.may_be_std_method(id, n)) {
                // (a method of the program's own type that has a scalar method's name (`checked_add`): its overloads too,
                // as below)
                let id = self.pick_inherent_overload(id, rv).map(|id| self.pick_by_trait_args(id, &avs, 1));
                return self.apply_recv(id, avs, rv);
            }
            return self.scalar_method(n, tf, args, r, rv, avs);
        }
        let sid = match self.shape[root as usize] {
            Some(Shape::Known(Ty::Struct(sid))) => Some(sid),
            Some(Shape::Adt(b, _, _)) => Some(b),
            _ => None,
        };
        if args.is_empty() && tf.is_empty() && matches!(n, "as_mut" | "as_ref") && self.named_trait.is_none()
            && let Some(pin) = sid.filter(|&sid| self.prog.is_prelude_pin(sid)).map(|sid| self.prog.base_of(sid))
            && let [pointer] = self.adt_view(rv, pin).as_slice()
        {
            // Pin::as_mut and Pin::as_ref reborrow the pointee. Keep the pointee's type variable, including dyn T.
            let mutable = n == "as_mut";
            let root = self.find(*pointer);
            let pointee = match self.shape[root as usize] {
                Some(Shape::Bx(target)) => Some(target),
                Some(Shape::Ref(borrow, target)) if borrow || !mutable => Some(target),
                Some(Shape::Known(Ty::Box(target))) => Some(self.known(*target)),
                Some(Shape::Known(Ty::Ref(borrow, target))) if borrow || !mutable => Some(self.known(*target)),
                _ => None,
            };
            if let Some(pointee) = pointee {
                let borrow = self.with(Shape::Ref(mutable, pointee));
                return self.adt(pin, vec![borrow]);
            }
        }
        // (a method with `self`: an associated function of the name is none (self_method), by the reference the receiver
        // reaches its struct through last, as the lowering's lookup (self_method_at))
        let mut wrap = None;
        let mut wrap_var = r;
        let mut v = r;
        while sid.is_some() {
            let x = self.find(v);
            match self.shape[x as usize] {
                Some(Shape::Ref(m, i)) => {
                    wrap = Some(m);
                    wrap_var = x;
                    v = i;
                }
                Some(Shape::Bx(i)) => {
                    wrap = None;
                    v = i;
                }
                _ => break,
            }
        }
        // (autoref specialization, `(&&&&&&auto).value_parser()` (clap's value_parser!): the impl rustc's probe takes
        // by the receiver's references and the impls' bounds (Program::ref_level_probe), as the code generator's)
        if wrap.is_some()
            && let Some(t) = self.resolve(r)
            && let Some((id, j, k, levels, autoref)) = self.prog.ref_level_probe(t, n)
            && j > 0
        {
            let mut at = t;
            for _ in k..levels {
                if let Ty::Ref(_, i) = at {
                    at = *i;
                }
            }
            let want = match autoref {
                Some(m) => Ty::Ref(m, intern(at)),
                None => at,
            };
            let recv_v = self.known(want);
            let avs = self.argument_vars(args, Some(id), Some(recv_v), tf, None, expected);
            self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
            let res = self.apply_recv(Some(id), avs, recv_v);
            self.turbofish = None;
            return res;
        }
        // (or the method the impl for a reference leaves to its trait, `(&&Source(&e)).vtable()`, as the code generator's)
        if wrap.is_some() && self.named_trait.is_none()
            && let Some(t @ Ty::Ref(mutable, inner @ Ty::Ref(..))) = self.resolve(r)
            && let Ok(Some(id)) = self.prog.ref_self_default_by_value(mutable, *inner, n)
        {
            let recv_v = self.known(t);
            let avs = self.argument_vars(args, Some(id), Some(recv_v), tf, None, expected);
            self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
            let res = self.apply_recv(Some(id), avs, recv_v);
            self.turbofish = None;
            return res;
        }
        let prog = self.prog;
        // (none beside the method a derive gives the type, where it has no impl of the trait or the module does not have
        // the trait in scope: `w.clone()` beside `impl<T: Src> Same for T {}` of a `trait Same { fn clone(&self) .. }`)
        let names_trait = named_trait.is_some() || self.named_trait.is_some();
        let default_method = |sid| prog.infer_self_default_method(sid, n)
            .filter(|&id| names_trait || !prog.derived_over_default(sid, n, id));
        // (std's method by the trait the call names or its bound: past the type's other methods of the name)
        let of_std = named_trait.is_some_and(|tr| prog.std_path_beside_namesake(tr, n));
        let named_method = named_trait.zip(sid).filter(|_| !of_std).and_then(|(tr, sid)| prog.named_trait_method(sid, tr, n));
        let mut callee = named_method.or_else(|| sid.and_then(|sid| {
            if of_std {
                return prog.std_method(sid, n).filter(|&id| prog.sigs[id as usize].has_self && prog.may_be_std_method(id, n));
            }
            prog.self_method_at(sid, n, wrap).map(|id| {
                io_position.and_then(|position| prog.scoped_io_blanket_method(sid, n, id, position)).unwrap_or(id)
            }).map(|id| {
                // (an inherent method, or a trait impl's, is first only at its own step of the probe: a default method
                // of a trait of the program's in scope at an earlier one is the call's, as the lowering takes it
                // (method_call_inner))
                if prog.sigs[id as usize].trait_of.is_some() || self.named_trait.is_some() {
                    return id;
                }
                prog.earlier_step_default(sid, n, id, wrap).filter(|&d| {
                    prog.sigs[d as usize].trait_of.as_deref().is_none_or(|tr| prog.struct_trait_named(tr.split('<').next().unwrap_or(tr).trim()))
                }).unwrap_or(id)
            }).or_else(|| {
                // (of two traits' default methods of the name, the one at the earlier step, as for an inherent one
                // above: T's `fn h(&self)` beside U's `fn h(&mut self)`, whichever the lookup met last)
                // (the other trait named in the module, or both only through globs)
                let id = default_method(sid)?;
                if self.named_trait.is_some() || prog.sigs[id as usize].trait_of.is_none() {
                    return Some(id);
                }
                let short = |d: u32| prog.sigs[d as usize].trait_of.as_deref().map(|tr| tr.split('<').next().unwrap_or(tr).trim());
                prog.earlier_step_default(sid, n, id, wrap).filter(|&d| {
                    short(d).is_none_or(|tr| {
                        !prog.struct_trait_hidden(tr) && (prog.struct_trait_named(tr) || short(id).is_some_and(|tr| !prog.struct_trait_named(tr)))
                    })
                }).or(Some(id))
            })
        }));
        // (a method with `self` of both `impl Tr for S` and `impl Tr for &S`, `(&s).into_iter()`: rustc's probe takes
        // the reference's impl at the receiver's own step, before the struct's at the deref's (`S::__ref_m`, as the
        // lowering calls it), also while the struct's arguments are not known yet, `Stack { items: vec![1, 2] }`)
        if let (Some(m), Some(id), Some(s)) = (wrap, callee, sid)
            && named_trait.is_none()
            && !(self.prog.ref_impls.is_empty() && self.prog.ref_impl_pats.is_empty())
            && matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Struct(p)) if self.prog.base_of(*p) == self.prog.base_of(s))
            && let Some((rid, rm)) = self.struct_ref_impl_method(s, n)
            && rm == m
        {
            let avs = self.argument_vars(args, Some(rid), Some(wrap_var), tf, None, expected);
            self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
            let r = self.apply_recv(Some(rid), avs, wrap_var);
            self.turbofish = None;
            return r;
        }
        // (not a method of an impl whose bounds surely fail of the receiver's instance, `impl<T: Clone> W<T>`'s `get`
        // of a `W<N>`: the instance's own lookup, which passes over it to another impl or to none, and then to what the
        // type derefs to, as the lowering's (Program::impl_bounds_surely_fail))
        if let Some(id) = callee && self.named_trait.is_none()
            && let Some(Shape::Adt(..)) = self.shape[root as usize]
            && self.prog.sigs[id as usize].generics.iter().any(|g| !g.1.is_empty())
            && let Some(t @ Ty::Struct(inst)) = self.resolve(rv)
            && self.prog.impl_bounds_surely_fail(id, t)
        {
            callee = self.prog.self_method_at(inst, n, wrap);
        }
        // (of two traits that give the type the method, one that the fn's module does not have in scope is no candidate,
        // as the lowering's struct_trait_out_of_scope: `S.get()` where only `b::B` is imported is B's, whichever impl
        // is first. A type parameter's bounds give theirs below; in a closure of a generic fn they are not looked at)
        if let (Some(id), Some(sid)) = (callee, sid)
            && named_trait.is_none() && self.user && (self.clo_depth == 0 || self.gen_root.is_none())
            && prog.multi_trait_methods.contains(n)
            && let hidden = (|c: u32| prog.blanket_trait_head(c).is_some_and(|tr| prog.tdb.user.contains(tr) && prog.struct_trait_hidden(tr)))
            && hidden(id)
        {
            let visible = |c: u32| {
                let sig = &prog.sigs[c as usize];
                sig.has_self && !hidden(c)
                    && sig.self_ty.is_none_or(|st| prog.match_ty(st, Ty::Struct(sid), &mut vec![None; sig.generics.len()]))
            };
            let key = format!("{}::{n}", prog.structs[prog.base_of(sid) as usize].name);
            callee = prog.overloads.get(&key).into_iter().flatten().copied().find(|&c| visible(c))
                .or_else(|| prog.self_default_method_matching(sid, n, visible)).or(callee);
        }
        // (a receiver of a type parameter as the generic body writes it, whose bounds' trait has the method, beside another
        // trait's method of the name that the instance has: the bound's, as the lowering's bound_method_call takes it,
        // so its arguments are typed by it; ed25519-dalek's `h.update([1])` of a `CtxDigest: Digest` at sha2's
        // Sha512, whose Update::update takes a `&[u8]` beside Digest's `impl AsRef<[u8]>`)
        if let Some(id) = callee && self.named_trait.is_none() && self.clo_depth == 0 && self.gen_root.is_some()
            && prog.sigs[id as usize].impl_trait.is_some()
            && (prog.blanket.contains_key(n) || prog.names[id as usize].split('#').next().is_some_and(|group| prog.overloads.contains_key(group)))
            && let Some(pick) = self.bound_trait_pick(recv, n, id)
        {
            callee = Some(pick);
        }
        // (and of the impls of that trait, the one whose header gives the trait's arguments the bound writes: of `C:
        // Desc<'local, JClass<'o>>` at a `JNIString`, `impl<T: AsRef<JNIStr>> Desc<JClass> for T`'s `lookup`, not `impl<T:
        // AsRef<T>> Desc<T> for T`'s, which the instance's lookup takes first (jni))
        if let Some(id) = callee && self.named_trait.is_none() && self.gen_root.is_some()
            && (self.clo_depth == 0 || matches!(recv, Expr::Call(..)))
            && prog.sigs[id as usize].impl_trait.is_some() && !prog.generic_impl_fn_targs.is_empty()
            && let Some(pick) = self.bound_targs_pick(recv, n, id)
        {
            callee = Some(pick);
        }
        // As in method_call_inner, a hidden trait impl must not determine
        // the result of a visible blanket method in a generic argument.
        if self.named_trait.is_none() && prog.blanket.contains_key(n)
            && let (Some(sid), Some(id)) = (sid, callee)
            && let Some(tr) = prog.sigs[id as usize].impl_trait.as_deref()
            && !self.body_root().is_some_and(|root| prog.sigs[root as usize].impl_trait.as_deref() == Some(tr))
            && let Some(visible) = prog.named_blanket_over_glob(sid, n, id)
        {
            callee = Some(visible);
        }
        // Tuple impls share a method table even when their element types differ.
        // Ignore an out-of-scope trait and let the visible impl infer an integer
        // literal in the receiver before the literal defaults to i32. A provided method's trait counts too:
        // `(1, 2, 3).into()` beside nom's `Parser::into`, for a struct's std `into` as well.
        if self.named_trait.is_none()
            && let Some(owner) = sid.map(|sid| self.prog.base_of(sid))
            && (n == "into" || self.prog.structs[owner as usize].name.starts_with("#tuple"))
            && let Some(id) = callee
            && let sig = &self.prog.sigs[id as usize]
            && let Some(trait_name) = sig.impl_trait.as_deref().or(sig.trait_of.as_deref())
            && let trait_name = trait_name.split('<').next().unwrap_or(trait_name).trim_end()
            && self.prog.tdb.user.contains(trait_name)
            && (self.prog.struct_trait_hidden(trait_name)
                || self.resolve(rv).is_some_and(|receiver| self.prog.provided_method_lacks_impl(id, receiver)))
        {
            let prog = self.prog;
            let key = format!("{}::{n}", prog.structs[owner as usize].name);
            let mut candidates = prog.overloads.get(&key).into_iter().flatten().copied().filter(|&candidate| {
                let call = &prog.sigs[candidate as usize];
                call.has_self
                    && call.generics.is_empty()
                    && !call.impl_trait.as_deref().is_some_and(|name| {
                        prog.tdb.user.contains(name) && prog.struct_trait_hidden(name)
                    })
                    && call.self_ty.is_some_and(|ty| self.fits(rv, ty, 0))
            });
            callee = candidates.next().filter(|_| candidates.next().is_none());
        }
        // A method on the pointee taking this exact Pin is found before a trait
        // method on the Pin wrapper that needs another receiver adjustment.
        if callee.is_some_and(|id| prog.sigs[id as usize].impl_trait.is_some())
            && sid.is_some_and(|sid| prog.is_prelude_pin(sid))
            && let Some(receiver) = self.resolve(rv)
            && let Some((true, target @ Ty::Struct(owner))) = prog.pinned_reference(receiver)
            && let Some(method) = prog.method(owner, n)
        {
            let hidden_inherent = prog.inherent_method_hidden(owner, n);
            let fits = |id: u32| {
                let signature = &prog.sigs[id as usize];
                signature.has_self
                    && (!hidden_inherent || signature.impl_trait.is_some())
                    && named_trait.is_none_or(|name| signature.impl_trait.as_deref()
                        .is_some_and(|tr| crate::traits::trait_name(tr) == name))
                    && signature.params.first().is_some_and(|&formal| {
                        prog.match_ty_exact(formal, receiver, &mut vec![None; signature.generics.len()])
                    })
                    && prog.impl_bounds_hold(id, target)
            };
            if let Ok(Some(id)) = prog.arbitrary_receiver_method(method, fits) {
                let receiver = self.known(target);
                let arguments = self.argument_vars(args, Some(id), Some(receiver), tf, None, expected);
                self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
                let result = self.apply_recv(Some(id), arguments, receiver);
                self.turbofish = None;
                return result;
            }
        }
        // Carry the element through pinned and boxed sequences before
        // numeric fallback can turn a following Cell::get() into i32.
        if matches!(n, "get_unchecked" | "get_unchecked_mut") && args.len() == 1
            && let Some(mut receiver) = self.resolve(rv)
        {
            while let Ty::Ref(_, inner) = receiver {
                receiver = *inner;
            }
            let pointee = prog.unchecked_index_pointee(receiver, n.ends_with("_mut"));
            if let Ty::Struct(sid) = pointee.unwrap_or(receiver)
                && prog.is_prelude_struct(sid) && prog.structs[sid as usize].name == "String"
            {
                // String dereferences to str. A following method on an
                // unsafe block needs the slice type before lowering.
                let range = self.expr(&args[0]);
                self.is_range_value(range);
                return self.known(Ty::Ref(n.ends_with("_mut"), intern(Ty::Str)));
            }
            if let Some(Ty::Array(element, _) | Ty::Slice(element)) = pointee {
                let elem = self.known(*element);
                return self.seq_method(rv, elem, n, tf, args);
            }
        }
        // (and `split_first` / `split_last` of a Vec, the prelude's `__exr_slice_<n>`: `Option<(&T, &[T])>` of its T,
        // bindgen's `input_headers.split_last()` of a `Vec<Box<str>>`, whose `header.clone().into()` is a String)
        if callee.is_none() && (matches!(n, "first_chunk" | "last_chunk" | "first_chunk_mut" | "last_chunk_mut" | "split_first_chunk" | "split_last_chunk" | "as_chunks" | "as_chunks_mut" | "as_rchunks" | "as_rchunks_mut"
            | "split_first" | "split_last" | "split_first_mut" | "split_last_mut") && args.is_empty()
            || matches!(n, "get_unchecked" | "get_unchecked_mut" | "split_at" | "split_at_mut") && args.len() == 1
            // (and its splits by a predicate, `machine_info.split(|b| *b == b'\n')` of whoami's `fs::read` Vec: the
            // `&[T]` items, whose `strip_prefix(..).unwrap_or(i)` is a slice's)
            || matches!(n, "split" | "rsplit" | "split_mut" | "rsplit_mut" | "split_inclusive" | "split_inclusive_mut") && args.len() == 1
            || matches!(n, "splitn" | "rsplitn" | "splitn_mut" | "rsplitn_mut") && args.len() == 2)
            && sid.is_some_and(|sid| self.is_vec(self.prog.base_of(sid)))
            && let Some(elem) = self.elem_of(rv)
        {
            return self.seq_method(rv, elem, n, tf, args);
        }
        // (and the slice's methods that the prelude's `__exr_slice_<n>` gives, of a Vec, which has none of them itself:
        // `v.split(|b| *b == b'\n')` is a `__SliceSplit<u8, F>` here, so that a loop over it has `&[u8]` items while
        // its body is inferred (whoami's `p.strip_suffix(..)` of a `p` from a Vec's split))
        if callee.is_none() && tf.is_empty()
            && match args.len() {
                0 => matches!(n, "utf8_chunks" | "escape_ascii" | "trim_ascii" | "trim_ascii_start" | "trim_ascii_end" | "as_ptr_range" | "as_mut_ptr_range"),
                1 => matches!(n, "split" | "rsplit" | "split_inclusive" | "split_mut" | "strip_prefix" | "strip_suffix" | "rchunks" | "rchunks_exact" | "rchunks_mut" | "rchunks_exact_mut" | "split_at_checked" | "split_at_mut_checked"),
                2 => matches!(n, "splitn" | "rsplitn"),
                _ => false,
            }
            && sid.is_some_and(|sid| self.is_vec(self.prog.base_of(sid)) && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&item| item >= self.prog.std_items_from))
            && self.prog.index.contains_key(&format!("__exr_slice_{n}"))
            && let Some(elem) = self.elem_of(rv)
        {
            return self.seq_method(rv, elem, n, tf, args);
        }
        // (and the slice's other splits, which the prelude's `impl<T> __SliceSplitExt<T> for [T]` gives: `v.chunk_by(..)`
        // of a Vec is the slice's, its pieces `&[T]`)
        if callee.is_none() && tf.is_empty()
            && matches!((n, args.len()), ("chunk_by" | "chunk_by_mut" | "rsplit_mut" | "split_inclusive_mut", 1) | ("splitn_mut" | "rsplitn_mut", 2))
            && sid.is_some_and(|sid| self.is_vec(self.prog.base_of(sid)) && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&item| item >= self.prog.std_items_from))
            && let Some(&id) = self.prog.index.get(&format!("__slice::{n}"))
            && self.prog.sigs[id as usize].impl_trait.as_deref().is_some_and(|tr| tr.starts_with("__SliceSplitExt"))
            && let Some(elem) = self.elem_of(rv)
        {
            let slice = self.with(Shape::Slc(elem));
            let args = self.argument_vars(args, Some(id), Some(slice), tf, None, expected);
            return self.apply_recv(Some(id), args, slice);
        }
        // (a method of an impl for a reference to the struct, `impl Deserializer for &mut De`'s `d.m()`: Self is the
        // reference the receiver is, or the one the call takes of it (`De::__ref_m`, as the lowering calls it))
        if callee.is_none() && !(self.prog.ref_impls.is_empty() && self.prog.ref_impl_pats.is_empty()) {
            if let Some((id, m)) = sid.and_then(|sid| self.struct_ref_impl_method(sid, n)) {
                let recv = if wrap == Some(m) { wrap_var } else { self.with(Shape::Ref(m, rv)) };
                let avs = self.argument_vars(args, Some(id), Some(recv), tf, None, expected);
                self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
                let r = self.apply_recv(Some(id), avs, recv);
                self.turbofish = None;
                return r;
            }
        }
        let slice_ty = Ty::Slice(&Ty::Unit);
        if callee.is_none() && tf.is_empty()
            && sid.is_some_and(|sid| self.is_vec(self.prog.base_of(sid)))
            && (!Program::std_inherent(slice_ty, n) || Program::mut_self_inherent(slice_ty, n))
            && let Some((name, &id)) = self.prog.index.get_key_value(&format!("__slice::__ref_{n}"))
            && self.prog.overloads.get(name).is_none_or(|group| group.len() == 1)
            && matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(false, Ty::Slice(_))))
            && let Some(elem) = self.elem_of(rv)
        {
            // A method taking `&[T]` by value can determine the element type of its Vec receiver.
            let slice = self.with(Shape::Slc(elem));
            let receiver = self.with(Shape::Ref(false, slice));
            let args = self.argument_vars(args, Some(id), Some(receiver), tf, None, expected);
            return self.apply_recv(Some(id), args, receiver);
        }
        let mut rv = rv;
        let mut sid = sid;
        let mut hops = 0;
        while callee.is_none() && hops < 4 {
            let Some(s0) = sid else { break };
            // Vec's built-in methods and slice coercions are resolved from the vector below.
            let base = self.prog.base_of(s0);
            if self.is_vec(base)
                && self.prog.struct_item.get(base as usize).is_some_and(|&item| item >= self.prog.std_items_from)
            {
                break;
            }
            let Some(did) = self.prog.std_method(s0, "deref") else { break };
            // (a guard (RefCell's Ref / RefMut, MutexGuard) has none of these itself: `g.clone()` is the value's)
            let guard = matches!(self.prog.structs[self.prog.base_of(s0) as usize].name.as_str(), "Ref" | "RefMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "PeekMut") || self.prog.unwind_safe == Some(base);
            // (`to_owned` of a Clone struct is the struct, std's `impl<T: Clone> ToOwned for T` at its own step: a
            //  derived Clone too, which has no entry among the methods. The result is the receiver's type, so a closure
            //  returning it, `|| w.to_owned()`, has its type)
            let own_clone = n == "to_owned" && args.is_empty() && !guard
                && (self.prog.self_method(s0, "clone").is_some()
                    || self.prog.derived.get(&base).is_some_and(|d| d.iter().any(|t| t == "Clone")));
            if own_clone {
                return rv;
            }
            // (and the program's `w.clone()` of a type with no Clone that derefs, `impl<T> Deref for Guard<T>`: rustc's
            // probe goes on to the target, whose clone it is, as the code generator's clone_call takes `(*w).clone()`)
            let clone_through = n == "clone" && args.is_empty() && self.user && self.named_trait.is_none() && self.not_clone(rv, 0);
            // (`w.max(v)` of a type of the program's with an Ord of its own, derived or written: Ord's, at the
            // receiver's step, not its target's (`W { val: 4 }.max(W { val: 5 })` of a `W<T>: Deref<Target = T>`))
            let own_ord = matches!(n, "max" | "min" | "clamp")
                && self.prog.struct_item.get(base as usize).is_some_and(|&item| item < self.prog.prelude_from)
                && (self.prog.derived.get(&base).is_some_and(|d| d.iter().any(|t| t == "Ord"))
                    || self.prog.impls.contains(&(base, "Ord".to_string())));
            // (and std's Rc / Arc, whose comparison traits are by the target's: `rc.max(Rc::new(5))` is
            // `Rc<i32>`'s Ord::max, and `rc.lt(&other)` its PartialOrd's. A float's `max` / `min` / `clamp` go on to
            // the float's own, as `Rc<f64>` is not Ord)
            let own_ord = own_ord || self.prog.is_prelude_rc(base) && match n {
                "ne" | "lt" | "le" | "gt" | "ge" => true,
                "max" | "min" | "clamp" => !self.rc_target_float(rv),
                _ => false,
            };
            if !own_ord && (guard || clone_through || !matches!(n, "clone" | "to_string" | "cmp" | "partial_cmp" | "eq")) {
                let r = self.apply_recv(Some(did), vec![], rv);
                rv = self.deref_expr(r);
                let root = self.find(rv);
                sid = match self.shape[root as usize] {
                    Some(Shape::Known(Ty::Struct(sid))) => Some(sid),
                    Some(Shape::Adt(b, _, _)) => Some(b),
                    _ => None,
                };
                callee = sid.and_then(|sid| self.prog.self_method(sid, n).or_else(|| default_method(sid)));
            } else {
                break;
            }
            hops += 1;
        }
        // A struct that dereferences to a sequence can use its iteration, chunking and splitting methods.
        if callee.is_none() && hops > 0
            && (matches!(n, "iter" | "iter_mut" | "as_chunks" | "as_chunks_mut" | "as_rchunks" | "as_rchunks_mut" | "align_to" | "align_to_mut" | "utf8_chunks" | "escape_ascii" | "trim_ascii" | "trim_ascii_start" | "trim_ascii_end") && args.is_empty()
                || matches!(n, "split" | "rsplit" | "split_mut" | "split_at" | "split_at_mut") && args.len() == 1)
        {
            let root = self.find(rv);
            if let Some(Shape::Arr(el, _) | Shape::Slc(el)) = self.shape[root as usize] {
                return self.seq_method(rv, el, n, tf, args);
            }
        }
        // (inherent methods of one name in impls for two instances of the type (`impl W<i32> { fn f(&self) }`, `impl
        // W<u8> ..`, either's `Either<&L, &R>` / `Either<&mut L, &mut R>`): the one whose self type the receiver is.
        // A partially known receiver can select an impl when its shape rules out all others.)
        if let Some(id) = callee {
            callee = self.pick_inherent_overload(id, rv);
            if callee.is_none() && tf.is_empty() && !self.known_in_full(rv, 0) {
                let avs = self.argument_vars(args, None, Some(rv), tf, None, expected);
                let result = self.var();
                self.pending_methods.push((id, rv, avs, result));
                return result;
            }
        }
        // (`b.clone()` of a Box or an array: the receiver's own type, its variables kept (`Box::new(22).clone()`
        // where a `Box<isize>` is wanted: the literal is not settled to i32 here))
        let rroot = self.find(rv);
        {
            // (the receiver before auto-deref: for a Box, deref_expr gave its contents)
            // (only when what the Box holds is a numeric literal not settled yet: sharing the variable otherwise would let a
            // coercion's target (`let c: Box<dyn A> = v.clone()`) flow back into the receiver)
            let r0 = self.find(r);
            let lit = match self.shape[r0 as usize] {
                Some(Shape::Bx(i) | Shape::Arr(i, _)) => {
                    let ir = self.find(i);
                    self.shape[ir as usize].is_none() && (self.int_lit[ir as usize] || self.float_lit[ir as usize])
                }
                _ => false,
            };
            if callee.is_none() && n == "clone" && args.is_empty() && lit {
                return r;
            }
        }
        // (`x.clone()`: struct で clone を持たない (derive の Copy など) か、整数・浮動小数点・bool・char・生ポインタ)
        // For a numeric literal that has not defaulted, the result of
        // Clone constrains the same inference variable as its receiver.
        let prim = matches!(self.shape[rroot as usize], Some(Shape::Known(t)) if t.is_int() || t.is_float() || matches!(t, Ty::Unit | Ty::Bool | Ty::Char | Ty::Ptr(..)))
            || self.shape[rroot as usize].is_none() && (self.int_lit[rroot as usize] || self.float_lit[rroot as usize]);
        // (and a closure's, a fn item's or a fn pointer's, whose Clone gives the same type: not a scalar's method of the
        // name, `let c = h.clone(); c.call(req)` of a closure or an async fn implementing a program's trait)
        let closure = matches!(self.shape[rroot as usize], Some(Shape::Clo(..) | Shape::Fnp(..) | Shape::Known(Ty::Fn(_))));
        if callee.is_none() && n == "clone" && args.is_empty() && (sid.is_some() || prim || closure) {
            // (`r.clone()` with `r: &S` and S a type of the program that is not Clone: the reference's clone, `&S`)
            let fr = self.find(r);
            let refd = matches!(self.shape[fr as usize], Some(Shape::Ref(..)));
            // (and an instance with such an argument, `Option<NoClone>`, but for the shared pointers: as the code does)
            if refd && self.not_clone(rv, 0) {
                return r;
            }
            return rv;
        }
        // Use the same layout as lowering when a match or another constructor
        // embeds the borrowed-sequence adapter in its inferred result.
        if n == "flatten" && tf.is_empty() && args.is_empty()
            && let Some(id) = callee
            && self.prog.names[id as usize] == "Iterator::flatten"
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
            && let Some(item) = self.assoc_var(r, "Item").and_then(|item| self.resolve(item))
            && let Some((base, element)) = self.prog.flatten_ref_layout(item)
        {
            let element = self.known(element);
            return self.adt(base, vec![r, element]);
        }
        // (a lookup by a borrowed key of a map or set whose key is not known yet, `if !m.contains_key(chunk) {
        // m.insert(chunk, ..) }` with `chunk: &[u8]` (ucd-trie's): rustc's `K: Borrow<Q>` does not decide K, which the
        // insert does, where the prelude's `&K` would make it `[u8]`. The argument is inferred by itself)
        let unknown_key = args.len() == 1
            && matches!(n, "get" | "get_mut" | "get_key_value" | "contains_key" | "contains" | "remove" | "remove_entry" | "take")
            && sid.is_some_and(|s| {
                let base = self.prog.base_of(s) as usize;
                matches!(self.prog.structs[base].name.as_str(), "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet")
                    && self.prog.struct_item.get(base).is_some_and(|&i| i >= self.prog.prelude_from)
            })
            && {
                let root = self.find(rv);
                match self.shape[root as usize] {
                    Some(Shape::Adt(_, st, l)) => self.adt_vars_of(st, l).first().is_some_and(|&k| {
                        let k = self.find(k);
                        self.shape[k as usize].is_none()
                    }),
                    _ => false,
                }
            };
        // (a callback of std's Iterator's whose input is the item, as the generic body writes it, before the callback's
        // body is inferred: `n.count_ones()` of `blocks().fold(0, |acc, n| ..)` with `B: BitBlock` is the bound's)
        if self.gen_root.is_some()
            && !args.is_empty()
            && let Some(id) = callee
            && self.prog.sigs[id as usize].trait_of.as_deref() == Some("Iterator")
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
        {
            let prog = self.prog;
            self.note_iterator_callback_bounds(recv, &prog.sigs[id as usize], args);
        }
        let mut avs = if unknown_key {
            let _ = self.expr(&args[0]);
            vec![self.var()]
        } else {
            self.argument_vars(args, callee, Some(rv), tf, None, expected)
        };
        // The prelude's direct lookup methods take &K. For std's
        // borrowed lookup the query instead has type &Q with K: Borrow<Q>.
        // An unsized Q cannot be the stored key. Leave K to insertions
        // and other uses, while retaining the method's result constraints.
        if avs.len() == 1 && matches!(n, "get" | "get_mut" | "get_key_value" | "contains_key" | "contains" | "remove" | "take")
            && let Some(base) = sid.map(|s| self.prog.base_of(s))
            && match self.prog.structs[base as usize].name.as_str() {
                "HashMap" | "BTreeMap" => !matches!(n, "contains" | "take"),
                "HashSet" | "BTreeSet" => matches!(n, "get" | "contains" | "remove" | "take"),
                _ => false,
            }
            && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from)
            && matches!(self.resolve(avs[0]), Some(Ty::Ref(_, Ty::Str | Ty::Slice(_))))
        {
            avs[0] = self.var();
        }
        // (std's Rc / Arc's Ord `max` / `min`, at the pointer's step (above): the receiver's type, and the argument one
        // of it, so a field of the result is reached through the deref, `p.max(q).tag`)
        if callee.is_none() && tf.is_empty() && matches!(n, "max" | "min") && avs.len() == 1
            && sid.is_some_and(|s| self.prog.is_prelude_rc(self.prog.base_of(s)))
            && !self.rc_target_float(rv)
        {
            self.unify(avs[0], rv);
            return rv;
        }
        if self.prog.track_path_values
            && let ([argument], [callback]) = (args, avs.as_slice())
            && matches!(crate::program::strip_parens(argument), Expr::Closure(..))
            && let Some(&receiver) = self.path_values.get(&r).or_else(|| self.path_values.get(&rv))
            && let Some(id) = callee
            && let Some(path) = if self.prog.path_option_map == Some(id)
                || n == "and_then" && self.prog.names[id as usize] == "Option::and_then"
                    && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
            {
                receiver.unwrap(PathWrapper::Option)
            } else if receiver == PathNesting::PATH_ITERATOR && matches!(n, "map" | "filter_map" | "for_each")
                && self.prog.sigs[id as usize].trait_of.as_deref() == Some("Iterator")
                && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
            {
                Some(PathNesting::PATH)
            } else {
                None
            }
        {
            // The borrowed type is erased to str, but the callback body still
            // needs it to select constructors such as Cow::Borrowed.
            let root = self.find(*callback);
            if let Some(Shape::Clo(start, 1)) = self.shape[root as usize] {
                let parameter = self.adt_args[start as usize];
                self.path_values.insert(parameter, path);
                if path == PathNesting::PATH {
                    self.path_callbacks.push(crate::program::strip_parens(argument) as *const Expr as usize);
                }
            }
        }
        // `it.zip(&v)` / `it.chain([x])`: Vec / スライス / 配列の引数はそのイテレータの型
        if matches!(n, "zip" | "chain") && avs.len() == 1 && callee.is_none_or(|id| {
            let sig = &self.prog.sigs[id as usize];
            sig.trait_of.as_deref().or(sig.impl_trait.as_deref()) == Some("Iterator")
                && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
        }) {
            let mut base = self.resolve(avs[0]);
            let is_ref = matches!(base, Some(Ty::Ref(..)));
            // (`&&C` is no IntoIterator: E0277, `&&HashSet<u8>` is not an iterator)
            let one_ref = !matches!(base, Some(Ty::Ref(_, Ty::Ref(..))));
            // (`it.zip(dst)` with dst: &mut [T] / `zip(&mut v)`: its iter_mut, as IntoIterator for &mut gives)
            let is_mut = matches!(base, Some(Ty::Ref(true, _)));
            while let Some(Ty::Ref(_, i)) = base {
                if matches!(i, Ty::Slice(_)) {
                    break;
                }
                base = Some(*i);
            }
            let vec_id = self.prog.struct_index.get("Vec").copied();
            let opt_id = self.prog.struct_index.get("Option").copied();
            let deque_id = self.prog.struct_index.get("VecDeque").copied().filter(|&id| {
                self.prog.struct_item.get(id as usize).is_some_and(|&item| item >= self.prog.prelude_from)
            });
            // The item type of an Option can still be open. Converting it
            // to an iterator lets chain's Item equality constrain that type.
            let argument = self.find(avs[0]);
            let open_option = base.is_none()
                && callee.is_some_and(|id| self.prog.sigs[id as usize].trait_of.as_deref() == Some("Iterator")
                    && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from))
                && matches!(self.shape[argument as usize], Some(Shape::Adt(id, _, _))
                    if Some(id) == opt_id
                        && self.prog.struct_item.get(id as usize).is_some_and(|&item| item >= self.prog.std_items_from));
            let seq = match base {
                Some(Ty::Ref(_, Ty::Slice(_))) | Some(Ty::Array(..)) => true,
                Some(Ty::Struct(s)) => {
                    let id = Some(self.prog.base_of(s));
                    id == vec_id || id == opt_id || (!is_mut && id == deque_id)
                        // (std's other collections, `zip(&set)` / `chain(&map)` / `chain(heap)`)
                        || one_ref && self.prog.std_collection_with(s, if !is_ref { "into_iter" } else if is_mut { "iter_mut" } else { "iter" })
                }
                _ => open_option,
            };
            let syntactic_array = matches!(&args[0], Expr::Array(_) | Expr::Repeat(..));
            // (a value, or a reference to one, of a type with the program's IntoIterator impl for it, `zip(self)` of a
            // `&Utf8Sequence` with `impl IntoIterator for &Utf8Sequence`: its into_iter)
            let own = match base {
                Some(Ty::Struct(s)) if Some(self.prog.base_of(s)) != vec_id && Some(self.prog.base_of(s)) != opt_id => {
                    // (an impl for the reference is indexed as `Seq::__ref_into_iter`)
                    let m = self.prog.self_method(s, if is_ref { "__ref_into_iter" } else { "into_iter" });
                    m.is_some_and(|f| {
                        let sg = &self.prog.sigs[f as usize];
                        sg.has_self
                            && (is_ref || !matches!(sg.params.first(), Some(Ty::Ref(..))))
                            && self.prog.item_of.get(f as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from)
                    }) && self.prog.self_method(s, "next").is_none()
                }
                _ => false,
            };
            // (an Option whose item is open, `.chain(None)` or `.chain(Some(4))`: its iterator over that same item, the
            // argument's own variable, so that Item = Self::Item gives the argument its type. A copy of the argument
            // inferred again would leave the argument's own `None` with an open item, "type annotations needed")
            let open_item = match self.shape[argument as usize] {
                // (also an integer literal's, `Some(4)`, which resolve already reads as an i32)
                Some(Shape::Adt(id, start, 1)) if open_option || Some(id) == opt_id && callee.is_some_and(|id| {
                    self.prog.sigs[id as usize].trait_of.as_deref() == Some("Iterator")
                        && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
                }) && self.prog.struct_item.get(id as usize).is_some_and(|&item| item >= self.prog.std_items_from) => {
                    self.adt_vars_of(start, 1).first().copied()
                }
                _ => None,
            };
            let opt_iter = self.prog.struct_index.get("OptIter").copied().filter(|&id| {
                self.prog.struct_item.get(id as usize).is_some_and(|&item| item >= self.prog.prelude_from)
            });
            if let (Some(item), Some(opt_iter)) = (open_item, opt_iter) {
                avs[0] = self.adt(opt_iter, vec![item]);
            } else if own {
                // (beside an `into_iter` of the type's own: IntoIterator's)
                if self.prog.std_path_beside_namesake("IntoIterator", "into_iter") {
                    self.named_trait = Some(("into_iter".to_string(), "IntoIterator".to_string()));
                }
                avs[0] = self.expr_kept(mcall(args[0].clone(), "into_iter", vec![]), false);
            } else if !is_ref
                && self.prog.struct_index.contains_key("__ArrayIntoIter")
                && let Some(Shape::Arr(element, len)) = self.shape[argument as usize]
            {
                // (an array by value, `.chain([7])`: its owning iterator over the argument's own element, so that
                //  `Item = Self::Item` gives the literal the chain's type, as the Option's above. A copy of the argument
                //  inferred again would leave the argument's own `7` an i32)
                avs[0] = self.array_into_iter_type(element, len);
            } else if !is_ref
                && let Some(Shape::Adt(id, start, 1)) = self.shape[argument as usize]
                && Some(id) == vec_id
                && let Some(&into_iter) = self.prog.struct_index.get("IntoIter")
            {
                // (and a Vec by value, `.chain(vec![7])`: its IntoIter over the argument's own element)
                let element = self.adt_vars_of(start, 1)[0];
                avs[0] = self.adt(into_iter, vec![element]);
            } else if seq || syntactic_array {
                let a = &args[0];
                let it = if is_mut { "iter_mut" } else { "iter" };
                let x = match (is_ref, a) {
                    (true, Expr::Ref(_, inner)) => mcall((**inner).clone(), it, vec![]),
                    (true, _) => mcall(a.clone(), it, vec![]),
                    _ => mcall(a.clone(), "into_iter", vec![]),
                };
                avs[0] = self.expr_kept(x, false);
            }
        }
        let mut dt = self.resolve(rv);
        // (through references, and a box of an object: `e.to_string()` of a `Box<dyn Error>`)
        while let Some(Ty::Ref(_, i) | Ty::Box(i @ Ty::Dyn(_))) = dt {
            dt = Some(*i);
        }
        if let Some(Ty::Dyn(tr)) = dt {
            let no_args = avs.is_empty();
            // (the trait's method, else one of `impl dyn Tr { .. }` / `impl X for dyn Tr`: `__dyn_Tr::m`. A generic
            // trait's by its name, its arguments written after it: `dyn FnLike<isize, isize>`)
            let obj = crate::types::dyn_autos(tr).0;
            // (an object that writes no type argument (`dyn Iterator<Item = u32>`) as before: by the whole text)
            // (and one that writes only bindings, `dyn Iterator<Item = &'a Path>`, by its trait's name where the whole
            // text names none: `next` of it the trait's, its Item the binding (cc's `objs.next()`))
            let (trn, written) = match obj.split_once('<').map(|(t, rest)| (t, rest.trim_end().strip_suffix('>').unwrap_or(rest))) {
                Some((t, w)) if !t.trim().contains(' ') && !t.trim().is_empty() && !crate::program::written_type_args(w).is_empty() => (t.trim(), Some(w)),
                Some((t, _)) if !t.trim().contains(' ') && !t.trim().is_empty() && !self.prog.traits.contains_key(obj) && self.prog.traits.contains_key(t.trim()) => (t.trim(), None),
                _ => (obj, None),
            };
            let own = self.prog.traits.get(trn).and_then(|ds| ds.iter().copied().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(n)));
            // (a supertrait's method takes the arguments the supertrait is written with: `trait Bar: Foo<u8>`)
            let sup = match own {
                Some(_) => None,
                None if !self.prog.trait_supers.contains_key(trn) => None,
                None => self.prog.dyn_methods(trn).into_iter().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(n)).and_then(|d| {
                    let dt = self.prog.sigs[d as usize].trait_of.as_deref()?;
                    // A supertrait can declare the method without taking
                    // type arguments. Its return type still constrains uses.
                    if self.prog.trait_parameters(dt).is_empty() {
                        return Some((d, String::new()));
                    }
                    let oargs = crate::program::written_type_args(written.unwrap_or(""));
                    let w = self.prog.super_written(trn, &oargs, dt.rsplit("::").next().unwrap_or(dt))?;
                    let (_, rest) = w.split_once('<')?;
                    Some((d, rest.trim_end().strip_suffix('>').unwrap_or(rest).to_string()))
                }),
            };
            let decl = own
                .or(sup.as_ref().map(|x| x.0))
                .or_else(|| self.prog.prim_method(Ty::Dyn(tr), n).filter(|&d| self.prog.sigs[d as usize].has_self))
                // (or a default method of a trait the object implements, `impl MyTrait for dyn Tr {}`)
                .or_else(|| {
                    self.prog.dyn_impl_traits(tr).into_iter().filter(|t2| self.prog.implements(Ty::Dyn(tr), t2)).find_map(|t2| {
                        self.prog.traits.get(t2)?.iter().copied().find(|&d| {
                            let s = &self.prog.sigs[d as usize];
                            s.has_body && s.has_self && self.prog.names[d as usize].rsplit("::").next() == Some(n)
                        })
                    })
                });
            if let Some(d) = decl {
                let sig = &self.prog.sigs[d as usize];
                // (an impl's parameters solved from the receiver's object: `impl<T> Get<T> for dyn O<T>` through `dyn
                // O<u8>`, T u8)
                let mut sol = vec![None; sig.generics.len()];
                if let (false, Some(&p0 @ Ty::Ref(m, _))) = (sol.is_empty(), sig.params.first()) {
                    self.prog.match_ty(p0, Ty::Ref(m, crate::types::intern(Ty::Dyn(tr))), &mut sol);
                }
                // (the trait's parameters from the object's arguments, its lifetimes and bindings left out: `dyn
                // FnLike<isize, isize>` gives A and R isize)
                let written = if own == Some(d) { written } else { sup.as_ref().filter(|x| x.0 == d).map(|x| x.1.as_str()) };
                if let (Some(w), Some(_)) = (written, sig.trait_of.as_deref()) {
                    let tys = crate::program::written_type_args(w);
                    for (i, a) in tys.into_iter().enumerate() {
                        if let (Some(x @ None), Ok(Expr::Cast(_, pt))) = (sol.get_mut(1 + i), crate::parse::parse_expr(&format!("0 as {a}"))) {
                            *x = self.parse_ty(&pt).filter(|&t| !self.prog.has_param(t));
                        }
                    }
                }
                // (a default's trait parameters from the one impl for the object: `impl<T> Get<T> for dyn Obj<T>`
                // through `dyn Obj<u8>`, T u8)
                if let (Some(trn), true) = (sig.trait_of.as_deref(), sol.iter().skip(1).any(|x| x.is_none())) {
                    let prog = self.prog;
                    let fits: Vec<Vec<Ty>> = prog
                        .impl_targs
                        .get(trn)
                        .into_iter()
                        .flatten()
                        .filter_map(|(ist, args, ng)| {
                            let mut isol = vec![None; *ng];
                            if !prog.match_ty(*ist, Ty::Dyn(tr), &mut isol) {
                                return None;
                            }
                            let a: Vec<Ty> = args.iter().map(|&a| prog.partial_subst(a, &isol)).collect();
                            a.iter().all(|&t| !prog.has_param(t)).then_some(a)
                        })
                        .collect();
                    if let [a] = fits.as_slice() {
                        for (i, &t) in a.iter().enumerate() {
                            if let Some(x @ None) = sol.get_mut(1 + i) {
                                *x = Some(t);
                            }
                        }
                    }
                }
                let (ps, ret) = (sig.params[1..].to_vec(), sig.ret);
                for (a, p) in avs.into_iter().zip(ps) {
                    let p = self.prog.partial_subst(p, &sol);
                    if !self.prog.has_param(p) {
                        let k = self.known(p);
                        self.unify_argument(a, k);
                    }
                }
                let ret = self.prog.partial_subst(ret, &sol);
                if !self.prog.has_param(ret) {
                    return self.known(ret);
                }
                // The method's own parameters come last. Leave those without a turbofish as inference variables
                // so a later use can constrain the result, as in `value.downcast().ok().map(|boxed| *boxed)`.
                let tys: Vec<&PTy> = tf.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect();
                let ng = sol.len();
                if tys.len() <= ng {
                    let mut pv: Vec<Option<u32>> = vec![None; ng];
                    for (i, t) in sol.into_iter().enumerate() {
                        pv[i] = t.map(|t| self.known(t));
                    }
                    for (k, t) in tys.into_iter().enumerate() {
                        let v = self.ty_var(t);
                        let i = (ng + k).wrapping_sub(tf.len());
                        if i < ng && pv[i].is_none() {
                            pv[i] = Some(v);
                        }
                    }
                    return self.known_g(ret, &mut pv);
                }
            } else if let Some(d) = self.boxed_dyn_method(r, tr, n) {
                // (none of the object's: a method of an impl for the Box itself, `impl MyTrait for Box<dyn O>` through
                // `val: &Box<dyn O>`)
                let sig = &self.prog.sigs[d as usize];
                let (ps, ret) = (sig.params[1..].to_vec(), sig.ret);
                for (a, p) in avs.into_iter().zip(ps) {
                    if !self.prog.has_param(p) {
                        let k = self.known(p);
                        self.unify_argument(a, k);
                    }
                }
                if !self.prog.has_param(ret) {
                    return self.known(ret);
                }
            }
            // (`to_string` of an object that is Display (`dyn Error`): std's blanket ToString, a String)
            if n == "to_string" && no_args {
                if let Some(&ss) = self.prog.struct_index.get("String") {
                    return self.known(Ty::Struct(ss));
                }
            }
            return self.var();
        }
        // (a type parameter's placeholder (zustc check of a generic fn nothing calls): the method its bound's trait
        // declares, its parameters' and result's types as the declaration writes them, the trait's parameters the
        // bound's arguments (`F: Get<&'z u32>` with `fn get(&self) -> A`: `&u32`), as for `dyn`. So an unsuffixed
        // literal that meets them takes their type (`let a = 1; *f.get() == a`))
        if let (None, Some(Ty::Struct(ps))) = (callee, dt) {
            if self.prog.is_placeholder(ps) {
                if let Some((d, sol)) = self.placeholder_decl(ps, n) {
                    let sig = &self.prog.sigs[d as usize];
                    let (ps, ret) = (sig.params[1..].to_vec(), sig.ret);
                    // (the method's own type parameters are variables, which its arguments decide: so is a result that
                    // names them (`fn deserialize_struct<V: Visitor<'de>>(self, .., v: V) -> Result<V::Value, Self::Error>`
                    // with `v` a `RangeVisitor<Idx>`: `(Idx, Idx)`, by the impl of Visitor for it))
                    let mut pv: Vec<Option<u32>> = sol.iter().map(|s| s.map(|t| self.known(t))).collect();
                    // (and the turbofish's: `i.collect::<Vec<String>>()`, whose B is the written Vec)
                    if let Some(written) = self.written_call_args(d, tf, true) {
                        for (i, v) in written {
                            match pv[i] {
                                Some(old) => self.unify(old, v),
                                None => pv[i] = Some(v),
                            }
                        }
                    }
                    for (a, p) in avs.into_iter().zip(ps) {
                        let p = self.prog.partial_subst(p, &sol);
                        let k = if self.prog.has_param(p) { self.known_g(p, &mut pv) } else { self.known(p) };
                        self.unify_argument(a, k);
                    }
                    // (a closure argument's parameters and result from the method's Fn bounds, as a call of an
                    // impl's method (apply_with): `i.map(|x| x + 1)` of `I: Iterator<Item = u8>`, whose `x` is the
                    // bound's u8, and so is the literal, not an i32)
                    self.unify_fn_bounds(&sig.generics, sig.self_ty, &mut pv);
                    let open = self.unify_assoc_bounds(&sig.generics, &mut pv);
                    let ret = self.prog.partial_subst(ret, &sol);
                    let result = self.known_g(ret, &mut pv);
                    self.keep_open_bindings(&sig.generics, &pv, open);
                    self.late_bounds(d, pv);
                    // (the collection's elements from the item, as at the other `collect`s: `i.collect::<Vec<_>>()`
                    // of `I: Iterator`, a `Vec<I::Item>`; std's `collect` only, not a method of that name of a trait
                    // of the program's, whose result need not hold the receiver's items)
                    if (n == "collect" || (n == "unzip" && self.prog.names[d as usize] == "Iterator::unzip"))
                        && self.prog.item_of[d as usize].is_none_or(|item| item >= self.prog.prelude_from)
                    {
                        self.s.queue_collect(rv, result, !tf.is_empty());
                    }
                    return result;
                }
            }
        }
        if callee.is_none() && n == "len" && avs.is_empty() && tf.is_empty()
            && matches!(self.resolve(rv), Some(Ty::Struct(sid)) if self.prog.exact_inclusive_range_elem(sid).is_some())
        {
            return self.known(Ty::Usize);
        }
        if callee.is_none() && n == "to_string" && avs.is_empty() {
            if let Some(&ss) = self.prog.struct_index.get("String") {
                return self.known(Ty::Struct(ss));
            }
        }
        if callee.is_none() && matches!(n, "join" | "concat") && avs.len() <= 1 {
            let mut t = self.resolve(rv);
            while let Some(Ty::Ref(_, i)) = t {
                t = Some(*i);
            }
            let elem = match t {
                Some(Ty::Array(e, _)) | Some(Ty::Slice(e)) => Some(*e),
                Some(Ty::Struct(s)) if self.prog.structs[s as usize].name.starts_with("Vec") => self.prog.structs[s as usize].args.first().copied(),
                _ => None,
            };
            if (elem.is_some() || t.is_none()) && let Some(result) = self.join_result(n, elem) {
                return result;
            }
        }
        if callee.is_none() && matches!(n, "cmp" | "partial_cmp") && avs.len() == 1 {
            if let Some(&os) = self.prog.struct_index.get("Ordering") {
                let o = self.known(Ty::Struct(os));
                return if n == "cmp" { o } else { self.option_of(o) };
            }
        }
        if callee.is_none() && sid.is_none() {
            let mut t = self.resolve(rv);
            while let Some(Ty::Ref(_, i)) = t {
                t = Some(*i);
            }
            let root = self.find(rv);
            let elem = match (t, self.shape[root as usize]) {
                (Some(Ty::Slice(e)) | Some(Ty::Array(e, _)), _) => Some(self.known(*e)),
                (_, Some(Shape::Slc(e)) | Some(Shape::Arr(e, _))) => Some(e),
                _ => None,
            };
            if let (Some(e), Some(&vb)) = (elem, self.prog.struct_index.get("Vec")) {
                if let Some(id) = self.prog.self_method(vb, n) {
                    if !matches!(n, "len" | "is_empty" | "iter" | "iter_mut" | "into_iter") {
                        let vv = self.adt(vb, vec![e]);
                        return self.apply_recv(Some(id), avs.clone(), vv);
                    }
                }
            }
            if t.is_none() && matches!(n, "swap" | "split_at" | "split_at_mut" | "truncate" | "rotate_left" | "rotate_right" | "split_off") {
                for &a in &avs {
                    let u = self.known(Ty::Usize);
                    self.unify(a, u);
                }
            }
        }
        if callee.is_none() && sid.is_none() {
            // (`3.double()` / `let x = 3; x.double()` with `impl Double for usize` only: the one integer type whose
            // impl has the method fixes the literal's type, as rustc's probe of `{integer}`)
            let root = self.find(rv);
            if self.shape[root as usize].is_none() && self.int_lit[root as usize] && !is_builtin_scalar_method(n) {
                let mut hit = None;
                // (or a default method of a trait the integer type implements: `3.hi()`)
                let dtraits: Vec<&String> = self
                    .prog
                    .traits
                    .iter()
                    .filter(|(_, ds)| ds.iter().any(|&d| self.prog.sigs[d as usize].has_body && self.prog.names[d as usize].rsplit("::").next() == Some(n)))
                    .map(|(tr, _)| tr)
                    .collect();
                for t in [Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::I128, Ty::Isize, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize] {
                    if self.prog.prim_method(t, n).is_some() || dtraits.iter().any(|tr| self.prog.implements(t, tr)) {
                        hit = if hit.is_none() { Some(t) } else { Some(Ty::Never) };
                    }
                }
                // (or a method of an impl for a reference to one, `impl Get for &isize`'s `(&6).get()` / `x.get()`: the
                // probe's step at `&{integer}`, before the value's when the receiver is that reference)
                if !self.prog.ref_impls.is_empty() {
                    let by_ref = self.int_ref_impl_hit(n);
                    let fr = self.find(r);
                    let ref_inner = match self.shape[fr as usize] {
                        Some(Shape::Ref(false, i)) => Some(i),
                        _ => None,
                    };
                    let ref_recv = ref_inner.is_some_and(|i| self.find(i) == root);
                    if by_ref.is_some() && (hit.is_none() || ref_recv) {
                        hit = by_ref;
                    }
                }
                if let Some(t) = hit.filter(|t| *t != Ty::Never) {
                    let k = self.known(t);
                    self.unify(rv, k);
                }
            } else if self.shape[root as usize].is_none() && self.float_lit[root as usize] && !is_builtin_scalar_method(n) && !self.prog.user_traits.is_empty() {
                // (`1.5.m()` with `impl M for f32` only: the one float type whose impl of a trait of the program's has
                // the method, or a default method of one it implements. With both, the literal is f64, as rustc's)
                let user = |tr: &str| self.prog.user_traits.contains(tr);
                let mut hit = None;
                for t in [Ty::F32, Ty::F64] {
                    let own = self.prog.prim_method(t, n).is_some_and(|id| self.prog.sigs[id as usize].impl_trait.as_deref().is_some_and(user))
                        || self.prog.prim_method(t, &format!("__ref_{n}")).is_some_and(|id| {
                            let sig = &self.prog.sigs[id as usize];
                            sig.impl_trait.as_deref().is_some_and(user) && matches!(sig.self_ty, Some(Ty::Ref(false, i)) if *i == t)
                        })
                        || self.prog.user_traits.iter().any(|tr| {
                            self.prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| self.prog.sigs[d as usize].has_body && self.prog.names[d as usize].rsplit("::").next() == Some(n)))
                                && self.prog.prim_impls.contains(&(t, tr.clone()))
                        });
                    if own {
                        hit = if hit.is_none() { Some(t) } else { Some(Ty::Never) };
                    }
                }
                if let Some(t) = hit.filter(|t| *t != Ty::Never) {
                    let k = self.known(t);
                    self.unify(rv, k);
                }
            }
            if let Some(t) = self.resolve(rv) {
                // (the reference around the slice, as rustc's autoderef reaches it: `&&mut [T]`'s is `&mut`)
                let mut mut_recv = false;
                if crate::program::Program::mut_self_inherent(t, n) {
                    let mut rr = self.find(r) as usize;
                    for _ in 0..8 {
                        let Some(Shape::Ref(m, i)) = self.shape[rr] else { break };
                        mut_recv = m;
                        rr = self.find(i) as usize;
                    }
                }
                // (a raw pointer's own method before a trait's of the name that a blanket impl gives every type:
                // `(*ptr).as_mut_ptr().write(value)` beside tokio's `impl<W: AsyncWrite + ?Sized> AsyncWriteExt for W`)
                let ptr_own = matches!(t, Ty::Ptr(..)) && raw_ptr_method(n);
                // (a value of a type parameter whose bound's trait has the method, bound_trait's above: that trait's
                // impl for the number, not another's of the name, `n.count_ones()` of bit-set's `B: BitBlock` with
                // B = u32, BitBlock's usize, not num-traits' PrimInt's u32)
                let bound_fn = || -> Option<u32> {
                    if !self.prog.num_trait_methods.contains(n) {
                        return None;
                    }
                    let mut g = self.gen_ty(recv, 0)?;
                    while let Ty::Ref(_, i) = g {
                        g = *i;
                    }
                    let Ty::Param(i) = g else { return None };
                    let gens = &self.prog.sigs.get(self.gen_root? as usize)?.generics;
                    let mut fns = gens.get(i as usize)?.1.iter().filter_map(|b| {
                        let tr = b.split('<').next().unwrap_or(b).trim();
                        if !self.prog.user_traits.contains(tr) { return None; }
                        self.prog.trait_fn_for(tr, n, t)
                    });
                    let f = fns.next()?;
                    fns.next().is_none().then_some(f)
                };
                if !prim_own && let Some(id) = bound_fn() {
                    return self.apply_recv_overloaded(id, avs, rv);
                }
                // (not the prelude's `impl Div<NonZero<usize>> for usize` of `n.div(8)`, where the program names a NonZero
                // type: std's `Div<usize>`, the operator, of a literal or a number, below)
                let nonzero_only = avs.len() == 1 && self.prog.nonzero_rhs_only(t, n) && {
                    let a = self.find(avs[0]) as usize;
                    self.int_lit[a] || self.resolve(avs[0]).is_some_and(|a| a.is_int())
                };
                if let Some(id) = self.prog.prim_method(t, n).filter(|&id| !prim_own && !ptr_own && !nonzero_only && !self.prog.std_inherent_first(t, n, || mut_recv, || Some(id))) {
                    // (of the impls of one trait for the number that the trait's arguments tell apart, `impl Scale<i32>
                    // for i32` beside `impl Scale<f32> for i32`: the one the arguments take, as of a struct's. The first
                    // gave `x.scale(0.5f32)` its `type Out = i64`, and the lowering then that impl, "expected `i32`")
                    let id = self.pick_by_trait_args(id, &avs, 1);
                    // (or the arguments that the bound of its type parameter writes, as of a struct's: `value.into_ptr()`
                    // of `V: IntoPtr<P>` at a `*mut Whole` with an impl of `IntoPtr<*mut Other>` before its own)
                    let picked = if self.gen_root.is_some() && prog.sigs[id as usize].impl_trait.is_some() { self.bound_targs_pick(recv, n, id) } else { None };
                    let id = picked.unwrap_or(id);
                    self.arguments_by_bound(recv, id, &avs);
                    return self.apply_recv_overloaded(id, avs, rv);
                }
                // (a method of an impl for the reference the receiver is, `impl Tr for &str`'s `"x".m()`: Self is the
                // reference, as the lowering calls `str::__ref_m`)
                if !prim_own && !self.prog.ref_impls.is_empty() {
                    if let Some(rt @ Ty::Ref(false, inner)) = self.resolve(r) {
                        if *inner == t && self.prog.ref_impls.iter().any(|(x, _)| *x == rt) {
                            if let Some(id) = self.prog.prim_method(t, &format!("__ref_{n}")).filter(|&id| self.prog.sigs[id as usize].impl_trait.is_some()) {
                                let id = self.pick_by_trait_args(id, &avs, 1);
                                return self.apply_recv(Some(id), avs, r);
                            }
                        }
                    }
                }
            }
            if self.resolve(rv).is_none() && !is_builtin_scalar_method(n) && !matches!(n, "min" | "max" | "len" | "is_empty") && !op_trait_method(n, avs.len()) {
                return self.var();
            }
            return self.scalar_method(n, tf, args, r, rv, avs);
        }
        if n == "extend" && avs.len() == 1 {
            if let Some(b) = sid {
                let bn = self.prog.structs[self.prog.base_of(b) as usize].name.clone();
                if matches!(bn.as_str(), "Vec" | "BinaryHeap") {
                    let root = self.find(rv);
                    let elem = match self.shape[root as usize] {
                        Some(Shape::Adt(_, st, l)) => self.adt_vars_of(st, l).first().copied(),
                        Some(Shape::Known(Ty::Struct(s))) => {
                            let a = self.prog.structs[s as usize].args.first().copied();
                            a.map(|t| self.known(t))
                        }
                        _ => None,
                    };
                    let known_elem = elem.is_some_and(|ev| self.resolve(ev).is_some());
                    if let (Some(ev), Some(at), false) = (elem, self.resolve(avs[0]), known_elem) {
                        if let Some(it) = self.extend_item(at) {
                            let borrowed = matches!(at, Ty::Ref(true, i) if self.prog.implements(*i, "Iterator"));
                            // An iterator yielding &T can extend either Vec<T> or
                            // Vec<&T> when T is Copy. Wait for the receiver type.
                            if !(borrowed && matches!(it, Ty::Ref(false, i) if self.prog.implements(*i, "Copy"))) {
                                let it = match it {
                                    // (a `&T` item extends a Vec<T> (T: Copy); a `&mut T` one only a Vec<&mut T>)
                                    Ty::Ref(false, i) if !borrowed && !matches!(i, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) => *i,
                                    t => t,
                                };
                                // (an item that is a literal's type still: the element's is what later uses say, `d.extend(
                                // iter::repeat(0).take(n))` of a `d` whose pointer is a `*mut u8` later, font-kit's freetype.rs)
                                let number = |t: Ty| t.is_int() || t.is_float();
                                let literal = match it {
                                    Ty::Ref(true, i) if number(*i) => self.literal_item(avs[0]).map(|v| self.with(Shape::Ref(true, v))),
                                    it if number(it) => self.literal_item(avs[0]),
                                    _ => None,
                                };
                                let k = literal.unwrap_or_else(|| self.known(it));
                                self.unify(ev, k);
                            }
                        }
                    }
                    // (the other way, the element known and the argument's items a literal's type still: `v.extend(0..3)`
                    // / `v.extend(iter::repeat(0).take(n))` on a `Vec<u8>` are u8s, as `I: IntoIterator<Item = T>` says)
                    if let (Some(ev), true) = (elem, known_elem) {
                        self.extend_literal_items(avs[0], ev);
                    }
                    if let Some(element) = elem
                        && let Some(item) = self.map_item(avs[0])
                    {
                        if known_elem {
                            self.extend_map_item(item, element);
                        } else {
                            self.extend_map_items.push((item, element));
                        }
                    }
                    return self.known(Ty::Unit);
                }
                // (a set's, a deque's or a map's element known, and the argument's items a literal's type still:
                // `s.extend([2, 3])` on a `HashSet<u64>` are u64s, and `m.extend(vec![(1, 2)])` on a `BTreeMap<u8, u16>`
                // `(u8, u16)`s, by `I: IntoIterator<Item = T>`. The call is then the method's, as any other)
                if matches!(bn.as_str(), "HashSet" | "BTreeSet" | "VecDeque" | "LinkedList" | "HashMap" | "BTreeMap")
                    && self.prog.struct_item.get(self.prog.base_of(b) as usize).is_some_and(|&i| i >= self.prog.prelude_from)
                {
                    let root = self.find(rv);
                    let args: Vec<u32> = match self.shape[root as usize] {
                        Some(Shape::Adt(_, st, l)) => self.adt_vars_of(st, l),
                        Some(Shape::Known(Ty::Struct(s))) => {
                            let a = self.prog.structs[s as usize].args.clone();
                            a.into_iter().map(|t| self.known(t)).collect()
                        }
                        _ => Vec::new(),
                    };
                    let elem = if bn.ends_with("Map") {
                        match (args.first().and_then(|&k| self.resolve(k)), args.get(1).and_then(|&v| self.resolve(v))) {
                            (Some(k), Some(v)) => self.prog.instantiate(self.prog.tuple_base(2), vec![k, v]).ok().map(|t| self.known(Ty::Struct(t))),
                            _ => None,
                        }
                    } else {
                        args.first().copied().filter(|&ev| self.resolve(ev).is_some())
                    };
                    if let Some(ev) = elem {
                        self.extend_literal_items(avs[0], ev);
                    }
                }
            }
        }
        if callee.is_none() {
            if let Some(b) = sid {
                let base = self.prog.base_of(b) as usize;
                let text = self.prog.structs[base].name.as_str();
                if text == "String"
                    || text == "__CowStr" && self.prog.struct_item.get(base).is_some_and(|&i| i >= self.prog.prelude_from)
                {
                    let n = zust_syntax::prelude::str_method_name(n);
                    // (splitn's and rsplitn's pattern is their second argument)
                    let k = matches!(n, "splitn" | "rsplitn") as usize;
                    let fn_pat = self.fn_pattern(args.get(k..).unwrap_or(&[]), avs.get(k..).unwrap_or(&[]));
                    let h = if n == "split" && !fn_pat {
                        self.str_split_helper(avs.first().copied()).to_string()
                    } else if n == "split_whitespace" {
                        "split_ws".to_string()
                    } else if fn_pat && self.prog.index.contains_key(&format!("__exr_str_{n}_fn")) {
                        format!("{n}_fn")
                    } else if self.chars_pattern(avs.get(k).copied()) && self.prog.index.contains_key(&format!("__exr_str_{n}_chars")) {
                        format!("{n}_chars")
                    } else {
                        n.to_string()
                    };
                    if let Some(&id) = self.prog.index.get(&format!("__exr_str_{h}")) {
                        // (`s.get(r)`: the range's bounds are usize, as str's SliceIndex impls are)
                        // (`s.get(range)`: Option<&str>, the range's bounds usize, as str's SliceIndex impls are; the helper takes the
                        // bounds the lowering computes)
                        if h == "get" && avs.len() == 1 {
                            if let Some(&a) = avs.first() {
                                if let Expr::Range(lo, hi, _) = &args[0] {
                                    for x in lo.iter().chain(hi.iter()) {
                                        let v = self.expr(x);
                                        let k = self.known(Ty::Usize);
                                        self.unify(v, k);
                                    }
                                } else {
                                    self.is_range_value(a);
                                }
                            }
                            let s = self.known(Ty::Str);
                            let rr = self.with(Shape::Ref(false, s));
                            return self.option_of(rr);
                        }
                        return self.apply_helper(id, tf, avs);
                    }
                    // (else a trait's method implemented for `str` (`impl Tr for str`, the prelude's `as_os_str` of
                    // an OsString, which is a String): through String's deref, as rustc's autoderef reaches it)
                    if let Some(id) = self.prog.prim_method(Ty::Str, n).filter(|&id| self.prog.sigs[id as usize].impl_trait.is_some()) {
                        let s = self.known(Ty::Str);
                        return self.apply_recv(Some(id), avs, s);
                    }
                }
            }
        }
        // (an inherent method of one name in impls for disjoint instances, `W<u8>::get` / `W<u16>::get`, `W<&T>::copied`
        // / `W<&mut T>::copied`: the receiver's, once its type tells them apart; until then nothing is learned from it)
        if let Some(id) = callee {
            let prog = self.prog;
            if let Some(cands) = prog.overloads.get(&prog.names[id as usize]) {
                let inherent = |c: &u32| prog.sigs[*c as usize].impl_trait.is_none() && prog.sigs[*c as usize].has_self;
                if cands.iter().all(inherent) {
                    let fits = |c: u32, t: Ty| {
                        let sig = &prog.sigs[c as usize];
                        let mut sol = vec![None; sig.generics.len()];
                        sig.self_ty.is_some_and(|st| prog.match_ty_exact(st, t, &mut sol))
                    };
                    if let Some(t) = self.resolve(rv) {
                        match cands.iter().copied().find(|&c| fits(c, t)) {
                            Some(c) => callee = Some(c),
                            None => return self.var(),
                        }
                    }
                }
            }
        }
        // The first Extend impl can constrain an unknown receiver to
        // Set<Set<T>> when both T and Set<T> are valid item patterns.
        // Let later uses determine the receiver before selecting the impl.
        if n == "extend" && avs.len() == 1 && tf.is_empty()
            && let Some(id) = callee
            && let sig = &prog.sigs[id as usize]
            && sig.impl_trait.as_deref() == Some("Extend") && !prog.user_traits.contains("Extend")
            && sig.ret == Ty::Unit && self.resolve(rv).is_none()
            && let Some(item) = self.resolve(avs[0]).and_then(|arg| self.extend_item(arg))
            && let Some(impls) = prog.impl_targs.get("Extend")
            && impls.iter().filter(|(owner, args, generics)| {
                Some(*owner) == sig.self_ty && matches!(args.as_slice(), [element]
                    if prog.match_ty_exact(*element, item, &mut vec![None; *generics]))
            }).nth(1).is_some()
        {
            return self.known(Ty::Unit);
        }
        let callee = callee.map(|id| self.pick_by_trait_args(id, &avs, 1));
        if let Some(id) = callee {
            self.arguments_by_bound(recv, id, &avs);
        }
        if tf.is_empty() && let Some(id) = callee && self.result_overloads_of(id).is_some() {
            return self.apply_recv_overloaded(id, avs, rv);
        }
        let callee = callee.map(|id| self.pick_cmp_rhs_impl(id, n, &avs));
        // For a parameter with a written trait bound, its method stays
        // selected even when the concrete type has an inherent namesake.
        // Inference and lowering must agree on the return type.
        let callee = if self.named_trait.is_none() && prog.bound_inherent_methods.contains(n)
            && let Some(id) = callee
            && prog.sigs[id as usize].impl_trait.is_none() && prog.sigs[id as usize].trait_of.is_none()
            && let actual = self.resolve(rv)
            && let Some(index) = self.bound_receiver(recv, actual, n)
            && let Some((_, bounds)) = self.gen_root.and_then(|root| prog.sigs[root as usize].generics.get(index))
            && let Some(concrete) = actual.map(Self::strip_refs_ty)
        {
            // (a bound's trait, or a supertrait of one that declares the method)
            let mut traits: Vec<&str> = bounds.iter().filter_map(|bound| Some(bound.split('<').next()?.trim())).collect();
            let mut k = 0;
            while let Some(&tr) = traits.get(k) {
                for sup in prog.trait_supers.get(tr).into_iter().flatten() {
                    let sup = sup.split('<').next().unwrap_or(sup).trim();
                    if !traits.contains(&sup) { traits.push(sup); }
                }
                k += 1;
            }
            let mut candidates = traits.iter().filter_map(|&tr| {
                if !prog.user_traits.contains(tr) { return None; }
                // (or the trait's default method, where the impl leaves it out: `trait Size { fn len(&self) -> u8 {
                // .. } }` with `impl<T> Size for Vec<T> {}`, whose `c.len()` of a `c: &C`, `C: Size`, is Size's, not
                // Vec's own, as the code generator's trait_default)
                prog.trait_fn_for(tr, n, concrete).or_else(|| {
                    let d = prog.traits.get(tr)?.iter().copied().find(|&d| {
                        prog.sigs[d as usize].has_body && prog.sigs[d as usize].has_self && prog.names[d as usize].rsplit("::").next() == Some(n)
                    })?;
                    prog.implements(concrete, tr).then_some(d)
                })
            });
            match (candidates.next(), candidates.next()) {
                (Some(method), None) => Some(method),
                _ => callee,
            }
        } else { callee };
        self.turbofish = if tf.is_empty() { None } else { Some(tf as *const Vec<GArg>) };
        if self.gen_root.is_some() && !avs.is_empty() && let Some(id) = callee
            && prog.sigs[id as usize].trait_of.is_some() && avs.iter().any(|&v| !self.known_in_full(v, 0))
        {
            self.hint_receiver_bound(recv, id, &avs);
        }
        if let Some(id) = callee && let Expr::Call(factory, _) = crate::program::strip_parens(recv)
            && let Expr::Path(None, path) = factory.as_ref()
            && prog.opaque_return_bounds.contains_key(&id)
            && ident(path).is_none_or(|name| self.lookup(name).is_none())
            && let Some(fid) = self.fn_by(path)
        {
            self.hint_factory_receiver(factory, fid, id);
        }
        let r = self.apply_recv(callee, avs, rv);
        self.turbofish = None;
        // An Iterator override still collects Self::Item. Bind it before
        // a later coercion (for example passing &String to &str) can
        // change the inferred element type of collect::<Vec<_>>().
        // An unzip into (X, Y) gives each collection the corresponding
        // half of the item, as collect::<(X, Y)>() does.
        if (n == "collect" || (n == "unzip" && callee.is_some_and(|id| self.prog.names[id as usize] == "Iterator::unzip")))
            && callee.is_none_or(|id| self.prog.item_of[id as usize].is_none_or(|item| item >= self.prog.prelude_from)
                || self.prog.sigs[id as usize].impl_trait.as_deref() == Some("Iterator") && !self.prog.user_traits.contains("Iterator"))
        {
            self.s.queue_collect(rv, r, !tf.is_empty());
        }
        // (`it.partition(f)`: the prelude's `(Vec<__VecElem>, Vec<__VecElem>)`, whose element the item gives as std's
        // Extend impls do, at the `let` of the call or at the end (Solver::partition_into))
        let prog = self.prog;
        if n == "partition" && args.len() == 1
            && callee.is_some_and(|id| prog.names[id as usize] == "Iterator::partition"
                && prog.item_of[id as usize].is_some_and(|item| item >= prog.prelude_from))
            && let Some(&vb) = prog.struct_index.get("Vec")
        {
            let element = self.var();
            let v = self.adt(vb, vec![element]);
            let tb = prog.tuple_base(2);
            let pair = self.adt(tb, vec![v, v]);
            self.unify(r, pair);
            self.s.partitions.push((rv, element));
        }
        r
    }

    /// a Range / RangeFrom / RangeTo value (`b.get(r)` with `r: Range<usize>`, #304), read as a written range
    fn is_range_value(&mut self, v: u32) -> bool {
        let r = self.is_range_value_in(v);
        if r {
            RANGE_VALUES.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        r
    }

    fn is_range_value_in(&mut self, v: u32) -> bool {
        let root = self.find(v);
        let sid = match self.shape[root as usize] {
            Some(Shape::Known(Ty::Struct(sid))) => sid,
            Some(Shape::Adt(b, _, _)) => b,
            _ => return false,
        };
        let b = self.prog.base_of(sid) as usize;
        if !(self.prog.struct_item.get(b).is_some_and(|&i| i >= self.prog.prelude_from)
            && matches!(crate::prelude::unrenamed(&self.prog.structs[b].name), "Range" | "RangeFrom" | "RangeTo" | "RangeInclusive" | "RangeToInclusive" | "RangeFull"))
        {
            return false;
        }
        // (its bounds index the sequence: `let r = 0..2; v.get(r)` is a Range<usize>)
        if let Some(Shape::Adt(_, st, l)) = self.shape[root as usize] {
            for x in self.adt_vars_of(st, l) {
                let k = self.known(Ty::Usize);
                self.unify(x, k);
            }
        }
        true
    }

    fn join_result(&mut self, method: &str, elem: Option<Ty>) -> Option<u32> {
        // (the concat of slices, and the join of slices by a separator, `[&[1u8][..], &[2]].join(&0)`: a Vec of their
        // element, as the code generator's helpers give)
        if matches!(method, "concat" | "join")
            && let Some(Ty::Ref(false, Ty::Slice(inner))) = elem
            && let Some(&vec) = self.prog.struct_index.get("Vec")
        {
            let inner = self.known(**inner);
            return Some(self.adt(vec, vec![inner]));
        }
        // (and the concat of arrays, `Vec<[u8; 2]>`'s)
        if method == "concat" && let Some(Ty::Array(inner, _)) = elem && let Some(&vec) = self.prog.struct_index.get("Vec") {
            let inner = self.known(*inner);
            return Some(self.adt(vec, vec![inner]));
        }
        if let Some(element @ Ty::Struct(sid)) = elem && let Some(&vec) = self.prog.struct_index.get("Vec") {
            let base = self.prog.base_of(sid);
            // (and of Vecs, the element's type: `vv.join(&0u8).as_slice()`)
            if matches!(method, "concat" | "join") && base == vec {
                return Some(self.known(element));
            }
            if method == "join" && self.prog.struct_index.get("Cow") == Some(&base)
                && let Some(&element) = self.prog.structs[sid as usize].args.first()
            {
                let element = self.known(element);
                return Some(self.adt(vec, vec![element]));
            }
        }
        self.prog.struct_index.get("String").copied().map(|sid| self.known(Ty::Struct(sid)))
    }

    /// 配列 / スライスの受け手の組み込みメソッド
    fn seq_method(&mut self, r: u32, el: u32, n: &str, tf: &Vec<GArg>, args: &[Expr]) -> u32 {
        let mut avs = vec![];
        for a in args {
            avs.push(self.expr(a));
        }
        let written_chunk_length = || match tf.as_slice() {
            [GArg::Const(expr)] => crate::ast_types::const_arg_syn(expr).ok(),
            [GArg::Ty(PTy::Path(None, path))] => crate::ast_types::const_arg_syn(&Expr::Path(None, path.clone())).ok(),
            _ => None,
        }.and_then(|len| self.prog.resolve_env_edition(&len, self.env, self.edition).ok());
        match n {
            "len" => self.known(Ty::Usize),
            // (`[T]::contains(&T)`: the elements are the argument's referent, `[8, 10, 12].contains(&depth)` of a
            // `depth: u8` (avif-serialize), whose literals are u8s)
            "contains" if avs.len() == 1 => {
                let root = self.find(avs[0]);
                if let Some(Shape::Ref(false, inner)) = self.shape[root as usize] {
                    self.unify(inner, el);
                }
                self.known(Ty::Bool)
            }
            "is_empty" | "contains" => self.known(Ty::Bool),
            "first_chunk" | "last_chunk" | "first_chunk_mut" | "last_chunk_mut" | "split_first_chunk" | "split_last_chunk" | "as_chunks" | "as_chunks_mut" | "as_rchunks" | "as_rchunks_mut" if avs.is_empty() => {
                let array = if tf.is_empty() {
                    let length = self.var();
                    self.array_with_len_var(el, crate::types::CONST_LEN_BASE, length)
                } else {
                    let Some(Ty::Array(Ty::Unit, length)) = written_chunk_length() else { return self.var() };
                    self.with(Shape::Arr(el, length))
                };
                // (the length a later use gives, as of `u64::from_ne_bytes(*chunk)` (twox-hash's
                // `remaining.split_first_chunk()`))
                if matches!(n, "first_chunk" | "last_chunk" | "first_chunk_mut" | "last_chunk_mut") {
                    let chunk = self.with(Shape::Ref(n.ends_with("_mut"), array));
                    return self.option_of(chunk);
                }
                if let Some(first) = n.strip_prefix("split_").map(|m| m == "first_chunk") {
                    let chunk = self.with(Shape::Ref(false, array));
                    let rest = self.with(Shape::Slc(el));
                    let rest = self.with(Shape::Ref(false, rest));
                    let tuple = self.prog.tuple_base(2);
                    let pair = self.adt(tuple, if first { vec![chunk, rest] } else { vec![rest, chunk] });
                    return self.option_of(pair);
                }
                let mutable = n.ends_with("_mut");
                let chunks = self.with(Shape::Slc(array));
                let remainder = self.with(Shape::Slc(el));
                let chunks = self.with(Shape::Ref(mutable, chunks));
                let remainder = self.with(Shape::Ref(mutable, remainder));
                let tuple = self.prog.tuple_base(2);
                let fields = if n.starts_with("as_rchunks") { vec![remainder, chunks] } else { vec![chunks, remainder] };
                self.adt(tuple, fields)
            }
            "align_to" | "align_to_mut" if avs.is_empty() => {
                let target = match tf.as_slice() {
                    [GArg::Ty(ty)] => self.ty_var(ty),
                    _ => self.var(),
                };
                let mutable = n == "align_to_mut";
                let original_slice = self.with(Shape::Slc(el));
                let target_slice = self.with(Shape::Slc(target));
                let original = self.with(Shape::Ref(mutable, original_slice));
                let middle = self.with(Shape::Ref(mutable, target_slice));
                let tuple = self.prog.tuple_base(3);
                self.adt(tuple, vec![original, middle, original])
            }
            "partition_point" => match self.prog.index.get("__exr_slice_partition_point").copied() {
                Some(id) => self.apply_seq_helper(id, el, avs),
                None => self.known(Ty::Usize),
            },
            "binary_search" | "binary_search_by" | "binary_search_by_key" => {
                let suffix = &n["binary_search".len()..];
                let id = self.prog.index.get(&format!("__exr_slice_bsearch{suffix}")).copied();
                match id {
                    Some(id) => self.apply_seq_helper(id, el, avs),
                    None => self.var(),
                }
            }
            "each_ref" | "each_mut" if avs.is_empty() && tf.is_empty() => {
                let array = self.deref_expr(r);
                let root = self.find(array);
                let length = match self.shape[root as usize] {
                    Some(Shape::Arr(_, length) | Shape::Known(Ty::Array(_, length))) => length,
                    _ => return self.var(),
                };
                let element = self.with(Shape::Ref(n == "each_mut", el));
                if let Some(length_var) = self.len_vars.get(&root).copied() {
                    self.array_with_len_var(element, length, length_var)
                } else {
                    self.with(Shape::Arr(element, length))
                }
            }
            // (an array's `map`, the prelude's `__exr_array_map(a, f)`: `[U; N]` of the closure's U)
            "map" if avs.len() == 1 && self.prog.index.contains_key("__exr_array_map") && {
                let array = self.deref_expr(r);
                let root = self.find(array);
                matches!(self.shape[root as usize], Some(Shape::Arr(..)) | Some(Shape::Known(Ty::Array(..))))
            } => {
                let id = self.prog.index["__exr_array_map"];
                let array = self.deref_expr(r);
                self.apply_recv(Some(id), avs, array)
            }
            // (the prelude's `__exr_slice_<n>(s, ..)`, its T the element: `Option<(&T, &[T])>`, `SliceSplitN<T, F>`)
            "as_ptr_range" | "as_mut_ptr_range" | "split_first" | "split_first_mut" | "split_last" | "split_last_mut" | "split_at_checked" | "split_at_mut_checked" | "split_at_unchecked" | "split_at_mut_unchecked" | "split" | "rsplit" | "split_inclusive" | "split_mut" | "splitn" | "rsplitn" | "strip_prefix" | "strip_suffix" | "windows" | "chunks" | "chunks_exact" | "chunks_mut" | "chunks_exact_mut" | "rchunks" | "rchunks_exact" | "rchunks_mut" | "rchunks_exact_mut" | "utf8_chunks" | "escape_ascii" | "trim_ascii" | "trim_ascii_start" | "trim_ascii_end"
                if self.prog.index.contains_key(&format!("__exr_slice_{n}")) =>
            {
                let id = self.prog.index[&format!("__exr_slice_{n}")];
                self.apply_seq_helper(id, el, avs)
            }
            // (a slice's to_owned is its to_vec; an array's, a clone of it, is left to the use)
            "to_owned" if self.prog.struct_index.contains_key("Vec") && {
                let d = self.deref_expr(r);
                let root = self.find(d);
                matches!(self.shape[root as usize], Some(Shape::Slc(_)))
            } => {
                let vb = self.prog.struct_index["Vec"];
                self.adt(vb, vec![el])
            }
            "to_vec" if self.prog.struct_index.contains_key("Vec") => {
                let vb = self.prog.struct_index["Vec"];
                self.adt(vb, vec![el])
            }
            "copy_from_slice" | "clone_from_slice" if avs.len() == 1 => {
                if let Some(ae) = self.elem_of(avs[0]) {
                    self.unify(ae, el);
                }
                self.known(Ty::Unit)
            }
            // (a `Box<[T]>`'s, into a `Box<[T; N]>`: `Result<Box<[T; N]>, Box<[T]>>`, its T the uses' (miniz_oxide's
            // `vec![0; N].into_boxed_slice().try_into().unwrap()` as a `Box<[u8; N]>` field))
            "try_into" if self.prog.struct_index.contains_key("Result") && {
                let root = self.find(r);
                matches!(self.shape[root as usize], Some(Shape::Bx(_)) | Some(Shape::Known(Ty::Box(Ty::Slice(_)))))
            } => {
                let rb = self.prog.struct_index["Result"];
                let t = self.var();
                self.box_try_into.push((t, el));
                let sl = self.with(Shape::Slc(el));
                let bx = self.with(Shape::Bx(sl));
                self.adt(rb, vec![t, bx])
            }
            "try_into" if self.prog.struct_index.contains_key("TryFromSliceError") => {
                let rb = self.prog.struct_index["Result"];
                let eb = self.prog.struct_index["TryFromSliceError"];
                let t = self.var();
                self.box_try_into.push((t, el));
                let e = self.known(Ty::Struct(eb));
                self.adt(rb, vec![t, e])
            }
            "get" | "get_mut" | "get_unchecked" | "get_unchecked_mut" | "first" | "last" | "first_mut" | "last_mut" => {
                let target = if matches!(args.first(), Some(Expr::Range(..))) || avs.first().is_some_and(|&a| self.is_range_value(a)) {
                    self.with(Shape::Slc(el))
                } else {
                    for a in avs {
                        let k = self.known(Ty::Usize);
                        self.unify(a, k);
                    }
                    el
                };
                let reference = self.with(Shape::Ref(n.ends_with("_mut"), target));
                if matches!(n, "get_unchecked" | "get_unchecked_mut") { reference } else { self.option_of(reference) }
            }
            "swap" | "truncate" | "rotate_left" | "rotate_right" => {
                for a in avs {
                    let k = self.known(Ty::Usize);
                    self.unify(a, k);
                }
                self.known(Ty::Unit)
            }
            "split_at" | "split_at_mut" => {
                for a in avs {
                    let k = self.known(Ty::Usize);
                    self.unify(a, k);
                }
                // (the two halves, `(&[T], &[T])` / `(&mut [T], &mut [T])`: a closure returning them types its own
                // return, `Ref::map_split(r, |s| s.split_at(1))`)
                let m = n == "split_at_mut";
                let halves: Vec<u32> = (0..2)
                    .map(|_| {
                        let sl = self.with(Shape::Slc(el));
                        self.with(Shape::Ref(m, sl))
                    })
                    .collect();
                let base = self.prog.tuple_base(2);
                self.adt(base, halves)
            }
            // (a slice reference's, `<&[T] as IntoIterator>::into_iter`: its `iter`, `iter_mut` of a `&mut [T]`, as of a
            // fn's tail for its `impl Iterator<Item = &T>` result; and of a reference to an array)
            "into_iter" if avs.is_empty() && let Some(m) = self.sequence_reference(r) => {
                match self.prog.struct_index.get(if m { "IterMut" } else { "Iter" }) {
                    Some(&b) => self.adt(b, vec![el]),
                    None => self.var(),
                }
            }
            "iter" | "iter_mut" => {
                let name = if n == "iter" { "Iter" } else { "IterMut" };
                match self.prog.struct_index.get(name) {
                    Some(&b) => self.adt(b, vec![el]),
                    None => self.var(),
                }
            }
            // The pointer's expected pointee can constrain the receiver's element, even for `[]`.
            "as_ptr" | "as_mut_ptr" => self.with(Shape::Ptr(n == "as_mut_ptr", el)),
            "join" | "concat" if avs.len() <= 1 && self.prog.index.contains_key("__exr_join_str") => {
                let root = self.find(el);
                if n == "concat" && matches!(self.shape[root as usize], Some(Shape::Adt(base, ..)) if self.is_vec(base)) {
                    return el;
                }
                self.resolve(el).and_then(|element| self.join_result(n, Some(element))).unwrap_or_else(|| self.var())
            }
            "as_slice" | "as_mut_slice" => {
                let sl = self.with(Shape::Slc(el));
                self.with(Shape::Ref(n == "as_mut_slice", sl))
            }
            // (an array's or a slice's as_ref / as_mut: its one AsRef / AsMut is `AsRef<[T]>` / `AsMut<[T]>` (bindgen's
            // `self.storage.as_ref()[i]` of a `[u8; N]`); a Vec's have two, left to the use)
            "as_ref" | "as_mut" if args.is_empty() && {
                let mut t = self.resolve(r);
                while let Some(Ty::Ref(_, i)) = t {
                    t = Some(*i);
                }
                matches!(t, Some(Ty::Array(..) | Ty::Slice(_)))
            } => {
                let sl = self.with(Shape::Slc(el));
                self.with(Shape::Ref(n == "as_mut", sl))
            }
            // (a trait's method the program implements for the array or slice type, `[1u8, 2, 3].hash()` of
            // simd-adler32's `impl Adler32Hash for [u8; 3]`: its signature)
            _ => {
                let d = self.deref_expr(r);
                let Some(ty) = self.resolve(d) else {
                    // (a method of the program's one impl for the slices of every element type, `impl<T> Tr for [T]`, of
                    // a receiver whose element is not known yet: its signature, so that a later use decides the element
                    // (twox-hash's `words.bp_as_chunks_mut()` of the `&mut [[u8; N]]` an earlier call gave, N what the
                    // uses of the result give))
                    if let Some(id) = self.generic_slice_method(n) {
                        let receiver = self.with(Shape::Slc(el));
                        self.turbofish = (!tf.is_empty()).then_some(tf as *const Vec<GArg>);
                        return self.apply_recv(Some(id), avs, receiver);
                    }
                    return self.var();
                };
                // Keep the key and receiver together when choosing Index. A
                // range passed to the built-in impl returns a borrowed slice.
                if self.named_trait.is_none() && tf.is_empty() && matches!(n, "index" | "index_mut")
                    && matches!(ty, Ty::Array(..) | Ty::Slice(_)) && let [key] = avs.as_slice()
                {
                    let mutable = n == "index_mut";
                    let actual = self.resolve(*key);
                    if let Some((_, _, output)) = actual.and_then(|key| self.prog.index_method(ty, key, n)) {
                        return self.known(Ty::Ref(mutable, intern(output)));
                    }
                    let builtin = self.prog.prim_self_method(ty, n).is_none_or(|id| {
                        matches!(self.prog.sigs[id as usize].impl_trait.as_deref(), Some("Index" | "IndexMut"))
                    });
                    if builtin {
                        if self.is_range_value(*key) {
                            let slice = self.with(Shape::Slc(el));
                            return self.with(Shape::Ref(mutable, slice));
                        }
                        let root = self.find(*key) as usize;
                        if actual == Some(Ty::Usize) || self.shape[root].is_none() && self.int_lit[root] {
                            let index_type = self.known(Ty::Usize);
                            self.unify(*key, index_type);
                            return self.with(Shape::Ref(mutable, el));
                        }
                    }
                }
                // (a method of an impl for the reference to the slice, `impl Tr for &[u8]`'s `data.m()` with `data:
                // &[u8]`: Self is the reference, as the lowering's `__slice::__ref_m`)
                let outer = self.resolve(r);
                let reference = || {
                    let mut t = outer?;
                    while let Ty::Ref(_, inner) = t {
                        if *inner == ty {
                            break;
                        }
                        t = *inner;
                    }
                    matches!(t, Ty::Ref(_, inner) if *inner == ty).then_some(t)
                };
                let ref_self = || {
                    let t = reference()?;
                    // (or a default method of its trait: `data.m()` with `trait Tr { fn m(self) {..} }`)
                    let id = self.prog.prim_self_method(t, n).filter(|&id| self.prog.sigs[id as usize].impl_trait.is_some() && self.prog.sigs[id as usize].params.first() == Some(&t));
                    let visible = |d: &u32| !self.prog.sigs[*d as usize].trait_of.as_deref().is_some_and(|tr| self.prog.ref_trait_hidden(tr));
                    id.or_else(|| self.prog.ref_self_default(t, n, None, |_| true).ok().flatten().filter(visible)).map(|id| (id, t))
                };
                // (before the slice's own: rustc's probe takes the method by value at the reference's step, where one
                // of `impl Read for &[u8]` would take `&mut &[u8]`)
                let (id, receiver) = if let Some((id, t)) = ref_self() {
                    (id, self.known(t))
                } else if let Some(id) = self.prog.prim_self_method(ty, n) {
                    (id, d)
                } else if let Some((id, t)) = reference().and_then(|t| {
                    // (one of them that takes self by reference, `impl Read for &[u8]`'s `data.read(&mut buf)`: the
                    // autoref of the reference)
                    let by_ref = |id: &u32| {
                        let sig = &self.prog.sigs[*id as usize];
                        sig.impl_trait.is_some() && matches!(sig.params.first(), Some(Ty::Ref(_, x)) if **x == t)
                    };
                    self.prog.prim_self_method(t, n).filter(by_ref).map(|id| (id, t))
                }) {
                    (id, self.known(t))
                } else if let Ty::Array(element, _) = ty {
                    // The method lookup can unsize an array to the slice that implements the trait.
                    let slice = Ty::Slice(element);
                    if Program::std_inherent(slice, n) {
                        return self.var();
                    }
                    let Some(id) = self.prog.prim_self_method(slice, n) else { return self.var() };
                    (id, self.with(Shape::Slc(el)))
                } else {
                    return self.var();
                };
                let prog = self.prog;
                let id = if matches!(ty, Ty::Array(..)) && !avs.is_empty() {
                    self.resolve(receiver).and_then(|receiver| {
                        prog.array_callable_overload(id, receiver, avs.len(), |index, arity| {
                            let (inputs, _) = self.callable(avs[index], arity)?;
                            (inputs.len() == arity).then(|| inputs.into_iter().map(|input| {
                                self.known_in_full(input, 0).then(|| self.resolve(input)).flatten()
                            }).collect())
                        })
                    }).unwrap_or(id)
                } else {
                    id
                };
                // (of the impls of one trait for the slice or array that the trait's arguments tell apart, `impl
                // Scale<i32> for [u8]` beside `impl Scale<f32> for [u8]`: the one the arguments take, as of a number's)
                let id = self.pick_by_trait_args(id, &avs, 1);
                // (impls of a trait of the program's for slices of two number types the literal element may yet be,
                // `[1, 2].m()` with `impl M for [u8]` and `impl M for [u16]`: not the first's, which would make the
                // literal a u8. rustc's probe leaves `{integer}` open: a later `let _c: u16 = a[0];` takes the
                // `[u16]` impl, else no impl is for the `[i32]` (E0277))
                let receiver = if self.seq_literal_impls_open(id, el, receiver) { self.var() } else { receiver };
                // (of a trait's blanket impls for other arguments, `impl<W: Write> WriteEndian<u16> for W` beside
                // `WriteEndian<[u16]>`, the one the arguments take, as of a struct's: lebe's `out.write_as_little_endian(&x)`
                // of an `out: &mut [u8]`)
                let picked = self.pick_by_trait_args(id, &avs, 1);
                // (one the arguments do not tell yet, `out.write_as_little_endian(&bits)` of a `bits` that a later use
                // types: not the first impl's, which would make it a u8, but the result they share, the arguments
                // left to their own expressions)
                if picked == id && tf.is_empty() && let Some(ret) = self.open_trait_arg_overloads(id, &avs) {
                    return self.known(ret);
                }
                self.turbofish = (!tf.is_empty()).then_some(tf as *const Vec<GArg>);
                self.apply_recv(Some(picked), avs, receiver)
            }
        }
    }

    /// The method n of the program's impl for `[T]` of a type parameter T, where that impl is the one of the name and
    /// the slice has no method n of its own: the method of any slice receiver, whatever its element turns out to be
    #[cold]
    #[inline(never)]
    fn generic_slice_method(&self, n: &str) -> Option<u32> {
        if Program::std_inherent(Ty::Slice(&Ty::Unit), n) {
            return None;
        }
        let key = format!("__slice::{n}");
        let &id = self.prog.index.get(&key)?;
        if self.prog.overloads.get(&key).is_some_and(|ids| ids.len() > 1) {
            return None;
        }
        let sig = &self.prog.sigs[id as usize];
        let own = self.prog.item_of[id as usize].is_some_and(|item| item < self.prog.prelude_from);
        (own && sig.has_self && matches!(sig.self_ty, Some(Ty::Slice(Ty::Param(_))))).then_some(id)
    }

    /// Whether the receiver rv of a sequence method id is a slice or array of number literals not settled yet that two
    /// or more of id's overloads (the program's impls of a trait for instances of slices or arrays) may take
    #[inline]
    fn seq_literal_impls_open(&mut self, id: u32, el: u32, rv: u32) -> bool {
        let er = self.find(el) as usize;
        if self.shape[er].is_some() || !(self.int_lit[er] || self.float_lit[er]) {
            return false;
        }
        let p = self.prog;
        let name = p.names[id as usize].as_str();
        match p.overloads.get(crate::program::overload_key(name)) {
            Some(group) if group.len() > 1 => self.user_impls_open(group, rv),
            _ => false,
        }
    }

    /// Whether a str method's pattern is a function of a char (the prelude's `__exr_str_<m>_fn`): a closure, or a value
    /// whose type is callable with one argument (a closure in a variable, a fn, a generic fn's `P: FnMut(char) -> bool`)
    fn fn_pattern(&mut self, args: &[Expr], avs: &[u32]) -> bool {
        if matches!(args.first(), Some(Expr::Closure(..))) {
            return true;
        }
        let Some(&a) = avs.first() else { return false };
        if self.callable(a, 1).is_some() {
            return true;
        }
        // (a type parameter with an `FnMut(char) -> bool` bound: the generic fn's own body)
        let Some(Ty::Param(g)) = self.resolve(a) else { return false };
        self.gen_root.and_then(|f| self.prog.sigs[f as usize].generics.get(g as usize)).is_some_and(|(_, bs)| {
            bs.iter().any(|b| {
                let b = b.trim_start();
                b.starts_with("FnMut(") || b.starts_with("Fn(") || b.starts_with("FnOnce(")
            })
        })
    }

    /// Whether a str method's pattern is a set of chars (`&[char]`, `[char; N]`, `&[char; N]`): the prelude's `_chars`
    /// helpers
    fn chars_pattern(&mut self, pat: Option<u32>) -> bool {
        pat.and_then(|p| self.resolve(p)).is_some_and(crate::program::is_split_chars_pattern)
    }

    fn str_split_helper(&mut self, pat: Option<u32>) -> &'static str {
        let Some(pat) = pat else { return "split" };
        if let Some(t) = self.resolve(pat) {
            return if crate::program::is_split_chars_pattern(t) {
                "split_chars"
            } else if t == Ty::Char {
                "split"
            } else {
                "split_str"
            };
        }
        let root = self.find(pat);
        let elem = match self.shape[root as usize] {
            Some(Shape::Arr(e, _)) => Some(e),
            Some(Shape::Ref(false, inner)) => {
                let root = self.find(inner);
                match self.shape[root as usize] {
                    Some(Shape::Arr(e, _) | Shape::Slc(e)) => Some(e),
                    _ => None,
                }
            }
            _ => None,
        };
        // `s.split([])` infers the array element even when there is no literal to supply it.
        if let Some(e) = elem {
            let c = self.known(Ty::Char);
            self.unify(e, c);
            return "split_chars";
        }
        "split_str"
    }

    /// Whether r is a reference to a type that is Ord by an impl and has no other method n: a struct, an enum, a tuple,
    /// a std collection, a slice or an array. Not one to a number, whose own method the calls of a float are
    fn ref_is_ord(&mut self, r: u32, n: &str) -> bool {
        let root = self.find(r);
        match self.shape[root as usize] {
            Some(Shape::Ref(..) | Shape::Known(Ty::Ref(..))) => {}
            _ => return false,
        }
        if let Some(t) = self.resolve(r) {
            return self.prog.ref_max_is_ord(t, n);
        }
        // (an argument of the type is open: `&Some(1)`)
        let mut inner = root;
        while let Some(Shape::Ref(_, i) | Shape::Bx(i)) = self.shape[inner as usize] { inner = self.find(i); }
        match self.shape[inner as usize] {
            Some(Shape::Adt(base, ..)) => {
                self.prog.self_method(base, n).is_none_or(|id| !self.prog.is_user_fn(id))
                    && (self.prog.is_tuple(base) || self.prog.derived.get(&base).is_some_and(|d| d.iter().any(|t| t == "Ord"))
                        || self.prog.impls.contains(&(base, "Ord".to_string())))
            }
            _ => false,
        }
    }

    /// 整数 / &str / 生ポインタの組み込みメソッドの型
    /// Whether the program (not the prelude) has an impl of TryFrom
    fn program_try_from(&self) -> bool {
        let prog = self.prog;
        prog.sigs.iter().enumerate().any(|(id, sig)| {
            sig.impl_trait.as_deref().is_some_and(|t| t.split('<').next() == Some("TryFrom"))
                && prog.item_of.get(id).copied().flatten().is_some_and(|i| i < prog.prelude_from)
        })
    }

    fn scalar_method(&mut self, name: &str, tf: &[GArg], args: &[Expr], r: u32, rv: u32, avs: Vec<u32>) -> u32 {
        if matches!(name, "min" | "max") && let [other] = avs.as_slice()
            && let Some(Ty::Ref(false, inner)) = self.resolve(r)
            && (inner.is_int() || matches!(*inner, Ty::Bool | Ty::Char))
        {
            self.unify(*other, r);
            return r;
        }
        let root = self.find(rv);
        let recv_ty = match self.shape[root as usize] {
            Some(Shape::Known(t)) => Some(t),
            _ => None,
        };
        let pre = match self.shape[root as usize] {
            Some(Shape::Known(Ty::Str)) => Some("__exr_str_"),
            Some(Shape::Known(Ty::Char)) => Some("__exr_char_"),
            Some(Shape::Known(Ty::U8)) if self.prog.index.contains_key(&format!("__exr_u8_{name}")) => Some("__exr_u8_"),
            // (a float's methods the prelude writes, `x.sin_cos()`)
            Some(Shape::Known(Ty::F64)) if name == "sin_cos" => Some("__exr_f64_"),
            Some(Shape::Known(Ty::F32)) if name == "sin_cos" => Some("__exr_f32_"),
            _ => None,
        };
        if let Some(pre) = pre {
            let name = if pre == "__exr_str_" { zust_syntax::prelude::str_method_name(name) } else { name };
            // (splitn's and rsplitn's pattern is their second argument)
            let k = matches!(name, "splitn" | "rsplitn") as usize;
            let fn_pat = self.fn_pattern(args.get(k..).unwrap_or(&[]), avs.get(k..).unwrap_or(&[]));
            let h = if name == "split" && pre == "__exr_str_" && !fn_pat {
                self.str_split_helper(avs.first().copied()).to_string()
            } else if name == "split_whitespace" {
                "split_ws".to_string()
            } else if fn_pat && self.prog.index.contains_key(&format!("{pre}{name}_fn")) {
                format!("{name}_fn")
            } else if pre == "__exr_str_" && self.chars_pattern(avs.get(k).copied()) && self.prog.index.contains_key(&format!("{pre}{name}_chars")) {
                format!("{name}_chars")
            } else {
                name.to_string()
            };
            if let Some(&id) = self.prog.index.get(&format!("{pre}{h}")) {
                let builtin = matches!(name, "len" | "is_empty" | "as_bytes" | "as_bytes_mut" | "as_ptr" | "as_mut_ptr");
                if !builtin {
                    // (`s.get(range)`: Option<&str>, the range's bounds usize, as str's SliceIndex impls are; the helper takes the
                    // bounds the lowering computes)
                    if h == "get" && avs.len() == 1 {
                        if let Some(&a) = avs.first() {
                            if let Expr::Range(lo, hi, _) = &args[0] {
                                for x in lo.iter().chain(hi.iter()) {
                                    let v = self.expr(x);
                                    let k = self.known(Ty::Usize);
                                    self.unify(v, k);
                                }
                            } else {
                                self.is_range_value(a);
                            }
                        }
                        let s = self.known(Ty::Str);
                        let rr = self.with(Shape::Ref(false, s));
                        return self.option_of(rr);
                    }
                    return self.apply_helper(id, tf, avs);
                }
            }
        }
        // (`x.eq(&2)` / `x.lt(&2.0)` of a scalar: PartialEq's / PartialOrd's of the type itself, whose argument is a
        // reference to the type: the literal is one of it, as `x == 2` and `x.cmp(&2)` take it)
        if let Some(t) = recv_ty.filter(|t| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char))
            && matches!(name, "eq" | "ne" | "lt" | "le" | "gt" | "ge")
            && let [other] = avs.as_slice()
        {
            // (Self is the receiver less one reference, as autoderef's first step takes `&self`: `x.ne(&2)` of an
            // `x: &u8` is u8's, `x.gt(&&0)` of an `x: &&u8` is &u8's)
            let rr = self.find(r) as usize;
            let me = match self.shape[rr] {
                Some(Shape::Ref(_, inner)) => inner,
                _ => self.known(t),
            };
            let rk = self.with(Shape::Ref(false, me));
            // (an argument with more references than `&Self` is deref-coerced to it: `x.eq(&&2)` of an `x: &u8`)
            let depth = |s: &mut Self, mut v: u32| {
                let mut k = 0;
                while let f = s.find(v) as usize
                    && let Some(Shape::Ref(_, i)) = s.shape[f]
                {
                    k += 1;
                    v = i;
                }
                k
            };
            let want = depth(self, rk);
            let mut o = *other;
            for _ in want..depth(self, o) {
                let f = self.find(o) as usize;
                let Some(Shape::Ref(_, i)) = self.shape[f] else { break };
                o = i;
            }
            self.unify(o, rk);
            return self.known(Ty::Bool);
        }
        if let Some(t) = recv_ty.filter(|t| t.is_int()) {
            if matches!(name, "to_le_bytes" | "to_be_bytes" | "to_ne_bytes") {
                let width = self.prog.size_align(t).0;
                return self.known(Ty::Array(intern(Ty::U8), width));
            }
            // (the unsigned integer of the same width)
            if name == "unsigned_abs" || name == "cast_unsigned" && t.signed() {
                return self.known(unsigned_of(t));
            }
            if name == "cast_signed" && !t.signed() {
                return self.known(signed_of(t));
            }
        }
        if let Some(t) = recv_ty.filter(|t| t.is_float()) {
            // (the methods whose arguments are Self: a literal or generic argument (`x.min(black_box(9.0))`) is that type)
            if matches!(name, "min" | "max" | "powf" | "atan2" | "hypot" | "copysign" | "mul_add" | "clamp" | "rem_euclid" | "div_euclid" | "abs_sub" | "maximum" | "minimum" | "midpoint") {
                for &a in &avs {
                    self.unify(a, rv);
                }
            }
            // (`total_cmp(&self, other: &Self)`: the literal under the reference is that type, `1.0f32.total_cmp(&2.0)`)
            if name == "total_cmp" {
                for &a in &avs {
                    let f = self.find(a) as usize;
                    if let Some(Shape::Ref(_, i)) = self.shape[f] {
                        self.unify(i, rv);
                    }
                }
            }
            return match name {
                "is_nan" | "is_finite" | "is_infinite" | "is_sign_negative" | "is_sign_positive" | "is_normal" | "is_subnormal" => self.known(Ty::Bool),
                "to_bits" => self.known(if t == Ty::F32 { Ty::U32 } else { Ty::U64 }),
                "to_le_bytes" | "to_be_bytes" | "to_ne_bytes" => self.known(Ty::Array(intern(Ty::U8), if t == Ty::F32 { 4 } else { 8 })),
                // (`x.to_int_unchecked::<i32>()`: the turbofish's integer, else what the use asks)
                "to_int_unchecked" => match tf.first() {
                    Some(GArg::Ty(pt)) => match self.parse_ty(pt) {
                        Some(it) => self.known(it),
                        None => self.var(),
                    },
                    _ => self.var(),
                },
                "total_cmp" => match self.prog.struct_index.get("Ordering") {
                    Some(&o) => self.known(Ty::Struct(o)),
                    None => self.var(),
                },
                "classify" => match self.prog.struct_index.get("FpCategory") {
                    Some(&o) => self.known(Ty::Struct(o)),
                    None => self.var(),
                },
                _ => self.known(t),
            };
        }
        if let Some(Shape::Known(Ty::Str)) = self.shape[root as usize] {
            return match name {
                "len" => self.known(Ty::Usize),
                "is_empty" => self.known(Ty::Bool),
                "as_bytes" => self.known(Ty::Ref(false, intern(Ty::Slice(intern(Ty::U8))))),
                "as_bytes_mut" => self.known(Ty::Ref(true, intern(Ty::Slice(intern(Ty::U8))))),
                "as_ptr" | "as_mut_ptr" => self.known(Ty::Ptr(name == "as_mut_ptr", intern(Ty::U8))),
                "trim" | "trim_start" | "trim_end" => self.known(Ty::Ref(false, intern(Ty::Str))),
                "starts_with" | "ends_with" | "contains" => self.known(Ty::Bool),
                "get_unchecked" | "get_unchecked_mut" if avs.len() == 1 => {
                    self.is_range_value(avs[0]);
                    self.known(Ty::Ref(name == "get_unchecked_mut", intern(Ty::Str)))
                }
                // (`s.get(a..b)`: a str's sub-slice, if it is one (acg lowers it to `__exr_str_get_sub`))
                "get" if matches!(args.first(), Some(Expr::Range(..))) => {
                    let sub = self.known(Ty::Ref(false, intern(Ty::Str)));
                    self.option_of(sub)
                }
                "to_string" | "to_owned" => match self.prog.struct_index.get("String") {
                    Some(&s) => self.known(Ty::Struct(s)),
                    None => self.var(),
                },
                "find" => {
                    let u = self.known(Ty::Usize);
                    self.option_of(u)
                }
                // (into a type of the program's by its `impl TryFrom<&str> for ServerName<'_>`: a Result whose target
                // a later use gives, `.ok()` or `.map_err(..)?`, and that impl's error (ureq's rustls.rs
                // `host_bare().try_into().map_err(..)?`), as a number's below)
                "try_into" if avs.is_empty() && tf.is_empty() && self.program_try_from() => {
                    match (self.prog.struct_index.get("Result").copied(), self.prog.struct_index.get("TryFromIntError").copied()) {
                        (Some(rb), Some(eb)) => {
                            let t = self.var();
                            let e = self.var();
                            self.int_try_into.push((t, e, eb, rv));
                            self.adt(rb, vec![t, e])
                        }
                        _ => self.var(),
                    }
                }
                _ => self.var(),
            };
        }
        if avs.is_empty() && matches!(name, "as_ref" | "as_mut")
            && let Some(Ty::Ptr(m, e)) = self.resolve(rv)
            && (m || name == "as_ref")
        {
            let referent = self.known(Ty::Ref(name == "as_mut", e));
            return self.option_of(referent);
        }
        if matches!(name, "as_ref_unchecked" | "as_mut_unchecked" | "with_addr" | "map_addr")
            && let Some(ty @ Ty::Ptr(m, e)) = self.resolve(rv)
        {
            match (name, avs.as_slice()) {
                ("as_ref_unchecked", []) => return self.known(Ty::Ref(false, e)),
                ("as_mut_unchecked", []) if m => return self.known(Ty::Ref(true, e)),
                ("with_addr", [arg]) => {
                    let word = self.known(Ty::Usize);
                    self.unify(*arg, word);
                    return self.known(ty);
                }
                ("map_addr", [arg]) => {
                    if let Some((params, ret)) = self.callable(*arg, 1) {
                        let word = self.known(Ty::Usize);
                        if let [param] = params.as_slice() {
                            self.unify(*param, word);
                            self.unify(ret, word);
                        }
                    }
                    return self.known(ty);
                }
                _ => {}
            }
        }
        if let Some(ty @ Ty::Ptr(..)) = self.resolve(rv)
            && let (Some(count_ty), [count]) = (raw_ptr_byte_offset(name), avs.as_slice())
        {
            let expected = self.known(count_ty);
            self.unify(*count, expected);
            return self.known(ty);
        }
        if matches!(name, "min" | "max") && let [other] = avs.as_slice()
            && matches!(self.resolve(rv), Some(Ty::Ptr(..)))
        {
            self.unify(*other, rv);
            return rv;
        }
        if let Some(Ty::Ptr(m, e)) = self.resolve(r) {
            return match name {
                // (the count is a usize (an isize for the offsets): `p.add(2 * V::BYTES)`'s literal is one)
                "add" | "sub" | "offset" | "wrapping_add" | "wrapping_sub" | "wrapping_offset" => {
                    let k = self.known(if name.contains("offset") { Ty::Isize } else { Ty::Usize });
                    for a in avs {
                        self.unify(a, k);
                    }
                    r
                }
                // (`x.cast::<u32>()`: a pointer to the turbofish's type, of the same mutability)
                "cast" => match tf.first() {
                    Some(GArg::Ty(t)) => match self.parse_ty(t) {
                        Some(u) => self.known(Ty::Ptr(m, intern(u))),
                        None => self.var(),
                    },
                    // (no turbofish: a pointer of the same mutability to what the use wants, `v128_load(p.cast())`)
                    _ => {
                        let i = self.var();
                        self.with(crate::solver::Shape::Ptr(m, i))
                    }
                },
                "is_null" => self.known(Ty::Bool),
                // (the same pointer, of the other mutability)
                "cast_mut" => self.known(Ty::Ptr(true, e)),
                "cast_const" => self.known(Ty::Ptr(false, e)),
                // (`p.align_offset(a)`: a usize of a usize; `p.write_bytes(val, count)`: a u8 and a usize)
                "align_offset" => {
                    let k = self.known(Ty::Usize);
                    for a in avs {
                        self.unify(a, k);
                    }
                    self.known(Ty::Usize)
                }
                "write_bytes" if avs.len() == 2 => {
                    let b = self.known(Ty::U8);
                    let k = self.known(Ty::Usize);
                    self.unify(avs[0], b);
                    self.unify(avs[1], k);
                    self.known(Ty::Unit)
                }
                // (`p.addr()`: the address; `p.is_aligned()`)
                "addr" => self.known(Ty::Usize),
                "is_aligned" => self.known(Ty::Bool),
                // (`p.copy_to(dst, count)` / `copy_from(src, count)` / `_nonoverlapping`: a pointer of the same
                // pointee (either mutability) and a usize)
                "copy_to" | "copy_from" | "copy_to_nonoverlapping" | "copy_from_nonoverlapping" if avs.len() == 2 => {
                    let ev = self.known(*e);
                    let q = self.with(crate::solver::Shape::Ptr(m, ev));
                    self.unify(avs[0], q);
                    let k = self.known(Ty::Usize);
                    self.unify(avs[1], k);
                    self.known(Ty::Unit)
                }
                // (the argument may be a `*mut` of a `*const` receiver, or the other way: not unified with it)
                "offset_from" => self.known(Ty::Isize),
                "offset_from_unsigned" => self.known(Ty::Usize),
                "read" | "read_volatile" | "read_unaligned" => self.known(*e),
                _ => self.known(Ty::Unit),
            };
        }
        match name {
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" | "min" | "max" | "clamp" | "saturating_add" | "saturating_sub" | "saturating_mul" => {
                for a in avs {
                    self.unify(a, rv);
                }
                rv
            }
            "rem_euclid" | "div_euclid" | "next_multiple_of" | "div_ceil" | "wrapping_div" | "wrapping_rem" | "wrapping_div_euclid" | "wrapping_rem_euclid"
            | "unchecked_add" | "unchecked_sub" | "unchecked_mul" => {
                for a in avs {
                    self.unify(a, rv);
                }
                rv
            }
            "is_multiple_of" => {
                for a in avs {
                    self.unify(a, rv);
                }
                self.known(Ty::Bool)
            }
            // (the argument is the signed type of the receiver's width)
            "wrapping_add_signed" | "checked_add_signed" | "saturating_add_signed" => {
                let st = match self.resolve(rv) {
                    Some(Ty::U8) => Some(Ty::I8),
                    Some(Ty::U16) => Some(Ty::I16),
                    Some(Ty::U32) => Some(Ty::I32),
                    Some(Ty::U64) => Some(Ty::I64),
                    Some(Ty::U128) => Some(Ty::I128),
                    Some(Ty::Usize) => Some(Ty::Isize),
                    _ => None,
                };
                for a in avs.into_iter().filter(|_| st.is_some()) {
                    let k = self.known(st.unwrap_or(Ty::Isize));
                    self.unify(a, k);
                }
                if name == "checked_add_signed" {
                    self.option_of(rv)
                } else {
                    rv
                }
            }
            // (the argument is the unsigned type of the receiver's width: `pos.wrapping_sub_unsigned(n)`, zlib-rs's)
            "wrapping_add_unsigned" | "wrapping_sub_unsigned" | "checked_add_unsigned" | "checked_sub_unsigned" => {
                if let Some(ut) = self.resolve(rv).filter(|t| t.is_int() && t.signed()).map(unsigned_of) {
                    for a in avs {
                        let k = self.known(ut);
                        self.unify(a, k);
                    }
                }
                if name.starts_with("checked_") { self.option_of(rv) } else { rv }
            }
            "overflowing_add" | "overflowing_sub" | "overflowing_mul" | "overflowing_pow" | "overflowing_div" | "overflowing_rem"
            | "overflowing_div_euclid" | "overflowing_rem_euclid" => {
                for a in avs {
                    let k = if name == "overflowing_pow" { self.known(Ty::U32) } else { rv };
                    self.unify(a, k);
                }
                let b = self.known(Ty::Bool);
                let tb = self.prog.tuple_base(2);
                self.adt(tb, vec![rv, b])
            }
            "checked_pow" => {
                for a in avs {
                    let k = self.known(Ty::U32);
                    self.unify(a, k);
                }
                self.option_of(rv)
            }
            "leading_ones" | "trailing_ones" => self.known(Ty::U32),
            "checked_abs" | "checked_neg" | "checked_next_power_of_two" => self.option_of(rv),
            "checked_ilog10" | "checked_ilog2" => {
                let digits = self.known(Ty::U32);
                self.option_of(digits)
            }
            // (the base is the receiver's type)
            "ilog" | "checked_ilog" => {
                for a in avs {
                    self.unify(a, rv);
                }
                let log = self.known(Ty::U32);
                if name == "ilog" { log } else { self.option_of(log) }
            }
            "midpoint" | "saturating_div" => {
                for a in avs {
                    self.unify(a, rv);
                }
                rv
            }
            "checked_next_multiple_of" => {
                for a in avs {
                    self.unify(a, rv);
                }
                self.option_of(rv)
            }
            "checked_isqrt" => self.option_of(rv),
            "wrapping_abs" | "saturating_abs" | "saturating_neg" => rv,
            "overflowing_neg" | "overflowing_abs" => {
                let b = self.known(Ty::Bool);
                let tb = self.prog.tuple_base(2);
                self.adt(tb, vec![rv, b])
            }
            "try_into" if recv_ty == Some(Ty::Char) => {
                let Some(&rb) = self.prog.struct_index.get("Result") else { return self.var() };
                let dst = self.var();
                let error = self.var();
                self.char_try_into.push((dst, error));
                self.adt(rb, vec![dst, error])
            }
            // (a bool's, into a number: std's blanket TryInto of a lossless From, whose error is Infallible)
            "try_into" if recv_ty == Some(Ty::Bool) => match (self.prog.struct_index.get("Result").copied(), self.prog.struct_index.get("Infallible").copied()) {
                (Some(rb), Some(eb)) => {
                    let t = self.var();
                    let e = self.known(Ty::Struct(eb));
                    self.adt(rb, vec![t, e])
                }
                _ => self.var(),
            },
            "try_into" => match (self.prog.struct_index.get("Result").copied(), self.prog.struct_index.get("TryFromIntError").copied()) {
                (Some(rb), Some(eb)) => {
                    // A generic conversion method provided by an extension trait can
                    // specify its result even when the next method changes the error type.
                    let t = match tf {
                        [GArg::Ty(dst)] if self.prog.blanket_method("try_into").is_some() => {
                            if let Some(ty) = self.parse_ty(dst) { self.known(ty) } else { self.var() }
                        }
                        _ => self.var(),
                    };
                    // (into a type of the program's with its own `impl TryFrom<u32> for Even`: that impl's error, once
                    // the target is known, `let e: Result<Even, _> = 8u32.try_into()`)
                    let own_impl = self.program_try_from();
                    // (or of a value of a type of the program's, `n.try_into()` with `impl From<N> for u32`: Infallible,
                    // std's blanket TryFrom of an Into)
                    let root = self.find(rv);
                    let adt = matches!(self.shape[root as usize], Some(Shape::Known(Ty::Struct(_)) | Shape::Adt(..)));
                    if own_impl || adt {
                        let e = self.var();
                        self.int_try_into.push((t, e, eb, rv));
                        return self.adt(rb, vec![t, e]);
                    }
                    if self.shape[root as usize].is_none() && self.int_lit[root as usize] {
                        self.lit_try_into.push((t, rv));
                    }
                    let e = self.known(Ty::Struct(eb));
                    self.adt(rb, vec![t, e])
                }
                _ => self.var(),
            },
            "wrapping_neg" | "abs" | "signum" | "swap_bytes" | "to_be" | "to_le" | "to_ascii_uppercase" | "to_ascii_lowercase" | "next_power_of_two" | "isqrt" => rv,
            "reverse_bits" => rv,
            // (the shift amount is a u32: `x.wrapping_shl(1)` is x's type, not the default bool)
            "wrapping_shl" | "wrapping_shr" | "unbounded_shl" | "unbounded_shr" => {
                for a in avs {
                    let k = self.known(Ty::U32);
                    self.unify(a, k);
                }
                rv
            }
            "checked_shl" | "checked_shr" => {
                for a in avs {
                    let k = self.known(Ty::U32);
                    self.unify(a, k);
                }
                self.option_of(rv)
            }
            "overflowing_shl" | "overflowing_shr" => {
                for a in avs {
                    let k = self.known(Ty::U32);
                    self.unify(a, k);
                }
                let b = self.known(Ty::Bool);
                let tb = self.prog.tuple_base(2);
                self.adt(tb, vec![rv, b])
            }
            "pow" | "rotate_left" | "rotate_right" | "wrapping_pow" | "saturating_pow" => {
                for a in avs {
                    let k = self.known(Ty::U32);
                    self.unify(a, k);
                }
                rv
            }
            "checked_add" | "checked_sub" | "checked_mul" | "checked_div" | "checked_rem" | "checked_div_euclid" | "checked_rem_euclid" => {
                for a in avs {
                    self.unify(a, rv);
                }
                self.option_of(rv)
            }
            "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros" | "ilog2" | "ilog10" => self.known(Ty::U32),
            // (an operator trait's method on a number, which the code generator makes the operator: the number's own
            // type, its operand too but a shift's, `h.bitxor(i).wrapping_mul(K)` (rustc-hash))
            "shl" | "shr" if avs.len() == 1 => rv,
            // (and a unary one's, `(scale as i128).neg()` (bigdecimal): the number's type, which a literal's variable it
            // is assigned to takes, `let mut exp = 0; exp = (scale as i128).neg();`)
            "neg" | "not" if avs.is_empty() => rv,
            _ if op_trait_method(name, avs.len()) => {
                for a in avs {
                    self.unify(a, rv);
                }
                rv
            }
            // (the unsigned type of the receiver's width)
            "abs_diff" => match recv_ty {
                Some(t) if t.is_int() => {
                    for a in avs {
                        self.unify(a, rv);
                    }
                    self.known(unsigned_of(t))
                }
                _ => self.var(),
            },
            // A deref step can expose a slice after the early sequence
            // probe. Keep its element in the result of pointer arithmetic.
            "as_ptr" | "as_mut_ptr" => match self.shape[root as usize] {
                Some(Shape::Arr(el, _) | Shape::Slc(el)) => self.with(Shape::Ptr(name == "as_mut_ptr", el)),
                Some(Shape::Known(Ty::Slice(el) | Ty::Array(el, _))) => self.known(Ty::Ptr(name == "as_mut_ptr", el)),
                _ => self.var(),
            },
            // (受け手の型がまだ分からない `c.len()` (chunks の要素など) も usize)
            "len" => self.known(Ty::Usize),
            // (a number's `into()`: the type its uses ask for, `let s = x.into(); .. (s, n)` as an i32 (miniz_oxide))
            "into" if args.is_empty() => self.var(),
            // (a number's, bool's or char's `to_owned()`: std's `impl<T: Clone> ToOwned for T` at the receiver less one
            // reference, the value itself (`|y: &u8| y.to_owned()` returns a u8), or the `&u8` of an `&&u8`)
            "to_owned" if avs.is_empty() => match self.resolve(r) {
                Some(Ty::Ref(_, inner @ Ty::Ref(..))) => self.known(*inner),
                _ => rv,
            },
            _ => self.known(Ty::Bool),
        }
    }
}

/// 関数本体の let 文を前順に (クロージャの本体の中も)
pub fn lets_in_order(b: &Block, out: &mut Vec<*const Stmt>) {
    for st in &b.stmts {
        match st {
            Stmt::Let(_, _, init, els, ..) => {
                out.push(st as *const Stmt);
                if let Some(e) = init {
                    lets_in_expr(e, out);
                }
                if let Some(b) = els {
                    lets_in_order(b, out);
                }
            }
            Stmt::Expr(e, _) => lets_in_expr(e, out),
            Stmt::Item(_) => {}
        }
    }
}

fn lets_in_expr(e: &Expr, out: &mut Vec<*const Stmt>) {
    match e {
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => lets_in_order(b, out),
        Expr::If(c, t, els) => {
            lets_in_expr(c, out);
            lets_in_order(t, out);
            if let Some(x) = els {
                lets_in_expr(x, out);
            }
        }
        Expr::While(_, c, b) => {
            lets_in_expr(c, out);
            lets_in_order(b, out);
        }
        Expr::For(_, _, it, b) => {
            lets_in_expr(it, out);
            lets_in_order(b, out);
        }
        _ => ast_closure::each_child_pub(e, &mut |c| lets_in_expr(c, out)),
    }
}

/// Whether type inference has met a range value where a range is read (`s[r]`, `b.get(r)`, #304): the lowering looks
/// for one only then (set before the lowering of the fn that has it; it stays set)
pub static RANGE_VALUES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `Cell::from_mut(x)` (also `std::cell::Cell::from_mut(x)`): x
pub fn cell_from_mut_arg(e: &Expr) -> Option<&Expr> {
    let mut e = e;
    while let Expr::Paren(i) = e {
        e = i;
    }
    let Expr::Call(f, args) = e else { return None };
    let Expr::Path(None, p) = &**f else { return None };
    let n = p.segs.len();
    (n >= 2 && p.segs[n - 1].name == "from_mut" && p.segs[n - 2].name == "Cell" && args.len() == 1).then(|| &args[0])
}

impl Program {
    /// Prefer a unique impl whose receiver and trait arguments match the
    /// declared bound when the method picked on the concrete receiver does not.
    #[cold]
    #[inline(never)]
    pub fn bound_impl_override(&self, generics: &[(String, Vec<String>)], env: &TyEnv, k: usize, n: &str, id: u32) -> Option<u32> {
        let prog = self;
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        let types = names.iter().map(|name| env.params.iter().rev().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<Vec<Ty>>>()?;
        let owner = *types.get(k)?;
        if prog.has_param(owner) || prog.names_placeholder(owner, 0) {
            return None;
        }
        let short = |tr: &str| tr.split('<').next().unwrap_or(tr).trim().rsplit("::").next().unwrap_or(tr).to_string();
        let tr = short(prog.sigs[id as usize].impl_trait.as_deref()?);
        let mut written = generics.get(k)?.1.iter().filter(|b| short(b) == tr && b.contains('<'));
        let bound = written.next()?;
        if written.next().is_some() {
            return None;
        }
        let targs = prog.bound_targs(bound, &names, &types)?;
        if targs.is_empty() {
            return None;
        }
        let fits = |c: u32| prog.impl_fn_has_targs(c, owner, &targs) == Some(true);
        if fits(id) {
            return None;
        }
        let name = &prog.names[id as usize];
        let mut picks: Vec<u32> = prog.overloads.get(name).into_iter().flatten().copied()
            .chain(prog.fns_named(n).into_iter().flatten().copied())
            .filter(|&c| c != id && prog.sigs[c as usize].has_self
                && prog.sigs[c as usize].impl_trait.as_deref().map(short).as_deref() == Some(tr.as_str())
                && fits(c))
            .collect();
        picks.dedup();
        // (of several, those whose bounds hold of the receiver)
        if picks.len() > 1 {
            picks.retain(|&c| prog.impl_bounds_hold(c, owner));
        }
        match picks.as_slice() {
            [pick] => Some(*pick),
            _ => None,
        }
    }
}
