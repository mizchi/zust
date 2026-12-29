//! Region checking against signatures (issue #1): NLL's check of universal regions.
//!
//! `Ty` carries no regions. Here, in a function that has regions in its signature, each value of interest gets a
//! *region tree*: one region variable per region slot of its type (see `types::RSigSyn`; a reference's region, then
//! its pointee's; a struct's lifetime parameters, then its type arguments'). Lowering relates the trees where values
//! flow (a `let`, an assignment, a call's arguments and result, the returned value) with outlives constraints
//! `a: b`, following variance. The regions of the signature are universal; the function may only assume the
//! relations among them that its declaration and the types of its parameters imply. When the constraints require
//! `'a: 'b` of two universal regions without that, it is "lifetime may not live long enough".
//!
//! NLL's constraints between regions hold at every point (only liveness is per point), and a universal region holds
//! the whole body, so this check needs no control flow: it is reachability in the constraint graph from each
//! universal region (as rustc's `check_universal_regions`).
//!
//! What is not followed (a coercion that changes the shape of a type, a pattern that binds by parts, a closure, a
//! generic function's instance, a type the summaries cannot map) has no tree, and constraints touching it are left
//! out: an error is reported only when the constraints that are known require it.

use super::{Cx, Loc, Sp};
use crate::fxhash::FxMap as HashMap;
use crate::parse::{Expr, GArg, Stmt, Ty as PTy};
use crate::program::{adt_region_count as lts_of, adt_shape as adt, Program, RegionCodes as Codes, VarianceCache};
pub use crate::program::Var;
use crate::types::{is_bound_code, RSigSyn, Ty, R_BOUND, R_BOUND_N, R_DYN_ARGS, R_DYN_DEFAULT, R_ELIDED, R_ELIDED_ADT, R_FN, R_STATIC, R_UNKNOWN};

/// Region variables of a value, aligned with the region slots of its type
pub type RT = Vec<u32>;
/// `'static`
pub const STATIC: u32 = 0;

/// The region check of one function. What it tracks is in `st`, made when the check first writes it: a function the
/// check leaves out (most of them: the gate, generic instances, the prelude) makes and drops none of it
#[derive(Default)]
pub struct Rg {
    pub on: bool,
    /// The function may be checked (its own body, not a closure's), though the gate may have left it out
    pub eligible: bool,
    /// The `let` being lowered: where an error is reported for what has no position of its own (a block)
    pub let_sp: Sp,
    /// The function's own definition (of an instance: the generic one) and an instance's type arguments
    pub base: u32,
    pub inst_args: Vec<Ty>,
    /// A function the gate left out: how its receiver elides (`&self`), and whether another receiver leaves the
    /// result's regions unknown, for a check begun later (rg_late_on)
    pub late: Option<(bool, bool)>,
    /// A closure's body: its region signature (codes CLO_P + i: a region the bound binds, a placeholder; CLO_E + i:
    /// one from outside the closure)
    pub closure: Option<Box<crate::program::CloRg>>,
    /// The check is on from the function's start whatever the gate says (compile's second run); the check began late
    /// (rg_late_on); a local bound before it with no tree was met (the function is compiled again)
    pub force: bool,
    /// The result is `impl Trait + 'static`: its hidden type's regions are 'static whatever the parameters are
    pub static_opaque: bool,
    /// The result is `impl Trait + 'a` of a lifetime other than 'static (`+ '_` too): its hidden type outlives 'a, so
    /// each region of a value returned must (rustc's E0309 / E0311 of a type parameter in it, `fn f<'a, T>(x: T, r:
    /// &'a u8) -> impl Sized + 'a { (x, r) }`, suggestions/lifetimes/issue-105544.rs). The lifetime as written, and
    /// its region (rg_begin: the elision's for `'_`); each of them where it writes more than one (`+ 'a + 'b`: the
    /// hidden type outlives both, so returning a `&'a u8` needs 'a: 'b)
    pub opaque_lt: Vec<String>,
    pub opaque_lt_r: Vec<u32>,
    /// That `'_` is 'static: of a free fn whose one parameter with lifetimes writes only `'static` (`fn f<T>(x: T, r:
    /// &'static ()) -> impl Sized + '_`; rustc's elision takes each parameter's lifetimes, not a `Box<dyn Tr>`'s
    /// default): its hidden type outlives 'static, as of `+ 'static` (rg_begin, E0310)
    pub opaque_anon_static: bool,
    /// Before edition 2024, the lifetimes an `impl Trait` result's bounds name (opaque_captures): each region of its
    /// hidden type must be one of them or 'static (rustc's member constraints, E0700). Those a `use<..>` list names;
    /// "*" for every lifetime in scope (edition 2024, a trait's method or its impl's)
    pub member_lts: Option<Vec<String>>,
    /// With member_lts, bounds that name no lifetime, written or elided (`-> impl Tr`): the hidden type's regions are
    /// none the signature's elision gives, of `&self` (`fn f(&self, b: &u8) -> impl Tr { b }`)
    pub member_unwritten: bool,
    /// Keep this flag outside the lazy region state. Every body sets it,
    /// including functions with no regions to check.
    pub erased_future: bool,
    /// The bounds of an `impl Trait` result that bind lifetimes of their own (`-> impl for<'a> MyTrait<&'a str>`), of a
    /// trait an impl of which relates regions (TraitDb::lt_traits): its hidden type must implement each for every such
    /// lifetime (rg_opaque_obligations)
    pub opaque_hr: Vec<String>,
    /// The associated type bindings of an `impl Trait` result whose values name regions (`-> impl Iterator<Item =
    /// &'static u8>`, `Item = Box<dyn Foo>`): the trait, the associated type, the value as written. The value of the
    /// hidden type's impl must be the same type, region for region (rg_opaque_bindings)
    pub opaque_binds: Vec<(String, String, PTy)>,
    /// What those bindings make equal: a region of the impl's value (of the result's tree) and one of the value
    /// written, related at each value returned (rg_ret_at), where rustc reports them
    pub opaque_eqs: Vec<(u32, u32)>,
    /// What the header of that impl declares of its type parameters, `T: 'a` and `T::Item: 'a`
    /// (Program::assoc_ty_outlives): a region of the parameter's type in the hidden type (or of what its projection
    /// gives) and the region it must outlive, related where those pairs are
    pub opaque_outs: Vec<(u32, u32)>,
    /// The hidden type's own regions, fresh, which those pairs are of, where the result's tree is not (one the
    /// signature's codes give, `'_` for each region of `-> impl Trait + '_`): each value returned flows to it too
    pub opaque_tree: Option<RT>,
    pub began_late: bool,
    /// A borrow error of a fn whose region check did not follow all of it, where the check decides what a copy out of
    /// a type parameter's values holds (BorrowedContents::Parameter): the fn again, checked from its start
    pub for_copies: bool,
    /// An error of the signature's well-formedness found at the start (rg_adt_bounds): reported at the fn
    pub early_err: Option<String>,
    pub rerun: bool,
    /// Nesting of call_fn (this and what follows: where lowering is, written whether the check is on or not)
    pub depth: u32,
    /// The lifetimes a path call writes on its type (`A::<'a>::new(..)`, `<A<'a> as Tr>::f(..)`): (the call's depth
    /// in call_fn, the callee, the lifetimes in the type's order). rg_call gives them to the impl's lifetimes
    pub call_self: Option<(u32, u32, Vec<String>)>,
    /// The expression whose call's tree was taken last (rg_took_call), and the depth it was taken at: a method call
    /// lowered as another expression (`x.m()` of an `x: &()` through `(&*x).m()`) gives the original that tree too
    pub last_took: Option<(usize, u32)>,
    /// The type arguments such a path writes on its type, when one of them has a fn pointer type (`Foo::<One>::new(..)`
    /// with `type One = for<'a> fn(&'a (), &'a ())`): rg_call gives the impl's type parameters their trees, with what
    /// the fn pointer types bind
    pub call_self_tys: Option<(u32, u32, Vec<PTy>)>,
    /// The lifetimes a path call writes for the fn's own (`lt::<'a>()`, of a fn with no late-bound lifetime), the same
    /// way: rg_call gives them to the callee's own lifetimes, in order
    pub call_fn_lts: Option<(u32, u32, Vec<String>)>,
    /// The receiver of the method call being lowered, as passed, and its position
    pub recv: Option<(RT, Sp)>,
    /// The last scrutinee's tree; the part of it the pattern being bound matches, and the region of the reference
    /// matched through last (bindings in it are by reference)
    pub scrut: Option<(Ty, RT)>,
    pub pat: Option<(Ty, RT)>,
    pub pat_ref: Option<u32>,
    /// The method call being made (call_fn is given no span for it)
    pub call_sp: Sp,
    /// The elements' tree of the array or slice a slice pattern matches
    pub pat_elem: Option<(Ty, RT)>,
    /// The call being made is of a closure made where nothing was expected (by its definition): the regions of its
    /// signature are one for all its calls (clo_shared)
    pub shared_clo: Option<(u32, Option<usize>)>,
    /// An `async fn`'s body, the closure its future runs (async_body): its address. Its result is the fn's written
    /// output, of the fn's regions (rg_closure_sig)
    pub async_body: usize,
    /// That `async fn`'s output is an `impl Trait` (CloRg::opaque, rg_closure_sig): before edition 2024 for a fn that
    /// is not generic, the lifetimes its bounds name (opaque_captures); the `+ 'a` bounds' lifetimes ('static too)
    pub async_opaque: Option<(Option<Vec<String>>, Vec<String>)>,
    /// Within that body's closure: where the flows of its result are, the fn's body (rustc's span of the errors of
    /// its hidden type)
    pub opaque_at: Option<Sp>,
    /// The state of the check (RgSt), read through Deref: a function that never writes it reads an empty one
    pub st: Option<Box<RgSt>>,
}

impl std::ops::Deref for Rg {
    type Target = RgSt;
    #[inline]
    fn deref(&self) -> &RgSt {
        match &self.st {
            Some(b) => b,
            None => empty_st(),
        }
    }
}

impl std::ops::DerefMut for Rg {
    #[inline]
    fn deref_mut(&mut self) -> &mut RgSt {
        self.st.get_or_insert_with(Default::default)
    }
}

impl Rg {
    /// Whether the state was made (written)
    pub fn has_st(&self) -> bool {
        self.st.is_some()
    }
}

/// The state of a function whose check wrote nothing (never written)
fn empty_st() -> &'static RgSt {
    static E: std::sync::LazyLock<RgSt> = std::sync::LazyLock::new(RgSt::default);
    &E
}

/// What the region check of a function tracks (Rg::st)
#[derive(Default)]
pub struct RgSt {
    /// Whether a bound's trait asks 'static of its `Self`, through its supertraits (`trait Animal<X>: 'static`), by
    /// the trait's name (bound_self_static)
    pub self_static: HashMap<String, bool>,
    /// Inferred trait lifetimes of stable local values. Each slot names the first
    /// slot in the same equality group of the selected impl.
    pub dyn_inference_groups: Vec<(Loc, Vec<Option<usize>>)>,
    /// Immutable copies of trait objects and the original place carrying their trait arguments.
    pub dyn_origins: Vec<(Loc, Loc)>,
    /// Locals a `let` with no type written bound to a fn item, by the item: their type is the item's own,
    /// `fn() {foo}`, not the fn pointer it coerces to. With `false`, the item is inside the value (`let v =
    /// vec![foo];`, `let o = Some(foo);`)
    pub fn_item_locals: Vec<(Loc, u32, bool)>,
    /// Trait-object origins in immutable tuples, indexed by each field's position.
    pub(super) dyn_tuples: Vec<(Loc, Vec<Option<super::DynTupleField>>)>,
    /// Fixed unnamed trait arguments of local values, by their position in the trait.
    dyn_lifetimes: Vec<(Loc, usize, u32)>,
    /// A closure's body (Rg::closure is set)
    pub in_closure: bool,
    /// That closure is an `async fn`'s body (CloRg::async_body): the function's placeholders are of the function's
    /// own regions there, as in its body, not from outside
    pub async_closure: bool,
    /// Region variables made (0 is `'static`)
    pub n: u32,
    /// The universal regions (not `'static`), with their names
    pub univ: Vec<(u32, String)>,
    /// The placeholders of the instance's type parameters (zustc check of a generic fn nothing calls), with their
    /// universal regions: a placeholder's region is the same wherever its type is
    pub ph: Vec<(u32, u32)>,
    /// A placeholder's associated type's universal region, and the regions it is of (its placeholder's, its bound's
    /// lifetimes'): it outlives what they all outlive
    pub proj_comps: Vec<(u32, Vec<u32>)>,
    /// Those regions by their placeholder's region and the associated type's name: a signature's `V::Output` is of
    /// the placeholder its type arguments' trees give V (the instance's own `T`, or a callee's `V` that a caller's `U`
    /// fills: `take::<U>(x)` with `fn take<V: Tr>(_: &V::Out)`)
    pub assoc_regs: Vec<(u32, String, u32)>,
    /// A parameter's or the result's type is not followed: what the signature implies is not all known
    pub implied_partial: bool,
    /// The function's where clauses on a type that is no type parameter (`&'max G: Get`): the type, its tree as
    /// written, and the traits it is bounded by
    pub where_trees: Vec<(Ty, RT, Vec<String>)>,
    /// Outlives relations among universal regions the function may assume (a: b)
    pub known: Vec<(u32, u32)>,
    /// Constraints a: b, with where they come from
    pub edges: Vec<(u32, u32, Sp)>,
    /// Argument and call sites where a reference parameter requires 'static.
    static_args: Vec<(Sp, Sp)>,
    /// Input regions required to be static by an invariant mutable argument.
    invariant_static: Vec<u32>,
    pub locals: HashMap<Loc, RT>,
    /// Invariant reborrows from parameter patterns, keyed by binding.
    pub ref_mut_params: Vec<(Loc, Sp)>,
    /// The trees of call results (by the address of the call expression)
    pub calls: HashMap<usize, (Ty, RT)>,
    /// The result of the last call lowered (at the depth of call_fn it was made at)
    pub last_call: Option<(u32, Ty, RT)>,
    /// The tree of the return type
    pub ret: Option<RT>,
    /// `&a` expressions (their addresses) lowered as a deref coercion, with the derefs past a's: the pointer `a: &T`
    /// holds (`*a: &T` of `a: &&T` ..), where a `&T` is expected. Their tree is a's, less those derefs' regions
    pub coerced: Vec<(usize, usize)>,
    /// The function's own lifetime parameters (in `RSigSyn::lts` order)
    pub lts: Vec<u32>,
    pub lt_names: Vec<String>,
    pub(super) variance: VarianceCache,
    /// Borrows of what the function owns (a local, not through a reference): (region, the place's text, where)
    pub loans: Vec<(u32, String, Sp)>,
    /// Instantiating a type written in a body (`let` annotation, cast): a trait object's default lifetime is inferred
    pub dyn_infer: bool,
    /// ZUSTC_RG_DEBUG: the kinds of values not followed
    pub missed: Vec<&'static str>,
    /// A match lowered as another (its or-pattern arms with guards split): the one lowered
    pub alias: HashMap<usize, &'static Expr>,
    /// Values of no region borrowed as temporaries no constant promotion makes static (`&(x + 1)`, `&(5.f())`)
    pub temps: HashMap<usize, Ty>,
    /// Where values are returned (a borrow that escapes there is reported there: E0515)
    pub ret_sps: Vec<Sp>,
    /// The constraints the returned values make (ranges of edges, rg_ret): they hold where the value is returned,
    /// not before (Polonius Alpha's location-sensitive constraints, issue #1). A reborrow that must outlive a universal
    /// region only through them is live while what holds it is, not to the function's end (Rg::forever)
    pub ret_edges: Vec<(usize, usize)>,
    /// A closure's body: the locals that are its captures, the region its environment is borrowed for, the regions
    /// from outside
    pub cap_locs: Vec<Loc>,
    pub env_r: u32,
    pub externals: Vec<u32>,
    pub named_external: Vec<u32>,
    /// A closure's body: the regions its codes name (CLO_U: of the function it is in, related as there)
    pub clo_regs: Vec<(u8, u32)>,
    pub outer_univ: Vec<u32>,
    /// A closure in another's body: the regions which that one leaves to its caller to relate (CloRg::open)
    pub open: Vec<(u32, u32)>,
    /// CLO_S regions: only borrows of what the closure owns must not reach them
    pub soft: Vec<u32>,
    /// While a callee's fn pointer parameter is instantiated for a fn item passed to it: the region its type binds
    /// (`for<'cx> fn(&'cx S) -> &'static S`) is a placeholder, the same for each it binds (inst)
    pub bound_univ: Option<u32>,
    /// While a fn pointer type's parameters are instantiated: the regions it binds there; while its result is: the
    /// one of them its elided regions are (`fn(&u32) -> &u32` is `for<'x> fn(&'x u32) -> &'x u32`), when there is one
    pub fn_bound: Option<Vec<u32>>,
    pub fn_bound_ret: Option<u32>,
    /// The regions a fn pointer's or fn item's type binds (its own lifetimes, those elided in it, those `for<..>`
    /// binds): a call through a local of that type takes them afresh (rg_fnptr_call)
    pub late_bound: Vec<u32>,
    /// The placeholders of trait obligations' binders (rg_obligation): the variable, the last variable made before
    /// the obligation (those up to it are of the outer universe: none may be the placeholder), where, and the trait
    pub hr: Vec<(u32, u32, Sp, String)>,
    /// Trait obligations whose impl is not general enough as their types show (a fn pointer type's binder against
    /// a region of the impl's that is not bound there): where, and the message
    pub hr_errs: Vec<(Sp, String)>,
    /// The regions of an `impl Trait` result's hidden type (Rg::member_lts), and the regions each must be one of: the
    /// lifetimes its bounds name, and 'static
    pub members: Vec<u32>,
    pub member_choices: Vec<u32>,
    /// Where their errors are, if not at the latest flow into them: an `async fn`'s body (Rg::opaque_at)
    pub member_at: Option<Sp>,
    /// How deep rel is in fn pointer types (rel_fn)
    pub fn_depth: u32,
    /// The pairs of regions (the value's, the place's, the variance) rel_fn relates within the outermost fn pointer
    /// types being related, for what their binders force on each other at its end (rel_fn_binders)
    pub fn_pairs: Vec<(u32, u32, Var)>,
    /// How deep inst is in fn pointer types written with codes, and the variables of the lifetimes the outermost of them
    /// binds by name (R_BOUND_N)
    pub fn_inst: u32,
    pub bound_n: Vec<(u8, u32)>,
    /// How deep imp is in fn pointer types
    pub imp_in_fn: u32,
    /// The variables of callees' lifetimes made at calls: regions a fn pointer type that names them does not bind
    pub call_lts: Vec<u32>,
    /// The universal regions that stand for a region a fn pointer type binds (rg_call's bound_ph, a `let`'s fn item)
    pub bound_univs: Vec<u32>,
    /// Rg::wf: imp's relations are required, at this span (not those of the fields: wf_declared)
    pub wf_sp: Option<Sp>,
    pub wf_no_fields: bool,
    /// An impl's method: the tree of its self type (what `Self { .. }` builds)
    pub self_tree: Option<(Ty, RT)>,
    /// The region of each reborrow through a reference (`&mut *x`, `&v[0]` with v a reference), by the address of
    /// its place: one that must outlive a universal region lives to the function's end (Rg::forever)
    pub reborrows: Vec<(usize, u32)>,
    /// Borrows of places the function owns, as reborrows (Rg::holders only: the region check reports those that
    /// outlive the function)
    pub owned_borrows: Vec<(usize, u32)>,
    /// A closure's body: the regions of its captures of the function's locals (from outside)
    pub cap_regions: Vec<u32>,
    /// What imp finds of a struct's type below its own regions (its type arguments' and fields' relations), as
    /// positions in its tree (u32::MAX: 'static), by (struct, depth, wf_no_fields); None: not by positions alone
    pub imp_cache: HashMap<(u32, u32, bool), Option<Vec<(u32, u32)>>>,
    /// The relations imp_rel makes, while imp computes entries of imp_cache
    pub imp_rec: Vec<Vec<(u32, u32)>>,
    /// imp_cache was taken from Insts (rg_begin), to be put back
    pub imp_taken: bool,
    pub clo_shared: Vec<(u32, Vec<u32>)>,
    /// The trees of the type arguments of such a closure's calls (its parameters' and result's types)
    pub clo_targs: Vec<(u32, Vec<Option<RT>>)>,
}

/// Closure region codes (Rg::closure): a placeholder (a region the expected signature binds), one from outside
pub const CLO_P: u8 = 0;
pub const CLO_E: u8 = 0x40;
/// A region of the function the closure is in (a universal one there): related as that function knows
pub const CLO_U: u8 = 0x80;
/// A region of the result of a closure whose signature may come from an expected type it is coerced to: nothing the
/// closure owns may be borrowed for it, what else it is related to is not known
pub const CLO_S: u8 = 0xC0;

// Capture codes reuse the placeholder range for regions bound by a captured fn pointer's own type.
// The captures and the closure signature have separate binders.
const CAP_BOUND_END: u8 = CLO_E;

const REF_WITH_ELIDED_LIFETIMES: u8 = 2;
const REF_TO_TYPE_PARAMETER: u8 = 3;
const CAPTURE_OUTPUT_INDEPENDENT: u8 = 0x40;

fn type_parameter(syntax: &crate::types::TySyn, generics: &[(String, Vec<String>)]) -> bool {
    matches!(syntax, crate::types::TySyn::Named(name) if generics.iter().any(|(param, _)| param == name))
}

/// A callable result can carry regions from its fixed type arguments
/// without borrowing for a lifetime bound by the callable signature.
fn independent_callable_output(prog: &Program, output: &crate::types::TySyn, generics: &[(String, Vec<String>)], depth: usize) -> bool {
    use crate::types::TySyn;
    if depth > 12 {
        return false;
    }
    match output {
        TySyn::Prim(ty) => count(prog, *ty, 0) == Some(0),
        TySyn::Named(_) => type_parameter(output, generics),
        TySyn::App(name, args) if matches!(name.as_str(), "Option" | "Result")
            && prog.struct_index.get(name).is_some_and(|&id| prog.is_prelude_ty(Ty::Struct(id))) => {
            args.iter().all(|arg| independent_callable_output(prog, arg, generics, depth + 1))
        }
        TySyn::Tuple(elements) => elements.iter().all(|element| independent_callable_output(prog, element, generics, depth + 1)),
        _ => false,
    }
}

/// Elided input borrows of a callable bound. Lifetimes inside a generic
/// argument such as `T` in `FnOnce(&mut T)` belong to the argument type.
fn elided_callable_inputs(prog: &Program, t: Ty, bound: &str, generics: &[(String, Vec<String>)]) -> Option<Vec<usize>> {
    if !matches!(t, Ty::Fn(_) | Ty::Ref(..)) || !bound.contains('&') || bound.contains('\'') {
        return None;
    }
    let (_, inputs, output) = crate::ast_summary::parse_fn_bound(bound)?;
    let mask: Vec<_> = inputs.iter().map(|input| match input {
        crate::types::TySyn::Ref(_, inner) if type_parameter(inner, generics) => REF_TO_TYPE_PARAMETER,
        crate::types::TySyn::Ref(..) => 1,
        _ => 0,
    }).collect();
    callable_input_slots(prog, t, &mask, independent_callable_output(prog, &output, generics, 0))
}

/// A capture's codes that begin with what its type parameter's callable bound says of a fn pointer given for it
/// (rg_callable_param_caps): R_FN, the input count and output independence bit, a byte for each input's reference kind,
/// whether a tree follows, and the tree's codes. Without the mark the codes are the tree's.
fn cap_split(cs: Option<Vec<u8>>) -> (Option<Vec<u8>>, Option<Vec<u8>>, bool) {
    match cs {
        Some(cs) if cs.first() == Some(&R_FN) => {
            let header = cs.get(1).copied().unwrap_or(0);
            let n = (header & 0x3F) as usize;
            let Some(mask) = cs.get(2..2 + n) else { return (None, None, false) };
            let tree = (cs.get(2 + n) == Some(&1)).then(|| cs[3 + n..].to_vec());
            (Some(mask.to_vec()), tree, header & CAPTURE_OUTPUT_INDEPENDENT != 0)
        }
        cs => (None, cs, false),
    }
}

/// Locate bound regions within the instantiated pointer's region tree.
fn callable_input_slots(prog: &Program, mut t: Ty, mask: &[u8], independent_output: bool) -> Option<Vec<usize>> {
    // The references to the pointer have their own lifetimes before the
    // pointer's signature in the region tree.
    let mut offset = 0;
    while let Ty::Ref(_, inner) = t {
        offset += 1;
        t = *inner;
    }
    let Ty::Fn(ft) = t else { return None };
    if ft.params.len() != mask.len() || (!independent_output && count(prog, ft.ret, 0) != Some(0)) {
        return None;
    }
    let mut slots = Vec::new();
    for (&kind, &param) in mask.iter().zip(&ft.params) {
        let regions = count(prog, param, 0)?;
        match (kind, param) {
            (REF_WITH_ELIDED_LIFETIMES, Ty::Ref(_, Ty::Struct(sid))) => {
                let base = prog.base_of(*sid);
                if !prog.structs[base as usize].generics.is_empty() || lts_of(prog, base) == 0 {
                    return None;
                }
                slots.extend(offset..offset + regions);
            }
            (REF_TO_TYPE_PARAMETER, Ty::Ref(..)) => slots.push(offset),
            (1, Ty::Ref(..)) if regions == 1 => slots.push(offset),
            (_, _) if regions == 0 => {}
            _ => return None,
        }
        offset += regions;
    }
    Some(slots)
}

/// How a closure's signature names its regions, while its codes are made
struct CloCodes<'a> {
    /// The lifetimes and type parameters of the callee (from outside the closure)
    outer_lts: &'a [String],
    tparams: &'a [String],
    named: Vec<(String, u8)>,
    np: u8,
    ne: u8,
    /// The code an elided region of the result takes (the one region of the inputs), else fresh
    elided: Option<u8>,
}

impl CloCodes<'_> {
    fn p(&mut self) -> u8 {
        self.np = (self.np + 1).min(0x3F);
        CLO_P + self.np - 1
    }
    fn e(&mut self) -> u8 {
        self.ne = (self.ne + 1).min(0x3F);
        CLO_E + self.ne - 1
    }
    fn named(&mut self, l: &str) -> u8 {
        match l {
            "'static" => R_STATIC,
            "'_" => self.p(),
            l => {
                if let Some(&(_, c)) = self.named.iter().find(|x| x.0 == l) {
                    return c;
                }
                let c = if self.outer_lts.iter().any(|x| x == l) { self.e() } else { self.p() };
                self.named.push((l.to_string(), c));
                c
            }
        }
    }
    fn elided(&mut self) -> u8 {
        match self.elided {
            Some(c) => c,
            None => self.p(),
        }
    }

    /// The codes of a value of type t written pt; false: not followed
    fn of(&mut self, prog: &Program, pt: &PTy, t: Ty, out: &mut Vec<u8>, depth: u32) -> bool {
        if depth > 12 {
            return false;
        }
        let fresh = |out: &mut Vec<u8>| match count(prog, t, 0) {
            Some(n) => {
                out.extend(std::iter::repeat_n(R_ELIDED, n));
                true
            }
            None => false,
        };
        match (pt, t) {
            (PTy::Ref(l, _, pi), Ty::Ref(_, ti)) => {
                let c = match l {
                    None => self.elided(),
                    Some(l) => self.named(l),
                };
                out.push(c);
                self.of(prog, pi, *ti, out, depth + 1)
            }
            (PTy::Ptr(_, pi), Ty::Ptr(_, ti)) | (PTy::Slice(pi), Ty::Slice(ti)) | (PTy::Array(pi, _), Ty::Array(ti, _)) => self.of(prog, pi, *ti, out, depth + 1),
            (PTy::Path(None, p), Ty::Box(ti)) if p.segs.last().is_some_and(|s| s.name == "Box") => match p.segs.last().and_then(|s| s.args.iter().find_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None })) {
                Some(pi) => self.of(prog, pi, *ti, out, depth + 1),
                None => fresh(out),
            },
            // (the callee's type parameter: what it is instantiated with comes from outside)
            (PTy::Path(None, p), _) if p.segs.len() == 1 && p.segs[0].args.is_empty() && self.tparams.iter().any(|x| *x == p.segs[0].name) => match count(prog, t, 0) {
                Some(n) => {
                    for _ in 0..n {
                        let c = self.e();
                        out.push(c);
                    }
                    true
                }
                None => false,
            },
            (PTy::Tuple(ps), Ty::Struct(sid)) if prog.is_tuple(sid) && prog.structs[sid as usize].args.len() == ps.len() => {
                let args = prog.structs[sid as usize].args.clone();
                ps.iter().zip(args).all(|(p, a)| self.of(prog, p, a, out, depth + 1))
            }
            (PTy::Path(None, p), Ty::Struct(sid)) if !is_closure(prog, sid) && p.segs.last().is_some_and(|s| s.name == prog.structs[prog.base_of(sid) as usize].name) => {
                let Some(last) = p.segs.last() else { return false };
                let n = lts_of(prog, prog.base_of(sid));
                let written: Vec<&String> = last.args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l) } else { None }).collect();
                if written.len() == n {
                    for l in written {
                        let c = self.named(l);
                        out.push(c);
                    }
                } else if written.is_empty() {
                    for _ in 0..n {
                        let c = self.elided();
                        out.push(c);
                    }
                } else {
                    return false;
                }
                let tys: Vec<&PTy> = last.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect();
                let args = prog.structs[sid as usize].args.clone();
                if tys.len() != args.len() {
                    return args.into_iter().all(|a| match count(prog, a, 0) {
                        Some(k) => {
                            out.extend(std::iter::repeat_n(R_ELIDED, k));
                            true
                        }
                        None => false,
                    });
                }
                tys.into_iter().zip(args).all(|(p, a)| self.of(prog, p, a, out, depth + 1))
            }
            _ => fresh(out),
        }
    }
}

/// t holds a trait object (whose lifetime a signature may leave to the default)
pub fn has_dyn(prog: &Program, t: Ty, depth: u32) -> bool {
    match t {
        Ty::Dyn(_) => true,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => has_dyn(prog, *i, depth + 1),
        Ty::Struct(sid) if depth < 4 => prog.structs[sid as usize].args.iter().any(|&a| has_dyn(prog, a, depth + 1)),
        _ => false,
    }
}

fn kind(e: &Expr) -> &'static str {
    match e {
        Expr::Paren(x) => kind(x),
        Expr::Lit(..) => "lit",
        Expr::Path(..) => "path",
        Expr::Unary(..) => "unary",
        Expr::Binary(..) => "binary",
        Expr::Call(..) => "call",
        Expr::MethodCall(..) => "method",
        Expr::Field(..) => "field",
        Expr::Index(..) => "index",
        Expr::Ref(..) => "ref",
        Expr::Cast(..) => "cast",
        Expr::Block(..) => "block",
        Expr::If(..) => "if",
        Expr::Match(..) => "match",
        Expr::Closure(..) => "closure",
        Expr::Tuple(..) => "tuple",
        Expr::Array(..) => "array",
        Expr::Struct(..) => "struct",
        Expr::Macro(..) => "macro",
        Expr::Try(..) => "try",
        _ => "other",
    }
}

/// t is a closure that captures what holds regions, or holds one (in a struct's type arguments, a box, a reference)
fn holds_closure(prog: &Program, t: Ty, depth: u32) -> bool {
    depth < 8
        && match t {
            Ty::Struct(sid) if is_closure(prog, sid) => captures(prog, sid).is_none_or(|(ts, moved)| ts.iter().enumerate().any(|(i, &c)| !moved.get(i).copied().unwrap_or(false) || count(prog, c, 0) != Some(0))),
            Ty::Struct(sid) => prog.structs[sid as usize].args.iter().any(|&a| holds_closure(prog, a, depth + 1)),
            Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Ptr(_, i) => holds_closure(prog, *i, depth + 1),
            _ => false,
        }
}

/// A value of type t may hold a closure: t is one, or a trait object, or has one in its fields or type arguments (one
/// too deep to see through: as one that does)
pub(crate) fn may_hold_closure(prog: &Program, t: Ty, depth: u32) -> bool {
    depth >= 8
        || match t {
            Ty::Dyn(_) | Ty::Assoc(_) => true,
            Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Ptr(_, i) => may_hold_closure(prog, *i, depth + 1),
            Ty::Struct(sid) if is_closure(prog, sid) || prog.is_placeholder(sid) => true,
            Ty::Struct(sid) => {
                let base = &prog.structs[prog.base_of(sid) as usize];
                prog.structs[sid as usize].args.iter().copied()
                    .chain(base.fields.iter().map(|field| field.1))
                    .chain(base.variants.iter().flat_map(|variant| variant.fields.iter().map(|field| field.1)))
                    .any(|part| may_hold_closure(prog, part, depth + 1))
            }
            _ => false,
        }
}

/// An annotation that writes an alias of a fn pointer type whose binder names a lifetime twice (`let x: A` with `type
/// A = for<'a, 'b> fn(Inv<&'a &'b ()>, ..)`): its region codes say something of the value (part 50)
pub fn alias_binds_twice(prog: &Program, a: &crate::parse::Ty) -> bool {
    if prog.alias_rcodes.is_empty() {
        return false;
    }
    let crate::parse::Ty::Path(None, p) = a else { return false };
    let [s] = p.segs.as_slice() else { return false };
    prog.alias_rcodes.get(&s.name).is_some_and(|cs| cs.iter().enumerate().any(|(i, &c)| c >= R_BOUND_N && cs[i + 1..].contains(&c)))
}

pub fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ZUSTC_RG_DEBUG").is_some())
}

/// ZUSTC_NO_REGIONCK=1 turns the check off (read once: it is asked for each function)
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ZUSTC_NO_REGIONCK").is_none())
}

/// t ends in a trait object (`dyn Tr`, `S<dyn Tr>` with the object its last type argument): the last region of its
/// tree is the object's
fn dyn_tail(prog: &Program, t: Ty, depth: u32) -> bool {
    match t {
        Ty::Dyn(_) => true,
        Ty::Struct(sid) if depth < 8 && !is_closure(prog, sid) => prog.structs[sid as usize].args.last().is_some_and(|&a| dyn_tail(prog, a, depth + 1)),
        _ => false,
    }
}

fn is_closure(prog: &Program, sid: u32) -> bool {
    prog.closure_of_struct.contains_key(&prog.base_of(sid))
}

/// rg_closure_ann_bound: of each parameter the closure annotates with one of the function's lifetimes or 'static,
/// each region the bound (or the fn pointer type) binds (codes below CLO_E) is a placeholder that lifetime would have
/// to be; a region the type names (tgts, where known: `fn(&'a u32)`) must outlive the annotation's, as the closure
/// is to take what the type gives (`|_: &'static u32|` as `fn(&'a u32)` needs 'a: 'static)
fn closure_ann_bound(prog: &Program, rg: &mut RgSt, c: &Expr, codes: &[Vec<u8>], tgts: &[Vec<Option<u32>>], params: &[Ty]) {
    let Expr::Closure(_, inputs, _, _, pos) = c else { return };
    for (i, (_, ann)) in inputs.iter().enumerate() {
        let (Some(ann), Some(bc), Some(&t)) = (ann, codes.get(i), params.get(i)) else { continue };
        if !crate::regions::names_lt(ann) {
            continue;
        }
        let outer = rg.lt_names.clone();
        let mut ac = CloCodes { outer_lts: &outer, tparams: &[], named: vec![], np: 0, ne: 0, elided: None };
        let mut av = vec![];
        if !ac.of(prog, ann, t, &mut av, 0) || av.len() != bc.len() {
            continue;
        }
        let tg = tgts.get(i).filter(|g| g.len() == bc.len());
        for (j, (&b, &a)) in bc.iter().zip(&av).enumerate() {
            // (the annotation's a function's lifetime or 'static)
            let lt = match a {
                R_STATIC => STATIC,
                a if (CLO_E..CLO_U).contains(&a) => match ac.named.iter().find(|x| x.1 == a).and_then(|x| outer.iter().position(|n| *n == x.0)) {
                    Some(k) => rg.lts[k],
                    None => continue,
                },
                _ => continue,
            };
            if b >= CLO_E {
                if let Some(Some(r)) = tg.and_then(|g| g.get(j)) {
                    rg.edge(*r, lt, *pos);
                }
                continue;
            }
            // (the bound's own region, a placeholder)
            let u = rg.var();
            rg.univ.push((u, "'_".to_string()));
            rg.edge(u, lt, *pos);
            rg.edge(lt, u, *pos);
        }
    }
}

/// The parts of a tree (of type t) where pat (an impl's self type, its parameters Params) has its lifetimes (their
/// codes ss, in the order of the tree) and its type parameters: into lts and targs. None where the two do not match
fn proj_split(prog: &Program, pat: Ty, t: Ty, tree: &[u32], at: &mut usize, ss: &[u8], si: &mut usize, lts: &mut [Option<u32>], targs: &mut [Option<RT>], depth: u32) -> Option<()> {
    if depth > 24 {
        return None;
    }
    let mut region = |at: &mut usize, si: &mut usize, lts: &mut [Option<u32>]| -> Option<()> {
        let (&c, &v) = (ss.get(*si)?, tree.get(*at)?);
        if (c as usize) < lts.len() {
            lts[c as usize] = Some(v);
        }
        *si += 1;
        *at += 1;
        Some(())
    };
    match (pat, t) {
        (Ty::Param(k), _) => {
            let n = count(prog, t, depth + 1)?;
            let part = tree.get(*at..*at + n)?.to_vec();
            if let Some(slot) = targs.get_mut(k as usize) {
                *slot = Some(part);
            }
            *at += n;
        }
        (Ty::Ref(m1, p), Ty::Ref(m2, i)) if m1 == m2 => {
            region(at, si, lts)?;
            proj_split(prog, *p, *i, tree, at, ss, si, lts, targs, depth + 1)?;
        }
        (Ty::Ptr(m1, p), Ty::Ptr(m2, i)) if m1 == m2 => proj_split(prog, *p, *i, tree, at, ss, si, lts, targs, depth + 1)?,
        (Ty::Box(p), Ty::Box(i)) | (Ty::Slice(p), Ty::Slice(i)) => proj_split(prog, *p, *i, tree, at, ss, si, lts, targs, depth + 1)?,
        (Ty::Array(p, n1), Ty::Array(i, n2)) if n1 == n2 => proj_split(prog, *p, *i, tree, at, ss, si, lts, targs, depth + 1)?,
        (Ty::Struct(ps), Ty::Struct(ts)) => {
            let ((pd, pb, _), (td, tb, _)) = (adt(prog, ps), adt(prog, ts));
            if pb != tb || prog.closure_of_struct.contains_key(&pb) || pd.args.len() != td.args.len() {
                return None;
            }
            for _ in 0..lts_of(prog, pb) {
                region(at, si, lts)?;
            }
            for (&pa, &ta) in pd.args.iter().zip(&td.args) {
                proj_split(prog, pa, ta, tree, at, ss, si, lts, targs, depth + 1)?;
            }
        }
        (Ty::Dyn(a), Ty::Dyn(b)) if a == b => region(at, si, lts)?,
        // (a fn pointer: its parameters' regions, then its result's (`impl<'a> Foo for fn(&'a ())`))
        (Ty::Fn(pf), Ty::Fn(tf)) if pf.params.len() == tf.params.len() => {
            for (&pp, &tp) in pf.params.iter().zip(&tf.params) {
                proj_split(prog, pp, tp, tree, at, ss, si, lts, targs, depth + 1)?;
            }
            proj_split(prog, pf.ret, tf.ret, tree, at, ss, si, lts, targs, depth + 1)?;
        }
        _ if pat == t && count(prog, t, depth + 1) == Some(0) => {}
        _ => return None,
    }
    Some(())
}

/// The lifetimes a `for<..>` in a bound's text binds (`Get<for<'b> fn(&'b u32)>`: `'b`): those of a type within the
/// bound, not the bound's own. `for` is the keyword only where no identifier goes on before it (`Bufferfor<'a>` is a
/// type's name)
pub fn nested_binder_lts(b: &str) -> Vec<&str> {
    let mut nested = vec![];
    let mut from = 0;
    while let Some(i) = b[from..].find("for").map(|i| from + i) {
        from = i + 3;
        if b[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let after = b[from..].trim_start();
        if let (true, Some(j)) = (after.starts_with('<'), after.find('>')) {
            nested.extend(after[1..j].split(',').map(|l| l.trim()).filter(|l| l.starts_with('\'')));
        }
    }
    nested
}

/// The type arguments the bound of placeholder sid on trait tr writes (`FnLike<&'a isize, u8>`), and the lifetimes
/// they name
fn bound_targ_ptys(prog: &Program, sid: u32, tr: &str) -> Option<(Vec<PTy>, Vec<String>)> {
    let bs = prog.structs[sid as usize].placeholder.as_ref()?;
    let short = tr.split('<').next().unwrap_or(tr).trim();
    let short = short.rsplit("::").next().unwrap_or(short);
    // (one bound of the trait: two (`F: Take<&'a u32> + Take<&'b u64>`) leave which one a call takes to its types)
    let mut of = bs.iter().filter(|b| {
        let n = b.split('<').next().unwrap_or(b).trim();
        n == short || n.rsplit("::").next() == Some(short)
    });
    let b = of.next()?;
    if of.next().is_some() || !b.contains('\'') {
        return None;
    }
    let f = crate::parse::parse_file(&format!("type __B = dyn {b};")).ok()?;
    let Some(crate::parse::ItemKind::Type(_, _, _, Some(PTy::Dyn(dbs)))) = f.items.first().map(|i| &i.kind) else { return None };
    let Some(crate::parse::Bound::Trait(_, p)) = dbs.first() else { return None };
    let args: Vec<PTy> = p.segs.last()?.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t.clone()) } else { None }).collect();
    // (the bound's own `for<'a>` is not in its text; a `for<'b>` there is a type's within it (`Get<for<'b> fn(&'b u32)>`),
    // whose lifetimes are that type's own: not the bound's)
    let nested = nested_binder_lts(b);
    let mut lts: Vec<String> = vec![];
    let cs: Vec<char> = b.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '\'' {
            let mut j = i + 1;
            while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                j += 1;
            }
            let l: String = cs[i..j].iter().collect();
            if l.len() > 1 && l != "'static" && l != "'_" && !lts.contains(&l) && !nested.contains(&l.as_str()) {
                lts.push(l);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    Some((args, lts))
}

/// The type parameters t has within a fn pointer type (`fn(A)`: A); `inside`: within one
fn params_in_fn(prog: &Program, t: Ty, inside: bool, out: &mut [bool], depth: u32) {
    if depth > 24 {
        return;
    }
    match t {
        Ty::Param(i) if inside => {
            if let Some(x) = out.get_mut(i as usize) {
                *x = true;
            }
        }
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => params_in_fn(prog, *i, inside, out, depth + 1),
        Ty::Struct(s) => {
            for &a in &prog.structs[s as usize].args {
                params_in_fn(prog, a, inside, out, depth + 1);
            }
        }
        Ty::Fn(ft) => {
            for &p in ft.params.iter().chain(std::iter::once(&ft.ret)) {
                params_in_fn(prog, p, true, out, depth + 1);
            }
        }
        _ => {}
    }
}

pub(crate) fn has_dyn_reference_binding(args: &[GArg]) -> bool {
    args.iter().any(|a| {
        let GArg::Ty(PTy::Dyn(bounds)) = a else { return false };
        bounds.iter().any(|b| {
            let crate::parse::Bound::Trait(_, path) = b else { return false };
            path.segs.last().is_some_and(|t| t.args.iter().any(|arg| matches!(arg, GArg::Bind(_, PTy::Ref(..)))))
        })
    })
}

/// A bound's trait, by its last name (`a::Foo<&'x u8>`: `Foo`)
pub(crate) fn bound_trait(b: &str) -> &str {
    let n = b.split('<').next().unwrap_or(b).split('(').next().unwrap_or(b).trim();
    n.rsplit("::").next().unwrap_or(n)
}

/// The lifetimes a bound names, in order, but `'static`, `'_` and those a type within it binds (`for<'b> fn(&'b u32)`)
pub(crate) fn bound_names(b: &str) -> Vec<String> {
    let nested = nested_binder_lts(b);
    let mut lts: Vec<String> = vec![];
    let cs: Vec<char> = b.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '\'' {
            let mut j = i + 1;
            while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                j += 1;
            }
            let l: String = cs[i..j].iter().collect();
            if l.len() > 1 && l != "'static" && l != "'_" && !lts.contains(&l) && !nested.contains(&l.as_str()) {
                lts.push(l);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    lts
}

/// The type arguments a bound's trait path writes, parsed (`Foo<&'a isize>`: `&'a isize`)
fn bound_type_args(b: &str) -> Option<Vec<PTy>> {
    let f = crate::parse::parse_file(&format!("type __B = dyn {b};")).ok()?;
    let Some(crate::parse::ItemKind::Type(_, _, _, Some(PTy::Dyn(dbs)))) = f.items.first().map(|i| &i.kind) else { return None };
    let Some(crate::parse::Bound::Trait(_, p)) = dbs.first() else { return None };
    Some(p.segs.last()?.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t.clone()) } else { None }).collect())
}

/// The mark of a universal region that is a placeholder of a trait obligation's binder, before the trait's name
pub const HR_MARK: char = '\u{1}';

/// A struct or an enum in t (under references, boxes, slices, arrays, type arguments) whose definition bounds a type
/// parameter by 'static (`struct Static<T: 'static>(T)`)
/// t has a reference to a type that holds a placeholder (`&'x T#`, `Vec<&'x <T# as Tr>::Out#>`); `under` is whether
/// a reference is around t
fn refs_placeholder(prog: &Program, t: Ty, under: bool, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Ty::Ref(_, i) => refs_placeholder(prog, *i, true, depth + 1),
        Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => refs_placeholder(prog, *i, under, depth + 1),
        Ty::Struct(s) if prog.is_placeholder(s) => under,
        Ty::Struct(s) => prog.structs[s as usize].args.iter().any(|&a| refs_placeholder(prog, a, under, depth + 1)),
        _ => false,
    }
}

/// Every impl of the program's trait `tr` asks 'static of its self type: blanket impls only, each bounding its
/// parameter by 'static (`impl<T: 'static> Tr for T`; Program::static_blankets)
fn proj_needs_static(prog: &Program, tr: &str) -> bool {
    prog.static_blankets.get(tr).copied().unwrap_or(false)
}

pub(crate) fn has_static_bound_adt(prog: &Program, t: Ty, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => has_static_bound_adt(prog, *i, depth + 1),
        Ty::Struct(s) => {
            let b = prog.base_of(s);
            prog.adt_regions.get(&b).is_some_and(|r| r.ty_outlives.iter().any(|&(_, c)| c == R_STATIC)) || prog.structs[s as usize].args.iter().any(|&a| has_static_bound_adt(prog, a, depth + 1))
        }
        _ => false,
    }
}

/// t has a type of two lifetimes or more in it (`BarImpl<'a, 'b>`), whose definition may require one to outlive the
/// other (assoc_value_wf)
fn has_lts_adt(prog: &Program, t: Ty, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => has_lts_adt(prog, *i, depth + 1),
        Ty::Struct(s) => prog.adt_regions.get(&prog.base_of(s)).is_some_and(|r| r.lts.len() >= 2) || prog.structs[s as usize].args.iter().any(|&a| has_lts_adt(prog, a, depth + 1)),
        _ => false,
    }
}

/// An impl's associated type's value is well formed by what the impl's header implies and declares: `type Bar =
/// BarImpl<'a, 'b>` with `struct BarImpl<'a, 'b>(&'b mut FooImpl<'a, 'b>)`, whose field needs 'a: 'b, in `impl<'a,
/// 'b> Foo for FooImpl<'a, 'b>` with `struct FooImpl<'a, 'b>(PhantomData<&'a &'b ()>)`, which implies 'b: 'a only,
/// is not (E0478, regions/lifetime-not-long-enough-suggestion-regression-test-124563.rs). The item of the first value
/// of the program's that is not, with the message. Only a value with a type of two lifetimes or more in it (a
/// reference's own is wf.rs's, E0491). The impl's type parameters stand for `()`, a type with no regions: what they
/// must outlive is not checked here. Not an impl whose trait's type arguments have regions, which imply bounds too
pub fn assoc_value_wf(prog: &Program) -> Option<(u32, String)> {
    let mut keys: Vec<u32> = prog.assoc_regions.keys().copied().collect();
    keys.sort_unstable();
    for ai in keys {
        let Some(&ii) = prog.assoc_items.get(ai as usize) else { continue };
        let a = &prog.assocs[ai as usize];
        if ii >= prog.prelude_from || a.ngat != 0 || !has_lts_adt(prog, a.value, 0) {
            continue;
        }
        if a.trait_args.as_ref().is_some_and(|ts| ts.iter().any(|&t| count(prog, t, 0) != Some(0))) {
            continue;
        }
        let (codes, self_slots, outlives, trait_lts) = &prog.assoc_regions[&ai];
        let n = codes.iter().chain(self_slots).chain(trait_lts).chain(outlives.iter().flat_map(|(x, y)| [x, y])).filter(|&&c| c < R_STATIC).map(|&c| c as usize + 1).max().unwrap_or(0);
        let mut rg = RgSt::default();
        let lts: Vec<u32> = (0..n)
            .map(|i| {
                let v = rg.var();
                rg.univ.push((v, format!("'{i}")));
                v
            })
            .collect();
        // (the impl's type parameters as `()`: a type with no regions, in the definitions' fields too)
        let unit = vec![Ty::Unit; a.ngen];
        let (self_ty, value) = (prog.subst(a.self_ty, &unit), prog.subst(a.value, &unit));
        let targs: Vec<Option<RT>> = vec![];
        // (what the self type implies; without its tree, what the value needs is not known to fail)
        let Some(st) = rg.instantiate(prog, self_ty, Some(self_slots), &lts, &targs, &mut |me| me.var()) else { continue };
        rg.implied(prog, self_ty, &st, 0);
        for &(x, y) in outlives {
            let m = |c: u8| if c == R_STATIC { Some(STATIC) } else { lts.get(c as usize).copied() };
            if let (Some(x), Some(y)) = (m(x), m(y)) {
                rg.known.push((x, y));
            }
        }
        let Some(vt) = rg.instantiate(prog, value, Some(codes), &lts, &targs, &mut |me| me.var()) else { continue };
        rg.wf(prog, value, &vt, Sp::default());
        if rg.check().is_some() {
            return Some((ii, "lifetime bound not satisfied (E0478)".to_string()));
        }
    }
    None
}

/// An impl's method of a trait well formed by what the trait's declaration of it implies, as rustc's
/// compare_impl_method: the impl's signature is a subtype of the trait's (the impl's own lifetimes inferred, the
/// trait's placeholders), and each of its types must then be well formed by the implied bounds of the trait's
/// signature, not of its own (E0491, implied-bounds/impl-implied-bounds-compatibility.rs: `fn listeners<'b>(&'b
/// self) -> &'a MessageListeners<'b>` for `fn listeners<'c>(&'c self) -> &'c MessageListeners<'c>`, whose result
/// needs 'c: 'a). An `impl Trait` result of the trait implies nothing of its hidden type (rpitit-hidden-types-self-
/// implied-wf.rs: `Option<&'static &'_ ()>` needs the parameter's lifetime to be 'static). The method's item, whether
/// the result is the type at fault where the trait's is another type (an `impl Trait` in it: rustc's span there), and
/// the message. Only methods with no type parameter but the trait's `Self`, of traits with no lifetime parameter
pub fn impl_method_wf(prog: &Program) -> Option<(u32, bool, String)> {
    let opaque = |s: &crate::program::FnSig| s.ret_from & (crate::types::OPAQUE_FROM | 1 << 63) == crate::types::OPAQUE_FROM;
    // (a path's last segment: by `:`, a char, which is cheaper to search for than `::`)
    fn last(s: &str) -> &str {
        s.rsplit(':').next().unwrap_or("")
    }
    for (mi, ms) in prog.sigs.iter().enumerate() {
        let (Some(tr), Some(isid), Some(r), true) = (ms.impl_trait.as_deref(), ms.impl_of, ms.regions.as_deref(), ms.has_body) else { continue };
        let Some(ii) = prog.item_of.get(mi).copied().flatten().filter(|&ii| ii < prog.prelude_from) else { continue };
        // Elision in a method result refers to the borrow of self. A
        // nested view cannot be required to outlive an independent impl
        // lifetime, even when type parameters remain symbolic.
        if ms.has_self && matches!(ms.params.as_slice(), [Ty::Ref(..)]) && r.outer != 0
            && r.slots.first().and_then(|s| s.first()) == Some(&R_ELIDED)
            && let Some(result) = r.slots.get(1)
            && result.iter().any(|&c| c < r.outer) && result.iter().any(|&c| matches!(c, R_ELIDED | R_ELIDED_ADT))
            && let Some(decl) = prog.traits.get(tr).and_then(|decls| decls.iter().copied().find(|&id|
                id as usize != mi && last(&prog.names[id as usize]) == last(&prog.names[mi]).split('#').next().unwrap_or("")))
            && let ds = &prog.sigs[decl as usize]
            && matches!((ds.ret, ms.ret), (Ty::Struct(a), Ty::Struct(b)) if prog.base_of(a) == prog.base_of(b))
            && let Some(dr) = ds.regions.as_deref()
            && dr.slots.first().and_then(|s| s.first()) == Some(&R_ELIDED)
            && dr.slots.get(1).is_some_and(|slots| !slots.is_empty() && slots.iter().all(|&c| matches!(c, R_ELIDED | R_ELIDED_ADT)))
        {
            let mut check = RgSt::default();
            let lts: Vec<_> = r.lts.iter().map(|_| check.var()).collect();
            let receiver = check.var();
            let ret = check.instantiate(prog, ms.ret, Some(result), &lts, &[], &mut |_| receiver);
            if let Some(tree) = &ret {
                check.wf(prog, ms.ret, tree, Sp::default());
                if check.edges.iter().any(|edge| edge.0 == receiver && lts[..r.outer as usize].contains(&edge.1)) {
                    return Some((ii, false, "cannot infer an appropriate lifetime for lifetime parameter '_ in generic type due to conflicting requirements (E0803)".into()));
                }
            }
        }
        if ms.params.iter().chain([&ms.ret]).any(|&t| prog.has_param(t)) {
            continue;
        }
        // (a trait with lifetime parameters (serde's `Visitor<'de>`): its declarations have them as outer ones. Before
        // the search of its declarations by name)
        let Some(decls) = prog.traits.get(tr) else { continue };
        if decls.iter().find_map(|&d| prog.sigs[d as usize].regions.as_deref()).map_or(true, |dr| dr.outer != 0) {
            continue;
        }
        let m = last(&prog.names[mi]).split('#').next().unwrap_or("");
        let Some(&d) = decls.iter().find(|&&d| d as usize != mi && last(&prog.names[d as usize]) == m) else { continue };
        let ds = &prog.sigs[d as usize];
        let Some(dr) = ds.regions.as_deref() else { continue };
        let self_slot = ds.generics.iter().position(|g| g.0 == "Self");
        if dr.outer != 0 || ds.generics.len() != usize::from(self_slot.is_some()) || ds.params.len() != ms.params.len() {
            continue;
        }
        let self_ty = ms.self_ty.unwrap_or(Ty::Struct(isid));
        let mut rg = RgSt::default();
        fn univ(me: &mut RgSt, name: &str) -> u32 {
            let v = me.var();
            me.univ.push((v, name.to_string()));
            v
        }
        // (the impl header's lifetimes and the trait's declaration's: universal; the impl method's own: inferred)
        let mut ilts: Vec<u32> = r.lts[..r.outer as usize].iter().map(|l| univ(&mut rg, l)).collect();
        ilts.extend((r.outer as usize..r.lts.len()).map(|_| rg.var()));
        let dlts: Vec<u32> = dr.lts.iter().map(|l| univ(&mut rg, l)).collect();
        let Some(st) = rg.instantiate(prog, self_ty, Some(&r.self_slots), &ilts, &[], &mut |me| univ(me, "'_")) else { continue };
        rg.implied(prog, self_ty, &st, 0);
        let code = |lts: &[u32], c: u8| if c == R_STATIC { Some(STATIC) } else { lts.get(c as usize).copied() };
        // (what the impl method's projections' self types imply (`#wf`): to be proved below, not known)
        let wf: Vec<(u8, u8)> = r.derived.iter().filter(|d| d.0 == "#wf").map(|d| (d.1, d.2)).collect();
        for &(a, b) in &r.outlives {
            if a < r.outer && (b < r.outer || b == R_STATIC) && !wf.contains(&(a, b)) {
                if let (Some(x), Some(y)) = (code(&ilts, a), code(&ilts, b)) {
                    rg.known.push((x, y));
                }
            }
        }
        for &(a, b) in &dr.outlives {
            if let (Some(x), Some(y)) = (code(&dlts, a), code(&dlts, b)) {
                rg.known.push((x, y));
            }
        }
        let mut targs: Vec<Option<RT>> = vec![None; ds.generics.len()];
        let mut args: Vec<Ty> = (0..ds.generics.len() as u8).map(Ty::Param).collect();
        if let Some(k) = self_slot {
            targs[k] = Some(st.clone());
            args[k] = self_ty;
        }
        // (the trait's signature: what its types imply; the impl's: related to it, then well formed. A result's elided
        // regions are the receiver's, else the parameters' one region)
        let n = ms.params.len();
        let d_ret = !opaque(ds);
        let mut dtrees: Vec<Option<RT>> = vec![];
        let mut itrees: Vec<Option<RT>> = vec![];
        for i in 0..n {
            dtrees.push(rg.instantiate(prog, ds.params[i], dr.slots.get(i).map(|v| v.as_slice()), &dlts, &targs, &mut |me| univ(me, "'_")));
            itrees.push(rg.instantiate(prog, ms.params[i], r.slots.get(i).map(|v| v.as_slice()), &ilts, &[], &mut |me| me.var()));
        }
        let elided = |trees: &[Option<RT>], has_self: bool, first: Ty| -> Option<u32> {
            if has_self && matches!(first, Ty::Ref(..)) {
                return trees.first()?.as_ref()?.first().copied();
            }
            let mut inputs: Vec<u32> = trees.iter().flatten().flatten().copied().filter(|&v| v != STATIC).collect();
            inputs.sort_unstable();
            inputs.dedup();
            (inputs.len() == 1).then(|| inputs[0])
        };
        let (de, ie) = (elided(&dtrees, ds.has_self, ds.params.first().copied().unwrap_or(Ty::Unit)), elided(&itrees, ms.has_self, ms.params.first().copied().unwrap_or(Ty::Unit)));
        let dret = match (d_ret, de) {
            (true, Some(e)) => rg.instantiate(prog, ds.ret, dr.slots.get(n).map(|v| v.as_slice()), &dlts, &targs, &mut |_| e),
            (true, None) if !dr.slots.get(n).is_some_and(|c| c.contains(&R_ELIDED)) => rg.instantiate(prog, ds.ret, dr.slots.get(n).map(|v| v.as_slice()), &dlts, &targs, &mut |me| univ(me, "'_")),
            _ => None,
        };
        let iret = match (opaque(ms), ie) {
            (false, Some(e)) => rg.instantiate(prog, ms.ret, r.slots.get(n).map(|v| v.as_slice()), &ilts, &[], &mut |_| e),
            (false, None) if !r.slots.get(n).is_some_and(|c| c.contains(&R_ELIDED)) => rg.instantiate(prog, ms.ret, r.slots.get(n).map(|v| v.as_slice()), &ilts, &[], &mut |me| me.var()),
            _ => None,
        };
        dtrees.push(dret);
        itrees.push(iret);
        let mut imp_trees = vec![];
        for i in 0..=n {
            let (dt, it) = if i < n { (ds.params[i], ms.params[i]) } else { (ds.ret, ms.ret) };
            let dt = prog.subst(dt, &args);
            if let Some(t) = &dtrees[i] {
                rg.implied(prog, dt, t, 0);
            }
            if let (Some(a), Some(b)) = (&dtrees[i], &itrees[i]) {
                if dt == it {
                    if i < n {
                        rg.relate(prog, it, a, b, Sp::default());
                    } else {
                        rg.relate(prog, it, b, a, Sp::default());
                    }
                }
            }
            imp_trees.push((it, itrees[i].take()));
        }
        // (a signature that is no subtype of the trait's is another error)
        if rg.check().is_some() {
            continue;
        }
        // (a result the trait's is not the type of, holding an `impl Trait` (`(impl Sized + '_, &'static str)`): at
        // the result, as rustc's check of the hidden type)
        let ret_differs = prog.subst(ds.ret, &args) != ms.ret;
        for (i, (it, itree)) in imp_trees.iter().enumerate() {
            let Some(t) = itree else { continue };
            rg.wf(prog, *it, t, Sp::default());
            if rg.check().is_some() {
                return Some((ii, i == n && ret_differs, "reference has a longer lifetime than the data it references (E0491)".to_string()));
            }
        }
        // (a parameter's projection, normalized away: its self type well formed too (`<&'static &'s () as Tr>::Ty`
        // needs 's: 'static), as rustc checks the unnormalized signature. Of the impl header's lifetimes, E0491; of the
        // method's own, which are inferred, only one to 'static (rustc's region resolution finds the others a value,
        // implied-bounds/impl-implied-bounds-compatibility-unnormalized.rs)
        for &(a, b) in &wf {
            let own = a >= r.outer;
            if own && b != R_STATIC || b != R_STATIC && b >= r.outer {
                continue;
            }
            let (Some(x), Some(y)) = (code(&ilts, a), code(&ilts, b)) else { continue };
            rg.edge(x, y, Sp::default());
            if rg.check().is_some() {
                let msg = match r.lts.get(a as usize).filter(|_| own) {
                    Some(l) => format!("cannot infer an appropriate lifetime for lifetime parameter {l} in generic type due to conflicting requirements (E0803)"),
                    None => "reference has a longer lifetime than the data it references (E0491)".to_string(),
                };
                return Some((ii, false, msg));
            }
        }
    }
    None
}

/// A placeholder instance (zustc check of a generic fn nothing calls) in a program one of whose own structs or enums
/// bounds a type parameter by 'static (`struct Static<T: 'static>(T)`): its types' well-formedness may need T: 'static
/// (`None::<Static<T>>`, E0310), so its region check is on with the placeholder's region alone
pub(crate) fn placeholder_static_bounds(prog: &Program, inst_args: &[Ty]) -> bool {
    inst_args.iter().any(|&t| matches!(t, Ty::Struct(s) if prog.is_placeholder(s)))
        && prog.adt_regions.iter().any(|(&b, r)| r.ty_outlives.iter().any(|&(_, c)| c == R_STATIC) && prog.struct_item.get(b as usize).is_some_and(|&i| i < prog.prelude_from))
}

/// A closure's captures: their types (among its type arguments: a capture by reference is a pointer to it) and
/// whether each is held by value
pub(super) fn captures(prog: &Program, sid: u32) -> Option<(&[Ty], &[bool])> {
    let cd = prog.closures.get(prog.closure_of_struct.get(&prog.base_of(sid))?)?;
    let args = prog.structs[sid as usize].args.get(cd.n_parent..cd.n_parent + cd.captures.len())?;
    Some((args, &cd.moved))
}

/// The type parameters of a generic type g that a type c of the same shape instantiates
fn bind_params(prog: &Program, g: Ty, c: Ty, sol: &mut [Option<Ty>], depth: u32) {
    if depth > 12 {
        return;
    }
    match (g, c) {
        (Ty::Param(k), c) => {
            if let Some(s @ None) = sol.get_mut(k as usize) {
                *s = Some(c);
            }
        }
        (Ty::Ref(_, a), Ty::Ref(_, b)) | (Ty::Ptr(_, a), Ty::Ptr(_, b)) | (Ty::Box(a), Ty::Box(b)) | (Ty::Slice(a), Ty::Slice(b)) | (Ty::Array(a, _), Ty::Array(b, _)) => bind_params(prog, *a, *b, sol, depth + 1),
        (Ty::Struct(x), Ty::Struct(y)) if x != y && prog.base_of(x) == prog.base_of(y) => {
            let (xa, ya) = (prog.structs[x as usize].args.clone(), prog.structs[y as usize].args.clone());
            for (a, b) in xa.into_iter().zip(ya) {
                bind_params(prog, a, b, sol, depth + 1);
            }
        }
        _ => {}
    }
}

/// The lifetimes a bound written as a string passes its trait (`GetRef<'a, isize>`: `'a`), in order
/// Whether bound b's trait asks 'static of its `Self`, itself or through a supertrait (`trait Animal<X>: 'static`;
/// Program::trait_self_outlives), remembered by the trait's name
fn bound_self_static(prog: &Program, memo: &mut HashMap<String, bool>, b: &str) -> bool {
    let tr = b.split('<').next().unwrap_or(b).trim();
    if let Some(&k) = memo.get(tr) {
        return k;
    }
    let mut todo: Vec<String> = vec![tr.to_string()];
    let mut seen: Vec<String> = vec![];
    let mut hit = false;
    while let Some(t) = todo.pop() {
        if seen.len() > 16 || seen.contains(&t) {
            continue;
        }
        let short = t.rsplit("::").next().unwrap_or(&t).to_string();
        let find = |m: &HashMap<String, Vec<String>>| m.get(&t).or_else(|| m.get(&short)).cloned();
        if find(&prog.trait_self_outlives).unwrap_or_default().iter().any(|c| c == "static") {
            hit = true;
            break;
        }
        for sup in find(&prog.trait_supers).unwrap_or_default() {
            todo.push(sup.split('<').next().unwrap_or(&sup).trim().to_string());
        }
        seen.push(t);
    }
    memo.insert(tr.to_string(), hit);
    hit
}

/// The lifetimes the trait objects in t name in their traits' arguments (`dyn Animal<&'a i32>`: 'a, `dyn Animal<fn(&'a
/// i32)>` too), which a trait object's region tree (its own lifetime only) does not hold, and their own lifetimes where
/// written (`dyn Animal + 'a`), which the tree may have as a reference's around them. Not those a type alias's
/// arguments name, which its body may not use (`type Erased<'a> = u8`); a fn pointer's binder lifetimes are no
/// function's lifetimes, which the caller looks the names up among
fn dyn_arg_lts(t: &PTy, aliases: &HashMap<String, (Vec<String>, crate::types::TySyn)>, out: &mut Vec<String>, depth: u32) {
    if depth > 16 {
        return;
    }
    // (every lifetime t names, in a trait object's arguments)
    fn named(t: &PTy, aliases: &HashMap<String, (Vec<String>, crate::types::TySyn)>, out: &mut Vec<String>, depth: u32) {
        if depth > 16 {
            return;
        }
        match t {
            PTy::Ref(l, _, i) => {
                out.extend(l.iter().cloned());
                named(i, aliases, out, depth + 1);
            }
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => named(i, aliases, out, depth + 1),
            PTy::Tuple(ts) => ts.iter().for_each(|x| named(x, aliases, out, depth + 1)),
            PTy::Fn(ps, r, _) => {
                ps.iter().for_each(|x| named(x, aliases, out, depth + 1));
                named(r, aliases, out, depth + 1);
            }
            PTy::Path(q, p) => {
                if let Some(q) = q {
                    named(q, aliases, out, depth + 1);
                }
                if p.segs.len() == 1 && aliases.contains_key(&p.segs[0].name) {
                    return;
                }
                for s in &p.segs {
                    for a in &s.args {
                        match a {
                            GArg::Ty(x) | GArg::Bind(_, x) => named(x, aliases, out, depth + 1),
                            GArg::Lifetime(l) => out.push(l.clone()),
                            _ => {}
                        }
                    }
                }
            }
            PTy::Dyn(bs) | PTy::Impl(bs) => {
                for b in bs {
                    match b {
                        crate::parse::Bound::Lifetime(l) => out.push(l.clone()),
                        crate::parse::Bound::Trait(_, p) => named(&PTy::Path(None, p.clone()), aliases, out, depth + 1),
                    }
                }
            }
            _ => {}
        }
    }
    let args = |p: &crate::parse::Path, out: &mut Vec<String>, inside: bool| {
        for s in &p.segs {
            for a in &s.args {
                match a {
                    GArg::Ty(x) | GArg::Bind(_, x) => {
                        if inside {
                            named(x, aliases, out, depth + 1);
                        }
                        dyn_arg_lts(x, aliases, out, depth + 1);
                    }
                    GArg::Lifetime(l) if inside => out.push(l.clone()),
                    _ => {}
                }
            }
        }
    };
    match t {
        PTy::Dyn(bs) => {
            for b in bs {
                match b {
                    crate::parse::Bound::Trait(_, p) => args(p, out, true),
                    // (and the object's own lifetime where it is written, `take::<dyn Animal + 'a>()`: not the default,
                    // which the tree has as the reference's around it)
                    crate::parse::Bound::Lifetime(l) => out.push(l.clone()),
                }
            }
        }
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => dyn_arg_lts(i, aliases, out, depth + 1),
        PTy::Tuple(ts) => ts.iter().for_each(|x| dyn_arg_lts(x, aliases, out, depth + 1)),
        PTy::Path(_, p) if !(p.segs.len() == 1 && aliases.contains_key(&p.segs[0].name)) => args(p, out, false),
        _ => {}
    }
}

fn bound_lts(b: &str) -> Vec<String> {
    let (Some(i), Some(j)) = (b.find('<'), b.rfind('>')) else { return vec![] };
    let Some(inner) = b.get(i + 1..j) else { return vec![] };
    let (mut out, mut depth, mut from) = (vec![], 0i32, 0);
    for (k, ch) in inner.char_indices().chain(std::iter::once((inner.len(), ','))) {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                let a = inner[from..k].trim();
                if a.starts_with('\'') {
                    out.push(a.to_string());
                }
                from = k + 1;
            }
            _ => {}
        }
    }
    out
}

/// A projection through the consumed parameter is independent of its loans
/// when the selected bound impl gives it a value with no regions, such as
/// the error type of a map visitor.
fn generic_argument_in_result(prog: &Program, t: Ty, param: u8, tr: &str, assocs: &[(String, Ty)], depth: u32) -> bool {
    if depth > 16 {
        return prog.names_param(t, param);
    }
    match t {
        Ty::Assoc(assoc) if assoc.base == Ty::Param(param) => {
            let (member, owner) = crate::ast_types::split_trait_assoc(&assoc.name);
            owner.is_some_and(|owner| owner != tr)
                || !assocs.iter().any(|(name, value)| {
                    name == member && count(prog, *value, 0) == Some(0)
                        && !super::borrowck::has_refs(prog, *value, 0)
                })
        }
        Ty::Struct(id) => prog.structs[id as usize].symbolic && prog.structs[id as usize].args.iter()
            .any(|&child| generic_argument_in_result(prog, child, param, tr, assocs, depth + 1)),
        _ => prog.names_param(t, param),
    }
}

/// The arguments a bound written as a string passes its trait (`Get<&'a i32, T>`: `&'a i32`, `T`), in order
fn bound_args(b: &str) -> Vec<String> {
    let (Some(i), Some(j)) = (b.find('<'), b.rfind('>')) else { return vec![] };
    let Some(inner) = b.get(i + 1..j) else { return vec![] };
    let (mut out, mut depth, mut from) = (vec![], 0i32, 0);
    for (k, ch) in inner.char_indices().chain(std::iter::once((inner.len(), ','))) {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(inner[from..k].trim().to_string());
                from = k + 1;
            }
            _ => {}
        }
    }
    out
}

/// The lifetimes a type written as a string names, in the order of its region slots, when it writes all of them:
/// references and generic arguments only (`&'a Foo<'b>`: `'a`, `'b`); None for an elided one (`&u8`, `'_`), a trait
/// object, an `impl` type or a fn pointer, whose regions are not in written order
fn written_lts(t: &str) -> Option<Vec<String>> {
    let b = t.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'&' => {
                let rest = t[i + 1..].trim_start();
                if !rest.starts_with('\'') {
                    return None;
                }
            }
            b'\'' => {
                let mut j = i + 1;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                    j += 1;
                }
                let l = &t[i..j];
                if l == "'_" {
                    return None;
                }
                out.push(l.to_string());
                i = j;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if ["dyn", "impl", "fn", "Fn"].iter().any(|k| t.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == *k || w.starts_with("Fn"))) {
        return None;
    }
    Some(out)
}

/// The number of region slots of t (None: not followed)
/// A parameter's type names a struct of the program's bounding a parameter by such a trait (adt_bound_regions)
pub(crate) fn params_adt_bounded(prog: &Program, mut ps: impl Iterator<Item = Ty>) -> bool {
    !prog.adt_trait_bounds.is_empty() && !prog.tdb.lt_traits.is_empty() && ps.any(|t| adt_bound_regions(prog, t, 0))
}

/// t names a struct of the program's that bounds a parameter by a trait whose impls relate regions (TraitDb::lt_traits),
/// giving it a type with regions (rg_adt_bounds)
fn adt_bound_regions(prog: &Program, t: Ty, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    match t {
        Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => adt_bound_regions(prog, *i, depth + 1),
        Ty::Struct(sid) => {
            let sd = &prog.structs[sid as usize];
            let Some(base) = sd.base else { return false };
            let own = prog.adt_trait_bounds.get(&base).is_some_and(|bs| {
                bs.iter().any(|(k, tr)| prog.tdb.lt_traits.contains(tr.as_str()) && sd.args.get(*k).is_some_and(|&a| count(prog, a, 0).is_some_and(|n| n > 0)))
            });
            own || sd.args.iter().any(|&a| adt_bound_regions(prog, a, depth + 1))
        }
        _ => false,
    }
}

pub(super) fn pinned_result_borrows_receiver(prog: &Program, sig: &crate::program::FnSig) -> bool {
    if !sig.has_self || sig.ret_from & crate::types::OPAQUE_FROM != 0
        || sig.params.first().is_none_or(|&ty| prog.pinned_reference(ty).is_none())
    {
        return false;
    }
    if sig.ret_from & 1 != 0 {
        return true;
    }
    // `fn get(self: Pin<&Self>) -> View` can elide View's lifetime altogether.
    // A path marker can stand for several lifetimes or none, depending on its resolved type.
    let codes = sig.regions.as_deref().and_then(|regions| regions.slots.get(sig.params.len()));
    if let Some(codes) = codes {
        if !codes.contains(&R_ELIDED_ADT) || codes.iter().any(|&code| code > R_ELIDED_ADT) {
            return false;
        }
        let written = codes.iter().filter(|&&code| code != R_ELIDED_ADT).count();
        count(prog, sig.ret, 0).is_some_and(|total| total > written)
    } else {
        count(prog, sig.ret, 0).is_some_and(|total| total > 0)
    }
}

/// The regions of a value of type t, tree's first (count's order, taken off it), split into those of its type arguments
/// u and the rest. Whether it has such an argument; None where a part's regions are not known by position (a closure)
#[allow(clippy::too_many_arguments)]
fn split_at(prog: &Program, t: Ty, u: Ty, tree: &mut &[u32], within: bool, inside: &mut Vec<u32>, outside: &mut Vec<u32>, depth: u32) -> Option<bool> {
    let within = within || t == u;
    let n = match t {
        Ty::Ref(..) => 1,
        Ty::Ptr(..) | Ty::Box(_) | Ty::Array(..) | Ty::Slice(_) => 0,
        Ty::Struct(sid) if prog.closure_of_struct.contains_key(&prog.base_of(sid)) => return None,
        Ty::Struct(sid) => lts_of(prog, prog.base_of(sid)),
        // (a fn pointer's or an object's regions: not told apart)
        _ => count(prog, t, depth)?,
    };
    let (own, rest) = tree.split_at_checked(n)?;
    *tree = rest;
    if within { &mut *inside } else { &mut *outside }.extend_from_slice(own);
    let mut found = within;
    let mut part = |x: Ty| {
        found |= split_at(prog, x, u, tree, within, inside, outside, depth + 1)?;
        Some(())
    };
    match t {
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => part(*i)?,
        Ty::Struct(sid) => prog.structs[sid as usize].args.iter().try_for_each(|&a| part(a))?,
        _ => {}
    }
    Some(found)
}

pub fn count(prog: &Program, t: Ty, depth: u32) -> Option<usize> {
    if depth > 24 {
        return None;
    }
    Some(match t {
        Ty::Ref(_, i) => 1 + count(prog, *i, depth + 1)?,
        Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => count(prog, *i, depth + 1)?,
        Ty::Struct(sid) => {
            let (sd, base, _) = adt(prog, sid);
            // (a closure: the regions of what it captures, a capture by reference the borrow's region first)
            if prog.closure_of_struct.contains_key(&base) {
                let (ts, moved) = captures(prog, sid)?;
                let mut n = 0;
                for (j, &a) in ts.iter().enumerate() {
                    n += match (moved.get(j).copied().unwrap_or(false), a) {
                        (false, Ty::Ptr(_, i)) => 1 + count(prog, *i, depth + 1)?,
                        _ => count(prog, a, depth + 1)?,
                    };
                }
                return Some(n);
            }
            let mut n = lts_of(prog, base);
            for &a in &sd.args {
                n += count(prog, a, depth + 1)?;
            }
            n
        }
        Ty::Dyn(_) => 1,
        // (a fn pointer: its parameters' regions, then its result's)
        Ty::Fn(ft) => {
            let mut n = count(prog, ft.ret, depth + 1)?;
            for &p in &ft.params {
                n += count(prog, p, depth + 1)?;
            }
            n
        }
        Ty::Assoc(_) => return None,
        _ => 0,
    })
}

/// std's Cows in t, whose lifetime count does not see: the prelude declares them without one
pub fn cows(prog: &Program, t: Ty, depth: u32) -> usize {
    let go = |t: Ty| cows(prog, t, depth + 1);
    match t {
        _ if depth > 24 => 0,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => go(*i),
        Ty::Struct(sid) => {
            let (sd, base, _) = adt(prog, sid);
            if prog.closure_of_struct.contains_key(&base) { 0 } else { usize::from(prog.is_cow_type(t)) + sd.args.iter().map(|&a| go(a)).sum::<usize>() }
        }
        Ty::Fn(ft) => go(ft.ret) + ft.params.iter().map(|&p| go(p)).sum::<usize>(),
        _ => 0,
    }
}

/// The trait objects count sees in t whose text writes no lifetime (`Box<dyn Error>`)
pub fn default_dyns(prog: &Program, t: Ty, depth: u32) -> usize {
    let go = |t: Ty| default_dyns(prog, t, depth + 1);
    match t {
        _ if depth > 24 => 0,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => go(*i),
        Ty::Struct(sid) => {
            let (sd, base, _) = adt(prog, sid);
            if prog.closure_of_struct.contains_key(&base) { 0 } else { sd.args.iter().map(|&a| go(a)).sum() }
        }
        Ty::Dyn(n) => usize::from(!n.contains('\'')),
        Ty::Fn(ft) => go(ft.ret) + ft.params.iter().map(|&p| go(p)).sum::<usize>(),
        _ => 0,
    }
}

/// count's region slots of t, in its order: whether each is of a fn pointer type's signature (its parameters' or its
/// result's). A call's 'static result regions leave those as they are (rg_call, Program::opaque_static): a fn
/// pointer's parameter regions are what its caller gives it, not what the value holds (`-> impl Fn(&u8) + 'static {
/// eat as fn(&u8) }` is called with any reference)
fn fn_ptr_slots(prog: &Program, t: Ty, depth: u32, inside: bool, out: &mut Vec<bool>) -> Option<()> {
    if depth > 24 {
        return None;
    }
    match t {
        Ty::Ref(_, i) => {
            out.push(inside);
            fn_ptr_slots(prog, *i, depth + 1, inside, out)?;
        }
        Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => fn_ptr_slots(prog, *i, depth + 1, inside, out)?,
        Ty::Struct(sid) => {
            let (sd, base, _) = adt(prog, sid);
            if prog.closure_of_struct.contains_key(&base) {
                let (ts, moved) = captures(prog, sid)?;
                for (j, &a) in ts.iter().enumerate() {
                    match (moved.get(j).copied().unwrap_or(false), a) {
                        (false, Ty::Ptr(_, i)) => {
                            out.push(inside);
                            fn_ptr_slots(prog, *i, depth + 1, inside, out)?;
                        }
                        _ => fn_ptr_slots(prog, a, depth + 1, inside, out)?,
                    }
                }
                return Some(());
            }
            out.extend(std::iter::repeat_n(inside, lts_of(prog, base)));
            for &a in &sd.args {
                fn_ptr_slots(prog, a, depth + 1, inside, out)?;
            }
        }
        Ty::Dyn(_) => out.push(inside),
        Ty::Fn(ft) => {
            fn_ptr_slots(prog, ft.ret, depth + 1, true, out)?;
            for &p in &ft.params {
                fn_ptr_slots(prog, p, depth + 1, true, out)?;
            }
        }
        Ty::Assoc(_) => return None,
        _ => {}
    }
    Some(())
}

struct ImplRegionLayout {
    tree: RT,
    lifetimes: Vec<u32>,
    arguments: Vec<Option<RT>>,
}

/// Align a selected impl's written region codes with its concrete region tree.
fn impl_region_layout(prog: &Program, self_ty: Ty, head: &crate::types::RHeadSyn, substitutions: &[Option<Ty>]) -> Option<ImplRegionLayout> {
    let mut layout = RgSt::default();
    let arguments: Vec<Option<RT>> = substitutions.iter().map(|&arg| {
        let size = count(prog, arg?, 0)?;
        Some((0..size).map(|_| layout.var()).collect())
    }).collect();
    let lifetimes: Vec<u32> = head.lts.iter().map(|_| layout.var()).collect();
    let tree = layout.instantiate(prog, self_ty, Some(&head.self_slots), &lifetimes, &arguments, &mut RgSt::var)?;
    Some(ImplRegionLayout { tree, lifetimes, arguments })
}

/// The lifetime parameters of an impl's self type and their source regions.
pub(super) fn impl_self_regions(prog: &Program, self_ty: Ty, head: &crate::types::RHeadSyn, substitutions: &[Option<Ty>], source: &[u32]) -> Option<Vec<(u8, u32)>> {
    let ImplRegionLayout { tree, lifetimes, .. } = impl_region_layout(prog, self_ty, head, substitutions)?;
    if tree.len() != source.len() { return None; }
    Some(tree.into_iter().zip(source).filter_map(|(marker, &actual)| {
        let code = if marker == STATIC { R_STATIC } else {
            lifetimes.iter().position(|&id| id == marker).filter(|&i| i < R_STATIC as usize)? as u8
        };
        Some((code, actual))
    }).collect())
}

/// Find the source regions of the selected impl type argument in a `T: 'a` bound.
pub(super) fn impl_bound_type_regions(prog: &Program, self_ty: Ty, head: &crate::types::RHeadSyn, substitutions: &[Option<Ty>], parameter: u8, source: Option<&[u32]>) -> Option<RT> {
    let parameter = parameter as usize;
    let ty = substitutions.get(parameter).copied().flatten()?;
    if prog.has_param(ty) { return None; }
    if count(prog, ty, 0)? == 0 { return Some(vec![]); }
    let source = source?;
    // The ordinary type region tree records the object's bound. Its trait arguments
    // can carry additional regions that are needed to prove this outlives bound.
    if prog.tn(ty).contains("dyn ") { return None; }

    let ImplRegionLayout { tree, arguments, .. } = impl_region_layout(prog, self_ty, head, substitutions)?;
    if tree.len() != source.len() { return None; }

    let mut regions = Vec::new();
    for marker in arguments[parameter].as_ref()? {
        let start = regions.len();
        regions.extend(tree.iter().zip(source).filter_map(|(slot, &actual)| (slot == marker).then_some(actual)));
        if regions.len() == start { return None; }
    }
    Some(regions)
}

/// A deref of a reference of region r on the way to a place: a reborrow of the place lives no longer than r. Through
/// a shared reference, no longer than it alone (NLL's supporting prefixes stop there: `&**p` with p: &mut &'y T lives
/// as long as 'y)
fn deref(ds: &mut Vec<u32>, r: u32, mutable: bool) {
    if !mutable {
        ds.clear();
    }
    ds.push(r);
}

/// Where e is written: borrowck's position, else that of the path it calls or of its receiver
fn epos(e: &Expr) -> Sp {
    let p = super::borrowck::pos(e);
    if p.line != 0 {
        return p;
    }
    match strip(e) {
        Expr::Call(f, _) => epos(f),
        Expr::MethodCall(r, ..) => epos(r),
        Expr::Path(_, p) | Expr::Struct(p, ..) => p.pos,
        Expr::Block(_, _, b) => match b.stmts.last() {
            Some(Stmt::Expr(t, _)) => epos(t),
            _ => p,
        },
        _ => p,
    }
}

/// A closure body's value (its tail, the branches of an `if` / `match` there, what a `return` returns) that is a
/// mutable borrow of a place rooted at one of caps: its position
pub fn fnmut_escape(body: &Expr, caps: &[&str]) -> Option<Sp> {
    if caps.is_empty() {
        return None;
    }
    fn root(e: &Expr) -> Option<&str> {
        match strip(e) {
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => Some(p.segs[0].name.as_str()),
            Expr::Field(x, _, _) | Expr::Index(x, _, _) => root(x),
            Expr::Unary(op, x, _) if op == "*" => root(x),
            _ => None,
        }
    }
    fn value(e: &Expr, caps: &[&str], depth: u32) -> Option<Sp> {
        if depth > 16 {
            return None;
        }
        match strip(e) {
            Expr::Ref(true, x) if root(x).is_some_and(|r| caps.contains(&r)) => Some(super::borrowck::pos(e)).filter(|s| s.line != 0).or_else(|| Some(epos(x))),
            Expr::Block(_, _, b) => {
                for st in &b.stmts {
                    if let Some(sp) = returns(st, caps, depth + 1) {
                        return Some(sp);
                    }
                }
                match b.stmts.last() {
                    Some(Stmt::Expr(t, false)) => value(t, caps, depth + 1),
                    _ => None,
                }
            }
            Expr::If(_, b, els) => {
                let t = match b.stmts.last() {
                    Some(Stmt::Expr(t, false)) => value(t, caps, depth + 1),
                    _ => None,
                };
                t.or_else(|| els.as_deref().and_then(|e| value(e, caps, depth + 1)))
            }
            Expr::Match(_, arms) => arms.iter().find_map(|a| value(&a.body, caps, depth + 1)),
            _ => None,
        }
    }
    // (a `return` among a block's statements: only as a statement of its own, not inside nested closures)
    fn returns(st: &Stmt, caps: &[&str], depth: u32) -> Option<Sp> {
        match st {
            Stmt::Expr(e, _) => match strip(e) {
                Expr::Return(Some(v), _) => value(v, caps, depth + 1),
                _ => None,
            },
            _ => None,
        }
    }
    value(body, caps, 0)
}

/// e has no value: it panics, returns, breaks or continues (as written)
fn diverges(e: &Expr) -> bool {
    match strip(e) {
        Expr::Return(..) | Expr::Break(..) | Expr::Continue(..) => true,
        Expr::Macro(p, _, _) => p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "panic" | "unreachable" | "todo" | "unimplemented")),
        Expr::Block(_, _, b) => match b.stmts.last() {
            Some(Stmt::Expr(t, _)) => diverges(t),
            _ => false,
        },
        _ => false,
    }
}

fn recv_sp(r: &Option<Sp>, or: Sp) -> Sp {
    r.unwrap_or(or)
}

/// A requirement a closure's body writes on one of its parameters (closure_reqs)
pub(crate) struct ClosureReq<'e> {
    /// the parameter's type argument (the closure's)
    pub param: usize,
    /// a `let`'s annotation, the parameter its initializer (`let y: &'static u32 = x;`)
    pub ann: Option<&'e PTy>,
    /// or a call whose turbofish writes a lifetime (`W::<&'static u32>(x)`), the parameter its argument `arg`
    pub call: Option<&'e Expr>,
    pub arg: usize,
    pub sp: Sp,
}

/// The requirements a closure's body (its statements and its value, not nested blocks) writes on its parameters
/// (params: by name, their type arguments), as rustc propagates a closure's region requirements to its calls
pub(crate) fn closure_reqs<'e>(body: &'e Expr, params: &[(String, usize)], out: &mut Vec<ClosureReq<'e>>) {
    if params.is_empty() {
        return;
    }
    // (the parameters still in scope: a `let` that binds a name shadows it for the statements after it)
    fn param(live: &[(String, usize)], e: &Expr) -> Option<usize> {
        match strip(e) {
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => live.iter().find(|x| x.0 == p.segs[0].name).map(|x| x.1),
            _ => None,
        }
    }
    fn call<'e>(live: &[(String, usize)], e: &'e Expr, out: &mut Vec<ClosureReq<'e>>) {
        // (a fn's or a constructor's turbofish, or a method's: `S.take::<&'static u32>(x)`)
        let (gs, a): (&[GArg], &[Expr]) = match strip(e) {
            Expr::Call(f, a) => match strip(f) {
                Expr::Path(None, p) => match p.segs.last() {
                    Some(sg) => (&sg.args, a),
                    None => return,
                },
                _ => return,
            },
            Expr::MethodCall(_, _, gs, a, _) => (gs, a),
            _ => return,
        };
        let writes = gs.iter().any(|g| matches!(g, GArg::Ty(t) if crate::regions::names_lt(t)));
        if !writes {
            return;
        }
        for (j, x) in a.iter().enumerate() {
            if let Some(g) = param(live, x) {
                out.push(ClosureReq { param: g, ann: None, call: Some(e), arg: j, sp: super::borrowck::pos(x) });
            }
        }
    }
    let mut live: Vec<(String, usize)> = params.to_vec();
    let Expr::Block(_, _, b) = strip(body) else {
        call(&live, body, out);
        return;
    };
    for st in &b.stmts {
        match st {
            Stmt::Let(q, t, init, _, _) => {
                if let Some(init) = init {
                    match (t, param(&live, init)) {
                        (Some(t), Some(g)) if crate::regions::names_lt(t) => out.push(ClosureReq { param: g, ann: Some(t), call: None, arg: 0, sp: super::borrowck::pos(init) }),
                        _ => call(&live, init, out),
                    }
                }
                // (`let x = &C;`: the x after it is that local, not the parameter)
                live.retain(|x| !super::borrowck::pat_binds(q, &x.0));
            }
            Stmt::Expr(e, _) => call(&live, e, out),
            _ => {}
        }
    }
}

fn strip(e: &Expr) -> &Expr {
    match e {
        Expr::Paren(x) => strip(x),
        e => e,
    }
}

/// `x`, `x.f`: the text of a place for messages
fn place_text(e: &Expr) -> Option<String> {
    match strip(e) {
        Expr::Path(None, p) if p.segs.len() == 1 => Some(p.segs[0].name.clone()),
        Expr::Field(x, f, _) => Some(format!("{}.{f}", place_text(x)?)),
        Expr::Index(x, _, _) => place_text(x),
        // (`*b` of a Box the function owns)
        Expr::Unary(op, x, _) if op == "*" => Some(format!("*{}", place_text(x)?)),
        _ => None,
    }
}

impl RgSt {
    pub fn var(&mut self) -> u32 {
        self.n += 1;
        self.n
    }

    /// a: b
    /// The region a closure's code names (Rg::closure): a placeholder, one from outside, or one of the function it is
    /// in (all universal, made once each)
    pub fn clo_reg(&mut self, c: u8) -> u32 {
        if c == R_STATIC {
            return STATIC;
        }
        if c == R_ELIDED {
            return self.var();
        }
        if let Some(&(_, v)) = self.clo_regs.iter().find(|x| x.0 == c) {
            return v;
        }
        let v = self.var();
        self.univ.push((v, "'_".to_string()));
        if (CLO_S..R_STATIC).contains(&c) {
            self.soft.push(v);
        } else if c >= CLO_U {
            self.outer_univ.push(v);
        } else if c >= CLO_E {
            self.externals.push(v);
        }
        self.clo_regs.push((c, v));
        v
    }

    pub fn edge(&mut self, a: u32, b: u32, sp: Sp) {
        if a != b && a != STATIC {
            self.edges.push((a, b, sp));
        }
    }

    fn constrain(&mut self, a: u32, b: u32, v: Var, sp: Sp) {
        match v {
            Var::Co => self.edge(a, b, sp),
            Var::Contra => self.edge(b, a, sp),
            Var::Inv => {
                self.edge(a, b, sp);
                self.edge(b, a, sp);
            }
            Var::Bi => {}
        }
    }

    /// A tree of fresh variables for t
    pub fn fresh(&mut self, prog: &Program, t: Ty) -> Option<RT> {
        if !self.ph.is_empty() || (self.in_closure && prog.holds_placeholder(t, 0)) {
            let mut out = vec![];
            return self.fresh_ph(prog, t, &mut out, 0).map(|_| out);
        }
        let n = count(prog, t, 0)?;
        Some((0..n).map(|_| self.var()).collect())
    }

    /// fresh, with the placeholders' regions where their types are (in count's order)
    fn fresh_ph(&mut self, prog: &Program, t: Ty, out: &mut RT, depth: u32) -> Option<()> {
        if depth > 24 {
            return None;
        }
        match t {
            Ty::Ref(_, i) => {
                let v = self.var();
                out.push(v);
                self.fresh_ph(prog, *i, out, depth + 1)?;
            }
            Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.fresh_ph(prog, *i, out, depth + 1)?,
            Ty::Struct(sid) => {
                if let Some(&(_, v)) = self.ph.iter().find(|x| x.0 == sid) {
                    out.push(v);
                    return Some(());
                }
                // (in a closure's body, a placeholder of its function's: a region from outside, as a capture's is,
                // which the closure's own placeholders (its signature's binder's) only 'static outlives; 'static
                // itself where the function bounds the parameter by it (nll/closure-requirements/
                // thread_scope_incorrect_implied_bound.rs))
                if self.in_closure && self.async_closure && prog.is_placeholder(sid) {
                    let v = self.var();
                    if placeholder_static_bound(prog, sid) {
                        self.known.push((v, STATIC));
                    }
                    self.univ.push((v, prog.structs[sid as usize].name.clone()));
                    self.outer_univ.push(v);
                    self.ph.push((sid, v));
                    out.push(v);
                    return Some(());
                }
                if self.in_closure && prog.is_placeholder(sid) {
                    let v = self.var();
                    for a in self.externals.clone() {
                        self.known.push((a, v));
                        self.known.push((v, a));
                    }
                    if placeholder_static_bound(prog, sid) {
                        self.known.push((v, STATIC));
                    }
                    self.univ.push((v, prog.structs[sid as usize].name.clone()));
                    self.externals.push(v);
                    self.ph.push((sid, v));
                    out.push(v);
                    return Some(());
                }
                let (sd, base, _) = adt(prog, sid);
                if prog.closure_of_struct.contains_key(&base) {
                    for _ in 0..count(prog, t, depth)? {
                        let v = self.var();
                        out.push(v);
                    }
                    return Some(());
                }
                for _ in 0..lts_of(prog, base) {
                    let v = self.var();
                    out.push(v);
                }
                for &a in &sd.args {
                    self.fresh_ph(prog, a, out, depth + 1)?;
                }
            }
            Ty::Dyn(_) => {
                let v = self.var();
                out.push(v);
            }
            Ty::Fn(ft) => {
                for &p in &ft.params {
                    self.fresh_ph(prog, p, out, depth + 1)?;
                }
                self.fresh_ph(prog, ft.ret, out, depth + 1)?;
            }
            Ty::Assoc(_) => return None,
            _ => {}
        }
        Some(())
    }

    pub fn variance(&mut self, prog: &Program, base: u32) -> std::sync::Arc<[Var]> {
        self.variance.variance(prog, base, &self.ph)
    }

    pub(crate) fn code_variances(&mut self, prog: &Program, t: Ty, codes: &[u8], n: usize, ng: usize) -> Option<Vec<Var>> {
        self.variance.code_variances(prog, t, codes, n, ng, &self.ph)
    }

    /// The tree of a type written with region codes: a signature's parameter (generic: its type parameters' trees are
    /// targs) or a field. `lts`: the variables of the lifetimes the codes name; `elided`: makes the variable of an
    /// elided region
    #[allow(clippy::too_many_arguments)]
    fn inst(&mut self, prog: &Program, t: Ty, c: &mut Codes, lts: &[u32], targs: &[Option<RT>], elided: &mut dyn FnMut(&mut RgSt) -> u32, out: &mut RT, depth: u32) {
        if depth > 24 || !c.ok {
            c.ok = false;
            return;
        }
        let parent = c.parent.take();
        // (a type alias written without its lifetimes (`b: A` with `type A<'a> = &'a isize`): one marker for what it
        // stands for, whose regions are all elided)
        if matches!(t, Ty::Ref(..) | Ty::Dyn(_) | Ty::Fn(_)) && c.codes.is_some_and(|x| x.get(c.pos) == Some(&R_ELIDED_ADT)) {
            // (an alias whose definition fixes a lifetime (`type S = &'static u8;`): which alias this is, and so
            // which of its regions are fixed, is not known here. Not followed)
            if prog.alias_fixed_lt {
                c.ok = false;
                return;
            }
            c.pos += 1;
            let mut all = Codes { codes: None, pos: 0, ok: true, parent };
            self.inst(prog, t, &mut all, lts, targs, elided, out, depth + 1);
            c.ok &= all.ok;
            return;
        }
        let region = |me: &mut RgSt, c: &mut Codes, elided: &mut dyn FnMut(&mut RgSt) -> u32| -> u32 {
            match c.next() {
                R_STATIC => STATIC,
                R_ELIDED => elided(me),
                R_BOUND => match (me.bound_univ, me.fn_bound_ret) {
                    (Some(u), _) => u,
                    (None, Some(v)) => v,
                    (None, None) => {
                        let v = me.var();
                        if let Some(b) = &mut me.fn_bound {
                            b.push(v);
                        }
                        me.late_bound.push(v);
                        v
                    }
                },
                // (a lifetime the fn pointer type binds by name: one region wherever it is written in it)
                x if x >= R_BOUND_N => match me.bound_univ {
                    Some(u) => u,
                    None => match me.bound_n.iter().find(|b| b.0 == x) {
                        Some(&(_, v)) => v,
                        None => {
                            let v = me.var();
                            if let Some(b) = &mut me.fn_bound {
                                b.push(v);
                            }
                            me.late_bound.push(v);
                            me.bound_n.push((x, v));
                            v
                        }
                    },
                },
                x if (x as usize) < lts.len() => lts[x as usize],
                _ => {
                    c.ok = false;
                    0
                }
            }
        };
        match t {
            Ty::Ref(_, i) => {
                let r = region(self, c, elided);
                out.push(r);
                c.parent = Some(r);
                self.inst(prog, *i, c, lts, targs, elided, out, depth + 1);
            }
            Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) => self.inst(prog, *i, c, lts, targs, elided, out, depth + 1),
            Ty::Box(i) => {
                c.elided_adt();
                self.inst(prog, *i, c, lts, targs, elided, out, depth + 1)
            }
            Ty::Struct(sid) => {
                let (sd, base, tuple) = adt(prog, sid);
                if prog.closure_of_struct.contains_key(&base) {
                    c.ok = false;
                    return;
                }
                let n = lts_of(prog, base);
                let own0 = out.len();
                if !tuple {
                    if n == 0 {
                        c.elided_adt();
                    } else if c.elided_adt() {
                        for _ in 0..n {
                            let r = elided(self);
                            out.push(r);
                        }
                    } else {
                        for _ in 0..n {
                            let r = region(self, c, elided);
                            out.push(r);
                        }
                    }
                }
                // (a placeholder: its region is the same wherever its type is)
                if n > 0 && !self.ph.is_empty() {
                    if let Some(&(_, v)) = self.ph.iter().find(|x| x.0 == sid) {
                        out.truncate(own0);
                        out.push(v);
                    }
                }
                let ar = prog.adt_regions.get(&base);
                for (j, &a) in sd.args.iter().enumerate() {
                    // (a trait object as a type argument: its default lifetime is the parameter's one lifetime bound
                    // (`struct Ref<'a, T: 'a>` makes `Ref<'a, dyn Tr>` `dyn Tr + 'a`); with two, a variable of its own)
                    if matches!(a, Ty::Dyn(_)) {
                        if let (Some(ar), Some(gn)) = (ar, prog.structs[base as usize].generics.get(j)) {
                            let bs: Vec<u8> = ar.ty_outlives.iter().filter(|x| x.0 == *gn).map(|x| x.1).collect();
                            match bs.as_slice() {
                                [] => {}
                                [R_STATIC] => c.parent = Some(STATIC),
                                [k] if (*k as usize) < n => c.parent = out.get(own0 + *k as usize).copied(),
                                _ => c.parent = Some(self.var()),
                            }
                        }
                    }
                    self.inst(prog, a, c, lts, targs, elided, out, depth + 1);
                }
            }
            Ty::Param(g) => match targs.get(g as usize) {
                Some(Some(t)) => out.extend_from_slice(t),
                Some(None) => c.ok = false,
                None => {}
            },
            Ty::Dyn(name) => {
                // A trait requiring static implementors has a static object lifetime even behind a shorter reference.
                // Otherwise take the containing type's lifetime or the default for a signature or expression.
                let v = match c.next() {
                    code if (code == R_DYN_DEFAULT || code == R_ELIDED && c.codes.is_none())
                        && !prog.trait_self_outlives.is_empty()
                        && bound_self_static(prog, &mut self.self_static, crate::types::dyn_autos(name).0) => STATIC,
                    R_DYN_DEFAULT => match parent {
                        // (`&dyn Tr` of a body's annotation or cast with the reference's lifetime elided: the object's
                        // lifetime is inferred as well, not the reference's, which its uses may want shorter (`let d:
                        // &dyn Tr = &o; d.m()` with `impl dyn Tr { fn m(&self) }`, whose `dyn Tr` is `+ 'static`).
                        // Not `&'a dyn Tr`: 'a is its default then)
                        Some(_) if self.dyn_infer && c.codes.is_some_and(|x| c.pos >= 2 && x.get(c.pos - 2) == Some(&R_ELIDED)) => self.var(),
                        Some(r) => r,
                        None if self.dyn_infer => self.var(),
                        None => STATIC,
                    },
                    // (`dyn Tr + '_`: an elided lifetime, as any other `'_` (a fresh one of a call's parameter); not the
                    // default, which in `Box<dyn Tr>` is 'static)
                    R_ELIDED if c.codes.is_some() => elided(self),
                    R_ELIDED => match parent {
                        Some(r) => r,
                        None if self.dyn_infer => self.var(),
                        None => STATIC,
                    },
                    R_STATIC => STATIC,
                    x if (x as usize) < lts.len() => lts[x as usize],
                    _ => {
                        c.ok = false;
                        0
                    }
                };
                // (the lifetimes its trait's arguments name: the object has no slots for them)
                c.dyn_args();
                out.push(v);
            }
            // (a fn pointer: the regions it binds are its own, as are those elided in it)
            // (written as a type alias (no R_FN): its regions are its own; the alias's one code is read)
            Ty::Fn(ft) => {
                let mut own = |me: &mut RgSt| me.var();
                if c.next() == R_FN {
                    // (the names the outermost fn pointer type binds are its own)
                    let outer_n = (self.fn_inst == 0).then(|| std::mem::take(&mut self.bound_n));
                    self.fn_inst += 1;
                    // (the regions its parameters bind; its result's are the one of them, as elision makes them, or
                    // fresh. A fn pointer within is a binder of its own)
                    let saved = (self.fn_bound.replace(vec![]), self.fn_bound_ret.take());
                    for &p in &ft.params {
                        self.inst(prog, p, c, lts, targs, &mut own, out, depth + 1);
                    }
                    let mut ins = self.fn_bound.take().unwrap_or_default();
                    ins.sort_unstable();
                    ins.dedup();
                    self.fn_bound_ret = if ins.len() == 1 { Some(ins[0]) } else { None };
                    self.inst(prog, ft.ret, c, lts, targs, &mut own, out, depth + 1);
                    self.fn_bound = saved.0;
                    self.fn_bound_ret = saved.1;
                    self.fn_inst -= 1;
                    if let Some(o) = outer_n {
                        self.bound_n = o;
                    }
                } else {
                    let ok = c.ok;
                    let mut none = Codes { codes: None, pos: 0, ok: true, parent: None };
                    for &p in &ft.params {
                        self.inst(prog, p, &mut none, lts, targs, &mut own, out, depth + 1);
                    }
                    self.inst(prog, ft.ret, &mut none, lts, targs, &mut own, out, depth + 1);
                    c.ok = ok && none.ok;
                }
            }
            // (a placeholder instance's associated type of a type parameter: its placeholder's region, the same
            // wherever it is (rg_begin). The mark a path `T::Foo` is written with, R_ELIDED_ADT, is read)
            Ty::Assoc(a) => {
                let v = match a.base {
                    Ty::Param(g) => match targs.get(g as usize) {
                        Some(Some(t)) if t.len() == 1 => self.assoc_regs.iter().find(|x| x.0 == t[0] && x.1 == a.name).map(|x| x.2),
                        _ => None,
                    },
                    _ => None,
                };
                match v {
                    Some(v) => {
                        if c.codes.is_some_and(|cs| cs.get(c.pos) == Some(&R_ELIDED_ADT)) {
                            c.pos += 1;
                        }
                        out.push(v);
                    }
                    None => c.ok = false,
                }
            }
            _ => {}
        }
    }

    /// Instantiate t with codes (all of them must be read)
    #[allow(clippy::too_many_arguments)]
    pub fn instantiate(&mut self, prog: &Program, t: Ty, codes: Option<&[u8]>, lts: &[u32], targs: &[Option<RT>], elided: &mut dyn FnMut(&mut RgSt) -> u32) -> Option<RT> {
        // (a parameter whose type is not followed)
        if codes.is_some_and(|c| c.contains(&R_UNKNOWN)) {
            return None;
        }
        let u0 = self.univ.len();
        let mut c = Codes { codes, pos: 0, ok: true, parent: None };
        let mut out = vec![];
        self.inst(prog, t, &mut c, lts, targs, elided, &mut out, 0);
        if c.ok && codes.is_none_or(|x| c.pos == x.len()) {
            return Some(out);
        }
        // (a type alias written without its lifetimes that stands for a Box or a struct (`Box<B>` with
        // `type B<'a> = Box<&'a u8>`): its marker is taken for the Box's own. Codes that name no region elide each
        // region, wherever it is, so the type alone gives them; not an alias that fixes a lifetime (see inst))
        if codes.is_some_and(|x| x.iter().all(|&c| c == R_ELIDED || c == R_ELIDED_ADT)) && !prog.alias_fixed_lt {
            self.univ.truncate(u0);
            let mut c = Codes { codes: None, pos: 0, ok: true, parent: None };
            let mut out = vec![];
            self.inst(prog, t, &mut c, lts, targs, elided, &mut out, 0);
            return c.ok.then_some(out);
        }
        None
    }

    /// sub <: sup at type t (the value of sub flows where sup is expected)
    pub fn relate(&mut self, prog: &Program, t: Ty, sub: &[u32], sup: &[u32], sp: Sp) {
        if sub.len() != sup.len() || count(prog, t, 0) != Some(sub.len()) {
            return;
        }
        let mut k = 0;
        self.rel(prog, t, sub, sup, &mut k, Var::Co, sp, 0);
    }

    /// A value of type from (tree sub) flows into a place of type to (tree sup), through the coercions that change
    /// its type: to a trait object (every region of the value outlives the object's), an array to a slice, a
    /// reference to one of what it derefs to (only the outer regions are related there)
    pub fn flow(&mut self, prog: &Program, from: Ty, to: Ty, sub: &[u32], sup: &[u32], sp: Sp) {
        // (no regions on either side: nothing to relate)
        if sub.is_empty() || sup.is_empty() {
            return;
        }
        if from == to {
            // One pointer layer can shorten a dyn lifetime by unsizing, even for
            // `&mut`. Standard Pin forwards that coercion to its pointer.
            let pointer = match from {
                Ty::Struct(sid) if prog.is_prelude_pin(sid) => prog.structs[sid as usize].args.first().copied().unwrap_or(from),
                _ => from,
            };
            if matches!(pointer, Ty::Ref(_, Ty::Dyn(_)) | Ty::Box(Ty::Dyn(_))) && sub.len() == sup.len() {
                for (&x, &y) in sub.iter().zip(sup) {
                    self.constrain(x, y, Var::Co, sp);
                }
                return;
            }
            // (the same for a struct whose unsized tail is the object, `&'a Archive<dyn Read + '_>` as
            // `&'a Archive<dyn Read + 'a>` (tar): its last region, the object's, may be shortened whatever the struct's
            // variance in it; the others are related as they are)
            if let Ty::Ref(_, inner @ Ty::Struct(_)) | Ty::Box(inner @ Ty::Struct(_)) = from
                && dyn_tail(prog, *inner, 0)
                && sub.len() == sup.len()
                && let (Some(&x), Some(&y)) = (sub.last(), sup.last())
            {
                let mut kept = sup.to_vec();
                *kept.last_mut().unwrap() = x;
                self.relate(prog, to, sub, &kept, sp);
                self.constrain(x, y, Var::Co, sp);
                return;
            }
            return self.relate(prog, to, sub, sup, sp);
        }
        let (mut i, mut j) = (0, 0);
        self.co(prog, from, to, sub, sup, (&mut i, &mut j), Var::Co, sp, 0);
    }

    #[allow(clippy::too_many_arguments)]
    fn co(&mut self, prog: &Program, from: Ty, to: Ty, sub: &[u32], sup: &[u32], ij: (&mut usize, &mut usize), v: Var, sp: Sp, depth: u32) -> bool {
        let (i, j) = ij;
        if depth > 24 {
            return false;
        }
        if from == to {
            let Some(c) = count(prog, to, 0) else { return false };
            let (Some(a), Some(b)) = (sub.get(*i..*i + c), sup.get(*j..*j + c)) else { return false };
            let mut k = 0;
            self.rel(prog, to, a, b, &mut k, v, sp, depth);
            *i += c;
            *j += c;
            return true;
        }
        let refs = |mut t: Ty| {
            let mut n = 0;
            while let Ty::Ref(_, i) = t {
                n += 1;
                t = *i;
            }
            n
        };
        let base = |mut t: Ty| {
            while let Ty::Ref(_, i) = t {
                t = *i;
            }
            t
        };
        match (from, to) {
            // (a deref coercion (`c: &&'a str` where a `&str` is expected): the reborrow `&**c` it is lives no longer
            // than the references it goes through from the inside out, and a shared one stops that (NLL's reborrow
            // constraints): of `&'1 &'a str` only 'a)
            // (not an unsizing to a trait object (`x: &'a &'static u32` as `&dyn Tr`, with `&u32: Tr`): that keeps the
            // outer reference, whose region is the object's. So too of a reference to one, which rustc unsizes rather
            // than derefs: `&mut dst` of `dst: &mut dyn Write` as a `&mut dyn Write` (tar) is an object of the `&mut dyn
            // Write`, whose regions outlive its own, not a reborrow of the one inside that must be as long)
            (Ty::Ref(..), Ty::Ref(m, b)) if refs(from) > refs(to) && !matches!(base(to), Ty::Dyn(_)) => {
                let mut f = from;
                let mut crossed: Vec<(u32, bool)> = vec![];
                while refs(f) >= refs(to) {
                    let (Ty::Ref(fm, fi), Some(&x)) = (f, sub.get(*i)) else { return false };
                    crossed.push((x, fm));
                    *i += 1;
                    if refs(f) == refs(to) {
                        f = *fi;
                        break;
                    }
                    f = *fi;
                }
                let Some(&y) = sup.get(*j) else { return false };
                for &(x, fm) in crossed.iter().rev() {
                    self.constrain(x, y, v, sp);
                    if !fm {
                        break;
                    }
                }
                *j += 1;
                self.co(prog, f, *b, sub, sup, (i, j), if m { v.then(Var::Inv) } else { v }, sp, depth + 1)
            }
            (Ty::Ref(_, a), Ty::Ref(m, b)) => {
                let (Some(&x), Some(&y)) = (sub.get(*i), sup.get(*j)) else { return false };
                self.constrain(x, y, v, sp);
                *i += 1;
                *j += 1;
                self.co(prog, *a, *b, sub, sup, (i, j), if m { v.then(Var::Inv) } else { v }, sp, depth + 1)
            }
            (Ty::Ref(_, a), Ty::Ptr(m, b)) => {
                // A raw pointer has the pointee's regions and no region for the reference itself.
                *i += 1;
                self.co(prog, *a, *b, sub, sup, (i, j), if m { v.then(Var::Inv) } else { v }, sp, depth + 1)
            }
            (Ty::Ptr(_, a), Ty::Ptr(m, b)) => self.co(prog, *a, *b, sub, sup, (i, j), if m { v.then(Var::Inv) } else { v }, sp, depth + 1),
            (Ty::Box(a), Ty::Box(b)) | (Ty::Array(a, _), Ty::Slice(b)) => self.co(prog, *a, *b, sub, sup, (i, j), v, sp, depth + 1),
            // Unsizing the tail of a struct preserves its other arguments and lifetimes.
            // Their regions follow the same variance as in a relation between equal types.
            (Ty::Struct(a), Ty::Struct(b)) if prog.base_of(a) == prog.base_of(b) && !is_closure(prog, a) => {
                let (sa, base, tuple) = adt(prog, a);
                let sb = &prog.structs[b as usize];
                if sa.args.len() != sb.args.len() { return false; }
                let n = lts_of(prog, base);
                let variance = self.variance(prog, base);
                for k in 0..n {
                    let (Some(&x), Some(&y)) = (sub.get(*i), sup.get(*j)) else { return false };
                    self.constrain(x, y, v.then(variance[k]), sp);
                    *i += 1;
                    *j += 1;
                }
                for (k, (&x, &y)) in sa.args.iter().zip(&sb.args).enumerate() {
                    let w = if tuple { Var::Co } else { variance.get(n + k).copied().unwrap_or(Var::Inv) };
                    if !self.co(prog, x, y, sub, sup, (i, j), v.then(w), sp, depth + 1) { return false; }
                }
                true
            }
            (_, Ty::Dyn(_)) => {
                let Some(c) = count(prog, from, 0) else { return false };
                let (Some(xs), Some(&y)) = (sub.get(*i..*i + c), sup.get(*j)) else { return false };
                for &x in xs {
                    self.constrain(x, y, Var::Co, sp);
                }
                *i += c;
                *j += 1;
                true
            }
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rel(&mut self, prog: &Program, t: Ty, sub: &[u32], sup: &[u32], k: &mut usize, v: Var, sp: Sp, depth: u32) {
        if depth > 24 {
            return;
        }
        match t {
            Ty::Ref(m, i) => {
                if self.fn_depth > 0 {
                    self.rel_fn(sub[*k], sup[*k], v, sp);
                }
                self.constrain(sub[*k], sup[*k], v, sp);
                *k += 1;
                self.rel(prog, *i, sub, sup, k, if m { v.then(Var::Inv) } else { v }, sp, depth + 1);
            }
            Ty::Ptr(m, i) => self.rel(prog, *i, sub, sup, k, if m { v.then(Var::Inv) } else { v }, sp, depth + 1),
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.rel(prog, *i, sub, sup, k, v, sp, depth + 1),
            // (a closure: covariant in what it captures)
            Ty::Struct(sid) if is_closure(prog, sid) => {
                let Some((ts, moved)) = captures(prog, sid) else { return };
                for (j, &a) in ts.iter().enumerate() {
                    match (moved.get(j).copied().unwrap_or(false), a) {
                        (false, Ty::Ptr(_, i)) => {
                            self.constrain(sub[*k], sup[*k], v, sp);
                            *k += 1;
                            self.rel(prog, *i, sub, sup, k, v, sp, depth + 1);
                        }
                        _ => self.rel(prog, a, sub, sup, k, v, sp, depth + 1),
                    }
                }
            }
            Ty::Struct(sid) => {
                let (sd, base, tuple) = adt(prog, sid);
                let n = lts_of(prog, base);
                let nv = self.variance(prog, base);
                for j in 0..n {
                    self.constrain(sub[*k], sup[*k], v.then(nv[j]), sp);
                    *k += 1;
                }
                for (j, &a) in sd.args.iter().enumerate() {
                    let w = if tuple { Var::Co } else { nv.get(n + j).copied().unwrap_or(Var::Inv) };
                    self.rel(prog, a, sub, sup, k, v.then(w), sp, depth + 1);
                }
            }
            Ty::Dyn(_) => {
                self.constrain(sub[*k], sup[*k], v, sp);
                *k += 1;
            }
            // (contravariant in its parameters, covariant in its result)
            Ty::Fn(ft) => {
                if self.fn_depth == 0 {
                    self.fn_pairs.clear();
                }
                self.fn_depth += 1;
                for &p in &ft.params {
                    self.rel(prog, p, sub, sup, k, v.then(Var::Contra), sp, depth + 1);
                }
                self.rel(prog, ft.ret, sub, sup, k, v, sp, depth + 1);
                self.fn_depth -= 1;
                if self.fn_depth == 0 {
                    self.rel_fn_binders(sp);
                }
            }
            _ => {}
        }
    }

    /// Within fn pointer types related with variance v (a of the value's, b of the place's): a region the place's
    /// type binds (a placeholder of the subtyping) is none of the value's regions it does not bind but itself
    /// ('static aside, which may outlive it). A region the value's type names that the check knows (a universal one,
    /// 'static, a callee's lifetime at a call) is not one the place's binds: `let _: for<'b> fn(&'b u32) = foo();`
    /// with `fn foo<'a>() -> fn(&'a u32)` is "one type is more general than the other" (E0308). One inference made
    /// may be either, so it is not taken
    fn rel_fn(&mut self, a: u32, b: u32, v: Var, sp: Sp) {
        if a != b && self.fn_pairs.len() < 256 {
            self.fn_pairs.push((a, b, v));
        }
        let lb = |x: u32| self.late_bound.contains(&x);
        let free = |x: u32| x == STATIC || self.call_lts.contains(&x) || (self.univ.iter().any(|u| u.0 == x) && !self.bound_univs.contains(&x));
        let bad = match v {
            Var::Co => lb(b) && !lb(a) && free(a) && a != STATIC,
            Var::Contra => lb(b) && !lb(a) && free(a),
            Var::Inv => (lb(b) && !lb(a) && free(a)) || (lb(a) && !lb(b) && free(b)),
            Var::Bi => false,
        };
        if bad {
            self.hr_errs.push((sp, "mismatched types: one type is more general than the other (E0308)".to_string()));
        }
    }

    /// At the end of the outermost fn pointer types related: two regions the place's type binds are placeholders of
    /// the subtyping, distinct, and the value's type's are its own for this relation only. Where the value's regions
    /// that its type binds join two of the place's (`va` related to `pa` and to `pb` where `pa: va: pb`, through an
    /// invariant position or a lifetime the value's binder names twice: `for<'a, 'b> fn(Inv<&'a &'b ()>, Inv<&'b &'a
    /// ()>, Inv<&'a ()>)` as one whose last is `Inv<&'b ()>`, regions/higher-ranked-implied.rs), one placeholder
    /// would have to outlive the other: "one type is more general than the other" (E0308)
    fn rel_fn_binders(&mut self, sp: Sp) {
        let pairs = std::mem::take(&mut self.fn_pairs);
        if pairs.len() < 2 {
            return;
        }
        let lb = |x: u32| self.late_bound.contains(&x);
        let subs: Vec<u32> = pairs.iter().map(|p| p.0).filter(|&a| lb(a)).collect();
        let sups: Vec<u32> = pairs.iter().map(|p| p.1).filter(|&b| lb(b) && !subs.contains(&b)).collect();
        if subs.is_empty() || sups.len() < 2 {
            return;
        }
        // (x: y edges among them)
        let mut edges: Vec<(u32, u32)> = vec![];
        for &(a, b, v) in &pairs {
            match v {
                Var::Co => edges.push((a, b)),
                Var::Contra => edges.push((b, a)),
                Var::Inv => {
                    edges.push((a, b));
                    edges.push((b, a));
                }
                Var::Bi => {}
            }
        }
        for &p in &sups {
            // (from p through the value's bound regions only)
            let mut seen = vec![p];
            let mut st = vec![p];
            while let Some(x) = st.pop() {
                for &(f, t) in &edges {
                    if f != x || seen.contains(&t) {
                        continue;
                    }
                    if t != p && sups.contains(&t) && x != p {
                        self.hr_errs.push((sp, "mismatched types: one type is more general than the other (E0308)".to_string()));
                        return;
                    }
                    seen.push(t);
                    if subs.contains(&t) {
                        st.push(t);
                    }
                }
            }
        }
    }

    /// The trees of a struct's lifetime parameters and type arguments, from the tree of an instance
    pub fn split_adt(&self, prog: &Program, sid: u32, t: &[u32]) -> Option<(Vec<u32>, Vec<Option<RT>>)> {
        let n = lts_of(prog, prog.base_of(sid));
        let own = t.get(..n)?.to_vec();
        let mut k = n;
        let mut args = vec![];
        for &a in &prog.structs[sid as usize].args {
            let c = count(prog, a, 0)?;
            args.push(Some(t.get(k..k + c)?.to_vec()));
            k += c;
        }
        Some((own, args))
    }

    /// The tree of field i (over all variants) of an instance sid whose tree is t
    pub fn field(&mut self, prog: &Program, sid: u32, i: usize, t: &[u32]) -> Option<RT> {
        let base = prog.base_of(sid);
        let bd = &prog.structs[base as usize];
        let ft = bd.fields.iter().map(|f| f.1).chain(bd.variants.iter().flat_map(|v| v.fields.iter().map(|f| f.1))).nth(i)?;
        let (own, args) = self.split_adt(prog, sid, t)?;
        let ar = prog.adt_regions.get(&base).cloned();
        let codes = ar.as_ref().map(|r| r.fields.get(i).map(|c| c.as_slice()).unwrap_or(&[]));
        self.instantiate(prog, ft, codes, &own, &args, &mut |me| me.var())
    }

    /// What the types of the signature imply among its regions: `&'a T` means every region in T outlives 'a; a
    /// struct's fields likewise (rustc's implied bounds, with the outlives requirements inferred from fields)
    pub fn implied(&mut self, prog: &Program, t: Ty, tree: &[u32], depth: u32) {
        if depth > 5 {
            return;
        }
        let mut k = 0;
        self.imp(prog, t, tree, &mut k, &mut vec![], depth);
    }

    /// What the types of a value written in the body require among its regions (its well-formedness): as imp's
    /// implied bounds, but as constraints (`let z: Option<&'b &'a u8>` needs 'a: 'b)
    pub fn wf(&mut self, prog: &Program, t: Ty, tree: &[u32], sp: Sp) {
        self.wf_sp = Some(sp);
        let mut k = 0;
        self.imp(prog, t, tree, &mut k, &mut vec![], 0);
        self.wf_sp = None;
    }

    /// wf of a struct's value its fields' values flowed into: only what the definition declares (what its fields
    /// imply already holds of them)
    pub fn wf_declared(&mut self, prog: &Program, t: Ty, tree: &[u32], sp: Sp) {
        self.wf_no_fields = true;
        self.wf(prog, t, tree, sp);
        self.wf_no_fields = false;
    }

    /// The places (addresses) of the reborrows whose region must outlive a universal region ('static too): the loan
    /// is live from where it is made to the end of the function. Not through the constraints of a returned value
    /// (ret_edges): those hold at the return, after which nothing runs, so such a reborrow is live where what holds
    /// it is live, as Polonius Alpha has it (`let b = &mut *a; if c { b } else { a }`)
    pub fn forever(&self) -> Vec<usize> {
        let mut loans = self.forever_by(self.kept_edges(), false);
        // Only an actual call with an invariant static argument extends a
        // local loan here. Returned loans have separate diagnostics at return.
        if !self.invariant_static.is_empty() && !self.owned_borrows.is_empty() {
            loans.extend(self.forever_by(self.kept_edges(), true));
        }
        loans
    }

    /// forever through every constraint, the returned values' too: what must outlive a universal region by being
    /// returned as well (Bk::ret_only is this less forever)
    pub fn forever_returned(&self) -> Vec<usize> {
        if self.ret_edges.is_empty() || super::no_polonius() {
            return vec![];
        }
        self.forever_by(vec![true; self.edges.len()], false)
    }

    fn forever_by(&self, keep: Vec<bool>, owned: bool) -> Vec<usize> {
        let loans = if owned { &self.owned_borrows } else { &self.reborrows };
        if loans.is_empty() {
            return vec![];
        }
        let n = self.n as usize + 1;
        // (what outlives each variable, as one array (CSR): no allocation per variable)
        let mut start = vec![0u32; n + 1];
        for (i, &(a, b, _)) in self.edges.iter().enumerate() {
            if (a as usize) < n && (b as usize) < n && keep[i] {
                start[b as usize + 1] += 1;
            }
        }
        for k in 0..n {
            start[k + 1] += start[k];
        }
        let mut fill = start.clone();
        let mut rev = vec![0u32; start[n] as usize];
        for (i, &(a, b, _)) in self.edges.iter().enumerate() {
            if (a as usize) < n && (b as usize) < n && keep[i] {
                rev[fill[b as usize] as usize] = a;
                fill[b as usize] += 1;
            }
        }
        let mut seen = vec![false; n];
        let mut st: Vec<u32> = if owned {
            self.invariant_static.iter().copied().filter(|&v| v != STATIC && (v as usize) < n).collect()
        } else {
            std::iter::once(STATIC).chain(self.univ.iter().map(|u| u.0)).filter(|&v| (v as usize) < n).collect()
        };
        for &v in &st {
            seen[v as usize] = true;
        }
        while let Some(x) = st.pop() {
            for &y in &rev[start[x as usize] as usize..start[x as usize + 1] as usize] {
                if !seen[y as usize] {
                    seen[y as usize] = true;
                    st.push(y);
                }
            }
        }
        loans.iter().filter(|&&(_, r)| seen.get(r as usize).copied().unwrap_or(false)).map(|&(p, _)| p).collect()
    }

    /// The locals whose types' regions the reborrows (and borrows of receivers) must outlive, by the reborrow's
    /// address: as NLL, such a borrow is live while the local is (`foo.insert()` with `fn insert(&'a mut self)` in
    /// `impl<'a> Foo<'a>` borrows foo for as long as foo is used)
    /// The edges forever and holders follow: all but the returned values' (ret_edges), unless ZUSTC_NO_POLONIUS
    fn kept_edges(&self) -> Vec<bool> {
        let mut keep = vec![true; self.edges.len()];
        if !super::no_polonius() {
            for &(a, b) in &self.ret_edges {
                keep[a..b].iter_mut().for_each(|k| *k = false);
            }
        }
        keep
    }

    pub fn holders(&self) -> Vec<(usize, Vec<Loc>)> {
        // (the locals (the first 64) each variable is a region of the type of)
        let locs: Vec<(Loc, &RT)> = self.locals.iter().map(|(&l, t)| (l, t)).take(64).collect();
        let mut own = vec![0u64; self.n as usize + 1];
        for (i, (_, tr)) in locs.iter().enumerate() {
            for &v in tr.iter() {
                if v != STATIC && let Some(o) = own.get_mut(v as usize) {
                    *o |= 1 << i;
                }
            }
        }
        self.reached(&own).into_iter().map(|(p, m)| (p, (0..locs.len()).filter(|&i| m >> i & 1 == 1).map(|i| locs[i].0).collect())).collect()
    }

    /// The locals with a type argument u that hold a borrow only through regions of their type outside every such
    /// argument, with the borrow (as in holders): `'abbrev` of a `Cursor<'abbrev, R>`, or the reference's own region of
    /// a `&Attribute<R>`, for R's type
    pub fn holders_outside(&self, prog: &Program, u: Ty, ty: impl Fn(Loc) -> Option<Ty>) -> Vec<(Loc, usize)> {
        let mut locs: Vec<(Loc, Vec<u32>, Vec<u32>)> = vec![];
        for (&l, tree) in &self.locals {
            let (mut inside, mut outside) = (vec![], vec![]);
            if locs.len() < 32 && let Some(t) = ty(l)
                && split_at(prog, t, u, &mut tree.as_slice(), false, &mut inside, &mut outside, 0) == Some(true) && !outside.is_empty()
            {
                locs.push((l, inside, outside));
            }
        }
        if locs.is_empty() {
            return vec![];
        }
        let mut own = vec![0u64; self.n as usize + 1];
        for (i, (_, inside, outside)) in locs.iter().enumerate() {
            for (regions, bit) in [(inside, 2 * i), (outside, 2 * i + 1)] {
                for &v in regions {
                    if v != STATIC && let Some(o) = own.get_mut(v as usize) {
                        *o |= 1 << bit;
                    }
                }
            }
        }
        self.reached(&own).into_iter()
            .flat_map(|(p, m)| locs.iter().enumerate().filter(move |(i, _)| m >> (2 * i) & 3 == 2).map(move |(_, l)| (l.0, p)))
            .collect()
    }

    /// For each borrow whose region is known, the union of own over the variables its region outlives: what own gives
    /// each variable by its number. Those with none left out
    fn reached(&self, own: &[u64]) -> Vec<(usize, u64)> {
        if (self.reborrows.is_empty() && self.owned_borrows.is_empty()) || self.locals.is_empty() {
            return vec![];
        }
        let n = self.n as usize + 1;
        // (not through a returned value's constraints, which hold at the return (Rg::forever): a reborrow returned is
        // not held by a parameter whose type names the region it is returned for)
        let keep = self.kept_edges();
        // (what each variable outlives, as one array (CSR))
        let mut start = vec![0u32; n + 1];
        for (i, &(a, b, _)) in self.edges.iter().enumerate() {
            if (a as usize) < n && (b as usize) < n && keep[i] {
                start[a as usize + 1] += 1;
            }
        }
        for k in 0..n {
            start[k + 1] += start[k];
        }
        let mut fill = start.clone();
        let mut adj = vec![0u32; start[n] as usize];
        for (i, &(a, b, _)) in self.edges.iter().enumerate() {
            if (a as usize) < n && (b as usize) < n && keep[i] {
                adj[fill[a as usize] as usize] = b;
                fill[a as usize] += 1;
            }
        }
        let mut out = vec![];
        let mut seen = vec![0u32; n];
        let mut st = vec![];
        for (k, &(p, r)) in self.reborrows.iter().chain(&self.owned_borrows).enumerate() {
            if r as usize >= n {
                continue;
            }
            let stamp = k as u32 + 1;
            let mut m = 0u64;
            st.clear();
            st.push(r);
            seen[r as usize] = stamp;
            while let Some(x) = st.pop() {
                for &y in &adj[start[x as usize] as usize..start[x as usize + 1] as usize] {
                    if seen[y as usize] != stamp {
                        seen[y as usize] = stamp;
                        m |= own[y as usize];
                        st.push(y);
                    }
                }
            }
            if m != 0 {
                out.push((p, m));
            }
        }
        out
    }

    /// x outlives y: known (implied bounds), or required (wf)
    fn imp_rel(&mut self, x: u32, y: u32) {
        // (within a fn pointer type's parameters and result (imp): a region it binds is none of the function's,
        // nothing is implied of it)
        // A fn item argument gives these binders universal placeholders.
        // They are still local to the pointer signature during the WF walk.
        if self.imp_in_fn > 0 && (self.late_bound.contains(&x) || self.late_bound.contains(&y)
            || self.bound_univs.contains(&x) || self.bound_univs.contains(&y)) {
            return;
        }
        for r in self.imp_rec.iter_mut() {
            r.push((x, y));
        }
        match self.wf_sp {
            Some(sp) => self.edge(x, y, sp),
            None => self.known.push((x, y)),
        }
    }

    fn imp(&mut self, prog: &Program, t: Ty, tree: &[u32], k: &mut usize, outer: &mut Vec<u32>, depth: u32) {
        if *k > tree.len() || depth > 24 {
            return;
        }
        match t {
            Ty::Ref(_, i) => {
                let Some(&r) = tree.get(*k) else { return };
                for &o in outer.iter() {
                    self.imp_rel(r, o);
                }
                *k += 1;
                outer.push(r);
                self.imp(prog, *i, tree, k, outer, depth);
                outer.pop();
            }
            Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.imp(prog, *i, tree, k, outer, depth),
            Ty::Struct(sid) => {
                let Some(c) = count(prog, t, 0) else { return };
                let Some(me) = tree.get(*k..*k + c) else { return };
                let me = me.to_vec();
                for &r in &me {
                    for &o in outer.iter() {
                        self.imp_rel(r, o);
                    }
                }
                *k += c;
                // (what follows depends on the struct's type and the depth alone: computed once, by positions)
                let key = (sid, depth, self.wf_no_fields);
                if let Some(Some(pairs)) = self.imp_cache.get(&key) {
                    let pairs = pairs.clone();
                    for (a, b) in pairs {
                        let m = |i: u32| if i == u32::MAX { STATIC } else { me[i as usize] };
                        self.imp_rel(m(a), m(b));
                    }
                    return;
                }
                let record = !self.imp_cache.contains_key(&key);
                if record {
                    self.imp_rec.push(vec![]);
                }
                // (its type arguments are well formed: `Option<&'s &'l ()>` implies 'l: 's)
                // (a tuple's or a `PhantomData`'s at the same depth: they only hold their arguments, and a field
                // `PhantomData<(&'a K, &'a V)>` three structs down (hashbrown's set::Iter, Keys, map::Iter) still
                // implies K: 'a)
                if depth < 4 && !is_closure(prog, sid) {
                    if let Some((_, args)) = self.split_adt(prog, sid, &me) {
                        let (_, base, tuple) = adt(prog, sid);
                        let d = if tuple || prog.structs[base as usize].name == "PhantomData" { depth } else { depth + 1 };
                        for (&a, at) in prog.structs[sid as usize].args.iter().zip(args) {
                            if let Some(at) = at {
                                self.implied(prog, a, &at, d);
                            }
                        }
                    }
                }
                // (the fields: what the definition's types require of its parameters)
                let base = prog.base_of(sid);
                if let Some(ar) = prog.adt_regions.get(&base) {
                    let bd = &prog.structs[base as usize];
                    // (five structs down: png's `&mut StreamWriter<'a, W>`, whose `Wrapper<'a, W>` holds a
                    // `ChunkWriter<'a, W>` that holds a `ChunkOutput<'a, W>` of a `&'a mut Writer<W>`, implies W: 'a,
                    // as dashmap's set::Iter, around its map::Iter, of an `Arc<RwLockReadGuard<'a, ..>>`, does K: 'a)
                    if depth < 5 && !self.wf_no_fields {
                        let nf = bd.fields.len() + bd.variants.iter().map(|v| v.fields.len()).sum::<usize>();
                        let instance = &prog.structs[sid as usize];
                        // Symbolic instances do not have a field layout yet.
                        // Their definitions still impose outlives bounds.
                        let def = if instance.symbolic { bd } else { instance };
                        let fts: Vec<Ty> = def.fields.iter().chain(def.variants.iter().flat_map(|v| &v.fields))
                            .map(|f| if instance.symbolic { prog.subst(f.1, &instance.args) } else { f.1 }).collect();
                        for i in 0..nf {
                            let n0 = self.n;
                            if let (Some(ft), Some(fr)) = (fts.get(i).copied(), self.field(prog, sid, i, &me)) {
                                // (only the field's regions that are the struct's: fresh ones were made for nothing)
                                if fr.iter().all(|&x| x <= n0) {
                                    self.implied(prog, ft, &fr, depth + 1);
                                }
                            }
                        }
                    }
                    // Declared bounds apply to this type even at the limit for field traversal.
                    if !ar.outlives.is_empty() || !ar.ty_outlives.is_empty() {
                        let (own, args) = self.split_adt(prog, sid, &me).unwrap_or_default();
                        for &(a, b) in &ar.outlives {
                            if let (Some(&x), Some(&y)) = (own.get(a as usize), own.get(b as usize)) {
                                self.imp_rel(x, y);
                            }
                        }
                        for (tp, b) in &ar.ty_outlives {
                            // (`T: 'static` too: `struct Static<T: 'static>(T)` makes `Static<T>` need T: 'static)
                            let y = if *b == R_STATIC { Some(&STATIC) } else { own.get(*b as usize) };
                            let (Some(g), Some(&y)) = (bd.generics.iter().position(|x| x == tp), y) else { continue };
                            if let Some(Some(at)) = args.get(g) {
                                for &x in at {
                                    self.imp_rel(x, y);
                                }
                            }
                        }
                    }
                }
                if record {
                    let rec = self.imp_rec.pop().unwrap_or_default();
                    let pos = |v: u32| if v == STATIC { Some(u32::MAX) } else { me.iter().position(|&x| x == v).map(|p| p as u32) };
                    let pairs: Option<Vec<(u32, u32)>> = rec.iter().map(|&(x, y)| Some((pos(x)?, pos(y)?))).collect();
                    self.imp_cache.insert(key, pairs);
                }
            }
            Ty::Dyn(_) => {
                // The object must live as long as each enclosing borrow.
                // For `&'a Box<dyn Trait + 'b>` this implies `'b: 'a`.
                let Some(&r) = tree.get(*k) else { return };
                for &o in outer.iter() {
                    self.imp_rel(r, o);
                }
                *k += 1;
            }
            // (a fn pointer's types imply nothing)
            // (a fn pointer type: rustc's well-formedness walks into its parameters' and result's types, so the regions
            // it does not bind outlive the references around them (`&'a fn(&'d ())` implies 'd: 'a, nested in a
            // signature's fn pointer types too: lifetimes/issue-67498.rs). Not the regions it binds (imp_rel)
            Ty::Fn(ft) => {
                let start = *k;
                self.imp_in_fn += 1;
                for &p in &ft.params {
                    self.imp(prog, p, tree, k, outer, depth + 1);
                }
                self.imp(prog, ft.ret, tree, k, outer, depth + 1);
                self.imp_in_fn -= 1;
                // (as many as the type has, whatever the walk read)
                *k = start + count(prog, t, 0).unwrap_or(*k - start);
            }
            _ => {}
        }
    }

    /// The first universal region that must outlive another the function does not know it outlives
    pub fn check(&self) -> Option<(Sp, String)> {
        if self.edges.is_empty() && self.hr_errs.is_empty() {
            return None;
        }
        // (the universal regions and 'static, as indices; what each is known to outlive, closed)
        let mut ids: Vec<u32> = vec![STATIC];
        ids.extend(self.univ.iter().map(|u| u.0));
        let ix = |v: u32| ids.iter().position(|&x| x == v);
        let nu = ids.len();
        let mut k = vec![vec![false; nu]; nu];
        for i in 0..nu {
            k[i][i] = true;
            k[0][i] = true;
        }
        for &(a, b) in &self.known {
            if let (Some(i), Some(j)) = (ix(a), ix(b)) {
                k[i][j] = true;
            }
        }
        let close = |k: &mut Vec<Vec<bool>>| {
            for m in 0..nu {
                for i in 0..nu {
                    if k[i][m] {
                        for j in 0..nu {
                            if k[m][j] {
                                k[i][j] = true;
                            }
                        }
                    }
                }
            }
        };
        close(&mut k);
        // (a placeholder's associated type outlives what its placeholder and its bound's lifetimes all outlive)
        if !self.proj_comps.is_empty() {
            let mut changed = false;
            for (a, comps) in &self.proj_comps {
                let (Some(ai), Some(cs)) = (ix(*a), comps.iter().map(|&c| ix(c)).collect::<Option<Vec<usize>>>()) else { continue };
                for j in 0..nu {
                    if !k[ai][j] && cs.iter().all(|&c| k[c][j]) {
                        k[ai][j] = true;
                        changed = true;
                    }
                }
            }
            if changed {
                close(&mut k);
            }
        }
        let n = self.n as usize + 1;
        let mut adj: Vec<Vec<(u32, Sp)>> = vec![vec![]; n];
        for &(a, b, sp) in &self.edges {
            if (a as usize) < n && (b as usize) < n {
                adj[a as usize].push((b, sp));
            }
        }
        let mut errs: Vec<(Sp, String)> = vec![];
        for (ui, &(u, ref uname)) in self.univ.iter().enumerate() {
            let i = ui + 1;
            let mut seen = vec![false; n];
            seen[u as usize] = true;
            let mut st = vec![u];
            while let Some(x) = st.pop() {
                for &(y, sp) in &adj[x as usize] {
                    if seen[y as usize] {
                        continue;
                    }
                    seen[y as usize] = true;
                    if let Some(j) = ix(y) {
                        // (a closure's region from outside required to be 'static, or related to one of the function
                        // it is in: the caller's to know)
                        // (not the closure's environment required to be 'static: the closure has it for no longer
                        // than a call (a capture reborrowed into a `&'static mut`))
                        let outside = |a: u32, b: u32| self.externals.contains(&a) && (b == STATIC || self.outer_univ.contains(&b)) && !(self.in_closure && a == self.env_r && b == STATIC);
                        // (nor one of the function's that must outlive a placeholder, when the signature has regions
                        // from outside: the callee's lifetimes in the bound may be it, and what they imply is of them
                        // (`impl FnOnce(&mut &mut &'a i32)` with the function's 'a). With none, it must outlive every
                        // region the bound binds: `take(|_z| x)` with `F: FnMut(&isize) -> &isize`)
                        // (and only a placeholder one of them is known to outlive, as the signature's types imply:
                        // `&'b u32` next to `&'a u32` implies nothing of 'b, so `take(x, |_, _| x)` with
                        // `F: for<'b> FnOnce(&'b u32, &'a u32) -> &'b u32` returns x for every 'b)
                        let placeholder = |b: u32| {
                            !self.externals.contains(&b) && !self.outer_univ.contains(&b) && b != STATIC
                                && ix(b).is_some_and(|bj| self.named_external.iter().any(|&e| ix(e).is_some_and(|ei| k[ei][bj])))
                        };
                        if !k[i][j] && !outside(u, y) && !outside(y, u) && !self.open.contains(&(u, y)) && !(self.outer_univ.contains(&u) && placeholder(y)) && !self.soft.contains(&u) && !self.soft.contains(&y) {
                            let other = if j == 0 { "'static".to_string() } else { self.univ[j - 1].1.clone() };
                            // (a region the closure's signature binds flowing into one from outside)
                            let escapes = self.in_closure && !self.externals.contains(&u) && !self.outer_univ.contains(&u) && self.cap_regions.contains(&y);
                            // (a placeholder of a trait obligation's binder that must outlive, or be outlived by,
                            // another region: the impl selected holds for some of the binder's lifetimes only)
                            let hr = uname.split_once(HR_MARK).or_else(|| other.split_once(HR_MARK)).map(|x| x.1.to_string());
                            let call = (j == 0 && !self.in_closure && uname.starts_with('\''))
                                .then(|| self.static_args.iter().find(|(arg, _)| *arg == sp)).flatten();
                            let msg = if let Some(tr) = hr {
                                format!("implementation of `{tr}` is not general enough")
                            } else if escapes {
                                "borrowed data escapes outside of closure (a region of its signature flows into one from outside)".to_string()
                            } else if call.is_some() {
                                format!("borrowed data escapes outside of function (`{uname}` must outlive `'static`) (E0521)")
                            } else if let Some(tp) = uname.strip_suffix('#') {
                                // (a type parameter's placeholder: what its values may borrow must outlive `other`;
                                // E0311 when `other` has no name)
                                let code = match (j, other.as_str()) {
                                    (0, _) => 310,
                                    (_, "'_") => 311,
                                    _ => 309,
                                };
                                let what = if tp.starts_with('<') { "associated type" } else { "parameter type" };
                                format!("the {what} `{tp}` may not live long enough (it must outlive `{other}`) (E0{code})")
                            } else {
                                format!("lifetime may not live long enough (`{uname}` must outlive `{other}`)")
                            };
                            errs.push((call.map_or(sp, |&(_, site)| site), msg));
                        }
                    }
                    st.push(y);
                }
            }
        }
        // (a borrow of what the function owns that must outlive a universal region (or be 'static): it does not
        // live long enough)
        for (r, name, lsp) in &self.loans {
            let mut seen = vec![false; n];
            seen[*r as usize] = true;
            let mut st = vec![*r];
            let mut bad = false;
            // (the borrow escapes as the value returned: reported where it is returned)
            let mut ret_at = None;
            while let Some(x) = st.pop() {
                for &(y, esp) in &adj[x as usize] {
                    if seen[y as usize] {
                        continue;
                    }
                    seen[y as usize] = true;
                    if ix(y).is_some() {
                        bad = true;
                        if ret_at.is_none() && self.ret_sps.contains(&esp) {
                            ret_at = Some(esp);
                        }
                    }
                    st.push(y);
                }
            }
            match ret_at {
                Some(sp) if bad => errs.push((sp, if name.is_empty() {
                    "cannot return value referencing temporary value (E0515)".to_string()
                } else if super::borrowck::synthetic_param(name) {
                    "cannot return value referencing function parameter (E0515)".to_string()
                } else {
                    format!("cannot return value referencing local variable `{name}` (E0515)")
                })),
                _ if bad => errs.push((*lsp, if name.is_empty() { "temporary value dropped while borrowed (it must outlive the function)".to_string() } else { format!("`{name}` does not live long enough (borrowed value must outlive the function) (E0597)") })),
                _ => {}
            }
        }
        // (an `impl Trait` result's hidden type, before edition 2024: each of its regions is one of the lifetimes the
        // bounds name, or 'static, the least that every universal region flowing into it outlives and that outlives
        // every one it flows into (rustc's member constraints): with none, it captures a lifetime that does not appear
        // in the bounds (E0700). `if c { a } else { b }` of `Ordinary<'a>` and `Ordinary<'b>` as `impl Trait<'a,
        // 'b>`: neither 'a nor 'b is outlived by both)
        if !self.members.is_empty() {
            let mut radj: Vec<Vec<(u32, Sp)>> = vec![vec![]; n];
            for &(a, b, sp) in &self.edges {
                if (a as usize) < n && (b as usize) < n {
                    radj[b as usize].push((a, sp));
                }
            }
            // (the universal regions (and 'static) first met from r along g, with the edge from r on the way to each:
            // the value returned, `pick(a, b)`, as rustc's hidden type's span)
            let first_univ = |r: u32, g: &[Vec<(u32, Sp)>]| -> Vec<(usize, Sp)> {
                let mut seen = vec![false; n];
                seen[r as usize] = true;
                let (mut st, mut out) = (vec![(r, None)], vec![]);
                while let Some((x, from)) = st.pop() {
                    for &(y, sp) in &g[x as usize] {
                        if seen[y as usize] {
                            continue;
                        }
                        seen[y as usize] = true;
                        let from = from.unwrap_or(sp);
                        match ix(y) {
                            Some(j) => out.push((j, from)),
                            None => st.push((y, Some(from))),
                        }
                    }
                }
                out
            };
            let choices: Vec<usize> = self.member_choices.iter().filter_map(|&c| ix(c)).collect();
            for &r in &self.members {
                if (r as usize) >= n || ix(r).is_some() {
                    continue;
                }
                // (only 'static flowing into it, or nothing: any of them may be the one)
                let lower = first_univ(r, &radj);
                if lower.iter().all(|&(l, _)| l == 0) {
                    continue;
                }
                let upper = first_univ(r, &adj);
                let fits = |c: usize| lower.iter().all(|&(l, _)| k[l][c]) && upper.iter().all(|&(u, _)| k[c][u]);
                // (the one is the least of those that fit and that every other one that fits is comparable with, as
                // rustc's min choice: with two unrelated ones alone (`s: &'a u8` as `impl Cap<'b> + Cap<'c>` with 'a:
                // 'b and 'a: 'c), there is none (impl-trait/member-constraints/min-choice-reject-ambiguous.rs); beside
                // one that outlives both ('a of `impl Cap<'a> + Cap<'b> + Cap<'c>`), it is that one (min-choice.rs))
                let fit: Vec<usize> = choices.iter().copied().filter(|&c| fits(c)).collect();
                if !fit.iter().any(|&c| fit.iter().all(|&o| k[o][c] || k[c][o])) {
                    // (an `async fn`'s output: at its body, as rustc)
                    if let Some(sp) = self.member_at.or_else(|| lower.iter().map(|x| x.1).max_by_key(|sp| (sp.line, sp.col))) {
                        errs.push((sp, "hidden type for `impl Trait` captures lifetime that does not appear in bounds (E0700)".to_string()));
                    }
                }
            }
        }
        // (a trait obligation's placeholder: it is none of the regions of the outer universe, made before the
        // obligation (rustc's universes: `want_hrtb::<&u32>()` with `impl<'a> Foo<&'a isize> for &'a u32`), and it
        // outlives no region but those it is (it contains no point of the body: rustc's check_bound_universal_region,
        // `impl<'a, 'b: 'a> Foo<'b> for FooS<'a>` for `F: for<'b> Foo<'b>`). 'static and the universal regions are
        // the check above's)
        if !self.hr.is_empty() {
            let mut radj: Vec<Vec<u32>> = vec![vec![]; n];
            for (a, outs) in adj.iter().enumerate() {
                for &(b, _) in outs {
                    radj[b as usize].push(a as u32);
                }
            }
            let reach = |from: u32, g: &dyn Fn(u32) -> Vec<u32>| {
                let mut seen = vec![false; n];
                let mut st = vec![from];
                if (from as usize) < n {
                    seen[from as usize] = true;
                }
                while let Some(x) = st.pop() {
                    for y in g(x) {
                        if (y as usize) < n && !seen[y as usize] {
                            seen[y as usize] = true;
                            st.push(y);
                        }
                    }
                }
                seen
            };
            let univ = |v: u32| v == STATIC || self.univ.iter().any(|u| u.0 == v);
            for (p, v0, sp, tr) in &self.hr {
                if (*p as usize) >= n {
                    continue;
                }
                let fwd = reach(*p, &|x| adj[x as usize].iter().map(|e| e.0).collect());
                let bwd = reach(*p, &|x| radj[x as usize].clone());
                let bad = (1..n as u32).any(|y| y != *p && !univ(y) && fwd[y as usize] && (!bwd[y as usize] || y <= *v0));
                if bad {
                    errs.push((*sp, format!("implementation of `{tr}` is not general enough")));
                }
            }
        }
        errs.extend(self.hr_errs.iter().cloned());
        errs.sort_by_key(|e| (e.0.line, e.0.col));
        if debug() {
            for e in &errs {
                eprintln!("regionck: error candidate at {}:{}: {}", e.0.line, e.0.col, e.1);
            }
        }
        errs.into_iter().next()
    }
}

impl Cx<'_> {
    pub(crate) fn rg_on(&self) -> bool {
        self.rg.on && self.inline_depth == 0
    }

    /// At the start of the body: the universal regions of the signature, the trees of the parameters and of the
    /// return type. Only a function with at least two regions in its signature (or a named one) is checked
    pub(crate) fn rg_begin(&mut self, regions: Option<&RSigSyn>, params: &[(Loc, Ty)], self_elides: bool, force: bool) {
        let prog = self.prog;
        if !self.rg.imp_taken {
            let mut insts = self.insts.lock().unwrap();
            self.rg.imp_cache = std::mem::take(&mut insts.imp_cache);
            self.rg.variance = std::mem::take(&mut insts.variances);
            self.rg.imp_taken = true;
        }
        let rs = regions;
        let codes = |i: usize| rs.map(|r| r.slots.get(i).map(|c| c.as_slice()).unwrap_or(&[]));
        let mut rg = std::mem::take(&mut self.rg);
        for l in rs.map(|r| r.lts.as_slice()).unwrap_or(&[]) {
            let v = rg.var();
            // (`'_0`: a `'_` of the impl's header)
            rg.univ.push((v, if l.starts_with("'_") { "'_".to_string() } else { l.clone() }));
            rg.lts.push(v);
            rg.lt_names.push(l.clone());
        }
        let lts = rg.lts.clone();
        // (an instance: the generic signature's types, with fresh trees for the type parameters)
        let gsig = &prog.sigs[rg.base as usize];
        let generic = !rg.inst_args.is_empty() && gsig.params.len() == params.len();
        let targs: Vec<Option<RT>> = if generic {
            rg.inst_args.clone().into_iter().enumerate().map(|(i, t)| {
                let tree = rg.fresh(prog, t)?;
                if matches!(t, Ty::Fn(_) | Ty::Ref(..)) && let Some((_, bounds)) = gsig.generics.get(i)
                    && let Some(slots) = bounds.iter().find_map(|b| elided_callable_inputs(prog, t, b, &gsig.generics))
                {
                    rg.late_bound.extend(slots.into_iter().map(|i| tree[i]));
                }
                Some(tree)
            }).collect()
        } else {
            vec![]
        };
        // (a placeholder's associated types its bounds' traits declare (`<T# as MyTrait<'a>>::Output`): a region each,
        // the same wherever the type is (a parameter's `&'x T::Foo` too), universal (below). It outlives what the
        // trait's declaration bounds it by (`type Output: 'a`), what the function's where clauses do (`T::Output:
        // 'b`), and what its placeholder and the bound's lifetimes all outlive (nll/ty-outlives/
        // projection-where-clause-*.rs). Not of a bound with type arguments, or with a lifetime the function does not
        // name (the bound's own `for<'x>`): what it is of is not known)
        let mut assoc_ph: Vec<(usize, u32, u32, Vec<u32>, Vec<u32>)> = vec![];
        // (nor where a where clause bounds a type not read by a lifetime (`StrategyFor<A>: 'static` of a type alias,
        // the mark `#?`): it may be one of them)
        let unread = rs.is_some_and(|r| r.ty_outlives.iter().any(|x| x.0 == "#?"));
        if generic && !unread && !prog.assoc_bounds.is_empty() {
            for (k, &t) in rg.inst_args.clone().iter().enumerate() {
                let Ty::Struct(sid) = t else { continue };
                if !prog.is_placeholder(sid) {
                    continue;
                }
                let pname = gsig.generics.get(k).map(|g| g.0.clone()).unwrap_or_default();
                let bs = prog.structs[sid as usize].placeholder.clone().unwrap_or_default();
                for b in &bs {
                    let tr = b.split('<').next().unwrap_or(b).trim();
                    let short = tr.rsplit("::").next().unwrap_or(tr).to_string();
                    let blts = bound_lts(b);
                    let n_args = b.find('<').map_or(0, |_| b.matches(',').count() + 1);
                    if n_args != blts.len() {
                        continue;
                    }
                    let Some(regs) = blts.iter().map(|l| if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| lts.get(p).copied()) }).collect::<Option<Vec<u32>>>() else { continue };
                    let mut names: Vec<(&String, &Vec<String>)> = prog.assoc_bounds.iter().filter(|((t, _), _)| *t == short).map(|((_, n), d)| (n, d)).collect();
                    names.sort();
                    for (name, decl) in names {
                        // (the associated type as typeck finds it: not where an impl gives it (`impl<T> Trait for T {
                        // type Assoc = T; }`), as the body's types are then of that)
                        let Some(Ty::Struct(asid)) = prog.assoc_of(Ty::Struct(sid), name) else { continue };
                        if prog.assoc_placeholder_of(asid).is_none() {
                            continue;
                        }
                        if rg.ph.iter().any(|x| x.0 == asid) {
                            continue;
                        }
                        let va = rg.var();
                        rg.ph.push((asid, va));
                        // (by the placeholder's region: its tree's one region, which becomes the universal one)
                        if let Some(Some([vt])) = targs.get(k).map(|t| t.as_deref()) {
                            rg.assoc_regs.push((*vt, name.clone(), va));
                        }
                        let mut known = vec![];
                        for d in decl.iter().filter(|d| d.starts_with('\'')) {
                            let r = if d == "'static" { Some(STATIC) } else { d[1..].parse::<usize>().ok().and_then(|i| regs.get(i).copied()) };
                            known.extend(r);
                        }
                        if !known.contains(&STATIC) && !prog.trait_self_outlives.is_empty()
                            && decl.iter().filter(|bound| !bound.starts_with("'"))
                                .any(|bound| bound_self_static(prog, &mut rg.self_static, bound))
                        {
                            known.push(STATIC);
                        }
                        // (and by what the function's where clauses bound it by, the placeholder's bounds:
                        // `G::NodeId: IndexType` with petgraph's `trait IndexType: Copy + ... + 'static`)
                        if !known.contains(&STATIC) && !prog.trait_self_outlives.is_empty()
                            && prog.structs[asid as usize].placeholder.as_ref().is_some_and(|bs| {
                                bs.iter().filter(|bound| !bound.starts_with('\'')).any(|bound| bound_self_static(prog, &mut rg.self_static, bound))
                            })
                        {
                            known.push(STATIC);
                        }
                        let key = format!("{pname}::{name}");
                        for (tp, c) in rs.map(|r| r.ty_outlives.as_slice()).unwrap_or(&[]) {
                            if *tp == key {
                                known.extend(if *c == R_STATIC { Some(STATIC) } else { lts.get(*c as usize).copied() });
                            }
                        }
                        assoc_ph.push((k, asid, va, regs.clone(), known));
                    }
                }
            }
        }
        let mut trees: Vec<Option<RT>> = vec![];
        let mut inputs: Vec<u32> = vec![];
        for (i, &(_, t)) in params.iter().enumerate() {
            let t = if generic { gsig.params[i] } else { t };
            let mut el = |me: &mut RgSt| {
                let v = me.var();
                me.univ.push((v, "'_".to_string()));
                v
            };
            let universals = rg.univ.len();
            let mut tr = rg.instantiate(prog, t, codes(i), &lts, &targs, &mut el);
            // (a receiver of an impl whose self type has regions its header does not name (`impl<T: Buf> Buf for &mut
            // T`, whose `&'b self` is `&'b &'_ mut T`): `Self` is the receiver type's innermost, so its regions are
            // the last ones, each one of the impl's unnamed)
            if let (None, 0, true, Some(c)) = (&tr, i, gsig.has_self, codes(i)) {
                if rs.is_some_and(|r| r.self_slots.is_empty()) && !c.is_empty() && !c.contains(&R_UNKNOWN) {
                    let u0 = rg.univ.len();
                    let mut padded = c.to_vec();
                    for _ in 0..4 {
                        padded.push(R_ELIDED);
                        tr = rg.instantiate(prog, t, Some(&padded), &lts, &targs, &mut el);
                        if tr.is_some() {
                            break;
                        }
                        rg.univ.truncate(u0);
                    }
                }
            }
            // A generic pinned receiver can contain an associated type, as in
            // `Pin<&mut State<F, F::Output>>`. When there are no written region
            // codes, the normalized receiver supplies its implicit input slots.
            if tr.is_none() && i == 0 && gsig.has_self && generic && codes(i).is_none()
                && matches!(prog.pinned_reference(t), Some((true, _)))
                && let Some(n) = count(prog, params[i].1, 0)
            {
                rg.univ.truncate(universals);
                // (a type parameter's region is its placeholder's, here as in the other types of the signature)
                let own = rg.inst_args.iter().zip(&targs).filter_map(|(&arg, tree)| match (arg, tree.as_deref()) {
                    (Ty::Struct(sid), Some(&[v])) if prog.is_placeholder(sid) => Some((sid, v)),
                    _ => None,
                }).collect::<Vec<_>>();
                let kept = rg.ph.len();
                rg.ph.extend(own);
                let tree = rg.fresh(prog, params[i].1).filter(|tree| tree.len() == n);
                if let Some(tree) = &tree {
                    let placeholders: Vec<u32> = rg.ph.iter().map(|x| x.1).collect();
                    rg.univ.extend(tree.iter().filter(|v| !placeholders.contains(v)).map(|&v| (v, "'_".to_string())));
                }
                rg.ph.truncate(kept);
                tr = tree.or_else(|| Some((0..n).map(|_| el(&mut rg)).collect()));
            }
            if let Some(tr) = &tr {
                inputs.extend(tr.iter().copied().filter(|&v| v != STATIC && rg.univ.iter().any(|u| u.0 == v)));
            }
            trees.push(tr);
        }
        // (the return type's elided regions: of `&self` (or a receiver type naming `&Self`: `self: Box<&Self>`), else
        // of the one region among the parameters)
        let self_r = if self_elides { trees.first().and_then(|t| t.as_ref()).and_then(|t| t.first().copied()) } else { None };
        inputs.dedup();
        let one = if inputs.len() == 1 { Some(inputs[0]) } else { None };
        let mut bad = false;
        let ret_t = self.ret;
        let mut el = |_: &mut RgSt| match self_r.or(one) {
            Some(v) => v,
            None => {
                bad = true;
                STATIC
            }
        };
        let gret = if generic { gsig.ret } else { ret_t };
        let ret = rg.instantiate(prog, gret, codes(params.len()), &lts, &targs, &mut el);
        // (`-> &'a impl Trait` (Program::opaque_ref_captures): the hidden type's reference is of 'a, what else it
        // holds not followed)
        let ret = match (ret, codes(params.len())) {
            (None, Some(&[c, R_UNKNOWN])) if matches!(ret_t, Ty::Ref(..)) && prog.opaque_ref_captures.contains(&rg.base) => {
                match (lts.get(c as usize), count(prog, ret_t, 0)) {
                    (Some(&v), Some(k)) if k > 0 => Some(std::iter::once(v).chain((1..k).map(|_| rg.var())).collect()),
                    _ => None,
                }
            }
            (r, _) => r,
        };
        rg.implied_partial = trees.iter().any(|t| t.is_none()) || ret.is_none();
        rg.ret = ret.filter(|_| !bad && !(rg.member_unwritten && rg.member_lts.is_some()));
        // (an `impl Trait` result with no region among the parameters: its hidden type's regions are 'static)
        // (or one written `+ 'static`: `fn f<T>(x: T) -> impl Any + 'static`, its hidden type T must be 'static (E0310))
        // (not a closure, nor what holds one: its tree is of the variables it captures, not of the places it uses (RFC
        // 2229: `|| drop(&m.a.0)` through a `&'static` field borrows for 'static), which would be required for no reason)
        // (and `+ '_` that is 'static (Rg::opaque_anon_static): no region of the parameters is another)
        let anon_static = rg.opaque_anon_static && self_r.or(one).is_none() && inputs.is_empty();
        let static_opaque = (rg.static_opaque || anon_static) && !holds_closure(prog, ret_t, 0);
        let opaque = (inputs.is_empty() && !generic && rs.is_none() || static_opaque) && prog.opaque.contains(&rg.base);
        if opaque {
            rg.ret = count(prog, ret_t, 0).filter(|&c| c > 0).map(|c| vec![STATIC; c]);
        }
        // (a placeholder for a type parameter (zustc check of a generic fn nothing calls): its region is a universal
        // one, named as the placeholder (`T#`), that outlives what the parameter's `T: 'a` bounds name)
        if generic {
            for (k, &t) in rg.inst_args.clone().iter().enumerate() {
                let (Ty::Struct(sid), Some(Some(tr))) = (t, targs.get(k)) else { continue };
                let (Some(&v), true) = (tr.first(), prog.is_placeholder(sid)) else { continue };
                // (an `impl Trait` argument's parameter shown as written: `impl Debug`, not `__impl0`)
                let shown = format!("{}#", super::p2_call::placeholder_shown(prog, sid));
                rg.univ.push((v, shown));
                rg.ph.push((sid, v));
                let pname = gsig.generics.get(k).map(|g| g.0.as_str()).unwrap_or("");
                // (and what its bounds' traits require of their `Self` (`trait Tr<'a>: 'a`, `T: Tr<'x>`: T: 'x),
                // through supertraits)
                if !prog.trait_self_outlives.is_empty() {
                    let mut todo: Vec<(String, Vec<String>)> = gsig.generics.get(k).map(|g| g.1.iter().map(|b| (b.split('<').next().unwrap_or(b).trim().to_string(), bound_lts(b))).collect()).unwrap_or_default();
                    // (each trait with its lifetimes once: the supertraits of a bound list's traits meet (num's
                    // `CheckedSub: Sized + Sub<Self, Output = Self>`), and walked again they used up the steps before
                    // the one asking 'static (fraction's `T: GenericInteger + Clone + One + CheckedAdd + ...`))
                    let mut seen: Vec<(String, Vec<String>)> = vec![];
                    while let Some((tr, args)) = todo.pop() {
                        if seen.iter().any(|(t, a)| *t == tr && *a == args) {
                            continue;
                        }
                        if seen.len() >= 64 {
                            break;
                        }
                        seen.push((tr.clone(), args.clone()));
                        let short = tr.rsplit("::").next().unwrap_or(&tr).to_string();
                        let find = |m: &HashMap<String, Vec<String>>| m.get(&tr).or_else(|| m.iter().find(|(n, _)| n.rsplit("::").next() == Some(&short)).map(|(_, x)| x)).cloned();
                        for c in find(&prog.trait_self_outlives).unwrap_or_default() {
                            let b = if c == "static" { Some(STATIC) } else { c.parse::<usize>().ok().and_then(|i| args.get(i)).and_then(|l| if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| lts.get(p).copied()) }) };
                            if let Some(b) = b {
                                rg.known.push((v, b));
                            }
                        }
                        // (a supertrait's lifetimes: as written in the trait's header, not the bound's; only 'static
                        // and its unnamed ones are followed)
                        for sup in find(&prog.trait_supers).unwrap_or_default() {
                            todo.push((sup.split('<').next().unwrap_or(&sup).trim().to_string(), vec![]));
                        }
                    }
                }
                // (and `Self: 'b` of a method of an impl whose self type holds the parameter, `impl<T> Tr for
                // PhantomData<T>` with `where Self: 'static` (tokio's nonstatic_typeid): the self type's parts outlive
                // 'b too, as rustc's outlives components do)
                let in_self = || gsig.self_ty.is_some_and(|st| super::p2_call::surely_names_param(prog, st, k as u8, 0));
                for (tp, c) in rs.map(|r| r.ty_outlives.as_slice()).unwrap_or(&[]) {
                    if tp == pname || tp == "Self" && in_self() {
                        let b = if *c == R_STATIC { Some(STATIC) } else { lts.get(*c as usize).copied() };
                        if let Some(b) = b {
                            rg.known.push((v, b));
                        }
                    }
                }
                // (its associated types' regions, made before the parameters' trees: universal, and what each outlives)
                for (k2, asid, va, comps, known) in std::mem::take(&mut assoc_ph) {
                    if k2 != k {
                        assoc_ph.push((k2, asid, va, comps, known));
                        continue;
                    }
                    rg.univ.push((va, prog.structs[asid as usize].name.clone()));
                    rg.known.extend(known.into_iter().map(|r| (va, r)));
                    let mut cs = vec![v];
                    cs.extend(comps);
                    rg.proj_comps.push((va, cs));
                }
            }
        }
        let nuniv = rg.univ.len();
        // (or a signature that writes 'static: `fn f(x: isize) -> &'static [isize]`)
        // (or one whose fn pointer type names a lifetime it binds more than once: `x: for<'a> fn(Inv<&'a u8>, Inv<&'a
        // u8>)`, whose binder a flow may not split (rel_fn_binders))
        let names_bound_twice = |r: &RSigSyn| r.slots.iter().any(|cs| cs.iter().enumerate().any(|(i, &c)| c >= R_BOUND_N && cs[i + 1..].contains(&c)));
        // (or a parameter's type that names a struct of the program's bounding its parameter by a trait whose impls
        // relate regions, given a type with regions: rg_adt_bounds)
        let adt_bounded = || params_adt_bounded(prog, params.iter().map(|p| p.1));
        rg.on = force || adt_bounded() || nuniv >= 2 || (nuniv >= 1 && (rs.is_some() || has_dyn(prog, ret_t, 0) || placeholder_static_bounds(prog, &rg.inst_args))) || rs.is_some_and(Self::needs_static) || (opaque && rg.ret.is_some()) || rs.is_some_and(names_bound_twice) || !rg.opaque_hr.is_empty() || !rg.opaque_binds.is_empty()
            // (or an `async fn`'s with a region: its body's closure is checked against it, rg_closure_sig, and an `async`
            // block given for a 'static bound there holds what it captures, rg_static_async_block)
            || (rg.async_body != 0 && nuniv >= 1);
        if rg.on {
            for (i, &(loc, t)) in params.iter().enumerate() {
                if let Some(tr) = trees[i].clone() {
                    rg.implied(prog, t, &tr, 0);
                    rg.locals.insert(loc, tr);
                }
            }
            // (an impl's method: its self type is well formed, as its callers make sure)
            if let (Some(r), Some(isid)) = (rs, gsig.impl_of) {
                if !r.self_slots.is_empty() {
                    if let Some(st) = rg.instantiate(prog, Ty::Struct(isid), Some(&r.self_slots), &lts, &targs, &mut |me| me.var()) {
                        rg.implied(prog, Ty::Struct(isid), &st, 0);
                        rg.self_tree = Some((Ty::Struct(isid), st));
                    }
                }
            }
            if let Some(tr) = rg.ret.clone() {
                rg.implied(prog, ret_t, &tr, 0);
            }
            if let Some(r) = rs {
                // (and what a projection's self type implies of 'static, `<&'static &'s () as Tr>::Ty`: 's: 'static)
                let wf = r.derived.iter().filter(|d| d.0 == "#wf" && d.2 == R_STATIC).map(|d| (d.1, d.2));
                for (a, b) in r.outlives.iter().copied().chain(wf) {
                    let m = |c: u8| if c == R_STATIC { Some(STATIC) } else { lts.get(c as usize).copied() };
                    if let (Some(x), Some(y)) = (m(a), m(b)) {
                        rg.known.push((x, y));
                    }
                }
            }
            // (an `impl Trait` result whose bounds name lifetimes, before edition 2024: its hidden type's regions, fresh,
            // each to be one of those lifetimes or 'static (`impl Trait<'y>` of a `Cell<&'x u32>`: 'x must be 'y,
            // impl-trait/region-escape-via-bound.rs). Not of a closure, whose tree is of its captures)
            if let Some(names) = rg.member_lts.take().filter(|_| rg.ret.is_none() && !holds_closure(prog, ret_t, 0)) {
                // ("*": every lifetime in scope, edition 2024's capture of them all: the universal regions so far, those
                // of the fn's lifetimes and of the elided ones of its parameters)
                let choices: Option<Vec<u32>> = if names.len() == 1 && names[0] == "*" {
                    Some(rg.univ.iter().filter(|u| u.1.starts_with('\'')).map(|u| u.0).collect())
                } else {
                    names.iter().map(|l| if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| lts.get(p).copied()) }).collect()
                };
                if let Some(mut choices) = choices {
                    if let Some(tr) = rg.fresh(prog, ret_t).filter(|t| !t.is_empty()) {
                        choices.push(STATIC);
                        rg.members = tr.clone();
                        rg.member_choices = choices;
                        rg.ret = Some(tr);
                    }
                }
            }
            // (an `impl Trait + 'a` result (Rg::opaque_lt): 'a's region, each region of the result's tree outlives at
            // each value returned (rg_ret_at). A result with no tree (a generic fn's hidden type, which the signature's
            // codes do not describe) is given a fresh one. Not one that holds a closure, whose tree is of its captures)
            if !rg.opaque_lt.is_empty() && prog.opaque.contains(&rg.base) && !holds_closure(prog, ret_t, 0) {
                let rs: Vec<u32> = rg.opaque_lt.iter().filter_map(|l| if l == "'_" { self_r.or(one) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| lts.get(p).copied()) }).collect();
                rg.opaque_lt_r = rs;
                if !rg.opaque_lt_r.is_empty() && rg.ret.as_ref().is_none_or(|t| t.is_empty()) {
                    rg.ret = rg.fresh(prog, ret_t).filter(|t| !t.is_empty());
                }
            }
        }
        self.rg = rg;
        // (the parameters' types are well formed: a struct of the program's that bounds its parameter by a trait
        // (`struct Bar<T: Trait>`) needs the bound of what the type gives it, and the impl that proves it may ask of
        // its regions (`impl<X: 'static> Trait for (X,)` of `Bar<(&str,)>`: E0477, implied-bounds/from-trait-impl.rs);
        // implied bounds come from the type's own declarations, not an impl's)
        if self.rg.on && self.rg.inst_args.is_empty() && !prog.adt_trait_bounds.is_empty() && !prog.tdb.lt_traits.is_empty() {
            let scope: Vec<(String, u32)> = self.rg.lt_names.iter().cloned().zip(self.rg.lts.iter().copied()).collect();
            for &(loc, t) in params {
                if let Some(tr) = self.rg.locals.get(&loc).cloned() {
                    self.rg_adt_bounds(t, &tr, &scope, 0);
                }
            }
        }
    }

    /// rg_begin: the trait bounds of the program's structs in a parameter's type t (tree: its regions), as obligations
    fn rg_adt_bounds(&mut self, t: Ty, tree: &[u32], scope: &[(String, u32)], depth: u32) {
        let prog = self.prog;
        if depth > 8 {
            return;
        }
        match t {
            Ty::Ref(_, i) if !tree.is_empty() => self.rg_adt_bounds(*i, &tree[1..], scope, depth + 1),
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.rg_adt_bounds(*i, tree, scope, depth + 1),
            Ty::Struct(sid) => {
                let sd = &prog.structs[sid as usize];
                let Some(base) = sd.base else { return };
                if prog.closure_of_struct.contains_key(&base) {
                    return;
                }
                let mut at = lts_of(prog, base);
                let mut subs = vec![];
                for &a in &sd.args {
                    let Some(n) = count(prog, a, 0) else { return };
                    subs.push((a, at, n));
                    at += n;
                }
                if at != tree.len() {
                    return;
                }
                if let Some(bs) = prog.adt_trait_bounds.get(&base) {
                    for (k, tr) in bs {
                        let Some(&(a, o, n)) = subs.get(*k) else { continue };
                        if n == 0 || !prog.tdb.lt_traits.contains(tr.as_str()) || prog.has_param(a) || prog.holds_placeholder(a, 0) {
                            continue;
                        }
                        let sub = tree[o..o + n].to_vec();
                        let ok = self.rg.early_err.is_some() || self.rg.check().is_none();
                        self.rg_obligation(a, &sub, tr, None, None, &[], &[], scope, Sp::default(), 0);
                        // (an obligation the regions cannot meet: rustc's E0477 at the signature, apart from what
                        // the body does)
                        if ok && self.rg.early_err.is_none() && self.rg.check().is_some() {
                            self.rg.early_err = Some(format!("the type `{}` does not fulfill the required lifetime (E0477)", prog.tn(a)));
                        }
                    }
                }
                for (a, o, n) in subs {
                    let sub = tree[o..o + n].to_vec();
                    self.rg_adt_bounds(a, &sub, scope, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// The tree of a value (None: not followed)
    pub(crate) fn rt_expr(&mut self, e: &Expr) -> Option<(Ty, RT)> {
        let r = self.rt_expr_inner(e);
        if r.is_none() && debug() {
            self.rg.missed.push(kind(e));
            eprintln!("regionck: {} not followed at line {}", kind(e), self.origin.line_base + super::borrowck::pos(e).line);
            if let Expr::Path(_, p) = strip(e) {
                let n = p.segs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("::");
                let lt = p.segs.last().and_then(|s| self.lookup(&s.name)).map(|(_, t)| self.prog.tn(t));
                eprintln!("regionck: path {n} not followed (local: {lt:?})");
            }
        }
        r
    }

    fn rt_expr_inner(&mut self, e: &Expr) -> Option<(Ty, RT)> {
        if let Some(x) = self.rg.calls.get(&(e as *const Expr as usize)) {
            return Some(x.clone());
        }
        match e {
            Expr::Paren(x) => self.rt_expr(x),
            // (`(&x, 0)`: the elements' trees in order; one of another type (a coercion) flows into fresh regions)
            Expr::Tuple(es) if !es.is_empty() => {
                let prog = self.prog;
                let t = self.peek(e)?;
                let Ty::Struct(sid) = t else { return None };
                if !prog.is_tuple(sid) || prog.structs[sid as usize].args.len() != es.len() {
                    return None;
                }
                let args = prog.structs[sid as usize].args.clone();
                let mut out = vec![];
                for (x, a) in es.iter().zip(args) {
                    let c = count(prog, a, 0)?;
                    if c == 0 {
                        continue;
                    }
                    let (xt, xtr) = self.rt_expr(x)?;
                    if xt == a && xtr.len() == c {
                        out.extend(xtr);
                    } else {
                        let f = self.rg.fresh(prog, a)?;
                        self.rg.flow(prog, xt, a, &xtr, &f, super::borrowck::pos(x));
                        out.extend(f);
                    }
                }
                Some((t, out))
            }
            Expr::Lit(s, _) if s.starts_with('"') || s.starts_with("r\"") || s.starts_with("r#") => Some((Ty::Ref(false, crate::types::intern(Ty::Str)), vec![STATIC])),
            // (`&f(..)` / `&mut 4` / `&{ let y = ..; y }`: a temporary the function owns (a `&` of a literal is
            // promoted to a static, and so may be a block of a constant alone))
            Expr::Ref(m, x)
                if matches!(strip(x), Expr::MethodCall(..))
                    || (matches!(strip(x), Expr::Call(..)) && self.not_const(x))
                    || self.rg.temps.contains_key(&(strip(x) as *const Expr as usize))
                    || (*m && matches!(strip(x), Expr::Lit(..)))
                    || matches!(strip(x), Expr::Block(None, false, b) if b.stmts.len() > 1)
                    || (matches!(strip(x), Expr::Ref(..) | Expr::Struct(..) | Expr::Tuple(..) | Expr::Array(..)) && (self.mentions_local(x) || self.not_const(x))) =>
            {
                let (t, tr) = match strip(x) {
                    x if let Some(&t) = self.rg.temps.get(&(x as *const Expr as usize)) => {
                        if self.bk_ty(t).1 { self.rt_expr(x)? } else { (t, vec![]) }
                    }
                    Expr::Lit(..) => (Ty::U8, vec![]),
                    Expr::Block(_, _, b) => match b.stmts.last() {
                        Some(Stmt::Expr(tail, false)) => self.rt_expr(tail)?,
                        _ => return None,
                    },
                    x @ (Expr::Ref(..) | Expr::Struct(..) | Expr::Tuple(..) | Expr::Array(..)) => self.rt_expr(x)?,
                    x => self.rg.calls.get(&(x as *const Expr as usize)).cloned()?,
                };
                let r = self.rg.var();
                let sp = Some(super::borrowck::pos(e)).filter(|s| s.line != 0).unwrap_or(self.rg.let_sp);
                self.rg.loans.push((r, String::new(), sp));
                let mut out = vec![r];
                out.extend(tr);
                Some((Ty::Ref(*m, crate::types::intern(t)), out))
            }
            // (`&f::<&'a i32>`: a fn item is a constant, its borrow promoted)
            Expr::Ref(false, x) if matches!(strip(x), Expr::Path(..)) && self.fn_item(x).is_some() => {
                let (t, tr) = self.rt_fn_item(x)?;
                let mut out = vec![STATIC];
                out.extend(tr);
                Some((Ty::Ref(false, crate::types::intern(t)), out))
            }
            Expr::Ref(_, x) if self.rg.coerced.iter().any(|c| c.0 == e as *const Expr as usize) => {
                let n = self.rg.coerced.iter().find(|c| c.0 == e as *const Expr as usize).map_or(0, |c| c.1);
                // (the reborrow `&**x` it is lives no longer than the references it goes through, as an explicit one:
                // a `&mut` link's region bounds it, a shared link stops there (deref)); those that reach the place x
                // first (`&s.r` of `s: &'short mut S<'long>` as `&'long i32` needs `'short: 'long`)
                let (mut t, mut tr, mut ds, place) = match self.rt_place(x) {
                    Some((t, tr, ds)) => (t, tr, ds, true),
                    None => {
                        let (t, tr) = self.rt_expr(x)?;
                        (t, tr, vec![], false)
                    }
                };
                let (ds0, owned_place) = (ds.len(), place && ds.is_empty());
                for _ in 0..n {
                    let Ty::Ref(m, i) = t else { return None };
                    if tr.is_empty() {
                        return None;
                    }
                    deref(&mut ds, tr.remove(0), m);
                    t = *i;
                }
                // (a region of its own, as an explicit reborrow's, which the borrow check's loan of it follows: kept
                // to the function's end when it must outlive a lifetime of the signature (`let r: &'a i32 = &x;`))
                // (through `&mut` links only, the reborrow goes through the borrow of the local the coercion takes
                // (`&**(&x)`): it lives no longer than x, E0515 when returned (`&x` of `x: &'a mut i32` as `&'a i32`).
                // A shared link stops that there)
                if let (Ty::Ref(m, _), Some(&last)) = (t, tr.first()) {
                    deref(&mut ds, last, m);
                    let all_mut = ds.len() == ds0 + n + 1 && m;
                    let r = self.rg.var();
                    let sp = super::borrowck::pos(e);
                    for d in ds {
                        self.rg.edge(d, r, sp);
                    }
                    tr[0] = r;
                    if self.rg.closure.is_none() {
                        self.rg.reborrows.push((&**x as *const Expr as usize, r));
                        // (only of a place the function owns: one reached through a reference (`&s.f` of `s: &mut S`,
                        // `&*x`) is a reborrow through it, as the explicit path's)
                        let owned = all_mut && owned_place && !matches!(strip(x), Expr::Call(..) | Expr::MethodCall(..));
                        if owned {
                            if let Some(name) = place_text(x) {
                                self.rg.loans.push((r, name, sp));
                            }
                        }
                    }
                }
                Some((t, tr))
            }
            Expr::Ref(m, x) => {
                let (t, tr, derefs) = self.rt_place(x)?;
                let r = self.rg.var();
                let sp = super::borrowck::pos(e);
                // (of a place the function owns: the borrow ends with the function at the latest)
                if derefs.is_empty() && !matches!(strip(x), Expr::Call(..) | Expr::MethodCall(..)) {
                    if let Some(n) = place_text(x) {
                        self.rg.loans.push((r, n, sp));
                    }
                }
                // (a reborrow through references: it lives no longer than they do)
                if self.rg.closure.is_none() {
                    if derefs.is_empty() {
                        self.rg.owned_borrows.push((&**x as *const Expr as usize, r));
                    } else {
                        self.rg.reborrows.push((&**x as *const Expr as usize, r));
                    }
                }
                for d in derefs {
                    self.rg.edge(d, r, sp);
                }
                let mut out = vec![r];
                out.extend(tr);
                Some((Ty::Ref(*m, crate::types::intern(t)), out))
            }
            Expr::Call(..) | Expr::MethodCall(..) | Expr::Struct(..) | Expr::Tuple(..) | Expr::Array(..) | Expr::Closure(..) => self.rg.calls.get(&(e as *const Expr as usize)).cloned(),
            // (`e as &'static T`: the cast's type, with the regions written in it; e flows into it)
            Expr::Cast(x, ty) => {
                let (it, itr) = self.rt_expr(x)?;
                let to = self.parse_ty(ty).ok()?;
                let prog = self.prog;
                // (`p as _` with p a pointer to a trait object: as typeck, the same type when nothing else is expected;
                // its lifetime inferred)
                let infer = matches!(to, Ty::Param(h) if h == crate::program::HOLE) && matches!(it, Ty::Ptr(_, i) if dyn_tail(prog, *i, 0));
                let to = if infer { it } else { to };
                // (an unsizing cast (`Box::new(v) as Box<dyn Tr + 'static>`): a coercion, the value flows into the
                // type written)
                // (a raw pointer to a value with no trait object in it, cast to one to a trait object (`p as *const (dyn
                // Tr + 'static)`), unsizes too; one between pointers to trait objects is not a coercion)
                let unsize = to != it && has_dyn(prog, to, 0) && (!matches!(to, Ty::Ptr(..)) || !has_dyn(prog, it, 0));
                // (a fn item cast to a fn pointer type with holes, `extend_inner as fn(_) -> _`: the item's pointer, its
                // signature's regions (implied-bounds/implied-bounds-on-nested-references-plus-variance-unnormalized.rs))
                if let (Ty::Fn(tf), Ty::Fn(xf)) = (to, it) {
                    let hole = |a: Ty, b: Ty| a == b || a == Ty::Param(crate::program::HOLE);
                    let fits = tf.params.len() == xf.params.len() && tf.params.iter().zip(&xf.params).all(|(&a, &b)| hole(a, b)) && hole(tf.ret, xf.ret);
                    if to != it && fits && self.fn_item(strip(x)).is_some() {
                        return Some((it, itr));
                    }
                }
                if to != it && !unsize {
                    return None;
                }
                if infer {
                    // (fresh regions; the object's outlived by the source's)
                    let tree = self.rg.fresh(prog, to)?;
                    if let (Some(&a), Some(&b)) = (itr.last(), tree.last()) {
                        self.rg.edge(a, b, super::borrowck::pos(x));
                    }
                    return Some((to, tree));
                }
                let names = self.rg.lt_names.clone();
                let mut s = crate::regions::Slots { lts: names, tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                let mut codes = vec![];
                s.slots(ty, false, &mut codes);
                let infer_object = matches!(to, Ty::Ref(_, Ty::Dyn(name)) if codes.get(1) == Some(&R_DYN_DEFAULT)
                    && (prog.trait_self_outlives.is_empty() || !bound_self_static(prog, &mut self.rg.self_static, crate::types::dyn_autos(name).0)));
                if infer_object {
                    // The cast's object lifetime can be longer than its reference, as constrained by its uses.
                    codes[1] = R_ELIDED;
                }
                let lts = self.rg.lts.clone();
                self.rg.dyn_infer = true;
                let tree = self.rg.instantiate(prog, to, Some(&codes), &lts, &[], &mut |me| me.var());
                self.rg.dyn_infer = false;
                let tree = tree?;
                if infer_object {
                    self.rg.wf(prog, to, &tree, super::borrowck::pos(x));
                }
                if unsize {
                    self.rg.flow(prog, it, to, &itr, &tree, super::borrowck::pos(x));
                    return Some((to, tree));
                }
                // (a cast of a raw pointer may change the regions of what it points to; not a trait object's
                // lifetime: `*mut (dyn Tr + 'a) as *mut (dyn Tr + 'static)` is an error)
                // (`*mut S<dyn Tr + 'a>` too: the object at the end of what it points to)
                match to {
                    Ty::Ptr(_, i) if dyn_tail(prog, *i, 0) => {
                        if let (Some(&a), Some(&b)) = (itr.last(), tree.last()) {
                            self.rg.edge(a, b, super::borrowck::pos(x));
                        }
                    }
                    Ty::Ptr(..) => {}
                    _ => self.rg.relate(prog, to, &itr, &tree, super::borrowck::pos(x)),
                }
                Some((to, tree))
            }
            // (an `if` / `match`'s value: each branch's that does not diverge flows into it)
            Expr::If(_, b, els) => {
                let mut vs: Vec<&Expr> = vec![];
                match b.stmts.last() {
                    Some(Stmt::Expr(t, false)) => vs.push(t),
                    _ => return None,
                }
                vs.push(els.as_deref()?);
                self.rt_branches(&vs)
            }
            Expr::Match(_, arms) => {
                if let Some(&m2) = self.rg.alias.get(&(e as *const Expr as usize)) {
                    return self.rt_expr(m2);
                }
                let vs: Vec<&Expr> = arms.iter().map(|a| &a.body).collect();
                self.rt_branches(&vs)
            }
            // An inline const is checked independently. Reuse the tree
            // of a named constant but never borrow temporaries from the block
            // again in the surrounding function.
            Expr::Const(b) => match b.stmts.last() {
                Some(Stmt::Expr(t, false)) if matches!(strip(t), Expr::Path(..)) => self.rg.calls.get(&(strip(t) as *const Expr as usize)).cloned(),
                _ => None,
            },
            // (`x?` of an Option or a Result: the payload's part of x's)
            Expr::Try(x, ..) => {
                let (Ty::Struct(sid), tree) = self.rt_expr(x)? else { return None };
                if !matches!(self.std_struct_name(sid), "Option" | "Result") {
                    return None;
                }
                let (_, args) = self.rg.split_adt(self.prog, sid, &tree)?;
                Some((*self.prog.structs[sid as usize].args.first()?, args.into_iter().next()??))
            }
            // (a block's value (an `unsafe` one's too): its tail's, kept while the block's locals were in scope)
            Expr::Block(None, _, b) => match b.stmts.last() {
                Some(Stmt::Expr(t, false)) => self.rt_expr(t),
                _ => None,
            },
            Expr::Path(..) | Expr::Field(..) | Expr::Unary(..) => match self.rt_place(e) {
                Some((t, tr, _)) => Some((t, tr)),
                // (a fn item as a value (`foo::<&'a ()>`); a unit variant: `None`)
                None if matches!(e, Expr::Path(..)) && self.fn_item(e).is_some() => self.rt_fn_item(e),
                None => self.rg.calls.get(&(e as *const Expr as usize)).cloned(),
            },
            _ => None,
        }
    }

    /// A promoted value and the references within it are backed by static storage.
    pub(crate) fn rg_promoted_ref(&mut self, e: &Expr, t: Ty) {
        if self.rg_on() && let Some(n) = count(self.prog, t, 0) {
            self.rg.calls.insert(e as *const Expr as usize, (t, vec![STATIC; n]));
        }
    }

    /// Record the storage of a temporary borrowed by reference. A mutable borrow of
    /// temporary storage also needs a region when its stored value holds references.
    pub(crate) fn rg_temp(&mut self, e: &Expr, t: Ty, mutable: bool) {
        if !self.rg_on() {
            return;
        }
        let x = strip(e);
        let k = x as *const Expr as usize;
        // Promotion has already returned from lowering. Any remaining
        // storage here belongs to this frame, even for a constant expression.
        if self.rg.calls.contains_key(&k) || matches!(t, Ty::Array(_, 0))
            || !mutable && !self.not_const(x) && self.prog.size_align(t).0 == 0 && !self.needs_drop(t)
        {
            return;
        }
        self.rg.temps.insert(k, t);
    }

    /// e is not a constant expression a `&` would promote to a static: it reads a local, calls a function (not the
    /// few promoted ones: `ptr::null()`, `mem::size_of()`), or compares, reads or casts to integers raw pointers
    fn not_const(&self, e: &Expr) -> bool {
        let ptr_cast = |x: &Expr| matches!(strip(x), Expr::Cast(_, t) if matches!(**t, crate::parse::Ty::Ptr(..) | crate::parse::Ty::Fn(..)));
        match strip(e) {
            // (a static: a constant expression does not borrow one)
            Expr::Path(None, p) if p.segs.len() == 1 => {
                self.lookup(&p.segs[0].name).is_some() || self.prog.const_index.get(&p.segs[0].name).is_some_and(|&ci| self.prog.consts[ci as usize].stat.is_some())
            }
            Expr::Path(None, _) => self.static_of(e).is_some(),
            Expr::Ref(_, x) => self.not_const(x),
            Expr::Macro(path, ..) => path.segs.last().is_some_and(|segment| segment.name == "format"),
            Expr::MethodCall(..) => true,
            Expr::Call(f, args) => match strip(f) {
                Expr::Path(_, p)
                    if self.prog.variant_by_p(&crate::program::PPath::of(p), self.self_sid).is_some()
                        || (self.prog.struct_by_p(&crate::program::PPath::of(p), self.self_sid).is_some()
                            && self.prog.fn_by_p(&crate::program::PPath::of(p), self.self_sid).is_none()) =>
                {
                    args.iter().any(|a| self.not_const(a))
                }
                Expr::Path(_, p) => p.segs.last().is_none_or(|s| !matches!(s.name.as_str(), "null" | "null_mut" | "size_of" | "align_of" | "max_value" | "min_value" | "new" | "from_secs" | "from_millis" | "from_micros" | "from_nanos")),
                _ => true,
            },
            Expr::Binary(op, a, b, _) => self.not_const(a) || self.not_const(b)
                || (matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") && (ptr_cast(a) || ptr_cast(b)))
                || (super::promotable_int_op(op) && [a, b].iter().any(|x| {
                    self.peek(x).is_some_and(|ty| matches!(self.strip_refs(ty), Ty::Struct(_)))
                })),
            Expr::Unary(op, x, _) => op == "*" || self.not_const(x),
            Expr::Cast(x, to) => self.not_const(x) || (matches!(**to, crate::parse::Ty::Path(..)) && ptr_cast(x)),
            Expr::Field(x, _, _) => self.not_const(x) || self.peek(x).is_some_and(|ty| {
                matches!(self.strip_refs(ty), Ty::Struct(sid)
                    if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name))
            }),
            Expr::Block(None, _, b) if b.stmts.len() == 1 => matches!(&b.stmts[0], Stmt::Expr(t, false) if self.not_const(t)),
            Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().any(|x| self.not_const(x)),
            // (`[x; 2]` of a local x: a temporary, `&[x; 2]` returned is E0515. Not `[x; 0]`, an empty array rustc
            // promotes whatever x is (x is moved and dropped where it is written): `let v: &'static [D; 0] = &[d; 0];`)
            Expr::Repeat(x, len) => {
                let empty = matches!(strip(len), Expr::Lit(l, _) if matches!(super::lit::lit(l), Some(super::lit::Lit::Int(i)) if i.value() == Some(0)));
                !empty && self.not_const(x)
            }
            Expr::Struct(_, fs, _) => fs.iter().any(|f| self.not_const(&f.1)),
            _ => false,
        }
    }

    /// The value of branches (an `if`'s, a `match`'s arms): a fresh tree of the first one's type each flows into;
    /// a branch that diverges (`panic!()`, `return`) has none
    fn rt_branches(&mut self, vs: &[&Expr]) -> Option<(Ty, RT)> {
        let mut got: Vec<(Ty, RT, Sp)> = vec![];
        for v in vs {
            if diverges(v) {
                continue;
            }
            let (t, tr) = self.rt_expr(v)?;
            got.push((t, tr, epos(v)));
        }
        let t = got.first()?.0;
        let prog = self.prog;
        let tree = self.rg.fresh(prog, t)?;
        for (vt, vtr, sp) in got {
            self.rg.flow(prog, vt, t, &vtr, &tree, sp);
        }
        Some((t, tree))
    }

    /// e reads a local (so it is not a constant a `&` would promote to a static)
    fn mentions_local(&self, e: &Expr) -> bool {
        match strip(e) {
            Expr::Path(None, p) => p.segs.len() == 1 && self.lookup(&p.segs[0].name).is_some(),
            Expr::Ref(_, x) | Expr::Unary(_, x, _) | Expr::Field(x, _, _) | Expr::Cast(x, _) => self.mentions_local(x),
            Expr::Binary(_, a, b, _) => self.mentions_local(a) || self.mentions_local(b),
            Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().any(|x| self.mentions_local(x)),
            Expr::Struct(_, fs, _) => fs.iter().any(|f| self.mentions_local(&f.1)),
            _ => false,
        }
    }

    /// A function the gate left out begins its check here, where something must be 'static: what it owns must not
    /// be borrowed for that (what came before has no trees and adds no constraint)
    pub(crate) fn rg_late_on(&mut self) {
        if !self.rg.on && self.rg.eligible {
            self.rg.on = true;
            self.rg.began_late = true;
            // (the parameters' trees: those the signature gives them)
            if let Some((self_elides, other_self)) = self.rg.late.take() {
                // (a parameter's binding is the outermost of its name: a later `let` may shadow it)
                let ps: Vec<(Loc, Ty)> = self
                    .bk
                    .params
                    .iter()
                    .filter_map(|&l| {
                        let n = &self.bk.locals[l as usize].name;
                        self.scopes.iter().find_map(|s| s.iter().find(|b| b.0 == *n)).map(|b| (b.1, b.2))
                    })
                    .collect();
                if debug() {
                    eprintln!("regionck: late begin with {} of {} parameters ({:?})", ps.len(), self.bk.params.len(), self.inst_params_len());
                }
                if ps.len() == self.bk.params.len() && self.inst_params_len() == Some(ps.len()) {
                    self.rg_begin(None, &ps, self_elides, true);
                    if other_self {
                        self.rg.ret = None;
                    }
                }
            }
        }
    }

    /// The number of parameters of the function being checked
    fn inst_params_len(&self) -> Option<usize> {
        self.prog.sigs.get(self.rg.base as usize).map(|s| s.params.len())
    }

    /// A parameter's trait object not behind a reference (`Box<dyn Tr>`): 'static by default, written or not. And
    /// one that is a struct's type argument with no lifetime bound, behind a reference too (`&RefCell<dyn Read>`,
    /// `Rc<RefCell<dyn Obs>>`): the default is the parameter's bound, 'static without one
    pub(crate) fn static_object(prog: &Program, t: Ty) -> bool {
        match t {
            Ty::Dyn(_) => true,
            Ty::Box(i) => Self::static_object(prog, *i),
            Ty::Ref(_, i @ Ty::Struct(_)) => Self::static_object(prog, *i),
            Ty::Struct(sid) => {
                let base = prog.base_of(sid);
                let bounded = |j: usize| {
                    let ar = prog.adt_regions.get(&base);
                    prog.structs[base as usize].generics.get(j).is_some_and(|g| ar.is_some_and(|ar| ar.ty_outlives.iter().any(|x| x.0 == *g)))
                };
                prog.structs[sid as usize].args.iter().enumerate().any(|(j, &a)| match a {
                    Ty::Dyn(_) => !bounded(j),
                    Ty::Struct(_) => Self::static_object(prog, a),
                    _ => false,
                })
            }
            _ => false,
        }
    }

    /// The signature requires a region of it to be 'static
    /// Of a callee: what it requires of its arguments writes 'static (not its result's 'static, which requires
    /// nothing of the caller)
    pub(crate) fn callee_needs_static(r: &RSigSyn) -> bool {
        let n = r.slots.len().saturating_sub(1);
        r.slots[..n].iter().flatten().any(|&c| c == R_STATIC) || r.ty_outlives.iter().any(|x| x.1 == R_STATIC) || r.outlives.iter().any(|x| x.1 == R_STATIC) || r.self_slots.contains(&R_STATIC)
            || r.derived.iter().any(|d| d.2 == R_STATIC && (d.0 == "#wf" || d.0.starts_with("#proj:")))
    }

    /// A parameter borrowed for a lifetime its referent's type names too (`x: &'a mut &'a str`, `&'a mut Vec<&'a T>`):
    /// the borrow of the argument may last as long as the borrowed place's own type does, which only the region
    /// check follows
    /// (or one that declares a lifetime to outlive another (`impl<'a, 'b: 'a>`): what it relates of its arguments'
    /// types may make one's borrow last as long as another's place)
    pub(crate) fn callee_ties_place(r: &RSigSyn) -> bool {
        let n = r.slots.len().saturating_sub(1);
        !r.outlives.is_empty() || r.slots[..n].iter().any(|cs| cs.first().is_some_and(|&c| (c as usize) < r.lts.len() && cs[1..].contains(&c)))
    }

    pub(crate) fn needs_static(r: &RSigSyn) -> bool {
        r.slots.iter().flatten().any(|&c| c == R_STATIC) || r.ty_outlives.iter().any(|x| x.1 == R_STATIC) || r.outlives.iter().any(|x| x.1 == R_STATIC) || r.self_slots.contains(&R_STATIC)
            || r.derived.iter().any(|d| d.2 == R_STATIC && d.0 == "#wf")
    }

    /// The tree of a place, and the regions of the references it goes through
    pub(crate) fn rt_place(&mut self, e: &Expr) -> Option<(Ty, RT, Vec<u32>)> {
        match e {
            Expr::Paren(x) => self.rt_place(x),
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => {
                let (loc, t) = self.lookup(&p.segs[0].name)?;
                // (a closure's capture: reached through its environment, not owned)
                if self.rg.cap_locs.contains(&loc) {
                    return Some((t, self.rg.locals.get(&loc)?.clone(), vec![self.rg.env_r]));
                }
                let tr = match self.rg.locals.get(&loc) {
                    Some(tr) => tr.clone(),
                    // (a local whose type has no region (bound before the check began): its tree is empty)
                    None if count(self.prog, t, 0) == Some(0) => vec![],
                    None => {
                        if debug() {
                            eprintln!("regionck: local {} ({:?}) has no tree", p.segs[0].name, loc);
                        }
                        if self.rg.began_late {
                            self.rg.rerun = true;
                        }
                        return None;
                    }
                };
                Some((t, tr, vec![]))
            }
            Expr::Unary(op, x, _) if op == "*" => {
                let (t, tr, mut ds) = self.rt_place(x)?;
                match t {
                    Ty::Ref(m, i) => {
                        deref(&mut ds, *tr.first()?, m);
                        Some((*i, tr[1..].to_vec(), ds))
                    }
                    Ty::Box(i) => Some((*i, tr, ds)),
                    // (`*s` of a String or a Vec: what it owns, as a Box's)
                    Ty::Struct(sid) => {
                        let prog = self.prog;
                        let sd = &prog.structs[sid as usize];
                        match prog.structs[prog.base_of(sid) as usize].name.as_str() {
                            "String" if sd.args.is_empty() => Some((Ty::Str, tr, ds)),
                            "Vec" if sd.args.len() == 1 && lts_of(prog, prog.base_of(sid)) == 0 => Some((Ty::Slice(crate::types::intern(sd.args[0])), tr, ds)),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            Expr::Field(x, f, span) => {
                let (mut t, mut tr, mut ds) = self.rt_place(x)?;
                // (auto-deref)
                loop {
                    match t {
                        Ty::Ref(m, i) => {
                            deref(&mut ds, *tr.first()?, m);
                            tr = tr[1..].to_vec();
                            t = *i;
                        }
                        Ty::Box(i) => t = *i,
                        _ => break,
                    }
                }
                let Ty::Struct(sid) = t else { return None };
                let sd = &self.prog.structs[sid as usize];
                if sd.is_enum || span.start != span.at && self.inaccessible_field_at(sid, f, span.at).is_some() {
                    return None;
                }
                let i = sd.fields.iter().position(|x| x.0 == *f)?;
                let ft = sd.fields[i].1;
                let prog = self.prog;
                let fr = self.rg.field(prog, sid, i, &tr)?;
                Some((ft, fr, ds))
            }
            // (an element of an array, a slice or a Vec (`&mut v[..]`): its tree is the element type's)
            Expr::Index(x, ix, _) => {
                let (mut t, mut tr, mut ds) = self.rt_place(x)?;
                loop {
                    match t {
                        Ty::Ref(m, i) => {
                            deref(&mut ds, *tr.first()?, m);
                            tr = tr[1..].to_vec();
                            t = *i;
                        }
                        Ty::Box(i) => t = *i,
                        _ => break,
                    }
                }
                let et = match t {
                    Ty::Array(e, _) | Ty::Slice(e) => *e,
                    Ty::Struct(sid) => {
                        let sd = &self.prog.structs[sid as usize];
                        if self.prog.structs[self.prog.base_of(sid) as usize].name != "Vec" || sd.args.len() != 1 || lts_of(self.prog, self.prog.base_of(sid)) != 0 {
                            return None;
                        }
                        sd.args[0]
                    }
                    _ => return None,
                };
                let t = if matches!(strip(ix), Expr::Range(..)) { Ty::Slice(crate::types::intern(et)) } else { et };
                Some((t, tr, ds))
            }
            Expr::Call(..) | Expr::MethodCall(..) => {
                let (t, tr) = self.rg.calls.get(&(e as *const Expr as usize)).cloned()?;
                Some((t, tr, vec![]))
            }
            _ => None,
        }
    }

    /// `let name[: ann] = init;` (after name is bound)
    pub(crate) fn rg_let(&mut self, name: &str, ann: Option<&PTy>, init: &Expr, init_tree: Option<(Ty, RT)>) {
        let qualified = matches!(strip(init), Expr::Path(Some(q), p) if p.segs.len() == 2
            && (crate::regions::names_lt(q) || p.segs[0].args.iter().any(|a| matches!(a, GArg::Ty(t) if crate::regions::names_lt(t)))));
        if qualified { self.rg_late_on(); }
        if !self.rg_on() {
            return;
        }
        let Some((loc, t)) = self.lookup(name) else { return };
        if ann.is_some() {
            self.rg_constrain_dyn_local(init, t, epos(init));
        }
        let prog = self.prog;
        let item = if qualified { self.rt_fn_item_as(init, t) } else { None };
        let fn_item_init = item.is_some() || self.fn_item(super::strip_paren(init)).is_some();
        let init_tree = item.or(init_tree);
        let mut ann_codes: Option<Vec<u8>> = None;
        // (an annotation names the function's lifetimes; its elided ones are fresh)
        let tree = match ann {
            Some(a) => {
                let codes = self.rg_ann_codes(a);
                ann_codes = Some(codes.clone());
                let lts = self.rg.lts.clone();
                self.rg.dyn_infer = true;
                let tr = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var());
                self.rg.dyn_infer = false;
                // (an annotation with holes whose regions are the inferred type's (`let f: fn(_) -> _ = foo;`): fresh
                // ones, which the initializer flows into. A fn pointer type's parts that are no hole keep the regions
                // they write: `fn(_, &'a T) -> &'static T`)
                let sp = crate::wf::pos_of(a).filter(|s| s.line != 0).unwrap_or(self.rg.let_sp);
                self.rg_proj_wf(a, sp);
                tr.or_else(|| self.rg_proj_ann(a, t)).or_else(|| self.rg_hr_proj_ann(a, t)).or_else(|| if crate::ast_summary::has_infer(a) { self.rg_alias_ann(a, t).or_else(|| self.rg_fn_ann_holes(a, t)).or_else(|| self.rg.fresh(prog, t)) } else { None })
            }
            // (a fn item with no type written (`let g = id;`): the local is of the item's type, whose own regions a
            // call through it takes afresh, its type arguments' are fixed (`let f = id::<&'static u32>;`))
            None if fn_item_init => match &init_tree {
                Some((it, itr)) if *it == t => Some(itr.clone()),
                _ => self.rg.fresh(prog, t),
            },
            // (a value whose fn pointer types bind regions: the local's type binds them alike, with regions of its own
            // in the same places, as an annotation of that type would (`let x = p;` of `p: Foo<for<'a> fn(&'a (), &'a
            // ())>` is no `Foo<for<'a, 'b> fn(&'a (), &'b ())>` after, higher-ranked/higher-ranked-lifetime-equality.rs))
            None => match &init_tree {
                Some((it, itr)) if *it == t && !self.rg.late_bound.is_empty() && itr.iter().any(|v| self.rg.late_bound.contains(v)) => {
                    let mut map: Vec<(u32, u32)> = vec![];
                    let mut out = Vec::with_capacity(itr.len());
                    for &v in itr {
                        if !self.rg.late_bound.contains(&v) {
                            out.push(self.rg.var());
                            continue;
                        }
                        let n = match map.iter().find(|m| m.0 == v) {
                            Some(m) => m.1,
                            None => {
                                let n = self.rg.var();
                                self.rg.late_bound.push(n);
                                map.push((v, n));
                                n
                            }
                        };
                        out.push(n);
                    }
                    Some(out)
                }
                _ => self.rg.fresh(prog, t),
            },
        };
        let Some(tree) = tree else { return };
        if let Some(a) = ann {
            self.rg_closure_fnptr(a, init);
            self.rg_closure_passes(init, t, &tree);
        }
        // (a generic fn item whose type arguments the annotation gives (`let f: fn(_, &'a T) -> &'static T = foo;`):
        // its instance's tree, the type arguments' regions fresh)
        let init_tree = match init_tree {
            None if fn_item_init && ann.is_some() => self.rt_fn_item_as(init, t),
            x => x,
        };
        // (the annotation's type is well formed)
        if ann.is_some() {
            let sp = Some(super::borrowck::pos(init)).filter(|s| s.line != 0).unwrap_or(self.rg.let_sp);
            self.rg.wf(prog, t, &tree, sp);
        }
        // (the initializer's tree was taken before the binding: `let y = y;` reads the y it shadows)
        if let Some((it, itr)) = init_tree {
            self.rg.flow(prog, it, t, &itr, &tree, super::borrowck::pos(init));
            // (a fn item coerced to the annotation's fn pointer type: its signature's types are well formed, which
            // relates its regions (`foo` of `fn foo<'a, 'b, T>(_: &'a &'b (), v: &'b T) -> &'a T` needs 'b: 'a), as
            // rustc requires where an item is made a fn pointer). Not where the type binds a region (`fn(_, &'a T,
            // &())`): rustc does not check it there (#25860, implied-bounds-on-nested-references-plus-variance-2.rs)
            let binds = ann_codes.as_ref().is_some_and(|c| c.iter().any(|&x| is_bound_code(x)));
            if let (true, Some(_), Ty::Fn(ft), false) = (fn_item_init, ann, it, binds) {
                let sp = Some(super::borrowck::pos(init)).filter(|s| s.line != 0).unwrap_or(self.rg.let_sp);
                let mut k = 0;
                for &p in ft.params.iter().chain(std::iter::once(&ft.ret)) {
                    let Some(n) = count(prog, p, 0) else { break };
                    let Some(seg) = itr.get(k..k + n) else { break };
                    let seg = seg.to_vec();
                    self.rg.wf(prog, p, &seg, sp);
                    k += n;
                }
            }
            // (a fn item where the annotation's fn pointer type binds its regions (`let g: for<'cx> fn(&'cx S) ->
            // &'static S = baz;`): it must do for every region the type binds, a placeholder (as for an argument,
            // rg_call). The local keeps its own tree: each call through it takes them afresh)
            let bound = matches!(t, Ty::Fn(ft) if !ft.params.iter().chain(std::iter::once(&ft.ret)).any(|&x| has_fn_ty(x, 0)));
            if let (true, true, Some(codes)) = (fn_item_init, bound, ann_codes.filter(|c| c.iter().any(|&x| is_bound_code(x)))) {
                let u = self.rg.var();
                self.rg.univ.push((u, "'_".to_string()));
                self.rg.bound_univ = Some(u);
                self.rg.bound_univs.push(u);
                let lts = self.rg.lts.clone();
                let ph = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var());
                self.rg.bound_univ = None;
                // (a tree of the item's own, not the one that flowed into the local's: the two do not share regions)
                if let (Some(ph), Some((it2, itr2))) = (ph, self.rt_expr(init)) {
                    self.rg.flow(prog, it2, t, &itr2, &ph, super::borrowck::pos(init));
                }
            }
        }
        self.rg.locals.insert(loc, tree);
    }

    /// E0261 in a body: the lifetimes a `let` annotation names (outside fn pointer, `impl` and `dyn` types, which may
    /// bind their own) are the function's (its impl's included). Not in a closure's body, whose function's are in
    /// scope too
    pub(crate) fn body_lifetimes(&self, t: &PTy, sp: Sp) -> super::R<()> {
        if !self.user_code || self.inline_depth > 0 || !crate::regions::names_lt(t) || self.prog.closures.contains_key(&self.rg.base) {
            return Ok(());
        }
        let mut used = vec![];
        crate::ast_summary::named_lifetimes(t, &mut used);
        let declared = self.prog.sigs.get(self.rg.base as usize).and_then(|s| s.regions.as_deref()).map(|r| r.lts.as_slice()).unwrap_or(&[]);
        match used.iter().find(|l| !matches!(l.as_str(), "'static" | "'_") && !l.starts_with("'r#") && !declared.iter().any(|d| d == *l)) {
            Some(l) => Err(self.at(sp, format!("use of undeclared lifetime name `{l}` (E0261)"))),
            None => Ok(()),
        }
    }

    /// The same of a method call's lifetime arguments (`0.clone::<'a>()`: method-call-lifetime-args-unresolved)
    #[cold]
    pub(crate) fn turbofish_lifetimes(&self, args: &[GArg], sp: Sp) -> super::R<()> {
        if !self.user_code || self.inline_depth > 0 || self.prog.closures.contains_key(&self.rg.base) {
            return Ok(());
        }
        let declared = self.prog.sigs.get(self.rg.base as usize).and_then(|s| s.regions.as_deref()).map(|r| r.lts.as_slice()).unwrap_or(&[]);
        let undeclared = args.iter().find_map(|a| match a {
            GArg::Lifetime(l) if !matches!(l.as_str(), "'static" | "'_") && !l.starts_with("'r#") && !declared.iter().any(|d| d == l) => Some(l),
            _ => None,
        });
        match undeclared {
            Some(l) => Err(self.at(sp, format!("use of undeclared lifetime name `{l}` (E0261)"))),
            None => Ok(()),
        }
    }

    /// A call through `dyn Fn(..)` whose bound writes lifetimes (s: the bound's text): the arguments flow into its
    /// parameters' types, with the regions written there (those it elides are its own)
    pub(crate) fn rg_dyn_fn_args(&mut self, s: &str, args: &[&Expr]) {
        // (the object's trait: `+ Send` after it would read as an addition to the cast below)
        let s = crate::types::dyn_autos(s).0;
        if !self.rg_on() || !s.contains('\'') {
            return;
        }
        let Ok(Expr::Cast(_, pt)) = crate::parse::parse_expr(&format!("0 as &dyn {s}")) else { return };
        let PTy::Ref(_, _, inner) = &*pt else { return };
        let PTy::Dyn(bs) = &**inner else { return };
        let Some(ps) = bs.iter().find_map(|b| match b {
            crate::parse::Bound::Trait(_, p) => p.segs.last().and_then(|sg| sg.fn_args.as_ref()).map(|f| f.0.clone()),
            _ => None,
        }) else {
            return;
        };
        let prog = self.prog;
        for (a, p) in args.iter().zip(&ps) {
            if !crate::regions::names_lt(p) {
                continue;
            }
            let Ok(t) = self.parse_ty(p) else { continue };
            let mut sl = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 1, derived: None, bound: vec![] };
            let mut codes = vec![];
            sl.slots(p, false, &mut codes);
            let lts = self.rg.lts.clone();
            let Some(tree) = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var()) else { continue };
            let Some((at, atr)) = self.rt_expr(a) else { continue };
            let sp = super::borrowck::pos(a);
            self.rg.flow(prog, at, t, &atr, &tree, sp);
        }
    }

    /// A fn item as a value (`f::<&'a i32>`): a fn pointer whose regions are its signature's, with the lifetimes
    /// the type arguments written name; its own lifetimes fresh
    /// The tree of a generic fn item's instance whose type is want (a fn pointer type it is coerced to): its type
    /// arguments solved from want, their regions fresh
    fn rt_fn_item_as(&mut self, e: &Expr, want: Ty) -> Option<(Ty, RT)> {
        let Ty::Fn(ft) = want else { return None };
        let (id, written) = match strip(e) {
            Expr::Path(Some(owner), p) if p.segs.len() == 2 => {
                let (id, _) = self.callee(strip(e))?;
                let args = p.segs[0].args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None });
                (id, std::iter::once(&**owner).chain(args).collect::<Vec<_>>())
            }
            other => (self.fn_item(other)?, vec![]),
        };
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        if sig.generics.is_empty() || sig.trait_of.is_none() != written.is_empty() || sig.params.len() != ft.params.len() {
            return None;
        }
        let mut sol = vec![None; sig.generics.len()];
        for (&p, &q) in sig.params.iter().zip(&ft.params).chain(std::iter::once((&sig.ret, &ft.ret))) {
            if !prog.match_ty(p, q, &mut sol) {
                return None;
            }
        }
        let sol: Vec<Ty> = sol.into_iter().collect::<Option<Vec<Ty>>>()?;
        let mut targs: Vec<Option<RT>> = sol.iter().map(|&t| self.rg.fresh(prog, t)).collect();
        for (i, pt) in written.into_iter().take(sol.len()).enumerate() {
            if !crate::regions::names_lt(pt) { continue; }
            let mut slots = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
            let mut codes = vec![];
            slots.slots(pt, false, &mut codes);
            let lts = self.rg.lts.clone();
            targs[i] = self.rg.instantiate(prog, sol[i], Some(&codes), &lts, &[], &mut |me| me.var());
        }
        self.rt_fn_sig(id, &sol, &targs, super::borrowck::pos(e))
    }

    /// The tree of a projection written as a type (`<&'static () as Foo>::Out`) whose associated type's value names
    /// lifetimes (Program::assoc_regions): the value's codes, with the impl's lifetimes those its self type writes there
    /// (fresh where it elides them). Only where one impl's associated type of the name fits the self type
    pub(crate) fn rg_proj_ann(&mut self, ann: &PTy, t: Ty) -> Option<RT> {
        let (ai, lts, targs) = self.proj_impl(ann)?;
        let prog = self.prog;
        let codes = prog.assoc_regions.get(&ai)?.0.clone();
        let value = prog.assocs[ai as usize].value;
        let tr = self.rg.instantiate(prog, value, Some(&codes), &lts, &targs, &mut |me| me.var())?;
        (count(prog, t, 0) == Some(tr.len())).then_some(tr)
    }

    /// The tree of a projection of a placeholder's bound that binds the trait's lifetime, as a `let` or a parameter
    /// writes it (`<T as Trait<'a>>::Type` with `T: for<'z> Trait<'z>`, `<I as Foo<&'a isize>>::A` with `I: for<'x>
    /// Foo<&'x isize>`): its one region is the one region the path gives the trait, in which it is invariant
    /// (variance), so that `<T as Trait<'a>>::Type` is no `<T as Trait<'b>>::Type` unless 'a and 'b are one
    /// (associated-types/associated-types-subtyping-1.rs, -project-from-hrtb-in-fn-body.rs). Written as the shorthand
    /// (`I::A`), a fresh one. Only a trait path whose arguments name one lifetime of the function's, or 'static
    /// A projection of a bound under a binder written as a type argument (`bar::<<T as MyTrait<'a>>::Output>()` with
    /// `for<'x> T: MyTrait<'x>`), its placeholder with no region of the function's (rg.ph): its tree is a region that
    /// T's and the trait's lifetimes outlive, so what the callee asks of it (`T: 'a` of `fn bar<'a, T: 'a>`) is asked of
    /// them, as rustc's outlives components are. Or, where a where clause of the function bounds that very projection
    /// (`<T as MyTrait<'a>>::Output: 'b`, by the trait's lifetime arguments: ty_outlives' `T::Output@'a`), that
    /// clause's lifetime (nll/ty-outlives/projection-where-clause-env-wrong-lifetime.rs). None for any other type
    pub(crate) fn rg_hr_proj_ann(&mut self, ann: &PTy, t: Ty) -> Option<RT> {
        let (PTy::Path(q, path), Ty::Struct(asid)) = (ann, t) else { return None };
        let prog = self.prog;
        prog.assoc_placeholder_of(asid)?;
        if self.rg.ph.iter().any(|x| x.0 == asid) || count(prog, t, 0) != Some(1) {
            return None;
        }
        if q.is_none() {
            return (path.segs.len() == 2 && path.segs.iter().all(|s| s.args.is_empty())).then(|| vec![self.rg.var()]);
        }
        let tseg = path.segs.len().checked_sub(2).and_then(|k| path.segs.get(k))?;
        // (the lifetimes the trait's arguments name: one, and nothing elided)
        fn lts<'t>(t: &'t PTy, out: &mut Vec<&'t str>, depth: u32) -> Option<()> {
            if depth > 8 {
                return None;
            }
            match t {
                PTy::Ref(Some(l), _, i) => {
                    out.push(l);
                    lts(i, out, depth + 1)
                }
                PTy::Ref(None, ..) | PTy::Fn(..) | PTy::Dyn(_) | PTy::Impl(_) | PTy::Macro(_) | PTy::Path(Some(_), _) => None,
                PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => lts(i, out, depth + 1),
                PTy::Tuple(ts) => ts.iter().try_for_each(|x| lts(x, out, depth + 1)),
                PTy::Path(None, p) => p.segs.iter().flat_map(|s| &s.args).try_for_each(|a| match a {
                    GArg::Lifetime(l) => {
                        out.push(l);
                        Some(())
                    }
                    GArg::Ty(x) => lts(x, out, depth + 1),
                    _ => None,
                }),
                PTy::Never | PTy::Infer => Some(()),
            }
        }
        let mut named = vec![];
        for a in &tseg.args {
            match a {
                GArg::Lifetime(l) => named.push(l.as_str()),
                GArg::Ty(x) => lts(x, &mut named, 0)?,
                _ => return None,
            }
        }
        let [l] = named.as_slice() else { return None };
        let r = if *l == "'static" { STATIC } else { self.rg.lt_names.iter().position(|x| x == l).and_then(|p| self.rg.lts.get(p).copied())? };
        Some(vec![r])
    }

    /// The impl a projection written in the function selects (`<&'a () as Visitor<'d>>::Value`), where one impl's
    /// associated type of the name fits and the summaries keep its regions: its index in assocs, its lifetimes, and
    /// its type parameters' trees. Its lifetimes and type arguments are the parts of the self type as written where
    /// the impl's self type has them (`<W<'static, &'static u32> as Foo>::Out` with `impl<'a, T> Foo for W<'a, T>`
    /// gives 'a 'static and T `&'static u32`; a blanket impl's `T` is all of it: `<&'a u8 as Tr>::Ty` with
    /// `impl<T> Tr for T`), and the lifetimes the trait path writes where the impl's trait path has them (`'d` of
    /// `Visitor<'d>`). What is not found is fresh
    fn proj_impl(&mut self, ann: &PTy) -> Option<(u32, Vec<u32>, Vec<Option<RT>>)> {
        let PTy::Path(Some(q), path) = ann else { return None };
        let prog = self.prog;
        if prog.assoc_regions.is_empty() {
            return None;
        }
        let name = path.segs.last()?.name.as_str();
        let qt = self.parse_ty(q).ok()?;
        let mut found = None;
        for (i, a) in prog.assocs.iter().enumerate() {
            if a.name != name || a.ngat != 0 {
                continue;
            }
            let mut sol = vec![None; a.ngen];
            if prog.match_ty(a.self_ty, qt, &mut sol) && !matches!((a.self_ty, qt), (Ty::Ref(m1, _), Ty::Ref(m2, _)) if m1 != m2) {
                if found.is_some() {
                    return None;
                }
                found = Some((i as u32, sol));
            }
        }
        let (ai, sol) = found?;
        let (codes, self_slots, outlives, trait_lts) = prog.assoc_regions.get(&ai)?.clone();
        let a = &prog.assocs[ai as usize];
        let mut sl = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
        let mut written = vec![];
        sl.slots(q, false, &mut written);
        let fl = self.rg.lts.clone();
        let qtree = self.rg.instantiate(prog, qt, Some(&written), &fl, &[], &mut |me| me.var());
        let n = codes
            .iter()
            .chain(&self_slots)
            .chain(&trait_lts)
            .chain(outlives.iter().flat_map(|(x, y)| [x, y]))
            .filter(|&&c| c < R_STATIC)
            .map(|&c| c as usize + 1)
            .max()
            .unwrap_or(0);
        let mut found_l: Vec<Option<u32>> = vec![None; n];
        let mut found_t: Vec<Option<RT>> = vec![None; sol.len()];
        if let Some(qtree) = qtree.filter(|q| count(prog, qt, 0) == Some(q.len())) {
            // (the marks of a path's elided lifetimes left out where the codes then match the impl's self type's
            // regions)
            // (and the marks a fn pointer type's codes begin with, R_FN, which stand for no region)
            let want = count(prog, a.self_ty, 0);
            let ss: Vec<u8> = self_slots.iter().copied().filter(|&c| c != R_FN).collect();
            let ss: Vec<u8> = if want == Some(ss.len()) { ss } else { ss.into_iter().filter(|&c| c != R_ELIDED_ADT).collect() };
            if want == Some(ss.len()) {
                let (mut at, mut si) = (0, 0);
                if proj_split(prog, a.self_ty, qt, &qtree, &mut at, &ss, &mut si, &mut found_l, &mut found_t, 0).is_none() {
                    found_l = vec![None; n];
                    found_t = vec![None; sol.len()];
                }
            }
        }
        // (the trait path's lifetime arguments: `<&'a () as Visitor<'d>>`'s 'd where the impl's trait path writes its
        // 'd)
        if let Some(tseg) = path.segs.len().checked_sub(2).and_then(|k| path.segs.get(k)) {
            let wl: Vec<&str> = tseg.args.iter().filter_map(|g| if let GArg::Lifetime(l) = g { Some(l.as_str()) } else { None }).collect();
            if wl.len() == trait_lts.len() {
                for (&c, l) in trait_lts.iter().zip(wl) {
                    let r = if l == "'static" { Some(STATIC) } else { self.rg.lt_names.iter().position(|x| x == l).and_then(|p| self.rg.lts.get(p).copied()) };
                    if let (Some(slot), Some(r)) = (found_l.get_mut(c as usize).filter(|x| x.is_none()), r) {
                        *slot = Some(r);
                    }
                }
            }
        }
        let mut targs: Vec<Option<RT>> = vec![];
        for (k, s0) in sol.iter().enumerate() {
            let Some(st) = *s0 else { return None };
            let tr = match found_t[k].take() {
                Some(tr) => Some(tr),
                None => self.rg.fresh(prog, st),
            };
            targs.push(tr);
        }
        let lts: Vec<u32> = found_l.into_iter().map(|v| v.unwrap_or_else(|| self.rg.var())).collect();
        Some((ai, lts, targs))
    }

    /// A projection written in the function (a `let`'s type, a parameter's, the result's) requires what the header of
    /// the impl it selects declares of its lifetimes: `<&'a () as Visitor<'d>>::Value` with `impl<'a, 'd: 'a> Visitor<'d>
    /// for &'a ()` requires `'d: 'a` (nll/normalization-bounds-error.rs)
    pub(crate) fn rg_proj_wf(&mut self, ann: &PTy, sp: Sp) {
        if self.prog.assoc_regions.is_empty() {
            return;
        }
        // (a projection within the type too: `Option<<&'a () as Visitor<'d>>::Value>`, `&'x <S as Tr<'y>>::Out`)
        match ann {
            PTy::Path(Some(q), p) => {
                self.rg_proj_wf(q, sp);
                for a in p.segs.iter().flat_map(|s| &s.args) {
                    if let GArg::Ty(t) = a {
                        self.rg_proj_wf(t, sp);
                    }
                }
            }
            PTy::Path(None, p) => {
                for a in p.segs.iter().flat_map(|s| &s.args) {
                    if let GArg::Ty(t) = a {
                        self.rg_proj_wf(t, sp);
                    }
                }
                return;
            }
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => return self.rg_proj_wf(i, sp),
            PTy::Tuple(ts) => {
                for t in ts {
                    self.rg_proj_wf(t, sp);
                }
                return;
            }
            _ => return,
        }
        let Some((ai, lts, _)) = self.proj_impl(ann) else { return };
        let Some(outlives) = self.prog.assoc_regions.get(&ai).map(|r| r.2.clone()) else { return };
        let r = |c: u8| if c == R_STATIC { Some(STATIC) } else { lts.get(c as usize).copied() };
        for (a, b) in outlives {
            if let (Some(x), Some(y)) = (r(a), r(b)) {
                self.rg.edge(x, y, sp);
            }
        }
    }

    /// The tree of an annotation that is a generic type alias with holes among its arguments (`DoubleCell<_>` with
    /// `type DoubleCell<A> = Cell<(A, A)>`): a parameter's occurrences in the alias share one tree, its argument's (a
    /// hole's fresh). The alias's own regions are fresh: the summaries keep no lifetimes of its definition
    fn rg_alias_ann(&mut self, a: &PTy, t: Ty) -> Option<RT> {
        let PTy::Path(None, p) = a else { return None };
        let [seg] = p.segs.as_slice() else { return None };
        let prog = self.prog;
        let (gens, syn) = prog.aliases.get(&seg.name)?;
        if gens.is_empty() || gens.iter().any(|g| g.starts_with('\'')) || seg.args.len() != gens.len() {
            return None;
        }
        let args: Vec<&PTy> = seg.args.iter().filter_map(|x| if let GArg::Ty(t) = x { Some(t) } else { None }).collect();
        if args.len() != gens.len() {
            return None;
        }
        let gn: Vec<&str> = gens.iter().map(|s| s.as_str()).collect();
        let body = prog.resolve_g(syn, &gn).ok()?;
        let mut sol = vec![None; gens.len()];
        if !prog.match_ty(body, t, &mut sol) {
            return None;
        }
        let names = self.rg.lt_names.clone();
        let lts = self.rg.lts.clone();
        let mut targs = vec![];
        for (k, pa) in args.iter().enumerate() {
            let st = sol[k]?;
            let tr = if crate::ast_summary::has_infer(pa) {
                self.rg.fresh(prog, st)
            } else {
                let mut sl = crate::regions::Slots { lts: names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                let mut codes = vec![];
                sl.slots(pa, false, &mut codes);
                self.rg.instantiate(prog, st, Some(&codes), &lts, &[], &mut |me| me.var())
            };
            targs.push(Some(tr?));
        }
        let tr = self.rg.instantiate(prog, body, None, &lts, &targs, &mut |me| me.var())?;
        (count(prog, t, 0) == Some(tr.len())).then_some(tr)
    }

    /// The tree of a fn pointer annotation with holes (`fn(_, &'a T) -> &'static T`), part by part: a hole's regions
    /// fresh, the other parts' as written. None where a hole is not a whole part
    fn rg_fn_ann_holes(&mut self, a: &PTy, t: Ty) -> Option<RT> {
        let (PTy::Fn(ps, r, _), Ty::Fn(ft)) = (a, t) else { return None };
        if ps.len() != ft.params.len() {
            return None;
        }
        let prog = self.prog;
        // (a result that elides a region (`fn(&u32, _) -> &u32`): it is its parameter's, which one binder links; not
        // taken part by part (the whole is fresh, as before))
        let mut rs = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 1, derived: None, bound: vec![] };
        let mut rc = vec![];
        rs.slots(r, false, &mut rc);
        if rc.iter().any(|&x| is_bound_code(x)) {
            return None;
        }
        let lts = self.rg.lts.clone();
        let mut out = vec![];
        for (p, &pt) in ps.iter().chain(std::iter::once(&**r)).zip(ft.params.iter().chain(std::iter::once(&ft.ret))) {
            if matches!(p, PTy::Infer) {
                out.extend(self.rg.fresh(prog, pt)?);
                continue;
            }
            let mut s = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 1, derived: None, bound: vec![] };
            let mut codes = vec![];
            s.slots(p, false, &mut codes);
            out.extend(self.rg.instantiate(prog, pt, Some(&codes), &lts, &[], &mut |me| me.var())?);
        }
        Some(out)
    }

    pub(crate) fn rt_fn_item(&mut self, e: &Expr) -> Option<(Ty, RT)> {
        let Expr::Path(None, p) = strip(e) else { return None };
        let id = self.fn_item(e)?;
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let tf: Vec<&PTy> = p.segs.last()?.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect();
        // (the instance: its type arguments as written, all of them)
        if tf.len() != sig.generics.len() || sig.trait_of.is_some() {
            return if sig.generics.is_empty() { self.rt_fn_sig(id, &[], &[], super::borrowck::pos(e)) } else { None };
        }
        let mut sol = vec![];
        let mut targs = vec![];
        for pt in &tf {
            let t = self.parse_ty(pt).ok()?;
            let mut sl = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
            let mut codes = vec![];
            sl.slots(pt, false, &mut codes);
            let lts = self.rg.lts.clone();
            targs.push(self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var()));
            sol.push(t);
        }
        self.rt_fn_sig(id, &sol, &targs, super::borrowck::pos(e))
    }

    /// Whether arg is of a type parameter that has bounds, none of them of a callable (`P: Parser<I, O>` of a program's
    /// `impl<F: FnMut(&mut I) -> O> Parser<I, O> for F`): the bound proves what is asked of it, and the caller of this fn
    /// proved the bound of its function
    #[cold]
    fn rg_bound_proves_callable(&self, arg: &Expr) -> bool {
        self.gen_ty(arg, 0).is_some_and(|ty| matches!(self.strip_refs(ty), Ty::Param(i)
            if self.prog.sigs.get(self.root as usize).and_then(|sig| sig.generics.get(i as usize))
                .is_some_and(|g| !g.1.is_empty() && g.1.iter().all(|b| crate::ast_summary::parse_fn_bound(b).is_none()))))
    }

    /// A function pointer or a reference to one used for `F: Fn(&T)` must accept a borrow of any duration.
    pub(crate) fn rg_callable_accepts_any_borrow(&mut self, arg: &Expr, t: Ty, bound: &str, generics: &[(String, Vec<String>)]) -> bool {
        let Some(slots) = elided_callable_inputs(self.prog, t, bound, generics) else { return true };
        let Some((actual, tree)) = self.rt_expr(arg) else { return true };
        if actual != t {
            return true;
        }
        if slots.iter().any(|&i| tree.get(i).is_some_and(|v| {
            if self.rg.late_bound.contains(v) {
                tree[..i].contains(v) || tree[i + 1..].contains(v)
            } else {
                *v == STATIC || self.rg.univ.iter().any(|(u, _)| u == v) || self.rg.call_lts.contains(v)
            }
        })) {
            return self.rg_bound_proves_callable(arg);
        }
        // A function item's own lifetime is early-bound when used in an outlives bound.
        let mut item = strip(arg);
        while let Expr::Ref(_, referent) = item {
            item = strip(referent);
        }
        !self.fn_item(item).is_some_and(|id| {
            let sig = &self.prog.sigs[id as usize];
            let Some(r) = sig.regions.as_deref() else { return false };
            r.slots.iter().take(sig.params.len()).filter_map(|slots| slots.first().copied()).any(|c| {
                c < R_STATIC && (c < r.outer || r.bounds_lifetime(c))
            })
        })
    }

    fn rt_fn_sig(&mut self, id: u32, sol: &[Ty], targs: &[Option<RT>], sp: Sp) -> Option<(Ty, RT)> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let rs = sig.regions.clone();
        let codes = |i: usize| rs.as_deref().map(|r| r.slots.get(i).map(|c| c.as_slice()).unwrap_or(&[]));
        // (its own lifetimes and those elided in it are its type's: a call through a local of it takes them afresh)
        let lts: Vec<u32> = rs.as_deref().map(|r| r.lts.iter().map(|_| self.rg.var()).collect()).unwrap_or_default();
        // (but not one its bounds name (`'a: 'b`, also as a projection's implied bound): early-bound, the item's
        // instance's, which proves the bound where it is taken, as a call does)
        let early = |c: usize| rs.as_deref().is_some_and(|r| c < r.outer as usize || r.bounds_lifetime(c as u8) || r.derived.iter().any(|d| d.0 == "#wf" && (d.1 as usize == c || d.2 as usize == c)));
        for (k, &v) in lts.iter().enumerate() {
            if !early(k) {
                self.rg.late_bound.push(v);
            }
        }
        if let Some(r) = rs.as_deref() {
            let wf = r.derived.iter().filter(|d| d.0 == "#wf" && d.2 == R_STATIC).map(|d| (d.1, d.2));
            for (a, b) in r.outlives.iter().copied().chain(wf) {
                let m = |c: u8| if c == R_STATIC { Some(STATIC) } else { lts.get(c as usize).copied() };
                if let (Some(x), Some(y)) = (m(a), m(b)) {
                    self.rg.edge(x, y, sp);
                }
            }
        }
        let opt: Vec<Option<Ty>> = sol.iter().map(|&t| Some(t)).collect();
        let mut tree = vec![];
        let mut params = vec![];
        let mut inputs: Vec<u32> = vec![];
        let mut self_r = None;
        for (i, &pt) in sig.params.iter().enumerate() {
            let t = self.rg.instantiate(prog, pt, codes(i), &lts, targs, &mut |me| {
                let v = me.var();
                me.late_bound.push(v);
                v
            })?;
            if i == 0 && sig.has_self && (matches!(pt, Ty::Ref(..)) || pinned_result_borrows_receiver(prog, sig)) {
                self_r = t.first().copied();
            }
            inputs.extend(t.iter().copied().filter(|&v| v != STATIC));
            tree.extend(t);
            params.push(prog.partial_subst(pt, &opt));
        }
        // (the result's elided regions, as in the fn's signature: of `&self`, else of the one region among the
        // parameters (`fn baz(x: &S) -> &S` is `for<'a> fn(&'a S) -> &'a S`))
        inputs.sort_unstable();
        inputs.dedup();
        let one = if inputs.len() == 1 { Some(inputs[0]) } else { None };
        tree.extend(self.rg.instantiate(prog, sig.ret, codes(sig.params.len()), &lts, targs, &mut |me| match self_r.or(one) {
            Some(v) => v,
            None => {
                let v = me.var();
                me.late_bound.push(v);
                v
            }
        })?);
        let ret = prog.partial_subst(sig.ret, &opt);
        if params.iter().any(|&t| prog.has_param(t)) || prog.has_param(ret) {
            return None;
        }
        let t = Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe: false, params, ret }));
        (count(prog, t, 0) == Some(tree.len())).then_some((t, tree))
    }

    /// A closure made where nothing was expected (by its definition base, of type arguments args): its calls share
    /// one signature (clo_targs, made here), and what its body stores of its parameters in places it captures
    /// (`x.0 = input`, `v.push(input)`) flows there in the function it is in: the function knows those places
    pub(crate) fn rg_closure_stores(&mut self, base: u32, args: &[Ty], link: Option<usize>, body: &Expr, params: &[(String, usize)], caps: &[String]) {
        if !self.rg_on() || params.is_empty() {
            return;
        }
        let prog = self.prog;
        let mut targs: Vec<Option<RT>> = args.iter().map(|&t| self.rg.fresh(prog, t)).collect();
        if let (Some(g), Some(last)) = (link, targs.len().checked_sub(1)) {
            if let Some(t) = targs.get(g).cloned() {
                targs[last] = t;
            }
        }
        self.rg.clo_targs.retain(|x| x.0 != base);
        self.rg.clo_targs.push((base, targs.clone()));
        let stmts: Vec<&Expr> = match strip(body) {
            Expr::Block(_, _, b) => b.stmts.iter().filter_map(|s| if let Stmt::Expr(e, _) = s { Some(e) } else { None }).collect(),
            e => vec![e],
        };
        fn root(e: &Expr) -> Option<&str> {
            match strip(e) {
                Expr::Path(None, p) if p.segs.len() == 1 => Some(p.segs[0].name.as_str()),
                Expr::Field(x, _, _) | Expr::Index(x, _, _) => root(x),
                Expr::Unary(op, x, _) if op == "*" => root(x),
                _ => None,
            }
        }
        let param = |e: &Expr| match strip(e) {
            Expr::Path(None, p) if p.segs.len() == 1 => params.iter().find(|x| x.0 == p.segs[0].name).map(|x| x.1),
            _ => None,
        };
        for e in stmts {
            let (place, g, push) = match strip(e) {
                Expr::Assign(l, r, _) => match param(r) {
                    Some(g) => (&**l, g, false),
                    None => continue,
                },
                Expr::MethodCall(recv, m, _, a, _) if m == "push" && a.len() == 1 => match param(&a[0]) {
                    Some(g) => (&**recv, g, true),
                    None => continue,
                },
                _ => continue,
            };
            if !root(place).is_some_and(|r| caps.iter().any(|c| c == r)) {
                continue;
            }
            let (Some(Some(ptr)), Some(&pty)) = (targs.get(g), args.get(g)) else { continue };
            let Some((mut t, mut tr, _)) = self.rt_place(place) else { continue };
            // (`v.push(input)` of a Vec: its elements')
            if push {
                while let Ty::Ref(_, i) = t {
                    if tr.is_empty() {
                        break;
                    }
                    tr.remove(0);
                    t = *i;
                }
                let Ty::Struct(sid) = t else { continue };
                let sd = &prog.structs[sid as usize];
                if prog.structs[prog.base_of(sid) as usize].name != "Vec" || sd.args.len() != 1 {
                    continue;
                }
                t = sd.args[0];
            }
            let sp = super::borrowck::pos(e);
            let ptr = ptr.clone();
            self.rg.flow(prog, pty, t, &ptr, &tr, sp);
        }
    }

    /// What a closure made where nothing was expected (by its definition base, of type arguments args) requires of its
    /// parameters, as its body writes it (closure_reqs): their shared trees (clo_targs) outlive the regions the
    /// annotation or the turbofish names, so a call's arguments must too (`f(&c)` with `let f = |x| W::<&'static
    /// u32>(x);`, or `let f = W::<&'static u32>;`: E0597, as rustc propagates a closure's requirements)
    pub(crate) fn rg_closure_reqs(&mut self, base: u32, args: &[Ty], reqs: &[ClosureReq]) {
        if !self.rg_on() || reqs.is_empty() {
            return;
        }
        let prog = self.prog;
        let Some(targs) = self.rg.clo_targs.iter().find(|x| x.0 == base).map(|x| x.1.clone()) else { return };
        for r in reqs {
            let pt: &PTy = match r.call {
                None => r.ann.unwrap(),
                // (a method's: of the receiver's type where it is known here, a local's or a struct's path)
                Some(call) if matches!(strip(call), Expr::MethodCall(..)) => {
                    let Expr::MethodCall(recv, m, gs, _, _) = strip(call) else { continue };
                    let sid = match strip(recv) {
                        Expr::Path(None, p) if p.segs.len() == 1 => match self.lookup(&p.segs[0].name) {
                            Some((_, t)) => {
                                let mut t = t;
                                while let Ty::Ref(_, i) = t {
                                    t = *i;
                                }
                                match t {
                                    Ty::Struct(sid) => Some(sid),
                                    _ => None,
                                }
                            }
                            None => prog.struct_by_p(&crate::program::PPath::of(p), None),
                        },
                        _ => None,
                    };
                    let Some(id) = sid.and_then(|sid| prog.self_method(sid, m)) else { continue };
                    let sig = &prog.sigs[id as usize];
                    let tys: Vec<&PTy> = gs.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect();
                    // (the method's own type parameters come after its impl's: the turbofish writes those)
                    let Some(own0) = sig.generics.len().checked_sub(tys.len()).filter(|_| sig.has_self) else { continue };
                    let Some(Ty::Param(k)) = sig.params.get(r.arg + 1).copied() else { continue };
                    let Some(&t) = (k as usize).checked_sub(own0).and_then(|j| tys.get(j)) else { continue };
                    t
                }
                Some(call) => {
                    let Expr::Call(f, _) = strip(call) else { continue };
                    let Expr::Path(None, p) = strip(f) else { continue };
                    let tys: Vec<&PTy> = p.segs.last().map(|s| s.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect()).unwrap_or_default();
                    // (the callee's parameter the argument is passed to: one of its type parameters, which the
                    // turbofish writes)
                    let declared = if let Some(id) = self.fn_item(f) {
                        prog.sigs[id as usize].params.get(r.arg).copied()
                    } else {
                        // (the path without its turbofish names the type)
                        let mut q = p.clone();
                        for sg in &mut q.segs {
                            sg.args.clear();
                        }
                        let pp = crate::program::PPath::of(&q);
                        if let Some((sid, vi)) = prog.variant_by_p(&pp, None) {
                            prog.structs[sid as usize].variants[vi].fields.get(r.arg).map(|f| f.1)
                        } else if let Some(sid) = prog.struct_by_p(&pp, None) {
                            prog.structs[sid as usize].fields.get(r.arg).map(|f| f.1)
                        } else {
                            None
                        }
                    };
                    let Some(Ty::Param(k)) = declared else { continue };
                    let Some(&t) = tys.get(k as usize) else { continue };
                    t
                }
            };
            let mut sl = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
            let mut codes = vec![];
            sl.slots(pt, false, &mut codes);
            if !sl.any {
                continue;
            }
            let (Some(&pty), Some(Some(ptr))) = (args.get(r.param), targs.get(r.param)) else { continue };
            let lts = self.rg.lts.clone();
            let Some(req) = self.rg.instantiate(prog, pty, Some(&codes), &lts, &[], &mut |me| me.var()) else { continue };
            let ptr = ptr.clone();
            self.rg.flow(prog, pty, pty, &ptr, &req, r.sp);
        }
    }

    /// A call through a fn pointer (f: the callee's value, of type t once dereferenced): the arguments flow into its
    /// parameters' regions, the result is of its result's
    /// A `&mut` local passed where a `&mut` is expected is reborrowed (`f(x)` is `f(&mut *x)`): a region of its own,
    /// that the reference's outlives, recorded as a reborrow (the borrow check's loan of the argument: see
    /// Rg::forever)
    fn rg_reborrow_arg(&mut self, a: &Expr, t: &mut Option<(Ty, RT)>) {
        let Some((Ty::Ref(true, _), tr)) = t else { return };
        // (a field of a local too: `v.push(c.raw)`)
        let mut root = strip(a);
        while let Expr::Field(x, _, _) = root {
            root = strip(x);
        }
        if tr.is_empty() || !matches!(root, Expr::Path(..)) {
            return;
        }
        // (a capture of the closure being checked: reborrowed through its environment, which the closure has for no
        // longer than a call (`|| doit(data)` with `data: &'static mut ()` passed where a `&'static mut ()` is
        // expected: "lifetime may not live long enough"). Not a local of the closure's own (`let d = data; doit(d)`)
        if self.rg.closure.is_some() {
            let env = self.rg.env_r;
            if self.rt_place(root).is_some_and(|p| p.2.contains(&env)) {
                let r = self.rg.var();
                let sp = super::borrowck::pos(a);
                self.rg.edge(tr[0], r, sp);
                self.rg.edge(env, r, sp);
                tr[0] = r;
            }
            return;
        }
        let r = self.rg.var();
        self.rg.edge(tr[0], r, super::borrowck::pos(a));
        tr[0] = r;
        self.rg.reborrows.push((a as *const Expr as usize, r));
    }

    pub(crate) fn rg_fnptr_call(&mut self, f: &Expr, t: Ty, args: &[&Expr]) {
        if !self.rg_on() {
            return;
        }
        let Ty::Fn(ft) = t else { return };
        let Some((mut ft0, mut tr)) = self.rt_expr(f) else { return };
        while let Ty::Ref(_, i) = ft0 {
            if tr.is_empty() {
                return;
            }
            tr.remove(0);
            ft0 = *i;
        }
        if ft0 != t {
            return;
        }
        // (each call instantiates the regions the pointer's type binds afresh: `(g(a), g(b))` with
        // `let g: fn(&u32) -> &u32 = id;` relates neither a to b. The function's own regions and 'static stay what
        // they are; one region within the tree stays one)
        let mut map: Vec<(u32, u32)> = vec![];
        for v in tr.iter_mut() {
            if !self.rg.late_bound.contains(v) {
                continue;
            }
            *v = match map.iter().find(|m| m.0 == *v) {
                Some(m) => m.1,
                None => {
                    let w = self.rg.var();
                    map.push((*v, w));
                    w
                }
            };
        }
        let prog = self.prog;
        let mut k = 0;
        for (a, &pt) in args.iter().zip(&ft.params) {
            let Some(n) = count(prog, pt, 0) else { return };
            let Some(ptr) = tr.get(k..k + n).map(|x| x.to_vec()) else { return };
            k += n;
            let mut t = self.rt_expr(a);
            if matches!(pt, Ty::Ref(true, _)) {
                self.rg_reborrow_arg(a, &mut t);
            }
            if let Some((at, atr)) = t {
                self.rg.flow(prog, at, pt, &atr, &ptr, super::borrowck::pos(a));
            }
        }
        if let Some(r) = tr.get(k..) {
            if count(prog, ft.ret, 0) == Some(r.len()) {
                self.rg.last_call = Some((self.rg.depth + 1, ft.ret, r.to_vec()));
            }
        }
    }

    /// `let _: ann = init;`: init flows into a value of the annotation's type
    pub(crate) fn rg_let_wild(&mut self, ann: &PTy, init: &Expr) {
        self.rg_let_ann(ann, init, None);
    }

    /// `let PAT: ann = init;`: init flows into a value of the annotation's type, whose tree is returned (what the
    /// pattern binds from: `let (y, _): (&'a u32, u32) = (&22, 44);` makes y a `&'a u32`)
    /// A place init that a `ref mut` binding of a `let` annotated with type t (tree tr) borrows: the place's value is
    /// of that type both ways (a `&mut` is invariant), as well as flowing into it
    pub(crate) fn rg_place_is_ann(&mut self, init: &Expr, t: Ty, tr: &RT) {
        if !self.rg_on() || !super::is_place_expr(init) {
            return;
        }
        let Some((it, itr)) = self.rt_expr(init) else { return };
        if it != t {
            return;
        }
        let sp = Some(super::borrowck::pos(init)).filter(|s| s.line != 0).unwrap_or(self.rg.let_sp);
        let prog = self.prog;
        self.rg.flow(prog, t, it, tr, &itr, sp);
    }

    pub(crate) fn rg_let_ann(&mut self, ann: &PTy, init: &Expr, actual: Option<Ty>) -> Option<(Ty, RT)> {
        if !self.rg_on() {
            return None;
        }
        let init_tree = self.rt_expr(init);
        let prog = self.prog;
        // (the type of the value bound (a pattern's), else the annotation's: an annotation with holes (`(&'static u8,
        // _)`) gives its tree against the type inference found, element by element, a hole's regions its own)
        let t = match actual {
            Some(t) => t,
            None => self.parse_ty(ann).ok()?,
        };
        if let Some(sp) = crate::wf::pos_of(ann).filter(|s| s.line != 0) {
            self.rg_proj_wf(ann, sp);
        }
        let tree = self.rg_ann_tree(ann, t)?;
        self.rg_closure_fnptr(ann, init);
        let sp = Some(super::borrowck::pos(init)).filter(|s| s.line != 0).unwrap_or(self.rg.let_sp);
        self.rg_constrain_dyn_local(init, t, sp);
        self.rg.wf(prog, t, &tree, sp);
        if let Some((it, itr)) = init_tree {
            if it != t {
                self.rg_dyn_arg_lts(it, t, sp);
            }
            self.rg.flow(prog, it, t, &itr, &tree, sp);
        }
        Some((t, tree))
    }

    /// A value whose type differs from the annotation's in the lifetimes the arguments of a trait object write
    /// (`Box<dyn Foo<Bar = &'static u32>>` into `let _: Box<dyn Foo<Bar = &'a u32>>`): those arguments are invariant,
    /// so a `'static` of the value's there makes the annotation's lifetime 'static. (The trees give an object one
    /// region, its own; its arguments keep their lifetimes in its text. Only a `'static` of the value's is taken: a
    /// named one of it may be a callee's)
    fn rg_dyn_arg_lts(&mut self, from: Ty, to: Ty, sp: Sp) {
        let (x, y) = (self.prog.tn(from), self.prog.tn(to));
        if !x.contains("dyn") || !x.contains("'static") {
            return;
        }
        let (a, b) = (dyn_arg_tokens(&x), dyn_arg_tokens(&y));
        let (mut i, mut j) = (0, 0);
        let mut pairs: Vec<&str> = vec![];
        while i < a.len() || j < b.len() {
            let (p, inside) = a.get(i).map(|(p, d)| (p.as_str(), *d)).unwrap_or(("", false));
            let q = b.get(j).map(|(q, _)| q.as_str()).unwrap_or("");
            match (p.starts_with('\''), q.starts_with('\'')) {
                (true, true) => {
                    if inside && p == "'static" && q != p && q != "'_" {
                        pairs.push(q);
                    }
                    i += 1;
                    j += 1;
                }
                // (elided on the other side: inferred)
                (true, false) => i += 1,
                (false, true) => j += 1,
                _ if p == q && !p.is_empty() => {
                    i += 1;
                    j += 1;
                }
                _ => return,
            }
        }
        for q in pairs {
            if let Some(k) = self.rg.lt_names.iter().position(|n| n == q) {
                let r = self.rg.lts[k];
                self.rg.constrain(r, STATIC, Var::Co, sp);
            }
        }
    }

    /// A direct field borrow of an argument can reach the result through the
    /// argument's bound only if the selected impl exposes that region.
    #[cold]
    #[inline(never)]
    pub(crate) fn confined_generic_argument_loans(
        &self,
        id: u32,
        param: u8,
        actual: Ty,
        fields: &[(String, Expr)],
        first_loan: u32,
    ) -> Option<Vec<u32>> {
        use crate::types::{OPAQUE_FROM, R_STATIC};
        use super::strip_paren;
        const KNOWN: u64 = 1 << 63;

        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let (Ty::Struct(sid), Some(regions)) = (actual, sig.regions.as_deref()) else { return None };
        let (param_name, bounds) = sig.generics.get(param as usize)?;
        if prog.has_param(actual) || prog.holds_placeholder(actual, 0)
            || sig.is_unsafe || sig.ret_from & (KNOWN | OPAQUE_FROM) != KNOWN
            || prog.opaque_shown.contains_key(&id)
            || matches!(sig.ret, Ty::Struct(id) if prog.is_async_fut(id))
            || prog.names_param(sig.params[0], param)
            || sig.generics.iter().enumerate().any(|(i, (_, bounds))| {
                i != param as usize && bounds.iter().any(|bound| {
                    bound.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|name| name == param_name)
                })
            })
            || !prog.fn_sized_gens.get(&id).is_some_and(|own| own.contains(&(param as usize)))
            || prog.ret_names_param(id, param)
            || !regions.ty_outlives.is_empty() || !regions.derived_ty.is_empty()
            || prog.fn_preds.contains_key(&id) || prog.fn_where_hr.contains_key(&id)
        {
            return None;
        }
        let [bound] = bounds.as_slice() else { return None };
        let (trait_name, _) = bound.split_once('<')?;
        let name = trait_name.trim();
        let args = bound_args(bound);
        if !prog.tdb.lt_traits_without_type_predicates.contains(name)
            || prog.trait_ngen.get(name) != Some(&1) || prog.bound_has_supertraits(name)
            || prog.trait_lt_supers.get(name).is_some_and(|(_, supers)| !supers.is_empty())
            || prog.trait_super_binds.contains_key(name) || prog.trait_super_args.contains_key(name)
            || prog.trait_self_outlives.contains_key(name)
            || args.is_empty() || !args.iter().all(|arg| arg == "'static" || regions.lts.contains(arg))
        {
            return None;
        }
        let base = prog.base_of(sid);
        let written_refs = prog.direct_ref_fields.get(&base)?;
        let definition = prog.adt_regions.get(&base)?;
        let adt = &prog.structs[sid as usize];
        if !adt.args.is_empty() || !definition.ty_outlives.is_empty()
            || definition.fields.len() != adt.fields.len()
            || definition.fields.iter().zip(&adt.fields).any(|(codes, (_, ty, _))| {
                count(prog, *ty, 0) != Some(codes.iter().filter(|&&code| code <= R_STATIC).count())
            })
        {
            return None;
        }
        let (clause, _) = prog.tdb.select(prog, actual, name, None)?;
        let head = clause.head.as_deref()?;
        if !clause.direct_self_regions || !clause.body.is_empty() || clause.n != 0
            || !head.ty_outlives.is_empty() || !head.trait_args.is_empty()
            || head.self_slots.len() != definition.lts.len() || head.trait_lts.len() != args.len()
            || head.self_slots.iter().chain(&head.trait_lts).any(|&code| code != R_STATIC && code as usize >= head.lts.len())
            || generic_argument_in_result(prog, sig.ret, param, name, &clause.assocs, 0)
        {
            return None;
        }

        let mut scoped = vec![];
        for (name, expr) in fields {
            let Expr::Ref(_, place) = strip_paren(expr) else { continue };
            let Some(index) = adt.fields.iter().position(|f| f.0 == *name) else { continue };
            if index >= 64 || written_refs & (1 << index) == 0 {
                continue;
            }
            let Some(&access) = definition.fields.get(index).and_then(|codes| codes.first()) else { continue };
            let Some(&region) = head.self_slots.get(access as usize) else { continue };
            // The outer reference is covariant in its own region. If that
            // region occurs nowhere else, other field types cannot imply an
            // outlives constraint from it to a longer region.
            if region == R_STATIC || head.trait_lts.contains(&region)
                || head.self_slots.iter().filter(|&&code| code == region).count() != 1
                || definition.fields.iter().flatten().filter(|&&code| code == access).count() != 1
                || definition.outlives.iter().any(|&(a, b)| a == access && b != access)
                || head.outlives.iter().any(|&(a, b)| a == region && b != region)
            {
                continue;
            }
            if let Some(&loan) = self.bk.loan_of.get(&(&**place as *const Expr as usize)).filter(|&&loan| loan >= first_loan) {
                scoped.push(loan);
            }
        }
        (!scoped.is_empty()).then_some(scoped)
    }

    /// The trait obligations of a call's bounds on the callee's type parameters that select an impl of the program's
    /// whose head has regions to relate (TraitDb::lt_traits): see rg_obligation. `lts`: the callee's lifetimes at the
    /// call; `targs`: the trees of its type arguments
    pub(crate) fn rg_obligations(&mut self, id: u32, sol: &[Option<Ty>], lts: &[u32], targs: &[Option<RT>], sp: Sp) {
        let prog = self.prog;
        // (not in a generic function's instance: rustc proves the bounds of its body's calls once, from its where
        // clauses, whatever its parameters are; an impl of the instance's types is no proof there
        // (implied-bounds-on-trait-hierarchy-2.rs, a check-pass test, with `S: for<'a, 'b> Subtrait<..>`))
        // (but a placeholder instance (zustc check of a generic fn, its parameters placeholders) for goals of
        // static_traits on types with placeholders in them: an impl proves those, and it asks 'static of the
        // placeholder (lifetimes/issue-105507.rs))
        let ph = !self.rg.inst_args.is_empty() && !prog.tdb.static_traits.is_empty() && self.rg.inst_args.iter().all(|&a| prog.is_placeholder_ty(a));
        if prog.tdb.lt_traits.is_empty() || (!self.rg.inst_args.is_empty() && !ph) {
            return;
        }
        let sig0 = &prog.sigs[id as usize];
        let fw = prog.fn_where_hr.get(&id);
        if fw.is_none() && !sig0.generics.iter().any(|(_, bs)| bs.iter().any(|b| prog.tdb.lt_traits.contains(bound_trait(b)))) {
            return;
        }
        let names: Vec<String> = sig0.regions.as_deref().map(|r| r.lts.clone()).unwrap_or_default();
        let mut scope: Vec<(String, u32)> = names.into_iter().zip(lts.iter().copied()).collect();
        // (a closure's call: the bounds it has of its fn's name the fn's lifetimes, which are some region each of
        // the closure's type, not placeholders of the call (der's `read_value(reader, header, |reader, _|
        // T::decode(reader))` in `impl<'a, T: Decode<'a>> Decode<'a> for ContextSpecific<T>`))
        let name = &prog.names[id as usize];
        if let Some(i) = name.find("::{closure#")
            && let Some(&parent) = prog.index.get(&name[..i])
            && let Some(r) = prog.sigs.get(parent as usize).and_then(|s| s.regions.as_deref())
        {
            for l in &r.lts {
                if !scope.iter().any(|x| x.0 == *l) {
                    let v = self.rg.var();
                    scope.push((l.clone(), v));
                }
            }
        }
        let gn: Vec<&str> = sig0.generics.iter().map(|g| g.0.as_str()).collect();
        // (a type parameter that only a bound's trait arguments name and the call leaves unknown (`U` of `fn f<T,
        // U>(x: T) where T: Subtrait<U>`): the one impl for the bound's self type gives it, as rustc's selection
        // does, with the impl's regions (rg_obligation relates them); it is well formed, as a call's type arguments
        // are (implied-bounds/implied-bounds-on-trait-hierarchy-1.rs))
        let mut sol_own;
        let mut targs_own;
        let mut inferred: Vec<usize> = vec![];
        let (sol, targs) = if sol.iter().any(|t| t.is_none()) && !ph && self.rg.inst_args.is_empty() {
            sol_own = sol.to_vec();
            targs_own = targs.to_vec();
            for (gi, (_, bounds)) in sig0.generics.iter().enumerate() {
                let Some(&Some(t)) = sol.get(gi) else { continue };
                if prog.has_param(t) || prog.holds_placeholder(t, 0) {
                    continue;
                }
                for b in bounds {
                    let tr = bound_trait(b);
                    if !prog.tdb.lt_traits.contains(tr) {
                        continue;
                    }
                    let Some(pr) = crate::traits::preds_of(prog, t, &[b.as_str()], &gn).pop() else { continue };
                    let Some(pa) = pr.args.as_ref() else { continue };
                    let open: Vec<(usize, u8)> = pa.iter().enumerate().filter_map(|(k, &x)| match x {
                        Ty::Param(u) if sol_own.get(u as usize) == Some(&None) => Some((k, u)),
                        _ => None,
                    }).collect();
                    if open.is_empty() {
                        continue;
                    }
                    if matches!(t, Ty::Struct(s) if prog.is_closure(prog.base_of(s))) {
                        let partial = pa.iter().map(|&arg| match arg {
                            Ty::Param(k) => sol_own.get(k as usize).copied().flatten().unwrap_or(Ty::Param(crate::program::HOLE)),
                            _ => prog.partial_subst(arg, &sol_own),
                        }).collect::<Vec<_>>();
                        // (a closure returning a nonsuspending async block: as the call's inference selects its impl,
                        // whose `Fut: Send` the general one leaves undecided, so that the impl's `F: 'static` is asked
                        // of its captures too (`let r = &s; get(move || async move { r.len() })`))
                        let selected = prog.tdb.infer_bound_args(prog, t, tr, &partial).or_else(|| {
                            matches!(t, Ty::Struct(s) if self.nonsuspending_closures.contains(&prog.base_of(s)))
                                .then(|| prog.tdb.infer_bound_args_for_nonsuspending_callable(prog, t, tr, &partial))
                                .flatten()
                        });
                        if let Some(selected) = selected {
                            for &(k, u) in &open {
                                let Some(&ut) = selected.get(k) else { continue };
                                if prog.has_param(ut) || prog.holds_placeholder(ut, 0) { continue; }
                                sol_own[u as usize] = Some(ut);
                                targs_own[u as usize] = self.rg.fresh(prog, ut);
                                inferred.push(u as usize);
                            }
                            continue;
                        }
                    }
                    let Some((c, isol)) = prog.tdb.select_by_self(prog, t, tr) else { continue };
                    let Some(ha) = c.args.as_ref().filter(|ha| ha.len() == pa.len()) else { continue };
                    let Some(isol) = isol.into_iter().collect::<Option<Vec<Ty>>>() else { continue };
                    for (k, u) in open {
                        let ut = prog.subst(ha[k], &isol);
                        if prog.has_param(ut) || prog.holds_placeholder(ut, 0) {
                            continue;
                        }
                        sol_own[u as usize] = Some(ut);
                        targs_own[u as usize] = self.rg.fresh(prog, ut);
                        inferred.push(u as usize);
                    }
                }
            }
            (&sol_own[..], &targs_own[..])
        } else {
            (sol, targs)
        };
        let all: Option<Vec<Ty>> = sol.iter().copied().collect();
        for (gi, (_, bounds)) in sig0.generics.iter().enumerate() {
            let (Some(&Some(t)), Some(Some(tree))) = (sol.get(gi), targs.get(gi)) else { continue };
            if prog.has_param(t) || (prog.holds_placeholder(t, 0) && !ph) {
                continue;
            }
            for b in bounds {
                if !prog.tdb.lt_traits.contains(bound_trait(b)) || (ph && !prog.tdb.static_traits.contains(bound_trait(b))) {
                    continue;
                }
                let Some(mut pr) = crate::traits::preds_of(prog, t, &[b.as_str()], &gn).pop() else { continue };
                // (arguments with a tuple in them, which pred_of leaves for `Fn(..)` sugar: `Foo<(&'a isize, &'b isize)>`)
                if pr.args.is_none() && b.find('<').is_some_and(|i| b.find('(').is_some_and(|j| j > i)) {
                    pr.args = crate::ast_summary::bound_args(b).and_then(|(_, a)| a.iter().map(|x| prog.resolve_g(x, &gn).ok()).collect());
                }
                // (the bound's arguments with the call's types for the callee's parameters)
                let conc = match (&pr.args, &all) {
                    (Some(a), _) if a.iter().all(|&x| !prog.has_param(x)) => Some(a.clone()),
                    (Some(a), Some(all)) => Some(a.iter().map(|&x| prog.subst(x, all)).collect()),
                    (Some(_), None) => continue,
                    (None, _) => None,
                };
                if conc.as_ref().is_some_and(|a| a.iter().any(|&x| prog.holds_placeholder(x, 0))) {
                    continue;
                }
                self.rg_obligation(t, tree, b, pr.args.as_deref(), conc.as_deref(), &gn, targs, &scope, sp, 0);
            }
        }
        for &u in &inferred {
            if let (Some(&Some(ut)), Some(Some(tr))) = (sol.get(u), targs.get(u)) {
                if tr.len() > 1 {
                    self.rg.wf(prog, ut, tr, sp);
                }
            }
        }
        // (its where clauses on what is not a parameter under a binder of their own (Program::fn_where_hr): their
        // subjects' regions as written, of the callee's lifetimes at the call, the binder's a placeholder each)
        let (Some(ws), Some(all)) = (fw, all.as_ref()) else { return };
        if ph {
            return;
        }
        for w in ws {
            let Some((codes, binder)) = w.hr.as_deref() else { continue };
            let wt = prog.subst(w.ty, all);
            if prog.has_param(wt) || prog.holds_placeholder(wt, 0) {
                continue;
            }
            let v0 = self.rg.n;
            let mut lv = lts.to_vec();
            let mut wscope = scope.clone();
            for l in binder {
                let v = self.rg.var();
                self.rg.univ.push((v, format!("{l}{HR_MARK}{}", w.tr)));
                self.rg.hr.push((v, v0, sp, w.tr.clone()));
                lv.push(v);
                wscope.push((l.clone(), v));
            }
            let Some(wtree) = self.rg.instantiate(prog, w.ty, Some(codes), &lv, targs, &mut |me| me.var()) else { continue };
            let conc: Option<Vec<Ty>> = w.args.as_ref().map(|a| a.iter().map(|&x| prog.subst(x, all)).collect());
            if conc.as_ref().is_some_and(|a| a.iter().any(|&x| prog.holds_placeholder(x, 0))) {
                continue;
            }
            self.rg_obligation(wt, &wtree, &w.raw, w.args.as_deref(), conc.as_deref(), &gn, targs, &wscope, sp, 0);
        }
    }

    /// The callee's bounds on a type parameter of the checked fn's own (its placeholder at the call), which its where
    /// clause of the trait proves (`G: Get<&'a i32>`, its only bound of the trait): a trait's arguments are invariant, so
    /// the bound's regions are the where clause's (variance-trait-matching's `pick(get, &22)` with `pick<'b, G>(get:
    /// &'b G, ..) where G: Get<&'b i32>` asks `'b == 'a`, so that the argument's anonymous lifetime outlives 'a). Not a
    /// bound or where clause under a binder of its own, nor a placeholder with two bounds of the trait (or none: a
    /// supertrait's, an impl's)
    pub(crate) fn rg_env_bound_args(&mut self, id: u32, sol: &[Option<Ty>], lts: &[u32], targs: &[Option<RT>], sp: Sp) {
        let prog = self.prog;
        if debug() {
            eprintln!("regionck: env bound args of {} at {:?} (inst {:?}, sol {:?})", prog.names[id as usize], sp, self.rg.inst_args.iter().map(|&a| prog.tn(a)).collect::<Vec<_>>(), sol.iter().map(|a| a.map(|a| prog.tn(a))).collect::<Vec<_>>());
        }
        if self.rg.inst_args.is_empty() || !self.rg.inst_args.iter().all(|&a| prog.is_placeholder_ty(a)) {
            return;
        }
        let sig0 = &prog.sigs[id as usize];
        let Some(all) = sol.iter().copied().collect::<Option<Vec<Ty>>>() else { return };
        let Some(root) = prog.sigs.get(self.root as usize) else { return };
        if root.generics.len() != self.rg.inst_args.len() {
            return;
        }
        let names: Vec<String> = sig0.regions.as_deref().map(|r| r.lts.clone()).unwrap_or_default();
        let gn: Vec<&str> = sig0.generics.iter().map(|g| g.0.as_str()).collect();
        let rn: Vec<&str> = root.generics.iter().map(|g| g.0.as_str()).collect();
        let hr = |b: &str| b.trim_start().starts_with("for") || !nested_binder_lts(b).is_empty();
        for (gi, (_, bounds)) in sig0.generics.iter().enumerate() {
            let Some(&Some(t @ Ty::Struct(ps))) = sol.get(gi) else { continue };
            let Some(env) = prog.structs[ps as usize].placeholder.as_ref() else { continue };
            for b in bounds.iter().filter(|b| b.contains('\'') && !hr(b)) {
                let tr = bound_trait(b);
                let mut es = env.iter().filter(|e| bound_trait(e) == tr);
                let (Some(e), None) = (es.next(), es.next()) else { continue };
                if !e.contains('\'') || hr(e) {
                    continue;
                }
                let (Some(gp), Some(ep)) = (bound_type_args(b), bound_type_args(e)) else { continue };
                let (Some(ga), Some(ea)) = (crate::traits::preds_of(prog, t, &[b.as_str()], &gn).pop().and_then(|p| p.args), crate::traits::preds_of(prog, t, &[e.as_str()], &rn).pop().and_then(|p| p.args)) else { continue };
                if gp.len() != ga.len() || ep.len() != ea.len() || ga.len() != ea.len() {
                    continue;
                }
                let rg = &mut self.rg;
                let (cn, cl) = (rg.lt_names.clone(), rg.lts.clone());
                for ((gpt, &g), (ept, &x)) in gp.iter().zip(&ga).zip(ep.iter().zip(&ea)) {
                    let (g, x) = (prog.subst(g, &all), prog.subst(x, &rg.inst_args));
                    if prog.has_param(g) || prog.has_param(x) || prog.holds_placeholder(g, 0) || prog.holds_placeholder(x, 0) {
                        continue;
                    }
                    let mut sl = crate::regions::Slots { lts: names.clone(), tparams: gn.clone(), self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                    let mut gc = vec![];
                    sl.slots(gpt, false, &mut gc);
                    let mut el = crate::regions::Slots { lts: cn.clone(), tparams: rn.clone(), self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                    let mut ec = vec![];
                    el.slots(ept, false, &mut ec);
                    let gt = rg.instantiate(prog, g, Some(&gc), lts, targs, &mut |me| me.var());
                    let xt = rg.instantiate(prog, x, Some(&ec), &cl, &[], &mut |me| me.var());
                    if let (Some(gt), Some(xt)) = (gt, xt) {
                        if gt.len() == xt.len() {
                            for (&a, &x) in gt.iter().zip(&xt) {
                                rg.constrain(a, x, Var::Inv, sp);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Whether the checked fn's where clauses on other than a parameter name trait tr (`where Option<T>: Tr`): those
    /// on a parameter (`T: Tr`) are of the placeholder alone
    fn env_names(&self, tr: &str) -> bool {
        let prog = self.prog;
        let root = self.root;
        prog.fn_preds.get(&root).is_some_and(|ps| ps.iter().any(|p| p.2.iter().any(|b| bound_trait(b) == tr))) || prog.fn_where_hr.get(&root).is_some_and(|ws| ws.iter().any(|w| w.tr == tr))
    }

    /// One trait obligation `t: b` (tree: t's regions) that selects impl c of the program's: c's head is t (and its
    /// trait's arguments the bound's), so their regions are equal; c's `'b: 'a` must hold of its lifetimes there, and
    /// its where clauses of such traits are obligations in turn. A lifetime b names that is not in `scope` is the
    /// bound's own (`for<'a> Foo<&'a isize>`): a placeholder of the call, a universal region that only itself and
    /// 'static outlive. A region of the impl's that must be it and something else ('static, a lifetime of the caller,
    /// another placeholder) is "implementation of `Foo` is not general enough"
    #[allow(clippy::too_many_arguments)]
    fn rg_obligation(&mut self, t: Ty, tree: &[u32], b: &str, gen_args: Option<&[Ty]>, args: Option<&[Ty]>, tparams: &[&str], targs: &[Option<RT>], scope: &[(String, u32)], sp: Sp, depth: u32) {
        let prog = self.prog;
        if depth > 4 {
            return;
        }
        let tr = bound_trait(b);
        // (a goal on a type with placeholders in it: a placeholder itself, or one of a trait the checked fn's where
        // clauses on other types name, may be the environment's, which rustc prefers to impls)
        if prog.holds_placeholder(t, 0) && (prog.is_placeholder_ty(t) || self.env_names(tr)) {
            return;
        }
        // (a closure returning a nonsuspending async block: the impl the call's inference proved, by its head, as
        // the solver alone leaves its `Fut: Send` undecided)
        let sel = prog.tdb.select(prog, t, tr, args).or_else(|| {
            let args = args?;
            (matches!(t, Ty::Struct(s) if self.nonsuspending_closures.contains(&prog.base_of(s)))
                && prog.tdb.infer_bound_args_for_nonsuspending_callable(prog, t, tr, args).is_some_and(|proved| proved == args))
                .then(|| prog.tdb.select_by_head(prog, t, tr, args))
                .flatten()
        });
        if debug() {
            eprintln!("regionck: obligation {}: {b} (args {:?}) selects {:?}", prog.tn(t), args.map(|a| a.iter().map(|&x| prog.tn(x)).collect::<Vec<_>>()), sel.as_ref().map(|x| (x.0.item, x.0.head.is_some())));
        }
        let Some((c, isol)) = sel else { return };
        let (Some(st), Some(n)) = (c.self_ty, count(prog, t, 0)) else { return };
        if n != tree.len() {
            return;
        }
        let rg = &mut self.rg;
        let v0 = rg.n;
        let mut scope = scope.to_vec();
        for l in bound_names(b) {
            if !scope.iter().any(|x| x.0 == l) {
                let v = rg.var();
                rg.univ.push((v, format!("{l}{HR_MARK}{tr}")));
                rg.hr.push((v, v0, sp, tr.to_string()));
                scope.push((l, v));
            }
        }
        let h = c.head.as_deref();
        let hl: Vec<u32> = h.map(|h| h.lts.iter().map(|_| rg.var()).collect()).unwrap_or_default();
        let ptrees: Vec<Option<RT>> = isol.iter().map(|x| x.and_then(|t| rg.fresh(prog, t))).collect();
        let var_of = |c: u8| if c == R_STATIC { Some(STATIC) } else { hl.get(c as usize).copied() };
        // (a region a fn pointer type of the goal binds (`indirect::<fn(&())>()`, `T: Trait<for<'b> fn(&'b u32)>`) is
        // none of the impl's but one its head binds there too: `impl<'a> X for fn(&'a ())`, `impl<A> Foo for fn(A)`
        // are not general enough for it. Nor is a region the goal does not bind (a lifetime it names, 'static) one the
        // head binds. A region of the goal that inference made is either)
        let known: Vec<u32> = scope.iter().map(|x| x.1).collect();
        // (an impl's type parameter's regions are its own only where the head writes it within a fn pointer type
        // (`fn(A)`): one that stands for the whole of such a type (`impl<T> Foo for Box<T>` and `Box<fn(&u8)>`) has
        // its binder in it)
        let mut in_fn = vec![false; c.n];
        params_in_fn(prog, st, false, &mut in_fn, 0);
        for &a in c.args.iter().flatten() {
            params_in_fn(prog, a, false, &mut in_fn, 0);
        }
        let outside: Vec<u32> = ptrees.iter().enumerate().filter(|(i, _)| !in_fn.get(*i).copied().unwrap_or(false)).flat_map(|(_, t)| t.iter().flatten().copied()).collect();
        let not_general = |rg: &RgSt, g: u32, h: u32| {
            let (gb, hb) = (rg.late_bound.contains(&g), rg.late_bound.contains(&h));
            (gb && !hb && !outside.contains(&h)) || (hb && !gb && (g == STATIC || known.contains(&g) || rg.univ.iter().any(|u| u.0 == g)))
        };
        let msg = format!("implementation of `{tr}` is not general enough");
        // (the self type: the goal's regions are the head's)
        if let Some(ht) = rg.instantiate(prog, st, h.map(|h| h.self_slots.as_slice()), &hl, &ptrees, &mut |me| me.var()) {
            if ht.len() == tree.len() {
                for (&a, &x) in tree.iter().zip(&ht) {
                    if not_general(rg, a, x) {
                        rg.hr_errs.push((sp, msg.clone()));
                    }
                    rg.constrain(a, x, Var::Inv, sp);
                }
            }
        }
        if let Some(h) = h {
            // (the trait's type arguments: as the bound writes them, with its lifetimes, against the head's)
            if let (Some(ga), Some(ha), Some(pts)) = (gen_args, c.args.as_deref(), bound_type_args(b)) {
                if ga.len() == ha.len() && pts.len() == ga.len() && h.trait_args.len() == ha.len() {
                    let names: Vec<String> = scope.iter().map(|x| x.0.clone()).collect();
                    let vars: Vec<u32> = scope.iter().map(|x| x.1).collect();
                    for ((pt, &g), (&hx, hc)) in pts.iter().zip(ga).zip(ha.iter().zip(&h.trait_args)) {
                        let mut sl = crate::regions::Slots { lts: names.clone(), tparams: tparams.to_vec(), self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                        let mut codes = vec![];
                        sl.slots(pt, false, &mut codes);
                        let gt = rg.instantiate(prog, g, Some(&codes), &vars, targs, &mut |me| me.var());
                        let xt = rg.instantiate(prog, hx, Some(hc), &hl, &ptrees, &mut |me| me.var());
                        if let (Some(gt), Some(xt)) = (gt, xt) {
                            if gt.len() == xt.len() {
                                for (&a, &x) in gt.iter().zip(&xt) {
                                    if not_general(rg, a, x) {
                                        rg.hr_errs.push((sp, msg.clone()));
                                    }
                                    rg.constrain(a, x, Var::Inv, sp);
                                }
                            }
                        }
                    }
                }
            }
            // (its lifetime arguments)
            let wl = bound_lts(b);
            if wl.len() == h.trait_lts.len() {
                for (l, &hc) in wl.iter().zip(&h.trait_lts) {
                    let g = if l == "'static" { Some(STATIC) } else { scope.iter().find(|x| x.0 == *l).map(|x| x.1) };
                    if let (Some(g), Some(x)) = (g, var_of(hc)) {
                        rg.constrain(g, x, Var::Inv, sp);
                    }
                }
            }
            // (the header's `'b: 'a`)
            for &(a, bb) in &h.outlives {
                if let (Some(x), Some(y)) = (var_of(a), var_of(bb)) {
                    rg.constrain(x, y, Var::Co, sp);
                }
            }
            // (its `T: 'a`: the regions of T's type there outlive it. One that must outlive a placeholder of the
            // call does not live long enough unless it is 'static: `for<'a> G: Outlives<'a>` with `impl<'this, T>
            // Outlives<'this> for T where T: 'this`, of `G = &'local i32`)
            for &(k, c) in &h.ty_outlives {
                if let (Some(Some(pt)), Some(y)) = (ptrees.get(k as usize), var_of(c)) {
                    for &x in pt.iter() {
                        rg.constrain(x, y, Var::Co, sp);
                    }
                }
            }
        }
        // (its where clauses of such traits, on its parameters: obligations of the impl's lifetimes)
        let hscope: Vec<(String, u32)> = h.map(|h| h.lts.iter().cloned().zip(hl.iter().copied()).collect()).unwrap_or_default();
        let isol_all: Option<Vec<Ty>> = isol.iter().copied().collect();
        for w in &c.body {
            if !prog.tdb.lt_traits.contains(&w.tr) {
                continue;
            }
            let Some(all) = isol_all.as_ref() else { continue };
            let wt = prog.subst(w.ty, all);
            // (one on what is not a parameter, read from the header (Pred::hr): its subject's regions as written, of the
            // head's lifetimes, and its own binder's a placeholder each (`where for<'a> &'a T: Foo<'static, T>`), as a
            // bound's binder is (nll/issue-54302-cases.rs))
            let (wtree, wscope) = match w.hr.as_deref() {
                Some((codes, binder)) => {
                    let v0 = self.rg.n;
                    let mut lts = hl.clone();
                    let mut scope = hscope.clone();
                    for l in binder {
                        let v = self.rg.var();
                        self.rg.univ.push((v, format!("{l}{HR_MARK}{}", w.tr)));
                        self.rg.hr.push((v, v0, sp, w.tr.clone()));
                        lts.push(v);
                        scope.push((l.clone(), v));
                    }
                    (self.rg.instantiate(prog, w.ty, Some(codes), &lts, &ptrees, &mut |me| me.var()), scope)
                }
                None => (self.rg.instantiate(prog, w.ty, None, &[], &ptrees, &mut |me| me.var()), hscope.clone()),
            };
            let Some(wtree) = wtree else { continue };
            let conc: Option<Vec<Ty>> = w.args.as_ref().map(|a| a.iter().map(|&x| prog.subst(x, all)).collect());
            self.rg_obligation(wt, &wtree, &w.raw, w.args.as_deref(), conc.as_deref(), &[], &ptrees, &wscope, sp, depth + 1);
        }
    }

    /// The bounds of an `impl Trait` result that bind lifetimes of their own (Rg::opaque_hr): obligations of its hidden
    /// type t (rg_obligation), each of those lifetimes a placeholder, as a call's bound makes them. An impl of t's that
    /// holds for some of them only (`impl MyTrait<&'static str> for Foo` of `-> impl for<'a> MyTrait<&'a str> { Foo }`)
    /// is "implementation of `MyTrait` is not general enough", reported at the value returned (sp)
    pub(crate) fn rg_opaque_obligations(&mut self, t: Ty, sp: Sp) {
        let prog = self.prog;
        let bs = std::mem::take(&mut self.rg.opaque_hr);
        if prog.has_param(t) || prog.holds_placeholder(t, 0) || holds_closure(prog, t, 0) {
            return;
        }
        // (a result whose tree the signature does not give (`-> impl for<'a> Tr<'a> + 'b`): one of its own, which the
        // values returned flow to (rg_ret))
        let tree = match self.rg.ret.clone() {
            Some(tr) => tr,
            None if count(prog, t, 0) == Some(0) => vec![],
            None => match self.rg.fresh(prog, t) {
                Some(tr) => {
                    self.rg.ret = Some(tr.clone());
                    tr
                }
                None => return,
            },
        };
        let scope: Vec<(String, u32)> = self.rg.lt_names.iter().cloned().zip(self.rg.lts.iter().copied()).collect();
        for b in &bs {
            let Some(mut pr) = crate::traits::preds_of(prog, t, &[b.as_str()], &[]).pop() else { continue };
            // (arguments with a tuple in them, which pred_of leaves for `Fn(..)` sugar)
            if pr.args.is_none() && b.find('<').is_some_and(|i| b.find('(').is_some_and(|j| j > i)) {
                pr.args = crate::ast_summary::bound_args(b).and_then(|(_, a)| a.iter().map(|x| prog.resolve_g(x, &[]).ok()).collect());
            }
            if pr.args.as_ref().is_some_and(|a| a.iter().any(|&x| prog.has_param(x) || prog.holds_placeholder(x, 0))) {
                continue;
            }
            self.rg_obligation(t, &tree, b, pr.args.as_deref(), pr.args.as_deref(), &[], &[], &scope, sp, 0);
        }
    }

    /// The associated type bindings of an `impl Trait` result (Rg::opaque_binds), against the one impl of the
    /// binding's trait whose self type the hidden type t is: the impl's lifetimes are the regions of t's tree where
    /// its self type has them (proj_split), and its value of those is the value written, region for region
    /// (`-> impl Iterator<Item = &'static u8> + 'x` of a `W<'x>` whose impl says `type Item = &'a u8`: 'x must
    /// outlive 'static). A value of a different type is E0271 of the type check; an impl the summaries keep no
    /// regions of, or one of several that fit, is not followed
    pub(crate) fn rg_opaque_bindings(&mut self, t: Ty) {
        let prog = self.prog;
        let binds = std::mem::take(&mut self.rg.opaque_binds);
        if prog.has_param(t) || prog.holds_placeholder(t, 0) || holds_closure(prog, t, 0) {
            return;
        }
        let Some(tree) = self.rg.fresh(prog, t).filter(|tr| !tr.is_empty() && count(prog, t, 0) == Some(tr.len())) else { return };
        let (mut eqs, mut outs) = (vec![], vec![]);
        for (tr_name, name, val) in &binds {
            let mut found = None;
            let mut several = false;
            for (i, a) in prog.assocs.iter().enumerate() {
                if a.name != *name || a.ngat != 0 || a.trait_name.rsplit("::").next() != Some(tr_name.as_str()) {
                    continue;
                }
                let mut sol = vec![None; a.ngen];
                if prog.match_ty(a.self_ty, t, &mut sol) {
                    several |= found.is_some();
                    found = Some((i as u32, sol));
                }
            }
            let (Some((ai, sol)), false) = (found, several) else { continue };
            let a = &prog.assocs[ai as usize];
            let Some(all) = sol.iter().copied().collect::<Option<Vec<Ty>>>() else { continue };
            let Ok(wty) = self.parse_ty(val) else { continue };
            if prog.subst(a.value, &all) != wty {
                continue;
            }
            let Some((vt, lts, targs)) = self.rg_impl_value(ai, &all, t, &tree) else { continue };
            // (what the impl's header declares of its type parameters, `T::Item: Foo + 'a`: their regions, or those of
            // the projection's value, outlive 'a (suggestions/lifetimes/trait-object-nested-in-impl-trait.rs))
            for (k, assoc, c) in prog.assoc_ty_outlives.get(&ai).into_iter().flatten() {
                let (k, c) = (*k as usize, *c);
                let y = if c == R_STATIC { STATIC } else if let Some(&y) = lts.get(c as usize) { y } else { continue };
                let (Some(&pt), Some(Some(ptr))) = (all.get(k), targs.get(k)) else { continue };
                let rs = match assoc {
                    None => ptr.clone(),
                    Some((name, traits)) => {
                        let ptr = ptr.clone();
                        let Some(rs) = self.rg_proj_value(name, traits, pt, &ptr) else { continue };
                        rs
                    }
                };
                outs.extend(rs.into_iter().map(|x| (x, y)));
            }
            let mut sl = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
            let mut written = vec![];
            sl.slots(val, false, &mut written);
            let fl = self.rg.lts.clone();
            let Some(wt) = self.rg.instantiate(prog, wty, Some(&written), &fl, &[], &mut |me| me.var()) else { continue };
            if vt.len() != wt.len() || count(prog, wty, 0) != Some(wt.len()) {
                continue;
            }
            if debug() {
                eprintln!("regionck: opaque binding {tr_name}::{name} of {}: tree {tree:?} value {vt:?} written {wt:?}", prog.tn(t));
            }
            eqs.extend(vt.into_iter().zip(wt));
        }
        if eqs.is_empty() && outs.is_empty() {
            return;
        }
        self.rg.opaque_eqs = eqs;
        self.rg.opaque_outs = outs;
        if self.rg.ret.as_ref().is_none_or(|r| r.is_empty()) {
            self.rg.ret = Some(tree);
        } else {
            self.rg.opaque_tree = Some(tree);
        }
    }

    /// The regions of associated type ai's value for the self type t of tree tree, which matches the impl's with its
    /// type parameters all: the value's tree, the impl's lifetimes (those t has where the impl's self type writes
    /// them, else fresh), and its type parameters' trees (t's parts, else fresh)
    fn rg_impl_value(&mut self, ai: u32, all: &[Ty], t: Ty, tree: &RT) -> Option<(RT, Vec<u32>, Vec<Option<RT>>)> {
        let prog = self.prog;
        let a = &prog.assocs[ai as usize];
        // (a value that names no region of its own keeps no codes (`type Item = T` of `impl<'a, T> Iterator for
        // Q<'a, T>`): its regions are its type arguments', and the self type's regions are none of its)
        let (codes, self_slots) = match prog.assoc_regions.get(&ai) {
            Some((c, s, _, _)) => (c.clone(), s.clone()),
            None if count(prog, a.value, 0) == Some(0) => (vec![], vec![R_STATIC; count(prog, a.self_ty, 0)?]),
            None => return None,
        };
        // (and the lifetimes its header's `T: 'a` names)
        let tyo = prog.assoc_ty_outlives.get(&ai).into_iter().flatten().map(|x| &x.2);
        let n = codes.iter().chain(&self_slots).chain(tyo).filter(|&&c| c < R_STATIC).map(|&c| c as usize + 1).max().unwrap_or(0);
        let mut found_l: Vec<Option<u32>> = vec![None; n];
        let mut found_t: Vec<Option<RT>> = vec![None; all.len()];
        // (the self type's codes as proj_impl reads them)
        let want = count(prog, a.self_ty, 0);
        let ss: Vec<u8> = self_slots.iter().copied().filter(|&c| c != R_FN).collect();
        let ss: Vec<u8> = if want == Some(ss.len()) { ss } else { ss.into_iter().filter(|&c| c != R_ELIDED_ADT).collect() };
        let (mut at, mut si) = (0, 0);
        if want != Some(ss.len()) {
            return None;
        }
        proj_split(prog, a.self_ty, t, tree, &mut at, &ss, &mut si, &mut found_l, &mut found_t, 0)?;
        let mut targs: Vec<Option<RT>> = vec![];
        for (k, &st) in all.iter().enumerate() {
            let tr = match found_t[k].take() {
                Some(tr) => Some(tr),
                None => self.rg.fresh(prog, st),
            };
            targs.push(tr);
        }
        let lts: Vec<u32> = found_l.into_iter().map(|v| v.unwrap_or_else(|| self.rg.var())).collect();
        let vt = self.rg.instantiate(prog, a.value, Some(&codes), &lts, &targs, &mut |me| me.var())?;
        Some((vt, lts, targs))
    }

    /// The regions of `<t as Tr>::name` for t of tree tree, Tr one of traits (any, where there are none): the value
    /// of the one impl's associated type of the name whose self type t matches (`&'a T` of `impl<'a, T> Iterator for
    /// Iter<'a, T>`, for `Iter<'s, Box<dyn Foo>>`: 's and the object's)
    fn rg_proj_value(&mut self, name: &str, traits: &[String], t: Ty, tree: &RT) -> Option<RT> {
        let prog = self.prog;
        if prog.has_param(t) || count(prog, t, 0) != Some(tree.len()) {
            return None;
        }
        let mut found = None;
        for (i, a) in prog.assocs.iter().enumerate() {
            if a.name != name || a.ngat != 0 || !traits.is_empty() && !traits.iter().any(|tr| a.trait_name.rsplit("::").next() == Some(tr.as_str())) {
                continue;
            }
            let mut sol = vec![None; a.ngen];
            if prog.match_ty(a.self_ty, t, &mut sol) && !matches!((a.self_ty, t), (Ty::Ref(m1, _), Ty::Ref(m2, _)) if m1 != m2) {
                if found.is_some() {
                    return None;
                }
                found = Some((i as u32, sol));
            }
        }
        let (ai, sol) = found?;
        let all = sol.into_iter().collect::<Option<Vec<Ty>>>()?;
        let vt = self.rg_impl_value(ai, &all, t, tree)?.0;
        (count(prog, prog.subst(prog.assocs[ai as usize].value, &all), 0) == Some(vt.len())).then_some(vt)
    }

    /// A path to an item of a trait on a type it writes (`<fn(&u8) as Foo>::ASSOC`, `<&'a u8 as Foo>::f()`): the
    /// type must implement the trait, an obligation as a call's bound makes (rg_obligation), of the regions the
    /// type writes (a fn pointer type's binder, a lifetime of the function's). Only a trait an impl of which has
    /// regions to relate (TraitDb::lt_traits), with no arguments, and a type that writes such regions
    pub(crate) fn rg_qpath_obligation(&mut self, e: &Expr) {
        let prog = self.prog;
        let Expr::Path(Some(q), p) = e else { return };
        if p.segs.len() < 2 || !self.rg.inst_args.is_empty() || self.inline_depth > 0 {
            return;
        }
        let tseg = &p.segs[p.segs.len() - 2];
        // (or one whose impls have a where clause under a binder of its own (`impl<T> RefFoo<T> for T where for<'a> &'a
        // T: Foo<'static, T>`): its regions are the binder's, whatever the type writes. Its type arguments then choose
        // the impl)
        let hr_body = || prog.tdb.clauses.get(&tseg.name).is_some_and(|cs| cs.iter().any(|c| c.body.iter().any(|w| w.hr.as_ref().is_some_and(|h| !h.1.is_empty()))));
        let writes = crate::regions::fn_ptr_ref(q, false, 0) || crate::regions::names_lt(q);
        // (or trait arguments that name lifetimes (`<u8 as Tr<&'s u8>>::f()` with `impl<T> Tr<&'static T> for u8`):
        // they are related to the head's, which may need 's to be 'static)
        let args_write = tseg.args.iter().any(|a| matches!(a, GArg::Lifetime(l) if l != "'_") || matches!(a, GArg::Ty(t) if crate::regions::names_lt(t)));
        if !prog.tdb.lt_traits.contains(&tseg.name) || !(tseg.args.is_empty() && writes || hr_body() || args_write) {
            return;
        }
        let mut targs = vec![];
        for a in &tseg.args {
            let GArg::Ty(x) = a else { return };
            let Ok(x) = self.parse_ty(x) else { return };
            targs.push(x);
        }
        let Ok(t) = self.parse_ty(q) else { return };
        if prog.has_param(t) || prog.holds_placeholder(t, 0) {
            return;
        }
        if !self.rg.on && self.rg.eligible {
            self.rg_late_on();
        }
        if !self.rg_on() {
            return;
        }
        let Some(tree) = self.rg_ann_tree(q, t) else { return };
        let scope: Vec<(String, u32)> = self.rg.lt_names.iter().cloned().zip(self.rg.lts.iter().copied()).collect();
        let sp = super::borrowck::pos(e);
        // (the trait path as written, whose arguments' regions are related to the impl head's)
        let (b, ga): (&str, Option<&[Ty]>) = if tseg.args.is_empty() || tseg.text.is_empty() { (&tseg.name, None) } else { (&tseg.text, Some(&targs)) };
        self.rg_obligation(t, &tree, b, ga, Some(&targs), &[], &[], &scope, sp, 0);
    }

    /// A method call of an impl of trait tr whose where clauses are under binders of their own (Pred::hr): the impl's
    /// obligation of the receiver's type (or what it points to, for `&self`), as a qualified path's makes it
    /// (rg_qpath_obligation): `x.go()` with `impl<'s, T> Outer for &'s T where for<'a> (&'a (), Self): Need` and only
    /// `impl<U> Need for (&'static (), U)` is not general enough
    pub(crate) fn rg_method_impl_obligation(&mut self, recv: &Expr, tr: &str, sp: Sp) {
        let prog = self.prog;
        if !self.rg_on() || !self.rg.inst_args.is_empty() {
            return;
        }
        let Some((mut t, mut tree)) = self.rt_expr(recv) else { return };
        // (the self type the impl selects: the receiver's, or through its references)
        for _ in 0..3 {
            if prog.has_param(t) || prog.holds_placeholder(t, 0) {
                return;
            }
            if prog.tdb.select(prog, t, tr, None).is_some() {
                break;
            }
            match t {
                Ty::Ref(_, i) if !tree.is_empty() => {
                    t = *i;
                    tree = tree[1..].to_vec();
                }
                _ => return,
            }
        }
        let scope: Vec<(String, u32)> = self.rg.lt_names.iter().cloned().zip(self.rg.lts.iter().copied()).collect();
        self.rg_obligation(t, &tree, tr, None, None, &[], &[], &scope, sp, 0);
    }

    /// The region codes of a `let`'s annotation against the function's lifetimes, with those of an alias of a fn
    /// pointer type it writes without lifetimes (`let _: &mut F2 = a;`, `let y: B = x;`) spliced in
    pub(crate) fn rg_ann_codes(&self, ann: &PTy) -> Vec<u8> {
        let prog = self.prog;
        let mut s = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
        let mut codes = vec![];
        s.slots(ann, false, &mut codes);
        if !prog.alias_rcodes.is_empty() {
            if let Ok(ts) = crate::ast_types::tysyn(ann, None) {
                let (mut pos, mut out) = (0, vec![]);
                if prog.splice_alias_codes(&ts, Some(&codes), &mut pos, &mut out, &[], false, 0) && pos == codes.len() {
                    return out;
                }
            }
        }
        codes
    }

    /// The tree of a value of type t written as ann (the annotation of a `let`): the regions it writes, fresh ones for
    /// a hole (`_`) and for what it elides; through tuples element by element
    fn rg_ann_tree(&mut self, ann: &PTy, t: Ty) -> Option<RT> {
        let prog = self.prog;
        match (ann, t) {
            (PTy::Infer, _) => self.rg.fresh(prog, t),
            (PTy::Tuple(es), Ty::Struct(sid)) if prog.is_tuple(sid) && prog.structs[sid as usize].args.len() == es.len() => {
                let args = prog.structs[sid as usize].args.clone();
                let mut out = vec![];
                for (e, a) in es.iter().zip(args) {
                    out.extend(self.rg_ann_tree(e, a)?);
                }
                Some(out)
            }
            _ => {
                let codes = self.rg_ann_codes(ann);
                let lts = self.rg.lts.clone();
                self.rg.dyn_infer = true;
                let tree = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var());
                self.rg.dyn_infer = false;
                tree.or_else(|| self.rg_proj_ann(ann, t)).or_else(|| self.rg_hr_proj_ann(ann, t))
            }
        }
    }

    /// The type arguments a path's segment or a method call writes are well formed (`None::<Static<T>>`,
    /// `r.use_ty::<Static<T>>()`)
    pub(crate) fn rg_targs_wf(&mut self, args: &[GArg], sp: Sp) {
        let prog = self.prog;
        for a in args {
            let GArg::Ty(pt) = a else { continue };
            if crate::ast_summary::has_infer(pt) {
                continue;
            }
            let Ok(t) = self.parse_ty(pt) else { continue };
            // (only a type with a struct or an enum that bounds a type parameter by 'static, or a reference to a
            // placeholder's type where every parameter's type is followed (`wf::<&'x T>()`: T: 'x,
            // regions/regions-implied-bounds-projection-gap-1.rs): other requirements (`None::<&'a A>`'s A: 'a)
            // may hold by what a parameter's projection implies, which is not followed
            // (implied-bounds/normalization.rs))
            if !has_static_bound_adt(prog, t, 0) && (self.rg.implied_partial || !refs_placeholder(prog, t, false, 0)) {
                continue;
            }
            let mut s = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
            let mut codes = vec![];
            s.slots(pt, false, &mut codes);
            let lts = self.rg.lts.clone();
            if let Some(tree) = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var()) {
                self.rg.wf(prog, t, &tree, sp);
            }
        }
    }

    /// `let x: ann;` (`let _: ann;`): the annotation's type is well formed; x's tree is of it
    pub(crate) fn rg_let_uninit(&mut self, name: Option<&str>, ann: &PTy, sp: Sp) {
        // (or a projection whose associated type's value names lifetimes, as for a `let` with an initializer:
        // `let x: <() as Foo>::Out; x = r;` with `type Out = &'static u32`)
        let proj = matches!(ann, PTy::Path(Some(_), _)) && !self.prog.assoc_regions.is_empty();
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && (crate::regions::mentions_static(ann) || proj) {
            self.rg_late_on();
        }
        if !self.rg_on() {
            return;
        }
        let Ok(t) = self.parse_ty(ann) else { return };
        let prog = self.prog;
        let codes = self.rg_ann_codes(ann);
        let lts = self.rg.lts.clone();
        self.rg.dyn_infer = true;
        let tree = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var());
        self.rg.dyn_infer = false;
        let tree = if proj { self.rg_proj_ann(ann, t).or(tree) } else { tree };
        // (a projection anywhere in the annotation: `let _x: Option<<&'a () as Visitor<'d>>::Value>;`)
        self.rg_proj_wf(ann, sp);
        let Some(tree) = tree else { return };
        self.rg.wf(prog, t, &tree, sp);
        if let Some((loc, _)) = name.and_then(|n| self.lookup(n)) {
            self.rg.locals.insert(loc, tree);
        }
    }

    /// `a == b` (and the other comparisons): both are of one type (`PartialEq<Self>`), each flows into it (so its
    /// invariant parts are the same: `*mut &'a i32 == *mut &'b i32` needs 'a == 'b)
    pub(crate) fn rg_cmp(&mut self, a: &Expr, b: &Expr, e: &Expr) {
        // (a literal on either side: a number, a string, of no region to relate)
        if !self.rg_on() || matches!(strip(a), Expr::Lit(..)) || matches!(strip(b), Expr::Lit(..)) {
            return;
        }
        let (Some((at, atr)), Some((bt, btr))) = (self.rt_expr(a), self.rt_expr(b)) else { return };
        let prog = self.prog;
        if at != bt || atr.is_empty() {
            return;
        }
        let Some(tree) = self.rg.fresh(prog, at) else { return };
        let sp = Some(epos(e)).filter(|s| s.line != 0).unwrap_or_else(|| epos(a));
        self.rg.relate(prog, at, &atr, &tree, sp);
        self.rg.relate(prog, bt, &btr, &tree, sp);
    }

    /// `place = value;`
    pub(crate) fn rg_assign(&mut self, place: &Expr, value: &Expr) {
        // (a static assigned (`BAR = &n;`): every region of its type is 'static)
        // (a static first, then not a local of its name: the scopes are looked up for the rare static only)
        let stat = match strip(place) {
            Expr::Path(None, p) if p.segs.len() == 1 && (self.rg.on || self.rg.eligible) => self
                .prog
                .const_index
                .get(&p.segs[0].name)
                .map(|&ci| &self.prog.consts[ci as usize])
                .filter(|c| c.stat.is_some())
                .map(|c| c.ty)
                .filter(|_| self.lookup(&p.segs[0].name).is_none()),
            _ => None,
        };
        let stat = stat.and_then(|t| Some((t, count(self.prog, t, 0)?))).filter(|&(_, n)| n > 0);
        if stat.is_some() && !self.rg.on && self.rg.eligible && self.inline_depth == 0 {
            self.rg_late_on();
        }
        if !self.rg_on() {
            return;
        }
        if let Some((t, n)) = stat {
            let Some((vt, vtr)) = self.rt_expr(value) else { return };
            let prog = self.prog;
            self.rg.flow(prog, vt, t, &vtr, &vec![STATIC; n], super::borrowck::pos(value));
            return;
        }
        let (Some((t, ptr, _)), Some((vt, vtr))) = (self.rt_place(place), self.rt_expr(value)) else { return };
        let prog = self.prog;
        // For a write through a destructured ref mut parameter, it was the
        // binding that required an invariant lifetime for the referent.
        let binding = if !self.rg.ref_mut_params.is_empty()
            && let Expr::Unary(op, target, _) = strip(place) && op == "*"
            && let Expr::Path(None, path) = strip(target) && path.segs.len() == 1
            && let Some((loc, _)) = self.lookup(&path.segs[0].name)
        {
            self.rg.ref_mut_params.iter().find(|p| p.0 == loc).map(|p| p.1)
        } else { None };
        self.rg.flow(prog, vt, t, &vtr, &ptr, binding.unwrap_or_else(|| super::borrowck::pos(value)));
    }

    /// The value e is returned
    pub(crate) fn rg_ret(&mut self, e: &Expr) {
        self.rg_ret_at(e, None);
    }

    /// rg_ret, with the position its errors are reported at when it is not e's own: a `match` arm's after the first,
    /// whose value is coerced to the match's type, is reported at the match as rustc does (its blame prefers the
    /// return of the match's value over that coercion). Not an arm that makes its value (a block, an `if`, a
    /// constructor's call): rustc reports those inside
    fn rg_ret_at(&mut self, e: &Expr, at: Option<Sp>) {
        if !self.rg_on() {
            return;
        }
        match e {
            Expr::Paren(x) => return self.rg_ret_at(x, at),
            Expr::Block(None, _, b) => {
                if let Some(Stmt::Expr(t, false)) = b.stmts.last() {
                    self.rg_ret_at(t, at);
                }
                return;
            }
            Expr::If(_, b, els) => {
                if let Some(Stmt::Expr(t, false)) = b.stmts.last() {
                    self.rg_ret_at(t, at);
                }
                if let Some(x) = els {
                    self.rg_ret_at(x, at);
                }
                return;
            }
            Expr::Match(_, arms) => {
                if let Some(&m2) = self.rg.alias.get(&(e as *const Expr as usize)) {
                    return self.rg_ret_at(m2, at);
                }
                let made = |b: &Expr| match super::strip_paren(b) {
                    Expr::Block(..) | Expr::If(..) | Expr::Match(..) | Expr::Struct(..) | Expr::Tuple(..) | Expr::Array(..) => true,
                    Expr::Call(f, _) => matches!(&**f, Expr::Path(_, p) if p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_uppercase()))),
                    _ => false,
                };
                let sp = super::borrowck::pos(e);
                for (i, a) in arms.iter().enumerate() {
                    let at = at.or((i > 0 && sp.line != 0 && !made(&a.body)).then_some(sp));
                    self.rg_ret_at(&a.body, at);
                }
                return;
            }
            _ => {}
        }
        let Some(rt) = self.rg.ret.clone() else { return };
        let Some((et, tr)) = self.rt_expr(e) else { return };
        let (prog, t) = (self.prog, self.ret);
        let sp = at.unwrap_or_else(|| super::borrowck::pos(e));
        // (a result with no regions: nothing escapes through it; the span may be a call's in it)
        if sp.line != 0 && !rt.is_empty() {
            self.rg.ret_sps.push(sp);
        }
        let e0 = self.rg.edges.len();
        self.rg_constrain_dyn_local(e, t, sp);
        // (an `async fn`'s body's result, its `impl Trait` hidden type: at the fn's body (Rg::opaque_at))
        let fsp = self.rg.opaque_at.unwrap_or(sp);
        if self.rg.erased_future && rt.is_empty() && !tr.is_empty()
            && let Ty::Struct(id) = et
            && prog.structs[prog.base_of(id) as usize].name == "Pin"
            && matches!(prog.structs[id as usize].args.first(), Some(Ty::Box(Ty::Dyn(_))))
        {
            if self.rg.members.is_empty() {
                self.rg.member_choices = self.rg.univ.iter().filter(|u| u.1.starts_with('\'')).map(|u| u.0).collect();
                self.rg.member_choices.push(STATIC);
                self.rg.members = (0..tr.len()).map(|_| self.rg.var()).collect();
            }
            let members = self.rg.members.clone();
            self.rg.flow(prog, et, et, &tr, &members, fsp);
        }
        self.rg.flow(prog, et, t, &tr, &rt, fsp);
        for k in 0..self.rg.opaque_lt_r.len() {
            let a = self.rg.opaque_lt_r[k];
            for &r in &rt {
                self.rg.edge(r, a, fsp);
            }
        }
        if !self.rg.opaque_eqs.is_empty() || !self.rg.opaque_outs.is_empty() {
            if let Some(ot) = self.rg.opaque_tree.clone() {
                self.rg.flow(prog, et, t, &tr, &ot, fsp);
                // (the hidden type outlives the result's `+ 'x` as well: a binding equal to 'y needs 'y: 'x)
                for k in 0..self.rg.opaque_lt_r.len() {
                    let a = self.rg.opaque_lt_r[k];
                    for &r in &ot {
                        self.rg.edge(r, a, fsp);
                    }
                }
            }
            for (x, y) in self.rg.opaque_eqs.clone() {
                self.rg.edge(x, y, fsp);
                self.rg.edge(y, x, fsp);
            }
            for (x, y) in self.rg.opaque_outs.clone() {
                self.rg.edge(x, y, fsp);
            }
        }
        let e1 = self.rg.edges.len();
        if e1 > e0 {
            self.rg.ret_edges.push((e0, e1));
        }
    }

    pub(super) fn rg_named_dyn_region(&self, name: &str) -> Option<u32> {
        match name {
            "'static" => Some(STATIC),
            "'_" => None,
            _ => self.rg.lt_names.iter().position(|l| l == name).and_then(|i| self.rg.lts.get(i).copied()),
        }
    }

    fn rg_dyn_inferred_slot(&mut self, loc: Loc, slot: usize) -> u32 {
        if let Some(&(_, _, region)) = self.rg.dyn_lifetimes.iter().find(|&&(bound, pos, _)| bound == loc && pos == slot) {
            return region;
        }
        let region = self.rg.var();
        self.rg.dyn_lifetimes.push((loc, slot, region));
        region
    }

    pub(super) fn rg_dyn_coercion_bounds(&mut self, bounds: &[(super::DynBoundRegion, super::DynBoundRegion)], loc: Option<Loc>, desired: &[&str], sp: Sp) {
        use super::DynBoundRegion;
        if bounds.is_empty() || !self.rg_on() { return; }
        let mut implicit = Vec::new();
        let mut resolve = |cx: &mut Self, region| {
            match region {
                DynBoundRegion::Known(region) => return region,
                DynBoundRegion::Slot(slot) => {
                    if let Some(loc) = loc { return cx.rg_dyn_inferred_slot(loc, slot); }
                    if let Some(region) = desired.get(slot).and_then(|name| cx.rg_named_dyn_region(name)) { return region; }
                }
                DynBoundRegion::Hidden(_) => {}
            }
            if let Some(&(_, r)) = implicit.iter().find(|&&(other, _)| other == region) { return r; }
            let r = cx.rg.var();
            implicit.push((region, r));
            r
        };
        for &(long, short) in bounds {
            let a = resolve(self, long);
            let b = resolve(self, short);
            self.rg.edge(a, b, sp);
        }
    }

    /// An annotation or return type constrains the same trait argument region
    /// that a generic call uses. The object bound's region is tracked separately.
    fn rg_constrain_dyn_local(&mut self, e: &Expr, want: Ty, sp: Sp) {
        if self.rg.dyn_inference_groups.is_empty() { return; }
        if let Ty::Struct(dest) = want && !self.rg.dyn_tuples.is_empty() && self.prog.is_tuple(dest)
            && let Some(Ty::Struct(got)) = self.peek(e)
        {
            self.inferred_dyn_tuple_matches(e, got, dest, sp);
            return;
        }
        let Some((loc, ty)) = self.dyn_input(e) else { return };
        self.rg_constrain_dyn_origin(loc, ty, want, sp);
    }

    pub(super) fn rg_constrain_dyn_origin(&mut self, loc: Loc, ty: Ty, want: Ty, sp: Sp) {
        let Some(groups) = self.dyn_inference_groups(loc).map(<[_]>::to_vec) else { return };
        let Some((expected, _)) = super::dyn_lifetime_texts(self.prog, want, ty) else { return };
        let Some((_, args)) = super::dyn_type_arguments(expected) else { return };
        for (position, name, _) in super::dyn_argument_regions(&args, &args) {
            let Some(slot) = groups.get(position).copied().flatten() else { continue };
            let Some(named) = self.rg_named_dyn_region(name) else { continue };
            let actual = self.rg_dyn_inferred_slot(loc, slot);
            self.rg.edge(named, actual, sp);
            self.rg.edge(actual, named, sp);
        }
    }

    /// For a dyn binding to a shared primitive reference, From<&'a str>
    /// and Into<&'static str> can only both use identity conversion if
    /// the trait lifetime outlives 'static.
    fn dyn_conversion_regions(&mut self, sig: &crate::program::FnSig, args: &[GArg], lts: &[u32]) {
        let Some(rs) = &sig.regions else { return };
        for (arg, (_, bounds)) in args.iter().filter(|a| matches!(a, GArg::Ty(_))).zip(&sig.generics) {
            let GArg::Ty(PTy::Dyn(bs)) = arg else { continue };
            for b in bs {
                let crate::parse::Bound::Trait(_, p) = b else { continue };
                let Some(tr) = p.segs.last() else { continue };
                for binding in &tr.args {
                    let GArg::Bind(member, PTy::Ref(_, false, inner)) = binding else { continue };
                    let Ok(pointee) = crate::ast_types::tysyn(inner, None) else { continue };
                    if !matches!(pointee, crate::types::TySyn::Str | crate::types::TySyn::Prim(_)) { continue; }
                    let Some(reqs) = self.prog.assoc_bounds_of(&tr.name, member) else { continue };
                    let mut from = false;
                    let mut into_static = false;
                    for req in reqs {
                        let Some((name, args)) = crate::ast_summary::bound_args(req) else { continue };
                        if !matches!(args.as_slice(), [crate::types::TySyn::Ref(false, t)] if **t == pointee) { continue; }
                        if self.prog.user_traits.contains(&name) { continue; }
                        from |= name == "From" && req.contains('\'') && !req.contains("'static");
                        into_static |= name == "Into" && req.contains("'static");
                    }
                    if !from || !into_static { continue; }
                    for bound in bounds.iter().filter(|b| bound_trait(b) == tr.name) {
                        let [name] = &bound_lts(bound)[..] else { continue };
                        if let Some(i) = rs.lts.iter().position(|l| l == name) && let Some(&lt) = lts.get(i) {
                            self.rg.edge(lt, STATIC, p.pos);
                        }
                    }
                }
            }
        }
    }

    /// In `T::take(&v)` with `take<'x>(_: &'x Self::Item<'x>)`, using
    /// `T: Family<Item<'a> = [u8]>` to normalize the pointee fixes the
    /// input borrow to 'a, even though the slice has no regions left.
    pub(crate) fn rg_bound_projection_inputs(&mut self, id: u32, owner: &str, args: &[&Expr]) {
        let sig = &self.prog.sigs[id as usize];
        let (Some(tr), Some(rs)) = (&sig.trait_of, &sig.regions) else { return };
        let Some(caller) = self.prog.sigs.get(self.rg.base as usize) else { return };
        let Some((_, bounds)) = caller.generics.iter().find(|(n, _)| n == owner) else { return };
        for ((ty, slots), arg) in sig.params.iter().zip(&rs.slots).zip(args) {
            let (Ty::Ref(_, Ty::Assoc(proj)), [borrow, input]) = (ty, slots.as_slice()) else { continue };
            if borrow != input || *borrow as usize >= rs.lts.len() || proj.base != Ty::Param(0) { continue; }
            let (member, _) = crate::ast_types::split_trait_assoc(&proj.name);
            let mut bindings = bounds.iter().filter_map(|bound| {
                if !bound.contains('=') || bound.split('<').next()?.trim() != tr { return None; }
                let tokens = crate::parse::tokenize(bound).ok()?;
                let binding = tokens.windows(5).find(|w| w[0].text == member && w[1].text == "<"
                    && w[2].text.starts_with('\'') && w[3].text == ">" && w[4].text == "=")?;
                let lt = &binding[2].text;
                if lt == "'static" { return Some(STATIC); }
                let i = self.rg.lt_names.iter().position(|l| l == lt)?;
                self.rg.lts.get(i).copied()
            });
            if let Some(region) = bindings.next() && bindings.next().is_none()
                && let Some((Ty::Ref(..), tree)) = self.rt_expr(arg)
                && let Some(&r) = tree.first()
            {
                self.rg.edge(r, region, super::borrowck::pos(arg));
            }
        }
    }

    /// Relate the lifetime arguments of a trait object to the regions used in
    /// the callee's result. The ordinary object tree holds its bound, not its trait arguments.
    fn dyn_result_inputs(&mut self, sig: &crate::program::FnSig, args: &[&Expr], skip: usize, trees: &[(Option<(Option<Ty>, RT)>, Sp)], lts: &[u32]) {
        let Some(rs) = sig.regions.as_deref() else { return };
        let Some(result) = rs.slots.last() else { return };
        for (i, &arg) in args.iter().enumerate() {
            let index = i + skip;
            if !rs.slots.get(index).is_some_and(|p| p.contains(&R_DYN_ARGS)) { continue; }
            let local = self.dyn_input(arg);
            let tree = trees[index].0.as_ref();
            let Some(ty) = local.map(|l| l.1).or_else(|| tree.and_then(|t| t.0)).or_else(|| self.peek(arg)) else { continue };
            let formal = sig.params[index];
            let ty = match (formal, ty) { (Ty::Ref(false, _), Ty::Ref(true, t)) => Ty::Ref(false, t), _ => ty };
            let Some((pat, actual)) = super::dyn_lifetime_texts(self.prog, formal, ty) else { continue };
            let Some((tr, pattern)) = super::dyn_type_arguments(pat) else { continue };
            let Some((other, values)) = super::dyn_type_arguments(actual) else { continue };
            if tr != other { continue; }
            let arguments = super::dyn_argument_regions(&pattern, &values);
            for &(pos, name, given) in &arguments {
                let Some(code) = rs.lts.iter().position(|l| l == name) else { continue };
                // A shared input lifetime constrains fresh object locals across calls, even when
                // the call returns unit. The same region variable is cached for each origin.
                let code_u8 = code as u8;
                let reused = arguments.iter().filter(|&&(_, candidate, _)| candidate == name).count() > 1
                    || rs.slots.iter().take(sig.params.len()).enumerate().any(|(other, slots)| other != index && slots.contains(&code_u8));
                let bounded = rs.outlives.iter().any(|&(a, b)| a == code_u8 || b == code_u8);
                let loc = local.map(|l| l.0);
                let groups = loc.and_then(|l| self.dyn_inference_groups(l));
                if !result.contains(&code_u8) && !reused && !bounded && groups.is_none() { continue; }
                let inferred = groups.is_some();
                let pos = groups.and_then(|g| g.get(pos)).copied().flatten().unwrap_or(pos);
                let fixed = match given {
                    "'static" => Some(STATIC),
                    "'_" => None,
                    name => self.rg.lt_names.iter().position(|l| l == name).and_then(|k| self.rg.lts.get(k).copied()),
                };
                let cached = loc.and_then(|loc| self.rg.dyn_lifetimes.iter().find(|&&(l, p, _)| l == loc && p == pos).map(|x| x.2));
                let actual = fixed.or(cached).unwrap_or_else(|| {
                    let v = self.rg.var();
                    if !inferred {
                        self.rg.univ.push((v, "'_".into()));
                        // Only a reference origin ties the unnamed trait argument to its
                        // outer borrow. A box's first slot is its object bound, often static.
                        let ref_origin = loc.is_none_or(|l| self.scopes.iter().flatten().any(|&(_, bound, t)| bound == l && matches!(t, Ty::Ref(..))));
                        let outer = loc.and_then(|l| self.rg.locals.get(&l)).and_then(|rt| rt.first()).or_else(|| tree.and_then(|t| t.1.first()));
                        if ref_origin && matches!(ty, Ty::Ref(..)) && let Some(&outer) = outer {
                            self.rg.known.push((v, outer));
                        }
                    }
                    if let Some(l) = loc { self.rg.dyn_lifetimes.push((l, pos, v)); }
                    v
                });
                self.rg.edge(lts[code], actual, trees[index].1);
                self.rg.edge(actual, lts[code], trees[index].1);
            }
        }
    }

    /// A callback can write a borrow of a capture through an argument.
    /// In F: FnOnce(S, T), T = &mut &'a U, this requires the capture to
    /// outlive 'a. The closure body alone cannot know which lifetime the
    /// caller chose for T.
    fn callback_writes(rg: &mut RgSt, prog: &Program, sig: &crate::program::FnSig, sol: &[Option<Ty>],
        targs: &[Option<RT>], param: Ty, expr: &Expr)
    {
        use crate::parse::Pat;
        use crate::types::TySyn;
        let Ty::Param(k) = param else { return };
        let Expr::Closure(false, inputs, _, body, _) = expr else { return };
        let Some((Ty::Struct(sid), tree)) = rg.calls.get(&(expr as *const Expr as usize)) else { return };
        let Some((fields, moved)) = captures(prog, *sid) else { return };
        let Some(cd) = prog.closure_of_struct.get(&prog.base_of(*sid)).and_then(|id| prog.closures.get(id)) else { return };
        let Some((_, bs)) = sig.generics.get(k as usize) else { return };
        let Some((_, types, _)) = bs.iter().find_map(|b| crate::ast_summary::parse_fn_bound(b)) else { return };
        if inputs.len() != types.len() { return; }
        let mut edges = Vec::new();
        let mut store = |e: &Expr| {
            let Expr::Assign(dst, value, _) = strip(e) else { return };
            let Expr::Unary(op, slot, _) = strip(dst) else { return };
            if op != "*" { return; }
            let Expr::Path(None, p) = strip(slot) else { return };
            let Some(i) = inputs.iter().position(|(pat, _)|
                matches!(pat, Pat::Ident(false, _, n, None) if super::ident_of(p) == Some(n.as_str()))) else { return };
            let TySyn::Named(name) = &types[i] else { return };
            let Some(j) = sig.generics.iter().position(|g| g.0 == *name) else { return };
            if !matches!(sol.get(j), Some(Some(Ty::Ref(true, Ty::Ref(..))))) { return; }
            let Some(&dest) = targs.get(j).and_then(|t| t.as_ref()?.get(1)) else { return };
            let Expr::Ref(_, value) = strip(value) else { return };
            let Expr::Path(None, p) = strip(value) else { return };
            let Some(index) = cd.captures.iter().position(|n| super::ident_of(p) == Some(n.as_str())) else { return };
            let mut offset = 0;
            for (idx, &field) in fields.iter().enumerate() {
                let by_ref = !moved.get(idx).copied().unwrap_or(false) && matches!(field, Ty::Ptr(..));
                if idx == index {
                    if by_ref && let Some(&source) = tree.get(offset) {
                        edges.push((source, dest, super::borrowck::pos(value)));
                    }
                    break;
                }
                let Some(size) = count(prog, field, 0) else { return };
                offset += size + usize::from(by_ref);
            }
        };
        match strip(body) {
            Expr::Block(_, _, block) => for stmt in &block.stmts {
                match stmt {
                    Stmt::Expr(e, _) => store(e),
                    Stmt::Let(..) => break,
                    _ => {}
                }
            },
            e => store(e),
        }
        for (source, dest, pos) in edges { rg.edge(source, dest, pos); }
    }

    /// A call of id (generic signature sig0, type arguments sol, instance's parameter types params) with these
    /// arguments (the receiver's tree is rg.recv): relate the arguments to the parameters, and keep the result's tree
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rg_call(&mut self, id: u32, sol: &[Option<Ty>], turbofish: Option<&[GArg]>, args: &[&Expr], params: &[Ty], ret: Ty, recv: Option<(RT, Sp)>, has_recv: bool, sp: Sp) {
        if !self.rg_on() {
            return;
        }
        let recv_info = recv.as_ref().map(|r| r.1);
        // (a call whose span is not known: at its first argument)
        let sp = if sp.line == 0 { recv_info.into_iter().chain(args.first().map(|a| super::borrowck::pos(a))).find(|s| s.line != 0).unwrap_or(sp) } else { sp };
        self.rg.last_call = None;
        let prog = self.prog;
        let sig0 = &prog.sigs[id as usize];
        // (a generic function's instance calling the method of an impl that writes lifetimes in its trait
        // (`impl Trait<'static> for ()`): the generic body called the trait's method under its own bounds
        // (`(): Trait<'a>`), with the trait's signature, not the impl's. Not followed)
        // (only where the trait's declaration of the method names the trait's own lifetimes, which the impl sets and a
        // bound may set otherwise; a trait's `fn take(x: &'static u8)` is the impl's too: `S::take(x)` is followed)
        let decl_names_trait_lts = || {
            let tr = sig0.impl_trait.as_deref()?;
            let name = prog.names[id as usize].rsplit("::").next()?;
            let tail = format!("::{tr}");
            let decls = prog.traits.get(tr).or_else(|| prog.traits.iter().find(|(k, _)| k.ends_with(&tail)).map(|(_, v)| v))?;
            let d = decls.iter().copied().find(|&d| prog.names[d as usize].rsplit("::").next() == Some(name))?;
            let r = prog.sigs[d as usize].regions.as_deref()?;
            Some(r.slots.iter().flatten().any(|&c| c < r.outer))
        };
        if !self.rg.inst_args.is_empty() && sig0.impl_trait.is_some() && decl_names_trait_lts().unwrap_or(false) {
            self.rg.missed.push("trait impl");
            return;
        }
        let rs = sig0.regions.clone();
        let codes = |i: usize| rs.as_deref().map(|r| r.slots.get(i).map(|c| c.as_slice()).unwrap_or(&[]));
        // (the prelude writes no lifetimes: what its results borrow is not known from elision. A closure's call
        // elides as a fn)
        let prelude = prog.item_of.get(id as usize).copied().flatten().is_none_or(|i| i >= prog.prelude_from) && !prog.closures.contains_key(&id);
        // (a closure passed where a fn pointer type binds the region of a parameter it annotates with one of the
        // function's lifetimes (`want(|_: &'static u32| {})` with `fn want(f: fn(&u32))`): as in a `let`
        // (rg_closure_fnptr). Without a summary, every region of the type is one it binds)
        let mut clo_fnptr: Vec<(&Expr, Vec<Vec<u8>>, Vec<Vec<u8>>, Vec<Ty>)> = vec![];
        for (i, &pt) in sig0.params.iter().enumerate() {
            let Ty::Fn(ft) = pt else { continue };
            let Some(c) = i.checked_sub(has_recv as usize).and_then(|j| args.get(j)).map(|a| super::strip_paren(a)) else { continue };
            let Expr::Closure(_, inputs, ..) = c else { continue };
            if inputs.len() != ft.params.len() || !inputs.iter().any(|(_, x)| x.as_ref().is_some_and(crate::regions::names_lt)) {
                continue;
            }
            let Some(ns) = ft.params.iter().map(|&t| count(prog, t, 0)).collect::<Option<Vec<usize>>>() else { continue };
            // (the marks of paths written with no lifetime stand for no region where their types have none (`&S`))
            let (all, raw): (Vec<u8>, Vec<u8>) = match codes(i).map(|c| c.iter().copied().filter(|&x| x != R_ELIDED_ADT).collect::<Vec<u8>>()) {
                None => (vec![CLO_P; ns.iter().sum()], vec![R_BOUND; ns.iter().sum()]),
                Some(c) if c.first() == Some(&R_FN) && Some(c.len() - 1) == count(prog, ft.ret, 0).map(|r| r + ns.iter().sum::<usize>()) => {
                    (c[1..].iter().map(|&x| if is_bound_code(x) { CLO_P } else { CLO_E }).collect(), c[1..].to_vec())
                }
                Some(_) => continue,
            };
            let mut per = vec![];
            let mut per_raw = vec![];
            let mut at = 0;
            for &n in &ns {
                per.push(all[at..at + n].to_vec());
                per_raw.push(raw[at..at + n].to_vec());
                at += n;
            }
            // (with the regions the parameter's type names, the callee's lifetimes once instantiated below:
            // `want(x, |_: &'static u32| {})` with `fn want<'a>(_: &'a u32, _f: fn(&'a u32))`)
            clo_fnptr.push((c, per, per_raw, ft.params.clone()));
        }
        // (which parameters a fn item is passed to (`want(baz)`), by the parameter's index)
        let fn_item_args: Vec<bool> = (0..sig0.params.len())
            .map(|i| i.checked_sub(has_recv as usize).and_then(|j| args.get(j)).is_some_and(|a| self.fn_item(super::strip_paren(a)).is_some()))
            .collect();
        let rg = &mut self.rg;
        let mut lts: Vec<u32> = rs.as_deref().map(|r| r.lts.iter().map(|_| rg.var()).collect()).unwrap_or_default();
        rg.call_lts.extend(lts.iter().copied());
        // (the lifetimes the path writes on the impl's self type: `A::<'a>::new` with `impl<'a> A<'a>` is the impl's
        // `'a`. The self type's first slots are its lifetime parameters')
        // (a call in the arguments, one level deeper, leaves them: it is made before this call's check)
        let written = if rg.call_self.as_ref().is_some_and(|x| x.0 == rg.depth && x.1 == id) { rg.call_self.take() } else { None };
        if let (Some((_, _, ls)), Some(r)) = (written, rs.as_deref()) {
            let n = match sig0.self_ty {
                Some(Ty::Struct(s)) => lts_of(prog, prog.base_of(s)),
                _ => 0,
            };
            for (j, l) in ls.iter().enumerate().take(n) {
                let Some(&c) = r.self_slots.get(j) else { break };
                if (c as usize) >= (r.outer as usize).min(lts.len()) || l == "'_" {
                    continue;
                }
                let v = if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| rg.lts.get(p).copied()) };
                if let Some(v) = v {
                    lts[c as usize] = v;
                }
            }
        }
        // (the lifetimes the path writes for the fn's own: `lt::<'a>()` is lt's `'a` the caller's `'a`; `'_` is left
        // to inference)
        let fw = if rg.call_fn_lts.as_ref().is_some_and(|x| x.0 == rg.depth && x.1 == id) { rg.call_fn_lts.take() } else { None };
        if let (Some((_, _, ls)), Some(r)) = (fw, rs.as_deref()) {
            for (j, l) in ls.iter().enumerate() {
                let c = r.outer as usize + j;
                if c >= lts.len() || l == "'_" {
                    continue;
                }
                let v = if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| rg.lts.get(p).copied()) };
                if let Some(v) = v {
                    lts[c] = v;
                }
            }
        }
        // (a method of a placeholder's bound (`G: GetRef<'a>` calling `g.get()`): the trait's lifetimes are those the
        // bound writes, the caller's; what the declaration requires is the caller's to prove)
        let mut ph_self = false;
        if let (Some(tr), Some(&Some(Ty::Struct(s)))) = (sig0.trait_of.as_deref(), sol.first()) {
            if prog.is_placeholder(s) {
                ph_self = true;
                let outer = rs.as_deref().map_or(0, |r| r.outer as usize);
                let short = tr.rsplit("::").next().unwrap_or(tr);
                let bs = prog.structs[s as usize].placeholder.as_deref().unwrap_or(&[]);
                // (`Self` of the trait's own default method: bounded by the trait, whose lifetimes are the method's, by name)
                // (only for the `Self` placeholder: another type parameter of the method (`G: Get<'b>`) has its own bound)
                let own = prog.sigs.get(rg.base as usize).and_then(|c| c.trait_of.as_deref()) == Some(tr) && prog.structs[s as usize].name == "Self#";
                if let (true, Some(r)) = (own, rs.as_deref()) {
                    for (i, l) in r.lts.iter().enumerate().take(outer) {
                        if let (Some(p), Some(slot)) = (rg.lt_names.iter().position(|x| x == l), lts.get_mut(i)) {
                            if let Some(&v) = rg.lts.get(p) {
                                *slot = v;
                            }
                        }
                    }
                } else if let Some(b) = bs.iter().filter(|_| outer > 0).find(|b| b.split('<').next().unwrap_or(b).trim() == tr).or_else(|| bs.iter().filter(|_| outer > 0).find(|b| b.split('<').next().unwrap_or(b).trim().rsplit("::").next() == Some(short))) {
                    for (i, l) in bound_lts(b).iter().enumerate().take(outer) {
                        let v = if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| rg.lts.get(p).copied()) };
                        if let (Some(v), Some(slot)) = (v, lts.get_mut(i)) {
                            *slot = v;
                        }
                    }
                }
            }
        }
        for (c, per, per_raw, params) in clo_fnptr {
            let tgts: Vec<Vec<Option<u32>>> = per_raw.iter().map(|v| v.iter().map(|&x| if x == R_STATIC { Some(STATIC) } else if x < R_STATIC { lts.get(x as usize).copied() } else { None }).collect()).collect();
            closure_ann_bound(prog, rg, c, &per, &tgts, &params);
        }
        // (type parameters the arguments did not solve (a bound's `G: GetRef<'a, isize>` gives the trait's `T`): from
        // the instantiated signature)
        let filled;
        let sol = if ph_self && sol.iter().any(|t| t.is_none()) {
            let mut s2 = sol.to_vec();
            for (&g, &c) in sig0.params.iter().zip(params).chain(std::iter::once((&sig0.ret, &ret))) {
                bind_params(prog, g, c, &mut s2, 0);
            }
            filled = s2;
            &filled[..]
        } else {
            sol
        };
        let mut targs: Vec<Option<RT>> = sol.iter().map(|t| t.and_then(|t| rg.fresh(prog, t))).collect();
        // (a default method of a trait, called on a type whose impl's head gives the trait's type arguments regions
        // (`impl DebugWith<dyn DebugContext> for Foo`: the object's default lifetime, 'static): the trait's type
        // parameters' trees are the head's, which the arguments must meet (nll/issue-54779-anon-static-lifetime.rs))
        if !ph_self && sig0.impl_of.is_none() {
            if let (Some(tr), Some(&Some(st))) = (sig0.trait_of.as_deref(), sol.first()) {
                if prog.tdb.lt_traits.contains(tr) && !prog.holds_placeholder(st, 0) {
                    let n = prog.trait_ngen.get(tr).copied().unwrap_or(1).saturating_sub(1);
                    let args: Option<Vec<Ty>> = (1..1 + n).map(|i| sol.get(i).copied().flatten()).collect();
                    if let Some((c, isol)) = args.as_deref().and_then(|a| prog.tdb.select(prog, st, tr, Some(a))) {
                        if let (Some(h), Some(ha)) = (c.head.as_deref(), c.args.as_deref()) {
                            if ha.len() == n && h.trait_args.len() == n {
                                let hl: Vec<u32> = h.lts.iter().map(|_| rg.var()).collect();
                                let ptrees: Vec<Option<RT>> = isol.iter().map(|x| x.and_then(|t| rg.fresh(prog, t))).collect();
                                for (i, (&hx, hc)) in ha.iter().zip(&h.trait_args).enumerate() {
                                    let Some(Some(t)) = sol.get(1 + i).copied() else { continue };
                                    let tr = rg.instantiate(prog, hx, Some(hc), &hl, &ptrees, &mut |me| me.var());
                                    if let (Some(tr), Some(slot)) = (tr.filter(|tr| count(prog, t, 0) == Some(tr.len())), targs.get_mut(1 + i)) {
                                        *slot = Some(tr);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // (a method of a placeholder's bound's trait: the trait's type arguments as the bound writes them, with their
        // regions (`F: FnLike<&'a isize, &'a isize>`: the function's 'a, both). A lifetime the function does not name is
        // the bound's own (`for<'a> FnLike<..>`): one fresh region for the call, which its arguments share)
        if ph_self {
            if let (Some(tr), Some(&Some(Ty::Struct(s)))) = (sig0.trait_of.as_deref(), sol.first()) {
                if let Some((args, own)) = bound_targ_ptys(prog, s, tr) {
                    let mut names = rg.lt_names.clone();
                    let mut flts = rg.lts.clone();
                    for l in own {
                        if names.contains(&l) {
                            continue;
                        }
                        names.push(l);
                        let v = rg.var();
                        flts.push(v);
                    }
                    for (i, pt) in args.iter().enumerate() {
                        let Some(Some(t)) = sol.get(1 + i).copied() else { continue };
                        if !crate::regions::names_lt(pt) {
                            continue;
                        }
                        let mut sl = crate::regions::Slots { lts: names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                        let mut codes = vec![];
                        sl.slots(pt, false, &mut codes);
                        let tr = rg.instantiate(prog, t, Some(&codes), &flts, &[], &mut |me| me.var());
                        if let (Some(tr), Some(slot)) = (tr.filter(|tr| count(prog, t, 0) == Some(tr.len())), targs.get_mut(1 + i)) {
                            *slot = Some(tr);
                        }
                    }
                }
            }
        }
        // (type arguments written (`f::<&'a u8>()`): with the regions they name)
        if let Some(tf) = turbofish {
            let first = sig0.trait_of.is_some() as usize;
            // (the type arguments only, by their place among them: `bar::<'static, X>` gives X for the first)
            for (i, a) in tf.iter().filter(|a| !matches!(a, GArg::Lifetime(_))).enumerate() {
                let (GArg::Ty(pt), Some(Some(t))) = (a, sol.get(first + i)) else { continue };
                if !crate::regions::names_lt(pt) {
                    continue;
                }
                if let Some(tr) = hr_proj_targ(prog, rg, pt, *t, sp) {
                    targs[first + i] = Some(tr);
                    continue;
                }
                let mut s = crate::regions::Slots { lts: rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                let mut codes = vec![];
                s.slots(pt, false, &mut codes);
                let flts = rg.lts.clone();
                rg.dyn_infer = true;
                let tr = rg.instantiate(prog, *t, Some(&codes), &flts, &[], &mut |me| me.var());
                rg.dyn_infer = false;
                if let Some(tr) = tr {
                    targs[first + i] = Some(tr);
                }
            }
        }
        // (the type arguments written on the impl's self type (`Foo::<One>::new(..)`): the impl's type parameters they
        // fill have their trees, with the regions their fn pointer types bind (an alias's too): the result is a
        // `Foo<One>`, not `Foo<Two>` (higher-ranked/higher-ranked-lifetime-equality.rs))
        let wt = if self.rg.call_self_tys.as_ref().is_some_and(|x| x.0 == self.rg.depth && x.1 == id) { self.rg.call_self_tys.take() } else { None };
        if let (Some((_, _, ts)), Some(Ty::Struct(ss))) = (wt, sig0.self_ty) {
            let sargs = prog.structs[ss as usize].args.clone();
            for (j, pt) in ts.iter().enumerate() {
                let Some(&Ty::Param(g)) = sargs.get(j) else { continue };
                let Some(Some(t)) = sol.get(g as usize).copied() else { continue };
                let codes = self.rg_ann_codes(pt);
                let flts = self.rg.lts.clone();
                let tr = self.rg.instantiate(prog, t, Some(&codes), &flts, &[], &mut |me| me.var());
                if let (Some(tr), Some(slot)) = (tr.filter(|tr| count(prog, t, 0) == Some(tr.len())), targs.get_mut(g as usize)) {
                    *slot = Some(tr);
                }
            }
        }
        // (the trait obligations of the callee's bounds: the impls they select, with their regions. A fn pointer type
        // written as a type argument (`indirect::<fn(&())>()`) gives its regions there, which it binds)
        // (a type argument inference gives from an argument of a fn pointer type (`not_hr(hr_func)` with `hr_func:
        // fn(&())`, `T: NotHR`): the argument's own tree is the type's, whose regions its fn pointer type binds or
        // names; the obligation waits for it)
        let fn_arg = |gi: usize| -> Option<usize> {
            if !matches!(sol.get(gi), Some(Some(Ty::Fn(_)))) {
                return None;
            }
            sig0.params.iter().position(|&p| p == Ty::Param(gi as u8)).filter(|&i| i >= has_recv as usize)
        };
        let defer_obligations = !prog.tdb.lt_traits.is_empty() && turbofish.is_none() && (0..sol.len()).any(|gi| fn_arg(gi).is_some());
        if !prog.tdb.lt_traits.is_empty() && !defer_obligations {
            let lts2 = lts.clone();
            let mut targs2 = targs.clone();
            if let Some(tf) = turbofish {
                let first = sig0.trait_of.is_some() as usize;
                for (i, a) in tf.iter().enumerate() {
                    let (GArg::Ty(pt), Some(Some(t))) = (a, sol.get(first + i)) else { continue };
                    if crate::regions::names_lt(pt) || !crate::regions::fn_ptr_ref(pt, false, 0) {
                        continue;
                    }
                    let mut s = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                    let mut codes = vec![];
                    s.slots(pt, false, &mut codes);
                    let flts = self.rg.lts.clone();
                    if let Some(tr) = self.rg.instantiate(prog, *t, Some(&codes), &flts, &[], &mut |me| me.var()) {
                        if let Some(slot) = targs2.get_mut(first + i) {
                            *slot = Some(tr);
                        }
                    }
                }
            }
            self.rg_obligations(id, sol, &lts2, &targs2, sp);
        }
        {
            let (lts2, targs2) = (lts.clone(), targs.clone());
            self.rg_env_bound_args(id, sol, &lts2, &targs2, sp);
        }
        let rg = &mut self.rg;
        // (the regions a type argument brings are not the signature's own: elision does not see them)
        let substituted: Vec<u32> = targs.iter().flatten().flatten().copied().collect();
        let mut ptrees: Vec<Option<RT>> = vec![];
        let mut inputs = vec![];
        // (a closure's of one region for all its calls: the same variables, in order)
        let shared = rg.shared_clo.take();
        // (its parameters' and result's types: the same trees at each call; the result's its parameter's for `|y| y`)
        if let Some((b, link)) = shared {
            match rg.clo_targs.iter().find(|x| x.0 == b) {
                Some((_, t)) if t.len() == targs.len() => targs = t.clone(),
                _ => {
                    if let (Some(g), Some(last)) = (link, targs.len().checked_sub(1)) {
                        if let Some(t) = targs.get(g).cloned() {
                            targs[last] = t;
                        }
                    }
                    rg.clo_targs.retain(|x| x.0 != b);
                    rg.clo_targs.push((b, targs.clone()));
                }
            }
        }
        let shared = shared.map(|s| s.0);
        let mut k = 0usize;
        for (i, &pt) in sig0.params.iter().enumerate() {
            // (a fn item passed where a fn pointer that binds its regions is expected (`want(baz)` with
            // `want(f: for<'cx> fn(&'cx S) -> &'static S)`): it must do for every region the type binds, so they are
            // a placeholder of the call, which the item's own regions must not make outlive anything else (E0308 in
            // rustc for `fn baz(x: &S) -> &S`). Not for a fn pointer type that holds another)
            let bound_ph = fn_item_args.get(i).copied().unwrap_or(false)
                && matches!(pt, Ty::Fn(ft) if !ft.params.iter().chain(std::iter::once(&ft.ret)).any(|&t| has_fn_ty(t, 0)))
                && codes(i).is_some_and(|c| c.iter().any(|&x| is_bound_code(x)));
            if bound_ph {
                let u = rg.var();
                rg.univ.push((u, "'_".to_string()));
                rg.bound_univ = Some(u);
                rg.bound_univs.push(u);
            }
            let tr = rg.instantiate(prog, pt, codes(i), &lts, &targs, &mut |me| match shared {
                Some(b) => {
                    let pos = match me.clo_shared.iter().position(|x| x.0 == b) {
                        Some(p) => p,
                        None => {
                            me.clo_shared.push((b, vec![]));
                            me.clo_shared.len() - 1
                        }
                    };
                    let v = match me.clo_shared[pos].1.get(k) {
                        Some(&v) => v,
                        None => {
                            let v = me.var();
                            me.clo_shared[pos].1.push(v);
                            v
                        }
                    };
                    k += 1;
                    v
                }
                None => me.var(),
            });
            rg.bound_univ = None;
            if let Some(t) = &tr {
                inputs.extend(t.iter().copied().filter(|&v| v != STATIC && !substituted.contains(&v)));
            }
            ptrees.push(tr);
        }
        // (the arguments flow into the parameters)
        let mut atrees: Vec<(Option<(Option<Ty>, RT)>, Sp)> = vec![];
        if has_recv {
            atrees.push((recv.map(|r| (None, r.0)), recv_sp(&recv_info, sp)));
        }
        for (i, a) in args.iter().enumerate() {
            let mut t = self.rt_expr(a);
            if params.get(i + has_recv as usize).is_some_and(|p| matches!(p, Ty::Ref(true, _))) {
                self.rg_reborrow_arg(a, &mut t);
            }
            atrees.push((t.map(|x| (Some(x.0), x.1)), super::borrowck::pos(a)));
        }
        if let Some(tf) = turbofish && sig0.trait_of.is_none() && sig0.impl_of.is_none() && !lts.is_empty() {
            self.dyn_conversion_regions(sig0, tf, &lts);
        }
        self.dyn_result_inputs(sig0, args, has_recv as usize, &atrees, &lts);
        if defer_obligations {
            let mut targs2 = targs.clone();
            for gi in 0..sol.len() {
                let Some(i) = fn_arg(gi) else { continue };
                if let (Some((_, Some((_, at)))), Some(Some(t))) = (atrees.get(i).map(|x| (x.1, x.0.as_ref())), targs2.get(gi)) {
                    if at.len() == t.len() {
                        targs2[gi] = Some(at.clone());
                    }
                }
            }
            let lts2 = lts.clone();
            self.rg_obligations(id, sol, &lts2, &targs2, sp);
        }
        let rg = &mut self.rg;
        for (i, ((at, asp), pt)) in atrees.iter().zip(&ptrees).enumerate() {
            if let (Some((aty, at)), Some(pt), Some(&ty)) = (at, pt, params.get(i)) {
                if matches!(ty, Ty::Ref(true, _)) && at.len() == pt.len() {
                    for (&actual, &required) in at.iter().zip(pt).skip(1) {
                        if required == STATIC && actual != STATIC {
                            rg.invariant_static.push(actual);
                        }
                    }
                }
                if !prelude && !has_recv && matches!(ty, Ty::Ref(..)) && pt.first() == Some(&STATIC)
                    && asp.line != 0 && sp.line != 0
                {
                    rg.static_args.push((*asp, sp));
                }
                rg.flow(prog, aty.unwrap_or(ty), ty, at, pt, *asp);
            }
        }
        // (the parameters' types are well formed, as the callee assumes: `&'a Foo<'b>` needs 'b: 'a of the call)
        if !prelude && rs.is_some() {
            for (pt, &ty) in ptrees.iter().zip(params) {
                if let Some(pt) = pt.as_ref().filter(|t| t.len() > 1) {
                    rg.wf(prog, ty, pt, sp);
                }
            }
        }
        // (an impl's method: its self type is well formed (`struct Foo<'a, 'b: 'a>`): the call makes sure)
        if let (Some(r), Some(isid)) = (rs.as_deref(), sig0.impl_of) {
            if !r.self_slots.is_empty() {
                if let Some(st) = rg.instantiate(prog, Ty::Struct(isid), Some(&r.self_slots), &lts, &targs, &mut |me| me.var()) {
                    rg.wf(prog, Ty::Struct(isid), &st, sp);
                }
            }
        }
        // (the callee's declared bounds hold of its arguments; not those of a trait's impl called from a generic
        // function's instance: the generic body called the trait's method, under its own bounds)
        // The lowered future's type argument describes its output. A direct async block
        // holding values uses its captured regions instead. Keep the existing loan checks
        // for by-reference captures, whose regions may depend on a reborrow through the local.
        if !prelude {
            for (&param, &arg) in sig0.params.iter().skip(has_recv as usize).zip(args) {
                if matches!(arg, Expr::Closure(false, ..)) {
                    Self::callback_writes(rg, prog, sig0, sol, &targs, param, arg);
                }
            }
        }
        let async_captures = |rg: &RgSt, g: usize| {
            let Ty::Struct(sid) = sol.get(g).copied().flatten()? else { return None };
            if !prog.is_async_fut(sid) {
                return None;
            }
            let mut inputs = sig0.params.iter().enumerate().filter(|(_, ty)| **ty == Ty::Param(g as u8));
            let (index, _) = inputs.next()?;
            if inputs.next().is_some() {
                return None;
            }
            let arg = args.get(index.checked_sub(has_recv as usize)?)?;
            let closure = super::borrowck::async_block_closure(arg)?;
            let (Ty::Struct(closure_ty), regions) = rg.calls.get(&(closure as *const Expr as usize))? else { return None };
            let (_, moved) = captures(prog, *closure_ty)?;
            moved.iter().all(|&by_value| by_value).then(|| regions.clone())
        };
        let through_trait = !rg.inst_args.is_empty() && (sig0.impl_trait.is_some() || sig0.trait_of.is_some()) && !ph_self;
        if let Some(r) = rs.as_deref().filter(|_| !through_trait) {
            let m = |c: u8| if c == R_STATIC { Some(STATIC) } else { lts.get(c as usize).copied() };
            // (with what its parameters' projections' self types imply of 'static: the call proves them well formed)
            let wf = r.derived.iter().filter(|d| d.0 == "#wf" && d.2 == R_STATIC).map(|d| (d.1, d.2));
            for (a, b) in r.outlives.iter().copied().chain(wf) {
                if let (Some(x), Some(y)) = (m(a), m(b)) {
                    rg.edge(x, y, sp);
                }
            }
            // (a parameter's projection whose trait's impls all ask 'static of their self type (`<&'a u8 as Tr>::Ty`
            // with `impl<T: 'static> Tr for T`): the call proves its self type's regions outlive it, as rustc proves
            // the projection well formed (implied-bounds/assoc-ty-wf-used-to-get-assoc-ty.rs))
            for (paths, a, b) in &r.derived {
                let Some(tr) = paths.strip_prefix("#proj:").map(|r| r.split('#').next().unwrap_or(r)) else { continue };
                if proj_needs_static(prog, tr) {
                    if let (Some(x), Some(y)) = (m(*a), m(*b)) {
                        rg.edge(x, y, sp);
                    }
                }
            }
            for (tp, b) in &r.ty_outlives {
                let (Some(g), Some(y)) = (sig0.generics.iter().position(|x| x.0 == *tp), m(*b)) else { continue };
                let captures = async_captures(rg, g);
                if let Some(at) = captures.as_ref().or_else(|| targs.get(g).and_then(Option::as_ref)) {
                    for &x in at {
                        rg.edge(x, y, sp);
                    }
                }
            }
        }
        // (a type parameter the callee bounds by 'static, or by a trait that asks 'static of its `Self` (`Y:
        // Animal<X>` with `trait Animal<X>: 'static`): the type argument outlives 'static. Its tree's regions, and
        // the lifetimes a trait object written as the argument names in its trait's arguments, which the tree does
        // not hold (`foo::<dyn Animal<&'a i32>, &'a i32>()`, traits/object/issue-44454-1.rs))
        let self_static_any = || *prog.self_static_any.get_or_init(|| prog.trait_self_outlives.values().any(|v| v.iter().any(|c| c == "static")));
        if !through_trait && !prelude && (turbofish.is_some() || self_static_any()) {
            let static_ty = |p: &str| rs.as_deref().is_some_and(|r| r.ty_outlives.iter().any(|(tp, c)| tp == p && *c == R_STATIC));
            let mut stat: Vec<bool> = Vec::with_capacity(sig0.generics.len());
            for (name, bs) in &sig0.generics {
                let mut st = static_ty(name);
                if !st && self_static_any() {
                    st = bs.iter().any(|b| bound_self_static(prog, &mut rg.self_static, b));
                    // (not of a trait object's own lifetime: an object of such a trait defaults to 'static in rustc,
                    // where zustc's tree has the reference's around it (`take(x)` of `x: &'a dyn Animal`))
                    let object = matches!(sol.get(stat.len()), Some(Some(Ty::Dyn(_))));
                    if st && !object {
                        let g = stat.len();
                        let captures = async_captures(rg, g);
                        if let Some(at) = captures.as_ref().or_else(|| targs.get(g).and_then(Option::as_ref)) {
                            for &x in at {
                                rg.edge(x, STATIC, sp);
                            }
                        }
                    }
                }
                stat.push(st);
            }
            if let Some(tf) = turbofish.filter(|_| stat.iter().any(|&x| x)) {
                let first = sig0.trait_of.is_some() as usize;
                for (i, a) in tf.iter().enumerate() {
                    let GArg::Ty(pt) = a else { continue };
                    if !stat.get(first + i).copied().unwrap_or(false) {
                        continue;
                    }
                    let mut ls = vec![];
                    dyn_arg_lts(pt, &prog.aliases, &mut ls, 0);
                    for l in ls.iter().filter(|l| *l != "'static") {
                        if let Some(g) = rg.lt_names.iter().position(|n| n == l).and_then(|p| rg.lts.get(p).copied()) {
                            rg.edge(g, STATIC, sp);
                        }
                    }
                }
            }
        }
        // (a callee's trait bound on a type parameter the caller's own type parameter fills, as the caller's bound
        // of that trait (`G: Get<T>` with T = &'min i32, the caller's `G: Get<&'max i32>`): a trait's parameters are
        // invariant, so the regions are the same)
        if !through_trait && !ph_self {
            for (gi, (_, bs)) in sig0.generics.iter().enumerate() {
                let Some(&Some(Ty::Struct(s))) = sol.get(gi) else { continue };
                if !prog.is_placeholder(s) {
                    continue;
                }
                let cbs = prog.structs[s as usize].placeholder.as_deref().unwrap_or(&[]);
                for b in bs.iter().filter(|b| b.contains('<')) {
                    let tr = b.split('<').next().unwrap_or(b).trim();
                    let mut same = cbs.iter().filter(|c| c.split('<').next().unwrap_or(c).trim() == tr);
                    let (Some(cb), None) = (same.next(), same.next()) else { continue };
                    let (xs, ys) = (bound_args(b), bound_args(cb));
                    if xs.len() != ys.len() {
                        continue;
                    }
                    for (x, y) in xs.iter().zip(&ys) {
                        let callee: Option<RT> = if x.starts_with('\'') {
                            if x == "'static" { Some(vec![STATIC]) } else { rs.as_deref().and_then(|r| r.lts.iter().position(|l| l == x)).and_then(|p| lts.get(p).copied()).map(|v| vec![v]) }
                        } else {
                            sig0.generics.iter().position(|g| g.0 == *x).and_then(|p| targs.get(p).cloned().flatten())
                        };
                        let caller: Option<RT> = written_lts(y).and_then(|ls| {
                            ls.iter().map(|l| if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|n| n == l).and_then(|p| rg.lts.get(p).copied()) }).collect()
                        });
                        if let (Some(a), Some(c)) = (callee, caller) {
                            if a.len() == c.len() {
                                for (&a, &c) in a.iter().zip(&c) {
                                    rg.constrain(a, c, Var::Inv, sp);
                                }
                            }
                        }
                    }
                }
            }
        }
        // (a type argument that only the callee's bounds name (`U` of `fn f<T, U>(x: T) where T: Tr<U>`) is well
        // formed, as each of a call's type arguments is: the parameters' trees make sure of the others. With the
        // regions the obligation's impl gave it (`impl<'a, 'b> Tr<&'a &'b str> for (&'b str, &mut &'a str)`: 'b: 'a,
        // implied-bounds/implied-bounds-on-trait-hierarchy-1.rs))
        if !prelude && !through_trait && !prog.tdb.lt_traits.is_empty() {
            for (gi, t) in sol.iter().enumerate() {
                let (Some(t), Some(Some(at))) = (*t, targs.get(gi)) else { continue };
                if at.len() < 2 || sig0.params.iter().chain(std::iter::once(&sig0.ret)).any(|&p| super::p2_call::names_param(prog, p, gi as u8, 0)) {
                    continue;
                }
                rg.wf(prog, t, at, sp);
            }
        }
        // (a callee's trait bound on a type parameter filled by a type that only the caller's where clause makes
        // implement the trait (`impls_get::<&'min G>()` with `G: Get`, the caller's `&'max G: Get`, and no impl of Get
        // for a reference): the type is the where clause's, and a trait's `Self` is invariant, so the regions are
        // the same (variance/variance-*-self-trait-match.rs))
        if !through_trait && !rg.where_trees.is_empty() {
            for (gi, (_, bs)) in sig0.generics.iter().enumerate() {
                let (Some(&Some(t)), Some(Some(at))) = (sol.get(gi), targs.get(gi)) else { continue };
                for b in bs {
                    let tr = b.split('<').next().unwrap_or(b).trim();
                    let tr = tr.rsplit("::").next().unwrap_or(tr);
                    // (only where one clause fits: the trees keep no trait arguments, and with `&'a G: Get<u8>, &'b G:
                    // Get<u16>` which clause meets the bound is not known here)
                    let mut fits = rg.where_trees.iter().filter(|(wty, _, trs)| *wty == t && trs.iter().any(|x| x == tr));
                    let (Some((_, wt, _)), None) = (fits.next(), fits.next()) else { continue };
                    if wt.len() != at.len() || prog.implements(t, tr) {
                        continue;
                    }
                    let pairs: Vec<(u32, u32)> = at.iter().copied().zip(wt.iter().copied()).collect();
                    for (a, c) in pairs {
                        rg.constrain(a, c, Var::Inv, sp);
                    }
                }
            }
        }
        // (the result: its elided regions are of `&self`, else of the one region among the parameters)
        // (a receiver `&self` / `&mut self`: of the impl's own type; another receiver type leaves the result's
        // elided regions unknown)
        // (or of `impl dyn Tr`'s own object: `fn get(&self) -> &u8` borrows from the receiver, not only its object)
        // (or a trait's declaration, `&self` of its Self: a call through the vtable, a placeholder's or a default
        // through `impl Ext for dyn Tr {}`)
        let self_ref = sig0.has_self
            && (matches!((sig0.params.first(), sig0.impl_of), (Some(Ty::Ref(_, Ty::Struct(s))), Some(i)) if prog.base_of(*s) == prog.base_of(i))
                // (of an impl for a primitive or `()`: `impl X for u8 { fn m(&self) -> &u8 }`)
                || matches!((sig0.params.first(), sig0.self_ty), (Some(Ty::Ref(_, i)), Some(st)) if **i == st && !matches!(st, Ty::Struct(_) | Ty::Param(_) | Ty::Dyn(_)))
                || matches!(sig0.params.first(), Some(Ty::Ref(_, Ty::Dyn(_)))) && prog.names[id as usize].starts_with("__dyn_")
                || pinned_result_borrows_receiver(prog, sig0)
                || sig0.trait_of.is_some() && sig0.impl_of.is_none() && matches!(sig0.params.first(), Some(Ty::Ref(_, Ty::Param(0)))) && sig0.generics.first().is_some_and(|g| g.0 == "Self"));
        let self_r = if self_ref { ptrees.first().and_then(|t| t.as_ref()).and_then(|t| t.first().copied()).filter(|v| !substituted.contains(v)) } else { None };
        let other_self = sig0.has_self && !self_ref;
        inputs.dedup();
        let one = if inputs.len() == 1 { Some(inputs[0]) } else { None };
        let n = sig0.params.len();
        // (the prelude writes no lifetimes: a method of it taking `&self` returns a borrow of self, as std's do;
        // what else its results borrow is not known)
        let rtr = rg.instantiate(prog, sig0.ret, codes(n), &lts, &targs, &mut |me| match (prelude, other_self && self_r.is_none(), self_r, one) {
            (true, _, Some(v), _) => v,
            (false, false, Some(v), _) | (false, false, None, Some(v)) => v,
            _ => me.var(),
        });
        // (a generic fn's `-> &'a impl Trait`, whose hidden type each instance's body gives (Program::opaque_generic):
        // the reference is of the call's 'a, and the opaque type captures the type parameters, so each type argument
        // outlives 'a for the result's type to be well formed (Program::opaque_ref_captures: `foo(post, x)` of
        // `fn foo<'x, P>(_: P, x: &'x Foo) -> &'x impl Trait` returned as `&'t impl Trait` needs `T: 't` (E0309),
        // impl-trait/unactionable_diagnostic.rs))
        let rtr = match rtr {
            None if !prelude && matches!(ret, Ty::Ref(..)) && prog.opaque_ref_captures.contains(&id) => (|| {
                let &[c, R_UNKNOWN] = rs.as_deref()?.slots.get(n)?.as_slice() else { return None };
                let &v = lts.get(c as usize)?;
                let k = count(prog, ret, 0).filter(|&k| k > 0)?;
                for &x in targs.iter().flatten().flatten() {
                    rg.edge(x, v, sp);
                }
                let mut t = vec![v];
                t.extend((1..k).map(|_| rg.var()));
                Some(t)
            })(),
            r => r,
        };
        // (an `impl Trait` result that captures no lifetime of the caller's (Program::opaque_static): its regions are
        // 'static, as the callee's body is checked to give them (rg_begin), not the arguments' by elision. Not those of
        // a fn pointer's signature in it (fn_ptr_slots), which are left as they were)
        let rtr = match prog.opaque_static.get(&id) {
            Some(&st) if st || (prog.edition_of_fn(id) < 2024 && !sig0.is_generic() && sig0.trait_of.is_none() && sig0.impl_trait.is_none()) => {
                rtr.map(|t| {
                    let mut fp = Vec::with_capacity(t.len());
                    match fn_ptr_slots(prog, ret, 0, false, &mut fp) {
                        Some(()) if fp.len() == t.len() => t.iter().zip(&fp).map(|(&r, &f)| if f { r } else { STATIC }).collect(),
                        _ => t,
                    }
                })
            }
            _ => rtr,
        };
        if let Some(rtr) = rtr {
            if count(prog, ret, 0) == Some(rtr.len()) {
                // (the result's type is well formed, which the callee assumes of it: the caller proves what a struct
                // or an enum in it that bounds a type parameter by 'static requires (`-> S<&'a T>` with `struct
                // S<T: 'static>`: 'a: 'static of the call, nll/issue-57265-return-type-wf-check.rs))
                if !prelude && has_static_bound_adt(prog, ret, 0) {
                    rg.wf(prog, ret, &rtr, sp);
                }
                rg.last_call = Some((rg.depth, ret, rtr));
            }
        }
    }

    /// The tree of a method call's receiver as passed: recv's place, through `derefs` references, then borrowed again
    /// when the method takes `&self` / `&mut self` (passed as recv_ty)
    /// The tree of the `&self` / `&mut self` receiver of a method of an impl for a primitive or another non-ADT type,
    /// as passed (rg.recv): a reborrow of x below its `n` outer shared references (`x.m()` of `x: &&u8`), or of `&x`
    /// for a place. The reborrow's region is a fresh one that x's outlives, as rg_recv's
    pub(crate) fn rg_prim_recv(&mut self, x: &Expr, recv: &Expr, n: usize) {
        self.rg.recv = None;
        if !self.rg_on() {
            return;
        }
        let Some((_, tr)) = self.rt_expr(x) else { return };
        if tr.len() > n {
            let sp = super::borrowck::pos(recv);
            let r = self.rg.var();
            self.rg.edge(tr[n], r, sp);
            let mut tree = vec![r];
            tree.extend_from_slice(&tr[n + 1..]);
            self.rg.recv = Some((tree, sp));
        }
    }

    pub(crate) fn rg_recv(&mut self, recv: &Expr, recv_ty: Ty, sid: u32, call: Option<&Expr>, holders_only: bool) {
        self.rg.recv = None;
        if !self.rg_on() {
            return;
        }
        let Some((mut t, mut tr, mut ds)) = self.rt_place(recv).or_else(|| self.rt_expr(recv).map(|(t, tr)| (t, tr, vec![]))) else { return };
        loop {
            match t {
                Ty::Struct(s) if s == sid => break,
                // (through a shared reference the borrow lives no longer than it alone: `x.get()` with
                // x: &'short mut &'long S borrows for 'long, as fields and indexes do)
                Ty::Ref(m, i) => {
                    let Some(&r) = tr.first() else { return };
                    deref(&mut ds, r, m);
                    tr = tr[1..].to_vec();
                    t = *i;
                }
                Ty::Box(i) => t = *i,
                _ => return,
            }
        }
        let tree = match recv_ty {
            Ty::Ref(..) => {
                let r = self.rg.var();
                let sp = super::borrowck::pos(recv);
                for d in ds {
                    self.rg.edge(d, r, sp);
                }
                // (the borrow of the receiver, by the call (the borrow check's loan of it): see Rg::holders. Its key is
                // the call's address with the low bit set (RECV_KEY): `&mut c.kids()` borrows the call's temporary
                // under the call's own address)
                if let (None, Some(c)) = (&self.rg.closure, call) {
                    let key = c as *const Expr as usize | RECV_KEY;
                    if holders_only {
                        self.rg.owned_borrows.push((key, r));
                    } else {
                        self.rg.reborrows.push((key, r));
                    }
                }
                let mut v = vec![r];
                v.extend(tr);
                v
            }
            _ => tr,
        };
        self.rg.recv = Some((tree, super::borrowck::pos(recv)));
    }

    /// A struct literal of type t: a fresh tree, the fields' values flow into its fields
    pub(crate) fn rg_struct_lit(&mut self, e: &Expr, t: Ty) {
        // (a field of a type written `'static`: from here on, checked)
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 {
            if let Ty::Struct(sid) = t {
                if self.prog.adt_regions.get(&self.prog.base_of(sid)).is_some_and(|r| r.fields.iter().flatten().any(|&c| c == R_STATIC)) {
                    self.rg_late_on();
                }
            }
        }
        if !self.rg_on() {
            return;
        }
        let (Expr::Struct(_, fs, None), Ty::Struct(sid)) = (e, t) else { return };
        let prog = self.prog;
        if prog.structs[sid as usize].is_enum {
            return;
        }
        // (`Self { .. }` in an impl's method: of the impl's self type)
        let of_self = matches!(e, Expr::Struct(p, ..) if p.segs.len() == 1 && p.segs[0].name == "Self");
        let Some(tree) = self.self_tree(t, of_self) else { return };
        // (at a field's value, else at the literal: `Foo { x, y }` writes no value)
        let lit_sp = match e {
            Expr::Struct(p, ..) if p.pos.line != 0 => p.pos,
            _ => super::borrowck::pos(e),
        };
        for (n, v) in fs {
            let Some(i) = prog.structs[sid as usize].fields.iter().position(|f| f.0 == *n) else { continue };
            let ft = prog.structs[sid as usize].fields[i].1;
            let Some(ftr) = self.rg.field(prog, sid, i, &tree) else { continue };
            if let Some((vt, vtr)) = self.rt_expr(v) {
                let sp = Some(super::borrowck::pos(v)).filter(|s| s.line != 0).unwrap_or(lit_sp);
                self.rg.flow(prog, vt, ft, &vtr, &ftr, sp);
            }
        }
        // (the definition's bounds hold of the value built: `struct Foo<'a: 'b, 'b>`)
        self.rg.wf_declared(prog, t, &tree, lit_sp);
        self.rg.calls.insert(e as *const Expr as usize, (t, tree));
    }

    /// The tree of a value of type t built by a struct literal or a constructor: the impl's self type's for `Self`,
    /// else fresh
    fn self_tree(&mut self, t: Ty, of_self: bool) -> Option<RT> {
        let prog = self.prog;
        // (an impl of an instance (`impl A<&'static u8>`): its self type's codes, on the type built)
        if of_self && self.rg.self_tree.as_ref().is_none_or(|x| x.0 != t) {
            let rs = prog.sigs.get(self.rg.base as usize).and_then(|s| s.regions.clone());
            if let Some(r) = rs.filter(|r| !r.self_slots.is_empty()) {
                let lts = self.rg.lts.clone();
                if let Some(tr) = self.rg.instantiate(prog, t, Some(&r.self_slots), &lts, &[], &mut |me| me.var()) {
                    return Some(tr);
                }
            }
        }
        match &self.rg.self_tree {
            Some((st, tr)) if of_self && *st == t => Some(tr.clone()),
            _ => self.rg.fresh(prog, t),
        }
    }

    /// e (a path, or a call of one) is a value of type t, an ADT that bounds a type parameter by 'static (`struct
    /// St<T: 'static>`): t is well formed (`St::<T>(None)`, `En::A(x)` in a generic fn: T: 'static, E0310)
    pub(crate) fn rg_ctor_wf(&mut self, e: &Expr, t: Ty) {
        let prog = self.prog;
        let Ty::Struct(sid) = t else { return };
        if !prog.adt_regions.get(&prog.base_of(sid)).is_some_and(|r| r.ty_outlives.iter().any(|&(_, c)| c == R_STATIC)) {
            return;
        }
        let path = match e {
            Expr::Path(_, p) => p,
            Expr::Call(f, _) => match strip(f) {
                Expr::Path(_, p) => p,
                _ => return,
            },
            _ => return,
        };
        // (a constructor or a variant: the path names the type (`St`, `En::A`, `Self`), not a fn returning it)
        let name = &prog.structs[sid as usize].name;
        let name = name.split('<').next().unwrap_or(name);
        let short = name.rsplit("::").next().unwrap_or(name);
        let n = path.segs.len();
        let names_type = |k: usize| path.segs.get(k).is_some_and(|s| s.name == short || s.name == "Self");
        if !(names_type(n - 1) || (n >= 2 && names_type(n - 2))) {
            return;
        }
        let Some(tree) = self.rg.fresh(prog, t) else { return };
        self.rg.wf_declared(prog, t, &tree, super::borrowck::pos(e));
    }

    /// A tuple struct's value of type t built by its constructor (`B(a)`): the arguments flow into its fields
    pub(crate) fn rg_ctor(&mut self, c: &Expr, t: Ty, args: &[(usize, &Expr)]) {
        // (c: the call `Self(..)`)
        let of_self = matches!(strip(c), Expr::Call(f, _) if matches!(strip(f), Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self"));
        // (a field of a type written `'static`, or `Self` of an impl's self type that writes it: from here on,
        // checked)
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 {
            if let Ty::Struct(sid) = t {
                let self_static = of_self && self.prog.sigs.get(self.rg.base as usize).and_then(|s| s.regions.as_deref()).is_some_and(|r| r.self_slots.contains(&R_STATIC));
                if self_static || self.prog.adt_regions.get(&self.prog.base_of(sid)).is_some_and(|r| r.fields.iter().flatten().any(|&c| c == R_STATIC)) {
                    self.rg_late_on();
                }
            }
        }
        if !self.rg_on() {
            return;
        }
        let Ty::Struct(sid) = t else { return };
        let prog = self.prog;
        if prog.structs[sid as usize].is_enum {
            return;
        }
        let Some(tree) = self.self_tree(t, of_self) else { return };
        for &(i, v) in args {
            let Some(&(_, ft, _)) = prog.structs[sid as usize].fields.get(i) else { continue };
            let Some(ftr) = self.rg.field(prog, sid, i, &tree) else { continue };
            if let Some((vt, vtr)) = self.rt_expr(v) {
                self.rg.flow(prog, vt, ft, &vtr, &ftr, super::borrowck::pos(v));
            }
        }
        self.rg.calls.insert(c as *const Expr as usize, (t, tree));
    }

    /// The type and tree of a trait object's receiver, one reference to the object: through the references to that one
    /// (`r.name()` with `r: &&'static dyn Tr`) it is a reborrow, as deref has it
    fn rg_object_receiver(&mut self, recv: &Expr) -> Option<(Ty, Vec<u32>)> {
        let (mut ty, mut tree) = self.rt_expr(recv)?;
        let mut through = vec![];
        while let Ty::Ref(mutable, inner @ Ty::Ref(..)) = ty {
            if tree.is_empty() { return None; }
            deref(&mut through, tree.remove(0), mutable);
            ty = *inner;
        }
        if let (false, Ty::Ref(mutable, _), Some(first)) = (through.is_empty(), ty, tree.first_mut()) {
            deref(&mut through, *first, mutable);
            if through.len() > 1 {
                *first = self.rg.var();
                for region in through {
                    self.rg.edge(region, *first, super::borrowck::pos(recv));
                }
            }
        }
        Some((ty, tree))
    }

    /// A call of a trait's method through a trait object (decl: the trait's declaration; sol: its type arguments,
    /// params: the instance's parameters but the receiver): as a call of the declaration with Self the object
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rg_dyn_call(&mut self, mc: &Expr, decl: u32, sol: &[Option<Ty>], params: &[Ty], ret: Ty) {
        if !self.rg_on() {
            return;
        }
        let Expr::MethodCall(recv, _, _, margs, _) = mc else { return };
        let Some((rty, mut rtr)) = self.rg_object_receiver(recv) else { return };
        let selft = match rty {
            Ty::Ref(_, i) | Ty::Box(i) => *i,
            t => self.prog.pinned_reference(t).map_or(t, |(_, target)| target),
        };
        // (a Box's content or an object place (`(*b).get()`) is borrowed for a `&self` method)
        if let (Ty::Box(_) | Ty::Dyn(_), Some(Ty::Ref(..))) = (rty, self.prog.sigs[decl as usize].params.first()) {
            let r = self.rg_autoref(recv, rty);
            rtr.insert(0, r);
        }
        let mut sol = sol.to_vec();
        if let Some(s) = sol.first_mut() {
            *s = Some(selft);
        }
        let Some(&p0) = self.prog.sigs[decl as usize].params.first() else { return };
        let p0 = self.prog.partial_subst(p0, &sol);
        let ps: Vec<Ty> = std::iter::once(p0).chain(params.iter().copied()).collect();
        let args: Vec<&Expr> = margs.iter().collect();
        let sp = super::borrowck::pos(recv);
        self.rg.depth += 1;
        self.rg_call(decl, &sol, None, &args, &ps, ret, Some((rtr, sp)), true, super::borrowck::pos(mc));
        self.rg.depth -= 1;
        self.rg_took_call(mc);
    }

    /// The region of the borrow of a method's receiver place recv of type rty (a Box's content, or the object a
    /// place of type `dyn Tr` is) for its `&self`: as `&recv`, outlived by the references the place is reached
    /// through, and a loan of the place when the function owns it (`b.get()` and `(*b).get()` of a local Box, not
    /// `(*r).get()` of `r: &Box<dyn Tr>`)
    fn rg_autoref(&mut self, recv: &Expr, rty: Ty) -> u32 {
        let r = self.rg.var();
        let sp = super::borrowck::pos(recv);
        let call = matches!(strip(recv), Expr::Call(..) | Expr::MethodCall(..));
        let name = place_text(recv).map(|n| if matches!(rty, Ty::Box(_)) { format!("*{n}") } else { n });
        match self.rt_place(recv) {
            Some((_, _, ds)) => {
                if let (true, false, Some(n)) = (ds.is_empty(), call, name) {
                    self.rg.loans.push((r, n, sp));
                }
                for d in ds {
                    self.rg.edge(d, r, sp);
                }
            }
            None => {
                if let (Ty::Box(_), Some(n)) = (rty, name) {
                    self.rg.loans.push((r, n, sp));
                }
            }
        }
        r
    }

    /// The call lowered through Deref can lose the loan of the original
    /// owner (especially when another smart pointer wraps the sequence).
    /// Only constrain the slice view, leaving element lifetimes intact.
    pub(crate) fn rg_slice_deref_result(&mut self, e: &Expr, recv: &Expr, receiver: Ty, sid: u32, t: Ty) {
        if !self.rg_on() || count(self.prog, t, 0).unwrap_or(0) == 0 {
            return;
        }
        let Some(target) = self.deref_target(sid) else { return };
        let elem = match self.strip_refs(target) {
            Ty::Slice(elem) | Ty::Array(elem, _) => *elem,
            _ => return,
        };
        let Some(n) = count(self.prog, elem, 0) else { return };
        let Some(view) = Self::builtin_elem_tree(self.prog, t, elem, 1, &vec![0; n]) else { return };
        if !view.contains(&1) { return; }
        let key = e as *const Expr as usize;
        let Some((_, tr)) = self.rg.calls.get(&key).cloned() else { return };
        if tr.len() != view.len() { return; }
        let sp = super::borrowck::pos(recv);
        let r = if matches!(receiver, Ty::Ref(..)) {
            let Some((_, tree)) = self.rt_expr(recv) else { return };
            let mut ds = vec![];
            let mut ty = receiver;
            for lr in tree {
                let Ty::Ref(m, inner) = ty else { break };
                deref(&mut ds, lr, m);
                ty = *inner;
            }
            let r = self.rg.var();
            for d in ds { self.rg.edge(d, r, sp); }
            r
        } else {
            self.rg_autoref(recv, receiver)
        };
        for (v, lr) in view.into_iter().zip(tr) {
            if v == 1 { self.rg.edge(r, lr, sp); }
        }
    }

    /// A builtin view of a Deref target borrows the original receiver.
    pub(crate) fn rg_autoref_result(&mut self, e: &Expr, recv: &Expr, receiver: Ty, result: Ty, temporary: bool) {
        if !self.rg_on() {
            return;
        }
        let region = if temporary {
            let region = self.rg.var();
            self.rg.loans.push((region, String::new(), super::borrowck::pos(recv)));
            region
        } else {
            self.rg_autoref(recv, receiver)
        };
        let mut tree = vec![region];
        if let (Ty::Box(inner), Ty::Ref(_, item)) = (receiver, result)
            && inner == item && count(self.prog, *inner, 0).is_some_and(|n| n > 0)
            && let Some((t, tr)) = self.rt_expr(recv) && t == receiver
        {
            tree.extend(tr);
        }
        self.rg.calls.insert(e as *const Expr as usize, (result, tree));
    }

    /// The tree of the receiver of a call through a trait object to a method of `impl dyn Tr` (rg.recv): a
    /// reference's as it is, a Box's content or an object place borrowed for the call. need_static: the impl is for
    /// `dyn Tr + 'static`, which the object's lifetime (its tree's last region) must outlive
    pub(crate) fn rg_dyn_recv(&mut self, mc: &Expr, need_static: bool) {
        self.rg.recv = None;
        if !self.rg_on() {
            return;
        }
        let Expr::MethodCall(recv, ..) = mc else { return };
        let Some((rty, mut rtr)) = self.rg_object_receiver(recv) else { return };
        if matches!(rty, Ty::Box(_) | Ty::Dyn(_)) {
            let r = self.rg_autoref(recv, rty);
            rtr.insert(0, r);
        }
        if let (true, Some(&obj)) = (need_static, rtr.last()) {
            self.rg.edge(obj, STATIC, super::borrowck::pos(recv));
        }
        self.rg.recv = Some((rtr, super::borrowck::pos(recv)));
    }

    /// A tuple literal of type t: its elements' trees, side by side (the tuple is covariant in them)
    pub(crate) fn rg_tuple(&mut self, e: &Expr, t: Ty) {
        if !self.rg_on() {
            return;
        }
        let (Expr::Tuple(xs), Ty::Struct(sid)) = (e, t) else { return };
        let prog = self.prog;
        let args = prog.structs[sid as usize].args.clone();
        if !prog.is_tuple(sid) || args.len() != xs.len() {
            return;
        }
        let Some(tree) = self.rg.fresh(prog, t) else { return };
        let mut k = 0;
        for (x, &at) in xs.iter().zip(&args) {
            let Some(c) = count(prog, at, 0) else { return };
            if let Some((xty, xt)) = self.rt_expr(x) {
                let part = tree[k..k + c].to_vec();
                self.rg.flow(prog, xty, at, &xt, &part, super::borrowck::pos(x));
            }
            k += c;
        }
        self.rg.calls.insert(e as *const Expr as usize, (t, tree));
    }

    /// A closure's region signature (Rg::closure) for its body's check, from the bound it is passed to (its text,
    /// the callee's lifetimes and type parameters) or else its annotations: kept with the instances (Insts::closure_rg)
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rg_closure_sig(&mut self, c: &Expr, cid: u32, params: &[Ty], ret: Ty, bound: Option<(String, Vec<String>, Vec<String>)>) {
        let Expr::Closure(_, inputs, ret_ann, body, cpos) = c else { return };
        let prog = self.prog;
        // (an `async fn`'s body: its result is the fn's output as written, `-> &'a u8` of `async fn f<'a, 'b>(..)`, whose
        //  regions are the fn's own; rustc checks the body as the fn's)
        let is_async_body = self.rg.async_body != 0 && self.rg.async_body == c as *const Expr as usize && self.rg.closure.is_none() && self.rg_on();
        let async_ret = is_async_body
            .then(|| self.rg.ret.clone())
            .flatten()
            .filter(|r| count(prog, ret, 0) == Some(r.len()) && !r.is_empty());
        // (its captures' regions that are universal here: the function's own, related as it knows)
        let (caps, known, open, lts, self_tree, async_codes, ph) = self.rg_capture_codes(cid, async_ret.as_ref(), is_async_body);
        // (an `async fn`'s `impl Trait` output (Rg::async_opaque): the codes of the lifetimes it names; not followed
        // where one is not the fn's)
        let opaque = is_async_body.then(|| self.rg.async_opaque.clone()).flatten().and_then(|(names, outlives)| {
            let code = |l: &str| if l == "'static" { Some(R_STATIC) } else { lts.iter().find(|(n, _)| n == l).map(|x| x.1) };
            let choices = names.and_then(|ns| ns.iter().map(|l| code(l)).collect::<Option<Vec<u8>>>());
            let outlives: Vec<u8> = outlives.iter().filter_map(|l| code(l)).collect();
            (choices.is_some() || !outlives.is_empty()).then_some(crate::program::CloOpaque { choices, outlives, at: *cpos })
        });
        let any_cap = caps.iter().any(|cs| cap_split(cs.clone()).1.is_some_and(|tr| tr.iter().any(|&c| c >= CLO_U || c < CAP_BOUND_END)));
        // (nothing to check when no region is in its signature nor its captures are this function's, unless its
        // body writes `'static` (what it reaches through its environment is borrowed from outside, for less))
        // (or one that writes a lifetime the function names, or `'static`, with nothing else that asks: writes_lifetime)
        let ann_static = (!caps.is_empty() && crate::regions::annotates_static(body)) || (bound.is_none() && !inputs.iter().any(|x| x.1.is_some()) && crate::regions::writes_lifetime(body));
        let async_codes = async_codes.filter(|cs| cs.iter().any(|&c| c >= CLO_U && c < CLO_S));
        if async_codes.is_none() && !any_cap && !ann_static && params.iter().chain([&ret]).all(|&t| count(prog, t, 0) == Some(0)) {
            return;
        }
        if async_codes.is_none() && bound.is_none() && !any_cap && !ann_static && !inputs.iter().any(|x| x.1.is_some()) {
            return;
        }
        let mut codes: Vec<Vec<u8>> = vec![];
        let named_external_regions;
        match bound {
            Some((b, lts, tps)) => {
                let Some(f) = crate::parse::parse_file(&format!("type __B = dyn {b};")).ok() else { return };
                let Some(crate::parse::ItemKind::Type(_, _, _, Some(PTy::Dyn(bs)))) = f.items.first().map(|i| &i.kind) else { return };
                let Some(crate::parse::Bound::Trait(_, p)) = bs.first() else { return };
                let Some((bps, br)) = p.segs.last().and_then(|s| s.fn_args.clone()) else { return };
                if bps.len() != params.len() {
                    return;
                }
                let mut cc = CloCodes { outer_lts: &lts, tparams: &tps, named: vec![], np: 0, ne: 0, elided: None };
                for (pt, &t) in bps.iter().zip(params) {
                    let mut v = vec![];
                    if !cc.of(prog, pt, t, &mut v, 0) {
                        return;
                    }
                    codes.push(v);
                }
                // (a parameter annotated with one of the function's lifetimes, or 'static, where the bound binds the
                // region (`|x: &'x u32|` for `F: FnOnce(&u32)`): the closure must take every region there, so 'x
                // would be all of them ("lifetime may not live long enough" both ways)
                self.rg_closure_ann_bound(c, &codes, &[], params);
                // (and within fn pointer types, where the bound's binder and the annotation's must be one: rustc
                // demands the two types be equal)
                if b.contains("fn") && inputs.iter().any(|x| x.1.as_ref().is_some_and(|t| crate::regions::has_fn_ptr(t, 0))) {
                    self.rg_closure_fn_binders(c, &bps, &lts, &b);
                }
                // Result elision counts the lifetimes written or elided in the input syntax. Regions inherited
                // from a type argument, such as the contents of `T` in `FnOnce(&mut T) -> &mut T`, do not count.
                let mut ins: Vec<u8> = codes.iter().flatten().copied()
                    .filter(|&c| c < CLO_E || cc.named.iter().any(|&(_, named)| named == c)).collect();
                ins.sort();
                ins.dedup();
                cc.elided = if ins.len() == 1 { Some(ins[0]) } else { None };
                let mut v = vec![];
                match &br {
                    Some(rt) => {
                        if !cc.of(prog, rt, ret, &mut v, 0) {
                            return;
                        }
                    }
                    None if count(prog, ret, 0) == Some(0) => {}
                    None => return,
                }
                // (an elided region of the result with no one input region: not followed)
                if cc.elided.is_none() && v.iter().any(|&c| c < CLO_E && cc.np as usize > ins.len()) {
                    return;
                }
                codes.push(v);
                named_external_regions = cc.named.into_iter().map(|(_, code)| code)
                    .filter(|code| (CLO_E..CLO_U).contains(code)).collect();
            }
            // (no bound: the annotated parameters' elided regions are bound by the closure; the result's regions
            // are from outside it)
            None => {
                let outer = self.rg.lt_names.clone();
                let mut cc = CloCodes { outer_lts: &outer, tparams: &[], named: vec![], np: 0, ne: 0, elided: None };
                for (i, &t) in params.iter().enumerate() {
                    let mut v = vec![];
                    let ok = match inputs.get(i).and_then(|x| x.1.as_ref()) {
                        Some(pt) => cc.of(prog, pt, t, &mut v, 0),
                        None => count(prog, t, 0).map(|n| v.extend(std::iter::repeat_n(R_ELIDED, n))).is_some(),
                    };
                    if !ok {
                        return;
                    }
                    codes.push(v);
                }
                // (the result's: from outside when the closure writes its type; else an expected type it is
                // coerced to may give its signature (`Box<dyn for<'r> Fn(&'r T) -> &'r U>`): not known)
                let Some(n) = count(prog, ret, 0) else { return };
                let v: Vec<u8> = match async_codes {
                    Some(cs) => cs,
                    None => (0..n.min(0x30)).map(|i| if ret_ann.is_some() { cc.e() } else { CLO_S + i as u8 }).collect(),
                };
                if v.len() != n {
                    return;
                }
                codes.push(v);
                named_external_regions = cc.named.into_iter().map(|(_, code)| code)
                    .filter(|code| (CLO_E..CLO_U).contains(code)).collect();
            }
        }
        let mut g = self.insts.lock().unwrap();
        let async_body = is_async_body;
        g.closure_rg.insert(cid, Box::new(crate::program::CloRg { codes, named_external_regions, caps, known, open, lts, self_tree, async_body, ph, opaque }));
        g.fx_log.push(cid);
    }

    /// rg_closure_sig: the annotated parameters of a closure whose bound binds a region where the annotation names one
    /// of the function's lifetimes or 'static: the bound's region is a placeholder, which that lifetime would have to
    /// be (codes: the bound's, per parameter)
    /// A closure where a fn pointer type binds the region of a parameter whose annotation names one of the function's
    /// lifetimes or 'static (`let _: fn(&()) = |_: &'a ()| {};`): as where a bound binds it (rg_closure_ann_bound)
    pub(crate) fn rg_closure_fnptr(&mut self, ann: &PTy, init: &Expr) {
        let c = super::strip_paren(init);
        let (PTy::Fn(ps, _, _), Expr::Closure(_, inputs, ..)) = (ann, c) else { return };
        if ps.len() != inputs.len() || !inputs.iter().any(|(_, a)| a.as_ref().is_some_and(crate::regions::names_lt)) {
            return;
        }
        let names = self.rg.lt_names.clone();
        let mut codes = vec![];
        let mut tgts = vec![];
        let mut params = vec![];
        for p in ps {
            let mut s = crate::regions::Slots { lts: names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 1, derived: None, bound: vec![] };
            let mut cs = vec![];
            s.slots(p, false, &mut cs);
            let Ok(t) = self.parse_ty(p) else { return };
            // (a path written with no lifetime is a mark that stands for no region when its type has none (`&S`):
            // the regions are the codes but those marks, as many as the type has)
            let cs: Vec<u8> = cs.into_iter().filter(|&x| x != R_ELIDED_ADT).collect();
            if count(self.prog, t, 0) != Some(cs.len()) {
                return;
            }
            codes.push(cs.iter().map(|&x| if is_bound_code(x) { CLO_P } else { CLO_E }).collect::<Vec<u8>>());
            // (the regions the type names: 'static, or one of the function's lifetimes)
            tgts.push(cs.iter().map(|&x| if x == R_STATIC { Some(STATIC) } else if x < R_STATIC { self.rg.lts.get(x as usize).copied() } else { None }).collect::<Vec<Option<u32>>>());
            params.push(t);
        }
        self.rg_closure_ann_bound(c, &codes, &tgts, &params);
    }

    /// A closure held as a fn pointer (t, its tree) whose value is one of its parameters (`let g: fn(_, _) -> _ =
    /// |_x, y| y;`): that parameter flows into the result, so the pointer's parameter outlives its result (returned
    /// as `fn(&'a u32, &'b u32) -> &'a u32`, `'b: 'a`). Only for a body that is the parameter itself: what another
    /// body returns, the check does not know
    fn rg_closure_passes(&mut self, init: &Expr, t: Ty, tree: &[u32]) {
        let (Expr::Closure(_, inputs, None, body, pos), Ty::Fn(f)) = (super::strip_paren(init), t) else { return };
        if f.params.len() != inputs.len() {
            return;
        }
        let Expr::Path(None, p) = super::strip_paren(body) else { return };
        if p.segs.len() != 1 {
            return;
        }
        let Some(i) = inputs.iter().position(|(pt, _)| matches!(pt, crate::parse::Pat::Ident(false, _, n, None) if *n == p.segs[0].name)) else { return };
        let prog = self.prog;
        if f.params[i] != f.ret {
            return;
        }
        let mut at = 0;
        let mut offs = vec![];
        for &pt in f.params.iter().chain([&f.ret]) {
            let Some(c) = count(prog, pt, 0) else { return };
            offs.push((at, c));
            at += c;
        }
        if at != tree.len() {
            return;
        }
        let ((pi, pc), (ri, rc)) = (offs[i], offs[f.params.len()]);
        if pc != rc || pc == 0 {
            return;
        }
        let (ptr, rtr) = (tree[pi..pi + pc].to_vec(), tree[ri..ri + rc].to_vec());
        self.rg.flow(prog, f.params[i], f.ret, &ptr, &rtr, *pos);
    }

    fn rg_closure_ann_bound(&mut self, c: &Expr, codes: &[Vec<u8>], tgts: &[Vec<Option<u32>>], params: &[Ty]) {
        closure_ann_bound(self.prog, &mut self.rg, c, codes, tgts, params);
    }

    /// rg_closure_sig: the annotated parameters of a closure whose bound (text b, its parameters bps, the callee's
    /// lifetimes) writes fn pointer types, compared within them (regions::closure_fn_binders). A fn pointer type
    /// that binds a region where the other does not is "one type is more general than the other" (E0308:
    /// `|x: fn(&u32)|` for `for<'a> FnOnce(fn(&'a u32))`); a lifetime of the function's, or 'static, where the bound
    /// binds the region is that placeholder (`|x: fn(&'x u32)|` for it: "lifetime may not live long enough")
    fn rg_closure_fn_binders(&mut self, c: &Expr, bps: &[PTy], callee: &[String], b: &str) {
        let Expr::Closure(_, inputs, _, _, pos) = c else { return };
        if inputs.len() != bps.len() {
            return;
        }
        let outer = self.rg.lt_names.clone();
        let nested = nested_binder_lts(b);
        for ((_, ann), exp) in inputs.iter().zip(bps) {
            let Some(ann) = ann else { continue };
            if !crate::regions::has_fn_ptr(ann, 0) {
                continue;
            }
            let mut named = vec![];
            if !crate::regions::closure_fn_binders(ann, exp, &outer, callee, &nested, 0, &mut named, 0) {
                self.rg.hr_errs.push((*pos, "mismatched types: one type is more general than the other (E0308)".to_string()));
                continue;
            }
            for l in named {
                let lt = match l.as_str() {
                    "'static" => STATIC,
                    l => match outer.iter().position(|n| n == l) {
                        Some(k) => self.rg.lts[k],
                        None => continue,
                    },
                };
                // (the bound's own region, a placeholder)
                let u = self.rg.var();
                self.rg.univ.push((u, "'_".to_string()));
                self.rg.edge(u, lt, *pos);
                self.rg.edge(lt, u, *pos);
            }
        }
    }

    /// The marks (cap_split) of the captures that are this function's parameters of a type parameter's type, whose
    /// callable bound binds its inputs' regions (`f: F` with `F: FnOnce(&P) -> R`): where the function is given a fn
    /// pointer for it, each region of the pointer's type is one it binds, so `|inner| f(inner)` may pass the closure's
    /// own parameter to it. Told from the generic signature alone: the closure's record is one for every instance
    /// of the function, and its body's check reads the mark against the type its own instance has (rg_capture).
    #[cold]
    #[inline(never)]
    fn rg_callable_param_caps(&self, captures: &[String]) -> Vec<Option<Vec<u8>>> {
        let prog = self.prog;
        let none = || vec![None; captures.len()];
        let Some(gsig) = prog.sigs.get(self.rg.base as usize) else { return none() };
        if gsig.generics.is_empty() || self.bk.params.len() != gsig.params.len() {
            return none();
        }
        captures
            .iter()
            .map(|n| {
                // (the parameter itself: the outermost binding of its name, with no `let` over it)
                let k = self.bk.params.iter().position(|&l| self.bk.locals[l as usize].name == *n)?;
                let outer = self.scopes.iter().find_map(|s| s.iter().find(|b| b.0 == *n)).map(|b| b.1)?;
                if self.lookup(n).map(|b| b.0) != Some(outer) {
                    return None;
                }
                let Ty::Param(i) = gsig.params[k] else { return None };
                let (_, bounds) = gsig.generics.get(i as usize)?;
                let (_, inputs, output) = bounds.iter().filter(|b| b.contains('&') && !b.contains('\'')).find_map(|b| crate::ast_summary::parse_fn_bound(b))?;
                if inputs.len() > 0x3F {
                    return None;
                }
                let independent = independent_callable_output(prog, &output, &gsig.generics, 0);
                let flags = if independent { CAPTURE_OUTPUT_INDEPENDENT } else { 0 };
                let mut m = vec![R_FN, inputs.len() as u8 | flags];
                m.extend(inputs.iter().map(|t| {
                    use crate::types::TySyn;
                    let TySyn::Ref(_, referent) = t else { return 0 };
                    if type_parameter(referent, &gsig.generics) {
                        return REF_TO_TYPE_PARAMETER;
                    }
                    if let TySyn::Named(name) = referent.as_ref()
                        && !prog.aliases.contains_key(name)
                        && let Some(&sid) = prog.struct_index.get(name)
                        && prog.structs[sid as usize].generics.is_empty()
                        && lts_of(prog, sid) != 0
                    {
                        return REF_WITH_ELIDED_LIFETIMES;
                    }
                    1
                }));
                m.push(0);
                Some(m)
            })
            .collect()
    }

    /// An invariant part of an inferred local's type can already be equal to an enclosing lifetime.
    /// Keep that identity as the value crosses a closure boundary.
    fn rg_capture_region_aliases(&self) -> Vec<Option<u32>> {
        let rg = &self.rg;
        if rg.lts.is_empty() || rg.edges.len() < 2 {
            return vec![];
        }

        fn representative(parents: &mut [u32], mut region: u32) -> u32 {
            while parents[region as usize] != region {
                let parent = parents[region as usize];
                parents[region as usize] = parents[parent as usize];
                region = parent;
            }
            region
        }

        let mut parents: Vec<u32> = (0..=rg.n).collect();
        let keep = (!rg.ret_edges.is_empty()).then(|| rg.kept_edges());
        for (i, pair) in rg.edges.windows(2).enumerate() {
            let [(a, b, _), (reverse_b, reverse_a, _)] = pair else { unreachable!() };
            if a != reverse_a || b != reverse_b || keep.as_ref().is_some_and(|keep| !keep[i] || !keep[i + 1]) {
                continue;
            }
            if [a, b].into_iter().any(|v| rg.late_bound.contains(v) || rg.bound_univs.contains(v)) {
                continue;
            }
            let a = representative(&mut parents, *a);
            let b = representative(&mut parents, *b);
            parents[a.max(b) as usize] = a.min(b);
        }

        let mut named = vec![None; parents.len()];
        for &v in &rg.lts {
            named[representative(&mut parents, v) as usize].get_or_insert(v);
        }
        (0..=rg.n).map(|v| named[representative(&mut parents, v) as usize]).collect()
    }

    /// The codes of a closure's captures (cid) as trees of this function: its universal regions are CLO_U + i; what
    /// it knows of them; its named lifetimes
    #[allow(clippy::type_complexity)]
    #[allow(clippy::type_complexity)]
    fn rg_capture_codes(&mut self, cid: u32, ret: Option<&RT>, async_body: bool) -> (Vec<Option<Vec<u8>>>, Vec<(u8, u8)>, Vec<(u8, u8)>, Vec<(String, u8)>, Option<(Ty, Vec<u8>)>, Option<Vec<u8>>, Vec<(u32, u8)>) {
        let prog = self.prog;
        let Some(cd) = prog.closures.get(&cid) else { return (vec![], vec![], vec![], vec![], None, None, vec![]) };
        let marks = self.rg_callable_param_caps(&cd.captures);
        if !self.rg_on() {
            return (marks, vec![], vec![], vec![], None, None, vec![]);
        }
        let mut us: Vec<u32> = vec![];
        let code = |us: &mut Vec<u32>, v: u32| -> u8 {
            match us.iter().position(|&x| x == v) {
                Some(i) => CLO_U + i as u8,
                None if us.len() < 0x3F => {
                    us.push(v);
                    CLO_U + us.len() as u8 - 1
                }
                None => R_ELIDED,
            }
        };
        let univ: Vec<u32> = self.rg.univ.iter().map(|u| u.0).collect();
        let mut aliases = None;
        let mut caps = vec![];
        for n in &cd.captures {
            let seg = crate::parse::Seg { name: n.clone(), args: vec![], fn_args: None, text: n.clone() };
            let p = Expr::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() });
            caps.push(self.rt_place(&p).map(|(_, tr, _)| {
                tr.iter()
                    .map(|&v| match v {
                        STATIC => R_STATIC,
                        v if self.rg.late_bound.contains(&v) => tr.iter().position(|&r| r == v).filter(|&i| i < CAP_BOUND_END as usize).map_or(R_ELIDED, |i| i as u8),
                        v if univ.contains(&v) => code(&mut us, v),
                        v => aliases.get_or_insert_with(|| self.rg_capture_region_aliases())
                            .get(v as usize).copied().flatten().map_or(R_ELIDED, |a| code(&mut us, a)),
                    })
                    .collect()
            }));
        }
        // (a marked capture: the mark, then the tree where there is one)
        for (c, m) in caps.iter_mut().zip(marks) {
            if let Some(mut m) = m {
                if let Some(tr) = c.take() {
                    *m.last_mut().unwrap() = 1;
                    m.extend(tr);
                }
                *c = Some(m);
            }
        }
        let mut lts = vec![];
        for (name, &v) in self.rg.lt_names.clone().iter().zip(self.rg.lts.clone().iter()) {
            lts.push((name.clone(), code(&mut us, v)));
        }
        // (the impl's self type's tree, of the function's regions: `Self { .. }` in the closure)
        let self_tree = self.rg.self_tree.clone().and_then(|(t, tr)| {
            let cs: Option<Vec<u8>> = tr.iter().map(|&v| if v == STATIC { Some(R_STATIC) } else if univ.contains(&v) { Some(code(&mut us, v)) } else { None }).collect();
            cs.map(|cs| (t, cs))
        });
        // (an `async fn` body's result: the fn's output's regions, each universal here or 'static (else not followed))
        let ret_codes = ret.and_then(|tr| tr.iter().map(|&v| if v == STATIC { Some(R_STATIC) } else if univ.contains(&v) { Some(code(&mut us, v)) } else { None }).collect());
        // (and the placeholders of its type parameters, whose regions are its own there: `let _: &'static T;` in the
        //  body asks T: 'static of the fn)
        let ph: Vec<(u32, u8)> = if async_body { self.rg.ph.clone().into_iter().filter(|&(_, v)| univ.contains(&v)).map(|(sid, v)| (sid, code(&mut us, v))).collect() } else { vec![] };
        // (and what the function knows outlives 'static: a placeholder's region of a parameter it bounds by 'static
        // (`fn remove<S: 'static>(task: &Task<S>) { with(|_| task.id()) }`, with `impl<S: 'static> Task<S>`), which the
        // closure's call of `Task::id` asks of the capture's `S` (tokio's `LocalOwnedTasks::remove`, #743))
        let code_of = |us: &[u32], v: u32| if v == STATIC { Some(R_STATIC) } else { us.iter().position(|&x| x == v).map(|i| CLO_U + i as u8) };
        let known = self
            .rg
            .known
            .iter()
            .filter(|&&(a, _)| a != STATIC)
            .filter_map(|&(a, b)| Some((code_of(&us, a)?, code_of(&us, b)?)))
            .collect();
        // (and what this function, a closure itself, leaves to its caller: a region from outside it, or of its result,
        // that flows into one of the function it is in or must be 'static (Rg::check))
        let mut open = vec![];
        if self.rg.in_closure {
            let rg = &self.rg;
            for (i, &a) in us.iter().enumerate() {
                let code = |i: usize| CLO_U + i as u8;
                if rg.externals.contains(&a) && a != rg.env_r || rg.open.contains(&(a, STATIC)) {
                    open.push((code(i), R_STATIC));
                }
                for (j, &b) in us.iter().enumerate().skip(i + 1) {
                    let outside = |a: u32, b: u32| rg.externals.contains(&a) && rg.outer_univ.contains(&b) || rg.soft.contains(&a);
                    if outside(a, b) || outside(b, a) || rg.open.contains(&(a, b)) {
                        open.extend([(code(i), code(j)), (code(j), code(i))]);
                    }
                }
            }
        }
        (caps, known, open, lts, self_tree, ret_codes, ph)
    }

    /// A closure's body begins: its parameters' trees and its result's from its region signature; what it
    /// captures is from outside it (rg_capture)
    /// A use of an associated const of an impl for its type's 'static instance (`A::<'a>::IC` with
    /// `impl A<'static> { const IC: i32 = 10; }`): a lifetime written where the impl's self type has 'static must be
    /// 'static (the type must implement what the const is of)
    pub(crate) fn rg_static_self_const(&mut self, e: &Expr, ci: u32) {
        let Some(slots) = self.prog.static_self_consts.get(&ci) else { return };
        if !self.rg_on() {
            return;
        }
        // (the type's segment: `A::<'a>::IC`, or the self type of `<A<'a> as Tr>::IC`)
        let seg = match e {
            Expr::Path(None, p) if p.segs.len() >= 2 => &p.segs[p.segs.len() - 2],
            Expr::Path(Some(q), _) => match &**q {
                PTy::Path(None, qp) => match qp.segs.last() {
                    Some(s) => s,
                    None => return,
                },
                _ => return,
            },
            _ => return,
        };
        let lts = seg.args.iter().filter_map(|a| if let crate::parse::GArg::Lifetime(l) = a { Some(l) } else { None });
        for (i, l) in lts.enumerate() {
            if slots.get(i) != Some(&R_STATIC) || l == "'static" {
                continue;
            }
            if let Some(v) = self.rg.lt_names.iter().position(|x| x == l).and_then(|k| self.rg.lts.get(k).copied()) {
                self.rg.edge(v, STATIC, super::borrowck::pos(e));
            }
        }
    }

    /// A use of an impl's constant whose type names the impl's lifetimes (`<Foo<'a>>::C` with `impl<'a> Foo<'a> {
    /// const C: &'a u32 = &22; }`): its value is of the regions the path writes on the self type for them, a fresh one
    /// where it writes none (returned as `&'static u32`: "lifetime may not live long enough")
    pub(crate) fn rg_const_regions(&mut self, e: &Expr, ci: u32, t: Ty) {
        let Some((codes, self_slots, trait_lts, types)) = self.prog.const_regions.get(&ci) else { return };
        if codes.contains(&R_STATIC) && codes.first() == Some(&R_FN) { self.rg_late_on(); }
        if !self.rg_on() {
            return;
        }
        let prog = self.prog;
        // (the lifetimes the path gives the impl's trait: those its trait segment writes (`<() as Foo<'a>>::C`), or a
        // type parameter's bound of the trait (`T::C` with `T: Foo<'a>`))
        let tr_lts: Vec<&str> = if trait_lts.is_empty() {
            vec![]
        } else {
            match e {
                Expr::Path(Some(_), p) if p.segs.len() >= 2 => {
                    p.segs[p.segs.len() - 2].args.iter().filter_map(|a| if let crate::parse::GArg::Lifetime(l) = a { Some(l.as_str()) } else { None }).collect()
                }
                Expr::Path(None, p) if p.segs.len() == 2 => {
                    let tr = prog.blanket_consts.get(&ci).map(|b| b.0.as_str());
                    let bound = prog.sigs[self.root as usize].generics.iter().filter(|g| g.0 == p.segs[0].name).flat_map(|g| g.1.iter()).find(|b| tr.is_some_and(|tr| b.split('<').next().unwrap_or("").trim().rsplit("::").next() == Some(tr)));
                    bound.map(|b| crate::program::written_lifetimes(b)).unwrap_or_default()
                }
                _ => vec![],
            }
        };
        let seg = match e {
            Expr::Path(None, p) if p.segs.len() >= 2 => Some(&p.segs[p.segs.len() - 2]),
            Expr::Path(Some(q), _) => match &**q {
                PTy::Path(None, qp) => qp.segs.last(),
                _ => None,
            },
            _ => None,
        };
        // (the codes of the self type as the path writes it, against the function's lifetimes: a lifetime written
        // in a type argument too (`Foo::<&'b u32>::C` with `impl<'a> Foo<&'a u32>`), in the place of the impl's)
        let written: Vec<u8> = match seg {
            Some(sg) => {
                let t = PTy::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![sg.clone()], pos: Default::default() });
                let mut sl = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                let mut v = vec![];
                sl.slots(&t, false, &mut v);
                v
            }
            None => vec![],
        };
        let n = codes.iter().chain(self_slots).chain(types.iter().flat_map(|(_, codes)| codes)).filter(|&&c| c < R_STATIC).map(|&c| c as usize + 1).max().unwrap_or(0);
        let mut lts = vec![];
        for k in 0..n {
            let at = self_slots.iter().position(|&c| c as usize == k).filter(|_| written.len() == self_slots.len());
            let v = match at.map(|j| written[j]) {
                Some(R_STATIC) => STATIC,
                Some(c) if (c as usize) < self.rg.lts.len() => self.rg.lts[c as usize],
                _ => {
                    // (one of the trait's arguments: the lifetime the path gives there)
                    let l = trait_lts.iter().position(|&c| c as usize == k).filter(|_| tr_lts.len() == trait_lts.len()).map(|j| tr_lts[j]);
                    match l {
                        Some("'static") => STATIC,
                        Some(l) => self.rg.lt_names.iter().position(|x| x == l).and_then(|i| self.rg.lts.get(i).copied()).unwrap_or_else(|| self.rg.var()),
                        None => self.rg.var(),
                    }
                }
            };
            lts.push(v);
        }
        // (the impl's types are well formed, as it assumes: `impl<'a, 'b> Evil<'a, 'b> { const C: fn(&'b u32) -> &'a u32 }` of a
        // `struct Evil<'a, 'b: 'a>`)
        for (syntax, codes) in types {
            if let Ok(ty) = prog.resolve_env(syntax, &crate::program::TyEnv::default())
                && let Some(tree) = self.rg.instantiate(prog, ty, Some(codes), &lts, &[], &mut |me| me.var())
            {
                self.rg.wf(prog, ty, &tree, super::borrowck::pos(e));
            }
        }
        let codes = codes.clone();
        if let Some(tree) = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var()) {
            self.rg.calls.insert(e as *const Expr as usize, (t, tree));
        }
    }

    pub(crate) fn rg_begin_closure(&mut self, params: &[(Loc, Ty)]) {
        let prog = self.prog;
        let Some(clo) = self.rg.closure.clone() else { return };
        let codes = &clo.codes;
        if codes.len() != params.len() + 1 {
            self.rg.on = false;
            return;
        }
        let mut rg = std::mem::take(&mut self.rg);
        rg.in_closure = true;
        rg.async_closure = clo.async_body;
        let reg = |rg: &mut RgSt, c: u8| -> u32 { rg.clo_reg(c) };
        // (the function's named lifetimes, as a `let` annotation in the closure names them)
        for (n, c) in &clo.lts {
            let v = reg(&mut rg, *c);
            rg.lt_names.push(n.clone());
            rg.lts.push(v);
            if let Some(u) = rg.univ.iter_mut().find(|u| u.0 == v) {
                u.1 = n.clone();
            }
        }
        // (an `async fn`'s body: the fn's placeholders, of its regions)
        for &(sid, c) in &clo.ph {
            let v = reg(&mut rg, c);
            if let Some(u) = rg.univ.iter_mut().find(|u| u.0 == v) {
                u.1 = prog.structs[sid as usize].name.clone();
            }
            rg.ph.push((sid, v));
        }
        // (the function's impl's self type: `Self { .. }` in the closure is of its regions)
        if let Some((t, cs)) = &clo.self_tree {
            let tr: RT = cs.iter().map(|&c| reg(&mut rg, c)).collect();
            rg.self_tree = Some((*t, tr));
        }
        let mut trees = vec![];
        for (i, &(loc, t)) in params.iter().enumerate() {
            let tr: RT = codes[i].iter().map(|&c| reg(&mut rg, c)).collect();
            if count(prog, t, 0) != Some(tr.len()) {
                self.rg = rg;
                self.rg.on = false;
                return;
            }
            trees.push((loc, t, tr));
        }
        let rtr: RT = codes[params.len()].iter().map(|&c| reg(&mut rg, c)).collect();
        // Only named lifetimes from the callee can stand for a lifetime of the enclosing function.
        rg.named_external = rg.clo_regs.iter().filter(|(c, _)| clo.named_external_regions.contains(c))
            .map(|&(_, region)| region).collect();
        // (the environment is borrowed from outside)
        let env = rg.var();
        rg.univ.push((env, "'_".to_string()));
        rg.externals.push(env);
        rg.env_r = env;
        for (loc, t, tr) in trees {
            rg.implied(prog, t, &tr, 0);
            rg.locals.insert(loc, tr);
        }
        if count(prog, self.ret, 0) == Some(rtr.len()) {
            rg.ret = Some(rtr);
        }
        // (an `async fn`'s body whose output is an `impl Trait` (CloRg::opaque): its result is the hidden type, of
        // regions of its own, not the fn's: before edition 2024 each is one of the lifetimes the bounds name or
        // 'static (rustc's member constraints, E0700: `async fn f(x: &u8) -> impl Sized { x }`), and each outlives a
        // `+ 'a` bound's region (E0309 of a type parameter); reported at the fn's body, as rustc does. Not one that
        // holds a closure, whose tree is of its captures)
        if let Some(op) = clo.opaque.as_ref().filter(|_| !holds_closure(prog, self.ret, 0)) {
            if let Some(tr) = rg.fresh(prog, self.ret).filter(|t| !t.is_empty()) {
                if let Some(cs) = &op.choices {
                    let mut choices: Vec<u32> = cs.iter().map(|&c| reg(&mut rg, c)).collect();
                    choices.push(STATIC);
                    rg.members = tr.clone();
                    rg.member_choices = choices;
                    rg.member_at = Some(op.at);
                }
                rg.opaque_lt_r = op.outlives.iter().map(|&c| reg(&mut rg, c)).collect();
                rg.opaque_at = Some(op.at);
                rg.ret = Some(tr);
            }
        }
        // (regions from outside the closure: what the caller knows of them is not known here, nor needed; but the
        // function's own regions are related as it knows)
        let ex = rg.externals.clone();
        for &a in &ex {
            for &b in &ex {
                rg.known.push((a, b));
            }
        }
        for &(a, b) in &clo.known {
            let (x, y) = (reg(&mut rg, a), reg(&mut rg, b));
            rg.known.push((x, y));
        }
        for &(a, b) in &clo.open {
            let (x, y) = (reg(&mut rg, a), reg(&mut rg, b));
            rg.open.push((x, y));
        }
        self.rg = rg;
    }

    /// A capture of the closure being checked, bound at loc: its regions are from outside, and it is reached through
    /// the environment
    pub(crate) fn rg_capture(&mut self, i: usize, loc: Loc, t: Ty) {
        if !self.rg_on() || self.rg.closure.is_none() {
            return;
        }
        let prog = self.prog;
        // (its regions that are of the function the closure is in: those)
        let (mark, codes, independent) = cap_split(self.rg.closure.as_ref().and_then(|c| c.caps.get(i).cloned().flatten()));
        // (a region of a local of the function the closure is in: from outside, related to the others from outside as
        // the function relates them, not known here; a placeholder of the closure's signature must not flow into it
        // ("borrowed data escapes outside of closure": `ay = z` with `ay = &y` captured and z of a `&isize` the bound
        // or the annotation binds))
        let cap = |rg: &mut RgSt| -> u32 {
            let v = rg.var();
            for a in rg.externals.clone() {
                rg.known.push((a, v));
                rg.known.push((v, a));
            }
            rg.univ.push((v, "'_".to_string()));
            rg.externals.push(v);
            rg.cap_regions.push(v);
            v
        };
        // (a type parameter's placeholder the function bounds by 'static (`P: 'static`): its region is 'static here
        // too, as the function knows it (`move || Box::new(W(p)) as Box<dyn Tr + 'static>`))
        let static_ph = match t {
            Ty::Struct(s) if prog.structs[s as usize].placeholder.is_some() => placeholder_static_bound(prog, s),
            _ => false,
        };
        let bound_slots = mark.as_ref().and_then(|mask| callable_input_slots(prog, t, mask, independent));
        let bound_input = |rg: &mut RgSt, i| {
            bound_slots.as_ref().filter(|slots| slots.contains(&i)).map(|_| {
                let v = rg.var();
                rg.late_bound.push(v);
                v
            })
        };
        let tr = match codes {
            _ if static_ph && count(prog, t, 0) == Some(1) => Some(vec![STATIC]),
            // Use the recorded lifetimes for the parts of the argument type
            // that the callable bound did not bind.
            Some(cs) if count(prog, t, 0) == Some(cs.len()) => {
                let mut binders = Vec::new();
                Some(cs.iter().enumerate().map(|(i, &c)| {
                    if let Some(v) = bound_input(&mut self.rg, i) {
                        return v;
                    }
                    match c {
                        R_ELIDED => cap(&mut self.rg),
                        c if c < CAP_BOUND_END => {
                            if let Some(&(_, v)) = binders.iter().find(|(b, _)| *b == c) {
                                return v;
                            }
                            let v = self.rg.var();
                            self.rg.late_bound.push(v);
                            binders.push((c, v));
                            v
                        }
                        _ => self.rg.clo_reg(c),
                    }
                }).collect())
            }
            _ => self.rg.fresh(prog, t).map(|tr| {
                tr.iter().enumerate().map(|(i, _)| bound_input(&mut self.rg, i).unwrap_or_else(|| cap(&mut self.rg))).collect()
            }),
        };
        if let Some(tr) = tr {
            self.rg.locals.insert(loc, tr);
            self.rg.cap_locs.push(loc);
        }
    }

    /// A closure's value of type t: what it captures by value, and borrows of what it captures by reference
    pub(crate) fn rg_closure(&mut self, c: &Expr, t: Ty) {
        if !self.rg_on() {
            return;
        }
        let prog = self.prog;
        let Ty::Struct(sid) = t else { return };
        let Some(cd) = prog.closure_of_struct.get(&prog.base_of(sid)).and_then(|cid| prog.closures.get(cid)) else { return };
        let sp = super::borrowck::pos(c);
        let mut tree = vec![];
        let args = &prog.structs[sid as usize].args;
        for (i, n) in cd.captures.iter().enumerate() {
            let seg = crate::parse::Seg { name: n.clone(), args: vec![], fn_args: None, text: n.clone() };
            let p = Expr::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() });
            let field = cd.projected_field(args, i);
            // (a dotted path, `inner.zone`: a field of each field before it)
            let p = match field {
                Some("*") => p,
                Some("**") => Expr::Unary("*".into(), Box::new(p), Default::default()),
                _ => field.into_iter().flat_map(|field| field.split('.'))
                    .fold(p, |p, part| Expr::Field(Box::new(p), part.to_owned(), Default::default())),
            };
            let Some((_, tr, derefs)) = self.rt_place(&p) else { return };
            // (one the instance holds by value where the summary did not say so (typed_capture_move): its type's
            // regions, not a loan of the local)
            let typed_move = !matches!(args.get(cd.n_parent + i), None | Some(Ty::Ptr(true, _)));
            if field.is_none() && !cd.moved.get(i).copied().unwrap_or(false) && !typed_move {
                let r = self.rg.var();
                if derefs.is_empty() {
                    // (the borrow is the closure's; it is reported where the body uses it first, as rustc does)
                    let mut uses = vec![];
                    if let Expr::Closure(_, _, _, body, _) = c {
                        self.bk_cap_paths(body, n, &mut uses);
                    }
                    let at = uses.iter().map(|u| u.3).filter(|s| s.line != 0).min_by_key(|s| (s.line, s.col)).unwrap_or(sp);
                    self.rg.loans.push((r, n.clone(), at));
                }
                for d in derefs {
                    self.rg.edge(d, r, sp);
                }
                tree.push(r);
            }
            tree.extend(tr);
        }
        if count(prog, t, 0) == Some(tree.len()) {
            self.rg.calls.insert(c as *const Expr as usize, (t, tree));
        }
    }

    /// An `async move` block c given for a type parameter the callee bounds by 'static (`require_static(async move {
    /// &self; })`): its future holds what the block captures, so each region of those outlives 'static (rustc's E0521
    /// or E0597, async-await/issues/issue-72312.rs). The future's type, `__AsyncFut<T>`, has none of them. (A block
    /// without `move` borrows what it captures: Cx::check_static_async_block)
    pub(crate) fn rg_static_async_block(&mut self, c: &Expr, sp: Sp) {
        if !self.rg_on() {
            return;
        }
        for n in crate::ast_closure::free_vars(c) {
            let seg = crate::parse::Seg { name: n.clone(), args: vec![], fn_args: None, text: n };
            let p = Expr::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() });
            let Some((_, tr, _)) = self.rt_place(&p) else { continue };
            for r in tr {
                self.rg.edge(r, STATIC, sp);
            }
        }
    }

    /// An array literal of type t: every element flows into the element's tree
    /// `[x; n]` with two or more copies of a value that is no constant: its type must be Copy, which the program's
    /// impl may be for 'static lifetimes only (`impl Copy for Foo<'static>`, Program::static_copy): `[mk_foo::<'a>();
    /// 100]` needs `'a` to be `'static`
    pub(crate) fn rg_repeat_copy(&mut self, x: &Expr) {
        if !self.rg_on() || self.prog.static_copy.is_empty() {
            return;
        }
        let Some((Ty::Struct(sid), xt)) = self.rt_expr(x) else { return };
        if !self.prog.static_copy.contains(&self.prog.base_of(sid)) {
            return;
        }
        let sp = super::borrowck::pos(x);
        for &r in &xt {
            self.rg.edge(r, STATIC, sp);
        }
    }

    pub(crate) fn rg_array(&mut self, e: &Expr, t: Ty) {
        if !self.rg_on() {
            return;
        }
        let (Expr::Array(xs), Ty::Array(et, _)) = (e, t) else { return };
        let prog = self.prog;
        let Some(tree) = self.rg.fresh(prog, t) else { return };
        for x in xs {
            if let Some((xty, xt)) = self.rt_expr(x) {
                self.rg.flow(prog, xty, *et, &xt, &tree, super::borrowck::pos(x));
            }
        }
        self.rg.calls.insert(e as *const Expr as usize, (t, tree));
    }

    /// A builtin method of a reference (`buf.split_at(2)` of a slice, `s.trim()`): the references in its result (of
    /// type t) borrow what the receiver does
    pub(crate) fn rg_builtin(&mut self, e: &Expr, recv: &Expr, t: Ty) {
        if !self.rg_on() {
            return;
        }
        let prog = self.prog;
        let Some(n) = count(prog, t, 0).filter(|&n| n > 0) else { return };
        let Some((rt @ Ty::Ref(..), rtr)) = self.rt_expr(recv) else { return };
        // (through the references the receiver is reached by (`s.split_at(i)` with `s: &'m mut &'a [u8]`, `&**s`): the
        // reborrow lives as long as the innermost one, and through a `&mut` no longer than the one it is behind, up to
        // a shared one (quick-xml's `self.split_at(i)` in `impl XmlSource<'a> for &'a [u8]`, for 'a))
        let mut layers = vec![];
        let (mut lt, mut k) = (rt, 0);
        while let Ty::Ref(m, i) = lt {
            let Some(&lr) = rtr.get(k) else { return };
            layers.push((m, lr));
            lt = *i;
            k += 1;
        }
        let mut ds = vec![];
        for &(m, lr) in layers.iter().rev() {
            ds.push(lr);
            if !m {
                break;
            }
        }
        let r = match ds.as_slice() {
            [] => return,
            [one] => *one,
            _ => {
                let v = self.rg.var();
                let sp = super::borrowck::pos(recv);
                for d in ds {
                    self.rg.edge(d, v, sp);
                }
                v
            }
        };
        // Slice methods reached through Vec's Deref still return views of
        // the same elements. The vector has no additional lifetime slots.
        if let Ty::Struct(sid) = lt && self.std_struct_name(sid) == "Vec"
            && let [elem] = prog.structs[sid as usize].args.as_slice()
            && lts_of(prog, prog.base_of(sid)) == 0
        {
            lt = Ty::Slice(crate::types::intern(*elem));
        }
        // A reference to Pin<Box<[T; N]>> borrows the pin for iteration,
        // while references inside T keep their own lifetimes. For Pin<&[T]>
        // the inner pointer also contributes one region before T's.
        if matches!(e, Expr::MethodCall(_, name, ..) if name == "iter")
            && let Ty::Struct(pin) = lt
            && prog.is_prelude_pin(pin)
            && let Some(sequence @ (Ty::Slice(_) | Ty::Array(..))) = prog.unchecked_index_pointee(lt, false)
        {
            if matches!(prog.structs[pin as usize].args.as_slice(), [Ty::Ref(..)]) && k < rtr.len() {
                k += 1;
            }
            lt = sequence;
        }
        let tree = if let (Ty::Struct(sid), Expr::MethodCall(_, name, _, _, _)) = (t, e)
            && name == "iter" && self.std_struct_name(sid) == "Iter"
            && matches!(lt, Ty::Slice(_) | Ty::Array(..))
            && rtr.len() - k + 1 == n
        {
            // The iterator's own lifetime is the borrow of the slice. Its element
            // type keeps the regions stored in the slice, in their original order.
            let mut tree = vec![r];
            tree.extend_from_slice(&rtr[k..]);
            tree
        } else if let (Ty::Struct(sid), Expr::MethodCall(_, name, _, _, _)) = (t, e)
            && matches!(name.as_str(), "to_vec" | "to_owned") && self.std_struct_name(sid) == "Vec"
            && let Ty::Slice(elem) | Ty::Array(elem, _) = lt
            && prog.structs[sid as usize].args.as_slice() == [*elem] && rtr.len() - k == n
        {
            // Copying the elements preserves their lifetimes independently
            // of the borrow of the source slice.
            rtr[k..].to_vec()
        } else if let (Ty::Struct(sid), Expr::MethodCall(_, name, _, args, _)) = (t, e)
            && name == "split" && prog.structs[prog.base_of(sid) as usize].name == "SplitChars"
        {
            // `Split<'text, &[char]>` borrows the separator for its own lifetime.
            let mut tree = vec![r];
            if let Some((_, pat)) = args.first().and_then(|p| self.rt_expr(p)) {
                tree.extend(pat);
            }
            if tree.len() != n {
                return;
            }
            tree
        } else if let (Ty::Box(inner), Ty::Ref(_, item)) = (lt, t)
            && inner == item && rtr.len() - k + 1 == n
        {
            // Borrowing the box does not shorten lifetimes inside its contents.
            let mut tree = vec![r];
            tree.extend_from_slice(&rtr[k..]);
            tree
        } else if let Ty::Slice(elem) | Ty::Array(elem, _) = lt
            && rtr.len() > k
            && let Some(tree) = Self::builtin_elem_tree(prog, t, *elem, r, &rtr[k..])
            && tree.len() == n
        {
            // A result made of references to the elements (`l.get(i)`, `l.first()`, `l.split_at(i)` of
            // `&[&'data [u8]]`): the references borrow the receiver, the elements keep the regions stored in the
            // slice (object's `libraries.get(index).copied()` is a `&'data [u8]`)
            tree
        } else {
            // (a placeholder's region in the result is its own, not the receiver's: `v.iter()` of `&[T]` is `Iter<T>`)
            let mut tree = match self.rg.fresh(prog, t).filter(|_| !self.rg.ph.is_empty()) {
                Some(tr) => tr.into_iter().map(|v| if self.rg.ph.iter().any(|x| x.1 == v) { v } else { r }).collect(),
                None => vec![r; n],
            };
            // (nor a fn pointer's signature's, which its caller gives it (fn_ptr_slots): `a.split(is_newline)` as a
            // `Split<'e, u8, fn(&u8) -> bool>`, whose `&u8` the type binds; tar's `split(is_newline)` in pax.rs)
            let mut fp = Vec::with_capacity(n);
            if fn_ptr_slots(prog, t, 0, false, &mut fp).is_some() && fp.len() == tree.len() {
                for (v, f) in tree.iter_mut().zip(fp) {
                    if f {
                        *v = self.rg.var();
                    }
                }
            }
            tree
        };
        self.rg.calls.insert(e as *const Expr as usize, (t, tree));
    }

    /// The tree of a builtin slice method's result t built of references to the slice's elements (elem, whose
    /// regions are etr) and slices of them: each reference borrows r, each element is etr. None for any other
    /// shape (a struct but Option, a type that holds regions of its own)
    fn builtin_elem_tree(prog: &Program, t: Ty, elem: Ty, r: u32, etr: &[u32]) -> Option<Vec<u32>> {
        if t == elem {
            return Some(etr.to_vec());
        }
        if count(prog, t, 0) == Some(0) {
            return Some(vec![]);
        }
        match t {
            Ty::Ref(_, i) => {
                let mut tree = vec![r];
                tree.extend(Self::builtin_elem_tree(prog, *i, elem, r, etr)?);
                Some(tree)
            }
            Ty::Slice(i) | Ty::Array(i, _) if *i == elem => Some(etr.to_vec()),
            // (a tuple or an Option: its arguments' trees, side by side)
            Ty::Struct(sid) => {
                let (sd, base, _) = adt(prog, sid);
                if !(prog.is_tuple(sid) || prog.structs[base as usize].name == "Option")
                    || lts_of(prog, base) != 0
                    || prog.closure_of_struct.contains_key(&base)
                {
                    return None;
                }
                let mut tree = vec![];
                for &a in &sd.args {
                    tree.extend(Self::builtin_elem_tree(prog, a, elem, r, etr)?);
                }
                Some(tree)
            }
            _ => None,
        }
    }

    /// `Box::new(x)` (x of type t): the box's tree is x's
    pub(crate) fn rg_box(&mut self, c: &Expr, x: &Expr, t: Ty) {
        if !self.rg_on() {
            return;
        }
        if let Some((_, tr)) = self.rt_expr(x) {
            self.rg.calls.insert(c as *const Expr as usize, (Ty::Box(crate::types::intern(t)), tr));
        }
    }

    /// A variant's value of type t (`Some(x)`, `None`): a fresh tree, the fields' values flow into its fields; kept as
    /// a call's result (see rg_took_call)
    pub(crate) fn rg_variant(&mut self, t: Ty, vi: usize, args: &[(usize, &Expr)]) {
        self.rg_variants(t, &[vi], args);
    }

    pub(crate) fn rg_variants(&mut self, t: Ty, variants: &[usize], args: &[(usize, &Expr)]) {
        if !self.rg_on() {
            return;
        }
        // (nothing a field's call left is this value's)
        self.rg.last_call = None;
        let Ty::Struct(sid) = t else { return };
        let prog = self.prog;
        let Some(tree) = self.rg.fresh(prog, t) else { return };
        let sd = &prog.structs[sid as usize];
        for &vi in variants {
            let Some(v) = sd.variants.get(vi) else { return };
            let off: usize = sd.fields.len() + sd.variants[..vi].iter().map(|v| v.fields.len()).sum::<usize>();
            let fts: Vec<Ty> = v.fields.iter().map(|f| f.1).collect();
            for &(fi, ex) in args {
                let (Some(&ft), Some(ftr)) = (fts.get(fi), self.rg.field(prog, sid, off + fi, &tree)) else { continue };
                if let Some((vt, vtr)) = self.rt_expr(ex) {
                    self.rg.flow(prog, vt, ft, &vtr, &ftr, super::borrowck::pos(ex));
                }
            }
        }
        self.rg.last_call = Some((self.rg.depth + 1, t, tree));
    }

    /// `for pat in e` binds items of type vt: of a Vec, an array or a slice (or a reference to one), its elements' tree
    /// (and the reference's region): the pattern's
    pub(crate) fn rg_for_item(&mut self, f: &Expr, vt: Ty) {
        if !self.rg_on() {
            return;
        }
        let Expr::For(_, _, x, _) = f else { return };
        let Some((it, itr)) = self.rt_expr(x) else { return };
        let prog = self.prog;
        let elem = |t: Ty| match t {
            Ty::Array(e, _) | Ty::Slice(e) => Some(*e),
            Ty::Struct(sid) if prog.structs[prog.base_of(sid) as usize].name == "Vec" && prog.structs[sid as usize].args.len() == 1 && lts_of(prog, prog.base_of(sid)) == 0 => Some(prog.structs[sid as usize].args[0]),
            _ => None,
        };
        let ok = match (it, vt) {
            (Ty::Ref(_, i), Ty::Ref(_, e)) => elem(*i) == Some(*e),
            (t, e) => elem(t) == Some(e),
        };
        if ok && count(prog, vt, 0) == Some(itr.len()) {
            self.rg.pat = Some((vt, itr));
        }
    }

    /// The element type and tree of an array or a slice matched (through references, as default binding modes)
    pub(crate) fn rg_slice_elem(&mut self, p: (Ty, RT)) -> Option<(Ty, RT)> {
        let (mut t, mut tr) = p;
        loop {
            match t {
                Ty::Ref(_, i) => {
                    self.rg.pat_ref = Some(*tr.first()?);
                    tr.remove(0);
                    t = *i;
                }
                Ty::Array(e, _) | Ty::Slice(e) => return Some((*e, tr)),
                _ => return None,
            }
        }
    }

    /// The pattern matches through references (default binding modes) down to a value of type t
    pub(crate) fn rg_pat_align(&mut self, t: Ty) {
        let Some((mut pt, mut tr)) = self.rg.pat.take() else { return };
        while pt != t {
            let Ty::Ref(_, i) = pt else { return };
            let Some(&r) = tr.first() else { return };
            self.rg.pat_ref = Some(r);
            tr.remove(0);
            pt = *i;
        }
        self.rg.pat = Some((pt, tr));
    }

    /// The constant value must be usable at the scrutinee's type. A
    /// qualified path can supply lifetimes shorter than the scrutinee's.
    pub(crate) fn rg_const_pattern(&mut self, e: &Expr) {
        if !self.rg_on() {
            // A qualified constant may be the first explicit region in the
            // function. Its scrutinee has already been lowered, so collect
            // the loan and its variance edges from the start of the body.
            if self.rg.eligible && !self.rg.force && self.inline_depth == 0
                && let Expr::Path(Some(_), path) = e
                && path.segs.iter().flat_map(|s| &s.args).any(|arg| matches!(arg, GArg::Lifetime(l) if l != "'_"))
            {
                self.rg.rerun = true;
            }
            return;
        }
        let Some((ty, scrut)) = self.rg.pat.clone() else { return };
        let Some((ct, value)) = self.rt_expr(e) else { return };
        if ct == ty {
            self.rg.relate(self.prog, ty, &value, &scrut, epos(e));
        }
    }

    /// A pattern's path writes lifetimes (`Foo::Bar::<'static> { .. }`, a type annotation): the value it matches is
    /// of that type, its regions outlive them
    pub(crate) fn rg_pat_lifetimes(&mut self, path: &crate::parse::Path) {
        if !self.rg_on() {
            return;
        }
        let ls: Vec<&String> = path.segs.iter().flat_map(|s| s.args.iter()).filter_map(|a| if let GArg::Lifetime(l) = a { Some(l) } else { None }).collect();
        if ls.is_empty() {
            return;
        }
        let Some((Ty::Struct(sid), tr)) = self.rg.pat.clone() else { return };
        let prog = self.prog;
        let Some((own, _)) = self.rg.split_adt(prog, sid, &tr) else { return };
        if own.len() != ls.len() {
            return;
        }
        let sp = path.pos;
        for (&r, l) in own.iter().zip(ls) {
            let to = match l.as_str() {
                "'static" => STATIC,
                l => match self.rg.lt_names.iter().position(|x| x == l) {
                    Some(i) => self.rg.lts[i],
                    None => continue,
                },
            };
            self.rg.edge(r, to, sp);
        }
    }

    /// Descend into field fi of the value the pattern matches (of type parent; vi: the variant); returns what to
    /// restore
    pub(crate) fn rg_pat_field(&mut self, parent: Ty, vi: Option<usize>, fi: usize) -> (Option<(Ty, RT)>, Option<u32>) {
        let saved = (self.rg.pat.clone(), self.rg.pat_ref);
        let prog = self.prog;
        let next = (|| {
            let (pt, tr) = self.rg.pat.clone()?;
            let Ty::Struct(sid) = pt else { return None };
            if pt != parent {
                return None;
            }
            let sd = &prog.structs[sid as usize];
            if prog.is_tuple(sid) {
                let (_, args) = self.rg.split_adt(prog, sid, &tr)?;
                return Some((*sd.args.get(fi)?, args.get(fi)?.clone()?));
            }
            let (off, ft) = match vi {
                Some(vi) => (sd.fields.len() + sd.variants[..vi].iter().map(|v| v.fields.len()).sum::<usize>() + fi, sd.variants.get(vi)?.fields.get(fi)?.1),
                None => (fi, sd.fields.get(fi)?.1),
            };
            let ftr = self.rg.field(prog, sid, off, &tr)?;
            Some((ft, ftr))
        })();
        if debug() {
            eprintln!("rg_pat_field {:?} vi={vi:?} fi={fi}: {:?} -> {:?}", self.prog.tn(parent), saved.0.as_ref().map(|x| (self.prog.tn(x.0), x.1.clone())), next.as_ref().map(|x| x.1.clone()));
        }
        self.rg.pat = next;
        saved
    }

    /// The pattern binds name (by_ref: by reference, through the reference matched last)
    pub(crate) fn rg_pat_bind(&mut self, name: &str, by_ref: bool) {
        let Some((_, tr)) = self.rg.pat.clone() else { return };
        let Some((loc, t)) = self.lookup(name) else { return };
        if by_ref && matches!(t, Ty::Ref(true, _)) && self.rg.pat_ref.is_none()
            && let Some(path) = &self.bk.pat_path
            && self.bk.params.contains(&path.local)
            && self.bk.locals[path.local as usize].name.starts_with("__exr_arg")
            && let Some(at) = self.at_pat_at
        {
            self.rg.ref_mut_params.push((loc, at));
        }
        let tree = if by_ref {
            // (by the reference matched through, or a `ref` binding's own borrow: a region of its own, a loan of the
            // place matched when the function owns it (`|ref line: String| ..`, `let ref r = s;`))
            let r = match self.rg.pat_ref {
                Some(r) => r,
                None => {
                    let r = self.rg.var();
                    // (the place the borrow check has the pattern at: one the function owns, through no reference
                    // (it drops the place where a pattern matches through one: `|&ref x| ..`, `match self { S(ref
                    // x) => .. }` of `self: &S`))
                    if let Some(pp) = self.bk.pat_path.as_ref().filter(|pp| pp.proj.iter().all(|x| matches!(x, super::borrowck::Proj::Field(_) | super::borrowck::Proj::Deref(true)))) {
                        let n = super::borrowck::path_str(&self.bk.locals, pp);
                        let sp = self.bk.locals.get(pp.local as usize).map(|l| l.decl).unwrap_or(super::SP);
                        self.rg.loans.push((r, n, sp));
                    }
                    r
                }
            };
            let mut v = vec![r];
            v.extend(tr);
            v
        } else {
            tr
        };
        if count(self.prog, t, 0) == Some(tree.len()) {
            self.rg.locals.insert(loc, tree);
        }
    }

    /// The tree of e, kept while what it names is in scope (an arm's or a block's value, related after the match or
    /// block is lowered)
    pub(crate) fn rg_keep(&mut self, e: &Expr) {
        if !self.rg_on() || self.rg.calls.contains_key(&(e as *const Expr as usize)) {
            return;
        }
        if let Some(t) = self.rt_expr(e) {
            self.rg.calls.insert(e as *const Expr as usize, t);
        }
    }

    /// Keep the tree of the call just lowered, as the value of e
    /// A value of an ADT whose field nests two of its lifetimes (`p: &'a mut &'b i32`) relates the borrows it is
    /// built from (a method may store one through the other): the region check of a function the gate left out is
    /// turned on before its fields are lowered, from the function's start if a local bound before has no tree
    /// (nll/capture-ref-in-struct.rs)
    pub(crate) fn rg_adt_on(&mut self, base: u32) {
        if self.rg.on || !self.rg.eligible || self.inline_depth != 0 {
            return;
        }
        let Some(r) = self.prog.adt_regions.get(&base) else { return };
        // (or a field borrowed for a lifetime its referent's type names too (`struct P<'a>(&'a mut &'a str)`): the
        // borrow given it may last as long as the borrowed place's own type does, as a call's (callee_ties_place))
        let ties = || r.fields.iter().any(|f| f.first().is_some_and(|&c| c < R_STATIC && f[1..].contains(&c)));
        if r.lts.is_empty() || (r.lts.len() < 2 && !ties()) {
            return;
        }
        let nests = r.fields.iter().any(|f| {
            let mut first = None;
            f.iter().any(|&c| c < R_STATIC && *first.get_or_insert(c) != c)
        });
        if nests || ties() {
            self.rg_late_on();
        }
    }

    /// A constructor's path that writes lifetimes turns the region check on, before what it holds is lowered
    pub(crate) fn rg_written_on(&mut self, path: &crate::parse::Path) {
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && path.segs.iter().any(|s| !s.args.is_empty()) && crate::regions::path_names_lt(path) {
            self.rg_late_on();
        }
    }

    /// A constructor's path writes lifetimes (`SomeEnum::SomeVariant::<&'static u32>(&c)`, `S::<&'a u32> { .. }`,
    /// `E::Unit::<Cell<&'a u32>>`): the value built (its tree, kept at e) is of the type written. What it holds flows
    /// into that type, and the value is of it from here on
    pub(crate) fn rg_written_ctor(&mut self, e: &Expr, path: &crate::parse::Path) {
        if !self.rg_on() || path.segs.iter().all(|s| s.args.is_empty()) || !crate::regions::path_names_lt(path) {
            return;
        }
        let key = e as *const Expr as usize;
        let Some((t, tr)) = self.rg.calls.get(&key).cloned() else { return };
        let (Ty::Struct(sid), Some(seg)) = (t, path.segs.iter().rev().find(|s| !s.args.is_empty())) else { return };
        let prog = self.prog;
        // (the arguments of the segment that has them (the enum's or the variant's), on the type's name)
        let mut seg = seg.clone();
        seg.name = prog.structs[prog.base_of(sid) as usize].name.clone();
        let pt = PTy::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg], pos: path.pos });
        let mut s = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
        let mut codes = vec![];
        s.slots(&pt, false, &mut codes);
        let lts = self.rg.lts.clone();
        self.rg.dyn_infer = true;
        let w = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var());
        self.rg.dyn_infer = false;
        let Some(w) = w.filter(|w| w.len() == tr.len()) else { return };
        // (not its well-formedness: that may rest on implied bounds the check does not know, as of a normalized
        // parameter's type (implied-bounds/normalization.rs: `None::<&'a A>`))
        let sp = super::borrowck::pos(e);
        self.rg.flow(prog, t, t, &tr, &w, sp);
        self.rg.calls.insert(key, (t, w));
    }

    /// After `e` was lowered as another expression (`(&*x).m()`, `<u8 as X>::m(x)`), evaluated at this depth: the
    /// tree of the call that was taken last, of the type of e's value, is e's too, where that call is an expression
    /// the lowering made (kept since kept0), not one that e holds (a receiver `id(x)`). took0: rg.last_took before e
    /// (taken)
    pub(crate) fn rg_alias_lowered(&mut self, e: &Expr, took0: Option<(usize, u32)>, kept0: usize, ty: Option<Ty>) {
        let ek = e as *const Expr as usize;
        match self.rg.last_took {
            Some((k, d)) if k != ek && d == self.rg.depth && self.rg.on => {
                let lowered = self.keep.get(kept0..).is_some_and(|ks| ks.iter().any(|b| &**b as *const Expr as usize == k));
                if let Some(x) = self.rg.calls.get(&k).cloned().filter(|x| lowered && ty == Some(x.0)) {
                    self.rg.calls.entry(ek).or_insert(x);
                    self.rg.last_took = Some((ek, d));
                }
            }
            None => self.rg.last_took = took0,
            _ => {}
        }
    }

    /// The tree of the call `from` is also `to`'s, an expression lowered as it (rt_expr reads either)
    pub(crate) fn rg_alias_call(&mut self, from: &Expr, to: &Expr) {
        if !self.rg.on {
            return;
        }
        if let Some(x) = self.rg.calls.get(&(from as *const Expr as usize)).cloned() {
            self.rg.calls.entry(to as *const Expr as usize).or_insert(x);
        }
    }

    pub(crate) fn rg_took_call(&mut self, e: &Expr) {
        // (only the call made by this expression's own call_fn: one level below)
        // (read first: taking it would make the state of a check that wrote none)
        if self.rg.last_call.is_none() {
            return;
        }
        if let Some((d, t, tr)) = self.rg.last_call.take() {
            if d == self.rg.depth + 1 {
                self.rg.calls.insert(e as *const Expr as usize, (t, tr));
                self.rg.last_took = Some((e as *const Expr as usize, self.rg.depth));
            }
        }
    }

    /// Report what the constraints require
    pub(crate) fn rg_check(&mut self) -> super::R<()> {
        if debug() {
            eprintln!("regionck {}: on={} st={} univ={} edges={} loans={} missed={:?}", self.prog.names.get(self.rg.base as usize).map(|s| s.as_str()).unwrap_or("?"), self.rg.on, self.rg.has_st(), self.rg.univ.len(), self.rg.edges.len(), self.rg.loans.len(), self.rg.missed);
            if std::env::var_os("ZUSTC_RG_EDGES").is_some() {
                eprintln!("  univ {:?} loans {:?} edges {:?} ret {:?}", self.rg.univ, self.rg.loans.iter().map(|l| (l.0, &l.1)).collect::<Vec<_>>(), self.rg.edges.iter().map(|e| (e.0, e.1, e.2.line)).collect::<Vec<_>>(), self.rg.ret);
            }
        }
        if !self.rg.on {
            return Ok(());
        }
        if let Some(m) = self.rg.early_err.take() {
            return Err(self.at(Sp::default(), m));
        }
        match self.rg.check() {
            // (a placeholder's type by its parameter's name: `T`, `<T as Tr>::Out`, not `T#`)
            // (and a name the program shares with the prelude's, kept apart as `__u_Iter`, as written)
            Some((sp, m)) => Err(self.at(sp, if self.rg.ph.is_empty() { m } else { self.prog.rpitit_shown(m).replace("#`", "`").replace("#>", ">").replace("__u_", "") })),
            None => Ok(()),
        }
    }
}

/// The declaration in its trait of the method an impl's method implements (by name)
pub fn trait_decl_of(prog: &Program, mi: u32) -> Option<u32> {
    let ms = prog.sigs.get(mi as usize)?;
    let tr = ms.impl_trait.as_deref()?;
    let m = prog.names[mi as usize].rsplit("::").next()?.split('#').next()?;
    let ds = prog.traits.get(tr)?;
    ds.iter().copied().find(|&d| d != mi && prog.names[d as usize].rsplit("::").next() == Some(m))
}

/// An impl's method against its trait's declaration, by regions (rustc's "`impl` item signature doesn't match
/// `trait` item signature"): the declaration's regions are universal, the method's own lifetimes and elided regions
/// are variables; each of the declaration's parameters flows into the impl's, and the impl's result into the
/// declaration's. True when that needs a region of the declaration to outlive another it is not known to
/// (`fn foo<'a>(x: &'a i32, y: &'a i32) -> &'a i32` for `fn foo<'a>(x: &i32, y: &'a i32) -> &'a i32`). Not compared:
/// signatures that name the impl's or the trait's own lifetimes, or declare bounds among lifetimes, and parameters
/// whose types do not have as many regions on both sides (`Self`, a trait's type parameter)
/// An impl's `Self` and the trait's arguments its header gives (`impl HaveRelationship<&ProofReader> for Article`),
/// when one of them has a region and they are all elided: the header writes no lifetime (`'static`, `'a`) and the
/// impl declares none. None for two impls of the trait for the type (`impl Tr<&u8> for S`, `impl Tr<&u16> for S`)
fn header_targs(prog: &Program, ms: &crate::program::FnSig, mr: Option<&RSigSyn>) -> Option<(Ty, Vec<Ty>)> {
    let tr = ms.impl_trait.as_deref()?;
    let st = ms.self_ty?;
    if mr.is_some_and(|r| r.outer > 0) || prog.impl_targs_lts.contains(&(tr.to_string(), st)) {
        return None;
    }
    let mut es = prog.impl_targs.get(tr)?.iter().filter(|e| e.0 == st);
    let e = es.next()?;
    if es.next().is_some() {
        return None;
    }
    let regions = |t: Ty| count(prog, t, 0).is_some_and(|n| n > 0);
    if !regions(st) && !e.1.iter().any(|&t| regions(t)) {
        return None;
    }
    Some((st, e.1.clone()))
}

/// Whether an impl's method is less general in its regions than its trait's declaration: rustc's error for it, or
/// None
pub fn impl_sig_mismatch(prog: &Program, decl: u32, imp: u32) -> Option<&'static str> {
    let (ds, ms) = (&prog.sigs[decl as usize], &prog.sigs[imp as usize]);
    if ds.params.len() != ms.params.len() || ds.has_self != ms.has_self {
        return None;
    }
    let (dr, mr) = (ds.regions.as_deref(), ms.regions.as_deref());
    // (the trait's type parameters as the impl's header gives them: `To` of `fn get_relation(&self) -> To` is the
    // header's `&ProofReader` in `impl HaveRelationship<&ProofReader> for Article`)
    let hdr = header_targs(prog, ms, mr);
    // Named trait arguments are marked in the region codes. Anonymous and
    // static arguments can be present solely in the type name.
    fn written_dyn_region(prog: &Program, ty: Ty, depth: u8) -> bool {
        if depth > 24 { return false; }
        match ty {
            Ty::Dyn(name) => name.contains('\''),
            Ty::Ref(_, inner) | Ty::Ptr(_, inner) | Ty::Box(inner)
            | Ty::Slice(inner) | Ty::Array(inner, _) => written_dyn_region(prog, *inner, depth + 1),
            Ty::Struct(sid) => prog.structs[sid as usize].args.iter().any(|&arg| written_dyn_region(prog, arg, depth + 1)),
            _ => false,
        }
    }
    let different_object_regions = |decl: Ty, imp: Ty| {
        decl != imp && written_dyn_region(prog, decl, 0) && written_dyn_region(prog, imp, 0)
    };
    if dr.is_none() && mr.is_none() && hdr.is_none()
        && !ds.params.iter().zip(&ms.params).any(|(&d, &m)| different_object_regions(d, m))
        && !different_object_regions(ds.ret, ms.ret)
    {
        return None;
    }
    let bounded = !ds.comparable_method_regions() || !ms.comparable_method_regions();
    if bounded && (!ds.comparable_method_regions_bounded(false) || !ms.comparable_method_regions_bounded(false)) {
        return None;
    }
    fn codes(r: Option<&RSigSyn>, i: usize) -> Option<&[u8]> {
        r.map(|r| r.slots.get(i).map(|c| c.as_slice()).unwrap_or(&[]))
    }
    // (lifetimes bounded by one another or by 'static are early-bound: the impl's are the declaration's by their
    // places among them, which E0195 compares, with the same bounds (`fn foo<'a: 'static>(&'a self)` for `fn foo<'a:
    // 'static, 'late>(&'late self)`: the declaration's `&'late Self` does not outlive the impl's `&'static Self`,
    // impl-trait/in-trait/do-not-imply-from-trait-impl.rs). Not compared with other bounds. An outlives that only the
    // well-formedness of a projection's self type gives (`#wf`: `'b: 'a` of `<&'a &'b () as P>::X`) does not make its
    // lifetimes early-bound (RSigSyn::bounds_lifetime), and is left out)
    fn declared(r: &RSigSyn) -> impl Iterator<Item = (u8, u8)> + '_ {
        r.outlives.iter().copied().filter(|&(a, b)| !r.derived.iter().any(|d| d.0 == "#wf" && d.1 == a && d.2 == b))
    }
    let early = |r: Option<&RSigSyn>| -> Vec<u8> {
        let mut v: Vec<u8> = r.map(|r| declared(r).flat_map(|(a, b)| [a, b]).filter(|&c| c != R_STATIC).collect()).unwrap_or_default();
        v.sort_unstable();
        v.dedup();
        v
    };
    let (de, me) = (early(dr), early(mr));
    if de.len() != me.len() || (bounded && de.is_empty()) {
        return None;
    }
    if !de.is_empty() {
        let to_d = |c: u8| if c == R_STATIC { Some(R_STATIC) } else { me.iter().position(|&x| x == c).map(|k| de[k]) };
        let mut mo: Vec<(u8, u8)> = mr.map(|r| declared(r).filter_map(|(a, b)| Some((to_d(a)?, to_d(b)?))).collect()).unwrap_or_default();
        let mut d_o: Vec<(u8, u8)> = dr.map(|r| declared(r).collect()).unwrap_or_default();
        mo.sort_unstable();
        mo.dedup();
        d_o.sort_unstable();
        d_o.dedup();
        if mo != d_o {
            return None;
        }
    }
    let mut rg = RgSt::default();
    // (`Self` and the trait's type parameters (Param(0), Param(1), ..): their regions are the impl's, universal, each
    // elided one of the header its own lifetime parameter of the impl)
    let targs: Vec<Option<RT>> = match &hdr {
        Some((st, args)) => std::iter::once(st)
            .chain(args.iter())
            .map(|&t| {
                rg.instantiate(prog, t, None, &[], &[], &mut |me| {
                    let v = me.var();
                    me.univ.push((v, "'_".to_string()));
                    v
                })
            })
            .collect(),
        None => vec![],
    };
    let dl: Vec<u32> = dr.map(|r| r.lts.as_slice()).unwrap_or(&[]).iter().map(|l| {
        let v = rg.var();
        rg.univ.push((v, l.clone()));
        v
    }).collect();
    for &(a, b) in dr.map(|r| r.outlives.as_slice()).unwrap_or(&[]) {
        if let (Some(&x), Some(y)) = (dl.get(a as usize), if b == R_STATIC { Some(STATIC) } else { dl.get(b as usize).copied() }) {
            rg.known.push((x, y));
        }
    }
    let ml: Vec<u32> = (0..mr.map_or(0, |r| r.lts.len()))
        .map(|i| match me.iter().position(|&x| x as usize == i) {
            Some(k) => dl.get(de[k] as usize).copied().unwrap_or(STATIC),
            None => rg.var(),
        })
        .collect();
    let sp = super::SP;
    // The object region is in its tree. Its trait arguments remain in the type
    // name and are invariant, so add their equalities to the same region graph.
    let dyn_args = |rg: &mut RgSt, i, dt, mt, d_el, m_el| {
        let named = [codes(dr, i), codes(mr, i)].into_iter().flatten().any(|c| c.contains(&R_DYN_ARGS));
        if !named && !different_object_regions(dt, mt) {
            return Vec::new();
        }
        let input = i < ds.params.len();
        let dt = dyn_arg_tokens(&prog.tn(dt));
        let mt = dyn_arg_tokens(&prog.tn(mt));
        let lifetime = |rg: &mut RgSt, name: &str, r: Option<&RSigSyn>, lts: &[u32], elided, universal| {
            match name {
                "'static" => Some(STATIC),
                "'_" if input => {
                    let region = rg.var();
                    if universal { rg.univ.push((region, "'_".to_string())); }
                    Some(region)
                }
                "'_" => elided,
                _ => r?.lts.iter().position(|l| l == name).and_then(|i| lts.get(i).copied()),
            }
        };
        if dt.len() != mt.len() || !dt.iter().zip(&mt).all(|((d, di), (m, mi))| {
            d == m || di == mi && d.starts_with('\'') && m.starts_with('\'')
        }) {
            return Vec::new();
        }
        let mut pairs = Vec::new();
        for ((d, di), (m, mi)) in dt.iter().zip(&mt) {
            if !di || !mi || !d.starts_with('\'') || !m.starts_with('\'') { continue; }
            if let (Some(d), Some(m)) = (lifetime(rg, d, dr, &dl, d_el, true), lifetime(rg, m, mr, &ml, m_el, false)) {
                rg.constrain(d, m, Var::Inv, sp);
                pairs.push((d, m));
            }
        }
        pairs
    };
    let (mut d_in, mut m_in): (Vec<u32>, Vec<u32>) = (vec![], vec![]);
    let (mut d_self, mut m_self) = (None, None);
    for i in 0..ds.params.len() {
        let (dt, mt) = (ds.params[i], ms.params[i]);
        let Some(dtr) = rg.instantiate(prog, dt, codes(dr, i), &dl, &targs, &mut |me| {
            let v = me.var();
            me.univ.push((v, "'_".to_string()));
            v
        }) else {
            return None;
        };
        let Some(mtr) = rg.instantiate(prog, mt, codes(mr, i), &ml, &[], &mut |me| me.var()) else { return None };
        if dtr.len() != mtr.len() || count(prog, mt, 0) != Some(mtr.len()) {
            return None;
        }
        if i == 0 && ds.has_self && matches!(dt, Ty::Ref(..)) && matches!(mt, Ty::Ref(..)) {
            d_self = dtr.first().copied();
            m_self = mtr.first().copied();
        }
        // (`'static` too: the one region of the inputs, written or elided, is the result's elided one)
        d_in.extend(dtr.iter().copied());
        m_in.extend(mtr.iter().copied());
        rg.implied(prog, dt, &dtr, 0);
        rg.relate(prog, mt, &dtr, &mtr, sp);
        for (d, m) in dyn_args(&mut rg, i, dt, mt, None, None) {
            d_in.push(d);
            m_in.push(m);
        }
    }
    // (the results' elided regions: of `&self`, else of the one region of the parameters)
    let one = |v: &mut Vec<u32>| {
        v.sort();
        v.dedup();
        if v.len() == 1 { Some(v[0]) } else { None }
    };
    let (d_el, m_el) = (d_self.or_else(|| one(&mut d_in)), m_self.or_else(|| one(&mut m_in)));
    let mut bad = false;
    let n = ds.params.len();
    let dret = rg.instantiate(prog, ds.ret, codes(dr, n), &dl, &targs, &mut |_| d_el.unwrap_or_else(|| {
        bad = true;
        STATIC
    }));
    let mret = rg.instantiate(prog, ms.ret, codes(mr, n), &ml, &[], &mut |_| m_el.unwrap_or_else(|| {
        bad = true;
        STATIC
    }));
    // (results whose regions are not followed (`-> impl MkStatic` against `-> impl MkStatic + 'static`): the
    // parameters alone, whose constraints are some of all, and fail only where all would)
    match (dret, mret) {
        (Some(dret), Some(mret)) if !bad && dret.len() == mret.len() && count(prog, ms.ret, 0) == Some(mret.len()) => {
            rg.relate(prog, ms.ret, &mret, &dret, sp);
            dyn_args(&mut rg, n, ds.ret, ms.ret, d_el, m_el);
        }
        _ if !de.is_empty() => {}
        _ => return None,
    }
    // (rustc's words: with no early-bound lifetimes, "`impl` item signature doesn't match `trait` item signature";
    // with some, E0623 "lifetime mismatch" when the region that must outlive another and that other are both early-bound
    // lifetimes of the method's (`fn f<'x, 'y: 'x>(..) -> &'x u8` for `-> &'b u8`), else "method not compatible with
    // trait")
    let early_names: Vec<&str> = dr.map(|r| de.iter().filter_map(|&c| r.lts.get(c as usize)).map(String::as_str).collect()).unwrap_or_default();
    rg.check().map(|(_, msg)| {
        let names: Vec<&str> = msg.split('`').collect();
        if de.is_empty() {
            "`impl` item signature doesn't match `trait` item signature (E0308)"
        } else if matches!(names.as_slice(), [_, a, " must outlive ", b, ..] if early_names.contains(a) && early_names.contains(b)) {
            "lifetime mismatch (E0623)"
        } else {
            "method not compatible with trait (E0308)"
        }
    })
}

/// t holds a fn pointer type (`Option<fn()>`, `&fn(&u8)`)
/// The tokens of a type's text (lifetimes, names, punctuation; `->` one), each with whether it is inside the
/// arguments of a trait object (`dyn Foo<..>`, `dyn Fn(..)`), not its own `+ 'a`
fn dyn_arg_tokens(s: &str) -> Vec<(String, bool)> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut depth = 0usize;
    let mut dyn_at: Vec<usize> = vec![];
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        if c == '\'' || c.is_alphanumeric() || c == '_' {
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
        } else if c == '-' && cs.get(i) == Some(&'>') {
            i += 1;
        }
        let tok: String = cs[start..i].iter().collect();
        match tok.as_str() {
            "<" | "(" | "[" => depth += 1,
            ">" | ")" | "]" => {
                depth = depth.saturating_sub(1);
                while dyn_at.last().is_some_and(|&d| d > depth) {
                    dyn_at.pop();
                }
            }
            "dyn" => dyn_at.push(depth),
            _ => {}
        }
        let inside = dyn_at.iter().any(|&d| depth > d);
        out.push((tok, inside));
    }
    out
}

pub(crate) fn has_fn_ty(t: Ty, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    match t {
        Ty::Fn(_) => true,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => has_fn_ty(*i, depth + 1),
        _ => false,
    }
}

fn hr_proj_targ(prog: &Program, rg: &mut Rg, pt: &PTy, t: Ty, sp: Sp) -> Option<RT> {
    let Ty::Struct(asid) = t else { return None };
    let (base, _, name) = prog.assoc_placeholder_of(asid)?;
    if rg.ph.iter().any(|x| x.0 == asid) || count(prog, t, 0) != Some(1) {
        return None;
    }
    let PTy::Path(Some(q), path) = pt else { return None };
    let PTy::Path(None, qp) = &**q else { return None };
    let [qs] = qp.segs.as_slice() else { return None };
    if !qs.args.is_empty() || path.segs.last().is_none_or(|l| l.name != name || !l.args.is_empty()) {
        return None;
    }
    let tseg = path.segs.get(path.segs.len().checked_sub(2)?)?;
    let ls: Vec<&str> = tseg.args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l.as_str()) } else { None }).collect();
    if ls.is_empty() || ls.len() != tseg.args.len() {
        return None;
    }
    let region = |rg: &Rg, l: &str| if l == "'static" { Some(STATIC) } else { rg.lt_names.iter().position(|x| x == l).and_then(|p| rg.lts.get(p).copied()) };
    let rl: Vec<u32> = ls.iter().map(|l| region(rg, l)).collect::<Option<Vec<u32>>>()?;
    let vt = rg.ph.iter().find(|x| x.0 == base).map(|x| x.1)?;
    // (the trait's declaration bounding it by a lifetime (`type Output: 'a;`): not read here)
    let short = tseg.name.rsplit("::").next().unwrap_or(&tseg.name).to_string();
    if prog.assoc_bounds.get(&(short, name.clone())).is_some_and(|d| d.iter().any(|b| b.starts_with('\''))) {
        return None;
    }
    let key = format!("{}::{name}", qs.name);
    let exact = format!("{key}@{}", ls.join(","));
    let rs = prog.sigs.get(rg.base as usize).and_then(|s| s.regions.clone());
    let to = rs.as_deref().map(|r| r.ty_outlives.clone()).unwrap_or_default();
    // (a where clause on the projection by its shorthand (`T::Output: 'a`), which does not tell the trait's
    // lifetimes: as before)
    let plain = to.iter().filter(|x| x.0 == key).count();
    let qualified = to.iter().filter(|x| x.0.strip_prefix(&key).is_some_and(|r| r.starts_with('@'))).count();
    if plain > qualified {
        return None;
    }
    if let Some(r) = to.iter().find(|x| x.0 == exact).and_then(|x| if x.1 == R_STATIC { Some(STATIC) } else { rg.lts.get(x.1 as usize).copied() }) {
        return Some(vec![r]);
    }
    let w = rg.var();
    rg.edge(vt, w, sp);
    for r in rl {
        rg.edge(r, w, sp);
    }
    Some(vec![w])
}

/// Whether the function of placeholder s bounds its parameter by 'static (`P: 'static`)
/// (or, s an associated type of one of its parameters' placeholders, that associated type: `S::Stream: 'static`, which
/// an `async fn`'s body asks of a call's `B: 'static` (tonic's `Grpc::server_streaming`))
fn placeholder_static_bound(prog: &Program, s: u32) -> bool {
    let static_of = |s: u32, assoc: Option<&str>| prog.placeholder_owner(s).is_some_and(|(f, k)| {
        let sig = &prog.sigs[f as usize];
        sig.generics.get(k as usize).is_some_and(|(n, bs)| match assoc {
            None => bs.iter().any(|b| b.trim() == "'static") || sig.regions.as_deref().is_some_and(|r| r.ty_outlives.iter().any(|(g, c)| g == n && *c == R_STATIC)),
            Some(name) => sig.regions.as_deref().is_some_and(|r| r.ty_outlives.iter().any(|(g, c)| *c == R_STATIC && g.strip_prefix(n.as_str()).and_then(|g| g.strip_prefix("::")) == Some(name))),
        })
    });
    static_of(s, None) || prog.assoc_placeholder_of(s).is_some_and(|(base, _, name)| static_of(base, Some(&name)))
}

/// The tag in the low bit of a region-check key (an `Expr`'s address, which is aligned) that marks the borrow of a
/// method call's receiver, apart from a borrow of the call's result under the same address
pub(crate) const RECV_KEY: usize = 1;
