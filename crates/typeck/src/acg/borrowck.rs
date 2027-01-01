//! Borrow checking on the CFG that acg emits.
//!
//! zustc has no MIR: acg lowers the AST straight to minclif. While it does so it also records, per minclif block,
//! the events that matter to the borrow checker (a local is bound, read, moved, written, borrowed, goes out of scope),
//! and the jumps between blocks. After the function body is lowered, [`Bk::check`] runs two dataflow analyses over
//! that CFG:
//!
//! 1. Liveness of locals (backward): a local is live at a point if a later read of it can be reached without
//!    an assignment in between.
//! 2. Moves and loans (forward): the paths that may be moved out or uninitialized, and for each local the set of
//!    loans its value may hold. A loan is live at a point if a live local may hold it (the Polonius view: loans flow
//!    through origins, here one origin per local, and a loan matters only while an origin holding it is live).
//!    An access that conflicts with a live loan is an error, as is any access to a path that may be moved.
//!
//! What flows into a local is approximated from the initializer: every loan created while evaluating it and every
//! loan held by a local (of a type that can hold references) read while evaluating it. Loans that are never stored
//! in a local (`v.push(v.len())`, `f(&mut x)`) are not live after the expression, which gives two-phase borrows and
//! the conditional-return cases (NLL problem case 3) for free; the price is that conflicts inside one expression are
//! not found.

use super::{Loc, Sp};
use crate::fxhash::FxMap as HashMap;
use crate::ir::Block;
use crate::program::Program;
use crate::types::Ty;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Proj {
    Field(String),
    /// `*x` (true: through a Box, which the local owns; false: through a `&mut`)
    Deref(bool),
    /// `*x` through a `&`
    Shr,
    /// What an overloaded `Deref` with no `DerefMut` reaches (`Rc`, `Arc`, a `Ref` guard, the program's), or an `Index`
    /// with no `IndexMut` (a HashMap's): shared as behind a `&`, but borrowed from the value itself (`Deref::deref(&x)`),
    /// which must not be moved, written or dropped while that is used. Bk::overloaded has its name
    Over,
    Index,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct BPlace {
    pub local: u32,
    pub proj: Vec<Proj>,
}

/// The name of a temporary's hidden local
pub const TEMP: &str = "<temporary>";

/// The str and slice methods whose result borrows only the str or slice they are called on (by their elided
/// signatures), for bk_copies_referent_value
const STR_VIEWS: &[&str] = &[
    "trim", "trim_start", "trim_end", "trim_matches", "trim_start_matches", "trim_end_matches", "strip_prefix", "strip_suffix",
    "split_once", "rsplit_once", "split_at", "as_bytes", "get", "first", "last", "split_first", "split_last", "chars",
    "char_indices", "bytes", "lines", "split_whitespace", "split", "rsplit", "splitn", "rsplitn", "split_terminator", "iter",
    "windows", "chunks",
];

/// What an overloaded deref of a type named n reaches, as rustc's errors name it
fn over_name(n: &str) -> String {
    if matches!(n, "Rc" | "Arc") { format!("an `{n}`") } else { format!("dereference of `{n}`") }
}

/// The deref of a `&mut` / `&`
pub fn ref_deref(m: bool) -> Proj {
    if m { Proj::Deref(false) } else { Proj::Shr }
}

impl BPlace {
    /// The part of the place the local owns (up to the first deref of a reference), or that is borrowed from it by an
    /// overloaded deref
    pub(crate) fn owned_len_pub(&self) -> usize {
        self.owned_len()
    }
    fn owned_len(&self) -> usize {
        self.proj.iter().position(|p| matches!(p, Proj::Deref(false) | Proj::Shr)).unwrap_or(self.proj.len())
    }
    /// The place is a part of the local, not behind a reference or an overloaded deref
    fn is_part(&self) -> bool {
        self.owned_len() == self.proj.len() && !self.proj.contains(&Proj::Over)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Acc {
    Read,
    Move,
    /// Assignment (the old value is overwritten)
    Write,
    /// `&` / `&mut` (the loan)
    Borrow(u32),
    /// `x += 1` (reads and writes; the value must be initialized)
    Modify,
    /// The local is dropped at the end of its scope and its type's `Drop` may use what it borrows (drop check): it
    /// is live until then. Not a use of a moved value (a moved one is not dropped), nor a conflict with its loans
    Drop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    Loan(u32),
    Local(u32),
}

/// Sources of shared reference fields whose lifetime comes from one call argument.
#[derive(Clone)]
struct CallFields {
    owner: u32,
    option: bool,
    fields: Vec<(usize, Src)>,
    /// The sources are hidden locals of a local bound from a struct literal (Cx::bk_lit_shadows), each standing for
    /// what the fields of one lifetime hold: only that local's own (Bk::shadows)
    shadow: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BorrowedContents {
    Dereference,
    Pin,
}

#[derive(Clone, Debug)]
pub enum Ev {
    /// The local comes into scope (initialized or not)
    Bind(u32, bool),
    /// The local goes out of scope
    Dead(u32, Sp),
    /// A constant initializer or const fn bound an enum whose value is known.
    ConstValue(u32, super::const_drop::ConstValue),
    /// A return leaves the function's outer scope, including its parameters.
    ConstExit,
    Acc(BPlace, Acc, Sp),
    /// The local now holds exactly these loans (assignment of the whole local)
    Def(u32, Vec<Src>),
    /// The local also holds these loans (assignment to a part of it)
    Flow(u32, Vec<Src>),
    /// The function returns a value holding these loans
    Ret(Vec<Src>, Sp, bool),
    /// These loans are stored behind a reference the function was given
    Escape(Vec<Src>),
    /// The local is read in a returned position (Bk::ret_leaves): the loans it holds that reach a universal region
    /// only by being returned (Bk::ret_only) are live from here to the return (Polonius Alpha: the constraint holds
    /// where the value is returned)
    RetHold(u32),
    /// The local keeps these loans (what its initializer borrows directly): they must not be of a dead local
    Keep(u32, Vec<Src>),
    /// These loans are stored behind the local's `&mut`s, so many derefs deep (`*q = &y` with q = &mut p): the
    /// locals those point to hold them. The flag: what is stored is a reference to something that holds references
    /// (`*q = &mut &y`), whose region is shared with what the `&mut`s point into (a `&mut T` is invariant in T)
    Store(u32, u32, bool, Vec<Src>),
    /// These loans are held by what the local's references point to, shared ones too (a closure called through a
    /// reference to it, `r(&a)` with `r = &g`: the closure's type holds the region its calls' arguments flow into)
    HoldThrough(u32, Vec<Src>),
    /// A match's guard begins (rustc's fake borrows of the match: the places its patterns test, and the deref
    /// prefixes of the place its bindings are bound from, whose flag is false: what they point to is not borrowed) or
    /// ends (None). The events between are the guard's, in the order they are made: a guard's evaluation is one piece
    /// of the source, nested in the match's
    Guard(Option<Vec<(BPlace, bool)>>),
    /// A by-value arm binding is only borrowed during its guard. At guard success
    /// the scrutinee moves into it, invalidating loans of the old storage.
    GuardMove(u32, Sp),
    /// What a value no local holds (a call's result ..) reaches through a `&` is written or borrowed mutably (Behind)
    MutShared(String, Sp),
    /// A built-in method takes a `&mut` of the loan's place, which no access records: only whether it may (check_mut)
    MutUse(u32),
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: Ty,
    pub copy: bool,
    /// The type may hold references (so the local may hold loans)
    pub refs: bool,
    /// `let mut` (None: not known)
    pub mutable: Option<bool>,
    /// The `let` that declares it (line 0: not known)
    pub decl: Sp,
    /// It stands for the place a reference points to (a closure's capture held by reference): its places start with
    /// a deref (bk_place), which is not shown
    pub via_ref: bool,
}

#[derive(Clone, Debug)]
pub struct Loan {
    pub place: BPlace,
    pub mutable: bool,
    pub sp: Sp,
    /// Where a mutability error is reported (a closure's loan: the use in its body)
    pub at: Sp,
    /// Made without an access of its own (`for x in &mut v`): the accesses acg makes at its position are its own
    pub quiet: bool,
    /// A closure's borrow of what it captures by reference
    pub capture: bool,
}

/// What the place of a value no local holds is reached through (Cx::rvalue_behind)
#[derive(Default)]
struct Behind {
    /// The last shared reference on the way, as rustc shows it (`a `&` reference`). None: what it reaches is mutable
    shared: Option<String>,
    /// A `&mut` of what that reference points to is taken on the way (by a DerefMut or an IndexMut)
    borrowed: bool,
}

/// What the checker found, ordered by source position.
#[derive(Clone, Debug)]
pub struct BkError {
    /// The owner of a loan conflict. Distinguish shadowing locals with the same name.
    pub binding: Option<u32>,
    pub sp: Sp,
    pub msg: String,
}

/// Bk::ret_temps: an error of a loan still in use where what it borrows goes away, which is E0515 where a value that
/// holds the loan is returned
#[derive(Clone, Debug)]
pub struct RetTemp {
    pub loan: u32,
    /// the error's index in the report
    pub err: usize,
    /// the live locals that hold the loan then
    pub holders: Vec<u32>,
    /// the local's name (`cannot return value referencing local variable`), None for a temporary
    pub name: Option<String>,
}

#[derive(Default)]
pub struct Bk {
    /// The receivers of a block's tail's method calls that are temporaries (bk_tail_drop_temps): Cx::expr collects
    /// what each one's value holds (watched), as a `let` of it would
    pub watch: crate::fxhash::FxSet<usize>,
    pub watched: HashMap<usize, Vec<Src>>,
    /// Watched temporaries moved into a by-value receiver before the tail finishes.
    pub(crate) consumed_temps: crate::fxhash::FxSet<usize>,
    /// The watched receivers that are method calls, by position (a call the lowering copies, as a method of what an
    /// auto-deref reaches (`y.borrow().clone()`), is not at its address): what their values hold
    pub watch_at: Vec<(Sp, Vec<Src>)>,
    /// A closure's body: the borrow checker's locals of its captures held by value. They outlive the body's call, in
    /// the closure's environment: at each exit (its end, `return`, `?`), what they hold escapes it (Cx::bk_cap_escape)
    pub cap_vals: Vec<u32>,
    /// The body of a closure whose kind nothing decides (Insts::kind_free): a mutable loan of what it captures by
    /// reference, returned, escapes the `FnMut` body
    pub fnmut_ret: bool,
    /// The last call made (call_fn_mode): its callee, and whether its result `impl Trait` captures some argument's
    /// borrows (bk_opaque_mask)
    pub last_call: Option<(u32, bool)>,
    /// The method calls whose result `impl Trait` captures their arguments' borrows (method_call records them): it
    /// holds them whatever its hidden type is (bk_opaque_call)
    pub opaque_mcalls: Vec<(usize, u32)>,
    /// The loans of implicit reborrows (`f(x)` with x: `&mut T`: bk_reborrow_arg)
    pub implicit: Vec<u32>,
    /// The loans that are two-phase borrows' reservations (shared loans of a `&mut self` receiver while the arguments
    /// are evaluated)
    pub reserved: Vec<u32>,
    /// The loans that are two-phase borrows' activations (the `&mut` loan taken once the arguments are evaluated):
    /// not a use of a moved place, which the reservation already is (a move before it), or which conflicts with the
    /// reservation (a move among the arguments, `b.extend_from_slice({ drop(b); &[1] })`, E0505 at the move). Sorted
    /// (Bk::add_activation)
    pub activations: Vec<u32>,
    /// Record events (user code only, not while inlining)
    pub on: bool,
    /// What to check (ZUSTC_BORROWCK: 0 = nothing, 1 = moves only, 2 (default) = moves and loans)
    pub level: u8,
    pub locals: Vec<Local>,
    pub by_loc: HashMap<Loc, u32>,
    pub evs: Vec<(Block, Ev)>,
    pub edges: Vec<(Block, Block)>,
    pub loans: Vec<Loan>,
    /// Sources flowing into the value being computed (one frame per `let` initializer / assigned value)
    pub frames: Vec<Vec<Src>>,
    call_fields: HashMap<usize, CallFields>,
    local_fields: HashMap<u32, CallFields>,
    /// The struct literal a `let` binds (its address): adt_value collects what each of its fields' values holds there
    /// (lit_fields), for Cx::bk_lit_shadows
    pub lit_fields_for: usize,
    /// The literal's address, its fields' indices in the order written, and what each one's value holds
    pub lit_fields: Option<(usize, Vec<usize>, Vec<Vec<Src>>)>,
    /// Hidden locals that hold what the fields of one lifetime of a local bound from a struct literal hold, and that
    /// local (Cx::bk_lit_shadows): a copy read out of such a field holds what its hidden local holds, not all the
    /// loans of the local (`self.inp = p.inp` with `p = Parser { inp: self.inp, tm: self.tm }` does not hold the
    /// reborrow of `*self.tm`), while nothing else may give the local loans (Bk::check sets shadow_ok)
    pub shadows: Vec<(u32, u32)>,
    shadow_ok: std::cell::RefCell<Vec<bool>>,
    /// Loans that are live for a call but do not reach its result, by call address.
    pub call_result_excluded_loans: HashMap<usize, Vec<u32>>,
    /// Returned calls of a pinned receiver's method, or of a reference receiver's whose result names no region, use
    /// the sources produced by call lowering, including an empty result. For callback
    /// arguments the key is the closure expression and the sources exclude confined captures.
    /// For a reference argument supplying a generic value, key the copied contents by the argument path.
    pub(crate) returned_calls: HashMap<usize, Vec<Src>>,
    /// What the result of a call of an `impl T for &X` method may borrow from, by its receiver's address
    /// (Cx::ref_impl_call_at)
    pub(crate) ref_impl_calls: HashMap<usize, Vec<Src>>,
    /// The copies of what a place receiver's references point to (bk_referent_copies) that a call's result holds in
    /// place of the receiver, by call address: bk_direct's sources for it (`{ let f = v.first(); f.map(|s| *s) }`)
    pub(crate) referent_copies: HashMap<usize, Vec<u32>>,
    /// What a receiver, an index's base or an element read holds in place of the local reference it goes through, by its
    /// address (bk_autoderef, bk_element_read)
    autoderef: HashMap<usize, u32>,
    /// Closure captures evaluated by Result::map_err, which can flow only into Err.
    pub result_error_captures: HashMap<usize, Vec<u32>>,
    /// An immutable Result from ok_or(&place) and its error's sources.
    borrowed_errors: Vec<(u32, u32)>,
    /// Confined callback loans of a standard FilterMap value, by the call that constructed it.
    pub filter_map_callback_loans: HashMap<usize, Vec<u32>>,
    /// The iterable expression of a tuple-pattern loop and the sources of its Zip operands.
    pub zip_for_sources: Option<(usize, Option<Vec<Vec<Src>>>)>,
    /// Nesting of `place()`: only the outermost records an access
    pub place_depth: u32,
    /// The next outermost `place()` is the left side of an assignment
    pub write_next: bool,
    /// The next bound local has no initializer (`let x;`)
    pub uninit_next: bool,
    /// Mutability of the next bound local
    pub mut_next: Option<bool>,
    /// What the locals bound by a pattern hold (the loans of the scrutinee)
    pub bind_srcs: Option<Vec<Src>>,
    /// What the last scrutinee holds
    pub scrut: Vec<Src>,
    /// The tuple literal whose fields the current scrutinee needs to track.
    pub tuple_scrutinee: usize,
    /// Sources for each field of the last scrutinee when it is a tuple literal.
    pub scrut_fields: Option<Vec<Vec<Src>>>,
    /// Per-field sources while binding the outer tuple pattern.
    pub bind_fields: Option<Vec<Vec<Src>>>,
    /// The loan of a temporary scrutinee's storage taken by explicit reference patterns.
    pub scrut_storage_loan: Option<u32>,
    /// The last scrutinee as a place, and its position
    pub scrut_place: Option<(BPlace, Sp)>,
    /// The expression being lowered moves a `&mut T` it reads (`let b = a;`, `{a}`), not reborrows it
    pub exp_none: bool,
    /// The next expression lowered is such a place
    pub move_mut_next: bool,
    /// Its expected type is the type inference's of the `let` (`let b = a;`, no annotation): no coercion site, a
    /// `&mut` there is moved as where nothing is expected
    pub move_mut_hint: bool,
    /// The next expression lowered is a `let`'s initializer whose expected type is what the type inference found (no
    /// annotation): an ADT literal there (`let p = P(v);`, `Some(v)`, `(v, 1)`) is no coercion site for a field whose
    /// type is a type parameter
    pub hint_next: bool,
    /// The assignment a statement with a `;` is (its address), for E0070 after a missing `;` (`foo()\n*x = 0;`)
    pub semi_assign: usize,
    /// The arguments of the next call (a bit each) that its trait's declaration takes at a type its path does not fix
    /// (Cx::trait_open_args): no coercion sites, a `&mut` place passed is moved. Taken by the call
    pub open_args: u64,
    /// The expression being lowered is such an initializer (taken by adt_value; any expression lowered inside it
    /// clears it)
    pub exp_hint: bool,
    /// The written annotation of the `let` whose initializer is next, where it has holes (`let o: Option<_> = Some(v);`):
    /// what fills a hole is only what inference found, as with no annotation. Set with each hint_next of true (None
    /// where no annotation goes with it), and taken by what reads exp_hint when it is set
    pub hint_ann_next: Option<Ty>,
    /// The hint (exp_hint, with its hint_ann_next) of the block being lowered: its tail is such an initializer too
    /// (`let o = { Some(v) };`, an if's branch, a match's arm). Taken by block_stmts
    pub block_hint: Option<Option<Ty>>,
    /// With block_hint, the block's own label's exit (a labeled block): its tail gets the hint while the block's
    /// Cx::loop_hints entry is there (no `break 'a w` before it gave the type it is coerced to)
    pub block_hint_lbl: Option<Block>,
    /// The place the pattern being bound matches (the scrutinee, then its parts)
    pub pat_path: Option<BPlace>,
    /// The method call an operator was rewritten to (its address)
    pub op_call: usize,
    /// The method call a compound assignment was rewritten to (`a += b` → `a.add_assign(b)`): its `&mut self` is
    /// two-phase, a shared reservation while the right side is evaluated
    pub op_assign_call: usize,
    /// A compound assignment's `&mut self` loan and the call temporary of its reservation: the next call_fn takes the
    /// loan once its arguments are evaluated, before their loans end (`s += &s` conflicts), ending the reservation first
    pub activate: Option<(Ev, u32)>,
    /// A fn pointer call's implicit argument reborrows without the region check, by the argument's index: the result
    /// holds those of the arguments it may borrow from (`let r = f(x); *x = 1; use(r)` is E0506)
    pub fnptr_reborrows: Vec<(usize, u32)>,
    /// The `&mut` loans of a call's implicit argument reborrows, without the region check, and the call temporaries
    /// of their reservations: two-phase borrows (rustc's), taken once the arguments are evaluated (call_fn). `f(x, *x)`
    /// reads `*x` while it is reserved; `f(x, &*x)` conflicts when it is taken (E0502)
    pub arg_acts: Vec<(Ev, u32)>,
    /// The receiver place of an implicit autoref spelled out by method lowering.
    pub method_autoref: Option<usize>,
    /// The call being lowered takes its `&mut self` once its arguments are evaluated (activate): what the arguments
    /// borrow, shared loans too, is held until then (`s.take(s.get())`: E0502)
    pub hold_args: bool,
    /// The parameters of the call being lowered whose arguments a `&self` receiver stores (shared_recv_stores)
    pub store_args: Vec<usize>,
    /// The `index_mut` call acg makes to read an indexed place (its receiver is seen as shared)
    pub shared_recv: usize,
    /// The `&*g` the lowering makes of a mutable guard g that is the receiver of a method not known to take `&mut self`:
    /// none the program wrote, which a `&mut self` method could not go through (bk_mut_rvalue)
    pub shared_derefs: Vec<usize>,
    /// Binding the pattern of an arm with a guard: a binding by value does not move until the guard holds (the next
    /// arm may bind the same place again)
    pub guard_arm: bool,
    /// The arm whose pattern is bound (its position: a `ref` binding's loan is reported there, as rustc reports it at
    /// the binding; a pattern has no position of its own)
    pub arm_at: Option<Sp>,
    /// Bindings by value of what is not Copy, made so far (where no drop needs the binding too: the check of a move
    /// out of an overloaded deref, deref_move_check, after a pattern that moved)
    pub pat_moves: u32,
    /// Evaluating match guards: the locals each one's arm's pattern bound (ids lo..hi), innermost last, which the
    /// guard sees by shared reference, and the first access of one that this makes an error (E0507 / E0594 / E0596)
    pub guard_binds: Vec<(u32, u32)>,
    /// A closure's captures made in a guard: only a mutable borrow of a binding is checked (bk_ev)
    pub guard_cap: bool,
    pub guard_err: Option<(Sp, String)>,
    /// The place being lowered is written or borrowed mutably (`*x = ..`, `&mut *x`): a `deref_mut` acg makes
    /// for it is a mutable borrow
    pub place_mut: bool,
    /// The tail expression of the function body (its address)
    pub tail: usize,
    /// The block whose value a statement discards (its address; 0: none), and the hidden locals holding such values
    pub discard: usize,
    pub discard_temps: Vec<u32>,
    /// A block's value that holds what one of its locals holds (`{ let y = &x; y }`): a hidden local made at its tail,
    /// while its locals live, which stands for it after (its direct sources, as the block's names are gone then)
    pub block_val: HashMap<usize, u32>,
    /// The values of `break v`s that hold loans (by the exit they jump to), each a hidden local made at the
    /// `break`, while the locals of the scopes it leaves live, and read after the loop or labeled block (the
    /// store of its value: `let o = loop { let s = ..; break &s; };` is E0597, as block_val)
    pub brk_vals: Vec<(Block, u32)>,
    /// The block a statement discards (`{ .. };`, its address): its value is not used after it
    pub stmt_block: usize,
    /// Loan made for an expression (`&x`: the address of x; `x.m()` with a borrowed receiver: of the call)
    pub loan_of: HashMap<usize, u32>,
    /// `*w` of an overloaded `Deref` that is borrowed (`&*w`): the deref's own borrow of w, which the reference holds
    /// beside the loan of the place it reaches (shared, as through a `&`)
    pub deref_loan: HashMap<usize, u32>,
    /// The next `&e` is an argument the call's result does not borrow from (its loan does not flow on)
    pub no_loan_src: bool,
    /// Hidden locals holding the loans of the arguments of the calls being lowered (live until the call)
    pub call_temps: Vec<u32>,
    /// A scoped thread may use its captures until the enclosing callback returns.
    scoped_children: Vec<u32>,
    pub zst: u32,
    /// Line of the item (positions in messages are absolute)
    pub origin: super::ItemOrigin,
    /// The locals that are parameters
    pub params: Vec<u32>,
    /// The result is an `impl Trait` that captures no lifetime (before edition 2024, its bounds name none, not generic):
    /// what it returns must not borrow through a parameter's reference (E0700)
    pub ret_no_capture: bool,
    /// With ret_no_capture: the result is a callable `impl Fn* + 'a` (or `+ 'static`) whose hidden closure may hold
    /// only the parameters whose regions outlive the bound (static_params); one that holds another is "lifetime may
    /// not live long enough", in every edition
    pub ret_outlives: bool,
    /// With ret_no_capture: the fields of what a parameter's reference points to whose type is a `&'static`
    /// reference (`m.a` of `m: &MyStruct<'b>` with `a: &'static Int`), by the parameter's local. A closure with no
    /// `move` that uses the parameter only through one holds a copy of the field, not the parameter (bk_capture)
    pub static_fields: Vec<(u32, String)>,
    /// The inner shared reference of a parameter outlives the callable result.
    pub inner_outlives: Vec<u32>,
    /// The result is an `impl Trait`: a closure that borrows a local and is returned from a local holding it is
    /// rustc's E0597 at the use in its body (one returned itself, or in a `Box<dyn ..>`, is E0373)
    pub ret_impl: bool,
    /// The `Fn` / `FnMut` bound of the result's `impl Trait`: the closure the body returns must be that kind
    /// (Cx::ret_closure_kind)
    pub ret_fn_kind: Option<&'static str>,
    /// The result's type holds by value no closure, trait object, `impl Trait` or type parameter (`Option<&str>`,
    /// `Vec<&Arg>`): a closure's borrow of a local that is a shared reference (`|s| s.starts_with(arg)` with
    /// `arg: &str`) cannot be in it, only what that reference points to, which is not the function's own
    pub ret_data: bool,
    /// The parameters whose regions are all 'static (`x: &'static u8`, `'a: 'static`): returning them captures nothing
    pub static_params: Vec<u32>,
    /// The parameters whose type has a region that may not be 'static under its own reference (`s: &Foo<'a>`): a
    /// reference copied out of their fields (`s.0`) holds it
    pub inner_params: Vec<u32>,
    /// The locals bound (once, never assigned again) from what holds such a parameter's reference (`let y = x;`):
    /// they hold it too (check fills it)
    pub param_derived: std::cell::RefCell<Vec<u32>>,
    /// unused_mut is denied: a `let mut` local that nothing needs mutable is an error (check)
    pub lint_mut: bool,
    /// The `mut` locals a closure that holds them by value mutates (`move || x += 1`): needed mutable
    pub mut_used: Vec<u32>,
    /// The `mut` locals declared without a value and assigned whole (`let mut x; x = 1;`), whose second assignment the
    /// dataflow looks for; and those it found (check)
    pub mut_flow: std::cell::RefCell<(Vec<u32>, Vec<u32>)>,
    /// In the report: the E0716 of each temporary's loan still in use when the temporary goes away, and the E0597 of a
    /// local's (RetTemp), the loans a returned value holds and the locals it is read from, with where it is returned.
    /// Such an error is E0515 at the return, as rustc reports it (`for ref x in xs { v.push(x) } v`), also where a
    /// loop's next item drops the loan from what the returned local holds
    pub ret_temps: std::cell::RefCell<(Vec<RetTemp>, Vec<(u32, Sp)>, Vec<(u32, Sp)>)>,
    /// Locals that own a value whose type implements `Drop` (a user's), and the place of that value in the local,
    /// through boxes and fields (`Box<Scribble>`: `*`; `Wrapper(Scribble)`: `.0`): its `drop` may use what a `&mut`
    /// field points to, so a borrow through it must not outlive the local (E0713)
    pub drop_owners: Vec<(u32, Vec<Proj>)>,
    /// The locals whose drop at the end of their scope may see what they borrow (dropck): a loan of itself one holds
    /// there is in use while it is dropped
    pub dropck_locals: Vec<u32>,
    /// A `*x` through an overloaded `Deref` with no `DerefMut` (`Rc`, `Arc`, a `Ref` guard, the program's): (the
    /// local, the place of its `Over` in the projection) → what it is, for the errors of writing through it
    /// (bk_place records them: it reads `self` only)
    pub overloaded: std::cell::RefCell<HashMap<(u32, usize), String>>,
    /// Type → (Copy, may hold references)
    pub ty_info: HashMap<Ty, (bool, bool)>,
    /// Hidden locals of temporaries borrowed in the statements being lowered (they go out of scope at the end of
    /// their statement)
    pub stmt_temps: Vec<u32>,
    /// Those of them whose `Drop` may see what they borrow: dropped when they go out of scope (bk_tail_drop_temps)
    pub drop_temps: Vec<u32>,
    /// The temporaries of the `let` initializers being lowered that are followed (see direct_temps): their addresses
    pub direct: Vec<usize>,
    /// Loans the region check found must outlive the function (a reborrow through a parameter flowing into a
    /// universal region): live from where each is made to the end (sorted)
    pub forever: Vec<u32>,
    /// Reborrows that must outlive a universal region only by being returned (Rg::forever with the returned values'
    /// constraints, less forever): live while what holds them is, and from a read in a returned position to the
    /// return (Ev::RetHold), and from where they are made if that is in a returned position (sorted)
    pub ret_only: Vec<u32>,
    /// The loans made in a returned position (sorted)
    pub ret_made: Vec<u32>,
    /// The returned positions of the body (its tail's and its `return`s' leaves: a block's tail, an `if`'s branches,
    /// a `match`'s arms; addresses), and how deep the lowering is in one
    pub ret_leaves: crate::fxhash::FxSet<usize>,
    pub in_ret: u32,
    /// Hidden locals that hold a value copied out of what a local points to (`*r` of `r: &&String`, bk_copy_out_of),
    /// with the copied type: they hold what r holds, with each loan of a place that holds such values replaced by
    /// what that place's local holds (copy_masks, made by bk_check)
    copy_out: Vec<(u32, Ty, BorrowedContents)>,
    /// Region of the autoref loan for a standard `Pin::as_mut` call.
    pub pin_reborrows: Vec<(u32, u32)>,
    /// Region tree of a pinned receiver whose pointee supplies the call result.
    pin_copy_regions: Vec<(u32, Vec<u32>)>,
    /// Access loans that can be replaced by their contents when polling a pin.
    pin_access_loans: HashMap<u32, Vec<u32>>,
    /// What the items of each `for` loop being lowered hold (the loan of v for `for x in &v` / `v.iter()`): the
    /// bindings of an item that holds references hold it
    pub for_items: Vec<Vec<Src>>,
    /// Of each `for` loop being lowered, where its hidden locals that hold the iterated loan start in call_temps (None:
    /// it has none). They are read at the loop's head, each time it asks for an item, not at its exit: a `break`
    /// after `v.truncate(i)` leaves the loan behind (`for (i, e) in v.iter().enumerate() { .. v.truncate(i); break; }`)
    pub for_temps: Vec<Option<usize>>,
    /// How many explicit `&` patterns enclose the pattern being bound: a Copy value holding references bound by value
    /// below one is copied out of the place the reference points to (`Some(&e) = map.get(&k)` with values `&'a T`:
    /// e holds what the map's values hold, not the loan of the map)
    pub pat_ref_depth: u32,
    /// The temporary holding the loans of a match scrutinee until its drop.
    /// An arm can release the loans after moving the whole value or matching a variant that holds none.
    pub scrut_drop: Option<u32>,
    /// The address of the value a `let` with no type written is initialized from (through parentheses and block
    /// tails, value_tail): no coercion site, so a `&mut` read out of a place there by value is moved, not reborrowed
    /// (`let b = a[0];`, `let y = unsafe { *p };`)
    pub plain_init: usize,
    /// For each of copy_out's locals, its mask in masks: whether each loan is of a place that holds the copied type
    pub copy_masks: HashMap<u32, usize>,
    /// copy_masks' masks, one for each copied type
    masks: Vec<(BorrowedContents, Vec<bool>)>,
    /// The loans of each closure's captures by reference, by the closure's address
    pub cap_loans: HashMap<usize, Vec<u32>>,
    /// Capture loans that only serve to call a captureless receiver inside an eager map.
    pub eager_callback_loans: Vec<u32>,
    /// `fut.await` lowered as `__exr_await(fut)` of a copy of fut: by the address of the `.await`, the future that
    /// was lowered (bk_direct follows its loans)
    pub awaited: HashMap<usize, &'static Expr>,
    /// Source of a collected Map's items, when its callback lets us separate them from the iterator's loan.
    pub mapped_collections: HashMap<usize, bool>,
    /// The capture loans of closures whose result holds no reference, by the loan: the closure's type (its instance).
    /// What such a closure borrows reaches no value but the closure and what holds it: a call's result of a type that
    /// cannot hold it does not hold them (`v.iter().filter(|i| i.starts_with(&prefix)).collect::<Vec<&str>>()`)
    pub confined: HashMap<u32, u32>,
    /// Of confined's loans, those of a capture of a Copy type that holds references, which the body only reads as a
    /// value: by the loan, the captured local. A result that cannot hold the closure holds what the local holds, not
    /// the loan (`Some(1).map(|x| (e, x))` with `e: &'static str` returned)
    pub confined_as: HashMap<u32, u32>,
    /// Of confined's loans, those of a closure given to a fn of std's (`it.map(|x| self.check(x))`) whose value is
    /// known to hold none of them, also where its type could (`Result<u8, Box<dyn Error>>`): only the iterator made
    /// with the closure holds them, not its items
    pub callback_loans: crate::fxhash::FxSet<u32>,
    /// By an iterator's local whose sources hold such loans: a hidden local that holds the rest, what its items may
    /// (and by such a closure's own local, or one it holds by value)
    pub callback_items: HashMap<u32, Option<u32>>,
    /// Hidden local for a named closure call's output -> closure instance.
    closure_outputs: HashMap<u32, u32>,
    /// The hidden local made for a named closure's call's output (bk_closure_output), by call address: what bk_direct
    /// gives for the call (`let f = || (data, n); f()` returned: not the loan of `n`, which the closure confines)
    pub(crate) closure_call_outputs: HashMap<usize, u32>,
    /// The places x of `&x` that a deref coercion makes a reborrow of `*x` through the shared reference x (`Some(&buf)`
    /// with `buf: &[u8]`, Cx::reference), by address: what bk_direct gives for the borrow holds what x holds
    pub(crate) coerced_refs: HashMap<usize, ()>,
    /// Immutable closure bindings with a separate set of result sources.
    pub(super) closure_results: HashMap<u32, u32>,
    /// Of a closure that only polls a pinned future it captures (bk_confine_pin): a hidden local that stands for
    /// what the pin holds, in the closure's sources, by that local: what the future holds. A result that cannot hold
    /// the closure holds that, as a poll result does, not the pin's loan of the future
    pub confined_pin: HashMap<u32, Option<u32>>,
    /// The captured local that each of confined_pin's stands for
    pub aliases: HashMap<u32, u32>,
    /// By a closure's address, those of its captures by reference (cap_held has the others)
    pub cap_aliases: HashMap<usize, Vec<u32>>,
    /// Of a `for` loop's iterator whose sources hold loans of confined closures (`args.iter().filter(|a| ..
    /// self.use_long ..)`): a hidden local that holds the rest, what its items may hold. A `next()` result that
    /// cannot hold a closure holds that, not the iterator (bk_iter_items)
    pub iter_items: HashMap<u32, u32>,
    /// The use in a closure's body of the place a capture loan borrows itself (the first, not a part's: `p` of
    /// `println!("{:?}", p)` where `p.x += 5` makes the loan mutable), by the loan: where rustc reports its E0597
    pub cap_path_at: HashMap<u32, Sp>,
    /// The locals a closure holds by value that hold loans, by the closure's address: the closure holds what they do
    /// (`move || iter.next()` with `iter = vec.iter()`)
    pub cap_held: HashMap<usize, Vec<u32>>,
    /// Where the sources of the closure made last start in the open frame: those before are not (only) its
    pub capture_from: usize,
    /// The closures (by address) whose bodies mutate what they capture: `FnMut`, called through a `&mut` of them
    pub fnmut_exprs: Vec<usize>,
    /// The types of such closures
    pub fnmut: Vec<Ty>,
    /// The closures (by address) that may move what they capture by value out of themselves (bk_may_consume): not
    /// `FnMut` for sure
    pub fnonce_exprs: Vec<usize>,
    /// The closures (by address) whose bodies move a capture that is not `Copy` (`|| drop(v)`): `FnOnce`, a call of
    /// one by name moves it
    pub fnonce_sure: Vec<usize>,
    /// The types of such closures
    pub fnonce: Vec<Ty>,
    /// The async closures (by address) whose future's body moves a capture that is not `Copy` (`async move ||
    /// drop(v)`), with that capture: `AsyncFnOnce` only. fnonce_sure has each `async move` closure that holds such a
    /// value, its future taking it by value (Cx::bk_capture)
    pub async_once: Vec<(usize, String)>,
    /// The kinds of the async closures made (their types, `AsyncFn` / `AsyncFnMut` / `AsyncFnOnce`), as rustc's
    /// would be: for E0525 where a bound or an `impl AsyncFn..` result wants more
    pub async_kinds: Vec<(Ty, &'static str)>,
    /// The async closures (their types) whose future borrows from the closure's own captures: an `async move` one
    /// with a capture its future does not move, another that mutates one. rustc's is no `Fn` / `FnMut` then
    pub async_lends: Vec<Ty>,
    /// Bindings whose opaque return type exposes only FnOnce, even when the hidden closure implements Fn.
    pub opaque_once: Vec<Loc>,
    /// Where the closures of fnmut / fnonce are written, and where their bodies give their results
    pub clo_at: Vec<(Ty, Sp, Sp)>,
    /// Loans the region check found must outlive a region of locals' types (sorted by loan): those locals hold them
    pub held_by: Vec<(u32, Vec<u32>)>,
    /// The loan of each method call's receiver, by the call's address (while the region check is on)
    pub recv_loans: HashMap<usize, u32>,
    /// Receiver loan that does not flow into some fields of this call's tuple result (their indices).
    pub tuple_call_receiver: Option<(usize, u32, Vec<usize>)>,
    /// The receiver local bk_recv_ev found reached through the shared reference it points to, and the local of what
    /// that reference holds: the receiver's read (place_as) is that, not the local (method_call)
    pub recv_through_shared: Option<(u32, u32)>,
    /// The loan to omit when directly destructuring those fields of that tuple by value.
    pub tuple_first_receiver: Option<(u32, Vec<usize>)>,
    /// bk_loan_only is taking a method's receiver (`for x in v.iter_mut()`): a reference is auto-dereferenced
    pub recv_deref: bool,
    /// The scrutinee being lowered is a `let`'s initializer (its temporary is extended)
    pub let_scrut: bool,
    /// The `let` being lowered binds a macro's hidden local (`assert_eq!`'s `__exr_l`): its temporaries live as long as
    /// the macro's statement in rustc (a `match`), not the `let`'s
    pub macro_let: bool,
    /// The temporaries of the `let` initializers being lowered that the `let` extends (`let x = &f();`): their
    /// addresses (see direct)
    pub extended: Vec<usize>,
    /// Hidden locals of extended temporaries, with the depth of the scope they go out of scope with
    pub scope_temps: Vec<(usize, u32)>,
}

/// The temporaries of a `let` initializer that are followed: the operands of `&` passed directly to its outermost call
/// (`let x = defer(&vec![..]);`). What a call returns borrows from those exactly as its signature says; other
/// temporaries are left alone (the loans that flow into a local are approximated, and a temporary whose lifetime the
/// `let` extends (`let x = &f();`, `S { r: &f() }`) lives as long as the block)
pub fn direct_temps(prog: &Program, e: &Expr, out: &mut Vec<usize>) {
    direct_temps_in(prog, e, false, out)
}

/// The temporaries of a `let`'s initializer the statement drops (direct_temps): a `&` of a temporary in a
/// constructor's arguments is the `let`'s to extend (extended_refs), not a statement's
pub fn direct_temps_let(prog: &Program, e: &Expr, out: &mut Vec<usize>) {
    direct_temps_in(prog, e, true, out)
}

fn direct_temps_in(prog: &Program, e: &Expr, in_let: bool, out: &mut Vec<usize>) {
    fn strip(mut e: &Expr) -> &Expr {
        while let Expr::Paren(p) = e {
            e = p;
        }
        e
    }
    let args = match strip(e) {
        // (`let x: &str = { mk().as_str() };`: the block's value is its tail's, and so are its temporaries)
        Expr::Block(_, _, b) => {
            if let Some(crate::parse::Stmt::Expr(t, false)) = b.stmts.last() {
                direct_temps_in(prog, t, in_let, out);
            }
            return;
        }
        // (a tuple / array / struct of such calls: each element's (`{ (String::new().as_str(),) }` of edition 2024))
        Expr::Tuple(xs) | Expr::Array(xs) => {
            for x in xs {
                direct_temps_in(prog, x, in_let, out);
            }
            return;
        }
        Expr::Struct(_, fs, None) => {
            for f in fs {
                direct_temps_in(prog, &f.1, in_let, out);
            }
            return;
        }
        // (a tuple struct's or a variant's constructor (`Some(&[name])`) in a `let`'s initializer: an extending
        // expression, so a `&` of a temporary in its arguments is extended by the `let` (extended_refs), as rustc does
        // since 1.79; what its arguments' calls borrow is not. Elsewhere (an edition 2024 block's tail,
        // `consume({ (Some(&temp()),) })`) its arguments are a call's)
        Expr::Call(f, a) if in_let && is_ctor_path(prog, f) => {
            for x in a {
                direct_temps_in(prog, x, in_let, out);
            }
            return;
        }
        // (a `&` there (a constructor's argument, a tuple's field): what it borrows is extended, not the receiver of a
        // method it is made from, as for the `let`'s own `&` (direct_ref_recv): `let r = Some(&*temp().get());` used
        // after is E0716)
        Expr::Ref(..) if in_let => {
            direct_ref_recv(prog, e, out);
            return;
        }
        Expr::Call(_, a) => a,
        Expr::MethodCall(r, method, _, a, _) => {
            // (the receiver made by a call (`mk(1).get()`): borrowed by a `&self` method, it is a temporary too)
            // A drain can borrow a place inside a temporary, through an explicit dereference or field projection.
            if made_temp(prog, r) || method == "drain" {
                out.push(&**r as *const Expr as usize);
            }
            // Adapters consume their iterator, but do not extend the
            // temporary it borrows, e.g. `vec![1].iter().copied()`.
            if in_let {
                let mut parent = strip(r);
                while let Expr::MethodCall(source, name, ..) = parent {
                    if matches!(name.as_str(), "iter" | "iter_mut" | "as_slice" | "as_mut_slice")
                        && made_temp(prog, source)
                    {
                        out.push(&**source as *const Expr as usize);
                    }
                    parent = strip(source);
                }
            }
            a
        }
        _ => return,
    };
    for a in args {
        collect_refs(prog, a, out, true);
    }
}

/// A value a call makes (not a place, not a constant rustc would promote): `f()`, `x.m()`, `vec![..]`
/// The temporaries of a block's tail that live to the end of the enclosing statement (edition 2021): the receivers of
/// its method calls that are not places (`D(&t).end()`), and what a `*` derefs that a call makes (`*a.borrow() + 1`),
/// through its operators. Each as (the expression, it with no parentheses)
fn tail_temps<'e>(e: &'e Expr, out: &mut Vec<(&'e Expr, &'e Expr)>, depth: u32) {
    if depth > 16 {
        return;
    }
    match e {
        Expr::Paren(x) => tail_temps(x, out, depth + 1),
        Expr::MethodCall(recv, ..) => {
            let r = strip_paren(recv);
            if !super::is_place_expr(r) {
                out.push((&**recv, r));
            }
            tail_temps(r, out, depth + 1);
        }
        Expr::Unary(op, x, _) if op == "*" => {
            let r = strip_paren(x);
            if matches!(r, Expr::MethodCall(..) | Expr::Call(..)) {
                out.push((&**x, r));
            }
            tail_temps(r, out, depth + 1);
        }
        Expr::Unary(_, x, _) => tail_temps(x, out, depth + 1),
        Expr::Binary(_, l, r, _) => {
            tail_temps(l, out, depth + 1);
            tail_temps(r, out, depth + 1);
        }
        _ => {}
    }
}

/// A const fn std marks `#[rustc_promotable]` whose call of constants is promoted to a static as a constructor's is:
/// `&RawWakerVTable::new(clone, wake, wake_by_ref, drop)` (tokio's `waker_vtable::<W>()`)
pub(crate) fn rustc_promotable_call(p: &crate::parse::Path) -> bool {
    let n = p.segs.len();
    n >= 2 && p.segs[n - 2].name == "RawWakerVTable" && p.segs[n - 1].name == "new"
}

/// A standard layout query with a written type is evaluated at compile time.
pub(crate) fn promotable_layout_query(prog: &Program, p: &crate::parse::Path) -> bool {
    matches!(p.segs.as_slice(), [root, module, method]
        if matches!(root.name.as_str(), "std" | "core") && module.name == "mem"
            && matches!(method.name.as_str(), "size_of" | "align_of") && method.args.len() == 1)
        && prog.fn_by_p(&crate::program::PPath::of(p), None).is_none()
}

fn made_temp(prog: &Program, x: &Expr) -> bool {
    let mut x = x;
    while let Expr::Paren(p) = x {
        x = p;
    }
    match x {
        Expr::MethodCall(..) => true,
        // (a fn's call; a constructor's (`Some(v)`, `W(v)`) is promoted to a static only when its arguments are
        // constants, as a tuple literal is)
        Expr::Call(f, args) => match &**f {
            Expr::Path(None, p) if args.is_empty() && promotable_layout_query(prog, p) => false,
            Expr::Path(_, p) if rustc_promotable_call(p) => args.iter().any(|a| runtime_value(prog, a)),
            Expr::Path(_, p) if p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')) => true,
            // (`AddFlags(1)` of a fn named so, beside a braced `struct AddFlags`: a call, as the lowering takes it)
            Expr::Path(_, p) => args.iter().any(|a| runtime_value(prog, a)) || prog.fn_by_p(&crate::program::PPath::of(p), None).is_some(),
            _ => false,
        },
        Expr::Macro(p, ..) => p.segs.last().is_some_and(|s| s.name == "vec" || s.name == "format"),
        // (a tuple / array / struct literal of a value only known when it runs (`(v,)` of a local v): not promoted to a
        // static as a constant one is (`&(1, 2)`), so a temporary)
        Expr::Tuple(xs) | Expr::Array(xs) => !xs.is_empty() && xs.iter().any(|x| runtime_value(prog, x)),
        // (`[x; 2]` of a local x likewise: `&[x; 2]` returned is E0515; `&[7u8; N]` is promoted)
        Expr::Repeat(x, _) => runtime_value(prog, x),
        Expr::Struct(_, fs, None) => fs.iter().any(|f| runtime_value(prog, &f.1)),
        // (`S { a: 3, ..s }`: the base's other fields are read too)
        Expr::Struct(_, fs, Some(b)) => runtime_value(prog, b) || fs.iter().any(|f| runtime_value(prog, &f.1)),
        // (`&{ let v = 4; (v,) }`: a block's value is a temporary, moved or copied out of what its tail names)
        Expr::Block(None, _, b) => block_tail(b).is_some_and(|t| runtime_value(prog, t)),
        // (a `match` / `if` value (`(match f { true => a, false => b }).loan()`): a value expression, so a temporary)
        Expr::Match(..) | Expr::If(..) => true,
        _ => false,
    }
}

/// The value a block ends with (its tail), if it has one
fn block_tail(b: &crate::parse::Block) -> Option<&Expr> {
    match b.stmts.last() {
        Some(crate::parse::Stmt::Expr(t, false)) => Some(t),
        _ => None,
    }
}

/// e's value is only known when it runs: it reads a local (a lowercase name), calls something or makes a temporary
fn runtime_value(prog: &Program, e: &Expr) -> bool {
    match e {
        Expr::Paren(x) | Expr::Field(x, _, _) | Expr::Cast(x, _) | Expr::Unary(_, x, _) | Expr::Ref(_, x) => runtime_value(prog, x),
        Expr::Path(None, p) => p.segs.len() == 1 && p.segs[0].name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !matches!(p.segs[0].name.as_str(), "true" | "false"),
        Expr::Call(..) | Expr::MethodCall(..) | Expr::Index(..) | Expr::Macro(..) => true,
        // (a block, an `if` or a `match` is the value it ends with: `({ 1 },)` and `(if true { 1 } else { 2 },)` are
        // promoted as rustc does; a runtime condition or scrutinee makes it a temporary)
        Expr::Block(_, _, b) => block_tail(b).is_some_and(|t| runtime_value(prog, t)),
        Expr::If(c, t, e) => runtime_value(prog, c) || block_tail(t).is_some_and(|t| runtime_value(prog, t)) || e.as_deref().is_some_and(|e| runtime_value(prog, e)),
        Expr::Match(x, arms) => runtime_value(prog, x) || arms.iter().any(|a| runtime_value(prog, &a.body) || a.guard.as_ref().is_some_and(|g| runtime_value(prog, g))),
        Expr::Binary(_, a, b, _) => runtime_value(prog, a) || runtime_value(prog, b),
        _ => made_temp(prog, e),
    }
}

/// The local a place expression is rooted at (`v` of `v.f[i]`)
pub(crate) fn root_local(e: &Expr) -> Option<&str> {
    match e {
        Expr::Path(None, p) => super::ident_of(p),
        Expr::Field(x, ..) | Expr::Index(x, ..) | Expr::Paren(x) => root_local(x),
        _ => None,
    }
}

/// Whether e names the local n (in a closure's body too; not in a macro's arguments)
pub(crate) fn mentions(e: &Expr, n: &str) -> bool {
    if let Expr::Path(None, p) = e {
        if super::ident_of(p) == Some(n) {
            return true;
        }
    }
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |c| {
        if !found && mentions(c, n) {
            found = true;
        }
    });
    found
}

/// The addresses of marks lists that are in orig, for the same nodes of copy, a clone of orig the lowering made
pub fn copy_marks(orig: &Expr, copy: &Expr, marks: &mut Vec<usize>, depth: u32) {
    if depth > 32 {
        return;
    }
    if marks.contains(&(orig as *const Expr as usize)) {
        marks.push(copy as *const Expr as usize);
    }
    let (mut a, mut b): (Vec<*const Expr>, Vec<*const Expr>) = (vec![], vec![]);
    crate::ast_closure::each_child_pub(orig, &mut |c| a.push(c as *const Expr));
    crate::ast_closure::each_child_pub(copy, &mut |c| b.push(c as *const Expr));
    if a.len() == b.len() {
        for (x, y) in a.into_iter().zip(b) {
            // SAFETY: the children of orig and copy, which outlive this call
            copy_marks(unsafe { &*x }, unsafe { &*y }, marks, depth + 1);
        }
    }
}

/// `let x = &*R.m();` / `&R.m().f` with R a temporary a call makes: the `let` extends what `&` borrows (the call's
/// result), not R, the receiver it is made from, which goes away at the end of the statement (E0716 when the result
/// borrows it: `&mut *RefCell::new(1).borrow_mut()`, `&*String::from("b").as_str()`). Its address, for direct
pub fn direct_ref_recv(prog: &Program, a: &Expr, out: &mut Vec<usize>) {
    fn strip(mut e: &Expr) -> &Expr {
        while let Expr::Paren(p) = e {
            e = p;
        }
        e
    }
    let Expr::Ref(_, x) = strip(a) else { return };
    let mut y = strip(x);
    loop {
        match y {
            Expr::Field(b, ..) | Expr::Index(b, ..) => y = strip(b),
            Expr::Unary(op, b, _) if op == "*" => y = strip(b),
            Expr::MethodCall(r, ..) => {
                if made_temp(prog, r) {
                    out.push(&**r as *const Expr as usize);
                }
                return;
            }
            _ => return,
        }
    }
}

/// A path that names a tuple struct's or a variant's constructor, not a fn (`Some`, `W`, `Self`, `Option::Some::<T>`;
/// not `some` of `let some = Some;`)
pub(crate) fn is_ctor_path(prog: &Program, f: &Expr) -> bool {
    let Expr::Path(_, p) = f else { return false };
    // (a path that names a variant or a tuple struct, not a local fn pointer written in upper case
    // (`let F: fn(&String) -> &String = id; F(&temp())`), whose arguments are a call's)
    if !p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_uppercase())) {
        return false;
    }
    let pp = crate::program::PPath::of(p);
    prog.variant_by_p(&pp, None).is_some() || (prog.struct_by_p(&pp, None).is_some() && prog.fn_by_p(&pp, None).is_none())
}

/// The temporaries a `let`'s initializer borrows that the `let` extends: `&e` (direct_ref) as the initializer or
/// within its extending expressions, the arguments of a tuple struct's or a variant's constructor, the fields of a
/// tuple, array or struct literal (`let x = Some((&temp(), W(&temp())));`). Block tails of let initializers
/// receive their extension when lowering the block itself.
pub fn extended_refs(prog: &Program, e: &Expr, out: &mut Vec<usize>) {
    collect_refs(prog, e, out, false);
}

/// Function arguments can carry borrows through block tails nested in their fields.
fn collect_refs(prog: &Program, e: &Expr, out: &mut Vec<usize>, block_tails: bool) {
    let mut x = e;
    while let Expr::Paren(p) | Expr::Cast(p, _) = x {
        x = p;
    }
    match x {
        Expr::Ref(..) => direct_ref(prog, x, out),
        Expr::Call(f, a) if is_ctor_path(prog, f) => {
            for y in a {
                collect_refs(prog, y, out, block_tails);
            }
        }
        Expr::Tuple(xs) | Expr::Array(xs) => {
            for y in xs {
                collect_refs(prog, y, out, block_tails);
            }
        }
        Expr::Struct(_, fs, None) => {
            for f in fs {
                collect_refs(prog, &f.1, out, block_tails);
            }
        }
        Expr::Block(_, _, block) if block_tails && let Some(tail) = block_tail(block) => {
            collect_refs(prog, tail, out, block_tails);
        }
        _ => {}
    }
}

/// `&e` with e a temporary that is never promoted to a static: the result of a call of a fn (not a struct's or
/// variant's constructor), of a method, of `vec!` / `format!` (its addresses, for direct_temps)
pub fn direct_ref(prog: &Program, a: &Expr, out: &mut Vec<usize>) {
    fn strip(mut e: &Expr) -> &Expr {
        while let Expr::Paren(p) = e {
            e = p;
        }
        e
    }
    if let Expr::Ref(mutable, x) = strip(a) {
        // A mutable reference to a block's value borrows a temporary even
        // when its tail is a unit struct. Empty arrays can be promoted.
        let block_temp = *mutable && matches!(strip(x), Expr::Block(_, _, block)
            if block_tail(block).is_some_and(|tail| match strip(tail) {
                Expr::Array(items) => !items.is_empty(),
                Expr::Repeat(value, count) => runtime_value(prog, value) || prog.eval_const(count, 0) != Ok(0),
                _ => true,
            }));
        if block_temp || made_temp(prog, x) {
            out.push(&**x as *const Expr as usize);
            out.push(strip(x) as *const Expr as usize);
        }
        // (`&f().0`, `&x.borrow().1`, `&v.clone()[0]`: a place in such a temporary (temp_root tells, with the types))
        let mut y = strip(x);
        while let Expr::Field(b, ..) | Expr::Index(b, ..) | Expr::Unary(_, b, _) = y {
            if matches!(y, Expr::Unary(op, ..) if op != "*") {
                break;
            }
            if made_temp(prog, b) {
                out.push(&**x as *const Expr as usize);
                break;
            }
            y = strip(b);
        }
        // (`&*Box::new(1)`: a borrow of what a temporary owns)
        if let Expr::Unary(op, y, _) = strip(x) {
            if op == "*" && made_temp(prog, y) {
                out.push(&**x as *const Expr as usize);
            }
        }
    }
}

/// ZUSTC_BORROWCK=n: the level of the check (read once: it is asked for each function)
pub fn level() -> u8 {
    static L: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *L.get_or_init(|| match std::env::var("ZUSTC_BORROWCK") {
        Ok(v) => v.parse().unwrap_or(2),
        Err(_) => 2,
    })
}

fn bk_debug() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var_os("ZUSTC_BK_DEBUG").is_some())
}

/// `Copy` for the borrow checker. Unlike `Program::implements`, a derived `Copy` on a generic type also needs its
/// type arguments to be `Copy`, and `&mut T` counts as `Copy` (it is reborrowed where it is passed, which is what
/// almost every use does)
pub fn is_copy(prog: &Program, t: Ty, depth: u32) -> bool {
    copy_kind::<false>(prog, t, depth)
}

/// Byte copying in clone operations requires both Copy and a Clone with no user code.
pub(crate) fn is_proven_copy(prog: &Program, t: Ty) -> bool {
    copy_kind::<true>(prog, t, 0)
}

fn copy_kind<const STRICT: bool>(prog: &Program, t: Ty, depth: u32) -> bool {
    if depth > 16 {
        return !STRICT;
    }
    // A mutable reference inside an aggregate is moved. There is no reborrow of the field or element.
    let part = |t| !matches!(t, Ty::Ref(true, _)) && copy_kind::<STRICT>(prog, t, depth + 1);
    match t {
        Ty::Ref(m, _) => !STRICT || !m,
        Ty::Ptr(..) | Ty::Fn(_) | Ty::Never | Ty::Unit => true,
        Ty::Param(_) => !STRICT,
        Ty::Assoc(_) if STRICT => false,
        Ty::Array(e, _) => part(*e),
        Ty::Slice(_) | Ty::Str | Ty::Dyn(_) | Ty::Box(_) => false,
        Ty::Struct(sid) => {
            let sd = &prog.structs[sid as usize];
            if sd.symbolic {
                return !STRICT;
            }
            // (a type parameter's placeholder: Copy when its bounds say so)
            // (a bound with Copy among its supertraits too, `T: Num` of `trait Num: Copy`)
            // (a placeholder's associated type (`<T as Op>::Output#`): taken for Copy, as what makes it so may be
            // a where clause of its trait (`trait Op where Self::Output: Copy`) or of the fn, which are not read)
            // (unless those bounds are all it has, prog.assoc_placeholder_closed: a free fn's `T::Out` that no where
            // clause bounds by Copy is moved (moves/region-var-in-moved-ty-issue-133118))
            if let Some(bs) = &sd.placeholder {
                if STRICT {
                    return false;
                }
                let copy = bs.iter().any(|b| prog.bound_implies(b, &["Copy"], false, 0));
                return copy || sd.name.starts_with('<') && !prog.assoc_placeholder_closed(sid);
            }
            let base = prog.base_of(sid);
            if prog.closure_of_struct.contains_key(&base) {
                // A mutable capture is stored as a raw pointer. Unlike a
                // pointer captured by value, it makes both this closure and
                // any closure that owns it non-Copy.
                return sd.fields.iter().enumerate().all(|(i, f)| {
                    !(matches!(f.1, Ty::Ptr(..)) && prog.ref_capture(sid, i) == Some(true)) && part(f.1)
                });
            }
            if prog.is_tuple(sid) {
                return sd.fields.iter().all(|f| part(f.1));
            }
            let has_copy = if STRICT {
                // Derived Copy constrains every type argument. An explicit Copy impl
                // may only cover some instances, and a custom Clone can run user code.
                prog.derived.get(&base).is_some_and(|traits| {
                    traits.iter().any(|tr| tr == "Copy") && traits.iter().any(|tr| tr == "Clone")
                }) && sd.args.iter().copied().all(part)
            } else {
                // (std's ManuallyDrop<T> is Copy when T is, and the prelude's has no impl: its field says; and std's
                // derived Copy of iter::RepeatWith<F>, its closure's, for a closure that holds no reference: a capture
                // by reference is a pointer field, by `&mut` too (`repeat_with(|| { n += 1; n })`, moved))
                // (an instance the impl's where clause bindings exclude, `impl<T: Copy> Copy for S<T> where S<T>:
                // Tr<Out = T>` of `S<u8>` whose `Out` is `S<u8>`: moved (issue-25700))
                prog.impls.contains(&(base, "Copy".to_string())) && (base == sid || !prog.copy_impl_excluded(t))
                    // A derived impl bounds its parameters even in PhantomData or behind references.
                    && (sd.args.is_empty() || prog.is_prelude_struct(base)
                        || !prog.derived.get(&base).is_some_and(|ds| ds.iter().any(|d| d == "Copy"))
                        || sd.args.iter().copied().all(part))
                    || prog.structs[base as usize].name == "ManuallyDrop" && prog.is_prelude_struct(base)
                    || prog.structs[base as usize].name == "__IterRepeatWith" && prog.is_prelude_struct(base)
                        && !sd.fields.iter().any(|f| prog.holds_ref_capture(f.1, 0))
            };
            has_copy && sd.fields.iter().all(|f| part(f.1))
                && sd.variants.iter().all(|v| v.fields.iter().all(|f| part(f.1)))
        }
        _ => true,
    }
}

/// How t holds references, for a copy of it: 0 none, 1 only in types whose `Copy` impl is for their 'static
/// instance (`impl Copy for Foo<'static>`, and tuples and arrays of them), 2 others too. A copy of a value whose type
/// is 1 proves its type `Copy`, so what it borrows must be 'static
pub fn static_copy(prog: &Program, t: Ty, depth: u32) -> u8 {
    match t {
        _ if depth > 8 => 2,
        Ty::Struct(sid) if prog.static_copy.contains(&prog.base_of(sid)) => 1,
        Ty::Array(e, _) => static_copy(prog, *e, depth + 1),
        Ty::Struct(sid) if prog.is_tuple(sid) => prog.structs[sid as usize].fields.iter().map(|f| static_copy(prog, f.1, depth + 1)).max().unwrap_or(0),
        _ => 2 * has_refs(prog, t, 0) as u8,
    }
}

/// A tuple pattern implicitly dereferences its argument. An explicit reference
/// pattern inside it resets the binding mode and can move a non-Copy field.
pub(crate) fn moves_through_ref(prog: &Program, pat: &Pat, mut ty: Ty, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match pat {
        Pat::Ref(_, inner) => matches!(ty, Ty::Ref(_, t) if matches!(&**inner, Pat::Ident(false, ..)) && pat_moves(prog, inner, *t, 0)),
        Pat::Tuple(parts) => {
            while let Ty::Ref(_, inner) = ty {
                ty = *inner;
            }
            let Ty::Struct(sid) = ty else { return false };
            if !prog.is_tuple(sid) { return false; }
            let fs = &prog.structs[sid as usize].fields;
            Cx::tuple_fields(parts.iter(), fs.len(), super::SP).is_ok_and(|pairs| {
                pairs.iter().any(|(i, sub)| moves_through_ref(prog, sub, fs[*i].1, depth + 1))
            })
        }
        _ => false,
    }
}

/// Whether `let p = v;` with v of type t moves v, or a part of it, out: p binds by value a part whose type is not
/// Copy (`let (n, _) = pair;` with n an integer copies). An enum variant's pattern, or a part whose type is not
/// followed: as binds_by_value
pub fn pat_moves(prog: &Program, p: &Pat, t: Ty, depth: u32) -> bool {
    if depth > 8 {
        return crate::ast_closure::binds_by_value(p);
    }
    let parts = |ps: &[Pat], fs: &[(String, Ty, u32)]| match Cx::tuple_fields(ps.iter(), fs.len(), super::SP) {
        Ok(v) => v.iter().any(|(i, q)| pat_moves(prog, q, fs[*i].1, depth + 1)),
        Err(_) => ps.iter().any(crate::ast_closure::binds_by_value),
    };
    match p {
        Pat::Wild | Pat::Rest => false,
        // (`x` / `x @ ..` binds the whole by value; `ref x` borrows; an uppercase name is a constant or a unit variant)
        Pat::Ident(by_ref, _, n, sub) => {
            if *by_ref {
                sub.as_deref().is_some_and(|q| pat_moves(prog, q, t, depth + 1))
            } else if n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && n != "_" {
                // (a `&mut` bound by value is moved: a pattern does not reborrow it, as an argument is)
                !is_copy(prog, t, 0) || matches!(t, Ty::Ref(true, _))
            } else {
                false
            }
        }
        Pat::Tuple(ps) => match t {
            Ty::Struct(sid) if prog.is_tuple(sid) => parts(ps, &prog.structs[sid as usize].fields),
            _ => crate::ast_closure::binds_by_value(p),
        },
        // (`&mut n` / `&n` of a reference: the reference is not moved, its referent is matched)
        Pat::Ref(_, q) => match t {
            Ty::Ref(_, i) => pat_moves(prog, q, *i, depth + 1),
            _ => crate::ast_closure::binds_by_value(p),
        },
        // (a struct's pattern, or an enum variant's: the variant's fields, by its name (`E::V(n, _)`))
        Pat::TupleStruct(path, ps) => match t {
            Ty::Struct(sid) if !prog.is_tuple(sid) => match variant_fields(prog, sid, path) {
                Some(fs) => parts(ps, fs),
                None => crate::ast_closure::binds_by_value(p),
            },
            _ => crate::ast_closure::binds_by_value(p),
        },
        Pat::Struct(path, named, _) => match t {
            Ty::Struct(sid) if !prog.is_tuple(sid) => match variant_fields(prog, sid, path) {
                Some(fs) => named.iter().any(|(n, q)| fs.iter().find(|f| f.0 == *n).map_or(crate::ast_closure::binds_by_value(q), |f| pat_moves(prog, q, f.1, depth + 1))),
                None => crate::ast_closure::binds_by_value(p),
            },
            _ => crate::ast_closure::binds_by_value(p),
        },
        _ => crate::ast_closure::binds_by_value(p),
    }
}

/// The fields a struct's or a variant's pattern (path) matches in a value of the struct sid: a struct's own, or those
/// of the enum's variant the path's last segment names
fn variant_fields<'p>(prog: &'p Program, sid: u32, path: &crate::parse::Path) -> Option<&'p [(String, Ty, u32)]> {
    let sd = &prog.structs[sid as usize];
    if sd.variants.is_empty() && !sd.is_enum {
        return Some(&sd.fields);
    }
    let name = path.segs.last()?.name.as_str();
    sd.variants.iter().find(|v| v.name == name).map(|v| v.fields.as_slice())
}

/// The prelude's iterator and view types: raw pointers into what they were made from, so they hold the loan of it
const VIEWS: &[&str] = &[
    "Windows", "Chunks", "ChunksExact", "Iter", "IterMut", "__SetHeapIter", "Chars", "DebugStruct", "DebugTuple", "DebugMap", "MutexGuard", "RwLockReadGuard", "RwLockWriteGuard", "Ref", "RefMut", "PeekMut", "HmIter",
    "HmIterMut", "HmSetIter", "BtIter", "BtIterMut", "__BtProjection", "DqIter", "DqIterMut", "Split", "SplitTerminator", "__SplitTerminatorFn", "SplitStr", "__SliceSplit", "MatchIndices", "RSplitStr", "__MatchIndicesFn", "__MatchesFn", "__RSplitFn", "__SplitInclusiveFn", "__SplitInclusiveStr", "CharIndices", "EncodeUtf16", "Bytes", "SplitFn", "EscapeDebug", "EscapeDefault",
    "__LinkedListIter", "__VecDrain", "__VecSplice", "StrDrain",
];

/// Whether a closure's body ends only with values that borrow nothing: a literal (`"big"`, `&5`, a number) at each
/// end of its `if`s, `match`es and blocks, or one that diverges (`panic!()`), and no `return` or `?` (Bk::confined:
/// `v.map(|x| if x > threshold { "big" } else { "small" })` holds no loan of threshold, though its result is a `&str`)
pub fn static_results(body: &Expr) -> bool {
    static_tail(body, 0) && !may_exit(body, 0, false)
}

fn static_tail(e: &Expr, depth: u32) -> bool {
    if depth > 32 {
        return false;
    }
    let block = |b: &crate::parse::Block| match b.stmts.last() {
        Some(crate::parse::Stmt::Expr(t, false)) => static_tail(t, depth + 1),
        Some(crate::parse::Stmt::Let(..) | crate::parse::Stmt::Expr(_, true) | crate::parse::Stmt::Item(_)) | None => true,
    };
    match e {
        Expr::Paren(x) => static_tail(x, depth + 1),
        Expr::Lit(..) => true,
        Expr::Ref(false, x) => matches!(strip_paren(x), Expr::Lit(..)),
        Expr::If(_, b, els) => block(b) && els.as_deref().is_none_or(|x| static_tail(x, depth + 1)),
        Expr::Match(_, arms) => arms.iter().all(|a| static_tail(&a.body, depth + 1)),
        Expr::Block(_, _, b) => block(b),
        Expr::Macro(p, ..) => p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "panic" | "unreachable" | "todo" | "unimplemented")),
        _ => false,
    }
}

/// Whether e may leave the closure it is in other than by its value: a `return` or a `?` (not one of a closure inside
/// it, which leaves that one), or a macro whose tokens may write them
fn may_exit(e: &Expr, depth: u32, opaque_macros: bool) -> bool {
    may_exit_with(e, depth, opaque_macros, true)
}

fn may_exit_with(e: &Expr, depth: u32, opaque_macros: bool, include_try: bool) -> bool {
    may_exit_except_err(e, depth, opaque_macros, include_try, false)
}

fn may_exit_except_err(e: &Expr, depth: u32, opaque_macros: bool, include_try: bool, owned_err: bool) -> bool {
    if depth > 64 {
        return true;
    }
    let visit = |e: &Expr| may_exit_except_err(e, depth + 1, opaque_macros, include_try, owned_err);
    let block = |b: &crate::parse::Block| {
        b.stmts.iter().any(|st| match st {
            crate::parse::Stmt::Expr(x, _) => visit(x),
            crate::parse::Stmt::Let(_, _, init, els, _) => init.as_ref().is_some_and(visit) || els.is_some(),
            crate::parse::Stmt::Item(_) => false,
        })
    };
    match e {
        Expr::Return(Some(value), _) if owned_err
            && let Expr::Call(ctor, args) = strip_paren(value)
            && matches!(strip_paren(ctor), Expr::Path(None, path) if ident_of(path) == Some("Err"))
            && let [arg] = args.as_slice() => visit(arg),
        Expr::Return(..) => true,
        Expr::Try(x) => include_try || visit(x),
        Expr::Closure(..) | Expr::Lit(..) | Expr::Path(..) | Expr::Continue(..) | Expr::StructRest(_) => false,
        // Do not mistake a format specifier like `{:?}` in a string
        // literal for a try expression that can leave the closure.
        Expr::Macro(_, toks, _) => opaque_macros || (toks.contains("return") || toks.contains('?'))
            && crate::lexer::tokenize(toks.as_bytes()).iter().any(|&(_, a, b)| matches!(&toks[a..b], "return" | "?")),
        Expr::Paren(x) | Expr::Unary(_, x, _) | Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::Field(x, ..) | Expr::Cast(x, _) | Expr::Let(_, x) => visit(x),
        Expr::Binary(_, a, b, _) | Expr::Index(a, b, _) | Expr::Assign(a, b, _) | Expr::AssignOp(_, a, b, _) | Expr::Repeat(a, b) => visit(a) || visit(b),
        Expr::Call(f, args) => visit(f) || args.iter().any(visit),
        Expr::MethodCall(r, _, _, args, _) => visit(r) || args.iter().any(visit),
        Expr::Tuple(es) | Expr::Array(es) => es.iter().any(visit),
        Expr::Struct(_, fs, base) => fs.iter().any(|f| visit(&f.1)) || base.as_deref().is_some_and(visit),
        Expr::Range(a, b, _) => a.as_deref().is_some_and(visit) || b.as_deref().is_some_and(visit),
        Expr::If(c, b, els) => visit(c) || block(b) || els.as_deref().is_some_and(visit),
        Expr::Match(x, arms) => visit(x) || arms.iter().any(|a| a.guard.as_ref().is_some_and(visit) || visit(&a.body)),
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => block(b),
        Expr::While(_, c, b) | Expr::For(_, _, c, b) => visit(c) || block(b),
        Expr::Break(_, v, _) => v.as_deref().is_some_and(visit),
    }
}

/// Whether a value of type t cannot hold a closure (Bk::confined): numbers, strs, references, slices, arrays, tuples and
/// boxes of such types, the prelude's collections, `Option` and `Result` of them, and ordinary fields of structs.
pub(super) fn holds_no_closure(prog: &Program, ty: Ty) -> bool {
    names_no_closure(prog, ty, object_holds_no_closure)
}

/// holds_no_closure, with what is asked of a trait object's text
fn names_no_closure(prog: &Program, mut ty: Ty, object_ok: fn(&Program, &str) -> bool) -> bool {
    let mut pending = Vec::new();
    let mut seen = crate::fxhash::FxSet::default();
    loop {
        match ty {
            Ty::Ref(_, inner) | Ty::Slice(inner) | Ty::Array(inner, _) | Ty::Box(inner) | Ty::Ptr(_, inner) => {
                ty = *inner;
                continue;
            }
            Ty::Struct(sid) if !prog.is_placeholder(sid) => {
                let st = &prog.structs[sid as usize];
                let base = prog.base_of(sid);
                if prog.closure_of_struct.contains_key(&base) {
                    return false;
                }
                let bs = &prog.structs[base as usize];
                let prelude = prog.struct_item.get(base as usize).is_some_and(|&i| i >= prog.prelude_from);
                let name = bs.name.strip_prefix("__p_").unwrap_or(&bs.name);
                let container = crate::program::is_tuple_name(name)
                    || (prelude && matches!(name, "Vec" | "VecDeque" | "Option" | "Result" | "String" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet"));
                if container {
                    if let Some((&first, rest)) = st.args.split_first() {
                        pending.extend(rest.iter().copied());
                        ty = first;
                        continue;
                    }
                } else if (!bs.generics.is_empty() || prog.adt_regions.get(&base).is_some_and(|r| !r.lts.is_empty()))
                    && seen.insert(sid)
                {
                    // Only walking fields can revisit the same instantiated type.
                    pending.extend(st.fields.iter().chain(st.variants.iter().flat_map(|v| &v.fields)).map(|f| f.1));
                }
            }
            // A type parameter belongs to the caller and cannot name a closure made here.
            Ty::Struct(_) | Ty::Param(_) | Ty::Str | Ty::Bool | Ty::Char | Ty::Unit | Ty::F32 | Ty::F64 => {}
            ty if ty.is_int() => {}
            Ty::Dyn(object) if object_ok(prog, object) => {}
            _ => return false,
        }
        let Some(next) = pending.pop() else { return true };
        ty = next;
    }
}

/// Whether a `dyn object` cannot hold a closure: a trait of the program's whose impls are all for types with no
/// parameters, which name all that they hold
#[cold]
fn object_holds_no_closure(prog: &Program, object: &str) -> bool {
    let name = crate::types::dyn_autos(object).0;
    prog.tdb.user.contains(name) && prog.tdb.clauses.get(name).is_some_and(|impls| {
        impls.iter().all(|c| c.n == 0 && match c.self_ty {
            Some(Ty::Struct(sid)) => prog.adt_regions.get(&prog.base_of(sid)).is_none_or(|r| r.lts.is_empty()),
            Some(t) => t.is_int() || matches!(t, Ty::Str | Ty::Bool | Ty::Char | Ty::Unit | Ty::F32 | Ty::F64),
            None => false,
        })
    })
}

/// Whether a value of type t owns all it holds, with no loan in it: numbers, boxes (of a trait object whose region is
/// the box's default `'static`, `Box<dyn Error + Send + Sync>`), arrays, the prelude's owning collections, `Option`
/// and `Result`, tuples of such types, and structs of the program with no type or lifetime parameter. Not a
/// reference, a pointer, a type parameter, a closure, nor a struct with parameters (an iterator adapter)
pub(super) fn owns_no_loan(prog: &Program, ty: Ty) -> bool {
    let mut pending = vec![ty];
    let mut seen = crate::fxhash::FxSet::default();
    while let Some(ty) = pending.pop() {
        match ty {
            Ty::Box(inner) => match *inner {
                Ty::Dyn(n) => {
                    if n.contains('\'') && !static_dyn_text(n) {
                        return false;
                    }
                }
                inner => pending.push(inner),
            },
            Ty::Slice(inner) | Ty::Array(inner, _) => pending.push(*inner),
            Ty::Struct(sid) if !prog.is_placeholder(sid) => {
                if !seen.insert(sid) {
                    continue;
                }
                let base = prog.base_of(sid);
                if prog.closure_of_struct.contains_key(&base) {
                    return false;
                }
                let st = &prog.structs[sid as usize];
                let bs = &prog.structs[base as usize];
                let prelude = prog.struct_item.get(base as usize).is_some_and(|&i| i >= prog.prelude_from);
                let name = bs.name.strip_prefix("__p_").unwrap_or(&bs.name);
                if crate::program::is_tuple_name(name)
                    || prelude && matches!(name, "Vec" | "VecDeque" | "Option" | "Result" | "String" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet")
                {
                    pending.extend(st.args.iter().copied());
                } else if prelude || !bs.generics.is_empty() || prog.adt_regions.get(&base).is_some_and(|r| !r.lts.is_empty()) {
                    return false;
                }
            }
            Ty::Str | Ty::Bool | Ty::Char | Ty::Unit | Ty::F32 | Ty::F64 => {}
            ty if ty.is_int() => {}
            _ => return false,
        }
    }
    true
}

/// Whether a trait object's text says it holds no reference: its principal trait is `Any` (`'static` by its
/// supertrait) or a bound is `'static`
pub(crate) fn static_dyn_text(n: &str) -> bool {
    let mut parts = n.split('+').map(str::trim);
    let first = parts.next().unwrap_or("");
    let principal = first.rsplit("::").next().unwrap_or(first);
    principal == "Any" || n.split('+').any(|b| b.trim() == "'static")
}

pub fn is_view(prog: &Program, sid: u32) -> bool {
    let b = prog.base_of(sid);
    VIEWS.contains(&prog.structs[b as usize].name.as_str()) && prog.struct_item.get(b as usize).is_some_and(|&i| i >= prog.prelude_from)
}

// The prelude does not spell out the lifetimes of guards and
// iterators. Even a result with no region slots may contain one.
fn contains_view(prog: &Program, ty: Ty, depth: u32) -> bool {
    if depth >= 24 { return true; }
    match ty {
        Ty::Struct(sid) => is_view(prog, sid)
            || prog.structs[sid as usize].args.iter().any(|&arg| contains_view(prog, arg, depth + 1)),
        Ty::Box(t) | Ty::Slice(t) | Ty::Array(t, _) => contains_view(prog, *t, depth + 1),
        _ => false,
    }
}

/// Whether a trait object's text names a lifetime other than `'static` and those its `for<..>` binds: `dyn Fn() + 'a`,
/// `dyn Iterator<Item = &'a str>`; not `dyn Fn() -> &'static str` or `dyn for<'x> Fn(&'x str)`
fn dyn_names_lifetime(n: &str) -> bool {
    let bound: Vec<&str> = n.trim_start().strip_prefix("for<").and_then(|r| r.split_once('>')).map_or(vec![], |(ls, _)| ls.split(',').map(str::trim).collect());
    n.match_indices('\'').any(|(i, _)| {
        let name: String = n[i..].chars().take_while(|c| *c == '\'' || c.is_alphanumeric() || *c == '_').collect();
        name != "'static" && !bound.contains(&name.as_str())
    })
}

/// Whether the name of a placeholder's associated type (Program::assoc_placeholder), `<T as Foo<'a>>::Bar#`, has a
/// lifetime in its trait's arguments: the value may borrow for it, whatever the type is
#[cold]
fn projection_names_lifetime(name: &str) -> bool {
    name.starts_with('<') && name.rsplit_once(">::").is_some_and(|(of, _)| of.contains('\''))
}

/// Whether all that a value of type t may borrow for is the lifetimes of such associated types (projection_names_lifetime),
/// `Result<<V as Seed<'de>>::Value, Error>`: what a call that gives one takes is in it only where the signature says so
#[cold]
#[inline(never)]
pub(crate) fn borrows_by_projection(prog: &Program, t: Ty, depth: u32) -> bool {
    match t {
        Ty::Struct(s) if prog.is_placeholder(s) => projection_names_lifetime(&prog.structs[s as usize].name),
        Ty::Struct(s) if depth < 8 && (prog.is_tuple(s) || prog.struct_item.get(prog.base_of(s) as usize).is_some_and(|&item| item >= prog.prelude_from)) && !is_view(prog, s) => {
            let mut holding = prog.structs[s as usize].args.iter().filter(|&&a| has_refs(prog, a, 0)).peekable();
            holding.peek().is_some() && holding.all(|&a| borrows_by_projection(prog, a, depth + 1))
        }
        _ => false,
    }
}

/// Whether a value of type t may hold a reference (and so a loan)
pub fn has_refs(prog: &Program, t: Ty, _depth: u32) -> bool {
    has_refs_with(prog, t, false)
}

/// has_refs, where elided_dyn: a trait object whose type names no lifetime (`Box<dyn FnOnce() + Send>`) holds none,
/// as its default object lifetime outside an expression is `'static`. For what a let's value may borrow of its
/// initializer's temporaries: `let job = jobs.lock().unwrap().pop();` drops the guard at the `;`, as rustc does
pub fn has_refs_with(prog: &Program, t: Ty, elided_dyn: bool) -> bool {
    // (the structs already answered: a few, so a list)
    // (dyn_static: inside a field of a prelude struct that names no type or lifetime parameter, where a trait object
    // written anywhere is `'static` (`Command`'s `Vec<Box<dyn FnMut() -> .. + Send + Sync>>`))
    // (ELIDED_DYN a constant: has_refs, at most calls, is the walk it was)
    fn go<const ELIDED_DYN: bool>(prog: &Program, t: Ty, seen: &mut Vec<u32>, memo: &mut Vec<(u32, bool)>, dyn_static: bool) -> bool {
        let go = go::<ELIDED_DYN>;
        match t {
            Ty::Ref(..) => true,
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => go(prog, *i, seen, memo, dyn_static),
            // (a trait object holds what it was made of, unless its type says it is `'static`: `dyn Any` (whose
            // trait has `'static` for a supertrait, as a panic's payload, `Box<dyn Any + Send>`) or one written
            // `+ 'static`)
            Ty::Dyn(n) => !dyn_static && !static_dyn_text(n) && !(ELIDED_DYN && !dyn_names_lifetime(n)),
            Ty::Param(_) => true,
            Ty::Struct(sid) => {
                // (a recursive type: what it holds is what the rest of it holds)
                if seen.contains(&sid) {
                    return false;
                }
                if !dyn_static && let Some(&(_, r)) = memo.iter().find(|m| m.0 == sid) {
                    return r;
                }
                if seen.len() > 64 {
                    return true;
                }
                seen.push(sid);
                let sd = &prog.structs[sid as usize];
                // (a closure holds what it captures by reference as raw pointers; one with no `move` that holds a copy
                // of a value it uses borrows it, as rustc's closures capture what they only read by reference)
                let cd = prog.closure_of_struct.get(&prog.base_of(sid)).and_then(|c| prog.closures.get(c));
                // (`by_move` is also set when every capture is by value: the `move` keyword is not known here)
                let clo = cd.is_some_and(|cd| sd.fields.iter().any(|f| matches!(f.1, Ty::Ptr(..))) || cd.moved.iter().any(|&m| m))
                    || is_view(prog, sid) || prog.is_async_fut(sid);
                // (a field's trait object in a struct with no lifetime parameters, `Box<dyn PrefilterI>` / `Arc<dyn Tr>`:
                // `'static`, as no other lifetime can be named there, which holds no reference (regex-automata's
                // Prefilter, returned beside a borrow of a local it was made from))
                // (the field's shape first: few hold a trait object)
                let static_dyn = |t: Ty| -> bool {
                    let shape = match t {
                        Ty::Box(Ty::Dyn(_)) => true,
                        Ty::Struct(x) => matches!(prog.structs[x as usize].args.first(), Some(Ty::Dyn(_))) && prog.is_prelude_rc(prog.base_of(x)),
                        _ => false,
                    };
                    shape && prog.adt_regions.get(&prog.base_of(sid)).is_none_or(|r| r.lts.is_empty())
                };
                // (a program's struct / enum with no lifetime parameter: a reference in it is `'static` or comes
                // through a type argument, as no other lifetime can be named there (tokio's `Core`, whose tasks'
                // headers hold a `&'static Vtable`, drained out of a local Vec and returned). Not the prelude's, whose
                // views are written without lifetimes)
                let user = || {
                    let b = prog.base_of(sid);
                    prog.struct_item.get(b as usize).is_some_and(|&i| i < prog.prelude_from)
                        && prog.adt_regions.get(&b).is_none_or(|r| r.lts.is_empty())
                };
                let closed = sd.args.is_empty() && prog.adt_regions.get(&prog.base_of(sid)).is_none_or(|r| r.lts.is_empty());
                let in_fields = dyn_static || closed;
                let r = clo
                    || sd.symbolic
                    || sd.placeholder.is_some() && projection_names_lifetime(&sd.name)
                    || if user() {
                        sd.args.iter().any(|&a| go(prog, a, seen, memo, dyn_static))
                    } else {
                        sd.fields.iter().any(|f| !static_dyn(f.1) && go(prog, f.1, seen, memo, in_fields))
                            || sd.variants.iter().any(|v| v.fields.iter().any(|f| go(prog, f.1, seen, memo, in_fields)))
                            || sd.args.iter().any(|&a| go(prog, a, seen, memo, dyn_static))
                    };
                seen.pop();
                if !dyn_static {
                    memo.push((sid, r));
                }
                r
            }
            _ => false,
        }
    }
    if elided_dyn {
        go::<true>(prog, t, &mut vec![], &mut vec![], false)
    } else {
        go::<false>(prog, t, &mut vec![], &mut vec![], false)
    }
}

fn at(origin: super::ItemOrigin, sp: Sp) -> String {
    let (line, col) = origin.diagnostic_pos(sp);
    format!("{line}:{col}")
}

/// Each block's reverse postorder position. For diagnostics, approximate rustc's MIR traversal:
/// of a loop's test, the way out comes before the body (the successor that leads back to the test is explored
/// first, so it comes after); of an `if`, the `else` before the `then` (the first successor is explored first).
/// Unreachable blocks: last
fn block_rpo<'s>(n: usize, diagnostics: bool, succ: &dyn Fn(usize) -> &'s [usize]) -> Vec<usize> {
    let reaches = |from: usize, to: usize| -> bool {
        let (mut seen, mut q) = (vec![false; n], vec![from]);
        while let Some(b) = q.pop() {
            if b == to {
                return true;
            }
            if b >= n || seen[b] {
                continue;
            }
            seen[b] = true;
            q.extend(succ(b).iter().copied());
        }
        false
    };
    let order = |b: usize| -> Vec<usize> {
        let mut s = succ(b).to_vec();
        if diagnostics && s.len() == 2 && reaches(s[1], b) && !reaches(s[0], b) {
            s.swap(0, 1);
        }
        s
    };
    let mut post = Vec::with_capacity(n);
    let (mut seen, mut stack) = (vec![false; n], vec![]);
    if n > 0 {
        seen[0] = true;
        stack.push((0usize, order(0), 0usize));
    }
    while let Some((b, s, k)) = stack.last_mut() {
        if let Some(&x) = s.get(*k) {
            *k += 1;
            if x < n && !seen[x] {
                seen[x] = true;
                let o = order(x);
                stack.push((x, o, 0));
            }
        } else {
            post.push(*b);
            stack.pop();
        }
    }
    let mut pos = vec![usize::MAX; n];
    for (i, &b) in post.iter().rev().enumerate() {
        pos[b] = i;
    }
    pos
}

/// The natural loops of the blocks (one per header: the header and what reaches an edge back to it without passing it),
/// each as the blocks it holds
fn natural_loops<'s>(n: usize, succ: &dyn Fn(usize) -> &'s [usize]) -> Vec<Vec<bool>> {
    let mut preds: Vec<Vec<usize>> = vec![vec![]; n];
    for b in 0..n {
        for &s in succ(b) {
            if s < n {
                preds[s].push(b);
            }
        }
    }
    // (the edges back to a block on the DFS stack)
    let mut back: Vec<(usize, usize)> = vec![];
    let (mut state, mut stack) = (vec![0u8; n], vec![(0usize, 0usize)]);
    if n == 0 {
        return vec![];
    }
    state[0] = 1;
    while let Some(&mut (b, ref mut k)) = stack.last_mut() {
        match succ(b).get(*k) {
            Some(&s) => {
                *k += 1;
                if s < n {
                    match state[s] {
                        0 => {
                            state[s] = 1;
                            stack.push((s, 0));
                        }
                        1 => back.push((b, s)),
                        _ => {}
                    }
                }
            }
            None => {
                state[b] = 2;
                stack.pop();
            }
        }
    }
    let mut out: Vec<(usize, Vec<bool>)> = vec![];
    for (t, h) in back {
        let i = match out.iter().position(|x| x.0 == h) {
            Some(i) => i,
            None => {
                let mut m = vec![false; n];
                m[h] = true;
                out.push((h, m));
                out.len() - 1
            }
        };
        let body = &mut out[i].1;
        let mut q = vec![t];
        while let Some(x) = q.pop() {
            if body[x] {
                continue;
            }
            body[x] = true;
            q.extend(preds[x].iter().copied());
        }
    }
    out.into_iter().map(|x| x.1).collect()
}

/// The closure of an `async` block's future, `__exr_async(|| ..)` as the parser writes it (parse::async_expr; not a
/// path the program writes)
pub(crate) fn async_block_closure(e: &Expr) -> Option<&Expr> {
    let Expr::Call(f, a) = strip_paren(e) else { return None };
    match (&**f, a.as_slice()) {
        (Expr::Path(None, p), [c @ Expr::Closure(..)]) if p.segs.len() == 1 && p.segs[0].name == "__exr_async" && p.segs[0].text.is_empty() => Some(c),
        _ => None,
    }
}

pub(crate) fn path_str(locals: &[Local], p: &BPlace) -> String {
    let mut s = locals[p.local as usize].name.clone();
    // (a closure's capture held by reference is shown as the variable: `this.x`, not `*this.x`)
    let skip = (locals[p.local as usize].via_ref && p.proj.first() == Some(&Proj::Deref(false))) as usize;
    for (i, pr) in p.proj.iter().enumerate().skip(skip) {
        match pr {
            Proj::Field(f) => {
                // (an array pattern's element: `a[2]`; a slice's, counted from its ends: `s[..]`, as rustc writes it)
                if !f.starts_with('[') {
                    s.push('.');
                } else if f.contains(';') || f.contains("..-") {
                    s.push_str("[..]");
                    continue;
                }
                // (an enum variant's field is written without the variant: `y.0` of `Some(..)`, as rustc does)
                let f = f.trim_start_matches(UNION_FIELD);
                s.push_str(f.rsplit("::").next().unwrap_or(f));
            }
            Proj::Deref(_) | Proj::Shr | Proj::Over => {
                // (auto-deref before a field is not written)
                if !matches!(p.proj.get(i + 1), Some(Proj::Field(_))) {
                    s.insert(0, '*');
                }
            }
            Proj::Index => s.push_str("[..]"),
        }
    }
    s
}

/// The elements a slice pattern's place is. An array's are where they are: `[2]` (2..3), `[1..19]` (the rest between).
/// A slice's are counted as rustc's MIR does, from the pattern's ends, with the least length the pattern needs: `[1;3]`
/// (the second from the start), `[-1;3]` (the last), `[1..-2]` (the rest, without the first and the last two)
#[derive(Clone, Copy)]
enum Elems {
    Abs(usize, usize),
    Start(usize, usize),
    End(usize, usize),
    Sub(usize, usize),
}

fn elems(p: &Proj) -> Option<Elems> {
    let Proj::Field(f) = p else { return None };
    let inner = f.strip_prefix('[')?.strip_suffix(']')?;
    if let Some((a, b)) = inner.split_once("..") {
        return match b.strip_prefix('-') {
            Some(b) => Some(Elems::Sub(a.parse().ok()?, b.parse().ok()?)),
            None => Some(Elems::Abs(a.parse().ok()?, b.parse().ok()?)),
        };
    }
    if let Some((i, m)) = inner.split_once(';') {
        let m = m.parse().ok()?;
        return match i.strip_prefix('-') {
            Some(e) => Some(Elems::End(e.parse().ok()?, m)),
            None => Some(Elems::Start(i.parse().ok()?, m)),
        };
    }
    inner.parse::<usize>().ok().map(|i| Elems::Abs(i, i + 1))
}

/// The two may be the same elements (rustc's place_projection_conflict). Of a slice: the b-th from the start and the
/// e-th from the end may be one when b + e reaches the least length both patterns need; the rest `[f..-t]` holds the
/// b-th from the start when b >= f, and the e-th from the end when e > t; two rests may overlap.
fn elems_overlap(x: Elems, y: Elems) -> bool {
    use Elems::*;
    match (x, y) {
        (Abs(a0, a1), Abs(b0, b1)) => a0 < b1 && b0 < a1,
        (Start(a, _), Start(b, _)) | (End(a, _), End(b, _)) => a == b,
        (Start(b, m1), End(e, m2)) | (End(e, m2), Start(b, m1)) => b + e >= m1.max(m2),
        (Start(b, _), Sub(f, _)) | (Sub(f, _), Start(b, _)) => b >= f,
        (End(e, _), Sub(_, t)) | (Sub(_, t), End(e, _)) => e > t,
        _ => true,
    }
}

/// a is a prefix of b (an index `[..]` is any element; a slice pattern's elements are where they overlap)
fn prefix(a: &[Proj], b: &[Proj]) -> bool {
    a.len() <= b.len() && a.iter().zip(b).all(|(x, y)| same_proj(x, y))
}

/// The two projections may be the same part (an index `[..]` is any element)
fn same_proj(x: &Proj, y: &Proj) -> bool {
    match (elems(x), elems(y)) {
        (Some(a), Some(b)) => elems_overlap(a, b),
        (Some(_), None) => *y == Proj::Index,
        (None, Some(_)) => *x == Proj::Index,
        (None, None) => x == y || (*x == Proj::Index && *y == Proj::Index),
    }
}

/// The two paths part at two fields of one union (`u.a` and `u.b.x`): the same memory, whatever follows. Neither is
/// a prefix of the other, so this is not prefix's (whose callers rely on the length)
fn union_overlap(a: &[Proj], b: &[Proj]) -> bool {
    for (x, y) in a.iter().zip(b) {
        if let (Proj::Field(f), Proj::Field(g)) = (x, y) {
            if f != g && f.starts_with(UNION_FIELD) && g.starts_with(UNION_FIELD) {
                return true;
            }
        }
        if !same_proj(x, y) {
            return false;
        }
    }
    false
}

/// The mark of a union's field in a place (Proj::Field)
pub(crate) const UNION_FIELD: char = '\u{1}';

/// The two places overlap (one contains the other)
fn overlap(a: &BPlace, b: &BPlace) -> bool {
    a.local == b.local && (prefix(&a.proj, &b.proj) || prefix(&b.proj, &a.proj) || union_overlap(&a.proj, &b.proj))
}

/// A path that may be moved out (or was never initialized)
#[derive(Clone, PartialEq, Eq, Debug)]
struct Moved {
    place: BPlace,
    uninit: bool,
    sp: Sp,
}

/// Most locals carry zero or one loan. Keep those entries inline when
/// copying a block's input state to its successors.
#[derive(Clone, PartialEq, Debug)]
enum Held {
    Empty,
    One(u32),
    Many(Vec<u32>),
}

impl Held {
    fn sorted(loans: Vec<u32>) -> Self {
        match loans.as_slice() {
            [] => Self::Empty,
            [x] => Self::One(*x),
            _ => Self::Many(loans),
        }
    }

    fn as_slice(&self) -> &[u32] {
        match self {
            Self::Empty => &[],
            Self::One(x) => std::slice::from_ref(x),
            Self::Many(xs) => xs,
        }
    }

    fn insert(&mut self, x: u32) -> bool {
        *self = match self {
            Self::Empty => Self::One(x),
            Self::One(y) if *y == x => return false,
            Self::One(y) => Self::Many(vec![x.min(*y), x.max(*y)]),
            Self::Many(xs) => return add_sorted(xs, x),
        };
        true
    }

    fn retain(&mut self, keep: impl Fn(&u32) -> bool) {
        match self {
            Self::One(x) if !keep(x) => *self = Self::Empty,
            Self::Many(xs) => {
                xs.retain(keep);
                if xs.len() < 2 {
                    *self = Self::sorted(std::mem::take(xs));
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, PartialEq, Default, Debug)]
struct State {
    moved: Vec<Moved>,
    /// Immutable locals that may have been assigned (sorted): assigning them again is an error
    inited: Vec<u32>,
    /// local → loans it may hold (sorted)
    holds: Vec<(u32, Held)>,
    /// Loans of locals that went out of scope (a value made in a block may still carry one out)
    dead: Vec<u32>,
    /// Loans stored behind a reference the function was given (`*x = &local`): they outlive the function
    escaped: Vec<u32>,
    /// Locals that went out of scope on some path here and are not bound again yet (sorted): a binding of one is a
    /// new variable of a loop's next iteration
    ended: Vec<u32>,
}

fn add_sorted(v: &mut Vec<u32>, x: u32) -> bool {
    match v.binary_search(&x) {
        Ok(_) => false,
        Err(i) => {
            v.insert(i, x);
            true
        }
    }
}

impl State {
    fn join(&mut self, o: &State, slots: &mut [usize]) -> bool {
        let mut ch = false;
        for x in &o.inited {
            if let Err(i) = self.inited.binary_search(x) {
                self.inited.insert(i, *x);
                ch = true;
            }
        }
        for &x in &o.dead {
            ch |= add_sorted(&mut self.dead, x);
        }
        for &x in &o.escaped {
            ch |= add_sorted(&mut self.escaped, x);
        }
        for &x in &o.ended {
            ch |= add_sorted(&mut self.ended, x);
        }
        for m in &o.moved {
            if !self.moved.iter().any(|x| x.place == m.place && x.uninit == m.uninit) {
                self.moved.push(m.clone());
                ch = true;
            }
        }
        // Use a scratch index for large joins. Slots from earlier joins
        // are harmless: check the local as well as the position. Keep the
        // insertion order of holds (including locals with no loans).
        let indexed = self.holds.len() >= 16 && o.holds.len() >= 16;
        if indexed {
            for (i, (l, _)) in self.holds.iter().enumerate() {
                slots[*l as usize] = i;
            }
        }
        for (l, ls) in &o.holds {
            let entry = if indexed {
                self.holds.get_mut(slots[*l as usize]).filter(|h| h.0 == *l)
            } else {
                self.holds.iter_mut().find(|h| h.0 == *l)
            };
            match entry {
                Some(h) => {
                    for &x in ls.as_slice() {
                        ch |= h.1.insert(x);
                    }
                }
                None => {
                    self.holds.push((*l, ls.clone()));
                    ch = true;
                }
            }
        }
        ch
    }
    /// The local was overwritten: the loans through it are of the old value (Polonius' loan_killed_at)
    fn kill_loans_of(&mut self, l: u32, loans: &[Loan]) {
        for h in &mut self.holds {
            h.1.retain(|&ln| loans[ln as usize].place.local != l);
        }
    }
    /// A part of the local the local owns (`list.0`, `*b` of a Box) was overwritten: the loans through the references
    /// that part held are of the old value (Polonius' loan_killed_at for an assignment to a projection: `*list = n`
    /// after `&mut list.value`), also those that escaped (they are of what the old reference points to)
    fn kill_loans_through(&mut self, p: &BPlace, loans: &[Loan]) {
        let gone = |ln: u32| {
            let lp = &loans[ln as usize].place;
            lp.local == p.local && prefix(&p.proj, &lp.proj) && lp.owned_len() >= p.proj.len() && lp.owned_len() < lp.proj.len()
        };
        for h in &mut self.holds {
            h.1.retain(|&ln| !gone(ln));
        }
        self.escaped.retain(|&ln| !gone(ln));
    }
    fn held(&self, l: u32) -> &[u32] {
        self.holds.iter().find(|h| h.0 == l).map(|h| h.1.as_slice()).unwrap_or(&[])
    }
    fn set_holds(&mut self, l: u32, mut ls: Vec<u32>) {
        ls.sort_unstable();
        ls.dedup();
        let ls = Held::sorted(ls);
        match self.holds.iter_mut().find(|h| h.0 == l) {
            Some(h) => h.1 = ls,
            None => self.holds.push((l, ls)),
        }
    }
}

impl Bk {
    /// Record a two-phase borrow's activation (Bk::activations, kept sorted: looked up at each access)
    pub(crate) fn add_activation(&mut self, l: u32) {
        if let Err(i) = self.activations.binary_search(&l) {
            self.activations.insert(i, l);
        }
    }

    /// Whether a place goes through a deref of a `&'static` field of what a parameter points to
    /// (Bk::static_fields): a borrow of it (`&(*(*m).a).0`) is constrained by 'static at that shared deref, not by
    /// the parameter's reference
    #[inline]
    pub(crate) fn static_rooted(&self, p: &BPlace) -> bool {
        !self.static_fields.is_empty()
            && matches!(p.proj.as_slice(), [Proj::Shr | Proj::Deref(false), Proj::Field(f), Proj::Shr, ..]
            if self.static_fields.iter().any(|(x, g)| *x == p.local && g == f))
    }

    /// Whether a place is a `&'static` field of what a parameter points to, or goes through one (`(*m).a`,
    /// `(*(*m).a).0`; Bk::static_fields): what is read from it, a copy of the `&'static` reference or of what that
    /// points to, holds nothing of the parameter's reference
    /// (none outside a fn with an `impl Fn*` or `use<..>` result, so the common case is one length check)
    #[inline]
    pub(crate) fn static_field_place(&self, p: &BPlace) -> bool {
        !self.static_fields.is_empty()
            && matches!(p.proj.as_slice(), [Proj::Shr | Proj::Deref(false), Proj::Field(f), ..]
            if self.static_fields.iter().any(|(x, g)| *x == p.local && g == f))
    }

    pub fn fresh_zst(&mut self) -> u32 {
        self.zst += 1;
        self.zst
    }

    pub fn ev(&mut self, b: Option<Block>, e: Ev) {
        if let Some(b) = b {
            self.evs.push((b, e));
        }
    }

    /// The sources a list of events adds to the open frame
    pub fn src(&mut self, s: Src) {
        if let Some(f) = self.frames.last_mut() {
            if !f.contains(&s) {
                f.push(s);
            }
        }
    }

    fn resolve(&self, srcs: &[Src], st: &State) -> Vec<u32> {
        let mut out = vec![];
        for s in srcs {
            match *s {
                Src::Loan(l) => out.push(l),
                Src::Local(x) => match self.shadows.iter().position(|s| s.0 == x) {
                    // (a hidden local of a field's lifetime: what it holds that the local still does (an
                    // overwritten reference's loans are gone); all the local holds where something else may have
                    // given it loans)
                    Some(k) => {
                        let owner = st.held(self.shadows[k].1);
                        if self.shadow_ok.borrow().get(k).copied().unwrap_or(false) {
                            out.extend(st.held(x).iter().copied().filter(|ln| owner.binary_search(ln).is_ok()));
                        } else {
                            out.extend_from_slice(owner);
                        }
                    }
                    None => out.extend_from_slice(st.held(x)),
                },
            }
        }
        out
    }

    /// Whether each hidden local of Bk::shadows stands for its fields: the local it shadows gets no loans after it is
    /// bound (no other definition of it, no flow into it, no store through a reference that may point to it, no loan
    /// held through its type's regions)
    fn shadow_validity(&self) {
        if self.shadows.is_empty() {
            return;
        }
        let stores = self.evs.iter().any(|(_, e)| matches!(e, Ev::Store(.., s) | Ev::HoldThrough(_, s) if !s.is_empty()));
        let ok = self.shadows.iter().map(|&(_, p)| {
            let defs = self.evs.iter().filter(|(_, e)| matches!(e, Ev::Def(l, s) if *l == p && !s.is_empty())).count();
            let flows = self.evs.iter().any(|(_, e)| matches!(e, Ev::Flow(l, s) if *l == p && !s.is_empty()));
            // A loan held through a region that already occurs in the
            // initializer is covered by its field's shadow. A new loan
            // entering through the region still invalidates the split.
            let extra = self.held_by.iter().any(|&(loan, ref holders)| holders.contains(&p)
                && !self.evs.iter().any(|(_, e)| matches!(e, Ev::Def(l, s) if *l == p && s.contains(&Src::Loan(loan)))));
            !stores && defs == 1 && !flows && !extra && !self.copy_masks.contains_key(&p)
        }).collect();
        *self.shadow_ok.borrow_mut() = ok;
    }

    /// Run the analyses. `nblocks` is the number of blocks of the function (block 0 is the entry)
    pub fn check(&self, nblocks: usize, has_written_parameters: bool) -> Vec<BkError> {
        if self.level == 0 || self.evs.is_empty() {
            return vec![];
        }
        self.shadow_validity();
        if bk_debug() {
            for (i, l) in self.locals.iter().enumerate() {
                eprintln!("local {i}: {} refs={} copy={} mut={:?}", l.name, l.refs, l.copy, l.mutable);
            }
            for (i, l) in self.loans.iter().enumerate() {
                eprintln!("loan {i}: {:?} mut={}", l.place, l.mutable);
            }
            for (b, e) in &self.evs {
                eprintln!("b{}: {e:?}", b.0);
            }
            eprintln!("edges: {:?}", self.edges.iter().map(|e| (e.0 .0, e.1 .0)).collect::<Vec<_>>());
        }
        // ---- location-insensitive pre-pass (as Polonius' LocationInsensitive / Hybrid): if no error is possible when
        // control flow is ignored, the dataflow is not needed. The mutability errors that do not depend on the flow
        // are found here
        let mut errs: Vec<BkError> = vec![];
        let (mut need_moves, mut need_loans, mut need_inited) = (false, false, false);
        // (unused_mut: the `mut` locals something needs mutable: a `&mut` of what they own, a write of a part, `+=`,
        // a second assignment of all of it, a closure holding them by value that mutates them)
        let mut used: Vec<u32> = if self.lint_mut { self.mut_used.clone() } else { vec![] };
        let mut whole: Vec<u32> = vec![];
        let mut bound: Vec<u32> = vec![];
        if self.lint_mut {
            for (_, e) in &self.evs {
                match e {
                    Ev::Acc(p, a, _) if self.locals[p.local as usize].mutable == Some(true) && p.is_part() => match a {
                        Acc::Borrow(l) if self.loans[*l as usize].mutable => used.push(p.local),
                        Acc::Modify => used.push(p.local),
                        Acc::Write if !p.proj.is_empty() => used.push(p.local),
                        Acc::Write => whole.push(p.local),
                        _ => {}
                    },
                    Ev::Bind(l, true) => bound.push(*l),
                    _ => {}
                }
            }
            used.sort_unstable();
            used.dedup();
            // (assigned whole after a `let` that gave it a value: a second assignment; declared without one: the
            // dataflow decides)
            let mut flow: Vec<u32> = vec![];
            for l in whole {
                if used.binary_search(&l).is_ok() {
                    continue;
                }
                if bound.contains(&l) || self.params.contains(&l) {
                    if let Err(i) = used.binary_search(&l) {
                        used.insert(i, l);
                    }
                } else if !flow.contains(&l) {
                    flow.push(l);
                }
            }
            flow.sort_unstable();
            need_inited |= !flow.is_empty();
            *self.mut_flow.borrow_mut() = (flow, vec![]);
        }
        let mut by_local: HashMap<u32, Vec<u32>> = HashMap::default();
        if self.level >= 2 {
            for (i, lo) in self.loans.iter().enumerate() {
                by_local.entry(lo.place.local).or_default().push(i as u32);
            }
        }
        // (the places of the matches whose guards are running: rustc's fake borrows, which a guard must not change)
        let mut guards: Vec<&[(BPlace, bool)]> = vec![];
        for (_, e) in &self.evs {
            match e {
                Ev::Guard(Some(g)) => guards.push(g),
                Ev::Guard(None) => {
                    guards.pop();
                }
                Ev::Acc(p, a, sp) if !guards.is_empty() && self.guard_conflict(&guards, p, *a).is_some() => {
                    let name = path_str(&self.locals, p);
                    let what = if matches!(a, Acc::Borrow(_)) { "mutably borrow" } else { "assign" };
                    errs.push(BkError { binding: None, sp: *sp, msg: format!("cannot {what} `{name}` in match guard (E0510)") });
                }
                Ev::Bind(_, false) => need_moves = true,
                Ev::Acc(p, a, sp) => {
                    if *a == Acc::Move {
                        need_moves = true;
                    }
                    let lo = &self.locals[p.local as usize];
                    if matches!(*a, Acc::Write | Acc::Modify) && p.proj.is_empty() {
                        need_inited |= lo.mutable == Some(false);
                    } else {
                        self.check_mut(&State::default(), p, *a, *sp, &mut errs);
                    }
                    if !need_loans {
                        if let Some(ls) = by_local.get(&p.local) {
                            let mine = if let Acc::Borrow(l) = a { Some(*l) } else { None };
                            let wants_mut = match a {
                                Acc::Read => false,
                                Acc::Borrow(l) => self.loans[*l as usize].mutable,
                                _ => true,
                            };
                            need_loans = ls.iter().any(|&l| {
                                Some(l) != mine && (wants_mut || self.loans[l as usize].mutable) && overlap(&self.loans[l as usize].place, p)
                            });
                        }
                    }
                }
                Ev::Dead(l, _) => {
                    if by_local.contains_key(l) {
                        need_loans = true;
                    }
                }
                Ev::Ret(..) | Ev::Escape(..) => need_loans |= self.level >= 2,
                Ev::MutShared(msg, sp) => errs.push(BkError { binding: None, sp: *sp, msg: msg.clone() }),
                Ev::MutUse(ln) => {
                    let lo = &self.loans[*ln as usize];
                    self.check_mut(&State::default(), &lo.place, Acc::Borrow(*ln), lo.sp, &mut errs);
                }
                _ => {}
            }
        }
        if !(need_moves || need_loans || need_inited) {
            self.unused_mut(&used, has_written_parameters, &mut errs);
            // (the borrows of a local not `mut` reported as one error at its declaration: rustc reports them after the rest)
        errs.sort_by_key(|e| (e.msg.contains("is not declared as mutable") && self.locals.iter().any(|l| l.decl.line != 0 && l.decl == e.sp), e.sp.line, e.sp.col));
            return errs;
        }
        let n = nblocks.max(1 + self.evs.iter().map(|e| e.0 .0 as usize).max().unwrap_or(0)).max(1 + self.edges.iter().map(|e| e.0 .0.max(e.1 .0) as usize).max().unwrap_or(0));
        // (each block's events, in order: counted first, so each block's list is allocated once)
        let mut counts = vec![0u32; n];
        for (b, _) in &self.evs {
            counts[b.0 as usize] += 1;
        }
        let mut evs: Vec<Vec<&Ev>> = counts.iter().map(|&c| Vec::with_capacity(c as usize)).collect();
        for (b, e) in &self.evs {
            evs[b.0 as usize].push(e);
        }
        // (each block's distinct successors, in the order of their edges, in one array: block b's are
        // flat[so[b]..so[b + 1]])
        let mut es: Vec<(u32, u32)> = self.edges.iter().map(|e| (e.0 .0, e.1 .0)).collect();
        es.sort_by_key(|e| e.0);
        let mut flat: Vec<usize> = Vec::with_capacity(es.len());
        let mut so: Vec<usize> = vec![0; n + 1];
        let mut ei = 0;
        for (b, o) in so.iter_mut().enumerate().take(n) {
            *o = flat.len();
            let start = flat.len();
            while ei < es.len() && es[ei].0 as usize == b {
                let t = es[ei].1 as usize;
                if !flat[start..].contains(&t) {
                    flat.push(t);
                }
                ei += 1;
            }
        }
        so[n] = flat.len();
        let succ = |b: usize| &flat[so[b]..so[b + 1]];
        let nl = self.locals.len();
        let loans_on = need_loans;
        // (an `impl Trait` that captures no lifetime: the locals that hold a parameter's reference, as bound from it)
        if self.ret_no_capture {
            let all: Vec<&Ev> = self.evs.iter().map(|x| &x.1).collect();
            let again: Vec<u32> = all.iter().filter_map(|e| match e {
                Ev::Flow(l, _) | Ev::Store(l, ..) => Some(*l),
                _ => None,
            }).collect();
            let mut d: Vec<u32> = vec![];
            loop {
                let n0 = d.len();
                for e in &all {
                    if let Ev::Def(l, srcs) = e {
                        let from = |s: &Src| matches!(s, Src::Local(p) if (self.params.contains(p) && !self.static_params.contains(p)) || d.contains(p));
                        if !d.contains(l) && !again.contains(l) && !self.params.contains(l) && srcs.iter().any(from) {
                            d.push(*l);
                        }
                    }
                }
                if d.len() == n0 || d.len() > 256 {
                    break;
                }
            }
            *self.param_derived.borrow_mut() = d;
        }
        // ---- drop check: a drop of a local that is certainly moved out runs nothing (NLL's drop-liveness counts only
        // the maybe-initialized). Forward: the locals moved out on every path, joined by intersection
        // (kept: the locals moved out on every path at each block's entry, and the locals both moved out and still
        // dropped somewhere (drop_moved), whose drop is a use only where they may be initialized; see the liveness)
        let mut moved_in: Vec<Option<Vec<u64>>> = vec![];
        let mut drop_moved: Vec<u64> = vec![];
        if evs.iter().flatten().any(|e| matches!(e, Ev::Acc(_, Acc::Drop, _))) {
            let words = nl.div_ceil(64).max(1);
            // A statement temporary can be absent on a branch that skips its initializer.
            // Its conditional drop keeps loans live only after it was actually created.
            let mut statement_drops = vec![0u64; words];
            for &local in &self.drop_temps {
                statement_drops[local as usize / 64] |= 1 << (local % 64);
            }
            let step = |m: &mut Vec<u64>, e: &Ev| match e {
                Ev::Acc(p, Acc::Move, _) if p.proj.is_empty() => m[p.local as usize / 64] |= 1 << (p.local % 64),
                Ev::Acc(p, Acc::Write, _) if p.proj.is_empty() => m[p.local as usize / 64] &= !(1 << (p.local % 64)),
                Ev::Bind(l, _) | Ev::Def(l, _) => m[*l as usize / 64] &= !(1 << (l % 64)),
                Ev::Dead(l, _) => m[*l as usize / 64] |= statement_drops[*l as usize / 64] & (1 << (l % 64)),
                _ => {}
            };
            let mut min: Vec<Option<Vec<u64>>> = vec![None; n];
            min[0] = Some(statement_drops.clone());
            let mut work = vec![0usize];
            let mut rounds = 0usize;
            let mut converged = true;
            while let Some(b) = work.pop() {
                rounds += 1;
                if rounds > n.saturating_mul(nl + 2).saturating_add(16) {
                    converged = false;
                    break;
                }
                let mut m = min[b].clone().unwrap();
                for e in &evs[b] {
                    step(&mut m, e);
                }
                for &s2 in succ(b) {
                    let changed = match &mut min[s2] {
                        Some(x) => {
                            let mut ch = false;
                            for (a, y) in x.iter_mut().zip(&m) {
                                let v = *a & y;
                                ch |= v != *a;
                                *a = v;
                            }
                            ch
                        }
                        slot @ None => {
                            *slot = Some(m.clone());
                            true
                        }
                    };
                    if changed && !work.contains(&s2) {
                        work.push(s2);
                    }
                }
            }
            for b in 0..n {
                let Some(mut m) = min[b].clone() else { continue };
                let mut keep: Vec<&Ev> = Vec::with_capacity(evs[b].len());
                for &e in &evs[b] {
                    if let Ev::Acc(p, Acc::Drop, _) = e {
                        if m[p.local as usize / 64] >> (p.local % 64) & 1 == 1 {
                            continue;
                        }
                    }
                    step(&mut m, e);
                    keep.push(e);
                }
                evs[b] = keep;
            }
            let mut moves = statement_drops;
            let mut drops = vec![0u64; words];
            for e in evs.iter().flatten() {
                match e {
                    Ev::Acc(p, Acc::Move, _) if p.proj.is_empty() => moves[p.local as usize / 64] |= 1 << (p.local % 64),
                    Ev::Acc(p, Acc::Drop, _) => drops[p.local as usize / 64] |= 1 << (p.local % 64),
                    _ => {}
                }
            }
            // (only the locals that may hold loans: the liveness of the others keeps no loan live. A store through a
            // reference gives loans to locals no event names (`*q = &y`): then any local may)
            if loans_on && converged && moves.iter().zip(&drops).any(|(m, d)| m & d != 0) {
                let mut holds = vec![0u64; words];
                for e in evs.iter().flatten() {
                    let l = match e {
                        Ev::Def(l, s) | Ev::Flow(l, s) | Ev::Keep(l, s) | Ev::HoldThrough(l, s) if !s.is_empty() => *l,
                        Ev::Store(..) => {
                            holds.fill(!0);
                            break;
                        }
                        _ => continue,
                    };
                    holds[l as usize / 64] |= 1 << (l % 64);
                }
                let dm: Vec<u64> = moves.iter().zip(&drops).zip(&holds).map(|((m, d), h)| m & d & h).collect();
                if dm.iter().any(|w| *w != 0) {
                    drop_moved = dm;
                    moved_in = min;
                }
            }
        }
        // ---- liveness of locals (backward): live_in[b] as a bit set
        // (with drop_moved locals, each row has their drop-liveness after the liveness: words0 words each)
        let words0 = nl.div_ceil(64).max(1);
        let words = if drop_moved.is_empty() { words0 } else { 2 * words0 };
        let doff = (words0 * 64) as u32;
        // (one array each: block b's words are row(b))
        let mut live_in = vec![0u64; words * n];
        let mut live_out = vec![0u64; words * n];
        let row = move |b: usize| b * words..(b + 1) * words;
        let set = |v: &mut [u64], i: u32| v[i as usize / 64] |= 1 << (i % 64);
        let clr = |v: &mut [u64], i: u32| v[i as usize / 64] &= !(1 << (i % 64));
        // (a read of a local that may hold loans keeps it live; only those matter for loans)
        // (the drop of a local in drop_moved keeps it drop-live instead (dlive, the second half of each row's words))
        let any_dm = !drop_moved.is_empty();
        let dm = |l: u32| any_dm && drop_moved[l as usize / 64] >> (l % 64) & 1 == 1;
        let transfer_back = |live: &mut Vec<u64>, e: &Ev| match e {
            Ev::Acc(p, a, _) => {
                if *a == Acc::Write && p.proj.is_empty() {
                    clr(live, p.local);
                    if dm(p.local) {
                        clr(live, p.local + doff);
                    }
                } else if *a == Acc::Drop && dm(p.local) {
                    set(live, p.local + doff);
                } else {
                    set(live, p.local);
                }
            }
            Ev::Def(l, _) | Ev::Bind(l, _) | Ev::Dead(l, _) => {
                clr(live, *l);
                if dm(*l) {
                    clr(live, *l + doff);
                }
            }
            _ => {}
        };
        if loans_on {
            let mut changed = true;
            let (mut out, mut live) = (vec![0u64; words], vec![0u64; words]);
            while changed {
                changed = false;
                for b in (0..n).rev() {
                    out.fill(0);
                    for &child in &self.scoped_children { set(&mut out, child); }
                    for &s in succ(b) {
                        for (o, x) in out.iter_mut().zip(&live_in[row(s)]) {
                            *o |= x;
                        }
                    }
                    live.copy_from_slice(&out);
                    for e in evs[b].iter().rev() {
                        transfer_back(&mut live, e);
                    }
                    if live[..] != live_in[row(b)] {
                        live_in[row(b)].copy_from_slice(&live);
                        changed = true;
                    }
                    live_out[row(b)].copy_from_slice(&out);
                }
            }
        }
        // ---- moves and loans (forward)
        let mut st_in: Vec<Option<State>> = vec![None; n];
        st_in[0] = Some(State::default());
        // For large CFGs visit acyclic predecessors before their join.
        // A LIFO stack can otherwise walk the entire tail of a function
        // for each arm of a match. Back edges still requeue as usual.
        let rank = if n >= 32 { block_rpo(n, false, &succ) } else { vec![] };
        let mut slots = if nl >= 16 { vec![0; nl] } else { vec![] };
        let mut work: Vec<usize> = vec![0];
        let mut on_work = vec![false; n];
        on_work[0] = true;
        // (the fixpoint is reached: a block is put on the worklist only when the state at its entry grew, and a state
        // grows at most `height` times. It is the union of: moved paths (from Move accesses and uninitialized
        // Binds, each moved or uninit), inited locals, a holds entry per local and its loans, dead and escaped loans.
        // So there are at most n * (height + 1) + 1 rounds; past that the analysis would be wrong, and a program is
        // not accepted on a wrong analysis)
        let (nl, nloans) = (self.locals.len(), self.loans.len());
        let nmoved = self.evs.iter().filter(|e| matches!(e.1, Ev::Acc(_, Acc::Move, _) | Ev::Bind(..))).count();
        let height = (2 * nmoved).saturating_add(nl).saturating_add(nl.saturating_mul(nloans + 1)).saturating_add(2 * nloans);
        let max_rounds = n.saturating_mul(height.saturating_add(1)).saturating_add(1);
        let mut rounds = 0usize;
        while let Some(b) = work.pop() {
            on_work[b] = false;
            rounds += 1;
            if rounds > max_rounds {
                debug_assert!(false, "borrow check: no fixpoint after {rounds} rounds");
                return vec![BkError { binding: None, sp: super::SP, msg: "internal: the borrow check did not reach a fixpoint".to_string() }];
            }
            let mut st = st_in[b].clone().unwrap();
            self.run_block(&evs[b], &mut st, None, &live_out[row(b)], loans_on, &mut vec![], None, &drop_moved);
            let ns = succ(b).len();
            for (i, &s) in succ(b).iter().enumerate() {
                let ch = match &mut st_in[s] {
                    Some(x) => x.join(&st, &mut slots),
                    slot @ None => {
                        // (the last successor takes the state: it is not used after)
                        *slot = Some(if i + 1 == ns { std::mem::take(&mut st) } else { st.clone() });
                        true
                    }
                };
                if ch && !on_work[s] {
                    on_work[s] = true;
                    if rank.is_empty() {
                        work.push(s);
                    } else {
                        let i = work.partition_point(|&b| rank[b] > rank[s]);
                        work.insert(i, s);
                    }
                }
            }
        }
        // ---- report (on the fixpoint)
        let mut live_at = vec![];
        *self.ret_temps.borrow_mut() = (vec![], vec![], vec![]);
        // (the block each error is found in, for the order rustc reports them in: the ones before, none)
        let mut err_block: Vec<usize> = vec![usize::MAX; errs.len()];
        for b in 0..n {
            let Some(mut st) = st_in[b].take() else { continue };
            let moved_at_entry = moved_in.get(b).and_then(|m| m.as_deref());
            self.run_block(&evs[b], &mut st, Some(&mut errs), &live_out[row(b)], loans_on, &mut live_at, moved_at_entry, &drop_moved);
            err_block.resize(errs.len(), b);
            // (the function ends here (return / panic): a loan stored behind a parameter must not be of a local)
            if succ(b).is_empty() {
                for &ln in &st.escaped {
                    let lo = &self.loans[ln as usize];
                    if lo.place.owned_len() == lo.place.proj.len() && !self.params.contains(&lo.place.local) {
                        let name = path_str(&self.locals, &lo.place);
                        errs.push(BkError { binding: Some(lo.place.local), sp: lo.sp, msg: format!("`{name}` does not live long enough (stored where it outlives the function)") });
                    }
                    // (through a `&mut` field of a parameter whose type has a `Drop` impl, which is dropped when the
                    // function returns: E0713)
                    if self.params.contains(&lo.place.local) && self.drop_field_borrow(lo, &st) {
                        errs.push(BkError { binding: None, sp: lo.sp, msg: "borrow may still be in use when destructor runs (E0713)".to_string() });
                    }
                }
            }
        }
        // (a temporary's loan that a returned value holds: E0515 where it is returned, not E0716 where it goes away)
        {
            let rt = self.ret_temps.borrow();
            for t in &rt.0 {
                let ret = rt.1.iter().find(|r| r.0 == t.loan).or_else(|| rt.2.iter().find(|r| t.holders.contains(&r.0)));
                if let (Some(&(_, sp)), Some(e)) = (ret, errs.get_mut(t.err)) {
                    let msg = match &t.name {
                        Some(n) => format!("cannot return value referencing local variable `{n}` (E0515)"),
                        None => "cannot return value referencing temporary value (E0515)".to_string(),
                    };
                    *e = BkError { binding: None, sp, msg };
                }
            }
        }
        err_block.resize(errs.len(), usize::MAX);
        // (rustc reports one use of a value a move moved, the first in its reverse postorder: of a use after a loop
        // and one in the loop's next iteration, the one after it (moves/nested-loop-moved-value-wrong-continue.rs))
        let moved_key = |m: &str| -> Option<(String, String)> {
            let i = m.find(" moved value: `").or_else(|| m.find(" partially moved value: `"))?;
            let rest = &m[i..];
            let path = rest.split('`').nth(1)?.to_string();
            let at = rest.split("(moved at ").nth(1)?.to_string();
            Some((path, at))
        };
        let keys: Vec<Option<(String, String)>> = errs.iter().map(|e| moved_key(&e.msg)).collect();
        let dup = keys.iter().enumerate().any(|(i, k)| k.is_some() && keys[..i].contains(k));
        if dup {
            // (the loops a block is in: a use in fewer of the loops the move is in comes first, as rustc's MIR has the
            // way out of a loop before its body, where zustc's loops over a range test at their end)
            let pos = block_rpo(n, true, &succ);
            let loops = natural_loops(n, &succ);
            let origin = self.origin;
            let move_block = |at: &str| (0..n).find(|&b| evs[b].iter().any(|e| matches!(e, Ev::Acc(_, Acc::Move, sp) if self::at(origin, *sp) == at)));
            let mblock: Vec<Option<usize>> = keys.iter().map(|k| k.as_ref().and_then(|k| move_block(k.1.trim_end_matches(')')))).collect();
            let rank = |i: usize| {
                let b = err_block.get(i).copied().filter(|&b| b < n);
                let depth = match (b, mblock[i]) {
                    (Some(b), Some(m)) => loops.iter().filter(|l| l[b] && l[m]).count(),
                    _ => 0,
                };
                (depth, b.and_then(|b| pos.get(b).copied()).unwrap_or(0), i)
            };
            let mut keep = vec![true; errs.len()];
            for i in 0..errs.len() {
                let Some(k) = &keys[i] else { continue };
                keep[i] = !(0..errs.len()).any(|j| j != i && keys[j].as_ref() == Some(k) && rank(j) < rank(i));
            }
            let mut it = keep.iter();
            errs.retain(|_| *it.next().unwrap_or(&true));
        }
        if self.lint_mut {
            used.extend(self.mut_flow.borrow().1.iter().copied());
            used.sort_unstable();
            self.unused_mut(&used, has_written_parameters, &mut errs);
        }
        // (the borrows of a local not `mut` reported as one error at its declaration: rustc reports them after the rest)
        errs.sort_by_key(|e| (e.msg.contains("is not declared as mutable") && self.locals.iter().any(|l| l.decl.line != 0 && l.decl == e.sp), e.sp.line, e.sp.col));
        errs
    }

    /// Report bindings that never need to be mutable, using the sorted set of bindings that do.
    fn unused_mut(&self, used: &[u32], has_written_parameters: bool, errs: &mut Vec<BkError>) {
        if !self.lint_mut {
            return;
        }
        if has_written_parameters && errs.is_empty() {
            for (index, &local) in self.params.iter().enumerate() {
                let binding = &self.locals[local as usize];
                if binding.mutable == Some(true) && binding.decl.line == 0 && !binding.via_ref
                    && !binding.name.starts_with('_') && !binding.name.starts_with('#')
                    && binding.name != TEMP && used.binary_search(&local).is_err()
                {
                    // The session resolves the parameter index to the written `mut` token.
                    let msg = format!("\u{6}m{index}\u{6}variable does not need to be mutable: `{}` (unused_mut)", binding.name);
                    errs.push(BkError { binding: None, sp: super::SP, msg });
                    break;
                }
            }
        }
        for (i, lo) in self.locals.iter().enumerate() {
            if lo.mutable == Some(true) && lo.decl.line != 0 && !lo.via_ref && !lo.name.starts_with("__") && !lo.name.starts_with('#') && lo.name != TEMP && !self.cap_vals.contains(&(i as u32)) && used.binary_search(&(i as u32)).is_err() {
                errs.push(BkError { binding: None, sp: lo.decl, msg: format!("variable does not need to be mutable: `{}` (unused_mut)", lo.name) });
            }
        }
    }

    /// When a closure itself is bound outside the block, point at its
    /// creation. A callback passed to a call instead borrows at the use
    /// inside its body, as does a closure erased by a wrapper.
    fn expired_loan(&self, ln: u32, name: &str, msg: String) -> BkError {
        let lo = &self.loans[ln as usize];
        if lo.capture && self.clo_at.iter().any(|&(ty, at, _)| at == lo.sp
            && self.locals.iter().any(|l| l.ty == ty && l.name != TEMP))
        {
            return BkError { binding: None, sp: lo.sp, msg: format!("closure may outlive the current block, but it borrows `{name}`, which is owned by the current block (E0373)") };
        }
        BkError { binding: Some(lo.place.local), sp: self.cap_path_at.get(&ln).copied().unwrap_or(lo.sp), msg }
    }

    /// Apply the events of one block (and report errors when errs is given). `live_out` is the liveness at the end of
    /// the block; the liveness at each event is recomputed backward from it
    /// moved_at_entry / drop_moved: the locals moved out on every path at the block's entry, and those both moved out
    /// and dropped (check), whose drop keeps them live only where they may be initialized, as NLL's drop-liveness:
    /// `drop(guard); drop(span);` in a branch, with `guard` dropped at the scope's end on the other path
    #[allow(clippy::too_many_arguments)]
    fn run_block(&self, evs: &[&Ev], st: &mut State, mut errs: Option<&mut Vec<BkError>>, live_out: &[u64], loans_on: bool, live_at: &mut Vec<u64>, moved_at_entry: Option<&[u64]>, drop_moved: &[u64]) {
        // (liveness after each event: only for reporting. Event i's words are live_at[i * w..][..w])
        let loans_on = loans_on && errs.is_some();
        let w = live_out.len();
        if loans_on {
            live_at.clear();
            live_at.resize(evs.len() * w, 0);
            let dm = |l: u32| drop_moved.get(l as usize / 64).is_some_and(|x| x >> (l % 64) & 1 == 1);
            // (with drop_moved locals: the second half of the words is their drop-liveness, and the locals moved out on
            // every path after each event (forward from the entry) leave it)
            let w0 = if drop_moved.is_empty() { w } else { w / 2 };
            let mut moved_after: Vec<u64> = vec![];
            if !drop_moved.is_empty() {
                let mut m: Vec<u64> = moved_at_entry.map_or_else(|| vec![0u64; w0], <[u64]>::to_vec);
                m.resize(w0, 0);
                moved_after.reserve(evs.len() * w0);
                for e in evs {
                    match e {
                        Ev::Acc(p, Acc::Move, _) if p.proj.is_empty() => m[p.local as usize / 64] |= 1 << (p.local % 64),
                        Ev::Acc(p, Acc::Write, _) if p.proj.is_empty() => m[p.local as usize / 64] &= !(1 << (p.local % 64)),
                        Ev::Bind(l, _) | Ev::Def(l, _) => m[*l as usize / 64] &= !(1 << (l % 64)),
                        Ev::Dead(l, _) if dm(*l) => m[*l as usize / 64] |= 1 << (l % 64),
                        _ => {}
                    }
                    moved_after.extend_from_slice(&m);
                }
            }
            let mut live = live_out.to_vec();
            // (the usual case, no drop_moved local: the liveness alone)
            if drop_moved.is_empty() {
                for (i, e) in evs.iter().enumerate().rev() {
                    live_at[i * w..(i + 1) * w].copy_from_slice(&live);
                    match e {
                        Ev::Acc(p, a, _) => {
                            let w = &mut live[p.local as usize / 64];
                            if *a == Acc::Write && p.proj.is_empty() {
                                *w &= !(1 << (p.local % 64));
                            } else {
                                *w |= 1 << (p.local % 64);
                            }
                        }
                        Ev::Def(l, _) | Ev::Bind(l, _) | Ev::Dead(l, _) => live[*l as usize / 64] &= !(1 << (l % 64)),
                        _ => {}
                    }
                }
            }
            for (i, e) in evs.iter().enumerate().rev() {
                if drop_moved.is_empty() {
                    break;
                }
                live_at[i * w..(i + 1) * w].copy_from_slice(&live);
                for k in 0..w0 {
                    live_at[i * w + k] |= live[w0 + k] & !moved_after[i * w0 + k];
                }
                let clear = |live: &mut Vec<u64>, l: u32| {
                    live[l as usize / 64] &= !(1 << (l % 64));
                    if dm(l) {
                        live[w0 + l as usize / 64] &= !(1 << (l % 64));
                    }
                };
                match e {
                    Ev::Acc(p, a, _) => {
                        if *a == Acc::Write && p.proj.is_empty() {
                            clear(&mut live, p.local);
                        } else if *a == Acc::Drop && dm(p.local) {
                            live[w0 + p.local as usize / 64] |= 1 << (p.local % 64);
                        } else {
                            live[p.local as usize / 64] |= 1 << (p.local % 64);
                        }
                    }
                    Ev::Def(l, _) | Ev::Bind(l, _) | Ev::Dead(l, _) => clear(&mut live, *l),
                    _ => {}
                }
            }
        }
        let is_live = |live: &[u64], l: u32| live.get(l as usize / 64).is_some_and(|w| w >> (l % 64) & 1 == 1);
        // (the loans live at a point: held by a local that is live after the point, or stored where they outlive
        // the function)
        let live_loans = |st: &State, live: &[u64]| -> Vec<u32> {
            let mut out = st.escaped.clone();
            for (l, ls) in &st.holds {
                if is_live(live, *l) {
                    out.extend_from_slice(ls.as_slice());
                }
            }
            out.sort_unstable();
            out.dedup();
            out
        };
        for (i, e) in evs.iter().enumerate() {
            match e {
                Ev::Bind(l, init) => {
                    st.moved.retain(|m| m.place.local != *l);
                    if let Ok(i) = st.inited.binary_search(l) {
                        st.inited.remove(i);
                    }
                    if !*init {
                        st.moved.push(Moved { place: BPlace { local: *l, proj: vec![] }, uninit: true, sp: super::SP });
                    } else if self.locals[*l as usize].mutable == Some(false) || self.mut_flow.borrow().0.binary_search(l).is_ok() {
                        st.inited.push(*l);
                        st.inited.sort_unstable();
                    }
                    // (what it holds through the regions of its type stays: NLL's liveness is of the variable. Not a
                    // loan of a local already gone where the local went out of scope before, a binding again on a
                    // loop's back edge: the new variable's region has points only where its new value is live
                    // (schemars' `for mut segment in ..` with `let replaced: String; .. segment = &replaced;` in the
                    // body, `segment` bound again))
                    let mut kept = self.region_held(st, *l);
                    if let Ok(k) = st.ended.binary_search(l) {
                        st.ended.remove(k);
                        kept.retain(|ln| st.dead.binary_search(ln).is_err());
                    }
                    st.holds.retain(|h| h.0 != *l);
                    if !kept.is_empty() {
                        st.set_holds(*l, kept);
                    }
                    st.kill_loans_of(*l, &self.loans);
                    // A binding on a loop back edge starts a new storage lifetime.
                    // Loans through its old reference do not overlap the new value.
                    if !st.escaped.is_empty() && !super::no_polonius() {
                        st.kill_loans_through(&BPlace { local: *l, proj: vec![] }, &self.loans);
                    }
                    st.dead.retain(|&ln| self.loans[ln as usize].place.local != *l);
                }
                Ev::Dead(l, sp) => {
                    // (only a local that may hold loans through its regions: of no other does a binding again keep any)
                    if self.held_by.iter().any(|h| h.1.contains(l)) {
                        add_sorted(&mut st.ended, *l);
                    }
                    for (ln, lo) in self.loans.iter().enumerate() {
                        // (a borrow through a `&mut` field of the `Drop` value going away: gone with it, for a local
                        // that takes it after (`let r = { let s = S(&mut x); &mut *s.0 };`, E0713 at the Keep))
                        if lo.place.local == *l && lo.place.owned_len() < lo.place.proj.len() && self.drop_field_borrow(lo, st) {
                            add_sorted(&mut st.dead, ln as u32);
                            continue;
                        }
                        if lo.place.local == *l && lo.place.owned_len() == lo.place.proj.len() {
                            add_sorted(&mut st.dead, ln as u32);
                            if let (true, Some(errs)) = (st.escaped.binary_search(&(ln as u32)).is_ok(), errs.as_deref_mut()) {
                                let name = path_str(&self.locals, &lo.place);
                                if name == TEMP {
                                    errs.push(BkError { binding: None, sp: lo.sp, msg: "temporary value dropped while borrowed (E0716)".to_string() });
                                    continue;
                                }
                                errs.push(BkError { binding: Some(lo.place.local), sp: lo.sp, msg: format!("`{name}` does not live long enough (stored where it outlives the function)") });
                            }
                        }
                    }
                    if loans_on {
                        if let Some(errs) = errs.as_deref_mut() {
                            // (a borrow through a `&mut` field of a `Drop` value the local owns, still in use when
                            // the local is dropped here (`members.push(child.raw)` in a loop): its drop may use the
                            // field, E0713)
                            if self.drop_owners.iter().any(|d| d.0 == *l) {
                                let ll = live_loans(st, &live_at[i * w..(i + 1) * w]);
                                if let Some(&ln) = ll.iter().find(|&&ln| self.loans[ln as usize].place.local == *l && self.drop_field_borrow(&self.loans[ln as usize], st)) {
                                    errs.push(BkError { binding: None, sp: self.loans[ln as usize].sp, msg: "borrow may still be in use when destructor runs (E0713)".to_string() });
                                }
                            }
                            // (a loan of the local, or of what it owns, still live when it goes away)
                            for ln in live_loans(st, &live_at[i * w..(i + 1) * w]) {
                                let lo = &self.loans[ln as usize];
                                if lo.place.local == *l && lo.place.owned_len() == lo.place.proj.len() {
                                    let name = path_str(&self.locals, &BPlace { local: *l, proj: vec![] });
                                    if name == TEMP {
                                        let live = &live_at[i * w..(i + 1) * w];
                                        let hs = st.holds.iter().filter(|h| h.0 != *l && is_live(live, h.0) && h.1.as_slice().binary_search(&ln).is_ok()).map(|h| h.0).collect();
                                        self.ret_temps.borrow_mut().0.push(RetTemp { loan: ln, err: errs.len(), holders: hs, name: None });
                                        errs.push(BkError { binding: None, sp: lo.sp, msg: "temporary value dropped while borrowed: it is freed while still in use (E0716)".to_string() });
                                        continue;
                                    }
                                    // (a value that holds the loan and is returned: E0515 where it is returned, as
                                    // rustc's (`{ let x = 1; r.push(&x); } r`, `for x in v { r.push(&x); } Some(r)`))
                                    // (not a closure's capture: rustc's E0373 at the closure)
                                    if !lo.capture {
                                        let live = &live_at[i * w..(i + 1) * w];
                                        let hs = st.holds.iter().filter(|h| h.0 != *l && is_live(live, h.0) && h.1.as_slice().binary_search(&ln).is_ok()).map(|h| h.0).collect();
                                        self.ret_temps.borrow_mut().0.push(RetTemp { loan: ln, err: errs.len(), holders: hs, name: Some(name.clone()) });
                                    }
                                    errs.push(self.expired_loan(ln, &name, if sp.line == 0 { format!("`{name}` does not live long enough (dropped while still borrowed)") } else { format!("`{name}` does not live long enough (borrowed value dropped at {} while still borrowed)", at(self.origin, *sp)) }));
                                }
                            }
                        }
                    }
                    st.moved.retain(|m| m.place.local != *l);
                    // (what it holds stays: a value read from it before it went away may flow into a local after
                    // (`let a = match y { (ref mut a, _) => a };`). A local not live holds no live loan)
                }
                Ev::Acc(p, Acc::Drop, _) => {
                    // (a value whose drop may see what it borrows, holding a loan of itself (`d.0.set(Some(&d))` with
                    // D: Drop): the loan is in use while d is dropped, E0597 at the borrow)
                    // (only a local dropped at its scope's end with such a drop: not `let _ = d;`, a fake read. A move
                    // of it on another path does not take the loan away: one that held a loan of itself cannot be
                    // moved, rustc's E0505)
                    if let (Some(errs), true, true) = (errs.as_deref_mut(), loans_on, p.proj.is_empty() && self.dropck_locals.contains(&p.local)) {
                        let own = st.held(p.local).iter().copied().find(|&ln| {
                            let lo = &self.loans[ln as usize];
                            lo.place.local == p.local && lo.place.owned_len() == lo.place.proj.len()
                        });
                        if let Some(ln) = own {
                            let name = path_str(&self.locals, &BPlace { local: p.local, proj: vec![] });
                            if name != TEMP {
                                let loan = &self.loans[ln as usize];
                                let msg = if !loan.place.proj.is_empty()
                                    && self.drop_owners.iter().any(|(l, path)| *l == p.local && path.is_empty())
                                {
                                    "borrow may still be in use when destructor runs (E0713)".to_string()
                                } else {
                                    format!("`{name}` does not live long enough (dropped while still borrowed)")
                                };
                                errs.push(BkError { binding: Some(p.local), sp: loan.sp, msg });
                            }
                        }
                    }
                }
                Ev::Acc(p, a, sp) => {
                    if let Some(errs) = errs.as_deref_mut() {
                        if matches!(*a, Acc::Write | Acc::Modify) && p.proj.is_empty() {
                            self.check_mut(st, p, *a, *sp, errs);
                            // (unused_mut: a `let mut x;` assigned when it may have a value already needs the `mut`)
                            if st.inited.binary_search(&p.local).is_ok() && self.mut_flow.borrow().0.binary_search(&p.local).is_ok() {
                                self.mut_flow.borrow_mut().1.push(p.local);
                            }
                        }
                        // (an activation's moved place is the reservation's, which the loans check reports)
                        if !(loans_on && matches!(a, Acc::Borrow(l) if self.activations.binary_search(l).is_ok())) {
                            self.check_moved(st, p, *a, *sp, errs);
                        }
                        if loans_on {
                            let mut ll = live_loans(st, &live_at[i * w..(i + 1) * w]);
                            // (a loan of the local that the regions of its own type hold (`f(&mut d)` with `fn f<'a>(x:
                            // &'a mut &'a str)`): in use wherever the local is, so at this use of it too, which may be its
                            // last (not at a write of all of it, which is no use))
                            if !self.held_by.is_empty() && !(*a == Acc::Write && p.proj.is_empty()) {
                                for ln in self.region_held(st, p.local) {
                                    if self.loans[ln as usize].place.local == p.local {
                                        if let Err(k) = ll.binary_search(&ln) {
                                            ll.insert(k, ln);
                                        }
                                    }
                                }
                            }
                            self.check_loans(&ll, p, *a, *sp, errs);
                        }
                    }
                    // (not out of a closure's capture held by reference: which captures are held by value is
                    // decided from the syntax, the body may move one the summary took for a borrow)
                    if let (Acc::Move, Some(errs), false) = (a, errs.as_deref_mut(), self.locals[p.local as usize].via_ref) {
                        if !p.is_part() || p.proj.contains(&Proj::Index) {
                            let what = if !p.is_part() { "which is behind a reference" } else { "an indexed place" };
                            // (of a temporary's part (a match on `(a, b)`), or of a local the lowering made (a `for` over an
                            // Option's `__exr_ox`): of the reference, as rustc says it)
                            let lname = &self.locals[p.local as usize].name;
                            let msg = if (lname == TEMP || lname.starts_with("__exr")) && p.owned_len() < p.proj.len() {
                                // (a `&mut`'s deref is `Deref(false)`, a `&`'s `Shr`, ref_deref)
                                let m = matches!(p.proj.get(p.owned_len()), Some(Proj::Deref(false)));
                                format!("cannot move out of a {} reference", if m { "mutable" } else { "shared" })
                            } else {
                                format!("cannot move out of `{}`, {what}", path_str(&self.locals, p))
                            };
                            errs.push(BkError { binding: None, sp: *sp, msg });
                        }
                    }
                    match a {
                        // (a new instance of the loan: the one of the previous iteration of a loop is gone)
                        Acc::Borrow(ln) => {
                            if let Ok(i) = st.dead.binary_search(ln) {
                                st.dead.remove(i);
                            }
                            if self.forever.binary_search(ln).is_ok() || (self.ret_only.binary_search(ln).is_ok() && self.ret_made.binary_search(ln).is_ok()) {
                                add_sorted(&mut st.escaped, *ln);
                            }
                            if let Ok(k) = self.held_by.binary_search_by_key(ln, |x| x.0) {
                                for &h in &self.held_by[k].1 {
                                    let mut ls = st.held(h).to_vec();
                                    ls.push(*ln);
                                    st.set_holds(h, ls);
                                }
                            }
                        }
                        Acc::Move => {
                            let own = p.owned_len();
                            if own == p.proj.len() && !p.proj.iter().any(|x| matches!(x, Proj::Index | Proj::Over)) {
                                st.moved.push(Moved { place: p.clone(), uninit: false, sp: *sp });
                            }
                        }
                        Acc::Write => {
                            // (reinitializes the path and everything under it; not through an index, which is some element,
                            // not a known one: `a[1] = x` after `let [_, _] = a;` leaves a[0] moved)
                            if p.owned_len() == p.proj.len() && !p.proj.contains(&Proj::Index) {
                                // (a union's field written: the whole union is, its other fields too)
                                st.moved.retain(|m| !(m.place.local == p.local && (prefix(&p.proj, &m.place.proj) || union_overlap(&p.proj, &m.place.proj))));
                            }
                            if !p.proj.is_empty() && p.owned_len() == p.proj.len() && !p.proj.contains(&Proj::Index) && !super::no_polonius() {
                                st.kill_loans_through(p, &self.loans);
                            }
                            if p.proj.is_empty() {
                                st.holds.retain(|h| h.0 != p.local);
                                st.kill_loans_of(p.local, &self.loans);
                                if !super::no_polonius() {
                                    st.kill_loans_through(p, &self.loans);
                                }
                                if self.locals[p.local as usize].mutable == Some(false) || self.mut_flow.borrow().0.binary_search(&p.local).is_ok() {
                                    if let Err(i) = st.inited.binary_search(&p.local) {
                                        st.inited.insert(i, p.local);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Ev::Keep(l, srcs) => {
                    // (two loans that the value itself is made of, which conflict (`let a = (&mut v, &v);`, `P { a: &mut v,
                    // b: &v }`, `[v.first_mut(), v.last_mut()]`): the first is live where the second is made, as the
                    // value being made holds it. Not two made in exclusive arms (`if k { &mut v } else { &v }`,
                    // Bk::loans_coexist). The arguments of a call are checked by their temporaries)
                    if let (true, Some(errs)) = (loans_on, errs.as_deref_mut()) {
                        let mut made: Vec<u32> = srcs.iter().filter_map(|s| if let Src::Loan(ln) = s { Some(*ln) } else { None }).collect();
                        if made.len() > 1 {
                            made.sort_unstable();
                            made.dedup();
                            'pairs: for (k, &a) in made.iter().enumerate() {
                                for &b in &made[k + 1..] {
                                    let lo = &self.loans[b as usize];
                                    let n0 = errs.len();
                                    self.check_loans(&[a], &lo.place, Acc::Borrow(b), lo.sp, errs);
                                    if errs.len() > n0 {
                                        if !self.loans_coexist(a, b) {
                                            errs.truncate(n0);
                                            continue;
                                        }
                                        break 'pairs;
                                    }
                                }
                            }
                        }
                    }
                    // (a loan of a local already gone, kept by a local still used: `let y = { let z = 0; &z };`)
                    if let Some(errs) = errs.as_deref_mut() {
                        if loans_on && is_live(&live_at[i * w..(i + 1) * w], *l) {
                            let ls = self.resolve(srcs, st);
                            if let Some(&ln) = ls.iter().find(|ln| st.dead.binary_search(ln).is_ok()) {
                                let lo = &self.loans[ln as usize];
                                let name = path_str(&self.locals, &BPlace { local: lo.place.local, proj: vec![] });
                                if lo.place.owned_len() < lo.place.proj.len() {
                                    errs.push(BkError { binding: None, sp: lo.sp, msg: "borrow may still be in use when destructor runs (E0713)".to_string() });
                                } else if name == TEMP {
                                    self.ret_temps.borrow_mut().0.push(RetTemp { loan: ln, err: errs.len(), holders: vec![*l], name: None });
                                    errs.push(BkError { binding: None, sp: lo.sp, msg: "temporary value dropped while borrowed: it is freed while still in use (E0716)".to_string() });
                                } else {
                                    // (E0515 where the local that keeps it is returned: `let y = { let z = 0; &z }; y`)
                                    if !lo.capture {
                                        self.ret_temps.borrow_mut().0.push(RetTemp { loan: ln, err: errs.len(), holders: vec![*l], name: Some(name.clone()) });
                                    }
                                    errs.push(self.expired_loan(ln, &name, format!("`{name}` does not live long enough (dropped while still borrowed)")));
                                }
                            }
                        }
                    }
                }
                Ev::Def(l, srcs) | Ev::Flow(l, srcs) => {
                    let mut ls = self.resolve(srcs, st);
                    if let Some(&sid) = self.closure_outputs.get(l) {
                        let mut held = vec![];
                        ls.retain(|loan| {
                            if self.confined.get(loan) != Some(&sid) { return true; }
                            if let Some(&local) = self.confined_as.get(loan) {
                                held.extend_from_slice(st.held(local));
                            }
                            false
                        });
                        ls.extend(held);
                    }
                    // (a value copied out of what a reference points to: not the loan of the place it was read from,
                    // what that place holds)
                    // (through references too: what the place a reborrow `*r` of the scrutinee holds stands for is
                    // what r holds, the loan of the place r borrows, which holds U values itself (`match r { Linked
                    // { next } => *next }` of `r = &mut self.state`))
                    if let Some((BorrowedContents::Pin, mask)) = self.copy_masks.get(l).map(|&i| &self.masks[i]) {
                        let mut contents = Vec::new();
                        let access = self.pin_access_loans.get(l).map_or(&[][..], Vec::as_slice);
                        ls.retain(|&loan| {
                            if !mask[loan as usize] && !access.contains(&loan) {
                                return true;
                            }
                            // A returned loan may point to another value of the future's type.
                            // Keep the loans held by the pointee without unwrapping them again.
                            let held = st.held(self.loans[loan as usize].place.local);
                            if access.len() > 1 && access.contains(&loan) {
                                // A second projection can carry the first access loan.
                                for &inner in held {
                                    if access.contains(&inner) {
                                        contents.extend_from_slice(st.held(self.loans[inner as usize].place.local));
                                    } else {
                                        contents.push(inner);
                                    }
                                }
                            } else {
                                contents.extend_from_slice(held);
                            }
                            false
                        });
                        ls.extend(contents);
                    } else if let Some((_, mask)) = self.copy_masks.get(l).map(|&i| &self.masks[i]) {
                        let mut out = Vec::with_capacity(ls.len());
                        let mut todo: Vec<u32> = ls;
                        let mut seen: Vec<u32> = vec![];
                        while let Some(ln) = todo.pop() {
                            if mask.get(ln as usize).copied().unwrap_or(false) {
                                if seen.contains(&ln) || seen.len() > 64 {
                                    continue;
                                }
                                seen.push(ln);
                                todo.extend_from_slice(st.held(self.loans[ln as usize].place.local));
                            } else {
                                out.push(ln);
                            }
                        }
                        out.sort_unstable();
                        out.dedup();
                        ls = out;
                    }
                    if let Ev::Flow(..) = e {
                        ls.extend_from_slice(st.held(*l));
                    } else {
                        let kept = self.region_held(st, *l);
                        // (a loan of a local already gone that it holds through the regions of its type, and it is
                        // used: `let d = { let p = ..; f.m(&p) };`. Not what the value computed flows from: an
                        // over-approximation)
                        if let (Some(errs), true) = (errs.as_deref_mut(), loans_on && is_live(&live_at[i * w..(i + 1) * w], *l)) {
                            if let Some(&ln) = kept.iter().find(|ln| st.dead.binary_search(ln).is_ok() && self.loans[**ln as usize].place.owned_len() == self.loans[**ln as usize].place.proj.len()) {
                                let lo = &self.loans[ln as usize];
                                let name = path_str(&self.locals, &BPlace { local: lo.place.local, proj: vec![] });
                                // (E0515 where the local is returned: `let y = { let z = 0; &z }; y`)
                                if name != TEMP && !lo.capture {
                                    self.ret_temps.borrow_mut().0.push(RetTemp { loan: ln, err: errs.len(), holders: vec![*l], name: Some(name.clone()) });
                                }
                                errs.push(self.expired_loan(ln, &name, if name == TEMP { "temporary value dropped while borrowed (E0716)".to_string() } else { format!("`{name}` does not live long enough (dropped while still borrowed)") }));
                            }
                        }
                        ls.extend(kept);
                    }
                    st.set_holds(*l, ls);
                }
                Ev::Escape(srcs) => {
                    for ln in self.resolve(srcs, st) {
                        add_sorted(&mut st.escaped, ln);
                    }
                }
                Ev::RetHold(l) => {
                    let held: Vec<u32> = st.held(*l).to_vec();
                    let ls: Vec<u32> = held.iter().copied().filter(|ln| self.ret_only.binary_search(ln).is_ok()).collect();
                    for ln in ls {
                        // (and the loans made after it that the same local holds (`let t = (&mut *x, &mut *x); t.0`):
                        // it was live when they were made. Not a two-phase borrow's reservation, which its arguments
                        // may read (`let r = v.get_mut(v.len() - 1); r`))
                        if let (true, Some(errs)) = (loans_on, errs.as_deref_mut()) {
                            if !self.reserved.contains(&ln) {
                                for &later in held.iter().filter(|&&o| o > ln) {
                                    let lo = &self.loans[later as usize];
                                    let n0 = errs.len();
                                    self.check_loans(&[ln], &lo.place, Acc::Borrow(later), lo.sp, errs);
                                    if errs.len() > n0 {
                                        if !self.loans_coexist(ln, later) {
                                            errs.truncate(n0);
                                            continue;
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        // (two reborrows returned for a universal region are both live at the return: the later one
                        // conflicts with the earlier, also when one expression made both (`let t = (&mut *x, &mut *x);
                        // t`), whose conflicts inside it the loans of locals do not see)
                        if let (true, Some(errs)) = (loans_on, errs.as_deref_mut()) {
                            for &other in st.escaped.iter().filter(|&&o| o != ln && self.ret_only.binary_search(&o).is_ok()) {
                                let (l1, l2) = if other < ln { (other, ln) } else { (ln, other) };
                                let lo = &self.loans[l2 as usize];
                                let n0 = errs.len();
                                self.check_loans(&[l1], &lo.place, Acc::Borrow(l2), lo.sp, errs);
                                if errs.len() > n0 {
                                    if !self.loans_coexist(l1, l2) {
                                        errs.truncate(n0);
                                        continue;
                                    }
                                    break;
                                }
                            }
                        }
                        add_sorted(&mut st.escaped, ln);
                    }
                }
                // (checked in the pre-pass, in the order the events are made)
                Ev::GuardMove(id, sp) => {
                    if loans_on && let Some(errs) = errs.as_deref_mut() {
                        let live = live_loans(st, &live_at[i * w..(i + 1) * w]);
                        self.check_loans(&live, &BPlace { local: *id, proj: vec![] }, Acc::Move, *sp, errs);
                    }
                }
                Ev::Guard(_) | Ev::ConstValue(..) | Ev::ConstExit | Ev::MutShared(..) | Ev::MutUse(_) => {}
                Ev::HoldThrough(l, srcs) => {
                    let ls = self.resolve(srcs, st);
                    let targets: Vec<u32> = st.held(*l).iter().map(|&ln| &self.loans[ln as usize].place).filter(|p| p.owned_len() == p.proj.len()).map(|p| p.local).collect();
                    for t in targets {
                        if t != *l && self.locals[t as usize].refs {
                            let mut h = st.held(t).to_vec();
                            h.extend(ls.iter().copied());
                            st.set_holds(t, h);
                        }
                    }
                }
                Ev::Store(l, derefs, deep, srcs) => {
                    let ls = self.resolve(srcs, st);
                    // (the locals the `&mut`s point to, deref by deref; one behind a parameter: it outlives the
                    // function)
                    let mut at = vec![*l];
                    let mut escapes = false;
                    for _ in 0..*derefs {
                        // (each local the `&mut`s point to, and whether through a parameter's pointee)
                        let mut next: Vec<(u32, bool)> = vec![];
                        let push = |next: &mut Vec<(u32, bool)>, local: u32, behind: bool| match next.iter_mut().find(|n| n.0 == local) {
                            Some(n) => n.1 |= behind,
                            None => next.push((local, behind)),
                        };
                        for &x in &at {
                            for &ln in st.held(x) {
                                let lo = &self.loans[ln as usize];
                                if !lo.mutable {
                                    continue;
                                }
                                let through_ref = lo.place.owned_len() < lo.place.proj.len();
                                let behind = through_ref && self.params.contains(&lo.place.local);
                                if through_ref && !behind {
                                    // (a reborrow through a local's `&mut` (`q = &mut *p`): it points to what p points to)
                                    for &h in st.held(lo.place.local) {
                                        let hl = &self.loans[h as usize];
                                        if hl.mutable {
                                            push(&mut next, hl.place.local, hl.place.owned_len() < hl.place.proj.len() && self.params.contains(&hl.place.local));
                                        }
                                    }
                                } else {
                                    push(&mut next, lo.place.local, behind);
                                }
                            }
                        }
                        // (a `&mut p` holds what p holds too (`p = &mut z`): z is reached through p, one deref
                        // deeper, not by this one. `*q = &mut y` with q = &mut p changes p, not z, nor what z points
                        // to when z is a parameter's. Unless what is stored holds references itself: `*q = &mut &y`
                        // makes p's type's inner region, z's too, y's)
                        if !*deep {
                            let through: Vec<u32> = next.iter().map(|n| n.0).filter(|&c| next.iter().any(|&(o, _)| o != c && st.held(o).iter().any(|&h| self.loans[h as usize].place.local == c))).collect();
                            next.retain(|n| !through.contains(&n.0));
                        }
                        escapes |= next.iter().any(|n| n.1);
                        at = next.iter().filter(|n| !n.1).map(|n| n.0).collect();
                    }
                    if escapes {
                        for &ln in &ls {
                            add_sorted(&mut st.escaped, ln);
                        }
                    }
                    for t in at {
                        if t != *l && self.locals[t as usize].refs {
                            let mut h = st.held(t).to_vec();
                            h.extend_from_slice(&ls);
                            st.set_holds(t, h);
                        }
                    }
                }
                Ev::Ret(srcs, sp, direct_ref) => {
                    if loans_on {
                        if let Some(errs) = errs.as_deref_mut() {
                            let ls = self.resolve(srcs, st);
                            let mut rt = self.ret_temps.borrow_mut();
                            rt.1.extend(ls.iter().map(|&ln| (ln, *sp)));
                            rt.2.extend(srcs.iter().filter_map(|s| if let Src::Local(x) = s { Some((*x, *sp)) } else { None }));
                            drop(rt);
                            // (a borrow through a `&mut` field of a local whose type implements `Drop`: the local's
                            // drop, when the function returns, may use the field, so the borrow is still in use then
                            // (`&mut *s.0` with s: Scribble). Not through a `&` field: a shared one is copied out)
                            // (also what is reborrowed through a reference a local holds: `&r.0` with `r = &*v.0`
                            // returns a borrow of what r points to, the loans r holds)
                            let mut through = ls.clone();
                            let mut k = 0;
                            while k < through.len() && through.len() < 64 {
                                let lp = &self.loans[through[k] as usize].place;
                                if lp.owned_len() < lp.proj.len() {
                                    for &h in st.held(lp.local) {
                                        if !through.contains(&h) {
                                            through.push(h);
                                        }
                                    }
                                }
                                k += 1;
                            }
                            // (an `impl Trait` that captures no lifetime: a borrow through a parameter's reference, or the
                            // reference itself, is in its hidden type, which may not hold it)
                            if self.ret_no_capture {
                                let derived = self.param_derived.borrow();
                                let non_static = |l: u32| (self.params.contains(&l) && !self.static_params.contains(&l)) || derived.contains(&l);
                                let through_param = ls.iter().any(|&ln| {
                                    let lp = &self.loans[ln as usize].place;
                                    non_static(lp.local) && lp.owned_len() < lp.proj.len() && !(self.static_rooted(lp) && !self.loans[ln as usize].capture)
                                });
                                let param_ref = srcs.iter().any(|s| matches!(s, Src::Local(l) if non_static(*l) && self.locals.get(*l as usize).is_some_and(|x| x.refs)));
                                if through_param || param_ref {
                                    let msg = if self.ret_outlives {
                                        "lifetime may not live long enough (the returned closure holds a parameter's reference that does not outlive the `impl Trait`'s bound)"
                                    } else {
                                        "hidden type for `impl Trait` captures lifetime that does not appear in bounds (E0700)"
                                    };
                                    errs.push(BkError { binding: None, sp: *sp, msg: msg.to_string() });
                                }
                            }
                            if let Some(&ln) = through.iter().find(|&&ln| self.drop_field_borrow(&self.loans[ln as usize], st)) {
                                errs.push(BkError { binding: None, sp: self.loans[ln as usize].sp, msg: "borrow may still be in use when destructor runs (E0713)".to_string() });
                            }
                            // (a closure whose kind nothing decides that returns a mutable borrow of what it captures
                            // by reference (a closure that mutates it, `|| { || x.push(()) }`): the borrow is through
                            // the `&mut self` of a call, which it cannot outlive)
                            if self.fnmut_ret && ls.iter().any(|&ln| {
                                let lo = &self.loans[ln as usize];
                                lo.mutable && self.locals.get(lo.place.local as usize).is_some_and(|l| l.via_ref)
                            }) {
                                errs.push(BkError { binding: None, sp: *sp, msg: "captured variable cannot escape `FnMut` closure body (what is returned holds a mutable borrow of a capture)".to_string() });
                            }
                            // A closure parameter pattern such as |ref line| borrows
                            // the owned argument. A view like line.as_str() reborrows
                            // that argument through the binding. An argument containing
                            // references can instead return a borrow of the input data.
                            let owned_parameters = through[ls.len()..].iter().filter(|&&ln| {
                                let place = &self.loans[ln as usize].place;
                                let local = &self.locals[place.local as usize];
                                !local.refs && synthetic_param(&local.name)
                            });
                            for &ln in ls.iter().chain(owned_parameters) {
                                let lo = &self.loans[ln as usize];
                                if lo.place.owned_len() == lo.place.proj.len() {
                                    if lo.capture && self.ret_data && lo.place.proj.is_empty() && matches!(self.locals[lo.place.local as usize].ty, Ty::Ref(false, _)) {
                                        continue;
                                    }
                                    let what = if self.locals[lo.place.local as usize].name == "self" { "a value owned by the function" } else { "a local variable" };
                                    // (`&*w` with `w: Rc<u8>`: the deref borrows w)
                                    let owned = lo.place.proj.iter().position(|x| *x == Proj::Over).unwrap_or(lo.place.proj.len());
                                    let place = BPlace { local: lo.place.local, proj: lo.place.proj[..owned].to_vec() };
                                    let name = path_str(&self.locals, &place);
                                    // (a closure in a local returned as an `impl Trait`: rustc's E0597 at the use in its
                                    // body, for each capture it borrows (the first on the earliest line is reported))
                                    if name != TEMP && lo.capture && self.ret_impl && !srcs.contains(&Src::Loan(ln)) {
                                        for &cl in &ls {
                                            let co = &self.loans[cl as usize];
                                            if co.capture && co.place.owned_len() == co.place.proj.len() {
                                                let at = self.cap_path_at.get(&cl).copied().unwrap_or(co.at);
                                                errs.push(BkError { binding: None, sp: at, msg: format!("`{}` does not live long enough (E0597)", path_str(&self.locals, &co.place)) });
                                            }
                                        }
                                        break;
                                    }
                                    // (a closure that borrows it: at the closure, E0373)
                                    errs.push(if name == TEMP {
                                        BkError { binding: None, sp: *sp, msg: "cannot return reference to temporary value (E0515)".to_string() }
                                    } else if lo.capture {
                                        BkError { binding: None, sp: lo.sp, msg: format!("closure may outlive the current function, but it borrows `{name}`, which is owned by the current function (E0373)") }
                                    } else {
                                        if synthetic_param(&name) {
                                            BkError { binding: None, sp: *sp, msg: "cannot return value referencing function parameter (E0515)".to_string() }
                                        } else if self.params.contains(&place.local) && place.proj.is_empty() && name != "self" {
                                            let message = if *direct_ref { "cannot return reference to" } else { "cannot return value referencing" };
                                            BkError { binding: None, sp: *sp, msg: format!("{message} function parameter `{name}` (E0515)") }
                                        } else {
                                            BkError { binding: None, sp: *sp, msg: format!("cannot return a reference to {what}: `{name}` is dropped when the function returns (E0515)") }
                                        }
                                    });
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The loans local l holds through the regions of its type (held_by): kept when it is bound or assigned again
    fn region_held(&self, st: &State, l: u32) -> Vec<u32> {
        if self.held_by.is_empty() {
            return vec![];
        }
        st.held(l).iter().copied().filter(|ln| self.held_by.binary_search_by_key(ln, |x| x.0).is_ok_and(|k| self.held_by[k].1.contains(&l))).collect()
    }

    /// Mutation of a local not declared `mut`
    fn check_mut(&self, st: &State, p: &BPlace, a: Acc, sp: Sp, errs: &mut Vec<BkError>) {
        let lo = &self.locals[p.local as usize];
        let writes = match a {
            Acc::Borrow(l) => self.loans[l as usize].mutable,
            Acc::Write | Acc::Modify => true,
            _ => false,
        };
        // (through a `&`: `&mut *r` / `r.x = 1` with r: &T. Not in a closure's body through a capture held by
        // reference: the function that makes the closure reports it, at the capture)
        if writes
            && let Some(i) = p.proj.iter().rposition(|x| matches!(x, Proj::Shr | Proj::Over))
            && (p.proj[i] == Proj::Over || !lo.via_ref)
        {
            let behind = path_str(&self.locals, &BPlace { local: p.local, proj: p.proj[..=i].to_vec() });
            // (through an overloaded `Deref`: "data in an `Rc`", as rustc says)
            let over = self.overloaded.borrow().get(&(p.local, i)).filter(|_| p.proj[i] == Proj::Over).cloned();
            let msg = match (a, over) {
                (Acc::Borrow(_), Some(d)) => format!("cannot borrow data in {d} as mutable (E0596)"),
                (_, Some(d)) => format!("cannot assign to data in {d} (E0594)"),
                (a, None) => match a {
                    Acc::Borrow(_) => format!("cannot borrow `{}` as mutable, as `{behind}` is behind a `&` reference", path_str(&self.locals, p)),
                    _ => format!("cannot assign to `{}`, which is behind a `&` reference", path_str(&self.locals, p)),
                },
            };
            // (a closure's capture through the `&`: at the closure, as rustc reports it, not at the use in its body)
            let sp = match a {
                Acc::Borrow(l) if self.loans[l as usize].capture => self.loans[l as usize].sp,
                Acc::Borrow(l) => self.loans[l as usize].at,
                _ => sp,
            };
            errs.push(BkError { binding: None, sp, msg });
            return;
        }
        if lo.mutable != Some(false) || p.owned_len() < p.proj.len() {
            return;
        }
        let name = &lo.name;
        let msg = match a {
            Acc::Borrow(l) if self.loans[l as usize].mutable => {
                let msg = format!("cannot borrow `{}` as mutable, as `{name}` is not declared as mutable", path_str(&self.locals, p));
                // (two or more such borrows of it: rustc reports them as one error, at the declaration)
                // (not with a closure's capture among them: rustc reports those as the closure's own errors)
                let of = |x: &&Loan| x.mutable && x.place.local == p.local && x.place.owned_len() == x.place.proj.len();
                let n = if self.loans.iter().filter(of).any(|x| x.capture) { 0 } else { self.loans.iter().filter(of).count() };
                let sp = if n >= 2 && lo.decl.line != 0 { lo.decl } else { self.loans[l as usize].at };
                errs.push(BkError { binding: None, sp, msg });
                return;
            }
            Acc::Write | Acc::Modify if !p.proj.is_empty() => {
                format!("cannot assign to `{}`, as `{name}` is not declared as mutable", path_str(&self.locals, p))
            }
            Acc::Write if st.inited.binary_search(&p.local).is_ok() => format!("cannot assign twice to immutable variable `{name}`"),
            Acc::Modify => format!("cannot assign twice to immutable variable `{name}`"),
            _ => return,
        };
        errs.push(BkError { binding: None, sp, msg });
    }

    fn check_moved(&self, st: &State, p: &BPlace, a: Acc, sp: Sp, errs: &mut Vec<BkError>) {
        for m in &st.moved {
            if m.place.local != p.local {
                continue;
            }
            let hit = match a {
                // (assigning a whole path reinitializes it: only a moved prefix above it is an error)
                Acc::Write => m.place.proj.len() < p.proj.len() && prefix(&m.place.proj, &p.proj),
                _ => overlap(&m.place, p),
            };
            if !hit {
                continue;
            }
            let name = path_str(&self.locals, &m.place);
            let msg = if m.uninit {
                format!("used binding `{name}` isn't initialized")
            } else {
                let verb = match a {
                    Acc::Read | Acc::Drop => "use",
                    Acc::Move => "use",
                    Acc::Write | Acc::Modify => "assign to part",
                    Acc::Borrow(_) => "borrow",
                };
                let what = if m.place.proj.len() > p.proj.len() { "partially moved" } else { "moved" };
                format!("{verb} of {what} value: `{}` (moved at {})", path_str(&self.locals, p), at(self.origin, m.sp))
            };
            errs.push(BkError { binding: None, sp, msg });
            return;
        }
    }

    /// lo borrows through a `&mut` field of a value whose type implements `Drop` that its local owns (drop_owners),
    /// not moved out: the value's drop may use the field, so the borrow must end before the drop
    fn drop_field_borrow(&self, lo: &Loan, st: &State) -> bool {
        let (pr, ol) = (&lo.place.proj, lo.place.owned_len());
        // (not past a `&` deref after it: `&**s.data` with `data: &mut &'static u32` borrows what the shared
        // reference points to, which the drop does not reach)
        if ol >= pr.len() || pr[ol] != Proj::Deref(false) || pr.iter().skip(ol + 1).any(|x| *x == Proj::Shr) {
            return false;
        }
        self.drop_owners.iter().filter(|d| d.0 == lo.place.local).any(|(_, op)| {
            let k = op.len();
            // (not when the owner, or what holds it, was moved out: then it is not dropped here)
            pr.len() > k && prefix(op, &pr[..k]) && matches!(pr[k], Proj::Field(_)) && !st.moved.iter().any(|m| m.place.local == lo.place.local && prefix(&m.place.proj, op))
        })
    }

    /// The place of a running guard's match that a write or a `&mut` of p changes (E0510): p is the place or one it
    /// is part of, or, for a place a pattern tests, what it points to (`*x = None` in a guard of
    /// `match x { &mut None => .. }`). Not a part of it (`s.b = 2` of `match s`): rustc's fake borrows are shallow
    fn guard_conflict<'g>(&self, guards: &[&'g [(BPlace, bool)]], p: &BPlace, a: Acc) -> Option<&'g BPlace> {
        let changes = match a {
            Acc::Write | Acc::Modify => true,
            Acc::Borrow(l) => self.loans[l as usize].mutable,
            _ => false,
        };
        if !changes {
            return None;
        }
        guards.iter().flat_map(|gs| gs.iter()).find(|(g, deep)| {
            // (a write to another field of a union the pattern tests is to the tested memory, union_overlap)
            g.local == p.local
                && (prefix(&p.proj, &g.proj) || union_overlap(&p.proj, &g.proj) || *deep && prefix(&g.proj, &p.proj) && p.proj[g.proj.len()..].iter().all(|x| matches!(x, Proj::Deref(_))))
        }).map(|g| &g.0)
    }

    /// Whether one of the loans a and b can be made while the other lives: the block that makes one reaches the block
    /// that makes the other (or it is the same block). Loans made in exclusive arms, which a value after the `match`
    /// may hold either of (tendril's `match r { Bad => Err(self.take_buffer()), Valid => Ok(..(self.take_buffer())) }`
    /// returned), never are; in a loop the back edge reaches. A loan that no event of the body makes counts as one that can
    fn loans_coexist(&self, a: u32, b: u32) -> bool {
        let site = |ln: u32| self.evs.iter().find_map(|(blk, e)| matches!(e, Ev::Acc(_, Acc::Borrow(l), _) if *l == ln).then_some(blk.0));
        let (Some(x), Some(y)) = (site(a), site(b)) else { return true };
        let reaches = |from: u32, to: u32| {
            let mut seen = vec![from];
            let mut stack = vec![from];
            while let Some(c) = stack.pop() {
                for e in self.edges.iter().filter(|e| e.0 .0 == c) {
                    let t = e.1 .0;
                    if t == to {
                        return true;
                    }
                    if !seen.contains(&t) {
                        seen.push(t);
                        stack.push(t);
                    }
                }
            }
            false
        };
        x == y || reaches(x, y) || reaches(y, x)
    }

    fn check_loans(&self, live: &[u32], p: &BPlace, a: Acc, sp: Sp, errs: &mut Vec<BkError>) {
        let mine = if let Acc::Borrow(l) = a { Some(l) } else { None };
        let wants_mut = match a {
            Acc::Read | Acc::Drop => false,
            Acc::Borrow(l) => self.loans[l as usize].mutable,
            Acc::Move | Acc::Write | Acc::Modify => true,
        };
        for &ln in live {
            if Some(ln) == mine {
                continue;
            }
            let lo = &self.loans[ln as usize];
            if lo.place.local != p.local || lo.quiet && lo.sp == sp {
                continue;
            }
            if !lo.mutable && !wants_mut {
                continue;
            }
            // (a loan through a shared reference's deref past the place accessed, `self.nfa.patterns()` with `nfa: &'a
            // Nfa` beside `self.add(p)` (regex-automata's determinize): nothing done to the reference's place
            // invalidates it, rustc's ignore_borrow. Its region still bounds what it flows into)
            if !lo.mutable && prefix(&p.proj, &lo.place.proj) && lo.place.proj[p.proj.len()..].contains(&Proj::Shr) {
                continue;
            }
            let conflict = match a {
                // (overwriting a reference does not touch what it points to)
                Acc::Write => {
                    prefix(&p.proj, &lo.place.proj) && !lo.place.proj[p.proj.len()..].first().is_some_and(|x| matches!(x, Proj::Deref(false) | Proj::Shr))
                        || prefix(&lo.place.proj, &p.proj)
                        || union_overlap(&p.proj, &lo.place.proj)
                }
                // (moving a value out does not touch what a shared reference in it points to: `let raw = &s.m.raw;
                // mem::forget(s);` with `m: &'a M`, rustc's ignore_borrow. The loan's region still bounds raw)
                Acc::Move => overlap(&lo.place, p) && !(prefix(&p.proj, &lo.place.proj) && lo.place.proj[p.proj.len()..].contains(&Proj::Shr)),
                _ => overlap(&lo.place, p),
            };
            if !conflict {
                continue;
            }
            let name = path_str(&self.locals, p);
            let at = at(self.origin, lo.sp);
            // (a two-phase borrow's reservation conflicts as a shared loan, and is reported as the `&mut` it is)
            let lo_mut = lo.mutable || self.reserved.contains(&ln);
            let lk = if lo_mut { "mutable" } else { "immutable" };
            let msg = match a {
                // (the reference read for an implicit reborrow of the previous round of a loop: `f(x)` again)
                Acc::Read if lo.sp == sp && self.implicit.contains(&ln) => {
                    format!("cannot borrow `*{name}` as mutable more than once at a time (first borrow at {at}, in the previous iteration of the loop)")
                }
                Acc::Read | Acc::Drop => format!("cannot use `{name}` because it was mutably borrowed (at {at})"),
                Acc::Move => format!("cannot move out of `{name}` because it is borrowed (at {at})"),
                Acc::Write | Acc::Modify => format!("cannot assign to `{name}` because it is borrowed (at {at})"),
                Acc::Borrow(l) if self.loans[l as usize].mutable && lo_mut => {
                    format!("cannot borrow `{name}` as mutable more than once at a time (first borrow at {at})")
                }
                Acc::Borrow(l) => {
                    let k = if self.loans[l as usize].mutable { "mutable" } else { "immutable" };
                    format!("cannot borrow `{name}` as {k} because it is also borrowed as {lk} (at {at})")
                }
            };
            // The place read to form a second borrow may have already
            // conflicted at this position. Report the borrow itself once.
            if let Acc::Borrow(id) = a
                && let Some(previous) = errs.last_mut()
                && previous.sp == sp && previous.binding == Some(p.local) && previous.msg.starts_with("cannot use `")
            {
                // An explicit second &mut has its own span. For implicit
                // receiver adjustments keep the original use diagnostic.
                if self.loans[id as usize].mutable && self.loan_of.values().any(|&loan| loan == id) {
                    previous.msg = msg;
                }
                return;
            }
            errs.push(BkError { binding: Some(p.local), sp, msg });
            return;
        }
    }
}

#[cfg(test)]
#[path = "borrowck_props.rs"]
mod props;

// ---------------------------------------------------------------------------
// Recording, from acg
// ---------------------------------------------------------------------------

use super::{err_pos, expr_start, ident_of, strip_paren, Cx};
use crate::parse::{Expr, Pat};

/// The position of an expression for a message (`&x` has none of its own: use x's)
pub fn pos(e: &Expr) -> Sp {
    let mut e = e;
    loop {
        match e {
            Expr::Ref(_, x) | Expr::Paren(x) => e = x,
            _ => return err_pos(e),
        }
    }
}

/// How a closure uses a captured place
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum CapMode {
    /// Not known from the use (acg's capture analysis decides)
    Use,
    Ref,
    RefMut,
    /// Moved out (bound by value, not Copy)
    Val,
    /// Moved out by a pattern's binding by value of a `&mut` (`let S { p } = s;` with p: `&mut T`): not reborrowed,
    /// as a `&mut` passed by value is
    ValMove,
}

/// The expression whose value e is: through parentheses and the tails of blocks (`unsafe { *p }`)
pub fn value_tail(e: &Expr) -> &Expr {
    match e {
        Expr::Paren(x) => value_tail(x),
        Expr::Block(None, _, b) => match b.stmts.last() {
            Some(crate::parse::Stmt::Expr(t, false)) => value_tail(t),
            _ => e,
        },
        e => e,
    }
}

/// The parameters of a closure whose value its result is made of, as the body is written (`|a| Some(a)`, `|a| &a.x`,
/// `|a| if c { a } else { b }`, `|s| s.as_str()`): the result of a call holds what those arguments borrow, as rustc
/// infers the closure's one signature. `names`: the parameters bound by name, with their indices. Not what a call or
/// a copy out of the parameter gives (`|k| map.get(k)` borrows the map)
pub(crate) fn closure_ret_params(e: &Expr, names: &[(String, usize)], out: &mut Vec<usize>, depth: u32) {
    if depth > 16 || names.is_empty() {
        return;
    }
    // (the parameter a place is rooted at: `a`, `a.x`, `a[0]`, `*a`)
    fn root<'e>(e: &'e Expr) -> Option<&'e str> {
        match e {
            Expr::Paren(x) | Expr::Field(x, ..) | Expr::Index(x, ..) => root(x),
            Expr::Unary(op, x, _) if op == "*" => root(x),
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => Some(p.segs[0].name.as_str()),
            _ => None,
        }
    }
    fn block(b: &crate::parse::Block, names: &[(String, usize)], out: &mut Vec<usize>, depth: u32) {
        // (a parameter a `let` of the block shadows is not the tail's)
        let Some(crate::parse::Stmt::Expr(t, false)) = b.stmts.last() else { return };
        let lets = |n: &str| b.stmts.iter().any(|s| matches!(s, crate::parse::Stmt::Let(q, ..) if pat_any(q, &|q| matches!(q, Pat::Ident(_, _, m, _) if m == n))));
        let names: Vec<(String, usize)> = names.iter().filter(|x| !lets(&x.0)).cloned().collect();
        closure_ret_params(t, &names, out, depth + 1);
    }
    let add = |n: &str, out: &mut Vec<usize>| {
        if let Some(&(_, i)) = names.iter().find(|x| x.0 == n) {
            if !out.contains(&i) {
                out.push(i);
            }
        }
    };
    match e {
        Expr::Paren(x) | Expr::Cast(x, _) => closure_ret_params(x, names, out, depth + 1),
        Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => add(&p.segs[0].name, out),
        Expr::Ref(_, x) => {
            if let Some(n) = root(x) {
                add(n, out);
            }
        }
        // (a constructor's arguments: `Some(a)`, `Wrap(a, 1)`)
        Expr::Call(f, args) if matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_uppercase()))) => {
            for a in args {
                closure_ret_params(a, names, out, depth + 1);
            }
        }
        Expr::Tuple(xs) | Expr::Array(xs) => {
            for x in xs {
                closure_ret_params(x, names, out, depth + 1);
            }
        }
        Expr::Struct(_, fs, _) => {
            for (_, x) in fs {
                closure_ret_params(x, names, out, depth + 1);
            }
        }
        // (a view the receiver's referent gives: `s.as_str()`, `v.first()`)
        Expr::MethodCall(recv, m, _, args, _) if args.is_empty() && ["as_str", "as_slice", "as_ref", "as_mut", "as_deref", "as_deref_mut", "as_bytes", "as_mut_slice", "trim", "trim_start", "trim_end", "first", "last", "first_mut", "last_mut", "iter", "iter_mut", "chars", "bytes", "lines", "unwrap"].contains(&m.as_str()) => {
            closure_ret_params(recv, names, out, depth + 1)
        }
        Expr::Block(None, false, b) => block(b, names, out, depth),
        Expr::If(_, t, els) => {
            block(t, names, out, depth);
            if let Some(x) = els {
                closure_ret_params(x, names, out, depth + 1);
            }
        }
        Expr::Match(_, arms) => {
            for a in arms {
                // (an arm's pattern may shadow a parameter)
                let names: Vec<(String, usize)> = names.iter().filter(|x| !pat_any(&a.pat, &|q| matches!(q, Pat::Ident(_, _, m, _) if *m == x.0))).cloned().collect();
                closure_ret_params(&a.body, &names, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// Whether a closure body's value (what it returns) may be made of one of `names` (its captures): any of them named
/// where the value is formed, as written, or a macro call there (its arguments are opaque here). Not in an `if`'s condition that binds nothing (`if *tail < len { f(a) }
/// else { None }`: the result holds nothing `len`'s capture borrows); in a `let`, a `match`'s scrutinee or any other
/// part, it may
pub(crate) fn closure_value_uses(e: &Expr, names: &[String], depth: u32) -> bool {
    if depth > 16 {
        return true;
    }
    let block = |b: &crate::parse::Block| {
        b.stmts.iter().any(|st| match st {
            crate::parse::Stmt::Expr(x, _) => closure_value_uses(x, names, depth + 1),
            _ => true,
        })
    };
    match e {
        Expr::Paren(x) => closure_value_uses(x, names, depth + 1),
        Expr::Block(None, false, b) => block(b),
        Expr::If(c, t, els) => {
            has_macro(c) || mentions_let(c) && names.iter().any(|n| mentions(c, n))
                || block(t)
                || els.as_deref().is_some_and(|x| closure_value_uses(x, names, depth + 1))
        }
        // (a macro's arguments are not walked by `mentions`: one may name a capture, `|| vec![s.as_str()]`. Not
        // `format!`'s, whose String holds none of them: `|name| format!("{prefix}_{name}").into()` (bindgen's
        // sanitized_name))
        _ => has_value_macro(e) || names.iter().any(|n| mentions_in_value(e, n)),
    }
}

/// p is `format!`'s path, whose String holds nothing its arguments borrow
fn is_format_macro(p: &crate::parse::Path) -> bool {
    // After macro expansion, Cx::macro_ dispatches builtins by the
    // final path segment. Re-exports of format! also return owned text.
    p.segs.last().is_some_and(|m| m.name == "format")
}

/// e has a macro call whose value may hold what its arguments borrow: any but `format!`
fn has_value_macro(e: &Expr) -> bool {
    if let Expr::Macro(p, ..) = e {
        return !is_format_macro(p);
    }
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |c| found |= !found && has_value_macro(c));
    found
}

/// mentions, but not in the arguments of a `format!`
fn mentions_in_value(e: &Expr, n: &str) -> bool {
    match e {
        Expr::Macro(p, ..) if is_format_macro(p) => false,
        Expr::Path(None, p) if super::ident_of(p) == Some(n) => true,
        _ => {
            let mut found = false;
            crate::ast_closure::each_child_pub(e, &mut |c| found |= !found && mentions_in_value(c, n));
            found
        }
    }
}

/// e has a macro call, whose arguments `mentions` does not look into
pub(crate) fn has_macro(e: &Expr) -> bool {
    if matches!(e, Expr::Macro(..)) {
        return true;
    }
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |c| found |= !found && has_macro(c));
    found
}

/// e has a `let` (`if let` / a let chain), a `?` or a `return`: the condition binds, or gives a value out of the
/// closure (`if cap.get()? > 0`: the error may be made of the capture)
fn mentions_let(e: &Expr) -> bool {
    if matches!(e, Expr::Let(..) | Expr::Try(_) | Expr::Return(..)) {
        return true;
    }
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |c| found |= !found && mentions_let(c));
    found
}

/// A pattern that binds the whole value by value (`x`, `x @ ..`): it moves the scrutinee
pub(crate) fn pat_takes_whole(q: &Pat) -> bool {
    match q {
        Pat::Ident(false, _, n, _) => n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && n != "_",
        // (`x @ Some(_) | x @ None`: each alternative takes it)
        Pat::Or(ps, _) => !ps.is_empty() && ps.iter().all(pat_takes_whole),
        _ => false,
    }
}

/// p binds by reference somewhere (`ref x`, `ref mut x`)
pub(crate) fn pat_binds_ref(p: &Pat) -> bool {
    pat_any(p, &|q| matches!(q, Pat::Ident(true, ..)))
}

/// A constructor pattern applied to a reference dereferences it and
/// binds its fields by reference unless the binding switches to a move.
pub(crate) fn pat_reborrows_fields(p: &Pat) -> bool {
    match p {
        Pat::Tuple(..) | Pat::TupleStruct(..) | Pat::Struct(..) | Pat::Slice(..) =>
            pat_any_outside_ref(p, &|q| matches!(q, Pat::Ident(false, false, ..) | Pat::Ident(true, ..))),
        Pat::Or(alts, _) => alts.iter().any(pat_reborrows_fields),
        Pat::Ident(_, _, _, Some(sub)) => pat_reborrows_fields(sub),
        _ => false,
    }
}

/// p binds by `ref` somewhere not under a `&` pattern: a loan of the scrutinee itself, not of what a reference in it
/// points to (`(&Some(ref c), _)` borrows `*s.0`)
fn pat_binds_ref_outside_ref(p: &Pat) -> bool {
    pat_any_outside_ref(p, &|q| matches!(q, Pat::Ident(true, ..)))
}

/// p binds by `ref mut` somewhere not under a `&` / `&mut` pattern (`let &mut (ref mut k, _) = f();` borrows `(*t).0`
/// of the temporary t, a reference: not t)
fn pat_binds_ref_mut_outside_ref(p: &Pat) -> bool {
    pat_any_outside_ref(p, &|q| matches!(q, Pat::Ident(true, true, ..)))
}

fn pat_any_outside_ref(p: &Pat, f: &dyn Fn(&Pat) -> bool) -> bool {
    if f(p) {
        return true;
    }
    match p {
        Pat::Ident(_, _, _, Some(s)) => pat_any_outside_ref(s, f),
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps, _) | Pat::Slice(ps) => ps.iter().any(|q| pat_any_outside_ref(q, f)),
        Pat::Struct(_, fs, _) => fs.iter().any(|(_, q)| pat_any_outside_ref(q, f)),
        _ => false,
    }
}

pub(crate) fn pat_binds_ref_mut(p: &Pat) -> bool {
    pat_any(p, &|q| matches!(q, Pat::Ident(true, true, ..)))
}

/// p binds the name n somewhere
pub(crate) fn pat_binds(p: &Pat, n: &str) -> bool {
    pat_any(p, &|q| matches!(q, Pat::Ident(_, _, m, _) if m == n))
}

fn pat_any(p: &Pat, f: &dyn Fn(&Pat) -> bool) -> bool {
    if f(p) {
        return true;
    }
    match p {
        Pat::Ident(_, _, _, Some(s)) => pat_any(s, f),
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps, _) | Pat::Slice(ps) => ps.iter().any(|q| pat_any(q, f)),
        Pat::Struct(_, fs, _) => fs.iter().any(|(_, q)| pat_any(q, f)),
        Pat::Ref(_, q) => pat_any(q, f),
        _ => false,
    }
}

/// The pattern looks at the value (a discriminant, a literal, a length), so matching reads the scrutinee
fn pat_reads(p: &Pat) -> bool {
    match p {
        Pat::Wild | Pat::Rest => false,
        Pat::Ident(_, _, _, sub) => sub.as_deref().is_some_and(pat_reads),
        // (an array pattern tests nothing of the array itself (`let [_, x] = a;` after a[0] moved); a slice's length
        // is not followed)
        Pat::Tuple(ps) | Pat::Slice(ps) => ps.iter().any(pat_reads),
        Pat::Ref(_, q) => pat_reads(q),
        _ => true,
    }
}

/// pat_reads for a scrutinee of type t: a pattern of a struct that is not an enum tests nothing of the struct itself
/// (`match y { Y(_, ref mut b) => b }` after `y.0` is borrowed mutably), only what its parts' patterns test
fn pat_reads_ty(cx: &Cx<'_>, p: &Pat, t: Option<Ty>) -> bool {
    // An exhaustive single-variant enum needs no discriminant read either.
    let plain = |sid: u32| {
        let sd = &cx.prog.structs[sid as usize];
        !sd.is_enum || sd.variants.len() == 1 && !cx.foreign_non_exhaustive(sid).contains(&None)
    };
    match (p, t) {
        (Pat::TupleStruct(_, ps), Some(Ty::Struct(sid))) if plain(sid) => ps.iter().any(pat_reads),
        (Pat::Struct(_, fps, _), Some(Ty::Struct(sid))) if plain(sid) => fps.iter().any(|(_, q)| pat_reads(q)),
        _ => pat_reads(p),
    }
}

impl Cx<'_> {
    /// The hint of the expression being lowered (Bk::exp_hint), taken: Some, with the annotation that goes with it,
    /// where it is set
    pub(crate) fn bk_take_hint(&mut self) -> Option<Option<Ty>> {
        if std::mem::take(&mut self.bk.exp_hint) {
            Some(self.bk.hint_ann_next.take())
        } else {
            None
        }
    }

    /// A taken hint (bk_take_hint) for the next expression lowered: a branch's value is the `let`'s initializer too
    pub(crate) fn bk_give_hint(&mut self, h: &Option<Option<Ty>>) {
        self.bk_give_hint_to(h, true)
    }

    /// bk_give_hint; with `paths`, a `&mut` place given is moved too where the `let` has no annotation (or a bare
    /// `_`): what it is coerced to is not known yet, `let r = if c { v } else { w };` moves v
    pub(crate) fn bk_give_hint_to(&mut self, h: &Option<Option<Ty>>, paths: bool) {
        if let Some(a) = h {
            self.bk.hint_next = true;
            self.bk.hint_ann_next = *a;
            if paths && a.is_none_or(|t| t == Ty::Param(crate::program::HOLE)) {
                self.bk.move_mut_next = true;
                self.bk.move_mut_hint = true;
            }
        }
    }

    pub(crate) fn bk_on(&self) -> bool {
        self.bk.on && self.inline_depth == 0
    }

    pub(crate) fn bk_ev(&mut self, e: Ev) {
        let b = self.b.live_block();
        // (in a match guard, the arm's bindings are seen by shared reference: moving one out, assigning to it or
        // borrowing it mutably is rustc's E0507 / E0594 / E0596 (`A(v) if { drop(v); false }`). Assigning and
        // borrowing mutably through a `&mut` too (`Some(ref mut y) if let Some(ref mut z) = *y`); not through a `&`,
        // which the borrow check reports)
        // (each enclosing guard's: an outer arm's bindings stay so in a guard nested in its guard)
        // (a closure's captures (guard_cap): only a mutable borrow, `|| { y += 1; }`; guard_closure_move and
        // guard_mut_use see the rest, by what the body does with them (`let &mut n = foo;` moves nothing))
        if let (false, Ev::Acc(p, a, sp), None) = (self.bk.guard_binds.is_empty(), &e, &self.bk.guard_err) {
            if self.bk.guard_binds.iter().any(|&(lo, hi)| (lo..hi).contains(&p.local)) && !p.proj.iter().any(|x| matches!(x, Proj::Shr | Proj::Over)) {
                let path = path_str(&self.bk.locals, p);
                let cap = self.bk.guard_cap;
                let msg = match a {
                    Acc::Move if !cap && p.owned_len() == p.proj.len() => Some(format!("cannot move out of `{path}` in pattern guard (E0507)")),
                    Acc::Write | Acc::Modify if !cap => Some(format!("cannot assign to `{path}`, as it is immutable for the pattern guard (E0594)")),
                    Acc::Borrow(ln) if self.bk.loans[*ln as usize].mutable => {
                        Some(format!("cannot borrow `{path}` as mutable, as it is immutable for the pattern guard (E0596)"))
                    }
                    _ => None,
                };
                if let Some(m) = msg {
                    self.bk.guard_err = Some((*sp, m));
                }
            }
        }
        // (in a returned position: the loans made here, and the locals read here (Ev::RetHold))
        if self.bk.in_ret > 0 {
            if let Ev::Acc(p, a, _) = &e {
                match a {
                    Acc::Borrow(ln) => {
                        add_sorted(&mut self.bk.ret_made, *ln);
                    }
                    Acc::Read | Acc::Move => {
                        let l = p.local;
                        self.bk.ev(b, e);
                        self.bk.ev(b, Ev::RetHold(l));
                        return;
                    }
                    _ => {}
                }
            }
        }
        self.bk.ev(b, e);
    }

    /// The returned positions of e (as rg_ret_at follows them): what is returned when e is
    pub(crate) fn bk_ret_leaves(&mut self, e: &Expr) {
        if !self.bk_on() {
            return;
        }
        match e {
            Expr::Paren(x) => self.bk_ret_leaves(x),
            Expr::Block(None, _, b) => {
                if let Some(crate::parse::Stmt::Expr(t, false)) = b.stmts.last() {
                    self.bk_ret_leaves(t);
                }
            }
            Expr::If(_, b, els) => {
                if let Some(crate::parse::Stmt::Expr(t, false)) = b.stmts.last() {
                    self.bk_ret_leaves(t);
                }
                if let Some(x) = els {
                    self.bk_ret_leaves(x);
                }
            }
            Expr::Match(_, arms) => {
                for a in arms {
                    self.bk_ret_leaves(&a.body);
                }
            }
            // (a loop's value comes from its `break`s, not its body, and the region check does not follow those)
            Expr::Loop(..) => {}
            // (a jump returns nothing here)
            Expr::While(..) | Expr::For(..) | Expr::Return(..) | Expr::Break(..) | Expr::Continue(..) => {}
            _ => {
                self.bk.ret_leaves.insert(e as *const Expr as usize);
                // A returned constructor like Some(&view(s)) can hold
                // the borrowed pointer slot itself. Track that temporary
                // here, leaving implicit borrows inside calls and macros
                // to the enclosing expression's usual drop scope.
                if self.bk.level >= 2 && let Expr::Call(callee, _) = e
                    && is_ctor_path(self.prog, callee)
                {
                    direct_temps(self.prog, e, &mut self.bk.direct);
                }
            }
        }
    }

    /// A local comes into scope at loc
    pub(crate) fn bk_local(&mut self, loc: Loc, name: &str, ty: Ty) {
        let mutable = self.bk.mut_next.take();
        let uninit = std::mem::take(&mut self.bk.uninit_next);
        if !self.bk_on() {
            return;
        }
        let id = self.bk.locals.len() as u32;
        let (copy, refs) = self.bk_ty(ty);
        // (a closure whose parameters' regions are one for all its calls holds what its calls' arguments borrow)
        let held = !refs && matches!(ty, Ty::Struct(s) if { let b = self.prog.base_of(s); self.hr_lost.iter().any(|h| h.0 == b) });
        self.bk.locals.push(Local { name: name.to_string(), ty, copy, refs: refs || held, mutable, decl: self.rg.let_sp, via_ref: false });
        self.bk.by_loc.insert(loc, id);
        if refs && self.bk.level >= 2 && matches!(ty, Ty::Struct(_) | Ty::Box(_)) {
            let mut paths = vec![];
            self.drop_paths(ty, &mut vec![], &mut paths, 0);
            for p in paths {
                self.bk.drop_owners.push((id, p));
            }
        }
        self.bk_ev(Ev::Bind(id, !uninit));
        if refs {
            if let Some(srcs) = self.bk.bind_srcs.clone().filter(|s| !s.is_empty()) {
                self.bk_ev(Ev::Def(id, srcs));
            }
        }
    }

    /// q binds the whole scrutinee by value (pat_takes_whole), not a constant it is compared with (a lowercase
    /// `const` name, which a pattern of a program with `lower_consts` takes)
    pub(crate) fn takes_whole(&self, q: &Pat) -> bool {
        match q {
            Pat::Or(ps, _) => !ps.is_empty() && ps.iter().all(|p| self.takes_whole(p)),
            // (not a constant's name, nor a unit variant's in scope (`none` of `use G::*;`): the pattern compares with
            // it. A static's is a binding (no pattern names a static))
            Pat::Ident(_, _, n, sub) => {
                pat_takes_whole(q)
                    && !(sub.is_none()
                        && (self.prog.const_index.get(n.as_str()).is_some_and(|&ci| self.prog.consts[ci as usize].stat.is_none())
                            || super::unit_variant_ident(self.prog, q).is_some()))
            }
            _ => false,
        }
    }

    /// The scrutinee of `match` / `if let` / `while let` / a destructuring `let`. A place is read only if a pattern
    /// looks at the value (`let (a, _) = t;` and `match x { _ => .. }` do not read t / x); what it holds flows into the
    /// bindings (see bind_srcs)
    /// Borrowing part of a constant array in a pattern needs static storage
    /// just as an explicit shared borrow of the same literal does.
    fn pattern_place(&mut self, e: &Expr, expected: Option<Ty>, pats: &[&Pat]) -> super::R<(Option<super::Place>, bool)> {
        let place = self.scrutinee_as(e, expected)?;
        if let Some(super::Place::Mem(_, _, t @ Ty::Array(..))) = place
            && let Some(literal) = self.array_literal(e)
            && pats.iter().any(|p| pat_binds_ref(p)) && !pats.iter().any(|p| pat_binds_ref_mut(p))
            && super::is_promotable(self, literal) && !self.needs_drop(t)
            && let Some((Some(addr), Ty::Ref(false, ty))) = self.promote(literal, Some(t))
            && *ty == t
        {
            return Ok((Some(super::Place::Mem(addr, 0, t)), true));
        }
        Ok((place, false))
    }

    pub(crate) fn bk_scrutinee(&mut self, e: &Expr, expected: Option<Ty>, pats: &[&Pat]) -> super::R<Option<super::Place>> {
        // (read first: the scrutinee may hold matches of its own)
        let in_let = std::mem::take(&mut self.bk.let_scrut);
        if !self.bk_on() {
            return self.pattern_place(e, expected, pats).map(|(p, _)| p);
        }
        let st = if super::is_place_expr(e) { self.bk_place(e).and_then(|x| x.1) } else { None };
        let quiet = super::is_place_expr(e) && !pats.iter().any(|p| pat_reads_ty(self, p, st));
        self.bk_frame();
        if quiet {
            self.bk.place_depth += 1;
        }
        let tuple = strip_paren(e);
        let track_fields = matches!(tuple, Expr::Tuple(fields) if !fields.is_empty())
            && pats.iter().any(|pat| matches!(pat, Pat::Tuple(_)))
            && !pats.iter().any(|pat| pat_binds_ref(pat));
        let enclosing_tuple = std::mem::replace(&mut self.bk.tuple_scrutinee,
            if track_fields { tuple as *const Expr as usize } else { 0 });
        let place = self.pattern_place(e, expected, pats);
        let promoted = matches!(place, Ok((_, true)));
        let r = place.map(|(p, _)| p);
        self.bk.tuple_scrutinee = enclosing_tuple;
        if !track_fields || !matches!(r, Ok(Some(_))) {
            self.bk.scrut_fields = None;
        }
        if quiet {
            self.bk.place_depth -= 1;
            if let Some((p, _)) = self.bk_place(e) {
                if self.bk.locals[p.local as usize].refs {
                    self.bk.src(Src::Local(p.local));
                }
            }
        }
        // (matching a reference binds by reference (default binding modes): the bindings reborrow `*e`. Not under a
        // `&` / `&mut` pattern, which matches the reference itself: its `ref` bindings borrow the fields they name
        // (`|&mut (ref k, ref mut v)|`, hashbrown's ExtractIf))
        if let Some((mut p, Some(Ty::Ref(m, _)))) = self.bk_place(e) {
            let binds = pats.iter().any(|p| {
                if matches!(p, Pat::Ref(..)) {
                    return false;
                }
                let mut v = vec![];
                crate::ast_closure::pat_idents(p, &mut v);
                !v.is_empty()
            });
            if binds {
                p.proj.push(ref_deref(m));
                let sp = err_pos(e);
                let ln = self.bk.loans.len() as u32;
                self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp, at: sp, quiet: false, capture: false });
                self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
                self.bk.src(Src::Loan(ln));
            }
        }
        // (a temporary bound by `ref` (`match f() { Some(ref m) => .. }`): borrowed, it goes away at the end of the
        // statement)
        let mut own_loan = None;
        // (not a constant (`match Some(1) { Some(ref x) => .. }`), promoted to a static as `&Some(1)` is, unless
        // bound `ref mut`. A value that holds references is the temporary's (Def after the frame): a binding's `*x`
        // copies them out (`Some(ref s)` of an `Option<&String>`, `out.push(*s)`, bk_copy_out_of))
        let mut temp_holds = None;
        let scrut_t = match &r {
            Ok(Some(p)) => Some(p.ty()),
            _ => None,
        };
        // Deref can borrow a wrapper while reading a field or indexing
        // its vector. Copying the value keeps only the element's loans.
        // A ref pattern after ? borrows the unwrapped temporary below.
        if let Some(t @ Ty::Struct(_)) = scrut_t
            && self.bk.frames.last().is_some_and(|f| f.iter().any(|s| matches!(s, Src::Loan(_))))
            && match strip_paren(e) {
                Expr::Try(inner) => matches!(strip_paren(inner), Expr::Index(..) | Expr::Field(..)),
                Expr::Index(..) | Expr::Field(..) => !pats.iter().any(|pat| pat_binds_ref(pat)),
                _ => false,
            }
            && let (true, refs) = self.bk_ty(t)
        {
            let sources = self.bk_frame_end_quiet();
            self.bk_frame();
            if refs {
                self.bk_copy_out(&sources, t);
            }
        }
        // (a `ref` binding under a `&` / `&mut` pattern borrows what the scrutinee points to, not the temporary that
        // holds the reference: unless that is `&e` of a temporary itself, which the `let` extends)
        let projected_temp = self.bk.level >= 2 && !in_let
            && matches!(strip_paren(e), Expr::Ref(_, i) if self.temp_root(i).is_some());
        let of_temp = projected_temp || matches!(strip_paren(e), Expr::Ref(_, i) if !super::is_place_expr(i));
        let binds_ref = |p: &Pat| if of_temp { pat_binds_ref(p) } else { pat_binds_ref_outside_ref(p) };
        let binds_ref_mut = |p: &Pat| if of_temp { pat_binds_ref_mut(p) } else { pat_binds_ref_mut_outside_ref(p) };
        // (nor a reference a call returns (`match hirs[0].kind() { K::Concat(ref xs) => &**xs, .. }`, regex-syntax's
        // lift_common_prefix): the pattern matches through it, and `ref xs` borrows what it points to, which outlives
        // the temporary)
        // A reference matched by a constructor is dereferenced before its
        // fields are bound. An explicit ref mut on a field borrows the
        // pointee, just like the implicit binding in the same position.
        fn borrows_outer(pat: &Pat) -> bool {
            match pat {
                Pat::Ident(true, true, ..) => true,
                Pat::Ident(_, _, _, Some(sub)) => borrows_outer(sub),
                Pat::Or(alts, _) => alts.iter().any(borrows_outer),
                _ => false,
            }
        }
        let through_ref = !of_temp && matches!(scrut_t, Some(Ty::Ref(..))) && !pats.iter().any(|p| borrows_outer(p));
        let borrows_projected = projected_temp && pats.iter().any(|p| pat_reborrows_fields(p));
        if self.bk.level >= 2 && !promoted && !in_let && !through_ref && !super::is_place_expr(e)
            && (borrows_projected || pats.iter().any(|p| binds_ref(p)) && (pats.iter().any(|p| binds_ref_mut(p)) || made_temp(self.prog, e))) {
            let id = self.bk.locals.len() as u32;
            let (ty, refs) = match scrut_t {
                Some(t) => (t, self.bk_ty(t).1),
                None => (Ty::Unit, false),
            };
            self.bk.locals.push(Local { name: TEMP.to_string(), ty, copy: true, refs, mutable: Some(true), decl: super::SP, via_ref: false });
            if refs {
                temp_holds = Some(id);
            }
            self.bk_ev(Ev::Bind(id, true));
            let sp = err_pos(e);
            let ln = self.bk.loans.len() as u32;
            let m = pats.iter().any(|p| binds_ref_mut(p));
            self.bk.loans.push(Loan { place: BPlace { local: id, proj: vec![] }, mutable: m, sp, at: sp, quiet: true, capture: false });
            self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Borrow(ln), sp));
            self.bk.src(Src::Loan(ln));
            self.bk.stmt_temps.push(id);
            own_loan = Some(ln);
        }
        // (`let ref mut x = 5;` / `let ref x = f();`: a temporary the `let` extends, which goes away with the block's
        // locals (returning x is E0515). Not a constant one, as `let x = &5;` (`let ref x = 5;`))
        // Destructuring a reference returned by a call borrows the fields
        // behind it. A top-level `ref x` still borrows the temporary itself.
        let let_through_ref = through_ref && pats.iter().all(|p| matches!(p, Pat::Struct(..) | Pat::TupleStruct(..) | Pat::Tuple(..) | Pat::Slice(..)));
        if self.bk.level >= 2 && !promoted && in_let && !let_through_ref && !super::is_place_expr(e) && pats.iter().any(|p| binds_ref(p)) {
            let m = pats.iter().any(|p| binds_ref_mut(p));
            if m || made_temp(self.prog, e) {
                let id = self.bk.locals.len() as u32;
                self.bk.locals.push(Local { name: TEMP.to_string(), ty: Ty::Unit, copy: true, refs: false, mutable: Some(true), decl: super::SP, via_ref: false });
                self.bk_ev(Ev::Bind(id, true));
                let sp = err_pos(e);
                let ln = self.bk.loans.len() as u32;
                self.bk.loans.push(Loan { place: BPlace { local: id, proj: vec![] }, mutable: m, sp, at: sp, quiet: true, capture: false });
                self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Borrow(ln), sp));
                self.bk.src(Src::Loan(ln));
                self.bk.scope_temps.push((self.scopes.len().saturating_sub(1), id));
            }
        }
        // (what the scrutinee holds reaches the match's value through the bindings, which hold it (bk.scrut): not
        // passed on to the enclosing frame, so that a value copied out through a binding (`next => *next` of
        // `match &mut self.state`) holds what the copy holds, not the scrutinee's loan (anyhow's Chain::next_back))
        let mut srcs = self.bk_frame_end_quiet();
        // (a scrutinee that cannot hold a closure, as a `let` of it (bk_def_named): not what the closures whose
        // results hold no reference borrow (Bk::confined): `if let Some(out) = block_on(poll_fn(|cx| ..))`)
        if (self.bk_any_confined() || !self.bk.iter_items.is_empty()) && !super::is_place_expr(e) && scrut_t.is_some_and(|t| holds_no_closure(self.prog, t)) {
            // Keep a tuple's fields separate even when a previous closure
            // or iterator introduces sources confined to its evaluation.
            let fields = self.bk.scrut_fields.take();
            let unconfined = |sources: Vec<Src>| sources.into_iter().filter_map(|s| match s {
                Src::Local(l) if self.bk.iter_items.contains_key(&l) => Some(Src::Local(self.bk.iter_items[&l])),
                s => self.bk_unconfined(s),
            }).collect();
            srcs = unconfined(srcs);
            self.bk.scrut_fields = fields.map(|fields| fields.into_iter().map(unconfined).collect());
        }
        // (`match &s { B::Owned(v) => v, .. }` with `s: &B`: a pattern that does not bind the whole goes through both
        // references, so its bindings reborrow `*s` as when `s` is matched (rustc's `&**tmp`), not the loan of s, which
        // is gone when the fn returns (rustls-pki-types' BytesInner::as_ref))
        if let Expr::Ref(false, inner) = strip_paren(e) {
            if let Some((p, Some(Ty::Ref(false, _)))) = self.bk_place(inner).filter(|_| super::is_place_expr(inner)) {
                fn outer(q: &Pat) -> bool {
                    match q {
                        Pat::Or(v, _) => v.iter().any(outer),
                        Pat::Ident(..) => true,
                        Pat::Ref(_, x) => matches!(&**x, Pat::Ident(true, ..) | Pat::Ident(_, _, _, Some(_))) || matches!(&**x, Pat::Or(..) if outer(x)),
                        _ => false,
                    }
                }
                if !pats.iter().any(|q| outer(q)) {
                    let at = srcs.iter().position(|s| matches!(s, Src::Loan(l) if self.bk.loans[*l as usize].place == p && !self.bk.loans[*l as usize].mutable));
                    if let Some(i) = at {
                        let mut q = p.clone();
                        q.proj.push(Proj::Shr);
                        let sp = err_pos(e);
                        let ln = self.bk.loans.len() as u32;
                        self.bk.loans.push(Loan { place: q.clone(), mutable: false, sp, at: sp, quiet: true, capture: false });
                        self.bk_ev(Ev::Acc(q, Acc::Borrow(ln), sp));
                        srcs[i] = Src::Loan(ln);
                    }
                }
            }
        }
        // (the temporary its `ref` bindings borrow holds what the value holds, but its own loan)
        if let Some(id) = temp_holds {
            let held: Vec<Src> = srcs.iter().copied().filter(|s| !matches!((s, own_loan), (Src::Loan(l), Some(o)) if *l == o)).collect();
            if !held.is_empty() {
                self.bk_ev(Ev::Def(id, held));
            }
        }
        // (a scrutinee value whose drop may use what it borrows (`match heap.peek_mut() { Some(_) => .. }`, a guard
        // of the prelude in it): a temporary of the statement, dropped at its end, so its loans live through the
        // arms; also when an arm moves a part out (`Some(t)`), as the drop is then of what may be left. Not when a
        // pattern takes the whole value (`x`, `x @ ..`))
        // (when only some of the arms take the whole value (`x if flag => drop(x), _ => ..`), those arms move it: the
        // match ends its drop there (Bk::scrut_drop), the others keep it)
        self.bk.scrut_drop = None;
        if self.bk.level >= 2 && !in_let && self.user_code && !super::is_place_expr(e) && !srcs.is_empty() && !pats.iter().all(|q| self.takes_whole(q)) {
            if let Ok(Some(p)) = &r {
                let t = p.ty();
                if self.dropck(t, 0) {
                    let id = self.bk.locals.len() as u32;
                    self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy: false, refs: true, mutable: Some(true), decl: super::SP, via_ref: false });
                    self.bk_ev(Ev::Bind(id, true));
                    // (not the loan of the scrutinee's own storage its `ref` bindings take: its drop does not use
                    // that (`(Struct(1), 1)` matched by `(l, ref s) if g`))
                    let held: Vec<Src> = srcs.iter().copied().filter(|s| !matches!((s, own_loan), (Src::Loan(l), Some(o)) if *l == o)).collect();
                    self.bk_ev(Ev::Def(id, held));
                    self.bk.stmt_temps.push(id);
                    self.bk.drop_temps.push(id);
                    self.bk.scrut_drop = Some(id);
                }
            }
        }
        self.bk.scrut = srcs;
        // Single-pattern scrutinees include if let, while let and let-else.
        // A match with several arms checks each pattern when binding it.
        if let ([pat], Some(ty)) = (pats, scrut_t) {
            self.bk_peek_pattern(pat, e, ty);
        }
        self.bk.scrut_storage_loan = own_loan;
        // (a pattern that writes `'static` (`Foo::Bar::<'static> { .. }`): checked from here on)
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && pats.iter().any(|p| pat_any(p, &|q| matches!(q, Pat::TupleStruct(pp, _) | Pat::Struct(pp, _, _) if crate::regions::path_names_lt(pp)))) {
            self.rg_late_on();
        }
        self.rg.scrut = if self.rg_on() { self.rt_expr(e) } else { None };
        self.bk.scrut_place = self.bk_place(e).map(|p| (p.0, err_pos(e)));
        // (a temporary matched by a `&` pattern that binds by value (`match (l1, l2) { (_, &[hd, ..]) => .. }`): a
        // place of its own, so that what the binding moves out through the reference is an error at the scrutinee,
        // as it is of a local (E0507 / E0508). Not with `ref` bindings of the temporary itself, whose loans are made
        // above; one under a `&` pattern borrows what a reference in it points to)
        let by_value_deref = |p: &Pat| pat_any(p, &|q| matches!(q, Pat::Ref(_, inner) if pat_any(inner, &|r| matches!(r, Pat::Ident(false, ..)))));
        if self.bk.scrut_place.is_none() && self.bk.level >= 1 && pats.iter().any(|p| by_value_deref(p)) && !pats.iter().any(|p| pat_binds_ref_outside_ref(p)) {
            if let Ok(Some(pl)) = &r {
                let id = self.bk.locals.len() as u32;
                self.bk.locals.push(Local { name: TEMP.to_string(), ty: pl.ty(), copy: false, refs: false, mutable: Some(true), decl: super::SP, via_ref: false });
                self.bk_ev(Ev::Bind(id, true));
                self.bk.stmt_temps.push(id);
                self.bk.scrut_place = Some((BPlace { local: id, proj: vec![] }, err_pos(e)));
            }
        }
        if let (Ok(Some(p)), true) = (&r, self.bk.level >= 1) {
            let t = p.ty();
            // (`match d.f { Some(x) => .. }` with d's type implementing `Drop`: what the pattern moves is d's)
            let owner = self.drop_owner(e);
            for pat in pats {
                self.drop_pat_check(pat, t, err_pos(e), owner.as_deref())?;
            }
        }
        r
    }

    /// A binding by value moves the part of the scrutinee it binds (if it is not Copy)
    pub(crate) fn bk_pat_move(&mut self, t: Ty, name: &str) {
        if !self.bk_on() {
            return;
        }
        // (a unit struct pattern `S` binds nothing: no move (`let Unit = *w;` through a Deref))
        if let Ty::Struct(sid) = t {
            if self.prog.structs[self.prog.base_of(sid) as usize].name == name {
                return;
            }
        }
        if !self.bk_ty(t).0 || matches!(t, Ty::Ref(true, _)) {
            self.bk.pat_moves += 1;
        }
        let Some(p) = self.bk.pat_path.clone() else { return };
        // (a binding of the whole scrutinee (`match c { c2 => .. }`) is not tracked (rustc accepts assigning to c's
        // fields in the arm))
        if self.bk.scrut_place.as_ref().is_some_and(|s| s.0 == p) {
            return;
        }
        // (a `&mut` bound by value is moved out too: a pattern does not reborrow it (`if let Some(mut x) = opt` in a
        // loop, with opt: `Option<&mut T>`, is E0382 the second time))
        if !self.bk_ty(t).0 || matches!(t, Ty::Ref(true, _)) {
            // (a move out of what the scrutinee owns is at the arm, where its binding is, as rustc reports a use after
            // it: `[.., _y] => {}` after `[_, _, _x]` moved `a[2]`. One through a reference, which cannot be moved
            // out of, and one outside a match arm are at the scrutinee, as rustc reports E0507 / E0508)
            let at_arm = self.bk.arm_at.filter(|_| p.owned_len() == p.proj.len());
            let sp = at_arm.or(self.bk.scrut_place.as_ref().map(|x| x.1)).unwrap_or(super::SP);
            let a = if self.bk.guard_arm { Acc::Read } else { Acc::Move };
            // The binding already holds the scrutinee sources appropriate to its type.
            self.bk_ev(Ev::Acc(p, a, sp));
        }
    }

    /// `peek()` on a Peekable of `&T` yields `Option<&&T>`. Destructuring T reborrows
    /// through the shared item reference. Only the iterator's contents
    /// reach those bindings, not the short borrow of its peek slot.
    pub(crate) fn bk_peek_pattern(&mut self, pat: &Pat, scrut: &Expr, ty: Ty) {
        if !self.bk_on() || self.bk.scrut.is_empty() { return; }
        let Expr::MethodCall(recv, name, _, args, _) = strip_paren(scrut) else { return };
        if name != "peek" || !args.is_empty() { return; }
        let Pat::TupleStruct(path, fields) = pat else { return };
        let [field] = fields.as_slice() else { return };
        if path.segs.last().is_none_or(|s| s.name != "Some") { return; }
        let mut inner = field;
        while let Pat::Ref(false, item) = inner { inner = item; }
        if !matches!(inner, Pat::TupleStruct(..) | Pat::Struct(..) | Pat::Tuple(..) | Pat::Slice(..)) { return; }
        let Ty::Struct(opt) = ty else { return };
        if self.std_struct_name(opt) != "Option"
            || !matches!(self.prog.structs[opt as usize].args.as_slice(), [Ty::Ref(false, item)] if matches!(**item, Ty::Ref(false, _)))
        {
            return;
        }
        let Some((p, Some(Ty::Struct(sid)))) = self.bk_place(recv) else { return };
        if self.std_struct_name(sid) != "Peekable" || !p.proj.is_empty() || !self.bk.scrut.contains(&Src::Local(p.local)) {
            return;
        }
        self.bk.scrut.retain(|s| {
            !matches!(s, Src::Loan(id) if self.bk.loans[*id as usize].mutable && self.bk.loans[*id as usize].place == p)
        });
    }

    /// A `ref` / `ref mut` binding borrows the part of the scrutinee it binds: the loan flows into the binding.
    /// Returns the bind_srcs to restore
    pub(crate) fn bk_pat_ref(&mut self, m: bool, explicit: bool) -> Option<Vec<Src>> {
        let saved = self.bk.bind_srcs.clone();
        if !self.bk_on() || !explicit {
            return saved;
        }
        let Some(p) = self.bk.pat_path.clone() else { return saved };
        let sp = self.bk.arm_at.or(self.bk.scrut_place.as_ref().map(|x| x.1)).unwrap_or(super::SP);
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp, at: sp, quiet: false, capture: false });
        self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
        let mut s = saved.clone().unwrap_or_default();
        s.push(Src::Loan(ln));
        self.bk.bind_srcs = Some(s);
        saved
    }

    /// Descend into a part of the pattern (returns the path to restore)
    pub(crate) fn bk_pat_proj(&mut self, pr: Proj) -> Option<BPlace> {
        let saved = self.bk.pat_path.clone();
        if let Some(p) = &mut self.bk.pat_path {
            p.proj.push(pr);
        }
        saved
    }

    /// A field of a tuple / tuple struct / enum variant pattern (deref: the pattern matched through a reference)
    pub(crate) fn bk_pat_field(&mut self, deref: bool, variant: Option<&str>, f: &str) -> Option<BPlace> {
        if deref {
            return self.bk.pat_path.take();
        }
        let name = match variant {
            Some(v) => format!("{v}::{f}"),
            None => f.to_string(),
        };
        self.bk_pat_proj(Proj::Field(name))
    }

    /// A std conversion can make a `Result` whose error cannot borrow from its receiver.
    /// Keep the source of the error separate when the match takes it by value.
    pub(crate) fn bk_result_error_sources(&self, scrut: &Expr) -> Option<Vec<Src>> {
        let Expr::MethodCall(receiver, name, _, args, _) = strip_paren(scrut) else { return None };
        if !matches!(name.as_str(), "ok_or_else" | "map_err") || !self.bk_on() {
            return None;
        }
        let [convert] = args.as_slice() else { return None };
        let convert = strip_paren(convert);
        if !matches!(convert, Expr::Closure(..)) && self.fn_item(convert).is_none() {
            return None;
        }
        let Ty::Struct(sid) = self.strip_refs(self.peek(receiver)?) else { return None };
        let base = self.prog.base_of(sid) as usize;
        if !self.prog.struct_item.get(base).is_some_and(|&i| i >= self.prog.prelude_from) {
            return None;
        }
        match (self.prog.structs[base].name.as_str(), name.as_str()) {
            ("Option", "ok_or_else") => {}
            ("Result", "map_err") => {
                let [_, error] = self.prog.structs[sid as usize].args.as_slice() else { return None };
                if has_refs(self.prog, *error, 0) {
                    return None;
                }
            }
            _ => return None,
        }
        let mut sources = Vec::new();
        self.bk_direct(convert, &mut sources);
        Some(sources)
    }

    /// Bind a pattern against the last scrutinee
    pub(crate) fn bk_bind_begin(&mut self) {
        self.rg.pat = self.rg.scrut.clone();
        self.rg.pat_ref = None;
        if self.bk_on() {
            self.bk.bind_srcs = Some(self.bk.scrut.clone());
            self.bk.bind_fields.clone_from(&self.bk.scrut_fields);
            self.bk.pat_path = self.bk.scrut_place.as_ref().map(|x| x.0.clone());
        }
    }
    pub(crate) fn bk_bind_end(&mut self) {
        self.rg.pat = None;
        self.bk.bind_srcs = None;
        self.bk.bind_fields = None;
        self.bk.pat_path = None;
    }

    /// A method of a higher-ranked reference bound can return Self::Item
    /// without a nominal placeholder. For a unique reference projection,
    /// use the bounds on both the declaration and the projected type.
    fn reference_projection_moves(&self, t: Ty) -> bool {
        use crate::types::TySyn;
        let Ty::Assoc(a) = t else { return false };
        if a.base != Ty::Param(0) { return false; }
        let sig = &self.prog.sigs[self.root as usize];
        if sig.impl_of.is_some() || sig.trait_of.is_some() || sig.generics.len() != 1 { return false; }
        let Some(preds) = self.prog.fn_preds.get(&self.root) else { return false };
        let mut found = false;
        let copy = |b: &String| self.prog.bound_implies(b, &["Copy"], false, 0);
        for (subject, tr, bounds) in preds {
            let TySyn::Assoc(base, name) = subject else { continue };
            if crate::ast_types::split_trait_assoc(name).0 != a.name { continue; }
            if found || !matches!(&**base, TySyn::Ref(_, inner) if matches!(&**inner, TySyn::Named(n) if n == &sig.generics[0].0))
                || tr.is_empty() || self.prog.assoc_where_unread.contains(&(tr.clone(), a.name.clone()))
                || bounds.iter().any(copy) || self.prog.assoc_bounds_of(tr, &a.name).is_some_and(|bs| bs.iter().any(copy))
            {
                return false;
            }
            if !preds.iter().any(|(ty, _, bs)| ty == &**base && bs.iter().any(|b| b == tr)) { return false; }
            found = true;
        }
        found && !preds.iter().any(|(_, _, bs)| bs.iter().any(|b| b.contains(&a.name)))
    }

    /// (Copy, may hold references), cached
    pub(crate) fn bk_ty(&mut self, t: Ty) -> (bool, bool) {
        // (a number, a bool, a char: Copy, no reference, not worth a lookup)
        if t.is_int() || matches!(t, Ty::Bool | Ty::Char | Ty::F32 | Ty::F64 | Ty::Unit) {
            return (true, false);
        }
        if let Some(&r) = self.bk.ty_info.get(&t) {
            return r;
        }
        // A predicate on the entire wrapper permits copies even when its
        // derive's bounds on the individual parameters cannot be proved.
        let copy = (is_copy(self.prog, t, 0) && !self.reference_projection_moves(t)) || self.has_structured_bound("Copy", t, &[]);
        // Const drop checking tracks an unconstrained associated type as
        // drop-bearing. Moving it into the result transfers that obligation.
        let copy = copy && !(self.const_fn && matches!(t, Ty::Struct(id) if self.prog.structs[id as usize].placeholder.is_some())
            && super::const_drop::type_always_drops(self.prog, t));
        let r = (copy, has_refs(self.prog, t, 0));
        self.bk.ty_info.insert(t, r);
        r
    }

    /// A `for` loop's iterator, the local `name`, holds srcs: when some are loans of closures whose results hold no
    /// reference (Bk::confined, a `filter` predicate's captures), what its items may hold is the rest, in a hidden
    /// local (Bk::iter_items) the loop's `next()` results hold when they cannot hold a closure: `for &arg in
    /// args.iter().filter(|a| show(self.use_long, a)) { v.push(arg) }` then `self.f(&mut ..)` (clap's write_args)
    pub(crate) fn bk_iter_items(&mut self, name: &str, srcs: &[Src]) {
        self.bk_iter_items_excluding(name, srcs, &[]);
    }

    pub(super) fn bk_iter_items_excluding(&mut self, name: &str, srcs: &[Src], excluded: &[u32]) {
        if !self.bk_on() {
            return;
        }
        let Some(it) = self.bk_local_of(name) else { return };
        // The loop keeps the exclusive borrow of an iterator until it
        // finishes. Iterator::Item can borrow the input the iterator holds,
        // but its lifetime cannot come from the call to next(&mut self).
        let borrowed = match self.bk.locals[it as usize].ty {
            Ty::Ref(true, inner @ (Ty::Struct(_) | Ty::Box(Ty::Dyn(_)))) if self.prog.implements(*inner, "Iterator") => Some(*inner),
            // (and so for std's adapters of one whose items are I's, `i.by_ref().take(2)`'s `Take<&mut I>`)
            ty @ Ty::Struct(_) => self.bk_adapted_mut_iterator(ty, 0),
            _ => None,
        };
        if excluded.is_empty() && borrowed.is_none() && !self.bk_any_confined() {
            return;
        }
        let items: Vec<Src> = srcs.iter().copied().filter_map(|s| {
            if matches!(s, Src::Loan(id) if excluded.contains(&id)) { return None; }
            if let (Some(ty), Src::Loan(loan)) = (borrowed, s) {
                let lo = &self.bk.loans[loan as usize];
                if lo.mutable && lo.place.proj.is_empty() && self.bk.locals[lo.place.local as usize].ty == ty {
                    return Some(Src::Local(lo.place.local));
                }
            }
            self.bk_unconfined(s)
        }).collect();
        if items.len() == srcs.len() && items.iter().zip(srcs).all(|(a, b)| a == b) {
            return;
        }
        let ty = self.bk.locals[it as usize].ty;
        let id = self.bk_scope_sources(ty, items);
        self.bk.iter_items.insert(it, id);
    }

    /// The iterator a std adapter iterates through a `&mut` (`I` of a `Take<&mut I>`, of `i.by_ref().take(2)`), also
    /// through other std adapters
    fn bk_adapted_mut_iterator(&self, ty: Ty, depth: u32) -> Option<Ty> {
        let Ty::Struct(sid) = ty else { return None };
        // (only adapters whose items are the wrapped iterator's, or pairs of them with an index: not `Once<&mut I>`,
        // whose item is the `&mut I` itself, nor a Map's closure result, a Chain or a Zip)
        if depth > 4
            || !matches!(self.std_struct_name(sid), "Take" | "Skip" | "Rev" | "StepBy" | "Fuse" | "Peekable" | "Filter"
                | "TakeWhile" | "SkipWhile" | "Inspect" | "Enumerate")
            || !self.prog.implements(ty, "Iterator")
        {
            return None;
        }
        self.prog.structs[sid as usize].args.iter().find_map(|&arg| match arg {
            Ty::Ref(true, inner @ (Ty::Struct(_) | Ty::Box(Ty::Dyn(_)))) if self.prog.implements(*inner, "Iterator") => Some(*inner),
            arg @ Ty::Struct(_) => self.bk_adapted_mut_iterator(arg, depth + 1),
            _ => None,
        })
    }

    /// Snapshot the sources now, even if an operand local is reassigned before the next iterator item.
    pub(crate) fn bk_zip_operand(&mut self, ty: Ty, sources: Vec<Src>) -> Vec<Src> {
        if sources.iter().any(|source| matches!(source, Src::Local(_))) {
            vec![Src::Local(self.bk_scope_sources(ty, sources))]
        } else {
            sources
        }
    }

    /// A hidden local of the items of an iterator of type ty that copy out of what the iterated values point to
    /// (bk_iter_copies_referent): each loan of its sources gives way to what the borrowed local holds
    pub(crate) fn bk_referent_sources(&mut self, ty: Ty, sources: &[Src]) -> u32 {
        let mut held: Vec<Src> = vec![];
        for &source in sources {
            let local = match source {
                Src::Loan(loan) => self.bk.loans[loan as usize].place.local,
                Src::Local(local) => local,
            };
            if !held.contains(&Src::Local(local)) && self.bk.locals.get(local as usize).is_some_and(|l| l.refs) {
                held.push(Src::Local(local));
            }
        }
        self.bk_scope_sources(ty, held)
    }

    fn bk_scope_sources(&mut self, ty: Ty, sources: Vec<Src>) -> u32 {
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: TEMP.to_string(), ty, copy: false, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, sources));
        self.bk.scope_temps.push((self.scopes.len().saturating_sub(1), id));
        id
    }

    /// Separate the loans of shared reference fields when the signature gives each a known input region.
    pub(crate) fn bk_record_call_fields(&mut self, e: &Expr, ret: Ty) {
        let (Ty::Struct(ret_sid), Some((id, false))) = (ret, self.bk.last_call) else { return };
        let sig = &self.prog.sigs[id as usize];
        let Some(regions) = sig.regions.as_deref() else { return };
        if !self.bk_on() || self.bk.level < 2 || sig.ret != ret || sig.is_generic()
            || sig.impl_trait.is_some() || !regions.outlives.is_empty() || !regions.ty_outlives.is_empty()
            || regions.outer != 0 || !regions.ret_proj.is_empty()
            || regions.slots.len() != sig.params.len() + 1 || sig.params.len() < 2
        {
            return;
        }
        let (args, skip) = match e {
            Expr::Call(f, args) if self.fn_item(f) == Some(id) => (args, 0),
            Expr::MethodCall(recv, name, _, args, _) if sig.has_self
                && matches!(self.peek(recv).map(|t| self.strip_refs(t)), Some(Ty::Struct(sid)) if self.prog.method(sid, name) == Some(id)) => (args, 1),
            _ => return,
        };
        if args.len() + skip != sig.params.len() || sig.params.iter().enumerate().any(|(i, &ty)| {
            let codes = &regions.slots[i];
            !matches!(ty, Ty::Ref(..)) || super::regionck::count(self.prog, ty, 0) != Some(1)
                || codes.iter().filter(|&&c| c != crate::types::R_ELIDED_ADT).count() != 1
        }) {
            return;
        }
        let option = self.std_struct_name(ret_sid) == "Option";
        let owner = if option {
            let [Ty::Struct(owner)] = self.prog.structs[ret_sid as usize].args.as_slice() else { return };
            *owner
        } else {
            ret_sid
        };
        let code_slots = |codes: &[u8]| codes.iter().copied().filter(|&c| c != crate::types::R_ELIDED_ADT).collect::<Vec<_>>();
        let codes = code_slots(regions.slots.last().unwrap());
        if codes.len() < 2 || super::regionck::count(self.prog, ret, 0) != Some(codes.len())
            || codes.iter().any(|&c| c > crate::types::R_ELIDED)
        {
            return;
        }
        let def = &self.prog.structs[owner as usize];
        let tuple = self.prog.is_tuple(owner);
        let declared = self.prog.adt_regions.get(&self.prog.base_of(owner));
        if def.is_enum || self.prog.unions.contains(&def.name) || !tuple && (!def.args.is_empty() || !declared.is_some_and(|r| {
            // A field mentioning two lifetimes can imply that one outlives the other.
            r.lts.len() == codes.len() && r.outlives.is_empty() && r.ty_outlives.is_empty()
                && r.fields.iter().all(|codes| {
                    let mut named = codes.iter().filter(|&&c| (c as usize) < r.lts.len());
                    named.next().is_none_or(|first| named.all(|c| c == first))
                })
        })) {
            return;
        }
        let mut mapped = Vec::new();
        let mut start = 0;
        for (i, &(_, ty, _)) in def.fields.iter().enumerate() {
            let code = if tuple {
                let Some(count) = super::regionck::count(self.prog, ty, 0) else { return };
                if count > 1 { return; }
                let code = codes.get(start).copied();
                start += count;
                code
            } else {
                declared.and_then(|r| match r.fields.get(i)?.as_slice() {
                    [lt] if (*lt as usize) < r.lts.len() => codes.get(*lt as usize).copied(),
                    _ => None,
                })
            };
            let Some(code) = code.filter(|&c| (c as usize) < regions.lts.len()) else { continue };
            if !matches!(ty, Ty::Ref(false, _)) || super::regionck::count(self.prog, ty, 0) != Some(1) {
                continue;
            }
            let mut inputs = regions.slots[..sig.params.len()].iter().enumerate().filter(|(_, cs)| cs.contains(&code));
            let Some((param, _)) = inputs.next() else { continue };
            if inputs.next().is_some() || param < skip || sig.params[param] != ty {
                continue;
            }
            let arg = strip_paren(&args[param - skip]);
            let simple = match arg {
                // A later argument could overwrite a mutable binding before we capture its loans.
                Expr::Path(None, path) => ident_of(path).and_then(|name| self.bk_local_of(name)).is_some_and(|local| {
                    let l = &self.bk.locals[local as usize];
                    l.ty == ty && !l.via_ref && (l.mutable == Some(false) || param + 1 == sig.params.len())
                }),
                Expr::Ref(false, referent) => matches!(strip_paren(referent), Expr::Path(None, _)),
                _ => false,
            };
            if !simple || self.peek(arg) != Some(ty) {
                continue;
            }
            mapped.push((i, ty, arg));
        }
        if mapped.is_empty() {
            return;
        }
        let mut fields = Vec::new();
        for (i, ty, arg) in mapped {
            let mut sources = Vec::new();
            self.bk_direct(arg, &mut sources);
            let source = match sources.as_slice() {
                [] => continue,
                [loan @ Src::Loan(_)] => *loan,
                _ => Src::Local(self.bk_scope_sources(ty, sources)),
            };
            fields.push((i, source));
        }
        if !fields.is_empty() {
            self.bk.call_fields.insert(e as *const Expr as usize, CallFields { owner, option, fields, shadow: false });
        }
    }

    fn bk_value_fields(&self, e: &Expr) -> Option<&CallFields> {
        match strip_paren(e) {
            Expr::Path(None, path) => self.bk.local_fields.get(&self.bk_local_of(ident_of(path)?)?),
            call @ (Expr::Call(..) | Expr::MethodCall(..)) => self.bk.call_fields.get(&(call as *const Expr as usize)),
            _ => None,
        }
    }

    /// What each of the fields of the struct owner in a local holds, of those it is known for
    pub(crate) fn bk_known_fields(&self, local: u32, owner: u32) -> Option<&[(usize, Src)]> {
        self.bk.local_fields.get(&local).filter(|known| !known.option && known.owner == owner).map(|known| known.fields.as_slice())
    }

    fn bk_bind_call_fields(&mut self, local: u32, fields: CallFields) {
        let l = &self.bk.locals[local as usize];
        if !fields.shadow && l.mutable == Some(false) && !l.via_ref && (fields.option || l.ty == Ty::Struct(fields.owner)) {
            self.bk.local_fields.insert(local, fields);
        }
    }

    pub(crate) fn bk_bind_option_call_fields(&mut self, pat: &Pat, scrut: &Expr) {
        let Pat::TupleStruct(path, sub) = pat else { return };
        let [sub] = sub.as_slice() else { return };
        if path.segs.last().is_none_or(|seg| seg.name != "Some") {
            return;
        }
        let Some(mut fields) = self.bk_value_fields(scrut).filter(|fields| fields.option).cloned() else { return };
        match sub {
            Pat::Ident(false, false, name, None) => {
                if let Some(local) = self.bk_local_of(name) {
                    fields.option = false;
                    self.bk_bind_call_fields(local, fields);
                }
            }
            Pat::Struct(_, bindings, _) => {
                for (i, source) in fields.fields {
                    let (name, ty, _) = &self.prog.structs[fields.owner as usize].fields[i];
                    if let Some((_, Pat::Ident(false, _, binding, None))) = bindings.iter().find(|(field, _)| field == name)
                        && let Some(local) = self.bk_local_of(binding)
                        && self.bk.locals[local as usize].ty == *ty
                    {
                        self.bk_ev(Ev::Def(local, vec![source]));
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn bk_project_call_field(&self, e: &Expr) -> Option<Src> {
        let Expr::Field(base, name, sp) = strip_paren(e) else { return None };
        if self.bk.call_fields.is_empty() && self.bk.local_fields.is_empty() {
            return None;
        }
        let fields = self.bk_value_fields(base)?;
        if fields.option || sp.start != sp.at && self.inaccessible_field_at(fields.owner, name, sp.at).is_some() {
            return None;
        }
        let def = &self.prog.structs[fields.owner as usize];
        fields.fields.iter().find_map(|&(i, src)| (def.fields[i].0 == *name).then_some(src))
    }

    pub(crate) fn bk_local_of(&self, name: &str) -> Option<u32> {
        let (loc, _) = self.lookup(name)?;
        self.bk.by_loc.get(&loc).copied()
    }

    /// The locals of the innermost scope go out of scope (in reverse order)
    pub(crate) fn bk_dead_scope(&mut self, sp: Sp) {
        if !self.bk_on() {
            return;
        }
        let Some(s) = self.scopes.last() else { return };
        let ids: Vec<(u32, Ty)> = s.iter().rev().filter_map(|(_, l, t)| self.bk.by_loc.get(l).map(|&id| (id, *t))).collect();
        for (id, t) in ids {
            // (drop check: a value whose `Drop` may see what it borrows is used when it is dropped; also a future that
            // owns one, which bk_def_named marks)
            if self.bk.locals[id as usize].refs && self.bk.level >= 2 && (self.dropck(t, 0) || self.bk.dropck_locals.contains(&id)) {
                self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Drop, sp));
                if !self.bk.dropck_locals.contains(&id) {
                    self.bk.dropck_locals.push(id);
                }
            }
            self.bk_ev(Ev::Dead(id, sp));
        }
        // (the temporaries its `let`s extended: all of this scope's, also below a holder of an enclosing scope's
        // pushed later (a block's value, bk_block_value: `let r = { let ref x = make(); x };`))
        let depth = self.scopes.len().saturating_sub(1);
        if self.bk.scope_temps.iter().any(|x| x.0 >= depth) {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.bk.scope_temps).into_iter().partition(|x| x.0 >= depth);
            self.bk.scope_temps = kept;
            for (_, id) in gone.into_iter().rev() {
                self.bk_ev(Ev::Dead(id, sp));
            }
        }
    }

    /// A jump drops locals and temporaries created after entering its target scope.
    /// Keep the lists intact for other control-flow paths that can still use them.
    pub(crate) fn bk_dead_exit(&mut self, depth: usize, borrow_temps: usize, sp: Sp) {
        if !self.bk_on() {
            return;
        }
        let ids: Vec<(u32, Ty)> = self.scopes.iter().skip(depth).rev().flat_map(|s| s.iter().rev())
            .filter_map(|(_, l, t)| self.bk.by_loc.get(l).map(|&id| (id, *t))).collect();
        for (id, t) in ids {
            if self.bk.locals[id as usize].refs && self.bk.level >= 2 && (self.dropck(t, 0) || self.bk.dropck_locals.contains(&id)) {
                self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Drop, sp));
                if !self.bk.dropck_locals.contains(&id) {
                    self.bk.dropck_locals.push(id);
                }
            }
            self.bk_ev(Ev::Dead(id, sp));
        }
        if let Some(temporaries) = self.bk.stmt_temps.get(borrow_temps..).filter(|temps| !temps.is_empty()) {
            let temporaries = temporaries.to_vec();
            for local in temporaries.into_iter().rev() {
                self.bk_end_statement_temp(local, sp);
            }
        }
        let temps: Vec<u32> = self.bk.scope_temps.iter().rev().filter(|x| x.0 >= depth).map(|x| x.1).collect();
        for id in temps {
            self.bk_ev(Ev::Dead(id, sp));
        }
    }

    /// The drop of a value of type t runs a `Drop` the program implements, which may use the references the value
    /// holds. The prelude's containers drop their elements only (as std's `#[may_dangle]`)
    pub(crate) fn dropck(&self, t: Ty, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match t {
            Ty::Struct(sid) => {
                let prog = self.prog;
                let base = prog.base_of(sid);
                let sd = &prog.structs[sid as usize];
                let prelude = prog.struct_item.get(base as usize).is_some_and(|&i| i >= prog.prelude_from);
                if prog.closure_of_struct.contains_key(&base) {
                    // Dropping a closure drops its captures. The types of its
                    // inputs and return value are also in args, without storage.
                    return sd.fields.iter().any(|field| self.dropck(field.1, depth + 1));
                }
                // (a guard of the prelude (`c.borrow()`'s `Ref`, a `MutexGuard`): its `Drop` releases what it borrows, so
                // that must still be there, as std's guards (no `#[may_dangle]`))
                if prelude && matches!(prog.structs[base as usize].name.as_str(), "Ref" | "RefMut" | "PeekMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "__VecDrain" | "__VecSplice" | "StrDrain") {
                    return true;
                }
                // (one of the prelude's containers that owns its elements behind a pointer (`Vec`, `Rc`, `HashMap`)
                // has a `Drop`: its elements' drop check, as std's `#[may_dangle]`. One without (a slice's `Iter`,
                // `Windows`, `NonNull`) only points at them: also by its own fields (`self.args.iter().position(..)`
                // holds no loan through its drop, whatever drops `Arg` has). A marker with no field (`PhantomData<T>`)
                // as T)
                if prelude && !prog.impls.contains(&(base, "Drop".to_string())) && !(sd.fields.is_empty() && sd.variants.is_empty()) {
                    return sd.args.iter().any(|&a| self.dropck(a, depth + 1))
                        && (sd.fields.iter().any(|f| self.dropck(f.1, depth + 1)) || sd.variants.iter().any(|v| v.fields.iter().any(|f| self.dropck(f.1, depth + 1))));
                }
                if prelude {
                    return sd.args.iter().any(|&a| self.dropck(a, depth + 1));
                }
                // A declared type with no generic parameters can only store
                // static references. Its destructor cannot keep local loans live.
                if prog.struct_item.get(base as usize).is_some_and(|&i| i < prog.prelude_from)
                    && prog.structs[base as usize].generics.is_empty()
                    && prog.adt_regions.get(&base).is_none_or(|r| r.lts.is_empty())
                {
                    return false;
                }
                // (a field whose declared type names no lifetime or type parameter of the definition holds no loan
                // the value's lifetimes carry, so its drop uses none: `b: Box<dyn Fn() -> i32>` beside `r: &'a mut
                // Vec<u8>`, whose trait object is 'static (the default of a field's `Box<dyn Tr>`), leaves the loan of
                // `r` free once the value is last used, as rustc's drop check of the fields' types)
                let bd = &prog.structs[base as usize];
                let n_decl = bd.fields.len() + bd.variants.iter().map(|v| v.fields.len()).sum::<usize>();
                let slots = prog.adt_regions.get(&base).filter(|r| r.fields.len() == n_decl && (bd.fields.is_empty() || bd.variants.is_empty()));
                let static_only = |k: usize, decl: Option<Ty>| {
                    // (a path written without lifetimes in a field names a type that has none (E0106 otherwise))
                    use crate::types::{R_BOUND, R_DYN_DEFAULT, R_ELIDED_ADT, R_STATIC};
                    decl.is_some_and(|d| !prog.has_param(d))
                        && slots.and_then(|r| r.fields.get(k)).is_some_and(|c| c.iter().all(|&c| matches!(c, R_STATIC | R_DYN_DEFAULT | R_BOUND | R_ELIDED_ADT)))
                };
                let decls: Vec<Ty> = bd.fields.iter().map(|f| f.1).chain(bd.variants.iter().flat_map(|v| v.fields.iter().map(|f| f.1))).collect();
                // (a `Drop` of a type that holds no reference sees no loan: `Token` in `(Cell<Option<&i32>>, Token)`,
                // whose drop needs nothing the cell borrows alive, as rustc's drop check requires only its parameters)
                (prog.impls.contains(&(base, "Drop".to_string())) && has_refs(prog, t, 0))
                    || sd.fields.iter().chain(sd.variants.iter().flat_map(|v| v.fields.iter())).enumerate()
                        .any(|(k, f)| !static_only(k, decls.get(k).copied()) && self.dropck(f.1, depth + 1))
            }
            Ty::Box(i) | Ty::Array(i, _) => self.dropck(*i, depth + 1),
            // (a trait object's drop is not known: it may use all it borrows (`Box<dyn FnMut()>` of a closure that
            // borrows v mutably, used when it is dropped))
            Ty::Dyn(_) => true,
            _ => false,
        }
    }

    /// `*x` through an overloaded `Deref` with no `DerefMut` (`*rc`): what it reaches is shared, as through a `&`
    /// (writing it or borrowing it mutably is E0594 / E0596). The deref's target type; None for another struct
    fn bk_overloaded_shr(&self, p: &mut BPlace, sid: u32) -> Option<Ty> {
        self.bk_overloaded_to(p, sid, false)
    }

    /// bk_overloaded_shr, also (indexed) to a slice, whose element an index takes: `rc[0]` with `rc: Rc<[T]>`
    fn bk_overloaded_to(&self, p: &mut BPlace, sid: u32, indexed: bool) -> Option<Ty> {
        let name = self.shared_deref(sid)?;
        let did = self.prog.std_method(sid, "deref")?;
        let Ty::Ref(_, i) = self.prog.sigs[did as usize].ret else { return None };
        if !(indexed && matches!(i, Ty::Slice(_))) && (i.is_fat() || matches!(i, Ty::Str | Ty::Slice(_) | Ty::Dyn(_))) {
            return None;
        }
        let args: Vec<Option<Ty>> = self.prog.structs[sid as usize].args.iter().map(|&a| Some(a)).collect();
        let inner = self.prog.partial_subst(*i, &args);
        self.bk.overloaded.borrow_mut().insert((p.local, p.proj.len()), over_name(&name));
        p.proj.push(Proj::Over);
        Some(inner)
    }

    /// The name of a type whose `Index` has no `IndexMut` (a HashMap, a BTreeMap, the program's): what `x[i]` gives is
    /// shared
    fn shared_index(&self, sid: u32) -> Option<&str> {
        let base = self.prog.base_of(sid);
        let n = crate::prelude::unrenamed(&self.prog.structs[base as usize].name);
        let shared = match self.prog.std_method(sid, "index") {
            Some(_) => self.prog.std_method(sid, "index_mut").is_none(),
            None => matches!(n, "HashMap" | "BTreeMap") && self.prog.struct_item.get(base as usize).is_none_or(|&i| i >= self.prog.prelude_from),
        };
        shared.then_some(n)
    }

    /// What a `DerefMut` (a `MutexGuard`, a `RefMut`, the program's) reaches, where an element of it is shared all the
    /// same: `guard[&k]` of a `Mutex<HashMap<..>>`, `guard[0]` of a `Mutex<Rc<Vec<T>>>`
    fn shared_behind(&self, sid: u32) -> Option<Ty> {
        let mut t = self.deref_target(sid)?;
        for _ in 0..8 {
            t = match t {
                Ty::Box(i) | Ty::Ref(true, i) => *i,
                Ty::Struct(s) if self.shared_index(s).is_some() || self.shared_deref(s).is_some() => return Some(t),
                Ty::Struct(s) if self.prog.std_method(s, "index").is_none() => self.deref_target(s)?,
                _ => return None,
            };
        }
        None
    }

    /// The type a `Proj::Over` of a struct reaches: the deref's target, or the struct itself where its own `Index` follows
    #[cold]
    fn over_ty(&self, sid: u32, index: bool) -> Option<Ty> {
        if index && self.shared_index(sid).is_some() {
            return Some(Ty::Struct(sid));
        }
        if self.shared_deref(sid).is_some() {
            return self.deref_target(sid);
        }
        let Ty::Struct(behind) = self.shared_behind(sid)? else { return None };
        self.over_ty(behind, index)
    }

    /// The name of a type whose `Deref` has no `DerefMut` (`Rc`, `Arc`, a `Ref` guard, the program's): what it reaches
    /// is shared. Not a Vec / String (their own), nor the prelude's `MutexGuard`, which writes through its `deref`
    pub(crate) fn shared_deref(&self, sid: u32) -> Option<String> {
        if self.vec_fields(sid).is_some() || self.prog.std_method(sid, "deref_mut").is_some() || self.prog.std_method(sid, "deref").is_none() {
            return None;
        }
        let base = self.prog.base_of(sid);
        let n = &self.prog.structs[base as usize].name;
        let prelude = self.prog.struct_item.get(base as usize).is_none_or(|&i| i >= self.prog.prelude_from);
        if n == "MutexGuard" && prelude {
            return None;
        }
        Some(n.clone())
    }

    /// The place e names, rooted at a local (None for temporaries, statics, captures ..)
    pub(crate) fn bk_place(&self, e: &Expr) -> Option<(BPlace, Option<Ty>)> {
        match e {
            Expr::Paren(x) => self.bk_place(x),
            Expr::Path(_, p) => {
                let id = ident_of(p)?;
                let (loc, t) = self.lookup(id)?;
                let l = *self.bk.by_loc.get(&loc)?;
                let proj = if self.bk.locals[l as usize].via_ref { vec![Proj::Deref(false)] } else { vec![] };
                Some((BPlace { local: l, proj }, Some(t)))
            }
            Expr::Field(b, name, span) => {
                let (mut p, t) = self.bk_place(b)?;
                let mut t = t?;
                // (overloaded derefs followed: a `Deref` whose target is the type itself (`Target = S`) never reaches
                // a field, and is not followed past a few (lowering reports the recursion))
                let mut n = 0;
                loop {
                    match t {
                        Ty::Ref(m, i) => {
                            p.proj.push(ref_deref(m));
                            t = *i;
                        }
                        Ty::Box(i) => {
                            p.proj.push(Proj::Deref(true));
                            t = *i;
                        }
                        // (a field of what an overloaded `Deref` reaches: `rc.y` with `rc: Rc<Point>`)
                        Ty::Struct(sid) if !self.prog.structs[sid as usize].is_enum
                            && (self.prog.field(sid, name).is_none()
                                || span.start != span.at && self.inaccessible_field_at(sid, name, span.at).is_some()) =>
                        {
                            // (as far as rustc's recursion limit, past which it rejects the program (E0055): a chain
                            // that long is followed, and a cycle (`type Target = Self`) ends)
                            n += 1;
                            if n > 128 {
                                return None;
                            }
                            t = self.bk_overloaded_shr(&mut p, sid)?;
                            if self.prog.has_param(t) {
                                return None;
                            }
                        }
                        _ => break,
                    }
                }
                let Ty::Struct(sid) = t else { return None };
                let sd = &self.prog.structs[sid as usize];
                if sd.is_enum {
                    return None;
                }
                let f = sd.fields.iter().find(|f| f.0 == *name)?;
                // (the fields of a union are the same memory: one is marked, and two different ones overlap whatever
                // follows them (`u.s.a` and `u.z.c`, see prefix))
                if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) {
                    p.proj.push(Proj::Field(format!("{UNION_FIELD}{name}")));
                } else {
                    p.proj.push(Proj::Field(name.clone()));
                }
                Some((p, Some(f.1)))
            }
            Expr::Unary(op, x, _) if op == "*" => {
                let (mut p, t) = self.bk_place(x)?;
                match t? {
                    Ty::Ref(m, i) => {
                        p.proj.push(ref_deref(m));
                        Some((p, Some(*i)))
                    }
                    Ty::Box(i) => {
                        p.proj.push(Proj::Deref(true));
                        Some((p, Some(*i)))
                    }
                    // (an overloaded `Deref` with no `DerefMut` (`*rc`): what it reaches is shared, as through a `&`.
                    // Writing or borrowing it mutably is E0594 / E0596)
                    Ty::Struct(sid) => {
                        let inner = self.bk_overloaded_shr(&mut p, sid)?;
                        Some((p, Some(inner).filter(|&t| !self.prog.has_param(t))))
                    }
                    _ => None,
                }
            }
            Expr::Index(b, _, _) => {
                let (mut p, t) = self.bk_place(b)?;
                let mut t = t?;
                let mut n = 0;
                loop {
                    match t {
                        Ty::Ref(m, i) => {
                            p.proj.push(ref_deref(m));
                            t = *i;
                        }
                        Ty::Box(i) => {
                            p.proj.push(Proj::Deref(true));
                            t = *i;
                        }
                        // (an element of what an overloaded `Deref` reaches, `rc[0]` with `rc: Rc<Vec<T>>`; and one of
                        // an `Index` with no `IndexMut`, `m[&k]` of a HashMap)
                        Ty::Struct(sid) if !self.prelude_vec(sid) => {
                            if let Some(name) = self.shared_index(sid) {
                                self.bk.overloaded.borrow_mut().insert((p.local, p.proj.len()), format!("an index of `{name}`"));
                                p.proj.push(Proj::Over);
                                break;
                            }
                            if n >= 128 || self.prog.std_method(sid, "index").is_some() {
                                break;
                            }
                            n += 1;
                            let Some(inner) = self.bk_overloaded_to(&mut p, sid, true).or_else(|| self.shared_behind(sid)) else { break };
                            t = inner;
                        }
                        _ => break,
                    }
                }
                p.proj.push(Proj::Index);
                let et = match t {
                    Ty::Array(e, _) | Ty::Slice(e) => Some(*e),
                    // (the prelude's Vec, whose `Index` gives an element: `c.v[0].cell` is a place in c)
                    Ty::Struct(sid) if self.prelude_vec(sid) => self.prog.structs[sid as usize].args.first().copied(),
                    // (`m[&k][0]`: the place goes on behind what the `Index` gives)
                    Ty::Struct(_) if p.proj.ends_with(&[Proj::Over, Proj::Index]) => self.peek(e).filter(|&t| !self.prog.has_param(t)),
                    _ => None,
                };
                Some((p, et))
            }
            _ => None,
        }
    }

    /// What the overloaded deref (or `Index`) on the way to the place e borrows, and its place, to the type it derefs:
    /// `b` of `&b.v[0]` with `b: Rc<P>` (shared), `*x` of `**x = 1` with `x: &D<u8>` whose D has a `DerefMut`
    #[cold]
    fn deref_operand<'e>(&self, e: &'e Expr, shared: bool) -> Option<(&'e Expr, BPlace)> {
        let mut e = e;
        loop {
            e = match e {
                Expr::Paren(x) | Expr::Field(x, ..) | Expr::Index(x, ..) => x,
                Expr::Unary(op, x, _) if op == "*" => x,
                _ => return None,
            };
            let Some((mut p, t)) = self.bk_place(e) else { continue };
            if shared && p.proj.contains(&Proj::Over) {
                continue;
            }
            let mut t = t?;
            while let Ty::Ref(_, i) | Ty::Box(i) = t {
                p.proj.push(if let Ty::Ref(m, _) = t { ref_deref(m) } else { Proj::Deref(true) });
                t = *i;
            }
            return Some((e, p));
        }
    }

    /// Where a loan of the place p of e, made at sp, starts: a shared one through an overloaded deref is what the deref
    /// borrows (`b` of `&b.v[0]` with `b: Rc<P>`)
    fn loan_start(&self, e: &Expr, p: &BPlace, m: bool, sp: Sp) -> Sp {
        if m || !p.proj.contains(&Proj::Over) {
            return sp;
        }
        self.deref_operand(e, true).map(|x| expr_start(x.0)).filter(|s| s.line != 0).unwrap_or(sp)
    }

    /// The error of a mutable borrow of the place p, reached through a `&` last
    #[cold]
    fn behind_reference(&self, p: BPlace) -> Option<String> {
        let i = p.proj.iter().rposition(|x| matches!(x, Proj::Shr | Proj::Over)).filter(|&i| p.proj[i] == Proj::Shr)?;
        let whole = path_str(&self.bk.locals, &p);
        let behind = path_str(&self.bk.locals, &BPlace { local: p.local, proj: p.proj[..=i].to_vec() });
        Some(format!("cannot borrow `{whole}` as mutable, as `{behind}` is behind a `&` reference"))
    }

    /// What e is reached through, a place that bk_place does not follow: rooted at a value no local holds (a call's
    /// result, an `if`'s value ..), or through a `DerefMut` (`guard.y`). None when a type on the way is not known
    fn rvalue_behind(&self, e: &Expr) -> Option<Behind> {
        match e {
            Expr::Paren(x) => self.rvalue_behind(x),
            Expr::Field(b, name, _) => {
                let mut at = self.rvalue_behind(b)?;
                let mut t = self.peek(b)?;
                while !matches!(t, Ty::Struct(sid) if self.prog.field(sid, name).is_some()) {
                    t = self.deref_behind(t, &mut at)?;
                }
                Some(at)
            }
            Expr::Unary(op, x, _) if op == "*" => {
                let mut at = self.rvalue_behind(x)?;
                self.deref_behind(self.peek(x)?, &mut at)?;
                Some(at)
            }
            Expr::Index(b, _, _) => {
                let mut at = self.rvalue_behind(b)?;
                let mut t = self.peek(b)?;
                loop {
                    match t {
                        Ty::Array(..) | Ty::Slice(_) => break,
                        Ty::Struct(sid) if let Some(name) = self.shared_index(sid) => {
                            at = Behind { shared: Some(format!("an index of `{name}`")), borrowed: false };
                            break;
                        }
                        // (its IndexMut takes a `&mut` of it)
                        Ty::Struct(sid) if self.vec_fields(sid).is_some() || self.prog.std_method(sid, "index").is_some() => {
                            at.borrowed = true;
                            break;
                        }
                        _ => t = self.deref_behind(t, &mut at)?,
                    }
                }
                Some(at)
            }
            _ => Some(Behind::default()),
        }
    }

    /// One deref of a value of type t on the way to a place (rvalue_behind): what it reaches
    fn deref_behind(&self, t: Ty, at: &mut Behind) -> Option<Ty> {
        match t {
            Ty::Ref(true, i) | Ty::Box(i) => Some(*i),
            Ty::Ref(false, i) => {
                *at = Behind { shared: Some("a `&` reference".to_string()), borrowed: false };
                Some(*i)
            }
            Ty::Ptr(m, i) => {
                *at = Behind { shared: (!m).then(|| "a `*const` pointer".to_string()), borrowed: false };
                Some(*i)
            }
            Ty::Struct(sid) => {
                // (its DerefMut takes a `&mut` of it)
                match self.shared_deref(sid) {
                    Some(n) => *at = Behind { shared: Some(over_name(&n)), borrowed: false },
                    None => at.borrowed = true,
                }
                if let Some((_, _, elem)) = self.vec_fields(sid) {
                    return Some(Ty::Slice(super::intern(elem)));
                }
                self.deref_target(sid)
            }
            _ => None,
        }
    }

    /// The place e, rooted at a value no local holds, is written (assign) or borrowed mutably, as target when a method
    /// takes it as its receiver (derefs follow e): an error when it is reached through a `&` (`id(&p).set()`,
    /// `map.get(&k).unwrap().push(1)`, `*p.x() = 1`)
    pub(crate) fn bk_mut_rvalue(&mut self, e: &Expr, target: Option<Ty>, assign: bool, sp: Sp) {
        if !self.bk_on() {
            return;
        }
        let Some(mut at) = self.rvalue_behind(e) else { return };
        if self.bk.shared_derefs.contains(&(strip_paren(e) as *const Expr as usize)) {
            return;
        }
        // (an element whose type is not known here (`lock.read().unwrap()[0]`) is behind what it is reached through)
        if let (Some(target), Some(mut t)) = (target, self.peek(e)) {
            while t != target {
                // (a built-in method's receiver, whose type the caller does not say: through its references)
                if target == Ty::Unit && !matches!(t, Ty::Ref(..) | Ty::Box(_)) {
                    if matches!(t, Ty::Ptr(..)) {
                        return;
                    }
                    break;
                }
                let Some(i) = self.deref_behind(t, &mut at) else { return };
                t = i;
            }
        }
        if let Some(shared) = at.shared {
            // (a block's start is not kept: its first statement's)
            fn start(e: &Expr) -> Sp {
                match (expr_start(e), e) {
                    (at, _) if at.line != 0 => at,
                    (_, Expr::Paren(x) | Expr::Field(x, _, _) | Expr::Index(x, _, _) | Expr::MethodCall(x, ..) | Expr::Unary(_, x, _) | Expr::Ref(_, x)) => start(x),
                    (_, Expr::Block(_, _, b)) if let Some(crate::parse::Stmt::Expr(x, _)) = b.stmts.first() => start(x),
                    (at, _) => at,
                }
            }
            let sp = if sp.line == 0 { start(e) } else { sp };
            let msg = if assign && !at.borrowed { format!("cannot assign to data in {shared} (E0594)") } else { format!("cannot borrow data in {shared} as mutable (E0596)") };
            // (what its DerefMut takes a `&mut` of, where a local holds it: `*x` of `**x = 1` with `x: &D<u8>`, as the
            // call of `deref_mut` says it)
            let (msg, sp) = match self.deref_operand(e, false).filter(|_| at.borrowed) {
                Some((x, p)) => (self.behind_reference(p).unwrap_or(msg), start(x)),
                None => (msg, sp),
            };
            self.bk_ev(Ev::MutShared(msg, sp));
        }
    }

    /// The receiver of a built-in `&mut self` method whose borrow is not recorded (`r.iter_mut()`, `v.split_at_mut(1)`):
    /// an error when it is reached through a `&`, or is a part of a local not `mut`
    pub(crate) fn bk_mut_builtin_recv(&mut self, recv: &Expr) {
        if !self.bk_on() {
            return;
        }
        let Some((mut p, mut t)) = self.bk_place(recv) else {
            if let Some(ln) = self.bk_deref_mut_loan(recv) {
                return self.bk_ev(Ev::MutUse(ln));
            }
            return self.bk_mut_rvalue(recv, Some(Ty::Unit), false, expr_start(recv));
        };
        while let Some(i) = match t {
            Some(Ty::Ref(m, i)) => {
                p.proj.push(ref_deref(m));
                Some(*i)
            }
            Some(Ty::Box(i)) => {
                p.proj.push(Proj::Deref(true));
                Some(*i)
            }
            _ => None,
        } {
            t = Some(i);
        }
        // (`p.as_mut_ptr()` of a `*mut [T]`: by value)
        if matches!(t, Some(Ty::Ptr(..))) {
            return;
        }
        let sp = expr_start(recv);
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(Loan { place: p, mutable: true, sp, at: sp, quiet: true, capture: false });
        self.bk_ev(Ev::MutUse(ln));
    }

    /// A `&mut` loan of what the overloaded `DerefMut` e goes through takes (`d` of `*d` and `(*s.d)[1..]`): None when e,
    /// a place, goes through none
    fn bk_deref_mut_loan(&mut self, e: &Expr) -> Option<u32> {
        let mut x = strip_paren(e);
        let p = loop {
            x = match x {
                Expr::Field(b, _, _) | Expr::Index(b, _, _) => strip_paren(b),
                Expr::Unary(op, b, _) if op == "*" => strip_paren(b),
                _ => return None,
            };
            if let Some((mut p, Some(mut t))) = self.bk_place(x) {
                while let Ty::Ref(_, i) | Ty::Box(i) = t {
                    p.proj.push(if let Ty::Ref(m, _) = t { ref_deref(m) } else { Proj::Deref(true) });
                    t = *i;
                }
                let Ty::Struct(sid) = t else { return None };
                self.prog.std_method(sid, "deref_mut")?;
                break p;
            }
        };
        let sp = expr_start(e);
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(Loan { place: p, mutable: true, sp, at: sp, quiet: true, capture: false });
        Some(ln)
    }

    /// sid is the prelude's Vec
    fn prelude_vec(&self, sid: u32) -> bool {
        let b = self.prog.base_of(sid);
        self.prog.structs[b as usize].name == "Vec" && self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from)
    }

    /// Record an access of the place e
    pub(crate) fn bk_acc(&mut self, e: &Expr, a: Acc) {
        if !self.bk_on() {
            return;
        }
        let Some((p, t)) = self.bk_place(e) else {
            if matches!(a, Acc::Write | Acc::Modify) {
                self.bk_mut_rvalue(e, None, true, expr_start(e));
            }
            return;
        };
        // (a write through an overloaded deref: E0594, or E0596 where an `IndexMut` takes a `&mut` of what it reaches)
        if matches!(a, Acc::Write | Acc::Modify) && p.proj.contains(&Proj::Over)
            && let Some(Behind { shared: Some(shared), borrowed: true }) = self.rvalue_behind(e)
        {
            return self.bk_ev(Ev::MutShared(format!("cannot borrow data in {shared} as mutable (E0596)"), expr_start(e)));
        }
        let l = p.local;
        // (a read through a `&'static` field of what a parameter points to (`let a = m.a;`) holds nothing of the
        // parameter: Bk::static_field_place)
        let src = matches!(a, Acc::Read | Acc::Move) && self.bk.locals[l as usize].refs && !self.bk.static_field_place(&p);
        // (a shared reference copied out of a field of what a shared reference points to (`names = m.name` with
        // `m: &M<'a>`, `name: &'a [u8]`): what the field holds, not the loan m is, as bk_borrow's `&**s` (object's
        // `if let Some(member) = &next_member { file.names = member.name; next_member = .. }`))
        let through_shared = match (self.bk.locals[l as usize].ty, t) {
            (Ty::Ref(false, _), Some(u @ Ty::Ref(false, _)))
                if matches!(a, Acc::Read) && self.bk.level >= 2 && p.proj.len() >= 2
                    && matches!(p.proj[0], Proj::Shr) && p.proj[1..].iter().all(|q| matches!(q, Proj::Field(_))) => Some(u),
            _ => None,
        };
        self.bk_ev(Ev::Acc(p, a, err_pos(e)));
        if src {
            match through_shared {
                Some(u) => {
                    let c = self.bk_copy_out_of(l, u);
                    self.bk.src(Src::Local(c));
                }
                None => self.bk.src(Src::Local(l)),
            }
        }
    }

    /// A copy of e, of type t: what it borrows is 'static when t's `Copy` impl is for its 'static instance (see
    /// static_copy). Only for a place the local owns, of a local whose references are all in such types
    pub(crate) fn bk_copy(&mut self, e: &Expr, t: Ty) {
        let Some((p, _)) = self.bk_place(e) else { return };
        let lo = &self.bk.locals[p.local as usize];
        if !p.is_part() || !lo.refs || static_copy(self.prog, t, 0) != 1 || static_copy(self.prog, lo.ty, 0) != 1 {
            return;
        }
        self.bk_ev(Ev::Escape(vec![Src::Local(p.local)]));
    }

    pub(crate) fn bk_acc_place(&mut self, p: BPlace, a: Acc, sp: Sp) {
        if !self.bk_on() {
            return;
        }
        let l = p.local;
        let src = matches!(a, Acc::Read | Acc::Move) && self.bk.locals[l as usize].refs && !self.bk.static_field_place(&p);
        self.bk_ev(Ev::Acc(p, a, sp));
        if src {
            self.bk.src(Src::Local(l));
        }
    }

    /// `&e` / `&mut e`
    pub(crate) fn bk_borrow(&mut self, e: &Expr, m: bool, sp: Sp) {
        if !self.bk_on() {
            return;
        }
        let quiet = std::mem::take(&mut self.bk.no_loan_src);
        let Some((p, t)) = self.bk_place(e) else {
            if m {
                self.bk_mut_rvalue(e, None, false, sp);
            }
            return;
        };
        let ln = self.bk.loans.len() as u32;
        // (`&*w` with `w: Rc<u8>` or a type of the program: its deref borrows w itself (`Deref::deref(&w)`), which
        // returning it from the function that owns w cannot outlive (E0515))
        // (written in parentheses too, `&(*w)`: the deref's borrow is the inner expression's)
        let inner = strip_paren(e);
        if matches!(p.proj.last(), Some(Proj::Shr | Proj::Over)) && matches!(inner, Expr::Unary(op, ..) if op == "*") {
            if let Some(&dl) = self.bk.loan_of.get(&(inner as *const Expr as usize)) {
                self.bk.deref_loan.insert(e as *const Expr as usize, dl);
            }
        }
        self.bk.loan_of.insert(e as *const Expr as usize, ln);
        let from = self.loan_start(e, &p, m, sp);
        self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp: from, at: sp, quiet: false, capture: false });
        let l = p.local;
        // (`&**s` with `s: &&T`: a reborrow through the shared reference s points to, which may be copied out first:
        // what that holds, not the loan s is (bk_copy_out_of))
        let through_shared = match (self.bk.locals[l as usize].ty, p.proj.first(), p.proj.get(1)) {
            (Ty::Ref(_, u @ Ty::Ref(false, _)), Some(Proj::Deref(_) | Proj::Shr), Some(Proj::Deref(_) | Proj::Shr)) if self.bk.level >= 2 => Some(*u),
            _ => None,
        };
        // A loan of an owned field with no references need not carry the root's other field loans.
        // (nor one through a deref of a `&'static` field of what a parameter points to (`&m.a.0`, Bk::static_rooted):
        // the loan is constrained by 'static at that deref, not by the parameter's reference)
        let inherits = self.bk.locals[l as usize].refs
            && (quiet || !self.bk_owned_field_without_references(&p, t))
            && !self.bk.static_rooted(&p);
        let event = Ev::Acc(p, Acc::Borrow(ln), sp);
        if m && self.bk.method_autoref == Some(e as *const Expr as usize)
            && let Some(reservation) = self.reserve_method_receiver(&event)
        {
            self.bk.add_activation(ln);
            self.bk.arg_acts.push((event, reservation));
        } else {
            self.bk_ev(event);
            if !quiet {
                self.bk.src(Src::Loan(ln));
            }
        }
        // (reborrowing through a reference also carries the loans the reference holds)
        if inherits {
            match through_shared {
                Some(u) => {
                    let c = self.bk_copy_out_of(l, u);
                    self.bk.src(Src::Local(c));
                }
                None => self.bk.src(Src::Local(l)),
            }
        }
    }

    /// The first n + 1 references of t (`&&[u8]` ..) are all shared ones
    pub(crate) fn bk_shared_path(&self, mut t: Ty, n: usize) -> bool {
        for _ in 0..=n {
            match t {
                Ty::Ref(false, i) => t = *i,
                _ => return false,
            }
        }
        true
    }

    pub(crate) fn bk_owned_field_without_references(&mut self, p: &BPlace, ty: Option<Ty>) -> bool {
        matches!(p.proj.last(), Some(Proj::Field(_))) && p.is_part() && ty.is_some_and(|t| !self.bk_ty(t).1)
    }

    /// A `&mut` local passed where a `&mut` is expected is reborrowed (`f(x)` is `f(&mut *x)`; where a `&` is, m false,
    /// `f(&*x)`): the loan of `*x`, which lives as long as the region check finds it must (Rg::forever, Rg::holders), by
    /// the argument's address
    pub(crate) fn bk_reborrow_arg(&mut self, a: &Expr, m: bool, two_phase: bool) -> Option<u32> {
        // (a field of a local too (`v.push(c.raw)`): the reborrow is of `*c.raw`, which a `Drop` c must not outlive
        // (E0713))
        let mut root = strip_paren(a);
        while let Expr::Field(x, _, _) = root {
            root = strip_paren(x);
        }
        if !self.bk_on() || !matches!(root, Expr::Path(..)) {
            return None;
        }
        let Some((mut p, Some(Ty::Ref(true, _)))) = self.bk_place(a) else { return None };
        // (through a field of a value whose type has a `Drop` impl: only the region check knows how long the loan
        // lives, so it is on from here (and the function is checked again with it from the start))
        if !self.rg.on && !p.proj.is_empty() && self.inline_depth == 0 && self.bk.drop_owners.iter().any(|d| d.0 == p.local) {
            self.rg_late_on();
        }
        p.proj.push(ref_deref(true));
        let sp = err_pos(a);
        let ln = self.bk.loans.len() as u32;
        // (without the region check: a borrow of `*x` at the call that nothing holds after it. A loan of `*x` still
        // live there conflicts (`let v = &*x; take(x); use(v)` is E0502))
        // (a call's (two_phase): held until the call is made, as an argument `&x` is. A `&mut` one is reserved
        // until then, a shared loan, and taken at the call (Bk::arg_acts))
        // (with the region check too: `CursorMut::new(self, self.head, 0)` in a generic impl, whose `self.head` is read
        // while the reborrow of `*self` is reserved (cordyceps' List::cursor_front_mut))
        if two_phase && m {
            self.bk.loans.push(Loan { place: p.clone(), mutable: false, sp, at: sp, quiet: false, capture: false });
            self.bk.reserved.push(ln);
            self.bk_ev(Ev::Acc(p.clone(), Acc::Borrow(ln), sp));
            self.bk_call_temp(&[Src::Loan(ln)], true);
            let tid = *self.bk.call_temps.last()?;
            let real = self.bk.loans.len() as u32;
            self.bk.loans.push(Loan { place: p.clone(), mutable: true, sp, at: sp, quiet: false, capture: false });
            self.bk.add_activation(real);
            self.bk.arg_acts.push((Ev::Acc(p, Acc::Borrow(real), sp), tid));
            if self.rg.on {
                self.bk.loan_of.insert(a as *const Expr as usize, real);
                self.bk.implicit.push(real);
            }
            return Some(real);
        }
        if !self.rg.on {
            self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp, at: sp, quiet: false, capture: false });
            self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
            if two_phase {
                self.bk_call_temp(&[Src::Loan(ln)], true);
            }
            return Some(ln);
        }
        self.bk.loan_of.insert(a as *const Expr as usize, ln);
        self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp, at: sp, quiet: false, capture: false });
        if m {
            self.bk.implicit.push(ln);
        }
        self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
        Some(ln)
    }

    /// Keep the closure's full capture set until it is called, and
    /// propagate only the loans its result may carry after that call.
    pub(crate) fn bk_closure_output(&mut self, local: u32) -> Option<u32> {
        if let Some(&out) = self.bk.closure_results.get(&local) { return Some(out); }
        let Ty::Struct(sid) = self.bk.locals[local as usize].ty else { return None };
        if self.bk.confined.is_empty() || !self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid))
            || !self.bk.confined.values().any(|&owner| owner == sid)
        {
            return None;
        }
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: "<result>".into(), ty: Ty::Unit, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, vec![Src::Local(local)]));
        self.bk.closure_outputs.insert(id, sid);
        Some(id)
    }

    /// A hidden local that holds a `U` copied out of what the local x points to (`*r` with `r: &U`): what x holds, with
    /// each loan of a place that holds U values replaced by what that place's local holds (copy_masks). `let r = &a;
    /// let t = *r;` holds what a holds, not a's loan
    pub(crate) fn bk_copy_out_of(&mut self, x: u32, u: Ty) -> u32 {
        self.bk_borrowed_contents(x, u, BorrowedContents::Dereference)
    }

    /// The loans held by a pinned future's value, as seen by its poll result.
    pub(crate) fn bk_pinned_contents(&mut self, pin: u32, future: Ty) -> u32 {
        let copy = self.bk_borrowed_contents(pin, future, BorrowedContents::Pin);
        // In a Future::poll with an owned result, a projected pin can hold
        // several Pin::as_mut access loans. Follow the handles back to the
        // original owner while preserving what the pinned value borrows.
        if !self.bk.pin_reborrows.is_empty()
            && self.prog.sigs[self.root as usize].impl_trait.as_deref() == Some("Future")
            && !self.prog.user_traits.contains("Future")
            && !has_refs_with(self.prog, self.ret, true)
        {
            for &(loan, _) in &self.bk.pin_reborrows {
                let place = &self.bk.loans[loan as usize].place;
                let local = &self.bk.locals[place.local as usize];
                if self.place_ty(local.ty, &place.proj).is_some_and(|ty| matches!(self.prog.pinned_reference(ty), Some((true, _))))
                {
                    self.bk.pin_access_loans.entry(copy).or_default().push(loan);
                }
            }
        }
        if !self.bk.pin_reborrows.is_empty()
            && let Some(regions) = self.bk.by_loc.iter().find_map(|(loc, &local)| {
                (local == pin).then(|| self.rg.locals.get(loc)).flatten()
            })
            && !regions.is_empty()
        {
            self.bk.pin_copy_regions.push((copy, regions.clone()));
        }
        copy
    }

    /// A poll_fn can reborrow a tuple of pinned futures to poll each
    /// branch. After the await, retain loans held by the futures, without
    /// extending the temporary mutable access to their pins.
    pub(crate) fn bk_await_pinned_tuple(&mut self, future: &Expr, output: Ty, from: usize) {
        if !self.bk_on() || self.bk_mark() <= from { return; }
        let Expr::Call(callee, args) = super::strip_paren(future) else { return };
        let [closure] = args.as_slice() else { return };
        let Some(id) = self.fn_item(callee) else { return };
        if self.prog.names[id as usize] != "__exr_future_poll_fn"
            || !self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.std_items_from)
        {
            return;
        }
        if !self.bk_ty(output).1 || has_refs_with(self.prog, output, true) { return; }
        let Some(frame) = self.bk.frames.last() else { return };
        let sources = frame[from..].to_vec();
        for (k, src) in sources.into_iter().enumerate() {
            let id = match src {
                Src::Loan(loan) if self.bk.loans[loan as usize].capture => self.bk.loans[loan as usize].place.local,
                Src::Loan(_) => continue,
                Src::Local(l) => l,
            };
            let local = &self.bk.locals[id as usize];
            let Ty::Ref(true, Ty::Struct(tuple)) = local.ty else { continue };
            if !self.prog.is_tuple(*tuple)
                || !crate::ast_closure::deref_uses_only_by(closure, &local.name, Some(&|_| false))
            {
                continue;
            }
            let mut pins = Vec::new();
            for &ty in &self.prog.structs[*tuple as usize].args {
                let pin = if let Ty::Ref(true, inner) = ty { *inner } else { ty };
                if !matches!(self.prog.pinned_reference(pin), Some((true, _))) {
                    pins.clear();
                    break;
                }
                if !pins.contains(&pin) { pins.push(pin); }
            }
            if pins.is_empty() { continue; }
            let mut contents = self.bk_copy_out_of(id, Ty::Struct(*tuple));
            for pin in pins {
                contents = self.bk_pinned_contents(contents, pin);
            }
            self.bk.frames.last_mut().unwrap()[from + k] = Src::Local(contents);
        }
    }

    pub(crate) fn bk_pin_reborrow(&mut self, call: &Expr) {
        if !self.rg.on || self.rg.rerun || self.rg.closure.is_some() {
            return;
        }
        let key = call as *const Expr as usize;
        if let Some(&loan) = self.bk.recv_loans.get(&key)
            && let Some(&(_, region)) = self.rg.owned_borrows.iter().chain(&self.rg.reborrows)
                .find(|&&(source, _)| source == (key | super::regionck::RECV_KEY))
        {
            self.bk.pin_reborrows.push((loan, region));
        }
    }

    /// A closure (instance sid) that only polls the pinned future `pin` (of type `Pin<&mut future>`) it captures by
    /// the loan ln (ast_closure::pin_poll_uses_only): a result that cannot hold the closure holds what the future
    /// holds, not ln nor what the pin holds (its loan of the future). The closure itself still holds both
    pub(crate) fn bk_confine_pin(&mut self, c: usize, ln: Option<u32>, pin: u32, future: Ty, sid: u32) {
        let pointee = self.bk_pinned_contents(pin, future);
        if let Some(ln) = ln {
            self.bk.confined.insert(ln, sid);
            self.bk.confined_as.insert(ln, pointee);
        }
        self.bk_confine_held(c, pin, Some(pointee));
    }

    /// Whether some closure's captures are kept out of results that cannot hold it (Bk::confined, Bk::confined_pin)
    pub(crate) fn bk_any_confined(&self) -> bool {
        !self.bk.confined.is_empty() || !self.bk.confined_pin.is_empty()
    }

    /// A closure (instance sid) uses a capture without keeping any of its loans in the result.
    /// The closure itself still holds its capture and the loans it needs to run.
    pub(crate) fn bk_confine_capture(&mut self, c: usize, ln: Option<u32>, local: u32, sid: u32) {
        if let Some(ln) = ln {
            self.bk.confined.insert(ln, sid);
        }
        self.bk_confine_held(c, local, None);
    }

    /// The closure c, whose value is an rt, holds the reference `local` by value: a result that cannot hold the closure
    /// holds at most what is behind it, where the closure's value does (`let k = &self.config; .. |i| k.names[i]`)
    pub(crate) fn bk_confine_reference(&mut self, c: &Expr, local: u32, rt: Ty) {
        let to = if self.bk_ty(rt).1 && !self.bk_leaves_contents(c, local, rt) { self.bk_behind_capture(c, local, rt) } else { None };
        if to != Some(local) {
            self.bk_confine_held(c as *const Expr as usize, local, to);
        }
    }

    /// A callback can pair a borrowed input with a value copied through a
    /// cursor. Its environment needs the cursor, but the pair does not.
    /// Check every use of the root, including in editions that capture it whole.
    pub(crate) fn bk_copies_capture_fields(&self, c: &Expr, name: &str, root: Ty) -> bool {
        let Expr::Closure(_, params, _, body, _) = c else { return false };
        let body = strip_paren(body);
        if !matches!(body, Expr::Tuple(_) | Expr::Struct(_, _, None))
            || params.iter().any(|(p, _)| crate::ast_closure::pat_binds_name_pub(p, name))
        {
            return false;
        }
        // Only built-in references and declared fields. In particular a
        // user-defined Deref can return a view of a different type.
        fn field(prog: &Program, expr: &Expr, name: &str, root: Ty, depth: u32) -> Option<Ty> {
            if depth > 32 { return None; }
            match strip_paren(expr) {
                Expr::Path(None, p) if super::ident_of(p) == Some(name) => Some(root),
                Expr::Field(base, f, _) => {
                    let mut t = field(prog, base, name, root, depth + 1)?;
                    while let Ty::Ref(_, inner) = t { t = *inner; }
                    let Ty::Struct(sid) = t else { return None };
                    Some(prog.field(sid, f)?.0)
                }
                Expr::Unary(op, x, _) if op == "*" => {
                    let Ty::Ref(_, t) = field(prog, x, name, root, depth + 1)? else { return None };
                    Some(*t)
                }
                _ => None,
            }
        }
        let mut seen = false;
        let mut copied = |expr: &Expr| {
            if has_macro(expr) { return false; }
            if !mentions(expr, name) { return true; }
            let Some(t) = field(self.prog, expr, name, root, 0) else { return false };
            seen = true;
            is_proven_copy(self.prog, t) && !has_refs(self.prog, t, 0)
        };
        let all = match body {
            Expr::Tuple(xs) => xs.iter().all(&mut copied),
            Expr::Struct(_, fs, None) => fs.iter().all(|(_, x)| copied(x)),
            _ => false,
        };
        all && seen
    }

    pub(crate) fn bk_called_capture(&mut self, c: &Expr, local: u32, name: &str, loan: Option<u32>, sid: u32) -> bool {
        let Some(&out) = self.bk.closure_results.get(&local) else { return false };
        if !crate::ast_closure::capture_uses_only(c, name, &[], false, &|_, mode| {
            matches!(mode, crate::ast_closure::CaptureBorrow::Callee)
        }) { return false; }
        if let Some(loan) = loan {
            self.bk.confined.insert(loan, sid);
            self.bk.confined_as.insert(loan, out);
        }
        self.bk_confine_held(c as *const Expr as usize, local, Some(out));
        true
    }

    /// The closure's sources hold what the captured local holds (bk_capture): through a local of this closure's own,
    /// which a result that cannot hold the closure holds as `to` (nothing for None)
    pub(crate) fn bk_confine_held(&mut self, c: usize, local: u32, to: Option<u32>) {
        let at = self.bk.frames.last().and_then(|frame| frame.iter().position(|s| *s == Src::Local(local)));
        let held = self.bk.cap_held.get(&c).is_some_and(|ls| ls.contains(&local));
        if at.is_none() && !held {
            return;
        }
        let alias = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: "<capture>".into(), ty: self.bk.locals[local as usize].ty, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        if let (Some(at), Some(frame)) = (at, self.bk.frames.last_mut()) {
            // (`k.names.iter().filter(|n| n.len() > k.min)`: what is iterated holds k too)
            if at < self.bk.capture_from { frame.push(Src::Local(alias)) } else { frame[at] = Src::Local(alias) }
        }
        // (and what the closure holds by value, which bk_direct of it gives)
        if let Some(ls) = self.bk.cap_held.get_mut(&c) {
            for l in ls.iter_mut().filter(|l| **l == local) {
                *l = alias;
            }
        }
        self.bk_ev(Ev::Bind(alias, true));
        self.bk_ev(Ev::Def(alias, vec![Src::Local(local)]));
        self.bk.confined_pin.insert(alias, to);
        self.bk.aliases.insert(alias, local);
        if !held {
            self.bk.cap_aliases.entry(c).or_default().push(alias);
        }
    }

    fn bk_borrowed_contents(&mut self, x: u32, u: Ty, kind: BorrowedContents) -> u32 {
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: "<copy>".into(), ty: u, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, vec![Src::Local(x)]));
        self.bk.copy_out.push((id, u, kind));
        id
    }

    /// A `U` copied out of a place that srcs reach (a binding by value through a reference, `mut next` of a pattern
    /// matched through `&mut`): a hidden local that holds srcs, copied out of as by bk_copy_out_of. Returns the copy
    pub(crate) fn bk_copy_out_srcs(&mut self, srcs: Vec<Src>, u: Ty) -> u32 {
        let h = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: "<copy>".into(), ty: u, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(h, true));
        self.bk_ev(Ev::Def(h, srcs));
        self.bk_copy_out_of(h, u)
    }

    /// `*x` of a value x: `&U` with U a `Copy` type holding references, copied out (srcs: what x holds). A loan of a
    /// place whose type holds U values (a container of the U x points to, or the U itself) is what x is, not what U
    /// holds: what that place holds stands for it. A loan of anything else (`&s` in `*id(&&s)`) is what U holds
    pub(crate) fn bk_copy_out(&mut self, srcs: &[Src], u: Ty) {
        let storage = |this: &Self, source| {
            let Src::Loan(loan) = source else { return None };
            let place = &this.bk.loans[loan as usize].place;
            let ty = this.bk.locals.get(place.local as usize)?.ty;
            let ty = this.place_ty(ty, &place.proj)?;
            this.ty_holds(ty, u, 0).then_some(place.local)
        };
        for &source in srcs {
            let copied = match source {
                Src::Local(local) if srcs.iter().any(|&s| storage(self, s) == Some(local)) => continue,
                Src::Loan(_) => match storage(self, source) {
                    Some(local) => Src::Local(self.bk_copy_out_of(local, u)),
                    None => source,
                },
                _ => source,
            };
            self.bk.src(copied);
        }
    }

    /// How many sources the innermost frame has: where those of a receiver evaluated next begin (bk_autoderef)
    pub(crate) fn bk_mark(&self) -> usize {
        self.bk.frames.last().map_or(0, |f| f.len())
    }

    /// After a builtin method's receiver or an index's base x was evaluated, its sources being the frame's from `from`:
    /// a str or a slice reached through references to a shared reference (`t.trim()`, `&t[1..]`, `(*t).first()` with
    /// `t: &&'a str` or `&&'a [T]`) is what the innermost shared reference holds, not the loans the outer ones are, as
    /// `(*t).trim()` copies it out
    pub(crate) fn bk_autoderef(&mut self, x: &Expr, from: usize) {
        if !self.bk_on() || self.bk.level < 2 {
            return;
        }
        let mut x = super::strip_paren(x);
        while let Expr::Unary(op, y, _) = x
            && op == "*"
        {
            x = super::strip_paren(y);
        }
        let Some(mut t @ Ty::Ref(_, Ty::Ref(false, _))) = self.peek(x) else { return };
        let local = match x {
            Expr::Path(None, p) => super::ident_of(p).and_then(|n| self.bk_local_of(n)).filter(|&l| self.bk.locals[l as usize].ty == t),
            _ => None,
        };
        if let Some(l) = local {
            let mut c = l;
            while let Ty::Ref(_, &u @ Ty::Ref(false, _)) = t {
                c = self.bk_copy_out_of(c, u);
                t = u;
            }
            self.bk.autoderef.insert(x as *const Expr as usize, c);
            self.bk_replace_src(from, l, c);
            return;
        }
        while let Ty::Ref(_, &u @ Ty::Ref(false, _)) = t {
            let Some(srcs) = self.bk.frames.last_mut().filter(|f| f.len() > from).map(|f| f.split_off(from)) else { return };
            self.bk_copy_out(&srcs, u);
            t = u;
        }
    }

    /// A slice copied into a Vec retains the loans in the elements,
    /// without retaining the borrow of the source allocation.
    pub(crate) fn bk_slice_copies(&mut self, call: &Expr, recv: &Expr, elem: Ty, start: usize) {
        let mut base = super::strip_paren(recv);
        while let Expr::Ref(_, x) = base { base = super::strip_paren(x); }
        if let Expr::Index(x, index, _) = base && matches!(**index, Expr::Range(..)) {
            base = super::strip_paren(x);
        }
        let mut srcs = vec![];
        self.bk_direct(base, &mut srcs);
        if srcs.is_empty() { return; }
        if matches!(self.peek(base), Some(Ty::Ref(..))) {
            let copy = self.bk_copy_out_srcs(srcs, elem);
            srcs = vec![Src::Local(copy)];
        }
        if let Some(frame) = self.bk.frames.last_mut() {
            frame.truncate(start);
            frame.extend_from_slice(&srcs);
        }
        self.bk.returned_calls.insert(call as *const Expr as usize, srcs);
    }

    /// After an element of type u was read (`t[0]`), its sources being the frame's from `from`: one that is `Copy` and
    /// holds references, read through a local reference (`t: &Vec<&'a str>`), is copied out of what that points to
    pub(crate) fn bk_element_read(&mut self, e: &Expr, u: Ty, from: usize) {
        if !self.bk_on() || self.bk.level < 2 || self.bk_ty(u) != (true, true) {
            return;
        }
        let Some((p, _)) = self.bk_place(e) else { return };
        let l = p.local;
        let mut t = self.bk.locals[l as usize].ty;
        if !matches!(t, Ty::Ref(..)) || self.bk.locals[l as usize].via_ref {
            return;
        }
        let mut c = l;
        while let Ty::Ref(_, &i @ Ty::Ref(..)) = t {
            c = self.bk_copy_out_of(c, i);
            t = i;
        }
        let c = self.bk_copy_out_of(c, u);
        self.bk.autoderef.insert(e as *const Expr as usize, c);
        self.bk_replace_src(from, l, c);
    }

    /// The innermost frame's sources from `from` hold local c in place of local l
    pub(super) fn bk_replace_src(&mut self, from: usize, l: u32, c: u32) {
        for s in self.bk.frames.last_mut().and_then(|f| f.get_mut(from..)).into_iter().flatten() {
            if *s == Src::Local(l) {
                *s = Src::Local(c);
            }
        }
    }

    /// The type of the place of local type t through proj (None where it is not followed: an index of a slice's type
    /// is its element's)
    pub(crate) fn place_ty(&self, t: Ty, proj: &[Proj]) -> Option<Ty> {
        let mut t = t;
        for (i, x) in proj.iter().enumerate() {
            t = match (x, t) {
                (Proj::Deref(_) | Proj::Shr, Ty::Ref(_, i) | Ty::Box(i) | Ty::Ptr(_, i)) => *i,
                (Proj::Over, Ty::Struct(sid)) => self.over_ty(sid, proj.get(i + 1) == Some(&Proj::Index))?,
                (Proj::Index, Ty::Array(i, _) | Ty::Slice(i)) => *i,
                // (what an `Index` with no `IndexMut` gives, `m[&k]`)
                (Proj::Index, Ty::Struct(sid)) if i > 0 && proj[i - 1] == Proj::Over && self.shared_index(sid).is_some() => {
                    let of = &self.prog.structs[sid as usize].args;
                    match self.prog.std_method(sid, "index") {
                        Some(did) => {
                            let Ty::Ref(_, i) = self.prog.sigs[did as usize].ret else { return None };
                            let args: Vec<Option<Ty>> = of.iter().map(|&a| Some(a)).collect();
                            self.prog.partial_subst(*i, &args)
                        }
                        None => *of.get(1)?,
                    }
                }
                // (an element of the prelude's `Vec` / `VecDeque`, which index to their element)
                (Proj::Index, Ty::Struct(sid)) if matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "Vec" | "VecDeque") => *self.prog.structs[sid as usize].args.first()?,
                // (a variant's field, `Some::0` of a pattern's binding (`if let Some(ref mut x) = t.o`))
                (Proj::Field(f), Ty::Struct(sid)) if f.contains("::") => {
                    let (v, name) = f.rsplit_once("::")?;
                    let def = &self.prog.structs[sid as usize];
                    def.variants.iter().find(|x| x.name == v)?.fields.iter().find(|x| x.0 == name)?.1
                }
                (Proj::Field(f), Ty::Struct(sid)) => self.prog.field(sid, f)?.0,
                _ => return None,
            };
        }
        Some(t)
    }

    /// t is u or holds u values (a struct's type arguments, an array's or a slice's elements, what a `Box` holds)
    fn ty_holds(&self, t: Ty, u: Ty, depth: u32) -> bool {
        if t == u {
            return true;
        }
        if depth > 6 {
            return false;
        }
        match t {
            Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.ty_holds(*i, u, depth + 1),
            // (by its type arguments; and a struct or enum of the program by its fields, which a lifetime parameter
            // alone does not show (`W<'a> { next: Option<&'a u8> }` holds an `Option<&u8>`))
            Ty::Struct(sid) => {
                let st = &self.prog.structs[sid as usize];
                if st.args.iter().any(|&a| self.ty_holds(a, u, depth + 1)) {
                    return true;
                }
                let base = self.prog.base_of(sid);
                let prelude = self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from);
                !prelude && (st.fields.iter().any(|f| self.ty_holds(f.1, u, depth + 1)) || st.variants.iter().any(|v| v.fields.iter().any(|f| self.ty_holds(f.1, u, depth + 1))))
            }
            _ => false,
        }
    }

    /// t holds u values, through references too (ty_holds, which does not follow them): a reference to a place that
    /// holds them, `Pin<&mut State>` of `State { error: Option<E> }`
    fn ty_reaches(&self, t: Ty, u: Ty, depth: u32, seen: &mut HashMap<u32, u32>) -> bool {
        if t == u {
            return true;
        }
        if depth > 6 {
            return false;
        }
        match t {
            Ty::Ref(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.ty_reaches(*i, u, depth + 1, seen),
            Ty::Struct(sid) => {
                // Many fields and variants lead to the same type. Revisiting
                // it at equal or greater depth can't reveal another path to u.
                // A shorter path still needs the full remaining depth budget.
                // Large enums can have hundreds of reachable node types.
                // Keep all of them so collisions never evict a visited subtree.
                let best = seen.entry(sid).or_insert(u32::MAX);
                if *best <= depth { return false; }
                *best = depth;
                let st = &self.prog.structs[sid as usize];
                if st.args.iter().any(|&a| self.ty_reaches(a, u, depth + 1, seen)) {
                    return true;
                }
                let base = self.prog.base_of(sid);
                let prelude = self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from);
                !prelude && (st.fields.iter().any(|f| self.ty_reaches(f.1, u, depth + 1, seen)) || st.variants.iter().any(|v| v.fields.iter().any(|f| self.ty_reaches(f.1, u, depth + 1, seen))))
            }
            _ => false,
        }
    }

    /// `f().0`, `x.borrow().1`, `v.clone()[0]`: a place in a temporary a call makes, through fields, indexes and derefs
    /// of what the temporary owns (a `Box`, a guard's or an `Rc`'s `Deref`, which borrow it), not through a reference
    /// it holds (`v.iter().next().unwrap().0` is a place of `v`'s): the temporary's expression
    pub(crate) fn temp_root<'e>(&self, e: &'e Expr) -> Option<&'e Expr> {
        let mut x = strip_paren(e);
        loop {
            let b = match x {
                Expr::Field(b, ..) | Expr::Index(b, ..) => &**b,
                Expr::Unary(op, b, _) if op == "*" => &**b,
                _ => return None,
            };
            if matches!(self.peek(b), Some(Ty::Ref(..) | Ty::Ptr(..)) | None) {
                return None;
            }
            let b = strip_paren(b);
            if made_temp(self.prog, b) {
                return Some(b);
            }
            x = b;
        }
    }

    /// The type of a field `b.f` as declared, through the `Box`es and `Deref`s of what b owns (not of a reference): the
    /// type before a coercion (peek gives what the field is coerced to). A prelude type's own fields are not seen from
    /// the program (`x.borrow().0` is of what the `Ref` derefs to)
    pub(crate) fn owned_field_ty(&self, e: &Expr) -> Option<Ty> {
        let Expr::Field(b, name, span) = strip_paren(e) else { return None };
        let mut t = self.peek(b)?;
        for _ in 0..4 {
            match t {
                Ty::Box(i) => t = *i,
                Ty::Struct(sid) => {
                    let base = self.prog.base_of(sid);
                    let prelude = self.prog.struct_item.get(base as usize).is_none_or(|&i| i >= self.prog.prelude_from);
                    let deref = self.prog.std_method(sid, "deref");
                    if !(prelude && deref.is_some()) {
                        if let Some((ft, _)) = self.prog.field(sid, name)
                            && (span.start == span.at || self.inaccessible_field_at(sid, name, span.at).is_none())
                        {
                            return Some(ft);
                        }
                    }
                    // (the impl's generic `Target`: of the struct's arguments)
                    match deref.map(|d| self.prog.sigs[d as usize].ret) {
                        Some(Ty::Ref(_, i)) => t = self.prog.subst(*i, &self.prog.structs[sid as usize].args),
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        None
    }

    /// `let b: &mut T = a;` (want `&T` too) with a place a of a `&mut`: the loan of `*a` b holds
    pub(crate) fn bk_reborrow_let(&mut self, a: &Expr, want: Ty) {
        let Ty::Ref(m, want_in) = want else { return };
        if !self.bk_on() {
            return;
        }
        let Some((mut p, Some(Ty::Ref(true, inner)))) = self.bk_place(a) else { return };
        p.proj.push(ref_deref(true));
        // (a deref coercion through what a points to (`let y: &i32 = x;` with `x: &mut &i32`, or a `Box`): the loan is
        // of what that points to (`**x`), which overwriting `*x` does not touch, as in rustc)
        // (not toward a trait object: `&mut &i32` as a `&dyn Debug` unsizes the `&i32` itself, which is borrowed)
        let mut t = *inner;
        for _ in 0..4 {
            if t == *want_in || matches!(want_in, Ty::Dyn(_)) {
                break;
            }
            match t {
                Ty::Ref(rm, i) => {
                    p.proj.push(ref_deref(rm));
                    t = *i;
                }
                Ty::Box(i) => {
                    p.proj.push(Proj::Deref(true));
                    t = *i;
                }
                _ => break,
            }
        }
        let sp = err_pos(a);
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp, at: sp, quiet: false, capture: false });
        self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
        self.bk.src(Src::Loan(ln));
    }

    /// `&e` of a temporary (not promoted to a static): a hidden local that goes out of scope at the end of the
    /// statement (unless the `let` extends it), so a loan of it still live then is an error (E0716)
    pub(crate) fn bk_temp_borrow(&mut self, e: &Expr, m: bool, t: Ty) {
        let key = e as *const Expr as usize;
        let ext = self.bk.extended.contains(&key);
        if !self.bk_on() || self.bk.level < 2 || !(ext || self.bk.direct.contains(&key)) {
            return;
        }
        // (a block, which has no position: its first statement's, usually on the line of its `{`)
        let sp = match err_pos(e) {
            s if s.line != 0 => s,
            s => match strip_paren(e) {
                Expr::Block(_, _, b) => match b.stmts.first() {
                    Some(crate::parse::Stmt::Let(.., p)) => *p,
                    Some(crate::parse::Stmt::Expr(x, _)) => err_pos(x),
                    _ => s,
                },
                _ => s,
            },
        };
        let depth = ext.then(|| self.scopes.len() - 1);
        let loan = self.bk_register_temp_loan(m, t, depth, sp);
        self.bk_use_temp_loan(key, loan);
    }

    /// Record the buffer of format_args!, before a branch if the let extends it.
    pub(crate) fn bk_format_args_loan(&mut self, e: &Expr, t: Ty, depth: Option<usize>) -> u32 {
        self.bk_register_temp_loan(false, t, depth, err_pos(e))
    }

    pub(crate) fn bk_use_temp_loan(&mut self, key: usize, loan: u32) {
        self.bk.loan_of.insert(key, loan);
        if !std::mem::take(&mut self.bk.no_loan_src) {
            self.bk.src(Src::Loan(loan));
        }
    }

    fn bk_register_temp_loan(&mut self, m: bool, t: Ty, depth: Option<usize>, sp: Sp) -> u32 {
        let id = self.bk.locals.len() as u32;
        let (copy, refs) = self.bk_ty(t);
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy, refs, mutable: Some(true), decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        let p = BPlace { local: id, proj: vec![] };
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp, at: sp, quiet: true, capture: false });
        self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
        // (extended by the `let`: it goes away with the block's locals)
        if let Some(depth) = depth {
            self.bk.scope_temps.push((depth, id));
        } else {
            self.bk.stmt_temps.push(id);
        }
        ln
    }

    /// `let _ = x;`: not a read of x (it may be moved out or borrowed), but rustc's fake read keeps x live there, so
    /// what x borrows must still be there (`let z = gimme(&{ .. }); let _ = z;` is E0716)
    pub(crate) fn bk_fake_read(&mut self, e: &Expr) {
        if !self.bk_on() {
            return;
        }
        let Some((p, _)) = self.bk_place(e) else { return };
        if self.bk.locals[p.local as usize].refs {
            self.bk_ev(Ev::Acc(BPlace { local: p.local, proj: vec![] }, Acc::Drop, err_pos(e)));
        }
    }

    /// The statements from `mark` on are over: their temporaries go out of scope
    pub(crate) fn bk_direct_pub(&self, e: &Expr, out: &mut Vec<Src>) {
        self.bk_direct(e, out)
    }

    /// A value that holds srcs is used here (a hidden local holds it and is read): a loan of one of them gone away
    /// by now is an error
    pub(crate) fn bk_hold_after(&mut self, srcs: Vec<Src>, sp: Sp) {
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: Ty::Unit, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, srcs.clone()));
        self.bk_ev(Ev::Keep(id, srcs));
        self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Read, sp));
        self.bk_ev(Ev::Dead(id, super::SP));
    }

    /// A block's value of type t that a statement discards, which holds what srcs borrow: a hidden local, dropped at
    /// the statement's end (bk_drop_held)
    pub(crate) fn bk_hold_value(&mut self, srcs: Vec<Src>, t: Ty) {
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy: false, refs: true, mutable: Some(true), decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, srcs));
        self.bk.discard_temps.push(id);
    }

    /// What e's value holds directly (bk_direct), and what the reference locals it reborrows through hold: the loan of
    /// `*s` that `s.as_str()`, `s.first()` or `&s[..]` makes with s: `&String` is rooted at s, not at what s points to,
    /// which a reborrow keeps borrowed as long as it is used (`let o = loop { let t = ..; let s = &t; break s.as_str();
    /// };` is E0597, and with `let s = &mut t;` `break s.as_mut_str()` too). (Not through the hidden receiver of a
    /// lowered `drain(..)` (`self.bindings.drain(..)`): its `&mut` borrow ends where the drain is collected, which the
    /// collecting call takes out of what it holds, not out of a block's value)
    pub(crate) fn bk_direct_through(&self, e: &Expr, out: &mut Vec<Src>) {
        let n0 = out.len();
        self.bk_direct(e, out);
        for k in n0..out.len() {
            let Src::Loan(l) = out[k] else { continue };
            let p = &self.bk.loans[l as usize].place;
            let local = &self.bk.locals[p.local as usize];
            let through = p.proj.iter().any(|x| matches!(x, Proj::Shr | Proj::Over))
                || p.proj.iter().any(|x| matches!(x, Proj::Deref(false))) && local.name != "__exr_drain_recv";
            if through && local.refs {
                let s = Src::Local(p.local);
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }

    /// The tail e of the block blk, whose value (of type t) may hold references: what it holds directly through the
    /// block's locals is kept in a hidden local, which lives with the enclosing block's locals and stands for the
    /// block's value after it (bk_direct): `let r = { let x = 1; let y = &x; y };` used after is E0597
    pub(crate) fn bk_block_value(&mut self, blk: &crate::parse::Block, e: &Expr, t: Ty) {
        if !self.bk_on() || self.bk.level < 2 || !self.bk_ty(t).1 {
            return;
        }
        let mut d = vec![];
        self.bk_direct_through(e, &mut d);
        if d.is_empty() && matches!(t, Ty::Struct(_)) {
            self.bk_adapted_block_local(e, t, &mut d);
        }
        if d.is_empty() {
            return;
        }
        let id = self.bk.locals.len() as u32;
        let (copy, refs) = self.bk_ty(t);
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy, refs, mutable: Some(true), decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, d));
        self.bk.block_val.insert(blk as *const crate::parse::Block as usize, id);
        self.bk.scope_temps.push((self.scopes.len().saturating_sub(2), id));
    }

    /// An adapter over a `&mut` of a local, a block's value: `let c = { let mut it = v.iter(); it.by_ref().take(2) };`
    /// holds the loan of `it` (E0597). The loans among the innermost frame's sources of a local whose type the
    /// adapter's `&mut` points to
    #[cold]
    fn bk_adapted_block_local(&self, e: &Expr, t: Ty, out: &mut Vec<Src>) {
        let Expr::MethodCall(recv, ..) = strip_paren(e) else { return };
        let Some(iterated) = self.bk_adapted_mut_iterator(t, 0) else { return };
        let mut root = &**recv;
        while let Expr::MethodCall(inner, ..) = strip_paren(root) {
            root = inner;
        }
        let root = match strip_paren(root) {
            Expr::Ref(true, place) => place,
            root => root,
        };
        let Some((place, _)) = self.bk_place(root) else { return };
        for &source in self.bk.frames.last().into_iter().flatten() {
            if let Src::Loan(id) = source
                && let loan = &self.bk.loans[id as usize].place
                && loan.local == place.local && loan.proj.is_empty() && self.bk.locals[loan.local as usize].ty == iterated
            {
                out.push(source);
            }
        }
    }

    /// A `match` or an `if let` (e, of type t if known) whose value may hold what a binding of an arm owns: a hidden
    /// local of the enclosing scope for the value (bk_branch_value), empty before the arms. None where the value is not
    /// used after it: a statement discards it (Bk::stmt_block), or the fn returns it (bk_ret at each arm)
    pub(crate) fn bk_branches(&mut self, e: &Expr, t: Option<Ty>) -> Option<u32> {
        let key = e as *const Expr as usize;
        if !self.bk_on() || self.bk.level < 2 || !self.user_code || self.bk.stmt_block == key || self.bk.tail == key {
            return None;
        }
        let t = t.or_else(|| self.peek(e)).filter(|&t| self.bk_ty(t).1)?;
        let id = self.bk.locals.len() as u32;
        let (copy, refs) = self.bk_ty(t);
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy, refs, mutable: Some(true), decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, vec![]));
        self.bk.block_val.insert(key, id);
        self.bk.scope_temps.push((self.scopes.len().saturating_sub(1), id));
        Some(id)
    }

    /// An arm's value, while the arm's bindings (the innermost scope) live: what it holds through them, or through a
    /// block's or an inner `match`'s value. `let a = match v { Some(s) => s.trim(), None => return };` is E0597
    pub(crate) fn bk_branch_value(&mut self, id: Option<u32>, value: &Expr) {
        let Some(id) = id else { return };
        let mut d = vec![];
        self.bk_direct_through(value, &mut d);
        self.bk_branch_holds(id, d);
    }

    /// As bk_branch_value, for the then block of an `if let`
    pub(crate) fn bk_branch_block_value(&mut self, id: Option<u32>, b: &crate::parse::Block) {
        let Some(id) = id else { return };
        let d = self.bk.block_val.get(&(b as *const crate::parse::Block as usize)).map(|&l| Src::Local(l)).into_iter().collect();
        self.bk_branch_holds(id, d);
    }

    fn bk_branch_holds(&mut self, id: u32, mut d: Vec<Src>) {
        let bound: Vec<u32> = self.scopes.last().into_iter().flatten().filter_map(|(_, l, _)| self.bk.by_loc.get(l).copied()).collect();
        d.retain(|s| match s {
            Src::Loan(l) => bound.contains(&self.bk.loans[*l as usize].place.local),
            Src::Local(l) => bound.contains(l) || self.bk.locals[*l as usize].name == TEMP,
        });
        if !d.is_empty() {
            self.bk_ev(Ev::Def(id, d));
        }
    }

    /// After the arms: the value is stored, or used
    pub(crate) fn bk_use_branches(&mut self, id: Option<u32>, sp: Sp) {
        if let Some(local) = id {
            self.bk_ev(Ev::Acc(BPlace { local, proj: vec![] }, Acc::Read, sp));
        }
    }

    /// The value of the expression e is that of a statement which discards it (Bk::stmt_block). A value whose `Drop` may
    /// use what it borrows is used where the statement drops it, so it is not taken as discarded
    pub(crate) fn bk_discard(&mut self, e: &Expr) {
        let e = super::strip_paren(e);
        if matches!(e, Expr::Loop(..) | Expr::Match(..) | Expr::If(..)) && self.bk_on() && self.peek(e).is_some_and(|t| self.dropck(t, 0)) {
            return;
        }
        match e {
            Expr::Block(_, _, b) | Expr::Loop(_, b) => self.bk.stmt_block = b as *const crate::parse::Block as usize,
            m @ (Expr::Match(..) | Expr::If(..)) => self.bk.stmt_block = m as *const Expr as usize,
            _ => {}
        }
    }

    /// A `break e` out of the loop or labeled block whose exit is brk and whose scopes start at depth: what e
    /// borrows directly is held by a hidden local of the enclosing scope until the value is stored (Bk::brk_vals)
    pub(crate) fn bk_break_value(&mut self, brk: Block, depth: usize, e: &Expr, t: Ty) {
        if !self.bk_on() || self.bk.level < 2 || !self.bk_ty(t).1 {
            return;
        }
        let mut d = vec![];
        self.bk_direct_through(e, &mut d);
        if d.is_empty() {
            return;
        }
        let id = self.bk.locals.len() as u32;
        let (copy, refs) = self.bk_ty(t);
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy, refs, mutable: Some(true), decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, d));
        self.bk.brk_vals.push((brk, id));
        self.bk.scope_temps.push((depth.saturating_sub(1), id));
    }

    /// After the loop or labeled block whose exit is brk (its body block at key): its value is stored unless a
    /// statement discards it (Bk::stmt_block), which reads the values of its `break`s (bk_break_value)
    pub(crate) fn bk_use_breaks(&mut self, brk: Block, key: usize, sp: Sp) {
        if !self.bk_on() || !self.bk.brk_vals.iter().any(|x| x.0 == brk) {
            return;
        }
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.bk.brk_vals).into_iter().partition(|x| x.0 == brk);
        self.bk.brk_vals = rest;
        if self.bk.stmt_block == key {
            return;
        }
        for (_, local) in mine {
            self.bk_ev(Ev::Acc(BPlace { local, proj: vec![] }, Acc::Read, sp));
            // These locals only keep the value alive through the exit. A
            // later iteration can reach this exit through a different break.
            self.bk_ev(Ev::Def(local, vec![]));
        }
    }

    /// A temporary of type t that holds what srcs borrow and whose drop may use it: a hidden local of the statement,
    /// dropped at its end (bk_temps_end), so the loans live until then. Returns the local (a call that takes the
    /// temporary by value ends what it holds there)
    pub(crate) fn bk_drop_temp(&mut self, t: Ty, srcs: Vec<Src>) -> u32 {
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy: false, refs: true, mutable: Some(true), decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, srcs));
        self.bk.stmt_temps.push(id);
        self.bk.drop_temps.push(id);
        id
    }

    pub(crate) fn bk_drop_held(&mut self, ts: &[u32], sp: Sp) {
        for &id in ts {
            self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Drop, sp));
            self.bk_ev(Ev::Dead(id, super::SP));
        }
    }

    pub(crate) fn bk_temps_end(&mut self, mark: usize) {
        if self.bk.stmt_temps.len() <= mark {
            return;
        }
        let ts: Vec<u32> = self.bk.stmt_temps.drain(mark..).collect();
        for t in ts {
            self.bk_end_statement_temp(t, super::SP);
        }
    }

    fn bk_end_statement_temp(&mut self, local: u32, sp: Sp) {
        if self.bk.drop_temps.contains(&local) {
            self.bk_ev(Ev::Acc(BPlace { local, proj: vec![] }, Acc::Drop, sp));
        }
        self.bk_ev(Ev::Dead(local, sp));
    }

    /// Before a `for` loop's pattern is bound to an item: when it binds by `ref` (`for ref x in 0..3`), the item is a
    /// temporary of the iteration its `ref` bindings borrow (E0716 when such a borrow is used after the iteration).
    /// Returns what to restore (bk_for_item_end)
    pub(crate) fn bk_for_item_begin(&mut self, f: &Expr, t: Ty) -> Option<(Option<u32>, Option<Vec<Src>>, Option<BPlace>, Option<(BPlace, Sp)>)> {
        let Expr::For(_, fpat, it, _) = f else { return None };
        if !self.bk_on() || self.bk.level < 2 || !pat_binds_ref(fpat) {
            return None;
        }
        // (an item that holds references holds what the loop's items do (bk_for_item_srcs): a binding's `*x` copies
        // that out (bk_copy_out_of))
        let refs = self.bk_ty(t).1;
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy: true, refs, mutable: Some(true), decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        if let (true, Some(srcs)) = (refs, self.bk.bind_srcs.clone().filter(|s| !s.is_empty())) {
            self.bk_ev(Ev::Def(id, srcs));
        }
        let place = BPlace { local: id, proj: vec![] };
        // (an array literal has no position of its own: its first element's)
        let at = |e: &Expr| Some(err_pos(e)).filter(|s| s.line != 0).unwrap_or_else(|| super::expr_start(e));
        let sp = match (at(it), strip_paren(it)) {
            (s, Expr::Array(xs)) if s.line == 0 && !xs.is_empty() => at(&xs[0]),
            (s, _) => s,
        };
        let saved = (Some(id), self.bk.bind_srcs.clone(), self.bk.pat_path.replace(place.clone()), self.bk.scrut_place.replace((place, sp)));
        Some(saved)
    }

    /// Before a `for` loop's pattern is bound to an item of type t: when t holds references, its bindings hold what the
    /// loop's items do (Bk::for_items). Returns the bind_srcs to restore
    pub(crate) fn bk_for_item_srcs(&mut self, t: Ty) -> Option<Vec<Src>> {
        let saved = self.bk.bind_srcs.clone();
        if self.bk_on() && self.bk_ty(t).1 {
            if let Some(it) = self.bk.for_items.last().filter(|it| !it.is_empty()).cloned() {
                self.bk.bind_srcs = Some(it);
            }
        }
        saved
    }

    /// After the pattern is bound (bk_for_item_begin): the item's temporary, to end with the iteration
    pub(crate) fn bk_for_item_end(&mut self, saved: Option<(Option<u32>, Option<Vec<Src>>, Option<BPlace>, Option<(BPlace, Sp)>)>) -> Option<u32> {
        let (id, srcs, path, scrut) = saved?;
        self.bk.bind_srcs = srcs;
        self.bk.pat_path = path;
        self.bk.scrut_place = scrut;
        // (gone with the body's scope: at the end of the iteration, and on a `break` / `continue` out of it
        // (bk_dead_scope, bk_dead_exit))
        if let Some(id) = id {
            self.bk.scope_temps.push((self.scopes.len().saturating_sub(1), id));
        }
        id
    }

    /// The end of a loop's iteration: the temporaries of the statement made since mark (a `while let` scrutinee's that
    /// its `ref` bindings borrow, the body's tail's) go away, as a loop's body is a terminating scope (E0716 for
    /// `while let Some(ref x) = it.next() { v.push(x); }` when v is used after). They are left out of what ends at
    /// the enclosing statement
    pub(crate) fn bk_iteration_end(&mut self, mark: usize) {
        self.bk_temps_end(mark);
    }

    /// The temporaries of a block's tail that a method is called on (`D(&_t1).end()`) live until the end of the
    /// enclosing statement, after the block's locals (edition 2021). One whose `Drop` may see what it borrows uses
    /// its loans when it is dropped there: a loan of one of the block's locals is then E0597 at the local
    /// Before a block's tail is lowered: its method calls' receivers that are temporaries, whose values Cx::expr
    /// collects (Bk::watch). Returns them, for bk_unwatch
    pub(crate) fn bk_watch_tail(&mut self, e: &Expr) -> (Vec<usize>, usize) {
        let mut added = vec![];
        // (the position watches of the enclosing tails stay: a block in an argument of a watched call has its own)
        let mark = self.bk.watch_at.len();
        if !self.bk_on() || self.bk.level < 2 || !self.user_code {
            return (added, mark);
        }
        let mut temps = vec![];
        tail_temps(e, &mut temps, 0);
        for (recv, r) in temps {
            for a in [recv as *const Expr as usize, r as *const Expr as usize] {
                if self.bk.watch.insert(a) {
                    added.push(a);
                }
            }
            if matches!(r, Expr::MethodCall(..)) && err_pos(r).line != 0 {
                self.bk.watch_at.push((err_pos(r), vec![]));
            }
        }
        (added, mark)
    }

    pub(crate) fn bk_unwatch(&mut self, (added, mark): &(Vec<usize>, usize)) {
        for a in added {
            self.bk.watch.remove(a);
            self.bk.watched.remove(a);
            self.bk.consumed_temps.remove(a);
        }
        self.bk.watch_at.truncate(*mark);
    }

    pub(crate) fn bk_consume_tail_receiver(&mut self, recv: &Expr) {
        let site = recv as *const Expr as usize;
        if self.bk.watch.contains(&site) {
            self.bk.consumed_temps.insert(site);
        }
    }

    pub(crate) fn bk_tail_drop_temps(&mut self, e: &Expr) {
        if !self.bk_on() || self.bk.level < 2 || !self.user_code {
            return;
        }
        let mut temps = vec![];
        tail_temps(e, &mut temps, 0);
        for (recv, r) in temps {
            if self.bk.consumed_temps.contains(&(recv as *const Expr as usize)) {
                continue;
            }
            let Some(t) = self.peek(r) else { continue };
            if !self.dropck(t, 0) {
                continue;
            }
            // (what its value holds, as lowering it collected (`id(rows)`, `rows.wrap()`: what rows held), else as the
            // syntax tells)
            let mut srcs = vec![];
            self.bk_direct(r, &mut srcs);
            for a in [recv as *const Expr as usize, r as *const Expr as usize] {
                if let Some(s) = self.bk.watched.get(&a) {
                    for x in s {
                        if !srcs.contains(x) {
                            srcs.push(*x);
                        }
                    }
                }
            }
            let at = err_pos(r);
            if let Some((_, s)) = self.bk.watch_at.iter().find(|w| w.0 == at && at.line != 0) {
                for x in s {
                    if !srcs.contains(x) {
                        srcs.push(*x);
                    }
                }
            }
            if !srcs.is_empty() {
                let id = self.bk.locals.len() as u32;
                self.bk.locals.push(Local { name: TEMP.to_string(), ty: t, copy: false, refs: true, mutable: Some(true), decl: super::SP, via_ref: false });
                self.bk_ev(Ev::Bind(id, true));
                self.bk_ev(Ev::Def(id, srcs));
                self.bk.drop_temps.push(id);
                self.bk.stmt_temps.push(id);
            }
        }
    }

    /// The places in a value of type t of the values whose type implements `Drop` (a user's), through boxes and the
    /// fields of the program's structs and tuples (not into such a value: its own drop covers its fields)
    fn drop_paths(&self, t: Ty, at: &mut Vec<Proj>, out: &mut Vec<Vec<Proj>>, depth: u32) {
        if depth > 4 || out.len() >= 8 {
            return;
        }
        match t {
            Ty::Box(i) => {
                at.push(Proj::Deref(true));
                self.drop_paths(*i, at, out, depth + 1);
                at.pop();
            }
            Ty::Struct(sid) if self.user_drop_name(sid).is_some() => out.push(at.clone()),
            Ty::Struct(sid) => {
                let base = self.prog.base_of(sid);
                let user = self.prog.struct_item.get(base as usize).is_some_and(|&i| i < self.prog.prelude_from);
                let sd = &self.prog.structs[sid as usize];
                if !(user || self.prog.is_tuple(sid)) || !sd.variants.is_empty() || self.prog.closure_of_struct.contains_key(&base) {
                    return;
                }
                for (n, ft, _) in &sd.fields {
                    at.push(Proj::Field(n.clone()));
                    self.drop_paths(*ft, at, out, depth + 1);
                    at.pop();
                }
            }
            _ => {}
        }
    }

    /// The event for the receiver (a `&mut self` borrow is two-phase: the caller records it after the arguments)
    pub(crate) fn bk_recv_ev(&mut self, recv: &Expr, recv_ty: Ty, flows: bool) -> Option<Ev> {
        self.bk.recv_through_shared = None;
        let found = self.bk_place(recv).or_else(|| {
            // Accessing a target field through DerefMut borrows the whole
            // wrapper. The field is not a disjoint projection of it.
            let Expr::Field(base, name, _) = strip_paren(recv) else { return None };
            if !matches!(recv_ty, Ty::Ref(true, _)) { return None; }
            let (place, ty) = self.bk_place(base)?;
            let Ty::Struct(id) = self.strip_refs(ty?) else { return None };
            if self.prog.field(id, name).is_some() || self.prog.std_method(id, "deref_mut").is_none() {
                return None;
            }
            Some((place, ty))
        });
        let Some((mut p, t)) = found else {
            if let Ty::Ref(true, target) = recv_ty {
                self.bk_mut_rvalue(recv, Some(*target), false, expr_start(recv));
            }
            return None;
        };
        // (`guard.y.push(1)` with `y` behind an `Rc` the guard gives)
        if let Ty::Ref(true, target) = recv_ty
            && matches!(strip_paren(recv), Expr::Field(..)) && self.bk_place(recv).is_none()
        {
            self.bk_mut_rvalue(recv, Some(*target), false, expr_start(recv));
        }
        let sp = err_pos(recv);
        match recv_ty {
            Ty::Ref(m, target) => {
                let mut t = t;
                loop {
                    match t {
                        // (Self a reference, `z.use_mut()` with `z: &mut &str` of `impl<T> Fake for T`: the reborrow
                        // is of `*z`, the `&str`, not of the str behind it)
                        Some(r @ Ty::Ref(..)) if r == *target => break,
                        Some(Ty::Ref(rm, i)) => {
                            p.proj.push(ref_deref(rm));
                            t = Some(*i);
                        }
                        Some(Ty::Box(i)) if t != Some(*target) => {
                            p.proj.push(Proj::Deref(true));
                            t = Some(*i);
                        }
                        _ => break,
                    }
                }
                let ln = self.bk.loans.len() as u32;
                let from = self.loan_start(recv, &p, m, sp);
                self.bk.loans.push(Loan { place: p.clone(), mutable: m, sp: from, at: sp, quiet: false, capture: false });
                let l = p.local;
                // (a receiver behind the shared reference a struct's Deref gives, `type Target = &'a Unit<R>`: gimli's
                // `read_unit.entries_raw(None)` of a `read_unit: UnitRef<'a, R>`, whose `&Unit` is of what the struct
                // holds, not a borrow of it, as rustc's reborrow through a shared reference. Asked only where the loan
                // flows and the method is not the struct's own: a Deref target is looked up for neither)
                let behind_shared = flows && !m && matches!(t, Some(Ty::Struct(sid)) if *target != Ty::Struct(sid) && self.deref_target(sid)
                    .is_some_and(|d| matches!(d, Ty::Ref(false, _)) && self.strip_refs(d) == *target));
                if flows && !behind_shared {
                    self.bk.src(Src::Loan(ln));
                }
                if self.bk.locals[l as usize].refs {
                    // (a receiver reached through the shared reference a reference points to, `option.get()` with
                    // `option: &mut &M` (schemars' `for option in &mut options { *option = d }`): what that shared
                    // reference holds, not the loan the outer one is, as bk_borrow's `&**s`)
                    match (self.bk.locals[l as usize].ty, p.proj.first(), p.proj.get(1)) {
                        (Ty::Ref(_, u @ Ty::Ref(false, _)), Some(Proj::Deref(_) | Proj::Shr), Some(Proj::Deref(_) | Proj::Shr)) if self.bk.level >= 2 && !m => {
                            let c = self.bk_copy_out_of(l, *u);
                            self.bk.src(Src::Local(c));
                            self.bk.recv_through_shared = Some((l, c));
                        }
                        _ => self.bk.src(Src::Local(l)),
                    }
                }
                Some(Ev::Acc(p, Acc::Borrow(ln), sp))
            }
            _ => {
                // (the value of a box, `b.into_iter()` with `b: Box<Vec<T>>`: it moves out of `*b`)
                let mut t = t;
                while let Some(boxed @ Ty::Box(i)) = t && boxed != recv_ty {
                    p.proj.push(Proj::Deref(true));
                    t = Some(*i);
                }
                if t.is_some_and(|t| !matches!(t, Ty::Ref(..) | Ty::Box(_))) && !self.bk_ty(recv_ty).0 {
                    return Some(Ev::Acc(p, Acc::Move, sp));
                }
                None
            }
        }
    }

    /// The borrow that built a temporary receiver can end with the call when it reaches
    /// a region of that receiver but no region of the result.
    pub(crate) fn bk_unused_temporary_receiver_loan(&self, recv: &Expr, call: &Expr, id: u32) -> Option<u32> {
        if !self.rg.on || self.rg.rerun || self.rg.closure.is_some() {
            return None;
        }
        let recv = strip_paren(recv);
        if !matches!(recv, Expr::MethodCall(..)) {
            return None;
        }
        let key = recv as *const Expr as usize;
        let &loan = self.bk.recv_loans.get(&key)?;
        let receiver = &self.rg.calls.get(&key)?.1;
        let result = &self.rg.calls.get(&(call as *const Expr as usize))?.1;
        let sig = &self.prog.sigs[id as usize];
        if receiver.is_empty() || result.is_empty() || sig.is_generic()
            || !matches!(sig.params.as_slice(), [Ty::Ref(..)])
            || !self.prog.item_of[id as usize].is_some_and(|item| item < self.prog.prelude_from)
            || sig.regions.as_ref()?.slots.last()?.iter().any(|&code| code > crate::types::R_ELIDED_ADT)
        {
            return None;
        }
        let reborrow = |key: usize| {
            let key = key | super::regionck::RECV_KEY;
            self.rg.reborrows.iter().rev().find(|&&(k, _)| k == key).map(|&(_, region)| region)
        };
        let flow_without_result = |region: u32| {
            let mut reached = vec![region];
            let mut i = 0;
            while let Some(&r) = reached.get(i) {
                if r == super::regionck::STATIC || result.contains(&r) {
                    return None;
                }
                for next in self.rg.edges.iter().filter(|edge| edge.0 == r).map(|edge| edge.1)
                    .chain(self.rg.known.iter().filter(|edge| edge.0 == r).map(|edge| edge.1))
                {
                    if !reached.contains(&next) {
                        if reached.len() == 64 {
                            return None;
                        }
                        reached.push(next);
                    }
                }
                i += 1;
            }
            Some(reached)
        };
        let reached = flow_without_result(reborrow(key)?)?;
        // Dropping the temporary at the statement also requires that the result
        // cannot refer to the temporary itself through the outer call's autoref.
        flow_without_result(reborrow(call as *const Expr as usize)?)?;
        receiver.iter().any(|r| reached.contains(r)).then_some(loan)
    }

    pub(crate) fn bk_exclude_call_result_loans(&mut self, e: &Expr, recv_mark: (usize, usize), loans: Vec<u32>) {
        if let Some(frame) = recv_mark.0.checked_sub(1).and_then(|i| self.bk.frames.get_mut(i))
            && frame.len() > recv_mark.1
        {
            let mut index = 0;
            frame.retain(|source| {
                let keep = index < recv_mark.1 || !matches!(source, Src::Loan(loan) if loans.contains(loan));
                index += 1;
                keep
            });
        }
        self.bk.call_result_excluded_loans.insert(e as *const Expr as usize, loans);
    }

    /// A `&self` / `&mut self` method whose result's type names no lifetime (`fn poll_recv(&self, cx: &mut
    /// Context<'_>) -> Poll<Result<T, RecvError>>`): the result can hold what the receiver points to (of the type
    /// parameters both name), never the receiver's own borrow
    pub(crate) fn bk_ret_names_no_region(&self, id: u32) -> bool {
        let sig = &self.prog.sigs[id as usize];
        if !sig.has_self || !matches!(sig.params.first(), Some(Ty::Ref(..))) || sig.ret_from & crate::types::OPAQUE_FROM != 0 {
            return false;
        }
        if matches!(sig.ret, Ty::Ref(..) | Ty::Dyn(_)) {
            return false;
        }
        // (the prelude writes no lifetimes, so its guards (`RefCell::borrow`'s `Ref<T>`) name none either: only a
        // result of its type parameters, `Option::take`'s `Option<T>` or `Vec::pop`'s, and no struct of its own)
        let user = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from);
        if !user {
            return self.of_params_only(sig.ret);
        }
        // (no written regions: a result of the type parameters only, `Poll<Result<T, E>>`)
        let Some(rs) = sig.regions.as_deref() else { return self.of_params(sig.ret) };
        rs.slots.len() == sig.params.len() + 1
            && rs.slots.last().is_some_and(|ret| ret.iter().all(|&c| c == crate::types::R_STATIC))
    }

    /// A program's own `&self` / `&mut self` method whose result is of type parameters that nothing in its signature
    /// ties to the self type: `fn num<'any, V: Visitor<'any>>(&mut self, v: V) -> Result<V::Value, Error>` of an
    /// `impl<'de, R: Read<'de>> Deserializer<R>` (serde_json). What self points to holds does not reach the result,
    /// as it does with `V: Visitor<'de>`, whose `Value` can hold what R reads. (not a trait's method: the trait's
    /// parameters are tied to Self)
    #[cold]
    #[inline(never)]
    pub(crate) fn bk_ret_apart_from_self(&self, id: u32) -> bool {
        // (nothing in the type but its parameters and what they project can hold a reference)
        fn of_params(prog: &Program, t: Ty, depth: u32) -> bool {
            match t {
                _ if depth > 16 => false,
                Ty::Param(_) => true,
                Ty::Assoc(a) => matches!(a.base, Ty::Param(_)) && !a.name.contains("#targs"),
                Ty::Box(i) | Ty::Array(i, _) => of_params(prog, *i, depth + 1),
                Ty::Struct(s) if !is_view(prog, s) && !prog.closure_of_struct.contains_key(&prog.base_of(s))
                    && crate::program::adt_region_count(prog, prog.base_of(s)) == 0 =>
                {
                    prog.structs[s as usize].args.iter().all(|&a| of_params(prog, a, depth + 1))
                }
                t => !has_refs(prog, t, 0),
            }
        }
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        if !prog.has_param(sig.ret) || !of_params(prog, sig.ret, 0) {
            return false;
        }
        if !sig.has_self || sig.trait_of.is_some() || sig.impl_trait.is_some() || sig.ret_from & crate::types::OPAQUE_FROM != 0
            || !prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from)
            || prog.fn_preds.get(&id).is_some_and(|p| !p.is_empty())
            // (an elided lifetime is the receiver's: that of `(Cow<'_, str>, T)`, which the prelude's type does not show)
            || sig.ret_from & (1 << 63 | 1) == 1 << 63 | 1
        {
            return false;
        }
        self.names_apart_from_self(sig, sig.ret, &[])
    }

    /// The method id of a trait of the program's (a declaration's or a blanket impl's) ties its result by nothing to
    /// what the type that implements it holds, nor to the borrow of `self`: `fn cut<'t>(&self, t: &'t str) -> &'t str`.
    /// What the trait itself is parameterized over may be in that type
    #[cold]
    #[inline(never)]
    pub(crate) fn trait_ret_apart_from_self(&self, id: u32) -> bool {
        use crate::types::{OPAQUE_FROM, R_ELIDED, R_ELIDED_ADT, R_STATIC};
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let by_ref = match sig.params.first() {
            Some(Ty::Ref(_, Ty::Param(_))) => true,
            Some(Ty::Param(_)) => false,
            _ => return false,
        };
        if !sig.has_self || sig.ret_from & (1 << 63 | OPAQUE_FROM | 1) != 1 << 63 || prog.fn_preds.get(&id).is_some_and(|p| !p.is_empty()) {
            return false;
        }
        let of_trait = sig.trait_of.as_deref().and_then(|t| prog.trait_ngen.get(t)).map_or(0, |&n| n as usize);
        let mut outer: Vec<&str> = sig.generics.iter().take(of_trait).map(|g| g.0.as_str()).collect();
        // (its own region is one that nothing names, and elision doesn't give it to the result; with no lifetime written
        // every one is elided)
        if let Some(rs) = sig.regions.as_deref() {
            let known = |&c: &u8| c <= R_STATIC || c == R_ELIDED || c == R_ELIDED_ADT && self.no_lifetimes(sig.ret, 0);
            if rs.slots.len() != sig.params.len() + 1 || !rs.ret_proj.is_empty() || by_ref && rs.slots[0] != [R_ELIDED]
                || !rs.slots.last().is_some_and(|r| r.iter().all(known))
            {
                return false;
            }
            outer.extend(rs.lts.iter().take(rs.outer as usize).map(String::as_str));
        }
        self.names_apart_from_self(sig, sig.ret, &outer)
    }

    /// Nothing in the signature sig ties a parameter or a lifetime that its result of type ret names to the self type,
    /// nor to one of outer
    fn names_apart_from_self(&self, sig: &crate::program::FnSig, ret: Ty, outer: &[&str]) -> bool {
        let prog = self.prog;
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'';
        let regions = sig.regions.as_deref();
        // (the names two of which something relates: a bound's with its parameter, those of one parameter's type)
        let mut ties: Vec<Vec<&str>> = vec![];
        for (name, bounds) in &sig.generics {
            let mut tie = vec![name.as_str()];
            tie.extend(bounds.iter().flat_map(|b| b.split(|c: char| !word(c))).filter(|w| {
                *w != "'static" && *w != "'_" && (w.starts_with('\'') || *w == "Self" || sig.generics.iter().any(|g| g.0 == *w))
            }));
            ties.push(tie);
        }
        // (a lifetime in a bound and none known of the signature: not told whose it is)
        if regions.is_none() && ties.iter().flatten().any(|w| w.starts_with('\'')) {
            return false;
        }
        let of_type = |t: Ty, slots: Option<&Vec<u8>>| -> Vec<&str> {
            let params = sig.generics.iter().enumerate().filter(|(k, _)| prog.names_param(t, *k as u8)).map(|(_, g)| g.0.as_str());
            let lifetimes = slots.into_iter().flatten().filter_map(|&c| regions?.lts.get(c as usize).map(String::as_str));
            params.chain(lifetimes).collect()
        };
        for (i, &t) in sig.params.iter().enumerate() {
            ties.push(of_type(t, regions.and_then(|r| r.slots.get(i))));
        }
        let mut reached = vec!["Self"];
        reached.extend(outer);
        reached.extend(ties[sig.generics.len()].iter());
        if let Some(r) = regions {
            let name = |c: u8| r.lts.get(c as usize).map(String::as_str);
            reached.extend(r.self_slots.iter().filter_map(|&c| name(c)));
            ties.extend(r.outlives.iter().chain(r.derived.iter().map(|d| (d.1, d.2)).collect::<Vec<_>>().iter())
                .map(|&(a, b)| [a, b].into_iter().filter_map(name).collect()));
            ties.extend(r.ty_outlives.iter().map(|(t, c)| (t, *c)).chain(r.derived_ty.iter().map(|d| (&d.1, d.2)))
                .map(|(t, c)| std::iter::once(t.as_str()).chain(name(c)).collect()));
        }
        loop {
            let n = reached.len();
            for tie in &ties {
                if tie.iter().any(|w| reached.contains(w)) {
                    for &w in tie {
                        if !reached.contains(&w) {
                            reached.push(w);
                        }
                    }
                }
            }
            if reached.len() == n {
                break;
            }
        }
        let result = of_type(ret, regions.and_then(|r| r.slots.last()));
        !result.is_empty() && !result.iter().any(|w| reached.contains(w))
    }

    /// of_params with no struct but `Poll` / `Option` / `Result` (nor a raw pointer): a prelude struct may hold a
    /// borrow its type does not show
    fn of_params_only(&self, t: Ty) -> bool {
        match t {
            Ty::Param(_) => true,
            Ty::Assoc(a) => matches!(a.base, Ty::Param(_)),
            Ty::Struct(s) if matches!(self.std_struct_name(s), "Poll" | "Option" | "Result") => {
                self.prog.structs[s as usize].args.iter().all(|&a| self.of_params_only(a))
            }
            Ty::Struct(_) | Ty::Ptr(..) | Ty::Box(_) | Ty::Array(..) | Ty::Slice(_) | Ty::Fn(_) => false,
            t => !has_refs(self.prog, t, 0),
        }
    }

    /// A type that holds references only through type parameters: a parameter, a parameter's associated type,
    /// `Poll` / `Option` / `Result` of those, or a type that holds none
    pub(crate) fn of_params(&self, t: Ty) -> bool {
        match t {
            Ty::Param(_) => true,
            Ty::Assoc(a) => matches!(a.base, Ty::Param(_)),
            Ty::Struct(s) if matches!(self.std_struct_name(s), "Poll" | "Option" | "Result") => {
                self.prog.structs[s as usize].args.iter().all(|&a| self.of_params(a))
            }
            t => !has_refs(self.prog, t, 0),
        }
    }

    // A projected input is invariant in its lifetime arguments. Ordinary
    // shared reference inputs are contravariant and may be shortened away.
    pub(crate) fn bk_borrowing_fn_ptr(&self, e: &Expr, t: Ty) -> bool {
        if !matches!(t, Ty::Fn(_)) { return false; }
        match strip_paren(e) {
            Expr::Call(f, _) => self.callee(f).is_some_and(|(_, sig)| {
                matches!(sig.ret, Ty::Fn(ft) if ft.params.iter().any(|p| matches!(p, Ty::Assoc(_))))
                    && sig.ret_from & !(1 << 63) != 0
            }),
            Expr::Path(None, p) => super::ident_of(p).and_then(|n| self.bk_local_of(n))
                .is_some_and(|id| self.bk.locals[id as usize].refs),
            _ => false,
        }
    }

    /// Whether init calls a function whose `impl Trait` result may borrow from some argument.
    pub(crate) fn bk_opaque_call(&self, init: &Expr) -> bool {
        self.bk_borrowing_opaque_call(init).is_some()
    }

    fn bk_borrowing_opaque_call(&self, init: &Expr) -> Option<u32> {
        // (also the call a block ends with: `let it = { let k = 0u8; f(&k) };`)
        let mut e = strip_paren(init);
        for _ in 0..8 {
            match e {
                Expr::Block(None, false, b) => match block_tail(b) {
                    Some(t) => e = strip_paren(t),
                    None => return None,
                },
                _ => break,
            }
        }
        if let Expr::MethodCall(..) = e {
            let address = e as *const Expr as usize;
            return self.bk.opaque_mcalls.iter().find(|&&(at, _)| at == address).map(|&(_, id)| id);
        }
        let Expr::Call(f, _) = e else { return None };
        let (id, sig) = self.callee(f)?;
        (self.bk_opaque_mask(id, sig.ret_from)? & !(1 << 63) != 0).then_some(id)
    }

    /// Decode a result `impl Trait`'s capture mask using the defining function's edition.
    pub(crate) fn bk_opaque_mask(&self, id: u32, rf: u64) -> Option<u64> {
        if rf >> 63 & 1 == 1 || rf & crate::types::OPAQUE_FROM == 0 {
            return None;
        }
        let m = if self.prog.edition_of_fn(id) >= 2024 { rf & ((1 << 31) - 1) } else { rf >> 31 & ((1 << 31) - 1) };
        Some(1 << 63 | m)
    }

    /// The output (of type out) of the future a call of the program's id gives (an `async fn`'s `__AsyncFut<T>`), once
    /// awaited, borrows from its argument i: as the result of a fn returning T would (ret_from's rules), from the
    /// region signature, whose result slots are T's after `__AsyncFut`'s own (none). A lifetime the output names is
    /// the argument's when the argument is a reference of that lifetime; an elided one is `&self`'s, else the one
    /// argument's that has lifetimes, when it is a reference (`async fn new(_: &'a i32) -> Self` of `impl<'a> Foo<'a>`
    /// borrows its argument: async-await/feature-self-return-type.rs). Not known: no
    pub(crate) fn bk_await_from(&self, id: u32, i: usize, out: Ty) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT, R_STATIC};
        let sig = &self.prog.sigs[id as usize];
        let user = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|it| it < self.prog.prelude_from);
        if !user || !matches!(sig.ret, Ty::Struct(s) if self.prog.is_async_fut(s)) || !matches!(sig.params.get(i), Some(Ty::Ref(..))) || !has_refs(self.prog, out, 0) {
            return false;
        }
        let recv_ref = sig.has_self && matches!(sig.params.first(), Some(Ty::Ref(..)));
        let Some(r) = sig.regions.as_deref() else {
            // (no lifetime named: only an elided one, of a reference result)
            return matches!(out, Ty::Ref(..)) && if recv_ref { i == 0 } else { sig.params.iter().filter(|&&t| has_refs(self.prog, t, 0)).count() == 1 };
        };
        let (Some(slots), Some(ret)) = (r.slots.get(i), r.slots.last()) else { return false };
        if r.slots.len() != sig.params.len() + 1 {
            return false;
        }
        let ret = ret.strip_prefix(&[R_ELIDED_ADT]).unwrap_or(ret);
        let named = ret.iter().any(|&c| c < R_STATIC && slots.first() == Some(&c));
        let elided = ret.contains(&R_ELIDED) && if recv_ref {
            i == 0
        } else {
            let with: Vec<usize> = (0..sig.params.len()).filter(|&j| r.slots[j].iter().any(|&c| c < R_STATIC || c == R_ELIDED)).collect();
            with == [i]
        };
        named || elided
    }

    /// A receiver bound fixes the method's associated result for every
    /// lifetime of its borrowed argument. Only the argument's contents
    /// can flow to that result, independently of its outer borrow.
    #[cold]
    pub(crate) fn bk_hrtb_argument_apart(&self, id: u32) -> Option<()> {
        use crate::parse::{Bound, GArg, ItemKind, Ty as PTy};
        use crate::program::PathTail;
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let trait_name = sig.impl_trait.as_deref().or(sig.trait_of.as_deref())?;
        if prog.trait_parameters(trait_name).len() != 1 || self.bound_call == 0 {
            return None;
        }
        let Expr::MethodCall(receiver, method, ..) = (unsafe { &*(self.bound_call as *const Expr) }) else {
            return None;
        };
        let Ty::Param(receiver_index) = self.strip_refs(self.gen_ty(receiver, 0)?) else {
            return None;
        };
        let root = &prog.sigs[self.root as usize];
        let (_, bounds) = root.generics.get(receiver_index as usize)?;
        let mut candidates = bounds.iter().filter(|bound| {
            bound.split('<').next().is_some_and(|name| name.trim() == trait_name)
        });
        let bound = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        let parsed = crate::parse::parse_file(&format!("type __Bound = impl {bound};")).ok()?;
        let ItemKind::Type(_, _, _, Some(PTy::Impl(bounds))) = &parsed.items.first()?.kind else { return None };
        let [Bound::Trait(false, path)] = bounds.as_slice() else { return None };
        let [GArg::Ty(PTy::Ref(Some(lifetime), false, _)), GArg::Bind(member, PTy::Path(None, output))]
            = path.segs.last()?.args.as_slice() else { return None };
        if lifetime == "'static" || lifetime == "'_"
            || root.regions.as_deref().is_some_and(|regions| regions.lts.contains(lifetime))
            || output.global || output.segs.len() != 1 || !output.segs[0].args.is_empty()
            || !root.generics.iter().any(|(name, _)| *name == output.segs[0].name)
        {
            return None;
        }
        let declaration = prog.traits.get(trait_name)?.iter().find(|&&id| {
            prog.names[id as usize].path_tail() == Some(method.as_str())
        })?;
        let declaration = &prog.sigs[*declaration as usize];
        if !matches!(declaration.params.as_slice(), [Ty::Ref(_, Ty::Param(0)), Ty::Param(1)]) {
            return None;
        }
        let Ty::Assoc(projection) = declaration.ret else { return None };
        let (projected, _) = crate::ast_types::split_trait_assoc(&projection.name);
        if projection.base == Ty::Param(0) && projected == member {
            return Some(());
        }
        // Trait arguments can also be retained with the projection.
        let (owner, projected) = projection.name.strip_prefix(crate::ast_types::TARGS_PREFIX)?.split_once('#')?;
        let Ty::Struct(tuple) = projection.base else { return None };
        (owner == trait_name && projected == member && prog.is_tuple(tuple)
            && prog.structs[tuple as usize].args == [Ty::Param(0), Ty::Param(1)]).then_some(())
    }

    /// The result of a call of id holds what its argument i holds by the types: the parameter's type holds a value of
    /// a type parameter the result's type names (`fn id<T>(t: T) -> T`, `fn new(t: T) -> W<T>`, the prelude's
    /// `Mutex::new`), whose regions are the argument's. Not through a reference or a pointer, whose referent the
    /// argument's value does not hold
    pub(crate) fn bk_param_flows(&self, id: u32, i: usize) -> bool {
        // (t holds a value of the type parameter k)
        fn holds(prog: &crate::program::Program, t: Ty, k: u8, depth: u32) -> bool {
            match t {
                Ty::Param(p) => p == k,
                _ if depth >= 8 => false,
                Ty::Box(x) | Ty::Array(x, _) | Ty::Slice(x) => holds(prog, *x, k, depth + 1),
                Ty::Struct(s) => prog.structs[s as usize].symbolic && prog.structs[s as usize].args.iter().any(|&a| holds(prog, a, k, depth + 1)),
                _ => false,
            }
        }
        // (t names the type parameter k)
        fn names(prog: &crate::program::Program, t: Ty, k: u8, depth: u32) -> bool {
            match t {
                Ty::Param(p) => p == k,
                _ if depth >= 8 => false,
                Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Box(x) | Ty::Array(x, _) | Ty::Slice(x) => names(prog, *x, k, depth + 1),
                Ty::Struct(s) => prog.structs[s as usize].symbolic && prog.structs[s as usize].args.iter().any(|&a| names(prog, a, k, depth + 1)),
                _ => false,
            }
        }
        let sig = &self.prog.sigs[id as usize];
        let Some(&pt) = sig.params.get(i) else { return false };
        // The lowered async future owns the closure and any arguments stored for the first poll.
        if self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
            && matches!(self.prog.names[id as usize].as_str(), "__exr_async" | "__exr_async_args")
        {
            return true;
        }
        (0..sig.generics.len().min(64) as u8).any(|k| holds(self.prog, pt, k, 0) && names(self.prog, sig.ret, k, 0))
    }

    // A free function taking &T or &mut T can return a value containing
    // T without carrying this borrow of the argument. Keep loans held
    // by the T itself. Reference results and hidden views still need
    // their ordinary argument loans.
    pub(crate) fn bk_returns_parameter_contents(&self, id: u32, index: usize) -> bool {
        let sig = &self.prog.sigs[id as usize];
        let Some(Ty::Ref(_, Ty::Param(k))) = sig.params.get(index) else { return false };
        !sig.has_self && sig.regions.is_none() && sig.ret_from == 1 << 63
            && self.prog.item_of[id as usize].is_some_and(|i| i < self.prog.prelude_from)
            && self.prog.ret_names_param(id, *k)
            && super::regionck::count(self.prog, sig.ret, 0) == Some(0)
            && !contains_view(self.prog, sig.ret, 0)
    }

    /// A `&self` / `&mut self` method whose result names none of the region of the reference self is, only lifetimes
    /// of what it points to (`fn data(&self, d: R) -> Result<&'data [u8]>` of `Member<'data>`, `fn next(&mut self) ->
    /// Result<Option<(u8, BindOperation<'data>)>>`): the result holds what the referent holds, not the reference's
    /// loan (object's `if let Some(member) = &next_member { file.names = member.data(data)?; next_member = .. }`). Not where the result has an elided region (it is self's), one the
    /// checker does not follow, a projection, or where self's region is declared to outlive another
    pub(crate) fn bk_ret_skips_self_region(&self, id: u32) -> bool {
        let sig = &self.prog.sigs[id as usize];
        sig.has_self && (self.bk_ret_skips_reference_region(id, 0)
            || sig.regions.is_none() && self.bk_ret_skips_argument_region(id, 0))
    }

    /// A temporary struct can carry independent loans into a shared method
    /// call. Keep an explicit field borrow live for the arguments, but not
    /// for a result naming only other lifetimes of the impl.
    pub(crate) fn bk_literal_receiver_loans(&mut self, id: u32, owner: u32, fields: &[(String, Expr)], mark: (usize, usize)) -> Option<usize> {
        use crate::types::{R_ELIDED_ADT, R_STATIC};
        let sig = &self.prog.sigs[id as usize];
        let rs = sig.regions.as_deref()?;
        let base = self.prog.base_of(owner);
        let adt = self.prog.adt_regions.get(&base)?;
        let def = &self.prog.structs[owner as usize];
        let ret = rs.slots.last()?;
        if adt.lts.len() < 2 || adt.lts.len() != rs.self_slots.len()
            || !matches!(sig.params.first(), Some(Ty::Ref(false, Ty::Struct(s))) if self.prog.base_of(*s) == base)
            || !self.bk_ret_skips_self_region(id) || self.prog.has_param(sig.ret)
            || sig.params.iter().skip(1).any(|&ty| self.prog.has_param(ty) || super::regionck::count(self.prog, ty, 0) != Some(0))
            || !adt.outlives.is_empty() || !adt.ty_outlives.is_empty()
            || !rs.outlives.is_empty() || !rs.ty_outlives.is_empty() || !rs.derived.is_empty() || !rs.derived_ty.is_empty()
            || !ret.iter().all(|&c| c <= R_STATIC || c == R_ELIDED_ADT)
            || super::regionck::count(self.prog, sig.ret, 0)? != ret.iter().filter(|&&c| c <= R_STATIC).count()
            || self.bk.frames.len() != mark.0
        {
            return None;
        }
        let mut detached = Vec::new();
        for (name, expr) in fields {
            let expr = strip_paren(expr);
            let Expr::Ref(_, place) = expr else { continue };
            let Some(&loan) = self.bk.loan_of.get(&(&**place as *const Expr as usize)) else { continue };
            let index = def.fields.iter().position(|f| f.0 == *name)?;
            let Ty::Ref(_, inner) = def.fields[index].1 else { continue };
            let slot = *adt.fields.get(index)?.first()? as usize;
            let Some(&region) = rs.self_slots.get(slot) else { continue };
            if region < R_STATIC && !ret.contains(&region) && super::regionck::count(self.prog, *inner, 0) == Some(0)
                && adt.fields.iter().enumerate().all(|(i, codes)| i == index || !codes.contains(&(slot as u8)))
            {
                detached.push(Src::Loan(loan));
            }
        }
        if detached.is_empty() { return None; }
        let frame = self.bk.frames.last_mut()?;
        let mut pos = 0;
        frame.retain(|source| {
            pos += 1;
            pos <= mark.1 || !detached.contains(source)
        });
        let start = self.bk.call_temps.len();
        self.bk_call_temp_all(&detached);
        Some(start)
    }

    /// A shared reference argument whose outer borrow cannot flow into the result.
    pub(crate) fn bk_ret_skips_argument_region(&self, id: u32, index: usize) -> bool {
        let sig = &self.prog.sigs[id as usize];
        if !matches!(sig.params.get(index), Some(Ty::Ref(false, _))) {
            return false;
        }
        let Some(regions) = &sig.regions else {
            // An owned result such as Result<Units<R>, E> constructed
            // from &Sections<R> may carry the references in R. Its
            // signature has no slot for the loan of Sections itself.
            // Preserve the contents of the argument like an explicit
            // dereference, even when R is instantiated with a reference.
            // An associated type of an existing receiver parameter can
            // carry the parameter's loans, but cannot capture the outer
            // borrow of self. For example, Value<R, R::Offset> can be
            // cloned from &Attr<R> even when R itself is a reference.
            let projected_field = || {
                let (true, 0, Ty::Struct(s)) = (sig.has_self, index, sig.ret) else { return false };
                let base = self.prog.base_of(s);
                if self.prog.adt_regions.get(&base).is_some_and(|r| !r.lts.is_empty())
                    || self.prog.closure_of_struct.contains_key(&base)
                {
                    return false;
                }
                self.prog.structs[s as usize].args.iter().all(|&arg| {
                    let param = match arg {
                        Ty::Param(k) => k,
                        Ty::Assoc(a) if !crate::ast_types::split_trait_assoc(&a.name).0.starts_with('#') => {
                            let Ty::Param(k) = a.base else { return false };
                            k
                        }
                        _ => return false,
                    };
                    super::names_param(self.prog, sig.params[index], param, 0)
                })
            };
            if (!sig.has_self || index == 0) && sig.ret_from == 1 << 63
                && self.prog.item_of[id as usize].is_some_and(|i| i < self.prog.prelude_from)
                && matches!(sig.params[index], Ty::Ref(false, Ty::Struct(_)))
                && (0..sig.generics.len().min(64) as u8).any(|k|
                    super::names_param(self.prog, sig.params[index], k, 0) && super::names_param(self.prog, sig.ret, k, 0))
                && super::regionck::count(self.prog, sig.params[index], 0) == Some(1)
                && (super::regionck::count(self.prog, sig.ret, 0) == Some(0) || projected_field())
                && !contains_view(self.prog, sig.ret, 0)
            {
                return true;
            }
            // With an elided lookup key such as remove_entry<Q>(&mut self, key: &Q),
            // the empty result mask excludes the outer loan. A generic result can
            // still hold references from the referent.
            return sig.ret_from == 1 << 63
                && sig.has_self && index > 0 && matches!(sig.params.first(), Some(Ty::Ref(..)))
                && matches!(sig.params[index], Ty::Ref(false, Ty::Param(_)))
                && self.prog.has_param(sig.ret);
        };
        sig.ret_from & crate::types::OPAQUE_FROM == 0
            && regions.ty_outlives.is_empty() && regions.derived_ty.is_empty()
            && regions.slots.get(index).and_then(|codes| codes.first()).is_some_and(|&outer| {
                !regions.derived.iter().any(|&(_, from, to)| from == outer || to == outer)
            })
            && !self.prog.has_param(sig.ret)
            && self.bk_ret_skips_reference_region(id, index)
    }

    pub(crate) fn bk_ret_skips_reference_region(&self, id: u32, index: usize) -> bool {
        let sig = &self.prog.sigs[id as usize];
        if !matches!(sig.params.get(index), Some(Ty::Ref(..))) {
            return false;
        }
        let Some(rs) = sig.regions.as_deref() else { return false };
        if rs.slots.len() != sig.params.len() + 1 || !rs.ret_proj.is_empty() {
            return false;
        }
        let (Some(own), Some(ret)) = (rs.slots.get(index), rs.slots.last()) else { return false };
        let Some(&outer) = own.first() else { return false };
        let named = |c: u8| c < crate::types::R_STATIC;
        // (a path the result writes without lifetimes (`Result<&'data [u8], E>`) only of types that have none: one
        // that has (`Iter<T>` for `Iter<'a, T>`) takes self's region by elision)
        fn no_lifetimes(prog: &Program, t: Ty, depth: u32) -> bool {
            depth < 8
                && match t {
                    Ty::Ref(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => no_lifetimes(prog, *i, depth + 1),
                    Ty::Struct(sid) => {
                        prog.adt_regions.get(&prog.base_of(sid)).is_none_or(|r| r.lts.is_empty())
                            && prog.structs[sid as usize].args.iter().all(|&a| no_lifetimes(prog, a, depth + 1))
                    }
                    Ty::Str | Ty::Bool | Ty::Char | Ty::Unit | Ty::Param(_) => true,
                    t => t.is_int() || t.is_float(),
                }
        }
        // (or every region of the result is one it names: the paths written without lifetimes are of types that have
        // none, `Result<ImportThunkList<'data>>` of object's alias `Result<T>`)
        let adt_ok = !ret.contains(&crate::types::R_ELIDED_ADT)
            || no_lifetimes(self.prog, sig.ret, 0)
            || super::regionck::count(self.prog, sig.ret, 0) == Some(ret.iter().filter(|&&c| named(c) || c == crate::types::R_STATIC).count());
        ret.iter().any(|&c| named(c))
            && adt_ok
            && (named(outer) || outer == crate::types::R_ELIDED)
            && ret.iter().all(|&c| c != outer && (named(c) || c == crate::types::R_STATIC || c == crate::types::R_ELIDED_ADT))
            && !rs.outlives.iter().any(|&(a, b)| a == outer || b == outer)
    }

    // The specialized prelude Cow forms erase the borrowed lifetime.
    // Cloning a Cow (including ToOwned) preserves that lifetime.
    fn bk_cow_borrows_input(&self, id: u32) -> bool {
        let sig = &self.prog.sigs[id as usize];
        matches!(sig.params.as_slice(), [Ty::Ref(false, _)])
            && matches!(sig.ret, Ty::Struct(sid) if matches!(self.std_struct_name(sid), "__CowStr" | "Cow"))
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
            && self.prog.names[id as usize].split('#').next().and_then(|n| n.rsplit("::").next())
                .is_some_and(|n| matches!(n, "from" | "from_utf8_lossy" | "to_string_lossy"))
    }

    /// Whether the result of calling id may borrow from its argument i (self is 0).
    pub(crate) fn bk_ret_from(&self, id: u32, i: usize) -> bool {
        let sig = &self.prog.sigs[id as usize];
        // With one borrowed input, a prelude view returned with an
        // omitted lifetime (e.g. fn get(&S<T>) -> Ref<T>) borrows it.
        if i == 0 && !sig.has_self && sig.regions.is_none() && sig.ret_from == 1 << 63
            && matches!(sig.params.as_slice(), [Ty::Ref(_, Ty::Struct(_))])
            && self.prog.item_of[id as usize].is_some_and(|n| n < self.prog.prelude_from)
            && contains_view(self.prog, sig.ret, 0)
        {
            return true;
        }
        if i == 0 && self.bk_cow_borrows_input(id) {
            return true;
        }
        if i == 0 && super::regionck::pinned_result_borrows_receiver(self.prog, sig) {
            return true;
        }
        // (a method of a prelude view (`chunks.remainder()`): the result borrows what the view borrows, which the view's
        // local passes on, not the view. Not a RefCell guard's or a `PeekMut`'s `deref` / `deref_mut`: `&mut *g` and
        // `&g[0]` borrow the guard g, which must outlive them (a `PeekMut` dropped while what `deref_mut` gave is
        // written, the heap left out of order, E0505). A MutexGuard is left out: here `if let Some(&r) = guard.get(&k) { return r }`
        // (tests/probe/modules_intern.rs) would count r, a `&'static` copied out, as a borrow of the guard, as the
        // prelude has no lifetimes to tell; and `&g[0]` through it borrows the guard already
        // (tests/security/borrow_mutex_guard_deref_outlives.rs))
        if i == 0 && sig.has_self {
            if let Some(Ty::Ref(_, Ty::Struct(v))) = sig.params.first() {
                let guard = matches!(self.prog.structs[self.prog.base_of(*v) as usize].name.as_str(), "Ref" | "RefMut" | "PeekMut");
                if is_view(self.prog, *v) && !guard {
                    return false;
                }
            }
        }
        // (`Iterator::next`: an item never borrows the iterator itself; nor does `NonNull::as_ref` / `as_mut`'s
        // result, of a lifetime of its own, the pointer (`let head = self.head?; Some(head.as_ref())`, cordyceps'
        // List::front))
        if i == 0 && sig.has_self && self.prog.names.get(id as usize).is_some_and(|n| n.ends_with("::next") || n.ends_with("::next_back") || n.ends_with("NonNull::as_ref") || n.ends_with("NonNull::as_mut")) {
            return false;
        }
        // (a prelude view (`v.iter()`, `s.chars()`) borrows the receiver: the prelude writes no lifetimes)
        if i == 0 && sig.has_self && matches!(sig.params.first(), Some(Ty::Ref(..))) {
            let mut r = sig.ret;
            if let Ty::Struct(o) = r {
                // (`Option<Iter<T>>`, `Result<MutexGuard<T>, E>` (`m.lock()`) ..)
                if !self.prog.structs[o as usize].args.is_empty() && !is_view(self.prog, o) {
                    r = self.prog.structs[o as usize].args[0];
                }
            }
            if let Ty::Struct(v) = r {
                if is_view(self.prog, v) {
                    // A direct guard result can name a lifetime held inside the receiver, independent of the
                    // receiver's own borrow. Use the signature in this case, as for ordinary reference results.
                    let independent = sig.ret == r && sig.ret_from == 1 << 63
                        && sig.regions.as_deref().and_then(|rs| rs.slots.last()).and_then(|slots| slots.first())
                            .is_some_and(|&code| code <= crate::types::R_STATIC);
                    if !independent {
                        return true;
                    }
                }
            }
        }
        // (an argument of a type parameter that outlives a lifetime the result names: the result may hold it
        // (`fn scoped<'a, F: Fn() + 'a>(f: F) -> Guard<'a>`))
        if let (Some(Ty::Param(k)), Some(rs)) = (sig.params.get(i), sig.regions.as_deref()) {
            if let (Some((name, _)), Some(ret)) = (sig.generics.get(*k as usize), rs.slots.last()) {
                if rs.ty_outlives.iter().any(|(n, c)| n == name && *c < crate::types::R_STATIC && ret.contains(c)) {
                    return true;
                }
            }
        }
        if self.env_rigid && sig.trait_of.is_some() && self.bk_projection_of_lifetime(sig, i) {
            return true;
        }
        // (a result `impl Trait`: what it captures, by the edition's rules (`fn f(x: &Vec<T>) -> impl Display` holds
        //  the borrow of x from 2024))
        let m = self.bk_opaque_mask(id, sig.ret_from).unwrap_or(sig.ret_from);
        // (not known: say no, so that a borrow is never kept alive by a guess)
        m != 0 && i < 63 && m >> i & 1 == 1
    }

    /// Whether the result of a trait's method, called by a bound, is an associated type of its Self
    /// (`fn get(&'a self) -> Self::Bar` of `trait Foo<'a>`), while argument i has one of the trait's lifetimes: rustc's
    /// result is a `<T as Foo<'a>>::Bar`. Not where the bound tells the type (`T: Foo<'a, Bar = u8>`)
    #[cold]
    #[inline(never)]
    fn bk_projection_of_lifetime(&self, sig: &crate::program::FnSig, i: usize) -> bool {
        fn projected<'a>(prog: &'a Program, t: Ty, depth: u32) -> Option<&'a str> {
            match t {
                Ty::Assoc(a) if a.base == Ty::Param(0) => Some(crate::ast_types::split_trait_assoc(&a.name).0),
                Ty::Struct(s) if depth < 8 => prog.structs[s as usize].args.iter().find_map(|&a| projected(prog, a, depth + 1)),
                _ => None,
            }
        }
        let Some(rs) = sig.regions.as_deref().filter(|rs| rs.outer > 0) else { return false };
        rs.slots.get(i).is_some_and(|codes| codes.iter().any(|&c| c < rs.outer as u8))
            && projected(self.prog, sig.ret, 0).is_some_and(|member| self.env.params.iter().any(|&(_, t)| {
                matches!(t, Ty::Struct(s) if self.prog.is_placeholder(s)
                    && self.prog.assoc_placeholder(s, member).is_some_and(|p| projection_names_lifetime(&self.prog.structs[p as usize].name)))
            }))
    }

    /// Whether parameter k is a reference to a trait object written with no lifetime (`&dyn SigningKey`): the object
    /// lifetime is the reference's own, so what the object holds reaches the result only where the reference's does.
    /// A signature with no regions names no lifetime at all
    pub(crate) fn dyn_referent_default(sig: &crate::program::FnSig, k: usize) -> bool {
        sig.regions.as_deref().is_none_or(|rs| {
            rs.slots.len() == sig.params.len() + 1
                && rs.slots.get(k).is_some_and(|cs| matches!(cs.as_slice(), [_, crate::types::R_DYN_DEFAULT]))
        })
    }

    /// Whether what an argument passed by value for parameter k holds cannot flow into the result, by the callee's
    /// written lifetimes: each lifetime of the parameter's type is one the result does not name, nor one a lifetime the
    /// result names is declared to be outlived by (`fn exploit<'a, 'b>(a: Cell<&'a str>) -> Cell<&'b str>`,
    /// implied-bounds/dyn-erasure-no-tait.rs). Not where another parameter (or the impl's self type) names one of its
    /// lifetimes and one of the result's, whose implied bounds may relate them (`y: &'b &'a ()`), nor a parameter or a
    /// result with a type parameter, an elided result, or an `impl Trait` / `async` result
    pub(crate) fn bk_arg_apart(&self, id: u32, k: usize) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT, R_STATIC};
        let sig = &self.prog.sigs[id as usize];
        let Some(rs) = sig.regions.as_deref() else { return false };
        if rs.slots.len() != sig.params.len() + 1 || sig.ret_from & crate::types::OPAQUE_FROM != 0 || sig.ret_from & (1 << 63) == 0 {
            return false;
        }
        let (Some(&pt), Some(pc), Some(rc)) = (sig.params.get(k), rs.slots.get(k), rs.slots.last()) else { return false };
        if self.prog.has_param(pt) || self.prog.has_param(sig.ret) || pc.is_empty() || !rs.ty_outlives.is_empty() || !rs.derived_ty.is_empty() || !rs.ret_proj.is_empty() {
            return false;
        }
        // (a path written without its lifetimes, R_ELIDED_ADT: in the result only of a type that has none, so that each
        // region of the result is one it names; in the parameter, fresh ones)
        let rc_named = rc.iter().filter(|&&c| c <= R_STATIC).count();
        // The prelude erases Cow<'static, str>'s region. In a tuple of
        // these and owned values, account for every explicit static
        // lifetime before concluding that the arguments can be released.
        if rc_named > 0 && rc.iter().all(|&c| c == R_STATIC)
            && let Ty::Struct(id) = sig.ret
        {
            let cow = |ty| matches!(ty, Ty::Struct(s) if self.std_struct_name(s) == "__CowStr");
            if self.prog.is_tuple(id) {
                let fields = &self.prog.structs[id as usize].fields;
                if fields.iter().filter(|f| cow(f.1)).count() == rc_named
                    && fields.iter().all(|f| cow(f.1) || !has_refs(self.prog, f.1, 0))
                {
                    return true;
                }
            } else if cow(sig.ret) && rc_named == 1 {
                return true;
            }
        }
        if !rc.iter().all(|&c| c <= R_STATIC || c == R_ELIDED_ADT) {
            return false;
        }
        // (nor where a lifetime that an alias does not use is written for one that is left out, `(Cow<str>, &'b Byte<'b>)`
        // of `type Byte<'a> = u8`)
        if self.writes_unused_lifetimes(rc) {
            return false;
        }
        let Some(regions) = super::regionck::count(self.prog, sig.ret, 0) else { return false };
        let erased = self.erased_regions(sig.ret, 0);
        // (an alias with lifetimes has one code for all that is in it, `DeTable<'i>` of `type DeTable<'i> = Map<Cow<'i,
        // str>, DeValue<'i>>`: then no more types are written without a lifetime than have none)
        let aliased = erased > 0 && regions == rc_named && rc.len() - rc_named <= self.unmarked_types(sig.ret, 0);
        if regions + erased != rc_named && !aliased {
            return false;
        }
        if !pc.iter().all(|&c| c <= R_STATIC || c == R_ELIDED || c == R_ELIDED_ADT) {
            return false;
        }
        // (the lifetimes the result may be: its own, and what is declared to outlive one of them)
        let mut ret: Vec<u8> = rc.iter().copied().filter(|&c| c < R_STATIC).collect();
        let rel = rs.outlives.iter().copied().chain(rs.derived.iter().map(|d| (d.1, d.2)));
        let rel: Vec<(u8, u8)> = rel.collect();
        loop {
            let n = ret.len();
            for &(a, b) in &rel {
                if ret.contains(&b) && !ret.contains(&a) {
                    ret.push(a);
                }
            }
            if ret.len() == n {
                break;
            }
        }
        let own: Vec<u8> = pc.iter().copied().filter(|&c| c < R_STATIC).collect();
        if own.iter().any(|c| ret.contains(c)) {
            return false;
        }
        let both = |cs: &[u8]| cs.iter().any(|c| own.contains(c)) && cs.iter().any(|c| ret.contains(c));
        !(rs.slots[..sig.params.len()].iter().enumerate().any(|(j, cs)| j != k && both(cs)) || both(&rs.self_slots))
    }

    /// A returned NonNull can carry a lifetime from inside the receiver independently of its outer borrow.
    /// The fields of a method's tuple result that the receiver's loan does not flow into: the first one by
    /// bk_separate_tuple_receiver, and a first or last field `&'d T` (T holding no references, written without a path)
    /// whose region is a named one the receiver's type does not name (twox-hash's
    /// `fn extend<'d>(&mut self, data: &'d [u8]) -> (Option<&Lanes>, &'d [u8])`)
    pub(crate) fn bk_tuple_fields_free_of_receiver(&self, id: u32) -> Vec<usize> {
        use crate::types::R_STATIC;
        if self.bk_separate_tuple_receiver(id) {
            return vec![0];
        }
        let sig = &self.prog.sigs[id as usize];
        let (Some(Ty::Ref(_, _)), Ty::Struct(tuple)) = (sig.params.first(), sig.ret) else { return vec![] };
        let wrapped = sig.option_tuple_refs != 0 && self.std_struct_name(tuple) == "Option";
        let tuple = if wrapped {
            let [Ty::Struct(inner)] = self.prog.structs[tuple as usize].args.as_slice() else { return vec![] };
            *inner
        } else { tuple };
        if !self.prog.is_tuple(tuple) || self.prog.overloads.contains_key(&self.prog.names[id as usize]) || sig.trait_of.is_some() {
            return vec![];
        }
        let Some(regions) = sig.regions.as_deref() else { return vec![] };
        let (Some(receiver), Some(result)) = (regions.slots.first(), regions.slots.last()) else { return vec![] };
        if regions.slots.len() != sig.params.len() + 1 || !regions.outlives.is_empty() {
            return vec![];
        }
        // (a type alias with lifetimes may be the written result (`type Pair<'a, 'b> = (&'b u8, &'a u8)`) or in it
        // (`&'a Byte<'d>` with `type Byte<'d> = u8`): its written regions are not the fields' in order)
        if !wrapped && (!self.prog.alias_lts.is_empty() || !self.prog.alias_rcodes.is_empty()) {
            return vec![];
        }
        let fields = &self.prog.structs[tuple as usize].args;
        // (a reference to what holds no regions as written: a scalar, `str`, or a slice / array of scalars; with no
        // alias, its one region is the first / last the result writes)
        let plain = |t: Ty| {
            let scalar = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str);
            match t {
                Ty::Slice(i) | Ty::Array(i, _) => scalar(*i),
                t => scalar(t),
            }
        };
        // The outer Option can have a placeholder in the written slots.
        let result = if wrapped { result.strip_prefix(&[crate::types::R_ELIDED_ADT]).unwrap_or(result) } else { result };
        let free = |code: Option<&u8>| code.is_some_and(|&c| c < R_STATIC && !receiver.contains(&c)
            && (!wrapped || (c >= regions.outer && !regions.self_slots.contains(&c))));
        let mut out = vec![];
        if let (Some(Ty::Ref(_, i)), true) = (fields.first(), fields.len() >= 2) {
            if (!wrapped || sig.option_tuple_refs & 1 != 0) && plain(**i) && free(result.first()) {
                out.push(0);
            }
        }
        if let (Some(Ty::Ref(_, i)), true) = (fields.last(), fields.len() >= 2) {
            if (!wrapped || sig.option_tuple_refs & 2 != 0) && plain(**i) && free(result.last()) {
                out.push(fields.len() - 1);
            }
        }
        out
    }

    pub(crate) fn bk_separate_tuple_receiver(&self, id: u32) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT, R_STATIC};
        let sig = &self.prog.sigs[id as usize];
        let [Ty::Ref(_, _)] = sig.params.as_slice() else { return false };
        let Ty::Struct(tuple) = sig.ret else { return false };
        if !self.prog.is_tuple(tuple) || self.prog.overloads.contains_key(&self.prog.names[id as usize]) {
            return false;
        }
        let [Ty::Struct(first), rest @ ..] = self.prog.structs[tuple as usize].args.as_slice() else { return false };
        let base = self.prog.base_of(*first) as usize;
        if crate::prelude::unrenamed(&self.prog.structs[base].name) != "NonNull"
            || !self.prog.struct_item.get(base).is_some_and(|&item| item >= self.prog.std_items_from)
        {
            return false;
        }
        let Some(regions) = sig.regions.as_deref() else {
            // A type parameter chosen independently of the elided receiver borrow cannot contain that borrow.
            return match self.prog.structs[*first as usize].args.as_slice() {
                [Ty::Param(_)] => true,
                [Ty::Assoc(projection)] => matches!(projection.base, Ty::Param(_)),
                _ => false,
            };
        };
        let [receiver, result] = regions.slots.as_slice() else { return false };
        if receiver.first() != Some(&R_ELIDED) {
            return false;
        }

        // Each remaining field must have a known number of written region slots.
        let scalar = |ty: Ty| ty.is_int() || matches!(ty, Ty::Bool | Ty::Char | Ty::F32 | Ty::F64 | Ty::Unit);
        let mut tail_slots = 0;
        for &field in rest {
            match field {
                Ty::Ref(_, inner) if scalar(*inner) => tail_slots += 1,
                ty if scalar(ty) => {}
                _ => return false,
            }
        }
        result.len().checked_sub(tail_slots).is_some_and(|end| {
            let slots = &result[..end];
            // NonNull has no lifetime parameters of its own. Its pointee can still have elided lifetimes.
            slots.strip_prefix(&[R_ELIDED_ADT]).unwrap_or(slots).iter().all(|&code| code <= R_STATIC)
        })
    }

    /// A shared receiver borrow is confined to a call with no other arguments when its
    /// result has no regions, or every region of its result is explicitly static.
    /// With keep_held, the caller propagates references inside the receiver.
    pub(crate) fn bk_short_shared_receiver(&self, call: &Expr, receiver: Ty, keep_held: bool) -> bool {
        if matches!(receiver, Ty::Struct(s) if self.std_struct_name(s) == "Vec")
            && matches!(call, Expr::MethodCall(_, name, g, a, _) if name == "len" && g.is_empty() && a.is_empty())
        {
            return true;
        }
        // (a scalar's method with no arguments whose result holds no reference (`offset.into()`, `n.to_be()`): it
        // has nowhere to keep a borrow of the scalar; object's `names(..).map(|name| Sym { name, off: offset.into() })`)
        if (receiver.is_int() || receiver.is_float() || matches!(receiver, Ty::Bool | Ty::Char))
            && matches!(call, Expr::MethodCall(_, _, _, args, _) if args.is_empty())
            && self.peek(call).is_some_and(|t| !has_refs(self.prog, t, 0))
        {
            return true;
        }
        // A shared getter may return a reference stored in the receiver
        // with an impl lifetime, independent of the closure's reborrow.
        // (of a local of the type too, which the closure borrows, `comps.as_bytes()` of a `comps: Components<'a>` with
        // `fn as_bytes(&self) -> &'a [u8]`; and the impl's of a program trait for the type, whose methods of the name
        // all take `&self`, so that no other comes first at the receiver by value (typed-path's `Path::parent`,
        // `comp.and_then(|p| Some(Self::new(comps.as_bytes())))`))
        if keep_held && let Ty::Ref(_, Ty::Struct(sid)) | Ty::Struct(sid) = &receiver
            && let Expr::MethodCall(_, name, generics, args, _) = call
            && generics.is_empty()
            && (matches!(receiver, Ty::Struct(_)) || self.prog.ref_own_method(receiver, name).is_none())
            && let Some(id) = self.prog.self_method_of(*sid, name)
            && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
            && let sig = &self.prog.sigs[id as usize]
            && sig.trait_of.is_none() && !sig.is_generic()
            && match sig.impl_trait.as_deref() {
                // (a program trait's method of the name that takes `&self` / `&mut self` comes after the inherent one
                // at a local of the type, whose `&self` the autoref is)
                None => self.prog.user_trait_methods(name).iter().all(|(_, by_ref)| by_ref.is_some() && matches!(receiver, Ty::Struct(_))),
                Some(tr) => self.prog.user_traits.contains(tr.split('<').next().unwrap_or(tr).trim())
                    && self.prog.user_trait_methods(name).iter().all(|(_, by_ref)| *by_ref == Some(false))
                    && self.prog.blanket_method(name).is_none() && !self.prog.ref_dispatch.contains_key(name)
                    && self.prog.ref_impl_defaults(name).is_empty()
                    && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from),
            }
            // An inherent getter may also take lookup arguments. Its result
            // must still name only impl lifetimes independent of the autoref.
            && (args.is_empty() || sig.impl_trait.is_none())
            && sig.params.len() == args.len() + 1
            && matches!(sig.params.first(), Some(Ty::Ref(false, Ty::Struct(s))) if s == sid)
            && (matches!(sig.ret, Ty::Ref(false, _))
                || sig.impl_trait.is_none() && matches!(sig.ret, Ty::Struct(_))
                    && sig.ret_from & crate::types::OPAQUE_FROM == 0)
            && let Some(regions) = sig.regions.as_deref()
            && let [input, .., output] = regions.slots.as_slice()
            && input.first() == Some(&crate::types::R_ELIDED)
            && regions.ret_proj.is_empty() && !output.is_empty()
            // Outer wrappers like Option in Option<&'data [u8]> may
            // omit lifetime arguments only when they declare none.
            && output.iter().all(|&code| code < regions.outer && (sig.impl_trait.is_none() || input[1..].contains(&code))
                || code == crate::types::R_ELIDED_ADT && sig.impl_trait.is_none() && self.bk_ret_skips_self_region(id))
        {
            return true;
        }
        let (Expr::MethodCall(_, name, generics, args, _), Ty::Struct(sid)) = (call, receiver) else { return false };
        // (a trait's method of the name that takes `&self` / `&mut self` comes after an inherent `&self` one, which the
        // receiver's type must have (below): bitflags' `Flags::contains` beside its types' own `contains`)
        if self.prog.user_trait_methods(name).iter().any(|(_, by_ref)| by_ref.is_none()) {
            return false;
        }
        // An inherent method taking a Copy receiver by value may return
        // references held in the copy. Its result cannot borrow the slot
        // that was read to call it. Keep those references via confined_as.
        if keep_held && let Some(id) = self.prog.self_method_of(sid, name)
            && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
            && let sig = &self.prog.sigs[id as usize]
            && sig.has_self && sig.impl_trait.is_none() && sig.trait_of.is_none()
            && (generics.is_empty() && !sig.is_generic() || args.is_empty() && sig.is_generic())
            && sig.params.len() == args.len() + 1 && sig.params[0] == receiver
            && is_proven_copy(self.prog, receiver)
        {
            return true;
        }
        if !generics.is_empty() { return false; }
        // A derived clone carries references held in the captured value,
        // independently of the borrow used to invoke Clone::clone. Keep the
        // captured local as a source via confined_as when it holds references.
        if name == "clone" && args.is_empty() && (keep_held || !has_refs(self.prog, receiver, 0))
            && self.prog.derived.get(&self.prog.base_of(sid)).is_some_and(|ds| ds.iter().any(|d| d == "Clone"))
            && self.prog.self_method_of(sid, name).is_none()
        {
            return true;
        }
        let Some((receiver, id)) = self.bk_short_receiver_method(sid, name) else { return false };
        let sig = &self.prog.sigs[id as usize];
        // An inherent by-value conversion of a reference-free Copy value
        // takes a copy, e.g. opt.map(|url| (kind.to_unknown(), url)).
        if receiver == Ty::Struct(sid) && args.is_empty() && sig.params.as_slice() == [receiver]
            && sig.impl_trait.is_none() && sig.trait_of.is_none() && !sig.is_generic()
            && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
            && is_copy(self.prog, receiver, 0) && !has_refs(self.prog, receiver, 0) && !has_refs(self.prog, sig.ret, 0)
        {
            return true;
        }
        !sig.is_generic() && !sig.is_extern && !sig.is_unsafe && sig.impl_trait.is_none()
            && sig.trait_of.is_none() && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
            // (and arguments that hold no reference, which have nowhere to keep the borrow either: bindgen's
            // `|&(flag, derive)| derivable_traits.contains(flag).then_some(derive)`)
            && matches!(sig.params.as_slice(), [Ty::Ref(false, inner), rest @ ..] if **inner == receiver
                && rest.len() == args.len() && rest.iter().all(|&p| !has_refs(self.prog, p, 0)))
            && sig.ret_from & crate::types::OPAQUE_FROM == 0
            && sig.regions.as_deref().map_or_else(
                || !has_refs(self.prog, sig.ret, 0) && !has_refs(self.prog, receiver, 0),
                |regions| {
                    regions.slots.first().and_then(|codes| codes.first()) == Some(&crate::types::R_ELIDED)
                        && (!has_refs(self.prog, sig.ret, 0) || regions.slots.last().is_some_and(|codes| {
                            let written = codes.iter().copied().filter(|&code| code != crate::types::R_ELIDED_ADT);
                            // An omitted ADT argument may stand for zero or more regions.
                            // All actual slots must be accounted for by explicit static ones.
                            regions.slots.len() == 2 && regions.ret_proj.is_empty()
                                && written.clone().all(|code| code == crate::types::R_STATIC)
                                && super::regionck::count(self.prog, sig.ret, 0).is_some_and(|count| count != 0 && count == written.count())
                        }))
                },
            )
    }

    /// A non-move closure that returns a shared reference by name,
    /// or copies it into an inferred binding, borrows the binding.
    /// A typed reference binding can instead reborrow the pointee.
    fn bk_reads_reference_slot(body: &Expr, name: &str) -> bool {
        fn reads(e: &Expr, name: &str) -> bool {
            match strip_paren(e) {
                Expr::Path(None, p) => ident_of(p) == Some(name),
                Expr::Tuple(items) => items.iter().any(|x| reads(x, name)),
                _ => false,
            }
        }
        if crate::ast_closure::binds_name(body, name, 0) { return false; }
        if reads(value_tail(body), name) { return true; }
        matches!(strip_paren(body), Expr::Block(_, _, block) if block.stmts.iter().any(|s| {
            matches!(s, crate::parse::Stmt::Let(_, None, Some(init), _, _) if reads(init, name))
        }))
    }

    /// An assertion preceding the value can read a capture without
    /// supplying any part of that value. Keep early exits conservative.
    pub(crate) fn bk_assertion_only(c: &Expr, name: &str) -> bool {
        let Expr::Closure(_, _, _, body, _) = c else { return false };
        let Expr::Block(None, false, block) = strip_paren(body) else { return false };
        let Some((crate::parse::Stmt::Expr(tail, false), prefix)) = block.stmts.split_last() else { return false };
        !prefix.is_empty() && prefix.iter().all(|s| {
            matches!(s, crate::parse::Stmt::Expr(e @ Expr::Macro(path, ..), true)
                if matches!(path.segs.as_slice(), [m] if matches!(m.name.as_str(), "debug_assert" | "assert"))
                    && !may_exit(e, 0, false))
        }) && !has_macro(tail) && !mentions(tail, name)
    }

    /// A token table can determine the range of a returned slice without
    /// supplying its storage. Check every exit and keep the slice owner's loan.
    pub(super) fn bk_slice_of_other_capture(&self, callback: &Expr, name: &str) -> bool {
        let Expr::Closure(_, _, _, body, _) = callback else { return false };
        let slice = |value: &Expr| {
            let Expr::Ref(false, place) = strip_paren(value) else { return false };
            let Expr::Index(base, range, _) = strip_paren(place) else { return false };
            if !matches!(strip_paren(range), Expr::Range(..)) { return false; }
            let Expr::Path(None, path) = strip_paren(base) else { return false };
            let Some(owner) = ident_of(path) else { return false };
            owner != name && matches!(self.lookup(owner), Some((_, Ty::Ref(false, Ty::Str | Ty::Slice(_)))))
                && !crate::ast_closure::binds_name(callback, owner, 0)
        };
        let empty = |value: &Expr| match value_tail(value) {
            Expr::Lit(..) => true,
            Expr::Ref(false, place) => match strip_paren(place) {
                Expr::Array(items) => items.is_empty(),
                Expr::Index(base, range, _) => matches!(strip_paren(base), Expr::Lit(..))
                    && matches!(strip_paren(range), Expr::Range(None, None, _)),
                _ => false,
            },
            _ => false,
        };
        let independent = match strip_paren(body) {
            Expr::If(_, then, Some(other)) if empty(other) || slice(value_tail(other)) => {
                matches!(then.stmts.as_slice(), [crate::parse::Stmt::Expr(value, false)] if slice(value))
            }
            Expr::MethodCall(recv, method, _, args, _) if method == "map_or" => {
                // A Vec lookup passes offsets to the inner closure. Its exits
                // need a separate check as may_exit stops at nested closures.
                matches!(args.as_slice(), [default, Expr::Closure(_, _, _, value, _)]
                    if empty(default) && slice(value) && !may_exit(value, 0, true))
                    && matches!(strip_paren(recv), Expr::MethodCall(table, get, _, _, _)
                        if get == "get" && matches!(strip_paren(table), Expr::Path(None, p) if ident_of(p) == Some(name)))
                    && self.lookup(name).is_some_and(|(_, t)| self.bk_slice_table(t))
                    && !crate::ast_closure::binds_name(callback, name, 0)
                    && self.prog.user_trait_methods(method).is_empty()
                    && self.prog.user_trait_methods("get").is_empty()
            }
            other => slice(other),
        };
        independent && !may_exit(body, 0, true)
    }

    /// A table whose `get` is a slice's: a Vec or an array, or one (or a slice) in an Rc, an Arc or a Box (selfhost's
    /// `let tokens = tokenize_shared(..)` of an `Arc<Vec<(u8, usize, usize)>>`)
    fn bk_slice_table(&self, mut t: Ty) -> bool {
        for _ in 0..3 {
            match t {
                Ty::Array(..) | Ty::Slice(_) => return true,
                Ty::Struct(id) if self.std_struct_name(id) == "Vec" => return true,
                Ty::Box(inner) => t = *inner,
                Ty::Struct(id) if matches!(self.std_struct_name(id), "Rc" | "Arc") => {
                    let Some(&inner) = self.prog.structs[id as usize].args.first() else { return false };
                    t = inner;
                }
                _ => return false,
            }
        }
        false
    }

    /// A callable taken out of an Option by value can pass on its
    /// contents, but no borrow of the slot it was removed from.
    pub(crate) fn bk_calls_taken_value(&self, c: &Expr, name: &str, ty: Ty) -> bool {
        let Ty::Struct(sid) = ty else { return false };
        if self.std_struct_name(sid) != "Option" { return false; }
        let Expr::Closure(_, _, _, body, _) = c else { return false };
        let taken_value = match strip_paren(body) {
            Expr::Call(f, args) if args.iter().all(|arg| !has_macro(arg) && !mentions(arg, name)) => strip_paren(f),
            // A first binding of the same name shadows the slot for
            // the rest of the callback, including all return paths.
            Expr::Block(None, false, block) => {
                let Some(crate::parse::Stmt::Let(crate::parse::Pat::Ident(false, _, binding, None), _, Some(init), None, _)) = block.stmts.first() else { return false };
                if binding != name { return false; }
                strip_paren(init)
            }
            _ => return false,
        };
        let Expr::MethodCall(taken, unwrap, _, xs, _) = taken_value else { return false };
        let Expr::MethodCall(slot, take, _, ys, _) = strip_paren(taken) else { return false };
        unwrap == "unwrap" && take == "take" && xs.is_empty() && ys.is_empty()
            && matches!(strip_paren(slot), Expr::Path(None, p) if super::ident_of(p) == Some(name))
    }

    /// A named closure can pick from a captured collection without
    /// returning a borrow of its storage. After the first map copies out
    /// of each item, later adapters only see those copies. Check that no
    /// callback captures the collection a second time.
    pub(crate) fn bk_copies_capture_items(&self, callback: &Expr, name: &str, item: Ty) -> bool {
        let Expr::Closure(_, params, _, body, _) = callback else { return false };
        let mut call = match strip_paren(body) {
            Expr::Block(None, false, block) => {
                let [crate::parse::Stmt::Expr(value, false)] = block.stmts.as_slice() else { return false };
                strip_paren(value)
            }
            call => call,
        };
        let mut outer_map = None;
        for _ in 0..16 {
            let Expr::MethodCall(recv, method, _, args, _) = call else { return false };
            if args.iter().any(|arg| has_macro(arg) || crate::ast_closure::free_vars(arg).iter().any(|var| var == name)) {
                return false;
            }
            call = strip_paren(recv);
            if let Expr::MethodCall(source, iter, _, inputs, _) = call
                && iter == "iter" && inputs.is_empty()
                && matches!(strip_paren(source), Expr::Path(None, p) if ident_of(p) == Some(name))
            {
                return match (method.as_str(), args.as_slice()) {
                    ("copied", []) => is_copy(self.prog, item, 0),
                    ("map", [f @ Expr::Closure(..)]) => self.bk_callback_copies_referent(Ty::Ref(false, super::intern(item)), f),
                    // find yields an Option of the same reference. Require
                    // its immediate consumer to copy through that reference.
                    ("find", [pred @ Expr::Closure(..)]) if self.prog.user_trait_methods("find").is_empty() => {
                        // Either callback could store the item in a capture.
                        // Only allow predicate inputs from the outer parameters.
                        outer_map.is_some_and(|f| crate::ast_closure::free_vars(f).is_empty()
                            && crate::ast_closure::free_vars(pred).iter().all(|var| params.iter().any(|(p, _)| pat_binds(p, var)))
                            && self.bk_callback_copies_referent(Ty::Ref(false, super::intern(item)), f))
                    }
                    _ => false,
                };
            }
            outer_map = match (method.as_str(), args.as_slice()) {
                ("map", [f @ Expr::Closure(..)]) => Some(f),
                _ => None,
            };
        }
        false
    }

    pub(crate) fn bk_maps_capture_by_value(&self, callback: &Expr, name: &str) -> bool {
        let Expr::Closure(_, _, _, body, _) = callback else { return false };
        let call = match strip_paren(body) {
            Expr::Block(None, false, block) => {
                let [crate::parse::Stmt::Expr(value, false)] = block.stmts.as_slice() else { return false };
                strip_paren(value)
            }
            call => call,
        };
        let Expr::MethodCall(receiver, method, _, args, _) = call else { return false };
        let [inner @ Expr::Closure(..)] = args.as_slice() else { return false };
        matches!(method.as_str(), "map" | "and_then")
            && matches!(strip_paren(receiver), Expr::Path(None, p) if ident_of(p) == Some(name))
            && !has_macro(inner) && !crate::ast_closure::free_vars(inner).iter().any(|var| var == name)
    }

    /// A captureless callable has no stored borrows. A method returning a fixed
    /// associated type can use it without lending the receiver's place to the result.
    pub(crate) fn bk_captureless_callable_receiver(&self, callback: &Expr, name: &str, fields: &[String]) -> bool {
        let Expr::Closure(_, _, _, body, _) = callback else { return false };
        let call = match strip_paren(body) {
            Expr::Block(None, false, block) => {
                let [crate::parse::Stmt::Expr(value, false)] = block.stmts.as_slice() else { return false };
                strip_paren(value)
            }
            call => call,
        };
        let Expr::MethodCall(receiver, method, generics, args, _) = call else { return false };
        if method != "call_mut" || !generics.is_empty() || args.iter().any(|arg| mentions(arg, name) || has_macro(arg)) {
            return false;
        }
        let mut place = strip_paren(receiver);
        let mut path = Vec::new();
        while let Expr::Field(base, field, _) = place {
            path.push(field);
            place = strip_paren(base);
        }
        if !matches!(place, Expr::Path(None, p) if ident_of(p) == Some(name))
            || !fields.iter().eq(path.iter().rev().take(fields.len()).copied())
        {
            return false;
        }
        let Some(ty @ Ty::Struct(id)) = self.peek(receiver).map(|ty| self.strip_refs(ty)) else { return false };
        // A stateless function may be wrapped by an adapter such as a
        // newtype applying the function only to successful results.
        let mut inner = id;
        for _ in 0..8 {
            if self.prog.is_closure(self.prog.base_of(inner)) { break; }
            let data = &self.prog.structs[inner as usize];
            let [(_, Ty::Struct(field), _)] = data.fields.as_slice() else { return false };
            if data.is_enum || data.args.as_slice() != [Ty::Struct(*field)] { return false; }
            inner = *field;
        }
        let Some(closure) = self.prog.closure_of_struct.get(&self.prog.base_of(inner)).and_then(|id| self.prog.closures.get(id)) else { return false };
        if !closure.captures.is_empty() || self.prog.ref_dispatch.contains_key(method)
            || self.prog.multi_blanket_methods.contains(method)
        {
            return false;
        }
        let mut parameters = self.env.params.iter().filter(|(_, value)| *value == ty);
        let (Some((parameter, _)), None) = (parameters.next(), parameters.next()) else { return false };
        let Some((_, bounds)) = self.prog.sigs[self.root as usize].generics.iter().find(|(name, _)| name == parameter) else { return false };
        let mut candidates = super::bound_method_candidates(self.prog, bounds, method);
        let (Some((id, _)), None) = (candidates.next(), candidates.next()) else { return false };
        let sig = &self.prog.sigs[id as usize];
        !sig.is_unsafe && !sig.is_extern && sig.impl_trait.is_none()
            && matches!(sig.params.first(), Some(Ty::Ref(_, Ty::Param(0))))
            && sig.ret_from & (crate::types::OPAQUE_FROM | 1) == 0
            && sig.regions.is_none()
            && matches!(sig.ret, Ty::Assoc(projection) if projection.base == Ty::Param(0) && !projection.name.starts_with("#gat:"))
    }

    /// Follow a known Deref impl only when the current step has no method candidate.
    fn bk_short_receiver_method(&self, mut sid: u32, name: &str) -> Option<(Ty, u32)> {
        for _ in 0..8 {
            let receiver = Ty::Struct(sid);
            if let Some(id) = self.prog.self_method_of(sid, name) {
                return Some((receiver, id));
            }
            if !self.prog.has_deref(sid) || self.prog.method(sid, name).is_some() || self.prog.blanket_method(name).is_some()
                || self.prog.ref_dispatch.contains_key(name) || !self.prog.ref_impl_defaults(name).is_empty()
                || self.prog.user_traits.contains("Deref")
            {
                return None;
            }
            let deref = self.prog.trait_fn_for("Deref", "deref", receiver)?;
            if self.prog.std_method(sid, "deref") != Some(deref) {
                return None;
            }
            let Ty::Struct(target) = self.strip_refs(self.deref_target(sid)?) else { return None };
            sid = target;
        }
        None
    }

    /// Whether no argument of the method call `recv.m(..)` can be given the borrow of its receiver: the method its
    /// receiver's type has (the capture's place, of type place, then the fields recv names past its first `skip`
    /// ones), whose receiver is a reference of an elided region that nothing else names (or no lifetime is written),
    /// neither generic nor a trait's that the program may implement elsewhere. Its result may: the caller discards it
    pub(crate) fn bk_receiver_apart(&self, call: &Expr, place: Ty, skip: usize) -> bool {
        let Expr::MethodCall(recv, method, generics, args, _) = call else { return false };
        // (std's `Clone::clone_from(&mut self, source: &Self)`: its value is `()`, so the receiver's borrow reaches
        // nothing but the receiver (cc's `.map(|(tool, ..)| { name.clone_from(&tool); .. })` with the result returned)
        if method == "clone_from" && generics.is_empty() && args.len() == 1 && self.bk_std_clone_from() {
            return true;
        }
        if !generics.is_empty() || !self.prog.user_trait_methods(method).is_empty() {
            return false;
        }
        let mut fields = vec![];
        let mut b = strip_paren(recv);
        while let Expr::Field(x, f, _) = b {
            fields.push(Proj::Field(f.clone()));
            b = strip_paren(x);
        }
        fields.reverse();
        let mut t = place;
        for f in fields.get(skip..).unwrap_or_default() {
            while let Ty::Ref(_, i) | Ty::Box(i) = t {
                t = *i;
            }
            let Some(u) = self.place_ty(t, std::slice::from_ref(f)) else { return false };
            t = u;
        }
        while let Ty::Ref(_, i) | Ty::Box(i) = t {
            t = *i;
        }
        let Ty::Struct(sid) = t else { return false };
        let Some(id) = self.prog.self_method(sid, method) else { return false };
        let sig = &self.prog.sigs[id as usize];
        sig.has_self && matches!(sig.params.first(), Some(Ty::Ref(..)))
            && !sig.is_extern && !sig.is_unsafe && sig.trait_of.is_none()
            && sig.ret_from & crate::types::OPAQUE_FROM == 0
            && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
            && sig.regions.as_deref().is_none_or(|r| r.slots.first().and_then(|s| s.first()) == Some(&crate::types::R_ELIDED))
    }

    /// Whether `clone_from` is std's `Clone::clone_from` (the prelude's, with no program trait or method of the name
    /// beside it)
    fn bk_std_clone_from(&self) -> bool {
        self.prog.index.get("__exr_clone_from").is_some_and(|&id| self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.prelude_from))
            && !self.prog.user_traits.contains("Clone")
            && !self.prog.names.iter().zip(&self.prog.sigs).any(|(symbol, sig)| {
                let method = symbol.rsplit("::").next().unwrap_or(symbol).split('#').next().unwrap_or(symbol);
                method.trim_start_matches("__ref_") == "clone_from"
                    && sig.impl_trait.as_deref().or(sig.trait_of.as_deref()) != Some("Clone")
            })
    }

    /// An inherent update such as fn merge(&mut self, source: &Self).
    /// The fresh lifetime of source cannot be stored in the receiver.
    pub(crate) fn bk_input_update(&self, call: &Expr, param: &str, input: Ty) -> bool {
        let Ty::Struct(sid) = input else { return false };
        let Expr::MethodCall(receiver, method, generics, actual, _) = call else { return false };
        if !generics.is_empty() || actual.len() != 1
            || !matches!(strip_paren(receiver), Expr::Path(None, p) if ident_of(p) == Some(param))
            || self.prog.is_placeholder(sid) || self.prog.has_deref(sid)
            || self.prog.blanket_method(method).is_some() || self.prog.ref_dispatch.contains_key(method)
            || !self.prog.user_trait_methods(method).is_empty() || !self.prog.ref_impl_defaults(method).is_empty()
        {
            return false;
        }
        let Some(id) = self.prog.self_method_of(sid, method) else { return false };
        let sig = &self.prog.sigs[id as usize];
        !sig.is_extern && !sig.is_unsafe && sig.impl_trait.is_none() && sig.trait_of.is_none()
            && !self.prog.overloads.contains_key(&self.prog.names[id as usize]) && sig.ret == Ty::Unit
            && matches!(sig.params.as_slice(), [Ty::Ref(true, Ty::Struct(a)), Ty::Ref(false, Ty::Struct(b))]
                if a == b && self.prog.base_of(*a) == self.prog.base_of(sid))
            && sig.has_self && match sig.regions.as_deref() {
                Some(r) => r.slots.get(1).and_then(|s| s.first()) == Some(&crate::types::R_ELIDED),
                None => self.prog.adt_regions.get(&self.prog.base_of(sid)).is_none_or(|r| r.lts.is_empty()),
            }
    }

    /// Whether a call's shared argument borrow is separate from what the call can retain.
    pub(crate) fn bk_short_shared_arg(&self, call: &Expr, arg: usize, contents: bool) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT, R_STATIC};

        let callee = match call {
            // `Clone::clone_from(&mut self, source: &Self)` can copy what `Self` holds. It cannot
            // store a borrow of `source` itself. With no receiver type yet, rule out any other method.
            Expr::MethodCall(_, name, generics, args, _) if name == "clone_from" && generics.is_empty() && args.len() == 1 && arg == 0 => {
                return self.bk_std_clone_from();
            }
            Expr::Call(callee, _) => strip_paren(callee),
            _ => return false,
        };
        // Calls such as Tokens::emit(&input, &mut output) can only
        // borrow input for the call if the sink cannot contain references
        // and the signature returns (). A trait declaration suffices here:
        // every implementation must accept the same short receiver borrow.
        if arg == 0 && let Expr::Call(_, args) = call && args.len() == 2 {
            let writes_owned = |sig: &crate::program::FnSig| {
                !sig.is_unsafe && !sig.is_extern && sig.ret == Ty::Unit
                    && matches!(sig.params.as_slice(), [Ty::Ref(false, _), Ty::Ref(true, sink)]
                        if !self.prog.has_param(**sink) && !has_refs(self.prog, **sink, 0))
                    && sig.regions.as_deref().is_none_or(|r| r.slots.first().is_some_and(|s| s.first() == Some(&R_ELIDED)))
            };
            if let Expr::Path(None, path) = callee
                && let [owner, method] = path.segs.as_slice()
                && owner.args.is_empty() && method.args.is_empty()
                && !self.prog.struct_index.contains_key(&owner.name)
                && self.prog.traits.get(&owner.name).is_some_and(|ids| ids.iter().any(|&id| {
                    let sig = &self.prog.sigs[id as usize];
                    sig.has_self && sig.trait_of.as_deref() == Some(&owner.name)
                        && self.prog.names[id as usize].rsplit(':').next() == Some(&method.name)
                        && writes_owned(sig)
                }))
            {
                return true;
            }
            if let Some(id) = self.fn_item(callee)
                && let sig = &self.prog.sigs[id as usize]
                && !sig.has_self && sig.has_body && !sig.is_generic()
                && !self.prog.overloads.contains_key(&self.prog.names[id as usize]) && writes_owned(sig)
            {
                return true;
            }
        }
        let Some(id) = self.fn_item(callee) else { return false };
        let sig = &self.prog.sigs[id as usize];
        // A resolved associated function on a concrete trait impl has the same
        // lifetime evidence as an inherent one. A trait declaration alone
        // cannot tell us which implementation will run.
        if sig.has_self || sig.is_extern || sig.is_unsafe || sig.trait_of.is_some() || !sig.has_body
            || sig.is_generic() || self.prog.overloads.contains_key(self.prog.names[id as usize].as_str())
            || self.prog.item_of[id as usize].is_none_or(|i| i >= self.prog.prelude_from)
            || sig.ret_from >> 63 != 1 || self.bk_ret_from(id, arg)
            || !matches!(sig.params.get(arg), Some(Ty::Ref(false, _)))
        {
            return false;
        }
        let Some(regions) = sig.regions.as_deref() else { return false };
        let Some(codes) = regions.slots.get(arg) else { return false };
        let Some(result) = regions.slots.last() else { return false };
        // An elided parameter lifetime is fresh. Require explicit result regions so no
        // elided return or omitted lifetime argument can refer to that borrow.
        let result = || result.iter().copied().filter(|&code| code != R_ELIDED_ADT);
        codes.first() == Some(&R_ELIDED)
            && (!contents || codes.iter().all(|&code| matches!(code, R_ELIDED | R_ELIDED_ADT))
                && super::regionck::count(self.prog, sig.params[arg], 0) == Some(codes.iter().filter(|&&code| code == R_ELIDED).count()))
            && result().all(|code| code <= R_STATIC)
            && super::regionck::count(self.prog, sig.ret, 0) == Some(result().count())
    }

    /// A mutable argument whose receiver and result cannot retain its borrow or contents.
    pub(crate) fn bk_short_mutable_method_arg(&self, call: &Expr, arg: usize) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT};
        // A direct call like append(&mut buffer, bytes) can only
        // retain the access loan through its result or another argument.
        if let Expr::Call(callee, args) = call
            && let Some(id) = self.fn_item(strip_paren(callee))
        {
            let sig = &self.prog.sigs[id as usize];
            return !sig.has_self && !sig.is_extern && !sig.is_unsafe && sig.has_body
                && !sig.is_generic() && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
                && sig.params.len() == args.len() && sig.ret == Ty::Unit
                && matches!(sig.params.get(arg), Some(Ty::Ref(true, inner)) if !has_refs(self.prog, **inner, 0))
                && sig.params.iter().enumerate().all(|(i, t)| i == arg || matches!(t, Ty::Ref(false, _)) || !has_refs(self.prog, *t, 0))
                && sig.regions.as_deref().is_none_or(|r| r.slots.get(arg).is_some_and(|codes| codes.first() == Some(&R_ELIDED)));
        }
        let Some(id) = self.bk_capture_direct_method(call) else { return false };
        let sig = &self.prog.sigs[id as usize];
        let index = arg + 1;
        // Rule out storing what the argument points to in the receiver or in
        // other arguments. The receiver has only its own reference region.
        if arg != 0 || sig.params.len() != 2 || !matches!(sig.params[index], Ty::Ref(true, _))
            || super::regionck::count(self.prog, sig.params[0], 0) != Some(1)
        {
            return false;
        }
        sig.regions.as_deref().and_then(|r| r.slots.get(index)).is_some_and(|codes| {
            matches!(codes.as_slice(), [R_ELIDED, remaining @ ..] if remaining.iter().all(|code| matches!(*code, R_ELIDED | R_ELIDED_ADT)))
        }) && self.bk_arg_apart(id, index)
    }

    /// A `&mut self` method of the capture's own type whose result borrows nothing of the receiver, and whose other
    /// arguments hold no reference: what the result holds of the receiver is what its value holds, `|| deque.pop_front()`
    /// of a `VecDeque<&T>` (bindgen's `iter.next().or_else(|| constified_variants.pop_front())`)
    pub(crate) fn bk_mut_receiver_result_apart(&self, call: &Expr) -> bool {
        let Expr::MethodCall(receiver, name, generics, args, _) = call else { return false };
        let (sid, reborrow) = match self.peek(receiver) {
            Some(Ty::Struct(sid)) => (sid, false),
            Some(Ty::Ref(true, Ty::Struct(sid))) => (*sid, true),
            _ => return false,
        };
        // (or one whose result and arguments, as the call has them, hold no reference at all: it has nowhere to keep
        // the receiver's borrow, a generic method's too (ttf-parser's `|| match s.read::<Option<Offset16>>()? { .. }`
        // of a `s: Stream<'a>`, whose `fn read<T: FromData>(&mut self) -> Option<T>`))
        if !reborrow && self.peek(call).is_some_and(|t| !has_refs(self.prog, t, 0))
            && args.iter().all(|a| self.peek(a).is_some_and(|t| !has_refs(self.prog, t, 0)))
        {
            return true;
        }
        if !generics.is_empty() || self.prog.is_placeholder(sid) || self.prog.has_deref(sid)
            || self.prog.blanket_method(name).is_some() || self.prog.ref_dispatch.contains_key(name)
            || !self.prog.ref_impl_defaults(name).is_empty() || !self.prog.user_trait_methods(name).is_empty()
        {
            return false;
        }
        // (a generic type's method too, `VecDeque<T>::pop_front`: its own type parameters, not a method's)
        let Some(id) = self.prog.self_method_of(sid, name) else { return false };
        let sig = &self.prog.sigs[id as usize];
        let base = self.prog.base_of(sid);
        if sig.params.len() != args.len() + 1 || sig.is_extern || sig.is_unsafe || sig.impl_trait.is_some() || sig.trait_of.is_some()
            || self.prog.overloads.contains_key(&self.prog.names[id as usize])
            || !matches!(sig.params.first(), Some(Ty::Ref(true, Ty::Struct(s))) if self.prog.base_of(*s) == base)
        {
            return false;
        }
        // A reborrow of *self can end when every lifetime of the
        // result comes from the impl, independently of the reborrow.
        let from_impl = |method: &crate::program::FnSig| method.regions.as_deref().is_some_and(|r| {
            r.slots.first().and_then(|s| s.first()) == Some(&crate::types::R_ELIDED)
                && r.ret_proj.is_empty() && r.slots.get(method.params.len()).is_some_and(|out| {
                    !out.is_empty() && out.iter().all(|&code| code < r.outer)
                })
        });
        // A context helper may return a callback's output parameter:
        // fn run<F: FnOnce(&mut Self) -> T, T>(&mut self, f: F) -> T.
        // Check the actual method item that supplies T in that case.
        if reborrow && let Ty::Param(out) = sig.ret
            && let [plain @ .., Ty::Param(fun)] = &sig.params[1..] && *fun != out
            && plain.iter().all(|&t| !self.prog.has_param(t) && !has_refs(self.prog, t, 0))
            && sig.regions.as_deref().is_some_and(|r| r.slots.first().and_then(|s| s.first()) == Some(&crate::types::R_ELIDED))
            && let Some((result, _)) = sig.generics.get(out as usize)
            && let Some((_, bounds)) = sig.generics.get(*fun as usize)
            && bounds.iter().any(|bound| {
                use crate::types::TySyn;
                matches!(crate::ast_summary::parse_fn_bound(bound), Some((_, inputs, TySyn::Named(output)))
                    if output == *result && matches!(inputs.as_slice(), [TySyn::Ref(true, item)] if matches!(&**item, TySyn::Named(n) if n == "Self")))
            })
            && let Some(f) = args.last() && matches!(strip_paren(f), Expr::Path(..))
            && let Some((cb, target)) = self.callee(f)
            && target.has_self && target.impl_trait.is_none() && target.trait_of.is_none()
            && !self.prog.overloads.contains_key(&self.prog.names[cb as usize])
            && matches!(target.params.as_slice(), [Ty::Ref(true, Ty::Struct(s))] if self.prog.base_of(*s) == base)
            && !target.is_unsafe && !target.is_extern && target.ret_from & crate::types::OPAQUE_FROM == 0
            && from_impl(target)
        {
            return true;
        }
        (!reborrow || from_impl(sig))
            && sig.generics.len() == self.prog.structs[base as usize].generics.len()
            && sig.params[1..].iter().all(|&p| !self.prog.has_param(p) && !has_refs(self.prog, p, 0))
            && sig.ret_from & crate::types::OPAQUE_FROM == 0
            && !self.bk_ret_from(id, 0)
    }

    /// The receiver's access loan cannot reach a result whose regions are static.
    pub(crate) fn bk_static_method_receiver(&self, call: &Expr) -> bool {
        self.bk_capture_direct_method(call).is_some_and(|id| self.static_result(&self.prog.sigs[id as usize]))
    }

    fn bk_capture_direct_method(&self, call: &Expr) -> Option<u32> {
        let Expr::MethodCall(receiver, ..) = call else { return None };
        self.bk_capture_method_on(call, self.peek(receiver)?)
    }

    pub(crate) fn bk_key_comparison(&self, expr: &Expr, input: Ty) -> bool {
        if !matches!(input, Ty::Ref(false, Ty::Str)) { return false; }
        match expr {
            Expr::MethodCall(iter, method, _, _, _) => {
                self.prog.user_trait_methods(method).is_empty()
                    && matches!(self.peek(iter), Some(ty @ Ty::Struct(id))
                        if !self.std_struct_name(id).is_empty() && self.is_iterator_ty(ty))
                    && self.peek(expr) == Some(Ty::Bool)
            }
            Expr::Binary(..) | Expr::Macro(..) => true,
            _ => false,
        }
    }

    /// An elided shared input to an inherent method with &self has a
    /// fresh lifetime. Even an elided output is tied to self, not the key.
    pub(crate) fn bk_lookup_argument(&self, call: &Expr, arg: usize, input: Ty) -> bool {
        let Expr::MethodCall(receiver, ..) = call else { return false };
        let Some(ty) = self.peek(receiver) else { return false };
        if let Ty::Struct(map) = self.strip_refs(ty)
            && matches!(self.std_struct_name(map), "HashMap" | "BTreeMap")
            && matches!(call, Expr::MethodCall(_, method, _, args, _) if matches!(method.as_str(), "get" | "contains_key") && args.len() == 1)
        {
            return true;
        }
        let Some(id) = self.bk_capture_method_on(call, self.strip_refs(ty)) else { return false };
        let sig = &self.prog.sigs[id as usize];
        let index = arg + 1;
        sig.impl_trait.is_none() && sig.trait_of.is_none()
            && matches!(sig.params.first(), Some(Ty::Ref(false, _)))
            && matches!(input, Ty::Ref(false, _)) && sig.params[index] == input
            && super::regionck::count(self.prog, input, 0) == Some(1)
            && sig.regions.as_deref().is_none_or(|r| r.slots.get(index)
                .is_some_and(|codes| codes.as_slice() == [crate::types::R_ELIDED]))
            && sig.ret_from >> 63 == 1 && sig.ret_from & crate::types::OPAQUE_FROM == 0 && !self.bk_ret_from(id, index)
    }

    pub(super) fn bk_capture_method_on(&self, call: &Expr, ty: Ty) -> Option<u32> {
        let Expr::MethodCall(_, name, generics, args, _) = call else { return None };
        let Ty::Struct(sid) = ty else { return None };
        if !generics.is_empty() || self.prog.is_placeholder(sid) || self.prog.has_deref(sid)
            || self.prog.blanket_method(name).is_some() || self.prog.ref_dispatch.contains_key(name)
            || !self.prog.ref_impl_defaults(name).is_empty() || self.prog.user_trait_methods(name).len() > 1
        {
            return None;
        }
        let id = self.prog.self_method_of(sid, name)?;
        let sig = &self.prog.sigs[id as usize];
        (sig.params.len() == args.len() + 1 && !sig.is_generic() && !sig.is_extern && !sig.is_unsafe
            && sig.self_ty == Some(ty) && matches!(sig.params.first(), Some(Ty::Ref(_, inner)) if **inner == ty)
            && !self.prog.overloads.contains_key(&self.prog.names[id as usize])).then_some(id)
    }

    pub(crate) fn bk_push(&mut self, e: Option<Ev>) {
        if let Some(e) = e {
            self.bk_ev(e);
        }
    }

    pub(crate) fn call_moves_capture(&self, e: &Expr, name: &str) -> bool {
        let Expr::Call(func, _) = e else { return false };
        self.bk_rooted_at(func, name).is_some_and(|(_, t)| t.is_some_and(|t| self.consumes_closure(func, t)))
    }

    /// A closure captures the local n: by value it is moved (or copied), by reference it is borrowed (mutably if the
    /// closure assigns it) and the closure holds the loan
    ///
    /// Returns whether the closure holds a copy of the variable of which only the `Copy` parts it uses count: the
    /// code then empties the copy's parts that need dropping, and the variable stays where it was
    /// Edition 2021: whether a closure with no `move` that holds the parameter n by value uses it only through
    /// `&'static` fields of what it points to (`|| drop(&m.a.0)` with `m: &MyStruct<'b>`, `a: &'static Int`,
    /// Bk::static_fields). rustc truncates a capture by reference at its last deref of a shared reference, so its
    /// closure holds `&*m.a`, which is 'static, and nothing of `m`
    /// (closures/2229_closure_analysis/optimization/edge_case_run_pass.rs). Then the parameter is not counted.
    ///
    /// zustc's closure still holds the parameter and reads the field through it, so it must not outlive what the
    /// parameter points to. So this is only for a result with an outlives bound (Bk::ret_outlives: `+ 'static`,
    /// `+ 'a`), which zustc accepted before it checked the callable results. A result that captures no lifetime
    /// (`-> impl Fn() -> u8` before 2024, `use<>`) keeps E0700, which rustc does not give there
    pub(crate) fn bk_static_capture(&self, c: &Expr, n: &str, loc: Loc, t: Ty, by_move: bool, consumes_param: bool) -> bool {
        if !self.bk_on() || !by_move || consumes_param || !self.bk.ret_outlives || self.bk.static_fields.is_empty() || self.edition() < 2021 {
            return false;
        }
        let Expr::Closure(false, _, _, body, _) = c else { return false };
        if !matches!(t, Ty::Ref(false, _)) {
            return false;
        }
        let Some(&l) = self.bk.by_loc.get(&loc) else { return false };
        let mut paths: Vec<(BPlace, Option<Ty>, CapMode, Sp)> = vec![];
        self.bk_cap_paths(body, n, &mut paths);
        let mut own = paths.iter().filter(|x| x.0.local == l).peekable();
        own.peek().is_some() && own.all(|x| self.bk.static_rooted(&x.0))
    }

    pub(crate) fn bk_capture(&mut self, c: &Expr, n: &str, loc: Loc, t: Ty, by_move: bool, consumes_param: bool, static_rooted: bool, field: Option<(&str, Ty)>) -> bool {
        if !self.bk_on() {
            return false;
        }
        let Some(&l) = self.bk.by_loc.get(&loc) else { return false };
        let Expr::Closure(_, _, _, body, sp) = c else { return false };
        let sp = *sp;
        // (edition 2021 closures capture the places they use (`x.a`), not whole variables (RFC 2229))
        let mut paths: Vec<(BPlace, Option<Ty>, CapMode, Sp)> = vec![];
        self.bk_cap_paths(body, n, &mut paths);
        if paths.is_empty() {
            paths.push((BPlace { local: l, proj: vec![] }, Some(t), CapMode::Use, super::SP));
        }
        let move_kw = matches!(c, Expr::Closure(true, ..)) || self.once_env && self.async_move_future == Some(sp);
        // (a parameter the closure uses only through `&'static` fields of what it points to (bk_static_capture): not
        // a source of the closure's value)
        if let Some(("**", _)) = field && self.bk.inner_outlives.contains(&l) {
            let proj = vec![ref_deref(matches!(t, Ty::Ref(true, _)))];
            self.bk_acc_place(BPlace { local: l, proj }, Acc::Read, sp);
            return false;
        }
        let had_src = static_rooted && self.bk.frames.last().is_some_and(|f| f.contains(&Src::Local(l)));
        if (by_move || move_kw || consumes_param) && field.map_or(self.bk.locals[l as usize].refs, |(_, ty)| self.bk_ty(ty).1) && !static_rooted {
            self.bk.cap_held.entry(c as *const Expr as usize).or_default().push(l);
        }
        let let_moved = matches!(t, Ty::Ref(true, _)) && crate::ast_closure::let_moves_capture(c, &[n.to_string()]);
        // (the places of n the body assigns or borrows mutably: those are captured by `&mut`)
        let mut muts: Vec<BPlace> = vec![];
        let mut calls: Vec<BPlace> = vec![];
        self.bk_cap_muts(body, n, &mut muts, &mut calls);
        // (not through an overloaded deref (`|| rc.v.push(1)`): that takes a `&` of rc, and the body has the error)
        muts.retain(|q| !q.proj.contains(&Proj::Over));
        calls.retain(|q| !q.proj.contains(&Proj::Over));
        let assigns = crate::ast_closure::assigns_capture(c, &[n.to_string()]);
        // (unused_mut: a closure that mutates the variable itself, not what a reference in it points to, needs it `mut`)
        if self.bk.lint_mut && muts.iter().chain(&calls).any(|q| q.local == l && q.owned_len() == q.proj.len()) {
            self.bk.mut_used.push(l);
        }
        // (a closure that mutates what it captures, by value or by `&mut`: `FnMut`; one that holds a value that is not
        // `Copy` may move it out of itself (`FnOnce`, called by value): not known here, so not `FnMut` either)
        let ca = c as *const Expr as usize;
        // (a unique borrow through a `&mut` it captures (`|| set(&mut *x)`, `|| foo(x)`) mutates too)
        let unique = |q: &BPlace| q.proj.len() == q.owned_len() + 1 && q.proj.last() == Some(&Proj::Deref(false));
        if (assigns && !muts.is_empty()) || muts.iter().any(|q| q.owned_len() == q.proj.len() || unique(q)) || !calls.is_empty() {
            if !self.bk.fnmut_exprs.contains(&ca) {
                self.bk.fnmut_exprs.push(ca);
            }
        }
        // (a `let` that destructures the capture moves only the parts that are not Copy, both for the closure that
        // may be `FnOnce` and for the one that surely is)
        let prog = self.prog;
        if (by_move || move_kw) && !self.bk_ty(t).0 {
            let owned = |place: &BPlace| place.proj.iter().all(|p| matches!(p, Proj::Field(_) | Proj::Deref(true)));
            let takes = |e: &Expr, names: &[String], pat: Option<&crate::parse::Pat>| {
                if names.is_empty() { return false; }
                let (place, method) = match strip_paren(e) {
                    Expr::Call(..) => return self.call_moves_capture(e, n),
                    Expr::MethodCall(recv, m, _, args, _) => {
                        // Method arguments, unlike the receiver, consume owned
                        // non-Copy values without an implicit borrow.
                        if args.iter().any(|arg| self.bk_rooted_at(arg, n).is_some_and(|(place, ty)| {
                            owned(&place) && ty.is_some_and(|ty| prog.moved_by_name(ty))
                        })) {
                            return true;
                        }
                        (&**recv, Some(m))
                    }
                    place @ (Expr::Path(..) | Expr::Field(..)) => (place, None),
                    place @ Expr::Unary(op, _, _) if op == "*" => (place, None),
                    // A for loop takes its iterable by value through IntoIterator.
                    Expr::For(_, _, it, _) => (strip_paren(it), None),
                    _ => return false,
                };
                let Some((p, Some(pt))) = self.bk_rooted_at(place, n) else { return false };
                if !owned(&p) { return false; }
                if let Some(m) = method {
                    // (std's by-value methods of a `Box<str>` / `Box<[T]>`: `|| old.into_boxed_bytes()` is `FnOnce`)
                    if matches!(pt, Ty::Box(Ty::Str | Ty::Slice(_))) {
                        if !prog.method_takes_self(pt, m, self.edition()) { return false; }
                        return pat.map_or_else(|| !self.bk.ty_info.get(&pt).map_or_else(|| is_copy(prog, pt, 0), |i| i.0), |pat| pat_moves(prog, pat, pt, 0));
                    }
                    // (a box's value or the box itself: `|| boxed.run()` of a `run(self)`, `|| for x in
                    // boxed.into_iter() {}`)
                    // (an array of Copy items is copied out)
                    if matches!(pt, Ty::Box(_)) || matches!(pt, Ty::Array(..)) && m == "into_iter" {
                        return prog.method_takes_self(pt, m, self.edition()) && (matches!(pt, Ty::Box(_)) || !is_copy(prog, pt, 0));
                    }
                    let Ty::Struct(sid) = pt else { return false };
                    let by_value = |id: u32| {
                        let sig = &prog.sigs[id as usize];
                        sig.has_self && matches!(sig.params.first(), Some(Ty::Struct(_)))
                    };
                    let moves_receiver = match prog.self_method_of(sid, m) {
                        Some(id) => by_value(id),
                        None if matches!(m.as_str(), "into" | "try_into" | "into_iter") => prog.method_takes_self(pt, m, self.edition()),
                        None => prog.pinned_method_takes_self(pt, m)
                            || prog.self_default_method(sid, m).map_or_else(|| prog.placeholder_method_takes_self(sid, m), by_value),
                    };
                    if !moves_receiver { return false; }
                }
                pat.map_or_else(|| !self.bk.ty_info.get(&pt).map_or_else(|| is_copy(prog, pt, 0), |i| i.0), |pat| pat_moves(prog, pat, pt, 0))
            };
            let moves = crate::ast_closure::moves_capture_places(c, &[n.to_string()], &takes);
            // Moving the environment into an async closure does not
            // by itself make a call consume that environment. Only a
            // move within the generated future makes it AsyncFnOnce.
            let inner = crate::ast_closure::async_closure_inner(c);
            let moves = if let Some(inner) = inner.filter(|_| move_kw) {
                crate::ast_closure::moves_capture_places(inner, &[n.to_string()], &takes)
            } else {
                moves
            };
            let async_moves = inner.is_some() && moves;
            if !self.bk.fnonce_exprs.contains(&ca) && (moves || self.bk_may_consume(body, n)) { self.bk.fnonce_exprs.push(ca); }
            if moves && !self.bk.fnonce_sure.contains(&ca) { self.bk.fnonce_sure.push(ca); }
            if async_moves && !self.bk.async_once.iter().any(|x| x.0 == ca && x.1 == n) { self.bk.async_once.push((ca, n.to_string())); }
        }
        for (p, pt, mode, _) in &mut paths {
            // (stop at an index, and a move closure at a deref: it captures the reference. So does a shared reference held by
            // value (edition 2021's capture of `*h` used through a deref, ClosureSyn::deref): a copy of the reference)
            let shared_copy = by_move && matches!(t, Ty::Ref(false, _));
            let cut = p.proj.iter().position(|x| matches!(x, Proj::Index | Proj::Over) || (move_kw || shared_copy) && matches!(x, Proj::Deref(_) | Proj::Shr));
            if let Some(i) = cut {
                p.proj.truncate(i);
                *pt = None;
            }
            // (the body borrows uniquely only through the `&mut` p is (`s.put(x)`, `foo(x)` with `x: &mut u32`): the
            // capture is of `*x`, which borrowing mutably needs no `mut x`)
            if !move_kw && *mode == CapMode::Use && !by_move {
                // (or a `&mut self` method called on a place through it, `tool.args.push(x)` beside `f(tool)` where a
                // `&Tool` is expected (cc's `push_if_supported`): the unique borrow is of `*tool` too)
                let through = |q: &&BPlace| q.local == p.local && q.proj.len() > p.proj.len() && q.proj.starts_with(&p.proj) && q.proj[p.proj.len()] == Proj::Deref(false);
                let q = muts.iter().find(|q| unique(q) && q.local == p.local && q.proj.len() == p.proj.len() + 1 && q.proj.starts_with(&p.proj)).cloned().or_else(|| {
                    matches!(*pt, Some(Ty::Ref(true, _))).then(|| calls.iter().find(through)).flatten().map(|_| {
                        let mut d = p.clone();
                        d.proj.push(Proj::Deref(false));
                        d
                    })
                });
                if let Some(q) = q {
                    if !muts.iter().chain(&calls).any(|r| r.local == p.local && r.proj.len() <= p.proj.len() && overlap(r, p)) {
                        *pt = match *pt {
                            Some(Ty::Ref(_, i)) => Some(*i),
                            _ => None,
                        };
                        *p = q;
                    }
                }
            }
            if move_kw {
                *mode = (*mode).max(CapMode::Val);
            } else if *mode == CapMode::Use {
                // (a use that is not a pattern: acg's analysis says whether the closure takes the value)
                // (`&mut x` of what the closure owns no reference to (`|| { &mut my_var; }`) is a `&mut` capture too)
                // (`&mut *x` through a reference the closure captures (`|| set(&mut *x)`): a unique borrow of `*x`, so
                // a `&mut` capture of it too (E0596 through a `&`; two such closures at once conflict))
                // (not by what it writes behind a `&mut` it is (`self.area(); self.base = x`, taffy's
                // `grid_area_size_cached`): that is a unique borrow of `*self`, kept below, the variable only read)
                let behind = |q: &BPlace| matches!(*pt, Some(Ty::Ref(true, _))) && q.local == p.local && q.proj.len() > p.proj.len() + 1
                    && q.proj.starts_with(&p.proj) && q.proj[p.proj.len()] == Proj::Deref(false);
                let m = muts.iter().any(|q| overlap(q, p) && !behind(q) && (assigns || q.owned_len() == q.proj.len() || q.proj.len() == q.owned_len() + 1))
                    || calls.iter().any(|q| overlap(q, p) && !behind(q));
                *mode = if by_move { CapMode::Val } else if m { CapMode::RefMut } else { CapMode::Ref };
            }
        }
        // (before edition 2021 a closure captures whole variables, not the places it uses: `|| &self.number`
        // borrows `self`, which conflicts with `self.thing.bar(..)`'s `&mut` (nll/issue-51268.rs). A unique borrow
        // through a `&mut` variable (`|| self.n += 1`) stays of `*self`: it needs no `mut self`. In a closure's body,
        // a variable the closure holds by reference is `*x` of its reference (nll/issue-40510-4.rs))
        if self.edition() < 2021 {
            let base = self.bk.locals[l as usize].via_ref as usize;
            // Merge reads into a unique reborrow when the closure also writes through the reference.
            // Otherwise a shorter read of the binding takes precedence and is mistaken for a mutable borrow of it.
            let reborrow = matches!(t, Ty::Ref(true, _))
                && paths.iter().any(|(p, _, mode, _)| p.local == l && *mode == CapMode::RefMut && p.proj.get(base) == Some(&Proj::Deref(false)))
                && !muts.iter().chain(&calls).any(|p| p.local == l && p.proj.len() <= base);
            for (p, pt, mode, _) in &mut paths {
                if p.local != l || p.proj.len() < base || (base == 1 && p.proj[0] != Proj::Deref(false)) {
                    continue;
                }
                if reborrow && matches!(*mode, CapMode::Ref | CapMode::RefMut) {
                    p.proj.truncate(base);
                    p.proj.push(Proj::Deref(false));
                    *pt = if let Ty::Ref(_, inner) = t { Some(*inner) } else { None };
                } else if p.proj.len() > base {
                    p.proj.truncate(base);
                    *pt = Some(t);
                }
            }
        }
        // (a closure that holds the capture by value holds all of the variable: the code copies it whole into the
        // closure. Of a variable that needs dropping, the parts the body uses (rustc's captures) are not all that
        // is held: a part used after the closure would be dropped twice, by the closure and where it is used.
        // When the body uses only `Copy` parts and the rest can be emptied (no `Drop` impl of the program's in it),
        // the closure's copy is emptied of the rest and the variable stays where it was, as in rustc. Otherwise
        // the variable is moved, all of it. A type with a `Drop` impl of the program's is left to the parts:
        // rustc does not let them be moved out of it)
        let mut copy_cap = false;
        if let Some((field, ty)) = field {
            let at = paths.iter().map(|x| x.3).find(|pos| pos.line != 0).unwrap_or(super::SP);
            // (a dotted path, `inner.zone`, is a field of each field before it)
            let (proj, mode) = match field {
                "*" => (vec![Proj::Deref(false)], CapMode::Ref),
                "**" => (vec![ref_deref(matches!(t, Ty::Ref(true, _))), Proj::Shr], CapMode::Ref),
                _ => (field.split('.').map(|part| Proj::Field(part.to_owned())).collect(), CapMode::Val),
            };
            paths = vec![(BPlace { local: l, proj }, Some(ty), mode, at)];
        } else if (by_move || move_kw) && !self.bk_ty(t).0 && self.needs_drop(t) {
            let used: Vec<&(BPlace, Option<Ty>, CapMode, Sp)> = paths.iter().filter(|x| x.0.local == l).collect();
            let parts = !used.is_empty() && used.iter().all(|x| !x.0.proj.is_empty() && x.0.proj.iter().all(|p| matches!(p, Proj::Field(_))) && x.1.is_some_and(|pt| self.bk_ty(pt).0));
            if parts && self.zeroable(t) || self.holds_copied_parts(c, n, t) {
                copy_cap = true;
            // Preserve a mixed pattern's borrows alongside its moves so
            // returning the closure still checks the borrowed fields.
            } else if !parts && (move_kw || !used.iter().any(|x| x.2 == CapMode::Ref && !x.0.proj.is_empty())) {
                let at = paths.iter().map(|x| x.3).find(|a| a.line != 0).unwrap_or(super::SP);
                paths = vec![(BPlace { local: l, proj: vec![] }, Some(t), CapMode::Val, at)];
            }
        }
        paths.sort_by_key(|p| p.0.proj.len());
        // (and the first use of the kept place itself, which a part's stronger use does not replace)
        // (with the mode of the kept place's own use, before a part's stronger one)
        let mut keep: Vec<(BPlace, Option<Ty>, CapMode, Sp, Sp, CapMode)> = vec![];
        for (p, pt, mode, at) in paths {
            if p.local != l {
                continue;
            }
            match keep.iter_mut().find(|k| prefix(&k.0.proj, &p.proj)) {
                Some(k) => {
                    if mode > k.2 {
                        k.2 = mode;
                        k.3 = at;
                    }
                }
                None => keep.push((p, pt, mode, at, at, mode)),
            }
        }
        for (mut p, pt, mode, at, path_at, own_mode) in keep {
            // (the use in the body, for a mutability error; the closure itself otherwise)
            let at = if at.line == 0 { sp } else { at };
            let pt = if p.proj.is_empty() { Some(t) } else { pt };
            if mode >= CapMode::Val {
                // (a `&mut` held by value is moved into the closure: the borrow check counts it as Copy for the
                // reborrows of passing it, which a capture is not (`move || *r = 1`, `|| { let bar = r; }`, a
                // pattern's binding of it, ValMove). Passed as an argument, it may be reborrowed
                // (`drop::<&mut U>(r)`): not followed)
                // (a call of a parameter declared `F: FnOnce` consumes F in the generic body. Instantiating F
                // with a Copy closure does not turn this capture into a borrow of the parameter's slot.)
                // Any loans held by the captured value are tracked separately in cap_held.
                // A non-move outer closure can store a copy of a parameter it
                // borrows. When a nested closure also copies it, the loan
                // belongs to the outer environment, not its invocation.
                let copied_capture = by_move && p.proj.is_empty()
                    && (t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char))
                    && self.bk.cap_vals.contains(&l)
                    && self.borrowing_closure.and_then(|id| self.prog.closures.get(&id)).is_some_and(|cd| {
                        cd.captures.iter().zip(&cd.param_caps).any(|(name, &param)| name == n && param != 0)
                    });
                let capture_by_value = move_kw || consumes_param || copied_capture;
                let moved = move_kw || let_moved || mode == CapMode::ValMove;
                let copy = pt.is_none_or(|t| self.bk_ty(t).0 && !(matches!(t, Ty::Ref(true, _)) && moved));
                // (a copy a closure with no `move` holds of what it only reads: rustc's closure borrows it. Not of a
                // reference: one passed where a reference is expected is reborrowed (`f(b)` is `f(&*b)`), and the
                // closure holds a copy of it then (rustc's capture of `*b` by reference, truncated))
                // (a `&mut` passed as an argument is reborrowed (`look(x)` is `look(&*x)`, `foo(x)` is
                // `foo(&mut *x)`): the closure borrows `*x`, uniquely when the body passes it where a `&mut` goes.
                // A borrow of `*x` that conflicts is E0500 / E0502)
                if copy && !move_kw && matches!(pt, Some(Ty::Ref(true, _))) {
                    self.bk_acc_place(p.clone(), Acc::Read, sp);
                    let mut q = p;
                    q.proj.push(Proj::Deref(false));
                    let uniq = muts.iter().any(|m| *m == q);
                    let ln = self.bk.loans.len() as u32;
                    if path_at.line != 0 {
                        self.bk.cap_path_at.insert(ln, path_at);
                    }
                    self.bk.cap_loans.entry(c as *const Expr as usize).or_default().push(ln);
                    self.bk.loans.push(Loan { place: q.clone(), mutable: uniq, sp, at, quiet: false, capture: true });
                    self.bk_ev(Ev::Acc(q, Acc::Borrow(ln), sp));
                    self.bk.src(Src::Loan(ln));
                    continue;
                }
                let reads_slot = matches!(pt, Some(Ty::Ref(false, _))) && p.proj.is_empty()
                    && Self::bk_reads_reference_slot(body, n);
                if !(copy && !capture_by_value && (reads_slot || pt.is_some_and(|t| !matches!(t, Ty::Ref(..) | Ty::Ptr(..) | Ty::Fn(_))))) {
                    self.bk_acc_place(p, if copy { Acc::Read } else { Acc::Move }, sp);
                    continue;
                }
            }
            // A capture already held by reference also borrows through the enclosing environment.
            if p.proj.is_empty() && self.bk.locals[l as usize].via_ref {
                p.proj.push(Proj::Deref(false));
            } else if p.proj.is_empty() && !move_kw && mode == CapMode::RefMut && own_mode < CapMode::RefMut && matches!(pt, Some(Ty::Ref(true, _))) {
                // (a `&mut` the body reborrows (`self.area()`) and writes through (`self.cache = ..`): the closure
                // borrows `*self` uniquely, as rustc's capture of the place behind it, not the variable itself, which
                // need not be declared `mut` (taffy's `grid_area_size_cached`))
                p.proj.push(Proj::Deref(false));
            }
            let ln = self.bk.loans.len() as u32;
            if path_at.line != 0 {
                self.bk.cap_path_at.insert(ln, path_at);
            }
            self.bk.cap_loans.entry(c as *const Expr as usize).or_default().push(ln);
            self.bk.loans.push(Loan { place: p.clone(), mutable: mode == CapMode::RefMut, sp, at, quiet: false, capture: true });
            self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
            self.bk.src(Src::Loan(ln));
        }
        if self.bk.locals[l as usize].refs && !static_rooted {
            self.bk.src(Src::Local(l));
        }
        if static_rooted
            && !had_src
            && let Some(f) = self.bk.frames.last_mut()
        {
            f.retain(|s| *s != Src::Local(l));
        }
        copy_cap
    }

    pub(crate) fn bk_rooted_at_pub(&self, e: &Expr, n: &str) -> Option<(BPlace, Option<Ty>)> {
        self.bk_rooted_at(e, n)
    }

    /// A place rooted at the variable n (`n`, `n.a`, `*n.b`)
    fn bk_rooted_at(&self, e: &Expr, n: &str) -> Option<(BPlace, Option<Ty>)> {
        let mut root = e;
        loop {
            match root {
                Expr::Paren(x) | Expr::Field(x, _, _) => root = x,
                Expr::Unary(op, x, _) if op == "*" => root = x,
                _ => break,
            }
        }
        match root {
            Expr::Path(_, p) if ident_of(p) == Some(n) => self.bk_place(e),
            _ => None,
        }
    }

    /// The parts of the place (base, of type t) that the pattern binds or looks at, and how
    fn bk_pat_cap(&self, pat: &Pat, base: &BPlace, t: Option<Ty>, sp: Sp, out: &mut Vec<(BPlace, Option<Ty>, CapMode, Sp)>) {
        let field = |b: &BPlace, name: String| {
            let mut b = b.clone();
            b.proj.push(Proj::Field(name));
            b
        };
        // (a unit struct (`Unit`, a pattern that names it): nothing to test, nothing captured)
        let unit = |n: &str| matches!(t, Some(Ty::Struct(sid)) if { let sd = &self.prog.structs[sid as usize]; !sd.is_enum && sd.fields.is_empty() && sd.name == n });
        match pat {
            Pat::Wild | Pat::Rest => {}
            Pat::Ident(false, false, n, None) if unit(n) => {}
            Pat::Path(p) if p.segs.last().is_some_and(|s| unit(&s.name)) => {}
            Pat::Ident(by_ref, m, _, None) => {
                let mode = match (by_ref, m) {
                    (true, true) => CapMode::RefMut,
                    (true, false) => CapMode::Ref,
                    // (a `&mut` bound by value is moved out, which is_copy does not tell)
                    _ if matches!(t, Some(Ty::Ref(true, _))) => CapMode::ValMove,
                    // (a Copy value bound by value is read: captured by reference)
                    _ if t.is_some_and(|t| is_copy(self.prog, t, 0)) => CapMode::Ref,
                    _ if t.is_some() => CapMode::Val,
                    _ => CapMode::Use,
                };
                out.push((base.clone(), t, mode, sp));
            }
            Pat::Tuple(ps) if !ps.iter().any(|p| matches!(p, Pat::Rest)) || matches!(ps.last(), Some(Pat::Rest)) => {
                let fields = match t {
                    Some(Ty::Struct(sid)) if self.prog.is_tuple(sid) => Some(self.prog.structs[sid as usize].fields.clone()),
                    _ => None,
                };
                for (i, p) in ps.iter().enumerate() {
                    if matches!(p, Pat::Rest) {
                        break;
                    }
                    let ft = fields.as_ref().and_then(|f| f.get(i)).map(|f| f.1);
                    let name = fields.as_ref().and_then(|f| f.get(i)).map(|f| f.0.clone()).unwrap_or_else(|| i.to_string());
                    self.bk_pat_cap(p, &field(base, name), ft, sp, out);
                }
            }
            Pat::TupleStruct(path, ps) if !ps.iter().any(|p| matches!(p, Pat::Rest)) => {
                let Some(Ty::Struct(sid)) = t else {
                    out.push((base.clone(), t, CapMode::Use, sp));
                    return;
                };
                let sd = &self.prog.structs[sid as usize];
                let vname = path.segs.last().map(|s| s.name.as_str()).unwrap_or("");
                // (a struct, or an enum of one variant: the fields are captured one by one)
                let (fields, prefix) = if !sd.is_enum {
                    (sd.fields.clone(), None)
                } else {
                    match sd.variants.iter().find(|v| v.name == vname) {
                        Some(v) => (v.fields.clone(), Some(v.name.clone())),
                        None => {
                            out.push((base.clone(), t, CapMode::Use, sp));
                            return;
                        }
                    }
                };
                let mut sub = vec![];
                for (p, f) in ps.iter().zip(&fields) {
                    let name = match &prefix {
                        Some(v) => format!("{v}::{}", f.0),
                        None => f.0.clone(),
                    };
                    self.bk_pat_cap(p, &field(base, name), Some(f.1), sp, &mut sub);
                }
                if sd.is_enum && (sd.variants.len() > 1 || self.prog.non_exhaustive.get(&self.prog.base_of(sid)).is_some_and(|attrs| attrs.contains(&None))) {
                    // (the discriminant is read: the whole place, as strongly as its parts are used)
                    let mode = sub.iter().map(|x| x.2).max().unwrap_or(CapMode::Ref).max(CapMode::Ref);
                    out.push((base.clone(), t, mode, sp));
                } else {
                    out.extend(sub);
                }
            }
            // (a struct's fields, or those of an enum's variant, by name: `SStruct { b, .. }` captures `x.b` only)
            Pat::Struct(path, fps, _) => {
                let Some(Ty::Struct(sid)) = t else {
                    out.push((base.clone(), t, CapMode::Use, sp));
                    return;
                };
                let sd = &self.prog.structs[sid as usize];
                let vname = path.segs.last().map(|s| s.name.as_str()).unwrap_or("");
                let (fields, prefix) = if !sd.is_enum {
                    (sd.fields.clone(), None)
                } else {
                    match sd.variants.iter().find(|v| v.name == vname) {
                        Some(v) => (v.fields.clone(), Some(v.name.clone())),
                        None => {
                            out.push((base.clone(), t, CapMode::Use, sp));
                            return;
                        }
                    }
                };
                let mut sub = vec![];
                for (fname, p) in fps {
                    let Some(f) = fields.iter().find(|f| f.0 == *fname) else {
                        out.push((base.clone(), t, CapMode::Use, sp));
                        return;
                    };
                    let name = match &prefix {
                        Some(v) => format!("{v}::{}", f.0),
                        None => f.0.clone(),
                    };
                    self.bk_pat_cap(p, &field(base, name), Some(f.1), sp, &mut sub);
                }
                // (a union's capture is of the union, not of a field (the fields overlap: `u.b` is `u.a`); none where
                // the pattern captures nothing (`U { a: _ }`))
                let union = self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name);
                if sd.is_enum && sd.variants.len() > 1 || union && !sub.is_empty() {
                    let mode = sub.iter().map(|x| x.2).max().unwrap_or(CapMode::Ref).max(CapMode::Ref);
                    out.push((base.clone(), t, mode, sp));
                } else {
                    out.extend(sub);
                }
            }
            Pat::Slice(ps) if ps.iter().all(|p| matches!(p, Pat::Wild | Pat::Rest)) => {}
            Pat::Slice(ps) => {
                // (the whole array, as strongly as its elements are bound)
                let et = match t {
                    Some(Ty::Array(e, _)) => Some(*e),
                    _ => None,
                };
                let mut sub = vec![];
                for p in ps {
                    self.bk_pat_cap(p, base, et, sp, &mut sub);
                }
                let mode = sub.iter().map(|x| x.2).max().unwrap_or(CapMode::Ref).max(CapMode::Ref);
                out.push((base.clone(), t, mode, sp));
            }
            Pat::Ident(true, m, _, Some(_)) => out.push((base.clone(), t, if *m { CapMode::RefMut } else { CapMode::Ref }, sp)),
            // (the unit variant of an enum of one variant: nothing to test, so nothing read (edition 2021 captures
            // nothing for `match sv { SingleVariant::A => .. }`). Not a constant, which compares the value: of the
            // enum (`E::ZERO`), of another type with the variant's name (`Other::V`), or in scope by itself)
            Pat::Path(p)
                if matches!(t, Some(Ty::Struct(sid)) if {
                    let sd = &self.prog.structs[sid as usize];
                    let ename = &self.prog.structs[self.prog.base_of(sid) as usize].name;
                    let ename = ename.rsplit("::").next().unwrap_or(ename);
                    let n = p.segs.len();
                    let qual = match n {
                        0 => false,
                        1 => self.prog.const_index.get(p.segs[0].name.as_str()).is_none(),
                        // (the enum, `Self`, or a type alias of the enum (`type A = E;`, `A::V`))
                        _ => {
                            let q = p.segs[n - 2].name.as_str();
                            q == ename
                                || q == "Self"
                                || self.prog.aliases.get(q).is_some_and(|(_, ty)| {
                                    matches!(ty, crate::types::TySyn::Named(a) | crate::types::TySyn::App(a, _) if a.rsplit("::").next() == Some(ename))
                                })
                        }
                    };
                    sd.is_enum && sd.variants.len() == 1 && sd.variants[0].fields.is_empty() && qual && p.segs.last().is_some_and(|s| s.name == sd.variants[0].name)
                }) => {}
            Pat::Lit(_) | Pat::Range(..) | Pat::Path(_) => out.push((base.clone(), t, CapMode::Ref, sp)),
            // (a pattern not followed into: borrowed mutably if it binds a part by `ref mut`, else as the body uses it)
            _ if crate::ast_closure::binds_ref_mut(pat) => out.push((base.clone(), t, CapMode::RefMut, sp)),
            _ => out.push((base.clone(), t, CapMode::Use, sp)),
        }
    }

    /// The places rooted at n that the closure body assigns (`n.a = ..`, `n += 1`) or borrows mutably (`&mut n.b`)
    fn bk_cap_muts(&self, e: &Expr, n: &str, out: &mut Vec<BPlace>, calls: &mut Vec<BPlace>) {
        // (a `&mut` of the capture passed where a `&mut` is expected (`foo(x)` with `x: &mut u32`, `fn foo(_: &mut
        // u32)`): reborrowed, a unique borrow of `*x`. Not where a `&` is: a shared reborrow)
        let params: Option<(&[Expr], &[Ty])> = match e {
            Expr::Call(f, args) => match strip_paren(f) {
                Expr::Path(None, fp) if ident_of(fp).is_none_or(|id| self.lookup(id).is_none()) => {
                    self.prog.fn_by_p(&crate::program::PPath::of(fp), self.self_sid).map(|id| (&args[..], &self.prog.sigs[id as usize].params[..]))
                }
                _ => None,
            },
            Expr::MethodCall(r, m, _, args, _) => match self.bk_rooted_at(r, n).and_then(|x| x.1).or_else(|| self.peek(r)).map(|t| self.strip_refs(t)) {
                Some(Ty::Struct(sid)) => self.prog.self_method_of(sid, m).or_else(|| self.prog.applicable_self_default_method(sid, m)).map(|id| (&args[..], self.prog.sigs[id as usize].params.get(1..).unwrap_or(&[]))),
                _ => None,
            },
            _ => None,
        };
        if let Some((args, ps)) = params {
            for (a, pt) in args.iter().zip(ps) {
                if !matches!(pt, Ty::Ref(true, _)) {
                    continue;
                }
                if let Some((mut p, Some(Ty::Ref(true, _)))) = self.bk_rooted_at(strip_paren(a), n) {
                    p.proj.push(Proj::Deref(false));
                    out.push(p);
                }
            }
        }
        match e {
            Expr::Assign(l, _, _) | Expr::AssignOp(_, l, _, _) | Expr::Ref(true, l) => {
                // (`v[1] = 4`: v itself, as the capture stops at an index; through a `&mut` v, what it points to,
                // `spans[i] = x` with `spans: &mut [Span]` (syn's token.rs), a unique borrow of `*spans`)
                let mut l = &**l;
                let mut indexed = false;
                while let Expr::Index(b, _, _) = strip_paren(l) {
                    l = b;
                    indexed = true;
                }
                if let Some((mut p, t)) = self.bk_rooted_at(l, n) {
                    // (not where the place is through a reference already: a variable an outer closure holds by
                    // reference is `*spans`, whose unique borrow that is)
                    if indexed && matches!(t, Some(Ty::Ref(true, _))) && p.owned_len() == p.proj.len() {
                        p.proj.push(Proj::Deref(false));
                    }
                    out.push(p);
                }
            }
            // (a call of a captured closure that is `FnMut` (`tick1()`): it is borrowed by `&mut` for the call, so
            // captured by `&mut`)
            Expr::Call(f, _) => {
                if let Some((p, Some(Ty::Struct(sid)))) = self.bk_rooted_at(strip_paren(f), n) {
                    if p.proj.is_empty() && self.bk.fnmut.contains(&Ty::Struct(sid)) {
                        calls.push(p);
                    }
                }
            }
            // (a `&mut self` method of the place (`v.push(4)`): captured by `&mut`)
            Expr::MethodCall(r, m, ..) => {
                if let Some((mut p, Some(t))) = self.bk_rooted_at(r, n) {
                    let mut_self = |id: u32| {
                        let sig = &self.prog.sigs[id as usize];
                        sig.has_self && matches!(sig.params.first(), Some(Ty::Ref(true, _)))
                    };
                    if let Ty::Struct(sid) = t
                        && self.prog.self_method_of(sid, m).or_else(|| self.prog.applicable_self_default_method(sid, m)).is_some_and(mut_self)
                    {
                        calls.push(p);
                    } else if let Ty::Ref(true, Ty::Struct(sid)) = t
                        && self.prog.self_method_of(*sid, m).is_some_and(|id| self.prog.sigs[id as usize].impl_trait.is_none() && mut_self(id))
                    {
                        // The implicit mutable reborrow is of the referent, including when another call uses a field.
                        p.proj.push(Proj::Deref(false));
                        out.push(p);
                    }
                }
            }
            Expr::Macro(path, g, _) => {
                for a in crate::ast_closure::macro_value_args(path, g).unwrap_or_default() {
                    self.bk_cap_muts(&a, n, out, calls);
                }
                return;
            }
            // (a pattern that binds a part of the place by `ref mut` (`let (ref mut x, _) = p;`): a mutable borrow
            // of it)
            Expr::Match(x, arms) if arms.iter().any(|a| crate::ast_closure::binds_ref_mut(&a.pat)) => {
                if let Some((p, t)) = self.bk_rooted_at(x, n) {
                    for a in arms.iter().filter(|a| crate::ast_closure::binds_ref_mut(&a.pat)) {
                        self.bk_ref_mut_parts(&a.pat, &p, t, out);
                    }
                }
            }
            Expr::Let(pat, x) if crate::ast_closure::binds_ref_mut(pat) => {
                if let Some((p, t)) = self.bk_rooted_at(x, n) {
                    self.bk_ref_mut_parts(pat, &p, t, out);
                }
            }
            Expr::Block(_, _, b) => {
                for st in &b.stmts {
                    match st {
                        crate::parse::Stmt::Let(pat, _, init, els, ..) => {
                            if let Some(x) = init {
                                if crate::ast_closure::binds_ref_mut(pat)
                                    && let Some((p, t)) = self.bk_rooted_at(x, n)
                                {
                                    self.bk_ref_mut_parts(pat, &p, t, out);
                                }
                                self.bk_cap_muts(x, n, out, calls);
                            }
                            if let Some(els) = els {
                                self.bk_cap_muts(&Expr::Block(None, false, els.clone()), n, out, calls);
                            }
                            if crate::ast_closure::pat_binds_name_pub(pat, n) {
                                break;
                            }
                        }
                        crate::parse::Stmt::Expr(x, _) => self.bk_cap_muts(x, n, out, calls),
                        _ => {}
                    }
                }
                return;
            }
            _ => {}
        }
        crate::ast_closure::each_capture_child(e, n, &mut |child, pat| {
            if matches!(e, Expr::Match(..)) && pat.is_some() {
                return;
            }
            if let Some(pat) = pat.filter(|pat| crate::ast_closure::binds_ref_mut(pat))
                && let Some((place, ty)) = self.bk_rooted_at(child, n)
            {
                self.bk_ref_mut_parts(pat, &place, ty, out);
            }
            self.bk_cap_muts(child, n, out, calls);
        });
    }

    /// The parts of the place p (of type t) that the pattern binds by `ref mut` (`p.0` of `let (ref mut x, _) = p;`):
    /// what the closure borrows mutably. All of p when the pattern's parts are not followed
    fn bk_ref_mut_parts(&self, pat: &Pat, p: &BPlace, t: Option<Ty>, out: &mut Vec<BPlace>) {
        let mut v = vec![];
        self.bk_pat_cap(pat, p, t, super::SP, &mut v);
        let n0 = out.len();
        // (a part the patterns are not followed into that binds by `ref mut` (`S { value: ref mut y }`) is RefMut
        // too (bk_pat_cap); one that does not (`S { value: ref y }`) keeps its own mode)
        out.extend(v.into_iter().filter(|x| x.2 == CapMode::RefMut && x.0.local == p.local).map(|x| x.0));
        if out.len() == n0 {
            out.push(p.clone());
        }
    }

    /// Whether a closure's body may take its capture n by value, beyond what moves_capture sees: a method of it that
    /// takes `self` (or one not known), a pattern that binds a part of it by value (`match n { Some(x) => .. }`), in a
    /// macro's arguments too
    fn bk_may_consume(&self, e: &Expr, n: &str) -> bool {
        match e {
            Expr::MethodCall(r, m, ..) => {
                if let Some((_, rt)) = self.bk_rooted_at(r, n) {
                    let by_value = match rt {
                        Some(Ty::Struct(sid)) => self.prog.self_method_of(sid, m).or_else(|| self.prog.self_default_method(sid, m)).is_none_or(|id| {
                            let sg = &self.prog.sigs[id as usize];
                            !(sg.has_self && matches!(sg.params.first(), Some(Ty::Ref(..))))
                        }),
                        Some(Ty::Ref(..)) => false,
                        _ => true,
                    };
                    if by_value {
                        return true;
                    }
                }
            }
            Expr::Match(x, arms) => {
                if self.bk_rooted_at(x, n).is_some() && arms.iter().any(|a| crate::ast_closure::binds_by_value(&a.pat)) {
                    return true;
                }
            }
            Expr::Let(p, x) => {
                if self.bk_rooted_at(x, n).is_some() && crate::ast_closure::binds_by_value(p) {
                    return true;
                }
            }
            Expr::Macro(_, g, _) => {
                return crate::ast_closure::macro_args(g).unwrap_or_default().iter().any(|a| self.bk_may_consume(a, n));
            }
            _ => {}
        }
        let mut found = false;
        crate::ast_closure::each_child_pub(e, &mut |c| {
            if !found && self.bk_may_consume(c, n) {
                found = true;
            }
        });
        found
    }

    /// Passing a shared reference as an explicitly identical type needs
    /// no reborrow. The closure then captures the binding itself. An
    /// elided lifetime in the turbofish still permits a shorter reborrow.
    fn capture_same_reference(&self, f: &Expr, arg: &Expr, n: &str, idx: usize) -> Option<(BPlace, Ty)> {
        use crate::parse::{GArg, Ty as P};
        let Expr::Path(None, path) = f else { return None };
        let written = &path.segs.last()?.args;
        if written.is_empty() || !matches!(strip_paren(arg), Expr::Path(None, p) if ident_of(p) == Some(n)) { return None; }
        let (place, Some(ty @ Ty::Ref(false, _))) = self.bk_rooted_at(arg, n)? else { return None };
        let sig = self.prog.sigs.get(self.root as usize)?;
        let slot = self.bk.params.iter().position(|&l| l == place.local)?;
        if self.bk.params.len() != sig.params.len() || sig.params[slot] != ty { return None; }
        let rs = sig.regions.as_deref()?;
        let [lt] = rs.slots.get(slot)?.as_slice() else { return None };
        let name = rs.lts.get(*lt as usize)?;
        let target = &self.prog.sigs[self.fn_item(f)? as usize];
        let Ty::Param(k) = target.params.get(idx)? else { return None };
        let GArg::Ty(w @ P::Ref(Some(lifetime), false, _)) = written.iter()
            .filter(|a| !matches!(a, GArg::Lifetime(_))).nth(*k as usize)? else { return None };
        (lifetime == name && self.parse_ty(w).ok()? == ty).then_some((place, ty))
    }

    /// The places rooted at the variable n that the closure body uses
    pub(crate) fn bk_cap_paths(&self, e: &Expr, n: &str, out: &mut Vec<(BPlace, Option<Ty>, CapMode, Sp)>) {
        // (destructuring a captured place captures the parts the patterns use: `let (ref mut x, _) = a;`)
        // (a use that captures nothing (`match a { [_, ..] => .. }`) is marked by a place of no local)
        let seen = BPlace { local: u32::MAX, proj: vec![] };
        match e {
            Expr::Call(f, args) if matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| !s.args.is_empty())) => {
                self.bk_cap_paths(f, n, out);
                for (i, arg) in args.iter().enumerate() {
                    if let Some((place, ty)) = self.capture_same_reference(f, arg, n, i) {
                        out.push((place, Some(ty), CapMode::Ref, err_pos(arg)));
                    } else {
                        self.bk_cap_paths(arg, n, out);
                    }
                }
                return;
            }
            // Await consumes a named mutable reference. An explicit reborrow captures through it.
            Expr::Unary(op, x, _) if op == "await" && matches!(strip_paren(x), Expr::Path(..)) => {
                if let Some((p, t @ Some(Ty::Ref(true, _)))) = self.bk_rooted_at(x, n) {
                    out.push((p, t, CapMode::ValMove, err_pos(x)));
                    return;
                }
            }
            Expr::Match(x, arms) => {
                if let Some((p, t)) = self.bk_rooted_at(x, n) {
                    out.push((seen, None, CapMode::Use, super::SP));
                    for a in arms {
                        self.bk_pat_cap(&a.pat, &p, t, err_pos(x), out);
                        if crate::ast_closure::pat_binds_name_pub(&a.pat, n) {
                            continue;
                        }
                        if let Some(g) = &a.guard {
                            self.bk_cap_paths(g, n, out);
                        }
                        self.bk_cap_paths(&a.body, n, out);
                    }
                    return;
                }
            }
            Expr::Let(pat, x) => {
                if let Some((p, t)) = self.bk_rooted_at(x, n) {
                    out.push((seen, None, CapMode::Use, super::SP));
                    self.bk_pat_cap(pat, &p, t, err_pos(x), out);
                    return;
                }
            }
            Expr::Block(_, _, b) => {
                for st in &b.stmts {
                    match st {
                        crate::parse::Stmt::Let(pat, _, init, els, ..) => {
                            if let Some(init) = init {
                                match self.bk_rooted_at(init, n) {
                                    Some((p, t)) if !matches!(pat, Pat::Ident(..)) => {
                                        out.push((seen.clone(), None, CapMode::Use, super::SP));
                                        self.bk_pat_cap(pat, &p, t, err_pos(init), out)
                                    }
                                    _ => self.bk_cap_paths(init, n, out),
                                }
                            }
                            if let Some(eb) = els {
                                self.bk_cap_paths(&Expr::Block(None, false, eb.clone()), n, out);
                            }
                            if crate::ast_closure::pat_binds_name_pub(pat, n) {
                                break;
                            }
                        }
                        crate::parse::Stmt::Expr(x, _) => self.bk_cap_paths(x, n, out),
                        _ => {}
                    }
                }
                return;
            }
            _ => {}
        }
        let mut root = e;
        let mut index = None;
        loop {
            match root {
                Expr::Paren(x) | Expr::Field(x, _, _) => root = x,
                Expr::Index(x, _, _) => {
                    index = Some(root);
                    root = x;
                }
                Expr::Unary(op, x, _) if op == "*" => root = x,
                _ => break,
            }
        }
        if let Expr::Path(_, p) = root {
            if ident_of(p) == Some(n) {
                // Captures stop at the first index. For an overloaded Index,
                // later fields of its output may have no known place type,
                // but the indexed place itself still identifies the field.
                if let Some(x) = self.bk_place(index.unwrap_or(e)) {
                    out.push((x.0, x.1, CapMode::Use, err_pos(e)));
                } else if let Some(x) = self.bk_place(root) {
                    out.push((x.0, x.1, CapMode::Use, err_pos(e)));
                }
                // (the index expressions are uses of their own)
                let mut x = e;
                loop {
                    match x {
                        Expr::Index(b, i, _) => {
                            self.bk_cap_paths(i, n, out);
                            x = b;
                        }
                        Expr::Paren(b) | Expr::Field(b, _, _) => x = b,
                        Expr::Unary(_, b, _) => x = b,
                        _ => break,
                    }
                }
                return;
            }
        }
        // (the arguments read at their positions in the source: a use's position is reported (E0597 at
        // `println!("{:?}", p)`'s `p`))
        if let Expr::Macro(path, g, msp) = e {
            // A guarded matches! has a pattern in the argument list. Walk
            // its two expressions separately to preserve disjoint captures.
            if path.segs.last().is_some_and(|m| m.name == "matches")
                && let Some((arg, pat, Some(guard))) = crate::ast_closure::matches_parts_in(g, msp.at)
            {
                if let Some((place, ty)) = self.bk_rooted_at(&arg, n) {
                    out.push((seen, None, CapMode::Use, super::SP));
                    self.bk_pat_cap(&pat, &place, ty, err_pos(&arg), out);
                } else {
                    self.bk_cap_paths(&arg, n, out);
                }
                if !crate::ast_closure::pat_binds_name_pub(&pat, n) {
                    self.bk_cap_paths(&guard, n, out);
                }
                return;
            }
            match crate::ast_closure::macro_args_at(g, msp.at) {
                Some(args) => {
                    for a in &args {
                        // (`println!("{n}")`: the whole variable)
                        if let Expr::Lit(t, _) = a {
                            if crate::ast_closure::fmt_inline_names(t).iter().any(|x| x == n) {
                                if let Some(x) = self.bk_local_of(n) {
                                    out.push((BPlace { local: x, proj: vec![] }, None, CapMode::Use, super::SP));
                                }
                            }
                        }
                        self.bk_cap_paths(a, n, out);
                    }
                }
                // (not readable as arguments: assume the whole variable is used)
                None => {
                    if g.contains(n) {
                        if let Some(x) = self.bk_local_of(n) {
                            out.push((BPlace { local: x, proj: vec![] }, None, CapMode::Use, super::SP));
                        }
                    }
                }
            }
            return;
        }
        crate::ast_closure::each_capture_child(e, n, &mut |child, pat| {
            if let Some(pattern) = pat && matches!(e, Expr::If(..) | Expr::While(..))
                && let Some((place, ty)) = self.bk_rooted_at(child, n)
            {
                // Scoped traversal exposes an if-let's scrutinee directly.
                // Capture only what the pattern reads, as for a match arm.
                out.push((seen.clone(), None, CapMode::Use, super::SP));
                self.bk_pat_cap(pattern, &place, ty, err_pos(child), out);
            } else if !matches!(e, Expr::Match(..)) || pat.is_none() {
                self.bk_cap_paths(child, n, out);
            }
        });
    }

    /// A hidden local holds the loans of an argument until the call is made (only mutable ones matter: a shared
    /// argument loan conflicts only with a write, and arguments do not write)
    pub(crate) fn bk_call_temp(&mut self, srcs: &[Src], m: bool) {
        if !self.bk_on() || !m {
            return;
        }
        let loans: Vec<Src> = srcs.iter().filter(|s| matches!(s, Src::Loan(_))).copied().collect();
        if loans.is_empty() {
            return;
        }
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: "<argument>".into(), ty: Ty::Unit, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, loans));
        self.bk.call_temps.push(id);
    }

    /// bk_call_temp_all, for what a `for` loop goes over: none when the sources are locals that hold nothing (an array
    /// of literals, a parameter: not `mut`, and no event gave them a loan). Whether there is one
    pub(crate) fn bk_for_hold(&mut self, srcs: &[Src]) -> bool {
        let empty = |local: u32| {
            let l = &self.bk.locals[local as usize];
            (l.mutable == Some(false) || l.name == "for#tmp")
                && !self.bk.evs.iter().any(|(_, e)| match e {
                    Ev::Def(to, held) | Ev::Flow(to, held) | Ev::Keep(to, held) | Ev::HoldThrough(to, held) => *to == local && !held.is_empty(),
                    Ev::Store(..) => true,
                    _ => false,
                })
        };
        let held = !srcs.iter().all(|src| matches!(src, Src::Local(local) if empty(*local)));
        if held {
            self.bk_call_temp_all(srcs);
        }
        held
    }

    /// A hidden local holds what an argument holds (its loans, shared ones too, and what the locals it reads hold) until
    /// the call is made: for a call whose `&mut self` is taken then (Bk::hold_args)
    pub(crate) fn bk_call_temp_all(&mut self, srcs: &[Src]) {
        if !self.bk_on() || srcs.is_empty() {
            return;
        }
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: "<argument>".into(), ty: Ty::Unit, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, srcs.to_vec()));
        self.bk.call_temps.push(id);
    }

    // A scoped thread is still joined if the caller discards its handle.
    // Keep its closure's loans live independently of the handle's last use.
    pub(crate) fn bk_scoped_child(&mut self, closure: &Expr) {
        if !self.bk_on() { return; }
        let mut sources = vec![];
        self.bk_direct(closure, &mut sources);
        if sources.is_empty() { return; }
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: TEMP.into(), ty: Ty::Unit, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, sources));
        self.bk.scoped_children.push(id);
    }

    /// What the callee of a call holds (the locals read for it, the loans made for it), held until the call ends
    /// (bk_call_temps_end), after the arguments
    pub(crate) fn bk_callee_hold(&mut self, srcs: &[Src]) {
        if !self.bk_on() || srcs.is_empty() {
            return;
        }
        let id = self.bk.locals.len() as u32;
        self.bk.locals.push(Local { name: "<callee>".into(), ty: Ty::Unit, copy: true, refs: true, mutable: None, decl: super::SP, via_ref: false });
        self.bk_ev(Ev::Bind(id, true));
        self.bk_ev(Ev::Def(id, srcs.to_vec()));
        self.bk.call_temps.push(id);
    }

    /// Keep a checked slice stable or hold the mutable IndexMut receiver while evaluating an index.
    /// (bk_call_temps_end)
    pub(crate) fn bk_index_loan(&mut self, b: &Expr, mutable: bool) -> bool {
        let Some((p, _)) = self.bk_place(b) else { return false };
        let sp = err_pos(b);
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(Loan { place: p.clone(), mutable, sp, at: sp, quiet: false, capture: false });
        self.bk_ev(Ev::Acc(p, Acc::Borrow(ln), sp));
        self.bk_call_temp(&[Src::Loan(ln)], true);
        true
    }

    /// The call is made: the argument loans end
    pub(crate) fn bk_call_temps_end(&mut self, t0: usize) {
        while self.bk.call_temps.len() > t0 {
            let id = self.bk.call_temps.pop().unwrap();
            if id == u32::MAX || !self.bk_on() {
                continue;
            }
            self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Read, super::SP));
            self.bk_ev(Ev::Dead(id, super::SP));
        }
    }

    /// At the head of a `for` loop's iteration (Bk::for_temps): the hidden locals that hold its iterated loan are used
    pub(crate) fn bk_for_head(&mut self) {
        let Some(&Some(t0)) = self.bk.for_temps.last() else { return };
        if !self.bk_on() {
            return;
        }
        let held: Vec<u32> = self.bk.call_temps.get(t0..).unwrap_or_default().iter().copied().filter(|&id| id != u32::MAX).collect();
        for id in held {
            self.bk_ev(Ev::Acc(BPlace { local: id, proj: vec![] }, Acc::Read, super::SP));
        }
    }

    /// A `for` loop ends: the hidden locals of its iterated loan go, read last at its head (bk_for_head)
    pub(crate) fn bk_for_temps_end(&mut self, t0: usize) {
        while self.bk.call_temps.len() > t0 {
            let id = self.bk.call_temps.pop().unwrap();
            if id == u32::MAX || !self.bk_on() {
                continue;
            }
            self.bk_ev(Ev::Dead(id, super::SP));
        }
    }

    /// A loan of the place e, with no access recorded for it
    /// unused_mut: e (a place) is changed in a way no access records (an array's slice method that mutates,
    /// `arr.sort()`): what it is rooted at needs `mut` when e is a part it owns
    pub(crate) fn bk_mut_use(&mut self, e: &Expr) {
        if !self.bk.lint_mut {
            return;
        }
        if let Some((p, _)) = self.bk_place(e) {
            if p.is_part() {
                self.bk.mut_used.push(p.local);
            }
        }
    }

    pub(crate) fn bk_loan_only(&mut self, e: &Expr, m: bool) -> Option<u32> {
        let Some((mut p, _)) = self.bk_place(e) else {
            if m {
                self.bk_mut_rvalue(e, self.bk.recv_deref.then_some(Ty::Unit), false, expr_start(e));
            }
            return None;
        };
        // (a method's receiver that is a reference (`v.iter_mut()` with `v: &mut [T]`): it is auto-dereferenced, so
        // the loan is of `*v`, a reborrow, not of the local v)
        let mut t = self.peek(e);
        while self.bk.recv_deref && let Some(Ty::Ref(rm, i)) = t {
            p.proj.push(ref_deref(rm));
            t = Some(*i);
        }
        while self.bk.recv_deref && m && let Some(Ty::Box(i)) = t {
            p.proj.push(Proj::Deref(true));
            t = Some(*i);
        }
        let sp = err_pos(e);
        // (unused_mut: `for x in v.iter_mut()` / `&mut v` takes a `&mut` of v, which no access records)
        if m && self.bk.lint_mut && p.is_part() {
            self.bk.mut_used.push(p.local);
        }
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(Loan { place: p, mutable: m, sp, at: sp, quiet: true, capture: false });
        Some(ln)
    }

    /// bk_loan_only of what a `for` iterates mutably, `v.iter_mut()` or `&mut v`. Where no method's call records the
    /// borrow (an array, a slice or a Vec), whether it may be: v is `mut`, and not behind a `&`
    pub(crate) fn bk_for_loan(&mut self, e: &Expr, m: bool) -> Option<u32> {
        let Some(ln) = self.bk_loan_only(e, m) else {
            if m && let Some(ln) = self.bk_deref_mut_loan(e) {
                self.bk_ev(Ev::MutUse(ln));
            }
            return None;
        };
        if m {
            let mut t = self.peek(e);
            while self.bk.recv_deref && let Some(Ty::Ref(_, i) | Ty::Box(i)) = t {
                t = Some(*i);
            }
            if match t {
                Some(Ty::Array(..) | Ty::Slice(_)) => true,
                Some(Ty::Struct(sid)) => self.prelude_vec(sid),
                _ => false,
            } {
                self.bk_ev(Ev::MutUse(ln));
            }
        }
        Some(ln)
    }

    /// A call's `&mut place` argument whose referent shares a lifetime or a type parameter of the signature with
    /// another argument: what that argument borrows may be stored in the place (`push(&x, &mut v)` of
    /// `fn push<'a>(r: &'a i32, v: &mut Vec<&'a i32>)` stores x's loan in v: `x = 2;` while v is used is E0506)
    pub(crate) fn bk_arg_flows(&mut self, id: u32, args: &[&Expr]) {
        self.bk_arg_flows_at(id, args, false);
    }

    /// bk_arg_flows before the arguments are made, when one of them assigns (`put(r, { r = &x; }, &mut v)`): what a
    /// local passed holds then flows too, as rustc's region of the local holds both loans (only the locals' sources
    /// are known before)
    pub(crate) fn bk_arg_flows_before(&mut self, id: u32, args: &[&Expr]) {
        fn assigns(e: &Expr, depth: u32) -> bool {
            if depth > 32 {
                return false;
            }
            if matches!(e, Expr::Assign(..) | Expr::AssignOp(..)) {
                return true;
            }
            if matches!(e, Expr::Closure(..)) {
                return false;
            }
            let mut found = false;
            crate::ast_closure::each_child_pub(e, &mut |c| found = found || assigns(c, depth + 1));
            found
        }
        if self.bk_on() && args.iter().any(|a| assigns(a, 0)) {
            self.bk_arg_flows_at(id, args, true);
        }
    }

    fn bk_arg_flows_at(&mut self, id: u32, args: &[&Expr], before: bool) {
        if !self.bk_on() || self.bk.level < 2 || args.len() < 2 {
            return;
        }
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        if args.len() != sig.params.len() || !sig.params.iter().any(|t| matches!(t, Ty::Ref(true, _))) {
            return;
        }
        fn params(prog: &Program, t: Ty, out: &mut Vec<u8>, depth: u32) {
            match t {
                Ty::Param(i) => out.push(i),
                Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => params(prog, *i, out, depth + 1),
                Ty::Struct(s) if depth < 8 && prog.structs[s as usize].symbolic => {
                    for &a in &prog.structs[s as usize].args {
                        params(prog, a, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
        let rs = sig.regions.as_deref();
        for (i, a) in args.iter().enumerate() {
            let Ty::Ref(true, inner) = sig.params[i] else { continue };
            let Expr::Ref(true, place) = strip_paren(a) else { continue };
            // (only into a referent that may hold references (not `swap(&mut v, &mut w)` of two `Vec<u8>`))
            if !self.peek(place).is_some_and(|t| self.bk_ty(t).1) {
                continue;
            }
            // (what the referent may hold: the lifetimes it names (after the reference's own), its type parameters)
            let mut lts: Vec<u8> = rs.and_then(|r| r.slots.get(i)).map(|s| s.iter().skip(1).copied().filter(|&c| c < crate::types::R_STATIC).collect()).unwrap_or_default();
            // (and the lifetimes that outlive one of them by the callee's bounds (`fn f<'a, 'b: 'a>(x: &'b str, d: &mut
            // &'a str)`): what an argument of such a lifetime holds may be stored there too, as `*d = x` does)
            if let Some(r) = rs.filter(|r| !r.outlives.is_empty() && !lts.is_empty()) {
                let mut changed = true;
                while changed {
                    changed = false;
                    for &(a, b) in &r.outlives {
                        if a < crate::types::R_STATIC && lts.contains(&b) && !lts.contains(&a) {
                            lts.push(a);
                            changed = true;
                        }
                    }
                }
            }
            let mut tps = vec![];
            params(prog, *inner, &mut tps, 0);
            if lts.is_empty() && tps.is_empty() {
                continue;
            }
            let mut srcs = vec![];
            for (j, b) in args.iter().enumerate() {
                if j == i {
                    continue;
                }
                let sj = rs.and_then(|r| r.slots.get(j));
                let by_lt = !lts.is_empty() && sj.is_some_and(|s| s.iter().any(|c| lts.contains(c)));
                let by_tp = !tps.is_empty() && {
                    let mut v = vec![];
                    params(prog, sig.params[j], &mut v, 0);
                    v.iter().any(|p| tps.contains(p))
                };
                if !(by_lt || by_tp) {
                    continue;
                }
                // (the argument itself when the shared lifetime is its reference's own (`r: &'a i32`) or the type
                // parameter is its type (`a: T`); behind its reference (`b: &mut T`, `r: &&'a i32`), what the referent
                // holds)
                let own = match sig.params[j] {
                    Ty::Ref(..) => by_lt && sj.and_then(|s| s.first()).is_some_and(|c| lts.contains(c)),
                    _ => true,
                };
                if own {
                    self.bk_direct(b, &mut srcs);
                } else if let Expr::Ref(_, bp) = strip_paren(b) {
                    match self.bk_place(bp) {
                        Some((p, _)) if self.bk.locals[p.local as usize].refs => srcs.push(Src::Local(p.local)),
                        Some(_) => {}
                        None => self.bk_direct(bp, &mut srcs),
                    }
                } else if let Some((p, Some(Ty::Ref(_, u)))) = self.bk_place(strip_paren(b)).filter(|(p, _)| p.proj.is_empty())
                    && self.bk.locals[p.local as usize].refs
                {
                    // (a reference local, what its referent holds: pest's `for node in &self.nodes { push_node(&mut
                    // queue, self.input, node) }` with `node: &BuilderNode<'i, R>` stores into queue what the nodes hold,
                    // not the loan of self.nodes)
                    let c = self.bk_copy_out_of(p.local, *u);
                    srcs.push(Src::Local(c));
                } else if !before && !by_lt && matches!(sig.params[j], Ty::Ref(true, Ty::Param(_)))
                    && let Some(Ty::Ref(true, target)) = self.peek(b)
                {
                    // swap(&mut dst, slot.as_mut().unwrap()) can transfer
                    // the contents of the slot, but not the access loan.
                    let mut source = vec![];
                    self.bk_direct(b, &mut source);
                    if !source.is_empty() {
                        srcs.push(Src::Local(self.bk_copy_out_srcs(source, *target)));
                    }
                } else {
                    self.bk_direct(b, &mut srcs);
                }
            }
            if before {
                srcs.retain(|s| matches!(s, Src::Local(_)));
            }
            self.bk_flow_into(place, &srcs);
        }
    }

    /// Get the cell behind a temporary write guard. A named guard
    /// instead reaches the cell through its definition.
    fn bk_guard_owner<'e>(&self, e: &'e Expr) -> Option<&'e Expr> {
        let guard = strip_paren(e);
        let acquire = match guard {
            Expr::MethodCall(r, name, _, _, _) if matches!(name.as_str(), "unwrap" | "expect") => strip_paren(r),
            _ => guard,
        };
        if let Expr::MethodCall(cell, method, _, args, _) = acquire
            && matches!(method.as_str(), "borrow_mut" | "try_borrow_mut") && args.is_empty()
            && self.peek(cell).is_some_and(|t| self.is_refcell(t))
        {
            return Some(cell);
        }
        matches!(self.peek(guard), Some(Ty::Struct(sid)) if self.std_struct_name(sid) == "RefMut")
            .then_some(guard)
    }

    /// The contents of Cell and RefCell are invariant. Storing through
    /// a clone, a reference or a write guard constrains the original
    /// cell's contents too. Follow definitions by local id so unrelated
    /// cells with the same type stay separate.
    fn bk_cell_store(&mut self, local: u32, srcs: &[Src]) {
        let ty = |l: u32| self.strip_refs(self.bk.locals[l as usize].ty);
        let kind = |l: u32| match ty(l) {
            Ty::Struct(id) => self.std_struct_name(id),
            _ => "",
        };
        let cell = |l: u32| match ty(l) {
            Ty::Struct(id) if matches!(kind(l), "Rc" | "Arc") =>
                matches!(self.prog.structs[id as usize].args.first(),
                    Some(Ty::Struct(c)) if matches!(self.std_struct_name(*c), "RefCell" | "Cell")),
            _ => matches!(kind(l), "RefCell" | "Cell"),
        };
        if !cell(local) && kind(local) != "RefMut" { return; }
        let mut handles = vec![local];
        let mut i = 0;
        while let Some(&at) = handles.get(i) {
            i += 1;
            for (_, ev) in &self.bk.evs {
                let Ev::Def(to, from) = ev else { continue };
                for source in from {
                    let Src::Local(src) = *source else { continue };
                    if *to != at && src != at { continue; }
                    let other = if *to == at { src } else { *to };
                    if handles.contains(&other) { continue; }
                    let guard = *to == at && kind(at) == "RefMut" && (cell(src) || kind(src) == "RefMut");
                    if guard || cell(at) && ty(at) == ty(other) {
                        handles.push(other);
                    }
                }
            }
        }
        if handles.iter().any(|l| self.bk.params.contains(l)) {
            self.bk_ev(Ev::Escape(srcs.to_vec()));
        }
        for &alias in &handles[1..] {
            self.bk_ev(Ev::Flow(alias, srcs.to_vec()));
        }
    }

    /// Storing &'a D<'a> into a Cell in D<'a> ties the borrow to
    /// the region of the borrowed D itself. Its destructor must be
    /// able to use that region even if the receiving D dies first.
    fn bk_recursive_cell_store(&mut self, p: &BPlace, srcs: &[Src]) {
        let [Proj::Field(name), rest @ ..] = p.proj.as_slice() else { return };
        let ty @ Ty::Struct(id) = self.bk.locals[p.local as usize].ty else { return };
        let Some(regions) = self.prog.adt_regions.get(&self.prog.base_of(id)) else { return };
        if regions.lts.len() != 1 { return; }
        let Some((index, (_, field, _))) = self.prog.structs[id as usize].fields.iter()
            .enumerate().find(|(_, f)| &f.0 == name) else { return };
        if !regions.fields.get(index).is_some_and(|slots| slots.ends_with(&[0, 0])) { return; }
        // The destructor observing the recursive borrow can belong to
        // an element stored in the owner, e.g. Vec<Guard<Cell<...>>>.
        let mut observes = self.bk.drop_owners.iter().any(|(l, path)| *l == p.local && path.is_empty());
        let mut current = *field;
        for step in rest {
            current = match (step, current) {
                (Proj::Index, Ty::Array(t, _)) => *t,
                (Proj::Index, Ty::Struct(s)) if self.prelude_vec(s) => {
                    let Some(&element) = self.prog.structs[s as usize].args.first() else { return };
                    element
                }
                (Proj::Field(n), Ty::Struct(s)) => {
                    observes |= self.user_drop_name(s).is_some();
                    let Some(f) = self.prog.structs[s as usize].fields.iter().find(|f| &f.0 == n) else { return };
                    f.1
                }
                _ => return,
            };
        }
        let Ty::Struct(cell) = current else { return };
        if !observes || self.std_struct_name(cell) != "Cell" { return; }
        let [inner] = self.prog.structs[cell as usize].args.as_slice() else { return };
        let inner = match *inner {
            Ty::Struct(opt) if self.std_struct_name(opt) == "Option" => self.prog.structs[opt as usize].args.first(),
            _ => Some(inner),
        };
        if !matches!(inner, Some(Ty::Ref(_, t)) if **t == ty) { return; }
        for &src in srcs {
            let Src::Loan(ln) = src else { continue };
            let target = &self.bk.loans[ln as usize].place;
            if target.local != p.local && target.proj.is_empty() && self.bk.locals[target.local as usize].ty == ty {
                self.bk_ev(Ev::Flow(target.local, vec![src]));
            }
        }
    }

    /// What srcs borrow is stored into the local the place e is rooted at
    pub(crate) fn bk_flow_into(&mut self, e: &Expr, srcs: &[Src]) {
        if !self.bk_on() || srcs.is_empty() {
            return;
        }
        // Calling a method through a write guard lowers the receiver
        // to (&mut *guard). Route the method's stores to the cell.
        let e = match strip_paren(e) {
            Expr::Ref(true, inner) => match strip_paren(inner) {
                Expr::Unary(op, guard, _) if op == "*" => self.bk_guard_owner(guard).unwrap_or(e),
                _ => e,
            },
            _ => e,
        };
        let place = self.bk_place(e).or_else(|| self.bk_chain_root(e));
        if let Some((p, _)) = place {
            let l = p.local;
            if self.bk.locals[l as usize].refs {
                let srcs: Vec<Src> = srcs.iter().filter(|s| **s != Src::Local(l)).copied().collect();
                self.bk_cell_store(l, &srcs);
                self.bk_recursive_cell_store(&p, &srcs);
                self.bk_ev(Ev::Flow(l, srcs));
            }
        }
    }

    /// The place a chain of method calls starts at, when each result holds the `&mut` borrow of what the method is
    /// called on: the method takes it by `&mut`, or by value of a type that holds references (`m.entry(k).or_insert(v)`
    /// stores into m what `.push(x)` stores, as the `&mut V` borrows m; group_by's `result.entry(key).or_insert(..)`,
    /// borrowck/return-local-binding-from-desugaring.rs)
    fn bk_chain_root(&self, e: &Expr) -> Option<(BPlace, Option<Ty>)> {
        let mut x = strip_paren(e);
        for _ in 0..8 {
            let Expr::MethodCall(r, name, _, _, _) = x else { return None };
            if !self.peek(x).is_some_and(|t| has_refs(self.prog, t, 0)) {
                return None;
            }
            let rt = self.peek(r)?;
            let mut st = rt;
            while let Ty::Ref(_, i) = st {
                st = *i;
            }
            let Ty::Struct(sid) = st else { return None };
            let id = self.prog.method(sid, name)?;
            let by_mut = match self.prog.sigs[id as usize].params.first() {
                Some(Ty::Ref(m, _)) => *m,
                Some(_) => has_refs(self.prog, rt, 0),
                None => false,
            };
            if !by_mut {
                return None;
            }
            x = strip_paren(r);
            if let Some(p) = self.bk_place(x) {
                return Some(p);
            }
        }
        None
    }

    /// Start collecting what flows into a value
    pub(crate) fn bk_frame(&mut self) {
        if self.bk_on() {
            self.bk.frames.push(vec![]);
        }
    }

    /// Stop collecting, without passing the sources on
    pub(crate) fn bk_frame_end_quiet(&mut self) -> Vec<Src> {
        if !self.bk_on() {
            return vec![];
        }
        self.bk.frames.pop().unwrap_or_default()
    }

    /// Stop collecting, passing on the sources but the loans taken since there were `from` (the reference an explicit
    /// `(&mut f).parse(i)` receiver is, which a result that does not borrow self does not hold; what the place holds
    /// still flows)
    pub(crate) fn bk_frame_end_but_loans_from(&mut self, from: usize) {
        for s in self.bk_frame_end_quiet() {
            if !matches!(s, Src::Loan(l) if l as usize >= from) {
                self.bk.src(s);
            }
        }
    }

    /// Stop collecting (the sources also flow into the enclosing frame: `let a = { let b = &x; b };`)
    pub(crate) fn bk_frame_end(&mut self) -> Vec<Src> {
        if !self.bk_on() {
            return vec![];
        }
        let f = self.bk.frames.pop().unwrap_or_default();
        for s in &f {
            self.bk.src(*s);
        }
        f
    }

    /// Stop collecting for a call whose signature is not known (a closure, a fn pointer, `dyn Fn`): the loans made
    /// for its arguments are not passed on, what the locals read hold is
    /// bk_frame_end_call, and the result holds what the arguments `from` borrow directly too
    pub(crate) fn bk_frame_end_call_from<E: std::ops::Deref<Target = Expr>>(&mut self, args: &[E], from: &[usize]) {
        if !self.bk_on() {
            return;
        }
        self.bk_frame_end_call();
        for &i in from {
            if let Some(a) = args.get(i) {
                let mut v = vec![];
                self.bk_direct(a, &mut v);
                for s in v {
                    self.bk.src(s);
                }
            }
        }
    }

    /// Collect a callable's result sources, while keeping the loans of its independent reference arguments
    /// out of the result. For an explicit borrow at `contents_apart`, also exclude the pointee's local.
    pub(crate) fn bk_frame_end_call_apart<E: std::ops::Deref<Target = Expr>>(&mut self, args: &[E], from: &[usize], apart: &[usize], contents_apart: &[usize]) {
        if !self.bk_on() {
            return;
        }
        let mut gone: Vec<Src> = vec![];
        let mut kept: Vec<Src> = vec![];
        for (i, a) in args.iter().enumerate() {
            let mut v = vec![];
            self.bk_direct(a, &mut v);
            if apart.contains(&i) {
                gone.extend(v);
            } else {
                kept.extend(v);
            }
            // An explicit borrow records the pointee's local separately from
            // its access loan. Keep that local if another argument also uses it.
            if !contents_apart.is_empty() && let Expr::Ref(_, place) = strip_paren(a) {
                if contents_apart.contains(&i) {
                    self.bk_held(place, &mut gone);
                } else {
                    self.bk_held(place, &mut kept);
                }
            }
        }
        let f = self.bk.frames.pop().unwrap_or_default();
        for s in f {
            if let Src::Local(_) = s {
                if !gone.contains(&s) || kept.contains(&s) {
                    self.bk.src(s);
                }
            }
        }
        for &i in from {
            if let Some(a) = args.get(i) {
                let mut v = vec![];
                self.bk_direct(a, &mut v);
                for s in v {
                    self.bk.src(s);
                }
            }
        }
    }

    pub(crate) fn bk_frame_end_call(&mut self) {
        if !self.bk_on() {
            return;
        }
        let f = self.bk.frames.pop().unwrap_or_default();
        for s in f {
            if let Src::Local(_) = s {
                self.bk.src(s);
            }
        }
    }

    /// What a value that cannot hold a closure holds of s: nothing of a confined loan, or what the captured local
    /// holds of one in confined_as (Bk::confined)
    pub(crate) fn bk_unconfined(&self, s: Src) -> Option<Src> {
        match s {
            Src::Loan(ln) if self.bk.confined.contains_key(&ln) => self.bk.confined_as.get(&ln).map(|&l| Src::Local(l)),
            Src::Local(l) if self.bk.confined_pin.contains_key(&l) => self.bk.confined_pin[&l].map(Src::Local),
            _ => Some(s),
        }
    }

    /// The sources that a value of type ty may hold of srcs: none of what a closure that it cannot hold borrows
    /// (Bk::confined)
    pub(crate) fn bk_kept_by(&self, srcs: Vec<Src>, ty: Ty) -> Vec<Src> {
        if !self.bk_any_confined() || !holds_no_closure(self.prog, ty) {
            return srcs;
        }
        srcs.into_iter().filter_map(|s| self.bk_unconfined(s)).collect()
    }

    /// The closure c, of type t, is given to a fn of std's as a callback: which of its captures' loans its value is
    /// known not to hold (Bk::callback_loans)
    pub(crate) fn bk_callback(&mut self, c: &Expr, t: Ty) {
        let addr = c as *const Expr as usize;
        let known: Vec<u32> = self.bk.cap_loans.get(&addr).into_iter().flatten().copied()
            .filter(|&ln| self.bk.confined.contains_key(&ln) && !self.bk_keeps_capture(c, ln, Some(t))).collect();
        self.bk.callback_loans.extend(known);
        let held: Vec<u32> = self.bk.cap_held.get(&addr).into_iter().chain(self.bk.cap_aliases.get(&addr)).flatten().copied().collect();
        for alias in held {
            if let Some(&to) = self.bk.confined_pin.get(&alias) && !self.bk_keeps_held(c, alias, t) {
                self.bk.callback_items.insert(alias, to);
            }
        }
    }

    fn bk_any_callback(&self) -> bool {
        !self.bk.callback_loans.is_empty() || !self.bk.callback_items.is_empty()
    }

    /// Whether the call e of type t is one of an iterator of std's that gives items of it or what is made of them,
    /// not the iterator: `it.next()`, `it.collect()`
    #[cold]
    fn bk_gives_items(&self, e: &Expr, t: Ty) -> bool {
        // (`Vec::from_iter(it)`)
        if let Expr::Call(f, args) = e {
            return matches!(args.as_slice(), [x] if self.peek(x).is_some_and(|t| self.std_iterator(t)))
                && self.fn_item(f).is_some_and(|id| self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.prelude_from))
                && names_no_closure(self.prog, t, |_, _| true);
        }
        let Expr::MethodCall(recv, name, ..) = e else { return false };
        // (`peek` borrows the iterator)
        !matches!(name.as_str(), "into" | "try_into" | "peek" | "peek_mut")
            && self.peek(recv).is_some_and(|r| self.std_iterator(self.strip_refs(r)))
            && !self.prog.user_traits.iter().any(|tr| self.prog.traits.get(tr).is_some_and(|fns| fns.iter().any(|&f| self.prog.names[f as usize].strip_suffix(name.as_str()).is_some_and(|of| of.is_empty() || of.ends_with("::")))))
            && names_no_closure(self.prog, t, |_, _| true)
    }

    fn std_iterator(&self, t: Ty) -> bool {
        matches!(t, Ty::Struct(sid) if self.prog.is_prelude_struct(sid)) && self.prog.implements(t, "Iterator")
    }

    /// What the items of an iterator hold of its source s (Bk::callback_loans)
    pub(crate) fn bk_item_source(&self, s: Src) -> Option<Src> {
        match s {
            Src::Loan(ln) if self.bk.callback_loans.contains(&ln) => self.bk_unconfined(s),
            Src::Local(l) => self.bk.callback_items.get(&l).copied().unwrap_or(Some(l)).map(Src::Local),
            s => Some(s),
        }
    }

    /// The call e gave a value of type t: what flowed into it since the frame `at` (its depth and length)
    pub(crate) fn bk_call_items(&mut self, e: &Expr, t: Ty, at: (usize, usize)) {
        if !self.bk_any_callback() || self.bk.frames.len() != at.0 || !self.bk_gives_items(e, t) {
            return;
        }
        let Some(srcs) = self.bk.frames.last_mut().filter(|f| f.len() > at.1).map(|f| f.split_off(at.1)) else { return };
        let kept: Vec<Src> = srcs.into_iter().filter_map(|s| self.bk_item_source(s)).collect();
        self.bk.frames[at.0 - 1].extend(kept);
    }

    /// The context local, the pin local and its pointee of a closure returning `Future::poll`.
    pub(crate) fn bk_future_poll_captures(&self, closure: &Expr) -> Option<(u32, u32, Ty)> {
        let Expr::Closure(_, _, _, body, _) = closure else { return None };
        let Expr::MethodCall(receiver, method, generics, args, _) = strip_paren(body) else { return None };
        let [arg] = args.as_slice() else { return None };
        if method != "poll" || !generics.is_empty() {
            return None;
        }
        let Expr::Ref(true, context) = strip_paren(arg) else { return None };
        let local = |expression: &Expr| {
            let Expr::Path(None, path) = strip_paren(expression) else { return None };
            self.bk_local_of(super::ident_of(path)?)
        };
        let context = local(context)?;
        if !matches!(self.bk.locals[context as usize].ty, Ty::Struct(sid) if self.std_struct_name(sid) == "Context") {
            return None;
        }
        let (receiver, reborrow) = match strip_paren(receiver) {
            Expr::MethodCall(place, name, types, args, _) if name == "as_mut" && types.is_empty() && args.is_empty() => (place.as_ref(), true),
            place => (place, false),
        };
        let pin_local = local(receiver)?;
        let future = self.pinned_future(self.bk.locals[pin_local as usize].ty, reborrow)?;
        Some((context, pin_local, future))
    }

    /// The future F of a pin `Pin<&mut F>` whose `poll` (through `as_mut()` when reborrow) is std's `Future::poll`:
    /// its result holds what F holds, not the pin's loan of F nor what the `Context` holds
    pub(crate) fn pinned_future(&self, pin_ty: Ty, reborrow: bool) -> Option<Ty> {
        let Ty::Struct(pin) = pin_ty else { return None };
        let [Ty::Ref(true, future)] = self.prog.structs[pin as usize].args.as_slice() else { return None };
        if !self.prog.is_prelude_pin(pin) || !self.prog.implements(**future, "Future") {
            return None;
        }
        let Ty::Struct(future_sid) = **future else { return None };
        // (a pinned box of a future, `Pin<Box<F>>`: std's `Future for Pin<P>` polls what it points to)
        let boxed = self.prog.is_prelude_pin(future_sid)
            && matches!(self.prog.structs[future_sid as usize].args.as_slice(), [Ty::Box(inner)] if self.prog.implements(**inner, "Future"));
        let future_base = self.prog.base_of(future_sid);
        let key = format!("{}::poll", self.prog.structs[future_base as usize].name);
        let inherent = self.prog.index.get(&key).into_iter().chain(self.prog.overloads.get(&key).into_iter().flatten()).any(|&id| {
            let sig = &self.prog.sigs[id as usize];
            sig.has_self && sig.impl_trait.is_none()
        });
        if !boxed && (inherent || self.prog.implements_concrete(Ty::Struct(future_sid), "Deref")) {
            return None;
        }
        // A user-defined `poll` can have a different lifetime relationship.
        if self.prog.user_traits.iter().any(|name| self.prog.traits.get(name).is_some_and(|methods| {
            methods.iter().any(|&id| match self.prog.names[id as usize].rsplit("::").next() {
                Some("poll") => true,
                Some("as_mut") => reborrow,
                _ => false,
            })
        })) {
            return None;
        }
        Some(**future)
    }

    /// The local named n (just bound from init) holds what the frame collected
    pub(crate) fn bk_def_named(&mut self, n: &str, srcs: &[Src], init: &Expr) {
        if !self.bk_on() || srcs.is_empty() {
            return;
        }
        if let Some(l) = self.bk_local_of(n) {
            // Mapping Ok may copy through its outer reference. Preserve
            // the unmodified Err separately, even if its type also occurs in Ok.
            if let Expr::MethodCall(recv, method, _, args, _) = strip_paren(init)
                && method == "ok_or" && self.bk.locals[l as usize].mutable == Some(false)
                && let [arg] = args.as_slice()
                && matches!(strip_paren(arg), Expr::Ref(false, _))
                && let Ty::Struct(result) = self.bk.locals[l as usize].ty
                && self.std_struct_name(result) == "Result"
                && let Some(Ty::Struct(option)) = self.peek(recv)
                && self.std_struct_name(option) == "Option"
                && let [_, error @ Ty::Ref(false, _)] = self.prog.structs[result as usize].args.as_slice()
            {
                let mut sources = vec![];
                self.bk_direct(arg, &mut sources);
                if !sources.is_empty() {
                    let held = self.bk_scope_sources(*error, sources);
                    self.bk.borrowed_errors.push((l, held));
                }
            }
            if !(self.bk.call_fields.is_empty() && self.bk.local_fields.is_empty())
                && let Some(fields) = self.bk_value_fields(init).cloned()
            {
                self.bk_bind_call_fields(l, fields);
            }
            if matches!(strip_paren(init), Expr::Closure(..)) && self.bk.locals[l as usize].mutable == Some(false)
                && srcs.iter().any(|s| matches!(s, Src::Local(x) if self.bk.confined_pin.contains_key(x)))
            {
                // (`|_| move || k.n` gives a closure that holds k)
                let ty = self.bk.locals[l as usize].ty;
                let keeps = self.closure_sig(ty).is_none_or(|s| !holds_no_closure(self.prog, s.1));
                if keeps {
                    self.bk_callback(strip_paren(init), ty);
                }
                let out = srcs.iter().copied().filter_map(|s| if keeps { self.bk_item_source(s) } else { self.bk_unconfined(s) }).collect();
                let result = self.bk_scope_sources(Ty::Unit, out);
                self.bk.closure_results.insert(l, result);
            }
            // (a call's result `impl Trait` that captures its arguments' borrows (`let a = display_len(&x);`, edition
            //  2024) holds them whatever its hidden type is (`usize`))
            if self.bk_borrowing_fn_ptr(init, self.bk.locals[l as usize].ty) {
                self.bk.locals[l as usize].refs = true;
            }
            if let Some(callee) = self.bk_borrowing_opaque_call(init) {
                self.bk.locals[l as usize].refs = true;
                let sig = &self.prog.sigs[callee as usize];
                // The iterator retains the receiver's loan, even when
                // collecting the items can keep only its stored references.
                if self.prog.iterator_item_from_self.contains(&callee)
                    && let Expr::MethodCall(recv, _, _, _, _) = strip_paren(init)
                    && let Some((place, _)) = self.bk_place(recv)
                    && place.proj.is_empty() && srcs.contains(&Src::Local(place.local))
                    && let Some(&loan) = srcs.iter().find(|s| matches!(s, Src::Loan(i)
                        if !self.bk.loans[*i as usize].mutable && self.bk.loans[*i as usize].place == place))
                {
                    let items = srcs.iter().copied().filter(|s| *s != loan).collect();
                    let item = self.bk_scope_sources(self.bk.locals[l as usize].ty, items);
                    self.bk.iter_items.insert(l, item);
                }
                let captures_value = self.bk_opaque_mask(callee, sig.ret_from).is_some_and(|mask| {
                    sig.params.iter().take(31).enumerate().any(|(i, t)| mask & (1 << i) != 0 && matches!(t, Ty::Param(_)))
                });
                // A captured generic value may drop with its loans unless the opaque bounds give Copy.
                if captures_value && self.bk.level >= 2 && !self.prog.opaque_static.get(&callee).copied().unwrap_or(false)
                    && !self.prog.opaque_return_bounds.get(&callee).is_some_and(|bounds| {
                        bounds.iter().any(|bound| self.prog.bound_implies(bound, &["Copy"], false, 0))
                    })
                    && !self.bk.dropck_locals.contains(&l)
                {
                    self.bk.dropck_locals.push(l);
                }
            }
            if !self.bk.dropck_locals.is_empty()
                && let Expr::Path(None, path) = strip_paren(init)
                && let Some(from) = super::ident_of(path).and_then(|name| self.bk_local_of(name))
                && self.bk.dropck_locals.contains(&from) && !self.bk.dropck_locals.contains(&l)
            {
                self.bk.locals[l as usize].refs = true;
                self.bk.dropck_locals.push(l);
            }
            // (an `async` block's future that owns a value whose `Drop` may see what it borrows (`let c = async {
            // drop(x); };` with x: NeedsDrop<'_>): dropping the future drops it, at the local's scope's end as the
            // value's own drop would be (async-await/drop-live-upvar.rs). Its type, `__AsyncFut<T>`, does not tell: the
            // locals the block's closure holds by value (Bk::cap_held) do)
            if self.bk.locals[l as usize].refs && self.bk.level >= 2 && !self.bk.dropck_locals.contains(&l) {
                let held = async_block_closure(init).and_then(|c| self.bk.cap_held.get(&(c as *const Expr as usize)));
                if held.is_some_and(|hs| hs.iter().any(|&h| self.dropck(self.bk.locals[h as usize].ty, 0))) {
                    self.bk.dropck_locals.push(l);
                }
            }
            // Only the adapter retains the predicate captures.
            if self.bk_any_confined()
                && let Ty::Struct(id) = self.bk.locals[l as usize].ty
                && matches!(self.std_struct_name(id), "Filter" | "TakeWhile" | "SkipWhile" | "Inspect")
            {
                self.bk_iter_items(n, srcs);
            }
            let is_closure = matches!(strip_paren(init), Expr::Closure(..));
            if is_closure && self.bk_any_confined() {
                self.bk_callback(strip_paren(init), self.bk.locals[l as usize].ty);
            }
            if self.bk_any_callback() && (is_closure || self.std_iterator(self.bk.locals[l as usize].ty)) {
                let items: Vec<Src> = srcs.iter().filter_map(|&s| self.bk_item_source(s)).collect();
                if items != srcs {
                    let id = self.bk_scope_sources(self.bk.locals[l as usize].ty, items);
                    self.bk.callback_items.insert(l, Some(id));
                }
            }
            if self.bk.locals[l as usize].refs {
                // (a local of a type that cannot hold a closure (`let r: Vec<&str> = v.iter().filter(..).collect();`):
                // not what the closures whose results hold no reference borrow (Bk::confined))
                let ty = self.bk.locals[l as usize].ty;
                let kept = self.bk_kept_by(srcs.to_vec(), ty);
                self.bk_ev(Ev::Def(l, kept));
                let mut direct = vec![];
                self.bk_direct(init, &mut direct);
                if !direct.is_empty() {
                    self.bk_ev(Ev::Keep(l, direct));
                }
                self.bk_lit_shadows(l, init, false);
            }
        }
    }

    /// A delayed initializer can be in a narrower scope than its binding.
    /// Only track groups with no loans, so exiting that scope cannot lose
    /// a field's sources. A later write still invalidates the projection.
    pub(crate) fn bk_delayed_lit(&mut self, left: &Expr, init: &Expr) {
        let Expr::Path(None, p) = strip_paren(left) else { return };
        let Some(l) = ident_of(p).and_then(|n| self.bk_local_of(n)) else { return };
        if self.bk.locals[l as usize].mutable == Some(false) {
            self.bk_lit_shadows(l, init, true);
        }
    }

    /// A local bound from a struct literal of a struct whose fields each name at most one of its lifetimes (and no
    /// type parameter, no outlives bound relates them): a hidden local per lifetime holds what the fields of that
    /// lifetime hold, and a copy read out of one (`p.inp`) holds that, not what the other fields borrow (Bk::shadows)
    fn bk_lit_shadows(&mut self, l: u32, init: &Expr, delayed: bool) {
        let lit = strip_paren(init) as *const Expr as usize;
        let Some((addr, order, sources)) = self.bk.lit_fields.take() else { return };
        let local = &self.bk.locals[l as usize];
        let Ty::Struct(owner) = local.ty else { return };
        if addr != lit || local.via_ref || self.bk.level < 2 || order.len() != sources.len() {
            return;
        }
        let def = &self.prog.structs[owner as usize];
        let Some(declared) = self.prog.adt_regions.get(&self.prog.base_of(owner)).cloned() else { return };
        if def.is_enum || !def.args.is_empty() || self.prog.unions.contains(&def.name) || self.prog.is_tuple(owner)
            || !declared.outlives.is_empty() || !declared.ty_outlives.is_empty() || declared.fields.len() != def.fields.len()
        {
            return;
        }
        // (each field's lifetime: Some(code) of one named lifetime, None of none or a region not followed (its
        // sources go to every lifetime's); the fields of no references hold nothing)
        let mut lts: Vec<Option<Option<u8>>> = Vec::with_capacity(def.fields.len());
        for (i, &(_, ty, _)) in def.fields.iter().enumerate() {
            if !self.bk_ty(ty).1 {
                lts.push(None);
                continue;
            }
            let codes = &declared.fields[i];
            let mut named: Vec<u8> = codes.iter().copied().filter(|&c| (c as usize) < declared.lts.len()).collect();
            named.sort_unstable();
            named.dedup();
            if named.len() > 1 {
                return;
            }
            // (a path written without lifetime arguments in a struct's field is of a type that has none (E0106
            // otherwise), and its type parameters are none here)
            let followed = codes.iter().all(|&c| (c as usize) < declared.lts.len() || matches!(c, crate::types::R_STATIC | crate::types::R_ELIDED_ADT));
            lts.push(Some(named.first().copied().filter(|_| followed)));
        }
        let mut groups: Vec<(u8, Vec<Src>)> = vec![];
        let mut wild: Vec<Src> = vec![];
        for (&fi, srcs) in order.iter().zip(&sources) {
            match lts.get(fi).copied().flatten() {
                Some(Some(code)) => match groups.iter_mut().find(|g| g.0 == code) {
                    Some(g) => g.1.extend(srcs.iter().copied()),
                    None => groups.push((code, srcs.clone())),
                },
                Some(None) => wild.extend(srcs.iter().copied()),
                None => {}
            }
        }
        if groups.len() < 2 && wild.is_empty() {
            return;
        }
        let mut fields = vec![];
        let mut made: Vec<(u8, u32)> = vec![];
        for (i, &(_, ty, _)) in def.fields.iter().enumerate() {
            let Some(Some(code)) = lts[i] else { continue };
            if delayed || !super::borrowck::is_copy(self.prog, ty, 0) {
                if !wild.is_empty() || !groups.iter().any(|(c, srcs)| *c == code && srcs.is_empty()) {
                    continue;
                }
            }
            let hidden = match made.iter().find(|m| m.0 == code) {
                Some(m) => m.1,
                None => {
                    let mut srcs: Vec<Src> = groups.iter().find(|g| g.0 == code).map(|g| g.1.clone()).unwrap_or_default();
                    srcs.extend(wild.iter().copied());
                    srcs.sort_unstable_by_key(|s| match *s { Src::Loan(x) => (0, x), Src::Local(x) => (1, x) });
                    srcs.dedup();
                    let id = self.bk_scope_sources(ty, srcs);
                    self.bk.shadows.push((id, l));
                    made.push((code, id));
                    id
                }
            };
            fields.push((i, Src::Local(hidden)));
        }
        if !fields.is_empty() {
            self.bk.local_fields.insert(l, CallFields { owner, option: false, fields, shadow: true });
        }
    }

    pub(super) fn bk_const_move_source(&self, expr: &Expr) -> Option<u32> {
        let Expr::Path(None, path) = strip_paren(expr) else { return None };
        self.bk_local_of(super::ident_of(path)?)
    }

    pub(super) fn bk_const_variant(&mut self, name: &str, init: &Expr, source: Option<u32>) {
        use super::const_drop::{ConstValue, enum_value, written_variant_drops};

        let Some(local) = self.bk_local_of(name) else { return };
        let ty = self.bk.locals[local as usize].ty;
        if !enum_value(self.prog, ty) {
            return;
        }
        if let Some(from) = source
            && self.bk.locals[from as usize].ty == ty && !self.bk.locals[from as usize].copy
        {
            self.bk_ev(Ev::ConstValue(local, ConstValue::MovedFrom(from)));
        } else if let Some(drops) = written_variant_drops(self.prog, ty, init, |name| self.lookup(name).is_some()) {
            self.bk_ev(Ev::ConstValue(local, ConstValue::Variant(drops)));
        }
    }

    /// `left = value` (after the value is computed)
    pub(crate) fn bk_assign(&mut self, left: &Expr, srcs: &[Src]) {
        if !self.bk_on() {
            return;
        }
        if !srcs.is_empty() && self.bk.level >= 2
            && let Expr::Unary(op, guard, _) = strip_paren(left)
            && op == "*"
            && let Some(owner) = self.bk_guard_owner(guard)
        {
            self.bk_flow_into(owner, srcs);
        }
        // A store through a temporary write guard flows into the lock.
        // The borrow of the stored value can outlive the guard itself.
        if !srcs.is_empty() && self.bk.level >= 2
            && let Expr::Unary(op, guard, _) = strip_paren(left)
            && op == "*"
            && let Expr::MethodCall(acquire, unwrap, _, _, _) = strip_paren(guard)
            && matches!(unwrap.as_str(), "unwrap" | "expect")
            && let Expr::MethodCall(lock, method, _, args, _) = strip_paren(acquire)
            && args.is_empty()
            && let Some((place, Some(Ty::Struct(sid)))) = self.bk_place(strip_paren(lock))
            && matches!((self.std_struct_name(sid), method.as_str()), ("Mutex", "lock") | ("RwLock", "write"))
            && self.bk.locals[place.local as usize].refs
        {
            self.bk_ev(Ev::Flow(place.local, srcs.to_vec()));
        }
        let Some((p, pt)) = self.bk_place(strip_paren(left)) else {
            self.bk_mut_rvalue(left, None, true, expr_start(left));
            return;
        };
        let l = p.local;
        let whole = p.proj.is_empty();
        if whole {
            self.bk.iter_items.remove(&l);
            self.bk.callback_items.remove(&l);
        }
        // (a reference to what holds references (`&mut &u8`): see Ev::Store)
        let deep = matches!(pt, Some(Ty::Ref(_, i)) if self.bk_ty(*i).1);
        // (`*x = ..` / `x.f = ..` through a reference parameter: what is stored outlives the function)
        let through = p.owned_len() < p.proj.len() && self.bk.params.contains(&l);
        let derefs = p.proj.iter().filter(|x| matches!(x, Proj::Deref(false))).count() as u32;
        // (the local's loans are not known by field: through `*q.0` of `q = (&mut p, &mut z)` it is not known which
        // it points to, so only a store through derefs of the whole local (`*q`, `**q`, `(*q).f`) is followed)
        let whole_derefs = p.proj.iter().take_while(|x| matches!(x, Proj::Deref(false))).count() as u32 == derefs;
        // (the old value is dropped by the assignment: a `Drop` that may see what it borrows uses its loans there
        // (`base = false;` before `wrapper = W(&mut base);` in a loop, E0506), as at its scope's end)
        if let (true, Some(t)) = (whole, pt) {
            if self.bk.locals[l as usize].refs && self.bk.level >= 2 && self.dropck(t, 0) {
                self.bk_ev(Ev::Acc(p.clone(), Acc::Drop, err_pos(left)));
            }
        }
        // (a value that holds what the local holds (`r = &mut *r;`, `r = r;`): what it holds now, taken before the
        // write clears it (a hidden local holds it), so the new value keeps the old loans of what r points to)
        let snap;
        let srcs = if whole && self.bk.locals[l as usize].refs && srcs.contains(&Src::Local(l)) {
            let id = self.bk.locals.len() as u32;
            let (ty, copy) = (self.bk.locals[l as usize].ty, self.bk.locals[l as usize].copy);
            self.bk.locals.push(Local { name: "<old>".into(), ty, copy, refs: true, mutable: None, decl: super::SP, via_ref: false });
            self.bk_ev(Ev::Bind(id, true));
            self.bk_ev(Ev::Def(id, vec![Src::Local(l)]));
            snap = srcs.iter().map(|&s| if s == Src::Local(l) { Src::Local(id) } else { s }).collect::<Vec<Src>>();
            &snap[..]
        } else {
            srcs
        };
        self.bk_ev(Ev::Acc(p, Acc::Write, err_pos(left)));
        if through && !srcs.is_empty() {
            self.bk_ev(Ev::Escape(srcs.to_vec()));
        }
        // (through a `&mut` the local holds: what is stored is held by what it points to)
        if !through && derefs > 0 && whole_derefs && !srcs.is_empty() && self.bk.locals[l as usize].refs {
            self.bk_ev(Ev::Store(l, derefs, deep, srcs.to_vec()));
        }
        if self.bk.locals[l as usize].refs {
            if whole {
                // (a reborrow through the local itself (`y = &mut *y;`, `y = y;`): overwriting y kills the loans of
                // what its old value points to (Polonius' loan_killed_at), the new value's too. What the old value
                // borrowed stays with the reborrow)
                // (only those through a reference: a loan of an owned part (`s = S { r: &s.n, .. }`) stays, and writing
                // `s.n` while it lives conflicts)
                let srcs: Vec<Src> = srcs.iter().copied().filter(|s| !matches!(s, Src::Loan(ln) if self.bk.loans[*ln as usize].place.local == l && self.bk.loans[*ln as usize].place.owned_len() < self.bk.loans[*ln as usize].place.proj.len())).collect();
                // As for a let binding, a collected value cannot keep the adapter's
                // private captures alive. Preserve loans carried by its actual items.
                let srcs = self.bk_kept_by(srcs, self.bk.locals[l as usize].ty);
                self.bk_ev(Ev::Def(l, srcs));
            } else if !srcs.is_empty() {
                self.bk_ev(Ev::Flow(l, srcs.to_vec()));
            }
        }
    }

    /// The value returned (e): only what e borrows directly is checked (`&x`, `x.as_str()`, a local, the branches of
    /// an `if` / `match` / block). What flows through other calls is approximated too coarsely for this check
    /// (`v.get(0).cloned()` holds no loan of v)
    pub(crate) fn bk_ret(&mut self, e: &Expr) {
        if !self.bk_on() {
            return;
        }
        // (the fn's tail `match`: each arm's value was returned at its arm, while its bindings were in scope, and is
        // reported there, as rustc does (`Some(source) => { let r = source.get(); Some(r) }`), not at the match)
        if matches!(e, Expr::Match(..)) && self.bk.tail == e as *const Expr as usize {
            return;
        }
        let mut srcs = vec![];
        self.bk_direct(e, &mut srcs);
        // (a local `c: &&U` returned as a `&U`, or passed to a constructor whose field is a `&U` (`Some(c)` returned as
        // an `Option<&U>`): the deref coercion copies `*c` out, so the value holds what that holds, not the loan c is
        // (as at a coercion site of a `let` or an argument, bk_copy_out_of))
        if self.bk.level >= 2 && srcs.iter().any(|s| matches!(s, Src::Local(_))) {
            let local_of = |me: &Self, a: &Expr| -> Option<(u32, Ty)> {
                let Expr::Path(None, p) = strip_paren(a) else { return None };
                let l = me.bk_local_of(super::ident_of(p)?)?;
                match me.bk.locals[l as usize].ty {
                    Ty::Ref(_, u @ Ty::Ref(false, _)) => Some((l, *u)),
                    _ => None,
                }
            };
            let mut coerced: Vec<(u32, Ty)> = vec![];
            match strip_paren(e) {
                x @ Expr::Path(..) => {
                    if let (Some((l, u)), Ty::Ref(_, r)) = (local_of(self, x), self.ret) {
                        if Ty::Ref(false, r) == u || matches!(u, Ty::Ref(false, i) if *i == *r) {
                            coerced.push((l, u));
                        }
                    }
                }
                Expr::Call(f, args) if matches!(&**f, Expr::Path(_, p) if p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_uppercase()))) => {
                    if let Some(Ty::Struct(sid)) = self.peek(e) {
                        let targs = &self.prog.structs[sid as usize].args;
                        for a in args {
                            if let Some((l, u)) = local_of(self, a) {
                                if targs.contains(&u) && !targs.contains(&self.bk.locals[l as usize].ty) {
                                    coerced.push((l, u));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            for (l, u) in coerced {
                let c = self.bk_copy_out_of(l, u);
                for s in srcs.iter_mut() {
                    if *s == Src::Local(l) {
                        *s = Src::Local(c);
                    }
                }
            }
        }
        // (`&f()`: a borrow of a temporary, which is not promoted to a static (as direct_temps))
        let mut x = e;
        while let Expr::Paren(i) = x {
            x = i;
        }
        if let Expr::Ref(m, t) = x {
            let made = match &**t {
                Expr::MethodCall(..) => true,
                Expr::Call(f, _) => matches!(&**f, Expr::Path(_, p) if !rustc_promotable_call(p) && !promotable_layout_query(self.prog, p) && p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_'))),
                Expr::Macro(p, ..) => p.segs.last().is_some_and(|s| s.name == "vec" || s.name == "format"),
                _ => false,
            };
            // (not of a reference: `&h()` with h returning `&'static str` is deref-coerced to what h returns)
            if made && self.bk.level >= 2 && self.peek(t).is_some_and(|ty| !matches!(ty, Ty::Ref(..) | Ty::Ptr(..))) {
                let id = self.bk.locals.len() as u32;
                self.bk.locals.push(Local { name: TEMP.to_string(), ty: Ty::Unit, copy: true, refs: false, mutable: Some(true), decl: super::SP, via_ref: false });
                self.bk_ev(Ev::Bind(id, true));
                let ln = self.bk.loans.len() as u32;
                let sp = err_pos(t);
                self.bk.loans.push(Loan { place: BPlace { local: id, proj: vec![] }, mutable: *m, sp, at: sp, quiet: true, capture: false });
                srcs.push(Src::Loan(ln));
            }
        }
        if !srcs.is_empty() {
            // (a chain of method calls is reported where it starts (rustc's span of the returned value), not at its
            // last method's name: `raw\n.iter()\n.collect()`)
            // (a block's value, a match arm's `{ let r = ..; Some(r) }`: at its tail, as rustc reports it)
            let mut tail = e;
            loop {
                match tail {
                    Expr::Paren(i) => tail = i,
                    Expr::Block(None, _, b) => match b.stmts.last() {
                        Some(crate::parse::Stmt::Expr(t, false)) => tail = t,
                        _ => break,
                    },
                    _ => break,
                }
            }
            let mut x = tail;
            while let Expr::Paren(i) | Expr::Ref(_, i) = x {
                x = i;
            }
            let sp = if matches!(x, Expr::MethodCall(..)) { super::expr_start(x) } else { pos(tail) };
            self.bk_ev(Ev::Ret(srcs, if sp.line == 0 { pos(e) } else { sp }, matches!(strip_paren(tail), Expr::Ref(..))));
        }
    }

    /// What the value of e holds under the borrows it is (a chain's root local's loans: `parts.first()` holds what parts
    /// holds)
    /// e is an iterator made by `copied` / `cloned` of an iterator, through adapters that hold it (`v.iter().copied()`,
    /// `v.iter().cloned().filter(..)`): its items are copies
    /// A closure that takes its items' referents by value: every parameter a `&pat` binding by value (`|&e| (e, 1)`),
    /// or one parameter dereferenced as the whole body (`|e| *e`). What it makes holds what the items point to, not the
    /// items' references (Bk's `copies`)
    pub(crate) fn clo_copies_out(c: &Expr) -> bool {
        fn by_value(p: &Pat) -> bool {
            match p {
                Pat::Ident(by_ref, _, _, sub) => !*by_ref && sub.as_deref().is_none_or(by_value),
                Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) | Pat::Or(v, _) => v.iter().all(by_value),
                Pat::Struct(_, fs, _) => fs.iter().all(|f| by_value(&f.1)),
                Pat::Ref(..) => false,
                _ => true,
            }
        }
        let Expr::Closure(_, ps, _, body, _) = strip_paren(c) else { return false };
        if ps.is_empty() {
            return false;
        }
        if ps.iter().all(|(p, _)| matches!(p, Pat::Ref(false, q) if by_value(q))) {
            return true;
        }
        let mut b: &Expr = body;
        while let Expr::Block(None, _, blk) = b {
            match blk.stmts.as_slice() {
                [crate::parse::Stmt::Expr(x, false)] => b = x,
                _ => break,
            }
        }
        matches!((ps.as_slice(), strip_paren(b)), ([(Pat::Ident(false, _, n, None), _)], Expr::Unary(op, x, _)) if op == "*" && matches!(strip_paren(x), Expr::Path(None, xp) if ident_of(xp).is_some_and(|xn| xn == n)))
    }

    /// A callback of `map` / `and_then` of an `Option<T>` (or a `Result<T, E>` whose E holds no reference) whose result
    /// is made of what the references in its T point to, never those references: a closure that reads its bindings by
    /// value through them (`|s| *s`, `|(k, v)| (*k, *v)`, `|p| p.1`, `|&s| s`, `|s| s.clone()`), or a fn whose result
    /// names none of its parameter's outer region (`fn de<'a>(s: &&'a str) -> &'a str`). The result holds what the
    /// receiver's references point to, not their loans (rustc's `v.first().map(|s| *s)` of a `Vec<&str>`, then
    /// `v.clear()`)
    pub(crate) fn bk_clo_copies_referent(&self, recv: &Expr, receiver: Ty, c: &Expr) -> bool {
        let Ty::Struct(id) = receiver else { return false };
        if self.prog.has_param(receiver) {
            return false;
        }
        let input = match (self.std_struct_name(id), self.prog.structs[id as usize].args.as_slice()) {
            ("Option", [input]) => *input,
            ("Result", [input, error]) if !has_refs(self.prog, *error, 0)
                || !self.bk.borrowed_errors.is_empty() && self.bk_place(recv).is_some_and(|(place, _)| {
                    place.proj.is_empty() && self.bk.borrowed_errors.iter().any(|&(l, _)| l == place.local)
                }) => *input,
            _ => return false,
        };
        // A queue yields its item by value. The item may carry loans
        // stored in the queue, but cannot borrow the slot used to take it.
        if let Ty::Ref(true, Ty::Struct(queue)) = input
            && let Expr::Closure(_, params, _, body, _) = strip_paren(c)
            && let [(Pat::Ident(false, false, binding, None), _)] = params.as_slice()
            && let Expr::MethodCall(owner, method, generics, args, _) = strip_paren(body)
            && generics.is_empty() && args.is_empty()
            && matches!(strip_paren(owner), Expr::Path(None, p) if ident_of(p) == Some(binding))
            && self.prog.user_trait_methods(method).is_empty()
            && matches!((self.std_struct_name(*queue), method.as_str()),
                ("IntoIter" | "Iter" | "IterMut", "next" | "next_back")
                | ("Vec", "pop") | ("VecDeque", "pop_back" | "pop_front"))
        {
            return true;
        }
        self.bk_callback_copies_referent(input, c)
    }

    /// After the sources of a place receiver of type receiver (an `Option` / `Result` of references) were kept apart
    /// from a call's result that copies out of what they point to (bk_clo_copies_referent, recv_apart_begin): what the
    /// receiver's local holds, read through those references (bk_copy_out_of of each type they point to), not their
    /// loans (`let r = v.first().ok_or(0); let q = r.map(|s| *s); v.clear();`)
    pub(crate) fn bk_referent_copies(&mut self, call: &Expr, receiver: Ty, from: usize) {
        let Ty::Struct(id) = receiver else { return };
        let Some(&input) = self.prog.structs[id as usize].args.first() else { return };
        let pointee = |t: Ty| match t {
            Ty::Ref(_, &u) => Some(u),
            _ => None,
        };
        let us: Vec<Ty> = match input {
            Ty::Ref(_, &u) => vec![u],
            Ty::Struct(s) if self.prog.is_tuple(s) => self.prog.structs[s as usize].args.iter().filter_map(|&a| pointee(a)).collect(),
            _ => vec![],
        };
        if us.is_empty() || !self.bk_on() {
            return;
        }
        let Some(srcs) = self.bk.frames.last().and_then(|f| f.get(from..)).map(<[_]>::to_vec) else { return };
        let mut out = vec![];
        let mut copies = vec![];
        for s in srcs {
            match s {
                Src::Local(l) if self.bk.locals[l as usize].ty == receiver => {
                    if let Some(&(_, error)) = self.bk.borrowed_errors.iter().find(|&&(local, _)| local == l) {
                        copies.push(error);
                        out.push(Src::Local(error));
                    }
                    for &u in &us {
                        let c = self.bk_copy_out_of(l, u);
                        copies.push(c);
                        out.push(Src::Local(c));
                    }
                }
                s => out.push(s),
            }
        }
        if !copies.is_empty() {
            self.bk.referent_copies.insert(call as *const Expr as usize, copies);
        }
        if let Some(f) = self.bk.frames.last_mut() {
            f.truncate(from);
            f.extend(out);
        }
    }

    /// An iterator chain whose items a `map` makes with a callback that copies out of its items' referents
    /// (bk_callback_copies_referent), through adapters that pass the items on: `v.iter().map(|p| p.1)`,
    /// `v.iter().map(|s| *s).filter(..)`. What is made of its items holds what the items point to, not their loans
    pub(crate) fn bk_iter_copies_referent(&self, e: &Expr) -> bool {
        let mut e = strip_paren(e);
        for _ in 0..16 {
            let Expr::MethodCall(r, name, _, args, _) = e else { return false };
            let Some(Ty::Struct(sid)) = self.peek(e) else { return false };
            if !self.prog.is_prelude_ty(Ty::Struct(self.prog.base_of(sid))) {
                return false;
            }
            match (name.as_str(), self.std_struct_name(sid)) {
                ("map", "Map") => {
                    let ([f], [_, callback, _]) = (args.as_slice(), self.prog.structs[sid as usize].args.as_slice()) else { return false };
                    let Some((params, _)) = self.closure_sig(*callback) else { return false };
                    let [input] = params.as_slice() else { return false };
                    return !self.prog.has_param(*input) && (self.bk_callback_copies_referent(*input, f)
                        || self.bk_maps_copied_item(r, *input, f));
                }
                ("filter", "Filter") | ("take", "Take") | ("skip", "Skip") | ("rev", "Rev") | ("fuse", "Fuse") | ("step_by", "StepBy")
                | ("take_while", "TakeWhile") | ("skip_while", "SkipWhile") | ("inspect", "Inspect") => e = strip_paren(r),
                _ => return false,
            }
        }
        false
    }

    /// In v.iter().map(|&(_, opt)| opt.map(...)), all bindings
    /// come from a copy of the item. Check for another path to v
    /// through a capture before releasing its storage loan.
    fn bk_maps_copied_item(&self, iter: &Expr, input: Ty, callback: &Expr) -> bool {
        let Expr::Closure(_, params, _, body, _) = strip_paren(callback) else { return false };
        let [(pat @ Pat::Ref(false, _), _)] = params.as_slice() else { return false };
        let Expr::MethodCall(x, method, _, args, _) = value_tail(body) else { return false };
        if method != "map" || may_exit(body, 0, true) || has_macro(body) {
            return false;
        }
        let [Expr::Closure(_, inner, _, result, _)] = args.as_slice() else { return false };
        let [(binding, _)] = inner.as_slice() else { return false };
        // A second capture may itself be borrowed by the result. Only
        // detach references forwarded from the nested callback's input.
        let forwarded = |e: &Expr| {
            self.peek(e).is_some_and(|t| !self.prog.has_param(t) && !has_refs(self.prog, t, 0))
                || crate::ast_closure::free_vars(e).iter().all(|n| pat_binds(binding, n))
        };
        match strip_paren(result) {
            Expr::Tuple(items) if items.iter().all(forwarded) => {}
            value if forwarded(value) => {}
            _ => return false,
        }
        let Expr::Path(None, p) = strip_paren(x) else { return false };
        let Some(name) = ident_of(p) else { return false };
        if let Expr::Block(None, false, block) = strip_paren(body)
            && !block.stmts.iter().rev().skip(1).all(|stmt| {
                matches!(stmt, crate::parse::Stmt::Let(p, _, _, _, _) if !pat_binds(p, name))
            })
        {
            return false;
        }
        let Some(Ty::Struct(id)) = self.peek(x) else { return false };
        let Expr::MethodCall(source, m, _, a, _) = strip_paren(iter) else { return false };
        let Expr::Path(None, path) = strip_paren(source) else { return false };
        let Some(local) = ident_of(path) else { return false };
        let (mut refs, mut copies) = (vec![], vec![]);
        m == "iter" && a.is_empty() && matches!(self.std_struct_name(id), "Option" | "Result")
            && self.bk_referent_bindings(pat, input, 0, &mut refs, &mut copies, 0)
            && refs.is_empty() && copies.contains(&name)
            && !crate::ast_closure::free_vars(callback).iter().any(|var| var == local)
    }

    /// An eager consumer may retain a borrow of the map input itself.
    /// Prove only that the callback captures are absent. Do not use this
    /// proof to release the input collection.
    pub(crate) fn bk_returned_input(&self, input: Ty, param: &str, body: &Expr, output: Ty) -> bool {
        let Ty::Ref(false, Ty::Struct(owner)) = input else { return false };
        if self.prog.has_param(output) { return false; }
        let (value, ok, fallible) = if let Ty::Struct(id) = output && self.std_struct_name(id) == "Result"
            && let [ok, err] = self.prog.structs[id as usize].args.as_slice()
            && !has_refs(self.prog, *err, 0)
            && let Expr::Call(ctor, args) = value_tail(body)
            && matches!(strip_paren(ctor), Expr::Path(None, path) if ident_of(path) == Some("Ok"))
            && self.lookup("Ok").is_none() && !self.prog.index.contains_key("Ok")
            && !crate::ast_closure::binds_name(body, "Ok", 0)
            && let [v] = args.as_slice()
        {
            (v, *ok, true)
        } else {
            (value_tail(body), output, false)
        };
        self.bk_parameter_view(*owner, param, value, ok)
            && !crate::ast_closure::binds_name(body, param, 0)
            && !may_exit_except_err(body, 0, true, !fallible, fallible && self.lookup("Err").is_none() && !self.prog.index.contains_key("Err")
                && !crate::ast_closure::binds_name(body, "Err", 0))
    }

    fn bk_parameter_view(&self, owner: u32, param: &str, value: &Expr, ty: Ty) -> bool {
        if !has_refs(self.prog, ty, 0) { return true; }
        let is_input = |expr| matches!(strip_paren(expr), Expr::Path(None, path) if ident_of(path) == Some(param));
        match (strip_paren(value), ty) {
            (v, Ty::Ref(false, Ty::Struct(s))) if *s == owner => is_input(v),
            (Expr::Ref(false, x), Ty::Ref(false, t))
                if let Expr::Field(base, field, _) = strip_paren(x) =>
                is_input(base) && self.prog.structs[owner as usize].fields.iter().any(|(f, a, _)| f == field && a == t),
            (Expr::Tuple(args), Ty::Struct(id)) if self.prog.is_tuple(id) => {
                let fields = &self.prog.structs[id as usize].fields;
                fields.len() == args.len() && fields.iter().zip(args).all(|((_, t, _), arg)|
                    self.bk_parameter_view(owner, param, arg, *t))
            }
            (Expr::Call(ctor, args), Ty::Struct(id)) if self.prog.structs[id as usize].is_enum
                && let Expr::Path(None, path) = strip_paren(ctor)
                && path.segs.len() >= 2
                && let [arg] = args.as_slice() && is_input(arg)
                && let Some([(_, Ty::Ref(false, Ty::Struct(s)), _)]) = variant_fields(self.prog, id, path) => *s == owner,
            _ => false,
        }
    }

    /// A tuple of offsets and shared reference fields copied from the sole
    /// shared input cannot carry a borrow of a buffer used to compute offsets.
    pub(crate) fn bk_tuple_views_from_input(&self, input: Ty, param: &str, body: &Expr, output: Ty) -> bool {
        let Ty::Ref(false, Ty::Struct(owner)) = input else { return false };
        // A fallible map can propagate errors through ?, but a
        // reference-free error cannot retain a captured loan.
        if let Ty::Struct(result) = output && self.std_struct_name(result) == "Result"
            && let [ok, err] = self.prog.structs[result as usize].args.as_slice()
            && !has_refs(self.prog, *err, 0) && !self.prog.has_param(output)
            && let Expr::Call(ctor, values) = value_tail(body)
            && matches!(strip_paren(ctor), Expr::Path(None, path) if ident_of(path) == Some("Ok"))
            && let [tuple @ Expr::Tuple(_)] = values.as_slice()
        {
            return !may_exit_with(body, 0, true, false) && !crate::ast_closure::binds_name(body, param, 0)
                && self.bk_input_view(*owner, param, tuple, *ok, true);
        }
        matches!(value_tail(body), Expr::Tuple(_)) && !self.prog.has_param(output)
            && !may_exit(body, 0, true) && !crate::ast_closure::binds_name(body, param, 0)
            && self.bk_input_view(*owner, param, value_tail(body), output, false)
    }

    fn bk_input_view(&self, owner: u32, param: &str, expr: &Expr, ty: Ty, allow_borrow: bool) -> bool {
        if !has_refs(self.prog, ty, 0) { return true; }
        match (strip_paren(expr), ty) {
            (Expr::Tuple(parts), Ty::Struct(tuple)) if self.prog.is_tuple(tuple) => {
                let fields = &self.prog.structs[tuple as usize].fields;
                fields.len() == parts.len() && fields.iter().zip(parts).all(|((_, ty, _), expr)|
                    self.bk_input_view(owner, param, expr, *ty, allow_borrow))
            }
            (Expr::MethodCall(receiver, method, generics, args, _), Ty::Ref(false, Ty::Str))
                if allow_borrow && method == "as_str" && args.is_empty() && generics.is_empty()
                    && let Expr::Field(base, field, _) = strip_paren(receiver) =>
                matches!(strip_paren(base), Expr::Path(None, path) if ident_of(path) == Some(param))
                    && self.prog.structs[owner as usize].fields.iter().any(|(name, t, _)|
                        name == field && matches!(t, Ty::Struct(s) if self.std_struct_name(*s) == "String")),
            (Expr::Field(base, field, _), Ty::Ref(false, _)) =>
                matches!(strip_paren(base), Expr::Path(None, path) if ident_of(path) == Some(param))
                    && self.prog.structs[owner as usize].fields.iter().any(|(name, t, _)| name == field && *t == ty),
            _ => false,
        }
    }

    /// For vec.iter().map(|entry| (entry.key, entry.value)), a collection
    /// keeps the references copied out of the entries, not the Vec's loan.
    pub(crate) fn bk_extended_views(&self, arg: &Expr) -> Option<u32> {
        let Expr::MethodCall(iter, map, _, args, _) = strip_paren(arg) else { return None };
        if map != "map" { return None; }
        let Expr::MethodCall(vec, method, _, empty, _) = strip_paren(iter) else { return None };
        if method != "iter" || !empty.is_empty() { return None; }
        let (place, Some(Ty::Struct(sid))) = self.bk_place(vec)? else { return None };
        if !place.proj.is_empty() || self.std_struct_name(sid) != "Vec" { return None; }
        let [Expr::Closure(_, params, _, body, _)] = args.as_slice() else { return None };
        let [(Pat::Ident(false, false, param, None), _)] = params.as_slice() else { return None };
        let Ty::Struct(adapter) = self.peek(arg)? else { return None };
        if self.std_struct_name(adapter) != "Map" { return None; }
        let [_, callback, output] = self.prog.structs[adapter as usize].args.as_slice() else { return None };
        let (inputs, _) = self.closure_sig(*callback)?;
        let [input] = inputs.as_slice() else { return None };
        self.bk_tuple_views_from_input(*input, param, body, *output).then_some(place.local)
    }

    /// A callback whose input is of type input that makes its result of what the references in its input point to
    /// (bk_clo_copies_referent)
    pub(crate) fn bk_callback_copies_referent(&self, input: Ty, c: &Expr) -> bool {
        let c = strip_paren(c);
        if let Some(f) = self.fn_item(c) {
            let sig = &self.prog.sigs[f as usize];
            return sig.params.len() == 1 && sig.params[0] == input && !sig.is_unsafe && !sig.is_extern
                && !self.prog.overloads.contains_key(crate::program::overload_key(&self.prog.names[f as usize]))
                && self.bk_ret_skips_reference_region(f, 0);
        }
        let Expr::Closure(_, ps, _, body, _) = c else { return false };
        let [(p, _)] = ps.as_slice() else { return false };
        if may_exit(body, 0, true) || has_macro(body) {
            return false;
        }
        // In `fields.iter().map(|f| &f.ty)` over Vec<&Field>, the
        // projection borrows the original Field, not its slot in fields.
        // Only follow a shared inner reference to a direct field. A Vec<Field>
        // or an overloaded dereference can still borrow the iterator storage.
        if let Ty::Ref(_, Ty::Ref(false, Ty::Struct(id))) = input
            && let Pat::Ident(false, _, param, None) = p
            && let Expr::Ref(false, value) = strip_paren(body)
            && let Expr::Field(base, name, _) = strip_paren(value)
            && matches!(strip_paren(base), Expr::Path(None, path) if ident_of(path) == Some(param.as_str()))
            && self.prog.structs[*id as usize].fields.iter().any(|f| f.0 == *name)
        {
            return true;
        }
        // Both outcomes are views of the inner str. Neither needs the outer
        // reference to the iterator's slot after the callback returns.
        if matches!(input, Ty::Ref(_, Ty::Ref(false, Ty::Str)))
            && let Pat::Ident(false, _, param, None) = p
            && let Expr::MethodCall(view, unwrap, g, args, _) = strip_paren(body)
            && unwrap == "unwrap_or" && g.is_empty()
            && let [fallback] = args.as_slice()
            && matches!(strip_paren(fallback), Expr::Path(None, path) if ident_of(path) == Some(param.as_str()))
            && let Expr::MethodCall(receiver, method, g, patterns, _) = strip_paren(view)
            && matches!(method.as_str(), "strip_prefix" | "strip_suffix") && g.is_empty()
            && matches!(patterns.as_slice(), [Expr::Ref(false, x)] if matches!(strip_paren(x), Expr::Path(None, _)))
            && matches!(strip_paren(receiver), Expr::Path(None, path) if ident_of(path) == Some(param.as_str()))
            && self.prog.user_trait_methods(method).is_empty()
        {
            return true;
        }
        let (mut refs, mut copies) = (vec![], vec![]);
        self.bk_referent_bindings(p, input, 0, &mut refs, &mut copies, 0) && self.bk_copies_referent_value(body, &refs, &copies, 0)
    }

    /// The bindings of a callback's parameter pattern p of type t: refs, the references to the referent (a binding of
    /// a reference, or one by reference through it: `(k, v)` of a `&(K, V)`), and copies, what holds nothing of the
    /// receiver's references (a value that holds no reference, or one under a `&` pattern, a copy out of the referent).
    /// mode: 0 as written, 1 by reference (default binding modes), 2 under a `&` pattern
    fn bk_referent_bindings<'p>(&self, p: &'p Pat, t: Ty, mode: u8, refs: &mut Vec<&'p str>, copies: &mut Vec<&'p str>, depth: u8) -> bool {
        if depth > 8 {
            return false;
        }
        match p {
            Pat::Wild => true,
            Pat::Ident(false, _, n, None) => {
                if mode == 2 || mode == 0 && !has_refs(self.prog, t, 0) {
                    copies.push(n);
                } else if mode == 1 || matches!(t, Ty::Ref(..)) {
                    refs.push(n);
                } else {
                    return false;
                }
                true
            }
            Pat::Ref(false, q) if mode == 0 => match t {
                Ty::Ref(_, &inner) => self.bk_referent_bindings(q, inner, 2, refs, copies, depth + 1),
                _ => false,
            },
            Pat::Tuple(qs) => {
                let (t, mode) = match t {
                    Ty::Ref(false, &inner) if mode == 0 => (inner, 1),
                    _ => (t, mode),
                };
                let Ty::Struct(sid) = t else { return false };
                let ts = &self.prog.structs[sid as usize].args;
                self.prog.is_tuple(sid) && qs.len() == ts.len()
                    && qs.iter().zip(ts.iter()).all(|(q, &t)| self.bk_referent_bindings(q, t, mode, refs, copies, depth + 1))
            }
            _ => false,
        }
    }

    /// A callback's value made only of what its refs point to and of its copies (bk_clo_copies_referent)
    fn bk_copies_referent_value(&self, e: &Expr, refs: &[&str], copies: &[&str], depth: u8) -> bool {
        if depth > 8 {
            return false;
        }
        // (the root binding of a place read through it: `s`, `p.0`, `(*s).f`)
        fn root<'e>(e: &'e Expr) -> Option<&'e str> {
            match strip_paren(e) {
                Expr::Path(None, p) => ident_of(p),
                Expr::Field(x, ..) => root(x),
                Expr::Unary(op, x, _) if op == "*" => root(x),
                _ => None,
            }
        }
        let bound = |n: &str| refs.contains(&n) || copies.contains(&n);
        let e = strip_paren(e);
        // (a value that holds no reference holds nothing of the receiver: `s.len()`, `*n + 1`)
        if self.peek(e).is_some_and(|t| !has_refs(self.prog, t, 0)) && !matches!(e, Expr::Closure(..)) {
            return true;
        }
        match e {
            Expr::Lit(..) => true,
            // (a binding: a copy, not a reference to the referent; any other name, a capture's or a const's, holds
            // what the callback's own sources do)
            Expr::Path(None, p) => ident_of(p).is_none_or(|n| !refs.contains(&n)),
            Expr::Path(..) => true,
            // (`*s`, `*p.1`, `p.1`: read by value through a reference to the referent)
            Expr::Unary(op, x, _) if op == "*" => root(x).is_some_and(bound),
            Expr::Field(x, ..) => root(x).is_some_and(bound),
            // (`s.clone()` of a `&&str`: Clone's Self is the referent's type, `&str`. Only when the call's type says it is
            // Clone's or ToOwned's copy of the referent: of a reference to it, the referent's type (a `&NonClone`'s
            // `s.clone()` copies the reference into the receiver); of a place read through one or of a copy, the
            // place's own type. Not a program's own method of the name (`fn clone(&self) -> &Self` returns a borrow
            // of what s points to))
            // (`Clone::clone(s)`, `ToOwned::to_owned(s)` of a reference to the referent: the referent's copy, as `s.clone()`
            // of a `&&str` is, when the call's type is the referent's. The path names the trait, so a method of the
            // referent's own of the name does not count; a program's own trait of the name does not either)
            Expr::Call(f, a) if a.len() == 1 && matches!(strip_paren(f), Expr::Path(None, p) if p.segs.len() == 2
                && p.segs.iter().all(|s| s.args.is_empty())
                && matches!((p.segs[0].name.as_str(), p.segs[1].name.as_str()), ("Clone", "clone") | ("ToOwned", "to_owned"))
                && !self.prog.user_traits.contains(p.segs[0].name.as_str())) =>
            {
                matches!(strip_paren(&a[0]), Expr::Path(None, p) if ident_of(p).is_some_and(|n| refs.contains(&n)))
                    && matches!(self.peek(&a[0]), Some(Ty::Ref(_, &i)) if self.peek(e) == Some(i))
            }
            Expr::MethodCall(x, m, g, a, _) if g.is_empty() && a.is_empty() && matches!(m.as_str(), "clone" | "to_owned") => {
                let (xt, et) = (self.peek(x), self.peek(e));
                let pointee = match xt {
                    Some(Ty::Ref(_, &i)) => Some(i),
                    _ => None,
                };
                let copy = match strip_paren(x) {
                    Expr::Path(None, p) if ident_of(p).is_some_and(|n| refs.contains(&n)) => et.is_some() && et == pointee,
                    _ => et.is_some() && (et == xt || et == pointee),
                };
                let mut st = xt;
                while let Some(Ty::Ref(_, &i)) = st {
                    st = Some(i);
                }
                let own = match st {
                    Some(Ty::Struct(sid)) => self.prog.self_method(sid, m).is_some_and(|id| {
                        let sig = &self.prog.sigs[id as usize];
                        sig.impl_trait.is_none() && sig.trait_of.is_none()
                    }),
                    _ => false,
                };
                root(x).is_some_and(bound) && copy && !own && self.prog.user_trait_methods(m).is_empty()
            }
            // (`s.trim()` of a `&&str`, `p.1.trim()` of a `&(u8, &str)`: a str's or a slice's own method of what a
            // reference in the referent points to, which borrows that through the reference read out, as `*s` copies
            // it. Not a trait's method of the reference (`s.as_ref()`, `s.deref()`, `s.borrow()` take the outer one),
            // nor a pattern that may hold a reference (a closure, a captured `&str`))
            Expr::MethodCall(x, m, g, a, _) if g.is_empty() && STR_VIEWS.contains(&m.as_str()) => {
                let view = |t: Ty| matches!(t, Ty::Ref(_, Ty::Str | Ty::Slice(_)));
                let through = match strip_paren(x) {
                    Expr::Path(None, p) => ident_of(p).is_some_and(|n| {
                        refs.contains(&n) && matches!(self.peek(x), Some(Ty::Ref(_, &i)) if view(i))
                            || copies.contains(&n) && self.peek(x).is_some_and(view)
                    }),
                    Expr::Field(..) => root(x).is_some_and(bound) && self.peek(x).is_some_and(view),
                    _ => false,
                };
                through && self.prog.user_trait_methods(m).is_empty()
                    && a.iter().all(|y| match strip_paren(y) {
                        Expr::Lit(..) => true,
                        Expr::Closure(..) => false,
                        y => self.peek(y).is_some_and(|t| !has_refs(self.prog, t, 0)),
                    })
            }
            // (`&**v` of a `&&'a T`: a reborrow through the shared reference `*v` reads out, which lives as long as that
            // one does, as `*v` copies it (fancy-regex's `map.get(&g).map(|v| &**v)`). Not `&*v`, a borrow of v's own
            // referent)
            Expr::Ref(false, x) if let Expr::Unary(op, y, _) = strip_paren(x)
                && op == "*"
                && matches!(self.peek(y), Some(Ty::Ref(false, _))) =>
            {
                self.bk_copies_referent_value(y, refs, copies, depth + 1)
            }
            Expr::Cast(x, _) => self.bk_copies_referent_value(x, refs, copies, depth + 1),
            Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().all(|x| self.bk_copies_referent_value(x, refs, copies, depth + 1)),
            // (a tuple struct's or a variant's constructor: `Some(*s)`)
            Expr::Call(f, args) => {
                matches!(strip_paren(f), Expr::Path(_, p) if p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_uppercase())))
                    && self.fn_item(f).is_none()
                    && args.iter().all(|x| self.bk_copies_referent_value(x, refs, copies, depth + 1))
            }
            Expr::Block(None, false, blk) if blk.stmts.len() == 1 => {
                block_tail(blk).is_some_and(|x| self.bk_copies_referent_value(x, refs, copies, depth + 1))
            }
            _ => false,
        }
    }

    /// A closure `|x| x.m(..)` whose method takes x by reference and returns what x points to holds only
    /// (bk_ret_skips_self_region): its result holds the referent's contents, not the reference (object's
    /// `table.as_ref().map(|table| table.descriptors())`)
    pub(crate) fn bk_clo_referent_call(&self, c: &Expr) -> bool {
        let Expr::Closure(_, ps, _, body, _) = strip_paren(c) else { return false };
        let [(Pat::Ident(false, _, n, None), _)] = ps.as_slice() else { return false };
        let mut b: &Expr = body;
        while let Expr::Block(None, _, blk) = b {
            match blk.stmts.as_slice() {
                [crate::parse::Stmt::Expr(x, false)] => b = x,
                _ => return false,
            }
        }
        let Expr::MethodCall(recv, m, _, args, _) = strip_paren(b) else { return false };
        if !matches!(strip_paren(recv), Expr::Path(None, p) if ident_of(p).is_some_and(|x| x == n)) || args.iter().any(|a| mentions(a, n)) {
            return false;
        }
        let Some(Ty::Ref(_, Ty::Struct(sid))) = self.peek(recv) else { return false };
        if !self.prog.user_trait_methods(m).is_empty() {
            return false;
        }
        self.prog.self_method(*sid, m).is_some_and(|id| {
            let sig = &self.prog.sigs[id as usize];
            sig.impl_trait.is_none() && sig.trait_of.is_none() && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
                && self.bk_ret_skips_self_region(id)
        })
    }

    /// A closure given to `Option::map` / `and_then` of an `Option<&U>` that makes its result of copies out of what the
    /// reference points to: `|&e| e`, `|x| *x` (clo_copies_out), and `|x| &**x` of an `Option<&&W>`, a reborrow
    /// through two shared references, which outlives the outer one: the result holds what the receiver's references
    /// point to, not their loans (fancy-regex's `self.group_info_map.get(&g).map(|v| &**v)` of a map of `&'a Info`,
    /// then `self.visit(info)`)
    pub(crate) fn bk_clo_reborrows_referent(&self, c: &Expr, recv_ty: Ty) -> bool {
        let Ty::Struct(sid) = recv_ty else { return false };
        if self.std_struct_name(sid) != "Option" {
            return false;
        }
        let item = match self.prog.structs[sid as usize].args.as_slice() {
            [Ty::Ref(false, item)] => **item,
            _ => return false,
        };
        if Self::clo_copies_out(c) {
            return true;
        }
        let Expr::Closure(_, ps, _, body, _) = strip_paren(c) else { return false };
        let [(Pat::Ident(false, _, n, None), _)] = ps.as_slice() else { return false };
        if !matches!(item, Ty::Ref(false, _)) {
            return false;
        }
        let mut b: &Expr = body;
        while let Expr::Block(None, _, blk) = b {
            match blk.stmts.as_slice() {
                [crate::parse::Stmt::Expr(x, false)] => b = x,
                _ => return false,
            }
        }
        let Expr::Ref(false, x) = strip_paren(b) else { return false };
        let Expr::Unary(op, x, _) = strip_paren(x) else { return false };
        let Expr::Unary(op2, x, _) = strip_paren(x) else { return false };
        op == "*" && op2 == "*" && matches!(strip_paren(x), Expr::Path(None, p) if ident_of(p).is_some_and(|xn| xn == n))
    }

    fn bk_copies_items(&self, e: &Expr) -> bool {
        let mut e = e;
        for _ in 0..16 {
            while let Expr::Paren(x) = e {
                e = x;
            }
            let Expr::MethodCall(r, name, ..) = e else { return false };
            let mut rt = self.peek(r);
            while let Some(Ty::Ref(_, i)) = rt {
                rt = Some(*i);
            }
            if !self.peek(e).zip(rt).is_some_and(|(t, r)| self.ty_holds(t, r, 0)) {
                return false;
            }
            if matches!(name.as_str(), "copied" | "cloned") {
                return true;
            }
            // (an adapter whose closure takes the items' referents by value: `.map(|&e| e)`)
            if let Expr::MethodCall(_, _, _, args, _) = e {
                if matches!(name.as_str(), "map" | "filter_map" | "map_while") && args.first().is_some_and(Self::clo_copies_out) {
                    return true;
                }
            }
            e = r;
        }
        false
    }

    /// In offsets.iter().map(|&i| &text[i..]).collect(), the collected
    /// slices borrow the captured text. Keep its loans apart from the
    /// iterator's loans before the collect call consumes the adapter.
    pub(crate) fn bk_slice_capture(&self, adapter: &Expr) -> Option<Vec<Src>> {
        let Expr::MethodCall(_, method, _, args, _) = strip_paren(adapter) else { return None };
        let [callback] = args.as_slice() else { return None };
        if method != "map" { return None; }
        let callback = strip_paren(callback);
        let Expr::Closure(_, params, _, body, _) = callback else { return None };
        let [(pat, _)] = params.as_slice() else { return None };
        let Expr::Ref(false, place) = strip_paren(body) else { return None };
        let Expr::Index(base, range, _) = strip_paren(place) else { return None };
        let Expr::Path(None, path) = strip_paren(base) else { return None };
        let name = ident_of(path)?;
        let mut bindings = vec![];
        crate::ast_closure::pat_idents(pat, &mut bindings);
        if bindings.iter().any(|n| n == name) || !matches!(strip_paren(range), Expr::Range(..))
            || may_exit(range, 0, true) || has_macro(range)
        {
            return None;
        }
        let Ty::Struct(map) = self.peek(adapter)? else { return None };
        if self.std_struct_name(map) != "Map" { return None; }
        let (loc, owner) = self.lookup(name)?;
        match self.strip_refs(owner) {
            Ty::Str | Ty::Array(..) | Ty::Slice(_) => {}
            Ty::Struct(sid) if matches!(self.std_struct_name(sid), "String" | "Vec") => {}
            _ => return None,
        }
        let local = *self.bk.by_loc.get(&loc)?;
        let mut sources = vec![];
        if self.bk.locals[local as usize].refs { sources.push(Src::Local(local)); }
        let key = callback as *const Expr as usize;
        if let Some(loans) = self.bk.cap_loans.get(&key) {
            sources.extend(loans.iter().copied().filter(|&ln| self.bk.loans[ln as usize].place.local == local).map(Src::Loan));
        }
        (!sources.is_empty()).then_some(sources)
    }

    /// A standard Map can replace the iterator's item entirely or copy its referent into its output.
    /// Some(true) keeps the referent's sources. Some(false) needs no sources from the input items.
    pub(crate) fn bk_mapped_items(&self, adapter: &Expr) -> Option<bool> {
        let Expr::MethodCall(_, method, _, args, _) = strip_paren(adapter) else { return None };
        let [callback] = args.as_slice() else { return None };
        if method != "map" {
            return None;
        }
        let Ty::Struct(map) = self.peek(adapter)? else { return None };
        if self.std_struct_name(map) != "Map" {
            return None;
        }
        let [_, callback_ty, output] = self.prog.structs[map as usize].args.as_slice() else { return None };
        let Expr::Closure(_, params, _, body, _) = strip_paren(callback) else { return None };
        if may_exit(body, 0, true) {
            return None;
        }
        // A map returning a literal need not retain the input's loans.
        // Check the entire body above for other exits before using its tail.
        if matches!(strip_paren(value_tail(body)), Expr::Lit(..)) {
            return Some(false);
        }
        // A stateless conversion of an owned copy of a str cannot
        // carry the iterator's loan, even if the output type can borrow.
        if let [(Pat::Ident(false, false, param, None), _)] = params.as_slice()
            && let Expr::Call(callee, args) = strip_paren(body)
            && matches!(strip_paren(callee), Expr::Path(None, path) if path.segs.len() >= 2)
            && let [arg] = args.as_slice()
            && let Expr::MethodCall(receiver, method, generics, args, _) = strip_paren(arg)
            && matches!(method.as_str(), "to_owned" | "to_string") && generics.is_empty() && args.is_empty()
            && matches!(strip_paren(receiver), Expr::Path(None, p) if ident_of(p) == Some(param.as_str()))
            && self.closure_sig(*callback_ty).is_some_and(|(inputs, _)| matches!(inputs.as_slice(), [Ty::Ref(false, Ty::Str)]))
        {
            return Some(false);
        }
        let copied = match params.as_slice() {
            [(Pat::Ident(false, false, param, None), _)] if !crate::ast_closure::binds_name(body, param, 0) => {
                self.closure_sig(*callback_ty).and_then(|(params, _)| match params.as_slice() {
                    [Ty::Ref(_, inner @ Ty::Ref(false, _))] => Some((param.as_str(), **inner)),
                    _ => None,
                })
            }
            _ => None,
        };
        self.bk_map_output(value_tail(body), *output, copied, 0)
    }

    /// In result.and_then(|x| convert(x).map_err(|e| ...)), the error
    /// type is unchanged. Captures used only to build an owned error
    /// therefore contribute no loans to the success value.
    pub(crate) fn bk_owned_error_map(&mut self, receiver: Ty, callback: &Expr) {
        let Ty::Struct(id) = self.strip_refs(receiver) else { return };
        if self.std_struct_name(id) != "Result" { return; }
        let [_, err] = self.prog.structs[id as usize].args.as_slice() else { return };
        if has_refs(self.prog, *err, 0) { return; }
        let callback = strip_paren(callback);
        let Expr::Closure(_, _, _, body, _) = callback else { return };
        let value = match strip_paren(body) {
            Expr::Block(None, false, block) => {
                let [crate::parse::Stmt::Expr(value, false)] = block.stmts.as_slice() else { return };
                strip_paren(value)
            }
            value => value,
        };
        let Expr::MethodCall(base, method, _, args, _) = value else { return };
        if method != "map_err" || !matches!(args.as_slice(), [Expr::Closure(..)]) { return; }
        if let Some(ty) = self.peek(base)
            && !matches!(self.strip_refs(ty), Ty::Struct(id) if self.std_struct_name(id) == "Result")
        {
            return;
        }
        let captures = crate::ast_closure::free_vars(callback);
        let key = callback as *const Expr as usize;
        if !closure_value_uses(base, &captures, 0) {
            self.bk.referent_copies.insert(key, vec![]);
            return;
        }

        // A shared reference field passed by value carries the loans of
        // the field's owner, not the callback's borrow of the binding.
        let Expr::Call(f, inputs) = strip_paren(base) else { return };
        let [input] = inputs.as_slice() else { return };
        if !matches!(strip_paren(f), Expr::Path(None, _)) || closure_value_uses(f, &captures, 0) {
            return;
        }
        let Expr::Field(owner, ..) = strip_paren(input) else { return };
        let Expr::Path(None, path) = strip_paren(owner) else { return };
        if !ident_of(path).is_some_and(|name| captures.iter().any(|n| n == name)) { return; }
        let Some((place, Some(Ty::Ref(false, _)))) = self.bk_place(input) else { return };
        let local = match self.bk.locals[place.local as usize].ty {
            Ty::Ref(_, inner) => self.bk_copy_out_of(place.local, *inner),
            _ => place.local,
        };
        self.bk.referent_copies.insert(key, vec![local]);
    }

    /// A callback of `map` / `and_then` of an `Option<T>` (or a `Result<T, E>` whose E holds no reference) that takes
    /// its T apart into bindings and uses none that holds a reference (`|(name, _)| config.find_kx_group(name, ..)` of an
    /// `Option<(NamedGroup, &[u8])>`): its result is made of none of the receiver's references, as rustc's. Not where
    /// the body has a macro, whose arguments mentions does not read
    pub(crate) fn bk_clo_skips_borrowed_input(&self, receiver: Ty, c: &Expr) -> bool {
        let Ty::Struct(id) = receiver else { return false };
        if self.prog.has_param(receiver) {
            return false;
        }
        let input = match (self.std_struct_name(id), self.prog.structs[id as usize].args.as_slice()) {
            ("Option", [input]) => *input,
            ("Result", [input, error]) if !has_refs(self.prog, *error, 0) => *input,
            _ => return false,
        };
        let Expr::Closure(_, params, _, body, _) = strip_paren(c) else { return false };
        let [(pat, _)] = params.as_slice() else { return false };
        let mut held = vec![];
        if !self.bk_ref_bindings(pat, input, &mut held, 0) {
            return false;
        }
        fn has_macro(e: &Expr) -> bool {
            let mut found = matches!(e, Expr::Macro(..));
            crate::ast_closure::each_child_pub(e, &mut |x| found = found || has_macro(x));
            found
        }
        !has_macro(body) && held.iter().all(|n| !mentions(body, n))
    }

    /// The bindings of pattern p, matched against a value of type t, whose values hold references (each `ref` binding
    /// too). false where the pattern's shape is not followed (a struct's, a slice's, an alternative)
    fn bk_ref_bindings<'p>(&self, p: &'p Pat, t: Ty, out: &mut Vec<&'p str>, depth: u8) -> bool {
        if depth >= 8 {
            return false;
        }
        match p {
            Pat::Wild => true,
            Pat::Ident(by_ref, _, name, sub) => {
                if *by_ref || has_refs(self.prog, t, 0) {
                    out.push(name);
                }
                sub.as_deref().is_none_or(|sub| self.bk_ref_bindings(sub, t, out, depth + 1))
            }
            Pat::Tuple(ps) => {
                let Ty::Struct(sid) = t else { return false };
                let args = &self.prog.structs[sid as usize].args;
                self.prog.is_tuple(sid) && args.len() == ps.len()
                    && ps.iter().zip(args.iter()).all(|(p, &a)| self.bk_ref_bindings(p, a, out, depth + 1))
            }
            Pat::Ref(_, inner) => {
                let Ty::Ref(_, &u) = t else { return false };
                self.bk_ref_bindings(inner, u, out, depth + 1)
            }
            _ => false,
        }
    }

    /// A direct slice selection in Option::and_then returns a borrow of
    /// the captured collection. The option's payload may still be used
    /// by a find predicate, which does not supply the returned element.
    pub(crate) fn bk_selects_capture(&self, receiver: Ty, callback: &Expr) -> bool {
        let Ty::Struct(id) = receiver else { return false };
        if self.std_struct_name(id) != "Option" { return false; }
        if self.bk_enum_map_detached(receiver, callback) || self.bk_static_option(callback) {
            return true;
        }
        let Expr::Closure(_, params, _, body, _) = strip_paren(callback) else { return false };
        let [(pat, _)] = params.as_slice() else { return false };
        let Expr::MethodCall(object, name, _, args, _) = strip_paren(body) else { return false };
        let owner = match (name.as_str(), args.as_slice()) {
            ("first" | "last", []) => object,
            ("find", [predicate]) if matches!(strip_paren(predicate), Expr::Closure(..)) => {
                let Expr::MethodCall(xs, iter, _, no_args, _) = strip_paren(object) else { return false };
                if iter != "iter" || !no_args.is_empty() || !self.prog.user_trait_methods(iter).is_empty() { return false; }
                xs
            }
            _ => return false,
        };
        let Expr::Path(None, path) = strip_paren(owner) else { return false };
        let Some(local) = ident_of(path) else { return false };
        let mut inputs = vec![];
        crate::ast_closure::pat_idents(pat, &mut inputs);
        if inputs.iter().any(|n| n == local) || !self.prog.user_trait_methods(name).is_empty() { return false; }
        match self.peek(owner).map(|ty| self.strip_refs(ty)) {
            Some(Ty::Slice(_) | Ty::Array(..)) => true,
            Some(Ty::Struct(sid)) => self.std_struct_name(sid) == "Vec",
            _ => false,
        }
    }

    /// In an Option::and_then callback, a failed `?` can only produce
    /// None. On success a static conversion may have discarded every
    /// input loan, including when it is mapped over an iterator.
    fn bk_static_option(&self, callback: &Expr) -> bool {
        use crate::parse::Stmt;
        let callback = strip_paren(callback);
        let Expr::Closure(_, _, _, body, _) = callback else { return false };
        if may_exit_with(body, 0, true, false)
            || crate::ast_closure::free_vars(callback).iter().any(|free| self.lookup(free).is_some())
        {
            return false;
        }
        let mut readers = vec![];
        let mut tail = strip_paren(body);
        if let Expr::Block(None, false, block) = tail {
            let Some((Stmt::Expr(value, false), prefix)) = block.stmts.split_last() else { return false };
            for stmt in prefix {
                let Stmt::Let(pat, _, Some(init), None, _) = stmt else { return false };
                readers.retain(|&name| !crate::ast_closure::pat_binds_name_pub(pat, name));
                if let Pat::Ident(false, false, name, None) = pat
                    && let Expr::Closure(_, _, _, body, _) = strip_paren(init)
                    && !may_exit(body, 0, true)
                    && self.bk_static_option_value(body, callback, &[], 0)
                {
                    readers.push(name.as_str());
                }
            }
            tail = value;
        }
        self.bk_static_option_value(tail, callback, &readers, 0)
    }

    fn bk_static_option_value(&self, value: &Expr, outer: &Expr, readers: &[&str], depth: u8) -> bool {
        if depth >= 8 { return false; }
        let independent = |arg| self.bk_static_option_value(arg, outer, readers, depth + 1);
        let unbound = |name: &str| self.lookup(name).is_none() && !crate::ast_closure::binds_name(outer, name, 0);
        let conversion = |callee: &Expr| {
            let Expr::Path(None, path) = strip_paren(callee) else { return None };
            if !ident_of(path).is_none_or(unbound) { return None; }
            self.fn_item(callee).filter(|&id| self.bk_static_call_result(id))
        };
        match strip_paren(value) {
            Expr::Lit(..) => true,
            Expr::Try(x) => independent(x),
            Expr::Tuple(parts) => parts.iter().all(independent),
            Expr::Call(f, args) => {
                let Expr::Path(None, path) = strip_paren(f) else { return false };
                let local = ident_of(path);
                local.is_some_and(|name| readers.contains(&name)) || conversion(f).is_some()
                    || local.is_none_or(unbound)
                    && self.fn_item(f).is_none()
                    && self.prog.variant_by_p(&crate::program::PPath::of(path), self.self_sid)
                        .is_some_and(|(owner, _)| self.std_struct_name(owner) == "Option")
                    && args.iter().all(independent)
            }
            Expr::MethodCall(adapter, method, _, args, _) if method == "collect" && args.is_empty() => {
                let Expr::MethodCall(_, map, _, functions, _) = strip_paren(adapter) else { return false };
                let [f] = functions.as_slice() else { return false };
                let Some(id) = conversion(f) else { return false };
                let Some(Ty::Struct(sid)) = self.peek(adapter) else { return false };
                map == "map" && self.std_struct_name(sid) == "Map"
                    && matches!(self.prog.structs[sid as usize].args.as_slice(),
                        [_, _, output] if *output == self.prog.sigs[id as usize].ret)
                    && !self.own_collect(adapter, method)
            }
            _ => false,
        }
    }

    /// A by-value enum map can end the receiver's loans at the call if
    /// neither its unchanged variant nor its callback can return them.
    pub(crate) fn bk_enum_map_detached(&self, receiver: Ty, callback: &Expr) -> bool {
        self.bk_enum_map_callback(receiver, callback, &mut Vec::new(), 0)
    }

    fn bk_enum_map_callback<'e>(&self, receiver: Ty, callback: &'e Expr, bindings: &mut Vec<(&'e str, Ty)>, depth: u8) -> bool {
        let Ty::Struct(id) = receiver else { return false };
        if depth >= 8 || self.prog.has_param(receiver) {
            return false;
        }
        let args = self.prog.structs[id as usize].args.as_slice();
        let input = match (self.std_struct_name(id), args) {
            ("Option", [input]) => *input,
            ("Result", [input, error]) if super::regionck::count(self.prog, *error, 0) == Some(0) => *input,
            _ => return false,
        };
        let callback = strip_paren(callback);
        let Expr::Closure(_, params, _, body, _) = callback else {
            return Self::bk_map_local(callback, bindings).is_none()
                && self.fn_item(callback).is_some_and(|id| self.bk_static_call_result(id));
        };
        let [(Pat::Ident(false, false, name, None), _)] = params.as_slice() else { return false };
        if may_exit(body, 0, true) {
            return false;
        }
        bindings.push((name, input));
        let detached = self.bk_enum_map_value(body, bindings, depth + 1);
        bindings.pop();
        // A capture can keep the input even when the callback returns an
        // independent value (`map(|item| store(item, &mut captured))`).
        detached && !crate::ast_closure::free_vars(callback).iter().any(|free| {
            self.lookup(free).is_some() || bindings.iter().any(|(bound, _)| *bound == free)
        })
    }

    fn bk_map_local(e: &Expr, bindings: &[(&str, Ty)]) -> Option<Ty> {
        let Expr::Path(None, path) = strip_paren(e) else { return None };
        let name = ident_of(path)?;
        bindings.iter().rev().find(|&&(bound, _)| bound == name).map(|&(_, ty)| ty)
    }

    fn bk_static_call_result(&self, id: u32) -> bool {
        let sig = &self.prog.sigs[id as usize];
        let name = &self.prog.names[id as usize];
        !sig.is_generic() && !sig.is_unsafe && !sig.is_extern
            && !self.prog.overloads.contains_key(crate::program::overload_key(name))
            && (!has_refs(self.prog, sig.ret, 0) || self.static_result(sig))
    }

    fn bk_enum_map_value<'e>(&self, value: &'e Expr, bindings: &mut Vec<(&'e str, Ty)>, depth: u8) -> bool {
        use crate::program::PPath;

        if depth >= 8 {
            return false;
        }
        match strip_paren(value) {
            Expr::Block(None, false, block) if block.stmts.len() == 1 => block_tail(block)
                .is_some_and(|tail| self.bk_enum_map_value(tail, bindings, depth + 1)),
            Expr::Call(callee, args) => {
                let callee = strip_paren(callee);
                if Self::bk_map_local(callee, bindings).is_some() {
                    return false;
                }
                if let Some(id) = self.fn_item(callee) {
                    return self.bk_static_call_result(id);
                }
                let Expr::Path(None, path) = callee else { return false };
                ident_of(path).is_none_or(|name| self.lookup(name).is_none())
                    && self.prog.variant_by_p(&PPath::of(path), self.self_sid)
                        .is_some_and(|(owner, _)| matches!(self.std_struct_name(owner), "Option" | "Result"))
                    && args.iter().all(|arg| self.bk_enum_map_value(arg, bindings, depth + 1))
            }
            Expr::MethodCall(receiver, method, generic, args, _) if generic.is_empty() => {
                let receiver = strip_paren(receiver);
                let ty = Self::bk_map_local(receiver, bindings).or_else(|| self.peek(receiver));
                let Some(Ty::Struct(id)) = ty else { return false };
                let Some(method_id) = self.prog.self_method(id, method) else { return false };
                let sig = &self.prog.sigs[method_id as usize];
                if !sig.has_self || sig.impl_trait.is_some() {
                    return false;
                }
                if method == "map" && let [callback] = args.as_slice()
                    && self.prog.item_of[method_id as usize].is_some_and(|item| item >= self.prog.std_items_from)
                {
                    return self.bk_enum_map_callback(Ty::Struct(id), callback, bindings, depth + 1);
                }
                args.is_empty() && sig.self_ty == ty && sig.params.as_slice() == [Ty::Struct(id)]
                    && self.bk_static_call_result(method_id)
            }
            _ => false,
        }
    }

    fn bk_map_output(&self, value: &Expr, output: Ty, copied: Option<(&str, Ty)>, depth: u8) -> Option<bool> {
        use crate::program::PPath;

        if depth >= 8 || self.prog.has_param(output) {
            return None;
        }
        if !has_refs(self.prog, output, 0) {
            return Some(false);
        }
        let tail = strip_paren(value);
        if let Some((param, referent)) = copied && output == referent
            && matches!(tail, Expr::Path(None, p) if ident_of(p) == Some(param))
        {
            return Some(true);
        }

        if let Expr::Call(callee, args) = tail
            && let Expr::Path(None, path) = strip_paren(callee)
            && let Ty::Struct(output) = output
            && let Some((owner, variant)) = self.prog.variant_by_p(&PPath::of(path), self.self_sid)
            && self.prog.base_of(owner) == self.prog.base_of(output)
            && self.fn_item(callee).is_none()
            && ident_of(path).is_none_or(|name| self.lookup(name).is_none())
            && let Some(fields) = self.prog.structs[output as usize].variants.get(variant).map(|v| &v.fields)
            && args.len() == fields.len()
        {
            let mut holds_referent = false;
            for ((_, ty, _), arg) in fields.iter().zip(args) {
                holds_referent |= self.bk_map_output(arg, *ty, copied, depth + 1)?;
            }
            return Some(holds_referent);
        }

        // A Result::map on a fresh returned value runs a stateless conversion on that value.
        if let Expr::MethodCall(receiver, method, _, args, _) = tail
            && method == "map"
            && let [conversion] = args.as_slice()
            && let Expr::Call(callee, _) = strip_paren(receiver)
            && let Some(function) = self.fn_item(callee)
            && let sig = &self.prog.sigs[function as usize]
            && !sig.is_generic() && !sig.is_unsafe && !sig.is_extern && sig.ret_from & crate::types::OPAQUE_FROM == 0
            && matches!(sig.ret, Ty::Struct(result) if self.std_struct_name(result) == "Result")
            && !self.prog.overloads.contains_key(crate::program::overload_key(&self.prog.names[function as usize]))
            && (self.fn_item(strip_paren(conversion)).is_some()
                || matches!(strip_paren(conversion), c @ Expr::Closure(_, _, _, body, _)
                    if crate::ast_closure::free_vars(c).is_empty() && !has_macro(body)))
        {
            if !has_refs(self.prog, sig.ret, 0) {
                return Some(false);
            }
            let mut regions = super::regionck::RgSt::default();
            let written = sig.regions.as_deref();
            let named: Vec<_> = written.into_iter().flat_map(|r| r.lts.iter()).map(|_| regions.var()).collect();
            let slots = written.and_then(|r| r.slots.get(sig.params.len())).map(Vec::as_slice);
            if regions.instantiate(self.prog, sig.ret, slots, &named, &[], &mut super::regionck::RgSt::var)
                .is_some_and(|result| result.iter().all(|&region| region == super::regionck::STATIC))
            {
                return Some(false);
            }
        }
        None
    }

    /// What the closures of an iterator chain whose results its items are capture by reference (bk_direct's `holds`)
    fn bk_chain_caps(&self, e: &Expr, out: &mut Vec<Src>) {
        let mut e = e;
        for _ in 0..16 {
            while let Expr::Paren(x) = e {
                e = x;
            }
            let Expr::MethodCall(r, name, _, args, _) = e else { return };
            if matches!(name.as_str(), "map" | "filter" | "filter_map" | "flat_map" | "take_while" | "skip_while" | "map_while" | "inspect" | "scan") {
                for a in args {
                    if let Some(ls) = self.bk.cap_loans.get(&(super::strip_paren(a) as *const Expr as usize)) {
                        out.extend(ls.iter().map(|&l| Src::Loan(l)));
                    }
                }
            }
            e = r;
        }
    }

    fn bk_held(&self, e: &Expr, out: &mut Vec<Src>) {
        match e {
            Expr::Paren(x) | Expr::MethodCall(x, ..) => self.bk_held(x, out),
            Expr::Array(_) | Expr::Repeat(..) => self.bk_direct(e, out),
            Expr::Macro(..) => {
                if let Some(srcs) = self.bk.returned_calls.get(&(e as *const Expr as usize)) {
                    out.extend_from_slice(srcs);
                }
            }
            // Explicitly borrowing the array before iterating it does
            // not erase the loans held in the copied elements.
            Expr::Ref(_, x) if matches!(self.peek(x), Some(Ty::Array(..))) => self.bk_direct(x, out),
            // (a reference in a parameter's field (`s.0.iter().copied()` with `s: &Foo<'a>`) holds a region of the
            // parameter's type: for an `impl Trait` that captures none (E0700), the only check that reads it)
            // (not through a `&'static` field of what it points to (`let a = m.a;`), which holds 'static only:
            // Bk::static_field_place)
            Expr::Field(..) if self.bk.ret_no_capture => {
                if let Some((p, _)) = self.bk_place(e) {
                    if self.bk.inner_params.contains(&p.local) && !self.bk.static_field_place(&p) && self.peek(e).is_some_and(|t| has_refs(self.prog, t, 0)) {
                        out.push(Src::Local(p.local));
                    }
                }
            }
            Expr::Path(..) => {
                if let Some((p, _)) = self.bk_place(e) {
                    if p.proj.is_empty() && self.bk.locals[p.local as usize].refs {
                        out.push(Src::Local(p.local));
                    }
                }
            }
            _ => {}
        }
    }

    /// What the value of the method call e holds of the call's arguments, by the method's signature: `s` of
    /// `Builder::new().val(&s)` and of `None.or(Some(&s))`; and of a receiver of the program's given by value,
    /// `wrap(&s).get()`
    fn bk_direct_method(&self, e: &Expr, recv: &Expr, name: &str, args: &[Expr], out: &mut Vec<Src>) {
        let Some(result) = self.peek(e).filter(|&t| has_refs(self.prog, t, 0)) else { return };
        let Some(Ty::Struct(sid)) = self.peek(recv).map(|t| self.strip_refs(t)) else { return };
        let Some(id) = self.prog.method(sid, name) else { return };
        let owner = crate::program::overload_key(&self.prog.names[id as usize]);
        if self.prog.overloads.get(owner).is_some_and(|all| all.len() > 1) {
            return;
        }
        let sig = &self.prog.sigs[id as usize];
        if !sig.has_self || sig.params.len() != args.len() + 1 {
            return;
        }
        let user = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from);
        if user && !matches!(sig.params[0], Ty::Ref(..)) && self.bk_param_flows(id, 0) {
            self.bk_direct(recv, out);
        }
        for (i, a) in args.iter().enumerate() {
            if !matches!(strip_paren(a), Expr::Closure(..)) && (user && self.bk_ret_from(id, i + 1) || self.bk_param_flows(id, i + 1)) {
                let mut sol = vec![None; sig.generics.len()];
                let formal = sig.params[i + 1];
                if self.prog.match_ty(sig.ret, result, &mut sol)
                    && let formal = self.prog.partial_subst(formal, &sol)
                    && !self.prog.has_param(formal)
                {
                    self.bk_direct_part(a, Some(formal), out);
                }
            }
        }
    }

    pub(crate) fn bk_direct(&self, e: &Expr, out: &mut Vec<Src>) {
        if let Some(&c) = self.bk.autoderef.get(&(e as *const Expr as usize)) {
            out.push(Src::Local(c));
            return;
        }
        if let Some(source) = self.bk_project_call_field(e) {
            out.push(source);
            return;
        }
        // (a derived `Clone`'s `clone()` of a place (`h.clone()`, `H::clone(&h)`): what the place's local holds, the
        // copy's (as Cx::expr's frames have it); not through a reference local, whose loan the copy does not hold)
        let clone_call = match e {
            Expr::MethodCall(_, m, _, args, _) => m == "clone" && args.is_empty(),
            Expr::Call(f, args) => args.len() == 1 && matches!(&**f, Expr::Path(None, p) if p.segs.len() == 2 && p.segs[1].name == "clone"),
            _ => false,
        };
        if let Some(l) = self.peek(e).filter(|_| clone_call).and_then(|t| self.derived_clone_of_place(e, t)) {
            if !matches!(self.bk.locals[l as usize].ty, Ty::Ref(..)) && self.bk.locals[l as usize].refs {
                out.push(Src::Local(l));
            }
            return;
        }
        match e {
            // (a cast keeps what the value borrows: `Box::new(B(&*v)) as Box<dyn X>`)
            Expr::Paren(x) | Expr::Cast(x, _) => self.bk_direct(x, out),
            // (`Box::new(x)`: the box holds what x does (the prelude writes no lifetimes, so its fns are not
            // followed otherwise))
            Expr::Call(f, args) if args.len() == 1 && matches!(&**f, Expr::Path(None, p) if p.segs.len() == 2 && p.segs[0].name == "Box" && p.segs[1].name == "new") => {
                self.bk_direct(&args[0], out)
            }
            Expr::Try(x) if matches!(strip_paren(x), Expr::MethodCall(_, m, ..)
                if matches!(m.as_str(), "strip_prefix" | "strip_suffix" | "get" | "get_mut")) =>
            {
                self.bk_direct(strip_paren(x), out);
            }
            Expr::Macro(..) => {
                if let Some(srcs) = self.bk.returned_calls.get(&(e as *const Expr as usize)) {
                    out.extend_from_slice(srcs);
                }
                if let Some(&loan) = self.bk.loan_of.get(&(e as *const Expr as usize)) {
                    out.push(Src::Loan(loan));
                }
            }
            // (a call of the program's fn: what its result borrows from, by its signature (`fn gimme(x: &T) -> &U`);
            // the prelude writes no lifetimes, so its fns are not followed)
            // (a call's value made a temporary a method borrows (`String::new().as_str()`): that temporary's loan)
            Expr::Call(f, args) => {
                if let Some(&ln) = self.bk.loan_of.get(&(e as *const Expr as usize)) {
                    out.push(Src::Loan(ln));
                }
                if let Some(id) = self.fn_item(f) {
                    let user = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from);
                    for (i, a) in args.iter().enumerate() {
                        if matches!(strip_paren(a), Expr::Closure(..) | Expr::Path(None, _))
                            && let Some(sources) = self.bk.returned_calls.get(&(a as *const Expr as usize))
                        {
                            out.extend_from_slice(sources);
                        } else if user && !self.prog.sigs[id as usize].has_self
                            && self.prog.sigs[id as usize].regions.is_none()
                            && let Expr::Ref(false, place) = value_tail(a)
                            && self.bk_ret_skips_argument_region(id, i)
                        {
                            // A direct return from parse(&x) keeps x's
                            // references just as a let-bound result does.
                            self.bk_direct(place, out);
                        } else if (user && self.bk_ret_from(id, i)) || (i == 0 && self.bk_cow_borrows_input(id)) || self.bk_param_flows(id, i) {
                            self.bk_direct(a, out);
                        } else if user && self.bk_ret_skips_reference_region(id, i)
                            && matches!(self.prog.sigs[id as usize].params.get(i), Some(Ty::Ref(false, Ty::Ref(..))))
                            && let Some(rs) = self.prog.sigs[id as usize].regions.as_deref()
                            && let Some(&inner) = rs.slots.get(i).and_then(|s| s.get(1))
                            && inner < crate::types::R_STATIC
                            && rs.slots.last().is_some_and(|ret| ret.contains(&inner))
                            && let Expr::Ref(false, place) = value_tail(a)
                        {
                            // The outer loan in &&'a T ends at the call,
                            // but a returned &'a T keeps the referent.
                            self.bk_direct(place, out);
                        }
                    }
                } else if matches!(&**f, Expr::Path(_, p) if p.segs.last().is_some_and(|s| s.name.starts_with(|c: char| c.is_ascii_uppercase()))) {
                    // (a tuple struct's or a variant's constructor (`Some(r)`): it holds what its arguments do)
                    for a in args {
                        self.bk_direct(a, out);
                    }
                } else if let Expr::Path(None, p) = strip_paren(f)
                    && let Some(local) = super::ident_of(p).and_then(|n| self.bk_local_of(n))
                    && let Ty::Struct(sid) = self.bk.locals[local as usize].ty
                    && let base = self.prog.base_of(sid)
                    && self.prog.closure_of_struct.contains_key(&base)
                {
                    // (a local closure called by its name (`let f = || &s; f()`): its result holds what the closure
                    // holds, as the call's frame has it (call_value_inner): not when its body's value is made of none of
                    // its captures (Cx::clo_ret_no_caps), what its result holds of a capture it confines (the output
                    // local made at the call), and what the arguments its body makes the result of borrow)
                    if !self.clo_ret_no_caps.contains(&base) {
                        let output = self.bk.closure_call_outputs.get(&(e as *const Expr as usize))
                            .or_else(|| self.bk.closure_results.get(&local));
                        out.push(Src::Local(output.copied().unwrap_or(local)));
                    }
                    if let Some((_, from)) = self.clo_ret_from.iter().find(|x| x.0 == base) {
                        for &i in from {
                            if let Some(a) = args.get(i) {
                                self.bk_direct(a, out);
                            }
                        }
                    }
                }
            }
            Expr::Ref(_, x) => {
                if let Some(&ln) = self.bk.loan_of.get(&(&**x as *const Expr as usize)) {
                    out.push(Src::Loan(ln));
                }
                if let Some(&ln) = self.bk.deref_loan.get(&(&**x as *const Expr as usize)) {
                    out.push(Src::Loan(ln));
                }
                // (a reborrow through a shared reference y, `&*y` or `&y` deref-coerced (Bk::coerced_refs): what y holds,
                // which its loan of `*y` does not stand for where it is returned (`let w = &v[..]; &*w` of a local
                // String v: E0515))
                if let Expr::Unary(op, y, _) = strip_paren(x) && op == "*" && matches!(self.peek(y), Some(Ty::Ref(false, _)))
                    && matches!(strip_paren(y), Expr::Path(None, _))
                {
                    self.bk_direct(y, out);
                } else if self.bk.coerced_refs.contains_key(&(&**x as *const Expr as usize)) {
                    self.bk_direct(x, out);
                }
            }
            // (`f(..).await` of the program's `async fn`: what its output borrows, by the signature (bk_await_from); the
            // future borrows every argument, its output only what the result type names)
            Expr::Unary(op, x, _) if op == "await" => {
                let kept = self.bk.awaited.get(&(e as *const Expr as usize)).copied();
                let x = match kept {
                    Some(Expr::Call(_, a)) if a.len() == 1 => &a[0],
                    _ => &**x,
                };
                let out_ty = self.peek(e).or_else(|| kept.and_then(|c| self.peek(c)));
                if let (Expr::Call(f, args), Some(out_ty)) = (strip_paren(x), out_ty) {
                    if let Some(id) = self.fn_item(f) {
                        for (i, a) in args.iter().enumerate() {
                            if self.bk_await_from(id, i, out_ty) {
                                self.bk_direct(a, out);
                            }
                        }
                    }
                }
            }
            // (a copy out of an overloaded deref of a local (`*sc` with `Target = Cursor<'c>`): what the local holds, as
            // Cx::expr's frames have it)
            Expr::Unary(op, x, _) if op == "*" && matches!(self.peek(x), Some(Ty::Struct(_))) && self.peek(e).is_some_and(|t| has_refs(self.prog, t, 0)) => {
                if let Some((bp, _)) = self.bk_place(x).filter(|(bp, _)| bp.proj.iter().all(|p| matches!(p, Proj::Field(_)))) {
                    if self.bk.locals[bp.local as usize].refs {
                        out.push(Src::Local(bp.local));
                    }
                }
            }
            Expr::MethodCall(recv, name, _, args, _) => {
                if let Some(sources) = self.bk.returned_calls.get(&(e as *const Expr as usize))
                    .or_else(|| self.bk.ref_impl_calls.get(&(&**recv as *const Expr as usize)))
                {
                    out.extend_from_slice(sources);
                    return;
                }
                let n0 = out.len();
                if let Some(&ln) = self.bk.loan_of.get(&(e as *const Expr as usize)) {
                    out.push(Src::Loan(ln));
                }
                // (`r.clone()` of a reference whose referent is not `Clone` (`(&x).clone()` with x: T): the reference's
                // copy, which holds what r holds (E0515 when it is returned))
                // (not a `clone` of the referent's own: `fn clone(&self) -> &'static S` is what it says)
                let own_clone = matches!(self.peek(recv), Some(Ty::Ref(_, Ty::Struct(sid))) if self.prog.method(*sid, "clone").is_some());
                if out.len() == n0 && name == "clone" && args.is_empty() && !own_clone && matches!(self.peek(e), Some(Ty::Ref(..))) && self.peek(recv) == self.peek(e) {
                    self.bk_direct(recv, out);
                }
                // (a method of the prelude's types whose result holds references: what its receiver holds (`it.next()`,
                // `raw.iter().map(..).collect()`). The prelude writes no lifetimes)
                if out.len() == n0 && self.peek(e).is_some_and(|t| has_refs(self.prog, t, 0)) {
                    let prelude = |t: Ty| match t {
                        Ty::Struct(sid) => self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from),
                        _ => false,
                    };
                    let mut rt = self.peek(recv);
                    while let Some(Ty::Ref(_, i)) = rt {
                        rt = Some(*i);
                    }
                    // (an adapter whose closure makes the items (`map`, `filter_map` ..): they hold what the closure's
                    // result does, not the receiver's items, when the closure does not use its parameter
                    // (`raw.iter().map(|_| "ok")`))
                    let made = matches!(name.as_str(), "map" | "filter_map" | "flat_map" | "map_while")
                        && matches!(args.first().map(|a| super::strip_paren(a)), Some(Expr::Closure(_, ps, _, body, _)) if ps.iter().all(|(p, _)| {
                            let mut v = vec![];
                            crate::ast_closure::pat_idents(p, &mut v);
                            v.iter().all(|n| !mentions(body, n))
                        }));
                    let made = made || name == "and_then" && args.len() == 1
                        && rt.is_some_and(|ty| self.bk_selects_capture(ty, &args[0]));
                    // (and an Option's or a Result's `map` / `and_then` whose callback uses none of the bindings that
                    // hold the receiver's references: `kx.hybrid_component().and_then(|(name, _)| config.find_kx_group(
                    // name, ..))` of rustls' client/tls13.rs, whose result holds no loan of kx)
                    let made = made || matches!(name.as_str(), "map" | "and_then") && args.len() == 1
                        && rt.is_some_and(|ty| self.bk_clo_skips_borrowed_input(ty, &args[0]));
                    if let Some(cs) = self.bk.referent_copies.get(&(e as *const Expr as usize)) {
                        // (a callback copying out of what a place receiver's references point to: those copies)
                        out.extend(cs.iter().map(|&c| Src::Local(c)));
                    } else if name == "into_iter" && args.is_empty() && self.edition() >= 2021
                        && matches!(self.peek(recv), Some(Ty::Array(..)))
                    {
                        self.bk_direct(recv, out);
                    } else if rt.is_some_and(prelude) && !made {
                        // (`copied` / `cloned` of an `Option<&T>` take a reference off: what is under it, not the
                        // borrow itself (`parts.first().copied()` holds what parts holds, not a loan of parts). Of an
                        // iterator, the adapter holds the iterator, and so its borrow (`s.0.iter().copied()`); what
                        // is taken out of it (`.next()`, `.collect()`, through other adapters) is the copies)
                        let adapter = self.peek(e).zip(rt).is_some_and(|(t, r)| self.ty_holds(t, r, 0));
                        let mapped = self.bk.mapped_collections.get(&(e as *const Expr as usize)).copied();
                        // (or a closure taking the items' referents by value makes the result: `.find_map(|&e| Some(e))`,
                        // `.map(|&e| (e, 1))`)
                        let copies = matches!(name.as_str(), "copied" | "cloned")
                            || (matches!(name.as_str(), "map" | "filter_map" | "find_map" | "map_while")
                                && args.first().is_some_and(|a| Self::clo_copies_out(a) || self.bk_clo_referent_call(a)
                                    || self.peek(recv).is_some_and(|rt| self.bk_clo_reborrows_referent(a, rt))))
                            || matches!(name.as_str(), "map" | "and_then")
                                && args.first().zip(self.peek(recv)).is_some_and(|(a, t)| self.bk_clo_copies_referent(recv, t, a))
                            || name != "as_str" && self.bk_copies_items(recv)
                            // (a callback that copies out of its items' referents, taken out of the chain by value:
                            // `x.iter().map(|a| a.clone()).collect()` of a `Vec<&str>` returned, as at a `let`
                            // (p2_call's items_of_iterated))
                            || takes_items_out(name) && self.prog.user_trait_methods(name).is_empty() && self.bk_iter_copies_referent(recv);
                        if adapter || !copies && mapped.is_none() {
                            self.bk_direct(recv, out);
                        }
                        if mapped.unwrap_or(copies) {
                            self.bk_held(recv, out);
                            // (the copies are the closures' results, which hold what they capture by reference:
                            // `v.iter().map(|&e| &v[e as usize]).collect()`, `v.iter().find_map(|&e| v.get(e as usize))`)
                            if !adapter {
                                self.bk_chain_caps(recv, out);
                            }
                            if name == "find_map" {
                                if let Some(ls) = args.first().and_then(|a| self.bk.cap_loans.get(&(super::strip_paren(a) as *const Expr as usize))) {
                                    out.extend(ls.iter().map(|&l| Src::Loan(l)));
                                }
                            }
                        }
                    } else if matches!(rt, Some(Ty::Str | Ty::Slice(_))) && self.peek(e).is_some_and(|t| {
                        matches!(t, Ty::Struct(s) if is_view(self.prog, s))
                            // (any str method's result that holds references holds the str: `s.trim()`,
                            // `s.strip_prefix('a')`, `s.split_once(',')`. Not `parse`'s, a `FromStr` value made from
                            // it, which a `&'static str` it holds does not borrow)
                            || matches!(rt, Some(Ty::Str)) && name != "parse"
                    }) {
                        // (a view of a str / slice (`s.chars()`, `s.split(',')`): it holds what the receiver does)
                        self.bk_direct(recv, out);
                    }
                }
                self.bk_direct_method(e, recv, name, args, out);
                // (a closure passed to an iterator adapter, which its result holds: `lines.filter_map(|l| .. self.x ..)`
                // returned. Not `find(|a| ..)`, whose result does not)
                let holds = matches!(name.as_str(), "map" | "filter" | "filter_map" | "flat_map" | "take_while" | "skip_while" | "map_while" | "inspect" | "scan");
                // (and what it holds by value holds: `it.map(|_| r)` with `r = st.as_str()`, E0515)
                // (not an Option's or a Result's `map`, which calls it there: its result holds the closure's value only,
                // none of what it captures where that value is made of none of them, `.map(|name| format!("{prefix}_{name}")
                // .into())` to a `Cow<'a, str>` (bindgen's sanitized_name))
                let option_map = matches!(name.as_str(), "map" | "and_then") && matches!(self.peek(recv).map(|ty| self.strip_refs(ty)),
                    Some(Ty::Struct(id)) if matches!(self.std_struct_name(id), "Option" | "Result"));
                for a in args.iter().filter(|_| holds || option_map) {
                    if option_map && let c @ Expr::Closure(_, _, _, body, _) = super::strip_paren(a) {
                        if name == "and_then" && let Some(copies) = self.bk.referent_copies.get(&(c as *const Expr as usize)) {
                            out.extend(copies.iter().copied().map(Src::Local));
                            continue;
                        }
                        if !closure_value_uses(body, &crate::ast_closure::free_vars(c), 0) {
                            continue;
                        }
                    }
                    if let Some(ls) = self.bk.cap_loans.get(&(super::strip_paren(a) as *const Expr as usize)) {
                        if option_map {
                            // The callback itself cannot escape. A copied reference
                            // still carries the loans of the captured value.
                            out.extend(ls.iter().copied().filter(|loan| !self.bk.eager_callback_loans.contains(loan))
                                .filter_map(|loan| self.bk_unconfined(Src::Loan(loan))));
                        } else {
                            out.extend(ls.iter().copied().map(Src::Loan));
                        }
                    }
                    if let Some(ls) = self.bk.cap_held.get(&(super::strip_paren(a) as *const Expr as usize)) {
                        out.extend(ls.iter().filter_map(|&l| {
                            if option_map && self.bk.aliases.contains_key(&l) { self.bk_item_source(Src::Local(l)) } else { Some(Src::Local(l)) }
                        }));
                    }
                }
                // (a result that cannot hold a closure (`collect()`'s `Vec<&str>`): not what the closures of the chain
                // whose results hold no reference borrow (Bk::confined))
                if out.len() > n0 && self.bk_any_confined() && let Some(t) = self.peek(e) {
                    let mut tail = self.bk_kept_by(out.split_off(n0), t);
                    if self.bk_any_callback() && self.bk_gives_items(e, t) {
                        tail = tail.into_iter().filter_map(|s| self.bk_item_source(s)).collect();
                    }
                    out.extend(tail);
                }
                if let Some(loans) = self.bk.call_result_excluded_loans.get(&(e as *const Expr as usize)) {
                    let tail: Vec<Src> = out.drain(n0..).filter(|s| !matches!(s, Src::Loan(id) if loans.contains(id))).collect();
                    out.extend(tail);
                }
            }
            Expr::Path(..) => {
                if let Some((p, _)) = self.bk_place(e) {
                    if p.proj.is_empty() && self.bk.locals[p.local as usize].refs {
                        out.push(Src::Local(p.local));
                    }
                }
            }
            Expr::Block(_, _, b) => {
                if let Some(&t) = self.bk.block_val.get(&(b as *const crate::parse::Block as usize)) {
                    out.push(Src::Local(t));
                } else if let Some(crate::parse::Stmt::Expr(t, false)) = b.stmts.last() {
                    self.bk_direct(t, out);
                }
            }
            // (a closure: the loans of what it captures by reference, and what it holds by value holds)
            Expr::Closure(..) => {
                if let Some(ls) = self.bk.cap_loans.get(&(e as *const Expr as usize)) {
                    out.extend(ls.iter().map(|&l| Src::Loan(l)));
                }
                if let Some(ls) = self.bk.cap_held.get(&(e as *const Expr as usize)) {
                    out.extend(ls.iter().map(|&l| Src::Local(l)));
                }
            }
            Expr::If(_, b, els) => {
                if let Some(&t) = self.bk.block_val.get(&(e as *const Expr as usize)) {
                    out.push(Src::Local(t));
                }
                // (the then block's value by its hidden local, as a block's, where a `let` there may bind its tail's
                // names: they are the block's, gone after it. `let inner = ..; State::Rest { index, inner }` there is
                // not the arm's `ref mut inner` (typed-arena's IterMut::next). Not otherwise: the tail's own reading
                // keeps a coercion's (`if let [c, ..] = &parts[..] { Some(c) }` to an `Option<&'a str>`))
                let rebinds = b.stmts.iter().any(|s| matches!(s, crate::parse::Stmt::Let(..)));
                if let Some(&t) = self.bk.block_val.get(&(b as *const crate::parse::Block as usize)).filter(|_| rebinds) {
                    out.push(Src::Local(t));
                } else if let Some(crate::parse::Stmt::Expr(t, false)) = b.stmts.last() {
                    self.bk_direct(t, out);
                }
                if let Some(x) = els {
                    self.bk_direct(x, out);
                }
            }
            Expr::Match(_, arms) => {
                if let Some(&t) = self.bk.block_val.get(&(e as *const Expr as usize)) {
                    out.push(Src::Local(t));
                }
                for a in arms {
                    self.bk_direct(&a.body, out);
                }
            }
            // (a tuple, an array, a struct's literal: they hold what their parts do (`(x, &x)` returned, E0515 also
            // where no region check runs))
            Expr::Tuple(es) | Expr::Array(es) => {
                let et = |i: usize| match self.peek(e) {
                    Some(Ty::Array(t, _)) => Some(*t),
                    Some(Ty::Struct(sid)) if self.prog.is_tuple(sid) => self.prog.structs[sid as usize].fields.get(i).map(|f| f.1),
                    _ => None,
                };
                for (i, x) in es.iter().enumerate() {
                    self.bk_direct_part(x, et(i), out);
                }
            }
            // (a range of its ends, the prelude's Range / RangeInclusive struct: `&a..&b` at a block's tail holds
            // both loans, as `Range { start: &a, end: &b }` does)
            Expr::Range(lo, hi, _) => {
                let want = match self.peek(e) {
                    Some(Ty::Struct(sid)) => self.prog.structs[sid as usize].fields.first().map(|f| f.1),
                    _ => None,
                };
                for x in lo.iter().chain(hi.iter()) {
                    self.bk_direct_part(x, want, out);
                }
            }
            // (an element coerced as the Array arm's: `[&x; 1]` of x a reference)
            Expr::Repeat(x, _) => {
                let want = match self.peek(e) {
                    Some(Ty::Array(t, _)) => Some(*t),
                    _ => None,
                };
                self.bk_direct_part(x, want, out);
            }
            Expr::Struct(_, fs, base) => {
                let sid = match self.peek(e) {
                    Some(Ty::Struct(sid)) => Some(sid),
                    _ => None,
                };
                for (f, x) in fs {
                    self.bk_direct_part(x, sid.and_then(|s| self.prog.field(s, f)).map(|f| f.0), out);
                }
                // (the base gives the fields the literal does not write: what it holds is kept where one of them may
                // hold a reference (`W { r: x, ..s }` takes `n: usize` of s, not the loan in `s.r`). Where a written
                // field may hold one too, the base's loan may be in that field's region only: followed where the
                // struct has one lifetime, no type parameter, and a field the base gives has that lifetime
                // (`V { r: x, ..s }` of `V<'a>`, not of `V<'a, 'b>`: rustc relates s's regions to the result's by
                // the fields it gives))
                if let Some(b) = base {
                    if let Some(fields) = self.bk_value_fields(b).filter(|f| f.shadow && !f.option) {
                        let def = &self.prog.structs[fields.owner as usize];
                        let before = out.len();
                        for (index, (name, ty, _)) in def.fields.iter().enumerate() {
                            if fs.iter().any(|(n, _)| n == name) || !has_refs(self.prog, *ty, 0) { continue; }
                            let Some((_, source)) = fields.fields.iter().find(|(i, _)| *i == index) else {
                                out.truncate(before);
                                self.bk_direct(b, out);
                                return;
                            };
                            out.push(*source);
                        }
                        return;
                    }
                    let kept = sid.is_none_or(|s| {
                        let sd = &self.prog.structs[s as usize];
                        let (mut given, mut written) = (vec![], false);
                        for (i, f) in sd.fields.iter().enumerate() {
                            if has_refs(self.prog, f.1, 0) {
                                if fs.iter().any(|(n, _)| *n == f.0) {
                                    written = true;
                                } else {
                                    given.push(i);
                                }
                            }
                        }
                        !given.is_empty()
                            && (!written
                                || sd.args.is_empty()
                                    && self.prog.adt_regions.get(&self.prog.base_of(s)).is_some_and(|r| r.lts.len() == 1 && given.iter().any(|&i| r.fields.get(i).is_some_and(|v| v.contains(&0)))))
                    });
                    if kept {
                        self.bk_direct(b, out);
                    }
                }
            }
            _ => {}
        }
    }

    /// A part of an aggregate whose type is want (bk_direct): `&x` of x a reference, where want is not a reference to
    /// x's type, is a deref coercion (`W { slice: &self }` with self: `&[T]`), which copies `*x`'s reference: it holds
    /// what x does, not a loan of x
    pub(crate) fn bk_direct_part(&self, x: &Expr, want: Option<Ty>, out: &mut Vec<Src>) {
        if let (Expr::Ref(_, inner), Some(w)) = (strip_paren(x), want) {
            if let Some(it @ Ty::Ref(..)) = self.peek(inner) {
                if !matches!(w, Ty::Ref(_, i) if *i == it) {
                    self.bk_direct(inner, out);
                    return;
                }
            }
        }
        self.bk_direct(x, out);
    }

    /// Run the checker on the lowered body
    pub(crate) fn bk_check(&mut self) -> Result<(), String> {
        if !self.bk.on || self.bk.evs.is_empty() {
            return Ok(());
        }
        let mut bk = std::mem::take(&mut self.bk);
        bk.edges = self.b.cfg_edges();
        if self.rg.on && !self.rg.rerun && !bk.pin_copy_regions.is_empty() {
            for &(loan, region) in &bk.pin_reborrows {
                let mut reached = vec![region];
                let mut index = 0;
                while reached.len() <= 64 && let Some(&r) = reached.get(index) {
                    for next in self.rg.edges.iter().filter(|edge| edge.0 == r).map(|edge| edge.1)
                        .chain(self.rg.known.iter().filter(|edge| edge.0 == r).map(|edge| edge.1))
                    {
                        if !reached.contains(&next) {
                            reached.push(next);
                        }
                    }
                    index += 1;
                }
                if reached.len() > 64 || reached.contains(&super::regionck::STATIC) {
                    continue;
                }
                for (copy, regions) in &bk.pin_copy_regions {
                    // Pin's reference region comes first. Keep every loan that
                    // also reaches the pointee, which may carry it into the output.
                    if let [access, contents @ ..] = regions.as_slice()
                        && reached.contains(access) && !contents.iter().any(|r| reached.contains(r))
                    {
                        bk.pin_access_loans.entry(*copy).or_default().push(loan);
                    }
                }
            }
        }
        // (one mask for each copied type: it depends on the type and the loans only)
        let mut by_ty = Vec::new();
        let mut seen = HashMap::default();
        for &(c, u, kind) in &bk.copy_out {
            let i = match by_ty.iter().position(|&key| key == (u, kind)) {
                Some(i) => i,
                None => {
                    // (by the loan's place type: many loans have one, and the walk of a struct's fields is long;
                    // ty_reaches follows what ty_holds does, and references too)
                    seen.clear();
                    let mut holds: HashMap<Ty, bool> = HashMap::default();
                    let m: Vec<bool> = bk.loans.iter().map(|lo| {
                        let t = bk.locals.get(lo.place.local as usize).map(|l| l.ty);
                        t.and_then(|t| self.place_ty(t, &lo.place.proj)).is_some_and(|t| match kind {
                            // (not a loan of what the reference may point at, `n` of `s = &n` with n: Node and
                            // Node holding a `&Node` itself: the copy still borrows n)
                            // (or one of a place that reaches U values through references, a reborrow of a pin's
                            // pointee: `error.take()` of tower's projection `error: &mut Option<BoxError>`, made from
                            // `state.as_mut().project()` with `state: Pin<&mut State>`, holds what state holds)
                            BorrowedContents::Dereference => {
                                !matches!(u, Ty::Ref(_, p) if *p == t) && *holds.entry(t).or_insert_with(|| {
                                    // A miss explored every reachable subtree and
                                    // can be reused for other roots seeking this u.
                                    // A hit can leave unfinished paths on the stack.
                                    let hit = self.ty_reaches(t, u, 0, &mut seen);
                                    if hit { seen.clear(); }
                                    hit
                                })
                            }
                            BorrowedContents::Pin => lo.mutable && t == u,
                        })
                    }).collect();
                    by_ty.push((u, kind));
                    bk.masks.push((kind, m));
                    bk.masks.len() - 1
                }
            };
            bk.copy_masks.insert(c, i);
        }
        // (the reborrows the region check found must outlive the function)
        if self.rg.on && !self.rg.rerun && self.rg.closure.is_none() {
            // (a receiver's borrow (RECV_KEY): its loan, of the call; else the borrow of the expression at the address)
            let loan = |p: usize| {
                let (k, recv) = (p & !super::regionck::RECV_KEY, p & super::regionck::RECV_KEY != 0);
                if recv { bk.recv_loans.get(&k).or_else(|| bk.loan_of.get(&k)) } else { bk.loan_of.get(&k).or_else(|| bk.recv_loans.get(&k)) }.copied()
            };
            let mut f: Vec<u32> = self.rg.forever().into_iter().filter_map(loan).collect();
            f.sort_unstable();
            f.dedup();
            let mut r: Vec<u32> = self.rg.forever_returned().into_iter().filter_map(loan).filter(|l| f.binary_search(l).is_err()).collect();
            r.sort_unstable();
            r.dedup();
            bk.forever = f;
            bk.ret_only = r;
            // (and those that must outlive a region of a local's type: held by the local)
            let mut hb: Vec<(u32, Vec<u32>)> = vec![];
            for (p, locs) in self.rg.holders() {
                let Some(ln) = loan(p) else { continue };
                let ls: Vec<u32> = locs.iter().filter_map(|l| bk.by_loc.get(l).copied()).filter(|&l| bk.locals[l as usize].refs).collect();
                if !ls.is_empty() {
                    hb.push((ln, ls));
                }
            }
            hb.sort_by_key(|x| x.0);
            hb.dedup_by_key(|x| x.0);
            bk.held_by = hb;
        }
        let nblocks = self.b.n_blocks();
        let mut errors = bk.check(nblocks, self.rg.closure.is_none()).into_iter();
        let r = errors.next().or_else(|| {
            if self.const_fn && !self.prog.const_trait_impl {
                let probe = self.origin.line_base as usize >= super::CONST_CHECK_LINE - 1;
                return super::const_drop::check(self.prog, &bk, nblocks, probe);
            }
            None
        });
        self.bk = bk;
        match r {
            Some(e) => {
                // Keep independent loan conflicts in source order. Collapse
                // cascades at the same place, including repeated drop paths.
                let code = |m: &str| {
                    if m.starts_with("cannot assign to `") && m.contains("because it is borrowed") { Some("E0506") }
                    else if m.ends_with("does not live long enough (dropped while still borrowed)")
                        || m.ends_with("does not live long enough (stored where it outlives the function)") { Some("E0597") }
                    else if m.starts_with("cannot borrow `") && m.contains("as mutable more than once") { Some("E0499") }
                    else if m.starts_with("cannot borrow `") && m.contains("because it is also borrowed as") { Some("E0502") }
                    else { None }
                };
                let Some(_) = code(&e.msg) else { return Err(self.at(e.sp, e.msg)); };
                let mut messages = vec![];
                let mut seen = vec![];
                for e in std::iter::once(e).chain(errors) {
                    let Some(next) = code(&e.msg) else { continue };
                    let Some(name) = e.msg.split('`').nth(1) else { continue; };
                    if seen.iter().any(|(k, l, n)| *l == e.binding && n == name && (*k != "E0597" || next != "E0502")) { continue; }
                    seen.push((next, e.binding, name.to_string()));
                    messages.push(self.at(e.sp, format!("{} ({next})", e.msg)));
                }
                Err(messages.join("\n"))
            }
            None => Ok(()),
        }
    }
}

/// A closure's parameter that a pattern binds from (`__p0` for `|(a, ref b)| ..`, closure_synth), or a place in it
/// (`__p0.0`)
pub(crate) fn synthetic_param(name: &str) -> bool {
    name.strip_prefix("__p").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()) && r.trim_start_matches(|c: char| c.is_ascii_digit()).chars().next().is_none_or(|c| c == '.'))
}

/// A hint of an annotation with holes (`let o: Option<_> = ..`, not a bare `_`): the first branch that gives the type
/// fills them, and the branches after it are checked against that (`if c { Some(w) } else { Some(v) }` reborrows v)
pub(crate) fn hint_holed(h: &Option<Option<Ty>>) -> bool {
    matches!(h, Some(Some(t)) if *t != Ty::Param(crate::program::HOLE))
}

/// A branch's value that gives no type to what the branches are coerced to (`None`, `Option::None`, `{ { None } }`),
/// or none at all (it diverges). `None::<T>` and `Option::<T>::None` give one
pub(crate) fn gives_no_type(e: &Expr, t: Ty) -> bool {
    let mut e = strip_paren(e);
    while let Expr::Block(None, _, b) = e {
        match b.stmts.last() {
            Some(crate::parse::Stmt::Expr(x, false)) => e = strip_paren(x),
            _ => return t == Ty::Never,
        }
    }
    t == Ty::Never || matches!(e, Expr::Path(None, p) if bare_none(p))
}

/// `None` of Option without type arguments: `None`, `Option::None`, `std::option::Option::None` (core's too)
fn bare_none(p: &crate::parse::Path) -> bool {
    let n = p.segs.len();
    (1..=4).contains(&n)
        && p.segs.iter().all(|s| s.args.is_empty())
        && p.segs.iter().rev().zip(["None", "Option", "option", "std"]).enumerate().all(|(k, (s, w))| s.name == w || k == 3 && s.name == "core")
}

/// The value of a block that is the branch of an `if` (gives_no_type)
pub(crate) fn block_gives_no_type(b: &crate::parse::Block, t: Ty) -> bool {
    match b.stmts.last() {
        Some(crate::parse::Stmt::Expr(x, false)) => gives_no_type(x, t),
        _ => t == Ty::Never,
    }
}

/// A method of std's Iterator that takes its items out by value, so that what it makes holds what the items hold
/// (`collect`, `last`, `max_by_key` ..; `next` and `find` of a temporary chain)
pub(crate) fn takes_items_out(m: &str) -> bool {
    matches!(m, "collect" | "sum" | "product" | "last" | "max" | "min" | "max_by" | "min_by" | "max_by_key" | "min_by_key"
        | "reduce" | "count" | "partition" | "unzip" | "next" | "next_back" | "nth" | "nth_back" | "find")
}
