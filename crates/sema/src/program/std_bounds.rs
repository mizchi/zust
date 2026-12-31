//! std's traits as bounds of a where clause on other than a type parameter (`where I::Item: Display`, `where
//! Vec<T>: Clone`): whether the type the clause names for a call's arguments surely does not implement the trait

use super::{FnSig, PathTail, Program};
use crate::types::{Ty, TySyn};

impl Program {
    /// std_bound_fails, as the error of a call of the fn of `sig`
    pub(super) fn std_bound_error(&self, t: Ty, tr: &str, sig: &FnSig, names: &[&str], args: &[Ty]) -> Option<String> {
        let failed = self.std_bound_fails(t, tr, &|given| self.pred_subject(given, "", sig, names, args))?;
        let shown = crate::traits::hide_default_hasher(&crate::traits::unrenamed_prelude_names(&self.tn(t).replace("__u_", "")));
        Some(format!("the trait bound `{shown}: {}` is not satisfied {}", crate::traits::bound_text(&failed), crate::traits::SOLVED_NO))
    }

    /// The std bound `tr`, its type arguments as `resolve` reads them, that `t` surely does not meet. None when it
    /// holds or cannot be told: a closure or a type with a parameter or a placeholder in it, a trait whose impls std
    /// gives to any type (`Borrow`, `Any`), a callable, or a bound whose own arguments are not known
    pub fn std_bound_fails(&self, t: Ty, tr: &str, resolve: &dyn Fn(&TySyn) -> Option<Ty>) -> Option<String> {
        let n = tr.split(['<', '(']).next().unwrap_or(tr).trim();
        let n = n.path_tail().unwrap_or(n);
        if tr.starts_with(['?', '\'']) || tr.starts_with(crate::types::CONST_GENERIC)
            || matches!(n, "BorrowMut" | "Any" | "Fn" | "FnMut" | "FnOnce" | "AsyncFn" | "AsyncFnMut" | "AsyncFnOnce" | "Sized")
            || !(self.told(t) || n == "DoubleEndedIterator" && !self.user_traits.contains(n) && self.only_forward(t, 0))
        {
            return None;
        }
        if self.path_bound_holds(t, tr) {
            return None;
        }
        let mut item = None;
        let mut inputs = vec![];
        let text = if !tr.contains('<') {
            n.to_string()
        } else {
            let (_, given) = crate::ast_summary::bound_args(tr)?;
            // (its bindings are left out, `Iterator<Item = u8>`, `Add<Output = T>`: the trait itself)
            let given = given.iter().map(|syn| resolve(syn).filter(|&a| self.told(a))).collect::<Option<Vec<_>>>()?;
            if let [one] = given.as_slice() {
                item = self.std_item_impl(t, n, *one);
            }
            let text = if given.is_empty() { n.to_string() } else { format!("{n}<{}>", given.iter().map(|&a| self.tn(a)).collect::<Vec<_>>().join(", ")) };
            inputs = given;
            text
        };
        // (std's Borrow, whose blanket impls `implements` does not know)
        if n == "Borrow" {
            return matches!(*inputs, [q] if self.tdb.excludes_standard_borrow(self, t, q)).then_some(text);
        }
        if n == "DoubleEndedIterator" {
            return self.std_impl_lacks(t, n, &[], true).then_some(text);
        }
        let no = if let Some(holds) = item {
            !holds
        } else if self.std_impl_lacks(t, n, &inputs, true) {
            true
        } else if let Some(lacks) = self.std_type_lacks(t, &text) {
            lacks
        } else if t == Ty::Unit && crate::traits::unit_judged(n) {
            self.tdb.holds_in(self, t, &text, &[], &[]) == crate::traits::Ans::No
        } else {
            !self.implements(t, &text)
        };
        no.then_some(text)
    }

    /// Whether std gives t the bound tr on a Path, an OsStr, an OsString or a PathBuf (`Component: AsRef<OsStr>`,
    /// `&PathBuf: Into<OsString>`, `Cow<Path>: Borrow<Path>`). The first two are zustc's str and an OsString its String,
    /// so the trait's argument tells it by its name alone
    #[cold]
    pub fn path_bound_holds(&self, t: Ty, tr: &str) -> bool {
        if !["Path", "OsStr", "OsString", "PathBuf"].iter().any(|name| super::names_word(tr, name)) {
            return false;
        }
        let Some((n, given)) = crate::ast_summary::bound_args(tr) else { return false };
        let n = n.path_tail().unwrap_or(&n);
        let [target] = given.as_slice() else { return false };
        if self.user_traits.contains(n) {
            return false;
        }
        let mut refs = 0;
        let mut inner = t;
        while let Ty::Ref(mutable, i) = inner {
            if mutable && n == "Into" {
                return false;
            }
            inner = *i;
            refs += 1;
        }
        let of = match inner {
            Ty::Str => "str",
            Ty::Struct(sid) if self.is_prelude_struct(sid) => match crate::prelude::unrenamed(&self.structs[self.base_of(sid) as usize].name) {
                "Rc" | "Arc" if self.structs[sid as usize].args.first() == Some(&Ty::Str) => "shared",
                name => name,
            },
            Ty::Box(Ty::Str) => "box",
            _ => return false,
        };
        let to_path = matches!(of, "str" | "String" | "PathBuf" | "Component" | "Components" | "__PathIter" | "__CowOsStr" | "__CowPath" | "__BoxPath" | "box" | "shared");
        let to_os_str = to_path && of != "__CowPath" && of != "__BoxPath";
        let owned = match target {
            TySyn::Named(name) if name == "std::ffi::OsString" => true,
            TySyn::Named(name) if name == "OsString" => matches!(self.aliases.get(name), Some((_, TySyn::Named(of))) if of == "String"),
            _ => false,
        };
        let path_buf = || matches!(self.resolve(target), Ok(Ty::Struct(sid)) if self.is_prelude_struct(sid) && self.structs[sid as usize].name == "PathBuf");
        match (n, self.text_target(target)) {
            ("AsRef", Some(super::TextTarget::Path)) => to_path,
            ("AsRef", Some(super::TextTarget::OsStr)) => to_os_str,
            ("Borrow", Some(super::TextTarget::Path)) => matches!(of, "PathBuf" | "__CowPath" | "__BoxPath" | "shared") && refs == 0,
            ("Borrow", Some(super::TextTarget::OsStr)) => matches!(of, "String" | "__CowOsStr" | "box" | "shared") && refs == 0,
            // (`impl<T: ?Sized + AsRef<OsStr>> From<&T> for OsString`, and for PathBuf)
            ("Into", None) if refs > 0 => to_os_str && (owned || path_buf()),
            ("Into", None) if owned => matches!(of, "String" | "PathBuf" | "__CowOsStr" | "box"),
            ("Into", None) => matches!(of, "String" | "__CowPath" | "__BoxPath") && path_buf(),
            _ => false,
        }
    }

    /// Whether t surely lacks std's trait n with the arguments that the bound tr of a call of a fn with the type
    /// parameters `names`, given `args`, asks (std_impl_lacks, std_item_impl)
    pub(super) fn std_bound_lacks(&self, t: Ty, n: &str, tr: &str, names: &[&str], args: &[Ty]) -> bool {
        // (whatever the closures of its adapters are)
        if n == "DoubleEndedIterator" && self.only_forward(t, 0) {
            return !self.user_traits.contains(n);
        }
        if !self.told(t) {
            return false;
        }
        let mut given = vec![];
        if tr.contains('<') {
            let Some((_, inputs)) = crate::ast_summary::bound_args(tr) else { return false };
            for syn in &inputs {
                match self.resolve_g(syn, names).ok().map(|x| self.subst(x, args)) {
                    Some(x) if self.told(x) => given.push(x),
                    _ => return false,
                }
            }
            if given.is_empty() {
                return false;
            }
        }
        let written = !names.iter().any(|&name| crate::program::names_word(tr, name));
        match (n, given.as_slice()) {
            ("FromIterator" | "Extend" | "Sum" | "Product", &[item]) => {
                self.item_impl_by(t, n, item, &|a, b| !self.apart(a, b, written)) == Some(false)
            }
            _ => self.std_impl_lacks(t, n, &given, written),
        }
    }

    /// The error of fn base's first where clause on other than a parameter that no impl and no where clause of the
    /// calling generic fn gives for these arguments, whatever the caller's type parameters are (`where Self::Item:
    /// PartialEq<I::Item>` of an iterator over a `T` without PartialEq)
    #[cold]
    pub(super) fn caller_lacks_clause(&self, base: u32, args: &[Ty]) -> Option<String> {
        let sig = &self.sigs[base as usize];
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        self.fn_preds.get(&base)?.iter().find_map(|(subject, qualifier, bounds)| {
            let t = self.pred_subject(subject, qualifier, sig, &names, args).filter(|&t| self.names_placeholder(t, 0))?;
            bounds.iter().find_map(|b| self.tdb.caller_lacks(self, t, b, "", Some(base), &names, args))
        })
    }

    /// Whether t implements `tr<item>` of a trait whose argument is an iterator's item: FromIterator, Extend, Sum or
    /// Product. None for another trait, or where that is not certain
    pub fn std_item_impl(&self, t: Ty, tr: &str, item: Ty) -> Option<bool> {
        self.item_impl_by(t, tr, item, &|a, b| self.same_type(a, b))
    }

    /// std_item_impl by what `same(a, b)` says of t's element a and the item's b, which may leave open whether a literal
    /// has one type or the other: by the program's impls for t, `impl FromIterator<u8> for Bag`, and by std's
    fn item_impl_by(&self, t: Ty, tr: &str, item: Ty, same: &dyn Fn(Ty, Ty) -> bool) -> Option<bool> {
        if !matches!(tr, "FromIterator" | "Extend" | "Sum" | "Product") || self.user_traits.contains(tr) {
            return None;
        }
        let programs = matches!(t, Ty::Struct(sid) if self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&item| item < self.prelude_from));
        // (`impl Sum for D` is of `Sum<Self>`; only an impl with arguments is in impl_targs)
        let mut own = programs && self.sums_itself(t, tr);
        if own && !self.surely_apart(t, item) {
            return same(t, item).then_some(true);
        }
        for (of, args, count) in self.impl_targs.get(tr).into_iter().flatten() {
            let mut solved = vec![None; *count];
            if !crate::traits::mtch(self, *of, t, &mut solved, false, 0) {
                continue;
            }
            let &[asked] = args.as_slice() else { return None };
            if crate::traits::mtch(self, asked, item, &mut solved, false, 0) {
                return Some(true);
            }
            if !self.surely_apart(self.partial_subst(asked, &solved), item) {
                return None;
            }
            own = true;
        }
        // (a type of the program's within a std one, `Option<N>` of `Option<u8>`s, that has no impl of the trait at all)
        if programs {
            return (own || !self.implements(t, tr)).then_some(false);
        }
        self.items_by_std(t, tr, item, same)
    }

    /// Whether a type of the program's has an impl of Sum or Product that writes no argument, `impl Sum for D`
    fn sums_itself(&self, t: Ty, tr: &str) -> bool {
        let (Ty::Struct(sid), Some(method)) = (t, match tr { "Sum" => Some("sum"), "Product" => Some("product"), _ => None }) else { return false };
        let key = format!("{}::{method}", self.structs[self.base_of(sid) as usize].name);
        self.method(sid, method).into_iter().chain(self.overloads.get(&key).into_iter().flatten().copied()).any(|f| {
            let sig = &self.sigs[f as usize];
            sig.impl_trait.as_deref().is_some_and(|of| !of.contains('<') && of.path_tail().unwrap_or(of) == tr)
                && sig.self_ty.is_none_or(|of| crate::traits::mtch(self, of, t, &mut vec![None; sig.generics.len()], false, 0))
        })
    }

    /// item_impl_by std's impls alone. None for a type that is not listed
    fn items_by_std(&self, t: Ty, tr: &str, item: Ty, same: &dyn Fn(Ty, Ty) -> bool) -> Option<bool> {
        let of = |item: Ty| match item {
            Ty::Struct(s) if self.is_prelude_struct(s) => (crate::prelude::unrenamed(&self.structs[self.base_of(s) as usize].name), self.structs[s as usize].args.as_slice()),
            _ => ("", &[][..]),
        };
        // (what a String takes: chars and strings)
        let text = |item: Ty| match item {
            Ty::Char | Ty::Ref(false, Ty::Char | Ty::Str) | Ty::Box(Ty::Str) => true,
            _ => matches!(of(item).0, "String" | "__CowStr" | "__CowOsStr" | "Cow" | "__CowOwned"),
        };
        let extend = tr == "Extend";
        // (a collection extended by references copies them)
        let takes = |e: Ty| same(e, item) || extend && matches!(item, Ty::Ref(false, i) if same(e, *i)) && self.implements(e, "Copy");
        if matches!(tr, "Sum" | "Product") {
            let by = |t: Ty| same(t, item) || matches!(item, Ty::Ref(false, i) if same(t, *i));
            return match (t, of(t)) {
                (t, _) if t.is_int() || t.is_float() => Some(by(t)),
                (_, ("Duration" | "Wrapping" | "Saturating", _)) => Some(by(t)),
                (_, ("Option", &[v])) => Some(matches!(of(item), ("Option", &[i]) if self.item_impl_by(v, tr, i, same) != Some(false))),
                (_, ("Result", &[v, e])) => Some(matches!(of(item), ("Result", &[i, f]) if same(e, f) && self.item_impl_by(v, tr, i, same) != Some(false))),
                (_, ("String" | "Vec" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap" | "LinkedList", _)) => Some(false),
                (Ty::Bool | Ty::Char | Ty::Unit | Ty::Str | Ty::Ref(..), _) => Some(false),
                _ => None,
            };
        }
        match (t, of(t)) {
            (Ty::Unit, _) => Some(item == Ty::Unit),
            (_, ("String", _)) => Some(text(item)),
            (Ty::Box(Ty::Str), _) | (_, ("__CowStr", _)) if !extend => Some(text(item)),
            (_, ("Vec" | "VecDeque" | "LinkedList", &[e])) => Some(takes(e)),
            (_, ("BinaryHeap" | "BTreeSet", &[e])) => Some(takes(e) && self.std_bound_fails(e, "Ord", &|_| None).is_none()),
            (_, ("HashSet", &[e, ..])) => Some(takes(e) && ["Eq", "Hash"].iter().all(|tr| self.std_bound_fails(e, tr, &|_| None).is_none())),
            (_, (map @ ("HashMap" | "BTreeMap"), &[k, v, ..])) => {
                let pair = match item {
                    Ty::Struct(s) if self.is_tuple(s) => self.structs[s as usize].args.as_slice(),
                    _ => return Some(false),
                };
                let copied = |i: Ty, e: Ty| matches!(i, Ty::Ref(false, i) if same(e, *i)) && self.implements(e, "Copy");
                let key: &[&str] = if map == "HashMap" { &["Eq", "Hash"] } else { &["Ord"] };
                Some(matches!(*pair, [a, b] if same(k, a) && same(v, b) || extend && copied(a, k) && copied(b, v))
                    && key.iter().all(|tr| self.std_bound_fails(k, tr, &|_| None).is_none()))
            }
            (_, ("Option", &[v])) if !extend => Some(matches!(of(item), ("Option", &[i]) if self.item_impl_by(v, tr, i, same) != Some(false))),
            (_, ("Result", &[v, e])) if !extend => {
                Some(matches!(of(item), ("Result", &[i, f]) if same(e, f) && self.item_impl_by(v, tr, i, same) != Some(false)))
            }
            // (`impl<A: Default + Extend<X>, B: Default + Extend<Y>> FromIterator<(X, Y)> for (A, B)`)
            (Ty::Struct(parts), _) if !extend && self.is_tuple(parts) => {
                let parts = &self.structs[parts as usize].args;
                let Ty::Struct(pair) = item else { return Some(false) };
                let items = &self.structs[pair as usize].args;
                Some(self.is_tuple(pair) && items.len() == parts.len() && parts.iter().zip(items).all(|(&part, &item)| self.item_impl_by(part, "Extend", item, same) != Some(false)))
            }
            (Ty::Struct(cow), (_, &[e, ..])) if !extend && self.is_prelude_cow_slice(self.base_of(cow)) => Some(same(e, item)),
            // (a path of what is one: no number, bool or char)
            (_, ("PathBuf", _)) => {
                let item = match item { Ty::Ref(_, i) => *i, i => i };
                (item.is_int() || item.is_float() || matches!(item, Ty::Bool | Ty::Char | Ty::Unit)).then_some(false)
            }
            (_, ("Rc" | "Arc", &[Ty::Slice(e)])) if !extend => Some(same(*e, item)),
            (Ty::Box(Ty::Slice(e)), _) if !extend => Some(same(**e, item)),
            (t, _) if t.is_int() || t.is_float() => Some(false),
            (Ty::Bool | Ty::Char | Ty::Str | Ty::Ref(..), _) => Some(false),
            _ => None,
        }
    }

    /// Whether the generic type of std's t, or an array, lacks std's plain trait tr, by what std's impl asks of the
    /// type's arguments. None for any other type or trait, which `implements` answers
    fn std_type_lacks(&self, t: Ty, tr: &str) -> Option<bool> {
        let Ty::Struct(sid) = t else { return None };
        let base = self.base_of(sid);
        if self.struct_item.get(base as usize).is_none_or(|&item| item < self.prelude_from) || self.user_traits.contains(tr) {
            return None;
        }
        let args = &self.structs[sid as usize].args;
        let any = |tr: &str| args.iter().any(|&a| self.std_bound_fails(a, tr, &|_| None).is_some());
        let name = crate::prelude::unrenamed(&self.structs[base as usize].name);
        // (a range counts by its ends' Step)
        if let ("Range" | "RangeInclusive" | "RangeFrom", "Iterator" | "DoubleEndedIterator" | "ExactSizeIterator", &[end]) = (name, tr, args.as_slice())
            && !end.is_int() && end != Ty::Char
        {
            return Some(!matches!(end, Ty::Struct(s) if matches!(self.structs[s as usize].name.as_str(), "Ipv4Addr" | "Ipv6Addr") && self.is_prelude_struct(s)));
        }
        // (`impl Default for Rc<str>` and `for Rc<[T]>`)
        if tr == "Default" && matches!(name, "Rc" | "Arc") && matches!(args.as_slice(), [Ty::Str | Ty::Slice(_)]) {
            return Some(false);
        }
        // (a Pin is compared and hashed by what its pointer points at, whatever the pointer)
        if name == "Pin" && crate::traits::refute::COMPARES.contains(&tr) && let Some(target) = args.first().and_then(|&pointer| self.own_deref_target(pointer)) {
            return Some(self.std_bound_fails(target, tr, &|_| None).is_some());
        }
        Some(match crate::traits::refute::std_impl_asks(name, tr)? {
            b'x' => true,
            b'=' => any(tr),
            b'c' => any("Copy"),
            b'b' => any("Copy") || any(tr),
            _ => false,
        })
    }

    /// Whether a value of type t has fields that a closure may capture alone: a tuple's or a struct's of the program's
    pub fn has_places(&self, t: Ty) -> bool {
        match t {
            Ty::Ref(_, inner) | Ty::Box(inner) => self.has_places(*inner),
            Ty::Struct(sid) => {
                let (d, base) = (&self.structs[sid as usize], self.base_of(sid));
                let own = self.struct_item.get(base as usize).is_some_and(|&item| item < self.prelude_from);
                d.placeholder.is_none() && !d.is_enum && !self.is_closure(base) && (own || self.is_tuple(sid))
            }
            _ => false,
        }
    }

    /// Whether a value of type t is surely not Copy: a closure that uses it by value holds it so
    pub fn surely_moves(&self, t: Ty) -> bool {
        match t {
            // (a `&mut` that a closure uses is borrowed again)
            Ty::Ref(..) => false,
            _ if self.names_placeholder(t, 0) => self.tdb.caller_lacks(self, t, "Copy", "", None, &[], &[]).is_some(),
            _ => self.std_bound_fails(t, "Copy", &|_| None).is_some(),
        }
    }

    /// Whether the program compares a type with one that is not itself, `impl PartialEq<u8> for N`, by which a type of
    /// std's with an N in it may be compared too
    pub fn compares_with_others(&self) -> bool {
        [&self.peq, &self.pord].into_iter().flatten().any(|&id| {
            self.item_of.get(id as usize).copied().flatten().is_some_and(|item| item < self.prelude_from)
                && !matches!(self.sigs[id as usize].params.as_slice(), [a, b] if a == b)
        })
    }

    /// Nothing in t is left open: a parameter, a placeholder, a projection or a closure
    pub(super) fn told(&self, t: Ty) -> bool {
        !self.has_param(t) && !self.mentions_assoc(t) && !self.names_placeholder(t, 0) && !self.holds_closure(t, 0)
    }

    /// A closure is in t
    fn holds_closure(&self, t: Ty, depth: u32) -> bool {
        match t {
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.holds_closure(*i, depth + 1),
            Ty::Struct(s) => {
                self.closure_of_struct.contains_key(&self.base_of(s)) || depth < 16 && self.structs[s as usize].args.iter().any(|&a| self.holds_closure(a, depth + 1))
            }
            _ => false,
        }
    }
}
