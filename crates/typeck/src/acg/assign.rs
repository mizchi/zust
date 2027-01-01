//! The order of `place = value` and `place op= value`.
//!
//! rustc evaluates the value first and then the place: the calls, `*` and indexes on the way to it, an index's bounds
//! check. (`op=` too where both sides are numbers. An overloaded one is a call, `add_assign(&mut place, value)`: its
//! place comes first.) `*c.borrow_mut() = c.borrow().len()` depends on it, and so does the same with a Mutex, which would
//! wait for itself.
//!
//! The place is lowered first where that cannot be told apart: a variable or a field of one, and any place whose value
//! is only read (a literal, a variable), unless getting to the place may write to that. A literal then takes the place's
//! type, and the code made for nearly all assignments is the same.

use super::*;
use crate::parse::Expr;
use crate::types::Ty;
use crate::acg::clif::types;

/// How a place is reached
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    /// A variable, or a field in it
    Own,
    /// Through references, pointers and boxes
    Pointers,
    /// Through an index too, which may be out of bounds
    Index,
    /// Through a Deref or an Index that is no slice's or Vec's
    Overloaded,
    /// Through a call, a macro or a block
    Runs,
}

/// A value that does nothing but read
pub(super) fn only_read(e: &Expr) -> bool {
    match e {
        Expr::Lit(..) | Expr::Path(..) | Expr::Closure(..) => true,
        Expr::Paren(x) | Expr::Ref(_, x) | Expr::Field(x, ..) | Expr::Cast(x, _) => only_read(x),
        Expr::Unary(op, x, _) => op == "-" && matches!(**x, Expr::Lit(..)),
        _ => false,
    }
}

impl Cx<'_> {
    /// Whether the value of an assignment must be there before its place is: it could tell the difference
    pub(crate) fn value_goes_first(&self, left: &Expr, right: &Expr) -> bool {
        let (left, right) = (strip_paren(left), strip_paren(right));
        if matches!(left, Expr::Path(..)) || !is_place_expr(left) || matches!(right, Expr::Lit(..)) {
            return false;
        }
        match self.way(left).0 {
            Way::Runs => true,
            // (`w[0] = w.n`: w's IndexMut may write w.n)
            Way::Overloaded => !only_read(right) || borrowck::root_local(left).is_none_or(|n| borrowck::mentions(right, n)),
            Way::Index => !only_read(right),
            // (`*p = { p = &mut b; 7 }`, `b.n = { b = Box::new(..); 7 }`)
            Way::Pointers => !only_read(right) && self.written_by(left, &mut [right].into_iter()),
            Way::Own => false,
        }
    }

    /// How the place e is reached, and its type where only variables' and fields' types tell it
    fn way(&self, e: &Expr) -> (Way, Option<Ty>) {
        let over = |w: Way| (w.max(Way::Overloaded), None);
        // (what a base's type is, references and boxes stripped)
        let behind = |w: Way, t: Ty| match t {
            Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_) => {
                let mut t = t;
                while let Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) = t {
                    t = *i;
                }
                (w.max(Way::Pointers), t)
            }
            t => (w, t),
        };
        match e {
            Expr::Paren(x) => self.way(x),
            Expr::Path(None, p) => (Way::Own, ident_of(p).and_then(|n| self.lookup(n)).map(|l| l.1)),
            Expr::Path(..) => (Way::Own, None),
            Expr::Field(x, name, _) => {
                let (w, t) = self.way(x);
                match t.map(|t| behind(w, t)) {
                    Some((w, Ty::Struct(sid))) if let Some((f, _)) = self.prog.field(sid, name) => (w, Some(f)),
                    _ => over(w),
                }
            }
            Expr::Unary(op, x, _) if op == "*" => match self.way(x) {
                (w, Some(Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i))) => (w.max(Way::Pointers), Some(*i)),
                (w, _) => over(w),
            },
            Expr::Index(b, i, _) => {
                let (w, t) = self.way(b);
                let w = w.max(if only_read(i) { Way::Index } else { Way::Runs });
                match t.map(|t| behind(w, t).1) {
                    Some(Ty::Array(t, _) | Ty::Slice(t)) => (w, Some(*t)),
                    Some(Ty::Struct(sid)) if self.vec_fields(sid).is_some() => (w, self.prog.structs[sid as usize].args.first().copied()),
                    _ => over(w),
                }
            }
            _ => (Way::Runs, None),
        }
    }

    /// Whether a bound of the fn's type parameter says which type its associated type is (`T::N` with `T: Num<N = u8>`)
    #[cold]
    pub(crate) fn bound_names_type(&self, a: &crate::types::AssocTy) -> bool {
        let gens = &self.prog.sigs[self.root as usize].generics;
        let (Ty::Param(i), Some(name)) = (a.base, a.name.rsplit([':', '#']).next()) else { return false };
        gens.get(i as usize).is_some_and(|(_, bounds)| {
            bounds.iter().flat_map(|b| crate::ast_summary::assoc_bindings(b)).any(|(n, t)| {
                n == name && match &t {
                    crate::types::TySyn::Prim(_) => true,
                    crate::types::TySyn::Named(t) => !gens.iter().any(|g| g.0 == *t),
                    _ => false,
                }
            })
        })
    }

    /// `left = right` with the value first (value_goes_first). t: the place's type
    pub(crate) fn assign_value_first(&mut self, left: &Expr, right: &Expr, t: Ty) -> R<V> {
        self.bk_frame();
        let r = self.expr_with_fixed_type(right, t);
        if let (true, Ty::Ref(..)) = (r.is_ok(), t) {
            self.bk_reborrow_let(right, t);
        }
        let srcs = self.bk_frame_end();
        let (v, rt) = r?;
        if rt == Ty::Never {
            return Ok((None, Ty::Never));
        }
        let way = self.way(left).0;
        // (an aggregate read out of a place is that place's address: `f(&mut x).c = x.c`)
        let v = match v {
            Some(a) if way >= Way::Overloaded && t.is_agg() => Some(self.own_place(a, t)),
            v => v,
        };
        // (the place may not be reached: `f()?.a = value`, a panic on the way. The value is dropped then)
        let waits = self.temps.len();
        let flag = match v {
            Some(x) if way == Way::Runs || way >= Way::Index && self.cleanup_head.is_some() => self.own_temp(x, t),
            _ => None,
        };
        self.bk.place_depth += 1;
        let pm = std::mem::replace(&mut self.bk.place_mut, true);
        let p = self.place(left);
        self.bk.place_mut = pm;
        self.bk.place_depth -= 1;
        let p = p?;
        let t = p.ty();
        let srcs = if self.bk_on() && !self.bk_ty(t).1 { vec![] } else { srcs };
        self.bk_assign(left, &srcs);
        self.rg_assign(left, right);
        let rt = match (rt, t) {
            (Ty::Ptr(true, a), Ty::Ptr(false, b)) if a == b => t,
            _ => rt,
        };
        self.same(SP, rt, t)?;
        if let Some(flag) = flag {
            self.clear_flag(flag);
            self.temps.remove(waits);
        }
        let refill = if self.needs_drop(t) { self.drop_before_assign(left, p, v) } else { None };
        self.write(p, v);
        if let Some(f) = refill {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.ins().stack_store(one, f, 0);
        }
        Ok((None, Ty::Unit))
    }
}
