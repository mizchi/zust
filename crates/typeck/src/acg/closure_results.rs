//! What a closure's value holds of a place the closure borrows.
//!
//! In `ids.first().map(|_| self.config.names[0])` the closure borrows `self.config`, but its value is a `&'static str`
//! copied out of there: the call's result holds what the names hold, and not the borrow. rustc knows it by the regions of
//! the closure's body. Here each value of the body is followed for the places of the capture that it may point into, by
//! their types: `&self.config.names` points into a `Vec<&str>`, and so do its iterator and the `&&str` that `find` gives,
//! but not the `&str` that `copied` takes out of there, as a Vec of `&str` holds no str itself.

use super::borrowck::{BPlace, Proj, has_refs, is_ctor_path, is_view};
use super::*;
use crate::fxhash::FxSet;
use crate::parse::{Expr, Pat, Stmt};
use crate::program::Program;
use crate::types::Ty;

fn std_name(prog: &Program, sid: u32) -> &str {
    crate::prelude::unrenamed(&prog.structs[prog.base_of(sid) as usize].name)
}

/// A type of std's that may point to something its arguments don't tell: any but its containers, `Keys<'_, u8, u8>`
fn may_point(prog: &Program, t: Ty) -> bool {
    matches!(t, Ty::Struct(sid) if prog.is_prelude_struct(sid) && {
        let n = std_name(prog, sid);
        !crate::program::is_tuple_name(n) && !matches!(n, "Vec" | "VecDeque" | "LinkedList" | "BinaryHeap" | "Option" | "Result" | "String" | "HashMap"
            | "HashSet" | "BTreeMap" | "BTreeSet" | "Rc" | "Arc" | "Cell" | "RefCell" | "Mutex" | "RwLock" | "OnceCell" | "OnceLock" | "Cow" | "Wrapping"
            | "Reverse" | "Range" | "RangeInclusive" | "Ordering" | "PathBuf" | "OsString" | "CString" | "Duration" | "Instant")
    })
}

/// What the references in a value of type t point to. False where the type does not tell: an iterator or a guard, a
/// closure, a trait object
fn pointees(prog: &Program, t: Ty, out: &mut Vec<Ty>, seen: &mut Vec<u32>) -> bool {
    if !has_refs(prog, t, 0) {
        return true;
    }
    match t {
        Ty::Ref(_, i) => {
            out.push(*i);
            matches!(i, Ty::Dyn(_)) || pointees(prog, *i, out, seen)
        }
        Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => pointees(prog, *i, out, seen),
        Ty::Struct(sid) => {
            if seen.contains(&sid) {
                return true;
            }
            if is_view(prog, sid) || prog.is_async_fut(sid) || prog.closure_of_struct.contains_key(&prog.base_of(sid)) {
                return false;
            }
            seen.push(sid);
            let st = &prog.structs[sid as usize];
            if prog.is_prelude_struct(sid) {
                // (`Cow<str>`, whose str no argument names)
                if std_name(prog, sid) == "__CowStr" {
                    out.push(Ty::Str);
                    return true;
                }
                return !may_point(prog, t) && st.args.iter().all(|&a| pointees(prog, a, out, seen));
            }
            st.fields.iter().chain(st.variants.iter().flat_map(|v| &v.fields)).all(|f| pointees(prog, f.1, out, seen))
        }
        _ => false,
    }
}

/// A pattern binds something by `ref`
fn binds_by_ref(p: &Pat) -> bool {
    match p {
        Pat::Ident(by_ref, _, _, sub) => *by_ref || sub.as_deref().is_some_and(binds_by_ref),
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps, _) | Pat::Slice(ps) => ps.iter().any(binds_by_ref),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| binds_by_ref(&f.1)),
        Pat::Ref(_, p) => binds_by_ref(p),
        _ => false,
    }
}

/// Methods that go through the references in what they are given: `Option::<&str>::as_deref(&self)` gives a `&str` that
/// lives as long as `self` is borrowed, not as long as the `&str` it holds
fn goes_through(m: &str) -> bool {
    matches!(m, "as_deref" | "deref" | "as_ref" | "leak" | "borrow" | "as_deref_mut" | "deref_mut" | "as_mut" | "borrow_mut")
}

/// What a value may point into
#[derive(Clone, Default, PartialEq)]
struct Held {
    /// The types of the capture's places
    from: Vec<Ty>,
    /// The types of the body's own variables and temporaries
    local: Vec<Ty>,
    /// The types of the capture's places that closures in it capture
    captured: Vec<Ty>,
    /// Anything of the capture
    any: bool,
    /// What a call of those closures gives may point into the capture
    called: bool,
    /// An iterator's items, where they hold something else than it does: `it.map(|x| ..)`
    items: Option<Box<Held>>,
}

impl Held {
    fn any() -> Held {
        Held { any: true, ..Held::default() }
    }

    fn of(t: Option<Ty>) -> Held {
        t.map_or_else(Held::any, |t| Held { from: vec![t], ..Held::default() })
    }

    /// Nothing of the capture
    fn none(&self) -> bool {
        self.from.is_empty() && self.captured.is_empty() && !self.any
    }

    /// Nothing of the capture but in closures that give nothing of it
    fn only_in_closures(&self) -> bool {
        self.from.is_empty() && !self.any && !self.called && self.items.as_deref().is_none_or(Held::only_in_closures)
    }

    fn add(&mut self, o: &Held) {
        if (self.items.is_some() || o.items.is_some()) && !(self.none() && self.items.is_none()) && !(o.none() && o.items.is_none()) {
            let mut items = self.items().clone();
            items.add(o.items());
            self.items = Some(Box::new(items));
        } else if o.items.is_some() {
            self.items = o.items.clone();
        }
        for (to, from) in [(&mut self.from, &o.from), (&mut self.local, &o.local), (&mut self.captured, &o.captured)] {
            for &t in from {
                if !to.contains(&t) {
                    to.push(t);
                }
            }
        }
        self.any |= o.any;
        self.called |= o.called;
    }

    /// What its items point into, where it is an iterator
    fn items(&self) -> &Held {
        self.items.as_deref().unwrap_or(self)
    }

    fn and(mut self, o: &Held) -> Held {
        self.add(o);
        self
    }
}

/// A variable of the body
struct Var {
    name: String,
    held: Held,
    /// What a call of the closure it names gives
    result: Option<Held>,
}

/// What of a capture is followed in a closure's body
#[derive(Clone, Copy, PartialEq)]
enum Follow {
    /// Borrows of the place that the closure borrows
    Place,
    /// And of what a reference to the place that the variable holds points to, `*k` of `k: &Config`
    Behind,
    /// What the variable holds: each value that is made of it, where its type may hold a reference
    Contents,
}

/// The body of a closure as its values are followed
struct Body<'a> {
    /// The variable that the closure captures, and the place it borrows of it
    name: &'a str,
    place: BPlace,
    follow: Follow,
    vars: Vec<Var>,
    /// What `return` and `?` give, and `break`
    out: Held,
    broke: Held,
    /// How many of vars are the closure's parameters
    params: usize,
    /// Something of the capture was stored, maybe in a variable that is not the body's (`last = Some(k)`)
    stored: bool,
    escaped: bool,
}

impl Body<'_> {
    /// Binds what `let p = x;` does, with what x's value holds
    fn bind(&mut self, p: &Pat, h: &Held) {
        let mut names = vec![];
        crate::ast_closure::pat_idents(p, &mut names);
        self.vars.extend(names.into_iter().map(|name| Var { name, held: h.clone(), result: None }));
    }

    /// Binds a pattern to what Cx::scrutinees gives
    fn bind_all(&mut self, p: &Pat, hs: &[Held]) {
        match (p, hs) {
            (_, [h]) => self.bind(p, h),
            (Pat::Tuple(ps), _) => ps.iter().zip(hs).for_each(|(p, h)| self.bind(p, h)),
            _ => {}
        }
    }

    fn var(&self, n: &str) -> Option<usize> {
        self.vars.iter().rposition(|v| v.name == n)
    }
}

/// What a method or a fn that is called says of its result
enum Callee {
    Std,
    /// The program's fn, and the type it is called on as a method
    Program(u32, Option<Ty>),
    Unknown,
}

impl Cx<'_> {
    /// What the value of the closure c, of type rt, may hold of a place of a capture
    #[cold]
    fn closure_value_held(&self, c: &Expr, place: BPlace, follow: Follow, rt: Ty) -> Held {
        let Expr::Closure(_, params, _, body, _) = c else { return Held::any() };
        let name = self.bk.locals[place.local as usize].name.clone();
        let mut b = Body { name: &name, place, follow, vars: vec![], out: Held::default(), broke: Held::default(), params: 0, stored: false, escaped: false };
        params.iter().for_each(|(p, _)| b.bind(p, &Held::default()));
        b.params = b.vars.len();
        let h = self.value(body, &mut b).and(&b.out);
        // (what another variable took is not followed further: the value stands for it)
        if b.escaped || b.stored && self.stores_outside(c) {
            return Held::any();
        }
        self.fit(h, Some(rt))
    }

    /// The closure c can store a reference in a variable that it captures
    fn stores_outside(&self, c: &Expr) -> bool {
        let addr = c as *const Expr as usize;
        self.bk.cap_held.get(&addr).into_iter().flatten().any(|&l| self.leads_to_others(self.bk.locals[l as usize].ty))
            || self.bk.cap_loans.get(&addr).into_iter().flatten().any(|&ln| {
                let lo = &self.bk.loans[ln as usize];
                let l = &self.bk.locals[lo.place.local as usize];
                self.place_ty(l.ty, &lo.place.proj).is_none_or(|t| if lo.mutable { has_refs(self.prog, t, 0) } else { self.leads_to_others(Ty::Ref(false, crate::types::intern(t))) })
            })
    }

    /// Whether the value of the closure c, of type rt, surely holds nothing of the place that its capture's loan ln
    /// borrows, but in closures (which a value that can hold none doesn't: Bk::confined). It may hold what that place
    /// holds
    pub(crate) fn bk_copies_out_of_capture(&self, c: &Expr, ln: u32, rt: Ty) -> bool {
        let lo = &self.bk.loans[ln as usize];
        lo.capture && self.closure_value_held(c, lo.place.clone(), Follow::Place, rt).only_in_closures()
    }

    /// The value of the closure c, of type rt, may hold what the captured local holds: only what is behind it, for a
    /// reference that the closure goes through (`k.names[0]` of `let k = &self.config;`), and nothing where that is a
    /// value without references (`(x, k.len())`)
    pub(crate) fn bk_behind_capture(&mut self, c: &Expr, local: u32, rt: Ty) -> Option<u32> {
        let Ty::Ref(m, inner) = self.bk.locals[local as usize].ty else { return Some(local) };
        let place = BPlace { local, proj: vec![super::borrowck::ref_deref(m)] };
        if !self.closure_value_held(c, place, Follow::Behind, rt).only_in_closures() {
            return Some(local);
        }
        (self.bk_ty(*inner).1 || !borrowck::holds_no_closure(self.prog, *inner)).then(|| self.bk_copy_out_of(local, *inner))
    }

    /// Whether the value of the closure c, of type rt, surely holds nothing of what the captured local holds: `(x, n)` of
    /// `|x| { let Token { len: n, .. } = token; (x, n) }`
    pub(crate) fn bk_leaves_contents(&self, c: &Expr, local: u32, rt: Ty) -> bool {
        self.closure_value_held(c, BPlace { local, proj: vec![] }, Follow::Contents, rt).none()
    }

    /// Whether the value of the callback c, of type t, may be or hold another closure that captures the place of its
    /// loan ln
    pub(crate) fn bk_keeps_capture(&self, c: &Expr, ln: u32, t: Option<Ty>) -> bool {
        let lo = &self.bk.loans[ln as usize];
        t.and_then(|t| self.closure_sig(t)).is_some_and(|(_, out)| self.keeps_closure(out)
            && !(lo.capture && self.closure_value_held(c, lo.place.clone(), Follow::Place, out).none()))
    }

    /// bk_keeps_capture, of what the reference that c holds by value (as the local alias) points to
    pub(crate) fn bk_keeps_held(&self, c: &Expr, alias: u32, t: Ty) -> bool {
        let Some((_, out)) = self.closure_sig(t).filter(|s| self.keeps_closure(s.1)) else { return false };
        let Ty::Ref(m, _) = self.bk.locals[alias as usize].ty else { return true };
        let Some(&local) = self.bk.aliases.get(&alias) else { return true };
        let place = BPlace { local, proj: vec![super::borrowck::ref_deref(m)] };
        !self.closure_value_held(c, place, Follow::Behind, out).none()
    }

    /// Of what h points into, what a value of type t can
    fn fit(&self, mut h: Held, t: Option<Ty>) -> Held {
        let Some(t) = t.filter(|_| !h.none()) else { return h };
        // (a closure's own type doesn't tell what it borrows)
        if !self.keeps_closure(t) {
            h.captured.clear();
            if !has_refs(self.prog, t, 0) && !may_point(self.prog, t) {
                return Held::default();
            }
        }
        let mut to = vec![];
        if !h.any && pointees(self.prog, t, &mut to, &mut vec![]) {
            for hs in [&mut h.from, &mut h.local] {
                hs.retain(|&f| to.iter().any(|&to| self.holds_itself(f, to)));
            }
        }
        h
    }

    /// What a value of type t may point into that is made of a borrow by a fn's signature alone: any that it can hold
    fn tied(&self, t: Option<Ty>) -> Held {
        let mut to = vec![];
        match t {
            Some(t) if pointees(self.prog, t, &mut to, &mut vec![]) => Held { from: to, ..Held::default() },
            // (`Iter<'_, T>`, `Ref<'_, T>` point to a T)
            Some(Ty::Struct(sid)) if self.prog.is_prelude_struct(sid) && matches!(std_name(self.prog, sid), "Iter" | "IterMut" | "Keys" | "Values" | "Ref"
                | "RefMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard") =>
            {
                Held { from: self.prog.structs[sid as usize].args.to_vec(), ..Held::default() }
            }
            _ => Held::any(),
        }
    }

    /// What e's value may point into
    fn value(&self, e: &Expr, b: &mut Body) -> Held {
        let h = match e {
            Expr::Paren(x) => return self.value(x, b),
            Expr::Lit(..) | Expr::Continue(..) | Expr::StructRest(_) => return Held::default(),
            Expr::Path(None, p) if ident_of(p).is_some() => self.at_place(e, false, b),
            // (`.map(Deref::deref)`)
            Expr::Path(_, p) if p.segs.last().is_some_and(|s| goes_through(&s.name)) => return Held::any(),
            Expr::Path(..) => return Held::default(),
            Expr::Field(..) | Expr::Index(..) => self.at_place(e, false, b),
            Expr::Unary(op, ..) if op == "*" => self.at_place(e, false, b),
            Expr::Unary(op, x, _) => {
                let h = self.value(x, b);
                match op.as_str() {
                    "await" => Held::any(),
                    _ => self.made(h, self.peek(e)),
                }
            }
            Expr::Ref(_, x) => self.at_place(x, true, b),
            Expr::RawRef(..) => Held::any(),
            Expr::Binary(_, l, r, _) => {
                let h = self.value(l, b);
                let h = h.and(&self.value(r, b));
                self.made(h, self.peek(e))
            }
            Expr::Assign(l, r, _) | Expr::AssignOp(_, l, r, _) => {
                let h = self.value(r, b);
                self.at_place(l, false, b);
                self.store(l, &h, b);
                return Held::default();
            }
            // (its own type is not known here: peek gives its result's)
            Expr::Closure(..) => return self.closure(e, &Held::default(), b).0,
            Expr::Let(p, x) => {
                let on = self.scrutinees(x, &[p], b);
                b.bind_all(p, &on);
                return Held::default();
            }
            Expr::Match(x, arms) => {
                let on = self.scrutinees(x, &arms.iter().map(|a| &a.pat).collect::<Vec<_>>(), b);
                let mut h = Held::default();
                for a in arms {
                    let n = b.vars.len();
                    b.bind_all(&a.pat, &on);
                    if let Some(g) = &a.guard {
                        self.value(g, b);
                    }
                    h.add(&self.value(&a.body, b));
                    b.vars.truncate(n);
                }
                return h;
            }
            Expr::Block(label, _, k) => {
                let h = self.block_value(k, b);
                return if label.is_some() { h.and(&b.broke) } else { h };
            }
            Expr::Const(_) => return Held::default(),
            Expr::If(c, k, els) => {
                let n = b.vars.len();
                self.value(c, b);
                let h = self.block_value(k, b);
                b.vars.truncate(n);
                return match els {
                    Some(x) => h.and(&self.value(x, b)),
                    None => h,
                };
            }
            Expr::Loop(_, k) => {
                self.repeat(b, |b| drop(self.block_value(k, b)));
                b.broke.clone()
            }
            Expr::While(_, c, k) => {
                self.repeat(b, |b| {
                    self.value(c, b);
                    self.block_value(k, b);
                });
                return Held::default();
            }
            Expr::For(_, p, x, k) => {
                let h = self.value(x, b).items().clone();
                self.repeat(b, |b| {
                    b.bind(p, &h);
                    self.block_value(k, b);
                });
                return Held::default();
            }
            Expr::Break(_, x, _) => {
                if let Some(x) = x {
                    let h = self.value(x, b);
                    b.broke.add(&h);
                }
                return Held::default();
            }
            Expr::Return(x, _) => {
                if let Some(x) = x {
                    let h = self.value(x, b);
                    b.out.add(&h);
                }
                return Held::default();
            }
            Expr::Try(x) => {
                let h = self.value(x, b);
                // (what it returns is the error, or `None`)
                match self.peek(x) {
                    Some(Ty::Struct(sid)) if std_name(self.prog, sid) == "Option" => {}
                    Some(Ty::Struct(sid)) if std_name(self.prog, sid) == "Result" => {
                        b.out.add(&self.fit(h.clone(), self.prog.structs[sid as usize].args.get(1).copied()));
                    }
                    _ => b.out.add(&h),
                }
                h
            }
            Expr::Macro(p, g, _) => {
                let name = p.segs.last().map_or("", |s| s.name.as_str());
                // (those that only read what they are given)
                if matches!(name, "format" | "print" | "println" | "eprint" | "eprintln" | "write" | "writeln" | "panic" | "assert" | "assert_eq"
                    | "assert_ne" | "debug_assert" | "debug_assert_eq" | "debug_assert_ne" | "matches" | "unreachable" | "todo" | "unimplemented")
                {
                    // (`debug_assert!(return s.as_str())`)
                    crate::ast_closure::macro_value_args(p, g).unwrap_or_default().iter().for_each(|x| drop(self.value(x, b)));
                    return Held::default();
                }
                match crate::ast_closure::macro_value_args(p, g) {
                    Some(xs) if name == "vec" => xs.iter().fold(Held::default(), |h, x| h.and(&self.value(x, b))),
                    Some(xs) if xs.is_empty() => Held::default(),
                    _ => Held::any(),
                }
            }
            Expr::Call(f, args) => self.call_value_held(e, f, args, b),
            Expr::MethodCall(recv, m, _, args, _) => self.method_value_held(e, recv, m, args, b),
            Expr::Tuple(_) | Expr::Array(_) | Expr::Repeat(..) | Expr::Struct(..) | Expr::Range(..) | Expr::Cast(..) => {
                let mut h = Held::default();
                crate::ast_closure::each_child_pub(e, &mut |x| h.add(&self.value(x, b)));
                h
            }
        };
        self.fit(h, self.peek(e))
    }

    /// Runs a loop's body until what the variables hold does not change
    fn repeat(&self, b: &mut Body, body: impl Fn(&mut Body)) {
        let n = b.vars.len();
        for _ in 0..8 {
            let before: Vec<Held> = b.vars.iter().map(|v| v.held.clone()).collect();
            body(b);
            b.vars.truncate(n);
            if b.vars.iter().zip(&before).all(|(v, h)| v.held == *h) {
                return;
            }
        }
        b.vars.iter_mut().for_each(|v| v.held.any = true);
    }

    fn block_value(&self, k: &crate::parse::Block, b: &mut Body) -> Held {
        let n = b.vars.len();
        let mut last = Held::default();
        for s in &k.stmts {
            last = Held::default();
            match s {
                Stmt::Let(p, _, init, els, _) => {
                    let (mut h, mut on) = (Held::default(), vec![]);
                    let mut result = None;
                    if let Some(x) = init {
                        if let c @ Expr::Closure(..) = strip_paren(x) {
                            let (held, r) = self.closure(c, &Held::default(), b);
                            h = held;
                            result = Some(r);
                        } else {
                            on = self.scrutinees(x, &[p], b);
                        }
                    }
                    if let Some(k) = els {
                        self.block_value(k, b);
                    }
                    if on.is_empty() { b.bind(p, &h) } else { b.bind_all(p, &on) }
                    if let (Pat::Ident(_, _, _, None), Some(v)) = (p, b.vars.last_mut()) {
                        v.result = result;
                    }
                }
                Stmt::Expr(x, semi) => {
                    let h = self.value(x, b);
                    if !semi {
                        last = h;
                    }
                }
                Stmt::Item(_) => {}
            }
        }
        b.vars.truncate(n);
        last
    }

    /// What the names that patterns bind of x may point into: of each of its values, where x is a tuple written here
    /// and the patterns are of one too, `match (self.state, &self.name) { (State::On(s), n) => .. }`
    fn scrutinees(&self, x: &Expr, ps: &[&Pat], b: &mut Body) -> Vec<Held> {
        if let Expr::Tuple(xs) = strip_paren(x)
            && xs.len() > 1
            && ps.iter().all(|p| matches!(p, Pat::Wild) || matches!(p, Pat::Tuple(ps) if ps.len() == xs.len() && !ps.iter().any(|p| matches!(p, Pat::Rest))))
        {
            return xs.iter().enumerate().map(|(i, x)| {
                let of = ps.iter().filter_map(|p| if let Pat::Tuple(ps) = p { Some(&ps[i]) } else { None });
                self.at_place(x, of.into_iter().any(binds_by_ref), b)
            }).collect();
        }
        vec![self.at_place(x, ps.iter().any(|p| binds_by_ref(p)), b)]
    }

    /// What the value of the place e may point into, or a borrow of it. e may be a value
    fn at_place(&self, e: &Expr, by_ref: bool, b: &mut Body) -> Held {
        let e = strip_paren(e);
        // (the operands of its indexes are values of their own)
        let mut root = e;
        loop {
            match root {
                Expr::Paren(x) | Expr::Field(x, _, _) => root = x,
                Expr::Index(x, i, _) => {
                    self.value(i, b);
                    root = x;
                }
                Expr::Unary(op, x, _) if op == "*" => root = x,
                _ => break,
            }
        }
        let name = match root {
            Expr::Path(None, p) => ident_of(p),
            _ => None,
        };
        let held = match name.and_then(|n| b.var(n)) {
            Some(i) => b.vars[i].held.clone(),
            None if name == Some(b.name) && b.follow == Follow::Contents => return Held::any(),
            None if name == Some(b.name) => {
                let Some((p, t)) = self.bk_place(e) else { return if by_ref { Held::of(self.peek(e)) } else { Held::default() } };
                let len = b.place.proj.len();
                let apart = p.local != b.place.local || !p.proj.starts_with(&b.place.proj) && !b.place.proj.starts_with(&p.proj);
                // (`k`, a reference to the place, or `&k`; `this` of the `self` in `|| this.name()`, a `&mut`)
                let root = self.bk.locals[p.local as usize].ty;
                if !apart && (p.proj.len()..len).any(|i| matches!(self.place_ty(root, &b.place.proj[..i]), Some(Ty::Ref(..)))) {
                    return match self.peek(e).or(t) {
                        // (`&k` borrows the variable k, which is as one of the body's)
                        Some(t @ Ty::Ref(_, i)) => Held { from: vec![*i], local: if by_ref { vec![t] } else { vec![] }, ..Held::default() },
                        _ => Held::any(),
                    };
                }
                // (behind a `&` that it holds: not borrowed. And a value taken out of it points out of it)
                return if !by_ref || apart || p.proj.get(if b.follow == Follow::Behind { len } else { 0 }..).is_some_and(|r| r.contains(&Proj::Shr)) {
                    Held::default()
                } else {
                    Held::of(self.peek(e).or(t))
                };
            }
            None if name.is_some() => Held::default(),
            None => self.value(root, b),
        };
        if held.none() {
            return held;
        }
        // (a borrow of a variable or a temporary of the body)
        let own = |h: Held| match self.peek(e) {
            Some(t) if by_ref => h.and(&Held { local: vec![t], ..Held::default() }),
            None if by_ref => Held::any(),
            _ => h,
        };
        if std::ptr::eq(e, root) {
            return own(held);
        }
        // The references that the place is behind
        let (mut x, mut behind) = (e, vec![]);
        while !std::ptr::eq(x, root) {
            let on = match x {
                Expr::Paren(i) => {
                    x = i;
                    continue;
                }
                Expr::Field(i, _, _) | Expr::Index(i, _, _) | Expr::Unary(_, i, _) => strip_paren(i),
                _ => break,
            };
            let mut t = self.peek(on);
            let mut refs = vec![];
            for _ in 0..16 {
                match t {
                    Some(Ty::Ref(m, i)) => {
                        refs.push((m, *i));
                        t = Some(*i);
                    }
                    Some(Ty::Box(i)) => t = Some(*i),
                    Some(Ty::Struct(sid)) if matches!(x, Expr::Field(_, f, _) if self.prog.field(sid, f).is_some()) => break,
                    Some(t0) if !matches!(x, Expr::Unary(..)) => t = self.deref_once(t0),
                    _ => break,
                }
                if matches!(x, Expr::Unary(..)) {
                    break;
                }
            }
            refs.reverse();
            behind.extend(refs);
            x = on;
        }
        if behind.is_empty() {
            return own(held);
        }
        let mut held = held;
        while let Some((_, t)) = behind.pop() {
            // (a borrow of a part of what it points to)
            if by_ref && !behind.iter().any(|r| !r.0) && self.in_the_capture(&held, t) {
                return Held::of(self.peek(e));
            }
            held = self.out_of(held, t);
        }
        held
    }

    /// What a reference to a t that h is of points to is in the capture
    fn in_the_capture(&self, h: &Held, t: Ty) -> bool {
        !h.any && h.from.iter().any(|&f| self.holds_itself(f, t)) && !h.local.iter().any(|&f| self.holds(f, t, false, &mut vec![]))
    }

    /// What a value taken out of a reference to a t may point into, where the reference may point into h
    fn out_of(&self, h: Held, t: Ty) -> Held {
        // (the capture holds no reference to a part of itself: what is taken out of it points out of it)
        if self.in_the_capture(&h, t) {
            return Held::default();
        }
        // (what neither the capture nor a variable of the body holds is elsewhere)
        if !h.any && !h.from.iter().chain(&h.local).any(|&f| self.may_store(f, t, 0)) {
            return Held { captured: h.captured, called: h.called, ..Held::default() };
        }
        h
    }

    /// A value of type t may have a `to` in it: holds_itself, and an iterator its items (`once(x).peekable()`), but not one
    /// over a borrow
    fn may_store(&self, t: Ty, to: Ty, depth: u32) -> bool {
        t == to || depth > 8 || match t {
            Ty::Struct(sid) => {
                let (prog, base) = (self.prog, self.prog.base_of(sid));
                let borrows = || matches!(std_name(prog, sid), "Iter" | "Keys" | "Values" | "Chunks" | "ChunksExact" | "Windows" | "Chars" | "CharIndices" | "Bytes" | "Split");
                prog.closure_of_struct.contains_key(&base) || prog.is_async_fut(sid) || self.holds_itself(t, to)
                    || prog.is_prelude_struct(sid) && !borrows() && prog.structs[sid as usize].args.iter().any(|&a| self.may_store(a, to, depth + 1))
            }
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.may_store(*i, to, depth + 1),
            Ty::Dyn(_) | Ty::Ptr(..) => true,
            _ => self.holds_itself(t, to),
        }
    }

    /// The variable at the root of x, `v` of `v.last_mut().unwrap().names`, may hold h now
    fn store(&self, x: &Expr, h: &Held, b: &mut Body) {
        let mut root = strip_paren(x);
        while let Expr::Field(i, _, _) | Expr::Index(i, _, _) | Expr::Unary(_, i, _) | Expr::Ref(_, i) | Expr::MethodCall(i, ..) | Expr::Paren(i) | Expr::Try(i) = root {
            root = i;
        }
        let t = self.peek(root);
        let var = match root {
            // (but the capture itself: `mem::replace(&mut last, x)`)
            Expr::Path(None, p) => ident_of(p).filter(|&n| n != b.name || b.var(n).is_some()).map(|n| b.var(n)),
            _ => None,
        };
        let others = t.is_none_or(|t| self.leads_to_others(t));
        let h = if others { h.clone() } else { self.fit(h.clone(), t) };
        if h.none() {
            return;
        }
        match var {
            // (a variable that is not the body's, or what a parameter points to)
            Some(None) => b.escaped = true,
            Some(Some(i)) if others && i < b.params => b.escaped = true,
            _ => {}
        }
        if others {
            b.stored = true;
            b.vars.iter_mut().for_each(|v| v.held.add(&h));
        } else if let Some(Some(i)) = var {
            b.vars[i].held.add(&h);
        }
    }

    /// What is stored through a value of type t may be another variable's: a `&mut`, a guard, a `&RefCell<..>`, a
    /// closure
    fn leads_to_others(&self, t: Ty) -> bool {
        self.leads(t, false, &mut Default::default())
    }

    /// leads_to_others of a part of the type. For shared, the part is behind a `&`, an Rc or an Arc.
    /// seen: the structs already looked at, each with shared
    fn leads(&self, t: Ty, shared: bool, seen: &mut FxSet<(u32, bool)>) -> bool {
        let sid = match t {
            Ty::Ptr(..) | Ty::Dyn(_) => return true,
            Ty::Ref(true, _) if !shared => return true,
            Ty::Ref(_, i) => return self.leads(*i, true, seen),
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => return self.leads(*i, shared, seen),
            Ty::Struct(sid) => sid,
            _ => return false,
        };
        if !shared && self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid)) {
            return true;
        }
        if !seen.insert((sid, shared)) {
            return false;
        }
        let st = &self.prog.structs[sid as usize];
        if !self.prog.is_prelude_struct(sid) {
            return st.fields.iter().chain(st.variants.iter().flat_map(|v| &v.fields)).any(|f| self.leads(f.1, shared, seen));
        }
        let name = std_name(self.prog, sid);
        let here = if shared {
            matches!(name, "RefCell" | "Cell" | "Mutex" | "RwLock" | "OnceCell" | "OnceLock")
        } else {
            matches!(name, "IterMut" | "ValuesMut" | "Ref" | "RefMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "PeekMut" | "Entry"
                | "OccupiedEntry" | "VacantEntry" | "Drain")
        };
        here || st.args.iter().any(|&a| self.leads(a, shared, seen) || !shared && matches!(name, "Rc" | "Arc") && self.leads(a, true, seen))
    }

    /// What the closure c may point into, and what a call of it gives with parameters that may point into given
    fn closure(&self, c: &Expr, given: &Held, b: &mut Body) -> (Held, Held) {
        let Expr::Closure(moved, ps, _, body, _) = c else { return (Held::any(), Held::any()) };
        let n = b.vars.len();
        ps.iter().for_each(|(p, _)| b.bind(p, given));
        let mut held = Held::default();
        self.captured(body, *moved, n, &mut held, b);
        held.captured.append(&mut held.from);
        // (`return` in it is its own)
        let out = std::mem::take(&mut b.out);
        let mut h = self.value(body, b).and(&b.out);
        b.out = out;
        b.vars.truncate(n);
        held.called = !h.none();
        // (`Deref::deref` as a value is this closure: it goes through a `&&str` where `&**x` may leave it)
        if matches!(ps.as_slice(), [(Pat::Ident(_, _, v, _), _)] if v == "__fv") && matches!(strip_paren(body), Expr::Ref(..)) {
            h = self.made(given.clone(), None);
        }
        (held, h)
    }

    /// What a closure with the body e captures, of the capture and of the variables before the n-th
    fn captured(&self, e: &Expr, moved: bool, n: usize, held: &mut Held, b: &mut Body) {
        match e {
            Expr::Field(..) | Expr::Index(..) | Expr::Unary(..) | Expr::Path(..) => {
                let mut root = e;
                loop {
                    match root {
                        Expr::Paren(x) | Expr::Field(x, _, _) | Expr::Unary(_, x, _) => root = x,
                        Expr::Index(x, i, _) => {
                            self.captured(i, moved, n, held, b);
                            root = x;
                        }
                        _ => break,
                    }
                }
                if let Expr::Path(None, p) = root
                    && let Some(name) = ident_of(p)
                {
                    match b.var(name) {
                        Some(i) if i < n => held.add(&b.vars[i].held.clone()),
                        None if name == b.name => {
                            let e = if moved { self.taken(e) } else { e };
                            held.add(&self.at_place(e, !moved, b));
                        }
                        _ => {}
                    }
                } else if !std::ptr::eq(root, e) {
                    self.captured(root, moved, n, held, b);
                }
                return;
            }
            Expr::Macro(p, g, _) => {
                for x in crate::ast_closure::macro_value_args(p, g).unwrap_or_default() {
                    self.captured(&x, moved, n, held, b);
                }
            }
            _ => {}
        }
        crate::ast_closure::each_child_pub(e, &mut |x| self.captured(x, moved, n, held, b));
    }

    /// What a `move` closure takes of the place e that it uses: `move || k.names.len()` the reference k
    fn taken<'e>(&self, e: &'e Expr) -> &'e Expr {
        let (mut x, mut taken) = (e, e);
        while let Expr::Paren(i) | Expr::Field(i, _, _) | Expr::Index(i, _, _) | Expr::Unary(_, i, _) = x {
            x = i;
            if matches!(self.peek(strip_paren(x)), Some(Ty::Ref(..))) {
                taken = x;
            }
        }
        taken
    }

    /// The arguments of a call, each with what it may point into, and what the closures among them give: a closure's
    /// parameters may point into what the others do
    fn arguments<'e>(&self, args: &'e [Expr], mut given: Held, b: &mut Body) -> (Vec<(&'e Expr, Held)>, Held) {
        let mut hs: Vec<(&Expr, Held)> = vec![];
        let mut made = Held::default();
        for x in args {
            let h = if matches!(strip_paren(x), Expr::Closure(..)) { Held::default() } else { self.value(x, b) };
            given.add(&h);
            // (it may be given by reference, `.scan(first, |last, x| ..)`)
            if !h.none() {
                given.local.extend(self.peek(x));
            }
            hs.push((x, h));
        }
        for (x, h) in &mut hs {
            if let c @ Expr::Closure(..) = strip_paren(x) {
                let (held, mut r) = self.closure(c, &given, b);
                if !r.none() {
                    r.add(&self.closure(c, &given.clone().and(&r), b).1);
                }
                *h = held;
                made.add(&r);
            }
        }
        (hs, made)
    }

    /// What a value of type t may point into that a fn nothing is known of made of what h points into
    fn made(&self, h: Held, t: Option<Ty>) -> Held {
        if h.none() || t.is_some_and(|t| !has_refs(self.prog, t, 0) && !self.keeps_closure(t)) { Held::default() } else { h.and(&self.tied(t)) }
    }

    fn call_value_held(&self, e: &Expr, f: &Expr, args: &[Expr], b: &mut Body) -> Held {
        let f = strip_paren(f);
        let name = match f {
            Expr::Path(None, p) => ident_of(p),
            _ => None,
        };
        let i = name.and_then(|n| b.var(n));
        if let Some(r) = i.and_then(|i| b.vars[i].result.clone()) {
            let (hs, made) = self.arguments(args, Held::default(), b);
            let h = hs.iter().fold(made, |h, x| h.and(&x.1));
            // (`let mut add = |s| list.push(s); add(&place);`)
            if !h.none() {
                b.vars.iter_mut().for_each(|v| v.held.add(&h));
            }
            return r.and(&self.made(h, self.peek(e)));
        }
        if let Expr::Closure(..) = f {
            let (hs, made) = self.arguments(args, Held::default(), b);
            let given = hs.iter().fold(made, |h, x| h.and(&x.1));
            return self.closure(f, &given, b).1;
        }
        let of_f = self.value(f, b);
        let (hs, made) = self.arguments(args, Held::default(), b);
        let of_f = of_f.and(&made);
        if i.is_some() {
            let h = hs.iter().fold(of_f.clone(), |h, x| h.and(&x.1));
            b.vars.iter_mut().filter(|_| !h.none()).for_each(|v| v.held.add(&h));
        }
        if is_ctor_path(self.prog, f) {
            return hs.iter().fold(of_f, |h, x| h.and(&x.1));
        }
        let of_a_trait = matches!(f, Expr::Path(_, p) if matches!(p.segs.as_slice(), [.., t, _] if self.names_a_trait(&t.name)));
        // (`Arc::clone(&place)`)
        if let (Expr::Path(None, p), [(_, h)]) = (f, hs.as_slice())
            && p.segs.len() > 1
            && p.segs.last().is_some_and(|s| s.name == "clone")
            && let Some(t) = self.peek(e)
        {
            return self.out_of(h.clone(), t);
        }
        // (`Tr::m(&place, x)`, `<T as Tr>::m(&place, x)` of the program's trait Tr: as its declaration says)
        let id = match f {
            Expr::Path(_, p) if of_a_trait && let [t, m] = p.segs.as_slice() => self.prog.traits.get(&t.name)
                .and_then(|ds| ds.iter().copied().find(|&d| self.of_the_program(d) && self.prog.names[d as usize].rsplit("::").next() == Some(m.name.as_str()))),
            _ => self.fn_item(f).filter(|_| !of_a_trait),
        };
        let callee = match (id, f) {
            (Some(id), _) if self.of_the_program(id) => Callee::Program(id, None),
            // (of std's own types: `Box::new(&place)`, `str::from_utf8(&place)`. `Into::into`, `T::from` may be the
            // program's)
            (_, Expr::Path(None, p)) if p.segs.last().is_some_and(|s| !goes_through(&s.name))
                && (id.is_some() || matches!(p.segs.as_slice(), [.., t, _] if self.lookup(&t.name).is_none()
                    && (matches!(t.name.as_str(), "Box" | "String" | "str" | "Rc" | "Arc") || matches!(p.segs[0].name.as_str(), "std" | "core" | "alloc")))) =>
            {
                Callee::Std
            }
            _ => Callee::Unknown,
        };
        self.result_held(e, callee, "", of_f, &hs, b)
    }

    fn method_value_held(&self, e: &Expr, recv: &Expr, m: &str, args: &[Expr], b: &mut Body) -> Held {
        let recv = strip_paren(recv);
        let own = self.peek(recv).or_else(|| self.bk_place(recv).and_then(|p| p.1));
        // (a copy of it, `place.clone()`; and a `&T` is given itself to a method of T's)
        let copy = m == "clone" && args.is_empty() && own.is_some() && self.peek(e) == own;
        let given = matches!(own, Some(Ty::Ref(false, _))) && !matches!(m, "deref" | "borrow_mut");
        let on = self.at_place(recv, !copy && !given, b);
        if copy {
            return on;
        }
        let of = own.map(|t| self.strip_refs(t));
        let mut t = of;
        let mut id = None;
        for _ in 0..16 {
            match t {
                Some(Ty::Struct(sid)) => id = self.prog.method(sid, m).or_else(|| self.by_a_trait(sid, m)),
                Some(Ty::Dyn(object)) => {
                    id = self.of_an_object(object, m);
                    break;
                }
                Some(t) if self.in_a_program_trait(m) => id = self.prog.prim_self_method(t, m).filter(|&id| self.of_the_program(id)),
                Some(_) => {}
                None => break,
            }
            if id.is_some() {
                break;
            }
            t = t.and_then(|t| self.deref_once(t)).map(|t| self.strip_refs(t));
        }
        let callee = match id {
            Some(id) if self.of_the_program(id) => Callee::Program(id, t),
            _ if own.is_none() || goes_through(m) || id.is_none() && self.in_a_program_trait(m) => Callee::Unknown,
            _ => Callee::Std,
        };
        // (a method of a trait object's is given that object, which may be behind a reference that the place holds)
        let on = if let (Callee::Unknown | Callee::Program(..), Some(Ty::Dyn(_)), false) = (&callee, t, goes_through(m)) { self.points_at(on, t) } else { on };
        // (its items may be given by reference, `.inspect(|x| last = **x)`)
        let mut given = on.items().clone();
        let mut item = None;
        if let (Some(t @ Ty::Struct(sid)), false) = (of, given.none()) {
            item = self.iterator_item(t);
            match item {
                Some(item) => given.local.push(item),
                None => {
                    let of = &self.prog.structs[sid as usize].args;
                    given.local.extend(of);
                    item = of.first().copied();
                }
            }
        }
        let (hs, mut made) = self.arguments(args, given, b);
        let std = matches!(callee, Callee::Std);
        if std && matches!(m, "map" | "filter_map" | "flat_map" | "map_while" | "find_map" | "and_then" | "map_or" | "map_or_else" | "scan" | "fold" | "rfold") {
            args.iter().for_each(|f| made.add(&self.named_result(f, on.items(), item, b)));
        }
        let option = matches!(t, Some(Ty::Struct(sid)) if self.std_struct_name(sid).ends_with("Option"));
        // (`place.iter().find(..).cloned()`, `it.copied()`, `(&place).to_vec()`)
        let on = match (m, of) {
            ("clone" | "to_owned", _) if std && args.is_empty() && let Some(t) = self.peek(e) => self.out_of(on, t),
            ("to_vec", Some(t)) if std && args.is_empty() => self.out_of(on, t),
            ("cloned" | "copied", Some(Ty::Struct(sid))) if std && args.is_empty() => {
                let from = match item {
                    Some(Ty::Ref(_, i)) => self.out_of(on.items().clone(), *i),
                    _ => on.items().clone(),
                };
                if matches!(std_name(self.prog, sid), "Option" | "Result") { from } else { Held { items: Some(Box::new(from)), ..on } }
            }
            _ => on,
        };
        let mut all: Vec<(&Expr, Held)> = std::iter::once((recv, on)).chain(hs).collect();
        let h = if std && (option && matches!(m, "map" | "and_then" | "map_or" | "map_or_else") || matches!(m, "find_map" | "fold" | "rfold")) {
            // (its closure's value alone, and another it is given)
            all[1..].iter().fold(made.clone(), |h, x| h.and(&x.1))
        } else if let (true, Some(Ty::Struct(sid)), "map" | "and_then" | "map_err" | "or_else") = (std, t, m)
            && std_name(self.prog, sid) == "Result"
            && let &[ok, err] = self.prog.structs[sid as usize].args.as_slice()
        {
            // (and the other side's as it was)
            let kept = self.fit(all[0].1.clone(), Some(if matches!(m, "map" | "and_then") { err } else { ok }));
            all[1..].iter().fold(kept.and(&made), |h, x| h.and(&x.1))
        } else if std && all[0].1.items.is_some() && (borrowck::takes_items_out(m) || self.peek(e).is_some_and(|t| !may_point(self.prog, t))) {
            all[0].1 = all[0].1.items().clone();
            self.result_held(e, callee, m, made.clone(), &all, b)
        } else {
            let h = self.result_held(e, callee, m, made.clone(), &all, b);
            if std && matches!(m, "map" | "filter_map" | "flat_map" | "map_while" | "scan") { Held { items: Some(Box::new(made.items().clone())), ..h } } else { h }
        };
        // (`v.push(&place)`, `cell.borrow_mut().push(..)`)
        let mut stored = all[1..].iter().fold(Held::default(), |h, x| h.and(&x.1));
        if m.ends_with("_with") || m.ends_with("_with_key") {
            stored.add(&made);
        }
        if !stored.none() && !(std && self.stores_nothing(of, m)) {
            self.store(recv, &stored, b);
        }
        h
    }

    /// The method m of std's for a t puts nothing of what it is given in the value it is called on: an iterator's
    fn stores_nothing(&self, t: Option<Ty>, m: &str) -> bool {
        let Some(Ty::Struct(sid)) = t.map(|t| self.strip_refs(t)) else { return false };
        match std_name(self.prog, sid) {
            "Option" => !matches!(m, "insert" | "replace" | "get_or_insert" | "get_or_insert_with"),
            "Result" | "Range" | "RangeInclusive" => true,
            _ if self.prog.is_prelude_struct(sid) => may_point(self.prog, Ty::Struct(sid)) && self.iterator_item(Ty::Struct(sid)).is_some(),
            _ => self.prog.assoc_of_trait(Ty::Struct(sid), "Item", "Iterator").is_some(),
        }
    }

    /// h, of a reference to a t
    fn points_at(&self, mut h: Held, t: Option<Ty>) -> Held {
        if let Some(t) = t.filter(|_| !h.any) {
            h.from.retain(|&f| self.holds_itself(f, t));
        }
        h
    }

    /// What the result of the call e of callee may point into, with what it is given and what the callee itself holds
    fn result_held(&self, e: &Expr, callee: Callee, m: &str, of_f: Held, args: &[(&Expr, Held)], b: &mut Body) -> Held {
        let t = self.peek(e);
        let all = args.iter().fold(of_f, |h, x| h.and(&x.1));
        // (`mem::swap(&mut a, &mut b)`)
        if !matches!(callee, Callee::Program(..)) {
            let refs = |x: &Expr| self.peek(x).map_or(!matches!(callee, Callee::Std), |t| matches!(t, Ty::Ref(true, i) if has_refs(self.prog, *i, 0)));
            for (x, _) in args.iter().filter(|(x, _)| !all.none() && refs(x)) {
                self.store(x, &self.made(all.clone(), self.peek(x)), b);
            }
        }
        match callee {
            Callee::Unknown => self.made(all, t),
            // (std's give a part of what they are given, except a type of the program's, which its own impl makes)
            Callee::Std => {
                let own = matches!(m, "into" | "try_into" | "collect" | "sum" | "product" | "parse") && t.is_none_or(|t| self.names_a_program_type(t, 0));
                if own { self.made(all, t) } else { all }
            }
            Callee::Program(id, of) => self.program_result(e, id, of, args, b),
        }
    }

    /// The program's fn id is given args: its result may hold any reference that its signature ties to one of them,
    /// `fn name(&self) -> &str { "a" }`
    fn program_result(&self, e: &Expr, id: u32, of: Option<Ty>, args: &[(&Expr, Held)], b: &mut Body) -> Held {
        let sig = &self.prog.sigs[id as usize];
        // What it is given, as the types of its parameters tell: `f(&&place)` of an `f(&str)` is given the str
        let args: Vec<(usize, &Expr, Held)> = args.iter().enumerate().map(|(i, (x, h))| {
            let t = sig.params.get(i).copied().filter(|&t| !self.prog.has_param(t));
            (i, *x, self.fit(h.clone(), t))
        }).collect();
        // The region of the i-th parameter's reference, where all that it is given is a borrow of a place of the
        // capture's: what that place itself refers to is not in the capture (`fn src(&self) -> &'a str` of a `Cfg<'a>`)
        let slots = sig.regions.as_ref().filter(|r| r.slots.len() == sig.params.len() + 1).map(|r| r.slots.as_slice());
        // (`&self` of a trait's method, of the type it is called on)
        let pointee = |i: usize| match sig.params.get(i) {
            Some(Ty::Ref(false, t)) if !self.prog.has_param(**t) => Some(**t),
            Some(Ty::Ref(false, Ty::Param(_))) if i == 0 && sig.has_self => of.or_else(|| match self.peek(args.first()?.1)? {
                Ty::Ref(_, t) => Some(*t),
                _ => None,
            }),
            _ => None,
        };
        let elided = (sig.regions.is_none() && sig.ret_from & (1 << 63 | crate::types::OPAQUE_FROM) == 1 << 63).then_some(crate::types::R_ELIDED);
        let borrow = |i: usize, h: &Held| match (pointee(i), slots.and_then(|s| s[i].first().copied()).or(elided)) {
            (Some(t), Some(region)) if !h.any && h.captured.is_empty() && h.local.is_empty()
                && h.from.iter().all(|&f| self.holds_itself(f, t)) => Some(region),
            _ => None,
        };
        // What it may store into: `list.add(&place)`, `this.register(&cell)` of a `&RefCell<..>`
        for (i, x, _) in &args {
            let by_mut = matches!(sig.params.get(*i), Some(Ty::Ref(true, _)));
            let into = self.peek(x).filter(|&t| by_mut || self.leads_to_others(t)).map(|t| if let Ty::Ref(_, t) = t { *t } else { t });
            // (not a `s: &str`, whose lifetime no other parameter names)
            let others = args.iter().filter(|o| o.0 != *i && !self.all_elided(sig, o.0)).fold(Held::default(), |h, o| h.and(&o.2));
            if !others.none() && into.is_some_and(|t| has_refs(self.prog, t, 0)) {
                self.store(x, &self.made(others, into), b);
            }
        }
        let t = self.peek(e);
        let tied: Vec<_> = args.iter().filter(|(i, _, h)| {
            !h.none() && self.ties_result(id, *i) && !(*i == 0 && self.trait_ret_apart_from_self(id)) && (self.bk_ret_from(id, *i) || borrow(*i, h) != Some(crate::types::R_ELIDED))
        }).collect();
        let all = tied.iter().fold(Held::default(), |h, x| h.and(&x.2));
        if all.none() || t.is_some_and(|t| !has_refs(self.prog, t, 0) && !self.keeps_closure(t)) || self.static_result(sig) {
            return Held::default();
        }
        // (`fn names(&self) -> &[&'static str]`: what the names point to is not tied to self)
        let elided = tied.iter().all(|(i, _, h)| borrow(*i, h) == Some(crate::types::R_ELIDED));
        if let (Some(Ty::Ref(_, i)), Some([_, rest @ ..])) = (t, slots.and_then(|s| s.last()).map(Vec::as_slice))
            && !rest.is_empty()
            && rest.iter().all(|&r| matches!(r, crate::types::R_STATIC | crate::types::R_DYN_DEFAULT) || r < crate::types::R_STATIC && elided
                || r == crate::types::R_ELIDED_ADT && self.no_lifetimes(*i, 0))
        {
            return Held::of(Some(*i));
        }
        self.made(all, t)
    }

    /// The result of the program's fn id may borrow from its argument i, as far as its signature tells
    fn ties_result(&self, id: u32, i: usize) -> bool {
        let sig = &self.prog.sigs[id as usize];
        let Some(&t) = sig.params.get(i) else { return true };
        // (its lifetimes are all elided: elision tells)
        let known = sig.ret_from & (1 << 63 | crate::types::OPAQUE_FROM) == 1 << 63;
        self.bk_ret_from(id, i) || !(known && self.all_elided(sig, i) || self.bk_arg_apart(id, i) || self.elided_argument_apart(id, sig, i, t))
    }

    /// The lifetimes in the type of the i-th parameter are all elided
    fn all_elided(&self, sig: &crate::program::FnSig, i: usize) -> bool {
        sig.regions.as_ref().and_then(|r| r.slots.get(i)).is_some_and(|s| s.iter().all(|&c| matches!(c, crate::types::R_ELIDED | crate::types::R_ELIDED_ADT)))
            && sig.params.get(i).is_some_and(|&t| self.no_lifetimes(t, 0) && !self.prog.has_param(t))
    }

    /// What the call of a fn that is named, `idr` of `.map(idr)`, gives for a value of type t that may point into given
    fn named_result(&self, f: &Expr, given: &Held, t: Option<Ty>, b: &Body) -> Held {
        let f = strip_paren(f);
        let Expr::Path(_, p) = f else { return Held::default() };
        let through = p.segs.last().is_some_and(|s| goes_through(&s.name));
        if let Some(v) = ident_of(p).and_then(|n| b.var(n)).map(|i| &b.vars[i]) {
            return v.result.clone().unwrap_or_default().and(&self.made(given.clone(), None));
        }
        // (`.map(Arc::clone)`: a copy of what is in the capture)
        if let (true, Some(Ty::Ref(_, i))) = (p.segs.len() > 1 && p.segs.last().is_some_and(|s| s.name == "clone"), t) {
            return self.out_of(given.clone(), *i);
        }
        // (`Deref::deref`, `Tr::name`: of which impl is not known here)
        let of_a_trait = matches!(p.segs.as_slice(), [.., t, _] if self.names_a_trait(&t.name));
        match self.fn_item(f).filter(|_| !of_a_trait) {
            Some(id) if self.of_the_program(id) => {
                let sig = &self.prog.sigs[id as usize];
                let (known, ret) = (|&t: &Ty| !self.prog.has_param(t), sig.ret);
                let h = self.fit(given.clone(), sig.params.first().copied().filter(known));
                if !self.ties_result(id, 0) || self.static_result(sig) { Held::default() } else { self.made(h, Some(ret).filter(known)) }
            }
            Some(_) if !through => given.clone(),
            _ if is_ctor_path(self.prog, f) => given.clone(),
            _ if !through && matches!(p.segs.as_slice(), [t, _] if matches!(t.name.as_str(), "String" | "str" | "Vec" | "Option" | "Rc" | "Arc" | "Box")) => given.clone(),
            _ => self.made(given.clone(), None),
        }
    }

    /// The method m that a trait of the program's gives the struct sid without an impl of its own: a default one, a
    /// blanket impl's, or that of a bound of the type parameter
    fn by_a_trait(&self, sid: u32, m: &str) -> Option<u32> {
        if !self.in_a_program_trait(m) {
            return None;
        }
        self.prog.applicable_self_default_method(sid, m).or_else(|| self.placeholder_method(sid, m)).filter(|&id| self.of_the_program(id))
    }

    /// The method m of the trait object, or of a supertrait of its trait
    fn of_an_object(&self, object: &str, m: &str) -> Option<u32> {
        if !self.in_a_program_trait(m) {
            return None;
        }
        self.prog.dyn_methods(super::p1_expr::dyn_base(object)).into_iter().find(|&d| self.prog.sigs[d as usize].has_self && self.prog.names[d as usize].rsplit("::").next() == Some(m))
    }

    /// A trait of the program's has a method m
    fn in_a_program_trait(&self, m: &str) -> bool {
        let prog = self.prog;
        if prog.builtin_named(m) {
            return !prog.user_trait_methods(m).is_empty();
        }
        prog.user_traits.iter().filter_map(|tr| prog.traits.get(tr)).flatten().any(|&d| prog.names[d as usize].rsplit("::").next() == Some(m))
    }

    /// `Deref` of `Deref::deref`
    fn names_a_trait(&self, n: &str) -> bool {
        self.lookup(n).is_none() && (self.prog.traits.contains_key(n) || goes_through(&n.to_lowercase()) || matches!(n, "AsRef" | "DerefMut" | "Into"))
    }

    fn of_the_program(&self, id: u32) -> bool {
        self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from)
    }

    fn names_a_program_type(&self, t: Ty, depth: u32) -> bool {
        match t {
            Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.names_a_program_type(*i, depth),
            Ty::Struct(sid) => {
                !self.prog.is_prelude_struct(sid) && !self.prog.is_tuple(sid) || depth < 8 && self.prog.structs[sid as usize].args.iter().any(|&a| self.names_a_program_type(a, depth + 1))
            }
            _ => false,
        }
    }

    /// Whether a value of type t may hold a closure of the body. A `&dyn Tr` of one would point to the body's own
    fn keeps_closure(&self, t: Ty) -> bool {
        self.keeps(t, &mut Default::default())
    }

    /// keeps_closure of a part of the type. seen: the structs already looked at
    fn keeps(&self, t: Ty, seen: &mut FxSet<u32>) -> bool {
        match t {
            Ty::Ref(_, Ty::Dyn(_)) => false,
            Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.keeps(*i, seen),
            Ty::Struct(sid) if !self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid)) => {
                if !seen.insert(sid) {
                    return false;
                }
                let st = &self.prog.structs[sid as usize];
                st.args.iter().any(|&a| self.keeps(a, seen))
                    || !self.prog.is_prelude_struct(sid) && st.fields.iter().chain(st.variants.iter().flat_map(|v| &v.fields)).any(|f| self.keeps(f.1, seen))
            }
            _ => !borrowck::holds_no_closure(self.prog, t),
        }
    }

    pub(crate) fn no_lifetimes(&self, t: Ty, depth: u32) -> bool {
        match t {
            Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.no_lifetimes(*i, depth),
            Ty::Struct(sid) => {
                self.prog.adt_regions.get(&self.prog.base_of(sid)).is_none_or(|r| r.lts.is_empty())
                    && depth < 8 && self.prog.structs[sid as usize].args.iter().all(|&a| self.no_lifetimes(a, depth + 1))
            }
            _ => true,
        }
    }

    /// A place of the capture of type t holds a `to`: a `&to` may point into it. What a `&mut` in it points to is
    /// borrowed as the place is
    fn holds_itself(&self, t: Ty, to: Ty) -> bool {
        self.holds(t, to, true, &mut vec![])
    }

    /// A place of type t holds a `to` itself, not behind a reference (but a `&mut` for unique)
    fn holds(&self, t: Ty, to: Ty, unique: bool, seen: &mut Vec<u32>) -> bool {
        if let Ty::Dyn(n) = to
            && t != to
            && self.prog.implements(t, crate::types::dyn_autos(n).0)
        {
            return true;
        }
        let text = matches!(to, Ty::Str | Ty::Slice(Ty::U8));
        match (t, to) {
            _ if t == to => true,
            // (a slice of what it holds: `&v[..]`)
            (_, Ty::Slice(i)) if self.holds(t, *i, unique, &mut vec![]) => true,
            (Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i), _) => text && matches!(i, Ty::U8) || self.holds(*i, to, unique, seen),
            (Ty::Ref(true, i), _) => unique && self.holds(*i, to, unique, seen),
            (Ty::Str, _) => text,
            (Ty::Struct(sid), _) => {
                if seen.contains(&sid) {
                    return false;
                }
                seen.push(sid);
                let st = &self.prog.structs[sid as usize];
                if self.prog.is_prelude_struct(sid) {
                    let name = crate::prelude::unrenamed(self.std_struct_name(sid));
                    // (an iterator points to its items; a guard is borrowed for what it derefs to)
                    if is_view(self.prog, sid) && !matches!(name, "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "Ref" | "RefMut" | "PeekMut") {
                        return false;
                    }
                    let bytes = matches!(name, "Vec" | "VecDeque" | "BinaryHeap" | "Cow") && st.args.iter().any(|a| matches!(a, Ty::U8));
                    let own_text = matches!(name, "String" | "PathBuf" | "OsString" | "CString" | "__CowStr");
                    return text && (own_text || bytes) || st.args.iter().any(|&a| self.holds(a, to, unique, seen));
                }
                if st.fields.iter().chain(st.variants.iter().flat_map(|v| &v.fields)).any(|f| self.holds(f.1, to, unique, seen)) {
                    return true;
                }
                // (what its own `Deref` and `Index` give)
                let index = self.prog.std_method(sid, "index").map(|id| self.prog.sigs[id as usize].ret);
                self.deref_target(sid).is_some_and(|i| self.holds(i, to, unique, seen))
                    || index.is_some_and(|i| self.prog.has_param(i) || self.holds(self.strip_refs(i), to, unique, seen))
            }
            _ => false,
        }
    }
}
