//! Constant evaluation that turns a static's initial value into data bytes (+ relocations): a port of consteval.rs (the syn version).
//! It works on our own syntax tree (src/parse.rs) and depends on no external crate, so zustc itself can compile it too.
//! tests/ast_consteval.rs checks that it gives the same results as the syn version for the statics of all files.

use crate::parse::{Expr, Path};
use crate::program::{It, Program, R, strip_parens};
use crate::types::{Ty, TySyn};

/// The value of std::f64::consts's constant of that name (std::f32::consts's, rounded)
pub fn float_consts_const(name: &str) -> Option<f64> {
    match name {
        "PI" => Some(std::f64::consts::PI),
        "E" => Some(std::f64::consts::E),
        "TAU" => Some(std::f64::consts::TAU),
        "SQRT_2" => Some(std::f64::consts::SQRT_2),
        "LN_2" => Some(std::f64::consts::LN_2),
        "LN_10" => Some(std::f64::consts::LN_10),
        "FRAC_PI_2" => Some(std::f64::consts::FRAC_PI_2),
        "FRAC_PI_4" => Some(std::f64::consts::FRAC_PI_4),
        "FRAC_1_SQRT_2" => Some(std::f64::consts::FRAC_1_SQRT_2),
        "FRAC_PI_3" => Some(std::f64::consts::FRAC_PI_3),
        "FRAC_PI_6" => Some(std::f64::consts::FRAC_PI_6),
        "FRAC_PI_8" => Some(std::f64::consts::FRAC_PI_8),
        "FRAC_1_PI" => Some(std::f64::consts::FRAC_1_PI),
        "FRAC_2_PI" => Some(std::f64::consts::FRAC_2_PI),
        "FRAC_2_SQRT_PI" => Some(std::f64::consts::FRAC_2_SQRT_PI),
        "LOG2_E" => Some(std::f64::consts::LOG2_E),
        "LOG10_E" => Some(std::f64::consts::LOG10_E),
        "LOG2_10" => Some(std::f64::consts::LOG2_10),
        "LOG10_2" => Some(std::f64::consts::LOG10_2),
        // (std::f64::consts's newer two)
        "EULER_GAMMA" => Some(0.577215664901532860606512090082402431_f64),
        "GOLDEN_RATIO" => Some(1.618033988749894848204586834365638118_f64),
        _ => None,
    }
}

pub fn float_inherent_const(t: Ty, name: &str) -> Option<f64> {
    if !matches!(t, Ty::F32 | Ty::F64) {
        return None;
    }
    match name {
        "MAX" => Some(if t == Ty::F32 { f32::MAX as f64 } else { f64::MAX }),
        "MIN" => Some(if t == Ty::F32 { f32::MIN as f64 } else { f64::MIN }),
        "MIN_POSITIVE" => Some(if t == Ty::F32 { f32::MIN_POSITIVE as f64 } else { f64::MIN_POSITIVE }),
        "EPSILON" => Some(if t == Ty::F32 { f32::EPSILON as f64 } else { f64::EPSILON }),
        "INFINITY" => Some(f64::INFINITY),
        "NEG_INFINITY" => Some(f64::NEG_INFINITY),
        "NAN" => Some(f64::NAN),
        _ => None,
    }
}

/// A reference from within data to other data
pub enum DRef {
    /// Anonymous data
    Anon(DataVal),
    /// A static by its constant index, with a byte offset into its storage.
    Static(u32, u32),
    /// a function (`static F: fn() = f;`: an index into Program::sigs)
    Func(u32),
    /// A generic function whose instance must be requested before code placement.
    FuncInst(u32, Vec<Ty>),
    /// The vtable for a concrete pointee coerced to this trait object.
    Vtable(StaticVtable),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct StaticVtable {
    pub concrete: Ty,
    pub object: &'static str,
    /// A named function uses the fn-pointer call shim, but its Rust type is zero-sized.
    pub function_item: bool,
}

thread_local! {
    /// The instances of generic fns the paths of a promoted value name (by the path expression's address): set by
    /// the lowering of a generic fn's body, which knows the type arguments (`&Vtable { drop: object_drop::<E> }`)
    static FN_INSTANCES: std::cell::RefCell<Vec<(usize, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The values of the generic associated constants the paths of a promoted value name, in the instance being
    /// lowered (by the path expression's address): `&Vtable { trailer_offset: OffsetHelper::<T, S>::TRAILER_OFFSET }`
    static CONST_INSTANCES: std::cell::RefCell<Vec<(usize, i128)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Evaluates e (eval) with the instances of the generic fns its paths name (FN_INSTANCES) and the values of the
/// generic constants they name (CONST_INSTANCES)
pub fn eval_with_instances(prog: &Program, e: &Expr, ty: Ty, instances: Vec<(usize, u32)>, consts: Vec<(usize, i128)>) -> R<DataVal> {
    FN_INSTANCES.with(|f| *f.borrow_mut() = instances);
    CONST_INSTANCES.with(|f| *f.borrow_mut() = consts);
    let r = eval(prog, e, ty);
    FN_INSTANCES.with(|f| f.borrow_mut().clear());
    CONST_INSTANCES.with(|f| f.borrow_mut().clear());
    r
}

/// The function a constant of a fn pointer type names (`f` / `f as fn(..)` / `m::f`): a non-generic function with a
/// body, possibly named through another constant.
pub fn fn_of(prog: &Program, e: &Expr) -> Option<u32> {
    let mut stripped = e;
    while let Expr::Paren(x) | Expr::Cast(x, _) = stripped {
        stripped = x;
    }
    let addr = stripped as *const Expr as usize;
    if let Some(id) = FN_INSTANCES.with(|f| f.borrow().iter().find(|x| x.0 == addr).map(|x| x.1)) {
        return Some(id);
    }
    let mut expr = e;
    let mut initializer;
    for _ in 0..=64 {
        while let Expr::Paren(x) | Expr::Cast(x, _) = expr {
            expr = x;
        }
        let Expr::Path(None, p) = expr else { return None };
        if let Some(id) = prog.fn_by_p(&crate::program::PPath::of(p), None) {
            let sig = &prog.sigs[id as usize];
            return (!sig.is_generic() && (sig.has_body || sig.is_extern)).then_some(id);
        }
        let ci = ident(p).and_then(|name| prog.const_index.get(name).copied())
            .or_else(|| assoc_const(prog, p).map(|(id, _)| id))?;
        let constant = &prog.consts[ci as usize];
        if constant.stat.is_some() || !matches!(constant.ty, Ty::Fn(_)) {
            return None;
        }
        initializer = crate::parse::parse_expr(&constant.expr).ok()?;
        expr = &initializer;
    }
    None
}

/// A function item passed to a tuple constructor is a zero-sized type
/// argument. A const method may return a monomorphized function pointer
/// using that argument, without reading the receiver.
fn const_method_function(prog: &Program, receiver: &Expr, method: &str, expected: &crate::types::FnTy) -> Option<DRef> {
    let Expr::Call(ctor, args) = strip_parens(receiver) else { return None };
    let Expr::Path(None, constructor) = strip_parens(ctor) else { return None };
    let [arg] = args.as_slice() else { return None };
    let Expr::Path(None, item) = strip_parens(arg) else { return None };
    if expected.foreign_abi || expected.is_unsafe || expected.variadic
        || item.segs.iter().any(|s| !s.args.is_empty() || s.fn_args.is_some())
    { return None; }
    let function = prog.fn_by_p(&crate::program::PPath::of(item), None)?;
    let callback = &prog.sigs[function as usize];
    if callback.is_generic() || callback.is_unsafe || callback.foreign_abi || callback.variadic || !callback.has_body { return None; }
    let base = *prog.struct_index.get(ident(constructor)?)?;
    let id = prog.method(base, method)?;
    let sig = &prog.sigs[id as usize];
    let [(param, bounds)] = sig.generics.as_slice() else { return None };
    let [Ty::Struct(receiver)] = sig.params.as_slice() else { return None };
    if !sig.is_const || !sig.has_self || sig.is_unsafe || sig.trait_of.is_some() || prog.drop_impls.contains(&base)
        || prog.base_of(*receiver) != base || prog.structs[*receiver as usize].args != [Ty::Param(0)]
        || !matches!(sig.ret, Ty::Fn(ft) if ft == expected)
        || !matches!(prog.structs[base as usize].fields.as_slice(), [(_, Ty::Param(0), _)])
    { return None; }
    let key = &prog.names[id as usize];
    let (_, body) = prog.const_generic_fns.get(key)?;
    let Expr::Block(_, _, block) = crate::parse::parse_expr(body).ok()? else { return None };
    let [crate::parse::Stmt::Expr(Expr::Path(None, path), false)] = block.stmts.as_slice() else { return None };
    let [crate::parse::GArg::Ty(crate::parse::Ty::Path(None, ty))] = path.segs.last()?.args.as_slice() else { return None };
    if ident(ty)? != param || path.segs.iter().rev().skip(1).any(|s| !s.args.is_empty()) { return None; }
    let target = prog.fn_by_p(&crate::program::PPath::of(path), None)?;
    let callee = &prog.sigs[target as usize];
    if callee.is_extern || callee.is_unsafe || callee.variadic || callee.generics.len() != 1
        || callee.trait_of.is_some() || prog.fn_preds.contains_key(&target)
        || callee.params != expected.params || callee.ret != expected.ret || !callee.has_body
    { return None; }
    if bounds.iter().chain(&callee.generics[0].1).any(|b| !prog.function_item_bound(function, b)) { return None; }
    let ty = Ty::Struct(prog.function_item_struct(function));
    Some(DRef::FuncInst(target, vec![ty]))
}

fn function_instance(prog: &Program, e: &Expr, expected: &crate::types::FnTy) -> Option<DRef> {
    let mut expr = e;
    while let Expr::Paren(inner) = expr {
        expr = inner;
    }
    // (`<S as Tr<u8>>::m`: the fn of the impl for these arguments, or the trait's own)
    if let Expr::Path(q, path) = expr
        && path.segs.len() >= 2
        && let Some((id, mut solution)) =
            prog.trait_fn_of_path(q.as_deref(), path, &crate::program::TyEnv::default(), u32::MAX, Some(&expected.params))
    {
        let sig = &prog.sigs[id as usize];
        let fits = sig.has_body && !sig.is_extern && !sig.variadic && !expected.variadic && sig.foreign_abi == expected.foreign_abi
            && (expected.is_unsafe || !sig.pointer_is_unsafe()) && sig.params.len() == expected.params.len()
            && sig.params.iter().zip(&expected.params).all(|(&a, &b)| prog.match_ty_exact(a, b, &mut solution))
            && prog.match_ty_exact(sig.ret, expected.ret, &mut solution);
        let args: Vec<_> = solution.into_iter().collect::<Option<_>>().filter(|_| fits)?;
        return Some(if args.is_empty() { DRef::Func(id) } else { DRef::FuncInst(id, args) });
    }
    let (id, callback) = match expr {
        Expr::MethodCall(receiver, method, types, args, _) if args.is_empty() && types.is_empty() =>
            return const_method_function(prog, receiver, method, expected),
        Expr::Macro(path, tokens, _) if ident(path) == Some(crate::ast_summary::STATIC_CALLBACK_MACRO) => {
            let name = tokens.strip_prefix('(')?.strip_suffix(')')?.trim();
            let (false, name) = str_lit(name)? else { return None };
            let name = std::str::from_utf8(&name).ok()?;
            if !name.starts_with(crate::ast_summary::STATIC_CALLBACK_PREFIX) { return None; }
            (*prog.index.get(name)?, true)
        }
        Expr::Path(None, path) if path.segs.iter().rev().skip(1).all(|part| part.args.is_empty()) => {
            let is_default = match path.segs.as_slice() {
                [owner, method] if !path.global => owner.name == "Default" && method.name == "default",
                [root, module, owner, method] => matches!(root.name.as_str(), "std" | "core") && module.name == "default"
                    && owner.name == "Default" && method.name == "default",
                _ => false,
            };
            if is_default && !prog.user_traits.contains("Default") && expected.params.is_empty()
                && prog.implements(expected.ret, "Default")
            {
                return prog.index.get("__exr_default").map(|&f| DRef::FuncInst(f, vec![expected.ret]));
            }
            (prog.fn_by_p(&crate::program::PPath::of(path), None)?, false)
        }
        _ => return None,
    };
    let signature = &prog.sigs[id as usize];
    if (!signature.is_generic() && !callback) || !signature.has_body || signature.is_extern
        || (signature.pointer_is_unsafe() && !expected.is_unsafe)
        || signature.foreign_abi != expected.foreign_abi || expected.variadic
        || signature.variadic || signature.trait_of.is_some()
        || signature.params.len() != expected.params.len()
        || signature.regions.as_deref().is_some_and(|regions| !regions.ty_outlives.is_empty())
    {
        return None;
    }
    // Seed the same substitutions as a direct const call, then infer
    // any remaining holes from the target function pointer's signature.
    let mut substitutions = match expr {
        Expr::Path(None, path) => written_const_arguments(prog, path, signature, None)?,
        _ => vec![None; signature.generics.len()],
    };
    if !signature.params.iter().zip(&expected.params)
        .all(|(&a, &b)| prog.match_ty_exact(a, b, &mut substitutions))
        || !prog.match_ty_exact(signature.ret, expected.ret, &mut substitutions)
        || !prog.impl_sized_args_fit(id, &substitutions)
    {
        return None;
    }
    let arguments: Vec<_> = substitutions.into_iter().collect::<Option<_>>()?;
    if arguments.iter().any(|&arg| prog.has_param(arg))
        || !signature.params.iter().zip(&expected.params).all(|(&a, &b)| prog.subst(a, &arguments) == b)
        || prog.subst(signature.ret, &arguments) != expected.ret
    {
        return None;
    }
    // (its bounds hold of them, `fn init<T: Copy + Default, const N: usize>() -> [T; N]`: primeorder's basepoint tables)
    let names: Vec<&str> = signature.generics.iter().map(|(name, _)| name.as_str()).collect();
    if !signature.generics.iter().zip(&arguments).all(|((_, bounds), &arg)| bounds.iter().all(|bound| {
        bound == "?Sized" || bound.starts_with(crate::types::CONST_GENERIC)
            || !bound.starts_with('\'') && prog.tdb.holds_in(prog, arg, bound, &names, &arguments) == crate::traits::Ans::Yes
    })) {
        return None;
    }
    // A static table can select a generic function from the expected pointer type. Check its bounds on the resulting
    // concrete arguments (`fn init<T: Copy + Default, const N: usize>() -> [T; N]`: primeorder's basepoint tables).
    let names: Vec<&str> = signature.generics.iter().map(|(name, _)| name.as_str()).collect();
    if !signature.generics.iter().zip(&arguments).all(|((_, bounds), &arg)| bounds.iter().all(|bound| {
        bound == "?Sized" || bound.starts_with(crate::types::CONST_GENERIC)
            || !bound.starts_with('\'') && prog.tdb.holds_in(prog, arg, bound, &names, &arguments) == crate::traits::Ans::Yes
    })) {
        return None;
    }
    Some(if callback && arguments.is_empty() { DRef::Func(id) } else { DRef::FuncInst(id, arguments) })
}

pub struct DataVal {
    pub bytes: Vec<u8>,
    pub align: u32,
    /// (offset, target). Writes one pointer word (8 bytes)
    pub relocs: Vec<(u32, DRef)>,
}

/// Evaluates the source of an initializer expression
pub fn eval_src(prog: &Program, src: &str, ty: Ty) -> R<DataVal> {
    let e = crate::parse::parse_expr(src)?;
    eval(prog, &e, ty)
}

thread_local! {
    pub(crate) static PROMOTING_REFERENCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A promotion can fall back to lowering if a constructor lacks a constant implementation.
pub fn eval_promoted_src(prog: &Program, src: &str, ty: Ty) -> R<DataVal> {
    PROMOTING_REFERENCE.with(|promoting| {
        let previous = promoting.replace(true);
        let result = eval_src(prog, src, ty);
        promoting.set(previous);
        result
    })
}

pub fn eval(prog: &Program, e: &Expr, ty: Ty) -> R<DataVal> {
    eval_at(prog, e, ty, 0)
}

fn eval_at(prog: &Program, e: &Expr, ty: Ty, depth: u32) -> R<DataVal> {
    let (size, align) = prog.size_align(ty);
    let mut v = DataVal { bytes: vec![0; size as usize], align: align.max(1), relocs: vec![] };
    write(prog, e, ty, &mut v, 0, depth)?;
    Ok(v)
}

fn put_int(v: &mut DataVal, off: u32, size: u32, x: i128) {
    let b = x.to_le_bytes();
    v.bytes[off as usize..(off + size) as usize].copy_from_slice(&b[..size as usize]);
}

// The integer evaluator can represent logical negation as an integer complement.
fn bool_from_bits(value: i128) -> bool {
    value & 1 != 0
}

/// A path that is just one identifier
fn ident(p: &Path) -> Option<&str> {
    if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() && p.segs[0].fn_args.is_none() {
        Some(&p.segs[0].name)
    } else {
        None
    }
}

fn const_path<'a>(prog: &'a Program, qualifier: Option<&crate::parse::Ty>, path: &'a Path) -> Option<(u32, &'a str)> {
    match qualifier {
        Some(ty) => qualified_assoc_const(prog, ty, path),
        None if path.segs.len() < 2 => {
            let name = ident(path)?;
            Some((*prog.const_index.get(name)?, name))
        }
        None => prog.std_const(path).map(|id| (id, prog.consts[id as usize].name.as_str()))
            .or_else(|| assoc_const(prog, path))
            .or_else(|| {
                if !path.segs.iter().all(|segment| segment.args.is_empty() && segment.fn_args.is_none())
                    || prog.strip_mods_p(&crate::program::PPath::of(path))?.segs.len() != 1
                {
                    return None;
                }
                let name = prog.module_const(path)?;
                let (name, &id) = prog.const_index.get_key_value(&name)?;
                Some((id, name.as_str()))
            }),
    }
}

/// The expression of a trait's constant, to be read anywhere: the types in place of Self and the parameters, and the
/// constants of traits it names in turn by their own expressions (`<S as Tr>::C.a * 2`)
#[cold]
pub fn trait_const_value(prog: &Program, constant: &crate::program::TraitConst) -> Option<Expr> {
    let source = crate::parse::parse_expr(&prog.trait_const_closed(constant)?).ok()?;
    Some(expand_trait_consts(prog, &source, &mut 256))
}

/// The syntax of a type's name, a primitive's
fn type_named(name: &str) -> Option<crate::parse::Ty> {
    match crate::parse::parse_expr(name).ok()? {
        Expr::Path(None, p) => Some(crate::parse::Ty::Path(None, p)),
        _ => None,
    }
}

/// trait_const_value of a path that the names of constants do not find: a trait's default (`S::D`), one of a generic impl
#[cold]
pub(crate) fn any_trait_const_value(prog: &Program, q: Option<&crate::parse::Ty>, p: &Path) -> Option<Expr> {
    trait_const_value(prog, &prog.any_trait_const_of_path(q, p, &crate::program::TyEnv::default(), None)?)
}

/// An expression of type `f32` with its literals written as such: read elsewhere, nothing else says that they are not
/// `f64`
fn single_literals(e: &Expr) -> Expr {
    let boxed = |x: &Expr| Box::new(single_literals(x));
    match e {
        Expr::Lit(text, at) if text.ends_with(|c: char| c.is_ascii_digit() || c == '.') && !text.starts_with("0x") && !text.ends_with("f32") => {
            Expr::Lit(format!("{text}{}f32", if text.ends_with('.') { "0" } else { "" }).into(), *at)
        }
        Expr::Paren(x) => Expr::Paren(boxed(x)),
        Expr::Unary(op, x, at) => Expr::Unary(op.clone(), boxed(x), *at),
        Expr::Binary(op, a, b, at) => Expr::Binary(op.clone(), boxed(a), boxed(b), *at),
        _ => e.clone(),
    }
}

/// e with the constants of traits it names replaced by their expressions, an integer's cast to its type. At most `left`
/// of them: each may name others
fn expand_trait_consts(prog: &Program, e: &Expr, left: &mut u32) -> Expr {
    let mut all = |xs: &[Expr]| xs.iter().map(|x| expand_trait_consts(prog, x, left)).collect::<Vec<_>>();
    let one = |xs: Vec<Expr>| Box::new(xs.into_iter().next().unwrap());
    let mut boxed = |x: &Expr| one(all(std::slice::from_ref(x)));
    match e {
        Expr::Paren(x) => Expr::Paren(boxed(x)),
        Expr::Ref(false, x) => Expr::Ref(false, boxed(x)),
        Expr::Unary(op, x, at) => Expr::Unary(op.clone(), boxed(x), *at),
        Expr::Binary(op, a, b, at) => Expr::Binary(op.clone(), boxed(a), boxed(b), *at),
        Expr::Cast(x, ty) => Expr::Cast(boxed(x), ty.clone()),
        Expr::Field(x, name, at) => Expr::Field(boxed(x), name.clone(), *at),
        Expr::Index(x, i, at) => Expr::Index(boxed(x), boxed(i), *at),
        Expr::Repeat(x, n) => Expr::Repeat(boxed(x), n.clone()),
        Expr::MethodCall(x, name, types, args, at) => Expr::MethodCall(boxed(x), name.clone(), types.clone(), all(args), *at),
        Expr::Call(f, args) => Expr::Call(f.clone(), all(args)),
        Expr::Tuple(xs) => Expr::Tuple(all(xs)),
        Expr::Array(xs) => Expr::Array(all(xs)),
        Expr::Struct(name, fields, None) => {
            Expr::Struct(name.clone(), fields.iter().map(|(field, x)| (field.clone(), *boxed(x))).collect(), None)
        }
        Expr::Path(q, p) if *left > 0 => {
            let Some(constant) = prog.any_trait_const_of_path(q.as_deref(), p, &crate::program::TyEnv::default(), None) else { return e.clone() };
            let Some(source) = prog.trait_const_closed(&constant).and_then(|source| crate::parse::parse_expr(&source).ok()) else { return e.clone() };
            *left -= 1;
            let value = Expr::Paren(Box::new(expand_trait_consts(prog, &source, left)));
            match constant.value_ty {
                Some(ty) if ty.is_int() && let Some(ty) = type_named(&prog.tn(ty)) => Expr::Cast(Box::new(value), Box::new(ty)),
                Some(Ty::F32) => single_literals(&value),
                _ => value,
            }
        }
        _ => e.clone(),
    }
}

/// The pointer a chain of casts to raw pointers starts from: `P` of `(P as *const U) as *const T`; None without one
fn raw_pointer_cast_source(e: &Expr) -> Option<&Expr> {
    let Expr::Cast(source, target) = strip_parens(e) else { return None };
    if !matches!(target.as_ref(), crate::parse::Ty::Ptr(..)) {
        return None;
    }
    let mut source: &Expr = source;
    while let Expr::Cast(inner, target) = strip_parens(source) && matches!(target.as_ref(), crate::parse::Ty::Ptr(..)) {
        source = inner;
    }
    Some(strip_parens(source))
}

/// Follow copies of references between statics, retaining the allocation
/// that owns the value. Each dereference selects one nested allocation.
pub fn copied_static_ref(prog: &Program, expr: &Expr, ty: Ty) -> Option<(u32, usize, i64, DataVal)> {
    if !matches!(ty, Ty::Ref(..)) {
        return None;
    }
    fn source(prog: &Program, mut e: &Expr) -> Option<(u32, usize)> {
        let mut steps = 0;
        loop {
            match strip_parens(e) {
                Expr::Block(None, _, b) if let [crate::parse::Stmt::Expr(x, false)] = b.stmts.as_slice() => e = x,
                Expr::Unary(op, x, _) if op == "*" => {
                    steps += 1;
                    e = x;
                }
                Expr::Path(None, path) => {
                    let (ci, _) = const_path(prog, None, path)?;
                    return prog.consts[ci as usize].stat.map(|_| (ci, steps));
                }
                _ => return None,
            }
        }
    }
    // Projecting either half of an immutable static slice reuses the
    // original allocation. Only the data offset and slice length change.
    let split = match strip_parens(expr) {
        Expr::Field(call, field, _) if matches!(ty, Ty::Ref(false, Ty::Slice(_)))
            && matches!(field.as_str(), "0" | "1")
            && let Expr::MethodCall(base, method, types, args, _) = strip_parens(call)
            && method == "split_at" && types.is_empty() && let [index] = args.as_slice() =>
            Some((base.as_ref(), index, field == "1")),
        _ => None,
    };
    let (mut ci, mut steps) = source(prog, split.map_or(expr, |s| s.0))?;
    let original = ci;
    for _ in 0..64 {
        let c = &prog.consts[ci as usize];
        let mut referent = c.ty;
        for _ in 0..steps {
            let Ty::Ref(_, inner) = referent else { return None };
            referent = *inner;
        }
        if referent != ty { return None; }
        let init = crate::parse::parse_expr(&c.expr).ok()?;
        if let Some((next, extra)) = source(prog, &init) {
            ci = next;
            steps += extra;
            continue;
        }
        let mut value = eval(prog, &init, c.ty).ok()?;
        for _ in 0..steps {
            if value.relocs.len() != 1 { return None; }
            let (0, DRef::Anon(inner)) = value.relocs.pop()? else { return None };
            value = inner;
        }
        if !matches!(value.relocs.as_slice(), [(0, DRef::Anon(_))]) { return None; }
        let mut offset = 0;
        if let Some((_, index, suffix)) = split {
            let Ty::Ref(false, Ty::Slice(element)) = ty else { return None };
            let word = prog.pointer_size();
            let mut bytes = [0; 8];
            bytes.get_mut(..word as usize)?.copy_from_slice(value.bytes.get(word as usize..2 * word as usize)?);
            let len = u64::from_le_bytes(bytes);
            let length = |e: &Expr| matches!(strip_parens(e), Expr::MethodCall(base, name, types, args, _)
                if name == "len" && types.is_empty() && args.is_empty() && source(prog, base) == Some((original, 0)));
            let mut index = index.clone();
            if let Expr::Binary(_, lhs, _, _) = &mut index && length(lhs) {
                **lhs = crate::program::typed_lit(len.into(), It::of_ty(Ty::Usize), Default::default());
            }
            let mid = if length(&index) { len } else { u64::try_from(prog.eval_const_as(&index, Ty::Usize).ok()?).ok()? };
            let rest = len.checked_sub(mid)?;
            if suffix {
                offset = i64::try_from(mid.checked_mul(prog.size_align(**element).0.into())?).ok()?;
            }
            put_int(&mut value, word, word, if suffix { rest } else { mid }.into());
        }
        return Some((ci, steps, offset, value));
    }
    None
}

/// Finds a named static's field without materializing a separate copy of it.
pub fn static_place(prog: &Program, e: &Expr) -> Option<(u32, Ty, u32)> {
    match e {
        Expr::Path(None, p) => {
            let ci = *prog.const_index.get(ident(p)?)?;
            let c = &prog.consts[ci as usize];
            c.stat.map(|_| (ci, c.ty, 0))
        }
        Expr::Paren(x) => static_place(prog, x),
        Expr::Field(base, field, _) => {
            let (ci, Ty::Struct(sid), base_offset) = static_place(prog, base)? else { return None };
            let (ty, field_offset) = prog.field(sid, field)?;
            Some((ci, ty, base_offset.checked_add(field_offset)?))
        }
        _ => None,
    }
}

/// `Type::NAME`: the associated const of that name of the named type (by the name the program keeps it under, not
/// `Self::NAME`, a type parameter's or one of a type with arguments, whose value depends on where it is read), unless
/// more impls have one of the name (Program::const_group). Its index and name
pub(crate) fn assoc_const<'a>(prog: &'a Program, p: &Path) -> Option<(u32, &'a str)> {
    let [ty, name] = &p.segs[..] else { return None };
    if p.global || ty.name == "Self" || !ty.args.is_empty() || !name.args.is_empty() || ty.fn_args.is_some() || name.fn_args.is_some() {
        return None;
    }
    let (key, &ci) = prog.const_index.get_key_value(format!("{}::{}", ty.name, name.name).as_str())?;
    let c = &prog.consts[ci as usize];
    // Promotion already supplies the concrete value type. It is the initializer
    // that must be independent of the impl's type parameters.
    let init_uses_params = prog.const_generics.get(&ci).is_some_and(|decl| decl.init_uses_params);
    (c.stat.is_none() && !prog.const_group.contains_key(&ci) && !init_uses_params).then_some((ci, key.as_str()))
}

/// A generic associated constant whose initializer delegates to its own const constructor.
#[cold]
fn assoc_const_constructor(prog: &Program, path: &Path, ty: Ty) -> Option<R<Expr>> {
    let Ty::Struct(instance) = ty else { return None };
    let [owner, member] = path.segs.as_slice() else { return None };
    if path.global || !member.args.is_empty() || owner.fn_args.is_some() || member.fn_args.is_some() || prog.has_param(ty) {
        return None;
    }
    let base = prog.base_of(instance);
    if prog.struct_index.get(&owner.name) != Some(&base)
        || !owner.args.is_empty() && prog.path_self(path, &crate::program::TyEnv::default()) != Some(ty)
    {
        return None;
    }
    let index = *prog.const_index.get(&format!("{}::{}", owner.name, member.name))?;
    if prog.const_group.contains_key(&index) {
        return None;
    }
    let decl = prog.const_generics.get(&index)?;
    let constructor = decl.constructor?;
    let mut arguments = vec![None; decl.params.len()];
    if !prog.match_ty_exact(decl.self_ty, ty, &mut arguments) || !prog.impl_sized_args_fit(constructor, &arguments)
        || !prog.impl_bounds_hold(constructor, ty)
    {
        return None;
    }
    let constant = &prog.consts[index as usize];
    Some(prog.const_initializer(&constant.name, &constant.expr))
}

/// `<Type as Trait>::NAME` of a named type (`<RawMutex as lock_api::RawMutex>::INIT`): the trait impl's const, under
/// its qualified name where an inherent const took the plain one, else under `Type::NAME`, as eval_const_int reads it.
/// Its index and name
pub(crate) fn qualified_assoc_const<'a>(prog: &'a Program, q: &crate::parse::Ty, p: &Path) -> Option<(u32, &'a str)> {
    let crate::parse::Ty::Path(None, tp) = q else { return None };
    let [ty] = &tp.segs[..] else { return None };
    let [.., tr, name] = &p.segs[..] else { return None };
    if tp.global || ty.name == "Self" || !ty.args.is_empty() || ty.fn_args.is_some() || !name.args.is_empty() || name.fn_args.is_some() {
        return None;
    }
    // (a trait with parameters has a constant for each of its arguments, which this index does not tell apart: of
    // those, one whose initializer is the same wherever it is read)
    if !prog.param_trait_consts.is_empty() && prog.param_trait_consts.contains_key(&tr.name) && !prog.trait_parameters(&tr.name).is_empty() {
        let found = prog.trait_const_of_path(Some(q), p, &crate::program::TyEnv::default(), None)?;
        let constant = &prog.consts[found.index as usize];
        let free = !crate::program::names_word(&constant.expr, "Self") && !found.params.iter().any(|(name, _)| crate::program::names_word(&constant.expr, name));
        return free.then_some((found.index, constant.name.as_str()));
    }
    let qualified = format!("{} as {}::{}", ty.name, tr.name, name.name);
    let plain = format!("{}::{}", ty.name, name.name);
    let (key, &ci) = prog.const_index.get_key_value(qualified.as_str())
        .or_else(|| prog.const_index.get_key_value(plain.as_str()).filter(|(_, ci)| !prog.const_group.contains_key(ci)))?;
    let init_uses_params = prog.const_generics.get(&ci).is_some_and(|decl| decl.init_uses_params);
    (prog.consts[ci as usize].stat.is_none() && !init_uses_params).then_some((ci, key.as_str()))
}

/// A literal's text as bytes, each CR LF a LF: rustc reads a source file with its line ends normalized, so a string that
/// spans a line of a CRLF file holds a `\n` (`include_str!` reads the file as it is)
pub use crate::lit::str_lit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConstStringKind {
    Str,
    ByteArray,
    ByteSlice,
}

/// Evaluate a string or byte string through literal and constant initializers.
pub(crate) fn const_string_bytes(prog: &Program, e: &Expr, depth: u32) -> Option<(ConstStringKind, Vec<u8>)> {
    use ConstStringKind::{ByteArray, ByteSlice, Str};
    if depth > 64 {
        return None;
    }
    match e {
        Expr::Lit(text, _) => str_lit(text).map(|(byte, contents)| (if byte { ByteArray } else { Str }, contents)),
        Expr::Macro(path, group, _) => crate::macro_text::lit_macro_text(path.literal_macro_name()?, group)
            .ok().map(|text| (Str, text.into_bytes())),
        Expr::Paren(e) => const_string_bytes(prog, e, depth + 1),
        Expr::Block(None, _, block) | Expr::Const(block) => {
            let [crate::parse::Stmt::Expr(tail, false)] = block.stmts.as_slice() else { return None };
            const_string_bytes(prog, tail, depth + 1)
        }
        Expr::Ref(false, e) => {
            let mut initializer = e.as_ref();
            while let Expr::Paren(inner) = initializer {
                initializer = inner;
            }
            let converted;
            let values = if let Expr::Array(values) = initializer {
                values
            } else {
                converted = const_destructured_array(prog, initializer, depth + 1).ok()?;
                &converted
            };
            let contents = values.iter().map(|value| {
                let value = prog.typed_const_argument(value, It::U8, depth + 1, "expected a byte", None).ok()?;
                u8::try_from(value).ok()
            }).collect::<Option<Vec<_>>>()?;
            Some((ByteArray, contents))
        }
        // (of a trait's constant: its type is not looked at, as its expression is all there is)
        Expr::Path(q, path) if const_path(prog, q.as_deref(), path).is_none() && path.segs.len() + usize::from(q.is_some()) > 1 => {
            const_string_bytes(prog, &any_trait_const_value(prog, q.as_deref(), path)?, depth + 1)
        }
        Expr::Field(..) | Expr::Index(..) => const_string_bytes(prog, &const_part(prog, e, depth + 1)?, depth + 1),
        Expr::Path(None, path) => {
            let id = ident(path).and_then(|name| prog.const_index.get(name).copied())
                .or_else(|| assoc_const(prog, path).map(|(id, _)| id))?;
            let constant = &prog.consts[id as usize];
            if constant.stat.is_some() {
                return None;
            }
            let kind = match constant.ty {
                Ty::Ref(false, Ty::Str) => Str,
                Ty::Ref(false, Ty::Array(Ty::U8, _)) => ByteArray,
                Ty::Ref(false, Ty::Slice(Ty::U8)) => ByteSlice,
                Ty::Unit => {
                    // Array lengths can refer to constants before their types have been resolved.
                    let TySyn::Ref(false, inner) = prog.early_syn.get(&id)? else { return None };
                    match &**inner {
                        TySyn::Str => Str,
                        TySyn::Array(elem, _) if matches!(&**elem, TySyn::Prim(Ty::U8)) => ByteArray,
                        TySyn::Slice(elem) if matches!(&**elem, TySyn::Prim(Ty::U8)) => ByteSlice,
                        _ => return None,
                    }
                }
                _ => return None,
            };
            let initializer = crate::parse::parse_expr(&constant.expr).ok()?;
            let (inferred, contents) = const_string_bytes(prog, &initializer, depth + 1)?;
            (kind == inferred || (kind == ByteSlice && inferred == ByteArray)).then_some((kind, contents))
        }
        Expr::MethodCall(receiver, name, types, args, _) if name == "as_bytes" && types.is_empty() && args.is_empty() => {
            let (kind, contents) = const_string_bytes(prog, receiver, depth + 1)?;
            (kind == Str).then_some((ByteSlice, contents))
        }
        Expr::MethodCall(receiver, name, types, args, _) if name == "as_slice" && types.is_empty() && args.is_empty() => {
            let array = prog.const_ty_of(receiver)?;
            if !matches!(array, Ty::Array(Ty::U8, _)) || !const_array_field_source(prog, receiver) {
                return None;
            }
            let data = eval_at(prog, receiver, array, depth + 1).ok()?;
            data.relocs.is_empty().then_some((ByteSlice, data.bytes))
        }
        Expr::MethodCall(receiver, name, types, args, _) if types.is_empty() && args.is_empty() => {
            let Expr::Path(None, path) = strip_parens(receiver) else { return None };
            if prog.const_unit_variant(path).is_none() {
                let constant = &prog.consts[*prog.const_index.get(ident(path)?)? as usize];
                if constant.stat.is_some() || !matches!(constant.ty, Ty::Struct(_)) {
                    return None;
                }
            }
            let (tail, result) = expand_const_view(prog, receiver, name, depth + 1)?.ok()?;
            if !matches!(result, Ty::Ref(false, Ty::Str)) {
                return None;
            }
            let tail = match strip_parens(&tail) {
                Expr::Match(subject, arms) => const_enum_match(prog, subject, arms, None, depth + 1)?.ok()?,
                _ => tail,
            };
            let (kind, contents) = const_string_bytes(prog, &tail, depth + 1)?;
            (kind == Str).then_some((kind, contents))
        }
        Expr::Call(function, args) if let (Expr::Path(None, path), [bytes]) = (strip_parens(function), args.as_slice()) => {
            let [.., owner, function] = path.segs.as_slice() else { return None };
            if owner.name != "str" || function.name != "from_utf8_unchecked"
                || path.segs.iter().any(|part| !part.args.is_empty())
                || !matches!(path.segs.len(), 2) && !(path.segs.len() == 3 && matches!(path.segs[0].name.as_str(), "core" | "std"))
                || prog.fn_by_p(&crate::program::PPath::of(path), None).is_some_and(|id| {
                    prog.item_of[id as usize].is_some_and(|item| item < prog.prelude_from)
                })
            {
                return None;
            }
            let (kind, contents) = const_string_bytes(prog, bytes, depth + 1)?;
            (kind != Str && std::str::from_utf8(&contents).is_ok()).then_some((Str, contents))
        }
        _ => None,
    }
}

/// The text of an evaluated `&str`: its (pointer, length) pair pointing at the start of anonymous data.
fn const_str_text(data: &DataVal) -> Option<String> {
    let [(0, DRef::Anon(contents))] = data.relocs.as_slice() else { return None };
    if data.bytes.get(..8)?.iter().any(|&byte| byte != 0) {
        return None;
    }
    let len = usize::try_from(u64::from_le_bytes(data.bytes.get(8..16)?.try_into().ok()?)).ok()?;
    String::from_utf8(contents.bytes.get(..len)?.to_vec()).ok()
}

/// A value whose array bytes can be copied into the anonymous data of a string constant.
fn const_array_field_source(prog: &Program, e: &Expr) -> bool {
    let mut base = strip_parens(e);
    while let Expr::Field(value, _, _) = base {
        base = strip_parens(value);
    }
    let Expr::Path(None, path) = base else { return false };
    ident(path).and_then(|name| prog.const_index.get(name)).is_some_and(|&index| {
        let constant = &prog.consts[index as usize];
        constant.stat.is_none() && !matches!(constant.ty, Ty::Ref(..))
    })
}

/// Resolve the type of a standard `needs_drop::<T>()` call in a data initializer.
fn needs_drop_type(prog: &Program, e: &Expr) -> Option<Ty> {
    let Expr::Call(callee, args) = e else { return None };
    let Expr::Path(None, path) = &**callee else { return None };
    let name = path.segs.last()?;
    if name.name != "needs_drop" || !args.is_empty() {
        return None;
    }
    let standard_path = match path.segs.as_slice() {
        [_] => !path.global,
        [module, _] => !path.global && module.name == "mem",
        [root, module, _] => matches!(root.name.as_str(), "core" | "std") && module.name == "mem",
        _ => false,
    };
    if !standard_path || prog.fn_by_p(&crate::program::PPath::of(path), None).is_some() {
        return None;
    }
    let [crate::parse::GArg::Ty(ty)] = name.args.as_slice() else { return None };
    prog.resolve(&crate::ast_types::tysyn(ty, None).ok()?).ok()
}

/// A dangling NonNull is a non-null, aligned address with no allocation.
/// In a zero-length slice it must survive the round trip through the data
/// section, including when the constructor's type comes from the destination.
pub fn empty_slice_address(prog: &Program, expr: &Expr, ty: Ty, depth: u32) -> Option<u32> {
    if depth > 32 { return None; }
    let mut e = strip_parens(expr);
    let mut unsafe_block = false;
    while let Expr::Block(None, is_unsafe, block) = e
        && let [crate::parse::Stmt::Expr(tail, false)] = block.stmts.as_slice()
    {
        unsafe_block |= *is_unsafe;
        e = strip_parens(tail);
    }
    if let Expr::Path(None, path) = e {
        let (id, _) = const_path(prog, None, path)?;
        let c = &prog.consts[id as usize];
        if c.stat.is_some() || c.ty != ty { return None; }
        return empty_slice_address(prog, &crate::parse::parse_expr(&c.expr).ok()?, ty, depth + 1);
    }
    let arg_matches = |seg: &crate::parse::Seg, element: Ty| match seg.args.as_slice() {
        [] => true,
        [crate::parse::GArg::Ty(t)] => crate::ast_types::tysyn(t, None).and_then(|syn| prog.resolve(&syn)).ok() == Some(element),
        _ => false,
    };
    let (call, element, pointer) = match (e, ty) {
        (Expr::MethodCall(recv, name, generics, args, _), Ty::Ptr(_, element))
            if name == "as_ptr" && generics.is_empty() && args.is_empty() => (strip_parens(recv), *element, true),
        (_, Ty::Ref(false, Ty::Slice(element))) => (e, **element, false),
        _ => return None,
    };
    let Expr::Call(f, args) = call else { return None };
    let Expr::Path(None, path) = strip_parens(f) else { return None };
    let method = path.segs.last()?;
    if method.name == "dangling" && pointer && args.is_empty() && method.args.is_empty() {
        let owner = match path.segs.as_slice() {
            [owner, _] if !path.global => owner,
            [m, owner, _] if m.name == "ptr" => owner,
            [root, m, owner, _] if matches!(root.name.as_str(), "core" | "std") && m.name == "ptr" => owner,
            _ => return None,
        };
        let id = *prog.struct_index.get("NonNull")?;
        if owner.name == "NonNull" && prog.is_prelude_struct(id) && arg_matches(owner, element)
            && !element.is_unsized() && !prog.has_param(element)
        {
            return Some(prog.size_align(element).1);
        }
        return None;
    }
    if !unsafe_block || method.name != "from_raw_parts" || matches!(ty, Ty::Ptr(true, _)) || !arg_matches(method, element) {
        return None;
    }
    match path.segs.as_slice() {
        [_] if !path.global && !prog.index.contains_key("from_raw_parts") => {}
        [m, _] if m.name == "slice" => {}
        [root, m, _] if matches!(root.name.as_str(), "core" | "std") && m.name == "slice" => {}
        _ => return None,
    }
    if prog.fn_by_p(&crate::program::PPath::of(path), None).is_some_and(|id| prog.is_user_fn(id)) { return None; }
    let [ptr, len] = args.as_slice() else { return None };
    if prog.eval_const_as(len, Ty::Usize).ok()? != 0 { return None; }
    empty_slice_address(prog, ptr, Ty::Ptr(false, crate::types::intern(element)), depth + 1)
}

/// A static slice made from a byte buffer can carry the buffer's address and the requested element count.
fn const_slice_from_byte_parts(prog: &Program, e: &Expr, element: Ty, depth: u32) -> Option<R<(Vec<u8>, usize)>> {
    let Expr::Call(function, args) = strip_parens(e) else { return None };
    let Expr::Path(None, path) = strip_parens(function) else { return None };
    let [root, module, method] = path.segs.as_slice() else { return None };
    if !matches!(root.name.as_str(), "core" | "std") || module.name != "slice" || method.name != "from_raw_parts"
        || path.segs.iter().any(|part| !part.args.is_empty())
        || prog.fn_by_p(&crate::program::PPath::of(path), None).is_some_and(|id| {
            prog.item_of[id as usize].is_some_and(|item| item < prog.prelude_from)
        })
    {
        return None;
    }
    let [pointer, length] = args.as_slice() else { return None };
    let (pointer, pointee) = match strip_parens(pointer) {
        Expr::Cast(pointer, target) => {
            let pointee = match target.as_ref() {
                crate::parse::Ty::Ptr(false, pointee) => Some(pointee.as_ref()),
                _ => None,
            };
            (strip_parens(pointer), pointee)
        }
        Expr::MethodCall(pointer, method, types, args, _) if method == "cast" && args.is_empty() => {
            let [crate::parse::GArg::Ty(pointee)] = types.as_slice() else { return None };
            if prog.resolve(&crate::ast_types::tysyn(pointee, None).ok()?).ok()? != element {
                return None;
            }
            (strip_parens(pointer), Some(pointee))
        }
        pointer => (pointer, None),
    };
    let Expr::MethodCall(source, method, types, arguments, _) = pointer else { return None };
    if method != "as_ptr" || !types.is_empty() || !arguments.is_empty() {
        return None;
    }
    let (kind, bytes) = const_string_bytes(prog, source, depth + 1)?;
    if kind == ConstStringKind::Str {
        return None;
    }
    let (width, alignment) = prog.size_align(element);
    let plain_bytes = match element {
        Ty::U8 | Ty::I8 | Ty::Array(Ty::U8, _) => true,
        Ty::Struct(id) => {
            let record = &prog.structs[id as usize];
            !record.is_enum && prog.implements(element, "Copy") && match record.fields.as_slice() {
                [(_, Ty::U8 | Ty::I8, 0)] => width == 1,
                [(_, Ty::Array(Ty::U8, size), 0)] => *size == width,
                _ => false,
            }
        }
        _ => false,
    };
    Some((|| {
        if alignment != 1 || width == 0 || !plain_bytes {
            return Err("unsupported element layout for a slice of constant bytes".into());
        }
        let len = match prog.eval_const(length, depth + 1) {
            Ok(len) => usize::try_from(len).map_err(|_| "invalid constant slice length")?,
            Err(_) if let Some(len) = const_byte_slice_len(prog, length, depth + 1) => len,
            Err(original) => {
                let Expr::Binary(divide, length, size, _) = strip_parens(length) else { return Err(original) };
                let Expr::MethodCall(len_source, len, len_types, len_args, _) = strip_parens(length) else { return Err(original) };
                let Expr::Call(size_of, size_args) = strip_parens(size) else { return Err(original) };
                let Expr::Path(None, size_path) = strip_parens(size_of) else { return Err(original) };
                let Some(pointee) = pointee else { return Err(original) };
                let Some(method) = size_path.segs.last() else { return Err(original) };
                let [crate::parse::GArg::Ty(written)] = method.args.as_slice() else { return Err(original) };
                let prefix = &size_path.segs[..size_path.segs.len() - 1];
                let standard_size = match prefix {
                    [] => !size_path.global,
                    [root, module] => matches!(root.name.as_str(), "core" | "std") && module.name == "mem",
                    _ => false,
                };
                if divide != "/" || len != "len" || !len_types.is_empty() || !len_args.is_empty() || !size_args.is_empty()
                    || !standard_size || method.name != "size_of"
                    || prog.fn_by_p(&crate::program::PPath::of(size_path), None).is_some_and(|id| {
                        prog.item_of[id as usize].is_some_and(|item| item < prog.prelude_from)
                    })
                    || crate::ast_types::tysyn(pointee, None)? != crate::ast_types::tysyn(written, None)?
                {
                    return Err(original);
                }
                let (_, length) = const_string_bytes(prog, len_source, depth + 1).ok_or(original)?;
                length.len() / width as usize
            }
        };
        if len.checked_mul(width as usize).is_none_or(|size| size > bytes.len()) {
            return Err("constant slice exceeds its backing byte buffer".into());
        }
        Ok((bytes, len))
    })())
}

fn const_byte_slice_len(prog: &Program, expr: &Expr, depth: u32) -> Option<usize> {
    let Expr::MethodCall(source, method, types, args, _) = strip_parens(expr) else { return None };
    if method != "len" || !types.is_empty() || !args.is_empty() {
        return None;
    }
    let (kind, bytes) = const_string_bytes(prog, source, depth + 1)?;
    let array = Ty::Array(crate::types::intern(Ty::U8), u32::try_from(bytes.len()).ok()?);
    (kind == ConstStringKind::ByteArray && prog.prim_self_method(array, "len").is_none()).then_some(bytes.len())
}

/// Read a byte array through a cast to equally sized, explicitly represented enum elements.
fn const_byte_enum_array(prog: &Program, pointer: &Expr, ty: Ty, depth: u32) -> Option<R<Vec<u8>>> {
    use crate::parse::Ty as PTy;
    let Ty::Array(element, len) = ty else { return None };
    let Ty::Struct(sid) = *element else { return None };
    let def = &prog.structs[sid as usize];
    if !def.is_enum || def.size != 1 || def.align != 1 || prog.reprs.get(&def.name) != Some(&Ty::U8)
        || def.variants.iter().any(|variant| !variant.fields.is_empty()) || !prog.implements(*element, "Copy")
    {
        return None;
    }
    let Expr::Cast(source, target) = strip_parens(pointer) else { return None };
    let Expr::Cast(source, from) = strip_parens(source) else { return None };
    let bytes = match strip_parens(source) {
        Expr::Ref(false, bytes) => bytes.as_ref(),
        literal @ Expr::Lit(text, _) if str_lit(text).is_some_and(|(byte, _)| byte) => literal,
        _ => return None,
    };
    let ptr = |written: &PTy, expected| {
        let PTy::Ptr(false, array) = written else { return false };
        crate::ast_types::tysyn(array, None).ok().and_then(|array| prog.resolve(&array).ok()) == Some(expected)
    };
    let source_ty = Ty::Array(crate::types::intern(Ty::U8), len);
    if !ptr(from, source_ty) || !ptr(target, ty) {
        return None;
    }
    Some((|| {
        let value = eval_at(prog, bytes, source_ty, depth)?;
        if value.bytes.iter().any(|&byte| !def.variants.iter().any(|variant| variant.discr == i128::from(byte))) {
            return Err("invalid enum discriminant in a constant (E0080)".into());
        }
        Ok(value.bytes)
    })())
}

fn const_variant(prog: &Program, sid: u32, path: &Path) -> Option<usize> {
    if PROMOTING_REFERENCE.get() {
        let normalized = crate::program::PPath::of(path);
        let (owner, variant) = prog.variant_by_p(&normalized, None)?;
        return (prog.base_of(owner) == prog.base_of(sid) && prog.fn_by_p(&normalized, None).is_none()).then_some(variant);
    }
    let name = &path.segs.last()?.name;
    prog.structs[sid as usize].variants.iter().position(|variant| variant.name == *name)
}

/// Peel transparent blocks when following the value stored in a constant.
fn const_tail(mut e: &Expr) -> &Expr {
    loop {
        e = match e {
            Expr::Paren(inner) => inner,
            Expr::Block(_, _, b) | Expr::Const(b) => match b.stmts.last() {
                Some(crate::parse::Stmt::Expr(inner, false)) => inner,
                _ => return e,
            },
            _ => return e,
        };
    }
}

/// Follow references across casts that erase the lifetime of the source.
/// Keep this separate from the ordinary borrow error. These expressions
/// are well typed, but the destination has no live allocation after CTFE.
fn invalid_const_ref(prog: &Program, e: &Expr) -> Option<&'static str> {
    use crate::parse::{Stmt, Pat, Ty as PTy};
    let transmuted_value = |expr| transmute_input(prog, const_tail(expr)).map(|(_, value)| value);
    if let Some(Expr::Ref(_, value)) = transmuted_value(e)
        && let Expr::Block(_, _, b) = &**value
        && let Expr::Path(None, p) = const_tail(value)
        && let [local] = p.segs.as_slice()
        && b.stmts.iter().any(|s| matches!(s, Stmt::Let(Pat::Ident(_, _, n, _), ..) if *n == local.name))
    {
        return Some("encountered a dangling reference to a temporary");
    }
    // A union can reinterpret a short reference as one with static lifetime.
    if let Expr::Block(_, _, b) | Expr::Const(b) = e
        && let Expr::Field(base, read, _) = const_tail(e)
        && let Expr::Struct(path, fields, None) = &**base
        && path.segs.last().is_some_and(|s| prog.unions.contains(&s.name))
        && let [(written, Expr::Ref(_, value))] = fields.as_slice()
        && written != read
        && let Expr::Path(None, p) = &**value
        && let [local] = p.segs.as_slice()
        && b.stmts.iter().any(|s| matches!(s, Stmt::Let(Pat::Ident(_, _, n, _), ..) if *n == local.name))
    {
        return Some("encountered a dangling reference to a local");
    }
    // A transmute to a reference requires a non-null address even when
    // the reference is only used in a closure environment.
    if let Expr::Ref(_, inner) = const_tail(e)
        && let Expr::Block(_, _, b) = &**inner
    {
        for stmt in &b.stmts {
            if let Stmt::Let(_, Some(PTy::Ref(..)), Some(init), ..) = stmt
                && let Some(arg @ Expr::Lit(..)) = transmuted_value(init)
                && prog.eval_const_as(arg, Ty::Usize).ok() == Some(0)
            {
                return Some("encountered a null reference");
            }
        }
    }
    None
}


/// Invalid storage reached from an initializer, even if it is never read by a function.
pub fn invalid_const_storage(prog: &Program, e: &Expr, target: Ty) -> Option<String> {
    // A trait object's metadata needs a real vtable pointer. A
    // reference to an integer array cannot provide that provenance.
    if matches!(target, Ty::Ref(_, Ty::Dyn(_)))
        && let Some((_, source)) = transmute_input(prog, const_tail(e))
        && let Expr::Tuple(fields) = strip_parens(source)
        && let [_, Expr::Ref(_, metadata)] = fields.as_slice()
        && matches!(strip_parens(metadata), Expr::Array(_) | Expr::Repeat(..))
    {
        return Some("expected a vtable pointer for a trait object (E0080)".into());
    }
    // In const evaluation, a vtable pointer carries metadata provenance.
    // Reinterpreting it as a reference cannot provide storage for a
    // nonempty pointee. Use the byte offset, independent of field order.
    if let Ty::Struct(id) = target
        && !prog.unions.is_empty()
        && let Expr::Field(union, read, _) = const_tail(e)
        && let Expr::Struct(path, fields, None) = strip_parens(union)
        && path.segs.last().is_some_and(|s| prog.unions.contains(&s.name))
        && let [(written, source)] = fields.as_slice() && written != read
        && let Expr::Path(None, object) = strip_parens(source)
        && let [name] = object.segs.as_slice()
        && let Some(&index) = prog.const_index.get(&name.name)
        && matches!(prog.consts[index as usize].ty, Ty::Ref(_, Ty::Dyn(_)) | Ty::Ptr(_, Ty::Dyn(_)))
        && let record = &prog.structs[id as usize]
        && !record.is_enum && !prog.unions.contains(&prog.structs[prog.base_of(id) as usize].name)
        && let Some((field, _, _)) = record.fields.iter().find(|(_, ty, offset)| {
            *offset == prog.size_align(Ty::Usize).0 && matches!(ty, Ty::Ref(_, inner)
                if prog.known_size_align(**inner, 0).is_some_and(|(size, _)| size > 0))
        })
    {
        return Some(format!("constructing invalid value of type `{}`: dangling reference at .{field} (E0080)", prog.tn(target)));
    }
    // A two-word union representation of a slice still has to satisfy
    // the target's object size bound, even if nobody indexes the slice.
    if let Ty::Ref(_, Ty::Slice(element)) = target
        && let Expr::Field(union, _, _) = const_tail(e)
        && let Expr::Struct(path, fields, None) = strip_parens(union)
        && path.segs.last().is_some_and(|s| prog.unions.contains(&s.name))
        && let [(_, Expr::Struct(record, parts, None))] = fields.as_slice()
        && let Some(&id) = record.segs.last().and_then(|s| prog.struct_index.get(&s.name))
        && let [(_, Ty::Ptr(..), _), (len, Ty::Usize, _)] = prog.structs[id as usize].fields.as_slice()
        && let Some((_, length)) = parts.iter().find(|(name, _)| name == len)
        && let Ok(n) = prog.eval_const_as(length, Ty::Usize)
        && let Some((size, _)) = prog.known_size_align(**element, 0)
        && size != 0 && n > ((1i128 << (prog.size_align(Ty::Usize).0 * 8 - 1)) - 1) / i128::from(size)
    {
        return Some("slice is bigger than largest supported object (E0080)".into());
    }
    if matches!(target, Ty::Ref(..)) {
        let reason = invalid_const_ref(prog, e)?;
        return Some(format!("constructing invalid value of type `{}`: {reason} (E0080)", prog.tn(target)));
    }
    // A union initialized through a zero-sized field supplies no bytes to
    // a transmute into an integer array. Padding cannot initialize an integer.
    if let Ty::Array(element, len) = target
        && element.is_int() && len != 0 && !prog.unions.is_empty()
        && let Some((_, Expr::Array(values))) = transmute_input(prog, const_tail(e))
    {
        for (index, item) in values.iter().enumerate() {
            if let Expr::Struct(path, fields, None) = strip_parens(item)
                && path.segs.last().is_some_and(|s| prog.unions.contains(&s.name))
                && matches!(fields.as_slice(), [(_, Expr::Tuple(items))] if items.is_empty())
            {
                return Some(format!("constructing invalid value of type `{}`: encountered uninitialized memory from union element {index} (E0080)", prog.tn(target)));
            }
        }
    }
    None
}

fn transmute_input<'a>(prog: &Program, expr: &'a Expr) -> Option<(&'a crate::parse::Seg, &'a Expr)> {
    let Expr::Call(function, args) = strip_parens(expr) else { return None };
    let (Expr::Path(None, path), [source]) = (strip_parens(function), args.as_slice()) else { return None };
    let id = prog.fn_by_p(&crate::program::PPath::of(path), None)? as usize;
    (prog.names[id] == "__core_transmute" && prog.item_of[id].is_some_and(|item| item >= prog.prelude_from))
        .then_some((path.segs.last()?, source))
}

fn written_type(prog: &Program, ty: &crate::parse::Ty) -> Option<Ty> {
    prog.resolve(&crate::ast_types::tysyn(ty, None).ok()?).ok()
}

fn const_union_initializer(prog: &Program, expr: &Expr, depth: u32) -> Option<Expr> {
    if depth > 32 {
        return None;
    }
    match strip_parens(expr) {
        expr @ Expr::Struct(_, _, None) => Some(expr.clone()),
        Expr::Block(None, _, block) => match block.stmts.as_slice() {
            [crate::parse::Stmt::Expr(value, false)] => const_union_initializer(prog, value, depth + 1),
            _ => None,
        },
        Expr::Path(None, path) => {
            let name = ident(path).map(str::to_owned).or_else(|| prog.module_const(path))?;
            let def = &prog.consts[*prog.const_index.get(&name)? as usize];
            if def.stat.is_some() {
                return None;
            }
            const_union_initializer(prog, &crate::parse::parse_expr(&def.expr).ok()?, depth + 1)
        }
        _ => None,
    }
}

/// Diagnose a scalar read from a different field of a union with a known initializer.
/// Scalar writes cover their own representation. The rest of the union is uninitialized.
#[cold]
pub fn invalid_const_union_read(prog: &Program, base: &Expr, field: &str, depth: u32) -> Option<String> {
    let Ty::Struct(sid) = prog.const_ty_of(base)? else { return None };
    if !prog.unions.contains(&prog.structs[prog.base_of(sid) as usize].name) {
        return None;
    }
    let (read, 0) = prog.field(sid, field)? else { return None };
    if !(read.is_int() || read.is_float() || matches!(read, Ty::Bool | Ty::Char)) {
        return None;
    }
    let read_width = prog.known_size_align(read, 0)?.0;
    let initializer = const_union_initializer(prog, base, depth)?;
    if prog.const_ty_of(&initializer) != Some(Ty::Struct(sid)) {
        return None;
    }
    let Expr::Struct(_, fields, None) = &initializer else { return None };
    let [(written, value)] = fields.as_slice() else { return None };
    if written == field {
        return None;
    }
    let (write, 0) = prog.field(sid, written)? else { return None };
    let write_width = prog.known_size_align(write, 0)?.0;
    let mut bytes = [0; 16];
    let mut pointer = false;
    match write {
        ty if ty.is_int() || matches!(ty, Ty::Bool | Ty::Char) => {
            let (raw, _) = prog.eval_t(value, depth + 1, It::of_ty(ty)).ok()?;
            let raw = if ty == Ty::Bool { i128::from(bool_from_bits(raw)) } else { raw };
            bytes = raw.to_le_bytes();
        }
        Ty::F32 => bytes[..4].copy_from_slice(&(eval_float(prog, value, Ty::F32, depth + 1).ok()? as f32).to_le_bytes()),
        Ty::F64 => bytes[..8].copy_from_slice(&eval_float(prog, value, Ty::F64, depth + 1).ok()?.to_le_bytes()),
        Ty::Unit if matches!(strip_parens(value), Expr::Tuple(values) if values.is_empty()) => {}
        Ty::Ref(..) => {
            let known_reference = match strip_parens(value) {
                Expr::Ref(_, referent) => {
                    matches!(strip_parens(referent), Expr::Lit(..))
                        || matches!(strip_parens(referent), Expr::Tuple(values) if values.is_empty())
                        || static_place(prog, referent).is_some()
                }
                Expr::Lit(text, _) => str_lit(text).is_some(),
                _ => false,
            };
            if !known_reference {
                return None;
            }
            let data = eval_at(prog, value, write, depth + 1).ok()?;
            pointer = data.relocs.iter().any(|(offset, _)| *offset < read_width);
            bytes.get_mut(..data.bytes.len())?.copy_from_slice(&data.bytes);
        }
        _ => return None,
    }
    if read_width > write_width {
        return Some("reading uninitialized memory in a union field (E0080)".into());
    }
    if pointer {
        return Some("unable to turn pointer into integer (E0080)".into());
    }
    bytes.get_mut(read_width as usize..)?.fill(0);
    invalid_scalar_bits(read, u128::from_le_bytes(bytes)).map(|message| format!("{message} (E0080)"))
}

fn invalid_scalar_bits(ty: Ty, bits: u128) -> Option<String> {
    match ty {
        Ty::Bool if bits > 1 => Some(format!(
            "constructing invalid value of type bool: encountered 0x{bits:02x}, but expected a boolean"
        )),
        Ty::Char if char::from_u32(bits as u32).is_none() => Some(format!(
            "constructing invalid value of type char: encountered 0x{bits:x}, but expected a valid unicode scalar"
        )),
        _ => None,
    }
}

fn transmute_integer_type(prog: &Program, expr: &Expr) -> Option<Ty> {
    use crate::lit::{Lit, lit};

    match strip_parens(expr) {
        Expr::Lit(text, _) => match lit(text)? {
            Lit::Int(literal) => {
                let suffix = literal.suffix();
                if suffix.is_empty() { Some(Ty::I32) } else { Ty::prim(suffix) }
            }
            Lit::Byte(_) => Some(Ty::U8),
            _ => None,
        },
        Expr::Unary(op, value, _) if op == "!" || op == "-" => transmute_integer_type(prog, value),
        Expr::Cast(_, ty) => written_type(prog, ty),
        Expr::Path(None, path) => {
            let &index = prog.const_index.get(ident(path)?)?;
            let c = &prog.consts[index as usize];
            c.stat.is_none().then_some(c.ty)
        }
        _ => None,
    }
}

/// Validate a constant transmute between an integer and a scalar with restricted values.
#[cold]
pub fn invalid_transmute_value(prog: &Program, expr: &Expr, target: Ty) -> Option<String> {
    use crate::parse::{GArg, expr_pos};

    let (callee, source) = transmute_input(prog, expr)?;
    let explicit = match callee.args.as_slice() {
        [] => None,
        [GArg::Ty(from), GArg::Ty(to)] if written_type(prog, to) == Some(target) => {
            Some(written_type(prog, from)?)
        }
        _ => return None,
    };
    let representation = match target {
        Ty::Bool => Ty::U8,
        Ty::Char => Ty::U32,
        Ty::Struct(id) => {
            let def = &prog.structs[id as usize];
            if !def.is_enum || def.variants.iter().any(|variant| !variant.fields.is_empty()) {
                return None;
            }
            *prog.reprs.get(&prog.structs[prog.base_of(id) as usize].name)?
        }
        integer if integer.is_int() => integer,
        _ => return None,
    };
    let width = prog.known_size_align(representation, 0)?.0;
    if !representation.is_int() || prog.known_size_align(target, 0)?.0 != width {
        return None;
    }

    let report = |message: String| {
        let pos = expr_pos(expr);
        let col = pos.col + 1;
        format!("{}:{col}:{}:{col}: {message} (E0080)", pos.line, pos.line)
    };
    if matches!(strip_parens(source), Expr::Ref(_, value) if transmute_integer_type(prog, value).is_some_and(Ty::is_int))
        && explicit.is_none_or(|from| matches!(from, Ty::Ref(_, _)))
        && prog.size_align(Ty::Usize).0 == width
    {
        return Some(report("unable to turn pointer into integer".to_owned()));
    }

    let from = explicit.or_else(|| transmute_integer_type(prog, source))?;
    if !from.is_int() || prog.known_size_align(from, 0)?.0 != width {
        return None;
    }
    let value = prog.eval_const_as(source, from).ok()?;
    let mask = u128::MAX >> (128 - 8 * width);
    let bits = value as u128 & mask;
    let message = match target {
        Ty::Struct(id) if !prog.structs[id as usize].variants.iter().any(|variant| (variant.discr as u128 & mask) == bits) => {
            format!("constructing invalid value of type `{}`: encountered 0x{bits:x}, but expected a valid enum tag", prog.tn(target))
        }
        _ => invalid_scalar_bits(target, bits)?,
    };
    Some(report(message))
}

/// Storage whose bytes may be uninitialized, including its alignment fields.
fn const_byte_storage(prog: &Program, ty: Ty, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match ty {
        Ty::Unit | Ty::Array(_, 0) => true,
        Ty::Array(Ty::Struct(sid), _) => {
            prog.struct_index.get("MaybeUninit") == Some(&prog.base_of(*sid))
                && prog.is_prelude_ty(Ty::Struct(*sid))
                && prog.structs[*sid as usize].args == [Ty::U8]
        }
        Ty::Struct(sid) => {
            let definition = &prog.structs[sid as usize];
            let base = &prog.structs[prog.base_of(sid) as usize];
            !definition.is_enum && !prog.unions.contains(&base.name)
                && definition.fields.iter().all(|(_, field, _)| const_byte_storage(prog, *field, depth + 1))
        }
        _ => false,
    }
}

/// The integer a constant's transmute of another constant gives: tracing-core's `const OFF_USIZE: usize =
/// unsafe { core::mem::transmute(LevelFilter::OFF) };`, which a static's initializer reads. None when the
/// initializer is no such transmute
#[cold]
pub fn const_transmute_int(prog: &Program, mut e: &Expr, ty: Ty, depth: u32) -> Option<R<i128>> {
    use crate::parse::GArg;

    if !ty.is_int() {
        return None;
    }
    loop {
        match e {
            Expr::Paren(inner) => e = inner,
            Expr::Block(None, _, b) if let [crate::parse::Stmt::Expr(inner, false)] = b.stmts.as_slice() => e = inner,
            _ => break,
        }
    }
    let (callee, source) = transmute_input(prog, e)?;
    let Expr::Path(qualifier, path) = strip_parens(source) else { return None };
    let (id, _) = const_path(prog, qualifier.as_deref(), path)?;
    let source_def = &prog.consts[id as usize];
    let source_ty = source_def.ty;
    match callee.args.as_slice() {
        [] => {}
        [GArg::Ty(from), GArg::Ty(to)] if written_type(prog, from) == Some(source_ty) && written_type(prog, to) == Some(ty) => {}
        _ => return None,
    }
    if source_def.stat.is_some() {
        return None;
    }
    let (source_size, _) = prog.known_size_align(source_ty, 0)?;
    let (target_size, _) = prog.known_size_align(ty, 0)?;
    if source_size != target_size {
        return Some(Err("cannot transmute between types of different sizes (E0512)".into()));
    }
    let value = match eval_at(prog, source, source_ty, depth + 1) {
        Ok(value) => value,
        Err(e) => return Some(Err(e)),
    };
    if !value.relocs.is_empty() {
        return Some(Err("unable to turn pointer into integer (E0080)".into()));
    }
    let bytes = value.bytes.get(..target_size as usize).filter(|bytes| bytes.len() <= 16)?;
    let fill = if ty.signed() && bytes.last().is_some_and(|byte| byte & 0x80 != 0) { 0xff } else { 0 };
    let mut word = [fill; 16];
    word[..bytes.len()].copy_from_slice(bytes);
    Some(Ok(i128::from_le_bytes(word)))
}

#[cold]
fn const_transmute_storage(prog: &Program, mut e: &Expr, target: Ty, depth: u32) -> Option<R<DataVal>> {
    loop {
        match e {
            Expr::Paren(inner) => e = inner,
            Expr::Block(None, _, b) if let [crate::parse::Stmt::Expr(inner, false)] = b.stmts.as_slice() => e = inner,
            _ => break,
        }
    }
    let (callee, source) = transmute_input(prog, e)?;
    if !callee.args.is_empty() || !const_byte_storage(prog, target, 0) {
        return None;
    }
    let constructor;
    let (source_ty, source) = if let Expr::Path(None, source_path) = strip_parens(source) {
        let source_def = &prog.consts[*prog.const_index.get(ident(source_path)?)? as usize];
        if source_def.stat.is_some() {
            return None;
        }
        (source_def.ty, source)
    } else {
        let (ty, path) = prog.const_callable_constructor(source, depth + 1)?;
        constructor = callable_constructor_body(prog, path, ty, depth + 1)?;
        (ty, &constructor)
    };
    let (source_size, _) = prog.known_size_align(source_ty, 0)?;
    let (target_size, _) = prog.known_size_align(target, 0)?;
    if source_size != target_size {
        return Some(Err("cannot transmute between types of different sizes (E0512)".into()));
    }
    Some(eval_at(prog, source, source_ty, depth + 1))
}

fn callable_constructor_body(prog: &Program, path: &Path, ty: Ty, depth: u32) -> Option<Expr> {
    let Ty::Struct(_) = ty else { return None };
    let name = prog.const_fn_name(path)?;
    let id = prog.fn_for_self_ty(*prog.index.get(name)?, ty);
    let signature = &prog.sigs[id as usize];
    let (parameters, body) = prog.const_fns.get(&prog.names[id as usize])?;
    if !signature.is_const || signature.is_unsafe || signature.impl_trait.is_some()
        || !signature.params.is_empty() || !parameters.is_empty()
    {
        return None;
    }
    let mut inferred = vec![None; signature.generics.len()];
    if !signature.self_ty.is_some_and(|owner| prog.match_ty_exact(owner, ty, &mut inferred))
        || !prog.impl_sized_args_fit(id, &inferred) || !prog.impl_bounds_hold(id, ty)
    {
        return None;
    }
    let inferred = inferred.into_iter().collect::<Option<Vec<_>>>()?;
    if prog.subst(signature.ret, &inferred) != ty {
        return None;
    }
    let bindings = signature.generics.iter().zip(inferred).filter_map(|((name, _), ty)| {
        let value = ty.const_argument_bits()?;
        Some((name.clone(), Expr::Lit(format!("{value}usize"), path.pos)))
    }).collect();
    inline_enum_const_fn(prog, parameters, body, &[], bindings, depth).ok()
}

fn write(prog: &Program, e: &Expr, ty: Ty, v: &mut DataVal, off: u32, depth: u32) -> R<()> {
    if depth > 64 {
        return Err("constant is too deeply nested".to_string());
    }
    if matches!(ty, Ty::Bool | Ty::Isize) && matches!(e, Expr::Block(None, true, _))
        && let Some(distance) = crate::const_pointer::difference(prog, e, ty)
    {
        put_int(v, off, prog.size_align(ty).0, distance);
        return Ok(());
    }
    if matches!(ty, Ty::Ptr(..) | Ty::Ref(false, Ty::Slice(_)))
        && let Some(addr) = empty_slice_address(prog, e, ty, depth)
    {
        put_int(v, off, prog.pointer_size(), i128::from(addr));
        return Ok(());
    }
    let mut e = e;
    // (parentheses, and a block of only its tail (`unsafe { &X }`): the expression inside)
    loop {
        match e {
            Expr::Paren(x) => e = x,
            Expr::Block(None, is_unsafe, b) if let [crate::parse::Stmt::Expr(x, false)] = b.stmts.as_slice() => {
                if *is_unsafe && matches!(ty, Ty::Unit | Ty::Array(..) | Ty::Struct(_))
                    && let Some(source) = const_transmute_storage(prog, x, ty, depth)
                {
                    let source = source?;
                    v.bytes[off as usize..off as usize + source.bytes.len()].copy_from_slice(&source.bytes);
                    v.relocs.extend(source.relocs.into_iter().map(|(at, target)| (off + at, target)));
                    return Ok(());
                }
                e = x;
            }
            _ => break,
        }
    }
    // (`<S as Tr<A>>::C`: what the impl for those arguments, or the trait, gives it)
    if let Expr::Path(q, p) = e
        && let Some(constant) = prog.trait_const_of_path(q.as_deref(), p, &crate::program::TyEnv::default(), None)
        && let Some(value) = trait_const_value(prog, &constant)
    {
        return write(prog, &value, ty, v, off, depth + 1);
    }
    // (a chain of a struct's builder-style const methods, `Style::new().bold().fg_color(Some(c))`: the struct literal
    // it builds)
    if let Ty::Struct(sid) = ty
        && matches!(e, Expr::MethodCall(..))
        && const_builder_ty(prog, e, depth + 1).is_some_and(|t| matches!(t, Ty::Struct(r) if prog.base_of(r) == prog.base_of(sid)))
        && let Some(Ok(record)) = const_builder_record(prog, e, depth + 1)
    {
        return write(prog, &record, ty, v, off, depth + 1);
    }
    if matches!(ty, Ty::Struct(_)) && matches!(e, Expr::MethodCall(_, _, _, args, _) if !args.is_empty())
        && let Some(record) = prog.const_record_method_value(e, Some(ty), depth + 1)
    {
        return write(prog, &record?, ty, v, off, depth + 1);
    }
    if matches!(ty, Ty::Array(..) | Ty::Struct(_))
        && let Expr::MethodCall(receiver, name, generics, args, _) = e
        && generics.is_empty() && args.is_empty()
        && let Some(expanded) = expand_const_view(prog, receiver, name, depth + 1)
    {
        let (value, result) = expanded?;
        if result == ty {
            return write(prog, &value, ty, v, off, depth + 1);
        }
    }
    if let Ty::Array(Ty::U8, len) = ty
        && matches!(e, Expr::MethodCall(_, name, generics, args, _)
            if generics.is_empty() && args.is_empty() && matches!(name.as_str(), "to_le_bytes" | "to_be_bytes" | "to_ne_bytes"))
    {
        let values = const_destructured_array(prog, e, depth + 1)?;
        if values.len() != len as usize {
            return Err(format!("expected an array with {len} elements"));
        }
        return write(prog, &Expr::Array(values), ty, v, off, depth + 1);
    }
    if matches!(ty, Ty::Struct(_)) {
        if let Expr::Const(block) = e && let Ok(tail) = inline_const_block(prog, block, Vec::new()) {
            return write(prog, &tail, ty, v, off, depth + 1);
        }
    }
    // (a panic the constant reaches, `None => panic!("..")` of the arm a match picks: E0080)
    if matches!(e, Expr::Macro(..)) && let Some(error) = prog.const_macro_failure(e, depth + 1) {
        return Err(error);
    }
    // (`f(..).unwrap()` / `.expect(msg)` of a const fn's `Option` of the type: its `Some`'s value, and a `None`
    // panics (E0080); jiff-core's `ArrayStr::new(s).expect("string too big")`)
    if matches!(ty, Ty::Struct(_) | Ty::Array(..))
        && let Expr::MethodCall(receiver, method, generics, args, span) = e
        && generics.is_empty()
        && (method == "unwrap" && args.is_empty() || method == "expect" && args.len() == 1)
        && matches!(strip_parens(receiver), Expr::Call(..))
        && let Some(&option) = prog.struct_index.get("Option")
        && prog.is_prelude_ty(Ty::Struct(option))
        && let Ok(instance) = prog.instantiate(option, vec![ty])
    {
        let value = const_enum_value(prog, receiver, Some(Ty::Struct(instance)), depth + 1)?;
        // (expect's message is evaluated whichever the variant: `Some(x).expect(message())` of a `message` that
        // panics fails with its panic)
        let message = match args.as_slice() {
            [message] => match const_string_bytes(prog, message, depth + 1)
                .and_then(|(kind, bytes)| (kind == ConstStringKind::Str).then(|| String::from_utf8(bytes).ok()).flatten())
            {
                Some(text) => Some(text),
                None => const_str_text(&eval_at(prog, message, Ty::Ref(false, &Ty::Str), depth + 1)?),
            },
            _ => Some("called `Option::unwrap()` on a `None` value".to_string()),
        };
        let variant = |path: &Path| const_variant(prog, instance, path).map(|index| prog.structs[instance as usize].variants[index].name.clone());
        match strip_parens(&value) {
            Expr::Call(target, payload) if let Expr::Path(None, path) = strip_parens(target)
                && let [payload] = payload.as_slice()
                && variant(path).as_deref() == Some("Some") =>
            {
                return write(prog, payload, ty, v, off, depth + 1);
            }
            Expr::Path(None, path) if variant(path).as_deref() == Some("None") => {
                let message = message.ok_or("unsupported panic message in a constant")?;
                let at = span.start;
                return Err(format!("{}:{}:{}:{}: evaluation panicked: {message} (E0080)", at.line, at.col + 1, at.line, at.col + 1));
            }
            _ => {}
        }
    }
    if matches!(ty, Ty::Array(..) | Ty::Struct(_)) {
        if let Expr::Match(scrutinee, arms) = e
            && let Some(result) = const_enum_match(prog, scrutinee, arms, Some(ty), depth + 1)
        {
            return write(prog, &result?, ty, v, off, depth + 1);
        }
    }
    // A const method taking self by value can return an aggregate field of its receiver.
    if matches!(ty, Ty::Array(..) | Ty::Struct(_))
        && let Expr::Field(base, field, _) = e
        && let Some(base_ty @ Ty::Struct(sid)) = prog.const_ty_of(base)
        && let Some((field_ty, field_offset)) = prog.field(sid, field)
        && field_ty == ty
    {
        let size = prog.size_align(ty).0;
        let source = eval_at(prog, base, base_ty, depth + 1)?;
        let end = field_offset + size;
        v.bytes[off as usize..(off + size) as usize].copy_from_slice(&source.bytes[field_offset as usize..end as usize]);
        for (at, target) in source.relocs {
            if (field_offset..end).contains(&at) {
                v.relocs.push((off + (at - field_offset), target));
            }
        }
        return Ok(());
    }
    // (a call of a `const fn` whose body is `let`s and a tail: that tail with the parameters and lets put in)
    if let Expr::Call(f, args) = e {
        if let Expr::Path(None, p) = strip_parens(f) {
            if matches!(ty, Ty::Array(element, _) if element.is_int() || *element == Ty::Bool)
                && let Some(value) = const_array_function(prog, p, args, ty, depth + 1)
            {
                return write(prog, &value?, ty, v, off, depth + 1);
            }
            // (an array of NonZero integers filled in a loop, rav1e's `nonzero_checked(RAW)`, or of arrays, its
            //  `cdf_2d([[1, 2], [3, 4]])`)
            if matches!(ty, Ty::Array(element, _) if matches!(element, Ty::Array(..)) || prog.const_nonzero_kind(*element).is_some()) {
                match const_array_function(prog, p, args, ty, depth + 1) {
                    Some(Ok(value)) => return write(prog, &value, ty, v, off, depth + 1),
                    Some(Err(error)) if crate::program::const_eval_err(&error) => return Err(error),
                    _ => {}
                }
            }
            if matches!(ty, Ty::Array(..))
                && let Some((name, function, bindings)) = generic_const_function(prog, p, ty, None)
            {
                let args = static_const_args(prog, name, args, depth + 1)?;
                let (parameters, body) = function;
                let value = if matches!(ty, Ty::Array(Ty::Array(..), _)) {
                    run_enum_const_fn(prog, p, ty, function, &args, bindings, depth + 1)?
                } else {
                    match inline_enum_const_fn(prog, parameters, body, &args, bindings.clone(), depth + 1) {
                        Err(error) if matches!(ty, Ty::Array(element, _) if element.is_int() || *element == Ty::Bool)
                            && matches!(error.as_str(),
                                "unsupported const fn body in a constant" | "unsupported expression in a const fn of a constant") =>
                        {
                            run_enum_const_fn(prog, p, ty, function, &args, bindings, depth + 1)?
                        }
                        result => result?,
                    }
                };
                return write(prog, &value, ty, v, off, depth + 1);
            }
            if matches!(ty, Ty::Struct(_))
                && let Some(initializer) = const_tuple_constructor(prog, p, args, Some(ty), depth + 1)
            {
                return write(prog, &initializer?, ty, v, off, depth + 1);
            }
            // (a struct or an enum a const fn generic over a const parameter builds by statements, loops and
            // assignments to its locals' elements: jiff-core's `SmallStr::<N>::array("UTC")`, whose
            // `ArrayStr::new` copies the string's bytes into a `[0; N]`. Run as the array interpreter runs one)
            if matches!(ty, Ty::Struct(_))
                && let Some((name, function, bindings)) = generic_const_function(prog, p, ty, None)
            {
                let args = static_const_args(prog, name, args, depth + 1)?;
                match run_enum_const_fn(prog, p, ty, function, &args, bindings, depth + 1) {
                    Ok(value) => return write(prog, &value, ty, v, off, depth + 1),
                    Err(error) if crate::program::const_eval_err(&error) => return Err(error),
                    Err(_) => {}
                }
            }
            let variant = matches!(ty, Ty::Struct(sid) if prog.structs[sid as usize].is_enum && const_variant(prog, sid, p).is_some());
            let name = (!variant).then(|| prog.const_fn_name(p).or_else(|| {
                // The standard NonNull constructor stores the pointer unchanged.
                if !PROMOTING_REFERENCE.get() || !p.segs.last().is_some_and(|item| item.name == "new_unchecked")
                    || !matches!(ty, Ty::Struct(id) if prog.struct_index.get("NonNull") == Some(&prog.base_of(id)))
                {
                    return None;
                }
                let id = prog.fn_by_p(&crate::program::PPath::of(p), None)?;
                let name = prog.names[id as usize].as_str();
                (name == "NonNull::new_unchecked"
                    && prog.item_of[id as usize].is_some_and(|item| item >= prog.prelude_from)
                    && prog.const_fns.contains_key(name)).then_some(name)
            })).flatten();
            if let Some(name) = name {
                if !ty.is_int() && !matches!(ty, Ty::Bool | Ty::Char) {
                    let (ps, body) = &prog.const_fns[name];
                    if matches!(ty, Ty::Array(Ty::Array(..), _)) {
                        let args = static_const_args(prog, name, args, depth + 1)?;
                        let value = run_enum_const_fn(prog, p, ty, &prog.const_fns[name], &args, Vec::new(), depth + 1)?;
                        return write(prog, &value, ty, v, off, depth + 1);
                    }
                    let associated = p.segs.len() >= 2;
                    let array = matches!(ty, Ty::Array(element, _) if element.is_int() || *element == Ty::Bool);
                    let args_typed = (associated || array || PROMOTING_REFERENCE.get())
                        .then(|| static_const_args(prog, name, args, depth + 1)).transpose()?;
                    let args = args_typed.as_deref().unwrap_or(args);
                    let error = match inline_const_fn(prog, ps, body, args) {
                        Ok(tail) => match write(prog, &tail, ty, v, off, depth + 1) {
                            Err(error) if array => error,
                            result => return result,
                        },
                        Err(error) if PROMOTING_REFERENCE.get() => return Err(error),
                        Err(error) => error,
                    };
                    if let Ty::Struct(sid) = ty && !prog.structs[sid as usize].is_enum {
                        let fields = &prog.structs[sid as usize].fields;
                        if fields.iter().all(|(_, field, _)| It::of_ty(*field).is_some()) {
                            let value = prog.const_record_value(e, depth + 1)?;
                            return write(prog, &value, ty, v, off, depth + 1);
                        }
                        // The record interpreter can execute statements before materializing nested fields.
                        if fields.iter().any(|(_, field, _)| matches!(field, Ty::Struct(id) if !prog.structs[*id as usize].is_enum))
                            && let Ok(value) = prog.const_record_value(e, depth + 1)
                            && prog.const_ty_of(&value) == Some(ty)
                        {
                            return write(prog, &value, ty, v, off, depth + 1);
                        }
                        if associated && error.starts_with("unsupported") {
                            let bindings = instance_const_arguments(prog, name, ty, p.pos);
                            match run_enum_const_fn(prog, p, ty, &prog.const_fns[name], args, bindings, depth + 1) {
                                Ok(value) => return write(prog, &value, ty, v, off, depth + 1),
                                Err(error) if error.starts_with("unsupported") || error.starts_with("cannot find constant") => {}
                                Err(error) => return Err(error),
                            }
                        }
                    }
                    // (an array of tuples of integers a const fn's statements build: num-bigint's radix table)
                    if int_tuple_array(prog, ty).is_some() && args.len() == ps.len() {
                        let args = static_const_args(prog, name, args, depth + 1)?;
                        let value = run_enum_const_fn(prog, p, ty, &prog.const_fns[name], &args, Vec::new(), depth + 1)?;
                        return write(prog, &value, ty, v, off, depth + 1);
                    }
                    if (array || associated && matches!(ty, Ty::Struct(_))) && args.len() == ps.len() {
                        let Expr::Block(None, unsafe_, mut b) = crate::parse::parse_expr(body)? else { return Err(error) };
                        use crate::parse::{Pat, Stmt};
                        let mut stmts: Vec<_> = instance_const_arguments(prog, name, ty, p.pos).into_iter()
                            .map(|(name, value)| Stmt::Let(Pat::Ident(false, false, name, None), None, Some(value), None, p.pos))
                            .collect();
                        stmts.extend(ps.iter().zip(args).map(|(name, value)| {
                            Stmt::Let(Pat::Ident(false, false, name.clone(), None), None, Some(value.clone()), None, p.pos)
                        }));
                        if !stmts.is_empty() {
                            stmts.extend(b.stmts);
                            b.stmts = stmts;
                        }
                        if array {
                            // (with the types inference gives its locals where the block alone does not evaluate:
                            //  zune-inflate's table whose `let t = [(3, 0), (4, 1)];` takes u32 from a later write)
                            return match write(prog, &Expr::Block(None, unsafe_, b), ty, v, off, depth + 1) {
                                Err(error) if error.starts_with("unsupported") => {
                                    let value = static_const_args(prog, name, args, depth + 1).and_then(|args| {
                                        run_enum_const_fn(prog, p, ty, &prog.const_fns[name], &args, Vec::new(), depth + 1)
                                    });
                                    write(prog, &value.map_err(|_| error)?, ty, v, off, depth + 1)
                                }
                                result => result,
                            };
                        }
                        let Ty::Struct(sid) = ty else { unreachable!() };
                        return write_const_struct_block(prog, &b, sid, v, off, depth + 1);
                    }
                    return Err(error);
                }
            }
        }
    }
    // Other consts / statics are followed by name (an associated const of a named type too, hashbrown's `Tag::EMPTY`)
    // (and `<Type as Trait>::NAME`: parking_lot's `const_mutex`, `Mutex::const_new(<RawMutex as lock_api::RawMutex>::INIT,
    // val)`, of tokio's `static ORPHAN_QUEUE`, #743)
    if let Expr::Path(q, p) = e {
        if ty.is_int()
            && let Some(x) = CONST_INSTANCES.with(|c| c.borrow().iter().find(|c| c.0 == e as *const Expr as usize).map(|c| c.1))
        {
            put_int(v, off, prog.size_align(ty).0, x);
            return Ok(());
        }
        if let Some((ci, id)) = const_path(prog, q.as_deref(), p) {
            // (an integer constant takes its declared type: `const M: u8 = !0 >> 4` is 15)
            if ty.is_int() && prog.consts[ci as usize].ty.is_int() {
                put_int(v, off, prog.size_align(ty).0, prog.const_int(id, 0)?);
                return Ok(());
            }
            let ce = prog.const_initializer(id, &prog.consts[ci as usize].expr)?;
            return write(prog, &ce, ty, v, off, depth + 1);
        }
        if let Some(value) = any_trait_const_value(prog, q.as_deref(), p) {
            return write(prog, &value, ty, v, off, depth + 1);
        }
        if q.is_none() && matches!(ty, Ty::Array(Ty::Array(..), _)) && !prog.const_generics.is_empty()
            && let Some(value) = generic_array_assoc_value(prog, p, ty, depth + 1)
        {
            return write(prog, &value?, ty, v, off, depth + 1);
        }
        if q.is_none() && !prog.const_generics.is_empty() && let Some(value) = assoc_const_constructor(prog, p, ty) {
            return write(prog, &value?, ty, v, off, depth + 1);
        }
    }
    if let Expr::Index(base, idx, span) = e
        && !(ty.is_int() || matches!(ty, Ty::Bool | Ty::Char))
    {
        let (element, _, _) = prog.const_index_part(base, idx, *span, depth)?;
        return write(prog, &element, ty, v, off, depth + 1);
    }
    if let Expr::Unary(op, pointer, span) = e
        && op == "*"
        && !ty.is_int() && !matches!(ty, Ty::Bool | Ty::Char)
        && let Some(pointee) = prog.const_array_pointee(pointer, *span, depth + 1)
    {
        let (element, _, element_ty) = pointee?;
        if !prog.implements(element_ty, "Copy") {
            return Err("cannot move out of a raw pointer (E0507)".into());
        }
        return write(prog, &element, ty, v, off, depth + 1);
    }
    if let Expr::Unary(op, pointer, _) = e
        && op == "*"
        && let Some(bytes) = const_byte_enum_array(prog, pointer, ty, depth + 1)
    {
        let bytes = bytes?;
        v.bytes[off as usize..off as usize + bytes.len()].copy_from_slice(&bytes);
        return Ok(());
    }
    match ty {
        t if t.is_int() || matches!(t, Ty::Bool | Ty::Char) => {
            // (as the static's type: `static B: u8 = !0 >> 4` is 15)
            let x = if t == Ty::Bool && let Some(ty) = needs_drop_type(prog, e) {
                i128::from(prog.needs_drop(ty))
            } else {
                match prog.eval_const_as(e, t) {
                    // A scalar can come from destructuring an aggregate.
                    // Reuse the aggregate interpreter for such a body.
                    Err(error) if error.starts_with("unsupported statement in a const fn")
                        && let Expr::Call(f, args) = e
                        && let Expr::Path(None, path) = strip_parens(f)
                        && let Some(name) = prog.const_fn_name(path)
                        && let Some((ps, body)) = prog.const_fns.get(name)
                        && let Ok(tail) = inline_const_fn(prog, ps, body, args) =>
                    {
                        prog.eval_const_as(&tail, t)?
                    }
                    result => result?,
                }
            };
            let x = if t == Ty::Bool { bool_from_bits(x) as i128 } else { x };
            put_int(v, off, prog.size_align(t).0, x);
            Ok(())
        }
        Ty::Array(et, n) => {
            let (es, _) = prog.size_align(*et);
            match e {
                Expr::Array(xs) => {
                    if xs.len() != n as usize {
                        return Err(format!("expected an array with {n} elements"));
                    }
                    for (i, x) in xs.iter().enumerate() {
                        write(prog, x, *et, v, off + i as u32 * es, depth + 1)?;
                    }
                    Ok(())
                }
                Expr::Repeat(x, len) => {
                    // (a length that is not the type's, `[0; N]` of `const N: usize = 3` for a `[u8; 2]`, is a
                    // mismatch (E0308): an error, which the lowering reports)
                    if prog.eval_const(len, 0).is_ok_and(|k| k != n as i128) {
                        return Err(format!("expected an array with {n} elements"));
                    }
                    for i in 0..n {
                        write(prog, x, *et, v, off + i * es, depth + 1)?;
                    }
                    Ok(())
                }
                Expr::Lit(t, _) if *et == Ty::U8 && matches!(str_lit(t), Some((true, _))) => {
                    let (_, bs) = str_lit(t).unwrap();
                    if bs.len() != n as usize {
                        return Err(format!("expected an array with {n} elements"));
                    }
                    v.bytes[off as usize..off as usize + bs.len()].copy_from_slice(&bs);
                    Ok(())
                }
                // (`*b"..."`: a byte string literal as an array value)
                Expr::Unary(op, x, _) if op == "*" => {
                    let value = match strip_parens(x) {
                        Expr::Ref(false, value) => value.as_ref(),
                        _ => x.as_ref(),
                    };
                    write(prog, value, ty, v, off, depth + 1)
                }
                Expr::Paren(x) => write(prog, x, ty, v, off, depth + 1),
                // (a block that fills an array by `let`s, loops and assignments, then names it:
                // miniz_oxide's `static REVERSED_BITS_LOOKUP: [u16; 512] = { let mut table = [0; 512]; .. table }`)
                // (and an inline `const { .. }` block of that form, utf_types' `table: const { let mut table = [0u8;
                // 384]; .. table }`)
                Expr::Block(None, _, b) | Expr::Const(b) if matches!(et, Ty::Array(..) | Ty::Struct(_)) => {
                    let env = crate::program::TyEnv::default();
                    let locals = crate::ast_infer::const_fn_locals(prog, &env, b, &[], ty);
                    match run_array_const_block(prog, &b.stmts, &mut Vec::new(), None, Some(&locals))? {
                        ArrayFlow::Return(value) => write(prog, &value, ty, v, off, depth + 1),
                        _ => Err("missing return value in a constant array".into()),
                    }
                }
                Expr::Block(None, _, b) | Expr::Const(b) if et.is_int() || *et == Ty::Bool => {
                    let body = local_array_const_body(prog, b, ty).unwrap_or(b);
                    let xs = array_block(prog, body, *et, n)?;
                    for (i, x) in xs.into_iter().enumerate() {
                        let x = if *et == Ty::Bool { bool_from_bits(x) as i128 } else { x };
                        put_int(v, off + i as u32 * es, es, x);
                    }
                    Ok(())
                }
                _ => Err("unsupported array constant".to_string()),
            }
        }
        Ty::Ref(mutable, inner) => {
            if !mutable && let Ty::Slice(element) = *inner
                && let Some(parts) = const_slice_from_byte_parts(prog, e, *element, depth + 1)
            {
                let (bytes, len) = parts?;
                v.relocs.push((off, DRef::Anon(DataVal { bytes, align: 1, relocs: vec![] })));
                let word = prog.pointer_size();
                put_int(v, off + word, word, len as i128);
                return Ok(());
            }
            if !mutable && matches!(inner, Ty::Dyn(_))
                && let Expr::Cast(source, written) = e
                && crate::ast_types::tysyn(written, None).and_then(|t| prog.resolve(&t)) == Ok(ty)
            {
                return write(prog, source, ty, v, off, depth + 1);
            }
            // A borrow of a named reference can coerce back to that reference.
            if !mutable && let Expr::Ref(false, value) = e
                && let Expr::Path(None, path) = strip_parens(value)
                && let Some(id) = ident(path).and_then(|name| prog.const_index.get(name).copied())
                    .or_else(|| assoc_const(prog, path).map(|(id, _)| id))
                && prog.consts[id as usize].stat.is_none()
                && prog.consts[id as usize].ty == ty
            {
                return write(prog, value, ty, v, off, depth + 1);
            }
            // A reference: make the pointee anonymous data. &[T] / &str are (pointer, length)
            let lit = match e {
                Expr::Lit(t, _) => str_lit(t),
                Expr::Macro(path, group, _) if let Some(name) = path.literal_macro_name() => {
                    Some((false, crate::macro_text::lit_macro_text(name, group)?.into_bytes()))
                }
                Expr::MethodCall(_, name, _, _, _) if name == "as_bytes" && !mutable && matches!(inner, Ty::Slice(Ty::U8)) => {
                    const_string_bytes(prog, e, depth + 1).map(|(_, contents)| (true, contents))
                }
                Expr::MethodCall(..) | Expr::Call(..) if !mutable && *inner == Ty::Str => {
                    const_string_bytes(prog, e, depth + 1).and_then(|(kind, contents)| {
                        (kind == ConstStringKind::Str).then_some((false, contents))
                    })
                }
                _ => None,
            };
            let (target, len) = match (e, *inner, lit) {
                (_, Ty::Str, Some((false, b))) => {
                    let n = b.len();
                    (DRef::Anon(DataVal { bytes: b, align: 1, relocs: vec![] }), Some(n))
                }
                (_, t, Some((true, b))) => {
                    let n = b.len();
                    let ok = matches!(t, Ty::Slice(Ty::U8)) || matches!(t, Ty::Array(Ty::U8, m) if m as usize == n);
                    if !ok {
                        return Err("mismatched byte string constant".to_string());
                    }
                    (DRef::Anon(DataVal { bytes: b, align: 1, relocs: vec![] }), matches!(t, Ty::Slice(_)).then_some(n))
                }
                (Expr::Ref(_, x), t, _) => {
                    let mut x = x.as_ref();
                    while let Expr::Paren(inner) = x {
                        x = inner;
                    }
                    // (`&*(P as *const U as *const T)` of a reference P to a static, or of `&S` itself: the same place, as
                    // a type of its layout (curve25519-dalek's `RISTRETTO_BASEPOINT_TABLE`, a `#[repr(transparent)]`
                    // newtype's view of ED25519_BASEPOINT_TABLE))
                    let thin = |t: Ty| !matches!(t, Ty::Slice(_) | Ty::Str | Ty::Dyn(_));
                    if thin(t)
                        && let Expr::Unary(op, pointer, _) = x
                        && op == "*"
                        && let Some(source) = raw_pointer_cast_source(pointer)
                    {
                        match source {
                            Expr::Ref(false, place) if let Some((ci, place_ty, addend)) = static_place(prog, strip_parens(place))
                                && thin(place_ty) =>
                            {
                                v.relocs.push((off, DRef::Static(ci, addend)));
                                return Ok(());
                            }
                            Expr::Path(q, path) if let Some((id, _)) = const_path(prog, q.as_deref(), path)
                                && let reference @ Ty::Ref(false, referent) = prog.consts[id as usize].ty
                                && thin(*referent) =>
                            {
                                return write(prog, source, reference, v, off, depth + 1);
                            }
                            _ => {}
                        }
                    }
                    let named = static_place(prog, x);
                    if let Ty::Dyn(tr) = t {
                        let concrete = match named {
                            Some((_, ty, _)) => ty,
                            None if matches!(x, Expr::Macro(path, _, _) if ident(path) == Some(crate::ast_summary::STATIC_CALLBACK_MACRO))
                                && let Some((_, inputs, result)) = crate::ast_summary::parse_fn_bound(crate::types::dyn_autos(tr).0) => {
                                let params = inputs.iter().map(|t| prog.resolve(t)).collect::<Result<Vec<_>, _>>()?;
                                let ret = prog.resolve(&result)?;
                                Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: false, static_adt_output: false, params, ret, foreign_abi: false, is_unsafe: false }))
                            }
                            None => crate::ast_infer::const_pointee(prog, x).ok_or_else(|| format!("cannot infer the concrete type for `dyn {tr}`"))?,
                        };
                        let data = match named {
                            Some((ci, _, addend)) => DRef::Static(ci, addend),
                            None => DRef::Anon(eval(prog, x, concrete)?),
                        };
                        v.relocs.push((off, data));
                        let function_item = matches!(concrete, Ty::Fn(_)) && matches!(x, Expr::Path(None, p)
                            if !ident(p).is_some_and(|n| prog.const_index.contains_key(n)) && fn_of(prog, x).is_some());
                        v.relocs.push((off + prog.pointer_size(), DRef::Vtable(StaticVtable { concrete, object: tr, function_item })));
                        return Ok(());
                    }
                    if let Some((ci, ty, addend)) = named {
                        v.relocs.push((off, DRef::Static(ci, addend)));
                        if let (Ty::Slice(_), Ty::Array(_, n)) = (t, ty) {
                            let word = prog.pointer_size();
                            put_int(v, off + word, word, n as i128);
                        }
                        return Ok(());
                    }
                    match t {
                        Ty::Slice(element) => {
                            let length = match x {
                                Expr::Array(elements) => elements.len() as u32,
                                Expr::Path(q, path) if !mutable
                                    && let Some((id, _)) = const_path(prog, q.as_deref(), path)
                                    && let array @ Ty::Array(actual, len) = prog.consts[id as usize].ty
                                    && actual == element && !prog.has_param(array) => len,
                                _ => return Err("unsupported slice constant".into()),
                            };
                            let array = Ty::Array(element, length);
                            (DRef::Anon(eval_at(prog, x, array, depth + 1)?), Some(length as usize))
                        }
                        t => (DRef::Anon(eval(prog, x, t)?), None),
                    }
                }
                // (a call of a const fn that gives a reference (jiff's `Designators::new(Designator::Compact)`, a
                // `&'static Designators`): its body's tail with the arguments put in; and a `match` of a constant
                // enum there: the arm it picks)
                (Expr::Call(f, args), _, _) if let Expr::Path(None, p) = strip_parens(f) && let Some(name) = prog.const_fn_name(p) => {
                    let (ps, body) = &prog.const_fns[name];
                    let args = if p.segs.len() >= 2 { static_const_args(prog, name, args, depth + 1)? } else { args.clone() };
                    let tail = inline_const_fn(prog, ps, body, &args)?;
                    return write(prog, &tail, ty, v, off, depth + 1);
                }
                (Expr::Match(scrutinee, arms), _, _) if let Some(arm) = const_enum_match(prog, scrutinee, arms, Some(ty), depth + 1) => {
                    return write(prog, &arm?, ty, v, off, depth + 1);
                }
                // (a part of another constant, `S::T.1`)
                _ => match const_part(prog, e, depth + 1) {
                    Some(part) => return write(prog, &part, ty, v, off, depth + 1),
                    None => return Err("unsupported reference constant".to_string()),
                },
            };
            v.relocs.push((off, target));
            if let Some(n) = len {
                let word = prog.pointer_size();
                put_int(v, off + word, word, n as i128);
            }
            Ok(())
        }
        Ty::Struct(sid) => {
            let sd = &prog.structs[sid as usize];
            let vi_of = |p: &Path| -> R<usize> {
                let n = &p.segs.last().ok_or("empty path")?.name;
                const_variant(prog, sid, p).ok_or_else(|| format!("no variant `{n}`"))
            };
            let fields_of = |vi: Option<usize>| -> Vec<(String, Ty, u32)> {
                match vi {
                    Some(vi) => sd.variants[vi].fields.clone(),
                    None => sd.fields.clone(),
                }
            };
            let write_tag = |value: &mut DataVal, variant: usize| {
                if prog.tagless_enum(sid) { return; }
                let discr = sd.variants[variant].discr;
                if sd.nullable_fn_pointer {
                    if discr == 0 {
                        put_int(value, off, prog.size_align(Ty::Usize).0, 0);
                    }
                } else if let Some((at, scalar, none, empty)) = sd.discriminant_niche() {
                    if discr == i128::from(empty) {
                        put_int(value, off + at, scalar.bits() / 8, none as i128);
                    }
                } else {
                    put_int(value, off, sd.tag.bits() / 8, discr);
                }
            };
            match e {
                Expr::Struct(p, fvs, rest) => {
                    let vi = if sd.is_enum { Some(vi_of(p)?) } else { None };
                    if let Some(vi) = vi {
                        write_tag(v, vi);
                    }
                    let fs = fields_of(vi);
                    for (name, x) in fvs {
                        let Some((_, ft, fo)) = fs.iter().find(|f| &f.0 == name) else {
                            return Err(format!("no field `{name}`"));
                        };
                        write(prog, x, *ft, v, off + fo, depth + 1)?;
                    }
                    if let Some(base) = rest {
                        let base_ty = prog.const_ty_of(base).unwrap_or(ty);
                        let Ty::Struct(base_id) = base_ty else { return Err("invalid constant struct update base".into()) };
                        if sd.is_enum || prog.base_of(base_id) != prog.base_of(sid) {
                            return Err("invalid constant struct update base".into());
                        }
                        let mut data = eval_at(prog, base, base_ty, depth + 1)?;
                        for (name, field_ty, field_offset) in &fs {
                            if fvs.iter().any(|(written, _)| written == name) {
                                continue;
                            }
                            let (source_ty, source) = prog.field(base_id, name).ok_or("missing constant struct update field")?;
                            if source_ty != *field_ty {
                                return Err("incompatible constant struct update field".into());
                            }
                            let size = prog.size_align(*field_ty).0;
                            let destination = off + field_offset;
                            v.bytes[destination as usize..(destination + size) as usize]
                                .copy_from_slice(&data.bytes[source as usize..(source + size) as usize]);
                            for (at, target) in data.relocs.extract_if(.., |(at, _)| (source..source + size).contains(at)) {
                                v.relocs.push((destination + (at - source), target));
                            }
                        }
                    }
                    Ok(())
                }
                Expr::Range(start, end, inclusive)
                    if prog.struct_item.get(prog.base_of(sid) as usize).is_some_and(|&item| item >= prog.prelude_from) =>
                {
                    let name = match (start.is_some(), end.is_some(), inclusive) {
                        (true, true, false) => "Range",
                        (true, true, true) => "RangeInclusive",
                        (true, false, false) => "RangeFrom",
                        (false, true, false) => "RangeTo",
                        (false, true, true) => "RangeToInclusive",
                        (false, false, false) if prog.range_full_ty() == Some(ty) => return Ok(()),
                        _ => return Err(UNSUPPORTED_RECORD_VALUE.into()),
                    };
                    if prog.structs[prog.base_of(sid) as usize].name != name {
                        return Err(UNSUPPORTED_RECORD_VALUE.into());
                    }
                    for (field, endpoint) in [("start", start), ("end", end)] {
                        if let Some(endpoint) = endpoint {
                            let (field_ty, offset) = prog.field(sid, field).ok_or("missing constant range bound")?;
                            write(prog, endpoint, field_ty, v, off + offset, depth + 1)?;
                        }
                    }
                    if name == "RangeInclusive" {
                        let (_, offset) = prog.field(sid, "done").ok_or("missing constant range state")?;
                        put_int(v, off + offset, 1, 0);
                    }
                    Ok(())
                }
                Expr::Tuple(xs) if !sd.is_enum => {
                    for ((_, ft, fo), x) in sd.fields.iter().zip(xs) {
                        write(prog, x, *ft, v, off + fo, depth + 1)?;
                    }
                    Ok(())
                }
                Expr::Call(f, args) => {
                    let Expr::Path(None, p) = strip_parens(f) else {
                        return Err("unsupported constant".to_string());
                    };
                    if let [arg] = args.as_slice()
                        && p.segs.len() >= 2 && p.segs.last().is_some_and(|s| s.name == "new" && s.args.is_empty())
                        && matches!(sd.discriminant_niche(), Some((0, _, 0, 0)))
                        && prog.is_prelude_struct(prog.base_of(sid))
                        && crate::prelude::unrenamed(&prog.structs[prog.base_of(sid) as usize].name) == "Option"
                        && let [payload] = sd.args.as_slice()
                        && let Some(bits) = prog.const_nonzero_new(p, arg, *payload, depth)
                    {
                        put_int(v, off, sd.size, bits?);
                        return Ok(());
                    }
                    if matches!(sd.name.as_str(), "Layout" | "__p_Layout")
                        && prog.is_prelude_ty(ty)
                        && let Some(method) = p.segs.last().filter(|method| method.name == "new")
                        && let Some(id) = prog.fn_by_p(&crate::program::PPath::of(p), None)
                        && prog.sigs[id as usize].impl_of == Some(sid)
                    {
                        let [crate::parse::GArg::Ty(argument)] = method.args.as_slice() else {
                            return Err("Layout::new requires one type argument".into());
                        };
                        if !args.is_empty() {
                            return Err("Layout::new takes no value arguments".into());
                        }
                        let t = prog.resolve(&crate::ast_types::tysyn(argument, None)?)?;
                        let (size, align) = prog.size_align(t);
                        for (field, value) in [("__l_size", size), ("__l_align", align)] {
                            let (ft, fo) = prog.field(sid, field).ok_or("missing Layout field")?;
                            put_int(v, off + fo, ft.bits() / 8, i128::from(value));
                        }
                        return Ok(());
                    }
                    let standard_path = match p.segs.as_slice() {
                        [_, _] => !p.global,
                        [root, module, _, _] => matches!(root.name.as_str(), "core" | "std") && module.name == "any",
                        _ => false,
                    };
                    if standard_path
                        && let [.., owner, method] = p.segs.as_slice()
                        && method.name == "of"
                        && matches!(owner.name.as_str(), "TypeId" | "__p_TypeId")
                        && prog.struct_index.get(&owner.name) == Some(&sid)
                        && prog.struct_item.get(sid as usize).is_some_and(|&i| i >= prog.prelude_from)
                    {
                        let [crate::parse::GArg::Ty(argument)] = method.args.as_slice() else {
                            return Err("TypeId::of requires one type argument".to_string());
                        };
                        if !args.is_empty() {
                            return Err("TypeId::of takes no value arguments".to_string());
                        }
                        let t = prog.resolve(&crate::ast_types::tysyn(argument, None)?)?;
                        let (_, _, field_offset) = sd.fields.first().ok_or("missing TypeId payload")?;
                        put_int(v, off + field_offset, Ty::U64.bits() / 8, i128::from(prog.type_id_bits(t, &method.text)));
                        return Ok(());
                    }
                    let vi = if sd.is_enum { Some(vi_of(p)?) } else { None };
                    if vi.is_none() {
                        let base = prog.base_of(sid);
                        let constructor = if matches!(&**f, Expr::Paren(_)) || PROMOTING_REFERENCE.get() {
                            // A promotion must establish that the call constructs this tuple struct.
                            let mut path = crate::program::PPath::of(p);
                            if let Some(item) = path.segs.last_mut() {
                                item.args = false;
                            }
                            prog.struct_by_p(&path, Some(base)) == Some(base)
                                && prog.fn_by_p(&path, Some(base)).is_none()
                                && args.len() == sd.fields.len()
                        } else {
                            // The prelude uses qualified constructor shims with no recorded const body.
                            let name = prog.structs[base as usize].name.split('<').next().unwrap_or("");
                            p.segs.len() >= 2 || p.segs.last().is_some_and(|seg| seg.name == name || seg.name == "Self")
                        };
                        // (not a function of the program's whose arguments cannot be the fields: `W::splat_const::<9>()`
                        // would leave them zero. One without a turbofish is still taken so, its fields zero: heapless's
                        // `Vec::new()` in embassy-time's `static DRIVER`, an empty vector)
                        let turbofish = p.segs.last().is_some_and(|segment| !segment.args.is_empty());
                        let unwritten = || turbofish && (args.len() > sd.fields.len()
                            || sd.fields[args.len()..].iter().any(|(_, field, _)| prog.size_align(*field).0 > 0));
                        if !constructor || unwritten()
                            && prog.fn_by_p(&crate::program::PPath::of(p), Some(base))
                                .is_some_and(|id| prog.item_of[id as usize].is_some_and(|item| item < prog.prelude_from))
                        {
                            return Err("unsupported constant (a call of a function)".to_string());
                        }
                    }
                    if let Some(vi) = vi {
                        write_tag(v, vi);
                    }
                    // (a prelude const fn whose arguments are not its type's fields in order (`LazyLock::new(f)`): its
                    // body, inlined, when they cannot be its fields)
                    let body = (vi.is_none() && args.len() != sd.fields.len())
                        .then(|| prog.fn_by_p(&crate::program::PPath::of(p), None)).flatten()
                        .filter(|&id| prog.item_of[id as usize].is_some_and(|item| item >= prog.prelude_from))
                        .and_then(|id| prog.const_fns.get(prog.names[id as usize].as_str()));
                    let before = body.map(|_| (v.bytes.clone(), v.relocs.len()));
                    let shim = fields_of(vi).iter().zip(args).try_for_each(|((_, ft, fo), x)| write(prog, x, *ft, v, off + fo, depth + 1));
                    if let (Err(error), Some((ps, body)), Some((bytes, relocs))) = (&shim, body, before) {
                        v.bytes = bytes;
                        v.relocs.truncate(relocs);
                        let tail = inline_const_fn(prog, ps, body, args).map_err(|_| error.clone())?;
                        return write(prog, &tail, ty, v, off, depth + 1);
                    }
                    shim
                }
                Expr::Path(None, p) if sd.is_enum => {
                    let vi = vi_of(p)?;
                    write_tag(v, vi);
                    Ok(())
                }
                // A static initializer may build an array in a loop and
                // return it in a struct directly, just like a const fn.
                Expr::Block(None, _, block) | Expr::Const(block) if !sd.is_enum
                    && sd.fields.iter().any(|(_, ty, _)| matches!(ty, Ty::Array(..)))
                    && let Some(crate::parse::Stmt::Expr(tail, false)) = block.stmts.last()
                    && let Some(path) = match strip_parens(tail) {
                        Expr::Struct(path, _, None) => Some(path),
                        Expr::Call(f, _) if let Expr::Path(None, path) = strip_parens(f) => Some(path),
                        _ => None,
                    }
                    && prog.struct_by_p(&crate::program::PPath::of(path), None) == Some(prog.base_of(sid)) =>
                {
                    write_const_struct_block(prog, block, sid, v, off, depth + 1)
                }
                // A unit struct (`static K: Key = Key;`): no contents
                Expr::Path(None, _) if !sd.is_enum && sd.fields.is_empty() => Ok(()),
                // (an empty `vec!` as a field or an argument, `Mutex::new(..)` of one: std's macro gives `Vec::new()`)
                Expr::Macro(path, tokens, _) if crate::macro_text::strip_delims(tokens).is_some_and(|inner| inner.trim().is_empty())
                    && matches!(path.segs.as_slice(), [.., seg] if seg.name == "vec")
                    && prog.struct_item.get(prog.base_of(sid) as usize).is_some_and(|&item| item >= prog.prelude_from)
                    && prog.structs[prog.base_of(sid) as usize].name == "Vec" =>
                {
                    let seg = |name: &str| crate::parse::Seg { name: name.into(), args: vec![], fn_args: None, text: String::new() };
                    let new = Path { segs: vec![seg("Vec"), seg("new")], ..path.clone() };
                    write(prog, &Expr::Call(Box::new(Expr::Path(None, new)), vec![]), ty, v, off, depth + 1)
                }
                _ => Err(UNSUPPORTED_RECORD_VALUE.into()),
            }
        }
        Ty::Unit => Ok(()),
        Ty::Fn(expected) => {
            let target = fn_of(prog, e).map(DRef::Func)
                .or_else(|| function_instance(prog, e, expected))
                .ok_or_else(|| format!("constants of type `{}` are not supported", prog.tn(ty)))?;
            v.relocs.push((off, target));
            Ok(())
        }
        Ty::F32 | Ty::F64 if PROMOTING_REFERENCE.get() => {
            // Leave typed floating-point evaluation to the ordinary initializer path.
            Err("unsupported floating-point value in a promoted reference".into())
        }
        Ty::F64 => {
            let x = eval_float(prog, e, Ty::F64, depth)?;
            v.bytes[off as usize..off as usize + 8].copy_from_slice(&x.to_le_bytes());
            Ok(())
        }
        Ty::F32 => {
            let x = eval_float(prog, e, Ty::F32, depth)? as f32;
            v.bytes[off as usize..off as usize + 4].copy_from_slice(&x.to_le_bytes());
            Ok(())
        }
        // Raw pointers can name a function (`f as *mut ()`), a static, anonymous data, or null.
        Ty::Ptr(mutable, inner) => {
            if !mutable && *inner == Ty::U8
                && let Expr::MethodCall(receiver, method, types, args, _) = strip_parens(e)
                && method == "as_ptr" && types.is_empty() && args.is_empty()
                && let Some((_, bytes)) = const_string_bytes(prog, receiver, depth + 1)
            {
                v.relocs.push((off, DRef::Anon(DataVal { bytes, align: 1, relocs: vec![] })));
                return Ok(());
            }
            if !inner.is_fat() && matches!(e, Expr::Cast(..)) {
                if let Some(f) = fn_of(prog, e) {
                    let mut source = e;
                    while let Expr::Cast(x, _) | Expr::Paren(x) = source {
                        if let Expr::Cast(_, dest) = source {
                            let dest = crate::ast_types::tysyn(dest, None).and_then(|t| prog.resolve(&t));
                            if !matches!(dest, Ok(Ty::Fn(_) | Ty::Ptr(..))) {
                                return Err(format!("constants of type `{}` are not supported", prog.tn(ty)));
                            }
                        }
                        source = x;
                    }
                    v.relocs.push((off, DRef::Func(f)));
                    return Ok(());
                }
            }
            let mut x = e;
            while let Expr::Cast(y, _) | Expr::Paren(y) = x {
                x = y;
            }
            if matches!(*inner, Ty::Slice(_) | Ty::Str) && matches!(e, Expr::Cast(..)) {
                // Same-pointee pointer casts retain both parts of a borrowed slice or string.
                let mut cast = e;
                while let Expr::Cast(source, written) = strip_parens(cast) {
                    let target = crate::ast_types::tysyn(written, None).and_then(|ty| prog.resolve(&ty));
                    if !matches!(target, Ok(Ty::Ptr(_, pointee)) if pointee == inner || prog.fits_holes(*pointee, *inner, 0)) {
                        return Err(format!("constants of type `{}` are not supported", prog.tn(ty)));
                    }
                    cast = source;
                }
                if !matches!(x, Expr::Lit(..) | Expr::Ref(false, _) | Expr::Call(..)) {
                    return Err(format!("constants of type `{}` are not supported", prog.tn(ty)));
                }
                return write(prog, x, Ty::Ref(false, inner), v, off, depth + 1);
            }
            let target = match x {
                Expr::Ref(_, y) | Expr::RawRef(_, y) => Some(&**y),
                Expr::Macro(p, args, _) if p.segs.last().is_some_and(|s| s.name == "addr_of" || s.name == "addr_of_mut") => {
                    let _ = args;
                    None
                }
                _ => None,
            };
            if let Some(Expr::Path(None, p)) = target {
                if let Some(&ci) = ident(p).and_then(|id| prog.const_index.get(id)) {
                    if prog.consts[ci as usize].stat.is_some() {
                        v.relocs.push((off, DRef::Static(ci, 0)));
                        return Ok(());
                    }
                }
            }
            // (`&mut 1isize as *mut _`: a pointer to anonymous data)
            if let (Some(y), Ty::Ptr(_, inner)) = (target, ty) {
                if !inner.is_fat() {
                    if PROMOTING_REFERENCE.get() && matches!(e, Expr::Cast(..)) {
                        // The result's pointee type does not describe the original allocation.
                        return Err("unsupported cast of an anonymous allocation in constant promotion".into());
                    }
                    // Casting a slice pointer to an element pointer discards
                    // metadata, while its allocation still holds the whole array.
                    let allocation = if let Expr::Array(elements) = strip_parens(y)
                        && let Expr::Cast(source, _) = strip_parens(e)
                        && let Expr::Cast(_, slice) = strip_parens(source)
                        && let Ok(Ty::Ptr(_, Ty::Slice(element))) = crate::ast_types::tysyn(slice, None).and_then(|t| prog.resolve(&t))
                    {
                        Ty::Array(element, elements.len() as u32)
                    } else {
                        *inner
                    };
                    let d = eval(prog, y, allocation)?;
                    v.relocs.push((off, DRef::Anon(d)));
                    return Ok(());
                }
            }
            let null = matches!(x, Expr::Call(f, a) if a.is_empty() && matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| s.name == "null" || s.name == "null_mut")))
                || prog.eval_const(x, 0) == Ok(0);
            if null {
                return Ok(());
            }
            Err(format!("constants of type `{}` are not supported", prog.tn(ty)))
        }
        // (a SIMD vector by `transmute::<[u32; 8], __m256i>([..])` of a value of its size (curve25519-dalek's
        // `u32x8::new_const` in its avx2 backend's constant tables): that value's bytes)
        Ty::Vec(_) => {
            let unsupported = || format!("constants of type `{}` are not supported", prog.tn(ty));
            let (callee, source) = transmute_input(prog, e).ok_or_else(unsupported)?;
            let Some(crate::parse::GArg::Ty(written)) = callee.args.first() else { return Err(unsupported()) };
            let source_ty = written_type(prog, written).filter(|&t| !prog.has_param(t)).ok_or_else(unsupported)?;
            let (source_size, _) = prog.known_size_align(source_ty, 0).ok_or_else(unsupported)?;
            let (target_size, _) = prog.known_size_align(ty, 0).ok_or_else(unsupported)?;
            if source_size != target_size {
                return Err("cannot transmute between types of different sizes (E0512)".into());
            }
            let value = eval_at(prog, source, source_ty, depth + 1)?;
            if !value.relocs.is_empty() {
                return Err(unsupported());
            }
            v.bytes[off as usize..off as usize + value.bytes.len()].copy_from_slice(&value.bytes);
            Ok(())
        }
        t => Err(format!("constants of type `{}` are not supported", prog.tn(t))),
    }
}

/// Turns data (and the referenced data in it) into strings, one per line (for comparisons in tests / self-hosting)
pub fn dump(dv: &DataVal, indent: usize, out: &mut Vec<String>) {
    let hex: String = dv.bytes.iter().map(|b| format!("{b:02x}")).collect();
    out.push(format!("{}align={} {hex}", " ".repeat(indent), dv.align));
    for (o, r) in &dv.relocs {
        match r {
            DRef::Static(c, 0) => out.push(format!("{}@{o} static {c}", " ".repeat(indent + 1))),
            DRef::Static(c, addend) => out.push(format!("{}@{o} static {c}+{addend}", " ".repeat(indent + 1))),
            DRef::Vtable(vt) => out.push(format!("{}@{o} vtable {:?} as {}", " ".repeat(indent + 1), vt.concrete, vt.object)),
            DRef::Func(f) => out.push(format!("{}@{o} fn {f}", " ".repeat(indent + 1))),
            DRef::FuncInst(f, _) => out.push(format!("{}@{o} generic fn {f}", " ".repeat(indent + 1))),
            DRef::Anon(inner) => {
                out.push(format!("{}@{o} anon", " ".repeat(indent + 1)));
                dump(inner, indent + 2, out);
            }
        }
    }
}

/// Materialize scalar arguments at the callee's widths before substituting them into the body.
fn static_const_args(prog: &Program, name: &str, args: &[Expr], depth: u32) -> R<Vec<Expr>> {
    let types = prog.const_fn_tys.get(name).map(|(types, _)| types.as_slice()).unwrap_or(&[]);
    let receiver = usize::from(prog.const_fns.get(name).is_some_and(|(params, _)| params.first().is_some_and(|name| name == "self")));
    args.iter().enumerate().map(|(i, arg)| {
        let Some(ty) = i.checked_sub(receiver).and_then(|i| types.get(i)).and_then(|name| It::of_name(prog.const_decl(name).as_ref())) else { return Ok(arg.clone()) };
        let (value, _) = prog.eval_t(arg, depth, Some(ty))?;
        Ok(crate::program::typed_lit(ty.wrap(value), Some(ty), crate::parse::expr_pos(arg)))
    }).collect()
}

/// Bind the const parameters of the implementation that constructs the expected struct instance.
fn instance_const_arguments(prog: &Program, function: &str, result: Ty, at: crate::parse::Pos) -> Vec<(String, Expr)> {
    let Some(&function) = prog.index.get(function) else { return Vec::new() };
    let sig = &prog.sigs[prog.fn_for_self_ty(function, result) as usize];
    let Some(owner) = sig.self_ty.filter(|_| !sig.generics.is_empty()) else { return Vec::new() };
    let mut arguments = vec![None; sig.generics.len()];
    if !prog.match_ty_exact(owner, result, &mut arguments) {
        return Vec::new();
    }
    sig.generics.iter().zip(arguments).filter_map(|((name, bounds), argument)| {
        if bounds.as_slice() != [crate::types::CONST_GENERIC] { return None; }
        let value = u64::try_from(argument?.const_argument_bits()?).ok()?;
        Some((name.clone(), Expr::Lit(format!("{value}usize"), at)))
    }).collect()
}

/// A struct returned from a const block that constructs a local array for one of its fields.
fn write_const_struct_block(prog: &Program, b: &crate::parse::Block, sid: u32, v: &mut DataVal, off: u32, depth: u32) -> R<()> {
    use crate::parse::Stmt;
    let unsupported = || "unsupported struct const fn body in a static initializer".to_string();
    let Some((Stmt::Expr(tail, false), stmts)) = b.stmts.split_last() else { return Err(unsupported()) };
    let sd = &prog.structs[sid as usize];
    if sd.is_enum { return Err(unsupported()); }
    // A local tuple struct whose array field is updated before returning it.
    // Normalize its constructor so indexed field writes use the record evaluator.
    if let Expr::Path(None, p) = strip_parens(tail) && let Some(name) = ident(p) {
        use crate::parse::Pat;
        let mut statements = stmts.to_vec();
        let init = statements.iter_mut().rev().find_map(|s| match s {
            Stmt::Let(Pat::Ident(false, _, local, None), _, Some(value), None, _) if local == name => Some(value),
            _ => None,
        }).ok_or_else(unsupported)?;
        let ctor = self_named(init, &sd.name);
        if let Expr::Call(target, _) = &ctor && let Expr::Path(None, path) = strip_parens(target)
            && prog.fn_by_p(&crate::program::PPath::of(path), None).is_some()
        {
            return Err(unsupported());
        }
        *init = prog.const_record_initializer(&ctor, depth + 1)?;
        let mut env = Vec::new();
        if !matches!(run_array_const_block(prog, &statements, &mut env, None, None)?, ArrayFlow::Next) {
            return Err(unsupported());
        }
        if let Some((_, CVal::Record(value))) = env.iter().rev().find(|(key, _)| key == name)
            && prog.const_ty_of(value) == Some(Ty::Struct(sid))
        {
            return write(prog, value, Ty::Struct(sid), v, off, depth + 1);
        }
        return Err(unsupported());
    }
    let initializers: Vec<_> = match strip_parens(tail) {
        Expr::Struct(_, values, None) if values.len() == sd.fields.len() => values.iter().map(|(name, value)| {
            let field = sd.fields.iter().find(|(field, ..)| field == name).ok_or_else(unsupported)?;
            Ok((field, value))
        }).collect::<R<_>>()?,
        Expr::Call(constructor, arguments) if arguments.len() == sd.fields.len()
            && let Expr::Path(None, path) = strip_parens(constructor) =>
        {
            let base = prog.base_of(sid);
            let path = crate::program::PPath::of(path);
            if prog.struct_by_p(&path, Some(base)) != Some(base) || prog.fn_by_p(&path, Some(base)).is_some() {
                return Err(unsupported());
            }
            sd.fields.iter().zip(arguments).collect()
        }
        _ => return Err(unsupported()),
    };
    let mut ran_block = false;
    for ((_, ty, at), field) in initializers {
        match (ty, field) {
            (Ty::Array(et, n), Expr::Path(None, p)) if et.is_int() || **et == Ty::Bool => {
                let name = ident(p).ok_or_else(unsupported)?;
                let items = array_block_local(prog, stmts, name, **et, *n)?;
                ran_block = true;
                let (es, _) = prog.size_align(**et);
                for (i, x) in items.into_iter().enumerate() {
                    put_int(v, off + at + es * i as u32, es, x);
                }
            }
            (_, Expr::Lit(..)) => write(prog, field, *ty, v, off + at, depth + 1)?,
            _ => return Err(unsupported()),
        }
    }
    if ran_block { Ok(()) } else { Err(unsupported()) }
}

/// `Style::new().bold().fg_color(Some(c))`: a call of a struct's builder-style const method, `const fn m(mut self, ..)
/// -> Self { self.f = ..; self.g |= ..; self }` (anstyle's `Style`, clap's `Styles::styled`), on a receiver that is
/// itself such a struct's value: the struct literal it builds, its fields' new values put in. None where e is no such
/// call
fn const_builder_record(prog: &Program, e: &Expr, depth: u32) -> Option<R<Expr>> {
    use crate::parse::Stmt;
    if depth > 64 {
        return None;
    }
    let Expr::MethodCall(receiver, name, generics, args, _) = strip_parens(e) else { return None };
    if !generics.is_empty() {
        return None;
    }
    let owner @ Ty::Struct(sid) = const_builder_ty(prog, receiver, depth + 1)? else { return None };
    if prog.structs[sid as usize].is_enum {
        return None;
    }
    let method = prog.self_method_of(sid, name)?;
    let signature = &prog.sigs[method as usize];
    if !signature.generics.is_empty() || signature.impl_trait.is_some() || signature.is_unsafe
        || signature.params.first() != Some(&owner) || signature.ret != owner || signature.params.len() != args.len() + 1
    {
        return None;
    }
    let (parameters, body) = prog.const_fns.get(&prog.names[method as usize])?;
    if parameters.first().map(String::as_str) != Some("self") || parameters.len() != signature.params.len() {
        return None;
    }
    let Ok(Expr::Block(None, false, block)) = crate::parse::parse_expr(body) else { return None };
    let (Stmt::Expr(tail, false), statements) = block.stmts.split_last()? else { return None };
    let is_self = |x: &Expr| matches!(strip_parens(x), Expr::Path(None, p) if ident(p) == Some("self"));
    if !is_self(tail) {
        return None;
    }
    let field_of_self = |x: &Expr| match strip_parens(x) {
        Expr::Field(base, field, _) if is_self(base) => Some(field.clone()),
        _ => None,
    };
    let assignments: Vec<(String, Option<String>, Expr)> = statements.iter().map(|statement| match statement {
        Stmt::Expr(Expr::Assign(place, value, _), _) => Some((field_of_self(place)?, None, (**value).clone())),
        Stmt::Expr(Expr::AssignOp(op, place, value, _), _) => Some((field_of_self(place)?, Some(op.clone()), (**value).clone())),
        _ => None,
    }).collect::<Option<_>>()?;
    Some((|| {
        let mut record = const_record_of(prog, receiver, depth + 1)?;
        let arguments: Vec<(String, Expr)> = parameters[1..].iter().cloned().zip(args.iter().map(|a| Expr::Paren(Box::new(a.clone())))).collect();
        for (field, op, value) in assignments {
            let mut env = vec![("self".to_string(), Expr::Paren(Box::new(record.clone())))];
            env.extend(arguments.iter().cloned());
            let mut value = subst(prog, &value, &env)?;
            let Expr::Struct(_, fields, None) = &mut record else { unreachable!() };
            let slot = &mut fields.iter_mut().find(|(name, _)| *name == field).ok_or("unknown field in a constant builder method")?.1;
            if let Some(op) = op {
                value = Expr::Binary(op, Box::new(Expr::Paren(Box::new(slot.clone()))), Box::new(Expr::Paren(Box::new(value))), Default::default());
            }
            *slot = fold_const_fields(prog, &value, depth + 1);
        }
        Ok(record)
    })())
}

/// The type of a constant value, a call of a builder method of a struct (`Style::new().bold()`, whose receiver's type
/// the method returns) too
fn const_builder_ty(prog: &Program, e: &Expr, depth: u32) -> Option<Ty> {
    if depth > 64 {
        return None;
    }
    match strip_parens(e) {
        Expr::MethodCall(receiver, name, generics, _, _) if generics.is_empty() => {
            let owner @ Ty::Struct(sid) = const_builder_ty(prog, receiver, depth + 1)? else { return None };
            let method = prog.self_method_of(sid, name)?;
            (prog.sigs[method as usize].ret == owner).then_some(owner)
        }
        e => prog.const_ty_of(e),
    }
}

/// The struct literal of a constant struct value (const_builder_record's receiver): a literal of all its fields, a
/// builder method's call, a const fn's call, a tuple struct's constructor, a named constant
fn const_record_of(prog: &Program, e: &Expr, depth: u32) -> R<Expr> {
    if depth > 64 {
        return Err("constant is too deeply nested".into());
    }
    let e = strip_parens(e);
    if let Some(record) = const_builder_record(prog, e, depth + 1) {
        return record;
    }
    match e {
        Expr::Struct(path, fields, None) => {
            let Some(Ty::Struct(sid)) = prog.const_ty_of(e) else { return Err("unsupported constant record".into()) };
            if fields.len() != prog.structs[sid as usize].fields.len() {
                return Err("unsupported constant record".into());
            }
            Ok(Expr::Struct(path.clone(), fields.clone(), None))
        }
        Expr::Call(f, args) if let Expr::Path(None, p) = strip_parens(f)
            && prog.struct_by_p(&crate::program::PPath::of(p), None).is_none()
            && let Some(name) = prog.const_fn_name(p) =>
        {
            let (parameters, body) = &prog.const_fns[name];
            let mut tail = inline_const_fn(prog, parameters, body, args)?;
            // (`Self::PLAIN` / `Self { .. }` of the fn's impl: its type's name)
            if let Some(id) = prog.fn_by_p(&crate::program::PPath::of(p), None)
                && let Some(Ty::Struct(owner)) = prog.sigs[id as usize].self_ty
            {
                tail = self_named(&tail, &prog.structs[prog.base_of(owner) as usize].name);
            }
            const_record_of(prog, &tail, depth + 1)
        }
        Expr::Path(None, p) if let Some(ci) = ident(p).and_then(|id| prog.const_index.get(id).copied())
            .or_else(|| assoc_const(prog, p).map(|c| c.0))
            .or_else(|| {
                // (`crate::anstyle::Effects::BOLD`: the type's own two segments, as the flattened crates name it)
                let mut tail = p.clone();
                tail.global = false;
                tail.segs = p.segs.get(p.segs.len().checked_sub(2)?..)?.to_vec();
                (p.segs.len() > 2 && prog.strip_mods_p(&crate::program::PPath::of(p)).is_some_and(|q| q.segs.len() == 2))
                    .then(|| assoc_const(prog, &tail).map(|c| c.0)).flatten()
            })
            && prog.consts[ci as usize].stat.is_none() =>
        {
            let mut value = crate::parse::parse_expr(&prog.consts[ci as usize].expr)?;
            // (an associated constant's `Self(1 << 0)`: its type's)
            if let Some((owner, _)) = prog.consts[ci as usize].name.rsplit_once("::") {
                value = self_named(&value, owner);
            }
            const_record_of(prog, &value, depth + 1)
        }
        _ => prog.const_record_initializer(e, depth + 1),
    }
}

/// Evaluate a promoted array in its enclosing impl. Bind the caller's
/// `Self` before inlining a constructor whose own `Self` can be different.
pub fn eval_impl_array(prog: &Program, e: &Expr, ty: Ty, owner: u32) -> R<DataVal> {
    let name = &prog.structs[prog.base_of(owner) as usize].name;
    eval(prog, &self_named(e, name), ty)
}

/// e with the `Self` a path of it begins with (`Self::PLAIN`, `Self(1)`, `Self { .. }`) named `name`
fn self_named(e: &Expr, name: &str) -> Expr {
    let path = |p: &Path| {
        let mut p = p.clone();
        if let Some(first) = p.segs.first_mut().filter(|s| s.name == "Self") {
            first.name = name.to_string();
        }
        p
    };
    let r = |x: &Expr| Box::new(self_named(x, name));
    match e {
        Expr::Path(None, p) => Expr::Path(None, path(p)),
        Expr::Paren(x) => Expr::Paren(r(x)),
        Expr::Unary(op, x, span) => Expr::Unary(op.clone(), r(x), *span),
        Expr::Binary(op, a, b, span) => Expr::Binary(op.clone(), r(a), r(b), *span),
        Expr::Field(x, f, span) => Expr::Field(r(x), f.clone(), *span),
        Expr::Call(f, xs) => Expr::Call(r(f), xs.iter().map(|x| self_named(x, name)).collect()),
        Expr::MethodCall(x, m, types, args, span) => {
            Expr::MethodCall(r(x), m.clone(), types.clone(), args.iter().map(|a| self_named(a, name)).collect(), *span)
        }
        Expr::Struct(p, fields, None) => Expr::Struct(path(p), fields.iter().map(|(n, x)| (n.clone(), self_named(x, name))).collect(), None),
        Expr::Array(xs) => Expr::Array(xs.iter().map(|x| self_named(x, name)).collect()),
        Expr::Block(None, false, b) if let [crate::parse::Stmt::Expr(tail, false)] = b.stmts.as_slice() => self_named(tail, name),
        Expr::Tuple(xs) => Expr::Tuple(xs.iter().map(|x| self_named(x, name)).collect()),
        _ => e.clone(),
    }
}

/// `(S { f: x, .. }).f`, which a builder method's `self.f` becomes: x (and so in what it is part of)
fn fold_const_fields(prog: &Program, e: &Expr, depth: u32) -> Expr {
    if depth > 64 {
        return e.clone();
    }
    let r = |x: &Expr| Box::new(fold_const_fields(prog, x, depth + 1));
    match e {
        Expr::Field(base, field, span) => {
            let base = fold_const_fields(prog, base, depth + 1);
            // (of a named constant's value too, `Effects::BOLD.0`)
            let record = match strip_parens(&base) {
                Expr::Struct(..) => None,
                x => const_record_of(prog, x, depth + 1).ok(),
            };
            if let Expr::Struct(_, fields, None) = record.as_ref().unwrap_or_else(|| strip_parens(&base))
                && let Some((_, value)) = fields.iter().find(|(name, _)| name == field)
            {
                return Expr::Paren(Box::new(value.clone()));
            }
            Expr::Field(Box::new(base), field.clone(), *span)
        }
        Expr::Paren(x) => Expr::Paren(r(x)),
        Expr::Unary(op, x, span) => Expr::Unary(op.clone(), r(x), *span),
        Expr::Binary(op, a, b, span) => Expr::Binary(op.clone(), r(a), r(b), *span),
        Expr::Call(f, xs) => Expr::Call(f.clone(), xs.iter().map(|x| fold_const_fields(prog, x, depth + 1)).collect()),
        Expr::MethodCall(x, name, types, args, span) => {
            Expr::MethodCall(r(x), name.clone(), types.clone(), args.iter().map(|a| fold_const_fields(prog, a, depth + 1)).collect(), *span)
        }
        Expr::Struct(p, fields, None) => Expr::Struct(p.clone(), fields.iter().map(|(n, x)| (n.clone(), fold_const_fields(prog, x, depth + 1))).collect(), None),
        Expr::Tuple(xs) => Expr::Tuple(xs.iter().map(|x| fold_const_fields(prog, x, depth + 1)).collect()),
        _ => e.clone(),
    }
}

/// Select the first matching literal byte-string arm.
#[cold]
fn const_byte_match(prog: &Program, scrutinee: &Expr, arms: &[crate::parse::Arm], depth: u32) -> Option<R<Expr>> {
    use crate::parse::Pat;
    let (kind, bytes) = const_string_bytes(prog, scrutinee, depth + 1)?;
    if kind == ConstStringKind::Str {
        return None;
    }
    Some((|| {
        for arm in arms {
            let matched = match &arm.pat {
                Pat::Wild => true,
                Pat::Lit(pattern) => match const_string_bytes(prog, pattern, depth + 1) {
                    Some((ConstStringKind::ByteArray, pattern)) => pattern == bytes,
                    _ => return Err("expected a byte string pattern in a constant match".into()),
                },
                _ => return Err("unsupported byte string pattern in a constant match".into()),
            };
            if matched && arm.guard.as_ref().map_or(Ok(true), |guard| const_enum_if_condition(prog, guard, depth + 1))? {
                return Ok(arm.body.clone());
            }
        }
        Err("no matching arm in constant".into())
    })())
}

fn const_byte_first_chunk(prog: &Program, expression: &Expr, depth: u32) -> Option<(Ty, Expr)> {
    use crate::parse::{GArg, Ty as PTy};
    use crate::types::intern;
    let Expr::MethodCall(receiver, method, generics, args, span) = strip_parens(expression) else { return None };
    if method != "first_chunk" || !args.is_empty() {
        return None;
    }
    let (kind, bytes) = const_string_bytes(prog, receiver, depth + 1)?;
    if kind == ConstStringKind::Str {
        return None;
    }
    let length = match generics.as_slice() {
        [GArg::Const(value)] => prog.eval_const(value, depth + 1).ok()?,
        [GArg::Ty(PTy::Path(None, path))] => prog.eval_const(&Expr::Path(None, path.clone()), depth + 1).ok()?,
        _ => return None,
    };
    let length = u32::try_from(length).ok()?;
    let &option = prog.struct_index.get("Option")?;
    let array = Ty::Array(intern(Ty::U8), length);
    let ty = Ty::Struct(prog.instantiate(option, vec![Ty::Ref(false, intern(array))]).ok()?);
    let constructor = match bytes.get(..length as usize) {
        Some(chunk) => {
            let values = chunk.iter().map(|&byte| crate::program::typed_lit(i128::from(byte), Some(It::U8), span.start)).collect();
            let some = crate::parse::parse_expr("Some").ok()?;
            Expr::Call(Box::new(some), vec![Expr::Ref(false, Box::new(Expr::Array(values)))])
        }
        None => crate::parse::parse_expr("None").ok()?,
    };
    Some((ty, constructor))
}

/// Select a simple enum arm while evaluating all of the scrutinee's fields.
pub(crate) fn const_enum_match(prog: &Program, scrutinee: &Expr, arms: &[crate::parse::Arm], expected: Option<Ty>, depth: u32) -> Option<R<Expr>> {
    if let Some(result) = const_byte_match(prog, scrutinee, arms, depth) {
        return Some(result);
    }
    let chunk = const_byte_first_chunk(prog, scrutinee, depth + 1);
    let ty @ Ty::Struct(sid) = chunk.as_ref().map(|(ty, _)| *ty).or_else(|| prog.const_ty_of(scrutinee)).or_else(|| {
        // (also in parentheses: a const fn's argument put in for its parameter, `match (Kind::A) {..}`)
        let path = match strip_parens(scrutinee) {
            Expr::Call(function, _) => match strip_parens(function) {
                Expr::Path(None, path) => path,
                _ => return None,
            },
            Expr::Path(None, path) => path,
            _ => return None,
        };
        let normalized = crate::program::PPath::of(path);
        if let Some((sid, _)) = prog.variant_by_p(&normalized, None)
            && prog.structs[sid as usize].generics.is_empty()
        {
            return Some(Ty::Struct(sid));
        }
        if matches!(scrutinee, Expr::Call(..)) {
            prog.const_fn_name(path)?;
            let signature = &prog.sigs[prog.fn_by_p(&normalized, None)? as usize];
            return (!signature.is_generic()).then_some(signature.ret);
        }
        None
    }).or_else(|| {
        let Expr::Call(function, _) = strip_parens(scrutinee) else { return None };
        let Expr::Path(None, path) = strip_parens(function) else { return None };
        if prog.const_generic_fns.is_empty() { return None; }
        let function = prog.fn_by_p(&crate::program::PPath::of(path), None)?;
        prog.const_generic_fns.get(&prog.names[function as usize])?;
        use crate::parse::{Block, Stmt};
        let expression = Expr::Match(Box::new(scrutinee.clone()), arms.to_vec());
        let block = Block { stmts: vec![Stmt::Expr(expression, false)], spos: Default::default() };
        let (_, _, types) = crate::ast_infer::infer_const(prog, &crate::program::TyEnv::default(), &block, expected);
        types.types.get(&crate::ast_infer::expr_hash(scrutinee)).copied().flatten()
            .filter(|&ty| !prog.has_param(ty))
    })? else { return None };
    if !prog.structs[sid as usize].is_enum {
        return None;
    }
    Some((|| {
        let value = match chunk {
            Some((_, value)) => value,
            None => const_enum_value(prog, scrutinee, Some(ty), depth + 1)?,
        };
        eval_at(prog, &value, ty, depth + 1)?;
        for arm in arms {
            let Some(bindings) = const_enum_bindings(prog, &arm.pat, &value, sid, depth + 1)? else { continue };
            if let Some(guard) = &arm.guard {
                let guard = subst(prog, guard, &bindings)?;
                let (value, ty) = prog.eval_t(&guard, depth + 1, It::of_ty(Ty::Bool))?;
                if ty != Some(It::BOOL) && !crate::program::is_bool_expr(&guard) {
                    return Err("constant match guard must be boolean".into());
                }
                if !bool_from_bits(value) { continue; }
            }
            return subst(prog, &arm.body, &bindings);
        }
        Err("no matching arm in constant".into())
    })())
}

fn const_enum_bindings(prog: &Program, pattern: &crate::parse::Pat, value: &Expr, sid: u32, depth: u32) -> R<Option<Vec<(String, Expr)>>> {
    use crate::parse::Pat;
    let (path, payload) = match value {
        Expr::Call(target, arguments) => {
            let Expr::Path(None, path) = &**target else { return Err("unsupported constant enum constructor".into()) };
            (path, arguments.as_slice())
        }
        Expr::Path(None, path) => (path, &[][..]),
        _ => return Err("unsupported constant enum value".into()),
    };
    let variant = |path: &Path| {
        let (owner, index) = prog.variant_by_p(&crate::program::PPath::of(path), None)?;
        (prog.base_of(owner) == prog.base_of(sid)).then_some(index)
    };
    let selected = variant(path).ok_or("unsupported constant enum constructor")?;
    let fields = &prog.structs[sid as usize].variants[selected].fields;
    if fields.len() != payload.len() {
        return Err("incorrect constant enum payload arity".into());
    }
    let (path, patterns) = match pattern {
        Pat::Or(..) if fields.is_empty() => {
            return prog.const_enum_pattern(pattern, (sid, selected)).map(|hit| hit.then(Vec::new))
                .ok_or_else(|| "unsupported constant enum pattern".into());
        }
        Pat::Wild => return Ok(Some(Vec::new())),
        Pat::Ident(false, false, name, None) if let Some(index) = prog.structs[sid as usize].variants.iter()
            .position(|variant| variant.name == *name && variant.fields.is_empty()) =>
        {
            return Ok((index == selected).then(Vec::new));
        }
        Pat::Path(path) => (path, &[][..]),
        Pat::TupleStruct(path, patterns) => (path, patterns.as_slice()),
        _ => return Err("unsupported constant enum pattern".into()),
    };
    if variant(path).ok_or("unsupported constant enum pattern")? != selected {
        return Ok(None);
    }
    if patterns.len() != payload.len() { return Err("incorrect constant enum pattern arity".into()); }
    let mut bindings = Vec::new();
    for ((pattern, value), (_, ty, _)) in patterns.iter().zip(payload).zip(fields) {
        match pattern {
            Pat::Wild => {}
            Pat::Ident(false, _, name, None) => {
                let value = if let Some(ty) = It::of_ty(*ty) {
                    let (bits, _) = prog.eval_t(value, depth + 1, Some(ty))?;
                    crate::program::typed_lit(ty.wrap(bits), Some(ty), crate::parse::expr_pos(value))
                } else {
                    const_typed_record(prog, value, *ty).unwrap_or_else(|| value.clone())
                };
                bindings.push((name.clone(), value));
            }
            Pat::Tuple(items) if items.is_empty() && *ty == Ty::Unit => {}
            _ => return Err("unsupported constant enum payload pattern".into()),
        }
    }
    Ok(Some(bindings))
}

/// Preserve the instance of an inferred struct constructor when substituting an enum payload.
fn const_typed_record(prog: &Program, value: &Expr, ty: Ty) -> Option<Expr> {
    let Ty::Struct(id) = ty else { return None };
    let Expr::Struct(path, fields, rest) = strip_parens(value) else { return None };
    let definition = &prog.structs[id as usize];
    let base = definition.base?;
    if definition.args.is_empty() || prog.struct_by_p(&crate::program::PPath::of(path), None) != Some(base)
        || !path.segs.last()?.args.is_empty()
    {
        return None;
    }
    let mut path = path.clone();
    let pos = path.pos;
    let template = &prog.structs[base as usize];
    path.segs.last_mut()?.args = definition.args.iter().enumerate().map(|(index, ty)| {
        // Length parameters and real unit arrays share the same type encoding.
        let length = crate::types::CONST_LEN_BASE + u32::try_from(index).ok()?;
        if !template.fields.iter().any(|(_, ty, _)| matches!(ty, Ty::Array(_, n) if *n == length)) {
            return None;
        }
        let bits = u64::try_from(ty.const_argument_bits()?).ok()?;
        Some(crate::parse::GArg::Const(Expr::Lit(bits.to_string(), pos)))
    }).collect::<Option<_>>()?;
    Some(Expr::Struct(path, fields.clone(), rest.clone()))
}

fn const_enum_value(prog: &Program, expression: &Expr, expected: Option<Ty>, depth: u32) -> R<Expr> {
    if depth > 64 {
        return Err("constant is too deeply nested".into());
    }
    match expression {
        Expr::Paren(inner) => const_enum_value(prog, inner, expected, depth + 1),
        Expr::Block(None, _, block) | Expr::Const(block) => {
            let tail = inline_const_block(prog, block, Vec::new())?;
            const_enum_value(prog, &tail, expected, depth + 1)
        }
        Expr::If(condition, yes, Some(no)) => {
            if const_enum_if_condition(prog, condition, depth)? {
                let tail = inline_const_block(prog, yes, Vec::new())?;
                const_enum_value(prog, &tail, expected, depth + 1)
            } else {
                const_enum_value(prog, no, expected, depth + 1)
            }
        }
        Expr::Match(scrutinee, arms) => {
            let selected = const_enum_match(prog, scrutinee, arms, expected, depth + 1)
                .ok_or("unsupported enum match in a constant")??;
            const_enum_value(prog, &selected, expected, depth + 1)
        }
        Expr::Call(target, args)
            if let Expr::Path(None, path) = strip_parens(target)
                && let Some((name, function, const_args)) = enum_const_function(prog, path, expected) =>
        {
            let (parameters, body) = function;
            let args = static_const_args(prog, name, args, depth + 1)?;
            let tail = match inline_enum_const_fn(prog, parameters, body, &args, const_args.clone(), depth + 1) {
                Ok(tail) => tail,
                Err(error) if !const_args.is_empty() && let Some(result) = expected && matches!(error.as_str(),
                    "unsupported const fn body in a constant" | "unsupported expression in a const fn of a constant") => {
                    run_enum_const_fn(prog, path, result, function, &args, const_args, depth + 1)?
                }
                Err(error) => return Err(error),
            };
            const_enum_value(prog, &tail, expected, depth + 1)
        }
        Expr::Path(None, path) => {
            if prog.variant_by_p(&crate::program::PPath::of(path), None).is_some() {
                return Ok(expression.clone());
            }
            let index = ident(path).and_then(|name| prog.const_index.get(name).copied())
                .or_else(|| assoc_const(prog, path).map(|(index, _)| index));
            if let Some(index) = index && prog.consts[index as usize].stat.is_none() {
                let initializer = crate::parse::parse_expr(&prog.consts[index as usize].expr)?;
                return const_enum_value(prog, &initializer, expected, depth + 1);
            }
            Ok(expression.clone())
        }
        _ => Ok(expression.clone()),
    }
}

fn enum_const_function<'a>(prog: &'a Program, path: &'a Path, result: Option<Ty>) -> Option<(&'a str, &'a (Vec<String>, String), Vec<(String, Expr)>)> {
    if let Some(name) = prog.const_fn_name(path) {
        return Some((name, &prog.const_fns[name], Vec::new()));
    }
    generic_const_function(prog, path, result?, None)
}

fn generic_const_function<'a>(prog: &'a Program, path: &Path, result: Ty, env: Option<&crate::program::TyEnv>) -> Option<(&'a str, &'a (Vec<String>, String), Vec<(String, Expr)>)> {
    if prog.const_generic_fns.is_empty() {
        return None;
    }
    let id = prog.fn_by_p(&crate::program::PPath::of(path), None)?;
    let name = &prog.names[id as usize];
    let function = prog.const_generic_fns.get(name)?;
    let signature = &prog.sigs[id as usize];
    let solved = const_call_type_arguments(prog, path, signature, result, env)?;
    // (a parameter's value as its type's literal: `const N: u32` is `9u32`)
    let bindings = signature.generics.iter().zip(solved).map(|((name, bounds), value)| {
        let value = u64::try_from(value.const_argument_bits()?).ok()?;
        let ty = bounds.iter().find_map(|bound| bound.strip_prefix(crate::types::CONST_GENERIC)?.strip_prefix(':'))
            .filter(|ty| matches!(*ty, "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize"))
            .unwrap_or("usize");
        Some((name.clone(), Expr::Lit(format!("{value}{ty}"), path.pos)))
    }).collect::<Option<_>>()?;
    Some((name, function, bindings))
}

fn const_call_type_arguments(prog: &Program, path: &Path, signature: &crate::program::FnSig, result: Ty, env: Option<&crate::program::TyEnv>) -> Option<Vec<Ty>> {
    let mut solved = written_const_arguments(prog, path, signature, env)?;
    if !prog.match_ty_exact(signature.ret, result, &mut solved) {
        return None;
    }
    solved.into_iter().collect()
}

fn written_const_arguments(prog: &Program, path: &Path, signature: &crate::program::FnSig, env: Option<&crate::program::TyEnv>) -> Option<Vec<Option<Ty>>> {
    use crate::parse::GArg;

    let mut solved = vec![None; signature.generics.len()];
    let written = path.segs.last()?.args.iter().filter(|arg| !matches!(arg, GArg::Lifetime(_)));
    if written.clone().count() > solved.len() {
        return None;
    }
    for ((argument, slot), (_, bounds)) in written.zip(&mut solved).zip(&signature.generics) {
        let syntax = match argument {
            GArg::Const(expr) => {
                if crate::ast_types::infer_array_len(expr) { continue; }
                crate::ast_types::const_arg_syn(expr).ok()?
            }
            GArg::Ty(crate::parse::Ty::Infer) => continue,
            GArg::Ty(crate::parse::Ty::Path(None, name)) if bounds.first().map(String::as_str) == Some(crate::types::CONST_GENERIC) => {
                crate::ast_types::const_arg_syn(&Expr::Path(None, name.clone())).ok()?
            }
            GArg::Ty(ty) => crate::ast_types::tysyn(ty, None).ok()?,
            _ => return None,
        };
        *slot = Some(env.map_or_else(|| prog.resolve(&syntax), |env| prog.resolve_env(&syntax, env)).ok()?);
    }
    Some(solved)
}

/// Resolve a generic associated array constant initialized by a const function call.
fn generic_array_assoc_value(prog: &Program, path: &Path, result: Ty, depth: u32) -> Option<R<Expr>> {
    let [_, member] = path.segs.as_slice() else { return None };
    if !member.args.is_empty() || member.fn_args.is_some() {
        return None;
    }
    let owner @ Ty::Struct(id) = prog.path_self(path, &crate::program::TyEnv::default())? else { return None };
    if prog.has_param(owner) {
        return None;
    }
    let base = prog.base_of(id);
    let owner_name = &prog.structs[base as usize].name;
    let index = *prog.const_index.get(&format!("{owner_name}::{}", member.name))?;
    if prog.const_group.contains_key(&index) {
        return None;
    }
    let decl = prog.const_generics.get(&index)?;
    let mut solved = vec![None; decl.params.len()];
    if !prog.match_ty_exact(decl.self_ty, owner, &mut solved) {
        return None;
    }
    let solved = solved.into_iter().collect::<Option<Vec<_>>>()?;
    let constant = &prog.consts[index as usize];
    if prog.subst(constant.ty, &solved) != result {
        return None;
    }
    let Expr::Call(callee, args) = prog.const_initializer(&constant.name, &constant.expr).ok()? else { return None };
    let Expr::Path(None, callee) = strip_parens(&callee) else { return None };
    let env = crate::program::TyEnv {
        self_ty: Some(owner),
        self_sid: Some(base),
        params: decl.params.iter().cloned().zip(solved).collect(),
    };
    let (name, function, bindings) = generic_const_function(prog, callee, result, Some(&env))?;
    Some(static_const_args(prog, name, &args, depth)
        .and_then(|args| run_enum_const_fn(prog, callee, result, function, &args, bindings, depth)))
}

pub(crate) const UNSUPPORTED_RECORD_VALUE: &str = "unsupported struct / enum constant";

/// Substitute a receiver and its const parameters into an inherent method.
pub(crate) fn expand_const_view(prog: &Program, receiver: &Expr, method: &str, depth: u32) -> Option<R<(Expr, Ty)>> {
    if depth > 64 {
        return None;
    }
    let owner @ Ty::Struct(id) = prog.const_ty_of(receiver).or_else(|| {
        let Expr::Path(None, path) = strip_parens(receiver) else { return None };
        prog.const_unit_variant(path).map(|(id, _)| Ty::Struct(id))
    })? else { return None };
    let method = prog.self_method_of(id, method)?;
    let signature = &prog.sigs[method as usize];
    let [parameter] = signature.params.as_slice() else { return None };
    let (template, owned) = match parameter {
        Ty::Ref(false, template) => (**template, false),
        template @ Ty::Struct(_) => (*template, true),
        _ => return None,
    };
    if signature.impl_trait.is_some() || signature.is_unsafe {
        return None;
    }
    let name = &prog.names[method as usize];
    let (parameters, body) = if signature.generics.is_empty() {
        prog.const_fns.get(name)?
    } else {
        prog.const_generic_fns.get(name)?
    };
    let mut args = vec![None; signature.generics.len()];
    if !prog.match_ty_exact(template, owner, &mut args) {
        return None;
    }
    let args = args.into_iter().collect::<Option<Vec<_>>>()?;
    let bindings: Vec<(String, Expr)> = signature.generics.iter().zip(&args).map(|((name, _), ty)| {
        let bits = ty.const_argument_bits()?;
        Some((name.clone(), crate::program::typed_lit(bits as i128, It::of_ty(Ty::Usize), Default::default())))
    }).collect::<Option<_>>()?;
    let [parameter_name] = parameters.as_slice() else { return None };
    let ret = prog.subst(signature.ret, &args);
    Some((|| {
        // Check the receiver even when the method body does not use it.
        eval_at(prog, receiver, owner, depth + 1)?;
        // The interpreter executes let initializers. Substitution alone can omit
        // an initializer whose binding is not subsequently read.
        if !crate::program::names_word(body, "let") {
            match inline_enum_const_fn(prog, parameters, body, std::slice::from_ref(receiver), bindings.clone(), depth + 1) {
                Err(error) if error.starts_with("unsupported") => {}
                result => return result.map(|value| (value, ret)),
            }
        }
        run_const_record_method(
            prog, receiver, body, id, signature, &args, bindings, parameter_name, owned, ret, depth + 1,
        ).map(|value| (value, ret))
    })())
}

fn run_const_record_method(
    prog: &Program, receiver: &Expr, body: &str, owner: u32, signature: &crate::program::FnSig,
    args: &[Ty], bindings: Vec<(String, Expr)>, parameter: &str, owned: bool, result: Ty, depth: u32,
) -> R<Expr> {
    let receiver_ty = Ty::Struct(owner);
    let receiver = if owned && let Ok(record) = prog.const_record_initializer(receiver, depth + 1) {
        let record = const_typed_record(prog, &record, receiver_ty).unwrap_or(record);
        let Expr::Struct(path, fields, None) = record else { unreachable!() };
        let fields = fields.into_iter().map(|(field, expr)| {
            let ty = prog.field(owner, &field).ok_or("unknown field of constant receiver")?.0;
            let value = if matches!(ty, Ty::Array(..)) {
                const_array_value(prog, &expr, ty, depth + 1)?
            } else {
                expr
            };
            Ok((field, value))
        }).collect::<R<Vec<_>>>()?;
        Expr::Struct(path, fields, None)
    } else {
        receiver.clone()
    };
    let mut env = vec![(parameter.to_string(), CVal::Record(receiver))];
    for (name, value) in bindings {
        let (value, kind) = prog.eval_t(&value, depth + 1, None)?;
        env.push((name, CVal::Int(value, kind)));
    }
    let type_env = crate::program::TyEnv {
        self_ty: Some(receiver_ty),
        self_sid: Some(owner),
        params: signature.generics.iter().zip(args).map(|((name, _), &ty)| (name.clone(), ty)).collect(),
    };
    let Expr::Block(None, _, block) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
    let parameter_ty = prog.subst(signature.params[0], args);
    let locals = crate::ast_infer::const_fn_locals(prog, &type_env, &block, &[(parameter.into(), parameter_ty)], result);
    let ArrayFlow::Return(value) = run_array_const_block(prog, &block.stmts, &mut env, None, Some(&locals))? else {
        return Err("missing constant method result".into());
    };
    Ok(*value)
}

/// Read an array reborrow after a pointer cast to a same-size byte array.
pub(crate) fn const_cast_byte_array(prog: &Program, expr: &Expr, len: u32, depth: u32) -> Option<R<Vec<u8>>> {
    use crate::parse::Ty as SyntaxTy;
    let Expr::Ref(false, value) = strip_parens(expr) else { return None };
    let Expr::Unary(op, pointer, _) = strip_parens(value) else { return None };
    let Expr::Cast(source, target) = strip_parens(pointer) else { return None };
    let SyntaxTy::Ptr(false, target) = target.as_ref() else { return None };
    let Ty::Array(Ty::U8, written_len) = prog.resolve(&crate::ast_types::tysyn(target, None).ok()?).ok()? else { return None };
    let Expr::MethodCall(array, method, generics, args, _) = strip_parens(source) else { return None };
    if op != "*" || method != "as_ptr" || len != written_len || !generics.is_empty() || !args.is_empty() {
        return None;
    }
    let ty @ Ty::Array(element, count) = prog.const_ty_of(array)? else { return None };
    let byte_element = match *element {
        Ty::U8 => true,
        Ty::Struct(id) => {
            let sd = &prog.structs[id as usize];
            sd.is_enum && sd.variants.iter().all(|variant| variant.fields.is_empty())
                && prog.reprs.get(&sd.name) == Some(&Ty::U8)
        }
        _ => false,
    };
    if !byte_element || count != len || prog.prim_self_method(ty, "as_ptr").is_some() {
        return None;
    }
    Some(eval_at(prog, array, ty, depth + 1).and_then(|value| {
        if value.relocs.is_empty() { Ok(value.bytes) } else { Err("cannot read constant pointer bytes as integers".into()) }
    }))
}

/// A const constructor can derive its const parameters from the lengths of its array arguments.
pub(crate) fn const_tuple_constructor(prog: &Program, path: &Path, arguments: &[Expr], expected: Option<Ty>, depth: u32) -> Option<R<Expr>> {
    if depth > 64 || prog.const_generic_fns.is_empty() || path.segs.last().is_some_and(|method| !method.args.is_empty()) {
        return None;
    }
    let id = prog.fn_by_p(&crate::program::PPath::of(path), None)?;
    let signature = &prog.sigs[id as usize];
    let Ty::Struct(result) = signature.ret else { return None };
    if expected.is_some_and(|ty| ty != signature.ret) {
        return None;
    }
    let definition = &prog.structs[result as usize];
    if definition.is_enum || definition.fields.is_empty() || signature.has_self || signature.params.len() != arguments.len()
        || definition.fields.iter().enumerate().any(|(n, (field, ty, _))| field.parse::<usize>() != Ok(n) || !(It::of_ty(*ty).is_some() || matches!(ty, Ty::Array(..))))
    {
        return None;
    }
    let (parameters, body) = prog.const_generic_fns.get(&prog.names[id as usize])?;
    let mut solved = vec![None; signature.generics.len()];
    let mut values = Vec::with_capacity(parameters.len());
    for ((parameter, &template), value) in parameters.iter().zip(&signature.params).zip(arguments) {
        if let Ty::Array(element @ Ty::Struct(sid), _) = template
            && prog.structs[*sid as usize].is_enum
        {
            let count = match strip_parens(value) {
                Expr::Array(items) => u32::try_from(items.len()).ok()?,
                Expr::Repeat(_, len) => u32::try_from(prog.eval_const(len, depth + 1).ok()?).ok()?,
                _ => return None,
            };
            let array = Ty::Array(element, count);
            if !prog.match_ty_exact(template, array, &mut solved) {
                return None;
            }
            let value = nested_array_value(prog, value, array, depth + 1);
            values.push((parameter.clone(), value.map(|value| CVal::NestedArray(value, array))));
            continue;
        }
        let Ty::Ref(false, Ty::Array(element, _)) = template else { return None };
        let (array, array_ty) = match strip_parens(value) {
            Expr::Ref(false, array) => {
                let array_ty = prog.const_ty_of(array).or_else(|| {
                    let count = match strip_parens(array) {
                        Expr::Array(items) => u32::try_from(items.len()).ok()?,
                        Expr::Repeat(_, length) => u32::try_from(prog.eval_const(length, depth + 1).ok()?).ok()?,
                        _ => return None,
                    };
                    Some(Ty::Array(*element, count))
                })?;
                (array.as_ref(), array_ty)
            }
            literal @ Expr::Lit(text, _) if **element == Ty::U8 => {
                let (true, bytes) = str_lit(text)? else { return None };
                (literal, Ty::Array(*element, u32::try_from(bytes.len()).ok()?))
            }
            _ => return None,
        };
        let array_ty @ Ty::Array(..) = array_ty else { return None };
        if !prog.match_ty_exact(template, Ty::Ref(false, crate::types::intern(array_ty)), &mut solved) {
            return None;
        }
        values.push((parameter.clone(), array_view_value(prog, array, array_ty, depth + 1)));
    }
    let solved = solved.into_iter().collect::<Option<Vec<_>>>()?;
    let mut const_params = Vec::with_capacity(solved.len());
    for ((name, _), ty) in signature.generics.iter().zip(&solved) {
        let bits = ty.const_argument_bits()?;
        values.push((name.clone(), Ok(CVal::Int(bits as i128, It::of_ty(Ty::Usize)))));
        const_params.push((name.clone(), *ty));
    }
    Some((|| {
        let Expr::Block(None, _, block) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
        let type_env = crate::program::TyEnv { self_ty: Some(signature.ret), self_sid: Some(result), params: const_params };
        let param_types: Vec<_> = parameters.iter().zip(&signature.params)
            .map(|(name, &ty)| (name.clone(), prog.subst(ty, &solved))).collect();
        let locals = crate::ast_infer::const_fn_locals(prog, &type_env, &block, &param_types, signature.ret);
        let mut values = values.into_iter().map(|(name, value)| Ok((name, value?))).collect::<R<Vec<_>>>()?;
        let ArrayFlow::Return(value) = run_array_const_block(prog, &block.stmts, &mut values, None, Some(&locals))? else {
            return Err("missing constant constructor result".into());
        };
        Ok(*value)
    })())
}

/// Evaluate a const function that consumes array values or borrows slices.
fn const_array_function(prog: &Program, path: &Path, arguments: &[Expr], result: Ty, depth: u32) -> Option<R<Expr>> {
    let id = prog.fn_by_p(&crate::program::PPath::of(path), None)?;
    let signature = &prog.sigs[id as usize];
    if signature.has_self || !signature.is_const || signature.params.len() != arguments.len()
        || !signature.params.iter().any(|ty| matches!(ty, Ty::Array(..) | Ty::Ref(false, Ty::Slice(_)) | Ty::Char))
    {
        return None;
    }
    let name = &prog.names[id as usize];
    let (parameters, body) = prog.const_generic_fns.get(name).or_else(|| prog.const_fns.get(name))?;
    let mut solved = written_const_arguments(prog, path, signature, None)?;
    if !prog.match_ty_exact(signature.ret, result, &mut solved) {
        return None;
    }
    // (a length only the arguments give, rav1e's `const fn cdf<const VARS: usize, const LEN: usize>(vars: [u16; VARS])
    //  -> [u16; LEN]`)
    if solved.iter().any(Option::is_none)
        && !signature.params.iter().zip(arguments).filter(|(ty, _)| matches!(ty, Ty::Array(..))).all(|(&ty, argument)| {
            array_argument_type(prog, argument, ty, depth + 1).is_some_and(|actual| prog.match_ty_exact(ty, actual, &mut solved))
        })
    {
        return None;
    }
    let solved = solved.into_iter().collect::<Option<Vec<_>>>()?;
    let parameter_types: Vec<_> = parameters.iter().zip(&signature.params)
        .map(|(name, &ty)| (name.clone(), prog.subst(ty, &solved))).collect();
    let is_primitive = |ty: Ty| ty.is_int() || ty == Ty::Bool;
    if !parameter_types.iter().all(|(_, ty)| match ty {
        Ty::Array(element, _) => {
            let mut element = *element;
            while let Ty::Array(inner, _) = element {
                element = inner;
            }
            is_primitive(*element)
        }
        Ty::Ref(false, Ty::Slice(element)) => is_primitive(**element),
        ty => is_primitive(*ty) || *ty == Ty::Char,
    }) {
        return None;
    }
    Some((|| {
        let mut values = Vec::with_capacity(parameters.len() + solved.len());
        for ((name, bounds), &ty) in signature.generics.iter().zip(&solved) {
            if bounds.as_slice() == [crate::types::CONST_GENERIC] {
                let bits = ty.const_argument_bits().ok_or("expected a constant argument")?;
                values.push((name.clone(), CVal::Int(bits as i128, It::of_ty(Ty::Usize))));
            }
        }
        for ((name, ty), value) in parameter_types.iter().zip(arguments) {
            let value = match *ty {
                Ty::Array(Ty::Array(..), _) => CVal::NestedArray(nested_array_value(prog, value, *ty, depth + 1)?, *ty),
                Ty::Array(element, count) => const_array_argument(prog, value, *element, count, depth + 1)?,
                Ty::Ref(false, Ty::Slice(element)) => const_slice_argument(prog, value, **element, depth + 1)?,
                ty => {
                    let kind = if ty == Ty::Char { It::CHAR } else { scalar_argument_kind(ty)? };
                    let value = prog.typed_const_argument(value, kind, depth + 1, "mismatched constant argument type (E0308)", None)?;
                    if ty == Ty::Bool { CVal::Bool(bool_from_bits(value)) } else { CVal::Int(value, Some(kind)) }
                }
            };
            values.push((name.clone(), value));
        }
        let Expr::Block(None, _, block) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
        let type_env = crate::program::TyEnv {
            params: signature.generics.iter().zip(solved).map(|((name, _), ty)| (name.clone(), ty)).collect(),
            ..Default::default()
        };
        let locals = crate::ast_infer::const_fn_locals(prog, &type_env, &block, &parameter_types, result);
        let ArrayFlow::Return(value) = run_array_const_block(prog, &block.stmts, &mut values, None, Some(&locals))? else {
            return Err("missing return value in a constant call".into());
        };
        Ok(*value)
    })())
}

/// The type of an array argument whose parameter is written `ty`: its lengths are the value's
fn array_argument_type(prog: &Program, value: &Expr, ty: Ty, depth: u32) -> Option<Ty> {
    let Ty::Array(element, _) = ty else { return Some(ty) };
    let (count, first) = match strip_parens(value) {
        Expr::Array(items) => (items.len() as u64, items.first()),
        Expr::Repeat(item, len) => (u64::try_from(prog.eval_const(len, depth).ok()?).ok()?, Some(&**item)),
        value => return prog.const_ty_of(value),
    };
    let element = first.map_or(Some(*element), |first| array_argument_type(prog, first, *element, depth))?;
    Some(Ty::Array(crate::types::intern(element), u32::try_from(count).ok()?))
}

fn scalar_argument_kind(ty: Ty) -> R<It> {
    if ty == Ty::Bool { Ok(It::BOOL) } else { It::of_ty(ty).ok_or_else(|| "unsupported constant argument type".into()) }
}

fn const_array_argument(prog: &Program, value: &Expr, element: Ty, count: u32, depth: u32) -> R<CVal> {
    let expected = Ty::Array(crate::types::intern(element), count);
    let kind = scalar_argument_kind(element)?;
    let evaluate = |expr: &Expr| prog.typed_const_argument(expr, kind, depth + 1, "mismatched array element type (E0308)", None);
    let items = match strip_parens(value) {
        Expr::Array(items) if items.len() == count as usize => items.iter().map(evaluate).collect::<R<Vec<_>>>()?,
        Expr::Repeat(item, len) if prog.eval_const(len, depth + 1)? == i128::from(count) => vec![evaluate(item)?; count as usize],
        Expr::Array(..) | Expr::Repeat(..) => return Err(format!("expected an array with {count} elements (E0308)")),
        _ => {
            if prog.const_ty_of(value).is_some_and(|actual| actual != expected) {
                return Err("mismatched array argument type (E0308)".into());
            }
            return array_view_value(prog, value, expected, depth + 1);
        }
    };
    Ok(CVal::Arr(items, Some(kind), element == Ty::Bool))
}

fn const_slice_argument(prog: &Program, value: &Expr, element: Ty, depth: u32) -> R<CVal> {
    if let Expr::Ref(false, array) = strip_parens(value) {
        let array = strip_parens(array);
        let count = match array {
            Expr::Array(items) => u32::try_from(items.len()).ok(),
            Expr::Repeat(_, count) => u32::try_from(prog.eval_const(count, depth + 1)?).ok(),
            _ => match prog.const_ty_of(array) {
                Some(Ty::Array(actual, count)) if *actual == element => Some(count),
                _ => None,
            },
        };
        if let Some(count) = count {
            return const_array_argument(prog, array, element, count, depth + 1);
        }
    }
    if element == Ty::U8
        && let Some((kind, bytes)) = const_string_bytes(prog, value, depth + 1)
        && kind != ConstStringKind::Str
    {
        return Ok(CVal::Bytes(bytes));
    }
    let ty = Ty::Ref(false, crate::types::intern(Ty::Slice(crate::types::intern(element))));
    let data = eval_at(prog, value, ty, depth + 1)?;
    let [(0, DRef::Anon(backing))] = data.relocs.as_slice() else { return Err("unsupported constant slice backing".into()) };
    let length = usize::try_from(u64::from_le_bytes(data.bytes[8..16].try_into().unwrap()))
        .map_err(|_| "invalid constant slice length")?;
    let width = prog.size_align(element).0 as usize;
    let bytes = length.checked_mul(width).and_then(|end| backing.bytes.get(..end))
        .ok_or("constant slice exceeds its backing array")?;
    if !backing.relocs.is_empty() {
        return Err("unsupported reference element in a constant slice".into());
    }
    Ok(unpack_scalar_array(bytes, width, scalar_argument_kind(element)?))
}

/// Materialize array elements as typed expressions for subsequent record projections.
pub(crate) fn const_array_value(prog: &Program, array: &Expr, ty: Ty, depth: u32) -> R<Expr> {
    match array_view_value(prog, array, ty, depth)? {
        CVal::Record(array) => Ok(array),
        CVal::Arr(items, kind, _) => Ok(Expr::Array(items.into_iter()
            .map(|value| crate::program::typed_lit(value, kind, Default::default())).collect())),
        _ => Err("unsupported array in a constant record".into()),
    }
}

/// A row copied from a named constant table is itself an array
/// local. Compute the table once for successive calls with new indices.
fn const_table_row(prog: &Program, id: u32, base: &Expr, index: &Expr, pos: crate::parse::Pos) -> Option<R<CVal>> {
    let def = &prog.consts[id as usize];
    if def.stat.is_some() || prog.const_generics.contains_key(&id) {
        return None;
    }
    let Ty::Array(Ty::Array(element, width), rows) = def.ty else { return None };
    let kind = scalar_argument_kind(**element).ok()?;
    Some((|| {
        let index = prog.eval_const_as(index, Ty::Usize)?;
        if index < 0 || index >= i128::from(rows) {
            return Err(crate::program::placed_at(
                format!("index out of bounds: the length is {rows} but the index is {index} (E0080)"), pos,
            ));
        }
        let slot = &prog.const_table.0;
        let cached = slot.lock().unwrap().as_ref().filter(|(key, _)| *key == id).map(|(_, bytes)| bytes.clone());
        let bytes = if let Some(hit) = cached {
            hit
        } else {
            // Evaluation may recursively read another table.
            let data = eval_at(prog, base, def.ty, 0)?;
            let bytes = std::sync::Arc::new(data.bytes);
            if bytes.len() <= 1 << 20 {
                *slot.lock().unwrap() = Some((id, bytes.clone()));
            }
            bytes
        };
        let size = prog.size_align(**element).0 as usize;
        let stride = *width as usize * size;
        let start = index as usize * stride;
        Ok(unpack_scalar_array(&bytes[start..start + stride], size, kind))
    })())
}

/// Preserve each element's type while substituting a by-reference array argument in a const body.
fn array_view_value(prog: &Program, array: &Expr, ty: Ty, depth: u32) -> R<CVal> {
    let Ty::Array(element, count) = ty else { return Err("expected an array reference in constant call".into()) };
    let packed = eval_at(prog, array, ty, depth + 1)?;
    if !packed.relocs.is_empty() {
        return Err("unsupported reference element in a constant array".into());
    }
    let size = prog.size_align(*element).0 as usize;
    if size > 0 && size <= 16 && let Ok(kind) = scalar_argument_kind(*element) {
        return Ok(unpack_scalar_array(&packed.bytes, size, kind));
    }
    if let Ty::Struct(id) = *element && size == 1 {
        let definition = &prog.structs[id as usize];
        if definition.is_enum && definition.variants.iter().all(|variant| variant.fields.is_empty())
            && prog.reprs.get(&definition.name) == Some(&Ty::U8)
        {
            let items = packed.bytes.iter().map(|&byte| {
                let variant = definition.variants.iter().find(|variant| variant.discr == i128::from(byte))
                    .ok_or("invalid discriminant in a constant array")?;
                crate::parse::parse_expr(&format!("{}::{}", definition.name, variant.name))
            }).collect::<R<Vec<_>>>()?;
            return Ok(CVal::Record(Expr::Array(items)));
        }
    }
    Err(format!("unsupported element type in a constant array of length {count}"))
}

fn unpack_scalar_array(bytes: &[u8], width: usize, kind: It) -> CVal {
    let items = bytes.chunks_exact(width).map(|slot| {
        let mut bytes = [0; 16];
        bytes[..width].copy_from_slice(slot);
        kind.wrap(i128::from_le_bytes(bytes))
    }).collect();
    CVal::Arr(items, Some(kind), kind == It::BOOL)
}

/// The value of an array of arrays of integers or bools from its bytes, each element a literal of its type.
fn unpack_nested_array(prog: &Program, bytes: &[u8], ty: Ty) -> R<Expr> {
    let Ty::Array(element, _) = ty else { return Err("expected an array in a constant".into()) };
    let width = prog.size_align(*element).0 as usize;
    if width == 0 {
        return Err("unsupported zero-sized element in a constant array".into());
    }
    if let Ty::Array(..) = element {
        return Ok(Expr::Array(bytes.chunks_exact(width).map(|part| unpack_nested_array(prog, part, *element)).collect::<R<_>>()?));
    }
    let kind = scalar_argument_kind(*element)?;
    let CVal::Arr(items, ..) = unpack_scalar_array(bytes, width, kind) else { return Err("expected an array in a constant".into()) };
    Ok(Expr::Array(items.into_iter().map(|value| {
        if kind == It::BOOL {
            Expr::Lit(bool_from_bits(value).to_string(), Default::default())
        } else {
            crate::program::typed_lit(value, Some(kind), Default::default())
        }
    }).collect()))
}

fn const_enum_if_condition(prog: &Program, condition: &Expr, depth: u32) -> R<bool> {
    let (value, ty) = prog.eval_t(condition, depth + 1, It::of_ty(Ty::Bool))?;
    if ty != Some(It::BOOL) && !crate::program::is_bool_expr(condition) {
        return Err("constant if condition must be boolean".into());
    }
    Ok(bool_from_bits(value))
}

/// An enum-returning const function can exit at a leading guard before its tail.
fn inline_enum_const_fn(prog: &Program, parameters: &[String], src: &str, args: &[Expr], mut env: Vec<(String, Expr)>, depth: u32) -> R<Expr> {
    use crate::parse::Stmt;

    if parameters.len() != args.len() {
        return Err("wrong number of arguments in a constant call".into());
    }
    env.extend(parameters.iter().cloned().zip(args.iter().map(|arg| Expr::Paren(Box::new(arg.clone())))));
    let Expr::Block(_, _, block) = crate::parse::parse_expr(src)? else { return Err("unsupported const fn".into()) };
    let mut stmts = block.stmts.as_slice();
    while let Some((Stmt::Expr(Expr::If(condition, yes, None), _), rest)) = stmts.split_first() {
        let [Stmt::Expr(Expr::Return(Some(value), _), _)] = yes.stmts.as_slice() else { break };
        let condition = subst(prog, condition, &env)?;
        if const_enum_if_condition(prog, &condition, depth)? {
            return subst(prog, value, &env);
        }
        stmts = rest;
    }
    if let [Stmt::Expr(Expr::If(condition, yes, Some(no)), false)] = stmts
        && let Ok(condition) = subst(prog, condition, &env)
        && let Ok(selected) = const_enum_if_condition(prog, &condition, depth)
    {
        return if selected { inline_const_block(prog, yes, env) } else { subst(prog, no, &env) };
    }
    inline_const_stmts(prog, stmts, env)
}

fn run_enum_const_fn(prog: &Program, path: &Path, result: Ty, (parameters, body): &(Vec<String>, String), args: &[Expr], bindings: Vec<(String, Expr)>, depth: u32) -> R<Expr> {
    if parameters.len() != args.len() {
        return Err("wrong number of arguments in a constant call".into());
    }
    let Expr::Block(None, _, block) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
    let id = prog.fn_by_p(&crate::program::PPath::of(path), None).ok_or("unsupported const fn")?;
    let signature = &prog.sigs[id as usize];
    let const_params: Vec<_> = bindings.iter().map(|(name, value)| {
        let value = prog.eval_const_as(value, Ty::Usize)?;
        Ok((name.clone(), Ty::const_argument(value as u128)))
    }).collect::<R<_>>()?;
    let const_args: Vec<_> = const_params.iter().map(|(_, ty)| *ty).collect();
    let self_ty = signature.self_ty.map(|owner| prog.subst(owner, &const_args));
    let self_sid = match self_ty { Some(Ty::Struct(sid)) => Some(sid), _ => None };
    let type_env = crate::program::TyEnv { self_ty, self_sid, params: const_params };
    let mut param_types: Vec<_> = parameters.iter().zip(&signature.params)
        .map(|(name, &ty)| (name.clone(), prog.subst(ty, &const_args)))
        .collect();
    // (a const parameter of another type than usize, `const N: u32`, as its type: `let n = N + 1;` is a u32)
    param_types.extend(signature.generics.iter().filter_map(|(name, bounds)| {
        let ty = bounds.iter().find_map(|bound| bound.strip_prefix(crate::types::CONST_GENERIC)?.strip_prefix(':'))?;
        Some((name.clone(), Ty::prim(ty).filter(|ty| ty.is_int())?))
    }));
    let locals = crate::ast_infer::const_fn_locals(prog, &type_env, &block, &param_types, result);
    let mut env = parameters.iter().cloned().zip(args.iter().cloned()).chain(bindings).map(|(name, value)| {
        let local = match const_string_bytes(prog, &value, depth) {
            Some((ConstStringKind::Str, _)) => CVal::Str(value),
            Some((_, bytes)) => CVal::Bytes(bytes),
            None => {
                let (bits, ty) = prog.eval_t(&value, depth, None)?;
                if ty == Some(It::BOOL) { CVal::Bool(bool_from_bits(bits)) } else { CVal::Int(bits, ty) }
            }
        };
        Ok((name, local))
    }).collect::<R<Vec<_>>>()?;
    let ArrayFlow::Return(value) = run_array_const_block(prog, &block.stmts, &mut env, None, Some(&locals))? else {
        return Err("missing return value in a constant call".into());
    };
    Ok(*value)
}

pub(crate) fn eval_const_string_body(
    prog: &Program, body: &crate::parse::Block, parameter_types: &[String], parameters: &[String],
    args: &[Expr], result: Ty, depth: u32,
) -> R<Expr> {
    thread_local! { static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    DEPTH.with(|level| {
        let previous = level.get();
        if previous >= 32 {
            return Err("constant evaluation recursed too deeply".into());
        }
        level.set(previous + 1);
        let value = (|| {
            let mut types = Vec::with_capacity(args.len());
            let mut env = Vec::with_capacity(args.len());
            for ((name, parameter), argument) in parameters.iter().zip(parameter_types).zip(args) {
                let (ty, value) = if parameter == "&str" {
                    let Some((ConstStringKind::Str, bytes)) = const_string_bytes(prog, argument, depth) else {
                        return Err("unsupported string argument in a constant call".into());
                    };
                    let text = String::from_utf8(bytes).map_err(|_| "invalid UTF-8 in a string constant")?;
                    (Ty::Ref(false, &Ty::Str), CVal::Str(Expr::Lit(format!("{text:?}"), crate::parse::expr_pos(argument))))
                } else {
                    let ty = Ty::prim(parameter).ok_or("unsupported constant parameter")?;
                    let expected = It::of_ty(ty).ok_or("unsupported constant parameter")?;
                    let (value, _) = prog.eval_t(argument, depth, Some(expected))?;
                    (ty, CVal::Int(value, Some(expected)))
                };
                types.push((name.clone(), ty));
                env.push((name.clone(), value));
            }
            if env.len() != args.len() {
                return Err("unsupported constant parameter".into());
            }
            let locals = crate::ast_infer::const_fn_locals(prog, &crate::program::TyEnv::default(), body, &types, result);
            let ArrayFlow::Return(value) = run_array_const_block(prog, &body.stmts, &mut env, None, Some(&locals))? else {
                return Err("missing return value in a constant call".into());
            };
            Ok(*value)
        })();
        level.set(previous);
        value
    })
}

/// A float constant: a literal, `-x`, `+ - * /` of them, a cast of an integer constant, another const
/// A `const fn`'s body (`let`s and a tail expression) as one expression of its arguments
fn inline_const_fn(prog: &Program, ps: &[String], body: &str, args: &[Expr]) -> R<Expr> {
    if ps.len() != args.len() {
        return Err("wrong number of arguments in a constant call".into());
    }
    let env = ps.iter().cloned().zip(args.iter().map(|a| Expr::Paren(Box::new(a.clone())))).collect();
    let Expr::Block(_, _, b) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
    inline_const_block(prog, &b, env)
}

fn inline_const_block(prog: &Program, b: &crate::parse::Block, env: Vec<(String, Expr)>) -> R<Expr> {
    inline_const_stmts(prog, &b.stmts, env)
}

fn inline_const_stmts(prog: &Program, stmts: &[crate::parse::Stmt], mut env: Vec<(String, Expr)>) -> R<Expr> {
    use crate::parse::{Pat, Stmt};
    let n = stmts.len();
    for (i, st) in stmts.iter().enumerate() {
        match st {
            Stmt::Let(Pat::Ident(false, _, name, None), annotation, Some(init), None, _) if i + 1 < n => {
                let mut x = subst(prog, init, &env)?;
                // (a panic subst keeps runs here, though the binding is not used (`let _unused: () = panic!("boom")`):
                // the statements are that panic, which fails where they run, not in an arm a match does not pick)
                if kept_const_failure(prog, strip_parens(&x)) {
                    return Ok(strip_parens(&x).clone());
                }
                // (one within it (`let _unused: [(); 1] = [panic!("boom")]`) may run whether the binding is read or
                // not: unsupported, as it was before subst kept panics, unless the initializer evaluates without it
                // (`true || panic!("boom")`). Where they run: a mark that evaluates to no value, so that an arm a match
                // does not pick is still a constant)
                if nested_const_panic(prog, &x, 0) && !evaluates_past_its_panics(prog, &x) {
                    return crate::parse::parse_expr(&format!("{UNSUPPORTED_LOCAL_MACRO}!()"));
                }
                if PROMOTING_REFERENCE.get() {
                    if let Some(annotation) = annotation {
                        let ty = prog.resolve(&crate::ast_types::tysyn(annotation, None)?)?;
                        let kind = It::of_ty(ty).ok_or("unsupported local type in a promoted constant")?;
                        let (bits, _) = prog.eval_t(&x, 0, Some(kind))?;
                        x = crate::program::typed_lit(kind.wrap(bits), Some(kind), crate::parse::expr_pos(&x));
                    } else if matches!(prog.eval_t(&x, 0, None), Ok((_, None))) {
                        // An integer's width can be supplied by a later use of the binding.
                        return Err("unsupported inferred integer local in a promoted constant".into());
                    }
                }
                env.push((name.clone(), Expr::Paren(Box::new(x))));
            }
            Stmt::Let(pat, None, Some(init), None, _) if let Some(len) = unit_array_pattern_len(pat) => {
                check_const_unit_array(prog, len, init, &env)?;
            }
            Stmt::Let(Pat::Slice(patterns), _, Some(init), None, _) if i + 1 < n => {
                let value = subst(prog, init, &env)?;
                if !bind_const_array(prog, patterns, &value, &mut env)? {
                    return Err("array pattern length does not match the constant".into());
                }
            }
            Stmt::Item(item) if matches!(item.kind, crate::parse::ItemKind::Use(_)) => {}
            Stmt::Expr(e @ Expr::Macro(..), true) if let Some(assertion) = prog.const_assert_statement(e, |condition| {
                prog.eval_t(&subst(prog, condition, &env)?, 0, None)
            }) => assertion?,
            Stmt::Expr(x, false) if i + 1 == n => return subst(prog, x, &env),
            Stmt::Expr(Expr::Block(None, false, block), _) => check_const_unit_block(prog, block, &env)?,
            _ => return Err("unsupported const fn body in a constant".into()),
        }
    }
    Ok(Expr::Tuple(Vec::new()))
}

/// Match a known array from both ends. Borrowing an array (including
/// coercion to a shared slice) changes the default mode of every binding.
fn bind_const_array(prog: &Program, pats: &[crate::parse::Pat], value: &Expr, env: &mut Vec<(String, Expr)>) -> R<bool> {
    use crate::parse::{Pat, Ty as PTy};
    fn bind(pat: &Pat, value: &Expr, borrowed: bool, env: &mut Vec<(String, Expr)>) -> R<()> {
        match pat {
            Pat::Wild | Pat::Rest => Ok(()),
            Pat::Ident(by_ref, _, name, sub) if sub.as_deref().is_none_or(|p| matches!(p, Pat::Rest)) => {
                let value = Box::new(value.clone());
                let expr = if *by_ref || borrowed { Expr::Ref(false, value) } else { Expr::Paren(value) };
                env.push((name.clone(), expr));
                Ok(())
            }
            Pat::TupleStruct(path, parts) if let Expr::Call(f, fields) = strip_parens(value)
                && let Expr::Path(None, ctor) = strip_parens(f)
                && path.segs.iter().map(|s| &s.name).eq(ctor.segs.iter().map(|s| &s.name))
                && parts.len() == fields.len() =>
            {
                for (part, field) in parts.iter().zip(fields) { bind(part, field, borrowed, env)?; }
                Ok(())
            }
            _ => Err("unsupported array pattern in a constant".into()),
        }
    }
    let value = match strip_parens(value) {
        Expr::Cast(x, to) if matches!(&**to, PTy::Ref(_, false, t) if matches!(&**t, PTy::Slice(_))) => strip_parens(x),
        x => x,
    };
    let (value, borrowed) = match value {
        Expr::Ref(false, x) => (x.as_ref(), true),
        _ => (value, false),
    };
    let fields = const_destructured_array(prog, value, 0)?;
    let rest = pats.iter().position(|p| matches!(p, Pat::Rest)
        || matches!(p, Pat::Ident(_, _, _, Some(s)) if matches!(&**s, Pat::Rest)));
    let required = pats.len() - usize::from(rest.is_some());
    if fields.len() < required || rest.is_none() && fields.len() != required { return Ok(false); }
    for (i, pat) in pats.iter().enumerate() {
        match rest {
            Some(r) if i == r => {
                if !matches!(pat, Pat::Rest) {
                    let end = r + (fields.len() - required);
                    bind(pat, &Expr::Array(fields[r..end].to_vec()), borrowed, env)?;
                }
            }
            Some(r) if i > r => bind(pat, &fields[fields.len() - (pats.len() - i)], borrowed, env)?,
            _ => bind(pat, &fields[i], borrowed, env)?,
        }
    }
    Ok(true)
}

fn unit_array_pattern_len(pat: &crate::parse::Pat) -> Option<usize> {
    use crate::parse::Pat;
    let Pat::Slice(items) = pat else { return None };
    (!items.is_empty() && items.iter().all(|item| matches!(item, Pat::Tuple(fields) if fields.is_empty())))
        .then_some(items.len())
}

fn check_const_unit_array(prog: &Program, expected: usize, init: &Expr, env: &[(String, Expr)]) -> R<()> {
    let value = subst(prog, init, env)?;
    let is_unit = |value: &Expr| matches!(strip_parens(value), Expr::Tuple(fields) if fields.is_empty());
    let actual = match strip_parens(&value) {
        Expr::Repeat(item, count) if is_unit(item) => prog.eval_const_as(count, Ty::Usize)?,
        Expr::Array(items) if items.iter().all(is_unit) => items.len() as i128,
        _ => return Err("unsupported unit array in a constant pattern".into()),
    };
    if actual != expected as i128 {
        return Err(format!("pattern requires {expected} elements but array has {actual} (E0527)"));
    }
    Ok(())
}

/// Execute discarded blocks of unit array patterns, including layout assertions expanded by macros.
fn check_const_unit_block(prog: &Program, block: &crate::parse::Block, env: &[(String, Expr)]) -> R<()> {
    use crate::parse::Stmt;
    for statement in &block.stmts {
        match statement {
            Stmt::Let(pat, None, Some(init), None, _) if let Some(len) = unit_array_pattern_len(pat) => {
                check_const_unit_array(prog, len, init, env)?;
            }
            Stmt::Expr(Expr::Block(None, false, block), _) => check_const_unit_block(prog, block, env)?,
            Stmt::Expr(Expr::Tuple(fields), _) if fields.is_empty() => {}
            _ => return Err("unsupported statement in a discarded const block".into()),
        }
    }
    Ok(())
}

pub(crate) fn const_destructured_array(prog: &Program, expr: &Expr, depth: u32) -> R<Vec<Expr>> {
    match strip_parens(expr) {
        Expr::Array(items) => Ok(items.clone()),
        Expr::MethodCall(receiver, method, generics, arguments, span)
            if generics.is_empty() && arguments.is_empty() && matches!(method.as_str(), "to_le_bytes" | "to_be_bytes" | "to_ne_bytes") =>
        {
            let (value, ty) = prog.eval_t(receiver, depth, None)?;
            let bytes = ty.and_then(|ty| It::of_name(ty.name()))
                .ok_or("expected a typed integer in a constant byte conversion")?.bits / 8;
            let mut items: Vec<_> = value.to_le_bytes()[..bytes as usize].iter()
                .map(|&byte| crate::program::typed_lit(i128::from(byte), Some(It::U8), span.start)).collect();
            if method == "to_be_bytes" {
                items.reverse();
            }
            Ok(items)
        }
        _ => Err("unsupported array value in a constant pattern".into()),
    }
}

/// e with the names bound in env replaced by their expressions (only the shapes a constant is made of)
/// Whether a panic that [`subst`] keeps is somewhere in e other than at its root
fn nested_const_panic(prog: &Program, e: &Expr, depth: u32) -> bool {
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |child| {
        found = found || depth > 64 || kept_const_failure(prog, strip_parens(child)) || nested_const_panic(prog, child, depth + 1);
    });
    found
}

/// Whether an initializer with a panic within it evaluates all the same, as a scalar: the integer evaluator
/// short-circuits `&&` / `||` and takes one branch of an `if`. Bounded, as the initializer may call the const fn it is in
fn evaluates_past_its_panics(prog: &Program, e: &Expr) -> bool {
    thread_local! { static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    DEPTH.with(|level| {
        let previous = level.get();
        if previous >= 32 {
            return false;
        }
        level.set(previous + 1);
        let evaluates = prog.eval_t(e, 0, None).is_ok();
        level.set(previous);
        evaluates
    })
}

/// The mark inline_const_stmts leaves for a local whose initializer has a panic within it: no constant evaluator knows
/// the macro, so it fails as unsupported where it is evaluated, and only there
const UNSUPPORTED_LOCAL_MACRO: &str = "__zust_unsupported_const_local";

/// A failure subst keeps for where it is evaluated: a panic, or the mark of a local with one within it
fn kept_const_failure(prog: &Program, e: &Expr) -> bool {
    prog.const_macro_failure(e, 0).is_some()
        || matches!(e, Expr::Macro(path, ..) if !path.global && matches!(path.segs.as_slice(), [seg] if seg.name == UNSUPPORTED_LOCAL_MACRO))
}

fn subst(prog: &Program, e: &Expr, env: &[(String, Expr)]) -> R<Expr> {
    let r = |x: &Expr| subst(prog, x, env).map(Box::new);
    let all = |xs: &[Expr]| xs.iter().map(|x| subst(prog, x, env)).collect::<R<Vec<Expr>>>();
    Ok(match e {
        Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => match env.iter().rev().find(|(n, _)| *n == p.segs[0].name) {
            Some((_, x)) => x.clone(),
            None => e.clone(),
        },
        Expr::Path(..) | Expr::Lit(..) => e.clone(),
        Expr::Macro(path, ..) if path.literal_macro_name().is_some() => e.clone(),
        // (a panic of an arm, `None => panic!("invalid country code")` of jiff's `country`: kept, an error only
        // where it is the one evaluated)
        Expr::Macro(..) if kept_const_failure(prog, e) => e.clone(),
        Expr::Paren(x) => Expr::Paren(r(x)?),
        Expr::Ref(false, x) => Expr::Ref(false, r(x)?),
        Expr::Unary(op, x, sp) => Expr::Unary(op.clone(), r(x)?, *sp),
        Expr::Binary(op, a, b, sp) => Expr::Binary(op.clone(), r(a)?, r(b)?, *sp),
        Expr::Cast(x, t) => {
            use crate::parse::Ty as PTy;
            let target = match t.as_ref() {
                PTy::Ptr(mutable, array) if let PTy::Array(element, len) = array.as_ref()
                    && let Ok(len) = r(len) => {
                    Box::new(PTy::Ptr(*mutable, Box::new(PTy::Array(element.clone(), len))))
                }
                _ => t.clone(),
            };
            Expr::Cast(r(x)?, target)
        }
        Expr::Call(f, xs) => Expr::Call(f.clone(), all(xs)?),
        Expr::MethodCall(x, name, types, args, span) => Expr::MethodCall(r(x)?, name.clone(), types.clone(), all(args)?, *span),
        Expr::Tuple(xs) => Expr::Tuple(all(xs)?),
        Expr::Array(xs) => Expr::Array(all(xs)?),
        Expr::Repeat(x, n) => Expr::Repeat(r(x)?, r(n)?),
        Expr::Field(x, f, sp) => Expr::Field(r(x)?, f.clone(), *sp),
        Expr::Index(x, i, sp) => Expr::Index(r(x)?, r(i)?, *sp),
        Expr::Struct(p, fs, None) => Expr::Struct(p.clone(), fs.iter().map(|(n, x)| subst(prog, x, env).map(|x| (n.clone(), x))).collect::<R<Vec<_>>>()?, None),
        Expr::Block(None, _, b) => inline_const_block(prog, b, env.to_vec())?,
        Expr::If(condition, yes, Some(no)) if let Expr::Let(pat, init) = &**condition
            && let crate::parse::Pat::Slice(parts) = &**pat =>
        {
            let mut scope = env.to_vec();
            if bind_const_array(prog, parts, &subst(prog, init, env)?, &mut scope)? {
                inline_const_block(prog, yes, scope)?
            } else {
                subst(prog, no, env)?
            }
        }
        Expr::Match(scrutinee, arms) if arms.first().is_some_and(|a| matches!(a.pat, crate::parse::Pat::Slice(_))) => {
            let value = subst(prog, scrutinee, env)?;
            for arm in arms {
                let mut scope = env.to_vec();
                if arm.guard.is_some() { return Err("unsupported guard in a constant array match".into()); }
                let selected = match &arm.pat {
                    crate::parse::Pat::Slice(parts) => bind_const_array(prog, parts, &value, &mut scope)?,
                    crate::parse::Pat::Wild => true,
                    _ => return Err("unsupported constant array pattern".into()),
                };
                if selected { return subst(prog, &arm.body, &scope); }
            }
            return Err("no matching constant array pattern".into());
        }
        Expr::If(condition, yes, no) => {
            let yes = crate::parse::Block {
                stmts: vec![crate::parse::Stmt::Expr(inline_const_block(prog, yes, env.to_vec())?, false)],
                spos: yes.spos.clone(),
            };
            Expr::If(r(condition)?, yes, no.as_ref().map(|no| r(no)).transpose()?)
        }
        Expr::Match(scrutinee, arms) if env.is_empty() => Expr::Match(r(scrutinee)?, arms.clone()),
        Expr::Match(scrutinee, arms) => {
            let mut arms = arms.clone();
            for arm in &mut arms {
                let mut bindings = Vec::new();
                crate::ast_closure::pat_idents(&arm.pat, &mut bindings);
                let scope: Vec<_> = env.iter().filter(|(name, _)| !bindings.contains(name)).cloned().collect();
                arm.body = subst(prog, &arm.body, &scope)?;
                arm.guard = arm.guard.as_ref().map(|guard| subst(prog, guard, &scope)).transpose()?;
            }
            Expr::Match(r(scrutinee)?, arms)
        }
        _ => return Err("unsupported expression in a const fn of a constant".into()),
    })
}

pub(crate) fn scalar_const_pattern(pat: &crate::parse::Pat) -> bool {
    use crate::parse::Pat;
    match pat {
        Pat::Wild | Pat::Lit(_) | Pat::Range(..) => true,
        Pat::Or(patterns, _) => patterns.iter().all(scalar_const_pattern),
        _ => false,
    }
}

/// Match a value stored with an integer constant's width and sign.
pub(crate) fn matches_scalar_pattern(prog: &Program, pat: &crate::parse::Pat, value: i128, ty: Option<It>, depth: u32) -> R<bool> {
    use crate::parse::Pat;

    let bound = |expr: &Expr| -> R<i128> {
        let (bits, kind) = prog.eval_t(expr, depth, ty)?;
        if let (Some(expected), Some(actual)) = (ty, kind)
            && expected.name() != actual.name()
        {
            return Err("mismatched constant pattern type (E0308)".into());
        }
        Ok(bits)
    };
    // u128 values are stored as i128 bit patterns.
    let unsigned = ty.is_some_and(|ty| !ty.signed);
    let less = |a: i128, b: i128| if unsigned { (a as u128) < (b as u128) } else { a < b };
    Ok(match pat {
        Pat::Wild => true,
        Pat::Lit(expr) => value == bound(expr)?,
        Pat::Ident(false, false, name, None) if prog.const_index.get(name).is_some_and(|&id| prog.consts[id as usize].stat.is_none()) => {
            value == bound(&crate::parse::parse_expr(name)?)?
        }
        Pat::Path(path) => {
            if ident(path).and_then(|name| prog.const_index.get(name)).is_some_and(|&id| prog.consts[id as usize].stat.is_some()) {
                return Err("static used in constant pattern".into());
            }
            value == bound(&Expr::Path(None, path.clone()))?
        }
        Pat::Range(lo, hi, inclusive) => {
            let lo = lo.as_deref().map(bound).transpose()?;
            let hi = hi.as_deref().map(bound).transpose()?;
            lo.is_none_or(|lo| !less(value, lo)) && hi.is_none_or(|hi| less(value, hi) || *inclusive && value == hi)
        }
        Pat::Or(patterns, _) => {
            for pattern in patterns {
                if matches_scalar_pattern(prog, pattern, value, ty, depth)? {
                    return Ok(true);
                }
            }
            false
        }
        _ => return Err("unsupported pattern in array constant".into()),
    })
}

/// The value of a float expression of type ty. Each operation of an f32 is rounded to one, as it is at run time
fn eval_float(prog: &Program, e: &Expr, ty: Ty, depth: u32) -> R<f64> {
    if depth > 64 {
        return Err("constant is too deeply nested".to_string());
    }
    let round = |x: f64| if ty == Ty::F32 { f64::from(x as f32) } else { x };
    Ok(match e {
        Expr::Paren(x) => eval_float(prog, x, ty, depth + 1)?,
        Expr::Lit(t, _) => {
            let s: String = t.chars().filter(|&c| c != '_').collect();
            let s = s.trim_end_matches("f64").trim_end_matches("f32");
            let value = if ty == Ty::F32 { s.parse::<f32>().map(f64::from) } else { s.parse::<f64>() };
            value.map_err(|_| "not a float constant".to_string())?
        }
        Expr::Unary(op, x, _) if op == "-" => -eval_float(prog, x, ty, depth + 1)?,
        Expr::Binary(op, l, r, _) => {
            let (l, r) = (eval_float(prog, l, ty, depth + 1)?, eval_float(prog, r, ty, depth + 1)?);
            round(match op.as_str() {
                "+" => l + r,
                "-" => l - r,
                "*" => l * r,
                "/" => l / r,
                _ => return Err("unsupported operator in a float constant".to_string()),
            })
        }
        // (`f64::from_bits(u)` / `f32::from_bits(u)`)
        Expr::Call(f, args) if args.len() == 1 && matches!(&**f, Expr::Path(None, p) if p.segs.len() == 2 && p.segs[1].name == "from_bits" && matches!(p.segs[0].name.as_str(), "f32" | "f64")) => {
            let Expr::Path(None, p) = &**f else { unreachable!() };
            let u = prog.eval_const(&args[0], 0)?;
            if p.segs[0].name == "f64" { f64::from_bits(u as u64) } else { f32::from_bits(u as u32) as f64 }
        }
        // (a call of a const fn returning a float: its body inlined)
        Expr::Call(f, args) if let Expr::Path(None, p) = strip_parens(f)
            && ident(p).is_some_and(|n| prog.const_fns.contains_key(n)) =>
        {
            let (ps, body) = &prog.const_fns[ident(p).unwrap()];
            let tail = inline_const_fn(prog, ps, body, args)?;
            eval_float(prog, &tail, ty, depth + 1)?
        }
        // (a float of its own type first, `A as f64` of an `A: f32`; an integer is rounded once)
        Expr::Cast(x, _) => match const_float_type(prog, x, depth + 1) {
            Some(from) => round(eval_float(prog, x, from, depth + 1)?),
            None => {
                let value = prog.eval_const(x, 0)?;
                if ty == Ty::F32 { f64::from(value as f32) } else { value as f64 }
            }
        },
        Expr::Path(q, p) => {
            // (or by std's module of that name, `std::f32::MAX`)
            if let (None, [owner, name] | [_, owner, name]) = (q, p.segs.as_slice())
                && (p.segs.len() == 2 || matches!(p.segs[0].name.as_str(), "std" | "core"))
                && let Some(owner) = Ty::prim(&owner.name)
                && let Some(value) = float_inherent_const(owner, &name.name)
            {
                return Ok(value);
            }
            // (`std::f32::consts::E`, `core::f64::consts::PI`, `f64::consts::TAU`: std's constant, an f32's rounded)
            let names: Vec<&str> = p.segs.iter().map(|s| s.name.as_str()).collect();
            if let [.., module, "consts", name] = names.as_slice()
                && q.is_none() && matches!(*module, "f32" | "f64")
                && matches!(&names[..names.len() - 3], [] | ["std" | "core"])
                && let Some(value) = float_consts_const(name)
            {
                return Ok(if *module == "f32" { value as f32 as f64 } else { value });
            }
            let value = match const_path(prog, q.as_deref(), p) {
                Some((index, name)) => prog.const_initializer(name, &prog.consts[index as usize].expr)?,
                None => any_trait_const_value(prog, q.as_deref(), p).ok_or("unsupported float constant")?,
            };
            eval_float(prog, &value, ty, depth + 1)?
        }
        _ => match const_part(prog, e, depth + 1) {
            Some(part) => eval_float(prog, &part, ty, depth + 1)?,
            None => return Err("unsupported float constant".to_string()),
        },
    })
}

/// The float type that e has whatever is expected of it, and `f64` for a literal without a suffix. None for another type
fn const_float_type(prog: &Program, e: &Expr, depth: u32) -> Option<Ty> {
    let float = |ty: Ty| matches!(ty, Ty::F32 | Ty::F64).then_some(ty);
    // (by an alias too: `type Float = f64;`)
    let named = |name: &str| Ty::prim(name).or_else(|| prog.early_prim_ty(&crate::types::TySyn::Named(name.to_string()))).and_then(float);
    if depth > 64 {
        return None;
    }
    match e {
        Expr::Paren(x) | Expr::Unary(_, x, _) => const_float_type(prog, x, depth + 1),
        Expr::Lit(text, _) => match crate::lit::lit(text)? {
            crate::lit::Lit::Float(value) => Some(if value.suffix() == "f32" { Ty::F32 } else { Ty::F64 }),
            crate::lit::Lit::Int(value) => match value.suffix() { "f32" => Some(Ty::F32), "f64" => Some(Ty::F64), _ => None },
            _ => None,
        },
        // (a literal without a suffix takes the other operand's)
        Expr::Binary(op, a, b, _) if matches!(op.as_str(), "+" | "-" | "*" | "/") => {
            let (a, b) = (const_float_type(prog, a, depth + 1)?, const_float_type(prog, b, depth + 1)?);
            Some(if a == Ty::F32 || b == Ty::F32 { Ty::F32 } else { Ty::F64 })
        }
        Expr::Cast(_, ty) => match &**ty {
            crate::parse::Ty::Path(None, p) => named(ident(p)?),
            _ => None,
        },
        Expr::Call(f, _) => {
            let Expr::Path(None, p) = strip_parens(f) else { return None };
            match p.segs.as_slice() {
                [owner, name] if name.name == "from_bits" => named(&owner.name),
                _ => named(&prog.const_fn_tys.get(ident(p)?)?.1),
            }
        }
        Expr::Path(q, p) => {
            if let (None, [.., module, name]) = (q, p.segs.as_slice())
                && (float_inherent_const(Ty::prim(&module.name).unwrap_or(Ty::Unit), &name.name).is_some())
            {
                return Ty::prim(&module.name);
            }
            if let [.., module, consts, _] = p.segs.as_slice() && consts.name == "consts" && let Some(ty) = Ty::prim(&module.name).and_then(float) {
                return Some(ty);
            }
            match const_path(prog, q.as_deref(), p) {
                Some((index, _)) => float(prog.consts[index as usize].ty),
                None => prog.any_trait_const_of_path(q.as_deref(), p, &crate::program::TyEnv::default(), None)?.value_ty.and_then(float),
            }
        }
        Expr::Field(x, name, _) => match prog.const_ty_of(x)? {
            Ty::Struct(sid) => prog.field(sid, name).and_then(|(ty, _)| float(ty)),
            _ => None,
        },
        _ => None,
    }
}

/// The expression that constructs a constant's value: what a path or a part of one leads to
fn const_constructed(prog: &Program, e: &Expr, depth: u32) -> Option<Expr> {
    if depth > 64 {
        return None;
    }
    let e = strip_parens(e);
    match e {
        Expr::Path(q, p) => {
            let found = match const_path(prog, q.as_deref(), p) {
                Some((index, name)) => prog.const_initializer(name, &prog.consts[index as usize].expr).ok()?,
                None => match any_trait_const_value(prog, q.as_deref(), p) {
                    Some(found) => found,
                    None => return Some(e.clone()),
                },
            };
            const_constructed(prog, &found, depth + 1)
        }
        Expr::Field(..) | Expr::Index(..) => const_constructed(prog, &const_part(prog, e, depth + 1)?, depth + 1),
        _ => Some(e.clone()),
    }
}

/// Whether a constant's value is `Some(..)`, of an `Option`'s constructors. None for one not read here; an error where
/// what the `Some` holds has none (`Some(fail()).is_some()`)
#[cold]
pub(crate) fn const_option_some(prog: &Program, e: &Expr, depth: u32) -> Option<Result<bool, String>> {
    let made = const_constructed(prog, e, depth)?;
    let callee = if let Expr::Call(f, _) = &made { strip_parens(f) } else { &made };
    let Expr::Path(None, p) = callee else { return None };
    let name = p.segs[p.segs.len() - 1].name.as_str();
    // (`const fn Some(..)`, `struct Some(..)` of the program's own)
    let owned = match p.segs.as_slice() {
        [_] => !prog.index.contains_key(name) && !prog.struct_index.contains_key(name) && !prog.const_index.contains_key(name),
        segs => segs[segs.len() - 2].name == "Option",
    };
    match (&made, name) {
        (Expr::Call(_, args), "Some") if owned && let [held] = args.as_slice() => {
            if held_evaluates(held) {
                return Some(Ok(true));
            }
            Some(prog.eval_const(held, 0).map(|_| true))
        }
        (Expr::Path(..), "None") if owned => Some(Ok(false)),
        _ => None,
    }
}

/// An expression whose evaluation cannot fail: literals, constants and what is made of them
fn held_evaluates(e: &Expr) -> bool {
    match e {
        Expr::Lit(..) | Expr::Path(..) => true,
        Expr::Paren(x) | Expr::Ref(_, x) => held_evaluates(x),
        Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().all(held_evaluates),
        Expr::Struct(_, fields, None) => fields.iter().all(|(_, x)| held_evaluates(x)),
        Expr::Call(f, args) => matches!(strip_parens(f), Expr::Path(None, p) if matches!(p.segs[p.segs.len() - 1].name.as_str(), "Some" | "Ok" | "Err")) && args.iter().all(held_evaluates),
        _ => false,
    }
}

/// The expression of the part of a constant's value that a field access or an index names (`S { a: 1.5 }.a`)
fn const_part(prog: &Program, e: &Expr, depth: u32) -> Option<Expr> {
    match e {
        Expr::Field(x, name, _) => match const_constructed(prog, x, depth)? {
            Expr::Struct(_, fields, None) => fields.into_iter().find(|(field, _)| field == name).map(|(_, x)| x),
            Expr::Tuple(xs) => xs.into_iter().nth(name.parse().ok()?),
            _ => None,
        },
        Expr::Index(x, at, _) => match const_constructed(prog, x, depth)? {
            Expr::Array(xs) => xs.into_iter().nth(usize::try_from(prog.eval_const_as(at, Ty::Usize).ok()?).ok()?),
            Expr::Repeat(x, n) => (prog.eval_const_as(at, Ty::Usize).ok()? < prog.eval_const_as(&n, Ty::Usize).ok()?).then_some(*x),
            _ => None,
        },
        _ => None,
    }
}

/// A local of a constant block: an integer, a bool, or an array of either, each integer with its type where it
/// has one (`let n = 0u8`, `[0u16; 4]`, `let a: [u8; 4]`), which a later operation on it keeps (`!n` is 255)
#[derive(Clone)]
enum CVal {
    Int(i128, Option<It>),
    Bool(bool),
    /// The values, their integer type when known, and whether they are booleans.
    Arr(Vec<i128>, Option<It>, bool),
    NestedArray(Expr, Ty),
    Str(Expr),
    Bytes(Vec<u8>),
    Record(Expr),
}

/// A constructor of std's whose value an array constant keeps as it is written: `NonZeroU16::new_unchecked(x)`,
/// `MaybeUninit::new(x)` or `MaybeUninit::uninit()`. Its name and arguments
fn wrapper_call(e: &Expr) -> Option<(&str, &[Expr])> {
    if let Expr::Block(None, _, block) = strip_parens(e)
        && let [crate::parse::Stmt::Expr(value, false)] = block.stmts.as_slice()
    {
        return wrapper_call(value);
    }
    let Expr::Call(f, args) = strip_parens(e) else { return None };
    let Expr::Path(None, p) = strip_parens(f) else { return None };
    let [.., owner, name] = p.segs.as_slice() else { return None };
    match (crate::prelude::unrenamed(&owner.name), name.name.as_str(), args.len()) {
        ("MaybeUninit", "new", 1) | ("MaybeUninit", "uninit", 0) => {}
        (owner, "new_unchecked", 1) if owner.starts_with("NonZero") => {}
        _ => return None,
    }
    Some((&name.name, args))
}

/// `transmute(array)` of an array of `MaybeUninit::new(x)`: the array of each x. None for any other value
fn initialized_array(e: &Expr) -> R<Option<Expr>> {
    let Expr::Call(f, args) = strip_parens(e) else { return Ok(None) };
    let (Expr::Path(None, p), [array]) = (strip_parens(f), args.as_slice()) else { return Ok(None) };
    if p.segs.last().is_none_or(|s| s.name != "transmute") {
        return Ok(None);
    }
    let Expr::Array(items) = strip_parens(array) else { return Ok(None) };
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        match wrapper_call(item) {
            Some(("new", [value])) => values.push(value.clone()),
            Some(("uninit", _)) => return Err("evaluation of constant value failed: uninitialized memory (E0080)".into()),
            _ => return Ok(None),
        }
    }
    Ok(Some(Expr::Array(values)))
}

/// Evaluate the elements once, using the type of the complete nested array.
fn nested_array_value(prog: &Program, expr: &Expr, ty: Ty, depth: u32) -> R<Expr> {
    if depth >= 48 {
        return Err("constant evaluation recursed too deeply".into());
    }
    let expr = strip_parens(expr);
    if let Ty::Array(element, length) = ty {
        let items = match expr {
            Expr::Repeat(item, count) => {
                if prog.eval_const_as(count, Ty::Usize)? != i128::from(length) {
                    return Err(format!("expected an array with {length} elements"));
                }
                let item = nested_array_value(prog, item, *element, depth + 1)?;
                vec![item; length as usize]
            }
            Expr::Array(items) if items.len() == length as usize => items.iter()
                .map(|item| nested_array_value(prog, item, *element, depth + 1)).collect::<R<_>>()?,
            Expr::Array(_) => return Err(format!("expected an array with {length} elements")),
            Expr::Call(f, args) if let Expr::Path(None, p) = strip_parens(f)
                && let Some(value) = const_array_function(prog, p, args, ty, depth + 1) =>
            {
                return value;
            }
            Expr::Path(..) | Expr::Call(..) => {
                let packed = eval_at(prog, expr, ty, depth + 1)?;
                if !packed.relocs.is_empty() {
                    return Err("unsupported reference element in a constant array".into());
                }
                return unpack_nested_array(prog, &packed.bytes, ty);
            }
            _ => return Err("unsupported nested array initializer in a constant".into()),
        };
        return Ok(Expr::Array(items));
    }
    if ty == Ty::Bool {
        let value = prog.eval_const_as(expr, ty)?;
        return Ok(Expr::Lit(bool_from_bits(value).to_string(), crate::parse::expr_pos(expr)));
    }
    if let Ty::Struct(sid) = ty {
        if prog.structs[sid as usize].is_enum {
            eval_at(prog, expr, ty, depth + 1)?;
            return Ok(expr.clone());
        }
        let value = prog.const_record_value(expr, depth + 1)?;
        if prog.const_ty_of(&value) != Some(ty) {
            return Err("mismatched record element type in constant array".into());
        }
        return Ok(value);
    }
    let kind = It::of_ty(ty).ok_or("unsupported nested array element in a constant")?;
    let value = prog.eval_const_as(expr, ty)?;
    Ok(crate::program::typed_lit(value, Some(kind), crate::parse::expr_pos(expr)))
}

/// Return a nested array local and its indices, collecting indices after finding the local.
fn nested_array_local<'a>(expr: &'a Expr, env: &[(String, CVal)]) -> Option<(usize, Vec<&'a Expr>)> {
    fn indexed_local<'a>(expr: &'a Expr, env: &[(String, CVal)], indices: &mut Vec<&'a Expr>) -> Option<usize> {
        match strip_parens(expr) {
            Expr::Index(base, index, _) => {
                let slot = indexed_local(base, env, indices)?;
                indices.push(index);
                Some(slot)
            }
            Expr::Path(None, path) => {
                let name = ident(path)?;
                let slot = env.iter().rposition(|(key, _)| key == name)?;
                matches!(env[slot].1, CVal::NestedArray(..)).then_some(slot)
            }
            _ => None,
        }
    }
    let mut indices = Vec::new();
    let slot = indexed_local(expr, env, &mut indices)?;
    Some((slot, indices))
}

/// A tuple of integers as a value of tuple type ty, each field a literal of its field's type: an element of an array of
/// tuples a const fn builds (num-bigint's `[(BigDigit, usize); 257]` radix table)
fn const_int_tuple(prog: &Program, value: &Expr, ty: Ty) -> R<Expr> {
    let Ty::Struct(id) = ty else { return Err("unsupported tuple element in a constant array".into()) };
    let Expr::Tuple(items) = strip_parens(value) else { return Err("unsupported tuple element in a constant array".into()) };
    let fields = &prog.structs[id as usize].fields;
    if !prog.is_tuple(id) || items.len() != fields.len() {
        return Err("unsupported tuple element in a constant array".into());
    }
    let items = items.iter().zip(fields).map(|(item, (_, field, _))| {
        let kind = It::of_ty(*field).filter(|_| field.is_int()).ok_or("unsupported tuple field in a constant array")?;
        let (bits, _) = prog.eval_t(item, 0, Some(kind))?;
        Ok(crate::program::typed_lit(kind.wrap(bits), Some(kind), crate::parse::expr_pos(item)))
    }).collect::<R<Vec<_>>>()?;
    Ok(Expr::Tuple(items))
}

/// An array of tuples of integers, as a const fn's local holds one
fn int_tuple_array(prog: &Program, ty: Ty) -> Option<Ty> {
    let Ty::Array(element @ Ty::Struct(id), _) = ty else { return None };
    (prog.is_tuple(*id) && prog.structs[*id as usize].fields.iter().all(|(_, field, _)| field.is_int())).then_some(*element)
}

enum ArrayFlow {
    Next,
    Break,
    BreakValue(Box<Expr>),
    Continue,
    Return(Box<Expr>),
}

/// A block containing a local const function and returning its result, as used by lookup-table macros.
fn local_array_const_body<'a>(prog: &Program, block: &'a crate::parse::Block, ty: Ty) -> Option<&'a crate::parse::Block> {
    use crate::parse::{ItemKind, Stmt};
    let [Stmt::Item(item), Stmt::Expr(Expr::Call(f, args), false)] = &block.stmts[..] else { return None };
    let ItemKind::Fn(sig, Some(body)) = &item.kind else { return None };
    let Expr::Path(None, path) = &**f else { return None };
    if !args.is_empty() || !sig.params.is_empty() || !sig.generics.params.is_empty() || sig.quals != ["const"] || ident(path) != Some(&sig.name) {
        return None;
    }
    let ret = crate::ast_types::tysyn(sig.ret.as_ref()?, None).ok()?;
    (prog.resolve(&ret).ok()? == ty).then_some(body)
}

/// The values of an array of n elements of type et a block computes: `let`s of integers and of arrays (`[0; N]`,
/// `[a, b]`), loops, assignments to a local or an element (`t[i] = x`, `i += 1`), and a tail that names an
/// array local. Each integer is the constant evaluator's, with the locals put in as literals of their types
fn array_block(prog: &Program, b: &crate::parse::Block, et: Ty, n: u32) -> R<Vec<i128>> {
    use crate::parse::Stmt;
    let Some((Stmt::Expr(Expr::Path(None, p), false), stmts)) = b.stmts.split_last() else { return Err("unsupported array constant".to_string()) };
    let name = ident(p).ok_or("unsupported array constant")?;
    array_block_local(prog, stmts, name, et, n)
}

fn array_block_local(prog: &Program, stmts: &[crate::parse::Stmt], name: &str, et: Ty, n: u32) -> R<Vec<i128>> {
    let mut env = Vec::new();
    if !matches!(run_array_const_block(prog, stmts, &mut env, Some((name, et)), None)?, ArrayFlow::Next) {
        return Err("unsupported array constant".into());
    }
    match env.iter().rev().find(|(k, _)| k == name) {
        Some((_, CVal::Arr(xs, _, _))) if xs.len() == n as usize => Ok(xs.clone()),
        Some((_, CVal::Arr(..))) => Err(format!("expected an array with {n} elements")),
        _ => Err("unsupported array constant".into()),
    }
}

fn run_array_const_block(prog: &Program, stmts: &[crate::parse::Stmt], env: &mut Vec<(String, CVal)>, tail: Option<(&str, Ty)>, locals: Option<&crate::ast_infer::LetTypes>) -> R<ArrayFlow> {
    use crate::parse::{Arm, Block, Pat, Stmt};
    let mut steps = 0u32;
    // (a `let`'s written type: a number's, or an array's element's)
    // (an alias of one too: num-bigint's `let mut radix: BigDigit = 3`)
    fn ann(prog: &Program, t: &Option<crate::parse::Ty>) -> Option<It> {
        match t {
            Some(crate::parse::Ty::Path(None, p)) if p.segs.len() == 1 => Ty::prim(&p.segs[0].name).or_else(|| {
                crate::ast_types::tysyn(t.as_ref()?, None).and_then(|t| prog.resolve(&t)).ok()
            }).and_then(It::of_ty),
            Some(crate::parse::Ty::Array(el, _)) => ann(prog, &Some((**el).clone())),
            _ => None,
        }
    }
    fn bool_array_ann(prog: &Program, t: &Option<crate::parse::Ty>) -> bool {
        let resolve = |t| crate::ast_types::tysyn(t, None).and_then(|t| prog.resolve(&t));
        match t {
            Some(crate::parse::Ty::Array(el, _)) => resolve(&**el).ok() == Some(Ty::Bool),
            Some(t) => matches!(resolve(t), Ok(Ty::Array(Ty::Bool, _))),
            None => false,
        }
    }
    fn char_local(expr: &Expr, env: &[(String, CVal)]) -> Option<char> {
        let Expr::Path(None, path) = strip_parens(expr) else { return None };
        let name = ident(path)?;
        let (_, CVal::Int(value, Some(kind))) = env.iter().rev().find(|(key, _)| key == name)? else { return None };
        if *kind != It::CHAR { return None; }
        char::from_u32(u32::try_from(*value).ok()?)
    }
    // (the expression with the locals put in: an integer local's value, an array element's by its index)
    fn put(prog: &Program, e: &Expr, env: &[(String, CVal)]) -> R<Expr> {
        let r = |x: &Expr| put(prog, x, env).map(Box::new);
        let boolean = |x: i128| Expr::Lit(bool_from_bits(x).to_string(), Default::default());
        let lit = |v: i128, t: Option<It>| Expr::Paren(Box::new(crate::program::typed_lit(v, t, Default::default())));
        Ok(match e {
            Expr::Path(None, p) => match ident(p).and_then(|n| env.iter().rev().find(|(k, _)| k == n)) {
                Some((_, CVal::Int(x, t))) => lit(*x, *t),
                Some((_, CVal::Bool(b))) => Expr::Lit(b.to_string(), Default::default()),
                Some((_, CVal::Arr(items, ty, is_bool))) => Expr::Array(items.iter().map(|&item| {
                    if *is_bool { boolean(item) } else { lit(item, *ty) }
                }).collect()),
                Some((_, CVal::Bytes(bytes))) => {
                    let mut text = String::from("b\"");
                    for byte in bytes {
                        use std::fmt::Write;
                        write!(text, "\\x{byte:02x}").unwrap();
                    }
                    text.push('"');
                    Expr::Lit(text, p.pos)
                }
                Some((_, CVal::Record(value) | CVal::Str(value) | CVal::NestedArray(value, _))) => value.clone(),
                None => {
                    let ci = ident(p).and_then(|n| prog.const_index.get(n).copied()).or_else(|| assoc_const(prog, p).map(|(ci, _)| ci));
                    if ci.is_some_and(|ci| prog.consts[ci as usize].ty == Ty::Bool) {
                        boolean(prog.eval_const(e, 0)?)
                    } else {
                        e.clone()
                    }
                }
            },
            Expr::Index(a, k, span) => match strip_parens(a) {
                Expr::Index(..) => {
                    let (slot, indices) = nested_array_local(e, env).ok_or("unsupported array constant")?;
                    let CVal::NestedArray(array, _) = &env[slot].1 else { unreachable!() };
                    let mut value = array;
                    for index in indices {
                        let index = prog.eval_const_as(&put(prog, index, env)?, Ty::Usize)?;
                        let Expr::Array(items) = value else { return Err("unsupported array constant".into()) };
                        value = items.get(index as usize).ok_or("index out of bounds in constant")?;
                    }
                    value.clone()
                }
                Expr::Path(None, p) if p.segs.len() == 1 => match env.iter().rev().find(|(n, _)| *n == p.segs[0].name) {
                    Some((_, CVal::Arr(xs, t, is_bool))) => {
                        let i = prog.eval_const(&put(prog, k, env)?, 0)?;
                        let x = *xs.get(usize::try_from(i).map_err(|_| "index out of bounds in constant")?).ok_or("index out of bounds in constant")?;
                        if *is_bool { boolean(x) } else { lit(x, *t) }
                    }
                    Some((_, CVal::Bytes(contents))) => {
                        let index = prog.eval_const(&put(prog, k, env)?, 0)?;
                        let byte = *contents.get(usize::try_from(index).map_err(|_| "index out of bounds in constant")?)
                            .ok_or("index out of bounds in constant")?;
                        lit(i128::from(byte), It::of_ty(Ty::U8))
                    }
                    Some((_, CVal::Record(Expr::Array(items)) | CVal::NestedArray(Expr::Array(items), _))) => {
                        let index = prog.eval_const(&put(prog, k, env)?, 0)?;
                        items.get(usize::try_from(index).map_err(|_| "index out of bounds in constant")?)
                            .ok_or("index out of bounds in constant")?.clone()
                    }
                    None if !p.global
                        && prog.const_index.get(&p.segs[0].name).is_some_and(|&index| prog.consts[index as usize].stat != Some(true)) =>
                    {
                        Expr::Index(a.clone(), r(k)?, *span)
                    }
                    _ => return Err("unsupported array constant".to_string()),
                },
                // (of a field, and of a method's result: `s.as_bytes()[i]` of a `&str` parameter (jiff-core's
                // `ArrayStr::new`))
                Expr::Field(..) | Expr::MethodCall(..) => {
                    let array = put(prog, a, env)?;
                    let index = put(prog, k, env)?;
                    prog.const_index_part(&array, &index, *span, 0)?.0
                }
                _ => return Err("unsupported array constant".to_string()),
            },
            Expr::Paren(x) => Expr::Paren(r(x)?),
            Expr::Ref(false, x) => Expr::Ref(false, r(x)?),
            Expr::Field(base, field, span) => Expr::Field(r(base)?, field.clone(), *span),
            Expr::Struct(path, fields, None) => Expr::Struct(
                path.clone(), fields.iter().map(|(name, value)| put(prog, value, env).map(|value| (name.clone(), value))).collect::<R<_>>()?, None,
            ),
            Expr::Array(items) => Expr::Array(items.iter().map(|item| put(prog, item, env)).collect::<R<_>>()?),
            Expr::Tuple(items) => Expr::Tuple(items.iter().map(|item| put(prog, item, env)).collect::<R<_>>()?),
            Expr::Repeat(item, count) => Expr::Repeat(r(item)?, r(count)?),
            Expr::Unary(op, x, sp) => Expr::Unary(op.clone(), r(x)?, *sp),
            // (`i < n && t[i] == 0`: the right side only where the left does not decide, as it is evaluated)
            Expr::Binary(op, a, b, sp) if op == "&&" || op == "||" => {
                let left = bool_from_bits(prog.eval_const(&put(prog, a, env)?, 0)?);
                let value = if left == (op == "||") { left } else { bool_from_bits(prog.eval_const(&put(prog, b, env)?, 0)?) };
                Expr::Lit(value.to_string(), sp.start)
            }
            Expr::Binary(op, a, b, sp) if matches!(op.as_str(), "&" | "|" | "^") => {
                let a = r(a)?;
                let b = r(b)?;
                let both_bool = crate::program::is_bool_expr(&a) && crate::program::is_bool_expr(&b);
                let expr = Expr::Binary(op.clone(), a, b, *sp);
                if both_bool { boolean(prog.eval_const(&expr, 0)?) } else { expr }
            }
            Expr::Binary(op, a, b, sp) => Expr::Binary(op.clone(), r(a)?, r(b)?, *sp),
            Expr::Cast(x, t) => {
                let expr = Expr::Cast(r(x)?, t.clone());
                if matches!(&**t, crate::parse::Ty::Path(None, p) if ident(p).is_some_and(|n| prog.const_decl(n) == "bool")) {
                    boolean(prog.eval_const(&expr, 0)?)
                } else {
                    expr
                }
            }
            Expr::MethodCall(x, m, g, args, _) if m == "len_utf8" && g.is_empty() && args.is_empty()
                && let Some(ch) = char_local(x, env) => lit(ch.len_utf8() as i128, It::of_ty(Ty::Usize)),
            Expr::MethodCall(x, m, g, args, _) if matches!(m.as_str(), "len" | "is_empty") && g.is_empty() && args.is_empty()
                && let Expr::Path(None, p) = &**x
                && let Some(name) = ident(p)
                && let Some(length) = env.iter().rev().find(|(n, _)| n == name).and_then(|(_, value)| match value {
                    CVal::Arr(items, ..) => Some(items.len()),
                    CVal::NestedArray(Expr::Array(items), _) | CVal::Record(Expr::Array(items)) => Some(items.len()),
                    CVal::Bytes(contents) => Some(contents.len()),
                    CVal::NestedArray(_, Ty::Array(_, len)) => Some(*len as usize),
                    _ => None,
                }) =>
            {
                if m == "is_empty" { boolean(i128::from(length == 0)) } else { lit(length as i128, It::of_ty(Ty::Usize)) }
            }
            Expr::MethodCall(x, m, g, args, sp) => Expr::MethodCall(r(x)?, m.clone(), g.clone(), args.iter().map(|a| put(prog, a, env)).collect::<R<Vec<_>>>()?, *sp),
            Expr::Block(None, _, b) if let [Stmt::Expr(x, false)] = b.stmts.as_slice() => put(prog, x, env)?,
            Expr::Macro(path, ..) if path.literal_macro_name().is_some() => e.clone(),
            Expr::Macro(p, text, sp) if ident(p) == Some("matches") => {
                let (scrutinee, pattern, guard) = crate::ast_closure::matches_parts(text, sp.start).ok_or("invalid matches! in array constant")?;
                let (value, ty) = eval(prog, &scrutinee, env, pattern_int_type(prog, &pattern))?;
                let matched = matches_scalar_pattern(prog, &pattern, value, ty, 0)?
                    && match guard {
                        Some(guard) => bool_from_bits(prog.eval_const(&put(prog, &guard, env)?, 0)?),
                        None => true,
                    };
                Expr::Lit(matched.to_string(), sp.start)
            }
            Expr::Match(scrutinee, arms) => {
                if let Some((name, args, ty)) = option_call(prog, scrutinee) {
                    return put_option_match(prog, arms, env, name, args, ty);
                }
                // (of a checked operation, `match 2u128.checked_pow(n) { Some(v) => v, None => 0 }`)
                if checked_call(scrutinee) {
                    let (value, ty) = option_int(prog, scrutinee, env)?;
                    return put_option_arm(prog, arms, env, value, ty);
                }
                let arm = selected_arm(prog, scrutinee, arms, env)?;
                let body = put(prog, arm_body(arm).ok_or("unsupported array constant")?, env)?;
                if let Some(ty) = match_int_type(prog, arms, env) {
                    let (value, _) = prog.eval_t(&body, 0, Some(ty))?;
                    lit(ty.wrap(value), Some(ty))
                } else {
                    body
                }
            }
            // (`if c { a } else { b }` as a value, zmij's `[0u8; if Self::ENABLE { 32 * 16 } else { 0 }]`: the arm
            // the condition picks; the other is not read)
            Expr::If(c, t, Some(els)) => {
                if bool_from_bits(prog.eval_const(&put(prog, c, env)?, 0)?) {
                    let [Stmt::Expr(x, false)] = t.stmts.as_slice() else { return Err("unsupported array constant".to_string()) };
                    put(prog, x, env)?
                } else {
                    put(prog, els, env)?
                }
            }
            // (a call's arguments, `let d = dec_exp(bin_exp, true);` in a table's loop: the callee is the integer
            // evaluator's to run)
            Expr::Call(f, args) if matches!(strip_parens(f), Expr::Path(None, _)) => {
                Expr::Call(Box::new(strip_parens(f).clone()), args.iter().map(|a| put(prog, a, env)).collect::<R<Vec<_>>>()?)
            }
            Expr::Lit(..) | Expr::Path(..) => e.clone(),
            _ => return Err("unsupported array constant".to_string()),
        })
    }
    // (an integer's value as its type holds it: wrapped to the type, untyped as it is)
    fn eval(prog: &Program, e: &Expr, env: &[(String, CVal)], want: Option<It>) -> R<(i128, Option<It>)> {
        eval_substituted(prog, &put(prog, e, env)?, want)
    }
    fn eval_substituted(prog: &Program, e: &Expr, want: Option<It>) -> R<(i128, Option<It>)> {
        let (v, t) = prog.eval_t(e, 0, want)?;
        let t = t.or(want);
        Ok((t.map_or(v, |it| it.wrap(v)), t))
    }
    fn pattern_int_type(prog: &Program, pat: &Pat) -> Option<It> {
        let ty = |expr| prog.eval_t(expr, 0, None).ok()?.1;
        match pat {
            Pat::Lit(expr) => ty(&**expr),
            Pat::Range(lo, hi, _) => lo.as_deref().and_then(ty).or_else(|| hi.as_deref().and_then(ty)),
            Pat::Or(patterns, _) => patterns.iter().find_map(|p| pattern_int_type(prog, p)),
            _ => None,
        }
    }
    fn variant_named(path: &crate::parse::Path, name: &str) -> bool {
        path.segs.last().is_some_and(|segment| segment.name == name)
    }
    fn option_call<'a>(prog: &'a Program, e: &'a Expr) -> Option<(&'a str, &'a [Expr], It)> {
        let Expr::Call(f, args) = e else { return None };
        let Expr::Path(None, path) = &**f else { return None };
        let name = prog.const_fn_name(path)?;
        let id = prog.fn_by_p(&crate::program::PPath::of(path), None)?;
        let Ty::Struct(sid) = prog.sigs[id as usize].ret else { return None };
        let base = prog.base_of(sid);
        if crate::prelude::unrenamed(&prog.structs[base as usize].name) != "Option"
            || prog.struct_item.get(base as usize).is_none_or(|&item| item < prog.prelude_from)
        {
            return None;
        }
        let [ty] = prog.structs[sid as usize].args.as_slice() else { return None };
        Some((name, args, It::of_ty(*ty)?))
    }
    fn put_option_match(prog: &Program, arms: &[Arm], env: &[(String, CVal)], name: &str, args: &[Expr], ty: It) -> R<Expr> {
        thread_local! { static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
        DEPTH.with(|depth| {
            let old = depth.get();
            if old >= 48 {
                return Err("constant evaluation recursed too deeply".into());
            }
            depth.set(old + 1);
            let result = option_call_value(prog, env, name, args, ty).and_then(|value| put_option_arm(prog, arms, env, value, ty));
            depth.set(old);
            result
        })
    }
    // (the value of a call of a const fn returning an integer `Option`: its payload, None for `None`)
    fn option_call_value(prog: &Program, env: &[(String, CVal)], name: &str, args: &[Expr], ty: It) -> R<Option<i128>> {
        let args = args.iter().map(|arg| put(prog, arg, env)).collect::<R<Vec<_>>>()?;
        let args = static_const_args(prog, name, &args, 0)?;
        let (parameters, body) = &prog.const_fns[name];
        let value = put(prog, &inline_const_fn(prog, parameters, body, &args)?, &[])?;
        Ok(match &value {
            Expr::Call(f, args) if matches!(&**f, Expr::Path(None, p) if variant_named(p, "Some")) => {
                let [value] = args.as_slice() else { return Err("invalid Some in array constant".into()) };
                Some(prog.eval_t(value, 0, Some(ty))?.0)
            }
            Expr::Path(None, p) if variant_named(p, "None") => None,
            _ => return Err("unsupported Option value in array constant".into()),
        })
    }
    // (an integer `Option` that `while let` / `if let` reads: a checked operation of a typed integer
    // (`base.checked_mul(radix)`, num-bigint's radix table), or a call of a const fn returning one)
    fn checked_call(e: &Expr) -> bool {
        matches!(strip_parens(e), Expr::MethodCall(_, method, generics, args, _) if generics.is_empty() && args.len() == 1 && method.starts_with("checked_"))
    }
    fn option_int(prog: &Program, e: &Expr, env: &[(String, CVal)]) -> R<(Option<i128>, It)> {
        if let Expr::MethodCall(receiver, method, generics, args, _) = strip_parens(e)
            && generics.is_empty()
            && let Some(op) = method.strip_prefix("checked_")
            && let [arg] = args.as_slice()
        {
            let (a, t) = eval(prog, receiver, env, None)?;
            let t = t.filter(|t| *t != It::BOOL).ok_or("unsupported checked operation of an untyped integer in a constant")?;
            let shift = matches!(op, "shl" | "shr" | "pow");
            let (b, _) = eval(prog, arg, env, Some(if shift { It::U32 } else { t }))?;
            let wide = t.bits == 128 && !t.signed;
            let value = match op {
                _ if wide => {
                    let (a, b) = (a as u128, b as u128);
                    match op {
                        "add" => a.checked_add(b),
                        "sub" => a.checked_sub(b),
                        "mul" => a.checked_mul(b),
                        "div" => a.checked_div(b),
                        "rem" => a.checked_rem(b),
                        "shl" => u32::try_from(b).ok().and_then(|b| a.checked_shl(b)),
                        "shr" => u32::try_from(b).ok().and_then(|b| a.checked_shr(b)),
                        "pow" => u32::try_from(b).ok().and_then(|b| a.checked_pow(b)),
                        _ => return Err(format!("unsupported method `{method}` in constant")),
                    }.map(|value| value as i128)
                }
                "add" => a.checked_add(b),
                "sub" => a.checked_sub(b),
                "mul" => a.checked_mul(b),
                "div" => a.checked_div(b),
                // (None where the quotient overflows too, `i8::MIN.checked_rem(-1)`)
                "rem" => a.checked_div(b).filter(|&q| t.fits(q)).and_then(|_| a.checked_rem(b)),
                // (a shift past the width is None; the bits shifted out are not an overflow)
                "shl" => (b >= 0 && b < i128::from(t.bits)).then(|| t.wrap(a << b)),
                "shr" => (b >= 0 && b < i128::from(t.bits)).then(|| a >> b),
                "pow" => u32::try_from(b).ok().and_then(|b| a.checked_pow(b)),
                _ => return Err(format!("unsupported method `{method}` in constant")),
            };
            return Ok((value.filter(|&value| t.fits(value)), t));
        }
        let (name, args, ty) = option_call(prog, e).ok_or("unsupported `let` condition in a constant")?;
        Ok((option_call_value(prog, env, name, args, ty)?, ty))
    }
    // (the locals `let pat = e` binds where its pattern matches an integer `Option`: `Some(b)`'s b, none for `Some(_)`
    // and `None`; None where it does not match)
    fn option_binding(prog: &Program, pat: &Pat, e: &Expr, env: &[(String, CVal)]) -> R<Option<Vec<(String, CVal)>>> {
        if option_call(prog, e).is_none() && !checked_call(e) {
            let value = put(prog, e, env)?;
            let value = strip_parens(&value);
            let Some(ty @ Ty::Struct(sid)) = prog.const_ty_of(value) else {
                return Err("unsupported `let` condition in a constant".into());
            };
            if !prog.structs[sid as usize].is_enum {
                return Err("unsupported `let` condition in a constant".into());
            }
            let value = const_enum_value(prog, value, Some(ty), 0)?;
            eval_at(prog, &value, ty, 0)?;
            return const_enum_bindings(prog, pat, &value, sid, 0).map(|bindings| {
                bindings.map(|vars| vars.into_iter().map(|(name, value)| (name, CVal::Record(value))).collect())
            });
        }
        let (value, ty) = option_int(prog, e, env)?;
        Ok(match (pat, value.map(|value| (value, ty))) {
            (Pat::TupleStruct(path, fields), Some((value, ty))) if variant_named(path, "Some") => match fields.as_slice() {
                [Pat::Ident(false, _, name, None)] => Some(vec![(name.clone(), CVal::Int(value, Some(ty)))]),
                [pat] if scalar_const_pattern(pat) => matches_scalar_pattern(prog, pat, value, Some(ty), 0)?.then(Vec::new),
                _ => return Err("unsupported Some pattern in a constant".into()),
            },
            (Pat::TupleStruct(path, _), None) if variant_named(path, "Some") => None,
            (Pat::Path(path), value) if variant_named(path, "None") => value.is_none().then(Vec::new),
            (Pat::Ident(false, _, name, None), value) if name == "None" => value.is_none().then(Vec::new),
            _ => return Err("unsupported `let` pattern in a constant".into()),
        })
    }
    fn put_option_arm(prog: &Program, arms: &[Arm], env: &[(String, CVal)], value: Option<i128>, ty: It) -> R<Expr> {
        for arm in arms {
            let mut binding = None;
            match (&arm.pat, value) {
                (Pat::Wild, _) => {}
                (Pat::Path(path), None) if variant_named(path, "None") => {}
                (Pat::Ident(false, _, name, None), None) if name == "None" => {}
                (Pat::TupleStruct(path, fields), Some(value)) if variant_named(path, "Some") => match fields.as_slice() {
                    [Pat::Ident(false, _, name, None)] => {
                        binding = Some((name.clone(), crate::program::typed_lit(ty.wrap(value), Some(ty), Default::default())));
                    }
                    [pat] if scalar_const_pattern(pat) => {
                        if !matches_scalar_pattern(prog, pat, value, Some(ty), 0)? { continue; }
                    }
                    _ => return Err("unsupported Some pattern in array constant".into()),
                },
                (Pat::TupleStruct(path, _), None) if variant_named(path, "Some") => continue,
                (Pat::Path(path), Some(_)) if variant_named(path, "None") => continue,
                (Pat::Ident(false, _, name, None), Some(_)) if name == "None" => continue,
                _ => return Err("unsupported Option pattern in array constant".into()),
            }
            let resolve = |expr: &Expr| -> R<Expr> {
                if let Some(binding) = &binding {
                    put(prog, &subst(prog, expr, std::slice::from_ref(binding))?, env)
                } else {
                    put(prog, expr, env)
                }
            };
            if let Some(guard) = &arm.guard && !bool_from_bits(prog.eval_const(&resolve(guard)?, 0)?) {
                continue;
            }
            return resolve(arm_body(arm).ok_or("unsupported Option arm in array constant")?);
        }
        Err("no matching Option arm in array constant".into())
    }
    fn selected_arm<'a>(prog: &Program, scrutinee: &Expr, arms: &'a [Arm], env: &[(String, CVal)]) -> R<&'a Arm> {
        if let Expr::Path(None, p) = strip_parens(scrutinee)
            && let Some((_, CVal::Record(value @ Expr::Path(None, path)))) = ident(p).and_then(|n| env.iter().rev().find(|(key, _)| key == n))
            && let Some((sid, _)) = prog.variant_by_p(&crate::program::PPath::of(path), None)
        {
            for arm in arms {
                if const_enum_bindings(prog, &arm.pat, value, sid, 0)?.is_some_and(|bindings| bindings.is_empty())
                    && match &arm.guard {
                        Some(guard) => bool_from_bits(prog.eval_const(&put(prog, guard, env)?, 0)?),
                        None => true,
                    }
                {
                    return Ok(arm);
                }
            }
            return Err("no matching arm in array constant".to_string());
        }
        // A record can be inspected by guards without converting it to a discriminant.
        if arms.iter().all(|arm| matches!(arm.pat, Pat::Wild))
            && let Expr::Path(None, p) = strip_parens(scrutinee)
            && let Some((_, CVal::Record(_))) = ident(p).and_then(|n| env.iter().rev().find(|(key, _)| key == n))
        {
            for arm in arms {
                if match &arm.guard {
                    Some(guard) => bool_from_bits(prog.eval_const(&put(prog, guard, env)?, 0)?),
                    None => true,
                } {
                    return Ok(arm);
                }
            }
            return Err("no matching arm in array constant".into());
        }
        let want = arms.iter().find_map(|arm| pattern_int_type(prog, &arm.pat));
        let (value, ty) = eval(prog, scrutinee, env, want)?;
        for arm in arms {
            if matches_scalar_pattern(prog, &arm.pat, value, ty, 0)?
                && match &arm.guard {
                    Some(guard) => bool_from_bits(prog.eval_const(&put(prog, guard, env)?, 0)?),
                    None => true,
                }
            {
                return Ok(arm);
            }
        }
        Err("no matching arm in array constant".to_string())
    }
    fn arm_body(arm: &Arm) -> Option<&Expr> {
        match &arm.body {
            Expr::Block(None, false, b) => match b.stmts.as_slice() {
                [Stmt::Expr(expr, false)] => Some(expr),
                _ => None,
            },
            expr => Some(expr),
        }
    }
    fn match_int_type(prog: &Program, arms: &[Arm], env: &[(String, CVal)]) -> Option<It> {
        arms.iter().find_map(|arm| eval(prog, arm_body(arm)?, env, None).ok()?.1)
    }
    fn step(steps: &mut u32) -> R<()> {
        *steps += 1;
        if *steps > 1 << 20 {
            return Err("constant evaluation took too long".to_string());
        }
        Ok(())
    }
    fn scoped(prog: &Program, block: &Block, env: &mut Vec<(String, CVal)>, steps: &mut u32, eit: Option<It>, implicit_return: bool, locals: Option<&crate::ast_infer::LetTypes>) -> R<ArrayFlow> {
        let outer_len = env.len();
        let flow = run(prog, &block.stmts, env, steps, eit, None, implicit_return, locals);
        env.truncate(outer_len);
        flow
    }
    fn condition(prog: &Program, expr: &Expr, env: &mut Vec<(String, CVal)>, steps: &mut u32, eit: Option<It>, locals: Option<&crate::ast_infer::LetTypes>) -> R<bool> {
        match strip_parens(expr) {
            Expr::Block(None, _, block) => {
                let Some((Stmt::Expr(value, false), statements)) = block.stmts.split_last() else {
                    return Err("unsupported block condition in a constant".into());
                };
                let outer = env.len();
                let result = run(prog, statements, env, steps, eit, None, false, locals).and_then(|flow| {
                    if matches!(flow, ArrayFlow::Next) {
                        condition(prog, value, env, steps, eit, locals)
                    } else {
                        Err("unsupported control flow in a constant block condition".into())
                    }
                });
                env.truncate(outer);
                result
            }
            Expr::Loop(None, body) => loop {
                step(steps)?;
                match scoped(prog, body, env, steps, eit, false, locals)? {
                    ArrayFlow::BreakValue(value) => break const_enum_if_condition(prog, &value, 0),
                    ArrayFlow::Next | ArrayFlow::Continue => {}
                    _ => break Err("unsupported control flow in a constant loop condition".into()),
                }
            },
            Expr::Binary(operator, left, right, _) if operator == "&&" || operator == "||" => {
                let left = condition(prog, left, env, steps, eit, locals)?;
                if left == (operator == "||") { Ok(left) } else { condition(prog, right, env, steps, eit, locals) }
            }
            _ => Ok(bool_from_bits(eval(prog, expr, env, None)?.0)),
        }
    }
    fn branch(prog: &Program, mut e: &Expr, env: &mut Vec<(String, CVal)>, steps: &mut u32, eit: Option<It>, implicit_return: bool, locals: Option<&crate::ast_infer::LetTypes>) -> R<ArrayFlow> {
        loop {
            match e {
                Expr::If(c, body, els) => {
                    step(steps)?;
                    if let Expr::Let(pat, x) = &**c {
                        if let Some(binding) = option_binding(prog, pat, x, env)? {
                            let outer = env.len();
                            env.extend(binding);
                            let flow = scoped(prog, body, env, steps, eit, implicit_return, locals);
                            env.truncate(outer);
                            return flow;
                        }
                    } else if condition(prog, c, env, steps, eit, locals)? {
                        return scoped(prog, body, env, steps, eit, implicit_return, locals);
                    }
                    let Some(els) = els else { return Ok(ArrayFlow::Next) };
                    e = els;
                }
                Expr::Block(None, _, body) => return scoped(prog, body, env, steps, eit, implicit_return, locals),
                _ => return Err("unsupported array constant".to_string()),
            }
        }
    }
    /// A unit value, for what evaluating it runs: `()`, an `if` of two, or an element of `[(); N]`, whose index is checked
    fn unit_value(prog: &Program, e: &Expr, env: &[(String, CVal)]) -> R<()> {
        let tail = |block: &Block| match block.stmts.as_slice() {
            [] => Ok(None),
            [Stmt::Expr(value, false)] => Ok(Some(value.clone())),
            _ => Err("unsupported unit value in a constant".to_string()),
        };
        match strip_parens(e) {
            Expr::Tuple(items) if items.is_empty() => Ok(()),
            Expr::Block(None, _, block) => tail(block)?.map_or(Ok(()), |value| unit_value(prog, &value, env)),
            Expr::If(c, then, els) if !matches!(&**c, Expr::Let(..)) => {
                if bool_from_bits(prog.eval_const(&put(prog, c, env)?, 0)?) {
                    tail(then)?.map_or(Ok(()), |value| unit_value(prog, &value, env))
                } else {
                    els.as_deref().map_or(Ok(()), |els| unit_value(prog, els, env))
                }
            }
            Expr::Index(array, index, _) if let Expr::Repeat(item, len) = strip_parens(array)
                && matches!(strip_parens(item), Expr::Tuple(items) if items.is_empty()) =>
            {
                let len = prog.eval_const(&put(prog, len, env)?, 0)?;
                let index = prog.eval_const(&put(prog, index, env)?, 0)?;
                if index < len {
                    return Ok(());
                }
                Err(format!("index out of bounds: the length is {len} but the index is {index} (E0080)"))
            }
            _ => Err("unsupported unit value in a constant".into()),
        }
    }
    // (the type of a local `name` that a later statement fixes: an assignment of it, alone or as an operand of an
    // arithmetic or bitwise operator, to an element of a typed array local or to a typed integer local; in a `while`
    // or `if` body too)
    // (Err: an assignment of it whose destination is declared after it, so its type is not known here)
    fn later_type(prog: &Program, stmts: &[Stmt], name: &str, env: &[(String, CVal)]) -> Option<Result<It, ()>> {
        // (the type a `let` gives its local without running it: the written one, or a literal's suffix (`0u8`, `[0u8; N]`,
        // `[1u8, 2]`))
        fn let_ty(prog: &Program, ty: &Option<crate::parse::Ty>, init: Option<&Expr>) -> Option<It> {
            let lit = |e: &Expr| match e {
                Expr::Lit(..) => prog.eval_t(e, 0, None).ok().and_then(|r| r.1),
                _ => None,
            };
            ann(prog, ty).or_else(|| match init? {
                Expr::Repeat(x, _) => lit(x),
                Expr::Array(xs) => xs.first().and_then(lit),
                x => lit(x),
            })
        }
        fn names(e: &Expr, name: &str) -> bool {
            match e {
                Expr::Path(None, p) => p.segs.len() == 1 && p.segs[0].name == name,
                Expr::Paren(x) => names(x, name),
                Expr::Binary(op, a, b, _) if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^") => names(a, name) || names(b, name),
                Expr::Binary(op, a, _, _) if matches!(op.as_str(), "<<" | ">>") => names(a, name),
                Expr::Unary(op, x, _) if op == "!" || op == "-" => names(x, name),
                _ => false,
            }
        }
        // (sh: the locals declared after name's `let`, which an assignment's destination may then be, each with the type
        // its own `let` shows (let_ty): env has no such local yet, or an earlier one of the name)
        fn in_block(prog: &Program, stmts: &[Stmt], name: &str, env: &[(String, CVal)], sh: &mut Vec<(String, Option<It>)>) -> Option<Result<It, ()>> {
            for st in stmts {
                // (a local of the same name after this one is another)
                if let Stmt::Let(pat, ty, init, ..) = st {
                    if let crate::parse::Pat::Ident(_, _, n, None) = pat {
                        if n == name {
                            return None;
                        }
                        sh.push((n.clone(), let_ty(prog, ty, init.as_ref())));
                    } else {
                        // (a pattern's names are not looked into: no destination is taken after it)
                        sh.push((String::new(), None));
                    }
                }
                let Stmt::Expr(e, _) = st else { continue };
                let t = match e {
                    // (a shift's count does not take the type of what it shifts: `x <<= n`)
                    Expr::AssignOp(op, ..) if op == "<<" || op == ">>" => None,
                    Expr::Assign(_, rhs, _) | Expr::AssignOp(_, _, rhs, _) if names(rhs, name) && sh.iter().any(|s| s.0.is_empty()) => Some(Err(())),
                    Expr::Assign(l, rhs, _) | Expr::AssignOp(_, l, rhs, _) if names(rhs, name) => {
                        let local = match &**l {
                            Expr::Index(a, _, _) => match &**a {
                                Expr::Path(None, p) if p.segs.len() == 1 => Some(p.segs[0].name.as_str()),
                                _ => None,
                            },
                            Expr::Path(None, p) if p.segs.len() == 1 => Some(p.segs[0].name.as_str()),
                            _ => None,
                        };
                        match local {
                            Some(n) if sh.iter().any(|s| s.0 == n) => Some(sh.iter().rev().find(|s| s.0 == n).and_then(|s| s.1).ok_or(())),
                            Some(n) => match env.iter().rev().find(|(k, _)| k == n) {
                                Some((_, CVal::Arr(_, t, _))) if matches!(&**l, Expr::Index(..)) => t.map(Ok),
                                Some((_, CVal::Int(_, t))) if !matches!(&**l, Expr::Index(..)) => t.map(Ok),
                                _ => None,
                            },
                            None => None,
                        }
                    }
                    Expr::While(None, _, b) | Expr::Loop(None, b) | Expr::Block(None, _, b) => {
                        in_block(prog, &b.stmts, name, env, &mut sh.clone())
                    }
                    Expr::If(_, a, b) => in_block(prog, &a.stmts, name, env, &mut sh.clone()).or_else(|| match b.as_deref() {
                        Some(Expr::Block(None, false, b)) => in_block(prog, &b.stmts, name, env, &mut sh.clone()),
                        Some(x @ Expr::If(..)) => in_block(prog, &[Stmt::Expr(x.clone(), false)], name, env, &mut sh.clone()),
                        _ => None,
                    }),
                    _ => None,
                };
                if t.is_some() {
                    return t;
                }
            }
            None
        }
        in_block(prog, stmts, name, env, &mut vec![])
    }
    // (tail: the array local the block gives, whose elements are the constant's type et: `let mut t = [0; 1];`'s
    // are u8 for a `[u8; 1]`)
    fn run(prog: &Program, stmts: &[Stmt], env: &mut Vec<(String, CVal)>, steps: &mut u32, eit: Option<It>, tail: Option<(&str, Ty)>, implicit_return: bool, locals: Option<&crate::ast_infer::LetTypes>) -> R<ArrayFlow> {
        let bad = || "unsupported array constant".to_string();
        for (k, st) in stmts.iter().enumerate() {
            step(steps)?;
            let tail_returns = implicit_return && k + 1 == stmts.len();
            match st {
                Stmt::Let(Pat::Tuple(patterns), annotation, Some(init), None, _) => {
                    let init = put(prog, init, env)?;
                    let values = prog.eval_const_tuple(&init, annotation.as_ref(), 0, None)?;
                    if values.len() != patterns.len() {
                        return Err("tuple pattern length does not match the constant".into());
                    }
                    for (pattern, (value, kind)) in patterns.iter().zip(values) {
                        match pattern {
                            Pat::Ident(false, _, name, None) => env.push((name.clone(), CVal::Int(value, kind))),
                            Pat::Wild => {}
                            _ => return Err("unsupported tuple pattern in a constant".into()),
                        }
                    }
                }
                Stmt::Let(crate::parse::Pat::Ident(_, _, name, None), ty, Some(init), None, _) => {
                    if matches!(strip_parens(init), Expr::Lit(..) | Expr::Macro(..) | Expr::MethodCall(..))
                        && let Ok(value) = put(prog, init, env)
                        && let Some((kind, contents)) = const_string_bytes(prog, &value, 0)
                    {
                        let value = match kind {
                            ConstStringKind::Str => CVal::Str(value),
                            _ => CVal::Bytes(contents),
                        };
                        env.push((name.clone(), value));
                        continue;
                    }
                    if let Expr::Path(None, path) = strip_parens(init)
                        && let Some((sid, variant)) = prog.variant_by_p(&crate::program::PPath::of(path), None)
                        && prog.structs[sid as usize].variants[variant].fields.is_empty()
                    {
                        env.push((name.clone(), CVal::Record(strip_parens(init).clone())));
                        continue;
                    }
                    // Keep the variant, not just the discriminant. Later statements
                    // may call its inherent const methods before casting it to an index.
                    if let Expr::Index(base, index, span) = strip_parens(init)
                        && let Expr::Path(None, path) = strip_parens(base)
                        && let Some((id, _)) = assoc_const(prog, path)
                        && let Ty::Array(Ty::Struct(owner), _) = prog.consts[id as usize].ty
                        && prog.structs[*owner as usize].is_enum
                    {
                        let (value, _, _) = prog.const_index_part(base, &put(prog, index, env)?, *span, 0)?;
                        let Expr::Path(None, variant) = strip_parens(&value) else { return Err(bad()) };
                        if !matches!(prog.const_unit_variant(variant), Some((sid, _)) if sid == *owner) {
                            return Err(bad());
                        }
                        env.push((name.clone(), CVal::Record(value)));
                        continue;
                    }
                    if let Expr::Index(base, index, span) = strip_parens(init)
                        && let Expr::Path(None, path) = strip_parens(base)
                        && let Some(key) = ident(path)
                        && !env.iter().any(|(n, _)| n == key)
                        && let Some(&id) = prog.const_index.get(key)
                        && let Some(value) = const_table_row(prog, id, base, &put(prog, index, env)?, span.start)
                    {
                        env.push((name.clone(), value?));
                        continue;
                    }
                    if matches!(init, Expr::Unary(..) | Expr::Match(..))
                        && let Ok(Expr::Unary(op, literal, _)) = put(prog, init, env)
                        && op == "*"
                        && let Some((ConstStringKind::ByteArray, bytes)) = const_string_bytes(prog, &literal, 0)
                    {
                        env.push((name.clone(), CVal::Arr(bytes.into_iter().map(i128::from).collect(), It::of_ty(Ty::U8), false)));
                        continue;
                    }
                    // (without a written type, the type a later assignment gives it, as rustc infers it: `let x =
                    // (!0 >> 4) & 255; t[0] = x;` is a u8 (15) of a `[u8; N]`)
                    // A returned payload can constrain an unannotated array's width before any write to it.
                    // Scalar tables can also use a local array of records to compute indices.
                    let inferred = locals.and_then(|types| types.get(&crate::ast_infer::stmt_key(st))).copied().or_else(|| {
                        if let Some(ty @ crate::parse::Ty::Array(..)) = ty {
                            let array = prog.resolve(&crate::ast_types::tysyn(ty, None).ok()?).ok()?;
                            return matches!(array, Ty::Array(Ty::Struct(_), _)).then_some(array);
                        }
                        let Expr::Index(..) = strip_parens(init) else { return None };
                        let (slot, _) = nested_array_local(init, env)?;
                        let CVal::NestedArray(_, Ty::Array(element @ Ty::Struct(_), _)) = env[slot].1 else { return None };
                        Some(*element)
                    });
                    let inferred_element = match inferred {
                        Some(Ty::Array(element, _)) => Some(*element),
                        other => other,
                    };
                    let value_ty = inferred_element.or_else(|| tail.filter(|(n, _)| *n == name).map(|(_, ty)| ty));
                    let mut want = ann(prog, ty).or_else(|| value_ty.and_then(It::of_ty));
                    let boolean_elements = || value_ty == Some(Ty::Bool) || bool_array_ann(prog, ty);
                    // (the later assignment's destination is declared after this `let` and shows no type: a value
                    // with no type of its own, a `match`'s arm included, is not kept with a guessed one)
                    let mut must = false;
                    if want.is_none() {
                        match later_type(prog, &stmts[k + 1..], name, env) {
                            Some(Ok(t)) => want = Some(t),
                            Some(Err(())) => must = true,
                            None => {}
                        }
                    }
                    let v = match init {
                        Expr::Repeat(item, len) if let Some(element) = inferred.and_then(|ty| int_tuple_array(prog, ty)) => {
                            let item = const_int_tuple(prog, &put(prog, item, env)?, element)?;
                            let len = prog.eval_const(&put(prog, len, env)?, 0)?;
                            CVal::Record(Expr::Array(vec![item; usize::try_from(len).map_err(|_| bad())?]))
                        }
                        Expr::Array(items) if let Some(element) = inferred.and_then(|ty| int_tuple_array(prog, ty)) => {
                            CVal::Record(Expr::Array(items.iter().map(|item| const_int_tuple(prog, &put(prog, item, env)?, element)).collect::<R<_>>()?))
                        }
                        // (of values kept as they are written, NonZero integers' and MaybeUninit's constructors)
                        Expr::Repeat(item, len) if wrapper_call(item).is_some() => {
                            let item = put(prog, item, env)?;
                            let len = prog.eval_const(&put(prog, len, env)?, 0)?;
                            CVal::Record(Expr::Array(vec![item; usize::try_from(len).map_err(|_| bad())?]))
                        }
                        Expr::Array(items) if items.first().is_some_and(|item| wrapper_call(item).is_some()) => {
                            CVal::Record(put(prog, init, env)?)
                        }
                        // Preserve the typed tuple path above. Records and fieldless variants
                        // need their constructors when a later statement reads the element.
                        Expr::Repeat(..) | Expr::Array(_)
                            if let Some(ty @ Ty::Array(Ty::Array(..) | Ty::Struct(_), _)) = inferred =>
                        {
                            let value = nested_array_value(prog, &put(prog, init, env)?, ty, 0)?;
                            CVal::NestedArray(value, ty)
                        }
                        Expr::MethodCall(..) if let Some(ty @ Ty::Array(..)) = inferred => {
                            array_view_value(prog, &put(prog, init, env)?, ty, 0)?
                        }
                        x if let Some(Ty::Struct(sid)) = inferred && prog.structs[sid as usize].is_enum => {
                            CVal::Record(put(prog, x, env)?)
                        }
                        x if matches!(inferred, Some(Ty::Struct(id)) if !prog.is_tuple(id))
                            || matches!(prog.const_ty_of(x), Some(Ty::Struct(_))) =>
                        {
                            CVal::Record(prog.const_record_value(&put(prog, x, env)?, 0)?)
                        }
                        Expr::Repeat(x, len) => {
                            let expr = put(prog, x, env)?;
                            let boolean = boolean_elements() || crate::program::is_bool_expr(&expr);
                            let (x, t) = eval_substituted(prog, &expr, want)?;
                            let len = prog.eval_const(&put(prog, len, env)?, 0)?;
                            CVal::Arr(vec![x; usize::try_from(len).map_err(|_| bad())?], t, boolean)
                        }
                        Expr::Array(xs) => {
                            let mut t = want;
                            let mut boolean = boolean_elements();
                            let mut vs = vec![];
                            for x in xs {
                                let expr = put(prog, x, env)?;
                                boolean |= crate::program::is_bool_expr(&expr);
                                let (v, xt) = eval_substituted(prog, &expr, t)?;
                                t = t.or(xt);
                                vs.push(v);
                            }
                            CVal::Arr(vs, t, boolean)
                        }
                        // (the array a const fn returns, `let mut results = table();`)
                        Expr::Call(..) if let Some(ty @ Ty::Array(element, _)) = inferred => {
                            let init = put(prog, init, env)?;
                            if matches!(element, Ty::Array(..)) {
                                CVal::NestedArray(nested_array_value(prog, &init, ty, 0)?, ty)
                            } else {
                                array_view_value(prog, &init, ty, 0)?
                            }
                        }
                        // (another local or a parameter that is an array or a record, as a whole: `let mut r = s;`, a
                        //  copy of it. rav1e's `const fn invert<const N: usize>(scan: [u16; N])`)
                        x if let Expr::Path(None, p) = strip_parens(x)
                            && let Some((_, value @ (CVal::Arr(..) | CVal::NestedArray(..) | CVal::Record(_)))) =
                                ident(p).and_then(|n| env.iter().rev().find(|(k, _)| k == n)) =>
                        {
                            value.clone()
                        }
                        Expr::Match(x, arms) if option_call(prog, x).is_none() && !checked_call(x) => {
                            let arm = selected_arm(prog, x, arms, env)?;
                            // (the match's type: the written one, or that of the first arm whose value has one, as
                            // `match c { 0 => 1u8, _ => !0 >> 4 }` is a u8 (15))
                            let want = want.or_else(|| match_int_type(prog, arms, env));
                            let body = arm_body(arm).ok_or_else(bad)?;
                            // (a bool's arms, `match c { 0 => true, _ => false }`: a bool, as the `let` of one below)
                            let boolean = matches!(ty, Some(crate::parse::Ty::Path(None, p)) if p.segs.len() == 1 && p.segs[0].name == "bool");
                            if boolean || crate::program::is_bool_expr(&put(prog, body, env)?) {
                                CVal::Bool(bool_from_bits(prog.eval_const(&put(prog, body, env)?, 0)?))
                            } else {
                                let (v, t) = eval(prog, body, env, want)?;
                                CVal::Int(v, t)
                            }
                        }
                        // (a bool, by its written type or its form: `let b = true`, `let c = i < n && b`)
                        x if inferred == Some(Ty::Bool) || matches!(ty, Some(crate::parse::Ty::Path(None, p)) if p.segs.len() == 1 && p.segs[0].name == "bool")
                            || crate::program::is_bool_expr(&put(prog, x, env)?) =>
                        {
                            CVal::Bool(bool_from_bits(prog.eval_const(&put(prog, x, env)?, 0)?))
                        }
                        x => {
                            let (v, t) = eval(prog, x, env, want)?;
                            CVal::Int(v, t)
                        }
                    };
                    if must && matches!(v, CVal::Int(_, None) | CVal::Arr(_, None, false)) {
                        return Err(bad());
                    }
                    if locals.is_some() && matches!(v, CVal::Arr(_, None, false)) {
                        return Err("cannot determine array element type in a constant call".into());
                    }
                    env.push((name.clone(), v));
                }
                Stmt::Item(item) if let crate::parse::ItemKind::Const(name, Some(ty), Some(value)) = &item.kind => {
                    let ty = prog.resolve(&crate::ast_types::tysyn(ty, None)?)?;
                    let want = It::of_ty(ty).ok_or_else(bad)?;
                    let (value, actual) = prog.eval_t(value, 0, Some(want))?;
                    if actual.is_some_and(|actual| actual.name() != want.name()) {
                        return Err("mismatched type of a local constant".into());
                    }
                    env.push((name.clone(), CVal::Int(value, Some(want))));
                }
                Stmt::Expr(Expr::While(None, c, body), _) if let Expr::Let(pat, x) = &**c => loop {
                    step(steps)?;
                    let Some(binding) = option_binding(prog, pat, x, env)? else { break };
                    let outer = env.len();
                    env.extend(binding);
                    let flow = scoped(prog, body, env, steps, eit, false, locals);
                    env.truncate(outer);
                    match flow? {
                        ArrayFlow::Break => break,
                        ArrayFlow::BreakValue(_) => return Err("cannot break with a value from a while condition".into()),
                        flow @ ArrayFlow::Return(_) => return Ok(flow),
                        ArrayFlow::Next | ArrayFlow::Continue => {}
                    }
                },
                Stmt::Expr(Expr::While(None, ..) | Expr::Loop(None, _), _) => {
                    let (condition, body) = match st {
                        Stmt::Expr(Expr::While(_, c, body), _) => (Some(c.as_ref()), body),
                        Stmt::Expr(Expr::Loop(_, body), _) => (None, body),
                        _ => unreachable!(),
                    };
                    loop {
                        step(steps)?;
                        if let Some(c) = condition
                            && !bool_from_bits(eval(prog, c, env, None)?.0)
                        {
                            break;
                        }
                        match scoped(prog, body, env, steps, eit, false, locals)? {
                            ArrayFlow::Break => break,
                            ArrayFlow::BreakValue(value) => {
                                if condition.is_some() { return Err("cannot break with a value from while".into()); }
                                if tail_returns && matches!(st, Stmt::Expr(_, false)) { return Ok(ArrayFlow::Return(value)); }
                                break;
                            }
                            flow @ ArrayFlow::Return(_) => return Ok(flow),
                            ArrayFlow::Next | ArrayFlow::Continue => {}
                        }
                    }
                }
                Stmt::Expr(e @ (Expr::If(..) | Expr::Block(None, ..)), semi) => {
                    let flow = branch(prog, e, env, steps, eit, tail_returns && !semi, locals)?;
                    if !matches!(flow, ArrayFlow::Next) {
                        return Ok(flow);
                    }
                }
                Stmt::Expr(Expr::Return(Some(value), _), _) => return Ok(ArrayFlow::Return(Box::new(put(prog, value, env)?))),
                Stmt::Expr(Expr::Break(None, None, _), _) => return Ok(ArrayFlow::Break),
                Stmt::Expr(Expr::Break(None, Some(value), _), _) => return Ok(ArrayFlow::BreakValue(Box::new(put(prog, value, env)?))),
                Stmt::Expr(Expr::Continue(None, _), _) => return Ok(ArrayFlow::Continue),
                Stmt::Expr(Expr::MethodCall(receiver, method, types, args, _), true)
                    if method == "encode_utf8" && types.is_empty()
                        && let [Expr::Ref(true, destination)] = args.as_slice()
                        && let Expr::Path(None, path) = strip_parens(destination)
                        && let Some(name) = ident(path)
                        && let Some(ch) = char_local(receiver, env) =>
                {
                    // Mutate only a byte buffer declared mutable in this block.
                    let binding = stmts[..k].iter().rev().find_map(|statement| match statement {
                        Stmt::Let(Pat::Ident(false, mutable, local, None), ..) if local == name => Some(*mutable),
                        _ => None,
                    });
                    if binding != Some(true) { return Err(format!("cannot borrow `{name}` as mutable (E0596)")); }
                    let Some((_, CVal::Arr(bytes, Some(kind), false))) = env.iter_mut().rev().find(|(key, _)| key == name) else {
                        return Err("expected a byte array in encode_utf8".into());
                    };
                    if *kind != It::U8 { return Err("expected u8 elements in encode_utf8 (E0308)".into()); }
                    if bytes.len() < ch.len_utf8() { return Err("buffer too small for encode_utf8 (E0080)".into()); }
                    for (byte, &value) in bytes.iter_mut().zip(ch.encode_utf8(&mut [0; 4]).as_bytes()) {
                        *byte = i128::from(value);
                    }
                }
                Stmt::Expr(e @ Expr::Macro(..), _) if let Some(result) = prog.const_assert_statement(e, |condition| eval(prog, condition, env, None)) => {
                    result?;
                }
                Stmt::Expr(Expr::Macro(p, _, _), _) if p.segs.last().is_some_and(|s| s.name == "panic") => {
                    return Err("evaluation of constant value failed: panicked (E0080)".to_string());
                }
                Stmt::Expr(Expr::Assign(l, rhs, _), _) | Stmt::Expr(Expr::AssignOp(_, l, rhs, _), _) => {
                    let rhs = match st {
                        Stmt::Expr(Expr::AssignOp(op, ..), _) => Expr::Binary(op.clone(), l.clone(), rhs.clone(), Default::default()),
                        _ => (**rhs).clone(),
                    };
                    match &**l {
                        Expr::Index(a, index, _) if let Expr::Field(base, field, _) = &**a
                            && let Expr::Path(None, p) = strip_parens(base)
                            && let Some(name) = ident(p) =>
                        {
                            let slot = env.iter().rposition(|(key, _)| key == name).ok_or_else(bad)?;
                            let CVal::Record(record) = &env[slot].1 else { return Err(bad()) };
                            let Some(Ty::Struct(owner)) = prog.const_ty_of(record) else { return Err(bad()) };
                            let Some((Ty::Array(element, _), _)) = prog.field(owner, field) else { return Err(bad()) };
                            let index = prog.eval_const(&put(prog, index, env)?, 0)?;
                            let index = usize::try_from(index).map_err(|_| "index out of bounds in constant")?;
                            let value = put(prog, &rhs, env)?;
                            let value = if let Some(kind) = It::of_ty(*element) {
                                let (bits, _) = prog.eval_t(&value, 0, Some(kind))?;
                                crate::program::typed_lit(kind.wrap(bits), Some(kind), crate::parse::expr_pos(&value))
                            } else {
                                eval_at(prog, &value, *element, 0)?;
                                value
                            };
                            let CVal::Record(Expr::Struct(_, fields, None)) = &mut env[slot].1 else { return Err(bad()) };
                            let Some((_, Expr::Array(items))) = fields.iter_mut().find(|(key, _)| key == field) else { return Err(bad()) };
                            *items.get_mut(index).ok_or("index out of bounds in constant")? = value;
                        }
                        Expr::Path(None, p) if p.segs.len() == 1 => {
                            let new = match env.iter().rev().find(|(n, _)| *n == p.segs[0].name) {
                                Some((_, CVal::Int(_, t))) => {
                                    let (x, xt) = eval(prog, &rhs, env, *t)?;
                                    CVal::Int(x, t.or(xt))
                                }
                                Some((_, CVal::Bool(_))) => CVal::Bool(bool_from_bits(prog.eval_const(&put(prog, &rhs, env)?, 0)?)),
                                Some((_, CVal::Record(old))) if matches!(old, Expr::Struct(..)) => {
                                    let value = prog.const_record_value(&put(prog, &rhs, env)?, 0)?;
                                    if prog.const_ty_of(old) != prog.const_ty_of(&value) {
                                        return Err("mismatched assignment type in constant".into());
                                    }
                                    CVal::Record(value)
                                }
                                _ => return Err(bad()),
                            };
                            if let Some((_, v)) = env.iter_mut().rev().find(|(n, _)| *n == p.segs[0].name) {
                                *v = new;
                            }
                        }
                        // (an element of an array of tuples: the tuple, each field at the type the element's holds)
                        Expr::Index(a, i, _) if let Expr::Path(None, p) = &**a
                            && let Some(name) = ident(p)
                            && let Some(slot) = env.iter().rposition(|(key, value)| key == name && matches!(value, CVal::Record(Expr::Array(items)) if items.first().is_some_and(|item| matches!(item, Expr::Tuple(_))))) =>
                        {
                            let i = prog.eval_const(&put(prog, i, env)?, 0)?;
                            let i = usize::try_from(i).map_err(|_| "index out of bounds in constant")?;
                            let value = put(prog, &rhs, env)?;
                            let CVal::Record(Expr::Array(items)) = &env[slot].1 else { return Err(bad()) };
                            let Expr::Tuple(old) = items.get(i).ok_or("index out of bounds in constant")? else { return Err(bad()) };
                            let Expr::Tuple(new) = strip_parens(&value) else { return Err(bad()) };
                            if new.len() != old.len() {
                                return Err(bad());
                            }
                            let new = new.iter().zip(old).map(|(item, old)| {
                                let kind = prog.eval_t(old, 0, None)?.1;
                                let (bits, _) = prog.eval_t(item, 0, kind)?;
                                Ok(crate::program::typed_lit(kind.map_or(bits, |kind| kind.wrap(bits)), kind, crate::parse::expr_pos(item)))
                            }).collect::<R<Vec<_>>>()?;
                            let CVal::Record(Expr::Array(items)) = &mut env[slot].1 else { return Err(bad()) };
                            items[i] = Expr::Tuple(new);
                        }
                        // (an element of an array of wrapped values, `nonzero[i] = MaybeUninit::new(..)`)
                        Expr::Index(a, i, _) if let Expr::Path(None, p) = &**a
                            && let Some(name) = ident(p)
                            && let Some(slot) = env.iter().rposition(|(key, _)| key == name)
                            && matches!(&env[slot].1, CVal::Record(Expr::Array(items)) if items.first().is_some_and(|item| wrapper_call(item).is_some())) =>
                        {
                            let i = prog.eval_const(&put(prog, i, env)?, 0)?;
                            let value = put(prog, &rhs, env)?;
                            wrapper_call(&value).ok_or_else(bad)?;
                            let CVal::Record(Expr::Array(items)) = &mut env[slot].1 else { return Err(bad()) };
                            *usize::try_from(i).ok().and_then(|i| items.get_mut(i)).ok_or("index out of bounds in constant")? = value;
                        }
                        Expr::Index(..) if let Some((slot, indices)) = nested_array_local(l, env) => {
                            let CVal::NestedArray(_, mut ty) = env[slot].1 else { unreachable!() };
                            let mut positions = Vec::with_capacity(indices.len());
                            for index in indices {
                                let Ty::Array(element, length) = ty else { return Err(bad()) };
                                let index = prog.eval_const_as(&put(prog, index, env)?, Ty::Usize)?;
                                if index >= i128::from(length) {
                                    return Err("index out of bounds in constant".into());
                                }
                                positions.push(index as usize);
                                ty = *element;
                            }
                            let rhs = nested_array_value(prog, &put(prog, &rhs, env)?, ty, 0)?;
                            let CVal::NestedArray(value, _) = &mut env[slot].1 else { return Err(bad()) };
                            let mut value = value;
                            for index in positions {
                                let Expr::Array(items) = value else { return Err(bad()) };
                                value = items.get_mut(index).ok_or_else(bad)?;
                            }
                            *value = rhs;
                        }
                        Expr::Index(a, i, _) => {
                            let Expr::Path(None, p) = &**a else { return Err(bad()) };
                            let i = prog.eval_const(&put(prog, i, env)?, 0)?;
                            let t = match env.iter().rev().find(|(n, _)| *n == p.segs[0].name) {
                                Some((_, CVal::Arr(_, _, true))) => None,
                                Some((_, CVal::Arr(_, t, false))) => t.or(eit),
                                _ => return Err(bad()),
                            };
                            let (x, _) = eval(prog, &rhs, env, t)?;
                            match env.iter_mut().rev().find(|(n, _)| *n == p.segs[0].name) {
                                Some((_, CVal::Arr(xs, _, boolean))) => {
                                    let dst = xs.get_mut(usize::try_from(i).map_err(|_| bad())?).ok_or("index out of bounds in constant")?;
                                    *dst = if *boolean { bool_from_bits(x) as i128 } else { x };
                                }
                                _ => return Err(bad()),
                            }
                        }
                        _ => return Err(bad()),
                    }
                }
                // (a check run for its panic, `let _ = if raw[i] == 0 { [(); 0][i] } else { () };`)
                Stmt::Let(Pat::Wild, None, Some(init), None, _) => unit_value(prog, init, env)?,
                Stmt::Expr(value, false) if tail_returns => {
                    let value = put(prog, value, env)?;
                    return Ok(ArrayFlow::Return(Box::new(initialized_array(&value)?.unwrap_or(value))));
                }
                _ => return Err(bad()),
            }
        }
        Ok(ArrayFlow::Next)
    }
    thread_local! { static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    DEPTH.with(|depth| {
        let previous = depth.get();
        if previous >= 48 {
            return Err("constant evaluation recursed too deeply".into());
        }
        depth.set(previous + 1);
        let result = run(prog, stmts, env, &mut steps, tail.and_then(|(_, ty)| It::of_ty(ty)), tail, tail.is_none(), locals);
        depth.set(previous);
        result
    })
}
