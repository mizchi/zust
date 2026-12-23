//! Bytewise access to pointer-valued locals during constant evaluation.
//! Keep the originating pointer and byte number together, so a copy can
//! reassemble a pointer. Only inspect the result when it is actually read.
use super::{InvalidAccess, Program, Ty, ParsedTy, Block, Expr, GArg, Stmt, Pat};
use crate::program::PPath;

#[derive(Clone, Copy, PartialEq)]
struct Origin<'a> {
    base: &'a str,
    offset: u64,
}

#[derive(Clone, Copy)]
struct Scalar<'a> {
    bytes: [Option<(Origin<'a>, usize)>; 8],
    wrapped: bool,
    start: usize,
    stride: Option<u32>,
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Pointer(Scalar<'a>),
    Address(usize, usize, bool), // binding, offset, cast to a byte pointer
    Variant(u32, usize),
    Payload(usize, usize), // binding and variant of the borrowed field
    Number(usize),
    Unit,
}

struct State<'a> {
    prog: &'a Program,
    width: usize,
    locals: Vec<(&'a str, Value<'a>)>,
    error: Option<InvalidAccess>,
}

pub(super) fn check(prog: &Program, e: &Expr) -> Option<InvalidAccess> {
    if !matches!(e, Expr::Block(..) | Expr::Const(..)) { return None; }
    let width = prog.size_align(Ty::Usize).0 as usize;
    if !matches!(width, 4 | 8) { return None; }
    let mut state = State { prog, width, locals: vec![], error: None };
    if let Some(Value::Pointer(s)) = state.eval(e, 0)
        && s.wrapped && state.mixed(s)
    {
        return Some(InvalidAccess(Default::default(), "partial pointer in final value".into()));
    }
    state.error
}

impl<'a> State<'a> {
    fn mixed(&self, s: Scalar) -> bool {
        let bytes = &s.bytes[..self.width];
        let Some((origin, _)) = bytes.iter().flatten().next() else { return false };
        bytes.iter().enumerate().any(|(i, byte)| *byte != Some((*origin, i)))
    }

    fn block(&mut self, body: &'a Block, depth: u8) -> Option<Value<'a>> {
        let start = self.locals.len();
        let mut result = Value::Unit;
        for st in &body.stmts {
            result = match st {
                Stmt::Let(Pat::Ident(false, _, name, None), _, Some(e), None, _) => {
                    let v = self.eval(e, depth)?;
                    self.locals.push((name, v));
                    Value::Unit
                }
                Stmt::Expr(e, semi) => {
                    let v = self.eval(e, depth)?;
                    if *semi { Value::Unit } else { v }
                }
                Stmt::Item(_) => Value::Unit,
                _ => return None,
            };
        }
        self.locals.truncate(start);
        Some(result)
    }

    fn number(&mut self, e: &'a Expr, depth: u8) -> Option<usize> {
        let Value::Number(n) = self.eval(e, depth)? else { return None };
        Some(n)
    }

    fn byte(ty: &ParsedTy) -> bool {
        matches!(ty, ParsedTy::Path(None, p) if matches!(p.segs.as_slice(), [t] if t.name == "u8"))
    }

    fn eval(&mut self, e: &'a Expr, depth: u8) -> Option<Value<'a>> {
        use Value::*;
        if depth >= 32 { return None; }
        let d = depth + 1;
        Some(match e {
            Expr::Block(None, _, b) | Expr::Const(b) => self.block(b, d)?,
            Expr::Paren(x) => self.eval(x, d)?,
            Expr::Path(None, p) if p.segs.len() == 1
                && let Some((_, value)) = self.locals.iter().rev().find(|(n, _)| *n == p.segs[0].name) => {
                if let Pointer(s) = value && !s.wrapped && self.mixed(*s) {
                    self.error = Some(InvalidAccess(p.pos, "unable to read parts of a pointer".into()));
                    return None;
                }
                *value
            }
            Expr::Path(None, p) if let Some((id, variant)) = self.prog.variant_by_p(&PPath::of(p), None) => Variant(id, variant),
            Expr::Lit(..) | Expr::Path(None, _) => Number(usize::try_from(super::integer(self.prog, e, &[])?).ok()?),
            Expr::Binary(op, x, y, _) => {
                let x = self.number(x, d)?;
                let y = self.number(y, d)?;
                Number(match op.as_str() { "/" => x.checked_div(y)?, "*" => x.checked_mul(y)?, _ => return None })
            }
            Expr::Ref(_, x) | Expr::RawRef(_, x) => {
                let mut stride = None;
                let base = match &**x {
                    Expr::Lit(s, _) if s.parse::<i128>().is_ok() => s.as_str(),
                    Expr::Path(None, p) if p.segs.len() == 1 => {
                        let name = p.segs[0].name.as_str();
                        if let Some(i) = self.locals.iter().rposition(|(n, _)| *n == name) {
                            return Some(Address(i, 0, false));
                        }
                        let def = &self.prog.consts[*self.prog.const_index.get(name)? as usize];
                        if def.stat.is_none() { return None; }
                        stride = super::layout(self.prog, def.ty).and_then(|(n, _)| n.try_into().ok());
                        name
                    }
                    _ => return None,
                };
                let bytes = std::array::from_fn(|i| Some((Origin { base, offset: 0 }, i)));
                Pointer(Scalar { bytes, start: 0, wrapped: false, stride })
            }
            Expr::Cast(x, ty) if let ParsedTy::Ptr(_, inner) = &**ty => {
                match self.eval(x, d)? {
                    Address(i, a, _) if Self::byte(inner) => Address(i, a, true),
                    v @ Address(..) if matches!(&**inner, ParsedTy::Infer) => v,
                    Pointer(s) => {
                        let stride = self.prog.resolve(&crate::ast_types::tysyn(inner, None).ok()?).ok()
                            .and_then(|ty| super::layout(self.prog, ty)).and_then(|(n, _)| n.try_into().ok());
                        Pointer(Scalar { stride, ..s })
                    }
                    _ => return None,
                }
            }
            Expr::Call(f, args) if let Expr::Path(None, p) = &**f
                && let Some((id, variant)) = self.prog.variant_by_p(&PPath::of(p), None)
                && self.prog.structs[id as usize].generics.is_empty()
                && args.iter().all(|x| matches!(x, Expr::Lit(..))) => Variant(id, variant),
            Expr::Call(f, args) if let Expr::Path(None, p) = &**f => {
                let seg = p.segs.last()?;
                match (seg.name.as_str(), args.as_slice()) {
                    ("size_of", []) if matches!(seg.args.as_slice(), [GArg::Ty(ParsedTy::Ptr(..) | ParsedTy::Ref(..))]) => Number(self.width),
                    ("Some", [arg]) if !self.prog.index.contains_key("Some") && !self.prog.struct_index.contains_key("Some") && matches!(arg, Expr::Cast(_, t) if matches!(&**t, ParsedTy::Ptr(..))) => {
                        let Pointer(s) = self.eval(arg, d)? else { return None };
                        Pointer(Scalar { start: self.width, ..s })
                    }
                    ("new", [arg]) if matches!(p.segs.as_slice(), [.., t, _] if t.name == "MaybeUninit") => {
                        let Pointer(s) = self.eval(arg, d)? else { return None };
                        Pointer(Scalar { wrapped: true, ..s })
                    }
                    ("copy_nonoverlapping" | "copy", [src, dst, n]) if matches!(p.segs.as_slice(), [root, module, _] if matches!(root.name.as_str(), "std" | "core") && module.name == "ptr") => {
                        let Address(from, a, true) = self.eval(src, d)? else { return None };
                        let Address(to, b, true) = self.eval(dst, d)? else { return None };
                        let n = self.number(n, d)?;
                        let Pointer(x) = self.locals[from].1 else { return None };
                        let Pointer(y) = &mut self.locals[to].1 else { return None };
                        let a = a.checked_sub(x.start)?;
                        let b = b.checked_sub(y.start)?;
                        y.bytes[..self.width].get_mut(b..b.checked_add(n)?)?.copy_from_slice(x.bytes[..self.width].get(a..a.checked_add(n)?)?);
                        Unit
                    }
                    _ => return None,
                }
            }
            Expr::MethodCall(receiver, name, types, args, span) => {
                match (self.eval(receiver, d)?, name.as_str(), args.as_slice()) {
                    (Address(i, a, _), "cast", []) if matches!(types.as_slice(), [GArg::Ty(t)] if Self::byte(t)) => Address(i, a, true),
                    (Address(i, a, true), "add" | "byte_add", [n]) => Address(i, a.checked_add(self.number(n, d)?)?, true),
                    (Pointer(mut s), "wrapping_add", [n]) => {
                        let offset = (self.number(n, d)? as u64).wrapping_mul(u64::from(s.stride?));
                        let mask = u64::MAX >> (64 - self.width * 8);
                        for (origin, _) in s.bytes.iter_mut().flatten() { origin.offset = origin.offset.wrapping_add(offset) & mask; }
                        Pointer(s)
                    }
                    (Address(i, a, true), "read" | "read_unaligned", []) => {
                        let Pointer(s) = self.locals[i].1 else { return None };
                        s.bytes[..self.width].get(a.checked_sub(s.start)?)?.as_ref()?;
                        self.error = Some(InvalidAccess(span.at, "unable to turn pointer into integer".into()));
                        return None;
                    }
                    _ => return None,
                }
            }
            // Remember where a raw pointer obtained from a pattern points.
            // An assignment of a fieldless variant leaves the payload uninitialized.
            Expr::If(cond, yes, _) if let Expr::Let(pat, place) = &**cond
                && let Pat::TupleStruct(path, fields) = &**pat
                && let [Pat::Ident(false, _, var, None)] = fields.as_slice()
                && let Expr::Ref(true, _) = &**place
                && let Address(i, 0, _) = self.eval(place, d)?
                && let Variant(id, v) = self.locals[i].1
                && self.prog.variant_by_p(&PPath::of(path), None)? == (id, v)
                && let [Stmt::Expr(Expr::Cast(x, t), false)] = yes.stmts.as_slice()
                && let ParsedTy::Ptr(_, inner) = &**t
                && matches!(&**x, Expr::Path(None, p) if matches!(p.segs.as_slice(), [s] if s.name == *var)) => {
                let def = &self.prog.structs[id as usize];
                let [(_, field, offset)] = def.variants[v].fields.as_slice() else { return None };
                let target = self.prog.resolve(&crate::ast_types::tysyn(inner, None).ok()?).ok()?;
                if def.niche.is_some() || target != *field || self.prog.size_align(target).0 == 0
                    || *offset < self.prog.size_align(def.tag).0 { return None; }
                Payload(i, v)
            }
            Expr::Assign(place, value, _) if let Expr::Path(None, path) = &**place && path.segs.len() == 1 => {
                let i = self.locals.iter().rposition(|(n, _)| *n == path.segs[0].name)?;
                let Variant(id, _) = self.locals[i].1 else { return None };
                let Variant(other, v) = self.eval(value, d)? else { return None };
                if id != other { return None; }
                self.locals[i].1 = Variant(id, v);
                Unit
            }
            Expr::Assign(place, value, _) if let Expr::Unary(op, ptr, _) = &**place && op == "*" => {
                let Address(i, a, true) = self.eval(ptr, d)? else { return None };
                u8::try_from(self.number(value, d)?).ok()?;
                let Pointer(s) = &mut self.locals[i].1 else { return None };
                *s.bytes[..self.width].get_mut(a.checked_sub(s.start)?)? = None;
                Unit
            }
            Expr::Unary(op, x, at) if op == "*" => {
                if let Payload(i, v) = self.eval(x, d)?
                    && let Variant(id, current) = self.locals[i].1
                    && current != v && self.prog.structs[id as usize].variants[current].fields.is_empty()
                {
                    self.error = Some(InvalidAccess(at.at, "accessing uninitialized enum payload".into()));
                }
                return None;
            }
            _ => return None,
        })
    }
}
