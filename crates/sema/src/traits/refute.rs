//! What a type made of a generic fn's type parameters lacks whatever they are: `Vec<F>: Clone` of an `F` whose bounds
//! do not give Clone. A call in the fn's body that asks it is an error (E0277), as rustc's is, which proves the bounds
//! of a callee from the caller's where clauses and the impls alone. Only what is sure is told: a where clause that may
//! give a goal, a trait or a type of std's the tables here do not know, leave it open.

use super::{Ans, Cx, FUEL, NO_EXACT_SUPERS, SOLVED_NO, STD_EXACT, Search, TraitDb, display_name, display_ty, not_held, pred_of, prelude_struct_name, trait_name};
use crate::program::Program;
use crate::types::{CONST_LEN_BASE, Ty, TySyn};

/// The where clauses of the generic fn whose placeholders a goal names
pub(super) struct Caller<'a> {
    names: Vec<&'a str>,
    args: Vec<Ty>,
    /// Those on another type than a parameter: the type (None: one not read, which may be any) and its bounds
    clauses: Vec<(Option<Ty>, &'a [String])>,
}

impl<'a> Caller<'a> {
    fn of(p: &'a Program, owner: u32) -> Option<Caller<'a>> {
        let sig = p.sigs.get(owner as usize)?;
        let names: Vec<&str> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let args: Vec<Ty> = sig.generics.iter().enumerate()
            .map(|(i, (name, bounds))| Ty::Struct(p.placeholder(owner, i as u32, name, bounds))).collect();
        let mut clauses = vec![];
        if let Some(preds) = p.fn_preds.get(&owner) {
            let env = crate::program::TyEnv {
                root: Some(owner),
                self_sid: None,
                params: names.iter().zip(&args).map(|(&name, &ty)| (name.to_owned(), ty)).collect(),
                self_ty: sig.self_ty.map(|ty| p.subst(ty, &args)),
            };
            for (subject, qual, bounds) in preds {
                // (an alias of a projection, `type Item<I> = <I as Other>::Item`, as the projection: its trait is written)
                let expanded = super::alias_expansion(p, subject);
                let subject = expanded.as_ref().unwrap_or(subject);
                let owner = match subject {
                    TySyn::Assoc(_, name) if qual.is_empty() => crate::ast_types::split_trait_assoc(name).1,
                    _ => None,
                };
                let qual = owner.unwrap_or(qual);
                let ty = p.pred_subject(subject, qual, sig, &names, &args)
                    .or_else(|| if qual.is_empty() { p.resolve_env(subject, &env).ok() } else { of_one_bound(p, subject, qual, &names, &args, &env) })
                    .filter(|&ty| !p.has_param(ty) && !p.mentions_assoc(ty));
                clauses.push((ty, bounds.as_slice()));
            }
        }
        Some(Caller { names, args, clauses })
    }

    fn may_give(&self, p: &Program, t: Ty, tr: &str) -> bool {
        // (`Cow<A>` holds an A where std's holds an `<A as ToOwned>::Owned` (the prelude's __CowSized))
        let owned = |ty: Ty| {
            let (Ty::Struct(ty), Ty::Struct(t)) = (ty, t) else { return false };
            p.assoc_placeholder_of(ty).is_some_and(|(base, _, member)| base == t && member == "Owned")
        };
        self.clauses.iter().any(|(ty, bounds)| ty.is_none_or(|ty| ty == t || owned(ty)) && may_give(p, bounds.iter().map(String::as_str).collect(), tr))
    }

    /// Whether one of them gives any type tr
    pub(super) fn any_gives(&self, p: &Program, tr: &str) -> bool {
        self.clauses.iter().any(|(_, bounds)| may_give(p, bounds.iter().map(String::as_str).collect(), tr))
    }
}

/// The type of a where clause's subject `<X as Tr>::A` where Tr is the only trait of X's bounds that may have an A: as
/// that of `X::A`
fn of_one_bound(p: &Program, subject: &TySyn, qual: &str, names: &[&str], args: &[Ty], env: &crate::program::TyEnv) -> Option<Ty> {
    let TySyn::Assoc(base, name) = subject else { return None };
    let TySyn::Named(param) = &**base else { return None };
    let (name, _) = crate::ast_types::split_trait_assoc(name);
    let Ty::Struct(sid) = args[names.iter().position(|x| x == param)?] else { return None };
    let own = |b: &str| trait_name(b) == trait_name(qual);
    let none = |b: &str| b.starts_with(['\'', '?', '#', '&']) || matches!(b, "Sized" | "Send" | "Sync" | "Unpin") || STD_EXACT.contains(&trait_name(b))
        || p.tdb.user.contains(trait_name(b)) && !p.assoc_bounds.contains_key(&(trait_name(b).to_string(), name.to_string()));
    let bounds = p.structs[sid as usize].placeholder.as_ref()?;
    // (`I: IntoIterator, I: IntoIterator<Item = T>` too, not `X: Tr<u8> + Tr<u16>`)
    if !bounds.iter().any(|b| own(unbound(b))) || bounds.iter().filter(|b| own(unbound(b)) && b.contains('<')).count() > 1 || !bounds.iter().map(|b| unbound(b)).all(|b| own(b) || none(b)) {
        return None;
    }
    p.resolve_env(&TySyn::Assoc(base.clone(), name.to_string()), env).ok()
}

/// A bound without its binder (`for<'a> Tr<'a>`: `Tr<'a>`)
fn unbound(b: &str) -> &str {
    let b = b.trim();
    match b.strip_prefix("for").map(str::trim_start) {
        Some(rest) if rest.starts_with('<') => rest.split_once('>').map_or(b, |(_, r)| r.trim()),
        _ => b,
    }
}

/// std's supertraits of a trait of std's, None for one not known here
fn std_supers(tr: &str) -> Option<&'static [&'static str]> {
    Some(match tr {
        "Copy" => &["Clone"],
        "Eq" | "PartialOrd" => &["PartialEq"],
        "Ord" => &["Eq", "PartialOrd"],
        "Error" => &["Debug", "Display"],
        "DoubleEndedIterator" | "ExactSizeIterator" | "FusedIterator" => &["Iterator"],
        "Fn" => &["FnMut"],
        "FnMut" => &["FnOnce"],
        "DerefMut" => &["Deref"],
        "IndexMut" => &["Index"],
        "BufRead" => &["Read"],
        "Sized" | "Send" | "Sync" | "Unpin" | "UnwindSafe" | "RefUnwindSafe" | "Neg" | "Not" | "Deref" | "Index" => &[],
        _ if STD_EXACT.contains(&tr) || NO_EXACT_SUPERS.contains(&tr) => &[],
        _ => return None,
    })
}

/// Whether the bounds of a type parameter's placeholder t may give it the trait tr
#[cold]
pub fn given_by_bounds(p: &Program, t: Ty, tr: &str) -> bool {
    matches!(t, Ty::Struct(sid) if p.structs[sid as usize].placeholder.as_ref()
        .is_some_and(|bounds| may_give(p, bounds.iter().map(String::as_str).collect(), trait_name(tr))))
}

/// Whether one of these bounds may give the trait tr, itself or through its supertraits. A trait of std's not known here
/// may give any of std's, but none of the program's
fn may_give<'a>(p: &'a Program, mut todo: Vec<&'a str>, tr: &str) -> bool {
    let mut seen: Vec<&str> = vec![];
    while let Some(b) = todo.pop() {
        let b = unbound(b);
        // (a lifetime, `?Sized`, a summary's marker, a bound of `&T` kept with T's (Program::placeholder_args))
        if b.starts_with(['\'', '?', '#', '&']) {
            continue;
        }
        let n = trait_name(b);
        if n == tr {
            return true;
        }
        if seen.contains(&n) {
            continue;
        }
        seen.push(n);
        if p.tdb.user.contains(n) {
            let supers = [p.trait_supers.get(n), p.trait_marker_supers.get(n), p.tdb.assoc_supers.get(n)];
            todo.extend(supers.into_iter().flatten().flatten().map(String::as_str));
        } else if !p.tdb.user.contains(tr) {
            match std_supers(n) {
                Some(supers) => todo.extend(supers),
                None => return true,
            }
        }
    }
    false
}

/// The owner of the placeholders t names: None when it names none, or two fns', or a type whose traits hang on what
/// it hides
pub(super) fn owner_of(p: &Program, t: Ty, owner: &mut Option<u32>, depth: u32) -> bool {
    if depth > 24 {
        return false;
    }
    match t {
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => owner_of(p, *i, owner, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).all(|&x| owner_of(p, x, owner, depth + 1)),
        Ty::Struct(sid) => {
            let d = &p.structs[sid as usize];
            if d.placeholder.is_some() {
                let mut root = sid;
                for _ in 0..8 {
                    let Some((base, _, _)) = p.assoc_placeholder_of(root) else { break };
                    root = base;
                }
                let Some((f, _)) = p.structs[root as usize].placeholder_of else { return false };
                return *owner.get_or_insert(f) == f;
            }
            // (a closure's captures and result may be `()`)
            let closure = p.is_closure(p.base_of(sid));
            d.args.iter().all(|&a| closure && matches!(a, Ty::Unit | Ty::Never) || owner_of(p, a, owner, depth + 1))
        }
        // (`!` and `()`: a type inference did not find)
        Ty::Param(_) | Ty::Assoc(_) | Ty::Never | Ty::Unit => false,
        _ => true,
    }
}

/// Whether a where clause of the fn of placeholder t (of a projection's, the fn of its parameter's) is on t under another
/// name, the value a bound gives a projection (`I: Iterator<Item = T>, I::Item: Send` for T), and may give tr
#[cold]
#[inline(never)]
pub(crate) fn given_by_projection(p: &Program, t: Ty, tr: &str) -> bool {
    let mut owner = None;
    if p.fn_preds.is_empty() || !owner_of(p, t, &mut owner, 0) {
        return false;
    }
    owner.and_then(|owner| Caller::of(p, owner)).is_some_and(|caller| {
        caller.clauses.iter().any(|(ty, bounds)| *ty == Some(t) && may_give(p, bounds.iter().map(String::as_str).collect(), tr))
    })
}

/// The Output that the where clauses of the fn of t's placeholders give t for the operator's trait tr, `T` of
/// `where for<'a> &'a T: Mul<Output = T>` for `&T`. None where no clause is on t, Some(None) where one is, but tells no
/// Output, or two
#[cold]
#[inline(never)]
pub(crate) fn output_by_clause(p: &Program, t: Ty, tr: &str) -> Option<Option<Ty>> {
    let mut owner = None;
    if p.fn_preds.is_empty() || !owner_of(p, t, &mut owner, 0) {
        return None;
    }
    let caller = Caller::of(p, owner?)?;
    let mut found = None;
    for (_, bounds) in caller.clauses.iter().filter(|(ty, _)| *ty == Some(t)) {
        for bound in bounds.iter().map(|b| unbound(b)).filter(|b| trait_name(b) == tr) {
            let output = crate::ast_summary::assoc_bindings(bound).into_iter().find(|(name, _)| name == "Output")
                .and_then(|(_, ty)| p.resolve_g(&ty, &caller.names).ok())
                .map(|ty| p.subst(ty, &caller.args))
                .filter(|&ty| !p.has_param(ty) && !p.mentions_assoc(ty));
            found = match found {
                None => Some(output),
                Some(before) if before == output => found,
                Some(_) => Some(None),
            };
        }
    }
    found
}

impl TraitDb {
    /// Whether a where clause of the generic fn whose placeholders source names may give `target: From<source>` or, by
    /// Into, `source: Into<target>` (a box of an object with more auto traits than target's too: it becomes one)
    #[cold]
    #[inline(never)]
    pub fn converts_by_clause(&self, p: &Program, source: Ty, target: Ty, into: bool) -> bool {
        let mut owner = None;
        if !owner_of(p, source, &mut owner, 0) || !owner_of(p, target, &mut owner, 0) {
            return true;
        }
        let Some(caller) = owner.and_then(|owner| Caller::of(p, owner)) else { return false };
        let fits = |given: Ty| given == target || match (given, target) {
            (Ty::Box(Ty::Dyn(given)), Ty::Box(Ty::Dyn(target))) => {
                let ((a, send, sync), (b, want_send, want_sync)) = (crate::types::dyn_autos(given), crate::types::dyn_autos(target));
                a == b && send >= want_send && sync >= want_sync
            }
            _ => false,
        };
        let gives = |b: &str| {
            let given = pred_of(p, source, unbound(b), &caller.names).filter(|pred| pred.tr == "Into").and_then(|pred| pred.args);
            match given.as_deref() {
                Some(&[given]) => p.mentions_assoc(given) || fits(p.subst(given, &caller.args)),
                _ => may_give(p, vec![b], "Into"),
            }
        };
        let bounds = match source {
            Ty::Struct(sid) => p.structs[sid as usize].placeholder.as_deref().unwrap_or_default(),
            _ => &[],
        };
        into && (bounds.iter().any(|b| gives(b))
            || caller.clauses.iter().any(|(ty, bounds)| ty.is_none_or(|ty| ty == source) && bounds.iter().any(|b| gives(b))))
            || caller.may_give(p, target, "From")
    }

    /// The error of a bound `t: bound` of a callee (its type parameters `names`, which the call gives `args`) that no
    /// impl and no where clause of the calling generic fn gives, whatever the caller's type parameters are, which t or
    /// the bound's arguments name (`pn`: the callee's parameter)
    #[cold]
    #[inline(never)]
    pub fn caller_lacks(&self, p: &Program, t: Ty, bound: &str, pn: &str, callee: Option<u32>, names: &[&str], args: &[Ty]) -> Option<String> {
        let bound = unbound(bound);
        let mut pred = pred_of(p, t, bound, names)?;
        // (a type argument that the call did not tell, where inference took some type: open)
        let told = |x: Ty| p.names_placeholder(x, 0);
        if !pn.is_empty() && !told(t)
            || pred.args.iter().flatten().any(|&x| matches!(x, Ty::Param(i) if args.get(i as usize).is_some_and(|&x| !told(x))))
        {
            return None;
        }
        for x in pred.args.iter_mut().flatten() {
            *x = p.subst(*x, args);
        }
        let mut owner = None;
        if !owner_of(p, t, &mut owner, 0) || !pred.args.iter().flatten().all(|&x| owner_of(p, x, &mut owner, 0)) {
            return None;
        }
        // (a method of the receiver's by a where clause of a reference to its type, `for<'a> &'a B: Tr`)
        if pn == "Self" && let Ty::Struct(sid) = t && let Some(bounds) = &p.structs[sid as usize].placeholder
            && may_give(p, bounds.iter().filter_map(|b| b.strip_prefix('&')).collect(), &pred.tr)
        {
            return None;
        }
        let caller = Caller::of(p, owner?)?;
        // (a method that a where clause gives, `where Layered<F, S>: LookupSpan`: an impl's own bounds are not asked)
        if let Some(tr) = callee.and_then(|callee| p.sigs[callee as usize].impl_trait.as_deref()) && caller.any_gives(p, trait_name(tr)) {
            return None;
        }
        let expand_trait_defaults = pred.args.as_ref().is_some_and(|args| !args.is_empty()) && p.has_trait_type_defaults(&pred.tr);
        let search = Search { caller: Some(&caller), expand_trait_defaults, ..Search::default() };
        let mut cx = Cx { db: self, p, search, steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        if cx.solve(FUEL, t, &pred.tr, &pred.raw, pred.args.as_deref()) != Ans::No {
            return None;
        }
        let (ty, tr) = cx.search.leaf.take().unwrap_or_else(|| (t, bound.to_string()));
        Some(if self.user.contains(trait_name(&tr)) {
            let callee = if pn.is_empty() { String::new() } else { format!("(for `{pn}`) ") };
            let tr = super::bindings_only_trait(&tr).unwrap_or(&tr);
            format!("the trait bound `{}: {}` is not satisfied {callee}{SOLVED_NO}", display_ty(p, ty), display_name(&super::bound_text(tr)).replace("__u_", ""))
        } else {
            format!("{} {SOLVED_NO}", not_held(&display_ty(p, ty), &tr))
        })
    }
}

/// std's traits of comparison, and Hash
pub(crate) const COMPARES: [&str; 5] = ["PartialEq", "Eq", "PartialOrd", "Ord", "Hash"];

/// What std's generic types ask of their parameters for each trait of STD_EXACT, in its order (Copy, Clone, Debug,
/// Display, Default, PartialEq, Eq, PartialOrd, Ord, Hash): `x` no impl, `=` the same trait, `c` Copy, `b` both, `+`
/// nothing. (A HashMap's and a HashSet's are known_std_lacks')
const ASKS: &[(&str, &str)] = &[
    ("Option", "===x+====="),
    ("Result", "===xx====="),
    ("Vec", "x==x+====="),
    ("VecDeque", "x==x+====="),
    ("LinkedList", "x==x+====="),
    ("BTreeSet", "x==x+====="),
    ("BTreeMap", "x==x+====="),
    ("BinaryHeap", "x==x+xxxxx"),
    ("Reverse", "===x======"),
    ("Wrapping", "=========="),
    ("Saturating", "=========="),
    ("Poll", "===xx====="),
    ("ControlFlow", "===xx==xx="),
    ("Bound", "===xx==xx="),
    ("Rc", "x+========"),
    ("Arc", "x+========"),
    ("__RcWeak", "x++x+xxxxx"),
    ("__ArcWeak", "x++x+xxxxx"),
    ("Cell", "xcbx=bbbbx"),
    ("RefCell", "x==x=====x"),
    ("OnceCell", "x==x+==xxx"),
    ("UnsafeCell", "xx+x=xxxxx"),
    ("Ref", "xx==xxxxxx"),
    ("RefMut", "xx==xxxxxx"),
    ("Mutex", "xx=x=xxxxx"),
    ("RwLock", "xx=x=xxxxx"),
    ("OnceLock", "x==x+==xxx"),
    ("MutexGuard", "xx==xxxxxx"),
    ("RwLockReadGuard", "xx==xxxxxx"),
    ("RwLockWriteGuard", "xx==xxxxxx"),
    ("PoisonError", "xx++xxxxxx"),
    ("TryLockError", "xx++xxxxxx"),
    ("Range", "x==x===xx="),
    ("RangeInclusive", "x==xx==xx="),
    ("RangeFrom", "x==xx==xx="),
    ("RangeTo", "===xx==xx="),
    ("RangeToInclusive", "===xx==xx="),
    ("ManuallyDrop", "===x======"),
    ("MaybeUninit", "=c+xxxxxxx"),
    ("Pin", "=========="),
    ("PhantomData", "+++x++++++"),
    ("AssertUnwindSafe", "xx=x=xxxxx"),
    ("Discriminant", "+++xx++xx+"),
    ("NonNull", "+++xx+++++"),
    ("AtomicPtr", "xx+x+xxxxx"),
    ("IntoIter", "x==x+xxxxx"),
    ("Iter", "x+=x+xxxxx"),
    ("IterMut", "xx=x+xxxxx"),
    ("Cursor", "x==x===xxx"),
    ("BufReader", "xx=xxxxxxx"),
    ("__Rcvr__", "xx+xxxxxxx"),
    ("__Sndr", "x++xxxxxxx"),
    ("__SyncSndr", "x++xxxxxxx"),
    ("SendError", "==++x==xxx"),
    ("JoinHandle", "xx+xxxxxxx"),
];

/// What of a generic type of std's decides whether it is Send or Sync
pub(super) enum AutoParts {
    /// It is not, whatever its arguments are
    Never,
    /// Its arguments, each asked Send (false) or Sync (true)
    Args(&'static [bool]),
    /// Its fields: an iterator adapter's iterator and closure, not the item types among its arguments
    Fields,
}

/// The rule of std's impls of Send (or `sync`) for the types that auto_step does not know, None for one not known here
pub(super) fn std_auto_parts(name: &str, sync: bool) -> Option<AutoParts> {
    use AutoParts::{Args, Fields, Never};
    Some(match crate::prelude::unrenamed(name) {
        "Ref" | "RefMut" | "NonNull" => Never,
        "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" => if sync { Args(&[true]) } else { Never },
        "UnsafeCell" | "__Rcvr__" => if sync { Never } else { Args(&[false]) },
        "RwLock" | "OnceLock" => if sync { Args(&[false, true]) } else { Args(&[false]) },
        "__Sndr" | "__SyncSndr" => Args(&[false]),
        // (they hold a `&[T]`)
        "Iter" | "Chunks" | "ChunksExact" | "Windows" => Args(&[true]),
        "IntoIter" | "IterMut" | "ChunksMut" | "LinkedList" | "Range" | "RangeInclusive" | "RangeFrom" | "RangeTo" | "RangeToInclusive"
        | "Wrapping" | "Saturating" | "Reverse" | "ManuallyDrop" | "MaybeUninit" | "Pin" | "Poll" | "ControlFlow" | "Bound"
        | "AssertUnwindSafe" | "Cursor" | "BufReader" | "BufWriter" => if sync { Args(&[true]) } else { Args(&[false]) },
        "Map" | "Filter" | "FilterMap" | "Enumerate" | "Zip" | "Chain" | "Rev" | "Skip" | "Take" | "StepBy" | "SkipWhile" | "TakeWhile"
        | "MapWhile" | "Scan" | "Inspect" | "Fuse" | "Cloned" | "Copied" | "Cycle" => Fields,
        _ => return None,
    })
}

/// What std's impl of tr for its generic type `name` asks of the type's parameters (a mark of ASKS)
pub(crate) fn std_impl_asks(name: &str, tr: &str) -> Option<u8> {
    let (_, asks) = ASKS.iter().find(|row| row.0 == name)?;
    STD_EXACT.iter().position(|&x| x == tr).map(|i| asks.as_bytes()[i])
}

impl<'a> Cx<'a> {
    /// A goal of a refutation (Search::caller) that a where clause of the caller may give, or an associated type's
    /// whose bounds are not all known
    pub(super) fn left_open(&self, caller: &Caller<'a>, t: Ty, tr: &str) -> bool {
        caller.may_give(self.p, t, tr) || self.db.user_assoc_placeholder(self.p, t)
    }

    /// Whether the bounds of a placeholder may give it the program's trait tr with these arguments
    pub(super) fn bounds_may_give(&self, caller: &Caller<'a>, t: Ty, tr: &str, args: Option<&[Ty]>, bounds: &[String]) -> bool {
        let known = |x: Ty| !self.p.has_param(x) && !self.p.mentions_assoc(x);
        bounds.iter().any(|b| {
            let b = unbound(b);
            if b.starts_with('&') {
                return false;
            }
            if trait_name(b) != tr {
                return may_give(self.p, vec![b], tr);
            }
            let (true, Some(args)) = (caller.args.contains(&t) && !b.contains('\''), args) else { return true };
            let Some(given) = pred_of(self.p, t, b, &caller.names).and_then(|pred| pred.args) else { return true };
            let given: Vec<Ty> = given.into_iter().map(|x| self.p.subst(x, &caller.args)).collect();
            given.len() != args.len() || !given.iter().chain(args).all(|&x| known(x)) || given == args
        }) || self.param_open(t, tr)
    }

    /// A where clause on a projection may be of the placeholder t, or t is a projection whose own bounds are written
    /// in it (`<X as Tr<A: Wf>>::A`)
    fn param_open(&self, t: Ty, tr: &str) -> bool {
        self.p.tn(t).replace("::", "").contains(':') || self.search.caller.is_none_or(|caller| caller.may_give(self.p, t, tr))
    }

    /// Whether none of the bounds of a placeholder gives std's trait tr
    fn param_lacks(&self, t: Ty, tr: &str) -> bool {
        let Ty::Struct(sid) = t else { return false };
        let Some(bounds) = &self.p.structs[sid as usize].placeholder else { return false };
        !may_give(self.p, bounds.iter().map(String::as_str).collect(), tr) && !self.param_open(t, tr)
    }

    fn refers_to_own(&self, mut t: Ty) -> bool {
        while let Ty::Ref(_, inner) = t {
            t = *inner;
        }
        matches!(t, Ty::Struct(sid) if self.p.structs[sid as usize].placeholder.is_none() && prelude_struct_name(self.p, sid).is_empty())
    }

    fn lacking(&mut self, t: Ty, tr: &str) -> bool {
        self.search.leaf = Some((t, tr.to_string()));
        true
    }

    /// Whether no impl of std's trait tr, nor one of the program's, is for t (a refutation's goal: Search::caller)
    pub(super) fn std_lacks(&mut self, fuel: u32, t: Ty, tr: &str, args: Option<&[Ty]>) -> bool {
        let Some(caller) = self.search.caller else { return false };
        if fuel == 0 || self.db.user.contains(tr) || self.left_open(caller, t, tr) {
            return false;
        }
        if matches!(tr, "Send" | "Sync") {
            // (a where clause on any part of t: open)
            let given = caller.clauses.iter().any(|(_, bounds)| bounds.iter().any(|b| self.db.gives_auto(self.p, b, tr) != Some(false)));
            return !given && self.auto_known(t, 0) && self.auto_goal(t, tr, &[]) == Ans::No && self.lacking(t, tr);
        }
        if matches!(tr, "From" | "Into") {
            let Some(&[other]) = args else { return false };
            let (source, target) = if tr == "From" { (other, t) } else { (t, other) };
            return source != target && self.no_conversion(caller, source, target) && self.lacking(t, tr);
        }
        if matches!(tr, "Extend" | "FromIterator" | "Sum" | "Product") {
            return matches!(args, Some(&[item]) if self.no_items(fuel, t, item, tr));
        }
        // (`PartialEq<U>` of another type: open)
        // (but std compares a T only where T has the trait for some type, and the program no type with another)
        let p = self.p;
        // (a type parameter has a trait only by its bounds, whatever the arguments)
        if !p.is_placeholder_ty(t) && args.is_some_and(|args| !matches!(args, []) && args != [t]) && !matches!(tr, "AsRef" | "AsMut")
            && !(matches!(tr, "PartialEq" | "PartialOrd") && !p.compares_with_others())
            && crate::program::op_trait_bit(tr) == 0
        {
            return false;
        }
        if p.is_placeholder_ty(t) {
            let also = match tr {
                "Borrow" | "BorrowMut" | "Any" | "TryFrom" | "TryInto" | "Sized" | "UnwindSafe" | "RefUnwindSafe" => return false,
                "ToString" => "Display",
                "ToOwned" => "Clone",
                "IntoIterator" => "Iterator",
                "IntoFuture" => "Future",
                _ => tr,
            };
            return std_supers(tr).is_some() && self.param_lacks(t, tr) && (also == tr || self.param_lacks(t, also)) && self.lacking(t, tr);
        }
        if !p.names_placeholder(t, 0) {
            return false;
        }
        if tr == "ToString" && matches!(t, Ty::Array(..) | Ty::Slice(_)) {
            return self.lacking(t, "Display");
        }
        let exact = STD_EXACT.contains(&tr) && tr != "Display";
        let callable = matches!(tr, "Fn" | "FnMut" | "FnOnce");
        let iterator = matches!(tr, "Iterator" | "DoubleEndedIterator" | "ExactSizeIterator" | "FusedIterator");
        // (what no plain data type of std's has)
        let never = callable || iterator || matches!(tr, "Display" | "Error" | "Future");
        let stream = matches!(tr, "Read" | "Write" | "BufRead" | "Seek" | "Hasher");
        let next = fuel - 1;
        match t {
            // (an impl of the program's for a reference to a type of its own)
            Ty::Ref(..) if p.ref_impls_trait(tr) && self.refers_to_own(t) => false,
            Ty::Ref(mutable, inner) => match tr {
                "Clone" | "Copy" => mutable && self.lacking(t, tr),
                "Default" => (p.is_placeholder_ty(*inner) || matches!(inner, Ty::Ref(..) | Ty::Box(_))) && self.lacking(t, tr),
                "IntoIterator" if mutable && p.is_placeholder_ty(*inner) => self.std_lacks(next, *inner, "Iterator", None),
                "IntoIterator" => p.is_placeholder_ty(*inner) && self.lacking(t, tr),
                "Fn" if mutable => self.lacking(t, tr),
                _ if callable => self.std_lacks(next, *inner, if mutable { "FnMut" } else { "Fn" }, None),
                _ if exact || matches!(tr, "Display" | "Error") => self.std_lacks(next, *inner, tr, None),
                _ if iterator || stream || tr == "Future" => {
                    if mutable { self.std_lacks(next, *inner, tr, None) } else { (iterator || p.is_placeholder_ty(*inner)) && self.lacking(t, tr) }
                }
                "ToString" => self.std_lacks(next, *inner, "Display", None),
                _ => false,
            },
            Ty::Box(inner) => match (tr, *inner) {
                ("Copy", _) => self.lacking(t, tr),
                (_, Ty::Dyn(_) | Ty::Str) => false,
                ("Clone" | "Debug" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash", Ty::Slice(item)) => self.std_lacks(next, *item, tr, None),
                (_, Ty::Slice(_)) => false,
                ("IntoIterator", inner) => self.std_lacks(next, inner, "Iterator", None),
                ("ToString", inner) => self.std_lacks(next, inner, "Display", None),
                (_, inner) => (exact || never || stream) && self.std_lacks(next, inner, tr, None),
            },
            Ty::Array(..) | Ty::Slice(_) if never => self.lacking(t, tr),
            Ty::Slice(item) => !matches!(tr, "Clone" | "Copy" | "Default") && exact && self.std_lacks(next, *item, tr, None),
            Ty::Array(item, n) => exact && (tr != "Default" || (1..=32).contains(&n) && n < CONST_LEN_BASE) && self.std_lacks(next, *item, tr, None),
            Ty::Ptr(..) => matches!(tr, "Default" | "Display" | "Error") && self.lacking(t, tr),
            Ty::Struct(sid) => {
                let base = p.base_of(sid);
                let d = &p.structs[sid as usize];
                if p.is_closure(base) || p.is_async_fut(sid) || d.args.is_empty() {
                    return false;
                }
                if p.is_tuple(sid) {
                    return if never || tr == "ToString" { self.lacking(t, tr) } else { exact && d.args.len() <= 12 && d.args.iter().any(|&a| self.std_lacks(next, a, tr, None)) };
                }
                let name = prelude_struct_name(p, sid);
                if name.is_empty() {
                    return self.own_lacks(next, t, base, tr);
                }
                self.known_std_lacks(next, t, crate::prelude::unrenamed(name), &d.args, tr, exact, never)
            }
            _ => false,
        }
    }

    /// Whether t is not extended with, nor made of, nor a sum of items of a type: `Vec<F>: Extend<A>`, `i32: Sum<F>`,
    /// `HashMap<F, u8>: FromIterator<(F, u8)>` of an F that is no Hash
    fn no_items(&mut self, fuel: u32, t: Ty, item: Ty, tr: &str) -> bool {
        let p = self.p;
        if p.is_placeholder_ty(t) {
            return self.param_lacks(t, tr) && self.lacking(t, tr);
        }
        if p.mentions_assoc(t) || p.mentions_assoc(item) {
            return false;
        }
        match p.std_item_impl(t, tr, item) {
            Some(true) => {}
            Some(false) => return self.lacking(t, &format!("{tr}<{}>", p.tn(item))),
            None => return false,
        }
        let Ty::Struct(sid) = t else { return false };
        let Some(&first) = p.structs[sid as usize].args.first() else { return false };
        match (crate::prelude::unrenamed(prelude_struct_name(p, sid)), item) {
            // (an Option of a collection, from Options of its items)
            ("Option" | "Result", Ty::Struct(item)) => {
                p.structs[item as usize].args.first().is_some_and(|&item| self.no_items(fuel - 1, first, item, tr))
            }
            ("HashMap" | "HashSet", _) => self.std_lacks(fuel - 1, first, "Eq", None) || self.std_lacks(fuel - 1, first, "Hash", None),
            ("BTreeMap" | "BTreeSet" | "BinaryHeap", _) => self.std_lacks(fuel - 1, first, "Ord", None),
            _ => false,
        }
    }

    /// std_lacks of an instance of a type of ASKS
    fn asked_lacks(&mut self, fuel: u32, t: Ty, name: &str, args: &[Ty], tr: &str) -> bool {
        let any = |cx: &mut Self, tr: &str| args.iter().any(|&a| cx.std_lacks(fuel, a, tr, None));
        // (a Pin is compared and hashed by what its pointer points at, whatever the pointer)
        if name == "Pin" && COMPARES.contains(&tr) && let &[pointer @ Ty::Struct(_)] = args {
            return match self.p.own_deref_target(pointer) {
                Some(target) => self.std_lacks(fuel, target, tr, None),
                None => !self.p.is_placeholder_ty(pointer) && any(self, tr),
            };
        }
        if let Some(asks) = std_impl_asks(name, tr) {
            return match asks {
                b'x' => self.lacking(t, tr),
                b'=' => any(self, tr),
                b'c' => any(self, "Copy"),
                b'b' => any(self, "Copy") || any(self, tr),
                _ => false,
            };
        }
        let items = matches!(name, "Option" | "Result" | "Vec" | "VecDeque" | "LinkedList" | "BTreeSet" | "BTreeMap" | "BinaryHeap");
        let iterates = matches!(name, "IntoIter" | "Iter" | "IterMut");
        match tr {
            "ToString" => self.std_lacks(fuel, t, "Display", None),
            "Error" if name == "Arc" => any(self, tr),
            "Error" => !matches!(name, "SendError" | "PoisonError" | "TryLockError") && self.lacking(t, tr),
            "Future" | "Fn" | "FnMut" | "FnOnce" if matches!(name, "Pin" | "AssertUnwindSafe") => any(self, tr),
            "Future" | "Fn" | "FnMut" | "FnOnce" => self.lacking(t, tr),
            "Iterator" | "DoubleEndedIterator" | "ExactSizeIterator" | "FusedIterator" | "IntoIterator" => {
                // (a range counts by its parameter's Step, which no bound of a stable program gives)
                let steps = name.starts_with("Range") && !matches!(args, [a] if self.p.is_placeholder_ty(*a));
                !(iterates || steps || tr == "IntoIterator" && (items || name == "__Rcvr__")) && self.lacking(t, tr)
            }
            _ => false,
        }
    }

    /// std_lacks of an instance of a generic struct or enum of std's
    fn known_std_lacks(&mut self, fuel: u32, t: Ty, name: &str, args: &[Ty], tr: &str, exact: bool, never: bool) -> bool {
        if !matches!(name, "HashMap" | "HashSet") {
            return ASKS.iter().any(|row| row.0 == name) && self.asked_lacks(fuel, t, name, args, tr);
        }
        if never {
            return self.lacking(t, tr);
        }
        if tr == "ToString" {
            return self.std_lacks(fuel, t, "Display", None);
        }
        let parts = if name == "HashMap" { 2 } else { 1 };
        let any = |cx: &mut Self, tr: &str| args.iter().take(parts).any(|&a| cx.std_lacks(fuel, a, tr, None));
        exact && match tr {
            "Clone" | "Debug" => any(self, tr),
            "Default" => false,
            "PartialEq" | "Eq" => {
                let key = args.first().is_some_and(|&k| self.std_lacks(fuel, k, "Eq", None) || self.std_lacks(fuel, k, "Hash", None));
                key || name == "HashMap" && args.get(1).is_some_and(|&v| self.std_lacks(fuel, v, tr, None))
            }
            _ => self.lacking(t, tr),
        }
    }

    /// std_lacks of an instance t of a generic struct or enum of the program's: by its derives and impls
    fn own_lacks(&mut self, fuel: u32, t: Ty, base: u32, tr: &str) -> bool {
        let p = self.p;
        let Ty::Struct(sid) = t else { return false };
        if !(STD_EXACT.contains(&tr) || matches!(tr, "Iterator" | "DoubleEndedIterator" | "ExactSizeIterator" | "FusedIterator" | "Error" | "Fn" | "FnMut" | "FnOnce" | "Future" | "ToString" | "IntoIterator")) {
            return false;
        }
        if tr == "ToString" && !p.impls.contains(&(base, tr.to_string())) {
            return self.std_lacks(fuel, t, "Display", None);
        }
        if tr == "IntoIterator" && !p.impls.contains(&(base, tr.to_string())) {
            return self.std_lacks(fuel, t, "Iterator", None);
        }
        if p.derived.get(&base).is_some_and(|derives| derives.iter().any(|d| d == tr)) {
            // (`#[derive(Default)]` of an enum asks nothing of its parameters)
            let bounded = p.impl_selfs.get(&(base, tr.to_string())).is_none_or(Vec::is_empty) && !(tr == "Default" && p.structs[base as usize].is_enum);
            return bounded && p.structs[sid as usize].args.iter().any(|&a| self.std_lacks(fuel, a, tr, None));
        }
        if !p.impls.contains(&(base, tr.to_string())) {
            return self.lacking(t, tr);
        }
        // (an impl whose head is not t's, or a bound of whose on its parameters does not hold)
        let Some(heads) = p.impl_selfs.get(&(base, tr.to_string())).filter(|heads| !heads.is_empty()) else { return false };
        let mut lacking = None;
        for (head, n, bounds) in heads {
            let mut sol = vec![None; *n];
            if !p.match_ty_exact(*head, t, &mut sol) {
                continue;
            }
            let unmet = bounds.iter().any(|(i, b)| {
                let (Some(Some(a)), n) = (sol.get(*i).copied(), trait_name(b)) else { return false };
                if self.db.user.contains(n) { self.solve(fuel, a, n, n, None) == Ans::No } else { self.std_lacks(fuel, a, n, None) }
            });
            if !unmet {
                return false;
            }
            lacking = self.search.leaf.take();
        }
        match lacking {
            Some((ty, tr)) if heads.len() == 1 => self.lacking(ty, &tr),
            _ => self.lacking(t, tr),
        }
    }

    /// Whether the closure sid surely lacks Send (or `sync`) by one of its captures (`lacks`: whether a type does). What
    /// its body does with a variable is not read here: one held by reference may be a `&` or a `&mut`, one of a Copy type
    /// may be held by reference, and only a part of it may be captured, all of which must lack the trait then
    #[cold]
    pub(super) fn captures_lack(&self, sid: u32, sync: bool, lacks: &mut dyn FnMut(Ty, bool) -> bool) -> bool {
        let p = self.p;
        let Some(closure) = p.closure_of_struct.get(&p.base_of(sid)).and_then(|name| p.closures.get(name)) else { return false };
        let either: &[bool] = if sync { &[true] } else { &[true, false] };
        let d = &p.structs[sid as usize];
        d.fields.iter().enumerate().any(|(i, field)| {
            let (ty, kinds) = match (field.1, p.ref_capture(sid, i)) {
                (Ty::Ptr(_, inner), Some(false)) => (*inner, either),
                (Ty::Ptr(_, inner), Some(true)) => (*inner, &[sync][..]),
                (ty, _) if closure.projected_field(&d.args, i).is_some() => (ty, either),
                (ty, _) if closure.by_move || p.surely_moves(ty) => (ty, &[sync][..]),
                (ty, _) => (ty, either),
            };
            kinds.iter().all(|&sync| lacks(ty, sync) && self.parts_lack(ty, sync, lacks, 0))
        })
    }

    /// Whether each place of a value of type ty that a closure may capture alone lacks Send (or `sync`)
    fn parts_lack(&self, ty: Ty, sync: bool, lacks: &mut dyn FnMut(Ty, bool) -> bool, depth: u32) -> bool {
        match ty {
            _ if depth > 16 => false,
            Ty::Ref(mutable, inner) => self.parts_lack(*inner, sync || !mutable, lacks, depth + 1),
            Ty::Box(inner) => self.parts_lack(*inner, sync, lacks, depth + 1),
            Ty::Struct(sid) if self.p.has_places(ty) => {
                self.p.structs[sid as usize].fields.iter().all(|f| lacks(f.1, sync) && self.parts_lack(f.1, sync, lacks, depth + 1))
            }
            _ => true,
        }
    }

    /// No associated type of t's whose bounds are not all known
    fn auto_known(&self, t: Ty, depth: u32) -> bool {
        if depth > 24 || self.db.user_assoc_placeholder(self.p, t) {
            return false;
        }
        match t {
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.auto_known(*i, depth + 1),
            Ty::Struct(sid) => {
                let d = &self.p.structs[sid as usize];
                if d.placeholder.is_some() {
                    return !self.param_open(t, "Send") && !self.param_open(t, "Sync");
                }
                // (a closure by what it captures)
                if let Some(closure) = self.p.closure_of_struct.get(&self.p.base_of(sid)).and_then(|name| self.p.closures.get(name)) {
                    return closure.captures.len() == d.fields.len() && d.fields.iter().all(|f| self.auto_known(f.1, depth + 1));
                }
                !self.p.is_async_fut(sid) && d.args.iter().all(|&a| self.auto_known(a, depth + 1))
            }
            Ty::Dyn(_) => false,
            _ => true,
        }
    }

    /// Whether `target: From<source>` is given by no impl, source or target being a placeholder or made of one: to a
    /// scalar, a String or a type of the program's, or to a placeholder, whose bounds are all it has
    fn no_conversion(&self, caller: &Caller<'a>, source: Ty, target: Ty) -> bool {
        let p = self.p;
        if source == Ty::Never || self.db.user.contains("From") || self.db.user.contains("Into")
            || self.left_open(caller, target, "From") || self.left_open(caller, source, "Into")
        {
            return false;
        }
        let names = |t: Ty| p.is_placeholder_ty(t);
        if names(source) && !self.param_lacks(source, "Into") {
            return false;
        }
        match target {
            Ty::Struct(sid) if p.structs[sid as usize].placeholder.is_some() => self.param_lacks(target, "From"),
            Ty::Bool | Ty::Char => names(source),
            _ if target.is_int() || target.is_float() => names(source),
            Ty::Struct(sid) => {
                let name = prelude_struct_name(p, sid);
                names(source) && (name == "String" || name.is_empty() && !p.is_tuple(sid) && !p.is_closure(p.base_of(sid))
                    && !p.impls.contains(&(p.base_of(sid), "From".to_string())))
            }
            _ => false,
        }
    }
}
