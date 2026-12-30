use super::*;

impl Cx<'_> {
    /// Format the reflection name separately from diagnostics and TypeId.
    #[cold]
    pub(crate) fn runtime_type_name(&self, t: Ty) -> String {
        self.reflected_type(t, 0)
    }

    fn reflected_type(&self, t: Ty, depth: usize) -> String {
        // A hoisted local can shadow a name on its enclosing method's
        // self type. Bound the walk even if that maps back to this owner.
        if depth > 64 {
            return self.prog.tn(t);
        }
        let nested = |ty| self.reflected_type(ty, depth + 1);
        match t {
            Ty::Param(_) => "_".into(),
            Ty::Dyn(name) => self.reflected_object(name, depth).unwrap_or_else(|| self.prog.tn(t)),
            Ty::Ref(m, ty) => format!("&{}{}", if m { "mut " } else { "" }, nested(*ty)),
            Ty::Ptr(m, ty) => format!("*{} {}", if m { "mut" } else { "const" }, nested(*ty)),
            Ty::Slice(ty) => format!("[{}]", nested(*ty)),
            Ty::Array(ty, n) => format!("[{}; {n}]", nested(*ty)),
            Ty::Box(ty) => format!("alloc::boxed::Box<{}>", nested(*ty)),
            Ty::Struct(sid) => {
                let base = self.prog.base_of(sid);
                let def = &self.prog.structs[sid as usize];
                if let Some(&f) = self.prog.closure_of_struct.get(&base) {
                    return self.reflected_fn(f, depth + 1);
                }
                if self.prog.is_tuple(base) {
                    let fields: Vec<_> = def.fields.iter().map(|f| nested(f.1)).collect();
                    return format!("({}{})", fields.join(", "), if fields.len() == 1 { "," } else { "" });
                }
                let name = &self.prog.structs[base as usize].name;
                let mut path = if self.prog.is_prelude_ty(t) {
                    match (crate::prelude::unrenamed(name), def.args.as_slice()) {
                        ("__CowStr", _) => return "alloc::borrow::Cow<'_, str>".into(),
                        ("Cow", &[element]) => return format!("alloc::borrow::Cow<'_, [{}]>", nested(element)),
                        ("__ArrayIntoIter", &[element, Ty::Array(_, n)]) => return format!("core::array::iter::IntoIter<{}, {n}>", nested(element)),
                        (name, _) => match name.strip_prefix("Atomic") {
                            Some("Ptr" | "") | None => match std_path(name) {
                                Some(path) => path.to_owned(),
                                None => return self.prog.tn(t),
                            },
                            Some(number) => return format!("core::sync::atomic::Atomic<{}>", number.to_ascii_lowercase()),
                        },
                    }
                } else {
                    self.reflected_item(name, depth)
                };
                let lifetimes = self.prog.adt_regions.get(&base).map_or(0, |r| r.lts.len());
                // (std's own, which the prelude leaves out; and its parameters' defaults, which are not shown)
                let lent = matches!(path.as_str(), "alloc::borrow::Cow" | "core::cell::Ref" | "core::cell::RefMut" | "core::slice::iter::Iter" | "core::slice::iter::IterMut"
                    | "core::str::iter::Chars") || path.starts_with("std::sync::poison::") && path.ends_with("Guard");
                let lifetimes = if lent { 1 } else { lifetimes };
                let shown = match path.as_str() {
                    "std::collections::hash::map::HashMap" if def.args.get(2).is_some_and(|&hasher| self.prog.tn(hasher) == "RandomState") => 2,
                    "std::collections::hash::set::HashSet" if def.args.get(1).is_some_and(|&hasher| self.prog.tn(hasher) == "RandomState") => 1,
                    "core::ops::control_flow::ControlFlow" if def.args.get(1) == Some(&Ty::Unit) => 1,
                    "std::sync::lazy_lock::LazyLock" | "core::cell::lazy::LazyCell" if matches!(def.args[..], [value, Ty::Fn(f)] if f.params.is_empty() && f.ret == value && !f.is_unsafe && !f.foreign_abi) => 1,
                    _ => def.args.len(),
                };
                let mut args = vec!["'_".to_owned(); lifetimes];
                for (i, &arg) in def.args.iter().enumerate().take(shown) {
                    if let Some((_, kind)) = self
                        .prog
                        .const_param_tys
                        .get(&base)
                        .and_then(|xs| xs.iter().find(|e| e.0 == i))
                        && let Some(value) = arg.const_argument_bits()
                    {
                        args.push(if kind == "bool" {
                            (value != 0).to_string()
                        } else {
                            value.to_string()
                        });
                    } else {
                        args.push(nested(arg));
                    }
                }
                if !args.is_empty() {
                    path.push_str(&format!("<{}>", args.join(", ")));
                }
                path
            }
            _ => self.prog.tn(t),
        }
    }

    fn reflected_item(&self, name: &str, depth: usize) -> String {
        if let Some((_, owner)) = self.prog.type_name_owners.iter().find(|(n, _)| n == name) {
            return format!("{}::{}", self.reflected_fn(*owner, depth + 1), crate::traits::unhoisted(name));
        }
        let name = crate::traits::unhoisted(name);
        self.prog
            .type_name_crate
            .as_ref()
            .map_or_else(|| name.to_owned(), |root| format!("{root}::{name}"))
    }

    fn reflected_fn(&self, id: u32, depth: usize) -> String {
        let name = &self.prog.names[id as usize];
        if depth > 64 {
            return name.to_owned();
        }
        if let Some(closure) = self.prog.closures.get(&id) {
            return self.reflected_fn(closure.parent, depth + 1) + "::{{closure}}";
        }
        if let Some(owner @ Ty::Struct(_)) = self.prog.sigs[id as usize].self_ty {
            return format!(
                "{}::{}",
                self.reflected_type(owner, depth + 1),
                name.rsplit("::").next().unwrap_or(name)
            );
        }
        self.reflected_item(name, depth)
    }

    /// A fn pointer's representation has erased its binder. For a
    /// directly written type, keep bound lifetimes distinct from 'static.
    pub(crate) fn reflected_signature(&self, ty: Ty, written: &crate::parse::Ty) -> String {
        use crate::parse::Ty as P;
        match (ty, written) {
            (Ty::Fn(f), P::Fn(inputs, output, qualifiers)) if inputs.len() == f.params.len() => {
                let args: Vec<_> = f
                    .params
                    .iter()
                    .zip(inputs)
                    .map(|(&t, p)| self.reflected_signature(t, p))
                    .collect();
                let mut text = format!("{}fn({})", qualifiers.prefix(), args.join(", "));
                if f.ret != Ty::Unit {
                    text.push_str(" -> ");
                    text.push_str(&self.reflected_signature(f.ret, output));
                }
                text
            }
            (Ty::Ref(m, inner), P::Ref(lt, _, child)) if lt.as_deref() != Some("'static") => format!(
                "&'_ {}{}",
                if m { "mut " } else { "" },
                self.reflected_signature(*inner, child)
            ),
            _ => self.runtime_type_name(ty),
        }
    }

    fn reflected_object(&self, text: &str, depth: usize) -> Option<String> {
        use crate::parse::{Bound, GArg, ItemKind, Ty as P};
        let parsed = crate::parse::parse_file(&format!("type Object = dyn {text};")).ok()?;
        let ItemKind::Type(_, _, _, Some(P::Dyn(bounds))) = &parsed.items.first()?.kind else {
            return None;
        };
        let [Bound::Trait(_, path)] = bounds.as_slice() else {
            return None;
        };
        let seg = path.segs.last()?;
        if let Some((inputs, ret)) = &seg.fn_args {
            if !matches!(seg.name.as_str(), "Fn" | "FnOnce" | "FnMut") || self.prog.user_traits.contains(&seg.name) {
                return None;
            }
            let args = inputs
                .iter()
                .map(|p| Some(self.reflected_type(self.parse_ty(p).ok()?, depth + 1)))
                .collect::<Option<Vec<_>>>()?;
            let mut name = format!("dyn core::ops::function::{}({})", seg.name, args.join(", "));
            if let Some(ret) = ret {
                let ty = self.parse_ty(ret).ok()?;
                if ty != Ty::Unit {
                    name.push_str(&format!(" -> {}", self.reflected_type(ty, depth + 1)));
                }
            }
            return Some(name);
        }
        if !self.prog.user_traits.contains(&seg.name) {
            return None;
        }
        let mut args = Vec::new();
        for arg in &seg.args {
            args.push(match arg {
                GArg::Lifetime(_) => "'_".to_string(),
                GArg::Ty(t) => self.reflected_type(self.parse_ty(t).ok()?, depth + 1),
                GArg::Bind(member, t) => format!("{member} = {}", self.reflected_type(self.parse_ty(t).ok()?, depth + 1)),
                _ => return None,
            });
        }
        let mut name = format!("dyn {}", self.reflected_item(&seg.name, depth));
        if !args.is_empty() {
            name.push_str(&format!("<{}>", args.join(", ")));
        }
        Some(name)
    }

    /// A fn item and the future returned by an async closure are lowered
    /// to a pointer and __AsyncFut, respectively. Recover their original
    /// names at a reflection call where the expression is still available.
    pub(crate) fn reflected_argument(&self, id: u32, args: &[&Expr], params: &[Ty]) -> Option<String> {
        let [arg] = args else { return None };
        if self.prog.type_name_wrappers.contains(&id) && matches!(params, [Ty::Fn(_)]) {
            return Some(self.reflected_fn(self.fn_item(arg)?, 0));
        }
        if self.prog.names[id as usize] != "__core_type_name_of_val" {
            return None;
        }
        let Expr::Ref(false, value) = strip_paren(arg) else {
            return None;
        };
        let Expr::Call(f, inputs) = strip_paren(value) else {
            return None;
        };
        let [Ty::Ref(_, Ty::Struct(future))] = params else {
            return None;
        };
        if self.prog.structs[self.prog.base_of(*future) as usize].name != "__AsyncFut" {
            return None;
        }
        let (source, once) = match inputs.as_slice() {
            [] => (&**f, false),
            [arg] => {
                let sig = self.prog.sigs.get(self.fn_item(f)? as usize)?;
                let [Ty::Param(i)] = sig.params.as_slice() else { return None };
                let Ty::Param(j) = sig.ret else { return None };
                let result = &sig.generics.get(j as usize)?.0;
                if !sig.generics.get(*i as usize)?.1.iter().any(|b| {
                    matches!(crate::ast_summary::parse_fn_bound(b), Some((k, ps, crate::types::TySyn::Named(out)))
                        if k == "FnOnce" && ps.is_empty() && out == *result)
                }) {
                    return None;
                }
                (arg, true)
            }
            _ => return None,
        };
        let Ty::Struct(sid) = self.peek(source)? else { return None };
        let &closure = self.prog.closure_of_struct.get(&self.prog.base_of(sid))?;
        if !self.prog.type_name_async.contains(&closure) {
            return None;
        }
        let mut name = self.reflected_fn(closure, 0) + "::{{closure}}";
        if once {
            name.push_str("::{{call_once}}");
        }
        Some(name)
    }
}

/// The path that std's `type_name` gives the prelude's type of the name
#[cold]
fn std_path(name: &str) -> Option<&'static str> {
    Some(match name {
        "Vec" => "alloc::vec::Vec",
        "String" => "alloc::string::String",
        "__CowSized" => "alloc::borrow::Cow",
        "Result" => "core::result::Result",
        "Option" => "core::option::Option",
        "Rc" => "alloc::rcs::rc::Rc",
        "__RcWeak" => "alloc::rcs::rc::Weak",
        "Arc" => "alloc::rcs::arc::Arc",
        "__ArcWeak" => "alloc::rcs::arc::Weak",
        "Cell" => "core::cell::Cell",
        "RefCell" => "core::cell::RefCell",
        "UnsafeCell" => "core::cell::UnsafeCell",
        "OnceCell" => "core::cell::once::OnceCell",
        "Ref" => "core::cell::Ref",
        "RefMut" => "core::cell::RefMut",
        "Mutex" => "std::sync::poison::mutex::Mutex",
        "MutexGuard" => "std::sync::poison::mutex::MutexGuard",
        "RwLock" => "std::sync::poison::rwlock::RwLock",
        "RwLockReadGuard" => "std::sync::poison::rwlock::RwLockReadGuard",
        "RwLockWriteGuard" => "std::sync::poison::rwlock::RwLockWriteGuard",
        "OnceLock" => "std::sync::once_lock::OnceLock",
        "LazyLock" => "std::sync::lazy_lock::LazyLock",
        "LazyCell" => "core::cell::lazy::LazyCell",
        "VecDeque" => "alloc::collections::vec_deque::VecDeque",
        "BinaryHeap" => "alloc::collections::binary_heap::BinaryHeap",
        "LinkedList" => "alloc::collections::linked_list::LinkedList",
        "BTreeMap" => "alloc::collections::btree::map::BTreeMap",
        "BTreeSet" => "alloc::collections::btree::set::BTreeSet",
        "HashMap" => "std::collections::hash::map::HashMap",
        "HashSet" => "std::collections::hash::set::HashSet",
        "Duration" => "core::time::Duration",
        "Instant" => "std::time::Instant",
        "SystemTime" => "std::time::SystemTime",
        "Range" => "core::ops::range::Range",
        "RangeInclusive" => "core::ops::range::RangeInclusive",
        "RangeFrom" => "core::ops::range::RangeFrom",
        "RangeTo" => "core::ops::range::RangeTo",
        "RangeToInclusive" => "core::ops::range::RangeToInclusive",
        "RangeFull" => "core::ops::range::RangeFull",
        "Bound" => "core::ops::range::Bound",
        "ControlFlow" => "core::ops::control_flow::ControlFlow",
        "Ordering" => "core::cmp::Ordering",
        "Reverse" => "core::cmp::Reverse",
        "PhantomData" => "core::marker::PhantomData",
        "ManuallyDrop" => "core::mem::manually_drop::ManuallyDrop",
        "MaybeUninit" => "core::mem::maybe_uninit::MaybeUninit",
        "Wrapping" => "core::num::wrapping::Wrapping",
        "NonZero" => "core::num::nonzero::NonZero",
        "NonNull" => "core::ptr::non_null::NonNull",
        "Pin" => "core::pin::Pin",
        "Poll" => "core::task::poll::Poll",
        "TypeId" => "core::any::TypeId",
        "Layout" => "core::alloc::layout::Layout",
        "PathBuf" => "std::path::PathBuf",
        "CString" => "alloc::ffi::c_str::CString",
        "IoError" => "core::io::error::Error",
        "__FmtError" => "core::fmt::Error",
        "ParseIntError" => "core::num::error::ParseIntError",
        "ParseFloatError" => "core::num::float_parse::ParseFloatError",
        "FromUtf8Error" => "alloc::string::FromUtf8Error",
        "Utf8Error" => "core::str::error::Utf8Error",
        "Ipv4Addr" => "core::net::ip_addr::Ipv4Addr",
        "Ipv6Addr" => "core::net::ip_addr::Ipv6Addr",
        "IpAddr" => "core::net::ip_addr::IpAddr",
        "SocketAddr" => "core::net::socket_addr::SocketAddr",
        "Chars" => "core::str::iter::Chars",
        "Rev" => "core::iter::adapters::rev::Rev",
        "JoinHandle" => "std::thread::join_handle::JoinHandle",
        "File" => "std::fs::File",
        "Command" => "std::process::Command",
        _ => return None,
    })
}
