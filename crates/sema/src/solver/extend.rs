//! `items.extend(more)` of std's collections. std has two impls for each, `impl Extend<T> for Vec<T>` and
//! `impl<'a, T: Copy> Extend<&'a T> for Vec<T>`: what the item of `more` tells of the element, and the element of the item.

use super::{Shape, Solver};
use crate::types::Ty;

/// When a call's types are looked at
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Extending {
    /// At the call: what is not told yet waits
    Call,
    /// At the call, whose items are references to a type that the generic fn writes with a type parameter without `Copy`
    Uncopied,
    /// Where the element's type is needed, or at the body's end: the last time
    End,
}

/// Where the items of an `Extend` come from
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Items {
    /// The argument of `extend`, an IntoIterator
    Of(u32),
    /// The item itself, the A of a bound `C: Extend<A>`
    Are(u32),
}

/// What a call's types tell
#[derive(Clone, Copy, PartialEq, Eq)]
enum Told {
    /// The impl, whose types the elements took
    Impl,
    /// Not yet which one
    Waits,
    /// No impl takes the item: that is the error, not the elements that nothing tells
    Never,
}

impl Solver<'_> {
    /// `v.extend(arg)` with v one of std's collections, base with these arguments: the elements of a Vec, a set, a deque, a
    /// list or a heap, the pairs of a map. Whether the call waits for a later use
    pub fn extend_collection(&mut self, base: u32, args: &[u32], arg: u32) -> bool {
        self.extend_by(base, args, Items::Of(arg))
    }

    /// The call that waits last, of items that are references to what is not Copy
    pub fn extends_uncopied(&mut self) {
        if let Some((elements, items)) = self.extends.pop()
            && self.extend_told(&elements, items, Extending::Uncopied) != Told::Impl
        {
            self.extends.push((elements, items));
        }
    }

    /// The calls whose element is v, which a method is called on: rustc needs its type here
    #[cold]
    #[inline(never)]
    pub fn extends_needed(&mut self, v: u32) {
        let waiting = std::mem::take(&mut self.extends);
        for (elements, items) in waiting {
            let needed = elements.iter().any(|&element| self.find(element) == v);
            if !needed || self.extend_told(&elements, items, Extending::End) != Told::Impl {
                self.extends.push((elements, items));
            }
        }
    }

    /// `C: Extend<item>` of a call whose C is one of std's collections
    pub(super) fn extend_bound(&mut self, base: u32, args: &[u32], item: u32) {
        self.extend_by(base, args, Items::Are(item));
    }

    fn extend_by(&mut self, base: u32, args: &[u32], items: Items) -> bool {
        let count = match crate::prelude::unrenamed(&self.prog.structs[base as usize].name) {
            "HashMap" | "BTreeMap" => 2,
            _ => 1,
        };
        let Some(elements) = args.get(..count).map(<[u32]>::to_vec) else { return false };
        let waits = self.extend_told(&elements, items, Extending::Call) != Told::Impl;
        if waits {
            self.extends.push((elements, items));
        }
        waits
    }

    /// The items of arg are of the type item, as a bound says
    pub fn given_items_are(&mut self, arg: u32, item: Ty) {
        if let Some(given) = self.given_item(arg) {
            let told = self.known(item);
            self.extend_items_are(&[given], &[told]);
        }
    }

    /// The calls that waited, seen again: a later expression may have told the item or the element
    #[cold]
    #[inline(never)]
    pub fn retry_extends(&mut self, when: Extending) {
        let mut waiting = std::mem::take(&mut self.extends);
        // (one that is told may tell another: `refs.extend(&values)` before `map.extend(values.iter().cloned())`)
        loop {
            let before = waiting.len();
            waiting.retain(|(elements, items)| self.extend_told(elements, *items, Extending::Call) != Told::Impl);
            if waiting.len() == before {
                if when != Extending::End {
                    break;
                }
                let Some(told) = waiting.iter().position(|(elements, items)| self.extend_told(elements, *items, when) == Told::Impl) else { break };
                waiting.remove(told);
            }
        }
        if when != Extending::End {
            self.extends = waiting;
            return;
        }
        for (elements, items) in waiting {
            if self.extend_told(&elements, items, when) == Told::Never {
                for element in elements {
                    if self.is_untold(element) {
                        let unit = self.known(Ty::Unit);
                        self.unify(element, unit);
                    }
                }
            }
        }
    }

    fn extend_told(&mut self, elements: &[u32], items: Items, when: Extending) -> Told {
        let item = match items {
            Items::Of(arg) => match self.given_item(arg) {
                Some(item) => item,
                None if when == Extending::End && self.known_in_full(arg, 0) => return Told::Never,
                None => return Told::Waits,
            },
            Items::Are(item) => item,
        };
        let items = match elements {
            [_] => vec![item],
            _ => {
                let pair = self.prog.tuple_base(elements.len());
                let root = self.find(item);
                match self.shape[root as usize] {
                    // (`m.extend(xs.map(|x| x.into()))`: the pair of the map)
                    None if self.number(root).is_some() => return Told::Never,
                    None if when != Extending::End => return Told::Waits,
                    None | Some(Shape::Adt(..) | Shape::Known(Ty::Struct(_))) => {}
                    Some(_) => return Told::Never,
                }
                let other = match self.shape[root as usize] {
                    Some(Shape::Adt(base, ..)) => base != pair,
                    Some(Shape::Known(Ty::Struct(sid))) => self.prog.base_of(sid) != pair,
                    _ => false,
                };
                if other {
                    return Told::Never;
                }
                self.adt_view(item, pair)
            }
        };
        if items.len() != elements.len() {
            return Told::Never;
        }
        let referents: Option<Vec<u32>> = items.iter().map(|&item| self.shared_referent(item)).collect();
        let Some(referents) = referents else {
            // (an item with no type yet may still be a `&T`)
            if when != Extending::End && items.iter().any(|&item| self.is_untold(item)) {
                return Told::Waits;
            }
            self.extend_items_are(&items, elements);
            return Told::Impl;
        };
        // (by the depth of the references: `Vec<&str>` with items `&&str` copies them)
        let told: Vec<Option<bool>> = elements.iter().zip(&items).map(|(&element, &item)| self.copies_element(element, item)).collect();
        let copies = if told.contains(&Some(true)) {
            true
        } else if told.contains(&Some(false)) {
            false
        } else if referents.iter().any(|&referent| self.is_copy(referent, 0) == Some(false)) {
            false
        } else if when == Extending::Uncopied || when == Extending::End && referents.iter().any(|&referent| self.of_uncopied_parameter(referent)) {
            false
        } else if when == Extending::End && !self.in_program() {
            true
        } else {
            return Told::Waits;
        };
        self.extend_items_are(if copies { &referents } else { &items }, elements);
        Told::Impl
    }

    fn extend_items_are(&mut self, items: &[u32], elements: &[u32]) {
        for (&item, &element) in items.iter().zip(elements) {
            // (another type is the call's error, or a coercion's; a literal is no reference)
            let (literal, other) = (self.find(item), self.find(element));
            let literal = self.number(literal).is_some_and(|(_, open)| open) && self.shape[other as usize].is_some() && self.number(other).is_none();
            if !literal && !self.clash(item, element) && !self.items_coerce(item, element, 0) {
                self.unify(element, item);
            }
        }
    }

    fn is_untold(&mut self, v: u32) -> bool {
        let root = self.find(v);
        self.shape[root as usize].is_none() && self.number(root).is_none()
    }

    fn shared_referent(&mut self, v: u32) -> Option<u32> {
        let root = self.find(v);
        match self.shape[root as usize]? {
            Shape::Ref(false, inner) => Some(inner),
            Shape::Known(Ty::Ref(false, inner)) => Some(self.known(*inner)),
            _ => None,
        }
    }

    /// Whether the item, a `&T`, is copied into the elements (true) or is one (false), by the references that both have
    fn copies_element(&mut self, element: u32, item: u32) -> Option<bool> {
        let (mut element, mut item) = (element, item);
        for _ in 0..8 {
            let (left, right) = (self.shared_referent(element), self.shared_referent(item));
            match (left, right) {
                (Some(l), Some(r)) => (element, item) = (l, r),
                // (an element that is no `&_`, for an item that is still one)
                (None, Some(_)) => return (!self.is_untold(element)).then_some(true),
                (Some(_), None) => return (!self.is_untold(item)).then_some(false),
                (None, None) => return (!self.is_untold(element) && !self.is_untold(item)).then_some(false),
            }
        }
        None
    }

    /// Whether a value of v's type is Copy, as far as it is told
    fn is_copy(&mut self, v: u32, depth: u32) -> Option<bool> {
        if depth > 8 {
            return None;
        }
        let root = self.find(v);
        match self.shape[root as usize] {
            None => self.number(root).map(|_| true),
            Some(Shape::Known(Ty::Str | Ty::Slice(_) | Ty::Dyn(_) | Ty::Box(_)) | Shape::Slc(_) | Shape::Bx(_)) => Some(false),
            Some(Shape::Known(Ty::Struct(base)) | Shape::Adt(base, ..)) if self.prog.is_always_copy(base) => Some(true),
            Some(Shape::Known(t)) => Some(self.prog.implements(t, "Copy")),
            Some(Shape::Ref(mutable, _)) => Some(!mutable),
            Some(Shape::Ptr(..)) => Some(true),
            Some(Shape::Arr(element, _)) => self.is_copy(element, depth + 1),
            Some(Shape::Adt(base, start, len)) => {
                if self.never_copy_std(base) {
                    return Some(false);
                }
                if self.known_in_full(root, 0) {
                    let t = self.resolve(root)?;
                    return Some(self.prog.implements(t, "Copy"));
                }
                // (a tuple or an Option of what is not Copy is not)
                let by_parts = self.prog.is_tuple(base) || self.prog.structs[base as usize].name == "Option";
                let parts = self.adt_vars_of(start, len);
                (by_parts && parts.into_iter().any(|part| self.is_copy(part, depth + 1) == Some(false))).then_some(false)
            }
            Some(_) => None,
        }
    }

    /// Whether the type is made of one that a type parameter without a `Copy` bound has in this instance of the generic fn:
    /// for rustc `Option<T>` is not Copy then, whatever the instance's T is. (By the types alone: only where nothing else
    /// tells, as a `u8` of the body's own is the instance's T too)
    fn of_uncopied_parameter(&mut self, v: u32) -> bool {
        fn holds(prog: &crate::program::Program, t: Ty, given: Ty, depth: u32) -> bool {
            t == given || depth < 8 && match t {
                Ty::Array(element, _) => holds(prog, *element, given, depth + 1),
                Ty::Struct(sid) => !prog.is_always_copy(sid) && prog.structs[sid as usize].args.iter().any(|&arg| holds(prog, arg, given, depth + 1)),
                _ => false,
            }
        }
        if self.env.params.is_empty() {
            return false;
        }
        let Some(root) = self.root else { return false };
        let Some(t) = self.resolve(v) else { return false };
        let prog = self.prog;
        self.env.params.iter().any(|(name, given)| holds(prog, t, *given, 0) && prog.lacks_copy_bound(root, name))
    }

    /// Whether the body is the program's, not the prelude's
    fn in_program(&self) -> bool {
        self.root.is_none_or(|root| self.prog.item_of.get(root as usize).copied().flatten().is_none_or(|item| item < self.prog.prelude_from))
    }

    /// The item of `arg: IntoIterator`
    fn given_item(&mut self, arg: u32) -> Option<u32> {
        let root = self.find(arg);
        let prog = self.prog;
        match self.shape[root as usize]? {
            Shape::Known(t) => {
                let item = (!prog.user_traits.contains("IntoIterator")).then(|| prog.std_into_iter_assoc(t, "Item")).flatten()
                    .or_else(|| prog.assoc_of_trait(t, "Item", "IntoIterator"))
                    .or_else(|| prog.assoc_of_trait(t, "Item", "Iterator"))
                    .or_else(|| prog.assoc_of(t, "Item"))?;
                Some(self.known(item))
            }
            // (`&mut it` of an iterator, and a box of one)
            Shape::Ref(true, inner) | Shape::Bx(inner) if self.is_iterator(inner) => self.assoc_var(inner, "Item"),
            _ => self.into_iter_item(arg).or_else(|| self.assoc_var(arg, "Item")),
        }
    }

    fn is_iterator(&mut self, v: u32) -> bool {
        let root = self.find(v);
        match self.shape[root as usize] {
            Some(Shape::Known(t)) => self.prog.implements(t, "Iterator"),
            Some(Shape::Adt(base, ..)) => self.prog.std_method(base, "next").is_some(),
            _ => false,
        }
    }
}
