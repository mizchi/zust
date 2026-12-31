//! The number literals (and the elements of an empty `vec![]`) that a bound of one of std's traits types, `store([1, 2])`
//! of `fn store<T: Into<Vec<u8>>>(t: T)`: rustc selects the one impl of std's that fits, and takes the types from it.

use super::{Shape, Solver};
use crate::program::Program;
use crate::types::{Ty, TySyn};

/// The number types (integers, or floats) that a type may be of, None for one that is no number
fn number_kind(t: Ty) -> Option<bool> {
    if t.is_int() { Some(false) } else if t.is_float() { Some(true) } else { None }
}

impl Solver<'_> {
    /// What std's bounds with an argument of a type parameter whose value is v tell of the literals in v, and in the
    /// other type parameters' values that they name
    #[cold]
    #[inline(never)]
    pub(super) fn literals_by_std_bounds(&mut self, generics: &[(String, Vec<String>)], pv: &[Option<u32>], v: u32, bounds: &[String]) {
        for bound in bounds {
            let Some(name) = told_by_std(self.prog, crate::traits::trait_name(bound)) else { continue };
            let Some((_, arguments)) = crate::ast_summary::bound_args(bound) else { continue };
            let [argument] = arguments.as_slice() else { continue };
            if let Some(argument) = self.bound_argument(argument, generics, pv) {
                self.literals_by_std_bound(v, name, argument);
            }
        }
    }

    /// The bounds of a call that the call alone does not tell: `let list: Vec<u8> = convert([1, 2])` of `fn convert<T:
    /// Into<U>, U>(t: T) -> U`, or `let list: Vec<_> = parse(..)` of `fn parse<C: FromIterator<u8>>(..) -> C`. They are
    /// seen again when the body's other expressions have told the types (finish_std_bounds)
    #[cold]
    #[inline(never)]
    pub(super) fn wait_for_std_bounds(&mut self, generics: &[(String, Vec<String>)], pv: &mut [Option<u32>]) {
        for (k, (_, bounds)) in generics.iter().enumerate() {
            let Some(v) = pv.get(k).copied().flatten() else { continue };
            for bound in bounds {
                let Some(name) = told_by_std(self.prog, crate::traits::trait_name(bound)) else { continue };
                let Some((_, arguments)) = crate::ast_summary::bound_args(bound) else { continue };
                let [argument] = arguments.as_slice() else { continue };
                // (a parameter that only bounds name, the T of `fn add<T, C: Extend<T>, I: IntoIterator<Item = T>>(c: C,
                // i: I)`: one variable, which the other bound tells)
                if let TySyn::Named(parameter) = argument
                    && let Some(index) = generics.iter().position(|(generic, _)| generic == parameter)
                    && let Some(slot @ None) = pv.get_mut(index)
                {
                    *slot = Some(self.var());
                }
                let Some(argument) = self.bound_argument(argument, generics, pv) else { continue };
                // (also the parts of a type: the elements of `Vec::new()`, the literals of `vec![0]`)
                if !self.known_in_full(v, 0) || !self.known_in_full(argument, 0) {
                    self.std_bounds.push((v, name, argument));
                }
            }
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn finish_std_bounds(&mut self) {
        for (v, name, argument) in std::mem::take(&mut self.std_bounds) {
            self.literals_by_std_bound(v, name, argument);
        }
    }

    /// The same of a fn's where clauses about other types than a type parameter, `where u8: PartialEq<T>`,
    /// `where I::Item: PartialEq<u8>`
    pub(super) fn literals_by_std_preds(&mut self, generics: &[(String, Vec<String>)], pv: &[Option<u32>], preds: &[(TySyn, String, Vec<String>)]) {
        for (subject, qualifier, bounds) in preds {
            if !qualifier.is_empty() || !bounds.iter().any(|b| b.ends_with('>') && told_by_std(self.prog, crate::traits::trait_name(b)).is_some()) {
                continue;
            }
            if let Some(v) = self.bound_argument(subject, generics, pv) {
                self.literals_by_std_bounds(generics, pv, v, bounds);
            }
        }
    }

    /// The variable of a type that a bound writes, with the type parameters' values; None where it names one without a
    /// value or a projection that cannot be told
    fn bound_argument(&mut self, written: &TySyn, generics: &[(String, Vec<String>)], pv: &[Option<u32>]) -> Option<u32> {
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        if let TySyn::Assoc(base, name) = written
            && let TySyn::Named(parameter) = &**base
            && let Some(k) = names.iter().position(|n| n == parameter)
        {
            let value = pv.get(k).copied().flatten()?;
            return self.assoc_var(value, name);
        }
        let t = self.prog.resolve_param_bound(written, generics, &names).ok()?;
        if matches!(t, Ty::Assoc(_)) {
            return None;
        }
        Some(self.known_g(t, &mut pv.to_vec()))
    }

    fn literals_by_std_bound(&mut self, v: u32, name: &'static str, argument: u32) {
        if self.literal_by_impl_of_other(v, name, argument) {
            return;
        }
        match name {
            "PartialEq" | "PartialOrd" => {
                self.literals_as_other(v, argument, true, 0);
                self.other_as_compared(v, argument, false, name == "PartialEq", 0);
            }
            "Into" => self.literals_converted(v, argument),
            "From" => self.literals_converted(argument, v),
            "Borrow" | "BorrowMut" => {
                // (`&T: Borrow<T>` and `Box<T>: Borrow<T>`, beside `T: Borrow<T>`)
                let (root, lent) = (self.find(v), self.find(argument));
                let pointed = |s: &mut Self, v: u32| s.referent(v).or_else(|| s.pointee(v));
                let from = if pointed(self, lent).is_none() { pointed(self, root).unwrap_or(root) } else { root };
                self.literals_as_other(from, lent, true, 0);
            }
            "Extend" | "FromIterator" => self.elements_by_item(v, argument, name == "Extend"),
            "Sum" | "Product" | "Add" | "Sub" | "Mul" | "Div" | "Rem" | "BitAnd" | "BitOr" | "BitXor"
            | "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign" | "RemAssign" | "BitAndAssign" | "BitOrAssign" | "BitXorAssign" => {
                self.literals_as_other(v, argument, false, 0);
            }
            "SliceIndex" => self.index_literals(v),
            "Index" | "IndexMut" => {
                let root = self.find(v);
                if self.compared_element(root).is_some() {
                    self.index_literals(argument);
                }
            }
            _ => {}
        }
    }

    /// A number literal beside a type with impls of its own for the operator or the comparison, `scale(2.0, v)` of `A:
    /// Mul<B>` with `impl Mul<V> for f32`: of the one number type those impls name
    fn literal_by_impl_of_other(&mut self, v: u32, name: &str, argument: u32) -> bool {
        let (v, argument) = (self.find(v), self.find(argument));
        let (literal, other, literal_first) = match (self.number(v), self.number(argument)) {
            (Some((float, true)), None) => ((v, float), argument, true),
            (None, Some((float, true))) => ((argument, float), v, false),
            _ => return false,
        };
        let prog = self.prog;
        let Some(known @ Ty::Struct(_)) = self.resolve(other) else { return false };
        // (a comparison's impls are kept by their fns)
        if matches!(name, "PartialEq" | "PartialOrd") {
            let mut found = None;
            for &id in if name == "PartialEq" { &prog.peq } else { &prog.pord } {
                let [Ty::Ref(_, left), Ty::Ref(_, right)] = prog.sigs[id as usize].params[..] else { continue };
                let (number, fixed) = if literal_first { (*left, *right) } else { (*right, *left) };
                if number_kind(number) == Some(literal.1) && fixed == known && found.replace(number).is_some_and(|t| t != number) {
                    return false;
                }
            }
            let Some(number) = found else { return false };
            let number = self.known(number);
            return self.one_number(literal.0, number);
        }
        let Some(impls) = prog.impl_targs.get(name) else { return false };
        let mut found = None;
        for (owner, arguments, count) in impls {
            let [asked] = arguments[..] else { continue };
            let (number, fixed) = if literal_first { (*owner, asked) } else { (asked, *owner) };
            if number_kind(number) != Some(literal.1) || !prog.match_ty_exact(fixed, known, &mut vec![None; *count]) {
                continue;
            }
            if found.is_some_and(|t| t != number) {
                return false;
            }
            found = Some(number);
        }
        let Some(number) = found else { return false };
        let number = self.known(number);
        self.one_number(literal.0, number)
    }

    /// The number literals in x and in y, which are compared (or are the two sides of an arithmetic operator), of the
    /// type that the other's has at that place: a number is compared with its own type only, and computes with it only,
    /// so rustc selects `u8: PartialEq<u8>` for `u8: PartialEq<{integer}>`
    fn literals_as_other(&mut self, x: u32, y: u32, compares: bool, depth: u32) {
        if depth > 8 {
            return;
        }
        let (mut x, mut y) = (self.find(x), self.find(y));
        let (left, right) = (self.referent(x), self.referent(y));
        if compares {
            if let (Some(left), Some(right)) = (left, right) {
                return self.literals_as_other(left, right, compares, depth + 1);
            }
        } else {
            // (`&u8 + u8`, `u8 + &u8`)
            x = left.map_or(x, |v| self.find(v));
            y = right.map_or(y, |v| self.find(v));
        }
        if self.one_number(x, y) || !compares {
            return;
        }
        if let (Some(left), Some(right)) = (self.compared_element(x), self.compared_element(y)) {
            return self.literals_as_other(left, right, compares, depth + 1);
        }
        self.literals_of_arguments(x, y, depth);
    }

    /// The literals among the arguments of two instances of one of std's types, or of two tuples: std compares and
    /// converts them with the same arguments only, `None: PartialEq<Option<u8>>`
    fn literals_of_arguments(&mut self, x: u32, y: u32, depth: u32) {
        if let (Some(left), Some(right)) = (self.boxed(x), self.boxed(y)) {
            return self.open_as(left, right, depth + 1);
        }
        let (Some((left, first)), Some((right, second))) = (self.std_instance(x), self.std_instance(y)) else { return };
        if left == right && first.len() == second.len() {
            for (left, right) in first.into_iter().zip(second) {
                self.open_as(left, right, depth + 1);
            }
        }
    }

    /// What nothing has told yet in y, which x is compared with, `Some(1u8): PartialEq<Option<_>>`: x's type at that place
    /// where std compares values of one type only (an Option, a Box, a tuple with another; same), or has one impl for x's
    fn other_as_compared(&mut self, x: u32, y: u32, same: bool, equality: bool, depth: u32) {
        if depth > 8 {
            return;
        }
        let (x, y) = (self.find(x), self.find(y));
        if self.shape[y as usize].is_none() {
            let alone = match self.shape[x as usize] {
                None => same && self.number(x).is_some(),
                Some(shape) => same || self.compared_with_itself(shape, equality),
            };
            if alone && self.number(y).is_none() && depth > 0 {
                self.unify(y, x);
            }
            return;
        }
        if let (Some(left), Some(right)) = (self.referent(x), self.referent(y)) {
            return self.other_as_compared(left, right, same, equality, depth + 1);
        }
        if let (Some(left), Some(right)) = (self.compared_element(x), self.compared_element(y)) {
            return self.other_as_compared(left, right, same, equality, depth + 1);
        }
        if let (Some(left), Some(right)) = (self.boxed(x), self.boxed(y)) {
            return self.other_as_compared(left, right, true, equality, depth + 1);
        }
        let (Some((left, first)), Some((right, second))) = (self.std_instance(x), self.std_instance(y)) else { return };
        if left == right && first.len() == second.len() {
            for (left, right) in first.into_iter().zip(second) {
                self.other_as_compared(left, right, true, equality, depth + 1);
            }
        }
    }

    /// Whether a value of this type (a number, a bool, a char, one of std's types that compares with its own kind alone
    /// or a type of the program's) has one comparison, with its own type
    fn compared_with_itself(&self, shape: Shape, equality: bool) -> bool {
        let prog = self.prog;
        let base = match shape {
            Shape::Bx(_) => return true,
            Shape::Adt(base, ..) => base,
            Shape::Known(Ty::Struct(sid)) => prog.base_of(sid),
            Shape::Known(t) if number_kind(t).is_some() || matches!(t, Ty::Bool | Ty::Char) => u32::MAX,
            _ => return false,
        };
        if base != u32::MAX && (prog.is_tuple(base) || prog.is_prelude_ty(Ty::Struct(base))) {
            // (std compares a text or a list with others, an `Ordering` or an `Option` with none)
            return matches!(prog.structs[base as usize].name.as_str(), "Option" | "Result" | "Rc" | "Arc" | "Ordering" | "Reverse")
                || prog.is_tuple(base);
        }
        let Shape::Known(t) = shape else { return false };
        let fns = if equality { &prog.peq } else { &prog.pord };
        let other = fns.iter().any(|&id| {
            matches!(prog.sigs[id as usize].params[..], [Ty::Ref(_, left), Ty::Ref(_, right)] if *left == t && *right != t)
        });
        !other && (base == u32::MAX
            || prog.structs[base as usize].args.is_empty() && prog.implements(t, if equality { "PartialEq" } else { "PartialOrd" }))
    }

    /// What a Box holds
    fn boxed(&mut self, v: u32) -> Option<u32> {
        let v = self.find(v);
        match self.shape[v as usize]? {
            Shape::Bx(inner) => Some(inner),
            Shape::Known(Ty::Box(inner)) => Some(self.known(*inner)),
            _ => None,
        }
    }

    /// What a Box, an Rc or an Arc points at
    pub(super) fn pointee(&mut self, v: u32) -> Option<u32> {
        if let Some(inner) = self.boxed(v) {
            return Some(inner);
        }
        let (base, arguments) = self.std_instance(v)?;
        matches!(self.prog.structs[base as usize].name.as_str(), "Rc" | "Arc").then(|| arguments.first().copied())?
    }

    /// The base and the arguments of an instance of one of std's types or a tuple
    fn std_instance(&mut self, v: u32) -> Option<(u32, Vec<u32>)> {
        let v = self.find(v);
        let prog = self.prog;
        let (base, args) = match self.shape[v as usize]? {
            Shape::Adt(base, first, count) => (base, self.adt_vars_of(first, count)),
            Shape::Known(Ty::Struct(sid)) if !prog.structs[sid as usize].args.is_empty() => {
                (prog.base_of(sid), prog.structs[sid as usize].args.iter().map(|&t| self.known(t)).collect())
            }
            _ => return None,
        };
        (prog.is_tuple(base) || prog.struct_item.get(base as usize).is_some_and(|&item| item >= prog.prelude_from)).then_some((base, args))
    }

    /// Whether x and y are two numbers, one of them a literal whose type is not told: then of the other's type
    fn one_number(&mut self, x: u32, y: u32) -> bool {
        let (x, y) = (self.find(x), self.find(y));
        match (self.number(x), self.number(y)) {
            (Some((float, left)), Some((other, right))) if float == other && (left || right) => {
                self.unify(x, y);
                true
            }
            _ => false,
        }
    }

    /// Whether v is a number: a float's, and whether it is a literal without a type yet
    pub(super) fn number(&self, v: u32) -> Option<(bool, bool)> {
        match self.shape[v as usize] {
            None if self.int_lit[v as usize] => Some((false, true)),
            None if self.float_lit[v as usize] => Some((true, true)),
            Some(Shape::Known(t)) => Some((number_kind(t)?, false)),
            _ => None,
        }
    }

    /// What the reference v holds the address of
    pub(super) fn referent(&mut self, v: u32) -> Option<u32> {
        match self.shape[v as usize]? {
            Shape::Ref(_, inner) => Some(inner),
            Shape::Known(Ty::Ref(_, inner)) => Some(self.known(*inner)),
            _ => None,
        }
    }

    /// The element of a sequence that std compares with others of another kind (a slice, an array, a Vec, a VecDeque; a
    /// reference to one of the first two)
    fn compared_element(&mut self, v: u32) -> Option<u32> {
        let v = match self.referent(v) {
            Some(inner) => {
                let inner = self.find(inner);
                matches!(self.shape[inner as usize]?, Shape::Arr(..) | Shape::Slc(_) | Shape::Known(Ty::Array(..) | Ty::Slice(_))).then_some(inner)?
            }
            None => v,
        };
        self.listed_element(v)
    }

    /// The element of a slice, an array, a Vec or a VecDeque
    fn listed_element(&mut self, v: u32) -> Option<u32> {
        match self.shape[v as usize]? {
            Shape::Arr(element, _) | Shape::Slc(element) => Some(element),
            Shape::Adt(base, first, 1) if self.is_vec(base) || self.is_std_deque(base) => Some(self.adt_args[first as usize]),
            Shape::Known(Ty::Struct(sid)) if self.is_vec(self.prog.base_of(sid)) || self.is_std_deque(self.prog.base_of(sid)) => {
                let &element = self.prog.structs[sid as usize].args.first()?;
                Some(self.known(element))
            }
            Shape::Known(Ty::Array(element, _) | Ty::Slice(element)) => Some(self.known(*element)),
            _ => None,
        }
    }

    /// `V: Into<T>`: the literals in the value v, of the one source that std's `From` impls of T take of v's kind
    pub(crate) fn literals_converted(&mut self, v: u32, target: u32) {
        if self.prog.user_traits.contains("From") {
            return;
        }
        let (v, target) = (self.find(v), self.find(target));
        let Some(shape) = self.shape[target as usize] else { return };
        // (a number of another type may convert into it but for these: `{integer}: Into<u16>` is open, u8 or u16)
        if let Shape::Known(t @ (Ty::U8 | Ty::I8 | Ty::F32)) = shape {
            if self.number(v) == Some((t.is_float(), true)) {
                self.unify(v, target);
            }
            return;
        }
        // (`From<[T; 2]> for (T, T)`, and back)
        if self.array_as_tuple(v, target, false) || self.array_as_tuple(target, v, true) {
            return;
        }
        // (a pointer to a slice, `Box<[T]>`: from an array or a Vec)
        let boxed = self.boxed(target);
        let (name, arguments) = match (boxed, self.std_instance(target)) {
            (Some(inner), _) => ("Box", vec![inner]),
            (None, Some((base, arguments))) => (self.prog.structs[base as usize].name.as_str(), arguments),
            // (an address of bytes: `[127, 0, 0, 1]` for an `IpAddr`, and with a port for a `SocketAddr`)
            (None, None) => {
                match shape {
                    // (std's: a program may have an `Ipv4Addr` of its own)
                    Shape::Known(Ty::Struct(sid)) if self.prog.is_prelude_struct(sid) => {
                        self.address_literals(v, crate::prelude::unrenamed(&self.prog.structs[sid as usize].name));
                    }
                    Shape::Known(t) if number_kind(t).is_some() => {}
                    _ => self.literals_as_other(v, target, true, 0),
                }
                return;
            }
        };
        // (std's `From<T> for T`)
        let same = match (self.std_instance(v), self.std_instance(target)) {
            (Some((from, _)), Some((into, _))) => from == into,
            _ => boxed.is_some() && self.boxed(v).is_some(),
        };
        if same {
            let inner = self.find(arguments[0]);
            let nested = |s: &mut Self, v: u32| s.std_instance(v).is_some_and(|(base, _)| s.is_std_option(base));
            if name == "Option" && nested(self, inner) {
                // (an `Option<Option<T>>` is of itself or of an `Option<T>`: `None` tells neither)
                let Some(&held) = self.std_instance(v).as_ref().and_then(|(_, held)| held.first()) else { return };
                let held = self.find(held);
                if self.shape[held as usize].is_some() || self.number(held).is_some() {
                    let other = if nested(self, held) { target } else { inner };
                    self.literals_as_other(v, other, true, 0);
                }
            } else if name == "Option" && self.shape[v as usize].is_some() && (self.shape[inner as usize].is_some() || self.number(inner).is_some()) {
                self.unify(v, target);
            } else {
                self.literals_as_other(v, target, true, 0);
            }
            return;
        }
        let list = match self.referent(v) {
            Some(inner) => self.find(inner),
            None => v,
        };
        match name {
            // (the prelude's `Cow<[T]>` is by the element)
            "Vec" | "VecDeque" | "BinaryHeap" | "BTreeSet" | "HashSet" | "LinkedList" | "Cow" => {
                if let Some(element) = self.listed_element(list) {
                    self.open_as(element, arguments[0], 0);
                }
            }
            "HashMap" | "BTreeMap" if arguments.len() >= 2 => {
                if let Some(element) = self.listed_element(list)
                    && let Some((pair, entry)) = self.std_instance(element)
                    && self.prog.is_tuple(pair) && entry.len() == 2
                {
                    self.open_as(entry[0], arguments[0], 0);
                    self.open_as(entry[1], arguments[1], 0);
                }
            }
            "Box" | "Rc" | "Arc" => {
                // (an array by value or a slice's reference, `From<[T; N]>` and `From<&[T]>`, not an array's reference;
                // `From<Box<T>> for Rc<T>`, else a pointer to the value)
                let inner = self.find(arguments[0]);
                let array = |s: &Self, v: u32| matches!(s.shape[v as usize], Some(Shape::Arr(..) | Shape::Known(Ty::Array(..))));
                if let Some(asked) = self.slice_element(inner) {
                    if let Some(element) = self.listed_element(list).filter(|_| list == v || !array(self, list)) {
                        self.open_as(element, asked, 0);
                    }
                } else if name != "Box" && let Some(held) = self.boxed(v) {
                    self.open_as(held, inner, 0);
                } else {
                    self.open_as(v, inner, 0);
                }
            }
            "Option" | "Cell" | "RefCell" | "UnsafeCell" | "Mutex" | "RwLock" | "OnceCell" | "OnceLock" | "Poll" => {
                // (`T: From<u8>` given `None`)
                let inner = self.find(arguments[0]);
                if self.shape[inner as usize].is_none() && self.number(inner).is_none() && self.referent(v).is_none() {
                    self.unify(inner, v);
                } else {
                    self.open_as(v, inner, 0);
                }
            }
            _ => {}
        }
    }

    /// The elements of the array and those of the tuple that std converts into one another
    /// (from_tuple: the tuple is given, the array asked for)
    fn array_as_tuple(&mut self, array: u32, tuple: u32, from_tuple: bool) -> bool {
        let Some(Shape::Arr(..) | Shape::Known(Ty::Array(..))) = self.shape[array as usize] else { return false };
        let Some((_, parts)) = self.std_instance(tuple).filter(|&(base, _)| self.prog.is_tuple(base)) else { return false };
        let Some(element) = self.listed_element(array) else { return false };
        for part in parts {
            let (given, asked) = if from_tuple { (part, element) } else { (element, part) };
            self.open_as(given, asked, 0);
        }
        true
    }

    /// The element of a slice's type
    fn slice_element(&mut self, v: u32) -> Option<u32> {
        let v = self.find(v);
        matches!(self.shape[v as usize]?, Shape::Slc(_) | Shape::Known(Ty::Slice(_))).then(|| self.listed_element(v))?
    }

    /// The bytes of an address, `[127, 0, 0, 1]` where an `IpAddr` is made of it, or `([127, 0, 0, 1], 80)` where a
    /// `SocketAddr` is, or the one number an `Ipv4Addr` or an `Ipv6Addr` is made of
    fn address_literals(&mut self, v: u32, name: &str) {
        let v = self.find(v);
        if let Some(number) = match name { "Ipv4Addr" => Some(Ty::U32), "Ipv6Addr" => Some(Ty::U128), _ => None } {
            let number = self.known(number);
            if self.one_number(v, number) {
                return;
            }
        }
        let mut parts = |s: &mut Self, list: u32| {
            let list = s.find(list);
            let Some(Shape::Arr(element, len)) = s.shape[list as usize] else { return };
            let part = match (name, len) {
                ("Ipv4Addr" | "IpAddr" | "SocketAddrV4" | "SocketAddr", 4) | ("Ipv6Addr" | "IpAddr" | "SocketAddrV6" | "SocketAddr", 16) => Ty::U8,
                ("Ipv6Addr" | "IpAddr" | "SocketAddrV6" | "SocketAddr", 8) => Ty::U16,
                _ => return,
            };
            let part = s.known(part);
            s.one_number(element, part);
        };
        match name {
            "Ipv4Addr" | "Ipv6Addr" | "IpAddr" => parts(self, v),
            "SocketAddr" => {
                if let Some((base, pair)) = self.std_instance(v)
                    && self.prog.is_tuple(base) && let [address, port] = pair[..]
                {
                    parts(self, address);
                    let number = self.known(Ty::U16);
                    self.one_number(port, number);
                }
            }
            _ => {}
        }
    }

    /// `V: Extend<A>` or `V: FromIterator<A>` of one of std's collections: its elements are the items
    /// (`Vec<T>: Extend<&T>` is one more impl: an item that may be a reference tells nothing there)
    fn elements_by_item(&mut self, v: u32, item: u32, extends: bool) {
        let v = self.find(v);
        let item = self.find(item);
        let Some((base, arguments)) = self.std_instance(v) else { return };
        // (not told yet, `add(Vec::new(), [1u8])` of `fn add<T, C: Extend<T>, I: IntoIterator<Item = T>>`; or a `&T`,
        // which is the element or is copied into it)
        if extends && (self.shape[item as usize].is_none() && self.number(item).is_none() || self.referent(item).is_some()) {
            if self.prog.is_prelude_struct(base)
                && matches!(crate::prelude::unrenamed(&self.prog.structs[base as usize].name),
                    "Vec" | "VecDeque" | "BinaryHeap" | "BTreeSet" | "HashSet" | "LinkedList" | "HashMap" | "BTreeMap")
            {
                self.extend_bound(base, &arguments, item);
            }
            return;
        }
        match self.prog.structs[base as usize].name.as_str() {
            "Vec" | "VecDeque" | "BinaryHeap" | "BTreeSet" | "HashSet" | "LinkedList" => self.open_as(arguments[0], item, 0),
            "HashMap" | "BTreeMap" if arguments.len() >= 2 => {
                if let Some((pair, entry)) = self.std_instance(item)
                    && self.prog.is_tuple(pair) && entry.len() == 2
                {
                    self.open_as(arguments[0], entry[0], 0);
                    self.open_as(arguments[1], entry[1], 0);
                }
            }
            _ => {}
        }
    }

    /// v of the type of other, where nothing has told it yet; else only its literals
    fn open_as(&mut self, v: u32, other: u32, depth: u32) {
        let (v, other) = (self.find(v), self.find(other));
        if self.shape[v as usize].is_none() && self.number(v).is_none() {
            self.unify(v, other);
        } else {
            self.literals_as_other(v, other, true, depth);
        }
    }

    /// `V: Index<I, Output = X>` of one of std's lists: the element of an integer's index is X, that of a range's in X.
    /// Whether V is one
    pub(super) fn indexed_by_std_bound(&mut self, v: u32, bound: &str, generics: &[(String, Vec<String>)], pv: &[Option<u32>]) -> bool {
        if self.prog.user_traits.contains("Index") {
            return false;
        }
        let v = self.find(v);
        let Some(element) = self.listed_element(v) else { return false };
        let Some((_, arguments)) = crate::ast_summary::bound_args(bound) else { return true };
        let [index] = arguments.as_slice() else { return true };
        let Some(index) = self.bound_argument(index, generics, pv) else { return true };
        for (name, written) in crate::ast_summary::assoc_bindings(bound) {
            let Some(output) = self.bound_argument(&written, generics, pv).filter(|_| name == "Output") else { continue };
            if self.number(index).is_some() {
                self.open_as(element, output, 0);
            } else if self.std_instance(index).is_some() && let Some(asked) = self.slice_element(output) {
                self.open_as(element, asked, 0);
            }
        }
        true
    }

    /// A slice's index, or the ends of a range of them: usize
    fn index_literals(&mut self, v: u32) {
        let v = self.find(v);
        let index = self.known(Ty::Usize);
        if self.one_number(v, index) {
            return;
        }
        if let Some((base, ends)) = self.std_instance(v)
            && matches!(self.prog.structs[base as usize].name.as_str(), "Range" | "RangeInclusive" | "RangeFrom" | "RangeTo" | "RangeToInclusive")
            && let [end] = ends[..]
        {
            self.one_number(end, index);
        }
    }
}

/// The trait's name, where literals_by_std_bound knows it and it is std's
fn told_by_std(prog: &Program, name: &str) -> Option<&'static str> {
    const NAMES: [&str; 29] = [
        "PartialEq", "PartialOrd", "Into", "From", "Borrow", "BorrowMut", "Extend", "FromIterator", "Sum", "Product", "SliceIndex", "Index", "IndexMut",
        "Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor",
        "AddAssign", "SubAssign", "MulAssign", "DivAssign", "RemAssign", "BitAndAssign", "BitOrAssign", "BitXorAssign",
    ];
    NAMES.iter().find(|&&known| known == name).copied().filter(|name| !prog.user_traits.contains(*name))
}
