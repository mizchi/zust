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

/// The trait of a bound as written, without its arguments and binder
fn trait_head(bound: &str) -> &str {
    let b = match bound.strip_prefix("for<").or_else(|| bound.strip_prefix("for <")) {
        Some(rest) => rest.split_once('>').map_or(rest, |x| x.1),
        None => bound,
    };
    b.split('<').next().unwrap_or(b).trim().trim_start_matches('?').trim()
}

/// trait_head's last name
fn trait_tail(bound: &str) -> &str {
    let head = trait_head(bound);
    head.rsplit("::").next().unwrap_or(head).trim()
}

/// A bound as a trait writes it, of a type with the bound `of`: with the arguments that gives the trait's parameters,
/// and the type's name for `Self` (None: one of them is not known)
fn with_args(written: &str, params: &[String], of: &str, own: Option<&str>) -> Option<String> {
    let inner = of.split_once('<').map(|x| x.1.trim_end()).map(|x| x.strip_suffix('>').unwrap_or(x)).unwrap_or("");
    let args: Vec<&str> = crate::program::written_type_args(inner).into_iter()
        .filter(|a| !a.trim_start().starts_with('\'') && !a.split_once('=').is_some_and(|(n, _)| !n.contains(['<', '(']))).collect();
    let words: Option<Vec<&str>> = written.split(' ').map(|w| match params.iter().position(|p| p == w) {
        Some(i) => args.get(i).copied(),
        None if w == "Self" => own,
        None => Some(w),
    }).collect();
    Some(words?.join(" "))
}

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

    /// Whether `place op= value` is a call of the operator's method in the generic fn, whatever the instance's types (t:
    /// the place's): its type there is a type parameter, or an associated type that the bounds do not say
    #[cold]
    pub(crate) fn opaque_place(&self, place: &Expr, op: &str, t: Ty) -> bool {
        match self.declared_place(place, 0).filter(|t| !matches!(t, Ty::Param(crate::program::HOLE))) {
            Some(Ty::Assoc(a)) => !self.bound_names_type(a),
            Some(t) => matches!(t, Ty::Param(_)),
            // (not known: one of them whose type here is t, and for which the bounds give the operator)
            None => {
                let tr = match op {
                    "+" => "AddAssign",
                    "-" => "SubAssign",
                    "*" => "MulAssign",
                    "/" => "DivAssign",
                    "%" => "RemAssign",
                    "^" => "BitXorAssign",
                    "&" => "BitAndAssign",
                    "|" => "BitOrAssign",
                    "<<" => "ShlAssign",
                    _ => "ShrAssign",
                };
                self.env.params.iter().enumerate().any(|(i, &(_, pt))| self.opaque_as(Ty::Param(i as u8), pt, tr, t, 0))
            }
        }
    }

    /// Whether t is what the instance has for p (pt), a type parameter or an associated type of one that the bounds do
    /// not say, or for such an associated type of it, and p's bounds have the trait tr
    fn opaque_as(&self, p: Ty, pt: Ty, tr: &str, t: Ty, depth: u32) -> bool {
        let bounds = self.bounds_of(p, 0);
        if pt == t && bounds.iter().any(|b| trait_tail(b) == tr) && !matches!(p, Ty::Assoc(a) if self.bound_names_type(a)) {
            return true;
        }
        if depth > 2 {
            return false;
        }
        let of = |tr: &str| bounds.iter().any(|b| tr == trait_head(b) || tr == trait_tail(b));
        let mut names: Vec<&String> = self.prog.assoc_bounds.keys().filter(|(tr, _)| of(tr)).map(|(_, name)| name).collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().any(|name| {
            let member = Ty::Assoc(crate::types::intern_assoc(crate::types::AssocTy { base: p, name: name.clone() }));
            self.prog.assoc_of(pt, name).is_some_and(|value| self.opaque_as(member, value, tr, t, depth + 1))
        })
    }

    /// The type of a place as the generic fn has it (gen_ty), also of a field of what a method gives, and of what that
    /// dereferences to
    fn declared_place(&self, e: &Expr, depth: u32) -> Option<Ty> {
        if depth > 32 {
            return None;
        }
        let e = strip_paren(e);
        // (gen_ty of a `&mut x` it does not know is the instance's)
        if !matches!(e, Expr::Ref(..)) && let Some(t) = self.gen_ty(e, 0) {
            return Some(t);
        }
        let prog = self.prog;
        let of = |e: &Expr| self.declared_place(e, depth + 1);
        // (the steps to what a value derefs to, itself first)
        let steps = |t: Ty| std::iter::successors(Some(t), |&t| prog.probe_step(t)).take(16);
        match e {
            // (a parameter of a fn whose body needs no gen_params)
            Expr::Path(None, p) => {
                let n = ident_of(p)?;
                let f = self.generic_body.filter(|_| self.inline_depth == 0)?;
                let bound = |s: &Vec<(String, Loc, Ty)>| s.iter().rev().find(|b| b.0 == n).map(|b| b.1);
                let at = self.scopes.iter().rev().find_map(bound)?;
                if self.scopes[0].iter().find(|b| b.0 == n).map(|b| b.1) != Some(at) {
                    return None;
                }
                let recv = f.sig.recv.is_some() as usize;
                let i = if n == "self" { 0 } else { recv + f.sig.params.iter().position(|(p, _)| matches!(p, crate::parse::Pat::Ident(_, _, x, None) if x == n))? };
                prog.sigs[self.root as usize].params.get(i).copied()
            }
            Expr::Unary(op, x, _) if op == "*" => prog.probe_step(of(x)?),
            Expr::Ref(m, x) => Some(Ty::Ref(*m, intern(of(x)?))),
            Expr::Block(None, false, b) => match b.stmts.last()? {
                Stmt::Expr(tail, false) => of(tail),
                _ => None,
            },
            Expr::Field(x, f, _) => steps(of(x)?).find_map(|t| match t {
                Ty::Struct(sid) => self.declared_field_of(sid, f),
                _ => None,
            }),
            Expr::Index(x, k, _) if !matches!(&**k, Expr::Range(..)) => steps(of(x)?).find_map(|t| match t {
                Ty::Slice(t) | Ty::Array(t, _) => Some(*t),
                Ty::Struct(sid) => prog.std_collection_output(sid),
                _ => None,
            }),
            Expr::MethodCall(x, m, _, args, _) => steps(of(x)?).find_map(|t| {
                let Ty::Struct(sid) = t else { return None };
                let sig = &prog.sigs[prog.method(sid, m)? as usize];
                let mut sol = vec![None; sig.generics.len()];
                let own = sig.self_ty?;
                (sig.params.len() == args.len() + 1 && prog.match_ty(own, t, &mut sol)).then_some(())?;
                // (`impl<T> S<T>`'s T is this fn's of the same index where its self type is t itself. One of the
                // method's own parameters is none of this fn's)
                let known = |i: u8| sol[i as usize].is_some() || !prog.names_param(sig.ret, i) || own == t && prog.names_param(own, i);
                (0..sol.len() as u8).all(known).then(|| prog.partial_subst(sig.ret, &sol))
            }),
            _ => None,
        }
    }

    /// A field's type as its struct declares it, with the arguments of sid, which may be the fn's type parameters
    fn declared_field_of(&self, sid: u32, f: &str) -> Option<Ty> {
        let sd = &self.prog.structs[sid as usize];
        if self.prog.is_tuple(sid) {
            return sd.args.get(f.parse::<usize>().ok()?).copied();
        }
        let base = &self.prog.structs[self.prog.base_of(sid) as usize];
        let (_, t, _) = base.fields.iter().find(|x| x.0 == f)?;
        (sd.args.len() == base.generics.len()).then(|| self.prog.subst(*t, &sd.args))
    }

    /// Whether the fn's bounds say which type an associated type of its type parameters is (`T::N` with `T: Num<N =
    /// u8>`), one that is no type parameter
    #[cold]
    fn bound_names_type(&self, a: &crate::types::AssocTy) -> bool {
        self.bound_type(a, 0).is_some_and(|t| !matches!(t, Ty::Param(_)))
    }

    /// The type that the fn's bounds say the associated type is: one written in a bound of what it is of or in a
    /// supertrait's (`trait Sub: Num<N = u8>`), itself followed where it is another associated type (`T: Num<N = <U as
    /// Num>::N>`)
    fn bound_type(&self, a: &crate::types::AssocTy, depth: u32) -> Option<Ty> {
        if depth > 8 {
            return None;
        }
        let gens = &self.prog.sigs[self.root as usize].generics;
        let names: Vec<&str> = gens.iter().map(|g| g.0.as_str()).collect();
        let name = a.name.rsplit([':', '#']).next()?;
        let of = crate::ast_types::split_trait_assoc(&a.name).1.map(trait_tail);
        let base = match a.base {
            Ty::Assoc(of) => self.bound_type(of, depth + 1).unwrap_or(a.base),
            t => t,
        };
        if !matches!(base, Ty::Param(_) | Ty::Assoc(_)) {
            return self.prog.assoc_of(base, name);
        }
        let bound = self.bounds_of(base, depth);
        let (_, t) = bound.iter().filter(|b| of.is_none_or(|of| trait_tail(b) == of))
            .flat_map(|b| crate::ast_summary::assoc_bindings(b)).find(|(n, _)| n == name)?;
        match self.prog.resolve_param_bound(&t, gens, &names).ok()? {
            Ty::Assoc(a) => self.bound_type(a, depth + 1),
            t => Some(t),
        }
    }

    /// The bounds that hold of a type parameter or an associated type of one in the fn: those written for it, those its
    /// trait declares (`type A: Num<N = u8>`), and their supertraits'
    fn bounds_of(&self, t: Ty, depth: u32) -> Vec<String> {
        let prog = self.prog;
        let gens = &prog.sigs[self.root as usize].generics;
        let named = |t: Ty| match t {
            Ty::Param(i) => gens.get(i as usize).map(|g| g.0.as_str()),
            _ => None,
        };
        let mut bounds: Vec<String> = match t {
            Ty::Param(i) => gens.get(i as usize).map(|g| g.1.clone()).unwrap_or_default(),
            Ty::Assoc(a) if depth <= 8 => {
                let Some(name) = a.name.rsplit([':', '#']).next() else { return vec![] };
                let of = crate::ast_types::split_trait_assoc(&a.name).1.map(trait_tail);
                let mut found = vec![];
                for b in self.bounds_of(a.base, depth + 1) {
                    if of.is_some_and(|of| trait_tail(&b) != of) {
                        continue;
                    }
                    let declared = [trait_head(&b), trait_tail(&b)].into_iter().find_map(|tr| prog.assoc_bounds.get(&(tr.to_string(), name.to_string())));
                    found.extend(declared.into_iter().flatten().filter_map(|d| with_args(d, &[], &b, named(a.base))));
                }
                let names: Vec<&str> = gens.iter().map(|g| g.0.as_str()).collect();
                for (subject, _, bs) in prog.fn_preds.get(&self.root).into_iter().flatten() {
                    if let Ok(Ty::Assoc(s)) = prog.resolve_param_bound(subject, gens, &names)
                        && s.base == a.base && s.name.rsplit([':', '#']).next() == Some(name)
                    {
                        found.extend(bs.iter().cloned());
                    }
                }
                found
            }
            _ => return vec![],
        };
        let mut i = 0;
        while let Some(b) = bounds.get(i).cloned() {
            i += 1;
            let mut supers: Vec<String> = vec![];
            for map in [&prog.trait_super_args, &prog.trait_super_binds] {
                if let Some((params, written)) = map.get(trait_head(&b)).or_else(|| map.get(trait_tail(&b))) {
                    supers.extend(written.iter().filter_map(|s| with_args(s, params, &b, named(t))));
                }
            }
            for s in prog.trait_supers.get(trait_head(&b)).or_else(|| prog.trait_supers.get(trait_tail(&b))).into_iter().flatten() {
                if !s.starts_with('#') && !supers.iter().any(|w| trait_tail(w) == trait_tail(s)) {
                    supers.push(s.clone());
                }
            }
            for s in supers {
                if bounds.len() < 64 && !bounds.contains(&s) {
                    bounds.push(s);
                }
            }
        }
        bounds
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
