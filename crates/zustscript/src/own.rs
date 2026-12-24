//! Ownership for the Rust that `@wasm` functions are lowered to: what is Copy, and where a value that is not Copy
//! (an array, or a record or enum that holds one) can be moved instead of cloned.
//!
//! zustscript's values are immutable, so any sharing is safe in the language; the question is only how to say it in
//! Rust without copying. The lowering (lower.rs) decides by three facts:
//!
//! 1. Copy ([`is_copy`]): a record or enum whose fields are all Copy is `#[derive(Copy)]` and passed by value, as
//!    before; everything else is tracked.
//! 2. Last uses ([`liveness`]): a use of a local after which the local is dead. Only there can a value the function
//!    owns be moved (into a result, a field, an owned parameter, `push`, `into_iter`); elsewhere it is cloned. The
//!    analysis runs backward over the structured body (loops to a fixed point), on bindings rather than names, so
//!    shadowing is exact. It is conservative where Rust's borrows would otherwise meet a move:
//!    - a use inside a closure is never a last use (the closure runs many times, and captures by reference);
//!    - a local used by two operands of one call / method / record / array / operator is moved by neither (one of
//!      them may borrow it while the other moves it: `f(&xs, g(xs))`);
//!    - in the arms of a `match` and the body of a `for` that iterate a local by reference, that local is frozen (no
//!      last use), and if they assign it, the scrutinee / iterable is cloned first ([`Live::clone_root`]).
//! 3. Parameter modes and borrowed results: a fixed point in lower.rs over the call graph (see there).
//!
//! The Rust is then checked again by zustc's borrow checker, so a mistake here is a compile error, not unsafety.

use crate::ast::*;
use crate::check::{Info, Ty};
use std::collections::{HashMap, HashSet};

/// Is a value of type `t` Copy in the lowered Rust (scalars, and records / enums / tuples of them)
pub fn is_copy(t: &Ty, info: &Info) -> bool {
    copy_rec(t, info, &HashMap::new(), &mut vec![])
}

fn copy_rec(t: &Ty, info: &Info, bindings: &HashMap<&str, bool>, seen: &mut Vec<String>) -> bool {
    match t {
        Ty::Array(_) | Ty::Typed(_) | Ty::Str | Ty::Jsx | Ty::Fn(..) => false,
        Ty::Param(p) => bindings.get(p.as_str()).copied().unwrap_or(true),
        Ty::Tuple(ts) => ts.iter().all(|t| copy_rec(t, info, bindings, seen)),
        Ty::Named(n, targs) => {
            if seen.contains(n) {
                return false;
            }
            let (params, fields): (&[String], Vec<&Ty>) = if let Some(r) = info.records.get(n) {
                (&r.params, r.fields.iter().map(|f| &f.1).collect())
            } else if let Some(e) = info.enums.get(n) {
                (&e.params, e.variants.iter().flat_map(|v| v.1.iter()).collect())
            } else if n == "Map" || n == "Set" {
                // (the built-in collections: they own their entries)
                return false;
            } else {
                return true;
            };
            // Resolve arguments in the caller before entering this declaration. Wrap<Wrap<T>>
            // is finite; reaching the same declaration through its fields is a layout cycle.
            let field_bindings = params.iter().map(String::as_str)
                .zip(targs.iter().map(|t| copy_rec(t, info, bindings, seen))).collect();
            seen.push(n.clone());
            let ok = fields.iter().all(|f| copy_rec(f, info, &field_bindings, seen));
            seen.pop();
            ok
        }
        _ => true,
    }
}

/// The facts of one function body (see the module comment)
#[derive(Default, Debug)]
pub struct Live {
    /// uses of a local (`EK::Var` ids) after which it is dead
    pub last: HashSet<Id>,
    /// `match` expressions whose scrutinee's root local is dead after the match and unused in its arms: the
    /// patterns can bind by move
    pub match_move: HashSet<Id>,
    /// `match` / `for` expressions whose arms / body assign the root local of the scrutinee / iterable: it is
    /// cloned before, so the loop does not borrow what it reassigns
    pub clone_root: HashSet<Id>,
    /// the expressions that contain an assignment (most do not: a check that a later operand assigns what an
    /// earlier one borrows can skip them)
    pub assigns_in: HashSet<Id>,
}

/// The key of a binding site: (the id of the expression that scopes it, the name)
type Key = (Id, String);
/// (a key for the function's parameters)
const PARAM: Id = Id::MAX;

/// Computes [`Live`] for a body whose parameters are `params`; `copy(id)`: expression `id` is of a Copy type (a
/// `match` on a Copy value borrows nothing)
pub fn liveness(params: &[String], body: &Expr, copy: &dyn Fn(Id) -> bool) -> Live {
    let mut r = Resolve { scopes: vec![HashMap::new()], binds: HashMap::new(), uses: HashMap::new(), depth: vec![], closures: 0 };
    for p in params {
        r.bind((PARAM, p.clone()));
    }
    r.expr(body);
    let mut lv = Lv { r: &r, copy, out: Live::default(), record: true, frozen: vec![], closure: 0, loops: vec![], memo: Default::default() };
    let mut live = HashSet::new();
    lv.expr(body, &mut live);
    fn mark(e: &Expr, out: &mut HashSet<Id>) -> bool {
        let mut any = matches!(e.kind, EK::Assign(..));
        for c in children(e) {
            any |= mark(c, out);
        }
        if any {
            out.insert(e.id);
        }
        any
    }
    mark(body, &mut lv.out.assigns_in);
    lv.out
}

/// Resolves each use (`EK::Var` id, and the `EK::Assign` id for its target) to a binding number
struct Resolve {
    scopes: Vec<HashMap<String, usize>>,
    binds: HashMap<Key, usize>,
    uses: HashMap<Id, usize>,
    /// how many closures enclose each binding
    depth: Vec<usize>,
    closures: usize,
}

impl Resolve {
    fn bind(&mut self, k: Key) {
        let b = self.depth.len();
        self.depth.push(self.closures);
        self.scopes.last_mut().unwrap().insert(k.1.clone(), b);
        self.binds.insert(k, b);
    }

    fn lookup(&self, n: &str) -> Option<usize> {
        self.scopes.iter().rev().find_map(|s| s.get(n).copied())
    }

    fn pat(&mut self, p: &Pat, scope: Id) {
        for n in pat_names(p) {
            self.bind((scope, n));
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            EK::Var(n) => {
                if let Some(b) = self.lookup(n) {
                    self.uses.insert(e.id, b);
                }
            }
            EK::Assign(n, x) => {
                self.expr(x);
                if let Some(b) = self.lookup(n) {
                    self.uses.insert(e.id, b);
                }
            }
            EK::Block(stmts, tail) => {
                self.scopes.push(HashMap::new());
                for st in stmts {
                    match st {
                        Stmt::Let(p, _, x) => {
                            self.expr(x);
                            self.pat(p, x.id);
                        }
                        Stmt::LetMut(n, _, x) => {
                            self.expr(x);
                            self.bind((x.id, n.clone()));
                        }
                        Stmt::Expr(x) => self.expr(x),
                    }
                }
                if let Some(t) = tail {
                    self.expr(t);
                }
                self.scopes.pop();
            }
            EK::Match(sc, arms) => {
                self.expr(sc);
                for a in arms {
                    self.scopes.push(HashMap::new());
                    self.pat(&a.pat, a.body.id);
                    if let Some(g) = &a.guard {
                        self.expr(g);
                    }
                    self.expr(&a.body);
                    self.scopes.pop();
                }
            }
            EK::For(x, it, body) => {
                self.expr(it);
                self.scopes.push(HashMap::new());
                self.bind((e.id, x.clone()));
                self.expr(body);
                self.scopes.pop();
            }
            EK::Closure(ps, body) => {
                self.closures += 1;
                self.scopes.push(HashMap::new());
                for (p, _) in ps {
                    self.bind((e.id, p.clone()));
                }
                self.expr(body);
                self.scopes.pop();
                self.closures -= 1;
            }
            // (a handler arm is a function the operation calls: its own bindings are one level deeper, as a closure's)
            EK::Handle(body, arms) => {
                self.expr(body);
                for a in arms {
                    self.closures += 1;
                    self.scopes.push(HashMap::new());
                    for p in &a.pats {
                        self.pat(p, a.body.id);
                    }
                    self.bind((a.body.id, a.k.clone()));
                    self.expr(&a.body);
                    self.scopes.pop();
                    self.closures -= 1;
                }
            }
            _ => {
                for c in children(e) {
                    self.expr(c);
                }
            }
        }
    }
}

/// The local names an expression reads and the ones it assigns (by name: conservative across shadowing)
pub fn names(e: &Expr, reads: &mut HashSet<String>, assigns: &mut HashSet<String>) {
    match &e.kind {
        EK::Var(n) => {
            reads.insert(n.clone());
        }
        EK::Assign(n, x) => {
            assigns.insert(n.clone());
            names(x, reads, assigns);
        }
        _ => {
            for c in children(e) {
                names(c, reads, assigns);
            }
        }
    }
}

fn jsx_children(j: &Jsx) -> Vec<&Expr> {
    j.attrs
        .iter()
        .map(|a| &a.1)
        .chain(j.children.iter().filter_map(|c| match c {
            JsxChild::Expr(e) => Some(e),
            JsxChild::Text(_) => None,
        }))
        .collect()
}

/// The names a pattern binds
pub fn pat_names(p: &Pat) -> Vec<String> {
    let mut out = vec![];
    fn go(p: &Pat, out: &mut Vec<String>) {
        match p {
            Pat::Bind(n, _) => out.push(n.clone()),
            Pat::Tuple(ps) | Pat::Variant(_, _, ps, _) => ps.iter().for_each(|p| go(p, out)),
            Pat::Record(_, fs, _, _) => fs.iter().for_each(|f| go(&f.1, out)),
            // (each alternative binds the same names)
            Pat::Or(alts) => alts.iter().take(1).for_each(|p| go(p, out)),
            Pat::Wild | Pat::Lit(..) => {}
        }
    }
    go(p, &mut out);
    out
}

/// Is the `base` of a record literal evaluated before its fields in Rust too, as it is written: when it does something,
/// or a field does. (Else it is read last, which leaves its other fields to move from it)
pub fn base_first(fs: &[(String, Expr)], base: &Expr) -> bool {
    fn place(e: &Expr) -> bool {
        match &e.kind {
            EK::Var(_) => true,
            EK::Field(x, _) => place(x),
            _ => false,
        }
    }
    fn assigns(e: &Expr) -> bool {
        // (not by [`children`], which asks this of each record in it)
        matches!(e.kind, EK::Assign(..)) || crate::check::subexprs(e).into_iter().any(assigns)
    }
    !place(base) || fs.iter().any(|f| assigns(&f.1))
}

/// The parts of a record literal, in evaluation order
fn record_parts<'e>(fs: &'e [(String, Expr)], base: Option<&'e Expr>) -> Vec<&'e Expr> {
    let vs = fs.iter().map(|f| &f.1);
    match base {
        Some(b) if base_first(fs, b) => std::iter::once(b).chain(vs).collect(),
        b => vs.chain(b).collect(),
    }
}

/// The operands of an expression, in evaluation order (for the kinds without bindings or control flow)
fn children(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        EK::Call(f, args) => std::iter::once(&**f).chain(args).collect(),
        EK::Method(r, _, args) => std::iter::once(&**r).chain(args).collect(),
        EK::Field(x, _) | EK::Un(_, x) | EK::Cast(x, _) | EK::Await(x) | EK::Async(x) | EK::Try(x) => vec![x],
        EK::Bin(_, l, r) | EK::Index(l, r) => vec![l, r],
        EK::Record(_, fs, base) => record_parts(fs, base.as_deref()),
        EK::Array(xs) | EK::Tuple(xs) | EK::Perform(_, _, xs) | EK::Interp(_, xs) => xs.iter().collect(),
        EK::If(c, t, el) => std::iter::once(&**c).chain(std::iter::once(&**t)).chain(el.as_deref()).collect(),
        EK::While(c, b) => vec![c, b],
        EK::Loop(b) => vec![b],
        EK::Return(x) => x.as_deref().into_iter().collect(),
        EK::Assign(_, x) => vec![x],
        EK::SetAt(a, i, v) => vec![i, v, a],
        EK::Match(sc, arms) => std::iter::once(&**sc).chain(arms.iter().flat_map(|a| a.guard.iter().chain(std::iter::once(&a.body)))).collect(),
        EK::For(_, it, b) => vec![it, b],
        EK::Closure(_, b) => vec![b],
        EK::Block(stmts, tail) => stmts
            .iter()
            .map(|s| match s {
                Stmt::Let(_, _, x) | Stmt::LetMut(_, _, x) | Stmt::Expr(x) => x,
            })
            .chain(tail.as_deref())
            .collect(),
        EK::Handle(b, arms) => std::iter::once(&**b).chain(arms.iter().map(|a| &a.body)).collect(),
        // (a JSX element's attribute values and expression children are evaluated as well)
        EK::Jsx(j) => jsx_children(j),
        EK::Lit(_) | EK::Var(_) | EK::Path(..) | EK::Break | EK::Continue => vec![],
    }
}

struct Lv<'a> {
    r: &'a Resolve,
    copy: &'a dyn Fn(Id) -> bool,
    out: Live,
    /// false while a loop iterates to its fixed point (only the final pass records)
    record: bool,
    frozen: Vec<usize>,
    closure: usize,
    /// (live at the loop's head, live after the loop)
    loops: Vec<(HashSet<usize>, HashSet<usize>)>,
    /// [`Lv::used`] of each expression, computed once (it is asked for at every operator of a nested chain)
    memo: std::cell::RefCell<HashMap<Id, std::rc::Rc<(HashSet<usize>, HashSet<usize>)>>>,
}

impl Lv<'_> {
    /// The bindings used (read or assigned) in `e`: (reads, assigns)
    fn used(&self, e: &Expr, reads: &mut HashSet<usize>, assigns: &mut HashSet<usize>) {
        let s = self.sets(e);
        reads.extend(s.0.iter().copied());
        assigns.extend(s.1.iter().copied());
    }

    fn sets(&self, e: &Expr) -> std::rc::Rc<(HashSet<usize>, HashSet<usize>)> {
        if let Some(s) = self.memo.borrow().get(&e.id) {
            return s.clone();
        }
        let (mut reads, mut assigns) = (HashSet::new(), HashSet::new());
        match &e.kind {
            EK::Var(_) => {
                if let Some(b) = self.r.uses.get(&e.id) {
                    reads.insert(*b);
                }
            }
            EK::Assign(_, x) => {
                if let Some(b) = self.r.uses.get(&e.id) {
                    assigns.insert(*b);
                }
                self.used(x, &mut reads, &mut assigns);
            }
            _ => {
                for c in children(e) {
                    self.used(c, &mut reads, &mut assigns);
                }
            }
        }
        let s = std::rc::Rc::new((reads, assigns));
        self.memo.borrow_mut().insert(e.id, s.clone());
        s
    }

    fn binding_of(&self, e: &Expr) -> Option<usize> {
        let mut x = e;
        loop {
            match &x.kind {
                EK::Var(_) => return self.r.uses.get(&x.id).copied(),
                EK::Field(y, _) | EK::Index(y, _) => x = y,
                _ => return None,
            }
        }
    }

    /// Operands evaluated left to right (`live` is what is live after the last one). A local read by two of them is
    /// frozen in all of them
    fn operands(&mut self, xs: &[&Expr], live: &mut HashSet<usize>) {
        let mut shared = vec![];
        if xs.len() > 1 {
            let mut seen: HashMap<usize, usize> = HashMap::new();
            for x in xs {
                let mut r = HashSet::new();
                self.used(x, &mut r, &mut HashSet::new());
                for b in r {
                    *seen.entry(b).or_default() += 1;
                }
            }
            shared = seen.into_iter().filter(|(_, n)| *n > 1).map(|(b, _)| b).collect();
        }
        let n = self.frozen.len();
        self.frozen.extend(shared);
        for x in xs.iter().rev() {
            self.expr(x, live);
        }
        self.frozen.truncate(n);
    }

    fn kill_pat(&self, p: &Pat, scope: Id, live: &mut HashSet<usize>) {
        for n in pat_names(p) {
            if let Some(b) = self.r.binds.get(&(scope, n)) {
                live.remove(b);
            }
        }
    }

    /// `live`: on entry what is live after `e`, on return what is live before it
    fn expr(&mut self, e: &Expr, live: &mut HashSet<usize>) {
        match &e.kind {
            EK::Var(_) => {
                if let Some(&b) = self.r.uses.get(&e.id) {
                    // (a local captured from outside a closure is never moved inside it; the closure's own are)
                    if self.record && self.r.depth[b] == self.closure && !live.contains(&b) && !self.frozen.contains(&b) {
                        self.out.last.insert(e.id);
                    }
                    live.insert(b);
                }
            }
            EK::Assign(_, x) => {
                if let Some(b) = self.r.uses.get(&e.id) {
                    live.remove(b);
                }
                self.expr(x, live);
            }
            // (nothing after it runs: only the value is live)
            EK::Return(x) => {
                live.clear();
                if let Some(x) = x {
                    self.expr(x, live);
                }
            }
            EK::Loop(body) => {
                // (left only by a `break`, which finds `after` live)
                let after = live.clone();
                let head = self.fixpoint(&after, |lv, h| {
                    let mut l = h.clone();
                    lv.expr(body, &mut l);
                    l
                });
                self.loops.push((head.clone(), after));
                let mut l = head;
                self.expr(body, &mut l);
                self.loops.pop();
                *live = l;
            }
            EK::Break => {
                if let Some((_, after)) = self.loops.last() {
                    *live = after.clone();
                }
            }
            EK::Continue => {
                if let Some((head, _)) = self.loops.last() {
                    *live = head.clone();
                }
            }
            EK::If(c, t, el) => {
                let mut other = live.clone();
                self.expr(t, live);
                if let Some(el) = el {
                    self.expr(el, &mut other);
                }
                live.extend(other);
                self.expr(c, live);
            }
            EK::Match(sc, arms) => {
                let after = live.clone();
                let root = self.binding_of(sc);
                let (mut reads, mut assigns) = (HashSet::new(), HashSet::new());
                for a in arms {
                    if let Some(g) = &a.guard {
                        self.used(g, &mut reads, &mut assigns);
                    }
                    self.used(&a.body, &mut reads, &mut assigns);
                }
                // (the locals the scrutinee reads: it may borrow from any of them, also through a call that returns
                // a borrow, `match pick(t) { .. }`)
                let mut sc_reads = HashSet::new();
                self.used(sc, &mut sc_reads, &mut HashSet::new());
                let mut frozen = vec![];
                if (self.copy)(sc.id) {
                    // (a Copy value: the patterns copy, nothing is borrowed)
                } else if sc_reads.iter().any(|b| assigns.contains(b)) {
                    // (checked first: a scrutinee that cannot be moved, `xs[0]`, would otherwise be borrowed across the
                    // assignment; lowering takes a value of it, moved when it can be)
                    if self.record {
                        self.out.clone_root.insert(e.id);
                    }
                } else if let Some(r) = root
                    && !after.contains(&r)
                    && !reads.contains(&r)
                {
                    if self.record {
                        self.out.match_move.insert(e.id);
                    }
                } else {
                    frozen.extend(sc_reads);
                }
                let n = self.frozen.len();
                self.frozen.extend(frozen);
                // (last arm first: a guard that fails goes on to the arms after it, their guards included, so what
                // is live after it is its body's and theirs)
                let mut acc: HashSet<usize> = HashSet::new();
                for a in arms.iter().rev() {
                    let mut l = after.clone();
                    self.expr(&a.body, &mut l);
                    if let Some(g) = &a.guard {
                        l.extend(acc.iter().copied());
                        // (a guard runs before the arm is taken: Rust does not let it move what the pattern binds)
                        let binds: Vec<usize> = pat_names(&a.pat).into_iter().filter_map(|n| self.r.binds.get(&(a.body.id, n)).copied()).collect();
                        let n = self.frozen.len();
                        self.frozen.extend(binds);
                        self.expr(g, &mut l);
                        self.frozen.truncate(n);
                    }
                    self.kill_pat(&a.pat, a.body.id, &mut l);
                    acc.extend(l);
                }
                self.frozen.truncate(n);
                *live = acc;
                self.expr(sc, live);
            }
            EK::Block(stmts, tail) => {
                if let Some(t) = tail {
                    self.expr(t, live);
                }
                for st in stmts.iter().rev() {
                    match st {
                        Stmt::Let(p, _, x) => {
                            self.kill_pat(p, x.id, live);
                            self.expr(x, live);
                        }
                        Stmt::LetMut(n, _, x) => {
                            if let Some(b) = self.r.binds.get(&(x.id, n.clone())) {
                                live.remove(b);
                            }
                            self.expr(x, live);
                        }
                        Stmt::Expr(x) => self.expr(x, live),
                    }
                }
            }
            EK::While(c, body) => {
                let after = live.clone();
                let head = self.fixpoint(&after, |lv, h| {
                    let mut l = h.clone();
                    lv.expr(body, &mut l);
                    l.extend(after.iter().copied());
                    lv.expr(c, &mut l);
                    l
                });
                // (the final pass, recording)
                self.loops.push((head.clone(), after.clone()));
                let mut l = head;
                self.expr(body, &mut l);
                l.extend(after.iter().copied());
                self.expr(c, &mut l);
                self.loops.pop();
                *live = l;
            }
            EK::For(x, it, body) => {
                let after = live.clone();
                let xb = self.r.binds.get(&(e.id, x.clone())).copied();
                let head = self.fixpoint(&after, |lv, h| {
                    let mut l = h.clone();
                    lv.expr(body, &mut l);
                    if let Some(xb) = xb {
                        l.remove(&xb);
                    }
                    l.extend(after.iter().copied());
                    l
                });
                // (the iterable may borrow from any local it reads, also through a call that returns a borrow. If
                // the body assigns one of them, the loop iterates a copy (or takes the array, if it is dead);
                // otherwise they are frozen in the body)
                let mut it_reads = HashSet::new();
                self.used(it, &mut it_reads, &mut HashSet::new());
                let (mut reads, mut assigns) = (HashSet::new(), HashSet::new());
                self.used(body, &mut reads, &mut assigns);
                let mut frozen = vec![];
                if it_reads.iter().any(|b| assigns.contains(b)) {
                    if self.record {
                        self.out.clone_root.insert(e.id);
                    }
                } else {
                    frozen.extend(it_reads);
                }
                self.loops.push((head.clone(), after.clone()));
                let n = self.frozen.len();
                self.frozen.extend(frozen);
                let mut l = head.clone();
                self.expr(body, &mut l);
                self.frozen.truncate(n);
                self.loops.pop();
                let mut l = head;
                self.expr(it, &mut l);
                *live = l;
            }
            EK::Closure(_, body) => {
                // (its uses happen while the call that takes it runs: they are live at the closure, never last)
                self.closure += 1;
                let mut l = live.clone();
                self.expr(body, &mut l);
                self.closure -= 1;
                live.extend(l);
            }
            // (the callee too: it may be an expression, `(if c { f } else { g })(x)`)
            EK::Call(f, args) => self.operands(&std::iter::once(&**f).chain(args).collect::<Vec<_>>(), live),
            // (the emitted JS evaluates a JSX element's parts in its own order (`key` after the props): as operands, a
            // local read by two of them is moved by none, whatever the order)
            EK::Jsx(j) => self.operands(&jsx_children(j), live),
            // (a handler's arms run once per operation, maybe many times: like a closure, a local from outside is
            // never moved in them; the body runs while they can)
            EK::Handle(body, arms) => {
                // (the arms are alternatives: each from what is live after the handle, then joined)
                self.closure += 1;
                let mut acc = live.clone();
                for a in arms {
                    let mut l = live.clone();
                    self.expr(&a.body, &mut l);
                    acc.extend(l);
                }
                self.closure -= 1;
                // (an arm that does not resume leaves the body at any operation: what is read after the handle, or in
                // an arm, may be read next, though the body would assign it first. It is live all through the body and before it)
                let n = self.frozen.len();
                self.frozen.extend(acc.iter().copied());
                *live = acc.clone();
                self.expr(body, live);
                self.frozen.truncate(n);
                live.extend(acc);
            }
            EK::Method(r, _, args) => self.operands(&std::iter::once(&**r).chain(args).collect::<Vec<_>>(), live),
            EK::Bin(op, a, b) if *op == "&&" || *op == "||" => {
                // (the right operand may not run: what is live before it joins what is live after the operator)
                let mut shared = HashSet::new();
                let (mut ra, mut rb) = (HashSet::new(), HashSet::new());
                self.used(a, &mut ra, &mut HashSet::new());
                self.used(b, &mut rb, &mut HashSet::new());
                shared.extend(ra.intersection(&rb).copied());
                let n = self.frozen.len();
                self.frozen.extend(shared);
                let mut l = live.clone();
                self.expr(b, &mut l);
                live.extend(l);
                self.expr(a, live);
                self.frozen.truncate(n);
            }
            EK::Bin(_, a, b) | EK::Index(a, b) => self.operands(&[a, b], live),
            EK::SetAt(a, i, v) => self.operands(&[i, v, a], live),
            EK::Record(_, fs, base) => self.operands(&record_parts(fs, base.as_deref()), live),
            EK::Array(xs) | EK::Tuple(xs) | EK::Interp(_, xs) => self.operands(&xs.iter().collect::<Vec<_>>(), live),
            _ => {
                for c in children(e).into_iter().rev() {
                    self.expr(c, live);
                }
            }
        }
    }

    /// Iterates `step` (what is live at the loop's head, from a guess of it) from `after` to its fixed point, without
    /// recording
    fn fixpoint(&mut self, after: &HashSet<usize>, step: impl Fn(&mut Self, &HashSet<usize>) -> HashSet<usize>) -> HashSet<usize> {
        let saved = self.record;
        self.record = false;
        let mut h = after.clone();
        loop {
            self.loops.push((h.clone(), after.clone()));
            let n = step(self, &h);
            self.loops.pop();
            if n == h {
                break;
            }
            h = n;
        }
        self.record = saved;
        h
    }
}

/// `a = a.push(f(a[i]))`, `m = m.insert(k, f(m.get(k)))`: the old collection is dead after the change (the local is
/// assigned its result), and the arguments use it only through methods that read it and keep nothing of it
/// ([`reads`]). They are all evaluated before the change, so it can be made in place. The arguments cannot assign the
/// local or declare another of its name (a name there could be either).
///
/// The Rust lowering's rule; the JS layer's is [`inplace_changes`]
pub fn assigned_change<'e>(e: &'e Expr, info: &Info) -> Option<&'e Expr> {
    let EK::Assign(n, x) = &e.kind else { return None };
    let EK::Method(r, _, args) = &x.kind else { return None };
    fn only_reads(e: &Expr, name: &str, info: &Info) -> bool {
        let is = |x: &Expr| matches!(&x.kind, EK::Var(n) if n == name);
        let shadows = |p: &Pat| pat_names(p).iter().any(|n| n == name);
        match &e.kind {
            EK::Async(_) | EK::Handle(..) => false,
            EK::Var(_) => !is(e),
            EK::Assign(n, _) if n == name => false,
            EK::For(n, ..) if n == name => false,
            EK::Closure(ps, _) if ps.iter().any(|p| p.0 == name) => false,
            EK::Match(_, arms) if arms.iter().any(|a| shadows(&a.pat)) => false,
            EK::Block(stmts, _)
                if stmts.iter().any(|s| match s {
                    Stmt::Let(p, ..) => shadows(p),
                    Stmt::LetMut(n, ..) => n == name,
                    Stmt::Expr(_) => false,
                }) =>
            {
                false
            }
            EK::Method(r, _, a) if is(r) && reads(e, info) => a.iter().all(|x| only_reads(x, name, info)),
            EK::Index(x, i) if is(x) => only_reads(i, name, info),
            _ => children(e).into_iter().all(|c| only_reads(c, name, info)),
        }
    }
    (changes(x, info) && matches!(&r.kind, EK::Var(m) if m == n) && args.iter().all(|a| only_reads(a, n, info))).then_some(x)
}

/// A method that gives a new array / Map / Set made from its receiver with something added or removed: the ones that
/// can change the receiver in place when no one else sees it
fn changes(e: &Expr, info: &Info) -> bool {
    use crate::check::{Builtin as B, On};
    matches!(info.builtin.get(&e.id), Some(B::Push | B::Concat | B::Std(On::Map | On::Set, "insert" | "remove")))
}

/// A method that reads its receiver (an array, a Map or a Set) and keeps nothing of it: its result is a new value, or
/// an element
fn reads(e: &Expr, info: &Info) -> bool {
    use crate::check::{Builtin as B, On};
    matches!(
        info.builtin.get(&e.id),
        Some(B::Len | B::Map | B::Filter | B::Fold | B::Any | B::All | B::Push | B::Concat | B::Join | B::Std(On::Array | On::Map | On::Set, _))
    )
}

/// Something that holds an array, a Map or a Set: a local, or a field of the record / tuple in a local
type Place = (usize, Option<String>);

/// The JS layer's `push` / `concat` / `insert` / `remove` calls that can change the collection in place
/// (`(acc.push(x), acc)` instead of `[...acc, x]`).
///
/// JS's arrays are shared by reference, so "no one else can see it" is the whole question. It is answered for a
/// *place*: a `let mut` local, the accumulator of a `fold` whose function is written there, or a field of a record or
/// tuple in one of these. A place qualifies when
/// - every value it is given is new: a literal, `range(..)`, the result of a method that makes one. For a field: a
///   record or tuple written there, whose field is new or the place's own, `S { ...s, items: s.items.push(x) }` (not a
///   parameter or a call's result, which someone else may hold);
/// - every use reads it without keeping it ([`reads`], an index, a `for`, an operator), or is its last use (then it may
///   go anywhere: it is dead here).
///
/// The change itself is made where the old value is dead: at the local's last use, or as the value the local is given
/// next (`a = a.push(a[0])`, the result of the fold's function), when nothing evaluated after it, and no operand
/// waiting beside it, reads the place, and nothing evaluated after it can leave before the value is given.
///
/// A mutable local cannot be captured by a closure. An accumulator can, and a closure that outlives the change would
/// see it, so one that is captured does not qualify (nor does a field used in a handler's arm).
///
/// A local with an element assigned (`a[i] = v`) is different: the assignment is always in place, so its cost never
/// depends on what the rest of the function does. The array is made the local's own instead ([`Flow`]): copied when it
/// is given one that someone else may hold, and where a use keeps it while the local goes on.
pub fn inplace_changes(params: &[String], body: &Expr, info: &Info, only_read: &HashMap<String, Vec<bool>>) -> Places {
    let mut r = Resolve { scopes: vec![HashMap::new()], binds: HashMap::new(), uses: HashMap::new(), depth: vec![], closures: 0 };
    for p in params {
        r.bind((PARAM, p.clone()));
    }
    r.expr(body);
    let mut c = InPlace { live: liveness(params, body, &|_| false), r, info, values: HashMap::new(), accs: HashSet::new(), ok: HashSet::new(), carried: HashSet::new(), out: HashSet::new(), set: HashSet::new(), lets: vec![], handles: false, in_arms: HashSet::new() };
    c.arms(body);
    c.values_of(body, &[]);
    c.places();
    c.uses(body, true, 0);
    let mut copies = c.copies(body, only_read);
    c.last_uses(body);
    c.next_values();
    c.changed_as_is(body, &mut copies);
    Places { inplace: c.out, copies }
}

/// What the JS layer changes in place and what it copies
pub struct Places {
    /// the `push` / `concat` / `insert` / `remove` calls made in place
    pub inplace: HashSet<Id>,
    /// the expressions whose value (an array) is copied: see [`inplace_changes`] on `a[i] = v`
    pub copies: HashSet<Id>,
}

struct InPlace<'e> {
    live: Live,
    r: Resolve,
    info: &'e Info,
    /// the values each local is given; the flag: an operand beside the assignment holds the old one
    values: HashMap<usize, Vec<(&'e Expr, bool)>>,
    /// the locals that are a fold's accumulator
    accs: HashSet<usize>,
    ok: HashSet<Place>,
    /// the uses that hand a place on to the local's next value (`..s`, `s.items` as the field `items`)
    carried: HashSet<(Id, Place)>,
    out: HashSet<Id>,
    /// the locals with an element assigned: each owns its array
    set: HashSet<usize>,
    /// the immutable locals and their values
    lets: Vec<(usize, &'e Expr)>,
    /// the function has a handler
    handles: bool,
    /// the locals the arms of one assign
    in_arms: HashSet<usize>,
}

/// Can evaluating `e` itself run a handler's arm (or, in an arm, go on with the handled body): an operation, or a call
/// of a function
fn runs(e: &Expr, info: &Info) -> bool {
    use crate::check::Callee;
    match &e.kind {
        EK::Perform(..) => true,
        EK::Call(f, _) => !matches!(info.callee.get(&f.id), Some(Callee::Variant(_) | Callee::Range | Callee::TypedCtor(..) | Callee::Coll(..) | Callee::Json(_))),
        EK::Method(..) => !info.builtin.contains_key(&e.id),
        _ => false,
    }
}

/// The expressions that give `e` its value (the ends of its branches)
fn ends<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        EK::If(_, t, Some(el)) => {
            ends(t, out);
            ends(el, out);
        }
        EK::Match(_, arms) => arms.iter().for_each(|a| ends(&a.body, out)),
        EK::Block(_, Some(t)) => ends(t, out),
        // (no value: it leaves)
        EK::Block(_, None) | EK::Return(_) | EK::Break | EK::Continue => {}
        _ => out.push(e),
    }
}

impl<'e> InPlace<'e> {
    /// The bindings `e` reads and assigns
    fn used(&self, e: &Expr, reads: &mut HashSet<usize>, assigns: &mut HashSet<usize>) {
        match &e.kind {
            EK::Var(_) => reads.extend(self.r.uses.get(&e.id)),
            EK::Assign(..) => assigns.extend(self.r.uses.get(&e.id)),
            _ => {}
        }
        for c in children(e) {
            self.used(c, reads, assigns);
        }
    }

    fn mentions(&self, e: &Expr, b: usize) -> bool {
        self.r.uses.get(&e.id) == Some(&b) || children(e).into_iter().any(|c| self.mentions(c, b))
    }

    /// `held`: the locals read by an operand whose value waits while `e` runs
    fn values_of(&mut self, e: &'e Expr, held: &[usize]) {
        match &e.kind {
            EK::Block(stmts, _) => {
                for st in stmts {
                    if let Stmt::LetMut(n, _, x) = st
                        && let Some(b) = self.r.binds.get(&(x.id, n.clone()))
                    {
                        self.values.entry(*b).or_default().push((x, false));
                    }
                    if let Stmt::Let(Pat::Bind(n, _), _, x) = st
                        && let Some(b) = self.r.binds.get(&(x.id, n.clone()))
                    {
                        self.lets.push((*b, x));
                    }
                }
            }
            EK::Assign(_, x) if matches!(x.kind, EK::SetAt(..)) => self.set.extend(self.r.uses.get(&e.id)),
            EK::Assign(_, x) => {
                if let Some(b) = self.r.uses.get(&e.id) {
                    self.values.entry(*b).or_default().push((x, held.contains(b)));
                }
            }
            EK::Method(_, _, args)
                if self.info.builtin.get(&e.id) == Some(&crate::check::Builtin::Fold)
                    && let [init, f] = &args[..]
                    && let EK::Closure(ps, body) = &f.kind
                    && let Some((acc, _)) = ps.first()
                    // (`return` / `?` would give the accumulator another value)
                    && !leaves(body) =>
            {
                if let Some(b) = self.r.binds.get(&(f.id, acc.clone())) {
                    self.accs.insert(*b);
                    self.values.entry(*b).or_default().extend([(init, false), (&**body, false)]);
                }
            }
            _ => {}
        }
        let cs = children(e);
        let operands = matches!(
            e.kind,
            EK::Call(..) | EK::Method(..) | EK::Bin(..) | EK::Index(..) | EK::SetAt(..) | EK::Record(..) | EK::Array(_) | EK::Tuple(_) | EK::Interp(..) | EK::Perform(..) | EK::Jsx(_)
        );
        for (k, c) in cs.iter().enumerate() {
            if operands && cs.len() > 1 {
                let mut h: HashSet<usize> = held.iter().copied().collect();
                for (j, o) in cs.iter().enumerate() {
                    if j != k {
                        self.used(o, &mut h, &mut HashSet::new());
                    }
                }
                self.values_of(c, &h.into_iter().collect::<Vec<_>>());
            } else {
                self.values_of(c, held);
            }
        }
    }

    /// Is `x` the place itself
    fn is_place(&self, x: &Expr, p: &Place) -> bool {
        match (&x.kind, &p.1) {
            (EK::Var(_), None) => self.r.uses.get(&x.id) == Some(&p.0),
            (EK::Field(y, f), Some(g)) => f == g && matches!(y.kind, EK::Var(_)) && self.r.uses.get(&y.id) == Some(&p.0),
            _ => false,
        }
    }

    /// Is the value of `x` a new array / Map / Set
    fn fresh(&self, x: &Expr) -> bool {
        use crate::check::{Builtin as B, Callee, On};
        match &x.kind {
            EK::Array(_) => !self.info.typed_lit.contains_key(&x.id),
            EK::Method(..) => {
                changes(x, self.info)
                    || matches!(
                        self.info.builtin.get(&x.id),
                        Some(B::Map | B::Filter | B::Split | B::Std(On::Array, "slice" | "reverse" | "sort" | "sort_by" | "flat_map") | B::Std(On::Str, "chars") | B::Std(On::Map | On::Set, "keys" | "values" | "entries"))
                    )
            }
            EK::Call(f, _) => matches!(self.info.callee.get(&f.id), Some(Callee::Range | Callee::Coll(..))),
            // (a local that owns its array, at its last use)
            EK::Var(_) => self.live.last.contains(&x.id) && self.r.uses.get(&x.id).is_some_and(|b| self.set.contains(b)),
            _ => false,
        }
    }

    /// The copies that make the arrays of the locals in `set` their own
    fn copies(&mut self, body: &Expr, only_read: &HashMap<String, Vec<bool>>) -> HashSet<Id> {
        if self.set.is_empty() {
            return HashSet::new();
        }
        use crate::check::Callee;
        // (an arm may change one in the middle of an expression: its other changes are not made in place)
        self.ok.retain(|p| !self.set.contains(&p.0));
        self.ok.extend(self.set.iter().filter(|b| !self.in_arms.contains(b)).map(|b| (*b, None)));
        let mut f = Flow { r: &self.r, info: self.info, set: &self.set, handles: self.handles, only_read, uses: vec![] };
        f.walk(body, true, &HashSet::new(), false);
        let last = |id: Id| self.live.last.contains(&id);
        let mut out: HashSet<Id> = f.uses.iter().filter(|u| self.set.contains(&u.b) && !last(u.id) && (u.keeps || u.held)).map(|u| u.id).collect();
        // The locals that own their array: those of `set` and `ok`, and a `let` given one that is not kept before its
        // last use (`let t = a; a = b; b = t;`)
        let mut own: HashSet<usize> = self.set.iter().copied().chain(self.ok.iter().filter(|p| p.1.is_none()).map(|p| p.0)).collect();
        let kept: HashSet<usize> = f.uses.iter().filter(|u| u.keeps && !last(u.id)).map(|u| u.b).collect();
        let owned = |x: &Expr, own: &HashSet<usize>| {
            self.fresh(x)
                || match &x.kind {
                    EK::Array(_) => true,
                    EK::Call(f, _) => matches!(self.info.callee.get(&f.id), Some(Callee::TypedCtor(..))),
                    EK::Var(_) => last(x.id) && self.r.uses.get(&x.id).is_some_and(|b| own.contains(b)),
                    _ => false,
                }
        };
        loop {
            let n = own.len();
            for (b, x) in &self.lets {
                let mut es = vec![];
                ends(x, &mut es);
                if !kept.contains(b) && es.iter().all(|x| owned(x, &own)) {
                    own.insert(*b);
                }
            }
            if own.len() == n {
                break;
            }
        }
        for b in &self.set {
            let mut es = vec![];
            self.values.get(b).into_iter().flatten().for_each(|v| ends(v.0, &mut es));
            out.extend(es.iter().filter(|x| !owned(x, &own)).map(|x| x.id));
        }
        out
    }

    /// Finds the handlers and the locals their arms assign
    fn arms(&mut self, e: &Expr) {
        if let EK::Handle(_, arms) = &e.kind {
            self.handles = true;
            let mut assigns = HashSet::new();
            arms.iter().for_each(|a| self.used(&a.body, &mut HashSet::new(), &mut assigns));
            self.in_arms.extend(assigns);
        }
        children(e).into_iter().for_each(|c| self.arms(c));
    }

    /// Can evaluating `e` leave the expression it is in, so that an assignment waiting for it is not made while the
    /// function goes on: an operation whose arm does not resume, a `break` / `continue`
    fn abandons(&self, e: &Expr) -> bool {
        matches!(e.kind, EK::Break | EK::Continue) || (self.handles && runs(e, self.info)) || children(e).into_iter().any(|c| self.abandons(c))
    }

    /// What the field `f` of the record or tuple written at `x` is given: its expression, or (`None`) the base's
    fn slot<'x>(x: &'x Expr, f: &str) -> Option<Option<&'x Expr>> {
        match &x.kind {
            EK::Record(_, fs, base) => fs.iter().find(|g| g.0 == f).map(|g| Some(&g.1)).or(base.is_some().then_some(None)),
            EK::Tuple(xs) => f.parse::<usize>().ok().and_then(|k| xs.get(k)).map(Some),
            _ => None,
        }
    }

    /// The places all of whose values are new
    fn places(&mut self) {
        for (b, vs) in &self.values {
            let mut es = vec![];
            vs.iter().for_each(|v| ends(v.0, &mut es));
            let whole = (*b, None);
            if es.iter().all(|x| self.fresh(x) || self.is_place(x, &whole)) {
                self.ok.insert(whole);
                continue;
            }
            // (the fields some value writes; one that none does is not changed either)
            let mut fields: Vec<String> = vec![];
            for x in &es {
                match &x.kind {
                    EK::Record(_, fs, _) => fields.extend(fs.iter().map(|f| f.0.clone())),
                    EK::Tuple(xs) => fields.extend((0..xs.len()).map(|k| k.to_string())),
                    _ => {}
                }
            }
            fields.sort();
            fields.dedup();
            for f in fields {
                let p = (*b, Some(f));
                let mut carried = vec![];
                let ok = es.iter().all(|x| {
                    if self.is_place(x, &whole) {
                        return true;
                    }
                    if let EK::Record(_, _, Some(base)) = &x.kind
                        && self.is_place(base, &whole)
                    {
                        carried.push((base.id, p.clone()));
                    }
                    match Self::slot(x, p.1.as_deref().unwrap()) {
                        Some(Some(v)) => {
                            let mut vs = vec![];
                            ends(v, &mut vs);
                            vs.iter().all(|v| {
                                if self.is_place(v, &p) {
                                    carried.push((v.id, p.clone()));
                                }
                                self.fresh(v) || self.is_place(v, &p)
                            })
                        }
                        Some(None) => matches!(&x.kind, EK::Record(_, _, Some(base)) if self.is_place(base, &whole)),
                        None => false,
                    }
                });
                if ok {
                    self.ok.insert(p);
                    self.carried.extend(carried);
                }
            }
        }
    }

    /// Drops the places of which a use keeps the value (other than the last). `keeps`: the value of `e` may be kept;
    /// `depth`: the closures around it
    fn uses(&mut self, e: &Expr, keeps: bool, depth: usize) {
        match &e.kind {
            EK::Var(_) => {
                let Some(&b) = self.r.uses.get(&e.id) else { return };
                let (last, captured) = (self.live.last.contains(&e.id), depth > self.r.depth[b]);
                let (acc, carried) = (self.accs.contains(&b), &self.carried);
                self.ok.retain(|p| {
                    p.0 != b
                        || match p.1 {
                            None => (last || !keeps) && !(captured && acc),
                            Some(_) => !captured && (last || carried.contains(&(e.id, p.clone()))),
                        }
                });
            }
            EK::Field(y, f) if matches!(y.kind, EK::Var(_)) => {
                let Some(&b) = self.r.uses.get(&y.id) else { return };
                let (last, captured) = (self.live.last.contains(&y.id), depth > self.r.depth[b]);
                let carried = &self.carried;
                self.ok.retain(|p| {
                    p.0 != b
                        || match &p.1 {
                            None => true,
                            Some(g) => !captured && (g != f || !keeps || last || carried.contains(&(e.id, p.clone()))),
                        }
                });
            }
            EK::Method(recv, _, args) => {
                self.uses(recv, !reads(e, self.info), depth);
                args.iter().for_each(|a| self.uses(a, true, depth));
            }
            EK::Index(x, i) => {
                self.uses(x, false, depth);
                self.uses(i, true, depth);
            }
            EK::For(_, it, b) => {
                // (JS's `for .. of` walks the array object itself: a local the iterable reads and the body assigns
                // must not be changed in place, or the loop would see the new elements)
                let (mut reads, mut assigns) = (HashSet::new(), HashSet::new());
                self.used(it, &mut reads, &mut HashSet::new());
                self.used(b, &mut HashSet::new(), &mut assigns);
                self.ok.retain(|p| !(reads.contains(&p.0) && assigns.contains(&p.0)));
                self.uses(it, false, depth);
                self.uses(b, true, depth);
            }
            EK::Bin(_, a, b) => {
                // (the left operand's value is held while the right one runs: `xs == xs.push(2)` must not append
                // to the array it compares)
                self.uses(a, true, depth);
                self.uses(b, false, depth);
            }
            // (a block's statements are not its value: an expression statement keeps nothing)
            EK::Block(stmts, tail) => {
                for st in stmts {
                    match st {
                        Stmt::Expr(x) => self.uses(x, false, depth),
                        Stmt::Let(_, _, x) | Stmt::LetMut(_, _, x) => self.uses(x, true, depth),
                    }
                }
                if let Some(t) = tail {
                    self.uses(t, keeps, depth);
                }
            }
            EK::If(c, t, el) => {
                self.uses(c, false, depth);
                self.uses(t, keeps, depth);
                if let Some(el) = el {
                    self.uses(el, keeps, depth);
                }
            }
            EK::Closure(_, b) => self.uses(b, true, depth + 1),
            EK::Handle(b, arms) => {
                self.uses(b, true, depth);
                // (an operation runs an arm in the middle of an expression: `a.push(perform Get)` would append to
                // one array and give another, if the arm assigned `a`)
                for a in arms {
                    let mut assigns = HashSet::new();
                    self.used(&a.body, &mut HashSet::new(), &mut assigns);
                    self.ok.retain(|p| !assigns.contains(&p.0) || self.r.depth[p.0] > depth);
                    self.uses(&a.body, true, depth + 1);
                }
            }
            // (an assigned value is kept by the local, which is the place itself: see `places`)
            _ => children(e).into_iter().for_each(|c| self.uses(c, true, depth)),
        }
    }

    /// The changes of a local at its last use
    fn last_uses(&mut self, e: &Expr) {
        if let EK::Method(recv, _, args) = &e.kind
            && changes(e, self.info)
            && matches!(recv.kind, EK::Var(_))
            && let Some(b) = self.r.uses.get(&recv.id)
            && self.ok.contains(&(*b, None))
            && self.live.last.contains(&recv.id)
        {
            // (an argument that assigns the receiver, `a.push({ a = [7]; 2 })`, would make the appended array and
            // the one the expression yields differ)
            let mut assigns = HashSet::new();
            args.iter().for_each(|a| self.used(a, &mut HashSet::new(), &mut assigns));
            if !assigns.contains(b) {
                self.out.insert(e.id);
            }
        }
        children(e).into_iter().for_each(|c| self.last_uses(c));
    }

    /// The changes that give a place its next value
    fn next_values(&mut self) {
        let mut out = vec![];
        for p in &self.ok {
            for (v, held) in &self.values[&p.0] {
                if *held {
                    continue;
                }
                let mut es = vec![];
                ends(v, &mut es);
                for x in es {
                    match &p.1 {
                        None => self.chain(x, p, &mut out),
                        Some(f) => {
                            // (the record's other fields may be evaluated after the change: none reads the place, or leaves
                            // before the record is assigned)
                            let Some(Some(slot)) = Self::slot(x, f) else { continue };
                            let others = children(x).into_iter().filter(|c| c.id != slot.id);
                            if others.into_iter().any(|c| self.reads_place(c, p) || self.abandons(c)) {
                                continue;
                            }
                            let mut vs = vec![];
                            ends(slot, &mut vs);
                            vs.into_iter().for_each(|v| self.chain(v, p, &mut out));
                        }
                    }
                }
            }
        }
        self.out.extend(out);
    }

    /// Does `e` read the field `p` (or assign the local). The base `..s` does not: it copies the reference
    fn reads_place(&self, e: &Expr, p: &Place) -> bool {
        if self.is_place(e, p) || (matches!(e.kind, EK::Assign(..)) && self.r.uses.get(&e.id) == Some(&p.0)) {
            return true;
        }
        children(e).into_iter().any(|c| self.reads_place(c, p))
    }

    /// The receiver of a change in place is the local's array itself, never a copy of it (nothing assigns the local while
    /// the arguments run: that was asked before the change was made in place)
    fn changed_as_is(&self, e: &Expr, copies: &mut HashSet<Id>) {
        if let EK::Method(recv, ..) = &e.kind
            && self.out.contains(&e.id)
        {
            copies.remove(&recv.id);
        }
        children(e).into_iter().for_each(|c| self.changed_as_is(c, copies));
    }

    /// Adds `place.push(x)` and the changes chained on it, `place.push(x).push(y)`, when `x` is one: all of them or none
    /// (a later argument that reads the place, `a.push(1).push(a.len())`, would see the first change; one that leaves,
    /// `a.push(1).push(perform Stop)`, would keep it without the assignment)
    fn chain(&self, x: &Expr, p: &Place, out: &mut Vec<Id>) {
        let (mut x, mut ids) = (x, vec![]);
        while let EK::Method(recv, _, args) = &x.kind
            && changes(x, self.info)
        {
            ids.push(x.id);
            if self.is_place(recv, p) {
                // (evaluated before the first change)
                if args.iter().all(|a| self.only_reads(a, p)) {
                    out.extend(ids);
                }
                return;
            }
            if args.iter().any(|a| self.mentions(a, p.0) || self.abandons(a)) {
                return;
            }
            x = recv;
        }
    }

    /// Does `e` use the place only through what reads it and keeps nothing, and not assign it
    fn only_reads(&self, e: &Expr, p: &Place) -> bool {
        match &e.kind {
            EK::Method(r, _, a) if self.is_place(r, p) && reads(e, self.info) => a.iter().all(|x| self.only_reads(x, p)),
            EK::Index(x, i) if self.is_place(x, p) => self.only_reads(i, p),
            // (another field of the record)
            EK::Field(y, f) if p.1.as_ref().is_some_and(|g| g != f) && self.is_place(y, &(p.0, None)) => true,
            _ => self.r.uses.get(&e.id) != Some(&p.0) && children(e).into_iter().all(|c| self.only_reads(c, p)),
        }
    }
}

/// A use of a local: is its array kept by what uses it, or held by a waiting operand while one of `set` is assigned
struct Use {
    id: Id,
    b: usize,
    keeps: bool,
    held: bool,
}

/// Where the arrays in the locals go
struct Flow<'a> {
    r: &'a Resolve,
    info: &'a Info,
    set: &'a HashSet<usize>,
    /// the function has a handler: a call may run an arm, or go on with the handled body
    handles: bool,
    only_read: &'a HashMap<String, Vec<bool>>,
    uses: Vec<Use>,
}

impl Flow<'_> {
    /// The locals of `set` that evaluating `es` may assign
    fn assigns(&self, es: &[&Expr], out: &mut HashSet<usize>) {
        if self.set.is_empty() {
            return;
        }
        for e in es {
            match &e.kind {
                EK::Assign(..) => out.extend(self.r.uses.get(&e.id).filter(|b| self.set.contains(b))),
                _ if self.handles && runs(e, self.info) => out.extend(self.set),
                _ => {}
            }
            self.assigns(&children(e), out);
        }
    }

    fn call(&mut self, args: &[&Expr], read: impl Fn(usize) -> bool, held: &HashSet<usize>, escapes: bool) {
        for (k, a) in args.iter().enumerate() {
            let mut h = held.clone();
            self.assigns(&args[k + 1..], &mut h);
            self.walk(a, !read(k), &h, escapes);
        }
    }

    /// `keeps`: the value of `e` may be kept by what uses it; `held`: the locals that may be assigned while it waits to
    /// be used; `escapes`: in a closure that may run later
    fn walk(&mut self, e: &Expr, keeps: bool, held: &HashSet<usize>, escapes: bool) {
        use crate::check::{Builtin as B, Callee};
        let none = HashSet::new();
        let after = |s: &Self, es: &[&Expr]| {
            let mut h = HashSet::new();
            s.assigns(es, &mut h);
            h
        };
        match &e.kind {
            EK::Var(_) => {
                if let Some(&b) = self.r.uses.get(&e.id) {
                    self.uses.push(Use { id: e.id, b, keeps: keeps || escapes, held: held.contains(&b) });
                }
            }
            EK::Block(stmts, tail) => {
                for st in stmts {
                    match st {
                        Stmt::Expr(x) => self.walk(x, false, &none, escapes),
                        Stmt::Let(_, _, x) | Stmt::LetMut(_, _, x) => self.walk(x, true, &none, escapes),
                    }
                }
                if let Some(t) = tail {
                    self.walk(t, keeps, held, escapes);
                }
            }
            EK::If(c, t, el) => {
                self.walk(c, false, &none, escapes);
                self.walk(t, keeps, held, escapes);
                if let Some(el) = el {
                    self.walk(el, keeps, held, escapes);
                }
            }
            EK::Match(sc, arms) => {
                self.walk(sc, true, &none, escapes);
                for a in arms {
                    if let Some(g) = &a.guard {
                        self.walk(g, false, &none, escapes);
                    }
                    self.walk(&a.body, keeps, held, escapes);
                }
            }
            EK::Method(recv, _, args) => {
                if let Some((f, _)) = self.info.method_fn.get(&e.id) {
                    let all: Vec<&Expr> = std::iter::once(&**recv).chain(args).collect();
                    let read = self.only_read.get(f);
                    return self.call(&all, |k| read.is_some_and(|r| r.get(k) == Some(&true)), &none, escapes);
                }
                let args: Vec<&Expr> = args.iter().collect();
                let h = after(self, &args);
                self.walk(recv, !reads(e, self.info), &h, escapes);
                for (k, a) in args.iter().enumerate() {
                    // (a closure given to a method of the language runs before the method ends)
                    if let EK::Closure(_, b) = &a.kind
                        && self.info.builtin.contains_key(&e.id)
                    {
                        self.walk(b, true, &none, escapes);
                    } else {
                        let h = after(self, &args[k + 1..]);
                        self.walk(a, self.info.builtin.get(&e.id) != Some(&B::Concat), &h, escapes);
                    }
                }
            }
            EK::Index(x, i) => {
                let h = after(self, &[i]);
                self.walk(x, false, &h, escapes);
                self.walk(i, false, &none, escapes);
            }
            // (the local is not read as a value: its element is replaced)
            EK::SetAt(_, i, v) => {
                self.walk(i, false, &none, escapes);
                self.walk(v, true, &none, escapes);
            }
            EK::Bin(_, a, b) => {
                let h = after(self, &[b]);
                self.walk(a, false, &h, escapes);
                self.walk(b, false, &none, escapes);
            }
            EK::Un(_, x) | EK::Cast(x, _) => self.walk(x, false, &none, escapes),
            // (JS's `for .. of` walks the array object itself)
            EK::For(_, it, b) => {
                let h = after(self, &[b]);
                self.walk(it, false, &h, escapes);
                self.walk(b, false, &none, escapes);
            }
            EK::While(c, b) => {
                self.walk(c, false, &none, escapes);
                self.walk(b, false, &none, escapes);
            }
            EK::Loop(b) => self.walk(b, false, &none, escapes),
            EK::Call(f, args) => {
                self.walk(f, true, &none, escapes);
                let args: Vec<&Expr> = args.iter().collect();
                let name = match &f.kind {
                    EK::Var(n) => n.clone(),
                    EK::Path(t, n) => format!("{t}${n}"),
                    _ => String::new(),
                };
                match self.info.callee.get(&f.id) {
                    // (they copy it, or read it)
                    Some(Callee::TypedCtor(..) | Callee::Coll(..) | Callee::Json(_) | Callee::Wasm | Callee::Native | Callee::Range) => self.call(&args, |_| true, &none, escapes),
                    Some(Callee::Fn) => {
                        let read = self.only_read.get(&name);
                        self.call(&args, |k| read.is_some_and(|r| r.get(k) == Some(&true)), &none, escapes)
                    }
                    _ => self.call(&args, |_| false, &none, escapes),
                }
            }
            EK::Closure(_, b) => self.walk(b, true, &none, true),
            EK::Async(b) => self.walk(b, true, &none, true),
            _ => children(e).into_iter().for_each(|c| self.walk(c, true, &none, escapes)),
        }
    }
}

/// For each function of the module, which parameters it only reads: an array given there is not kept, nor part of the
/// result, so the caller may go on to change it. (Empty when no element is assigned in the module: nobody asks.)
pub fn only_read_params(items: &[Item], info: &Info) -> HashMap<String, Vec<bool>> {
    fn sets(e: &Expr) -> bool {
        matches!(e.kind, EK::SetAt(..)) || children(e).into_iter().any(sets)
    }
    let mut out = HashMap::new();
    let fns: Vec<(&String, Vec<String>, &Expr)> = items
        .iter()
        .filter_map(|it| match it {
            Item::Fn { name, args, body, .. } => Some((name, args.iter().map(|a| a.0.clone()).collect(), body)),
            _ => None,
        })
        .collect();
    if !fns.iter().any(|f| sets(f.2)) {
        return out;
    }
    let mut resolved = vec![];
    for it in items {
        let Item::Fn { name, args, is_async, body, .. } = it else { continue };
        let mut r = Resolve { scopes: vec![HashMap::new()], binds: HashMap::new(), uses: HashMap::new(), depth: vec![], closures: 0 };
        for a in args {
            r.bind((PARAM, a.0.clone()));
        }
        r.expr(body);
        resolved.push(r);
        // (one that waits, or performs an operation, lets others run before it ends)
        let runs_through = !is_async && info.effects.get(name).is_none_or(|e| e.is_empty());
        out.insert(name.clone(), vec![runs_through; args.len()]);
    }
    // (assumed of all, then taken from those it does not hold for, until nothing changes)
    let set = HashSet::new();
    loop {
        let mut changed = false;
        for ((name, params, body), r) in fns.iter().zip(&resolved) {
            if !out[*name].contains(&true) {
                continue;
            }
            let mut f = Flow { r, info, set: &set, handles: false, only_read: &out, uses: vec![] };
            f.walk(body, true, &set, false);
            let kept: HashSet<usize> = f.uses.iter().filter(|u| u.keeps).map(|u| u.b).collect();
            for (k, p) in params.iter().enumerate() {
                if out[*name][k] && r.binds.get(&(PARAM, p.clone())).is_none_or(|b| kept.contains(b)) {
                    out.get_mut(*name).unwrap()[k] = false;
                    changed = true;
                }
            }
        }
        if !changed {
            return out;
        }
    }
}

/// Does `e` have a `return` or a `?` of its own function
fn leaves(e: &Expr) -> bool {
    match &e.kind {
        EK::Return(_) | EK::Try(_) => true,
        EK::Closure(..) => false,
        _ => children(e).into_iter().any(leaves),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_uses_concrete_arguments_of_nested_records() {
        let items = crate::parse::Parser::new("type Wrap<T> = { value: T }").file().unwrap();
        let mut checker = crate::check::Checker::new();
        checker.check_file(&items, false);
        assert!(checker.errors.is_empty());
        let wrap = |t| Ty::Named("Wrap".into(), vec![t]);
        assert!(is_copy(&wrap(wrap(Ty::I32)), &checker.info));
        assert!(!is_copy(&wrap(wrap(Ty::Str)), &checker.info));
    }

    fn live_of(src: &str) -> (Live, Vec<Item>) {
        let items = crate::parse::Parser::new(src).file().unwrap();
        let Item::Fn { args, body, .. } = &items[0] else { panic!() };
        let ps: Vec<String> = args.iter().map(|a| a.0.clone()).collect();
        (liveness(&ps, body, &|_| false), items.clone())
    }

    /// The ids of the uses of `name`, in source order
    fn uses(items: &[Item], name: &str) -> Vec<Id> {
        let Item::Fn { body, .. } = &items[0] else { panic!() };
        let mut out = vec![];
        fn go(e: &Expr, name: &str, out: &mut Vec<(Pos, Id)>) {
            if let EK::Var(n) = &e.kind
                && n == name
            {
                out.push((e.pos, e.id));
            }
            for c in children(e) {
                go(c, name, out);
            }
        }
        let mut v = vec![];
        go(body, name, &mut v);
        v.sort_by_key(|(p, _)| (p.line, p.col));
        out.extend(v.into_iter().map(|x| x.1));
        out
    }

    fn lasts(src: &str, name: &str) -> Vec<bool> {
        let (l, items) = live_of(src);
        uses(&items, name).iter().map(|id| l.last.contains(id)).collect()
    }

    #[test]
    fn straight_line() {
        assert_eq!(lasts("fn f(xs: Array<f64>) -> Array<f64> { let n = xs.len(); g(xs) }", "xs"), [false, true]);
        // (two operands of one call: neither moves)
        assert_eq!(lasts("fn f(xs: Array<f64>) -> f64 { h(xs, g(xs)) }", "xs"), [false, false]);
        // (`&&`'s right operand may not run: the reassignment there does not make the left use the last)
        let src = "fn f(n: i32) -> Array<f64> { let mut xs = [1.0]; let ok = g(xs) && { xs = [2.0]; true }; xs }";
        assert_eq!(lasts(src, "xs"), [false, true]);
    }

    #[test]
    fn loops_and_reassignment() {
        // `acc = acc.push(x)`: the old acc is dead after the assignment, so the push can reuse it
        let src = "fn f(xs: Array<i32>) -> Array<i32> { let mut acc = []; for x in xs { acc = acc.push(x); } acc }";
        assert_eq!(lasts(src, "acc"), [true, true]);
        // read on the next iteration: not a last use
        let src = "fn f(n: i32) -> Array<i32> { let mut acc = []; let mut i = 0; while i < n { g(acc); i += 1; } acc }";
        assert_eq!(lasts(src, "acc"), [false, true]);
    }

    #[test]
    fn shadowing_is_by_binding() {
        let src = "fn f(v: Array<i32>) -> Array<i32> { let a = g(v); let w = { let v = 1; v }; h(v) }";
        // (the inner `v` is another binding: its only use is its last; the outer one is still live for `h`)
        assert_eq!(lasts(src, "v"), [false, true, true]);
    }

    #[test]
    fn closures_never_move() {
        assert_eq!(lasts("fn f(xs: Array<i32>, ys: Array<i32>) -> Array<i32> { xs.map((x) => g(ys)) }", "ys"), [false]);
        // ... but a closure's own parameters are: the fold can push into its accumulator in place
        assert_eq!(lasts("fn f(xs: Array<i32>) -> Array<i32> { xs.fold([], (acc, x) => acc.push(x)) }", "acc"), [true]);
    }

    #[test]
    fn branches() {
        let src = "fn f(c: bool, xs: Array<i32>) -> Array<i32> { if c { g(xs) } else { h(xs) } }";
        assert_eq!(lasts(src, "xs"), [true, true]);
    }

    #[test]
    fn match_and_for_roots() {
        let (l, items) = live_of("fn f(s: Shape) -> i32 { match s { A(xs) => g(xs), B => 0 } }");
        let Item::Fn { body, .. } = &items[0] else { panic!() };
        let EK::Block(_, Some(t)) = &body.kind else { panic!() };
        assert!(l.match_move.contains(&t.id));
        // the iterable is assigned in the body: iterate a clone
        let (l, items) = live_of("fn f(xs: Array<i32>) -> Array<i32> { let mut v = xs; for x in v { v = v.push(x); } v }");
        let Item::Fn { body, .. } = &items[0] else { panic!() };
        let EK::Block(st, _) = &body.kind else { panic!() };
        let Stmt::Expr(fe) = &st[1] else { panic!() };
        assert!(l.clone_root.contains(&fe.id));
        // ... so the push inside the loop can reuse v (the loop does not borrow it), while the iterable is not moved
        assert_eq!(lasts("fn f(xs: Array<i32>) -> Array<i32> { let mut v = xs; for x in v { v = v.push(x); } v }", "v"), [false, true, true]);
    }
}
