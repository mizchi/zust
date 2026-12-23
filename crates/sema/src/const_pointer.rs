use crate::parse::{Block, Expr, GArg, Pat, Pos, Stmt, Ty as ParsedTy};
use crate::program::Program;
use crate::types::{CONST_LEN_BASE, Ty, intern};

mod fragments;

#[derive(Clone, Copy)]
struct Address {
    /// Named storage is shared by all borrows of fields of that static.
    allocation: Option<u32>,
    bytes: i128,
    align: u32,
    offset: i128,
    pointee: Ty,
    shared: bool,
    byte: Option<u8>,
}

#[derive(Clone, Copy)]
enum Value {
    Distance(i128),
    Predicate(bool),
    Stored(Ty),
    Borrowed(Ty, bool),
    Pointer(Address),
    Byte(u8),
    InvalidReference,
    RawSlice(Address, i128),
    Unspecified,
}

struct InvalidAccess(Pos, String);
type Check = Result<Option<Value>, InvalidAccess>;

/// Expressions like repeat counts may be folded without lowering the casts.
/// Validate casts and pointer operations before integer evaluation erases them.
pub fn illegal_operation(program: &Program, expr: &Expr) -> Option<(Pos, &'static str)> {
    let written = |mut e: &Expr| {
        while let Expr::Paren(inner) = e { e = inner; }
        let Expr::Cast(_, ty) = e else { return None };
        program.resolve(&crate::ast_types::tysyn(ty, None).ok()?).ok()
    };
    let pointer = |e| matches!(written(e), Some(Ty::Ptr(..) | Ty::Fn(_)));
    match expr {
        Expr::Closure(..) | Expr::Lit(..) | Expr::Path(..) => return None,
        Expr::Cast(from, _) if let Expr::Lit(text, pos) = &**from
            && written(expr) == Some(Ty::Char) && let Some(crate::lit::Lit::Int(i)) = crate::lit::lit(text)
            && (i.suffix().is_empty() && i.base10_digits().parse::<u8>().is_err()
                || !matches!(i.suffix(), "" | "u8")) => {
            return Some((*pos, "only `u8` can be cast into `char` (E0604)"));
        }
        Expr::Cast(from, _) if pointer(from) && written(expr).is_some_and(|ty| ty.is_int()) => {
            return Some((crate::parse::expr_pos(expr), "pointers cannot be cast to integers during const eval"));
        }
        Expr::Binary(op, lhs, rhs, span) if matches!(op.as_str(), "==" | "!=" | "<" | ">" | "<=" | ">=")
            && pointer(lhs) && pointer(rhs) => {
            return Some((span.start, "pointers cannot be reliably compared during const eval"));
        }
        Expr::Cast(from, _) if let (Some(Ty::Ptr(_, Ty::Array(a, _))), Some(Ty::Ptr(_, Ty::Slice(b)))) = (written(from), written(expr))
            && a != b && !program.has_param(**a) && !program.has_param(**b) => {
            return Some((crate::parse::expr_pos(expr), "cannot cast thin pointer to wide pointer with a different slice element type (E0607)"));
        }
        _ => {}
    }
    let mut result = None;
    crate::ast_closure::each_child_pub(expr, &mut |child| {
        if result.is_none() { result = illegal_operation(program, child); }
    });
    result
}

/// Fold the difference of pointers into a named allocation only when
/// both the provenance and the element stride are known.
pub fn difference(program: &Program, expression: &Expr, ty: Ty) -> Option<i128> {
    match (ty, evaluate(program, expression, &mut Vec::new(), 0).ok()??) {
        (Ty::Bool, Value::Predicate(value)) => Some(i128::from(value)),
        (Ty::Isize, Value::Distance(value)) => Some(value),
        _ => None,
    }
}

/// Check raw pointer operations whose allocation and access type are known from the initializer.
pub fn invalid_access(program: &Program, expression: &Expr) -> Option<String> {
    if let Some((pos, message)) = illegal_operation(program, expression) {
        return Some(format!("{}:{}: {message}", pos.line, pos.col + 1));
    }
    let InvalidAccess(pos, message) = evaluate(program, expression, &mut Vec::new(), 0).err()
        .or_else(|| fragments::check(program, expression))?;
    Some(format!("{}:{}: {message} (E0080)", pos.line, pos.col + 1))
}

fn block<'a>(program: &Program, body: &'a Block, bindings: &mut Vec<(&'a str, Value)>, depth: u8) -> Check {
    let outer = bindings.len();
    let evaluation = (|| {
        let unit = Value::Stored(Ty::Unit);
        let mut result = unit;
        for statement in &body.stmts {
            result = match statement {
                Stmt::Let(Pat::Ident(false, _, name, None), _, Some(value), None, _) => {
                    let Some(mut result) = evaluate(program, value, bindings, depth + 1)? else { return Ok(None) };
                    if matches!(result, Value::Stored(Ty::U8))
                        && let Some(byte) = integer(program, value, bindings).and_then(|n| u8::try_from(n).ok())
                    {
                        result = Value::Byte(byte);
                    }
                    bindings.push((name, result));
                    unit
                }
                Stmt::Let(Pat::Wild, _, Some(value), None, _) | Stmt::Expr(value, true) => {
                    if evaluate(program, value, bindings, depth + 1)?.is_none() { return Ok(None); }
                    unit
                }
                Stmt::Expr(value, false) => {
                    let Some(value) = evaluate(program, value, bindings, depth + 1)? else { return Ok(None) };
                    value
                }
                Stmt::Item(_) => unit,
                _ => return Ok(None),
            };
        }
        Ok(Some(result))
    })();
    bindings.truncate(outer);
    evaluation
}

fn tail(mut e: &Expr) -> &Expr {
    loop {
        match e {
            Expr::Paren(x) => e = x,
            Expr::Block(_, _, b) | Expr::Const(b) if let [Stmt::Expr(x, false)] = b.stmts.as_slice() => e = x,
            _ => return e,
        }
    }
}

fn evaluate<'a>(program: &Program, expression: &'a Expr, bindings: &mut Vec<(&'a str, Value)>, depth: u8) -> Check {
    if depth >= 32 { return Ok(None); }
    let resolve = |ty: &ParsedTy| program.resolve(&crate::ast_types::tysyn(ty, None).ok()?).ok();
    let value = match expression {
        Expr::Paren(inner) => return evaluate(program, inner, bindings, depth + 1),
        Expr::Block(None, _, body) | Expr::Const(body) => return block(program, body, bindings, depth + 1),
        Expr::If(condition, yes, no) => match &**condition {
            Expr::Lit(lit, _) if lit == "true" => return block(program, yes, bindings, depth + 1),
            Expr::Lit(lit, _) if lit == "false" => return no.as_deref().map_or(Ok(Some(Value::Stored(Ty::Unit))), |no| evaluate(program, no, bindings, depth + 1)),
            _ => return Ok(None),
        },
        Expr::Lit(text, _) => match crate::lit::lit(text) {
            Some(crate::lit::Lit::Int(value)) if value.suffix() == "f32" => Value::Stored(Ty::F32),
            Some(crate::lit::Lit::Int(value)) if value.suffix() == "f64" => Value::Stored(Ty::F64),
            Some(crate::lit::Lit::Int(value)) if value.suffix().is_empty() => Value::Unspecified,
            Some(crate::lit::Lit::Int(value)) => {
                let Some(ty) = Ty::from_suffix(value.suffix()) else { return Ok(None) };
                Value::Stored(ty)
            }
            Some(crate::lit::Lit::Float(value)) if value.suffix() == "f32" => Value::Stored(Ty::F32),
            Some(crate::lit::Lit::Float(value)) if value.suffix() == "f64" => Value::Stored(Ty::F64),
            Some(crate::lit::Lit::Bool(_)) => Value::Stored(Ty::Bool),
            Some(crate::lit::Lit::Char(_)) => Value::Stored(Ty::Char),
            Some(crate::lit::Lit::Byte(_)) => Value::Stored(Ty::U8),
            _ => return Ok(None),
        },
        Expr::Path(None, path) if !path.global && matches!(path.segs.as_slice(), [name] if name.args.is_empty()) => {
            let name = path.segs[0].name.as_str();
            if let Some((_, value)) = bindings.iter().rev().find(|(local, _)| *local == name) {
                return Ok(Some(*value));
            }
            let Some(&index) = program.const_index.get(name) else { return Ok(None) };
            let constant = &program.consts[index as usize];
            if let Ty::Ptr(..) = constant.ty {
                if constant.stat.is_some() { return Ok(None); }
                let Ok(initializer) = crate::parse::parse_expr(&constant.expr) else { return Ok(None) };
                // Each initializer reports its own diagnostic at its original source position.
                return Ok(evaluate(program, &initializer, &mut Vec::new(), depth + 1).ok().flatten().filter(|value| matches!(value, Value::Pointer(_))));
            }
            if let Ty::Struct(sid) = constant.ty
                && program.struct_index.get("NonNull") == Some(&program.base_of(sid))
                && let Ok(init) = crate::parse::parse_expr(&constant.expr)
                && let Expr::Call(callee, args) = tail(&init)
                && args.is_empty() && let Expr::Path(None, path) = &**callee
                && path.segs.last().is_some_and(|s| s.name == "dangling")
                && let Some(&element) = program.structs[sid as usize].args.first()
                && layout(program, element).is_some_and(|(size, _)| size != 0)
            {
                return Ok(Some(Value::InvalidReference));
            }
            Value::Stored(constant.ty)
        }
        Expr::Array(elements) => {
            let mut element_type = None;
            for element in elements {
                let ty = match evaluate(program, element, bindings, depth + 1)? {
                    Some(Value::Stored(ty)) => ty,
                    Some(Value::Unspecified) if matches!(element, Expr::Lit(..)) => continue,
                    _ => return Ok(None),
                };
                if element_type.replace(ty).is_some_and(|previous| previous != ty) { return Ok(None); }
            }
            if elements.is_empty() { return Ok(None); }
            let element_type = element_type.unwrap_or(Ty::I32);
            Value::Stored(Ty::Array(intern(element_type), elements.len() as u32))
        }
        Expr::Repeat(value, length) => {
            // A repeat count is evaluated even when its array is never read.
            evaluate(program, length, bindings, depth + 1)?;
            let Some(Value::Stored(ty)) = evaluate(program, value, bindings, depth + 1)? else { return Ok(None) };
            let Some(count) = integer(program, length, bindings).and_then(|n| u32::try_from(n).ok()).filter(|&n| n < CONST_LEN_BASE) else { return Ok(None) };
            Value::Stored(Ty::Array(intern(ty), count))
        }
        Expr::Ref(mutable, value) => {
            let ty = match evaluate(program, value, bindings, depth + 1)? {
                Some(Value::Stored(ty)) => ty,
                Some(Value::Byte(byte)) => {
                    let Some(address) = address_of(program, Ty::U8, Ty::U8) else { return Ok(None) };
                    return Ok(Some(Value::Pointer(Address { byte: Some(byte), shared: !mutable, ..address })));
                }
                Some(Value::Unspecified) => return Ok(Some(Value::Unspecified)),
                _ => return Ok(None),
            };
            Value::Borrowed(ty, !mutable)
        }
        Expr::Cast(value, ty) => {
            let Some(Ty::Ptr(_, pointee)) = resolve(ty) else {
                evaluate(program, value, bindings, depth + 1)?;
                return Ok(None);
            };
            if let Expr::Ref(mutable, place) = crate::program::strip_parens(value)
                && let Some((index, ty, start)) = crate::ast_consteval::static_place(program, place)
                && ty == *pointee
                && let Some(mut address) = address_of(program, program.consts[index as usize].ty, ty)
            {
                address.allocation = Some(index);
                address.offset = i128::from(start);
                address.shared = !mutable;
                return Ok(Some(Value::Pointer(address)));
            }
            let address = match evaluate(program, value, bindings, depth + 1)? {
                Some(Value::Pointer(address)) => Address { pointee: *pointee, ..address },
                Some(Value::Borrowed(referent, shared)) => {
                    let Some(address) = address_of(program, referent, *pointee) else { return Ok(None) };
                    Address { shared: shared && (referent.is_int() || referent.is_float() || matches!(referent, Ty::Char | Ty::Bool)), ..address }
                }
                Some(Value::Unspecified) if pointee.is_int() && matches!(&**value, Expr::Ref(false, _)) => {
                    let Some(address) = address_of(program, *pointee, *pointee) else { return Ok(None) };
                    Address { shared: true, ..address }
                }
                _ => return Ok(None),
            };
            Value::Pointer(address)
        }
        Expr::Macro(path, group, span) if path.segs.last().is_some_and(|seg| seg.name == "assert") => {
            let Some(args) = crate::ast_closure::macro_args_in(group, span.at) else { return Ok(None) };
            if let Some(test) = args.first() {
                evaluate(program, test, &mut bindings.clone(), depth + 1)?;
            }
            Value::Stored(Ty::Unit)
        }
        Expr::Unary(op, inner, _) if op == "!" => {
            return Ok(match evaluate(program, inner, bindings, depth + 1)? {
                Some(Value::Predicate(x)) => Some(Value::Predicate(!x)),
                Some(Value::Distance(x)) => Some(Value::Distance(!x)),
                other => other,
            });
        }
        Expr::Binary(op, lhs, rhs, _) if !matches!(op.as_str(), "&&" | "||") => {
            let left = evaluate(program, lhs, bindings, depth + 1)?;
            let right = evaluate(program, rhs, bindings, depth + 1)?;
            match (left, right) {
                (Some(Value::Distance(n)), _) if matches!(op.as_str(), "==" | "!=") => {
                    let Some(other) = integer(program, rhs, bindings) else { return Ok(None) };
                    Value::Predicate((n == other) == (op == "=="))
                }
                (Some(Value::Predicate(x)), Some(Value::Predicate(y))) if op == "&" => Value::Predicate(x & y),
                _ => return Ok(None),
            }
        }
        Expr::Call(callee, args) if let Expr::Path(None, path) = &**callee => {
            if let [ptr, len] = args.as_slice()
                && matches!(path.segs.as_slice(), [.., module, f] if module.name == "ptr" && f.name == "slice_from_raw_parts")
                && let Some(Value::Pointer(address)) = evaluate(program, ptr, bindings, depth + 1)?
                && let Some(len) = integer(program, len, bindings)
            {
                return Ok(Some(Value::RawSlice(address, len)));
            }
            let Some((params, source)) = program.const_fn_name(path).and_then(|name| program.const_fns.get(name)) else { return Ok(None) };
            if params.len() != args.len() { return Ok(None); }
            let mut locals = vec![];
            for (param, arg) in params.iter().zip(args) {
                let Some(v) = evaluate(program, arg, bindings, depth + 1)? else { return Ok(None) };
                locals.push((param.as_str(), v));
            }
            let Ok(body) = crate::parse::parse_expr(source) else { return Ok(None) };
            // Extending a borrow of a by-value parameter by transmuting
            // its lifetime does not extend the callee's stack frame.
            if let Expr::Call(f, values) = tail(&body)
                && let Expr::Path(None, p) = &**f && p.segs.last().is_some_and(|seg| seg.name == "transmute")
                && let [Expr::Ref(_, value)] = values.as_slice()
                && let Expr::Path(None, local) = &**value
                && matches!(local.segs.as_slice(), [s] if params.contains(&s.name))
            {
                return Ok(Some(Value::InvalidReference));
            }
            return evaluate(program, &body, &mut locals, depth + 1)
                .map_err(|InvalidAccess(_, msg)| InvalidAccess(path.pos, msg));
        }
        Expr::Index(base, index, span) if let Expr::Unary(op, ptr, _) = tail(base) && op == "*" => {
            if let Some(Value::RawSlice(address, len)) = evaluate(program, ptr, bindings, depth + 1)?
                && let Some(i) = integer(program, index, bindings)
                && i >= 0 && i < len
                && let Some((stride, _)) = layout(program, address.pointee)
                && i.checked_mul(stride).is_none_or(|offset| offset >= (1i128 << (program.size_align(Ty::Usize).0 * 8 - 1)))
            {
                return Err(InvalidAccess(span.at, "overflowing pointer arithmetic in slice index".into()));
            }
            return Ok(None);
        }
        Expr::MethodCall(receiver, name, types, args, span) => {
            if name == "len" && args.is_empty() && let Expr::Path(None, path) = &**receiver
                && let [seg] = path.segs.as_slice()
                && !bindings.iter().any(|(local, _)| *local == seg.name)
                && let Some(&index) = program.const_index.get(&seg.name)
                && program.consts[index as usize].stat == Some(true)
                && matches!(program.consts[index as usize].ty, Ty::Ref(_, Ty::Slice(_) | Ty::Str))
            {
                return Err(InvalidAccess(path.pos, "constant accesses mutable global memory".into()));
            }
            let Some(receiver) = evaluate(program, receiver, bindings, depth + 1)? else { return Ok(None) };
            let address = match receiver {
                Value::Stored(ty @ Ty::Array(element, _)) | Value::Borrowed(ty @ Ty::Array(element, _), _)
                    if matches!(name.as_str(), "as_ptr" | "as_mut_ptr") && types.is_empty() && args.is_empty() => {
                    let Some(address) = address_of(program, ty, *element) else { return Ok(None) };
                    return Ok(Some(Value::Pointer(address)));
                }
                Value::InvalidReference if name == "as_ref" && args.is_empty() => {
                    return Err(InvalidAccess(span.at, "dangling pointer used to construct a reference".into()));
                }
                Value::Pointer(address) => address,
                _ => return Ok(None),
            };
            match (name.as_str(), types.as_slice(), args.as_slice()) {
                ("offset_from", [], [base]) if address.allocation.is_some() => {
                    let Some(Value::Pointer(other)) = evaluate(program, base, bindings, depth + 1)? else { return Ok(None) };
                    if address.allocation != other.allocation || address.pointee != other.pointee {
                        return Ok(None);
                    }
                    let Some((stride, _)) = layout(program, address.pointee) else { return Ok(None) };
                    let delta = address.offset - other.offset;
                    if stride == 0 || delta % stride != 0 {
                        return Err(InvalidAccess(span.at, "pointer difference is not a whole number of elements".into()));
                    }
                    if delta != 0 && [address.offset, other.offset].iter().any(|offset| !(0..=address.bytes).contains(offset)) {
                        return Err(InvalidAccess(span.at, "pointer offset is outside its allocation".into()));
                    }
                    Value::Distance(delta / stride)
                }
                ("is_null", [], []) => {
                    if (address.offset < 0 || address.offset > address.bytes) && address.offset % i128::from(address.align) == 0 {
                        return Err(InvalidAccess(span.at, "null-ness of this pointer cannot be determined in const context".into()));
                    }
                    Value::Stored(Ty::Bool)
                }
                (name, [], [count]) if matches!(name, "wrapping_add" | "wrapping_sub" | "wrapping_offset" | "wrapping_byte_add" | "wrapping_byte_sub" | "wrapping_byte_offset") => {
                    let Some(count) = integer(program, count, bindings) else { return Ok(None) };
                    let Some((size, _)) = layout(program, address.pointee) else { return Ok(None) };
                    let stride = if name.starts_with("wrapping_byte_") { 1 } else { size };
                    let delta = (count as i64).wrapping_mul(stride as i64);
                    let offset = (address.offset as i64).wrapping_add(if name.ends_with("sub") { delta.wrapping_neg() } else { delta });
                    let offset = if program.size_align(Ty::Usize).0 == 4 { i128::from(offset as i32) } else { i128::from(offset) };
                    Value::Pointer(Address { offset, ..address })
                }
                ("cast", [GArg::Ty(ty)], []) => {
                    let Some(pointee) = resolve(ty) else { return Ok(None) };
                    Value::Pointer(Address { pointee, ..address })
                }
                ("read" | "read_unaligned", [], []) => {
                    check_access(program, address, span.at, name == "read")?;
                    Value::Stored(address.pointee)
                }
                ("write" | "write_unaligned", [], [value]) => {
                    if evaluate(program, value, bindings, depth + 1)?.is_some() {
                        check_access(program, address, span.at, name == "write")?;
                    }
                    return Ok(None);
                }
                (name, [], [count]) if matches!(name, "add" | "sub" | "offset" | "byte_add" | "byte_sub" | "byte_offset") => {
                    let Some(count) = integer(program, count, bindings) else { return Ok(None) };
                    if count < 0 && !name.ends_with("offset") { return Ok(None); }
                    let Some((size, _)) = layout(program, address.pointee) else { return Ok(None) };
                    let stride = if name.starts_with("byte_") { 1 } else { size };
                    let delta = count.checked_mul(stride).and_then(|n| if name.ends_with("sub") { n.checked_neg() } else { Some(n) });
                    let Some(delta) = delta.filter(|&n| i64::try_from(n).is_ok()) else {
                        return Err(InvalidAccess(span.at, "pointer offset does not fit in an `isize`".into()));
                    };
                    let offset = address.offset + delta;
                    if offset < 0 || offset > address.bytes {
                        return Err(InvalidAccess(span.at, "pointer offset is outside its allocation".into()));
                    }
                    Value::Pointer(Address { offset, ..address })
                }
                _ => return Ok(None),
            }
        }
        Expr::Unary(op, operand, span) if op == "*" => {
            let address = match evaluate(program, operand, bindings, depth + 1)? {
                Some(Value::Pointer(address)) => address,
                Some(Value::InvalidReference) => return Err(InvalidAccess(span.at, "dangling reference at dereference".into())),
                _ => return Ok(None),
            };
            check_access(program, address, span.at, true)?;
            Value::Stored(address.pointee)
        }
        Expr::Assign(place, value, _) => {
            // A write can invalidate local values. Report a proven invalid access,
            // then stop following this execution when the write is otherwise valid.
            if evaluate(program, value, bindings, depth + 1)?.is_some() {
                if let Expr::Unary(op, raw, span) = &**place && op == "*"
                    && let Some(Value::Pointer(address)) = evaluate(program, raw, bindings, depth + 1)?
                    && address.shared && layout(program, address.pointee).is_some_and(|(size, _)| size > 0)
                {
                    return Err(InvalidAccess(span.at, "writing to immutable memory through a shared reference".into()));
                }
                evaluate(program, place, bindings, depth + 1)?;
            }
            return Ok(None);
        }
        Expr::Tuple(values) if values.is_empty() => Value::Stored(Ty::Unit),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn integer(program: &Program, e: &Expr, bindings: &[(&str, Value)]) -> Option<i128> {
    match e {
        Expr::Lit(..) => {}
        Expr::Paren(x) => return integer(program, x, bindings),
        Expr::Binary(op, lhs, rhs, _) if matches!(op.as_str(), "-" | "+" | "*") => {
            let a = integer(program, lhs, bindings)?;
            let b = integer(program, rhs, bindings)?;
            return match op.as_str() { "-" => a.checked_sub(b), "+" => a.checked_add(b), _ => a.checked_mul(b) };
        }
        Expr::Unary(op, operand, _) if op == "-" => return integer(program, operand, bindings)?.checked_neg(),
        Expr::Path(None, p) if matches!(p.segs.as_slice(), [ty, name] if ty.name == "usize" && name.name == "MAX") => {
            return Some((1i128 << (program.size_align(Ty::Usize).0 * 8)) - 1);
        }
        Expr::Path(None, path) if path.segs.first().is_some_and(|first| !bindings.iter().any(|(name, _)| *name == first.name)) => {}
        _ => return None,
    }
    program.eval_const(e, 0).ok()
}

fn layout(program: &Program, ty: Ty) -> Option<(i128, u32)> {
    if program.has_param(ty) || program.maybe_unsized(ty) { return None; }
    if let Ty::Array(element, count) = ty {
        if count >= CONST_LEN_BASE { return None; }
        let (size, align) = layout(program, *element)?;
        return Some((size.checked_mul(i128::from(count))?, align));
    }
    let (size, align) = program.size_align(ty);
    Some((i128::from(size), align))
}

fn address_of(program: &Program, allocation: Ty, pointee: Ty) -> Option<Address> {
    let (bytes, align) = layout(program, allocation)?;
    i64::try_from(bytes).ok().map(|_| Address { allocation: None, bytes, align, offset: 0, pointee, shared: false, byte: None })
}

fn check_access(program: &Program, address: Address, position: Pos, aligned: bool) -> Result<(), InvalidAccess> {
    let Some((size, required)) = layout(program, address.pointee) else { return Ok(()) };
    if size == 0 { return Ok(()); }
    if address.offset < 0 {
        return Err(InvalidAccess(position, "pointer is before the start of the allocation".into()));
    }
    if address.offset >= address.bytes {
        return Err(InvalidAccess(position, "pointer is at or beyond the end of the allocation".into()));
    }
    if size > address.bytes - address.offset {
        return Err(InvalidAccess(position, format!("pointer is only {} bytes from the end of the allocation", address.bytes - address.offset)));
    }
    if address.pointee == Ty::Bool && address.offset == 0 && address.byte.is_some_and(|b| b > 1) {
        return Err(InvalidAccess(position, "interpreting an invalid 8-bit value as a bool".into()));
    }
    let guaranteed = (1u128 << address.offset.trailing_zeros().min(32)).min(u128::from(address.align));
    if aligned && u128::from(required) > guaranteed {
        return Err(InvalidAccess(position, format!("accessing memory based on a pointer with alignment {guaranteed}, but alignment {required} is required")));
    }
    Ok(())
}
