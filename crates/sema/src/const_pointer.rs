use crate::parse::{Block, Expr, GArg, Pat, Pos, Stmt, Ty as ParsedTy};
use crate::program::Program;
use crate::types::{CONST_LEN_BASE, Ty, intern};

#[derive(Clone, Copy)]
struct Address {
    bytes: i128,
    align: u32,
    offset: i128,
    pointee: Ty,
    shared: bool,
}

#[derive(Clone, Copy)]
enum Value {
    Stored(Ty),
    Borrowed(Ty, bool),
    Pointer(Address),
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

/// Check raw pointer operations whose allocation and access type are known from the initializer.
pub fn invalid_access(program: &Program, expression: &Expr) -> Option<String> {
    if let Some((pos, message)) = illegal_operation(program, expression) {
        return Some(format!("{}:{}: {message}", pos.line, pos.col + 1));
    }
    let InvalidAccess(pos, message) = evaluate(program, expression, &mut Vec::new(), 0).err()?;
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
                    let Some(value) = evaluate(program, value, bindings, depth + 1)? else { return Ok(None) };
                    bindings.push((name, value));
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
            Value::Stored(constant.ty)
        }
        Expr::Array(elements) => {
            let mut element_type = None;
            for element in elements {
                let Some(Value::Stored(ty)) = evaluate(program, element, bindings, depth + 1)? else { return Ok(None) };
                if element_type.replace(ty).is_some_and(|previous| previous != ty) { return Ok(None); }
            }
            let Some(element_type) = element_type else { return Ok(None) };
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
                Some(Value::Unspecified) => return Ok(Some(Value::Unspecified)),
                _ => return Ok(None),
            };
            Value::Borrowed(ty, !mutable)
        }
        Expr::Cast(value, ty) => {
            let Some(Ty::Ptr(_, pointee)) = resolve(ty) else { return Ok(None) };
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
                Value::Pointer(address) => address,
                _ => return Ok(None),
            };
            match (name.as_str(), types.as_slice(), args.as_slice()) {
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
            let Some(Value::Pointer(address)) = evaluate(program, operand, bindings, depth + 1)? else { return Ok(None) };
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
        Expr::Unary(op, operand, _) if op == "-" => return integer(program, operand, bindings)?.checked_neg(),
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
    i64::try_from(bytes).ok().map(|_| Address { bytes, align, offset: 0, pointee, shared: false })
}

fn check_access(program: &Program, address: Address, position: Pos, aligned: bool) -> Result<(), InvalidAccess> {
    let Some((size, required)) = layout(program, address.pointee) else { return Ok(()) };
    if size == 0 { return Ok(()); }
    if address.offset >= address.bytes {
        return Err(InvalidAccess(position, "pointer is at or beyond the end of the allocation".into()));
    }
    if size > address.bytes - address.offset {
        return Err(InvalidAccess(position, format!("pointer is only {} bytes from the end of the allocation", address.bytes - address.offset)));
    }
    let guaranteed = (1u128 << address.offset.trailing_zeros().min(32)).min(u128::from(address.align));
    if aligned && u128::from(required) > guaranteed {
        return Err(InvalidAccess(position, format!("accessing memory based on a pointer with alignment {guaranteed}, but alignment {required} is required")));
    }
    Ok(())
}
