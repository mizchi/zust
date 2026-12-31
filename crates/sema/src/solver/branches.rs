//! The type at which the branches of an `if` or a `match`, or the elements of an array, meet where nothing around them
//! expects one: each is coerced to the type of those before it, or those to its (rustc's CoerceMany)

use super::{FitBind, Shape, Solver};
use crate::program::Program;
use crate::types::Ty;

/// What meeting took so far
#[derive(Default)]
pub struct Meeting {
    /// A branch is coerced to the type of the others
    pub coerced: bool,
    /// More than the reborrow of a `&mut T` as a `&T`: none before it can be coerced again
    settled: bool,
    /// Two branches have no common type, which no later branch gives them
    apart: Apart,
}

#[derive(Default, PartialEq)]
enum Apart {
    #[default]
    No,
    /// The last branch from those before it: rustc reports it
    Last,
    Earlier,
}

impl Meeting {
    #[inline]
    pub fn is_apart(&self) -> bool {
        self.apart == Apart::Last
    }

    /// Whether the last branch has no common type with those before it, once
    pub fn take_apart(&mut self) -> bool {
        let last = self.apart == Apart::Last;
        self.apart = Apart::Earlier;
        last
    }
}

/// How a value coerces
#[derive(PartialEq)]
enum Coercion {
    Reborrow,
    Other,
}

impl Solver<'_> {
    /// The type of the branches up to next, those before it being of type met: `&str` for a `&String` and a `&str` in
    /// either order, `&dyn Debug` for a `&u8` and a `&dyn Debug`. What no coercion changes is one type
    pub fn meet(&mut self, met: u32, next: u32, meeting: &mut Meeting) -> u32 {
        let (p, q) = (self.find(met), self.find(next));
        if p != q && !self.told_params.is_empty() {
            self.note_told_branch(p, q);
        }
        if p != q && meeting.apart == Apart::No && let Some(pointers) = self.of_one_kind(p, q) {
            let one = self.one_type(p, q);
            let closures = pointers && self.pointees(p, q).is_some_and(|(x, y)| [x, y].iter().any(|&v| matches!(self.shape[v as usize], Some(Shape::Clo(..)))));
            if pointers && (!one || closures) {
                if let Some(coercion) = self.coercion(q, p) {
                    meeting.coerced = true;
                    meeting.settled |= coercion == Coercion::Other;
                    return met;
                }
                if !meeting.settled && let Some(coercion) = self.coercion(p, q) {
                    meeting.coerced = true;
                    meeting.settled = coercion == Coercion::Other;
                    return next;
                }
            }
            if !one || closures && self.closures_pointed(p, q) {
                meeting.apart = Apart::Last;
                return met;
            }
        }
        self.unify(p, q);
        met
    }

    /// What the pointer p points to, where the one that q does cannot be of its type: q is made with p's as a hint
    pub fn hint_apart(&mut self, p: u32, q: u32) -> Option<u32> {
        let (p, q) = (self.find(p), self.find(q));
        let (x, y) = self.of_one_kind(p, q).filter(|&pointers| pointers && p != q).and_then(|_| self.pointees(p, q))?;
        let sized = match (self.shape[x as usize], self.shape[y as usize]) {
            (Some(Shape::Known(Ty::Dyn(_) | Ty::Str | Ty::Slice(_)) | Shape::Slc(_)), _) | (_, Some(Shape::Known(Ty::Never))) => false,
            // (the argument is coerced to the hint)
            (Some(Shape::Ref(..)), Some(Shape::Ref(..))) => false,
            _ => true,
        };
        (sized && (!self.one_type(x, y) && self.are_told(x, y) || self.closures_pointed(p, q))).then_some(x)
    }

    /// Whether the types of p and q are known in full, but for the numbers that are literals
    pub fn are_told(&mut self, p: u32, q: u32) -> bool {
        self.is_told(p, 0) && self.is_told(q, 0)
    }

    fn is_told(&mut self, v: u32, depth: u32) -> bool {
        let root = self.find(v);
        match self.shape[root as usize] {
            _ if depth > 16 => false,
            Some(Shape::Arr(_, 0)) => true,
            Some(Shape::Ref(_, x) | Shape::Bx(x) | Shape::Arr(x, _) | Shape::Slc(x)) => self.is_told(x, depth + 1),
            Some(Shape::Adt(_, start, len)) => (start..start + len).all(|i| self.is_told(self.adt_args[i as usize], depth + 1)),
            None => self.number(root).is_some(),
            _ => self.known_in_full(root, 0),
        }
    }

    /// Whether p and q are two references, two boxes or two of one of std's pointers, which alone are coerced here; None
    /// where they are not even of one struct
    fn of_one_kind(&self, p: u32, q: u32) -> Option<bool> {
        match (self.shape[p as usize], self.shape[q as usize]) {
            (Some(Shape::Ref(..)), Some(Shape::Ref(..))) | (Some(Shape::Bx(_)), Some(Shape::Bx(_))) => Some(true),
            (Some(Shape::Adt(..) | Shape::Known(Ty::Struct(_))), Some(Shape::Adt(..) | Shape::Known(Ty::Struct(_)))) => {
                let base = self.adt_base_at(p)?;
                (self.adt_base_at(q) == Some(base)).then(|| self.is_shared_pointer(base))
            }
            _ => None,
        }
    }

    /// How a value of from's type, which is not to's, coerces to it
    fn coercion(&mut self, from: u32, to: u32) -> Option<Coercion> {
        if self.is_closure_object(from, to) {
            return Some(Coercion::Other);
        }
        if self.one_type(from, to) || !self.coerces_to(from, to) {
            return None;
        }
        Some(match (self.shape[from as usize], self.shape[to as usize]) {
            (Some(Shape::Ref(_, x)), Some(Shape::Ref(_, y))) if self.find(x) == self.find(y) => Coercion::Reborrow,
            _ => Coercion::Other,
        })
    }

    /// Whether base is std's Rc, Arc, one of their Weak, or Pin
    fn is_shared_pointer(&self, base: u32) -> bool {
        self.prog.is_prelude_struct(base)
            && matches!(crate::prelude::unrenamed(&self.prog.structs[base as usize].name), "Rc" | "Arc" | "__RcWeak" | "__ArcWeak" | "Pin")
    }

    /// Whether p and q may be one type
    fn one_type(&mut self, p: u32, q: u32) -> bool {
        self.fit_compat(FitBind::Var(p), FitBind::Var(q), 0)
    }

    /// What the pointers p and q point to, of a Pin what its pointer does
    fn pointees(&mut self, p: u32, q: u32) -> Option<(u32, u32)> {
        let mut inner = |v: u32| {
            let root = self.find(v);
            match self.shape[root as usize]? {
                Shape::Ref(_, x) | Shape::Bx(x) => Some(x),
                Shape::Adt(_, start, _) => Some(self.adt_args[start as usize]),
                Shape::Known(Ty::Struct(sid)) => {
                    let target = *self.prog.structs[sid as usize].args.first()?;
                    Some(self.known(target))
                }
                _ => None,
            }
        };
        let (x, y) = (inner(p)?, inner(q)?);
        let (x, y) = (self.find(x), self.find(y));
        if self.adt_base_at(p).is_some_and(|base| self.prog.is_prelude_pin(base)) {
            return self.of_one_kind(x, y).unwrap_or(false).then(|| self.pointees(x, y))?;
        }
        Some((x, y))
    }

    /// Whether p points to a closure and q to an object: `Box::new(|x| x)` beside a `Box<dyn Fn(u8) -> u8>`, whose
    /// parameters and result are the closure's
    fn is_closure_object(&mut self, p: u32, q: u32) -> bool {
        let Some((x, y)) = self.pointees(p, q) else { return false };
        let object = matches!(self.shape[x as usize], Some(Shape::Clo(..))) && matches!(self.shape[y as usize], Some(Shape::Known(Ty::Dyn(_))));
        if object {
            self.unify(x, y);
        }
        object
    }

    /// Whether both point to closures, which are of two types
    fn closures_pointed(&mut self, p: u32, q: u32) -> bool {
        self.pointees(p, q).is_some_and(|(x, y)| {
            x != y && matches!((self.shape[x as usize], self.shape[y as usize]), (Some(Shape::Clo(..)), Some(Shape::Clo(..))))
        })
    }

    /// Whether a value of the pointer from's type, which is not to's, coerces to it: what is told of either then tells
    /// the other's holes
    fn coerces_to(&mut self, from: u32, to: u32) -> bool {
        let references = match (self.shape[from as usize], self.shape[to as usize]) {
            (Some(Shape::Ref(unique, x)), Some(Shape::Ref(wanted, y))) => {
                if wanted && !unique {
                    return false;
                }
                Some((wanted, x, y))
            }
            _ => None,
        };
        let Some((x, y)) = self.pointees(from, to) else { return false };
        if self.unsizes_to(x, y) {
            return true;
        }
        let Some((wanted, mut value, target)) = references else { return false };
        // (rustc's recursion limit is 128)
        for _ in 0..128 {
            if self.one_type(value, target) {
                self.unify(value, target);
                return true;
            }
            let Some(next) = self.dereferenced(value, wanted) else { return false };
            value = next;
        }
        false
    }

    /// Whether what a pointer points to is unsized to y: a value to an object, an array to a slice, an object to one of
    /// a supertrait or without its auto traits
    fn unsizes_to(&mut self, x: u32, y: u32) -> bool {
        let (x, y) = (self.find(x), self.find(y));
        match (self.shape[x as usize], self.shape[y as usize]) {
            (Some(Shape::Known(Ty::Dyn(from))), Some(Shape::Known(Ty::Dyn(to)))) => self.prog.object_upcasts(from, to),
            (_, Some(Shape::Known(Ty::Dyn(_)))) => self.to_object(x, y) && self.box_object_target(x, y).is_some(),
            (Some(Shape::Arr(element, _)), Some(Shape::Slc(item))) => {
                let one = self.one_type(element, item);
                if one {
                    self.unify(element, item);
                }
                one
            }
            _ => false,
        }
    }

    /// What a value of v's type dereferences to in one step, `*v`; mutably where it is to be written through
    fn dereferenced(&mut self, v: u32, mutably: bool) -> Option<u32> {
        let root = self.find(v);
        let base = match self.shape[root as usize]? {
            Shape::Ref(unique, x) => return (unique || !mutably).then_some(x),
            Shape::Bx(x) => return Some(x),
            Shape::Adt(base, ..) => base,
            Shape::Known(Ty::Struct(sid)) => self.prog.base_of(sid),
            _ => return None,
        };
        if self.prog.is_prelude_struct(base) {
            let name = crate::prelude::unrenamed(&self.prog.structs[base as usize].name);
            match name {
                "String" => return Some(self.known(Ty::Str)),
                "Vec" => {
                    let element = *self.adt_view(root, base).first()?;
                    return Some(self.with(Shape::Slc(element)));
                }
                "RefMut" | "MutexGuard" | "RwLockWriteGuard" | "PeekMut" | "ManuallyDrop" => return self.adt_view(root, base).first().copied(),
                "Rc" | "Arc" | "Ref" | "RwLockReadGuard" if !mutably => return self.adt_view(root, base).first().copied(),
                _ if mutably => return None,
                _ => {}
            }
        }
        if !self.known_in_full(root, 0) {
            return None;
        }
        let ty = self.resolve(root)?;
        if mutably && !self.prog.implements(ty, "DerefMut") {
            return None;
        }
        let target = self.prog.deref_step(ty).filter(|&t| !self.prog.has_param(t))?;
        Some(self.known(target))
    }
}

impl Program {
    /// Whether an object of the text from may become one of the text to: of the same trait or a supertrait (`dyn Debug`
    /// from a `dyn Tr` of `trait Tr: Debug`), with no auto trait that from has not
    #[cold]
    #[inline(never)]
    fn object_upcasts(&self, from: &'static String, to: &str) -> bool {
        let ((source, send, sync), (target, wants_send, wants_sync)) = (crate::types::dyn_autos(from), crate::types::dyn_autos(to));
        let gives = |has: bool, auto: &str| has || self.tdb.gives_auto(self, source, auto) == Some(true);
        if wants_send && !gives(send, "Send") || wants_sync && !gives(sync, "Sync") {
            return false;
        }
        if source == target {
            return true;
        }
        if let (Some((callable, signature)), Some((wanted, other))) = (source.split_once('('), target.split_once('('))
            && signature == other
        {
            return matches!((callable.trim(), wanted.trim()), ("Fn", "FnMut" | "FnOnce") | ("FnMut", "FnOnce"));
        }
        let Some((tr, parts)) = self.dyn_parts(target) else { return false };
        let written = parts.into_iter().filter_map(|(binding, ty)| binding.is_none().then_some(ty));
        match self.object_trait_reference(Ty::Dyn(from), source, &tr) {
            Ok(Some((args, _))) => args.into_iter().eq(written),
            // (a supertrait more than once, with other arguments each: the code generator tells which)
            Err(()) => true,
            Ok(None) => false,
        }
    }
}
