//! A value that waits while something else is evaluated.
//!
//! A struct, tuple, array or enum read out of a place is that place's address: the copy is left to whoever stores it.
//! The place may be written before that, by what is evaluated while the value waits:
//!
//! - `f(v, { v = new(); 1 })`, `(p, { p.x = 9; 1 })`: a later operand writes it. The callee, or the tuple, got the new
//!   value (and with a type that is dropped, both `v` and the callee freed it)
//! - `v = { v }.next();`: the block's value is a temporary of the statement, which is dropped at its end, after the
//!   assignment has put the new value where the old one was
//!
//! Such a value is copied to a place of its own as it is read. Which ones need it is read off the operands' syntax, so
//! that the rest (nearly all) cost nothing in the code made.

use super::*;
use crate::ast_closure::{binds_ref_mut, each_child_pub};
use crate::parse::{Block as PBlock, Expr, Stmt};
use crate::types::Ty;

/// The local a place is in (through fields, elements and `*`)
fn root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Path(None, p) => ident_of(p),
        Expr::Field(x, ..) | Expr::Index(x, ..) | Expr::Paren(x) => root(x),
        Expr::Unary(op, x, _) if op == "*" => root(x),
        _ => None,
    }
}

/// Something in e may write to a place not known by a name: a call, a macro or an assignment
fn has_effect(e: &Expr) -> bool {
    if matches!(e, Expr::Assign(..) | Expr::AssignOp(..) | Expr::Call(..) | Expr::MethodCall(..) | Expr::Macro(..)) {
        return true;
    }
    let mut found = false;
    each_child_pub(e, &mut |c| found = found || has_effect(c));
    found
}

/// Whether e may give the value of a place as it is: a block, `if` or `match` with a place (or a jump that may carry
/// one) in a tail
fn block_of_place(e: &Expr) -> bool {
    fn tail(b: &PBlock) -> bool {
        matches!(b.stmts.last(), Some(Stmt::Expr(x, false)) if place_or_block(x))
    }
    fn place_or_block(e: &Expr) -> bool {
        is_place_expr(e) || block_of_place(e)
    }
    match e {
        Expr::Paren(x) => block_of_place(x),
        Expr::Block(label, _, b) => label.is_some() || tail(b),
        Expr::Loop(..) => true,
        Expr::If(_, t, f) => tail(t) || f.as_deref().is_some_and(place_or_block),
        Expr::Match(_, arms) => arms.iter().any(|a| place_or_block(&a.body)),
        _ => false,
    }
}

fn is_plain(e: &Expr) -> bool {
    match e {
        Expr::Lit(..) | Expr::Path(..) | Expr::Closure(..) => true,
        Expr::Paren(x) | Expr::Ref(false, x) | Expr::Field(x, ..) | Expr::Cast(x, _) => is_plain(x),
        _ => false,
    }
}

impl Cx<'_> {
    /// Marks (self.held) the operands of e whose values must be copied as they are read. The caller truncates the list
    /// back after e
    pub(crate) fn hold_operands(&mut self, e: &Expr) {
        match e {
            Expr::Call(_, xs) | Expr::Tuple(xs) | Expr::Array(xs) => self.hold_list(xs.len(), &|i| &xs[i]),
            Expr::MethodCall(recv, _, _, xs, _) => {
                self.hold_block(recv);
                self.hold_list(xs.len(), &|i| &xs[i]);
            }
            Expr::Struct(_, fs, base) => {
                self.hold_list(fs.len() + base.is_some() as usize, &|i| fs.get(i).map(|f| &f.1).or(base.as_deref()).unwrap())
            }
            Expr::Binary(op, l, r, _) if op != "&&" && op != "||" => self.hold_list(2, &|i| if i == 0 { &**l } else { &**r }),
            Expr::Ref(_, x) | Expr::Match(x, _) | Expr::Let(_, x) => self.hold_block(x),
            _ => {}
        }
    }

    /// The same for a place e in a temporary: `{ v }.0`
    pub(crate) fn hold_base(&mut self, e: &Expr) {
        match e {
            Expr::Field(x, ..) | Expr::Index(x, ..) => self.hold_block(x),
            Expr::Unary(op, x, _) if op == "*" => self.hold_block(x),
            _ => {}
        }
    }

    /// A block's value used where it stands, as a temporary
    fn hold_block(&mut self, e: &Expr) {
        if block_of_place(e) {
            self.held.push(strip_paren(e) as *const Expr as usize);
        }
    }

    fn hold_list<'e>(&mut self, n: usize, at: &dyn Fn(usize) -> &'e Expr) {
        let Some(last) = (1..n).rev().find(|&i| !is_plain(at(i))) else { return };
        for i in 0..last {
            let x = strip_paren(at(i));
            let held = match x {
                // (made in a place of their own, or no aggregate)
                Expr::Lit(..) | Expr::Ref(..) | Expr::RawRef(..) | Expr::Closure(..) | Expr::Struct(..) | Expr::Tuple(_)
                | Expr::Array(_) | Expr::Repeat(..) | Expr::Cast(..) | Expr::Macro(..) => false,
                _ => self.written_by(x, &mut (i + 1..=last).map(at)),
            };
            if held {
                self.held.push(x as *const Expr as usize);
            }
        }
    }

    /// Whether evaluating one of later may write to where the value of e is
    pub(crate) fn written_by<'e>(&self, e: &Expr, mut later: &mut dyn Iterator<Item = &'e Expr>) -> bool {
        let e = strip_paren(e);
        let local = root(e).filter(|_| is_place_expr(e)).and_then(|n| Some((n, self.lookup(n)?.1)));
        match local {
            Some((n, t)) if !self.through_raw(e) => {
                let by_ref = matches!(t, Ty::Ref(..) | Ty::Ptr(..));
                (&mut later).any(|x| self.may_write(x, n, by_ref))
            }
            _ => (&mut later).any(has_effect),
        }
    }

    /// A place behind a raw pointer: other names may reach it
    fn through_raw(&self, e: &Expr) -> bool {
        match e {
            Expr::Unary(op, x, _) if op == "*" => matches!(self.peek(x), Some(Ty::Ptr(..))) || self.through_raw(x),
            Expr::Field(x, ..) | Expr::Index(x, ..) | Expr::Paren(x) => self.through_raw(x),
            _ => false,
        }
    }

    /// Whether e may write to the local n, or (by_ref) to what the reference n points to
    fn may_write(&self, e: &Expr, n: &str, by_ref: bool) -> bool {
        let of_n = |x: &Expr| root(x) == Some(n);
        match e {
            Expr::Path(None, p) if ident_of(p) == Some(n) => return by_ref,
            Expr::Assign(x, ..) | Expr::AssignOp(_, x, ..) | Expr::Ref(true, x) | Expr::RawRef(_, x) | Expr::MethodCall(x, ..) if of_n(x) => return true,
            Expr::Let(p, x) if of_n(x) && binds_ref_mut(p) => return true,
            Expr::Match(x, arms) if of_n(x) && arms.iter().any(|a| binds_ref_mut(&a.pat)) => return true,
            Expr::Macro(_, tokens, _) => return tokens.split(|c: char| !c.is_alphanumeric() && c != '_').any(|id| id == n),
            Expr::Block(_, _, b) | Expr::Loop(_, b) | Expr::While(_, _, b) | Expr::For(_, _, _, b) | Expr::If(_, b, _)
                if b.stmts.iter().any(|s| matches!(s, Stmt::Let(p, _, Some(x), ..) if of_n(x) && binds_ref_mut(p))) => return true,
            // (a field or `*n` read; a `&mut` in a field is passed on)
            Expr::Field(..) | Expr::Unary(..) if of_n(e) && is_place_expr(e) => {
                if !matches!(self.peek(e), Some(t) if !matches!(t, Ty::Ref(true, _) | Ty::Ptr(..))) {
                    return true;
                }
                let mut x = e;
                loop {
                    x = match x {
                        Expr::Field(y, ..) | Expr::Paren(y) | Expr::Unary(_, y, _) => y,
                        Expr::Index(_, i, _) if self.may_write(i, n, by_ref) => return true,
                        Expr::Index(y, ..) => y,
                        _ => return false,
                    }
                }
            }
            _ => {}
        }
        let mut found = false;
        each_child_pub(e, &mut |c| found = found || self.may_write(c, n, by_ref));
        found
    }

    /// The value v of e, in a place of its own when e is marked (hold_operands)
    pub(crate) fn settle_held(&mut self, e: &Expr, r: V) -> V {
        let at = e as *const Expr as usize;
        let Some(mark) = self.held.iter_mut().find(|h| **h == at) else { return r };
        *mark = 0;
        match r {
            (Some(v), t) if t.is_agg() && !t.is_unsized() => (Some(self.own_place(v, t)), t),
            r => r,
        }
    }

    /// v copied to a new place, unless it is in one nobody else has
    pub(crate) fn own_place(&mut self, v: Value, t: Ty) -> Value {
        if self.fresh.contains_key(&v.0) {
            return v;
        }
        let tmp = self.temp_fresh(t);
        self.copy(tmp, v, t);
        tmp
    }
}
