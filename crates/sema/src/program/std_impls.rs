//! What std's impls with a type argument, or a binding, give its own types: `str: PartialEq<String>`, `u8: Add<&u8>`,
//! `Vec<T>: AsMut<[T]>`, `&Vec<T>: IntoIterator<Item = &T>`. The prelude declares most of these traits without their
//! parameter, so `implements` reads the trait alone

use super::{PathTail, Program};
use crate::types::{Ty, intern};

/// How a type of std's holds items: by which kind, and of what
enum Seq {
    Slice,
    Array,
    Vec,
    Deque,
    Cow,
}

/// What `IntoIterator` gives of a collection: its items, by value or as references, or a map's pairs
struct Items {
    by: Option<bool>,
    key: Option<Ty>,
    item: Ty,
}

impl Program {
    /// Whether std's trait n of these arguments (`PartialEq<U>`, `Add<U>`, `DoubleEndedIterator`) surely has no impl
    /// for t, a type of std's. A program's type in t or among the arguments may have one of its own
    /// (`written`: the arguments are those the bound's text names, no type that a call's literals gave)
    pub fn std_impl_lacks(&self, t: Ty, n: &str, given: &[Ty], written: bool) -> bool {
        // (what is no iterator is no double-ended one)
        if n == "DoubleEndedIterator" {
            return !self.user_traits.contains(n) && !matches!(t, Ty::Dyn(_) | Ty::Ref(_, Ty::Dyn(_)) | Ty::Box(Ty::Dyn(_)))
                && (!self.implements(t, "Iterator") || self.only_forward(t, 0));
        }
        if self.user_traits.contains(n) || self.std_head(t).is_none() || self.names_own(t, 0) || given.iter().any(|&u| self.names_own(u, 0)) {
            return false;
        }
        let [u] = *given else {
            return given.is_empty() && self.std_plain_lacks(t, n);
        };
        let holds = match n {
            "PartialEq" => self.std_compares(t, u, false, written, 0),
            "PartialOrd" => self.std_compares(t, u, true, written, 0),
            "AsMut" => self.std_as_mut(t, u, written),
            "RangeBounds" => match (self.std_from_head(t), self.first_arg(t)) {
                (Some("Range" | "RangeInclusive"), Some(end)) => {
                    let end = match end { Ty::Ref(false, end) if !matches!(u, Ty::Ref(..)) => *end, _ => end };
                    self.apart(end, u, written).then_some(false)
                }
                _ => None,
            },
            _ => self.std_computes(t, n.strip_suffix("Assign").unwrap_or(n), u, n.ends_with("Assign"), written),
        };
        holds == Some(false)
    }

    /// Whether t is an iterator of std's that surely has no `DoubleEndedIterator`: a hash map's, one that goes on until
    /// a closure says so, one that repeats, or an adapter over one of those
    pub(super) fn only_forward(&self, t: Ty, depth: u32) -> bool {
        let inner = match t {
            Ty::Ref(true, inner) | Ty::Box(inner) => *inner,
            Ty::Struct(sid) if self.is_prelude_struct(sid) => match self.std_name(sid) {
                "HmIter" | "HmIterMut" | "HmKeys" | "HmValues" | "HmValuesMut" | "HmIntoIter" | "HmIntoKeys" | "HmIntoValues"
                    | "HmSetIter" | "SetIntoIter" | "Scan" | "MapWhile" | "TakeWhile" | "SkipWhile" | "Cycle"
                    | "__IterSuccessors" | "__IterFromFn" | "__IterRepeatWith" | "RangeFrom" | "IoLines" | "IoBytes" | "ReadDir"
                    | "SplitNStr" | "__RSplitNStr" | "__SplitNChars" | "SplitNFn" | "__RSplitNFn" | "SliceSplitN" | "SliceRSplitN" => return true,
                "Zip" | "Chain" => return depth < 16 && self.structs[sid as usize].args.iter().any(|&side| self.only_forward(side, depth + 1)),
                "Map" | "Filter" | "FilterMap" | "Enumerate" | "Take" | "Skip" | "Cloned" | "Copied" | "Inspect"
                    | "Peekable" | "Fuse" | "Rev" | "StepBy" => match self.first_arg(t) {
                    Some(inner) => inner,
                    None => return false,
                },
                _ => return false,
            },
            _ => return false,
        };
        depth < 16 && self.only_forward(inner, depth + 1)
    }

    /// The same of a trait without arguments that `implements` does not know the answer of
    fn std_plain_lacks(&self, t: Ty, n: &str) -> bool {
        match n {
            // (`&mut R: Read` where R is)
            "Read" | "BufRead" | "Write" => matches!(t, Ty::Ref(true, inner) if !matches!(inner, Ty::Dyn(_) | Ty::Slice(Ty::U8)) && self.std_from_head(*inner).is_some() && !self.implements(*inner, n)),
            "Error" => self.std_from_head(t) == Some("Arc") && self.first_arg(t).is_some_and(|inner| self.std_from_head(inner).is_some() && !self.implements(inner, n)),
            _ => false,
        }
    }

    /// A type of the program's is in t
    fn names_own(&self, t: Ty, depth: u32) -> bool {
        match t {
            _ if depth > 16 => true,
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.names_own(*i, depth + 1),
            Ty::Struct(sid) => {
                let base = self.base_of(sid);
                self.struct_item.get(base as usize).is_some_and(|&item| item < self.prelude_from) && !self.is_tuple(base)
                    || self.structs[sid as usize].args.iter().any(|&a| self.names_own(a, depth + 1))
            }
            Ty::Dyn(_) => true,
            _ => false,
        }
    }

    fn first_arg(&self, t: Ty) -> Option<Ty> {
        match t {
            Ty::Struct(sid) => self.structs[sid as usize].args.first().copied(),
            _ => None,
        }
    }

    /// Whether a and b are one type, a lifetime that a trait object's text writes apart (`dyn Tr<'_>` and `dyn Tr<'a>`):
    /// two objects of one trait may be one
    pub(super) fn same_type(&self, a: Ty, b: Ty) -> bool {
        a == b || match (a, b) {
            (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => m == n && self.same_type(*x, *y),
            (Ty::Box(x), Ty::Box(y)) | (Ty::Slice(x), Ty::Slice(y)) => self.same_type(*x, *y),
            (Ty::Array(x, n), Ty::Array(y, m)) => n == m && self.same_type(*x, *y),
            (Ty::Dyn(x), Ty::Dyn(y)) => {
                let ((x, x_send, x_sync), (y, y_send, y_sync)) = (crate::types::dyn_autos(x), crate::types::dyn_autos(y));
                (x_send, x_sync) == (y_send, y_sync) && crate::traits::trait_name(x) == crate::traits::trait_name(y)
            }
            (Ty::Struct(x), Ty::Struct(y)) if self.base_of(x) == self.base_of(y) => {
                let (x, y) = (&self.structs[x as usize].args, &self.structs[y as usize].args);
                !x.is_empty() && x.len() == y.len() && x.iter().zip(y).all(|(&x, &y)| self.same_type(x, y))
            }
            _ => false,
        }
    }

    /// `apart` of two types that nobody wrote: an i32 or an f64 may be a literal's
    pub fn surely_apart(&self, a: Ty, b: Ty) -> bool {
        self.apart(a, b, false)
    }

    /// Whether a (what a call gives) and b (what a bound asks) are surely two types. An i32 or an f64 may be what
    /// inference gave a literal, unless its turbofish or the bound's text wrote it
    pub(super) fn apart(&self, a: Ty, b: Ty, written: bool) -> bool {
        let both = |x: Ty, y: Ty| x.is_int() && y.is_int() || x.is_float() && y.is_float();
        if a == b {
            return false;
        }
        if both(a, b) {
            let told = |t: Ty| !matches!(t, Ty::I32 | Ty::F64);
            return (told(a) || crate::traits::EXPLICIT_ARGS.with(|flag| flag.get())) && (told(b) || written);
        }
        match (a, b) {
            (Ty::Ref(m, x), Ty::Ref(n, y)) => m != n || self.apart(*x, *y, written),
            (Ty::Box(x), Ty::Box(y)) | (Ty::Slice(x), Ty::Slice(y)) => self.apart(*x, *y, written),
            (Ty::Array(x, n), Ty::Array(y, m)) => n != m || self.apart(*x, *y, written),
            (Ty::Ptr(..), Ty::Ptr(..)) | (Ty::Fn(_), Ty::Fn(_)) => false,
            (Ty::Dyn(_), Ty::Dyn(_)) => !self.same_type(a, b),
            (Ty::Struct(x), Ty::Struct(y)) if self.base_of(x) == self.base_of(y) => {
                let (x, y) = (&self.structs[x as usize].args, &self.structs[y as usize].args);
                x.len() == y.len() && x.iter().zip(y).any(|(&x, &y)| self.apart(x, y, written))
            }
            _ => self.types_apart(a, b, false, 0),
        }
    }

    /// Whether the text types of the program may be a Path's, an OsStr's or an OsString's, which zustc's prelude has as
    /// aliases of str and String
    fn text_aliased(&self) -> bool {
        ["Path", "OsStr", "OsString"].iter().any(|&name| self.aliases.contains_key(name))
    }

    /// Whether std gives `t: PartialEq<u>` (`ord`: PartialOrd). None where that is not certain
    fn std_compares(&self, t: Ty, u: Ty, ord: bool, written: bool, depth: u32) -> Option<bool> {
        let tr = if ord { "PartialOrd" } else { "PartialEq" };
        if depth > 16 {
            return None;
        }
        if t == u {
            return Some(self.implements(t, tr));
        }
        let (Some(a), Some(b)) = (self.std_head(t), self.std_head(u)) else { return None };
        // (a path's text, a Pin's pointer, compared by what it points at, and proc_macro's Ident, with any text)
        let other = |h: &str| matches!(h, "PathBuf" | "Path" | "__CowPath" | "__CowOsStr" | "__CowOwned" | "Components" | "CStr" | "CString" | "Pin" | "Ident");
        if other(a) || other(b) || a == b && matches!(a, "fn" | "*") {
            return None;
        }
        let owned = |h: &str| matches!(h, "String" | "__CowStr");
        let text = |t: Ty, h: &str| owned(h) || matches!(t, Ty::Str | Ty::Ref(_, Ty::Str));
        if (text(t, a) || text(u, b)) && self.text_aliased() {
            return None;
        }
        let shared = |t: Ty| !matches!(t, Ty::Ref(true, _));
        if text(t, a) && text(u, b) && (owned(a) || owned(b)) {
            return Some(!ord && shared(t) && shared(u));
        }
        // (`impl<A: PartialEq<B>, B> PartialEq<&mut B> for &A` and the like; an order is of two of one kind)
        if let (Ty::Ref(m, x), Ty::Ref(n, y)) = (t, u) {
            let of_items = |t: Ty| matches!(t, Ty::Slice(_));
            if m == n || !ord {
                match self.std_compares(*x, *y, ord, written, depth + 1) {
                    Some(false) if !of_items(*x) && !of_items(*y) => return Some(false),
                    Some(false) => {}
                    holds => return holds,
                }
            } else {
                return Some(false);
            }
        }
        // (a sequence with another kind of sequence, or with a reference to one, whose items compare)
        if !ord && let (Some((k, x, r)), Some((l, y, s))) = (self.std_seq(t), self.std_seq(u)) {
            let kinds = match (k, r, l, s) {
                (Seq::Vec, None, Seq::Vec | Seq::Slice, None) | (Seq::Vec, None, Seq::Slice, Some(_)) | (Seq::Vec, None, Seq::Array, None | Some(false)) => true,
                (Seq::Slice, _, Seq::Vec, None) | (Seq::Slice, _, Seq::Array, None) => true,
                (Seq::Slice, None, Seq::Slice, None) => true,
                (Seq::Array, None, Seq::Array | Seq::Slice, None) | (Seq::Array, None, Seq::Slice, Some(_)) => true,
                (Seq::Cow, None, Seq::Vec, None) | (Seq::Cow, None, Seq::Slice, Some(_)) => true,
                (Seq::Slice, Some(_), Seq::Cow, None) | (Seq::Vec, None, Seq::Cow, None) | (Seq::Cow, None, Seq::Cow, None) => return None,
                (Seq::Deque, None, Seq::Deque | Seq::Vec, None) | (Seq::Deque, None, Seq::Slice, Some(_)) | (Seq::Deque, None, Seq::Array, _) => true,
                _ => false,
            };
            if !kinds {
                return Some(false);
            }
            // (two arrays of two lengths are never compared)
            if let (Ty::Array(_, n), Ty::Array(_, m)) = (t, u) && n != m {
                return Some(false);
            }
            return if self.apart(x, y, written) { self.std_compares(x, y, false, written, depth + 1) } else { None };
        }
        if matches!((a, b), ("IpAddr", "Ipv4Addr" | "Ipv6Addr") | ("Ipv4Addr" | "Ipv6Addr", "IpAddr")) {
            return Some(true);
        }
        (a != b || self.apart(t, u, written)).then_some(false)
    }

    /// The name that std gives the prelude's struct sid, whatever a program's own of the name made of it here
    fn std_name(&self, sid: u32) -> &str {
        crate::prelude::unrenamed(&self.structs[self.base_of(sid) as usize].name)
    }

    /// std_from_head, or the name of another struct of std's
    fn std_head(&self, t: Ty) -> Option<&str> {
        self.std_from_head(t).or_else(|| match t {
            Ty::Struct(sid) if self.is_prelude_struct(sid) => Some(self.std_name(sid)),
            _ => None,
        })
    }

    /// The kind and the items of a sequence of std's, and whether it is behind a reference
    fn std_seq(&self, t: Ty) -> Option<(Seq, Ty, Option<bool>)> {
        let (t, behind) = match t { Ty::Ref(m, inner) => (*inner, Some(m)), _ => (t, None) };
        Some(match t {
            Ty::Slice(e) => (Seq::Slice, *e, behind),
            Ty::Array(e, _) => (Seq::Array, *e, behind),
            Ty::Struct(sid) if self.is_prelude_struct(sid) => {
                let kind = match self.std_name(sid) {
                    "Vec" => Seq::Vec,
                    "VecDeque" => Seq::Deque,
                    "Cow" => Seq::Cow,
                    _ => return None,
                };
                let item = self.first_arg(t)?;
                (kind, match item { Ty::Slice(e) => *e, _ => item }, behind)
            }
            _ => return None,
        })
    }

    /// Whether std gives `t: AsMut<u>`
    fn std_as_mut(&self, t: Ty, u: Ty, written: bool) -> Option<bool> {
        let slice = |e: Ty| matches!(u, Ty::Slice(x) if !self.apart(e, *x, written));
        Some(match t {
            Ty::Ref(true, inner) => return self.std_from_head(*inner).and_then(|_| self.std_as_mut(*inner, u, written)),
            Ty::Box(inner) => !self.apart(*inner, u, written),
            Ty::Array(e, _) | Ty::Slice(e) => slice(*e),
            Ty::Struct(sid) if self.is_prelude_struct(sid) => match self.std_name(sid) {
                "Vec" => slice(self.first_arg(t)?) || !self.apart(t, u, written),
                "String" if self.text_aliased() => return None,
                "String" => u == Ty::Str,
                "Pin" | "Path" => return None,
                _ => false,
            },
            Ty::Str if self.text_aliased() => return None,
            Ty::Str => u == Ty::Str,
            _ => false,
        })
    }

    /// Whether std gives `t: Add<u>` and the like of an operator's trait n (`assign`: `AddAssign<u>`)
    fn std_computes(&self, given: Ty, n: &str, u: Ty, assign: bool, written: bool) -> Option<bool> {
        if !matches!(n, "Add" | "Sub" | "Mul" | "Div" | "Rem" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr") {
            return None;
        }
        // (`&u8: Add<u8>`, but no `&u8: AddAssign<u8>`)
        let t = given;
        let (t, lent) = match t { Ty::Ref(_, inner) if inner.is_int() || inner.is_float() => (*inner, matches!(t, Ty::Ref(false, _))), _ => (t, true) };
        if !lent || assign && t != given {
            return Some(false);
        }
        let value = match u { Ty::Ref(false, inner) => *inner, _ => u };
        let (a, b) = (self.std_from_head(t)?, self.std_from_head(value)?);
        let same = |t: Ty, u: Ty| if self.apart(t, u, written) { Some(false) } else { None };
        match a {
            // (a NonZero divides one, and a `u32 * Duration`)
            "int" if b == "NonZero" => None,
            "int" if b == "Duration" && n == "Mul" && !assign => if self.apart(t, Ty::U32, true) { Some(false) } else { None },
            "int" if matches!(n, "Shl" | "Shr") => (b != "int").then_some(false),
            "int" | "float" => if b == a { same(t, value) } else { Some(false) },
            "String" if self.text_aliased() => None,
            "String" => Some(n == "Add" && matches!(u, Ty::Ref(false, Ty::Str))),
            "Duration" => match n {
                "Add" | "Sub" => Some(b == "Duration" && value == u),
                "Mul" | "Div" => (b != "int").then_some(false),
                _ => Some(false),
            },
            "Instant" | "SystemTime" => Some(matches!(n, "Add" | "Sub") && b == "Duration" && value == u || !assign && n == "Sub" && a == "Instant" && u == t),
            "Wrapping" | "Saturating" => match n {
                "Shl" | "Shr" => (b != "int" || value.is_int() && !matches!(value, Ty::I32 | Ty::Usize)).then_some(false),
                _ if b == a => same(t, value),
                _ if assign && matches!(b, "int") => same(self.first_arg(t)?, value),
                _ => Some(false),
            },
            _ => None,
        }
    }

    /// What `IntoIterator` gives of std's collection t, or of a reference to one
    fn std_items(&self, t: Ty) -> Option<Items> {
        let (of, by) = match t { Ty::Ref(m, inner) => (*inner, Some(m)), _ => (t, None) };
        let one = |item: Ty| Some(Items { by, key: None, item });
        match of {
            Ty::Array(e, _) => one(*e),
            Ty::Slice(e) if by.is_some() => one(*e),
            Ty::Box(Ty::Slice(e)) => one(**e),
            Ty::Struct(sid) if self.is_prelude_struct(sid) => {
                let args = self.structs[sid as usize].args.as_slice();
                match (self.std_name(sid), args) {
                    ("Vec" | "VecDeque" | "LinkedList" | "Option" | "Result", &[e, ..]) => one(e),
                    ("BTreeSet" | "HashSet" | "BinaryHeap", &[e, ..]) if by != Some(true) => one(e),
                    ("BTreeMap" | "HashMap", &[k, v, ..]) => Some(Items { by, key: Some(k), item: v }),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The items' type that std's `IntoIterator` gives of the collection t, where it surely is another than `want`
    pub fn std_item_mismatch(&self, t: Ty, want: Ty, written: bool) -> Option<Ty> {
        if self.user_traits.contains("IntoIterator") {
            return None;
        }
        let Some(Items { by, key, item }) = self.std_items(t) else {
            let item = self.normalize(t, "Iterator", "Item").filter(|&item| !self.has_param(item) && !self.mentions_assoc(item))?;
            return self.apart(item, want, written).then_some(item);
        };
        let reference = |m: bool, e: Ty| Ty::Ref(m, intern(e));
        let apart = |m: Option<bool>, e: Ty, want: Ty| match (m, want) {
            (None, _) => self.apart(e, want, written),
            (Some(m), Ty::Ref(n, want)) => m != n || self.apart(e, *want, written),
            _ => true,
        };
        let Some(key) = key else {
            return apart(by, item, want).then(|| by.map_or(item, |m| reference(m, item)));
        };
        if let Ty::Struct(sid) = want && self.is_tuple(self.base_of(sid)) && let &[k, v] = self.structs[sid as usize].args.as_slice()
            && !apart(by.map(|_| false), key, k) && !apart(by, item, v)
        {
            return None;
        }
        let pair = vec![by.map_or(key, |_| reference(false, key)), by.map_or(item, |m| reference(m, item))];
        self.instantiate(self.tuple_base(2), pair).ok().map(Ty::Struct)
    }

    /// The `Output` that std's `Index<index>` gives of the collection or the text t, or the `Target` of std's Deref of t,
    /// where it surely is another type than `want`
    pub(super) fn std_place_mismatch(&self, t: Ty, tr: &str, index: &[Ty], name: &str, want: Ty, written: bool) -> Option<Ty> {
        let got = match (tr, name, index) {
            ("Deref" | "DerefMut", "Target", []) if !self.user_traits.contains("Deref") => self.probe_step(t)?,
            ("Index" | "IndexMut", "Output", &[index]) if !self.user_traits.contains("Index") => {
                let range = matches!(index, Ty::Struct(sid) if self.is_prelude_struct(sid)
                    && matches!(self.std_name(sid), "Range" | "RangeInclusive" | "RangeFrom" | "RangeTo" | "RangeToInclusive" | "RangeFull"));
                match (self.std_from_head(t)?, t) {
                    ("String" | "str", _) if range => Ty::Str,
                    ("[;]", Ty::Array(element, _)) | ("[]", Ty::Slice(element)) => if range { Ty::Slice(element) } else { *element },
                    ("Vec", _) if range => Ty::Slice(intern(self.first_arg(t)?)),
                    ("Vec" | "VecDeque", _) if index == Ty::Usize => self.first_arg(t)?,
                    ("HashMap" | "BTreeMap", Ty::Struct(sid)) => *self.structs[sid as usize].args.get(1)?,
                    _ => return None,
                }
            }
            _ => return None,
        };
        (self.told(got) && self.apart(got, want, written)).then_some(got)
    }

    /// The bound's trait, by its last segment: whether it is one that `std_impl_lacks` may know more of than
    /// `implements`
    pub(super) fn judged_by_impls(bound: &str) -> Option<&str> {
        let n = bound.split(['<', '(']).next().unwrap_or(bound).trim();
        let n = n.path_tail().unwrap_or(n);
        let known = if bound.contains('<') {
            matches!(n, "PartialEq" | "PartialOrd" | "AsMut" | "RangeBounds" | "Add" | "Sub" | "Mul" | "Div" | "Rem" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr"
                | "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign" | "RemAssign" | "BitAndAssign" | "BitOrAssign" | "BitXorAssign" | "ShlAssign" | "ShrAssign"
                | "FromIterator" | "Extend" | "Sum" | "Product")
        } else {
            matches!(n, "DoubleEndedIterator" | "Read" | "BufRead" | "Write" | "Error")
        };
        known.then_some(n)
    }
}
