//! The trait solver for the program's own traits: whether a goal `T: Tr<A..>` holds by the program's impls.
//!
//! It is the algorithm `solve` of formal/lean/TraitSolver/Solver.lean, over zustc's types:
//!
//! - an impl is a clause: its head (self type and trait arguments, over the impl's parameters) and its body (the
//!   bounds of its parameters, where clauses on them included);
//! - a goal is proved depth first by the impls whose heads match it (one-way matching: `mtch`, exact as the
//!   model's: `&mut T` is not `&T`), with the goals being proved on a stack: a goal that comes back round is `No`
//!   for that candidate (an inductive cycle: `impl<T: B> A for T` with `impl<T: A> B for T` proves neither);
//! - it answers `Yes`, `No` or `Overflow` (`Ans`). The model proves `No` only when the goal does not hold
//!   (`solve_no_sound`), and `Yes` only when it does. `Overflow` (out of fuel, a goal that is not ground, a where
//!   clause naming a parameter the head does not bind) is "cannot tell": an error is reported on `No` only.
//!
//! What zustc cannot read of an impl is weakened, never guessed: a where clause it cannot parse (an associated
//! type's bound, a bound on a concrete type) is left out of the body, a self type or trait argument it cannot resolve
//! matches anything. A weaker program proves more goals, so a `No` of it is a `No` of the real program, and the
//! model's theorem still covers what is reported. The traits that are not the program's (std's) are asked of
//! `Program::implements`, and believed only where it judges exactly.

pub(crate) mod refute;

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use crate::fxhash::{FxMap, FxSet};
use crate::program::{PathTail, Program};
use crate::types::{Summary, Ty, TySyn, CONST_GENERIC, CONST_LEN_BASE};

/// The mark of an error the solver proved (`No`) of a goal that names no placeholder: it holds whatever the type
/// parameters of the fn being checked are, so a placeholder instance reports it
pub const SOLVED_NO: &str = "(E0277, solved)";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ans {
    Yes,
    No,
    Overflow,
}

impl Ans {
    /// Res.and: both goals (`No` as soon as one is, `Yes` when both are)
    pub fn and(self, o: Ans) -> Ans {
        match (self, o) {
            (Ans::No, _) | (_, Ans::No) => Ans::No,
            (Ans::Yes, Ans::Yes) => Ans::Yes,
            _ => Ans::Overflow,
        }
    }
    /// Res.or: either candidate (`Yes` as soon as one is, `No` when both are)
    pub fn or(self, o: Ans) -> Ans {
        match (self, o) {
            (Ans::Yes, _) | (_, Ans::Yes) => Ans::Yes,
            (Ans::No, Ans::No) => Ans::No,
            _ => Ans::Overflow,
        }
    }
}

/// A where clause of an impl: `P: Tr<A..>` over the impl's parameters
#[derive(Clone, Debug)]
pub struct Pred {
    pub ty: Ty,
    /// the trait's name (one segment)
    pub tr: String,
    /// the bound as written (`Fn(u8) -> u8`, `Iterator<Item = u8>`): what `implements` is asked for a trait not the
    /// program's
    pub raw: String,
    /// the trait's type arguments (None: not read, any)
    pub args: Option<Vec<Ty>>,
    /// the associated types the bound binds (`Tr<Assoc = u8>`): (name, type)
    pub eqs: Vec<(String, Ty)>,
    /// every binding was read (else some are left out of eqs)
    pub eqs_read: bool,
    /// a where clause of an impl on what is not a parameter, read from the header's text (TraitDb::add_where): the
    /// region codes of its subject against the impl head's lifetimes, then the lifetimes of the predicate's own binder
    /// (`where for<'a> &'a T: Foo<'static, T>`), and those lifetimes' names
    pub hr: Option<Box<(Vec<u8>, Vec<String>)>>,
}

impl Pred {
    /// Keep only equality bounds whose outer reference lifetime is universally quantified.
    pub fn universal_ref_eq(&self, prog: &Program, subject: &TySyn, tparams: &[&str], outer: usize) -> Option<(Ty, Ty)> {
        let (codes, binder) = self.hr.as_deref()?;
        if binder.is_empty() || self.tr != "PartialEq" {
            return None;
        }
        let trait_path = self.raw.split('<').next()?.trim().trim_start_matches("::");
        if !matches!(trait_path, "std::cmp::PartialEq" | "core::cmp::PartialEq")
            && (trait_path != "PartialEq" || prog.user_traits.contains("PartialEq"))
        {
            return None;
        }
        let Ty::Ref(_, inner) = self.ty else { return None };
        let [rhs] = self.args.as_deref()? else { return None };
        if self.raw.contains('\'') || !self.eqs_read || !self.eqs.is_empty()
            || !region_free_impl_pattern(prog, *inner, 0) || !region_free_impl_pattern(prog, *rhs, 0)
        {
            return None;
        }
        // The written arguments of an alias can differ from the regions of its expanded reference.
        let mut offset = 0;
        let mut expanded = vec![];
        if !prog.splice_alias_codes(subject, Some(codes), &mut offset, &mut expanded, tparams, false, 0) || offset != codes.len() {
            return None;
        }
        let [code] = expanded.as_slice() else { return None };
        (*code < crate::types::R_STATIC && (outer..outer + binder.len()).contains(&(*code as usize)))
            .then_some((self.ty, *rhs))
    }
}

/// An impl of one of the program's traits
#[derive(Clone, Debug)]
pub struct Clause {
    /// the number of the impl's parameters (`Ty::Param(i)`, i < n)
    pub n: usize,
    /// the self type (None: not resolved, any type)
    pub self_ty: Option<Ty>,
    /// The concrete outer shape is known, but substitution may change
    /// its representation (for example Cow<T> becoming Cow<str>).
    pub specialized_self: bool,
    /// the trait's arguments (None: not resolved, any)
    pub args: Option<Vec<Ty>>,
    pub body: Vec<Pred>,
    /// the impl's item, for reports
    pub item: usize,
    /// zustc read all of the impl: nothing was weakened (no where clause left out, the head resolved and with no
    /// associated type). Only such a clause's `Yes` counts where a `Yes` is reported (E0119)
    pub exact: bool,
    /// not exact only by the bindings of a std trait's bound (`T: Iterator<Item = u8>`), which are not read: still a
    /// witness of a conflict where the bound's trait goal is one another crate may make hold, its bindings with it
    pub loose: bool,
    /// the where clauses on what is not a parameter (`where T::A: Foo`, `where (): Tr`) were all read (the driver
    /// reads them from the header's text: TraitDb::add_where)
    pub where_ok: bool,
    /// the associated types the impl defines (`type Assoc = u32;`), over its parameters
    pub assocs: Vec<(String, Ty)>,
    /// the head as written (the self type, then the trait's arguments, as Rust writes each), when it names a std type
    /// the prelude makes an alias of another (`OsString`, `Path`, `OsStr`): aliased_head
    pub alias: Option<Vec<String>>,
    /// the regions of the impl's head, where it names some (Summary::impl_head): a goal that selects the impl
    /// relates its own to them (regionck's trait obligations)
    pub head: Option<Box<crate::types::RHeadSyn>>,
    /// The head's self slots belong directly to the nominal type, without a type alias.
    pub direct_self_regions: bool,
    /// bit i when the impl's parameter i is declared `?Sized` (the rest are implicitly Sized)
    pub maybe_unsized: u64,
}

impl Clause {
    /// Whether the solution gives a parameter of the program's impl that is Sized an unsized type: `impl<T> Tr for
    /// Arc<T>` is no `Arc<dyn Tr>`'s, that of a `T: ?Sized` is
    fn unsized_for_sized(&self, p: &Program, sol: &[Option<Ty>]) -> bool {
        (self.item as u32) < p.std_items_from
            && sol.iter().enumerate().any(|(k, ty)| ty.is_some_and(Ty::is_unsized) && (k >= 64 || self.maybe_unsized & 1 << k == 0))
    }
}

#[derive(Clone, Debug)]
struct ImplProjection {
    item: usize,
    subject: Ty,
    owner: String,
    args: Vec<Ty>,
}

#[derive(Clone, Debug)]
struct OverlapProjection {
    index: usize,
    subject: Ty,
    owner: String,
    member: String,
    args: Vec<Ty>,
}

pub(crate) struct ResultProjection<'a> {
    pub(crate) parameters: usize,
    pub(crate) receiver: u8,
    pub(crate) pattern: Ty,
    pub(crate) component: u8,
    pub(crate) source_trait: &'a str,
    pub(crate) source_member: &'a str,
}

/// The program's impls of its own traits, by trait name
#[derive(Default, Debug, Clone)]
pub struct TraitDb {
    /// Explicit supertrait references, with type arguments and where-Self edges retained.
    assoc_supers: FxMap<String, Vec<String>>,
    /// Defaulted associated types also participate in projection name lookup.
    default_assoc_types: FxSet<(String, String)>,
    /// By impl item, the generic associated types whose value names none of their own parameters (`type Y<T> =
    /// bool;`): that value for any arguments. Read only for a binding the value does not meet (closed_gat_value)
    closed_gats: FxMap<usize, Vec<(String, Ty)>>,
    /// Lazily narrow goals on nominal types in large impl groups.
    nominal_impls: OnceLock<FxMap<String, NominalImpls>>,
    projected_subject_traits: FxSet<String>,
    /// By std trait (Copy, Clone), the program's impls of it with where clauses binding an associated type of a type
    /// that holds their parameters (`impl<T: Copy> Copy for S<T> where S<T>: Tr<Out = T>`), as clauses of those where
    /// clauses alone: the impls of std's traits have no clauses, and the nominal impl table reads no where clause
    std_impl_wheres: FxMap<String, Vec<Clause>>,
    /// Qualified projections written as trait arguments in concrete impl headers.
    impl_projections: Vec<ImplProjection>,
    /// Projected trait arguments whose bounds can be proved after matching a concrete impl.
    overlap_projections: FxMap<usize, Vec<OverlapProjection>>,
    pub clauses: FxMap<String, Vec<Clause>>,
    /// Nominal std Future impls indexed for Output normalization alone.
    future_output_clauses: FxMap<u32, Vec<Clause>>,
    /// Additional outlives obligations of those Future impls, by impl item.
    future_static_bounds: FxMap<usize, Vec<Ty>>,
    /// Signatures demanded by a blanket impl's bound on its callable Self.
    callable_signatures: FxMap<usize, &'static crate::types::FnTy>,
    /// Callable parameter signatures on nominal impls, indexed by trait and impl item.
    nominal_callable_bounds: FxMap<String, FxMap<usize, Vec<(u8, &'static crate::types::FnTy)>>>,
    /// whether a clause's where clauses have one under a binder of its own (`impl<'s, T> Outer for &'s T where for<'a>
    /// (&'a (), Self): Need`, which the driver adds with add_where): a method call of such an impl makes its obligation
    /// (acg's method_hr_where)
    pub hr_where: bool,
    /// the program's traits (only these are solved here; the rest are asked of `implements`)
    pub user: crate::fxhash::FxSet<String>,
    /// the traits the prelude declares: `implements` judges these exactly for scalars and plain structs
    pub prelude: crate::fxhash::FxSet<String>,
    /// the auto traits (Send, Sync) among each program trait's own supertraits (`trait Foo: Send`): the summaries'
    /// supertraits leave them out, the driver reads them from the trait's header
    pub auto_supers: FxMap<String, Vec<String>>,
    /// the names of associated types that impls zustc has no clauses of define (the prelude's, and the program's impls
    /// of std's traits): a projection by such a name alone (`T::Item`, no trait) is not normalized here
    pub other_assoc: crate::fxhash::FxSet<String>,
    /// the program's traits a goal of which has regions to relate: some impl's head names a lifetime or binds one in a
    /// fn pointer type, or one of its where clauses is of such a trait (regionck's trait obligations look only at
    /// bounds of these)
    pub lt_traits: crate::fxhash::FxSet<String>,
    /// User traits with lifetime parameters whose declaration adds no type-outlives or compound predicates.
    pub lt_traits_without_type_predicates: FxSet<String>,
    /// An impl's trait arguments carry region information used by trait-object coercions.
    pub has_trait_arg_regions: bool,
    /// the program's traits an impl of which asks 'static of a type parameter, from a where clause under a binder on
    /// its GAT (`for<'a> T::Projected<'a>: MyTrait` with `type Projected<'a> where Self: 'a`: the driver's head
    /// `T: 'static`), and those an impl of which has a where clause of such a trait: their goals on types with
    /// placeholders in them are proved by impls in the region check too (rg_obligation)
    pub static_traits: crate::fxhash::FxSet<String>,
}

const INDEX_IMPLS_AFTER: usize = 16;

#[derive(Clone, Debug, Default)]
struct NominalImpls {
    by_base: FxMap<u32, Vec<usize>>,
    open: Vec<usize>,
}

/// A bound as text with an instance's types for the item's parameters (`AsRef<T>` with T = str: `AsRef<str>`) and
/// no lifetimes (`Into<&'a str>`: `Into<&str>`, `Foo<'a>`: `Foo`): None when a parameter's type has no name zustc
/// could write back (a placeholder, a closure)
pub fn instantiate_bound(p: &Program, b: &str, gn: &[&str], inst: &[Ty]) -> Option<String> {
    let mut out = String::new();
    let cs: Vec<char> = b.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '\'' {
            // (a lifetime: dropped, with the comma or space after it)
            i += 1;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            while i < cs.len() && (cs[i] == ',' || cs[i] == ' ') {
                i += 1;
            }
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            let w: String = cs[st..i].iter().collect();
            let path = st > 0 && cs[st - 1] == ':';
            match gn.iter().position(|g| *g == w).filter(|_| !path) {
                Some(k) => {
                    let t = *inst.get(k)?;
                    if p.names_placeholder(t, 0) || matches!(t, Ty::Struct(s) if p.closure_of_struct.contains_key(&p.base_of(s))) {
                        return None;
                    }
                    out.push_str(&p.tn(t));
                }
                None => out.push_str(&w),
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    // (`Foo<>` left by a lifetime-only argument list)
    let out = out.replace("<>", "").replace("< >", "");
    Some(out.trim_end_matches([',', ' ']).to_string())
}

/// The root of placeholder sid (a projection's, `I::Item`'s, is its parameter's), its fn's where clauses whose subject is
/// not a parameter, and the parameter's name
fn placeholder_env_preds(p: &Program, sid: u32) -> Option<(&[(crate::types::TySyn, String, Vec<String>)], &str)> {
    if p.fn_preds.is_empty() {
        return None;
    }
    let mut root = sid;
    for _ in 0..8 {
        let Some((b, _, _)) = p.assoc_placeholder_of(root) else { break };
        root = b;
    }
    let ps = p.placeholder_owner(root).and_then(|(f, _)| p.fn_preds.get(&f))?;
    Some((ps.as_slice(), p.structs[root as usize].name.trim_end_matches('#')))
}

/// Whether the fn of placeholder sid (of a projection's placeholder, `I::Item`'s, the fn of its parameter's) has a
/// where clause on a projection or on an alias of one that may give the trait tr (`where I::Item: Wf`,
/// `<Ul as Add<Ur>>::Output: Unsigned`, `Sum<Ul, Ur>: Unsigned`, through supertraits too, `where Self:` ones included):
/// one equal to the placeholder (`I: Iterator<Item = T>`) gives it the clause's bounds, which its own do not show, and a
/// projection's placeholder may be the clause's type (typenum's `PInt::new()` in `impl Add<PInt<Ur>> for PInt<Ul>`).
/// Not one whose bounds do not give tr (`A::Item: Clone` for Copy), nor one on another type (`Slots<N, S>: Visit<u16>`:
/// where_clause_meets_impl), nor one on a projection that cannot be the placeholder (`I::Item: Eq` for an unbound `U`).
/// An alias of a projection is read as the projection it stands for (`Item<I>` of `type Item<I> = <I as
/// Iterator>::Item`)
fn owner_has_env_preds(p: &Program, sid: u32, tr: &str) -> bool {
    let Some((ps, name)) = placeholder_env_preds(p, sid) else { return false };
    let proj = p.assoc_placeholder_of(sid);
    ps.iter().any(|(t, qual, bounds)| {
        projection_may_be(p, sid, proj.as_ref(), name, t, qual, 0)
            && bounds.iter().any(|bound| bound_gives(p, bound, tr))
    }) || refute::given_by_projection(p, Ty::Struct(sid), tr)
}

/// What a type alias with these arguments stands for, by one step
fn expand_alias(p: &Program, syntax: &crate::types::TySyn) -> Option<crate::types::TySyn> {
    use crate::types::TySyn;
    let (alias, args) = match syntax {
        TySyn::Named(alias) => (alias, &[][..]),
        TySyn::App(alias, args) => (alias, args.as_slice()),
        _ => return None,
    };
    let (params, body) = p.aliases.get(alias)?;
    let mut arguments = std::borrow::Cow::Borrowed(args);
    if args.len() != params.len() {
        let remaining = p.alias_defaults.get(alias).filter(|d| d.len() == params.len())?.get(args.len()..)?;
        let arguments = arguments.to_mut();
        for default in remaining {
            arguments.push(crate::program::subst_names_syn(default.as_ref()?, params, arguments, 0));
        }
    }
    Some(crate::program::subst_names_syn(body, params, &arguments, 0))
}

/// What a type alias stands for, through the aliases it is written with (None of another type)
fn alias_expansion(p: &Program, syntax: &crate::types::TySyn) -> Option<crate::types::TySyn> {
    let mut found = expand_alias(p, syntax)?;
    for _ in 0..8 {
        let Some(next) = expand_alias(p, &found) else { break };
        found = next;
    }
    Some(found)
}

/// Whether a where predicate, including one written through an alias, could
/// describe this placeholder's associated type or bind to the placeholder itself.
fn projection_may_be(
    p: &Program,
    sid: u32,
    proj: Option<&(u32, String, String)>,
    name: &str,
    syntax: &crate::types::TySyn,
    qual: &str,
    depth: u8,
) -> bool {
    use crate::types::TySyn;
    if depth >= 8 {
        return false;
    }
    let TySyn::Assoc(base, member) = syntax else {
        return expand_alias(p, syntax).is_some_and(|expanded| projection_may_be(p, sid, proj, name, &expanded, qual, depth + 1));
    };
    let (base, member, owner, trait_args) = if let Some(qualified) = member.strip_prefix(crate::ast_types::TARGS_PREFIX) {
        let Some((owner, member)) = qualified.split_once('#') else { return false };
        let TySyn::Tuple(parts) = &**base else { return false };
        let Some((base, args)) = parts.split_first() else { return false };
        (base, member, owner, Some(args))
    } else {
        let (member, written_owner) = crate::ast_types::split_trait_assoc(member);
        (&**base, member, written_owner.unwrap_or(qual), None)
    };
    if member.starts_with(crate::ast_types::GAT_PREFIX) {
        // This fallback matches ordinary associated type bindings. It has no
        // evidence tying a specific GAT application to the requested type.
        return false;
    }
    let member = member.trim_start_matches(crate::ast_types::NO_STD_ASSOC);
    let matches_owner = |bound: &str| {
        (owner.is_empty() || trait_name(bound) == trait_name(owner))
            && trait_args.is_none_or(|args| crate::ast_summary::bound_args(bound).is_some_and(|(_, bound_args)| {
                bound_args == args || projection_arguments_match(p, sid, proj, args, &bound_args)
            }))
    };
    let param = match base {
        TySyn::Named(n) if !n.contains([':', '<']) => Some(n.as_str()),
        _ => None,
    };
    match proj {
        Some((b, bound, of)) => {
            matches_owner(bound) && of.rsplit([':', '#']).next().unwrap_or(of) == member
                && param.is_none_or(|x| p.structs[*b as usize].name.strip_suffix('#').is_none_or(|bn| bn.contains([':', '<']) || bn == x))
        }
        None => {
            let Some((f, _)) = p.placeholder_owner(sid) else { return true };
            let gens = &p.sigs[f as usize].generics;
            let binds = |b: &String| {
                matches_owner(b) && crate::ast_summary::assoc_bindings(b).iter()
                    .any(|(n, t)| n == member && matches!(t, TySyn::Named(x) if x == name))
            };
            // (a clause on a projection of another type, or of a parameter the fn's generics do not list: may be)
            param.and_then(|x| gens.iter().find(|(n, _)| n == x)).is_none_or(|(_, bs)| bs.iter().any(binds))
        }
    }
}

/// Compare aliases in a projection's trait arguments while keeping the caller's
/// type parameters in scope. Use written equality for shapes that can hide regions.
fn projection_arguments_match(
    p: &Program,
    sid: u32,
    projection: Option<&(u32, String, String)>,
    args: &[crate::types::TySyn],
    bound_args: &[crate::types::TySyn],
) -> bool {
    if args.len() != bound_args.len() {
        return false;
    }
    let root = projection.map_or(sid, |(base, _, _)| *base);
    let Some((owner, _)) = p.placeholder_owner(root) else { return false };
    let names: Vec<&str> = p.sigs[owner as usize].generics.iter().map(|(name, _)| name.as_str()).collect();
    args.iter().zip(bound_args).all(|(arg, bound_arg)| {
        arg == bound_arg || match (p.resolve_g(arg, &names), p.resolve_g(bound_arg, &names)) {
            (Ok(a), Ok(b)) => a == b && p.types_without_lifetimes(a, 0),
            _ => false,
        }
    })
}

/// p.bound_implies(b, [tr]) through the where-Self edges of the program's traits too: `trait Sub where Self: Wf` is
/// `trait Sub: Wf`
fn bound_gives(p: &Program, b: &str, tr: &str) -> bool {
    let mut todo = vec![b];
    let mut seen: Vec<&str> = vec![];
    while let Some(b) = todo.pop() {
        if p.bound_implies(b, &[tr], true, 0) {
            return true;
        }
        let n = trait_name(b);
        if seen.contains(&n) || !p.tdb.user.contains(n) {
            continue;
        }
        seen.push(n);
        todo.extend(p.tdb.assoc_supers.get(n).into_iter().flatten().filter(|s| !s.starts_with('#')).map(|s| s.trim()));
        todo.extend(p.trait_supers.get(n).into_iter().flatten().map(|s| s.trim()));
    }
    false
}

/// Type parameters keep their identity in the goal. Written regions are erased, so
/// a lifetime-bearing pattern cannot establish equality by comparing lowered types.
fn region_free_impl_pattern(p: &Program, ty: Ty, depth: u8) -> bool {
    if depth > 24 {
        return false;
    }
    let check = |ty| region_free_impl_pattern(p, ty, depth + 1);
    match ty {
        Ty::Ref(..) | Ty::Dyn(_) => false,
        Ty::Assoc(assoc) => !assoc.name.contains(crate::ast_types::GAT_PREFIX) && check(assoc.base),
        Ty::Array(inner, _) | Ty::Slice(inner) | Ty::Box(inner) | Ty::Ptr(_, inner) => check(*inner),
        Ty::Fn(sig) => sig.params.iter().copied().all(check) && check(sig.ret),
        Ty::Struct(id) => p.adt_regions.get(&p.base_of(id)).is_none_or(|r| r.lts.is_empty())
            && p.structs[id as usize].args.iter().copied().all(check),
        _ => true,
    }
}

/// Whether the caller's where clauses supply the trait goal of this impl.
#[cold]
#[inline(never)]
pub fn where_clause_meets_impl(p: &Program, t: Ty, callee: u32, args: &[Ty], param: usize) -> bool {
    if p.fn_preds.is_empty() {
        return false;
    }
    let sig = &p.sigs[callee as usize];
    // (the prelude writes some of std's trait methods among the type's own, `Vec::clone`)
    let of_prelude = || {
        let own = p.item_of[callee as usize].is_none_or(|item| item < p.prelude_from);
        match p.names[callee as usize].rsplit("::").next() {
            _ if own => None,
            Some("clone") => Some("Clone"),
            Some("eq" | "ne") => Some("PartialEq"),
            Some("partial_cmp" | "lt" | "le" | "gt" | "ge") => Some("PartialOrd"),
            Some("cmp") => Some("Ord"),
            _ => None,
        }
    };
    let (Some(imp), Some(self_pattern)) = (sig.impl_trait.as_deref().or_else(of_prelude), sig.self_ty) else { return false };
    let mut caller = None;
    if !refute::owner_of(p, t, &mut caller, 0) || caller.is_none() && !args.iter().all(|&a| refute::owner_of(p, a, &mut caller, 0)) {
        return false;
    }
    let Some(caller) = caller else { return false };
    let Some(preds) = p.fn_preds.get(&caller) else { return false };
    let trait_patterns = p.generic_impl_fn_targs.get(&callee)
        .or_else(|| p.impl_fn_targs.get(&callee)).map_or(&[][..], Vec::as_slice);
    // A caller's trait goal discharges impl bounds, but each method's own bounds still apply.
    let Ok(param) = u8::try_from(param) else { return false };
    if !p.names_param(self_pattern, param) && !trait_patterns.iter().any(|&ty| p.names_param(ty, param)) {
        return false;
    }
    // (an impl for a reference, `impl<P: Copy> Mul<S> for &NI<P>`, or of a trait for one, `Mul<&S>`: the caller's where
    // clause for the reference, `for<'a> &'a NI<P>: Mul<&'a S>`, gives the goal at the references' lifetimes whatever
    // the impl's lifetimes are, elliptic-curve's NonIdentity. Its lifetimes are those of the references the self type
    // and the trait's arguments start with, and nothing else names one)
    let mut refs = 0;
    let mut referent = |mut ty: Ty| {
        while let Ty::Ref(_, inner) = ty {
            ty = *inner;
            refs += 1;
        }
        ty
    };
    let referents: Vec<Ty> = std::iter::once(self_pattern).chain(trait_patterns.iter().copied()).map(&mut referent).collect();
    if sig.regions.as_ref().is_some_and(|r| r.outer > refs) || !referents.iter().all(|&ty| region_free_impl_pattern(p, ty, 0)) {
        return false;
    }
    let wanted_trait = trait_name(imp);
    let caller_sig = &p.sigs[caller as usize];
    let caller_args: Vec<Ty> = caller_sig.generics.iter().enumerate()
        .map(|(i, (name, bounds))| Ty::Struct(p.placeholder(caller, i as u32, name, bounds))).collect();
    let caller_names: Vec<&str> = caller_sig.generics.iter().map(|(name, _)| name.as_str()).collect();
    let owner = p.subst(self_pattern, args);
    let env = crate::program::TyEnv {
        root: Some(caller),
        self_sid: None,
        params: caller_names.iter().zip(&caller_args).map(|(&name, &ty)| (name.to_owned(), ty)).collect(),
        self_ty: caller_sig.self_ty.map(|ty| p.subst(ty, &caller_args)),
    };
    let resolve = |syntax: &crate::types::TySyn, qual: &str| {
        p.pred_subject(syntax, qual, caller_sig, &caller_names, &caller_args)
            .or_else(|| qual.is_empty().then(|| p.resolve_env(syntax, &env).ok()).flatten())
    };
    preds.iter().any(|(subject, qual, bounds)| {
        bounds.iter().any(|bound| {
            // (a bound with bindings, `Mul<S, Output = P>`, too: bound_args leaves them out, and the trait's arguments
            // decide the impl)
            // (lifetimes only of references, `Mul<&'a S>`: the impl's are of its references, above)
            // (or of a trait whose supertrait it is, `where N<T>: Eq` for its PartialEq)
            if trait_name(bound) != wanted_trait && (bound.contains('<') || !p.bound_implies(bound, &[wanted_trait], false, 0)) || !lifetimes_of_references_only(bound) {
                return false;
            }
            let same_args = if bound.contains('<') {
                crate::ast_summary::bound_args(bound).is_some_and(|(_, syntax)| {
                    syntax.len() == trait_patterns.len()
                        && syntax.iter().zip(trait_patterns).all(|(s, &pat)| resolve(s, "") == Some(p.subst(pat, args)))
                })
            } else {
                // (`where Vec<T>: PartialEq`, by std's `impl<T: PartialEq<U>, U> PartialEq<Vec<U>> for Vec<T>`)
                trait_patterns.is_empty() || matches!(trait_patterns, [pat] if p.subst(*pat, args) == owner)
            };
            // (whose bindings are the impl's associated types: `Output = u8` of an impl whose Output is `P` makes
            // the result another type, which the impl does not give, so the impl's bounds are still asked)
            same_args && resolve(subject, qual) == Some(owner)
                && (!bound.contains('=') || p.binding_mismatch(owner, bound, &caller_names, &caller_args, Some(caller_sig)).is_none())
        })
    })
}

/// Whether every lifetime a bound writes is a reference's, `&'a S` (not `Foo<'a>`, `'a` or `dyn Tr + 'a`)
fn lifetimes_of_references_only(bound: &str) -> bool {
    let b = bound.as_bytes();
    (0..b.len()).filter(|&i| b[i] == b'\'').all(|i| {
        let mut j = i;
        while j > 0 && b[j - 1] == b' ' {
            j -= 1;
        }
        let after = b[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
        j > 0 && b[j - 1] == b'&' && b.get(i + 1 + after).is_some_and(|c| *c == b' ')
    })
}

/// A bound's trait, its path's last segment (`a::Foo < 'x >`: `Foo`)
pub fn trait_name(b: &str) -> &str {
    let n = b.split(['<', '(']).next().unwrap_or(b).trim();
    n.path_tail().unwrap_or(n).trim()
}

/// The trait of a bound written without arguments but its associated types' (`Wf<Assoc = U>`, `Tr<A: Clone>`:
/// `Wf`, `Tr`), or without any (`Wf`): a type that has no impl of the trait meets neither. None for a bound with type,
/// const or lifetime arguments (`Tr<u8>`), a closure bound or one under a binder
pub fn bindings_only_trait(b: &str) -> Option<&str> {
    let b = b.trim();
    let Some(lt) = b.find('<') else {
        return (!b.is_empty() && !b.contains(['(', '\'', ' ', '?', '#'])).then(|| b.path_tail().unwrap_or(b));
    };
    let (n, rest) = (b[..lt].trim(), b[lt + 1..].strip_suffix('>')?);
    if n.is_empty() || n.contains(['(', '\'', ' ', '?', '#']) || n == "for" {
        return None;
    }
    // (each argument at the top level an associated type's name, then `=` or one `:`)
    let (mut depth, mut start) = (0u32, 0);
    let bytes = rest.as_bytes();
    for i in 0..=bytes.len() {
        match bytes.get(i) {
            Some(b'<' | b'(' | b'[') => depth += 1,
            Some(b'>') if i > 0 && bytes[i - 1] == b'-' => {}
            Some(b'>' | b')' | b']') => depth = depth.saturating_sub(1),
            Some(b',') | None if depth == 0 => {
                let part = rest[start..i].trim_start();
                let name = part.len() - part.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_').len();
                let after = part[name..].trim_start();
                let binding = after.starts_with('=') && !after.starts_with("==")
                    || after.starts_with(':') && !after.starts_with("::");
                if name == 0 || !binding {
                    return None;
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    Some(n.path_tail().unwrap_or(n))
}

/// A closure bound's kind (`Fn`, `FnMut`, `FnOnce`), its text without lifetimes, and the lifetimes of its parameters
/// in order: None for one in scope or 'static, which is one region; Some(k) for one the bound binds (elided, `'_`,
/// or named and not in scope: a `for<'x>` binder's), numbered by name, an elided one a fresh one each. A path that
/// writes none of its type's lifetimes (`V<T>` for `struct V<'a, T>`) elides each of them. None for a bound of
/// another kind, or a parameter type whose lifetimes this does not read (a projection, a trait object, a fn pointer)
fn callable_lts(p: &Program, b: &str, scope: &[String]) -> Option<(String, String, Vec<Option<u32>>)> {
    use crate::parse::{Bound, GArg, ItemKind, Ty as PTy};
    let body = b.trim();
    let body = match body.strip_prefix("for<") {
        Some(rest) => rest.split_once('>')?.1.trim(),
        None => body,
    };
    let kind = ["FnOnce", "FnMut", "Fn"].into_iter().find(|k| body.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('(')))?;
    let f = crate::parse::parse_file(&format!("type __B = dyn {body};")).ok()?;
    let ItemKind::Type(_, _, _, Some(PTy::Dyn(bs))) = &f.items.first()?.kind else { return None };
    let [Bound::Trait(_, path)] = bs.as_slice() else { return None };
    let (params, _) = path.segs.last()?.fn_args.as_ref()?;
    fn walk(p: &Program, t: &PTy, scope: &[String], named: &mut Vec<String>, fresh: &mut u32, out: &mut Vec<Option<u32>>, depth: u32) -> Option<()> {
        if depth > 8 {
            return None;
        }
        let lt = |l: Option<&str>, named: &mut Vec<String>, fresh: &mut u32, out: &mut Vec<Option<u32>>| {
            out.push(match l {
                None | Some("'_") => {
                    *fresh += 1;
                    Some(1000 + *fresh)
                }
                Some("'static") => None,
                Some(l) if scope.iter().any(|x| x == l) => None,
                Some(l) => Some(named.iter().position(|x| x == l).unwrap_or_else(|| {
                    named.push(l.to_string());
                    named.len() - 1
                }) as u32),
            })
        };
        match t {
            PTy::Ref(l, _, i) => {
                lt(l.as_deref(), named, fresh, out);
                walk(p, i, scope, named, fresh, out, depth + 1)
            }
            PTy::Path(None, path) => {
                for (k, sg) in path.segs.iter().enumerate() {
                    if sg.fn_args.is_some() {
                        return None;
                    }
                    let written: Vec<&str> = sg.args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l.as_str()) } else { None }).collect();
                    // (a type of the program's that writes none of its lifetimes: each elided)
                    let hidden = if k + 1 == path.segs.len() && written.is_empty() {
                        p.struct_index.get(&sg.name).and_then(|&sid| p.adt_regions.get(&p.base_of(sid))).map_or(0, |r| r.lts.len())
                    } else {
                        0
                    };
                    for l in written {
                        lt(Some(l), named, fresh, out);
                    }
                    for _ in 0..hidden {
                        lt(None, named, fresh, out);
                    }
                    for a in &sg.args {
                        match a {
                            GArg::Ty(x) => walk(p, x, scope, named, fresh, out, depth + 1)?,
                            GArg::Lifetime(_) => {}
                            _ => return None,
                        }
                    }
                }
                Some(())
            }
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => walk(p, i, scope, named, fresh, out, depth + 1),
            PTy::Tuple(ts) => ts.iter().try_for_each(|x| walk(p, x, scope, named, fresh, out, depth + 1)),
            PTy::Path(Some(_), _) | PTy::Dyn(_) | PTy::Impl(_) | PTy::Fn(..) => None,
            _ => Some(()),
        }
    }
    let (mut named, mut fresh, mut out) = (vec![], 0u32, vec![]);
    for t in params {
        walk(p, t, scope, &mut named, &mut fresh, &mut out, 0)?;
    }
    // (the text without lifetimes, nor spaces)
    let mut shape = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            while chars.peek().is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                chars.next();
            }
            while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
                chars.next();
            }
            continue;
        }
        if !c.is_whitespace() {
            shape.push(c);
        }
    }
    let shape = shape.replace("<>", "").replace(",>", ">");
    Some((kind.to_string(), shape, out))
}

/// A bound's trait and its lifetime arguments (`Foo < 'tcx , 'x >`: Foo, ['tcx, 'x]); None where it has other
/// arguments (types, bindings, `Fn(..)` sugar)
fn lt_args_of(b: &str) -> Option<(&str, Vec<&str>)> {
    let b = b.trim();
    if b.contains('(') || b.contains('=') {
        return None;
    }
    let (head, rest) = match b.find('<') {
        Some(i) => (&b[..i], Some(&b[i + 1..])),
        None => (b, None),
    };
    let name = head.trim();
    let name = name.path_tail().unwrap_or(name).trim();
    let args = match rest {
        None => vec![],
        Some(r) => {
            let r = r.trim_end().strip_suffix('>')?;
            if !r.contains(['<', '>', '&']) {
                r.split(',').map(str::trim).filter(|a| !a.is_empty()).map(|a| (a.len() > 1 && a.starts_with('\'') && a[1..].chars().all(|c| c.is_alphanumeric() || c == '_')).then_some(a)).collect::<Option<Vec<_>>>()?
            } else {
                // (type arguments with references in them, `Bar<&'a isize>`: the lifetimes they name, in the order
                // written; one with no lifetime at all is not followed)
                let mut v = vec![];
                let b = r.as_bytes();
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'\'' {
                        let j = r[i + 1..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(r.len(), |k| i + 1 + k);
                        if j > i + 1 {
                            v.push(&r[i..j]);
                        }
                        i = j;
                    } else {
                        i += 1;
                    }
                }
                if v.is_empty() {
                    return None;
                }
                v
            }
        }
    };
    Some((name, args))
}

/// The std traits the solver answers of `()` from std's list
pub fn unit_judged(tr: &str) -> bool {
    STD_EXACT.contains(&tr) || matches!(tr, "Sized" | "Send" | "Sync" | "Iterator")
}

/// A type as rustc would print it in a message: an `impl Trait` argument's parameter (`__impl0`) as `impl Sync`,
/// without the module path zustc flattens names into (`a__b__Hidden` is `Hidden`) and zustc's own marks (`T#`,
/// `__u_`)
pub fn display_ty(p: &Program, t: Ty) -> String {
    let mut out = p.tn(t);
    // (the placeholders of `impl Trait` arguments in t, with their bounds)
    let mut todo = vec![t];
    let mut n = 0;
    while let Some(x) = todo.pop() {
        n += 1;
        if n > 64 {
            break;
        }
        match x {
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => todo.push(*i),
            Ty::Struct(sid) => {
                let sd = &p.structs[sid as usize];
                if let (Some(bs), true) = (&sd.placeholder, sd.name.starts_with("__impl")) {
                    let shown: Vec<String> = bs.iter().map(|b| bound_text(b)).collect();
                    out = out.replace(&sd.name, &format!("impl {}", shown.join(" + ")));
                }
                todo.extend(sd.args.iter().copied());
            }
            _ => {}
        }
    }
    let out = display_name(&out);
    if out.contains("__Cow") { std_cow_names(&out) } else { out }
}

/// std's Cow by the name written, not the prelude's form of it: the whole name only, not `My__CowStr`
#[cold]
pub fn std_cow_names(text: &str) -> String {
    let mut text = text.to_string();
    for (form, written) in [("__CowStr", "Cow<str>"), ("__CowOsStr", "Cow<OsStr>"), ("__CowPath", "Cow<Path>")] {
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let at: Vec<usize> = text.match_indices(form).map(|(i, _)| i)
            .filter(|&i| !word(text[..i].chars().next_back()) && !word(text[i + form.len()..].chars().next()))
            .collect();
        for i in at.into_iter().rev() {
            text.replace_range(i..i + form.len(), written);
        }
    }
    text
}

pub use crate::lexer::unhoisted;

/// A message with the names of the items hoisted out of fn bodies as they are written (unhoisted), if it has any
pub fn unhoisted_msg(msg: String) -> String {
    if !msg.contains("__h") {
        return msg;
    }
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg.as_str();
    // (a suffix was just left out: the next one may follow it, `S__h12__h3`)
    let mut after = false;
    while let Some(i) = rest.find("__h") {
        let digits = rest[i + 3..].bytes().take_while(u8::is_ascii_digit).count();
        let mut end = i + 3 + digits;
        // (`K__h0_`: a suffix the source has already is made longer, lexer::hoist_parts_at)
        let more = rest[end..].bytes().take_while(|&c| c == b'_').count();
        if digits > 0 && !rest[end + more..].starts_with(|c: char| c.is_alphanumeric()) {
            end += more;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let named = digits > 0 && (rest[..i].ends_with(word) || i == 0 && after) && (!rest[end..].starts_with(word) || rest[end..].starts_with("__"));
        out.push_str(&rest[..if named { i } else { end }]);
        rest = &rest[end..];
        after = named;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
#[test]
fn unhoisted_messages_have_the_names_as_written() {
    for (msg, written) in [
        ("type `S__h0`", "type `S`"), ("type `S__h12__h3`, `T__h1_`", "type `S`, `T`"), ("`S__h1__f`", "`S__f`"), ("`S__hx`, `__h3`", "`S__hx`, `__h3`"),
    ] {
        assert_eq!(unhoisted_msg(msg.to_string()), written);
    }
}

/// A name without the module path zustc flattens it into (`a__b__Hidden`: `Hidden`) and its marks (`#`, `__u_`)
pub fn display_name(s: &str) -> String {
    let s = s.replace("__u_", "").replace('#', "");
    let s = unrenamed_prelude_names(&s);
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut after_seg = false;
    while i < cs.len() {
        // (a path segment `seg__`: starts a word (or follows one just dropped), a lowercase letter first, then `__` and
        // an identifier)
        let word_start = after_seg || i == 0 || !(cs[i - 1].is_alphanumeric() || cs[i - 1] == '_');
        after_seg = false;
        if word_start && cs[i].is_ascii_lowercase() {
            let mut j = i;
            while j < cs.len() && (cs[j].is_ascii_lowercase() || cs[j].is_ascii_digit() || (cs[j] == '_' && cs.get(j + 1) != Some(&'_'))) {
                j += 1;
            }
            if j + 2 < cs.len() && cs[j] == '_' && cs[j + 1] == '_' && (cs[j + 2].is_alphabetic()) {
                i = j + 2;
                after_seg = true;
                continue;
            }
        }
        out.push(cs[i]);
        i += 1;
    }
    hide_default_hasher(&out)
}

/// The prelude's types renamed beside a program's own of the name shown as std names them: `__p_LinkedList<f64>` as
/// `LinkedList<f64>` (a word that starts with `__p_` and names no such type is kept)
pub fn unrenamed_prelude_names(s: &str) -> String {
    if !s.contains("__p_") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(k) = rest.find("__p_") {
        let (head, tail) = rest.split_at(k);
        out.push_str(head);
        let end = tail[4..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(tail.len(), |e| e + 4);
        let word_start = !head.ends_with(|c: char| c.is_alphanumeric() || c == '_');
        out.push_str(if word_start { crate::prelude::unrenamed(&tail[..end]) } else { &tail[..end] });
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// A collection's default hasher left out, as rustc prints it: `HashMap<u8, String>`, not
/// `HashMap<u8, String, RandomState>` (the prelude's `HashMap<K, V, S = RandomState>` / `HashSet<T, S = RandomState>`)
pub fn hide_default_hasher(s: &str) -> String {
    if !s.contains("RandomState") {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    // (`s[from..]` is not yet copied; only ASCII bytes are matched, so every cut is at a char boundary)
    let (mut from, mut i) = (0, 0);
    while i < b.len() {
        let opens = |name: &str| s[..=i].ends_with(name) && (i + 1 == name.len() || !(b[i - name.len()].is_ascii_alphanumeric() || b[i - name.len()] == b'_'));
        if b[i] == b'<' && (opens("HashMap<") || opens("HashSet<")) {
            // (the matching `>` and the comma before the last argument at depth 1)
            let (mut depth, mut j, mut last) = (1, i + 1, i + 1);
            while j < b.len() && depth > 0 {
                match b[j] {
                    b'<' | b'(' | b'[' => depth += 1,
                    b'>' | b')' | b']' => depth -= 1,
                    b',' if depth == 1 => last = j,
                    _ => {}
                }
                j += 1;
            }
            if depth == 0 && last > i + 1 && s[last + 1..j - 1].trim() == "RandomState" {
                out.push_str(&s[from..=i]);
                out.push_str(&hide_default_hasher(&s[i + 1..last]));
                out.push('>');
                from = j;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&s[from..]);
    out
}

/// rustc's words for `t: tr` not holding
pub fn not_held(t: &str, tr: &str) -> String {
    let tr_shown = display_name(tr);
    let tr = tr_shown.as_str();
    match tr {
        "Send" => format!("`{t}` cannot be sent between threads safely"),
        "Sync" => format!("`{t}` cannot be shared between threads safely"),
        "Unpin" => format!("`{t}` cannot be unpinned"),
        "Iterator" => format!("`{t}` is not an iterator"),
        "Future" | "IntoFuture" => format!("`{t}` is not a future"),
        "Sized" => format!("the size for values of type `{t}` cannot be known at compilation time"),
        "Display" | "Debug" => format!("`{t}` doesn't implement `{tr}`"),
        // (std's on_unimplemented of the comparison traits: `Rhs` defaults to Self)
        "PartialEq" | "PartialOrd" => format!("can't compare `{t}` with `{t}`"),
        _ => match tr.strip_prefix("PartialEq<").or_else(|| tr.strip_prefix("PartialOrd<")).and_then(|r| r.strip_suffix('>')) {
            Some(rhs) => format!("can't compare `{t}` with `{}`", bound_text(rhs)),
            None => format!("the trait bound `{t}: {}` is not satisfied", bound_text(tr)),
        },
    }
}

/// A bound's text as rustc prints it: `Trait<isize>`, not the tokens' `Trait < isize >`
pub fn bound_text(b: &str) -> String {
    b.split_whitespace().collect::<Vec<_>>().join(" ").replace(" <", "<").replace("< ", "<").replace(" >", ">").replace(" ,", ",")
}

/// std's traits that `implements` judges exactly for scalars and plain structs, and that a type parameter has only by
/// its bounds
pub(crate) const STD_EXACT: &[&str] = &["Copy", "Clone", "Debug", "Display", "Default", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash"];

/// std's traits, written without arguments, none of whose supertraits (all the way up) is one of STD_EXACT nor a
/// formatting trait: `T: ToString` gives no Display (std's blanket impl is the other way), `T: Iterator` no Debug
pub(crate) const NO_EXACT_SUPERS: &[&str] = &[
    "ToString", "Iterator", "DoubleEndedIterator", "ExactSizeIterator", "FusedIterator", "FromStr", "Any", "LowerHex", "UpperHex", "Binary", "Octal",
    "LowerExp", "UpperExp", "Pointer",
    // (and none of placeholder_lacks_op's: no `DerefMut` nor `IndexMut`)
    "IntoIterator", "Extend", "FromIterator", "AsRef", "AsMut", "Borrow", "BorrowMut", "Into", "From", "TryFrom", "TryInto", "Fn", "FnMut",
    "FnOnce", "ToOwned", "Sum", "Product", "Future", "IntoFuture", "Hasher", "BuildHasher", "RangeBounds", "Add", "Sub", "Mul", "Div", "Rem",
    "BitAnd", "BitOr", "BitXor", "Shl", "Shr", "AddAssign", "SubAssign", "MulAssign", "DivAssign", "RemAssign", "BitAndAssign", "BitOrAssign",
    "BitXorAssign", "ShlAssign", "ShrAssign", "Read", "Write", "Seek", "BufRead",
];

/// Whether name is one of std's traits known here, none of which has an auto trait as a supertrait (nor do the Fn traits;
/// `Send` gives no `Sync`)
fn gives_no_auto(name: &str) -> bool {
    STD_EXACT.contains(&name) || NO_EXACT_SUPERS.contains(&name)
        || matches!(name, "Sized" | "Send" | "Sync" | "Unpin" | "Error" | "Deref" | "DerefMut" | "Index" | "IndexMut" | "Neg" | "Not")
}

/// The iterator traits' declared supertraits. This describes bounds on a
/// generic parameter, independently of which iterator impls the prelude loads.
pub(crate) fn iterator_supertraits(tr: &str) -> Option<&'static [&'static str]> {
    match tr {
        "Iterator" | "IntoIterator" => Some(&[]),
        "DoubleEndedIterator" | "ExactSizeIterator" | "FusedIterator" => Some(&["Iterator"]),
        _ => None,
    }
}

/// The recursion limit (rustc's is 128; zustc's goals are smaller)
const FUEL: u32 = 48;
const NORMALIZATION_DEPTH: u32 = 8;
const FUTURE_LAYOUT_DEPTH: u32 = 32;
const FUTURE_LAYOUT_FUEL: u32 = 192;
const AUTO_TRAIT_DEPTH: u32 = 24;
const FUTURE_LAYOUT_AUTO_DEPTH: u32 = 48;
const FUTURE_LAYOUT_AUTO_FUEL: u32 = 4096;
/// The most goals one question may visit
const BUDGET: u32 = 20_000;

struct FutureLayoutSearch {
    fuel: Cell<u32>,
    outputs: RefCell<FxMap<Ty, Ty>>,
    auto_fuel: Cell<u32>,
    auto_cycles: Cell<u32>,
    auto_proofs: RefCell<FxSet<(Ty, bool)>>,
}

/// An exact goal, using the trait name already owned by the database.
type Key<'a> = (Ty, &'a str, Vec<Ty>);
type Substitution<'a> = (&'a [&'a str], &'a [Ty]);

#[derive(Default)]
struct Search<'a> {
    stack: Vec<Key<'a>>,
    // Entries are local to this solver invocation, so they share its environment and matching mode.
    completed: FxMap<Key<'a>, (u32, Ans)>,
    cycle_cuts: u32,
    rigid_parameters: Option<&'a Substitution<'a>>,
    expand_trait_defaults: bool,
    region_free: bool,
    future_layout: Option<&'a FutureLayoutSearch>,
    /// A refutation for the generic fn whose placeholders the goal names (refute.rs): its where clauses, what the last
    /// goal without an impl was, and how many impls' heads were a goal's
    caller: Option<&'a refute::Caller<'a>>,
    leaf: Option<(Ty, String)>,
    heads: u32,
}

// Shallow one-off goals keep the stack used for cycle detection, without allocating a table.
const MEMOIZE_AFTER: u32 = 24;

impl TraitDb {
    /// The clauses of the impls of the program's traits in its first `user` summaries
    /// `header`: an item's impl header when the item is an impl's members (their associated types are the impl's)
    pub fn build(p: &Program, sums: &[Summary], user: usize, header: &dyn Fn(usize) -> Option<usize>) -> TraitDb {
        let mut db = TraitDb::default();
        let layout_markers = p.has_layout_projections();
        let mut standard_impls = false;
        // Keep the equalities that link the inputs of an iterator adapter,
        // e.g. B: Iterator<Item = A::Item> in impl Iterator for Either<A, B>.
        let iterator_binding = |s: &Summary| s.impl_generics.iter().any(|(_, bounds)| {
            bounds.iter().any(|b| trait_name(b) == "Iterator" && b.contains('='))
        });
        for s in &sums[..user.min(sums.len())] {
            standard_impls |= s.impl_trait.as_deref().is_some_and(|name| {
                matches!(trait_name(name), "AsRef" | "Borrow" | "BorrowMut" | "TryFrom" | "Future" | "Unpin") || crate::program::op_trait_bit(trait_name(name)) != 0
                    || trait_name(name) == "Iterator" && iterator_binding(s)
            });
            if let Some(tr) = &s.trait_decl {
                db.user.insert(tr.clone());
                if s.where_types.is_empty()
                    && s.hdr_regions.as_deref().is_some_and(|header| {
                        !header.lts.is_empty() && header.ty_outlives.is_empty()
                    })
                {
                    db.lt_traits_without_type_predicates.insert(tr.clone());
                }
            }
            for (key, values) in &s.trait_generics {
                match (key.as_str(), values.as_slice()) {
                    (crate::types::ASSOC_SUPER_REFS, supers) | (crate::types::LT_SUPERS, [_, supers @ ..]) => {
                        if let Some(tr) = &s.trait_decl {
                            db.assoc_supers.insert(tr.clone(), supers.to_vec());
                        }
                    }
                    (crate::types::DEFAULT_ASSOC_TYPE, [tr, member]) => {
                        db.default_assoc_types.insert((tr.clone(), member.clone()));
                    }
                    _ => {}
                }
            }
        }
        for s in &sums[user.min(sums.len())..] {
            if let Some(tr) = &s.trait_decl {
                db.prelude.insert(tr.clone());
            }
        }
        // (the associated types of each impl: its own summary's and its members')
        let mut defs: FxMap<usize, Vec<&crate::types::AssocSyn>> = FxMap::default();
        for (ii, s) in sums.iter().enumerate() {
            for a in &s.assocs {
                defs.entry(header(ii).unwrap_or(ii)).or_default().push(a);
            }
        }
        for (ii, s) in sums.iter().enumerate() {
            let h = header(ii).unwrap_or(ii);
            let tr = sums.get(h).and_then(|x| x.impl_trait.as_deref()).map(|t| t.split('<').next().unwrap_or(t).trim()).map(|t| t.path_tail().unwrap_or(t));
            if ii >= user || tr.is_none_or(|t| !db.user.contains(t)) {
                for a in &s.assocs {
                    db.other_assoc.insert(a.name.clone());
                }
            }
        }
        if db.user.is_empty() && !standard_impls {
            return db;
        }
        // (the program's own aliases, for the heads written through them: aliased_head)
        let own: OwnAliases = sums[..user.min(sums.len())].iter().flat_map(|s| s.aliases.iter().map(|(n, g, t)| (n.as_str(), (g.as_slice(), t)))).collect();
        for (ii, s) in sums.iter().enumerate().take(user) {
            let Some(tr) = &s.impl_trait else { continue };
            // (`impl a::Tr<u8> for S`: the trait's own name)
            let tr = tr.split('<').next().unwrap_or(tr).trim();
            let tr = tr.path_tail().unwrap_or(tr).to_string();
            let future_static = (tr == "Future" && !db.user.contains("Future")
                && defs.get(&ii).is_some_and(|defs| defs.iter().any(|def| def.name == "Output")))
                .then(|| future_static_bounds(p, s)).flatten();
            let future_binding = future_static.is_some();
            // Projection inference needs the predicates of generic Clone impls.
            // Registering concrete Clone impls outside layout queries can make
            // an unrelated blanket impl look mandatory for a rigid parameter.
            if !(matches!(tr.as_str(), "AsRef" | "Borrow" | "BorrowMut" | "TryFrom" | "Unpin") || crate::program::op_trait_bit(&tr) != 0
                || tr == "Iterator" && iterator_binding(s)
                || tr == "Clone" && !s.impl_generics.is_empty()
                || layout_markers && matches!(tr.as_str(), "Clone" | "Default") || db.user.contains(&tr) || future_binding)
            {
                continue;
            }
            // (nor one for a type of a length zustc cannot hold, which would wrap onto another's: syn_long_len)
            if s.impl_self_ty.as_ref().is_some_and(crate::program::syn_long_len) {
                continue;
            }
            let gn: Vec<&str> = s.impl_generics.iter().map(|g| g.0.as_str()).collect();
            let self_ty = s.impl_self_ty.as_ref().and_then(|t| if future_binding {
                p.resolve_impl_bound_ty(t, &gn, &s.impl_generics, None).ok()
            } else {
                p.resolve_g(t, &gn).ok()
            });
            let mut args = Some(Vec::new());
            for a in &s.impl_trait_args {
                match (p.resolve_g(a, &gn), args.as_mut()) {
                    (Ok(t), Some(v)) => v.push(t),
                    _ => args = None,
                }
            }
            let mut body = Vec::new();
            // (a where clause on a type that is not a parameter (`where Vec<T>: Debug`) is left out)
            let mut exact = self_ty.is_some() && args.is_some();
            // (and exact but for the bindings of std's traits: loose)
            let mut std_eqs = false;
            for (i, (_, bs)) in s.impl_generics.iter().enumerate() {
                for b in bs {
                    if let Some(pr) = pred_with_resolved_types(Ty::Param(i as u8), b, |ty| {
                        p.resolve_impl_bound_ty(ty, &gn, &s.impl_generics, s.impl_self_ty.as_ref()).ok()
                    }) {
                        // (an associated type's binding of std's trait (`Iterator<Item = u8>`) is left out, and of one
                        // of the program's that was not read; arguments not read)
                        let user_trait = db.user.contains(&pr.tr);
                        if b.contains('=') && !user_trait && !(crate::program::op_trait_bit(&tr) != 0 && crate::program::op_trait_bit(&pr.tr) != 0) {
                            std_eqs = true;
                        } else if (b.contains('=') && !pr.eqs_read) || (user_trait && pr.args.is_none()) {
                            exact = false;
                        }
                        body.push(pr);
                    }
                }
            }
            if let Some(Ty::Param(receiver)) = self_ty
                && let Some((_, bounds)) = s.impl_generics.get(receiver as usize)
            {
                let mut signatures = bounds.iter().filter_map(|b| crate::ast_summary::parse_fn_bound(b))
                    .filter(|(kind, _, _)| !db.user.contains(kind));
                if let (Some((_, params, ret)), None) = (signatures.next(), signatures.next())
                    && let Some(params) = params.iter().map(|ty| p.resolve_g(ty, &gn).ok()).collect()
                    && let Ok(ret) = p.resolve_g(&ret, &gn)
                {
                    db.callable_signatures.insert(ii, crate::types::intern_fn(crate::types::FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe: false, params, ret }));
                }
            }
            if matches!(self_ty, Some(Ty::Struct(_))) && args.is_some() {
                let signatures: Vec<_> = body.iter().filter_map(|predicate| {
                    let Ty::Param(index) = predicate.ty else { return None };
                    if !matches!(predicate.tr.as_str(), "Fn" | "FnMut" | "FnOnce") || db.user.contains(&predicate.tr) {
                        return None;
                    }
                    let (_, params, ret) = crate::ast_summary::parse_fn_bound(&predicate.raw)?;
                    let resolve = |ty| p.resolve_callable_bound_type(ty, &gn, &s.impl_generics, self_ty).ok();
                    let params = params.iter().map(resolve).collect::<Option<Vec<_>>>()?;
                    let ret = resolve(&ret)?;
                    Some((index, crate::types::intern_fn(crate::types::FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe: false, params, ret })))
                }).collect();
                if !signatures.is_empty() {
                    db.nominal_callable_bounds.entry(tr.clone()).or_default().insert(ii, signatures);
                }
            }
            let mut assocs = vec![];
            for a in defs.get(&ii).into_iter().flatten() {
                // (a generic associated type is not normalized here)
                if let Some(k) = a.generics.iter().position(|g| g == "#gat") {
                    let text = format!("{:?}", a.value);
                    if a.generics[..k].iter().map(String::as_str).eq(gn.iter().copied())
                        && !a.generics[k + 1..].iter().any(|g| text.contains(&format!("\"{g}\"")))
                        && let Ok(v) = p.resolve_impl_bound_ty(&a.value, &gn, &s.impl_generics, s.impl_self_ty.as_ref())
                    {
                        db.closed_gats.entry(ii).or_default().push((a.name.clone(), v));
                    }
                    continue;
                }
                let agn: Vec<&str> = a.generics.iter().map(|g| g.as_str()).collect();
                if agn == gn {
                    if let Ok(v) = p.resolve_impl_bound_ty(&a.value, &gn, &s.impl_generics, s.impl_self_ty.as_ref()) {
                        assocs.push((a.name.clone(), v));
                    }
                }
            }
            if !s.impl_trait_args.is_empty() && gn.is_empty() && s.where_types.is_empty() && s.hdr_regions.is_none() {
                for arg in &s.impl_trait_args {
                    if let Some(projection) = db.impl_projection(p, ii, arg) {
                        db.impl_projections.push(projection);
                    }
                }
            }
            let self_projection = self_ty.is_some_and(|t| has_assoc(p, t, 0));
            let arg_projection = args.as_ref().is_some_and(|a| a.iter().any(|&t| has_assoc(p, t, 0)));
            if arg_projection && !self_projection && exact && !std_eqs && s.hdr_regions.is_none()
                && let Some(resolved) = &args
                && let Some(projections) = db.read_overlap_projections(p, &s.impl_trait_args, resolved, &gn, &body)
            {
                db.overlap_projections.insert(ii, projections);
            }
            if self_projection && !future_binding || arg_projection {
                exact = false;
            }
            // A symbolic Cow head can change representation when its borrowed type
            // is substituted. Do not reject a match using the unresolved head.
            let mut self_ty = self_ty;
            let mut args = args;
            let specialized_self = self_ty.is_some_and(|t| specializes_representation(p, t, 0));
            if specialized_self {
                self_ty = None;
                exact = false;
            }
            if args.as_ref().is_some_and(|a| a.iter().any(|&t| specializes_representation(p, t, 0))) {
                args = None;
                exact = false;
            }
            let alias = aliased_head(p, s, &gn, user, &own);
            // The layout proof checks static bounds separately. The sole
            // unconstrained self lifetime carries no relationship to prove.
            let head = if future_static.as_ref().is_some_and(|parameters|
                !parameters.is_empty() || s.hdr_regions.as_deref().is_some_and(|regions| !regions.lts.is_empty()))
            {
                None
            } else {
                s.impl_head.clone()
            };
            if let Some(regions) = &head {
                db.lt_traits.insert(tr.clone());
                db.has_trait_arg_regions |= !regions.trait_lts.is_empty() || regions.trait_args.iter().any(|arg| !arg.is_empty());
            }
            let loose = exact && std_eqs;
            let exact = exact && !std_eqs;
            let maybe_unsized = gn.iter().take(64).enumerate()
                .filter(|(_, g)| s.adt_unsized.iter().any(|u| u == *g))
                .fold(0u64, |bits, (i, _)| bits | 1 << i);
            // Layout proofs also require the where predicates on projected types.
            let direct_self_regions = head.is_some() && match (self_ty, s.impl_self_ty.as_ref()) {
                (Some(Ty::Struct(id)), Some(TySyn::Named(name) | TySyn::App(name, _))) => {
                    p.structs[p.base_of(id) as usize].name == *name && !p.aliases.contains_key(name)
                }
                _ => false,
            };
            let mut clause = Clause { n: gn.len(), self_ty, specialized_self, args, body, item: ii, exact, loose,
                where_ok: !future_binding && s.where_types.is_empty(), assocs, alias, head, direct_self_regions, maybe_unsized };
            if let Some(static_parameters) = future_static {
                // These clauses are used only to normalize the shape of Future::Output.
                // The normalization path proves the standard output equality it reads.
                if db.has_only_future_output_equalities(&clause) {
                    clause.exact = true;
                }
                if let Some(Ty::Struct(id)) = clause.self_ty
                    && clause.exact && clause.assocs.iter().any(|(member, _)| member == "Output")
                {
                    db.future_output_clauses.entry(p.base_of(id)).or_default().push(clause);
                    if !static_parameters.is_empty() {
                        db.future_static_bounds.insert(ii, static_parameters);
                    }
                }
            } else {
                db.clauses.entry(tr).or_default().push(clause);
            }
        }
        db.close_lt_traits();
        db
    }

    /// The layout solver can prove these standard equalities as ordinary goals.
    fn has_only_future_output_equalities(&self, clause: &Clause) -> bool {
        clause.loose && clause.body.iter().filter(|predicate| {
            predicate.raw.contains('=') && !self.user.contains(&predicate.tr)
        }).all(|predicate| predicate.tr == "Future" && predicate.eqs_read && predicate.hr.is_none()
            && predicate.args.as_deref() == Some(&[])
            && matches!(predicate.eqs.as_slice(), [(name, _)] if name == "Output"))
    }

    /// Read the projection's written owner before resolving the type can erase it.
    fn written_projection(arg: &TySyn) -> Option<(&TySyn, Option<&str>, &str, &[TySyn])> {
        use crate::ast_types::{NO_STD_ASSOC, TARGS_PREFIX, split_trait_assoc};
        let TySyn::Assoc(base, name) = arg else { return None };
        let (subject, owner, member, args) = if let Some(qualified) = name.strip_prefix(TARGS_PREFIX) {
            let (owner, member) = qualified.split_once('#')?;
            let TySyn::Tuple(parts) = &**base else { return None };
            let (subject, args) = parts.split_first()?;
            (subject, Some(owner), member, args)
        } else {
            let (member, owner) = split_trait_assoc(name);
            (&**base, owner, member, &[][..])
        };
        let member = member.strip_prefix(NO_STD_ASSOC).unwrap_or(member);
        Some((subject, owner, member, args))
    }

    fn read_overlap_projections(
        &self, p: &Program, written: &[TySyn], resolved: &[Ty], names: &[&str], body: &[Pred],
    ) -> Option<Vec<OverlapProjection>> {
        let mut projections = Vec::new();
        for (index, (&ty, syn)) in resolved.iter().zip(written).enumerate() {
            if !has_assoc(p, ty, 0) {
                continue;
            }
            let (subject, owner, member, args) = Self::written_projection(syn)?;
            if std::iter::once(subject).chain(args).any(crate::program::syn_has_assoc) {
                return None;
            }
            // For an unqualified GAT the syntactic base packs Self followed
            // by the member arguments. Only accept an unambiguous owner.
            if let Some((name, 0)) = crate::ast_types::gat_name(member) {
                let TySyn::Tuple(parts) = subject else { return None };
                let (base, params) = parts.split_first()?;
                let subject @ Ty::Param(_) = p.resolve_g(base, names).ok()? else { return None };
                let mut bounds = body.iter().filter(|pred| pred.ty == subject);
                let bound = bounds.next()?;
                if bounds.next().is_some() || owner.is_some_and(|tr| tr != bound.tr)
                    || !args.is_empty() || bound.args.as_deref() != Some(&[])
                    || !self.user.contains(&bound.tr) || !p.gat_declared_of(&bound.tr, name)
                {
                    return None;
                }
                let args = params.iter().map(|arg| p.resolve_g(arg, names).ok()).collect::<Option<Vec<_>>>()?;
                projections.push(OverlapProjection { index, subject, owner: bound.tr.clone(), member: member.to_string(), args });
                continue;
            }
            let subject = p.resolve_g(subject, names).ok()?;
            if !matches!(subject, Ty::Param(_)) {
                return None;
            }
            let (owner, args) = if let Some(owner) = owner {
                let args = args.iter().map(|arg| p.resolve_g(arg, names).ok()).collect::<Option<Vec<_>>>()?;
                (owner, args)
            } else {
                let mut bounds = body.iter().filter(|pred| pred.ty == subject);
                let bound = bounds.next()?;
                if bounds.next().is_some() {
                    return None;
                }
                (bound.raw.split('<').next()?.trim(), bound.args.clone()?)
            };
            let owner = owner.strip_prefix("crate::").unwrap_or(owner);
            if !self.user.contains(owner) || p.assoc_bounds_of(owner, member).is_none()
                || args.iter().any(|&arg| has_assoc(p, arg, 0))
            {
                return None;
            }
            projections.push(OverlapProjection { index, subject, owner: owner.to_string(), member: member.to_string(), args });
        }
        (!projections.is_empty()).then_some(projections)
    }

    /// Read a concrete obligation before resolving the impl argument can erase it.
    fn impl_projection(&self, p: &Program, item: usize, arg: &TySyn) -> Option<ImplProjection> {
        let (subject, owner, member, args) = Self::written_projection(arg)?;
        let owner = trait_name(owner?);
        if !self.user.contains(owner) || p.assoc_bounds_of(owner, member).is_none()
            || std::iter::once(subject).chain(args).any(crate::program::syn_has_assoc)
        {
            return None;
        }
        let subject = p.resolve_g(subject, &[]).ok()?;
        let mut args = args.iter().map(|arg| p.resolve_g(arg, &[]).ok()).collect::<Option<Vec<_>>>()?;
        p.fill_trait_type_defaults(owner, subject, &mut args).ok()?;
        if args.len() != p.trait_parameters(owner).len()
            || std::iter::once(subject).chain(args.iter().copied()).any(|t| !ground(p, t, 0) || fn_ref(p, t, 0) || has_dyn(p, t, 0))
        {
            return None;
        }
        Some(ImplProjection { item, subject, owner: owner.to_string(), args })
    }

    /// Forming `<T as Tr<A>>::Item` in an impl header requires `T: Tr<A>`.
    pub fn invalid_impl_projection(&self, p: &Program) -> Option<(usize, String)> {
        if p.has_mods || !p.item_crate.is_empty() {
            return None;
        }
        self.impl_projections.iter().find_map(|ImplProjection { item, subject, owner, args }| {
            let search = Search { expand_trait_defaults: true, ..Search::default() };
            let mut cx = Cx { db: self, p, search, steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
            if cx.solve(FUEL, *subject, owner, owner, Some(args)) != Ans::No {
                return None;
            }
            let bound = if args.is_empty() { owner.clone() } else {
                format!("{owner}<{}>", args.iter().map(|&t| display_ty(p, t)).collect::<Vec<_>>().join(", "))
            };
            Some((*item, not_held(&display_ty(p, *subject), &bound)))
        })
    }

    /// The where clauses of impls on what is not one of their parameters, read by the driver from their headers
    /// (`where T::Assoc: Foo`, `where (): Array<Element = &()>`): (impl `item`, its clauses, `all`: every one was read),
    /// added to its clause. All at once, in their order (an impl named twice takes both's clauses and the last's
    /// `all`): the clauses read once, and lt_traits closed once (a closure: the same as after each)
    pub fn add_wheres(&mut self, adds: Vec<(usize, Vec<Pred>, bool)>) {
        if adds.is_empty() {
            return;
        }
        let mut lt = false;
        let mut by_item: FxMap<usize, (Vec<Pred>, bool)> = FxMap::default();
        for (item, preds, all) in adds {
            lt |= !preds.is_empty();
            self.hr_where |= preds.iter().any(|w| w.hr.as_ref().is_some_and(|h| !h.1.is_empty()));
            let e = by_item.entry(item).or_insert_with(|| (vec![], all));
            e.0.extend(preds);
            e.1 = all;
        }
        for (trait_name, cs) in &mut self.clauses {
            for c in cs.iter_mut() {
                if let Some((preds, all)) = by_item.get(&c.item) {
                    if preds.iter().any(|predicate| matches!(predicate.ty, Ty::Assoc(_))) {
                        self.projected_subject_traits.insert(trait_name.clone());
                    }
                    c.body.extend(preds.iter().cloned());
                    c.where_ok = *all;
                }
            }
        }
        if lt {
            self.close_lt_traits();
        }
    }

    /// Complete a Future impl after reading its written where clauses.
    pub fn add_future_where(&mut self, base: u32, item: usize, predicates: &[Pred], all: bool) {
        let Some(clauses) = self.future_output_clauses.get_mut(&base) else { return };
        let Some(clause) = clauses.iter_mut().find(|clause| clause.item == item) else { return };
        clause.body.extend(predicates.iter().cloned().map(|mut predicate| {
            if predicate.hr.as_deref().is_some_and(|(regions, binders)| binders.is_empty()
                && regions.iter().all(|&region| region == crate::types::R_ELIDED_ADT))
            {
                predicate.hr = None;
            }
            predicate
        }));
        clause.where_ok = all;
    }

    /// lt_traits with every trait an impl of which has a where clause of such a trait (`impl<T> DeserializeOwned for T
    /// where T: for<'de> Deserialize<'de>`), or one with a lifetime (`T: Tr<'a>`), or one on a type under a binder of
    /// its own (Pred::hr), to a fixed point
    pub fn close_lt_traits(&mut self) {
        loop {
            let mut more = vec![];
            for (tr, cs) in &self.clauses {
                if self.lt_traits.contains(tr) {
                    continue;
                }
                if cs.iter().any(|c| c.body.iter().any(|w| self.lt_traits.contains(&w.tr) || (self.user.contains(&w.tr) && w.raw.contains('\'')) || w.hr.as_ref().is_some_and(|h| !h.1.is_empty()))) {
                    more.push(tr.clone());
                }
            }
            if more.is_empty() {
                break;
            }
            self.lt_traits.extend(more);
        }
    }

    /// static_traits with every trait an impl of which has a where clause of such a trait, to a fixed point
    pub fn close_static_traits(&mut self) {
        loop {
            let more: Vec<String> = self.clauses.iter().filter(|(tr, cs)| !self.static_traits.contains(*tr) && cs.iter().any(|c| c.body.iter().any(|w| self.static_traits.contains(&w.tr)))).map(|(tr, _)| tr.clone()).collect();
            if more.is_empty() {
                break;
            }
            self.static_traits.extend(more);
        }
    }

    /// The associated type `name` of the ground type t, by trait tr (None: any trait of the program's that defines
    /// it, when no other impl does): `normalize` of Normalize.lean
    pub fn normalize(&self, p: &Program, t: Ty, name: &str, tr: Option<&str>) -> Option<Ty> {
        self.normalize_with_args(p, t, name, tr, None)
    }

    pub(crate) fn normalize_with_args(&self, p: &Program, t: Ty, name: &str, tr: Option<&str>, args: Option<&[Ty]>) -> Option<Ty> {
        let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        cx.normalize(t, name, tr, args)
    }

    pub(crate) fn has_future_output_binding(&self, p: &Program, ty: Ty) -> bool {
        matches!(ty, Ty::Struct(id) if self.future_output_clauses.contains_key(&p.base_of(id)))
    }

    pub(crate) fn normalize_open_projection(&self, p: &Program, t: Ty, name: &str, tr: &str, args: Option<&[Ty]>) -> Option<Ty> {
        if !self.lt_traits.contains(tr) {
            return self.normalize_with_args(p, t, name, Some(tr), args);
        }
        self.normalize_layout_projection(p, t, name, tr, args).or_else(|| {
            // (of a type and arguments with no lifetimes at all, whose impls' region where clauses hold whatever the
            // regions are (`C: 'static` of a C with none): as the search that does not ask them, tonic's
            // `<Reconnect<MakeSendRequestService<C>, Uri> as Service<Request>>::Response`)
            let region_free = p.types_without_lifetimes(t, 0)
                && args.is_none_or(|args| args.iter().all(|&arg| p.types_without_lifetimes(arg, 0)));
            region_free.then(|| self.normalize_with_args(p, t, name, Some(tr), args)).flatten()
        })
    }

    pub(crate) fn normalize_layout_projection(&self, p: &Program, t: Ty, name: &str, tr: &str, args: Option<&[Ty]>) -> Option<Ty> {
        let layout = (tr == "Future" && name == "Output" && self.has_future_output_binding(p, t)).then(|| FutureLayoutSearch {
            fuel: Cell::new(FUTURE_LAYOUT_FUEL),
            outputs: RefCell::new(FxMap::default()),
            auto_fuel: Cell::new(FUTURE_LAYOUT_AUTO_FUEL),
            auto_cycles: Cell::new(0),
            auto_proofs: RefCell::new(FxSet::default()),
        });
        let search = Search { region_free: true, expand_trait_defaults: layout.is_some() || args.is_some_and(|a| !a.is_empty()), future_layout: layout.as_ref(), ..Search::default() };
        let cx = Cx { db: self, p, search, steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        cx.normalize(t, name, Some(tr), args)
    }

    /// Resolve an associated type binding for inference, including one declared by a supertrait.
    #[cold]
    pub fn infer_binding(&self, p: &Program, t: Ty, tr: &str, name: &str, args: &[Ty]) -> Option<Ty> {
        let search = Search { expand_trait_defaults: true, ..Search::default() };
        let cx = Cx { db: self, p, search, steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        cx.normalize_binding(t, name, tr, Some(args)).map(|(value, _)| value)
            .or_else(|| {
                let (source, arg, member, projection) = self.forwarded_reference(tr, args, name)?;
                let value = p.unique_assoc_of_targs(t, source, &[arg], member)?;
                match projection {
                    Some(next) => p.assoc_of(value, next),
                    None => Some(value),
                }
            })
    }

    /// An associated type provided through a unique reference predicate,
    /// directly or via another associated type on the predicate's result.
    #[cold]
    pub(crate) fn forwarded_reference(&self, tr: &str, args: &[Ty], name: &str) -> Option<(&str, Ty, &str, Option<&str>)> {
        let [clause] = self.clauses.get(tr)?.as_slice() else { return None };
        let Some(receiver @ Ty::Param(_)) = clause.self_ty else { return None };
        let [Ty::Param(target)] = clause.args.as_deref()? else { return None };
        let [arg] = args else { return None };
        let (_, result) = clause.assocs.iter().find(|(a, _)| a == name)? else { return None };
        if !clause.exact || !clause.where_ok || receiver == Ty::Param(*target) { return None; }
        let (slot, projection) = match result {
            Ty::Param(_) => (result, None),
            Ty::Assoc(a) if matches!(a.base, Ty::Param(_)) => (&a.base, Some(a.name.as_ref())),
            _ => return None,
        };
        let mut predicates = clause.body.iter().filter(|b| b.ty == receiver && b.eqs_read
            && b.eqs.iter().any(|(_, value)| value == slot));
        let (Some(pred), None) = (predicates.next(), predicates.next()) else { return None };
        let [Ty::Ref(m, Ty::Param(k))] = pred.args.as_deref()? else { return None };
        if k != target { return None; }
        let mut bindings = pred.eqs.iter().filter(|(_, value)| value == slot);
        let (Some((member, _)), None) = (bindings.next(), bindings.next()) else { return None };
        Some((&pred.tr, Ty::Ref(*m, crate::types::intern(*arg)), member, projection))
    }

    /// Resolve a binding of a concrete function pointer when no region information is needed.
    pub(crate) fn infer_closed_fn_binding(&self, p: &Program, t: Ty, tr: &str, name: &str, args: &[Ty]) -> Option<Ty> {
        let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        cx.closed_fn_binding(t, name, tr, args)
    }

    pub(crate) fn has_future_projection(&self, tr: &str) -> bool {
        let Some([clause]) = self.clauses.get(tr).map(Vec::as_slice) else { return false };
        clause.assocs.iter().any(|(member, _)| self.future_projection_pattern(tr, member).is_some())
    }

    fn future_projection_pattern(&self, tr: &str, member: &str) -> Option<ResultProjection<'_>> {
        self.result_projection_pattern(tr, member).filter(|pattern| pattern.source_trait == "Future")
    }

    /// A unique blanket impl selects a component of the Result in one associated type equality.
    pub(crate) fn result_projection_pattern(&self, tr: &str, member: &str) -> Option<ResultProjection<'_>> {
        let [clause] = self.clauses.get(tr)?.as_slice() else { return None };
        if !(clause.exact || clause.loose) || !clause.where_ok || clause.args.as_deref() != Some(&[]) {
            return None;
        }
        let Some(Ty::Param(receiver)) = clause.self_ty else { return None };
        let Ty::Param(component) = clause.assocs.iter().find(|(name, _)| name == member)?.1 else { return None };
        let [pred] = clause.body.as_slice() else { return None };
        if pred.ty != Ty::Param(receiver) || pred.hr.is_some()
            || !pred.eqs_read || pred.args.as_deref() != Some(&[]) || pred.raw.contains('\'')
        {
            return None;
        }
        let [(source_member, pattern @ Ty::Struct(_))] = pred.eqs.as_slice() else { return None };
        let future = pred.tr == "Future" && source_member == "Output" && !self.user.contains("Future");
        let item = source_member == "Item" && clause.exact && self.user.contains(&pred.tr);
        (future || item).then_some(ResultProjection {
            parameters: clause.n, receiver, pattern: *pattern, component,
            source_trait: &pred.tr, source_member,
        })
    }

    pub(crate) fn infer_result_projection(&self, p: &Program, subject: Ty, tr: &str, member: &str) -> Option<Ty> {
        let pattern = self.result_projection_pattern(tr, member)?;
        let search = Search { region_free: true, ..Search::default() };
        let cx = Cx { db: self, p, search, steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        cx.result_projection_value(subject, pattern)
    }

    fn nominal_impl_indexes(&self, p: &Program) -> &FxMap<String, NominalImpls> {
        self.nominal_impls.get_or_init(|| {
            self.clauses.iter().filter(|(_, clauses)| clauses.len() > INDEX_IMPLS_AFTER)
                .map(|(name, clauses)| {
                    let mut index = NominalImpls::default();
                    for (position, clause) in clauses.iter().enumerate() {
                        match clause.self_ty {
                            Some(Ty::Struct(sid)) if !p.is_placeholder(sid) => {
                                index.by_base.entry(p.base_of(sid)).or_default().push(position);
                            }
                            None | Some(Ty::Param(_) | Ty::Assoc(_) | Ty::Struct(_)) => index.open.push(position),
                            _ => {}
                        }
                    }
                    (name.clone(), index)
                })
                .collect()
        })
    }

    /// The nominal impl table only checks bounds on its parameters. Consult the
    /// complete clauses when a where predicate names a concrete projection.
    pub(crate) fn excludes_projected_nominal_impl(&self, p: &Program, ty: Ty, tr: &str) -> bool {
        if !self.projected_subject_traits.contains(tr) {
            return false;
        }
        let Ty::Struct(id) = ty else { return false };
        let base = p.base_of(id);
        if base == id || !ground(p, ty, 0) || p.names_placeholder(ty, 0) {
            return false;
        }
        if let Some(wheres) = self.std_impl_wheres.get(tr)
            && self.std_impl_where_fails(p, ty, wheres)
        {
            return true;
        }
        let Some(clauses) = self.clauses.get(tr) else { return false };
        let mut candidates = clauses.iter().filter(|clause| matches!(clause.self_ty, Some(Ty::Struct(owner)) if p.base_of(owner) == base));
        candidates.any(|clause| clause.exact && clause.where_ok && clause.args.as_deref() == Some(&[])
            && clause.body.iter().any(|predicate| matches!(predicate.ty, Ty::Assoc(_))))
            && self.holds_exact(p, ty, tr) == Ans::No
    }

    /// Whether every impl of the std trait whose self type matches ty has a binding where clause that fails of it
    /// (`S<u8>: Tr<Out = u8>` where `<S<u8> as Tr>::Out` is `S<u8>`, issue-25700). An impl without such clauses, or
    /// one whose clauses the solver cannot decide, keeps ty
    #[cold]
    fn std_impl_where_fails(&self, p: &Program, ty: Ty, wheres: &[Clause]) -> bool {
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        let mut matched = false;
        for clause in wheres {
            let Some(self_ty) = clause.self_ty else { return false };
            let mut sol = vec![None; clause.n];
            if !p.match_ty_exact(self_ty, ty, &mut sol) {
                continue;
            }
            if cx.body(FUEL, clause, &sol) != Ans::No {
                return false;
            }
            matched = true;
        }
        matched
    }

    /// The binding of a where clause of the program's impl of std's tr (Copy, Clone) that ty's instance fails, when
    /// every impl for ty's type fails one: (the projection, what it normalizes to, what the clause asks), rustc's
    /// "type mismatch resolving `<S<u8> as Tr>::Out == u8`" (E0271) of a `S<u8>: Copy` bound
    #[cold]
    pub fn std_impl_binding_mismatch(&self, p: &Program, ty: Ty, tr: &str) -> Option<(String, Ty, Ty)> {
        if self.std_impl_wheres.is_empty() || !self.excludes_projected_nominal_impl(p, ty, tr) {
            return None;
        }
        let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        self.std_impl_wheres.get(tr)?.iter().find_map(|clause| {
            let mut sol = vec![None; clause.n];
            if !p.match_ty_exact(clause.self_ty?, ty, &mut sol) {
                return None;
            }
            clause.body.iter().find_map(|pred| {
                let subject = cx.isubst(pred.ty, &sol, 0)?;
                pred.eqs.iter().find_map(|(name, formal)| {
                    let want = cx.isubst(*formal, &sol, 0)?;
                    let found = cx.normalize(subject, name, Some(&pred.tr), None)?;
                    (found != want).then(|| (format!("<{} as {}>::{name}", display_ty(p, subject), pred.tr), found, want))
                })
            })
        })
    }

    /// Record the binding where clauses of an impl of std's tr (Copy, Clone) for std_impl_where_fails: the impl's
    /// item, its parameters' count, its self type and the where clauses the driver read from its header
    pub fn add_std_impl_where(&mut self, tr: &str, item: usize, n: usize, self_ty: Ty, preds: Vec<Pred>) {
        let body: Vec<Pred> = preds.into_iter().filter(bound_struct_binding).collect();
        if body.is_empty() {
            return;
        }
        self.projected_subject_traits.insert(tr.to_string());
        let clause = Clause { n, self_ty: Some(self_ty), specialized_self: false, args: Some(vec![]), body, item, exact: true, loose: false,
            where_ok: true, assocs: vec![], alias: None, head: None, direct_self_regions: false, maybe_unsized: 0 };
        self.std_impl_wheres.entry(tr.to_string()).or_default().push(clause);
    }

    /// Whether an associated type can be unsized given its declared bounds.
    /// A supertrait we cannot inspect could still require Sized.
    pub fn assoc_may_be_unsized(&self, bounds: &[String]) -> bool {
        if bounds.iter().any(|bound| bound == "Sized") {
            return false;
        }
        let mut pending: Vec<_> = bounds.iter().map(String::as_str).collect();
        let mut seen = Vec::new();
        while let Some(bound) = pending.pop() {
            if bound.starts_with(['\'', '#']) {
                continue;
            }
            let tr = trait_name(bound);
            if seen.contains(&tr) {
                continue;
            }
            seen.push(tr);
            if self.user.contains(tr) {
                pending.extend(self.assoc_supers.get(tr).into_iter().flatten().map(String::as_str));
            } else if !matches!(tr, "Send" | "Sync" | "Unpin" | "Debug" | "Display" | "Error" | "Any"
                | "Iterator" | "IntoIterator" | "Deref" | "DerefMut" | "AsRef" | "AsMut" | "Borrow" | "BorrowMut"
                | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash")
            {
                return false;
            }
        }
        true
    }

    /// Whether a bound b that a trait puts on its associated type holds of the impl's definition t (`type Sibling:
    /// Bar2<Ok = Self::Ok>` with `type Sibling = Foo2`): `Self` in b is the impl's self type, and its associated types
    /// are normalized by the solver. Some((projection, it, asked)) when a binding is another type (E0271)
    pub fn assoc_bound(&self, p: &Program, t: Ty, b: &str, declaration: Substitution<'_>, implementation: Substitution<'_>) -> (Ans, Option<(String, Ty, Ty)>) {
        self.instantiated_bound(p, t, b, declaration, implementation, false)
    }

    /// The supertraits a program's trait writes, its header's and its `where Self:` clauses' (`trait Cast where
    /// Self: AsRef<Value>`), as written
    pub fn written_supers(&self, tr: &str) -> &[String] {
        self.assoc_supers.get(tr).map_or(&[], Vec::as_slice)
    }

    /// Direct supertraits whose written arguments can be checked by the solver.
    pub fn parameterized_supertraits<'a>(&'a self, p: &'a Program, child: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.assoc_supers.get(child).into_iter().flatten().filter_map(move |bound| {
            if bound.contains('\'') {
                return None;
            }
            let parent = trait_name(bound);
            let local = self.user.contains(parent);
            (parent != child
                && (bound.contains('<') && (local || parent == "Iterator")
                    || local && p.has_trait_type_defaults(parent)))
                .then_some((parent, bound.as_str()))
        })
    }

    /// The `Fn(..)` / `FnMut(..)` supertrait a program's trait writes, as written (`Fn(u8) -> u8` of `trait
    /// Callback: Fn(u8) -> u8 {}`), or one a supertrait it names without arguments writes (`trait Logged: Callback +
    /// Send {}`): what a call of its object or of a parameter it bounds calls. has_params: a trait with parameters
    /// of its own, whose Fn bound could name them (none is taken through one)
    pub fn callable_super(&self, tr: &str, has_params: impl Fn(&str) -> bool) -> Option<&str> {
        let mut todo = vec![tr];
        for _ in 0..16 {
            let tr = todo.pop()?;
            let Some(supers) = self.assoc_supers.get(tr) else { continue };
            if has_params(tr) {
                continue;
            }
            for s in supers.iter().map(|s| s.trim()) {
                if crate::ast_summary::parse_fn_bound(s).is_some_and(|(kind, _, _)| matches!(kind.as_str(), "Fn" | "FnMut")) {
                    return Some(s);
                }
                if !s.contains(['<', '(', '#']) {
                    todo.push(s);
                }
            }
        }
        None
    }

    /// Prove the written supertrait with exact argument types after substituting Self and the impl's arguments.
    pub fn supertrait_bound(&self, p: &Program, t: Ty, b: &str, declaration: Substitution<'_>, implementation: Substitution<'_>) -> (Ans, Option<(String, Ty, Ty)>) {
        self.instantiated_bound(p, t, b, declaration, implementation, true)
    }

    fn instantiated_bound(&self, p: &Program, t: Ty, b: &str, declaration: Substitution<'_>, implementation: Substitution<'_>, strict: bool) -> (Ans, Option<(String, Ty, Ty)>) {
        if b == "Sized" {
            if p.maybe_unsized(t) {
                return (Ans::No, None);
            }
            if !p.has_param(t) {
                return (Ans::Yes, None);
            }
        }
        let (names, args) = declaration;
        let predicate = if strict {
            pred_with_resolved_types(t, b, |ty| p.resolve_supertrait_arg(ty, names).ok())
        } else {
            pred_of(p, t, b, names)
        };
        let Some(pr) = predicate else { return (Ans::Overflow, None) };
        let search = Search {
            rigid_parameters: (!implementation.0.is_empty()).then_some(&implementation),
            expand_trait_defaults: strict,
            ..Search::default()
        };
        let cx = Cx { db: self, p, search, steps: 0, strict, rigid_env: true, norm_depth: 0 };
        let singleton = [args.first().copied()];
        let slots = (args.len() > 1).then(|| args.iter().copied().map(Some).collect::<Vec<_>>());
        let sol = slots.as_deref().unwrap_or(&singleton);
        let mut w = pr.clone();
        if let Some(a) = &pr.args {
            let mut v = vec![];
            for &x in a {
                match cx.isubst(x, sol, 0) {
                    Some(y) => v.push(y),
                    None => return (Ans::Overflow, None),
                }
            }
            if strict && self.user.contains(&w.tr) && p.fill_trait_type_defaults(&w.tr, t, &mut v).is_err()
            {
                return (Ans::Overflow, None);
            }
            w.args = Some(v);
        }
        let mut eqs = vec![];
        for (n, x) in &pr.eqs {
            match cx.isubst(*x, sol, 0) {
                Some(y) => eqs.push((n.clone(), y)),
                None => return (Ans::Overflow, None),
            }
        }
        w.eqs = eqs;
        let local = self.user.contains(&w.tr);
        // A rigid parameter with only a bare Deref bound has
        // an abstract Target. An associated type declaration that
        // requires a particular target needs a separate equality.
        let deref = !strict && !local && w.tr == "Deref";
        let iterator = strict && !local && w.tr == "Iterator";
        if (local || iterator || deref) && w.eqs_read {
            for (n, x) in &w.eqs {
                let actual = if local {
                    cx.normalize_binding(t, n, &w.tr, w.args.as_deref())
                } else if deref && n == "Target" && !p.mentions_assoc(*x)
                    && let Ty::Struct(sid) = t
                    && let Some(bounds) = &p.structs[sid as usize].placeholder
                    && bounds.iter().any(|b| b == "Deref")
                    && bounds.iter().all(|b| matches!(b.as_str(), "Copy" | "Clone" | "Sized" | "Send" | "Sync" | "Deref"))
                {
                    let projection = crate::types::AssocTy { base: t, name: n.clone() };
                    Some((Ty::Assoc(crate::types::intern_assoc(projection)), BindingOwner::Written("Deref")))
                } else if n == "Item" && p.implements(t, "Iterator") {
                    p.normalize(t, "Iterator", n).filter(|&ty| ground(p, ty, 0))
                        .map(|ty| (ty, BindingOwner::Written("Iterator")))
                } else {
                    None
                };
                if let Some((u, owner)) = actual {
                    if u != *x {
                        return (Ans::No, Some((owner.projection(p, t, n), u, *x)));
                    }
                }
            }
        }
        let mut cx = cx;
        (cx.solve_pred(FUEL, &w), None)
    }

    /// A bound's binding that the trait solver finds another type for: (`<t as Tr>::name`, what it is, what the
    /// bound asks), for E0271
    pub fn binding_mismatch(&self, p: &Program, t: Ty, b: &str, gn: &[&str], inst: &[Ty]) -> Option<(String, Ty, Ty)> {
        let pr = pred_of(p, t, b, gn)?;
        if pr.eqs.is_empty() {
            return None;
        }
        let args = pr.args.as_ref().map(|args| args.iter().map(|&arg| p.subst(arg, inst)).collect::<Vec<_>>());
        let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        for (n, x) in &pr.eqs {
            let x = p.subst(*x, inst);
            let value = cx.normalize_binding(t, n, &pr.tr, args.as_deref()).or_else(|| {
                if n == "Target" && pr.tr == "Deref" && !self.user.contains("Deref")
                    && !p.names_placeholder(x, 0) && !p.mentions_assoc(x)
                    && let Ty::Ref(_, target) | Ty::Box(target) = t
                {
                    return Some((*target, BindingOwner::Written(&pr.tr)));
                }
                None
            });
            if let Some((u, owner)) = value {
                if u != x && !p.has_param(x) {
                    // (the trait's arguments as written: `<Vec<T> as Tr<u8>>::A` of `Tr<u8, A = u16>`)
                    let proj = match (&owner, args.as_deref()) {
                        (BindingOwner::Written(tr), Some(a)) if !a.is_empty() => {
                            let a: Vec<String> = a.iter().map(|&ty| p.tn(ty)).collect();
                            format!("<{} as {tr}<{}>>::{n}", p.tn(t), a.join(", "))
                        }
                        _ => owner.projection(p, t, n),
                    };
                    return Some((proj, u, x));
                }
            }
        }
        None
    }

    /// Check an associated equality for a nominal type containing caller parameters.
    #[cold]
    pub fn caller_projection_mismatch(
        &self, p: &Program, t: Ty, bound: &str, names: &[&str], args: &[Ty],
    ) -> Option<(String, Ty, Ty)> {
        fn parameter(p: &Program, ty: Ty, depth: u32) -> Option<u32> {
            if depth > 32 {
                return None;
            }
            match ty {
                Ty::Struct(sid) if p.is_placeholder(sid) => Some(sid),
                Ty::Struct(sid) => p.structs[sid as usize].args.iter().find_map(|&arg| parameter(p, arg, depth + 1)),
                Ty::Ref(_, ty) | Ty::Ptr(_, ty) | Ty::Array(ty, _) | Ty::Slice(ty) | Ty::Box(ty) => parameter(p, *ty, depth + 1),
                _ => None,
            }
        }
        fn in_environment(p: &Program, ty: Ty, args: &[Ty], depth: u32) -> bool {
            if depth > 32 {
                return false;
            }
            match ty {
                Ty::Struct(sid) if p.is_placeholder(sid) => args.contains(&ty),
                Ty::Struct(sid) => p.structs[sid as usize].args.iter().all(|&arg| in_environment(p, arg, args, depth + 1)),
                Ty::Ref(_, ty) | Ty::Ptr(_, ty) | Ty::Slice(ty) | Ty::Box(ty) => in_environment(p, *ty, args, depth + 1),
                Ty::Array(ty, len) => len < CONST_LEN_BASE && in_environment(p, *ty, args, depth + 1),
                Ty::Param(_) | Ty::Assoc(_) | Ty::Dyn(_) | Ty::Fn(_) => false,
                _ => true,
            }
        }
        if !matches!(t, Ty::Struct(_)) || bound.contains('\'') || !self.user.contains(trait_name(bound)) {
            return None;
        }
        let goal = pred_of(p, t, bound, names)?;
        if !goal.eqs_read || goal.eqs.is_empty() {
            return None;
        }
        let (owner, _) = p.placeholder_owner(parameter(p, t, 0)?)?;
        let sig = p.sigs.get(owner as usize)?;
        if sig.self_ty.is_some() || sig.impl_of.is_some() || sig.trait_of.is_some()
            || p.fn_preds.contains_key(&owner) || p.closures.contains_key(&owner)
        {
            return None;
        }
        let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let parameters: Vec<_> = sig.generics.iter().enumerate().map(|(index, (name, bounds))| {
            Ty::Struct(p.placeholder(owner, index as u32, name, bounds))
        }).collect();
        if !in_environment(p, t, &parameters, 0) {
            return None;
        }
        let caller: Substitution<'_> = (&names, &parameters);
        let search = Search { rigid_parameters: Some(&caller), ..Search::default() };
        let cx = Cx { db: self, p, search, steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        let inst: Vec<_> = args.iter().copied().map(Some).collect();
        let goal_args = goal.args?.iter().map(|&ty| cx.isubst(ty, &inst, 0)).collect::<Option<Vec<_>>>()?;
        if goal_args.iter().any(|&arg| !in_environment(p, arg, &parameters, 0)) {
            return None;
        }
        for (name, wanted) in goal.eqs {
            let Some(want) = cx.isubst(wanted, &inst, 0) else { continue };
            if let Some((found, owner)) = cx.normalize_binding(t, &name, &goal.tr, Some(&goal_args))
                && found != want && in_environment(p, want, &parameters, 0) && in_environment(p, found, &parameters, 0)
            {
                return Some((owner.projection(p, t, &name), found, want));
            }
        }
        None
    }

    /// Compare the associated type equalities required by a call with the
    /// bounds available for its caller's type parameter.
    #[cold]
    pub fn placeholder_binding_mismatch(
        &self, p: &Program, t: Ty, bound: &str, names: &[&str], args: &[Ty],
    ) -> Option<(String, Ty, Ty)> {
        let Ty::Struct(sid) = t else { return None };
        let goal = pred_of(p, t, bound, names)?;
        if goal.eqs.is_empty() || !goal.eqs_read || bound.contains('\'') {
            return None;
        }
        let (owner, _) = p.placeholder_owner(sid)?;
        let parameters = &p.sigs[owner as usize].generics;
        let caller_names: Vec<_> = parameters.iter().map(|(name, _)| name.as_str()).collect();
        let caller_args: Vec<_> = parameters.iter().enumerate().map(|(i, (name, bounds))| {
            Ty::Struct(p.placeholder(owner, i as u32, name, bounds))
        }).collect();
        let same_trait = |pred: &Pred| {
            if pred.tr != goal.tr {
                return false;
            }
            match (&pred.args, &goal.args) {
                (Some(actual), Some(required)) if actual.len() == required.len() => {
                    actual.iter().zip(required).all(|(&a, &b)| p.subst(a, &caller_args) == p.subst(b, args))
                }
                _ => false,
            }
        };
        let bounds = p.structs[sid as usize].placeholder.as_ref()?;
        let given: Vec<_> = bounds.iter()
            .filter(|text| !text.contains('\''))
            .filter_map(|text| pred_of(p, t, text, &caller_names))
            .filter(same_trait).collect();
        let given_read = !given.is_empty() && given.iter().all(|pred| pred.eqs_read);
        let inherited = self.user.contains(&goal.tr) && (self.assoc_supers.contains_key(&goal.tr)
            || bounds.iter().any(|bound| self.assoc_supers.contains_key(trait_name(bound))));
        let inherited_args = goal.args.as_ref().filter(|_| inherited)
            .map(|args_of_goal| args_of_goal.iter().map(|&arg| p.subst(arg, args)).collect::<Vec<_>>());
        let projection = |name| format!("<{} as {}>::{name}", display_ty(p, t), goal.tr);
        for (name, wanted) in &goal.eqs {
            let want = p.subst(*wanted, args);
            if p.has_param(want) || p.names_placeholder(want, 0) {
                continue;
            }
            let mut values = given.iter().filter(|_| given_read).flat_map(|pred| pred.eqs.iter())
                .filter(|(member, _)| member == name).map(|(_, ty)| p.subst(*ty, &caller_args));
            if let Some(found) = values.next() {
                if found != want && !p.has_param(found) && !p.names_placeholder(found, 0) && values.all(|other| other == found) {
                    return Some((projection(name), found, want));
                }
                continue;
            }
            if let Some(args) = inherited_args.as_deref().filter(|_| ground(p, want, 0)) {
                let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
                if let Some((owner, owner_args)) = cx.binding_trait(t, name, &goal.tr, args)
                    && let Some(found) = cx.assumed_binding(t, name, (owner, &owner_args), bounds, (&caller_names, &caller_args))
                {
                    if found != want && !p.names_placeholder(found, 0) {
                        let projection = BindingOwner::Inherited(owner, owner_args).projection(p, t, name);
                        return Some((projection, found, want));
                    }
                    continue;
                }
            }
            if !given_read {
                continue;
            }
            let Some(assoc) = p.assoc_placeholder(sid, name).filter(|&id| p.assoc_placeholder_closed(id)) else {
                continue;
            };
            let Some((_, qualified, _)) = p.assoc_placeholder_of(assoc) else { continue };
            if pred_of(p, t, &qualified, &caller_names).is_some_and(|pred| same_trait(&pred)) && Ty::Struct(assoc) != want {
                return Some((projection(name), Ty::Struct(assoc), want));
            }
        }
        None
    }

    /// The callable bounds of a free function's parameter are a complete
    /// environment when every other bound is a known marker or std trait
    /// without callable supertraits.
    #[cold]
    pub fn placeholder_callable_lacks(&self, p: &Program, t: Ty, bound: &str, names: &[&str], args: &[Ty]) -> bool {
        let Ty::Struct(sid) = t else { return false };
        let Some(given) = &p.structs[sid as usize].placeholder else { return false };
        let Some((required_kind, required_params, required_ret)) = crate::ast_summary::parse_fn_bound(bound) else { return false };
        if bound.contains('\'') || ["Fn", "FnMut", "FnOnce"].iter().any(|name| self.user.contains(*name)) {
            return false;
        }
        let Some((owner, _)) = p.placeholder_owner(sid) else { return false };
        let caller = &p.sigs[owner as usize];
        if caller.impl_of.is_some() || caller.impl_trait.is_some() || caller.trait_of.is_some()
            || p.closures.contains_key(&owner) || p.fn_preds.contains_key(&owner)
        {
            return false;
        }
        let signature = |params: &[TySyn], ret: &TySyn, names: &[&str], args: &[Ty]| {
            params.iter().chain([ret]).map(|ty| {
                let ty = p.subst(p.resolve_g(ty, names).ok()?, args);
                (!p.has_param(ty) && !p.holds_placeholder(ty, 0) && !p.mentions_assoc(ty)).then_some(ty)
            }).collect::<Option<Vec<_>>>()
        };
        let Some(expected) = signature(&required_params, &required_ret, names, args) else { return false };
        let caller_names: Vec<_> = caller.generics.iter().map(|(name, _)| name.as_str()).collect();
        let mut saw_callable = false;
        for bound in given {
            if self.non_callable_bounds(std::slice::from_ref(bound)) {
                continue;
            }
            let bound = bound.trim();
            let Some((kind, params, ret)) = crate::ast_summary::parse_fn_bound(bound) else { return false };
            if bound.contains('\'') {
                return false;
            }
            saw_callable = true;
            let implies_kind = kind == required_kind || kind == "Fn" || required_kind == "FnOnce";
            let Some(actual) = signature(&params, &ret, &caller_names, &[]) else { return false };
            if implies_kind && actual == expected {
                return false;
            }
        }
        saw_callable
    }

    /// Known standard bounds with neither a callable nor a dereference supertrait.
    pub fn non_callable_bounds(&self, bounds: &[String]) -> bool {
        bounds.iter().all(|bound| {
            let bound = bound.trim();
            bound.starts_with('\'') || !self.user.contains(bound)
                && (matches!(bound, "Sized" | "?Sized" | "Send" | "Sync" | "Unpin") || STD_EXACT.contains(&bound))
        })
    }

    /// A type parameter's placeholder t surely lacks std's trait tr (one of STD_EXACT): its bounds are all traits zustc
    /// knows the supertraits of, and none of them gives tr (Copy gives Clone, Eq PartialEq, Ord Eq and PartialOrd,
    /// PartialOrd PartialEq; the program's traits their recorded supertraits). Its bounds are its whole environment,
    /// so this holds whatever the parameter is
    /// An associated type's placeholder of a trait of the program's: the trait's where clauses on it, `for<'a>
    /// Self::Gat<'a>: Debug`, are not read into its bounds (associated-types/imply-relevant-nested-item-bounds-for-gat.rs),
    /// so what they lack is not known (placeholder_lacks_own's rule). Not a closed one (assoc_placeholder_closed): one
    /// that no such where clause names (Program::assoc_where_unread), whose trait's where clauses on it are its bounds,
    /// with the owning fn's, and nothing else gives it a trait
    pub fn user_assoc_placeholder(&self, p: &Program, t: Ty) -> bool {
        matches!(t, Ty::Struct(sid) if p.assoc_placeholder_of(sid).is_some_and(|(_, b, _)| self.user.contains(trait_name(&b))) && !p.assoc_placeholder_closed(sid))
    }

    pub fn placeholder_lacks(&self, p: &Program, t: Ty, tr: &str) -> bool {
        STD_EXACT.contains(&tr) && self.placeholder_lacks_std(p, t, tr)
    }

    /// placeholder_lacks of one of std's operator traits, `Neg`, `Not`, `Index` and `Deref`: no trait placeholder_lacks
    /// knows has one among its supertraits, and a bound that is one is a std trait it does not judge
    pub fn placeholder_lacks_op(&self, p: &Program, t: Ty, tr: &str) -> bool {
        matches!(tr, "Neg" | "Not" | "Index" | "Deref") && self.placeholder_lacks_std(p, t, tr)
    }

    /// placeholder_lacks of a formatting trait too (`LowerHex` for `{:x}`, `Pointer` for `{:p}`): no std trait has one
    /// as a supertrait, and a bound that is one is a std trait it does not judge
    pub fn placeholder_lacks_fmt(&self, p: &Program, t: Ty, tr: &str) -> bool {
        const FMT: [&str; 7] = ["LowerHex", "UpperHex", "Binary", "Octal", "LowerExp", "UpperExp", "Pointer"];
        if FMT.contains(&tr) { self.placeholder_lacks_std(p, t, tr) } else { self.placeholder_lacks(p, t, tr) }
    }

    fn placeholder_lacks_std(&self, p: &Program, t: Ty, tr: &str) -> bool {
        let Ty::Struct(sid) = t else { return false };
        let Some(bs) = &p.structs[sid as usize].placeholder else { return false };
        let std_gives = |b: &str, tr: &str| {
            b == tr
                || (b == "Copy" && tr == "Clone")
                || (b == "Eq" && tr == "PartialEq")
                || (b == "PartialOrd" && tr == "PartialEq")
                || (b == "Ord" && matches!(tr, "Eq" | "PartialOrd" | "PartialEq"))
        };
        let mut todo: Vec<String> = bs.iter().map(|b| b.trim().to_string()).collect();
        let mut seen: Vec<String> = vec![];
        while let Some(b) = todo.pop() {
            if b.starts_with('\'') || b.starts_with('?') || seen.contains(&b) {
                continue;
            }
            seen.push(b.clone());
            if b.contains('<') || b.contains('(') || b.contains('=') {
                // (one of std's with arguments, or a binding or the sugar of Fn, `IntoIterator<Item = u8>`, `AsRef<str>`,
                // `Fn(u8) -> u8`, whose supertraits are those of the trait alone: none of STD_EXACT)
                let head = b.split(['<', '(']).next().unwrap_or("").trim();
                let head = head.path_tail().unwrap_or(head);
                if !b.starts_with("for") && NO_EXACT_SUPERS.contains(&head) && !self.user.contains(head) {
                    continue;
                }
                return false;
            }
            let n = b.path_tail().unwrap_or(&b).to_string();
            if n == tr {
                return false;
            }
            if STD_EXACT.contains(&n.as_str()) {
                if std_gives(&n, tr) {
                    return false;
                }
            } else if self.user.contains(&n) {
                // (its where-Self edges too: `trait Tr where Self: Eq` is `trait Tr: Eq`)
                for sup in p.trait_supers.get(&n).into_iter().flatten().chain(p.trait_marker_supers.get(&n).into_iter().flatten()).chain(self.assoc_supers.get(&n).into_iter().flatten()) {
                    if !sup.starts_with('#') {
                        todo.push(sup.trim().to_string());
                    }
                }
            } else if !matches!(n.as_str(), "Sized" | "Send" | "Sync" | "Unpin")
                // (std's traits whose supertraits give none of STD_EXACT: `T: ToString` has no Display)
                && !NO_EXACT_SUPERS.contains(&n.as_str())
            {
                // (a std trait zustc does not know the supertraits of)
                return false;
            }
        }
        !owner_has_env_preds(p, sid, tr)
    }

    /// A type parameter's placeholder t surely lacks the program's trait tr (written without arguments): no impl of
    /// tr is for a type parameter (`impl<T> Tr for T`), and none of t's bounds is tr nor has it among its supertraits
    /// (its where-Self edges too), all the way up. std's traits (and another crate's) cannot have a trait of the
    /// program's as a supertrait. Its bounds are its whole environment, so this holds whatever the parameter is
    #[cold]
    #[inline(never)]
    pub fn placeholder_lacks_own(&self, p: &Program, t: Ty, tr: &str) -> bool {
        let Ty::Struct(sid) = t else { return false };
        let Some(bs) = &p.structs[sid as usize].placeholder else { return false };
        if tr.contains(['<', '(', '=', '\'', ':', ' ']) || !self.user.contains(tr) {
            return false;
        }
        // (a projection of a trait whose arguments bound it, `<__impl0 as Tr<A : Wf>>::A` of `x: impl Tr<A: Wf>`:
        // its placeholder may not have that bound)
        if p.tn(t).replace("::", "").contains(':') {
            return false;
        }
        // (nor one of the program's trait: its where clauses on a generic associated type, `for<'a> Self::Gat<'a>:
        // OtherTrait`, are not read into its bounds (associated-type-bounds/nested-gat-projection.rs). std's (`<I as
        // Iterator>::Item`) has the fn's where clauses on it)
        if p.assoc_placeholder_of(sid).is_some_and(|(_, b, _)| self.user.contains(trait_name(&b))) {
            return false;
        }
        if self.clauses.get(tr).into_iter().flatten().any(|c| c.self_ty.is_none_or(|s| matches!(s, Ty::Param(_)) || p.names_placeholder(s, 0))) {
            return false;
        }
        let mut todo: Vec<&str> = bs.iter().map(|b| b.trim()).collect();
        let mut seen: Vec<&str> = vec![];
        while let Some(b) = todo.pop() {
            if b.starts_with(['\'', '?', '#']) {
                continue;
            }
            // (a bound under a binder, `for<'a> Tr<'a>`, or of a path: its trait's name)
            let b = b.strip_prefix("for<").and_then(|r| r.split_once('>')).map_or(b, |(_, r)| r.trim());
            let n = trait_name(b);
            let n = n.path_tail().unwrap_or(n);
            if n == tr {
                return false;
            }
            if seen.contains(&n) {
                continue;
            }
            seen.push(n);
            if self.user.contains(n) {
                todo.extend(self.assoc_supers.get(n).into_iter().flatten().map(|s| s.trim()));
                todo.extend(p.trait_supers.get(n).into_iter().flatten().map(|s| s.trim()));
            }
        }
        !owner_has_env_preds(p, sid, tr)
    }

    /// Whether a bound b of a type parameter gives it the auto trait tr: b itself, or a trait of the program's with
    /// tr among its supertraits, all the way up (Some(false): surely not; None: a trait zustc does not know)
    pub fn gives_auto(&self, p: &Program, b: &str, tr: &str) -> Option<bool> {
        let b = b.trim();
        let name = b.split('<').next().unwrap_or(b).split('(').next().unwrap_or(b).trim();
        let name = name.path_tail().unwrap_or(name);
        if name == tr {
            return Some(true);
        }
        if self.user.contains(name) {
            let mut seen: Vec<String> = vec![];
            let mut todo = vec![name.to_string()];
            // (a std trait zustc does not know the supertraits of, met on the way: the answer is open only if no other
            // path gives the auto trait)
            let mut unknown = false;
            while let Some(t) = todo.pop() {
                if seen.contains(&t) {
                    continue;
                }
                if self.auto_supers.get(&t).is_some_and(|v| v.iter().any(|x| x == tr)) {
                    return Some(true);
                }
                for sup in p.trait_supers.get(&t).into_iter().flatten() {
                    let n = sup.split('<').next().unwrap_or(sup).trim();
                    let n = n.path_tail().unwrap_or(n).to_string();
                    if self.user.contains(&n) {
                        todo.push(n);
                    } else if n == tr {
                        return Some(true);
                    } else if !gives_no_auto(&n) && !n.starts_with('#') {
                        unknown = true;
                    }
                }
                seen.push(t);
            }
            return if unknown { None } else { Some(false) };
        }
        if gives_no_auto(name) || b.starts_with(['\'', '&']) {
            return Some(false);
        }
        None
    }

    /// Whether `t: b` holds (b a bound as written: `Tr`, `Tr<u8>`, `a::Tr`); `generics`: the names of the type
    /// parameters b may name (none for a ground goal)
    pub fn holds(&self, p: &Program, t: Ty, b: &str) -> Ans {
        self.holds_in(p, t, b, &[], &[])
    }

    /// Tests an integer candidate against all the arguments written on a bound. Here i32 is
    /// a specific candidate, so it cannot stand for another integer as a defaulted literal can.
    pub fn holds_exact(&self, p: &Program, t: Ty, bound: &str) -> Ans {
        let Some(pr) = pred_of(p, t, bound, &[]) else { return Ans::Overflow };
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        cx.solve_pred(FUEL, &pr)
    }

    /// holds, for a bound of an item whose type parameters are `gn`, instantiated with `inst` (`U: Eq<T>` of
    /// `fn f<T, U: Eq<T>>`: T in the bound is the item's parameter, not a type of that name)
    /// holds, of a type whose placeholders are an impl's parameters with all their bounds (for the impl's supertrait
    /// obligations): a placeholder holds a trait only by its bounds (through their supertraits) or by an impl
    pub fn holds_rigid(&self, p: &Program, t: Ty, b: &str) -> Ans {
        let Some(pr) = pred_of(p, t, b, &[]) else { return Ans::Overflow };
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: false, rigid_env: true, norm_depth: 0 };
        cx.solve_pred(FUEL, &pr)
    }

    /// Whether an impl of the program's trait tr may be for t, by the outer shape of its self type: where none may,
    /// holds_rigid is by the bounds of a placeholder alone (a trait of std's: always)
    pub fn may_hold_rigid(&self, p: &Program, t: Ty, tr: &str) -> bool {
        if !matches!(t, Ty::Struct(_) | Ty::Ref(..)) || !p.user_traits.contains(tr) { return true; }
        self.clauses.get(tr).into_iter().flatten().any(|clause| match (clause.self_ty, t) {
            (Some(Ty::Struct(a)), Ty::Struct(b)) => p.base_of(a) == p.base_of(b),
            (Some(Ty::Ref(a, _)), Ty::Ref(b, _)) => a == b,
            (Some(Ty::Ref(..)), Ty::Struct(_)) | (Some(Ty::Struct(_)), Ty::Ref(..)) => false,
            (Some(own), Ty::Struct(_) | Ty::Ref(..)) => !(own.is_int() || own.is_float() || matches!(own, Ty::Bool | Ty::Char | Ty::Str)),
            _ => true,
        })
    }

    /// Whether the complete bounds of this placeholder rule out the requested trait.
    pub fn excludes_rigid(&self, p: &Program, t: Ty, bound: &str) -> bool {
        let Some(predicate) = pred_of(p, t, bound, &[]) else { return false };
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        cx.solve_pred(FUEL, &predicate) == Ans::No
    }

    /// Check an auto supertrait with the predicates declared by its impl header.
    pub fn holds_auto_with(&self, p: &Program, t: Ty, name: &str, predicates: &[(Ty, Vec<String>)]) -> Ans {
        let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: false, rigid_env: true, norm_depth: 0 };
        cx.auto_goal(t, name, predicates)
    }

    /// A closure bound whose parameters' lifetimes the bound binds (`F: FnOnce(&mut UIView<T>)`, which is `for<'r, 's>
    /// FnOnce(&'r mut UIView<'s, T>)`; `own`: the callee's lifetimes, which it does not bind) of a type parameter's
    /// placeholder whose bounds give a closure trait of that signature only for some lifetime (`F: FnOnce(&mut
    /// UIView<'a, T>)`, 'a the caller's): Some(the bound as rustc shows it), rustc's E0277 (implied-bounds/issue-
    /// 100690.rs). `names`/`args`: the callee's type parameters and what the call gives them. None where a bound the
    /// check cannot read may give it (a trait of the program's, a closure trait of another signature)
    pub fn hr_callable_env_lacks(&self, p: &Program, callee: u32, t: Ty, tr: &str, own: &[String], names: &[&str], args: &[Ty]) -> Option<String> {
        let Ty::Struct(sid) = t else { return None };
        let d = &p.structs[sid as usize];
        let bs = d.placeholder.as_ref()?;
        if d.name.starts_with('<') || ["Fn", "FnMut", "FnOnce"].iter().any(|n| self.user.contains(*n)) {
            return None;
        }
        // (not the fn's own instance, whose bounds are the goals; nor a closure's, whose bounds are the fn's it is in,
        // whose lifetimes it does not list as its own)
        let (owner, _) = p.placeholder_owner(sid)?;
        if owner == callee || p.names.get(callee as usize).is_none_or(|n| n.contains("::{closure#")) {
            return None;
        }
        // (the callee's type parameters by what the call gives them: the caller's parameters' placeholders by name)
        let arg_text = |k: usize| -> Option<String> {
            match args.get(k)? {
                // Use the caller's parameter name in the reconstructed
                // bound. A diagnostic name such as `T#` cannot be parsed
                // inside `FnOnce(&mut View<T>)`.
                Ty::Struct(a) if p.structs[*a as usize].placeholder.is_some() => {
                    let (parent, slot) = p.placeholder_owner(*a)?;
                    if parent != owner { return None; }
                    Some(p.sigs.get(parent as usize)?.generics.get(slot as usize)?.0.clone())
                }
                &a if !p.has_param(a) && !p.holds_placeholder(a, 0) => Some(p.tn(a)),
                _ => None,
            }
        };
        let mut want = String::new();
        let mut word = String::new();
        let flush = |word: &mut String, out: &mut String| -> Option<()> {
            match names.iter().position(|n| *n == word.as_str()) {
                Some(k) => out.push_str(&arg_text(k)?),
                None => out.push_str(word),
            }
            word.clear();
            Some(())
        };
        let mut in_lt = false;
        for c in tr.chars() {
            if c.is_alphanumeric() || c == '_' {
                word.push(c);
                continue;
            }
            if in_lt || word.is_empty() {
                want.push_str(&word);
                word.clear();
            } else {
                flush(&mut word, &mut want)?;
            }
            in_lt = c == '\'';
            want.push(c);
        }
        if !in_lt && !word.is_empty() {
            flush(&mut word, &mut want)?;
        } else {
            want.push_str(&word);
        }
        let (kind, shape, goal) = callable_lts(p, &want, own)?;
        if goal.iter().all(Option::is_none) {
            return None;
        }
        let scope: Vec<String> = p.sigs.get(owner as usize)?.regions.as_deref().map(|r| r.lts.clone()).unwrap_or_default();
        let mut saw = false;
        for b in bs {
            let b = b.trim();
            if b.starts_with('\'') || b.starts_with('?') || matches!(b, "Send" | "Sync" | "Sized" | "Unpin" | "Copy" | "Clone") {
                continue;
            }
            let Some((k, sh, given)) = callable_lts(p, b, &scope) else {
                // (a trait of the program's may have a closure trait as a supertrait; std's others do not)
                if self.user.contains(trait_name(b)) || b.contains("Fn") {
                    return None;
                }
                continue;
            };
            let implies_kind = k == kind || k == "Fn" || kind == "FnOnce";
            if !implies_kind || sh != shape || given.len() != goal.len() {
                return None;
            }
            saw = true;
            // (general enough: each of the goal's binder's lifetimes at one of the bound's, which stands for that one
            // alone (a bound's `for<'x> Fn(&'x u8, &'x u8)` is not `Fn(&u8, &u8)`'s))
            let mut map: Vec<(u32, Option<u32>)> = vec![];
            let ok = goal.iter().zip(&given).all(|(g, h)| match (g, h) {
                (_, None) => g.is_none(),
                (g, Some(h)) => match map.iter().find(|m| m.0 == *h) {
                    Some(m) => m.1 == *g && g.is_some(),
                    None => {
                        map.push((*h, *g));
                        true
                    }
                },
            });
            if ok {
                return None;
            }
        }
        // (as rustc shows it: `FnOnce(&mut V<T>)`)
        saw.then(|| bound_text(tr).replace(" (", "(").replace("( ", "(").replace(" )", ")").replace("& ", "&").replace("' ", "'"))
    }

    /// A goal of a trait of the program's whose binder binds lifetime arguments (`for<'tcx> F: Foo<'tcx>`; `own`: the
    /// callee's lifetimes, which it does not bind) of a type parameter's placeholder, against its bounds and their
    /// supertraits all the way up: Some(the goal as rustc shows it) where a bound has the trait but none is general
    /// enough for it (`F: Foo<'x>`, `B: Qux` of `trait Qux: Bar<'static>`). rustc's E0277: a where clause whose
    /// lifetime is not the binder's does not hold of every one. None where an impl of the trait may be for a type
    /// parameter (`impl<'a, T> Foo<'a> for T`), or where a bound or supertrait the check cannot read may give it
    pub fn hr_env_lacks(&self, p: &Program, t: Ty, tr: &str, own: &[String]) -> Option<String> {
        let Ty::Struct(sid) = t else { return None };
        let d = &p.structs[sid as usize];
        let bs = d.placeholder.as_ref()?;
        if d.name.starts_with('<') {
            return None;
        }
        let (gname, gargs) = lt_args_of(tr)?;
        if !self.user.contains(gname) {
            return None;
        }
        // (the goal's lifetimes: a binder's (numbered) or not)
        let mut binder: Vec<&str> = vec![];
        let goal: Vec<Option<usize>> = gargs
            .iter()
            .map(|&l| {
                if l == "'static" || l == "'_" || own.iter().any(|x| x == l) {
                    None
                } else {
                    Some(binder.iter().position(|x| *x == l).unwrap_or_else(|| {
                        binder.push(l);
                        binder.len() - 1
                    }))
                }
            })
            .collect();
        if binder.is_empty() {
            return None;
        }
        if self.clauses.get(gname).is_some_and(|cs| cs.iter().any(|c| c.self_ty.is_none_or(|s| matches!(s, Ty::Param(_))))) {
            return None;
        }
        // (the lifetimes of the fn the placeholder is of: its bounds' others are their binders')
        let (id, _) = p.placeholder_owner(sid)?;
        let scope: Vec<String> = p.sigs.get(id as usize)?.regions.as_deref().map(|r| r.lts.clone()).unwrap_or_default();
        let mut next = 0u32;
        // (a bound: the trait and its lifetime arguments, None for one that is not a binder's, else the binder's
        // lifetime, numbered)
        let mut todo: Vec<(String, Vec<Option<u32>>)> = vec![];
        let fresh = |next: &mut u32, seen: &mut Vec<(String, u32)>, l: &str| -> u32 {
            if let Some(x) = seen.iter().find(|x| x.0 == l) {
                return x.1;
            }
            *next += 1;
            seen.push((l.to_string(), *next));
            *next
        };
        for b in bs {
            let b = b.trim();
            if b.starts_with('\'') || b.starts_with('?') {
                continue;
            }
            let Some((n, ls)) = lt_args_of(b) else {
                // (a bound of std's (`Iterator<Item = u8>`): no trait of the program's is its supertrait)
                if self.user.contains(trait_name(b)) {
                    return None;
                }
                continue;
            };
            let mut seen = vec![];
            let ks = ls.iter().map(|&l| (l != "'static" && !scope.iter().any(|x| x == l)).then(|| fresh(&mut next, &mut seen, l))).collect();
            todo.push((n.to_string(), ks));
        }
        let mut done: Vec<(String, Vec<Option<u32>>)> = vec![];
        let mut found = false;
        while let Some((n, ks)) = todo.pop() {
            if done.contains(&(n.clone(), ks.clone())) {
                continue;
            }
            if done.len() > 64 {
                return None;
            }
            done.push((n.clone(), ks.clone()));
            if n == gname {
                if ks.len() != goal.len() {
                    return None;
                }
                found = true;
                // (general enough: where the goal's lifetime is the binder's, the bound's is its own binder's, and
                // one of those stands for one of the goal's only)
                let mut map: Vec<(u32, Option<usize>)> = vec![];
                let ok = ks.iter().zip(&goal).all(|(&e, &g)| match e {
                    None => g.is_none(),
                    Some(y) => match map.iter().find(|m| m.0 == y) {
                        Some(m) => m.1 == g,
                        None => {
                            map.push((y, g));
                            true
                        }
                    },
                });
                if ok {
                    return None;
                }
                continue;
            }
            if !self.user.contains(&n) {
                continue;
            }
            match p.trait_lt_supers.get(&n) {
                Some((params, sups)) => {
                    for s in sups {
                        let Some((sn, sls)) = lt_args_of(s) else {
                            if self.user.contains(trait_name(s)) {
                                return None;
                            }
                            continue;
                        };
                        let mut seen = vec![];
                        let mut sks = vec![];
                        for &l in &sls {
                            sks.push(match params.iter().position(|x| x == l) {
                                Some(i) => *ks.get(i)?,
                                None if l == "'static" => None,
                                None => Some(fresh(&mut next, &mut seen, l)),
                            });
                        }
                        todo.push((sn.to_string(), sks));
                    }
                }
                None => {
                    for s in p.trait_supers.get(&n).into_iter().flatten() {
                        if !s.starts_with('#') {
                            todo.push((trait_name(s).to_string(), vec![]));
                        }
                    }
                }
            }
        }
        found.then(|| format!("for<{}> {}: {}", binder.join(", "), display_ty(p, t), display_name(&bound_text(tr))))
    }

    /// hr_env_lacks of a goal whose type is a reference to a type parameter's placeholder (`&mut T: for<'a> Foo<&'a
    /// isize>`): the one impl of the program's whose head is for it (`impl<'a, X, F> Foo<X> for &'a mut F where F: Foo<X>
    /// + Bar<X>`), its where clauses on the placeholder with the goal's arguments for the impl's (`T: for<'a> Bar<&'a
    /// isize>`), each as hr_env_lacks asks it of the placeholder's bounds
    pub fn hr_env_lacks_via_impl(&self, p: &Program, t: Ty, tr: &str, own: &[String]) -> Option<String> {
        let Ty::Ref(_, inner) = t else { return None };
        let Ty::Struct(sid) = *inner else { return None };
        p.structs[sid as usize].placeholder.as_ref()?;
        let tr = tr.trim();
        let (head, rest) = tr.split_once('<')?;
        let gname = head.trim().path_tail().unwrap_or(head).trim();
        if !self.user.contains(gname) || tr.contains('(') || tr.contains('=') {
            return None;
        }
        // (the goal's arguments as written, split at the top level)
        let inside = rest.trim_end().strip_suffix('>')?;
        let mut gargs: Vec<String> = vec![];
        let (mut depth, mut start) = (0i32, 0usize);
        for (i, c) in inside.char_indices() {
            match c {
                '<' | '(' | '[' => depth += 1,
                '>' | ')' | ']' => depth -= 1,
                ',' if depth == 0 => {
                    gargs.push(inside[start..i].trim().to_string());
                    start = i + 1;
                }
                _ => {}
            }
        }
        gargs.push(inside[start..].trim().to_string());
        let cs = self.clauses.get(gname)?;
        let mut found: Option<(&Clause, Vec<Option<Ty>>)> = None;
        for c in cs {
            let Some(st) = c.self_ty else { return None };
            let mut sol: Vec<Option<Ty>> = vec![None; c.n];
            if !mtch(p, st, t, &mut sol, false, 0) {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some((c, sol));
        }
        let (c, sol) = found?;
        let ha = c.args.as_ref()?;
        if ha.len() != gargs.len() {
            return None;
        }
        // (the impl's parameters that are the trait's arguments: the goal's texts)
        let text_of = |x: Ty| -> Option<&str> { ha.iter().position(|&h| h == x).map(|j| gargs[j].as_str()) };
        for w in &c.body {
            let Ty::Param(m) = w.ty else { continue };
            if sol.get(m as usize).copied().flatten() != Some(*inner) || !self.user.contains(&w.tr) {
                continue;
            }
            let Some(wa) = w.args.as_ref() else { continue };
            let Some(texts) = wa.iter().map(|&a| text_of(a)).collect::<Option<Vec<&str>>>() else { continue };
            if !texts.iter().any(|x| x.contains('\'')) {
                continue;
            }
            let goal = format!("{}<{}>", w.tr, texts.join(", "));
            if let Some(g) = self.hr_env_lacks(p, *inner, &goal, own) {
                return Some(g);
            }
        }
        None
    }

    /// The impl a ground goal `t: tr<args..>` selects, by types alone: its clause and what its parameters are. None
    /// unless exactly one impl's head matches and its where clauses hold, and zustc read all of that impl (a goal
    /// may hold by another impl, or by one whose parts were left out)
    pub fn select(&self, p: &Program, t: Ty, tr: &str, args: Option<&[Ty]>) -> Option<(&Clause, Vec<Option<Ty>>)> {
        self.select_in(p, t, tr, args, false)
    }

    /// The impl a ground goal `t: tr<args..>` selects by its head alone: exactly one impl's self type and trait
    /// arguments match, whose where clauses the caller has proved another way (a closure returning a nonsuspending
    /// async block, whose `Fut: Send` the solver alone leaves undecided: infer_bound_args_for_nonsuspending_callable)
    pub fn select_by_head(&self, p: &Program, t: Ty, tr: &str, args: &[Ty]) -> Option<(&Clause, Vec<Option<Ty>>)> {
        if !ground(p, t, 0) || args.iter().any(|&x| !ground(p, x, 0)) {
            return None;
        }
        let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: false, rigid_env: false, norm_depth: 0 };
        let mut found = None;
        for c in self.clauses.get(tr)? {
            let mut sol: Vec<Option<Ty>> = vec![None; c.n];
            let (Some(st), Some(ha)) = (c.self_ty, c.args.as_ref()) else { return None };
            if !mtch(p, st, t, &mut sol, false, 0) || ha.len() != args.len()
                || !ha.iter().zip(args).all(|(&h, &g)| mtch(p, h, g, &mut sol, false, 0))
            {
                continue;
            }
            if c.unsized_for_sized(p, &sol) {
                continue;
            }
            // (or one not exact only by a std bound's bindings, `Fut: Future<Output = Res>`, which the proof read)
            if found.is_some() || !(c.exact || c.loose) || !c.where_ok {
                return None;
            }
            cx.infer_projection_parameters(c, &mut sol);
            found = Some((c, sol));
        }
        found
    }

    /// Select an impl under a type parameter's written bounds.
    pub fn select_rigid(&self, p: &Program, t: Ty, tr: &str, args: &[Ty]) -> Option<(&Clause, Vec<Option<Ty>>)> {
        self.select_in(p, t, tr, Some(args), true)
    }

    fn select_in(&self, p: &Program, t: Ty, tr: &str, args: Option<&[Ty]>, rigid: bool) -> Option<(&Clause, Vec<Option<Ty>>)> {
        if !ground(p, t, 0) || args.is_some_and(|a| a.iter().any(|&x| !ground(p, x, 0))) {
            return None;
        }
        let cs = self.clauses.get(tr)?;
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: rigid, rigid_env: rigid, norm_depth: 0 };
        let mut found = None;
        for c in cs {
            let mut sol: Vec<Option<Ty>> = vec![None; c.n];
            let Some(st) = c.self_ty else { return None };
            if !mtch(p, st, t, &mut sol, false, 0) {
                continue;
            }
            match (&c.args, args) {
                (Some(ha), Some(ga)) if ha.len() == ga.len() => {
                    if !ha.iter().zip(ga).all(|(&h, &g)| mtch(p, h, g, &mut sol, false, 0)) {
                        continue;
                    }
                }
                (Some(ha), None) if ha.is_empty() => {}
                _ => return None,
            }
            cx.infer_projection_parameters(c, &mut sol);
            if c.unsized_for_sized(p, &sol) {
                continue;
            }
            if cx.body(FUEL, c, &sol) != Ans::Yes {
                continue;
            }
            if found.is_some() || !c.exact || !c.where_ok {
                return None;
            }
            found = Some((c, sol));
        }
        found
    }

    /// A written TryFrom impl, used by the standard TryInto blanket impl.
    pub(crate) fn select_standard_try_from(&self, p: &Program, source: Ty, target: Ty) -> Option<(&Clause, Vec<Option<Ty>>)> {
        thread_local! {
            static CONVERSIONS: std::cell::RefCell<Vec<(Ty, Ty)>> = const { std::cell::RefCell::new(vec![]) };
        }
        // A nested std goal may return through Program::implements. Keep its
        // conversion proof within the same depth and cycle limits.
        CONVERSIONS.with(|stack| {
            let mut stack = stack.borrow_mut();
            if stack.len() >= FUEL as usize || stack.contains(&(source, target)) {
                return None;
            }
            stack.push((source, target));
            Some(())
        })?;
        struct Leave;
        impl Drop for Leave {
            fn drop(&mut self) { CONVERSIONS.with(|stack| stack.borrow_mut().pop()); }
        }
        let _leave = Leave;
        self.select_rigid(p, target, "TryFrom", &[source])
    }

    /// The impl a goal `t: tr<..>` selects by its self type alone, where the goal's trait arguments are not known
    /// (a callee's type parameter that only the bound names, `U` of `T: Subtrait<U>`): exactly one impl's self type
    /// matches t and its where clauses hold. Its clause and what its parameters are (those only its trait's
    /// arguments name are None)
    pub fn select_by_self(&self, p: &Program, t: Ty, tr: &str) -> Option<(&Clause, Vec<Option<Ty>>)> {
        if !ground(p, t, 0) {
            return None;
        }
        let cs = self.clauses.get(tr)?;
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: false, rigid_env: false, norm_depth: 0 };
        let mut found = None;
        for c in cs {
            let mut sol: Vec<Option<Ty>> = vec![None; c.n];
            let Some(st) = c.self_ty else { return None };
            if !mtch(p, st, t, &mut sol, false, 0) {
                continue;
            }
            if found.is_some() || !c.exact || !c.where_ok || c.args.is_none() {
                return None;
            }
            cx.infer_projection_parameters(c, &mut sol);
            if cx.body(FUEL, c, &sol) != Ans::Yes {
                return None;
            }
            found = Some((c, sol));
        }
        found
    }

    /// An impl can supply an associated type after its where-clause
    /// bindings determine type parameters that were absent from the head.
    pub(crate) fn open_assoc_bounds_hold(&self, p: &Program, a: &crate::program::AssocDef, sol: &[Option<Ty>]) -> bool {
        let Some(clauses) = self.clauses.get(&a.trait_name) else { return false };
        let mut matching = clauses.iter().filter(|clause| {
            clause.n == sol.len() && clause.self_ty == Some(a.self_ty) && clause.args == a.trait_args
                && clause.assocs.iter().any(|(name, value)| *name == a.name && *value == a.value)
        });
        let Some(clause) = matching.next() else { return false };
        if matching.next().is_some() || !clause.where_ok {
            return false;
        }
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: false, rigid_env: false, norm_depth: 0 };
        let mut sol = sol.to_vec();
        for pred in &clause.body {
            if !pred.eqs_read || (pred.args.is_none() && self.user.contains(&pred.tr)) {
                return false;
            }
            if pred.eqs.is_empty() {
                continue;
            }
            let Some(subject) = cx.isubst(pred.ty, &sol, 0) else { return false };
            for (name, formal) in &pred.eqs {
                let actual = if self.user.contains(&pred.tr) {
                    cx.normalize(subject, name, Some(&pred.tr), None)
                } else if pred.tr == "Iterator" && name == "Item" && p.implements(subject, "Iterator") {
                    p.assocs.iter().filter(|assoc| assoc.name == "Item" && assoc.trait_name == "Iterator")
                        .find_map(|assoc| {
                            let mut item_sol = vec![None; assoc.ngen];
                            if !p.match_ty_exact(assoc.self_ty, subject, &mut item_sol) {
                                return None;
                            }
                            cx.isubst(assoc.value, &item_sol, 0)
                        })
                } else {
                    None
                };
                let Some(actual) = actual else { return false };
                if let Ty::Param(i) = *formal && let Some(binding @ None) = sol.get_mut(i as usize) {
                    *binding = Some(actual);
                } else if cx.isubst(*formal, &sol, 0) != Some(actual) {
                    return false;
                }
            }
        }
        sol.iter().all(Option::is_some) && cx.body(FUEL, clause, &sol) == Ans::Yes
    }

    /// Check the impl used by an early layout query after the trait database is available.
    pub(crate) fn callable_impl_holds(
        &self, p: &Program, definition: &crate::program::AssocDef, args: &[Ty], static_return: Option<Ty>,
    ) -> bool {
        let Some(clauses) = self.clauses.get(&definition.trait_name) else { return false };
        let mut matching = clauses.iter().filter(|clause| {
            clause.n == args.len() && clause.self_ty == Some(definition.self_ty)
                && clause.args == definition.trait_args
                && clause.assocs.iter().any(|(name, ty)| *name == definition.name && *ty == definition.value)
        });
        let (Some(clause), None) = (matching.next(), matching.next()) else { return false };
        if !clause.exact || !clause.where_ok {
            return false;
        }
        // The projection already matched one Fn bound against the real signature.
        // Discharge only that predicate here; any additional bounds still need a proof.
        let mut remaining = clause.clone();
        let Some(index) = remaining.body.iter().position(|pred| {
            pred.ty == definition.self_ty && !self.user.contains(&pred.tr)
                && crate::ast_summary::parse_fn_bound(&pred.raw).is_some()
        }) else { return false };
        remaining.body.remove(index);
        let Ty::Param(callback_parameter) = definition.self_ty else { return false };
        if remaining.body.iter().any(|pred| {
            let mentions = |&ty| p.names_param(ty, callback_parameter);
            pred.args.iter().flatten().any(mentions) || pred.eqs.iter().any(|(_, ty)| mentions(ty))
                || mentions(&pred.ty) && !(pred.ty == definition.self_ty
                    && matches!(pred.raw.as_str(), "Copy" | "Clone" | "Sized"))
        }) {
            return false;
        }
        let Some(bounds) = p.callable_impl_bounds.get(&clause.item) else { return false };
        let names: Vec<_> = bounds.generics.iter().map(|(name, _)| name.as_str()).collect();
        let substitutions: Vec<_> = args.iter().copied().map(Some).collect();
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        for pred in &mut remaining.body {
            if let Ty::Assoc(assoc) = pred.ty {
                let (member, owner) = crate::ast_types::split_trait_assoc(&assoc.name);
                if member == "Output" && owner == Some("Future") && !self.user.contains("Future") {
                    let Some(output) = cx.isubst(assoc.base, &substitutions, 0).and_then(|ty| p.builtin_async_output(ty)) else { return false };
                    pred.ty = output;
                }
            }
        }
        remaining.body.retain(|pred| !cx.isubst(pred.ty, &substitutions, 0).is_some_and(|ty| {
            self.callable_builtin_bound(p, ty, &pred.raw, static_return)
        }));
        if cx.body(FUEL, &remaining, &substitutions) != Ans::Yes {
            return false;
        }
        let prove = |ty, bound: &str| self.callable_bound_holds(p, ty, bound, &names, args, static_return);
        for ((_, bounds), &ty) in bounds.generics.iter().zip(args) {
            if bounds.iter().any(|bound| bound.starts_with('\'') && !prove(ty, bound)) {
                return false;
            }
        }
        for (subject, owner, requirements) in &bounds.projections {
            let Ok(subject) = p.resolve_g(subject, &names) else { return false };
            let ty = match subject {
                Ty::Assoc(assoc) if owner == "Future" && !self.user.contains("Future")
                    && crate::ast_types::split_trait_assoc(&assoc.name).0 == "Output" => {
                    p.builtin_async_output(p.subst(assoc.base, args))
                }
                _ => cx.isubst(subject, &substitutions, 0),
            };
            if ty.is_none_or(|ty| requirements.iter().any(|bound| !prove(ty, bound))) {
                return false;
            }
        }
        let callback = p.subst(definition.self_ty, args);
        let output = p.subst(definition.value, args);
        p.trait_supers.get(&definition.trait_name).into_iter().flatten()
            .filter(|bound| !bound.starts_with('#'))
            .chain(p.trait_marker_supers.get(&definition.trait_name).into_iter().flatten())
            .all(|bound| prove(callback, bound))
            && p.assoc_bounds_of(&definition.trait_name, &definition.name).into_iter().flatten()
                .all(|bound| prove(output, bound))
    }

    fn callable_builtin_bound(&self, p: &Program, ty: Ty, bound: &str, static_return: Option<Ty>) -> bool {
        match bound {
            "Copy" | "Clone" => matches!(ty, Ty::Fn(_)) && !self.user.contains(bound),
            "Sized" => !ty.is_unsized() && !p.has_param(ty) && !self.user.contains(bound),
            "Future" => p.builtin_async_output(ty).is_some() && !self.user.contains(bound),
            "'static" => p.types_without_lifetimes(ty, 0)
                || static_return == Some(ty) && p.builtin_async_output(ty).is_some(),
            _ => false,
        }
    }

    pub(crate) fn callable_bound_holds(
        &self, p: &Program, ty: Ty, bound: &str, names: &[&str], args: &[Ty], static_return: Option<Ty>,
    ) -> bool {
        if self.callable_builtin_bound(p, ty, bound, static_return) {
            return true;
        }
        if !self.user.contains("Future")
            && let Some(output) = p.builtin_async_output(ty)
            && let Some(requirements) = crate::ast_summary::future_output_requirements(bound)
        {
            return requirements.iter().all(|bound| self.callable_bound_holds(p, output, bound, names, args, static_return));
        }
        let Some(mut goal) = pred_of(p, ty, bound, names) else { return false };
        if !goal.eqs_read || goal.args.is_none() {
            return false;
        }
        for ty in goal.args.iter_mut().flatten().chain(goal.eqs.iter_mut().map(|(_, ty)| ty)) {
            *ty = p.subst(*ty, args);
        }
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        cx.solve_pred(FUEL, &goal) == Ans::Yes
    }

    /// holds_in of the trait named `tr` with the type arguments `args`, given as types
    pub fn holds_with(&self, p: &Program, t: Ty, tr: &str, args: Vec<Ty>) -> Ans {
        let Some(mut pr) = pred_of(p, t, tr, &[]) else { return Ans::Overflow };
        pr.args = Some(args);
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: false, rigid_env: false, norm_depth: 0 };
        cx.solve_pred(FUEL, &pr)
    }

    pub(crate) fn has_callable_signatures(&self) -> bool {
        !self.callable_signatures.is_empty()
    }

    /// Callable constraints are available only when no other impl head could apply.
    pub(crate) fn nominal_callable_impl(
        &self, trait_name: &str, mut fits: impl FnMut(Ty) -> bool,
    ) -> Option<(Ty, usize, &[(u8, &'static crate::types::FnTy)])> {
        let signatures = self.nominal_callable_bounds.get(trait_name)?;
        let mut matching = self.clauses.get(trait_name)?.iter().filter(|clause| {
            clause.args.as_ref().is_none_or(Vec::is_empty) && clause.self_ty.is_none_or(&mut fits)
        });
        let (Some(clause), None) = (matching.next(), matching.next()) else { return None };
        if !(clause.exact || clause.loose) || !clause.where_ok {
            return None;
        }
        Some((clause.self_ty?, clause.n, signatures.get(&clause.item)?))
    }

    pub(crate) fn has_nominal_callable_bounds(&self) -> bool {
        !self.nominal_callable_bounds.is_empty()
    }

    pub(crate) fn impl_head_bounds(
        &self, tr: &str, subject: Ty, args: &[Ty], generics: usize,
    ) -> Option<(&[Pred], &[(u8, &'static crate::types::FnTy)])> {
        let mut candidates = self.clauses.get(tr)?.iter().filter(|clause| {
            clause.self_ty == Some(subject) && clause.args.as_deref() == Some(args) && clause.n == generics
        });
        let (Some(clause), None) = (candidates.next(), candidates.next()) else { return None };
        let callables = self.nominal_callable_bounds.get(tr).and_then(|by_item| by_item.get(&clause.item))
            .map(Vec::as_slice).unwrap_or(&[]);
        // A built-in associated binding may be left for later checking while
        // the unique impl's callable signature still constrains its input.
        if !clause.where_ok || !clause.exact && (!clause.loose || callables.is_empty()) {
            return None;
        }
        let predicates = if clause.exact { clause.body.as_slice() } else { &[] };
        Some((predicates, callables))
    }

    /// The signature of a unique callable blanket impl whose trait arguments
    /// are distinct impl parameters. These positions can share inference variables
    /// with the caller before the trait arguments are fully resolved.
    pub(crate) fn callable_signature_template(&self, tr: &str, arity: usize) -> Option<(&'static crate::types::FnTy, &[Ty])> {
        let clause = self.callable_blanket(tr, arity)?;
        let args = clause.args.as_deref()?;
        if !args.iter().enumerate().all(|(index, arg)| {
            matches!(arg, Ty::Param(_)) && !args[..index].contains(arg)
        }) {
            return None;
        }
        Some((*self.callable_signatures.get(&clause.item)?, args))
    }

    fn callable_blanket(&self, tr: &str, arity: usize) -> Option<&Clause> {
        let mut candidates = self.clauses.get(tr)?.iter().filter(|clause| {
            clause.self_ty.is_none_or(|ty| matches!(ty, Ty::Param(_)))
                && clause.args.as_ref().is_none_or(|args| args.len() == arity)
        });
        let (Some(clause), None) = (candidates.next(), candidates.next()) else { return None };
        (clause.exact && clause.where_ok).then_some(clause)
    }

    /// A blanket impl for a nullary callable can require Send on its
    /// return type. The fn item itself is always Send.
    pub fn requires_send_output(&self, tr: &str) -> bool {
        let Some(c) = self.callable_blanket(tr, 0) else { return false };
        let Some(sig) = self.callable_signatures.get(&c.item) else { return false };
        sig.params.is_empty() && matches!(sig.ret, Ty::Param(_)) && Some(sig.ret) != c.self_ty
            && c.body.iter().any(|p| Some(p.ty) == c.self_ty && matches!(p.tr.as_str(), "FnOnce" | "Fn" | "FnMut"))
            && c.body.iter().any(|p| p.ty == sig.ret && p.tr == "Send")
    }

    /// An anonymous closure's return can supply the associated type of an impl
    /// whose only predicate is a callable signature. Closure kind is checked separately.
    pub(crate) fn projects_callable_output(&self, tr: &str, arity: usize, member: &str) -> bool {
        let Some(clause) = self.callable_blanket(tr, arity) else { return false };
        let Some(signature) = self.callable_signatures.get(&clause.item) else { return false };
        let [predicate] = clause.body.as_slice() else { return false };
        clause.head.is_none() && matches!(predicate.tr.as_str(), "Fn" | "FnMut" | "FnOnce") && Some(predicate.ty) == clause.self_ty
            && predicate.hr.is_none() && !predicate.raw.contains('\'')
            && clause.args.as_deref() == Some(&signature.params)
            && signature.params.iter().enumerate().all(|(i, arg)| {
                matches!(arg, Ty::Param(_)) && Some(*arg) != clause.self_ty && !signature.params[..i].contains(arg)
            })
            && matches!(signature.ret, Ty::Param(_)) && !signature.params.contains(&signature.ret)
            && Some(signature.ret) != clause.self_ty
            && clause.assocs.iter().any(|(name, value)| name == member && *value == signature.ret)
    }

    /// A function item may use a method through the Fn blanket impl only
    /// if its complete signature matches, even for a trait with no arguments.
    pub fn callable_blanket_matches(&self, p: &Program, receiver: Ty, tr: &str) -> bool {
        self.callable_blanket_fit(p, receiver, tr) == Some(true)
    }

    /// The Fn trait (Fn, FnMut, FnOnce) that tr's blanket impl for callables bounds its self type by
    pub fn callable_blanket_kind(&self, p: &Program, tr: &str) -> Option<&str> {
        let arity = p.trait_ngen.get(tr).copied().unwrap_or(1).saturating_sub(1);
        let clause = self.callable_blanket(tr, arity)?;
        clause.body.iter().find(|pred| Some(pred.ty) == clause.self_ty && matches!(pred.tr.as_str(), "Fn" | "FnMut" | "FnOnce"))
            .map(|pred| pred.tr.as_str())
    }

    /// callable_blanket_matches, None where tr has no blanket impl for callables with a signature (or receiver is
    /// not callable)
    pub fn callable_blanket_fit(&self, p: &Program, receiver: Ty, tr: &str) -> Option<bool> {
        let arity = p.trait_ngen.get(tr).copied().unwrap_or(1).saturating_sub(1);
        let clause = self.callable_blanket(tr, arity)?;
        let signature = self.callable_signatures.get(&clause.item)?;
        let (params, ret) = p.callable_sig(receiver)?;
        let mut solution = vec![None; clause.n];
        Some(params.len() == signature.params.len()
            && signature.params.iter().copied().zip(params).chain([(signature.ret, ret)])
                .all(|(formal, actual)| p.match_ty_exact(formal, actual, &mut solution)))
    }

    /// Only rule out a default method when its trait has a unique
    /// callable blanket impl and a concrete input contradicts it.
    pub fn callable_inputs_mismatch(&self, p: &Program, receiver: Ty, tr: &str) -> bool {
        let arity = p.trait_ngen.get(tr).copied().unwrap_or(1).saturating_sub(1);
        let Some(clause) = self.callable_blanket(tr, arity) else { return false };
        let Some(signature) = self.callable_signatures.get(&clause.item) else { return false };
        let Some((params, _)) = p.callable_sig(receiver) else { return false };
        let mut solution = vec![None; clause.n];
        params.len() != signature.params.len()
            || signature.params.iter().copied().zip(params).any(|(formal, actual)| {
                !matches!(formal, Ty::Assoc(_)) && ground(p, actual, 0)
                    && !p.holds_placeholder(actual, 0) && !p.match_ty_exact(formal, actual, &mut solution)
            })
    }

    /// Recover arguments of a callable blanket impl from the concrete closure's signature.
    #[cold]
    pub fn callable_receiver_trait_args(&self, p: &Program, receiver: Ty, tr: &str, known: &[Option<Ty>]) -> Option<Vec<Ty>> {
        let (signature, head) = self.callable_signature_template(tr, known.len())?;
        let (params, ret) = p.callable_sig(receiver)?;
        if params.len() != signature.params.len() {
            return None;
        }
        let slots = head.iter().map(|&arg| match arg {
            Ty::Param(index) => Some(index as usize),
            _ => None,
        }).collect::<Option<Vec<_>>>()?;
        let mut solution = vec![None; slots.iter().copied().max()? + 1];
        for (&slot, &value) in slots.iter().zip(known) {
            solution[slot] = value;
        }
        if !signature.params.iter().copied().zip(params).chain([(signature.ret, ret)])
            .all(|(formal, actual)| p.match_ty_exact(formal, actual, &mut solution))
        {
            return None;
        }
        slots.into_iter().map(|slot| solution[slot]).collect()
    }

    /// A closure has the signature required by an applicable blanket impl, if
    /// no other blanket head can match the same trait arguments.
    pub(crate) fn closure_signature(&self, p: &Program, tr: &str, args: &[Ty]) -> Option<Ty> {
        let ty = Ty::Fn(self.partial_closure_signature(p, tr, args)?);
        (!p.has_param(ty)).then_some(ty)
    }

    /// Fill omitted trait arguments from a unique callable impl when
    /// a known argument already fixes its callback signature.
    pub fn infer_callable_head(&self, p: &Program, tr: &str, args: &[Ty]) -> Option<Vec<Ty>> {
        let mut choice = None;
        for clause in self.clauses.get(tr)? {
            let Some(head) = clause.args.as_deref() else { continue };
            if head.len() != args.len() || clause.self_ty.is_some_and(|s| !matches!(s, Ty::Param(_))) { continue; }
            let mut solved = vec![None; clause.n];
            if !head.iter().zip(args).all(|(&pattern, &ty)| ty == Ty::Param(crate::program::HOLE) || p.match_ty_exact(pattern, ty, &mut solved)) {
                continue;
            }
            if !clause.exact || !clause.where_ok || !self.callable_signatures.contains_key(&clause.item) || choice.is_some() {
                return None;
            }
            let types = head.iter().map(|&ty| p.partial_subst(ty, &solved)).collect::<Vec<_>>();
            if types.iter().any(|&ty| p.has_param(ty)) { return None; }
            choice = Some(types);
        }
        choice
    }

    /// A blanket conversion can forward its receiver to a callback bound
    /// on a concrete destination, e.g. O: ConvertFrom<F, Marker>.
    pub fn forwarded_closure_hint(&self, p: &Program, tr: &str, args: &[Ty], arity: usize) -> Option<(&'static [Ty], Option<Ty>)> {
        if arity == 0 || args.is_empty() || self.nominal_callable_bounds.is_empty() { return None; }
        let [outer] = self.clauses.get(tr)?.as_slice() else { return None };
        let Ty::Param(receiver) = outer.self_ty? else { return None };
        let head = outer.args.as_ref()?;
        if !outer.exact || !outer.where_ok || head.len() != args.len() { return None; }
        let mut known = vec![None; outer.n];
        let hole = Ty::Param(crate::program::HOLE);
        if !head.iter().zip(args).all(|(&formal, &ty)| ty == hole || p.match_ty_exact(formal, ty, &mut known)) {
            return None;
        }
        let mut hint = None;
        for pred in &outer.body {
            let Some(bounds) = self.nominal_callable_bounds.get(&pred.tr) else { continue };
            let actual = p.partial_subst(pred.ty, &known);
            if p.has_param(actual) || p.names_placeholder(actual, 0) { continue; }
            let supplied = pred.args.as_ref()?;
            let index = supplied.iter().position(|&ty| ty == Ty::Param(receiver))?;
            for clause in self.clauses.get(&pred.tr)? {
                let Some(signatures) = bounds.get(&clause.item) else { continue };
                let head = clause.args.as_ref()?;
                if head.len() != supplied.len() { continue; }
                let Some(&Ty::Param(argument)) = head.get(index) else { continue };
                let mut sol = vec![None; clause.n];
                if !p.match_ty_exact(clause.self_ty?, actual, &mut sol) { continue; }
                if !head.iter().zip(supplied).all(|(&formal, &ty)| {
                    let ty = p.partial_subst(ty, &known);
                    p.has_param(ty) || p.match_ty_exact(formal, ty, &mut sol)
                }) { continue; }
                for &(slot, sig) in signatures {
                    if slot != argument || sig.params.len() != arity { continue; }
                    if !clause.where_ok || !clause.exact || hint.is_some() { return None; }
                    let Ty::Fn(sig) = p.partial_subst(Ty::Fn(sig), &sol) else { return None };
                    let concrete = |ty| !p.has_param(ty) && !p.names_placeholder(ty, 0);
                    if !sig.params.iter().copied().all(concrete) { return None; }
                    hint = Some((sig.params.as_slice(), concrete(sig.ret).then_some(sig.ret)));
                }
            }
        }
        hint
    }

    /// A callable impl can fix the inputs while leaving the output to the closure body.
    pub fn closure_type_hint(&self, p: &Program, tr: &str, args: &[Ty]) -> Option<(&'static [Ty], Option<Ty>)> {
        let signature = self.partial_closure_signature(p, tr, args)?;
        let known = |ty| !p.has_param(ty) && !p.names_placeholder(ty, 0);
        signature.params.iter().all(|&ty| known(ty))
            .then(|| (signature.params.as_slice(), known(signature.ret).then_some(signature.ret)))
    }

    pub(crate) fn partial_closure_signature(&self, p: &Program, tr: &str, args: &[Ty]) -> Option<&'static crate::types::FnTy> {
        if self.callable_signatures.is_empty() {
            return None;
        }
        let mut signature = None;
        for clause in self.clauses.get(tr)? {
            // A named type's impl is not an impl for the anonymous closure.
            if clause.self_ty.is_some_and(|ty| !matches!(ty, Ty::Param(_))) {
                continue;
            }
            let head = clause.args.as_ref()?;
            if head.len() != args.len() {
                continue;
            }
            let mut types = vec![None; clause.n];
            if !head.iter().zip(args).all(|(&formal, &actual)| p.match_ty_exact(formal, actual, &mut types)) {
                continue;
            }
            // Matching a blanket identity impl can bind Self to an existing
            // trait object. The closure itself has a distinct anonymous type.
            if let Some(Ty::Param(index)) = clause.self_ty
                && matches!(types.get(index as usize), Some(Some(Ty::Dyn(_))))
            {
                continue;
            }
            if signature.is_some() || !clause.exact || !clause.where_ok {
                return None;
            }
            let hint = *self.callable_signatures.get(&clause.item)?;
            let Ty::Fn(ty) = p.partial_subst(Ty::Fn(hint), &types) else { return None };
            signature = Some(ty);
        }
        signature
    }

    /// Whether neither the standard impls nor a program's Borrow impl can supply this view.
    #[cold]
    pub fn excludes_standard_borrow(&self, p: &Program, key: Ty, query: Ty) -> bool {
        !self.user.contains("Borrow") && self.holds_borrow(p, key, "Borrow", query) == Ans::No
    }

    pub(crate) fn holds_borrow(&self, p: &Program, receiver: Ty, borrow: &str, target: Ty) -> Ans {
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        cx.solve(FUEL, receiver, borrow, borrow, Some(&[target]))
    }

    /// A default method still requires an impl of the trait with its inferred arguments.
    #[cold]
    pub fn excludes_default_call(&self, p: &Program, t: Ty, tr: &str, args: &[Ty], strict: bool) -> bool {
        if p.has_mods || !p.item_crate.is_empty() || !ground(p, t, 0) || p.names_placeholder(t, 0)
            || args.iter().any(|&arg| !ground(p, arg, 0) || p.names_placeholder(arg, 0))
        {
            return false;
        }
        let Some(clauses) = self.clauses.get(tr) else { return false };
        if clauses.iter().any(|clause| {
            !clause.exact || !clause.where_ok || unknowable_head(p, clause)
                || clause.body.is_empty() && clause.self_ty == Some(t) && clause.args.as_deref() == Some(args)
        }) {
            return false;
        }
        let search = Search { expand_trait_defaults: true, ..Search::default() };
        let mut cx = Cx { db: self, p, search, steps: 0, strict, rigid_env: false, norm_depth: 0 };
        cx.solve(FUEL, t, tr, tr, Some(args)) == Ans::No
    }

    /// Fill holes in a trait bound by a unique impl whose predicates can be proved.
    /// A forwarding impl can determine its argument from a more specific predicate.
    pub fn infer_bound_args(&self, p: &Program, subject: Ty, name: &str, args: &[Ty]) -> Option<Vec<Ty>> {
        self.infer_bound_args_in(p, subject, name, args, None)
    }

    /// Infer arguments with an additional trait reference proved in the caller.
    pub fn infer_bound_args_in(
        &self, p: &Program, subject: Ty, name: &str, args: &[Ty], assumed_trait: Option<(Ty, &str, &[Ty])>,
    ) -> Option<Vec<Ty>> {
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        cx.infer_bound_args(subject, name, args, 8, assumed_trait, false).ok().flatten()
    }

    /// The known async item cannot suspend. Only its input values can affect the future's auto traits.
    pub fn infer_bound_args_for_nonsuspending_callable(&self, p: &Program, subject: Ty, name: &str, args: &[Ty]) -> Option<Vec<Ty>> {
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        cx.infer_bound_args(subject, name, args, 8, None, true).ok().flatten()
    }

    /// A partially known tuple can identify the subject of an impl bound.
    /// Infer its trait arguments, then normalize the projected tuple elements
    /// and check the complete predicate before returning a candidate.
    #[cold]
    pub fn projected_tuple_subject(&self, p: &Program, tr: &str, fields: &[Ty]) -> Option<Ty> {
        let [clause] = self.clauses.get(tr)?.as_slice() else { return None };
        let Ty::Struct(id) = clause.self_ty? else { return None };
        if !p.is_tuple(id) || !clause.where_ok || clause.args.as_deref() != Some(&[])
            || clause.head.is_some() || clause.alias.is_some() || !self.user.contains(tr)
        { return None; }
        let pattern = &p.structs[id as usize].args;
        if pattern.len() != fields.len() || !pattern.iter().any(|t| matches!(t, Ty::Assoc(_))) {
            return None;
        }
        let mut sol = vec![None; clause.n];
        for (&formal, &actual) in pattern.iter().zip(fields) {
            if ground(p, actual, 0) && !matches!(formal, Ty::Assoc(_))
                && !mtch(p, formal, actual, &mut sol, false, 0)
            { return None; }
        }
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        for pred in &clause.body {
            if pred.hr.is_some() || !pred.eqs_read || !pred.eqs.is_empty() { return None; }
            let args = pred.args.as_ref()?;
            if args.is_empty() { continue; }
            let receiver = cx.isubst(pred.ty, &sol, 0)?;
            let partial = args.iter().map(|&arg| cx.isubst(arg, &sol, 0).unwrap_or(Ty::Param(crate::program::HOLE))).collect::<Vec<_>>();
            let inferred = cx.infer_bound_args(receiver, &pred.tr, &partial, 8, None, false).ok()??;
            if !args.iter().zip(inferred).all(|(&formal, actual)| mtch(p, formal, actual, &mut sol, false, 0)) {
                return None;
            }
        }
        if cx.body(FUEL, clause, &sol) != Ans::Yes { return None; }
        let resolved = pattern.iter().map(|&field| {
            let Ty::Assoc(projection) = field else { return cx.isubst(field, &sol, 0) };
            let (member, owner) = crate::ast_types::split_trait_assoc(&projection.name);
            let mut owners = clause.body.iter().filter(|pred| {
                pred.ty == projection.base && owner.is_none_or(|tr| tr == pred.tr) && cx.declares_binding(&pred.tr, member)
            });
            let pred = owners.next()?;
            if owners.next().is_some() { return None; }
            let receiver = cx.isubst(projection.base, &sol, 0)?;
            let args = pred.args.as_ref()?.iter().map(|&t| cx.isubst(t, &sol, 0)).collect::<Option<Vec<_>>>()?;
            cx.normalize(receiver, member, Some(&pred.tr), Some(&args))
        }).collect::<Option<Vec<_>>>()?;
        Some(Ty::Struct(p.instantiate(p.base_of(id), resolved).ok()?))
    }

    /// Recover the arguments of a nominal self type from a trait goal with known arguments.
    #[cold]
    pub fn infer_nominal_bound_subject(&self, p: &Program, base: u32, name: &str, args: &[Ty]) -> Option<Ty> {
        let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: true, norm_depth: 0 };
        cx.infer_nominal_bound_subject(base, name, args, 8)
    }

    pub fn holds_in(&self, p: &Program, t: Ty, b: &str, gn: &[&str], inst: &[Ty]) -> Ans {
        let Some(mut pr) = pred_of(p, t, b, gn) else { return Ans::Overflow };
        if let Some(a) = pr.args.as_mut() {
            for x in a.iter_mut() {
                *x = p.subst(*x, inst);
            }
        }
        for e in pr.eqs.iter_mut() {
            e.1 = p.subst(e.1, inst);
        }
        // Compare the same application as the inferred bound. An impl
        // with a different trailing argument does not meet the default.
        let expand_trait_defaults = pr.args.as_ref().is_some_and(|args| !args.is_empty())
            && p.has_trait_type_defaults(&pr.tr);
        let search = Search { expand_trait_defaults, ..Search::default() };
        let mut cx = Cx { db: self, p, search, steps: 0, strict: false, rigid_env: false, norm_depth: 0 };
        cx.solve_pred(FUEL, &pr)
    }
}

/// The first marker for the parameters unification leaves free: types that are not ground (so a where clause that
/// names one is not proved, `Overflow`), one per parameter (so two free parameters are not taken for one)
const FREE: u8 = 200;

/// The outermost constructor of an impl's self type, as far as `unify` tells two apart: two types of different heads
/// never unify. None for what unifies with anything or is not unified at all (a parameter, an associated type, an
/// array of a const parameter's length, a placeholder)
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Head {
    Leaf(Ty),
    Ref(bool),
    Ptr(bool),
    Slice,
    Box,
    Array(u32),
    Fn(usize),
    Struct(u32),
    Dyn,
}

fn head(p: &Program, t: Ty) -> Option<Head> {
    Some(match t {
        Ty::Param(_) | Ty::Assoc(_) => return None,
        Ty::Ref(m, _) => Head::Ref(m),
        Ty::Ptr(m, _) => Head::Ptr(m),
        Ty::Slice(_) => Head::Slice,
        Ty::Box(_) => Head::Box,
        Ty::Array(_, n) if n >= CONST_LEN_BASE => return None,
        Ty::Array(_, n) => Head::Array(n),
        Ty::Fn(f) => Head::Fn(f.params.len()),
        Ty::Struct(x) => {
            let s = &p.structs[x as usize];
            if s.placeholder.is_some() {
                return None;
            }
            Head::Struct(s.base.unwrap_or(x))
        }
        Ty::Dyn(_) => Head::Dyn,
        t => Head::Leaf(t),
    })
}

/// Merge two ascending lists of indices without allocating.
pub(crate) fn merge_sorted<'a>(a: &'a [usize], b: &'a [usize]) -> impl Iterator<Item = usize> + 'a {
    let (mut i, mut j) = (0, 0);
    (0..a.len() + b.len()).map(move |_| {
        if j == b.len() || (i < a.len() && a[i] < b[j]) {
            let index = a[i];
            i += 1;
            index
        } else {
            let index = b[j];
            j += 1;
            index
        }
    })
}

enum ProjectedOverlap {
    Shared(Ty),
    Disjoint,
}

impl ProjectedOverlap {
    fn shared(self) -> Option<Ty> {
        match self {
            Self::Shared(ty) => Some(ty),
            Self::Disjoint => None,
        }
    }
}

/// Candidates for one position in an impl header. An unclassified head
/// must be compared with every other head in either declaration order.
pub(crate) struct HeadIndex<K> {
    by_head: FxMap<K, Vec<usize>>,
    open: Vec<usize>,
}

impl<K> Default for HeadIndex<K> {
    fn default() -> Self {
        Self { by_head: FxMap::default(), open: vec![] }
    }
}

impl<K: std::hash::Hash + Eq> HeadIndex<K> {
    pub(crate) fn add(&mut self, h: Option<K>, index: usize) {
        match h {
            Some(h) => self.by_head.entry(h).or_default().push(index),
            None => self.open.push(index),
        }
    }

    pub(crate) fn candidates(&self, h: K) -> (&[usize], &[usize]) {
        (self.by_head.get(&h).map_or(&[], Vec::as_slice), &self.open)
    }
}

/// A conversion trait often has thousands of impls for the same self
/// type and different concrete inputs. both_apply must also unify the
/// inputs. Leave projections and inputs subject to substitution open.
fn input_head(p: &Program, c: &Clause) -> Option<Head> {
    if c.n != 0 || !(c.exact || c.loose) {
        return None;
    }
    let mut t = *c.args.as_ref()?.first()?;
    while let Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Slice(x) | Ty::Box(x) = t {
        t = *x;
    }
    head(p, t)
}

/// Two impls of one trait that surely conflict (E0119): (the later impl's item, the earlier's, the trait, the
/// common instance of their self types when it is ground). `conflict_sound` of Coherence.lean: substitutions that
/// make the heads equal (found by unification, and checked equal) under which the solver proves both impls' where
/// clauses: both apply to one goal. What zustc cannot unify exactly (an associated type) or prove is not reported
/// Many impls can share a receiver like Wrapper<T>. For ordinary
/// monomorphic impls, unify also needs the same first type argument's
/// head. Do not filter projected overlap or inputs subject to renaming.
fn receiver_arg_head(p: &Program, c: &Clause) -> Option<Head> {
    if c.n != 0 || !(c.exact || c.loose) {
        return None;
    }
    let Ty::Struct(sid) = c.self_ty? else { return None };
    let s = &p.structs[sid as usize];
    if s.placeholder.is_some() { return None; }
    head(p, *s.args.first()?)
}

impl TraitDb {
    /// `read_all(item)`: the caller's check that the impl's where clauses are all on its parameters (the summaries
    /// leave out the others without a trace: `where W<U>: Tr`)
    /// `distinct(a, b)`: the impls' headers write types these do not tell apart (fn pointer types that differ in
    /// `unsafe` or their ABI)
    pub fn conflict(&self, p: &Program, read_all: &dyn Fn(usize) -> bool, distinct: &dyn Fn(usize, usize) -> bool) -> Option<(usize, usize, String, Option<Ty>)> {
        let projected = !self.overlap_projections.is_empty() && !p.has_mods && p.item_crate.is_empty();
        let mut trs: Vec<&String> = self.clauses.keys().collect();
        trs.sort();
        for tr in trs {
            let cs = &self.clauses[tr];
            // (which impls may be compared at all, once per impl rather than once per pair: a crate's macro writes
            // hundreds of impls of one trait, `impl FromHex for [u8; N]` for each N, whose pairs this check tries.
            // An impl without a self type is no witness: both_apply needs both)
            let ok: Vec<bool> = cs.iter().map(|c| {
                (c.exact || c.loose || projected && self.overlap_projections.contains_key(&c.item))
                    && c.self_ty.is_some() && !unknowable_head(p, c)
            }).collect();
            // Either position rules out disjoint pairs. Pick the smaller
            // candidate set and retain declaration order, including open
            // clauses, so the first conflict stays the same.
            let mut receivers = HeadIndex::default();
            let mut inputs = HeadIndex::default();
            let mut inner = (cs.len() >= 24).then(HeadIndex::default);
            for (j, b) in cs.iter().enumerate() {
                if !ok[j] {
                    continue;
                }
                let receiver = b.self_ty.and_then(|t| head(p, t));
                let input = input_head(p, b);
                let by_self = receiver.map(|h| receivers.candidates(h));
                let by_arg = input.map(|h| inputs.candidates(h));
                let arg = inner.as_ref().and_then(|_| receiver_arg_head(p, b));
                let by_inner = inner.as_ref().zip(arg).map(|(index, h)| index.candidates(h));
                let candidates = by_self.into_iter().chain(by_arg).chain(by_inner)
                    .min_by_key(|(same, open)| same.len() + open.len());
                let overlap = |i: usize| {
                    let a = &cs[i];
                    let disjoint = || two_written(p, a, b) || distinct(a.item, b.item);
                    let shared = match (a.exact, b.exact) {
                        _ if (a.exact || a.loose) && (b.exact || b.loose) => self.both_apply(p, a, b, disjoint),
                        _ if disjoint() => None,
                        (true, false) => self.projected_overlap(p, b, a).and_then(ProjectedOverlap::shared).map(Some),
                        (false, true) => self.projected_overlap(p, a, b).and_then(ProjectedOverlap::shared).map(Some),
                        (true, true) | (false, false) => None,
                    };
                    shared.filter(|_| read_all(a.item) && read_all(b.item)).map(|g| (a.item, g))
                };
                let found = match candidates {
                    Some((same, open)) => merge_sorted(same, open).find_map(overlap),
                    None => (0..j).filter(|&i| ok[i]).find_map(overlap),
                };
                if let Some((item, g)) = found {
                    return Some((item.max(b.item), item.min(b.item), tr.clone(), g));
                }
                receivers.add(receiver, j);
                inputs.add(input, j);
                if let Some(index) = &mut inner {
                    index.add(arg, j);
                }
            }
        }
        None
    }

    /// Can the solver disprove a syntactic overlap involving a projected trait argument?
    pub fn projected_impls_are_disjoint(&self, p: &Program, tr: &str, earlier: usize, later: usize) -> bool {
        if p.has_mods || !p.item_crate.is_empty() || self.overlap_projections.is_empty() {
            return false;
        }
        let Some(clauses) = self.clauses.get(tr) else { return false };
        let clause = |item| clauses.binary_search_by_key(&item, |c| c.item).ok().map(|index| &clauses[index]);
        let (Some(a), Some(b)) = (clause(earlier), clause(later)) else { return false };
        if unknowable_head(p, a) || unknowable_head(p, b) {
            return false;
        }
        let result = match (a.exact, b.exact) {
            (true, false) => self.projected_overlap(p, b, a),
            (false, true) => self.projected_overlap(p, a, b),
            _ => None,
        };
        matches!(result, Some(ProjectedOverlap::Disjoint))
    }

    /// Use an exact concrete impl as a witness. Match its ordinary arguments before normalizing projections.
    /// In coherence a projection that reduces directly to itself cannot
    /// establish disjointness. Verify the cycle under the same substitution
    /// that proves the two impl bodies. Other failed normalizations stay unknown.
    fn recursive_gat(p: &Program, receiver: Ty, owner: &str, member: &str, args: &[Ty]) -> Option<()> {
        let mut definitions = p.assocs.iter().filter(|a| a.trait_name == owner && a.name == member
            && a.ngen == 0 && a.ngat == args.len() && a.self_ty == receiver);
        let def = definitions.next()?;
        if definitions.next().is_some() || !p.trait_parameters(owner).is_empty() { return None; }
        let Ty::Assoc(next) = def.value else { return None };
        let (name, tr) = crate::ast_types::split_trait_assoc(&next.name);
        if tr != Some(owner) || crate::ast_types::gat_name(name) != Some((member, 0)) { return None; }
        let Ty::Struct(id) = next.base else { return None };
        if !p.is_tuple(id) { return None; }
        let parts = &p.structs[id as usize].args;
        // Skip the GAT parameter marker. Substitute only the inputs, since
        // substituting the entire projected result would enter the cycle.
        let subst = std::iter::once(Ty::Unit).chain(args.iter().copied()).collect::<Vec<_>>();
        parts.iter().map(|&t| p.subst(t, &subst)).eq(std::iter::once(receiver).chain(args.iter().copied())).then_some(())
    }

    #[cold]
    fn projected_overlap(&self, p: &Program, projected: &Clause, concrete: &Clause) -> Option<ProjectedOverlap> {
        if !concrete.where_ok || !projected.where_ok || concrete.alias.is_some()
            || projected.alias.is_some() || concrete.head.is_some() || projected.head.is_some()
        {
            return None;
        }
        let subject = concrete.self_ty?;
        let known = concrete.args.as_deref()?;
        let patterns = projected.args.as_deref()?;
        let projections = self.overlap_projections.get(&projected.item)?;
        // A shared witness suffices even if a type argument is free. Failure
        // at this witness never proves two generic heads disjoint.
        let witness;
        let known = if concrete.n == 0 {
            known
        } else {
            if !concrete.body.is_empty() || !projections.iter().any(|pr| crate::ast_types::gat_name(&pr.member).is_some()) {
                return None;
            }
            witness = known.iter().map(|&t| match t {
                Ty::Param(_) => Ty::Unit,
                other => other,
            }).collect::<Vec<_>>();
            &witness
        };
        let projection_at = |index| projections.iter().find(|projection| projection.index == index);
        if patterns.len() != known.len()
            || std::iter::once(subject).chain(known.iter().copied()).any(|t| !ground(p, t, 0) || has_ref(p, t, 0) || has_dyn(p, t, 0))
        {
            return None;
        }
        let mut sol = vec![None; projected.n];
        if !mtch(p, projected.self_ty?, subject, &mut sol, false, 0) {
            return None;
        }
        for (index, (&pattern, &actual)) in patterns.iter().zip(known).enumerate() {
            if projection_at(index).is_none() && !mtch(p, pattern, actual, &mut sol, false, 0) {
                return None;
            }
        }
        let search = Search { expand_trait_defaults: true, ..Search::default() };
        let mut cx = Cx { db: self, p, search, steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        if cx.body(FUEL, projected, &sol) != Ans::Yes || cx.body(FUEL, concrete, &[]) != Ans::Yes {
            return None;
        }
        // The witness must still match both complete trait references after substitution.
        if cx.isubst(projected.self_ty?, &sol, 0)? != subject {
            return None;
        }
        for (index, (&pattern, &actual)) in patterns.iter().zip(known).enumerate() {
            let value = if let Some(projection) = projection_at(index) {
                let receiver = cx.isubst(projection.subject, &sol, 0)?;
                let args = projection.args.iter().map(|&arg| cx.isubst(arg, &sol, 0)).collect::<Option<Vec<_>>>()?;
                if let Some((member, 0)) = crate::ast_types::gat_name(&projection.member) {
                    Self::recursive_gat(p, receiver, &projection.owner, member, &args)?;
                    continue;
                }
                cx.normalize_binding(receiver, &projection.member, &projection.owner, Some(&args))?.0
            } else {
                cx.isubst(pattern, &sol, 0)?
            };
            if value != actual {
                if concrete.n == 0 && ground(p, value, 0) && matches!((head(p, value), head(p, actual)), (Some(a), Some(b)) if a != b) {
                    return Some(ProjectedOverlap::Disjoint);
                }
                return None;
            }
        }
        Some(ProjectedOverlap::Shared(subject))
    }

    /// Some(common self type, when ground) when both impls surely apply to one goal, or may for all this crate can
    /// tell (both `exact` or `loose`, neither of an `unknowable_head`: the caller's checks)
    fn both_apply(&self, p: &Program, a: &Clause, b: &Clause, disjoint: impl FnOnce() -> bool) -> Option<Option<Ty>> {
        let (sa, sb) = (a.self_ty?, b.self_ty?);
        let (aa, ba) = (a.args.as_ref()?, b.args.as_ref()?);
        let n = a.n + b.n;
        // (the markers FREE + i stay below HOLE and the other reserved parameters: more parameters than that are
        // not checked (no conflict is reported))
        if aa.len() != ba.len() || n >= FREE as usize || FREE as usize + n > crate::program::HOLE as usize {
            return None;
        }
        // (b's parameters after a's: one namespace. An impl with none has nothing to rename)
        let ren: Vec<Ty> = (0..b.n).map(|i| Ty::Param((a.n + i) as u8)).collect();
        let sb = if b.n == 0 { sb } else { p.subst(sb, &ren) };
        let mut sol: Vec<Option<Ty>> = vec![None; n];
        if unify(p, sa, sb, &mut sol, 0) != Some(true) {
            return None;
        }
        let ba: std::borrow::Cow<[Ty]> = if b.n == 0 {
            std::borrow::Cow::Borrowed(ba.as_slice())
        } else {
            std::borrow::Cow::Owned(ba.iter().map(|&t| p.subst(t, &ren)).collect())
        };
        for (&x, &y) in aa.iter().zip(ba.iter()) {
            if unify(p, x, y, &mut sol, 0) != Some(true) {
                return None;
            }
        }
        // Only unifiable headers need the original syntax (ABI, aliases,
        // erased type arguments). Still rule those out before solving bounds.
        if disjoint() {
            return None;
        }
        // A concrete projection in either header can fix a shared variable
        // before testing another bound, e.g. (): Mirror<Assoc = T>.
        for (clause, offset) in [(a, 0), (b, a.n)] {
            if clause.n == 0 || !clause.body.iter().any(|w| !w.eqs.is_empty()) {
                continue;
            }
            let cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
            let mut inferred = vec![None; clause.n];
            cx.infer_projection_parameters(clause, &mut inferred);
            for (i, ty) in inferred.into_iter().enumerate() {
                if let Some(t) = ty && ground(p, t, 0)
                    && unify(p, Ty::Param((offset + i) as u8), t, &mut sol, 0) != Some(true)
                {
                    return None;
                }
            }
        }
        // (the most general unifier, each free parameter a marker of its own)
        let mut fin: Vec<Ty> = (0..n).map(|i| Ty::Param(FREE + i as u8)).collect();
        for _ in 0..=n {
            let next: Vec<Ty> = (0..n).map(|i| sol[i].map_or(Ty::Param(FREE + i as u8), |t| p.subst(t, &fin))).collect();
            if next == fin {
                break;
            }
            fin = next;
        }
        if fin.iter().any(|&t| (0..n as u8).any(|i| mentions(p, t, i, 0))) {
            return None;
        }
        // (the heads are equal under it: the hypothesis of conflict_sound, checked rather than trusted)
        let g = p.subst(sa, &fin);
        if g != p.subst(sb, &fin) || aa.iter().zip(ba.iter()).any(|(&x, &y)| p.subst(x, &fin) != p.subst(y, &fin)) {
            return None;
        }
        if let Some(shared) = self.overlap_at(p, a, b, &fin, g) {
            return Some(shared);
        }
        // Head unification can leave an existential variable. A blanket
        // conversion may apply only at a concrete impl of a nested bound.
        // Find candidate substitutions there, then prove *both* original
        // impls with the same substitution, including associated equalities.
        if a.exact && b.exact && fin.iter().any(|t| matches!(t, Ty::Param(i) if *i >= FREE)) {
            return self.overlap_witness(p, a, b, &fin);
        }
        None
    }

    #[cold]
    fn overlap_witness(&self, p: &Program, a: &Clause, b: &Clause, fin: &[Ty]) -> Option<Option<Ty>> {
        // Matching types here erases regions. Do not instantiate a
        // universally bound lifetime as an existential witness.
        if a.body.iter().chain(&b.body).any(|w| w.hr.is_some() || w.raw.contains("for<") || w.raw.contains("for <")) {
            return None;
        }
        let mut goals = Vec::new();
        let enqueue = |c: &Clause, sub: &[Ty], goals: &mut Vec<(Ty, String, Vec<Ty>)>| {
            for w in &c.body {
                let Some(args) = &w.args else { continue };
                let t = p.subst(w.ty, sub);
                let args: Vec<_> = args.iter().map(|&x| p.subst(x, sub)).collect();
                if !ground(p, t, 0) || args.iter().any(|&x| !ground(p, x, 0)) {
                    goals.push((t, w.tr.clone(), args));
                }
            }
        };
        enqueue(a, &fin[..a.n], &mut goals);
        enqueue(b, &fin[a.n..], &mut goals);
        let mut seen = FxSet::default();
        let mut fuel = FUEL;
        while let Some((t, tr, args)) = goals.pop() {
            if !seen.insert((t, tr.clone(), args.clone())) { continue; }
            let Some(clauses) = self.clauses.get(&tr) else { continue };
            for c in clauses {
                let (Some(subject), Some(params)) = (c.self_ty, &c.args) else { continue };
                if !c.exact || args.len() != params.len() { continue; }
                fuel = fuel.checked_sub(1)?;
                if c.n != 0 {
                    let mut sol = vec![None; c.n];
                    if mtch(p, subject, t, &mut sol, false, 0)
                        && params.iter().zip(&args).all(|(&x, &y)| mtch(p, x, y, &mut sol, false, 0))
                        && let Some(sub) = sol.into_iter().collect::<Option<Vec<_>>>()
                    {
                        enqueue(c, &sub, &mut goals);
                    }
                    continue;
                }
                let mut sol = vec![None; FREE as usize + fin.len()];
                if !mtch(p, t, subject, &mut sol, false, 0)
                    || !args.iter().zip(params).all(|(&x, &y)| mtch(p, x, y, &mut sol, false, 0))
                { continue; }
                if sol.iter().flatten().any(|&ty| has_ref(p, ty, 0)) { continue; }
                let sub: Vec<_> = sol.into_iter().enumerate().map(|(i, x)| x.unwrap_or(Ty::Param(i as u8))).collect();
                let concrete: Vec<_> = fin.iter().map(|&x| p.subst(x, &sub)).collect();
                if concrete.iter().all(|&x| ground(p, x, 0) && !matches!(x, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)))
                    && let Some(shared) = self.overlap_at(p, a, b, &concrete, p.subst(a.self_ty?, &concrete))
                {
                    return Some(shared);
                }
            }
        }
        None
    }

    fn overlap_at(&self, p: &Program, a: &Clause, b: &Clause, fin: &[Ty], g: Ty) -> Option<Option<Ty>> {
        let sized = fin.iter().all(|t| !matches!(t, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)));
        for (c, sub) in [(a, &fin[..a.n]), (b, &fin[a.n..])] {
            for w in &c.body {
                let t = p.subst(w.ty, sub);
                let args: Option<Vec<Ty>> = w.args.as_ref().map(|v| v.iter().map(|&x| p.subst(x, sub)).collect());
                let mut cx = Cx { db: self, p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
                if matches!(w.tr.as_str(), "RefUnwindSafe" | "UnwindSafe") && !self.user.contains(&w.tr)
                    && ground(p, t, 0) && w.eqs.is_empty() && w.raw.trim() == w.tr
                    && p.implements(t, &w.tr)
                {
                    continue;
                }
                if cx.solve(FUEL, t, &w.tr, &w.raw, args.as_deref()) != Ans::Yes {
                    // (a goal another crate may make hold holds for all this crate can tell, its bindings too)
                    if sized && !self.knowable(p, t, &w.tr, args.as_deref()) {
                        continue;
                    }
                    return None;
                }
                // (the bound's bindings too (`T: Select<Item = u8>` with u8's `Item = u16`: not for u8): each must
                // normalize to what it is bound to; one not read or not known is no witness of a conflict)
                if !w.eqs_read {
                    return None;
                }
                for (name, want) in &w.eqs {
                    let want = p.subst(*want, sub);
                    if cx.normalize_binding(t, name, &w.tr, args.as_deref()).map(|(value, _)| value) != Some(want) {
                        return None;
                    }
                }
            }
        }
        Some(ground(p, g, 0).then_some(g))
    }

    /// Whether a goal of the overlap check is knowable (rustc's `trait_ref_is_knowable`): false when another crate may
    /// implement it, so it may hold though no impl here gives it. Downstream: an input under the fundamental `&`, `&mut`,
    /// `Box` and `Pin` is a free parameter of the unifier, which a downstream crate may make its own type. Upstream:
    /// neither the trait (the program's, or a fundamental one: Sized and the Fn traits) nor an input under those
    /// wrappers (a type of the program's) is local, so std may add the impl. A type zustc cannot place (an associated
    /// type, a placeholder, a trait object) and a program of modules or crates count as knowable: no conflict from them
    fn knowable(&self, p: &Program, t: Ty, tr: &str, args: Option<&[Ty]>) -> bool {
        if p.has_mods || !p.item_crate.is_empty() {
            return true;
        }
        let inputs = || std::iter::once(t).chain(args.into_iter().flatten().copied());
        if inputs().any(|x| downstream_input(p, x, 0)) {
            // (rustc still proves the supertraits of such a goal, which may be knowable (`A: Sub<?X>` with `trait
            // Sub<X>: Super` asks `A: Super`): one of the program's traits with supertraits is kept knowable, unless
            // the self type is the free parameter itself, whose goal is ambiguous outright)
            let supers = p.trait_supers.get(tr).is_some_and(|v| !v.is_empty())
                || p.trait_marker_supers.get(tr).is_some_and(|v| !v.is_empty())
                || p.trait_super_args.contains_key(tr)
                || self.auto_supers.get(tr).is_some_and(|v| !v.is_empty())
                || self.assoc_supers.contains_key(tr);
            return !matches!(t, Ty::Param(i) if i >= FREE) && self.user.contains(tr) && supers;
        }
        if self.user.contains(tr) || matches!(tr, "Sized" | "Fn" | "FnMut" | "FnOnce") {
            return true;
        }
        inputs().any(|x| local_input(p, x, 0) != Some(false))
    }
}

/// An input of a goal that is a free parameter of the overlap check's unifier under the fundamental wrappers
fn downstream_input(p: &Program, t: Ty, depth: u32) -> bool {
    if depth > 32 {
        return false;
    }
    match t {
        Ty::Param(i) => i >= FREE,
        Ty::Ref(_, x) | Ty::Box(x) => downstream_input(p, *x, depth + 1),
        Ty::Struct(s) if pin_arg(p, s).is_some() => pin_arg(p, s).is_some_and(|x| downstream_input(p, x, depth + 1)),
        _ => false,
    }
}

/// `Pin<P>`'s P
fn pin_arg(p: &Program, s: u32) -> Option<Ty> {
    let b = p.base_of(s);
    let prelude = p.struct_item.get(b as usize).is_some_and(|&item| item >= p.prelude_from);
    (prelude && p.structs[b as usize].name == "Pin").then(|| p.structs[s as usize].args.first().copied()).flatten()
}

/// Whether an input of a goal is a type of the program's under the fundamental wrappers (a closure too). None: a type
/// zustc cannot place (a parameter, an associated type, a placeholder, a trait object, which is local by its trait)
fn local_input(p: &Program, t: Ty, depth: u32) -> Option<bool> {
    if depth > 32 {
        return None;
    }
    match t {
        Ty::Ref(_, x) | Ty::Box(x) => local_input(p, *x, depth + 1),
        Ty::Param(_) | Ty::Assoc(_) | Ty::Dyn(_) => None,
        Ty::Struct(s) => {
            if p.structs[s as usize].placeholder.is_some() {
                return None;
            }
            if let Some(x) = pin_arg(p, s) {
                return local_input(p, x, depth + 1);
            }
            let b = p.base_of(s);
            Some(!p.is_tuple(s) && p.struct_item.get(b as usize).is_some_and(|&item| item < p.prelude_from))
        }
        _ => Some(false),
    }
}

/// Whether substituting a type parameter can change which Cow type represents it.
fn specializes_representation(p: &Program, t: Ty, depth: u32) -> bool {
    if depth > 32 {
        return true;
    }
    match t {
        Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => specializes_representation(p, *x, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&x| specializes_representation(p, x, depth + 1)),
        Ty::Struct(s) => {
            let sd = &p.structs[s as usize];
            let b = p.base_of(s);
            let cow = (p.struct_index.get("Cow") == Some(&b) || p.struct_index.get("__CowSized") == Some(&b))
                && p.struct_index.contains_key("__CowStr");
            (cow && sd.args.iter().any(|a| matches!(a, Ty::Param(_))))
                || sd.args.iter().any(|&x| specializes_representation(p, x, depth + 1))
        }
        _ => false,
    }
}

/// The program's own type aliases (`type MyOs = OsString;`), by name: their parameters and body (aliased_head)
type OwnAliases<'a> = FxMap<&'a str, (&'a [String], &'a crate::types::TySyn)>;

/// The head of impl s (its self type, then its trait arguments) as written, each as Rust writes the type (each path
/// by its last segment, the program's own aliases replaced by what they name), when it names one of the std types the
/// prelude makes an alias of another (`type OsString = String`, `type Path = str`, `type OsStr = str`): not a parameter
/// of the impl (gn) of that name, nor a type or an alias of the program's (its first `user` items are the program's;
/// `type Path = str;` of its own is str, and conflicts with an impl for str as in rustc)
fn aliased_head(p: &Program, s: &Summary, gn: &[&str], user: usize, own: &OwnAliases) -> Option<Vec<String>> {
    use crate::types::TySyn as S;
    // (the cheap look first: a name of the three, or of an alias of the program's)
    fn may(t: &S, own: &OwnAliases, depth: u32) -> bool {
        let named = |n: &str| {
            let last = n.path_tail().unwrap_or(n);
            matches!(last, "OsString" | "OsStr" | "Path") || crate::simd_sig::vector_name(last).is_some() || own.contains_key(n)
        };
        depth <= 32
            && match t {
                S::Named(n) => named(n),
                S::App(n, xs) => named(n) || xs.iter().any(|x| may(x, own, depth + 1)),
                S::Ref(_, x) | S::Ptr(_, x) | S::Slice(x) | S::Array(x, _) | S::Assoc(x, _) => may(x, own, depth + 1),
                S::Tuple(xs) | S::FnPtr(xs, _) => xs.iter().any(|x| may(x, own, depth + 1)),
                _ => false,
            }
    }
    // (t with each alias of the program's as what it names, its parameters as the arguments: not a parameter of the
    // impl's of that name, nor the alias's own name inside its body (`type Path = std::path::Path;`: std's Path))
    fn expand<'a>(t: &S, gn: &[&str], own: &OwnAliases<'a>, inside: &mut Vec<&'a str>, depth: u32) -> S {
        if depth > 32 {
            return t.clone();
        }
        let each = |xs: &[S], inside: &mut Vec<&'a str>| xs.iter().map(|x| expand(x, gn, own, inside, depth + 1)).collect::<Vec<S>>();
        let alias = |n: &str, k: usize, inside: &[&str]| own.get_key_value(n).filter(|&(&a, &(g, _))| g.len() == k && !gn.contains(&a) && !inside.contains(&a)).map(|(&a, &(g, b))| (a, g, b));
        let (name, g, body, args) = match t {
            S::Named(n) => match alias(n, 0, inside) {
                Some((a, g, b)) => (a, g, b, vec![]),
                None => return t.clone(),
            },
            S::App(n, xs) => {
                let xs = each(xs, inside);
                match alias(n, xs.len(), inside) {
                    Some((a, g, b)) => (a, g, b, xs),
                    None => return S::App(n.clone(), xs),
                }
            }
            S::Ref(m, x) => return S::Ref(*m, Box::new(expand(x, gn, own, inside, depth + 1))),
            S::Ptr(m, x) => return S::Ptr(*m, Box::new(expand(x, gn, own, inside, depth + 1))),
            S::Slice(x) => return S::Slice(Box::new(expand(x, gn, own, inside, depth + 1))),
            S::Array(x, l) => return S::Array(Box::new(expand(x, gn, own, inside, depth + 1)), l.clone()),
            S::Assoc(x, n) => return S::Assoc(Box::new(expand(x, gn, own, inside, depth + 1)), n.clone()),
            S::Tuple(xs) => return S::Tuple(each(xs, inside)),
            S::FnPtr(xs, abi) => return S::FnPtr(each(xs, inside), *abi),
            _ => return t.clone(),
        };
        fn subst(t: &S, g: &[String], args: &[S], depth: u32) -> S {
            if depth > 32 {
                return t.clone();
            }
            let each = |xs: &[S]| xs.iter().map(|x| subst(x, g, args, depth + 1)).collect::<Vec<S>>();
            match t {
                S::Named(n) => g.iter().position(|x| x == n).map_or_else(|| t.clone(), |i| args[i].clone()),
                S::App(n, xs) => S::App(n.clone(), each(xs)),
                S::Ref(m, x) => S::Ref(*m, Box::new(subst(x, g, args, depth + 1))),
                S::Ptr(m, x) => S::Ptr(*m, Box::new(subst(x, g, args, depth + 1))),
                S::Slice(x) => S::Slice(Box::new(subst(x, g, args, depth + 1))),
                S::Array(x, l) => S::Array(Box::new(subst(x, g, args, depth + 1)), l.clone()),
                S::Assoc(x, n) => S::Assoc(Box::new(subst(x, g, args, depth + 1)), n.clone()),
                S::Tuple(xs) => S::Tuple(each(xs)),
                S::FnPtr(xs, abi) => S::FnPtr(each(xs), *abi),
                _ => t.clone(),
            }
        }
        let body = if g.is_empty() { body.clone() } else { subst(body, g, &args, 0) };
        inside.push(name);
        let r = expand(&body, gn, own, inside, depth + 1);
        inside.pop();
        r
    }
    fn names(p: &Program, t: &S, gn: &[&str], user: usize, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        let named = |n: &str| {
            let last = n.path_tail().unwrap_or(n);
            // (a vector type of core::arch, `__m128` beside `__m128i`: one type here, two in Rust)
            if crate::simd_sig::vector_name(last).is_some() && !gn.contains(&n) && !p.struct_index.contains_key(last) {
                return true;
            }
            matches!(last, "OsString" | "OsStr" | "Path")
                && !gn.contains(&n)
                && match p.resolve_g(&S::Named(n.to_string()), &[]) {
                    Ok(Ty::Str) => last != "OsString",
                    Ok(Ty::Struct(s)) => last == "OsString" && p.struct_index.get("String") == Some(&s) && p.struct_item.get(s as usize).is_some_and(|&i| i as usize >= user),
                    _ => false,
                }
        };
        match t {
            S::Named(n) => named(n),
            S::App(n, xs) => named(n) || xs.iter().any(|x| names(p, x, gn, user, depth + 1)),
            S::Ref(_, x) | S::Ptr(_, x) | S::Slice(x) | S::Array(x, _) | S::Assoc(x, _) => names(p, x, gn, user, depth + 1),
            S::Tuple(xs) | S::FnPtr(xs, _) => xs.iter().any(|x| names(p, x, gn, user, depth + 1)),
            _ => false,
        }
    }
    let heads: Vec<&S> = s.impl_self_ty.iter().chain(&s.impl_trait_args).collect();
    if !heads.iter().any(|t| may(t, own, 0)) {
        return None;
    }
    let heads: Vec<S> = heads.into_iter().map(|t| if own.is_empty() { t.clone() } else { expand(t, gn, own, &mut vec![], 0) }).collect();
    if !heads.iter().any(|t| names(p, t, gn, user, 0)) {
        return None;
    }
    Some(heads.iter().map(|t| ty_text(t, 0)).collect())
}

/// A written type as Rust writes it, each path by its last segment (`std::ffi::OsString` and `OsString` are one type):
/// `[OsString; 2]`, `&mut (u8, OsString)`, `*const Path`, `fn(u8) -> OsString`, `<T as Tr>::A`
fn ty_text(t: &crate::types::TySyn, depth: u32) -> String {
    use crate::ast_types::{gat_name, split_trait_assoc, NO_STD_ASSOC, TARGS_PREFIX};
    use crate::types::{ArrLen, TySyn as S};
    if depth > 32 {
        return "_".into();
    }
    let last = |n: &str| n.path_tail().unwrap_or(n).replace("__u_", "");
    let list = |xs: &[S]| xs.iter().map(|x| ty_text(x, depth + 1)).collect::<Vec<_>>().join(", ");
    match t {
        S::Prim(Ty::Unit) => "()".into(),
        S::Prim(Ty::Never) => "!".into(),
        S::Prim(Ty::ConstArg(n)) => n.to_string(),
        S::Prim(p) => format!("{p:?}").to_lowercase(),
        S::Str => "str".into(),
        S::Infer => "_".into(),
        S::Named(n) => last(n),
        S::App(n, xs) => format!("{}<{}>", last(n), list(xs)),
        S::Ref(m, x) => format!("&{}{}", if *m { "mut " } else { "" }, ty_text(x, depth + 1)),
        S::Ptr(m, x) => format!("*{} {}", if *m { "mut" } else { "const" }, ty_text(x, depth + 1)),
        S::Slice(x) => format!("[{}]", ty_text(x, depth + 1)),
        S::Array(x, ArrLen::Lit(k)) => format!("[{}; {k}]", ty_text(x, depth + 1)),
        S::Array(x, ArrLen::Const(c)) => format!("[{}; {}]", ty_text(x, depth + 1), last(c)),
        S::ConstExpr(text) => format!("{{{text}}}"),
        S::Tuple(xs) if xs.len() == 1 => format!("({},)", ty_text(&xs[0], depth + 1)),
        S::Tuple(xs) => format!("({})", list(xs)),
        S::Dyn(d) => format!("dyn {d}"),
        // (the last is the return value; `()` is not written)
        S::FnPtr(xs, qualifiers) => {
            let abi = qualifiers.prefix();
            match xs.split_last() {
                Some((r, ps)) if matches!(r, S::Prim(Ty::Unit)) || matches!(r, S::Tuple(v) if v.is_empty()) => format!("{abi}fn({})", list(ps)),
                Some((r, ps)) => format!("{abi}fn({}) -> {}", list(ps), ty_text(r, depth + 1)),
                None => format!("{abi}fn()"),
            }
        },
        // (`P::Pointer<String>`, `<S as Trait<usize>>::Assoc`, `<&J as BitAnd>::Output`, `T::Item`)
        S::Assoc(b, n) => match (&**b, gat_name(n), n.strip_prefix(TARGS_PREFIX)) {
            (S::Tuple(parts), Some((g, _)), _) if !parts.is_empty() => format!("{}::{g}<{}>", ty_text(&parts[0], depth + 1), list(&parts[1..])),
            (S::Tuple(parts), _, Some(rest)) if !parts.is_empty() => {
                let (tr, name) = rest.split_once('#').unwrap_or(("", rest));
                format!("<{} as {}<{}>>::{}", ty_text(&parts[0], depth + 1), last(tr), list(&parts[1..]), name.strip_prefix(NO_STD_ASSOC).unwrap_or(name))
            }
            _ => {
                let (name, tr) = split_trait_assoc(n);
                if let (Some(tr), Some((member, count)), S::Tuple(parts)) = (tr, gat_name(name), &**b) {
                    if parts.len() > count {
                        let args = if count == 0 { String::new() } else { format!("<{}>", list(&parts[1..1 + count])) };
                        return format!("<{} as {}{args}>::{member}<{}>", ty_text(&parts[0], depth + 1), last(tr), list(&parts[1 + count..]));
                    }
                }
                let name = name.strip_prefix(NO_STD_ASSOC).unwrap_or(name);
                match (tr, &**b) {
                    (Some(tr), b) => format!("<{} as {}>::{name}", ty_text(b, depth + 1), last(tr)),
                    (None, S::Named(_)) => format!("{}::{name}", ty_text(b, depth + 1)),
                    (None, b) => format!("<{}>::{name}", ty_text(b, depth + 1)),
                }
            }
        },
    }
}

/// The prelude gives some distinct standard types the same representation. For concrete heads the written types
/// distinguish them. A direct text trait argument can be compared on its own even if the receiver has parameters.
fn two_written(p: &Program, a: &Clause, b: &Clause) -> bool {
    if a.alias.is_none() && b.alias.is_none() {
        return false;
    }
    // (one self type of the prelude's, written as two of std's text types it makes one: `impl<T> AsRef<Path<T>> for
    // OsStr` beside `impl<T> AsRef<Path<T>> for str`, typed-path's, are impls for two types in Rust, generic or not)
    if a.self_ty == b.self_ty && let Some(t) = a.self_ty {
        let plain = match t {
            Ty::Str => Some("str"),
            Ty::Struct(s) if p.struct_index.get("String") == Some(&s) => Some("String"),
            _ => None,
        };
        fn written<'c>(c: &'c Clause, plain: Option<&'c str>) -> Option<&'c str> {
            match c.alias.as_ref().and_then(|h| h.first()) {
                Some(text) => Some(text.as_str()),
                None => plain,
            }
        }
        if plain.is_some()
            && let (Some(x), Some(y)) = (written(a, plain), written(b, plain))
            && x != y
            && [x, y].iter().all(|w| matches!(*w, "str" | "OsStr" | "Path" | "String" | "OsString"))
        {
            return true;
        }
    }
    if let (Some(a_args), Some(b_args)) = (&a.args, &b.args) {
        let written = |head: &Option<Vec<String>>, index: usize| match head {
            Some(types) => match types.get(index + 1).map(String::as_str) {
                Some("Path") => Some("Path"),
                Some("OsStr") => Some("OsStr"),
                Some("str") => Some("str"),
                _ => None,
            },
            None => Some("str"),
        };
        for (index, (&lhs, &rhs)) in a_args.iter().zip(b_args).enumerate() {
            if lhs == Ty::Str && rhs == Ty::Str
                && matches!((written(&a.alias, index), written(&b.alias, index)), (Some(x), Some(y)) if x != y)
            {
                return true;
            }
        }
    }
    let ground_head = |c: &Clause| c.self_ty.is_some_and(|t| !p.has_param(t)) && c.args.as_ref().is_some_and(|v| v.iter().all(|&t| !p.has_param(t)));
    a.alias != b.alias && ground_head(a) && ground_head(b)
}

/// t holds an associated type
fn has_assoc(p: &Program, t: Ty, depth: u32) -> bool {
    if depth > 32 {
        return true;
    }
    match t {
        Ty::Assoc(_) => true,
        Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => has_assoc(p, *x, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&x| has_assoc(p, x, depth + 1)),
        Ty::Struct(s) => p.structs[s as usize].args.iter().any(|&x| has_assoc(p, x, depth + 1)),
        _ => false,
    }
}

/// t holds a reference somewhere (its lifetimes, which `Ty` does not keep, may tell two such types apart)
fn has_ref(p: &Program, t: Ty, depth: u32) -> bool {
    if depth > 32 {
        return true;
    }
    match t {
        Ty::Ref(..) => true,
        Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => has_ref(p, *x, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&x| has_ref(p, x, depth + 1)),
        Ty::Struct(s) => p.structs[s as usize].args.iter().any(|&x| has_ref(p, x, depth + 1)),
        _ => false,
    }
}

/// t holds a trait object
fn has_dyn(p: &Program, t: Ty, depth: u32) -> bool {
    if depth > 32 {
        return true;
    }
    match t {
        Ty::Dyn(_) => true,
        Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => has_dyn(p, *x, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&x| has_dyn(p, x, depth + 1)),
        Ty::Struct(s) => p.structs[s as usize].args.iter().any(|&x| has_dyn(p, x, depth + 1)),
        _ => false,
    }
}

/// t holds a fn pointer type with a reference in it
fn fn_ref(p: &Program, t: Ty, depth: u32) -> bool {
    if depth > 32 {
        return true;
    }
    match t {
        Ty::Fn(_) => has_ref(p, t, 0),
        Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => fn_ref(p, *x, depth + 1),
        Ty::Struct(s) => p.structs[s as usize].args.iter().any(|&x| fn_ref(p, x, depth + 1)),
        _ => false,
    }
}

/// t names the parameter i
fn mentions(p: &Program, t: Ty, i: u8, depth: u32) -> bool {
    if depth > 64 {
        return true;
    }
    match t {
        Ty::Param(j) => j == i,
        Ty::Assoc(a) => mentions(p, a.base, i, depth + 1),
        Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => mentions(p, *x, i, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&x| mentions(p, x, i, depth + 1)),
        Ty::Struct(s) => p.structs[s as usize].args.iter().any(|&x| mentions(p, x, i, depth + 1)),
        _ => false,
    }
}

/// An impl whose head has a fn pointer with a reference or a trait object: `Ty` keeps neither the one's
/// higher-rankedness (`for<'a> fn(&'a u8)` is not `fn(&'static u8)`, though both are one Ty) nor the other's lifetime
/// (`dyn Error + 'a`), so no conflict of it is reported
fn unknowable_head(p: &Program, c: &Clause) -> bool {
    c.self_ty.into_iter().chain(c.args.iter().flatten().copied()).any(|t| fn_ref(p, t, 0) || has_dyn(p, t, 0))
}

/// First-order unification over one namespace of parameters (sol: what each is bound to), with the occurs check.
/// Some(false): the types surely differ; None: zustc cannot tell (an associated type, a const parameter's length)
fn unify(p: &Program, a: Ty, b: Ty, sol: &mut [Option<Ty>], depth: u32) -> Option<bool> {
    if depth > 64 {
        return None;
    }
    let walk = |mut t: Ty, sol: &[Option<Ty>]| {
        for _ in 0..sol.len() + 1 {
            match t {
                Ty::Param(i) => match sol.get(i as usize).copied().flatten() {
                    Some(u) => t = u,
                    None => break,
                },
                _ => break,
            }
        }
        t
    };
    let (a, b) = (walk(a, sol), walk(b, sol));
    if a == b {
        return Some(true);
    }
    // (the occurs check: x in t, through the bindings of the parameters t mentions, each binding visited once)
    fn occurs(p: &Program, t: Ty, x: u8, sol: &[Option<Ty>]) -> bool {
        let mut seen = vec![false; sol.len()];
        let mut todo = vec![t];
        while let Some(t) = todo.pop() {
            if mentions(p, t, x, 0) {
                return true;
            }
            for (j, b) in sol.iter().enumerate() {
                if let Some(b) = b {
                    if !seen[j] && mentions(p, t, j as u8, 0) {
                        seen[j] = true;
                        todo.push(*b);
                    }
                }
            }
        }
        false
    }
    let all = |xs: &[Ty], ys: &[Ty], sol: &mut [Option<Ty>]| -> Option<bool> {
        let mut r = Some(true);
        for (&x, &y) in xs.iter().zip(ys) {
            match unify(p, x, y, sol, depth + 1) {
                Some(false) => return Some(false),
                None => r = None,
                Some(true) => {}
            }
        }
        r
    };
    match (a, b) {
        (Ty::Assoc(_), _) | (_, Ty::Assoc(_)) => None,
        (Ty::Param(x), t) | (t, Ty::Param(x)) => {
            // (an impl's parameter is Sized unless it says `?Sized`, which the summaries do not keep: one bound to an
            // unsized type cannot be told)
            if (x as usize) >= sol.len() || t.is_unsized() {
                return None;
            }
            if occurs(p, t, x, sol) {
                return Some(false);
            }
            sol[x as usize] = Some(t);
            Some(true)
        }
        (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => {
            if m != n {
                Some(false)
            } else {
                unify(p, *x, *y, sol, depth + 1)
            }
        }
        (Ty::Slice(x), Ty::Slice(y)) | (Ty::Box(x), Ty::Box(y)) => unify(p, *x, *y, sol, depth + 1),
        (Ty::Array(x, n), Ty::Array(y, m)) => {
            if n >= CONST_LEN_BASE || m >= CONST_LEN_BASE {
                None
            } else if n != m {
                Some(false)
            } else {
                unify(p, *x, *y, sol, depth + 1)
            }
        }
        (Ty::Fn(f), Ty::Fn(g)) => {
            if f.qualifiers() != g.qualifiers() || f.params.len() != g.params.len() {
                return Some(false);
            }
            if has_ref(p, a, 0) || has_ref(p, b, 0) {
                return None;
            }
            let mut xs = f.params.clone();
            xs.push(f.ret);
            let mut ys = g.params.clone();
            ys.push(g.ret);
            all(&xs, &ys, sol)
        }
        (Ty::Struct(x), Ty::Struct(y)) => {
            let (sx, sy) = (&p.structs[x as usize], &p.structs[y as usize]);
            // (a placeholder is no type an impl names)
            if sx.placeholder.is_some() || sy.placeholder.is_some() {
                return None;
            }
            if sx.base.unwrap_or(x) != sy.base.unwrap_or(y) {
                return Some(false);
            }
            if sx.args.len() != sy.args.len() || sx.base.is_none() || sy.base.is_none() {
                return None;
            }
            all(&sx.args, &sy.args, sol)
        }
        (Ty::Dyn(x), Ty::Dyn(y)) => {
            // (`dyn Send + Sync` is `dyn Sync + Send`)
            let parts = |d: &str| {
                let mut v: Vec<String> = d.split('+').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                v.sort();
                v.dedup();
                v
            };
            Some(parts(x) == parts(y))
        }
        _ => Some(false),
    }
}

/// A where clause binding an associated type of a type that holds the impl's parameters (`S<T>: Tr<Out = T>`, issue-25700):
/// the nominal impl table, which checks only the parameters' bounds, cannot tell which instances it holds of
pub fn bound_struct_binding(predicate: &Pred) -> bool {
    predicate.eqs_read && !predicate.eqs.is_empty() && matches!(predicate.ty, Ty::Struct(_))
        && predicate.hr.as_deref().is_none_or(|(_, binder)| binder.is_empty())
}

/// A bound b on t as a predicate: None when it is no trait bound (`?Sized`, a lifetime, a const parameter's type)
fn pred_of(p: &Program, t: Ty, b: &str, gn: &[&str]) -> Option<Pred> {
    pred_with_resolved_types(t, b, |ty| p.resolve_g(ty, gn).ok())
}

fn pred_with_resolved_types(t: Ty, b: &str, resolve: impl Fn(&TySyn) -> Option<Ty>) -> Option<Pred> {
    let b = b.trim();
    if b.is_empty() || b.starts_with('?') || b.starts_with('\'') || b.starts_with(CONST_GENERIC) {
        return None;
    }
    let path = b.split('<').next().unwrap_or(b);
    let tr = trait_name(b).to_string();
    let args = if path.contains('(') {
        None
    } else {
        crate::ast_summary::bound_args(b).and_then(|(_, a)| {
            a.iter().map(&resolve).collect()
        })
    };
    let mut eqs = vec![];
    let mut eqs_read = true;
    if b.contains('=') {
        let bs = crate::ast_summary::assoc_bindings(b);
        // (as many bindings as `=` signs at the bound's own level: else one was not read)
        if bs.len() != b.matches('=').count() {
            eqs_read = false;
        }
        for (n, x) in bs {
            match resolve(&x) {
                Some(x) => eqs.push((n, x)),
                None => eqs_read = false,
            }
        }
    }
    Some(Pred { ty: t, tr, raw: b.to_string(), args, eqs, eqs_read, hr: None })
}

/// A where clause's bound on a type that is not a bare parameter, as predicates (pub for the driver)
pub fn preds_of(p: &Program, t: Ty, bounds: &[&str], gn: &[&str]) -> Vec<Pred> {
    bounds.iter().filter_map(|b| pred_of(p, t, b, gn)).collect()
}

/// Resolve the associated type owners in an impl's where predicates.
pub fn impl_where_preds(p: &Program, t: Ty, bounds: &[&str], gn: &[&str], header: &Summary) -> Vec<Pred> {
    bounds.iter().filter_map(|bound| pred_with_resolved_types(t, bound, |ty| {
        p.resolve_impl_bound_ty(ty, gn, &header.impl_generics, header.impl_self_ty.as_ref()).ok()
    })).collect()
}

/// Accept static type bounds and one independent lifetime of the future's self type.
fn future_static_bounds(p: &Program, summary: &Summary) -> Option<Vec<Ty>> {
    let Some(regions) = &summary.hdr_regions else { return Some(Vec::new()) };
    // A single lifetime used once in Self is independent of the other arguments.
    // This includes the anonymous lifetime in `impl Future for Next<'_, S>`.
    let independent_self = regions.lts.len() == 1 && regions.self_slots == [0] && regions.free.is_empty();
    if !regions.outlives.is_empty() || !regions.trait_lts.is_empty()
        || !independent_self && (!regions.lts.is_empty()
            || regions.self_slots.iter().any(|&slot| slot != crate::types::R_ELIDED_ADT))
    {
        return None;
    }
    regions.ty_outlives.iter().map(|(name, code)| {
        if *code != crate::types::R_STATIC {
            return None;
        }
        if let Some(index) = summary.impl_generics.iter().position(|(parameter, _)| parameter == name) {
            return Some(Ty::Param(index as u8));
        }
        // Preserve the declaring trait and its arguments on a projected
        // bound such as S::Future: 'static until the impl is instantiated.
        let (base, member) = name.split_once("::")?;
        let names: Vec<_> = summary.impl_generics.iter().map(|g| g.0.as_str()).collect();
        if !names.contains(&base) || member.contains("::") { return None; }
        let projection = TySyn::Assoc(Box::new(TySyn::Named(base.into())), member.into());
        let ty = p.resolve_impl_bound_ty(&projection, &names, &summary.impl_generics, summary.impl_self_ty.as_ref()).ok()?;
        matches!(ty, Ty::Assoc(_)).then_some(ty)
    }).collect()
}

struct Cx<'a> {
    db: &'a TraitDb,
    p: &'a Program,
    search: Search<'a>,
    steps: u32,
    /// a `Yes` is reported (E0119): nothing weakened may give one (clauses not `exact`, a literal's leniency, std's
    /// traits but where `implements` is exact)
    strict: bool,
    /// the placeholders are an impl's parameters, whose bounds are all its where clauses on them (the caller checked):
    /// their bounds are the whole environment, so a `No` of one holds
    rigid_env: bool,
    /// how deep normalization is nested (an associated type defined by another's)
    norm_depth: u32,
}

enum BindingOwner<'a> {
    Written(&'a str),
    Inherited(&'a str, Vec<Ty>),
}

impl BindingOwner<'_> {
    fn projection(&self, program: &Program, subject: Ty, member: &str) -> String {
        match self {
            Self::Written(trait_name) => format!("<{} as {trait_name}>::{member}", program.tn(subject)),
            Self::Inherited(trait_name, args) if args.is_empty() => {
                format!("<{} as {trait_name}>::{member}", program.tn(subject))
            }
            Self::Inherited(trait_name, args) => {
                let args = args.iter().map(|&ty| program.tn(ty)).collect::<Vec<_>>().join(", ");
                format!("<{} as {trait_name}<{args}>>::{member}", program.tn(subject))
            }
        }
    }
}

impl Cx<'_> {
    fn infer_nominal_bound_subject(&mut self, base: u32, name: &str, args: &[Ty], depth: u32) -> Option<Ty> {
        let p = self.p;
        if depth == 0 || self.steps >= 128 || args.iter().any(|&ty| !ground(p, ty, 0) || p.names_placeholder(ty, 0)) {
            return None;
        }
        self.steps += 1;
        let clauses = self.db.clauses.get(name)?;
        let (linear, nominal, open) = if clauses.len() > INDEX_IMPLS_AFTER
            && let Some(index) = self.db.nominal_impl_indexes(p).get(name)
        {
            (&[][..], index.by_base.get(&base).map_or(&[][..], Vec::as_slice), index.open.as_slice())
        } else {
            (clauses.as_slice(), &[][..], &[][..])
        };
        let mut found = None;
        for clause in linear.iter().chain(merge_sorted(nominal, open).map(|index| &clauses[index])) {
            if let Some(head) = clause.self_ty.and_then(|ty| head(p, ty)) && head != Head::Struct(base) {
                continue;
            }
            let written = clause.args.as_deref()?;
            // (an impl that leaves defaulted trait arguments out, `impl Tr<u32> for S` of
            // `trait Tr<A, B = u8>`, is compared with them filled in)
            let defaulted = clause.self_ty.and_then(|subject| self.defaulted_impl_args(name, subject, written, args.len()));
            let arguments = defaulted.as_deref().unwrap_or(written);
            if args.len() != arguments.len() {
                return None;
            }
            let mut substitutions = vec![None; clause.n];
            if !arguments.iter().zip(args).all(|(&formal, &actual)| mtch(p, formal, actual, &mut substitutions, false, 0)) {
                continue;
            }
            if !clause.where_ok {
                return None;
            }
            let mut checked;
            let clause = if clause.exact {
                self.infer_projection_parameters(clause, &mut substitutions);
                clause
            } else if clause.loose && p.is_tuple(base) && !self.db.user.contains("Iterator") {
                // A tuple implementation may be determined by a standard
                // Iterator::Item equality. Check every omitted binding
                // against the actual iterator before testing the rest.
                checked = clause.clone();
                let binding = |pred: &Pred| pred.raw.contains('=') && !self.db.user.contains(&pred.tr);
                for pred in clause.body.iter().filter(|pred| binding(pred)) {
                    let [(member, pattern)] = pred.eqs.as_slice() else { return None };
                    if pred.tr != "Iterator" || member != "Item" || !pred.eqs_read || pred.hr.is_some() { return None; }
                    let input = self.isubst(pred.ty, &substitutions, 0)?;
                    let item = self.std_iterator_item(input, "Iterator").or_else(|| {
                        // Filter and other standard adapters forward an Item projection.
                        let Ty::Struct(id) = input else { return None };
                        p.is_prelude_struct(id).then(|| p.assoc_of(input, "Item")).flatten()
                    })?;
                    if !p.match_ty_exact(*pattern, item, &mut substitutions)
                        || self.isubst(*pattern, &substitutions, 0)? != item
                    {
                        return None;
                    }
                    for other in &mut checked.body {
                        if matches!(other.ty, Ty::Assoc(a) if a.base == pred.ty && matches!(a.name.as_str(), "Item" | "#tr:Iterator:Item")) {
                            other.ty = item;
                        }
                    }
                }
                checked.body.retain(|pred| !binding(pred));
                &checked
            } else {
                return None;
            };
            let this = clause.self_ty?;
            if let Ty::Param(param) = this
                && substitutions.get(param as usize).is_some_and(Option::is_none)
            {
                let mut predicates = clause.body.iter().filter(|pred| {
                    pred.ty == this && pred.hr.is_none() && !pred.raw.contains('\'')
                        && pred.eqs_read && pred.eqs.is_empty() && self.db.user.contains(&pred.tr)
                });
                // An exact forwarding predicate can pick the instance of the same nominal receiver.
                // Confirm the whole clause after binding it, including any remaining predicates.
                let (Some(pred), None) = (predicates.next(), predicates.next()) else { return None };
                let args = pred.args.as_ref()?.iter().map(|&ty| self.isubst(ty, &substitutions, 0)).collect::<Option<Vec<_>>>()?;
                substitutions[param as usize] = Some(self.infer_nominal_bound_subject(base, &pred.tr, &args, depth - 1)?);
            }
            let subject = self.isubst(this, &substitutions, 0)?;
            let Ty::Struct(id) = subject else { continue };
            if p.base_of(id) != base {
                continue;
            }
            if !ground(p, subject, 0) || p.structs[id as usize].base.is_none() {
                return None;
            }
            match self.body(FUEL, clause, &substitutions) {
                Ans::No => continue,
                Ans::Overflow => return None,
                Ans::Yes => {}
            }
            if found.is_some_and(|ty| ty != subject) {
                return None;
            }
            found = Some(subject);
        }
        found
    }

    /// A concrete callable's signature determines arguments of a forwarded
    /// callable impl. Prove the impl's other predicates with those arguments.
    /// Capture checks stay conservative because inference does not lower the body.
    #[cold]
    fn forwarded_callable_args(&mut self, subject: Ty, tr: &str, args: &[Ty]) -> Option<Vec<Ty>> {
        let closure = match subject {
            Ty::Struct(sid) => Some((sid, self.p.closure_of_struct.get(&self.p.base_of(sid))?)),
            Ty::Fn(sig) if sig.implements_call_traits() && !self.p.fnptr_impls.iter().any(|(_, name)| name == tr) => None,
            _ => return None,
        };
        let clause = self.db.callable_blanket(tr, args.len())?;
        if !self.db.callable_signatures.contains_key(&clause.item) {
            return None;
        }
        let index = clause.body.iter().position(|pred| {
            Some(pred.ty) == clause.self_ty && matches!(pred.tr.as_str(), "Fn" | "FnMut" | "FnOnce")
        })?;
        let predicate = &clause.body[index];
        if Some(predicate.ty) != clause.self_ty || predicate.hr.is_some()
            || !predicate.eqs.is_empty() || predicate.raw.contains('\'')
        {
            return None;
        }
        if let Some((sid, closure)) = closure {
            let def = &self.p.closures[closure];
            match predicate.tr.as_str() {
                "FnOnce" => {},
                "FnMut" if def.captures.is_empty() || def.moved.iter().all(|&moved| moved)
                    && self.p.structs[sid as usize].fields.iter().all(|field| {
                        self.p.evaluate(field.1, "Copy") == crate::program::Certainty::Yes
                    }) => {},
                "Fn" if def.captures.is_empty() => {},
                _ => return None,
            }
        }
        let known: Vec<_> = args.iter().map(|&arg| ground(self.p, arg, 0).then_some(arg)).collect();
        let inferred = self.db.callable_receiver_trait_args(self.p, subject, tr, &known)?;
        if !args.iter().zip(&inferred).all(|(&given, &actual)| given == actual || self.p.fits_holes(given, actual, 0)) {
            return None;
        }
        if clause.body.len() > 1 {
            let mut solution = vec![None; clause.n];
            if !self.p.match_ty_exact(clause.self_ty?, subject, &mut solution)
                || !clause.args.as_ref()?.iter().zip(&inferred).all(|(&formal, &actual)| {
                    self.p.match_ty_exact(formal, actual, &mut solution)
                })
            {
                return None;
            }
            let mut remaining = clause.clone();
            remaining.body.remove(index);
            if self.body(FUEL, &remaining, &solution) != Ans::Yes {
                return None;
            }
        }
        Some(inferred)
    }

    fn cannot_be_future(t: Ty) -> bool {
        let plain = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str | Ty::Unit);
        plain(t) || matches!(t, Ty::Ref(_, i) if plain(*i))
    }

    /// Use signatures and built-in projections to solve parameters used only in impl predicates.
    #[cold]
    fn infer_builtin_bound(&self, trait_name: &str, clause: &Clause, pred: &Pred, subject: Ty, sol: &mut [Option<Ty>]) -> Ans {
        if pred.hr.is_some() || self.db.user.contains(&pred.tr) {
            return Ans::Overflow;
        }
        // Even when the output equality cannot be normalized, a
        // scalar or unit subject cannot implement std::future::Future.
        if pred.tr == "Future" && Self::cannot_be_future(subject) {
            return Ans::No;
        }
        let written_lifetimes = pred.raw.contains('\'');
        if !written_lifetimes && matches!(pred.tr.as_str(), "Fn" | "FnMut" | "FnOnce")
            && pred.args.is_none() && pred.eqs_read && pred.eqs.is_empty()
        {
            let formal = if Some(pred.ty) == clause.self_ty {
                self.db.callable_signatures.get(&clause.item).copied()
            } else {
                self.db.nominal_callable_bounds.get(trait_name).and_then(|items| items.get(&clause.item)).and_then(|bounds| {
                    let mut matching = bounds.iter().filter(|(i, _)| pred.ty == Ty::Param(*i));
                    let (Some((_, signature)), None) = (matching.next(), matching.next()) else { return None };
                    Some(*signature)
                })
            };
            let Some(formal) = formal else { return Ans::Overflow };
            let inferred;
            let (params, ret) = match subject {
                Ty::Fn(actual) if actual.implements_call_traits() => (actual.params.as_slice(), actual.ret),
                Ty::Fn(_) => return Ans::No,
                Ty::Struct(id) if self.p.is_closure(self.p.base_of(id)) && self.closure_has_call_trait(id, &pred.tr) => {
                    let Some((params, ret)) = self.p.callable_sig(subject) else { return Ans::Overflow };
                    inferred = params;
                    (inferred.as_slice(), ret)
                }
                _ => return Ans::Overflow,
            };
            if formal.params.len() != params.len() {
                return Ans::No;
            }
            // Types with borrowed inputs may need a higher-ranked signature comparison. Not where each input is a
            // parameter of the impl alone, `impl<I, O, F: FnMut(I) -> O> Parser<I, O> for F` of a closure
            // `|i: &[u8]| ..`: the signature instantiates it at the input's lifetime, as the trait's argument gives
            // it or not (cexpr's `numeric(|i| self.literal(i))` and `delimited(p("("), .., p(")"))` through nom)
            let open_inputs = {
                let mut seen = Vec::new();
                formal.params.iter().all(|&ty| matches!(ty, Ty::Param(g)
                    if (g as usize) < sol.len() && !seen.contains(&g) && { seen.push(g); true }))
            };
            if !open_inputs && params.iter().any(|&ty| !self.p.types_without_lifetimes(ty, 0) && !self.layout_boxed_error(ty)) {
                return Ans::Overflow;
            }
            return self.infer_builtin_types(
                formal.params.iter().copied().zip(params.iter().copied()).chain([(formal.ret, ret)]),
                sol,
            );
        }
        // For a nominal adapter, a separate impl parameter is the callback. Its concrete
        // signature can determine a request type that is absent from the impl's self type.
        if matches!(pred.tr.as_str(), "Fn" | "FnMut" | "FnOnce")
            && pred.args.is_none() && pred.eqs_read && pred.eqs.is_empty()
            && let Ty::Param(parameter) = pred.ty
            && let Some(bounds) = self.db.nominal_callable_bounds.get(trait_name).and_then(|items| items.get(&clause.item))
        {
            let mut signatures = bounds.iter().filter(|(index, _)| *index == parameter);
            let (Some((_, formal)), None) = (signatures.next(), signatures.next()) else { return Ans::Overflow };
            let call_trait_known = match subject {
                Ty::Fn(actual) => actual.implements_call_traits(),
                Ty::Struct(id) => self.p.closure_of_struct.get(&self.p.base_of(id))
                    .is_some_and(|closure| pred.tr == "FnOnce" || self.p.closures[closure].captures.is_empty()),
                _ => false,
            };
            if !call_trait_known {
                return Ans::Overflow;
            }
            let Some((params, ret)) = self.p.callable_sig(subject) else { return Ans::Overflow };
            if formal.params.len() != params.len() {
                return Ans::No;
            }
            if (written_lifetimes || params.iter().any(|&ty| !self.p.types_without_lifetimes(ty, 0) && !self.layout_boxed_error(ty)))
                && (trait_name != "Future" || !self.proves_ignored_future_inputs(pred, subject, &params, ret))
            {
                return Ans::Overflow;
            }
            return self.infer_builtin_types(formal.params.iter().copied().zip(params).chain([(formal.ret, ret)]), sol);
        }
        if !written_lifetimes && pred.tr == "Future" && pred.eqs_read && pred.args.as_ref().is_some_and(Vec::is_empty)
            && let [(name, formal)] = pred.eqs.as_slice()
            && name == "Output"
            && let Some(actual) = self.p.builtin_async_output(subject)
        {
            return self.infer_builtin_types(std::iter::once((*formal, actual)), sol);
        }
        Ans::Overflow
    }

    /// A closure can ignore a fresh borrow on each call. Its fixed output is then
    /// available to a Future adapter that projects through this callable bound.
    fn proves_ignored_future_inputs(&self, pred: &Pred, subject: Ty, params: &[Ty], ret: Ty) -> bool {
        if self.search.future_layout.is_none() || pred.tr != "FnOnce" || !self.p.types_without_lifetimes(ret, 0) {
            return false;
        }
        let Ty::Struct(id) = subject else { return false };
        let Some(closure) = self.p.closure_of_struct.get(&self.p.base_of(id)) else { return false };
        let ignored = self.p.closures[closure].ignored_inputs;
        ignored != 0 && params.iter().enumerate().all(|(index, &ty)| {
            self.p.types_without_lifetimes(ty, 0) || matches!(ty, Ty::Ref(..))
                && (ignored.checked_shr(index as u32).unwrap_or(0) & 1 != 0)
        }) && pred.raw.split('\'').skip(1).all(|part| {
            part.strip_prefix('_').is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
    }

    /// Whether a closure's type is known to implement the call trait from its captures alone (inference does not
    /// lower its body): FnOnce always; FnMut when each capture it holds by value is Copy, so that none is consumed;
    /// Fn when, besides, none is assigned or borrowed mutably
    fn closure_has_call_trait(&self, sid: u32, tr: &str) -> bool {
        if tr == "FnOnce" {
            return true;
        }
        let Some(closure) = self.p.closure_of_struct.get(&self.p.base_of(sid)) else { return false };
        let Some(def) = self.p.closures.get(closure) else { return false };
        // (the closure an `impl FnMut(I) -> ..` result is, its fn's trailing closure (the summary's result type): the
        // bound says, whatever it holds by value (nom's `delimited(..)` in an `alt((..))`))
        if matches!(self.p.sigs.get(def.parent as usize).map(|sig| sig.ret), Some(Ty::Struct(ret)) if self.p.base_of(ret) == def.sid)
            && self.p.opaque_binds.get(&def.parent).is_some_and(|bounds| bounds.iter().any(|(bound, _)| bound == tr || bound == "Fn"))
        {
            return true;
        }
        let fields = &self.p.structs[sid as usize].fields;
        let copies = def.moved.len() == def.captures.len() && def.moved.iter().enumerate().all(|(i, &moved)| {
            !moved || fields.get(i).is_some_and(|field| self.p.evaluate(field.1, "Copy") == crate::program::Certainty::Yes)
        });
        match tr {
            "FnMut" => copies,
            "Fn" => copies && def.mutated.iter().all(|&mutated| !mutated),
            _ => false,
        }
    }

    fn infer_builtin_types(&self, mut pairs: impl Iterator<Item = (Ty, Ty)> + Clone, sol: &mut [Option<Ty>]) -> Ans {
        let mut inferred = sol.to_vec();
        if !pairs.clone().all(|(formal, actual)| mtch(self.p, formal, actual, &mut inferred, false, 0)) {
            return Ans::No;
        }
        if !pairs.all(|(formal, actual)| self.isubst(formal, &inferred, 0) == Some(actual)) {
            return Ans::Overflow;
        }
        sol.copy_from_slice(&inferred);
        Ans::Yes
    }

    fn placeholder_trait_arguments(&self, id: u32, subject: Ty, name: &str, args: &[Ty]) -> Option<Vec<Ty>> {
        let (owner, _) = self.p.placeholder_owner(id)?;
        let generics = &self.p.sigs[owner as usize].generics;
        let names: Vec<_> = generics.iter().map(|(name, _)| name.as_str()).collect();
        let values: Vec<_> = generics.iter().enumerate().map(|(i, (name, bounds))| {
            Ty::Struct(self.p.placeholder(owner, i as u32, name, bounds))
        }).collect();
        let mut answer = None;
        for bound in self.p.structs[id as usize].placeholder.as_ref()? {
            if !self.p.bound_implies(bound, &[name], false, 0) {
                continue;
            }
            if trait_name(bound) != name || bound.contains('\'') {
                return None;
            }
            let (_, written) = crate::ast_summary::bound_args(bound)?;
            let mut given: Vec<_> = written.iter().map(|arg| {
                let ty = self.p.resolve_g(arg, &names).ok()?;
                Some(self.p.subst(ty, &values))
            }).collect::<Option<_>>()?;
            self.p.fill_trait_type_defaults(name, subject, &mut given).ok()?;
            if given.len() != args.len() || given.iter().any(|&ty| !ground(self.p, ty, 0)) {
                return None;
            }
            if !args.iter().zip(&given).all(|(&wanted, &ty)| wanted == ty || self.p.fits_holes(wanted, ty, 0)) {
                continue;
            }
            if answer.as_ref().is_some_and(|other| *other != given) {
                return None;
            }
            answer = Some(given);
        }
        answer
    }

    fn infer_bound_args(
        &mut self, subject: Ty, name: &str, args: &[Ty], depth: u32, assumed_trait: Option<(Ty, &str, &[Ty])>,
        async_no_suspend: bool,
    ) -> Result<Option<Vec<Ty>>, ()> {
        if depth == 0 || !ground(self.p, subject, 0) || self.steps >= 128 {
            return Err(());
        }
        self.steps += 1;
        if let Ty::Struct(id) = subject
            && let Some(bounds) = &self.p.structs[id as usize].placeholder
            && bounds.iter().any(|bound| self.p.bound_implies(bound, &[name], false, 0))
        {
            // A rigid receiver gets its written arguments from the caller.
            // Without a unique compatible bound, do not guess from impls.
            return self.placeholder_trait_arguments(id, subject, name, args).map(Some).ok_or(());
        }
        let mut found = if let Ty::Dyn(text) = subject
            // The object text can retain a lifetime after losing its binder. Only
            // infer from it when its written regions cannot require instantiation.
            && (!text.contains('\'') || crate::parse::tokenize(text).is_ok_and(|tokens| {
                !tokens.iter().any(|token| token.kind == crate::parse::TokKind::Lifetime && token.text != "'static")
            }))
        {
            self.p.object_trait_reference(subject, text, name)?.map(|(arguments, _)| arguments).filter(|arguments| {
                arguments.len() == args.len() && args.iter().zip(arguments).all(|(&given, &actual)| {
                    given == actual || self.p.fits_holes(given, actual, 0)
                })
            })
        } else {
            None
        };
        let Some(clauses) = self.db.clauses.get(name) else { return Ok(found) };
        for clause in clauses {
            if self.db.callable_signatures.contains_key(&clause.item) && self.never_callable(subject) {
                continue;
            }
            let mut sol = vec![None; clause.n];
            if !mtch(self.p, clause.self_ty.ok_or(())?, subject, &mut sol, false, 0) {
                continue;
            }
            // An omitted trailing argument belongs to the impl's namespace, just
            // like its written arguments. Expand it before matching the goal's holes.
            let written = clause.args.as_deref().ok_or(())?;
            let defaulted = self.defaulted_impl_args(name, clause.self_ty.ok_or(())?, written, args.len());
            let head = defaulted.as_deref().unwrap_or(written);
            if head.len() != args.len() || !head.iter().zip(args).all(|(&formal, &actual)| {
                !ground(self.p, actual, 0) || mtch(self.p, formal, actual, &mut sol, false, 0)
            }) {
                continue;
            }
            let mut shapes = sol.clone();
            if !head.iter().zip(args).all(|(&formal, &actual)| constrain_open_arg(self.p, formal, actual, &mut shapes)) {
                continue;
            }
            for (value, shape) in sol.iter_mut().zip(&shapes) {
                if let Some(ty) = shape.filter(|&t| ground(self.p, t, 0)) {
                    *value = Some(ty);
                }
            }
            if !(clause.exact || clause.loose) || !clause.where_ok {
                return Err(());
            }

            self.infer_projection_parameters(clause, &mut sol);
            let mut excluded = false;
            let mut discharged = Vec::new();
            let mut builtin = false;
            let mut callable_output = None;
            // One component of a tuple can fix a parameter needed to
            // select another's impl. Retry an ambiguous predicate only
            // after another predicate has bound a new parameter.
            let mut pending = std::collections::VecDeque::new();
            let mut order = 0..clause.body.len();
            loop {
                let index = if let Some(i) = order.next() {
                    i
                } else if let Some((i, known)) = pending.pop_front() {
                    if sol.iter().flatten().count() <= known {
                        return Err(());
                    }
                    i
                } else {
                    break;
                };
                let pred = &clause.body[index];
                // Ground predicates can rule out an otherwise matching candidate.
                let Some(subject) = self.isubst(pred.ty, &sol, 0) else { continue };
                if matches!(pred.tr.as_str(), "Fn" | "FnMut" | "FnOnce" | "Future") {
                    match self.infer_builtin_bound(name, clause, pred, subject, &mut sol) {
                        Ans::Yes => {
                            builtin = true;
                            if pred.tr != "Future" && async_no_suspend
                                && let Some(formal) = self.db.callable_signatures.get(&clause.item)
                            {
                                callable_output = Some((formal.ret, subject));
                            }
                            discharged.push(index);
                            continue;
                        }
                        Ans::No => {
                            excluded = true;
                            break;
                        }
                        Ans::Overflow => {}
                    }
                }
                let Some(formals) = pred.args.as_ref() else { continue };
                let partial: Vec<_> = sol.iter().zip(&shapes)
                    .map(|(value, shape)| value.or(*shape).unwrap_or(Ty::Param(crate::program::HOLE)))
                    .collect();
                let mut actual: Vec<_> = formals.iter().map(|&t| self.p.subst(t, &partial)).collect();
                self.p.fill_trait_type_defaults(&pred.tr, subject, &mut actual).map_err(|_| ())?;
                if pred.eqs_read && pred.eqs.is_empty() && pred.hr.is_none() {
                    if let Some((given_subject, given_trait, given_args)) = assumed_trait
                        && given_subject == subject && given_trait == pred.tr
                        && given_args.len() == formals.len()
                        && given_args.iter().all(|&ty| ground(self.p, ty, 0))
                        && actual.iter().zip(given_args).all(|(&wanted, &given)| wanted == given || self.p.fits_holes(wanted, given, 0))
                    {
                        let mut inferred = sol.clone();
                        if formals.iter().zip(given_args).all(|(&formal, &given)| mtch(self.p, formal, given, &mut inferred, false, 0)) {
                            sol = inferred;
                            discharged.push(index);
                            continue;
                        }
                    }
                    if self.db.has_callable_signatures()
                        && let Some(inferred) = self.forwarded_callable_args(subject, &pred.tr, &actual)
                    {
                        if !formals.iter().zip(inferred).all(|(&formal, actual)| mtch(self.p, formal, actual, &mut sol, false, 0)) {
                            excluded = true;
                            break;
                        }
                        discharged.push(index);
                        continue;
                    }
                }
                if actual.iter().all(|&t| ground(self.p, t, 0)) {
                    let mut bound = pred.clone();
                    bound.ty = subject;
                    bound.args = Some(actual.clone());
                    bound.eqs.clear();
                    let result = self.solve_pred(FUEL, &bound);
                    // A function item or a closure cannot be converted to an unrelated
                    // local type by the identity From impl. Keep any explicit impl.
                    if result == Ans::Overflow && pred.tr == "From" && !self.db.user.contains("From")
                        && let [source] = actual.as_slice()
                        && matches!(subject, Ty::Struct(sid) if !self.p.is_prelude_struct(sid))
                        && (matches!(source, Ty::Fn(_)) || matches!(source, Ty::Struct(sid) if self.p.is_closure(self.p.base_of(*sid))))
                        && subject != *source
                        && !self.p.impl_targs.get("From").into_iter().flatten().any(|(target, args, n)| {
                            let mut bindings = vec![None; *n];
                            self.p.match_ty(*target, subject, &mut bindings)
                                && args.first().is_none_or(|&input| self.p.match_ty(input, *source, &mut bindings))
                        })
                    {
                        excluded = true;
                        break;
                    }
                    if result == Ans::No {
                        excluded = true;
                        break;
                    }
                    // (one the solver cannot decide, a closure's through a callable blanket impl: the impl's own
                    // inference, which compares the closure's signature, at the arguments the others gave. nom's
                    // `alt((|i| self.numeric_expr(i), delimited(..), |i| self.concat_str(i), ..))` (cexpr), whose
                    // first elements give I, O and E)
                    if result == Ans::Overflow && pred.eqs_read && pred.eqs.is_empty() && pred.hr.is_none()
                        && self.infer_bound_args(subject, &pred.tr, &actual, depth - 1, assumed_trait, false)
                            .ok().flatten().is_some_and(|inferred| inferred == actual)
                    {
                        discharged.push(index);
                    }
                } else {
                    let inferred = match self.infer_bound_args(subject, &pred.tr, &actual, depth - 1, assumed_trait, false) {
                        Ok(Some(inferred)) => inferred,
                        Ok(None) => {
                            excluded = true;
                            break;
                        }
                        Err(()) if order.len() > 0 || !pending.is_empty() => {
                            pending.push_back((index, sol.iter().flatten().count()));
                            continue;
                        }
                        Err(()) => return Err(()),
                    };
                    if !formals.iter().zip(inferred).all(|(&formal, actual)| mtch(self.p, formal, actual, &mut sol, false, 0)) {
                        excluded = true;
                        break;
                    }
                    if pred.eqs_read && pred.eqs.is_empty() && pred.hr.is_none() {
                        discharged.push(index);
                    }
                }
            }
            if excluded {
                continue;
            }
            // A loose head is usable once all of its standard projection equalities are proved.
            if clause.loose && clause.body.iter().enumerate().any(|(index, pred)| {
                !self.db.user.contains(&pred.tr) && pred.raw.contains('=') && !discharged.contains(&index)
            }) {
                return Err(());
            }
            if builtin {
                // An erased async future stores no capture information in its type. Use the actual
                // item's inputs only when its body is known to have no suspension points.
                for (index, pred) in clause.body.iter().enumerate().filter(|(_, pred)| {
                    matches!(pred.tr.as_str(), "Send" | "Sync" | "Unpin") && pred.raw.trim() == pred.tr
                        && !self.db.user.contains(&pred.tr)
                }) {
                    if discharged.contains(&index) || !self.isubst(pred.ty, &sol, 0).is_some_and(|ty| self.p.builtin_async_output(ty).is_some()) {
                        continue;
                    }
                    if pred.tr == "Unpin" {
                        excluded = true;
                        break;
                    }
                    let Some((_, actual)) = callable_output.filter(|(formal, _)| *formal == pred.ty) else {
                        return Err(());
                    };
                    let (mut inputs, _) = self.p.callable_sig(actual).ok_or(())?;
                    // (and a closure's captures, which are all else its async block can move in: `move || async move
                    // { n }`. A reference capture is its `&T`, Send where T is Sync)
                    if let Ty::Struct(closure) = actual && self.p.closure_of_struct.contains_key(&self.p.base_of(closure)) {
                        inputs.extend(self.p.structs[closure as usize].fields.iter().map(|field| field.1));
                    }
                    for parameter in inputs {
                        match self.auto_goal(parameter, &pred.tr, &[]) {
                            Ans::Yes => {}
                            Ans::No => excluded = true,
                            Ans::Overflow => return Err(()),
                        }
                    }
                    discharged.push(index);
                }
                discharged.sort_unstable();
                if excluded {
                    continue;
                }
            }
            self.infer_projection_parameters(clause, &mut sol);
            // Keep the caller's spelling for a matched trait object. In
            // particular, substituting R in FnMut() -> R may produce an
            // explicit unit return where the caller omitted it.
            let concrete = head.iter().zip(args).map(|(&t, &given)| {
                if matches!((t, given), (Ty::Dyn(_), Ty::Dyn(_))) && ground(self.p, given, 0)
                    && self.p.same_dyn_alias_type(self.p.partial_subst(t, &sol), given)
                {
                    return Some(given);
                }
                self.isubst(t, &sol, 0)
            }).collect::<Option<Vec<_>>>().ok_or(())?;
            if !args.iter().zip(&concrete).all(|(&given, &actual)| given == actual || self.p.fits_holes(given, actual, 0)) {
                continue;
            }
            let remaining = if discharged.is_empty() {
                std::borrow::Cow::Borrowed(clause)
            } else {
                let mut remaining = clause.clone();
                discharged.sort_unstable();
                for index in discharged.into_iter().rev() {
                    remaining.body.remove(index);
                }
                std::borrow::Cow::Owned(remaining)
            };
            match self.body(FUEL, &remaining, &sol) {
                Ans::No => continue,
                // (an impl whose only undecided predicates are standard ones the solver does not model, `&str:
                // ToString` through std's `impl<T: Display + ?Sized> ToString for T`: still a candidate, as rustc's
                // winnowing keeps one whose nested obligations are ambiguous and selects it when no other is left.
                // Any other: no guess)
                Ans::Overflow if !self.undecided_only_standard(&remaining, &sol) => return Err(()),
                Ans::Overflow | Ans::Yes => {}
            }
            if found.as_ref().is_some_and(|answer| *answer != concrete) {
                return Err(());
            }
            found = Some(concrete);
        }
        Ok(found)
    }

    fn solve(&mut self, fuel: u32, t: Ty, tr: &str, raw: &str, args: Option<&[Ty]>) -> Ans {
        self.steps += 1;
        if fuel == 0 || self.steps > BUDGET {
            return Ans::Overflow;
        }
        // (a goal that is not ground: a parameter, an associated type not normalized)
        if !ground(self.p, t, 0) || args.is_some_and(|a| a.iter().any(|&x| !ground(self.p, x, 0))) {
            return Ans::Overflow;
        }
        if let Some(caller) = self.search.caller {
            if !self.db.user.contains(tr) {
                return if self.std_lacks(fuel, t, tr, args) { Ans::No } else { Ans::Overflow };
            }
            if self.left_open(caller, t, tr)
                || matches!(t, Ty::Struct(sid) if self.p.structs[sid as usize].placeholder.as_ref().is_some_and(|bounds| self.bounds_may_give(caller, t, tr, args, bounds)))
            {
                return Ans::Overflow;
            }
        }
        if matches!(tr, "Send" | "Sync") && raw.trim() == tr {
            return self.auto_goal(t, tr, &[]);
        }
        if tr == "Unpin" && !self.db.user.contains(tr) && raw.path_tail().is_some_and(|tail| tail.trim() == tr) {
            if self.search.future_layout.is_some() {
                return if self.proves_layout_unpin(fuel, t) { Ans::Yes } else { Ans::Overflow };
            }
            // (and of a strict search, where what `implements` says of a generic type's instance is only a hint: a type
            // Unpin by its fields, or by the program's impl whose where clauses hold, pin-project-lite's `impl<'__pin, T>
            // Unpin for TokioIo<T> where PinnedFieldsOf<__Origin<'__pin, T>>: Unpin` of hyper-util's `TokioIo<TcpStream>`)
            if self.strict && self.proves_layout_unpin(fuel, t) {
                return Ans::Yes;
            }
        }
        let standard_as_ref = tr == "AsRef" && !self.db.user.contains(tr);
        if standard_as_ref && let Some([want]) = args {
            let mut source = t;
            while let Ty::Ref(_, inner) = source {
                source = *inner;
            }
            if matches!(source, Ty::Box(inner) if inner == want) {
                return Ans::Yes;
            }
            let element = standard_as_ref_slice_element(self.p, source);
            if let (Ty::Slice(want), Some(element)) = (want, element) {
                return if element == **want { Ans::Yes } else { Ans::No };
            }
            if *want == Ty::Str && (source == Ty::Str || matches!(source, Ty::Struct(s)
                if matches!(prelude_struct_name(self.p, s), "String" | "__CowStr")))
            {
                return Ans::Yes;
            }
        }
        let explicit_as_ref = standard_as_ref && self.db.clauses.contains_key(tr);
        let borrow_query = match args {
            Some([query]) if matches!(tr, "Borrow" | "BorrowMut") && !self.db.user.contains(tr) => Some(*query),
            _ => None,
        };
        if let Some(query) = borrow_query
            && (t == query || if tr == "Borrow" { standard_borrows(self.p, t, query) } else { standard_borrows_mutably(self.p, t, query) })
        {
            return Ans::Yes;
        }
        let layout_marker = (self.search.region_free || self.norm_depth > 0 && self.search.expand_trait_defaults && tr == "Clone")
            && matches!(tr, "Clone" | "Default") && !self.db.user.contains(tr)
            && args.is_none_or(<[Ty]>::is_empty);
        if layout_marker && tr == "Clone" && let Ty::Array(item, _) = t {
            return self.solve(fuel - 1, *item, tr, tr, Some(&[]));
        }
        if layout_marker && tr == "Clone" && let Ty::Struct(sid) = t
            && let [inner] = self.p.structs[sid as usize].args.as_slice()
        {
            match prelude_struct_name(self.p, sid) {
                "Arc" | "Rc" => return Ans::Yes,
                "Option" | "Vec" => return self.solve(fuel - 1, *inner, tr, tr, Some(&[])),
                _ => {}
            }
        }
        if layout_marker && tr == "Clone" && let Ty::Struct(sid) = t
            && let Some(derives) = self.p.derived.get(&self.p.base_of(sid))
            && derives.iter().any(|derive| derive == "Clone")
        {
            let program = self.p;
            let shape = &program.structs[sid as usize];
            let definition = &program.structs[program.base_of(sid) as usize];
            let members = definition.fields.iter().chain(definition.variants.iter().flat_map(|variant| &variant.fields));
            let mut answer = Ans::Yes;
            for ty in shape.args.iter().copied().chain(members.map(|field| program.subst(field.1, &shape.args))) {
                answer = answer.and(self.solve(fuel - 1, ty, tr, tr, Some(&[])));
                if answer == Ans::No {
                    break;
                }
            }
            return answer;
        }
        // A closure created in a generic function also carries type arguments.
        // Its Clone implementation depends on captures, not on explicit impls.
        if layout_marker && tr == "Clone" && matches!(t, Ty::Struct(id) if self.p.is_closure(self.p.base_of(id)))
            && self.structural_clone(t, 0)
        {
            return Ans::Yes;
        }
        let explicit_layout_marker = layout_marker && self.db.clauses.contains_key(tr)
            && matches!(t, Ty::Struct(sid) if !self.p.structs[sid as usize].args.is_empty());
        if borrow_query.is_none() && !explicit_as_ref && !explicit_layout_marker && !self.db.user.contains(tr) {
            if self.strict && matches!(tr, "From" | "Into") && let Some([other]) = args {
                let (source, target) = if tr == "Into" { (t, *other) } else { (*other, t) };
                if !self.db.user.contains("From") && self.standard_from(fuel - 1, source, target) {
                    return Ans::Yes;
                }
            }
            // (`P: From<Raw>` of a struct of the program's without that impl)
            if tr == "From" && let Some([source]) = args
                && self.concrete(t) && self.concrete(*source) && self.p.from_absent(*source, t, false)
            {
                return Ans::No;
            }
            if let Some(bs) = self.rigid_bounds(t) {
                // (an impl's parameter: a std trait only by its bounds)
                let iterator_trait = iterator_supertraits(tr).is_some();
                // std also supplies `impl<I: Iterator> IntoIterator for I`.
                let from_iterator = tr == "IntoIterator"
                    && !raw.contains('<')
                    && !self.db.user.contains("Iterator")
                    && bs.iter().any(|b| self.p.bound_implies(b, &["Iterator"], false, 0));
                return if from_iterator || bs.iter().any(|b| self.p.bound_implies(b, &[tr], !iterator_trait, 0)) || self.p.implements(t, raw) {
                    Ans::Yes
                } else if (iterator_trait || STD_EXACT.contains(&tr))
                    && !raw.contains('<')
                    && bs.iter().all(|b| {
                        self.known(b) || iterator_trait && {
                            // An associated type binding further constrains the
                            // iterator without implying any additional trait.
                            let name = trait_name(b);
                            iterator_supertraits(name).is_some() && !self.db.user.contains(name)
                        }
                    })
                {
                    Ans::No
                } else {
                    Ans::Overflow
                };
            }
            return self.std_goal(t, tr, raw);
        }
        // (the environment: a placeholder's own bounds, the traits a trait object names, through their supertraits)
        let mut rigid = borrow_query.is_some_and(|query| self.p.names_placeholder(t, 0) || self.p.names_placeholder(query, 0));
        if let Ty::Struct(sid) = t && self.search.caller.is_none() {
            if let Some(bs) = &self.p.structs[sid as usize].placeholder {
                if let Some((assumed, complete)) = self.assumed_trait_arguments(t, tr, args, bs) {
                    if assumed {
                        return Ans::Yes;
                    }
                    rigid |= !complete;
                } else if self.strict && self.rigid_env {
                    if bs.iter().any(|b| self.p.bound_implies(b, &[tr], false, 0)) {
                        // A matching trait name is enough for a marker trait. Keep
                        // parameterized supertraits open until their arguments are proved.
                        return if args.is_none_or(|a| a.is_empty())
                            && self.db.clauses.get(tr).is_none_or(|clauses| clauses.iter().all(|clause| clause.args.as_ref().is_some_and(Vec::is_empty)))
                        {
                            Ans::Yes
                        } else {
                            Ans::Overflow
                        };
                    }
                    rigid |= !(self.rigid_env && bs.iter().all(|b| {
                        self.known(b) || self.known_associated_bindings(t, b) || self.closure_bound_for_user_trait(b, tr) || self.plain_user_bound(b, tr)
                    }));
                } else if bs.iter().any(|b| self.p.bound_implies(b, &[tr], self.rigid_env, 0)) {
                    return if self.strict { Ans::Overflow } else { Ans::Yes };
                } else {
                    rigid |= !(self.rigid_env && bs.iter().all(|b| self.known(b) || self.closure_bound_for_user_trait(b, tr)));
                }
            }
        }
        if let Ty::Dyn(d) = t {
            // (`dyn Tr<A = T>` is well formed only when T has the bounds Tr puts on A: `dyn X<Y = str>` with `type Y:
            // Clone` is no X)
            for part in d.split('+') {
                let part = part.trim();
                // (`dyn for<'x> X<'x, F = i32>`: the binder is not the trait)
                let part = match part.strip_prefix("for") {
                    Some(r) if r.trim_start().starts_with('<') => r[r.find('>').map_or(0, |i| i + 1)..].trim(),
                    _ => part,
                };
                let pn = part.split('<').next().unwrap_or(part).trim();
                if pn.path_tail() != Some(tr) || !part.contains('=') {
                    continue;
                }
                for (n, x) in crate::ast_summary::assoc_bindings(part) {
                    let Ok(x) = self.p.resolve_g(&x, &[]) else { continue };
                    for b in self.p.assoc_bounds_of(tr, &n).cloned().unwrap_or_default() {
                        if let Some(pr) = pred_of(self.p, x, &b, &[]) {
                            if self.solve_pred(fuel - 1, &pr) == Ans::No {
                                return Ans::No;
                            }
                        }
                    }
                }
            }
            if d.split('+').any(|b| if self.strict { b.trim() == tr } else { self.p.bound_implies(b.trim(), &[tr], false, 0) }) {
                return Ans::Yes;
            }
            rigid = true;
        }
        // (an inductive cycle: this goal is being proved above. Only for a goal whose arguments are known: one
        // whose are not stands for any of them, and the cut that makes the stack sound is of one goal)
        let Some((name, cs)) = self.db.clauses.get_key_value(tr) else {
            return if rigid { Ans::Overflow } else { Ans::No };
        };
        let cycle_cuts = self.search.cycle_cuts;
        if let Some(a) = args {
            if self.search.stack.iter().any(|(ty, tr, args)| *ty == t && *tr == name && args == a) {
                self.search.cycle_cuts += 1;
                return Ans::No;
            }
            let key = (t, name.as_str(), a.to_vec());
            if !self.search.completed.is_empty()
                && let Some(&(cached_fuel, answer)) = self.search.completed.get(&key)
                && cached_fuel == fuel
            {
                return answer;
            }
            self.search.stack.push(key);
        }
        let (candidates, nominal, open) = if let Ty::Struct(sid) = t
            && cs.len() > INDEX_IMPLS_AFTER
            && let Some(index) = self.db.nominal_impl_indexes(self.p).get(tr)
        {
            // Open heads may match any self type. Merge them with the nominal
            // matches in source order so the search budget sees the same order.
            (&[][..], index.by_base.get(&self.p.base_of(sid)).map_or(&[][..], Vec::as_slice), index.open.as_slice())
        } else {
            (cs.as_slice(), &[][..], &[][..])
        };
        let mut r = Ans::No;
        let heads = std::mem::take(&mut self.search.heads);
        for c in candidates.iter().chain(merge_sorted(nominal, open).map(|index| &cs[index])) {
            r = r.or(self.candidate(fuel, c, t, tr, args));
            if r == Ans::Yes {
                break;
            }
        }
        // (the goal rustc names: the where clause of the only impl there is for t, else the goal itself)
        if self.search.caller.is_some() && r == Ans::No && (self.search.heads != 1 || self.search.leaf.is_none()) {
            self.search.leaf = Some((t, raw.to_string()));
        }
        self.search.heads = heads;
        if explicit_as_ref && r != Ans::Yes {
            if let Ty::Ref(_, inner) = t {
                r = r.or(self.solve(fuel - 1, *inner, tr, raw, args));
            }
            if r != Ans::Yes {
                r = r.or(self.std_goal(t, tr, raw));
            }
        }
        // (a placeholder or a trait object may hold the trait through bounds zustc does not read: a where clause on
        // an associated type, a supertrait with arguments)
        if rigid && r == Ans::No {
            r = Ans::Overflow;
        }
        if args.is_some() {
            let key = self.search.stack.pop().expect("the current goal was pushed");
            // A cycle answer depends on the stack leading to it. A sibling can prove the
            // same goal via a different candidate, so neither that answer nor its callers
            // may enter the table. Ambiguity and exhausted fuel likewise remain local.
            if self.steps >= MEMOIZE_AFTER && r != Ans::Overflow && self.search.cycle_cuts == cycle_cuts {
                self.search.completed.insert(key, (fuel, r));
            }
        }
        r
    }

    /// One impl as a candidate for the goal (`candidate` of the model)
    fn candidate(&mut self, fuel: u32, c: &Clause, t: Ty, tr: &str, args: Option<&[Ty]>) -> Ans {
        let mut sol: Vec<Option<Ty>> = vec![None; c.n];
        let lenient = !self.strict && !EXPLICIT_ARGS.with(|e| e.get());
        // Different concrete representations are possible, but none is a
        // bare rigid parameter. Treating the impl as a blanket would make
        // an unrelated opaque return type a possible method receiver.
        if c.specialized_self && self.rigid_bounds(t).is_some() {
            return Ans::No;
        }
        if let Some(st) = c.self_ty {
            if !mtch(self.p, st, t, &mut sol, lenient, 0) {
                return Ans::No;
            }
        }
        // (a parameter of a program's impl for a pointer to it that is not `?Sized` is no unsized type: `impl<T: Tr> Tr
        // for Arc<T>` is no `Arc<dyn Tr>`'s, E0277 of `f(&a)` for `fn f<X: Tr>`, as rustc's. Not of a blanket impl's
        // `T`, which a method's lookup can take to be the referent of the receiver, `y.use_ref()` of a `y: &[isize]`)
        if sol.iter().any(|s| matches!(s, Some(Ty::Dyn(_) | Ty::Slice(_) | Ty::Str)))
            && let Some(k) = c.self_ty.and_then(|st| self.p.pointer_param(st))
            && matches!(sol.get(k), Some(Some(Ty::Dyn(_) | Ty::Slice(_) | Ty::Str)))
            && (k >= 64 || c.maybe_unsized & 1 << k == 0)
            && (c.item as u32) < self.p.std_items_from
        {
            return Ans::No;
        }
        // (arguments not matched (not read, or not as many): any. Then a `Yes` is a weakened one)
        let exact_layout = self.search.future_layout.is_some() && self.db.has_only_future_output_equalities(c);
        let mut weak = !(c.exact || exact_layout) || !c.where_ok;
        let head = c.args.as_deref();
        // Keep written impl arguments in the database. Some queries identify
        // the defining impl by that exact spelling.
        let defaults = if self.search.expand_trait_defaults
            && let (Some(subject), Some(written), Some(goal)) = (c.self_ty, head, args)
        {
            self.defaulted_impl_args(tr, subject, written, goal.len())
        } else {
            None
        };
        match (defaults.as_deref().or(head), args) {
            (Some(ha), Some(ga)) if ha.len() == ga.len() => {
                for (&h, &g) in ha.iter().zip(ga) {
                    if !mtch(self.p, h, g, &mut sol, lenient, 0) {
                        return Ans::No;
                    }
                }
            }
            (Some(ha), None) if ha.is_empty() => {}
            _ => weak = true,
        }
        self.search.heads += 1;
        self.infer_projection_parameters(c, &mut sol);
        // A concrete function pointer can rule out a receiver's Fn
        // predicate even if another predicate on the impl is unknown.
        if matches!(t, Ty::Fn(_)) && !weak
            && self.db.callable_signatures.contains_key(&c.item)
            && let Some(pred) = c.body.iter().find(|pred| Some(pred.ty) == c.self_ty
                && matches!(pred.tr.as_str(), "Fn" | "FnMut" | "FnOnce"))
            && self.infer_builtin_bound(tr, c, pred, t, &mut sol) == Ans::No
        {
            return Ans::No;
        }
        if self.norm_depth > 0 && self.search.region_free && args.is_none_or(<[Ty]>::is_empty)
            && self.future_projection_value(t, tr, "Ok").is_some()
        {
            return Ans::Yes;
        }
        // Projection normalization can require a forwarded callable predicate
        // whose signature determines an impl parameter absent from its head.
        if self.norm_depth > 0 && !weak && sol.contains(&None)
            && self.db.nominal_callable_bounds.get(tr).is_some_and(|bounds| bounds.contains_key(&c.item))
        {
            return self.prove_projection_body(fuel, Some(tr), c, &mut sol);
        }
        let mut r = Ans::Overflow;
        if self.norm_depth > 0 && !weak
            && let [predicate] = c.body.as_slice()
            && self.db.callable_signatures.contains_key(&c.item)
            && Some(predicate.ty) == c.self_ty
        {
            r = self.infer_builtin_bound(tr, c, predicate, t, &mut sol);
        }
        if r == Ans::Overflow {
            r = self.body(fuel, c, &sol);
        }
        if self.strict && weak && r == Ans::Yes {
            return Ans::Overflow;
        }
        r
    }

    /// Whether each predicate of the clause that body does not prove is one of a standard trait (not the program's)
    /// whose subject and arguments the solution gives, and none is disproved: body's Overflow only for what the
    /// solver does not model, not for a predicate it cannot even state or a trait of the program's. Not an auto
    /// trait's, which hangs on what a type hides (a closure's captures, an async body's state across an await)
    #[cold]
    fn undecided_only_standard(&mut self, c: &Clause, sol: &[Option<Ty>]) -> bool {
        c.body.iter().all(|w| {
            let one = Clause { body: vec![w.clone()], ..c.clone() };
            match self.body(FUEL, &one, sol) {
                Ans::Yes => true,
                Ans::No => false,
                Ans::Overflow => !self.db.user.contains(&w.tr)
                    && !matches!(w.tr.as_str(), "Send" | "Sync" | "Unpin" | "UnwindSafe" | "RefUnwindSafe")
                    && self.isubst(w.ty, sol, 0).is_some()
                    && w.args.iter().flatten().all(|&ty| self.isubst(ty, sol, 0).is_some())
                    && w.eqs.iter().all(|&(_, ty)| self.isubst(ty, sol, 0).is_some()),
            }
        })
    }

    /// The where clauses of a candidate under what matching its head found
    fn body(&mut self, fuel: u32, c: &Clause, sol: &[Option<Ty>]) -> Ans {
        if self.search.region_free && !self.can_prove_layout_regions(c, sol) {
            return Ans::Overflow;
        }
        let mut r = Ans::Yes;
        for w in &c.body {
            // (the where clause under what the head bound, its associated types normalized: not ground when it names
            // a parameter the head does not bind, or a projection the solver cannot normalize)
            let Some(wt) = self.isubst(w.ty, sol, 0) else {
                if self.rigid_env && self.rigid_assoc_lacks(w, sol) {
                    return Ans::No;
                }
                return Ans::Overflow;
            };
            let mut wp = w.clone();
            wp.ty = wt;
            if let Some(a) = &w.args {
                let mut v = Vec::new();
                for &x in a {
                    match self.isubst(x, sol, 0) {
                        Some(y) => v.push(y),
                        None => return Ans::Overflow,
                    }
                }
                wp.args = Some(v);
            }
            let mut eqs = vec![];
            for (n, x) in &w.eqs {
                match self.isubst(*x, sol, 0) {
                    Some(y) => eqs.push((n.clone(), y)),
                    None => return Ans::Overflow,
                }
            }
            wp.eqs = eqs;
            let one = self.solve_pred(fuel - 1, &wp);
            r = r.and(one);
            if r == Ans::No {
                return r;
            }
        }
        r
    }

    fn can_prove_layout_regions(&self, clause: &Clause, sol: &[Option<Ty>]) -> bool {
        use crate::types::{R_ELIDED_ADT, R_STATIC};
        let future_layout = self.search.future_layout.is_some();
        let elided_paths = |slots: &[u8]| slots.iter().all(|&slot| slot == R_ELIDED_ADT);
        if let Some(head) = &clause.head {
            // A lifetime absent from an Unpin impl's head can be chosen when
            // its only uses are in structural Unpin obligations.
            if future_layout && !head.lts.is_empty() && head.outlives.is_empty() && head.ty_outlives.is_empty()
                && elided_paths(&head.self_slots) && head.trait_lts.is_empty() && head.trait_args.is_empty()
                && !self.db.user.contains("Unpin")
                && clause.body.iter().all(|predicate| predicate.tr == "Unpin"
                    && predicate.args.as_deref() == Some(&[]) && predicate.eqs.is_empty()
                    && !predicate.raw.contains('\'')
                    && predicate.hr.as_deref().is_none_or(|(slots, binders)| {
                        binders.is_empty() && slots.iter().all(|&slot| slot == R_ELIDED_ADT || usize::from(slot) < head.lts.len())
                    }))
                && self.db.clauses.get("Unpin").is_some_and(|clauses| clauses.iter().any(|item| item.item == clause.item))
            {
                return true;
            }
            if !(future_layout || self.search.expand_trait_defaults) || !head.lts.is_empty() || !head.outlives.is_empty() || !head.trait_lts.is_empty()
                || head.ty_outlives.is_empty() || !elided_paths(&head.self_slots)
                || !head.trait_args.iter().all(|slots| elided_paths(slots))
                || !head.ty_outlives.iter().all(|&(index, region)| region == R_STATIC
                    && sol.get(index as usize).copied().flatten().is_some_and(|ty| self.p.types_without_lifetimes(ty, 0)))
            {
                return false;
            }
        }
        // During projection inference, an elided ADT path in a where clause
        // introduces no named region or higher-ranked obligation to prove.
        clause.body.iter().all(|predicate| !predicate.raw.contains('\'')
            && predicate.hr.as_deref().is_none_or(|(slots, binders)| (future_layout || self.search.expand_trait_defaults) && binders.is_empty() && elided_paths(slots)))
    }

    /// A where clause of an impl on a projection of one of its parameters (`<P as Process<'b>>::Item: Iterator`), the
    /// parameter a placeholder whose bounds are its whole environment (rigid_env) and the projection one isubst cannot
    /// normalize: rigid. Only the bounds the trait puts on the associated type (its declaration's and its where
    /// clauses', Program::assoc_bounds) give it a trait then. Whether none gives the clause's: rustc's "`<P as
    /// Process<'_>>::Item` is not an iterator" (E0277; leak-check/trait-object-assoc-type-bound-unsatisfied.rs). Only
    /// for a projection that names the program's trait, of a placeholder whose bounds are traits of the program's
    /// with no arguments but lifetimes and no bindings, when no impl of that trait may be for a type parameter
    #[cold]
    #[inline(never)]
    fn rigid_assoc_lacks(&self, w: &Pred, sol: &[Option<Ty>]) -> bool {
        let Ty::Assoc(a) = w.ty else { return false };
        // (the goal: a trait no blanket impl may give a rigid projection. One of the program's without an impl for a
        // type parameter, or one of std's that the solver judges exactly, or Iterator; not Sized, which every
        // projection is, nor an auto trait)
        let tr = w.tr.as_str();
        if self.search.caller.is_some_and(|caller| caller.any_gives(self.p, tr)) {
            return false;
        }
        let goal_ok = if self.db.user.contains(tr) {
            !self.db.clauses.get(tr).is_some_and(|cs| cs.iter().any(|c| c.self_ty.is_none_or(|s| matches!(s, Ty::Param(_)))))
        } else {
            STD_EXACT.contains(&tr) || tr == "Iterator"
        };
        if !goal_ok || w.raw.trim() != tr && !w.raw.trim().starts_with(&format!("{tr}<")) {
            return false;
        }
        let (name, mtr) = crate::ast_types::split_trait_assoc(&a.name);
        let name = name.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(name);
        if name.starts_with(crate::ast_types::GAT_PREFIX) {
            return false;
        }
        let Some(Ty::Struct(sid)) = self.isubst(a.base, sol, 0) else { return false };
        let d = &self.p.structs[sid as usize];
        let Some(bs) = d.placeholder.as_ref() else { return false };
        if d.name.starts_with('<') {
            return false;
        }
        // (its bounds: each a trait of the program's with lifetime arguments only; the one that declares the
        // associated type (a declaration is in assoc_bounds, bounded or not), the trait the path names if it names one)
        let mut atr: Option<String> = None;
        for b in bs {
            let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
            let (n, rest) = match b.find('<') {
                Some(i) => (&b[..i], &b[i + 1..]),
                None => (b.as_str(), ""),
            };
            if b.contains('=') || b.contains('(') || !self.db.user.contains(n) {
                return false;
            }
            if !rest.is_empty() && !rest.trim_end_matches('>').split(',').all(|x| x.starts_with('\'')) {
                return false;
            }
            if mtr.is_none_or(|t| t == n) && self.p.assoc_bounds.contains_key(&(n.to_string(), name.to_string())) {
                if atr.as_deref().is_some_and(|t| t != n) {
                    return false;
                }
                atr = Some(n.to_string());
            }
        }
        let Some(atr) = atr else { return false };
        if self.db.clauses.get(&atr).is_some_and(|cs| cs.iter().any(|c| c.self_ty.is_none_or(|s| matches!(s, Ty::Param(_))))) {
            return false;
        }
        let declared = &self.p.assoc_bounds[&(atr, name.to_string())];
        !declared.iter().any(|b| !b.starts_with('\'') && self.p.bound_implies(b, &[&w.tr], true, 0))
    }

    /// A predicate: its trait, and the associated types it binds (`T: Tr<Assoc = X>` needs `<T as Tr>::Assoc` to
    /// normalize to X: `binding_no_sound` of Normalize.lean)
    fn solve_pred(&mut self, fuel: u32, w: &Pred) -> Ans {
        let defaults = w.args.as_deref().and_then(|args| self.supertrait_default_args(&w.tr, w.ty, args));
        let args = defaults.as_deref().or(w.args.as_deref());
        if self.search.region_free && self.norm_depth > 0 && w.tr == "Future" && !self.db.user.contains("Future")
            && w.eqs_read && args == Some(&[])
            && let [(name, expected)] = w.eqs.as_slice() && name == "Output"
            && let Some(actual) = self.normalize(w.ty, name, Some("Future"), args)
        {
            return if actual == *expected { Ans::Yes } else { Ans::No };
        }
        // An explicit RHS can determine a free parameter through a nested
        // operator bound, e.g. Tail: Add<Rhs, Output = Rest>. Check the
        // equality against the selected impl before accepting that solution.
        if self.norm_depth > 0 && w.tr == "Sized" && !self.db.user.contains("Sized")
            && w.raw.trim() == "Sized" && self.concrete(w.ty) && !self.p.maybe_unsized(w.ty)
        {
            return Ans::Yes;
        }
        if self.norm_depth > 0 && crate::program::op_trait_bit(&w.tr) != 0 && !self.db.user.contains(&w.tr)
            && w.eqs_read && matches!(args, Some([_]))
            && let [(name, expected)] = w.eqs.as_slice() && name == "Output"
            && let Some(actual) = self.normalize(w.ty, name, Some(&w.tr), args)
        {
            return if actual == *expected { Ans::Yes } else { Ans::No };
        }
        let mut r = self.solve(fuel, w.ty, &w.tr, &w.raw, args);
        // A nested operator obligation without an Output binding can
        // still be proved by its fully normalized impl for this RHS.
        if r == Ans::Overflow && self.norm_depth > 0 && w.eqs_read && w.eqs.is_empty()
            && matches!(args, Some([_])) && crate::program::op_trait_bit(&w.tr) != 0
            && !self.db.user.contains(&w.tr) && self.db.clauses.contains_key(&w.tr)
            && self.normalize(w.ty, "Output", Some(&w.tr), args).is_some()
        {
            return Ans::Yes;
        }
        if r == Ans::No || w.eqs.is_empty() || self.search.caller.is_some() {
            return r;
        }
        if !self.db.user.contains(&w.tr) || !w.eqs_read {
            // (an iterator's binding of std's that normalizes to another type, `IntoIter<u8>: Iterator<Item = i32>`, of a
            // type whose Item zustc knows: no. A blanket impl with that bound, `impl<T: Iterator<Item = i32>> M for T`,
            // is not the type's, nor are its methods (E0599). Not of a parameter's, a placeholder's or an opaque
            // value's, which other bounds may decide. Nor one a reference to the type meets, `&Vec<u8>: IntoIterator<Item =
            // &u8>`: a method call's receiver `v: &Vec<u8>` may be the impl's Self, which zustc's probe does not try
            // after Vec<u8>)
            let by_ref = |x: Ty| w.tr == "IntoIterator" && !matches!(w.ty, Ty::Ref(..))
                && [false, true].iter().any(|&m| self.std_iterator_item(Ty::Ref(m, crate::types::intern(w.ty)), "IntoIterator") == Some(x));
            if w.eqs_read && matches!(w.tr.as_str(), "Iterator" | "IntoIterator") && !self.db.user.contains(&w.tr)
                && self.concrete(w.ty)
                && w.eqs.iter().any(|(n, x)| n == "Item" && self.concrete(*x)
                    && self.normalize_binding(w.ty, n, &w.tr, args).map(|(u, _)| u)
                        .or_else(|| args.is_none_or(<[Ty]>::is_empty).then(|| self.std_iterator_item(w.ty, &w.tr)).flatten())
                        .is_some_and(|u| u != *x && self.concrete(u))
                    && !by_ref(*x))
            {
                return Ans::No;
            }
            // (a type of the program's that is no generic's instance, with its own impl of std's Iterator whose Item is
            // the binding's: that impl, which no other can be for it, hyper-util's `GaiAddrs: Iterator<Item =
            // SocketAddr>` of its `impl<S> Resolve for S where S::Response: Iterator<Item = SocketAddr>`)
            if self.strict && w.tr == "Iterator" && w.eqs_read && args.is_none_or(<[Ty]>::is_empty)
                && matches!(w.ty, Ty::Struct(x) if {
                    let s = &self.p.structs[x as usize];
                    s.base.is_none() && s.generics.is_empty() && s.placeholder.is_none()
                        && self.p.struct_item.get(x as usize).is_some_and(|&item| item < self.p.prelude_from)
                })
                && self.p.implements(w.ty, "Iterator")
                && w.eqs.iter().all(|(n, x)| n == "Item" && self.concrete(*x) && self.std_iterator_item(w.ty, "Iterator") == Some(*x))
            {
                return Ans::Yes;
            }
            return if self.strict && r == Ans::Yes { Ans::Overflow } else { r };
        }
        let mut bindings = Ans::Yes;
        for (n, x) in &w.eqs {
            if !ground(self.p, *x, 0) {
                bindings = Ans::Overflow;
                continue;
            }
            match self.normalize_binding(w.ty, n, &w.tr, args) {
                Some((u, owner)) if u == *x => {
                    // A proven associated item establishes its declaring trait reference.
                    if matches!(owner, BindingOwner::Written(_)) && r == Ans::Overflow
                        && (self.norm_depth > 0 || self.search.rigid_parameters.is_some_and(|(_, args)| args.contains(&w.ty)))
                    {
                        r = Ans::Yes;
                    }
                }
                Some(_) => return Ans::No,
                // (a generic associated type's binding, `X<Y<i32> = i32>`, which the parser reads as `Y = i32`, of
                // an impl whose value names none of its parameters, `type Y<T> = bool;`: another type, no)
                None if self.concrete(*x)
                    && self.closed_gat_value(w.ty, n, &w.tr, args).is_some_and(|u| u != *x && self.concrete(u)) =>
                {
                    return Ans::No;
                }
                None => bindings = Ans::Overflow,
            }
        }
        r.and(bindings)
    }

    /// The Item of std's Iterator / IntoIterator for t as the program knows it, where the solver's clauses (the
    /// program's traits only) give none: an impl of the program's for its type (`impl Iterator for C { type Item = u8;
    /// }`), the prelude's (`IntoIter<u8>`), or std's IntoIterator of a collection or an array (`Vec<u8>`, `[u8; 2]`)
    fn std_iterator_item(&self, t: Ty, tr: &str) -> Option<Ty> {
        let item = self.p.normalize(t, tr, "Item");
        if tr != "IntoIterator" {
            return item;
        }
        item.or_else(|| self.p.normalize(t, "Iterator", "Item")).or_else(|| self.p.std_into_iter_assoc(t, "Item"))
    }

    /// The value of generic associated type `name` of the one impl of tr for t, where it names none of its own
    /// parameters (TraitDb::closed_gats). None where no impl or more than one may be t's, or one is not fully read
    fn closed_gat_value(&self, t: Ty, name: &str, tr: &str, args: Option<&[Ty]>) -> Option<Ty> {
        if self.db.closed_gats.is_empty() || !self.concrete(t) {
            return None;
        }
        let mut found = None;
        for c in self.db.clauses.get(tr)? {
            let mut sol: Vec<Option<Ty>> = vec![None; c.n];
            if !mtch(self.p, c.self_ty?, t, &mut sol, false, 0) {
                continue;
            }
            let head_args = c.args.as_deref()?;
            match args {
                Some(args) if head_args.len() == args.len() => {
                    if !head_args.iter().zip(args).all(|(&pattern, &arg)| mtch(self.p, pattern, arg, &mut sol, false, 0)) {
                        continue;
                    }
                }
                None if head_args.is_empty() => {}
                _ => return None,
            }
            if found.is_some() || !c.exact || !c.where_ok {
                return None;
            }
            let &(_, v) = self.db.closed_gats.get(&c.item)?.iter().find(|g| g.0 == name)?;
            // (a value over the impl's parameters, `impl<U> X for W<U> { type Y<T> = U; }`: of the ones t gives them)
            let v = if self.p.has_param(v) { self.isubst(v, &sol, 0)? } else { v };
            if self.p.has_param(v) {
                return None;
            }
            found = Some(v);
        }
        found
    }

    /// t names no parameter, placeholder, associated type or opaque type: a type whose impls are known
    fn concrete(&self, t: Ty) -> bool {
        ground(self.p, t, 0) && !self.p.names_placeholder(t, 0) && !self.p.mentions_assoc(t)
    }

    /// A binding on a subtrait can name an inherited item. A qualified projection
    /// instead names the declaring trait directly.
    fn normalize_binding<'a>(
        &'a self, subject: Ty, member: &str, tr: &'a str, args: Option<&[Ty]>,
    ) -> Option<(Ty, BindingOwner<'a>)> {
        if let Some(value) = self.normalize(subject, member, Some(tr), args) {
            return Some((value, BindingOwner::Written(tr)));
        }
        // Future output can depend on an iterator item forwarded through another trait.
        if self.search.future_layout.is_some() && member == "Item" && args == Some(&[])
            && let Some(item) = self.future_layout_item(subject, tr)
        {
            return Some((item, BindingOwner::Written(tr)));
        }
        let with_defaults = args.filter(|args| args.len() < self.p.trait_parameters(tr).len()).and_then(|args| {
            let mut args = args.to_vec();
            self.p.fill_trait_type_defaults(tr, subject, &mut args).ok()?;
            Some(args)
        });
        if let Some(args) = with_defaults.as_deref()
            && let Some(value) = self.normalize(subject, member, Some(tr), Some(args))
        {
            return Some((value, BindingOwner::Written(tr)));
        }
        let (owner, args) = self.inherited_binding_owner(subject, member, tr, with_defaults.as_deref().or(args))?;
        let value = self.normalize(subject, member, Some(owner), Some(&args))?;
        Some((value, BindingOwner::Inherited(owner, args)))
    }

    #[cold]
    fn future_layout_item(&self, subject: Ty, tr: &str) -> Option<Ty> {
        if !self.db.user.contains(tr) || !self.concrete(subject) {
            return None;
        }
        let item = self.p.unique_assoc_of_targs(subject, tr, &[], "Item")?;
        (self.concrete(item) && self.p.evaluate(subject, tr) == crate::program::Certainty::Yes).then_some(item)
    }

    fn declares_binding(&self, tr: &str, member: &str) -> bool {
        let key = (tr.to_string(), member.to_string());
        self.p.assoc_bounds.contains_key(&key) || self.db.default_assoc_types.contains(&key)
    }

    fn binding_trait<'a>(&'a self, subject: Ty, member: &str, tr: &'a str, args: &[Ty]) -> Option<(&'a str, Vec<Ty>)> {
        if !self.declares_binding(tr, member) {
            return self.inherited_binding_owner(subject, member, tr, Some(args));
        }
        let mut args = args.to_vec();
        self.p.fill_trait_type_defaults(tr, subject, &mut args).ok()?;
        (args.len() == self.p.trait_parameters(tr).len() && args.iter().all(|&arg| ground(self.p, arg, 0)))
            .then_some((tr, args))
    }

    /// A projection equality supplied by the caller's parameter bounds, including equalities in
    /// instantiated supertrait predicates. Compare the declaring trait and its full argument list.
    fn assumed_binding(
        &self, subject: Ty, member: &str, required: (&str, &[Ty]), bounds: &[String], caller: Substitution<'_>,
    ) -> Option<Ty> {
        let predicates = |bound: &str, (names, args): Substitution<'_>| {
            if bound.contains('\'') || !self.db.user.contains(trait_name(bound)) {
                return None;
            }
            let mut pred = pred_of(self.p, subject, bound, names)?;
            let mut actual = pred.args.take()?;
            for arg in &mut actual {
                *arg = self.p.subst(*arg, args);
            }
            self.p.fill_trait_type_defaults(&pred.tr, subject, &mut actual).ok()?;
            if actual.len() != self.p.trait_parameters(&pred.tr).len() || actual.iter().any(|&arg| !ground(self.p, arg, 0)) {
                return None;
            }
            for (_, ty) in &mut pred.eqs {
                if self.p.mentions_assoc(*ty) {
                    pred.eqs_read = false;
                } else {
                    *ty = self.p.subst(*ty, args);
                }
            }
            Some((pred, actual))
        };
        let mut pending: Vec<_> = bounds.iter().filter_map(|bound| predicates(bound, caller)).collect();
        let mut visited = FxSet::default();
        let mut found = None;
        while let Some((pred, args)) = pending.pop() {
            if pending.len() + visited.len() >= 64 {
                return None;
            }
            if pred.eqs_read && pred.eqs.iter().any(|(name, _)| name == member)
                && self.binding_trait(subject, member, &pred.tr, &args).is_some_and(|(tr, args)| (tr, args.as_slice()) == required)
            {
                for (_, ty) in pred.eqs.into_iter().filter(|(name, _)| name == member) {
                    if !ground(self.p, ty, 0) || found.is_some_and(|old| old != ty) {
                        return None;
                    }
                    found = Some(ty);
                }
            }
            if !visited.insert((pred.tr.clone(), args.clone())) {
                continue;
            }
            let Some(supers) = self.db.assoc_supers.get(&pred.tr) else { continue };
            let names: Vec<_> = self.p.trait_parameters(&pred.tr).iter().map(String::as_str).chain(["Self"]).collect();
            let mut values = args;
            values.push(subject);
            pending.extend(supers.iter().filter_map(|bound| predicates(bound, (&names, &values))));
        }
        found
    }

    fn inherited_binding_owner<'a>(
        &'a self, subject: Ty, member: &str, root: &'a str, args: Option<&[Ty]>,
    ) -> Option<(&'a str, Vec<Ty>)> {
        if self.norm_depth > 8 || !self.db.assoc_supers.contains_key(root) || !ground(self.p, subject, 0) {
            return None;
        }
        if self.declares_binding(root, member) {
            return None;
        }
        let mut args = args.or_else(|| self.p.trait_parameters(root).is_empty().then_some(&[][..]))?.to_vec();
        self.p.fill_trait_type_defaults(root, subject, &mut args).ok()?;
        let mut pending = vec![(root, args)];
        let mut visited = FxSet::default();
        let mut owner = None;
        while let Some((name, args)) = pending.pop() {
            if !visited.insert((name, args.clone())) {
                continue;
            }
            if visited.len() > 64 || args.len() != self.p.trait_parameters(name).len()
                || args.iter().any(|&arg| !ground(self.p, arg, 0))
            {
                return None;
            }
            if name != root && self.declares_binding(name, member) {
                if owner.is_some() {
                    return None;
                }
                owner = Some((name, args.clone()));
            }
            let Some(supers) = self.db.assoc_supers.get(name) else { continue };
            let parameters = self.p.trait_parameters(name);
            for bound in supers {
                let parent = trait_name(bound);
                if !self.db.user.contains(parent) {
                    // These built-in supertraits cannot introduce another associated type.
                    if STD_EXACT.contains(&parent) || matches!(parent, "Sized" | "Send" | "Sync" | "Unpin" | "Any") {
                        continue;
                    }
                    return None;
                }
                if bound.contains('\'') {
                    return None;
                }
                let mut parent_args = if bound.contains('<') {
                    let (_, written) = crate::ast_summary::bound_args(bound)?;
                    let names: Vec<_> = parameters.iter().map(String::as_str).chain(["Self"]).collect();
                    let values: Vec<_> = args.iter().copied().chain([subject]).map(Some).collect();
                    written.iter().map(|arg| {
                        let ty = self.p.resolve_g(arg, &names).ok()?;
                        self.isubst(ty, &values, 0)
                    }).collect::<Option<Vec<_>>>()?
                } else {
                    Vec::new()
                };
                self.p.fill_trait_type_defaults(parent, subject, &mut parent_args).ok()?;
                pending.push((parent, parent_args));
            }
        }
        owner
    }

    /// A blanket impl whose whole predicate equates Future::Output with a
    /// concrete shape projects a component of that output.
    fn future_projection_value(&self, subject: Ty, tr: &str, member: &str) -> Option<Ty> {
        self.result_projection_value(subject, self.db.future_projection_pattern(tr, member)?)
    }

    fn result_projection_value(&self, subject: Ty, projection: ResultProjection<'_>) -> Option<Ty> {
        let ResultProjection { parameters, receiver, pattern, component, source_trait, source_member } = projection;
        let sub = Cx {
            db: self.db, p: self.p, search: Search {
                region_free: true,
                future_layout: self.search.future_layout,
                ..Search::default()
            }, steps: 0,
            strict: true, rigid_env: false, norm_depth: self.norm_depth + 1,
        };
        let output = sub.normalize(subject, source_member, Some(source_trait), Some(&[])).or_else(|| {
            if source_trait == "Future" {
                return None;
            }
            let value = self.p.unique_assoc_of_targs(subject, source_trait, &[], source_member)?;
            (self.p.evaluate(subject, source_trait) == crate::program::Certainty::Yes).then_some(value)
        })?;
        let mut solution = vec![None; parameters];
        solution[receiver as usize] = Some(subject);
        if !self.p.match_ty_exact(pattern, output, &mut solution) || sub.isubst(pattern, &solution, 0) != Some(output) {
            return None;
        }
        solution[component as usize]
    }

    /// `normalize` of Normalize.lean: the impls of tr (or of any program trait that defines `name`) whose head
    /// matches t exactly and whose where clauses hold (a strict `Yes`), and their definition of `name` under what
    /// matching found. One answer or none: two impls that give two (an incoherent program) or one zustc cannot decide
    /// leave it unknown
    fn normalize(&self, t: Ty, name: &str, tr: Option<&str>, args: Option<&[Ty]>) -> Option<Ty> {
        if let Some(layout) = self.search.future_layout {
            if self.norm_depth > FUTURE_LAYOUT_DEPTH {
                return None;
            }
            let output = name == "Output" && tr == Some("Future") && args.is_none_or(<[Ty]>::is_empty);
            // Every lookup in this layout proof uses the same closed environment.
            // Reuse a proven output when a bound and a projection ask for it again.
            if output && let Some(&value) = layout.outputs.borrow().get(&t) {
                return Some(value);
            }
            if self.norm_depth > NORMALIZATION_DEPTH {
                layout.fuel.set(layout.fuel.get().checked_sub(1)?);
            }
            let value = self.normalize_at_depth(t, name, tr, args)?;
            if output {
                layout.outputs.borrow_mut().insert(t, value);
            }
            return Some(value);
        }
        self.normalize_at_depth(t, name, tr, args)
    }

    fn normalize_at_depth(&self, t: Ty, name: &str, tr: Option<&str>, args: Option<&[Ty]>) -> Option<Ty> {
        let leaf_only = self.norm_depth > NORMALIZATION_DEPTH && self.search.future_layout.is_none();
        if leaf_only && (!self.search.region_free || self.norm_depth > NORMALIZATION_DEPTH + 1)
            || !ground(self.p, t, 0) || args.is_some_and(|a| a.iter().any(|&arg| !ground(self.p, arg, 0)))
        {
            return None;
        }
        if leaf_only {
            // A qualified concrete binding can finish a layout proof without expanding another obligation.
            let tr = tr?;
            return self.normalize_candidates(t, name, Some(tr), Some(args?), self.db.clauses.get(tr)?.iter());
        }
        if tr == Some("Deref") && name == "Target" && args.is_none_or(<[Ty]>::is_empty)
            && !self.db.user.contains("Deref")
            && let Ty::Ref(_, target) | Ty::Box(target) = t
        {
            return Some(*target);
        }
        if tr == Some("Future") && name == "Output" && args.is_none_or(<[Ty]>::is_empty) && !self.db.user.contains("Future") {
            if let Some(ty) = self.p.builtin_future_output(t) {
                return Some(ty);
            }
            if let Ty::Struct(id) = t {
                if self.p.is_std_ready(id) {
                    return self.p.structs[id as usize].args.first().copied();
                }
                if let Some(clauses) = self.db.future_output_clauses.get(&self.p.base_of(id)) {
                    return self.normalize_candidates(t, name, tr, args, clauses.iter());
                }
            }
        }
        if self.search.region_free && args.is_none_or(<[Ty]>::is_empty)
            && let Some(tr) = tr.filter(|&tr| tr != "Future")
            && let Some(pattern) = self.db.result_projection_pattern(tr, name)
            && let Some(value) = self.result_projection_value(t, pattern)
        {
            return Some(value);
        }
        if tr.is_none() && self.db.other_assoc.contains(name) {
            return None;
        }
        let defaults = tr.and_then(|tr| self.supertrait_default_args(tr, t, args.unwrap_or(&[])));
        let args = defaults.as_deref().or(args);
        // A rigid caller parameter takes its associated type from its assumptions.
        if let Some(&caller) = self.search.rigid_parameters && caller.1.contains(&t) {
            let tr = tr?;
            let args = args.or_else(|| self.p.trait_parameters(tr).is_empty().then_some(&[][..]))?;
            let bounds = self.rigid_bounds(t)?;
            return self.assumed_binding(t, name, (tr, args), bounds, caller);
        }
        let qualified = tr.and_then(|name| self.db.clauses.get(name));
        if let (Some(clauses), Some(tr), Ty::Struct(sid)) = (qualified, tr, t)
            && clauses.len() > INDEX_IMPLS_AFTER
            && let Some(index) = self.db.nominal_impl_indexes(self.p).get(tr)
        {
            let candidates = index.by_base.get(&self.p.base_of(sid)).into_iter().flatten()
                .chain(&index.open).map(|&position| &clauses[position]);
            return self.normalize_candidates(t, name, Some(tr), args, candidates);
        }
        let unqualified = tr.is_none().then(|| self.db.clauses.values());
        let candidates = qualified.into_iter().chain(unqualified.into_iter().flatten()).flatten();
        self.normalize_candidates(t, name, tr, args, candidates)
    }

    fn supertrait_default_args(&self, tr: &str, subject: Ty, written: &[Ty]) -> Option<Vec<Ty>> {
        if !self.search.expand_trait_defaults {
            return None;
        }
        self.defaulted_impl_args(tr, subject, written, self.p.trait_parameters(tr).len())
    }

    fn defaulted_impl_args(&self, tr: &str, subject: Ty, written: &[Ty], count: usize) -> Option<Vec<Ty>> {
        if written.len() >= count || self.p.trait_parameters(tr).len() != count || !self.p.has_trait_type_defaults(tr) {
            return None;
        }
        let mut args = written.to_vec();
        self.p.fill_trait_type_defaults(tr, subject, &mut args).ok()?;
        Some(args)
    }

    fn normalize_candidates<'a>(
        &self, t: Ty, name: &str, tr: Option<&str>, args: Option<&[Ty]>, candidates: impl Iterator<Item = &'a Clause>,
    ) -> Option<Ty> {
        let mut found: Option<Ty> = None;
        for c in candidates {
            let Some(&(_, v)) = c.assocs.iter().find(|a| a.0 == name).map(|a| a) else { continue };
            let mut sol: Vec<Option<Ty>> = vec![None; c.n];
            let Some(st) = c.self_ty else { return None };
            if !mtch(self.p, st, t, &mut sol, false, 0) {
                continue;
            }
            let head_args = c.args.as_deref()?;
            if let Some(args) = args {
                let defaulted = tr.and_then(|tr| self.defaulted_impl_args(tr, st, head_args, args.len()));
                let head_args = defaulted.as_deref().unwrap_or(head_args);
                if head_args.len() != args.len()
                    || !head_args.iter().zip(args).all(|(&pattern, &arg)| mtch(self.p, pattern, arg, &mut sol, false, 0))
                {
                    continue;
                }
            } else if !head_args.is_empty() {
                // An unqualified projection cannot choose an impl over the trait's arguments.
                return None;
            }
            if !c.exact || !c.where_ok {
                return None;
            }
            if self.norm_depth > NORMALIZATION_DEPTH && self.search.future_layout.is_none()
                && (c.n != 0 || !c.body.is_empty() || self.p.has_param(v) || self.p.mentions_assoc(v))
            {
                return None;
            }
            let rigid_parameters = self.search.rigid_parameters;
            let search = Search { rigid_parameters, expand_trait_defaults: self.search.expand_trait_defaults,
                region_free: self.search.region_free, future_layout: self.search.future_layout, ..Search::default() };
            let mut sub = Cx { db: self.db, p: self.p, search, steps: 0, strict: true, rigid_env: rigid_parameters.is_some(), norm_depth: self.norm_depth + 1 };
            if tr == Some("Future") && !self.db.user.contains("Future") && has_assoc(self.p, st, 0) {
                // Matching binds the plain parameters first. The projected arguments must
                // then match the actual self type, including their associated type values.
                if !self.search.region_free {
                    return None;
                }
                if sub.isubst(st, &sol, 0)? != t {
                    continue;
                }
            }
            if rigid_parameters.is_some() && (c.head.is_some() || c.body.iter().any(|pred| pred.raw.contains('\'') || pred.hr.is_some())) {
                return None;
            }
            let answer = sub.prove_projection_body(FUEL, tr, c, &mut sol);
            match answer {
                Ans::Yes => {}
                Ans::No => continue,
                Ans::Overflow => return None,
            }
            // A projection equality in the body can bind a parameter that
            // has its own static requirement. Check both with that solution.
            if tr == Some("Future") && let Some(parameters) = self.db.future_static_bounds.get(&c.item)
                && (!self.search.region_free || !parameters.iter().all(|&param| {
                    sub.isubst(param, &sol, 0).is_some_and(|ty| self.p.future_bound_is_static(ty))
                }))
            {
                return None;
            }
            let u = sub.isubst(v, &sol, 0)?;
            if found.is_some_and(|f| f != u) {
                return None;
            }
            found = Some(u);
        }
        found
    }

    /// When an adapter forwards a projection, a nested impl can need
    /// the output of a callable before its remaining predicates are known.
    /// Only omit callable predicates whose full signature was proved.
    fn prove_projection_body(&mut self, fuel: u32, tr: Option<&str>, c: &Clause, sol: &mut [Option<Ty>]) -> Ans {
        let mut proven = Vec::new();
        let incomplete = sol.contains(&None);
        if let Some(tr) = tr
            && (incomplete && self.db.callable_signatures.contains_key(&c.item)
                || (incomplete || self.search.region_free && tr == "Future")
                    && self.db.nominal_callable_bounds.get(tr).is_some_and(|bounds| bounds.contains_key(&c.item)))
        {
            for (index, pred) in c.body.iter().enumerate() {
                if pred.tr != "FnOnce" && !(incomplete && matches!(pred.tr.as_str(), "Fn" | "FnMut")) {
                    continue;
                }
                let Some(subject) = self.isubst(pred.ty, sol, 0) else { continue };
                match self.infer_builtin_bound(tr, c, pred, subject, sol) {
                    Ans::Yes => proven.push(index),
                    Ans::No => return Ans::No,
                    Ans::Overflow => {}
                }
            }
        }
        self.infer_projection_parameters(c, sol);
        if proven.is_empty() {
            self.body(fuel, c, sol)
        } else {
            let mut remaining = c.clone();
            for index in proven.into_iter().rev() {
                remaining.body.remove(index);
            }
            self.body(fuel, &remaining, sol)
        }
    }

    /// A where-clause projection can determine parameters that the impl head left open.
    fn infer_projection_parameters(&self, clause: &Clause, sol: &mut [Option<Ty>]) {
        if !clause.exact || !clause.where_ok || !sol.contains(&None) {
            return;
        }
        let mut open = sol.iter().filter(|slot| slot.is_none()).count();
        while open > 0 {
            for pred in &clause.body {
                if !pred.eqs_read || pred.eqs.is_empty() || pred.hr.as_deref().is_some_and(|(a, b)| !a.is_empty() || !b.is_empty()) || pred.raw.contains('\'') {
                    continue;
                }
                let Some(subject) = self.isubst(pred.ty, sol, 0) else { continue };
                let Some(args) = pred.args.as_ref().and_then(|args| {
                    args.iter().map(|&arg| self.isubst(arg, sol, 0)).collect::<Option<Vec<_>>>()
                }) else { continue };
                for (name, formal) in &pred.eqs {
                    if !self.p.has_param(*formal) || self.p.mentions_assoc(*formal) || self.isubst(*formal, sol, 0).is_some() {
                        continue;
                    }
                    let projection = if self.search.rigid_parameters.is_none() && !self.search.region_free
                        && self.db.lt_traits.contains(&pred.tr)
                    {
                        // (or of a subject and arguments with no lifetimes at all, whose impl's binding no region
                        // decides: tonic's `Reconnect<M, Target>`, `M: Service<Target, Response = S>` of
                        // `MakeSendRequestService<C>`, whose impl's `C: 'static` makes Service such a trait)
                        self.closed_fn_binding(subject, name, &pred.tr, &args).or_else(|| {
                            let region_free = !matches!(subject, Ty::Fn(_)) && self.p.types_without_lifetimes(subject, 0)
                                && args.iter().all(|&arg| self.p.types_without_lifetimes(arg, 0));
                            if region_free {
                                return self.normalize_binding(subject, name, &pred.tr, Some(&args)).map(|(value, _)| value);
                            }
                            // An unrelated impl may introduce lifetimes on a
                            // trait. For an inference query, prove the selected
                            // impl's region constraints before using its value.
                            if !self.search.expand_trait_defaults { return None; }
                            let search = Search { region_free: true, expand_trait_defaults: true, ..Search::default() };
                            let proof = Cx { db: self.db, p: self.p, search, steps: 0, strict: true,
                                rigid_env: false, norm_depth: self.norm_depth };
                            proof.normalize_binding(subject, name, &pred.tr, Some(&args)).map(|(value, _)| value)
                        })
                    } else {
                        self.normalize_binding(subject, name, &pred.tr, Some(&args)).map(|(value, _)| value)
                    };
                    if let Some(actual) = projection {
                        let mut inferred = sol.to_vec();
                        if mtch(self.p, *formal, actual, &mut inferred, false, 0)
                            && self.isubst(*formal, &inferred, 0) == Some(actual)
                        {
                            sol.copy_from_slice(&inferred);
                        }
                    }
                }
            }
            let remaining = sol.iter().filter(|slot| slot.is_none()).count();
            if remaining == open {
                break;
            }
            open = remaining;
        }
    }

    // Generic fn pointer heads are tracked for region checking even when the
    // actual signature has no regions. A region-independent binding can still
    // guide the type of an argument in this case.
    fn closed_fn_binding(&self, subject: Ty, member: &str, tr: &str, args: &[Ty]) -> Option<Ty> {
        let Ty::Fn(sig) = subject else { return None };
        if !args.is_empty() || !self.p.types_without_lifetimes(sig.ret, 0)
            || !sig.params.iter().all(|&ty| self.p.types_without_lifetimes(ty, 0))
        {
            return None;
        }
        let (owner, owner_args) = self.binding_trait(subject, member, tr, args)?;
        if !owner_args.is_empty() || !self.db.clauses.get(owner)?.iter().all(|clause| {
            clause.head.as_deref().is_none_or(|head| {
                head.self_slots == [crate::types::R_FN] && head.lts.is_empty() && head.trait_lts.is_empty()
                    && head.trait_args.is_empty() && head.outlives.is_empty() && head.ty_outlives.is_empty()
            }) && clause.body.iter().all(|pred| pred.hr.is_none() && !pred.raw.contains('\''))
        }) {
            return None;
        }
        self.normalize(subject, member, Some(owner), Some(&[]))
            .filter(|&ty| self.p.types_without_lifetimes(ty, 0))
    }

    /// t under the impl's parameters' solution, its associated types normalized by the solver (not by
    /// Program::assoc_of, which takes the first definition of the name): None when the result is not ground
    fn isubst(&self, t: Ty, sol: &[Option<Ty>], depth: u32) -> Option<Ty> {
        if depth > 32 {
            return None;
        }
        let r = match t {
            Ty::Param(i) => sol.get(i as usize).copied().flatten()?,
            Ty::Assoc(a) => {
                use crate::ast_types::{NO_STD_ASSOC, TARGS_PREFIX, split_trait_assoc};
                if let Some(qualified) = a.name.strip_prefix(TARGS_PREFIX) {
                    let (tr, member) = qualified.split_once('#')?;
                    let Ty::Struct(id) = a.base else { return None };
                    if !self.p.is_tuple(id) {
                        return None;
                    }
                    let (&self_ty, trait_args) = self.p.structs[id as usize].args.split_first()?;
                    let self_ty = self.isubst(self_ty, sol, depth + 1)?;
                    let args = trait_args.iter().map(|&arg| self.isubst(arg, sol, depth + 1)).collect::<Option<Vec<_>>>()?;
                    let member = member.strip_prefix(NO_STD_ASSOC).unwrap_or(member);
                    let tr = tr.path_tail().unwrap_or(tr);
                    return self.normalize(self_ty, member, Some(tr), Some(&args));
                }
                let b = self.isubst(a.base, sol, depth + 1)?;
                let (member, tr) = split_trait_assoc(&a.name);
                let member = member.strip_prefix(NO_STD_ASSOC).unwrap_or(member);
                self.normalize(b, member, tr, None)?
            }
            Ty::Ref(m, i) => Ty::Ref(m, crate::types::intern(self.isubst(*i, sol, depth + 1)?)),
            Ty::Ptr(m, i) => Ty::Ptr(m, crate::types::intern(self.isubst(*i, sol, depth + 1)?)),
            Ty::Box(i) => Ty::Box(crate::types::intern(self.isubst(*i, sol, depth + 1)?)),
            Ty::Slice(i) => Ty::Slice(crate::types::intern(self.isubst(*i, sol, depth + 1)?)),
            Ty::Array(i, n) => {
                let n = if n >= CONST_LEN_BASE {
                    match sol.get((n - CONST_LEN_BASE) as usize).copied().flatten() {
                        Some(Ty::Array(_, m)) => m,
                        _ => return None,
                    }
                } else {
                    n
                };
                Ty::Array(crate::types::intern(self.isubst(*i, sol, depth + 1)?), n)
            }
            Ty::Fn(f) => {
                let mut ps = vec![];
                for &x in &f.params {
                    ps.push(self.isubst(x, sol, depth + 1)?);
                }
                let ret = self.isubst(f.ret, sol, depth + 1)?;
                Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: f.variadic, static_adt_output: f.static_adt_output, foreign_abi: f.foreign_abi, is_unsafe: f.is_unsafe, params: ps, ret }))
            }
            Ty::Struct(sid) if self.p.has_param(t) || has_assoc(self.p, t, 0) => {
                let sd = &self.p.structs[sid as usize];
                let base = sd.base?;
                let mut args = vec![];
                for &a in &sd.args.clone() {
                    args.push(self.isubst(a, sol, depth + 1)?);
                }
                Ty::Struct(self.p.instantiate(base, args).ok()?)
            }
            t => t,
        };
        ground(self.p, r, 0).then_some(r)
    }

    /// The bounds of an impl's parameter (rigid_env), None for other types
    fn rigid_bounds(&self, t: Ty) -> Option<&Vec<String>> {
        match t {
            Ty::Struct(sid) if self.rigid_env => self.p.structs[sid as usize].placeholder.as_ref(),
            _ => None,
        }
    }

    /// Match the trait arguments of an impl's in-scope bounds against an exact goal.
    fn assumed_trait_arguments(&self, subject: Ty, tr: &str, args: Option<&[Ty]>, bounds: &[String]) -> Option<(bool, bool)> {
        let &(names, parameters) = self.search.rigid_parameters?;
        let args = args.filter(|args| !args.is_empty())?;
        if !parameters.contains(&subject) {
            return None;
        }
        let mut complete = true;
        for bound in bounds {
            let bound = bound.trim();
            let name = trait_name(bound);
            if name == tr {
                let actual = (!bound.contains('\'')).then(|| pred_of(self.p, subject, bound, names)).flatten().and_then(|pred| {
                    let mut actual = pred.args?;
                    for given in &mut actual {
                        *given = self.p.subst(*given, parameters);
                    }
                    if actual.len() < args.len() {
                        self.p.fill_trait_type_defaults(tr, subject, &mut actual).ok()?;
                    }
                    Some(actual)
                });
                match actual {
                    Some(actual) if actual.len() == args.len() => {
                        if actual == args {
                            return Some((true, true));
                        }
                    }
                    _ => complete = false,
                }
            } else if self.p.bound_implies(bound, &[tr], false, 0)
                || !self.known(bound) && !self.db.user.contains(name) && !bound.starts_with('\'')
            {
                complete = false;
            }
        }
        Some((false, complete))
    }

    /// A bound whose trait zustc knows all of: one of the program's (its supertraits are recorded) or std's that
    /// `implements` judges, written without arguments or bindings
    fn known(&self, b: &str) -> bool {
        let b = b.trim();
        !b.contains('<') && !b.contains('(') && !b.contains('=') && (self.db.user.contains(b) || STD_EXACT.contains(&b)
            || matches!(b, "Sized" | "Send" | "Sync" | "Unpin" | "UnwindSafe" | "RefUnwindSafe" | "?Sized"))
    }

    /// A closure trait's bound (`Fn ()`, `FnMut (u8) -> u32`), for a goal of one of the program's traits: its
    /// supertraits are std's closure traits, so only the goal trait's impls can give the goal
    /// (suggestions/impl-trait-with-missing-trait-bounds-in-arg.rs, `f.method()` of `f: impl Fn()` with `impl Trait
    /// for fn()`)
    fn closure_bound_for_user_trait(&self, b: &str, tr: &str) -> bool {
        let b = b.trim();
        self.db.user.contains(tr)
            && !["Fn", "FnMut", "FnOnce"].iter().any(|n| self.db.user.contains(*n))
            && b.find('(').is_some_and(|k| matches!(b[..k].trim_end(), "Fn" | "FnMut" | "FnOnce"))
    }

    // The arguments of a trait without supertraits cannot introduce an
    // unrelated user trait. An Iterator item equality only constrains its
    // item. The goal trait's blanket impls still participate in the search.
    fn plain_user_bound(&self, bound: &str, goal: &str) -> bool {
        let Some((name, args)) = bound.trim().split_once('<') else { return false };
        let name = name.trim_end();
        if name == goal || !self.db.user.contains(goal) || !args.ends_with('>') {
            return false;
        }
        if name == "Iterator" && !self.db.user.contains(name) {
            return args.trim_start().strip_prefix("Item").is_some_and(|s| s.trim_start().starts_with('='));
        }
        self.db.user.contains(name) && !args.contains('=')
            && self.db.assoc_supers.get(name).is_none_or(Vec::is_empty)
            && self.p.trait_supers.get(name).is_none_or(Vec::is_empty)
    }

    fn known_associated_bindings(&self, subject: Ty, bound: &str) -> bool {
        if !bound.contains('=') {
            return false;
        }
        pred_of(self.p, subject, bound, &[]).is_some_and(|bound| {
            self.db.user.contains(&bound.tr)
                && bound.args.is_some_and(|args| args.is_empty())
                && bound.eqs_read
                && bound.eqs.iter().all(|(name, ty)| {
                    self.p.assoc_bounds_of(&bound.tr, name).is_some()
                        && (ty.is_int() || ty.is_float() || matches!(ty, Ty::Char | Ty::Bool | Ty::Unit))
                })
        })
    }

    /// An auto trait (Send, Sync): coinductive, `csolve` of Coinductive.lean over the structural rules as clauses
    /// (a struct is Send when its fields are; a type that comes back round holds). A placeholder has it only by its
    /// bounds; what the rules here do not cover is `Overflow`
    fn auto_goal(&self, t: Ty, tr: &str, predicates: &[(Ty, Vec<String>)]) -> Ans {
        let mut stack = vec![];
        let sync = tr == "Sync";
        self.auto_rec(t, sync, predicates, &mut stack, 0)
    }

    fn auto_rec(&self, t: Ty, sync: bool, predicates: &[(Ty, Vec<String>)], stack: &mut Vec<(Ty, bool)>, depth: u32) -> Ans {
        let Some(layout) = self.search.future_layout.filter(|_| predicates.is_empty()) else {
            return self.auto_step(t, sync, predicates, stack, depth);
        };
        if layout.auto_proofs.borrow().contains(&(t, sync)) {
            return Ans::Yes;
        }
        // Repeated fields of a future can otherwise exhaust the search
        // budget exponentially. Cache only closed proofs. The root closes
        // its cycles, but a field using an active assumption may depend on
        // another field of the enclosing type that later fails.
        let before = layout.auto_cycles.get();
        let answer = self.auto_step(t, sync, predicates, stack, depth);
        if answer == Ans::Yes && (depth == 0 || layout.auto_cycles.get() == before) {
            layout.auto_proofs.borrow_mut().insert((t, sync));
        }
        answer
    }

    fn auto_step(&self, t: Ty, sync: bool, predicates: &[(Ty, Vec<String>)], stack: &mut Vec<(Ty, bool)>, depth: u32) -> Ans {
        let tr = if sync { "Sync" } else { "Send" };
        let layout = self.search.future_layout.filter(|_| predicates.is_empty());
        if depth > AUTO_TRAIT_DEPTH {
            let Some(layout) = layout.filter(|layout| depth <= FUTURE_LAYOUT_AUTO_DEPTH && layout.auto_fuel.get() > 0) else {
                return Ans::Overflow;
            };
            layout.auto_fuel.set(layout.auto_fuel.get() - 1);
        }
        if predicates.iter().any(|(ty, bounds)| *ty == t && bounds.iter().any(|bound| self.db.gives_auto(self.p, bound, tr) == Some(true))) {
            return Ans::Yes;
        }
        let all = |cx: &Self, ts: &[(Ty, bool)], stack: &mut Vec<(Ty, bool)>| {
            let mut r = Ans::Yes;
            for &(x, sy) in ts {
                r = r.and(cx.auto_rec(x, sy, predicates, stack, depth + 1));
                if r == Ans::No {
                    break;
                }
            }
            r
        };
        match t {
            Ty::Ptr(..) => Ans::No,
            // (`&T: Send` needs `T: Sync`; `&mut T: Send` needs `T: Send`; both are Sync when T is)
            Ty::Ref(m, i) => self.auto_rec(*i, sync || !m, predicates, stack, depth + 1),
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.auto_rec(*i, sync, predicates, stack, depth + 1),
            Ty::Param(_) | Ty::Assoc(_) => Ans::Overflow,
            // (an auto trait the object is written with, or one its trait gives: else not, as rustc's (it may hold any
            // type of its trait); a std trait zustc does not know the supertraits of is left open)
            Ty::Dyn(d) => {
                let gives: Vec<Option<bool>> = d.split('+').map(|b| self.db.gives_auto(self.p, b, tr)).collect();
                if gives.contains(&Some(true)) {
                    Ans::Yes
                } else if gives.contains(&None) {
                    Ans::Overflow
                } else {
                    Ans::No
                }
            }
            Ty::Struct(sid) => {
                let sd = &self.p.structs[sid as usize];
                if let Some(bs) = &sd.placeholder {
                    let mut r = Ans::No;
                    for b in bs {
                        match self.db.gives_auto(self.p, b, tr) {
                            Some(true) => return Ans::Yes,
                            Some(false) => {}
                            None => r = Ans::Overflow,
                        }
                    }
                    return r;
                }
                // (a type that comes back round: the set being built assumes it)
                if stack.contains(&(t, sync)) {
                    if let Some(layout) = layout {
                        layout.auto_cycles.set(layout.auto_cycles.get() + 1);
                    }
                    return Ans::Yes;
                }
                let b = self.p.base_of(sid);
                // An explicit auto impl displaces the structural rule.
                // Use the same nominal heads as method lookup. Resolving
                // them again while building TraitDb can instantiate types
                // before the database is ready.
                let key = (b, tr.to_owned());
                if self.p.impls.contains(&key) {
                    let Some(impls) = self.p.impl_selfs.get(&key) else { return Ans::Yes };
                    let mut result = Ans::No;
                    for (owner, n, bounds) in impls {
                        let mut sol = vec![None; *n];
                        if !self.p.match_ty_exact(*owner, t, &mut sol) { continue; }
                        let mut applies = Ans::Yes;
                        stack.push((t, sync));
                        for (slot, bound) in bounds {
                            let proof = match sol.get(*slot).copied().flatten() {
                                Some(a) if matches!(bound.as_str(), "Send" | "Sync") =>
                                    self.auto_rec(a, bound == "Sync", predicates, stack, depth + 1),
                                Some(a) if predicates.iter().any(|(ty, bs)| *ty == a && bs.contains(bound)) => Ans::Yes,
                                // A concrete impl with no obligations is a proof even
                                // when the bound is not itself an auto trait. Avoid
                                // starting an independent, unbounded solver here.
                                Some(a) if ground(self.p, a, 0) && self.db.user.contains(bound) => {
                                    match self.db.clauses.get(bound) {
                                        None => Ans::No,
                                        Some(cs) if cs.iter().any(|c| c.exact && c.n == 0
                                            && c.self_ty == Some(a) && c.body.is_empty()
                                            && c.args.as_ref().is_some_and(Vec::is_empty)) => Ans::Yes,
                                        _ => Ans::Overflow,
                                    }
                                }
                                _ => Ans::Overflow,
                            };
                            applies = applies.and(proof);
                        }
                        stack.pop();
                        if applies == Ans::Yes { return Ans::Yes; }
                        if applies == Ans::Overflow { result = Ans::Overflow; }
                    }
                    return result;
                }
                let prelude = self.p.struct_item.get(b as usize).is_some_and(|&i| i >= self.p.prelude_from);
                let args: Vec<Ty> = sd.args.clone();
                if prelude && !self.p.is_tuple(b) {
                    let name = self.p.structs[b as usize].name.as_str();
                    let each = |sy: bool| args.iter().map(|&a| (a, sy)).collect::<Vec<_>>();
                    return match name {
                        // (std's atomics, AtomicPtr<T> too, are Send and Sync whatever they point to)
                        n if n.starts_with("Atomic") => Ans::Yes,
                        // Empty<T> contains no T and cannot yield one.
                        "__IterEmpty" => Ans::Yes,
                        "Rc" | "__RcWeak" | "Arguments" => Ans::No,
                        "Cell" | "RefCell" | "OnceCell" if sync => Ans::No,
                        // (std's stdout guard holds a reentrant lock owned by its thread: not Send)
                        "StdoutLock" | "StderrLock" if !sync => Ans::No,
                        "Cell" | "RefCell" | "Option" | "Vec" | "VecDeque" | "String" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "BinaryHeap" | "Result" | "PhantomData" => {
                            all(self, &each(sync), stack)
                        }
                        // (Arc<T> is Send and Sync when T is both; Mutex<T> when T is Send)
                        // (and std::sync::Weak<T>, as its Arc)
                        "Arc" | "__ArcWeak" => {
                            let mut v = each(false);
                            v.extend(each(true));
                            all(self, &v, stack)
                        }
                        "Mutex" => all(self, &each(false), stack),
                        _ if self.search.caller.is_some() => match refute::std_auto_parts(name, sync) {
                            Some(refute::AutoParts::Never) => Ans::No,
                            Some(refute::AutoParts::Args(kinds)) => all(self, &kinds.iter().flat_map(|&sy| each(sy)).collect::<Vec<_>>(), stack),
                            Some(refute::AutoParts::Fields) => all(self, &sd.fields.iter().map(|f| (f.1, sync)).collect::<Vec<_>>(), stack),
                            None => Ans::Overflow,
                        },
                        _ => {
                            if !self.p.names_placeholder(t, 0) && self.p.implements(t, tr) {
                                Ans::Yes
                            } else {
                                Ans::Overflow
                            }
                        }
                    };
                }
                if self.search.caller.is_some() && self.p.is_closure(b) {
                    stack.push((t, sync));
                    let lacks = self.captures_lack(sid, sync, &mut |ty, sync| self.auto_rec(ty, sync, predicates, stack, depth + 1) == Ans::No);
                    stack.pop();
                    return if lacks { Ans::No } else { Ans::Overflow };
                }
                // (a struct, enum, tuple or closure: its fields (captures))
                // (a capture held by reference is a raw pointer: the reference it stands for. Both kinds are Sync when T
                // is; a `&mut T` (one the body mutates) is Send when T is, and one that may be either kind needs both)
                let mut fs: Vec<(Ty, bool)> = vec![];
                for (i, f) in sd.fields.iter().enumerate() {
                    match (f.1, self.p.ref_capture(sid, i)) {
                        (Ty::Ptr(_, inner), Some(true)) => fs.push((*inner, sync)),
                        (Ty::Ptr(_, inner), Some(false)) => {
                            fs.push((*inner, true));
                            if !sync {
                                fs.push((*inner, false));
                            }
                        }
                        _ => fs.push((f.1, sync)),
                    }
                }
                for v in &sd.variants {
                    fs.extend(v.fields.iter().map(|f| (f.1, sync)));
                }
                stack.push((t, sync));
                let r = all(self, &fs, stack);
                stack.pop();
                r
            }
            _ => Ans::Yes,
        }
    }

    fn never_callable(&self, t: Ty) -> bool {
        t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit | Ty::Str | Ty::Array(..) | Ty::Slice(_))
            || matches!(t, Ty::Struct(x) if self.p.is_tuple(x))
            || matches!(t, Ty::Struct(x) if {
                let b = self.p.base_of(x);
                self.p.structs[x as usize].placeholder.is_none() && !self.p.closure_of_struct.contains_key(&b)
                    && self.p.struct_item.get(b as usize).is_some_and(|&i| i < self.p.prelude_from)
            })
    }

    /// A boxed standard error with the default object bound has a known layout.
    /// Region checking still decides whether a value may enter that object.
    fn layout_boxed_error(&self, ty: Ty) -> bool {
        self.search.region_free && self.norm_depth > 0 && !self.db.user.contains("Error")
            && matches!(ty, Ty::Box(Ty::Dyn(object)) if matches!(crate::types::dyn_autos(object).0,
                "Error" | "std::error::Error" | "core::error::Error"))
    }

    /// Standard `Into` reverses the same `From` obligation. Use only conversions
    /// we can prove from resolved types, since this can select a blanket impl.
    #[cold]
    fn standard_from(&mut self, fuel: u32, source: Ty, target: Ty) -> bool {
        if self.p.maybe_unsized(source) || self.p.maybe_unsized(target) {
            return false;
        }
        if source == target {
            // Equal erased references need not be the same Rust type. A rigid
            // parameter, in contrast, denotes the same type at both positions.
            // So does a boxed trait object that names no region but 'static, its own being 'static by default: std's
            // `impl<T> From<T> for T` of tonic's `BoxError: From<<M as Service<Target>>::Error>`, M's Error a BoxError
            return self.p.is_placeholder_ty(source) || self.p.types_without_lifetimes(source, 0) || self.layout_boxed_error(source)
                || matches!(source, Ty::Box(Ty::Dyn(object)) if !object.replace("'static", "").contains('\''));
        }
        let Ty::Box(Ty::Dyn(object)) = target else { return false };
        let (error, send, sync) = crate::types::dyn_autos(object);
        if !matches!(error, "Error" | "std::error::Error" | "core::error::Error")
            || self.db.user.contains("Error") || send != sync
        {
            return false;
        }
        // The string conversions own a copy. `From<E: Error>` stores E and
        // requires it to outlive the object (which may default to 'static).
        if matches!(source, Ty::Ref(false, Ty::Str))
            || matches!(source, Ty::Struct(id) if matches!(prelude_struct_name(self.p, id), "String" | "__CowStr"))
        {
            return true;
        }
        self.p.types_without_lifetimes(source, 0) && self.solve(fuel, source, "Error", "Error", Some(&[])) == Ans::Yes
            && (!send || self.auto_goal(source, "Send", &[]) == Ans::Yes && self.auto_goal(source, "Sync", &[]) == Ans::Yes)
    }

    /// Prove Clone for standard iterator compositions without assuming that
    /// the presence of a generic clone method proves its bounds.
    fn structural_clone(&self, ty: Ty, depth: u32) -> bool {
        if depth > 24 { return false; }
        match ty {
            Ty::Ref(false, _) | Ty::Fn(_) => true,
            Ty::Struct(id) if prelude_struct_name(self.p, id) == "Iter" => true,
            Ty::Struct(id) if self.p.is_closure(self.p.base_of(id)) => {
                let Some(key) = self.p.closure_of_struct.get(&self.p.base_of(id)) else { return false };
                let closure = &self.p.closures[key];
                let fields = &self.p.structs[id as usize].fields;
                // Shared and mutable captures both lower to raw pointers.
                // Only shared captures can be cloned by copying that pointer.
                fields.len() == closure.captures.len() && fields.iter().enumerate().all(|(i, field)| {
                    if closure.moved.get(i) == Some(&false) {
                        closure.mutated.get(i) == Some(&false) && matches!(field.1, Ty::Ptr(..))
                    } else {
                        self.structural_clone(field.1, depth + 1)
                    }
                })
            }
            Ty::Struct(id) if matches!(prelude_struct_name(self.p, id), "Filter" | "Zip") || self.p.is_tuple(id) =>
            {
                let fields = &self.p.structs[id as usize].fields;
                fields.iter().all(|field| self.structural_clone(field.1, depth + 1))
            }
            _ => false,
        }
    }

    /// A trait that is not the program's: `implements`, believed when it says no only for the types and the
    /// prelude's traits it judges exactly
    fn std_goal(&self, t: Ty, tr: &str, raw: &str) -> Ans {
        // std's Display impls for primitive values, and its forwarding
        // impl for references, prove the blanket ToString bound even
        // when no formatting method selected those traits in the prelude.
        if tr == "ToString" && raw.trim() == tr && !self.db.user.contains("Display") && !self.db.user.contains(tr) {
            let mut value = t;
            while let Ty::Ref(_, inner) = value { value = *inner; }
            if value.is_int() || value.is_float() || matches!(value, Ty::Bool | Ty::Char | Ty::Str) {
                return Ans::Yes;
            }
        }
        if tr == "Clone" && raw.trim() == tr && !self.db.user.contains(tr) && self.structural_clone(t, 0) {
            return Ans::Yes;
        }
        // (a shared reference: std's `impl<T: ?Sized> Clone for &T` and its Copy, whatever the referent and its
        // lifetime: nom's `alt((delimited(..), ..))` of `I: Clone` at `I = &[u8]`)
        if matches!(tr, "Copy" | "Clone") && raw.trim() == tr
            && (matches!(t, Ty::Ref(false, _) | Ty::Fn(_)) || matches!(t, Ty::Struct(sid)
                if self.p.closure_of_struct.get(&self.p.base_of(sid))
                    .is_some_and(|id| self.p.closures[id].captures.is_empty())))
        {
            return Ans::Yes;
        }
        if matches!(tr, "Fn" | "FnMut" | "FnOnce")
            && (matches!(t, Ty::Fn(signature) if !signature.implements_call_traits()) || self.never_callable(t))
        {
            return Ans::No;
        }
        // (an unsized type (str, a slice, a trait object) is never Copy, Clone, Sized or Default: those need a value of
        // the type itself)
        if matches!(t, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) && matches!(tr, "Copy" | "Clone" | "Sized" | "Default") && raw.trim() == tr {
            return Ans::No;
        }
        // (`()`: std's impls for it, which `implements` does not know: all the derivable traits, not Display, nor an
        // iterator)
        if t == Ty::Unit && !raw.contains('<') && !raw.contains('(') {
            if STD_EXACT.contains(&tr) || matches!(tr, "Sized" | "Send" | "Sync" | "Iterator") {
                return if matches!(tr, "Display" | "Iterator") { Ans::No } else { Ans::Yes };
            }
        }
        // (std's collections, Option, Result, arrays and slices: never Display. A type of std's is Display only by
        // an impl of std's, which has none for these, and no impl of the program's can be one (`-> impl Display` of
        // `vec![1]`, "`Vec<{integer}>` doesn't implement `std::fmt::Display`"))
        if tr == "Display" && raw.trim() == tr
            && (matches!(t, Ty::Array(..) | Ty::Slice(_))
                || matches!(t, Ty::Struct(id) if matches!(prelude_struct_name(self.p, id), "Vec" | "Option" | "Result" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap" | "LinkedList")))
        {
            return Ans::No;
        }
        // (a scalar, `str`, or a reference to one: never an iterator, nor IntoIterator (std's impls of it are for its
        // collections, references to them and iterators): `-> impl IntoIterator<Item = impl IntoIterator>` of `[a]`
        // for `a: &u8` (impl-trait/nested-rpit-not-iterator-ice-159559.rs))
        if matches!(tr, "Iterator" | "IntoIterator") && raw.trim() == tr && !self.db.user.contains(tr) {
            let scalar = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str);
            if scalar(t) || matches!(t, Ty::Ref(_, i) if scalar(*i)) {
                return Ans::No;
            }
        }
        // (`()`, a scalar, `str`, or a reference to one: never a future (std's impls of Future are for its own futures,
        // `&mut F`, `Pin<P>` and `Box<F>`), nor IntoFuture (which only a future is of these): `-> impl Future {}`
        // (E0277, "`()` is not a future", impl-trait/auto-trait-leakage/auto-trait-contains-err.rs)
        if matches!(tr, "Future" | "IntoFuture") && raw.path_tail().is_some_and(|tail| tail.trim() == tr)
            && !self.db.user.contains(tr)
        {
            if self.p.builtin_future_output(t).is_some() || matches!(t, Ty::Struct(id) if self.p.is_std_ready(id)) {
                return Ans::Yes;
            }
            if tr == "Future" && self.norm_depth > 0 && self.search.region_free
                && self.db.has_future_output_binding(self.p, t)
                && self.normalize(t, "Output", Some("Future"), Some(&[])).is_some()
            {
                return Ans::Yes;
            }
            if Self::cannot_be_future(t) {
                return Ans::No;
            }
        }
        // (not `()` below: implements knows few of std's impls for it (`(): Default`, `(): Debug` say no); scalars it judges
        // exactly, checked against rustc for each of these traits)
        let judged = t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)
            || matches!(t, Ty::Struct(x) if self.p.structs[x as usize].base.is_none() && self.p.structs[x as usize].generics.is_empty() && self.p.structs[x as usize].placeholder.is_none());
        let exact = judged && !raw.contains('<') && !raw.contains('(')
            && (self.db.prelude.contains(tr) || matches!(tr, "Copy" | "Clone" | "Sized" | "Send" | "Sync" | "Debug" | "Default" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash"));
        // (the trait as `implements` knows it: `core::fmt::Debug` is `Debug`, its arguments kept)
        let raw_n = match raw.find('<') {
            Some(lt) => format!("{}{}", raw[..lt].path_tail().unwrap_or(&raw[..lt]).trim(), &raw[lt..]),
            None => raw.path_tail().unwrap_or(raw).trim().to_string(),
        };
        let raw = raw_n.as_str();
        if self.p.implements(t, raw) {
            // (`implements` may say yes of what it does not judge exactly)
            return if self.strict && !exact { Ans::Overflow } else { Ans::Yes };
        }
        if exact {
            Ans::No
        } else {
            Ans::Overflow
        }
    }

    /// Prove either an explicit implementation or the structural auto implementation.
    fn proves_layout_unpin(&mut self, fuel: u32, t: Ty) -> bool {
        let Some(fuel) = fuel.checked_sub(1) else {
            return false;
        };
        let program = self.p;
        match t {
            Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_) | Ty::Fn(_) | Ty::Unit | Ty::Bool | Ty::Char | Ty::Never => true,
            Ty::Array(ty, _) | Ty::Slice(ty) => self.proves_layout_unpin(fuel, *ty),
            Ty::Dyn(bounds) => bounds.split('+').any(|bound| self.db.gives_auto(program, bound, "Unpin") == Some(true)),
            Ty::Struct(id) => {
                let base = program.base_of(id);
                let instance = &program.structs[id as usize];
                if instance.placeholder.is_some() || instance.symbolic || program.is_async_fut(id) || program.is_closure(base) {
                    return false;
                }
                if program.is_prelude_pin(id) {
                    return instance.args.iter().all(|&ty| self.proves_layout_unpin(fuel, ty));
                }
                match prelude_struct_name(program, base) {
                    "Rc" | "Arc" | "AtomicPtr" | "AtomicBool" | "AtomicUsize" => return true,
                    "Option" | "Result" | "PhantomData" => {
                        return instance.args.iter().all(|&ty| self.proves_layout_unpin(fuel, ty));
                    }
                    _ => {}
                }
                if program.impls.contains(&(base, "Unpin".into())) {
                    return self.db.clauses.get("Unpin").into_iter().flatten().any(|clause| {
                        self.candidate(fuel, clause, t, "Unpin", Some(&[])) == Ans::Yes
                    });
                }
                let declared = program.struct_item.get(base as usize).is_some_and(|&item| item < program.prelude_from);
                // (a type of std's that is no generic's instance, PhantomPinned's own !Unpin aside: Unpin by its fields
                // as the prelude writes them, std's `UnixStream` in tokio's `TokioIo<UnixStream>`)
                let plain_std = !declared && instance.args.is_empty() && instance.base.is_none()
                    && !matches!(prelude_struct_name(program, base), "" | "PhantomPinned");
                (declared || plain_std || program.is_tuple(base))
                    && instance.fields.iter().chain(instance.variants.iter().flat_map(|variant| &variant.fields))
                        .all(|field| self.proves_layout_unpin(fuel, field.1))
            }
            _ => t.is_int() || t.is_float(),
        }
    }
}

fn prelude_struct_name(p: &Program, id: u32) -> &str {
    let base = p.base_of(id);
    p.struct_item.get(base as usize).is_some_and(|&item| item >= p.prelude_from)
        .then(|| p.structs[base as usize].name.as_str()).unwrap_or("")
}

enum StandardBorrowView {
    Exact(Ty),
    SliceOf(Ty),
    CStr,
}

fn borrow_view(p: &Program, key: Ty) -> Option<StandardBorrowView> {
    use StandardBorrowView::*;
    match key {
        Ty::Ref(_, target) | Ty::Box(target) => Some(Exact(*target)),
        Ty::Array(element, _) => Some(SliceOf(*element)),
        Ty::Struct(id) => {
            let target = p.structs[id as usize].args.first().copied();
            match prelude_struct_name(p, id) {
                "String" | "__CowStr" | "PathBuf" => Some(Exact(Ty::Str)),
                "Vec" | "Cow" => target.map(SliceOf),
                "Rc" | "Arc" | "__CowSized" | "__CowOwned" => target.map(Exact),
                "CString" => Some(CStr),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The concrete type of a known non-reflexive standard Borrow view.
pub fn standard_borrow_view(p: &Program, key: Ty) -> Option<Ty> {
    match borrow_view(p, key)? {
        StandardBorrowView::Exact(target) => Some(target),
        StandardBorrowView::SliceOf(element) => Some(Ty::Slice(crate::types::intern(element))),
        StandardBorrowView::CStr => p.struct_index.get("CStr").copied()
            .filter(|&id| prelude_struct_name(p, id) == "CStr").map(Ty::Struct),
    }
}

/// The element selected by std's AsRef<[T]> impls, including the
/// forwarding impls on references. Other AsRef targets are independent.
pub fn standard_as_ref_slice_element(p: &Program, mut source: Ty) -> Option<Ty> {
    while let Ty::Ref(_, inner) = source {
        source = *inner;
    }
    match source {
        Ty::Slice(item) | Ty::Array(item, _) => Some(*item),
        Ty::Box(&Ty::Slice(item)) => Some(*item),
        Ty::Str => Some(Ty::U8),
        Ty::Struct(s) => match prelude_struct_name(p, s) {
            "String" => Some(Ty::U8),
            "Vec" | "Cow" => p.structs[s as usize].args.first().copied(),
            _ => None,
        },
        _ => None,
    }
}

pub fn standard_borrows(p: &Program, key: Ty, query: Ty) -> bool {
    match (borrow_view(p, key), query) {
        (Some(StandardBorrowView::Exact(target)), query) => target == query,
        (Some(StandardBorrowView::SliceOf(element)), Ty::Slice(target)) => element == *target,
        (Some(StandardBorrowView::CStr), Ty::Struct(id)) => prelude_struct_name(p, id) == "CStr",
        _ => false,
    }
}

fn borrow_mut_view(p: &Program, receiver: Ty) -> Option<StandardBorrowView> {
    match receiver {
        Ty::Ref(true, _) | Ty::Box(_) | Ty::Array(..) => borrow_view(p, receiver),
        Ty::Struct(id) if matches!(prelude_struct_name(p, id), "String" | "Vec") => borrow_view(p, receiver),
        _ => None,
    }
}

pub fn standard_borrows_mutably(p: &Program, receiver: Ty, target: Ty) -> bool {
    match (borrow_mut_view(p, receiver), target) {
        (Some(StandardBorrowView::Exact(found)), target) => found == target,
        (Some(StandardBorrowView::SliceOf(found)), Ty::Slice(element)) => found == *element,
        _ => false,
    }
}

pub fn has_standard_borrow_mut_view(p: &Program, receiver: Ty) -> bool {
    borrow_mut_view(p, receiver).is_some()
}

/// An open Borrow goal is solved by the reflexive impl when no other impl can match.
pub fn unique_reflexive_borrow(p: &Program, key: Ty) -> bool {
    if p.tdb.user.contains("Borrow") || !ground(p, key, 0) || p.names_placeholder(key, 0)
        || borrow_view(p, key).is_some()
    {
        return false;
    }
    !p.impl_targs.get("Borrow").into_iter().flatten().any(|(subject, args, generics)| {
        let mut solution = vec![None; *generics];
        p.match_ty_exact(*subject, key, &mut solution)
            && args.iter().any(|&arg| p.partial_subst(arg, &solution) != key)
    })
}

/// t names no type parameter, associated type or generic struct without its arguments (`W` for `W<T>`)
fn ground(p: &Program, t: Ty, depth: u32) -> bool {
    if depth > 32 {
        return false;
    }
    match t {
        Ty::Param(_) | Ty::Assoc(_) => false,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => ground(p, *i, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).all(|&x| ground(p, x, depth + 1)),
        Ty::Struct(s) => {
            let sd = &p.structs[s as usize];
            (sd.base.is_some() || sd.generics.is_empty()) && sd.args.iter().all(|&a| ground(p, a, depth + 1))
        }
        _ => !p.has_param(t),
    }
}

thread_local! {
    /// During a call whose type arguments are written or fixed by literal suffixes.
    /// The solver can match i32 and f64 exactly for these calls.
    pub static EXPLICIT_ARGS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One-way matching of a pattern (an impl's head, over its parameters) against a ground type: `mtch` of the model.
/// Exact: references and pointers agree in mutability, arrays in length, other types are equal. A part of the pattern
/// zustc cannot match exactly (an associated type) matches anything: the head is weakened, never strengthened
fn constrain_open_arg(p: &Program, formal: Ty, actual: Ty, shapes: &mut [Option<Ty>]) -> bool {
    if actual == Ty::Param(crate::program::HOLE) {
        return true;
    }
    match (formal, actual) {
        (Ty::Param(i), _) => {
            let Some(slot) = shapes.get_mut(i as usize) else { return true };
            match *slot {
                None => *slot = Some(actual),
                Some(known) if known == actual || p.fits_holes(actual, known, 0) => {}
                Some(known) if p.fits_holes(known, actual, 0) => *slot = Some(actual),
                Some(known) if ground(p, actual, 0) || ground(p, known, 0) => return false,
                Some(_) => {}
            }
            true
        }
        (Ty::Struct(a), Ty::Struct(b)) => {
            if a == b {
                return true;
            }
            let (a, b) = (&p.structs[a as usize], &p.structs[b as usize]);
            a.base.is_some() && a.base == b.base && a.args.len() == b.args.len() && a.args.iter().zip(&b.args)
                .all(|(&x, &y)| constrain_open_arg(p, x, y, shapes))
        }
        (Ty::Ref(a, x), Ty::Ref(b, y)) | (Ty::Ptr(a, x), Ty::Ptr(b, y)) => {
            a == b && constrain_open_arg(p, *x, *y, shapes)
        }
        (Ty::Slice(x), Ty::Slice(y)) | (Ty::Box(x), Ty::Box(y)) | (Ty::Array(x, _), Ty::Array(y, _)) => {
            constrain_open_arg(p, *x, *y, shapes)
        }
        (Ty::Dyn(_), Ty::Dyn(_)) if ground(p, actual, 0) => {
            p.same_dyn_alias_type(p.partial_subst(formal, shapes), actual)
        }
        (Ty::Assoc(_), _) => true,
        (Ty::Fn(a), Ty::Fn(b)) => a.qualifiers() == b.qualifiers(),
        _ => formal == actual,
    }
}

pub fn mtch(p: &Program, pt: Ty, t: Ty, sol: &mut [Option<Ty>], lenient: bool, depth: u32) -> bool {
    if depth > 64 {
        return true;
    }
    match (pt, t) {
        (Ty::Assoc(_), _) => true,
        (Ty::Param(i), _) => match sol.get(i as usize).copied() {
            // (a const argument zustc could not infer is `()` (`foo(Const)` with `impl<const N: usize> Foo<N> for
            // Const<N>`): it may be any const, the goal weakened as for a defaulted literal)
            // (and the first const value that meets it replaces it, so a where clause on the parameter sees that value)
            Some(Some(Ty::Unit)) if lenient && matches!(t, Ty::Array(Ty::Unit, _)) => {
                sol[i as usize] = Some(t);
                true
            }
            Some(Some(prev)) => prev == t || (lenient && matches!((prev, t), (Ty::Array(Ty::Unit, _), Ty::Unit))),
            Some(None) => {
                sol[i as usize] = Some(t);
                true
            }
            // (a parameter that is not the impl's: `_`)
            None => true,
        },
        (Ty::Ref(m, a), Ty::Ref(n, b)) | (Ty::Ptr(m, a), Ty::Ptr(n, b)) => m == n && mtch(p, *a, *b, sol, lenient, depth + 1),
        (Ty::Slice(a), Ty::Slice(b)) | (Ty::Box(a), Ty::Box(b)) => mtch(p, *a, *b, sol, lenient, depth + 1),
        (Ty::Array(a, n), Ty::Array(b, m)) => {
            if n >= CONST_LEN_BASE {
                // (a const parameter's length: the parameter is the array of that length, as match_ty has it)
                let k = (n - CONST_LEN_BASE) as usize;
                let len = Ty::Array(crate::types::intern(Ty::Unit), m);
                let ok = match sol.get(k).copied() {
                    Some(Some(prev)) => prev == len,
                    Some(None) => {
                        sol[k] = Some(len);
                        true
                    }
                    None => true,
                };
                ok && mtch(p, *a, *b, sol, lenient, depth + 1)
            } else {
                n == m && mtch(p, *a, *b, sol, lenient, depth + 1)
            }
        }
        (Ty::Fn(a), Ty::Fn(b)) => {
            a.qualifiers() == b.qualifiers() && a.params.len() == b.params.len()
                && a.params.iter().zip(&b.params).all(|(&x, &y)| mtch(p, x, y, sol, lenient, depth + 1))
                && mtch(p, a.ret, b.ret, sol, lenient, depth + 1)
        }
        (Ty::Struct(a), Ty::Struct(b)) => {
            if a == b {
                return true;
            }
            let (sa, sb) = (&p.structs[a as usize], &p.structs[b as usize]);
            // (`impl Tr for W` of a generic W, its arguments not written: every instance)
            if sb.base == Some(a) {
                return true;
            }
            match (sa.base, sb.base) {
                (Some(x), Some(y)) if x == y && sa.args.len() == sb.args.len() => {
                    sa.args.iter().zip(&sb.args).all(|(&x, &y)| mtch(p, x, y, sol, lenient, depth + 1))
                }
                (Some(base), _) if p.cow_sized_base == Some(base) => p
                    .cow_match_args(sa, b)
                    .is_some_and(|(pattern, value)| mtch(p, pattern, value, sol, lenient, depth + 1)),
                _ => false,
            }
        }
        (Ty::Dyn(a), Ty::Dyn(b)) if Program::dyn_impl_elided(a, b) => true,
        (Ty::Dyn(a), Ty::Dyn(b)) if a != b && p.has_param(pt) => {
            let mut inferred = sol.to_vec();
            if !p.match_ty_exact(pt, t, &mut inferred) || !p.same_dyn_alias_type(p.partial_subst(pt, &inferred), t) {
                return false;
            }
            sol.copy_from_slice(&inferred);
            true
        }
        // (a goal's i32 / f64 may be an integer / float literal zustc defaulted before an impl could choose its type
        // (`f(0, 2)` with `impl A<isize> for isize`): it matches any integer / float, the goal weakened)
        (_, Ty::I32) if lenient && pt.is_int() => true,
        (_, Ty::F64) if lenient && pt.is_float() => true,
        _ => pt == t,
    }
}

#[cfg(test)]
mod tests {
    use super::{Ans, Cx, FUEL, MEMOIZE_AFTER, Program, Search, Ty, pred_of};

    fn program(source: &str) -> Program {
        program_with_prelude(source, usize::MAX)
    }

    fn program_with_prelude(source: &str, user_items: usize) -> Program {
        let items = crate::lexer::split(source).unwrap();
        let mut summaries = Vec::new();
        for item in &items {
            let owner = crate::ast_summary::owner_of(item, &summaries);
            summaries.push(crate::ast_summary::parse_and_summarize(source, item, owner.as_ref()).unwrap());
        }
        Program::build_with(&items, &mut summaries, false, user_items.min(items.len())).unwrap()
    }

    #[test]
    fn trait_predicates_read_qualified_paths_from_macro_tokens() {
        let p = program("");
        let predicate = pred_of(&p, Ty::U8, "core :: future :: Future", &[]).unwrap();
        assert_eq!(predicate.tr, "Future");
        assert_eq!(predicate.args.as_deref(), Some(&[][..]));
    }

    #[test]
    fn recursive_associated_type_stays_unresolved_during_inference() {
        let p = program(
            "trait Project { type Item; }
             struct Recursive<T>(T);
             impl<T> Project for Recursive<T> { type Item = <Recursive<T> as Project>::Item; }
             struct Single<T>(T);
             impl<T> Project for Single<T> { type Item = T; }",
        );
        let env = crate::program::TyEnv::default();
        let mut solver = crate::solver::Solver::new(&p, &env);
        let element = solver.var();
        let recursive = solver.adt(p.struct_index["Recursive"], vec![element]);
        let item = solver.assoc_var(recursive, "Item").unwrap();
        solver.finish_assocs();
        assert!(solver.resolve(item).is_none());

        let single = solver.adt(p.struct_index["Single"], vec![element]);
        let item = solver.assoc_var(single, "Item").unwrap();
        let concrete = solver.known(Ty::U8);
        solver.unify(element, concrete);
        assert_eq!(solver.resolve(item), Some(Ty::U8));
    }

    #[test]
    fn default_call_exclusion_requires_concrete_function_pointer_types() {
        let p = program("trait Choose<T> {} impl Choose<u8> for fn(u16) {} impl Choose<fn(u16)> for () {}");
        let callback = |param| Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe: false, params: vec![param], ret: Ty::Unit }));
        let generic = callback(Ty::Struct(p.placeholder(0, 0, "T", &[])));
        assert!(!p.tdb.excludes_default_call(&p, generic, "Choose", &[Ty::U8], true));
        assert!(!p.tdb.excludes_default_call(&p, Ty::Unit, "Choose", &[generic], true));
        assert!(!p.tdb.excludes_default_call(&p, callback(Ty::U16), "Choose", &[Ty::U8], true));
        assert!(p.tdb.excludes_default_call(&p, callback(Ty::Bool), "Choose", &[Ty::U8], true));
    }

    #[test]
    fn repeated_obligations_reuse_their_proofs() {
        let p = program("trait A {} trait B {} impl A for () {} impl B for () {}
            impl<T: A + B> A for [T; 1] {} impl<T: A + B> B for [T; 1] {}");
        let mut ty = Ty::Unit;
        for _ in 0..22 {
            ty = Ty::Array(crate::types::intern(ty), 1);
        }
        let mut cx = Cx { db: &p.tdb, p: &p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        assert_eq!(cx.solve_pred(FUEL, &pred_of(&p, ty, "A", &[]).unwrap()), Ans::Yes);
        assert!(cx.steps < 256, "visited {} goals", cx.steps);
    }

    #[test]
    fn reflexive_conversion_proofs_require_a_sized_type_without_erased_lifetimes() {
        let p = program("trait Object {} struct Tag; struct Owned(Box<dyn Object>); struct Borrowed<'a>(&'a str);
            fn placeholders<T, U: ?Sized>() {}");
        let resolve = |name: &str| p.resolve_g(&super::TySyn::Named(name.into()), &[]).unwrap();
        let tag = resolve("Tag");
        let owned = resolve("Owned");
        let borrowed = resolve("Borrowed");
        let function = p.index["placeholders"];
        let rigid = Ty::Struct(p.placeholder(function, 0, "T", &[]));
        let maybe_unsized = Ty::Struct(p.placeholder(function, 1, "U", &["?Sized".to_string()]));
        let slice = Ty::Ref(false, crate::types::intern(Ty::Str));
        let mut cx = Cx { db: &p.tdb, p: &p, search: Search::default(), steps: 0, strict: true, rigid_env: false, norm_depth: 0 };
        for trait_name in ["From", "Into"] {
            for ty in [Ty::Unit, tag, owned, rigid] {
                assert_eq!(cx.solve(FUEL, ty, trait_name, trait_name, Some(&[ty])), Ans::Yes);
            }
            for ty in [Ty::Str, slice, borrowed, maybe_unsized] {
                assert_ne!(cx.solve(FUEL, ty, trait_name, trait_name, Some(&[ty])), Ans::Yes);
            }
        }
    }

    #[test]
    fn boxed_error_conversion_proofs_require_the_objects_bounds() {
        let source = "struct Owned(Box<dyn Error + Send + Sync>); impl Error for Owned {}
            struct Borrowed<'a>(&'a str); impl Error for Borrowed<'_> {}
            struct ThreadLocal(*mut u8); impl Error for ThreadLocal {}
            struct Missing;";
        let user_items = crate::lexer::split(source).unwrap().len();
        let p = program_with_prelude(&format!("{source} trait Error {{}}"), user_items);
        let holds = |name: &str, bound| {
            let ty = p.resolve_g(&super::TySyn::Named(name.into()), &[]).unwrap();
            p.tdb.holds_exact(&p, ty, bound)
        };
        let thread_safe = "Into<Box<dyn Error + Send + Sync>>";
        assert_eq!(holds("Owned", thread_safe), Ans::Yes);
        assert_eq!(holds("ThreadLocal", "Into<Box<dyn Error>>"), Ans::Yes);
        for name in ["Borrowed", "ThreadLocal", "Missing"] {
            assert_ne!(holds(name, thread_safe), Ans::Yes);
        }
        assert_ne!(holds("Owned", "Into<Box<dyn Error + Send>>"), Ans::Yes);
    }

    #[test]
    fn a_cycle_cut_does_not_hide_a_sibling_proof() {
        let p = program("trait A {} trait B {} trait Root {} trait Through {}
            impl<T: B> A for T {} impl<T: A> B for T {}
            impl A for () {} impl<T: B> Through for T {} impl<T: A + Through> Root for T {}");
        let goal = pred_of(&p, Ty::Unit, "Root", &[]).unwrap();
        let mut cx = Cx { db: &p.tdb, p: &p, search: Search::default(), steps: MEMOIZE_AFTER, strict: true, rigid_env: false, norm_depth: 0 };
        assert_eq!(cx.solve_pred(FUEL, &goal), Ans::Yes);
        assert!(cx.search.cycle_cuts > 0);
        assert_eq!(p.tdb.holds(&p, Ty::Bool, "Root"), Ans::No);
    }

    #[test]
    fn normalization_uses_all_trait_arguments() {
        let p = program("trait Select<T> { type Output; }
            impl Select<u8> for () { type Output = u8; }
            impl Select<u16> for () { type Output = u16; }
            trait Outer { type Output; }
            impl<T: Select<u16>> Outer for [T; 1] { type Output = <T as Select<u16>>::Output; }");
        let answer = |bound| p.tdb.holds(&p, Ty::Unit, bound);
        assert_eq!(answer("Select<u8, Output = u8>"), Ans::Yes);
        assert_eq!(answer("Select<u16, Output = u16>"), Ans::Yes);
        assert_eq!(answer("Select<u16, Output = u8>"), Ans::No);
        assert_eq!(answer("Select<u32, Output = u8>"), Ans::No);
        assert_eq!(p.tdb.normalize(&p, Ty::Unit, "Output", Some("Select")), None);
        let array = Ty::Array(crate::types::intern(Ty::Unit), 1);
        assert_eq!(p.tdb.holds(&p, array, "Outer<Output = u16>"), Ans::Yes, "{:?}", p.tdb.clauses["Outer"]);
        assert_eq!(p.tdb.holds(&p, array, "Outer<Output = u8>"), Ans::No);
    }

    #[test]
    fn associated_equalities_determine_impl_parameters() {
        let p = program("trait Source { type Value; }
            impl Source for () { type Value = bool; }
            impl Source for bool { type Value = u8; }
            trait Good {} impl Good for u8 {}
            trait Output { type Value; }
            impl<T: Source<Value = U>, U: Source<Value = V>, V: Good> Output for [T; 1] { type Value = V; }
            trait Reversed { type Value; }
            impl<V: Good, U: Source<Value = V>, T: Source<Value = U>> Reversed for [T; 1] { type Value = V; }
            trait Reject {}
            impl<T: Source<Value = U>, U: Good> Reject for [T; 1] {}");
        let array = Ty::Array(crate::types::intern(Ty::Unit), 1);
        assert_eq!(p.tdb.holds(&p, array, "Reject"), Ans::No);
        assert_eq!(p.tdb.holds(&p, array, "Output<Value = u8>"), Ans::Yes);
        assert_eq!(p.tdb.holds(&p, array, "Reversed<Value = u8>"), Ans::Yes);
        assert_eq!(p.tdb.holds(&p, array, "Output<Value = bool>"), Ans::No);
        assert!(p.tdb.select(&p, array, "Reject", None).is_none());
        assert!(p.tdb.select(&p, array, "Output", None).is_some());
    }

    #[test]
    fn layout_auto_proofs_share_repeated_fields_and_discard_open_cycles() {
        use super::{FutureLayoutSearch, TySyn};
        let mut src = String::from("struct Node0; struct A(Box<B>, *const u8); struct B(Box<A>);");
        for i in 1..=20 {
            let prev = i - 1;
            src.push_str(&format!("struct Node{i}(Box<Node{prev}>, Box<Node{prev}>);"));
        }
        let p = program(&src);
        let layout = FutureLayoutSearch {
            fuel: super::FUTURE_LAYOUT_FUEL.into(), outputs: Default::default(),
            auto_fuel: 64.into(), auto_cycles: 0.into(), auto_proofs: Default::default(),
        };
        let search = Search { future_layout: Some(&layout), ..Search::default() };
        let cx = Cx { db: &p.tdb, p: &p, search, steps: 0, strict: false, rigid_env: false, norm_depth: 0 };
        let send = |name: &str| cx.auto_goal(p.resolve_g(&TySyn::Named(name.into()), &[]).unwrap(), "Send", &[]);
        assert_eq!(send("Node20"), Ans::Yes);
        assert_eq!(send("A"), Ans::No);
        assert_eq!(send("B"), Ans::No);
    }

    #[test]
    fn explicit_auto_impl_needs_its_parameter_bounds() {
        use super::TySyn;
        let p = program("trait Allowed {} struct A; struct B; impl Allowed for A {}
            trait Missing {} struct Table<T>(T); unsafe impl<T: Allowed + Send> Send for Table<T> {}
            struct Blocked<T>(T); unsafe impl<T: Missing> Sync for Blocked<T> {}");
        let wrap = |name: &str, arg: &str| p.resolve_g(&TySyn::App(name.into(), vec![TySyn::Named(arg.into())]), &[]).unwrap();
        assert_eq!(p.tdb.holds_auto_with(&p, wrap("Table", "A"), "Send", &[]), Ans::Yes);
        assert_ne!(p.tdb.holds_auto_with(&p, wrap("Table", "B"), "Send", &[]), Ans::Yes);
        assert_eq!(p.tdb.holds_auto_with(&p, wrap("Blocked", "A"), "Sync", &[]), Ans::No);
    }

    #[test]
    fn indexed_goals_preserve_generic_and_blanket_impls() {
        use super::{INDEX_IMPLS_AFTER, TySyn};

        let mut source = String::from("trait Projected { type Output; }
            trait Marker {} struct Open; impl Marker for Open {} struct Missing;
            impl<T: Marker> Projected for T { type Output = bool; }
            struct Wrapped<T>(T);
            impl<T> Projected for Wrapped<T> { type Output = T; }");
        for i in 0..=INDEX_IMPLS_AFTER {
            source.push_str(&format!("struct Other{i}; impl Projected for Other{i} {{ type Output = u8; }}"));
        }
        let p = program(&source);
        let wrapped = p.resolve_g(&TySyn::App("Wrapped".into(), vec![TySyn::Prim(Ty::U16)]), &[]).unwrap();
        let open = p.resolve_g(&TySyn::Named("Open".into()), &[]).unwrap();
        let missing = p.resolve_g(&TySyn::Named("Missing".into()), &[]).unwrap();
        assert_eq!(p.tdb.holds(&p, wrapped, "Projected"), Ans::Yes);
        assert_eq!(p.tdb.holds(&p, open, "Projected"), Ans::Yes);
        assert_eq!(p.tdb.holds(&p, missing, "Projected"), Ans::No);
        assert_eq!(p.tdb.normalize(&p, wrapped, "Output", Some("Projected")), Some(Ty::U16));
        assert_eq!(p.tdb.normalize(&p, open, "Output", Some("Projected")), Some(Ty::Bool));
    }

    #[test]
    fn default_hasher_hidden() {
        use super::hide_default_hasher as h;
        assert_eq!(h("HashMap<u8, String, RandomState>"), "HashMap<u8, String>");
        assert_eq!(h("HashSet<HashMap<(u8, é), Vec<u8>, RandomState>, RandomState>"), "HashSet<HashMap<(u8, é), Vec<u8>>>");
        assert_eq!(h("HashMap<u8, u8, Fnv>"), "HashMap<u8, u8, Fnv>");
        assert_eq!(h("MyHashMap<u8, RandomState>"), "MyHashMap<u8, RandomState>");
        assert_eq!(h("&HashSet<u8, RandomState>: Extend<u16>"), "&HashSet<u8>: Extend<u16>");
    }

    #[test]
    fn display_names() {
        assert_eq!(super::display_name("a__b__Hidden"), "Hidden");
        assert_eq!(super::display_name("Vec<m__Foo>"), "Vec<Foo>");
        assert_eq!(super::display_name("__CowStr"), "__CowStr");
        assert_eq!(super::display_name("T#"), "T");
        assert_eq!(super::display_name("__u_Error"), "Error");
        assert_eq!(super::display_name("snake_case__Item"), "Item");
    }

    /// The tables of `Res.and` / `Res.or` in Solver.lean, case by case
    #[test]
    fn and_or_tables() {
        use Ans::*;
        let all = [Yes, No, Overflow];
        let and = |a, b| match (a, b) {
            (Yes, Yes) => Yes,
            (Yes, No) => No,
            (Yes, Overflow) => Overflow,
            (No, _) => No,
            (Overflow, Yes) => Overflow,
            (Overflow, No) => No,
            (Overflow, Overflow) => Overflow,
        };
        let or = |a, b| match (a, b) {
            (No, No) => No,
            (No, Yes) => Yes,
            (No, Overflow) => Overflow,
            (Yes, _) => Yes,
            (Overflow, No) => Overflow,
            (Overflow, Yes) => Yes,
            (Overflow, Overflow) => Overflow,
        };
        for a in all {
            for b in all {
                assert_eq!(a.and(b), and(a, b));
                assert_eq!(a.or(b), or(a, b));
            }
        }
    }
}

#[path = "traits_penc.rs"]
mod penc_impl;
