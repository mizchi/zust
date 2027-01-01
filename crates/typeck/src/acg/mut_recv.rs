//! A receiver borrowed mutably through a program's `DerefMut`.
//!
//! `d.count.add_assign(n)`, `d.items.sort()` and `for x in &mut d.items` of a `d: Dirty<S>` borrow a place in what d
//! derefs to: rustc takes `deref_mut` for it, which marks d as changed. The receiver is lowered as a place that is only
//! read where the method is not yet chosen, or is one of the builtin methods; the call names it here before.

use super::*;
use crate::parse::Expr;
use crate::types::Ty;

impl Cx<'_> {
    /// The receiver of `recv.method(..)` (its address, `Cx::mut_recv`) where the call borrows it mutably, and it is
    /// reached through a type of the program's with a `DerefMut`. 0 for the others
    pub(crate) fn mut_recv_of(&self, recv: &Expr, method: &str) -> usize {
        if self.prog.deref_mut_of.is_empty() || !is_place_expr(recv) || !self.through_deref_mut(recv) {
            return 0;
        }
        let Some(mut t) = self.peek(recv).or_else(|| self.peek_element(recv)) else { return 0 };
        loop {
            if !matches!(t, Ty::Ref(..)) && self.takes_mut_self(t, method) {
                return strip_paren(recv) as *const Expr as usize;
            }
            t = match t {
                Ty::Ref(true, i) | Ty::Box(i) => *i,
                _ => return 0,
            };
        }
    }

    /// The callee of `(d.hook)(x)` (its address) where the call borrows it mutably, as an `FnMut`, and it is reached
    /// through a type of the program's with a `DerefMut`. 0 for the others. count: how many arguments it is given
    pub(crate) fn mut_callee_of(&self, callee: &Expr, count: usize) -> usize {
        if self.prog.deref_mut_of.is_empty() || !self.through_deref_mut(callee) {
            return 0;
        }
        let is_fn_mut = |bound: &str| bound.starts_with("FnMut");
        // (in a generic fn, the bound of the type parameter it is given for decides, whatever the closure's own kind)
        let mut declared = self.gen_ty(callee, 0);
        while let Some(Ty::Ref(true, i) | Ty::Box(i)) = declared {
            declared = Some(*i);
        }
        if let Some(Ty::Param(i)) = declared {
            let bounds = self.prog.sigs[self.root as usize].generics.get(i as usize);
            let by_mut = bounds.and_then(|(_, bounds)| self.callable_bound(bounds, count)).is_some_and(|(kind, _)| kind == "FnMut");
            return if by_mut { strip_paren(callee) as *const Expr as usize } else { 0 };
        }
        let mut t = self.peek(callee);
        let by_mut = loop {
            t = match t {
                Some(Ty::Ref(true, i) | Ty::Box(i)) => Some(*i),
                Some(Ty::Dyn(object)) => break is_fn_mut(object) || self.dyn_callable_super(object).is_some_and(|bound| is_fn_mut(&bound)),
                Some(closure @ Ty::Struct(_)) => break self.bk.fnmut.contains(&closure),
                _ => break false,
            };
        };
        if by_mut { strip_paren(callee) as *const Expr as usize } else { 0 }
    }

    /// The `Fn` trait that a value of a type parameter with these bounds is called by, with the bound's text: an `Fn`
    /// before an `FnMut`, that before an `FnOnce` (`F: FnMut() + Fn()`), of those that take `count` arguments where
    /// one does (`f(1)` with `F: FnMut(u8) + Fn()`). One may be a supertrait of a trait of the program's (`C: Callback`
    /// of `trait Callback: Fn(u8) -> u8 {}`)
    pub(crate) fn callable_bound(&self, bounds: &[String], count: usize) -> Option<(String, String)> {
        let parsed = |text: &str| crate::ast_summary::parse_fn_bound(text).map(|(kind, params, _)| (kind, params.len(), text.to_string()));
        bounds.iter().filter_map(|b| parsed(b).or_else(|| self.prog.callable_super_text(b).and_then(|b| parsed(&b))))
            .min_by_key(|(kind, params, _)| (*params != count, match kind.as_str() {
                "Fn" => 0,
                "FnMut" => 1,
                _ => 2,
            }))
            .map(|(kind, _, text)| (kind, text))
    }

    /// The type of `x[i]` and `x[a..b]` where x derefs to a Vec, an array or a slice, and of `*x`, in an expression the
    /// lowering made (which `peek` leaves untold)
    fn peek_element(&self, e: &Expr) -> Option<Ty> {
        let (base, index) = match strip_paren(e) {
            Expr::Index(base, index, _) => (base, index),
            Expr::Unary(op, x, _) if op == "*" => {
                return match self.peek(x).or_else(|| self.peek_element(x))? {
                    Ty::Ref(_, i) => Some(*i),
                    t => self.deref_once(t),
                };
            }
            _ => return None,
        };
        let mut t = self.peek(base).or_else(|| self.peek_element(base))?;
        for _ in 0..8 {
            t = match t {
                Ty::Ref(_, i) | Ty::Box(i) => *i,
                Ty::Struct(sid) if self.std_struct_name(sid) == "Vec" => intern_slice(*self.prog.structs[sid as usize].args.first()?),
                Ty::Struct(sid) => self.deref_target(sid)?,
                Ty::Slice(i) | Ty::Array(i, _) => {
                    let whole = matches!(&**index, Expr::Range(..)) || matches!(self.peek(index), Some(Ty::Struct(_)));
                    return Some(if whole { intern_slice(*i) } else { *i });
                }
                _ => return None,
            };
        }
        None
    }

    /// Whether a place is reached through a type of the program's that has a `DerefMut`
    pub(crate) fn through_deref_mut(&self, e: &Expr) -> bool {
        let base = match e {
            Expr::Paren(x) => return self.through_deref_mut(x),
            Expr::Field(x, ..) | Expr::Index(x, ..) => x,
            Expr::Unary(op, x, _) if op == "*" => x,
            _ => return false,
        };
        if !is_place_expr(base) && !matches!(strip_paren(base), Expr::Call(..) | Expr::MethodCall(..)) {
            return false;
        }
        // (the types on the way from the base to what has the field or the elements)
        let mut t = self.peek(base).map(|t| self.strip_refs(t));
        for _ in 0..8 {
            let Some(Ty::Struct(sid)) = t.map(|t| if let Ty::Box(i) = t { self.strip_refs(*i) } else { t }) else { break };
            if matches!(e, Expr::Field(_, name, _) if self.prog.field(sid, name).is_some()) {
                break;
            }
            if self.prog.deref_mut_of.contains(&self.prog.base_of(sid)) {
                return true;
            }
            if !self.prog.has_deref(sid) {
                break;
            }
            t = self.deref_target(sid).map(|t| self.strip_refs(t));
        }
        self.through_deref_mut(base)
    }

    /// Whether e is the receiver a call borrows mutably (mut_recv_of)
    pub(crate) fn is_mut_recv(&self, e: &Expr) -> bool {
        self.mut_recv != 0 && self.mut_recv == strip_paren(e) as *const Expr as usize
    }
}

/// `[t]`
fn intern_slice(t: Ty) -> Ty {
    Ty::Slice(intern(t))
}
