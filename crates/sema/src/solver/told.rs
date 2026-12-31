//! What the type expected of a call's result says of the call: rustc takes the types of its arguments from it before it
//! looks at them, where they are open, so that each argument is coerced to what the result is to be made of

use super::{Shape, Solver};
use crate::program::Program;
use crate::types::Ty;

/// How many results, type parameters and branches are told so far (Solver::told, Solver::forget_told)
#[derive(Clone, Copy, Default)]
pub struct Told(usize, usize, usize);

impl Solver<'_> {
    #[inline]
    pub(crate) fn told(&self) -> Told {
        Told(self.told_results.len(), self.told_params.len(), self.told_branches.len())
    }

    /// Nothing is expected any more of the calls since then: a `let` without a type has their value, or it is a
    /// method's receiver
    #[inline]
    pub(crate) fn forget_told(&mut self, since: Told) {
        self.told_results.truncate(since.0);
        self.told_params.truncate(since.1);
        self.told_branches.truncate(since.2);
    }

    /// Whether v is the result of a call that takes the type expected of it (told_results)
    pub(super) fn is_told_result(&mut self, v: u32) -> bool {
        !self.told_results.is_empty() && (0..self.told_results.len()).any(|i| self.find(self.told_results[i]) == v)
    }

    #[inline]
    pub(super) fn is_told_param(&mut self, v: u32) -> bool {
        !self.told_params.is_empty() && self.told_param(v).is_some()
    }

    fn told_param(&mut self, v: u32) -> Option<usize> {
        let v = self.find(v);
        (0..self.told_params.len()).find(|&i| self.told_params[i].is_some_and(|told| self.find(told) == v))
    }

    /// The argument of a method whose type (formal) names a type parameter of the receiver that nothing has told yet and
    /// that the method's result (ret) names, `Builder::new().with(Some(Box::new(1)))` of a `Builder<T>` with `fn with(self,
    /// value: T) -> Self`: T is a type of its own, made as the argument's is, so that it can become what the result is
    /// expected to have there (takes_expected), `Builder<Option<Box<dyn Debug>>>`. False where there is none
    pub(crate) fn unify_open_argument(&mut self, argument: u32, formal: Ty, ret: Ty, vars: &mut Vec<Option<u32>>) -> bool {
        let prog = self.prog;
        let mut open = vec![];
        let mut own = vars.clone();
        for i in 0..vars.len().min(64) {
            if let Some(v) = vars[i]
                && prog.names_param(formal, i as u8)
                && prog.names_param(ret, i as u8)
                && let Some(fresh) = self.opened(v, &mut open, 0)
            {
                own[i] = Some(fresh);
            }
        }
        if open.is_empty() {
            return false;
        }
        let k = self.known_g(formal, &mut own);
        self.unify_argument(argument, k);
        for (var, own) in vars.iter_mut().zip(own) {
            if var.is_none() {
                *var = own;
            }
        }
        for (param, given) in open {
            let (param, given) = (self.find(param), self.find(given));
            if param == given {
                continue;
            }
            if self.shape[param as usize].is_some() {
                // (another argument told it: this one is of that type, or is coerced to what is expected)
                let first = self.with(self.shape[param as usize].unwrap());
                if !self.parts_apart(first, given, 0) {
                    self.unify(first, given);
                }
            } else if self.may_coerce(given, 0) && !self.occurs(param, given, 0) {
                self.rver += 1;
                self.shape[param as usize] = self.shape[given as usize];
                self.told_params.push(Some(param));
            } else {
                self.unify(param, given);
                // (the result of a closure to be a fn pointer, `Builder::new().by(|| Some(Box::new(1)))` with `fn by(self,
                // f: fn() -> T) -> Self`: its body is coerced to it)
                if matches!(formal, Ty::Fn(_)) {
                    self.told_params.push(Some(param));
                }
            }
        }
        true
    }

    /// v with a new variable for each type in it that nothing has told, or an argument alone: those are added to open.
    /// None where there is none
    fn opened(&mut self, v: u32, open: &mut Vec<(u32, u32)>, depth: u32) -> Option<u32> {
        let root = self.find(v);
        let fresh = |s: &mut Self, open: &mut Vec<(u32, u32)>| {
            if let Some(&(_, fresh)) = open.iter().find(|x| x.0 == root) {
                return Some(fresh);
            }
            let fresh = s.var();
            open.push((root, fresh));
            Some(fresh)
        };
        let told = self.is_told_param(root);
        match self.shape[root as usize] {
            None if self.number(root).is_some() => None,
            None => fresh(self, open),
            Some(_) if told => fresh(self, open),
            Some(_) if depth > 6 => None,
            Some(Shape::Ref(mutable, inner)) => {
                let inner = self.opened(inner, open, depth + 1)?;
                Some(self.with(Shape::Ref(mutable, inner)))
            }
            Some(Shape::Bx(inner)) => {
                let inner = self.opened(inner, open, depth + 1)?;
                Some(self.with(Shape::Bx(inner)))
            }
            Some(Shape::Adt(base, start, n)) => {
                let mut any = false;
                let vars = (start..start + n).map(|i| {
                    let v = self.adt_args[i as usize];
                    self.opened(v, open, depth + 1).inspect(|_| any = true).unwrap_or(v)
                }).collect();
                any.then(|| self.adt(base, vars))
            }
            _ => None,
        }
    }

    /// Whether a value of v's type may be coerced to another type, or be made with parts that are
    fn may_coerce(&mut self, v: u32, depth: u32) -> bool {
        let root = self.find(v);
        match self.shape[root as usize] {
            Some(Shape::Ref(..) | Shape::Bx(_)) => true,
            Some(Shape::Known(t)) => holds_reference(self.prog, t, 0),
            Some(Shape::Arr(item, _)) => depth < 6 && self.may_coerce(item, depth + 1),
            Some(Shape::Adt(base, start, n)) => {
                self.prog.is_prelude_rc(base) || depth < 6 && (start..start + n).any(|i| self.may_coerce(self.adt_args[i as usize], depth + 1))
            }
            _ => false,
        }
    }

    /// next is the type of another branch or element than met: what is expected of met is expected of it too, where it
    /// is that of a call which takes it, `if b { Builder::new().with(Box::new(1)) } else { Builder::new().with(
    /// Box::new("a")) }` as a `Builder<Box<dyn Debug>>`
    #[cold]
    #[inline(never)]
    pub(super) fn note_told_branch(&mut self, met: u32, next: u32) {
        if (0..self.told_params.len()).any(|i| self.told_params[i].is_some_and(|param| self.occurs(param, next, 0))) {
            self.told_branches.push(Some((next, met)));
        }
    }

    /// What is expected of the type that branches met at (note_told_branch), of the others too
    fn tell_branches(&mut self, met: u32, expected: u32) {
        for i in 0..self.told_branches.len() {
            if let Some((branch, of)) = self.told_branches[i]
                && self.find(of) == self.find(met)
                && self.find(branch) != self.find(expected)
            {
                self.told_branches[i] = None;
                self.unify(branch, expected);
            }
        }
    }

    /// Whether an argument of one type is coerced to have the other: also an array's elements, and a reference to a
    /// value that its type derefs to
    fn argument_coerces(&mut self, param: u32, expected: u32) -> bool {
        match (self.shape[param as usize], self.shape[expected as usize]) {
            (Some(Shape::Arr(x, n)), Some(Shape::Arr(y, m))) if n == m => self.parts_apart(x, y, 0),
            (Some(Shape::Ref(_, x)), Some(Shape::Ref(_, y))) => self.parts_apart(param, expected, 0) || {
                let (x, y) = (self.find(x), self.find(y));
                let is_box = |s: &Self, v: u32| s.shape[v as usize].map(|shape| matches!(shape, Shape::Bx(_) | Shape::Known(Ty::Box(_))));
                matches!((is_box(self, x), is_box(self, y)), (Some(a), Some(b)) if a != b)
                    || matches!((self.adt_base_at(x), self.adt_base_at(y)), (Some(a), Some(b)) if a != b)
            },
            _ => self.parts_apart(param, expected, 0),
        }
    }

    /// Whether one of two types is a type parameter that an argument alone told, and the other would have the argument
    /// coerced, `Option<Box<u8>>` and `Option<Box<dyn Debug>>`: it is that type then
    #[cold]
    #[inline(never)]
    pub(super) fn takes_expected(&mut self, a: u32, b: u32) -> bool {
        if !self.told_branches.is_empty() {
            for (met, expected) in [(a, b), (b, a)] {
                if self.shape[expected as usize].is_some() {
                    self.tell_branches(met, expected);
                }
            }
        }
        for (param, expected) in [(a, b), (b, a)] {
            let Some(i) = self.told_param(param) else { continue };
            let Some(shape) = self.shape[param as usize].filter(|_| self.shape[expected as usize].is_some()) else { continue };
            let told = self.told_params[i].take();
            if self.argument_coerces(param, expected) {
                let given = self.with(shape);
                self.link(param, expected);
                self.unify(given, expected);
                return true;
            }
            self.told_params[i] = told;
        }
        false
    }
}

/// Whether t is, or is made of, a reference or a pointer that owns its value
fn holds_reference(prog: &Program, t: Ty, depth: u32) -> bool {
    match t {
        Ty::Ref(..) | Ty::Box(_) => true,
        Ty::Array(item, _) => holds_reference(prog, *item, depth),
        Ty::Struct(sid) => {
            prog.is_prelude_rc(prog.base_of(sid)) || depth < 6 && prog.structs[sid as usize].args.iter().any(|&t| holds_reference(prog, t, depth + 1))
        }
        _ => false,
    }
}
