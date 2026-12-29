//! codegen.rs (syn の構文木 → Cranelift) を、自前の構文木 (src/parse.rs) → minclif (src/minclif.rs) に移したもの。
//! Cranelift と同じ形の API は clif.rs が minclif の上に作る。syn の構文木の代わりは parse.rs の構文木、
//! syn 版の型推論 (infer) の代わりは ast_infer。外部クレートに依存しないので zustc 自身でもコンパイルできる。
//!
//! 値の表現は codegen.rs と同じ:
//! - 整数 / bool / 参照: 値 (参照はポインタ)
//! - struct / enum / 配列 / fat pointer: メモリ上にあり「値」はそのアドレス。let / 代入 / 引数 / return でコピーする。
//!   引数は呼び出し側が一時領域にコピーしてそのアドレスを渡し、戻り値は隠れ第 1 引数 (sret) の場所に書く。
//! - ローカル変数: アドレスを取られないスカラーは Variable、それ以外はスタックスロット。
//!
//! 出力は Blob (機械語 + シンボリックな再配置)。呼び出し先などは名前 `\x01f<id>` のように番号で書き、
//! Blob を作るときに Target に直す。
//!
//! 移植の決まり (codegen.rs との対応):
//! - syn の Span は使わない (Sp = u32 の 0)。エラーの場所は今は出さない
//! - syn の個別のノード (`&syn::ExprMethodCall` など) を受けていたメソッドは、式全体 (`&Expr`) を受けて中で分解する

#![allow(clippy::too_many_arguments)]

pub mod borrowck;
mod const_drop;
pub use const_drop::{CONST_CHECK_LINE, type_always_drops};
pub mod regionck;
pub mod clif;
pub use crate::lit;
mod p1_expr;
mod p2_call;
mod p3_ops;
mod p4_methods;
mod p5_loops_macros;
mod naked;
mod p6_match_drop;
mod p7_fmt_hash_cmp;
mod p8_misc;
mod p9_inline;
mod reflection;
mod exhaust;
mod held;
mod simd;
pub use p9_inline::{inline_candidate, Inline, MAX_TOKENS};
#[allow(unused_imports)]
pub use p1_expr::*;
#[allow(unused_imports)]
pub use p2_call::*;
#[allow(unused_imports)]
pub use p3_ops::*;
#[allow(unused_imports)]
pub use p4_methods::*;
#[allow(unused_imports)]
pub use p5_loops_macros::*;
#[allow(unused_imports)]
pub use p6_match_drop::*;
#[allow(unused_imports)]
pub use p7_fmt_hash_cmp::*;
#[allow(unused_imports)]
pub use p8_misc::*;

use crate::fxhash::{FxMap as HashMap, FxSet as HashSet};
use std::sync::Mutex;

use crate::acg::clif::{AbiParam, FuncRef, FunctionBuilder, Inst, Signature, TrapCode, types};
use crate::ir::{Block, IntCC, StackSlot, Type, Value, Variable};
pub use crate::ir::FloatCC;
use lit::Lit;

use crate::parse::{Expr, Pat, Path, Stmt};
use crate::program::{FnSig, Insts, PPath, Program, TyEnv};
use crate::types::{Ty, intern};

pub type R<T> = Result<T, String>;

/// ポインタ型 (x86-64 前提)
pub const PTR: Type = types::I64;
/// A vtable entry that is a number, not a function (the concrete type's size and alignment, after the drop entry):
/// `VT_LIT | n` with n at most VT_LIT_MAX (function ids stay far below VT_LIT; `u32::MAX`, the null entry, is above
/// every literal)
pub const VT_LIT: u32 = 0xC000_0000;
pub const VT_LIT_MAX: u32 = 0x3FFF_FFFE;
/// The second word of the pair of a struct with an unsized tail made by a coercion: the tail's length, or the
/// vtable of the tail's type (`S<T>` to `S<dyn Tr>`)
#[derive(Clone, Copy)]
pub(crate) enum TailMeta {
    Len(i64),
    Dyn(Ty, &'static String),
}

pub fn vt_lit(f: u32) -> Option<u64> {
    (f != u32::MAX && f >= VT_LIT).then_some((f & !VT_LIT) as u64)
}

/// エラーの場所 (今は使わない)
/// ソース上の位置 (アイテムの中の行・桁)。分からないところは SP (0 行目)
pub type Sp = crate::parse::Pos;
pub const SP: Sp = crate::parse::Pos { line: 0, col: 0 };

/// Offsets from the parsed item's coordinates to the file's coordinates.
#[derive(Clone, Copy, Debug, Default)]
pub struct ItemOrigin {
    /// Diagnostics and emitted locations may use tagged crate-relative lines.
    pub line_base: u32,
    /// Import scopes always index the combined source.
    pub scope_line_base: u32,
    pub first_col: u32,
}

impl ItemOrigin {
    fn scope_pos(self, sp: Sp) -> (u32, u32) {
        Self { line_base: self.scope_line_base, ..self }.diagnostic_pos(sp)
    }

    pub fn diagnostic_pos(self, sp: Sp) -> (u32, u32) {
        let col = sp.col + 1 + if sp.line == 1 { self.first_col } else { 0 };
        (self.line_base + sp.line, col)
    }
}

/// Whether an environment variable is set, read once for each flag: getenv scans the whole environment, and these are
/// asked for each function, closure or temporary
fn env_once(cell: &'static std::sync::OnceLock<bool>, name: &str) -> bool {
    *cell.get_or_init(|| std::env::var_os(name).is_some())
}

/// ZUSTC_NO_POLONIUS=1: the borrow check's NLL rules instead of Polonius Alpha's where they differ (issue #1): a
/// reborrow returned lives to the function's end, and an assignment to a part of a local kills no loans
pub(crate) fn no_polonius() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    env_once(&C, "ZUSTC_NO_POLONIUS")
}

/// Where an error at the closure c is: an async closure's `async` (the lowered `__exr_async(..)` call's path), as
/// rustc's, else the closure's own position
pub(crate) fn closure_at(c: &Expr) -> Sp {
    if let Some(Expr::Closure(_, _, _, body, _)) = Some(c).filter(|c| crate::ast_closure::async_closure_inner(c).is_some())
        && let Expr::Call(f, _) = &**body
        && let Expr::Path(None, p) = &**f
    {
        return p.pos;
    }
    borrowck::pos(c)
}

/// ACG_PANIC_ERR=1: an error panics (to find where it is made from the backtrace)
/// An error of the borrow or region check's kind (lowering itself returns some: `m[k] = v` of a HashMap is E0594)
pub fn borrow_error(e: &str) -> bool {
    ["cannot assign", "cannot borrow", "cannot move out", "use of moved", "borrow of moved", "does not live long enough", "may not live long enough", "higher-ranked lifetime error", "(E0594)", "(E0596)", "(E0384)"]
        .iter()
        .any(|k| e.contains(k))
}

const RIGID_ASSOC_MISMATCH: &str = "(E0308, solved)";
const RIGID_OPERATOR: &str = "(E0369, solved)";
const RIGID_METHOD_BOUND: &str = "(E0599, solved)";
const RIGID_METHOD_AMBIGUITY: &str = "(E0034, solved)";
const RIGID_CALLABLE: &str = "(E0618, solved)";
const RIGID_FN_ARITY: &str = "(E0593, solved)";
const RIGID_UFCS_BOUND: &str = "(E0277, receiver bound)";
/// (after the bound that the path of a trait's constant needs and a placeholder instance surely does not have,
/// check_trait_const_path)
pub(crate) const RIGID_CONST_BOUND: &str = "(E0277, constant bound)";
const RIGID_REPEAT_BOUND: &str = "(E0277, repeat operand bound)";
/// A formatting trait (`Debug` for `{:?}`, `LowerHex` for `{:x}`) that a type parameter's placeholder surely lacks by
/// its bounds alone (fmt_placeholder_lacking): rustc's E0277 at the generic body, whatever the parameter is
pub(crate) const RIGID_FMT_BOUND: &str = "(E0277, format bound)";
/// (after an error's code: what a placeholder's bounds surely do not give it, a unary operator, an index, a deref or a
/// field (TraitDb::placeholder_lacks_op), or a coercion to `dyn Debug` / `dyn Display`: whatever the parameter is)
pub(crate) const RIGID_NO_BOUND: &str = " [no bound gives it]";
const UNSIZED_ASSOC_LOCAL: &str = "cannot be known at compilation time (E0277, solved)";

/// borrow_error, and the borrow check's other errors: a use of what is not initialized (E0381), a temporary freed while
/// borrowed (E0716), a match guard's change (E0510), a returned borrow (E0515, E0713), a closure that outlives what it
/// borrows (E0373), a use of what is mutably borrowed (E0503) or partly moved (E0382), an assignment to a part of
/// what was moved (E0382), a closure's borrow that escapes it (E0521)
/// A placeholder instance's error that holds whatever its type parameters are: an operator its bounds do not give, or
/// mismatched types of two types written
/// out (no projection `T::Item` / `<T as Tr>::X`, no `impl` / `dyn` type, no hole, no lifetime), as `x` of
/// `impl Debug` returned as a String (a placeholder is `T#`). `letters`: the program's types named by one letter
/// (`struct H;`), which are no parameters left unsubstituted
pub fn placeholder_mismatch(e: &str, bound_eqs: &[&str], free: &[String], letters: &[&str]) -> bool {
    // (a local where a constant goes (E0435), a binding of a variant's name (E0170): hold whatever the parameters are)
    if e.ends_with("type annotations needed for cast target (E0282)") || e.ends_with("(E0409)")
        || e.ends_with("attempt to use a non-constant value in a constant (E0435)")
        || (e.ends_with("(E0170)") && e.contains("pattern binding `"))
        // (a pattern of a type parameter's const, `A::X` of `A: Foo`, or `Self::C` in a trait's default (E0158): rustc
        // reports it at the generic body, whatever the parameters are)
        || e.ends_with("constant pattern cannot depend on generic parameters (E0158)")
        || (e.ends_with("(E0533)") && e.contains("expected unit struct, unit variant or constant, found associated function `"))
        || (e.ends_with("in the current scope (E0599)") && e.contains("no associated function or constant named `") && e.contains("` found for type parameter `"))
        || e.ends_with("use of unstable library feature `fn_traits` (E0658)")
        || e.ends_with(" is not a future (E0277)")
        // (a call's generic arguments of the wrong kind or number: a constant for a type (E0747), lifetime arguments
        // with late-bound lifetimes (E0794, the late_bound_lifetime_arguments lint), another number of them (E0107))
        || e.ends_with("constant provided when a type was expected (E0747)")
        || e.contains("cannot specify lifetime arguments explicitly if late bound lifetime parameters are present")
        || (e.ends_with("(E0107)") && (e.contains(" lifetime argument") || e.contains("method takes 0 generic arguments")))
        // (a generic fn passed where a bound gives its parameter a type of every lifetime (`f(data, identity)` with
        // `impl Fn(&T) -> S`): its own type parameter is one type, whatever the caller's are)
        || e.contains("is not general enough (the fn's type parameter is one type for one lifetime")
    {
        return true;
    }
    // (an operator a type parameter's bounds do not give, p3_ops: holds whatever the parameter is)
    if (e.ends_with("(E0369)") || e.ends_with("(E0368)"))
        && ["cannot add `", "cannot subtract `", "cannot multiply `", "cannot divide `", "cannot calculate the remainder of `", "binary assignment operation `"].iter().any(|v| e.contains(v))
    {
        // (on a reference to a parameter, `&a + a`: only when no where clause may give it (`for<'x> &'x T: Add<T>`),
        // as for a free parameter)
        let on_ref = ["to `&", "from `&", "of `&"].iter().find_map(|k| e.find(k).map(|i| &e[i + k.len()..])).or_else(|| {
            ["multiply `&", "divide `&"].iter().find_map(|k| e.find(k).map(|i| &e[i + k.len()..]))
        });
        return match on_ref {
            Some(r) => {
                let n: String = r.trim_start_matches("mut ").chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                free.contains(&n)
            }
            None => true,
        };
    }
    // (`[x; 3]` of a free parameter without Copy among its bounds: holds whatever it is)
    if let Some(n) = e.split("the trait bound `").nth(1).and_then(|r| r.strip_suffix(": Copy` is not satisfied (E0277)")) {
        return n.strip_suffix('#').is_some_and(|n| free.iter().any(|f| f == n));
    }
    let Some(m) = e.find("mismatched types: expected `") else { return false };
    let tys: Vec<&str> = e[m..].split('`').skip(1).step_by(2).take(2).collect();
    // A reference cannot be unit, regardless of the inferred pointee.
    if matches!(tys.as_slice(), ["()", found] if found.starts_with("&mut ")) { return true; }
    // No finite type parameter can equal a reference to itself,
    // even in a context with associated type equalities.
    if let [expected, found] = tys.as_slice()
        && expected.strip_prefix('&') == Some(*found)
        && found.strip_suffix('#').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_'))
    {
        return true;
    }
    // (the result of a trait's method `fn create() -> impl Form;` through a type parameter (ast_summary's
    // RPITIT_PREFIX): no bound can name it and no impl's type is it in a generic body, so it is another type than
    // any other, whatever the parameters are (`T::create()` and `U::create()` as two arms,
    // rpitit-mismatch-missing-item-name-issue-161915). Not where a coercion may go to a trait object, nor with a hole)
    let hole = |t: &str| {
        t.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#')).any(|w| {
            w == "_" || (w.len() > 1 && w.starts_with(|c: char| c.is_ascii_uppercase()) && w[1..].chars().all(|c| c.is_ascii_digit()))
        })
    };
    if tys.len() == 2 && tys.iter().any(|t| t.contains(crate::types::RPITIT_PREFIX)) && tys.iter().all(|t| !t.contains("dyn ") && !hole(t)) {
        return true;
    }
    // (a closure of the body opposite a type that is no closure (`Box<F#>` for `Box::new(|| ())`,
    // box-generic-closure; `()` for a body's tail `|| 1`; `u8` for `let x: u8 = || 1`): every closure is a type of its
    // own, which no type parameter or written type is, whatever the parameters are. Not opposite a hole, a path, an
    // opaque type, a trait object or a fn pointer, which a closure may be or coerce to)
    let closure = |t: &str| t.contains("::{closure#");
    if tys.len() == 2 && closure(tys[0]) != closure(tys[1]) {
        let other = if closure(tys[0]) { tys[1] } else { tys[0] };
        let unknown = |t: &str| {
            t.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#')).any(|w| {
                w == "_" || (w.starts_with(|c: char| c.is_ascii_uppercase()) && w[1..].chars().all(|c| c.is_ascii_digit()) && !letters.contains(&w))
            })
        };
        if !["::", " as ", "impl ", "dyn ", "'", "fn(", "fn (", "{"].iter().any(|k| other.contains(k)) && !unknown(other) {
            return true;
        }
    }
    // (the placeholders named: `T#`)
    let names = |t: &str| -> Vec<String> {
        t.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#')).filter_map(|w| w.strip_suffix('#')).map(str::to_string).collect()
    };
    if tys.len() == 2 {
        let (a, b) = (names(tys[0]), names(tys[1]));
        // (two placeholders: a closure or a bound may relate them; one equated by a bound `Tr<X = T>`)
        let equated = a.iter().chain(&b).any(|n| bound_eqs.iter().any(|q| q.split('=').skip(1).any(|r| r.trim_start().split(|c: char| !(c.is_alphanumeric() || c == '_')).next() == Some(n.as_str()))));
        // (a parameter with an equation in its bounds, `=& T`: its mismatches behind a reference (`&T#`), where a deref
        // coercion through the projection may hold)
        let by_ref = |n: &str| tys.iter().any(|t| t.contains(&format!("&{n}#")) || t.contains(&format!("&mut {n}#")));
        let equated = equated || a.iter().chain(&b).any(|n| bound_eqs.iter().any(|q| q.strip_prefix("=&").is_some_and(|r| r.trim() == n.as_str())) && by_ref(n));
        // (unless every one of them is free: nothing relates those)
        let all_free = a.iter().chain(&b).all(|n| free.contains(n));
        if (!a.is_empty() && !b.is_empty() && !all_free) || equated {
            return false;
        }
    }
    // (a hole `_`, or a type parameter left unsubstituted (`T0`, `T` of `P<T>`): what inference did not reach. Not a
    // type of one letter of the program's, `struct H;`)
    let unknown = |t: &str| {
        t.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#')).any(|w| {
            w == "_" || (w.starts_with(|c: char| c.is_ascii_uppercase()) && w[1..].chars().all(|c| c.is_ascii_digit()) && !letters.contains(&w))
        })
    };
    // (a `()` where a type with a trait object is expected (a body with no tail, `-> Rc<&dyn Fn(&T)>`): no coercion
    // gives a trait object from it, whatever the parameters are. A trait object's arguments are written spaced
    // (`dyn Fn(& T #)`): its placeholders joined to their mark first)
    let unit_for_dyn = |a: &str, b: &str| {
        let a = a.replace(" #", "#");
        b == "()" && a != "()" && a.contains("dyn ") && !a.contains("::") && !a.contains(" as ") && !a.contains("impl ") && !unknown(&a)
    };
    // (a trait object given for another trait's object, `&dyn Foo<T#>` for a `&dyn Bar<u64>` with `trait Foo<T>:
    // Bar<T>`: an upcast needs the supertrait's arguments to be the object's whatever T is, and an instance's arguments
    // do not tell. Two references or two boxes of objects with one trait each, written out (no lifetime, binding, path,
    // `Fn` sugar, auto trait or hole), whose traits differ)
    let object = |t: &str| {
        let (wrapper, inner) = match t.strip_prefix('&') {
            Some(r) => (if r.starts_with("mut ") { 2 } else { 1 }, r.strip_prefix("mut ").unwrap_or(r)),
            None => (3, t.strip_prefix("Box<")?.strip_suffix('>')?),
        };
        let inner = inner.strip_prefix("dyn ")?.replace(" #", "#");
        if inner.contains(['\'', '=', ':', '(', '+', '[']) || inner.contains(" as ") || inner.contains("impl ") || unknown(&inner) {
            return None;
        }
        let principal: String = inner.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        (!principal.is_empty()).then_some((wrapper, principal))
    };
    let objects_apart = || match (object(tys[0]), object(tys[1])) {
        (Some((wa, a)), Some((wb, b))) => a != b && (wa == wb || wa == 1 && wb == 2),
        _ => false,
    };
    tys.len() == 2
        && (tys.iter().all(|t| !t.contains("::") && !t.contains(" as ") && !t.contains("impl ") && !t.contains("dyn ") && !t.contains('\'') && !unknown(t)) || unit_for_dyn(tys[0], tys[1]) || objects_apart())
}

pub fn borrow_check_error(e: &str) -> bool {
    borrow_error(e)
        || [
            "isn't initialized",
            "temporary value",
            "in match guard",
            "destructor runs",
            "cannot return",
            "may outlive the current function",
            "because it was mutably borrowed",
            "of partially moved",
            "to part of moved",
            "escapes outside of closure",
            "(E0505)",
            "(E0499)",
            "(E0502)",
            "(E0506)",
            "(E0503)",
        ]
            .iter()
            .any(|k| e.contains(k))
}

pub(crate) fn panic_err() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    env_once(&C, "ACG_PANIC_ERR")
}

pub(crate) fn no_fresh() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    env_once(&C, "ZUSTC_NO_FRESH")
}

pub(crate) fn no_ret_dst() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    env_once(&C, "ZUSTC_NO_RET_DST")
}

pub(crate) fn debug_at() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    env_once(&C, "ACG_DEBUG_AT")
}

pub(crate) fn debug_clo() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    env_once(&C, "ACG_DEBUG_CLO")
}

pub fn err<T>(_: Sp, msg: impl std::fmt::Display) -> R<T> {
    // (ACG_PANIC_ERR=1: エラーの場所をバックトレースで調べる。ACG_PANIC_ERR=<text>: その文字列を含むエラーだけ)
    if panic_err() {
        let msg = msg.to_string();
        if std::env::var("ACG_PANIC_ERR").is_ok_and(|only| only == "1" || msg.contains(only.as_str())) {
            panic!("{msg}");
        }
        return Err(msg);
    }
    Err(msg.to_string())
}

pub fn mf() -> clif::MemFlagsData {
    clif::MemFlagsData::trusted()
}

// ---------------------------------------------------------------------------
// 出力形式 (codegen.rs の Blob と同じ)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Blob {
    pub align: u32,
    pub code: Vec<u8>,
    pub relocs: Vec<BlobReloc>,
    pub datas: Vec<Vec<u8>>,
    /// The pointers in the anonymous data (a promoted `&["a"]`'s array to the string's bytes): (data, offset, the data
    /// it points to, which is before it)
    pub data_relocs: Vec<(u32, u32, u32)>,
    /// What else the anonymous data points to (a promoted `&VTABLE` of a `const VTABLE: Vtable = Vtable { clone: f }`,
    /// a constant that holds `&SOME_STATIC` or a `&dyn Tr`): (data, offset, what)
    pub data_syms: Vec<(u32, u32, DataSym)>,
    pub vtables: Vec<Vec<u32>>,
    pub traps: Vec<(u32, u32, u32)>,
    /// The start of the item (Session::line_base_for) the places written into its code or data count from: a cached
    /// one is used only where its item still starts there
    pub line_base: Option<u32>,
    /// Where its places are only its trap table's, each the start of its own item plus the place in it: that start.
    /// A cached one is used where its item has moved, its table's lines moved with it (shift_trap_lines)
    pub trap_base: Option<u32>,
    pub code_ref: Option<(u32, u64)>,
    /// What the function's lowering told the closures it makes (Insts::fx_log): given back to Insts with the Blob
    pub clo_facts: Vec<crate::program::CloFact>,
}

/// The relocation kinds a Blob keeps: (its number in a Blob, the ELF type the backends give). x86-64's: PLT32,
/// GOTPCREL, PC32, 64; AArch64's: CALL26, ADR_PREL_PG_HI21, ADD_ABS_LO12_NC, ADR_GOT_PAGE, LD64_GOT_LO12_NC,
/// ABS64. (The two architectures' ELF types do not overlap (x86-64's are below 256, AArch64's from 257), so one
/// table maps both ways.) A kind not here is an error where the Blob is made, never another kind. (blob_reloc_kind
/// and elf_reloc_kind are this table as matches: they run for every relocation a build or a cache read touches)
pub const RELOC_KINDS: [(u8, u32); 10] = [(4, 4), (5, 9), (6, 2), (7, 1), (8, 283), (9, 275), (10, 277), (11, 311), (12, 312), (13, 257)];

/// A backend's relocation type → its number in a Blob (RELOC_KINDS)
#[inline]
pub fn blob_reloc_kind(elf: u32) -> Option<u8> {
    match elf {
        4 => Some(4),
        9 => Some(5),
        2 => Some(6),
        1 => Some(7),
        283 => Some(8),
        275 => Some(9),
        277 => Some(10),
        311 => Some(11),
        312 => Some(12),
        257 => Some(13),
        _ => None,
    }
}

/// A Blob's relocation number → the relocation type of the object (RELOC_KINDS)
#[inline]
pub fn elf_reloc_kind(kind: u8) -> Option<u32> {
    match kind {
        4 => Some(4),
        5 => Some(9),
        6 => Some(2),
        7 => Some(1),
        8 => Some(283),
        9 => Some(275),
        10 => Some(277),
        11 => Some(311),
        12 => Some(312),
        13 => Some(257),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct BlobReloc {
    pub offset: u32,
    /// RELOC_KINDS の番号 (x86-64: 4 = PLT32, 5 = GOTPCREL, 6 = PC32, 7 = 64; AArch64: 8..=13)
    pub kind: u8,
    pub addend: i64,
    pub target: Target,
}

/// What a pointer in a function's anonymous data names, other than more of that data (Blob::data_syms)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DataSym {
    Func(u32),
    /// A static by its constant index, with a byte offset into its storage.
    Static(u32, u32),
    /// One of the Blob's vtables
    Vtable(u32),
}

#[derive(Clone, Debug)]
pub enum Target {
    Func(u32),
    SelfOffset(u32),
    Data(u32),
    Static(u32),
    Vtable(u32),
    /// 外部の名前 (libgcc の `__multi3` など)
    Sym(String),
}

/// 再配置の名前 (`\x01f12` / `\x01d0` / `\x01s3` / `\x01v1`)
/// values larger than this are copied / zeroed by a libc call
pub(crate) const BIG_COPY: u32 = 4096;

fn sym_name(kind: char, i: u32) -> String {
    format!("\x01{kind}{i}")
}

fn target_of(name: &str) -> Option<Target> {
    let r = name.strip_prefix('\x01')?;
    let (k, n) = r.split_at(1);
    let i: u32 = n.parse().ok()?;
    Some(match k {
        "f" => Target::Func(i),
        "d" => Target::Data(i),
        "s" => Target::Static(i),
        "v" => Target::Vtable(i),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// シグネチャ
// ---------------------------------------------------------------------------

pub fn clif_ty(t: Ty) -> Option<Type> {
    Some(match t {
        t if t.is_agg() => PTR,
        Ty::Ref(..) | Ty::Ptr(..) => PTR,
        Ty::F32 => types::F32,
        Ty::F64 => types::F64,
        Ty::Vec(b) => Type::Vec(crate::ir::VBits::from_bits(b as u32)?),
        t => match t.bits() {
            0 => return None,
            8 => types::I8,
            16 => types::I16,
            32 => types::I32,
            128 => types::I128,
            _ => types::I64,
        },
    })
}

/// The result is written to a place the caller gives (acg's view: an aggregate result, a fat pointer's included, has
/// its place as the first of a call's arguments; [`abi_sret`] says whether the machine call passes it too)
pub fn is_sret(s: &FnSig) -> bool {
    s.ret.is_agg() && !s.is_main
}

/// Whether the machine call takes the result's place as a hidden parameter.
fn abi_sret(s: &FnSig, scalar_result: Option<Type>) -> bool {
    is_sret(s) && !s.ret.is_fat() && scalar_result.is_none()
}

/// The scalar leaf of a wasm C ABI argument or result, with its storage at offset zero.
pub fn wasm_c_scalar(prog: &Program, ty: Ty, depth: u8) -> Option<Ty> {
    if depth == 0 {
        return None;
    }
    match ty {
        Ty::Struct(id) => {
            let record = &prog.structs[id as usize];
            let base = &prog.structs[prog.base_of(id) as usize];
            if record.is_enum || record.symbolic || !base.laid || prog.unions.contains(&base.name) {
                return None;
            }
            let mut fields = record.fields.iter().filter(|field| prog.size_align(field.1).0 != 0);
            let &(_, field, offset) = fields.next()?;
            if offset != 0 || fields.next().is_some() || prog.size_align(field).0 != record.size {
                return None;
            }
            wasm_c_scalar(prog, field, depth - 1)
        }
        Ty::Array(element, 1) => wasm_c_scalar(prog, *element, depth - 1),
        Ty::Bool | Ty::Char | Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16 | Ty::I32 | Ty::U32
        | Ty::I64 | Ty::U64 | Ty::F32 | Ty::F64 => Some(ty),
        t if t.is_pointer_sized() && !t.is_fat() => Some(t),
        _ => None,
    }
}

#[inline(always)]
fn c_scalar_result(prog: &Program, sig: &FnSig) -> Option<Type> {
    if !sig.foreign_abi || sig.is_main || !sig.ret.is_agg() {
        return None;
    }
    if prog.target.is_wasm() {
        return wasm_c_aggregate_result(prog, sig);
    }
    // An entry with by-value parameters uses c_entry_layout. Only
    // accept a register result when those arguments can also be lowered.
    if sig.params.iter().any(|t| t.is_agg()) && !c_entry_of_foreign(prog, sig) {
        return None;
    }
    native_c_result_scalar(prog, sig.ret)
}

/// On System V x86-64 a record fitting one register can return in
/// the register class of the corresponding C argument.
fn native_c_result_scalar(prog: &Program, ty: Ty) -> Option<Type> {
    let Ty::Struct(id) = ty else { return None };
    let sd = &prog.structs[id as usize];
    if sd.is_enum {
        return native_c_enum_scalar(prog, ty);
    }
    if prog.target.is_aarch64() || prog.target.is_wasm() || prog.is_tuple(id) || sd.symbolic
        || prog.unions.contains(&prog.structs[prog.base_of(id) as usize].name)
    {
        return None;
    }
    // Generic ABI records can carry unused unit fields. They occupy no
    // register, but the record must still match the scalar's full layout.
    let mut fields = sd.fields.iter().filter(|(_, ty, _)| prog.size_align(*ty).0 != 0);
    let (_, field, 0) = fields.next()? else { return None };
    if let Some((_, second, offset)) = fields.next() {
        // An eight-byte repr(C) record can consist of multiple scalars.
        // Use the same register class as the caller and load exactly the
        // size of the record, including for a pair of u32s.
        if prog.target == crate::target::Target::X86_64Linux && sd.size == 8 && sd.align <= 8
            && *offset == 4 && fields.next().is_none()
            && [field, second].iter().all(|ty| matches!(ty, Ty::I32 | Ty::U32 | Ty::F32))
            && prog.repr_c.contains(&prog.structs[prog.base_of(id) as usize].name)
            && let [class] = c_classes_x86(prog, ty)?.as_slice()
        {
            return Some(*class);
        }
        return None;
    }
    if !matches!(field, Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16 | Ty::I32 | Ty::U32 | Ty::I64 | Ty::U64 | Ty::F32 | Ty::F64)
        || prog.size_align(*field) != (sd.size, sd.align)
    {
        return None;
    }
    clif_ty(*field)
}

/// Native C-compatible enum results are carried directly in a register,
/// including when the address of a locally defined extern function escapes.
fn native_c_enum_scalar(prog: &Program, ty: Ty) -> Option<Type> {
    let Ty::Struct(id) = ty else { return None };
    let sd = &prog.structs[id as usize];
    if !sd.is_enum { return None; }
    let base = &prog.structs[prog.base_of(id) as usize];
    if sd.nullable_fn_pointer {
        return Some(PTR);
    }
    if base.name == "Option" && prog.is_prelude_struct(prog.base_of(id))
        && matches!(sd.discriminant_niche(), Some((0, _, 0, 0)))
        && matches!(sd.variants[1].fields.as_slice(), [(_, t @ (Ty::Ref(..) | Ty::Box(_)), 0)] if !t.is_fat())
    {
        return Some(PTR);
    }
    if !(prog.reprs.contains_key(&base.name) || prog.repr_c.contains(&base.name))
        || sd.variants.is_empty() || sd.variants.iter().any(|variant| !variant.fields.is_empty())
        || prog.size_align(sd.tag) != (sd.size, sd.align)
    {
        return None;
    }
    clif_ty(sd.tag)
}

#[cold]
#[inline(never)]
fn wasm_c_aggregate_result(prog: &Program, sig: &FnSig) -> Option<Type> {
    if sig.params.iter().any(|ty| ty.is_agg()) {
        return None;
    }
    // Pointer-sized leaves occupy four bytes in memory. The boundary wrapper
    // handles these results so the internal code can still use wide pointers.
    let ty = wasm_c_scalar(prog, sig.ret, 24).filter(|ty| !ty.is_pointer_sized())?;
    clif_ty(ty)
}

/// sig passes or returns a fat pointer (its machine form differs from acg's)
pub(crate) fn has_fat(s: &FnSig) -> bool {
    (s.ret.is_fat() && !s.is_main) || s.params.iter().any(|p| p.is_fat())
}

/// The scalars of a C-shaped type t at off: (offset, whether a float, size) each. None where it is not C-shaped (an
/// enum other than a repr(C) one on System V x86-64, a fat pointer, an i128)
pub(crate) fn c_leaves_of(prog: &Program, t: Ty, off: u32, out: &mut Vec<(u32, bool, u32)>) -> Option<()> {
    match t {
        Ty::Unit => {}
        Ty::Struct(sid) => {
            let sd = &prog.structs[sid as usize];
            if sd.nullable_fn_pointer {
                out.push((off, false, sd.size));
                return Some(());
            }
            if sd.is_enum {
                // C tagged unions overlay all payloads. An integer leaf in
                // any variant makes its eightbyte INTEGER under SysV.
                let base = &prog.structs[prog.base_of(sid) as usize];
                if prog.target != crate::target::Target::X86_64Linux || !prog.repr_c.contains(&base.name) {
                    return None;
                }
                out.push((off, false, prog.size_align(sd.tag).0));
                for variant in &sd.variants {
                    for &(_, ft, fo) in &variant.fields {
                        c_leaves_of(prog, ft, off + fo, out)?;
                    }
                }
                return Some(());
            }
            for &(_, ft, fo) in &sd.fields {
                c_leaves_of(prog, ft, off + fo, out)?;
            }
        }
        Ty::Array(e, n) => {
            let (es, _) = prog.size_align(*e);
            for i in 0..n {
                c_leaves_of(prog, *e, off + i * es, out)?;
            }
        }
        t if t.is_fat() => return None,
        t => {
            let ct = clif_ty(t)?;
            if ct == types::I128 {
                return None;
            }
            out.push((off, t.is_float(), prog.size_align(t).0));
        }
    }
    Some(())
}

/// System V x86-64: how a struct of at most 16 bytes goes in registers, one scalar per eightbyte (SSE when every
/// scalar in it is a float, else INTEGER). None: in memory (larger, or not C-shaped)
pub(crate) fn c_classes_x86(prog: &Program, t: Ty) -> Option<Vec<Type>> {
    let (size, _) = prog.size_align(t);
    if size > 16 {
        return None;
    }
    let mut leaves = vec![];
    c_leaves_of(prog, t, 0, &mut leaves)?;
    Some(
        (0..size.div_ceil(8))
            .map(|k| {
                let lv: Vec<_> = leaves.iter().filter(|l| l.0 / 8 == k).collect();
                if !lv.is_empty() && lv.iter().all(|l| l.1) {
                    if lv.len() == 1 && lv[0].2 == 4 { types::F32 } else { types::F64 }
                } else {
                    types::I64
                }
            })
            .collect(),
    )
}

/// A fn of the program's with the C calling convention that takes a C struct by value, on System V x86-64: its
/// machine parameters are C's (c_entry_layout), as a pointer to it is called from C (clang's `clang_visitChildren`
/// with bindgen's `visit_children::<Visitor>`), and its calls go through Cx::c_call. An aggregate result must
/// fit one register. Test foreign_abi inline since clif_sig asks this of every signature.
#[inline]
pub(crate) fn c_entry(prog: &Program, s: &FnSig) -> bool {
    s.foreign_abi && c_entry_of_foreign(prog, s)
}

#[inline(never)]
fn c_entry_of_foreign(prog: &Program, s: &FnSig) -> bool {
    !s.is_extern && !s.extern_rust && !s.is_main && !s.variadic
        && !prog.target.is_wasm() && !prog.target.is_aarch64()
        && !s.ret.is_fat() && (!s.ret.is_agg() || native_c_result_scalar(prog, s.ret).is_some())
        && s.params.iter().any(|p| p.is_agg())
        && s.params.iter().all(|&p| if p.is_agg() {
            let (size, align) = prog.size_align(p);
            !matches!(p, Ty::Struct(sid) if prog.structs[sid as usize].nullable_fn_pointer)
                && align <= 8 && (size == 0 || c_leaves_of(prog, p, 0, &mut vec![]).is_some())
        } else {
            !p.is_fat() && clif_ty(p) != Some(types::I128)
        })
}

/// One machine parameter of a c_entry fn: the fn's parameter it is part of (None: a general register filled so that
/// the rest goes on the stack), its type, and whether it is a float passed as its bits
#[derive(Clone, Copy)]
pub(crate) struct CEntryPart {
    pub param: Option<usize>,
    pub ty: Type,
    pub float_bits: Option<Type>,
}

/// The machine parameters of a c_entry fn, in Cx::c_call's order: the parameters' scalars and the eightbytes of their
/// structs, a struct whole in registers or whole on the stack (in memory: more than 16 bytes, or more than the
/// registers left hold). With one in memory, the register parts come first, then the general registers left are
/// filled, then the parts on the stack in their order, a float as its bits
pub(crate) fn c_entry_layout(prog: &Program, s: &FnSig) -> Vec<CEntryPart> {
    let (gprs, fprs) = (6, 8);
    let (mut ngrn, mut nsrn) = (0usize, 0usize);
    let mut placed: Vec<(usize, Type, bool)> = vec![];
    let mut in_memory = false;
    for (i, &pt) in s.params.iter().enumerate() {
        if !pt.is_agg() {
            let Some(t) = clif_ty(pt) else { continue };
            let fits = if t.is_float() {
                nsrn += 1;
                nsrn <= fprs
            } else {
                ngrn += 1;
                ngrn <= gprs
            };
            placed.push((i, t, !fits));
            continue;
        }
        let words = prog.size_align(pt).0.div_ceil(8);
        let memory = match c_classes_x86(prog, pt) {
            Some(cls) => {
                let floats = cls.iter().filter(|c| c.is_float()).count();
                let ints = cls.len() - floats;
                if (ints > 0 && ngrn + ints > gprs) || (floats > 0 && nsrn + floats > fprs) {
                    true
                } else {
                    ngrn += ints;
                    nsrn += floats;
                    placed.extend(cls.into_iter().map(|c| (i, c, false)));
                    false
                }
            }
            None => true,
        };
        if memory {
            placed.extend((0..words).map(|_| (i, types::I64, true)));
            in_memory = true;
        }
    }
    let part = |&(i, ty, _): &(usize, Type, bool)| CEntryPart { param: Some(i), ty, float_bits: None };
    if !in_memory {
        return placed.iter().map(part).collect();
    }
    let mut out: Vec<CEntryPart> = placed.iter().filter(|p| !p.2).map(part).collect();
    let used = out.iter().filter(|p| !p.ty.is_float()).count();
    out.extend((used..gprs).map(|_| CEntryPart { param: None, ty: types::I64, float_bits: None }));
    out.extend(placed.iter().filter(|p| p.2).map(|&(i, ty, _)| {
        if ty.is_float() {
            CEntryPart { param: Some(i), ty: if ty == types::F32 { types::I32 } else { types::I64 }, float_bits: Some(ty) }
        } else {
            CEntryPart { param: Some(i), ty, float_bits: None }
        }
    }));
    out
}

pub fn clif_sig(prog: &Program, s: &FnSig) -> Signature {
    let mut sig = Signature::default();
    let ret_fat = !s.is_main && s.ret.is_fat();
    let scalar_result = c_scalar_result(prog, s);
    if c_entry(prog, s) {
        return c_entry_clif_sig(prog, s, ret_fat, scalar_result);
    }
    if abi_sret(s, scalar_result) {
        sig.params.push(AbiParam::new(PTR));
    }
    for &p in &s.params {
        if p.is_fat() {
            sig.params.extend([AbiParam::new(PTR), AbiParam::new(PTR)]);
        } else if let Some(t) = clif_ty(p) {
            sig.params.push(AbiParam::new(t));
        }
    }
    sig.returns = abi_rets(s, ret_fat, scalar_result);
    sig
}

/// clif_sig of a c_entry fn: its parameters by c_entry_layout (out of line: few signatures are C's)
#[cold]
#[inline(never)]
fn c_entry_clif_sig(prog: &Program, s: &FnSig, ret_fat: bool, scalar_result: Option<Type>) -> Signature {
    let mut sig = Signature::default();
    sig.params = c_entry_layout(prog, s).iter().map(|p| AbiParam::new(p.ty)).collect();
    sig.returns = abi_rets(s, ret_fat, scalar_result);
    sig
}

/// The machine results of a fn by s (clif_sig's returns): ret_fat is whether s returns a fat pointer
#[inline]
fn abi_rets(s: &FnSig, ret_fat: bool, scalar_result: Option<Type>) -> Vec<AbiParam> {
    if s.is_main {
        vec![AbiParam::new(types::I32)]
    } else if ret_fat {
        vec![AbiParam::new(PTR), AbiParam::new(PTR)]
    } else if s.ret.is_agg() {
        scalar_result.map(AbiParam::new).into_iter().collect()
    } else {
        clif_ty(s.ret).map(AbiParam::new).into_iter().collect()
    }
}

// ---------------------------------------------------------------------------
// 関数のコンパイル
// ---------------------------------------------------------------------------

/// 関数 1 個 (自前の構文木)
/// Where a parameter's pattern starts, from where its type does, as a parameter is written (`name: Type`, `mut name:
/// Type`, `_: Type`): only of a type that is a path (its position is where it starts). None for another pattern
fn pattern_before_type(p: &Pat, w: Option<&crate::parse::Ty>, at: Sp) -> Option<Sp> {
    if !matches!(w, Some(crate::parse::Ty::Path(None, _))) {
        return None;
    }
    let width = match p {
        Pat::Ident(false, m, name, None) => name.len() as u32 + if *m { 4 } else { 0 },
        Pat::Wild => 1,
        _ => return None,
    };
    Some(Sp { line: at.line, col: at.col.checked_sub(width + 2)? })
}

/// The message of Program::dropck_unnormalized's projection: its self type does not implement its trait, "in" the
/// type whose size depends on it (kept from a placeholder instance: solved)
fn dropck_projection_msg(prog: &Program, base: Ty, tr: &str, within: Option<Ty>) -> String {
    let show = |t: Ty| crate::traits::display_ty(prog, t).replace('#', "");
    let within = within.map(|t| format!(" in `{}`", show(t))).unwrap_or_default();
    format!("the trait bound `{}: {tr}` is not satisfied{within} {}", show(base), crate::traits::SOLVED_NO)
}

#[derive(Clone, Debug)]
pub struct ItemFn {
    pub attrs: Vec<String>,
    pub sig: crate::parse::FnSig,
    pub block: crate::parse::Block,
    pub declaration: Sp,
}

/// panic の trap の最初のコード (1〜4 はほかの trap)。関数ごとに 245 か所まで場所を覚える
pub const TRAP_SITE_BASE: u8 = 5;
pub const TRAP_SITE_MAX: usize = 245;

/// 1 関数をコンパイルする。返り値は (Blob, 要求したインスタンス)
pub fn compile(prog: &Program, insts: &Mutex<Insts>, id: u32, f: &ItemFn, origin: ItemOrigin, inl: &Inline) -> R<(Compiled, Vec<u32>)> {
    // (a region check begun late (`'static` required where the gate left the function out) that met a local bound
    // before it began, with no tree: the function again, checked from its start)
    // (rerun out of band: the result is compile's own, returned as it is, not copied into another)
    // (an impl's method whose regions make it less general than its trait's declaration)
    if regionck::enabled() {
        let b = insts.lock().unwrap().body_of(id);
        let user = prog.item_of.get(b as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from);
        if user && prog.sigs[b as usize].impl_trait.is_some() {
            if let Some(d) = regionck::trait_decl_of(prog, b) {
                if let Some(msg) = regionck::impl_sig_mismatch(prog, d, b) {
                    return Err(format!("{}:{}: {msg}", origin.line_base + 1, origin.first_col + 1));
                }
            }
        }
    }
    if inl.record.is_some() && insts.lock().unwrap().record_only.contains(&id) {
        return compile_record_only(prog, insts, id, f, origin, inl);
    }
    let mut rerun = false;
    let r = compile_once(prog, insts, id, f, origin, inl, false, &mut rerun);
    if rerun && r.is_ok() {
        if regionck::debug() {
            eprintln!("regionck: {} again, checked from its start", f.sig.name);
        }
        return compile_once(prog, insts, id, f, origin, inl, true, &mut rerun);
    }
    if let Err(e) = &r {
        if infer_failure(e) {
            return Err(error_after_infer_failure(prog, insts, id, f, origin, inl).unwrap_or_else(|| e.clone()));
        }
    }
    r
}

pub(crate) use crate::program::infer_fallback;

/// A fn's error that is a type parameter nothing decides (rustc's E0282)
fn infer_failure(e: &str) -> bool {
    let m = e.split_once(": ").filter(|(at, _)| at.bytes().all(|b| b.is_ascii_digit() || b == b':')).map_or(e, |(_, m)| m);
    (m.starts_with("cannot infer type parameter `") && (!m.contains(';') || m.contains("; use turbofish")))
        || (m.starts_with("type annotations needed for `") && m.ends_with("<..>`"))
}

/// Of a placeholder instance, the error after a type nothing decides is kept only where it is the fn's own: a mismatch
/// whose expected type is of primitives (`()`, `u8`), the result or a `let`'s annotation that says it. Where the type
/// is the placeholders' or another item's (either's `(B, B)` of `Iterator::partition` through a bound, rayon's
/// `PhantomData<fn(&T)>`, a future's output), what zustc found with the `!`s is no surer than what it inferred
fn placeholder_error_after_infer_failure(e: &str) -> bool {
    let m = e.split_once(": ").filter(|(at, _)| at.bytes().all(|b| b.is_ascii_digit() || b == b':')).map_or(e, |(_, m)| m);
    let Some((want, got)) = m.strip_prefix("mismatched types: expected `").and_then(|r| r.split_once("`, found `")) else {
        return false;
    };
    let got = got.split('`').next().unwrap_or("");
    let prim = |w: &str| {
        w.is_empty()
            || matches!(w, "bool" | "char" | "str" | "mut" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "f32" | "f64")
    };
    !want.contains(['_', '#', '\'']) && !got.contains('#') && want.split(|c: char| !c.is_ascii_alphanumeric()).all(prim)
}

/// rustc reports a type it cannot infer only where the body has no other error (it is "tainted by errors"). The fn
/// again, with `!` for what nothing decides: an error of the rest of it, which is the one to report. Not one about
/// the `!` itself (a bound on it, a method of it): rustc's `_` there is no error either. In its types, `_`, as rustc
/// prints an inference variable (`expected `&_`, found `i32``)
#[cold]
#[inline(never)]
fn error_after_infer_failure(prog: &Program, insts: &Mutex<Insts>, id: u32, f: &ItemFn, origin: ItemOrigin, inl: &Inline) -> Option<String> {
    if inl.record.is_some() {
        return None;
    }
    crate::program::set_infer_fallback(true);
    let mut rerun = false;
    let r = compile_once(prog, insts, id, f, origin, inl, false, &mut rerun);
    let closure = crate::program::fallback_skipped_closure();
    crate::program::set_infer_fallback(false);
    let e = r.err().filter(|_| !closure)?;
    if infer_failure(&e) || e.split('`').skip(1).step_by(2).any(|t| t.starts_with('!')) {
        return None;
    }
    // (and only an error of the kinds rustc's type check reports, which zustc's is sure of: not a name it does not
    // find nor a form it does not support, which is zustc's gap more often than the program's. Not a borrow check's
    // either: rustc does not borrow-check a body its type check failed in)
    let m = e.split_once(": ").filter(|(at, _)| at.bytes().all(|b| b.is_ascii_digit() || b == b':')).map_or(e.as_str(), |(_, m)| m);
    let kind = ["mismatched types", "expected ", "this function takes ", "no method named "];
    if !kind.iter().any(|k| m.starts_with(k)) || unsupported(m) || borrow_error(m) {
        return None;
    }
    // (nor a literal's default type, `i32` or `f64`, where another number's is expected: inference, which stopped,
    // would have taken the literal's type from what it is given to (`x(&a, ..)` of `let a = 22;`, x's type of the `!`))
    // Nor two types that are one where the `!`s are taken for any type (`Option<(!, !)>` and the `Option<!>` of a
    // `None` given to it): an inference variable each, which inference would have made one
    let num = |t: &str| t.trim_start_matches('&').trim_start_matches("mut ").to_string();
    let is_num = |t: &str| matches!(t, "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "f32" | "f64");
    if let Some((want, got)) = m.strip_prefix("mismatched types: expected `").and_then(|r| r.split_once("`, found `")) {
        let got = got.split('`').next().unwrap_or("");
        if same_but_never(want, got) {
            return None;
        }
        let (want, got) = (num(want), num(got));
        if is_num(&want) && matches!(got.as_str(), "i32" | "f64") {
            return None;
        }
    }
    let mut out = String::with_capacity(e.len());
    for (k, part) in e.split('`').enumerate() {
        if k > 0 {
            out.push('`');
        }
        if k % 2 == 1 { out.push_str(&part.replace('!', "_")) } else { out.push_str(part) }
    }
    Some(out)
}

/// Whether the printed types a and b are one where each `!` in either stands for any one type (of a's or b's)
fn same_but_never(a: &str, b: &str) -> bool {
    fn toks(s: &str) -> Vec<&str> {
        let mut v = vec![];
        let mut i = 0;
        let b = s.as_bytes();
        while i < b.len() {
            let c = b[i];
            if c == b' ' {
                i += 1;
            } else if c.is_ascii_alphanumeric() || c == b'_' || c == b'\'' {
                let j = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'\'') {
                    i += 1;
                }
                v.push(&s[j..i]);
            } else if s[i..].starts_with("->") || s[i..].starts_with("::") {
                v.push(&s[i..i + 2]);
                i += 2;
            } else {
                let n = s[i..].chars().next().map_or(1, char::len_utf8);
                v.push(&s[i..i + n]);
                i += n;
            }
        }
        v
    }
    // (past one type from i: to a `,` or a closing bracket outside brackets of its own)
    fn skip(t: &[&str], mut i: usize) -> usize {
        let mut d = 0i32;
        while i < t.len() {
            match t[i] {
                "<" | "(" | "[" => d += 1,
                ">" | ")" | "]" if d == 0 => break,
                ">" | ")" | "]" => d -= 1,
                "," if d == 0 => break,
                _ => {}
            }
            i += 1;
        }
        i
    }
    let (a, b) = (toks(a), toks(b));
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == "!" {
            i += 1;
            j = skip(&b, j);
        } else if b[j] == "!" {
            j += 1;
            i = skip(&a, i);
        } else if a[i] == b[j] {
            i += 1;
            j += 1;
        } else {
            return false;
        }
    }
    i == a.len() && j == b.len()
}

/// An instance made only for the editor's table of types (Insts::record_only): its types are recorded, nothing of
/// it is reported. The closures it requests are made for the table too. (Out of compile_once: a branch of its own
/// there made LLVM outline Cx's drop glue, +0.1% of a check with nothing recorded)
#[cold]
#[inline(never)]
fn compile_record_only(prog: &Program, insts: &Mutex<Insts>, id: u32, f: &ItemFn, origin: ItemOrigin, inl: &Inline) -> R<(Compiled, Vec<u32>)> {
    let n0 = insts.lock().unwrap().pending.len();
    let mut rerun = false;
    let r = compile_once(prog, insts, id, f, origin, inl, false, &mut rerun);
    let mut g = insts.lock().unwrap();
    // (what it requested: the instances pending since it began (a session that records checks one fn at a time))
    let new: Vec<u32> = g.pending.get(n0..).unwrap_or(&[]).to_vec();
    g.record_only.extend(new);
    Ok(match r {
        Ok((c, req)) => {
            drop(g);
            (c, req)
        }
        Err(_) => {
            // (the parameters' machine types, without the result's place: a fat pointer is two words)
            let s = g.sig(prog, id);
            let sig = s.params.iter().flat_map(|&t| if t.is_fat() { [Some(PTR), Some(PTR)] } else { [clif_ty(t), None] }).flatten().collect();
            drop(g);
            (Compiled { naked: None, va_start: None, rec: crate::ir::Recorder::new(sig, vec![]), late: vec![], datas: vec![], data_relocs: vec![], data_syms: vec![], vtables: vec![], infos: vec![], loc_used: false, loc_trap: None, line_base: origin.line_base }, vec![])
        }
    })
}

thread_local! {
    /// (Inline::record) the types the fn being lowered on this thread gives its expressions: (position, type). Not
    /// a Vec of Cx's, nor a local of compile_once: either made LLVM outline Cx's drop glue there, field by field
    /// (+0.2% of a check with nothing recorded)
    static TYPES_REC: std::cell::RefCell<Vec<(crate::parse::Pos, Ty)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cold]
#[inline(never)]
fn rec_begin() {
    TYPES_REC.with(|r| r.borrow_mut().clear());
}

/// (Inline::record) the type at a position of the fn being lowered
#[cold]
#[inline(never)]
pub(crate) fn rec_type(at: crate::parse::Pos, t: Ty) {
    if at.line != 0 {
        TYPES_REC.with(|r| r.borrow_mut().push((at, t)));
    }
}

/// (Inline::record) a fn's recorded types into the sink, under its name; none too, for a body that no longer has
/// what it had. Out of compile_once, whose size decides what of it is inlined (Cx's drop)
#[cold]
#[inline(never)]
fn record_types(prog: &Program, inl: &Inline, body_id: u32, root: u32, line_base: u32) {
    let rec = TYPES_REC.with(|r| std::mem::take(&mut *r.borrow_mut()));
    let Some(sink) = inl.record.as_ref() else { return };
    if line_base >> 20 != 0 {
        return;
    }
    // (not a type that holds a closure's: zustc names it by its fn (`f::{closure0}<..>`), the index shows it as
    // rustc does, `impl Fn(u32) -> u32`)
    // (one too deep to see through: as one that does)
    fn holds_closure(prog: &Program, t: Ty, d: u32) -> bool {
        d >= 8
            || match t {
                Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => holds_closure(prog, *i, d + 1),
                Ty::Struct(s) => prog.closure_of_struct.contains_key(&prog.base_of(s)) || prog.structs[s as usize].args.iter().any(|&a| holds_closure(prog, a, d + 1)),
                _ => false,
            }
    }
    // (one place once, the first type recorded there; each type shown once)
    let mut rec: Vec<(u32, u32, Ty)> = rec.into_iter().map(|(p, t)| (p.line, p.col, t)).collect();
    rec.sort_by_key(|x| (x.0, x.1));
    rec.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let mut shown: crate::fxhash::FxMap<Ty, Option<std::sync::Arc<str>>> = crate::fxhash::FxMap::default();
    let v: Vec<(u32, u32, std::sync::Arc<str>)> = rec
        .into_iter()
        .filter_map(|(l, c, t)| {
            let s = shown.entry(t).or_insert_with(|| (!holds_closure(prog, t, 0)).then(|| crate::traits::display_ty(prog, t).replace('#', "").into()));
            Some((l, c, s.clone()?))
        })
        .collect();
    sink.lock().unwrap().insert(prog.names[body_id as usize].clone(), (prog.names[root as usize].clone(), v));
}

impl<'p> Cx<'p> {
    fn new(prog: &'p Program, insts: &'p Mutex<Insts>, inl: &'p Inline, signature: &Signature, margs: crate::ast_infer::MacroArgs) -> Self {
        Self {
            b: FunctionBuilder::new(signature),
            bk: Default::default(),
            rg: Default::default(),
            prog,
            scopes: vec![vec![]],
            loops: vec![],
            loop_hints: vec![],
            break_if: (0, 0),
            ret: Ty::Unit,
            is_main: false,
            user_code: true,
            cast_lints: (false, false),
            check_unsized_assoc_locals: false,
            int_as_float: 0,
            raw_ref: 0,
            unsafe_ok: 0,
            const_fn: false,
            const_initializer: false,
            trait_pick: false,
            overflow_checks: prog.overflow_checks,
            traps: vec![],
            origin: ItemOrigin::default(),
            fn_aliases: vec![],
            stmt_i: 0,
            loc_used: false,
            loc_trap: None,
            index_panic_block: None,
            caller_loc: false,
            caller_locs: vec![],
            caller_in: None,
            method_at: SP,
            custom_panic_caller: None,
            self_sid: None,
            sret: None,
            c_scalar_return: None,
            fresh: Default::default(),
            held: vec![],
            env_rigid: false,
            projections_rigid: false,
            const_depth: 0,
            concrete_generic_inst: false,
            self_where_traits: vec![],
            ret_call: None,
            dst_hint: None,
            unsize_to: None,
            adt_targs: None,
            try_ok_fallback: false,
            non_exhaustive_match: None,
            pending_unsafe: None,
            pending_ambiguity: None,
            peek_ret: None,
            option_map_hint: None,
            peek_m: 0,
            frefs: HashMap::default(),
            lets: Default::default(),
            temp_lets: vec![],
            addr_taken: Default::default(),
            caps: vec![],
            once_env: false,
            async_move_future: None,
            fake_reads: vec![],
            root: u32::MAX,
            instance: u32::MAX,
            edition: prog.edition,
            generic_args: vec![],
            gen_params: vec![],
            closure_body: false,
            borrowing_closure: None,
            gen_lets: vec![],
            gen_pending: None,
            not_param_lets: vec![],
            not_param_pending: None,
            gen_iter_lets: vec![],
            gen_iter_pending: None,
            closure_ix: Default::default(),
            explicit_traits: HashMap::default(),
            explicit_trait: None,
            probe_pick: None,
            keep_overload: std::cell::Cell::new(None),
            fn_value_bound: None,
            closure_hint: None,
            cast_expected: None,
            closure_bound: None,
            closure_prelude: false,
            closure_fn_only: false,
            closure_async_hint: false,
            lub_fnptr: 0,
            hr_lost: vec![],
            clo_ann: vec![],
            nonsuspending_closures: vec![],
            clo_ret_param: vec![],
            clo_ret_from: vec![],
            clo_ret_no_caps: vec![],
            opaque_closure_returns: vec![],
            poll_cx_apart: None,
            seg_self: None,
            seg_targs: None,
            loop_bounds: vec![],
            pending_bound: None,
            pending_pair: None,
            checked: (None, vec![]),
            hoisted: vec![],
            in_fmt_args: 0,
            late_flags: vec![],
            part_cleanups: vec![],
            cleanup_head: None,
            parts: vec![],
            pat_moved: vec![],
            pat_vars: vec![],
            or_groups: Default::default(),
            rel_parts: None,
            index_owns: false,
            index_read: 0,
            scrut_mut: false,
            ann_init: 0,
            hint_args: 0,
            part_vars: vec![],
            known_var: vec![],
            owned: vec![],
            temps: vec![],
            format_args_scopes: vec![],
            format_args_backing: None,
            owned_binds: 0,
            parameter_owner: None,
            at_binds: vec![],
            at_pat_at: None,
            in_destructuring_assignment: false,
            dead_stmt: false,
            last_scrut: None,
            env: Default::default(),
            insts,
            requested: vec![],
            datas: vec![],
            data_starts: None,
            data_relocs: vec![],
            data_syms: vec![],
            vtables: vec![],
            cmp_depth: 0,
            pending_label: None,
            keep: vec![],
            margs: std::sync::Arc::new(margs),
            margs_tail: Default::default(),
            texts: Default::default(),
            mbase: Default::default(),
            mstart: Default::default(),
            inl,
            inline_ret: None,
            inline_depth: 0,
            deref_depth: 0,
            inlined: 0,
            promote_fns: vec![],
            fn_value_id: None,
            promote_consts: vec![],
            try_into_hint: None,
            bound_call: 0,
            bound_receiver: 0,
            own_method_receiver: 0,
            const_owner: None,
            distinguish_bound_receivers: false,
            generic_body: None,
            generic_body_types: Default::default(),
            types_rec: false,
        }
    }
}

/// Builds a static initializer's vtable before code placement, requesting its generic methods and drop glue.
pub fn static_vtable(prog: &Program, insts: &Mutex<Insts>, inl: &Inline, vt: crate::ast_consteval::StaticVtable) -> R<Vec<u32>> {
    let mut cx = Cx::new(prog, insts, inl, &Signature::default(), Default::default());
    let layout = if vt.function_item { (0, 1) } else { prog.size_align(vt.concrete) };
    cx.vtable_entries(vt.concrete, vt.object, layout, Sp::default())
}

/// Resolve qualified and generic function items in a static initializer
/// with the same expected signature as an ordinary pointer coercion.
pub fn static_function(prog: &Program, insts: &Mutex<Insts>, inl: &Inline, expr: &Expr, ty: Ty) -> Option<(usize, u32)> {
    let expr = strip_paren(expr);
    let Ty::Fn(_) = ty else { return None };
    if !matches!(expr, Expr::Path(..)) {
        return None;
    }
    let mut cx = Cx::new(prog, insts, inl, &Signature::default(), Default::default());
    let block = cx.b.create_block();
    cx.b.switch_to_block(block);
    cx.b.seal_block(block);
    let (Some(_), actual) = cx.path_value(expr, Some(ty)).ok()? else { return None };
    if actual != ty || cx.frefs.len() != 1 {
        return None;
    }
    cx.frefs.keys().next().map(|&id| (expr as *const _ as usize, id))
}

/// Select the storage operation for the concrete inner iterator.
fn flat_adapter_body(prog: &Program, body_id: u32, sig: &FnSig, f: &ItemFn) -> Option<ItemFn> {
    use crate::parse::Stmt;

    let (owner, method) = match prog.names[body_id as usize].as_str() {
        "FlatMap::next" => ("FlatMap", "next"),
        "Flatten::next" => ("Flatten", "next"),
        "Flatten::next_back" => ("Flatten", "next_back"),
        "FlatMap::drop" => ("FlatMap", "drop"),
        "Flatten::drop" => ("Flatten", "drop"),
        _ => return None,
    };
    if !prog.item_of.get(body_id as usize).copied().flatten().is_some_and(|i| i >= prog.prelude_from) {
        return None;
    }
    let Some(Ty::Ref(true, Ty::Struct(sid))) = sig.params.first() else { return None };
    let args = &prog.structs[*sid as usize].args;
    let (inner, storage, update) = match (owner, args.as_slice()) {
        ("FlatMap", [_, _, source, _, storage]) => (source, storage, "(self.f)(item)"),
        ("Flatten", [_, source, _, storage]) => (source, storage, "item"),
        _ => return None,
    };
    if inner != storage {
        if method == "drop" {
            return None;
        }
        // The two ends share the remaining inner iterator after the outer one is empty.
        let (active, exhausted) = match (owner, method) {
            ("Flatten", "next_back") => ("back", "match &mut self.cur { Some(c) => c.next_back(), None => None }"),
            ("Flatten", _) => ("cur", "match &mut self.back { Some(b) => b.next(), None => None }"),
            _ => ("cur", "None"),
        };
        let body = format!("loop {{
            if let Some(inner) = &mut self.{active} {{
                if let Some(item) = inner.{method}() {{ return Some(item); }}
            }}
            match self.iter.{method}() {{
                Some(item) => self.{active} = Some(IntoIterator::into_iter({update})),
                None => return {exhausted},
            }}
        }}");
        let mut item = f.clone();
        item.block.stmts = vec![Stmt::Expr(crate::parse::parse_expr(&body).ok()?, false)];
        return Some(item);
    }
    let Ty::Struct(inner) = inner else { return None };
    if method == "next_back" && prog.is_flat_collection(prog.base_of(*inner)) {
        // Option and Result yield at most one item. Vec stores the front in reverse
        // order for pop(), so undo that ordering when the two ends meet.
        let body = match prog.structs[prog.base_of(*inner) as usize].name.as_str() {
            "Option" => "loop { match self.iter.next_back() {
                Some(Some(item)) => return Some(item), Some(None) => (), None => return None
            } }",
            "Result" => "loop { match self.iter.next_back() {
                Some(Ok(item)) => return Some(item), Some(Err(_)) => (), None => return None
            } }",
            "Vec" => "loop {
                if let Some(b) = &mut self.back {
                    if let Some(x) = b.pop() { return Some(x); }
                }
                match self.iter.next_back() {
                    Some(a) => self.back = Some(a),
                    None => match self.cur.take() {
                        Some(mut c) => { c.reverse(); self.back = Some(c); }
                        None => return None,
                    },
                }
            }",
            _ => return None,
        };
        let mut item = f.clone();
        item.block.stmts = vec![Stmt::Expr(crate::parse::parse_expr(body).ok()?, false)];
        return Some(item);
    }
    // Take the whole Result out so that the next call cannot yield its Ok value again.
    if prog.struct_index.get("Result") != Some(&prog.base_of(*inner)) {
        return None;
    }
    let mut item = f.clone();
    item.block.stmts.clear();
    if method == "next" {
        let body = format!("loop {{
            if let Some(Ok(item)) = self.cur.take() {{ return Some(item); }}
            match self.iter.next() {{
                Some(item) => self.cur = Some({update}),
                None => return None,
            }}
        }}");
        item.block.stmts.push(Stmt::Expr(crate::parse::parse_expr(&body).ok()?, false));
    }
    Some(item)
}

/// Iterator's items, stable or not (an unstable one is rustc's E0658, not E0599), and IntoIterator's of std's blanket
/// impl for every iterator
const ITERATOR_ITEMS: &[&str] = &[
    "Item", "next", "next_chunk", "size_hint", "count", "last", "advance_by", "nth", "step_by", "chain", "zip",
    "intersperse", "intersperse_with", "map", "for_each", "filter", "filter_map", "enumerate", "peekable", "skip_while",
    "take_while", "map_while", "skip", "take", "scan", "flat_map", "flatten", "map_windows", "fuse", "inspect", "by_ref",
    "collect", "try_collect", "collect_into", "partition", "partition_in_place", "is_partitioned", "try_fold",
    "try_for_each", "fold", "reduce", "try_reduce", "all", "any", "find", "find_map", "try_find", "position", "rposition",
    "max", "min", "max_by_key", "max_by", "min_by_key", "min_by", "rev", "unzip", "copied", "cloned", "cycle",
    "array_chunks", "sum", "product", "cmp", "cmp_by", "partial_cmp", "partial_cmp_by", "eq", "eq_by", "ne", "lt", "le",
    "gt", "ge", "is_sorted", "is_sorted_by", "is_sorted_by_key", "__iterator_get_unchecked", "into_iter", "IntoIter",
];

/// The methods and associated fns a bound of std's trait gives a type parameter: the trait's, its supertraits', and
/// those of std's blanket impls for what implements it (`ToOwned` of a `Clone`, `ToString` of a `Display`,
/// `IntoIterator` of an `Iterator`), with its associated types' names. None for another trait, one of the program's
/// of the name, or one whose `Target` the method lookup goes on to (`Deref`, `DerefMut`)
fn std_bound_items(prog: &Program, bound: &str) -> Option<Vec<&'static str>> {
    // (a closure trait's, `Fn() -> dyn Debug`: its call methods only, whatever its signature names)
    let head = bound.trim();
    if let Some(k) = head.find('(')
        && let name = head[..k].trim_end()
        && !name.contains(['<', ' '])
        && matches!(name.rsplit("::").next(), Some("Fn" | "FnMut" | "FnOnce"))
        && !["Fn", "FnMut", "FnOnce"].iter().any(|n| prog.tdb.user.contains(*n))
    {
        return Some(vec!["call", "call_mut", "call_once", "Output"]);
    }
    let tr = bound.split('<').next().unwrap_or(bound).trim();
    if prog.tdb.user.contains(tr) {
        return None;
    }
    let short = tr.rsplit("::").next().unwrap_or(tr);
    // (of std's iterator traits: Iterator's, and the subtrait's own)
    let iterator = |own: &[&'static str]| ITERATOR_ITEMS.iter().chain(own).copied().collect::<Vec<_>>();
    Some(match short {
        // (an operator's: its method and `Output`; the assigning one's method)
        "Add" => vec!["add", "Output"],
        "Sub" => vec!["sub", "Output"],
        "Mul" => vec!["mul", "Output"],
        "Div" => vec!["div", "Output"],
        "Rem" => vec!["rem", "Output"],
        "BitAnd" => vec!["bitand", "Output"],
        "BitOr" => vec!["bitor", "Output"],
        "BitXor" => vec!["bitxor", "Output"],
        "Shl" => vec!["shl", "Output"],
        "Shr" => vec!["shr", "Output"],
        "Neg" => vec!["neg", "Output"],
        "Not" => vec!["not", "Output"],
        "AddAssign" => vec!["add_assign"],
        "SubAssign" => vec!["sub_assign"],
        "MulAssign" => vec!["mul_assign"],
        "DivAssign" => vec!["div_assign"],
        "RemAssign" => vec!["rem_assign"],
        "BitAndAssign" => vec!["bitand_assign"],
        "BitOrAssign" => vec!["bitor_assign"],
        "BitXorAssign" => vec!["bitxor_assign"],
        "ShlAssign" => vec!["shl_assign"],
        "ShrAssign" => vec!["shr_assign"],
        "Copy" | "Clone" => vec!["clone", "clone_from", "to_owned", "clone_into"],
        "PartialEq" | "Eq" => vec!["eq", "ne", "assert_receiver_is_total_eq"],
        "PartialOrd" => vec!["partial_cmp", "lt", "le", "gt", "ge", "eq", "ne"],
        "Ord" => vec!["cmp", "max", "min", "clamp", "partial_cmp", "lt", "le", "gt", "ge", "eq", "ne", "assert_receiver_is_total_eq"],
        "Hash" => vec!["hash", "hash_slice"],
        "Default" => vec!["default"],
        "Debug" => vec!["fmt"],
        "Display" => vec!["fmt", "to_string"],
        "Iterator" | "FusedIterator" | "TrustedLen" => iterator(&[]),
        "DoubleEndedIterator" => iterator(&["next_back", "advance_back_by", "nth_back", "try_rfold", "rfold", "rfind"]),
        "ExactSizeIterator" => iterator(&["len", "is_empty"]),
        "IntoIterator" => vec!["into_iter", "Item", "IntoIter"],
        "FromIterator" => vec!["from_iter"],
        "Extend" => vec!["extend", "extend_one", "extend_reserve"],
        "Sum" => vec!["sum"],
        "Product" => vec!["product"],
        "Into" => vec!["into"],
        "From" => vec!["from"],
        "TryInto" => vec!["try_into", "Error"],
        "TryFrom" => vec!["try_from", "Error"],
        "AsRef" => vec!["as_ref"],
        "AsMut" => vec!["as_mut"],
        "Borrow" => vec!["borrow"],
        "BorrowMut" => vec!["borrow_mut", "borrow"],
        "ToString" => vec!["to_string"],
        "FromStr" => vec!["from_str", "Err"],
        "Index" => vec!["index", "Output"],
        "IndexMut" => vec!["index_mut", "index", "Output"],
        "Error" => vec!["source", "description", "cause", "provide", "type_id", "fmt", "to_string"],
        _ => return None,
    })
}

/// A type parameter whose bounds are markers, std's traits of std_bound_items and the program's traits without
/// supertraits has no item named `m` but theirs and those of std's blanket impls for every type (`into`, `from`,
/// `borrow`, `type_id`; `try_into` and `try_from` from the 2021 prelude or an import). `with_self`: a method call,
/// `t.m()`, whose program traits' items are their methods; else a path, `T::m`. Not where a fn of the program's
/// traits or trait impls has the name (a blanket impl of the program's may give it), nor where a fn of the program's
/// or of std's, as the prelude has them, takes self by the name and a bound is the program's (P148's rule)
fn param_lacks_item(prog: &Program, bounds: &[String], m: &str, with_self: bool, edition: u16) -> bool {
    let marker = |b: &String| b.starts_with('\'') || matches!(b.as_str(), "Sized" | "?Sized" | "Send" | "Sync" | "Unpin");
    let tried = edition >= 2021 || ["TryFrom", "TryInto", "convert", "prelude"].iter().any(|n| prog.use_names.contains(*n));
    if matches!(m, "into" | "from" | "borrow" | "borrow_mut" | "type_id" | "fmt") || tried && matches!(m, "try_into" | "try_from") {
        return false;
    }
    let mut user = false;
    for b in bounds.iter().filter(|b| !marker(b)) {
        if let Some(items) = std_bound_items(prog, b) {
            if items.contains(&m) {
                return false;
            }
            continue;
        }
        let tr = b.split('<').next().unwrap_or(b).trim();
        if !prog.tdb.user.contains(tr) || prog.bound_has_supertraits(b) {
            return false;
        }
        if prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| (!with_self || prog.sigs[d as usize].has_self) && prog.names[d as usize].rsplit("::").next() == Some(m))) {
            return false;
        }
        user = true;
    }
    prog.fns_named(m).is_none_or(|ids| ids.iter().all(|&id| {
        let sig = &prog.sigs[id as usize];
        let own = prog.item_of.get(id as usize).copied().flatten().is_some_and(|ii| ii < prog.prelude_from);
        if own {
            // (an inherent fn of the program's own types, or a free fn, is not the parameter's)
            sig.trait_of.is_none() && sig.impl_trait.is_none()
        } else {
            !user || !sig.has_self
        }
    }))
}

#[allow(clippy::too_many_arguments)]
fn projected_capture_body(prog: &Program, body: u32, sig: &FnSig, f: &ItemFn) -> Option<ItemFn> {
    let closure = prog.closures.get(&body)?;
    if closure.owning_fields.is_empty() {
        return None;
    }
    let Some(Ty::Ptr(_, Ty::Struct(sid))) = sig.params.first() else { return None };
    let args = &prog.structs[*sid as usize].args;
    let fields: Vec<_> = closure.owning_fields.iter().filter_map(|(index, _)| {
        let field = closure.projected_field(args, *index)?;
        Some((closure.captures[*index].clone(), field.to_owned()))
    }).collect();
    if fields.is_empty() {
        return None;
    }
    let mut f = f.clone();
    crate::ast_closure::rewrite_capture_fields(&mut f.block, &fields);
    Some(f)
}

fn compile_once(prog: &Program, insts: &Mutex<Insts>, id: u32, f: &ItemFn, origin: ItemOrigin, inl: &Inline, force_rg: bool, rerun_out: &mut bool) -> R<(Compiled, Vec<u32>)> {
    let line_base = origin.line_base;
    let (sig, env, body_id, fnptr, inst_args, clo_rg, lenient, (recheck, recheck_static, recheck_env, recheck_ret, recheck_method), fnmut_ret, where_bound, path_callback, path_captures, closure_param_bounds, closure_bound_calls, opaque_unknown) = {
        let g = insts.lock().unwrap();
        let b = g.body_of(id);
        (g.sig(prog, id).clone(), g.env(prog, id), b, g.get(id).is_some_and(|i| i.fnptr), g.get(id).map(|i| i.args.clone()), g.closure_rg.get(&b).cloned(), g.lenient, (g.recheck.contains(&id), g.recheck_static.get(&id).copied(), g.recheck_env.contains(&id), g.recheck_ret.contains(&id), g.recheck_method.contains(&id)), g.kind_free.contains(&b), g.where_bound.contains(&id), g.path_callbacks.contains(&b), g.path_captures.get(&b).cloned().unwrap_or_default(), g.closure_param_bounds.get(&b).cloned(), g.closure_bound_calls.get(&b).cloned(), g.opaque_unknown.contains(&id))
    };
    if f.sig.quals.iter().any(|q| q.starts_with("extern ") && q != "extern \"Rust\"")
        && (sig.ret == Ty::Vec(512) || sig.params.contains(&Ty::Vec(512)))
    {
        return Err(format!("{}:1: passing or returning a 512-bit vector through a foreign ABI is not supported", line_base + 1));
    }
    // (a blanket method of a name that traits of two modules give is the one whose trait is in scope at this fn's
    // item, an instance's being its body's: Program::blanket_method)
    let _scope = prog.scope_guard(body_id);
    if crate::ast_summary::is_naked(&f.attrs) {
        return naked::compile(prog, &sig, &env, f, line_base);
    }
    // (zustc check's last round: instances with placeholders for type parameters, and those they request (only
    // there are placeholders): see below)
    let placeholder = lenient;
    // (a closure's fn-pointer instance: the body without the `__env` parameter (it has no captures))
    let f_np;
    let f = if fnptr {
        let mut g = f.clone();
        if !g.sig.params.is_empty() {
            g.sig.params.remove(0);
        }
        f_np = g;
        &f_np
    } else {
        f
    };
    let flat_adapter = flat_adapter_body(prog, body_id, &sig, f);
    let f = flat_adapter.as_ref().unwrap_or(f);
    let projected_body = projected_capture_body(prog, body_id, &sig, f);
    let f = projected_body.as_ref().unwrap_or(f);
    // クロージャの本体: キャプチャ (名前, 変数の型, by-ref か, オフセット)
    let mut caps: Vec<(String, Ty, bool, u32)> = vec![];
    if let Some(cd) = prog.closures.get(&body_id) {
        if let Some(Ty::Ptr(_, Ty::Struct(sid))) = sig.params.first() {
            let sd = &prog.structs[*sid as usize];
            for (i, (n, (_, ft, off))) in cd.captures.iter().zip(&sd.fields).enumerate() {
                let moved = cd.moved.get(i).copied().unwrap_or(false) || cd.projected_field(&sd.args, i).is_some();
                match (moved, ft) {
                    (false, Ty::Ptr(_, t)) => caps.push((n.clone(), **t, true, *off)),
                    _ => caps.push((n.clone(), *ft, false, *off)),
                }
            }
        }
    }
    let (root, base_k) = match prog.closures.get(&body_id) {
        Some(cd) => (cd.parent, cd.k + 1),
        None => (body_id, 0),
    };
    let mut closure_ix = HashMap::default();
    let mut taken = addr_taken(&f.block, &prog.prim_mut_methods);
    for (i, (a, t)) in crate::ast_closure::closure_slots(&f.block).into_iter().enumerate() {
        let k = base_k + i as u32;
        // (本体に書かれたクロージャはアドレスで、マクロの引数の中のものは式の文字列で引く)
        // (複製された式のために文字列でも引けるようにする: 同じ文字列なら最初のもの)
        if let Some(a) = a {
            closure_ix.insert(format!("@{a}"), k);
        }
        closure_ix.entry(t).or_insert(k);
        if let Some(cd) = prog.closure_by.get(&(root, k)).and_then(|i| prog.closures.get(i)) {
            for (i, n) in cd.captures.iter().enumerate() {
                if !cd.moved.get(i).copied().unwrap_or(false) {
                    taken.insert(n.clone());
                }
            }
        }
    }
    let extra: Vec<(String, Ty)> = caps.iter().map(|c| (c.0.clone(), c.1)).collect();
    let user_code = prog.item_of.get(body_id as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from);
    let distinguish_bound_receivers = needs_bound_receiver(prog, root);
    let mut gen_params = gen_params_of(prog, f, root, body_id, distinguish_bound_receivers);
    if let (Some(closure), Some(bounds)) = (prog.closures.get(&body_id), closure_param_bounds) {
        add_inferred_closure_params(prog, &mut gen_params, f, &sig, &env, closure.n_parent, fnptr, &bounds, &extra);
    }
    if root != body_id && let Some(calls) = &closure_bound_calls {
        prog.give_closure_calls(root, calls);
    }
    let ((lets, _, _), margs, mut texts, ambiguous) = crate::ast_infer::infer_ctx_margs(prog, f.sig.recv.is_some(), &f.sig.params, &f.block, &sig, &env, &extra, Some(sig.ret), Some((root, base_k)), &gen_params, Some((origin.scope_line_base, origin.first_col)), f.sig.ret.as_ref(), path_callback, &path_captures);
    // (an inference E0689 at a method call, `5.abs()`: rustc's type check reports it at the call, so an error the check
    // finds before the call comes first, `W(3)` of a `struct W<A: Tr>` that no impl of Tr for an integer meets (E0277))
    let ambiguous = ambiguous.map(|(pos, message)| {
        let (line, col) = origin.diagnostic_pos(pos);
        ((line, col), format!("{line}:{col}: {message}"))
    });
    let recursive_closure = texts.recursive_closure.map(|pos| origin.diagnostic_pos(pos));
    let marker_origin = texts.marker_origin.map(|(call, marker)| (origin.diagnostic_pos(call), origin.diagnostic_pos(marker)));
    let higher_ranked_origin = texts.higher_ranked_origin.take().map(|(pos, message)| {
        let (line, col) = origin.diagnostic_pos(pos);
        format!("{line}:{col}: {message}")
    });
    let ambiguity = texts.ambiguity.take().map(|(pos, message)| {
        let (line, col) = origin.diagnostic_pos(pos);
        format!("{line}:{col}: {message}")
    });
    let bk_level = if user_code { borrowck::level() } else { 0 };
    // (Inline::record: a user fn's own body, or the placeholder instance of a generic one, whose types name its
    // parameters; not a concrete instance)
    // (and a closure's of a fn that is not generic: its instance's arguments are its captures' types)
    let rec_types = inl.record.is_some() && user_code && (placeholder || inst_args.as_ref().is_none_or(|a| a.is_empty()) || (prog.closures.contains_key(&body_id) && !prog.sigs[root as usize].is_generic()));
    if rec_types {
        rec_begin();
    }
    let mut cx = Cx::new(prog, insts, inl, &clif_sig(prog, &sig), margs);
    cx.c_scalar_return = c_scalar_result(prog, &sig);
    cx.bk.on = bk_level > 0;
    cx.bk.level = bk_level;
    cx.bk.origin = origin;
    cx.bk.fnmut_ret = fnmut_ret;
    // (a function's own body, not a generic one's instance nor a closure's: see regionck)
    // (a generic function's instance: the generic signature, its type parameters' regions not followed)
    // (a closure's: with the region signature the bound it is passed to (or its annotations) gives it)
    cx.rg.on = bk_level >= 2 && !fnptr && ((caps.is_empty() && prog.closures.get(&body_id).is_none()) || clo_rg.is_some()) && regionck::enabled();
    // (with an E0689 to report: no borrow or region check, which rustc runs only on a body its type check passes)
    if ambiguous.is_some() {
        cx.bk.on = false;
        cx.rg.on = false;
    }
    cx.rg.base = body_id;
    // (an `async fn`'s body, `{ __exr_async(move || { .. }) }` (async_body): its closure's result is the fn's output)
    if cx.rg.on && clo_rg.is_none() && f.sig.quals.iter().any(|q| q == "async") {
        if let [crate::parse::Stmt::Expr(crate::parse::Expr::Call(callee, args), _)] = f.block.stmts.as_slice() {
            if let (crate::parse::Expr::Path(None, p), [c @ crate::parse::Expr::Closure(..)]) = (&**callee, args.as_slice()) {
                if p.segs.len() == 1 && p.segs[0].name == "__exr_async" {
                    cx.rg.async_body = c as *const crate::parse::Expr as usize;
                }
            }
        }
    }
    cx.rg.inst_args = if clo_rg.is_some() { vec![] } else { inst_args.unwrap_or_default() };
    cx.rg.closure = clo_rg;
    cx.rg.force = force_rg;
    cx.ret = sig.ret;
    cx.is_main = sig.is_main;
    cx.user_code = user_code;
    cx.cast_lints = prog.cast_lints_of_fn(root);
    cx.check_unsized_assoc_locals = placeholder && user_code;
    cx.const_fn = prog.sigs[body_id as usize].is_const;
    // (a closure's body is checked too: one written inside `unsafe { }` comes wrapped in one, see synth_closure)
    let needs_block = sig.is_unsafe && user_code && !prog.unsafe_op_lints.is_empty() && {
        let (line, column) = origin.diagnostic_pos(f.block.spos.get(0).unwrap_or_else(|| block_end_pos(&f.block)));
        Program::denied_at(&prog.unsafe_op_lints, (line, column.saturating_sub(1)))
    };
    cx.unsafe_ok = (!user_code || sig.is_unsafe && !needs_block) as u32;
    cx.overflow_checks = prog.overflow_checks && (user_code || f.attrs.iter().any(|a| a.contains("rustc_inherit_overflow_checks")));
    cx.origin = origin;
    cx.caller_loc = caller_loc_fn(prog, body_id) || prog.track_caller.contains(&body_id);
    cx.self_sid = env.self_sid;
    // (a closure's body is in its enclosing fn's environment: rigid when the fn's is)
    let top = std::iter::successors(Some(root), |r| prog.closures.get(r).map(|cd| cd.parent)).take(64).last().unwrap_or(root);
    cx.env_rigid = prog.fn_preds.get(&(top as u32)).is_none_or(|ps| ps.is_empty()) && (!where_bound || (sig.self_ty.is_none() && f.sig.generics.preds.iter().all(|(t, _)| matches!(t, crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty()))));
    cx.projections_rigid = cx.env_rigid || f.sig.generics.preds.iter().all(|(t, _)| {
        matches!(t, crate::parse::Ty::Path(None, p) if p.segs.iter().all(|s| s.args.is_empty()) && (p.segs.len() == 1
            || p.segs.len() == 2 && prog.sigs[top as usize].generics.iter().any(|g| g.0 == p.segs[0].name)))
    }) && prog.fn_preds.get(&(top as u32)).is_none_or(|ps| ps.iter().all(|(t, q, bs)| {
        q.is_empty() && matches!(t, crate::types::TySyn::Assoc(b, _) if matches!(&**b, crate::types::TySyn::Named(_))) && bs.iter().all(|b| !b.contains('='))
    }));
    cx.self_where_traits = f
        .sig
        .generics
        .preds
        .iter()
        .filter(|(t, _)| matches!(t, crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self"))
        .flat_map(|(_, bs)| bs.iter())
        .filter_map(|b| match b {
            crate::parse::Bound::Trait(_, p) => p.segs.last().map(|s| s.name.clone()),
            _ => None,
        })
        .collect();
    cx.lets = lets;
    cx.addr_taken = taken;
    cx.caps = caps;
    cx.fake_reads = prog.closures.get(&body_id).map(|cd| cd.fake_reads.clone()).unwrap_or_default();
    cx.root = root;
    cx.instance = id;
    cx.concrete_generic_inst = !placeholder && prog.sigs[root as usize].is_generic();
    cx.closure_body = root != body_id;
    // A returned future retains the async closure's capture loans.
    cx.borrowing_closure = (cx.closure_body && !matches!(sig.ret, Ty::Struct(s) if prog.is_async_fut(s))
        && prog.closures.get(&body_id).is_some_and(|cd| !cd.by_move)).then_some(body_id);
    cx.edition = prog.edition_of_fn(root);
    cx.generic_args = {
        let mut g = generic_args_of(prog, &f.sig.params, root, root == body_id);
        if root != body_id {
            g.extend(capture_generic_args(prog, root, body_id, &sig));
        }
        g
    };
    cx.gen_params = gen_params;
    cx.distinguish_bound_receivers = distinguish_bound_receivers;
    if root == body_id && !fnptr {
        cx.generic_body = Some(f);
    }
    cx.closure_ix = closure_ix;
    cx.env = env;
    cx.texts = texts;
    // (a user fn's own body, or the placeholder instance of a generic one: its types name its parameters)
    cx.types_rec = rec_types;
    let r = if prog.index.get(crate::prelude::DROP_GLUE) == Some(&body_id) {
        cx.drop_glue_body(&sig)
    } else if prog.index.get("__exr_hash") == Some(&body_id) {
        cx.hash_glue_body(&sig)
    } else if prog.index.get("__exr_derived_hash") == Some(&body_id) {
        cx.derived_hash_body(f, &sig)
    } else if prog.index.get("__exr_cmp") == Some(&body_id) {
        cx.cmp_glue_body(&sig)
    } else if prog.index.get("__exr_eq") == Some(&body_id) {
        cx.eq_glue_body(&sig)
    } else if prog.index.get("__exr_clone") == Some(&body_id) {
        cx.clone_glue_body(&sig)
    } else if prog.index.get("__exr_default") == Some(&body_id) {
        cx.default_glue_body(&sig)
    } else if prog.index.get("__exr_display") == Some(&body_id) {
        cx.fmt_glue_body(&sig, false)
    } else if prog.index.get("__exr_debug") == Some(&body_id) {
        cx.fmt_glue_body(&sig, true)
    } else {
        cx.body(f, &sig)
    };
    let before = |e: &str, at: (u32, u32)| {
        let mut parts = e.splitn(3, ':');
        matches!((parts.next().map(str::parse::<u32>), parts.next().map(str::parse::<u32>)), (Some(Ok(l)), Some(Ok(c))) if (l, c) < at)
    };
    let r = match (r, ambiguous) {
        (Err(e), Some((at, _))) if has_loc(&e) && before(&e, at) => Err(e),
        (_, Some((_, e0689))) => Err(e0689),
        (r, None) => r,
    };
    // The unification failure belongs to the cyclic capture, even when
    // lowering first needs the unresolved type of an earlier initializer.
    let r = match (r, recursive_closure) {
        (Err(e), Some((line, col))) if infer_failure(&e) => {
            Err(format!("{line}:{col}: mismatched types: closure captures a value containing its own type (E0308)"))
        }
        (r, _) => r,
    };
    let r = match (r, higher_ranked_origin) {
        (Err(e), Some(bound)) if (infer_failure(&e) && bound.ends_with("is not general enough"))
            || (e.contains("cannot infer the type of this closure parameter") && bound.ends_with("(E0599)")) => Err(bound),
        (r, _) => r,
    };
    // Report an unconstrained marker where it enters the inferred value.
    let r = match (r, marker_origin) {
        (Err(e), Some(((line, col), (l, c)))) if infer_failure(&e) && e.starts_with(&format!("{line}:{col}: ")) => {
            Err(format!("{l}:{c}: type annotations needed (E0282)"))
        }
        (r, _) => r,
    };
    // (rustc's ambiguity errors come at the end of the type check, before the match and unsafety checks run)
    let ambiguity = ambiguity.or_else(|| cx.pending_ambiguity.take());
    let r = match (r, ambiguity, cx.non_exhaustive_match.take(), cx.pending_unsafe.take()) {
        // An occurs-check failure explains why the closure input is open.
        (Err(e), Some(cycle), ..) if e.contains("cannot infer the type of this closure parameter")
            && (cycle.contains("overflow assigning") && cycle.ends_with("(E0275)")
                || cycle.ends_with("recursive type with infinite size (E0308)")) => Err(cycle),
        (Ok(_), Some(e), ..) | (Ok(_), None, Some(e), _) | (Ok(_), None, None, Some(e)) => Err(e),
        (r, ..) => r,
    };
    // (the types recorded, under the fn's name: lines from its line base, as its errors give them)
    if cx.types_rec {
        record_types(prog, inl, body_id, root, line_base);
    }
    // (the struct types' implied relations, for the next functions: taken when the check began)
    if cx.rg.imp_taken {
        let ic = std::mem::take(&mut cx.rg.imp_cache);
        let mut g = insts.lock().unwrap();
        if g.imp_cache.len() < ic.len() {
            g.imp_cache = ic;
        }
        // Return only function-independent variance results. Another
        // body may already have returned a larger cache meanwhile.
        if cx.rg.variance.shareable_entries() > g.variances.shareable_entries() {
            g.variances = std::mem::take(&mut cx.rg.variance);
        }
    }
    // (an instance with placeholders for type parameters (zustc check of a generic fn nothing calls) whose typeck
    // fails, as a placeholder cannot do all its bounds allow (a trait's method, a coercion to `dyn`): not checked
    // further, nothing reported. Its borrow and region checks' errors are)
    // (not an error of the borrow check's kind lowering itself returns: `m[k] = v` of a HashMap is E0594 whatever T is)
    // (a fn whose instances give `Copy` types for its parameters, again with placeholders: what moving a T does is
    // reported, nothing else (the instances checked the rest). One whose body names a struct or an enum that
    // bounds a type parameter by 'static: what T: 'static its types need (E0310). Or that calls a fn bounding a type
    // parameter by a lifetime: what T must outlive for it (E0310, E0311, E0309))
    // (one whose bounds' trait arguments name its lifetimes: the regions of a callee's bound one of them proves
    // (rg_env_bound_args), "lifetime may not live long enough")
    let non_const_ref_eq = |e: &str| e.ends_with(p3_ops::NON_CONST_REF_EQ);
    // (one whose body calls a method on a parameter of a type parameter's type that its bounds surely do not give:
    // the rigid errors, which the `kept` of each of these are)
    if recheck || recheck_static.is_some() || recheck_env || recheck_ret || recheck_method {
        let method_alone = recheck_method && !recheck && recheck_static.is_none() && !recheck_env && !recheck_ret;
        let kept = |e: &String| {
            if method_alone {
                return e.contains(RIGID_METHOD_BOUND) && e.contains("found for type parameter `") || e.contains(RIGID_CONST_BOUND);
            }
            // A generic function without a concrete instance can still contain an
            // ordinary type mismatch (for example, assigning an integer to a String).
            let concrete_mismatch = recheck_static == Some(false) && e.split_once("mismatched types: expected `")
                .is_some_and(|(_, types)| !types.contains('#') && placeholder_mismatch(e, &[], &[], &[]));
            (recheck && (e.contains("moved value") || e.contains("cannot move out")))
                || (recheck_static.is_some() && (e.contains("must outlive `'static`") && e.ends_with("(E0310)") || e.ends_with("(E0311)") || e.ends_with("(E0309)")))
                || (recheck_env && e.contains("lifetime may not live long enough"))
                // (a literal for a type parameter, `-> T { () }`)
                || (recheck_ret && e.contains("mismatched types: expected `"))
                || concrete_mismatch
                || recheck_static == Some(false) && e.ends_with(RIGID_ASSOC_MISMATCH)
                || e.contains(RIGID_UFCS_BOUND)
                || e.contains(RIGID_CONST_BOUND)
                || e.ends_with(RIGID_REPEAT_BOUND)
                || e.contains(RIGID_METHOD_BOUND)
                || e.contains("type annotations needed for projected trait parameter `")
                || e.contains(RIGID_METHOD_AMBIGUITY)
                || e.ends_with(crate::traits::SOLVED_NO) && e.contains(": Eq` is not satisfied")
                || e.contains(RIGID_OPERATOR)
                || e.contains(RIGID_CALLABLE) || e.contains(RIGID_FN_ARITY)
                || e.ends_with(UNSIZED_ASSOC_LOCAL)
                || e.contains("proving this value is `Sized` requires")
                || non_const_ref_eq(e)
                // (a formatting trait a type parameter surely lacks: whatever the parameter is)
                || e.ends_with(RIGID_FMT_BOUND)
                || e.ends_with(RIGID_NO_BOUND)
                || e.contains("(E0512)")
                // (drop-check rules that never end, whatever the parameters are)
                || e.ends_with("(E0320)")
                // (a sum's S nothing gives: the parameters give it nothing either)
                || e.contains("parameter `S` declared on the method `sum` (E028") || e.contains("parameter `P` declared on the method `product` (E028")
        };
        let ok = r.is_ok();
        let mut e = match r {
            Err(e) => Some(e),
            Ok(_) => cx.bk_check().err(),
        };
        // (the region check, where the T: 'static of the types is required; run again forced as compile's other
        // instances are)
        if cx.rg.for_copies && ok {
            *rerun_out = true;
        }
        if (recheck_static.is_some() || recheck_env) && ok && e.as_ref().is_none_or(|e| !kept(e)) {
            if cx.rg.rerun && !force_rg {
                *rerun_out = true;
            } else if let Err(re) = cx.rg_check() {
                e = Some(re);
            }
        }
        if let Some(e) = e.filter(kept) {
            if e.ends_with(RIGID_ASSOC_MISMATCH) {
                return Err(e.replace("#`", "`").replace(RIGID_ASSOC_MISMATCH, "(E0308)"));
            }
            if e.ends_with(UNSIZED_ASSOC_LOCAL) {
                return Err(e.replace(crate::traits::SOLVED_NO, "(E0277)"));
            }
            if e.ends_with("(E0320)") {
                return Err(e.replace('#', ""));
            }
            return Err(e.replace("#`", "`").replace(RIGID_NO_BOUND, "").replace(RIGID_FMT_BOUND, "(E0277)").replace(RIGID_UFCS_BOUND, "(E0277)").replace(RIGID_CONST_BOUND, "(E0277)").replace(RIGID_REPEAT_BOUND, "(E0277)").replace(RIGID_METHOD_BOUND, "(E0599)")
                .replace(RIGID_METHOD_AMBIGUITY, "(E0034)").replace(RIGID_OPERATOR, "(E0369)").replace(RIGID_CALLABLE, "(E0618)").replace(RIGID_FN_ARITY, "(E0593)"));
        }
        let b = cx.b;
        return Ok((Compiled { naked: None, va_start: None, rec: b.m, late: vec![], datas: vec![], data_relocs: vec![], data_syms: vec![], vtables: vec![], infos: vec![], loc_used: false, loc_trap: None, line_base }, vec![]));
    }
    // (a placeholder's mismatch holds, unless a bound equates its parameter with another type (`Tr<X = T>`))
    let mut bound_eqs: Vec<&str> = vec![];
    let mut bound_params: Vec<String> = vec![];
    if placeholder && r.is_err() {
        // Instantiation clears the generic parameter list. Read equations
        // from the declaration, just as for the where predicates below.
        let sig = &prog.sigs[body_id as usize];
        bound_eqs.extend(sig.generics.iter().flat_map(|(_, bs)| bs.iter().map(|b| b.as_str())).filter(|b| b.contains('=')));
        // (a parameter with an equation in its bounds (`T: Deref<Target = i32>`): its mismatches may be the projection's)
        // (behind a reference only: `&T` to `&i32` through `T: Deref<Target = i32>`, not `T` to `i32`)
        // (or in a supertrait's: litrs's `B: Buffer` of `trait Buffer: Sealed + Deref<Target = str>`, `&B` to `&str`)
        bound_params.extend(sig.generics.iter().filter(|(_, bs)| bs.iter().any(|b| b.contains('=') || prog.bound_has_eq(b, 0))).map(|(n, _)| format!("=& {n}")));
    }
    // (and the fn's own where clauses, on any type: `where Back: Backend<Layout = DSL>`)
    for (subj, bs) in f.sig.generics.preds.iter().filter(|_| placeholder && r.is_err()) {
        for b in bs {
            if let crate::parse::Bound::Trait(_, p) = b {
                for seg in &p.segs {
                    for a in &seg.args {
                        if let crate::parse::GArg::Bind(_, bt) = a {
                            if let crate::parse::Ty::Path(None, tp) = bt {
                                if let Some(s) = tp.segs.last() {
                                    bound_params.push(format!("= {}", s.name));
                                }
                            }
                            // (`where T: Deref<Target = i32>`: T's mismatches behind a reference may be the projection's)
                            if let crate::parse::Ty::Path(None, sp) = subj {
                                if let [s] = sp.segs.as_slice() {
                                    bound_params.push(format!("=& {}", s.name));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    bound_eqs.extend(bound_params.iter().map(|s| s.as_str()));
    // (the parameters nothing can relate to another: bounds without an equation or a fn signature, no where clause, not
    // in a closure's body. A mismatch of two of them holds: `fn f<X, Y>(y: Y) -> X { y }`)
    let free: Vec<String> = match Some(cx.rg.inst_args.as_slice()) {
        Some(args) if placeholder && r.is_err() && f.sig.generics.preds.is_empty() && !prog.closures.contains_key(&body_id) => args
            .iter()
            .filter_map(|&t| {
                let Ty::Struct(s) = t else { return None };
                let sd = &prog.structs[s as usize];
                let bs = sd.placeholder.as_ref()?;
                // (nor one through a supertrait: `T: View<U>` of `trait View<U>: Deref<Target = U>`)
                bs.iter().all(|b| !b.contains('=') && !b.contains('(') && !prog.bound_has_eq(b, 0)).then(|| sd.name.trim_end_matches('#').to_string())
            })
            .collect(),
        _ => vec![],
    };
    // (a name nothing of the program's declares, `foo == 2` / `this.a`: holds whatever the parameters are. Not one an
    // item has (a generic fn used as a value, which zustc may not lower), nor what zustc cannot read (`cannot find
    // value (unsupported path)`))
    let undeclared = |e: &str| {
        let Some(r) = e.split("cannot find value `").nth(1) else { return false };
        let n = r.split('`').next().unwrap_or("");
        let item = prog.index.contains_key(n) || prog.struct_index.contains_key(n) || prog.consts.iter().any(|c| c.name == n || c.name.ends_with(&format!("::{n}")))
            || prog.names.iter().any(|x| x.rsplit("::").next() == Some(n))
            || prog.use_names.contains(n);
        !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_') && !e.contains("(unsupported path)") && !item
    };
    // (a type nothing of the program's declares, `let _: A = x.boo()` (an associated type named without `Self::`, rustc's
    // "cannot find type `A` in this scope"): holds whatever the parameters are. Not a parameter's name, nor a name an
    // item has in a module or a block)
    let undeclared_type = |e: &str| {
        let Some(r) = e.split("cannot find type `").nth(1) else { return false };
        let n = r.split('`').next().unwrap_or("");
        let named = |k: &String| k == n || k.rsplit("::").next() == Some(n);
        !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_') && &r[n.len()..] == "`"
            && !prog.struct_index.keys().any(named) && !prog.aliases.keys().any(named) && !prog.traits.contains_key(n)
            && !prog.user_traits.contains(n) && !prog.use_names.contains(n)
            && !f.sig.generics.params.iter().any(|p| matches!(p, crate::parse::GParam::Ty(x, ..) | crate::parse::GParam::Const(x, ..) if x == n))
            && !cx.rg.inst_args.iter().any(|&t| matches!(t, Ty::Struct(s) if prog.structs[s as usize].name.trim_end_matches('#') == n))
    };
    // (E0599: a method of a parameter with no bounds but markers (`fn f<T>(t: T) { t.clone() }`), and no where clause:
    // no trait gives it one, unless a blanket impl does (`impl<T> Tr for T`, std's `Into`), whatever the parameter is)
    let unbounded_method = |e: &str| -> Option<String> {
        if !f.sig.generics.preds.is_empty() || where_bound {
            return None;
        }
        let i = e.find("no method named `")?;
        let r = &e[i + 17..];
        let m = r.split('`').next()?;
        let rest = r[m.len() + 1..].strip_prefix(" found for ")?;
        let rest = rest.strip_prefix("struct ").unwrap_or(rest);
        let t = rest.strip_prefix('`')?.split('`').next()?;
        let n = t.strip_suffix('#')?;
        let marker = |b: &String| b.starts_with('\'') || matches!(b.as_str(), "Sized" | "?Sized" | "Send" | "Sync" | "Unpin");
        let parameter = cx.rg.inst_args.iter().copied().find(|&a| matches!(a, Ty::Struct(s) if prog.structs[s as usize].name == t && prog.is_placeholder(s)));
        // (or a projection's that no bound or where clause gives a value or a trait, `T::Z` of `T: X`: its bounds are
        // the trait's on Z)
        let receiver = parameter.or_else(|| prog.closed_assoc_placeholder_named(t, root).map(Ty::Struct))?;
        let kind = if parameter.is_some() { "type parameter" } else { "associated type" };
        let Ty::Struct(sid) = receiver else { return None };
        let unbounded = prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bs| bs.iter().all(marker));
        let blanket = prog.blanket.contains_key(m) || matches!(m, "into" | "try_into" | "borrow" | "borrow_mut" | "type_id");
        // (or one bounded by the program's traits without supertraits (`T: Tr`, `Self` in a default method of `trait
        // T`) and std's traits whose methods are known (`T: Copy`, `T: Ord + Debug`), calling a method that none of
        // them gives (param_lacks_item): rustc's E0599, traits/issue-117794)
        let nowhere = || prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bs| param_lacks_item(prog, bs, m, true, cx.edition));
        let mut declared = false;
        let ruled_out = cx.env_rigid && prog.fns_named(m).into_iter().flatten().filter_map(|&id| {
            let sig = &prog.sigs[id as usize];
            sig.trait_of.as_deref().filter(|tr| sig.has_self && prog.tdb.user.contains(*tr))
        }).all(|tr| {
            declared = true;
            !prog.targ_traits.contains(tr) && prog.tdb.excludes_rigid(prog, receiver, tr)
        });
        // (the program's traits that declare it ruled out, but not where a bound or a supertrait of one may give it
        // all the same (bounds_surely_lack): exr's `self.remaining_chunks.len()` of `R: ChunksReader` with `trait
        // ChunksReader: Iterator + ExactSizeIterator`, beside its own `ResizableVec::len` that R does not implement)
        let lacks = || prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bs| p2_call::bounds_surely_lack(prog, bs, m));
        let ruled_out = ruled_out && declared && lacks();
        (!blanket && (unbounded || ruled_out || !declared && nowhere())).then(|| format!("{}no method named `{m}` found for {kind} `{n}` in the current scope (E0599)", &e[..i]))
    };
    // (and `T::m`, which zustc's reading of paths leaves as "cannot find value (unsupported path)": an item no bound
    // gives, param_lacks_item. `T::try_from()` of a `T: Copy` in edition 2015, methods/missing-method-on-type-parameter)
    let unbounded_path = |e: &str| -> Option<String> {
        let i = e.find("cannot find value `")?;
        let (n, m) = e[i + 19..].strip_suffix("` (unsupported path)")?.split_once("::")?;
        // (`T::Item`, an associated type or nothing as a value: a CamelCase name that no item of the program's has, a
        // constant or a fn, of a parameter bounded by std's traits only (which declare no such constant; a program
        // trait's constant with no impl is no constant of the program's yet). associated-types/associated-type-as-value)
        if m.starts_with(|c: char| c.is_ascii_uppercase()) && m.contains(|c: char| c.is_ascii_lowercase()) && !m.contains(':')
            && !prog.consts.iter().any(|c| c.name.rsplit("::").next() == Some(m)) && prog.fns_named(m).is_none_or(|ids| ids.is_empty())
            && cx.rg.inst_args.iter().any(|&a| matches!(a, Ty::Struct(s) if prog.is_placeholder(s) && prog.structs[s as usize].name.strip_suffix('#') == Some(n)
                && prog.structs[s as usize].placeholder.as_ref().is_some_and(|bs| bs.iter().all(|b| !prog.user_traits.contains(b.split('<').next().unwrap_or(b).trim())))))
        {
            return Some(format!("{}no associated function or constant named `{m}` found for type parameter `{n}` in the current scope (E0599)", &e[..i]));
        }
        if !f.sig.generics.preds.is_empty() || where_bound {
            return None;
        }
        // (a fn's name, not a constant's: a trait's constant is a value of the path too)
        if m.contains(':') || !m.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') || prog.consts.iter().any(|c| c.name.rsplit("::").next() == Some(m)) {
            return None;
        }
        let bs = cx.rg.inst_args.iter().find_map(|&a| match a {
            Ty::Struct(s) if prog.is_placeholder(s) && prog.structs[s as usize].name.strip_suffix('#') == Some(n) => prog.structs[s as usize].placeholder.as_ref(),
            _ => None,
        })?;
        param_lacks_item(prog, bs, m, false, cx.edition)
            .then(|| format!("{}no associated function or constant named `{m}` found for type parameter `{n}` in the current scope (E0599)", &e[..i]))
    };
    // (E0600, E0608, E0614 and E0609: a unary operator, an index, a deref or a field of a placeholder whose bounds
    // surely give it neither the operator's trait nor `Deref` (placeholder_lacks_op), a type parameter's or a closed
    // projection's, in a fn with no where clause; and E0277, its coercion to a `dyn Debug` or `dyn Display` its bounds
    // do not give (placeholder_lacks). Whatever the parameter is. Not a cast of one (E0605): the raw error of `a as u8`
    // is that of the cast `a.into()` and `u8::from(a)` are lowered to, which rustc reports as E0277)
    let unbounded_op = |e: &str| -> Option<String> {
        if !f.sig.generics.preds.is_empty() || where_bound || !cx.env_rigid {
            return None;
        }
        let (at, rest) = match e.find(": ") {
            Some(i) if e[..i].chars().all(|c| c.is_ascii_digit() || c == ':') => (&e[..i + 2], &e[i + 2..]),
            _ => ("", e),
        };
        let placeholder = |t: &str| {
            cx.rg.inst_args.iter().copied()
                .find(|&a| matches!(a, Ty::Struct(s) if prog.structs[s as usize].name == t && prog.is_placeholder(s)))
                .or_else(|| prog.closed_assoc_placeholder_named(t, root).map(Ty::Struct))
        };
        let lacks = |t: &str, traits: &[&str]| placeholder(t).is_some_and(|p| traits.iter().all(|tr| prog.tdb.placeholder_lacks_op(prog, p, tr)));
        // (a placeholder's name between backquotes, `U#`)
        fn named(s: &str) -> Option<&str> {
            s.strip_prefix('`').and_then(|s| s.strip_suffix('`')).filter(|t| t.ends_with('#') && !t[..t.len() - 1].contains('`'))
        }
        let found = if let Some(r) = rest.strip_prefix("cannot apply unary operator `") {
            let (op, t) = r.split_once("` to type ")?;
            let t = named(t)?;
            lacks(t, &[if op == "-" { "Neg" } else { "Not" }]).then(|| format!("cannot apply unary operator `{op}` to type `{t}` (E0600)"))
        } else if let Some(t) = rest.strip_prefix("cannot index into a value of type ").and_then(named) {
            lacks(t, &["Index", "Deref"]).then(|| format!("cannot index into a value of type `{t}` (E0608)"))
        } else if let Some(t) = rest.strip_prefix("type ").and_then(|r| r.strip_suffix(" cannot be dereferenced")).and_then(named) {
            lacks(t, &["Deref"]).then(|| format!("type `{t}` cannot be dereferenced (E0614)"))
        } else if let Some(r) = rest.strip_prefix("no field `") {
            let (field, t) = r.split_once("` on type ")?;
            if t.starts_with("`(") && t.ends_with(")`") && !field.starts_with(|c: char| c.is_ascii_digit()) {
                return Some(format!("{at}no field `{field}` on type {t} (E0609){RIGID_NO_BOUND}"));
            }
            let t = named(t)?;
            lacks(t, &["Deref"]).then(|| format!("no field `{field}` on type `{t}` (E0609)"))
        } else if let Some(r) = rest.strip_prefix("the trait `") {
            // (a coercion to a trait object, `Box<dyn Debug>`, of a placeholder its bounds give no `Debug`)
            let (tr, t) = r.split_once("` is not implemented for ")?;
            let t = named(t)?;
            (matches!(tr, "Debug" | "Display") && placeholder(t).is_some_and(|p| prog.tdb.placeholder_lacks(prog, p, tr)))
                .then(|| format!("`{t}` doesn't implement `{tr}` (E0277)"))
        } else {
            None
        };
        found.map(|m| format!("{at}{m}{RIGID_NO_BOUND}"))
    };
    let r = match r {
        Err(e) if placeholder => Err(unbounded_method(&e).or_else(|| unbounded_path(&e)).or_else(|| unbounded_op(&e)).unwrap_or(e)),
        r => r,
    };
    let held = |e: &str| e.ends_with("in the current scope (E0599)") && (e.contains("found for type parameter `") || e.contains("found for associated type `"));
    // (`x.copied()` / `x.cloned()` of an `Option<T>`: std's are of `Option<&T>` and `Option<&mut T>`, which a type
    // parameter is not, unless a method of the program's has the name)
    let option_ref_method = |e: &str| {
        let Some(r) = e.strip_suffix(">` in the current scope (E0599)") else { return false };
        ["copied", "cloned"].into_iter().any(|m| {
            r.split_once(&format!("no method named `{m}` found for enum `Option<")).is_some_and(|(_, arg)| {
                arg.strip_suffix('#').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_'))
                    && !prog.fns_named(m).is_some_and(|ids| ids.iter().any(|&id| prog.item_of[id as usize].is_some_and(|i| i < prog.prelude_from)))
            })
        })
    };
    // (nor what the trait solver proved of a type with no placeholder in it: crate::traits::SOLVED_NO)
    let solved = |e: &str| e.contains(crate::traits::SOLVED_NO)
        || e.contains("overflow assigning") && e.ends_with("(E0275)")
        || e.contains(&crate::traits::SOLVED_NO.replace("E0277", "E0271"))
        || e.contains(RIGID_ASSOC_MISMATCH)
        || e.contains(RIGID_OPERATOR)
        || e.contains(RIGID_CALLABLE) || e.contains(RIGID_FN_ARITY)
        || e.contains(RIGID_METHOD_BOUND)
        || e.contains(RIGID_METHOD_AMBIGUITY)
        || e.ends_with(RIGID_REPEAT_BOUND)
        || e.ends_with(RIGID_FMT_BOUND)
        || e.ends_with(RIGID_NO_BOUND)
        || e.contains(RIGID_UFCS_BOUND)
        || e.contains(RIGID_CONST_BOUND);
    // (nor a sum's S nothing gives: the parameters give it nothing either)
    // Fresh call parameters with no inputs remain ambiguous under every
    // substitution for the enclosing impl.
    let call_ambiguity = |e: &str| e.contains("parameter `S` declared on the method `sum` (E028")
        || e.contains("parameter `P` declared on the method `product` (E028")
        || e.contains("type annotations needed for projected trait parameter `")
        || e.contains("type annotations needed for unconstrained associated function parameter `");
    // (a placeholder instance made with `!` for an `impl Trait` result whose hidden type its body does not give
    // (Insts::opaque_unknown): only a method or a name the body does not find, which no result type changes. Not one
    // of `!`, which the result's `!` may be)
    let unfound = |e: &str| (e.contains("no method named `") || e.contains("no method `") || e.contains("cannot find value `") || e.ends_with("(E0599)") || e.ends_with("(E0425)")) && !e.contains("`!`");
    if opaque_unknown && r.as_ref().is_err_and(|e| !unfound(e)) {
        if regionck::debug() {
            eprintln!("regionck: placeholder instance of an unknown result not checked: {}", r.as_ref().err().map(|e| e.as_str()).unwrap_or(""));
        }
        let b = cx.b;
        return Ok((Compiled { naked: None, va_start: None, rec: b.m, late: vec![], datas: vec![], data_relocs: vec![], data_syms: vec![], vtables: vec![], infos: vec![], loc_used: false, loc_trap: None, line_base }, vec![]));
    }
    // (and of those, one of a type with no placeholder in it (`n.nope()` of `n: u8`) is the same in each instance, unless
    // a where clause of the fn's gives it the method)
    // (nor a path through one of the parameters that zustc does not read, `<T as Tr>::f` of a trait's `fn f() ->
    // Result<impl Deref, E>;`, whose type the declaration does not tell (jni's `To::lookup_class(env, loader)`))
    let param_path = |e: &str| e.ends_with("(unsupported path)") && e.split_once("cannot find value `").is_some_and(|(_, path)| {
        let owner = path.trim_start_matches('<');
        cx.env.params.iter().any(|(g, _)| owner.strip_prefix(g.as_str()).is_some_and(|rest| rest.starts_with([' ', ':', '>'])))
    });
    let unfound_ground = |e: &str| opaque_unknown && !where_bound && unfound(e) && !e.contains('#') && !param_path(e);
    // (the program's own types named by one letter, `struct H;`, none of the fn's parameters so named)
    let letters: Vec<&str> = if placeholder && r.is_err() {
        prog.struct_index.iter().filter(|&(n, &sid)| n.len() == 1 && prog.struct_item.get(prog.base_of(sid) as usize).is_some_and(|&i| i < prog.prelude_from) && !sig.generics.iter().any(|(g, _)| g == n)).map(|(n, _)| n.as_str()).collect()
    } else {
        vec![]
    };
    // (nor a closure's kind less than the bound or `impl Fn..` result it is for (E0525): what its body does with what
    // it captures, by the borrow check's moves, which hold whatever the parameters are)
    let closure_kind = |e: &str| e.ends_with("(E0525)") && e.contains("but this closure only implements `");
    // (nor a hidden type's region that is none of the lifetimes the `impl Trait` result captures (E0700, rustc's member
    // constraints): of the placeholders' own regions, which are none, whatever the parameters are)
    let member_capture = |e: &str| e.ends_with("captures lifetime that does not appear in bounds (E0700)");
    // (a type that nothing decides in a placeholder instance (rustc's E0282) is no error of the fn's, but rustc reports
    // the body's other error first: the fn again with `!` for what nothing decides, as for a concrete fn, and that
    // error when the placeholder instance keeps it (`Ok(())` as the tail of a trait's default `fn e()`, E0308)
    if placeholder && !crate::program::infer_fallback() && r.as_ref().is_err_and(|e| infer_failure(e))
        && let Some(e) = error_after_infer_failure(prog, insts, id, f, origin, inl).filter(|e| placeholder_error_after_infer_failure(e))
    {
        return Err(e);
    }
    if placeholder && r.as_ref().is_err_and(|e| !unfound_ground(e) && !e.contains("(E0512)") && !e.ends_with("(E0320)") && !non_const_ref_eq(e) && !borrow_error(e) && !closure_kind(e) && !member_capture(e) && !placeholder_mismatch(e, &bound_eqs, &free, &letters) && !undeclared(e) && !undeclared_type(e) && !held(e) && !option_ref_method(e) && !solved(e) && !call_ambiguity(e)) {
        if regionck::debug() {
            eprintln!("regionck: placeholder instance not checked: {}", r.as_ref().err().map(|e| e.as_str()).unwrap_or(""));
        }
        let b = cx.b;
        return Ok((Compiled { naked: None, va_start: None, rec: b.m, late: vec![], datas: vec![], data_relocs: vec![], data_syms: vec![], vtables: vec![], infos: vec![], loc_used: false, loc_trap: None, line_base }, vec![]));
    }
    // (a placeholder's type by its parameter's name: `T`, not `T#`)
    // (and a trait object's spaced arguments, `dyn Fn(& T #)`)
    let r = if placeholder { r.map_err(|e| cx.prog.rpitit_shown(e)) } else { r };
    let r = if placeholder { r.map_err(|e| e.replace(" #)", ")").replace(" #>", ">").replace(" #,", ",").replace("#`", "`").replace("#>", ">").replace("#,", ",").replace("#:", ":")) } else { r };
    let r = r.map_err(|e| if solved(&e) {
        e.replace(crate::traits::SOLVED_NO, "(E0277)")
            .replace(&crate::traits::SOLVED_NO.replace("E0277", "E0271"), "(E0271)")
            .replace(RIGID_ASSOC_MISMATCH, "(E0308)")
            .replace(RIGID_OPERATOR, "(E0369)")
            .replace(RIGID_CALLABLE, "(E0618)").replace(RIGID_FN_ARITY, "(E0593)")
            .replace(RIGID_METHOD_BOUND, "(E0599)")
            .replace(RIGID_METHOD_AMBIGUITY, "(E0034)")
            .replace(RIGID_REPEAT_BOUND, "(E0277)")
            .replace(RIGID_FMT_BOUND, "(E0277)")
            .replace(RIGID_UFCS_BOUND, "(E0277)")
            .replace(RIGID_CONST_BOUND, "(E0277)")
            .replace(RIGID_NO_BOUND, "")
    } else {
        e
    });
    r?;
    cx.bk_check()?;
    let rerun = cx.rg.rerun && !force_rg;
    *rerun_out = rerun;
    if !rerun {
        cx.rg_check()?;
    }
    // (入口以外で作った drop フラグは入口で 0 にする: minclif はフラグのスロットを関数の最初に 0 にする)
    let late = std::mem::take(&mut cx.late_flags);
    let requested = std::mem::take(&mut cx.requested);
    let datas = std::mem::take(&mut cx.datas);
    let data_relocs = std::mem::take(&mut cx.data_relocs);
    let data_syms = std::mem::take(&mut cx.data_syms);
    let vtables = std::mem::take(&mut cx.vtables);
    let infos = std::mem::take(&mut cx.traps);
    let loc_used = cx.loc_used;
    let loc_trap = cx.loc_trap;
    let va_start = if sig.variadic {
        let sret = abi_sret(&sig, c_scalar_result(prog, &sig));
        let mut gp = sret as usize;
        let mut aggregate = 0u8;
        for &ty in sig.pointer_params() {
            if ty.is_agg() {
                // The body takes an address while the caller passes the
                // aggregate's bits in a register, e.g. a transparent receiver.
                if !matches!(cx.c_classes(ty).as_deref(), Some([Type::I64])) || gp >= 6 {
                    return Err("unsupported by-value named variadic parameter".into());
                }
                aggregate |= 1 << gp;
            }
            if !matches!(ty, Ty::F32 | Ty::F64) && clif_ty(ty).is_some() { gp += 1; }
        }
        Some((aggregate, sret))
    } else { None };
    // We need the entry checkpoint before lowering any body or inlined
    // code, but only know at the end if it could have linked a cleanup.
    if let Some(head) = cx.cleanup_head
        && let Some(push) = prog.index.get("__exr_cleanup_push")
        && !cx.frefs.contains_key(push)
    {
        let restore = prog.index.get("__exr_cleanup_restore").and_then(|id| cx.frefs.get(id)).copied();
        cx.b.remove_empty_cleanup_scope(head, restore);
    }
    let b = cx.b;
    Ok((Compiled { naked: None, va_start, rec: b.m, late, datas, data_relocs, data_syms, vtables, infos, loc_used, loc_trap, line_base }, requested))
}

/// コード生成の結果: 記録した命令の列と、Blob を作るのに要るもの。機械語にするのはバックエンド
/// (codegen の lower)、check はしない (empty_blob)
pub struct Compiled {
    pub naked: Option<Box<naked::NakedBody>>,
    /// Variadic entry adaptation: integer-register aggregate mask and
    /// whether to return the hidden result pointer.
    pub va_start: Option<(u8, bool)>,
    pub rec: crate::ir::Recorder,
    /// 入口で 0 にする drop フラグのスロット
    pub late: Vec<StackSlot>,
    pub datas: Vec<Vec<u8>>,
    /// Blob::data_relocs
    pub data_relocs: Vec<(u32, u32, u32)>,
    /// Blob::data_syms
    pub data_syms: Vec<(u32, u32, DataSym)>,
    pub vtables: Vec<Vec<u32>>,
    infos: Vec<(u32, u32)>,
    loc_used: bool,
    /// The origin the trap table's places were counted from (Cx::loc_trap)
    loc_trap: Option<u32>,
    line_base: u32,
}

impl Blob {
    /// The fns its anonymous data points to
    pub fn data_fns(&self) -> impl Iterator<Item = u32> + '_ {
        self.data_syms.iter().filter_map(|r| match r.2 { DataSym::Func(f) => Some(f), _ => None })
    }

    /// The statics its anonymous data points to
    pub fn data_statics(&self) -> impl Iterator<Item = u32> + '_ {
        self.data_syms.iter().filter_map(|r| match r.2 { DataSym::Static(c, _) => Some(c), _ => None })
    }
}

impl Compiled {
    pub fn relative_lines(&self) -> bool {
        !self.loc_used && self.loc_trap == Some(self.line_base)
    }

    /// 機械語なしの Blob (check の検査済みの印)
    pub fn empty_blob() -> Blob {
        Blob { align: 16, code: vec![], relocs: vec![], datas: vec![], data_relocs: vec![], data_syms: vec![], vtables: vec![], traps: vec![], line_base: None, trap_base: None, code_ref: None, clo_facts: vec![] }
    }

    /// バックエンドが作った (機械語, 再配置, trap) から Blob を作る
    pub fn into_blob(self, code: Vec<u8>, relocs: Vec<crate::ir::Reloc>, traps_raw: Vec<(u32, u8)>) -> Result<Blob, String> {
        let Compiled { datas, data_relocs, data_syms, vtables, infos, loc_used, loc_trap, line_base, .. } = self;
        // Normal cross-program entries have no immediate relocation map.
        let loc_used = loc_used || self.rec.literals.iter().any(|&(_, line, _)| line == 0);
        let mut out = Vec::with_capacity(relocs.len());
        for r in relocs {
            // (ELF の種類 → Blob の番号: RELOC_KINDS)
            let Some(kind) = blob_reloc_kind(r.kind) else {
                return Err(format!("relocation type {} (to `{}`) is not one a Blob keeps", r.kind, r.name));
            };
            let target = target_of(&r.name).unwrap_or_else(|| Target::Sym(r.name.clone()));
            out.push(BlobReloc { offset: r.offset, kind, addend: r.addend, target });
        }
        let mut traps = vec![];
        for (off, c) in traps_raw {
            let c = c as usize;
            if (TRAP_SITE_BASE as usize..TRAP_SITE_BASE as usize + infos.len()).contains(&c) && off < 1 << 20 {
                let (info, msg) = infos[c - TRAP_SITE_BASE as usize];
                traps.push((off, info, msg));
            }
        }
        Ok(Blob { align: 16, code, relocs: out, datas, data_relocs, data_syms, vtables, traps,
            // (a trap table's lines from another origin (an inlined callee's) do not move with this item: as places
            // in the code)
            line_base: (loc_used || loc_trap.is_some_and(|b| b != line_base)).then_some(line_base),
            trap_base: (!loc_used && loc_trap == Some(line_base)).then_some(line_base), code_ref: None, clo_facts: vec![] })
    }
}

fn breaks_value(e: &Expr, depth: u32) -> bool {
    if depth > 64 || matches!(e, Expr::Closure(..)) {
        return false;
    }
    if matches!(e, Expr::Break(_, Some(_), _)) {
        return true;
    }
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |c| found = found || breaks_value(c, depth + 1));
    found
}

/// `&x` / `&mut x.f` などでアドレスを取られるローカル変数名 (shadowing は無視した過大近似)
pub(crate) fn addr_taken(b: &crate::parse::Block, mut_methods: &crate::fxhash::FxSet<String>) -> HashSet<String> {
    fn root(e: &Expr) -> Option<String> {
        match e {
            Expr::Path(None, p) => ident_of(p).map(|s| s.to_string()),
            Expr::Field(b, _, _) => root(b),
            Expr::Paren(x) => root(x),
            _ => None,
        }
    }
    // (`let ref mut y = x;`: y points at x itself. A shared `ref` binds a copy in memory (pat_bind): x does not
    // change while y is in use)
    fn ref_lets(b: &crate::parse::Block, out: &mut HashSet<String>) {
        for st in &b.stmts {
            if let Stmt::Let(pat, _, Some(init), ..) = st {
                // (most bind a name by value: no walk of the pattern)
                if matches!(pat, Pat::Ident(false, _, _, None) | Pat::Wild) {
                    continue;
                }
                if borrowck::pat_binds_ref_mut(pat) {
                    if let Some(n) = root(init) {
                        out.insert(n);
                    }
                }
            }
        }
    }
    fn visit(e: &Expr, out: &mut HashSet<String>, mm: &crate::fxhash::FxSet<String>) {
        match e {
            Expr::Ref(_, x) | Expr::RawRef(_, x) => {
                if let Some(n) = root(x) {
                    out.insert(n);
                }
            }
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) | Expr::While(_, _, b) | Expr::For(_, _, _, b) | Expr::If(_, b, _) => ref_lets(b, out),
            // (`match x { ref mut y => .. }`, `if let Some(ref mut y) = x`: the same)
            Expr::Match(x, arms) if arms.iter().any(|a| borrowck::pat_binds_ref_mut(&a.pat)) => {
                if let Some(n) = root(x) {
                    out.insert(n);
                }
            }
            Expr::Let(pat, x) if borrowck::pat_binds_ref_mut(pat) => {
                if let Some(n) = root(x) {
                    out.insert(n);
                }
            }
            // (`x.inc()` with `fn inc(&mut self)` of a number: x is borrowed mutably)
            Expr::MethodCall(r, m, ..) if m == "borrow_mut" || !mm.is_empty() && mm.contains(m.as_str()) => {
                if let Some(n) = root(r) {
                    out.insert(n);
                }
            }
            // (`x %= &b` with the program's `impl RemAssign<&BigUint> for u32`: its `rem_assign(&mut self, ..)`, as
            // compound assignment lowers it)
            Expr::AssignOp(op, r, ..) if !mm.is_empty() => {
                let m = match op.as_str() {
                    "+" => "add_assign",
                    "-" => "sub_assign",
                    "*" => "mul_assign",
                    "/" => "div_assign",
                    "%" => "rem_assign",
                    "&" => "bitand_assign",
                    "|" => "bitor_assign",
                    "^" => "bitxor_assign",
                    "<<" => "shl_assign",
                    ">>" => "shr_assign",
                    _ => "",
                };
                if mm.contains(m) && let Some(n) = root(r) {
                    out.insert(n);
                }
            }
            Expr::Macro(p, g, span) => {
                let name = p.segs.last().map(|s| s.name.as_str()).unwrap_or("");
                if name == "asm" {
                    if let Some(src) = crate::ast_closure::asm_rust(g)
                        && let Ok(e) = crate::parse::parse_expr_at(&src, span.at)
                    {
                        visit(&e, out, mm);
                        return;
                    }
                    if let Some((effect, operands)) = p5_loops_macros::parse_asm(g, span.at) {
                        for operand in &operands {
                            visit(&operand.value, out, mm);
                            if let Some(place) = &operand.split {
                                if let Some(name) = root(place) { out.insert(name); }
                                visit(place, out, mm);
                            }
                        }
                        if let p5_loops_macros::AsmEffect::AccumulatorCall { .. } = &effect
                            && let Some(name) = root(&operands[1].value)
                        {
                            out.insert(name);
                        }
                        if let p5_loops_macros::AsmEffect::X86Transfer { transfer, .. } = &effect
                            && transfer.has_output() && let Some(name) = root(&operands[1].value)
                        {
                            out.insert(name);
                        }
                        if let p5_loops_macros::AsmEffect::LinuxSyscall { registers, output: Some(output) } = effect {
                            let place = match &output {
                                p5_loops_macros::SyscallOutput::Split(place) => &**place,
                                p5_loops_macros::SyscallOutput::Tied => {
                                    let register = registers.iter().position(|&register| register == 0).expect("syscall rax");
                                    &operands[register].value
                                }
                            };
                            if let Some(name) = root(place) {
                                out.insert(name);
                            }
                            visit(place, out, mm);
                        }
                    }
                    return;
                }
                if matches!(name, "addr_of" | "addr_of_mut") {
                    if let Some(es) = crate::ast_closure::macro_args(g) {
                        if let Some(n) = es.first().and_then(root) {
                            out.insert(n);
                        }
                    }
                }
                if matches!(name, "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne") {
                    if let Some(es) = crate::ast_closure::macro_args(g) {
                        for e in es.iter().take(2) {
                            if let Some(n) = root(e) {
                                out.insert(n);
                            }
                        }
                    }
                }
                let es = crate::ast_closure::macro_exprs(g);
                if es.is_empty() {
                    if let Some(es) = crate::ast_closure::macro_args(g) {
                        // (a formatting macro's `&x` is read for its value; another's takes x's address (`vec![&mut x]`),
                        // and so does a formatting macro's `&mut x`, which `println!("{}", &mut x)` lowers as a borrow)
                        let fmt = matches!(name, "println" | "print" | "eprintln" | "eprint" | "format" | "format_args" | "write" | "writeln" | "panic" | "assert" | "debug_assert" | "unreachable" | "todo" | "unimplemented");
                        for e in &es {
                            match e {
                                Expr::Ref(false, x) if fmt => visit(x, out, mm),
                                Expr::Path(..) | Expr::Lit(_, _) => {}
                                e => visit(e, out, mm),
                            }
                        }
                    }
                }
                for e in &es {
                    visit(e, out, mm);
                }
                return;
            }
            _ => {}
        }
        crate::ast_closure::each_child_pub(e, &mut |c| visit(c, out, mm));
    }
    let mut out = HashSet::default();
    ref_lets(b, &mut out);
    crate::ast_closure::block_exprs(b, &mut |e| visit(e, &mut out, mut_methods));
    out
}

/// エラーの場所にする位置: メソッド呼び出しはメソッド名 (rustc・syn 版と同じ)、ほかは式の先頭
pub fn err_pos(e: &Expr) -> Sp {
    match e {
        // (one the lowering made has no position: its receiver's)
        Expr::MethodCall(r, _, _, _, s) | Expr::Field(r, _, s) if s.at.line == 0 => expr_start(r),
        Expr::MethodCall(_, _, _, _, s) | Expr::Field(_, _, s) => s.at,
        e => expr_start(e),
    }
}

/// Where rustc points when a branch's value does not have the type of the branches before it (`if`/`else`, `match`
/// arms): a block's tail, the last statement of a block without one (whose `;` made the block `()`), or the
/// expression itself. SP falls back to the caller's position if no branch position is available.
pub fn branch_pos(e: &Expr) -> Sp {
    match e {
        Expr::Block(_, _, b) => block_end_pos(b),
        e => expr_start(e),
    }
}

/// Where rustc points when a value has not the type its place wants (a `let`'s annotation, a parameter): a block's
/// tail expression, or the block itself when it has none (SP: the caller's position, its statement), or the expression
pub fn value_pos(e: &Expr) -> Sp {
    match e {
        Expr::Block(_, false, b) => match b.stmts.last() {
            Some(Stmt::Expr(t, false)) => value_pos(t),
            _ => SP,
        },
        // (a `loop`'s value is its `break`'s, `let _: i32 = loop { break };`)
        Expr::Loop(..) => loop_break_pos(e),
        e => expr_start(e),
    }
}

/// Where the value of an expression comes from, as rustc blames a mismatch: a `match`'s first arm that does not
/// diverge (`None => ()` beside `Some(v) => { return v; }`), a block's tail, the expression itself; SP if unknown
pub fn value_origin(e: &Expr) -> Sp {
    match e {
        Expr::Match(_, arms) if !arms.is_empty() => match arms.iter().find(|a| !diverges(&a.body)) {
            Some(a) => match value_origin(&a.body) {
                p if p.line != 0 => p,
                _ => a.pos,
            },
            None => SP,
        },
        Expr::Block(_, false, b) => match b.stmts.last() {
            Some(Stmt::Expr(t, false)) => value_origin(t),
            _ => SP,
        },
        e => expr_start(e),
    }
}

/// Where rustc points when a block-like statement without `;` is not `()`: the tail of the first branch that is a
/// block with a value (rustc checks a branch's block against the `()` its statement must be), SP for the statement
/// itself (`match 3 { 4 => 1, _ => 2 }`)
pub fn unit_stmt_pos(e: &Expr) -> Sp {
    fn tail(b: &crate::parse::Block) -> Sp {
        match b.stmts.last() {
            Some(Stmt::Expr(t, false)) if !matches!(t, Expr::Tuple(xs) if xs.is_empty()) && !diverges(t) => match unit_stmt_pos(t) {
                p if p.line != 0 => p,
                _ => expr_start(t),
            },
            _ => SP,
        }
    }
    match e {
        Expr::Block(_, _, b) => tail(b),
        Expr::If(_, b, els) => match tail(b) {
            p if p.line != 0 => p,
            _ => els.as_deref().map_or(SP, unit_stmt_pos),
        },
        Expr::Match(_, arms) => arms.iter().find_map(|a| match &a.body {
            Expr::Macro(..) if arms.len() == 1 => Some(expr_start(&a.body)),
            Expr::Block(_, _, b) => Some(tail(b)).filter(|p| p.line != 0),
            _ => None,
        }).unwrap_or(SP),
        _ => SP,
    }
}

/// A `return` / `break` / `continue` / `panic!`-like macro, or a block whose last statement is one
fn diverges(e: &Expr) -> bool {
    match e {
        Expr::Return(..) | Expr::Break(..) | Expr::Continue(..) => true,
        Expr::Macro(p, _, _) => p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "panic" | "unreachable" | "todo" | "unimplemented")),
        Expr::Block(_, _, b) => match b.stmts.last() {
            Some(Stmt::Expr(x, _)) => diverges(x),
            _ => false,
        },
        _ => false,
    }
}

/// A `loop`'s value is its `break`s': where the first one without a value is (not one of a loop or closure inside it;
/// of a labeled loop, also a `break 'a` to its label)
pub fn loop_break_pos(e: &Expr) -> Sp {
    fn in_block(b: &crate::parse::Block, l: Option<&str>) -> Sp {
        b.stmts.iter().map(|s| match s {
            Stmt::Expr(x, _) => find(x, l),
            _ => SP,
        }).find(|p| p.line != 0).unwrap_or(SP)
    }
    fn find(e: &Expr, l: Option<&str>) -> Sp {
        match e {
            Expr::Break(None, None, p) => *p,
            Expr::Break(Some(b), None, p) if Some(b.as_str()) == l => *p,
            Expr::Block(_, _, b) => in_block(b, l),
            Expr::If(_, b, els) => match in_block(b, l) {
                p if p.line != 0 => p,
                _ => els.as_deref().map_or(SP, |x| find(x, l)),
            },
            Expr::Match(_, arms) => arms.iter().map(|a| find(&a.body, l)).find(|p| p.line != 0).unwrap_or(SP),
            _ => SP,
        }
    }
    match e {
        Expr::Loop(l, b) => in_block(b, l.as_deref()),
        _ => SP,
    }
}

/// [`branch_pos`] of a block
pub fn block_end_pos(b: &crate::parse::Block) -> Sp {
    match b.stmts.last() {
        Some(Stmt::Expr(e, false)) => branch_pos(e),
        Some(Stmt::Expr(e, true)) => expr_start(e),
        Some(Stmt::Let(.., p)) => *p,
        None => b.spos.get(0).unwrap_or(SP),
        _ => SP,
    }
}

/// 式の先頭のソース上の位置 (syn の `e.span()` の始まり)。位置を持つ式か、その一番左の子から。分からなければ SP
pub fn expr_start(e: &Expr) -> Sp {
    match e {
        // (one the lowering made has no position (`&v[..]` for `&*v`): that of its first operand)
        Expr::Unary(_, x, s) | Expr::Binary(_, x, _, s) | Expr::AssignOp(_, x, _, s) | Expr::MethodCall(x, _, _, _, s) | Expr::Index(x, _, s) if s.start.line == 0 => expr_start(x),
        Expr::Unary(_, _, s) | Expr::Binary(_, _, _, s) | Expr::AssignOp(_, _, _, s) | Expr::MethodCall(_, _, _, _, s) | Expr::Index(_, _, s) | Expr::Macro(_, _, s) => s.start,
        Expr::Field(_, _, s) => s.start,
        Expr::Call(x, _) | Expr::Cast(x, _) | Expr::Try(x) | Expr::Paren(x) | Expr::Assign(x, _, _) => expr_start(x),
        Expr::Range(Some(x), _, _) => expr_start(x),
        Expr::Path(_, p) | Expr::Struct(p, _, _) => p.pos,
        Expr::Lit(_, p) => *p,
        Expr::Closure(.., p) => *p,
        // (no position of their own: that of their first part, usually on the same line)
        Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::Repeat(x, _) | Expr::Let(_, x) | Expr::Match(x, _) | Expr::If(x, _, _) => expr_start(x),
        Expr::While(_, x, _) | Expr::For(_, _, x, _) | Expr::Return(Some(x), _) | Expr::Break(_, Some(x), _) => expr_start(x),
        // (`break` / `continue` / `break 'a`: the keyword, or the label when there is one)
        Expr::Break(_, None, p) | Expr::Continue(_, p) => *p,
        Expr::Array(es) | Expr::Tuple(es) => es.first().map_or(SP, expr_start),
        _ => SP,
    }
}

/// A message of what zustc does not support (not an error rustc reports)
pub fn unsupported(m: &str) -> bool {
    m.contains("not supported") || m.contains("unsupported") || m.starts_with("array length must be a literal or a const")
}

/// メッセージが `行:桁: ` で始まるか
pub fn has_loc(m: &str) -> bool {
    // (数字の並び `:` 数字の並び `:` で始まる)
    let b = m.as_bytes();
    let mut i = 0;
    for _ in 0..2 {
        let st = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == st || i >= b.len() || b[i] != b':' {
            return false;
        }
        i += 1;
    }
    true
}

/// 1 つの名前だけのパス (`x`)
/// `mut x` (for the borrow checker)
pub fn pat_mut(p: &Pat) -> Option<bool> {
    match p {
        Pat::Ident(false, m, _, None) => Some(*m),
        _ => None,
    }
}

/// For an unresolved deferred binding, follow assignments between untyped
/// locals. A cycle containing a Box constructor would require T = Box<T>.
/// Keep the first equality's span, where the types were constrained.
#[cold]
fn recursive_box_assignment<'a>(name: &'a str, statements: &'a [Stmt]) -> Option<Sp> {
    fn local(e: &Expr) -> Option<&str> {
        let Expr::Path(None, p) = strip_paren(e) else { return None };
        ident_of(p)
    }
    let mut locals = vec![name];
    let mut aliases = vec![name];
    let mut first = None;
    for stmt in statements {
        match stmt {
            Stmt::Let(Pat::Ident(false, _, n, None), None, None, None, _) if !locals.contains(&n.as_str()) => locals.push(n),
            Stmt::Let(..) => break,
            Stmt::Expr(Expr::Assign(lhs, rhs, _), _) => {
                let left = local(lhs)?;
                let boxed = p2_call::is_box_new(rhs);
                let right = if boxed {
                    let Expr::Call(_, args) = strip_paren(rhs) else { return None };
                    let [inner] = args.as_slice() else { return None };
                    local(inner)?
                } else { local(rhs)? };
                if !locals.contains(&left) || !locals.contains(&right) { return None; }
                if boxed {
                    return (aliases.contains(&left) && aliases.contains(&right)).then(|| first.unwrap_or_else(|| expr_start(lhs)));
                }
                if aliases.contains(&left) != aliases.contains(&right) {
                    aliases.push(if aliases.contains(&left) { right } else { left });
                    first.get_or_insert_with(|| expr_start(lhs));
                }
            }
            Stmt::Expr(Expr::Loop(_, block) | Expr::Block(_, _, block), _) => {
                if let Some(at) = recursive_box_assignment(name, &block.stmts) { return Some(at); }
            }
            _ => {}
        }
    }
    None
}


pub fn ident_of(p: &Path) -> Option<&str> {
    if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() && p.segs[0].fn_args.is_none() {
        Some(&p.segs[0].name)
    } else {
        None
    }
}

/// パスが 1 つの名前 n か (`p.path.is_ident(n)`)
pub fn is_ident(p: &Path, n: &str) -> bool {
    ident_of(p) == Some(n)
}

/// A `&mut T` wanted of a reference to a reference with a shared one on the way (`&mut &T`, `&&mut T`): the deref
/// coercion would borrow mutably through a `&`, rustc's E0596 where the value is coerced
pub(crate) fn mut_through_shared(t: Ty, want: Ty) -> bool {
    let Ty::Ref(true, w) = want else { return false };
    let (mut cur, mut shared) = (t, false);
    for depth in 0..8 {
        let Ty::Ref(m, inner) = cur else { return false };
        shared |= !m;
        if depth >= 1 && *inner == *w {
            return shared;
        }
        cur = *inner;
    }
    false
}

pub(crate) const MUT_THROUGH_SHARED: &str = "cannot borrow data in a `&` reference as mutable (E0596)";

/// 名前だけのパス
pub fn path_of(n: &str) -> Path {
    Path { call_origin: None, global: false, segs: vec![crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() }], pos: Default::default() }
}

/// 名前だけのパスの式 (`x`)
pub fn path_expr(n: &str) -> Expr {
    Expr::Path(None, path_of(n))
}

/// `Vec::from(x)` (the code generator's own, vec_from_call): an array of values that need drop, moved into a Vec,
/// whose into_iter yields them by value (std's `array::IntoIter`, which the prelude does not have)
pub fn vec_from(x: Expr) -> Expr {
    let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
    let p = Path { call_origin: None, global: false, segs: vec![seg("Vec"), seg("from")], pos: Default::default() };
    Expr::Call(Box::new(Expr::Path(None, p)), vec![x])
}

/// メソッド呼び出しの式を作る
pub fn mcall(recv: Expr, name: &str, args: Vec<Expr>) -> Expr {
    Expr::MethodCall(Box::new(recv), name.to_string(), vec![], args, crate::parse::Span::default())
}

/// 添字の検査を覚えるときの長さ
#[derive(Clone, Copy, PartialEq)]
pub enum LenKey {
    Const(i64),
    Val(Value),
}

/// 式の評価結果。Unit / Never のとき値は None。struct のときはアドレス。
pub type V = (Option<Value>, Ty);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Loc {
    Var(Variable),
    Slot(StackSlot),
    Ptr(Value),
    /// (番号は借用検査が変数を見分けるため)
    Zst(u32),
    /// The unvisited range of a by-value `for` loop, owned by its scope.
    ForTail(StackSlot),
}

const FOR_TAIL_START: i32 = 8;
const FOR_TAIL_END: i32 = 16;
const FOR_TAIL_ALLOCATION: i32 = 24;
const FOR_TAIL_CAPACITY: i32 = 32;

#[derive(Clone, Copy)]
pub enum Place {
    Var(Variable, Ty),
    Mem(Value, i32, Ty),
    Zst(Ty),
}

impl Place {
    pub fn ty(&self) -> Ty {
        match *self {
            Place::Var(_, t) | Place::Mem(_, _, t) | Place::Zst(t) => t,
        }
    }
}

pub struct Loop {
    pub cont: Block,
    pub brk: Block,
    pub breaks: usize,
    pub label: Option<String>,
    pub val: Option<Ty>,
    pub is_block: bool,
    pub depth: usize,
    pub temps: usize,
    pub borrow_temps: usize,
    /// a `while` / `for` loop (and a while's condition): the kind it names in E0571, for a `break` with a value
    /// (None: a `loop` or a labeled block, which `break v` may leave)
    pub no_value: Option<&'static str>,
    /// the type a `loop` or a labeled block is expected to have, which a `break v` before the first one that gives
    /// the type is checked against, as a match's arms are: `loop { break Some(Cow::Owned(p)); }` as the
    /// `Option<Cow<Path>>` a fn returns (proptest)
    pub exp: Option<Ty>,
}

/// What a pattern moved out of a place (pat_parts): the parts (offset, type), and the variants (offset, enum,
/// variant) its enum patterns matched
pub type PatParts = (Vec<(i32, Ty)>, Vec<(i32, u32, usize)>);

#[derive(Clone, Copy)]
pub struct Owned {
    pub loc: Loc,
    pub ty: Ty,
    pub flag: StackSlot,
    pub depth: usize,
    /// the offset of the part of loc this owns (a part of a local partly moved out of, split_moved), else 0
    pub off: i32,
    /// Whether a let initializer can extend this temporary into its block.
    pub extendable: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BindMode {
    /// 値として束縛 (struct / enum はコピー)
    Move,
    /// 参照を match したときのデフォルト束縛モード: フィールドへの参照として束縛
    Ref(bool),
}

/// How a binding of a pattern binds, for the check of `x @ sub` (at_conflict)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AtBind {
    /// by value, of a type that is not `Copy`
    Move,
    /// by value, of a `Copy` type
    Copy,
    /// by reference (`ref`, `ref mut`, or the default binding mode): whether `mut`
    Ref(bool),
}

/// The prelude methods whose panics report where they were called (std's `#[track_caller]` ones): a call to one
/// stores its location in `__EXR_CALLER`
pub(crate) fn caller_loc_fn(prog: &Program, id: u32) -> bool {
    matches!(
        prog.names.get(id as usize).map(|n| n.as_str()),
        Some(
            "Option::unwrap" | "Option::expect" | "Result::unwrap" | "Result::expect" | "Result::unwrap_err" | "Result::expect_err"
                | "RefCell::borrow" | "RefCell::borrow_mut"
        )
    ) && prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i >= prog.prelude_from)
}

/// Where a call that stores its location for the callee's panics is (Cx::caller_locs)
#[derive(Clone, Copy)]
pub enum CallAt {
    /// line << 16 | column, stored already before the receiver and the arguments
    Loc(i64),
    /// the position, its location computed only for a call that stores it (one to a `#[track_caller]` fn: a fn's
    /// code depends on the lines only where it stores one)
    Pos(Sp),
    /// in a `#[track_caller]` fn: where that fn was called from (Cx::caller_in)
    CallerIn,
}

pub struct Cx<'p> {
    pub b: FunctionBuilder,
    /// 借用検査の記録
    pub bk: borrowck::Bk,
    /// Region checking against the signature
    pub rg: regionck::Rg,
    pub prog: &'p Program,
    pub scopes: Vec<Vec<(String, Loc, Ty)>>,
    pub loops: Vec<Loop>,
    /// The hint of a `loop` or labeled block that is an unannotated `let`'s initializer (Bk::exp_hint), by the loop's
    /// exit block, for the value of each `break` until one gives the type the values are coerced to
    /// (`loop { break Some(v); }` moves v; after a `break Some(w)`, `break Some(v)` reborrows). Not in Loop: its size
    /// is that of the allocation of every fn's loops
    pub loop_hints: Vec<(Block, Option<Ty>)>,
    /// The if-expression directly supplying a break value and the
    /// destination loop. A nested break may determine its type.
    pub break_if: (usize, usize),
    pub pending_label: Option<String>,
    pub ret: Ty,
    pub is_main: bool,
    pub user_code: bool,
    /// Cast lint levels of the item whose expressions are being lowered.
    pub cast_lints: (bool, bool),
    check_unsized_assoc_locals: bool,
    /// The text of the last integer literal reported where a float was expected (its address: the operator around
    /// it reports rustc's E0277 instead)
    pub int_as_float: usize,
    /// > 0 inside `unsafe { }`, an `unsafe fn`, or code not checked for E0133 (the prelude)
    pub unsafe_ok: u32,
    const_fn: bool,
    const_initializer: bool,
    /// Lowering the arguments of a path call to a generic trait's impl method (`ToolA::from(&buf)`): the impl is
    /// chosen by the argument's own type, so a `&PathBuf` is not coerced to the `&Path` (`&str`) of one of them
    pub trait_pick: bool,
    /// > 0 under `&raw const` / `&raw mut` / `addr_of!` (a raw reference to a `static mut` is safe)
    pub raw_ref: u32,
    pub overflow_checks: bool,
    pub traps: Vec<(u32, u32)>,
    pub origin: ItemOrigin,
    /// `let f1 = f;` with f a generic fn: f1 stands for the path f (each call picks its own instance)
    pub fn_aliases: Vec<(String, &'static Expr)>,
    /// the index of the statement being compiled in the innermost block, for errors that carry no position of their own
    pub stmt_i: usize,
    pub loc_used: bool,
    /// The origin's line base of the places in the trap table (trap_site), where every one is of one origin; a place
    /// of another sets loc_used
    pub loc_trap: Option<u32>,
    pub index_panic_block: Option<Block>,
    pub caller_loc: bool,
    /// The method calls being lowered that store their location for a panic in the callee (`unwrap`, a RefCell's
    /// `borrow`), or that may reach a user `#[track_caller]` fn: (the fn's name, where the call is, only for a user
    /// `#[track_caller]` callee)
    pub caller_locs: Vec<(String, CallAt, bool)>,
    /// A user `#[track_caller]` fn's: `__EXR_CALLER` and `__EXR_CALLER_TAB` as they were on entry (where the fn was
    /// called), stored back before
    /// its panics and before the calls to the track_caller fns it makes (CallAt::CallerIn in caller_locs)
    pub caller_in: Option<(Value, Value)>,
    /// The method call being lowered, when the program declares traits in fns' bodies (Program::body_traits)
    pub method_at: Sp,
    /// The incoming panic location in a tracked function in a program with a custom panic handler.
    custom_panic_caller: Option<(Value, Sp)>,
    pub self_sid: Option<u32>,
    pub sret: Option<Value>,
    c_scalar_return: Option<Type>,
    /// 呼び出しの戻り値を書かせた一時領域 (まだ誰も使っていない): 値渡し・let ではコピーせずにそのまま使う
    pub fresh: crate::fxhash::FxMap<u32, StackSlot>,
    /// The operands (by address) whose values are copied as they are read (held.rs)
    pub(crate) held: Vec<usize>,
    /// The type parameters' placeholders have only the bounds written on them: the fn has no where clause but on its
    /// type parameters (which their placeholders' bounds hold), it is no method (whose impl's where clauses may bound
    /// them) where either writes one, and it is no closure's body. Then a goal of a trait of the program's on them is proved by those bounds alone
    /// (holds_rigid): `Wrapper<P>` with `impl<P: Process> Wrap for Wrapper<P>` is no `dyn Wrap` for `P` unbounded
    pub env_rigid: bool,
    /// env_rigid, or the fn's other where clauses (an impl's or a trait's on its methods too) bound projections of
    /// its type parameters alone, with no binding (`where I::Item: Eq + Debug`): no type is a closed projection by them
    /// (rigid_associated_mismatch)
    pub projections_rigid: bool,
    /// How many named constants' values the fn's code is evaluating now (const_value_in): their code is their own
    /// item's, not the root fn's (a trait's default `const SHIFT: usize = Self::Prev::SHIFT;` read from an inherent
    /// impl's method)
    pub const_depth: u32,
    /// A concrete instance of a generic fn (not its placeholder instance): what only the generic body decides (rustc
    /// checks that alone) is left to the placeholder instance, zustc check's last round
    pub concrete_generic_inst: bool,
    /// The traits a where clause of the fn bounds `Self` by (`where Self: Contains<T>`), by their last segment
    pub self_where_traits: Vec<String>,
    /// 戻り値になる呼び出しの式 (関数の末尾・return の式): その呼び出しには sret の場所に直接書かせる
    pub ret_call: Option<usize>,
    /// call_fn の入口で取る: この呼び出しの戻り値を書く先
    pub dst_hint: Option<Value>,
    /// The unsized type a path call's value is coerced to (`Box::new(iter::empty())` where a `Box<dyn Iterator<Item =
    /// u8>>` is expected, or `Box::new(NoDrop::new(iter::empty()))` where `Box<NoDrop<dyn IterTrait<'a, T>>>` is (syn's
    /// punctuated.rs)): its trait object's bindings solve the callee's type parameters the arguments do not. Taken at
    /// call_fn's entry
    pub unsize_to: Option<Ty>,
    /// `Ok::<_, ()>(x)`: the turbofish's type arguments (None for `_`), for the next adt_value
    pub adt_targs: Option<Vec<Option<Ty>>>,
    /// The `Err(..)` operand of a `?` being built: an output type nothing decides is `()`, see try_fallback_hint
    pub try_ok_fallback: bool,
    /// The first `match` of the body whose arms are not exhaustive (E0004, at its scrutinee): reported once the
    /// body's type check is through, as rustc checks patterns only of a body without type errors (an arm's
    /// `let v: &bool = &42;` is E0308, not the E0004 of the match before it)
    pub non_exhaustive_match: Option<String>,
    /// The first read of a union field outside `unsafe` (E0133): reported once the body's type check is through, as
    /// rustc's unsafety check runs only on a body without type errors (`u.c` of a private field is E0616)
    pub pending_unsafe: Option<String>,
    /// an ambiguity the type inference of a closure's body found where the closure's result was open (E0283 of a
    /// sum's S: `sort_by_key(|v| v.iter().sum())` on an array), reported as the fn's own (TextTypes::ambiguity)
    pub pending_ambiguity: Option<String>,
    /// The type inference's type of a generic method call nothing expects a type of (callee, type): resolve_call's
    /// hint for the parameters only its result names, when the call has no expected type
    pub peek_ret: Option<(u32, Ty)>,
    /// Expected result of a particular Option::map expression used as an as_ref receiver.
    pub(crate) option_map_hint: Option<(usize, Ty)>,
    /// The method call being lowered, where nothing expects its result (its address; 0 for none): the next call with a
    /// receiver takes it (Cx::method_peek_hint)
    pub peek_m: usize,
    pub frefs: HashMap<u32, FuncRef>,
    pub lets: crate::ast_infer::LetTypes,
    /// The keys of lets that a call's lowering gave to the copies it made of its arguments (`it.chain(Some(4))`'s, in
    /// call_fn_inner): removed once the call is lowered (call_fn_mode). The copies are freed then, and another
    /// expression made later may take one's address, whose type the entry would be
    pub(crate) temp_lets: Vec<usize>,
    pub addr_taken: HashSet<String>,
    pub env: TyEnv,
    pub insts: &'p Mutex<Insts>,
    pub requested: Vec<u32>,
    pub datas: Vec<Vec<u8>>,
    // Number of anonymous data entries indexed and first possible
    // match per hash. Most functions never need an index.
    data_starts: Option<Box<(usize, HashMap<u64, usize>)>>,
    /// Blob::data_relocs
    pub data_relocs: Vec<(u32, u32, u32)>,
    /// Blob::data_syms
    pub data_syms: Vec<(u32, u32, DataSym)>,
    pub vtables: Vec<Vec<u32>>,
    pub cmp_depth: u32,
    pub caps: Vec<(String, Ty, bool, u32)>,
    /// A closure's body that owns its environment (the instance an `FnOnce` call by value runs): the captures held
    /// by value are its locals, each with its drop flag
    pub once_env: bool,
    pub async_move_future: Option<Sp>,
    /// A closure's body: the variables it reads only by `let _ = place;`, which it does not capture
    pub fake_reads: Vec<String>,
    /// The body being lowered is a closure's (its parameters may be of inferred types: an opaque type's values)
    pub closure_body: bool,
    pub borrowing_closure: Option<u32>,
    pub root: u32,
    instance: u32,
    edition: u16,
    /// The fn's parameters declared as one of its type parameters (`x: T` / `x: &T`): (name, type parameter)
    pub generic_args: Vec<(String, String)>,
    /// The fn's parameters (`self` too) with their types as its generic signature has them (`n: N` → Param), when the
    /// program has impls whose methods a call on a reference dispatches to (Program::ref_dispatch, #144); else empty
    pub gen_params: Vec<(String, Ty)>,
    /// The `let` bindings of such a fn whose initializer (or annotation) has a type gen_ty reads: by the binding's
    /// place, that type (`let b = buf;` of `buf: B` is a B)
    pub gen_lets: Vec<(Loc, Ty)>,
    /// The `let` being lowered and the scope it binds in, with that type: bind takes it
    pub gen_pending: Option<(String, usize, Ty)>,
    /// The `let` bindings, by place, of values that are no type parameter's in the generic body (`let s = W(x);`):
    /// bound_method_call's by_type does not take a bound's method for them (never_param)
    pub not_param_lets: Vec<Loc>,
    /// The `let` being lowered and the scope it binds in, whose value is such: bind takes it
    pub not_param_pending: Option<(String, usize)>,
    /// The `let` bindings of iterators whose items the generic body writes (`let mut it = i.peekable();` of `i: I` with
    /// `I: Iterator`: `I::Item`), by place: gen_iter_item
    pub gen_iter_lets: Vec<(Loc, (Ty, bool))>,
    /// The `let` being lowered and the scope it binds in, with that item: bind takes it
    pub gen_iter_pending: Option<(String, usize, (Ty, bool))>,
    /// クロージャ式 (Debug の文字列) → 番号
    pub closure_ix: HashMap<String, u32>,
    /// `a::M::m(&x)` rewritten as `x.m()`: the kept method call (by address) -> the trait it named, so the call takes
    /// that trait's impl, whatever traits are in scope
    pub explicit_traits: HashMap<usize, String>,
    /// while a method call that named its trait is being resolved: (the method, the trait)
    pub explicit_trait: Option<(String, String)>,
    /// the method Program::own_call_probe found for the call being lowered, by its receiver's address: the lookup's, once
    /// it is at the method's type
    pub probe_pick: Option<(usize, u32)>,
    /// an overload already chosen (`X::__ref_eq#1`, PartialEq's among a reference's `eq`s): pick_overload keeps it once
    pub keep_overload: std::cell::Cell<Option<u32>>,
    /// The input and result types a closure-trait bound gives the argument being lowered (`F: FnMut(String) -> P` of
    /// `.map(P::from)`): of an overloaded fn passed by its path, the one they fit
    pub fn_value_bound: Option<(Vec<Ty>, Ty)>,
    pub closure_hint: Option<(Vec<Ty>, Option<Ty>)>,
    /// The type a raw pointer's `cast()` with no turbofish is expected to give (`Box::from_raw(p.cast())` where a
    /// `Box<[T; N]>` is returned), for when the type inference recorded none: taken by ptr_method
    pub cast_expected: Option<Ty>,
    /// The bound the closure being passed is checked against (`FnOnce(&u32) -> &u32`), with the callee's lifetimes and
    /// type parameters (regionck)
    pub closure_bound: Option<Box<(String, Vec<String>, Vec<String>)>>,
    /// The closure being passed goes to a function of the prelude (whose bounds write no lifetimes)
    pub closure_prelude: bool,
    /// The closure being lowered is passed where a bound wants `Fn`: it may not mutate what it captures
    pub closure_fn_only: bool,
    /// The closure being lowered has its parameters' types from an `AsyncFn(..)` bound (closure_hint): one it writes
    /// with another type is E0631, as for a closure-trait bound's
    pub closure_async_hint: bool,
    /// >0 while lowering match arms / array or vec! elements whose fn-pointer type came from closures_lub: a closure
    /// local there is coerced to its fn pointer (nowhere else: calling a closure local must not become a fn pointer)
    pub lub_fnptr: u32,
    /// Closures made where nothing was expected (their kind, signature: from the body), by their definition: the
    /// parameters with no type written that are references (one region each, not higher-ranked)
    pub hr_lost: Vec<(u32, Vec<usize>)>,
    /// Closures seen in this body that return an async block with no
    /// suspension points. The erased future alone loses that fact.
    pub nonsuspending_closures: Vec<u32>,
    /// The closures made with a parameter annotated with a lifetime (`|_: &'static u32| {}`), by struct: their
    /// expressions, for a cast of a local holding one to a fn pointer type (rg_closure_fnptr)
    pub clo_ann: Vec<(u32, Expr)>,
    /// Of those, the ones whose body is one of their parameters (`|y| y`): that parameter's type argument
    pub clo_ret_param: Vec<(u32, usize)>,
    /// A closure's parameters its result is made of, as its body is written (borrowck::closure_ret_params): a call's
    /// result holds what those arguments borrow
    pub clo_ret_from: Vec<(u32, Vec<usize>)>,
    /// The closures whose result is made of none of their captures, as the body is written
    /// (borrowck::closure_value_uses): a call's result holds nothing the closure borrows
    pub clo_ret_no_caps: Vec<u32>,
    /// Closure base types returning an opaque value from a call in this body.
    pub opaque_closure_returns: Vec<u32>,
    /// Whether no `poll` method of the program has a result that borrows its context argument (Cx::polls_keep_context_apart)
    pub poll_cx_apart: Option<bool>,
    pub seg_self: Option<Ty>,
    /// The trait's type arguments a qualified path writes (`<S as Get<u8>>::get`: `u8`), for a trait's method
    pub seg_targs: Option<Vec<Ty>>,
    pub loop_bounds: Vec<(Loc, u64)>,
    pub pending_bound: Option<u64>,
    pub pending_pair: Option<(Value, Option<Value>, Ty)>,
    pub checked: (Option<Block>, Vec<(Value, LenKey)>),
    pub hoisted: Vec<(String, Value, Value, Ty, Option<(Value, Value, Value)>)>,
    pub in_fmt_args: u32,
    pub late_flags: Vec<StackSlot>,
    pub part_cleanups: Vec<(StackSlot, StackSlot)>,
    /// The caller's cleanup list when a native panic boundary is available.
    pub cleanup_head: Option<Value>,
    /// The parts of locals partly moved out of (split_moved): (the local's flag, offset, type, the part's flag)
    pub parts: Vec<(StackSlot, i32, Ty, StackSlot)>,
    /// What patterns bound by value that needs dropping: (the base address of the place, its offset, type). A release
    /// after a pattern reads the entries its pattern added (pat_parts)
    pub pat_moved: Vec<(Option<Value>, i32, Ty)>,
    /// The enum variants patterns matched: (the base address of the enum's place, its offset, the enum, the variant)
    pub pat_vars: Vec<(Option<Value>, i32, u32, usize)>,
    /// A match whose or-pattern arms match_ made one arm per alternative (by the match's address): each arm's
    /// original arm (u32::MAX for one not split), whose alternatives bind each name in one type (E0308)
    pub or_groups: crate::fxhash::FxMap<usize, Vec<u32>>,
    /// The parts (offset in the place released, type) that the pattern of the next release moved out of, and the
    /// variants (offset, enum, variant) it matched on the way
    pub rel_parts: Option<PatParts>,
    /// The next indexable owns a new value it indexes (an index expression's place, `[A(1)][0]`)
    pub index_owns: bool,
    /// The index expression being read by value (its address; 0: none): a program's `Index` / `IndexMut` there calls
    /// `index`, as rustc does for a read; any other place of it (a write, `&mut`, a `&mut self` receiver) `index_mut`
    pub index_read: usize,
    /// The next scrutinee is placed mutable: a pattern binds by `ref mut` (scrut_place)
    pub scrut_mut: bool,
    /// The initializer of the `let` with a type annotation being typed, by address (0 if none): the type it is
    /// expected to have is written, not what inference found
    pub ann_init: usize,
    /// The first argument (by address) of the call that is the initializer of the `let` with no type annotation (or
    /// `_`) being typed (0 if none): the type the call is expected to have is what inference found for the binding,
    /// which its arguments decided, not an expectation
    pub hint_args: usize,
    /// The variants (offset in the local, enum, variant) of the split under way (split_moved)
    pub part_vars: Vec<(i32, u32, usize)>,
    /// Locals (their drop flags) that a match left known to be one variant (enum, variant): every arm that went on
    /// matched it. Until the local is assigned or borrowed `&mut`, rustc takes another variant's fields for
    /// uninitialized, and a partial move out of one leaves the rest undropped (known_variant)
    pub known_var: Vec<(StackSlot, u32, usize)>,
    pub owned: Vec<Owned>,
    pub temps: Vec<Owned>,
    /// Macro expressions whose formatting buffer is owned by a surrounding let initializer.
    format_args_scopes: Vec<(usize, usize, Option<u32>)>,
    /// Address of the lowered formatting expression and scope of its String.
    format_args_backing: Option<(usize, usize)>,
    pub owned_binds: usize,
    /// Drop slot just before the next binding of a destructured parameter.
    parameter_owner: Option<StackSlot>,
    /// The bindings the subpattern of each `x @ sub` being bound makes, innermost last: by move (not `Copy`), by copy,
    /// or by reference (whether `mut`), with their names (pat_bind, at_conflict)
    pub at_binds: Vec<Vec<(AtBind, String)>>,
    /// Where the pattern a `let` binds starts, while it binds (at_pat_pos)
    pub at_pat_at: Option<Sp>,
    /// Whether the pattern being bound is a destructuring assignment's assignee.
    pub in_destructuring_assignment: bool,
    /// The statement being lowered comes after one that diverges, in its block or one around it (`return;`): the
    /// borrow check's errors are not reported there, so the moves of an `x @ sub` are not checked (at_conflict)
    pub dead_stmt: bool,
    pub last_scrut: Option<StackSlot>,
    /// 書き換えで作った式 (コード生成の間アドレスを動かさないために持っておく)
    pub keep: Vec<Box<Expr>>,
    /// 型推論が読んだマクロの引数 (同じ構文木を使うと、型の記録をアドレスで引ける)
    /// (shared, never cloned: the type records point at these expressions by address, and an inlined callee's are
    /// the cache's own (Inline::inferred), so a copy would leave the records pointing at freed memory)
    pub margs: std::sync::Arc<crate::ast_infer::MacroArgs>,
    /// The arguments a macro rebuilt from another's tail reads from that one's (address of the new text → address of
    /// the text inference read, the arguments it skips): `assert!(c, "{}", 8 * size_of::<T>())`'s message
    pub margs_tail: crate::fxhash::FxMap<usize, (usize, usize)>,
    /// 式の形 → 型 (複製した式の型を引く)
    pub texts: crate::ast_infer::TextTypes,
    /// 今コード生成しているマクロの引数 (開き括弧) のソース上の位置 (引数を読み直すときの位置の基準)
    pub mbase: crate::parse::Pos,
    /// 今コード生成しているマクロの先頭 (syn の `mac.span()`: panic! / assert! の場所)
    pub mstart: crate::parse::Pos,
    /// 展開してよい関数の本体 (p9_inline)
    pub inl: &'p Inline,
    /// 展開している本体の続きのブロック (return / 末尾の値はここへ飛ぶ)
    pub inline_ret: Option<Block>,
    pub inline_depth: u32,
    /// (Inline::record) the types this fn's expressions have are recorded (rec_type)
    pub types_rec: bool,
    /// The overloaded derefs a field access is lowered through so far (`(*s.deref()).f`, then again): at most rustc's
    /// default recursion limit (128), then E0055
    pub deref_depth: u32,
    pub inlined: u32,
    /// The instances of the generic fns the value being promoted names (promoted_fn_instances)
    pub promote_fns: Vec<(usize, u32)>,
    /// The fn whose address the path lowered last is (fn_value)
    pub fn_value_id: Option<u32>,
    /// The values of the generic associated constants it names, in this instance (promoted_const_values)
    pub promote_consts: Vec<(usize, i128)>,
    /// `x.try_into().unwrap()` の unwrap の期待型 (型推論が try_into の行き先を記録していないとき)
    pub try_into_hint: Option<Ty>,
    /// Address of the call expression, or 0, for recovering its generic owner or receiver during lowering.
    bound_call: usize,
    /// Address of the receiver, or 0, in the path call that a method call by a bound is lowered as
    bound_receiver: usize,
    /// Address of the receiver, or 0, of the last call known to be of no bound's method (bound_call)
    own_method_receiver: usize,
    /// The generic associated constant whose initializer is being evaluated: its impl's bounds, not the fn's that
    /// uses it, read the projections written there
    const_owner: Option<u32>,
    /// Whether the current body's generic parameters share a trait with arguments.
    distinguish_bound_receivers: bool,
    /// The current generic body and its lazily inferred types with rigid parameters.
    generic_body: Option<&'p ItemFn>,
    generic_body_types: std::cell::OnceCell<crate::ast_infer::LetTypes>,
}

/// 間接呼び出しの呼び先
#[derive(Clone, Copy)]
pub enum Indirect {
    Vtable {
        object: Value, index: usize, caller: Option<Sp>, receiver_by_address: bool, receiver_drop: Option<StackSlot>,
        declaration: Option<u32>,
    },
    Ptr(Value, bool, bool),
}

pub(crate) enum CCall {
    Symbol(u32),
    Pointer(Value),
}

/// 静的データに昇格できる定数式か
pub fn is_promotable(cx: &Cx, e: &Expr) -> bool {
    match e {
        // (a string literal too: its data and the pointer to it are both static data, `&["a", "b"]`)
        Expr::Lit(..) => true,
        Expr::Paren(p) => is_promotable(cx, p),
        Expr::Const(_) => true,
        Expr::Unary(op, x, _) => matches!(op.as_str(), "-" | "!") && is_promotable(cx, x),
        Expr::Binary(op, a, b, _) if promotable_int_op(op) => is_promotable(cx, a) && is_promotable(cx, b),
        Expr::Cast(x, t) if promotable_int_cast(t) => is_promotable(cx, x),
        Expr::Cast(x, t) if matches!(&**t, crate::parse::Ty::Ref(_, false, inner) if matches!(**inner, crate::parse::Ty::Dyn(_))) => {
            matches!(strip_paren(x), Expr::Ref(false, _)) && is_promotable(cx, x)
        }
        Expr::Call(f, args) if args.is_empty() && matches!(&**f, Expr::Path(None, p) if borrowck::promotable_layout_query(cx.prog, p)) => true,
        Expr::Struct(_, fs, rest) => rest.is_none() && fs.iter().all(|f| is_promotable(cx, &f.1)),
        Expr::Tuple(t) => t.iter().all(|x| is_promotable(cx, x)),
        Expr::Array(a) => a.iter().all(|x| is_promotable(cx, x)),
        // (`[x; N]` of a promotable x and a constant length: `&[Tag::EMPTY; 16]`, as rustc promotes it)
        Expr::Repeat(x, len) => is_promotable(cx, x) && const_len(cx, len),
        // (a shared borrow of a constant, `&[&[1, 2], &[3]]`: what it points to is static data too)
        Expr::Ref(false, x) => is_promotable(cx, x),
        // (a tuple struct's constructor, not a fn of the same name (`fn AddFlags(..) -> AddFlags` with a braced
        // `struct AddFlags`), which is called when it runs, as the call's lowering decides)
        Expr::Call(f, args) => {
            matches!(&**f, Expr::Path(None, p)
                if cx.prog.variant_by_p(&PPath::of(p), cx.self_sid).is_some()
                    || (cx.prog.struct_by_p(&PPath::of(p), cx.self_sid).is_some()
                        && cx.prog.fn_by_p(&PPath::of(p), cx.self_sid).is_none()))
                && args.iter().all(|x| is_promotable(cx, x))
        }
        // (a fn by its name too, where no local has it: `Vtable { clone: static_clone }`, a table of fn pointers)
        Expr::Path(q, p) => {
            cx.const_of(e).is_some() || cx.const_generic(e).is_some()
                || (q.is_none() && promotable_int_const(p).is_some())
                || ((cx.prog.variant_by_p(&PPath::of(p), cx.self_sid).is_some() || (q.is_none() && cx.prog.fn_by_p(&PPath::of(p), cx.self_sid).is_some()))
                    && ident_of(p).is_none_or(|i| cx.lookup(i).is_none()))
        }
        _ => false,
    }
}

fn promotable_int_op(op: &str) -> bool {
    matches!(op, "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>")
}

fn promotable_int_cast(t: &crate::parse::Ty) -> bool {
    matches!(t, crate::parse::Ty::Path(None, p)
        if ident_of(p).and_then(Ty::prim).is_some_and(Ty::is_int) && !p.global && p.segs[0].args.is_empty())
}

fn promotable_int_const(p: &Path) -> Option<Ty> {
    let [owner, name] = p.segs.as_slice() else { return None; };
    if p.global || !owner.args.is_empty() || !name.args.is_empty() {
        return None;
    }
    let ty = Ty::prim(&owner.name).filter(|t| t.is_int())?;
    crate::program::prim_assoc_const(ty, &name.name)?;
    Some(if name.name == "BITS" { Ty::U32 } else { ty })
}

/// A repeat expression's length that is a constant: a literal or a constant's name (`[0; 16]`, `[0; Group::WIDTH]`)
pub(crate) fn const_len(cx: &Cx, len: &Expr) -> bool {
    match strip_paren(len) {
        Expr::Lit(l, _) => matches!(lit::lit(l), Some(Lit::Int(_))),
        e @ Expr::Path(..) => cx.const_of(e).is_some() || cx.const_generic(e).is_some(),
        _ => false,
    }
}

/// `_` の穴を含む型か
/// Whether a type as written names a path of std / core / alloc (`std::num::NonZero<u64>`), which zustc may not have
pub fn names_std_path(t: &crate::parse::Ty) -> bool {
    use crate::parse::{GArg, Ty as P};
    match t {
        P::Path(None, p) => {
            p.segs.first().is_some_and(|s| matches!(s.name.as_str(), "std" | "core" | "alloc"))
                || p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(x) if names_std_path(x))))
        }
        P::Ref(_, _, x) | P::Ptr(_, x) | P::Slice(x) | P::Array(x, _) => names_std_path(x),
        P::Tuple(xs) => xs.iter().any(names_std_path),
        P::Fn(ps, r, _) => ps.iter().any(names_std_path) || names_std_path(r),
        _ => false,
    }
}

pub fn has_hole(prog: &Program, t: Ty) -> bool {
    match t {
        Ty::Param(i) => i == crate::program::HOLE,
        Ty::Assoc(a) => has_hole(prog, a.base),
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => has_hole(prog, *i),
        // (`_` は型パラメータなので、型パラメータの残らないインスタンス (symbolic でない) には無い: 辿らない)
        Ty::Struct(sid) => prog.structs[sid as usize].symbolic && prog.structs[sid as usize].args.iter().any(|&a| has_hole(prog, a)),
        // (`let f: fn(_) -> _ = foo;`: its parameters' and result's)
        Ty::Fn(f) => f.params.iter().any(|&p| has_hole(prog, p)) || has_hole(prog, f.ret),
        _ => false,
    }
}

/// Whether t is pat with each `_` of pat filled in: `fn((usize, &str)) -> &str` fits `fn(_) -> _`
pub fn hole_fits(prog: &Program, pat: Ty, t: Ty) -> bool {
    if pat == t {
        return true;
    }
    match (pat, t) {
        (Ty::Param(i), _) => i == crate::program::HOLE,
        (Ty::Ref(m, a), Ty::Ref(n, b)) | (Ty::Ptr(m, a), Ty::Ptr(n, b)) => m == n && hole_fits(prog, *a, *b),
        (Ty::Array(a, n), Ty::Array(b, k)) => n == k && hole_fits(prog, *a, *b),
        (Ty::Slice(a), Ty::Slice(b)) | (Ty::Box(a), Ty::Box(b)) => hole_fits(prog, *a, *b),
        (Ty::Fn(f), Ty::Fn(g)) => f.qualifiers() == g.qualifiers() && f.params.len() == g.params.len() && f.params.iter().zip(&g.params).all(|(&a, &b)| hole_fits(prog, a, b)) && hole_fits(prog, f.ret, g.ret),
        (Ty::Struct(a), Ty::Struct(b)) => {
            let (sa, sb) = (&prog.structs[a as usize], &prog.structs[b as usize]);
            prog.base_of(a) == prog.base_of(b) && sa.args.len() == sb.args.len() && sa.args.iter().zip(&sb.args).all(|(&x, &y)| hole_fits(prog, x, y))
        }
        _ => false,
    }
}

/// Associated type bindings written in a trait bound, such as `Iterator<Item = T>`.
pub fn assoc_constraints(b: &str) -> Vec<(String, crate::types::TySyn)> {
    if !b.contains('=') || crate::ast_summary::parse_fn_bound(b).is_some() {
        return Vec::new();
    }
    crate::ast_summary::assoc_bindings(b)
}

pub fn assoc_constraint(b: &str) -> Option<(String, crate::types::TySyn)> {
    assoc_constraints(b).into_iter().next()
}

pub fn strip_paren(e: &Expr) -> &Expr {
    match e {
        Expr::Paren(p) => strip_paren(p),
        e => e,
    }
}

pub fn is_place_expr(e: &Expr) -> bool {
    match e {
        Expr::Path(None, p) => ident_of(p).is_some(),
        Expr::Field(..) => true,
        Expr::Index(_, ix, _) => !matches!(&**ix, Expr::Range(..)),
        Expr::Unary(op, _, _) => op == "*",
        Expr::Paren(p) => is_place_expr(p),
        _ => false,
    }
}

/// `let x` / `let mut x` / `let _` のような単純な let か
impl Cx<'_> {
    /// (`let false = 22;` / `for 'a' in 0..3`: a bool / char literal pattern of another type is a mismatch, before any
    /// E0005)
    pub(crate) fn lit_pat_type_check(&self, pat: &Pat, vt: Ty) -> R<()> {
        let lit_ty = match pat {
            Pat::Lit(e) => match &**e {
                Expr::Lit(t, _) if t == "true" || t == "false" => Some(Ty::Bool),
                Expr::Lit(t, _) if t.starts_with('\'') => Some(Ty::Char),
                _ => None,
            },
            _ => None,
        };
        if let Some(pt) = lit_ty {
            if vt != pt && (vt.is_int() || vt.is_float() || matches!(vt, Ty::Bool | Ty::Char)) {
                return err(SP, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(vt), self.prog.tn(pt)));
            }
        }
        // (`let (false,) = (22u8,);`: a tuple's elements against its fields)
        if let (Pat::Tuple(ps), Ty::Struct(sid)) = (pat, vt) {
            if self.prog.is_tuple(self.prog.base_of(sid)) && !ps.iter().any(|p| matches!(p, Pat::Rest)) {
                let fts: Vec<Ty> = self.prog.structs[sid as usize].fields.iter().map(|f| f.1).collect();
                for (p, ft) in ps.iter().zip(fts) {
                    self.lit_pat_type_check(p, ft)?;
                }
            }
        }
        Ok(())
    }

    /// `let None = ..` / `let MAX = ..`: an identifier pattern naming a unit variant or a constant
    pub(crate) fn names_variant_or_const(&self, p: &Pat) -> bool {
        let Pat::Ident(false, false, n, None) = p else { return false };
        if !n.starts_with(|c: char| c.is_uppercase()) {
            // A block import is in scope throughout the block, including
            // a pattern textually before the use declaration.
            if self.user_code && !self.prog.use_names.is_empty()
                && self.prog.struct_index.get(n).is_some_and(|&s| self.unit_struct_pat(n, Ty::Struct(s)))
                && self.prog.use_names.contains(n) && self.lookup(n).is_none()
            {
                return true;
            }
            return self.user_code && self.prog.lower_consts && !self.prog.has_mods
                && const_ident_pat(self.prog, p).is_some() && self.lookup(n).is_none();
        }
        if self.lookup(n).is_some() {
            return false;
        }
        // (a constant, not a static: module scopes are flattened away, so a static of another module (`mod config {
        // static SIZES }`) must not turn `let SIZES = ..` in main into a pattern)
        if let Some(&ci) = self.prog.const_index.get(n.as_str()) {
            return self.prog.consts[ci as usize].stat.is_none();
        }
        let Expr::Path(None, path) = path_expr(n) else { return false };
        let pp = PPath::of(&path);
        // (or a unit struct: `let Unit = u;` binds nothing, nor moves u)
        self.prog.variant_by_p(&pp, self.self_sid).is_some() || self.prog.struct_by_p(&pp, self.self_sid).is_some_and(|s| self.unit_struct_pat(n, Ty::Struct(s)))
    }
}

pub fn is_simple_let(p: &Pat) -> bool {
    match p {
        Pat::Ident(by_ref, _, _, sub) => sub.is_none() && !*by_ref,
        Pat::Wild => true,
        _ => false,
    }
}

/// rustc's temporary lifetime extension by the initializer's syntax (the Reference, "Extending based on
/// expressions"): e borrows a temporary that then lives to the end of the block, `&temp()`, also inside a tuple, an
/// array, a cast, a braced struct, a block's tail, an if / else or a match arm (`let p: *const S = &S::new();`)
pub fn extends_temps(e: &Expr) -> bool {
    let tail = |b: &crate::parse::Block| match b.stmts.last() {
        Some(Stmt::Expr(t, false)) => extends_temps(t),
        _ => false,
    };
    match e {
        Expr::Ref(..) => true,
        Expr::Macro(path, ..) => path.segs.last().is_some_and(|segment| segment.name == "format_args"),
        Expr::Paren(x) | Expr::Cast(x, _) => extends_temps(x),
        Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().any(extends_temps),
        Expr::Struct(_, fs, _) => fs.iter().any(|f| extends_temps(&f.1)),
        Expr::Block(_, _, b) => tail(b),
        Expr::If(_, t, els) => tail(t) || els.as_deref().is_some_and(extends_temps),
        Expr::Match(_, arms) => arms.iter().any(|a| extends_temps(&a.body)),
        _ => false,
    }
}

/// 識別子のパターンが const (初期値がリテラル) を指すなら、そのリテラルのパターン
pub fn const_lit_pat(prog: &Program, p: &Pat) -> Option<Pat> {
    let Pat::Ident(false, false, n, None) = p else { return None };
    if !n.starts_with(|c: char| c.is_ascii_uppercase()) {
        return None;
    }
    let &ci = prog.const_index.get(n)?;
    let c = &prog.consts[ci as usize];
    if c.stat.is_some() {
        return None;
    }
    match crate::parse::parse_expr(&c.expr).ok()? {
        e @ Expr::Lit(_, _) => Some(Pat::Lit(Box::new(e))),
        _ => None,
    }
}

/// An identifier pattern naming a `const` (any value, not only a literal): the pattern compares with it
pub fn const_ident_pat<'a>(prog: &Program, p: &'a Pat) -> Option<&'a str> {
    let Pat::Ident(false, false, n, None) = p else { return None };
    // Module flattening can leave a lowercase name for a constant outside this pattern's scope.
    if !n.starts_with(|c: char| c.is_ascii_uppercase()) && (!prog.lower_consts || prog.has_mods) {
        return None;
    }
    let &ci = prog.const_index.get(n)?;
    prog.consts[ci as usize].stat.is_none().then_some(n.as_str())
}

/// 識別子のパターンが unit バリアント (`None` など) に解決されるなら、そのパス
pub fn unit_variant_ident(prog: &Program, p: &Pat) -> Option<Path> {
    let Pat::Ident(false, false, n, None) = p else { return None };
    let Some((sid, vi)) = prog.variant_by_name(n) else {
        // (a const whose value is a unit variant, `const C: E = E::A;`: the pattern is that variant)
        let ci = *prog.const_index.get(n.as_str())?;
        let c = &prog.consts[ci as usize];
        let init = c.expr.trim_start();
        // A flattened variant import can start with crate::, including in a constant initializer.
        if c.stat.is_some() || !(init.starts_with(|ch: char| ch.is_alphabetic() || ch == '_') || init.starts_with("::")) {
            return None;
        }
        let Ok(Expr::Path(None, cp)) = crate::parse::parse_expr(&c.expr) else { return None };
        let (sid, vi) = prog.variant_by_p(&PPath::of(&cp), None)?;
        return (prog.structs[sid as usize].variants[vi].kind == crate::types::VariantKind::Unit).then_some(cp);
    };
    (prog.structs[sid as usize].variants[vi].kind == crate::types::VariantKind::Unit).then(|| path_of(n))
}

pub fn has_bindings(p: &Pat) -> bool {
    match p {
        Pat::Ident(_, _, n, None) if n == "None" => false,
        Pat::Ident(..) => true,
        Pat::Ref(_, x) => has_bindings(x),
        Pat::Or(cs, _) => cs.iter().any(has_bindings),
        Pat::TupleStruct(_, es) | Pat::Tuple(es) | Pat::Slice(es) => es.iter().any(has_bindings),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| has_bindings(&f.1)),
        _ => false,
    }
}

pub fn is_cmp(op: &str) -> bool {
    matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=")
}

pub fn pat_name(p: &Pat) -> R<String> {
    match p {
        Pat::Ident(false, _, n, None) => Ok(n.clone()),
        Pat::Wild => Ok("_".into()),
        _ => err(SP, "unsupported pattern"),
    }
}

/// A parameter's name: `_` the k-th is bound as `_#k` (no program's name), so two `_` parameters are two locals the
/// region check finds each of
fn param_name(k: usize, p: &Pat) -> R<String> {
    let n = pat_name(p)?;
    Ok(if n == "_" { format!("_#{k}") } else { n })
}

impl Cx<'_> {
    /// Whether a path call `Tr::m(x, ..)` stays a path call, not the method call `x.m(..)`: tr is a generic trait with
    /// impls for one type that differ in its arguments (Program::trait_impls_differ_by_args), and a where clause of
    /// this fn bounds `Self` by it, `where Self: Contains<T>` (ipnet). The method call would take one of the impls in
    /// the generic body, where the path call's overloads are chosen by the arguments
    pub(crate) fn path_call_by_self_bound(&self, tr: &str, m: &str) -> bool {
        self.self_where_traits.iter().any(|t| tr == t || tr.strip_suffix(t.as_str()).is_some_and(|q| q.ends_with("__")))
            && self.prog.trait_impls_differ_by_args(tr, m)
    }

    pub fn same(&self, span: Sp, got: Ty, want: Ty) -> R<()> {
        if got == want || got == Ty::Never || self.hr_dyn_subtype(got, want)
            || matches!((got, want), (Ty::Fn(actual), Ty::Fn(expected)) if actual.coerces_to(expected))
            || self.prog.same_dyn_alias_type(got, want)
        {
            Ok(())
        } else {
            // (ACG_PANIC_ERR=<text>: only a mismatch whose message has the text, as err's)
            if panic_err() {
                let msg = format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(want), self.prog.tn(got));
                if std::env::var("ACG_PANIC_ERR").is_ok_and(|only| only == "1" || msg.contains(only.as_str())) {
                    panic!("{msg}");
                }
            }
            let mut message = format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(want), self.prog.tn(got));
            if self.projections_rigid && self.prog.any_placeholder() && self.rigid_associated_mismatch(got, want, 0) {
                message = format!("mismatched types: expected `{}`, found `{}` {RIGID_ASSOC_MISMATCH}", self.prog.tn_gat(want, self.root), self.prog.tn_gat(got, self.root));
            }
            Err(self.at(span, message))
        }
    }

    /// A closed projection has no equality binding that could identify it
    /// with another type in the generic function's environment.
    #[cold]
    fn rigid_associated_mismatch(&self, a: Ty, b: Ty, depth: u32) -> bool {
        if a == b || depth > 8 {
            return false;
        }
        // (a reference to a placeholder whose bounds deref it, `&T::A` with `type A: Deref<Target = str>`, where a
        // reference is wanted: the deref coercion may give it, `&str`. A bound of Deref, DerefMut or a trait with one
        // of them among its supertraits; not one whose name has `Deref` in it, `NotDeref`)
        if depth == 0 && matches!(b, Ty::Ref(..)) {
            let mut inner = a;
            while let Ty::Ref(_, i) = inner {
                inner = *i;
            }
            let derefs = |bs: &[String]| bs.iter().any(|x| self.prog.bound_implies(x, &["Deref", "DerefMut"], false, 0));
            if inner != a && matches!(inner, Ty::Struct(sid) if self.prog.is_placeholder(sid)
                && self.prog.structs[sid as usize].placeholder.as_deref().is_some_and(derefs))
            {
                return false;
            }
            // (and so of a generic associated type's projection whose declaration in its own trait is bounded so, to
            // the type wanted, `&T::A<u8>` with `type A<U>: Deref<Target = u32>` where a `&u32` is wanted: zustc does
            // not take the coercion through it, so no error of its own. Not where a `&bool` is wanted, nor of a
            // `T: Plain` whose `A` has no such bound beside another trait's that has, gat_derefs_to)
            if inner != a && matches!(inner, Ty::Assoc(_)) && let Ty::Ref(_, want) = b
                && self.prog.gat_derefs_to(inner, self.root, *want)
            {
                return false;
            }
        }
        let rigid_projection = |t| {
            matches!(t, Ty::Struct(sid) if self.prog.is_placeholder(sid) && self.prog.assoc_placeholder_rigid(sid)) || self.prog.gat_projection_rigid(t, self.root)
        };
        // (a type with no placeholder in it, a trait object inside (`Box<dyn Debug>`) too, or one rigid_ty compares)
        let comparable = |t| {
            !matches!(t, Ty::Dyn(_)) && !self.prog.has_param(t) && !self.prog.names_placeholder(t, 0) && !self.prog.mentions_assoc(t)
                || self.rigid_ty(t, 0)
        };
        if rigid_projection(a) && comparable(b) || rigid_projection(b) && comparable(a) {
            return true;
        }
        let mismatch = |a, b| self.rigid_associated_mismatch(a, b, depth + 1);
        match (a, b) {
            (Ty::Struct(a), Ty::Struct(b)) if self.prog.base_of(a) == self.prog.base_of(b) => {
                let a = &self.prog.structs[a as usize].args;
                let b = &self.prog.structs[b as usize].args;
                a.len() == b.len() && a.iter().zip(b).any(|(&a, &b)| mismatch(a, b))
            }
            (Ty::Array(a, n), Ty::Array(b, m)) if n == m => mismatch(*a, *b),
            (Ty::Ref(m, a), Ty::Ref(n, b)) | (Ty::Ptr(m, a), Ty::Ptr(n, b)) if m == n => mismatch(*a, *b),
            (Ty::Box(a), Ty::Box(b)) | (Ty::Slice(a), Ty::Slice(b)) => mismatch(*a, *b),
            _ => false,
        }
    }

    /// Whether t is equal to a closed projection (rigid_associated_mismatch) only where it is that projection: t is
    /// built of concrete types, type parameters' placeholders and closed projections, which no where clause equates
    /// with another type. So a type with the projection in it is never the projection (`&I::Item` is not `I::Item`,
    /// `Vec<T::A>` not `T::A`), nor is a type of other parameters (`&U`). Not a trait object, nor a projection left
    /// unnormalized, either of which may be the projection, but a generic associated type's that no bound gives a value
    /// (gat_projection_rigid)
    fn rigid_ty(&self, t: Ty, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        match t {
            Ty::Struct(sid) if self.prog.is_placeholder(sid) => {
                self.prog.placeholder_owner(sid).is_some() || self.prog.assoc_placeholder_rigid(sid)
            }
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                !sd.symbolic && sd.args.iter().all(|&x| self.rigid_ty(x, depth + 1))
            }
            Ty::Array(_, n) if n >= crate::types::CONST_LEN_BASE => false,
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.rigid_ty(*i, depth + 1),
            Ty::Fn(f) => f.params.iter().chain([&f.ret]).all(|&x| self.rigid_ty(x, depth + 1)),
            Ty::Assoc(_) => self.prog.gat_projection_rigid(t, self.root),
            Ty::Dyn(_) | Ty::Param(_) => false,
            _ => true,
        }
    }

    /// Whether t is a type of closure trait objects higher-ranked in all their lifetimes (`dyn Fn(&i32) -> &i32`, its
    /// text naming none) and want the same with lifetimes written: an instance of it, which t is a subtype of. Not the
    /// other way (`dyn Fn(&'static i32)` is no `dyn Fn(&i32)`, rustc's "one type is more general than the other")
    pub fn hr_dyn_subtype(&self, t: Ty, want: Ty) -> bool {
        let x = self.prog.tn(t);
        if x.contains('\'') || !x.contains("dyn ") || !self.apart_in_lifetimes(t, want) {
            return false;
        }
        x.match_indices("dyn ").all(|(i, _)| {
            let r = &x[i + 4..];
            ["Fn(", "FnMut(", "FnOnce("].iter().any(|p| r.starts_with(p))
        })
    }

    /// Whether t is a trait object type under a binder of its own (its text names lifetimes none of which is the
    /// fn's, `'static` or `'_`: the binder's, which the text keeps) and want the same with lifetimes written: one of
    /// its instances, as `dyn for<'a> Tr<&'a ()>` is a `dyn Tr<&'static ()>`
    pub fn hr_dyn_instance(&mut self, t: Ty, want: Ty, sp: Sp) -> bool {
        let Some((pattern, actual)) = dyn_lifetime_texts(self.prog, t, want) else { return false };
        if !self.apart_in_lifetimes(t, want) { return false; }
        let caller = self.prog.sigs.get(self.rg.base as usize).and_then(|sig| sig.regions.as_deref());
        let bound = |l: &str| l != "'static" && l != "'_" && !caller.is_some_and(|sig| sig.lts.iter().any(|s| s == l));
        self.bind_dyn_lifetimes(pattern, actual, &mut Vec::new(), bound, sp, false)
    }

    /// The original local of a trait-object input, including a shared reborrow
    /// or a block that yields the same local without shadowing it.
    fn dyn_input(&self, expr: &Expr) -> Option<(Loc, Ty)> {
        let mut e = strip_paren(expr);
        let mut blocks = Vec::new();
        let mut reborrow = None;
        loop {
            match e {
                Expr::Block(_, _, block) => {
                    let Stmt::Expr(tail, false) = block.stmts.last()? else { return None };
                    blocks.push(block);
                    e = strip_paren(tail);
                }
                Expr::Ref(mutable, x) if let Expr::Unary(op, x, _) = strip_paren(x) && op == "*" => {
                    reborrow.get_or_insert(*mutable);
                    e = strip_paren(x);
                }
                _ => break,
            }
        }
        let reborrowed = |ty| match reborrow {
            Some(mutable) => {
                let inner = dyn_owner_inner(self.prog, ty)?;
                boxes_to_dyn(inner).then(|| Ty::Ref(mutable, intern(inner)))
            }
            None => Some(ty),
        };
        if let Expr::Call(callee, args) = e && blocks.is_empty() {
            let forwarded = self.dyn_call_origin(callee, args).or_else(|| {
                let [value] = args.as_slice() else { return None; };
                if !p2_call::is_box_new(e) || self.callee(callee).is_some() { return None; }
                let (origin, ty) = self.dyn_input(value)?;
                Some((origin, Ty::Box(intern(ty))))
            });
            let (origin, ty) = forwarded?;
            return Some((origin, reborrowed(ty)?));
        }
        if let Expr::Field(base, index, _) = e && blocks.is_empty() {
            let Some(DynTupleField::Object(origin, ty)) = self.dyn_tuple_field(base, index) else { return None };
            return Some((*origin, reborrowed(*ty)?));
        }
        let Expr::Path(None, path) = e else { return None };
        let name = ident_of(path)?;
        if blocks.iter().any(|b| b.stmts.iter().any(|stmt| match stmt {
            Stmt::Let(pat, ..) => crate::ast_closure::pat_binds_name_pub(pat, name),
            Stmt::Item(_) => true,
            Stmt::Expr(..) => false,
        })) { return None; }
        let (loc, ty) = self.lookup(name)?;
        if dyn_owner_object(self.prog, ty).is_none()
            && !matches!(ty, Ty::Box(inner) if boxes_to_dyn(*inner))
        {
            return None;
        }
        let ty = reborrowed(ty)?;
        let root = self.rg.dyn_origins.iter().find(|(copy, _)| *copy == loc).map_or(loc, |&(_, root)| root);
        Some((root, ty))
    }

    /// A returned trait argument can share its input's origin when every slot
    /// has the same meaning in both types.
    fn dyn_call_origin(&self, callee: &Expr, args: &[Expr]) -> Option<(Loc, Ty)> {
        let (_, sig) = self.callee(callee)?;
        let regions = sig.regions.as_deref()?;
        let (output, _) = dyn_lifetime_texts(self.prog, sig.ret, sig.ret)?;
        let (tr, out) = dyn_type_arguments(output)?;
        let out_slots = dyn_argument_regions(&out, &out);
        let named = |name: &str| regions.lts.iter().any(|lt| lt == name);
        if !out_slots.iter().any(|&(_, name, _)| named(name))
            || out_slots.iter().any(|&(_, name, _)| name != "'static" && !named(name))
        {
            return None;
        }
        for (param, arg) in sig.params.iter().zip(args) {
            let Some((input, _)) = dyn_lifetime_texts(self.prog, *param, *param) else { continue };
            let Some((input_tr, params)) = dyn_type_arguments(input) else { continue };
            if tr != input_tr || params != out { continue; }
            let Some((origin, arg_ty)) = self.dyn_input(arg) else { continue };
            let arg_ty = match (*param, arg_ty) { (Ty::Ref(false, _), Ty::Ref(true, inner)) => Ty::Ref(false, inner), _ => arg_ty };
            let Some((_, actual)) = dyn_lifetime_texts(self.prog, *param, arg_ty) else { continue };
            let Some((_, actual)) = dyn_type_arguments(actual) else { continue };
            let bindings = dyn_argument_regions(&out, &actual).into_iter().map(|(_, name, actual)| (name, actual)).collect::<Vec<_>>();
            if bindings.len() != out_slots.len() { continue; }
            return Some((origin, dyn_call_result(self.prog, sig.ret, &bindings)));
        }
        None
    }

    fn stored_dyn_tuple(&self, e: &Expr) -> Option<&[Option<DynTupleField>]> {
        match strip_paren(e) {
            Expr::Path(None, path) => {
                let (loc, _) = self.lookup(ident_of(path)?)?;
                self.rg.dyn_tuples.iter().find(|(bound, _)| *bound == loc).map(|(_, fields)| fields.as_slice())
            }
            Expr::Field(base, index, _) => match self.dyn_tuple_field(base, index)? {
                DynTupleField::Tuple(fields) => Some(fields),
                DynTupleField::Object(..) => None,
            },
            _ => None,
        }
    }

    fn dyn_tuple_field(&self, base: &Expr, index: &str) -> Option<&DynTupleField> {
        if self.rg.dyn_tuples.is_empty() { return None; }
        self.stored_dyn_tuple(base)?.get(index.parse::<usize>().ok()?)?.as_ref()
    }

    fn dyn_tuple_fields(&self, e: &Expr) -> Option<Vec<Option<DynTupleField>>> {
        if let Some(fields) = self.stored_dyn_tuple(e) { return Some(fields.to_vec()); }
        let Expr::Tuple(items) = strip_paren(e) else { return None };
        let fields: Vec<_> = items.iter().map(|item| {
            if let Some((loc, ty)) = self.dyn_input(item) {
                Some(DynTupleField::Object(loc, ty))
            } else {
                self.dyn_tuple_fields(item).map(DynTupleField::Tuple)
            }
        }).collect();
        fields.iter().any(Option::is_some).then_some(fields)
    }

    fn inferred_dyn_tuple_matches(&mut self, e: &Expr, got: u32, want: u32, sp: Sp) -> bool {
        let prog = self.prog;
        if !prog.is_tuple(got) || prog.base_of(got) != prog.base_of(want) { return false; }
        let Some(fields) = self.stored_dyn_tuple(e).map(<[_]>::to_vec) else { return false };
        let initial_edges = self.rg.edges.len();
        let matched = self.match_dyn_tuple_fields(&fields, got, want, sp);
        if !matched { self.rg.edges.truncate(initial_edges); }
        matched
    }

    fn match_dyn_tuple_fields(&mut self, fields: &[Option<DynTupleField>], got: u32, want: u32, sp: Sp) -> bool {
        let prog = self.prog;
        let from = &prog.structs[got as usize].args;
        let to = &prog.structs[want as usize].args;
        if fields.len() != from.len() || from.len() != to.len() { return false; }
        for ((field, &actual), &expected) in fields.iter().zip(from).zip(to) {
            match field {
                Some(DynTupleField::Object(loc, ty)) if let Some(groups) = self.dyn_inference_groups(*loc).map(<[_]>::to_vec)
                    && self.match_dyn_slots(*ty, expected, &groups, sp).is_some() => {
                    self.rg_constrain_dyn_origin(*loc, *ty, expected, sp);
                }
                Some(DynTupleField::Tuple(fields)) if let (Ty::Struct(got), Ty::Struct(want)) = (actual, expected)
                    && prog.is_tuple(got) && prog.base_of(got) == prog.base_of(want) => {
                    if !self.match_dyn_tuple_fields(fields, got, want, sp) { return false; }
                }
                _ if actual == expected => {}
                _ => return false,
            }
        }
        true
    }

    fn dyn_inference_groups(&self, root: Loc) -> Option<&[Option<usize>]> {
        self.rg.dyn_inference_groups.iter().find(|(loc, _)| *loc == root).map(|(_, groups)| groups.as_slice())
    }

    /// All arguments must agree on a single instantiation of the callee's lifetimes.
    fn callee_dyn_instance(&mut self, id: u32, t: Ty, want: Ty, bindings: &mut Vec<(&'static str, &'static str)>, sp: Sp, args: &[&Expr], slot: usize, skip: usize) -> bool {
        let t = match (want, t) { (Ty::Ref(false, _), Ty::Ref(true, inner)) => Ty::Ref(false, inner), _ => t };
        let Some((pattern, actual)) = dyn_lifetime_texts(self.prog, want, t) else { return false };
        let prog = self.prog;
        let Some(regions) = prog.sigs[id as usize].regions.as_deref() else { return false };
        let bound = |l: &str| regions.lts.iter().any(|n| n == l);
        if (t == want || self.apart_in_lifetimes(t, want)) && !named_lifetimes(actual).any(|(_, l)| l == "'_")
            && self.bind_dyn_lifetimes(pattern, actual, bindings, bound, sp, true)
        {
            return true;
        }
        let Some((tr, ps)) = dyn_type_arguments(pattern) else { return false };
        let Some((atr, avs)) = dyn_type_arguments(actual) else { return false };
        if tr != atr { return false; }
        let (pl, pt) = ps.split_at(ps.iter().take_while(|s| s.starts_with('\'')).count());
        let (al, at) = avs.split_at(avs.iter().take_while(|s| s.starts_with('\'')).count());
        if pt.len() != at.len() || !al.is_empty() && al.len() != pl.len() { return false; }
        let mut pairs = Vec::new();
        let mut elided = false;
        for (position, &name) in pl.iter().enumerate() {
            if let Some(&given) = al.get(position).filter(|&&l| l != "'_") {
                pairs.push((name, given));
            } else {
                let Some(code) = regions.lts.iter().position(|l| l == name) else { return false };
                if !elided_call_lifetime(self, &prog.sigs[id as usize], regions, code as u8, position, args, slot, skip) {
                    return false;
                }
                pairs.push((name, "'_"));
                elided = true;
            }
        }
        let mut position = pl.len();
        for (i, (&expected, &given)) in pt.iter().zip(at).enumerate() {
            if let Some(regions_in_arg) = dyn_reference_lifetime_pairs(expected, given) {
                for (name, lifetime) in regions_in_arg {
                    if name != "'_" {
                        if lifetime == "'_" {
                            let Some(code) = regions.lts.iter().position(|l| l == name) else { return false };
                            if !elided_call_lifetime(self, &prog.sigs[id as usize], regions, code as u8, position, args, slot, skip) {
                                return false;
                            }
                        }
                        pairs.push((name, lifetime));
                    }
                    position += 1;
                }
                continue;
            }
            position += lifetime_positions(expected, true).count();
            if expected == given { continue; }
            let Some((object, lifetime)) = given.rsplit_once('+') else { return false };
            if !expected.starts_with("dyn ") || object.trim() != expected || !lifetime.trim().starts_with('\'') { return false; }
            let Some((_, code)) = prog.trait_object_defaults.get(tr).and_then(|ds| ds.iter().find(|(pi, _)| *pi == i)) else { return false };
            let default = if *code == crate::types::R_STATIC { "'static" } else {
                let Some(&l) = pl.get(*code as usize) else { return false };
                l
            };
            pairs.push((default, lifetime.trim()));
        }
        self.bind_dyn_pairs(pairs.into_iter(), bindings, bound, sp, elided, true)
    }

    fn bind_dyn_lifetimes(&mut self, pat: &'static str, actual: &'static str, bindings: &mut Vec<(&'static str, &'static str)>, bound: impl Fn(&str) -> bool, sp: Sp, inferred_calls: bool) -> bool {
        if !named_lifetimes(pat).map(|(pos, _)| pos).eq(named_lifetimes(actual).map(|(pos, _)| pos)) { return false; }
        self.bind_dyn_pairs(named_lifetimes(pat).zip(named_lifetimes(actual)).map(|((_, l), (_, r))| (l, r)), bindings, bound, sp, false, inferred_calls)
    }

    fn bind_dyn_pairs(&mut self, slots: impl Iterator<Item = (&'static str, &'static str)>, bindings: &mut Vec<(&'static str, &'static str)>, bound: impl Fn(&str) -> bool, sp: Sp, mut instantiated: bool, inferred_calls: bool) -> bool {
        let original = bindings.len();
        let old_edges = self.rg.edges.len();
        for (label, value) in slots {
            let is_bound = bound(label);
            let expected = if is_bound {
                instantiated = true;
                if let Some(&(_, old)) = bindings.iter().rev().find(|(name, _)| *name == label) { old }
                else { bindings.push((label, value)); value }
            } else { label };
            if expected != value {
                if is_bound && inferred_calls && self.rg_on() && (expected == "'_" || value == "'_") {
                    // rg_call relates this named argument to the inferred or fixed
                    // origin. Keep the concrete name for instantiating a result.
                    if expected == "'_" { bindings.push((label, value)); }
                    continue;
                }
                let region = |n: &str| if n == "'static" { Some(regionck::STATIC) } else {
                    self.rg.lt_names.iter().position(|s| s == n).and_then(|i| self.rg.lts.get(i).copied())
                };
                let Some((a, b)) = region(expected).zip(region(value)).filter(|_| self.rg_on()) else {
                    bindings.truncate(original);
                    self.rg.edges.truncate(old_edges);
                    return false;
                };
                self.rg.edge(a, b, sp);
                self.rg.edge(b, a, sp);
            }
        }
        if !instantiated { self.rg.edges.truncate(old_edges); }
        instantiated
    }

    /// Determine which trait arguments a concrete coercion can infer and record
    /// the selected impl's requirements on those choices.
    fn dyn_coercion_lifetimes(&mut self, e: &Expr, target: Ty) -> Option<DynCoercion> {
        use regionck::Var;

        if !self.prog.tdb.has_trait_arg_regions { return None; }
        let expr = strip_paren(e);
        let source = match expr { Expr::Cast(x, _) => strip_paren(x), _ => expr };
        if !self.rg.dyn_inference_groups.is_empty()
            && let Some((root, _)) = self.dyn_input(source)
            && let Some(groups) = self.dyn_inference_groups(root)
        {
            return Some(DynCoercion { ty: target, groups: Some(groups.to_vec()), bounds: vec![] });
        }
        let Ty::Dyn(obj) = dyn_owner_inner(self.prog, target)? else { return None };
        let Some((name, args)) = dyn_type_arguments(crate::types::dyn_autos(obj).0) else { return None };
        let (lifetimes, types) = args.split_at(args.iter().take_while(|l| l.starts_with('\'')).count());
        let path = name.strip_prefix("::").unwrap_or(name);
        let segments = path.split("::").map(str::trim);
        if segments.clone().any(|part| part.is_empty() || !part.chars().all(|c| c == '_' || c.is_alphanumeric())) { return None; }
        // The solver indexes the last segment of the resolved (possibly flattened) trait path.
        let trait_name = segments.last()?;
        let local = self.dyn_coercion_source_local(source);
        let call = matches!(source, Expr::Call(..) | Expr::MethodCall(..));
        let projected = if local.is_none() && self.rg_on() {
            match source {
                Expr::Ref(mutable, referent) => self.rt_place(referent).map(|(ty, regions, _)| (Ty::Ref(*mutable, intern(ty)), regions, 0)),
                Expr::Field(..) | Expr::Index(..) => self.rt_place(source).map(|(ty, regions, _)| {
                    (ty, regions, usize::from(matches!(ty, Ty::Ref(..))))
                }),
                // Branch and block tails are saved with their bindings still in scope.
                Expr::Block(None, ..) | Expr::If(..) | Expr::Match(..) => self.rt_expr(source).map(|(ty, regions)| {
                    (ty, regions, usize::from(matches!(ty, Ty::Ref(..))))
                }),
                _ if call => self.rg.calls.get(&(source as *const Expr as usize)).map(|(ty, regions)| {
                    (*ty, regions.clone(), usize::from(matches!(*ty, Ty::Ref(..))))
                }),
                _ => None,
            }
        } else { None };
        // The inferred expression type may already include the destination coercion.
        let source_ty = local.map(|(_, t, _)| t).or_else(|| projected.as_ref().map(|x| x.0)).or_else(|| self.peek(source));
        let concrete = source_ty.filter(|&ty| same_dyn_owner(self.prog, target, ty)
                || matches!((target, ty), (Ty::Ref(false, _), Ty::Ref(true, _)) | (Ty::Ptr(false, _), Ty::Ptr(true, _))))
            .and_then(|ty| dyn_owner_inner(self.prog, ty)).filter(|ty| !matches!(ty, Ty::Dyn(_)))
            .or_else(|| {
                // The annotation can erase the argument of Rc::new or Arc::new
                // in inference. Their sole argument is the original concrete value.
                let Expr::Call(path, args) = source else { return None; };
                let [value] = args.as_slice() else { return None; };
                let resolved = self.callee(path);
                if resolved.is_none() && matches!(target, Ty::Box(_)) && p2_call::is_box_new(source) {
                    return self.peek(value);
                }
                let (callee, _) = resolved?;
                let prog = self.prog;
                let item = prog.item_of.get(callee as usize).copied().flatten()?;
                let sig = prog.sigs.get(callee as usize)?;
                (item >= prog.prelude_from
                    && prog.names[callee as usize].rsplit("::").next() == Some("new")
                    && same_dyn_owner(prog, target, sig.ret)).then(|| self.peek(value)).flatten()
            })?;
        let mut type_args = Vec::with_capacity(types.len());
        for arg in types {
            let Ok(Expr::Cast(_, ty)) = crate::parse::parse_expr(&format!("0 as {arg}")) else { return None };
            let Ok(ty) = self.parse_ty(&ty) else { return None };
            type_args.push(ty);
        }
        let Some((clause, substitutions)) = self.prog.tdb.select(self.prog, concrete, trait_name, (!types.is_empty()).then_some(type_args.as_slice())) else { return None };
        let Some(head) = clause.head.as_ref() else { return None };
        if !lifetimes.is_empty() && lifetimes.len() != head.trait_lts.len() { return None; }
        if head.trait_lts.is_empty() && head.trait_args.iter().all(Vec::is_empty) { return None; }
        let expanded: Vec<_> = types.iter().enumerate().map(|(i, ty)| {
            if head.trait_args.get(i).is_some_and(|slots| !slots.is_empty()) {
                expand_omitted_adt_lifetimes(self.prog, ty)
            } else {
                None
            }
        }).collect();
        let types: Vec<_> = types.iter().zip(&expanded).map(|(&ty, written)| written.as_deref().unwrap_or(ty)).collect();
        let variances = if self.rg_on() && !head.self_slots.is_empty()
            && !matches!(target, Ty::Ref(true, _) | Ty::Ptr(true, _))
        {
            clause.self_ty.and_then(|ty| self.rg.code_variances(self.prog, ty, &head.self_slots, head.lts.len(), 0))
        } else {
            None
        };
        let source_regions = local.and_then(|(loc, _, offset)| self.rg.locals.get(&loc)?.get(offset..))
            .or_else(|| projected.as_ref().and_then(|(_, regions, offset)| regions.get(*offset..)));
        let source_slots = source_regions.and_then(|source| {
            regionck::impl_self_regions(self.prog, clause.self_ty?, head, &substitutions, source)
        });
        let self_region = |code| source_slots.as_ref()?.iter().find_map(|&(c, region)| (c == code).then_some(region));
        let names = |region| {
            if region == regionck::STATIC { return Some("'static"); }
            self.rg.lts.iter().position(|&lt| lt == region).and_then(|i| self.rg.lt_names.get(i)).map(String::as_str)
        };
        let source_variance = |code: u8| {
            self_region(code)?;
            variances.as_ref()?.get(code as usize).copied().filter(|v| matches!(v, Var::Co | Var::Contra))
        };
        let fixed_region = |code| {
            if code == crate::types::R_STATIC { return Some("'static"); }
            if source_variance(code).is_some() { return None; }
            let region = self_region(code)?;
            if source_slots.as_ref()?.iter().any(|&(lt, actual)| lt == code && actual != region) { return None; }
            names(region)
        };
        let mut params = Vec::with_capacity(head.trait_lts.len() + types.len());
        let mut groups = Vec::with_capacity(head.trait_lts.len());
        let mut selected = Vec::<(u8, usize)>::new();
        let mut written_regions = Vec::new();
        let nested = types.iter().zip(&head.trait_args).flat_map(|(ty, codes)| {
            lifetime_positions(ty, true).map(|(_, name)| name).zip(codes)
        });
        for (name, &code) in lifetimes.iter().copied().zip(&head.trait_lts).chain(nested) {
            if name == "'_" { continue; }
            if fixed_region(code).is_some_and(|fixed| fixed != name)
                || written_regions.iter().any(|&(c, previous)| c == code && previous != name)
            {
                return None;
            }
            written_regions.push((code, name));
        }
        let mut changed = expanded.iter().any(Option::is_some);
        let mut bind = |code| {
            let actual = match fixed_region(code) {
                Some(actual) => actual,
                None if head.self_slots.contains(&code) && source_variance(code).is_none() && !(call && source_slots.is_some()) => return None,
                None => written_regions.iter().find_map(|&(c, name)| (c == code).then_some(name)).unwrap_or("'_"),
            };
            let group = if actual == "'_" {
                if code as usize >= head.lts.len() { return None; }
                let slot = groups.len();
                Some(selected.iter().find(|&&(c, _)| c == code).map_or(slot, |&(_, group)| group))
            } else {
                None
            };
            if group == Some(groups.len()) { selected.push((code, groups.len())); }
            groups.push(group);
            Some(actual)
        };
        for (i, &code) in head.trait_lts.iter().enumerate() {
            let actual = bind(code)?;
            changed |= actual != lifetimes.get(i).copied().unwrap_or("'_");
            params.push(actual.to_string());
        }
        for (i, ty) in types.iter().enumerate() {
            let spans: Vec<_> = type_lifetime_spans(ty, true).collect();
            if spans.is_empty() { params.push((*ty).to_string()); continue; }
            let codes = head.trait_args.get(i)?;
            if spans.len() != codes.len() || dyn_reference_lifetime_pairs(ty, ty).is_none() { return None; }
            let mut written = String::new();
            let mut from = 0;
            for ((_, range, name), &code) in spans.into_iter().zip(codes) {
                let actual = bind(code)?;
                if actual == name { continue; }
                written.push_str(&ty[from..range.start]);
                written.push(' ');
                written.push_str(actual);
                written.push(' ');
                from = range.end;
                changed = true;
            }
            written.push_str(&ty[from..]);
            params.push(written);
        }
        let bound_region = |code| {
            if code == crate::types::R_STATIC { return Some(DynBoundRegion::Known(regionck::STATIC)); }
            if let Some(&(_, group)) = selected.iter().find(|&&(c, _)| c == code) {
                return Some(DynBoundRegion::Slot(group));
            }
            if let Some(&(_, name)) = written_regions.iter().find(|&&(c, _)| c == code) {
                return self.rg_named_dyn_region(name).map(DynBoundRegion::Known);
            }
            if head.self_slots.contains(&code) {
                return self_region(code).map(DynBoundRegion::Known);
            }
            ((code as usize) < head.lts.len()).then_some(DynBoundRegion::Hidden(code))
        };
        let mut bounds = head.outlives.iter().map(|&(long, short)| Some((bound_region(long)?, bound_region(short)?)))
            .collect::<Option<Vec<_>>>()?;
        if let Some(source) = &source_slots {
            for &(code, actual) in source {
                let variance = source_variance(code).unwrap_or(Var::Inv);
                if !call && variance == Var::Inv { continue; }
                let Some(selected) = bound_region(code) else { continue; };
                let actual = DynBoundRegion::Known(actual);
                // Shared coercions may vary the source's own region slots.
                // A call's invariant slots still need equality even when the
                // inferred regions have no name in this signature.
                if variance != Var::Contra { bounds.push((actual, selected)); }
                if variance != Var::Co { bounds.push((selected, actual)); }
            }
        }
        for &(parameter, code) in &head.ty_outlives {
            let Some(&(_, slot)) = selected.iter().find(|&&(inferred, _)| inferred == code) else { continue; };
            let regions = regionck::impl_bound_type_regions(self.prog, clause.self_ty?, head, &substitutions, parameter, source_regions)?;
            if !regions.is_empty() && !self.rg_on() { return None; }
            bounds.extend(regions.into_iter().map(|r| (DynBoundRegion::Known(r), DynBoundRegion::Slot(slot))));
        }
        let groups = groups.iter().any(Option::is_some).then_some(groups);
        let ty = if changed {
            let suffix = &obj[crate::types::dyn_autos(obj).0.len()..];
            let text = crate::parse::norm_tokens(&format!("{name}<{}>{suffix}", params.join(",")))?;
            replace_dyn_owner_inner(self.prog, target, Ty::Dyn(crate::types::intern_str(&text)))?
        } else {
            target
        };
        Some(DynCoercion { ty, groups, bounds })
    }

    /// Find the concrete local and the offset of its pointee's regions.
    /// A new borrow contributes no slot to the local's existing region tree.
    fn dyn_coercion_source_local(&self, source: &Expr) -> Option<(Loc, Ty, usize)> {
        let local = |e| {
            let Expr::Path(None, path) = strip_paren(e) else { return None };
            self.lookup(ident_of(path)?)
        };
        let Expr::Ref(mutable, referent) = source else {
            let (loc, ty) = local(source)?;
            return Some((loc, ty, usize::from(matches!(ty, Ty::Ref(..)))));
        };
        let mut operand = strip_paren(referent);
        let mut derefs = 0;
        while let Expr::Unary(op, inner, _) = operand {
            if op != "*" { return None; }
            derefs += 1;
            operand = strip_paren(inner);
        }
        let (loc, mut ty) = local(operand)?;
        let mut offset = 0;
        for _ in 0..derefs {
            ty = match ty {
                Ty::Ref(_, inner) => {
                    offset += 1;
                    *inner
                }
                Ty::Ptr(_, inner) | Ty::Box(inner) => *inner,
                _ => return None,
            };
        }
        Some((loc, Ty::Ref(*mutable, intern(ty)), offset))
    }

    /// Instantiate an elided lifetime inside a returned object binding.
    /// With a single borrowed input, a call returning Box<dyn Iterator<
    /// Item = Word<'_>> + '_> carries that input's lifetime. Verify the
    /// actual argument's region before changing the object's spelling.
    pub(super) fn elided_dyn_call_result(&mut self, e: &Expr, actual: Ty, want: Ty) -> bool {
        if !self.rg_on() { return false; }
        let Expr::Call(callee, args) = strip_paren(e) else { return false };
        let [arg] = args.as_slice() else { return false };
        let Some((formal, given)) = dyn_lifetime_texts(self.prog, want, actual) else { return false };
        let Some(pairs) = dyn_reference_lifetime_pairs(formal, given) else { return false };
        if pairs.is_empty() || !pairs.iter().all(|&(_, s)| s == "'_") { return false; }
        let Some((mut ty, _)) = self.rt_expr(callee) else { return false };
        while let Ty::Ref(_, inner) = ty { ty = *inner; }
        let Ty::Fn(sig) = ty else { return false };
        let [Ty::Ref(_, input)] = sig.params.as_slice() else { return false };
        if sig.ret != actual || regionck::count(self.prog, **input, 0) != Some(0) { return false; }
        let Some((Ty::Ref(..), regions)) = self.rt_expr(arg) else { return false };
        let [region] = regions.as_slice() else { return false };
        if !pairs.iter().all(|&(target, _)| {
            target == "'_" || self.rg_named_dyn_region(target) == Some(*region)
        }) {
            return false;
        }
        self.rg.calls.insert(e as *const Expr as usize, (want, vec![*region]));
        true
    }

    fn fixed_dyn_lifetimes_match(&self, actual: Ty, want: Ty) -> bool {
        if !self.rg_on() { return false; }
        let Some((want, actual)) = dyn_lifetime_texts(self.prog, want, actual) else { return false };
        let Some(pairs) = dyn_reference_lifetime_pairs(want, actual) else { return false };
        if pairs.is_empty() { return false; }
        let outlives = |long, short| {
            if long == short || long == regionck::STATIC { return true; }
            let mut seen = vec![long];
            let mut at = 0;
            while let Some(&current) = seen.get(at) {
                for &(a, b) in &self.rg.known {
                    if a != current { continue; }
                    if b == short { return true; }
                    if !seen.contains(&b) { seen.push(b); }
                }
                at += 1;
            }
            false
        };
        pairs.into_iter().all(|(want, actual)| {
            self.rg_named_dyn_region(want).zip(self.rg_named_dyn_region(actual)).is_some_and(|(a, b)| {
                outlives(a, b) && outlives(b, a)
            })
        })
    }

    fn inferred_dyn_coercion_matches(&mut self, e: &Expr, t: Ty, want: Ty) -> bool {
        if self.fixed_dyn_lifetimes_match(t, want) { return true; }
        let Some(DynCoercion { ty: actual, groups, bounds }) = self.dyn_coercion_lifetimes(e, t) else { return false; };
        let mut desired = Vec::new();
        if let Some(groups) = groups {
            let Some(names) = self.match_dyn_slots(actual, want, &groups, value_pos(e)) else { return false; };
            desired = names;
        } else if actual != want && !self.fixed_dyn_lifetimes_match(actual, want) {
            return false;
        }
        self.rg_dyn_coercion_bounds(&bounds, None, &desired, value_pos(e));
        true
    }

    fn match_dyn_slots(&mut self, actual: Ty, want: Ty, groups: &[Option<usize>], sp: Sp) -> Option<Vec<&'static str>> {
        if !self.elided_dyn_instance(actual, want) { return None; }
        let (pattern, _) = dyn_lifetime_texts(self.prog, want, actual)?;
        let (_, args) = dyn_type_arguments(pattern)?;
        let desired: Vec<_> = dyn_argument_regions(&args, &args).into_iter().map(|(_, expected, _)| expected).collect();
        if desired.len() != groups.len() { return None; }
        let mut equalities = Vec::new();
        for (slot, group) in groups.iter().enumerate() {
            let Some(group) = group else { continue };
            let (a, b) = (desired[slot], desired[*group]);
            if a == b { continue; }
            if !self.rg_on() { return None; }
            equalities.push((self.rg_named_dyn_region(a)?, self.rg_named_dyn_region(b)?));
        }
        for (a, b) in equalities {
            self.rg.edge(a, b, sp);
            self.rg.edge(b, a, sp);
        }
        Some(desired)
    }

    /// Whether got is a trait object type that elides the lifetimes want names, and want's are the fn's own (its or
    /// its impl's, or 'static): `tup as Box<dyn Trait>` returned for a `Box<dyn Trait<'t>>` (an elided lifetime in the
    /// body is one inference picks). Not a binder's of want's own (`dyn for<'b> Fn(&'b u8, &'b u8)`)
    #[cold]
    pub fn elided_dyn_instance(&self, got: Ty, want: Ty) -> bool {
        let Some((want, got)) = dyn_lifetime_texts(self.prog, want, got) else { return false };
        let Some((wanted_name, wanted)) = dyn_type_arguments(want) else { return false };
        let Some((given_name, given)) = dyn_type_arguments(got) else { return false };
        let (wl, wt) = wanted.split_at(wanted.iter().take_while(|s| s.starts_with('\'')).count());
        let (gl, gt) = given.split_at(given.iter().take_while(|s| s.starts_with('\'')).count());
        if wanted_name != given_name || wt.len() != gt.len() || (!gl.is_empty() && gl.len() != wl.len())
            || wt.iter().zip(gt).any(|(expected, given)| expected != given && dyn_reference_lifetime_pairs(expected, given).is_none())
        {
            return false;
        }
        let own = self.prog.sigs.get(self.rg.base as usize).and_then(|s| s.regions.as_deref()).map(|r| r.lts.as_slice()).unwrap_or(&[]);
        let pairs = dyn_argument_regions(&wanted, &given);
        !pairs.is_empty() && pairs.into_iter().all(|(_, expected, given)| {
            expected == given || given == "'_" && (expected == "'static" || own.iter().any(|n| n == expected))
        })
    }

    /// Whether two types differ only in the lifetimes their names show (`dyn Foo<Bar = &'a u32>` and `.. &'static u32>`)
    pub fn apart_in_lifetimes(&self, a: Ty, b: Ty) -> bool {
        let (x, y) = (self.prog.tn(a), self.prog.tn(b));
        if !x.contains('\'') && !y.contains('\'') {
            return false;
        }
        without_lifetimes(&x) == without_lifetimes(&y)
    }

    pub(crate) fn edition(&self) -> u16 {
        self.edition
    }

    pub(crate) fn resolve_body_ty(&self, t: &crate::types::TySyn) -> R<Ty> {
        if let Some(decl) = self.const_owner.and_then(|ci| self.prog.const_generics.get(&ci)) {
            return match self.prog.resolve_env_bound_type(t, &decl.bounds, &self.env) {
                Ok(ty) => Ok(ty),
                Err(_) => self.resolve_body_ty_qualified(t),
            };
        }
        if let Some(sig) = self.prog.sigs.get(self.root as usize)
            && let Some(q) = self.prog.qualify_body_projections(t, &sig.generics)
        {
            return self.resolve_body_ty_qualified(&q);
        }
        self.resolve_body_ty_qualified(t)
    }

    fn resolve_body_ty_qualified(&self, t: &crate::types::TySyn) -> R<Ty> {
        if let Some(trait_name) = self.prog.sigs.get(self.root as usize).and_then(|sig| sig.trait_of.as_deref()) {
            return self.prog.resolve_trait_body_type(t, trait_name, &self.env, self.edition());
        }
        match self.prog.resolve_env_edition(t, &self.env, self.edition()) {
            // (an instance's `H::Future` that the type H is given has no impl for alone: the projection of H's bound,
            // with the bound's arguments, as the signature reads it, `let f: H::Future` of `H: Handler<T, S>` given a
            // closure, whose impl `Handler<((),), S> for F` leaves S to the trait's arguments)
            Err(e) if !self.env.params.is_empty() && e.starts_with("cannot find associated type `") => {
                let generics = &self.prog.sigs[self.root as usize].generics;
                self.prog.resolve_env_bound_type(t, generics, &self.env).map_err(|_| e)
            }
            r => r,
        }
    }

    /// 書かれた型 (`Self` と型パラメータは env から)
    fn parse_let_ty(&self, written: &crate::parse::Ty, stmt: &crate::parse::Stmt) -> R<Ty> {
        if let crate::parse::Ty::Array(elem, length) = written
            && crate::ast_types::infer_array_len(length)
        {
            let Some(Ty::Array(inferred_element, n)) = self.lets.get(&crate::ast_infer::stmt_key(stmt)).copied()
                .filter(|t| matches!(t, Ty::Array(_, n) if *n < crate::types::CONST_LEN_BASE))
            else {
                return err(SP, "cannot infer the array length (E0284)");
            };
            let elem = self.parse_ty(elem)?;
            let elem = fill_let_holes(self.prog, elem, *inferred_element);
            return Ok(Ty::Array(intern(elem), n));
        }
        self.parse_ty(written).map_err(|e| {
            if let crate::parse::Ty::Path(None, p) = written
                && let Some(seg) = p.segs.last()
                && let Some(name) = e.strip_prefix("missing generics for `").and_then(|m| m.strip_suffix('`'))
                && name == seg.name && seg.args.is_empty()
                && let Some(&id) = self.prog.struct_index.get(name)
            {
                let kind = if self.prog.structs[id as usize].is_enum { "enum" } else if self.prog.unions.contains(name) { "union" } else { "struct" };
                return self.at(p.pos, format!("missing generics for {kind} `{name}` (E0107)"));
            }
            e
        })
    }

    #[cold]
    fn check_assoc_local_sized(&self, ty: Ty, pos: Sp) -> R<()> {
        if let Ty::Struct(sid) = ty
            && self.prog.maybe_unsized(ty) && self.prog.assoc_placeholder_of(sid).is_some()
        {
            let name = crate::traits::display_ty(self.prog, ty);
            return Err(self.at(pos, format!("the size for values of type `{name}` {UNSIZED_ASSOC_LOCAL}")));
        }
        Ok(())
    }

    /// `let _: Self::Baz` in an inherent impl's method: an associated type only a trait gives, E0223
    fn self_projection_err(&self, t: &crate::parse::Ty) -> R<()> {
        if self.user_code && self.const_depth == 0 && let Some(sig) = self.prog.sigs.get(self.root as usize)
            && sig.self_ty.is_some() && sig.impl_trait.is_none() && sig.trait_of.is_none()
            && let Some(m) = crate::ast_summary::self_projection(t)
        {
            return Err(format!("ambiguous associated type `{m}`: use fully-qualified syntax, `<Self as Trait>::{m}` (E0223)"));
        }
        Ok(())
    }

    pub fn parse_ty(&self, t: &crate::parse::Ty) -> R<Ty> {
        // A type parameter shadows an unqualified primitive of the
        // same name. Qualified paths still resolve to the primitive.
        if let crate::parse::Ty::Path(None, path) = t && !path.global
            && let Some(name) = ident_of(path)
            && !self.env.params.is_empty() && Ty::prim(name).is_some()
            && let Some((_, ty)) = self.env.params.iter().find(|(n, _)| n == name)
        {
            return Ok(*ty);
        }
        // (a plain name, the most common, writes no arguments)
        if self.user_code && !matches!(t, crate::parse::Ty::Path(None, p) if p.segs.iter().all(|s| s.args.is_empty())) {
            self.lifetime_args_order(t, 0)?;
        }
        self.self_projection_err(t)?;
        let ts = crate::ast_types::tysyn(t, Some(&crate::types::TySyn::Named("Self".into()))).map_err(|e| self.item_line_err(e))?;
        let r = self.resolve_body_ty(&ts).map_err(|e| self.local_len_err(t, e))?;
        // (E0277: a type written in the program's code that puts a maybe-unsized type where only a sized one may be:
        // `Foo<T>` of a `T: ?Sized` with `struct Foo<T>`, `Vec<str>`, `[[u8]; 2]`)
        if self.user_code && self.inline_depth == 0 {
            if let Some(bad) = self.prog.sized_wf(r, 0) {
                let n = crate::traits::display_ty(self.prog, bad);
                return Err(format!("the size for values of type `{n}` cannot be known at compilation time {}", crate::traits::SOLVED_NO));
            }
        }
        Ok(r)
    }

    /// E0435 of an array type whose length names a local, `let n = 3; let a: [u8; n];`, at the name (the program's
    /// "cannot find constant `n`" otherwise)
    #[cold]
    #[inline(never)]
    fn local_len_err(&self, t: &crate::parse::Ty, e: String) -> String {
        use crate::parse::Ty as T;
        let Some(n) = e.strip_prefix("cannot find constant `").and_then(|r| r.strip_suffix('`')) else { return e };
        if !self.user_code || self.lookup(n).is_none() {
            return e;
        }
        fn find(t: &T, n: &str) -> Option<Sp> {
            match t {
                T::Array(el, len) => match strip_paren(len) {
                    Expr::Path(None, p) if ident_of(p) == Some(n) => Some(p.pos),
                    _ => find(el, n),
                },
                T::Ref(_, _, x) | T::Ptr(_, x) | T::Slice(x) => find(x, n),
                T::Tuple(ts) => ts.iter().find_map(|x| find(x, n)),
                _ => None,
            }
        }
        match find(t, n) {
            Some(sp) => self.at(sp, "attempt to use a non-constant value in a constant (E0435)".to_string()),
            None => e,
        }
    }

    /// マクロの引数。型推論が読んだものがあればその構文木 (型の記録がある)、なければ読み直す
    pub fn macro_args_of(&self, g: &str) -> Option<Vec<&'static Expr>> {
        if let Some(v) = self.margs.get(&(g.as_ptr() as usize)) {
            // SAFETY: margs の中身は Cx が生きている間動かない
            return Some(v.iter().map(|e| unsafe { &*(e as *const Expr) }).collect());
        }
        if let Some(&(from, skip)) = self.margs_tail.get(&(g.as_ptr() as usize))
            && let Some(v) = self.margs.get(&from)
            && v.len() > skip
        {
            // SAFETY: as above
            return Some(v[skip..].iter().map(|e| unsafe { &*(e as *const Expr) }).collect());
        }
        None
    }

    /// 書き換えで作った式をコード生成の間持っておき、その参照を返す
    /// `*x.deref_mut()` that acg makes to reach a place through Deref: the borrow checker sees a shared borrow
    /// (as for `index_mut`)
    pub(crate) fn deref_shared(&mut self, d: &Expr) {
        if self.bk.place_mut {
            return;
        }
        if let Expr::Unary(_, c, _) = d {
            self.bk.shared_recv = &**c as *const Expr as usize;
        }
    }

    pub fn keep_expr(&mut self, e: Expr) -> &'static Expr {
        self.keep.push(Box::new(e));
        // SAFETY: keep の Box の中身は Cx が生きている間動かない
        unsafe { &*(&**self.keep.last().unwrap() as *const Expr) }
    }

    /// Inference's records of `from`'s expressions, on those of `to`, its copy: a rewrite lowers a clone of a
    /// part, `[].as_slice().try_into()` as `(&[][..]).try_into()` (hybrid-array), whose empty array has the type
    /// inference gave the original (of a closure, its parameters' too; blocks keep theirs)
    pub fn copy_lets(&mut self, from: &Expr, to: &Expr) {
        if let Some(&t) = self.lets.get(&(from as *const Expr as usize)) {
            self.lets.entry(to as *const Expr as usize).or_insert(t);
        }
        match (from, to) {
            (Expr::Unary(_, a, _), Expr::Unary(_, b, _))
            | (Expr::Ref(_, a), Expr::Ref(_, b))
            | (Expr::RawRef(_, a), Expr::RawRef(_, b))
            | (Expr::Cast(a, _), Expr::Cast(b, _))
            | (Expr::Field(a, ..), Expr::Field(b, ..))
            | (Expr::Try(a), Expr::Try(b))
            | (Expr::Paren(a), Expr::Paren(b)) => self.copy_lets(a, b),
            (Expr::Binary(_, a, c, _), Expr::Binary(_, b, d, _))
            | (Expr::Index(a, c, _), Expr::Index(b, d, _))
            | (Expr::Repeat(a, c), Expr::Repeat(b, d)) => {
                self.copy_lets(a, b);
                self.copy_lets(c, d);
            }
            (Expr::Call(a, xs), Expr::Call(b, ys)) | (Expr::MethodCall(a, _, _, xs, _), Expr::MethodCall(b, _, _, ys, _)) => {
                self.copy_lets(a, b);
                for (x, y) in xs.iter().zip(ys) {
                    self.copy_lets(x, y);
                }
            }
            (Expr::Tuple(xs), Expr::Tuple(ys)) | (Expr::Array(xs), Expr::Array(ys)) => {
                for (x, y) in xs.iter().zip(ys) {
                    self.copy_lets(x, y);
                }
            }
            (Expr::Struct(_, xs, a), Expr::Struct(_, ys, b)) => {
                for ((_, x), (_, y)) in xs.iter().zip(ys) {
                    self.copy_lets(x, y);
                }
                if let (Some(a), Some(b)) = (a, b) {
                    self.copy_lets(a, b);
                }
            }
            (Expr::Closure(_, xs, ..), Expr::Closure(_, ys, ..)) => {
                for ((x, _), (y, _)) in xs.iter().zip(ys) {
                    if let Some(&t) = self.lets.get(&(x as *const Pat as usize)) {
                        self.lets.entry(y as *const Pat as usize).or_insert(t);
                    }
                }
            }
            _ => {}
        }
    }

    // --- メモリ操作 ------------------------------------------------------

    pub fn slot(&mut self, t: Ty) -> StackSlot {
        let (size, align) = self.prog.size_align(t);
        self.b.create_stack_slot(size.max(1), align.max(1))
    }

    /// 一時領域を確保してそのアドレスを返す
    pub fn temp(&mut self, t: Ty) -> Value {
        let ss = self.slot(t);
        self.b.ins().stack_addr(PTR, ss, 0)
    }

    /// 呼び出しの戻り値の一時領域 (fresh に入れる)
    pub fn temp_fresh(&mut self, t: Ty) -> Value {
        let ss = self.slot(t);
        let a = self.b.ins().stack_addr(PTR, ss, 0);
        if !no_fresh() {
            self.fresh.insert(a.0, ss);
        }
        a
    }

    /// v がまだ誰も使っていない一時領域なら、そのスロット (取り出す: 2 度目からはコピーする)。
    /// drop の予定に入っているもの (文の終わりで drop する一時値) は使わない
    pub fn take_fresh(&mut self, v: Value) -> Option<StackSlot> {
        let ss = *self.fresh.get(&v.0)?;
        self.fresh.remove(&v.0);
        if self.temps.iter().chain(self.owned.iter()).any(|o| o.loc == Loc::Ptr(v)) {
            return None;
        }
        Some(ss)
    }

    pub fn addr_plus(&mut self, a: Value, off: i32) -> Value {
        if off == 0 { a } else { self.b.ins().iadd_imm_s(a, off as i64) }
    }

    /// struct のコピー
    /// a call of a libc function by its symbol (`memcpy` / `memset`), with one pointer-sized result
    pub(crate) fn libc_call(&mut self, name: &str, args: &[Value]) {
        let f = self.b.import_function(name, vec![PTR]);
        self.b.ins().call(f, args);
    }

    fn global_hook(&self, name: &str) -> Option<u32> {
        let id = *self.prog.index.get(name)?;
        self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.prelude_from).then_some(id)
    }

    fn alloc_box(&mut self, size: Value, align: u32) -> R<Value> {
        if let Some(id) = self.global_hook("__exr_global_box_alloc") {
            let f = self.fref(id, &self.prog.sigs[id as usize].clone());
            let a = self.b.ins().iconst(types::I64, align as i64);
            let call = self.b.ins().call(f, &[size, a]);
            return Ok(self.b.inst_results(call)[0]);
        }
        if align > 16 {
            return Ok(self.alloc_overaligned_box(size, align));
        }
        let Some(&alloc) = self.prog.index.get(crate::prelude::BOX_ALLOC) else {
            return Err("internal: the allocator is missing from the prelude".into());
        };
        let sig = self.prog.sigs[alloc as usize].clone();
        let function = self.fref(alloc, &sig);
        let call = self.b.ins().call(function, &[size]);
        Ok(self.b.inst_results(call)[0])
    }

    /// Heap storage for a Box whose value needs more than malloc's alignment.
    /// `size` is a multiple of `align`, except that empty values may request one byte.
    #[cold]
    fn alloc_overaligned_box(&mut self, size: Value, align: u32) -> Value {
        let alignment = self.b.ins().iconst(types::I64, align as i64);
        let size = self.b.ins().umax(size, alignment);
        let alloc = self.b.import_function("aligned_alloc", vec![PTR]);
        let call = self.b.ins().call(alloc, &[alignment, size]);
        let ptr = self.b.inst_results(call)[0];
        let failure = self.b.create_block();
        let allocated = self.b.create_block();
        self.b.set_cold_block(failure);
        self.b.ins().brif(ptr, allocated, &[], failure, &[]);
        self.b.switch_to_block(failure);
        let abort = self.b.import_function("abort", vec![]);
        self.b.ins().call(abort, &[]);
        self.b.ins().trap(TrapCode::unwrap_user(4));
        self.b.switch_to_block(allocated);
        ptr
    }

    pub fn copy(&mut self, dst: Value, src: Value, t: Ty) {
        self.copy_at(dst, src, t, 0, 0);
    }

    // --- the machine form of calls (a fat pointer in its two words) ----------

    /// The machine arguments of a call by sig whose arguments in acg's form are cv (the result's place first when
    /// is_sret, then one value per parameter that has one): a fat pointer's pair is loaded into its two words, and
    /// a register-returned result's place is left out and filled by [`Cx::abi_result`].
    pub(crate) fn abi_args(&mut self, sig: &FnSig, cv: &[Value]) -> Vec<Value> {
        let mut cv = cv.iter().copied();
        let mut out = Vec::with_capacity(cv.len() + 2);
        if is_sret(sig) {
            let dst = cv.next().expect("internal: the result's place is missing");
            if abi_sret(sig, c_scalar_result(self.prog, sig)) {
                out.push(dst);
            }
        }
        for &p in &sig.params {
            if !p.is_agg() && clif_ty(p).is_none() {
                continue;
            }
            let Some(v) = cv.next() else { break };
            if p.is_fat() {
                let d = self.load_pointer_word(v, 0);
                let m = self.load_fat_metadata(v, 0);
                out.extend([d, m]);
            } else {
                out.push(v);
            }
        }
        // (values past the parameters: a variadic C fn's)
        out.extend(cv);
        out
    }

    /// Store a register-returned aggregate in the caller's result place.
    pub(crate) fn abi_result(&mut self, call: Inst, sig: &FnSig, cv: &[Value]) {
        if sig.ret.is_fat() && !sig.is_main {
            let r = self.b.inst_results(call).to_vec();
            self.store_fat_parts(cv[0], r[0], r[1]);
        } else if c_scalar_result(self.prog, sig).is_some() {
            let value = self.b.inst_results(call)[0];
            self.b.ins().store(mf(), value, cv[0], 0);
        }
    }

    /// A direct call of f by sig, with its arguments in acg's form (see [`Cx::abi_args`])
    pub(crate) fn call_abi(&mut self, f: FuncRef, sig: &FnSig, cv: &[Value]) -> Inst {
        if !has_fat(sig) && c_scalar_result(self.prog, sig).is_none() {
            return self.b.ins().call(f, cv);
        }
        let args = self.abi_args(sig, cv);
        let call = self.b.ins().call(f, &args);
        self.abi_result(call, sig, cv);
        call
    }

    /// The parameters of the function being lowered by sig, in acg's form: a fat pointer's two words are stored in a
    /// slot of the frame and given as its address, and a fat result gets a place of its own (the first, as for
    /// is_sret; [`Cx::return_place`] returns what it holds). Call it in the entry block.
    pub(crate) fn entry_params(&mut self, sig: &FnSig) -> Vec<Value> {
        let scalar_result = c_scalar_result(self.prog, sig);
        if c_entry(self.prog, sig) {
            return self.c_entry_params(sig);
        }
        if !has_fat(sig) && scalar_result.is_none() {
            return self.b.func_params();
        }
        let mut ps = self.b.func_params().into_iter();
        let mut out = Vec::with_capacity(sig.params.len() + 1);
        if is_sret(sig) {
            out.push(if abi_sret(sig, scalar_result) { ps.next().expect("internal: the result's place is missing") } else { self.temp(sig.ret) });
        }
        for &p in &sig.params {
            if p.is_fat() {
                let (Some(d), Some(m)) = (ps.next(), ps.next()) else { break };
                let a = self.temp(p);
                self.store_fat_parts(a, d, m);
                out.push(a);
            } else if p.is_agg() || clif_ty(p).is_some() {
                let Some(v) = ps.next() else { break };
                out.push(v);
            }
        }
        out
    }

    /// The parameters of a c_entry fn from its C ones (c_entry_layout): a scalar as it is (a float given as its bits
    /// back to its type), a struct's parts stored in a slot of the frame of whole eightbytes, its address
    fn c_entry_params(&mut self, sig: &FnSig) -> Vec<Value> {
        let layout = c_entry_layout(self.prog, sig);
        let values = self.b.func_params();
        let mut out = Vec::with_capacity(sig.params.len() + 1);
        // Internally the body writes an aggregate into a place. The
        // caller supplies no such argument for a register result.
        if is_sret(sig) {
            out.push(self.temp(sig.ret));
        }
        for (i, &pt) in sig.params.iter().enumerate() {
            if !pt.is_agg() && clif_ty(pt).is_none() {
                continue;
            }
            let parts: Vec<(CEntryPart, Value)> = layout.iter().zip(&values).filter(|(p, _)| p.param == Some(i)).map(|(p, &v)| (*p, v)).collect();
            if !pt.is_agg() {
                let Some(&(part, v)) = parts.first() else { continue };
                out.push(match part.float_bits {
                    Some(f) => self.b.ins().bitcast(f, mf(), v),
                    None => v,
                });
                continue;
            }
            let words = self.prog.size_align(pt).0.div_ceil(8).max(1);
            let slot = self.temp(Ty::Array(intern(Ty::U64), words));
            for (k, (_, v)) in parts.into_iter().enumerate() {
                self.b.ins().store(mf(), v, slot, 8 * k as i32);
            }
            out.push(slot);
        }
        out
    }

    /// Returns from the function being lowered the result of type ret held at v (its place, for an is_sret result):
    /// a fat pointer's two words, else nothing (the value is already in the caller's place)
    pub(crate) fn return_place(&mut self, v: Value, ret: Ty) {
        if ret.is_fat() {
            let d = self.load_pointer_word(v, 0);
            let m = self.load_fat_metadata(v, 0);
            self.b.ins().return_(&[d, m]);
        } else {
            self.b.ins().return_(&[]);
        }
    }

    /// src + so にある t を dst + doff に写す。struct (enum でない) はフィールドごとにその型で写す
    /// (minclif がスタックの struct のフィールドをレジスタに置けるように: 読み書きの幅をフィールドと揃える)
    fn copy_at(&mut self, dst: Value, src: Value, t: Ty, doff: u32, soff: u32) {
        if let Ty::Struct(sid) = t {
            let sd = &self.prog.structs[sid as usize];
            if !sd.is_enum && sd.generics.is_empty() && sd.fields.len() <= 16 {
                let fs = sd.fields.clone();
                for (_, ft, off) in fs {
                    self.copy_at(dst, src, ft, doff + off, soff + off);
                }
                return;
            }
        }
        // (スカラーの小さい配列は要素ごと: 要素の幅で読み書きする)
        if let Ty::Array(e, n) = t {
            if n <= 16 && !e.is_agg() && !e.is_fat() && clif_ty(*e).is_some() {
                let (es, _) = self.prog.size_align(*e);
                for i in 0..n {
                    self.copy_at(dst, src, *e, doff + i * es, soff + i * es);
                }
                return;
            }
        }
        if !t.is_agg() && !t.is_fat() {
            if let Some(ct) = clif_ty(t) {
                let storage_type = self.scalar_storage_type(t, ct);
                let v = self.b.ins().load(storage_type, mf(), src, soff as i32);
                self.b.ins().store(mf(), v, dst, doff as i32);
            }
            return;
        }
        let (size, _) = self.prog.size_align(t);
        // (a large value: one libc memcpy, not a load and a store per word)
        if size > BIG_COPY {
            let d = if doff == 0 { dst } else { self.b.ins().iadd_imm(dst, doff as i64) };
            let s = if soff == 0 { src } else { self.b.ins().iadd_imm(src, soff as i64) };
            let n = self.b.ins().iconst(types::I64, size as i64);
            self.libc_call("memcpy", &[d, s, n]);
            return;
        }
        let mut off = 0;
        for (n, ty) in [(8, types::I64), (4, types::I32), (2, types::I16), (1, types::I8)] {
            while off + n <= size {
                let v = self.b.ins().load(ty, mf(), src, (soff + off) as i32);
                self.b.ins().store(mf(), v, dst, (doff + off) as i32);
                off += n;
            }
        }
    }

    pub fn loc_value(&mut self, l: Loc) -> Option<Value> {
        match l {
            Loc::Var(v) => Some(self.b.use_var(v)),
            Loc::Slot(ss) if self.prog.target.is_wasm() => {
                let addr = self.b.ins().stack_addr(PTR, ss, 0);
                Some(self.load_pointer_word(addr, 0))
            }
            Loc::Slot(ss) => Some(self.b.ins().stack_load(PTR, ss, 0)),
            Loc::Ptr(a) => Some(self.load_pointer_word(a, 0)),
            Loc::Zst(_) | Loc::ForTail(_) => None,
        }
    }

    pub fn loc_addr(&mut self, l: Loc) -> Option<Value> {
        match l {
            Loc::Slot(ss) => Some(self.b.ins().stack_addr(PTR, ss, 0)),
            Loc::Ptr(v) => Some(v),
            Loc::Var(_) | Loc::Zst(_) | Loc::ForTail(_) => None,
        }
    }

    fn stores_word_narrowly(&self, ty: Ty) -> bool {
        self.prog.target.is_wasm() && ty.is_pointer_sized() && !ty.is_fat()
    }

    fn scalar_storage_type(&self, ty: Ty, register_type: Type) -> Type {
        if self.stores_word_narrowly(ty) { types::I32 } else { register_type }
    }

    fn load_scalar(&mut self, ty: Ty, register_type: Type, address: Value, offset: i32) -> Value {
        let storage_type = self.scalar_storage_type(ty, register_type);
        let value = self.b.ins().load(storage_type, mf(), address, offset);
        self.scalar_from_storage(ty, register_type, storage_type, value)
    }

    fn scalar_from_storage(&mut self, ty: Ty, register_type: Type, storage_type: Type, value: Value) -> Value {
        if storage_type == register_type {
            value
        } else if ty == Ty::Isize {
            self.b.ins().sextend(register_type, value)
        } else {
            self.b.ins().uextend(register_type, value)
        }
    }

    fn scalar_to_storage(&mut self, ty: Ty, value: Value) -> Value {
        if self.stores_word_narrowly(ty) {
            if !matches!(ty, Ty::Isize | Ty::Usize) {
                self.check_memory32_address(value);
            }
            self.b.ins().ireduce(types::I32, value)
        } else {
            value
        }
    }

    fn store_scalar(&mut self, ty: Ty, value: Value, address: Value, offset: i32) {
        let value = self.scalar_to_storage(ty, value);
        self.b.ins().store(mf(), value, address, offset);
    }

    fn normalize_target_integer(&mut self, ty: Ty, value: Value) -> Value {
        if self.prog.target_integer_type(ty) == ty {
            return value;
        }
        let word = self.b.ins().ireduce(types::I32, value);
        self.scalar_from_storage(ty, PTR, types::I32, word)
    }

    fn target_integer_literal(&self, ty: Ty, value: i128) -> i128 {
        match (ty, self.prog.target_integer_type(ty)) {
            (Ty::Isize, Ty::I32) => (value as i32) as i128,
            (Ty::Usize, Ty::U32) => (value as u32) as i128,
            _ => value,
        }
    }

    fn check_memory32_address(&mut self, value: Value) {
        let outside_memory32 = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, value, u32::MAX as i64);
        self.b.ins().trapnz(outside_memory32, TrapCode::unwrap_user(0));
    }

    fn load_pointer_word(&mut self, place: Value, offset: i32) -> Value {
        self.load_scalar(Ty::Usize, PTR, place, offset)
    }

    fn load_fat_metadata(&mut self, place: Value, offset: i32) -> Value {
        self.load_pointer_word(place, offset + self.prog.pointer_size() as i32)
    }

    fn store_fat_parts(&mut self, place: Value, data: Value, metadata: Value) {
        if self.prog.target.is_wasm() {
            self.check_memory32_address(data);
            self.check_memory32_address(metadata);
        }
        self.store_scalar(Ty::Usize, data, place, 0);
        self.store_scalar(Ty::Usize, metadata, place, self.prog.pointer_size() as i32);
    }

    pub fn read(&mut self, p: Place) -> V {
        match p {
            Place::Var(v, t) => (Some(self.b.use_var(v)), t),
            Place::Zst(t) => (None, t),
            Place::Mem(a, o, t) if t.is_agg() => (Some(self.addr_plus(a, o)), t),
            Place::Mem(a, o, t) => match clif_ty(t) {
                Some(ct) => (Some(self.load_scalar(t, ct, a, o)), t),
                None => (None, t),
            },
        }
    }

    pub fn write(&mut self, p: Place, v: Option<Value>) {
        let Some(v) = v else { return };
        match p {
            Place::Var(var, _) => self.b.def_var(var, v),
            Place::Zst(_) => {}
            Place::Mem(a, o, t) if t.is_agg() => {
                let dst = self.addr_plus(a, o);
                self.copy(dst, v, t);
            }
            Place::Mem(a, o, t) => self.store_scalar(t, v, a, o),
        }
    }

    // --- 変数 -----------------------------------------------------------

    /// ローカル変数を作る。v はスカラー値か、struct ならコピー元のアドレス。
    pub fn bind(&mut self, name: String, ty: Ty, v: Option<Value>) {
        if !self.fn_aliases.is_empty() {
            self.fn_aliases.retain(|a| a.0 != name);
        }
        let loc = match ty {
            t if t.is_agg() => {
                // (呼び出しの戻り値の一時領域はそのまま変数の場所にする)
                if let Some(ss) = v.and_then(|v| self.take_fresh(v)) {
                    Loc::Slot(ss)
                } else {
                    let ss = self.slot(ty);
                    let dst = self.b.ins().stack_addr(PTR, ss, 0);
                    if let Some(v) = v {
                        self.copy(dst, v, ty);
                    }
                    Loc::Slot(ss)
                }
            }
            _ => match clif_ty(ty) {
                None => Loc::Zst(self.bk.fresh_zst()),
                Some(_) if self.addr_taken.contains(&name) || self.cleanup_head.is_some() && self.needs_drop(ty) => {
                    let ss = self.slot(ty);
                    if let Some(v) = v {
                        if self.stores_word_narrowly(ty) {
                            let address = self.b.ins().stack_addr(PTR, ss, 0);
                            self.store_scalar(ty, v, address, 0);
                        } else {
                            self.b.ins().stack_store(v, ss, 0);
                        }
                    }
                    Loc::Slot(ss)
                }
                Some(ct) => {
                    let var = self.b.declare_var(ct);
                    if let Some(v) = v {
                        self.b.def_var(var, v);
                    }
                    Loc::Var(var)
                }
            },
        };
        let initialized = !self.bk.uninit_next;
        self.bk_local(loc, &name, ty);
        if self.gen_pending.as_ref().is_some_and(|p| p.0 == name && p.1 == self.scopes.len()) {
            if let Some((_, _, g)) = self.gen_pending.take() {
                self.gen_lets.push((loc, g));
            }
        }
        if self.gen_iter_pending.as_ref().is_some_and(|p| p.0 == name && p.1 == self.scopes.len()) {
            if let Some((_, _, item)) = self.gen_iter_pending.take() {
                self.gen_iter_lets.push((loc, item));
            }
        }
        if self.not_param_pending.as_ref().is_some_and(|p| p.0 == name && p.1 == self.scopes.len()) {
            self.not_param_pending = None;
            self.not_param_lets.push(loc);
        }
        self.scopes.last_mut().unwrap().push((name, loc, ty));
        if self.needs_drop(ty) {
            self.owned_binds += 1;
            self.own_local(loc, ty, initialized);
        }
    }

    /// Under the rerun after an inference failure: a local whose type the fallback left `!`, called, or a method or field
    /// of it read, where rustc must know the type first and reports E0282 there, before a later mismatch (fallback of
    /// `let mut closure0 = None;` and `match closure0.take() { Some(c) => c(), .. }`): an error the rerun does not take.
    #[cold]
    #[inline(never)]
    pub(crate) fn fallback_never_use(&self, e: &Expr) -> R<()> {
        if let Expr::Path(None, p) = strip_paren(e)
            && let Some((_, t)) = ident_of(p).and_then(|n| self.lookup(n))
            && self.strip_refs(t) == Ty::Never
        {
            return Err(self.at(err_pos(e), "type annotations needed".into()));
        }
        Ok(())
    }

    pub fn lookup(&self, name: &str) -> Option<(Loc, Ty)> {
        // (plain loops: a `flat_map` over the scopes costs more per name, and most lookups of a function's names miss)
        for s in self.scopes.iter().rev() {
            for (n, l, t) in s.iter().rev() {
                if n.len() == name.len() && n.as_bytes() == name.as_bytes() {
                    return Some((*l, *t));
                }
            }
        }
        None
    }

    /// E0320 of a fn's result or parameters, the result first, as rustc's return place
    #[inline(never)]
    fn sig_dropck(&mut self, f: &ItemFn, sig: &FnSig) -> R<()> {
        let recv = f.sig.recv.is_some() as usize;
        let written = |k: usize| if sig.params.len() == f.sig.params.len() + recv { k.checked_sub(recv).and_then(|k| f.sig.params.get(k)).map(|p| &p.1) } else { None };
        let ret = f.sig.ret.as_ref().map(|r| (sig.ret, Some(r)));
        for (t, w) in ret.into_iter().chain(sig.params.iter().enumerate().map(|(k, &t)| (t, written(k)))) {
            if self.prog.dropck_overflow(t) {
                let at = w.and_then(crate::wf::pos_of).unwrap_or(f.declaration);
                return Err(self.at(at, format!("overflow while adding drop-check rules for `{}` (E0320)", self.prog.tn(t))));
            }
        }
        Ok(())
    }

    /// E0277 of a projection that the drop of the fn's result or of a parameter reaches and that does not normalize
    /// (Program::dropck_unnormalized), the result first, as rustc's return place: at the result's type; at a
    /// parameter's pattern, as rustc's, where its size does not depend on the projection (else at its type, where rustc
    /// asks the size)
    #[inline(never)]
    fn sig_dropck_projection(&self, f: &ItemFn, sig: &FnSig) -> R<()> {
        let recv = f.sig.recv.is_some() as usize;
        let written = |k: usize| if sig.params.len() == f.sig.params.len() + recv { k.checked_sub(recv).and_then(|k| f.sig.params.get(k)) } else { None };
        let ret = f.sig.ret.as_ref().map(|r| (sig.ret, None, Some(r)));
        for (t, p, w) in ret.into_iter().chain(sig.params.iter().enumerate().map(|(k, &t)| (t, written(k).map(|p| &p.0), written(k).map(|p| &p.1)))) {
            if let Some((base, tr, sized)) = self.prog.dropck_unnormalized(t) {
                let ty_at = w.and_then(crate::wf::pos_of);
                let at = match (p, ty_at) {
                    (Some(p), Some(at)) if !sized => pattern_before_type(p, w, at).unwrap_or(at),
                    _ => ty_at.unwrap_or(f.declaration),
                };
                return Err(self.at(at, dropck_projection_msg(self.prog, base, &tr, sized.then_some(t))));
            }
        }
        Ok(())
    }

    /// E0320 of a `let`: at its pattern, or at its value where it binds none (`let _ = ..`, a temporary's)
    #[inline(never)]
    fn let_dropck(&mut self, st: &Stmt) -> R<()> {
        if let Stmt::Let(pat, ann_ty, init, _, let_at) = st
            && let Some(t) = self.lets.get(&crate::ast_infer::stmt_key(st)).copied().or_else(|| ann_ty.as_ref().and_then(|a| self.parse_ty(a).ok()))
            && self.prog.dropck_overflow(t)
        {
            let at = match (pat, init) {
                (Pat::Wild, Some(i)) => expr_start(i),
                _ => *let_at,
            };
            return Err(self.at(at, format!("overflow while adding drop-check rules for `{}` (E0320)", self.prog.tn(t))));
        }
        // (E0277 of a projection its drop reaches that does not normalize, Program::dropck_unnormalized: at its
        // pattern, as rustc's)
        if let Stmt::Let(pat, ann_ty, init, _, let_at) = st
            && self.check_unsized_assoc_locals
            && self.env_rigid
            && self.inline_depth == 0
            && let Some(t) = self.lets.get(&crate::ast_infer::stmt_key(st)).copied().or_else(|| ann_ty.as_ref().and_then(|a| self.parse_ty(a).ok()))
            && let Some((base, tr, sized)) = self.prog.dropck_unnormalized(t)
        {
            // (the pattern: after `let `, as at_pat_at's)
            let at = match (pat, init) {
                (Pat::Wild, Some(i)) => expr_start(i),
                _ if let_at.line != 0 => Sp { line: let_at.line, col: let_at.col + 4 },
                _ => *let_at,
            };
            return Err(self.at(at, dropck_projection_msg(self.prog, base, &tr, sized.then_some(t))));
        }
        Ok(())
    }

    /// E0277 of a `let` that makes a trait object of the program's of a fn item, `let _x: &dyn Foo = &main;` with `impl
    /// Foo for fn()`: the item's own type, which no impl can name, is not the fn pointer type. Only a blanket impl could
    /// give it the trait (traits/fn-pointer/suggest-wrap-parens)
    #[inline(never)]
    fn let_fn_item_object(&self, st: &Stmt) -> R<()> {
        let Stmt::Let(_, Some(crate::parse::Ty::Ref(_, _, object)), Some(init), _, _) = st else { return Ok(()) };
        let (crate::parse::Ty::Dyn(bounds), Expr::Ref(_, value)) = (&**object, strip_paren(init)) else { return Ok(()) };
        let Some(item) = self.fn_item(strip_paren(value)) else { return Ok(()) };
        let sig = &self.prog.sigs[item as usize];
        if sig.is_generic() || sig.has_self {
            return Ok(());
        }
        let unmet = bounds.iter().find_map(|b| match b {
            crate::parse::Bound::Trait(_, p) => p.segs.last().map(|s| s.name.as_str()).filter(|tr| {
                self.prog.tdb.user.contains(*tr) && !self.prog.blanket_traits.contains(*tr) && !self.prog.blanket_bounds.contains_key(*tr)
            }),
            _ => None,
        });
        let Some(tr) = unmet else { return Ok(()) };
        let params: Vec<String> = sig.params.iter().map(|&t| self.prog.tn(t)).collect();
        let ret = if sig.ret == Ty::Unit { String::new() } else { format!(" -> {}", self.prog.tn(sig.ret)) };
        let name = self.prog.names[item as usize].rsplit("::").next().unwrap_or("");
        let unsafety = if sig.is_unsafe { "unsafe " } else { "" };
        // (solved: no type parameter is in it, so an uncalled generic fn's placeholder instance reports it too)
        Err(self.at(expr_start(init), format!("the trait bound `{unsafety}fn({}){ret} {{{name}}}: {tr}` is not satisfied {}", params.join(", "), crate::traits::SOLVED_NO)))
    }

    // Match a projection on a borrowed parameter without erasing the
    // lifetime of the receiver. <&'static T as A>::X: Sized does not prove
    // Sized for an arbitrary <&'a T as A>::X moved out of a box.
    fn check_sized_projection_regions(&self, f: &ItemFn) -> R<()> {
        use crate::parse::{Ty as P, Bound, GArg};
        fn projection(t: &P) -> Option<(&str, bool, &str, &str, &str)> {
            let P::Path(Some(base), p) = t else { return None };
            let P::Ref(Some(lt), m, inner) = base.as_ref() else { return None };
            let P::Path(None, ty) = inner.as_ref() else { return None };
            let [tr, member] = p.segs.as_slice() else { return None };
            if !tr.args.is_empty() || !member.args.is_empty() { return None; }
            Some((lt, *m, ident_of(ty)?, &tr.name, &member.name))
        }
        if self.prog.struct_index.contains_key("Box") { return Ok(()); }
        let preds = &f.sig.generics.preds;
        for (pat, ty) in &f.sig.params {
            let (Pat::Ident(false, _, name, None), P::Path(None, p)) = (pat, ty) else { continue };
            let Some(seg) = p.segs.last().filter(|s| s.name == "Box") else { continue };
            let [GArg::Ty(inner)] = seg.args.as_slice() else { continue };
            let Some((lt, m, base, tr, member)) = projection(inner) else { continue };
            if lt == "'static" || lt == "'_" || !self.prog.assoc_bounds_of(tr, member)
                .is_some_and(|bs| self.prog.tdb.assoc_may_be_unsized(bs)) { continue; }
            let mut needs_static = false;
            for (subject, bounds) in preds {
                if let Some((bound_lt, bm, bt, btr, bmember)) = projection(subject)
                    && (bm, bt, btr, bmember) == (m, base, tr, member)
                    && bounds.iter().any(|b| matches!(b, Bound::Trait(false, path) if ident_of(path) == Some("Sized")))
                {
                    needs_static = bound_lt == "'static";
                    if !needs_static { break; }
                }
            }
            if !needs_static || preds.iter().any(|(t, bs)| matches!(t, P::Path(None, p) if ident_of(p) == Some(lt))
                && bs.iter().any(|b| matches!(b, Bound::Lifetime(_)))) { continue; }
            for stmt in &f.block.stmts {
                let Stmt::Let(binding, _, init, _, _) = stmt else { continue };
                if let Some(Expr::Unary(op, x, span)) = init.as_ref().map(strip_paren)
                    && op == "*" && matches!(strip_paren(x), Expr::Path(None, path) if is_ident(path, name))
                    && matches!(binding, Pat::Ident(false, _, _, None))
                {
                    return Err(self.at(span.start, format!("lifetime may not live long enough: proving this value is `Sized` requires that `{lt}` must outlive `'static`")));
                }
                if crate::ast_closure::pat_binds_name_pub(binding, name) { break; }
            }
        }
        Ok(())
    }

    // In a trait method's parameter, the omitted argument of
    // <Self as Trait>::Assoc is fresh. It cannot stand for the impl's
    // early-bound lifetime in an invariant object type binding.
    fn check_object_projection_regions(&self, f: &ItemFn, sig: &FnSig) -> R<()> {
        use crate::parse::{Bound, GArg, Ty as P};
        let Some(tr) = &sig.impl_trait else { return Ok(()) };
        let Some(regions) = &sig.regions else { return Ok(()) };
        if regions.outer == 0 || regions.self_slots.is_empty() { return Ok(()); }
        let Some(decl) = self.prog.traits.get(tr).and_then(|methods| methods.iter()
            .find(|&&id| self.prog.names[id as usize].rsplit("::").next() == Some(f.sig.name.as_str())))
            .map(|&id| &self.prog.sigs[id as usize]) else { return Ok(()) };
        if !decl.regions.as_ref().is_some_and(|s| s.outer > 0) { return Ok(()); }
        for (i, (_, param)) in f.sig.params.iter().enumerate() {
            let P::Path(None, p) = param else { continue };
            let Some(seg) = p.segs.last().filter(|seg| seg.name == "Box") else { continue };
            let [GArg::Ty(P::Dyn(bounds))] = seg.args.as_slice() else { continue };
            let Some(Ty::Box(Ty::Dyn(expected))) = decl.params.get(i + usize::from(decl.has_self)) else { continue };
            for bound in bounds {
                let Bound::Trait(false, path) = bound else { continue };
                let Some(object) = path.segs.last() else { continue };
                for arg in &object.args {
                    let GArg::Bind(key, P::Path(Some(base), assoc)) = arg else { continue };
                    let [owner, item] = assoc.segs.as_slice() else { continue };
                    if &owner.name == tr && owner.args.is_empty() && matches!(base.as_ref(), P::Path(None, p) if is_ident(p, "Self"))
                        && assoc_constraints(expected).iter().any(|(name, ty)| name == key
                            && matches!(ty, crate::types::TySyn::Assoc(base, member) if member == &item.name
                                && matches!(base.as_ref(), crate::types::TySyn::Named(n) if n == "Self")))
                    {
                        return Err(self.at(assoc.pos, format!("cannot infer an appropriate lifetime for `{tr}` due to conflicting requirements (E0803)")));
                    }
                }
            }
        }
        Ok(())
    }

    fn body(&mut self, f: &ItemFn, sig: &FnSig) -> R<()> {
        if self.inline_depth == 0 && self.user_code {
            self.check_object_projection_regions(f, sig)?;
            if self.check_unsized_assoc_locals && !f.sig.generics.preds.is_empty() {
                self.check_sized_projection_regions(f)?;
            }
        }
        // (E0107: a struct or enum of the signature written with another number of lifetime arguments than it has:
        // `Foo<'_, '_, 'a>` for `struct Foo<'c, 'd>`)
        if self.user_code && self.inline_depth == 0 {
            let tps: Vec<&str> = f.sig.generics.params.iter().filter_map(|p| if let crate::parse::GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None }).collect();
            for t in f.sig.params.iter().map(|p| &p.1).chain(f.sig.ret.iter()) {
                self.sig_lt_arity(t, &tps, 0)?;
            }
        }
        // (a result or parameter whose drop-check rules never end (E0320): the result first, as rustc's return place)
        if self.user_code && self.inline_depth == 0 && !self.prog.nonregular_drop.is_empty() {
            self.sig_dropck(f, sig)?;
        }
        // (a projection the drop of the result or a parameter reaches that does not normalize, E0277: only in an
        // instance of placeholders whose bounds are all the fn's where clauses say of them (env_rigid): not where
        // one bounds a projection, `where <U::B as Backend>::User: AuthUser`, which may give the trait to U)
        if self.check_unsized_assoc_locals && self.env_rigid && self.inline_depth == 0 {
            self.sig_dropck_projection(f, sig)?;
        }
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        let mut params = self.entry_params(sig);
        // The by-value await helper owns the pending future on the suspended stack.
        if self.user_code || f.sig.name == "__exr_await" {
            self.cleanup_head = self.save_cleanup_head();
        }
        if is_sret(sig) {
            self.sret = Some(params.remove(0));
        }
        let mut params = params.into_iter();
        let mut names: Vec<String> = vec![];
        if f.sig.recv.is_some() {
            names.push("self".to_string());
        }
        for (k, (p, _)) in f.sig.params.iter().enumerate() {
            if self.user_code && !self.prog.has_mods && let Some(kind) = self.shadowed_pattern_item(p) {
                return err(SP, format!("function parameters cannot shadow {kind} (E0530)"));
            }
            names.push(param_name(k, p)?);
        }
        // (`mut x` parameters, for the borrow checker; `self` is `mut self` / `mut self: T` (not `&mut self`, whose
        // binding is not mutable))
        let mut muts: Vec<Option<bool>> = vec![];
        if let Some(r) = &f.sig.recv {
            muts.push(Some(r.starts_with("mut ")));
        }
        for (p, _) in &f.sig.params {
            muts.push(pat_mut(p));
        }
        let mut muts = muts.into_iter();
        for (name, &ty) in names.into_iter().zip(&sig.params) {
            self.bk.mut_next = muts.next().flatten();
            if !ty.is_agg() && clif_ty(ty).is_none() {
                self.bind(name, ty, None);
                continue;
            }
            let Some(v) = params.next() else {
                return Err("internal: parameter count mismatch".into());
            };
            if ty.is_agg() {
                // 呼び出し側がコピー済みなので、そのメモリをそのまま使う (値渡しの引数は呼び出された側が drop する)
                self.bk_local(Loc::Ptr(v), &name, ty);
                self.scopes.last_mut().unwrap().push((name, Loc::Ptr(v), ty));
                self.own_local(Loc::Ptr(v), ty, true);
            } else {
                self.bind(name, ty, Some(v));
            }
        }
        self.bk.params = (0..self.bk.locals.len() as u32).collect();
        // (the gate, before any work: a signature with fewer than two regions and no lifetime named has no two
        // universal regions to relate)
        // (or one region and a trait object in the result, 'static by default: `fn f(x: &u8) -> Box<dyn Tr>`)
        self.rg.eligible = self.rg.on && self.rg.closure.is_none();
        // (or, before edition 2024, one whose bounds name no lifetime (`-> impl Iterator<Item = u32>`, `+ use<>`): it
        // captures none, so its hidden type's regions are 'static too (E0700 in rustc). Not with type parameters,
        // which it captures)
        self.bk.lint_mut = self.prog.deny_unused_mut && self.user_code && self.bk_on() && self.bk.level >= 2;
        self.bk.ret_impl = matches!(&f.sig.ret, Some(crate::parse::Ty::Impl(_)));
        // (`-> impl Fn()` / `impl FnMut()`: the kind the closure the body returns must be (Cx::ret_closure_kind). Not
        // `impl AsyncFn()`: an `async move` closure's future takes what the closure holds by value, so the closure acg
        // checks may move it out of itself where rustc's lends it to the future)
        self.bk.ret_fn_kind = match &f.sig.ret {
            Some(crate::parse::Ty::Impl(bs)) if self.user_code => bs.iter().find_map(|b| match b {
                crate::parse::Bound::Trait(false, p) => p.segs.last().filter(|s| s.fn_args.is_some()).and_then(|s| match s.name.as_str() {
                    "Fn" => Some("Fn"),
                    "FnMut" => Some("FnMut"),
                    _ => None,
                }),
                _ => None,
            }),
            _ => None,
        };
        // (not a closure's body, whose result type, unwritten, is inferred: it may be a closure of its own)
        self.bk.ret_data = !self.prog.closures.contains_key(&self.rg.base) && f.sig.ret.as_ref().is_none_or(|t| ret_holds_data(t, &sig.generics, false));
        if self.user_code && self.prog.sigs[self.root as usize].is_generic()
            && let Some(ret @ crate::parse::Ty::Impl(_)) = &f.sig.ret
            && let Some(message) = self.prog.opaque_callable_error(sig.ret, ret, &self.env)
        {
            return Err(self.at(crate::wf::pos_of(ret).unwrap_or_default(), message));
        }
        // The return of `impl Fn` has a callable representation before opaque type inference.
        let fn_bound = matches!(&f.sig.ret, Some(crate::parse::Ty::Impl(bounds))
            if bounds.iter().any(|b| matches!(b, crate::parse::Bound::Trait(false, path)
                if path.segs.last().is_some_and(|seg| seg.fn_args.is_some()
                    && matches!(seg.name.as_str(), "Fn" | "FnMut" | "FnOnce")))));
        let callable_opaque = fn_bound && !self.prog.opaque.contains(&self.rg.base);
        // (also a result written `impl Future<Output = T>` that captures none, kept as `__AsyncFut<T>`: `async move {
        // let _s = s; }` holds the parameter's reference, E0700 (impl-trait/nested-return-type4.rs))
        // (not a trait's method or its impl's, whose `impl Trait` captures every lifetime in scope)
        let opaque_future = sig.impl_trait.is_none() && sig.trait_of.is_none() && f.sig.quals.iter().any(|q| q == crate::parse::OPAQUE_FUTURE);
        // (a `use<..>` list says what the result captures in every edition: `use<>` none (E0700 in 2024 too), `use<'a>`
        // only 'a, which its hidden type may hold as it may 'static. The listed lifetimes' region codes, where each is
        // the fn's own)
        let is_use = |b: &crate::parse::Bound| matches!(b, crate::parse::Bound::Trait(_, p) if p.segs.len() == 1 && p.segs[0].name == "use");
        let use_list: Option<Vec<u8>> = match &f.sig.ret {
            Some(crate::parse::Ty::Impl(bs)) => bs.iter().find(|b| is_use(b)).and_then(|b| {
                let crate::parse::Bound::Trait(_, p) = b else { return None };
                p.segs[0].args.iter().filter_map(|a| match a {
                    crate::parse::GArg::Lifetime(l) => Some(sig.regions.as_deref().and_then(|r| r.lts.iter().position(|x| x == l)).and_then(|i| u8::try_from(i).ok())),
                    _ => None,
                }).collect()
            }),
            _ => None,
        };
        let listed = use_list.clone().unwrap_or_default();
        // (a trait's method or its impl's: its `impl Trait` captures every lifetime in scope in every edition. A generic
        // impl's instance's signature does not say whose; its base's does)
        let rpitit = sig.impl_trait.is_some() || sig.trait_of.is_some()
            || self.prog.sigs.get(self.rg.base as usize).is_some_and(|b| b.impl_trait.is_some() || b.trait_of.is_some());
        self.bk.ret_no_capture = self.bk_on()
            && self.user_code
            && (self.prog.opaque.contains(&self.rg.base) || callable_opaque || opaque_future)
            && (self.edition() < 2024 && !rpitit || use_list.is_some())
            && !sig.is_generic()
            && self.rg.inst_args.is_empty()
            && (opaque_future || matches!(&f.sig.ret, Some(crate::parse::Ty::Impl(bs)) if !bs.iter().any(|b| matches!(b, crate::parse::Bound::Lifetime(l) if l == "'static"))
                && (crate::regions::captures_no_lifetime(bs)
                    || !listed.is_empty() && crate::regions::captures_no_lifetime(&bs.iter().filter(|b| !is_use(b)).cloned().collect::<Vec<_>>()))));
        let mut callable_refs = false;
        if self.bk.ret_no_capture {
            // (a parameter whose regions are all 'static: its slots write `'static`, or lifetimes bounded by it; or by a
            // lifetime the `use<..>` list names)
            if let Some(r) = sig.regions.as_deref() {
                // (through the outlives bounds: `'a: 'b, 'b: 'static`)
                let st = |c: u8| {
                    let mut seen = vec![c];
                    let mut k = 0;
                    while k < seen.len() && seen.len() < 64 {
                        let x = seen[k];
                        if x == crate::types::R_STATIC || listed.contains(&x) {
                            return true;
                        }
                        for &(a, b) in &r.outlives {
                            if a == x && !seen.contains(&b) {
                                seen.push(b);
                            }
                        }
                        k += 1;
                    }
                    false
                };
                let n = r.slots.len().saturating_sub(1);
                for (j, s) in r.slots[..n].iter().enumerate() {
                    // (a path written with no lifetime is a mark that stands for no region when its type has none
                    // (`&'static String`): the regions are the codes but those marks, as many as the type has)
                    let codes: Vec<u8> = s.iter().copied().filter(|&c| c != crate::types::R_ELIDED_ADT).collect();
                    let pt = sig.params.get(j).copied();
                    if callable_opaque {
                        // For a callable trait object, only its object lifetime and the explicit lifetimes
                        // in its arguments reach the hidden closure type. Owned values and unrelated
                        // struct fields require capture analysis at their individual projections.
                        let direct_object = match pt {
                            Some(Ty::Box(Ty::Dyn(_))) => true,
                            Some(Ty::Struct(sid)) if self.prog.is_prelude_rc(self.prog.base_of(sid)) => {
                                matches!(self.prog.structs[sid as usize].args.as_slice(), [Ty::Dyn(_)])
                            }
                            _ => false,
                        };
                        let mut slots = codes.iter().copied();
                        let object = slots.next();
                        let named = slots.next() == Some(crate::types::R_DYN_ARGS);
                        let arguments = slots.next().unwrap_or(0) as usize;
                        let non_static = |c| (c as usize) < r.lts.len() && !st(c);
                        if let Some(&local) = self.bk.params.get(j) {
                            if direct_object && (object.is_some_and(non_static) || named && slots.take(arguments).any(non_static)) {
                                self.bk.inner_params.push(local);
                            } else if matches!(pt, Some(Ty::Ref(..))) && codes.first().is_some_and(|&c| !st(c)) {
                                // (a reference: a closure that captures it, by value or through it, holds its
                                // region (`move || *x` of `x: &'a u8`))
                                callable_refs = true;
                            } else {
                                self.bk.static_params.push(local);
                            }
                        }
                        continue;
                    }
                    // (or one that holds no reference, whose trait objects write no lifetime ('static outside a
                    // reference, `Pin<Box<dyn Future<Output = ()>>>`) and whose fn pointers' regions are their own)
                    let mut rest = codes.iter().copied();
                    let mut all_static = true;
                    while let Some(c) = rest.next() {
                        match c {
                            crate::types::R_DYN_DEFAULT | crate::types::R_FN => {}
                            crate::types::R_DYN_ARGS => {
                                let k = rest.next().unwrap_or(0) as usize;
                                all_static &= rest.by_ref().take(k).all(st);
                            }
                            c if crate::types::is_bound_code(c) => {}
                            c => all_static &= st(c),
                        }
                    }
                    if all_static && pt.is_some_and(|t| owned_param(self.prog, t, 0)) {
                        if let Some(&l) = self.bk.params.get(j) {
                            self.bk.static_params.push(l);
                        }
                        continue;
                    }
                    let fits = pt.is_some_and(|t| regionck::count(self.prog, t, 0) == Some(codes.len()));
                    if !codes.is_empty() && fits && codes.iter().all(|&c| st(c)) {
                        if let Some(&l) = self.bk.params.get(j) {
                            self.bk.static_params.push(l);
                        }
                    }
                    // (a region under the parameter's own reference (`&Foo<'a>`'s 'a; all of a value's), or a mark
                    // that may stand for one)
                    let inner = if matches!(pt, Some(Ty::Ref(..))) { s.get(1..).unwrap_or(&[]) } else { &s[..] };
                    if inner.iter().any(|&c| if c == crate::types::R_ELIDED_ADT { !fits } else { !st(c) }) {
                        if let Some(&l) = self.bk.params.get(j) {
                            self.bk.inner_params.push(l);
                        }
                    }
                }
            } else {
                // (a signature that names no lifetime: a parameter that holds no reference, `Box<dyn Fn() -> u8>`. Of
                // a callable result, a reference's region is one a closure capturing it holds, and anything else is
                // left to the closure's own captures)
                for (j, &t) in sig.params.iter().enumerate() {
                    if callable_opaque && matches!(t, Ty::Ref(..)) {
                        callable_refs = true;
                    } else if callable_opaque || owned_param(self.prog, t, 0) {
                        if let Some(&l) = self.bk.params.get(j) {
                            self.bk.static_params.push(l);
                        }
                    }
                }
            }
        }
        // (a free fn's callable result with one outlives bound, `impl Fn() -> u8 + 'a` or `+ 'static`, in every edition:
        // a reference parameter whose region does not outlive the bound may not be held by the closure (rustc's
        // "lifetime may not live long enough"). Not `'_`, the elided lifetime the parameters give. Its hidden type is
        // the closure's, or inferred where the closure is not the body's tail (`let s = a; move || s.len()`))
        let callable_bound = match &f.sig.ret {
            Some(crate::parse::Ty::Impl(bs)) if fn_bound && (callable_opaque || self.prog.opaque.contains(&self.rg.base)) && !self.bk.ret_no_capture && self.bk_on() && self.user_code && self.self_sid.is_none() && sig.impl_trait.is_none() && sig.trait_of.is_none() && !sig.is_generic() && self.rg.inst_args.is_empty() => {
                let mut lts = bs.iter().filter_map(|b| match b {
                    crate::parse::Bound::Lifetime(l) => Some(l.as_str()),
                    _ => None,
                });
                let uses = bs.iter().any(|b| matches!(b, crate::parse::Bound::Trait(_, p) if p.segs.len() == 1 && p.segs[0].name == "use"));
                match (lts.next(), lts.next()) {
                    _ if uses => None,
                    (Some("'static"), None) => Some(crate::types::R_STATIC),
                    (Some(l), None) if l != "'_" => sig.regions.as_deref().and_then(|r| r.lts.iter().position(|x| x == l)).and_then(|i| u8::try_from(i).ok()),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(bound) = callable_bound {
            let r = sig.regions.as_deref();
            // (c outlives the bound: it is the bound or 'static, or reaches one through the outlives bounds)
            let outlives = |c: u8| {
                let mut seen = vec![c];
                let mut k = 0;
                while k < seen.len() && seen.len() < 64 {
                    let x = seen[k];
                    if x == bound || x == crate::types::R_STATIC {
                        return true;
                    }
                    for &(a, b) in r.map(|r| r.outlives.as_slice()).unwrap_or(&[]) {
                        if a == x && !seen.contains(&b) {
                            seen.push(b);
                        }
                    }
                    k += 1;
                }
                false
            };
            for (j, &t) in sig.params.iter().enumerate() {
                let Some(&local) = self.bk.params.get(j) else { continue };
                let region = r.and_then(|r| r.slots.get(j)).and_then(|s| s.iter().copied().find(|&c| c != crate::types::R_ELIDED_ADT));
                if matches!(t, Ty::Ref(..)) && !region.is_some_and(outlives) {
                    if matches!(t, Ty::Ref(_, Ty::Ref(false, _))) && r.and_then(|r| r.slots.get(j))
                        .and_then(|codes| codes.get(1)).is_some_and(|&inner| outlives(inner))
                    {
                        self.bk.inner_outlives.push(local);
                    }
                    callable_refs = true;
                } else {
                    self.bk.static_params.push(local);
                }
            }
            self.bk.ret_no_capture = callable_refs;
            self.bk.ret_outlives = callable_refs;
        } else if callable_opaque && self.bk.inner_params.is_empty() && !callable_refs {
            self.bk.ret_no_capture = false;
        }
        // (the fields of what a reference parameter points to that are `&'static` references: Bk::static_fields)
        if self.bk.ret_no_capture {
            for (j, &t) in sig.params.iter().enumerate() {
                let (Some(&local), Ty::Ref(_, inner)) = (self.bk.params.get(j), t) else { continue };
                let Ty::Struct(sid) = *inner else { continue };
                let Some(ar) = self.prog.adt_regions.get(&self.prog.base_of(sid)) else { continue };
                let fields = &self.prog.structs[sid as usize].fields;
                if ar.fields.len() != fields.len() {
                    continue;
                }
                for (k, (name, ft, _)) in fields.iter().enumerate() {
                    if matches!(ft, Ty::Ref(false, _)) && ar.fields.get(k).and_then(|s| s.first()) == Some(&crate::types::R_STATIC) {
                        self.bk.static_fields.push((local, name.clone()));
                    }
                }
            }
        }
        self.rg.static_opaque = self.rg.on
            && self.rg.closure.is_none()
            && self.prog.opaque.contains(&self.rg.base)
            && match &f.sig.ret {
                Some(crate::parse::Ty::Impl(bs)) => {
                    bs.iter().any(|b| matches!(b, crate::parse::Bound::Lifetime(l) if l == "'static"))
                        || (self.edition() < 2024 && !rpitit && !sig.is_generic() && self.rg.inst_args.is_empty() && crate::regions::captures_no_lifetime(bs))
                }
                _ => false,
            };
        // (an `impl Trait + 'a` result of a lifetime other than 'static: its hidden type outlives 'a (Rg::opaque_lt).
        // Not an `async fn`'s, whose result is its body's future)
        self.rg.opaque_lt.clear();
        self.rg.opaque_lt_r.clear();
        self.rg.opaque_anon_static = false;
        if self.rg.on && self.rg.closure.is_none() && !self.rg.static_opaque && self.rg.async_body == 0 && self.user_code && self.prog.opaque.contains(&self.rg.base) {
            if let Some(crate::parse::Ty::Impl(bs)) = &f.sig.ret {
                self.rg.opaque_lt = bs.iter().filter_map(|b| match b {
                    crate::parse::Bound::Lifetime(l) if l != "'static" => Some(l.clone()),
                    _ => None,
                }).collect();
                if self.rg.opaque_lt.iter().any(|l| l == "'_") && f.sig.recv_ty.is_none() {
                    let mut with_lts = f.sig.params.iter().filter_map(|(_, t)| {
                        let mut v = vec![];
                        crate::regions::lifetimes_in(t, &mut v);
                        (!v.is_empty()).then_some(v)
                    });
                    self.rg.opaque_anon_static = matches!((with_lts.next(), with_lts.next()), (Some(v), None) if v.iter().all(|l| l == "'static"));
                }
            }
        }
        // (before edition 2024, an `impl Trait` result whose bounds name lifetimes: what its hidden type may capture,
        // checked against what it does (Rg::member_lts). Not where a bound elides a lifetime (a path to a type with
        // lifetimes it does not write, `impl Iterator<Item = Ref<u8>>`))
        self.rg.member_lts = None;
        self.rg.erased_future = self.user_code && self.rg.closure.is_none()
            && (rpitit || self.edition() >= 2024) && use_list.is_none()
            && f.sig.quals.iter().any(|q| q == crate::parse::OPAQUE_FUTURE);
        self.rg.member_unwritten = false;
        // (an `impl Trait` result's bounds that bind lifetimes of their own (`-> impl for<'a> MyTrait<&'a str>`), of a
        // trait an impl of which relates regions: obligations of its hidden type, checked after rg_begin)
        self.rg.opaque_hr.clear();
        if self.user_code && self.rg.closure.is_none() && self.rg.inst_args.is_empty() && !sig.is_generic() && !self.prog.tdb.lt_traits.is_empty() && self.prog.opaque.contains(&self.rg.base) {
            if let Some(crate::parse::Ty::Impl(bs)) = &f.sig.ret {
                let own: Vec<String> = sig.regions.as_deref().map(|r| r.lts.clone()).unwrap_or_default();
                for b in bs {
                    let crate::parse::Bound::Trait(false, p) = b else { continue };
                    let Some(seg) = p.segs.last() else { continue };
                    if !self.prog.tdb.lt_traits.contains(&seg.name) || seg.fn_args.is_some() {
                        continue;
                    }
                    if regionck::bound_names(&seg.text).iter().any(|l| !own.contains(l)) {
                        self.rg.opaque_hr.push(seg.text.clone());
                    }
                }
            }
        }
        // (an `impl Trait` result's associated type bindings whose values name regions (`-> impl Iterator<Item =
        // &'static u8>`): what the hidden type's impl gives there must be them (Rg::opaque_binds). Of a fn that is not
        // generic, whose hidden type is known)
        self.rg.opaque_binds.clear();
        self.rg.opaque_eqs.clear();
        self.rg.opaque_outs.clear();
        self.rg.opaque_tree = None;
        if self.user_code && self.rg.closure.is_none() && self.rg.inst_args.is_empty() && !sig.is_generic() && self.rg.async_body == 0 && !self.prog.assoc_regions.is_empty() && self.prog.opaque.contains(&self.rg.base) {
            if let Some(crate::parse::Ty::Impl(bs)) = &f.sig.ret {
                for b in bs {
                    let crate::parse::Bound::Trait(false, p) = b else { continue };
                    let Some(seg) = p.segs.last() else { continue };
                    for a in &seg.args {
                        if let crate::parse::GArg::Bind(name, t) = a
                            && !matches!(t, crate::parse::Ty::Impl(_))
                            && (crate::regions::names_lt(t) || crate::regions::has_dyn_or_fn_ptr(t, 0))
                        {
                            self.rg.opaque_binds.push((seg.name.clone(), name.clone(), t.clone()));
                        }
                    }
                }
            }
        }
        // (a nested `impl Trait` in a higher-ranked bound's associated type binding, `-> impl for<'a> Trait<'a, Assoc =
        // impl Sized>`: its hidden type is the associated type's value in the impl for the result's hidden type, which
        // may not name the lifetime the binder binds (E0700, impl-trait/nested-rpit-hrtb-2.rs))
        if self.user_code && self.self_sid.is_none() && self.rg.closure.is_none() && (!self.prog.assoc_regions.is_empty() || !self.prog.opaque_binds.is_empty()) && self.prog.opaque.contains(&self.rg.base) && f.sig.quals.iter().any(|q| q.starts_with(crate::parse::RET_BINDING_IMPL)) {
            if let Some(crate::parse::Ty::Impl(bs)) = &f.sig.ret {
                if let Some((m, at)) = self.nested_opaque_binder_capture(f, bs, sig.ret) {
                    let sp = at.unwrap_or_else(|| crate::wf::pos_of(f.sig.ret.as_ref().unwrap()).unwrap_or_default());
                    return Err(self.at(sp, m));
                }
            }
        }
        // (a struct or an enum with lifetimes, or a trait whose impls give it lifetime arguments: `impl Tr + Cap<'b>`
        // with `trait Tr<'r>` elides Tr's, which rustc takes from the signature)
        let prog = self.prog;
        let lt_trait = |n: &str| {
            let of = |cs: &[crate::traits::Clause]| cs.iter().any(|c| c.head.as_ref().is_some_and(|h| !h.trait_lts.is_empty()));
            prog.tdb.clauses.get(n).is_some_and(|cs| of(cs)) || prog.tdb.clauses.iter().any(|(t, cs)| t.rsplit("::").next() == Some(n) && of(cs))
        };
        let elides = |n: &str| prog.struct_index.get(n).is_some_and(|&s| prog.adt_regions.get(&s).is_some_and(|r| !r.lts.is_empty())) || lt_trait(n);
        // (a `use<..>` list: the lifetimes it names, in every edition; in edition 2024, and for a trait's method or its
        // impl's, every lifetime in scope ("*": the fn's universal regions), so that the hidden type's region is one of
        // them: `pick(a, b)` of `&'a u8` and `&'b u8` is of neither (E0700). Not where a binding of the bounds is an
        // `impl Trait` of its own, whose hidden type's regions have choices of their own)
        // (also a generic fn's instance with placeholders for its type parameters (zustc check of what nothing calls):
        // a placeholder's own region is a universal one, which the member check leaves; with no lifetime captured
        // (`use<T>`, or none named before edition 2024), each region of the hidden type must be 'static. A concrete
        // instance's are the generic fn's, checked there)
        let placeholders = !self.rg.inst_args.is_empty() && self.rg.inst_args.iter().all(|&a| self.prog.is_placeholder_ty(a));
        if self.rg.on && self.rg.closure.is_none() && !self.rg.static_opaque && self.rg.async_body == 0 && self.user_code && (!sig.is_generic() && self.rg.inst_args.is_empty() || placeholders) && self.prog.opaque.contains(&self.rg.base) {
            if let Some(crate::parse::Ty::Impl(bs)) = &f.sig.ret {
                let use_lts: Option<Vec<String>> = bs.iter().find(|b| is_use(b)).and_then(|b| match b {
                    crate::parse::Bound::Trait(_, p) => Some(p.segs[0].args.iter().filter_map(|a| match a {
                        crate::parse::GArg::Lifetime(l) => Some(l.clone()),
                        _ => None,
                    }).collect()),
                    _ => None,
                });
                self.rg.member_lts = if let Some(ls) = use_lts {
                    Some(ls).filter(|ls| (!ls.is_empty() || placeholders) && !ls.iter().any(|l| l == "'_"))
                } else if self.edition() < 2024 && !rpitit {
                    crate::regions::opaque_captures(bs, &elides).filter(|v| !v.is_empty() || placeholders)
                } else if !f.sig.quals.iter().any(|q| q.starts_with(crate::parse::RET_BINDING_IMPL)) {
                    Some(vec!["*".to_string()])
                } else {
                    None
                };
                self.rg.member_unwritten = crate::regions::captures_no_lifetime(&bs.iter().filter(|b| !is_use(b)).cloned().collect::<Vec<_>>());
            }
        }
        // (an `async fn`'s `impl Trait` output: what its body's closure's result, the hidden type, must be of the fn's
        // regions (Rg::async_opaque, CloRg::opaque): before edition 2024, for a fn that is not generic, each of its
        // regions one of the lifetimes the bounds name or 'static; with a `+ 'a` bound, each outlives 'a)
        self.rg.async_opaque = None;
        self.rg.opaque_at = None;
        if self.rg.on && self.rg.closure.is_none() && self.rg.async_body != 0 && self.user_code && self.prog.opaque.contains(&self.rg.base) {
            // (the output as written, `__AsyncFut<impl Trait>` (async_fut_ty))
            let written = match &f.sig.ret {
                Some(crate::parse::Ty::Path(None, p)) if p.segs.len() == 1 && p.segs[0].name == "__AsyncFut" => match p.segs[0].args.as_slice() {
                    [crate::parse::GArg::Ty(t)] => Some(t),
                    _ => None,
                },
                _ => None,
            };
            if let Some(crate::parse::Ty::Impl(bs)) = written {
                let outlives: Vec<String> = bs.iter().filter_map(|b| match b {
                    crate::parse::Bound::Lifetime(l) if l != "'_" => Some(l.clone()),
                    _ => None,
                }).collect();
                let members = (self.edition() < 2024 && !sig.is_generic() && self.rg.inst_args.is_empty() && !outlives.iter().any(|l| l == "'static"))
                    .then(|| crate::regions::opaque_captures(bs, &elides))
                    .flatten();
                if members.is_some() || !outlives.is_empty() {
                    self.rg.async_opaque = Some((members, outlives));
                }
            }
        }
        if self.rg.on && sig.regions.is_none() && self.rg.closure.is_none() && !self.rg.force && !self.rg.static_opaque {
            let n: usize = sig.params.iter().map(|&t| regionck::count(self.prog, t, 0).unwrap_or(0)).sum();
            // (a placeholder's region is universal, whether a parameter's type has it or not (`f::<T>(x)`))
            let n = n + self.rg.inst_args.iter().filter(|&&t| matches!(t, Ty::Struct(s) if self.prog.is_placeholder(s))).count();
            // (an `impl Trait` result of a fn with no region in its signature: its hidden type captures none, its
            // regions are 'static)
            let opaque = n == 0 && !sig.is_generic() && self.prog.opaque.contains(&self.rg.base) && regionck::count(self.prog, sig.ret, 0).is_some_and(|c| c > 0);
            // (a placeholder instance (zustc check of a generic fn nothing calls) where a struct or an enum of the program
            // bounds a type parameter by 'static: its types' well-formedness may need T: 'static (`None::<Static<T>>`
            // with `struct Static<T: 'static>(T)`, E0310))
            let static_bounds = n == 1 && regionck::placeholder_static_bounds(self.prog, &self.rg.inst_args);
            // (or a parameter's type that names a struct bounding its parameter by a trait whose impl may ask of its
            // regions: rg_adt_bounds)
            if n < 2 && !(n == 1 && regionck::has_dyn(self.prog, sig.ret, 0)) && !opaque && !static_bounds && self.rg.opaque_hr.is_empty() && self.rg.opaque_binds.is_empty() && !(n == 1 && regionck::params_adt_bounded(self.prog, sig.params.iter().copied()))
                // (nor an `async fn`'s, whose body's closure is checked against it: rg_begin's gate; nor one whose
                // `impl Trait` result has bindings to check, rg_opaque_bindings, with the receiver's elided region)
                && !(n == 1 && self.rg.async_body != 0) {
                self.rg.on = false;
                let se = f.sig.recv.as_ref().is_some_and(|r| r.starts_with('&'));
                self.rg.late = Some((se, f.sig.recv.is_some() && !se));
            }
        }
        // (a closure's body: its parameters but the environment)
        if self.rg.on && self.rg.closure.is_some() {
            let mut ps = vec![];
            for (k, (p, _)) in f.sig.params.iter().enumerate() {
                let n = param_name(k, p)?;
                if n != "__env" {
                    ps.push(n);
                }
            }
            let ps: Vec<(Loc, Ty)> = ps.iter().filter_map(|n| self.lookup(n)).collect();
            self.rg_begin_closure(&ps);
        } else if self.rg.on {
            let mut ps = vec![];
            if f.sig.recv.is_some() {
                ps.push("self".to_string());
            }
            for (k, (p, _)) in f.sig.params.iter().enumerate() {
                ps.push(param_name(k, p)?);
            }
            let ps: Vec<(Loc, Ty)> = ps.iter().filter_map(|n| self.lookup(n)).collect();
            if ps.len() == sig.params.len() {
                // (elision from the receiver: `&self` / `&mut self`, or a receiver type that names `Self`)
                let self_elides = match (&f.sig.recv, &f.sig.recv_ty) {
                    (Some(r), _) if r.starts_with('&') => true,
                    // (`self: &Struct` names the self type as Self does)
                    (Some(_), Some(t)) => {
                        let d = format!("{t:?}");
                        let own = self.self_sid.map(|s| self.prog.structs[self.prog.base_of(s) as usize].name.rsplit("::").next().unwrap_or("").to_string());
                        d.contains("Ref(") && (d.contains("\"Self\"") || own.is_some_and(|n| !n.is_empty() && d.contains(&format!("\"{n}\""))))
                    }
                    _ => false,
                };
                // (any other receiver with elided regions in the result: not followed)
                // (when the result has elided regions: `fn set(self, s: &str) -> Flag<'a>` names its own)
                let ret_elides = sig.regions.as_deref().and_then(|r| r.slots.last()).is_none_or(|s| s.iter().any(|&c| c == crate::types::R_ELIDED || c == crate::types::R_ELIDED_ADT));
                let other_self = f.sig.recv.is_some() && !self_elides && ret_elides;
                let force = self.rg.force;
                self.rg_begin(sig.regions.as_deref(), &ps, self_elides, force);
                if other_self {
                    self.rg.ret = None;
                }
                // (a parameter whose type is a projection of a placeholder's bound that binds the trait's lifetime
                // (`x: <I as Foo<&'a isize>>::A` with `I: for<'x> Foo<&'x isize>`): its tree as written, which the
                // signature's codes do not follow)
                if self.rg.on && !self.rg.inst_args.is_empty() {
                    let off = ps.len() - f.sig.params.len().min(ps.len());
                    for (k, (_, pty)) in f.sig.params.iter().enumerate() {
                        let Some(&(loc, t)) = ps.get(off + k) else { continue };
                        if !matches!(pty, crate::parse::Ty::Path(Some(_), _)) || self.rg.locals.contains_key(&loc) {
                            continue;
                        }
                        if let Some(tr) = self.rg_hr_proj_ann(pty, t) {
                            self.rg.locals.insert(loc, tr);
                        }
                    }
                }
                // (a parameter whose type is a projection the summary does not follow (`_wf: <&'a u8 as Tr>::Ty`): its
                // impl's associated type's value, with the regions its self type writes; what it implies is known
                // (implied-bounds/assoc-ty-wf-used-to-get-assoc-ty.rs))
                // (the where clauses on a type that is no type parameter (`&'max G: Get`), with their trees as written:
                // a call whose bound only such a clause meets takes its regions)
                if self.rg.on {
                    for (subj, bs) in &f.sig.generics.preds {
                        if matches!(subj, crate::parse::Ty::Path(None, p) if p.segs.len() == 1) {
                            continue;
                        }
                        let trs: Vec<String> = bs.iter().filter_map(|b| if let crate::parse::Bound::Trait(false, p) = b { p.segs.last().map(|s| s.name.clone()) } else { None }).collect();
                        if trs.is_empty() || !crate::regions::names_lt(subj) {
                            continue;
                        }
                        let Ok(t) = self.parse_ty(subj) else { continue };
                        let mut sl = crate::regions::Slots { lts: self.rg.lt_names.clone(), tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
                        let mut codes = vec![];
                        sl.slots(subj, false, &mut codes);
                        let lts = self.rg.lts.clone();
                        let prog = self.prog;
                        if let Some(tr) = self.rg.instantiate(prog, t, Some(&codes), &lts, &[], &mut |me| me.var()) {
                            self.rg.where_trees.push((t, tr, trs));
                        }
                    }
                }
                if self.rg.on && !self.rg.opaque_hr.is_empty() {
                    let sp = match f.block.stmts.last() {
                        Some(crate::parse::Stmt::Expr(e, false)) => borrowck::pos(e),
                        _ => crate::wf::pos_of(f.sig.ret.as_ref().unwrap()).unwrap_or_default(),
                    };
                    self.rg_opaque_obligations(sig.ret, sp);
                }
                if self.rg.on && !self.rg.opaque_binds.is_empty() {
                    self.rg_opaque_bindings(sig.ret);
                }
                if self.rg.on && !self.prog.assoc_regions.is_empty() {
                    // (and a projection a parameter's type or the result's is requires what its impl's header declares
                    // of the impl's lifetimes, reported at the type)
                    for pty in f.sig.params.iter().map(|x| &x.1).chain(f.sig.ret.as_ref()) {
                        if let Some(sp) = crate::wf::pos_of(pty) {
                            self.rg_proj_wf(pty, sp);
                        }
                    }
                    for (k, (p, pty)) in f.sig.params.iter().enumerate() {
                        let (crate::parse::Ty::Path(Some(_), _), Some(&(loc, t))) = (pty, ps.get(k + f.sig.recv.is_some() as usize)) else { continue };
                        let _ = p;
                        if self.rg.locals.contains_key(&loc) {
                            continue;
                        }
                        if let Some(tr) = self.rg_proj_ann(pty, t) {
                            let prog = self.prog;
                            self.rg.implied(prog, t, &tr, 0);
                            self.rg.locals.insert(loc, tr);
                        }
                    }
                }
            } else {
                self.rg.on = false;
            }
        }
        // クロージャ: キャプチャを `__env` のフィールド (by-ref なら指す先) として見せる
        // (the borrow checker's locals of the captures held by value)
        let mut cap_vals: Vec<u32> = vec![];
        if !self.caps.is_empty() {
            let env = match self.lookup("__env") {
                Some((l, _)) => self.loc_value(l),
                None => None,
            };
            let env = env.ok_or("closure without environment")?;
            let first_capture = self.owned.len();
            let owns_env = sig.symbol.ends_with("#once");
            self.once_env = owns_env;
            if self.closure_body && f.declaration != SP {
                self.async_move_future = Some(f.declaration);
            }
            let mut offs: Vec<u32> = vec![];
            for (ci, (n, t, by_ref, off)) in self.caps.clone().into_iter().enumerate() {
                // (captures of size 0 held by value share an offset, and their addresses are distinct values: each is a
                // local of its own for the borrow checker, which knows a local by its location (`pa(p); pb(p)` of two
                // `FnOnce` parameters))
                let shared = !by_ref && offs.contains(&off);
                let a = if by_ref {
                    self.load_pointer_word(env, off as i32)
                } else if shared {
                    self.b.ins().iadd_imm_s(env, off as i64)
                } else {
                    self.addr_plus(env, off as i32)
                };
                if !by_ref {
                    offs.push(off);
                }
                let loc = if clif_ty(t).is_none() && !t.is_agg() { Loc::Zst(self.bk.fresh_zst()) } else { Loc::Ptr(a) };
                // (a capture held by value is a local of the body for the borrow checker: moving it twice, or in a
                // loop, is a use of a moved value)
                if !by_ref && (owns_env || self.async_move_future.is_none()) {
                    if owns_env { self.own_local(loc, t, true); }
                    let id = self.bk.locals.len() as u32;
                    self.bk_local(loc, &n, t);
                    if self.bk.locals.len() as u32 > id {
                        cap_vals.push(id);
                    }
                } else if self.bk_on() {
                    // (one held by reference is the place the environment points to: `*x`, which the body borrows
                    // and assigns as the closure's own (`let p = &this.x; &mut this.x;` conflicts), and which is no
                    // local of the body's (a borrow of it may be returned))
                    let id = self.bk.locals.len();
                    self.bk_local(loc, &n, t);
                    if let Some(l) = self.bk.locals.get_mut(id) {
                        l.via_ref = true;
                    }
                }
                self.rg_capture(ci, loc, t);
                self.scopes.last_mut().unwrap().push((n, loc, t));
            }
            // Locals unwind in reverse order. Environment fields drop in declaration order.
            self.owned[first_capture..].reverse();
            // Drop explicit arguments before the captures owned by the implicit self parameter.
            self.owned.rotate_left(first_capture);
        }
        if self.is_main && self.prog.panic_handler.is_none() && self.prog.index.contains_key("__exr_rt_init") {
            let _ = self.call_named("__exr_rt_init", vec![Ty::Unit], &[], SP);
        }
        // (a `#[track_caller]` fn: the location its caller stored, before any call in the body overwrites it)
        if self.prog.track_caller.contains(&self.rg.base) && self.prog.panic_handler.is_none() {
            if let (Some(&ci), Some(&ti)) = (self.prog.const_index.get("__EXR_CALLER"), self.prog.const_index.get("__EXR_CALLER_TAB")) {
                let a = self.static_sym(ci);
                let v = self.b.ins().load(types::I64, mf(), a, 0);
                let a = self.static_sym(ti);
                let t = self.b.ins().load(types::I64, mf(), a, 0);
                // Calls through untracked slots use the definition site, as
                // the reification shim does for a tracked function pointer.
                let (v, t) = if f.declaration != SP && let Some(&tt) = self.prog.const_index.get("__EXR_TRAP_TABLE") {
                    let sig = &self.prog.sigs[self.rg.base as usize];
                    let (line, col) = self.prog.tracked_extern_sites.get(&sig.symbol).copied()
                        .unwrap_or_else(|| self.loc(f.declaration));
                    let fallback = self.b.ins().iconst(types::I64, i64::MIN | ((line as i64) << 16) | col as i64);
                    let table = self.static_sym(tt);
                    let erased = self.b.ins().icmp_imm_u(IntCC::Equal, v, 0);
                    (self.b.ins().select(erased, fallback, v), self.b.ins().select(erased, table, t))
                } else { (v, t) };
                self.caller_in = Some((v, t));
            }
        } else if self.prog.track_caller.contains(&self.rg.base) && self.custom_panic_caller_helper().is_some() {
            let empty = self.b.ins().iconst(PTR, 0);
            self.custom_panic_caller = self.swap_custom_panic_caller(empty).map(|location| (location, f.declaration));
        }
        if let Some(Stmt::Expr(e, false)) = f.block.stmts.last() {
            self.mark_ret_call(e);
            self.bk.tail = e as *const Expr as usize;
            self.bk_ret_leaves(e);
        }
        self.bk.cap_vals = cap_vals;
        let (v, t) = self.block(&f.block, Some(self.ret))?;
        if let Some(want) = self.bk.ret_fn_kind.filter(|_| self.bk_on()) {
            self.ret_closure_kind(&f.block, want, t)?;
        }
        // (`-> impl AsyncFn()` / `impl AsyncFnMut()` of a closure the tail names (`let c = async move || ..; c`): its
        // kind, E0525 at the closure)
        let async_want = match &f.sig.ret {
            Some(crate::parse::Ty::Impl(bs)) if self.bk_on() => bs.iter().find_map(|b| match b {
                crate::parse::Bound::Trait(false, p) => p.segs.last().filter(|s| s.fn_args.is_some()).and_then(|s| match s.name.as_str() {
                    "AsyncFn" => Some("AsyncFn"),
                    "AsyncFnMut" => Some("AsyncFnMut"),
                    _ => None,
                }),
                _ => None,
            }),
            _ => None,
        };
        if let Some(want) = async_want
            && !self.bk.async_kinds.is_empty()
            && matches!(f.block.stmts.last(), Some(Stmt::Expr(e, false)) if matches!(strip_paren(e), Expr::Path(None, _)))
            && let Some(e) = self.async_kind_error(t, want)
        {
            return Err(e);
        }
        // (one the tail writes: it is that kind, rustc deducing it from the bound, so its future's body moving out a
        // capture is E0507, behind the reference the call takes the closure by, and mutating one for `AsyncFn` E0596,
        // at the closure)
        if let Some(want) = async_want
            && let Some(Stmt::Expr(e, false)) = f.block.stmts.last()
            && let c @ Expr::Closure(..) = strip_paren(e)
            && let Some(Expr::Closure(_, _, _, body, _)) = crate::ast_closure::async_closure_inner(c)
        {
            let ca = c as *const Expr as usize;
            if let Some((_, n)) = self.bk.async_once.iter().find(|x| x.0 == ca) {
                let by = if want == "AsyncFn" { "shared" } else { "mutable" };
                return Err(self.at(closure_at(c), format!("cannot move out of `{n}` which is behind a {by} reference (E0507)")));
            }
            if want == "AsyncFn" && self.bk.fnmut_exprs.contains(&ca) {
                let caps = crate::ast_closure::free_vars(c);
                if let Some((_, n, _)) = self.fn_mutation(body, &caps) {
                    return Err(self.at(closure_at(c), format!("cannot borrow `{n}` as mutable, as it is a captured variable in a `Fn` closure (E0596)")));
                }
            }
        }
        self.bk_cap_escape();
        // (the temporaries of the body's tail go away after its locals (edition 2021))
        self.bk_temps_end(0);
        if t == Ty::Never {
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok(());
        }
        // (エラーの場所は末尾の式 (なければ関数の先頭)): its value's position (a block's tail, a `loop`'s `break`), else
        // where its statement starts (`()`, `unsafe { .. }`)
        let tail = || {
            let n = f.block.stmts.len();
            match f.block.stmts.last() {
                // (a reference has no position of its own: where its statement starts, at the `&`)
                Some(Stmt::Expr(Expr::Ref(..) | Expr::RawRef(..), false)) if f.block.spos.get(n - 1).is_some() => f.block.spos.get(n - 1).unwrap_or(SP),
                Some(Stmt::Expr(e, false)) => match if matches!(e, Expr::Match(..)) { value_origin(e) } else { err_pos(e) } {
                    p if p.line != 0 => p,
                    _ => match loop_break_pos(e) {
                        p if p.line != 0 => p,
                        _ => f.block.spos.get(n - 1).unwrap_or(SP),
                    },
                },
                _ => SP,
            }
        };
        // (`fn f(x: &&T) -> &T { x }`: the deref coercion; not of a value that is the result type already but in its
        // trait objects' lifetimes (`&'c &'b dyn Fn(&i32)` for `&'c &'b dyn Fn(&'static i32)`, a subtype))
        // An iterator adapter can infer a closure result from the collection type.
        // Its placeholder lifetime is filled by the boxed object the closure produced.
        let t = if t != self.ret && matches!(self.ret, Ty::Box(Ty::Dyn(_)))
            && self.prog.closures.contains_key(&self.rg.base) && elided_dyn_lifetimes_fit(self.prog, self.ret, t)
        { self.ret } else { t };
        let (v, t) = if t != self.ret && self.same(SP, t, self.ret).is_err() { self.deref_coerce(v, t, self.ret) } else { (v, t) };
        if let Err(m) = self.same(SP, t, self.ret) {
            return Err(self.at(tail(), m));
        }
        self.drop_for_exit(0, 0);
        self.emit_return(v);
        Ok(())
    }

    /// e が呼び出しなら、戻り値を sret の場所に直接書かせる印を付ける
    pub fn mark_ret_call(&mut self, e: &Expr) {
        let e = strip_paren(e);
        if self.sret.is_some() && self.inline_ret.is_none() && matches!(e, Expr::Call(..) | Expr::MethodCall(..) | Expr::Struct(..)) && !no_ret_dst() {
            self.ret_call = Some(e as *const Expr as usize);
        }
    }

    /// A closure's captures held by value outlive the body's call, in its environment: at an exit of the body, what
    /// they borrow of the body's own (another capture held by value, a local) escapes it (`move || { b = Some(&a); }`,
    /// rustc's E0521). Not while inlining (the borrow check is off): a `return` there leaves the inlined body only
    pub(crate) fn bk_cap_escape(&mut self) {
        if !self.bk_on() {
            return;
        }
        for i in 0..self.bk.cap_vals.len() {
            let id = self.bk.cap_vals[i];
            if self.bk.locals.get(id as usize).is_some_and(|l| l.refs) {
                self.bk_ev(borrowck::Ev::Escape(vec![borrowck::Src::Local(id)]));
            }
        }
    }

    pub fn emit_return(&mut self, v: Option<Value>) {
        // (展開した本体: 続きのブロックへ)
        if let Some(cont) = self.inline_ret {
            if let Some(dst) = self.sret {
                if let Some(v) = v {
                    self.copy(dst, v, self.ret);
                }
                self.b.ins().jump(cont, &[]);
            } else if self.b.block_params(cont).is_empty() {
                self.b.ins().jump(cont, &[]);
            } else {
                match v {
                    Some(v) => self.b.ins().jump(cont, &[v]),
                    None => self.b.ins().trap(TrapCode::unwrap_user(1)),
                }
            }
            return;
        }
        if let Some(head) = self.cleanup_head { self.restore_cleanup_head(head); }
        if self.const_fn && self.bk_on() {
            self.bk_ev(borrowck::Ev::ConstExit);
        }
        if self.is_main {
            // Result reports an error immediately. On success the inner
            // value supplies the exit status, including nested Results.
            let mut result = v.map(|v| (self.ret, v));
            while let Some((ty @ Ty::Struct(rs), ptr)) = result {
                if self.prog.is_exit_code(ty) {
                    let code = self.b.ins().load(types::I8, mf(), ptr, 0);
                    let status = self.b.ins().uextend(types::I32, code);
                    self.b.ins().return_(&[status]);
                    return;
                }
                let rd = &self.prog.structs[rs as usize];
                if !rd.is_enum || !rd.base.is_some_and(|b| self.prog.structs[b as usize].name == "Result") {
                    break;
                }
                let Some(ev) = rd.variants.iter().position(|x| x.name == "Err") else { break };
                let (_, et, off) = rd.variants[ev].fields[0];
                let next = rd.variants.iter().find(|x| x.name == "Ok")
                    .and_then(|variant| variant.fields.first()).map(|&(_, t, off)| (t, off));
                let ok = self.b.create_block();
                if self.test_variant(Place::Mem(ptr, 0, ty), rs, ev, SP, ok).is_ok() {
                    let pa = self.addr_plus(ptr, off as i32);
                    let _ = self.call_named("__exr_main_err", vec![et], &[(pa, Ty::Ref(false, intern(et)))], SP);
                    let one = self.b.ins().iconst(types::I32, 1);
                    self.b.ins().return_(&[one]);
                }
                self.b.switch_to_block(ok);
                result = next.map(|(t, off)| (t, self.addr_plus(ptr, off as i32)));
            }
            let z = self.b.ins().iconst(types::I32, 0);
            self.b.ins().return_(&[z]);
        } else if let Some(dst) = self.sret {
            if let Some(scalar) = self.c_scalar_return {
                let value = self.b.ins().load(scalar, mf(), v.unwrap_or(dst), 0);
                self.b.ins().return_(&[value]);
                return;
            }
            if self.ret.is_fat() {
                // (a fat pointer is returned in its two words: read where it is)
                self.return_place(v.unwrap_or(dst), self.ret);
                return;
            }
            // (呼び出しが sret の場所に直接書いたものはコピーしない)
            if v != Some(dst) {
                self.copy(dst, v.unwrap(), self.ret);
            }
            self.b.ins().return_(&[]);
        } else {
            match v {
                Some(v) => self.b.ins().return_(&[v]),
                None => self.b.ins().return_(&[]),
            };
        }
    }

    /// エラーのメッセージに場所 (ファイルの中の `行:桁: `) を付ける。もう付いているか、位置が分からなければそのまま
    /// An error the syntax crate placed in the item's own text (`line:col: msg`, ast_types::tysyn's): at its line in
    /// the file
    pub fn item_line_err(&self, e: String) -> String {
        let Some((l, rest)) = e.split_once(':') else { return e };
        let Some((c, msg)) = rest.split_once(':') else { return e };
        let (Ok(line), Ok(col)) = (l.parse(), c.parse::<u32>()) else { return e };
        let (line, col) = self.origin.diagnostic_pos(Sp { line, col: col.saturating_sub(1) });
        format!("{line}:{col}:{msg}")
    }

    /// The message of a nested `impl Trait` that is an associated type binding of a bound whose binder lifetime the
    /// value of that associated type names, in the impl the hidden type `hidden` selects (nested_opaque check above).
    /// A binder lifetime is one the bound names that the function does not declare
    fn nested_opaque_binder_capture(&self, f: &ItemFn, bs: &[crate::parse::Bound], hidden: Ty) -> Option<(String, Option<Sp>)> {
        let prog = self.prog;
        let msg = || "hidden type for `impl Trait` captures lifetime that does not appear in bounds (E0700)".to_string();
        // (a body whose value is another fn's `impl Trait` result (`fn bar() -> impl for<'a> Trait<&'a (), Assoc = impl
        // Sized> { foo() }`): the associated type of that is its projection, of the trait's arguments, unless its bound
        // binds it; reported at the value (rfcs/impl-trait/higher-ranked-regions-diag.rs))
        let tail = match f.block.stmts.last() {
            Some(crate::parse::Stmt::Expr(e @ crate::parse::Expr::Call(callee, _), false)) => match &**callee {
                crate::parse::Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => {
                    prog.index.get(p.segs[0].name.as_str()).and_then(|&g| prog.opaque_binds.get(&g)).map(|b| (b, borrowck::pos(e)))
                }
                _ => None,
            },
            _ => None,
        };
        let own: Vec<&str> = f.sig.generics.params.iter().filter_map(|p| if let crate::parse::GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
        // (the bindings written `= impl ..`, by trait and name: an associated type bound, `X: Sized`, is parsed into the
        // same argument)
        let opaque: Vec<&str> = f.sig.quals.iter().filter_map(|q| q.strip_prefix(crate::parse::RET_BINDING_IMPL)?.strip_prefix(':')).collect();
        for b in bs {
            let crate::parse::Bound::Trait(_, p) = b else { continue };
            let Some(seg) = p.segs.last() else { continue };
            let lts: Vec<&str> = seg.args.iter().filter_map(|a| if let crate::parse::GArg::Lifetime(l) = a { Some(l.as_str()) } else { None }).collect();
            let bound: Vec<usize> = lts.iter().enumerate().filter(|(_, l)| **l != "'static" && **l != "'_" && !own.contains(l)).map(|(j, _)| j).collect();
            if bound.is_empty() && tail.is_none() {
                continue;
            }
            for a in &seg.args {
                let crate::parse::GArg::Bind(name, crate::parse::Ty::Impl(_)) = a else { continue };
                if !opaque.iter().any(|q| q.split_once(':').is_some_and(|(t, n)| t == seg.name && n == name)) {
                    continue;
                }
                if let Some((binds, sp)) = tail {
                    // (the binder's lifetimes in the trait's arguments, types or lifetimes; a bound of the trait's that
                    // binds the associated type, or none of it: not followed)
                    let mut named = vec![];
                    for x in &seg.args {
                        match x {
                            crate::parse::GArg::Lifetime(l) => named.push(l.clone()),
                            crate::parse::GArg::Ty(t) => crate::regions::lifetimes_in(t, &mut named),
                            _ => {}
                        }
                    }
                    let binder = named.iter().any(|l| l != "'static" && l != "'_" && !own.contains(&l.as_str()));
                    if binder && binds.iter().any(|(t, ns)| *t == seg.name && !ns.contains(name)) && !binds.iter().any(|(t, ns)| *t == seg.name && ns.contains(name)) {
                        return Some((msg(), Some(sp)));
                    }
                    continue;
                }
                let mut found = None;
                for (i, ad) in prog.assocs.iter().enumerate() {
                    if ad.name != *name || ad.ngat != 0 || ad.trait_name.rsplit("::").next() != Some(seg.name.as_str()) {
                        continue;
                    }
                    if prog.match_ty(ad.self_ty, hidden, &mut vec![None; ad.ngen]) {
                        if found.is_some() {
                            return None;
                        }
                        found = Some(i as u32);
                    }
                }
                let Some((codes, _, _, trait_lts)) = found.and_then(|ai| prog.assoc_regions.get(&ai)) else { continue };
                if trait_lts.len() != lts.len() {
                    continue;
                }
                if bound.iter().any(|&j| trait_lts[j] < crate::types::R_STATIC && codes.contains(&trait_lts[j])) {
                    return Some((msg(), None));
                }
            }
        }
        None
    }

    pub fn at(&self, sp: Sp, m: String) -> String {
        if sp.line == 0 || has_loc(&m) {
            return m;
        }
        let (line, col) = self.origin.diagnostic_pos(sp);
        format!("{line}:{col}: {m}")
    }

    /// Follow built-in reference dereferences, stopping at the target or a shared reference
    /// that cannot provide mutable access.
    fn deref_refs(&mut self, mut v: Option<Value>, mut t: Ty, want: Ty) -> V {
        while let (Ty::Ref(wm, _), Ty::Ref(om, inner @ Ty::Ref(..)), Some(val)) = (want, t, v) {
            // (a `&mut` is not reached through a shared reference: `&&mut u8` is no `&mut u8`)
            if t == want || t.is_fat() || (wm && !om) {
                break;
            }
            // (`&&str` の値は `&str` (fat) の置き場所のアドレスで、`&str` の表現と同じ: 読まない)
            v = Some(if inner.is_fat() { val } else { self.load_pointer_word(val, 0) });
            t = *inner;
        }
        (v, t)
    }

    /// `&&T` (`&&&T` ..) を `&T` の場所に渡すときの deref の強制変換
    pub fn deref_coerce(&mut self, v: Option<Value>, t: Ty, want: Ty) -> (Option<Value>, Ty) {
        if matches!((t, want), (Ty::Fn(actual), Ty::Fn(expected)) if actual.coerces_to(expected)) {
            return (v, want);
        }
        // (`*mut T` where a `*const T` is wanted: the same pointer, thin or fat)
        if let (Ty::Ptr(false, w), Ty::Ptr(true, a)) = (want, t) {
            if w == a {
                return (v, want);
            }
        }
        // (a reference where a raw pointer is expected: the same thin pointer, `fn f() -> *const T { unsafe { g_mut()
        // } }`)
        if !t.is_fat() && raw_ptr_coerces(t, want) {
            return (v, want);
        }
        let (mut v, mut t) = self.deref_refs(v, t, want);
        // (`&Box<T>` where a `&T` or what T derefs to is wanted: the box's pointer, `fn f(b: &Box<String>) -> &str { b }`
        // (target-lexicon's `CustomVendor::Owned(s) => s`))
        while let (Ty::Ref(wm, _), Ty::Ref(om, Ty::Box(inner)), Some(val)) = (want, t, v) {
            if t == want || (wm && !om) || inner.is_unsized() {
                break;
            }
            v = Some(self.load_pointer_word(val, 0));
            t = Ty::Ref(om, *inner);
        }
        // (`&String` を `&str` に)
        if let (Ty::Ref(false, Ty::Str), Ty::Ref(_, Ty::Struct(sid)), Some(val)) = (want, t, v) {
            let sd = &self.prog.structs[*sid as usize];
            if sd.name == "String" && sd.base.is_none() && self.prog.index.contains_key("String::as_str") {
                // (the prelude's own, not a program's `impl Arg for String { fn as_str(&self) -> Result<&str, _> }` of
                // the same name (rustix's, out of scope in rusty-fork's `env_var_for_flag(&flag)` with flag: &String))
                if let Ok((Some(r), rt)) = self.call_prelude_inherent("String::as_str", vec![], &[(val, Ty::Ref(false, intern(Ty::Struct(*sid))))], SP) {
                    return (Some(r), rt);
                }
            }
        }
        (v, t)
    }

    /// Whether deref_coerce takes a t all the way to want: through `&&T`, `&Box<T>` and `&String` (to `&str`)
    pub(crate) fn deref_coerces_to(&self, mut t: Ty, want: Ty) -> bool {
        let Ty::Ref(wm, target) = want else { return false };
        loop {
            match t {
                _ if t == want => return true,
                Ty::Ref(om, _) if wm && !om => return false,
                Ty::Ref(_, inner @ Ty::Ref(..)) if !t.is_fat() => t = *inner,
                Ty::Ref(om, Ty::Box(inner)) if !inner.is_unsized() => t = Ty::Ref(om, *inner),
                Ty::Ref(_, Ty::Struct(sid)) if *target == Ty::Str && !wm => {
                    let sd = &self.prog.structs[*sid as usize];
                    return sd.name == "String" && sd.base.is_none() && self.prog.index.contains_key("String::as_str");
                }
                _ => return false,
            }
        }
    }

    /// 終端命令の後に続くコード用の到達不能ブロックへ移る。
    pub fn dead(&mut self) -> V {
        let blk = self.b.create_block();
        self.b.switch_to_block(blk);
        (None, Ty::Never)
    }

    /// A block's value that is a `Copy` aggregate read out of a place that what the block drops may own (`v[0]` of a
    /// Vec local, `b.0` of a Box): copied out first, as rustc evaluates the tail before the drops. So is the deref
    /// coercion to the type expected of it (`let c = &v[0]; c` returned as a `&str`): what it reads is read before
    fn detach_tail(&mut self, r: V, t0: usize, want: Option<Ty>) -> V {
        let depth = self.scopes.len() - 1;
        if r.0.is_none() || !(self.temps.len() > t0 || self.owned.iter().any(|o| o.depth >= depth)) {
            return r;
        }
        let (v, t) = match want {
            Some(w @ Ty::Ref(..)) if r.1 != w && matches!(r.1, Ty::Ref(_, Ty::Ref(..))) => self.deref_coerce(r.0, r.1, w),
            _ => r,
        };
        // (not a stack slot's address (a local's, a match's result): no drop frees it)
        if let Some(v) = v {
            if t.is_agg() && !self.fresh.contains_key(&v.0) && !self.b.is_stack_addr(v) {
                let a = self.temp_fresh(t);
                self.copy(a, v, t);
                return (Some(a), t);
            }
        }
        (v, t)
    }

    /// Check a pre-2024 block for a tail temporary whose destructor
    /// changes order relative to a local still used by the tail.
    fn tail_drop_conflict(&self, tail: &Expr, start: usize, result: V) -> Option<Sp> {
        let significant = |ty| matches!(ty, Ty::Struct(s) if {
            let base = self.prog.base_of(s);
            self.prog.drop_impls.contains(&base) && self.prog.struct_item[base as usize] < self.prog.prelude_from
        });
        let local = |loc| self.owned.iter().any(|o| o.depth + 1 == self.scopes.len() && o.loc == loc && significant(o.ty));
        let mut borrowed = false;
        let mut temporary = None;
        // Unit struct values need no storage in the generated code. Track
        // borrowed receivers even when they have no temporary stack slot.
        fn visit(e: &Expr, check: &mut dyn FnMut(&Expr, &str)) {
            match strip_paren(e) {
                Expr::MethodCall(receiver, name, ..) => check(strip_paren(receiver), name),
                Expr::Block(..) | Expr::Closure(..) | Expr::Loop(..) | Expr::Match(..) | Expr::If(..) => return,
                _ => {}
            }
            crate::ast_closure::each_child_pub(e, &mut |child| visit(child, check));
        }
        visit(tail, &mut |recv, name| {
            let binding = match recv {
                Expr::Path(None, path) => ident_of(path).and_then(|n| self.lookup(n)),
                _ => None,
            };
            let Some(ty @ Ty::Struct(sid)) = binding.map(|(_, ty)| ty).or_else(|| self.peek(recv)) else { return };
            if !significant(ty) || !self.prog.self_method(sid, name).is_some_and(|id|
                matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(..))))
            {
                return;
            }
            if let Some((loc, _)) = binding {
                borrowed |= local(loc);
            } else if matches!(recv, Expr::Path(..) | Expr::Call(..) | Expr::Struct(..)) {
                temporary.get_or_insert(expr_start(recv));
            }
        });
        if !borrowed { return None; }
        // A returned value moves out of the temporary.
        temporary.or_else(|| self.temps[start.min(self.temps.len())..].iter()
            .any(|o| significant(o.ty) && result.0.is_none_or(|v| o.loc != Loc::Ptr(v)))
            .then(|| expr_start(tail)))
    }

    pub fn block(&mut self, blk: &crate::parse::Block, expected: Option<Ty>) -> R<V> {
        self.lower_block(blk, expected, false)
    }

    fn lower_block(&mut self, blk: &crate::parse::Block, expected: Option<Ty>, propagate_divergence: bool) -> R<V> {
        let saved = self.stmt_i;
        let r = self.block_stmts(blk, expected, propagate_divergence);
        match r {
            // (back to the statement that holds the block)
            Ok(v) => {
                self.stmt_i = saved;
                Ok(v)
            }
            // (an error with no position of its own: at the statement it came from)
            Err(m) if !has_loc(&m) => {
                let sp = match blk.stmts.get(self.stmt_i) {
                    Some(Stmt::Let(.., p)) => *p,
                    Some(Stmt::Expr(e, _)) => expr_start(e),
                    _ => SP,
                };
                // (`[];`, `match () {}`, a block's tail `()`: where the parser saw the statement start. Not what zustc
                // does not support, which is no error of the program's at any line of it)
                let sp = match blk.spos.get(self.stmt_i) {
                    Some(p) if sp.line == 0 && !unsupported(&m) => p,
                    _ => sp,
                };
                // (none here either: the block's own statement in the block around it decides)
                self.stmt_i = saved;
                Err(self.at(sp, m))
            }
            Err(m) => Err(m),
        }
    }

    // A closure coerced to &dyn Fn(_) can get its inputs from its body.
    // For a generic tuple constructor the result also fixes the field types.
    fn closure_input_types(&self, text: &str, expr: &Expr) -> Option<String> {
        let Expr::Closure(_, params, _, body, _) = expr else { return None };
        let (kind, rest) = text.split_once('(')?;
        let (args, suffix) = rest.split_once(')')?;
        if !matches!(kind.trim(), "Fn" | "FnMut" | "FnOnce") || !args.split(',').all(|s| s.trim() == "_") { return None; }
        let (inputs, output) = self.dyn_fn_sig(text).ok()?;
        if params.len() != inputs.len() { return None; }
        let fields = match (output, strip_paren(body)) {
            (Ty::Struct(sid), Expr::Call(f, args)) if args.len() == params.len()
                && matches!(strip_paren(f), Expr::Path(None, p) if ident_of(p) == Some(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str()))
                && params.iter().zip(args).all(|((pat, _), arg)| matches!((pat, strip_paren(arg)),
                    (Pat::Ident(false, _, n, None), Expr::Path(None, p)) if is_ident(p, n))) => Some(&self.prog.structs[sid as usize].fields),
            _ => None,
        };
        let args = params.iter().enumerate().map(|(i, (pat, _))| {
            let ty = fields.and_then(|fs| fs.get(i)).map(|f| f.1)
                .or_else(|| self.lets.get(&(pat as *const Pat as usize)).copied())?;
            (!self.prog.has_param(ty) && !has_hole(self.prog, ty)).then(|| self.prog.tn(ty))
        }).collect::<Option<Vec<_>>>()?;
        crate::parse::norm_tokens(&format!("{kind}({}){suffix}", args.join(", ")))
    }

    // A pointer may unsize through a wrapper around the closure. Supply
    // the written call signature without making the closure itself unsized.
    fn hint_unsized_callback(&mut self, mut e: &Expr, mut t: Ty) {
        while let Ty::Struct(sid) = t {
            let base = self.prog.base_of(sid);
            if !self.prog.is_prelude_rc(base) && self.std_struct_name(sid) != "RefCell" { return; }
            let Expr::Call(f, xs) = strip_paren(e) else { return };
            let [arg] = xs.as_slice() else { return };
            if !matches!(strip_paren(f), Expr::Path(None, p) if p.segs.last().is_some_and(|s| s.name == "new")) { return; }
            let Some(&inner) = self.prog.structs[sid as usize].args.first() else { return };
            e = arg;
            t = inner;
        }
        if let Ty::Dyn(object) = t
            && let Expr::Closure(_, inputs, ..) = strip_paren(e)
            && let Ok((params, _)) = self.dyn_fn_sig(object)
        {
            for ((pat, _), ty) in inputs.iter().zip(params) {
                if !self.prog.has_param(ty) && !has_hole(self.prog, ty) {
                    self.lets.entry(pat as *const Pat as usize).or_insert(ty);
                }
            }
        }
    }

    /// The bindings of a `let` pattern without an initializer, each with its part of the pattern's type t: of plain
    /// names only, through tuples, arrays and the fields of a struct (not an enum's variant, not `..` in a tuple or
    /// an array, not `ref` / `@`). False when the pattern has another form
    fn uninit_parts(&self, pat: &Pat, t: Ty, out: &mut Vec<(String, Option<bool>, Ty)>) -> bool {
        let prog = self.prog;
        match pat {
            Pat::Wild => true,
            Pat::Ident(false, m, n, None) => {
                out.push((n.clone(), Some(*m), t));
                true
            }
            // (`let ref e: i32;` / `let ref mut x @ _v;` / `let a @ _b: i32;`: a reference binding to a place no value
            // is ever given, and the subpattern's bindings: each declared without a value, a use E0381)
            Pat::Ident(by_ref, m, n, sub) => {
                let bt = if *by_ref { Ty::Ref(*m, intern(t)) } else { t };
                out.push((n.clone(), Some(!*by_ref && *m), bt));
                sub.as_deref().is_none_or(|s| self.uninit_parts(s, t, out))
            }
            // Alternatives introduce the same locals. The first one
            // determines declaration order, even if a later one swaps them.
            Pat::Or(cases, _) => {
                let start = out.len();
                let Some((first, rest)) = cases.split_first() else { return false };
                if !self.uninit_parts(first, t, out) { return false; }
                let primary = &out[start..];
                rest.iter().all(|case| {
                    let mut bindings = vec![];
                    self.uninit_parts(case, t, &mut bindings) && bindings.len() == primary.len()
                        && bindings.iter().all(|b| primary.contains(b))
                })
            }
            Pat::Lit(e) if t == Ty::Bool => matches!(&**e, Expr::Lit(v, _) if matches!(v.as_str(), "true" | "false")),
            Pat::Tuple(ps) => match t {
                Ty::Struct(sid) if prog.is_tuple(sid) && prog.structs[sid as usize].fields.len() == ps.len() => {
                    let fs: Vec<Ty> = prog.structs[sid as usize].fields.iter().map(|f| f.1).collect();
                    ps.iter().zip(fs).all(|(p, ft)| self.uninit_parts(p, ft, out))
                }
                Ty::Unit => ps.is_empty(),
                _ => false,
            },
            Pat::Slice(ps) => match t {
                Ty::Array(e, n) if n as usize == ps.len() => ps.iter().all(|p| self.uninit_parts(p, *e, out)),
                _ => false,
            },
            Pat::TupleStruct(path, ps) => {
                let Ty::Struct(sid) = t else { return false };
                let sd = &prog.structs[sid as usize];
                if sd.is_enum && let Some((_, vi)) = self.variant_on(path, t) {
                    let fields = &sd.variants[vi].fields;
                    return fields.len() == ps.len()
                        && ps.iter().zip(fields).all(|(p, field)| self.uninit_parts(p, field.1, out));
                }
                let named = prog.struct_by_p(&PPath::of(path), self.self_sid).is_some_and(|s| prog.base_of(s) == prog.base_of(sid));
                if sd.is_enum || prog.is_tuple(sid) || !named || sd.fields.len() != ps.len() || prog.unions.contains(&prog.structs[prog.base_of(sid) as usize].name) {
                    return false;
                }
                let fs: Vec<Ty> = sd.fields.iter().map(|f| f.1).collect();
                ps.iter().zip(fs).all(|(p, ft)| self.uninit_parts(p, ft, out))
            }
            Pat::Struct(path, fields, rest) => {
                let Ty::Struct(sid) = t else { return false };
                let sd = &prog.structs[sid as usize];
                let named = prog.struct_by_p(&PPath::of(path), self.self_sid).is_some_and(|s| prog.base_of(s) == prog.base_of(sid));
                if sd.is_enum || prog.is_tuple(sid) || !named || (!*rest && fields.len() != sd.fields.len()) || prog.unions.contains(&prog.structs[prog.base_of(sid) as usize].name) {
                    return false;
                }
                fields.iter().enumerate().all(|(k, (f, p))| {
                    !fields[..k].iter().any(|(g, _)| g == f)
                        && sd.fields.iter().find(|x| x.0 == *f).is_some_and(|x| self.uninit_parts(p, x.1, out))
                })
            }
            _ => false,
        }
    }

    // A missing initializer type can be secondary to a concrete
    // mismatch at its first use. Check the callee's outer result
    // before asking inference to solve its type arguments.
    fn deferred_result_error(&self, name: &str, next: &Stmt) -> Option<String> {
        let Stmt::Let(_, Some(expected), Some(Expr::Call(callee, args)), _, _) = next else { return None };
        if !args.iter().any(|e| matches!(e, Expr::Path(None, p) if is_ident(p, name))) { return None; }
        let sig = &self.prog.sigs[self.fn_item(callee)? as usize];
        let expected = self.parse_ty(expected).ok()?;
        let Ty::Struct(sid) = sig.ret else { return None };
        if !matches!(expected, Ty::Bool | Ty::Char) && !expected.is_int() && !expected.is_float() { return None; }
        let owner = &self.prog.structs[self.prog.base_of(sid) as usize].name;
        Some(self.at(expr_start(callee), format!("mismatched types: expected `{}`, found `{owner}` (E0308)", self.prog.tn(expected))))
    }

    // A generic constructor can leave the owner open until a method
    // needs its Deref target. A field access on the returned element
    // cannot constrain the associated type backwards (E0282).
    fn deferred_field_error(&self, name: &str, init: &Expr, next: &Stmt) -> Option<String> {
        let Expr::Call(callee, args) = strip_paren(init) else { return None };
        let Expr::Path(None, p) = callee.as_ref() else { return None };
        let [owner, method] = p.segs.as_slice() else { return None };
        if !args.is_empty() || !owner.args.is_empty() || !method.args.is_empty() { return None; }
        let sid = *self.prog.struct_index.get(&owner.name)?;
        if !self.prog.has_deref(sid) { return None; }
        let id = *self.prog.index.get(&format!("{}::{}", owner.name, method.name))?;
        let sig = &self.prog.sigs[id as usize];
        if sig.self_ty != Some(sig.ret) || !self.prog.has_param(sig.ret) { return None; }
        let (Stmt::Let(_, _, Some(expr), _, _) | Stmt::Expr(expr, _)) = next else { return None };
        let mut receiver = strip_paren(expr);
        while let Expr::MethodCall(r, ..) = receiver { receiver = strip_paren(r); }
        let Expr::Field(r, field, span) = receiver else { return None };
        receiver = strip_paren(r);
        while let Expr::MethodCall(r, ..) = receiver { receiver = strip_paren(r); }
        if !matches!(receiver, Expr::Path(None, p) if is_ident(p, name)) { return None; }
        Some(self.at(span.at, format!("type annotations needed to access field `{field}` (E0282)")))
    }

    // An inherent method's arity is fixed even when some generic
    // parameters of a tuple struct receiver are still unknown.
    fn deferred_arity_error(&self, name: &str, init: &Expr, next: &Stmt) -> Option<String> {
        let Expr::Call(ctor, _) = strip_paren(init) else { return None };
        let Expr::Path(None, p) = ctor.as_ref() else { return None };
        let owner = ident_of(p)?;
        let sid = *self.prog.struct_index.get(owner)?;
        let Stmt::Expr(Expr::MethodCall(recv, method, _, args, span), _) = next else { return None };
        if !matches!(recv.as_ref(), Expr::Path(None, p) if is_ident(p, name)) { return None; }
        let id = *self.prog.index.get(&format!("{owner}::{method}"))?;
        let sig = &self.prog.sigs[id as usize];
        if sig.impl_of != Some(sid) || !sig.has_self || sig.trait_of.is_some() { return None; }
        let want = sig.params.len().checked_sub(1)?;
        let got = args.len();
        if want == got { return None; }
        let plural = |n| if n == 1 { "" } else { "s" };
        let verb = if got == 1 { "was" } else { "were" };
        Some(self.at(span.at, format!("this method takes {want} argument{} but {got} argument{} {verb} supplied (E0061)", plural(want), plural(got))))
    }

    // A placeholder in a function pointer's parameter list represents
    // one type. It cannot acquire a late-bound lifetime from a later
    // call, even when the initializer diverges and produces no value.
    fn check_inferred_fn_inputs(&self, name: &str, arity: usize, later: &[Stmt]) -> R<()> {
        for stmt in later {
            let expr = match stmt {
                Stmt::Let(pat, _, init, _, _) if !crate::ast_closure::pat_binds_name_pub(pat, name) => init.as_ref(),
                Stmt::Expr(expr, _) => Some(expr),
                Stmt::Item(_) => continue,
                _ => break,
            };
            let Some(Expr::Call(callee, args)) = expr.map(strip_paren) else { continue };
            let Some(id) = self.fn_item(callee) else { continue };
            let sig = &self.prog.sigs[id as usize];
            // A missing region summary means every lifetime was
            // elided. Inside a fn pointer, elision introduces a binder.
            for (i, (arg, ty)) in args.iter().zip(&sig.params).enumerate() {
                if let Expr::Path(None, p) = strip_paren(arg)
                    && is_ident(p, name) && matches!(ty, Ty::Fn(ft) if ft.params.len() == arity
                        && ft.params.iter().any(|t| matches!(t, Ty::Ref(..))))
                    && sig.regions.as_ref().is_none_or(|regions| regions.slots.get(i).is_some_and(|slots| slots.first() == Some(&crate::types::R_FN)
                        && slots.iter().any(|&r| crate::types::is_bound_code(r))))
                {
                    return Err(self.at(p.pos, "mismatched types: one function pointer is more general than the other (E0308)".into()));
                }
            }
        }
        Ok(())
    }

    /// A binding declared without a value (`let x: T;` / a part of `let [x, ];`): its storage, zeroed, and its drop
    /// flag clear until an assignment
    fn declare_uninit(&mut self, name: String, ty: Ty, is_mut: Option<bool>, let_at: crate::parse::Pos) {
        let v = if ty.is_agg() {
            let a = self.temp(ty);
            self.zero(a, ty);
            Some(a)
        } else {
            match clif_ty(ty) {
                None => None,
                Some(ct) if ct == types::F64 => Some(self.b.ins().f64const(0.0)),
                Some(ct) if ct == types::F32 => Some(self.b.ins().f32const(0.0)),
                Some(ct) if ct == types::I128 => Some(self.int_const(Ty::I128, 0)),
                Some(ct) => Some(self.b.ins().iconst(ct, 0)),
            }
        };
        self.bk.uninit_next = true;
        self.bk.mut_next = is_mut;
        let let_sp0 = std::mem::replace(&mut self.rg.let_sp, let_at);
        self.bind(name, ty, v);
        self.rg.let_sp = let_sp0;
    }

    fn block_stmts(&mut self, blk: &crate::parse::Block, expected: Option<Ty>, propagate_divergence: bool) -> R<V> {
        // (`let V(s) = cap else { .. };` with cap held by value by the closure: `let t = cap;` first, as for match)
        let macro_edition = blk.spos.edition();
        if !self.caps.is_empty()
            && blk.stmts.iter().any(|st| matches!(st, Stmt::Let(pat, _, Some(init), els, ..) if (!is_simple_let(pat) || els.is_some()) && self.takes_capture(init, &[pat])))
        {
            let mut stmts = vec![];
            let mut spos = crate::parse::Spos::with_edition(vec![], macro_edition);
            for (k, st) in blk.stmts.iter().enumerate() {
                let assignment = blk.spos.is_assignment(k);
                match st {
                    Stmt::Let(pat, ann, Some(init), els, lp) if (!is_simple_let(pat) || els.is_some()) && self.takes_capture(init, &[pat]) => {
                        let tk = format!("__exr_tk{k}");
                        stmts.push(Stmt::Let(Pat::Ident(false, false, tk.clone(), None), None, Some(init.clone()), None, *lp));
                        if assignment {
                            spos = crate::parse::Spos::assignment(stmts.len());
                        }
                        stmts.push(Stmt::Let(pat.clone(), ann.clone(), Some(path_expr(&tk)), els.clone(), *lp));
                    }
                    st => {
                        if assignment {
                            spos = crate::parse::Spos::assignment(stmts.len());
                        }
                        stmts.push(st.clone());
                    }
                }
            }
            let nb: &'static crate::parse::Block = Box::leak(Box::new(crate::parse::Block { stmts, spos }));
            return self.block_stmts(nb, expected, propagate_divergence);
        }
        let mut hint = self.bk.block_hint.take();
        let hint_lbl = self.bk.block_hint_lbl.take();
        self.scopes.push(vec![]);
        let narrow_tail = macro_edition.unwrap_or(self.edition()) >= 2024;
        let lint_tail = !narrow_tail && self.prog.deny_tail_expr_drop_order && self.user_code && self.bk_on();
        // In older editions the tail's temporaries outlive the block's locals.
        let mut tail_t0: Option<usize> = None;
        let mut diverged = false;
        let mut result: V = (None, Ty::Unit);
        // (`let Foo { value } = Foo::<&'static u32> { value: &x };`: a destructuring let of a literal whose type
        // arguments name lifetimes, as `let mut #slI: Foo<&'static u32> = ..; let Foo { value } = #slI;`, whose
        // first let the region check reads. The block's statements are kept by reference, with their indices)
        let split = if blk.stmts.iter().any(|st| matches!(st, Stmt::Let(pat, None, Some(Expr::Struct(p, ..)), None, _) if !is_simple_let(pat) && p.segs.last().is_some_and(|s| !s.args.is_empty()))) {
            self.lifetime_lit_split(blk)
        } else {
            Vec::new()
        };
        let n = if split.is_empty() { blk.stmts.len() } else { split.len() };
        // (the borrowed temporaries of each statement end with it; the tail expression's, with the enclosing one)
        let bk_mark = self.bk.stmt_temps.len();
        let mut tail_srcs: Vec<borrowck::Src> = vec![];
        let dead0 = self.dead_stmt;
        // (a program with a type whose drop-check rules never end: each `let` is checked (E0320))
        let dropck = self.user_code && (!self.prog.nonregular_drop.is_empty() || self.check_unsized_assoc_locals && self.env_rigid);
        for k in 0..n {
            self.dead_stmt = dead0 || diverged;
            let (i, st) = if split.is_empty() { (k, &blk.stmts[k]) } else { split[k] };
            // (`let x = S::<&'static u32> { t: &c };` / `S::<&'a u32> { t: &c };`: a `let` of the type the path writes,
            // whose annotation the region check reads; a let's temporaries are extended as the literal's would be. Only
            // that statement is replaced: the others keep their identity, which inference's records and the tail's
            // borrow check go by)
            let st: &Stmt = match st {
                Stmt::Let(_, None, Some(Expr::Struct(p, ..)), None, _) | Stmt::Expr(Expr::Struct(p, ..), true) if p.segs.last().is_some_and(|s| !s.args.is_empty()) => self.lifetime_lit(st).unwrap_or(st),
                st => st,
            };
            self.bk_temps_end(bk_mark);
            let last = k + 1 == n;
            let t0 = self.temps.len();
            self.stmt_i = i;
            // (a `let` before this one that bound no name: its gen_pending is no other binding's. Not the pending of a
            // `let` whose initializer this block is (`let map = tri!(..);`, a macro's block): an outer scope's)
            if self.gen_pending.as_ref().is_some_and(|p| p.1 >= self.scopes.len()) {
                self.gen_pending = None;
            }
            if self.not_param_pending.as_ref().is_some_and(|p| p.1 >= self.scopes.len()) {
                self.not_param_pending = None;
            }
            if self.gen_iter_pending.as_ref().is_some_and(|p| p.1 >= self.scopes.len()) {
                self.gen_iter_pending = None;
            }
            if self.user_code && !self.prog.has_mods && !blk.spos.is_assignment(i)
                && let Stmt::Let(pat, _, _, _, at) = st
                && let Some(kind) = self.shadowed_pattern_item(pat)
            {
                return Err(self.at(*at, format!("let bindings cannot shadow {kind} (E0530)")));
            }
            if let Stmt::Let(_, Some(crate::parse::Ty::Ref(Some(lt), _, _)), Some(init), _, pos) = st
                && lt == "'static" && self.user_code
                && let Expr::Ref(_, inner) = strip_paren(init)
            {
                let unpromotable = self.const_of(strip_paren(inner)).is_some_and(|index| {
                    let c = &self.prog.consts[index as usize];
                    crate::program::const_promotion_contains_cell(self.prog, c)
                });
                if unpromotable || crate::program::borrows_new_string(self.prog, strip_paren(init)) {
                    return Err(self.at(*pos, "temporary value dropped while borrowed (E0716)".to_string()));
                }
            }
            if dropck {
                self.let_dropck(st)?;
            }
            // Associated type bindings are constraints on trait paths.
            // They cannot provide generic arguments to a concrete ADT.
            if self.user_code
                && let Stmt::Let(_, Some(crate::parse::Ty::Path(None, path)), _, _, at) = st
                && let Some(seg) = path.segs.last()
                && seg.args.iter().any(|a| matches!(a, crate::parse::GArg::Bind(..)))
                && (self.prog.struct_index.contains_key(&seg.name) || matches!(seg.name.as_str(), "Vec" | "Option" | "Result" | "Box"))
            {
                // A single colon in place of a path separator parses
                // the variant name as a trait bound. Resolve it first.
                for arg in &seg.args {
                    if let crate::parse::GArg::Bind(_, crate::parse::Ty::Impl(bounds)) = arg {
                        for bound in bounds {
                            if let crate::parse::Bound::Trait(_, p) = bound
                                && let [part] = p.segs.as_slice()
                                && self.prog.variant_by_name(&part.name).is_some()
                                && !self.prog.user_traits.contains(&part.name)
                                && !self.prog.traits.contains_key(&part.name)
                                && !self.prog.use_names.contains(&part.name)
                            {
                                return Err(self.at(p.pos, format!("cannot find trait `{}` in this scope (E0405)", part.name)));
                            }
                        }
                    }
                }
                return Err(self.at(*at, "associated item constraints are not allowed here (E0229)".to_string()));
            }
            if self.user_code && !self.prog.tdb.user.is_empty() {
                self.let_fn_item_object(st)?;
            }
            match st {
                // (`let None = x;`: a unit variant or a constant, a pattern to test (E0005), not a new name)
                Stmt::Let(pat, ann_ty, init, els, let_at) if !is_simple_let(pat) || els.is_some() || self.names_variant_or_const(pat) => {
                    // Resolve the private Box constructor before checking
                    // the initializer, which may diverge and have no place.
                    if let Pat::TupleStruct(path, _) = pat
                        && path.segs.len() == 1 && path.segs[0].name == "Box"
                        && !self.prog.struct_index.contains_key("Box") && self.prog.variant_by_name("Box").is_none()
                    {
                        return Err(self.at(path.pos, "cannot match against a tuple struct which contains private fields (E0532)".to_string()));
                    }
                    // 分解する let (`let S { x, y } = s;`): 反駁不能パターンとして束縛だけ行う
                    let Some(init) = init else {
                        // (a pattern that binds no name declares nothing: `let S { field: _, .. };`, libc 0.2's
                        //  `offset_of!`, whose check that the field exists rustc makes and zustc does not yet)
                        if let Pat::Struct(path, fields, _) = pat && !pat_binds_any(pat) {
                            if !fields.is_empty() && path.segs.last().is_some_and(|seg| seg.name == "Box") {
                                let is_box = ann_ty.as_ref().is_some_and(|t| matches!(self.parse_ty(t), Ok(Ty::Box(_))))
                                    || matches!(self.parse_ty(&crate::parse::Ty::Path(None, path.clone())), Ok(Ty::Box(_)));
                                if is_box {
                                    self.check_box_pattern_fields(path, fields)?;
                                }
                            }
                            continue;
                        }
                        // (`let [b, ];` / `let A(c);` / `let B { d };`: each binding declared without a value, of its
                        // part of the pattern's type (written, or what inference found), as `let x: T;` is: the borrow
                        // check reports a use before an assignment (E0381))
                        let whole = match ann_ty.as_ref() {
                            Some(t) => self.parse_let_ty(t, st).ok(),
                            None => self.lets.get(&crate::ast_infer::stmt_key(st)).copied(),
                        };
                        let mut parts = vec![];
                        if let Some(t) = whole.filter(|&t| !has_hole(self.prog, t) && !self.prog.has_param(t))
                            && self.uninit_parts(pat, t, &mut parts)
                        {
                            if !plainly_irrefutable(pat) {
                                self.or_pat_names(pat, &mut vec![])?;
                                if let Some(missing) = self.non_exhaustive_pats(&[pat], t) {
                                    return Err(self.at(*let_at, format!("refutable pattern in local binding: {missing} not covered (E0005)")));
                                }
                            }
                            for (name, is_mut, ty) in parts {
                                self.declare_uninit(name, ty, is_mut, *let_at);
                            }
                            continue;
                        }
                        return err(SP, "`let` without initializer is not supported");
                    };
                    if els.is_some() && ann_ty.is_none() { self.check_slice_conversion(pat, init)?; }
                    // (a Sized error of the annotation stands: `let (a, b): (Vec<str>, u8) = loop {};`)
                    let ann = match ann_ty.as_ref().map(|t| self.parse_let_ty(t, st)) {
                        // (the holes are what inference found, as for a plain `let`: `let (Ok(y) | Err(y)): Result<_, _>
                        // = Ok(1);`)
                        // For an array pattern, use the length before selecting an Into
                        // overload. A tentative RHS type may belong to a different length.
                        Some(Ok(a @ Ty::Array(_, _))) if els.is_none() && has_hole(self.prog, a)
                            && let Some(target) = self.slice_conversion_target(pat, init, ann_ty.as_ref()) =>
                        {
                            Some(fill_let_holes(self.prog, a, target))
                        }
                        Some(Ok(a)) => Some(match self.lets.get(&crate::ast_infer::stmt_key(st)).copied() {
                            Some(inf) => fill_let_holes(self.prog, a, inf),
                            _ => a,
                        }),
                        Some(Err(e)) if e.contains(crate::traits::SOLVED_NO) || e.contains("(E0284)") => return Err(e),
                        _ => None,
                    };
                    // (`let Some(n): &mut Option<i32> = &mut &Some(5) else { .. }`: E0596, as for a plain `let`)
                    if let (Some(a), true) = (ann, self.bk_on()) {
                        if self.peek(init).is_some_and(|t| mut_through_shared(t, a)) {
                            return Err(self.at(expr_start(init), MUT_THROUGH_SHARED.to_string()));
                        }
                    }
                    // (an annotation that writes `'static`: checked from here on, as a `let x: &'static T`, from
                    // its initializer, whose calls are lowered with the check on)
                    if let Some(a) = ann_ty {
                        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && crate::regions::mentions_static(a) {
                            self.rg_late_on();
                        }
                    }
                    // (destructuring reads the parts the pattern binds, not the whole value)
                    // (a `let`'s temporary bound by `ref` lives as long as the block: not one of the statement)
                    self.bk.let_scrut = true;
                    // (`let &Foo(ref x) = &f();`: the temporary lives as long as the block)
                    let ext1 = self.bk.extended.len();
                    if self.bk_on() {
                        borrowck::extended_refs(self.prog, init, &mut self.bk.extended);
                    }
                    let args_start = self.mark_format_args_scopes(init);
                    let ann = ann.or_else(|| if els.is_none() {
                        self.slice_conversion_target(pat, init, ann_ty.as_ref())
                    } else { None });
                    let sc = self.scrut_place(init, ann, &[pat]);
                    self.format_args_scopes.truncate(args_start);
                    self.bk.extended.truncate(ext1);
                    self.bk.let_scrut = false;
                    let Some(place) = sc? else {
                        diverged = true;
                        continue;
                    };
                    if let Some(a) = ann.filter(|&a| has_hole(self.prog, a)) {
                        let want = fill_let_holes(self.prog, a, place.ty());
                        if !has_hole(self.prog, want) { self.same(value_pos(init), place.ty(), want)?; }
                    }
                    // (the temporary that holds the value, when it is no place: what a `ref` binding refers to)
                    let value_flag = self.last_scrut;
                    // (`let (y, _): (&'a u32, u32) = ..;`: the pattern binds from a value of the annotation's type)
                    if let Some(a) = ann_ty {
                        if let Some((t, tr)) = self.rg_let_ann(a, init, Some(place.ty())) {
                            // (a `ref mut` binding of a place: the place is of the annotation's type, invariantly
                            // (`let Foo(ref mut y): Foo<fn(&'static str)> = x;` with x: `Foo<fn(&'a str)>` needs
                            // 'a: 'static))
                            if pat_binds_ref_mut(pat) {
                                self.rg_place_is_ann(init, t, &tr);
                            }
                            if t == place.ty() {
                                self.rg.scrut = Some((t, tr));
                            }
                        }
                    }
                    // (E0005: without `else`, the pattern must cover the value's type)
                    if els.is_none() && self.user_code && (!plainly_irrefutable(pat) || self.names_variant_or_const(pat)) {
                        // (`let false = 22;`: the literal's type first)
                        self.lit_pat_type_check(pat, place.ty())?;
                        // A plain name can denote a lowercase scalar constant
                        // in this crate. Leave generated prelude bindings alone.
                        let literal = if plainly_irrefutable(pat) && self.prog.lower_consts
                            && let Some(name) = const_ident_pat(self.prog, pat)
                            && let Ok(e @ Expr::Lit(..)) = crate::parse::parse_expr(&self.prog.consts[self.prog.const_index[name] as usize].expr)
                        {
                            Some(Pat::Lit(Box::new(e)))
                        } else { None };
                        match self.coverage(&[literal.as_ref().unwrap_or(pat)], place.ty()) {
                            Some(Some(w)) => {
                                let missing = self.missing_patterns(&[literal.as_ref().unwrap_or(pat)], place.ty(), &w);
                                return Err(self.at(*let_at, format!("refutable pattern in local binding: {missing} not covered (E0005)")));
                            }
                            Some(None) => {}
                            // (a pattern coverage does not model (`let [Some(x)] = xs;`): tested at run time, a trap where it
                            // does not match, so nothing binds from a payload that is not there)
                            None if els.is_none() => {
                                let trap = self.b.create_block();
                                self.pat_test(pat, place, trap)?;
                                let cur = self.b.create_block();
                                self.b.ins().jump(cur, &[]);
                                self.b.switch_to_block(trap);
                                self.b.ins().trap(TrapCode::unwrap_user(2));
                                self.b.switch_to_block(cur);
                            }
                            None => {}
                        }
                    }
                    // `let PAT = e else { .. };`: 合わなければ else の (発散する) ブロックへ
                    // (the else block may match other scrutinees: the pattern binds from this one)
                    let scrut_saved = (self.bk.scrut.clone(), self.bk.scrut_place.clone(), self.rg.scrut.clone());
                    if let Some(else_b) = els {
                        let else_blk = self.b.create_block();
                        self.pat_test(pat, place, else_blk)?;
                        let cur = self.b.create_block();
                        self.b.ins().jump(cur, &[]);
                        self.b.switch_to_block(else_blk);
                        // (the scrutinee's temporaries are dropped before the else block, as in rustc: `let Some(x) =
                        // c.borrow().first().copied() else { c.borrow_mut().push(1); return }` does not panic)
                        self.drop_for_exit(usize::MAX, t0);
                        let (_, et) = self.block(else_b, Some(Ty::Never))?;
                        if et != Ty::Never {
                            return err(SP, "the `else` block of `let ... else` must diverge (return / break / panic)");
                        }
                        self.b.ins().trap(TrapCode::unwrap_user(2));
                        self.b.switch_to_block(cur);
                    }
                    self.bk.scrut = scrut_saved.0;
                    self.bk.scrut_place = scrut_saved.1;
                    self.rg.scrut = scrut_saved.2;
                    let ob = self.owned_binds;
                    let pm = self.bk.pat_moves;
                    let pre = if is_place_expr(init) { self.moved_root(init) } else { None };
                    let pv0 = (self.pat_moved.len(), self.pat_vars.len());
                    self.bk_bind_begin();
                    // (the pattern's position, after the `let`, where an error of a `x @ sub` in it is reported)
                    let parameter = matches!(init, Expr::Path(None, path) if path.pos.line == 0
                        && ident_of(path).is_some_and(|n| borrowck::synthetic_param(n) || n.starts_with("__exr_arg")));
                    let pat_at = if parameter { *let_at } else { Sp { line: let_at.line, col: let_at.col + 4 } };
                    let ap0 = std::mem::replace(&mut self.at_pat_at, (pat_at.line != 0).then_some(pat_at));
                    let owned_before_pattern = self.owned.len();
                    let assignment = std::mem::replace(&mut self.in_destructuring_assignment, blk.spos.is_assignment(i));
                    self.bk.tuple_first_receiver = self.bk.tuple_call_receiver.take()
                        .filter(|(at, ..)| matches!(pat, Pat::Tuple(_)) && *at == strip_paren(init) as *const Expr as usize)
                        .map(|(_, loan, fields)| (loan, fields));
                    let concrete_start = (!self.prog.ref_dispatch.is_empty() && self.is_concrete_pattern_input(init))
                        .then(|| self.scopes.last().map_or(0, Vec::len));
                    // (`let Some(a) = i.next() else { .. }` of `i: I` with `I: Iterator`: a is an `I::Item`, found before
                    // the pattern binds, which may shadow i)
                    let next_item = if ann_ty.is_none() && (self.prog.gen_tracked() || !self.gen_params.is_empty()) { self.next_item(pat, init) } else { None };
                    // A by-value struct pattern binds the same written types
                    // as individual field projections. Capture them before shadowing.
                    let mut written_fields = Vec::new();
                    if let Pat::Struct(_, fields, _) = pat
                        && !self.gen_params.is_empty() && !assignment
                        && let Some(Ty::Struct(sid)) = match ann_ty {
                            Some(ty) => self.gen_ann(ty),
                            None => self.gen_ty(init, 0),
                        }
                    {
                        for (name, field) in fields {
                            if let Some(ty) = self.written_field_ty(sid, name)
                                && self.prog.has_param(ty)
                            {
                                written_fields.push((field, ty));
                            }
                        }
                    }
                    // Resolve the initializer before any binding can shadow its path.
                    let mut fn_items = vec![];
                    if ann_ty.is_none() && self.user_code && !assignment
                        && let (Pat::Tuple(ps), Expr::Tuple(es)) = (pat, strip_paren(init))
                        && ps.len() == es.len()
                    {
                        for (p, e) in ps.iter().zip(es) {
                            if let Pat::Ident(_, _, name, None) = p && let Some(f) = self.fn_item_value(e) {
                                fn_items.push((name, f));
                            }
                        }
                    }
                    // Parameter patterns lower to leading lets over synthetic
                    // places. Keep each binding next to its parameter, so later
                    // arguments (including their remaining fields) drop first.
                    if parameter && let Some((_, _, flag)) = pre {
                        self.parameter_owner = Some(flag);
                    }
                    let r = self.pat_bind(pat, place, BindMode::Move);
                    self.parameter_owner = None;
                    self.bk.tuple_first_receiver = None;
                    self.in_destructuring_assignment = assignment;
                    self.at_pat_at = ap0;
                    self.bk_bind_end();
                    r?;
                    if let Some(start) = concrete_start {
                        self.record_concrete_pattern(start);
                    }
                    self.bind_next_item(pat, next_item);
                    for (field, ty) in written_fields {
                        self.bind_written_item(field, Some((ty, false)));
                    }
                    for (name, f) in fn_items {
                        if let Some((loc, Ty::Fn(_))) = self.lookup(name) {
                            self.rg.fn_item_locals.push((loc, f, true));
                        }
                    }
                    let binding_owners = self.owned.len() - owned_before_pattern;
                    if self.owned_binds > ob || self.bk.pat_moves > pm {
                        self.deref_move_check(init)?;
                    }
                    let remainder_start = self.temps.len();
                    if self.owned_binds > ob {
                        match pre {
                            Some((loc, t, f)) => {
                                let parts = self.pat_parts(place, pv0);
                                if !self.split_moved(init, loc, t, f, parts) {
                                    // (all of it moved, `let q @ _ = p;`: the flags of the parts an earlier move
                                    // split out too, as mark_moved clears them)
                                    self.clear_flag(f);
                                    let pfs: Vec<StackSlot> = self.parts.iter().filter(|p| p.0 == f).map(|p| p.3).collect();
                                    for pf in pfs {
                                        self.clear_flag(pf);
                                    }
                                }
                            }
                            None => {
                                let f = self.last_scrut;
                                // (a temporary: what the pattern leaves of it is dropped with the statement's others)
                                self.rel_parts = if is_place_expr(init) { None } else { self.pat_parts(place, pv0) };
                                let r = self.release(init, f);
                                self.rel_parts = None;
                                r?;
                            }
                        }
                    }
                    // (as for a plain let: what the bindings may borrow (a `ref` binding, a reference in the value)
                    // lives to the end of the block, the rest is dropped here: `let (n, _) = (c.borrow().len(), 0);`)
                    let before_extension = self.owned.len();
                    if extends_temps(init) || self.bk_ty(place.ty()).1 && borrowck::has_refs_with(self.prog, place.ty(), true) {
                        self.extend_temps(t0);
                    } else if self.bk_ty(place.ty()).1 {
                        self.extend_temps_but_guards(t0);
                    } else if format!("{pat:?}").contains("Ident(true") {
                        // (a `ref` binding keeps the value it refers to, not the statement's other temporaries:
                        // `let ref x = f(&t());` drops t()'s at the `;`)
                        self.extend_value_temp(t0, value_flag, remainder_start);
                    } else {
                        self.drop_temps(t0);
                    }
                    // Extended initializer temporaries outlive the pattern bindings. Their owners
                    // must precede the binding owners because scope exit walks this list in reverse.
                    let extended = self.owned.len() - before_extension;
                    if extended != 0 && binding_owners != 0 {
                        self.owned[before_extension - binding_owners..].rotate_right(extended);
                    }
                }
                Stmt::Let(Pat::Wild, ann_ty, init, None, let_at) => {
                    if let Some(t) = ann_ty {
                        self.self_projection_err(t).map_err(|e| self.at(*let_at, e))?;
                    }
                    // `let _ = e;`: 場所ならムーブしない。値ならすぐ drop する
                    let Some(init) = init else {
                        // (`let _: T;`: T must name a type (a well-formed one); nothing else happens)
                        if let Some(t) = ann_ty {
                            let a = self.parse_let_ty(t, st)?;
                            if self.user_code && let Some((x, tr)) = self.unmet_adt_bound(a, 0) {
                                return Err(self.at(*let_at, self.unmet_adt_message(x, &tr)));
                            }
                            self.rg_let_uninit(None, t, *let_at);
                        }
                        continue;
                    };
                    // (`let _ = s;` in a closure that does not capture s for it: it reads nothing)
                    if ann_ty.is_none() && crate::ast_closure::wild_root(init).is_some_and(|n| self.fake_reads.iter().any(|x| x == n) && self.lookup(n).is_none()) {
                        continue;
                    }
                    let let_sp0 = std::mem::replace(&mut self.rg.let_sp, *let_at);
                    // (or a projection whose associated type's value names lifetimes: `let _: <() as Foo>::Out = &a;`
                    // with `type Out = &'static u32`)
                    let proj = |a: &crate::parse::Ty| matches!(a, crate::parse::Ty::Path(Some(_), _)) && !self.prog.assoc_regions.is_empty();
                    // (or a fn pointer type that binds a lifetime it names (`for<'b> fn(&'b u32)`), which the value's
                    // type may not: rel_fn. Not one that elides them (`fn(&i32) -> &i32`): a call through a local of it
                    // keeps its argument's loan without the region check)
                    if !self.rg.on && self.rg.eligible && ann_ty.as_ref().is_some_and(|a| crate::regions::mentions_static(a) || proj(a) || (crate::regions::fn_ptr_ref(a, false, 0) && crate::regions::names_lt(a)) || regionck::alias_binds_twice(self.prog, a)) {
                        self.rg_late_on();
                    }
                    // (`let _ = Foo;` with Foo a unit struct (or a const) is a value: dropped at once)
                    let local = !matches!(init, Expr::Path(None, p) if ident_of(p).is_some_and(|n| self.lookup(n).is_none()
                        && !self.prog.const_index.get(n).is_some_and(|&ci| self.prog.consts[ci as usize].stat.is_some())));
                    // (`let _: u8 = "s";`: the annotation names a type, and the value is checked against it as a named
                    // binding's is: the expected type, then a deref coercion (`let _: *const u8 = &a;` with `a: Foo`
                    // stays an error))
                    // (a type zustc cannot read yet (`[(); foo()]`, `dyn Send`, `std::num::NonZero<u64>`) is not checked;
                    // a name of none of the program's is an error)
                    let ann = match ann_ty.as_ref().map(|t| (t, self.parse_let_ty(t, st))) {
                        Some((_, Ok(a))) => Some(a),
                        Some((t, Err(e))) if e.contains("cannot find type") && !names_std_path(t) => return Err(e),
                        // (and a Sized error, whatever the initializer: `let _: Vec<str> = loop {};`)
                        Some((_, Err(e))) if e.contains(crate::traits::SOLVED_NO) || e.contains("(E0284)") => return Err(e),
                        // (and another number of type arguments than the type's parameters, as of a named binding:
                        // `let _: Cell<&str, "a">` (E0107))
                        Some((_, Err(e))) if e.ends_with("(E0107)") || e.contains(" type arguments, but ") || e.starts_with("missing generics for `") => return Err(e),
                        _ => None,
                    };
                    // (a written type that names a struct of the program's whose parameter's bound does not hold, as of a
                    // named binding: `let _: AssertSync<Foo> = ..;` (E0277))
                    if self.user_code && let Some(a) = ann && let Some((x, tr)) = self.unmet_adt_bound(a, 0) {
                        return Err(self.at(*let_at, self.unmet_adt_message(x, &tr)));
                    }
                    if let Some(Ty::Struct(sid)) = ann && self.prog.is_prelude_rc(self.prog.base_of(sid)) {
                        self.hint_unsized_callback(init, Ty::Struct(sid));
                    }
                    let ann = ann.map(|a| {
                        if has_hole(self.prog, a) { self.peek(init).map_or(a, |t| fill_let_holes(self.prog, a, t)) } else { a }
                    });
                    let full = ann.filter(|&a| !has_hole(self.prog, a) && !self.prog.has_param(a));
                    // (a place of another type than the annotation's is coerced: a value, read)
                    // (a local `&dyn Sub` for a `&dyn Bar`: an upcast, or a mismatch. Inference records the place with the
                    // annotation's type, so the local's own is read: `let _: &dyn Baz = x;` of an `x: &dyn Bar` is E0308)
                    let local_object = || match strip_paren(init) {
                        Expr::Path(None, p) => ident_of(p).and_then(|n| self.lookup(n)).map(|(_, t)| t)
                            .filter(|&t| matches!((t, full), (Ty::Ref(false, Ty::Dyn(_)), Some(Ty::Ref(_, Ty::Dyn(_)))) | (Ty::Struct(_), Some(Ty::Struct(_))))),
                        _ => None,
                    };
                    let coerced = || full.is_some_and(|a| local_object().or_else(|| self.peek(init)).is_some_and(|pt| pt != a));
                    if is_place_expr(init) && local && !coerced() {
                        // (`let _ = x;` does not read x)
                        self.bk.place_depth += 1;
                        let r = self.place(init);
                        self.bk.place_depth -= 1;
                        let _ = r?;
                        self.bk_fake_read(init);
                    } else {
                        // (`let _: [(); 0] = [];`: an array literal takes its element type from it, holes and all)
                        let exp = match ann {
                            Some(a @ Ty::Array(_, n)) if n < crate::types::CONST_LEN_BASE
                                && matches!(strip_paren(init), Expr::Repeat(_, length) if crate::ast_types::infer_array_len(length)) => Some(a),
                            Some(a) if matches!(strip_paren(init), Expr::Array(_) | Expr::Repeat(..)) => Some(a).filter(|&a| !has_hole(self.prog, a)),
                            _ => full,
                        };
                        let ai0 = std::mem::replace(&mut self.ann_init, if ann_ty.is_some() { init as *const Expr as usize } else { 0 });
                        let ha0 = std::mem::replace(&mut self.hint_args, if ann_ty.as_ref().is_none_or(|a| matches!(a, crate::parse::Ty::Infer)) { first_arg(init) } else { 0 });
                        let r = match strip_paren(init) {
                            repeat @ Expr::Repeat(..) => self.repeat_lit(repeat, exp, true).map_err(|m| self.at(err_pos(init), m)),
                            _ => self.expr(init, exp),
                        };
                        self.ann_init = ai0;
                        self.hint_args = ha0;
                        let (mut v, mut t) = r?;
                        if t == Ty::Never {
                            diverged = true;
                            // (the annotation's type is well formed all the same: `let _: &'a S<'b> = loop {};`)
                            if let Some(at) = ann_ty.as_ref() {
                                self.rg_let_uninit(None, at, *let_at);
                            }
                            continue;
                        }
                        let full = full.or_else(|| ann.map(|a| fill_let_holes(self.prog, a, t)).filter(|&a| !has_hole(self.prog, a) && !self.prog.has_param(a)));
                        if let Some(a) = full.filter(|&a| a != t) {
                            if self.bk_on() && mut_through_shared(t, a) {
                                return Err(self.at(expr_start(init), MUT_THROUGH_SHARED.to_string()));
                            }
                            let (v2, t2) = self.deref_coerce(v, t, a);
                            if t2 == a {
                                v = v2;
                                t = t2;
                            }
                            // (`*mut T` where `*const T` is written: the same pointer. Types apart in their lifetimes only
                            // (`dyn Foo<Bar = &'a u32>`, which keeps the text of its bounds) are the region check's)
                            let ptr = matches!((t, a), (Ty::Ptr(true, x), Ty::Ptr(false, y)) if x == y);
                            if !ptr && !self.apart_in_lifetimes(t, a) {
                                self.same(SP, t, a).map_err(|m| self.at(value_pos(init), m))?;
                            }
                        }
                        if self.user_code && !self.prog.unused_drop_lints.is_empty() && self.needs_drop(t) {
                            let (line, col) = self.origin.diagnostic_pos(*let_at);
                            if crate::program::Program::denied_at(&self.prog.unused_drop_lints, (line, col.saturating_sub(1))) {
                                return Err(self.at(*let_at, "non-binding let on a type that has a destructor".into()));
                            }
                        }
                        if let Some(v) = v {
                            self.own_temp(v, t);
                        }
                    }
                    // (`let _: Covariant<'short> = c;`: the value flows into the annotation's type)
                    if let Some(a) = ann_ty {
                        self.rg_let_wild(a, init);
                    }
                    self.rg.let_sp = let_sp0;
                    // (`let _ = &t();` extends t()'s temporary to the block's end, as a named let does)
                    if extends_temps(init) {
                        self.extend_temps(t0);
                    } else {
                        self.drop_temps(t0);
                    }
                }
                Stmt::Let(pat, ann_ty, init, _, let_at) => {
                    let name = pat_name(pat)?;
                    // A rest pattern cannot infer an unknown tuple's arity
                    // from assignments following the match.
                    if init.is_none() && ann_ty.is_none()
                        && let Some(Stmt::Expr(Expr::Match(value, arms), _)) = blk.stmts.get(i + 1)
                        && matches!(strip_paren(value), Expr::Path(None, p) if ident_of(p) == Some(name.as_str()))
                        && arms.first().is_some_and(|arm| matches!(&arm.pat, Pat::Tuple(parts) if parts.iter().any(|p| matches!(p, Pat::Rest))))
                    {
                        return Err(self.at(*let_at, format!("type annotations needed for `{name}` (E0282)")));
                    }
                    // The call fixes the arity even when its closure has
                    // untyped parameters that cannot yet be inferred.
                    if self.user_code && ann_ty.is_none()
                        && let Some(Expr::Closure(_, params, _, _, _)) = init
                        && let Some(Stmt::Expr(Expr::Call(callee, args), _)) = blk.stmts.get(i + 1)
                        && let Expr::Path(None, path) = &**callee
                        && ident_of(path) == Some(&name)
                        && params.len() != args.len()
                    {
                        return Err(self.at(path.pos, format!("this function takes {} arguments but {} supplied (E0057)", params.len(), args.len())));
                    }
                    // Field lookup and indexing must choose a receiver before
                    // later uses can constrain an unqualified Default call.
                    if self.user_code && ann_ty.is_none()
                        && let Some(init) = init
                        && let Some(Stmt::Expr(access, _)) = blk.stmts.get(i + 1)
                        && let Expr::Field(receiver, ..) | Expr::Index(receiver, ..) = strip_paren(access)
                        && matches!(strip_paren(receiver), Expr::Path(None, path) if ident_of(path) == Some(&name))
                    {
                        let mut value = strip_paren(init);
                        while let Expr::Ref(_, inner) = value { value = strip_paren(inner); }
                        if let Expr::Call(f, args) = value && args.is_empty()
                            && matches!(&**f, Expr::Path(None, p) if matches!(p.segs.as_slice(), [tr, method]
                                if tr.name == "Default" && tr.args.is_empty() && method.name == "default" && method.args.is_empty()))
                        {
                            return Err(self.at(*let_at, format!("type annotations needed for `{name}` (E0282)")));
                        }
                    }
                    // Range expressions use ops::Range and its siblings.
                    // The new range module has distinct nominal types.
                    if let (Some(crate::parse::Ty::Path(None, path)), Some(Expr::Range(..))) = (ann_ty, init)
                        && let [root, module, ty] = path.segs.as_slice()
                        && matches!(root.name.as_str(), "core" | "std") && module.name == "range"
                        && matches!(ty.name.as_str(), "Range" | "RangeFrom" | "RangeInclusive")
                    {
                        return Err(self.at(*let_at, format!("mismatched types: expected `{}::range::{}`, found an `ops` range (E0308)", root.name, ty.name)));
                    }
                    if let Some(t) = ann_ty {
                        self.body_lifetimes(t, *let_at)?;
                    }
                    // (`let f: fn(&u8) = take;` of `fn take<T>(_: T)`: T is one type, of one region, which the fn pointer
                    // type's parameter is not)
                    if let (Some(a @ crate::parse::Ty::Fn(..)), Some(i @ Expr::Path(None, _))) = (ann_ty, init) {
                        if self.user_code && self.generic_fn_fnptr(a, i) {
                            return Err(self.at(borrowck::pos(i), "mismatched types: one type is more general than the other (E0308) (the fn's type parameter is one type for one lifetime; the fn pointer type's parameter is of every lifetime)".to_string()));
                        }
                    }
                    // (#144: the binding's type as the generic body has it, for gen_ty)
                    if self.prog.gen_tracked() || !self.gen_params.is_empty() {
                        let g = match ann_ty {
                            Some(t) => self.gen_ann(t),
                            None => init.as_ref().and_then(|i| self.gen_ty(i, 0)),
                        };
                        // (or an iterator of such items, `let mut it = i.peekable();`)
                        self.gen_iter_pending = match (g, ann_ty, init) {
                            (None, None, Some(init)) => self.gen_iter_item(init, 0).map(|item| (name.clone(), self.scopes.len(), item)),
                            _ => None,
                        };
                        self.gen_pending = g.map(|g| (name.clone(), self.scopes.len(), g));
                    } else if !self.env.params.is_empty() && !self.prog.multi_trait_methods.is_empty() && ann_ty.is_none()
                        && let Some(t) = init.as_ref().and_then(|i| self.concrete_struct_literal(i))
                    {
                        // (where the generic body's types are not followed, a closure's: a struct's value of no type
                        // parameter, `let s = S;`, for bound_method_call's by_type, which the instance's S is not a T's)
                        self.gen_pending = Some((name.clone(), self.scopes.len(), t));
                    }
                    // (a value that is no type parameter's, `let s = W(x);`, for by_type: never_param)
                    self.not_param_pending = (!self.env.params.is_empty() && !(self.prog.multi_trait_methods.is_empty() && self.prog.bound_inherent_methods.is_empty()) && ann_ty.is_none()
                        && init.as_ref().is_some_and(|i| self.never_param(i, false)))
                        .then(|| (name.clone(), self.scopes.len()));
                    // (the annotation as written, where it has holes: Bk::hint_ann_next)
                    let mut holed = None;
                    let ann = match ann_ty {
                        // (`let v: Vec<Box<_>> = Vec::new();`: the holes are what inference found, when it did)
                        Some(t) => {
                            let mut a = self.parse_let_ty(t, st)?;
                            if let Ty::Ref(mutable, Ty::Dyn(text)) = a && text.contains('_') {
                                if let Some(Expr::Ref(_, expr)) = init.as_ref().map(strip_paren)
                                    && let Some(bound) = self.closure_input_types(text, strip_paren(expr))
                                {
                                    a = Ty::Ref(mutable, intern(Ty::Dyn(crate::types::intern_str(&bound))));
                                }
                                if let Some(Expr::Path(None, p)) = init.as_ref().map(strip_paren)
                                    && let Some((_, source)) = ident_of(p).and_then(|n| self.lookup(n))
                                {
                                    a = fill_object_arguments(a, source);
                                }
                                // A subsequent annotation on the same binding can
                                // constrain the arguments of the unsizing coercion.
                                for stmt in &blk.stmts[i + 1..] {
                                    let Stmt::Let(pat, annotation, value, ..) = stmt else { continue };
                                    if let Some(Expr::Path(None, p)) = value.as_ref().map(strip_paren)
                                        && ident_of(p) == Some(name.as_str())
                                        && let Some(t) = annotation
                                        && let Ok(target) = self.parse_let_ty(t, stmt)
                                    {
                                        a = fill_object_arguments(a, target);
                                    }
                                    if crate::ast_closure::pat_binds_name_pub(pat, &name) { break; }
                                }
                            }
                            if self.bk_on() && has_hole(self.prog, a) {
                                holed = Some(a);
                            }
                            // (a written type that names a struct of the program's whose parameter's bound does not
                            // hold: `let baz: Foo<usize>` with `struct Foo<T: Trait>` (E0277))
                            if self.user_code {
                                if let Some((x, tr)) = self.unmet_adt_bound(a, 0) {
                                    return Err(self.at(*let_at, self.unmet_adt_message(x, &tr)));
                                }
                            }
                            match self.lets.get(&crate::ast_infer::stmt_key(st)).copied() {
                                Some(inf) => Some(fill_let_holes(self.prog, a, inf)),
                                _ => Some(a),
                            }
                        }
                        // (型推論は強制変換の行き先 `[T]` などを入れてしまうことがあるので、サイズ不定の型は使わない)
                        None => self
                            .lets
                            .get(&crate::ast_infer::stmt_key(st))
                            .copied()
                            .filter(|t| !t.is_unsized()),
                    };
                    // A by-value local must have a known size, even when
                    // the initializer denotes a place, such as s[..] or *s.
                    if self.user_code && let_at.line != 0 && let Some(expr) = init {
                        let unsized_ty = match strip_paren(expr) {
                            Expr::Unary(op, _, _) if op == "*" => ann.filter(|t| t.is_unsized()),
                            Expr::Index(base, key, _) if ann_ty.is_none() && matches!(strip_paren(key), Expr::Range(..)) => {
                                match self.peek(base).map(|t| self.strip_refs(t)) {
                                    Some(Ty::Slice(e) | Ty::Array(e, _)) => Some(Ty::Slice(e)),
                                    Some(Ty::Str) => Some(Ty::Str),
                                    _ => None,
                                }
                            }
                            _ => None,
                        };
                        if let Some(ty) = unsized_ty {
                            let at = Sp { line: let_at.line, col: let_at.col + 4 };
                            return Err(self.at(at, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(ty))));
                        }
                    }
                    // (assert_eq! の展開: 右の値の型は左と同じ)
                    // (nor a `vec!` of string literals: `assert_eq!(v, vec!["a"])` of a `v: Vec<String>` compares with
                    // a `Vec<&str>`, by `impl PartialEq<Vec<U>> for Vec<T>`)
                    let str_lit = |e: &Expr| matches!(strip_paren(e), Expr::Lit(t, _) if matches!(lit::lit(t), Some(Lit::Str(_))));
                    let hintable = |e: &Expr| {
                        let e = match e {
                            Expr::Ref(_, x) => strip_paren(x),
                            e => e,
                        };
                        let str_items = |body: &Expr| matches!(body, Expr::Array(items) if items.iter().any(str_lit));
                        let str_vec = matches!(e, Expr::Macro(p, g, _) if p.segs.len() == 1 && p.segs[0].name == "vec"
                            && match self.macro_args_of(g).and_then(|a| a.first().copied()) {
                                Some(body) => str_items(body),
                                None => crate::ast_closure::vec_body_in(g, self.mbase).is_some_and(|body| str_items(&body)),
                            });
                        !str_lit(e) && !str_items(e) && !str_vec
                    };
                    let other = match name.as_str() {
                        "__exr_r" => Some("__exr_l"),
                        "__exr_l" => Some("__exr_r"),
                        _ => None,
                    };
                    let hint = match (init, other) {
                        (Some(i), Some(o)) if ann.is_none() && hintable(i) => self.lookup(o).map(|x| x.1),
                        _ => None,
                    };
                    if let Some(crate::parse::Ty::Fn(inputs, _, _)) = ann_ty
                        && !inputs.is_empty() && inputs.iter().all(|t| matches!(t, crate::parse::Ty::Infer))
                    {
                        self.check_inferred_fn_inputs(&name, inputs.len(), &blk.stmts[i + 1..])?;
                    }
                    // A deferred binding has storage but its drop flag stays clear until assignment.
                    let Some(init) = init else {
                        let ann = ann.filter(|&a| !has_hole(self.prog, a));
                        let Some(ty) = ann.filter(|&t| !self.prog.has_param(t)) else {
                            if !self.prog.struct_index.contains_key("Box") && !self.prog.aliases.contains_key("Box")
                                && let Some(at) = recursive_box_assignment(&name, &blk.stmts[i + 1..])
                            {
                                return Err(self.at(at, "overflow assigning `Box<_>` to `_` (E0275)".to_string()));
                            }
                            if let Some(e) = blk.stmts.get(i + 1).and_then(|st| self.deferred_result_error(&name, st)) {
                                return Err(e);
                            }
                            if let Some((first, untyped)) = self.texts.array_origin && first == *let_at {
                                return Err(self.at(untyped, "type annotations needed (E0282)".into()));
                            }
                            return err(SP, "cannot infer the type of this `let`; annotate it");
                        };
                        if self.check_unsized_assoc_locals {
                            self.check_assoc_local_sized(ty, *let_at)?;
                        }
                        let v = if ty.is_agg() {
                            let a = self.temp(ty);
                            self.zero(a, ty);
                            Some(a)
                        } else {
                            match clif_ty(ty) {
                                None => None,
                                Some(ct) if ct == types::F64 => Some(self.b.ins().f64const(0.0)),
                                Some(ct) if ct == types::F32 => Some(self.b.ins().f32const(0.0)),
                                Some(ct) if ct == types::I128 => Some(self.int_const(Ty::I128, 0)),
                                Some(ct) => Some(self.b.ins().iconst(ct, 0)),
                            }
                        };
                        self.bk.uninit_next = true;
                        self.bk.mut_next = pat_mut(pat);
                        // (the declaration, where unused_mut is reported)
                        let let_sp0 = std::mem::replace(&mut self.rg.let_sp, *let_at);
                        self.bind(name.clone(), ty, v);
                        self.rg.let_sp = let_sp0;
                        // (the annotation's type is well formed; the value assigned later flows into it)
                        if let Some(t) = ann_ty {
                            self.rg_let_uninit(Some(&name), t, *let_at);
                        }
                        continue;
                    };
                    // (`let f1 = f;` with f a generic fn and no annotation: f1 is f, instantiated at each call; so is a fn
                    // with lifetime parameters, whose calls the region check sees then)
                    if let (None, Some(id)) = (ann_ty, self.fn_item(init)) {
                        let tf = matches!(init, Expr::Path(_, ip) if ip.segs.last().is_some_and(|s| !s.args.is_empty()));
                        let s = &self.prog.sigs[id as usize];
                        let lts = self.rg.on && s.regions.as_deref().is_some_and(|r| !r.lts.is_empty());
                        if (s.is_generic() || lts) && !tf && !matches!(pat, Pat::Ident(_, true, ..)) {
                            let a: &Expr = self.keep_expr(init.clone());
                            self.fn_aliases.retain(|x| x.0 != name);
                            self.fn_aliases.push((name.clone(), a));
                            continue;
                        }
                    }
                    // (`let g = Tr::m;`: a trait's method, whose impl only the calls choose: g is `Tr::m` at each call)
                    if let (None, Expr::Path(None, ip)) = (ann_ty, init) {
                        if ip.segs.len() == 2
                            && ip.segs.iter().all(|s| s.args.is_empty())
                            && self.prog.traits.contains_key(&ip.segs[0].name)
                            && self.lookup(&ip.segs[0].name).is_none()
                            && !matches!(pat, Pat::Ident(_, true, ..))
                            && self.fn_item(init).is_none()
                        {
                            let a: &Expr = self.keep_expr(init.clone());
                            self.fn_aliases.retain(|x| x.0 != name);
                            self.fn_aliases.push((name.clone(), a));
                            continue;
                        }
                    }
                    // Later uses can infer an array element type, but cannot
                    // retroactively unsize a field of an unannotated aggregate.
                    let mut ann = ann;
                    if ann_ty.is_none() && self.user_code && let Some(Ty::Struct(sid)) = ann {
                        let fields = match strip_paren(init) {
                            Expr::Tuple(xs) => Some(xs),
                            Expr::Call(f, xs) if xs.len() == 1 && self.std_struct_name(sid) == "Option"
                                && matches!(&**f, Expr::Path(None, path) if path.segs.last().is_some_and(|seg| seg.name == "Some")
                                    && path.segs.iter().all(|seg| seg.args.is_empty())) => Some(xs),
                            _ => None,
                        };
                        if let Some(fields) = fields {
                            let args = &self.prog.structs[sid as usize].args;
                            let mut fixed = None;
                            for (i, (field, ty)) in fields.iter().zip(args).enumerate() {
                                if let (Expr::Ref(m, x), Ty::Ref(_, Ty::Slice(elem))) = (strip_paren(field), ty)
                                    && let Expr::Array(elems) = strip_paren(x)
                                {
                                    fixed.get_or_insert_with(|| args.clone())[i] = Ty::Ref(*m, intern(Ty::Array(*elem, elems.len() as u32)));
                                }
                            }
                            if let Some(args) = fixed {
                                ann = Some(Ty::Struct(self.prog.instantiate(self.prog.base_of(sid), args)?));
                            }
                        }
                    }
                    // Fill the pointee before lowering an unsizing
                    // coercion to a raw slice or a struct with a slice tail.
                    if let Some(t @ Ty::Ptr(..)) = ann && has_hole(self.prog, t)
                        && let Some(actual @ Ty::Ref(..)) = self.peek(init)
                    {
                        ann = Some(fill_let_holes(self.prog, t, actual));
                    }
                    // (`let x: &[_] = &[1, 2];`: the slice of the array's element type)
                    let ann = match ann {
                        Some(Ty::Ref(m, Ty::Slice(e))) if has_hole(self.prog, **e) => match self.peek(init) {
                            Some(Ty::Ref(_, Ty::Array(ae, _))) => Some(Ty::Ref(m, intern(Ty::Slice(*ae)))),
                            // Keep the annotated slice type through the box deref, including for &mut [_].
                            Some(Ty::Ref(_, Ty::Box(Ty::Slice(element)))) => {
                                let element = fill_let_holes(self.prog, **e, **element);
                                Some(Ty::Ref(m, intern(Ty::Slice(intern(element)))))
                            }
                            _ => ann,
                        },
                        a => a,
                    };
                    self.bk_frame();
                    self.bk.move_mut_next = ann_ty.is_none();
                    // (`let b = a;`: what the type inference found is not an annotation; not of a macro's `let`)
                    self.bk.move_mut_hint = ann_ty.is_none() && !name.starts_with("__exr_") && matches!(strip_paren(init), Expr::Path(None, _));
                    self.bk.hint_next = (ann_ty.is_none() || holed.is_some()) && !name.starts_with("__exr_");
                    self.bk.hint_ann_next = holed;
                    let ext0 = self.bk.direct.len();
                    let ext1 = self.bk.extended.len();
                    if self.bk_on() {
                        borrowck::direct_temps_let(self.prog, init, &mut self.bk.direct);
                        borrowck::direct_ref_recv(self.prog, init, &mut self.bk.direct);
                        // (`let x = &f();`: the temporary lives as long as x's block; also within the initializer's
                        // extending expressions, `let x = Some(&f());`)
                        borrowck::extended_refs(self.prog, init, &mut self.bk.extended);
                    }
                    // (a function the gate left out, with `let x: &'static T = ..`: from here on, a borrow of what it
                    // owns must not have to be 'static. What came before has no trees and adds no constraint)
                    let static_cast = || matches!(strip_paren(init), Expr::Cast(_, t) if crate::regions::mentions_static(t));
                    let ctor_lts = || self.prog.path_lts && self.inline_depth == 0 && crate::regions::writes_path_lts(init);
                    let proj = |a: &crate::parse::Ty| matches!(a, crate::parse::Ty::Path(Some(_), _)) && !self.prog.assoc_regions.is_empty();
                    if !self.rg.on && self.rg.eligible && (static_cast() || ann_ty.as_ref().is_some_and(|a| crate::regions::mentions_static(a) || proj(a) || (crate::regions::fn_ptr_ref(a, false, 0) && crate::regions::names_lt(a)) || regionck::alias_binds_twice(self.prog, a)) || ctor_lts()) {
                        self.rg_late_on();
                    }
                    let let_sp0 = std::mem::replace(&mut self.rg.let_sp, *let_at);
                    // The bindings in a lowered comparison share the statement lifetime
                    // of their operands, just like those introduced by assert_eq!.
                    let generated = let_at.line == 0 && (name.starts_with("__ufcs_") || name.starts_with("__exr_"));
                    let ml0 = std::mem::replace(&mut self.bk.macro_let, generated);
                    let plain = if ann_ty.is_none() && self.bk_on() { borrowck::value_tail(init) as *const Expr as usize } else { 0 };
                    let plain0 = std::mem::replace(&mut self.bk.plain_init, plain);
                    let ai0 = std::mem::replace(&mut self.ann_init, if ann_ty.is_some() { init as *const Expr as usize } else { 0 });
                    let ha0 = std::mem::replace(&mut self.hint_args, if ann_ty.as_ref().is_none_or(|a| matches!(a, crate::parse::Ty::Infer)) { first_arg(init) } else { 0 });
                    let args_start = self.mark_format_args_scopes(init);
                    let lit = match strip_paren(init) {
                        lit @ Expr::Struct(_, _, None) if self.bk_on() => lit as *const Expr as usize,
                        _ => 0,
                    };
                    let lit0 = std::mem::replace(&mut self.bk.lit_fields_for, lit);
                    if let Some(Ty::Struct(sid)) = ann && self.prog.is_prelude_rc(self.prog.base_of(sid)) {
                        self.hint_unsized_callback(init, Ty::Struct(sid));
                    }
                    let r = self.expr(init, ann.or(hint)).map_err(|e| {
                        if e.contains("type annotations needed") && let Some(error) = blk.stmts.get(i + 1)
                            .and_then(|st| self.deferred_arity_error(&name, init, st))
                        {
                            return error;
                        }
                        if ann.is_none() && hint.is_none() && e.contains("cannot infer type parameter")
                            && let Some(error) = blk.stmts.get(i + 1).and_then(|st| self.deferred_field_error(&name, init, st))
                        {
                            return error;
                        }
                        // With a single arm and no expected type, the type
                        // variable belongs to the binding of the whole match.
                        if ann.is_none() && hint.is_none() && matches!(strip_paren(init), Expr::Match(_, arms) if arms.len() == 1)
                            && e.contains("cannot infer type parameter")
                        {
                            self.at(*let_at, format!("type annotations needed for `{name}` (E0282)"))
                        } else { e }
                    });
                    self.bk.lit_fields_for = lit0;
                    self.ann_init = ai0;
                    self.hint_args = ha0;
                    self.bk.plain_init = plain0;
                    // (`let b: &mut T = a;` / `let b: &T = s.f;` with a place of a `&mut T`: a coercion site, b reborrows
                    // what it points to (rustc's `&mut *a` / `&*s.f`), not a copy or a move of it: a use of `*a` while b
                    // lives conflicts)
                    if let (true, Some(w @ Ty::Ref(..))) = (r.is_ok() && ann_ty.is_some(), ann) {
                        self.bk_reborrow_let(init, w);
                    }
                    // (`let v: &T = x.borrow().0;` with the field a `&mut T`: a coercion site, v reborrows `*x.borrow().0`
                    // through the temporary guard, which goes away at the end of the statement (E0716 when v is used
                    // after): rustc's `&*`, which the `let` does not extend, as it is not written)
                    if let (true, Some(Ty::Ref(m, _)), Some(Ty::Ref(true, _))) = (r.is_ok() && ann_ty.is_some() && self.bk_on(), ann, self.owned_field_ty(init)) {
                        if let Some(t) = self.temp_root(init).and_then(|x| self.peek(x)) {
                            if self.bk_place(init).is_none() {
                                self.bk.direct.push(init as *const Expr as usize);
                                self.bk_temp_borrow(init, m, t);
                            }
                        }
                    }
                    self.bk.macro_let = ml0;
                    self.format_args_scopes.truncate(args_start);
                    self.bk.direct.truncate(ext0);
                    self.bk.extended.truncate(ext1);
                    // The initializer's borrows belong to its binding. A break value can
                    // carry borrows out of the initializer directly.
                    let srcs = if self.bk_on() && breaks_value(init, 0) {
                        self.bk_frame_end()
                    } else {
                        self.bk_frame_end_quiet()
                    };
                    let (mut v, mut t) = r?;
                    if t == Ty::Never {
                        // (the code after it is unreachable but still checked: `let y: u32 = x;` with `x: !`)
                        diverged = true;
                        // Keep the binding's type for checking unreachable code. Its initializer never supplies a value.
                        match ann.filter(|&a| !has_hole(self.prog, a) && !self.prog.has_param(a)) {
                            Some(a) => {
                                let v = if a.is_agg() {
                                    let tmp = self.temp(a);
                                    self.zero(tmp, a);
                                    Some(tmp)
                                } else {
                                    clif_ty(a).map(|ct| if ct == types::I128 { self.int_const(Ty::I128, 0) } else if ct.is_float() { if ct == types::F64 { self.b.ins().f64const(0.0) } else { self.b.ins().f32const(0.0) } } else { self.b.ins().iconst(ct, 0) })
                                };
                                self.bk.uninit_next = self.needs_drop(a);
                                self.bind(name.clone(), a, v);
                                // (and the annotation's type is well formed, as with any initializer:
                                // `let _: &'a S<'b> = loop {};` needs 'b: 'a)
                                if let Some(at) = ann_ty.as_ref() {
                                    self.rg_let_uninit(Some(&name), at, *let_at);
                                }
                            }
                            None => {
                                if let Some(at) = ann_ty.as_ref() {
                                    self.rg_let_uninit(None, at, *let_at);
                                }
                                self.bind(name, Ty::Never, None)
                            }
                        }
                        self.rg.let_sp = let_sp0;
                        continue;
                    }
                    // (an annotation with holes, of another struct than the value's: `let x: Foo<_> = Bar::<usize>(..)`. No
                    // coercion makes one struct another)
                    if let (Some(Ty::Struct(a)), Ty::Struct(b), true) = (ann, t, ann_ty.is_some()) {
                        let p = self.prog;
                        if has_hole(p, Ty::Struct(a)) && p.base_of(a) != p.base_of(b) && !p.is_tuple(a) && !p.is_tuple(b) && !p.has_param(t) && p.structs[b as usize].placeholder.is_none() && !p.closure_of_struct.contains_key(&p.base_of(b)) {
                            let m = format!("mismatched types: expected `{}`, found `{}`", p.tn(Ty::Struct(a)), p.tn(t));
                            return Err(self.at(expr_start(init), m));
                        }
                    }
                    let mut ann = ann.map(|a| fill_let_holes(self.prog, a, t)).filter(|&a| !has_hole(self.prog, a));
                    if ann_ty.is_none() && matches!((t, ann), (Ty::Fn(actual), Some(Ty::Fn(inferred))) if actual.coerces_to(inferred)) {
                        ann = None;
                    }
                    // (型推論の結果 (注釈なし) と違う: `&&str` → `&str` は deref の強制変換、それでも違えば実際の型)
                    if let Some(a) = ann.filter(|&a| a != t) {
                        if self.bk_on() && mut_through_shared(t, a) {
                            return Err(self.at(expr_start(init), MUT_THROUGH_SHARED.to_string()));
                        }
                        let (v2, t2) = self.deref_coerce(v, t, a);
                        if t2 == a {
                            v = v2;
                            t = t2;
                        } else if ann_ty.is_none() {
                            ann = None;
                        }
                    }
                    let ty = ann.unwrap_or(t);
                    // (`*mut T` where `*const T` is written: the same pointer)
                    if let (Ty::Ptr(true, x), Ty::Ptr(false, y)) = (t, ty) {
                        if x == y {
                            t = ty;
                        }
                    }
                    // (a higher-ranked closure trait object where one of its instances is written: `&dyn Fn(&i32) ->
                    // &i32` as a `&dyn Fn(&'static i32) -> &'static i32`, a subtype (codegen/sub-principals-in-codegen))
                    if t != ty && (self.hr_dyn_subtype(t, ty) || self.hr_dyn_instance(t, ty, value_pos(init))) {
                        t = ty;
                    }
                    let written_dyn = dyn_owner_object(self.prog, ty);
                    let stable_dyn = (written_dyn.is_some()
                        || !self.rg.dyn_inference_groups.is_empty()
                            && matches!(ty, Ty::Box(inner) if boxes_to_dyn(*inner)))
                        && match pat_mut(pat) {
                            Some(false) => true,
                            Some(true) => !dyn_local_may_change(&blk.stmts[i + 1..], &name),
                            None => false,
                        };
                    let ty = if t != ty && stable_dyn && self.elided_dyn_instance(ty, t)
                        && let Some((Ty::Dyn(written), Ty::Dyn(inferred))) = written_dyn.zip(dyn_owner_object(self.prog, t))
                        && {
                            let (_, written_send, written_sync) = crate::types::dyn_autos(written);
                            let (_, inferred_send, inferred_sync) = crate::types::dyn_autos(inferred);
                            (written_send, written_sync) == (inferred_send, inferred_sync)
                        }
                    {
                        t
                    } else {
                        ty
                    };
                    // (a block's value is its tail's: rustc points there, `let _: ! = { 'a: while break 'a {} };`)
                    self.same(SP, t, ty).map_err(|m| self.at(value_pos(init), m))?;
                    if self.check_unsized_assoc_locals {
                        self.check_assoc_local_sized(ty, value_pos(init))?;
                    }
                    self.bk.mut_next = pat_mut(pat);
                    let rg_init = if self.rg_on() { self.rt_expr(init) } else { None };
                    let opaque_once = ty.is_agg() && (self.opaque_once_expr(init) || self.inferred_once_result(init, ty));
                    let coercion = stable_dyn.then(|| self.dyn_coercion_lifetimes(init, ty)).flatten();
                    let ty = coercion.as_ref().map_or(ty, |c| c.ty);
                    let origin = if stable_dyn {
                        self.dyn_input(init)
                    } else { None };
                    let tuple = if !self.rg.dyn_inference_groups.is_empty() && matches!(ty, Ty::Struct(s) if self.prog.is_tuple(s))
                        && pat_mut(pat) == Some(false)
                    {
                        self.dyn_tuple_fields(init)
                    } else { None };
                    let const_drop = self.const_fn && self.bk_on();
                    let const_source = if const_drop { self.bk_const_move_source(init) } else { None };
                    // (`let p = foo;` / `let v = vec![foo];` with no type written: p's type is foo's own, `fn() {foo}`,
                    // which has no Debug, PartialEq and so on, not the fn pointer zustc gives it)
                    let fn_item_init = if ann_ty.is_none() && self.user_code && self.ty_holds_fn(ty) {
                        // In an unannotated collection, the first mutation
                        // fixes the type of the stored item. Later uses cannot
                        // turn the whole collection into one of fn pointers.
                        let mutation = match (ty, strip_paren(init)) {
                            (Ty::Struct(s), Expr::Macro(p, g, _)) if self.std_struct_name(s) == "Vec"
                                && is_ident(p, "vec") && matches!(g.text.trim(), "" | "[]" | "{}" | "()") => Some(("push", 0)),
                            (Ty::Struct(s), Expr::Call(callee, args)) if args.is_empty()
                                && matches!(self.std_struct_name(s), "Vec" | "HashMap" | "BTreeMap")
                                && matches!(&**callee, Expr::Path(None, p) if p.segs.iter().all(|s| s.args.is_empty())
                                    && p.segs.last().is_some_and(|s| s.name == "new")
                                    && p.segs.iter().rev().nth(1).is_some_and(|t| t.name == self.std_struct_name(s))) =>
                                Some(if self.std_struct_name(s) == "Vec" { ("push", 0) } else { ("insert", 1) }),
                            _ => None,
                        };
                        let mut stored = None;
                        if let Some((operation, index)) = mutation {
                            for next in &blk.stmts[i+1..] {
                                let Stmt::Expr(Expr::MethodCall(receiver, method, _, args, span), _) = next else { break };
                                if method != operation || !matches!(&**receiver, Expr::Path(None, p) if ident_of(p) == Some(&name)) { break; }
                                let Some(argument) = args.get(index) else { break };
                                let Some(item) = self.fn_item_value(argument) else { break };
                                if stored.is_some_and(|f| f != item) {
                                    return Err(self.at(span.at, "mismatched types: different fn items have unique types (E0308)".to_string()));
                                }
                                stored = Some(item);
                            }
                        }
                        match self.fn_item_value(init) {
                            Some(f) => Some((f, true)),
                            None => stored.or_else(|| self.fn_item_within(init, 0)).map(|f| (f, false)),
                        }
                        .filter(|&(f, _)| !self.prog.sigs[f as usize].is_generic())
                    } else { None };
                    let before_binding = self.owned.len();
                    self.bind(name.clone(), ty, v);
                    if let Some((f, direct)) = fn_item_init && let Some((loc, _)) = self.lookup(&name) {
                        self.rg.fn_item_locals.push((loc, f, direct));
                    }
                    if const_drop {
                        self.bk_const_variant(&name, init, const_source);
                    }
                    if let Some(fields) = tuple && let Some((loc, _)) = self.lookup(&name) {
                        self.rg.dyn_tuples.push((loc, fields));
                    }
                    if let Some((source, _)) = origin && let Some((loc, _)) = self.lookup(&name) {
                        self.rg.dyn_origins.push((loc, source));
                    }
                    if let Some(coercion) = coercion && origin.is_none() && let Some((loc, _)) = self.lookup(&name) {
                        if let Some(groups) = coercion.groups {
                            self.rg.dyn_inference_groups.push((loc, groups));
                        }
                        self.rg_dyn_coercion_bounds(&coercion.bounds, Some(loc), &[], value_pos(init));
                    }
                    if opaque_once {
                        if let Some((loc, _)) = self.lookup(&name) { self.bk.opaque_once.push(loc); }
                    }
                    self.bk_def_named(&name, &srcs, init);
                    self.rg_let(&name, ann_ty.as_ref(), init, rg_init);
                    self.rg.let_sp = let_sp0;
                    // (rustc drops a let initializer's temporaries at the end of the statement, unless the initializer
                    // extends them (`let r = &f();`, `let p: *const S = &S::new();`). zustc also keeps them when the
                    // bound value may hold a reference, which rustc rejects when it borrows a temporary (E0716) and
                    // zustc does not see yet. A RefCell guard in `let n = *c.borrow();` must not outlive the let, nor
                    // a Mutex guard in `let job = jobs.lock().unwrap().pop();` of `Box<dyn FnOnce() + Send>` jobs
                    // (extend_temps_but_guards))
                    if extends_temps(init) || self.bk_ty(ty).1 && borrowck::has_refs_with(self.prog, ty, true) {
                        self.extend_temps(t0);
                    } else if self.bk_ty(ty).1 {
                        self.extend_temps_but_guards(t0);
                    } else {
                        self.drop_temps(t0);
                    }
                    // The binding can use the borrowed temporary from its
                    // destructor. It must drop first, as on the unwind path.
                    if self.owned.len() > before_binding + 1 && self.needs_drop(ty) {
                        self.owned[before_binding..].rotate_left(1);
                    }
                }
                // (`;` の付いたマクロの文。末尾の `vec![]` などは式として期待型を渡す)
                Stmt::Expr(Expr::Macro(p, g, sp), semi) if *semi => {
                    let saved = std::mem::replace(&mut self.mbase, sp.at);
                    let saved_s = std::mem::replace(&mut self.mstart, sp.start);
                    let r = self.macro_(p, g, None, None);
                    self.mbase = saved;
                    self.mstart = saved_s;
                    let r = r?;
                    if r.1 == Ty::Never {
                        diverged = true;
                    }
                    if last && !*semi {
                        result = self.detach_tail(r, t0, None);
                        if narrow_tail {
                            self.drop_tail_temps(t0, result);
                        } else {
                            tail_t0 = Some(t0);
                        }
                    } else {
                        // (the value of a `vec![..];` / `format!(..);` / `dbg!(..);` is the statement's temporary, dropped at its end)
                        if let (Some(v), t @ Ty::Struct(_)) = r {
                            if matches!(p.segs.last().map(|s| s.name.as_str()), Some("vec" | "format" | "dbg")) {
                                self.own_temp(v, t);
                            }
                        }
                        self.drop_temps(t0);
                    }
                }
                Stmt::Expr(e, semi) => {
                    let exp = if last && !*semi { expected } else { None };
                    // (a path that writes lifetimes, after a borrow in the same statement: from its start)
                    if !self.rg.on && self.rg.eligible && self.prog.path_lts && self.inline_depth == 0 && crate::regions::writes_path_lts(e) {
                        self.rg_late_on();
                    }
                    // (the value of the function body: what it borrows must outlive the function)
                    let tail = last && !*semi && self.bk.tail == e as *const Expr as usize && self.bk_on();
                    if tail {
                        self.bk_frame();
                    }
                    self.bk.move_mut_next = last && !*semi;
                    // (a statement's value has no expected type: `Box::new(v);` moves a `&mut` place in)
                    self.bk.hint_next = exp.is_none();
                    if *semi {
                        self.bk.semi_assign = strip_paren(e) as *const Expr as usize;
                    }
                    self.bk.hint_ann_next = None;
                    // (the tail of a block that is an unannotated `let`'s initializer: Bk::block_hint. Not a labeled
                    // block's after a `break 'a w` that gave the type the values are coerced to (Bk::block_hint_lbl):
                    // the tail is checked against that type, so `Some(v)` and a bare `v` reborrow, as a later `break`'s)
                    if last && !*semi {
                        if hint_lbl.is_some_and(|x| !self.loop_hints.iter().any(|(b, _)| *b == x)) {
                            hint = None;
                        }
                        self.bk_give_hint(&hint);
                    }
                    // (a statement's temporaries borrowed by its outermost call, or by an assignment (`x = &f();`: no
                    // `let` extends them): they go away at its end)
                    let ext0 = self.bk.direct.len();
                    // (edition 2024: a block's tail is a statement of its own for its temporaries, which go away at
                    // the end of the block (`{ String::new().as_str() }.len()` is E0716). Not the function's body)
                    if !*semi && last && (narrow_tail || lint_tail) && self.bk_on() && self.bk.tail != e as *const Expr as usize {
                        if let e @ (Expr::Call(..) | Expr::MethodCall(..) | Expr::Tuple(..) | Expr::Array(..) | Expr::Struct(..)) = strip_paren(e) {
                            borrowck::direct_temps(self.prog, e, &mut self.bk.direct);
                        }
                    }
                    if *semi && self.bk_on() {
                        match strip_paren(e) {
                            Expr::Assign(_, v, _) => borrowck::direct_ref(self.prog, v, &mut self.bk.direct),
                            // (a method of a local that may hold references: `v.push(&f());`)
                            e @ Expr::MethodCall(r, ..) => {
                                borrowck::direct_temps(self.prog, e, &mut self.bk.direct);
                                let holds = || matches!(strip_paren(r), Expr::Path(None, p) if p.segs.len() == 1 && self.lookup(&p.segs[0].name).is_some_and(|(_, t)| borrowck::has_refs(self.prog, t, 0)));
                                if self.bk.direct.len() > ext0 && !holds() {
                                    self.bk.direct.truncate(ext0);
                                }
                            }
                            _ => {}
                        }
                    }
                    let watch = if last && !*semi { self.bk_watch_tail(e) } else { (vec![], self.bk.watch_at.len()) };
                    // (edition 2024: what the block's value holds, for its temporaries' end below)
                    let tail24 = !*semi && last && (narrow_tail || lint_tail) && self.bk_on() && !tail;
                    if tail24 {
                        self.bk_frame();
                    }
                    // (a block's value that a statement discards (`{ let t = D(1); d.next(&t) };`) is a temporary of
                    // the statement: made at the block's tail, while its locals live, and dropped at the statement's
                    // end, after them (E0597 when its `Drop` may see a borrow of one of them). In every edition: 2024
                    // changes when the tail's temporaries go, not the block's value)
                    let saved_discard = self.bk.discard;
                    let saved_stmt_block = self.bk.stmt_block;
                    // (also a loop's or a labeled block's: the values of its `break`s, bk_use_breaks)
                    // (and the tail of such a block is discarded too: `{ loop { .. break &s; } };`)
                    let discarded = *semi || (last && self.bk.stmt_block == blk as *const crate::parse::Block as usize);
                    if discarded {
                        self.bk_discard(e);
                    }
                    let mark_discard = self.bk.discard_temps.len();
                    let stmt_block = *semi && self.bk_on() && self.bk.level >= 2 && self.user_code;
                    if let (true, Expr::Block(None, _, b)) = (stmt_block, strip_paren(e)) {
                        self.bk.discard = b as *const crate::parse::Block as usize;
                    }
                    // (the tail of such a block: an inner block's value is the same value; another expression makes it)
                    let made_here = last && !*semi && self.bk.discard != 0 && self.bk.discard == blk as *const crate::parse::Block as usize;
                    if made_here {
                        match strip_paren(e) {
                            Expr::Block(None, _, b) => self.bk.discard = b as *const crate::parse::Block as usize,
                            _ => self.bk_frame(),
                        }
                    }
                    let made_value = made_here && !matches!(strip_paren(e), Expr::Block(None, ..));
                    // (a statement's value is discarded: what it holds is no part of the enclosing value
                    // (`{ *v += 1; f(&format!("{v}")); (x, y) }`), but what a `break` in it gives the loop)
                    let stmt_mark = if *semi && self.bk_on() && !breaks_value(e, 0) { self.bk.frames.last().map(|f| (self.bk.frames.len(), f.len())) } else { None };
                    // An unused repeat of a scalar literal only evaluates the
                    // operand. Its length may exceed the compiler's u32 layout.
                    let r = if *semi && let Expr::Repeat(item, length) = strip_paren(e)
                        && matches!(strip_paren(item), Expr::Lit(..))
                        && let Some(n) = self.prog.wide_array_len(length)
                    {
                        let (_, ty) = self.expr(item, None)?;
                        if n > i64::MAX as u64 / u64::from(self.prog.size_align(ty).0.max(1)) {
                            return Err(self.at(err_pos(e), "array is too big for the target architecture".into()));
                        }
                        Ok((None, Ty::Unit))
                    } else {
                        self.expr(e, exp)
                    };
                    // A closure used as a statement does not bind its
                    // parameters in the following expression. Report an
                    // unresolved name there before inferring the closure.
                    if *semi && r.as_ref().is_err_and(|m| m.contains("cannot infer the type of this closure parameter"))
                        && let Expr::Closure(_, params, ..) = strip_paren(e)
                        && let Some(Stmt::Expr(next, _)) = blk.stmts.get(i + 1)
                    {
                        for (name, at) in crate::ast_closure::used_vars_at(next) {
                            if params.iter().any(|(pat, _)| crate::ast_closure::pat_binds_name_pub(pat, &name))
                                && self.lookup(&name).is_none() && !self.prog.index.contains_key(&name)
                                && !self.prog.const_index.contains_key(&name) && !self.prog.variant_names.contains_key(&name)
                            {
                                return Err(self.at(at, format!("cannot find value `{name}` in this scope (E0425)")));
                            }
                        }
                    }
                    if self.user_code && *semi && let Expr::Index(_, _, at) = strip_paren(e)
                        && let Ok((_, ty)) = &r && ty.is_unsized()
                    {
                        return Err(self.at(at.at, format!("cannot move out of index of unsized type `{}` (E0161)", self.prog.tn(*ty))));
                    }
                    if let Some((n, k)) = stmt_mark {
                        if self.bk.frames.len() == n {
                            if let Some(f) = self.bk.frames.last_mut() {
                                f.truncate(k);
                            }
                        }
                    }
                    if tail24 {
                        tail_srcs = self.bk_frame_end();
                    }
                    if made_value {
                        let srcs = self.bk_frame_end();
                        if let Ok((_, t)) = &r {
                            if !srcs.is_empty() && self.dropck(*t, 0) {
                                self.bk_hold_value(srcs, *t);
                            }
                        }
                    }
                    if made_here || stmt_block {
                        self.bk.discard = saved_discard;
                    }
                    self.bk.stmt_block = saved_stmt_block;
                    if stmt_block && self.bk.discard_temps.len() > mark_discard {
                        let ts: Vec<u32> = self.bk.discard_temps.drain(mark_discard..).collect();
                        self.bk_drop_held(&ts, borrowck::pos(e));
                    }
                    self.bk.direct.truncate(ext0);
                    if last && !*semi && self.bk.tail == e as *const Expr as usize && r.is_ok() {
                        self.rg_ret(e);
                    }
                    // (a block's value: its tree, while the block's locals are in scope)
                    if last && !*semi && r.is_ok() {
                        self.rg_keep(e);
                        self.bk_tail_drop_temps(e);
                        if !tail {
                            if let Ok((_, t)) = &r {
                                self.bk_block_value(blk, e, *t);
                            }
                        }
                    }
                    self.bk_unwatch(&watch);
                    if tail {
                        let srcs = self.bk_frame_end();
                        if self.bk.ret_no_capture || self.bk_ty(self.ret).1 {
                            { let _ = &srcs; self.bk_ret(e); }
                        }
                    }
                    let r = r?;
                    if r.1 == Ty::Never {
                        diverged = true;
                    }
                    if last && !*semi {
                        result = self.detach_tail(r, t0, exp);
                        if lint_tail && result.1 != Ty::Never
                            && let Some(sp) = self.tail_drop_conflict(e, t0, result)
                        {
                            return Err(self.at(sp, "relative drop order changing in Rust 2024 (tail_expr_drop_order)".into()));
                        }
                        if narrow_tail {
                            self.drop_tail_temps(t0, result);
                        } else {
                            tail_t0 = Some(t0);
                        }
                    } else {
                        // (a block-like statement, `if .. {}` / `const { 2 }` without `;`, has the type `()`: rustc's
                        // E0308)
                        if !*semi && !matches!(r.1, Ty::Unit | Ty::Never) {
                            let m = format!("mismatched types: expected `()`, found `{}`", self.prog.tn(r.1).replace('#', ""));
                            // (where the statement starts, `match`, when no branch's block is to blame)
                            let at = match unit_stmt_pos(e) {
                                p if p.line != 0 => p,
                                _ if matches!(e, Expr::Match(..)) => blk.spos.get(i).unwrap_or(SP),
                                _ => SP,
                            };
                            return Err(self.at(at, m));
                        }
                        if self.prog.deny_must_use && self.user_code
                            && !self.prog.item_of[self.root as usize].is_some_and(|item| self.prog.allow_unused_must_use_items.binary_search(&item).is_ok())
                        {
                            // (`foo();` with `#[must_use] fn foo() -> T`)
                            if let Expr::Call(f, _) = strip_paren(e) {
                                if let Expr::Path(None, p) = &**f {
                                    if let Some(n) = p.segs.last().map(|s| s.name.as_str()).filter(|n| self.prog.must_use_fns.iter().any(|m| m == n)) {
                                        return Err(self.at(expr_start(e), format!("unused return value of `{n}` that must be used")));
                                    }
                                    if !ident_of(p).is_some_and(|name| self.lookup(name).is_some())
                                        && let Some(id) = self.prog.fn_by_p(&PPath::of(p), self.self_sid)
                                        && let Some(bounds) = self.prog.opaque_return_bounds.get(&id)
                                        && let Some(name) = bounds.iter().find_map(|bound| self.must_use_trait(bound))
                                    {
                                        return Err(self.at(expr_start(e), format!("unused implementer of `{name}` that must be used")));
                                    }
                                }
                            }
                            if let Some((pos, what)) = self.discarded_result(e, r.1) {
                                return Err(self.at(pos, format!("unused {what} that must be used")));
                            }
                            let operation = match strip_paren(e) {
                                Expr::Ref(..) | Expr::RawRef(..) => Some("borrow"),
                                Expr::Binary(op, ..) if op == "&&" || op == "||" => Some("logical operation"),
                                _ => None,
                            };
                            if let Some(operation) = operation {
                                let pos = blk.spos.get(i).unwrap_or_else(|| expr_start(e));
                                return Err(self.at(pos, format!("unused {operation} that must be used")));
                            }
                        }
                        if let (Some(v), t) = r {
                            if t != Ty::Never {
                                self.own_temp(v, t);
                            }
                        }
                        self.drop_temps(t0);
                    }
                }
                // (a `use` in a body, left by a macro's expansion: names are resolved by their last segment here)
                Stmt::Item(it) if matches!(it.kind, crate::parse::ItemKind::Use(_)) => continue,
                Stmt::Item(it) => {
                    let k = format!("{:?}", it.kind);
                    let k = k.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_string();
                    return err(SP, format!("nested items are not supported ({k})"));
                }
            }
        }
        // (a last statement that is no tail (`match heap.peek_mut() { .. };`, a `let`): its temporaries end with it,
        // before the block's locals, as any statement's)
        if !matches!(blk.stmts.last(), Some(Stmt::Expr(_, false))) {
            self.bk_temps_end(bk_mark);
        }
        // (edition 2024: the tail expression's temporaries go away at the end of the block, before its locals)
        if narrow_tail || lint_tail {
            // (a reference the block's value is, or holds, into one of them, is used after:
            // `{ String::new().as_str() }.len()`, `{ (String::new().as_str(),) }.0.len()` are E0716)
            let held = match (blk.stmts.last(), result.1) {
                (Some(Stmt::Expr(t, false)), ty) if self.bk_on() && self.bk.stmt_temps.len() > bk_mark && (matches!(ty, Ty::Ref(..)) || borrowck::has_refs(self.prog, ty, 0)) => {
                    let dying = self.bk.stmt_temps[bk_mark..].to_vec();
                    let mut srcs = std::mem::take(&mut tail_srcs);
                    self.bk_direct_pub(t, &mut srcs);
                    srcs.retain(|s| matches!(s, borrowck::Src::Loan(ln) if dying.contains(&self.bk.loans[*ln as usize].place.local)));
                    srcs.sort_unstable_by_key(|s| match s { borrowck::Src::Loan(l) => *l, _ => 0 });
                    srcs.dedup();
                    (!srcs.is_empty()).then(|| (srcs, expr_start(t)))
                }
                _ => None,
            };
            if lint_tail && let Some((_, sp)) = &held {
                return Err(self.at(*sp, "relative drop order changing in Rust 2024 (tail_expr_drop_order)".into()));
            }
            if narrow_tail {
                self.bk_temps_end(bk_mark);
            }
            if let Some((srcs, sp)) = held {
                self.bk_hold_after(srcs, sp);
            }
        }
        self.pop_scope();
        // A tail emitted by an older macro can borrow its temporaries through
        // the containing expression. Keep their drop flags with that statement.
        if macro_edition.is_none() && let Some(t0) = tail_t0 {
            self.drop_tail_temps(t0, result);
        }
        self.dead_stmt = dead0;
        if diverged && (propagate_divergence || result.1 == Ty::Unit) {
            result = (None, Ty::Never);
        }
        Ok(result)
    }

    /// A discarded tuple or nonempty array also discards its must-use elements.
    fn discarded_result(&self, expr: &Expr, ty: Ty) -> Option<(Sp, String)> {
        let expr = strip_paren(expr);
        let expr = match expr {
            Expr::Block(_, _, blk) | Expr::Const(blk) => match blk.stmts.last() {
                Some(Stmt::Expr(tail, false)) => strip_paren(tail),
                _ => expr,
            },
            _ => expr,
        };
        match ty {
            Ty::Struct(sid) if self.prog.is_tuple(sid) => {
                self.prog.structs[sid as usize].args.iter().enumerate().find_map(|(i, &ty)| {
                    let field = match expr {
                        Expr::Tuple(elems) => elems.get(i).unwrap_or(expr),
                        _ => expr,
                    };
                    self.discarded_result(field, ty).map(|(pos, what)| (pos, format!("{what} in tuple element {i}")))
                })
            }
            Ty::Struct(sid) => {
                let base = self.prog.base_of(sid) as usize;
                if self.prog.struct_item.get(base).is_some_and(|i| self.prog.must_use_type_items.binary_search(i).is_ok())
                    || self.std_struct_name(sid) == "Result"
                {
                    return Some((expr_start(expr), format!("`{}`", self.prog.structs[base].name)));
                }
                if self.std_struct_name(sid) == "Pin"
                    && let [pointee] = self.prog.structs[sid as usize].args.as_slice()
                {
                    return self.discarded_result(expr, *pointee).map(|(_, what)| (expr_start(expr), format!("pinned {what}")));
                }
                None
            }
            Ty::Box(inner) => self.discarded_result(expr, *inner)
                .map(|(_, what)| (expr_start(expr), format!("boxed {what}"))),
            Ty::Dyn(bounds) => self.must_use_trait(crate::types::dyn_autos(bounds).0)
                .map(|name| (expr_start(expr), format!("`{name}` trait object"))),
            Ty::Array(elem, n) if n != 0 => self.discarded_result(expr, *elem)
                .map(|(_, what)| (expr_start(expr), format!("array of {what}"))),
            _ => None,
        }
    }

    fn must_use_trait(&self, bound: &str) -> Option<&str> {
        ["Iterator", "Future"].into_iter().filter(|name| !self.prog.user_traits.contains(*name))
            .chain(self.prog.must_use_traits.iter().map(String::as_str))
            .find(|name| self.prog.bound_implies(bound, &[*name], false, 0))
    }

    /// コード生成せずに型だけ推測する (整数リテラルの型決定用)。
    pub fn peek(&self, e: &Expr) -> Option<Ty> {
        // (組み込みの AsRef: 型推論の結果より先に)
        if let Expr::MethodCall(r, m, type_args, a, span) = e {
            // A resolved local can be more precise than a method hint.
            // In particular, NonNull<[T]>::as_mut returns the full slice,
            // even when a same-named allocator method returned NonNull<T>.
            if matches!(m.as_str(), "as_mut" | "as_ref") && a.is_empty() && type_args.is_empty()
                && let Expr::Path(None, path) = strip_paren(r)
                && let Some((_, Ty::Struct(sid))) = ident_of(path).and_then(|name| self.lookup(name))
                && self.std_struct_name(sid) == "NonNull"
                && let [inner] = self.prog.structs[sid as usize].args.as_slice()
                && !self.prog.has_param(*inner)
            {
                return Some(Ty::Ref(m == "as_mut", intern(*inner)));
            }
            if m == "as_ref" && a.is_empty() {
                if let Some(t) = self.as_ref_ty(r, None) {
                    return Some(t);
                }
            }
            // (std's Borrow, by the function's bound `K: Borrow<Q>`: `&Q`)
            if m == "borrow" && a.is_empty() {
                if let Some((_, t)) = self.borrow_rewrite(r, None, false, Some(span.at)) {
                    return Some(t);
                }
            }
            if m == "borrow_mut" && a.is_empty() && type_args.is_empty()
                && let Some((_, ty)) = self.borrow_mut_rewrite(r, None, span.at)
            {
                return Some(ty);
            }
            // (a slice's, an array's or a str's `len()`: a usize, also where inference has no record of the call, a
            // `vec![0; input.len().saturating_mul(2)]`'s length read again from the macro's text (miniz_oxide))
            if m == "len" && a.is_empty() && matches!(self.peek(r).map(|t| self.strip_refs(t)), Some(Ty::Array(..) | Ty::Slice(_) | Ty::Str)) {
                return Some(Ty::Usize);
            }
            // Recover the slice method's return type before an integer hint can turn a pointer's `add` into `+`.
            if matches!(m.as_str(), "as_ptr" | "as_mut_ptr") && a.is_empty() && type_args.is_empty()
                && self.explicit_trait.is_none()
                && let Some(receiver) = self.peek(r)
                && let target @ (Ty::Array(element, _) | Ty::Slice(element)) = self.strip_refs(receiver)
                && self.prog.prim_self_method(target, m).is_none()
                && self.prog.ref_own_method(receiver, m).is_none()
            {
                return Some(Ty::Ptr(m == "as_mut_ptr", element));
            }
            if matches!(m.as_str(), "min" | "max") && a.len() == 1
                && let Some(t @ Ty::Ref(false, inner)) = self.peek(r)
                && (inner.is_int() || matches!(*inner, Ty::Bool | Ty::Char))
            {
                return Some(t);
            }
            // (and a number's methods that give its own type, `n.saturating_mul(2).min(max)`)
            if matches!(
                m.as_str(),
                "min" | "max" | "clamp" | "pow" | "abs" | "saturating_add" | "saturating_sub" | "saturating_mul" | "saturating_pow" | "wrapping_add"
                    | "wrapping_sub" | "wrapping_mul" | "wrapping_neg" | "wrapping_pow" | "rem_euclid" | "div_euclid" | "div_ceil"
                    | "next_multiple_of" | "next_power_of_two" | "rotate_left" | "rotate_right" | "swap_bytes" | "reverse_bits"
                    | "midpoint" | "saturating_div"
            ) {
                if let Some(t) = self.peek(r).map(|t| self.strip_refs(t)).filter(|t| t.is_int()) {
                    return Some(t);
                }
            }
            // (an array's or a slice's as_mut: `&mut [T]`, its one AsMut)
            if m == "as_mut" && a.is_empty() {
                if let Some(Ty::Array(el, _) | Ty::Slice(el)) = self.peek(r).map(|t| self.strip_refs(t)) {
                    return Some(Ty::Ref(true, intern(Ty::Slice(el))));
                }
                // (a Vec's, where it is its AsMut<[T]> or its AsMut<Vec<T>>)
                match self.as_mut_of_vec(r, None) {
                    Some((true, el)) => return Some(Ty::Ref(true, intern(Ty::Slice(intern(el))))),
                    Some((false, v)) => return Some(Ty::Ref(true, intern(v))),
                    None => {}
                }
            }
        }
        if let Some(&t) = self.lets.get(&(e as *const Expr as usize)) {
            // A local binding can be more precise than the generic body's inference hint.
            if let Expr::Path(None, path) = e
                && let Some((_, actual)) = ident_of(path).and_then(|name| self.lookup(name))
                && (actual.is_int() || actual.is_float() || matches!(actual, Ty::Bool | Ty::Char)
                    || self.prog.has_param(t) && !self.prog.has_param(actual))
            {
                return Some(actual);
            }
            // Resolve a field on the instantiated receiver before a symbolic hint can hide its type arguments.
            // (and a method's result: an instance's hint can keep a trait object of the generic body, tower's
            // `self.inner.get_mut()` a `&mut Box<dyn Service<T, ..>>` whose T is not the instance's)
            if matches!(e, Expr::Field(..) | Expr::MethodCall(..)) && self.prog.has_param(t) && (matches!(e, Expr::Field(..)) || !self.env.params.is_empty())
                && let Some(actual) = self.peek_syn(e)
                && !self.prog.has_param(actual)
            {
                return Some(actual);
            }
            return Some(t);
        }
        // (書き換えで複製した式は、同じ形の式の型で引く。形が同じで型の違う式があれば使わない)
        if !self.texts.types.is_empty() && !matches!(e, Expr::Path(..)) {
            if let Some(&Some(t)) = self.texts.types.get(&crate::ast_infer::expr_hash(e)) {
                return Some(t);
            }
        }
        self.peek_syn(e)
    }

    /// A callable's declared return type is more precise than an
    /// integer fallback that inference recorded for this branch.
    pub(crate) fn peek_branch_result(&self, e: &Expr) -> Option<Ty> {
        let mut tail = strip_paren(e);
        while let Expr::Block(_, _, body) = tail {
            let [.., Stmt::Expr(value, false)] = body.stmts.as_slice() else { return None };
            tail = strip_paren(value);
        }
        if crate::acg::p2_call::is_unsuffixed_int_lit(tail) {
            return None;
        }
        if matches!(tail, Expr::Call(..)) {
            return self.peek_syn(tail).or_else(|| self.peek(tail));
        }
        self.peek(tail)
    }

    /// A bare trait-associated call can still have an unresolved owner.
    fn syntactic_call_result(&self, function: &Expr, args: &[Expr], id: u32, sig: &FnSig) -> Option<Ty> {
        if !self.prog.self_ty_groups.is_empty() && !sig.has_self && sig.impl_trait.is_some()
            && let Expr::Path(None, path) = function
            && self.prog.static_trait_overloads(id, path).is_some()
        {
            return None;
        }
        // A direct call such as `ManuallyDrop::into_inner(value)` can reveal its
        // source type before the caller chooses an overload of `From`.
        if let Ty::Param(ret) = sig.ret
            && !sig.has_self && sig.trait_of.is_none() && sig.impl_trait.is_none()
            && args.len() == sig.params.len()
            && let Expr::Path(None, path) = function
            && path.segs.iter().all(|seg| seg.args.is_empty())
            && !self.prog.overloads.contains_key(crate::program::overload_key(&self.prog.names[id as usize]))
        {
            let mut types = vec![None; sig.generics.len()];
            if sig.params.iter().zip(args).all(|(&param, arg)| {
                self.peek(arg).is_some_and(|ty| !self.prog.has_param(ty) && self.prog.match_ty_exact(param, ty, &mut types))
            }) && let Some(ty) = types.get(ret as usize).copied().flatten()
            {
                return Some(ty);
            }
        }
        Some(sig.ret)
    }

    /// A call's result that names its impl's parameters, by the type its path writes before the fn: `NonZero<Uint<2>>`
    /// of `NonZero::<Uint<2>>::from(21)` or `<NonZero<Uint<2>> as From<u64>>::from(21)` of `impl<const N: usize>
    /// From<u64> for NonZero<Uint<N>>` (crypto-bigint's `NonZero::<Uint<1>>::from(*self).gcd(..).limbs[0]`, a field
    /// through the Deref of the method's result)
    fn owner_written_result(&self, f: &Expr, sig: &FnSig, ret: Ty) -> Option<Ty> {
        if !self.prog.has_param(ret) {
            return None;
        }
        let st = sig.self_ty?;
        let Expr::Path(q, p) = strip_paren(f) else { return None };
        let owner = match q {
            Some(q) => self.parse_ty(q).ok()?,
            None => {
                let [owner, _] = p.segs.as_slice() else { return None };
                if owner.args.is_empty() {
                    return None;
                }
                let path = crate::parse::Path { segs: vec![owner.clone()], ..p.clone() };
                self.parse_ty(&crate::parse::Ty::Path(None, path)).ok()?
            }
        };
        if self.prog.has_param(owner) {
            return None;
        }
        let mut sol = vec![None; sig.generics.len()];
        if !self.prog.match_ty(st, owner, &mut sol) {
            return None;
        }
        Some(self.prog.partial_subst(ret, &sol)).filter(|&t| !self.prog.has_param(t))
    }

    pub fn peek_syn(&self, e: &Expr) -> Option<Ty> {
        // The array iterator's Item can select an overload of FromIterator
        // before the trait-path call itself is lowered.
        if let Expr::Call(callee, args) = e
            && let (Expr::Path(None, path), [array]) = (strip_paren(callee), args.as_slice())
            && let [.., owner, method] = path.segs.as_slice()
            && owner.name == "IntoIterator" && owner.args.is_empty()
            && method.name == "into_iter" && method.args.is_empty()
            && ((path.segs.len() == 2 && !path.global) || self.prog.std_trait_path_skip(path).is_some())
            && !self.prog.user_traits.contains("IntoIterator")
            && !self.prog.struct_index.contains_key("IntoIterator")
            && self.prog.index.contains_key("__exr_array_into_iter")
            && self.prog.fn_by_p(&PPath::of(path), self.self_sid).is_none_or(|id| self.prog.sigs[id as usize].has_self)
            && let Some(array @ Ty::Array(..)) = self.peek(array)
        {
            return self.prog.std_into_iter_assoc(array, "IntoIter");
        }
        match e {
            // (a range written as a value, `V::from(1..=n)` / `(1..).into()`: the prelude's range of its endpoints'
            // type, unsuffixed literals a usize, as an overload's parameter is picked by it)
            Expr::Range(..) => self.own_range_index_key(e),
            Expr::MethodCall(receiver, method, generics, args, _)
                if method == "into" && generics.is_empty() && args.is_empty() =>
            {
                self.projected_into_result(receiver)
            }
            // (`(&raw mut s).drop_in_place()`: a raw pointer to what the place is)
            Expr::RawRef(m, x) => Some(Ty::Ptr(*m, intern(self.peek(x)?))),
            // (a float's const of a trait of the program's, `f64::EXP_OFFSET` (zmij's FloatTraits, an i32): as declared,
            // where std's floats have none of the name)
            Expr::Path(None, p)
                if p.segs.len() == 2
                    && matches!(p.segs[0].name.as_str(), "f32" | "f64")
                    && !matches!(
                        p.segs[1].name.as_str(),
                        "NAN" | "INFINITY" | "NEG_INFINITY" | "EPSILON" | "MIN" | "MAX" | "MIN_POSITIVE" | "RADIX" | "MANTISSA_DIGITS" | "DIGITS"
                            | "MIN_EXP" | "MAX_EXP" | "MIN_10_EXP" | "MAX_10_EXP"
                    )
                    && self.const_of(e).is_some() =>
            {
                Some(self.prog.consts[self.const_of(e)? as usize].ty)
            }
            // `f64::NAN` / `std::f64::consts::PI`
            Expr::Path(None, p)
                if p.segs.len() >= 2
                    && p.segs.iter().any(|s| s.name == "f64" || s.name == "f32")
                    && p.segs.last().is_some_and(|s| s.name.chars().all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())) =>
            {
                Some(if p.segs.iter().any(|s| s.name == "f32") { Ty::F32 } else { Ty::F64 })
            }
            // `u64::MAX` / `i128::MIN` / `u32::BITS`, also through std's root (`core::isize::MAX`)
            Expr::Path(None, p)
                if (p.segs.len() == 2 || p.segs.len() == 3 && matches!(p.segs[0].name.as_str(), "core" | "std"))
                    && matches!(p.segs[p.segs.len() - 1].name.as_str(), "MAX" | "MIN" | "BITS")
                    && Ty::from_suffix(&p.segs[p.segs.len() - 2].name).is_some() =>
            {
                let n = p.segs.len();
                if p.segs[n - 1].name == "BITS" { Some(Ty::U32) } else { Ty::from_suffix(&p.segs[n - 2].name) }
            }
            // (and a C type's, `c_int::MAX` of a `use core::ffi::c_int;`, the integer's: the receiver of
            // `i32::count_ones(c_int::MAX)`)
            Expr::Path(None, p)
                if p.segs.len() == 2 && matches!(p.segs[1].name.as_str(), "MAX" | "MIN" | "BITS") && p.segs[0].name.starts_with("c_")
                    && p.segs[0].args.is_empty() && !self.prog.struct_index.contains_key(&p.segs[0].name)
                    && !self.prog.aliases.contains_key(&p.segs[0].name)
                    && crate::ast_types::ffi_alias(&p.segs[0].name).is_some_and(|t| t.is_int()) =>
            {
                if p.segs[1].name == "BITS" { Some(Ty::U32) } else { crate::ast_types::ffi_alias(&p.segs[0].name) }
            }
            Expr::Path(None, p) if p.segs.len() == 2 && let Some(ci) = self.const_of(e) => {
                // The written owner can supply the type and const parameters of the value.
                self.generic_const_inst(e, ci, None)
                    .and_then(|(_, value_ty, _)| value_ty)
                    .or(Some(self.prog.consts[ci as usize].ty))
            }
            Expr::Path(None, _) if self.const_generic(e).is_some() => Some(self.const_generic_ty(e).unwrap_or(Ty::Usize)),
            Expr::Try(x) => {
                let Ty::Struct(sid) = self.peek(x)? else { return None };
                let sd = &self.prog.structs[sid as usize];
                sd.variants.iter().find(|v| v.name == "Some" || v.name == "Ok").and_then(|v| v.fields.first()).map(|f| f.1)
            }
            Expr::Lit(l, _) => match lit::lit(l)? {
                Lit::Int(i) if i.suffix() == "f32" => Some(Ty::F32),
                Lit::Int(i) if i.suffix() == "f64" => Some(Ty::F64),
                Lit::Float(f) => Some(if f.suffix() == "f32" { Ty::F32 } else { Ty::F64 }),
                Lit::Int(i) => Ty::from_suffix(i.suffix()),
                Lit::Bool(_) => Some(Ty::Bool),
                Lit::Byte(_) => Some(Ty::U8),
                Lit::Char(_) => Some(Ty::Char),
                Lit::Str(_) => Some(Ty::Ref(false, intern(Ty::Str))),
                Lit::ByteStr(b) => Some(Ty::Ref(false, intern(Ty::Array(intern(Ty::U8), b.len() as u32)))),
                Lit::CStr(_) => self.prog.index.get("__exr_cstr_lit").map(|&f| self.prog.sigs[f as usize].ret),
            },
            Expr::Path(None, p) if ident_of(p).is_some_and(|id| self.lookup(id).is_none() && self.prog.const_index.contains_key(id)) => {
                let ci = self.prog.const_index[ident_of(p).unwrap()];
                Some(self.prog.consts[ci as usize].ty)
            }
            // `m::S` (a static in a module): the type of `S`, as `expr` / `place` read it
            Expr::Path(None, p) if p.segs.len() >= 2 && self.static_of(e).is_some() => Some(self.prog.consts[self.static_of(e)? as usize].ty),
            // (and a module's, `io::ErrorKind::Interrupted`, which a macro's argument re-read from its text has no
            // inference record of: an overload of `io::Error::from` is picked by it)
            Expr::Path(None, p) if p.segs.len() >= 2 => {
                // A qualified constant can also pick the overload, e.g.
                // String::from(std::path::MAIN_SEPARATOR) inside a push.
                self.prog.std_const(p).map(|ci| self.prog.consts[ci as usize].ty)
                    .or_else(|| self.prog.variant_by_p(&PPath::of(p), self.self_sid).map(|v| Ty::Struct(v.0)))
            }
            // タプル構造体の構築 `V(1, 2)` (ジェネリックでないもの)
            Expr::Call(f, _)
                if matches!(&**f, Expr::Path(None, p) if p.segs.len() == 1
                    && self.lookup(&p.segs[0].name).is_none()
                    && self.prog.struct_by_p(&PPath::of(p), self.self_sid)
                        .is_some_and(|s| self.prog.structs[s as usize].generics.is_empty())) =>
            {
                let Expr::Path(None, p) = &**f else { unreachable!() };
                self.prog.struct_by_p(&PPath::of(p), self.self_sid).map(Ty::Struct)
            }
            Expr::Call(f, args) if matches!(&**f, Expr::Path(None, p) if p.segs.len() == 2) => {
                let Expr::Path(None, p) = &**f else { unreachable!() };
                match self.prog.variant_by_p(&PPath::of(p), self.self_sid) {
                    Some((sid, _)) => Some(Ty::Struct(sid)),
                    None => self.callee(f).and_then(|(id, sig)| {
                        self.syntactic_call_result(f, args, id, sig).map(|r| self.owner_written_result(f, sig, r).unwrap_or(r))
                    }),
                }
            }
            Expr::Path(None, p) => ident_of(p).and_then(|n| {
                self.lookup(n).map(|(_, t)| t).or_else(|| {
                    self.unit_struct_named(n).then(|| Ty::Struct(self.prog.struct_index[n]))
                })
            }).or_else(|| self.float_const_name(e).map(|_| Ty::F64)),
            Expr::Call(..) if self.prim_method_call(e).is_some() => self.peek(&self.prim_method_call(e)?),
            Expr::Call(f, args) => match self.callee(f) {
                Some((id, sig)) => self.syntactic_call_result(f, args, id, sig)
                    .map(|r| self.owner_written_result(f, sig, r).unwrap_or(r))
                    .filter(|&t| !self.prog.has_param(t)),
                None => {
                    let mut t = self.peek(f)?;
                    while let Ty::Ref(_, i) = t {
                        t = *i;
                    }
                    self.closure_sig(t).map(|(_, ret)| ret).or_else(|| {
                        let Ty::Struct(sid) = t else { return None };
                        let bounds = self.prog.structs[sid as usize].placeholder.as_ref()?;
                        bounds.iter().find_map(|bound| {
                            let (_, _, ret) = crate::ast_summary::parse_fn_bound(bound)?;
                            self.resolve_body_ty(&ret).ok()
                        })
                    }).filter(|&t| !self.prog.has_param(t))
                }
            },
            // (`s as *const [_]`: the slice of the source's elements, as the cast itself reads it; a `*const _`
            // keeps its hole, which the expected type may fill)
            Expr::Cast(x, ty) => match self.parse_ty(ty).ok()? {
                Ty::Ptr(m, Ty::Slice(Ty::Param(h))) if *h == crate::program::HOLE => match self.peek(x) {
                    Some(Ty::Ref(_, Ty::Slice(e) | Ty::Array(e, _)) | Ty::Ptr(_, Ty::Slice(e) | Ty::Array(e, _))) => Some(Ty::Ptr(m, intern(Ty::Slice(e)))),
                    _ => None,
                },
                t => Some(t),
            },
            // (`s[r]` / `&s[r]` with a Range value: the slice of its written range)
            Expr::Index(_, ix, _) | Expr::Ref(_, ix)
                if crate::ast_infer::RANGE_VALUES.load(std::sync::atomic::Ordering::Relaxed) && !matches!(&**ix, Expr::Range(..)) && self.range_value_index(e).is_some() =>
            {
                self.peek(&self.range_value_index(e)?)
            }
            Expr::Index(b, ix, _) if !matches!(&**ix, Expr::Range(..)) => {
                let mut t = self.peek(b)?;
                // A borrowed key can select a different Output from a positional index
                // (e.g. map[&key][field] with separate Index<usize> and Index<&Q> impls).
                if let Some(key @ (Ty::Struct(_) | Ty::Ref(..))) = self.peek(ix)
                    && let Some((_, _, out)) = self.prog.index_method(t, key, "index")
                    && !self.prog.has_param(out)
                {
                    return Some(out);
                }
                loop {
                    match t {
                        Ty::Array(e, _) => return Some(*e),
                        Ty::Ref(_, Ty::Slice(e)) => return Some(**e),
                        Ty::Ref(_, i) => t = *i,
                        Ty::Struct(sid) if self.std_struct_name(sid) == "VecDeque" => {
                            return self.prog.structs[sid as usize].args.first().copied();
                        }
                        // (a type's own `Index`: what its `index` returns a reference to, so a field read through its
                        // `Deref` is found (`v[0].f` with `Output = MyPtr<Foo>`))
                        // (of the program's own types: the prelude's (`Vec`) are read where they are lowered)
                        Ty::Struct(sid) if self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i < self.prog.prelude_from) => {
                            let id = self.prog.std_method(sid, "index")?;
                            // (not where it has several (`Index<usize>` and `Index<&str>`): which one the index takes is
                            // not known here)
                            let gname = &self.prog.names[id as usize];
                            if self.prog.overloads.get(crate::program::overload_key(gname)).is_some_and(|c| c.len() > 1) {
                                return None;
                            }
                            let sig = &self.prog.sigs[id as usize];
                            let mut sol = vec![None; sig.generics.len()];
                            if sig.trait_of.is_some() {
                                if let Some(s0) = sol.first_mut() {
                                    *s0 = Some(Ty::Struct(sid));
                                }
                            } else if let Some(st) = sig.self_ty {
                                self.prog.match_ty(st, Ty::Struct(sid), &mut sol);
                            }
                            if let (Some(&pi), Some(it)) = (sig.params.get(1), self.peek(ix)) {
                                self.prog.match_ty(pi, it, &mut sol);
                            }
                            return match self.prog.partial_subst(sig.ret, &sol) {
                                Ty::Ref(_, i) if !self.prog.has_param(*i) => Some(*i),
                                _ => None,
                            };
                        }
                        _ => return None,
                    }
                }
            }
            Expr::Array(a) => {
                let e = a.iter().find_map(|e| self.peek(e))?;
                Some(Ty::Array(intern(e), a.len() as u32))
            }
            Expr::MethodCall(recv, name, tf, args, _) => {
                let mut t = self.peek(recv)?;
                // (a raw pointer's `cast::<U>()` / `add(n)`: `x.cast::<u32>().read_unaligned()`)
                if let Ty::Ptr(m, _) = t {
                    match (name.as_str(), tf.first()) {
                        ("cast", Some(crate::parse::GArg::Ty(u))) => return self.parse_ty(u).ok().map(|u| Ty::Ptr(m, intern(u))),
                        ("add" | "sub" | "offset" | "wrapping_add" | "wrapping_sub" | "wrapping_offset", _) => return Some(t),
                        _ => {}
                    }
                }
                while let Ty::Ref(_, i) = t {
                    t = *i;
                }
                if matches!(t, Ty::Ptr(..)) && crate::ast_infer::raw_ptr_byte_offset(name).is_some() {
                    return Some(t);
                }
                if name == "to_string" && args.is_empty() {
                    if let Some(&s) = self.prog.struct_index.get("String") {
                        return Some(Ty::Struct(s));
                    }
                }
                if t == Ty::Str {
                    return match name.as_str() {
                        "trim" | "as_str" => Some(Ty::Ref(false, intern(Ty::Str))),
                        "get_unchecked" | "get_unchecked_mut" if args.len() == 1 => Some(Ty::Ref(name == "get_unchecked_mut", intern(Ty::Str))),
                        "starts_with" | "ends_with" | "contains" | "is_empty" => Some(Ty::Bool),
                        "len" => Some(Ty::Usize),
                        _ => None,
                    };
                }
                if t.is_int() || t.is_float() {
                    return match name.as_str() {
                        "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros" | "leading_ones" | "trailing_ones" => Some(Ty::U32),
                        "ilog" | "ilog2" | "ilog10" if t.is_int() => Some(Ty::U32),
                        "midpoint" | "saturating_div" if t.is_int() => Some(t),
                        "unsigned_abs" => Some(crate::ast_infer::unsigned_of(t)),
                        "is_power_of_two" | "is_positive" | "is_negative" | "is_nan" | "is_finite" | "is_infinite" | "is_sign_negative"
                        | "is_sign_positive" => Some(Ty::Bool),
                        "pow" | "wrapping_add" | "wrapping_sub" | "wrapping_mul" | "wrapping_neg" | "wrapping_abs" | "saturating_abs" | "saturating_neg" | "saturating_add" | "saturating_sub" | "abs" | "min"
                        | "max" | "rem_euclid" | "div_euclid" | "next_multiple_of" | "div_ceil" | "wrapping_add_signed" | "wrapping_add_unsigned" | "wrapping_sub_unsigned" | "next_power_of_two" | "rotate_left" | "rotate_right"
                        | "swap_bytes" | "to_be" | "to_le" | "signum" | "wrapping_pow" | "saturating_pow" | "isqrt" | "sqrt" | "floor" | "ceil" | "round" | "trunc"
                        | "powi" | "powf" | "exp" | "ln" | "sin" | "cos" | "tan" | "clamp" => Some(t),
                        // (a float's own only: an integer's is a user trait's, whose result its signature says)
                        "round_ties_even" if t.is_float() => Some(t),
                        // (an operator trait's method, the operator itself where no trait of the program gives the
                        // number that method (as the call's rewrite takes it): `h.bitxor(i).wrapping_mul(K)` (rustc-hash))
                        "add" | "sub" | "mul" | "div" | "rem" | "bitand" | "bitor" | "bitxor" | "shl" | "shr"
                            if args.len() == 1 && tf.is_empty() && self.prog.prim_self_method(t, name).is_none() => Some(t),
                        _ => None,
                    };
                }
                // (`unsafe { a.get_unchecked(i) }.wrapping_shr(..)`: the element's reference; with a range, the subslice)
                if let Ty::Array(el, _) | Ty::Slice(el) = t {
                    if name == "get_unchecked" || name == "get_unchecked_mut" {
                        let m = name.ends_with("_mut");
                        return Some(match args.first() {
                            Some(Expr::Range(..)) => Ty::Ref(m, intern(Ty::Slice(el))),
                            _ => Ty::Ref(m, el),
                        });
                    }
                }
                let Ty::Struct(sid) = t else {
                    // A reference to a slice can be an instance of a generic receiver.
                    // The method's result is still the one given by the receiver's bound.
                    if !matches!(t, Ty::Slice(_) | Ty::Array(..)) {
                        return None;
                    }
                    let Expr::Path(None, path) = strip_paren(recv) else { return None };
                    let receiver = ident_of(path)?;
                    let signature = &self.prog.sigs[self.root as usize];
                    let parameter = if receiver == "self" && signature.has_self && signature.trait_of.is_some() {
                        "Self"
                    } else {
                        let (_, parameter) = self.generic_args.iter().find(|(n, _)| n == receiver)?;
                        if self.scopes.iter().rposition(|scope| scope.iter().any(|v| v.0 == receiver)) != Some(0) {
                            return None;
                        }
                        parameter
                    };
                    let (_, bounds) = signature.generics.iter().find(|(n, _)| n == parameter)?;
                    let id = self.method_in_bounds(bounds, name)?;
                    let result = self.prog.sigs[id as usize].ret;
                    return (result.is_int()
                        || matches!(result, Ty::Ref(_, Ty::Slice(_))) && !self.prog.has_param(result))
                        .then_some(result);
                };
                let Some(id) = self.prog.self_method(sid, name).or_else(|| self.prog.self_default_method(sid, name)) else {
                    // A method on &str reached through Deref can be the
                    // receiver of another call. Keep its known result so
                    // the next probe can follow that result's own Deref.
                    let base = self.prog.base_of(sid);
                    if !self.prog.deref_to_seq.contains(&base) {
                        return None;
                    }
                    let key = format!("str::__ref_{name}");
                    let &id = self.prog.index.get(&key)?;
                    let sig = &self.prog.sigs[id as usize];
                    return (sig.has_self && sig.params.len() == args.len() + 1
                        && matches!(sig.params.first(), Some(Ty::Ref(false, Ty::Str)))
                        && !self.prog.has_param(sig.ret) && !self.prog.overloads.contains_key(&key)
                        && self.prog.prim_self_method(Ty::Str, name).is_none()
                        && self.deref_target(sid) == Some(Ty::Str))
                        .then_some(sig.ret);
                };
                let sig = &self.prog.sigs[id as usize];
                let mut sol = vec![None; sig.generics.len()];
                if sig.trait_of.is_some() {
                    if let Some(s0) = sol.first_mut() {
                        *s0 = Some(Ty::Struct(sid));
                    }
                } else if let Some(st) = sig.self_ty {
                    self.prog.match_ty(st, Ty::Struct(sid), &mut sol);
                }
                // (and the turbofish's arguments: ppmd-rust's `self.record_mut::<{ STATE_SIZE as usize }>(s)[2..]`,
                // a `&mut [u8; N]` whose N the turbofish gives)
                if !tf.is_empty() && let Ok(written) = self.turbofish_sol(sig, Some(tf)) {
                    for (slot, w) in sol.iter_mut().zip(written) {
                        if slot.is_none() {
                            *slot = w;
                        }
                    }
                }
                Some(self.prog.partial_subst(sig.ret, &sol)).filter(|&t| !self.prog.has_param(t))
            }
            Expr::Paren(p) => self.peek(p),
            Expr::Macro(p, _, _) if is_ident(p, "format") => self.prog.struct_index.get("String").map(|&s| Ty::Struct(s)),
            Expr::Unary(op, x, _) if op == "*" => match self.peek(x)? {
                Ty::Ref(_, i) => Some(*i),
                t if self.builtin_string(t) => Some(Ty::Str),
                // (a copy the lowering made of a deref of an Rc or of a type of the program's)
                Ty::Struct(sid) => self.deref_target(sid),
                _ => None,
            },
            Expr::Unary(op, x, _) if op == "await" => match self.peek(x)? {
                Ty::Struct(sid) if self.prog.is_std_ready(sid) => self.prog.structs[sid as usize].args.first().copied(),
                t => self.prog.future_output(t).or(Some(t)),
            },
            Expr::Unary(_, x, _) => match self.peek(x)? {
                Ty::Ref(_, i) if i.is_int() || i.is_float() || *i == Ty::Bool => Some(*i),
                t => Some(t),
            },
            // `&v[a..b]`: スライス (文字列なら &str)
            Expr::Ref(m, x) if matches!(strip_paren(x), Expr::Index(b, ix, _)
                if matches!(&**ix, Expr::Range(..)) || self.builtin_bound_pair_index(b, ix)) => {
                let Expr::Index(b, ix, _) = strip_paren(x) else { unreachable!() };
                let mut t = self.peek(b)?;
                loop {
                    t = match t {
                        Ty::Ref(_, i) if !t.is_fat() => *i,
                        // (and through a Box of a sized value or an Rc's / Arc's Deref: `b[1..].first()` of a
                        // `Box<Vec<u8>>`, `t[1..].len()` of an `Arc<Vec<u8>>` or an `Rc<[u8]>`, the range of what it
                        // points to)
                        Ty::Box(i) if !i.is_unsized() => *i,
                        t => match self.prog.rc_receiver(t) {
                            Some((_, inner)) => inner,
                            None => break,
                        },
                    };
                }
                let m = *m;
                // (a struct's own `Index` for the range: what its `index` gives)
                if let Ty::Struct(sid) = t
                    && self.vec_fields(sid).is_none()
                    && let Some(out) = self.own_range_index(b, ix)
                {
                    return Some(Ty::Ref(m, intern(out)));
                }
                match t {
                    // (through a Box, `b.dict[a..b]` with `dict: Box<[u8; N]>` (miniz_oxide))
                    Ty::Box(Ty::Array(e, _) | Ty::Slice(e)) => Some(Ty::Ref(m, intern(Ty::Slice(*e)))),
                    Ty::Array(e, _) => Some(Ty::Ref(m, intern(Ty::Slice(e)))),
                    Ty::Ref(_, Ty::Slice(e)) => Some(Ty::Ref(m, intern(Ty::Slice(e)))),
                    Ty::Ref(_, Ty::Str) => Some(Ty::Ref(m, intern(Ty::Str))),
                    // (a range of a range, `v[a..][..n]`: the inner one is the slice)
                    Ty::Slice(e) => Some(Ty::Ref(m, intern(Ty::Slice(e)))),
                    Ty::Str | Ty::Box(Ty::Str) => Some(Ty::Ref(m, intern(Ty::Str))),
                    Ty::Struct(sid) => match self.vec_fields(sid) {
                        Some((_, _, e)) => Some(Ty::Ref(m, intern(Ty::Slice(intern(e))))),
                        None if self.prog.structs[sid as usize].name == "String" => Some(Ty::Ref(m, intern(Ty::Str))),
                        // (a type that derefs to a slice or a str, `&c[a..b]` of a `Cow<[u8]>` (data-encoding's
                        // `self.0[0 .. 256].try_into()`): the range of what it points to. Behind a reference too,
                        // `&self[..]` in a method of bytes' BytesMut)
                        None => self.unsized_deref_of(t, m).and_then(|(_, _, ret)| match ret {
                            Ty::Ref(_, inner @ (Ty::Str | Ty::Slice(_))) if !self.prog.has_param(*inner) => Some(Ty::Ref(m, inner)),
                            _ => None,
                        })
                        // (or to an array or a std Vec, the range of its element: `&self.buf[a..]` of blake3's
                        // `Aligned64: Deref<Target = [u8; 64]>`, `self.tokens[start..].is_empty()` of globset's
                        // `Tokens: Deref<Target = Vec<Token>>`; or to a String, the str's)
                        .or_else(|| self.sized_seq_deref_of(sid).map(|slice| Ty::Ref(m, intern(slice))))
                        .or_else(|| match self.deref_target(sid)? {
                            target @ Ty::Struct(_) if self.builtin_string(target) => Some(Ty::Ref(m, intern(Ty::Str))),
                            _ => None,
                        }),
                    },
                    _ => None,
                }
            }
            Expr::Ref(m, x) => Some(Ty::Ref(*m, intern(self.peek(x)?))),
            Expr::Field(b, name, span) => {
                let mut t = self.peek(b)?;
                while let Ty::Ref(_, i) = t {
                    t = *i;
                }
                let Ty::Struct(mut sid) = t else { return None };
                let field = self.prog.field(sid, name);
                if span.start == span.at || self.inaccessible_field_at(sid, name, span.at).is_none() {
                    return field.map(|(t, _)| t);
                }
                for _ in 0..128 {
                    let Ty::Struct(target) = self.strip_refs(self.deref_target(sid)?) else { return None };
                    if target == sid {
                        return None;
                    }
                    sid = target;
                    if let Some((t, _)) = self.prog.field(sid, name)
                        && self.inaccessible_field_at(sid, name, span.at).is_none()
                    {
                        return Some(t);
                    }
                }
                None
            }
            Expr::Struct(p, _, _) => {
                let pp = PPath::of(p);
                self.prog.struct_by_p(&pp, self.self_sid).or_else(|| self.prog.variant_by_p(&pp, self.self_sid).map(|v| v.0))
                    // (or the instance an alias names, `SubjectPublicKeyInfoRef { .. }.try_into()` of `type
                    // SubjectPublicKeyInfoRef<'a> = SubjectPublicKeyInfo<AnyRef<'a>, BitStringRef<'a>>` (rsa's encoding.rs):
                    // the conversion's impl is chosen by it)
                    .or_else(|| self.alias_struct_instance(p))
                    .map(Ty::Struct)
            }
            Expr::Binary(op, _, _, _) if is_cmp(op) || op == "&&" || op == "||" => Some(Ty::Bool),
            Expr::If(_, then, otherwise) => match then.stmts.last() {
                Some(Stmt::Expr(e, false)) if crate::acg::p2_call::is_unsuffixed_int_lit(e) => {
                    otherwise.as_deref().and_then(|branch| self.peek_branch_result(branch)).filter(|ty| ty.is_int()).or_else(|| self.peek(e))
                }
                Some(Stmt::Expr(e, false)) => self.peek(e),
                _ => None,
            },
            Expr::Block(_, _, b) => match b.stmts.last() {
                Some(Stmt::Expr(e, false)) => self.peek(e),
                _ => None,
            },
            Expr::Binary(op, l, _, _) if op == "<<" || op == ">>" => self.peek(l),
            Expr::Binary(_, l, r, _) => self.peek(l).or_else(|| self.peek(r)),
            _ => None,
        }
    }

    /// `f` / `S::f` / `Self::f` 形式の呼び出し先
    /// The fn m of an impl for a reference to a type parameter, `impl<T: Tr + ?Sized> Tr for &T { fn m() }` (named
    /// `T::__ref_m`), whose self type t is (`&u8`, `&&str`); of trait tr when one is named
    #[cold]
    #[inline(never)]
    pub(crate) fn ref_blanket_fn(&self, t: Ty, m: &str, tr: Option<&str>) -> Option<u32> {
        self.prog.reference_impl_fn(t, m, tr)
    }

    /// A type with a rigid parameter in it, `A<P>`, that a where clause of the fn being checked bounds by a
    /// non-parameterized trait, `A<P>: T`: the trait's own item at `<A<P> as T>::m`, not an impl's for an `A<u8>`.
    /// Not of a type with a region in it, as `Slot<'static, T>: Visit` is no bound of a `Slot<'a, T>`, and types here
    /// do not carry their regions: the impl's, as before
    #[cold]
    pub(crate) fn where_clause_holds_trait(&self, subject: Ty, trait_name: &str) -> bool {
        if !self.prog.holds_placeholder(subject, 0) || self.prog.is_placeholder_ty(subject) || !self.regionless(subject, 0) {
            return false;
        }
        let Some(predicates) = self.prog.fn_preds.get(&self.root) else { return false };
        let sig = &self.prog.sigs[self.root as usize];
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let Some(types) = names.iter().map(|name| self.env.params.iter().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<Vec<Ty>>>() else {
            return false;
        };
        predicates.iter().any(|(subject_syn, qualifier, bounds)| {
            bounds.iter().any(|bound| crate::ast_summary::bound_args(bound).is_some_and(|(name, args)| name == trait_name && args.is_empty()))
                && self.prog.pred_subject(subject_syn, qualifier, sig, &names, &types) == Some(subject)
        })
    }

    /// Whether a type has no region in it: no reference, object or fn pointer, and no struct with lifetime parameters
    /// (where_clause_holds_trait)
    fn regionless(&self, t: Ty, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        match t {
            Ty::Ref(..) | Ty::Dyn(_) | Ty::Fn(_) => false,
            Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.regionless(*i, depth + 1),
            Ty::Struct(sid) => {
                let sid = sid & !crate::types::DST_TAG;
                self.prog.adt_regions.get(&self.prog.base_of(sid)).is_none_or(|r| r.lts.is_empty())
                    && self.prog.structs[sid as usize].args.iter().all(|&a| self.regionless(a, depth + 1))
            }
            _ => true,
        }
    }

    /// A rigid parameter whose declared bounds supply a non-parameterized trait.
    pub(crate) fn placeholder_holds_trait(&self, subject: Ty, trait_name: &str) -> bool {
        let Ty::Struct(sid) = subject else { return false };
        self.prog.is_placeholder(sid)
            && self.prog.tdb.user.contains(trait_name)
            && !self.prog.tdb.lt_traits.contains(trait_name)
            && self.prog.trait_ngen.get(trait_name) == Some(&1)
            && self.prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bounds| {
                bounds.iter().any(|bound| self.prog.bound_implies(bound, &[trait_name], false, 0))
            })
    }

    /// placeholder_holds_trait for a trait with arguments or lifetimes, `T: Tr<'r, X>`, which the bound gives
    #[cold]
    fn placeholder_holds_trait_with_arguments(&self, subject: Ty, trait_name: &str) -> bool {
        let Ty::Struct(sid) = subject else { return false };
        self.prog.tdb.user.contains(trait_name)
            && self.prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bounds| {
                bounds.iter().any(|bound| !bound.starts_with('&') && self.prog.bound_implies(bound, &[trait_name], false, 0))
            })
    }

    /// The fn m of the type t: of its own impls, else the default of a trait it implements
    pub(crate) fn type_fn(&self, t: Ty, m: &str) -> Option<u32> {
        match t {
            // (a reference's: an impl for it (`impl Tr for &u8`'s `u8::__ref_m`), then one for a reference to any
            // type, `impl<T> Tr for &T`)
            Ty::Ref(..) => {
                let (mut pre, mut b) = (String::new(), t);
                while let Ty::Ref(_, i) = b {
                    pre.push_str("__ref_");
                    b = *i;
                }
                let base = match b {
                    Ty::Slice(_) => Some("__slice".to_string()),
                    Ty::Array(..) => Some("__array".to_string()),
                    Ty::Box(_) => Some("Box".to_string()),
                    Ty::Struct(sid) => Some(self.prog.structs[self.prog.base_of(sid) as usize].name.clone()),
                    b if b.is_int() || b.is_float() || matches!(b, Ty::Bool | Ty::Char | Ty::Str) => Some(self.prog.tn(b)),
                    _ => None,
                };
                base.and_then(|base| self.prog.index.get(&format!("{base}::{pre}{m}")).copied())
                    .or_else(|| self.prog.prim_method(t, m))
                    .or_else(|| self.ref_blanket_fn(t, m, None))
                    .or_else(|| self.prog.ref_impl_default(t, m))
                    .or_else(|| self.prog.ref_self_default(t, m, None, |_| true).ok().flatten())
            }
            Ty::Struct(sid) => self.prog.method(sid, m).or_else(|| self.prog.default_method(sid, m)),
            // (else a default fn of a trait t implements: a blanket `impl<T> Tr for T {}`)
            t => self.prog.prim_method(t, m).or_else(|| {
                if matches!(t, Ty::Param(_)) {
                    return None;
                }
                self.prog.traits.iter().find_map(|(tr, ids)| {
                    ids.iter().copied().find(|&d| self.prog.sigs[d as usize].has_body && self.prog.names[d as usize].rsplit("::").next() == Some(m)).filter(|_| self.prog.implements(t, tr))
                })
            }),
        }
    }

    pub fn callee(&self, f: &Expr) -> Option<(u32, &FnSig)> {
        let Expr::Path(q, p) = f else { return None };
        let by_ty = |t: Ty, m: &str| self.type_fn(t, m);
        // `<T as Trait>::m` / `<T>::m`
        if let Some(q) = q {
            let t = self.parse_ty(q).ok()?;
            let m = p.segs.last()?.name.clone();
            // (`<S as Tr>::m`: Tr's impl, also beside an inherent `S::m` of the same name; or Tr's default, not another
            // trait's of the same name)
            if p.segs.len() >= 2 {
                let tr = &p.segs[p.segs.len() - 2].name;
                if p.segs.len() == 2 && p.segs[0].args.is_empty()
                    && (self.placeholder_holds_trait(t, tr) || self.prog.any_placeholder() && self.where_clause_holds_trait(t, tr))
                    && let Some(id) = self.prog.traits.get(tr).and_then(|items| items.iter().copied().find(|&id| {
                        self.prog.names[id as usize].rsplit("::").next() == Some(m.as_str())
                    }))
                {
                    return Some((id, &self.prog.sigs[id as usize]));
                }
                if p.segs.len() == 2 && self.prog.is_placeholder_ty(t) && self.placeholder_holds_trait_with_arguments(t, tr)
                    && let Some(id) = self.prog.trait_declaration(tr, &m)
                {
                    return Some((id, &self.prog.sigs[id as usize]));
                }
                if tr == "Sub" && m == "sub"
                    && let [crate::parse::GArg::Ty(rhs)] = p.segs[p.segs.len() - 2].args.as_slice()
                    && self.parse_ty(rhs).ok().is_some_and(|rhs| self.has_structured_sub_bound(t, rhs))
                    && let Some(id) = self.prog.traits.get(tr).and_then(|decls| decls.iter().copied().find(|&id| self.is_prelude_sub_declaration(id)))
                {
                    return Some((id, &self.prog.sigs[id as usize]));
                }
                if m == "fmt" && matches!(tr.as_str(), "Display" | "Debug") && matches!(t, Ty::Struct(_)) {
                    let name = format!("{}::<{tr}>::fmt", self.ty_key(t));
                    if let Some(id) = self.trait_candidate_where(&name, tr, |id| self.self_fits(id, t)) {
                        return Some((id, &self.prog.sigs[id as usize]));
                    }
                }
                // Box impls share the `Box::m` index. Retain the full Box type when matching the impl below.
                let boxed = matches!(t, Ty::Box(_));
                let key = match t {
                    Ty::Box(_) => format!("Box::{m}"),
                    Ty::Dyn(bound) => {
                        // The impl is indexed by the principal rather than the object's full signature.
                        let principal = bound.split(['(', '<', '+']).next()?.trim().rsplit("::").next()?;
                        format!("__dyn_{principal}::{m}")
                    }
                    // (an impl's for a slice, an array, a fn pointer or a raw pointer: under one name for all of them)
                    Ty::Slice(_) => format!("__slice::{m}"),
                    Ty::Array(..) => format!("__array::{m}"),
                    Ty::Fn(_) => format!("__fnptr::{m}"),
                    Ty::Ptr(..) => format!("__ptr::{m}"),
                    _ => format!("{}::{m}", self.ty_key(t)),
                };
                let multi = self.prog.overloads.contains_key(&key);
                // (and among impls of the trait with other arguments, `<Z0 as ToInt<i16>>::to_int` beside `ToInt<i8>`'s:
                // the one whose trait arguments the path writes)
                let blanket = self.prog.blanket_traits.contains(tr.as_str());
                let targs: Option<Vec<Ty>> = ((blanket || multi && !self.prog.fn_targs.is_empty()) && !p.segs[p.segs.len() - 2].args.is_empty())
                    .then(|| p.segs[p.segs.len() - 2].args.iter().map(|a| match a {
                        crate::parse::GArg::Ty(x) => self.parse_ty(x).ok(),
                        _ => None,
                    }).collect())
                    .flatten();
                let own = |c: u32| {
                    let sig = &self.prog.sigs[c as usize];
                    let mut sol = vec![None; sig.generics.len()];
                    sig.self_ty.is_some_and(|st| self.prog.match_ty_exact(st, t, &mut sol))
                        && match (&targs, self.prog.fn_targs.get(&c)) {
                            (Some(a), Some(ta)) => a.len() == ta.len() && ta.iter().zip(a).all(|(&x, &y)| self.prog.match_ty_exact(x, y, &mut sol)),
                            _ => true,
                        }
                        && self.prog.impl_sized_args_fit(c, &sol)
                };
                // (an array's of the impl for its length: `<[(); 0] as Foo>::foo` is not `impl Foo for [(); 1]`'s)
                let candidate = if boxed || matches!(t, Ty::Dyn(_)) {
                    self.trait_candidate_where(&key, tr, own)
                } else {
                    multi.then(|| self.trait_candidate_where(&key, tr, own)).flatten()
                        .or_else(|| if matches!(t, Ty::Array(..) | Ty::Slice(_) | Ty::Fn(_) | Ty::Ptr(..)) { self.trait_candidate_where(&key, tr, |c| self.self_fits(c, t)) } else { self.trait_candidate(&key, tr) })
                };
                // A blanket impl lives under another key. Even the only entry
                // for `Result::m` can be for different Self or trait arguments.
                if let Some(i) = candidate
                    && (!blanket || self.self_fits(i, t) && targs.as_ref().is_none_or(|a| {
                        let args: Vec<_> = std::iter::once(t).chain(a.iter().copied()).collect();
                        !self.impl_targs_differ(i, &args)
                    }))
                {
                    return Some((i, &self.prog.sigs[i as usize]));
                }
                // (the trait's default, where no impl's fn is found below: not before the fns of an impl for the
                // reference, `<&dyn Tr as Tr>::f` of `impl Tr for &dyn Tr { fn f(&self) }`)
                let default = || self.trait_default(tr, &m, t);
                if !matches!(t, Ty::Ref(..)) && let Some(i) = default() {
                    return Some((i, &self.prog.sigs[i as usize]));
                }
                // (`<&J as Tr>::m`: the impl for the reference, whose functions are `J::__ref_m`)
                if let Ty::Ref(..) = t {
                    let (mut pre, mut b) = (String::new(), t);
                    while let Ty::Ref(_, i) = b {
                        pre.push_str("__ref_");
                        b = *i;
                    }
                    // (an impl for `&[T]` / `&[T; N]` has its functions under `__slice` / `__array`)
                    let base = match b {
                        Ty::Slice(_) => "__slice".to_string(),
                        Ty::Array(..) => "__array".to_string(),
                        Ty::Box(_) => "Box".to_string(),
                        b => self.ty_key(b),
                    };
                    let key = format!("{base}::{pre}{m}");
                    // (not the impl's for the other reference, `<&S as Foo>::name` beside `impl Foo for &mut S`'s `name`
                    // where `impl Foo for &S` leaves it out: the trait's default)
                    let other_ref = |c: u32| self.prog.sigs[c as usize].self_ty.is_some_and(|st| {
                        matches!((st, t), (Ty::Ref(a, _), Ty::Ref(b, _)) if a != b) && !self.prog.has_param(st)
                    });
                    if let Some(i) = self.trait_candidate_where(&key, tr, own).or_else(|| self.trait_candidate(&key, tr).filter(|&c| !other_ref(c))).or_else(|| self.ref_blanket_fn(t, &m, Some(tr))).or_else(default)
                        .or_else(|| (!self.prog.has_param(t) && self.prog.user_traits.contains(tr)).then(|| self.prog.trait_fn_for(tr, &m, t)).flatten())
                    {
                        return Some((i, &self.prog.sigs[i as usize]));
                    }
                }
            }
            // (`<&Box<str> as MaybeIntoWasmAbi>::none()`: the trait's blanket impl, `impl<T: OptionIntoWasmAbi>
            // MaybeIntoWasmAbi for T`, when its bounds hold of the type)
            if p.segs.len() >= 2 {
                let tr = &p.segs[p.segs.len() - 2].name;
                // (the blanket impl's fn of that trait: Program::blanket keeps one of each name, of whichever trait
                // came first)
                let suffix = format!("::{m}");
                let of_tr = |i: usize| {
                    let bs = &self.prog.sigs[i];
                    matches!(bs.self_ty, Some(Ty::Param(_)))
                        && bs.impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim() == tr.as_str())
                        && self.prog.names[i].split('#').next().is_some_and(|n| n.ends_with(&suffix))
                };
                let holds = || self.prog.blanket_bounds.get(tr.as_str()).is_none_or(|b| super::acg::p2_call::blanket_impls_hold(self.prog, t, b, &mut vec![], &mut vec![]));
                if !self.prog.has_param(t) && self.prog.blanket_traits.contains(tr.as_str()) {
                    if let Some(bid) = (0..self.prog.sigs.len()).find(|&i| of_tr(i)).filter(|_| holds()) {
                        return Some((bid as u32, &self.prog.sigs[bid]));
                    }
                }
            }
            // (`<T as Tr>::A::m`: a fn of the associated type A, its instance's)
            if p.segs.len() >= 3 {
                if let Some(i) = self.assoc_ty_callee(Some(q), p, &by_ty) {
                    return Some((i, &self.prog.sigs[i as usize]));
                }
            }
            // A qualified Box function still requires the named trait when receiver lookup finds no impl.
            if let [tr, _] = p.segs.as_slice()
                && matches!(t, Ty::Box(_))
                && tr.args.is_empty()
                && self.prog.tdb.user.contains(&tr.name)
                && self.prog.tdb.holds(self.prog, t, &tr.name) == crate::traits::Ans::No
            {
                return None;
            }
            let mut i = match by_ty(t, &m) {
                Some(i) => self.overload_for_exact_self(i, t),
                // (a provided fn through a reference's path, `<&str>::mk()` of `impl Mk for &str {}`)
                None if p.segs.len() == 1 && matches!(t, Ty::Ref(..)) => self.prog.trait_provided(t, None, &m, None)?,
                None => return None,
            };
            if p.segs.len() == 1 {
                i = self.prog.scoped_type_fn(i, t);
            }
            // <T>::f has the same inherent item precedence as T::f.
            // Only <T as Trait>::f selects the trait explicitly.
            // (`<F>::neg(&self)` in p256's `impl Neg for F`, before F's own `const fn neg(&self)`: a type parameter's
            // path takes its bound's)
            let own_type = p.segs.len() == 1 && self.names_own_type(q);
            if own_type && self.prog.sigs[i as usize].impl_trait.is_some()
                && let Ok(Some(inherent)) = self.prog.alias_inherent_fn(i, t)
            {
                i = inherent;
            } else if own_type {
                i = self.inherent_for_exact_self(i, t);
            }
            // (`<W as ToString>::to_string(&w)` of a W that is ToString by its Display: no fn of W's own of the name)
            if let [.., tr, _] = p.segs.as_slice()
                && self.prog.std_path_beside_namesake(&tr.name, &m) && !self.prog.may_be_std_method(i, &m)
            {
                return None;
            }
            return Some((i, &self.prog.sigs[i as usize]));
        }
        // (`T::A::m(..)`: a fn of the associated type A of the type parameter T; or of Self's, in an impl,
        // `Self::Value::from(value)` (clap_builder's value_parser.rs))
        if p.segs.len() == 3 && (self.env.params.iter().any(|(n, _)| *n == p.segs[0].name) || p.segs[0].name == "Self" && self.env.self_ty.is_some()) {
            if let Some(i) = self.assoc_ty_callee(None, p, &by_ty) {
                return Some((i, &self.prog.sigs[i as usize]));
            }
        }
        // `T::f(..)` (T は型引数。インスタンスでは具体的な型)
        if p.segs.len() == 2 {
            let g = &p.segs[0].name;
            if self.env.params.iter().any(|(n, _)| n == g) {
                let ty = crate::parse::Ty::Path(None, path_of(g));
                if let Ok(t) = self.parse_ty(&ty) {
                    // (a fn of the name in two traits: the one of T's bounds, `T::none()` with `T: MaybeIntoWasmAbi` beside
                    // OptionIntoWasmAbi's `none`)
                    let m = &p.segs[1].name;
                    // (or beside an inherent fn of the type of the name, `T::parse(self)` with T = syn's ReturnType and its
                    // own `parse(input, allow_plus)`: T's bound's, Parse's)
                    let inherent = match t {
                        Ty::Struct(sid) => self.prog.index.get(&format!("{}::{m}", self.prog.structs[self.prog.base_of(sid) as usize].name)).is_some_and(|&i| {
                            let s = &self.prog.sigs[i as usize];
                            s.impl_trait.is_none() && s.trait_of.is_none()
                        }),
                        _ => false,
                    };
                    let on_type = by_ty(t, m);
                    // A blanket impl can provide the bound's function without
                    // recording the function on this concrete type.
                    if !self.prog.has_param(t) && (inherent || on_type.is_none() || self.prog.multi_trait_methods.contains(m.as_str())) {
                        // (the fn's own bounds: `root`, also for a body inlined into another)
                        let bounds = self.prog.sigs.get(self.root as usize).and_then(|s| s.generics.iter().find(|x| x.0 == *g)).map(|x| x.1.clone()).unwrap_or_default();
                        for b in &bounds {
                            let tr = b.split('<').next().unwrap_or(b).trim();
                            if !self.prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(m.as_str()))) {
                                continue;
                            }
                            // (the bound as written, with its trait's arguments (`T: Pick<u16>` of `impl Pick<u8> for S` and
                            // `impl Pick<u16> for S`): its impl; then by the trait's name alone, as before, where that is
                            // a trait of two traits' fn and the arguments name the fn's own parameters)
                            let full = b.trim();
                            let tries: &[&str] = if full != tr && self.prog.multi_trait_methods.contains(m.as_str()) { &[full, tr] } else { &[full] };
                            // (the type as the parameter's name, which the environment gives: a placeholder's own name,
                            // `T#`, is not one a path can write)
                            let shown = if self.prog.is_placeholder_ty(t) { g.clone() } else { self.prog.tn(t) };
                            for trp in tries {
                                if let Ok(Expr::Path(q2, p2)) = crate::parse::parse_expr(&format!("<{shown} as {trp}>::{m}")) {
                                    if let Some(r) = self.callee(&Expr::Path(q2, p2)) {
                                        return Some(r);
                                    }
                                }
                            }
                        }
                    }
                    let method = &p.segs[1].name;
                    if let Some(mut i) = on_type {
                        // A default trait body can call impls for distinct instances of the same type.
                        if g == "Self" {
                            i = self.prog.scoped_type_fn(self.prog.fn_for_self_ty(i, t), t);
                            if !self.self_fits(i, t)
                                && let Some(trait_name) = self.prog.sigs[self.root as usize].trait_of.as_deref()
                                && self.prog.trait_ngen.get(trait_name) == Some(&1)
                                && let Some(default) = self.trait_default(trait_name, method, t)
                            {
                                i = default;
                            }
                        }
                        return Some((i, &self.prog.sigs[i as usize]));
                    }
                    // (still a parameter (`T::identity(t)` in a generic body): the one trait fn of that name, as
                    // `<T as Tr>::m`)
                    if let Ty::Param(_) = t {
                        let m = &p.segs[1].name;
                        let mut found = self.prog.traits.values().flatten().filter(|&&d| self.prog.names[d as usize].rsplit("::").next() == Some(m.as_str()));
                        if let (Some(&d), None) = (found.next(), found.next()) {
                            return Some((d, &self.prog.sigs[d as usize]));
                        }
                    }
                }
            }
        }
        if let Some(id) = ident_of(p) {
            if self.lookup(id).is_some() {
                return None;
            }
        }
        let i = match self.prog.fn_by_p(&PPath::of(p), self.self_sid) {
            // (of inherent functions in impls for disjoint instances, the one of the self type the path names)
            Some(i) => self.prog.fn_of_path_self(i, p, &self.env),
            // (`S::f()` where f is a default fn of a trait S implements)
            None => {
                let i = self.path_self_ty_or_impl(p)
                    .and_then(|t| Some(self.prog.scoped_type_fn(self.overload_for_exact_self(by_ty(t, &p.segs.last()?.name)?, t), t)))
                    .or_else(|| self.prog.inferred_default_constructor(p).map(|(_, id)| id))?;
                self.prog.sigs[i as usize].trait_of.as_ref()?;
                i
            }
        };
        Some((i, &self.prog.sigs[i as usize]))
    }

    /// Select the overload for the exact type named by an associated function path.
    pub(crate) fn overload_for_exact_self(&self, id: u32, t: Ty) -> u32 {
        let Some(candidates) = self.prog.overloads.get(crate::program::overload_key(&self.prog.names[id as usize])) else { return id };
        let own = |id: u32| {
            let sig = &self.prog.sigs[id as usize];
            sig.self_ty.is_some_and(|st| self.prog.match_ty_exact(st, t, &mut vec![None; sig.generics.len()]))
        };
        if own(id) {
            return id;
        }
        candidates.iter().copied().find(|&candidate| own(candidate)).unwrap_or(id)
    }

    /// Whether the written type is one by its own name, not a type parameter, the Self of a trait's body or a projection
    fn names_own_type(&self, written: &crate::parse::Ty) -> bool {
        let crate::parse::Ty::Path(None, path) = written else { return false };
        let [.., name] = path.segs.as_slice() else { return false };
        !self.env.params.iter().any(|(parameter, _)| path.segs[0].name == *parameter)
            && (name.name != "Self" || self.prog.sigs.get(self.root as usize).is_some_and(|sig| sig.trait_of.is_none()))
    }

    /// The inherent fn beside the trait impl's fn id for the same self type t, where there is one; id otherwise
    fn inherent_for_exact_self(&self, id: u32, t: Ty) -> u32 {
        if self.prog.sigs[id as usize].impl_trait.is_none() {
            return id;
        }
        let group = self.prog.names[id as usize].split('#').next().unwrap_or("");
        let Some(candidates) = self.prog.overloads.get(group) else { return id };
        candidates.iter().copied().find(|&candidate| {
            let sig = &self.prog.sigs[candidate as usize];
            let mut args = vec![None; sig.generics.len()];
            sig.impl_trait.is_none() && sig.trait_of.is_none()
                && sig.self_ty.is_some_and(|st| self.prog.match_ty_exact(st, t, &mut args))
                && self.prog.impl_sized_args_fit(candidate, &args)
        }).unwrap_or(id)
    }

    /// The fn m of `<T as Tr>::A::m` / `T::A::m`: the path without its last segment is a type (an associated one), whose
    /// fn m it is, by by_ty
    #[cold]
    #[inline(never)]
    fn assoc_ty_callee(&self, q: Option<&Box<crate::parse::Ty>>, p: &Path, by_ty: &dyn Fn(Ty, &str) -> Option<u32>) -> Option<u32> {
        let (m, pre) = p.segs.split_last()?;
        let ty = crate::parse::Ty::Path(q.cloned(), Path { call_origin: None, global: p.global, segs: pre.to_vec(), pos: p.pos });
        let t = self.bound_projection(q.is_some(), pre)
            .or_else(|| self.parse_ty(&ty).ok().filter(|t| !matches!(t, Ty::Param(_))))?;
        Some(self.overload_for_exact_self(by_ty(t, &m.name)?, t))
    }

    /// In T::Assoc::method the type T alone need not determine Assoc.
    /// Retain the enclosing function's trait arguments, e.g. T: Trait<I>.
    fn bound_projection(&self, qualified: bool, pre: &[crate::parse::Seg]) -> Option<Ty> {
        let [owner, member] = pre else { return None };
        if qualified || !owner.args.is_empty() || !member.args.is_empty() { return None; }
        if owner.name == "Self" { return self.impl_record_projection(member); }
        let base = self.env.params.iter().find(|(name, _)| *name == owner.name)?.1;
        let sig = self.prog.sigs.get(self.root as usize)?;
        let (_, bounds) = sig.generics.iter().find(|(name, _)| *name == owner.name)?;
        let mut found = None;
        for bound in bounds {
            let Some((tr, args)) = crate::ast_summary::bound_args(bound) else { continue };
            let Some(args) = args.iter().map(|arg| self.resolve_body_ty(arg).ok()).collect::<Option<Vec<_>>>() else { continue };
            let Some(ty) = self.prog.unique_assoc_of_targs(base, &tr, &args, &member.name) else { continue };
            if found.is_some_and(|previous| previous != ty) { return None; }
            found = Some(ty);
        }
        found
    }

    /// blk's statements (index, statement), with each destructuring `let pat = S::<&'a u32> {..};` (type arguments
    /// that name lifetimes) as `let mut #slI: S<&'a u32> = S::<&'a u32> {..};` and `let pat = #slI;`
    #[cold]
    #[inline(never)]
    fn lifetime_lit_split<'b>(&self, blk: &'b crate::parse::Block) -> Vec<(usize, &'b Stmt)> {
        let mut out = Vec::with_capacity(blk.stmts.len() + 1);
        for (i, st) in blk.stmts.iter().enumerate() {
            if let Stmt::Let(pat, None, Some(init @ Expr::Struct(path, ..)), None, lp) = st {
                if !is_simple_let(pat) && path.segs.iter().any(|s| s.args.iter().any(|a| format!("{a:?}").contains('\''))) {
                    let mut bare = path.clone();
                    for s in &mut bare.segs {
                        s.args.clear();
                    }
                    if self.prog.struct_by_p(&PPath::of(&bare), self.self_sid).is_some() {
                        // (a name source cannot write, so no binding of the user's is shadowed; `mut`, as the literal it
                        // holds was a temporary that `ref mut` in the pattern may borrow)
                        let tmp = format!("#sl{i}");
                        let first: &'static Stmt = Box::leak(Box::new(Stmt::Let(Pat::Ident(false, true, tmp.clone(), None), Some(crate::parse::Ty::Path(None, path.clone())), Some(init.clone()), None, *lp)));
                        let second: &'static Stmt = Box::leak(Box::new(Stmt::Let(pat.clone(), None, Some(path_expr(&tmp)), None, *lp)));
                        out.push((i, first));
                        out.push((i, second));
                        continue;
                    }
                }
            }
            out.push((i, st));
        }
        out
    }

    /// The statement `let x = S::<&'a u32> {..};` / `S::<&'a u32> {..};` (type arguments that name lifetimes) as
    /// `let x: S<&'a u32> = S::<&'a u32> {..};` / `let _: S<&'a u32> = S::<&'a u32> {..};`; None for any other
    #[cold]
    #[inline(never)]
    fn lifetime_lit(&self, st: &Stmt) -> Option<&'static Stmt> {
        let (pat, init, lp) = match st {
            Stmt::Let(pat, None, Some(init @ Expr::Struct(..)), None, lp) if is_simple_let(pat) => (pat.clone(), init, *lp),
            Stmt::Expr(init @ Expr::Struct(..), true) => (Pat::Wild, init, Default::default()),
            _ => return None,
        };
        let Expr::Struct(path, ..) = init else { return None };
        if !path.segs.iter().any(|s| s.args.iter().any(|a| format!("{a:?}").contains('\''))) {
            return None;
        }
        let mut bare = path.clone();
        for s in &mut bare.segs {
            s.args.clear();
        }
        self.prog.struct_by_p(&PPath::of(&bare), self.self_sid)?;
        // (the literal keeps its arguments too: struct_lit_inner checks them against the fields and an update's base,
        // also when the annotation, with a `_`, gives no type)
        Some(Box::leak(Box::new(Stmt::Let(pat, Some(crate::parse::Ty::Path(None, path.clone())), Some(init.clone()), None, lp))))
    }

    /// Trait tr's default fn m (one with a body), when t implements tr
    pub fn trait_default(&self, tr: &str, m: &str, t: Ty) -> Option<u32> {
        let d = self.prog.traits.get(tr)?.iter().copied().find(|&d| self.prog.sigs[d as usize].has_body && self.prog.names[d as usize].rsplit("::").next() == Some(m))?;
        self.prog.implements(t, tr).then_some(d)
    }

    /// The name methods of t are indexed under (`S` for a struct's instances too, `u8`, `#tuple0`)
    pub fn ty_key(&self, t: Ty) -> String {
        match t {
            Ty::Struct(sid) => self.prog.structs[self.prog.base_of(sid) as usize].name.clone(),
            Ty::Unit => "#tuple0".to_string(),
            t => self.prog.tn(t),
        }
    }

    /// The method named `name` (`S::m`, among its overloads) that is an impl of trait tr
    pub fn trait_candidate(&self, name: &str, tr: &str) -> Option<u32> {
        self.trait_candidate_where(name, tr, |_| true)
    }

    /// trait_candidate among those `ok` accepts (`impl PartialEq for &TX<u8>` / `.. for &TX<u16>`: the receiver's)
    pub fn trait_candidate_where(&self, name: &str, tr: &str, ok: impl Fn(u32) -> bool) -> Option<u32> {
        let of_tr = |i: u32| self.prog.sigs[i as usize].impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == tr) && ok(i);
        let first = self.prog.index.get(name).copied();
        first.filter(|&i| of_tr(i)).or_else(|| self.prog.overloads.get(name).and_then(|cs| cs.iter().copied().find(|&c| of_tr(c))))
    }

    /// the type `S` of a path `S::f` (two segments, the first a type the program knows), or None
    pub fn path_self_ty(&self, p: &Path) -> Option<Ty> {
        if p.segs.len() != 2 {
            return None;
        }
        let seg = p.segs[0].clone();
        if self.lookup(&seg.name).is_some() {
            return None;
        }
        let ty = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() });
        self.parse_ty(&ty).ok().filter(|t| !matches!(t, Ty::Param(_)))
    }

    /// path_owner_ty, or of a generic type written without its arguments, the one instance of it that impls of the
    /// traits with a fn of the path's last name are for (Program::sole_impl_owner: bstr's `Vec::from_path_lossy(path)`)
    pub fn path_self_ty_or_impl(&self, p: &Path) -> Option<Ty> {
        self.path_owner_ty(p).or_else(|| {
            let owner = &p.segs.first()?.name;
            if self.lookup(owner).is_some() {
                return None;
            }
            self.prog.sole_impl_owner(p, &self.env)
        })
    }

    /// The type of a path's segments before its last, `m::D::<u8>` of `m::D::<u8>::pos` (path_self_ty, and a module's
    /// type too, png's `decoder::Decoder::<R>::new`), or None
    pub fn path_owner_ty(&self, p: &Path) -> Option<Ty> {
        if p.segs.len() <= 2 {
            return self.path_self_ty(p);
        }
        let segs = p.segs[..p.segs.len() - 1].to_vec();
        let ty = crate::parse::Ty::Path(None, Path { call_origin: None, global: p.global, segs, pos: Default::default() });
        self.parse_ty(&ty).ok().filter(|t| !matches!(t, Ty::Param(_)))
    }

    /// 関数 id (インスタンスも) を呼ぶための参照
    pub fn fref(&mut self, id: u32, sig: &FnSig) -> FuncRef {
        if let Some(&f) = self.frefs.get(&id) {
            return f;
        }
        let rets: Vec<Type> = abi_rets(sig, !sig.is_main && sig.ret.is_fat(), c_scalar_result(self.prog, sig)).iter().map(|p| p.value_type).collect();
        // (a variadic C fn's name marked \u{2}: the Cranelift backend calls it through a trampoline that sets al)
        let name = if sig.variadic { format!("\u{2}{}", sym_name('f', id)) } else { sym_name('f', id) };
        let f = self.b.import_function(&name, rets);
        self.frefs.insert(id, f);
        f
    }

    /// 無名データ i のアドレス
    pub fn data_sym(&mut self, i: u32) -> Value {
        self.b.m.symbol_addr(&sym_name('d', i))
    }

    /// static i のアドレス
    pub fn static_sym(&mut self, i: u32) -> Value {
        // (a static of an extern block: the linked program's symbol)
        if let Some((_, sym)) = crate::parse::extern_static(&self.prog.consts[i as usize].expr) {
            return self.b.m.symbol_addr(sym);
        }
        self.b.m.symbol_addr(&sym_name('s', i))
    }

    /// vtable i のアドレス
    pub fn vtable_sym(&mut self, i: u32) -> Value {
        self.b.m.symbol_addr(&sym_name('v', i))
    }
}

/// Trait declarations for a method provided by the receiver's declared bounds.
pub fn bound_method_candidates<'a>(
    prog: &'a Program, bounds: &'a [String], method: &str,
) -> impl Iterator<Item = (u32, &'a str)> + 'a {
    prog.fns_named(method).into_iter().flatten().filter_map(move |&id| {
        let sig = &prog.sigs[id as usize];
        let owner = sig.trait_of.as_deref().filter(|_| sig.has_self)?;
        bounds.iter().any(|bound| prog.bound_implies(bound, &[owner], false, 0)).then_some((id, owner))
    })
}

/// Parameters declared as type parameters, including argument-position `impl Trait`.
/// A closure may name its parent's type parameters, but its parameters have their own signature.
pub(crate) fn generic_args_of(prog: &Program, params: &[(crate::parse::Pat, crate::parse::Ty)], root: u32, own: bool) -> Vec<(String, String)> {
    let Some(rs) = prog.sigs.get(root as usize).filter(|rs| !rs.generics.is_empty()) else { return vec![] };
    params
        .iter()
        .enumerate()
        .filter_map(|(i, (p, t))| {
            let crate::parse::Pat::Ident(_, _, n, None) = p else { return None };
            let t = match t {
                crate::parse::Ty::Ref(_, _, i) => &**i,
                t => t,
            };
            match t {
                crate::parse::Ty::Impl(_) if own => {
                    let t = *rs.params.get(i + usize::from(rs.has_self))?;
                    let t = match t {
                        Ty::Ref(_, inner) => *inner,
                        t => t,
                    };
                    let Ty::Param(g) = t else { return None };
                    Some((n.clone(), rs.generics.get(g as usize)?.0.clone()))
                }
                crate::parse::Ty::Path(None, tp)
                    if tp.segs.len() == 1 && tp.segs[0].args.is_empty() && rs.generics.iter().any(|g| g.0 == tp.segs[0].name) =>
                {
                    Some((n.clone(), tp.segs[0].name.clone()))
                }
                _ => None,
            }
        })
        .collect()
}

/// A closure's captures that are root's parameters declared as one of its type parameters (`q: &Q` captured by `|k|
/// q.equivalent(k)`): (name, type parameter), as generic_args_of gives root's own (bound_method_call, borrow_rewrite)
pub(crate) fn capture_generic_args(prog: &Program, root: u32, body_id: u32, signature: &FnSig) -> Vec<(String, String)> {
    let Some(rs) = prog.sigs.get(root as usize).filter(|rs| !rs.generics.is_empty()) else { return vec![] };
    let Some(cd) = prog.closures.get(&body_id) else { return vec![] };
    let projected = match signature.params.first() {
        Some(Ty::Ptr(_, Ty::Struct(id))) => prog.structs[*id as usize].args.as_slice(),
        _ => &[],
    };
    cd.captures
        .iter()
        .zip(&cd.param_caps)
        .enumerate()
        .filter_map(|(index, (name, &pc))| {
            let parameter = if name == "self" && let Some(field) = cd.projected_field(projected, index) {
                prog.generic_receiver_field_param(root, field)?
            } else {
                let ty = *pc.checked_sub(1).and_then(|i| rs.params.get(i as usize))?;
                let ty = match ty {
                    Ty::Ref(_, inner) => *inner,
                    ty => ty,
                };
                let Ty::Param(parameter) = ty else { return None };
                parameter as usize
            };
            Some((name.clone(), rs.generics.get(parameter)?.0.clone()))
        })
        .collect()
}

/// Receiver identity distinguishes bounds such as `P: Static<Option<u8>>` and
/// `W: Static<Option<usize>>` when the caller supplies one concrete type for both.
fn needs_bound_receiver(prog: &Program, root: u32) -> bool {
    let Some(sig) = prog.sigs.get(root as usize).filter(|sig| sig.generics.len() > 1) else { return false };
    if sig.trait_of.as_ref().is_some_and(|tr| prog.trait_ngen.get(tr).is_some_and(|&n| n > 1)) {
        return true;
    }
    if prog.impl_targs.is_empty() {
        return false;
    }
    fn trait_name(bound: &str) -> Option<&str> {
        bound.split_once('<').map(|(name, _)| name.trim().rsplit("::").next().unwrap_or(name))
    }
    for (i, (_, bounds)) in sig.generics.iter().enumerate().skip(1) {
        for name in bounds.iter().filter_map(|bound| trait_name(bound)) {
            if prog.impl_targs.contains_key(name)
                && sig.generics[..i].iter().any(|(_, earlier)| earlier.iter().any(|bound| trait_name(bound) == Some(name)))
            {
                return true;
            }
        }
    }
    false
}

/// A parameter's type t holds trait objects and no reference, and its objects write no lifetime but 'static
/// (`Box<dyn Fn() -> u8>`, `Pin<Box<dyn Future<Output = ()>>>`): each object's is 'static by default, so its value is
/// 'static too when its signature's other regions are (an `impl Trait` that captures none may hold it, E0700)
pub(crate) fn owned_param(prog: &Program, t: Ty, depth: u32) -> bool {
    fn go(prog: &Program, t: Ty, depth: u32) -> bool {
        match t {
            Ty::Ref(..) | Ty::Param(_) | Ty::Assoc(_) => false,
            Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => go(prog, *i, depth + 1),
            Ty::Dyn(n) => n.match_indices('\'').all(|(i, _)| n[i..].starts_with("'static")),
            Ty::Struct(sid) => {
                let base = prog.base_of(sid);
                depth < 8
                    && !prog.closure_of_struct.contains_key(&base)
                    && !prog.is_async_fut(sid)
                    && crate::program::adt_region_count(prog, base) == 0
                    && prog.structs[sid as usize].args.iter().all(|&a| go(prog, a, depth + 1))
            }
            _ => true,
        }
    }
    regionck::has_dyn(prog, t, depth) && go(prog, t, depth)
}

/// The parameters of fn root's body f (`self` first) with the types root's signature gives them, type parameters as
/// Param, for the method lookup of #144 (Cx::gen_params): only when the program has such impls, and not of a closure's
/// body (own: f is root's own body), whose parameters are not root's
pub(crate) fn gen_params_of(prog: &Program, f: &ItemFn, root: u32, body_id: u32, distinguish_bound_receivers: bool) -> Vec<(String, Ty)> {
    let Some(rs) = prog.sigs.get(root as usize).filter(|rs| !rs.generics.is_empty()) else { return vec![] };
    // (or a name two of the program's traits declare, one with a blanket impl: a value of a type parameter takes its bound's)
    let bound_receiver = (!prog.bound_inherent_methods.is_empty() || !prog.multi_blanket_methods.is_empty()) && rs.generics.iter().any(|(_, bs)| bs.iter().any(|b| prog.user_traits.contains(b.split('<').next().unwrap_or(b).trim())));
    // (or a bound whose trait bounds an associated type, where a name several traits declare is called on a value of
    // it: `map.end()` of `S::SerializeMap` (assoc_bound_method_call))
    let assoc_receiver = || !prog.multi_trait_methods.is_empty() && rs.generics.iter().any(|(_, bs)| bs.iter().any(|b| prog.has_assoc_bounds(b.split('<').next().unwrap_or(b).trim())));
    let user_bound = || rs.generics.iter().any(|(_, bounds)| bounds.iter().any(|bound| {
        prog.user_traits.contains(bound.split('<').next().unwrap_or(bound).trim())
    }));
    // (or a Display or Debug bound: `self.0.fmt(f)` of a `D: Debug` field calls the bound's fmt, whatever the instance's
    // type also implements (fmt_method, #1339); or a Write bound: `write!(w, ..)` of a `w: &mut W` is the bound's
    // write_fmt, not an inherent one of the instance's type)
    let fmt_bound = || rs.generics.iter().any(|(_, bounds)| bounds.iter().any(|bound| {
        matches!(bound.split('<').next().unwrap_or(bound).trim().rsplit("::").next(), Some("Display" | "Debug" | "Write" | "__FWr"))
    }));
    // (or a Deref bound: `i.deref()` of an `i: I` is I's, though the instance's I is a reference (param_deref_target))
    let deref_bound = || rs.generics.iter().flat_map(|(_, bounds)| bounds).any(|bound| {
        matches!(bound.split('<').next().unwrap_or(bound).trim().rsplit("::").next(), Some("Deref" | "DerefMut"))
    });
    let into_bound = || rs.generics.iter().flat_map(|(_, bounds)| bounds).any(|bound| {
        bound.split_once('<').is_some_and(|(name, _)| name.trim().rsplit("::").next() == Some("Into"))
    });
    if !matches!(rs.ret, Ty::Assoc(_)) && !bound_receiver && !prog.gen_tracked() && !prog.clone_gen.contains(&root) && !rs.generics.iter().any(|(_, bs)| bs.iter().any(|b| crate::ast_summary::parse_fn_bound(b).is_some())) && !distinguish_bound_receivers && !assoc_receiver() && !user_bound() && !fmt_bound() && !deref_bound() && !into_bound() {
        return vec![];
    }
    let mut out = vec![];
    // (a closure's body: its captures that are root's parameters (ClosureDef::param_caps), and its own parameters whose
    // types the closure's signature writes with root's type parameters alone (`|x: &T|`; one inferred, `|t|`, is its own
    // `__P0`))
    if root != body_id {
        let Some(cd) = prog.closures.get(&body_id) else { return vec![] };
        for (n, &pc) in cd.captures.iter().zip(&cd.param_caps) {
            if let Some(&t) = pc.checked_sub(1).and_then(|i| rs.params.get(i as usize)) {
                out.push((n.clone(), t));
            }
        }
        let cs = &prog.sigs[body_id as usize];
        for (i, (p, _)) in f.sig.params.iter().enumerate().skip(1) {
            if let (crate::parse::Pat::Ident(_, _, n, None), Some(&t)) = (p, cs.params.get(i)) {
                if params_below(prog, t, cd.n_parent as u8, 0) {
                    out.push((n.clone(), t));
                }
            }
        }
        return out;
    }
    let skip = f.sig.recv.is_some() as usize;
    if skip == 1 {
        if let Some(&t) = rs.params.first() {
            out.push(("self".to_string(), t));
        }
    }
    for (i, (p, _)) in f.sig.params.iter().enumerate() {
        if let (crate::parse::Pat::Ident(_, _, n, None), Some(&t)) = (p, rs.params.get(i + skip)) {
            out.push((n.clone(), t));
        }
    }
    out
}

/// Give optimized and out-of-line closure bodies the callback input's original type parameter.
/// (or the parent's type parameter's Item, ITEM_OF_PARAM, or a reference to either: an `I::Item` where the input's type
/// is the instance's Item)
fn add_inferred_closure_params(
    prog: &Program, params: &mut Vec<(String, Ty)>, f: &ItemFn, sig: &FnSig, env: &TyEnv, parent_count: usize, fnptr: bool,
    bounds: &[(u8, u8)], captures: &[(String, Ty)],
) {
    for &(input, parameter) in bounds {
        let written = crate::program::closure_origin_ty((input, parameter));
        let slot = input & crate::program::CLOSURE_INPUT;
        let input = slot as usize + usize::from(!fnptr);
        let parent = parameter as usize;
        let instance = |ty: Ty| match written {
            Ty::Param(_) => env.params.get(parent).is_some_and(|bound| bound.1 == ty),
            _ => {
                let args: Vec<Ty> = env.params.iter().map(|bound| bound.1).collect();
                let item = prog.subst(written, &args);
                !prog.has_param(item) && item == ty
            }
        };
        if parent >= parent_count {
            continue;
        }
        // (a capture's, CLOSURE_CAPTURE: the environment's field of the slot)
        if slot >= crate::program::CLOSURE_CAPTURE {
            if let Some((name, ty)) = captures.get((slot - crate::program::CLOSURE_CAPTURE) as usize)
                && instance(*ty)
                && !params.iter().any(|(n, _)| n == name)
            {
                params.push((name.clone(), written));
            }
            continue;
        }
        if sig.params.get(input).is_some_and(|&ty| instance(ty))
            && let Some((Pat::Ident(false, _, name, None), _)) = f.sig.params.get(input)
        {
            params.push((name.clone(), written));
        }
    }
}

/// Whether the type parameters t names are all below n (a closure's: its parent's, which lead its own)
fn params_below(prog: &Program, t: Ty, n: u8, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Ty::Param(i) => i < n,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => params_below(prog, *i, n, depth + 1),
        Ty::Struct(sid) => prog.structs[sid as usize].args.iter().all(|&a| params_below(prog, a, n, depth + 1)),
        t => !prog.has_param(t),
    }
}

/// A pattern of bindings, `_` and tuples of them, which matches any value (no exhaustiveness check needed: a parameter
/// `(_, _, ..)` of thousands of elements). A lowercase name binds; an uppercase one may be a constant or a unit variant
pub(crate) fn plainly_irrefutable(p: &Pat) -> bool {
    match p {
        Pat::Wild | Pat::Rest => true,
        Pat::Ident(_, _, n, sub) => n.starts_with(|c: char| c.is_lowercase() || c == '_') && sub.as_deref().is_none_or(plainly_irrefutable),
        Pat::Tuple(ps) => ps.iter().all(plainly_irrefutable),
        Pat::Ref(_, i) => plainly_irrefutable(i),
        _ => false,
    }
}

/// p binds a name by `ref mut` somewhere
/// Whether a pattern binds a name (an identifier pattern anywhere in it)
pub(crate) fn pat_binds_any(p: &Pat) -> bool {
    match p {
        Pat::Ident(..) => true,
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Slice(ps) | Pat::Or(ps, _) => ps.iter().any(pat_binds_any),
        Pat::Struct(_, fs, _) => fs.iter().any(|(_, q)| pat_binds_any(q)),
        Pat::Ref(_, q) => pat_binds_any(q),
        _ => false,
    }
}

pub(crate) fn pat_binds_ref_mut(p: &Pat) -> bool {
    match p {
        Pat::Ident(r, m, _, sub) => (*r && *m) || sub.as_deref().is_some_and(pat_binds_ref_mut),
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps, _) | Pat::Slice(ps) => ps.iter().any(pat_binds_ref_mut),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| pat_binds_ref_mut(&f.1)),
        Pat::Ref(_, x) => pat_binds_ref_mut(x),
        _ => false,
    }
}

/// t coerces to the raw pointer want with no change of its value: `*mut T` to `*const T`, `&T` to `*const T`, `&mut T`
/// to either
pub(crate) fn raw_ptr_coerces(t: Ty, want: Ty) -> bool {
    match (t, want) {
        (Ty::Ptr(true, i), Ty::Ptr(false, w)) => i == w,
        (Ty::Ref(m, i), Ty::Ptr(wm, w)) => i == w && (m || !wm),
        _ => false,
    }
}

/// Fill positional inference variables in a reference to the same trait
/// object. Leave explicit arguments for the ordinary coercion check.
fn fill_object_arguments(target: Ty, source: Ty) -> Ty {
    let (Ty::Ref(m, Ty::Dyn(a)), Ty::Ref(_, Ty::Dyn(b))) = (target, source) else { return target };
    let (Some((left, mut args)), Some((right, values))) = (dyn_type_arguments(a), dyn_type_arguments(b)) else { return target };
    if left != right || args.len() != values.len() { return target; }
    for (arg, val) in args.iter_mut().zip(values) {
        if val.contains('=') || val.starts_with('\'') { return target; }
        if *arg == "_" { *arg = val; }
        else if val != "_" && *arg != val { return target; }
    }
    if args.is_empty() { return target; }
    let Some(text) = crate::parse::norm_tokens(&format!("{left}<{}>", args.join(", "))) else { return target };
    Ty::Ref(m, intern(Ty::Dyn(crate::types::intern_str(&text))))
}

/// Fill each written underscore from the corresponding part of the initializer, preserving
/// concrete types and mutability even when the initializer disagrees with them.
fn fill_let_holes(prog: &Program, written: Ty, inferred: Ty) -> Ty {
    if let (Ty::Ref(m, w), Ty::Ref(_, i)) = (written, inferred)
        && matches!(w, Ty::Ref(..))
    {
        return Ty::Ref(m, intern(fill_let_holes(prog, *w, *i)));
    }
    if let (Ty::Ref(m, Ty::Dyn(w)), Ty::Ref(_, Ty::Dyn(i))) = (written, inferred)
        && let (Some((lhs, result)), Some((rhs, _))) = (w.split_once("->"), i.split_once("->"))
        && lhs == rhs && result.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == "_")
    {
        return Ty::Ref(m, intern(Ty::Dyn(i)));
    }
    if !has_hole(prog, written) || prog.has_param(inferred) { return written; }
    let inner = |w: &Ty, i: &Ty| intern(fill_let_holes(prog, *w, *i));
    match (written, inferred) {
        (Ty::Param(crate::program::HOLE), t) => t,
        (Ty::Ref(m, w), Ty::Ref(_, i)) => Ty::Ref(m, inner(w, i)),
        (Ty::Ptr(m, w), Ty::Ptr(_, i)) => Ty::Ptr(m, inner(w, i)),
        // A raw pointer annotation requests a coercion of the reference
        // initializer even when its pointee type was left for inference.
        (Ty::Ptr(m, w), Ty::Ref(r, i)) if !m || r => Ty::Ptr(m, inner(w, i)),
        (Ty::Box(w), Ty::Box(i)) => Ty::Box(inner(w, i)),
        (Ty::Array(w, n), Ty::Array(i, _)) => Ty::Array(inner(w, i), n),
        (Ty::Slice(w), Ty::Slice(i) | Ty::Array(i, _)) => Ty::Slice(inner(w, i)),
        (Ty::Struct(w), Ty::Struct(i)) if prog.base_of(w) == prog.base_of(i) => {
            let (wargs, iargs) = (&prog.structs[w as usize].args, &prog.structs[i as usize].args);
            let base = prog.base_of(w);
            // A slice coercion in a later use cannot make a Vec's element unsized.
            if prog.is_prelude_ty(Ty::Struct(base))
                && crate::prelude::unrenamed(&prog.structs[base as usize].name) == "Vec"
                && iargs.first().is_some_and(|ty| ty.is_unsized())
            {
                return written;
            }
            let args = wargs.iter().zip(iargs).map(|(&w, &i)| fill_let_holes(prog, w, i)).collect();
            prog.instantiate(base, args).map(Ty::Struct).unwrap_or(written)
        }
        (Ty::Fn(w), Ty::Fn(i)) if w.qualifiers() == i.qualifiers() && w.params.len() == i.params.len() => {
            let params = w.params.iter().zip(&i.params).map(|(&w, &i)| fill_let_holes(prog, w, i)).collect();
            Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: w.variadic, static_adt_output: w.static_adt_output, foreign_abi: w.foreign_abi, is_unsafe: w.is_unsafe, params, ret: fill_let_holes(prog, w.ret, i.ret) }))
        }
        _ => written,
    }
}

/// A mutable binding has a single coercion site when no subsequent expression can change
/// its value. Treat a possible mutable borrow like a write because it can replace the object.
fn dyn_local_may_change(statements: &[Stmt], name: &str) -> bool {
    fn named(e: &Expr, name: &str) -> bool {
        matches!(strip_paren(e), Expr::Path(None, p) if ident_of(p) == Some(name))
    }
    fn ref_mut_binding(p: &Pat, e: &Expr, name: &str) -> bool {
        crate::ast_closure::binds_ref_mut(p) && named(e, name)
    }
    fn writes(e: &Expr, name: &str) -> bool {
        match e {
            Expr::Assign(place, _, _) | Expr::AssignOp(_, place, _, _)
            | Expr::Ref(true, place) | Expr::RawRef(_, place)
            | Expr::MethodCall(place, ..) if named(place, name) => return true,
            Expr::Let(pat, val) if ref_mut_binding(pat, val, name) => return true,
            Expr::Match(val, arms) if arms.iter().any(|arm| ref_mut_binding(&arm.pat, val, name)) => return true,
            Expr::Macro(_, tokens, _) => return tokens.split(|c: char| !c.is_alphanumeric() && c != '_').any(|id| id == name),
            Expr::Block(_, _, block) | Expr::Const(block) | Expr::Loop(_, block) => {
                return dyn_local_may_change(&block.stmts, name);
            }
            Expr::If(_, block, _) | Expr::While(_, _, block) | Expr::For(_, _, _, block)
                if dyn_local_may_change(&block.stmts, name) => return true,
            _ => {}
        }
        let mut found = false;
        crate::ast_closure::each_child_pub(e, &mut |child| found = found || writes(child, name));
        found
    }
    statements.iter().any(|stmt| match stmt {
        Stmt::Let(pat, _, val, otherwise, ..) => {
            val.as_ref().is_some_and(|e| ref_mut_binding(pat, e, name) || writes(e, name))
                || otherwise.as_ref().is_some_and(|b| dyn_local_may_change(&b.stmts, name))
        }
        Stmt::Expr(e, _) => writes(e, name),
        Stmt::Item(_) => false,
    })
}

#[derive(Clone)]
enum DynTupleField {
    Object(Loc, Ty),
    Tuple(Vec<Option<DynTupleField>>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DynBoundRegion {
    Known(u32),
    Slot(usize),
    Hidden(u8),
}

struct DynCoercion {
    ty: Ty,
    groups: Option<Vec<Option<usize>>>,
    bounds: Vec<(DynBoundRegion, DynBoundRegion)>,
}

fn dyn_owner_inner(prog: &crate::program::Program, ty: Ty) -> Option<Ty> {
    match ty {
        Ty::Ref(_, inner) | Ty::Ptr(_, inner) | Ty::Box(inner) => Some(*inner),
        Ty::Struct(s) if prog.is_prelude_rc(prog.base_of(s)) => prog.structs[s as usize].args.first().copied(),
        _ => None,
    }
}

#[inline]
fn dyn_owner_object(prog: &crate::program::Program, ty: Ty) -> Option<Ty> {
    match ty {
        Ty::Ref(_, inner @ Ty::Dyn(_)) | Ty::Ptr(_, inner @ Ty::Dyn(_)) | Ty::Box(inner @ Ty::Dyn(_)) => Some(*inner),
        Ty::Struct(s) => {
            let def = &prog.structs[s as usize];
            let &inner @ Ty::Dyn(_) = def.args.first()? else { return None; };
            prog.is_prelude_rc(def.base.unwrap_or(s)).then_some(inner)
        }
        _ => None,
    }
}

/// Whether repeated owned boxes lead to a trait object.
fn boxes_to_dyn(mut ty: Ty) -> bool {
    while let Ty::Box(inner) = ty {
        ty = *inner;
    }
    matches!(ty, Ty::Dyn(_))
}

fn same_dyn_owner(prog: &crate::program::Program, a: Ty, b: Ty) -> bool {
    match (a, b) {
        (Ty::Ref(m, _), Ty::Ref(n, _)) | (Ty::Ptr(m, _), Ty::Ptr(n, _)) => m == n,
        (Ty::Box(_), Ty::Box(_)) => true,
        (Ty::Struct(a), Ty::Struct(b)) => {
            let base = prog.base_of(a);
            base == prog.base_of(b) && prog.is_prelude_rc(base)
        }
        _ => false,
    }
}

fn replace_dyn_owner_inner(prog: &crate::program::Program, owner: Ty, inner: Ty) -> Option<Ty> {
    match owner {
        Ty::Ref(m, _) => Some(Ty::Ref(m, intern(inner))),
        Ty::Ptr(m, _) => Some(Ty::Ptr(m, intern(inner))),
        Ty::Box(_) => Some(Ty::Box(intern(inner))),
        Ty::Struct(s) if prog.is_prelude_rc(prog.base_of(s)) => {
            let mut args = prog.structs[s as usize].args.clone();
            *args.first_mut()? = inner;
            prog.instantiate(prog.base_of(s), args).ok().map(Ty::Struct)
        }
        _ => None,
    }
}

/// Pair the represented trait-object types without allocating formatted names for ordinary calls.
fn dyn_lifetime_texts(prog: &crate::program::Program, mut pat: Ty, mut value: Ty) -> Option<(&'static str, &'static str)> {
    let mut owners = 0;
    if let (Ty::Ptr(false, p), Ty::Ptr(true, v)) = (pat, value) {
        pat = *p;
        value = *v;
        owners = 1;
    }
    loop {
        match (pat, value) {
            (Ty::Dyn(p), Ty::Dyn(v)) if p.contains('\'') => {
                let (pattern, send, sync) = crate::types::dyn_autos(p);
                let (value, actual_send, actual_sync) = crate::types::dyn_autos(v);
                // Unsizing can remove auto traits through one owner. An already
                // sized owner behind another pointer cannot be unsized this way.
                let compatible = if owners <= 1 {
                    (!send || actual_send) && (!sync || actual_sync)
                } else {
                    send == actual_send && sync == actual_sync
                };
                return compatible.then_some((pattern, value));
            }
            (a, b) if same_dyn_owner(prog, a, b) => {
                owners += 1;
                pat = dyn_owner_inner(prog, a)?;
                value = dyn_owner_inner(prog, b)?;
            }
            _ => return None,
        }
    }
}

fn without_lifetimes(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\'' {
            while it.peek().is_some_and(|d| d.is_alphanumeric() || *d == '_') {
                it.next();
            }
        } else if !c.is_whitespace() {
            out.push(c);
        }
    }
    out
}

fn named_lifetimes(x: &str) -> impl Iterator<Item = (usize, &str)> {
    lifetime_positions(x, false)
}

/// A lifetime's position in the type with whitespace and lifetimes removed distinguishes
/// a written lifetime at one reference from an elided lifetime at another.
fn lifetime_positions(x: &str, elide_references: bool) -> impl Iterator<Item = (usize, &str)> {
    type_lifetime_spans(x, elide_references).map(|(position, _, name)| (position, name))
}

fn type_lifetime_spans(x: &str, elide_references: bool) -> impl Iterator<Item = (usize, std::ops::Range<usize>, &str)> {
    let mut it = x.char_indices().peekable();
    let mut position = 0;
    std::iter::from_fn(move || {
        while let Some((i, c)) = it.next() {
            if c == '\'' {
                let mut end = i + 1;
                while let Some(&(at, d)) = it.peek() {
                    if !(d.is_alphanumeric() || d == '_') { break; }
                    it.next();
                    end = at + d.len_utf8();
                }
                return Some((position, i..end, &x[i..end]));
            }
            if !c.is_whitespace() { position += 1; }
            if elide_references && c == '&' {
                while it.peek().is_some_and(|&(_, c)| c.is_whitespace()) { it.next(); }
                if !it.peek().is_some_and(|&(_, c)| c == '\'') {
                    return Some((position, i + 1..i + 1, "'_"));
                }
            }
        }
        None
    })
}

/// Insert `'_` for named ADT lifetime parameters omitted from a trait's type argument.
fn expand_omitted_adt_lifetimes(prog: &crate::program::Program, text: &str) -> Option<String> {
    use crate::parse::TokKind;
    let tokens = crate::parse::tokenize(text).ok()?;
    if tokens.iter().any(|tok| matches!(tok.text.as_str(), "dyn" | "for" | "fn")) { return None; }
    let mut expanded = String::new();
    let mut start = 0;
    for (i, token) in tokens.iter().enumerate() {
        if token.kind != TokKind::Ident { continue; }
        let Some(regions) = prog.struct_index.get(&token.text).and_then(|base| prog.adt_regions.get(base)) else { continue };
        let count = regions.lts.len();
        if count == 0 { continue; }
        let next = tokens.get(i + 1);
        if next.is_some_and(|tok| matches!(tok.text.as_str(), ":" | "=")) { continue; }
        let holes = vec!["'_"; count].join(", ");
        if let Some(open) = next.filter(|tok| tok.text == "<") {
            let first = tokens.get(i + 2)?;
            if first.kind == TokKind::Lifetime { continue; }
            let at = open.lo as usize + 1;
            expanded.push_str(&text[start..at]);
            expanded.push_str(&holes);
            if first.text != ">" { expanded.push_str(", "); }
            start = at;
        } else {
            let lo = token.lo as usize;
            let raw_prefix = 2 * usize::from(text[lo..].starts_with("r#"));
            let at = lo + raw_prefix + token.text.len();
            expanded.push_str(&text[start..at]);
            expanded.push('<');
            expanded.push_str(&holes);
            expanded.push('>');
            start = at;
        }
    }
    if start == 0 { return None; }
    expanded.push_str(&text[start..]);
    Some(expanded)
}

/// Pair corresponding references and written lifetime arguments inside a trait's type argument.
/// Higher-ranked binders have their own lifetime variables, so leave them to the binder checks.
fn dyn_reference_lifetime_pairs<'a, 'b>(expected: &'a str, given: &'b str) -> Option<Vec<(&'a str, &'b str)>> {
    let expected_shape = without_lifetimes(expected);
    if expected_shape.contains("for<") || expected_shape.contains("fn(") || expected_shape != without_lifetimes(given) {
        return None;
    }
    let expected = lifetime_positions(expected, true).collect::<Vec<_>>();
    let given = lifetime_positions(given, true).collect::<Vec<_>>();
    if !expected.iter().map(|&(at, _)| at).eq(given.iter().map(|&(at, _)| at)) { return None; }
    Some(expected.into_iter().zip(given).map(|((_, a), (_, b))| (a, b)).collect())
}

/// All trait lifetimes are indexed by their position before substituting the callee's names.
fn dyn_argument_regions<'a, 'b>(formal: &[&'a str], actual: &[&'b str]) -> Vec<(usize, &'a str, &'b str)> {
    let formal_count = formal.iter().take_while(|p| p.starts_with('\'')).count();
    let actual_count = actual.iter().take_while(|p| p.starts_with('\'')).count();
    let mut regions: Vec<_> = formal[..formal_count].iter().enumerate().map(|(idx, &label)| {
        (idx, label, actual[..actual_count].get(idx).copied().unwrap_or("'_"))
    }).collect();
    let mut position = formal_count;
    for (&formal, &actual) in formal[formal_count..].iter().zip(&actual[actual_count..]) {
        if let Some(pairs) = dyn_reference_lifetime_pairs(formal, actual) {
            regions.extend(pairs.into_iter().enumerate().map(|(idx, (label, value))| (position + idx, label, value)));
        }
        position += lifetime_positions(formal, true).count();
    }
    regions
}

/// `want`, a parameter's trait object type whose lifetime arguments are all left out or `'_`, and `value` the same
/// trait object with lifetime arguments of its own, through the same owners (`&mut dyn P` for `&mut dyn P<'a>`)
pub(crate) fn elided_dyn_lifetimes_fit(prog: &crate::program::Program, mut want: Ty, mut value: Ty) -> bool {
    loop {
        match (want, value) {
            (Ty::Dyn(w), Ty::Dyn(v)) => {
                let (w, ws, wy) = crate::types::dyn_autos(w);
                let (v, vs, vy) = crate::types::dyn_autos(v);
                if (ws, wy) != (vs, vy) { return false; }
                let (Some((wn, wa)), Some((vn, va))) = (dyn_type_arguments(w), dyn_type_arguments(v)) else { return false };
                let is_lt = |a: &&str| a.starts_with('\'');
                let (wl, wt): (Vec<&str>, Vec<&str>) = wa.into_iter().partition(is_lt);
                let (vl, vt): (Vec<&str>, Vec<&str>) = va.into_iter().partition(is_lt);
                return wn == vn && wt == vt && !vl.is_empty() && (wl.is_empty() || wl.len() == vl.len() && wl.iter().all(|l| *l == "'_"));
            }
            (a, b) if same_dyn_owner(prog, a, b) => {
                let (Some(a), Some(b)) = (dyn_owner_inner(prog, a), dyn_owner_inner(prog, b)) else { return false };
                want = a;
                value = b;
            }
            _ => return false,
        }
    }
}

/// The outer trait arguments. Groups and nested angle brackets keep their commas.
pub fn dyn_type_arguments(text: &str) -> Option<(&str, Vec<&str>)> {
    let Some((name, rest)) = text.split_once('<') else { return Some((text.trim(), Vec::new())) };
    let inner = rest.trim().strip_suffix('>')?;
    let mut args = Vec::new();
    let (mut start, mut depth) = (0, 0usize);
    for (i, c) in inner.char_indices() {
        match c {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' if inner[..i].ends_with('-') => {}
            '>' | ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => { args.push(inner[start..i].trim()); start = i + 1; }
            _ => {}
        }
    }
    if depth != 0 { return None; }
    if !inner[start..].trim().is_empty() { args.push(inner[start..].trim()); }
    Some((name.trim(), args))
}

/// A lifetime hidden by elision at this argument may instantiate an independent
/// callee parameter. Repeated uses must refer to the same input value.
fn elided_call_lifetime(cx: &Cx<'_>, sig: &crate::program::FnSig, r: &crate::types::RSigSyn, code: u8, position: usize, args: &[&Expr], slot: usize, skip: usize) -> bool {
    if r.ty_outlives.iter().any(|(_, b)| *b == code) || r.derived.iter().any(|(_, a, b)| *a == code || *b == code)
        || r.derived_ty.iter().any(|(_, _, b)| *b == code) { return false; }
    let bounded = r.outlives.iter().any(|&(a, b)| a == code || b == code);
    if r.self_slots.contains(&code) {
        // An inherent impl on dyn Trait<'a> can instantiate 'a from the
        // receiver alone if it has no other input, output or bound to satisfy.
        return slot == 0 && skip == 1 && sig.has_self && matches!(sig.self_ty, Some(Ty::Dyn(_)))
            && !bounded && !r.slots.iter().skip(1).any(|slots| slots.contains(&code));
    }
    if bounded && !cx.rg_on() { return false; }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum FixedSlot {
        Named(&'static str),
        Unnamed(Loc, usize),
    }
    let argument = |idx: usize| args.get(idx.checked_sub(skip)?).copied();
    let local = |idx| cx.dyn_input(argument(idx)?);
    let is_fresh = |idx, pos| local(idx).and_then(|(origin, _)| cx.dyn_inference_groups(origin))
        .and_then(|groups| groups.get(pos)).copied().flatten().is_some();
    let mut fixed = local(slot).filter(|_| !is_fresh(slot, position)).map(|(origin, _)| FixedSlot::Unnamed(origin, position));
    for (idx, slots) in r.slots.iter().take(sig.params.len()).enumerate() {
        let mut i = 0;
        while i < slots.len() {
            if slots[i] == crate::types::R_DYN_ARGS {
                let Some(&n) = slots.get(i + 1) else { return false };
                let Some(ls) = slots.get(i + 2..i + 2 + n as usize) else { return false };
                // R_DYN_ARGS lists distinct named lifetimes. Only the formal type preserves
                // the position of static, inferred and repeated trait arguments.
                if ls.contains(&code) {
                    let Some(&ty) = sig.params.get(idx) else { return false };
                    let Some((pat, _)) = dyn_lifetime_texts(cx.prog, ty, ty) else { return false };
                    let name = r.lts[code as usize].as_str();
                    let Some((_, params)) = dyn_type_arguments(pat) else { return false };
                    let source = local(idx);
                    let actual = source.map(|(_, t)| t).or_else(|| cx.peek(argument(idx)?));
                    let actual = actual.map(|t| match (ty, t) {
                        (Ty::Ref(false, _), Ty::Ref(true, inner)) => Ty::Ref(false, inner),
                        _ => t,
                    });
                    let Some((_, given)) = actual.and_then(|t| dyn_lifetime_texts(cx.prog, ty, t)) else { return false };
                    let Some((_, values)) = dyn_type_arguments(given) else { return false };
                    for (p, formal, actual) in dyn_argument_regions(&params, &values) {
                        if formal != name || is_fresh(idx, p) || idx == slot && p == position { continue; }
                        let candidate = if actual == "'_" {
                            let Some((origin, _)) = source else { return false; };
                            FixedSlot::Unnamed(origin, p)
                        } else {
                            FixedSlot::Named(actual)
                        };
                        if fixed.is_some_and(|other| other != candidate) { return false; }
                        fixed = Some(candidate);
                    }
                }
                i += n as usize + 2;
            } else {
                if slots[i] == code && !cx.rg_on() { return false; }
                i += 1;
            }
        }
    }
    true
}

/// Instantiate the trait lifetimes in the call's output with the same arguments as its inputs.
fn dyn_call_result(prog: &crate::program::Program, t: Ty, bindings: &[(&str, &str)]) -> Ty {
    if bindings.is_empty() { return t; }
    match t {
        Ty::Dyn(s) => {
            // A higher-ranked function signature must keep the caller's lifetime free.
            if s.contains("for") && let Ok(tokens) = crate::parse::tokenize(s) {
                for (i, pair) in tokens.windows(2).enumerate() {
                    if pair[0].text != "for" || pair[1].text != "<" { continue; }
                    let bound = &tokens[i + 2..];
                    if bound.iter().take_while(|token| token.text != ">").any(|token| {
                        bindings.iter().any(|&(formal, actual)| formal != actual && token.text == actual)
                    }) {
                        return t;
                    }
                }
            }
            let mut text = String::new();
            let mut start = 0;
            for (_, name) in named_lifetimes(s) {
                let Some(&(_, actual)) = bindings.iter().rev().find(|&&(formal, _)| formal == name).filter(|&&(_, actual)| actual != name) else { continue };
                let at = name.as_ptr() as usize - s.as_ptr() as usize;
                text.push_str(&s[start..at]);
                text.push_str(actual);
                start = at + name.len();
            }
            if start == 0 { return t; }
            text.push_str(&s[start..]);
            Ty::Dyn(crate::types::intern_str(&text))
        }
        _ => {
            let Some(inner) = dyn_owner_inner(prog, t) else { return t };
            let replacement = dyn_call_result(prog, inner, bindings);
            if replacement == inner { return t; }
            replace_dyn_owner_inner(prog, t, replacement).unwrap_or(t)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_cleanup_checkpoint_preserves_other_calls_and_edit_sites() {
        use crate::ir::Op;
        let mut b = clif::FunctionBuilder::new(&Signature::default());
        let entry = b.create_block();
        b.switch_to_block(entry);
        let save = b.import_function("head", vec![PTR]);
        let restore = b.import_function("restore", vec![]);
        let ins = b.ins().call(save, &[]);
        let head = b.inst_results(ins)[0];
        let ins = b.ins().call(save, &[]);
        let nested = b.inst_results(ins)[0];
        b.ins().call(restore, &[nested]);
        b.ins().call(restore, &[head]);
        let site = b.m.ops.len();
        let literal = b.ins().iconst(PTR, 17);
        b.m.literals.push((site, 4, 5));
        b.m.literals.push((usize::MAX, 7, 8));
        b.remove_empty_cleanup_scope(head, Some(restore));

        assert_eq!(b.m.ops.len(), b.m.res.len());
        assert_eq!(b.m.ops.iter().filter(|op| matches!(op, Op::Call(..))).count(), 2);
        assert!(b.m.ops.iter().any(|op| matches!(op, Op::Call(_, args, _) if args.as_slice() == [nested])));
        assert_eq!(b.m.literals, [(site - 1, 4, 5), (usize::MAX, 7, 8)]);
        assert!(matches!(b.m.ops[site - 1], Op::Iconst(_, 17)));
        assert_eq!(b.m.res[site - 1], [literal.0]);
    }

    #[test]
    fn reloc_kinds_are_the_table() {
        for (blob, elf) in RELOC_KINDS {
            assert_eq!(blob_reloc_kind(elf), Some(blob));
            assert_eq!(elf_reloc_kind(blob), Some(elf));
        }
        // (AArch64's CALL26, a type no Blob keeps yet: an error, not PLT32)
        assert_eq!(blob_reloc_kind(282), None);
        assert_eq!(elf_reloc_kind(0), None);
    }

    #[test]
    fn dyn_call_result_preserves_nested_lifetime_binders() {
        let prog = crate::program::Program::build_with(&[], &mut [], false, 0).unwrap();
        let dyn_ty = |text| Ty::Dyn(crate::types::intern_str(text));
        let original = dyn_ty("Outer<'a, for<'b> fn(&'b u8, &'a u8)>");
        assert_eq!(dyn_call_result(&prog, original, &[("'a", "'b")]), original);
        let renamed = dyn_ty("Outer<'c, for<'b> fn(&'b u8, &'c u8)>");
        assert_eq!(dyn_call_result(&prog, original, &[("'a", "'c")]), renamed);
    }
}

/// A result type that holds by value no closure, trait object, `impl Trait`, `Self` or type parameter, and no reference
/// behind a reference (where `&b` of a captured `b: &str` could be): behind one reference, a type of the same kind (a
/// local closure there would be a borrow of a local of its own); a path of a type with no lifetime argument, of
/// arguments of this kind
fn ret_holds_data(t: &crate::parse::Ty, generics: &[(String, Vec<String>)], behind: bool) -> bool {
    use crate::parse::{GArg, Ty as PT};
    match t {
        PT::Ref(_, _, e) | PT::Ptr(_, e) => !behind && ret_holds_data(e, generics, true),
        PT::Fn(..) | PT::Never => true,
        PT::Slice(e) | PT::Array(e, _) => ret_holds_data(e, generics, behind),
        PT::Tuple(es) => es.iter().all(|e| ret_holds_data(e, generics, behind)),
        PT::Path(None, p) => {
            let Some(last) = p.segs.last() else { return false };
            !(p.segs.len() == 1 && (last.name == "Self" || generics.iter().any(|g| g.0 == last.name)))
                && last.fn_args.is_none()
                && p.segs.iter().all(|s| s.args.iter().all(|a| matches!(a, GArg::Ty(t) if ret_holds_data(t, generics, behind))))
        }
        _ => false,
    }
}

/// The first argument of a call or method call, by address (0 if it has none): `hint_args`'s
fn first_arg(e: &Expr) -> usize {
    match strip_paren(e) {
        Expr::Call(_, args) | Expr::MethodCall(_, _, _, args, _) => args.first().map_or(0, |a| a as *const Expr as usize),
        _ => 0,
    }
}
