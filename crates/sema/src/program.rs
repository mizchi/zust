//! Tables for the whole program (fn signatures, struct / enum definitions and layouts, trait impls and so on).
//! Built from the item summaries (`Summary`). This part does not depend on syn (zustc can compile it);
//! the lookups that walk syn's syntax trees (`fn_by_path` and so on) are in another `impl Program` in front.rs.

// (Fx hashing throughout: deterministic iteration and instruction counts, unlike the std maps' random seeds)
type HashMap<K, V> = crate::fxhash::FxMap<K, V>;
type HashSet<K> = crate::fxhash::FxSet<K>;
use std::sync::Mutex;

use crate::fxhash::{FxMap, FxSet};
use crate::lexer::{ItemKind, SrcItem};
use crate::types::*;
use crate::key::{Key, KeyHasher};
use crate::ast_summary::parse_fn_bound;

pub type R<T> = Result<T, String>;


/// `zustc --test`'s entry point (zust_syntax::test_harness): the program's `main` when it is there
pub const TEST_ENTRY: &str = "__zust_test_entry";

/// A pre-2021 bare trait path keeps its lifetime arguments in the region summary.
/// Once its name resolves to a trait, use the same type and slots as an explicit dyn object.
fn bare_sig_lifetimes(aliases: &FxMap<String, (Vec<String>, TySyn)>, syn: &TySyn, ty: &mut Ty, slots: &mut Vec<u8>, lts: &[String]) {
    let (name, inner, offset) = match (syn, *ty) {
        (TySyn::Ref(_, inner), Ty::Ref(_, Ty::Dyn(n))) => (n, inner.as_ref(), 1),
        (TySyn::Ptr(_, inner), Ty::Ptr(_, Ty::Dyn(n))) => (n, inner.as_ref(), 0),
        (TySyn::App(b, args), Ty::Box(Ty::Dyn(n))) if b == "Box" && args.len() == 1 => (n, &args[0], 1),
        _ => return,
    };
    let TySyn::Named(written) = inner else { return };
    // An alias already resolves to a complete type. Its written lifetime
    // arguments belong to the alias and must not be appended to the object.
    if aliases.contains_key(written) || name.contains(['<', '+', ' ']) { return; }
    let Some(codes) = slots.get(offset..).filter(|c| !c.is_empty()) else { return };
    let names: Option<Vec<&str>> = codes.iter().map(|&c| match c {
        R_STATIC => Some("'static"), R_ELIDED => Some("'_"), _ => lts.get(c as usize).map(String::as_str),
    }).collect();
    let Some(names) = names else { return };
    let Some(text) = crate::parse::norm_tokens(&format!("{name}<{}>", names.join(", "))) else { return };
    let mut named = Vec::new();
    for &code in codes {
        if (code as usize) < lts.len() && !named.contains(&code) { named.push(code); }
    }
    let inner = intern(Ty::Dyn(intern_str(&text)));
    *ty = match ty { Ty::Ref(m, _) => Ty::Ref(*m, inner), Ty::Ptr(m, _) => Ty::Ptr(*m, inner), _ => Ty::Box(inner) };
    slots.truncate(offset);
    slots.push(R_DYN_DEFAULT);
    if !named.is_empty() && named.len() < 16 {
        slots.extend([R_DYN_ARGS, named.len() as u8]);
        slots.extend(named);
    }
}

/// The character collections that `str::split` accepts as a pattern.
pub fn is_split_chars_pattern(ty: Ty) -> bool {
    matches!(ty, Ty::Array(Ty::Char, _) | Ty::Ref(false, Ty::Array(Ty::Char, _) | Ty::Slice(Ty::Char)))
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// The symbol name in the object file
    pub symbol: String,
    pub is_extern: bool,
    /// SigSyn::extern_rust
    pub extern_rust: bool,
    /// SigSyn::variadic
    pub variadic: bool,
    pub is_main: bool,
    /// For a fn in an impl, the self type (struct id)
    pub impl_of: Option<u32>,
    pub has_self: bool,
    pub generics: Vec<(String, Vec<String>)>,
    pub trait_of: Option<String>,
    pub has_body: bool,
    pub impl_trait: Option<String>,
    /// The `Self` of a fn in an impl (may contain type parameters)
    pub self_ty: Option<Ty>,
    pub export: bool,
    pub panic_handler: bool,
    /// SigSyn::is_unsafe
    pub is_unsafe: bool,
    pub is_const: bool,
    /// SigSyn::ret_from (which reference arguments the return value may borrow from)
    pub ret_from: u64,
    /// SigSyn::regions
    pub regions: Option<std::sync::Arc<crate::types::RSigSyn>>,
}

impl FnSig {
    /// Whether it needs monomorphization (it is not compiled directly)
    pub fn is_generic(&self) -> bool {
        !self.generics.is_empty()
    }

    /// Whether the method's regions can be compared with the corresponding trait signature.
    pub fn comparable_method_regions(&self) -> bool {
        self.regions.as_deref().is_none_or(|r| {
            let region = |c: u8| {
                matches!(c, R_STATIC | R_ELIDED | R_ELIDED_ADT | R_DYN_DEFAULT)
                    || (c >= r.outer && (c as usize) < r.lts.len())
            };
            r.outlives.is_empty() && r.ty_outlives.is_empty() && r.slots.iter().all(|codes| {
                let mut codes = codes.as_slice();
                while let Some((&code, rest)) = codes.split_first() {
                    if code == R_DYN_ARGS {
                        let Some((&len, args)) = rest.split_first() else { return false; };
                        let Some((args, next)) = args.split_at_checked(len as usize) else { return false; };
                        if !args.iter().copied().all(region) { return false; }
                        codes = next;
                    } else {
                        if !region(code) { return false; }
                        codes = rest;
                    }
                }
                true
            })
        })
    }
}

/// The environment for resolving type names in a fn body (`Self` and the type parameters)
#[derive(Clone, Debug, Default)]
pub struct TyEnv {
    pub self_sid: Option<u32>,
    pub params: Vec<(String, Ty)>,
    /// The type of `Self` (Struct(self_sid) for a struct, u32 and so on for a trait impl on a primitive)
    pub self_ty: Option<Ty>,
}

#[derive(Clone)]
pub struct VariantDef {
    pub name: String,
    pub kind: VariantKind,
    /// (name, type, offset from the start of the enum)
    pub fields: Vec<(String, Ty, u32)>,
    pub discr: i64,
}

/// The fields a module of the program may not read (E0616): the inline modules by their lines, and of each struct or
/// union of a module whose name is the program's only item of that name, its fields that are not `pub`
#[derive(Default, Debug, Clone)]
pub struct FieldPriv {
    /// (the line of a module's `{`, of its `}`, its parent); the crate root is module 0, of every line
    pub mods: Vec<(u32, u32, u32)>,
    /// the struct's or union's name -> (`struct` / `union`, [(a field, the module it is visible within)])
    pub fields: FxMap<String, (&'static str, Vec<(String, u32)>)>,
    /// E0624: a type's name -> [(a fn of its inherent impls that is not `pub`, the module it is visible within)]
    pub methods: FxMap<String, Vec<(String, u32)>>,
}

impl FieldPriv {
    /// the innermost module of a line (None on a line where a module starts or ends, which two modules share)
    pub fn module_of(&self, line: u32) -> Option<u32> {
        let mut best = 0u32;
        for (i, &(a, e, _)) in self.mods.iter().enumerate().skip(1) {
            if line == a || line == e {
                return None;
            }
            if a < line && line < e {
                best = i as u32;
            }
        }
        Some(best)
    }
    /// whether module `m` is `scope` or inside it
    pub fn within(&self, mut m: u32, scope: u32) -> bool {
        loop {
            if m == scope {
                return true;
            }
            if m == 0 || m as usize >= self.mods.len() {
                return false;
            }
            m = self.mods[m as usize].2;
        }
    }
}

/// Definitions of structs and enums (named aggregate types). Keeping enums in the same table lets them share
/// copying, argument passing, impls, deep hashing and so on with structs.
#[derive(Clone)]
pub struct StructDef {
    pub name: String,
    /// (name, type, offset)
    pub fields: Vec<(String, Ty, u32)>,
    pub size: u32,
    pub align: u32,
    /// A hash of the definition and of every struct definition its fields reach (changes when the layout changes)
    pub deep: Key,
    /// For an enum, its variants (empty for a struct)
    pub variants: Vec<VariantDef>,
    pub is_enum: bool,
    pub default_variant: Option<usize>,
    /// The type of the enum's tag (U8 or I32), placed at offset 0
    pub tag: Ty,
    /// For a generic definition (`Option<T>`), its type parameter names. Field types hold Param; no layout
    pub generics: Vec<String>,
    /// For an instance (`Option<i64>`), the base definition and the type arguments
    pub base: Option<u32>,
    pub args: Vec<Ty>,
    /// Whether the instance's type arguments still hold type parameters (so has_param need not walk them again:
    /// nested closure types share parts, so walking them again is exponential in the nesting depth)
    pub symbolic: bool,
    /// A placeholder for a type parameter of a generic fn `zustc check` instantiates though nothing calls it: the
    /// traits the parameter's bounds name (Program::placeholder)
    pub placeholder: Option<Vec<String>>,
    /// That placeholder's parameter is declared `?Sized` (Program::fn_unsized_gens): it may be unsized
    pub maybe_unsized: bool,
    /// A definition whose layout the build has computed (size, align, fields' offsets): what a constant's `size_of`
    /// may read while the definitions are still being laid out (known_size_align)
    pub laid: bool,
}

impl StructDef {
    fn blank(name: String, is_enum: bool) -> StructDef {
        StructDef {
            name,
            fields: vec![],
            size: 0,
            align: 1,
            deep: 0,
            variants: vec![],
            is_enum,
            default_variant: None,
            tag: Ty::U8,
            generics: vec![],
            base: None,
            args: vec![],
            symbolic: false,
            placeholder: None,
            maybe_unsized: false,
            laid: false,
        }
    }
}

/// The untyped locals of the blocks being evaluated (Program::eval_block_env): their expressions, and their values
/// at each type a use wanted (memoized, so a chain `let x1 = x0 & x0; let x2 = x1 & x1; ..` is linear)
type LazyLocals = (u64, FxMap<u64, (crate::parse::Expr, Vec<(Option<It>, Result<(i128, Option<It>), String>)>, Option<String>, bool)>);
// (the third: the error of its untyped value, reported if no use evaluates it: `let _x = 1 / 0;`; the fourth: whether
// the block refers to it, where it may not be evaluated (an `if` arm not taken))

thread_local! {
    // (the type parameters bound while a generic constant's instance is evaluated (const_int_with_params), and the
    // owner of the constants they are bound for: `OffsetHelper` of `OffsetHelper::TRAILER_OFFSET`)
    static CONST_TY_PARAMS: std::cell::RefCell<(String, Vec<(String, Ty)>)> = const { std::cell::RefCell::new((String::new(), Vec::new())) };
}
thread_local! {
    // Active only while recovering the source declaration of a failed scalar initializer.
    static CONST_ERROR_ROOT: std::cell::Cell<Option<Option<u32>>> = const { std::cell::Cell::new(None) };
    static LAZY: std::cell::RefCell<LazyLocals> = std::cell::RefCell::new((0, FxMap::default()));
    static CONST_LOOP_STEPS: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// The instances under construction (base type, type arguments) and the ids reserved for them midway
    static INSTANTIATING: std::cell::RefCell<Vec<((u32, Vec<Ty>), Option<u32>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// The type aliases whose bodies are being resolved, one inside another: how many, and the names of those past
    /// ALIAS_UNNAMED
    static ALIAS_EXPANDING: std::cell::RefCell<(u32, Vec<(String, AliasExpansionStage)>)> = const { std::cell::RefCell::new((0, Vec::new())) };
}

/// The aliases inside one another whose names are not kept: the chains programs write end well before it, so they pay
/// a count and no more
const ALIAS_UNNAMED: u32 = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AliasExpansionStage {
    DefaultArguments(usize),
    Body,
}

/// One type alias's defaults or body being resolved (resolve_with_edition). An alias whose body comes back to it (`type A = B;
/// type B = A;`, `type A<T> = Vec<A<T>>;`) is rustc's E0391, and was a resolution without an end
struct AliasExpansion;

impl AliasExpansion {
    fn enter(n: &str, stage: AliasExpansionStage) -> R<AliasExpansion> {
        ALIAS_EXPANDING.with_borrow_mut(|(depth, names)| {
            if *depth >= ALIAS_UNNAMED {
                if names.iter().any(|(name, previous)| name == n && *previous == stage) {
                    return Err(format!("cycle detected when expanding type alias `{n}`"));
                }
                names.push((n.to_string(), stage));
            }
            *depth += 1;
            Ok(AliasExpansion)
        })
    }
}

impl Drop for AliasExpansion {
    fn drop(&mut self) {
        ALIAS_EXPANDING.with_borrow_mut(|(depth, names)| {
            *depth -= 1;
            if *depth >= ALIAS_UNNAMED {
                names.pop();
            }
        });
    }
}

/// The struct / enum table. Instances such as `Option<i64>` can be added later (also during parallel codegen).
/// Elements are boxed and never removed or moved, so a reference to an element can be returned from `&self`
pub struct AdtTable {
    v: Mutex<Vec<Box<StructDef>>>,
    inst: Mutex<HashMap<(u32, Vec<Ty>), u32>>,
    tuples: Mutex<HashMap<usize, u32>>,
    /// The placeholders made, by (fn, type parameter)
    placeholders: Mutex<HashMap<(u32, u32), u32>>,
    /// The placeholders of placeholders' associated types, by (placeholder, name), and what each is of: (placeholder,
    /// the bound whose trait declares it, name)
    assoc_placeholders: Mutex<(HashMap<(u32, String), u32>, HashMap<u32, (u32, String, String)>)>,
    /// Whether any was made (read without the lock, on hot paths)
    any_placeholder: std::sync::atomic::AtomicBool,
}

impl Clone for AdtTable {
    fn clone(&self) -> Self {
        AdtTable {
            v: Mutex::new(self.v.lock().unwrap().iter().map(|b| Box::new((**b).clone())).collect()),
            inst: Mutex::new(self.inst.lock().unwrap().clone()),
            tuples: Mutex::new(self.tuples.lock().unwrap().clone()),
            placeholders: Mutex::new(self.placeholders.lock().unwrap().clone()),
            assoc_placeholders: Mutex::new(self.assoc_placeholders.lock().unwrap().clone()),
            any_placeholder: std::sync::atomic::AtomicBool::new(self.any_placeholder.load(std::sync::atomic::Ordering::Relaxed)),
        }
    }
}

impl AdtTable {
    fn new() -> Self {
        AdtTable {
            v: Mutex::new(vec![]),
            inst: Mutex::new(HashMap::default()),
            tuples: Mutex::new(HashMap::default()),
            placeholders: Mutex::new(HashMap::default()),
            assoc_placeholders: Mutex::new((HashMap::default(), HashMap::default())),
            any_placeholder: std::sync::atomic::AtomicBool::new(false),
        }
    }
    pub fn len(&self) -> usize {
        self.v.lock().unwrap().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn push(&self, d: StructDef) -> u32 {
        let mut g = self.v.lock().unwrap();
        g.push(Box::new(d));
        g.len() as u32 - 1
    }
    fn get_mut(&mut self, i: usize) -> &mut StructDef {
        &mut self.v.get_mut().unwrap()[i & !(DST_TAG as usize)]
    }
    /// Fills in an instance whose id was reserved first (only for ids not yet handed out to anyone)
    fn replace(&self, i: u32, d: StructDef) {
        let mut g = self.v.lock().unwrap();
        *g[(i & !DST_TAG) as usize] = d;
    }
}

impl std::ops::Index<usize> for AdtTable {
    type Output = StructDef;
    fn index(&self, i: usize) -> &StructDef {
        let g = self.v.lock().unwrap();
        let p: *const StructDef = &*g[i & !(DST_TAG as usize)];
        drop(g);
        // SAFETY: the elements are boxed and never removed (a reallocation of the Vec moves only the Box pointers).
        // Only get_mut, which takes &mut self (during build), changes an element after it is published
        unsafe { &*p }
    }
}

/// The input to the layout computation
#[derive(Clone)]
enum AdtShape {
    Struct(Vec<(String, TySyn)>),
    Enum(Vec<VariantSyn>),
}

/// The definition of a const / static
#[derive(Clone)]
pub struct ConstDef {
    pub name: String,
    pub ty: Ty,
    /// The source of the initializer expression (parsed again where it is used and at initialization)
    pub expr: String,
    /// The item that defines it (for the cache key)
    pub item: u32,
    /// For a static, Some(whether it is mut)
    pub stat: Option<bool>,
}

/// The types in a generic associated constant's declaration, over the impl's parameters.
#[derive(Clone, Debug)]
pub struct GenericConst {
    pub self_ty: Ty,
    pub params: Vec<String>,
    pub value_ty: Option<Ty>,
    /// The callable bound on the impl's self parameter, resolved over these parameters.
    pub fn_bound: Option<(Vec<Ty>, Ty)>,
    /// The implemented trait and its type arguments, over the impl's parameters.
    pub trait_args: Option<(String, Vec<Ty>)>,
    /// The initializer itself names an impl parameter or `Self`.
    pub init_uses_params: bool,
}

/// The impl block of an associated const of a group (Program::const_groups)
#[derive(Clone, Debug)]
pub struct ConstImpl {
    /// Its self type, with the impl's parameters as Param (None: it does not resolve)
    pub self_ty: Option<Ty>,
    /// Its trait's own name (None for an inherent impl) and the trait's arguments over the impl's parameters, when they
    /// resolve
    pub trait_name: Option<String>,
    pub trait_args: Option<Vec<Ty>>,
    /// The impl's parameters
    pub ngen: usize,
    /// Impl parameters explicitly declared `?Sized`, for choosing a constant on a DST instance.
    maybe_unsized: Vec<usize>,
}

/// Associated consts such as `u32::MAX`
/// Anonymous constants have the name `_`, which module flattening preserves.
fn anon_const(n: &str) -> bool {
    n == "_" || n.ends_with("::_")
}

/// text with each `Self` that starts a path, a struct literal or a call (`Self::X`, `Self { .. }`, `Self(..)`) written
/// as the type an associated item's owner names (`Data` of `Data::splat32`, `Mem` of `Mem<V>::new`; not a trait
/// impl's `T as Tr`, nor a path). The text keeps its layout. None where there is nothing to write.
fn self_paths_as(text: &str, owner: &str) -> Option<String> {
    if !text.contains("Self") {
        return None;
    }
    let base = owner.split('<').next()?.trim();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if base.is_empty() || !base.chars().all(word) || base == "Self" {
        return None;
    }
    crate::parse::rewrite_tokens(text, &mut |i, tokens| {
        let next = tokens.get(i + 1).map(|token| token.text.as_str());
        let path = next == Some("::") || next == Some(":") && tokens.get(i + 2).is_some_and(|token| token.text == ":");
        (tokens[i].text == "Self" && (path || matches!(next, Some("{" | "(")))).then(|| base.to_owned())
    })
}

/// The names of core::arch's vector type t (`Ty::Vec(128)`: `__m128i`, `__m128`, `__m128d`, `v128`), which an impl
/// may use for it
pub fn vector_names(t: Ty) -> &'static [&'static str] {
    match t {
        Ty::Vec(128) => &["__m128i", "__m128", "__m128d", "v128", "__m128bh"],
        Ty::Vec(256) => &["__m256i", "__m256", "__m256d", "__m256bh"],
        Ty::Vec(512) => &["__m512i", "__m512", "__m512d", "__m512bh"],
        _ => &[],
    }
}

/// A scalar type in constant evaluation: its width and sign. Boolean values use one bit. The pointer-sized integers
/// have the width of u64 or i64, with a separate name for diagnostics.
#[derive(Clone, Copy, Debug)]
pub struct It {
    pub bits: u32,
    pub signed: bool,
    pub ptr: bool,
}

impl PartialEq for It {
    fn eq(&self, o: &It) -> bool {
        (self.bits, self.signed) == (o.bits, o.signed)
    }
}

impl Eq for It {}

impl std::hash::Hash for It {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (self.bits, self.signed).hash(h);
    }
}

impl It {
    pub(crate) const BOOL: It = It { bits: 1, signed: false, ptr: false };
    pub const U8: It = It { bits: 8, signed: false, ptr: false };
    pub const U32: It = It { bits: 32, signed: false, ptr: false };
    pub const I32: It = It { bits: 32, signed: true, ptr: false };
    pub fn of_name(n: &str) -> Option<It> {
        let (bits, signed) = match n {
            "u8" => (8, false),
            "u16" => (16, false),
            "u32" => (32, false),
            "u64" | "usize" => (64, false),
            "u128" => (128, false),
            "i8" => (8, true),
            "i16" => (16, true),
            "i32" => (32, true),
            "i64" | "isize" => (64, true),
            "i128" => (128, true),
            _ => return None,
        };
        Some(It { bits, signed, ptr: n == "usize" || n == "isize" })
    }
    pub fn of_ty(t: Ty) -> Option<It> {
        match t {
            Ty::U8 => It::of_name("u8"),
            Ty::U16 => It::of_name("u16"),
            Ty::U32 => It::of_name("u32"),
            Ty::U64 => It::of_name("u64"),
            Ty::Usize => It::of_name("usize"),
            Ty::U128 => It::of_name("u128"),
            Ty::I8 => It::of_name("i8"),
            Ty::I16 => It::of_name("i16"),
            Ty::I32 => It::of_name("i32"),
            Ty::I64 => It::of_name("i64"),
            Ty::Isize => It::of_name("isize"),
            Ty::I128 => It::of_name("i128"),
            _ => None,
        }
    }
    /// The type's name, also used as a literal's suffix for integers.
    pub fn name(self) -> &'static str {
        match (self.bits, self.signed) {
            (1, false) => "bool",
            (8, false) => "u8",
            (16, false) => "u16",
            (32, false) => "u32",
            (64, false) if self.ptr => "usize",
            (64, false) => "u64",
            (128, false) => "u128",
            (8, true) => "i8",
            (16, true) => "i16",
            (32, true) => "i32",
            (64, true) if self.ptr => "isize",
            (64, true) => "i64",
            _ => "i128",
        }
    }
    /// v as rustc shows a value of this type in E0080: `200_u8`, `-1_i32`, the type's MIN and MAX by name
    /// (`i8::MIN`, `u8::MAX`; an unsigned 0 is `0_u8`)
    fn show(self, v: i128) -> String {
        let n = self.name();
        let min = self.wrap(1i128 << (self.bits - 1));
        if self.signed && v == min {
            format!("{n}::MIN")
        } else if v == if self.signed { !min } else { self.wrap(-1) } {
            format!("{n}::MAX")
        } else if self.signed {
            format!("{v}_{n}")
        } else {
            // (a u128 past i128::MAX is held as its bit pattern)
            format!("{}_{n}", v as u128)
        }
    }
    /// v's low bits as this type (two's complement; a u128 as its bit pattern)
    pub fn wrap(self, v: i128) -> i128 {
        if self.bits == 128 {
            return v;
        }
        let m = (1u128 << self.bits) - 1;
        let u = (v as u128) & m;
        if self.signed && u >> (self.bits - 1) & 1 == 1 { (u | !m) as i128 } else { u as i128 }
    }
    /// v is in this type's range (a 128-bit type takes any held value)
    pub fn fits(self, v: i128) -> bool {
        self.bits == 128 || self.wrap(v) == v
    }
    /// v, which must be in this type's range ("overflow in constant", as rustc's error)
    pub fn check(self, v: Option<i128>) -> R<i128> {
        v.filter(|&v| self.fits(v)).ok_or_else(|| "overflow in constant".to_string())
    }
    /// rustc's E0080 for `l op r` of this type that overflows or divides by zero (`attempt to compute `u8::MAX +
    /// 1_u8`, which would overflow`; op "neg" is `-l`), at the operation's place in the text it was parsed from: its
    /// start and its operator's, `1:14:1:22: ..` (see unplaced; 1-based columns); r is of type rt (a shift's own, i32
    /// when unsuffixed)
    #[cold]
    #[inline(never)]
    fn arith_err(self, op: &str, l: i128, r: i128, rt: Option<It>, sp: crate::parse::Span) -> String {
        let m = match op {
            "neg" => format!("attempt to negate `{}`, which would overflow", self.show(l)),
            "/" if r == 0 => format!("attempt to divide `{}` by zero", self.show(l)),
            "%" if r == 0 => format!("attempt to calculate the remainder of `{}` with a divisor of zero", self.show(l)),
            "<<" | ">>" => format!("attempt to shift {} by `{}`, which would overflow", if op == "<<" { "left" } else { "right" }, rt.unwrap_or(It::I32).show(r)),
            _ => format!("attempt to compute `{} {op} {}`, which would overflow", self.show(l), self.show(r)),
        };
        let (p, a) = (sp.start, sp.at);
        if p.line == 0 { format!("{m} (E0080)") } else { format!("{}:{}:{}:{}: {m} (E0080)", p.line, p.col + 1, a.line, a.col + 1) }
    }
    /// rustc's E0080 of `v.pow(e)` past this type, at the call sp: the first multiplication that overflows in core's
    /// pow as a constant evaluates it (`acc * base` for each set bit of e, low to high, then `base * base` until the
    /// last one: `2u8.pow(8)` is `16_u8 * 16_u8`)
    #[cold]
    #[inline(never)]
    fn pow_err(self, v: i128, mut e: u32, sp: crate::parse::Span) -> String {
        let mul = |a: i128, b: i128| {
            if self.bits == 128 && !self.signed { (a as u128).checked_mul(b as u128).map(|x| x as i128) } else { a.checked_mul(b).filter(|&x| self.fits(x)) }
        };
        let (mut base, mut acc) = (v, 1);
        while e != 0 {
            if e & 1 == 1 {
                acc = match mul(acc, base) {
                    Some(x) => x,
                    None => return self.arith_err("*", acc, base, None, sp),
                };
                if e == 1 {
                    break;
                }
            }
            e /= 2;
            base = match mul(base, base) {
                Some(x) => x,
                None => return self.arith_err("*", base, base, None, sp),
            };
        }
        "overflow in constant".into()
    }
}

/// An error of constant evaluation that is rustc's at the constant (E0080): an overflow or a division by zero
pub fn const_eval_err(e: &str) -> bool {
    e.contains("overflow in constant") || e.ends_with("(E0080)")
}

/// An E0080 without the place of its operation (`1:14:1:22: attempt to ..`, It::arith_err), which is in the text the
/// expression was parsed from: for one parsed from other text than the caller's (another constant's initializer, a
/// const fn's body), and for the callers that place the error themselves
#[cold]
fn unplaced(e: String) -> String {
    match e.split_once(": ") {
        Some((p, m)) if e.ends_with("(E0080)") && p.split(':').count() == 4 && p.split(':').all(|x| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit())) => m.to_string(),
        _ => e,
    }
}

/// An E0080 that has no place, at p (start and operator both)
#[cold]
fn placed_at(e: String, p: crate::parse::Pos) -> String {
    if !e.ends_with("(E0080)") || p.line == 0 {
        return e;
    }
    format!("{}:{}:{}:{}: {e}", p.line, p.col + 1, p.line, p.col + 1)
}

pub fn prim_assoc_const(t: Ty, name: &str) -> Option<i128> {
    // Floats only have these integer constants. Names like BITS can belong to a trait.
    if t.is_float() {
        let f32t = t == Ty::F32;
        return Some(match name {
            "RADIX" => 2,
            "MANTISSA_DIGITS" => if f32t { 24 } else { 53 },
            "DIGITS" => if f32t { 6 } else { 15 },
            "MIN_EXP" => if f32t { -125 } else { -1021 },
            "MAX_EXP" => if f32t { 128 } else { 1024 },
            "MIN_10_EXP" => if f32t { -37 } else { -307 },
            "MAX_10_EXP" => if f32t { 38 } else { 308 },
            _ => return None,
        });
    }
    let bits = t.bits();
    Some(match (name, t.signed()) {
        ("BITS", _) => bits as i128,
        // (`char::REPLACEMENT_CHARACTER`, U+FFFD, and `core::char::REPLACEMENT_CHARACTER` (its deprecated module's))
        ("REPLACEMENT_CHARACTER", _) if t == Ty::Char => 0xFFFD,
        // (u128::MAX is held as its bit pattern: -1)
        ("MAX", true) => (u128::MAX >> (129 - bits)) as i128,
        ("MIN", true) => -((u128::MAX >> (129 - bits)) as i128) - 1,
        ("MAX", false) if t == Ty::Char => 0x10FFFF,
        ("MAX", false) => (u128::MAX >> (128 - bits)) as i128,
        ("MIN", false) => 0,
        _ => return None,
    })
}

pub fn op_assign_trait_bit(name: &str) -> u16 {
    const TRAITS: [&str; 10] = [
        "AddAssign", "SubAssign", "MulAssign", "DivAssign", "RemAssign",
        "BitAndAssign", "BitOrAssign", "BitXorAssign", "ShlAssign", "ShrAssign",
    ];
    TRAITS.iter().position(|&trait_name| trait_name == name).map_or(0, |index| 1 << index)
}

/// The methods of a slice (and of a str / number, `make_ascii_*`) that take `&mut self`
pub const MUT_SLICE_METHODS: &[&str] = &[
    "sort", "sort_unstable", "sort_by", "sort_by_key", "sort_unstable_by", "sort_unstable_by_key", "sort_by_cached_key", "swap", "reverse",
    "fill", "fill_with", "rotate_left", "rotate_right", "copy_from_slice", "clone_from_slice", "copy_within", "swap_with_slice", "iter_mut",
    "as_mut_slice", "as_mut_ptr", "as_mut_ptr_range", "get_mut", "get_unchecked_mut", "first_mut", "last_mut", "split_at_mut", "split_at_mut_checked", "split_at_mut_unchecked",
    "split_first_mut", "split_last_mut", "as_chunks_mut", "as_rchunks_mut", "chunks_mut", "chunks_exact_mut", "rchunks_mut", "rchunks_exact_mut", "split_mut", "splitn_mut",
    "rsplit_mut", "rsplitn_mut", "select_nth_unstable", "select_nth_unstable_by", "select_nth_unstable_by_key", "each_mut",
    "make_ascii_uppercase", "make_ascii_lowercase", "partition_dedup", "as_bytes_mut",
];

/// A method of an impl of trait `tr` for a reference to a type parameter, `impl<T: B> Tr for &T` / `&mut T`, that a
/// call on the reference must run itself (#144): one that does more than forward to T's (or any, when T is bounded
/// by another trait: `impl<T: Display> AsDisplay for &T`, whose X has no AsDisplay to reach), or a default method of
/// the trait the impl leaves out, which runs with Self = &T
#[derive(Clone, Debug)]
pub struct RefImplFn {
    pub tr: String,
    /// the impl is for `&mut T`
    pub mutable: bool,
    /// the impl's fn (`T::__ref_m`), or None for the trait's default
    pub f: Option<u32>,
    /// how the method takes self: 0 `self`, 1 `&self`, 2 `&mut self`
    pub recv: u8,
    /// T's bounds in the impl's header (`Display`, `?Sized`); of a blanket impl's (`blanket`), Self's
    pub bounds: Vec<String>,
    /// A blanket impl's method (`impl<T: Name> Loud for T`, its own or the trait's default), whose bounds name a trait
    /// with such methods: Self is any reference that meets them (`(&&s).loud()` runs it with Self = &S, and its
    /// `self.name()` is the impl's for `&S`), not only one of `mutable`
    pub blanket: bool,
}

/// A Mutex that clones its content (Program's caches)
#[derive(Default)]
pub struct CloneMutex<T>(pub Mutex<T>);
impl<T: Clone> Clone for CloneMutex<T> {
    fn clone(&self) -> Self {
        CloneMutex(Mutex::new(self.0.lock().unwrap().clone()))
    }
}
impl<T> std::ops::Deref for CloneMutex<T> {
    type Target = Mutex<T>;
    fn deref(&self) -> &Mutex<T> {
        &self.0
    }
}

#[derive(Clone, Default)]
struct ConstFnSpecializations {
    functions: Vec<(TySyn, String)>,
    /// A bare owner can be inferred only when there is one inherent definition.
    inherent_definitions: usize,
}

#[derive(Clone)]
struct ConstConstructor {
    owner: TySyn,
    generics: Vec<String>,
    params: Vec<TySyn>,
}

#[derive(Clone)]
pub struct Program {
    /// The `#[track_caller]` fns: a panic in one reports where it was called, kept in `__EXR_CALLER`
    pub track_caller: FxSet<u32>,
    /// All fns (user-defined + extern). The index is the u32 fn ID
    pub names: Vec<String>,
    pub index: FxMap<String, u32>,
    /// The prelude helper for path prefix queries, when selected for this program.
    pub path_strip_prefix: Option<u32>,
    /// The prelude `str::to_path_buf` implementation of `Path::to_owned`.
    pub path_to_owned: Option<u32>,
    pub track_path_values: bool,
    pub sigs: Vec<FnSig>,
    /// The number of the item that defines each user-defined fn (None for an extern)
    pub item_of: Vec<Option<u32>>,
    /// The associated types of trait impls by name (indices into assocs), made once for normalize: every name is
    /// looked for again by each instance's goals
    pub assoc_index: std::sync::OnceLock<FxMap<(String, u32), Vec<u32>>>,
    /// Whether some fn has a where clause on a reference to a type parameter (`where for<'a> &'a T: Bar`), made once:
    /// the solver reads those of a call only then (Solver::int_lit_by_preds)
    pub ref_preds: std::sync::OnceLock<bool>,
    /// Whether some trait asks 'static of its `Self` (`trait Animal<X>: 'static`, trait_self_outlives), made once: a
    /// call's region check reads its bounds' traits for it only then
    pub self_static_any: std::sync::OnceLock<bool>,
    /// normalize's answers so far, by (type, trait, associated type)
    pub normalized: CloneMutex<FxMap<(Ty, String, String), Option<Ty>>>,
    /// A fn's where clauses on other than a parameter (SigSyn::preds), by fn id: goals of each instance (issue #2)
    pub fn_preds: FxMap<u32, Vec<(crate::types::TySyn, String, Vec<String>)>>,
    /// The program's traits with a blanket impl, and whether all their impls are blanket impls that bound their
    /// parameter by 'static (`impl<T: 'static> Tr for T`): a projection `<&'a u8 as Tr>::Ty` asks 'a: 'static of its
    /// uses then (regionck's rg_call)
    pub static_blankets: FxMap<String, bool>,
    /// SigSyn::hr_outlives, by the fn's item: where clauses no call proves (but those marked `?`), nor a closure of
    /// the fn's
    pub hr_outlives: FxMap<u32, Vec<String>>,
    pub structs: AdtTable,
    pub struct_index: FxMap<String, u32>,
    /// Variant name → (enum, index): finds variants from `use E::*;` by short name (not when several share it)
    pub variant_names: FxMap<String, Option<(u32, usize)>>,
    /// The prelude enums' variants a variant of the program's own enum took the short name from, (name, (enum,
    /// index)): the session gives the name back to the prelude's where the program imports that and not its own
    pub variant_shadowed: Vec<(String, (u32, usize))>,
    /// The fns whose `impl Trait` return type their body determines
    pub opaque: Vec<u32>,
    /// The items from here on are the prelude's (no overflow checks)
    pub prelude_from: u32,
    /// prelude_from as the build knows it (the session sets prelude_from after the build): the prelude's structs that
    /// std names with other arguments (std_adapter_args)
    pub std_items_from: u32,
    /// The prelude's `AssertUnwindSafe`, where the program has it (unwind_safe_inner)
    pub unwind_safe: Option<u32>,
    /// By an associated type's index in assocs: the Fn bounds of its impl's parameters that the self type names,
    /// `impl<T: FnOnce() -> R, R> Future for BlockingTask<T> { type Output = R; }` (tokio): the parameter, and the
    /// bound's parameters and result, which solve the impl's parameters the self type does not say (R) from the
    /// closure or fn that T is. A `Future<Output = X>` bound has no parameters (None) and X for its result, solved from
    /// the future that its parameter is. Beside assocs and not in AssocDef: few impls have one, and the lookup walks
    /// them all
    pub assoc_param_fn_bounds: FxMap<u32, Vec<(u8, Option<Vec<Ty>>, Ty)>>,
    /// Impl parameters whose `Iterator::Item` determines the impl's own Item.
    assoc_iter_item_bounds: FxMap<u32, Vec<u8>>,
    /// Whether arithmetic is checked for overflow (when not -O)
    pub overflow_checks: bool,
    /// `#![deny(unreachable_patterns)]` (or forbid) in the source: an arm no value can reach is an error
    pub deny_unreachable: bool,
    /// Source ranges setting bindings_with_variant_name, in attribute order (0 allows,
    /// 1 denies, 2 forbids). Coordinates are one-based.
    pub variant_binding_levels: Vec<((u32, u32), (u32, u32), u8)>,
    pub variant_binding_key: u64,
    /// structs / enums with `#[derive(PartialEq)]` (base ids): a constant of such a type (with fields of such types) is
    /// structural, usable as a pattern
    pub derived_peq: FxSet<u32>,
    /// the derived impls (base ids and traits): `#[derive(Clone)] struct S<T>` is Clone when each type argument is
    pub derived: FxMap<u32, Vec<String>>,
    /// a struct's / enum's const parameters of other types than usize (base ids): (the parameter's place, its type)
    pub const_param_tys: FxMap<u32, Vec<(usize, String)>>,
    /// The defaults of a struct's type parameters, by place (`struct W<T, F = fn() -> T>`): `W<u8>` is `W<u8, fn() -> u8>`
    pub struct_defaults: FxMap<u32, Vec<Option<TySyn>>>,
    /// A struct / enum / union of the program's: the places of its type parameters bounded by Copy (`union U<T: Copy>`)
    pub copy_params: FxMap<u32, Vec<usize>>,
    /// A struct / enum of the program's: its type parameters' bounds that name a trait alone (`struct S<T: Tr>`), by
    /// the parameter's place, for the well-formedness of the types a body writes or a closure's parameters get
    pub adt_trait_bounds: FxMap<u32, Vec<(usize, String)>>,
    /// A struct's type parameters declared `?Sized` (base ids: the places), which its last field may make unsized
    pub unsized_params: FxMap<u32, Vec<usize>>,
    /// A fn's own type parameters, by their index in its generics: those that must be sized (a call's type for one is
    /// E0277 when unsized) and those declared `?Sized` (its placeholder may be unsized). The program's fns only
    pub fn_sized_gens: FxMap<u32, Vec<usize>>,
    pub fn_unsized_gens: FxMap<u32, Vec<usize>>,
    /// A fn's type parameters declared `?Sized`, the impl's included and the prelude's fns too, by their index in its
    /// generics: a call's expected result may bind only those to an unsized type
    pub fn_maybe_unsized: FxMap<u32, Vec<usize>>,
    /// A struct's parameter names and its last field's type as written (base ids, the structs with `?Sized`
    /// parameters): whether an instance's tail is unsized, asked before the definition's fields are resolved
    /// (`struct Holder<T> { p: *const Tail<[u8]> }` laid out before `struct Tail<T: ?Sized>(T)`)
    pub tail_syn: FxMap<u32, (Vec<String>, TySyn)>,
    /// A nongeneric definition's type ID, with its DST tag, indexed by the untagged definition ID.
    nongeneric_struct_ids: Vec<Option<u32>>,
    /// the program's source declares modules (`mod m { .. }`), whose scopes are flattened away: a name's item may then
    /// be out of scope where the name is written
    pub has_mods: bool,
    /// The program's inline modules and the fields of its structs and unions it may not see everywhere, for E0616
    /// (set by the driver where it reads the modules)
    pub field_priv: Option<Box<FieldPriv>>,
    /// some trait other than Clone has a fn `clone` (`trait Duplicate { fn clone(&self) -> S { .. } }`), or a blanket
    /// impl one: only then can default_method find a `clone` for a type
    pub trait_clone_fns: bool,
    /// method names that two traits of the program's declare (`trait A { fn foo(self); } trait B { fn foo(self); }`):
    /// only a call of one of these can be ambiguous (E0034)
    pub multi_trait_methods: FxSet<String>,
    /// of those, the names one of whose traits has a blanket impl or an impl for references (`impl<T: A> B for T`,
    /// `impl<T: A> A for &T`): a method of one on a value of a type parameter is its bound's trait's
    /// (Cx::bound_method_call), and only programs with one follow a body's generic types for it (gen_params_of)
    pub multi_blanket_methods: FxSet<String>,
    /// of those, the types (a struct's base, a primitive) two of the traits that declare the name are implemented for
    pub ambiguous_methods: FxMap<String, Vec<Ty>>,
    /// the program's traits with a blanket impl without bounds (`impl<T> A for T {}`): every type implements them
    pub unbounded_blankets: FxSet<String>,
    /// the names the program's `use` declarations write (fn bodies' too): a value of one is imported, not undeclared,
    /// though zustc may not have it (`use std::convert::identity;`)
    pub use_names: FxSet<String>,
    /// std's free fns the program's top-level `use`s bring in by their names, with their module and own name: `use
    /// std::fs::{read_link, read_to_string};` gives (read_link, fs, read_link) and (read_to_string, fs, ..), `use
    /// std::env::var as get_var;` (get_var, env, var), so a call of the bare name is the module's fn (iana-time-zone)
    pub std_fn_imports: Vec<(String, String, String)>,
    /// the fmt traits the program's `use` declarations import (fn bodies' too; of the whole program, not each
    /// scope's): 1 Display, 2 Debug (`use std::fmt::Debug;`, `use core::fmt::{self, Display as _}`; a glob `fmt::*`
    /// both). Which one `x.fmt(f)` calls where x's type has both (#256)
    pub fmt_imports: u8,
    pub fmt_scopes: Vec<crate::lexer::UseScope>,
    /// Standard compound assignment traits imported by the program.
    pub op_assign_imports: u16,
    /// the program's `use` declarations bring std's Borrow into scope (`use std::borrow::Borrow;`, a glob of
    /// `borrow::*`; fn bodies' too; of the whole program, not each scope's): `x.borrow()` by std's impls of it
    /// (borrow_rewrite), else rustc's E0599 where no bound of the receiver's type parameter names it
    pub borrow_imported: bool,
    /// a constant with a lowercase name exists (`const or: usize`): an identifier pattern of any case may name one;
    /// without, only an uppercase one is looked up
    pub lower_consts: bool,
    /// `#![deny(unused_must_use)]`: a statement whose value is a `Result` is an error
    pub deny_must_use: bool,
    /// The edition (2021 unless given): from 2024, a block's tail's temporaries go away before its locals
    pub edition: u16,
    /// The compilation target used for calling conventions and target-specific assembly.
    pub target: crate::target::Target,
    item_editions: Vec<u16>,
    alias_editions: FxMap<String, u16>,
    /// The source writes a lifetime in a path's generic arguments (regions::src_path_lts)
    pub path_lts: bool,
    /// `#![deny(unused_allocation)]`: `Box::new(x).m()` with m of `&self` on what the box holds is an error
    pub deny_unused_alloc: bool,
    /// `#![deny(unused_mut)]` (or `unused` / `warnings`), with no `allow` of it anywhere in the source: a `let mut`
    /// that nothing needs mutable is an error (the borrow check finds it)
    pub deny_unused_mut: bool,
    /// the source allows (or warns of) `overflowing_literals`, at the crate or an item: no "literal out of range"
    pub allow_overflowing_literals: bool,
    /// The names a `use` of the program's has a path through (`E` of `use E::*;` / `use m::E::{A, B};`): an enum of
    /// one of these names may have its variants in scope, so a binding of a variant's name may be the variant
    pub use_prefixes: Vec<String>,
    /// What those `use`s name through each such prefix, unrenamed: (`E`, `A`) of `use E::A;`, (`E`, `*`) of
    /// `use E::*;` (`use E::A as B;` names no `A`)
    pub use_leaves: Vec<(String, String)>,
    /// The individual variants imported from lowercase enums and enums checked under explicit variant-binding lint levels: (the enum, the variant's name, or `*` for a
    /// glob): `use color::{red, green};` brings red and green, not color's other variants
    pub imported_variants: Vec<(String, String)>,
    /// The crate enables `fn_traits` (`#![feature(fn_traits)]`): a call of a closure's `call` / `call_mut` /
    /// `call_once` is allowed
    pub fn_traits: bool,
    /// The crate enables the `const_trait_impl` feature.
    pub const_trait_impl: bool,
    /// The crate enables loops and the question-mark operator in const contexts.
    pub const_for: bool,
    pub const_try: bool,
    /// `#[allow(dangerous_implicit_autorefs)]` (or warn / expect) somewhere in the program: the deny lint is not an error
    pub allow_implicit_autorefs: bool,
    /// `#![deny(trivial_casts)]` / `#![deny(trivial_numeric_casts)]`: a cast a coercion or nothing would do
    pub deny_trivial_casts: (bool, bool),
    /// `#![deny(late_bound_lifetime_arguments)]`: a method call's lifetime arguments of a method with late-bound
    /// lifetimes (`S.late::<'static>(&0)`) are an error, not only a warning
    pub deny_late_bound_args: bool,
    /// `#![deny(deprecated_safe_2024)]`: before edition 2024, a safe call of `env::set_var` / `env::remove_var` is the
    /// lint's error
    pub deny_deprecated_safe: bool,
    /// At least one scope denies the Rust 2024 prelude collision lint.
    pub deny_future_prelude_collision: bool,
    pub future_collision_lints: Vec<crate::lexer::UseScope>,
    pub future_imports: Vec<crate::lexer::UseScope>,
    /// the program's `#[must_use]` fns (by name), for unused_must_use
    pub must_use_fns: Vec<String>,
    /// the names of the methods of numbers / bool / char that take `&mut self` (`impl Inc for i32 { fn inc(&mut
    /// self) }`): a local that calls one is kept in memory, and the method gets its address
    pub prim_mut_methods: HashSet<String>,
    /// Concrete std operator implementations on a primitive left operand with a local right operand.
    pub primitive_binary_operators: Vec<(Ty, Ty, &'static str, u32)>,
    /// -O (optimized build)
    pub opt: bool,
    /// The methods of blanket impls (name → fn id), and the type parameter name of their self type
    pub blanket: FxMap<String, u32>,
    /// Every blanket method of a name that more than one trait gives (`IteratorIndexExt::with_pattern_ids` of
    /// regex-automata and of aho-corasick); empty for most programs. blanket_method picks the one whose trait is in scope
    pub blanket_all: FxMap<String, Vec<u32>>,
    /// The crate of each item (an index of the dependency crates, u32::MAX - 1 for the program's own, u32::MAX for the
    /// prelude's), set only for a build with dependency crates where blanket_all has a name twice
    pub item_crate: Vec<u32>,
    /// A blanket impl's trait → the bounds of its self type's parameter, its where clauses' too
    /// (`impl<T: ?Sized> FutureExt for T where T: Future`: ?Sized, Future)
    pub blanket_bounds: FxMap<String, Vec<Vec<String>>>,
    pub blanket_selfs: HashSet<String>,
    /// Traits with a blanket impl (`impl<T> Tr for T`): every type implements them (bounds are not checked)
    pub blanket_traits: HashSet<String>,
    /// By method name, the methods of `impl<T> Tr for &T` / `&mut T` that a call on a reference dispatches to (#144,
    /// RefImplFn): empty in most programs (the prelude's such impl only forwards), so the method lookup asks only then
    pub ref_dispatch: FxMap<String, Vec<RefImplFn>>,
    /// The methods of the program's trait impls for a number whose names a number has too (`impl Helper for u8 { fn
    /// checked_mul(&self, ..) }`, rustls-pki-types'): on a value of a type parameter, the bound's, not the number's own
    /// (#306). With ref_dispatch, what turns on the generic types of a body's values (gen_tracked)
    pub num_trait_methods: FxSet<String>,
    /// Method names shared by a user trait and an inherent impl. The generic body's
    /// written receiver type decides these calls before monomorphization.
    pub bound_inherent_methods: FxSet<String>,
    /// The program's generic fns whose items name `clone`: their bodies follow the generic types of their values too
    /// (gen_params_of), as the clone of a reference is what its written type chooses (ref_clone)
    pub clone_gen: FxSet<u32>,
    /// The associated consts a program trait declares of type Self, as `Trait::NAME` (`trait H { const ZERO: Self; }`):
    /// `T::ZERO` of a `T: H` is a value of T (gen_ty), not a `const N: u32`'s
    pub self_consts: FxSet<String>,
    /// The traits with an impl for references to a type parameter: whether each is for `&mut T`, and T's bounds
    /// (whether `&X` implements the trait, which the blanket answer of evaluate holds for any type)
    pub ref_impls_of: FxMap<String, Vec<(bool, Vec<String>)>>,
    /// The methods the program's own traits declare taking self (name → (trait, how it takes self, as
    /// trait_recv_kind)), made the first time prim_probe asks (#360)
    pub user_methods: std::sync::OnceLock<FxMap<String, Vec<(String, Option<bool>)>>>,
    /// The names of the types with a `deref` method (their `Type::deref` in the index), made the first time
    /// has_deref asks: a method probe asks it of most calls
    pub deref_types: std::sync::OnceLock<FxSet<String>>,
    /// The traits that bound an associated type of theirs (assoc_bounds' keys), by full name and by last segment, made
    /// the first time has_assoc_bounds asks
    pub assoc_bound_traits: std::sync::OnceLock<(FxSet<String>, FxSet<String>)>,
    /// What prim_probe found for a method name, a receiver type and the trait the call names
    pub prim_picks: PrimPicks,
    /// The structs that are unions
    pub unions: HashSet<String>,
    /// The program's unit structs (`struct S;`; not the prelude's): `let S = 1;` is a pattern of S, not a new name
    pub unit_structs: HashSet<String>,
    /// The tag type of enums with `#[repr(u8)]` and the like
    pub reprs: HashMap<String, Ty>,
    /// `#[repr(packed(N))]` structs / unions: their fields aligned to at most N
    pub packed: HashMap<String, u32>,
    /// `#[repr(align(N))]` types: aligned to at least N
    pub min_align: HashMap<String, u32>,
    /// `#[repr(C)]` types (an enum's `#[repr(C, u8)]` lays its fields out after the tag, as one union)
    pub repr_c: HashSet<String>,
    /// `const fn` bodies a constant may call: name -> (parameter names, body text)
    pub const_fns: HashMap<String, (Vec<String>, String)>,
    /// Functions whose const parameters can be inferred from the result before evaluation.
    pub const_generic_fns: HashMap<String, (Vec<String>, String)>,
    /// The parameter and result type names of those const fns (see Summary::const_fn_tys)
    pub const_fn_tys: HashMap<String, (Vec<String>, String)>,
    /// Associated const functions defined for specific instances of a generic type.
    const_fn_specializations: FxMap<String, ConstFnSpecializations>,
    const_constructors: FxMap<String, ConstConstructor>,
    /// Same-named fns of separate trait impls for one type (`impl From<&str> for P`, `impl From<String> for P`):
    /// the first name → the candidates (later ones are named like `P::from#1`). The caller picks by argument types
    pub overloads: FxMap<String, Vec<u32>>,
    /// The overloads of impls for other self types, instances of one type (simdutf8's `impl SimdU8Value<__m256i> { fn
    /// from_32_cut_off_leading(..) }` beside `.. <__m128i>`, and its `impl From<__m256i> for SimdU8Value<__m256i>` beside
    /// `From<__m128i>`'s), by the first name: the self type a path names chooses (fn_for_self_ty), as no receiver does
    pub self_ty_groups: FxSet<String>,
    /// Of the overloads that are trait impls' fns, the trait's arguments of each one's impl, over the fn's generics
    /// (`impl ToInt<i16> for Z0 { fn to_int() }`: [i16]): a qualified path's `<Z0 as ToInt<i16>>::to_int` chooses by them
    pub fn_targs: FxMap<u32, Vec<Ty>>,
    /// zust_syntax::lexer::trait_scopes of the program's own source: where two scopes define traits of one name, the
    /// traits in scope on each line (pick_overload chooses the impl of the one in scope at the call)
    pub trait_scopes: Vec<(u32, u32, Vec<String>)>,
    /// When the program implements a trait for `()`: the traits declared at the top level of its root
    /// (lexer::root_traits), whose methods a `()` receiver's method call takes; else empty
    pub unit_traits: Vec<String>,
    /// The source line (1-based) of each item, for trait_scopes: the diagnostic line base of a function is not it (a
    /// dependency's is tagged, and it is the line before). Empty when trait_scopes is
    pub item_lines: Vec<u32>,
    /// The last segment of a name → its group of fns (ref_groups: `len` → `A::len`, `B::len`). For over-approximating
    /// references
    pub by_last: FxMap<String, u32>,
    /// The groups of fns of one last segment (by_last), in the order the names were first met: the nodes of the
    /// reference graph between fns. A fn refers to a name, not to each fn of that name: `x.area()` to `area`, not to
    /// its 2400 definitions in a program that defines it 2400 times, so the graph, and the cache keys over it, grow
    /// with the calls plus the definitions, not with their product (#188). The same over-approximation: a change to
    /// any `area` still reaches every caller of `area`. A fn is in its name's group, and in a second one for a
    /// `__core_` name (`swap` too). Each group's fns ascend; an edit that adds a name keeps the others' order
    pub ref_groups: Vec<Vec<u32>>,
    /// Trait name → the fns declared in that trait
    pub traits: FxMap<String, Vec<u32>>,
    /// impls whose self type is a reference to a concrete type (`impl Tr for &i32` / `for &S`): (that type, trait)
    pub ref_impls: HashSet<(Ty, String)>,
    /// generic impls for references: (self type with the impl's parameters, trait, number of parameters, each
    /// parameter's bounds)
    pub ref_impl_pats: Vec<(Ty, String, usize, Vec<Vec<String>>)>,
    /// The program's impls of its traits for slices and arrays themselves, `impl TagSliceExt for [MaybeUninit<Tag>]`:
    /// (self type with the impl's parameters, trait, number of parameters), whose default methods a slice's method
    /// call finds (hashbrown's `self.ctrl_slice().fill_empty()`)
    pub slice_impl_pats: Vec<(Ty, String, usize)>,
    /// The program's generic impls for trait objects, `impl<R> WasmClosure for dyn Fn() -> R + '_`: (trait, the
    /// object's trait's name, `Fn`), which a `dyn Fn(..)` then implements
    pub dyn_impls: FxSet<(String, String)>,
    /// And the ones with no parameters, `impl Marker for dyn Obj<u8>`: (trait, the object's first trait as written,
    /// without spaces), which only that object implements (not `dyn Obj<u16>`)
    pub dyn_impls_exact: FxSet<(String, String)>,
    /// Of both, the ones whose object writes a lifetime (`impl Tr for dyn Obj + '_`), by the trait and the object's
    /// trait's name: the others are for `dyn Obj + 'static` only
    pub dyn_impls_lt: FxSet<(String, String)>,
    /// traits implemented for fn pointers (`impl Tr for fn(A) -> B`; generic ones count for every fn pointer)
    pub fnptr_impls: HashSet<(Option<Ty>, String)>,
    /// Supertraits (`trait Bar: Foo`)
    pub trait_supers: FxMap<String, Vec<String>>,
    /// trait → its supertraits Copy / Clone (`trait Num: Copy`), which trait_supers leaves out
    pub trait_marker_supers: FxMap<String, Vec<String>>,
    /// The trait arguments of the impl a method of the program's is of (`impl Get<u64> for S`'s `get`: `u64`), when
    /// the trait is generic and they name none of the impl's parameters
    pub impl_fn_targs: FxMap<u32, Vec<Ty>>,
    /// trait → its type parameters and its supertraits that write type arguments, as written (`trait Bar<X>:
    /// Foo<u8, X>` gives `X` and `Foo<u8, X>`)
    pub trait_super_args: FxMap<String, (Vec<String>, Vec<String>)>,
    /// A trait's supertraits that only bind associated types, as written, with the trait's type parameters first:
    /// `trait IterTrait<'a, T>: Iterator<Item = &'a T>` (syn), which a call of `next` through `dyn IterTrait` reads
    pub trait_super_binds: FxMap<String, (Vec<String>, Vec<String>)>,
    /// A trait's lifetime parameters and its supertraits as written, with their lifetimes (crate::types::LT_SUPERS)
    pub trait_lt_supers: FxMap<String, (Vec<String>, Vec<String>)>,
    /// What a trait's `Self` must outlive (`trait Tr<'a>: 'a`): "static", or the index of the trait's lifetime parameter
    pub trait_self_outlives: FxMap<String, Vec<String>>,
    /// For a trait's type parameter with a single lifetime bound, its default
    /// object lifetime is that lifetime argument of the enclosing trait.
    pub trait_object_defaults: FxMap<String, Vec<(usize, u8)>>,
    /// The program (not the prelude) has a static not declared `mut`: an assignment is checked against it
    pub any_immutable_static: bool,
    /// An alias of the program's names a lifetime that is not its own (`type S = &'static u8;`): see
    /// The program's type aliases with lifetime parameters, how many (Summary::alias_lts)
    pub alias_lts: FxMap<String, u8>,
    /// Summary::alias_fixed_lts
    pub alias_fixed_lt: bool,
    /// Summary::alias_rcodes: an alias without parameters → the region codes of its body (those of the aliases in it
    /// spliced in)
    pub alias_rcodes: FxMap<String, Vec<u8>>,
    /// the generics a method of the trait starts with: Self and the trait's own parameters
    pub trait_ngen: FxMap<String, usize>,
    trait_params: FxMap<String, Vec<String>>,
    trait_type_defaults: FxMap<String, (u16, Vec<Option<TySyn>>)>,
    /// a generic trait's impls: trait → (self type, the trait's arguments, both with the impl's parameters as
    /// `Param(i)`, and their number) (`impl Getter<isize> for isize`: a default method's T for an isize receiver)
    pub impl_targs: FxMap<String, Vec<(Ty, Vec<Ty>, usize)>>,
    /// Of those, the (trait, self type) whose header's trait path or self type writes a lifetime (SigSyn::impl_trait_lts)
    pub impl_targs_lts: HashSet<(String, Ty)>,
    /// The bounds of each impl_targs entry's generic parameters, in the same order (`impl<T: Marker> From<W<T>> for
    /// J`: `[["Marker"]]`)
    pub impl_targ_bounds: FxMap<String, Vec<Vec<Vec<String>>>>,
    /// The impls, as (type, trait)
    pub impls: HashSet<(u32, String)>,
    /// the self types of the impls of a trait for a struct's instances (`impl A for W<u8>`), by (struct, trait), with
    /// the impl's parameters as `Param(i)` and their number
    pub impl_selfs: FxMap<(u32, String), Vec<(Ty, usize, Vec<(usize, String)>)>>,
    /// the traits the program declares (not the prelude's): a bound of one is checked by its impls
    pub user_traits: FxSet<String>,
    /// The traits with an impl whose associated type is of a parameter that only the trait's arguments give, `impl<R>
    /// Acc<R> for Z { type Output = R; }` (typenum's PrivateInvert): `<T as Acc<X>>::Output` of a parameter T keeps X
    /// until T is known (resolve_with), and is never another trait's `Output` of the type (assoc_of_qualified)
    pub targ_traits: FxSet<String>,
    /// A key of targ_traits (0 when empty), for the cache keys of the fns: an impl added elsewhere changes how a
    /// projection in a fn is read, its text the same
    pub targ_traits_key: u64,
    /// The program's impls of its own traits as clauses, for the trait solver (crate::traits)
    pub tdb: crate::traits::TraitDb,
    /// Every trait the program and the prelude declare, known before the structs' fields are resolved (bare_dyn)
    pub trait_decls: FxSet<String>,
    /// The `bare_trait_objects` lint is denied: a trait object without `dyn` (bare_dyn) is an error
    pub deny_bare_trait: bool,
    /// Types whose `Copy` impl names 'static in its self type (`impl Copy for Foo<'static>`): a copy of one requires
    /// what it borrows to be 'static
    pub static_copy: FxSet<u32>,
    /// Associated consts of impls whose self type names 'static (`impl A<'static> { const IC: i32 = 10; }`), with
    /// the region slots of that self type: `A::<'a>::IC` requires 'a to be 'static
    pub static_self_consts: FxMap<u32, Vec<u8>>,
    /// Summary::const_regions, by constant: the codes of its type against its impl's lifetimes, and the impl's self
    /// type's slots (which say which of them a use's path writes)
    /// (and the codes of the lifetimes the impl's trait path writes, RImplSyn::trait_lts: `impl<'a, T> Foo<'a> for T`'s
    /// 'a is what `<() as Foo<'b>>::C` writes there)
    pub const_regions: FxMap<u32, (Vec<u8>, Vec<u8>, Vec<u8>)>,
    /// The consts of the program's blanket impls (`impl<T> Tr for T { const C: u32 = 22; }`), by constant: the trait,
    /// the impl's parameter and the trait's arguments as the impl writes them, for a use through the trait (`<() as
    /// Tr>::C`, `T::C` with T: Tr)
    pub blanket_consts: FxMap<u32, (String, String, Vec<TySyn>)>,
    /// Summary::assoc_regions, by associated type (its index in assocs): the codes of its value against its impl's
    /// lifetimes, the impl's self type's codes, the `'d: 'a` its header declares of them, and the codes of the
    /// lifetimes its trait path writes (RImplSyn::trait_lts)
    pub assoc_regions: FxMap<u32, AssocRegions>,
    /// The item (an impl's member) each associated type is defined in, by its index in assocs: a function's cache
    /// key holds the definitions of the program's own, whose values (and their lifetimes) the function's types and
    /// region check read
    pub assoc_items: Vec<u32>,
    /// The declared type (as written) of a constant whose type is not known yet during layout (`[u8; 1]`, `(u8,)`):
    /// what an element or field of it is before its type is resolved
    pub early_syn: FxMap<u32, crate::types::TySyn>,
    /// Generic associated constants whose declared type or initializer uses the impl's parameters.
    pub const_generics: FxMap<u32, GenericConst>,
    /// The `#[panic_handler]` fn (no_std). Panics (out-of-bounds access, unwrap and so on) call it
    pub panic_handler: Option<u32>,
    /// Source coordinates for calls to a custom panic handler in the current crate.
    pub panic_source: Option<PanicSource>,
    /// Consts and statics
    pub consts: Vec<ConstDef>,
    /// Anonymous values are checked at their declarations and have no name for lookup.
    pub anonymous_consts: Vec<ConstDef>,
    pub const_index: FxMap<String, u32>,
    /// Associated consts (`S::N`) by their last name (`N`) (for over-approximating references)
    pub const_by_last: FxMap<String, Vec<u32>>,
    /// Associated consts of one name in impl blocks rustc tells apart, which a name alone does not: impls of one trait
    /// with other arguments (`impl ToInt<i8> for Z0`, `impl ToInt<i16> for Z0`) or self types (`impl Tr for S`, `impl
    /// Tr for &S`), inherent impls for disjoint instances (`impl W<u8>`, `impl W<u16>`). Each const of such a group →
    /// the group; the first keeps its name, a later one is `S::C#k`, and a use chooses among them (pick_const)
    pub const_group: FxMap<u32, u32>,
    pub const_groups: Vec<Vec<u32>>,
    /// The impls of those consts, by const: see ConstImpl
    pub const_impls: FxMap<u32, ConstImpl>,
    /// Trait impls for primitive types (type, trait)
    pub prim_impls: HashSet<(Ty, String)>,
    /// prim_impls that only an impl for a reference to the type makes (`impl Tr for &mut i32`): the type itself does not
    /// implement the trait (implements_std)
    pub prim_ref_only: HashSet<(Ty, String)>,
    /// The traits implemented for `&[T]` (`impl BufRead for &[u8]`)
    pub ref_slice_traits: HashSet<String>,
    /// The program's trait impls for slices and arrays (`impl<T> Tr for [T] {}`): the self type with the impl's
    /// parameters, the trait and how many parameters, for the trait's default methods (prim_method)
    pub slice_impls: Vec<(Ty, String, usize, Vec<Vec<String>>)>,
    /// Closure fn id → definition
    pub closures: FxMap<u32, ClosureDef>,
    /// (parent fn id, preorder index) → closure fn id
    pub closure_by: FxMap<(u32, u32), u32>,
    /// A closure's (generic) struct id → fn id
    pub closure_of_struct: FxMap<u32, u32>,
    /// hash_ty's memo per instance (nested closure types share parts, so walking them again is exponential)
    pub inst_keys: CloneMutex<FxMap<u32, Key>>,
    /// The structs / enums with an `impl Drop for S` (the base definition when generic)
    pub drop_impls: crate::fxhash::FxSet<u32>,
    /// Structs (base ids) whose dereference may lead to an array, slice or str.
    pub deref_to_seq: crate::fxhash::FxSet<u32>,
    /// The program's structs (base ids) with a `deref_mut`: a method call's receiver of another one reaches no
    /// program's `DerefMut`
    pub deref_mut_of: crate::fxhash::FxSet<u32>,
    /// Whether any type may need drop (whether the prelude has drop glue: false with neither Box nor Drop)
    pub has_drop: bool,
    /// The definitions of impls' associated types
    pub assocs: Vec<AssocDef>,
    /// (trait, associated type) -> the bounds of its declaration (`type Y: Clone;`)
    pub assoc_bounds: HashMap<(String, String), Vec<String>>,
    /// generic fns returning `impl Trait`: (parameters, body, has self), to type each instance's body
    /// (the declared return type with a hole for each `impl`, `Result<ScopeGuard<Self, _>, E>`, when it is not an
    /// `impl` itself: what the body's type is merged into)
    pub opaque_generic: HashMap<u32, std::sync::Arc<(Vec<(crate::parse::Pat, crate::parse::Ty)>, crate::parse::Block, bool, Option<crate::parse::Ty>)>>,
    /// fns of the program returning `impl Trait`: the traits of its bounds (the path's last segment) with the
    /// associated types each binds (`-> impl for<'a> Trait<&'a (), Assoc = ()>`: ("Trait", ["Assoc"])). A projection of
    /// such a value through a trait it names but does not bind is opaque to other fns
    pub opaque_binds: HashMap<u32, Vec<(String, Vec<String>)>>,
    /// Bounds a top-level `impl Trait` result can expose, for ruling out method dispatch candidates.
    pub opaque_return_bounds: HashMap<u32, Vec<String>>,
    /// fns of the program whose top-level `impl Trait` result captures no lifetime of the caller's: true where its
    /// bounds write `+ 'static`, false where they name no lifetime (regions::captures_no_lifetime), which before
    /// edition 2024 is so for a fn that is not generic and not a trait's method or its impl's. A call's result holds
    /// only 'static regions then, whatever its hidden type (rg_call: `ascii_class(kind).map(..)` of regex-syntax,
    /// whose hidden type `Copied<slice::Iter<'static, _>>` is not the argument's)
    pub opaque_static: HashMap<u32, bool>,
    /// fns of the program with where clauses on what is not a parameter, under a binder of their own (`fn need<T>()
    /// where for<'a> &'a T: Foo<'static>`), of traits an impl of which relates regions: the predicates with their
    /// subjects' region codes against the fn's lifetimes and then the binder's (Pred::hr). Obligations of each call,
    /// the binder's lifetimes placeholders (regionck's rg_obligations)
    pub fn_where_hr: HashMap<u32, Vec<crate::traits::Pred>>,
    /// Comparison impls' eq for a right-hand type (`Vec::<PartialEq<[T;N]>>::eq`): tried when `a == b`'s types differ
    pub peq: Vec<u32>,
    /// Type aliases: name → (type parameters, body)
    pub aliases: FxMap<String, (Vec<String>, TySyn)>,
    /// The defaults of an alias's type parameters, by place (`type Result<T, E = Error>`: [None, Some(Error)])
    pub alias_defaults: FxMap<String, Vec<Option<TySyn>>>,
    /// The declared const parameter types of an alias, by parameter index.
    alias_const_param_tys: FxMap<String, Vec<(usize, String)>>,
    /// Likewise `S::<PartialOrd<R>>::partial_cmp`, looked up when the types of `a < b` differ
    pub pord: Vec<u32>,
    /// The number of the item that writes each struct / enum definition (the low ids)
    pub struct_item: Vec<u32>,
    /// The regions of the struct / enum definitions that name lifetimes (by definition id): region checking
    pub adt_regions: FxMap<u32, std::sync::Arc<RAdtSyn>>,
}

#[derive(Clone)]
pub struct PanicSource {
    pub map: crate::srcmap::SrcMap,
    pub own_lines: u32,
    pub cache_key: u64,
}

fn declared_const_param(bounds: &[String]) -> Option<&str> {
    bounds.iter().find_map(|bound| bound.strip_prefix(CONST_GENERIC)?.strip_prefix(':'))
        .or_else(|| bounds.iter().any(|bound| bound == CONST_GENERIC).then_some("usize"))
}

/// Program::assoc_regions' entry: (value codes, impl self type codes, header outlives, trait path lifetime codes)
pub type AssocRegions = (Vec<u8>, Vec<u8>, Vec<(u8, u8)>, Vec<u8>);

pub(crate) const ITERATOR_ITEM: &str = "#tr:Iterator:Item";

/// `impl<..> Trait for S<..> { type Name = Value; }`
#[derive(Clone)]
pub struct AssocDef {
    pub name: String,
    /// The impl's self type and value (with the impl's type parameters as Param)
    pub self_ty: Ty,
    pub value: Ty,
    /// the impl's parameters
    pub ngen: usize,
    /// a generic associated type's own parameters (`type Pointer<T>`: 1), Params after the impl's and a mark
    pub ngat: usize,
    /// the impl's trait (its own name) and its type arguments over the impl's parameters (`impl Tr<u8> for S`), when
    /// they resolve: a qualified path with the trait's arguments chooses the impl by them
    pub trait_name: String,
    pub trait_args: Option<Vec<Ty>>,
    /// a blanket impl's Fn bound of its self parameter, `impl<F: FnOnce(TokenMarker) -> T, T: Token> Peek for F`
    /// (syn): its parameters and result, which solve the impl's other parameters from a fn type
    pub fn_bound: Option<(Vec<Ty>, Ty)>,
}

/// t with `Self::X` (the impl's self type's X) replaced by the impl's own definition of X (own), recursively
fn own_assoc_syn(t: &TySyn, self_ty: &TySyn, own: &[(String, Vec<String>, TySyn)], depth: u32) -> TySyn {
    if depth > 8 {
        return t.clone();
    }
    let r = |x: &TySyn| own_assoc_syn(x, self_ty, own, depth + 1);
    match t {
        TySyn::Assoc(b, n) if **b == *self_ty => match own.iter().find(|(m, g, _)| m == n && g.is_empty()) {
            Some((_, _, v)) => own_assoc_syn(v, self_ty, own, depth + 1),
            None => t.clone(),
        },
        // (`Self::Output<X>`: the generic associated type `#gat:Output` of (Self, X), its parameters given)
        TySyn::Assoc(b, n) if n.starts_with(crate::ast_types::GAT_PREFIX) && matches!(&**b, TySyn::Tuple(p) if p.first() == Some(self_ty)) => {
            let TySyn::Tuple(parts) = &**b else { unreachable!() };
            let name = &n[crate::ast_types::GAT_PREFIX.len()..];
            match own.iter().find(|(m, g, _)| m == name && g.len() == parts.len() - 1 && !g.is_empty()) {
                Some((_, g, v)) => {
                    let args: Vec<TySyn> = parts[1..].iter().map(r).collect();
                    let v = subst_names_syn(v, g, &args, 0);
                    own_assoc_syn(&v, self_ty, own, depth + 1)
                }
                None => t.clone(),
            }
        }
        TySyn::Ref(m, i) => TySyn::Ref(*m, Box::new(r(i))),
        TySyn::Ptr(m, i) => TySyn::Ptr(*m, Box::new(r(i))),
        TySyn::Slice(i) => TySyn::Slice(Box::new(r(i))),
        TySyn::Array(i, n) => TySyn::Array(Box::new(r(i)), n.clone()),
        TySyn::App(n, v) => TySyn::App(n.clone(), v.iter().map(r).collect()),
        TySyn::Tuple(v) => TySyn::Tuple(v.iter().map(r).collect()),
        TySyn::FnPtr(v) => TySyn::FnPtr(v.iter().map(r).collect()),
        TySyn::Assoc(b, n) => TySyn::Assoc(Box::new(r(b)), n.clone()),
        t => t.clone(),
    }
}

fn has_ambiguous_bound_projection(ty: &TySyn, ambiguous: &FxSet<String>) -> bool {
    match ty {
        TySyn::Assoc(base, name) => {
            matches!(&**base, TySyn::Named(param) if param != "Self" && ambiguous.contains(name))
                || has_ambiguous_bound_projection(base, ambiguous)
        }
        TySyn::Ref(_, inner) | TySyn::Ptr(_, inner) | TySyn::Slice(inner) | TySyn::Array(inner, _) => {
            has_ambiguous_bound_projection(inner, ambiguous)
        }
        TySyn::App(_, args) | TySyn::Tuple(args) | TySyn::FnPtr(args) => args.iter().any(|ty| has_ambiguous_bound_projection(ty, ambiguous)),
        _ => false,
    }
}

/// Retain the bound's trait on an unqualified parameter projection in a signature.
fn qualify_bound_projections(
    p: &Program, ty: &mut TySyn, generics: &[(String, Vec<String>)], ambiguous: &FxSet<String>, self_ty: Option<&TySyn>,
) {
    match ty {
        TySyn::Assoc(base, name) => {
            qualify_bound_projections(p, base, generics, ambiguous, self_ty);
            if let TySyn::Named(param) = &**base
                && param != "Self" && ambiguous.contains(name)
                && let Some((_, bounds)) = generics.iter().find(|(n, _)| n == param)
            {
                let mut owners = bounds.iter().filter_map(|b| {
                    let (tr, args) = crate::ast_summary::bound_args(b)?;
                    (p.assoc_bounds.contains_key(&(tr.clone(), name.clone())) || tr == "Future" && name == "Output").then_some((tr, args))
                });
                if let Some((tr, args)) = owners.next() && owners.next().is_none() {
                    if !args.is_empty() && p.targ_traits.contains(&tr) {
                        let args = if let Some(self_ty) = self_ty {
                            let name = ["Self".to_string()];
                            args.iter().map(|argument| subst_names_syn(argument, &name, std::slice::from_ref(self_ty), 0)).collect()
                        } else {
                            args
                        };
                        let parts = std::iter::once((**base).clone()).chain(args).collect();
                        **base = TySyn::Tuple(parts);
                        *name = format!("{}{tr}#{name}", crate::ast_types::TARGS_PREFIX);
                    } else {
                        *name = format!("{}{tr}:{name}", crate::ast_types::TRAIT_ASSOC);
                    }
                }
            }
        }
        TySyn::Ref(_, inner) | TySyn::Ptr(_, inner) | TySyn::Slice(inner) | TySyn::Array(inner, _) => {
            qualify_bound_projections(p, inner, generics, ambiguous, self_ty);
        }
        TySyn::App(_, args) | TySyn::Tuple(args) | TySyn::FnPtr(args) => {
            for ty in args {
                qualify_bound_projections(p, ty, generics, ambiguous, self_ty);
            }
        }
        _ => {}
    }
}

/// Substitute the associated type's type and const parameters.
fn subst_names_syn(t: &TySyn, ns: &[String], args: &[TySyn], depth: u32) -> TySyn {
    if depth > 16 {
        return t.clone();
    }
    let r = |x: &TySyn| subst_names_syn(x, ns, args, depth + 1);
    match t {
        TySyn::Named(n) | TySyn::ConstExpr(n) => match ns.iter().position(|x| x == n) {
            Some(k) => args.get(k).cloned().unwrap_or_else(|| t.clone()),
            None => t.clone(),
        },
        TySyn::Ref(m, i) => TySyn::Ref(*m, Box::new(r(i))),
        TySyn::Ptr(m, i) => TySyn::Ptr(*m, Box::new(r(i))),
        TySyn::Slice(i) => TySyn::Slice(Box::new(r(i))),
        TySyn::Array(i, len) => {
            let arg = match len {
                ArrLen::Const(name) => ns.iter().position(|n| n == name).and_then(|k| args.get(k)),
                ArrLen::Lit(_) => None,
            };
            let len = match arg {
                // Const arguments use a unit array to carry their length.
                Some(TySyn::Array(unit, len)) if **unit == TySyn::Prim(Ty::Unit) => len.clone(),
                Some(TySyn::Named(name) | TySyn::ConstExpr(name)) => ArrLen::Const(name.clone()),
                _ => len.clone(),
            };
            TySyn::Array(Box::new(r(i)), len)
        }
        TySyn::App(n, v) => TySyn::App(n.clone(), v.iter().map(r).collect()),
        TySyn::Tuple(v) => TySyn::Tuple(v.iter().map(r).collect()),
        TySyn::FnPtr(v) => TySyn::FnPtr(v.iter().map(r).collect()),
        TySyn::Assoc(b, n) => TySyn::Assoc(Box::new(r(b)), n.clone()),
        t => t.clone(),
    }
}

/// The trait of the impl whose member item ii is (its own name) and the trait's type arguments resolved over the impl's
/// parameters gn (None when one does not resolve)
/// The Fn bound of a blanket impl's self parameter (AssocDef::fn_bound), resolved with the impl's parameters gn
fn impl_self_fn_bound(p: &Program, items: &[SrcItem], sums: &[Summary], ii: usize, gn: &[&str], self_ty: Ty) -> Option<(Vec<Ty>, Ty)> {
    let Ty::Param(k) = self_ty else { return None };
    let h = match items.get(ii).map(|it| it.kind) {
        Some(crate::lexer::ItemKind::ImplMember(h)) => h as usize,
        _ => ii,
    };
    let name = gn.get(k as usize)?;
    let (_, bs) = sums.get(h)?.impl_generics.iter().find(|g| g.0 == *name)?;
    let (_, ps, r) = bs.iter().find_map(|b| parse_fn_bound(b))?;
    let ps = ps.iter().map(|t| p.resolve_g(t, gn).ok()).collect::<Option<Vec<Ty>>>()?;
    Some((ps, p.resolve_g(&r, gn).ok()?))
}

/// The Fn bounds of an impl's parameters (Program::assoc_param_fn_bounds), where its self type is no parameter itself
/// (that one is impl_self_fn_bound's) and some parameter is one the self type does not name
fn impl_param_fn_bounds(p: &Program, items: &[SrcItem], sums: &[Summary], ii: usize, gn: &[&str], self_ty: Ty) -> Vec<(u8, Option<Vec<Ty>>, Ty)> {
    if matches!(self_ty, Ty::Param(_)) || gn.len() < 2 {
        return vec![];
    }
    let h = match items.get(ii).map(|it| it.kind) {
        Some(crate::lexer::ItemKind::ImplMember(h)) => h as usize,
        _ => ii,
    };
    let Some(sm) = sums.get(h) else { return vec![] };
    // (most bounds are no Fn bound: by the text first. And only for an impl with a parameter its self type does not
    // name, the one such a bound may say: an iterator adapter's `impl<I, F: FnMut(I::Item) -> B, B> .. for Map<I, F, B>`
    // has none, and its associated types are looked up often)
    // (also a `Future<Output = X>` bound: tokio's `impl<F1, F2, T1, T2, E> Future for TryJoin<F1, F2>` with `F1:
    // Future<Output = Result<T1, E>>`, its Output of what the futures give)
    let fut = |b: &str| b.contains("Output") && b.split('<').next().is_some_and(|h| h.trim().rsplit("::").next() == Some("Future"));
    if !sm.impl_generics.iter().any(|(_, bs)| bs.iter().any(|b| b.contains("Fn") || fut(b))) {
        return vec![];
    }
    // (by a walk of the self type: no instance is made for the question)
    if (0..gn.len()).all(|k| p.names_param(self_ty, k as u8)) {
        return vec![];
    }
    let mut out = vec![];
    for (name, bs) in &sm.impl_generics {
        let Some(k) = gn.iter().position(|g| g == name) else { continue };
        let out_of = |b: &String| crate::ast_summary::assoc_bindings(b).into_iter().find(|(n, _)| n == "Output").map(|(_, t)| t);
        if let Some(o) = bs.iter().filter(|b| fut(b)).find_map(out_of)
            && let Ok(o) = p.resolve_g(&o, gn)
        {
            out.push((k as u8, None, o));
            continue;
        }

        let Some((_, ps, r)) = bs.iter().filter(|b| b.contains("Fn")).find_map(|b| parse_fn_bound(b)) else { continue };
        let Some(ps) = ps.iter().map(|t| p.resolve_g(t, gn).ok()).collect::<Option<Vec<Ty>>>() else { continue };
        let Ok(r) = p.resolve_g(&r, gn) else { continue };
        out.push((k as u8, Some(ps), r));
    }
    out
}

fn impl_trait_of(p: &Program, items: &[SrcItem], sums: &[Summary], ii: usize, gn: &[&str]) -> (String, Option<Vec<Ty>>) {
    let h = match items.get(ii).map(|it| it.kind) {
        Some(crate::lexer::ItemKind::ImplMember(h)) => h as usize,
        _ => ii,
    };
    let Some(sm) = sums.get(h) else { return (String::new(), None) };
    let tr = sm.impl_trait.as_deref().unwrap_or("");
    let tr = tr.split('<').next().unwrap_or(tr).trim();
    let tr = tr.rsplit("::").next().unwrap_or(tr).to_string();
    let args: Option<Vec<Ty>> = sm.impl_trait_args.iter().map(|a| p.resolve_g(a, gn).ok()).collect();
    (tr, args)
}

/// (the impl's parameter count, the generic associated type's) of an associated type's parameter names: those after
/// the mark `#gat` are its own
fn gat_split(gn: &[&str]) -> (usize, usize) {
    match gn.iter().position(|g| *g == "#gat") {
        Some(k) => (k, gn.len() - k - 1),
        None => (gn.len(), 0),
    }
}

/// The mark of a `_` left to type inference (a value never used as a type parameter index)
pub const HOLE: u8 = 250;
/// the key mark of a closure's fn-pointer instance in the instance table (not a type parameter)
pub const FNPTR_MARK: u8 = 251;
const FNONCE_MARK: u8 = 252;

/// A lifted closure ([`crate::closure`])
#[derive(Clone)]
pub struct ClosureDef {
    /// The id of the parent (the fn the closure is written in), and the closure's preorder index in its body
    pub parent: u32,
    pub k: u32,
    /// The generic struct
    pub sid: u32,
    /// The names of the captures (in the struct's field order)
    pub captures: Vec<String>,
    pub by_move: bool,
    /// For each capture, whether it is held by value (the rest are held by reference)
    pub moved: Vec<bool>,
    /// ClosureSyn::consumed_params
    pub consumed_params: Vec<u64>,
    /// For each capture, whether the body assigns to it or borrows it mutably (ClosureSyn::mutated)
    pub mutated: Vec<bool>,
    /// The number of the parent's type parameters (they lead the type arguments)
    pub n_parent: usize,
    /// The annotated return type (may contain the parent's type parameters as Param)
    pub ret_ann: Option<Ty>,
    /// ClosureSyn::fake_reads
    pub fake_reads: Vec<String>,
    /// ClosureSyn::param_caps
    pub param_caps: Vec<u64>,
}

/// A monomorphized instance (the generic fn base with the type arguments args)
pub struct Inst {
    pub base: u32,
    pub args: Vec<Ty>,
    pub sig: FnSig,
    /// a closure with no captures called through a fn pointer: no environment parameter (`let f: fn(i32) -> i32 = |x| x;`)
    pub fnptr: bool,
    /// The by-value call entry takes ownership of the closure environment.
    pub once: bool,
}

/// The instance table. Fn IDs continue after the Program's fns.
/// What codegen requests (in parallel) is pushed on pending, and the driver processes it to a fixpoint
pub struct Insts {
    pub n_fns: u32,
    pub list: Vec<Inst>,
    map: HashMap<(u32, Vec<Ty>), u32>,
    pub pending: Vec<u32>,
    /// A closure's region signature, by its fn id, from the bound it is passed to or its annotations, and the regions
    /// of the function it is in that its captures hold (typeck's regionck)
    pub closure_rg: HashMap<u32, Box<CloRg>>,
    /// The region check's implied relations of struct types, by position (typeck's Rg::imp_cache): kept between
    /// the functions of a build
    pub imp_cache: HashMap<(u32, u32, bool), Option<Vec<(u32, u32)>>>,
    /// zustc check's last round: the instances with placeholders for type parameters (Program::placeholder), and
    /// what they request. A typeck error of one is not reported (acg::compile)
    pub lenient: bool,
    /// Of those, the instances of fns that instances were made of with `Copy` types only (session's
    /// placeholder_wave): checked for what moving a T does, nothing else
    pub recheck: FxSet<u32>,
    /// Of those, the instances of fns that instances were made of whose bodies name a struct or an enum of the
    /// program's that bounds a type parameter by 'static (session's placeholder_wave): checked for the T: 'static
    /// that its well-formedness needs (E0310), nothing else (an instance's T may be a type with a region the check
    /// takes as fresh)
    pub recheck_static: FxSet<u32>,
    /// Of those, the instances of fns that instances were made of whose bounds' trait arguments name their lifetimes
    /// (`G: Get<&'a i32>`, session's placeholder_wave): checked for the regions a callee's bound that one proves has
    /// (regionck's rg_env_bound_args), which an instance's impl is no proof of; region errors only
    pub recheck_env: FxSet<u32>,
    /// Of those, the instances made only for the editor's table of types (session's placeholder_wave with
    /// `record`): fns zustc check does not check with placeholders. Their types are recorded, nothing is reported;
    /// so are the closures they request
    pub record_only: FxSet<u32>,
    /// Of those, the instances of fns that a where clause bounds (the fn's, its impl's): a parameter's bounds there
    /// may not be its own (`where &'a T: Trait`)
    pub where_bound: FxSet<u32>,
    /// Closures' bodies (by their fn id) whose kind no bound nor expected type decides, made in the program's code: one that
    /// returns a mutable borrow of what it captures by reference is `FnMut`, and the borrow escapes its body
    pub kind_free: FxSet<u32>,
    /// Closures (by their fn id) whose body gives away what it captures, so they are `FnOnce` only: a by-value call
    /// of one, in any body, takes the entry that owns its environment (the function that makes the closure knows
    /// this from its borrow check; another closure's body that calls it reads it here)
    pub fnonce_clo: FxSet<u32>,
    /// The closures' bodies kind_free, fnonce_clo or closure_rg was given a fact for, in order: what a function's lowering told
    /// the closures it makes, kept with its Blob (acg::Blob::clo_facts), as one taken from a cache, a check's record
    /// or another process is not lowered here
    pub fx_log: Vec<u32>,
}

/// What a function's lowering told a closure's body it makes (Insts::kind_free, Insts::closure_rg)
#[derive(Clone, Debug)]
pub struct CloFact {
    pub body: u32,
    pub kind_free: bool,
    pub once: bool,
    pub rg: Option<Box<CloRg>>,
}

/// Insts::closure_rg (codes: see typeck's regionck)
#[derive(Clone, Debug, Default)]
pub struct CloRg {
    /// The parameters' codes, then the result's
    pub codes: Vec<Vec<u8>>,
    /// Named lifetimes in the callback signature that come from the callee.
    pub named_external_regions: Vec<u8>,
    /// Each capture's codes (None: not followed)
    pub caps: Vec<Option<Vec<u8>>>,
    /// What the function it is in knows of those of its regions: (longer, shorter)
    pub known: Vec<(u8, u8)>,
    /// The function's named lifetimes (a `let` annotation in the closure names them)
    pub lts: Vec<(String, u8)>,
    /// The function's impl's self type and its codes (`Self { .. }` in the closure is of it)
    pub self_tree: Option<(Ty, Vec<u8>)>,
    /// The closure is an `async fn`'s body: its result is the fn's output, its placeholders the fn's (regionck)
    pub async_body: bool,
    /// Those placeholders (an `async fn`'s body): each and its region's code
    pub ph: Vec<(u32, u8)>,
}

/// Program::prim_picks: a clone of the program starts it afresh
#[derive(Default)]
pub struct PrimPicks(std::sync::Mutex<FxMap<String, FxMap<(Ty, Option<String>), Option<PrimPick>>>>);

impl Clone for PrimPicks {
    fn clone(&self) -> Self {
        PrimPicks::default()
    }
}

/// What rustc's probe takes for a method call on a receiver whose type is a number's, a char's, a bool's, a str's, a
/// slice's or an array's under references (Program::prim_probe, #360)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimPick {
    /// a fn of one of the program's traits (an impl's, or the trait's default), with the receiver's derefs and the
    /// autoref then taken
    Fn(u32, usize, Option<bool>),
    /// the type's own method (a builtin): the ordinary lowering's, which no impl of the program's takes over
    Own,
}

/// How sure the answer to a trait goal is (Program::evaluate; rustc's next solver's `Certainty`, issue #2)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Certainty {
    Yes,
    /// Neither proved nor disproved
    Maybe(MaybeCause),
    No,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MaybeCause {
    /// The goal was met again while it was being proved: `impl<T: Q> P for T` with `impl<T: P> Q for T`. rustc
    /// reports E0275 for an obligation that needs it (a program trait's goals are inductive)
    Cycle,
    /// More than 64 goals deep
    Overflow,
}

impl Certainty {
    /// Either holds: `Yes` over `Maybe` over `No`
    pub fn or(self, o: Certainty) -> Certainty {
        match (self, o) {
            (Certainty::Yes, _) | (_, Certainty::Yes) => Certainty::Yes,
            (Certainty::Maybe(c), _) | (_, Certainty::Maybe(c)) => Certainty::Maybe(c),
            _ => Certainty::No,
        }
    }

    /// Both hold: `No` over `Maybe` over `Yes`
    pub fn and(self, o: Certainty) -> Certainty {
        match (self, o) {
            (Certainty::No, _) | (_, Certainty::No) => Certainty::No,
            (Certainty::Maybe(c), _) | (_, Certainty::Maybe(c)) => Certainty::Maybe(c),
            _ => Certainty::Yes,
        }
    }

    /// Some one holds (stops at the first `Yes`)
    pub fn any(it: impl Iterator<Item = Certainty>) -> Certainty {
        let mut r = Certainty::No;
        for c in it {
            r = r.or(c);
            if r == Certainty::Yes {
                break;
            }
        }
        r
    }

    /// All hold (stops at the first `No`)
    pub fn all(it: impl Iterator<Item = Certainty>) -> Certainty {
        let mut r = Certainty::Yes;
        for c in it {
            r = r.and(c);
            if r == Certainty::No {
                break;
            }
        }
        r
    }
}

thread_local! {
    /// How sure implements_concrete's last struct or tuple impl answer was (Program::impl_applies_noted)
    static NOTED: std::cell::Cell<Option<Certainty>> = const { std::cell::Cell::new(None) };
}

impl Insts {
    pub fn new(prog: &Program) -> Insts {
        Insts {
            n_fns: prog.names.len() as u32,
            list: vec![],
            map: HashMap::default(),
            pending: vec![],
            closure_rg: HashMap::default(),
            imp_cache: HashMap::default(),
            lenient: false,
            recheck: FxSet::default(),
            recheck_static: FxSet::default(),
            recheck_env: FxSet::default(),
            record_only: FxSet::default(),
            where_bound: FxSet::default(),
            kind_free: FxSet::default(),
            fnonce_clo: FxSet::default(),
            fx_log: vec![],
        }
    }

    pub fn get(&self, id: u32) -> Option<&Inst> {
        id.checked_sub(self.n_fns)
            .and_then(|i| self.list.get(i as usize))
    }

    /// Requests an instance (makes it and pushes it on pending if absent). Trait bounds are checked here too
    pub fn request(&mut self, prog: &Program, base: u32, args: Vec<Ty>) -> R<u32> {
        if let Some(&id) = self.map.get(&(base, args.clone())) {
            return Ok(id);
        }
        let b = &prog.sigs[base as usize];
        if b.generics.len() != args.len() {
            return Err(format!(
                "`{}` takes {} type arguments",
                prog.names[base as usize],
                b.generics.len()
            ));
        }
        let gn: Vec<&str> = b.generics.iter().map(|g| g.0.as_str()).collect();
        for ((pn, bounds), &t) in b.generics.iter().zip(&args) {
            for tr in bounds {
                // (a trait's default method for an impl for a reference to a primitive (`impl Third for &&u32`) is an
                // instance whose Self is the primitive: the impl is for it there (prim_ref_only))
                if pn == "Self" && prog.prim_ref_only.contains(&(t, tr.clone())) {
                    continue;
                }
                // (the bound needs a goal that needs itself: inductive, so it does not hold. Overflow stays
                // accepted: the limit is not rustc's)
                if !prog.has_param(t) && prog.evaluate(t, tr) == Certainty::Maybe(MaybeCause::Cycle) {
                    return Err(format!("overflow evaluating the requirement `{}: {tr}` (E0275)", prog.tn(t)));
                }
                // (zustc check's last round: a type with a placeholder in it (`&G#`) may meet the bound by a where clause
                // of the generic fn the request comes from (`&'max G: Get`), which is not known here)
                if self.lenient && prog.holds_placeholder(t, 0) && !prog.is_placeholder_ty(t) {
                    // (but a reference to a placeholder whose impl's where clauses ask of the placeholder a higher-ranked
                    // bound its bounds give for some lifetime only: `&mut T: for<'a> Foo<&'a isize>` with `impl<'a, X, F>
                    // Foo<X> for &'a mut F where F: Foo<X> + Bar<X>` and `T: Bar<&'b isize>`
                    // (higher-ranked/trait-bounds/hrtb-perfect-forwarding.rs). It holds whatever the caller's
                    // parameters are, so it is reported from a placeholder instance)
                    if tr.contains('\'') && !prog.tdb.user.is_empty() && matches!(t, Ty::Ref(_, Ty::Struct(s)) if prog.structs[*s as usize].placeholder.is_some()) {
                        let lts = b.regions.as_deref().map(|r| r.lts.as_slice()).unwrap_or(&[]);
                        if let Some(goal) = prog.tdb.hr_env_lacks_via_impl(prog, t, tr, lts) {
                            let tn = goal.split(": ").nth(1).unwrap_or("").split('<').next().unwrap_or("").trim().to_string();
                            return Err(format!("implementation of `{tn}` is not general enough: the trait bound `{goal}` is not satisfied (for `{pn}`) {}", crate::traits::SOLVED_NO));
                        }
                    }
                    continue;
                }
                // (a trait of the program's: by the trait solver, so an impl's where clauses count (`impl<T: Bar> Foo
                // for T` is no `(): Foo` without `(): Bar`), and a goal that needs itself fails (E0275))
                let own = {
                    let n = tr.split('<').next().unwrap_or(tr).trim();
                    prog.tdb.user.contains(n.rsplit("::").next().unwrap_or(n))
                };
                // (the solver's `No` holds whatever the caller's type parameters are when t names no placeholder: it
                // is reported from a placeholder instance too, marked so)
                // (std's trait of a type parameter's placeholder that none of its bounds gives (`T: Copy` of `fn
                // g<T>`): it holds whatever the caller's parameters are, so it is reported from a placeholder instance)
                if prog.tdb.placeholder_lacks(prog, t, tr.trim()) {
                    return Err(format!("{} {}", crate::traits::not_held(&crate::traits::display_ty(prog, t), tr.trim()), crate::traits::SOLVED_NO));
                }
                // (an auto trait of a type parameter's placeholder: only by its bounds (Coinductive.lean's csolve, with
                // the bounds as the environment); it holds whatever the caller's parameters are, so it is reported from a
                // placeholder instance too)
                if matches!(tr.as_str(), "Send" | "Sync") && matches!(t, Ty::Struct(s) if prog.structs[s as usize].placeholder.is_some()) && prog.tdb.holds(prog, t, tr) == crate::traits::Ans::No {
                    return Err(format!("{} {}", crate::traits::not_held(&crate::traits::display_ty(prog, t), tr), crate::traits::SOLVED_NO));
                }
                // (a binding that normalizes to another type: E0271, `<W<i32> as Tr>::Assoc` is u32, not ())
                if own && tr.contains('=') && !prog.has_param(t) && !prog.names_placeholder(t, 0) {
                    if let Some((proj, got, want)) = prog.tdb.binding_mismatch(prog, t, tr, &gn, &args) {
                        if !prog.names_placeholder(want, 0) {
                            return Err(format!("type mismatch resolving `{proj} == {}`: it is `{}` {}", prog.tn(want), prog.tn(got), crate::traits::SOLVED_NO.replace("E0277", "E0271")));
                        }
                    }
                }
                // (a higher-ranked bound of a trait of the program's (`F: for<'tcx> Foo<'tcx>`) of a type parameter's
                // placeholder that has the trait by its bounds for some lifetime only (`F: Foo<'x>`): it holds whatever
                // the caller's parameters are, so it is reported from a placeholder instance)
                // (not of a closure's call: its bounds are the fn's it is in, whose lifetimes (an impl's `'de`) it does not
                // list as its own, and were asked when that fn was)
                if own
                    && tr.contains('\'')
                    && matches!(t, Ty::Struct(s) if prog.structs[s as usize].placeholder.is_some())
                    && !prog.names[base as usize].contains("::{closure#")
                {
                    let lts = b.regions.as_deref().map(|r| r.lts.as_slice()).unwrap_or(&[]);
                    if let Some(goal) = prog.tdb.hr_env_lacks(prog, t, tr, lts) {
                        return Err(format!("the trait bound `{goal}` is not satisfied (for `{pn}`) {}", crate::traits::SOLVED_NO));
                    }
                }
                // (or of a reference to one, through the impl for it whose where clauses ask that of the placeholder:
                // `&mut T: for<'a> Foo<&'a isize>` with `impl<'a, X, F> Foo<X> for &'a mut F where F: Foo<X> + Bar<X>`
                // and `T: Bar<&'b isize>`, higher-ranked/trait-bounds/hrtb-perfect-forwarding.rs)
                // (the solver's answer, asked once: the check below asks the same goal again)
                let mut held: Option<crate::traits::Ans> = None;
                if own && !prog.has_param(t) && !prog.names_placeholder(t, 0) && !args.iter().any(|&a| prog.names_placeholder(a, 0) && tr.contains('<')) {
                    let h = prog.tdb.holds_in(prog, t, tr, &gn, &args);
                    held = Some(h);
                    match h {
                        crate::traits::Ans::No => {
                            return Err(format!("the trait bound `{}: {}` is not satisfied (for `{pn}`) {}", crate::traits::display_ty(prog, t), crate::traits::display_name(&crate::traits::bound_text(tr)), crate::traits::SOLVED_NO));
                        }
                        // (the solver ran out of fuel (a long chain of blanket impls): `evaluate`'s no, which proves
                        // each goal once, decides, for a bound without arguments (it does not read lifetimes:
                        // `for<'a> Yokeable<'a>` would be a false no))
                        crate::traits::Ans::Overflow if !tr.contains('<') && prog.evaluate(t, tr) == Certainty::No => {
                            return Err(format!("the trait bound `{}: {}` is not satisfied (for `{pn}`)", crate::traits::hide_default_hasher(&prog.tn(t)), crate::traits::bound_text(tr)));
                        }
                        _ => {}
                    }
                }
                // (a trait of the program's: only the trait solver's No (its impls, a placeholder's bounds through their
                // supertraits). std's: `implements`' no, asked of the bound with the instance's types for the callee's
                // parameters (`AsRef<T>` with T = str is `AsRef<str>`) and without lifetimes (`Into<&'a str>`), but where
                // it is known to miss impls: std's blanket impls it does not model (`T: Borrow<T>`, `T: Any`), a Fn trait
                // of a reference to a closure or a type parameter (`&F: Fn()`), and std's derivable traits of `()`, whose
                // impls it does not know (the solver answers those))
                // (`Self` in the bound of an inherent impl's method, `fn contains<T: Into<Self>>(self, other: T)` (tokio's
                // Ready): the impl's type, which no parameter's name says)
                let self_tr: Option<String> = if !own && b.self_ty.is_some() && pn != "Self" && tr.contains("Self") && !gn.contains(&"Self") {
                    b.self_ty.map(|st| prog.subst(st, &args)).filter(|&st| !prog.has_param(st) && !prog.names_placeholder(st, 0)).map(|st| {
                        let (name, word) = (prog.tn(st), |c: char| c.is_alphanumeric() || c == '_');
                        let mut out = String::new();
                        let mut rest = tr.as_str();
                        while let Some(k) = rest.find("Self") {
                            let whole = !rest[..k].chars().next_back().is_some_and(word) && !rest[k + 4..].chars().next().is_some_and(word);
                            out.push_str(&rest[..k]);
                            out.push_str(if whole { &name } else { "Self" });
                            rest = &rest[k + 4..];
                        }
                        out + rest
                    })
                } else {
                    None
                };
                let tr: &String = self_tr.as_ref().unwrap_or(tr);
                let std_no = !own && !prog.has_param(t) && !prog.implements(t, tr) && {
                    let n = tr.split('<').next().unwrap_or(tr).split('(').next().unwrap_or(tr).trim();
                    let n = n.rsplit("::").next().unwrap_or(n);
                    let inst_tr = || crate::traits::instantiate_bound(prog, tr, &gn, &args);
                    let blanket = matches!(n, "Borrow" | "BorrowMut" | "Any" | "DoubleEndedIterator");
                    // (`&F` is every Fn trait F is; `&mut F` is FnMut and FnOnce when F is FnMut, never Fn of itself)
                    let fn_of_ref = match t {
                        Ty::Ref(m, Ty::Struct(s)) if prog.closure_of_struct.contains_key(&prog.base_of(*s)) || prog.structs[*s as usize].placeholder.is_some() => {
                            if m { matches!(n, "FnMut" | "FnOnce") } else { matches!(n, "Fn" | "FnMut" | "FnOnce") }
                        }
                        // (a reference to a fn item or pointer: std's `impl<F: Fn> Fn for &F` (`iter.position(&is_char)`,
                        // quick-xml), and `&mut F` is FnMut and FnOnce, not Fn)
                        Ty::Ref(m, inner @ Ty::Fn(f)) if matches!(n, "Fn" | "FnMut" | "FnOnce") => {
                            // (the whole signature where the bound's types are known: `&fn(u8) -> bool` is no `Fn(&u8) -> bool`)
                            let same = |syn: &TySyn, ty: Ty| {
                                prog.resolve_g(syn, &gn).ok().map(|p| prog.subst(p, &args)).filter(|&p| !prog.has_param(p)).is_none_or(|p| p == ty)
                            };
                            (!m || n != "Fn")
                                && prog.implements(*inner, tr)
                                && parse_fn_bound(tr).is_none_or(|(_, ps, ret)| ps.iter().zip(&f.params).all(|(p, &ty)| same(p, ty)) && same(&ret, f.ret))
                        }
                        // Forward a closure over nested reborrows when its signature matches the bound's
                        // explicitly borrowed arguments. The ordinary closure check still handles inferred arguments.
                        Ty::Ref(_, Ty::Ref(..)) if matches!(n, "Fn" | "FnMut" | "FnOnce") => {
                            (|| {
                                let mut inner = t;
                                let mut need = n;
                                while let Ty::Ref(mutable, next) = inner {
                                    if mutable && need == "Fn" {
                                        return None;
                                    }
                                    need = if mutable { "FnMut" } else { "Fn" };
                                    inner = *next;
                                }
                                let Ty::Struct(s) = inner else { return None };
                                let cid = *prog.closure_of_struct.get(&prog.base_of(s))?;
                                if self.fnonce_clo.contains(&cid) || need == "Fn" && prog.closures[&cid].mutated.contains(&true) {
                                    return None;
                                }
                                let (_, params, ret) = parse_fn_bound(tr)?;
                                if !params.iter().any(|p| matches!(p, TySyn::Ref(..))) {
                                    return None;
                                }
                                let sig = &prog.sigs[cid as usize];
                                let closure_args = &prog.structs[s as usize].args;
                                let matches = |syn: &TySyn, ty| {
                                    prog.resolve_g(syn, &gn).is_ok_and(|p| prog.subst(p, &args) == prog.subst(ty, closure_args))
                                };
                                Some(sig.params.len() == params.len() + 1
                                    && params.iter().zip(&sig.params[1..]).all(|(p, &ty)| matches(p, ty))
                                    && matches(&ret, sig.ret))
                            })().unwrap_or(false)
                        }
                        _ => false,
                    };
                    let unit_known = t == Ty::Unit && crate::traits::unit_judged(n);
                    // (never more than `implements`' own no on the bound as written: the instantiated bound is only a
                    // second opinion that can take a no back)
                    let r = !blanket && !fn_of_ref && !unit_known && inst_tr().as_deref().is_none_or(|b| b == tr || !prog.implements(t, b));
                    r
                };
                if std_no || ((own || t == Ty::Unit) && !prog.has_param(t) && held.unwrap_or_else(|| prog.tdb.holds_in(prog, t, tr, &gn, &args)) == crate::traits::Ans::No) {
                    return Err(format!(
                        "the trait bound `{}: {}` is not satisfied (for `{pn}`)",
                        // (without zustc's mark of std's types: `String`, not `__u_String`)
                        crate::traits::hide_default_hasher(&prog.tn(t).replace("__u_", "")),
                        crate::traits::bound_text(tr)
                    ));
                }
                // (the bound's bindings, `T: Trait<AssociatedType = u32>`: normalizes-to goals, issue #2. Of the
                // program's fns only: the prelude's bindings are hints for inference, not std's bounds (`sum<S>` asks
                // `Self: Iterator<Item = S>` where std asks `S: Sum<Self::Item>`)
                let own = prog.item_of.get(base as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from);
                let names: Vec<&str> = b.generics.iter().map(|g| g.0.as_str()).collect();
                if let Some((proj, want, got)) = own.then(|| prog.binding_mismatch(t, tr, &names, &args)).flatten() {
                    return Err(format!("type mismatch resolving `{proj} == {}`: it is `{}` (E0271)", prog.tn(want), prog.tn(got)));
                }
                // (a trait object for the bound: its bindings against its trait's bounds on them)
                if let Some((proj, want, got)) = own.then(|| prog.dyn_assoc_binding_mismatch(t, tr)).flatten() {
                    return Err(format!("type mismatch resolving `{proj} == {}`: it is `{}` (E0271)", prog.tn(want), prog.tn(got)));
                }
            }
        }
        if let Some(e) = prog.fn_pred_error(base, &args) {
            return Err(e);
        }
        let names: Vec<String> = args.iter().map(|&t| prog.tn(t)).collect();
        let impl_of = if b.trait_of.is_some() {
            match args[0] {
                Ty::Struct(sid) => Some(sid),
                _ => None,
            }
        } else {
            match b.self_ty.map(|t| prog.subst(t, &args)) {
                Some(Ty::Struct(sid)) => Some(sid),
                _ => b.impl_of,
            }
        };
        let sig = FnSig {
            params: b.params.iter().map(|&t| prog.subst(t, &args)).collect(),
            ret: prog.subst(b.ret, &args),
            symbol: format!("{}<{}>", b.symbol, names.join(",")),
            is_extern: false,
            extern_rust: false,
            variadic: false,
            is_main: false,
            impl_of,
            has_self: b.has_self,
            generics: vec![],
            trait_of: None,
            has_body: true,
            impl_trait: None,
            // Self: a trait default method's first type argument, or an impl method's self type with the type arguments
            self_ty: if b.trait_of.is_some() {
                Some(args[0])
            } else {
                b.self_ty.map(|t| prog.subst(t, &args))
            },
            export: false,
            panic_handler: false,
            ret_from: b.ret_from,
            is_unsafe: b.is_unsafe,
            is_const: b.is_const,
            // (of the generic signature: its slots leave out the type parameters' own)
            regions: b.regions.clone(),
        };
        // (a generic fn returning `impl Trait`: the type of this instance's body)
        let mut sig = sig;
        if let Some(body) = prog.opaque_generic.get(&base) {
            let env = TyEnv {
                self_sid: sig.impl_of,
                params: b.generics.iter().map(|g| g.0.clone()).zip(args.iter().copied()).collect(),
                self_ty: sig.self_ty,
            };
            let (written, nested) = match body.3.as_ref() {
                Some(ty @ crate::parse::Ty::Impl(_)) => (Some(ty), None),
                nested => (None, nested.and_then(|ty| prog.opaque_decl(ty, &env))),
            };
            let r = crate::ast_infer::infer_opaque_return(prog, (body.2, &body.0, written), &body.1, &sig, &env, nested, base);
            match r.filter(|&t| !prog.has_param(t)) {
                Some(t) => sig.ret = t,
                None => return Err(format!("cannot infer the `impl Trait` return type of `{}`", prog.names[base as usize])),
            }
        }
        let id = self.n_fns + self.list.len() as u32;
        self.list.push(Inst {
            base,
            args: args.clone(),
            sig,
            fnptr: false,
            once: false,
        });
        self.map.insert((base, args), id);
        self.pending.push(id);
        Ok(id)
    }

    pub fn request_once(&mut self, prog: &Program, target: u32) -> u32 {
        let base = self.body_of(target);
        let args = self.get(target).map_or_else(Vec::new, |i| i.args.clone());
        let mut key = args.clone();
        key.push(Ty::Param(FNONCE_MARK));
        if let Some(&id) = self.map.get(&(base, key.clone())) { return id; }
        let mut sig = self.sig(prog, target).clone();
        sig.symbol.push_str("#once");
        let id = self.n_fns + self.list.len() as u32;
        self.list.push(Inst { base, args, sig, fnptr: false, once: true });
        self.map.insert((base, key), id);
        self.pending.push(id);
        id
    }

    /// The fn-pointer instance of a closure with no captures: its signature without the environment parameter
    pub fn request_fnptr(&mut self, prog: &Program, base: u32, args: Vec<Ty>) -> R<u32> {
        let mut key = args.clone();
        key.push(Ty::Param(FNPTR_MARK));
        if let Some(&id) = self.map.get(&(base, key.clone())) {
            return Ok(id);
        }
        let id0 = self.request(prog, base, args.clone())?;
        let mut sig = self.sig(prog, id0).clone();
        if !sig.params.is_empty() {
            sig.params.remove(0);
        }
        sig.has_self = false;
        sig.symbol = format!("{}#fnptr", sig.symbol);
        let id = self.n_fns + self.list.len() as u32;
        self.list.push(Inst { base, args, sig, fnptr: true, once: false });
        self.map.insert((base, key), id);
        self.pending.push(id);
        Ok(id)
    }

    /// The signature of fn (or instance) id
    pub fn sig<'a>(&'a self, prog: &'a Program, id: u32) -> &'a FnSig {
        match self.get(id) {
            Some(i) => &i.sig,
            None => &prog.sigs[id as usize],
        }
    }

    /// The id of the fn holding the body (for an instance, its generic base fn)
    /// The facts a lowering told closures' bodies (from fx_log: those logged from `from` on)
    pub fn facts_since(&self, from: usize) -> Vec<CloFact> {
        let mut out: Vec<CloFact> = vec![];
        for &b in &self.fx_log[from.min(self.fx_log.len())..] {
            if !out.iter().any(|f| f.body == b) {
                out.extend(self.facts_of(b));
            }
        }
        out
    }

    /// A closure's body's facts
    pub fn facts_of(&self, b: u32) -> Vec<CloFact> {
        vec![CloFact { body: b, kind_free: self.kind_free.contains(&b), once: self.fnonce_clo.contains(&b), rg: self.closure_rg.get(&b).cloned() }]
    }

    /// Facts of a lowering not made here (a Blob's): as it would have set them
    pub fn give_facts(&mut self, fs: &[CloFact]) {
        for f in fs {
            if f.kind_free {
                self.kind_free.insert(f.body);
            }
            if f.once {
                self.fnonce_clo.insert(f.body);
            }
            if let Some(rg) = &f.rg {
                self.closure_rg.insert(f.body, rg.clone());
            }
        }
    }

    pub fn body_of(&self, id: u32) -> u32 {
        self.get(id).map(|i| i.base).unwrap_or(id)
    }

    /// The type environment for type-checking the body
    pub fn env(&self, prog: &Program, id: u32) -> TyEnv {
        match self.get(id) {
            Some(i) => {
                let b = &prog.sigs[i.base as usize];
                let params: Vec<(String, Ty)> = b.generics.iter().map(|g| g.0.clone()).zip(i.args.iter().copied()).collect();
                // (a closure in a trait's default method: no impl of its own, the trait's `Self` one of its parameters, so
                // `Self::from_str(src)` in it names the type the instance gives Self, as in the method's own body)
                let self_arg = || prog.closures.contains_key(&i.base).then(|| params.iter().find(|(n, _)| n == "Self").map(|p| p.1)).flatten();
                let (self_sid, self_ty) = match (i.sig.impl_of, self_arg()) {
                    (None, Some(t @ Ty::Struct(s))) => (Some(s), i.sig.self_ty.or(Some(t))),
                    (None, Some(t)) if !prog.has_param(t) => (None, i.sig.self_ty.or(Some(t))),
                    _ => (i.sig.impl_of, i.sig.self_ty),
                };
                TyEnv { self_sid, params, self_ty }
            }
            None => {
                let s = &prog.sigs[id as usize];
                TyEnv {
                    self_sid: s.impl_of,
                    params: vec![],
                    self_ty: s.self_ty.filter(|t| !prog.has_param(*t)),
                }
            }
        }
    }
}


/// Whether rebase_aliased may change sm: it names an alias of the map where rebase_aliased looks (or more: the
/// type parameters it leaves alone are not looked at)
fn names_aliased(sm: &Summary, map: &FxMap<String, String>) -> bool {
    let named = |n: &Option<String>| n.as_ref().is_some_and(|n| map.contains_key(n.as_str()));
    named(&sm.impl_self)
        || sm.fns.iter().any(|(_, s)| named(&s.impl_of))
        || sm.closures.iter().any(|c| named(&c.sig.impl_of))
        || sm.consts.iter().any(|c| c.0.split_once("::").is_some_and(|(a, _)| map.contains_key(a)))
}

/// sm with the items of `impl Alias { .. }` moved to the aliased type (`Alias::f` -> `Foo::f`)
fn rebase_aliased(sm: &mut Summary, map: &FxMap<String, String>) {
    let re = |n: &mut String| {
        if let Some((a, rest)) = n.split_once("::") {
            if let Some(b) = map.get(a) {
                *n = format!("{b}::{rest}");
            }
        }
    };
    // (not a type parameter of the same name: `impl<T> Tr for T` beside `type T = S;`)
    if let Some(n) = &mut sm.impl_self {
        if let Some(b) = map.get(n.as_str()).filter(|_| !sm.impl_generics.iter().any(|g| g.0 == *n)) {
            *n = b.clone();
        }
    }
    for (n, s) in &mut sm.fns {
        if let Some(o) = &mut s.impl_of {
            if let Some(b) = map.get(o.as_str()).filter(|_| !s.generics.iter().any(|g| g.0 == *o)) {
                *o = b.clone();
                re(n);
            }
        }
    }
    for c in &mut sm.closures {
        if let Some(o) = &mut c.sig.impl_of {
            if let Some(b) = map.get(o.as_str()) {
                *o = b.clone();
            }
        }
    }
    for c in &mut sm.consts {
        re(&mut c.0);
    }
}

/// The dispatch owner and reference levels hidden by an alias in a trait impl.
struct ReferenceImplAlias {
    written_owner: String,
    owner: String,
    self_ty: TySyn,
    added_refs: usize,
    blanket: bool,
}

impl ReferenceImplAlias {
    fn rebase_member(&self, summary: &mut Summary) {
        let prefix = "__ref_".repeat(self.added_refs);
        let old_symbol_prefix = format!("_x{}.", self.written_owner);
        let symbol_prefix = format!("{old_symbol_prefix}{}.", self.owner);
        let rebase_symbol = |sig: &mut SigSyn| {
            if !sig.export && let Some(suffix) = sig.symbol.strip_prefix(&old_symbol_prefix) {
                sig.symbol = format!("{symbol_prefix}{suffix}");
            }
        };
        for (name, sig) in &mut summary.fns {
            if sig.impl_of.as_deref() != Some(self.written_owner.as_str()) {
                continue;
            }
            sig.impl_of = Some(self.owner.clone());
            // One generic alias may name references to several different dispatch owners.
            rebase_symbol(sig);
            if let Some(member) = self.member_name(name) {
                let refs = if member.starts_with('<') { "" } else { &prefix };
                if self.blanket {
                    let method = member.rsplit("::").next().unwrap_or(member);
                    summary.ref_impl_fns.push(method.to_string());
                    // The syntax summary could not inspect this as a forwarding reference impl.
                    if sig.has_self {
                        summary.ref_impl_bad.push(method.to_string());
                    }
                }
                *name = format!("{}::{refs}{member}", self.owner);
            }
        }
        for closure in &mut summary.closures {
            rebase_symbol(&mut closure.sig);
            if closure.sig.impl_of.as_deref() == Some(self.written_owner.as_str()) {
                closure.sig.impl_of = Some(self.owner.clone());
            }
        }
        for (name, ..) in &mut summary.consts {
            if let Some(member) = self.member_name(name) {
                *name = format!("{}::{member}", self.owner);
            }
        }
    }

    fn member_name<'a>(&self, name: &'a str) -> Option<&'a str> {
        name.strip_prefix(&self.written_owner)?.strip_prefix("::")
    }
}


thread_local! {
    /// The item whose body is being compiled, for blanket_method's choice by the traits in scope there
    static SCOPE_ITEM: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Program::scope_guard's: the item before it is put back when this is dropped
pub struct ScopeGuard(Option<u32>);
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        SCOPE_ITEM.with(|c| c.set(self.0));
    }
}

impl Program {
    /// A blanket impl's method of this name: the first stays `blanket`'s; a second one puts both in blanket_all
    fn add_blanket(&mut self, m: String, id: u32) {
        match self.blanket.get(&m) {
            None => {
                self.blanket.insert(m, id);
            }
            Some(&first) if first != id => {
                let all = self.blanket_all.entry(m).or_insert_with(|| vec![first]);
                if !all.contains(&id) {
                    all.push(id);
                }
            }
            Some(_) => {}
        }
    }

    /// While the result lives, blanket_method goes by the traits in scope at the item of the fn `body` (a closure's is
    /// its fn's). None when no blanket method's name is given twice, where nothing depends on it
    pub fn scope_guard(&self, body: u32) -> Option<ScopeGuard> {
        if self.blanket_all.is_empty() || (self.trait_scopes.is_empty() && self.item_crate.is_empty()) {
            return None;
        }
        let mut b = body;
        while let Some(cd) = self.closures.get(&b) {
            b = cd.parent;
        }
        let ii = self.item_of.get(b as usize).copied().flatten();
        Some(ScopeGuard(SCOPE_ITEM.with(|c| c.replace(ii))))
    }

    /// The blanket impl's method of this name: where traits of two modules each give one, the one whose trait is in
    /// scope at the item being compiled (set_scope_item), else the first
    pub fn blanket_method(&self, name: &str) -> Option<u32> {
        let first = self.blanket.get(name).copied()?;
        if self.blanket_all.is_empty() {
            return Some(first);
        }
        let Some(all) = self.blanket_all.get(name) else { return Some(first) };
        let Some(ii) = SCOPE_ITEM.with(|c| c.get()) else { return Some(first) };
        if let Some(vis) = self.traits_at_item(ii)
            && let Some(id) = all.iter().copied().find(|&id| {
                let sig = &self.sigs[id as usize];
                sig.impl_trait.as_deref().or(sig.trait_of.as_deref()).and_then(|tr| tr.split('<').next()).is_some_and(|tr| vis.iter().any(|v| v == tr))
            })
        {
            return Some(id);
        }
        // (with dependency crates: the trait of the calling item's crate, as a `pub(crate)` extension trait is seen
        // only in its own)
        let crate_of = |ii: u32| self.item_crate.get(ii as usize).copied().filter(|&c| c != u32::MAX);
        let Some(c) = crate_of(ii) else { return Some(first) };
        all.iter()
            .copied()
            .find(|&id| self.item_of.get(id as usize).copied().flatten().and_then(crate_of) == Some(c))
            .or(Some(first))
    }

    pub fn fmt_imports_at(&self, position: (u32, u32)) -> u8 {
        self.fmt_scopes.iter().rev().find_map(|&(lo, hi, bits)| {
            (lo <= position && position <= hi).then_some(self.fmt_imports & !3 | bits)
        }).unwrap_or(self.fmt_imports)
    }

    pub fn denies_future_collision_at(&self, position: (u32, u32)) -> bool {
        let mut deny = false;
        for &(start, end, level) in &self.future_collision_lints {
            if start <= position && position < end {
                deny = level != 0;
                if level == 2 {
                    break;
                }
            }
        }
        deny && self.future_imports.iter().rev().find(|&&(start, end, _)| start <= position && position < end)
            .is_none_or(|&(_, _, imports)| imports == 0)
    }

    /// trait_scopes at item ii: the traits of a colliding name in scope there (the innermost scope around its source
    /// line). None when no trait name collides
    pub fn traits_at_item(&self, ii: u32) -> Option<&[String]> {
        if self.trait_scopes.is_empty() {
            return None;
        }
        let line = *self.item_lines.get(ii as usize)?;
        self.trait_scopes
            .iter()
            .filter(|(lo, hi, _)| *lo <= line && line <= *hi)
            .min_by_key(|(lo, hi, _)| hi - lo)
            .map(|(_, _, v)| v.as_slice())
    }
}

/// `from` (a type name) as `to` everywhere in t
fn rename_tysyn(t: &mut TySyn, from: &str, to: &str) {
    match t {
        TySyn::Named(n) if n == from => *n = to.to_string(),
        TySyn::App(n, args) => {
            if n == from {
                *n = to.to_string();
            }
            for a in args {
                rename_tysyn(a, from, to);
            }
        }
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) | TySyn::Assoc(i, _) => rename_tysyn(i, from, to),
        TySyn::Tuple(v) | TySyn::FnPtr(v) => {
            for a in v {
                rename_tysyn(a, from, to);
            }
        }
        _ => {}
    }
}

/// `Self` inside a struct / enum definition
pub fn self_of(name: &str, generics: &[String]) -> TySyn {
    if generics.is_empty() {
        TySyn::Named(name.to_string())
    } else {
        TySyn::App(
            name.to_string(),
            generics.iter().map(|g| TySyn::Named(g.clone())).collect(),
        )
    }
}

/// arithmetic operator traits of integers and floats (core implements them)
const NUM_OPS: &[&str] = &["Add", "Sub", "Mul", "Div", "Rem", "Neg", "AddAssign", "SubAssign", "MulAssign", "DivAssign", "RemAssign", "Sum", "Product"];
/// The type arguments written between a path's `<` and `>` (inner), split at the commas outside brackets, its
/// lifetimes and associated type bindings left out: `&'a isize, u8, Item = u8` gives `&'a isize` and `u8`
pub fn written_type_args(inner: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut st, mut prev) = (vec![], 0i32, 0usize, b' ');
    for (k, &c) in inner.as_bytes().iter().enumerate() {
        match c {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' if prev != b'-' => depth -= 1,
            b')' | b']' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&inner[st..k]);
                st = k + 1;
            }
            _ => {}
        }
        prev = c;
    }
    parts.push(&inner[st..]);
    parts.into_iter().map(str::trim).filter(|a| !a.is_empty() && !a.starts_with('\'') && !a.contains('=')).collect()
}

/// The lifetime arguments a bound writes on its trait, in order: `Foo<'a, u8, 'static>` gives `'a` and `'static`
pub fn written_lifetimes(bound: &str) -> Vec<&str> {
    let Some(inner) = bound.split_once('<').and_then(|(_, r)| r.trim_end().strip_suffix('>')) else { return vec![] };
    let (mut parts, mut depth, mut st, mut prev) = (vec![], 0i32, 0usize, b' ');
    for (k, &c) in inner.as_bytes().iter().enumerate() {
        match c {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' if prev != b'-' => depth -= 1,
            b')' | b']' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&inner[st..k]);
                st = k + 1;
            }
            _ => {}
        }
        prev = c;
    }
    parts.push(&inner[st..]);
    parts.into_iter().map(str::trim).filter(|a| a.starts_with('\'')).collect()
}

/// bit operator traits of integers
const INT_OPS: &[&str] = &["BitAnd", "BitOr", "BitXor", "Shl", "Shr", "Not", "BitAndAssign", "BitOrAssign", "BitXorAssign", "ShlAssign", "ShrAssign"];

/// The prelude's types that std gives Clone and the prelude leaves to the code generator's field-by-field clone
/// (implements_std): collections over a Vec or a HashMap, ranges, cells and the iterators that hold only their source
fn fieldwise_clone(name: &str) -> bool {
    matches!(
        name,
        "BTreeMap" | "BTreeSet" | "HashSet" | "BinaryHeap" | "Range" | "RangeInclusive" | "RangeFrom" | "RangeTo" | "RangeToInclusive" | "Cell" | "Poll" | "__FmtError"
            | "BtIter" | "HmIter" | "Windows" | "Chunks" | "Rev" | "Skip" | "Take" | "Enumerate" | "Zip" | "Chain" | "StepBy" | "Cloned" | "Copied" | "Map" | "Filter"
            | "FilterMap" | "TakeWhile" | "SkipWhile" | "Fuse" | "Cycle" | "Peekable" | "__IterRepeat" | "__IterOnce"
    )
}

impl Program {
    /// The type an alias names, as an impl's self type: `type A = Foo<'static>` -> `Foo`, `type T = u32` -> `u32`
    fn alias_base(&self, n: &str) -> Option<String> {
        let mut t = &self.aliases.get(n)?.1;
        for _ in 0..8 {
            match t {
                TySyn::Named(s) | TySyn::App(s, _) => match self.aliases.get(s) {
                    Some(a) => t = &a.1,
                    None => return Some(s.clone()),
                },
                TySyn::Prim(Ty::Unit) => return Some("#tuple0".into()),
                TySyn::Tuple(v) => return Some(format!("#tuple{}", v.len())),
                TySyn::Prim(pt) => return Some(format!("{pt:?}").to_lowercase()),
                TySyn::Str => return Some("str".into()),
                _ => return None,
            }
        }
        None
    }

    /// Expand aliases along the reference chain. Leave the layout of the original signature's region slots intact.
    fn expand_impl_reference(&self, ty: &TySyn, generics: &[(String, Vec<String>)], fuel: u8) -> Option<TySyn> {
        if fuel == 0 {
            return None;
        }
        let (name, args) = match ty {
            TySyn::Ref(mutable, inner) => {
                let inner = self.expand_impl_reference(inner, generics, fuel - 1)?;
                return Some(TySyn::Ref(*mutable, Box::new(inner)));
            }
            TySyn::Named(name) if !generics.iter().any(|g| g.0 == *name) => (name, &[][..]),
            TySyn::App(name, args) => (name, args.as_slice()),
            _ => return Some(ty.clone()),
        };
        let Some((parameters, body)) = self.aliases.get(name) else { return Some(ty.clone()) };
        let args = if args.len() < parameters.len() {
            let defaults = self.alias_defaults.get(name)?;
            let mut filled = args.to_vec();
            for default in defaults.get(args.len()..parameters.len())? {
                filled.push(subst_tysyn(default.as_ref()?, &parameters[..filled.len()], &filled));
            }
            filled
        } else if args.len() == parameters.len() {
            args.to_vec()
        } else {
            return None;
        };
        self.expand_impl_reference(&subst_tysyn(body, parameters, &args), generics, fuel - 1)
    }

    fn reference_impl_alias(&self, summary: &Summary, written_owner: &str) -> Option<ReferenceImplAlias> {
        summary.impl_trait.as_ref()?;
        let written = summary.impl_self_ty.as_ref()?;
        fn peel(mut ty: &TySyn) -> (usize, &TySyn) {
            let mut depth = 0;
            while let TySyn::Ref(_, inner) = ty {
                ty = inner;
                depth += 1;
            }
            (depth, ty)
        }
        let self_ty = self.expand_impl_reference(written, &summary.impl_generics, 32)?;
        let (depth, base) = peel(&self_ty);
        let added_refs = depth.checked_sub(peel(written).0).filter(|&n| n != 0)?;
        let owner = match base {
            TySyn::App(n, args) if n == "Cow" && matches!(args.as_slice(), [TySyn::Str]) => "__CowStr".to_string(),
            TySyn::Named(n) | TySyn::App(n, _) => n.clone(),
            TySyn::Prim(Ty::Unit) => "#tuple0".to_string(),
            TySyn::Prim(ty) => format!("{ty:?}").to_lowercase(),
            TySyn::Tuple(parts) => format!("#tuple{}", parts.len()),
            TySyn::Str => "str".to_string(),
            TySyn::Array(..) => "__array".to_string(),
            TySyn::Slice(_) => "__slice".to_string(),
            TySyn::Ptr(..) => "__ptr".to_string(),
            TySyn::FnPtr(_) => "__fnptr".to_string(),
            TySyn::Dyn(bound) => format!("__dyn_{}", bound.split(['<', '+']).next()?.trim()),
            _ => return None,
        };
        let blanket = depth == 1 && summary.impl_generics.iter().any(|g| g.0 == owner);
        Some(ReferenceImplAlias { written_owner: written_owner.to_string(), owner, self_ty, added_refs, blanket })
    }

    pub fn build(items: &[SrcItem], sums: &mut [Summary]) -> R<Program> {
        Program::build_with(items, sums, true, items.len())
    }

    /// need_main: false means a library (no main needed)
    /// `user`: how many of the items are the program's (the rest are the prelude's)
    pub fn build_with(items: &[SrcItem], sums: &mut [Summary], need_main: bool, user: usize) -> R<Program> {
        Program::build_with_edition(items, sums, need_main, user, 2021, false)
    }

    /// build_with in an edition: the types of the signatures and the fields are resolved in it (a trait's name behind
    /// a pointer is its trait object before 2021, bare_dyn)
    /// (deny_bare: the `bare_trait_objects` lint is denied, so such an object is an error)
    /// (sums: the build rewrites a few of them for itself (`impl Alias`, closures of one name) and puts them back
    /// before it returns, so the caller's are as they were; only those are copied)
    pub fn build_with_edition(items: &[SrcItem], sums: &mut [Summary], need_main: bool, user: usize, edition: u16, deny_bare: bool) -> R<Program> {
        Self::build_with_item_editions(items, sums, need_main, user, edition, (deny_bare, false), vec![])
    }

    /// Like build_with_edition, with per-item editions and lint settings needed during layout.
    pub fn build_with_item_editions(items: &[SrcItem], sums: &mut [Summary], need_main: bool, user: usize, edition: u16, lints: (bool, bool), item_editions: Vec<u16>) -> R<Program> {
        let mut saved: Vec<(usize, Summary)> = vec![];
        let r = Program::build_in(items, sums, &mut saved, need_main, user, edition, lints, item_editions);
        // (the last saved first: a summary saved twice gets the first copy, the one from before the build)
        for (i, sm) in saved.into_iter().rev() {
            sums[i] = sm;
        }
        r
    }

    /// build_with_edition, saving each summary it rewrites in `saved` (its index, the summary before) first
    fn build_in(items: &[SrcItem], sums_mut: &mut [Summary], saved: &mut Vec<(usize, Summary)>, need_main: bool, user: usize, edition: u16, (deny_bare, allow_overflowing_literals): (bool, bool), item_editions: Vec<u16>) -> R<Program> {
        let mixed_editions = !item_editions.is_empty();
        let sums: &[Summary] = &*sums_mut;
        let native_main = need_main && !sums.iter().any(|s| s.fns.iter().any(|(n, _)| n == TEST_ENTRY));
        // (the crate's `main`, summed up as an ordinary function because it cannot be the entry (ast_summary): an error
        //  when it would be, so not under `--test`. First, as it was when the summary reported it)
        if native_main {
            for (i, s) in sums[..user.min(sums.len())].iter().enumerate() {
                if let Some((_, sig)) = s.fns.iter().find(|(n, sig)| {
                    if n != "main" || sig.is_main || sig.export || sig.is_extern || !sig.symbol.starts_with("_xmain") {
                        return false;
                    }
                    let alias = matches!(&sig.ret, TySyn::Named(name) | TySyn::App(name, _)
                        if sums.iter().any(|summary| summary.aliases.iter().any(|(alias, _, _)| alias == name)));
                    let lifetime_params = sig.regions.as_ref().is_some_and(|regions| !regions.lts.is_empty());
                    !alias || !sig.params.is_empty() || !sig.generics.is_empty() || lifetime_params || sig.symbol.ends_with(".async")
                }) {
                    let msg = if sig.symbol.ends_with(".async") {
                        "`main` function is not allowed to be `async` (E0752)"
                    } else if !sig.generics.is_empty() || sig.regions.as_ref().is_some_and(|regions| !regions.lts.is_empty()) {
                        "`main` cannot be generic"
                    } else {
                        "`main` must be `fn main()`"
                    };
                    return Err(format!("{}:1: {msg}", items.get(i).map_or(1, |it| it.line)));
                }
            }
        }
        let mut p = Program {
            names: vec![],
            index: FxMap::default(),
            path_strip_prefix: None,
            path_to_owned: None,
            track_path_values: false,
            sigs: vec![],
            item_of: vec![],
            structs: AdtTable::new(),
            struct_index: FxMap::default(),
            variant_names: FxMap::default(),
            variant_shadowed: vec![],
            opaque: vec![],
            prelude_from: u32::MAX,
            std_items_from: user as u32,
            unwind_safe: None,
            assoc_param_fn_bounds: FxMap::default(),
            assoc_iter_item_bounds: FxMap::default(),
            fn_preds: FxMap::default(),
            static_blankets: FxMap::default(),
            hr_outlives: FxMap::default(),
            assoc_index: std::sync::OnceLock::new(),
            ref_preds: std::sync::OnceLock::new(),
            self_static_any: std::sync::OnceLock::new(),
            normalized: Default::default(),
            overflow_checks: false,
            trait_supers: FxMap::default(),
            trait_marker_supers: FxMap::default(),
            trait_lt_supers: FxMap::default(),
            trait_super_args: FxMap::default(),
            trait_super_binds: FxMap::default(),
            impl_fn_targs: FxMap::default(),
            trait_self_outlives: FxMap::default(),
            trait_object_defaults: FxMap::default(),
            any_immutable_static: false,
            static_copy: FxSet::default(),
            static_self_consts: FxMap::default(),
            const_regions: FxMap::default(),
            blanket_consts: FxMap::default(),
            assoc_regions: FxMap::default(),
            assoc_items: Vec::new(),
            early_syn: FxMap::default(),
            const_generics: FxMap::default(),
            alias_fixed_lt: false,
            alias_lts: FxMap::default(),
            alias_rcodes: FxMap::default(),
            trait_ngen: FxMap::default(),
            trait_params: FxMap::default(),
            trait_type_defaults: FxMap::default(),
            impl_targs: FxMap::default(),
            impl_targ_bounds: FxMap::default(),
            impl_targs_lts: HashSet::default(),
            ref_impls: Default::default(),
            ref_impl_pats: vec![],
            slice_impl_pats: vec![],
            dyn_impls: FxSet::default(),
            dyn_impls_exact: FxSet::default(),
            dyn_impls_lt: FxSet::default(),
            fnptr_impls: Default::default(),
            deny_unreachable: false,
            variant_binding_levels: vec![],
            variant_binding_key: 0,
            deny_must_use: false,
            edition,
            target: crate::target::Target::default(),
            item_editions,
            alias_editions: FxMap::default(),
            deny_bare_trait: deny_bare,
            path_lts: false,
            deny_unused_alloc: false,
            deny_unused_mut: false,
            allow_overflowing_literals,
            use_prefixes: Vec::new(),
            use_leaves: Vec::new(),
            imported_variants: vec![],
            fn_traits: false,
            const_trait_impl: false,
            const_for: false,
            const_try: false,
            allow_implicit_autorefs: false,
            deny_trivial_casts: (false, false),
            deny_late_bound_args: false,
            deny_deprecated_safe: false,
            deny_future_prelude_collision: false,
            future_collision_lints: vec![],
            future_imports: vec![],
            must_use_fns: vec![],
            prim_mut_methods: HashSet::default(),
            primitive_binary_operators: Vec::new(),
            opt: false,
            blanket: FxMap::default(),
            blanket_all: FxMap::default(),
            item_crate: vec![],
            blanket_bounds: FxMap::default(),
            blanket_selfs: Default::default(),
            blanket_traits: Default::default(),
            ref_dispatch: FxMap::default(),
            num_trait_methods: FxSet::default(),
            bound_inherent_methods: FxSet::default(),
            clone_gen: FxSet::default(),
            self_consts: FxSet::default(),
            ref_impls_of: FxMap::default(),
            user_methods: Default::default(),
            deref_types: Default::default(),
            assoc_bound_traits: Default::default(),
            prim_picks: Default::default(),
            unions: Default::default(),
            unit_structs: Default::default(),
            reprs: Default::default(),
            packed: Default::default(),
            min_align: Default::default(),
            repr_c: Default::default(),
            const_fns: Default::default(),
            const_generic_fns: Default::default(),
            const_fn_tys: Default::default(),
            const_fn_specializations: Default::default(),
            const_constructors: Default::default(),
            overloads: Default::default(),
            self_ty_groups: FxSet::default(),
            fn_targs: FxMap::default(),
            trait_scopes: vec![],
            unit_traits: vec![],
            item_lines: vec![],
            by_last: FxMap::default(),
            ref_groups: vec![],
            traits: FxMap::default(),
            impls: HashSet::default(),
            panic_handler: None,
            panic_source: None,
            consts: vec![],
            anonymous_consts: vec![],
            const_index: FxMap::default(),
            derived_peq: FxSet::default(),
            derived: FxMap::default(),
            const_param_tys: FxMap::default(),
            struct_defaults: FxMap::default(),
            alias_defaults: FxMap::default(),
            alias_const_param_tys: FxMap::default(),
            copy_params: FxMap::default(),
            adt_trait_bounds: FxMap::default(),
            unsized_params: FxMap::default(),
            fn_sized_gens: FxMap::default(),
            fn_unsized_gens: FxMap::default(),
            fn_maybe_unsized: FxMap::default(),
            tail_syn: FxMap::default(),
            nongeneric_struct_ids: Vec::new(),
            has_mods: false,
            field_priv: None,
            trait_clone_fns: false,
            multi_trait_methods: FxSet::default(),
            multi_blanket_methods: FxSet::default(),
            ambiguous_methods: FxMap::default(),
            unbounded_blankets: FxSet::default(),
            use_names: FxSet::default(),
            std_fn_imports: vec![],
            fmt_imports: 0,
            fmt_scopes: vec![],
            op_assign_imports: 0,
            borrow_imported: false,
            impl_selfs: FxMap::default(),
            user_traits: FxSet::default(),
            targ_traits: FxSet::default(),
            targ_traits_key: 0,
            tdb: Default::default(),
            trait_decls: FxSet::default(),
            lower_consts: false,
            const_by_last: FxMap::default(),
            const_group: FxMap::default(),
            const_groups: vec![],
            const_impls: FxMap::default(),
            prim_impls: HashSet::default(),
            prim_ref_only: HashSet::default(),
            ref_slice_traits: HashSet::default(),
            slice_impls: vec![],
            closures: FxMap::default(),
            closure_by: FxMap::default(),
            closure_of_struct: FxMap::default(),
            inst_keys: Default::default(),
            drop_impls: Default::default(),
            deref_to_seq: Default::default(),
            deref_mut_of: Default::default(),
            has_drop: false,
            track_caller: Default::default(),
            assocs: vec![],
            assoc_bounds: Default::default(),
            opaque_generic: Default::default(),
            opaque_binds: Default::default(),
            opaque_return_bounds: Default::default(),
            opaque_static: Default::default(),
            fn_where_hr: Default::default(),
            peq: vec![],
            aliases: FxMap::default(),
            pord: vec![],
            struct_item: vec![],
            adt_regions: FxMap::default(),
        };
        // 0. Type aliases (before the types of struct fields)
        // (a struct / enum of the same name wins: the user's `struct Path` over the prelude's `type Path = str`)
        let adt_names: HashSet<&str> = sums
            .iter()
            .flat_map(|sm| sm.structs.iter().map(|x| x.0.as_str()).chain(sm.enums.iter().map(|x| x.0.as_str())))
            .collect();
        p.unit_structs.extend(sums[..user.min(sums.len())].iter().filter(|sm| sm.unit).filter_map(|sm| sm.structs.first().map(|x| x.0.clone())));
        let mut where_assoc: Vec<(String, String, Vec<String>)> = vec![];
        for (si, sm) in sums.iter().enumerate() {
            p.unions.extend(sm.unions.iter().cloned());
            for (n, ps, b) in &sm.const_fns {
                if let Some(name) = n.strip_suffix("#const-generic") {
                    let body = name.rsplit_once("::").and_then(|(owner, _)| self_paths_as(b, owner)).unwrap_or_else(|| b.clone());
                    p.const_generic_fns.insert(name.to_string(), (ps.clone(), body));
                    if let Some((_, parameters, result)) = sm.const_fn_tys.iter().find(|(function, _, _)| function == n) {
                        p.const_fn_tys.insert(name.to_string(), (parameters.clone(), result.clone()));
                    }
                    continue;
                }
                // (an associated const fn's `Self::f(..)` / `Self::C` / `Self { .. }`: its type's, by name, as the
                // evaluator reads paths (zmij's `const fn splat32(x: u32) -> u128 { Self::splat64(..) }`))
                let body = n.rsplit_once("::").and_then(|(owner, _)| self_paths_as(b, owner)).unwrap_or_else(|| b.clone());
                let inherent = sm.fns.iter().find(|(name, sig)| name == n && sig.impl_trait.is_none())
                    .and_then(|(_, sig)| sig.self_ty.as_ref().filter(|ty| matches!(ty, TySyn::App(..))).map(|ty| (sig, ty)));
                let key = if let Some((_, owner)) = inherent.filter(|(sig, owner)| sig.generics.is_empty()
                    && (!sig.has_self || !sig.is_unsafe && matches!(sig.params.as_slice(), [TySyn::Ref(false, param)] if &**param == *owner)
                        && matches!(sig.ret, TySyn::Prim(ty) if ty.is_int() || ty == Ty::Bool)))
                {
                    let group = p.const_fn_specializations.entry(n.clone()).or_default();
                    let key = format!("{n}#const{}", group.functions.len());
                    group.functions.push((owner.clone(), key.clone()));
                    key
                } else {
                    n.clone()
                };
                if let Some((sig, owner)) = inherent.filter(|(sig, owner)| !sig.has_self && !sig.is_unsafe && &sig.ret == *owner
                    && sig.preds.is_empty() && sig.generics.iter().all(|(_, bounds)| bounds.is_empty()))
                {
                    p.const_constructors.insert(key.clone(), ConstConstructor {
                        owner: owner.clone(), generics: sig.generics.iter().map(|(name, _)| name.clone()).collect(), params: sig.params.clone(),
                    });
                }
                p.const_fns.insert(key.clone(), (ps.clone(), body));
                if let Some((_, parameters, result)) = sm.const_fn_tys.iter().find(|(name, _, _)| name == n) {
                    p.const_fn_tys.insert(key, (parameters.clone(), result.clone()));
                }
            }
            for (tr, n, bs) in &sm.assoc_bounds {
                // (a trait's where clause on an associated type (`where <Self as X>::U: Clone`): with the member's
                // own bounds, below)
                if bs.first().is_some_and(|b| b == "#where") {
                    where_assoc.push((tr.clone(), n.clone(), bs[1..].to_vec()));
                    continue;
                }
                // (a header's where clause on its parameter's associated type: its members' (Owner::preds))
                if bs.first().is_some_and(|b| b == "#hdr") {
                    continue;
                }
                p.assoc_bounds.insert((tr.clone(), n.clone()), bs.clone());
            }
            for (n, t) in &sm.reprs {
                if let Some(t) = Ty::from_suffix(t) {
                    p.reprs.insert(n.clone(), t);
                } else if t == "C" {
                    p.repr_c.insert(n.clone());
                } else if let Some(k) = t.strip_prefix("packed:").and_then(|x| x.parse::<u32>().ok()) {
                    // (several: the least packing, the greatest alignment, as rustc takes them)
                    let e = p.packed.entry(n.clone()).or_insert(k);
                    *e = (*e).min(k);
                } else if let Some(k) = t.strip_prefix("align:").and_then(|x| x.parse::<u32>().ok()) {
                    let e = p.min_align.entry(n.clone()).or_insert(k);
                    *e = (*e).max(k);
                }
            }
            p.alias_fixed_lt |= !sm.alias_fixed_lts.is_empty();
            for (n, k) in &sm.alias_lts {
                p.alias_lts.insert(n.clone(), *k);
            }
            for (n, c) in &sm.alias_rcodes {
                p.alias_rcodes.insert(n.clone(), c.clone());
            }
            for (n, g, t) in &sm.aliases {
                // (the program's `type Result<T> = core::result::Result<T, Error>;` at the crate root, beside the
                // prelude's enum: a use's arguments tell the two apart, as a one-parameter alias given two can only be
                // std's (resolve_with))
                if !adt_names.contains(n.as_str()) || (si < user && n == "Result") {
                    p.aliases.insert(n.clone(), (g.clone(), t.clone()));
                    if !sm.adt_bounds.is_empty() {
                        let declarations: Vec<_> = sm.adt_bounds.iter().filter_map(|(param, bounds)| {
                            let index = g.iter().position(|name| name == param)?;
                            let declared = declared_const_param(bounds)?;
                            Some((index, declared.to_string()))
                        }).collect();
                        if !declarations.is_empty() {
                            p.alias_const_param_tys.insert(n.clone(), declarations);
                        }
                    }
                    if mixed_editions {
                        p.alias_editions.insert(n.clone(), p.edition_of_item(si, edition));
                    }
                    if !sm.adt_defaults.is_empty() {
                        p.add_alias_defaults(n, &sm.adt_defaults);
                    }
                }
            }
        }
        for (tr, n, bs) in where_assoc {
            if let Some(e) = p.assoc_bounds.get_mut(&(tr, n)) {
                for b in bs {
                    if !e.contains(&b) {
                        e.push(b);
                    }
                }
            }
        }
        if !p.const_fn_specializations.is_empty() {
            for (name, sig) in sums.iter().flat_map(|sm| &sm.fns) {
                if sig.impl_trait.is_none() && let Some(group) = p.const_fn_specializations.get_mut(name) {
                    group.inherent_definitions += 1;
                }
            }
        }
        // (`type Alias = Foo<'static>; impl Alias { .. }`: the impl's items belong to the aliased type)
        let mut alias_owner = FxMap::default();
        let mut reference_aliases = FxMap::default();
        if !p.aliases.is_empty() {
            for (ii, (item, sm)) in items.iter().zip(sums).enumerate() {
                let Some(owner) = sm.impl_self.as_ref().filter(|n| p.aliases.contains_key(n.as_str())) else { continue };
                if item.kind == ItemKind::ImplHeader
                    && let Some(alias) = p.reference_impl_alias(sm, owner)
                {
                    reference_aliases.insert(ii, alias);
                } else if let Some(base) = p.alias_base(owner) {
                    alias_owner.insert(owner.clone(), base);
                }
            }
        }
        if !alias_owner.is_empty() || !reference_aliases.is_empty() {
            for (ii, (item, sm)) in items.iter().zip(sums_mut.iter_mut()).enumerate() {
                if let Some(alias) = reference_aliases.get(&ii) {
                    saved.push((ii, sm.clone()));
                    sm.impl_self = Some(alias.owner.clone());
                    sm.impl_self_ty = Some(alias.self_ty.clone());
                } else if let ItemKind::ImplMember(header) = item.kind
                    && let Some(alias) = reference_aliases.get(&(header as usize))
                {
                    if !sm.fns.is_empty() || !sm.closures.is_empty() || !sm.consts.is_empty() {
                        saved.push((ii, sm.clone()));
                        alias.rebase_member(sm);
                    }
                } else if !alias_owner.is_empty() && names_aliased(sm, &alias_owner) {
                    saved.push((ii, sm.clone()));
                    rebase_aliased(sm, &alias_owner);
                }
            }
        }
        let sums: &[Summary] = &*sums_mut;
        // (a closure is named after the fn it is in, `Vec::m::{closure#0}`, which leaves out the trait: two traits of
        // one name (in two modules) implemented for Vec, each with a closure in `m`, would share the name. A later
        // one also gets its item's number. It was an error before, so no program that built is renamed)
        {
            let mut seen: FxMap<&str, usize> = FxMap::default();
            let dup = sums.iter().enumerate().any(|(ii, sm)| sm.closures.iter().any(|c| *seen.entry(c.name.as_str()).or_insert(ii) != ii));
            if dup {
                // (the first summary with each name keeps it: the others are renamed, and only they are rewritten)
                let mut first: FxMap<String, usize> = FxMap::default();
                for (ii, sm) in sums.iter().enumerate() {
                    for c in &sm.closures {
                        first.entry(c.name.clone()).or_insert(ii);
                    }
                }
                for (ii, sm) in sums_mut.iter_mut().enumerate() {
                    if sm.closures.iter().all(|c| first[&c.name] == ii) {
                        continue;
                    }
                    saved.push((ii, sm.clone()));
                    let mut renames: Vec<(String, String)> = vec![];
                    for c in &mut sm.closures {
                        if first[&c.name] != ii {
                            let to = format!("{}_{ii}", c.name);
                            // (its `call` takes the closure struct by name)
                            let from = std::mem::replace(&mut c.name, to.clone());
                            for t in c.sig.params.iter_mut().chain(std::iter::once(&mut c.sig.ret)).chain(c.sig.self_ty.iter_mut()) {
                                rename_tysyn(t, &from, &to);
                            }
                            if c.sig.impl_of.as_deref() == Some(from.as_str()) {
                                c.sig.impl_of = Some(to.clone());
                            }
                            // (and its symbol, `<the fn's symbol>.c<k>`, which is the same for the two too)
                            c.sig.symbol = format!("{}_{ii}", c.sig.symbol);
                            renames.push((from, to));
                        }
                    }
                    // (the fn a closure is in names it in its return type when it returns it, `-> impl Fn`)
                    for (from, to) in &renames {
                        for (_, sig) in &mut sm.fns {
                            for t in sig.params.iter_mut().chain(std::iter::once(&mut sig.ret)) {
                                rename_tysyn(t, from, to);
                            }
                        }
                        for c in &mut sm.closures {
                            for t in c.sig.params.iter_mut().chain(std::iter::once(&mut c.sig.ret)) {
                                rename_tysyn(t, from, to);
                            }
                        }
                    }
                }
            }
        }
        let sums: &[Summary] = &*sums_mut;
        // 0. The names of consts / statics (before types, since array lengths use them)
        for (ii, sm) in sums.iter().enumerate() {
            let cs = sm
                .consts
                .iter()
                .map(|(n, t, e)| (n, t, e, None))
                .chain(sm.statics.iter().map(|(n, t, e, m)| (n, t, e, Some(*m))));
            for (n, t, e, stat) in cs {
                // Anonymous constants are evaluated later without entering their names in the index.
                if anon_const(n) {
                    continue;
                }
                // (`impl Foo { const C }` beside `impl Tr for Foo { const C }`: rustc's `Foo::C` and `<Foo as Tr>::C`.
                // The trait impl's goes by `Foo as Tr::C`, which a qualified path reads)
                let trait_of = |k: usize| match items[k].kind {
                    crate::lexer::ItemKind::ImplMember(h) => sums[h as usize].impl_trait.clone(),
                    _ => None,
                };
                let header = |k: usize| match items[k].kind {
                    crate::lexer::ItemKind::ImplMember(h) => Some(h),
                    _ => None,
                };
                let mut n = n.clone();
                // (the const of another impl block this one stands beside under one name: see const_groups)
                let mut beside: Option<u32> = None;
                if let Some(&prev) = p.const_index.get(&n) {
                    let pk = p.consts[prev as usize].item as usize;
                    let other_block = header(ii).is_some() && header(pk).is_some() && header(ii) != header(pk);
                    match (trait_of(ii), trait_of(pk)) {
                        // (two of one trait impl's: a real duplicate. But impls for trait objects of each arity,
                        // `impl Tr for dyn Fn(A) -> R` and `.. for dyn Fn(A, B) -> R`, are one `__dyn_Fn` here: the
                        // first one's stands when they give it alike, `const IS_MUT: bool = false;`)
                        (Some(a), Some(b)) if a == b => {
                            // (not two in one impl: `impl Tr for dyn Obj { const N: bool = false; const N: bool = false; }`
                            // is E0201's duplicate)
                            if n.starts_with("__dyn_") && ii != pk && other_block && sums[pk].consts.iter().any(|c| c.0 == n && c.2 == *e) {
                                // (kept under a name no path reaches: the consts stay in the summaries' order)
                                n = format!("{n}#dyn{}", p.consts.len());
                            } else if other_block {
                                // (two impls of one trait for one type, with other trait arguments or self types:
                                // `impl ToInt<i8> for Z0` and `impl ToInt<i16> for Z0` (typenum), `impl FixedTag for S`
                                // and `impl FixedTag for &S` (der). Each has its own; a use chooses (pick_const))
                                beside = Some(prev);
                            } else {
                                return Err(format!("{}:1: duplicate definition of `{n}`", items[ii].line));
                            }
                        }
                        (Some(tr), _) => {
                            let (base, last) = n.rsplit_once("::").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
                            n = format!("{base} as {tr}::{last}");
                        }
                        (None, Some(tr)) => {
                            // (the trait impl's came first: it moves to its qualified name)
                            let (base, last) = n.rsplit_once("::").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
                            let q = format!("{base} as {tr}::{last}");
                            p.const_index.remove(&n);
                            p.consts[prev as usize].name = q.clone();
                            p.const_index.insert(q, prev);
                        }
                        // (two inherent impls' (`impl W<u8> { const C }`, `impl W<u16> { const C }`): E0592 unless
                        // their self types are apart, which is known once types are (const_group_impls))
                        (None, None) if other_block => beside = Some(prev),
                        (None, None) => {
                            return Err(format!("{}:1: duplicate definition of `{n}`", items[ii].line));
                        }
                    }
                    // (the qualified name another impl of the trait has: `impl Foo { const C }` with `impl Tr<u8> for
                    // Foo` and `impl Tr<u16> for Foo`, each `Foo as Tr::C`)
                    if let (None, Some(&q)) = (beside, p.const_index.get(&n)) {
                        let qk = p.consts[q as usize].item as usize;
                        if trait_of(ii).is_none() || trait_of(qk) != trait_of(ii) || header(qk).is_none() || header(qk) == header(ii) {
                            return Err(format!("{}:1: duplicate definition of `{n}`", items[ii].line));
                        }
                        beside = Some(q);
                    }
                }
                let real_last = beside.map(|_| n.rsplit_once("::").map_or(n.as_str(), |x| x.1).to_string());
                if let Some(prev) = beside {
                    let g = match p.const_group.get(&prev) {
                        Some(&g) => g,
                        None => {
                            p.const_groups.push(vec![prev]);
                            p.const_group.insert(prev, p.const_groups.len() as u32 - 1);
                            p.const_groups.len() as u32 - 1
                        }
                    };
                    let me = p.consts.len() as u32;
                    p.const_groups[g as usize].push(me);
                    p.const_group.insert(me, g);
                    // (a name of its own, which only the group reaches: `Z0::INT#1`)
                    n = format!("{n}#{}", p.const_groups[g as usize].len() - 1);
                }
                let n = &n;
                if let Some((_, last)) = n.rsplit_once("::") {
                    p.const_by_last.entry(real_last.unwrap_or_else(|| last.to_string())).or_default().push(p.consts.len() as u32);
                }
                p.const_index.insert(n.clone(), p.consts.len() as u32);
                // (a trait impl's goes by `Foo as Tr::C` too: a qualified path that misses it reads the trait's default)
                if let (Some(tr), false) = (trait_of(ii), n.contains(" as ")) {
                    if let Some((base, last)) = n.rsplit_once("::") {
                        p.const_index.insert(format!("{base} as {tr}::{last}"), p.consts.len() as u32);
                    }
                }
                // (an impl's for its type's 'static instance (`impl A<'static> { const IC }`): a use names the
                // lifetimes it is used at)
                if let crate::lexer::ItemKind::ImplMember(h) = items[ii].kind {
                    if let Some(r) = sums[h as usize].hdr_regions.as_ref().filter(|r| r.self_slots.contains(&R_STATIC)) {
                        p.static_self_consts.insert(p.consts.len() as u32, r.self_slots.clone());
                    }
                    // (one whose type names the impl's lifetimes: a use instantiates them)
                    if let (Some(r), Some((_, codes))) = (sums[h as usize].hdr_regions.as_ref(), sm.const_regions.iter().find(|x| x.0 == *n)) {
                        p.const_regions.insert(p.consts.len() as u32, (codes.clone(), r.self_slots.clone(), r.trait_lts.clone()));
                    }
                    // (a blanket impl's: found through the trait)
                    let hs = &sums[h as usize];
                    if let (Some(tr), Some(st)) = (hs.impl_trait.as_ref(), hs.impl_self.as_ref().filter(|st| hs.impl_generics.iter().any(|g| &g.0 == *st))) {
                        // (also one named `T as B::C`, beside another trait's `T::C`)
                        if stat.is_none() {
                            p.blanket_consts.insert(p.consts.len() as u32, (tr.clone(), st.clone(), hs.impl_trait_args.clone()));
                        }
                    }
                }
                // (an integer type is known already, before the layouts that evaluate constants (`[u8; N]`); the other
                // types are resolved below)
                let early = p.early_prim_ty(t).filter(|t| t.is_int()).unwrap_or(Ty::Unit);
                if early == Ty::Unit && (matches!(t, TySyn::Array(..) | TySyn::Tuple(_) | TySyn::Ref(..) | TySyn::Prim(_))
                    || stat.is_none() && matches!(t, TySyn::Named(_)))
                {
                    p.early_syn.insert(p.consts.len() as u32, t.clone());
                }
                p.consts.push(ConstDef {
                    name: n.clone(),
                    ty: early,
                    expr: e.clone(),
                    item: ii as u32,
                    stat,
                });
            }
        }
        // 1. Register the struct / enum names
        for summary in sums.iter() {
            let Some(trait_name) = &summary.trait_decl else { continue };
            p.trait_decls.insert(trait_name.clone());
            if let Some((_, supers)) = summary.trait_generics.iter().find(|(name, _)| name == "#supers") {
                p.trait_supers.insert(trait_name.clone(), supers.clone());
            }
            if let Some((parameters, supers)) = summary.trait_generics.iter()
                .find(|(name, _)| name == "#supers_args").and_then(|(_, args)| args.split_first())
            {
                let parameters = parameters.split(',').filter(|name| !name.is_empty()).map(String::from).collect();
                p.trait_super_args.insert(trait_name.clone(), (parameters, supers.to_vec()));
            }
        }
        p.self_consts = sums.iter().flat_map(|sm| sm.self_consts.iter().cloned()).collect();
        let mut sdefs: Vec<(usize, String, AdtShape, Vec<String>)> = vec![];
        for (ii, (it, sm)) in items.iter().zip(sums).enumerate() {
            let generics = sm.adt_bounds.iter().chain(&sm.trait_generics).chain(&sm.impl_generics)
                .chain(sm.fns.iter().flat_map(|(_, sig)| &sig.generics));
            for (_, bounds) in generics {
                if let Some(decl) = bounds.iter().find_map(|b| b.strip_prefix(CONST_GENERIC)?.strip_prefix(':')) {
                    let ty = p.const_decl_ty(decl);
                    if !ty.is_some_and(|t| t.is_int() || matches!(t, Ty::Bool | Ty::Char)) {
                        let decl = ty.map_or_else(|| decl.to_string(), |t| p.tn(t));
                        return Err(format!("{}:1: `{decl}` is forbidden as the type of a const generic parameter", it.line));
                    }
                }
            }
            let adts = sm
                .structs
                .iter()
                .map(|(n, f)| (n, AdtShape::Struct(f.clone())))
                .chain(sm.enums.iter().map(|(n, v)| (n, AdtShape::Enum(v.clone()))));
            for (name, shape) in adts {
                if p.struct_index.contains_key(name) {
                    // (rustc's E0428, at the second's name: the driver moves it to that line)
                    return Err(format!("{}:1: the name `{name}` is defined multiple times (E0428)", it.line));
                }
                p.struct_index.insert(name.clone(), sdefs.len() as u32);
                if let Some(r) = &sm.adt_regions {
                    p.adt_regions.insert(sdefs.len() as u32, std::sync::Arc::new((**r).clone()));
                } else if ii >= user && crate::prelude::unrenamed(name) == "Iter" {
                    // The prelude's slice iterator uses a raw pointer. Its public type
                    // carries the slice borrow, so the element must outlive that region.
                    p.adt_regions.insert(sdefs.len() as u32, std::sync::Arc::new(crate::types::RAdtSyn {
                        lts: vec!["'slice".to_owned()],
                        fields: vec![],
                        outlives: vec![],
                        ty_outlives: vec![("T".to_owned(), 0)],
                    }));
                }
                // The declared types of its const parameters, by the parameter's place.
                for (pn, bs) in &sm.adt_bounds {
                    let decl = bs.iter().find_map(|b| b.strip_prefix(CONST_GENERIC)?.strip_prefix(':'));
                    if let (Some(d), Some(k)) = (decl, sm.adt_generics.iter().position(|g| g == pn)) {
                        p.const_param_tys.entry(sdefs.len() as u32).or_default().push((k, d.to_string()));
                    }
                    if let (true, Some(k)) = (bs.iter().any(|b| b == "Copy" || b.ends_with("::Copy")), sm.adt_generics.iter().position(|g| g == pn)) {
                        p.copy_params.entry(sdefs.len() as u32).or_default().push(k);
                    }
                    if ii < user {
                        if let Some(k) = sm.adt_generics.iter().position(|g| g == pn) {
                            for b in bs.iter().filter(|b| !b.is_empty() && b.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')) {
                                p.adt_trait_bounds.entry(sdefs.len() as u32).or_default().push((k, b.clone()));
                            }
                        }
                    }
                }
                for pn in &sm.adt_unsized {
                    if let Some(k) = sm.adt_generics.iter().position(|g| g == pn) {
                        p.unsized_params.entry(sdefs.len() as u32).or_default().push(k);
                    }
                }
                if !sm.adt_defaults.is_empty() {
                    p.struct_defaults.insert(sdefs.len() as u32, sm.adt_defaults.clone());
                }
                if let AdtShape::Struct(fs) = &shape
                    && let Some((_, last)) = fs.last()
                    && !p.unions.contains(name)
                    && matches!(last, TySyn::Slice(_) | TySyn::Str | TySyn::Dyn(_) | TySyn::Named(_) | TySyn::App(..))
                {
                    // A generic record can be unsized even when all its parameters are sized.
                    p.tail_syn.insert(sdefs.len() as u32, (sm.adt_generics.clone(), last.clone()));
                }
                sdefs.push((ii, name.clone(), shape, sm.adt_generics.clone()));
            }
            for c in &sm.closures {
                p.struct_index.insert(c.name.clone(), sdefs.len() as u32);
                sdefs.push((
                    ii,
                    c.name.clone(),
                    AdtShape::Struct(c.fields.clone()),
                    c.generics.clone(),
                ));
            }
        }
        p.struct_item = sdefs.iter().map(|d| d.0 as u32).collect();
        // (the concrete types in where clauses: `where Missing: Trait`)
        for (it, sm) in items.iter().zip(sums) {
            // (and an impl's self type, at its header: `impl Tr for xyz::T`)
            if let Some(sn) = &sm.impl_self {
                let builtin = Ty::prim(sn).is_some() || sn == "str" || sn == "Box" || sn.starts_with("#tuple") || sn.starts_with("__") || crate::simd_sig::vector_name(sn).is_some();
                if !builtin && !p.struct_index.contains_key(sn) && !p.aliases.contains_key(sn) && !sm.impl_generics.iter().any(|g| g.0 == *sn) {
                    return Err(format!("{}:1: cannot find type `{sn}` in this scope", it.line));
                }
            }
            for n in &sm.where_types {
                if !p.struct_index.contains_key(n) && !p.aliases.contains_key(n) && !p.traits.contains_key(n)
                    && crate::simd_sig::vector_name(n).is_none()
                {
                    return Err(format!("{}:1: cannot find type `{n}` in this scope", it.line));
                }
            }
        }
        // 2. Resolve field types and lay the types out in dependency order
        p.nongeneric_struct_ids = sdefs.iter().enumerate()
            .map(|(id, (_, _, _, generics))| generics.is_empty().then_some(id as u32))
            .collect();
        for (_, n, sh, g) in &sdefs {
            let mut d = StructDef::blank(n.clone(), matches!(sh, AdtShape::Enum(_)));
            if let AdtShape::Enum(vs) = sh {
                d.default_variant = vs.iter().position(|v| v.is_default);
            }
            d.generics = g.clone();
            p.structs.push(d);
        }
        // References in earlier declarations need to know whether their pointee is fat.
        for (&id, (generics, _)) in &p.tail_syn {
            if generics.is_empty() && p.tail_syn_unsized(id, &|_| false, 0) {
                p.nongeneric_struct_ids[id as usize] = Some(id | DST_TAG);
            }
        }
        // (associated types without generic structs, `impl Tr for i32 { type Ty = i32; }`, before the fields: a field
        // or a const may be `<i32 as Tr>::Ty`. The others below, once the definitions are laid out)
        // (the traits the program declares, known before the associated types are read: a qualified path's
        // `<T as Tr>::Abi` keeps Tr when it is one of them)
        for sm in &sums[..user.min(sums.len())] {
            if let Some(tr) = &sm.trait_decl {
                p.user_traits.insert(tr.clone());
            }
        }
        // (and those with an associated type that the trait's arguments alone give, also known before: a projection
        // of a parameter keeps the arguments for them)
        for (ii, sm) in sums.iter().enumerate().take(user.min(sums.len())) {
            let crate::lexer::ItemKind::ImplMember(h) = items[ii].kind else { continue };
            let hd = &sums[h as usize];
            let Some(tr) = hd.impl_trait.as_deref().filter(|_| !hd.impl_trait_args.is_empty()) else { continue };
            let by_args = |g: &String| {
                hd.impl_generics.iter().any(|x| x.0 == *g) && hd.impl_trait_args.iter().any(|a| syn_names(a, g)) && !hd.impl_self_ty.as_ref().is_some_and(|t| syn_names(t, g))
            };
            if sm.assocs.iter().any(|a| a.generics.iter().any(|g| by_args(g) && syn_names(&a.value, g))) {
                let tr = tr.split('<').next().unwrap_or(tr).trim();
                p.targ_traits.insert(tr.rsplit("::").next().unwrap_or(tr).to_string());
            }
        }
        // (or with two impls for one type, `impl Mul<u8> for S` beside `impl Mul<S> for S`: the arguments choose)
        let mut heads: FxMap<&str, Vec<(&TySyn, &[TySyn])>> = FxMap::default();
        for sm in &sums[..user.min(sums.len())] {
            let (Some(tr), Some(st)) = (sm.impl_trait.as_deref().filter(|_| !sm.impl_trait_args.is_empty()), sm.impl_self_ty.as_ref()) else { continue };
            let tr = tr.split('<').next().unwrap_or(tr).trim();
            let tr = tr.rsplit("::").next().unwrap_or(tr);
            if p.targ_traits.contains(tr) {
                continue;
            }
            let of = heads.entry(tr).or_default();
            if of.iter().any(|(t, a)| *t == st && *a != sm.impl_trait_args.as_slice()) {
                p.targ_traits.insert(tr.to_string());
            } else {
                of.push((st, &sm.impl_trait_args));
            }
        }
        if !p.targ_traits.is_empty() {
            let mut names: Vec<&str> = p.targ_traits.iter().map(|n| n.as_str()).collect();
            names.sort_unstable();
            // (FNV-1a over the names in order)
            p.targ_traits_key = names.iter().flat_map(|n| n.bytes().chain([0])).fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) | 1;
        }
        let mut early = vec![];
        // (the values that name other associated types, `type Prim1 = <WasmWord as WasmAbi>::Prim1;`: read again once
        // all are known, as one read before WasmWord's impl took a blanket impl's: (index in p.assocs, item, place))
        let mut reread: Vec<(usize, usize, usize)> = vec![];
        for (ii, sm) in sums.iter().enumerate() {
            // (of a trait impl: an inherent `impl S { type P = (); }` is unstable, `S::P` is not looked up through it)
            let of_trait = matches!(items[ii].kind, crate::lexer::ItemKind::ImplMember(h) if sums[h as usize].impl_trait.is_some());
            if sm.assocs.is_empty() || !of_trait {
                continue;
            }
            if mixed_editions {
                p.edition = p.edition_of_item(ii, edition);
            }
            for (k, a) in sm.assocs.iter().enumerate() {
                if syn_has_app(&a.self_ty, &p.aliases) || syn_has_app(&a.value, &p.aliases) {
                    continue;
                }
                let gn: Vec<&str> = a.generics.iter().map(|g| g.as_str()).collect();
                if let (Ok(self_ty), Ok(value)) = (p.resolve_g(&a.self_ty, &gn), p.resolve_assoc_value(&a.value, &gn, items, ii)) {
                    let (ngen, ngat) = gat_split(&gn);
                    let (trait_name, trait_args) = impl_trait_of(&p, items, sums, ii, &gn);
                    if syn_has_assoc(&a.value) {
                        reread.push((p.assocs.len(), ii, k));
                    }
                    let fn_bound = impl_self_fn_bound(&p, items, sums, ii, &gn, self_ty);
                    let param_fn_bounds = impl_param_fn_bounds(&p, items, sums, ii, &gn, self_ty);
                    p.assocs.push(AssocDef { name: a.name.clone(), self_ty, value, ngen, ngat, trait_name, trait_args, fn_bound });
                    if !param_fn_bounds.is_empty() {
                        p.assoc_param_fn_bounds.insert(p.assocs.len() as u32 - 1, param_fn_bounds);
                    }
                    p.note_iterator_item_bounds(items, sums, ii, &gn);
                    p.note_assoc_regions(items, sums, ii, k);
                    p.assoc_items.push(ii as u32);
                    early.push((ii, k));
                }
            }
        }
        // Generic definitions first (this only resolves their field types with Param; layout is per instance)
        let mut state = vec![0u8; sdefs.len()]; // 0 not done, 1 in progress, 2 done
        // (what each generic struct holds by value, for all the layouts)
        let mut held = HeldMemo::default();
        // (an enum whose discriminant names a variant of an enum laid out later, `None = ffi::MZ_NO_FLUSH as isize`
        // with `MZ_NO_FLUSH = MZFlush::None as isize` of a dependency's enum (flate2's FlushCompress), or a type that
        // holds such an enum, generic or not: tried again after the others, while that helps. The type, and each it was
        // laying out on the way, is tried from scratch; what was settled stays)
        let late = |e: &String| e.contains("unsupported path in constant");
        let mut deferred: Vec<(usize, String)> = vec![];
        for id in 0..sdefs.len() {
            if !sdefs[id].3.is_empty() {
                match p.layout(id, &sdefs, items, &mut state, &mut held) {
                    Err(e) if late(&e) => {
                        state.iter_mut().filter(|s| **s == 1).for_each(|s| *s = 0);
                        deferred.push((id, e));
                    }
                    r => r?,
                }
            }
        }
        // (then the associated types whose definitions name a generic struct (`impl<R: D> A<R> for AT { type AS =
        // As<R>; }`), now that the generic definitions are resolved: before the other structs' fields, which may name
        // them (`struct S(<AT as A<DT>>::AS)`). One that does not resolve yet is left to the pass below)
        // (and those of generic types, `impl<R> Generator for Core<R> { type Output = [u32; 64]; }`, once the generic
        // definitions are there: a field `BlockRng<Core<R8>>` of a non-generic struct, laid out next, has a field of type
        // `G::Output` (rand_core 0.10 with chacha20). Those that do not resolve yet are taken below, as before)
        let mut pending_layout_assocs = vec![];
        for (ii, sm) in sums.iter().enumerate() {
            let of_trait = matches!(items[ii].kind, crate::lexer::ItemKind::ImplMember(h) if sums[h as usize].impl_trait.is_some());
            if sm.assocs.is_empty() || !of_trait {
                continue;
            }
            for k in 0..sm.assocs.len() {
                if !early.contains(&(ii, k)) {
                    pending_layout_assocs.push((ii, k));
                }
            }
        }
        loop {
            let before = pending_layout_assocs.len();
            pending_layout_assocs.retain(|&(ii, k)| {
                if mixed_editions {
                    p.edition = p.edition_of_item(ii, edition);
                }
                let a = &sums[ii].assocs[k];
                let gn: Vec<&str> = a.generics.iter().map(|g| g.as_str()).collect();
                let (Ok(self_ty), Ok(value)) = (p.resolve_g(&a.self_ty, &gn), p.resolve_assoc_value(&a.value, &gn, items, ii)) else {
                    return true;
                };
                let (ngen, ngat) = gat_split(&gn);
                let (trait_name, trait_args) = impl_trait_of(&p, items, sums, ii, &gn);
                let through_alias = match &a.value {
                    TySyn::Named(n) => p.aliases.get(n).is_some_and(|(_, ty)| syn_has_assoc(ty)),
                    _ => false,
                };
                if syn_has_assoc(&a.value) || through_alias || matches!(value, Ty::Assoc(_)) {
                    reread.push((p.assocs.len(), ii, k));
                }
                let fn_bound = impl_self_fn_bound(&p, items, sums, ii, &gn, self_ty);
                let param_fn_bounds = impl_param_fn_bounds(&p, items, sums, ii, &gn, self_ty);
                p.assocs.push(AssocDef { name: a.name.clone(), self_ty, value, ngen, ngat, trait_name, trait_args, fn_bound });
                if !param_fn_bounds.is_empty() {
                    p.assoc_param_fn_bounds.insert(p.assocs.len() as u32 - 1, param_fn_bounds);
                }
                p.note_iterator_item_bounds(items, sums, ii, &gn);
                p.note_assoc_regions(items, sums, ii, k);
                p.assoc_items.push(ii as u32);
                early.push((ii, k));
                false
            });
            if before == pending_layout_assocs.len() || pending_layout_assocs.is_empty() {
                break;
            }
        }
        p.reread_assoc_values(&reread, items, sums, mixed_editions, edition);
        for id in 0..sdefs.len() {
            if deferred.iter().any(|d| d.0 == id) {
                continue;
            }
            match p.layout(id, &sdefs, items, &mut state, &mut held) {
                Err(e) if late(&e) => {
                    state.iter_mut().filter(|s| **s == 1).for_each(|s| *s = 0);
                    deferred.push((id, e));
                }
                r => r?,
            }
        }
        while !deferred.is_empty() {
            let n0 = deferred.len();
            let mut again = vec![];
            for (id, _) in deferred {
                match p.layout(id, &sdefs, items, &mut state, &mut held) {
                    Err(e) if late(&e) => {
                        state.iter_mut().filter(|s| **s == 1).for_each(|s| *s = 0);
                        again.push((id, e));
                    }
                    r => r?,
                }
            }
            if again.len() == n0 {
                return Err(again.swap_remove(0).1);
            }
            deferred = again;
        }
        // Instances made midway through layout (`RefCell<Node>` in `Node`) were computed with types whose size was
        // not settled yet, so they are redone once everything is settled
        p.relayout_instances();
        // (a variant of the program's own enum wins over a prelude enum's of the same name: `use ControlFlow::*;` of its
        // own `enum ControlFlow { Break, .. }`, beside the prelude's that the name brings in. The prelude's it took the
        // name from are kept in variant_shadowed, for the imports to decide (session). When two of one side share the
        // name, neither is found)
        let mut own_names: FxSet<&str> = FxSet::default();
        for sid in 0..p.structs.len() {
            let sd = &p.structs[sid];
            if !sd.is_enum || sd.base.is_some() || sd.name.starts_with('#') {
                continue;
            }
            let own = p.struct_item.get(sid).is_some_and(|&i| (i as usize) < user);
            for (vi, v) in sd.variants.iter().enumerate() {
                if own && own_names.insert(v.name.as_str()) {
                    if let Some(Some(prev)) = p.variant_names.insert(v.name.clone(), Some((sid as u32, vi))) {
                        p.variant_shadowed.push((v.name.clone(), prev));
                    }
                    continue;
                }
                if !own && own_names.contains(v.name.as_str()) {
                    p.variant_shadowed.push((v.name.clone(), (sid as u32, vi)));
                    continue;
                }
                p.variant_names
                    .entry(v.name.clone())
                    .and_modify(|e| *e = None)
                    .or_insert(Some((sid as u32, vi)));
            }
        }
        // deep hash = the definition hashes of all structs the fields reach transitively, by value or by reference.
        // A reference (`&'a Other`) counts too, since field offsets are embedded in the code.
        let n_defs = sdefs.len();
        // An `impl Drop` also changes the code of the fns using the type (drop calls), so it goes in the deep hash
        let drop_names: HashSet<&str> = sums
            .iter()
            .filter(|sm| sm.impl_trait.as_deref() == Some("Drop"))
            .filter_map(|sm| sm.impl_self.as_deref())
            .collect();
        let deeps: Vec<Key> = (0..n_defs)
            .map(|id| {
                let mut seen = HashSet::default();
                let mut stack = vec![Ty::Struct(id as u32)];
                let mut hs = vec![];
                while let Some(t) = stack.pop() {
                    match t {
                        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => {
                            stack.push(*i)
                        }
                        Ty::Struct(sid) => {
                            if !seen.insert(sid) {
                                continue;
                            }
                            let sd = &p.structs[sid as usize];
                            if let Some(b) = sd.base {
                                stack.push(Ty::Struct(b));
                                stack.extend(sd.args.iter().copied());
                                continue;
                            }
                            if (sid as usize) < n_defs && sdefs[sid as usize].1.contains("{closure#") {
                                // A closure's struct: its layout follows from the type arguments (the capture types), and its body goes in the
                                // key of the closure's fn, so the parent item's hash is left out
                                // (editing one closure does not rebuild the instances of map and the like that take it)
                                let mut kh = KeyHasher::new();
                                kh.add(&sdefs[sid as usize].1);
                                hs.push(kh.finish());
                            } else if (sid as usize) < n_defs {
                                hs.push(items[sdefs[sid as usize].0].hash);
                                if drop_names.contains(sdefs[sid as usize].1.as_str()) {
                                    hs.push(0xd0d0);
                                }
                            }
                            let vf = sd.variants.iter().flat_map(|v| v.fields.iter());
                            stack.extend(sd.fields.iter().chain(vf).map(|f| f.1));
                        }
                        _ => {}
                    }
                }
                hs.sort_unstable();
                let mut h = KeyHasher::new();
                h.add(&hs);
                // (mutually recursive types (`Ty` ↔ `FnTy`) reach the same definitions, so the own name tells them apart)
                if id < n_defs {
                    h.add(&sdefs[id].1);
                }
                h.finish()
            })
            .collect();
        for (i, d) in deeps.into_iter().enumerate() {
            p.structs.get_mut(i).deep = d;
        }
        // The types of consts / statics
        let mut k = 0;
        for (ii, (it, sm)) in items.iter().zip(sums).enumerate() {
            if mixed_editions {
                p.edition = p.edition_of_item(ii, edition);
            }
            for (n, t, e) in &sm.consts {
                if anon_const(n) {
                    if ii < user && (!matches!(t, TySyn::Prim(Ty::Unit)) || e.contains(['!', '('])) {
                        if let Ok(ty) = p.resolve(t) {
                            p.anonymous_consts.push(ConstDef { item: ii as u32, name: n.clone(), expr: e.clone(), ty, stat: None });
                        }
                    }
                    continue;
                }
                // (an impl's const whose type names the impl's parameters: a hole, typed at each use)
                // (the impl's const parameter in the type, `[MaybeUninit<T>; N]` (arrayvec): a hole too)
                let impl_const = |e: &str| match it.kind {
                    crate::lexer::ItemKind::ImplMember(h) => e
                        .strip_prefix("cannot find constant `")
                        .and_then(|r| r.strip_suffix('`'))
                        .is_some_and(|c| sums[h as usize].impl_generics.iter().any(|g| g.0 == c)),
                    _ => false,
                };
                // (and one whose type names an impl parameter that a const or type of the program also names,
                // `impl<const N: usize> S<N> { const A: [u8; N] = [0; N]; }` beside `const N: usize = 2;`: the
                // parameter, not that const)
                let names_param = || match it.kind {
                    crate::lexer::ItemKind::ImplMember(h) => {
                        let ts = format!("{t:?}");
                        sums[h as usize].impl_generics.iter().any(|g| names_word(&ts, &g.0))
                    }
                    _ => false,
                };
                let hole_ok = n.contains("::") && matches!(it.kind, crate::lexer::ItemKind::ImplMember(_)) && !format!("{t:?}").contains("Assoc(");
                p.consts[k].ty = match p.resolve(t) {
                    // (a projection `C::M` stays an error: its type is not the hole a use could fill)
                    Err(e) if hole_ok && (e.starts_with("cannot find type") || impl_const(&e)) => Ty::Param(HOLE),
                    Ok(_) if hole_ok && names_param() => Ty::Param(HOLE),
                    r => r.map_err(|e| p.const_decl_type_error(t, it.line, e))?,
                };
                if let crate::lexer::ItemKind::ImplMember(h) = it.kind {
                    let hs = &sums[h as usize];
                    let gn: Vec<&str> = hs.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    if matches!(hs.impl_self.as_deref(), Some("__slice" | "__array")) && hs.impl_trait.is_some() {
                        let info = p.const_impl_info(items, sums, ii, hs, &gn);
                        p.const_impls.insert(k as u32, info);
                    }
                    if !gn.is_empty() {
                        let value_ty = if p.consts[k].ty == Ty::Param(HOLE) { p.resolve_g(t, &gn).ok() } else { None };
                        let init_uses_params = gn.iter().chain(&["Self"]).any(|w| names_word(e, w));
                        if (value_ty.is_some() || init_uses_params)
                            && let Some(self_ty) = hs.impl_self_ty.as_ref().and_then(|st| p.resolve_g(st, &gn).ok())
                        {
                            let params = gn.iter().map(|g| g.to_string()).collect();
                            let fn_bound = impl_self_fn_bound(&p, items, sums, ii, &gn, self_ty);
                            let trait_args = if hs.impl_trait.is_some() {
                                let (name, arguments) = impl_trait_of(&p, items, sums, ii, &gn);
                                arguments.map(|args| (name, args))
                            } else {
                                None
                            };
                            p.const_generics.insert(k as u32, GenericConst { self_ty, params, value_ty, fn_bound, trait_args, init_uses_params });
                        }
                    }
                }
                k += 1;
            }
            for (n, t, _, _) in &sm.statics {
                if anon_const(n) {
                    continue;
                }
                p.consts[k].ty = p.resolve(t).map_err(|e| p.const_decl_type_error(t, it.line, e))?;
                k += 1;
            }
        }
        if !p.const_groups.is_empty() {
            p.const_group_impls(items, sums)?;
        }
        // Associated types (first, since they resolve `Self::Item` in fn signatures)
        let early: FxSet<(usize, usize)> = early.into_iter().collect();
        for (ii, (it, sm)) in items.iter().zip(sums).enumerate() {
            if mixed_editions {
                p.edition = p.edition_of_item(ii, edition);
            }
            for (k, a) in sm.assocs.iter().enumerate() {
                // (registered above)
                if early.contains(&(ii, k)) {
                    continue;
                }
                let gn: Vec<&str> = a.generics.iter().map(|g| g.as_str()).collect();
                // (an impl for a type of a length zustc's lengths cannot hold: left out, see syn_long_len)
                if syn_long_len(&a.self_ty) {
                    continue;
                }
                let self_ty = p
                    .resolve_g(&a.self_ty, &gn)
                    .map_err(|e| format!("{}:1: {e}", it.line))?;
                let value = p
                    .resolve_assoc_value(&a.value, &gn, items, ii)
                    .map_err(|e| format!("{}:1: {e}", it.line))?;
                let (ngen, ngat) = gat_split(&gn);
                let (trait_name, trait_args) = impl_trait_of(&p, items, sums, ii, &gn);
                if syn_has_assoc(&a.value) {
                    reread.push((p.assocs.len(), ii, k));
                }
                let fn_bound = impl_self_fn_bound(&p, items, sums, ii, &gn, self_ty);
                let param_fn_bounds = impl_param_fn_bounds(&p, items, sums, ii, &gn, self_ty);
                p.assocs.push(AssocDef {
                    name: a.name.clone(),
                    self_ty,
                    value,
                    ngen,
                    ngat,
                    trait_name,
                    trait_args,
                    fn_bound,
                });
                if !param_fn_bounds.is_empty() {
                    p.assoc_param_fn_bounds.insert(p.assocs.len() as u32 - 1, param_fn_bounds);
                }
                p.note_iterator_item_bounds(items, sums, ii, &gn);
                p.note_assoc_regions(items, sums, ii, k);
                p.assoc_items.push(ii as u32);
            }
        }
        p.reread_assoc_values(&reread, items, sums, mixed_editions, edition);
        // Associated type projections can identify an impl's owner only once
        // the associated definitions are available.
        if !p.assocs.is_empty() && p.aliases.values().any(|(_, ty)| matches!(ty, TySyn::Assoc(..))) {
            let projected_owners: FxMap<String, String> = sums.iter()
                .filter_map(|summary| summary.impl_self.as_ref())
                .filter_map(|name| {
                    let (generics, _) = p.aliases.get(name)?;
                    if !generics.is_empty() {
                        return None;
                    }
                    let owner = match p.resolve_g(&TySyn::Named(name.clone()), &[]).ok()? {
                        Ty::Never => "__never",
                        Ty::Fn(_) => "__fnptr",
                        Ty::Ptr(..) => "__ptr",
                        _ => return None,
                    };
                    Some((name.clone(), owner.into()))
                }).collect();
            if !projected_owners.is_empty() {
                for (index, summary) in sums_mut.iter_mut().enumerate() {
                    if names_aliased(summary, &projected_owners) {
                        saved.push((index, summary.clone()));
                        rebase_aliased(summary, &projected_owners);
                    }
                }
            }
        }
        let sums: &[Summary] = &*sums_mut;
        // (the impls of each trait for each type so far: their self types and trait arguments, and parameters)
        let mut self_tys: FxMap<(&str, &str), Vec<usize>> = FxMap::default();
        let trait_self = TySyn::Named("Self".into());
        let ambiguous_projections = {
            let mut owners = FxMap::default();
            let mut ambiguous = FxSet::default();
            for a in &p.assocs {
                if !a.name.starts_with('#')
                    && *owners.entry(a.name.as_str()).or_insert(a.trait_name.as_str()) != a.trait_name
                    && !ambiguous.contains(a.name.as_str())
                {
                    ambiguous.insert(a.name.clone());
                }
            }
            ambiguous
        };
        // 3. Functions
        // (each trait impl's own associated types, by its header: `Self::X` in its methods' signatures is its own X, with
        // the impl's parameters as they are, also when X names a parameter only the trait's arguments bind (`impl<E>
        // Structure<E> for Slice { type FfiPtr = (*const E::FfiUnit, usize); }`, which no lookup by Slice can fill))
        let mut own_assocs: FxMap<usize, Vec<(&AssocSyn, Option<&[u8]>)>> = FxMap::default();
        for (ii, sm) in sums.iter().enumerate() {
            if let Some(crate::lexer::ItemKind::ImplMember(h)) = items.get(ii).map(|it| it.kind) {
                if sums.get(h as usize).is_some_and(|x| x.impl_trait.is_some()) {
                    for (i, a) in sm.assocs.iter().enumerate() {
                        let regions = sm.assoc_regions.iter().find(|(k, _)| *k as usize == i).map(|(_, codes)| codes.as_slice());
                        own_assocs.entry(h as usize).or_default().push((a, regions));
                    }
                }
            }
        }
        // (an `IndexMut<X>` / `DerefMut` impl's `Self::Output` / `Self::Target` is its `Index<X>` / `Deref` impl's for the
        // same type, not one of another `Index<Y>` (typenum's tuples, `impl IndexMut<U1> for (T0, T1)`): that impl's
        // own, when its parameters are named alike)
        let mut_heads: Vec<usize> = sums.iter().enumerate().filter(|(_, x)| x.impl_trait.as_deref().is_some_and(|t| t.starts_with("IndexMut") || t.starts_with("DerefMut"))).map(|(h, _)| h).collect();
        for h in mut_heads {
            let (sm, tr) = (&sums[h], sums[h].impl_trait.as_deref().unwrap_or(""));
            let base = if tr.starts_with("IndexMut") { "Index" } else { "Deref" };
            let gn = |x: &Summary| x.impl_generics.iter().map(|g| g.0.clone()).collect::<Vec<String>>();
            let twin = sums.iter().enumerate().find(|(j, x)| {
                *j != h && x.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == base) && x.impl_self_ty == sm.impl_self_ty && x.impl_trait_args == sm.impl_trait_args && gn(x) == gn(sm)
            });
            if let Some((j, other)) = twin && let Some(v) = own_assocs.get(&j).cloned() {
                // The lifetime codes in an associated value refer to its own impl header.
                let matching_regions = match (&sm.hdr_regions, &other.hdr_regions) {
                    (Some(a), Some(b)) => a.lts == b.lts && a.self_slots == b.self_slots && a.trait_lts == b.trait_lts,
                    (None, None) => true,
                    _ => false,
                };
                let mine = own_assocs.entry(h).or_default();
                for (assoc, regions) in v {
                    if !mine.iter().any(|(a, _)| a.name == assoc.name) {
                        mine.push((assoc, regions.filter(|_| matching_regions)));
                    }
                }
            }
        }
        // (the program's fns' parameters that must be sized, classified once the traits' supertraits are known)
        let mut pending_sized: Vec<(u32, usize, Vec<(String, Vec<String>)>, Vec<String>)> = vec![];
        for (ii, (it, sm)) in items.iter().zip(sums).enumerate() {
            if mixed_editions {
                p.edition = p.edition_of_item(ii, edition);
            }
            let first = p.names.len() as u32;
            let cnames: Vec<String> = sm.closures.iter().map(|c| format!("{}::call", c.name)).collect();
            let fns = sm
                .fns
                .iter()
                .map(|(n, s)| (n, s))
                .chain(cnames.iter().zip(sm.closures.iter().map(|c| &c.sig)));
            for (name, ss) in fns {
                let mut sym_suffix = String::new();
                let name = &if let Some(&prev) = p.index.get(name) {
                    if ss.is_extern && p.sigs[prev as usize].is_extern {
                        // (the same foreign fn declared in two `extern` blocks: one more name for the same symbol)
                        format!("{name}#extern{}", p.names.len())
                    } else {
                        // (inherent methods with `self` in impls for two instances of one type (either's
                        // `impl<L, R> Either<&L, &R> { fn cloned(self) }` and `.. Either<&mut L, &mut R>`, or `impl W<i32>` and
                        // `impl W<u8>`): overloads, told apart by the receiver as trait impls' are. The same self type twice is
                        // E0592 still. A function without `self` (simdutf8's `from_32_cut_off_leading` of
                        // `SimdU8Value<__m256i>` and of `SimdU8Value<__m128i>`) is told apart by the self type its path
                        // names: self_ty_groups)
                        // (against every inherent method of the name so far, not the first alone: a third `W<u8>::f` is
                        // E0592 too. Self types overlap when one could be the other, `Cake<T>` and `Cake<Box<U>>` (tests/ui
                        // coherence-overlap-issue-23516-inherent): E0592 as well)
                        let mine = ss.self_ty.as_ref().and_then(|t| {
                            let gn: Vec<&str> = ss.generics.iter().map(|g| g.0.as_str()).collect();
                            p.resolve_g(t, &gn).ok()
                        });
                        let group: Vec<u32> = p.overloads.get(name.as_str()).cloned().unwrap_or_else(|| vec![prev]);
                        let block_of = |c: u32| match p.item_of.get(c as usize).copied().flatten().map(|k| items[k as usize].kind) {
                            Some(crate::lexer::ItemKind::ImplMember(h)) => Some(h),
                            _ => None,
                        };
                        let own_block = match it.kind {
                            crate::lexer::ItemKind::ImplMember(h) => Some(h),
                            _ => None,
                        };
                        // (the inherent method of the name this one cannot stand beside: E0592, at that one's line when it is
                        // in another impl block)
                        let clash = ss.impl_trait.is_none().then(|| {
                            group.iter().copied().find(|&c| {
                                let cs = &p.sigs[c as usize];
                                if cs.impl_trait.is_some() {
                                    return false;
                                }
                                let apart = matches!((own_block, block_of(c), mine, cs.self_ty),
                                    (Some(i), Some(j), Some(a), Some(b)) if i != j && !p.self_tys_overlap(a, b, [&sums[i as usize], &sums[j as usize]]));
                                !apart
                            })
                        });
                        if let Some(Some(c)) = clash {
                            let line = match p.item_of.get(c as usize).copied().flatten().map(|k| &items[k as usize]) {
                                Some(pit) if block_of(c).is_some() && block_of(c) != own_block => pit.line,
                                _ => it.line,
                            };
                            return Err(format!("{line}:1: duplicate definition of `{name}`"));
                        }
                        // A zero-argument constructor can also collide with a trait's on the same Self.
                        if group.iter().any(|&c| {
                            let other = &p.sigs[c as usize];
                            other.self_ty != mine || (mine.is_some() && ss.params.is_empty() && other.params.is_empty()
                                && ss.impl_trait.is_some() != other.impl_trait.is_some())
                        }) {
                            p.self_ty_groups.insert(name.clone());
                        }
                        // (of trait impls' fns, the trait's arguments of each impl: `<Z0 as ToInt<i16>>::to_int()` chooses
                        // by them (typenum's `impl ToInt<i8> for Z0` beside `ToInt<i16>`'s))
                        if ss.impl_trait.is_some() {
                            let targs = |p: &Program, k: usize, gens: &[(String, Vec<String>)]| {
                                let gn: Vec<&str> = gens.iter().map(|g| g.0.as_str()).collect();
                                impl_trait_of(p, items, sums, k, &gn).1.filter(|a| !a.is_empty())
                            };
                            if !p.fn_targs.contains_key(&prev) && p.sigs[prev as usize].impl_trait.is_some() {
                                let current_edition = p.edition;
                                if mixed_editions {
                                    p.edition = p.edition_of_fn(prev);
                                }
                                let previous_args = p.item_of.get(prev as usize).copied().flatten().and_then(|k| targs(&p, k as usize, &p.sigs[prev as usize].generics));
                                p.edition = current_edition;
                                if let Some(a) = previous_args {
                                    p.fn_targs.insert(prev, a);
                                }
                            }
                            if let Some(a) = targs(&p, ii, &ss.generics) {
                                p.fn_targs.insert(p.names.len() as u32, a);
                            }
                        }
                        // (the symbol takes the overload's number only where it is another overload's: a trait
                        // impl's method has its trait's arguments in its symbol already (ast_summary's), which tells it
                        // apart in every build, where the number depends on the build's crates and items)
                        let clash = group.iter().any(|&c| {
                            let s = &p.sigs[c as usize].symbol;
                            s.strip_prefix(ss.symbol.as_str()).is_some_and(|r| r.is_empty() || r.strip_prefix('#').is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())))
                        });
                        let k = p.overloads.entry(name.clone()).or_insert_with(|| vec![prev]);
                        k.push(p.names.len() as u32);
                        let n = format!("{name}#{}", k.len() - 1);
                        if clash {
                            sym_suffix = format!("#{}", k.len() - 1);
                        }
                        n
                    }
                } else {
                    name.clone()
                };
                let gnames: Vec<&str> = ss.generics.iter().map(|g| g.0.as_str()).collect();
                // (`Self::X` of the impl's own X: see own_assocs)
                // (a generic associated type, `type Output<O> = O`: its own parameters after the mark, which the
                // signature's `Self::Output<X>` gives)
                let mut borrowed_assoc_regions = vec![];
                let mut own: Vec<(String, Vec<String>, TySyn)> = match (it.kind, &ss.self_ty) {
                    (crate::lexer::ItemKind::ImplMember(h), Some(self_ty)) => own_assocs
                        .get(&(h as usize))
                        .into_iter()
                        .flatten()
                        .filter_map(|(assoc, regions)| {
                            let AssocSyn { name: n, generics: g, value: v, .. } = assoc;
                            let k = g.iter().position(|x| x == "#gat").unwrap_or(g.len());
                            let (impl_g, gat_g) = (&g[..k], g.get(k + 1..).unwrap_or(&[]));
                            (impl_g.len() <= gnames.len() && impl_g.iter().zip(&gnames).all(|(a, b)| a == b)).then(|| {
                                if k == g.len() && let Some(codes) = regions {
                                    for (i, ty) in ss.params.iter().chain([&ss.ret]).enumerate() {
                                        if matches!(ty, TySyn::Ref(_, inner)
                                            if matches!(&**inner, TySyn::Assoc(base, name) if &**base == self_ty && name == n))
                                        {
                                            borrowed_assoc_regions.push((i, *codes));
                                        }
                                    }
                                }
                                let mut value = v.clone();
                                if let TySyn::Array(_, length) = &mut value
                                    && let Some(Ok(n)) = p.impl_array_length(length, items, h)
                                {
                                    *length = ArrLen::Lit(n);
                                }
                                (n.clone(), gat_g.to_vec(), value)
                            })
                        })
                        .collect(),
                    _ => vec![],
                };
                if let crate::lexer::ItemKind::ImplMember(header) = it.kind
                    && let Some(self_ty) = &ss.self_ty
                    && let Some(summary) = sums.get(header as usize)
                    && let Some(trait_name) = &summary.impl_trait
                    && !summary.impl_trait_args.is_empty()
                    && (p.trait_super_args.contains_key(trait_name) || p.trait_supers.contains_key(trait_name))
                    && ss.params.iter().chain(std::iter::once(&ss.ret)).any(syn_has_assoc)
                {
                    p.note_inherited_assoc_types(trait_name, &summary.impl_trait_args, self_ty, &mut own);
                }
                // A bound on Self can supply an inherited associated type,
                // such as where Self: CallOnce<A> in an impl of CallMut<A>.
                if let Some(st) = ss.self_ty.as_ref() {
                    let mut from_bounds = FxMap::<String, Option<TySyn>>::default();
                    for (_, _, bounds) in ss.preds.iter().filter(|(subject, tr, _)| subject == st && tr.is_empty()) {
                        for bound in bounds {
                            let Some((tr, args)) = crate::ast_summary::bound_args(bound) else { continue };
                            for (owner, name) in p.assoc_bounds.keys().filter(|(tr_name, _)| tr_name == &tr) {
                                if own.iter().any(|(n, _, _)| n == name) {
                                    continue;
                                }
                                let projected = if args.is_empty() {
                                    TySyn::Assoc(Box::new(st.clone()), format!("{}{owner}:{name}", crate::ast_types::TRAIT_ASSOC))
                                } else {
                                    let parts = std::iter::once(st.clone()).chain(args.iter().cloned()).collect();
                                    TySyn::Assoc(Box::new(TySyn::Tuple(parts)), format!("{}{owner}#{name}", crate::ast_types::TARGS_PREFIX))
                                };
                                from_bounds.entry(name.clone()).and_modify(|v| {
                                    if v.as_ref() != Some(&projected) {
                                        *v = None;
                                    }
                                }).or_insert(Some(projected));
                            }
                        }
                    }
                    own.extend(from_bounds.into_iter().filter_map(|(name, ty)| Some((name, vec![], ty?))));
                }
                // Preserve Self::Output of a positional Index supertrait.
                if let crate::lexer::ItemKind::TraitMember(header) = it.kind
                    && let Some((_, bounds)) = sums[header as usize].trait_generics.iter().find(|(name, _)| name == "#supers_args")
                {
                    let mut indices = bounds.iter().skip(1).filter(|bound| bound.contains("Index")).filter_map(|bound| {
                        let (name, args) = crate::ast_summary::bound_args(bound)?;
                        let [index] = args.as_slice() else { return None };
                        (name == "Index").then(|| index.clone())
                    });
                    if let (Some(index @ TySyn::Prim(Ty::Usize)), None) = (indices.next(), indices.next())
                        && !p.user_traits.contains("Index")
                        && ss.trait_of.as_ref().is_none_or(|tr| !p.assoc_bounds.contains_key(&(tr.clone(), "Output".into())))
                        && !own.iter().any(|(name, _, _)| name == "Output")
                    {
                        let ty = TySyn::Assoc(Box::new(TySyn::Tuple(vec![trait_self.clone(), index])), format!("{}Index#Output", crate::ast_types::TARGS_PREFIX));
                        own.push(("Output".into(), vec![], ty));
                    }
                }
                let bound_projections = !ambiguous_projections.is_empty() && !ss.generics.is_empty()
                    && ss.params.iter().chain(std::iter::once(&ss.ret)).any(|ty| has_ambiguous_bound_projection(ty, &ambiguous_projections));
                let ss_own;
                let ss = if own.is_empty() && !bound_projections {
                    ss
                } else {
                    let mut c = ss.clone();
                    if !own.is_empty() && let Some(st) = ss.self_ty.as_ref().or(ss.trait_of.is_some().then_some(&trait_self)) {
                        c.params = c.params.iter().map(|t| own_assoc_syn(t, st, &own, 0)).collect();
                        c.ret = own_assoc_syn(&c.ret, st, &own, 0);
                    }
                    if bound_projections {
                        for ty in c.params.iter_mut().chain(std::iter::once(&mut c.ret)) {
                            qualify_bound_projections(&p, ty, &ss.generics, &ambiguous_projections, ss.self_ty.as_ref());
                        }
                    }
                    ss_own = c;
                    &ss_own
                };
                let mut params = vec![];
                for t in &ss.params {
                    params.push(
                        p.resolve_g(t, &gnames)
                            .map_err(|e| format!("{}:1: {e}", it.line))?,
                    );
                }
                // (an `impl Trait` the body determines is () for now: resolve_opaque fills it in later)
                let nested = match &ss.ret {
                    TySyn::App(n, d) if n == OPAQUE_NESTED => {
                        p.resolve_g(&d[0], &gnames).map_err(|e| format!("{}:1: {e}", it.line))?;
                        true
                    }
                    _ => false,
                };
                // (a trait's declaration without a body: a placeholder, as for `-> impl Tr;`)
                let ret = if nested && !ss.has_body {
                    Ty::Unit
                } else if nested || ss.ret == TySyn::Named(OPAQUE_RET.into()) {
                    p.opaque.push(p.names.len() as u32);
                    Ty::Unit
                } else {
                    p.resolve_g(&ss.ret, &gnames)
                        .map_err(|e| format!("{}:1: {e}", it.line))?
                };
                // A written alias is resolved only here. Give it the same entry
                // point ABI as its return type would have when written directly.
                let resolved_entry = native_main && ii < user && name == "main"
                    && !ss.is_main && ss.symbol == "_xmain" && !ss.export && !ss.is_extern;
                if resolved_entry {
                    let result = matches!(ret, Ty::Struct(sid) if p.structs[sid as usize].is_enum
                        && p.structs[sid as usize].base.is_some_and(|base| p.structs[base as usize].name == "Result"));
                    if ret != Ty::Unit && !result {
                        return Err(format!("{}:1: `main` must be `fn main()`", it.line));
                    }
                }
                if ss.is_extern && (ret == Ty::Vec(512) || params.contains(&Ty::Vec(512))) {
                    return Err(format!("{}:1: passing or returning a 512-bit vector through a foreign ABI is not supported", it.line));
                }
                let self_ty = match &ss.self_ty {
                    Some(t) => Some(
                        p.resolve_g(t, &gnames)
                            .map_err(|e| format!("{}:1: {e}", it.line))?,
                    ),
                    None => None,
                };
                let mut blanket = false;
                let impl_of = match &ss.impl_of {
                    // (`impl Tr for Box<S>`: Box is not a struct; its methods are found by the self type, as for primitives)
                    Some(n) if Ty::prim(n).is_some() || n == "__array" || n == "__slice" || n == "__fnptr" || n == "__ptr" || n == "__never" || n.starts_with("__dyn_") || n == "str" || (n == "Box" && !p.struct_index.contains_key("Box")) => None,
                    // (`impl Vector for __m128i`: a vector type is not a struct either, unless the program's own)
                    Some(n) if crate::simd_sig::vector_name(n).is_some() && !p.struct_index.contains_key(n) => None,
                    Some(n) => match p.struct_index.get(n).copied().or_else(|| {
                        n.strip_prefix("#tuple").and_then(|k| k.parse().ok()).map(|k| p.tuple_base(k))
                    }).as_ref() {
                        Some(&sid) => Some(sid),
                        // A blanket impl (`impl<T: Display> Describe for T`): looked up as a method of any type
                        // (the fns lifted from closures inside it have no self: not looked up as methods)
                        None if ss.generics.iter().any(|g| &g.0 == n) => {
                            blanket = ss.has_self;
                            p.blanket_selfs.insert(n.clone());
                            None
                        }
                        None => {
                            return Err(format!("{}:1: cannot find struct `{n}` for impl", it.line));
                        }
                    },
                    None => None,
                };
                // (the fn `P::from#1` of a same-named trait impl is found by `from` too)
                let last = name.rsplit("::").next().unwrap().split('#').next().unwrap().to_string();
                // (`io::stdin()` / `mem::swap(..)` are the prelude's `__core_*`: make them findable by the name's tail)
                if let Some(short) = last.strip_prefix("__core_") {
                    let short = short.to_string();
                    p.add_to_group(short);
                }
                if blanket {
                    let id = p.names.len() as u32;
                    p.add_blanket(last.clone(), id);
                }
                p.add_to_group(last);
                p.index.insert(name.clone(), p.names.len() as u32);
                p.names.push(name.clone());
                p.item_of.push((!ss.is_extern).then_some(ii as u32));
                if !ss.preds.is_empty() {
                    p.fn_preds.insert(p.sigs.len() as u32, ss.preds.clone());
                }
                if !ss.hr_outlives.is_empty() && !ss.is_extern {
                    p.hr_outlives.insert(ii as u32, ss.hr_outlives.clone());
                }
                // (closure `call`s take their parent's parameters: not their own)
                if ii < user && !ss.generics.is_empty() && !cnames.contains(name) {
                    pending_sized.push((p.sigs.len() as u32, ii, ss.generics.clone(), ss.own_unsized.clone()));
                }
                // (those declared `?Sized` of any fn's, the impl's included: `impl<T: ?Sized> From<&T> for NonNull<T>`)
                if !ss.generics.is_empty() && !cnames.contains(name) {
                    let ig: &[String] = match it.kind {
                        crate::lexer::ItemKind::ImplMember(h) => sums.get(h as usize).map_or(&[], |h| &h.adt_unsized),
                        _ => &[],
                    };
                    let n_impl = match it.kind {
                        crate::lexer::ItemKind::ImplMember(h) => sums.get(h as usize).map_or(0, |h| h.impl_generics.len()),
                        _ => 0,
                    };
                    let mut un: Vec<usize> = ig.iter().filter_map(|n| ss.generics[..n_impl.min(ss.generics.len())].iter().position(|g| &g.0 == n)).collect();
                    un.extend(ss.own_unsized.iter().filter_map(|n| ss.generics.iter().rposition(|g| &g.0 == n)));
                    if !un.is_empty() {
                        p.fn_maybe_unsized.insert(p.sigs.len() as u32, un);
                    }
                }
                if ss.track_caller {
                    // (the program's entry cannot be: rustc's error, as `async fn main`'s is (E0752's neighbour))
                    // (not under `--test`, whose entry is the harness's: the crate's main is a fn there, as rustc's)
                    if native_main && ii < user && name == "main" && (ss.is_main || resolved_entry) {
                        return Err(format!("{}:1: `main` function is not allowed to be `#[track_caller]`", it.line));
                    }
                    p.track_caller.insert(p.sigs.len() as u32);
                }
                p.sigs.push(FnSig {
                    params,
                    ret,
                    symbol: format!("{}{sym_suffix}", if resolved_entry { "main" } else { ss.symbol.as_str() }),
                    is_extern: ss.is_extern,
                    extern_rust: ss.extern_rust,
                    variadic: ss.variadic,
                    is_main: ss.is_main || resolved_entry,
                    impl_of,
                    has_self: ss.has_self,
                    generics: ss.generics.clone(),
                    trait_of: ss.trait_of.clone(),
                    has_body: ss.has_body,
                    impl_trait: ss.impl_trait.clone(),
                    self_ty,
                    export: ss.export,
                    panic_handler: ss.panic_handler,
                    ret_from: ss.ret_from,
                    is_unsafe: ss.is_unsafe,
                    is_const: ss.is_const,
                    regions: p.alias_spliced(&ss).or_else(|| ss.regions.as_deref().cloned()).map(|r| {
                        let mut r = r;
                        // Keep the reference's own region and use the associated
                        // definition's written regions for its referent.
                        for (i, codes) in borrowed_assoc_regions {
                            if let Some(slots) = r.slots.get_mut(i)
                                && matches!(slots.as_slice(), [_, crate::types::R_ELIDED_ADT])
                            {
                                slots.truncate(1);
                                slots.extend_from_slice(codes);
                            }
                        }
                        // (a result that is a projection: the slots of its part that is the result's type, the value
                        // its impl gives (`<&'b &'a () as ToArg<&'b str>>::Arg` with `type Arg = T;`: `&'b str`'s))
                        if !r.ret_proj.is_empty() && r.slots.last().is_some_and(|l| l.as_slice() == [crate::types::R_UNKNOWN]) {
                            if let Some(codes) = p.proj_ret_codes(&ss.ret, ret, &r.ret_proj, &gnames) {
                                if let Some(l) = r.slots.last_mut() {
                                    *l = codes;
                                }
                            }
                        }
                        // (what bounds on types imply of their parts, where no path the part is in is a type alias
                        // (`Erased<'a>: 'static` with `type Erased<'a> = ();` says nothing of 'a))
                        if !r.derived.is_empty() || !r.derived_ty.is_empty() {
                            // (a path names only types with lifetime arguments, so never a type parameter, even one
                            // that shadows a type alias's name)
                            let alias = |paths: &str| paths.split(',').any(|n| p.aliases.contains_key(n));
                            // (what a projection's trait may ask of its self type, `#proj:Tr`: kept, for the calls
                            // to decide by the trait's impls (regionck's rg_call))
                            let mut proj = vec![];
                            for (paths, a, c) in std::mem::take(&mut r.derived) {
                                if let Some(rest) = paths.strip_prefix("#proj:") {
                                    // (but where the lifetime is inside an alias, which may erase it: `<Erased<'a> as
                                    // Tr>::Ty` with `type Erased<'a> = ()`)
                                    if !rest.split_once('#').is_some_and(|(_, ps)| alias(ps)) {
                                        proj.push((paths, a, c));
                                    }
                                } else if !alias(&paths) && !r.outlives.contains(&(a, c)) {
                                    r.outlives.push((a, c));
                                }
                            }
                            r.derived = proj;
                            for (paths, t, c) in std::mem::take(&mut r.derived_ty) {
                                if !alias(&paths) && !r.ty_outlives.contains(&(t.clone(), c)) {
                                    r.ty_outlives.push((t, c));
                                }
                            }
                        }
                        std::sync::Arc::new(r)
                    }),
                });
                if p.edition < 2021 {
                    let f = p.sigs.last_mut().unwrap();
                    if let Some(r) = f.regions.as_mut().and_then(std::sync::Arc::get_mut) {
                        for ((syn, ty), slots) in ss.params.iter().zip(&mut f.params).chain(std::iter::once((&ss.ret, &mut f.ret))).zip(&mut r.slots) {
                            bare_sig_lifetimes(&p.aliases, syn, ty, slots, &r.lts);
                        }
                    }
                }
                if ss.panic_handler {
                    p.panic_handler = Some(p.names.len() as u32 - 1);
                }
                if let Some(tr) = &ss.trait_of {
                    p.traits
                        .entry(tr.clone())
                        .or_default()
                        .push(p.names.len() as u32 - 1);
                }
            }
            for (k, c) in sm.closures.iter().enumerate() {
                let fid = first + sm.fns.len() as u32 + k as u32;
                let sid = p.struct_index[&c.name];
                let gnames: Vec<&str> = c.generics.iter().map(|g| g.as_str()).collect();
                let ret_ann = match &c.ret_ann {
                    Some(t) => Some(
                        p.resolve_g(t, &gnames)
                            .map_err(|e| format!("{}:1: {e}", it.line))?,
                    ),
                    None => None,
                };
                p.closures.insert(
                    fid,
                    ClosureDef {
                        parent: first,
                        k: k as u32,
                        sid,
                        captures: c.fields.iter().map(|f| f.0.clone()).collect(),
                        // (from edition 2021, a shared reference used only through a deref is held by value)
                        by_move: c.by_move || (p.edition >= 2021 && !c.moved.is_empty() && c.moved.iter().zip(&c.deref).all(|(m, d)| *m || *d)),
                        moved: if p.edition >= 2021 { c.moved.iter().zip(c.deref.iter().chain(std::iter::repeat(&false))).map(|(m, d)| *m || *d).collect() } else { c.moved.clone() },
                        consumed_params: c.consumed_params.clone(),
                        n_parent: c.n_parent as usize,
                        ret_ann,
                        fake_reads: c.fake_reads.clone(),
                        mutated: c.mutated.clone(),
                        param_caps: c.param_caps.clone(),
                    },
                );
                p.closure_by.insert((first, k as u32), fid);
                p.closure_of_struct.insert(sid, fid);
            }
            if let Some(tr) = &sm.trait_decl {
                p.traits.entry(tr.clone()).or_default();
                if ii < user {
                    p.user_traits.insert(tr.clone());
                }
                if let Some((_, ms)) = sm.trait_generics.iter().find(|g| g.0 == "#marker_supers") {
                    p.trait_marker_supers.insert(tr.clone(), ms.clone());
                }
                if let Some((tps, sups)) = sm.trait_generics.iter().find(|g| g.0 == "#supers_binds").and_then(|g| g.1.split_first()) {
                    let tps: Vec<String> = tps.split(',').filter(|x| !x.is_empty()).map(String::from).collect();
                    p.trait_super_binds.insert(tr.clone(), (tps, sups.to_vec()));
                }
                if let Some((_, ls)) = sm.trait_generics.iter().find(|g| g.0 == crate::types::LT_SUPERS) {
                    if let Some((lts, sups)) = ls.split_first() {
                        let lts: Vec<String> = lts.split(',').filter(|l| !l.is_empty()).map(|l| l.to_string()).collect();
                        p.trait_lt_supers.insert(tr.clone(), (lts, sups.to_vec()));
                    }
                }
                if let Some((_, so)) = sm.trait_generics.iter().find(|g| g.0 == crate::types::SELF_OUTLIVES) {
                    p.trait_self_outlives.insert(tr.clone(), so.clone());
                }
                if let Some(header) = sm.hdr_regions.as_deref().filter(|h| !h.ty_outlives.is_empty()) {
                    let defaults: Vec<_> = sm.trait_generics.iter().filter(|g| !g.0.starts_with('#')).enumerate().filter_map(|(i, (n, _))| {
                        let mut bounds = header.ty_outlives.iter().filter(|(name, _)| name == n).map(|(_, l)| *l);
                        let first = bounds.next()?;
                        bounds.all(|l| l == first).then_some((i, first))
                    }).collect();
                    if !defaults.is_empty() { p.trait_object_defaults.insert(tr.clone(), defaults); }
                }
                let params: Vec<_> = sm.trait_generics.iter().filter(|(name, _)| !name.starts_with('#')).map(|(name, _)| name.clone()).collect();
                p.trait_ngen.insert(tr.clone(), 1 + params.len());
                if !sm.adt_defaults.is_empty() {
                    p.trait_type_defaults.insert(tr.clone(), (p.edition, sm.adt_defaults.clone()));
                }
                if !params.is_empty() {
                    p.trait_params.insert(tr.clone(), params);
                }
            }
        }
        // (own parameters follow the impl's (impl_generics) or the trait's (`Self` and the trait's); one declared
        // `?Sized` whose other bounds imply Sized is sized: `T: Clone + ?Sized`, `T: Dup + ?Sized` with `trait Dup: Clone`)
        for (fid, ii, generics, own_unsized) in std::mem::take(&mut pending_sized) {
            let owner = match items[ii].kind {
                crate::lexer::ItemKind::ImplMember(h) => sums.get(h as usize).map_or(0, |h| h.impl_generics.len()),
                crate::lexer::ItemKind::TraitMember(h) => sums.get(h as usize).map_or(0, |h| 1 + h.trait_generics.iter().filter(|g| !g.0.starts_with('#')).count()),
                _ => 0,
            };
            let sized_by = |bs: &[String]| {
                bs.iter().any(|b| {
                    matches!(b.split('<').next().unwrap_or(b).trim().rsplit("::").next().unwrap_or(""), "Sized" | "Clone" | "Copy" | "Default" | "From" | "Into" | "TryFrom" | "TryInto" | "FromStr" | "FromIterator")
                        || p.bound_implies(b, &["Sized", "Clone", "Copy", "Default"], false, 0)
                })
            };
            let un: Vec<usize> = own_unsized.iter().filter_map(|n| generics.iter().rposition(|g| &g.0 == n)).filter(|&k| !sized_by(&generics[k].1)).collect();
            // (a const parameter is no type: `__const` among its bounds)
            let sz: Vec<usize> = (owner.min(generics.len())..generics.len()).filter(|k| !un.contains(k) && !generics[*k].1.iter().any(|b| b.starts_with(crate::types::CONST_GENERIC))).collect();
            if !sz.is_empty() {
                p.fn_sized_gens.insert(fid, sz);
            }
            if !un.is_empty() {
                p.fn_unsized_gens.insert(fid, un);
            }
        }
        p.peq = (0..p.names.len() as u32)
            .filter(|&i| {
                let n = &p.names[i as usize];
                n.ends_with("::eq") && n.contains("::<PartialEq<")
            })
            .collect();
        p.pord = (0..p.names.len() as u32)
            .filter(|&i| {
                let n = &p.names[i as usize];
                n.ends_with("::partial_cmp") && n.contains("::<PartialOrd<")
            })
            .collect();
        // (the trait arguments of the program's impls of its generic traits, for each of their methods, when they name
        // none of the impl's parameters: `impl Get<u64> for S`'s `get` is not `Get<u8>`'s (Cx::impl_targs_differ))
        for i in 0..p.names.len() {
            let Some(ii) = p.item_of.get(i).copied().flatten().map(|x| x as usize).filter(|&x| x < user) else { continue };
            let Some(crate::lexer::ItemKind::ImplMember(h)) = items.get(ii).map(|it| it.kind) else { continue };
            let Some(hs) = sums.get(h as usize).filter(|hs| hs.impl_trait.is_some() && !hs.impl_trait_args.is_empty()) else { continue };
            let gn: Vec<&str> = hs.impl_generics.iter().map(|g| g.0.as_str()).collect();
            if let (_, Some(args)) = impl_trait_of(&p, items, sums, ii, &gn) {
                if !args.iter().any(|&a| p.has_param(a)) {
                    p.impl_fn_targs.insert(i as u32, args);
                }
            }
        }
        // 4. Trait impls (from the summaries of the impl headers)
        // (traits with an impl for `&T` of a type parameter T)
        // (the traits of `impl<T> Tr for &T` / `&mut T` (whether mut), and of `impl<T> Tr for T`)
        let mut ref_blankets: HashSet<(String, bool)> = Default::default();
        let mut bare_blankets: HashSet<String> = Default::default();
        // (the bare and reference blanket impls of each trait, by item: two with trait arguments overlap only when
        // their headers unify, `impl<B: U> SB<B> for B` and `impl<B: U> SB<B> for &B` do not, B is no &B)
        let mut blanket_items: FxMap<String, Vec<usize>> = Default::default();
        let heads_unify = |p: &Program, a: usize, b: usize| {
            if sums[a].impl_trait_args.is_empty() && sums[b].impl_trait_args.is_empty() {
                return true;
            }
            let key = |sm: &Summary| {
                let mut v = vec![sm.impl_self_ty.clone().unwrap_or(TySyn::Infer)];
                v.extend(sm.impl_trait_args.iter().cloned());
                let mut header = TySyn::Tuple(v);
                let generics = impl_unification_generics(sm);
                normalize_impl_header(p, &mut header, &generics);
                (header, generics)
            };
            let ((x, gx), (y, gy)) = (key(&sums[a]), key(&sums[b]));
            syn_unify(&x, &gx, &y, &gy, &mut vec![])
        };
        let mut blanket_overlaps = |p: &Program, tr: &String, ii: usize| {
            let l = blanket_items.entry(tr.clone()).or_default();
            let r = l.is_empty() || l.iter().any(|&k| heads_unify(p, k, ii));
            l.push(ii);
            r
        };
        // Impl items for Box, checked against blanket impls of the same trait after the loop.
        let mut box_impls: Vec<(String, usize, Option<TySyn>, Option<TySyn>)> = vec![];
        // (each bounded blanket impl's bounds on its self parameter, by trait: `impl<T: Parse> ParseQuote for T`)
        let mut blanket_bounds: FxMap<String, Vec<(usize, Vec<String>)>> = Default::default();
        let mut ref_box_impls: Vec<(String, usize, Ty)> = vec![];
        // Unbounded blankets record whether they cover unsized types. Other
        // impls record whether their self type is unsized.
        let mut unbounded_blankets: Vec<(String, usize, bool)> = vec![];
        let mut other_impls: Vec<(String, usize, bool)> = vec![];
        let trait_const_types: FxMap<&str, Vec<(usize, &str)>> = sums.iter().filter_map(|summary| {
            let name = summary.trait_decl.as_deref()?;
            let parameters: Vec<_> = summary.trait_generics.iter().filter(|(param, _)| !param.starts_with('#')).enumerate()
                .filter_map(|(index, (_, bounds))| {
                    let ty = declared_const_param(bounds)?;
                    Some((index, ty))
                }).collect();
            (!parameters.is_empty()).then_some((name, parameters))
        }).collect();
        for (ii, (it, sm)) in items.iter().zip(sums).enumerate() {
            let (Some(sn), Some(tr)) = (&sm.impl_self, &sm.impl_trait) else {
                continue;
            };
            if let Some(declarations) = trait_const_types.get(tr.as_str()) {
                for &(index, declared) in declarations {
                    if let Some(argument) = sm.impl_trait_args.get(index) {
                        p.check_named_const_argument(argument, declared, &|name| sm.impl_generics.iter().any(|g| g.0 == name))
                            .map_err(|error| format!("{}:1: {error}", it.line))?;
                    }
                }
            }
            if mixed_editions {
                p.edition = p.edition_of_item(ii, edition);
            }
            // A concrete implementation can overlap an unbounded blanket.
            if ii < user && !sm.impl_generics.iter().any(|g| g.0 == *sn) {
                let unsized_self = matches!(sm.impl_self_ty, Some(TySyn::Slice(_) | TySyn::Str | TySyn::Dyn(_)));
                other_impls.push((tr.clone(), it.line, unsized_self));
            }
            // (comparison impls with a right-hand type and impls for arrays / slices are not counted: `==` picks the fn)
            // (an impl for a trait object, `impl<A, R> Tr for dyn Fn(A) -> R`: by the object's trait's name; one with no
            // parameters by the object as written)
            if sn.starts_with("__dyn_") {
                if let Some(TySyn::Dyn(d)) = &sm.impl_self_ty {
                    // (whether its object writes a lifetime other than 'static: the header's regions say, as the
                    // text the summary keeps of the object does not)
                    let any_lt = !sm.hdr_regions.as_deref().is_some_and(|r| r.self_slots.first() == Some(&crate::types::R_STATIC));
                    if sm.impl_generics.is_empty() {
                        p.dyn_impls_exact.insert((tr.clone(), dyn_first(d)));
                        if any_lt {
                            p.dyn_impls_lt.insert((tr.clone(), dyn_first(d)));
                        }
                    } else {
                        let first = d.split('+').next().unwrap_or(d).trim();
                        let name = first.split(|c: char| c == '(' || c == '<').next().unwrap_or(first).trim();
                        p.dyn_impls.insert((tr.clone(), name.rsplit("::").next().unwrap_or(name).to_string()));
                        if any_lt {
                            p.dyn_impls_lt.insert((tr.clone(), name.rsplit("::").next().unwrap_or(name).to_string()));
                        }
                    }
                }
            }
            if tr.starts_with("PartialEq<") || tr.starts_with("PartialOrd<") || sn == "__array" || sn == "__slice" || sn.starts_with("__dyn_") {
                // (`impl BufRead for &[u8]`: remembered for whether bounds hold)
                if sn == "__slice" && matches!(sm.impl_self_ty, Some(TySyn::Ref(false, _))) && !tr.contains('<')
                    // The typed reference impl below handles `&[SocketAddr]` and its element type.
                    && !(ii >= user && matches!(tr.as_str(), "ToSocketAddrs" | "__p_ToSocketAddrs"))
                {
                    p.ref_slice_traits.insert(tr.clone());
                }
                // (`impl<T> Tr for [T] {}` of a trait of the program's: its default methods are the slice's)
                if (sn == "__array" || sn == "__slice") && !matches!(sm.impl_self_ty, Some(TySyn::Ref(..))) && p.traits.contains_key(tr) {
                    let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    if let Some(t) = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok()) {
                        p.slice_impls.push((t, tr.clone(), gn.len(), sm.impl_generics.iter().map(|g| g.1.clone()).collect()));
                    }
                }
                // (`impl<'a, T> Tr for &'a [T; 3]` of a trait of the program's: the self type with the impl's
                // parameters, matched against a type for bounds)
                if (sn == "__array" || sn == "__slice") && matches!(sm.impl_self_ty, Some(TySyn::Ref(..))) && !tr.contains('<') && p.traits.contains_key(tr) {
                    let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    if let Some(t) = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok()) {
                        p.ref_impl_pats.push((t, tr.clone(), gn.len(), sm.impl_generics.iter().map(|g| g.1.clone()).collect()));
                    }
                }
                // (and one for the slice or array itself: its trait's default methods, as prim_impls' are)
                if (sn == "__array" || sn == "__slice") && !matches!(sm.impl_self_ty, Some(TySyn::Ref(..))) && !tr.contains('<') && p.traits.contains_key(tr) {
                    let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    if let Some(t) = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok()) {
                        p.slice_impl_pats.push((t, tr.clone(), gn.len()));
                    }
                }
                // Generic trait impls for arrays, slices and objects supply trait arguments to inherited methods.
                if (matches!(sn.as_str(), "__array" | "__slice") || sn.starts_with("__dyn_"))
                    && !sm.impl_trait_args.is_empty() && p.traits.contains_key(tr)
                {
                    let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    let st = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok());
                    let args: Option<Vec<Ty>> = sm.impl_trait_args.iter().map(|a| p.resolve_g(a, &gn).ok()).collect();
                    if let (Some(st), Some(args)) = (st, args) {
                        if sm.impl_trait_lts {
                            p.impl_targs_lts.insert((tr.clone(), st));
                        }
                        p.impl_targs.entry(tr.clone()).or_default().push((st, args, gn.len()));
                        p.impl_targ_bounds.entry(tr.clone()).or_default().push(sm.impl_generics.iter().map(|g| g.1.clone()).collect());
                    }
                }
                continue;
            }
            // (marker traits the compiler knows without a declaration: `unsafe impl Send for P {}`)
            if matches!(tr.as_str(), "Send" | "Sync" | "UnwindSafe" | "RefUnwindSafe" | "Unpin") {
                // (the self type must still name known types: `unsafe impl Send for Foo<T> {}` without `<T>`)
                if let Some(st) = &sm.impl_self_ty {
                    let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    p.resolve_g(st, &gn).map_err(|e| format!("{}:1: {e}", it.line))?;
                }
                if let Some(&sid) = p.struct_index.get(sn) {
                    p.impls.insert((sid, tr.clone()));
                }
                continue;
            }
            if !p.traits.contains_key(tr) {
                return Err(format!("{}:1: cannot find trait `{tr}`", it.line));
            }
            // (the trait's arguments name types: `impl Generic<Type> for S` without a `Type`)
            {
                let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                for a in sm.impl_trait_args.iter().chain(sm.impl_self_ty.as_ref()) {
                    if let Err(e) = p.resolve_g(a, &gn) {
                        if e.starts_with("cannot find type") || const_eval_err(&e) {
                            return Err(format!("{}:1: {e}", it.line));
                        }
                    }
                }
                if !sm.impl_trait_args.is_empty() {
                    let st = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok());
                    let args: Option<Vec<Ty>> = sm.impl_trait_args.iter().map(|a| p.resolve_g(a, &gn).ok()).collect();
                    if let (Some(st), Some(args)) = (st, args) {
                        // (one std's blanket impls give already, E0119: `impl<T, U: Into<T>> TryFrom<U> for T` with the
                        // program's `impl From<U> for T`, `impl<T> AsRef<T> for Box<T>`. The reflexive `From<S> for S` /
                        // `TryFrom<S> for S` below; a self type written with a path is another crate's)
                        let from_too = || {
                            sums.iter().any(|o| o.impl_trait.as_deref() == Some("From") && o.impl_self_ty == sm.impl_self_ty && o.impl_trait_args == sm.impl_trait_args)
                        };
                        let arg0 = sm.impl_trait_args.first();
                        let boxed_syn = matches!((&sm.impl_self_ty, arg0), (Some(TySyn::App(b, xs)), Some(a)) if b == "Box" && xs.len() == 1 && xs[0] == *a);
                        let std_has = !sm.impl_self_path
                            && match (tr.as_str(), args.as_slice()) {
                                ("TryFrom", [a]) => *a != st && from_too(),
                                ("AsRef", [a]) => st == Ty::Box(intern(*a)) && boxed_syn,
                                _ => false,
                            };
                        if std_has && ii < user {
                            return Err(format!("{}:1: conflicting implementations of trait `{tr}<{}>` for type `{}` (E0119)", it.line, p.tn(args[0]), p.tn(st)));
                        }
                        if sm.impl_trait_lts {
                            p.impl_targs_lts.insert((tr.clone(), st));
                        }
                        p.impl_targs.entry(tr.clone()).or_default().push((st, args, gn.len()));
                        p.impl_targ_bounds.entry(tr.clone()).or_default().push(sm.impl_generics.iter().map(|g| g.1.clone()).collect());
                    }
                }
            }
            // (`impl From<S> for S` / `impl TryFrom<S> for S`: std's `impl<T> From<T> for T`, and the TryFrom it gives,
            //  already cover it (E0119))
            // (not `impl From<TokenStream> for proc_macro::TokenStream`: a path names another crate's type, proc-macro2)
            if (tr == "From" || tr == "TryFrom") && !sm.impl_self_path && sm.impl_trait_args.len() == 1 && sm.impl_self_ty.as_ref() == Some(&sm.impl_trait_args[0]) {
                return Err(format!("{}:1: conflicting implementations of trait `{tr}<{sn}>` for type `{sn}` (E0119)", it.line));
            }
            // Trait impls for primitive types (`impl Tr for u32`)
            // (`impl Hash for str`: str is kept as a built-in type too)
            if matches!(sn.as_str(), "__fnptr" | "__ptr" | "__never") {
                // (a std trait for a fn pointer / raw pointer / `!`: none of them is local (E0117))
                const STD: &[&str] = &["Display", "Debug", "Clone", "Copy", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Default", "Drop", "Iterator", "From", "Into", "Add", "Sub", "Mul", "Div", "Deref", "Send", "Sync", "Fn", "FnMut", "FnOnce"];
                if STD.contains(&tr.as_str()) {
                    return Err(format!("{}:1: only traits defined in the current crate can be implemented for arbitrary types (E0117)", it.line));
                }
                let t = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &[]).ok());
                p.fnptr_impls.insert((t, tr.clone()));
                continue;
            }
            // (`impl Tr for &i32` / `impl Tr for &S`: the reference type implements Tr)
            if let Some(TySyn::Ref(..)) = &sm.impl_self_ty {
                if let Some(t) = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &[]).ok()) {
                    p.ref_impls.insert((t, tr.clone()));
                } else {
                    // (one with the impl's parameters, `impl<T> Tr for &ScopedClosure<'_, T>`: its self type as a
                    // pattern, matched against a type for bounds)
                    let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    if let Some(t) = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok()) {
                        if !matches!(t, Ty::Ref(_, Ty::Param(_))) {
                            p.ref_impl_pats.push((t, tr.clone(), gn.len(), sm.impl_generics.iter().map(|g| g.1.clone()).collect()));
                        }
                    }
                }
            }
            // (and a vector type of core::arch, when the program has no type of the name: `impl Vector for __m128i`.
            // `__m128`, `__m128i`, `__m128d` and `v128` are one type here, so impls of a trait for two of them conflict)
            // (not `impl Tr for &__m128i`, which the reference implements: registered above)
            let vec_ty = crate::simd_sig::vector_name(sn).filter(|_| !p.struct_index.contains_key(sn.as_str()) && !matches!(sm.impl_self_ty, Some(TySyn::Ref(..))));
            if let Some(pt) = Ty::prim(sn).or((sn == "str").then_some(Ty::Str)).or((sn == "#tuple0").then_some(Ty::Unit)).or(vec_ty) {
                // (`impl Tr for &mut i32` is for the reference, registered above: not for i32 itself, which a bound
                // asks of (prim_ref_only); the method lookup still finds it from i32 (issue #2))
                if matches!(sm.impl_self_ty, Some(TySyn::Ref(..))) {
                    if !p.prim_impls.contains(&(pt, tr.clone())) {
                        p.prim_ref_only.insert((pt, tr.clone()));
                    }
                } else {
                    p.prim_ref_only.remove(&(pt, tr.clone()));
                }
                let dup = !p.prim_impls.insert((pt, tr.clone()));
                if impl_overlaps(&p, &mut self_tys, sums, user, ii, sn, tr, dup) {
                    return Err(format!(
                        "{}:1: conflicting implementations of trait `{tr}` for `{sn}`",
                        it.line
                    ));
                }
                continue;
            }
            // (`impl Tr for Box<S>`: a trait of that Box type, as for primitives; `impl<T> Tr for Box<T>` has no single type)
            if sn == "Box" && !p.struct_index.contains_key("Box") {
                // (one for a reference to a Box, `impl Tr for &Box<str>`, is a reference's, which a blanket impl of
                // `T` can also cover only when the reference meets its bounds)
                if !matches!(sm.impl_self_ty, Some(TySyn::Ref(..))) {
                    // A generic Box<T> may cover a downstream local type.
                    // A slice inside Box cannot make it local to that crate.
                    let st = sm.impl_self_ty.as_ref().and_then(|t| {
                        if sm.impl_generics.is_empty() {
                            return Some(t.clone());
                        }
                        let TySyn::App(_, args) = t else { return None };
                        let [TySyn::Slice(_)] = args.as_slice() else { return None };
                        let generics: Vec<_> = sm.impl_generics.iter().map(|g| g.0.clone()).collect();
                        Some(subst_tysyn(t, &generics, &vec![TySyn::Infer; generics.len()]))
                    });
                    // (a generic one for a Box of a trait object, `impl<I, O, E> Parser<I, O, E> for Box<dyn
                    // Parser<I, O, E> + '_>`: no single type either, but one that meets no closure bound (box_meets))
                    let of_dyn = sm.impl_self_ty.as_ref().filter(|t| st.is_none() && matches!(t, TySyn::App(_, args) if matches!(args.as_slice(), [TySyn::Dyn(_)])));
                    box_impls.push((tr.clone(), ii, st, of_dyn.cloned()));
                }
                if let Some(t) = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &[]).ok()) {
                    p.prim_impls.insert((t, tr.clone()));
                    // (`impl Tr for &Box<str>`: the reference implements Tr, as other references' impls say)
                    if matches!(t, Ty::Ref(..)) {
                        p.ref_impls.insert((t, tr.clone()));
                        ref_box_impls.push((tr.clone(), ii, t));
                    }
                } else if !matches!(sm.impl_self_ty, Some(TySyn::Ref(..))) {
                    // (one with the impl's parameters, `impl<T: Parse> Parse for Box<T>` (syn): its self type as a
                    //  pattern, matched against a type for bounds, as a reference's)
                    let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                    if let Some(t @ Ty::Box(_)) = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok()) {
                        p.ref_impl_pats.push((t, tr.clone(), gn.len(), sm.impl_generics.iter().map(|g| g.1.clone()).collect()));
                    }
                }
                continue;
            }
            // (`impl<T> Tr for T`, with or without members)
            // (`impl<T: B> Tr for &T` / `&mut T`: a blanket impl for the references. A call on `&X` that rustc's probe
            // takes it for runs its methods (#144, Program::ref_dispatch), except those that only forward to T's: a call
            // that reaches T's method through the deref runs the same code)
            let ref_of_param = matches!(&sm.impl_self_ty, Some(TySyn::Ref(_, i)) if matches!(&**i, TySyn::Named(n) if n == sn))
                && sm.impl_generics.iter().any(|g| g.0 == *sn);
            if ref_of_param {
                // (`impl<T> Foo for T` covers `&U` too; `&T` and `&mut T` are two types)
                let m = matches!(&sm.impl_self_ty, Some(TySyn::Ref(true, _)));
                let o = blanket_overlaps(&p, tr, ii);
                if (bare_blankets.contains(tr) || !ref_blankets.insert((tr.clone(), m))) && o {
                    return Err(format!("{}:1: conflicting implementations of trait `{tr}` for type `&{}_` (E0119)", it.line, if m { "mut " } else { "" }));
                }
                p.blanket_selfs.insert(sn.clone());
                p.blanket_traits.insert(tr.clone());
                p.note_ref_impl(items, sums, ii, sn, tr, m);
                continue;
            }
            if sm.impl_generics.iter().any(|g| g.0 == *sn) && matches!(sm.impl_self_ty, Some(TySyn::Named(_))) {
                // (`impl<T> Tr for T` with no bound and no where clause: every other impl of Tr overlaps it, E0119)
                if ii < user && sm.impl_generics.iter().any(|g| g.0 == *sn && g.1.is_empty()) && sm.where_types.is_empty() && sm.impl_trait_args.is_empty() {
                    unbounded_blankets.push((tr.clone(), it.line, sm.adt_unsized.contains(sn)));
                }
                let o = blanket_overlaps(&p, tr, ii);
                if (ref_blankets.contains(&(tr.clone(), false)) || ref_blankets.contains(&(tr.clone(), true))) && o {
                    return Err(format!("{}:1: conflicting implementations of trait `{tr}` for type `&_` (E0119)", it.line));
                }
                bare_blankets.insert(tr.clone());
                let bs = sm.impl_generics.iter().find(|g| g.0 == *sn).map(|g| g.1.clone()).unwrap_or_default();
                blanket_bounds.entry(tr.clone()).or_default().push((ii, if sm.where_types.is_empty() { bs } else { vec![] }));
                p.blanket_selfs.insert(sn.clone());
                p.blanket_traits.insert(tr.clone());
                // (whether every impl of the trait is a blanket impl that bounds its parameter by 'static, which its
                // header's regions say: an impl for a reference, a primitive or a fn pointer asks no such thing)
                if !p.static_blankets.contains_key(tr) {
                    let static_blanket = |o: &Summary| {
                        o.impl_self.as_ref().is_some_and(|on| {
                            o.impl_generics.iter().any(|g| g.0 == *on)
                                && matches!(&o.impl_self_ty, Some(TySyn::Named(n)) if n == on)
                                && o.hdr_regions.as_ref().is_some_and(|r| r.ty_outlives.iter().any(|(g, c)| g == on && *c == crate::types::R_STATIC))
                        })
                    };
                    let all = sums.iter().filter(|o| o.impl_trait.as_deref() == Some(tr.as_str())).all(static_blanket);
                    p.static_blankets.insert(tr.clone(), all);
                }
                // (one list of bounds per impl: `impl<T: A> Tr<u8> for T` and `impl<T: B> Tr<u16> for T` are two)
                let bs = sm.impl_generics.iter().find(|g| g.0 == *sn).map(|g| g.1.clone()).unwrap_or_default();
                p.blanket_bounds.entry(tr.clone()).or_default().push(bs);
                // (the trait's default methods are methods of every type)
                let ids: Vec<u32> = p.traits.get(tr).cloned().unwrap_or_default();
                for id in ids {
                    let sg = &p.sigs[id as usize];
                    if sg.has_self && sg.has_body {
                        let m = p.names[id as usize].rsplit("::").next().unwrap_or("").to_string();
                        p.add_blanket(m, id);
                    }
                }
                continue;
            }
            let Some(&sid) = p.struct_index.get(sn).or(sn.strip_prefix("#tuple").and_then(|k| k.parse().ok()).map(|k| p.tuple_base(k)).as_ref()) else {
                if p.blanket_selfs.contains(sn) {
                    continue;
                }
                return Err(format!("{}:1: cannot find type `{sn}`", it.line));
            };
            // (an impl for a reference does not count as an impl of the trait: only operators call `__ref_*`)
            if matches!(sm.impl_self_ty, Some(TySyn::Ref(..))) {
                continue;
            }
            // (a generic trait may have an impl per argument: `impl From<&str> for P` and `impl From<String> for P`)
            // (a trait with parameters, `impl Tr<u8> for S` and `impl Tr<u16> for S`, or self types that differ in their
            // arguments, `impl Tr for Vec<i32>` and `impl Tr for Vec<Box<i32>>`)
            let dup = !p.impls.insert((sid, tr.clone()));
            // (an impl for an instance, `impl A for W<u8>`: its self type, for the method lookup to tell W<u16> apart;
            // one it cannot read is for every instance)
            // (an alias of an instance too, `impl A for Alias`; and the bounds of the impl's parameters, `impl<T: Marker>
            // A for W<T>` is not for a W<i32> without `impl Marker for i32`)
            {
                let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                let resolved = sm.impl_self_ty.as_ref().and_then(|t| p.resolve_g(t, &gn).ok());
                let inst = matches!(resolved, Some(Ty::Struct(s)) if p.structs[s as usize].base.is_some());
                if inst || matches!(sm.impl_self_ty, Some(TySyn::App(..))) {
                    let st = resolved.unwrap_or(Ty::Param(0));
                    let bounds: Vec<(usize, String)> =
                        sm.impl_generics.iter().enumerate().flat_map(|(i, (_, bs))| bs.iter().map(move |b| (i, b.split('<').next().unwrap_or(b).trim().to_string()))).collect();
                    p.impl_selfs.entry((sid, tr.clone())).or_default().push((st, gn.len().max(1), bounds));
                }
            }
            // (all of its lifetimes 'static: `impl Copy for Foo<'static>`, `impl Copy for Foo<&'static u32>` (a path
            // written without lifetimes is no lifetime of its own). One with others (`impl<'b> Copy for Foo<'static,
            // 'b>`) is not followed: the borrow check would ask all of a copy's borrows to be 'static)
            if tr == "Copy" && sm.hdr_regions.as_ref().is_some_and(|r| r.self_slots.contains(&R_STATIC) && r.self_slots.iter().all(|&c| c == R_STATIC || c == R_ELIDED_ADT)) {
                p.static_copy.insert(sid);
            }

            if impl_overlaps(&p, &mut self_tys, sums, user, ii, sn, tr, dup)
                && !matches!(
                    tr.as_str(),
                    "From" | "TryFrom" | "Add" | "Sub" | "Mul" | "Div" | "Rem" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr"
                        | "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign" | "Extend" | "FromIterator" | "AsRef"
                )
            {
                return Err(format!(
                    "{}:1: conflicting implementations of trait `{tr}` for `{sn}`",
                    it.line
                ));
            }
        }
        if !p.ref_dispatch.is_empty() {
            p.note_ref_blankets();
        }

        // (an unbounded blanket impl and any other impl of its trait in the program)
        for (tr, bl, accepts_unsized) in &unbounded_blankets {
            if let Some(line) = other_impls.iter().filter(|(t, l, unsized_self)| t == tr && l != bl && (*accepts_unsized || !unsized_self)).map(|(_, l, _)| *l).min() {
                let at = line.max(*bl);
                return Err(format!("{at}:1: conflicting implementations of trait `{tr}` (E0119)"));
            }
        }
        // (`impl<T> Tr for T` and `impl Tr for Box<U>` overlap: Box<U> is one of the T, E0119)
        // (not one for `&T` / `&mut T`: a Box is no reference)
        // (not when each blanket has a bound that Box type cannot meet: syn's `impl<T: Parse> ParseQuote for T` beside
        // `impl ParseQuote for Box<Pat>`, with Pat no Parse)
        // If either header omits its arguments, it may be using trait parameter defaults.
        let box_heads_unify = |blanket: usize, boxed: usize| {
            sums[blanket].impl_trait_args.is_empty() || sums[boxed].impl_trait_args.is_empty() || heads_unify(&p, blanket, boxed)
        };
        let box_meets = |tr: &str, boxed: usize, st: &Option<TySyn>, of_dyn: &Option<TySyn>| {
            let unmet = |b: &String| match (st, of_dyn) {
                (Some(st), _) => bound_unmet_syn(b, st, sums, user),
                // (the generic impl for a Box of a trait object: only a closure bound, which says nothing of the
                // impl's own parameters)
                (None, Some(d)) => is_closure_bound(b) && bound_unmet_syn(b, d, sums, user),
                (None, None) => false,
            };
            blanket_bounds.get(tr).is_some_and(|bl| bl.iter().any(|(blanket, bs)| box_heads_unify(*blanket, boxed) && !bs.iter().any(unmet)))
        };
        if let Some((tr, item, ..)) = box_impls.iter().find(|(tr, item, st, of_dyn)| box_meets(tr, *item, st, of_dyn)) {
            let line = items[*item].line;
            return Err(format!("{line}:1: conflicting implementations of trait `{tr}` for type `Box<_>`"));
        }
        // (and `impl Tr for &Box<S>` when the reference meets the blanket impl's bounds, or may: `impl<T: Marker> Tr for
        // T` with `impl Marker for &Box<S>`)
        if let Some((tr, item, _)) = ref_box_impls.iter().find(|(tr, item, t)| {
            blanket_bounds.get(tr).is_some_and(|bl| bl.iter().any(|(blanket, _)| box_heads_unify(*blanket, *item)))
                && !matches!(p.blanket_certainty(*t, tr), Certainty::No)
        }) {
            let line = items[*item].line;
            return Err(format!("{line}:1: conflicting implementations of trait `{tr}` for type `&Box<_>` (E0119)"));
        }
        // A derive counts as an impl (Clone / Copy and so on: the content is always a bit copy, so no body is needed)
        for sm in sums {
            for (tn, ds) in &sm.derives {
                if let Some(&sid) = p.struct_index.get(tn) {
                    for d in ds {
                        p.impls.insert((sid, d.clone()));
                        p.derived.entry(sid).or_default().push(d.clone());
                        if d == "PartialEq" {
                            p.derived_peq.insert(sid);
                        }
                    }
                }
            }
        }
        // (E0204: `Copy` for a type of the program's with a field that is not: derived, at the type's name; an
        // `impl Copy for S {}`, at its self type. A field of the type's parameter is Copy where the derive bounds the
        // parameter, and where the impl's own parameter for it has a bound or a where clause)
        for (ii, sm) in sums.iter().enumerate().take(user) {
            let not_copy = |p: &Program, sid: u32, args: Option<&[TySyn]>, own_gen: &[(String, Vec<String>)]| {
                let s = &p.structs[sid as usize];
                let fields: Vec<Ty> = if s.is_enum { s.variants.iter().flat_map(|v| v.fields.iter().map(|f| f.1)).collect() } else { s.fields.iter().map(|f| f.1).collect() };
                // (std's `PhantomData<T>` is Copy for every T, `ManuallyDrop<T>` when T is: the prelude's are not
                // written so)
                fn copy(p: &Program, t: Ty) -> bool {
                    match t {
                        Ty::Struct(sid) => match p.structs[p.base_of(sid) as usize].name.as_str() {
                            "PhantomData" => true,
                            "ManuallyDrop" => p.structs[sid as usize].args.iter().all(|&a| copy(p, a)),
                            _ => p.implements(t, "Copy"),
                        },
                        _ => p.implements(t, "Copy"),
                    }
                }
                fields.into_iter().any(|t| match t {
                    Ty::Param(k) => args.and_then(|a| a.get(k as usize)).is_some_and(|a| matches!(a, TySyn::Named(n) if own_gen.iter().any(|g| g.0 == *n && g.1.is_empty()))),
                    t => !p.has_param(t) && !copy(p, t),
                })
            };
            let e = |n: &str| format!("{}:1: \u{5}{}\u{5}the trait `Copy` cannot be implemented for this type (E0204)", items[ii].line, n.rsplit("::").next().unwrap_or(n));
            // (E0184: `Copy` for a type with a Drop impl)
            let dtor = |p: &Program, n: &str| p.struct_index.get(n).is_some_and(|&sid| p.impls.contains(&(sid, "Drop".to_string())));
            let e184 = |n: &str| format!("{}:1: \u{5}{}\u{5}the trait `Copy` cannot be implemented for this type; the type has a destructor (E0184)", items[ii].line, n.rsplit("::").next().unwrap_or(n));
            for (tn, ds) in &sm.derives {
                if ds.iter().any(|d| d == "Copy") && p.struct_index.get(tn).is_some_and(|&sid| not_copy(&p, sid, None, &[])) {
                    return Err(e(tn));
                }
                if ds.iter().any(|d| d == "Copy") && dtor(&p, tn) {
                    return Err(e184(tn));
                }
            }
            if let (Some("Copy"), Some(sn)) = (sm.impl_trait.as_deref(), &sm.impl_self) {
                let args = match &sm.impl_self_ty {
                    Some(TySyn::App(_, a)) => Some(a.as_slice()),
                    _ => None,
                };
                let own_gen = if sm.where_types.is_empty() { sm.impl_generics.as_slice() } else { &[] };
                if p.struct_index.get(sn).is_some_and(|&sid| not_copy(&p, sid, args, own_gen)) {
                    return Err(e(sn));
                }
                if dtor(&p, sn) {
                    return Err(e184(sn));
                }
            }
        }
        let header = |ii: usize| match items.get(ii).map(|it| it.kind) {
            Some(crate::lexer::ItemKind::ImplMember(h)) => Some(h as usize),
            _ => None,
        };
        let impl_regions = |ii: u32| {
            let i = ii as usize;
            sums.get(header(i).unwrap_or(i)).and_then(|s| s.hdr_regions.as_deref())
        };
        // (a trait's method or its impl's whose result captures every lifetime in scope: an `async fn`'s future (also
        // a written `impl Future<Output = T>`, kept as one), or an `impl Trait` (E0195's early_mismatch))
        let captures_all = |s: &FnSig| {
            matches!(s.ret, Ty::Struct(x) if p.is_async_fut(x)) || s.ret_from & (crate::types::OPAQUE_FROM | 1 << 63) == crate::types::OPAQUE_FROM
        };
        // Whether the required methods are implemented (codegen makes the bodies of derived ones)
        let derived: HashSet<(u32, String)> = sums
            .iter()
            .flat_map(|sm| sm.derives.iter())
            .filter_map(|(tn, ds)| p.struct_index.get(tn).map(|&sid| (sid, ds)))
            .flat_map(|(sid, ds)| ds.iter().map(move |d| (sid, d.clone())))
            .collect();
        // (E0195 for the methods of an impl of a type that is not a struct (`impl<'a> Foo<'a> for &'a isize`), which
        // the loop below does not reach: the method's own early-bound lifetimes are the trait's)
        {
            for (mi, ms) in p.sigs.iter().enumerate() {
                let (Some(tr), None, true) = (ms.impl_trait.as_deref(), ms.impl_of, ms.has_body) else { continue };
                let Some(ii) = p.item_of[mi] else { continue };
                if ii as usize >= user {
                    continue;
                }
                let m = p.names[mi].rsplit("::").next().unwrap_or("").split('#').next().unwrap_or("");
                // (an impl of a reference names its methods `__ref_m`)
                // (the declaration of the same name first: a method may be named `__ref_m` itself)
                let decl_name = |d: u32| p.names[d as usize].rsplit("::").next().unwrap_or("");
                let ds = p.traits.get(tr).map(|v| v.as_slice()).unwrap_or(&[]);
                let found = ds.iter().find(|&&d| decl_name(d) == m).or_else(|| ds.iter().find(|&&d| m.strip_suffix(decl_name(d)).is_some_and(|pre| pre.starts_with("__") && pre.ends_with('_'))));
                let Some(&d) = found else { continue };
                let m = p.names[d as usize].rsplit("::").next().unwrap_or(m);
                let ds = &p.sigs[d as usize];
                if let Some(e) = early_mismatch(ds, ms, m, (captures_all(ds), captures_all(ms))) {
                    return Err(format!("{}:1: {e}", items[ii as usize].line));
                }
                if let Some(at) = sig_incompatible(&p, ds, ms, tr, impl_regions(ii), user as u32) {
                    return Err(format!("{}:1: \u{6}{at}\u{6}method `{m}` has an incompatible type for trait `{tr}` (E0053)", items[ii as usize].line));
                }
            }
        }
        // (an impl's method whose `impl Trait` result captures more of its arguments' lifetimes than the trait's
        // declaration's, captures_more: of any impl, `impl Trait for ()` too, which the loops around do not all reach)
        for (mi, ms) in p.sigs.iter().enumerate() {
            if ms.ret_from & (crate::types::OPAQUE_FROM | 1 << 63) != crate::types::OPAQUE_FROM || !ms.has_body {
                continue;
            }
            let (Some(tr), Some(ii)) = (ms.impl_trait.as_deref(), p.item_of[mi]) else { continue };
            if ii as usize >= user {
                continue;
            }
            let m = p.names[mi].rsplit("::").next().unwrap_or("").split('#').next().unwrap_or("");
            let decl_name = |d: u32| p.names[d as usize].rsplit("::").next().unwrap_or("");
            let Some(&d) = p.traits.get(tr).and_then(|ds| ds.iter().find(|&&d| decl_name(d) == m)) else { continue };
            if captures_more(&p.sigs[d as usize], ms) {
                return Err(format!("{}:1: return type captures more lifetimes than trait definition", items[ii as usize].line));
            }
        }
        for (sid, tr) in &p.impls {
            if derived.contains(&(*sid, tr.clone())) {
                continue;
            }
            let Some(decls) = p.traits.get(tr) else {
                continue;
            }; // derived built-in traits
            for &d in decls {
                let m = p.names[d as usize].rsplit("::").next().unwrap();
                // (Display / Debug methods are `S::<Display>::fmt`)
                let found = if matches!(tr.as_str(), "Display" | "Debug") {
                    p.index
                        .contains_key(&format!("{}::<{tr}>::{m}", p.structs[*sid as usize].name))
                } else {
                    p.method(*sid, m).is_some()
                };
                // (the impl's method against the trait's: the number of parameters (E0050) and the kind of receiver (E0053))
                if !matches!(tr.as_str(), "Display" | "Debug") {
                    if let Some(mi) = p.method(*sid, m).filter(|&mi| p.sigs[mi as usize].impl_trait.as_deref() == Some(tr.as_str()) && mi != d) {
                        let (ds, ms) = (&p.sigs[d as usize], &p.sigs[mi as usize]);
                        let line = p.item_of[mi as usize].map_or(String::new(), |ii| format!("{}:1: ", items[ii as usize].line));
                        // (E0185 / E0186: a receiver on one side only)
                        if ds.has_self != ms.has_self {
                            return Err(receiver_mismatch(&line, m, if ms.has_self { ms } else { ds }, ms.has_self));
                        }
                        if ds.params.len() != ms.params.len() && ds.has_self == ms.has_self {
                            return Err(format!(
                                "{line}method `{m}` has {} parameters but the declaration in trait `{tr}::{m}` has {} (E0050)",
                                ms.params.len(),
                                ds.params.len()
                            ));
                        }
                        let kind = |prog: &Program, t: Ty| match t {
                            Ty::Ref(false, _) => 1,
                            Ty::Ref(true, _) => 2,
                            Ty::Box(_) => 3,
                            Ty::Struct(x) if prog.structs[prog.base_of(x) as usize].name == "Pin" => 4,
                            _ => 0,
                        };
                        // Plain `self` has the impl's complete Self type, which can itself be a receiver wrapper.
                        let at = (ds.has_self && ms.has_self && {
                            let declared = ds.params[0];
                            let implemented = ms.params[0];
                            if let Ty::Param(slot) = declared
                                && ds.generics.get(slot as usize).is_some_and(|(name, _)| name == "Self")
                                && let Some(self_ty) = ms.self_ty
                            {
                                implemented != self_ty
                            } else {
                                kind(&p, declared) != kind(&p, implemented)
                            }
                        }).then(|| "p0".to_string());
                        if let Some(at) = at.or_else(|| sig_incompatible(&p, ds, ms, tr, p.item_of[mi as usize].and_then(impl_regions), user as u32)) {
                            return Err(format!("{line}\u{6}{at}\u{6}method `{m}` has an incompatible type for trait `{tr}` (E0053)"));
                        }
                        // (E0195: the method's own lifetimes that bounds make early-bound, and how many bounds each has,
                        // are the trait's: `fn bar<'a, 'b: 'a>` in the trait, `fn bar<'a, 'b>` in the impl)
                        if let Some(e) = early_mismatch(ds, ms, m, (captures_all(ds), captures_all(ms))) {
                            return Err(format!("{line}{e}"));
                        }
                        // (a parameter's reference the trait leaves to the caller (elided, or the method's own lifetime)
                        // that the impl ties to one of its header's (`fn next(&'a mut self)`): less general, E0308)
                        if let Some(mr) = ms.regions.as_deref().filter(|r| r.outer > 0) {
                            let dr = ds.regions.as_deref();
                            for (i, (&dt, &mt)) in ds.params.iter().zip(&ms.params).enumerate() {
                                if !(matches!(dt, Ty::Ref(..)) && matches!(mt, Ty::Ref(..))) {
                                    continue;
                                }
                                let dc = dr.and_then(|r| r.slots.get(i)).and_then(|s| s.first().copied()).unwrap_or(crate::types::R_ELIDED);
                                let free = dc == crate::types::R_ELIDED || dr.is_some_and(|r| dc >= r.outer && (dc as usize) < r.lts.len());
                                if free && mr.slots.get(i).and_then(|s| s.first()).is_some_and(|&c| c < mr.outer) {
                                    return Err(format!("{line}method not compatible with trait: lifetime mismatch in `{m}` of `{tr}` (E0308)"));
                                }
                            }
                        }
                    }
                }
                if !p.sigs[d as usize].has_body && !found {
                    let sn = &p.structs[*sid as usize].name;
                    // (the line of the impl block)
                    let line = sums
                        .iter()
                        .position(|sm| sm.impl_trait.as_deref() == Some(tr.as_str()) && sm.impl_self.as_deref() == Some(sn.as_str()))
                        .map_or(String::new(), |ii| format!("{}:1: ", items[ii].line));
                    return Err(format!("{line}not all trait items implemented, missing: `{m}` in `impl {tr} for {sn}`"));
                }
            }
        }
        // (E0407: a method of a trait impl that the trait does not declare; for the program's own traits)
        let user_traits: FxSet<&str> = sums[..user].iter().filter_map(|sm| sm.trait_decl.as_deref()).collect();
        if !user_traits.is_empty() {
            for (fi, s) in p.sigs.iter().enumerate() {
                let Some(tr) = s.impl_trait.as_deref() else { continue };
                // (`impl Tr<u8> for S`: the trait's own name)
                let tr = tr.split('<').next().unwrap_or(tr).trim();
                let Some(ii) = p.item_of[fi] else { continue };
                if ii as usize >= user || !user_traits.contains(tr) {
                    continue;
                }
                // (the internal names of overloads `get#1` and of impls for references `__ref_foo`: the method's own)
                let m = p.names[fi].rsplit("::").next().unwrap_or("");
                // (only a number's `#`: `r#trait` is a raw name)
                let m = m.rsplit_once('#').filter(|(_, n)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())).map_or(m, |(a, _)| a);
                // (`__ref_foo` is the generated name of an impl for a reference; a method the trait declares with that
                // name matches as written)
                let mut bare = m;
                while let Some(b) = bare.strip_prefix("__ref_") {
                    bare = b;
                }
                let decls = p.traits.get(tr).map(|v| v.as_slice()).unwrap_or(&[]);
                let declared = |n: &str| decls.iter().any(|&d| p.names[d as usize].rsplit("::").next() == Some(n));
                if declared(m) || declared(bare) {
                    continue;
                }
                let m = bare;
                {
                    return Err(format!("{}:1: method `{m}` is not a member of trait `{tr}` (E0407)", items[ii as usize].line));
                }
            }
        }
        // (E0391: a trait that is its own supertrait, through any number of them; reported at the first trait of the
        // cycle in the source. A cycle through a name declared twice (in two modules, flattened to one name) is left
        // out: counted only when a cycle is found)
        if !user_traits.is_empty() && !p.trait_supers.is_empty() {
            for (ii, sm) in sums[..user].iter().enumerate() {
                let Some(tr) = sm.trait_decl.as_deref() else { continue };
                let Some(sup) = p.trait_supers.get(tr) else { continue };
                let mut seen: FxSet<&str> = FxSet::default();
                let mut todo: Vec<&str> = sup.iter().map(|s| s.as_str()).collect();
                let mut cycle = false;
                while let Some(t) = todo.pop() {
                    if t == tr {
                        cycle = true;
                        break;
                    }
                    if user_traits.contains(t) && seen.insert(t) {
                        todo.extend(p.trait_supers.get(t).into_iter().flatten().map(|s| s.as_str()));
                    }
                }
                let once = |t: &str| sums[..user].iter().filter(|s| s.trait_decl.as_deref() == Some(t)).count() == 1;
                if cycle && once(tr) && seen.iter().all(|t| once(t)) {
                    return Err(format!("{}:1: cycle detected when computing the super predicates of `{tr}` (E0391)", items[ii].line));
                }
            }
        }
        // (whether a type with no parameters implements a trait of the program's, for the checks of impls below: by
        // implements, or an impl for exactly this type written out (`impl A for [u8; 1]`). A type with a trait
        // object in it is taken to: `dyn T2` and `dyn T2 + 'static` are told apart by their text here, where rustc
        // sees one type with two lifetimes. So is a Box, an array or a slice: implements does not know the program's
        // impls for them)
        let holds = |p: &Program, t: Ty, name: &str| {
            p.has_param(t)
                || p.opaque_to_impls(t)
                || p.implements(t, name)
                || sums[..user].iter().any(|o| {
                    o.impl_generics.is_empty()
                        && o.impl_trait.as_deref().is_some_and(|x| x.split('<').next().unwrap_or(x).trim() == name)
                        && o.impl_self_ty.as_ref().and_then(|x| p.resolve_g(x, &[]).ok()) == Some(t)
                })
        };
        // (an impl of a trait with supertraits needs the self type to implement them: `trait B: A` and `impl B for C`
        // without `impl A for C` (E0277). For impls of a type with no parameters, and supertraits of the program's: a
        // nested goal of the impl, as the trait solver proves it (issue #2))
        if !user_traits.is_empty() && !p.trait_supers.is_empty() {
            for (ii, sm) in sums[..user].iter().enumerate() {
                let (Some(tr), Some(st)) = (sm.impl_trait.as_deref(), sm.impl_self_ty.as_ref()) else { continue };
                if !sm.impl_generics.is_empty() {
                    continue;
                }
                let Some(sup) = p.trait_supers.get(tr) else { continue };
                let Ok(t) = p.resolve_g(st, &[]) else { continue };
                for s in sup {
                    let name = s.split('<').next().unwrap_or(s).trim();
                    if s.contains('<') || !user_traits.contains(name) || holds(&p, t, name) {
                        continue;
                    }
                    return Err(format!("{}:1: the trait bound `{}: {name}` is not satisfied (E0277)", items[ii].line, p.tn(t)));
                }
            }
        }
        // (an impl's associated type meets the bounds its trait declares for it: `trait Tr { type A: Bar; }` and
        // `impl Tr for u8 { type A = u16; }` without `impl Bar for u16` (E0277). For impls with no parameters, and
        // bounds of traits of the program's, as for supertraits: the item bounds the trait solver proves, issue #2)
        if !user_traits.is_empty() && !p.assoc_bounds.is_empty() {
            for (ii, sm) in sums[..user].iter().enumerate() {
                let crate::lexer::ItemKind::ImplMember(h) = items[ii].kind else { continue };
                let imp = &sums[h as usize];
                let Some(tr) = imp.impl_trait.as_deref() else { continue };
                let tr = tr.split('<').next().unwrap_or(tr).trim();
                if !imp.impl_generics.is_empty() || !user_traits.contains(tr) {
                    continue;
                }
                for a in &sm.assocs {
                    let Some(bs) = p.assoc_bounds.get(&(tr.to_string(), a.name.clone())) else { continue };
                    if !a.generics.is_empty() {
                        continue;
                    }
                    let Ok(v) = p.resolve_g(&a.value, &[]) else { continue };
                    for bnd in bs {
                        let name = bnd.split('<').next().unwrap_or(bnd).trim();
                        if bnd.contains('<') || !user_traits.contains(name) || holds(&p, v, name) {
                            continue;
                        }
                        return Err(format!("{}:1: the trait bound `{}: {name}` is not satisfied (E0277)", items[ii].line, p.tn(v)));
                    }
                }
            }
        }
        if !user_traits.is_empty() {
            p.check_associated_constant_types(&items[..user], &sums[..user])?;
        }
        // (a free constant of an uninhabited type (`!`, an enum with no variants) has no value to evaluate to; an
        // associated one is evaluated only where it is used)
        for c in p.consts.iter().filter(|c| c.stat.is_none() && (c.item as usize) < user && !c.name.contains("::")) {
            let empty = match c.ty {
                Ty::Never => true,
                Ty::Struct(sid) => p.structs[sid as usize].is_enum && p.structs[sid as usize].variants.is_empty(),
                _ => false,
            };
            if empty {
                // (`const C: ! = panic!();`: the panic is what its evaluation reaches)
                let why = if c.expr.trim_start().starts_with("panic") {
                    "evaluation panicked: explicit panic".to_string()
                } else {
                    format!("evaluation of constant value failed: attempted to instantiate uninhabited type `{}`", p.tn(c.ty))
                };
                return Err(format!("{}:1: {why} (E0080)", items[c.item as usize].line));
            }
        }
        // Check const defaults at their declaration, even when every use supplies an argument.
        if !p.struct_defaults.is_empty() || !p.alias_defaults.is_empty() {
            p.const_default_errs(items, sums, user)?;
        }
        p.tdb = crate::traits::TraitDb::build(&p, sums, user, &header);
        // (a static's type is well-formed: the bounds of its struct's parameters hold, `static S: W<u8>` with
        // `struct W<T: Tr>` and no `impl Tr for u8` (E0277))
        for c in p.consts.iter().filter(|c| c.stat.is_some()) {
            let Ty::Struct(sid) = c.ty else { continue };
            let sd = &p.structs[sid as usize];
            let Some(base) = sd.base.filter(|_| !sd.symbolic) else { continue };
            let bn = &p.structs[base as usize].name;
            let Some(sm) = sums.iter().find(|sm| !sm.adt_bounds.is_empty() && sm.structs.iter().map(|x| &x.0).chain(sm.enums.iter().map(|x| &x.0)).any(|n| n == bn)) else {
                continue;
            };
            for (pn, trs) in &sm.adt_bounds {
                let Some(&a) = sm.adt_generics.iter().position(|g| g == pn).and_then(|i| sd.args.get(i)) else { continue };
                for tr in trs {
                    // (the program's own traits, for any argument; the prelude's (Eq ..), for the arguments `implements`
                    // judges exactly: scalars and non-generic structs)
                    let own = sums[..user.min(sums.len())].iter().any(|s| s.trait_decl.as_deref() == Some(tr.as_str()));
                    let judged = a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char | Ty::Unit) || matches!(a, Ty::Struct(x) if p.structs[x as usize].base.is_none() && p.structs[x as usize].generics.is_empty());
                    let prelude = !own && judged && sums.iter().any(|s| s.trait_decl.as_deref() == Some(tr.as_str()));
                    if (own || prelude) && !p.bound_holds(sums, user, a, tr, 0) {
                        // (an extern static: at its own line in the block)
                        let line = items[c.item as usize].line + crate::parse::extern_static(&c.expr).map_or(0, |x| x.0.saturating_sub(1));
                        return Err(format!("{line}:1: the trait bound `{}: {tr}` is not satisfied (E0277)", p.tn(a)));
                    }
                }
            }
        }
        // (`zustc --test`: the harness's entry point is the program's `main`; the crate's own `main` is an ordinary
        //  function, under its own name, with an ordinary symbol)
        if let Some(&e) = p.index.get(TEST_ENTRY) {
            if p.sigs[e as usize].is_main {
                for (i, s) in p.sigs.iter_mut().enumerate() {
                    if i != e as usize && s.is_main {
                        s.is_main = false;
                        s.symbol = format!("_x{}", s.symbol);
                    }
                }
                p.sigs[e as usize].symbol = "main".to_string();
            }
        }
        if need_main && !p.index.contains_key("main") && !p.index.contains_key(TEST_ENTRY) {
            return Err("no `main` function".into());
        }
        if !p.track_caller.is_empty() {
            p.inherit_trait_caller_locations();
        }
        p.deref_to_seq = p
            .names
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                let sig = &p.sigs[*i];
                n.ends_with("::deref") && (
                    matches!(sig.ret, Ty::Ref(_, Ty::Array(..) | Ty::Slice(_) | Ty::Str))
                    || sig.impl_trait.as_deref() == Some("Deref") && matches!(sig.ret, Ty::Ref(_, Ty::Param(_) | Ty::Ref(..)))
                )
            })
            .filter_map(|(_, n)| p.struct_index.get(n.trim_end_matches("::deref")).copied())
            .collect();
        p.deref_mut_of = p
            .names
            .iter()
            .filter(|n| n.ends_with("::deref_mut"))
            .filter_map(|n| p.struct_index.get(n.trim_end_matches("::deref_mut")).copied())
            .filter(|&sid| p.struct_item.get(sid as usize).is_some_and(|&i| i < p.prelude_from))
            .collect();
        p.drop_impls = p
            .impls
            .iter()
            .filter(|(_, tr)| tr == "Drop")
            .map(|(sid, _)| *sid)
            .collect();
        p.has_drop = p.index.contains_key(crate::prelude::DROP_GLUE);
        // (the traits such impls are of: their default `&mut self` methods take the local's address too)
        let mut scalar_traits: Vec<&str> = vec![];
        for (i, sg) in p.sigs.iter().enumerate() {
            if let [lhs, rhs] = sg.params.as_slice()
                && (lhs.is_int() || lhs.is_float())
                && sg.has_self && !sg.is_generic()
                && let Some(written_trait) = sg.impl_trait.as_deref().map(|tr| tr.split('<').next().unwrap_or(tr).trim())
            {
                let trait_name = written_trait.strip_prefix("std::ops::")
                    .or_else(|| written_trait.strip_prefix("core::ops::"))
                    .unwrap_or(written_trait);
                let mut nominal = *rhs;
                while let Ty::Ref(_, inner) = nominal {
                    nominal = *inner;
                }
                let method = Self::method_name(&p.names[i]);
                let op = match (trait_name, method) {
                    ("Add", "add") => "+",
                    ("Sub", "sub") => "-",
                    ("Mul", "mul") => "*",
                    ("Div", "div") => "/",
                    ("Rem", "rem") => "%",
                    ("BitAnd", "bitand") => "&",
                    ("BitOr", "bitor") => "|",
                    ("BitXor", "bitxor") => "^",
                    ("Shl", "shl") => "<<",
                    ("Shr", "shr") => ">>",
                    _ => "",
                };
                if !op.is_empty() && matches!(nominal, Ty::Struct(_))
                    && !p.user_traits.contains(trait_name)
                {
                    p.primitive_binary_operators.push((*lhs, *rhs, op, i as u32));
                }
            }
            if let (true, Some(Ty::Ref(true, t))) = (sg.has_self, sg.params.first()) {
                // (and of a reference or a pointer type, `impl Tr for &S { fn go(&mut self) }`: `r.go()` of a local
                // `r: &S` takes `&mut r`, a scalar local then in memory (regex's `impl Replacer for &Cow<str>`))
                if t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Ref(..) | Ty::Ptr(..)) {
                    if let Some(n) = p.names.get(i).and_then(|n| n.rsplit("::").next()) {
                        // (`impl Tr for &S`'s methods are named `S::__ref_go`; the call says `go`)
                        let n = n.split('#').next().unwrap_or(n);
                        p.prim_mut_methods.insert(n.strip_prefix("__ref_").unwrap_or(n).to_string());
                    }
                    if let Some(tr) = sg.impl_trait.as_deref().map(|tr| tr.split('<').next().unwrap_or(tr).trim()) {
                        if !scalar_traits.contains(&tr) {
                            scalar_traits.push(tr);
                        }
                    }
                }
            }
        }
        // (`f.flush()` / `f.write_all(b)` of a local `f: &File`: Write's defaults for `impl Write for &File`, which
        // take `&mut f` as its `write` does (mio's pipe))
        if !scalar_traits.is_empty() {
            for (i, sg) in p.sigs.iter().enumerate() {
                let Some(tr) = sg.trait_of.as_deref() else { continue };
                if sg.has_self && sg.has_body && matches!(sg.params.first(), Some(Ty::Ref(true, _))) && scalar_traits.contains(&tr.split('<').next().unwrap_or(tr).trim()) {
                    if let Some(n) = p.names.get(i).and_then(|n| n.rsplit("::").next()) {
                        p.prim_mut_methods.insert(n.split('#').next().unwrap_or(n).to_string());
                    }
                }
            }
        }
        // (and a blanket impl's `&mut self` method, which a number takes as `(&mut x).zeroize()`: zeroize's `impl<Z:
        // DefaultIsZeroes> Zeroize for Z`)
        let blankets = p.blanket.iter().map(|(name, id)| (name, std::slice::from_ref(id)));
        let overloads = p.blanket_all.iter().map(|(name, ids)| (name, ids.as_slice()));
        for (name, ids) in blankets.chain(overloads) {
            if ids.iter().any(|&id| matches!(p.sigs[id as usize].params.first(), Some(Ty::Ref(true, Ty::Param(_))))) {
                p.prim_mut_methods.insert(name.clone());
            }
        }
        // (`n.clone_from(&m)` of a number: Clone's default through the prelude's `__exr_clone_from(&mut n, &m)`, which
        // takes the local's address)
        if p.index.contains_key("__exr_clone_from") {
            p.prim_mut_methods.insert("clone_from".to_string());
        }
        p.any_immutable_static = p.consts.iter().any(|c| c.stat == Some(false) && (c.item as usize) < user);
        // (a body, whatever the trait's name: the prelude's `Clone::clone` has none, a program's own `trait Clone` may)
        p.trait_clone_fns = p.blanket.contains_key("clone") || p.traits.values().flatten().any(|&d| p.sigs[d as usize].has_body && p.names.get(d as usize).is_some_and(|n| n.rsplit("::").next() == Some("clone")));
        let mut first_trait: FxMap<&str, &str> = FxMap::default();
        let mut multi: FxSet<String> = FxSet::default();
        for (tr, ds) in &p.traits {
            for &d in ds {
                if !p.item_of.get(d as usize).copied().flatten().is_some_and(|i| i < p.prelude_from) {
                    continue;
                }
                let Some(n) = p.names.get(d as usize).and_then(|n| n.rsplit("::").next()) else { continue };
                match first_trait.get(n) {
                    Some(&t) if t != tr.as_str() => {
                        multi.insert(n.to_string());
                    }
                    Some(_) => {}
                    None => {
                        first_trait.insert(n, tr.as_str());
                    }
                }
            }
        }
        // (for each of those names, the types (a struct's base, a primitive) that implement two of the traits declaring
        // it: only a call on one of these can be E0034)
        if !multi.is_empty() {
            let mut declaring: FxMap<&str, Vec<&str>> = FxMap::default();
            for (tr, ds) in &p.traits {
                for &d in ds {
                    if let Some(n) = p.names.get(d as usize).and_then(|n| n.rsplit("::").next()).filter(|n| multi.contains(*n)) {
                        declaring.entry(n).or_default().push(tr.as_str());
                    }
                }
            }
            // (and those one of whose traits has an impl for a type parameter or for a reference: a value of a type
            // parameter may meet the bound by one, where the lookup by the instance's type finds another's)
            p.multi_blanket_methods = declaring.iter().filter(|(_, trs)| trs.iter().any(|tr| p.blanket_traits.contains(*tr) || p.ref_impls_trait(tr))).map(|(n, _)| n.to_string()).collect();
            let mut amb: FxMap<String, Vec<Ty>> = FxMap::default();
            for (n, trs) in &declaring {
                let mut seen: FxMap<Ty, u32> = FxMap::default();
                for (b, tr) in &p.impls {
                    if trs.contains(&tr.as_str()) {
                        *seen.entry(Ty::Struct(*b)).or_default() += 1;
                    }
                }
                for (t, tr) in &p.prim_impls {
                    if trs.contains(&tr.as_str()) {
                        *seen.entry(*t).or_default() += 1;
                    }
                }
                // (with `impl<T> A for T {}`, a type that implements B: `S.foo()` is A's and B's)
                let ub = trs.iter().filter(|tr| unbounded_blankets.iter().any(|(u, _, _)| u == *tr)).count() as u32;
                let ts: Vec<Ty> = seen.into_iter().filter(|&(_, c)| c + ub >= 2).map(|(t, _)| t).collect();
                if !ts.is_empty() {
                    amb.insert(n.to_string(), ts);
                }
            }
            p.ambiguous_methods = amb;
        }
        p.multi_trait_methods = multi;
        p.unbounded_blankets = unbounded_blankets.into_iter().map(|(tr, _, _)| tr).collect();
        p.edition = edition;
        p.unwind_safe = p.struct_index.get("AssertUnwindSafe").copied().filter(|&s| p.struct_item.get(s as usize).is_some_and(|&i| i >= p.std_items_from));
        p.path_strip_prefix = p.index.get("__exr_path_strip_prefix").copied();
        p.path_to_owned = p.index.get("str::to_path_buf").copied();
        p.track_path_values = p.path_strip_prefix.is_some() || p.path_to_owned.is_some();
        Ok(p)
    }

    fn edition_of_item(&self, item: usize, default: u16) -> u16 {
        self.item_editions.get(item).copied().unwrap_or(default)
    }

    #[inline]
    pub fn edition_of_fn(&self, id: u32) -> u16 {
        if self.item_editions.is_empty() {
            return self.edition;
        }
        self.item_of.get(id as usize).copied().flatten().map_or(self.edition, |item| self.edition_of_item(item as usize, self.edition))
    }

    /// Whether discarding a value of type t needs drop glue (Box / `impl Drop` / types holding them)
    pub fn needs_drop(&self, t: Ty) -> bool {
        if !self.has_drop {
            return false;
        }
        match t {
            Ty::Box(_) => true,
            Ty::Array(e, n) => n > 0 && self.needs_drop(*e),
            // (what a pointer to an unsized value points to, `drop_in_place::<dyn Tr>` of an Rc's or Arc's value: a
            // trait object's vtable tells at run time; a slice's elements as theirs)
            Ty::Dyn(_) => true,
            Ty::Slice(e) => self.needs_drop(*e),
            // (ManuallyDrop / MaybeUninit never drop what they hold)
            Ty::Struct(sid) if matches!(self.structs[self.base_of(sid) as usize].name.as_str(), "ManuallyDrop" | "MaybeUninit")
                && self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from) =>
            {
                false
            }
            Ty::Struct(sid) => {
                let sd = &self.structs[sid as usize];
                self.drop_impls.contains(&self.base_of(sid))
                    || sd.fields.iter().any(|f| self.needs_drop(f.1))
                    || sd
                        .variants
                        .iter()
                        .any(|v| v.fields.iter().any(|f| self.needs_drop(f.1)))
            }
            _ => false,
        }
    }

    /// Whether type t implements trait tr
    /// whether a generic impl of tr exists for t's kind (fn pointer / raw pointer / `!`): one of its methods' self types
    fn has_kind_impl(&self, t: Ty, tr: &str) -> bool {
        let base = match t {
            Ty::Fn(_) => "__fnptr",
            Ty::Ptr(..) => "__ptr",
            _ => "__never",
        };
        let decls = self.traits.get(tr).map(|v| v.as_slice()).unwrap_or(&[]);
        // (a marker trait has no methods to tell the kinds apart: any generic impl of a kind counts)
        decls.is_empty() || decls.iter().any(|&d| {
            let m = self.names[d as usize].rsplit("::").next().unwrap_or("");
            self.index.contains_key(&format!("{base}::{m}"))
        })
    }

    /// What core / std implement for references, smart pointers and iterables (None: not decided here)
    fn implements_std(&self, t: Ty, tr: &str) -> Option<bool> {
        if tr == "__SplitCharsPattern" {
            return Some(is_split_chars_pattern(t));
        }
        if tr == "__ZeroablePrimitive" && !self.user_traits.contains(tr) {
            return Some(t.is_int() || t == Ty::Char);
        }
        if (tr.starts_with("Try") || tr.starts_with("std::convert::Try") || tr.starts_with("core::convert::Try"))
            && let Some(head) = tr.split_once('<').map(|(head, _)| head.trim().rsplit("::").next().unwrap_or(head))
            && matches!(head, "TryFrom" | "TryInto")
            && let Some((_, args)) = crate::ast_summary::bound_args(tr)
            && let [other] = args.as_slice()
            && let Ok(other) = self.resolve(other)
            && let Some(error) = self.std_reflexive_try_error(t, head, &[other]).or_else(|| self.std_fallible_int_try_error(t, head, &[other])).or_else(|| {
                if head == "TryInto" {
                    self.std_try_into_via_try_from(t, other).map(|(_, _, error)| error)
                } else {
                    None
                }
            })
        {
            return Some(crate::ast_summary::assoc_bindings(tr).into_iter().all(|(name, ty)| {
                name == "Error" && self.resolve(&ty) == Ok(error)
            }));
        }
        // Slice-to-array conversions are lowered by acg. A generic caller can also require their std trait bound.
        if let Ty::Array(element, _) = t
            && let Some(source) = tr.strip_prefix("TryFrom").and_then(|r| r.trim().strip_prefix('<')).and_then(|r| r.strip_suffix('>'))
            && !self.user_traits.contains("TryFrom")
            && let Ok(file) = crate::parse::parse_file(&format!("type __TryFromSource = {source};"))
            && let [item] = &file.items[..]
            && let crate::parse::ItemKind::Type(_, _, _, Some(src)) = &item.kind
            && let Ok(source) = crate::ast_types::tysyn(src, None).and_then(|t| self.resolve(&t))
            && let Ty::Ref(_, Ty::Slice(input)) = source
            && *input == element
        {
            return Some(self.implements(*element, "Copy"));
        }
        let base_name = |t: Ty| match t {
            Ty::Struct(sid) => Some(self.structs[self.base_of(sid) as usize].name.as_str()),
            _ => None,
        };
        // (`u16: From<u8>` / `u8: Into<u32>`: std's lossless conversions between primitives, and `T: From<T>`)
        if (tr.starts_with("From") || tr.starts_with("Into")) && (t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)) {
            let tr2: String = tr.chars().filter(|c| !c.is_whitespace()).collect();
            let arg = |p: &str| tr2.strip_prefix(p).and_then(|r| r.strip_prefix('<')).and_then(|r| r.strip_suffix('>')).and_then(Ty::prim);
            // (only a conversion std has answers here; the rest goes to the impls, a program's own `From` among them)
            if arg("From").is_some_and(|a| prim_from(a, t)) || arg("Into").is_some_and(|a| prim_from(t, a)) {
                return Some(true);
            }
        }
        // (std's Index / IndexMut of slices, arrays, Vec, str and String, which zustc indexes itself: by a `usize` (not a
        // text) or a range of them, syn's `S: Index<RangeFrom<usize>, Output = S>` with S = [u8] / str)
        if let Some(rest) = tr.strip_prefix("IndexMut").or_else(|| tr.strip_prefix("Index")).map(str::trim_start).and_then(|r| r.strip_prefix('<')) {
            let text = matches!(t, Ty::Str) || base_name(t) == Some("String");
            let seq = matches!(t, Ty::Slice(_) | Ty::Array(..)) || base_name(t) == Some("Vec");
            if text || seq {
                let arg: String = rest.split([',', '>']).next().unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
                let arg = if arg.starts_with("Range") && !arg.contains('<') && arg != "RangeFull" { format!("{arg}<usize>") } else { arg };
                let range = matches!(arg.as_str(), "RangeFull") || ["Range", "RangeFrom", "RangeTo", "RangeInclusive", "RangeToInclusive"].iter().any(|r| arg.starts_with(&format!("{r}<usize")));
                if range || (seq && arg == "usize") {
                    return Some(true);
                }
            }
        }
        match (t, tr) {
            // (`&str: ToString`, `&T: ToString` for T: Display)
            (Ty::Ref(_, i), "ToString") => Some(*i == Ty::Str || self.implements(*i, "Display") || self.implements(*i, "ToString")),
            // (`&mut T` compares, formats and hashes as T does)
            (Ty::Ref(true, i), "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Debug" | "Display" | "Hash") => Some(self.implements(*i, tr)),
            // (`&mut I` is an iterator when I is)
            (Ty::Ref(true, i), "Iterator") => Some(self.implements(*i, "Iterator")),
            // (`&dyn Fn(..)` / `&mut dyn FnMut(..)` / `Box<dyn Fn(..) + Send>` call as the trait object does, std's impls
            // for references and `impl<Args, F: Fn<Args> + ?Sized> Fn<Args> for Box<F>`)
            (Ty::Ref(_, Ty::Dyn(_)) | Ty::Box(Ty::Dyn(_)), _) if parse_fn_bound(tr).is_some() || matches!(tr, "Fn" | "FnMut" | "FnOnce") => Some(self.implements(match t {
                Ty::Ref(_, i) | Ty::Box(i) => *i,
                _ => t,
            }, tr)),
            // (Rc / Arc compare, format and hash as their contents)
            (Ty::Struct(sid), "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Debug" | "Display" | "Hash")
                if matches!(base_name(t), Some("Rc" | "Arc")) =>
            {
                Some(self.structs[sid as usize].args.first().is_some_and(|&a| self.implements(a, tr)))
            }
            // (`Box<F>` of a closure, a fn or another such Box: std's same impls, `impl<Args, F: FnOnce<Args>>
            // FnOnce<Args> for Box<F>` and the two others (tokio's `spawn_blocking_inner(Box::new(func), ..)`))
            (Ty::Box(i), _) if tr.starts_with("Fn") && !matches!(i, Ty::Dyn(_)) && (parse_fn_bound(tr).is_some() || matches!(tr, "Fn" | "FnMut" | "FnOnce")) => Some(self.implements(*i, tr)),
            // (a reference to such a Box: `&F` is every Fn trait where F is `Fn`, `&mut F` is FnMut and FnOnce where F
            // is `FnMut`)
            (Ty::Ref(m, b @ Ty::Box(i)), _) if tr.starts_with("Fn") && !matches!(i, Ty::Dyn(_)) && parse_fn_bound(tr).is_some() => {
                let (kind, rest) = tr.split_at(tr.find('(').unwrap_or(tr.len()));
                let kind = kind.trim();
                let needs = if m { "FnMut" } else { "Fn" };
                Some((kind != "Fn" || !m) && matches!(kind, "Fn" | "FnMut" | "FnOnce") && self.implements(*b, &format!("{needs}{rest}")))
            }
            // (`AssertUnwindSafe<F>` is `FnOnce() -> R` where F is: std's one impl, of that trait without arguments)
            (Ty::Struct(_), _) if self.unwind_safe.is_some() && tr.starts_with("FnOnce") && self.unwind_safe_inner(t).is_some() => {
                Some(parse_fn_bound(tr).is_some_and(|(k, ps, _)| k == "FnOnce" && ps.is_empty()) && self.implements(self.unwind_safe_inner(t)?, tr))
            }
            (Ty::Box(_), "Deref" | "DerefMut") => Some(true),
            // (std's ExactSizeIterator of Copied: of one over an iterator that is one, as its impl's `I:
            // ExactSizeIterator` says, a bound of std's trait that impl_applies does not check. `iter().filter(p).copied()`
            // is none)
            (Ty::Struct(sid), "ExactSizeIterator")
                if matches!(base_name(t), Some("Copied" | "Map" | "Cloned" | "Rev" | "Enumerate" | "Take")) && self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from) =>
            {
                Some(self.structs[sid as usize].args.first().is_some_and(|&i| self.implements(i, tr)))
            }
            (Ty::Struct(sid), "ExactSizeIterator")
                if base_name(t) == Some("Zip") && self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from) =>
            {
                Some(matches!(self.structs[sid as usize].args.as_slice(), [a, b] if self.implements(*a, tr) && self.implements(*b, tr)))
            }
            // (std's ExactSizeIterator of the prelude's iterators that know their length, which the prelude does not
            // write out: a slice's Iter / IterMut and Vec's IntoIter, whose own `len` is the trait's (#313). Not of one
            // whose impls of the trait the prelude writes out: those answer, for the instances they are for (Range's are
            // for u8 .. isize, so `Range<u64>`, whose `len` is found by the name, is none). And of `&mut I` when I is one)
            (Ty::Struct(sid), "ExactSizeIterator")
                if self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from)
                    && !self.impls.contains(&(self.base_of(sid), tr.to_string()))
                    && self.method(sid, "next").is_some()
                    && self.method(sid, "len").is_some() =>
            {
                Some(true)
            }
            (Ty::Ref(true, i), "ExactSizeIterator") => Some(self.implements(*i, tr)),
            // (and std's DoubleEndedIterator of those whose `next_back` the prelude gives as their own method (iter::Empty,
            // which syn's punctuated.rs boxes as a `dyn IterTrait` through a blanket impl bounded by it))
            (Ty::Struct(sid), "DoubleEndedIterator")
                if self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from)
                    && !self.impls.contains(&(self.base_of(sid), tr.to_string()))
                    && self.method(sid, "next").is_some()
                    && self.method(sid, "next_back").is_some() =>
            {
                Some(true)
            }
            // (`&T: Deref`, `&mut T: DerefMut`; std's Deref of its strings, collections, smart pointers and guards,
            // which the prelude gives inherent methods instead of an impl (`String: Deref<Target = str>`, `Vec<T>:
            // DerefMut`, `Rc<T>: Deref` but not DerefMut). A supertrait's goal, `unsafe impl StableDeref for String`)
            (Ty::Ref(..), "Deref") | (Ty::Ref(true, _), "DerefMut") => Some(true),
            (Ty::Struct(sid), "Deref" | "DerefMut") if self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from) => {
                match base_name(t)? {
                    "String" | "Vec" | "RefMut" | "ManuallyDrop" | "MutexGuard" | "RwLockWriteGuard" | "PathBuf" => Some(true),
                    "Rc" | "Arc" | "Ref" | "CString" | "RwLockReadGuard" | "Cow" | "__CowStr" if tr == "Deref" => Some(true),
                    _ => None,
                }
            }
            // (std's Clone of the prelude's types that have no `clone` of their own and no impl of it: their clone is
            // their fields' (clone_call's `__exr_clone`), so they are Clone when each field is, as a derive's impl
            // asks; `Cell<T>` when T is Copy. Only the types std gives the trait: a `Mutex<T>` has clonable fields)
            (Ty::Struct(sid), "Clone")
                if self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from)
                    && !self.impls.contains(&(self.base_of(sid), tr.to_string()))
                    && self.method(sid, "clone").is_none()
                    && base_name(t).is_some_and(fieldwise_clone) =>
            {
                let need = if base_name(t) == Some("Cell") { "Copy" } else { tr };
                let definition = &self.structs[sid as usize];
                Some(definition.fields.iter().chain(definition.variants.iter().flat_map(|variant| &variant.fields))
                    .all(|f| self.implements(f.1, need)))
            }
            // (the prelude's `NonNull<T>` is Copy for every T, as std's `impl<T: ?Sized> Copy for NonNull<T>`: tokio's
            // `impl Copy for RawTask {}` over a `NonNull<Header>` was E0204. By std_items_from: the E0204 check runs
            // in the build, before prelude_from is set)
            (Ty::Struct(sid), "Copy")
                if base_name(t) == Some("NonNull") && self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.std_items_from) =>
            {
                Some(true)
            }
            // (a derived Copy of a generic type holds when its arguments are Copy, as `#[derive(Copy)]` bounds them:
            // `Option<String>` is not Copy; PhantomData<T> always is)
            (Ty::Struct(sid), "Copy")
                if !self.structs[sid as usize].args.is_empty()
                    && base_name(t) != Some("PhantomData")
                    && !self.closure_of_struct.contains_key(&self.base_of(sid))
                    && !self.is_tuple(sid)
                    && self.impls.contains(&(self.base_of(sid), "Copy".to_string())) =>
            {
                // (a written one holds by its own bounds: `impl<T: ?Sized> Copy for Unique<T> {}` is `Unique<str>`'s,
                // `impl<T: Copy> Copy for W<T>` is not `W<String>`'s)
                let b = self.base_of(sid);
                if self.derived.get(&b).is_some_and(|ds| ds.iter().any(|d| d == "Copy")) {
                    return Some(self.structs[sid as usize].args.iter().all(|&a| self.implements(a, "Copy")));
                }
                Some(self.impl_selfs.get(&(b, "Copy".to_string())).is_none_or(|v| {
                    v.iter().any(|(st, n, bounds)| {
                        let mut sol = vec![None; *n];
                        self.match_ty(*st, t, &mut sol)
                            && bounds.iter().all(|(i, bn)| match sol.get(*i).copied().flatten() {
                                Some(a) if !relaxed_bound(bn) => self.implements(a, bn),
                                _ => true,
                            })
                    })
                }))
            }
            // (iterables: iterators, `&[T; N]` / `&[T]` / `&Vec<T>`, Option, ranges and the collections with into_iter)
            (_, "IntoIterator") => {
                if self.implements(t, "Iterator") {
                    return Some(true);
                }
                let inner = match t {
                    Ty::Ref(_, i) => *i,
                    t => t,
                };
                match inner {
                    Ty::Array(..) | Ty::Slice(_) => Some(true),
                    Ty::Struct(sid) => Some(
                        self.method(sid, "into_iter").is_some()
                            || self.method(sid, "__ref_into_iter").is_some()
                            || (matches!(t, Ty::Ref(..)) && self.method(sid, "iter").is_some()),
                    ),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether t: tr holds, for a static's bound or a field's: false only when the trait solver proves it does not
    /// (crate::traits: `No`). For a trait the program declares, its impls are the clauses; others (std's) are asked
    /// of `implements`
    pub fn bound_holds(&self, sums: &[Summary], user: usize, t: Ty, tr: &str, _depth: u32) -> bool {
        // (the program's own traits: the first `user` summaries are its items, the rest the prelude's, whose traits
        // (Default ..) builtin types implement without an impl to find)
        if matches!(t, Ty::Param(_)) || self.has_param(t) || !sums[..user.min(sums.len())].iter().any(|s| s.trait_decl.as_deref() == Some(tr)) {
            return self.implements(t, tr);
        }
        self.tdb.holds(self, t, tr) != crate::traits::Ans::No
    }

    /// An impl of the program's trait tr for arrays or slices is for t: `impl<T, const N: usize> Array for [T; N]` is
    /// `[u8; 2]`'s (smallvec), `impl Tr for [u8; 4]` is not
    fn slice_impl_fits(&self, t: Ty, tr: &str) -> bool {
        self.slice_impls.iter().any(|(pt, ptr, n, bs)| {
            // (its parameters' bounds holding of what they matched: `impl<T: Marker> Fm for [T; 2]` is not `[i32; 2]`'s)
            if ptr != tr {
                return false;
            }
            let mut sol = vec![None; (*n).max(1)];
            self.match_ty_exact(*pt, t, &mut sol)
                && bs.iter().zip(&sol).all(|(bs, a)| match a {
                    Some(a) if !self.has_param(*a) => bs.iter().all(|b| relaxed_bound(b) || self.implements(*a, b)),
                    _ => true,
                })
        })
    }

    /// The primitive t implements tr by an impl of the program's (prim_impls), not one for a reference to t only
    fn prim_has(&self, t: Ty, tr: &str) -> bool {
        let k = (t, tr.to_string());
        self.prim_impls.contains(&k) && !self.prim_ref_only.contains(&k)
    }

    /// A `dyn Any` (+ Send / Sync) with no Debug of its own: std's own Debug impl for it writes `Any { .. }` (a
    /// thread's join error, a panic's payload). Only std's Any, the prelude's trait (`__p_Any` where a program defines
    /// an `Any` of its own): a program's `trait Any` has no Debug (E0277)
    pub fn dyn_any_debug(&self, s: &str) -> bool {
        // (std's impls are for `dyn Any`, `dyn Any + Send` and `dyn Any + Send + Sync`: `dyn Any + Sync` has none)
        let (n, send, sync) = dyn_autos(s);
        if sync && !send {
            return false;
        }
        let n = n.trim();
        let last = n.rsplit("::").next().unwrap_or(n);
        matches!(last, "Any" | "__p_Any")
            && self.traits.get(n).or_else(|| self.traits.get(last)).is_some_and(|fs| {
                !fs.is_empty() && fs.iter().all(|&f| self.item_of.get(f as usize).copied().flatten().is_some_and(|i| i >= self.prelude_from))
            })
    }

    /// The methods of the impl `impl<T: B> tr for &T` (`&mut T` when mutable) at item ii that a call on a reference must
    /// run (RefImplFn), into ref_dispatch: of the trait's methods with a receiver, those the impl defines and that do
    /// more than forward to T's (Summary::ref_impl_bad), and the defaults it leaves out
    #[cold]
    #[inline(never)]
    fn note_ref_impl(&mut self, items: &[SrcItem], sums: &[Summary], ii: usize, sn: &str, tr: &str, mutable: bool) {
        // (the impl's members: the items that name this header)
        let members = || items.iter().zip(sums).skip(ii + 1).take_while(|(m, _)| matches!(m.kind, crate::lexer::ItemKind::ImplMember(h) if h as usize == ii));
        let defined: Vec<&String> = members().flat_map(|(_, s)| s.ref_impl_fns.iter()).collect();
        let mut bad: Vec<&String> = members().flat_map(|(_, s)| s.ref_impl_bad.iter()).collect();
        // (a forward that gives a `_` parameter its type's path is one only when that names a unit struct, not one of
        // the program's consts or statics, whose value it would pass)
        if members().any(|(_, s)| !s.ref_impl_unit_args.is_empty()) {
            let values: Vec<&str> = sums.iter().flat_map(|s| s.consts.iter().map(|c| c.0.as_str()).chain(s.statics.iter().map(|c| c.0.as_str()))).map(|n| n.rsplit("::").next().unwrap_or(n)).collect();
            bad.extend(members().flat_map(|(_, s)| s.ref_impl_unit_args.iter()).filter(|(_, v)| values.contains(&v.as_str())).map(|(m, _)| m));
        }
        let mut bounds: Vec<String> = sums[ii].impl_generics.iter().find(|g| g.0 == sn).map(|g| g.1.clone()).unwrap_or_default();
        // (T declared `?Sized`, which the bounds do not keep: only then is the impl for `&str`, `&[T]`, `&dyn Tr`)
        if sums[ii].adt_unsized.iter().any(|g| g == sn) {
            bounds.push("?Sized".to_string());
        }
        self.ref_impls_of.entry(tr.to_string()).or_default().push((mutable, bounds.clone()));
        let Some(ids) = self.traits.get(tr) else { return };
        for &d in ids {
            let sg = &self.sigs[d as usize];
            // (how the trait's declaration takes self: Self is its parameter 0)
            let recv = match sg.params.first() {
                Some(Ty::Param(0)) => 0,
                Some(Ty::Ref(false, Ty::Param(0))) => 1,
                Some(Ty::Ref(true, Ty::Param(0))) => 2,
                _ => continue,
            };
            if !sg.has_self {
                continue;
            }
            let m = self.names[d as usize].rsplit("::").next().unwrap_or("");
            let f = if defined.iter().any(|f| *f == m) {
                if !bad.iter().any(|f| *f == m) {
                    continue;
                }
                // (`T::__ref_m`, among the overloads of that name the one of this impl: its trait and its self type)
                let name = format!("{sn}::__ref_{m}");
                let of_impl = |i: u32| {
                    let s = &self.sigs[i as usize];
                    s.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == tr) && matches!(s.self_ty, Some(Ty::Ref(mm, Ty::Param(_))) if mm == mutable)
                };
                let Some(f) = self.index.get(&name).copied().filter(|&i| of_impl(i)).or_else(|| self.overloads.get(&name).and_then(|cs| cs.iter().copied().find(|&c| of_impl(c)))) else { continue };
                Some(f)
            } else if sg.has_body {
                None
            } else {
                continue;
            };
            let e = RefImplFn { tr: tr.to_string(), mutable, f, recv, bounds: bounds.clone(), blanket: false };
            self.ref_dispatch.entry(m.to_string()).or_default().push(e);
        }
    }

    /// The methods of blanket impls (Program::blanket) whose bounds name a trait with methods in ref_dispatch, into it
    /// (RefImplFn::blanket): with Self = `&X` their bodies' calls through Self reach those methods, with Self = X the
    /// referent's
    #[cold]
    #[inline(never)]
    fn note_ref_blankets(&mut self) {
        let dispatched: HashSet<&str> = self.ref_dispatch.values().flatten().map(|c| c.tr.as_str()).collect();
        let mut add = vec![];
        for (m, &bid) in &self.blanket {
            // (not an impl for references' own `T::__ref_m`, which the blanket table also has)
            if m.starts_with("__ref_") {
                continue;
            }
            let sg = &self.sigs[bid as usize];
            let Some(tr) = sg.trait_of.as_deref().or(sg.impl_trait.as_deref()) else { continue };
            let tr = tr.split('<').next().unwrap_or(tr).trim();
            let recv = match sg.params.first() {
                Some(Ty::Param(_)) => 0,
                Some(Ty::Ref(false, Ty::Param(_))) => 1,
                Some(Ty::Ref(true, Ty::Param(_))) => 2,
                _ => continue,
            };
            for bs in self.blanket_bounds.get(tr).map(|v| v.as_slice()).unwrap_or(&[]) {
                let names = |b: &String| {
                    let b = b.trim();
                    let b = b.split('<').next().unwrap_or(b).trim();
                    b.rsplit("::").next().unwrap_or(b).to_string()
                };
                if bs.iter().any(|b| dispatched.contains(names(b).as_str())) {
                    add.push((m.clone(), RefImplFn { tr: tr.to_string(), mutable: false, f: Some(bid), recv, bounds: bs.clone(), blanket: true }));
                    break;
                }
            }
        }
        for (m, e) in add {
            self.ref_dispatch.entry(m).or_default().push(e);
        }
    }

    /// Whether a type's text names std's Path or OsStr (`Path`, `std::path::Path`, `OsStr`), which the prelude has as
    /// str: not a program's own type of the name
    pub fn std_text_alias(&self, x: &str) -> bool {
        let last = x.rsplit("::").next().unwrap_or(x);
        matches!(last, "Path" | "OsStr") && !self.struct_index.contains_key(last)
    }

    pub fn std_path_type(&self, ty: &TySyn) -> bool {
        let mut ty = ty;
        while let TySyn::Ref(_, inner) = ty {
            ty = inner;
        }
        matches!(ty, TySyn::Named(name) if name == "std::path::Path"
            || name == "Path" && self.std_text_alias(name)
                && self.aliases.get(name).is_none_or(|(_, ty)| matches!(ty, TySyn::Str)))
    }

    pub fn implements(&self, t: Ty, tr: &str) -> bool {
        self.evaluate(t, tr) != Certainty::No
    }

    /// The goal `t: tr`, with how sure the answer is (issue #2). `Maybe` comes from a goal met again while it is
    /// being proved (a cycle), or one past 64 deep (overflow). implements takes `Maybe` to hold, the old answer.
    ///
    /// Only the goals of the program's traits carry `Maybe` (blanket impls' and struct and tuple impls' bounds);
    /// the rest of the answers are written case by case and are `Yes` or `No`. A `Maybe` lost on the way (through
    /// a derived impl's or a `Box`'s arguments) becomes `Yes`, which accepts, as before
    pub fn evaluate(&self, t: Ty, tr: &str) -> Certainty {
        let b = if self.blanket_traits.contains(tr) { self.blanket_certainty(t, tr) } else { Certainty::No };
        if b == Certainty::Yes {
            return b;
        }
        NOTED.with(|n| n.set(None));
        let c = self.implements_concrete(t, tr);
        let noted = NOTED.with(|n| n.take());
        let c = match (c, noted) {
            (false, _) => Certainty::No,
            (true, Some(m @ Certainty::Maybe(_))) => m,
            (true, _) => Certainty::Yes,
        };
        b.or(c)
    }

    /// A blanket impl of tr (`impl<T: Bar> Tr for T`) is for t when t meets its bounds, its where clauses' too: those
    /// of traits of the program's, nested goals of their own (goal); std's are taken to hold (issue #2)
    fn blanket_certainty(&self, t: Ty, tr: &str) -> Certainty {
        // (a trait whose blanket impls are for references only, `impl<T: ?Sized + ToTokens> ToTokens for &T` (quote):
        // none is for a type that is no reference, which its own impls decide (W<u8> is no ToTokens though it derefs
        // to one))
        // (a trait object implements its trait's supertraits itself, whatever the blanket impl asks: `dyn Trait:
        // Supertrait` with `trait Trait: Supertrait`, also where tr's blanket impls are for references only)
        // The prelude only forwards `ToSocketAddrs` through shared references to a type that implements it.
        if matches!(tr, "ToSocketAddrs" | "__p_ToSocketAddrs") && !self.user_traits.contains(tr) {
            return match t {
                Ty::Ref(false, inner) => self.goal(*inner, tr),
                _ => Certainty::No,
            };
        }
        // (for a reference, an impl for references of its mutability whose bounds hold of what it points to: `&mut Cell`
        // is no `Rd` by `impl<R: Rd + ?Sized> Rd for &mut R` where Cell is none, so `c.take()` of a `c: &mut Cell` is
        // not that impl's extension trait's `take(self, n)` but Cell's own `take(&self)` (tokio's AtomicCell))
        let Some(bs) = self.blanket_bounds.get(tr) else {
            let Ty::Ref(m, inner) = t else { return Certainty::No };
            let Some(impls) = self.ref_impls_of.get(tr) else { return Certainty::Yes };
            return Certainty::any(impls.iter().filter(|(im, _)| *im == m).map(|(_, bs)| {
                Certainty::all(bs.iter().map(|b| {
                    let name = b.split('<').next().unwrap_or(b).trim();
                    if !self.user_traits.contains(name) { Certainty::Yes } else { self.goal(*inner, name) }
                }))
            }));
        };
        // (some one impl's bounds all hold)
        Certainty::any(bs.iter().map(|bs| {
            Certainty::all(bs.iter().map(|b| {
                let name = b.split('<').next().unwrap_or(b).trim();
                if !self.user_traits.contains(name) { Certainty::Yes } else { self.goal(t, name) }
            }))
        }))
    }

    /// A nested goal `t: tr` of an impl's bounds. One already being proved (a cycle: `impl<T: Bar> Foo for T` with
    /// `impl<T: Foo> Bar for T`), or past 64 goals deep (overflow), is `Maybe`.
    ///
    /// A goal answered without meeting a cycle or the overflow is kept for the rest of the outermost goal (`T2: T1 +
    /// T0`, `T3: T2 + T1`, ... asks T1 of one type again and again). One that did meet either is not: its answer
    /// leaned on a guess. The cache starts empty with each outermost goal, so it never outlives the impls it was
    /// proved by
    fn goal(&self, t: Ty, tr: &str) -> Certainty {
        #[derive(Default)]
        struct Goals {
            stack: Vec<(Ty, String)>,
            /// A goal's answer, and how many goals deep its proof went below it: reused only where the same proof
            /// would stay within 64 (with fewer goals left above it, the proof could have met the overflow)
            done: FxMap<(Ty, String), (Certainty, usize)>,
            guesses: u64,
            /// The deepest the stack went in the proof being made
            peak: usize,
        }
        thread_local! {
            static GOALS: std::cell::RefCell<Goals> = std::cell::RefCell::new(Goals::default());
        }
        let key = (t, tr.to_string());
        let before = GOALS.with(|g| {
            let mut g = g.borrow_mut();
            let d = g.stack.len();
            if d == 0 {
                g.done.clear();
                g.peak = 0;
            }
            // (the overflow first: a goal past 64 deep is a guess, whatever an earlier, shallower proof of it found)
            if d >= 64 {
                g.guesses += 1;
                return Err(Certainty::Maybe(MaybeCause::Overflow));
            }
            if g.stack.contains(&key) {
                g.guesses += 1;
                return Err(Certainty::Maybe(MaybeCause::Cycle));
            }
            if let Some(&(r, h)) = g.done.get(&key) {
                if d + h < 64 {
                    g.peak = g.peak.max(d + h);
                    return Err(r);
                }
            }
            g.stack.push(key.clone());
            let peak = std::mem::replace(&mut g.peak, d + 1);
            Ok((g.guesses, d, peak))
        });
        let (before, d, outer_peak) = match before {
            Ok(x) => x,
            Err(r) => return r,
        };
        let r = self.evaluate(t, tr);
        GOALS.with(|g| {
            let mut g = g.borrow_mut();
            g.stack.pop();
            let h = g.peak - d;
            if g.guesses == before {
                g.done.insert(key, (r, h));
            }
            g.peak = g.peak.max(outer_peak);
        });
        r
    }

    /// An impl of tr for t's struct is for t itself: for an instance (`W<u8>`), an impl whose self type matches it, or
    /// one for every instance (`impl<T> A for W<T>`, `impl A for W`)
    pub fn impl_applies(&self, t: Ty, tr: &str) -> bool {
        self.impl_certainty(t, tr) != Certainty::No
    }

    /// impl_applies, with how sure it is: the bounds of the impl that matches are nested goals
    fn impl_certainty(&self, t: Ty, tr: &str) -> Certainty {
        let Ty::Struct(sid) = t else { return Certainty::Yes };
        let b = self.base_of(sid);
        match self.impl_selfs.get(&(b, tr.to_string())) {
            Some(v) if b != sid => Certainty::any(v.iter().map(|(st, n, bounds)| {
                let mut sol = vec![None; *n];
                if !(self.match_ty(*st, t, &mut sol) && self.refs_agree(*st, t, 0)) {
                    return Certainty::No;
                }
                // (a bound of a trait of the program's holds by its impls; std's are not checked)
                Certainty::all(bounds.iter().map(|(i, b)| match sol.get(*i).copied().flatten() {
                    Some(a) if self.user_traits.contains(b) => self.goal(a, b),
                    _ => Certainty::Yes,
                }))
            })),
            _ => Certainty::Yes,
        }
    }

    /// impl_applies for implements_concrete's answer, noting how sure it is for evaluate (NOTED): the answer is
    /// implements_concrete's own, so nothing runs between this and evaluate reading it but returns
    fn impl_applies_noted(&self, t: Ty, tr: &str) -> bool {
        let c = self.impl_certainty(t, tr);
        NOTED.with(|n| n.set(Some(c)));
        c != Certainty::No
    }

    /// The references and raw pointers in a and b (a pattern with `Param`s, a type) agree in mutability, as match_ty
    /// does not check: `W<&mut i32>` is not `W<&i32>`, nor `W<*mut i32>` `W<*const i32>`, nor `W<&i32>` `W<*const i32>`
    pub fn refs_agree(&self, a: Ty, b: Ty, depth: u32) -> bool {
        match (a, b) {
            (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => m == n && self.refs_agree(*x, *y, depth + 1),
            // (match_ty lets a raw pointer pattern take a reference, as a call coerces it; a self type does not)
            (Ty::Ptr(..), Ty::Ref(..)) | (Ty::Ref(..), Ty::Ptr(..)) => false,
            (Ty::Array(x, _), Ty::Array(y, _)) | (Ty::Slice(x), Ty::Slice(y)) | (Ty::Box(x), Ty::Box(y)) => self.refs_agree(*x, *y, depth + 1),
            (Ty::Fn(f), Ty::Fn(g)) if f != g && depth < 16 => {
                f.params.len() == g.params.len() && f.params.iter().zip(&g.params).chain([(&f.ret, &g.ret)]).all(|(&p, &q)| self.refs_agree(p, q, depth + 1))
            }
            (Ty::Struct(x), Ty::Struct(y)) if x != y && depth < 16 => {
                self.structs[x as usize].args.iter().zip(&self.structs[y as usize].args).all(|(&p, &q)| self.refs_agree(p, q, depth + 1))
            }
            _ => true,
        }
    }

    /// implements, not counting a blanket impl of tr (`impl<T: Marker> Other for T`): an impl for t's type itself
    pub fn implements_concrete(&self, t: Ty, tr: &str) -> bool {
        // (a placeholder implements the traits its parameter's bounds name, and the auto traits)
        if let Ty::Struct(sid) = t {
            if let Some(bs) = &self.structs[sid as usize].placeholder {
                let name = |b: &str| b.split('<').next().unwrap_or(b).trim().to_string();
                // (and those their supertraits give: `O: ByteOrder` with `trait ByteOrder: Copy + ..` is Copy, as
                // zerocopy's `self.get()` of a `&U16<O>` with `#[derive(Copy)] struct U16<O>` needs)
                return matches!(tr, "Sized" | "Send" | "Sync" | "Unpin")
                    || bs.iter().any(|b| b == tr || name(b) == name(tr))
                    || (!tr.contains('<') && bs.iter().any(|b| self.bound_implies(b, &[tr], false, 0)));
            }
        }
        // (std's Pointer of references, raw pointers and Box, whose address the compiler writes itself; `__p_Pointer`
        // where the program has a Pointer of its own, which this is not)
        let std_pointer = if self.traits.contains_key("__p_Pointer") { tr == "__p_Pointer" } else { tr == "Pointer" };
        if std_pointer && matches!(t, Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_)) {
            return true;
        }
        if matches!(t, Ty::Ref(..)) && !self.ref_impls.is_empty() && self.ref_impls.contains(&(t, tr.to_string())) {
            return true;
        }
        if matches!(t, Ty::Ref(..) | Ty::Box(_)) && self.ref_impl_pat_holds(t, tr) {
            return true;
        }
        // (`t: From<t>`: std's `impl<T> From<T> for T`, compared without lifetimes (`&'a str: From<&'de str>` with
        // `V = &'de str`, serde's `next_value::<V>` of a `V: From<&'de str>`))
        if let Some(x) = tr.strip_prefix("From").map(str::trim).and_then(|r| r.strip_prefix('<')).and_then(|r| r.strip_suffix('>')) {
            if !self.has_param(t) {
                let plain = |s: &str| crate::traits::instantiate_bound(self, s, &[], &[]).unwrap_or_default().replace(' ', "");
                if !x.contains("::") && !plain(x).is_empty() && plain(x) == plain(&self.tn(t)) {
                    return true;
                }
            }
        }
        if let Some(r) = self.implements_std(t, tr) {
            return r;
        }
        if tr == "Clone" {
            if let Some(payload) = self.manually_drop_payload(t) {
                return !self.maybe_unsized(payload) && !self.surely_not_clone_impl(payload, 0, true) && self.implements(payload, tr);
            }
        }
        // (every type is Sized but str, slices and dyn Trait)
        if tr == "Sized" {
            return !matches!(t, Ty::Str | Ty::Slice(_) | Ty::Dyn(_));
        }
        // (auto traits: structurally, Rc / raw pointers are not Send, also Cell / RefCell are not Sync)
        if tr == "Send" || tr == "Sync" {
            return self.auto_trait(t, tr == "Sync", 0);
        }
        // (the unwind-safety auto traits: structurally, as std's impls say)
        if tr == "UnwindSafe" || tr == "RefUnwindSafe" {
            return self.unwind_safe(t, tr == "RefUnwindSafe", 0);
        }
        // (Unpin: every type here; nothing is pinned behind the program's back)
        if tr == "Unpin" {
            return true;
        }
        // (`Box<T>` is Clone / PartialEq / Eq / PartialOrd / Ord / Debug / Display / Hash / Default when T is)
        if let Ty::Box(i) = t {
            if matches!(tr, "Clone" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Debug" | "Display" | "Hash" | "Default") {
                return self.implements(*i, tr);
            }
        }
        // (`#[derive(Clone)] struct S<T>(PhantomData<T>)`: a derived impl of the program's requires the trait of each
        // type argument, `S<X>: Clone` needs `X: Clone`)
        if let Ty::Struct(sid) = t {
            let b = self.base_of(sid);
            // (`#[derive(Default)]` on an enum takes its `#[default]` unit variant: no bound on the arguments)
            if b != sid && !(tr == "Default" && self.structs[b as usize].is_enum) && self.derived.get(&b).is_some_and(|ds| ds.iter().any(|d| d == tr)) && self.struct_item.get(b as usize).is_some_and(|&i| i < self.prelude_from) {
                return self.structs[sid as usize].args.iter().all(|&a| matches!(a, Ty::Array(Ty::Unit, _) | Ty::ConstArg(_)) || self.has_param(a) || self.implements(a, tr));
            }
        }
        // Const arguments are encoded as array lengths when they fit.
        if tr == CONST_GENERIC || tr.strip_prefix(CONST_GENERIC).is_some_and(|r| r.starts_with(':')) {
            return matches!(t, Ty::Array(Ty::Unit, _) | Ty::ConstArg(_));
        }
        // The built-in AsRef<str> / AsRef<[T]> (strings, Vec, arrays, slices and references to them)
        if tr.starts_with("AsRef") && tr.contains('<') {
            let inner: String = tr["AsRef".len()..].chars().filter(|c| !c.is_whitespace()).collect();
            let mut b = t;
            while let Ty::Ref(_, i) = b {
                b = *i;
            }
            // (std's String / Vec / PathBuf, not a program's type of the name)
            let name = match b {
                Ty::Struct(sid) if self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from) => {
                    self.structs[self.base_of(sid) as usize].name.as_str()
                }
                _ => "",
            };
            let text = b == Ty::Str || name == "String";
            // (std's `impl<T: ?Sized + ToOwned> AsRef<T> for Cow<'_, T>`: the prelude's Cow<[T]> is `Cow<T>`, its
            // Cow<str> `__CowStr` (regex's `no_expansion(self)` of `impl Replacer for Cow<'a, [u8]>`))
            let cow_str = name == "__CowStr";
            let seq = matches!(b, Ty::Array(..) | Ty::Slice(_)) || name == "Vec" || name == "Cow";
            if (text && (inner == "<str>" || inner == "<[u8]>")) || (cow_str && inner == "<str>") || (seq && inner.starts_with("<[")) {
                return true;
            }
            // (std's AsRef<Path> / AsRef<OsStr> of str, String, Cow<str> and PathBuf: the prelude's Path and OsStr are
            // str, a PathBuf its String)
            let os = inner.strip_prefix('<').and_then(|r| r.strip_suffix('>')).is_some_and(|i| self.std_text_alias(i));
            let path_buf = name == "PathBuf";
            if os && (text || cow_str || path_buf) {
                return true;
            }
            if let Ty::Struct(sid) = b {
                return self.impls.contains(&(self.base_of(sid), "AsRef".to_string()));
            }
            return false;
        }
        // The built-in AsMut<[T]> of arrays, slices and Vec, AsMut<str> of str and String, and std's `impl AsMut<U>
        // for &mut T` (through `&mut` only, not `&`). A program's own impls are asked below, by the trait's name
        if tr.starts_with("AsMut") && tr.contains('<') {
            let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            let inner = squeeze(&tr["AsMut".len()..]);
            let mut b = t;
            while let Ty::Ref(true, i) = b {
                b = *i;
            }
            // (std's String / Vec, not a program's type of the name)
            let name = match b {
                Ty::Struct(sid) if self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.prelude_from) => {
                    self.structs[self.base_of(sid) as usize].name.as_str()
                }
                _ => "",
            };
            let elem = match b {
                Ty::Array(e, _) | Ty::Slice(e) => Some(*e),
                Ty::Struct(sid) if name == "Vec" => self.structs[sid as usize].args.first().copied(),
                _ => None,
            };
            // (and a Vec's AsMut<Vec<T>>)
            if elem.is_some_and(|e| inner == squeeze(&format!("<[{}]>", self.tn(e))))
                || ((b == Ty::Str || name == "String") && inner == "<str>")
                || (name == "Vec" && inner == squeeze(&format!("<{}>", self.tn(b))))
            {
                return true;
            }
        }
        // std's Extend of Vec<T> (`Extend<T>`, and `Extend<&T>` of a Copy T) and of String (`char`, `&char`, `&str`,
        // `String`), whose own `extend` takes any of them; a program's own impls by their argument (a type with none is
        // asked below, by the trait's name)
        if let Some(x) = tr.strip_prefix("Extend").map(str::trim).and_then(|r| r.strip_prefix('<')).and_then(|r| r.strip_suffix('>')) {
            if let Ty::Struct(sid) = t {
                // (the argument's text without lifetimes or white space: `&'a bool` is `&bool`)
                let mut x2 = String::new();
                let mut cs = x.chars().peekable();
                while let Some(c) = cs.next() {
                    if c == '\'' {
                        while cs.next_if(|c| c.is_alphanumeric() || *c == '_').is_some() {}
                    } else if !c.is_whitespace() {
                        x2.push(c);
                    }
                }
                let base = self.base_of(sid);
                let name = self.structs[base as usize].name.as_str();
                if self.struct_item.get(base as usize).is_some_and(|&i| i >= self.prelude_from) {
                    let args = self.structs[sid as usize].args.as_slice();
                    let item_name = |t| self.tn(t).split_whitespace().collect::<String>();
                    let valid_key = |key| match name {
                        "HashSet" | "HashMap" => self.implements(key, "Eq") && self.implements(key, "Hash"),
                        "BinaryHeap" | "BTreeSet" | "BTreeMap" => self.implements(key, "Ord"),
                        _ => true,
                    };
                    match (name, args) {
                        // (a set's or a map's hasher, after its elements, is not one)
                        ("Vec" | "VecDeque" | "BinaryHeap" | "HashSet" | "BTreeSet", &[e]) | ("HashSet", &[e, _]) if valid_key(e) => {
                            let item = item_name(e);
                            if x2 == item || (x2 == format!("&{item}") && self.implements(e, "Copy")) { return true; }
                        }
                        ("HashMap" | "BTreeMap", &[k, v]) | ("HashMap", &[k, v, _]) if valid_key(k) => {
                            let (key, value) = (item_name(k), item_name(v));
                            if x2 == format!("({key},{value})") || x2 == format!("(&{key},&{value})")
                                && self.implements(k, "Copy") && self.implements(v, "Copy") { return true; }
                        }
                        ("String", _) if matches!(x2.as_str(), "char" | "&char" | "&str" | "String") => return true,
                        _ => {}
                    }
                }
                // (a program's own impls for the type: one whose argument is the bound's (`impl Extend<u8> for Bits`
                // is no `Extend<bool>`), or one with the impl's parameters in it, which is taken to fit)
                let own: Vec<&(Ty, Vec<Ty>, usize)> =
                    self.impl_targs.get("Extend").map_or(vec![], |v| v.iter().filter(|(s, _, n)| self.match_ty(*s, t, &mut vec![None; *n])).collect());
                if !own.is_empty() {
                    let squeeze = |s: String| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
                    return own.iter().any(|(_, a, _)| a.len() != 1 || self.has_param(a[0]) || squeeze(self.tn(a[0])) == x2);
                }
            }
        }
        // (`t: PartialEq<X>` / `PartialOrd<X>`: t's own comparison when X is t, or a program's `impl PartialEq<X> for
        // t` by its argument's text (`impl PartialEq<u16> for A`, `T: PartialEq<U>` with U = u16), one whose argument
        // has the impl's parameters taken to fit by its head (`impl<T, U> PartialEq<V<U>> for V<T>`): the prelude's
        // traits take no argument, so `impls` has them by name alone, and `peq` / `pord` the impls with one)
        if let Some((n, x)) = ["PartialEq", "PartialOrd"].into_iter().find_map(|n| {
            tr.strip_prefix(n).map(str::trim).and_then(|r| r.strip_prefix('<')).and_then(|r| r.strip_suffix('>')).map(|x| (n, x))
        }) {
            let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            let x2 = squeeze(x);
            if x2 == squeeze(&self.tn(t)) {
                return self.implements(t, n);
            }
            let head = |s: &str| s.split('<').next().unwrap_or(s).to_string();
            // (the impls' `eq` / `partial_cmp`, `fn eq(&self, other: &Rhs)`: Self matched by t, Rhs by X)
            let fits = if n == "PartialEq" { &self.peq } else { &self.pord }.iter().any(|&id| {
                let sg = &self.sigs[id as usize];
                let (Some(&Ty::Ref(_, st)), Some(&Ty::Ref(_, rt))) = (sg.params.first(), sg.params.get(1)) else { return false };
                let mut sol = vec![None; sg.generics.len()];
                self.match_ty(*st, t, &mut sol)
                    && match self.partial_subst(*rt, &sol) {
                        Ty::Param(_) => true,
                        at if self.has_param(at) => head(&squeeze(&self.tn(at))) == head(&x2),
                        at => squeeze(&self.tn(at)) == x2,
                    }
            });
            if fits {
                return true;
            }
        }
        // The targets of collect (built-in): String / Vec / HashMap and so on
        if tr.starts_with("FromIterator") {
            if let Ty::Struct(sid) = t {
                let n = self.structs[self.base_of(sid) as usize].name.as_str();
                if matches!(n, "String" | "Vec" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap" | "Option" | "Result") {
                    return true;
                }
            }
        }
        // (std's `From<X> for Vec<E>`, which zustc's `Vec::from` builds by X's type (vec_from), as a bound:
        // `R: From<Cow<'a, [u8]>>` with R = Vec<u8> (serde's borrow_cow_bytes), `R: From<&str>`)
        if let (Ty::Struct(sid), Some(x)) = (t, tr.strip_prefix("From").and_then(|r| r.trim().strip_prefix('<')).and_then(|r| r.strip_suffix('>'))) {
            let base = self.base_of(sid);
            if self.structs[base as usize].name == "Vec" && self.struct_item.get(base as usize).is_some_and(|&i| i >= self.prelude_from) {
                if let Some(&e) = self.structs[sid as usize].args.first() {
                    let plain = |s: &str| crate::traits::instantiate_bound(self, s, &[], &[]).unwrap_or_default().replace(' ', "");
                    let x = plain(x);
                    let en = plain(&self.tn(e));
                    let u8s = e == Ty::U8;
                    // (the borrowed forms clone the elements: std has them for `E: Clone` only)
                    let borrowed = [format!("&[{en}]"), format!("&mut[{en}]"), format!("Cow<[{en}]>"), format!("Cow<{en}>")].iter().any(|f| *f == x) || x.starts_with(&format!("&[{en};"));
                    let owned = [format!("Box<[{en}]>"), format!("VecDeque<{en}>"), format!("BinaryHeap<{en}>"), format!("Vec<{en}>")].iter().any(|f| *f == x) || x.starts_with(&format!("[{en};"));
                    let fits = owned || (borrowed && self.implements(e, "Clone")) || (u8s && matches!(x.as_str(), "&str" | "String" | "CString"));
                    if fits {
                        return true;
                    }
                }
            }
        }
        // (`t: Into<X>` for a type X of the program's: std's `impl<T, U: From<T>> Into<U> for T`, so X's `From<t>`, X
        // itself, or the program's `impl Into<X> for t`; anything else as before)
        if let Some(x) = tr.strip_prefix("Into").and_then(|r| r.trim().strip_prefix('<')).and_then(|r| r.strip_suffix('>')).map(str::trim) {
            // (t itself, compared without lifetimes: `Range<Cursor>: Into<Range<Cursor<'a>>>` (syn's Error::new_range),
            // by std's `impl<T> From<T> for T`)
            let plain = |s: &str| crate::traits::instantiate_bound(self, s, &[], &[]).unwrap_or_default().replace(' ', "");
            let target = plain(x);
            let head = target.split('<').next().unwrap_or(&target);
            let name = match head.split_once("::") {
                Some(("std" | "core" | "alloc", rest)) => rest.rsplit("::").next().unwrap_or(rest),
                _ => head,
            };
            // An alias used as the target (e.g. OsString in the prelude) has the conversions of the type it names.
            let alias = self.aliases.contains_key(name).then(|| {
                let (_, args) = crate::ast_summary::bound_args(tr)?;
                let [arg] = args.as_slice() else { return None };
                self.resolve(arg).ok()
            }).flatten();
            if !self.has_param(t) && alias.map_or_else(|| target == plain(&self.tn(t)), |ty| ty == t) {
                return true;
            }
            let target = alias.map_or(target, |ty| plain(&self.tn(ty)));
            // (std's `From<&str> / From<String> for Vec<u8>` and `From<&[T]> for Vec<T>` (regex-syntax's
            // `B: Into<Vec<u8>>` given a `&str`))
            if target.starts_with("Vec<") {
                let from = match t {
                    Ty::Ref(false, Ty::Str) => Some("Vec<u8>".to_string()),
                    // (`From<&[T]>` / `From<&[T; N]>` ask `T: Clone`)
                    Ty::Ref(_, Ty::Slice(e) | Ty::Array(e, _)) if self.implements(**e, "Clone") => Some(format!("Vec<{}>", self.tn(**e))),
                    Ty::Struct(sid) if self.structs[self.base_of(sid) as usize].name == "String" => Some("Vec<u8>".to_string()),
                    _ => None,
                };
                if from.is_some_and(|f| plain(&f) == target) {
                    return true;
                }
            }
            // (std's `From<Vec<T>> for Box<[T]>` and `From<String> for Box<str>` (regex-syntax's `B: Into<Box<[u8]>>`))
            if target.starts_with("Box<") && let Ty::Struct(sid) = t {
                match self.structs[self.base_of(sid) as usize].name.as_str() {
                    "Vec" if self.structs[sid as usize].args.first().is_some_and(|&e| target == plain(&format!("Box<[{}]>", self.tn(e)))) => return true,
                    "String" if target == "Box<str>" => return true,
                    _ => {}
                }
            }
            // (std's `From<&[T]> for Box<[T]>` (T: Clone) and `From<&str> for Box<str>`)
            if target.starts_with("Box<") {
                match t {
                    Ty::Ref(_, Ty::Slice(e)) if self.implements(**e, "Clone") && target == plain(&format!("Box<[{}]>", self.tn(**e))) => return true,
                    Ty::Ref(_, Ty::Str) if target == "Box<str>" => return true,
                    _ => {}
                }
            }
            let xt = alias
                .or_else(|| self.struct_index.get(x).filter(|&&xs| self.structs[xs as usize].generics.is_empty()).copied().map(Ty::Struct))
                .or_else(|| {
                    if !x.contains('<') { return None; }
                    let (_, args) = crate::ast_summary::bound_args(tr)?;
                    let [arg] = args.as_slice() else { return None };
                    self.resolve(arg).ok()
                });
            if let Some(boxed @ Ty::Box(Ty::Dyn(object))) = xt {
                let (principal, send, sync) = crate::types::dyn_autos(object);
                if principal == "Error" && send == sync {
                    fn owns_error_data(p: &Program, ty: Ty, depth: u32) -> bool {
                        if depth > 32 { return false; }
                        match ty {
                            Ty::Ref(..) | Ty::Dyn(_) | Ty::Param(_) | Ty::Assoc(_) => false,
                            Ty::Box(inner) | Ty::Ptr(_, inner) | Ty::Slice(inner) | Ty::Array(inner, _) => owns_error_data(p, *inner, depth + 1),
                            Ty::Struct(id) => adt_region_count(p, p.base_of(id)) == 0
                                && p.structs[id as usize].args.iter().all(|&arg| owns_error_data(p, arg, depth + 1)),
                            _ => true,
                        }
                    }
                    let supported = |value| {
                        !self.maybe_unsized(value) && self.implements(value, "Error")
                            && (!send || (self.implements(value, "Send") && self.implements(value, "Sync")))
                            && owns_error_data(self, value, 0)
                    };
                    if t == boxed || match t {
                        Ty::Ref(false, Ty::Str) => true,
                        Ty::Struct(sid) if self.structs[sid as usize].name == "String"
                            && self.struct_item.get(sid as usize).is_some_and(|&i| i >= self.std_items_from) => true,
                        Ty::Box(inner) => supported(*inner),
                        value => supported(value),
                    } {
                        return true;
                    }
                }
            }
            if let Some(xt @ Ty::Struct(_)) = xt {
                // (an impl whose parameters' bounds hold of what they matched: `impl<T: Marker> From<W<T>> for J` is
                // not `W<u8>`'s without `u8: Marker`)
                let hit = |trn: &str, st: Ty, arg: Ty| {
                    let bounds = self.impl_targ_bounds.get(trn);
                    self.impl_targs.get(trn).is_some_and(|v| {
                        v.iter().enumerate().any(|(k, (s, a, n))| {
                            let mut sol = vec![None; *n];
                            a.len() == 1
                                && self.match_ty_exact(*s, st, &mut sol)
                                && self.match_ty_exact(a[0], arg, &mut sol)
                                && bounds.and_then(|b| b.get(k)).is_none_or(|bs| {
                                    bs.iter().zip(&sol).all(|(bs, a)| match a {
                                        Some(a) if !self.has_param(*a) => bs.iter().all(|b| relaxed_bound(b) || self.implements(*a, b)),
                                        _ => true,
                                    })
                                })
                        })
                    })
                };
                if t == xt || hit("From", xt, t) || hit("Into", t, xt) {
                    return true;
                }
            }
        }
        // `Iterator<Item = T>` is checked by the trait's name (the caller solves the associated type constraint)
        if let Some(i) = tr.find('<') {
            if parse_fn_bound(tr).is_none() {
                // (the trait's name alone: its certainty goes on to evaluate, as impl_applies_noted's does)
                let c = self.evaluate(t, tr[..i].trim());
                NOTED.with(|n| n.set(Some(c)));
                return c != Certainty::No;
            }
        }
        match t {
            Ty::Struct(sid) if self.closure_of_struct.contains_key(&self.base_of(sid)) => {
                // Closures: the Fn traits, and Copy / Clone when every capture is Copy
                parse_fn_bound(tr).is_some()
                    || matches!(tr, "Fn" | "FnMut" | "FnOnce" | "Sized")
                    || (matches!(tr, "Copy" | "Clone")
                        && self.structs[sid as usize]
                            .fields
                            .iter()
                            .all(|f| self.implements(f.1, tr)))
            }
            // The prelude flattens either a collection or an iterator.
            Ty::Struct(_) | Ty::Box(_) | Ty::Ref(..) if tr == "__Flat" => self.flat_collection_item(t).is_some() || self.implements(t, "Iterator"),
            // Tuples: when every element implements it (as core's impls do)
            Ty::Struct(sid) if self.is_tuple(sid) => {
                if matches!(
                    tr,
                    "Copy" | "Clone" | "Sized" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash" | "Debug" | "Default"
                ) {
                    self.structs[sid as usize].fields.iter().all(|f| self.implements(f.1, tr))
                } else {
                    // The user's `impl<A, B> Tr for (A, B)`: its self type matches t, and its bounds hold (as a struct's)
                    self.impls.contains(&(self.base_of(sid), tr.to_string())) && self.impl_applies_noted(t, tr)
                }
            }
            // The prelude's collections and Option are Default (empty / None: an all-zero bit pattern)
            Ty::Struct(sid)
                if tr == "Default"
                    && matches!(
                        self.structs[self.base_of(sid) as usize].name.as_str(),
                        "Vec" | "String" | "HashMap" | "BinaryHeap" | "Option"
                    ) =>
            {
                true
            }
            // Vec / String compare depending on their elements (before the methods below: `Vec<NoClone>` has a clone method)
            Ty::Struct(sid)
                if matches!(tr, "PartialOrd" | "Ord" | "Eq" | "Hash" | "PartialEq" | "Clone")
                    && matches!(self.structs[self.base_of(sid) as usize].name.as_str(), "Vec" | "String") =>
            {
                self.structs[sid as usize].args.iter().all(|&a| self.implements(a, tr))
            }
            // Types with eq / clone methods (the prelude's String / Vec and so on; a program's own type with an impl of
            // the trait: an inherent `fn clone` alone is no Clone)
            Ty::Struct(sid)
                if ((tr == "PartialEq" && self.method(sid, "eq").is_some())
                    || (tr == "Clone" && self.method(sid, "clone").is_some()))
                    && {
                        let b = self.base_of(sid);
                        !self.struct_item.get(b as usize).is_some_and(|&ii| ii < self.prelude_from)
                            || self.impls.contains(&(b, tr.to_string()))
                    } =>
            {
                true
            }
            // (an impl for the struct, whose self type t matches and whose bounds t's arguments meet: `impl<T: Bar> Foo
            // for W<T>` is not for W<u8> without `impl Bar for u8`, `impl Foo for W<i32>` is not for W<u8> (issue #2))
            Ty::Struct(sid) => self.impls.contains(&(self.base_of(sid), tr.to_string())) && self.impl_applies_noted(t, tr),
            // (arrays / slices: comparison, Debug and Hash when the element implements them)
            Ty::Array(e, _) => {
                tr == "Sized"
                    || (matches!(tr, "Copy" | "Clone" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Debug" | "Hash" | "Default")
                        && self.implements(*e, tr))
                    || self.slice_impl_fits(t, tr)
            }
            Ty::Str => {
                matches!(tr, "Display" | "Debug" | "PartialEq" | "Eq" | "Hash" | "PartialOrd" | "Ord")
                    || tr == "ToOwned" && !self.user_traits.contains(tr)
                    || self.prim_has(Ty::Str, tr)
            }
            Ty::Slice(e) => {
                (matches!(tr, "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Debug" | "Hash") && self.implements(*e, tr))
                    || tr == "ToOwned" && !self.user_traits.contains(tr) && self.implements(*e, "Clone")
                    || self.slice_impl_fits(t, tr)
            }
            // (`dyn Tr` implements Tr, and the other traits written in it: `dyn Tr + Send`; the bindings of
            // `dyn Tr<Y = T>` must meet the bounds of `type Y: B;`)
            Ty::Dyn(d) => d.split('+').any(|p| {
                let p = p.trim();
                let (name, args) = match p.find('<') {
                    Some(i) => (p[..i].trim(), p[i + 1..].trim_end_matches('>')),
                    None => (p, ""),
                };
                let name = name.rsplit("::").next().unwrap_or(name);
                // (and the supertraits of a trait written in it: `&dyn Error` is Display, as tokio's
                // `display_eq(inner, ..)` of an `io::Error`'s `get_ref()` needs)
                (name == tr && self.dyn_bindings_ok(name, args))
                    || (name != tr && !tr.contains('<') && !matches!(name, "Send" | "Sync" | "Unpin") && self.traits.contains_key(name) && self.bound_implies(name, &[tr], false, 0))
            }) || (!self.dyn_impls.is_empty() && {
                // (the program's impl for objects of its trait, `impl WasmClosure for dyn Fn() -> R`)
                let first = d.split('+').next().unwrap_or(d).trim();
                let name = first.split(|c: char| c == '(' || c == '<').next().unwrap_or(first).trim();
                self.dyn_impls.contains(&(tr.to_string(), name.rsplit("::").next().unwrap_or(name).to_string()))
            }) || (!self.dyn_impls_exact.is_empty() && self.dyn_impls_exact.contains(&(tr.to_string(), dyn_first(d))))
                || (tr == "Debug" && self.dyn_any_debug(d)),
            // Fn pointers: the Fn traits (with a matching argument count) and Copy
            // (impls for fn pointers / raw pointers / `!`: the exact type, or a generic one (None) of that kind)
            Ty::Fn(_) | Ty::Ptr(..) | Ty::Never
                if !self.fnptr_impls.is_empty()
                    && (self.fnptr_impls.contains(&(Some(t), tr.to_string()))
                        || (self.fnptr_impls.contains(&(None, tr.to_string())) && self.has_kind_impl(t, tr))) =>
            {
                true
            }
            Ty::Fn(f) => match parse_fn_bound(tr) {
                Some((_, ps, _)) => ps.len() == f.params.len(),
                None => matches!(tr, "Fn" | "FnMut" | "FnOnce" | "Copy" | "Clone" | "Sized" | "PartialEq" | "Eq"),
            },
            Ty::Ref(_, Ty::Slice(_)) if tr == "Default" => true,
            Ty::Ref(false, Ty::Slice(_)) if self.ref_slice_traits.contains(tr) => true,
            // (std's blanket impls for `&mut T` of the traits whose methods take `&mut self`: `impl<W: Write + ?Sized>
            // Write for &mut W` and the like, so a `&mut Formatter` is a `W: fmt::Write` (regex-syntax's printer))
            Ty::Ref(true, i) if matches!(tr, "__FWr" | "Write" | "Read" | "BufRead" | "Seek" | "Iterator" | "Hasher") => self.implements(*i, tr),
            // Built-in types: marker traits, comparison, defaults and so on (what core implements)
            Ty::Ref(true, _) => tr == "Sized",
            Ty::Box(_) => matches!(tr, "Sized" | "Drop") || self.prim_has(t, tr),
            // `&T: Display` / `Debug` / `Hash` depend on T
            Ty::Ref(_, i) if matches!(tr, "Display" | "Debug" | "Hash" | "PartialOrd" | "Ord") => {
                self.implements(*i, tr)
            }
            Ty::Ptr(..) | Ty::Ref(..) => {
                matches!(tr, "Copy" | "Clone" | "Sized" | "PartialEq" | "Eq")
            }
            Ty::F32 | Ty::F64 => matches!(
                tr,
                "Copy" | "Clone" | "Sized" | "PartialEq" | "PartialOrd" | "Default" | "Debug" | "Display"
            ) || NUM_OPS.contains(&tr) || matches!(tr, "FromStr" | "ToString") || self.prim_has(t, tr),
            // (the operators core implements for integers: `T: Add<Output = T>` with T = i32)
            t if t.is_int() && (NUM_OPS.contains(&tr) || INT_OPS.contains(&tr) || matches!(tr, "FromStr" | "ToString")) => true,
            Ty::Bool | Ty::Char if matches!(tr, "FromStr" | "ToString") || (t == Ty::Bool && matches!(tr, "Not" | "BitAnd" | "BitOr" | "BitXor")) => true,
            Ty::Unit if tr == "Debug" => true,
            t if t.is_int() || matches!(t, Ty::Bool | Ty::Char) => {
                matches!(
                    tr,
                    "Copy"
                        | "Clone"
                        | "Sized"
                        | "PartialEq"
                        | "Eq"
                        | "PartialOrd"
                        | "Ord"
                        | "Default"
                        | "Debug"
                        | "Display"
                        | "Hash"
                ) || self.prim_has(t, tr)
            }
            _ => matches!(tr, "Copy" | "Clone" | "Sized") || self.prim_has(t, tr),
        }
    }

    /// Preserve the supertrait's arguments when an impl's method uses an inherited associated type of Self.
    fn note_inherited_assoc_types(
        &self, trait_name: &str, arguments: &[TySyn], self_ty: &TySyn, own: &mut Vec<(String, Vec<String>, TySyn)>,
    ) {
        // A repeated supertrait can be inherited with different arguments. Leave that projection
        // to ordinary resolution instead of choosing the first inheritance path.
        let mut supertraits: FxMap<&str, bool> = FxMap::default();
        let mut pending = vec![trait_name];
        while let Some(name) = pending.pop() {
            if supertraits.get(name) == Some(&true) {
                continue;
            }
            let repeated = supertraits.contains_key(name);
            supertraits.insert(name, repeated);
            pending.extend(self.trait_supers.get(name).into_iter().flatten().map(String::as_str));
        }
        let Some(arguments) = arguments.iter().map(|argument| self.inherited_arg_text(argument)).collect::<Option<Vec<_>>>() else { return };
        let Some(self_text) = self.inherited_arg_text(self_ty) else { return };
        let mut owners = FxMap::<&str, Option<&str>>::default();
        for (owner, name) in self.assoc_bounds.keys() {
            if owner == trait_name || own.iter().any(|(defined, _, _)| defined == name)
                || self.assoc_bounds.contains_key(&(trait_name.to_string(), name.clone()))
            {
                continue;
            }
            if let Some(&repeated) = supertraits.get(owner.as_str()) {
                owners.entry(name).and_modify(|earlier| *earlier = None).or_insert((!repeated).then_some(owner));
            }
        }
        for (name, owner) in owners {
            let Some(owner) = owner else { continue };
            let Some(super_arguments) = self.super_args(trait_name, &arguments, owner, 0).filter(|args| !args.is_empty()) else {
                continue;
            };
            let written = format!("{owner}<{}>", super_arguments.join(","));
            let substituted = crate::parse::rewrite_tokens(&written, &mut |index, tokens| {
                (tokens[index].text == "Self").then(|| self_text.clone())
            });
            let Some((_, super_arguments)) = crate::ast_summary::bound_args(substituted.as_deref().unwrap_or(&written)) else { continue };
            let parts = std::iter::once(self_ty.clone()).chain(super_arguments).collect();
            let projection = TySyn::Assoc(Box::new(TySyn::Tuple(parts)), format!("{}{owner}#{name}", crate::ast_types::TARGS_PREFIX));
            own.push((name.to_string(), vec![], projection));
        }
    }

    /// Render an impl's argument as written type syntax for substitution into a supertrait path.
    fn inherited_arg_text(&self, ty: &TySyn) -> Option<String> {
        let inner = |ty: &TySyn| self.inherited_arg_text(ty);
        let list = |types: &[TySyn]| types.iter().map(inner).collect::<Option<Vec<_>>>().map(|types| types.join(","));
        Some(match ty {
            TySyn::Named(name) => name.clone(),
            TySyn::Prim(ty) => self.tn(*ty),
            TySyn::App(name, args) => format!("{name}<{}>", list(args)?),
            TySyn::Tuple(types) if types.len() == 1 => format!("({},)", inner(&types[0])?),
            TySyn::Tuple(types) => format!("({})", list(types)?),
            TySyn::Ref(mutable, ty) => format!("&{}({})", if *mutable { "mut " } else { "" }, inner(ty)?),
            TySyn::Ptr(mutable, ty) => format!("*{} ({})", if *mutable { "mut" } else { "const" }, inner(ty)?),
            TySyn::Array(ty, len) => {
                let len = match len { ArrLen::Lit(len) => len.to_string(), ArrLen::Const(len) => len.clone() };
                format!("[{}; {len}]", inner(ty)?)
            }
            TySyn::ConstExpr(expr) => format!("{{{expr}}}"),
            TySyn::Slice(ty) => format!("[{}]", inner(ty)?),
            TySyn::Str => "str".to_string(),
            TySyn::Dyn(bounds) => format!("dyn {bounds}"),
            TySyn::FnPtr(types) => {
                let (result, parameters) = types.split_last()?;
                format!("fn({}) -> {}", list(parameters)?, inner(result)?)
            }
            TySyn::Infer => "_".to_string(),
            TySyn::Assoc(..) => return None,
        })
    }

    /// The bounds trait tr declares on its associated type name, or the supertrait that declares it (`trait X: Super
    /// {}` with `trait Super { type Y: Clone; }`: X's Y is Super's)
    pub fn assoc_bounds_of(&self, tr: &str, name: &str) -> Option<&Vec<String>> {
        if let Some(bs) = self.assoc_bounds.get(&(tr.to_string(), name.to_string())) {
            return Some(bs);
        }
        // (through the supertraits, each once: a chain of any length, and a cycle ends)
        let mut seen = vec![tr.to_string()];
        let mut todo = vec![tr.to_string()];
        while let Some(t) = todo.pop() {
            for sup in self.trait_supers.get(&t).into_iter().flatten() {
                let sup = sup.split('<').next().unwrap_or(sup).trim();
                let sup = sup.rsplit("::").next().unwrap_or(sup);
                if seen.iter().any(|x| x == sup) {
                    continue;
                }
                if let Some(bs) = self.assoc_bounds.get(&(sup.to_string(), name.to_string())) {
                    return Some(bs);
                }
                seen.push(sup.to_string());
                todo.push(sup.to_string());
            }
        }
        None
    }

    /// Bounds declared on the projection named by a type alias, with their declaration's bindings.
    pub fn alias_projection_bounds(&self, written: &TySyn, caller: &TyEnv) -> Option<(&[String], TyEnv)> {
        let (alias, args) = match written {
            TySyn::Named(alias) => (alias, &[][..]),
            TySyn::App(alias, args) => (alias, args.as_slice()),
            _ => return None,
        };
        let (parameters, TySyn::Assoc(base, name)) = self.aliases.get(alias)? else { return None };
        let (owner, trait_args, tr, member) = if let Some(qualified) = name.strip_prefix(crate::ast_types::TARGS_PREFIX) {
            let (tr, name) = qualified.split_once('#')?;
            let TySyn::Tuple(parts) = &**base else { return None };
            let (owner, args) = parts.split_first()?;
            (owner, args, tr, name)
        } else {
            let (name, tr) = crate::ast_types::split_trait_assoc(name);
            (&**base, &[][..], tr?, name)
        };
        let member = member.trim_start_matches(crate::ast_types::NO_STD_ASSOC);
        let tr = tr.rsplit("::").next().unwrap_or(tr);
        let bounds = self.assoc_bounds.get(&(tr.to_string(), member.to_string()))?;
        let trait_params = self.trait_params.get(tr).map_or(&[][..], Vec::as_slice);
        if args.len() > parameters.len() || trait_args.len() != trait_params.len() {
            return None;
        }
        let alias_edition = self.alias_editions.get(alias).copied().unwrap_or(self.edition);
        let mut values = args.iter().map(|arg| self.resolve_env(arg, caller)).collect::<R<Vec<_>>>().ok()?;
        if values.len() < parameters.len() {
            self.fill_defaults(parameters, self.alias_defaults.get(alias)?, &mut values, alias_edition).ok()?;
        }
        let resolve = |ty| self.resolve_with_edition(ty, &|name| {
            parameters.iter().position(|param| param == name).map(|i| values[i])
        }, alias_edition).ok();
        let params = trait_params.iter().cloned().zip(trait_args.iter().map(resolve))
            .map(|(name, value)| Some((name, value?))).collect::<Option<_>>()?;
        let bindings = TyEnv { self_sid: None, self_ty: Some(resolve(owner)?), params };
        Some((bounds, bindings))
    }

    /// Whether trait sup is tr or one of its supertraits
    fn trait_or_super(&self, tr: &str, sup: &str) -> bool {
        let mut seen = vec![tr.to_string()];
        let mut i = 0;
        while i < seen.len() {
            if seen[i] == sup {
                return true;
            }
            for s in self.trait_supers.get(&seen[i]).into_iter().flatten() {
                let s = s.split('<').next().unwrap_or(s).trim();
                let s = s.rsplit("::").next().unwrap_or(s);
                if !seen.iter().any(|x| x == s) {
                    seen.push(s.to_string());
                }
            }
            i += 1;
        }
        false
    }

    /// The type a trait object binds its associated type name to (`dyn Y<F = u8>`'s F), of its trait's or a
    /// supertrait's; with tr, only when tr is the object's trait or one of its supertraits (an impl of another trait
    /// for the object, `impl Other for dyn Obj<A = u8> { type A = u16; }`, gives that trait's A)
    fn dyn_binding(&self, t: Ty, tr: Option<&str>, name: &str) -> Option<Ty> {
        let Ty::Dyn(s) = t else { return None };
        if !s.contains('=') {
            return None;
        }
        let (dtr, parts) = self.dyn_parts(s)?;
        if let Some(tr) = tr {
            let tr = tr.split('<').next().unwrap_or(tr).trim();
            if !self.trait_or_super(&dtr, tr.rsplit("::").next().unwrap_or(tr)) {
                return None;
            }
        }
        parts.into_iter().find(|(n, _)| n.as_deref() == Some(name)).map(|(_, v)| v)
    }

    /// A trait object's bindings against the bounds with bindings its trait declares on them: `dyn Obj<U = i32, V =
    /// i64>` with `trait Obj { type U: Is<T = Self::V>; }` asks `<i32 as Is>::T == i64`, what proving `dyn Obj<..>:
    /// Obj` at a call takes (E0271, traits/associated_type_bound/check-trait-object-bounds-5.rs). The first binding
    /// that does not normalize to the type the object gives, with that type
    pub fn dyn_assoc_binding_mismatch(&self, t: Ty, tr: &str) -> Option<(String, Ty, Ty)> {
        let Ty::Dyn(s) = t else { return None };
        if !s.contains('=') || (self.assoc_bounds.is_empty() && self.trait_super_binds.is_empty()) {
            return None;
        }
        let (dtr, parts) = self.dyn_parts(s)?;
        if dtr != tr.split('<').next().unwrap_or(tr).trim() {
            return None;
        }
        // (a projection either side that did not normalize is not known to differ)
        let known = |m: &(String, Ty, Ty)| !self.mentions_assoc(m.1) && !self.mentions_assoc(m.2);
        for (name, v) in parts.iter().filter_map(|(n, v)| Some((n.as_deref()?, *v))) {
            let Some(bs) = self.assoc_bounds_of(&dtr, name) else { continue };
            for b in bs.iter().filter(|b| b.contains('=')) {
                if let Some(m) = self.binding_mismatch(v, &self_qualified_plain(b), &["Self"], &[t]).filter(known) {
                    return Some(m);
                }
            }
        }
        // (and the bindings of its trait's supertraits: `trait Trait: SuperTrait<A = <Self as SuperTrait>::B>` asks
        // `<dyn Trait<A = A, B = B> as SuperTrait>::A == B` (traits/object/enforce-supertrait-projection.rs))
        if let Some((tps, sups)) = self.trait_super_binds.get(&dtr) {
            if tps.is_empty() {
                for sup in sups {
                    let sup = self_qualified_plain(sup);
                    if let Some(m) = self.binding_mismatch(t, &sup, &["Self"], &[t]).filter(known) {
                        return Some(m);
                    }
                }
            }
        }
        None
    }

    /// `Y = str, Z = S` (the arguments of `dyn Tr<..>`): each binding's type meets the bounds the trait declares
    /// for it (types other than a primitive, `str` or a struct name are not checked)
    fn dyn_bindings_ok(&self, tr: &str, args: &str) -> bool {
        if self.assoc_bounds.is_empty() {
            return true;
        }
        args.split(',').all(|a| {
            let Some((n, t)) = a.split_once('=') else { return true };
            let (n, t) = (n.trim(), t.trim());
            let Some(bs) = self.assoc_bounds_of(tr, n) else { return true };
            let ty = match Ty::prim(t) {
                Some(p) => p,
                None if t == "str" => Ty::Str,
                None => match self.struct_index.get(t) {
                    Some(&sid) => Ty::Struct(sid),
                    None => return true,
                },
            };
            // (not its lifetime bounds, `'static` / `'0`: of no type written here)
            bs.iter().filter(|b| !b.starts_with('\'')).all(|b| self.implements(ty, b))
        })
    }

    /// UnwindSafe (refs: RefUnwindSafe) as std has them: `&mut T` is not UnwindSafe; `&T`, raw pointers, Rc and Arc
    /// are when T is RefUnwindSafe; interior mutability (UnsafeCell, Cell, RefCell, OnceCell, LazyCell) is not
    /// RefUnwindSafe, but Mutex, RwLock and the atomics are; AssertUnwindSafe is both; a user's impl counts
    fn unwind_safe(&self, t: Ty, refs: bool, d: u32) -> bool {
        if d > 12 {
            return true;
        }
        match t {
            Ty::Ref(true, i) => refs && self.unwind_safe(*i, true, d + 1),
            Ty::Ref(false, i) | Ty::Ptr(_, i) => self.unwind_safe(*i, true, d + 1),
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.unwind_safe(*i, refs, d + 1),
            Ty::Struct(sid) => {
                let b = self.base_of(sid);
                let name = self.structs[b as usize].name.as_str();
                if self.impls.contains(&(b, if refs { "RefUnwindSafe" } else { "UnwindSafe" }.to_string())) {
                    return true;
                }
                let sd = &self.structs[sid as usize];
                let arg = |k: usize, r: bool| sd.args.get(k).is_none_or(|&a| self.unwind_safe(a, r, d + 1));
                match name {
                    "AssertUnwindSafe" => return true,
                    // (std's locks and their writing guards are both whatever they hold: a panic poisons them. A read
                    // guard does not poison: it is as its contents are RefUnwindSafe)
                    "Mutex" | "RwLock" | "MutexGuard" | "RwLockWriteGuard" => return true,
                    "RwLockReadGuard" => return arg(0, true),
                    n if n.starts_with("Atomic") => return true,
                    "UnsafeCell" | "Cell" | "RefCell" | "OnceCell" | "LazyCell" => return !refs && arg(0, false),
                    "Rc" | "Arc" | "__RcWeak" | "__ArcWeak" => return arg(0, true),
                    _ => {}
                }
                let prelude = self.struct_item.get(b as usize).is_some_and(|&i| i >= self.prelude_from);
                if prelude {
                    return sd.args.iter().all(|&a| self.unwind_safe(a, refs, d + 1));
                }
                sd.fields.iter().all(|f| self.unwind_safe(f.1, refs, d + 1))
                    && sd.variants.iter().all(|v| v.fields.iter().all(|f| self.unwind_safe(f.1, refs, d + 1)))
            }
            _ => true,
        }
    }

    fn auto_trait(&self, t: Ty, sync: bool, d: u32) -> bool {
        if d > 12 {
            return true;
        }
        match t {
            Ty::Ptr(..) => false,
            // (a trait object has an auto trait it is written with (`dyn Tr + Send`), or one its trait has as a
            // supertrait: it may hold any type of its trait, one without it too)
            Ty::Dyn(d) => {
                let (core, send, sync_) = crate::types::dyn_autos(d);
                (if sync { sync_ } else { send }) || self.tdb.gives_auto(self, core, if sync { "Sync" } else { "Send" }) == Some(true)
            }
            // (`&T` is Send and Sync when T is Sync; `&mut T` is Send when T is Send, Sync when T is Sync)
            Ty::Ref(m, i) => self.auto_trait(*i, sync || !m, d + 1),
            Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.auto_trait(*i, sync, d + 1),
            Ty::Struct(sid) => {
                let b = self.base_of(sid);
                let name = self.structs[b as usize].name.as_str();
                // (a user's `unsafe impl Send for T`)
                if self.impls.contains(&(b, if sync { "Sync" } else { "Send" }.to_string())) {
                    return true;
                }
                // (the prelude's, not a program's own type of the name)
                let ours = self.struct_item.get(b as usize).is_some_and(|&i| i >= self.prelude_from);
                // (as acg's auto_trait_fails: a lock's guard is not Send, a RefCell's guards neither Send nor Sync, a
                // Mutex is Sync when T is Send, an Arc or RwLock when T is Send and Sync)
                let args = &self.structs[sid as usize].args;
                match name {
                    // (std's atomics, AtomicPtr<T> too, are Send and Sync whatever they point to)
                    n if ours && n.starts_with("Atomic") => return true,
                    "Rc" | "__RcWeak" | "Ref" | "RefMut" if ours => return false,
                    "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "StdoutLock" | "StderrLock" if !sync && ours => return false,
                    "Cell" | "RefCell" | "LazyCell" | "OnceCell" | "UnsafeCell" | "__Rcvr__" if sync && ours => return false,
                    "Mutex" if sync && ours => return args.iter().all(|&a| self.auto_trait(a, false, d + 1)),
                    "Arc" | "__ArcWeak" | "RwLock" | "OnceLock" if ours && (sync || matches!(name, "Arc" | "__ArcWeak")) => {
                        return args.iter().all(|&a| self.auto_trait(a, false, d + 1) && self.auto_trait(a, true, d + 1));
                    }
                    // (the prelude's own types hold raw pointers: what they hold decides)
                    _ => {}
                }
                let sd = &self.structs[sid as usize];
                let prelude = self.struct_item.get(b as usize).is_some_and(|&i| i >= self.prelude_from);
                if prelude {
                    // (an iterator that holds only its closure, its item type an argument for the inference alone: as
                    // std's `RepeatWith<F>` / `FromFn<F>`, the closure decides)
                    let skip = usize::from(matches!(name, "__IterRepeatWith" | "__IterFromFn"));
                    return sd.args.iter().skip(skip).all(|&a| self.auto_trait(a, sync, d + 1));
                }
                // (a closure's capture held by reference is a raw pointer: the reference it stands for. Sync needs
                // `T: Sync` (as `&T` and `&mut T`); Send needs `T: Send` of a `&mut T`, and of one that may be either
                // kind `T: Sync` (`&T`) too)
                sd.fields.iter().enumerate().all(|(i, f)| match (f.1, self.ref_capture(sid, i)) {
                    (Ty::Ptr(_, inner), Some(true)) => self.auto_trait(*inner, sync, d + 1),
                    (Ty::Ptr(_, inner), Some(false)) => self.auto_trait(*inner, true, d + 1) && (sync || self.auto_trait(*inner, false, d + 1)),
                    _ => self.auto_trait(f.1, sync, d + 1),
                }) && sd.variants.iter().all(|v| v.fields.iter().all(|f| self.auto_trait(f.1, sync, d + 1)))
            }
            _ => true,
        }
    }

    #[cold]
    #[inline(never)]
    fn add_alias_defaults(&mut self, n: &str, ds: &[Option<TySyn>]) {
        self.alias_defaults.insert(n.to_string(), ds.to_vec());
    }

    /// Resolve a primitive type before layouts and the full type resolver are available.
    /// Follow just the alias body and the arguments it actually uses. An explicit argument
    /// keeps its caller's bindings. A default can see the earlier parameters of its alias.
    fn early_prim_ty<'a>(&'a self, mut ty: &'a TySyn) -> Option<Ty> {
        struct Binding<'a> {
            name: &'a str,
            value: &'a TySyn,
            value_scope: Option<usize>,
            parent: Option<usize>,
        }

        let mut bindings: Vec<Binding<'a>> = Vec::new();
        let mut scope: Option<usize> = None;
        for _ in 0..16 {
            'resolve_param: while let TySyn::Named(name) = ty {
                let mut current = scope;
                while let Some(i) = current {
                    let binding = &bindings[i];
                    if binding.name == name {
                        ty = binding.value;
                        scope = binding.value_scope;
                        continue 'resolve_param;
                    }
                    current = binding.parent;
                }
                break;
            }
            let (name, args) = match ty {
                TySyn::Prim(p) => return Some(*p),
                TySyn::Named(n) => (n, &[][..]),
                TySyn::App(n, args) => (n, args.as_slice()),
                _ => return None,
            };
            let (params, body) = self.aliases.get(name)?;
            if args.len() > params.len() { return None; }
            let caller = scope;
            scope = None;
            for (i, param) in params.iter().enumerate() {
                let (value, value_scope) = match args.get(i) {
                    Some(arg) => (arg, caller),
                    None => (self.alias_defaults.get(name)?.get(i)?.as_ref()?, scope),
                };
                bindings.push(Binding { name: param, value, value_scope, parent: scope });
                scope = Some(bindings.len() - 1);
            }
            ty = body;
        }
        None
    }

    /// Resolve omitted arguments in declaration order. A default can refer to an earlier
    /// parameter through its resolved argument. Other names come from the declaration's scope.
    #[cold]
    #[inline(never)]
    fn fill_defaults(&self, params: &[String], defaults: &[Option<TySyn>], vals: &mut Vec<Ty>, edition: u16) -> R<()> {
        self.fill_defaults_with_self(params, defaults, vals, edition, None)
    }

    fn fill_defaults_with_self(&self, params: &[String], defaults: &[Option<TySyn>], vals: &mut Vec<Ty>, edition: u16, self_ty: Option<Ty>) -> R<()> {
        for d in &defaults[vals.len()..] {
            let d = d.as_ref().ok_or("generic parameter without a default")?;
            let earlier = &params[..vals.len()];
            let v = self.resolve_with_edition(d, &|name| {
                if name == "Self" { self_ty } else { earlier.iter().position(|p| p == name).map(|i| vals[i]) }
            }, edition)?;
            vals.push(v);
        }
        Ok(())
    }

    pub fn fill_trait_type_defaults(&self, trait_name: &str, self_ty: Ty, args: &mut Vec<Ty>) -> R<()> {
        if let Some((edition, defaults)) = self.trait_type_defaults.get(trait_name)
            && args.len() < defaults.len()
        {
            self.fill_defaults_with_self(&self.trait_params[trait_name], defaults, args, *edition, Some(self_ty))?;
        }
        Ok(())
    }

    /// Whether alias n's type parameters from the k-th on all have defaults (a use may give only the first k)
    pub fn alias_fills(&self, n: &str, k: usize) -> bool {
        self.alias_defaults.get(n).is_some_and(|ds| k < ds.len() && ds[k..].iter().all(Option::is_some))
    }

    /// The first invalid named or overflowing const default, at its declaration.
    #[cold]
    #[inline(never)]
    fn const_default_errs(&self, items: &[SrcItem], sums: &[Summary], user: usize) -> R<()> {
        for (item, summary) in items.iter().zip(sums).take(user) {
            if summary.adt_defaults.is_empty() {
                continue;
            }
            let trait_parameters = summary.trait_decl.as_ref().map(|_| {
                summary.trait_generics.iter().filter(|(name, _)| !name.starts_with('#'))
                    .map(|(name, _)| name.clone()).collect::<Vec<_>>()
            });
            let parameters = trait_parameters.as_ref().unwrap_or_else(|| {
                summary.aliases.first().map_or(&summary.adt_generics, |(_, generics, _)| generics)
            });
            let bounds = if trait_parameters.is_some() { &summary.trait_generics } else { &summary.adt_bounds };
            for (index, default) in summary.adt_defaults.iter().enumerate() {
                let Some(default @ (TySyn::Array(_, ArrLen::Const(text)) | TySyn::ConstExpr(text))) = default else { continue };
                let declared = parameters.get(index).and_then(|parameter| {
                    bounds.iter().find(|(name, _)| name == parameter).and_then(|(_, bounds)| {
                        declared_const_param(bounds)
                    })
                });
                if let Some(declared) = declared {
                    self.check_named_const_argument(default, declared, &|name| {
                        parameters.iter().take(index).any(|earlier| earlier == name)
                    }).map_err(|message| format!("{}:1: {message}", item.line))?;
                }
                if !text.bytes().any(|b| matches!(b, b'+' | b'-' | b'*' | b'/' | b'%' | b'<' | b'>' | b'(' | b'&' | b'|' | b'^' | b'!')) {
                    continue;
                }
                let ty = declared.and_then(|name| self.const_decl_ty(name)).unwrap_or(Ty::Usize);
                let Ok(expression) = crate::parse::parse_expr(text) else { continue };
                if let Err(message) = self.eval_const_as(&expression, ty)
                    && message.ends_with("(E0080)")
                {
                    return Err(format!("{}:1: {message}", item.line));
                }
            }
        }
        Ok(())
    }

    /// Whether struct n is generic with defaults, so that written with no arguments it is a type only through them:
    /// an expression's path leaves its arguments to inference, as rustc does (`Buf::default()` of `struct Buf<const N:
    /// usize = 3>` may be a `Buf<5>`), while a type's place takes the defaults
    pub fn bare_by_defaults(&self, n: &str) -> bool {
        self.struct_index.get(n).is_some_and(|id| self.struct_defaults.contains_key(id) && !self.structs[*id as usize].generics.is_empty())
    }

    /// The evaluator's definition for a free or associated const function at this path.
    pub fn const_fn_name<'a>(&'a self, p: &'a crate::parse::Path) -> Option<&'a str> {
        let [first, rest @ ..] = p.segs.as_slice() else { return None };
        if rest.is_empty() {
            return self.const_fns.contains_key(first.name.as_str()).then_some(first.name.as_str());
        }
        if !self.const_fn_specializations.is_empty()
            && let [.., owner, method] = p.segs.as_slice()
            && (p.segs.len() == 2 || self.strip_mods_p(&PPath::of(p)).is_some_and(|path| path.segs.len() == 2))
            && let Some(group) = self.const_fn_specializations.get(&format!("{}::{}", owner.name, method.name))
        {
            if !method.args.is_empty() {
                return None;
            }
            if owner.args.is_empty() {
                return (group.inherent_definitions == 1).then(|| group.functions[0].1.as_str());
            }
            let written = crate::parse::Ty::Path(None, crate::parse::Path {
                segs: vec![owner.clone()], global: false, pos: p.pos, call_origin: None,
            });
            let written = crate::ast_types::tysyn(&written, None).ok()?;
            let resolved = self.resolve(&written).ok();
            let mut matches = group.functions.iter().filter(|(owner, _)| {
                *owner == written || resolved.is_some_and(|ty| self.resolve(owner) == Ok(ty))
            });
            let (_, name) = matches.next()?;
            return matches.next().is_none().then_some(name.as_str());
        }
        let Some(id) = self.fn_by_p(&PPath::of(p), None) else {
            // Const parameters can need the body before method signatures have been registered.
            let [last] = rest else { return None };
            if p.global || !first.args.is_empty() || !last.args.is_empty() {
                return None;
            }
            let key = format!("{}::{}", first.name, last.name);
            let (name, (params, _)) = self.const_fns.get_key_value(&key)?;
            return (params.first().is_none_or(|parameter| parameter != "self")).then_some(name);
        };
        let name = self.names[id as usize].as_str();
        let user = self.item_of[id as usize].is_some_and(|item| item < self.prelude_from);
        let signature = &self.sigs[id as usize];
        let value_receiver = signature.self_ty.is_some_and(|owner| signature.params.first() == Some(&owner));
        (user && (!signature.has_self || value_receiver) && self.const_fns.contains_key(name)).then_some(name)
    }

    /// x meets the bounds bs (T's of an impl for `&T`): a trait with an impl for references to a type parameter, of
    /// which Program::evaluate's blanket answer holds any type, by that impl's bounds for a reference (`&&S: Name` of
    /// `S: Name`) and by x's own impls otherwise; any other bound as evaluate answers it
    pub fn ref_bounds_hold(&self, x: Ty, bs: &[String], depth: u32) -> bool {
        // (T is Sized unless the impl says `?Sized`: `impl<T: Sz> Sz for &T` is not for `&str`)
        if matches!(x, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) && !bs.iter().any(|b| b.trim() == "?Sized") {
            return false;
        }
        bs.iter().all(|b| {
            let b = b.trim();
            if b.starts_with('?') || b.starts_with('\'') || b.starts_with("for<") || b.contains('(') {
                return true;
            }
            let n = b.split('<').next().unwrap_or(b).trim();
            let n = n.rsplit("::").next().unwrap_or(n);
            match self.ref_impls_of.get(n) {
                None => self.implements(x, n),
                Some(_) if depth > 8 => true,
                Some(impls) => match x {
                    Ty::Ref(m, y) if impls.iter().any(|i| i.0 == m) => impls.iter().any(|i| i.0 == m && self.ref_bounds_hold(*y, &i.1, depth + 1)),
                    _ => self.implements_concrete(x, n) || self.has_impl_fns(x, n, depth + 1),
                },
            }
        })
    }

    /// The fn c runs for Self = the reference st (`&X` of an impl for `&T`, `&mut X` of one for `&mut T`) when c's
    /// bounds of T hold of X: the impl's method, or the trait's default it leaves out
    pub fn ref_impl_fn(&self, cs: &[&RefImplFn], method: &str, st: Ty) -> Option<u32> {
        let Ty::Ref(ms, x) = st else { return None };
        // (a blanket impl's method: Self is the reference itself, when it meets the impl's bounds)
        let c = cs.iter().find(|c| if c.blanket { self.ref_bounds_hold(st, &c.bounds, 0) } else { c.mutable == ms && self.ref_bounds_hold(*x, &c.bounds, 0) })?;
        c.f.or_else(|| {
            self.traits.get(&c.tr)?.iter().copied().find(|&d| self.sigs[d as usize].has_body && self.names[d as usize].rsplit("::").next() == Some(method))
        })
    }


    /// ref_impl_walk of a receiver that is a type parameter P (an index of gens) under k ≥ 1 references, none of whose
    /// bounds names the trait: P has no impl of it, so an impl for references applies where Self is a reference to P
    /// or more, as rustc's probe finds it (`x.m()` of `x: &T` with `impl<'a, T> Tr for &'a T`: Self = &T by the
    /// autoref), where P's bounds give the impl's on its T. rt: the receiver's type in this instance
    #[allow(clippy::too_many_arguments)]
    pub fn ref_impl_walk_unbounded(&self, all: &[RefImplFn], rt: Ty, method: &str, param: usize, k: usize, gens: &[(String, Vec<String>)], named: Option<&str>) -> Option<(u32, usize, Option<bool>)> {
        if k == 0 {
            return None;
        }
        let pb: &[String] = gens.get(param).map(|g| g.1.as_slice()).unwrap_or(&[]);
        // (a bound of P's that is tr or has it as a supertrait)
        let has = |tr: &str| {
            pb.iter().any(|b| {
                let b = b.trim();
                let b = b.split('<').next().unwrap_or(b).trim();
                let mut seen: Vec<&str> = vec![b.rsplit("::").next().unwrap_or(b)];
                let mut i = 0;
                while i < seen.len() && seen.len() < 32 {
                    if seen[i] == tr {
                        return true;
                    }
                    for s in self.trait_supers.get(seen[i]).map(|v| v.as_slice()).unwrap_or(&[]) {
                        let s = s.split('<').next().unwrap_or(s).trim();
                        let s = s.rsplit("::").next().unwrap_or(s);
                        if !seen.contains(&s) {
                            seen.push(s);
                        }
                    }
                    i += 1;
                }
                false
            })
        };
        let cs: Vec<&RefImplFn> = all.iter().filter(|c| !c.blanket && named.is_none_or(|t| t == c.tr)).collect();
        let first = cs.first()?;
        if cs.iter().any(|c| c.tr != first.tr || has(&c.tr)) {
            return None;
        }
        let meets = |c: &RefImplFn| {
            c.bounds.iter().all(|b| {
                let b = b.trim();
                b.starts_with('?') || b == "Sized" || has(b.split('<').next().unwrap_or(b).trim())
            })
        };
        let cs: Vec<&RefImplFn> = cs.into_iter().filter(|c| meets(c)).collect();
        let kind = cs.first()?.recv;
        // (the steps &^k P, .., &P: a `self` method takes Self = the step; a `&self` / `&mut self` one the step's
        // referent where that is a reference to P or more (by value), else the step (by the autoref))
        let (mut cur, mut s) = (rt, 0usize);
        while s < k {
            let Ty::Ref(mc, inner) = cur else { return None };
            if kind == 0 {
                return self.ref_impl_fn(&cs, method, cur).map(|f| (f, s, None));
            }
            let want_mut = kind == 2;
            if mc == want_mut && s + 1 < k {
                if let Some(f) = self.ref_impl_fn(&cs, method, *inner) {
                    return Some((f, s, None));
                }
            }
            if let Some(f) = self.ref_impl_fn(&cs, method, cur) {
                return Some((f, s, Some(want_mut)));
            }
            cur = *inner;
            s += 1;
        }
        None
    }

    /// #144: the walk of rustc's probe steps for `recv.method()` of a receiver of type rt, among the methods all of
    /// impls for references (ref_dispatch): of a type parameter (an index of gens, the generic fn's; one past them an
    /// opaque type, every trait's) under k references, or of a type of its own (param None). (the fn, the derefs, the
    /// autoref taken) where it takes one of them; None where the probe takes another method, the lookup's. named: the
    /// trait a path call named; own: x's own method of the name and how it takes self (Program::ref_own_method)
    #[allow(clippy::too_many_arguments)]
    pub fn ref_impl_walk(&self, all: &[RefImplFn], rt: Ty, method: &str, param: Option<usize>, k: usize, gens: &[(String, Vec<String>)], named: Option<&str>, own: &dyn Fn(Ty) -> Option<u8>) -> Option<(u32, usize, Option<bool>)> {
        let mut k = k;
        // (a value of P: of the traits P's bounds name; a call that named its trait, that one's)
        // (a bound's trait, or one of its supertraits: `<P as Name>::name` of `P: Loud` with `trait Loud: Name`)
        let supers = |b: &str, tr: &str| {
            let mut seen: Vec<&str> = vec![b];
            let mut i = 0;
            while i < seen.len() && seen.len() < 32 {
                if seen[i] == tr {
                    return true;
                }
                for s in self.trait_supers.get(seen[i]).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let s = s.split('<').next().unwrap_or(s).trim();
                    let s = s.rsplit("::").next().unwrap_or(s);
                    if !seen.contains(&s) {
                        seen.push(s);
                    }
                }
                i += 1;
            }
            false
        };
        let bound = |tr: &str| {
            param.is_none_or(|i| i >= gens.len() || gens.get(i).is_some_and(|g| g.1.iter().any(|b| {
                let b = b.trim();
                let b = b.split('<').next().unwrap_or(b).trim();
                supers(b.rsplit("::").next().unwrap_or(b), tr)
            })))
        };
        let named = |tr: &str| named.is_none_or(|t| t == tr);
        let cs: Vec<&RefImplFn> = all.iter().filter(|c| (c.blanket || bound(&c.tr)) && named(&c.tr)).collect();
        // (one trait's: two traits' impls for references with the method are left to the lookup)
        let first = cs.first()?;
        if cs.iter().any(|c| c.tr != first.tr) {
            return None;
        }
        let kind = first.recv;
        if param.is_none() {
            k = 0;
            let mut t = rt;
            while let Ty::Ref(_, i) = t {
                t = *i;
                k += 1;
            }
        }
        let (mut cur, mut depth, mut s) = (rt, k, 0usize);
        // (a str's, a slice's or a number's own method of the name at a step, which comes first there: a `&self` one at
        // a reference to the value or the value, `s.len()` of `s: &str` beside `impl<T: ?Sized> Tr for &T`'s
        // `len(self)`; a `self` one at the value only)
        let builtin = |t: Ty| {
            param.is_none()
                && match t {
                    Ty::Ref(rm, u) => self.builtin_method(*u, method) == Some(Some(rm)),
                    u => self.builtin_method(u, method).is_some(),
                }
        };
        // (`self` by value: Self is the type at the first step, or P's)
        if kind == 0 {
            // (a value's own `&mut self` builtin comes after the `&` autoref, where an impl for `&T` may be taken:
            // `(*s).as_mut_ptr()` of `s: &mut [u8]`)
            let mut_builtin = param.is_none() && !matches!(rt, Ty::Ref(..)) && self.builtin_method(rt, method) == Some(Some(true));
            if builtin(rt) && !mut_builtin {
                return None;
            }
            if param.is_some() && k > 0 {
                return None;
            }
            // (a value of a type of its own, `a.len()` of `a: [i32; 3]`: Self is the value by an autoref (`&a`, then
            // `&mut a`) where no own method of the name comes first, one taking self by value at the value, one taking
            // `&self` at the `&` autoref (`&mut self` at the `&mut` one))
            if let (None, 0) = (param, k) {
                // (only a type whose own methods are known here, a struct's (the program's and the prelude's), an
                // array's, a slice's, a str's, a scalar's: another's (a raw pointer's `is_null(self)`, a Box's, a
                // tuple's) are the lookup's)
                if !(matches!(rt, Ty::Struct(_) | Ty::Array(..) | Ty::Slice(_) | Ty::Str | Ty::Bool | Ty::Char) || rt.is_int() || rt.is_float()) {
                    return None;
                }
                let o = own(rt);
                // (a std prelude trait's method taking self by value, which the value's step takes before the autoref:
                // `x.min(2)` of `x: u32` is Ord's, `x.into()` and `x.try_into()` the blanket impls' of every type,
                // `a.into_iter()` IntoIterator's)
                let std_by_value = match method {
                    "into" | "try_into" => true,
                    "min" | "max" | "clamp" => rt.is_int() || matches!(rt, Ty::Bool | Ty::Char) || self.implements(rt, "Ord"),
                    "into_iter" => matches!(rt, Ty::Array(..)) || self.implements(rt, "IntoIterator") || self.implements(rt, "Iterator"),
                    _ => false,
                };
                if o == Some(0) || std_by_value {
                    return None;
                }
                if o != Some(1) {
                    if let Some(f) = self.ref_impl_fn(&cs, method, Ty::Ref(false, intern(rt))) {
                        return Some((f, 0, Some(false)));
                    }
                }
                if !matches!(o, Some(1 | 2)) && !mut_builtin {
                    if let Some(f) = self.ref_impl_fn(&cs, method, Ty::Ref(true, intern(rt))) {
                        return Some((f, 0, Some(true)));
                    }
                }
                return None;
            }
            // (`(&s).take()`: S's own `take(&self)` comes first)
            if let (None, 1, Ty::Ref(m, x)) = (param, k, rt) {
                if own(*x) == Some(1 + m as u8) {
                    return None;
                }
            }
            return self.ref_impl_fn(&cs, method, rt).map(|f| (f, 0, None));
        }
        let want_mut = kind == 2;
        loop {
            if builtin(cur) {
                return None;
            }
            if depth == 0 {
                // (at P: Self is what P stands for, by the autoref; a type of its own: X's method, the lookup's)
                return if param.is_some() { self.ref_impl_fn(&cs, method, cur).map(|f| (f, s, Some(want_mut))) } else { None };
            }
            let Ty::Ref(mc, inner) = cur else { return None };
            if mc == want_mut {
                // (by value: Self is what cur points to)
                if depth == 1 {
                    if param.is_some() {
                        // (P itself, `n.name()` of `n: &N`: an impl for references when P stands for one)
                        return self.ref_impl_fn(&cs, method, *inner).map(|f| (f, s, None));
                    }
                    // (X's own method, `(&s).name()`; else the impl's for `&X` by the autoref below (#143))
                    if own(*inner).is_some() {
                        return None;
                    }
                } else if let Some(f) = self.ref_impl_fn(&cs, method, *inner) {
                    return Some((f, s, None));
                }
            }
            // (by the autoref: Self is cur, `r.get()` of `r: &mut C` with `impl Counter for &mut T`'s `get(&self)`)
            if let Some(f) = self.ref_impl_fn(&cs, method, cur) {
                return Some((f, s, Some(want_mut)));
            }
            cur = *inner;
            depth -= 1;
            s += 1;
        }
    }


    /// x's (not a reference's) own method named m, which a receiver `&x` reaches before an impl for `&T`: how it takes
    /// self (0 `self`, 1 `&self`, 2 `&mut self`, 3 otherwise)
    pub fn ref_own_method(&self, x: Ty, m: &str) -> Option<u8> {
        let id = match x {
            Ty::Struct(sid) => self.self_method(sid, m).or_else(|| self.self_default_method(sid, m)),
            // (a trait object: its trait's methods and its supertraits', `d.name()` of `d: &dyn Name` is the object's)
            Ty::Dyn(d) => {
                let first = d.split('+').next().unwrap_or(d).trim();
                let first = first.split(['<', '(']).next().unwrap_or(first).trim();
                let mut seen = vec![first.rsplit("::").next().unwrap_or(first).to_string()];
                let mut i = 0;
                let mut found = None;
                while i < seen.len() && seen.len() < 32 && found.is_none() {
                    found = self.traits.get(&seen[i]).and_then(|ds| ds.iter().copied().find(|&d| self.names[d as usize].rsplit("::").next() == Some(m)));
                    for s in self.trait_supers.get(&seen[i]).cloned().unwrap_or_default() {
                        let s = s.split('<').next().unwrap_or(&s).trim().to_string();
                        if !seen.contains(&s) {
                            seen.push(s);
                        }
                    }
                    i += 1;
                }
                found.or_else(|| self.prim_self_method(x, m))
            }
            t => self.prim_self_method(t, m),
        }?;
        Some(self.recv_code(id))
    }

    /// How fn id takes self, as ref_own_method says it (0 `self`, 1 `&self`, 2 `&mut self`, 3 otherwise)
    pub fn recv_code(&self, id: u32) -> u8 {
        let sig = &self.sigs[id as usize];
        match sig.params.first() {
            Some(Ty::Ref(false, _)) => 1,
            Some(Ty::Ref(true, _)) => 2,
            // (self by value, of any type: a struct's, a type parameter's, a number's `impl A for u32 { fn value(self) }`)
            Some(Ty::Struct(_) | Ty::Param(_)) => 0,
            Some(_) if sig.has_self => 0,
            _ => 3,
        }
    }

    /// The default fn m (an associated fn too, `T::phf_hash_slice(xs)` of `T = &u8`) of a trait whose impl for
    /// references to a type parameter (`impl<T: B> Tr for &T`, ref_impls_of) covers the reference t and leaves m out:
    /// the impl's own fns are `T::__ref_m` (#144)
    pub fn ref_impl_default(&self, t: Ty, m: &str) -> Option<u32> {
        let Ty::Ref(rm, x) = t else { return None };
        self.ref_impls_of.iter().find_map(|(tr, impls)| {
            let d = self.traits.get(tr)?.iter().copied().find(|&d| self.sigs[d as usize].has_body && self.names[d as usize].rsplit("::").next() == Some(m))?;
            impls.iter().any(|(im, bs)| *im == rm && self.ref_bounds_hold(*x, bs, 0)).then_some(d)
        })
    }

    /// Whether the impl fn i's Self matches x and the bounds of the impl's parameters hold of what they match there
    /// (`impl<T: Marker> Fi for [T; 3]` is no `[i32; 3]`'s without an `impl Marker for i32`)
    fn self_fits(&self, i: u32, x: Ty, depth: u32) -> bool {
        let sg = &self.sigs[i as usize];
        let mut subs = vec![None; sg.generics.len()];
        sg.self_ty.is_some_and(|t| self.match_ty_exact(t, x, &mut subs))
            && sg.generics.iter().zip(&subs).all(|((_, bs), s)| s.is_none_or(|s| bs.is_empty() || self.ref_bounds_hold(s, bs, depth + 1)))
    }

    /// Whether an impl of trait tr for the type x itself (not a blanket one) has a fn: `impl Tr for [i32; 3]`'s
    /// `__array::m`, which implements_concrete does not see for an array or a slice
    fn has_impl_fns(&self, x: Ty, tr: &str, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        let base = match x {
            Ty::Slice(_) => "__slice".to_string(),
            Ty::Array(..) => "__array".to_string(),
            _ => return false,
        };
        let of_tr = |i: u32| {
            let sg = &self.sigs[i as usize];
            sg.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == tr) && self.self_fits(i, x, depth)
        };
        self.traits.get(tr).into_iter().flatten().any(|&d| {
            let m = self.names[d as usize].rsplit("::").next().unwrap_or("");
            let name = format!("{base}::{m}");
            self.index.get(&name).copied().is_some_and(of_tr) || self.overloads.get(&name).is_some_and(|cs| cs.iter().copied().any(of_tr))
        })
    }

    /// The program's own traits that declare a method m taking self, with how it takes it (Program::user_methods)
    pub fn user_trait_methods(&self, m: &str) -> &[(String, Option<bool>)] {
        let map = self.user_methods.get_or_init(|| {
            let mut out: FxMap<String, Vec<(String, Option<bool>)>> = FxMap::default();
            // (each name's builtin_named once: many traits declare one name)
            let mut named: FxMap<String, bool> = FxMap::default();
            let mut trs: Vec<&String> = self.user_traits.iter().collect();
            trs.sort();
            for tr in trs {
                for &d in self.traits.get(tr).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let sg = &self.sigs[d as usize];
                    if !sg.has_self {
                        continue;
                    }
                    let name = self.names[d as usize].rsplit("::").next().unwrap_or("").to_string();
                    // (a name no primitive has a method of, `r.touch(..)`: no builtin to come first, the lookup's, as
                    // before; so for most programs this is empty)
                    let b = match named.get(&name) {
                        Some(&b) => b,
                        None => {
                            let b = self.builtin_named(&name);
                            named.insert(name.clone(), b);
                            b
                        }
                    };
                    if !b {
                        continue;
                    }
                    // (a generic trait's, `Equivalent<K>`, or a generic method's: its arguments are the lookup's to
                    // find, which the probe leaves it (a None for the name))
                    if sg.generics.len() > 1 {
                        out.insert(name.clone(), vec![(String::new(), None)]);
                        continue;
                    }
                    let kind = match sg.params.first() {
                        Some(Ty::Ref(mt, _)) => Some(*mt),
                        _ => None,
                    };
                    let e = out.entry(name).or_default();
                    if !e.iter().any(|x| x.0 == *tr) {
                        e.push((tr.clone(), kind));
                    }
                }
            }
            out
        });
        if map.is_empty() {
            return &[];
        }
        map.get(m).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// Whether some primitive has a method m of its own (builtin_static) or of the prelude's inherent impls
    fn builtin_named(&self, m: &str) -> bool {
        let u8s = intern(Ty::U8);
        [Ty::I64, Ty::U8, Ty::F64, Ty::Bool, Ty::Char, Ty::Str, Ty::Slice(u8s), Ty::Array(u8s, 1)].into_iter().any(|t| {
            self.builtin_static(t, m).is_some() || {
                let base = match t {
                    Ty::Slice(_) => "__slice".to_string(),
                    Ty::Array(..) => "__array".to_string(),
                    t => self.tn(t),
                };
                self.index.get(&format!("{base}::{m}")).is_some_and(|&i| {
                    let sg = &self.sigs[i as usize];
                    sg.impl_trait.is_none() && sg.trait_of.is_none() && sg.has_self
                })
            }
        })
    }

    /// The fn trait tr runs for `m` with Self = st, when st implements tr: the impl's for st itself (`impl Tr for u8`,
    /// `impl Tr for &str`), one for references to a type parameter (`impl<T: B> Tr for &T`), a blanket impl's
    /// (`impl<T> Tr for T`), or the trait's default the impl leaves out. None when st does not implement tr
    pub fn trait_fn_for(&self, tr: &str, m: &str, st: Ty) -> Option<u32> {
        let of_tr = |i: u32| self.sigs[i as usize].impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == tr);
        let fits = |i: u32| self.self_fits(i, st, 0);
        // (an impl for st itself: its fns are `X::m`, `X::__ref_m` for `&X`, `__slice::m` for `[T]`)
        let (mut pre, mut b) = (String::new(), st);
        while let Ty::Ref(_, i) = b {
            pre.push_str("__ref_");
            b = *i;
        }
        let base = match b {
            Ty::Unit => Some("#tuple0".to_string()),
            Ty::Slice(_) => Some("__slice".to_string()),
            Ty::Array(..) => Some("__array".to_string()),
            Ty::Struct(sid) => Some(self.structs[self.base_of(sid) as usize].name.clone()),
            b if b.is_int() || b.is_float() || matches!(b, Ty::Bool | Ty::Char | Ty::Str) => Some(self.tn(b)),
            _ => None,
        };
        if let Some(base) = base {
            let name = format!("{base}::{pre}{m}");
            let found = self.index.get(&name).copied().filter(|&i| of_tr(i) && fits(i)).or_else(|| self.overloads.get(&name).and_then(|cs| cs.iter().copied().find(|&c| of_tr(c) && fits(c))));
            if found.is_some() {
                return found;
            }
        }
        // (an impl for references to a type parameter, mizchi/zust#340's)
        if matches!(st, Ty::Ref(..)) {
            if let Some(all) = self.ref_dispatch.get(m) {
                let cs: Vec<&RefImplFn> = all.iter().filter(|c| c.tr == tr && !c.blanket).collect();
                if let Some(f) = self.ref_impl_fn(&cs, m, st) {
                    return Some(f);
                }
            }
        }
        // (a blanket impl, `impl<T: B> Tr for T`, whose bounds hold of st; T is Sized unless `?Sized`)
        // (ref_bounds_hold: a bound by a trait implemented for references, `impl<T: Marker> Fi for &T`, holds of `&X`
        // only when its own bounds hold of X)
        let blanket_holds = || {
            let Some(bounds) = self.blanket_bounds.get(tr) else { return false };
            let all: Vec<String> = bounds.iter().flatten().cloned().collect();
            self.ref_bounds_hold(st, &all, 0)
        };
        if let Some(cands) = self.fns_named(m) {
            for &c in cands {
                let sg = &self.sigs[c as usize];
                if matches!(sg.self_ty, Some(Ty::Param(_))) && of_tr(c) && blanket_holds() {
                    return Some(c);
                }
            }
        }
        // (the trait's default, of an impl that leaves m out: one for st, or a blanket one that holds of st)
        let d = self.traits.get(tr)?.iter().copied().find(|&d| self.sigs[d as usize].has_body && self.names[d as usize].rsplit("::").next() == Some(m))?;
        (self.implements_concrete(st, tr) || blanket_holds()).then_some(d)
    }

    pub fn boxed_dyn_iterator_method(&self, ty: Ty, method: &str) -> Option<u32> {
        if !matches!(ty, Ty::Box(Ty::Dyn(_))) {
            return None;
        }
        let id = self.trait_fn_for("Iterator", method, ty)?;
        let sig = &self.sigs[id as usize];
        // These adapters run the default body with the sized box as `Self`.
        (sig.trait_of.as_deref() == Some("Iterator")
            && sig.has_self
            && (sig.params.first() == Some(&Ty::Param(0))
                || matches!(sig.params.first(), Some(Ty::Ref(true, Ty::Param(0)))) && !self.dyn_method_has_slot(id))
            && self.item_of.get(id as usize).copied().flatten().is_some_and(|item| item >= self.prelude_from))
            .then_some(id)
    }

    /// Whether a std prelude trait's method m takes a receiver of type r as it is (Clone's `clone(&self)` at `&X` of
    /// a Clone X, ToString's `to_string(&self)`, Into's `into(self)` at any value, Ord's `min(self, ..)`, PartialEq's
    /// `eq(&self, ..)`): which rustc's probe takes at that try, as it would a method of the program's trait
    fn std_trait_at(&self, r: Ty, m: &str) -> bool {
        let scalar = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char);
        fn display(p: &Program, t: Ty) -> bool {
            match t {
                Ty::Ref(_, i) => display(p, *i),
                Ty::Str | Ty::Bool | Ty::Char => true,
                t if t.is_int() || t.is_float() => true,
                Ty::Struct(_) => p.implements(t, "Display"),
                _ => false,
            }
        }
        let shared = |f: &dyn Fn(Ty) -> bool| matches!(r, Ty::Ref(false, x) if f(*x));
        match m {
            "into" | "try_into" => true,
            "clone" => shared(&|x| scalar(x) || matches!(x, Ty::Ref(false, _) | Ty::Array(..)) || (matches!(x, Ty::Struct(_)) && self.implements(x, "Clone"))),
            "to_owned" => shared(&|x| scalar(x) || matches!(x, Ty::Ref(false, _) | Ty::Array(..) | Ty::Str | Ty::Slice(_)) || (matches!(x, Ty::Struct(_)) && self.implements(x, "Clone"))),
            "to_string" => shared(&|x| display(self, x)),
            "min" | "max" | "clamp" => r.is_int() || matches!(r, Ty::Bool | Ty::Char) || matches!(r, Ty::Ref(false, x) if x.is_int() || matches!(*x, Ty::Bool | Ty::Char | Ty::Str)),
            "eq" | "ne" | "cmp" | "partial_cmp" | "lt" | "le" | "gt" | "ge" | "hash" => shared(&|x| scalar(x) || matches!(x, Ty::Str | Ty::Slice(_) | Ty::Array(..) | Ty::Ref(..))),
            _ => false,
        }
    }

    /// #360: rustc's probe for `recv.m(..)` of a receiver of type rt whose type under its references is a number's,
    /// a char's, a bool's, a str's, a slice's or an array's, when the program's own traits declare an m (in the
    /// program's own code, where they are in scope). It walks the receiver's steps (rt, then what each reference points
    /// to), and at each the tries by value, by `&` and by `&mut`: at a try, the type's own method of the name that
    /// takes that receiver (Program::builtin_method) comes first, then a std prelude trait's (std_trait_at: left to
    /// the lookup, None) or the program's trait's whose Self the try makes and implements it. None where the walk does
    /// not decide (no trait of the program's declares m, another receiver type, two of the program's traits at one try,
    /// which rustc rejects)
    pub fn prim_probe(&self, rt: Ty, m: &str, named: Option<&str>) -> Option<PrimPick> {
        // (the receiver's type first: most calls are of other types, which need no lookup of m)
        let mut base = rt;
        while let Ty::Ref(_, i) = base {
            base = *i;
        }
        if !(base.is_int() || base.is_float() || matches!(base, Ty::Bool | Ty::Char | Ty::Str | Ty::Slice(_) | Ty::Array(..))) {
            return None;
        }
        let traits = self.user_trait_methods(m);
        if traits.is_empty() || traits.iter().any(|t| t.0.is_empty()) {
            return None;
        }
        let key = (rt, named.map(str::to_string));
        if let Some(p) = self.prim_picks.0.lock().ok().and_then(|c| c.get(m).and_then(|c| c.get(&key)).copied()) {
            return p;
        }
        let p = self.prim_probe_walk(rt, m, named, traits);
        if let Ok(mut c) = self.prim_picks.0.lock() {
            c.entry(m.to_string()).or_default().insert(key, p);
        }
        p
    }

    fn prim_probe_walk(&self, rt: Ty, m: &str, named: Option<&str>, traits: &[(String, Option<bool>)]) -> Option<PrimPick> {
        // (a call that names its trait, `Co::count_ones(r)`, is that trait's only, and its argument is the receiver as
        // it is, Self what a `&self` / `&mut self` points to, or a `&mut U` reborrowed for a `&self` (Self = U): no
        // autoref, nor the type's own method before it)
        if let Some(n) = named {
            let (tr, kind) = traits.iter().find(|t| t.0 == n)?;
            // (a `&mut self` method: the lookup's, as before (its two-phase borrow of the receiver is the ordinary
            // lowering's, which a call this probe lowers would not have))
            if *kind == Some(true) {
                return None;
            }
            let (st, derefs, adj) = match (kind, rt) {
                (None, r) => (r, 0, None),
                (Some(km), Ty::Ref(mt, x)) if *km == mt => (*x, 0, None),
                (Some(false), Ty::Ref(true, x)) => (*x, 1, Some(false)),
                _ => return None,
            };
            return self.trait_fn_for(tr, m, st).map(|f| PrimPick::Fn(f, derefs, adj));
        }
        let (mut cur, mut steps) = (rt, 0usize);
        loop {
            for adj in [None, Some(false), Some(true)] {
                let r = match adj {
                    None => cur,
                    Some(mt) => Ty::Ref(mt, intern(cur)),
                };
                // (the type's own method whose receiver is r: `U::m(self)` at U, `U::m(&self)` at `&U`)
                let own = match r {
                    Ty::Ref(mt, u) => self.builtin_method(*u, m) == Some(Some(mt)),
                    u => self.builtin_method(u, m) == Some(None),
                };
                if own {
                    return Some(PrimPick::Own);
                }
                // (a std prelude trait's, which the prelude's impls lower: the lookup's, as before)
                if self.std_trait_at(r, m) {
                    return None;
                }
                // (the program's traits whose m takes r: Self is r for `self`, what r points to for `&self` / `&mut self`)
                let mut found = None;
                for (tr, kind) in traits {
                    let st = match (kind, r) {
                        (None, r) => r,
                        (Some(km), Ty::Ref(mt, x)) if *km == mt => *x,
                        _ => continue,
                    };
                    if let Some(f) = self.trait_fn_for(tr, m, st) {
                        // (two of the program's traits at one try, which rustc rejects; or a `&mut self` method, the
                        // lookup's as before, whose receiver's two-phase borrow is the ordinary lowering's)
                        if found.is_some() || *kind == Some(true) {
                            return None;
                        }
                        found = Some(f);
                    }
                }
                if let Some(f) = found {
                    return Some(PrimPick::Fn(f, steps, adj));
                }
            }
            match cur {
                Ty::Ref(_, i) if steps < 16 => {
                    cur = *i;
                    steps += 1;
                }
                // (an array's last step, its unsizing to a slice: the slice's own methods, the lookup's)
                _ => return if matches!(cur, Ty::Array(..)) { Some(PrimPick::Own) } else { None },
            }
        }
    }

    /// A path call to a user trait with a blanket impl must keep its receiver argument intact.
    /// Rewriting it as a method call would let autoderef change the inferred `Self` (#370).
    pub fn has_user_blanket_impl(&self, tr: &str) -> bool {
        self.blanket_bounds.contains_key(tr) && self.tdb.user.contains(tr)
    }

    /// Whether a generic trait tr that declares a method m has impls for one type that differ in the trait's arguments,
    /// `impl Contains<&'a Net> for Net` beside `impl Contains<&'a Addr> for Net`. A path call `Contains::contains(self, x)`
    /// in `fn contains<T>(&self, x: T) where Self: Contains<T>` takes the trait's arguments from the bound, where the
    /// method call `self.contains(x)` would take one of the impls (ipnet).
    pub fn trait_impls_differ_by_args(&self, tr: &str, m: &str) -> bool {
        let Some(imps) = self.impl_targs.get(tr) else { return false };
        let declares = self.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| self.names[d as usize].rsplit("::").next() == Some(m)));
        declares && imps.iter().enumerate().any(|(i, (st, args, _))| imps[..i].iter().any(|(t, a, _)| t == st && a != args))
    }

    /// A dot call could select a builtin with this name before the trait named by the path.
    pub fn trait_method_shares_builtin_name(&self, tr: &str, method: &str) -> bool {
        self.tdb.user.contains(tr) && (crate::ast_infer::is_builtin_scalar_method(method)
            || self.user_trait_methods(method).iter().any(|(name, _)| name == tr))
    }

    /// Whether `Tr::m(&x, ..)` keeps its `&` as the method call's receiver: tr's method m takes `self` by value and
    /// the program has an impl of tr for a reference to a type of its own (`impl Pow<u8> for &Big`, `Big::__ref_pow`),
    /// so Self is the reference, `(&x).m(..)`'s by-value step, not x's (num-bigint's `Pow::pow(&b, 2u8)`)
    pub fn ufcs_keeps_ref(&self, tr: &str, m: &str) -> bool {
        if self.trait_recv_kind(tr, m) != Some(None) {
            return false;
        }
        self.ref_impls.iter().any(|(_, it)| it.split('<').next().unwrap_or(it).trim() == tr)
    }

    /// How trait tr declares its method m to take self (`&self`: Some(Some(false)), `&mut self`: Some(Some(true)),
    /// `self`: Some(None)); None when tr declares no method m taking self
    pub fn trait_recv_kind(&self, tr: &str, m: &str) -> Option<Option<bool>> {
        let d = self.traits.get(tr)?.iter().copied().find(|&d| self.sigs[d as usize].has_self && self.names[d as usize].rsplit("::").next() == Some(m))?;
        Some(match self.sigs[d as usize].params.first()? {
            Ty::Ref(m, _) => Some(*m),
            _ => None,
        })
    }

    /// Whether u, a str, a slice, an array or a number, has a method m of the compiler's own (`"abc".len()`,
    /// `x.is_ascii()`), or an inherent one of the program's prelude, and how it takes self (as trait_recv_kind says
    /// it): `&self` / `&mut self` (Some(Some(mutable))) rustc's probe takes at a reference of that kind to u, by value,
    /// and at u by the autoref; `self` (Some(None)) at u only (`(&x).abs()` of `x: i32` is not i32's `abs(self)` but an
    /// impl's for `&T`, nor `s.as_mut_ptr()` of `s: &[u8]` the slice's `as_mut_ptr(&mut self)`), before an impl's
    /// method of a trait at that step (#144)
    pub fn builtin_method(&self, u: Ty, m: &str) -> Option<Option<bool>> {
        if !matches!(u, Ty::Str | Ty::Slice(_) | Ty::Array(..) | Ty::Bool | Ty::Char) && !u.is_int() && !u.is_float() {
            return None;
        }
        // (the prelude's own inherent method of the type: as its signature takes self)
        if let Some(i) = self.prim_method(u, m).filter(|&i| self.sigs[i as usize].impl_trait.is_none() && self.sigs[i as usize].trait_of.is_none() && self.sigs[i as usize].has_self) {
            return Some(match self.sigs[i as usize].params.first() {
                Some(Ty::Ref(rm, _)) => Some(*rm),
                _ => None,
            });
        }
        self.builtin_static(u, m)
    }

    /// builtin_method's methods of the compiler's own and the prelude's helpers, without the prelude's inherent ones
    fn builtin_static(&self, u: Ty, m: &str) -> Option<Option<bool>> {
        const STR: &[&str] = BUILTIN_STR;
        const SLICE: &[&str] = BUILTIN_SLICE;
        const ARRAY: &[&str] = &["map", "as_slice", "as_mut_slice", "each_ref", "each_mut"];
        const NUM_BY_REF: &[&str] = &["eq_ignore_ascii_case", "to_ascii_uppercase", "to_ascii_lowercase", "make_ascii_uppercase", "make_ascii_lowercase"];
        const NOT_NUM: &[&str] = &["as_bytes", "as_ptr", "is_null", "read_volatile", "write_volatile", "offset", "wrapping_offset", "read_unaligned", "write_unaligned", "try_into"];
        let helper = |pre: &str| self.index.contains_key(&format!("{pre}{m}"));
        // (by reference, `&mut self` for the methods that mutate)
        let by_ref = || Some(Some(MUT_SLICE_METHODS.contains(&m) || m.ends_with("_mut")));
        match u {
            Ty::Str => {
                let name = zust_syntax::prelude::str_method_name(m);
                (STR.contains(&name) || self.index.contains_key(&format!("__exr_str_{name}"))).then(by_ref).flatten()
            }
            // (the ASCII ones are `[u8]`'s only)
            Ty::Slice(e) if (m.contains("ascii") && *e != Ty::U8) => None,
            Ty::Slice(_) => (SLICE.contains(&m) || MUT_SLICE_METHODS.contains(&m) || helper("__exr_slice_")).then(by_ref).flatten(),
            Ty::Array(..) => match m {
                "map" => Some(None),
                _ => ARRAY.contains(&m).then(by_ref).flatten(),
            },
            u if u.is_int() || u.is_float() || matches!(u, Ty::Bool | Ty::Char) => {
                // (each scalar type's own: the ASCII ones a u8's and a char's, `abs` a signed number's, the bit ones
                // an integer's; a char's others the prelude's `__exr_char_` helpers)
                let ascii = m.starts_with("is_ascii") || NUM_BY_REF.contains(&m);
                // (std's own methods of a float, a char, a bool, an integer beyond the compiler's names, all taking
                // self by value but `total_cmp(&self)`)
                const FLOAT: &[&str] = &[
                    "floor", "ceil", "round", "round_ties_even", "trunc", "fract", "abs", "signum", "copysign", "mul_add", "div_euclid", "rem_euclid", "powi",
                    "powf", "sqrt", "exp", "exp2", "ln", "log", "log2", "log10", "cbrt", "hypot", "sin", "cos", "tan", "asin", "acos", "atan", "atan2",
                    "sin_cos", "exp_m1", "ln_1p", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "is_nan", "is_infinite", "is_finite", "is_subnormal",
                    "is_normal", "classify", "is_sign_positive", "is_sign_negative", "next_up", "next_down", "recip", "to_degrees", "to_radians", "max", "min",
                    "maximum", "minimum", "midpoint", "to_bits", "to_le_bytes", "to_be_bytes", "to_ne_bytes", "total_cmp", "clamp", "abs_sub",
                    "to_int_unchecked",
                ];
                const CHAR: &[&str] = &[
                    "is_alphabetic", "is_alphanumeric", "is_numeric", "is_whitespace", "is_lowercase", "is_uppercase", "is_control", "is_digit", "to_digit",
                    "to_lowercase", "to_uppercase", "len_utf8", "len_utf16", "encode_utf8", "encode_utf16", "escape_debug", "escape_default", "escape_unicode",
                ];
                const INT: &[&str] = &[
                    "ilog", "ilog2", "ilog10", "checked_ilog", "checked_ilog2", "checked_ilog10", "midpoint", "reverse_bits", "overflowing_div",
                    "overflowing_rem", "wrapping_div", "wrapping_rem", "saturating_mul", "saturating_div", "checked_next_power_of_two",
                    "checked_next_multiple_of", "checked_isqrt", "checked_div_euclid", "checked_rem_euclid", "wrapping_div_euclid", "wrapping_rem_euclid",
                    "is_multiple_of", "checked_neg",
                    "wrapping_neg", "overflowing_neg", "leading_ones", "trailing_ones", "abs_diff", "isqrt",
                ];
                let known = match u {
                    _ if ascii => matches!(u, Ty::U8 | Ty::Char),
                    Ty::Bool => matches!(m, "then" | "then_some"),
                    Ty::Char => CHAR.contains(&m) || helper("__exr_char_"),
                    u if u.is_float() => FLOAT.contains(&m),
                    u => {
                        let signed_only = matches!(m, "abs" | "signum" | "is_positive" | "is_negative" | "checked_abs" | "wrapping_abs" | "saturating_abs" | "overflowing_abs" | "unsigned_abs" | "saturating_neg" | "cast_unsigned" | "wrapping_add_unsigned" | "wrapping_sub_unsigned");
                        let unsigned_only = matches!(m, "is_multiple_of" | "is_power_of_two" | "next_power_of_two" | "next_multiple_of" | "wrapping_add_signed" | "checked_add_signed" | "saturating_add_signed" | "checked_next_power_of_two" | "cast_signed");
                        (INT.contains(&m) || signed_only || unsigned_only || (crate::ast_infer::is_builtin_scalar_method(m) && !NOT_NUM.contains(&m)))
                            && !(signed_only && !u.signed())
                            && !(unsigned_only && u.signed())
                    }
                };
                known.then(|| (ascii || m == "total_cmp").then(|| m.starts_with("make_ascii")))
            }
            _ => None,
        }
    }

    /// A method of primitive type t (from a trait impl, or else the trait's default method)
    /// prim_method for a method call: of the functions of that name, one that takes self (`impl Foo for isize`
    /// with `fn new() -> bool` and `impl Bar for isize` with `fn new(&self) -> bool`: `1.new()` is Bar's)
    /// Whether name is a method std's `[T]` or `str` has of its own, which a receiver `&[T]` / `&str` (t, through
    /// references) takes before a trait's method of the name: inherent methods come first in rustc's probe, and a
    /// trait impl for `[T]` may call it (`impl It for [T] { fn iter(&self) -> .. { self.iter() } }`)
    /// num_trait_methods, once prelude_from tells the program's own items from the prelude's (the prelude's impls for
    /// numbers are of std's traits)
    pub fn note_num_trait_methods(&mut self) {
        let mut out = FxSet::default();
        let mut inherent = FxSet::default();
        for (i, sig) in self.sigs.iter().enumerate() {
            let own = self.item_of.get(i).copied().flatten().is_some_and(|it| it < self.prelude_from);
            if sig.has_self && sig.impl_trait.is_none() && sig.trait_of.is_none() && matches!(sig.self_ty, Some(Ty::Struct(_))) {
                let name = self.names[i].rsplit("::").next().unwrap_or("");
                inherent.insert(name.split('#').next().unwrap_or(name));
            }
            if let (Some(t), Some(_), true, true) = (sig.self_ty, sig.impl_trait.as_ref(), sig.has_self, own) {
                if t.is_int() || t.is_float() {
                    // (a later overload's name has a `#N` suffix, `u8::checked_mul#1`: the method's name without it)
                    let n = self.names[i].rsplit("::").next().unwrap_or("");
                    let n = n.split('#').next().unwrap_or(n);
                    if crate::ast_infer::is_builtin_scalar_method(n) {
                        out.insert(n.to_string());
                    }
                }
            }
        }
        self.bound_inherent_methods = self.user_traits.iter().filter_map(|tr| self.traits.get(tr)).flatten().filter_map(|&id| {
            let name = self.names[id as usize].rsplit("::").next()?;
            (self.sigs[id as usize].has_self && inherent.contains(name)).then(|| name.to_string())
        }).collect();
        self.num_trait_methods = out;
    }

    /// clone_gen, of the program's own items (src's, as `items` index them)
    pub fn note_clone_gen(&mut self, src: &str, items: &[SrcItem]) {
        let mut out = FxSet::default();
        for (id, sig) in self.sigs.iter().enumerate() {
            if sig.generics.is_empty() || !sig.has_body {
                continue;
            }
            let Some(it) = self.item_of.get(id).copied().flatten().and_then(|ii| items.get(ii as usize)) else { continue };
            // (the item's text, searched as bytes: cheaper than its identifiers one by one)
            if src.get(it.start..it.end).is_some_and(|t| t.contains("clone")) {
                out.insert(id as u32);
            }
        }
        self.clone_gen = out;
    }

    /// Whether the generic types of a body's values are followed (the code generator's gen_ty, inference's gen_vars):
    /// for impls for references (ref_dispatch) and number-named trait methods (num_trait_methods)
    pub fn gen_tracked(&self) -> bool {
        !self.ref_dispatch.is_empty() || !self.num_trait_methods.is_empty() || self.index.contains_key("ManuallyDrop::clone")
    }

    /// Whether a trait among `bounds` (a type parameter's, with their supertraits) declares `const n: Self`, as
    /// `trait H { const ZERO: Self; }` does: `T::ZERO` of a `T: H` is then a value of T. Not a `const N: u32`, nor
    /// another trait's `const N: Self` that the bounds do not name
    pub fn bound_const_is_self(&self, bounds: &[String], n: &str) -> bool {
        let mut trs: Vec<String> = bounds.iter().map(|b| b.split('<').next().unwrap_or(b).trim().to_string()).collect();
        let mut k = 0;
        while k < trs.len() && trs.len() < 32 {
            for sup in self.trait_supers.get(trs[k].as_str()).into_iter().flatten() {
                let sup = sup.split('<').next().unwrap_or(sup).trim().to_string();
                if !trs.contains(&sup) {
                    trs.push(sup);
                }
            }
            k += 1;
        }
        trs.iter().any(|tr| self.self_consts.contains(&format!("{tr}::{n}")))
    }

    /// A constant named directly from the crate root, including a flattened module constant.
    pub fn root_const(&self, p: &crate::parse::Path) -> Option<u32> {
        let [root, item] = p.segs.as_slice() else { return None };
        if p.global || root.name != "crate" || !root.args.is_empty() || root.fn_args.is_some() || !item.args.is_empty() || item.fn_args.is_some() {
            return None;
        }
        self.const_index.get(&item.name).copied().filter(|&i| self.consts[i as usize].stat.is_none())
    }

    /// A constant provided by the prelude at its standard-library path.
    pub fn std_const(&self, p: &crate::parse::Path) -> Option<u32> {
        let [root, sync, atomic, name] = p.segs.as_slice() else { return None };
        if !matches!(root.name.as_str(), "std" | "core") || sync.name != "sync" || atomic.name != "atomic"
            || name.name != "ATOMIC_USIZE_INIT" || !p.segs.iter().all(|seg| seg.args.is_empty() && seg.fn_args.is_none())
        {
            return None;
        }
        self.const_index.get(&name.name).copied().filter(|&i| self.consts[i as usize].item >= self.prelude_from)
    }

    /// The const a module path names (`ffi::MZ_NO_FLUSH`, `crate::ffi::MZ_NO_FLUSH`): its flattened name in
    /// const_index (`ffi__MZ_NO_FLUSH`), a key that ends with it (a module nested in another), or its own name (a
    /// module of the same file). None unless the modules are lowercase names, as a type's path is not
    pub fn module_const(&self, p: &crate::parse::Path) -> Option<String> {
        if let Some(ci) = self.root_const(p) {
            return Some(self.consts[ci as usize].name.clone());
        }
        let segs: Vec<&str> = p.segs.iter().map(|s| s.name.as_str()).skip_while(|s| matches!(*s, "crate" | "self" | "super")).collect();
        if segs.len() < 2 || !segs[..segs.len() - 1].iter().all(|s| s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')) {
            return None;
        }
        // (not a primitive type's constant, `usize::BITS` beside the program's `const BITS`, nor std's
        // (`core::u32::MAX`): those are theirs, not a module's)
        if segs[..segs.len() - 1].iter().any(|s| matches!(*s, "std" | "core" | "alloc") || Ty::prim(s).is_some()) {
            return None;
        }
        let flat = segs.join("__");
        if self.const_index.contains_key(&flat) {
            return Some(flat);
        }
        let tail = format!("__{flat}");
        let mut hits = self.const_index.keys().filter(|k| k.ends_with(&tail));
        if let (Some(k), None) = (hits.next(), hits.next()) {
            return Some(k.clone());
        }
        // (a module of the same file keeps its consts' own names, the modules flattened away: `ffi::C` is `C`)
        let last = segs[segs.len() - 1];
        if self.const_index.contains_key(last) {
            return Some(last.to_string());
        }
        // (or one the module re-exports from a module of its own, `pub use self::miniz_oxide::*` in flate2's ffi: the
        // one const of that name)
        let tail = format!("__{last}");
        let mut hits = self.const_index.keys().filter(|k| k.ends_with(&tail));
        match (hits.next(), hits.next()) {
            (Some(k), None) => Some(k.clone()),
            _ => None,
        }
    }

    pub fn std_inherent(t: Ty, name: &str) -> bool {
        let mut t = t;
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        match t {
            Ty::Slice(_) => matches!(
                name,
                "len" | "is_empty" | "first" | "first_mut" | "last" | "last_mut" | "split_first" | "split_first_mut" | "split_last"
                    | "split_last_mut" | "get" | "get_mut" | "get_unchecked" | "get_unchecked_mut" | "as_ptr" | "as_mut_ptr" | "swap"
                    | "reverse" | "iter" | "iter_mut" | "windows" | "chunks" | "chunks_mut" | "chunks_exact" | "chunks_exact_mut"
                    | "rchunks" | "rchunks_exact" | "rchunks_mut" | "rchunks_exact_mut" | "split_at" | "split_at_mut" | "split_at_checked" | "split_at_mut_checked" | "split_at_unchecked" | "split_at_mut_unchecked" | "split" | "split_mut" | "splitn" | "rsplit" | "contains"
                    | "starts_with" | "ends_with" | "strip_prefix" | "strip_suffix" | "binary_search" | "binary_search_by"
                    | "binary_search_by_key" | "sort" | "sort_by" | "sort_by_key" | "sort_by_cached_key" | "sort_unstable"
                    | "sort_unstable_by" | "sort_unstable_by_key" | "rotate_left" | "rotate_right" | "fill" | "fill_with"
                    | "clone_from_slice" | "copy_from_slice" | "copy_within" | "swap_with_slice" | "to_vec" | "into_vec" | "repeat"
                    | "concat" | "join" | "first_chunk" | "last_chunk" | "split_first_chunk" | "as_chunks" | "as_chunks_mut" | "as_rchunks" | "as_rchunks_mut" | "is_sorted" | "is_sorted_by" | "is_sorted_by_key"
                    | "partition_point" | "is_ascii" | "to_ascii_uppercase" | "to_ascii_lowercase" | "eq_ignore_ascii_case"
            ),
            Ty::Ptr(m, _) => name == "as_ref" || m && name == "as_mut",
            Ty::Str => matches!(
                zust_syntax::prelude::str_method_name(name),
                "len" | "is_empty" | "is_char_boundary" | "as_bytes" | "as_bytes_mut" | "as_ptr" | "get" | "split_at" | "split_at_checked" | "chars" | "char_indices" | "bytes" | "encode_utf16"
                    | "split_whitespace" | "split_ascii_whitespace" | "lines" | "contains" | "starts_with" | "ends_with" | "find"
                    | "rfind" | "split" | "split_inclusive" | "rsplit" | "split_terminator" | "splitn" | "rsplitn" | "split_once"
                    | "rsplit_once" | "matches" | "match_indices" | "trim" | "trim_start" | "trim_end" | "trim_matches"
                    | "trim_start_matches" | "trim_end_matches" | "strip_prefix" | "strip_suffix" | "parse" | "is_ascii"
                    | "eq_ignore_ascii_case" | "replace" | "replacen" | "to_lowercase" | "to_uppercase" | "repeat"
                    | "to_ascii_uppercase" | "to_ascii_lowercase"
            ),
            _ => false,
        }
    }

    /// The names of std_inherent's that `[T]` has as `&mut self` methods: rustc's probe reaches them only with a `&mut`
    /// autoref (or a `&mut [T]` receiver as it is), after a trait's `&self` method of the name for `[T]`
    pub fn mut_self_inherent(t: Ty, name: &str) -> bool {
        let mut t = t;
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        matches!(t, Ty::Slice(_)) && Self::slice_mut_self(name)
    }

    /// Resolve an indexing impl for its concrete receiver and index type. Arrays
    /// prefer their own impl before unsizing to a slice, and boxed slices dereference.
    pub fn index_method(&self, mut base: Ty, key: Ty, method: &str) -> Option<(u32, Ty, Ty)> {
        while let Ty::Ref(_, inner) = base {
            base = *inner;
        }
        let tr = if method == "index_mut" { "IndexMut" } else { "Index" };
        let methods = self.fns_named(method)?;
        let probe = |ty| methods.iter().find_map(|&id| {
            let sig = &self.sigs[id as usize];
            if sig.impl_trait.as_deref() != Some(tr) {
                return None;
            }
            let ([Ty::Ref(_, receiver), index], Ty::Ref(_, output)) = (sig.params.as_slice(), sig.ret) else { return None };
            let mut substs = vec![None; sig.generics.len()];
            if !self.match_ty_exact(**receiver, ty, &mut substs) || !self.match_ty_exact(*index, key, &mut substs) {
                return None;
            }
            if !sig.generics.is_empty() && !self.impl_bounds_hold(id, ty) {
                return None;
            }
            Some((id, ty, self.partial_subst(*output, &substs)))
        });
        probe(base).or_else(|| match base {
            Ty::Array(e, _) => probe(Ty::Slice(e)),
            Ty::Box(t @ Ty::Slice(_)) => probe(*t),
            _ => None,
        })
    }

    /// Whether `[T]` has a `&mut self` method of the name (std_inherent's)
    pub fn slice_mut_self(name: &str) -> bool {
        matches!(
            name,
            "first_mut" | "last_mut" | "split_first_mut" | "split_last_mut" | "get_mut" | "get_unchecked_mut" | "as_mut_ptr" | "swap"
                | "reverse" | "iter_mut" | "as_chunks_mut" | "as_rchunks_mut" | "chunks_mut" | "chunks_exact_mut" | "rchunks_mut" | "rchunks_exact_mut" | "split_at_mut" | "split_at_mut_checked" | "split_at_mut_unchecked" | "split_mut" | "sort" | "sort_by"
                | "sort_by_key" | "sort_by_cached_key" | "sort_unstable" | "sort_unstable_by" | "sort_unstable_by_key"
                | "rotate_left" | "rotate_right" | "fill" | "fill_with" | "clone_from_slice" | "copy_from_slice" | "copy_within"
                | "swap_with_slice"
        )
    }

    /// std_inherent, for a receiver that is a `&mut` reference to t or not: a `&mut self` method of `[T]` comes before a
    /// trait's `&self` method (id) of the name only for a `&mut [T]` receiver
    /// (mut_recv and trait_method are asked only for a `&mut self` method's name)
    pub fn std_inherent_first(&self, t: Ty, name: &str, mut_recv: impl FnOnce() -> bool, trait_method: impl FnOnce() -> Option<u32>) -> bool {
        Self::std_inherent(t, name)
            && (!Self::mut_self_inherent(t, name)
                || mut_recv()
                || !trait_method().is_some_and(|id| matches!(self.sigs[id as usize].params.first(), Some(Ty::Ref(false, _)))))
    }

    pub fn prim_self_method(&self, t: Ty, name: &str) -> Option<u32> {
        // (`impl<T> Fake for T {}`: the trait's methods are methods of every type, numbers too)
        let Some(id) = self.prim_method(t, name) else {
            return self.blanket_method(name).filter(|&i| self.sigs[i as usize].has_self);
        };
        if self.sigs[id as usize].has_self {
            return Some(id);
        }
        if let Some(ids) = self.overloads.get(&self.names[id as usize]) {
            if let Some(&i) = ids.iter().find(|&&i| self.sigs[i as usize].has_self) {
                return Some(i);
            }
        }
        // (the default methods of the traits implemented for t)
        for (pt, tr) in &self.prim_impls {
            if *pt != t {
                continue;
            }
            for &d in self.traits.get(tr).map(|v| v.as_slice()).unwrap_or(&[]) {
                if self.sigs[d as usize].has_body && self.sigs[d as usize].has_self && self.names[d as usize].rsplit("::").next() == Some(name) {
                    return Some(d);
                }
            }
        }
        Some(id)
    }

    #[cold]
    #[inline(never)]
    fn fnptr_default(&self, t: Ty, name: &str) -> Option<u32> {
        let mut found = None;
        for (pt, tr) in &self.fnptr_impls {
            if !pt.map_or_else(|| self.has_kind_impl(t, tr), |pt| pt == t) {
                continue;
            }
            let d = self.traits.get(tr).into_iter().flatten().copied().find(|&d| self.sigs[d as usize].has_body && self.names[d as usize].rsplit("::").next() == Some(name));
            if let Some(d) = d {
                // (two traits' defaults of the name: not this lookup's to choose)
                if found.is_some_and(|f| f != d) {
                    return None;
                }
                found = Some(d);
            }
        }
        found
    }

    pub fn primitive_binary_operator(&self, lhs: Ty, rhs: Ty, op: &str) -> Option<u32> {
        let mut matches = self.primitive_binary_operators.iter().filter(|&&(left, right, oper, _)| {
            left == lhs && right == rhs && oper == op
        });
        let &(_, _, _, id) = matches.next()?;
        matches.next().is_none().then_some(id)
    }

    pub fn prim_method(&self, t: Ty, name: &str) -> Option<u32> {
        // (not a program's own `struct v128`, which is not the vector `tn` names)
        let direct = self.tn(t);
        if let Some(&id) = self.index.get(&format!("{direct}::{name}")).filter(|_| !(matches!(t, Ty::Vec(_)) && self.struct_index.contains_key(&direct))) {
            return Some(id);
        }
        // (a vector type's methods are under the name its impl wrote: `impl Vector for __m128i` has `__m128i::splat`)
        if let Ty::Vec(_) = t {
            // (not a name the program gives a struct of its own: `struct __m128i` is not the vector)
            if let Some(&id) = vector_names(t).iter().filter(|n| !self.struct_index.contains_key(**n)).find_map(|n| self.index.get(&format!("{n}::{name}"))) {
                return Some(id);
            }
        }
        // (the methods of `impl<T: Hash> Hash for [T]` / `for [T; N]` are `__slice::m` / `__array::m`)
        let base = match t {
            Ty::Slice(_) => Some("__slice"),
            Ty::Fn(_) => Some("__fnptr"),
            Ty::Ptr(..) => Some("__ptr"),
            Ty::Never => Some("__never"),
            Ty::Array(..) => Some("__array"),
            Ty::Box(_) => Some("Box"),
            // (`impl Tr for ()`: the methods of `#tuple0`)
            Ty::Unit => Some("#tuple0"),
            _ => None,
        };
        // (`impl<T> Tr for &[T; 3]` / `for &[T]`: also `__array::m` / `__slice::m`, the impl's self type a reference
        // that t fits)
        if let Ty::Ref(_, i @ (Ty::Array(..) | Ty::Slice(_))) = t {
            let g = if matches!(i, Ty::Array(..)) { "__array" } else { "__slice" };
            if let Some(&id) = self.index.get(&format!("{g}::__ref_{name}")).or_else(|| self.index.get(&format!("{g}::{name}"))) {
                let ids: Vec<u32> = self.overloads.get(&self.names[id as usize]).cloned().unwrap_or_else(|| vec![id]);
                let fit = ids.into_iter().find(|&i| match self.sigs[i as usize].self_ty {
                    Some(st @ Ty::Ref(..)) => self.match_ty(st, t, &mut vec![None; self.sigs[i as usize].generics.len()]),
                    _ => false,
                });
                if fit.is_some() {
                    return fit;
                }
            }
        }
        // (`impl dyn Tr { fn m(&self) }`: `__dyn_Tr::m`)
        if let Ty::Dyn(s) = t {
            let p = s.split('+').next().unwrap_or("").trim();
            // (`ObjectTrait < u8 >` as the object's text spaces it: the name alone)
            let p = p.split('<').next().unwrap_or(p).rsplit("::").next().unwrap_or(p).trim();
            let key = format!("__dyn_{p}::{name}");
            if let Some(&id) = self.index.get(&key) {
                // The auto traits are part of the object type and can appear in the method's result.
                return self.overloads.get(&key).and_then(|ids| ids.iter().copied().find(|&id| {
                    let sig = &self.sigs[id as usize];
                    sig.impl_trait.is_none() && matches!(sig.params.first(), Some(Ty::Ref(_, inner) | Ty::Box(inner)) if **inner == t)
                })).or(Some(id));
            }
        }
        if let Some(&id) = base.and_then(|g| self.index.get(&format!("{g}::{name}"))) {
            // (`impl Tr for [u8; 1]`, `.. for [u8; 2]` ..: among impls of one name, the one whose self type fits)
            if let Some(ids) = self.overloads.get(&self.names[id as usize]) {
                let fit = |i: u32| match self.sigs[i as usize].self_ty {
                    Some(st) => {
                        let mut sol = vec![None; self.sigs[i as usize].generics.len()];
                        let fits = if matches!(t, Ty::Box(_)) {
                            self.match_ty_exact(st, t, &mut sol)
                        } else {
                            self.match_ty(st, t, &mut sol)
                        };
                        fits && self.impl_sized_args_fit(i, &sol)
                    }
                    None => false,
                };
                if let Some(&i) = ids.iter().find(|&&i| fit(i)) {
                    return Some(i);
                }
            }
            return Some(id);
        }
        // (a default method of a trait the program implements for the slice or array type: `fill_empty` of
        // `impl TagSliceExt for [MaybeUninit<Tag>]`)
        if matches!(t, Ty::Slice(_) | Ty::Array(..)) {
            for (pt, tr, n) in &self.slice_impl_pats {
                if !self.match_ty(*pt, t, &mut vec![None; *n]) {
                    continue;
                }
                if let Some(&d) = self.traits.get(tr).into_iter().flatten().find(|&&d| self.sigs[d as usize].has_body && self.names[d as usize].rsplit("::").next() == Some(name)) {
                    return Some(d);
                }
            }
        }
        // (a default method of a trait the program implements for a raw pointer, a fn pointer or `!`: `unpack` of
        // `unsafe impl<'a> Unpack<'a> for *mut String` (fnptr_impls; normalize-under-binder/issue-62529-6))
        if matches!(t, Ty::Ptr(..) | Ty::Fn(_) | Ty::Never) && !self.fnptr_impls.is_empty() {
            if let Some(d) = self.fnptr_default(t, name) {
                return Some(d);
            }
        }
        let mut found = None;
        for (pt, tr) in &self.prim_impls {
            if *pt != t {
                continue;
            }
            for &d in self.traits.get(tr).map(|v| v.as_slice()).unwrap_or(&[]) {
                if self.sigs[d as usize].has_body
                    && self.names[d as usize].rsplit("::").next() == Some(name)
                {
                    found = Some(d);
                }
            }
        }
        // (a default method of a trait implemented for slices or arrays, `impl<T> Tr for [T] {}`: when the impl's
        // self type fits t)
        if found.is_none() && matches!(t, Ty::Slice(_) | Ty::Array(..)) {
            for (pt, tr, n, _) in &self.slice_impls {
                if !self.match_ty(*pt, t, &mut vec![None; *n]) {
                    continue;
                }
                if let Some(&d) = self.traits.get(tr).and_then(|v| v.iter().find(|&&d| self.sigs[d as usize].has_body && self.names[d as usize].rsplit("::").next() == Some(name))) {
                    found = Some(d);
                    break;
                }
            }
        }
        found.or_else(|| self.blanket_method(name))
    }

    /// When struct sid has no method named name, the default method of a trait it implements
    pub fn default_method(&self, sid: u32, name: &str) -> Option<u32> {
        let r = self.default_method_inner(sid, name, false);
        // (or else a blanket impl's method)
        r.or_else(|| self.blanket_method(name))
    }

    /// default_method for a method call: one with `self`, as self_method. A trait's default associated function
    /// without it (`fn val() -> i32 { 5 }`) is no method candidate: `w.val()` goes on to what w derefs to
    pub fn self_default_method(&self, sid: u32, name: &str) -> Option<u32> {
        self.default_method_inner(sid, name, true).or_else(|| {
            let preferred = self.blanket_method(name).filter(|&id| self.sigs[id as usize].has_self)?;
            let Some(group) = self.blanket_all.get(name) else { return Some(preferred) };
            let receiver = Ty::Struct(sid);
            let applies = |id: u32| {
                let sig = &self.sigs[id as usize];
                let Some(tr) = sig.trait_of.as_deref().or(sig.impl_trait.as_deref()) else { return false };
                let tr = tr.split('<').next().unwrap_or(tr).trim();
                sig.has_self && self.implements(receiver, tr)
                    && self.trait_supers.get(tr).is_none_or(|bounds| bounds.iter().all(|bound| self.implements(receiver, bound)))
                    && self.impl_bounds_hold(id, receiver)
            };
            if applies(preferred) {
                return Some(preferred);
            }
            let mut applicable = group.iter().copied().filter(|&id| id != preferred && applies(id));
            match (applicable.next(), applicable.next()) {
                (Some(id), None) => Some(id),
                _ => Some(preferred),
            }
        })
    }

    /// self_default_method without the blanket impls' methods: a default method of a trait sid has an impl of
    pub fn impl_default_method(&self, sid: u32, name: &str) -> Option<u32> {
        self.default_method_inner(sid, name, true)
    }

    /// A trait's default constructor through an owner whose generic arguments are inferred.
    pub fn inferred_default_constructor(&self, path: &crate::parse::Path) -> Option<(u32, u32)> {
        let [owner, method] = path.segs.as_slice() else { return None };
        if path.global || !owner.args.is_empty() || !method.args.is_empty() {
            return None;
        }
        let &base = self.struct_index.get(&owner.name)?;
        if self.structs[base as usize].generics.is_empty() {
            return None;
        }
        let mut candidates = self.impls.iter().filter(|(sid, _)| *sid == base)
            .filter_map(|(_, tr)| self.traits.get(tr)).flatten().copied().filter(|&id| {
                let sig = &self.sigs[id as usize];
                sig.has_body && !sig.has_self && sig.ret == Ty::Param(0)
                    && self.names[id as usize].rsplit("::").next() == Some(method.name.as_str())
            });
        let id = candidates.next()?;
        candidates.all(|other| other == id).then_some((base, id))
    }

    fn default_method_inner(&self, sid: u32, name: &str, self_only: bool) -> Option<u32> {
        let sid = self.base_of(sid);
        let mut found = None;
        for (s, tr) in &self.impls {
            if *s != sid {
                continue;
            }
            let Some(decls) = self.traits.get(tr) else {
                continue;
            };
            for &d in decls {
                if self.sigs[d as usize].has_body
                    && (!self_only || self.sigs[d as usize].has_self)
                    && self.names[d as usize].rsplit("::").next() == Some(name)
                {
                    found = Some(d);
                }
            }
        }
        found
    }

    /// resolve_g of a type in a fn's bound, whose `Self` is the fn's impl's self type: `F: FnOnce(&Self, &[u8]) ->
    /// Result<&T>` of a `SliceRead<'a>` method takes a `&SliceRead` (serde_json's parse_str_bytes)
    pub fn resolve_bound_g(&self, t: &TySyn, generics: &[&str], self_ty: Option<Ty>) -> R<Ty> {
        let r = self.resolve_g(t, generics);
        let (Err(_), Some(st)) = (&r, self_ty.filter(|_| generics.len() < 255 && !generics.contains(&"Self"))) else { return r };
        let mut names = generics.to_vec();
        names.push("Self");
        let Ok(with_self) = self.resolve_g(t, &names) else { return r };
        let mut args: Vec<Ty> = (0..generics.len()).map(|i| Ty::Param(i as u8)).collect();
        args.push(st);
        Ok(self.subst(with_self, &args))
    }

    /// TySyn → Ty. Names in generics become type parameters
    pub fn resolve_g(&self, t: &TySyn, generics: &[&str]) -> R<Ty> {
        self.resolve_g_edition(t, generics, self.edition)
    }

    fn resolve_g_edition(&self, t: &TySyn, generics: &[&str], edition: u16) -> R<Ty> {
        self.resolve_with_edition(t, &|n| {
            generics
                .iter()
                .position(|g| *g == n)
                .map(|i| Ty::Param(i as u8))
        }, edition)
    }

    /// Asks names to resolve a name first, then looks up struct names
    fn resolve_with(&self, t: &TySyn, names: &dyn Fn(&str) -> Option<Ty>) -> R<Ty> {
        self.resolve_with_edition(t, names, self.edition)
    }

    fn resolve_with_edition(&self, t: &TySyn, names: &dyn Fn(&str) -> Option<Ty>, edition: u16) -> R<Ty> {
        let r = |t: &TySyn| self.resolve_with_edition(t, names, edition);
        Ok(match t {
            TySyn::Prim(t) => *t,
            TySyn::Ref(m, inner) => Ty::Ref(*m, intern(self.bare_dyn(inner, names, edition).unwrap_or_else(|| r(inner))?)),
            TySyn::Ptr(m, inner) => Ty::Ptr(*m, intern(self.bare_dyn(inner, names, edition).unwrap_or_else(|| r(inner))?)),
            TySyn::Slice(inner) => Ty::Slice(intern(r(inner)?)),
            TySyn::Str => Ty::Str,
            // (its type parameters marked, the types it names as written: see dyn_canon)
            TySyn::Dyn(s) => {
                let explicit = if edition < 2021 { self.explicit_legacy_dyn_bounds(s, names)? } else { None };
                let s = explicit.as_deref().unwrap_or(s);
                Ty::Dyn(intern_str(self.dyn_canon(s, names).as_deref().unwrap_or(s)))
            }
            TySyn::Infer => Ty::Param(HOLE),
            // (`M::S<u8>` of a module M reads as a generic associated type `#gat:S` of `(M, u8)`: when M is no type,
            // it is the type S<u8> as before)
            TySyn::Assoc(b, n) if n.starts_with(crate::ast_types::GAT_PREFIX) && matches!(&**b, TySyn::Tuple(p) if !p.is_empty() && r(&p[0]).is_err()) => {
                let TySyn::Tuple(parts) = &**b else { unreachable!() };
                let name = n[crate::ast_types::GAT_PREFIX.len()..].to_string();
                return r(&TySyn::App(name, parts[1..].to_vec()));
            }
            // (`<S as Trait<usize>>::Assoc`: the impl whose self type and trait arguments match, exactly)
            TySyn::Assoc(b, n) if n.starts_with(crate::ast_types::TARGS_PREFIX) && matches!(&**b, TySyn::Tuple(p) if !p.is_empty()) => {
                let TySyn::Tuple(parts) = &**b else { unreachable!() };
                let rest = &n[crate::ast_types::TARGS_PREFIX.len()..];
                let (tr, name) = rest.split_once('#').unwrap_or(("", rest));
                // (an operator trait's or Deref's, whose impls for std's types are not written out: by the self type
                // and the trait, unless an impl of the program's gives the type by the trait's arguments, `impl<U>
                // Add<U> for UTerm { type Output = U; }` (typenum))
                let std_tr = matches!(tr, "Add" | "Sub" | "Mul" | "Div" | "Rem" | "Neg" | "Not" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr" | "Deref" | "DerefMut");
                let by_trait = || TySyn::Assoc(Box::new(parts[0].clone()), format!("{}{tr}:{name}", crate::ast_types::TRAIT_ASSOC));
                if std_tr && !self.targ_traits.contains(tr) {
                    // (but the impl of the program's that the arguments choose among several for the type, `impl Mul<u8>
                    // for S` beside `impl Mul<S> for S`)
                    if let (Ok(bt), Some(args)) = (r(&parts[0]), parts[1..].iter().map(|a| r(a).ok()).collect::<Option<Vec<Ty>>>()) {
                        if !self.has_param(bt) && !args.iter().any(|&a| self.has_param(a)) {
                            if let Some(t) = self.assoc_of_targs(bt, tr, &args, name) {
                                return Ok(t);
                            }
                        }
                    }
                    return r(&by_trait());
                }
                let bt = r(&parts[0])?;
                // (a const argument zustc cannot evaluate: one value for all the impls whose other arguments match,
                // or an error; never the first impl by self type alone)
                if parts[1..].iter().any(|p| matches!(p, TySyn::Infer)) {
                    let args = parts[1..].iter().map(|p| if matches!(p, TySyn::Infer) { Ok(None) } else { r(p).map(Some) }).collect::<R<Vec<Option<Ty>>>>()?;
                    let nm = name.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(name);
                    let trn = tr.rsplit("::").next().unwrap_or(tr);
                    let mut found: Option<Ty> = None;
                    let mut ambiguous = false;
                    for a in &self.assocs {
                        if a.name != nm || a.trait_name != trn || a.ngat != 0 {
                            continue;
                        }
                        let mut sol = vec![None; a.ngen];
                        // (an impl of the self type whose trait arguments are not resolved (none kept, or fewer than
                        // the trait has: `impl Pick<{ <u8 as K>::N }>`) may be the one: ambiguous)
                        let ta = match &a.trait_args {
                            Some(ta) if ta.len() == args.len() => ta,
                            _ => {
                                ambiguous |= crate::traits::mtch(self, a.self_ty, bt, &mut sol, false, 0);
                                continue;
                            }
                        };
                        if !crate::traits::mtch(self, a.self_ty, bt, &mut sol, false, 0)
                            || !ta.iter().zip(&args).all(|(&p, x)| x.is_none_or(|x| crate::traits::mtch(self, p, x, &mut sol, false, 0)))
                        {
                            continue;
                        }
                        let Some(full) = sol.iter().copied().collect::<Option<Vec<Ty>>>() else {
                            ambiguous = true;
                            continue;
                        };
                        let v = self.subst(a.value, &full);
                        ambiguous |= found.is_some_and(|f| f != v);
                        found = Some(v);
                    }
                    return match (found, ambiguous) {
                        (Some(t), false) => Ok(t),
                        _ => Err(format!("unsupported: the const argument of `{trn}` that selects `{nm}` for `{}` cannot be evaluated", self.tn(bt))),
                    };
                }
                let args = parts[1..].iter().map(r).collect::<R<Vec<Ty>>>()?;
                if !self.has_param(bt) && !args.iter().any(|&a| self.has_param(a)) {
                    if let Some(t) = self.assoc_of_targs(bt, tr, &args, name.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(name)) {
                        return Ok(t);
                    }
                }
                // (a parameter bounded by std's SliceIndex, `<I as SliceIndex<[T]>>::Output`: the impls for one index type
                // differ only in the argument (`usize` indexes any `[T]`), so the projection keeps it for subst)
                if tr.rsplit("::").next() == Some("SliceIndex") && name.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(name) == "Output" && self.has_param(bt) && args.len() == 1 {
                    return Ok(self.slice_index_output(bt, args[0]));
                }
                // (a parameter's, of a trait whose impls give the type by the trait's arguments, `impl<R> Acc<R> for Z {
                // type Output = R; }` (typenum's PrivateInvert): the self type alone, once known, does not say which)
                // (and a known type's with an argument that is not: among its several impls of the trait, `impl PA<A> for
                // W<u8>` beside `impl<Y> PA<W<Y>> for W<u8>`, the argument chooses once it is known, not the first)
                let trn = tr.rsplit("::").next().unwrap_or(tr);
                let fallible_conversion = matches!(trn, "TryFrom" | "TryInto") && name == "Error" && args.len() == 1;
                if self.targ_traits.contains(trn) || fallible_conversion || tr == "Index" && name == "Output" && args == [Ty::Usize] {
                    let nm = name.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(name);
                    let several = || {
                        let fits = |a: &&AssocDef| a.name == nm && a.trait_name == trn && a.ngat == 0 && self.match_ty(a.self_ty, bt, &mut vec![None; a.ngen]);
                        self.assocs.iter().filter(fits).nth(1).is_some()
                    };
                    if self.has_param(bt) || (args.iter().any(|&a| self.has_param(a)) && (fallible_conversion || several())) {
                        let tup = r(&TySyn::Tuple(parts.clone()))?;
                        return Ok(Ty::Assoc(intern_assoc(AssocTy { base: tup, name: n.clone() })));
                    }
                }
                // (as before the arguments were kept: by the self type alone)
                let by_self = if std_tr { r(&by_trait()) } else { r(&TySyn::Assoc(Box::new(parts[0].clone()), name.to_string())) };
                // (a self type that is no parameter, of trait arguments that are, which the self type alone does not
                //  choose an impl by: typenum's `<() as PrivateDiv<N, D, Q, R, I>>::Quotient`. The projection keeps them,
                //  `#targs:Tr#Assoc` of the tuple (self type, arguments..), which subst normalizes once they are known
                //  (assoc_of0))
                if by_self.is_err() && !self.has_param(bt) && args.iter().any(|&a| self.has_param(a)) {
                    let tup = r(&TySyn::Tuple(parts.clone()))?;
                    return Ok(Ty::Assoc(intern_assoc(AssocTy { base: tup, name: n.clone() })));
                }
                return by_self;
            }
            TySyn::Assoc(b, n) => {
                let bt = r(b)?;
                let (n, tr) = crate::ast_types::split_trait_assoc(n);
                let (n, std_impls) = match n.strip_prefix(crate::ast_types::NO_STD_ASSOC) {
                    Some(x) => (x, false),
                    None => (n, true),
                };
                if self.has_param(bt) {
                    if std_impls && tr == Some("IntoIterator") && !self.user_traits.contains("IntoIterator")
                        && let Some(ty) = self.hash_map_iter_assoc(bt, n)
                    {
                        return Ok(ty);
                    }
                    // (with its trait, when another trait has an associated type of the name too: `<T as
                    // VectorFromWasmAbi>::Abi` is not T's IntoWasmAbi's once T is known). Keep the trait for
                    // `Owned` too, which also has a built-in impl.
                    let name = match tr {
                        Some(tr) if n == "Owned" || n.starts_with(crate::ast_types::GAT_PREFIX)
                            || (self.user_traits.contains(tr) || tr == "Future" && n == "Output") && self.assoc_traits_of(n) > 1 => {
                            format!("{}{tr}:{n}", crate::ast_types::TRAIT_ASSOC)
                        }
                        _ => n.to_string(),
                    };
                    Ty::Assoc(intern_assoc(AssocTy { base: bt, name }))
                } else {
                    match self.assoc_of_qualified(bt, n, tr, std_impls) {
                        Some(t) => t,
                        None => {
                            return Err(format!(
                                "cannot find associated type `{n}` for `{}`",
                                self.tn(bt)
                            ));
                        }
                    }
                }
            }
            TySyn::FnPtr(v) => {
                let mut ts = v.iter().map(r).collect::<R<Vec<Ty>>>()?;
                let ret = ts.pop().unwrap_or(Ty::Unit);
                Ty::Fn(intern_fn(FnTy { params: ts, ret }))
            }
            TySyn::Array(inner, len) => {
                let n = match len {
                    ArrLen::Lit(n) => *n,
                    // (a const generic N)
                    ArrLen::Const(c) => match names(c) {
                        Some(Ty::Param(i)) => (CONST_LEN_BASE + i as u32) as u64,
                        // (inside an instance: N is an array type carrying the length / a type argument `[(); N]` of length N)
                        Some(Ty::Array(Ty::Unit, m)) => m as u64,
                        _ if c.contains("Self") && let Some(owner) = names("Self").filter(|&ty| !self.has_param(ty)) => {
                            let name = self.tn(owner);
                            let written = crate::parse::rewrite_tokens(c, &mut |i, tokens| {
                                (tokens[i].text == "Self").then(|| name.clone())
                            });
                            self.const_usize(written.as_deref().unwrap_or(c))?
                        }
                        _ => self.const_usize(c)?,
                    },
                };
                Ty::Array(intern(r(inner)?), n as u32)
            }
            TySyn::ConstExpr(text) => match names(text) {
                Some(value) => value,
                None => Ty::const_argument(self.const_argument_value(text)?),
            },
            TySyn::Named(n) => {
                if let Some(t) = names(n) {
                    return Ok(t);
                }
                // (the marks of a `dyn` type's text: dyn_canon. Not a generic parameter's name, nor a program's own
                // type's)
                if n.starts_with("__z") && !self.struct_index.contains_key(n) && !self.aliases.contains_key(n) {
                    if let Some((i, _)) = dyn_param_mark(n) {
                        return Ok(Ty::Param(i));
                    }
                    // (only a struct dyn_src writes so: a placeholder or a closure, which the program cannot name)
                    if let Some(id) = dyn_struct_mark(n).filter(|&id| (id as usize) < self.structs.len() && (self.is_placeholder(id) || self.closure_of_struct.contains_key(&self.base_of(id)))) {
                        return Ok(Ty::Struct(id));
                    }
                }
                if let Some((g, t)) = self.aliases.get(n) {
                    if g.is_empty() {
                        let alias_edition = self.alias_editions.get(n).copied().unwrap_or(edition);
                        let _expanding = AliasExpansion::enter(n, AliasExpansionStage::Body)?;
                        return self.resolve_with_edition(t, names, alias_edition);
                    }
                    // (every parameter with a default: `Bytes` for `type Bytes<T = u8>`, as `Bytes<>`)
                    if self.alias_fills(n, 0) {
                        return r(&TySyn::App(n.clone(), vec![]));
                    }
                }
                if let Some(&id) = self.struct_index.get(n) {
                    if let Some(ty_id) = self.nongeneric_struct_ids[id as usize] {
                        return Ok(Ty::Struct(ty_id));
                    }
                    // (every parameter with a default: `W` for `struct W<T = u8>`, as `W<>`)
                    if self.struct_defaults.get(&id).is_some_and(|ds| ds.iter().all(Option::is_some)) {
                        return r(&TySyn::App(n.clone(), vec![]));
                    }
                    return Err(format!("missing generics for `{n}`"));
                }
                // (`zeros::<K>()` / `Buf<K>`: a const's name is a const generic argument)
                if self.const_index.contains_key(n) {
                    Ty::const_argument(u128::from(self.const_usize(n)?))
                } else {
                    // (core::arch's vector types, when the program has no type of the name: `v128`, `__m256`)
                    crate::simd_sig::vector_name(n).ok_or_else(|| format!("cannot find type `{n}`"))?
                }
            }
            TySyn::App(n, args) if n == "Box" && args.len() == 1 && !self.struct_index.contains_key(n) => {
                Ty::Box(intern(self.bare_dyn(&args[0], names, edition).unwrap_or_else(|| r(&args[0]))?))
            }
            // An alias with type parameters (`type R<T> = Result<T, String>;`), those left out taking their defaults
            // (`type Result<T, E = Error>` used as `Result<()>`)
            TySyn::App(n, args) if self.aliases.get(n).is_some_and(|a| a.0.len() == args.len() || self.alias_fills(n, args.len())) => {
                let (g, t) = self.aliases[n].clone();
                let alias_edition = self.alias_editions.get(n).copied().unwrap_or(edition);
                if let Some(declarations) = self.alias_const_param_tys.get(n) {
                    self.check_named_const_arguments(args, declarations, names)?;
                }
                let mut vals = args.iter().map(r).collect::<R<Vec<Ty>>>()?;
                if vals.len() < g.len() {
                    // A default can name the same alias with more arguments supplied. Only another expansion
                    // with the same number of explicit arguments needs to fill the same defaults.
                    let _defaults = AliasExpansion::enter(n, AliasExpansionStage::DefaultArguments(vals.len()))?;
                    self.fill_defaults(&g, &self.alias_defaults[n], &mut vals, alias_edition)?;
                }
                let _expanding = AliasExpansion::enter(n, AliasExpansionStage::Body)?;
                let sub = |x: &str| match g.iter().position(|y| y == x) {
                    Some(i) => Some(vals[i]),
                    None => names(x),
                };
                // (a body naming the type of the alias's own name, `type Result<T, E = Error> = core::result::Result<T,
                // E>`: that is the prelude's, not the alias again)
                if let TySyn::App(m, bargs) = &t
                    && m == n
                    && let Some(&id) = self.struct_index.get(n)
                {
                    let bvals = bargs.iter().map(|a| self.resolve_with_edition(a, &sub, alias_edition)).collect::<R<Vec<Ty>>>()?;
                    return Ok(Ty::Struct(self.instantiate(id, bvals)?));
                }
                return self.resolve_with_edition(&t, &sub, alias_edition);
            }
            // (`Result<T>` that is not an alias of the program's: `std::io::Result` imported by name, Err the prelude's IoError)
            TySyn::App(n, args) if n == "Result" && args.len() == 1 => {
                let (Some(&id), Some(&io)) = (self.struct_index.get(n), self.struct_index.get("IoError")) else {
                    return Err("cannot find type `IoError`".into());
                };
                let ok = r(&args[0])?;
                Ty::Struct(self.instantiate(id, vec![ok, Ty::Struct(io)])?)
            }
            TySyn::App(n, args) => {
                let Some(&id) = self.struct_index.get(n) else {
                    return Err(format!("cannot find type `{n}`"));
                };
                // (the parameters left out take their defaults, written in the earlier ones: `LazyCell<T>` is
                // `LazyCell<T, fn() -> T>`)
                if let Some(declarations) = self.const_param_tys.get(&id) {
                    self.check_named_const_arguments(args, declarations, names)?;
                }
                let mut args = args.iter().map(r).collect::<R<Vec<Ty>>>()?;
                if let Some(ds) = self.struct_defaults.get(&id) {
                    if args.len() < ds.len() && ds[args.len()..].iter().all(Option::is_some) {
                        let declaring_edition = self.struct_item.get(id as usize).map_or(edition, |&item| self.edition_of_item(item as usize, edition));
                        self.fill_defaults(&self.structs[id as usize].generics, ds, &mut args, declaring_edition)?;
                    }
                }
                let mut id = id;
                // (by the name first: this is on the way of every type application)
                if matches!(n.as_str(), "Map" | "FilterMap" | "Scan" | "MapWhile" | "Peekable" | "Copied" | "Cloned" | "Flatten" | "FlatMap" | "Split" | "MatchIndices" | "Bytes")
                    && args.len() != self.structs[id as usize].generics.len()
                    && self.struct_item.get(id as usize).is_some_and(|&i| i >= self.std_items_from)
                {
                    match self.std_adapter_args(id, &args) {
                        // (str's `Split<'a, char>`: the prelude's Split, no instance of it)
                        Some((sid, full)) if full.is_empty() => return Ok(Ty::Struct(sid)),
                        Some((sid, full)) => {
                            id = sid;
                            args = full;
                        }
                        None => {}
                    }
                }
                Ty::Struct(self.instantiate(id, args)?)
            }
            TySyn::Tuple(es) => {
                let args = es.iter().map(r).collect::<R<Vec<Ty>>>()?;
                let base = self.tuple_base(args.len());
                Ty::Struct(self.instantiate(base, args)?)
            }
        })
    }

    /// std's iterator adapters named with std's arguments (#266), as the prelude's struct of the name and its
    /// arguments. The prelude declares some with the item type besides, which their impls cannot solve from a bound
    /// as std's `impl<B, I: Iterator, F: FnMut(I::Item) -> B> Iterator for Map<I, F>` does: `Map<I, F>` is the
    /// prelude's `Map<I, F, B>`, B what F returns, and std's `FlatMap<I, U, F>` its `FlatMap<I, F, U, B>`. A
    /// `Flatten<I>` over references to sequences is the FlattenRef `flatten()` makes of one. str's `Split<'a, P>` /
    /// `MatchIndices<'a, P>` are the prelude's iterator for that pattern (a char, a &str, a function), io's `Bytes<R>`
    /// its IoBytes (its `Bytes` is str's). Map's callable output can also be resolved when F is specialized.
    fn std_adapter_args(&self, id: u32, args: &[Ty]) -> Option<(u32, Vec<Ty>)> {
        let proj = |base: Ty, name: &str| Ty::Assoc(intern_assoc(AssocTy { base, name: name.to_string() }));
        // (an iterator's Item: its impl's, else the projection, which an instance normalizes: the impls of generic
        // types are not registered yet when the generic definitions' fields are read)
        // (Iterator's Item when another trait's impl gives the type an `Item` too: `impl Other for Counter { type Item
        // = u16; }` beside its Iterator impl. assoc_of_trait answers None when only one trait gives one)
        let item = |i: Ty| match i {
            Ty::Param(_) | Ty::Assoc(_) => proj(i, "Item"),
            _ => self.assoc_of_trait(i, "Item", "Iterator").or_else(|| self.assoc_of(i, "Item")).unwrap_or_else(|| proj(i, "Item")),
        };
        // (the `&T` Copied / Cloned iterate over: T)
        let deref = |t: Ty| match t {
            Ty::Ref(_, x) => Some(*x),
            Ty::Assoc(_) => Some(proj(t, "Target")),
            _ => None,
        };
        let ret = |f: Ty| match f {
            Ty::Fn(f) => Some(f.ret),
            _ => None,
        };
        let opt = |t: Ty| match t {
            Ty::Struct(s) if self.structs[self.base_of(s) as usize].name == "Option" => self.structs[s as usize].args.first().copied(),
            _ => None,
        };
        let named = |n: &str| self.struct_index.get(n).copied().filter(|&s| self.struct_item.get(s as usize).is_some_and(|&i| i >= self.std_items_from));
        Some(match (self.structs[id as usize].name.as_str(), args) {
            ("Map", &[i, f]) => {
                let output = self.callable_sig(f).map(|(_, result)| result)
                    .or_else(|| self.has_param(f).then(|| proj(f, "__FnOutput")))?;
                (id, vec![i, f, output])
            }
            ("FilterMap", &[i, f]) => (id, vec![i, f, opt(ret(f)?)?]),
            ("Scan", &[i, st, f]) => (id, vec![i, st, f, opt(ret(f)?)?]),
            ("MapWhile", &[i, p]) => (id, vec![i, p, opt(ret(p)?)?]),
            ("Peekable", &[i]) => (id, vec![i, item(i)]),
            ("Copied" | "Cloned", &[i]) => (id, vec![i, deref(item(i))?]),
            ("Flatten", &[i]) => match item(i) {
                Ty::Ref(_, Ty::Slice(e) | Ty::Array(e, _)) => (named("FlattenRef")?, vec![i, **e]),
                Ty::Ref(_, &Ty::Struct(v)) if self.structs[self.base_of(v) as usize].name == "Vec" => (named("FlattenRef")?, vec![i, *self.structs[v as usize].args.first()?]),
                u => (id, vec![i, u, self.flat_collection_item(u).unwrap_or_else(|| item(u))]),
            },
            ("FlatMap", &[i, u, f]) => (id, vec![i, f, u, self.flat_collection_item(u).unwrap_or_else(|| item(u))]),
            ("Split", &[Ty::Char]) => (id, vec![]),
            ("Split", &[Ty::Ref(_, Ty::Str)]) => (named("SplitStr")?, vec![]),
            ("Split", &[pat]) if is_split_chars_pattern(pat) => (named("SplitChars")?, vec![pat]),
            // (a function pattern by its type, `fn(char) -> bool` or a `P: FnMut(char) -> bool`: `split` takes the
            // `_fn` version for it)
            ("Split", &[f @ (Ty::Fn(_) | Ty::Param(_))]) => (named("SplitFn")?, vec![f]),
            // (not `MatchIndices<'a, char>`: `match_indices('c')` passes the char as a &str of the caller's frame, which
            // an iterator returned from there would outlive)
            ("MatchIndices", &[Ty::Ref(_, Ty::Str)]) => (id, vec![]),
            ("Bytes", &[r]) => (named("IoBytes")?, vec![r]),
            _ => return None,
        })
    }

    /// A const used for an array length (evaluated as an integer constant expression from the summaries' consts)
    /// Whether an impl of trait tr for a type parameter (`impl<T> Tr for T { const N = .. }`) defines its const n: a
    /// type it covers takes that, not the trait's default (which the qualified-path fallback then must not read)
    fn blanket_defines(&self, tr: &str, n: &str) -> Option<String> {
        let suffix = format!(" as {tr}::{n}");
        self.const_index
            .keys()
            .find(|k| {
                k.strip_suffix(suffix.as_str()).is_some_and(|base| !self.struct_index.contains_key(base) && Ty::prim(base).is_none() && !self.aliases.contains_key(base))
            })
            .cloned()
    }

    #[cold]
    fn const_decl_type_error(&self, ty: &TySyn, line: usize, error: String) -> String {
        if let TySyn::Array(_, ArrLen::Const(length)) = ty {
            let local = if error.ends_with("(E0080)") {
                self.const_error_origin(|| self.const_usize(length).err())
                    .is_some_and(|(cause, origin)| cause == error && origin.is_none())
            } else {
                error.starts_with("mismatched types:")
                    && self.const_usize(length).is_err_and(|cause| cause == error)
            };
            if local {
                return format!("{line}:1: \u{6}array length\u{6}{error}");
            }
        }
        format!("{line}:1: {error}")
    }

    pub fn const_usize(&self, name: &str) -> R<u64> {
        // (`<Foo as Bar>::SIZE`: the trait's under its qualified name, else the only `Foo::SIZE`; an expression with a
        // cast in it, `(1 as usize) + Foo::SIZE`, is not one)
        let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        if let Some((base, rest)) = name.split_once(" as ").filter(|(b, r)| word(b) && r.split("::").all(word) && r.contains("::")) {
            if !self.const_index.contains_key(name) {
                // (`type Alias = Foo;`: the impl's under `Foo`)
                let base = match self.aliases.get(base) {
                    Some((g, TySyn::Named(n))) if g.is_empty() => n.as_str(),
                    _ => base,
                };
                let (tr, last) = rest.rsplit_once("::").unwrap_or_default();
                let q = format!("{base} as {tr}::{last}");
                if self.const_index.contains_key(&q) {
                    return self.const_usize(&q);
                }
                // (the impl leaves it out: the trait's default, not an inherent `Foo::SIZE`)
                // (`impl<T> Tr for T { const N }`: the blanket impl's, which covers Foo)
                if let Some(k) = self.blanket_defines(tr, last) {
                    return self.const_usize(&k);
                }
                let d = format!("{tr}::{last}");
                if self.const_index.contains_key(&d) {
                    return self.const_usize(&d);
                }
                return self.const_usize(&format!("{base}::{last}"));
            }
        }
        // (a const generic argument's expression `{ A - 16 }` comes as the expression's text)
        let associated_alias = name.split_once("::").is_some_and(|(owner, _)| self.aliases.contains_key(owner));
        let v = if !self.const_index.contains_key(name) && (
            associated_alias || name.starts_with(|c: char| c.is_ascii_digit())
            || name.bytes().any(|c| !(c.is_ascii_alphanumeric() || c == b'_' || c == b':'))
        ) {
            let e = crate::parse::parse_expr(name)?;
            let (value, ty) = self.eval_t(&e, 1, None).map_err(unplaced)?;
            if associated_alias && let Some(ty) = ty && ty.name() != "usize" {
                return Err(format!("mismatched types: expected `usize`, found `{}`", ty.name()));
            }
            value
        } else {
            self.const_int(name, 0)?
        };
        if v < 0 || v > u64::MAX as i128 {
            return Err(format!("constant `{name}` is negative"));
        }
        Ok(v as u64)
    }

    fn check_named_const_arguments(
        &self, args: &[TySyn], declarations: &[(usize, String)], names: &dyn Fn(&str) -> Option<Ty>,
    ) -> R<()> {
        for (index, declared) in declarations {
            if let Some(argument) = args.get(*index) {
                self.check_named_const_argument(argument, declared, &|name| names(name).is_some())?;
            }
        }
        Ok(())
    }

    pub fn check_named_const_argument(&self, argument: &TySyn, declared: &str, is_parameter: &dyn Fn(&str) -> bool) -> R<()> {
        let TySyn::ConstExpr(name) = argument else { return Ok(()) };
        if is_parameter(name) {
            return Ok(());
        }
        let Some(&constant) = self.const_index.get(name) else { return Ok(()) };
        let Some(expected) = self.const_decl_ty(declared).filter(|ty| ty.is_int() || matches!(ty, Ty::Bool | Ty::Char)) else {
            return Ok(());
        };
        let resolved = self.consts[constant as usize].ty;
        // Layout can resolve a const argument before the constant's declared type is available.
        // Use the declaration in that case without resolving types that themselves require layout.
        let actual = match resolved {
            Ty::Unit => self.early_syn.get(&constant).and_then(|syn| {
                self.early_prim_ty(syn).or_else(|| match syn {
                    TySyn::Ref(mutable, inner) => Some(Ty::Ref(*mutable, intern(self.early_prim_ty(inner)?))),
                    _ => None,
                })
            }),
            Ty::Param(HOLE) => None,
            ty => Some(ty),
        };
        if let Some(actual) = actual.filter(|ty| *ty != expected) {
            return Err(format!("mismatched types: expected `{}`, found `{}`", self.tn(expected), self.tn(actual)));
        }
        Ok(())
    }

    /// Primitive integer bounds carry all 128 value bits. Array lengths still use `const_usize`.
    fn const_argument_value(&self, text: &str) -> R<u128> {
        if let Some((owner, member)) = text.split_once("::")
            && let Some(ty) = Ty::prim(owner).filter(|ty| ty.is_int())
            && !self.struct_index.contains_key(owner)
            && !self.aliases.contains_key(owner)
            && let Ok((value, _)) = self.prim_const_t(ty, member)
        {
            return Ok(value as u128);
        }
        let expression = crate::parse::parse_expr(text)?;
        self.eval_t(&expression, 1, None).map(|(value, _)| value as u128).map_err(unplaced)
    }

    /// The type an associated const's `Self` is, when it is one without parameters: `Group::WIDTH` (or `Group as
    /// Tr::N`) of `struct Group(..)`, or a primitive's
    fn const_self_name(&self, name: &str) -> Option<String> {
        let (owner, _) = name.rsplit_once("::")?;
        let base = owner.split(" as ").next()?.trim();
        let ok = Ty::prim(base).is_some() || self.struct_index.get(base).is_some_and(|&id| self.structs[id as usize].generics.is_empty());
        ok.then(|| base.to_string())
    }

    /// A type a constant names (`size_of::<Core<T, S>>()`), with the type parameters of a generic constant's instance
    /// bound (const_int_with_params)
    fn resolve_const_ty(&self, t: &TySyn) -> Option<Ty> {
        let bound = CONST_TY_PARAMS.with(|b| b.borrow().1.clone());
        if bound.is_empty() {
            return self.resolve_g(t, &[]).ok();
        }
        self.resolve_with(t, &|n| bound.iter().find(|(name, _)| name == n).map(|b| b.1)).ok().filter(|&ty| !self.has_param(ty))
    }

    /// const_int of a generic associated constant's instance: its impl's type parameters bound as the use binds them
    /// (`OffsetHelper::<T, S>::TRAILER_OFFSET` in an instance of a generic fn, tokio's task vtable)
    pub fn const_int_with_params(&self, name: &str, bound: Vec<(String, Ty)>) -> R<i128> {
        let owner = name.rsplit_once("::").map_or("", |x| x.0).to_string();
        let saved = CONST_TY_PARAMS.with(|b| b.replace((owner, bound)));
        let r = self.const_int(name, 0);
        CONST_TY_PARAMS.with(|b| b.replace(saved));
        r
    }

    /// Evaluates an integer const (literals, arithmetic, bit operations, shifts, casts, other consts)
    pub fn const_int(&self, name: &str, depth: u32) -> R<i128> {
        Ok(self.const_int_t(name, depth)?.0)
    }

    /// Recover the declaration that produced E0080 while evaluating an initializer.
    pub fn const_error_origin(&self, evaluate: impl FnOnce() -> Option<String>) -> Option<(String, Option<&ConstDef>)> {
        CONST_ERROR_ROOT.with(|root| {
            let previous = root.replace(Some(None));
            let error = evaluate();
            let index = root.replace(previous).flatten();
            let error = error.filter(|e| e.ends_with("(E0080)"))?;
            Some((error, index.map(|i| &self.consts[i as usize])))
        })
    }

    /// The part `pick` takes from the value of the constant expression b (through `&`, `*`, parentheses and other
    /// consts), and whether it is another constant's (parsed from that constant's text)
    fn const_part<T>(&self, b: &crate::parse::Expr, depth: u32, pick: &dyn Fn(&crate::parse::Expr) -> Option<T>) -> R<(T, bool)> {
        use crate::parse::Expr;
        if depth > 64 {
            return Err("constant is too deeply nested".into());
        }
        match b {
            Expr::Paren(x) | Expr::Ref(_, x) => self.const_part(x, depth + 1, pick),
            Expr::If(condition, yes, no) => {
                if self.eval_t(condition, depth + 1, Some(It::BOOL))?.0 != 0 {
                    self.eval_block_with(yes, &mut vec![], depth + 1, None, false, |tail| {
                        self.const_part(tail, depth + 1, pick)
                    })
                } else {
                    self.const_part(no.as_deref().ok_or("missing else in constant projection")?, depth + 1, pick)
                }
            }
            Expr::Block(None, _, block) => self.eval_block_with(block, &mut vec![], depth + 1, None, false, |tail| {
                self.const_part(tail, depth + 1, pick)
            }),
            Expr::Call(function, args) if let Expr::Path(None, path) = strip_parens(function)
                && let Some(result) = crate::ast_consteval::const_tuple_constructor(self, path, args, None, depth + 1) =>
            {
                let value = result?;
                self.const_part(&value, depth + 1, pick).map(|(part, _)| (part, true))
            }
            Expr::Call(function, args) if let Expr::Path(None, path) = strip_parens(function)
                && let Some(name) = self.const_fn_name(path)
                && matches!(self.const_ty_of(b), Some(Ty::Struct(_))) =>
            {
                let (parameters, body) = &self.const_fns[name];
                if parameters.len() != args.len() {
                    return Err("wrong number of arguments in a constant call".into());
                }
                let types = self.const_fn_tys.get(name).map(|(types, _)| types.as_slice()).unwrap_or_default();
                let mut env = vec![];
                for (i, (parameter, arg)) in parameters.iter().zip(args).enumerate() {
                    let want = types.get(i).and_then(|ty| It::of_name(&self.prim_of_name(ty)));
                    let (value, ty) = self.eval_t(arg, depth + 1, want)?;
                    let ty = want.or(ty);
                    env.push((parameter.clone(), ty.map_or(value, |t| t.wrap(value)), ty, None));
                }
                let Expr::Block(_, _, block) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
                let record = self.eval_block_with(&block, &mut env, depth + 1, None, true, |tail| {
                    self.const_record_value(tail, depth + 1)
                }).map_err(|error| placed_at(unplaced(error), path.pos))?;
                self.const_part(&record, depth + 1, pick).map(|(part, _)| (part, true))
            }
            Expr::Unary(op, x, sp) if op == "*" => {
                if let Some(pointee) = self.const_array_pointee(x, *sp, depth + 1) {
                    let (part, other, _) = pointee?;
                    let (value, inner) = self.const_part(&part, depth + 1, pick)?;
                    Ok((value, other || inner))
                } else {
                    self.const_part(x, depth + 1, pick)
                }
            }
            Expr::Field(x, f, _) => {
                let (field, from_const) = self.const_field(x, f, depth + 1)?;
                let (part, other) = self.const_part(&field, depth + 1, pick)?;
                Ok((part, from_const || other))
            }
            Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => {
                let ci = *self.const_index.get(p.segs[0].name.as_str()).ok_or("unsupported expression in constant")?;
                let e = crate::parse::parse_expr(&self.consts[ci as usize].expr)?;
                Ok((self.const_part(&e, depth + 1, pick)?.0, true))
            }
            x => Ok((pick(x).ok_or("unsupported expression in constant")?, false)),
        }
    }

    /// The array and element offset of a pointer derived from a named constant array.
    fn const_array_pointer<'a>(
        &self, pointer: &'a crate::parse::Expr,
    ) -> Option<(&'a crate::parse::Expr, Option<&'a crate::parse::Expr>, Ty)> {
        use crate::parse::Expr;
        let pointer = strip_parens(pointer);
        let (base, index) = match pointer {
            Expr::MethodCall(base, method, types, args, _) if method == "add" && types.is_empty() => {
                let [index] = args.as_slice() else { return None };
                (strip_parens(base), Some(index))
            }
            _ => (pointer, None),
        };
        let Expr::MethodCall(array, method, types, args, _) = base else { return None };
        if method != "as_ptr" || !types.is_empty() || !args.is_empty() {
            return None;
        }
        let Expr::Path(None, path) = strip_parens(array) else { return None };
        let [name] = path.segs.as_slice() else { return None };
        if path.global || !name.args.is_empty() {
            return None;
        }
        let constant = &self.consts[*self.const_index.get(&name.name)? as usize];
        let Ty::Array(element, _) = constant.ty else { return None };
        constant.stat.is_none().then_some((array, index, *element))
    }

    pub(crate) fn const_array_pointee(
        &self, pointer: &crate::parse::Expr, span: crate::parse::Span, depth: u32,
    ) -> Option<R<(crate::parse::Expr, bool, Ty)>> {
        let (array, index, element) = self.const_array_pointer(pointer)?;
        let zero = crate::parse::Expr::Lit("0usize".into(), span.start);
        Some(self.const_index_part(array, index.unwrap_or(&zero), span, depth)
            .map(|(part, from_const, _)| (part, from_const, element)))
    }

    pub fn const_array_pointer_element(&self, pointer: &crate::parse::Expr) -> Option<Ty> {
        self.const_array_pointer(pointer).map(|(_, _, element)| element)
    }

    /// Select an element from the initializer of a constant array or slice.
    pub(crate) fn const_index_part(
        &self, b: &crate::parse::Expr, i: &crate::parse::Expr, sp: crate::parse::Span, depth: u32,
    ) -> R<(crate::parse::Expr, bool, Option<Ty>)> {
        use crate::parse::Expr;
        let value = self.eval_t(i, depth, None)?.0;
        let index = usize::try_from(value).map_err(|_| "invalid array index in constant")?;
        let out_of_bounds = |len: usize| placed_at(
            format!("index out of bounds: the length is {len} but the index is {index} (E0080)"),
            sp.start,
        );
        if matches!(strip_parens(b), Expr::MethodCall(_, name, _, _, _) if name == "as_bytes")
            && let Some((crate::ast_consteval::ConstStringKind::ByteSlice, contents)) = crate::ast_consteval::const_string_bytes(self, b, depth + 1)
        {
            let byte = contents.get(index).ok_or_else(|| out_of_bounds(contents.len()))?;
            return Ok((Expr::Lit(format!("{byte}u8"), sp.start), false, Some(Ty::Slice(intern(Ty::U8)))));
        }
        if let Expr::MethodCall(receiver, method, types, args, _) = strip_parens(b)
            && types.is_empty() && args.is_empty()
            && let Some(result) = crate::ast_consteval::expand_const_view(self, receiver, method, depth + 1)
        {
            let (array, result) = result?;
            if let Ty::Ref(false, array_ty @ Ty::Array(Ty::U8, len)) = result
                && let Some(contents) = crate::ast_consteval::const_cast_byte_array(self, &array, *len, depth + 1)
            {
                let contents = contents?;
                let byte = *contents.get(index).ok_or_else(|| out_of_bounds(contents.len()))?;
                return Ok((typed_lit(i128::from(byte), Some(It::U8), sp.start), false, Some(*array_ty)));
            }
            let array_ty = match result {
                array @ Ty::Array(..) => Some(array),
                Ty::Ref(false, array @ Ty::Array(..)) => Some(*array),
                _ => None,
            };
            if let Some(array_ty) = array_ty {
                let (element, other, _) = self.const_index_part(&array, i, sp, depth + 1)?;
                return Ok((element, other, Some(array_ty)));
            }
        }
        let ty = self.const_ty_of(b);
        if matches!(strip_parens(b), Expr::Field(..)) && let Some(Ty::Array(_, n)) = ty && index >= n as usize {
            return Err(out_of_bounds(n as usize));
        }
        let (part, other) = self.const_part(b, depth, &|x| match x {
            Expr::Array(xs) => Some(xs.get(index).cloned().ok_or_else(|| out_of_bounds(xs.len()))),
            Expr::Repeat(x, len) => Some((|| {
                let n = self.eval_t(len, depth + 1, It::of_name("usize"))?.0;
                let n = usize::try_from(n).map_err(|_| "invalid array length in constant")?;
                if index >= n {
                    return Err(out_of_bounds(n));
                }
                Ok((**x).clone())
            })()),
            Expr::Lit(t, p) => {
                let (byte, bs) = crate::ast_consteval::str_lit(t)?;
                if !byte {
                    return None;
                }
                Some(bs.get(index).map(|b| Expr::Lit(b.to_string(), *p)).ok_or_else(|| out_of_bounds(bs.len())))
            }
            _ => None,
        })?;
        Ok((part?, other, ty))
    }

    fn const_field(&self, expr: &crate::parse::Expr, field: &str, depth: u32) -> R<(crate::parse::Expr, bool)> {
        use crate::parse::Expr;
        self.const_part(expr, depth, &|x| match x {
            Expr::Tuple(xs) | Expr::Call(_, xs) => field.parse::<usize>().ok().and_then(|i| xs.get(i).cloned()),
            Expr::Struct(_, fields, _) => fields.iter().find(|x| x.0 == field).map(|x| x.1.clone()),
            _ => None,
        })
    }

    pub(crate) fn const_record_initializer(&self, expr: &crate::parse::Expr, depth: u32) -> R<crate::parse::Expr> {
        use crate::parse::Expr;
        self.const_part(expr, depth, &|expr| match expr {
            Expr::Struct(_, _, None) => Some(expr.clone()),
            Expr::Call(target, values) if let Expr::Path(None, path) = strip_parens(target) => {
                let owner = self.struct_by_p(&PPath::of(path), None)?;
                let definition = &self.structs[owner as usize];
                if definition.is_enum || definition.fields.len() != values.len()
                    || !definition.fields.iter().enumerate().all(|(i, (name, _, _))| name.parse::<usize>() == Ok(i))
                {
                    return None;
                }
                let fields = definition.fields.iter().zip(values).map(|((name, _, _), value)| (name.clone(), value.clone())).collect();
                Some(Expr::Struct(path.clone(), fields, None))
            }
            _ => None,
        }).map(|(record, _)| record)
    }

    pub(crate) fn const_record_value(&self, expr: &crate::parse::Expr, depth: u32) -> R<crate::parse::Expr> {
        use crate::parse::Expr;
        let mut record = self.const_record_initializer(expr, depth)?;
        let Some(Ty::Struct(sid)) = self.const_ty_of(&record) else { return Err("unsupported constant record".into()) };
        let Expr::Struct(_, fields, None) = &mut record else { unreachable!() };
        for (name, field) in fields {
            let (ty, _) = self.field(sid, name).ok_or("unsupported constant record field")?;
            *field = if matches!(ty, Ty::Array(..)) {
                crate::ast_consteval::const_array_value(self, field, ty, depth + 1)?
            } else {
                let ty = It::of_ty(ty).ok_or("unsupported constant record field")?;
                let (value, _) = self.eval_t(field, depth + 1, Some(ty))?;
                typed_lit(ty.wrap(value), Some(ty), crate::parse::expr_pos(field))
            };
        }
        Ok(record)
    }

    /// A nongeneric const method taking a shared receiver from a named constant and returning bool.
    fn const_bool_method(&self, recv: &crate::parse::Expr, method: &str) -> Option<(&[String], &[String], &str)> {
        let crate::parse::Expr::Path(None, p) = strip_parens(recv) else { return None };
        if p.global || p.segs.len() != 1 || !p.segs[0].args.is_empty() {
            return None;
        }
        let decl = &self.consts[*self.const_index.get(p.segs[0].name.as_str())? as usize];
        if decl.stat.is_some() {
            return None;
        }
        let sid = match decl.ty {
            Ty::Struct(sid) => sid,
            Ty::Ref(false, Ty::Struct(sid)) => *sid,
            _ => return None,
        };
        let name = format!("{}::{method}", self.structs[sid as usize].name);
        let (params, body) = self.const_fns.get(&name)?;
        let (param_types, ret) = self.const_fn_tys.get(&name)?;
        (ret == "bool" && params.first().is_some_and(|n| n == "self"))
            .then(|| (&params[1..], param_types.as_slice(), body.as_str()))
    }

    /// Evaluate a const predicate used as the operand of a cast to usize.
    fn eval_cast_bool_method(&self, operand: &crate::parse::Expr, depth: u32) -> Option<R<i128>> {
        use crate::parse::Expr;
        let mut expr = strip_parens(operand);
        let mut negate = false;
        while let Expr::Unary(op, inner, _) = expr && op == "!" {
            negate = !negate;
            expr = strip_parens(inner);
        }
        let Expr::MethodCall(recv, method, generics, args, sp) = expr else { return None };
        if !generics.is_empty() {
            return None;
        }
        let (params, param_types, body) = self.const_bool_method(recv, method)?;
        Some((|| {
            if depth > 48 {
                return Err("constant evaluation recursed too deeply".into());
            }
            if params.len() != args.len() || param_types.len() != args.len() {
                return Err("wrong number of arguments in a constant call".into());
            }
            let mut env = vec![("self".to_string(), 0, None, Some((**recv).clone()))];
            for ((name, ty), arg) in params.iter().zip(param_types).zip(args) {
                let it = It::of_name(&self.prim_of_name(ty)).ok_or("unsupported parameter type in a constant method")?;
                let Expr::Lit(s, _) = strip_parens(arg) else {
                    return Err("unsupported argument in a constant method".into());
                };
                let integer = match self.static_ty(arg) {
                    Some(t) => t.name() == it.name(),
                    None => {
                        let (digits, radix) = if let Some(digits) = s.strip_prefix("0x") { (digits, 16) }
                            else if let Some(digits) = s.strip_prefix("0o") { (digits, 8) }
                            else if let Some(digits) = s.strip_prefix("0b") { (digits, 2) }
                            else { (s.as_str(), 10) };
                        digits.chars().all(|c| c.is_digit(radix) || c == '_')
                    }
                };
                let Some(value) = lit_int(s).filter(|&v| integer && (!it.signed || v >= 0) && it.wrap(v) == v) else {
                    return Err("unsupported argument in a constant method".into());
                };
                env.push((name.clone(), value, Some(it), None));
            }
            let Expr::Block(_, _, b) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
            let (v, _) = self.eval_block_env(&b, &mut env, depth + 1, None, true).map_err(|e| placed_at(unplaced(e), sp.at))?;
            match v {
                0 | 1 => Ok(v ^ i128::from(negate)),
                _ => Err("unsupported result in a constant method".into()),
            }
        })())
    }

    /// A block of `let x = ..;` statements and a tail expression, with the locals in env (typed: a `let` keeps its
    /// value's type, the tail is evaluated as `want`)
    fn eval_block_env(&self, b: &crate::parse::Block, env: &mut Vec<(String, i128, Option<It>, Option<crate::parse::Expr>)>, depth: u32, want: Option<It>, function_body: bool) -> R<(i128, Option<It>)> {
        self.eval_block_with(b, env, depth, want, function_body, |tail| self.eval_t(tail, depth, want))
    }

    fn eval_block_with<T>(
        &self, b: &crate::parse::Block, env: &mut Vec<(String, i128, Option<It>, Option<crate::parse::Expr>)>,
        depth: u32, want: Option<It>, function_body: bool, finish: impl FnOnce(&crate::parse::Expr) -> R<T>,
    ) -> R<T> {
        // (the untyped locals this block registers are dropped when it is done)
        let start = LAZY.with(|l| l.borrow().0);
        let root = CONST_LOOP_STEPS.with(|steps| {
            if steps.get().is_some() { return false; }
            steps.set(Some(0));
            true
        });
        let r = self.eval_block_in(b, env, depth, function_body, false, finish);
        // (a local whose untyped value failed and that no use evaluated: an error if the block does not refer to it
        // (`{ let _x = 1 / 0; 1 }`), or if it fails at the block's type too (`let x = 1 / 0; if false { x } else { 1 }`);
        // `let x = 1 / ((!0 >> 7) + 1); if false { x } else { 0u8 }` is a u8's 0)
        let pending: Vec<(crate::parse::Expr, String, bool)> = LAZY.with(|l| {
            l.borrow().1.iter().filter(|(k, e)| **k >= start && e.1.is_empty()).filter_map(|(_, e)| e.2.clone().map(|er| (e.0.clone(), er, e.3))).collect()
        });
        let mut unused = None;
        for (x, er, referenced) in pending {
            // (a skipped use's type is not known here: the block's, or any integer type it succeeds at
            // (`let _y: u8 = if false { x } else { 0u8 };` in an i64 block))
            let at = |w: Option<It>| self.eval_t(&x, depth, w).is_ok();
            let ints = ["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize"];
            let fails = !referenced || !(want.is_some_and(|w| at(Some(w))) || ints.iter().any(|n| at(It::of_name(n))));
            if fails && unused.is_none() {
                unused = Some(er);
            }
        }
        LAZY.with(|l| l.borrow_mut().1.retain(|&k, _| k < start));
        if root {
            CONST_LOOP_STEPS.with(|steps| steps.set(None));
        }
        match (r, unused) {
            (Ok(_), Some(e)) => Err(e),
            (r, _) => r,
        }
    }

    /// An untyped local's expression as a marker (`__zust_lazy_N`) that a use evaluates at the type it wants
    fn lazy_marker(&self, x: crate::parse::Expr, failed: Option<String>) -> R<crate::parse::Expr> {
        let id = LAZY.with(|l| {
            let mut l = l.borrow_mut();
            let id = l.0;
            l.0 += 1;
            l.1.insert(id, (x, vec![], failed, false));
            id
        });
        crate::parse::parse_expr(&format!("__zust_lazy_{id}"))
    }

    /// An untyped local whose untyped value failed and that x refers to is used, even where x is not evaluated (an
    /// `if` arm not taken still gives it its type): its error is not the block's
    fn note_refs(&self, x: &crate::parse::Expr) {
        LAZY.with(|l| {
            let mut l = l.borrow_mut();
            if l.1.values().all(|e| e.2.is_none() || e.3) {
                return;
            }
            let t = format!("{x:?}");
            for (id, e) in l.1.iter_mut() {
                if e.2.is_some() && t.contains(&format!("\"__zust_lazy_{id}\"")) {
                    e.3 = true;
                }
            }
        });
    }

    fn eval_block_in<T>(
        &self, b: &crate::parse::Block, env: &mut Vec<(String, i128, Option<It>, Option<crate::parse::Expr>)>,
        depth: u32, function_body: bool, statement_block: bool, finish: impl FnOnce(&crate::parse::Expr) -> R<T>,
    ) -> R<T> {
        use crate::parse::{Expr, Pat, Stmt};
        if depth > 64 {
            return Err("constant is too deeply nested".into());
        }
        let n = b.stmts.len();
        for (k, s) in b.stmts.iter().enumerate() {
            let value = match s {
                Stmt::Expr(crate::parse::Expr::Return(Some(value), _), _) if function_body => Some(value.as_ref()),
                Stmt::Expr(value, false) if !statement_block && k + 1 == n => Some(value),
                _ => None,
            };
            if let Some(value) = value {
                let value = subst_consts(value, env);
                self.note_refs(&value);
                return finish(&value);
            }
            match s {
                Stmt::Let(Pat::Ident(false, _, name, None), ty, Some(init), None, ..) => {
                    // (`let x: u8 = ..`: the annotation is the value's type)
                    let x = subst_consts(init, env);
                    self.note_refs(&x);
                    // A record read from a constant array can be kept as a value for later field projection.
                    let value = match strip_parens(&x) {
                        crate::parse::Expr::Block(None, _, block) => match block.stmts.as_slice() {
                            [Stmt::Expr(value, false)] => strip_parens(value),
                            _ => &x,
                        },
                        value => value,
                    };
                    if let crate::parse::Expr::Unary(op, pointer, span) = value
                        && op == "*"
                        && self.const_array_pointer_element(pointer).is_some_and(|element| matches!(element, Ty::Struct(_)))
                        && let Some(pointee) = self.const_array_pointee(pointer, *span, depth + 1)
                    {
                        let (element, _, element_ty) = pointee?;
                        if !self.implements(element_ty, "Copy") {
                            return Err("cannot move out of a raw pointer (E0507)".into());
                        }
                        env.push((name.clone(), 0, None, Some(element)));
                        continue;
                    }
                    if matches!(strip_parens(&x), Expr::Struct(..) | Expr::If(..) | Expr::Block(..) | Expr::Call(..))
                        && matches!(self.const_ty_of(&x), Some(Ty::Struct(_)))
                    {
                        let value = self.const_record_value(&x, depth + 1)?;
                        env.push((name.clone(), 0, None, Some(value)));
                        continue;
                    }
                    let lt = ty.as_ref().and_then(|t| It::of_name(&self.cast_prim(t))).or_else(|| self.static_ty(&x));
                    // (with no type yet, its failing untyped value is not an error: `let x = 1 / ((!0 >> 7) + 1);` is
                    // 0 as a u8, whose use evaluates it again at that type)
                    let mut failed = None;
                    let (v, t) = match self.eval_t(&x, depth, lt) {
                        Err(e) if lt.is_none() => {
                            failed = Some(e);
                            (0, None)
                        }
                        r => r?,
                    };
                    let t = lt.or(t);
                    // (untyped (`let x = !0 >> 4;`): kept as its expression too, which takes the type of its use; as a
                    // marker, so a chain of them does not grow)
                    let lazy = if t.is_none() { Some(self.lazy_marker(x, failed)?) } else { None };
                    env.push((name.clone(), t.map_or(v, |it| it.wrap(v)), t, lazy));
                }
                Stmt::Expr(Expr::AssignOp(op, target, value, span), _)
                    if let Expr::Field(base, field, _) = strip_parens(target)
                        && let Expr::Path(None, path) = strip_parens(base)
                        && let [name] = path.segs.as_slice()
                        && let Some((slot, (_, _, None, Some(record)))) = env.iter().enumerate().rev().find(|(_, (n, ..))| *n == name.name)
                        && let Some(Ty::Struct(sid)) = self.const_ty_of(record)
                        && let Expr::Struct(_, fields, None) = record =>
                {
                    let mutable = b.stmts[..k].iter().rev().find_map(|statement| match statement {
                        Stmt::Let(Pat::Ident(false, mutable, local, None), ..) if *local == name.name => Some(*mutable),
                        _ => None,
                    });
                    if mutable != Some(true) {
                        return Err(format!("cannot assign to `{}` as it is not declared as mutable (E0594)", name.name));
                    }
                    let i = fields.iter().position(|(name, _)| name == field).ok_or("missing field in constant")?;
                    let ty = self.field(sid, field).and_then(|(ty, _)| It::of_ty(ty)).ok_or("unsupported constant field assignment")?;
                    let expression = Expr::Binary(op.clone(), Box::new(fields[i].1.clone()), Box::new(subst_consts(value, env)), *span);
                    self.note_refs(&expression);
                    let (value, _) = self.eval_t(&expression, depth + 1, Some(ty))?;
                    let Some(Expr::Struct(_, fields, None)) = &mut env[slot].3 else { unreachable!() };
                    fields[i].1 = typed_lit(ty.wrap(value), Some(ty), span.start);
                }
                // Assign a new scalar value to a local, using its type for a compound operation.
                Stmt::Expr(Expr::Assign(l, r) | Expr::AssignOp(_, l, r, _), _) => {
                    let Expr::Path(None, p) = &**l else { return Err("unsupported statement in a const fn".into()) };
                    let Some(name) = (p.segs.len() == 1).then(|| p.segs[0].name.clone()) else {
                        return Err("unsupported statement in a const fn".into());
                    };
                    let Some(slot) = env.iter().rposition(|(n, ..)| *n == name) else {
                        return Err("unsupported statement in a const fn".into());
                    };
                    let st = env[slot].2;
                    let x = match s {
                        Stmt::Expr(Expr::AssignOp(op, _, _, span), _) => {
                            Expr::Binary(op.clone(), Box::new(subst_consts(l, env)), Box::new(subst_consts(r, env)), *span)
                        }
                        _ => subst_consts(r, env),
                    };
                    self.note_refs(&x);
                    let mut failed = None;
                    let (v, t) = match self.eval_t(&x, depth, st) {
                        Err(e) if st.is_none() => {
                            failed = Some(e);
                            (0, None)
                        }
                        r => r?,
                    };
                    env[slot].1 = v;
                    env[slot].2 = st.or(t);
                    env[slot].3 = if env[slot].2.is_none() { Some(self.lazy_marker(x, failed)?) } else { None };
                }
                Stmt::Expr(Expr::While(None, condition, body), _) => {
                    while self.const_statement_condition(condition, env, depth + 1)? {
                        CONST_LOOP_STEPS.with(|steps| {
                            let count = steps.get().unwrap_or(0);
                            if count >= 65_536 {
                                return Err("constant evaluation exceeded loop limit".to_string());
                            }
                            steps.set(Some(count + 1));
                            Ok(())
                        })?;
                        self.eval_const_statement_block(body, env, depth + 1)?;
                    }
                }
                Stmt::Expr(Expr::If(condition, yes, no), _) => {
                    if self.const_statement_condition(condition, env, depth + 1)? {
                        self.eval_const_statement_block(yes, env, depth + 1)?;
                    } else if let Some(no) = no {
                        let Expr::Block(None, _, no) = &**no else { return Err("unsupported statement in a const fn".into()) };
                        self.eval_const_statement_block(no, env, depth + 1)?;
                    }
                }
                Stmt::Expr(x, _) => {
                    if let Some(result) = self.const_assert_statement(x, |condition| {
                        self.eval_t(&subst_consts(condition, env), depth + 1, None)
                    }) {
                        result?;
                        continue;
                    }
                    let x = subst_consts(x, env);
                    self.note_refs(&x);
                    self.eval_t(&x, depth + 1, None)?;
                }
                _ => return Err("unsupported statement in a const fn".into()),
            }
        }
        if statement_block { finish(&Expr::Tuple(vec![])) } else { Err("a const fn without a value".into()) }
    }

    fn eval_const_statement_block(&self, block: &crate::parse::Block, env: &mut Vec<(String, i128, Option<It>, Option<crate::parse::Expr>)>, depth: u32) -> R<()> {
        let locals = env.len();
        let result = self.eval_block_in(block, env, depth, false, true, |_| Ok(()));
        env.truncate(locals);
        result
    }

    fn const_statement_condition(&self, condition: &crate::parse::Expr, env: &[(String, i128, Option<It>, Option<crate::parse::Expr>)], depth: u32) -> R<bool> {
        let condition = subst_consts(condition, env);
        self.note_refs(&condition);
        let (value, ty) = self.eval_t(&condition, depth, Some(It::BOOL))?;
        if ty != Some(It::BOOL) {
            return Err("constant condition must be boolean".into());
        }
        Ok(value != 0)
    }

    /// A one-segment type name's primitive integer name, through aliases (`type Lane = i32` -> "i32"); "" for another
    pub fn prim_of_name(&self, n: &str) -> String {
        let mut prim = n.to_string();
        // (a primitive integer's name is that type, not an alias of it: the aliases are the whole program's, and a
        // program's `type u32 = u8;` must not change the prelude's `as u32`, whose cached code does not hash aliases)
        for _ in 0..16 {
            if matches!(prim.as_str(), "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize") {
                break;
            }
            match self.aliases.get(&prim) {
                Some((g, crate::types::TySyn::Named(n))) if g.is_empty() => prim = n.clone(),
                Some((g, crate::types::TySyn::Prim(p))) if g.is_empty() => prim = format!("{p:?}").to_lowercase(),
                _ => break,
            }
        }
        prim
    }

    pub fn signedness_cast_path(&self, path: &crate::parse::Path) -> Option<(Ty, Ty)> {
        let (receiver, method) = match path.segs.as_slice() {
            [receiver, method] if !path.global => (receiver, method),
            [root, module, receiver, method] if matches!(root.name.as_str(), "std" | "core") && module.name == "primitive" => (receiver, method),
            _ => return None,
        };
        if !receiver.args.is_empty() || !method.args.is_empty() {
            return None;
        }
        let ty = Ty::prim(&receiver.name).filter(|t| t.is_int())?;
        let result = match method.name.as_str() {
            "cast_unsigned" if ty.signed() => crate::ast_infer::unsigned_of(ty),
            "cast_signed" if !ty.signed() => crate::ast_infer::signed_of(ty),
            _ => return None,
        };
        Some((ty, result))
    }

    /// `Word::from_ne_bytes(..)` with `type Word = u64;`: the path through the primitive, `u64::from_ne_bytes`, for a
    /// call whose first segment is an alias of one (#265); not a type parameter of env's of that name
    /// (`fn make<Word: Default>() -> Word { Word::default() }`), which is the instance's type
    pub fn prim_alias_path(&self, p: &crate::parse::Path, env: &TyEnv) -> Option<crate::parse::Path> {
        let [ty, _] = &p.segs[..] else { return None };
        // (one lookup for a path that names no alias: this is asked of every two-segment call)
        if p.global || !ty.args.is_empty() || !self.aliases.contains_key(ty.name.as_str()) {
            return None;
        }
        if env.params.iter().any(|(n, _)| *n == ty.name) {
            return None;
        }
        let prim = self.prim_of_name(&ty.name);
        if prim == ty.name || crate::types::Ty::prim(&prim).is_none() {
            return None;
        }
        let mut np = p.clone();
        np.segs[0].name = prim;
        Some(np)
    }

    /// The name of a cast's target type, through aliases of it (`type Lane = i32` -> "i32"); "" for another type
    fn cast_prim(&self, t: &crate::parse::Ty) -> String {
        match t {
            crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => self.prim_of_name(&p.segs[0].name),
            // (`as core::primitive::u16`)
            crate::parse::Ty::Path(None, p)
                if p.segs.len() == 3 && matches!(p.segs[0].name.as_str(), "core" | "std") && p.segs[1].name == "primitive" && p.segs.iter().all(|s| s.args.is_empty()) =>
            {
                p.segs[2].name.clone()
            }
            _ => String::new(),
        }
    }

    fn const_unsafe_hint<'a>(&self, path: &'a crate::parse::Path) -> Option<&'a str> {
        let name = match path.segs.as_slice() {
            [root, hint, function]
                if matches!(root.name.as_str(), "core" | "std") && hint.name == "hint"
                    && !self.has_mods
                    && (!self.use_names.contains(&root.name) || self.std_fn_imports.iter().any(
                        |(_, module, imported)| module == "hint" && imported == &function.name
                    ))
                    && self.const_fn_name(path).is_none() =>
            {
                function.name.as_str()
            }
            [function] if let Some(name @ ("assert_unchecked" | "unreachable_unchecked")) = function.name.strip_prefix("__core_")
                && self.index.get(&function.name).and_then(|&id| self.item_of[id as usize])
                    .is_some_and(|item| item >= self.prelude_from) =>
            {
                name
            }
            _ => return None,
        };
        matches!(name, "assert_unchecked" | "unreachable_unchecked").then_some(name)
    }

    /// Evaluates an integer constant expression of our own syntax tree (the value only: eval_t gives the type too)
    pub fn eval_const(&self, e: &crate::parse::Expr, depth: u32) -> R<i128> {
        Ok(self.eval_t(e, depth, None).map_err(unplaced)?.0)
    }

    fn eval_enum_discriminant(&self, expr: &crate::parse::Expr, ty: Ty) -> R<i128> {
        use crate::parse::Expr;
        if let Expr::Unary(op, operand, _) = strip_parens(expr) && op == "*"
            && let Expr::Index(base, index, _) = strip_parens(operand)
            && let Expr::Repeat(value, length) = strip_parens(base)
            && let Expr::Ref(false, referent) = strip_parens(value)
        {
            let integer = |e: &Expr, ty| -> R<i128> {
                let expect = It::of_ty(ty).ok_or("invalid integer type in discriminant")?;
                if let Expr::Path(None, p) = e && p.segs.len() == 1 {
                    let name = p.segs[0].name.as_str();
                    let &id = self.const_index.get(name).ok_or_else(|| format!("cannot find constant `{name}`"))?;
                    if self.consts[id as usize].stat.is_some()
                        || self.static_ty(e).or_else(|| self.early_syn.get(&id).and_then(|t| self.early_prim_ty(t)).and_then(It::of_ty)) != Some(expect)
                    {
                        return Err(format!("expected a constant of type `{}` (E0308)", expect.name()));
                    }
                }
                let (value, actual) = self.eval_t(e, 0, Some(expect)).map_err(unplaced)?;
                if actual.is_some_and(|it| it != expect) {
                    return Err(format!("expected `{}` in enum discriminant (E0308)", expect.name()));
                }
                Ok(value)
            };
            let value = integer(referent, ty)?;
            let length = integer(length, Ty::Usize)?;
            let element_size = self.size_align(Ty::Ref(false, intern(ty))).0;
            if length > i128::from(i64::MAX) / i128::from(element_size) {
                return Err("array is too large for the target architecture (E0080)".into());
            }
            let index = integer(index, Ty::Usize)?;
            if index >= length {
                return Err(format!("index out of bounds: the length is {length} but the index is {index} (E0080)"));
            }
            return Ok(value);
        }
        self.eval_const_as(expr, ty)
    }

    /// e's value as type t (an integer type: unsuffixed literals in e are t's, the value is wrapped to t)
    pub fn eval_const_as(&self, e: &crate::parse::Expr, t: Ty) -> R<i128> {
        self.eval_const_placed(e, t).map_err(unplaced)
    }

    /// eval_const_as of e parsed at its place in the source: an E0080 of an operation in e has its place, the start
    /// of the operation and of its operator (`1:15:1:23: attempt to compute ..`); one in a constant e reads has none
    pub fn eval_const_placed(&self, e: &crate::parse::Expr, t: Ty) -> R<i128> {
        let it = It::of_ty(t);
        let (v, _) = self.eval_t(e, 0, it)?;
        Ok(it.map_or(v, |it| it.wrap(v)))
    }

    /// The value of a trait's default const `tr::last` for the type named ty, where ty has an impl of the trait (one
    /// const of it under `ty as tr::`), with `Self` as ty
    fn trait_default_const(&self, ty: &str, last: &str, depth: u32) -> Option<R<(i128, Option<It>)>> {
        if depth > 64 {
            return Some(Err(format!("cycle while evaluating constant `{ty}::{last}`")));
        }
        // (the traits are not known yet where a struct's layout asks: a const `Tr::last` whose owner ty has an impl of)
        let mut found = None;
        let suffix = format!("::{last}");
        for (k, &ci) in &self.const_index {
            let Some(tr) = k.strip_suffix(suffix.as_str()).filter(|t| !t.contains("::") && !t.contains(' ') && *t != ty) else { continue };
            let pre = format!("{ty} as {tr}::");
            if self.const_index.keys().any(|k| k.starts_with(&pre)) {
                if found.is_some() {
                    return None;
                }
                found = Some(ci);
            }
        }
        let ci = found?;
        let c = &self.consts[ci as usize];
        if c.expr.trim().is_empty() {
            return None;
        }
        let text = crate::parse::rewrite_tokens(&c.expr, &mut |k, toks| (toks[k].text == "Self").then(|| ty.to_string())).unwrap_or_else(|| c.expr.clone());
        let e = match crate::parse::parse_expr(&text) {
            Ok(e) => e,
            Err(e) => return Some(Err(e)),
        };
        let decl = It::of_ty(c.ty);
        Some(self.eval_t(&e, depth + 1, decl).map(|(v, t)| match decl {
            Some(it) => (it.wrap(v), Some(it)),
            None => (v, t),
        }))
    }

    /// Parse an associated constant in the context of its declaring implementation.
    pub(crate) fn const_initializer(&self, name: &str, text: &str) -> R<crate::parse::Expr> {
        if !text.contains("Self") {
            return crate::parse::parse_expr(text);
        }
        // (`Self` as a type argument in an associated const of a type without parameters, `impl Group { const WIDTH:
        //  usize = size_of::<Self>(); }` (hashbrown): that type)
        let owned;
        let text = match self.const_self_name(name) {
            Some(o) => {
                owned = crate::parse::rewrite_tokens(text, &mut |k, toks| (toks[k].text == "Self" && k > 0 && toks[k - 1].text == "<").then(|| o.clone()));
                owned.as_deref().unwrap_or(text)
            }
            None => text,
        };
        // (and `Self::M` / `Self::f(..)` in it, of a type with parameters too: the owner's, by name)
        let pathed;
        let text = match name.rsplit_once("::").and_then(|(owner, _)| self_paths_as(text, owner)) {
            Some(t) => {
                pathed = t;
                &pathed
            }
            None => text,
        };
        crate::parse::parse_expr(text)
    }

    /// A constant's value and its integer type, wrapped to the type it is declared with (`const X: i8 = -1`)
    fn const_int_t(&self, name: &str, depth: u32) -> R<(i128, Option<It>)> {
        if depth > 64 {
            return Err(format!("cycle while evaluating constant `{name}`"));
        }
        // (another owner's constant, under the bindings of a generic constant's instance: evaluated without them, as
        // its own type parameters are not the ones bound (`Inner::<u8>::X` named by `OffsetHelper<T>`'s))
        let other = CONST_TY_PARAMS.with(|b| {
            let b = b.borrow();
            !b.1.is_empty() && name.rsplit_once("::").map_or("", |x| x.0) != b.0
        });
        if other {
            let saved = CONST_TY_PARAMS.with(|b| b.replace((String::new(), Vec::new())));
            let r = self.const_int_t(name, depth);
            CONST_TY_PARAMS.with(|b| b.replace(saved));
            return r;
        }
        let Some(&ci) = self.const_index.get(name) else {
            return Err(format!("cannot find constant `{name}`"));
        };
        let e = self.const_initializer(name, &self.consts[ci as usize].expr)?;
        // (evaluated as the declared type: an unsuffixed literal is one (`const M: u8 = !0;` is 255), and
        // `const A: u8 = 255 + 1;` overflows)
        let decl = It::of_ty(self.consts[ci as usize].ty);
        // (its places are in its initializer's text, not the source's)
        let (v, t) = self.eval_t(&e, depth + 1, decl).map_err(|e| {
            if e.ends_with("(E0080)") {
                CONST_ERROR_ROOT.with(|root| {
                    if root.get() == Some(None) { root.set(Some(Some(ci))); }
                });
            }
            unplaced(e)
        })?;
        Ok(match decl {
            Some(it) => (it.wrap(v), Some(it)),
            None => (v, t),
        })
    }

    /// Execute a unit-valued assertion in a const block.
    pub(crate) fn const_assert_statement(
        &self, expr: &crate::parse::Expr,
        evaluate: impl FnOnce(&crate::parse::Expr) -> R<(i128, Option<It>)>,
    ) -> Option<R<()>> {
        let crate::parse::Expr::Macro(path, group, span) = expr else { return None };
        let name = match path.segs.as_slice() {
            [name] if !path.global => name,
            [owner, name] if matches!(owner.name.as_str(), "std" | "core") && owner.args.is_empty() => name,
            _ => return None,
        };
        if !name.args.is_empty() || !matches!(name.name.as_str(), "assert" | "debug_assert") {
            return None;
        }
        let args = crate::ast_closure::macro_args_in(group, span.at)?;
        let condition = args.first()?;
        if self.opt && name.name == "debug_assert" {
            return Some(Ok(()));
        }
        Some(match evaluate(condition) {
            Ok((value, Some(ty))) if ty == It::BOOL && value != 0 => Ok(()),
            Ok((_, Some(ty))) if ty == It::BOOL => Err(placed_at("assertion failed (E0080)".to_string(), span.start)),
            Ok(_) => Err("assertion expects a boolean constant".into()),
            Err(error) => Err(error),
        })
    }

    /// Evaluates the compile-time failure of a built-in panic or assertion.
    /// Macro expansion has already resolved user macro names in the initializer.
    #[cold]
    pub fn const_macro_failure(&self, e: &crate::parse::Expr, depth: u32) -> Option<String> {
        use crate::parse::Expr;
        let Expr::Macro(path, group, span) = e else { return None };
        if depth > 64 || !path.segs.iter().all(|seg| seg.args.is_empty()) {
            return None;
        }
        let name = match path.segs.as_slice() {
            [name] if !path.global => name.name.as_str(),
            [owner, name] if matches!(owner.name.as_str(), "std" | "core") => name.name.as_str(),
            _ => return None,
        };
        let default = match name {
            "panic" => "explicit panic",
            "unreachable" => "internal error: entered unreachable code",
            "unimplemented" => "not implemented",
            "todo" => "not yet implemented",
            "assert" => "",
            _ => return None,
        };
        let args = crate::ast_closure::macro_args(group)?;
        let error = |message| placed_at(message, span.start);
        if name == "assert" {
            let [condition] = args.as_slice() else { return None };
            return match self.eval_t(condition, depth + 1, None) {
                Ok((0, Some(ty))) if ty == It::BOOL => Some(error("assertion failed (E0080)".to_string())),
                Err(e) if e.ends_with("(E0080)") && is_bool_expr(condition) => Some(error(unplaced(e))),
                _ => None,
            };
        }
        let message = match args.as_slice() {
            [] => default.to_string(),
            [Expr::Lit(text, _)] => {
                let (byte, bytes) = crate::ast_consteval::str_lit(text)?;
                let text = String::from_utf8(bytes).ok()?;
                if byte || text.contains(['{', '}']) {
                    return None;
                }
                if name == "panic" { text } else { format!("{default}: {text}") }
            }
            _ => return None,
        };
        Some(error(format!("evaluation panicked: {message} (E0080)")))
    }

    fn const_unit_variant(&self, path: &crate::parse::Path) -> Option<(u32, usize)> {
        let (id, variant) = self.variant_by_p(&PPath::of(path), None)?;
        matches!(self.structs[id as usize].variants[variant].kind, VariantKind::Unit).then_some((id, variant))
    }

    fn const_unit_variant_value(&self, value: &crate::parse::Expr, depth: u32) -> Option<(u32, crate::parse::Expr)> {
        use crate::parse::Expr;
        if depth > 64 {
            return None;
        }
        let Expr::Path(None, path) = strip_parens(value) else { return None };
        if let Some((owner, _)) = self.const_unit_variant(path) {
            return Some((owner, value.clone()));
        }
        let index = match path.segs.as_slice() {
            [name] if !path.global && name.args.is_empty() => *self.const_index.get(&name.name)?,
            _ => crate::ast_consteval::assoc_const(self, path)?.0,
        };
        let constant = &self.consts[index as usize];
        if constant.stat.is_some() {
            return None;
        }
        let initializer = self.const_initializer(&constant.name, &constant.expr).ok()?;
        let (owner, variant) = self.const_unit_variant_value(&initializer, depth + 1)?;
        let declared = Ty::Struct(owner);
        let matches = constant.ty == declared || constant.ty == Ty::Unit
            && self.early_syn.get(&index).is_some_and(|syn| match syn {
                TySyn::Named(name) if name == "Self" => self.const_self_name(&constant.name)
                    .is_some_and(|name| self.struct_index.get(&name) == Some(&owner)),
                TySyn::Named(name) => self.struct_index.get(name) == Some(&owner) || self.alias_adt(name) == Some(owner),
                _ => false,
            });
        matches.then_some((owner, variant))
    }

    fn const_enum_pattern(&self, pattern: &crate::parse::Pat, value: (u32, usize)) -> Option<bool> {
        use crate::parse::Pat;
        match pattern {
            Pat::Wild => Some(true),
            Pat::Path(path) => self.const_unit_variant(path).filter(|variant| variant.0 == value.0).map(|variant| variant == value),
            Pat::Or(alternatives, _) => alternatives.iter().try_fold(false, |matched, pat| {
                self.const_enum_pattern(pat, value).map(|hit| matched || hit)
            }),
            _ => None,
        }
    }

    /// Evaluate an inherent scalar const method on a unit variant, including during layout.
    fn const_unit_variant_method(
        &self, receiver: &crate::parse::Expr, method: &str, depth: u32, at: crate::parse::Pos,
    ) -> Option<R<(i128, Option<It>)>> {
        use crate::parse::Expr;
        let (owner, variant) = self.const_unit_variant_value(receiver, depth + 1)?;
        let definition = &self.structs[owner as usize];
        if !definition.generics.is_empty() {
            return None;
        }
        let name = format!("{}::{method}", definition.name);
        let (parameters, body) = self.const_fns.get(&name)?;
        let [parameter] = parameters.as_slice() else { return None };
        if parameter != "self" {
            return None;
        }
        let (_, result) = self.const_fn_tys.get(&name)?;
        let kind = It::of_name(&self.prim_of_name(result))?;
        Some((|| {
            let Expr::Block(_, _, block) = crate::parse::parse_expr(body)? else { return Err("unsupported const fn".into()) };
            let mut environment = vec![(parameter.clone(), 0, None, Some(variant))];
            let (value, _) = self.eval_block_env(&block, &mut environment, depth + 1, Some(kind), true)
                .map_err(|error| placed_at(unplaced(error), at))?;
            Ok((kind.wrap(value), Some(kind)))
        })())
    }

    /// Check a constructor's integer literal before the evaluator truncates it to the parameter's width.
    fn const_constructor_arg(&self, expression: &crate::parse::Expr, kind: It, depth: u32) -> R<i128> {
        use crate::parse::Expr;
        let (literal, negative) = match strip_parens(expression) {
            Expr::Unary(op, operand, _) if op == "-" => (strip_parens(operand), true),
            other => (other, false),
        };
        let mismatch = "mismatched argument type in constant constructor";
        if let Expr::Lit(text, pos) = literal {
            if text.starts_with('\'') {
                return Err(placed_at(mismatch.into(), *pos));
            }
            if text.starts_with(|c: char| c.is_ascii_digit()) && let Some(magnitude) = lit_int(text).map(|v| v as u128) {
                let written = self.static_ty(literal).unwrap_or(kind);
                if written.name() != kind.name() || negative && !kind.signed {
                    return Err(placed_at(mismatch.into(), *pos));
                }
                let limit = if kind.signed { (1u128 << (kind.bits - 1)) - 1 + u128::from(negative) }
                    else if kind.bits == 128 { u128::MAX } else { (1u128 << kind.bits) - 1 };
                if magnitude > limit && !self.allow_overflowing_literals {
                    return Err(placed_at(format!("literal out of range for `{}`", kind.name()), *pos));
                }
                let value = magnitude as i128;
                return Ok(kind.wrap(if negative { value.wrapping_neg() } else { value }));
            }
        }
        let (value, actual) = self.eval_t(expression, depth, Some(kind))?;
        if actual.is_some_and(|actual| actual.name() != kind.name()) {
            return Err(mismatch.into());
        }
        Ok(value)
    }

    /// Evaluate a scalar const method on a tuple struct returned by a const constructor.
    fn const_constructed_tuple_method(
        &self, receiver: &crate::parse::Expr, method: &str, depth: u32, at: crate::parse::Pos,
    ) -> Option<R<(i128, Option<It>)>> {
        use crate::parse::{Expr, Path, Ty as ParseTy};
        let Expr::Call(ctor, values) = strip_parens(receiver) else { return None };
        let Expr::Path(None, path) = strip_parens(ctor) else { return None };
        let [owner, constructor] = path.segs.as_slice() else { return None };
        if path.global || !constructor.args.is_empty() {
            return None;
        }
        let group = self.const_fn_specializations.get(&format!("{}::{method}", owner.name))?;
        let ctor_name = format!("{}::{}", owner.name, constructor.name);
        let header = self.const_constructors.get(&ctor_name)?;
        let (parameters, ctor_body) = self.const_fns.get(&ctor_name)?;
        let explicit = if owner.args.is_empty() {
            if group.inherent_definitions != 1 { return None; }
            None
        } else {
            let syntax = ParseTy::Path(None, Path { segs: vec![owner.clone()], ..path.clone() });
            Some(self.resolve(&crate::ast_types::tysyn(&syntax, None).ok()?).ok()?)
        };
        let mut candidates = group.functions.iter().filter_map(|(owner, key)| {
            let receiver = self.resolve(owner).ok()?;
            explicit.is_none_or(|want| want == receiver).then_some((receiver, key))
        });
        let (target @ Ty::Struct(sid), key) = candidates.next()? else { return None };
        let definition = &self.structs[sid as usize];
        let fields = &definition.fields;
        if candidates.next().is_some() || definition.is_enum || fields.is_empty()
            || fields.iter().enumerate().any(|(i, (name, _, _))| name.parse::<usize>() != Ok(i))
        {
            return None;
        }
        let (method_params, method_body) = self.const_fns.get(key)?;
        if method_params.as_slice() != ["self"] {
            return None;
        }
        let (_, result) = self.const_fn_tys.get(key)?;
        let result = if result == "bool" { It::BOOL } else { It::of_name(&self.prim_of_name(result))? };
        let names: Vec<_> = header.generics.iter().map(String::as_str).collect();
        let mut types = vec![None; names.len()];
        let template = self.resolve_g(&header.owner, &names).ok()?;
        if !self.match_ty_exact(template, target, &mut types) {
            return None;
        }
        let types = types.into_iter().collect::<Option<Vec<_>>>()?;
        let kinds = header.params.iter().map(|ty| It::of_ty(self.subst(self.resolve_g(ty, &names).ok()?, &types)))
            .collect::<Option<Vec<_>>>()?;
        Some((|| {
            if values.len() != parameters.len() || kinds.len() != parameters.len() {
                return Err("wrong number of arguments in a constant call".into());
            }
            let mut env = vec![];
            for ((name, value), kind) in parameters.iter().zip(values).zip(kinds) {
                let value = self.const_constructor_arg(value, kind, depth + 1)?;
                env.push((name.clone(), value, Some(kind), None));
            }
            let Expr::Block(_, _, ctor) = crate::parse::parse_expr(ctor_body)? else { return Err("unsupported const fn".into()) };
            let tuple = self.eval_block_with(&ctor, &mut env, depth + 1, None, true, |tail| {
                let Expr::Call(ctor, values) = strip_parens(tail) else { return Err("unsupported constant tuple constructor".into()) };
                if !matches!(strip_parens(ctor), Expr::Path(None, p)
                    if !p.global && matches!(p.segs.as_slice(), [segment] if segment.name == owner.name && segment.args.is_empty()))
                    || values.len() != fields.len()
                {
                    return Err("unsupported constant tuple constructor".into());
                }
                let mut tuple = Vec::with_capacity(values.len());
                for (value, (_, ty, _)) in values.iter().zip(fields) {
                    let kind = It::of_ty(*ty).ok_or("unsupported constant tuple field type")?;
                    let (number, actual) = self.eval_t(value, depth + 1, Some(kind))?;
                    if actual.is_some_and(|actual| actual.name() != kind.name()) {
                        return Err("mismatched field type in constant constructor".into());
                    }
                    tuple.push(typed_lit(number, Some(kind), crate::parse::expr_pos(value)));
                }
                Ok(Expr::Tuple(tuple))
            })?;
            let Expr::Block(_, _, body) = crate::parse::parse_expr(method_body)? else { return Err("unsupported const fn".into()) };
            let mut env = vec![("self".to_string(), 0, None, Some(tuple))];
            let (value, actual) = self.eval_block_env(&body, &mut env, depth + 1, Some(result), true)
                .map_err(|error| placed_at(unplaced(error), at))?;
            if actual.is_some_and(|actual| actual.name() != result.name()) {
                return Err("mismatched return type in constant method".into());
            }
            Ok((result.wrap(value), Some(result)))
        })())
    }

    /// A constant expression's value and its scalar type, when it has one (a bool, a suffixed literal, a cast, a typed
    /// constant, `u8::MAX`; an unsuffixed literal has none and takes the other operand's). A typed value is held in
    /// its type's range (a u128 as its bit pattern), and arithmetic on it is checked as rustc's: past the type is an
    /// error, `!` and `<<` keep its bits (`!0u8` is 255, so `!0u8 as u16` is 255)
    pub(crate) fn eval_t(&self, e: &crate::parse::Expr, depth: u32, want: Option<It>) -> R<(i128, Option<It>)> {
        self.eval_t_in(e, depth, want, None)
    }

    fn eval_t_in(&self, e: &crate::parse::Expr, depth: u32, want: Option<It>, env: Option<&TyEnv>) -> R<(i128, Option<It>)> {
        let eval = |e, depth, want| self.eval_t_in(e, depth, want, env);
        use crate::parse::Expr;
        let un = |v: i128| Ok((v, None));
        let boolean = |value: bool| Ok((i128::from(value), Some(It::BOOL)));
        match e {
            Expr::Lit(t, _) if t == "true" || t == "false" => boolean(t == "true"),
            Expr::Lit(t, _) => {
                let v = lit_int(t).ok_or("not an integer constant")?;
                // (a suffix that is a type's: `255u8`, `1_i64`; not a float's)
                let it = ["u128", "i128", "usize", "isize", "u64", "i64", "u32", "i32", "u16", "i16", "u8", "i8"]
                    .iter()
                    .find(|x| t.ends_with(*x) && !t.starts_with('\'') && !t.starts_with('"') && !t.starts_with('b'))
                    .and_then(|x| It::of_name(x))
                    // (a byte literal is a u8: `b'\x01'`)
                    .or_else(|| t.starts_with("b'").then(|| It::U8));
                // (unsuffixed: the type the context wants, `const M: u8 = 255`)
                Ok(match it.or(want) {
                    Some(it) => (it.wrap(v), Some(it)),
                    None => (v, None),
                })
            }
            Expr::Macro(..) => Err(self.const_macro_failure(e, depth).unwrap_or_else(|| "unsupported expression in constant".to_string())),
            Expr::Paren(x) => eval(x, depth, want),
            // (an integer `as` wraps to its type, as rustc's: `4294967297u64 as i32` is 1; another type keeps the value)
            Expr::Cast(x, t) => {
                let target = self.cast_prim(t);
                let it = It::of_name(&target);
                if it.is_none() && crate::ast_consteval::PROMOTING_REFERENCE.get() {
                    return Err("noninteger scalar cast needs ordinary constant lowering".into());
                }
                if target == "usize" && let Some(v) = self.eval_cast_bool_method(x, depth) {
                    return Ok((v?, it));
                }
                let (v, _) = eval(x, depth, None)?;
                Ok(match it {
                    Some(it) => (it.wrap(v), Some(it)),
                    None => (v, None),
                })
            }
            // (`{ 3 }` / `{ let x = ..; }` is not: a block of one expression; `if c { a } else { b }`)
            Expr::Block(None, _, b) => match b.stmts.as_slice() {
                [crate::parse::Stmt::Expr(x, false)] => eval(x, depth, want),
                _ => self.eval_block_env(b, &mut vec![], depth + 1, want, false),
            },
            Expr::Ref(false, x) => eval(x, depth, want),
            Expr::If(c, t, Some(els)) => {
                let tail = |b: &crate::parse::Block| match b.stmts.as_slice() {
                    [crate::parse::Stmt::Expr(x, false)] => Some(x.clone()),
                    _ => None,
                };
                // (of this text: eval_t, which keeps an E0080's place, not eval_const)
                let c = eval(c, depth, None)?.0;
                let x = tail(t).ok_or("unsupported expression in constant")?;
                // (both arms are one type: `if true { !0 } else { 1u8 }` is a u8's !0; the other arm is not evaluated)
                let want = want.or_else(|| self.static_ty(&x)).or_else(|| self.static_ty(els));
                if c != 0 { eval(&x, depth, want) } else { eval(els, depth, want) }
            }
            Expr::Match(scrutinee, arms) if arms.iter().all(|arm| arm.guard.is_none() && const_scalar_pattern(&arm.pat)) => {
                let variant = match strip_parens(scrutinee) {
                    Expr::Path(None, path) => self.const_unit_variant(path),
                    _ => None,
                };
                let mut selected = None;
                if let Some(variant) = variant {
                    for arm in arms {
                        let hit = self.const_enum_pattern(&arm.pat, variant).ok_or("unsupported match in constant")?;
                        if hit && selected.is_none() { selected = Some(arm); }
                    }
                } else if arms.iter().all(|arm| const_bool_pattern(&arm.pat, false).is_some()) {
                    let (value, ty) = eval(scrutinee, depth + 1, None)?;
                    if ty != Some(It::BOOL) {
                        return Err("unsupported match in constant".into());
                    }
                    selected = arms.iter().find(|arm| const_bool_pattern(&arm.pat, value != 0) == Some(true));
                } else {
                    return Err("unsupported match in constant".into());
                }
                let arm = selected.ok_or("non-exhaustive match in constant")?;
                let want = want.or_else(|| arms.iter().find_map(|candidate| self.static_ty(&candidate.body)));
                eval(&arm.body, depth + 1, want)
            }
            // (an untyped local of a block: its expression at the wanted type, once per type)
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name.starts_with("__zust_lazy_") => {
                let id: u64 = p.segs[0].name["__zust_lazy_".len()..].parse().map_err(|_| "bad local")?;
                let (x, hit) = LAZY.with(|l| {
                    let l = l.borrow();
                    let (x, memo, ..) = l.1.get(&id).ok_or("a local out of its block")?;
                    R::Ok((x.clone(), memo.iter().find(|m| m.0 == want).map(|m| m.1.clone())))
                })?;
                if let Some(r) = hit {
                    return r;
                }
                // (an earlier local only, so no cycle: the same depth, or a long chain would hit the limit)
                let r = eval(&x, depth, want);
                LAZY.with(|l| {
                    if let Some(e) = l.borrow_mut().1.get_mut(&id) {
                        e.1.push((want, r.clone()));
                    }
                });
                r
            }
            Expr::Path(None, p) if p.segs.len() == 1 && (p.segs[0].name == "true" || p.segs[0].name == "false") => boolean(p.segs[0].name == "true"),
            Expr::Call(function, args)
                if let (Expr::Path(None, path), [Expr::Lit(input, _), radix]) = (strip_parens(function), args.as_slice())
                    && let [integer, method] = path.segs.as_slice()
                    && !path.global && Ty::from_suffix(&integer.name).is_some_and(Ty::is_int)
                    && !self.aliases.contains_key(&integer.name) && !self.struct_index.contains_key(&integer.name)
                    && method.name == "from_str_radix" && integer.args.is_empty() && method.args.is_empty()
                    && crate::ast_consteval::str_lit(input).is_some_and(|(bytes, _)| !bytes)
                    && let Ok((radix, radix_type)) = eval(radix, depth + 1, It::of_ty(Ty::U32))
                    && radix_type.is_none_or(|ty| Some(ty) == It::of_ty(Ty::U32))
                    && !(2..=36).contains(&radix) =>
            {
                Err(placed_at("radix must lie in the range `[2, 36]` (E0080)".into(), path.pos))
            }
            // (`usize::max_value()`: the type's `MAX`, getrandom's `const FD_UNINIT: usize = usize::max_value();` (#265))
            Expr::Call(f, args) if let Some((ty, big_endian, bytes)) = self.const_from_bytes(f, args) =>
            {
                if bytes.len() != (ty.bits / 8) as usize {
                    return Err("invalid byte array length for integer conversion".into());
                }
                let mut values = [0; 16];
                for (slot, byte) in values.iter_mut().zip(bytes) {
                    let (value, actual) = eval(byte, depth + 1, Some(It::U8))?;
                    if actual != Some(It::U8) {
                        return Err("integer conversion requires an array of bytes".into());
                    }
                    *slot = value as u8;
                }
                if big_endian {
                    values[..bytes.len()].reverse();
                }
                // The supported targets store integers in little-endian order.
                Ok((ty.wrap(i128::from_le_bytes(values)), Some(ty)))
            }
            Expr::Call(f, args) if crate::parse::int_bound_call(f, args).is_some() => {
                let (t, k) = crate::parse::int_bound_call(f, args).unwrap();
                self.prim_const_t(t, k)
            }
            // (`size_of::<T>()` / `align_of::<T>()` of a primitive, a pointer or an alias of one: an array length in
            //  libc 0.2, `[u8; 128 - 2 * size_of::<c_int>()]`. Other types by their layout, below)
            Expr::Call(f, args)
                if args.is_empty()
                    && matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "size_of" | "align_of") && s.args.len() == 1)
                        // (a program's own fn named size_of / align_of is not core's: a `const fn` without type parameters is
                        //  called as itself below; a generic one is not evaluated here, as before, rather than taken for core's)
                        && !(p.segs.len() == 1 && (self.const_fns.contains_key(p.segs[0].name.as_str()) || self.index.contains_key(p.segs[0].name.as_str())))) =>
            {
                let Expr::Path(None, p) = &**f else { unreachable!() };
                let seg = p.segs.last().unwrap();
                let crate::parse::GArg::Ty(t) = &seg.args[0] else { return Err("size_of needs a type".into()) };
                // (a pointer to a slice, a str or a trait object is two words; its alignment is one word's)
                // (and to a struct with an unsized tail (`*const Tail<[u8]>`), by its resolved type)
                let fat = |i: &crate::parse::Ty| {
                    matches!(i, crate::parse::Ty::Slice(_) | crate::parse::Ty::Dyn(_))
                        || matches!(i, crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "str")
                        || (matches!(i, crate::parse::Ty::Path(None, _))
                            && crate::ast_types::tysyn(i, None).ok().and_then(|syn| self.resolve_const_ty(&syn)).is_some_and(|t| t.is_unsized()))
                };
                let size = match t {
                    crate::parse::Ty::Ptr(_, i) | crate::parse::Ty::Ref(_, _, i) if fat(i) => Some(if seg.name == "align_of" { 8 } else { 16 }),
                    crate::parse::Ty::Ptr(..) | crate::parse::Ty::Ref(..) => Some(8),
                    crate::parse::Ty::Tuple(v) if v.is_empty() => Some(0),
                    crate::parse::Ty::Path(None, tp) if tp.segs.len() == 1 && tp.segs[0].args.is_empty() => {
                        // (C's types of core::ffi, `c_int`: their primitive, as in a signature (libc 0.2's
                        //  `4 * size_of::<c_int>()` in glibc's `__PTHREAD_MUTEX_INITIALIZER`))
                        let prim = self.prim_of_name(&tp.segs[0].name);
                        let prim = match crate::ast_types::ffi_alias(&prim) {
                            Some(t) if !self.struct_index.contains_key(prim.as_str()) => format!("{t:?}").to_lowercase(),
                            _ => prim,
                        };
                        match prim.as_str() {
                            "u8" | "i8" | "bool" => Some(1),
                            "u16" | "i16" => Some(2),
                            "u32" | "i32" | "f32" | "char" => Some(4),
                            "u64" | "i64" | "f64" | "usize" | "isize" => Some(8),
                            "u128" | "i128" => Some(16),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                // (on x86-64 these types' alignment is their size, except the empty tuple's, which is 1)
                let v = match size {
                    Some(0) if seg.name == "align_of" => 1,
                    Some(n) => n,
                    // (another type, once its layout is known: a struct or enum of the program's or the prelude's,
                    //  `NonNull<u8>`, an array of one (#373))
                    None => match crate::ast_types::tysyn(t, None).ok().and_then(|syn| self.resolve_const_ty(&syn)).and_then(|ty| self.known_size_align(ty, 0)) {
                        Some((sz, al)) => (if seg.name == "align_of" { al.max(1) } else { sz }) as i128,
                        None => return Err(format!("cannot evaluate `{}::<{}>()` in a constant", seg.name, crate::parse::ty_text(t))),
                    },
                };
                // (both return a usize: `size_of::<u64>().leading_zeros()` counts 64 bits)
                Ok((v, It::of_name("usize")))
            }
            Expr::Call(function, args) if let Expr::Path(None, path) = &**function
                && let Some(name) = self.const_unsafe_hint(path)
            => {
                match (name, args.as_slice()) {
                    ("unreachable_unchecked", []) => Err(placed_at("entering unreachable code (E0080)".into(), path.pos)),
                    ("assert_unchecked", [condition]) => {
                        let (value, ty) = eval(condition, depth + 1, None)?;
                        if ty != Some(It::BOOL) {
                            return Err("assert_unchecked expects a boolean constant".into());
                        }
                        if value == 0 {
                            return Err(placed_at("`assume` called with `false` (E0080)".into(), path.pos));
                        }
                        Ok((0, None))
                    }
                    _ => Err("wrong number of arguments in a constant call".into()),
                }
            }
            Expr::Call(function, args)
                if let (Expr::Path(None, path), [arg]) = (&**function, args.as_slice())
                    && let Some((input, output)) = self.signedness_cast_path(path)
            => {
                let from = It::of_ty(input).unwrap();
                let to = It::of_ty(output).unwrap();
                let (value, inferred) = eval(arg, depth + 1, Some(from))?;
                if inferred.is_some_and(|ty| ty != from) {
                    return Err(format!("expected `{}` for integer cast", from.name()));
                }
                Ok((to.wrap(value), Some(to)))
            }
            // A scalar const function's body with its parameters bound.
            Expr::Call(f, args) if let Expr::Path(None, p) = strip_parens(f)
                && let Some(name) = self.const_fn_name(p)
            => {
                if depth > 48 {
                    return Err("constant evaluation recursed too deeply".into());
                }
                let (ps, body) = self.const_fns[name].clone();
                if ps.len() != args.len() {
                    return Err("wrong number of arguments in a constant call".into());
                }
                // (its parameters and result are its signature's integer types: `const fn flip(x: u8) -> u8 { !x >> 4 }`
                // shifts a u8; a parameter or result of another type is untyped)
                let (pts, rt) = self.const_fn_tys.get(name).cloned().unwrap_or_default();
                let int_of = |n: &str| It::of_name(&self.prim_of_name(n));
                let mut env: Vec<(String, i128, Option<It>, Option<crate::parse::Expr>)> = vec![];
                for (k, (n, a)) in ps.iter().zip(args).enumerate() {
                    let param = pts.get(k);
                    let pt = param.and_then(|t| int_of(t));
                    if param.is_some_and(|t| t == "&str") {
                        let Some((crate::ast_consteval::ConstStringKind::Str, bytes)) = crate::ast_consteval::const_string_bytes(self, a, depth + 1) else {
                            return Err("unsupported string argument in a constant call".into());
                        };
                        let text = String::from_utf8(bytes).map_err(|_| "invalid UTF-8 in a string constant")?;
                        env.push((n.clone(), 0, None, Some(Expr::Lit(format!("{text:?}"), p.pos))));
                        continue;
                    }
                    // Keep unit variants as paths so a match compares the variant's enum and identity.
                    if pt.is_none() && let Some(param) = param
                        && let Expr::Path(None, path) = strip_parens(a)
                        && let Some((id, _)) = self.const_unit_variant(path)
                        && (self.struct_index.get(param) == Some(&id) || self.alias_adt(param) == Some(id))
                    {
                        env.push((n.clone(), 0, None, Some(a.clone())));
                        continue;
                    }
                    let (v, t) = eval(a, depth + 1, pt)?;
                    let t = pt.or(t);
                    env.push((n.clone(), t.map_or(v, |it| it.wrap(v)), t, None));
                }
                let b = crate::parse::parse_expr(&body)?;
                let Expr::Block(_, _, b) = b else { return Err("unsupported const fn".into()) };
                let rt = int_of(&rt);
                // (its places are in the body's text, not the source's: an E0080 there is at the call, as rustc's
                // `evaluation of `X` failed inside this call`)
                let (v, t) = self.eval_block_env(&b, &mut env, depth + 1, rt.or(want), true).map_err(|e| placed_at(unplaced(e), p.pos))?;
                match rt.or(t).or(want) {
                    Some(it) => Ok((it.wrap(v), Some(it))),
                    None => un(v),
                }
            }
            // (`X[0]` / `T.1` of a const array, byte string, tuple or struct)
            Expr::Index(b, i, sp) => {
                // The array literal is initialized before its index is evaluated.
                if let Expr::Array(elements) = strip_parens(b) {
                    let element_ty = want.or_else(|| elements.iter().find_map(|element| self.static_ty(element)));
                    let mut values = Vec::with_capacity(elements.len());
                    for element in elements {
                        let value = eval(element, depth + 1, element_ty);
                        // Keep checking later elements if this evaluator does not
                        // handle one. A definite const error applies even when
                        // its element is not selected.
                        if let Err(error) = &value && const_eval_err(error) {
                            return value;
                        }
                        values.push(value);
                    }
                    let index = usize::try_from(eval(i, depth, None)?.0).map_err(|_| "invalid array index in constant")?;
                    return values.into_iter().nth(index).unwrap_or_else(|| Err(placed_at(
                        format!("index out of bounds: the length is {} but the index is {index} (E0080)", elements.len()),
                        sp.start,
                    )));
                }
                let (part, other, ty) = self.const_index_part(b, i, *sp, depth)?;
                // (an element of a typed constant array is its element type: `const A: [u8; 1] = [!0]`)
                let et = match ty {
                    Some(Ty::Array(e, _)) => It::of_ty(*e),
                    _ => self.early_part_ty(b, None),
                };
                // (a part of another constant has its places in that constant's text; one of an array written here,
                // `[255u8 + 1][0]`, in this one)
                let r = eval(&part, depth + 1, want.or(et));
                if other { r.map_err(unplaced) } else { r }
            }
            Expr::Field(b, f, _) => {
                let (part, other) = self.const_field(b, f, depth)?;
                // (a field of a typed constant is its field's type: `const T: (u8,) = (!0,)`)
                let ft = match self.const_ty_of(b) {
                    Some(Ty::Struct(id)) => {
                        let sd = &self.structs[id as usize];
                        sd.fields.iter().find(|x| &x.0 == f).map(|x| x.1).and_then(It::of_ty)
                    }
                    _ => self.early_part_ty(b, f.parse::<usize>().ok()),
                };
                let r = eval(&part, depth + 1, want.or(ft));
                if other { r.map_err(unplaced) } else { r }
            }
            // (`-` of a literal is the negative literal: `-128i8` is i8::MIN, and so is `-(128i8)`; `-i8::MIN` overflows)
            Expr::Unary(op, x, _) if op == "-" && matches!(strip_parens(x), Expr::Lit(..)) => {
                let Expr::Lit(t, _) = strip_parens(x) else { unreachable!() };
                let raw = lit_int(t).ok_or("not an integer constant")?;
                let (_, it) = eval(x, depth, want)?;
                match it {
                    Some(it) if it == It::BOOL => Err("unsupported negation of a boolean constant".into()),
                    // (`-170141183460469231731687303715884105728i128` is i128::MIN: its magnitude wrapped to MIN)
                    Some(it) if it.signed && it.bits == 128 && raw == i128::MIN => Ok((i128::MIN, Some(it))),
                    Some(it) => Ok((it.check(raw.checked_neg().filter(|_| (it.signed || raw == 0) && raw >= 0))?, Some(it))),
                    None => un(raw.wrapping_neg()),
                }
            }
            Expr::Unary(op, x, sp) => {
                if op == "*" && let Some(pointee) = self.const_array_pointee(x, *sp, depth + 1) {
                    let (part, other, element) = pointee?;
                    let result = eval(&part, depth + 1, It::of_ty(element).or(want));
                    return if other { result.map_err(unplaced) } else { result };
                }
                let (v, t) = eval(x, depth, want)?;
                match (op.as_str(), t) {
                    ("!", Some(ty)) if ty == It::BOOL => boolean(v == 0),
                    ("-", Some(ty)) if ty == It::BOOL => Err("unsupported negation of a boolean constant".into()),
                    // (`-` of a typed value: checked (`-i8::MIN` is E0080); of an unsigned one, an error as rustc's)
                    ("-", Some(it)) if it.signed => match v.checked_neg().filter(|&n| it.fits(n)) {
                        Some(n) => Ok((n, t)),
                        None => Err(it.arith_err("neg", v, 0, None, *sp)),
                    },
                    ("-", Some(it)) => Ok((it.check(v.checked_neg().filter(|_| v == 0))?, t)),
                    ("-", None) => un(v.wrapping_neg()),
                    // (`!` of a typed value: its bits only)
                    ("!", Some(it)) => Ok((it.wrap(!v), t)),
                    ("!", None) => un(!v),
                    ("*", _) => {
                        // An integer can form a raw pointer, but it does not give a constant access to an allocation.
                        if let Expr::Cast(address, target) = strip_parens(x)
                            && let crate::parse::Ty::Ptr(_, pointee) = &**target
                            && let Expr::Lit(text, _) = strip_parens(address)
                            && lit_int(text).is_some()
                            && let Ok(pointee) = crate::ast_types::tysyn(pointee, None)
                            && self.resolve(&pointee).ok().and_then(It::of_ty).is_some()
                        {
                            return Err(placed_at("dereferencing a dangling pointer (E0080)".to_string(), sp.start));
                        }
                        Ok((v, t))
                    }
                    _ => Err("not an integer constant".into()),
                }
            }
            Expr::Binary(op, l, r, sp) => {
                let op = op.as_str();
                let shift = op == "<<" || op == ">>";
                let cmp = matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||");
                // (the operands are the wanted type, but a comparison's are not its bool, and a shift's right one is
                // its own)
                let ow = if cmp { None } else { want };
                // (`&&` / `||` short-circuit: `true || (u8::MAX + 1 == 0)` is true)
                if matches!(op, "&&" | "||") {
                    let (lv, lt) = eval(l, depth, None)?;
                    if lt != Some(It::BOOL) {
                        return Err("expected a boolean constant".into());
                    }
                    if (op == "&&") == (lv == 0) {
                        return boolean(op == "||");
                    }
                    let (rv, rt) = eval(r, depth, None)?;
                    if rt != Some(It::BOOL) {
                        return Err("expected a boolean constant".into());
                    }
                    return boolean(rv != 0);
                }
                if cmp && let (Some((lhs, lt)), Some((rhs, rt))) = (float_literal(l), float_literal(r)) {
                    if let (Some(lt), Some(rt)) = (lt, rt) && lt != rt {
                        return Err(format!("mismatched types: expected `{}`, found `{}`", self.tn(lt), self.tn(rt)));
                    }
                    let bad_literal = |_| "not a float constant".to_string();
                    // Parse at the operand type's precision, including when only one literal has a suffix.
                    let order = if lt.or(rt) == Some(Ty::F32) {
                        lhs.parse::<f32>().map_err(bad_literal)?.partial_cmp(&rhs.parse::<f32>().map_err(bad_literal)?)
                    } else {
                        lhs.parse::<f64>().map_err(bad_literal)?.partial_cmp(&rhs.parse::<f64>().map_err(bad_literal)?)
                    };
                    use std::cmp::Ordering::{Equal, Greater, Less};
                    return boolean(match op {
                        "==" => order == Some(Equal),
                        "!=" => order != Some(Equal),
                        "<" => order == Some(Less),
                        "<=" => matches!(order, Some(Less | Equal)),
                        ">" => order == Some(Greater),
                        ">=" => matches!(order, Some(Greater | Equal)),
                        _ => unreachable!(),
                    });
                }
                // (the operands' common type, read before they are evaluated: in `(4 / ((!0 >> 7) + 1)) & 7u8` the
                // left one is a u8 too; a shift's right operand is its own)
                let common = if shift { ow.or_else(|| self.static_ty(l)) } else { ow.or_else(|| self.static_ty(l)).or_else(|| self.static_ty(r)) };
                let l0 = eval(l, depth, common)?;
                let r0 = eval(r, depth, if shift { None } else { common })?;
                // (an unsuffixed operand is the other's type, evaluated as it: in `!0 & 7u8` the `!0` is a u8's)
                let mutual = !shift && !matches!(op, "&&" | "||");
                let l1 = if mutual && l0.1.is_none() && r0.1.is_some() { eval(l, depth, r0.1)? } else { l0 };
                let r1 = if mutual && r0.1.is_none() && l1.1.is_some() { eval(r, depth, l1.1)? } else { r0 };
                let ((lv, lt), (rv, rt)) = (l1, r1);
                // (two operands of different integer types: `i8::MAX + 1u8` is rustc's E0308, not an overflow)
                if !shift {
                    if let (Some(a), Some(b)) = (lt, rt) {
                        if a != b {
                            return Err(format!("mismatched types: expected `{}`, found `{}`", a.name(), b.name()));
                        }
                    }
                }
                // (a shift has its left operand's type; another operator its operands' (one may be unsuffixed))
                let t = if op == "<<" || op == ">>" { lt } else { lt.or(rt) };
                if t == Some(It::BOOL) && !cmp && !matches!(op, "&" | "|" | "^") {
                    return Err("unsupported operator on a boolean constant".into());
                }
                let b = boolean;
                match t {
                    // (u128: computed as u128, held as its bit pattern)
                    Some(it) if it.bits == 128 && !it.signed => {
                        let (x, y) = (lv as u128, rv as u128);
                        let v: Option<u128> = match op {
                            "+" => x.checked_add(y),
                            "-" => x.checked_sub(y),
                            "*" => x.checked_mul(y),
                            "/" => x.checked_div(y),
                            "%" => x.checked_rem(y),
                            "<<" => u32::try_from(rv).ok().and_then(|n| x.checked_shl(n)),
                            ">>" => u32::try_from(rv).ok().and_then(|n| x.checked_shr(n)),
                            "&" => Some(x & y),
                            "|" => Some(x | y),
                            "^" => Some(x ^ y),
                            "==" => return b(x == y),
                            "!=" => return b(x != y),
                            "<" => return b(x < y),
                            "<=" => return b(x <= y),
                            ">" => return b(x > y),
                            ">=" => return b(x >= y),
                            "&&" => return b(x != 0 && y != 0),
                            "||" => return b(x != 0 || y != 0),
                            _ => return Err("unsupported operator in constant".into()),
                        };
                        match v {
                            Some(v) => Ok((v as i128, t)),
                            None => Err(it.arith_err(op, lv, rv, rt, *sp)),
                        }
                    }
                    Some(it) => {
                        let v = match op {
                            "+" => lv.checked_add(rv),
                            "-" => lv.checked_sub(rv),
                            "*" => lv.checked_mul(rv),
                            "/" => lv.checked_div(rv),
                            // (`MIN % -1` overflows at the type's width, as `MIN / -1`)
                            "%" if it.signed && rv == -1 && lv == it.wrap(1i128 << (it.bits - 1)) => None,
                            "%" => lv.checked_rem(rv),
                            // (a shift past the width is an error; `<<` drops the bits shifted out)
                            "<<" if (0..it.bits as i128).contains(&rv) => return Ok((it.wrap(lv << rv), t)),
                            ">>" if (0..it.bits as i128).contains(&rv) => Some(lv >> rv),
                            "<<" | ">>" => None,
                            "&" => Some(lv & rv),
                            "|" => Some(lv | rv),
                            "^" => Some(lv ^ rv),
                            "==" => return b(lv == rv),
                            "!=" => return b(lv != rv),
                            "<" => return b(lv < rv),
                            "<=" => return b(lv <= rv),
                            ">" => return b(lv > rv),
                            ">=" => return b(lv >= rv),
                            "&&" => return b(lv != 0 && rv != 0),
                            "||" => return b(lv != 0 || rv != 0),
                            _ => return Err("unsupported operator in constant".into()),
                        };
                        // (an unsuffixed operand of a typed one is that type: it must fit in it too)
                        if op != "<<" && op != ">>" && !(it.fits(lv) && it.fits(rv)) {
                            return Err("overflow in constant".into());
                        }
                        match v.filter(|&v| it.fits(v)) {
                            Some(v) => Ok((v, t)),
                            None => Err(it.arith_err(op, lv, rv, rt, *sp)),
                        }
                    }
                    None => match op {
                        "+" => un(lv.wrapping_add(rv)),
                        "-" => un(lv.wrapping_sub(rv)),
                        "*" => un(lv.wrapping_mul(rv)),
                        "/" if rv != 0 => un(lv.wrapping_div(rv)),
                        "%" if rv != 0 => un(lv.wrapping_rem(rv)),
                        "<<" => un(lv.wrapping_shl(rv as u32)),
                        ">>" => un(lv.wrapping_shr(rv as u32)),
                        "&" => un(lv & rv),
                        "|" => un(lv | rv),
                        "^" => un(lv ^ rv),
                        "==" => b(lv == rv),
                        "!=" => b(lv != rv),
                        "<" => b(lv < rv),
                        "<=" => b(lv <= rv),
                        ">" => b(lv > rv),
                        ">=" => b(lv >= rv),
                        "&&" => b(lv != 0 && rv != 0),
                        "||" => b(lv != 0 || rv != 0),
                        _ => Err("unsupported operator in constant".into()),
                    },
                }
            }
            Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => self.const_int_t(&p.segs[0].name, depth),
            Expr::Path(Some(owner), p) if p.segs.len() == 1
                && let Some(ty) = crate::ast_types::tysyn(owner, None).ok()
                    .and_then(|syn| self.resolve_env(&syn, env.unwrap_or(&TyEnv::default())).ok())
                && let Some(value) = self.eval_assoc_int(ty, &p.segs[0].name, depth) => value,
            // `<u64 as Integer>::MAX_STR_LEN`
            Expr::Path(Some(q), p) if matches!(&**q, crate::parse::Ty::Path(None, tp) if tp.segs.len() == 1) && !p.segs.is_empty() => {
                let crate::parse::Ty::Path(None, tp) = &**q else { unreachable!() };
                // (the trait impl's under its qualified name first, where an inherent const took the plain one)
                if p.segs.len() == 2 {
                    let q = format!("{} as {}::{}", tp.segs[0].name, p.segs[0].name, p.segs[1].name);
                    if self.const_index.contains_key(&q) {
                        return self.const_int_t(&q, depth);
                    }
                    if let Some(k) = self.blanket_defines(&p.segs[0].name, &p.segs[1].name) {
                        return self.const_int_t(&k, depth);
                    }
                    let d = format!("{}::{}", p.segs[0].name, p.segs[1].name);
                    if self.const_index.contains_key(&d) {
                        return self.const_int_t(&d, depth);
                    }
                }
                let full = format!("{}::{}", tp.segs[0].name, p.segs.last().unwrap().name);
                if self.const_index.contains_key(&full) {
                    return self.const_int_t(&full, depth);
                }
                let t = Ty::prim(&tp.segs[0].name).ok_or("unsupported path in constant")?;
                self.prim_const_t(t, &p.segs.last().unwrap().name)
            }
            Expr::Path(None, p) if p.segs.len() == 2 => {
                // (a primitive's own const before a trait impl's of the name: `Self::MANTISSA_DIGITS` in zmij's `impl
                // Float for f64 { const MANTISSA_DIGITS: u32 = Self::MANTISSA_DIGITS; }` is f64's)
                if let Some(t) = Ty::prim(&p.segs[0].name).filter(|&t| prim_assoc_const(t, &p.segs[1].name).is_some()) {
                    return self.prim_const_t(t, &p.segs[1].name);
                }
                let owner = &p.segs[0].name;
                let member = &p.segs[1].name;
                let bound = env.and_then(|env| match owner.as_str() {
                    "Self" => env.self_ty,
                    _ => env.params.iter().find(|(name, _)| name == owner).map(|(_, ty)| *ty),
                });
                if let Some(ty) = bound {
                    return self.eval_assoc_int(ty, member, depth).unwrap_or_else(|| Err(format!("cannot find constant `{owner}::{member}`")));
                }
                if self.aliases.contains_key(owner)
                    && let Some(value) = self.path_self(p, &TyEnv::default()).and_then(|ty| self.eval_assoc_int(ty, member, depth))
                {
                    return value;
                }
                // (an impl's associated const: `i128::MAX_STR_LEN`)
                let full = format!("{}::{}", p.segs[0].name, p.segs[1].name);
                if self.const_index.contains_key(&full) {
                    return self.const_int_t(&full, depth);
                }
                // (`Foo::Bar as usize`: a unit variant's discriminant)
                if let Some((sid, vi)) = self.variant_by_p(&PPath::of(p), None) {
                    // (as a value of the repr type: `#[repr(u64)]`'s 2^63 is not negative)
                    let d = self.structs[sid as usize].variants[vi].discr as i128;
                    let rt = self.reprs.get(&self.structs[sid as usize].name).copied().and_then(It::of_ty);
                    return Ok(match rt {
                        Some(it) => (it.wrap(d), Some(it)),
                        None => (d, None),
                    });
                }
                // (a module's const, `ffi::MZ_NO_FLUSH` in an enum's discriminant (flate2, #265): the item by its
                // flattened name)
                if let Some(k) = self.module_const(p) {
                    return self.const_int_t(&k, depth);
                }
                // (a trait's default, for a type with an impl of the trait: `f64::EXP_MASK` with zmij's `const
                // EXP_MASK: i32 = (1 << Self::NUM_EXP_BITS) - 1;` in FloatTraits)
                if let Some(r) = self.trait_default_const(&p.segs[0].name, &p.segs[1].name, depth) {
                    return r;
                }
                // (through an alias of a primitive: `type Mask = u16;` and `Mask::BITS`)
                let t = Ty::prim(&p.segs[0].name).or_else(|| Ty::prim(&self.prim_of_name(&p.segs[0].name))).ok_or("unsupported path in constant")?;
                self.prim_const_t(t, &p.segs[1].name)
            }
            // (`crate::ffi::MZ_NO_FLUSH`, `super::m::C`: a module's const by its flattened name)
            Expr::Path(None, p) if p.segs.len() > 2 && self.module_const(p).is_some() => {
                let k = self.module_const(p).unwrap();
                self.const_int_t(&k, depth)
            }
            Expr::MethodCall(recv, name, types, args, _)
                if matches!(name.as_str(), "len" | "is_empty")
                    && types.is_empty()
                    && args.is_empty()
                    && let Some((kind, contents)) = crate::ast_consteval::const_string_bytes(self, recv, depth + 1)
                    // A trait method on a byte array can take precedence over the slice method.
                    && kind != crate::ast_consteval::ConstStringKind::ByteArray =>
            {
                if name == "len" {
                    Ok((contents.len() as i128, It::of_ty(Ty::Usize)))
                } else {
                    boolean(contents.is_empty())
                }
            }
            // Integer methods (`u128::MAX.ilog10()`): by the receiver type's width and sign (`(-1i8).count_ones()` is 8)
            Expr::MethodCall(recv, m, types, args, _)
                if m == "len" && types.is_empty() && args.is_empty()
                    && let Some(len) = self.const_array_len(recv) =>
            {
                Ok((i128::from(len), It::of_name("usize")))
            }
            Expr::MethodCall(recv, method, types, args, span) if types.is_empty() && args.is_empty()
                && let Some(result) = self.const_unit_variant_method(recv, method, depth, span.start) =>
            {
                result
            }
            Expr::MethodCall(recv, method, types, args, span) if types.is_empty() && args.is_empty()
                && let Some(result) = self.const_constructed_tuple_method(recv, method, depth, span.start) =>
            {
                result
            }
            Expr::MethodCall(recv, method, types, args, _) if method == "saturating_add_signed"
                && types.is_empty() && let [rhs] = args.as_slice() =>
            {
                let (left, Some(ty)) = eval(recv, depth, None)? else { return Err("expected an unsigned integer receiver".into()) };
                if ty.signed || ty == It::BOOL {
                    return Err("expected an unsigned integer receiver".into());
                }
                let argument = It { signed: true, ..ty };
                let (right, inferred) = eval(rhs, depth, Some(argument))?;
                if inferred.is_some_and(|it| it.name() != argument.name()) {
                    return Err(format!("expected `{}` for signed offset", argument.name()));
                }
                let maximum = u128::MAX >> (128 - ty.bits);
                let sum = (left as u128).saturating_add_signed(right).min(maximum);
                Ok((sum as i128, Some(ty)))
            }
            Expr::MethodCall(recv, method, types, args, _) if types.is_empty() && args.is_empty()
                && let Some(result) = crate::ast_consteval::expand_const_view(self, recv, method, depth + 1) =>
            {
                let (value, ty) = result?;
                self.eval_t(&value, depth + 1, It::of_ty(ty))
            }
            Expr::MethodCall(recv, m, _, args, sp) => {
                let (v, t) = eval(recv, depth, None)?;
                if t == Some(It::U8) && args.is_empty() {
                    let byte = v as u8;
                    match m.as_str() {
                        "is_ascii_alphabetic" => return boolean(byte.is_ascii_alphabetic()),
                        "is_ascii_alphanumeric" => return boolean(byte.is_ascii_alphanumeric()),
                        "is_ascii_digit" => return boolean(byte.is_ascii_digit()),
                        _ => {}
                    }
                }
                let bits = t.map_or(128, |it| it.bits);
                let unsigned = t.is_some_and(|it| !it.signed);
                let u = if bits < 128 { (v as u128) & ((1u128 << bits) - 1) } else { v as u128 };
                let u32t = Some(It::U32);
                // (an argument is its parameter's type: `pow`'s exponent a u32, `min` / `max`'s the receiver's)
                let aw = if matches!(m.as_str(), "pow" | "rotate_left" | "rotate_right") { u32t } else { t };
                let a: Vec<i128> = args.iter().map(|x| Ok(eval(x, depth, aw)?.0)).collect::<R<Vec<i128>>>()?;
                Ok(match (m.as_str(), a.as_slice()) {
                    ("is_multiple_of", [rhs]) if unsigned && t != Some(It::BOOL) => {
                        let rhs = *rhs as u128;
                        return boolean(if rhs == 0 { u == 0 } else { u % rhs == 0 });
                    }
                    ("ilog10", []) if (unsigned && u != 0) || (!unsigned && v > 0) => {
                        let mut n = if unsigned { u } else { v as u128 };
                        let mut k = 0;
                        while n >= 10 {
                            n /= 10;
                            k += 1;
                        }
                        (k, u32t)
                    }
                    ("ilog2", []) if (unsigned && u != 0) || (!unsigned && v > 0) => ((127 - (if unsigned { u } else { v as u128 }).leading_zeros()) as i128, u32t),
                    // (`e.unsigned_abs()`: the magnitude, as the unsigned type of the receiver's width (`i8::MIN`'s is 128))
                    ("unsigned_abs", []) if t.is_some_and(|it| it.signed) => {
                        let ut = It { signed: false, ..t.unwrap() };
                        (ut.wrap(v.unsigned_abs() as i128), Some(ut))
                    }
                    ("cast_unsigned", []) if t.is_some_and(|it| it.signed) => {
                        let dst = It { signed: false, ..t.unwrap() };
                        (dst.wrap(v), Some(dst))
                    }
                    ("cast_signed", []) if t.is_some_and(|it| !it.signed && it.bits > 1) => {
                        let dst = It { signed: true, ..t.unwrap() };
                        (dst.wrap(v), Some(dst))
                    }
                    ("count_ones", []) => (u.count_ones() as i128, u32t),
                    ("count_zeros", []) => ((bits - u.count_ones()) as i128, u32t),
                    ("trailing_zeros", []) => (u.trailing_zeros().min(bits) as i128, u32t),
                    ("leading_zeros", []) => ((u.leading_zeros() - (128 - bits)) as i128, u32t),
                    ("pow", [e]) => {
                        // (a u128 as u128: its bit pattern is not a positive i128 past i128::MAX)
                        let p = if bits == 128 && unsigned { (v as u128).checked_pow(*e as u32).map(|p| p as i128) } else { v.checked_pow(*e as u32) };
                        match t {
                            // (past the receiver's type: rustc's E0080 of the multiplication in core's pow that
                            // overflows, at the call)
                            Some(it) => match p.filter(|&p| it.fits(p)) {
                                Some(p) => (p, t),
                                None => return Err(it.pow_err(v, *e as u32, *sp)),
                            },
                            None => (p.ok_or("overflow in constant")?, t),
                        }
                    }
                    // (a u128 compares as unsigned: its bit pattern past i128::MAX is negative)
                    ("min", [b]) if bits == 128 && unsigned => ((v as u128).min(*b as u128) as i128, t),
                    ("max", [b]) if bits == 128 && unsigned => ((v as u128).max(*b as u128) as i128, t),
                    ("min", [b]) => (v.min(*b), t),
                    ("max", [b]) => (v.max(*b), t),
                    // (checked at the receiver's width: `i8::MIN.abs()` overflows, rustc's E0080 of the `-self` in core's
                    // abs, at the call)
                    ("abs", []) => match t {
                        Some(it) if it.signed => match v.checked_abs().filter(|&x| it.fits(x)) {
                            Some(x) => (x, t),
                            None => return Err(it.arith_err("neg", v, 0, None, *sp)),
                        },
                        Some(it) => (it.check(v.checked_abs())?, t),
                        None => (v.checked_abs().ok_or("overflow in constant")?, t),
                    },
                    // (bit patterns at the receiver's width, as a value of its type again: miniz_oxide's
                    // `(i as u16).reverse_bits()` in a static's table)
                    ("reverse_bits", []) if t.is_some() => (t.unwrap().wrap((u.reverse_bits() >> (128 - bits)) as i128), t),
                    ("swap_bytes", []) if t.is_some() => (t.unwrap().wrap((u.swap_bytes() >> (128 - bits)) as i128), t),
                    ("rotate_left" | "rotate_right", [k]) if t.is_some() => {
                        let k = (*k as u32) % bits;
                        let k = if m == "rotate_left" { k } else { (bits - k) % bits };
                        let mask = if bits < 128 { (1u128 << bits) - 1 } else { u128::MAX };
                        let r = if k == 0 { u } else { ((u << k) | (u >> (bits - k))) & mask };
                        (t.unwrap().wrap(r as i128), t)
                    }
                    ("wrapping_add", [b]) if t.is_some() => (t.unwrap().wrap(v.wrapping_add(*b)), t),
                    ("wrapping_sub", [b]) if t.is_some() => (t.unwrap().wrap(v.wrapping_sub(*b)), t),
                    ("wrapping_mul", [b]) if t.is_some() => (t.unwrap().wrap(v.wrapping_mul(*b)), t),
                    _ => return Err(format!("unsupported method `{m}` in constant")),
                })
            }
            _ => Err("unsupported expression in constant".into()),
        }
    }

    /// Evaluate an associated integer constant with the type arguments of its owner.
    fn eval_assoc_int(&self, ty: Ty, member: &str, depth: u32) -> Option<R<(i128, Option<It>)>> {
        if self.has_param(ty) {
            return None;
        }
        if depth > 64 {
            return Some(Err(format!("cycle while evaluating constant `{member}`")));
        }
        if prim_assoc_const(ty, member).is_some() {
            return Some(self.prim_const_t(ty, member));
        }
        let (self_sid, name) = match ty {
            Ty::Struct(sid) => {
                let base = self.base_of(sid);
                (Some(base), self.structs[base as usize].name.clone())
            }
            _ => (None, self.tn(ty)),
        };
        let mut index = *self.const_index.get(&format!("{name}::{member}"))?;
        if let Some(&group) = self.const_group.get(&index) {
            let mut matching = self.const_groups[group as usize].iter().copied().filter(|candidate| {
                self.const_impls.get(candidate).is_some_and(|decl| {
                    decl.self_ty.is_some_and(|pattern| self.match_ty_exact(pattern, ty, &mut vec![None; decl.ngen]))
                })
            });
            index = matching.next()?;
            if matching.next().is_some() {
                return Some(Err(format!("multiple applicable constants named `{member}`")));
            }
        }
        let constant = &self.consts[index as usize];
        let Some(decl) = self.const_generics.get(&index).filter(|decl| decl.init_uses_params) else {
            return Some(self.const_int_t(&constant.name, depth));
        };
        let mut solved = vec![None; decl.params.len()];
        if !self.match_ty_exact(decl.self_ty, ty, &mut solved) {
            return None;
        }
        let params = decl.params.iter().zip(solved).map(|(name, ty)| Some((name.clone(), ty?))).collect::<Option<_>>()?;
        let env = TyEnv { self_sid, params, self_ty: Some(ty) };
        Some((|| {
            let expr = crate::parse::parse_expr(&constant.expr)?;
            let declared = It::of_ty(constant.ty);
            let (value, inferred) = self.eval_t_in(&expr, depth + 1, declared, Some(&env))?;
            Ok(match declared {
                Some(ty) => (ty.wrap(value), Some(ty)),
                None => (value, inferred),
            })
        })())
    }

    /// The length of an array constant, including when a layout needs it before its type is resolved.
    fn const_array_len(&self, e: &crate::parse::Expr) -> Option<u64> {
        if let Some(Ty::Array(_, len)) = self.const_ty_of(e) {
            return (len < CONST_LEN_BASE).then_some(u64::from(len));
        }
        let crate::parse::Expr::Path(None, path) = strip_parens(e) else { return None };
        let (index, _) = crate::ast_consteval::assoc_const(self, path)?;
        let mut ty = self.consts[index as usize].ty;
        while let Ty::Ref(_, inner) = ty {
            ty = *inner;
        }
        if let Ty::Array(_, len) = ty {
            return (len < CONST_LEN_BASE).then_some(u64::from(len));
        }
        let mut declared = self.early_syn.get(&index)?;
        while let TySyn::Ref(_, inner) = declared {
            declared = inner;
        }
        let TySyn::Array(_, ArrLen::Lit(len)) = declared else { return None };
        (*len < u64::from(CONST_LEN_BASE)).then_some(*len)
    }

    /// The declared type of the constant e names (through parentheses and `&`)
    pub(crate) fn const_ty_of(&self, e: &crate::parse::Expr) -> Option<Ty> {
        use crate::parse::Expr;
        match e {
            Expr::Paren(x) | Expr::Ref(_, x) => self.const_ty_of(x),
            Expr::Unary(op, x, _) if op == "*" => self.const_array_pointer_element(x),
            Expr::Struct(path, _, _) => {
                if path.segs.last().is_some_and(|name| !name.args.is_empty()) {
                    let written = crate::parse::Ty::Path(None, path.clone());
                    let ty @ Ty::Struct(id) = self.resolve(&crate::ast_types::tysyn(&written, None).ok()?).ok()? else { return None };
                    return (!self.structs[id as usize].is_enum).then_some(ty);
                }
                let sid = self.struct_by_p(&PPath::of(path), None)?;
                (!self.structs[sid as usize].is_enum && self.structs[sid as usize].generics.is_empty()).then_some(Ty::Struct(sid))
            }
            Expr::Call(function, _) if let Expr::Path(None, path) = strip_parens(function) => {
                if !self.const_generic_fns.is_empty()
                    && let Some(id) = self.fn_by_p(&PPath::of(path), None)
                    && self.const_generic_fns.contains_key(&self.names[id as usize])
                    && let ty @ Ty::Struct(_) = self.sigs[id as usize].ret
                    && !self.has_param(ty)
                {
                    return Some(ty);
                }
                let (_, ret) = self.const_fn_tys.get(self.const_fn_name(path)?)?;
                self.struct_index.get(ret).copied().map(Ty::Struct).or_else(|| self.alias_adt(ret).map(Ty::Struct)).or_else(|| {
                    let signature = &self.sigs[self.fn_by_p(&PPath::of(path), None)? as usize];
                    (!signature.is_generic() && matches!(signature.ret, Ty::Struct(_))).then_some(signature.ret)
                })
            }
            Expr::Block(None, _, block) => match block.stmts.last()? {
                crate::parse::Stmt::Expr(tail, false) => self.const_ty_of(tail),
                _ => None,
            },
            Expr::If(_, yes, Some(no)) => {
                let crate::parse::Stmt::Expr(tail, false) = yes.stmts.last()? else { return None };
                let ty = self.const_ty_of(tail)?;
                (self.const_ty_of(no) == Some(ty)).then_some(ty)
            }
            Expr::Field(x, f, _) => match self.const_ty_of(x)? {
                Ty::Struct(sid) => self.field(sid, f).map(|(ty, _)| ty),
                _ => None,
            },
            // (through references: `const R: &[u8; 1]` indexes as a `[u8; 1]`)
            Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => {
                let mut t = self.const_index.get(p.segs[0].name.as_str()).map(|&ci| self.consts[ci as usize].ty)?;
                while let Ty::Ref(_, x) = t {
                    t = *x;
                }
                Some(t)
            }
            _ => None,
        }
    }

    /// Before constant types are resolved (a layout's `[u8; N]`): the integer type of an element (k None) or tuple
    /// field k of the constant b, from its declared type as written
    fn early_part_ty(&self, b: &crate::parse::Expr, k: Option<usize>) -> Option<It> {
        use crate::parse::Expr;
        let b = strip_parens(b);
        let Expr::Path(None, p) = b else { return None };
        if p.global || p.segs.len() != 1 {
            return None;
        }
        let ci = *self.const_index.get(p.segs[0].name.as_str())?;
        if self.consts[ci as usize].ty != Ty::Unit {
            return None;
        }
        let mut t = self.early_syn.get(&ci)?;
        while let TySyn::Ref(_, x) = t {
            t = x;
        }
        let e = match (t, k) {
            (TySyn::Array(e, _), None) => &**e,
            (TySyn::Tuple(xs), Some(k)) => xs.get(k)?,
            _ => return None,
        };
        self.early_prim_ty(e).and_then(It::of_ty)
    }

    /// e's integer type as written, without evaluating it (a suffix, a cast, a constant's declared type, `u8::MAX`,
    /// an operator's operands'; None for an unsuffixed literal): what an unsuffixed literal beside it is
    fn const_from_bytes<'a>(
        &self, function: &'a crate::parse::Expr, args: &'a [crate::parse::Expr],
    ) -> Option<(It, bool, &'a [crate::parse::Expr])> {
        use crate::parse::Expr;
        let Expr::Path(None, path) = strip_parens(function) else { return None };
        let [owner, method] = path.segs.as_slice() else { return None };
        if path.global || !owner.args.is_empty() || !method.args.is_empty()
            || !matches!(method.name.as_str(), "from_ne_bytes" | "from_le_bytes" | "from_be_bytes")
        {
            return None;
        }
        let ty = It::of_ty(Ty::prim(&owner.name).filter(|ty| ty.is_int())?)?;
        let [array] = args else { return None };
        let Expr::Array(bytes) = strip_parens(array) else { return None };
        self.fn_by_p(&PPath::of(path), None).is_none().then_some((ty, method.name == "from_be_bytes", bytes))
    }

    fn static_ty(&self, e: &crate::parse::Expr) -> Option<It> {
        use crate::parse::Expr;
        match e {
            Expr::Lit(t, _) => {
                if t.starts_with("b'") {
                    return Some(It::U8);
                }
                if t.starts_with('\'') || t.starts_with('"') || t.starts_with('b') {
                    return None;
                }
                ["u128", "i128", "usize", "isize", "u64", "i64", "u32", "i32", "u16", "i16", "u8", "i8"].iter().find(|x| t.ends_with(*x)).and_then(|x| It::of_name(x))
            }
            Expr::Paren(x) | Expr::Ref(_, x) => self.static_ty(x),
            Expr::Unary(op, x, _) if op == "-" || op == "!" => self.static_ty(x),
            Expr::Cast(_, t) => It::of_name(&self.cast_prim(t)),
            // (`u32::max_value()`, as `u32::MAX`)
            Expr::Call(f, args) => {
                if let Some((ty, _)) = crate::parse::int_bound_call(f, args) {
                    return It::of_ty(ty);
                }
                if let Some((ty, _, _)) = self.const_from_bytes(f, args) {
                    return Some(ty);
                }
                let Expr::Path(None, path) = strip_parens(f) else { return None };
                let (_, ret) = self.const_fn_tys.get(self.const_fn_name(path)?)?;
                It::of_name(&self.prim_of_name(ret))
            }
            Expr::Binary(op, l, r, _) => match op.as_str() {
                "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" => None,
                "<<" | ">>" => self.static_ty(l),
                _ => self.static_ty(l).or_else(|| self.static_ty(r)),
            },
            Expr::Block(None, _, b) => match b.stmts.last() {
                Some(crate::parse::Stmt::Expr(x, false)) => self.static_ty(x),
                _ => None,
            },
            Expr::If(_, t, Some(els)) => match t.stmts.last() {
                Some(crate::parse::Stmt::Expr(x, false)) => self.static_ty(x),
                _ => None,
            }
            .or_else(|| self.static_ty(els)),
            Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => self.const_index.get(p.segs[0].name.as_str()).and_then(|&ci| It::of_ty(self.consts[ci as usize].ty)),
            // (a declared associated constant first, as eval_t: `impl S { const BITS: u8 = 7; }`)
            Expr::Path(None, p) if p.segs.len() == 2 && self.const_index.contains_key(&format!("{}::{}", p.segs[0].name, p.segs[1].name)) => {
                let ci = self.const_index[&format!("{}::{}", p.segs[0].name, p.segs[1].name)];
                It::of_ty(self.consts[ci as usize].ty)
            }
            Expr::Path(None, p) if p.segs.len() == 2 => match (Ty::prim(&p.segs[0].name).or_else(|| Ty::prim(&self.prim_of_name(&p.segs[0].name))), p.segs[1].name.as_str()) {
                (Some(_), "BITS") => Some(It::U32),
                (Some(t), _) => It::of_ty(t),
                _ => None,
            },
            Expr::MethodCall(recv, m, ..) => match m.as_str() {
                "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros" | "ilog2" | "ilog10" => Some(It::U32),
                "cast_unsigned" => self.static_ty(recv).filter(|t| t.signed).map(|t| It { signed: false, ..t }),
                "cast_signed" => self.static_ty(recv).filter(|t| !t.signed && t.bits > 1).map(|t| It { signed: true, ..t }),
                "pow" | "min" | "max" | "abs" => self.static_ty(recv),
                _ => None,
            },
            Expr::Index(b, _, _) => match self.const_ty_of(b) {
                Some(Ty::Array(e, _)) => It::of_ty(*e),
                _ => self.early_part_ty(b, None),
            },
            _ => None,
        }
    }

    /// `u8::MAX` and the like, with their type (`BITS` is a u32)
    fn prim_const_t(&self, t: Ty, name: &str) -> R<(i128, Option<It>)> {
        let v = prim_assoc_const(t, name).ok_or("unsupported constant")?;
        Ok((
            v,
            match name {
                "BITS" | "RADIX" | "MANTISSA_DIGITS" | "DIGITS" => Some(It::U32),
                _ if t.is_float() => Some(It::I32),
                _ => It::of_ty(t),
            },
        ))
    }

    /// The (built-in) generic definition of an n-element tuple
    /// The placeholder type for type parameter k (named `name`, bounded by the traits `bounds`) of fn id: a struct
    /// with no fields, named `name#` (no program's type has that name), that implements just those traits
    /// Whether t may be unsized: `[T]`, `str`, `dyn Tr`, a struct with such a tail, or the placeholder of a parameter
    /// declared `?Sized`
    pub fn maybe_unsized(&self, t: Ty) -> bool {
        t.is_unsized() || matches!(t, Ty::Struct(s) if self.structs[s as usize].maybe_unsized)
    }

    /// Whether t may be unsized when may says so of some types (a definition's `?Sized` parameters): those, or a
    /// struct whose unsized tail is one (`W<T>` with `struct W<T: ?Sized>(T)` of a `T: ?Sized`)
    pub fn maybe_unsized_with(&self, t: Ty, may: &dyn Fn(Ty) -> bool) -> bool {
        if may(t) || self.maybe_unsized(t) {
            return true;
        }
        match t {
            Ty::Struct(s) => {
                let sd = &self.structs[s as usize];
                sd.base.is_some_and(|b| !self.is_tuple(b) && self.instance_unsized_with(b, &sd.args, &|a| self.maybe_unsized_with(a, may)))
            }
            _ => false,
        }
    }

    /// The first type in t that may be unsized (maybe_unsized) where only a sized one may be: an argument of the
    /// program's struct or enum for a parameter not declared `?Sized`, of std's `Vec` / `Option` / `Result` and the
    /// collections, a tuple's element other than the last, a slice's or array's element (E0277)
    pub fn sized_wf(&self, t: Ty, depth: u32) -> Option<Ty> {
        self.sized_wf_with(t, &|t| self.maybe_unsized(t), depth)
    }

    /// sized_wf with may_unsized saying which types may be unsized (a definition's `?Sized` parameters too)
    pub fn sized_wf_with(&self, t: Ty, may_unsized: &dyn Fn(Ty) -> bool, depth: u32) -> Option<Ty> {
        self.sized_wf_in(t, may_unsized, false, depth)
    }

    /// [`Program::sized_wf_with`], binder: t is inside a fn pointer type. There rustc leaves the obligations that name
    /// the binder's regions (`fn(&[dyn Send])`, `fn(&[[&u8]])` are accepted): only an unsized type that can name no
    /// region is one (`fn(&[str])`, `fn([[u8]])`, `fn(&[Tail])` with `struct Tail(str)`, `fn(&[W<str>])`)
    fn sized_wf_in(&self, t: Ty, may_unsized: &dyn Fn(Ty) -> bool, binder: bool, depth: u32) -> Option<Ty> {
        // (a type that names no region: of the program's structs, one with no lifetime parameter whose arguments name
        // none)
        fn plain(p: &Program, t: Ty, depth: u32) -> bool {
            depth < 8
                && match t {
                    Ty::Str | Ty::Bool | Ty::Char | Ty::Unit => true,
                    Ty::Slice(e) | Ty::Array(e, _) => plain(p, *e, depth + 1),
                    Ty::Struct(sid) => {
                        let b = p.base_of(sid);
                        p.adt_regions.get(&b).is_none_or(|r| r.lts.is_empty()) && p.structs[sid as usize].args.iter().all(|&a| plain(p, a, depth + 1))
                    }
                    t => t.is_int() || t.is_float(),
                }
        }
        let bad = |a: Ty| may_unsized(a) && (!binder || plain(self, a, 0));
        if depth > 16 {
            return None;
        }
        match t {
            Ty::Struct(s) => {
                let sd = &self.structs[s as usize];
                let b = sd.base?;
                let tuple = self.is_tuple(b);
                let user = !tuple && self.struct_item.get(b as usize).is_some_and(|&ii| ii < self.prelude_from) && !self.is_closure(b);
                let std_sized = !user && !tuple && self.struct_item.get(b as usize).is_some_and(|&ii| ii >= self.prelude_from) && matches!(self.structs[b as usize].name.as_str(), "Vec" | "Option" | "Result" | "VecDeque" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "BinaryHeap" | "LinkedList");
                let n = sd.args.len();
                for (k, &a) in sd.args.iter().enumerate() {
                    let may = if tuple {
                        k + 1 == n
                    } else if user {
                        self.unsized_params.get(&b).is_some_and(|v| v.contains(&k))
                    } else {
                        !std_sized
                    };
                    if !may && bad(a) {
                        return Some(a);
                    }
                    if let Some(x) = self.sized_wf_in(a, may_unsized, binder, depth + 1) {
                        return Some(x);
                    }
                }
                None
            }
            Ty::Slice(e) | Ty::Array(e, _) => {
                if bad(*e) {
                    return Some(*e);
                }
                self.sized_wf_in(*e, may_unsized, binder, depth + 1)
            }
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) => self.sized_wf_in(*i, may_unsized, binder, depth + 1),
            Ty::Fn(f) => f.params.iter().chain([&f.ret]).find_map(|&x| self.sized_wf_in(x, may_unsized, true, depth + 1)),
            _ => None,
        }
    }

    pub fn placeholder(&self, id: u32, k: u32, name: &str, bounds: &[String]) -> u32 {
        if let Some(&s) = self.structs.placeholders.lock().unwrap().get(&(id, k)) {
            return s;
        }
        let mut d = StructDef::blank(format!("{name}#"), false);
        d.placeholder = Some(bounds.to_vec());
        d.maybe_unsized = self.fn_unsized_gens.get(&id).is_some_and(|v| v.contains(&(k as usize)));
        let mut h = KeyHasher::new();
        h.add(&("placeholder", id, k));
        d.deep = h.finish();
        let mut g = self.structs.placeholders.lock().unwrap();
        if let Some(&s) = g.get(&(id, k)) {
            return s;
        }
        let s = self.structs.push(d);
        g.insert((id, k), s);
        self.structs.any_placeholder.store(true, std::sync::atomic::Ordering::Relaxed);
        s
    }

    /// A signature that writes an alias of alias_rcodes without lifetimes (`f: F`, `x: &mut Thing<Sub>`): its region
    /// codes with the alias's spliced in where the summary has the one mark of a path written without lifetimes
    /// (R_ELIDED_ADT). A signature with no regions (`fn want_g(f: G)`) gets codes then, elided ones but for the
    /// alias's. None where no alias of them is written, or where a type the walk does not follow comes first
    /// RSigSyn::ret_proj: the slots of the part of a projection result (its self type, or one of its trait's type
    /// arguments) that its impl's value is: the one impl of the trait whose associated type of the name fits, with the
    /// value one of its type parameters that its self type or a trait argument is as a whole (`type Arg = T;` of `impl<T,
    /// U> ToArg<T> for U`). Not where the value writes a type of its own (`type Out = &'static str;`), nor a part that
    /// names a type alias, whose regions are in another order once it is expanded
    fn proj_ret_codes(&self, syn: &TySyn, ret: Ty, parts: &[Vec<u8>], names: &[&str]) -> Option<Vec<u8>> {
        let TySyn::Assoc(base, aname) = syn else { return None };
        let syns: Vec<&TySyn> = match &**base {
            TySyn::Tuple(xs) if xs.len() == parts.len() => xs.iter().collect(),
            b if parts.len() == 1 => vec![b],
            _ => return None,
        };
        // (the trait and the associated type's name: `#targs:Tr#Name` with the trait's arguments, `#tr:Tr:Name` without)
        let (tr, name) = match aname.strip_prefix(crate::ast_types::TARGS_PREFIX) {
            Some(rest) => rest.split_once('#')?,
            None => match crate::ast_types::split_trait_assoc(aname) {
                (n, Some(t)) => (t, n),
                _ => return None,
            },
        };
        let name = name.trim_start_matches(crate::ast_types::NO_STD_ASSOC);
        let tr = tr.rsplit("::").next().unwrap_or(tr);
        fn alias(p: &Program, t: &TySyn, depth: u32) -> bool {
            depth < 16
                && match t {
                    TySyn::Named(n) => p.aliases.contains_key(n),
                    TySyn::App(n, a) => p.aliases.contains_key(n) || a.iter().any(|x| alias(p, x, depth + 1)),
                    TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => alias(p, i, depth + 1),
                    TySyn::Tuple(ts) | TySyn::FnPtr(ts) => ts.iter().any(|x| alias(p, x, depth + 1)),
                    TySyn::Assoc(b, _) => alias(p, b, depth + 1),
                    _ => false,
                }
        }
        let tys: Vec<Ty> = syns.iter().map(|s| self.resolve_g(s, names).ok()).collect::<Option<Vec<Ty>>>()?;
        let (&qt, args) = tys.split_first()?;
        let mut picked = None;
        for a in self.assocs.iter().filter(|a| a.name == name && a.trait_name == tr && a.ngat == 0) {
            let mut sol = vec![None; a.ngen];
            if !self.match_ty_exact(a.self_ty, qt, &mut sol) {
                continue;
            }
            let ta = a.trait_args.as_deref().unwrap_or(&[]);
            if ta.len() != args.len() || !ta.iter().zip(args).all(|(&x, &y)| self.match_ty_exact(x, y, &mut sol)) {
                continue;
            }
            if picked.is_some() {
                return None;
            }
            picked = Some(a);
        }
        let a = picked?;
        let Ty::Param(k) = a.value else { return None };
        let ta = a.trait_args.as_deref().unwrap_or(&[]);
        let part = if a.self_ty == Ty::Param(k) {
            0
        } else {
            1 + ta.iter().position(|&x| x == Ty::Param(k))?
        };
        let (codes, s) = (parts.get(part)?, syns.get(part)?);
        if codes.contains(&crate::types::R_UNKNOWN) || tys.get(part) != Some(&ret) || alias(self, s, 0) {
            return None;
        }
        Some(codes.clone())
    }

    pub fn alias_spliced(&self, ss: &SigSyn) -> Option<RSigSyn> {
        if self.alias_rcodes.is_empty() {
            return None;
        }
        fn names(p: &Program, t: &TySyn, depth: u32) -> bool {
            depth < 16
                && match t {
                    TySyn::Named(n) => p.alias_rcodes.contains_key(n),
                    TySyn::App(n, a) => p.alias_rcodes.contains_key(n) || a.iter().any(|x| names(p, x, depth + 1)),
                    TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => names(p, i, depth + 1),
                    TySyn::Tuple(ts) | TySyn::FnPtr(ts) => ts.iter().any(|x| names(p, x, depth + 1)),
                    _ => false,
                }
        }
        let tys: Vec<&TySyn> = ss.params.iter().chain([&ss.ret]).collect();
        if !tys.iter().any(|t| names(self, t, 0)) {
            return None;
        }
        let tps: Vec<&str> = ss.generics.iter().map(|g| g.0.as_str()).collect();
        let mut r = ss.regions.as_deref().cloned().unwrap_or_default();
        if ss.regions.is_some() && r.slots.len() != tys.len() {
            return None;
        }
        let mut slots = vec![];
        for (i, t) in tys.iter().enumerate() {
            let codes = ss.regions.as_ref().map(|_| r.slots[i].as_slice());
            let mut pos = 0;
            let mut out = vec![];
            if !self.splice_alias_codes(t, codes, &mut pos, &mut out, &tps, false, 0) || codes.is_some_and(|c| pos != c.len()) {
                // (as the summary has them; none (every region elided) for a signature with no regions)
                match codes {
                    Some(c) => out = c.to_vec(),
                    None => return None,
                }
            }
            slots.push(out);
        }
        r.slots = slots;
        Some(r)
    }

    /// The region codes of t (those `codes` has from pos, or elided ones where None) with each alias of alias_rcodes
    /// written without lifetimes replaced by its own, as crate::regions::Slots walks a type: false where the walk
    /// does not follow t (`Self`, a type it does not know the lifetime parameters of)
    #[allow(clippy::too_many_arguments)]
    pub fn splice_alias_codes(&self, t: &TySyn, codes: Option<&[u8]>, pos: &mut usize, out: &mut Vec<u8>, tps: &[&str], in_fn: bool, depth: u32) -> bool {
        if depth > 24 {
            return false;
        }
        // (one code as the summary has it, or the elided one)
        let mut take = |pos: &mut usize, out: &mut Vec<u8>, elided: u8| -> bool {
            match codes {
                Some(c) => match c.get(*pos) {
                    Some(&x) => {
                        out.push(x);
                        *pos += 1;
                        true
                    }
                    None => false,
                },
                None => {
                    out.push(elided);
                    true
                }
            }
        };
        let next = |pos: &usize| codes.map(|c| c.get(*pos).copied());
        let elided = if in_fn { R_BOUND } else { R_ELIDED };
        match t {
            TySyn::Prim(_) | TySyn::Str | TySyn::ConstExpr(_) => true,
            TySyn::Ref(_, i) => take(pos, out, elided) && self.splice_alias_codes(i, codes, pos, out, tps, in_fn, depth + 1),
            TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => self.splice_alias_codes(i, codes, pos, out, tps, in_fn, depth + 1),
            TySyn::Tuple(ts) => ts.iter().all(|x| self.splice_alias_codes(x, codes, pos, out, tps, in_fn, depth + 1)),
            TySyn::FnPtr(ts) => take(pos, out, R_FN) && ts.iter().all(|x| self.splice_alias_codes(x, codes, pos, out, tps, true, depth + 1)),
            TySyn::Named(n) | TySyn::App(n, _) => {
                let args: &[TySyn] = if let TySyn::App(_, a) = t { a } else { &[] };
                if n == "Self" {
                    return false;
                }
                if args.is_empty() && tps.contains(&n.as_str()) {
                    return true;
                }
                // (an alias with lifetime parameters: its codes with each of its own lifetimes the use's, elided ones
                // where the use writes none; type arguments only of no region, whose codes (none, or a path's mark) are
                // read and left out)
                if let (Some(ac), Some(&k)) = (self.alias_rcodes.get(n), self.alias_lts.get(n)) {
                    let k = k as usize;
                    let given: Vec<u8> = match codes {
                        None => vec![elided; k],
                        Some(c) if c.get(*pos) == Some(&R_ELIDED_ADT) => {
                            *pos += 1;
                            vec![elided; k]
                        }
                        Some(c) => {
                            let Some(g) = c.get(*pos..*pos + k) else { return false };
                            *pos += k;
                            g.to_vec()
                        }
                    };
                    for a in args {
                        let mut tmp = vec![];
                        if !self.splice_alias_codes(a, codes, pos, &mut tmp, tps, in_fn, depth + 1) || tmp.iter().any(|&c| c != R_ELIDED_ADT) {
                            return false;
                        }
                    }
                    out.extend(ac.iter().map(|&x| if (x as usize) < k { given[x as usize] } else { x }));
                    return true;
                }
                if let (Some(ac), true) = (self.alias_rcodes.get(n), args.is_empty()) {
                    // (the alias written without lifetimes: its one mark, its own codes for it)
                    if next(pos).is_some_and(|x| x != Some(R_ELIDED_ADT)) {
                        return false;
                    }
                    if codes.is_some() {
                        *pos += 1;
                    }
                    out.extend_from_slice(ac);
                    return true;
                }
                // (a struct / enum: its one mark, or a code for each of its lifetime parameters)
                match next(pos) {
                    Some(Some(R_ELIDED_ADT)) | None => {
                        if !take(pos, out, R_ELIDED_ADT) {
                            return false;
                        }
                    }
                    Some(_) => {
                        let Some(k) = self.struct_index.get(n).and_then(|&sid| self.adt_regions.get(&sid)).map(|r| r.lts.len()) else { return false };
                        for _ in 0..k {
                            if !take(pos, out, elided) {
                                return false;
                            }
                        }
                    }
                }
                args.iter().all(|x| self.splice_alias_codes(x, codes, pos, out, tps, in_fn, depth + 1))
            }
            // (a trait object: its code, and the lifetimes its trait's arguments name)
            TySyn::Dyn(_) => {
                if !take(pos, out, R_DYN_DEFAULT) {
                    return false;
                }
                if let Some(c) = codes {
                    if c.get(*pos) == Some(&R_DYN_ARGS) {
                        let n = c.get(*pos + 1).copied().unwrap_or(0) as usize;
                        let end = (*pos + 2 + n).min(c.len());
                        out.extend_from_slice(&c[*pos..end]);
                        *pos = end;
                    }
                }
                true
            }
            // (a projection, `_`: one code, which the check does not follow)
            TySyn::Assoc(..) | TySyn::Infer => take(pos, out, R_UNKNOWN),
        }
    }

    /// The (fn, index of its type parameter) a placeholder was made for (Program::placeholder)
    pub fn placeholder_owner(&self, sid: u32) -> Option<(u32, u32)> {
        self.structs.placeholders.lock().unwrap().iter().find(|x| *x.1 == sid).map(|x| *x.0)
    }

    /// The type a bound of placeholder sid binds name to (`I: Iterator<Item = u8>`: u8), read where the bound is written:
    /// a type parameter's of its fn's generics, each the fn's placeholder; an associated type's of its trait, `Self` the
    /// placeholder it is of (`type EdgesIter: Iterator<Item = Self::Edge>` gives `<Self# as G>::Edge#`). None where no
    /// bound binds it, or two do
    pub fn placeholder_binding(&self, sid: u32, name: &str) -> Option<Ty> {
        let bs = self.structs[sid as usize].placeholder.as_ref()?;
        if !bs.iter().any(|b| b.contains('=')) {
            return None;
        }
        let mut found = bs.iter().flat_map(|b| crate::ast_summary::assoc_bindings(b)).filter(|(n, _)| n == name);
        let (_, syn) = found.next()?;
        if found.next().is_some() {
            return None;
        }
        let env = match self.assoc_placeholder_of(sid) {
            Some((base, _, _)) => TyEnv { self_sid: None, params: vec![], self_ty: Some(Ty::Struct(base)) },
            None => {
                let (id, _) = self.placeholder_owner(sid)?;
                let gens = &self.sigs.get(id as usize)?.generics;
                let params = gens.iter().enumerate().map(|(i, (n, b))| (n.clone(), Ty::Struct(self.placeholder(id, i as u32, n, b)))).collect();
                TyEnv { self_sid: None, params, self_ty: None }
            }
        };
        self.resolve_env(&syn, &env).ok().filter(|&t| !self.has_param(t))
    }

    /// A placeholder's associated type (`<T# as MyTrait>::Output` with `T: MyTrait` and `trait MyTrait { type Output;
    /// }`): a placeholder of its own, made once, bounded as the trait declares it. None where no bound's trait
    /// declares it, or the bound binds it (`T: Iterator<Item = u32>`)
    pub fn assoc_placeholder(&self, sid: u32, name: &str) -> Option<u32> {
        if let Some(&s) = self.structs.assoc_placeholders.lock().unwrap().0.get(&(sid, name.to_string())) {
            return Some(s);
        }
        let bs = self.structs[sid as usize].placeholder.as_ref()?;
        let short_of = |b: &str| {
            let tr = b.split('<').next().unwrap_or(b).trim();
            tr.rsplit("::").next().unwrap_or(tr).to_string()
        };
        // (or a supertrait's, as the supertrait is written: `L: Item` with `trait Item: Link` and `Link`'s `type
        // Handle`, so that `L::Handle` is one type wherever it is written, tokio's `ShardedList<L: ShardedListItem>`
        // popping a `LinkedList<L>`'s `Option<L::Handle>`. Not where a supertrait on the way names it in its
        // arguments (`trait Case2: Three<B: Copy>`): what those say of it is not kept here)
        let sup = || {
            let mut seen: Vec<String> = bs.iter().map(|b| short_of(b)).collect();
            let mut todo = seen.clone();
            let mut found = None;
            // (every edge is looked at, also one to a trait already reached: `trait Both: Fixed + Plain` with `Fixed:
            // Base<A = u32>` binds `A` whichever way `Base` is reached first)
            while let Some(t) = todo.pop() {
                for sup in self.trait_supers.get(&t).into_iter().flatten() {
                    let short = short_of(sup);
                    // (the supertrait as the trait writes it: trait_supers keeps the names alone)
                    let written = [&self.trait_super_args, &self.trait_super_binds, &self.trait_lt_supers]
                        .into_iter()
                        .filter_map(|m| m.get(&t))
                        .flat_map(|(_, ws)| ws.iter())
                        .chain(std::iter::once(sup));
                    for w in written.filter(|w| short_of(w) == short) {
                        if w.contains('<') && w.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|x| x == name) {
                            return None;
                        }
                    }
                    if seen.contains(&short) {
                        continue;
                    }
                    if found.is_none() {
                        found = self.assoc_bounds.get(&(short.clone(), name.to_string())).map(|d| (sup, d));
                    }
                    seen.push(short.clone());
                    todo.push(short);
                }
            }
            found
        };
        let (b, decl) = bs.iter().find_map(|b| self.assoc_bounds.get(&(short_of(b), name.to_string())).map(|d| (b, d))).or_else(sup)?;
        // (a binding of it in the bound: its type is the bound's, not a placeholder)
        if b.split(|c: char| c == '<' || c == ',').any(|a| a.split('=').next().is_some_and(|x| x.trim() == name) && a.contains('=')) {
            return None;
        }
        let base = self.structs[sid as usize].name.trim_end_matches('#').to_string();
        // (the bound as written, its tokens joined: `MyTrait < 'a >` shown `MyTrait<'a>`)
        let shown = b.replace(" <", "<").replace("< ", "<").replace(" >", ">").replace(" ,", ",");
        let mut d = StructDef::blank(format!("<{base} as {shown}>::{name}#"), false);
        let mut bounds: Vec<String> = decl.iter().filter(|x| !x.starts_with('\'')).cloned().collect();
        // (and what the owning fn's where clause asks of it: `where N::Err: Display` (syn's `base10_parse<N: FromStr>`))
        if !self.fn_preds.is_empty() {
            if let Some((id, k)) = self.placeholder_owner(sid) {
                let gname = self.sigs.get(id as usize).and_then(|s| s.generics.get(k as usize)).map(|g| g.0.clone());
                if let (Some(ps), Some(gname)) = (self.fn_preds.get(&id), gname) {
                    // (`T::Out: Bound`, or `<T as Tr>::Out: Bound` of this bound's trait: not another trait's Out)
                    let btr = b.split('<').next().unwrap_or(b).trim();
                    let bshort = btr.rsplit("::").next().unwrap_or(btr);
                    let of_trait = |q: &str| {
                        let q = q.split('<').next().unwrap_or(q).trim();
                        q.is_empty() || q.rsplit("::").next() == Some(bshort)
                    };
                    for (t, q, bs) in ps {
                        let crate::types::TySyn::Assoc(base, a) = t else { continue };
                        let (an, atr) = crate::ast_types::split_trait_assoc(a);
                        if an.trim_start_matches(crate::ast_types::NO_STD_ASSOC) == name
                            && matches!(&**base, crate::types::TySyn::Named(x) if *x == gname)
                            && of_trait(q)
                            && atr.is_none_or(of_trait)
                        {
                            bounds.extend(bs.iter().filter(|x| !x.starts_with('\'')).cloned());
                        }
                    }
                }
            }
        }
        d.placeholder = Some(bounds);
        let mut h = KeyHasher::new();
        h.add(&("assoc placeholder", self.structs[sid as usize].deep, name));
        d.deep = h.finish();
        let mut g = self.structs.assoc_placeholders.lock().unwrap();
        if let Some(&s) = g.0.get(&(sid, name.to_string())) {
            return Some(s);
        }
        let s = self.structs.push(d);
        g.0.insert((sid, name.to_string()), s);
        g.1.insert(s, (sid, b.clone(), name.to_string()));
        Some(s)
    }

    /// Whether the bounds of a placeholder's associated type (assoc_placeholder) are all that may make it implement a
    /// trait: the bounds the trait puts on it, and the owning fn's where clauses on it as `T::Out: Bound`. So where
    /// the owning fn is a free fn none of whose other where clauses names the associated type (`<T as Tr>::Out:
    /// Copy`, `for<'a> <&'a T as Tr>::Out: Copy`), and the placeholder's bounds do not name it (`T: Tr<Out: Copy>`)
    pub fn assoc_placeholder_closed(&self, s: u32) -> bool {
        fn names(t: &TySyn, n: &str, depth: u32) -> bool {
            if depth > 16 {
                return true;
            }
            match t {
                TySyn::Assoc(b, a) => crate::ast_types::split_trait_assoc(a).0.trim_start_matches(crate::ast_types::NO_STD_ASSOC) == n || names(b, n, depth + 1),
                TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => names(i, n, depth + 1),
                TySyn::App(_, xs) | TySyn::Tuple(xs) | TySyn::FnPtr(xs) => xs.iter().any(|x| names(x, n, depth + 1)),
                TySyn::Dyn(d) => d.contains(n),
                _ => false,
            }
        }
        let Some((base, _, name)) = self.assoc_placeholder_of(s) else { return false };
        let Some((id, k)) = self.placeholder_owner(base) else { return false };
        let Some(sg) = self.sigs.get(id as usize) else { return false };
        if sg.self_ty.is_some() || sg.impl_of.is_some() || sg.trait_of.is_some() || self.closures.contains_key(&id) {
            return false;
        }
        let word = |x: &str| x.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == name);
        if self.structs[base as usize].placeholder.as_ref().is_some_and(|bs| bs.iter().any(|b| word(b))) {
            return false;
        }
        let Some(gname) = sg.generics.get(k as usize).map(|g| g.0.as_str()) else { return false };
        self.fn_preds.get(&id).is_none_or(|ps| {
            ps.iter().all(|(t, q, _)| !names(t, &name, 0) || q.is_empty() && matches!(t, TySyn::Assoc(b, a) if *a == name && matches!(&**b, TySyn::Named(x) if x == gname)))
        })
    }

    /// t is a placeholder or has one in it (`&G#`, `Vec<T#>`)
    pub fn holds_placeholder(&self, t: Ty, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        match t {
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => self.holds_placeholder(*i, depth + 1),
            Ty::Struct(s) => self.is_placeholder(s) || self.structs[s as usize].args.iter().any(|&a| self.holds_placeholder(a, depth + 1)),
            _ => false,
        }
    }

    /// t is a placeholder itself (its bounds are what it implements)
    pub fn is_placeholder_ty(&self, t: Ty) -> bool {
        matches!(t, Ty::Struct(s) if self.is_placeholder(s))
    }

    /// What a placeholder's associated type is of: (the placeholder, the bound whose trait declares it, its name)
    pub fn assoc_placeholder_of(&self, s: u32) -> Option<(u32, String, String)> {
        self.structs.assoc_placeholders.lock().unwrap().1.get(&s).cloned()
    }

    /// Whether the program has placeholders for type parameters (zustc check's last round) at all
    pub fn any_placeholder(&self) -> bool {
        self.structs.any_placeholder.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The type of the expression `..`, including when a local RangeFull shadows the prelude name.
    pub fn range_full_ty(&self) -> Option<Ty> {
        ["__p_RangeFull", "RangeFull"].iter().find_map(|name| {
            let sid = *self.struct_index.get(*name)?;
            self.struct_item.get(sid as usize).is_some_and(|&i| i >= self.prelude_from).then_some(Ty::Struct(sid))
        })
    }

    fn manually_drop_payload(&self, ty: Ty) -> Option<Ty> {
        let Ty::Struct(sid) = ty else { return None };
        let base = self.base_of(sid);
        if self.struct_index.get("ManuallyDrop") != Some(&base) || self.struct_item.get(base as usize).is_none_or(|&i| i < self.prelude_from) {
            return None;
        }
        self.structs[sid as usize].args.first().copied()
    }

    /// The shared reference cloned by a method call on references to std's ManuallyDrop, if it is not the wrapper's Clone.
    pub fn manually_drop_ref_clone(&self, receiver: Ty, declared: Option<(u32, Ty)>) -> Option<Ty> {
        if !matches!(receiver, Ty::Ref(..)) {
            return None;
        }
        let mut value = receiver;
        while let Ty::Ref(_, inner) = value {
            value = *inner;
        }
        self.manually_drop_payload(value)?;
        self.ref_clone_impl(receiver, declared, true)
    }

    /// The type of `r.clone()` where rustc's probe picks a reference's own Clone, a copy of a reference: at a `&&X`
    /// receiver the `&X` (`<&X as Clone>::clone` takes the receiver as it is, before any deref), at `& &mut X` the
    /// receiver itself (by the autoref), and in generic code what the written type's bounds choose, whatever the
    /// instance's type is (`t.clone()` of `t: &T` is the `&T` without `T: Clone`, and the T with it, also when T is a
    /// reference). None where it is the value's own clone (`&S` with S: Clone), which the callers take as before
    pub fn ref_clone(&self, receiver: Ty, declared: Option<(u32, Ty)>) -> Option<Ty> {
        if !matches!(receiver, Ty::Ref(..)) || self.trait_clone_fns {
            return None;
        }
        // (std's ManuallyDrop: manually_drop_ref_clone's)
        let mut value = receiver;
        while let Ty::Ref(_, inner) = value {
            value = *inner;
        }
        if self.manually_drop_payload(value).is_some() {
            return None;
        }
        self.ref_clone_impl(receiver, declared, false)
    }

    fn ref_clone_impl(&self, mut receiver: Ty, declared: Option<(u32, Ty)>, wrapper: bool) -> Option<Ty> {
        // In generic code the receiver's written bounds choose the Clone impl, even when the instantiated type has others.
        let mut written = receiver;
        let mut generic = false;
        if let Some((root, ty)) = declared.filter(|(_, ty)| self.has_param(*ty)) {
            let generics = &self.sigs.get(root as usize)?.generics;
            let args: Vec<Ty> = generics.iter().enumerate().map(|(i, (name, bounds))| Ty::Struct(self.placeholder(root, i as u32, name, bounds))).collect();
            written = self.subst(ty, &args);
            generic = true;
        }

        while let (Ty::Ref(true, written_inner), Ty::Ref(_, inner)) = (written, receiver) {
            written = *written_inner;
            receiver = *inner;
        }
        let Ty::Ref(false, inner) = receiver else { return None };
        let Ty::Ref(false, written_inner) = written else {
            return (matches!(written, Ty::Struct(sid) if self.is_placeholder(sid)) && !self.surely_not_clone_impl(written, 0, wrapper)).then_some(receiver);
        };
        match *written_inner {
            Ty::Ref(false, _) => Some(*inner),
            Ty::Ref(true, _) => Some(receiver),
            // (a value of a type of its own, `&S`: the callers' (its clone, or the reference's when S is surely not
            // Clone); not for a wrapper, whose Clone asks it of its payload)
            ty if self.maybe_unsized(ty) || ((wrapper || generic) && self.surely_not_clone_impl(ty, 0, wrapper)) => Some(receiver),
            _ => matches!(*inner, Ty::Ref(false, _)).then_some(*inner),
        }
    }

    /// Whether t is surely not Clone (`r.clone()` of `&t` is then the reference's clone): a type of the program with no
    /// clone and no derive, or an instance with such an argument (`Option<NoClone>`), but for the shared pointers
    pub fn surely_not_clone(&self, t: Ty, depth: u32) -> bool {
        self.surely_not_clone_impl(t, depth, false)
    }

    fn surely_not_clone_impl(&self, t: Ty, depth: u32, trait_only: bool) -> bool {
        // (`&mut T` is not Clone: `Option<&mut T>` neither; an array or a Box is Clone when its element is)
        let sid = match t {
            Ty::Ref(true, _) => return true,
            Ty::Array(e, _) | Ty::Box(e) => return depth <= 4 && self.surely_not_clone_impl(*e, depth + 1, trait_only),
            Ty::Struct(sid) => sid,
            _ => return false,
        };
        // (a type parameter's placeholder: Clone when a bound is, or has Clone among its supertraits (`trait Dup:
        // Clone`, also through others); a trait with supertraits may imply it. `(&x).clone()` of `fn f<T>(x: T)` is the
        // reference's copy)
        if let Some(bs) = &self.structs[sid as usize].placeholder {
            return !bs.iter().any(|b| {
                let n = b.split('<').next().unwrap_or(b).trim();
                self.implies_clone(b, 0) || n.ends_with("Clone") || n.ends_with("Copy") || self.trait_supers.get(n).is_some_and(|s| !s.is_empty())
            });
        }
        let b = self.base_of(sid);
        let own = self.struct_item.get(b as usize).is_some_and(|&ii| ii < self.prelude_from);
        // (a clone of the program's own; std's (`Vec<T>`) is Clone when its arguments are)
        if depth > 4 || (own && !trait_only && self.method(sid, "clone").is_some()) {
            return false;
        }
        // (a closure is Clone when its captures are, whatever its signature: `|x: NotClone| -> NotClone {..}` is)
        if self.is_closure(b) {
            return self.structs[sid as usize].fields.iter().any(|f| self.surely_not_clone_impl(f.1, depth + 1, trait_only));
        }
        let derived = self.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == "Clone"));
        if own && trait_only && !derived {
            // An inherent method named clone does not satisfy a wrapper's Clone bound.
            return !self.impls.contains(&(b, "Clone".to_string())) && !self.blanket_traits.contains("Clone");
        }
        if own && !derived && !self.implements(t, "Clone") {
            return true;
        }
        self.clone_needs_args(b, own) && self.structs[sid as usize].args.iter().any(|&a| self.surely_not_clone_impl(a, depth + 1, trait_only))
    }

    /// A bound b makes its type Clone: `Clone`, `Copy`, a trait with one of them among its supertraits, or a trait zustc
    /// does not know (which may have)
    fn implies_clone(&self, b: &str, depth: u32) -> bool {
        self.bound_implies(b, &["Clone", "Copy"], true, depth)
    }

    /// A bound b's trait has an associated-type equation among its supertraits (`trait View<U>: Deref<Target = U>`,
    /// the summary's `#Eq` mark), through any number of them
    pub fn bound_has_eq(&self, b: &str, _depth: u32) -> bool {
        // (every supertrait once, however long the chain: a visited set, no cutoff)
        let mut seen: Vec<&str> = vec![];
        let mut stack: Vec<&str> = vec![b];
        while let Some(b) = stack.pop() {
            let tr = b.split('<').next().unwrap_or(b).trim();
            let tr = tr.rsplit("::").next().unwrap_or(tr);
            if seen.contains(&tr) {
                continue;
            }
            seen.push(tr);
            if let Some(ss) = self.trait_supers.get(tr) {
                if ss.iter().any(|s| s == "#Eq") {
                    return true;
                }
                stack.extend(ss.iter().map(|s| s.as_str()));
            }
        }
        false
    }

    /// A literal's numeric type when a single concrete PartialEq implementation accepts that
    /// family on the right. Multiple candidate widths leave integer/float fallback in place.
    pub fn numeric_eq_rhs(&self, lhs: Ty, float: bool) -> Option<Ty> {
        let mut found = None;
        for &id in &self.peq {
            let sig = &self.sigs[id as usize];
            let [Ty::Ref(_, left), Ty::Ref(_, right)] = sig.params.as_slice() else { continue };
            let rhs = if sig.is_generic() {
                let mut sol = vec![None; sig.generics.len()];
                if !self.match_ty_exact(**left, lhs, &mut sol) { continue; }
                match **right {
                    Ty::Param(i) => sol.get(i as usize).copied().flatten()?,
                    Ty::Assoc(_) => return None,
                    t => t,
                }
            } else {
                if **left != lhs { continue; }
                **right
            };
            if !(if float { rhs.is_float() } else { rhs.is_int() }) { continue; }
            if found.is_some_and(|t| t != rhs) { return None; }
            found = Some(rhs);
        }
        found
    }

    /// A bound b gives one of the traits `want`: itself, or through its supertraits. A trait zustc does not know (a
    /// std one's, `Fn(u8)`) gives them when `unknown` says so: as the caller's safe side is
    pub fn bound_implies(&self, b: &str, want: &[&str], unknown: bool, _depth: u32) -> bool {
        // (every supertrait once, however long the chain: a visited set, no cutoff)
        let mut seen: Vec<&str> = vec![];
        let mut stack: Vec<&str> = vec![b];
        while let Some(b) = stack.pop() {
            let tr = b.split('<').next().unwrap_or(b).trim();
            let tr = tr.rsplit("::").next().unwrap_or(tr);
            if want.contains(&tr) {
                return true;
            }
            if seen.contains(&tr) {
                continue;
            }
            seen.push(tr);
            if matches!(tr, "Sized" | "?Sized" | "Send" | "Sync" | "Unpin" | "Debug" | "Display" | "Default" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash" | "Clone" | "Copy") {
                // (std's supertraits of these: `Ord: Eq + PartialOrd`, `Eq: PartialEq`, `PartialOrd: PartialEq`,
                // `Copy: Clone`. `Q: Ord` is `Q: Eq`, as the blanket impl of equivalent's `Comparable` needs)
                stack.extend(match tr {
                    "Ord" => &["Eq", "PartialOrd"][..],
                    "Eq" | "PartialOrd" => &["PartialEq"][..],
                    "Copy" => &["Clone"][..],
                    _ => &[][..],
                });
                continue;
            }
            if let Some(supers) = crate::traits::iterator_supertraits(tr) && !self.user_traits.contains(tr) {
                stack.extend(supers.iter().copied());
                continue;
            }
            if self.trait_marker_supers.get(tr).is_some_and(|ms| ms.iter().any(|m| want.contains(&m.as_str()) || (m == "Copy" && want.contains(&"Clone")))) {
                return true;
            }
            match self.trait_supers.get(tr) {
                Some(ss) => stack.extend(ss.iter().map(|s| s.as_str())),
                None if unknown && !self.traits.contains_key(tr) => return true,
                None => {}
            }
        }
        false
    }

    /// Field i of the struct sid is a closure's capture held by reference: its type is a raw pointer, which the auto
    /// traits take as the reference it stands for. Some(true): a `&mut T` (the body assigns to it or borrows it
    /// mutably), Send when T is Send; Some(false): either kind (a `&mut self` method may be called on it), so Send when
    /// T is Sync and Send. Sync when T is Sync either way
    pub fn ref_capture(&self, sid: u32, i: usize) -> Option<bool> {
        let b = self.base_of(sid);
        let cd = self.closure_of_struct.get(&b).and_then(|f| self.closures.get(f))?;
        (!cd.by_move && cd.moved.get(i) == Some(&false)).then(|| cd.mutated.get(i) == Some(&true))
    }

    /// The base b is a closure's struct (`f::{closure#0}`)
    pub fn is_closure(&self, b: u32) -> bool {
        self.structs[b as usize].name.contains("{closure#")
    }

    /// Whether the base b is Clone only when its arguments are: a derive of the program's own, and std's containers
    /// (`Option<T>: Clone` needs `T: Clone`). Not the shared pointers, the senders or the iterators (`Iter<'_, T>` is
    /// Clone for every T)
    pub fn clone_needs_args(&self, b: u32, own: bool) -> bool {
        let name = self.structs[b as usize].name.as_str();
        own || is_tuple_name(name)
            || matches!(name, "Option" | "Result" | "Vec" | "VecDeque" | "BinaryHeap" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "RefCell" | "Reverse" | "ManuallyDrop")
    }

    /// sid is a placeholder (Program::placeholder); cheap when none was made
    /// The fn and the index of the type parameter a placeholder stands for
    pub fn placeholder_of(&self, sid: u32) -> Option<(u32, u32)> {
        self.structs.placeholders.lock().unwrap().iter().find(|e| *e.1 == sid).map(|e| *e.0)
    }

    /// Whether t names a placeholder anywhere (Program::placeholder)
    pub fn names_placeholder(&self, t: Ty, depth: u32) -> bool {
        if !self.any_placeholder() || depth > 32 {
            return false;
        }
        match t {
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.names_placeholder(*i, depth + 1),
            Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&x| self.names_placeholder(x, depth + 1)),
            Ty::Struct(s) => {
                let sd = &self.structs[s as usize];
                sd.placeholder.is_some() || sd.args.iter().any(|&a| self.names_placeholder(a, depth + 1))
            }
            Ty::Assoc(a) => self.names_placeholder(a.base, depth + 1),
            _ => false,
        }
    }

    pub fn is_placeholder(&self, sid: u32) -> bool {
        self.structs.any_placeholder.load(std::sync::atomic::Ordering::Relaxed) && self.structs[sid as usize].placeholder.is_some()
    }

    pub fn is_slice_index_placeholder(&self, key: Ty) -> bool {
        let Ty::Struct(sid) = key else { return false };
        self.structs[sid as usize].placeholder.as_ref().is_some_and(|bounds| {
            bounds.iter().any(|bound| bound.trim_start().starts_with("SliceIndex") || bound.contains("::SliceIndex"))
        })
    }

    /// The prelude's `Bound<T>` declaration, including after prelude name mangling.
    pub fn is_std_bound(&self, sid: u32) -> bool {
        let base = self.base_of(sid) as usize;
        self.struct_item.get(base).is_some_and(|&item| item >= self.prelude_from)
            && crate::prelude::unrenamed(&self.structs[base].name) == "Bound"
    }

    pub fn is_slice_bound_pair(&self, ty: Ty) -> bool {
        let Ty::Struct(sid) = ty else { return false };
        let def = &self.structs[sid as usize];
        self.structs[self.base_of(sid) as usize].name == "#tuple2"
            && matches!(def.args.as_slice(), [Ty::Struct(start), Ty::Struct(end)]
                if [start, end].into_iter().all(|&bound| self.is_std_bound(bound)
                    && self.structs[bound as usize].args.as_slice() == [Ty::Usize]))
    }

    /// `<i as SliceIndex<s>>::Output` of an index type not known yet (a parameter, or its placeholder in a generic
    /// body checked as written): the projection with its trait's argument, which subst normalizes once i is known
    pub fn slice_index_output(&self, i: Ty, s: Ty) -> Ty {
        let tup = self.instantiate(self.tuple_base(2), vec![i, s]).map(Ty::Struct).unwrap_or(Ty::Unit);
        Ty::Assoc(intern_assoc(AssocTy { base: tup, name: format!("{}SliceIndex#Output", crate::ast_types::TARGS_PREFIX) }))
    }

    pub fn tuple_base(&self, n: usize) -> u32 {
        if let Some(&id) = self.structs.tuples.lock().unwrap().get(&n) {
            return id;
        }
        let mut d = StructDef::blank(format!("#tuple{n}"), false);
        d.laid = true;
        d.generics = (0..n).map(|i| format!("T{i}")).collect();
        d.fields = (0..n)
            .map(|i| (i.to_string(), Ty::Param(i as u8), 0))
            .collect();
        let mut h = KeyHasher::new();
        h.add(&("tuple", n));
        d.deep = h.finish();
        let mut g = self.structs.tuples.lock().unwrap();
        if let Some(&id) = g.get(&n) {
            return id;
        }
        let id = self.structs.push(d);
        g.insert(n, id);
        id
    }

    /// Whether a type consists only of prelude and primitive types (no struct / enum of the user or a dependency)
    pub fn is_prelude_ty(&self, t: Ty) -> bool {
        match t {
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.is_prelude_ty(*i),
            Ty::Struct(sid) => {
                let b = self.base_of(sid);
                let user = self.struct_item.get(b as usize).is_some_and(|&ii| ii < self.prelude_from);
                !user && self.structs[sid as usize].args.iter().all(|&a| self.is_prelude_ty(a))
            }
            Ty::Fn(f) => f.params.iter().all(|&p| self.is_prelude_ty(p)) && self.is_prelude_ty(f.ret),
            Ty::Dyn(_) | Ty::Assoc(_) | Ty::Param(_) => false,
            _ => true,
        }
    }

    /// Whether a value of type t given away by its name alone (`*slot = v`, `x.store(v)`) is moved: a type that
    /// owns something and is not `Copy`. Not a reference (a `&mut` is reborrowed where one is wanted), a pointer or
    /// a type parameter. The inference (the closure's type) and the lowering (what the closure holds) both ask
    /// this of a capture, so they agree on which captures a closure holds by value (ast_closure::gives_away)
    pub fn moved_by_name(&self, t: Ty) -> bool {
        match t {
            Ty::Box(_) => true,
            Ty::Struct(sid) => {
                let sd = &self.structs[sid as usize];
                if sd.symbolic {
                    return false;
                }
                match &sd.placeholder {
                    Some(bs) => !sd.name.starts_with('<') && !bs.iter().any(|b| self.bound_implies(b, &["Copy"], false, 0)),
                    None => !self.implements(t, "Copy"),
                }
            }
            _ => false,
        }
    }

    pub fn pinned_reference(&self, ty: Ty) -> Option<(bool, Ty)> {
        let Ty::Struct(id) = ty else { return None };
        let base = self.base_of(id);
        if !self.is_prelude_ty(Ty::Struct(base)) || self.structs[base as usize].name != "Pin" {
            return None;
        }
        let [Ty::Ref(mutable, target)] = self.structs[id as usize].args.as_slice() else { return None };
        Some((*mutable, **target))
    }

    /// Whether the method named name, called on a value of type t by its name (`v.run()`), takes `self` by value:
    /// a method of the type's own impls (inherent, or a trait's impl for the type), else a default method of a
    /// trait it has an impl of or a blanket impl's, whose receiver is the type itself. A method the receiver only
    /// derefs to (`s.trim()`) is none of these: false
    pub fn method_takes_self(&self, t: Ty, name: &str) -> bool {
        // (a Box's value is the receiver where the method is the value's: `b.run()` moves out of the box; a `Copy`
        // value is copied out of it, and the box stays where it is)
        if matches!(t, Ty::Box(i) if self.implements(*i, "Copy")) {
            return false;
        }
        let t = if let Ty::Box(i) = t { *i } else { t };
        let Ty::Struct(sid) = t else { return false };
        let by_value = |id: u32| matches!(self.sigs[id as usize].params.first(), Some(Ty::Struct(_) | Ty::Param(_)));
        // (the overload of the receiver's instance, `S<Vec<u8>>::inspect(&self)` beside `S<String>::inspect(self)`)
        if let Some(id) = self.self_method_of(sid, name) {
            return by_value(id);
        }
        if self.pinned_method_takes_self(t, name) {
            return true;
        }
        // (an impl for a reference to the type has the method (`impl IntoIterator for &S`): the call borrows)
        if !self.ref_impls.is_empty() && self.method(sid, &format!("__ref_{name}")).is_some() {
            return false;
        }
        // (a blanket impl's method is found by its name alone: where the type derefs to another, the method may be
        // the target's (`w.len()` beside a blanket `fn len(self)`), which is not known here)
        self.self_default_method(sid, name).is_some_and(|id| by_value(id) && (self.blanket_method(name) != Some(id) || self.method(sid, "deref").is_none()))
    }

    /// Whether an inherent method on the pointee takes the pin itself by value.
    pub fn pinned_method_takes_self(&self, t: Ty, name: &str) -> bool {
        let Some((mutable, pointee @ Ty::Struct(owner))) = self.pinned_reference(t) else { return false };
        let Some(id) = self.self_method_of(owner, name) else { return false };
        let signature = &self.sigs[id as usize];
        if signature.has_self && signature.impl_trait.is_none()
            && let Some(owner) = signature.self_ty
            && let Some((receiver_mutable, receiver)) = signature.params.first().and_then(|&ty| self.pinned_reference(ty))
            && receiver_mutable == mutable
        {
            let mut args = vec![None; signature.generics.len()];
            return self.match_ty_exact(owner, pointee, &mut args) && self.match_ty_exact(receiver, pointee, &mut args);
        }
        false
    }

    pub fn is_tuple(&self, sid: u32) -> bool {
        is_tuple_name(&self.structs[self.base_of(sid) as usize].name)
    }

    /// For an instance, its base definition
    pub fn base_of(&self, sid: u32) -> u32 {
        let id = sid & !DST_TAG;
        // Named definitions keep their own IDs and precede the instances.
        if (id as usize) < self.nongeneric_struct_ids.len() {
            return id;
        }
        self.structs[id as usize].base.unwrap_or(id)
    }

    /// The impl of method i is for t with its parameters' bounds holding of what they match: of `impl Parse for
    /// Option<Label>` and `impl<T: Parse + Token> Parse for Option<T>` (syn), only the first is Option<Label>'s
    pub fn impl_bounds_hold(&self, i: u32, t: Ty) -> bool {
        let sg = &self.sigs[i as usize];
        let Some(st) = sg.self_ty else { return true };
        let mut sol = vec![None; sg.generics.len().max(1)];
        if !self.match_ty(st, t, &mut sol) {
            return false;
        }
        // (a bound naming the impl's other parameters, `F: Fn() -> T`: asked again with what they matched, `Fn() ->
        // Cache` of a `Box<dyn Fn() -> Cache>` (regex-automata's Pool))
        let inst = || -> Option<(Vec<&str>, Vec<Ty>)> {
            let args: Vec<Ty> = sol.iter().take(sg.generics.len()).map(|a| a.filter(|&a| !self.has_param(a))).collect::<Option<_>>()?;
            Some((sg.generics.iter().map(|g| g.0.as_str()).collect(), args))
        };
        sg.generics.iter().zip(&sol).all(|(g, a)| match a {
            Some(a) if !self.has_param(*a) => g.1.iter().all(|b| {
                relaxed_bound(b)
                    || self.implements(*a, b)
                    || inst().and_then(|(gn, args)| crate::traits::instantiate_bound(self, b, &gn, &args)).is_some_and(|ib| ib != *b && self.implements(*a, &ib))
            }),
            _ => true,
        })
    }

    /// The default method m of a trait implemented for the reference type t itself and not for what it refers to,
    /// which the impl leaves out: `collect_seq` of serde's Serializer for a `&mut Ser<W>` (`impl<W: io::Write>
    /// Serializer for &mut Ser<W>`). Of the trait `named`, when the call names one
    pub fn ref_self_default(&self, t: Ty, m: &str, named: Option<&str>) -> Result<Option<u32>, ()> {
        if !matches!(t, Ty::Ref(..)) || (self.ref_impls.is_empty() && self.ref_impl_pats.is_empty()) {
            return Ok(None);
        }
        let exact = self.ref_impls.iter().filter(|(rt, _)| *rt == t).map(|(_, tr)| tr);
        let by_pat = self.ref_impl_pats.iter().filter(|p| matches!(p.0, Ty::Ref(..))).map(|p| &p.1);
        let candidates = exact
            .chain(by_pat)
            .filter(|tr| named.is_none_or(|n| n == tr.as_str()))
            .filter_map(|tr| {
                let d = self.traits.get(tr)?.iter().copied().find(|&d| {
                    let sg = &self.sigs[d as usize];
                    sg.has_body && sg.has_self && self.names[d as usize].rsplit("::").next() == Some(m)
                })?;
                (self.ref_impls.contains(&(t, tr.clone())) || self.ref_impl_pat_holds(t, tr)).then_some(d)
            });
        let (mut selected, mut ambiguous) = (None, false);
        for d in candidates {
            let rank = match self.sigs[d as usize].params.first() {
                Some(Ty::Ref(false, _)) => 1,
                Some(Ty::Ref(true, _)) => 2,
                _ => 0,
            };
            match selected {
                Some((first_rank, first)) if first_rank <= rank => ambiguous |= first_rank == rank && first != d,
                _ => {
                    selected = Some((rank, d));
                    ambiguous = false;
                }
            }
        }
        if ambiguous { Err(()) } else { Ok(selected.map(|(_, d)| d)) }
    }

    /// A generic impl for references (or Boxes, `impl<T: Parse> Parse for Box<T>`) is for t (`impl<T: Marker> Flag for
    /// &W<T>`): t is its self type as it is, not
    /// through a coercion (`&mut W<u8>` is not `&W<T>`), and its parameters' bounds hold of what they matched
    pub fn ref_impl_pat_holds(&self, t: Ty, tr: &str) -> bool {
        self.ref_impl_pats.iter().any(|(pt, ptr, n, bs)| {
            let mut sol = vec![None; *n];
            ptr == tr
                && self.match_ty_exact(*pt, t, &mut sol)
                && bs.iter().zip(&sol).all(|(bs, a)| match a {
                    Some(a) if !self.has_param(*a) => bs.iter().all(|b| relaxed_bound(b) || self.implements(*a, b)),
                    _ => true,
                })
        })
    }


    fn reread_assoc_values(&mut self, reread: &[(usize, usize, usize)], items: &[SrcItem], sums: &[Summary], mixed_editions: bool, edition: u16) {
        // (twice: a value may name one read again here)
        for _ in 0..2 {
            for &(at, ii, k) in reread {
                if mixed_editions {
                    self.edition = self.edition_of_item(ii, edition);
                }
                let a = &sums[ii].assocs[k];
                let gn: Vec<&str> = a.generics.iter().map(|g| g.as_str()).collect();
                if let Ok(v) = self.resolve_assoc_value(&a.value, &gn, items, ii) {
                    self.assocs[at].value = v;
                }
            }
        }
    }

    /// An associated array type may use a constant from the same impl as its length.
    fn resolve_assoc_value(&self, value: &TySyn, generics: &[&str], items: &[SrcItem], item: usize) -> R<Ty> {
        if let TySyn::Array(element, length) = value
            && let crate::lexer::ItemKind::ImplMember(header) = items[item].kind
            && let Some(length) = self.impl_array_length(length, items, header)
        {
            return self.resolve_g(&TySyn::Array(element.clone(), ArrLen::Lit(length?)), generics);
        }
        self.resolve_g(value, generics)
    }

    fn impl_array_length(&self, length: &ArrLen, items: &[SrcItem], header: u32) -> Option<R<u64>> {
        let ArrLen::Const(length) = length else { return None };
        let member = length.strip_prefix("Self::")?;
        let candidates = self.const_by_last.get(member)?;
        let constant = candidates.iter().map(|&index| &self.consts[index as usize]).find(|constant| {
            items[constant.item as usize].kind == crate::lexer::ItemKind::ImplMember(header)
        })?;
        Some(self.const_usize(&constant.name))
    }

    fn relayout_instances(&mut self) {
        for _ in 0..8 {
            let mut ids: Vec<(u32, u32, Vec<Ty>)> =
                self.structs.inst.lock().unwrap().iter().map(|((b, a), &id)| (id, *b, a.clone())).collect();
            ids.sort_by_key(|x| x.0);
            let mut changed = false;
            for (id, base, args) in ids {
                if args.iter().any(|&t| self.has_param(t)) {
                    continue;
                }
                let b = &self.structs[base as usize];
                if b.is_enum {
                    let mut vs = vec![];
                    for v in &b.variants {
                        let fs = v.fields.iter().map(|(n, t, _)| (n.clone(), self.subst(*t, &args))).collect();
                        vs.push((v.name.clone(), v.kind, fs, v.discr));
                    }
                    let tag = b.tag;
                    let (vs, size, align) = self.enum_layout(&b.name, vs, tag);
                    let d = self.structs.get_mut(id as usize);
                    if d.size != size || d.align != align {
                        changed = true;
                    }
                    d.variants = vs;
                    d.size = size;
                    d.align = align;
                } else {
                    let fs: Vec<(String, Ty)> =
                        b.fields.iter().map(|(n, t, _)| (n.clone(), self.subst(*t, &args))).collect();
                    let (fs, size, align) = self.adt_fields_layout(&b.name, fs);
                    let d = self.structs.get_mut(id as usize);
                    if d.size != size || d.align != align || d.fields.len() != fs.len() {
                        changed = true;
                    }
                    d.fields = fs;
                    d.size = size;
                    d.align = align;
                }
            }
            // (a non-generic definition is redone too when the size of one of its fields' instances changed:
            //  `enum ItemKind { Const(String, Option<Ty>, ..) }` when Option<Ty> was made before Ty)
            for id in 0..self.structs.len() {
                let b = &self.structs[id];
                if b.base.is_some() || !b.generics.is_empty() || b.name.starts_with('#') {
                    continue;
                }
                if b.is_enum {
                    let vs: Vec<(String, VariantKind, Vec<(String, Ty)>, i64)> = b
                        .variants
                        .iter()
                        .map(|v| (v.name.clone(), v.kind, v.fields.iter().map(|(n, t, _)| (n.clone(), *t)).collect::<Vec<(String, Ty)>>(), v.discr))
                        .collect();
                    let tag = b.tag;
                    let (vs, size, align) = self.enum_layout(&b.name, vs, tag);
                    let d = self.structs.get_mut(id);
                    let moved = d.variants.iter().zip(&vs).any(|(a, b)| a.fields.iter().zip(&b.fields).any(|(x, y)| x.2 != y.2));
                    if d.size != size || d.align != align || moved {
                        changed = true;
                    }
                    d.variants = vs;
                    d.size = size;
                    d.align = align;
                } else {
                    let fs: Vec<(String, Ty)> = b.fields.iter().map(|(n, t, _)| (n.clone(), *t)).collect();
                    let (fs, size, align) = self.adt_fields_layout(&b.name, fs);
                    let d = self.structs.get_mut(id);
                    let moved = d.fields.iter().zip(&fs).any(|(x, y)| x.2 != y.2);
                    if d.size != size || d.align != align || moved {
                        changed = true;
                    }
                    d.fields = fs;
                    d.size = size;
                    d.align = align;
                }
            }
            if !changed {
                break;
            }
        }
    }

    pub fn instantiate(&self, base: u32, mut args: Vec<Ty>) -> R<u32> {
        // A substituted `Cow<B>` still chooses its representation by the borrowed type.
        // String Cows use `__CowStr`; slice Cows use the prelude's `Cow<T>` over the element type.
        if let [borrowed @ (Ty::Str | Ty::Slice(_))] = args.as_slice()
            && self.struct_index.get("Cow") == Some(&base)
            && self.struct_item.get(base as usize).is_some_and(|&item| item >= self.std_items_from)
        {
            match *borrowed {
                Ty::Str => return self.struct_index.get("__CowStr").copied().ok_or_else(|| "cannot find type `Cow`".into()),
                Ty::Slice(element) => args[0] = *element,
                _ => unreachable!(),
            }
        }
        if let Some(&id) = self.structs.inst.lock().unwrap().get(&(base, args.clone())) {
            return Ok(id);
        }
        // A type holding itself (in a Box or the like, `Node<T> { next: Option<Box<Node<T>>> }`): when an instance
        // being built is requested again, reserve its id and return it (the outer request fills it in when done)
        let key = (base, args.clone());
        // (recursion whose type arguments nest deeper (`struct A<T> { y: A<A<T>> }`) or a closure holding itself
        // never ends: as with rustc's recursion limit, too deep is an error)
        if INSTANTIATING.with(|v| v.borrow().len()) > 64 {
            return Err(format!("reached the recursion limit while instantiating `{}`", self.structs[base as usize].name));
        }
        // (known from the definitions before the instance exists: a placeholder handed out to a recursive request
        // carries the tag too)
        let dst = self.instance_unsized(base, &args);
        let tag = if dst { DST_TAG } else { 0 };
        let pending = INSTANTIATING.with(|v| {
            let mut v = v.borrow_mut();
            match v.iter_mut().find(|e| e.0 == key) {
                Some(e) => Some(*e.1.get_or_insert_with(|| {
                    let b = &self.structs[base as usize];
                    let mut d = StructDef::blank(self.inst_name(&b.name, &args), b.is_enum);
                    d.base = Some(base);
                    d.args = args.clone();
                    d.symbolic = args.iter().any(|&t| self.has_param(t));
                    self.structs.push(d) | tag
                })),
                None => {
                    v.push((key.clone(), None));
                    None
                }
            }
        });
        if let Some(id) = pending {
            return Ok(id);
        }
        let r = self.instantiate_inner(base, args);
        let placeholder = INSTANTIATING.with(|v| v.borrow_mut().pop().and_then(|e| e.1));
        let d = r?;
        let mut g = self.structs.inst.lock().unwrap();
        if let Some(&id) = g.get(&key) {
            return Ok(id);
        }
        // When the last field is unsized (`[T]` / `str` / such a struct), mark the id (`&S<[T]>` is a fat pointer)
        // (from the definition's last field: a symbolic instance (`Fat<[T]>`) has no laid-out fields)
        let id = match placeholder {
            Some(pid) => {
                self.structs.replace(pid, d);
                pid
            }
            None => {
                // An associated type can reveal an unsized field only after substitution.
                let tag = if tag == 0
                    && d.fields.last().is_some_and(|&(_, tail, _)| tail.is_unsized())
                    && self.structs[base as usize].fields.last().is_some_and(|&(_, tail, _)| matches!(tail, Ty::Assoc(_)))
                {
                    DST_TAG
                } else {
                    tag
                };
                self.structs.push(d) | tag
            }
        };
        g.insert(key, id);
        Ok(id)
    }

    /// Instance name `Name<A, B>` (`(A, B)` for tuples). Nested closure types (`dup(dup(..))`) double the name
    /// per level: one over 512 bytes becomes its head plus a hash of the whole (the hash keeps symbol names distinct)
    fn inst_name(&self, base_name: &str, args: &[Ty]) -> String {
        let names: Vec<String> = args.iter().map(|&t| self.tn(t)).collect();
        let full = if is_tuple_name(base_name) {
            if names.len() == 1 { format!("({},)", names[0]) } else { format!("({})", names.join(", ")) }
        } else {
            format!("{}<{}>", base_name, names.join(", "))
        };
        if full.len() <= 512 {
            return full;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        full.hash(&mut h);
        let mut cut = 200;
        while !full.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}…#{:016x}>", &full[..cut], h.finish())
    }

    /// Whether t, a definition's last field type with args for its parameters, is unsized (`[T]`, `str`, a struct
    /// with such a tail). Read from the definitions without instantiating (a recursive type's instance is not in the
    /// cache yet when this is asked)
    fn tail_unsized(&self, base: u32, t: Ty, param_unsized: &dyn Fn(u8) -> bool, depth: u32) -> bool {
        // (a parameter not declared `?Sized` is not unsized: `Bar<dyn Debug>` with `struct Bar<T>(T)` is an error
        // (E0277), not a struct with an unsized tail)
        let may = |b: u32, i: u8| self.unsized_params.get(&b).is_some_and(|v| v.contains(&(i as usize)));
        match t {
            Ty::Slice(_) | Ty::Str | Ty::Dyn(_) => true,
            Ty::Param(i) => may(base, i) && param_unsized(i),
            Ty::Struct(_) if t.is_dst_struct() => true,
            // (a struct application as the tail (`Middle<T>` ending in `Inner<T>`): its definition's tail, with its
            // parameters unsized when its arguments are; an indirection (`Box<Inner<T>>`) is not a struct here)
            Ty::Struct(s) if depth < 64 => {
                let sd = &self.structs[s as usize];
                let Some(b) = sd.base else { return false };
                let bd = &self.structs[b as usize];
                if bd.is_enum {
                    return false;
                }
                let args = &sd.args;
                let inner = |j: u8| args.get(j as usize).is_some_and(|&a| self.tail_unsized(base, a, param_unsized, depth + 1));
                match bd.fields.last() {
                    Some(&(_, lt, _)) => self.tail_unsized(b, lt, &inner, depth + 1),
                    // (a definition not resolved yet: from its last field as written)
                    None => self.tail_syn_unsized(b, &inner, depth + 1),
                }
            }
            _ => false,
        }
    }

    /// Whether the instance of base with args has an unsized tail (its id carries DST_TAG)
    fn instance_unsized(&self, base: u32, args: &[Ty]) -> bool {
        self.instance_unsized_with(base, args, &|a| self.maybe_unsized(a))
    }

    /// instance_unsized with may saying which arguments may be unsized (a definition's `?Sized` parameters too)
    fn instance_unsized_with(&self, base: u32, args: &[Ty], may: &dyn Fn(Ty) -> bool) -> bool {
        let b = &self.structs[base as usize];
        if b.is_enum {
            return false;
        }
        // (a placeholder of a `?Sized` parameter counts: `Bar<T>` with `struct Bar<T: ?Sized>` may be unsized)
        let oracle = |i: u8| args.get(i as usize).is_some_and(|&a| may(a));
        match b.fields.last() {
            Some(f) => self.tail_unsized(base, f.1, &oracle, 0),
            // (the definition's fields are not resolved yet: from its last field as written)
            None => self.tail_syn_unsized(base, &oracle, 0),
        }
    }

    /// tail_unsized from a definition's last field as written (tail_syn), for a definition not resolved yet
    fn tail_syn_unsized(&self, base: u32, param_unsized: &dyn Fn(u8) -> bool, depth: u32) -> bool {
        let Some((gens, last)) = self.tail_syn.get(&base) else { return false };
        let may = |i: usize| self.unsized_params.get(&base).is_some_and(|v| v.contains(&i));
        // (a type as written, in the parameters' terms: unsized when it is `[T]` / `str` / `dyn Tr`, an unsized
        // parameter, or a struct application whose tail is)
        fn syn_unsized(p: &Program, gens: &[String], t: &TySyn, may: &dyn Fn(usize) -> bool, pu: &dyn Fn(u8) -> bool, depth: u32) -> bool {
            match t {
                TySyn::Slice(_) | TySyn::Str | TySyn::Dyn(_) => true,
                TySyn::Named(n) if gens.iter().any(|g| g == n) => gens.iter().position(|g| g == n).is_some_and(|i| may(i) && pu(i as u8)),
                // (an alias (`type Alias<T: ?Sized> = Inner<T>`): its body, its parameters being the arguments)
                TySyn::Named(n) | TySyn::App(n, _) if depth < 64 && p.aliases.contains_key(n) && !p.struct_index.contains_key(n) => {
                    let (ag, body) = &p.aliases[n];
                    let args: &[TySyn] = match t {
                        TySyn::App(_, a) => a,
                        _ => &[],
                    };
                    if args.len() != ag.len() {
                        return false;
                    }
                    let inner = |k: u8| args.get(k as usize).is_some_and(|a| syn_unsized(p, gens, a, may, pu, depth + 1));
                    syn_unsized(p, ag, body, &|_| true, &inner, depth + 1)
                }
                TySyn::Named(n) if depth < 64 => p.struct_index.get(n).is_some_and(|&sid| {
                    p.nongeneric_struct_ids[sid as usize].is_some() && p.tail_syn_unsized(sid, &|_| false, depth + 1)
                }),
                TySyn::App(n, args) if depth < 64 => {
                    let Some(&sid) = p.struct_index.get(n) else { return false };
                    let inner = |k: u8| args.get(k as usize).is_some_and(|a| syn_unsized(p, gens, a, may, pu, depth + 1));
                    let bd = &p.structs[sid as usize];
                    match bd.fields.last() {
                        Some(&(_, lt, _)) if !bd.is_enum => p.tail_unsized(sid, lt, &inner, depth + 1),
                        _ => p.tail_syn_unsized(sid, &inner, depth + 1),
                    }
                }
                _ => false,
            }
        }
        syn_unsized(self, gens, last, &may, param_unsized, depth)
    }

    fn instantiate_inner(&self, base: u32, args: Vec<Ty>) -> R<StructDef> {
        let b = &self.structs[base as usize];
        if b.generics.len() != args.len() {
            return Err(format!(
                "`{}` takes {} type arguments, but {} were given",
                b.name,
                b.generics.len(),
                args.len()
            ));
        }
        let symbolic = args.iter().any(|&t| self.has_param(t));
        let name = self.inst_name(&b.name, &args);
        let mut d = StructDef::blank(name, b.is_enum);
        d.base = Some(base);
        d.args = args.clone();
        d.symbolic = symbolic;
        d.tag = b.tag;
        if !symbolic {
            if b.is_enum {
                let mut vs = vec![];
                for v in &b.variants {
                    let fs = v
                        .fields
                        .iter()
                        .map(|(n, t, _)| (n.clone(), self.subst(*t, &args)))
                        .collect();
                    vs.push((v.name.clone(), v.kind, fs, v.discr));
                }
                let (vs, size, align) = self.enum_layout(&b.name, vs, b.tag);
                d.variants = vs;
                d.size = size;
                d.align = align;
            } else {
                let fs: Vec<(String, Ty)> = b
                    .fields
                    .iter()
                    .map(|(n, t, _)| (n.clone(), self.subst(*t, &args)))
                    .collect();
                let (fs, size, align) = self.adt_fields_layout(&b.name, fs);
                d.fields = fs;
                d.size = size;
                d.align = align;
            }
        }
        Ok(d)
    }

    /// Lays out the fields in declaration order with natural alignment (like repr(C))
    /// The layout of a struct named name (a union: every field at offset 0)
    fn adt_fields_layout(&self, name: &str, fields: Vec<(String, Ty)>) -> (Vec<(String, Ty, u32)>, u32, u32) {
        // (`#[repr(packed(N))]`: each field aligned to at most N; `#[repr(align(N))]`: the whole to at least N)
        let pack = self.packed.get(name).copied().unwrap_or(u32::MAX);
        let min = self.min_align.get(name).copied().unwrap_or(1);
        if !self.unions.contains(name) {
            let (out, size, align) = if 1 < pack && pack < u32::MAX && !self.repr_c.contains(name) {
                self.packed_rust_layout(fields, pack)
            } else {
                self.struct_layout_packed(fields, pack)
            };
            let align = align.max(min);
            return (out, size.next_multiple_of(align), align);
        }
        let (mut size, mut align) = (0u32, min);
        let mut out = vec![];
        for (n, t) in fields {
            let (sz, al) = self.size_align(t);
            size = size.max(sz);
            align = align.max(al.max(1).min(pack));
            out.push((n, t, 0));
        }
        (out, size.next_multiple_of(align), align)
    }

    /// A Rust packed struct groups fields by their capped alignment, keeping a DST tail last.
    fn packed_rust_layout(&self, fields: Vec<(String, Ty)>, pack: u32) -> (Vec<(String, Ty, u32)>, u32, u32) {
        let mut out: Vec<_> = fields.into_iter().map(|(name, ty)| (name, ty, 0)).collect();
        let mut order: Vec<_> = out.iter().enumerate().map(|(index, &(_, ty, _))| {
            let (size, align) = self.size_align(ty);
            (index, size, align.max(1).min(pack))
        }).collect();
        let fixed_fields = order.len() - usize::from(out.last().is_some_and(|&(_, ty, _)| ty.is_unsized()));
        order[..fixed_fields].sort_by_key(|&(_, _, align)| std::cmp::Reverse(align));
        let (mut offset, mut align) = (0u32, 1u32);
        for (index, size, field_align) in order {
            offset = offset.next_multiple_of(field_align);
            out[index].2 = offset;
            offset += size;
            align = align.max(field_align);
        }
        (out, offset.next_multiple_of(align), align)
    }

    fn struct_layout(&self, fields: Vec<(String, Ty)>) -> (Vec<(String, Ty, u32)>, u32, u32) {
        self.struct_layout_packed(fields, u32::MAX)
    }

    fn struct_layout_packed(&self, fields: Vec<(String, Ty)>, pack: u32) -> (Vec<(String, Ty, u32)>, u32, u32) {
        let mut out = vec![];
        let (mut off, mut align) = (0u32, 1u32);
        for (n, t) in fields {
            let (sz, al) = self.size_align(t);
            // (a type not laid out yet (a recursive type under construction) has alignment 0: alignment is at least 1)
            let al = al.max(1).min(pack);
            off = off.next_multiple_of(al);
            out.push((n, t, off));
            off += sz;
            align = align.max(al);
        }
        (out, off.next_multiple_of(align), align)
    }

    /// The tag (discriminant) goes first, and the payload in an area all variants share
    fn enum_layout(
        &self,
        name: &str,
        vs: Vec<(String, VariantKind, Vec<(String, Ty)>, i64)>,
        tag: Ty,
    ) -> (Vec<VariantDef>, u32, u32) {
        // (an enum of no variants has no values: no tag, size 0, as rustc lays it out)
        if vs.is_empty() {
            return (vec![], 0, self.min_align.get(name).copied().unwrap_or(1).max(1));
        }
        let tag_size = tag.bits() / 8;
        // (`#[repr(u8)]` and the like on an enum with fields (RFC 2195): each variant is laid out as a `#[repr(C)]`
        // struct of the tag and its fields, the enum as their union)
        if self.reprs.contains_key(name) && !self.repr_c.contains(name) && vs.iter().any(|v| !v.2.is_empty()) {
            let (mut size, mut align) = (tag_size, tag_size.max(1).max(self.min_align.get(name).copied().unwrap_or(1)));
            let mut out = vec![];
            for (vn, kind, fs, discr) in vs {
                let mut all = vec![("#tag".to_string(), tag)];
                all.extend(fs);
                let (f, sz, al) = self.struct_layout(all);
                size = size.max(sz);
                align = align.max(al);
                out.push(VariantDef { name: vn, kind, fields: f.into_iter().skip(1).collect(), discr });
            }
            return (out, size.next_multiple_of(align), align);
        }
        let mut laid = vec![];
        let (mut pmax, mut palign) = (0u32, 1u32);
        for (_, _, fs, _) in &vs {
            let (f, sz, al) = self.struct_layout(fs.clone());
            pmax = pmax.max(sz);
            palign = palign.max(al);
            laid.push(f);
        }
        let poff = tag_size.next_multiple_of(palign.max(1));
        let align = palign.max(tag_size).max(1).max(self.min_align.get(name).copied().unwrap_or(1));
        let out = vs
            .into_iter()
            .zip(laid)
            .map(|((name, kind, _, discr), f)| VariantDef {
                name,
                kind,
                fields: f.into_iter().map(|(n, t, o)| (n, t, o + poff)).collect(),
                discr,
            })
            .collect();
        (out, (poff + pmax).next_multiple_of(align), align)
    }

    /// Whether the result of fn id may hold a value of its type parameter k: the result names k, or another type
    /// parameter whose bounds and k's mention each other (`T: From<D>`). Not through an associated type (`D::Error`),
    /// whose value an impl gives apart from D's own lifetime; a type parameter of no bound in common with k (a trait
    /// method's `Self` beside its `D: Deserializer<'de>`) is chosen apart from k's value
    /// Whether the trait a bound names (`Serializer<..>`'s head, a path or a mangled name) bounds an associated type of
    /// its own (`type SerializeMap: SerializeMap<..>`)
    pub fn has_assoc_bounds(&self, head: &str) -> bool {
        let (full, last) = self.assoc_bound_traits.get_or_init(|| {
            let full: FxSet<String> = self.assoc_bounds.keys().map(|(t, _)| t.clone()).collect();
            let last = full.iter().map(|t| t.rsplit("__").next().unwrap_or(t).to_string()).collect();
            (full, last)
        });
        full.contains(head) || head.rsplit("::").next().is_some_and(|l| last.contains(l))
    }

    pub fn ret_names_param(&self, id: u32, k: u8) -> bool {
        fn named(prog: &Program, t: Ty, depth: u32, out: &mut Vec<u8>) -> bool {
            match t {
                Ty::Param(p) => {
                    out.push(p);
                    false
                }
                _ if depth >= 8 => true,
                Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => named(prog, *i, depth + 1, out),
                Ty::Struct(sid) => {
                    let st = &prog.structs[sid as usize];
                    st.symbolic && st.args.iter().any(|&a| named(prog, a, depth + 1, out))
                }
                Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| named(prog, a, depth + 1, out)),
                Ty::Assoc(_) => false,
                // (a `dyn` with type parameters in it: not known which)
                Ty::Dyn(_) => prog.has_param(t),
                _ => false,
            }
        }
        let Some(sig) = self.sigs.get(id as usize) else { return true };
        let Some((kn, kb)) = sig.generics.get(k as usize) else { return true };
        // (only the fn's own parameters: one of the impl's or the trait's is part of the self type, which may keep the
        // value (`v.push(&x)` of `Vec<T>`, `f.call(&x)` of `F: FnLike<&'a isize, R>`))
        if !self.fn_sized_gens.get(&id).is_some_and(|own| own.contains(&(k as usize))) {
            return true;
        }
        // (a bound that names a lifetime, with a `&mut` parameter (`&mut self` of `P<'a>`) the value may be stored in:
        // `fn put<S: Into<&'a u8>>(&mut self, s: S)`)
        if kb.iter().any(|b| b.contains('\'')) && sig.params.iter().any(|t| matches!(t, Ty::Ref(true, _))) {
            return true;
        }
        let mut ps = vec![];
        if named(self, sig.ret, 0, &mut ps) || ps.contains(&k) {
            return true;
        }
        let mentions = |bounds: &[String], name: &str| {
            bounds.iter().any(|b| b.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == name))
        };
        ps.iter().any(|&j| {
            sig.generics.get(j as usize).is_none_or(|(jn, jb)| mentions(jb, kn) || mentions(kb, jn))
        })
    }

    /// Whether type parameters remain in the type
    pub fn has_param(&self, t: Ty) -> bool {
        match t {
            Ty::Param(_) => true,
            Ty::Array(_, n) if n >= CONST_LEN_BASE => true,
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => {
                self.has_param(*i)
            }
            Ty::Struct(sid) => self.structs[sid as usize].symbolic,
            Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| self.has_param(a)),
            // An associated type is not a concrete type (it only appears when type parameters are involved)
            Ty::Assoc(_) => true,
            // (`dyn A<T>`: its marks, dyn_canon)
            Ty::Dyn(s) => s.contains(PMARK) && dyn_marks(s).next().is_some(),
            _ => false,
        }
    }

    /// The normalizes-to goal `<t as tr>::name` (issue #2): the value the impls of tr give for t. Not by the name
    /// alone, as assoc_of: an impl of another trait with an associated type of the same name is not t's here. None
    /// (not known) when no impl of the program's says (std's the prelude does not write out), when the value still
    /// has a parameter in it, or when the impls that match t disagree (`impl Tr<u8> for X` and `impl Tr<u16> for X`)
    pub fn normalize(&self, t: Ty, tr: &str, name: &str) -> Option<Ty> {
        let key = (t, tr.to_string(), name.to_string());
        if let Some(&r) = self.normalized.lock().unwrap().get(&key) {
            return r;
        }
        let r = self.normalize0(t, tr, name);
        self.normalized.lock().unwrap().insert(key, r);
        r
    }

    fn normalize0(&self, t: Ty, tr: &str, name: &str) -> Option<Ty> {
        // Box's Deref is built in, so there is no associated type declaration to search.
        if name == "Target" && matches!(tr, "Deref" | "DerefMut") && !self.user_traits.contains(tr)
            && let Ty::Box(target) = t
        {
            return Some(*target);
        }
        // (a trait object's binding, of its trait or a supertrait's associated type)
        if let Some(v) = self.dyn_binding(t, Some(tr), name) {
            return Some(v);
        }
        // (by name and the struct the self type is of: u32::MAX for a self type of another kind, a parameter's
        // too, which any t may match)
        let head = |p: &Program, t: Ty| match t {
            Ty::Struct(sid) => p.base_of(sid),
            _ => u32::MAX,
        };
        let index = self.assoc_index.get_or_init(|| {
            let mut m: FxMap<(String, u32), Vec<u32>> = FxMap::default();
            for (i, a) in self.assocs.iter().enumerate() {
                if !a.trait_name.is_empty() && a.ngat == 0 {
                    m.entry((a.name.clone(), head(self, a.self_ty))).or_default().push(i as u32);
                }
            }
            m
        });
        let mut found: Option<Ty> = None;
        let h = head(self, t);
        let own = index.get(&(name.to_string(), h)).map(|v| v.as_slice()).unwrap_or_default();
        let other = if h == u32::MAX { &[][..] } else { index.get(&(name.to_string(), u32::MAX)).map(|v| v.as_slice()).unwrap_or_default() };
        for &i in own.iter().chain(other) {
            let a = &self.assocs[i as usize];
            // (the impl's trait by its own name, as AssocDef keeps it: `ops::Add` is `Add`)
            if a.trait_name != tr.rsplit("::").next().unwrap_or(tr) {
                continue;
            }
            // (match_ty lets `&mut` meet `&` and a pointer meet a reference, as a call coerces: a self type does not)
            if !self.refs_agree(a.self_ty, t, 0) {
                continue;
            }
            let mut sol = vec![None; a.ngen];
            if !self.match_ty(a.self_ty, t, &mut sol) {
                continue;
            }
            let args: Vec<Ty> = sol.into_iter().collect::<Option<Vec<Ty>>>()?;
            // (a value with a projection in it, `type A = T::A;`, is not known: subst would look the projection up by
            // its name alone, whatever trait T's bound names)
            if self.mentions_assoc(a.value) {
                return None;
            }
            let v = self.subst(a.value, &args);
            if self.has_param(v) || found.is_some_and(|f| f != v) {
                return None;
            }
            found = Some(v);
        }
        found
    }

    /// The first of fn `base`'s where clauses on other than a parameter that its instance for `args` does not meet
    /// (`where T::A: Bar`), as the instance's error: none when they hold or cannot be told
    /// Whether an impl of the program's of trait tr is for a reference (`impl Tr for &S`, `impl<T> Tr for &W<T>`,
    /// `impl<T: Tr> Tr for &T`)
    pub fn ref_impls_trait(&self, tr: &str) -> bool {
        self.ref_impls.iter().any(|(_, t)| t == tr) || self.ref_impl_pats.iter().any(|(_, t, _, _)| t == tr) || self.ref_impls_of.contains_key(tr)
    }

    pub fn fn_pred_error(&self, base: u32, args: &[Ty]) -> Option<String> {
        // (the where clauses on other than a parameter, `where T::A: Bar`: the type each names for these arguments,
        // normalized by the trait that gives it, must meet the bound. Bounds of the program's traits only, as for the
        // nested goals of impls)
        let b = &self.sigs[base as usize];
        let preds = self.fn_preds.get(&base)?;
        let names: Vec<&str> = b.generics.iter().map(|g| g.0.as_str()).collect();
        for (syn, qtr, bounds) in preds {
            let Some(st) = self.pred_subject(syn, qtr, b, &names, args) else { continue };
            // (a trait object for the bound, `where T::A: Obj` with T::A a `dyn Obj<..>`: its bindings against its
            // trait's bounds on them, before the impls are left out for it below)
            if matches!(st, Ty::Dyn(_)) && self.item_of.get(base as usize).copied().flatten().is_some_and(|i| i < self.prelude_from) {
                for tr in bounds {
                    if let Some((proj, want, got)) = self.dyn_assoc_binding_mismatch(st, tr) {
                        return Some(format!("type mismatch resolving `{proj} == {}`: it is `{}` (E0271)", self.tn(want), self.tn(got)));
                    }
                }
            }
            // (nor a type implements does not see the program's impls for: a Box, an array, a slice, a type with a
            // trait object in it; as for the supertraits and item bounds of impls)
            if self.opaque_to_impls(st) {
                continue;
            }
            // (`for<'b> &'b I: Iterator<Item = &'b ()>` with I a Map: no impl of std's makes a shared reference an
            // iterator, nor one of the program's but one for a reference. Whatever the reference is to, a placeholder's
            // closure too (`self.bar(collection)` in bar's own body, relate-bound-region-ice-144033); not in the
            // instance that checks the fn's own body, nor of a placeholder itself, which a where clause may give)
            if let Ty::Ref(false, inner) = st {
                let own_body = args.iter().all(|&a| matches!(a, Ty::Struct(s) if self.is_placeholder(s)));
                let iter = bounds.iter().any(|tr| tr.split('<').next().unwrap_or(tr).trim() == "Iterator");
                if iter && !own_body && !matches!(*inner, Ty::Struct(s) if self.is_placeholder(s)) && !self.ref_impls_trait("Iterator") {
                    return Some(format!("`{}` is not an iterator: the trait `Iterator` is not implemented for it {}", self.tn(st), crate::traits::SOLVED_NO));
                }
            }
            // (nor one with a placeholder in it: the instance checks the generic fn's own body, where its where
            // clauses are what it may assume, not what it must prove (`where &'max G: Get`))
            if self.holds_placeholder(st, 0) {
                continue;
            }
            for tr in bounds {
                // (its bindings too, `where W<T>: Tr<A = u32>`, as for a parameter's bounds: of the program's fns)
                let own = self.item_of.get(base as usize).copied().flatten().is_some_and(|i| i < self.prelude_from);
                if let Some((proj, want, got)) = own.then(|| self.binding_mismatch(st, tr, &names, args)).flatten() {
                    return Some(format!("type mismatch resolving `{proj} == {}`: it is `{}` (E0271)", self.tn(want), self.tn(got)));
                }
                let tname = tr.split('<').next().unwrap_or(tr).trim();
                if !self.user_traits.contains(tname) {
                    // (a std trait the program's struct or enum derives (`where for<'a> S<'a, T>: Clone` with
                    // `#[derive(Clone)] struct S<'a, T>(&'a T)`): the derived impl asks it of each type argument, as
                    // rustc's derive does (derives/imperfect-derive-higher-ranked.rs))
                    if let Some(e) = self.derived_pred_error(st, tname) {
                        return Some(e);
                    }
                    continue;
                }
                // (the bound's type arguments for these arguments too, normalized as the subject is (`where u8: FI<X>`,
                // `for<'a> Self::Item<'a>: FuncInput<'a, Self::Item<'a>>`): the solver reads them as written, and a
                // blanket impl's where clauses on them were unknown (generic-associated-types/issue-101020.rs))
                let inst = self.pred_bound_args(tr, b, &names, args);
                let text = inst.as_ref().map(|(n, ts)| format!("{n}<{}>", ts.iter().map(|&t| self.tn(t)).collect::<Vec<_>>().join(", ")));
                let tri = text.as_deref().unwrap_or(tr);
                match self.evaluate(st, tri) {
                    Certainty::No => return Some(format!("the trait bound `{}: {tri}` is not satisfied (E0277)", self.tn(st))),
                    Certainty::Maybe(MaybeCause::Cycle) => {
                        return Some(format!("overflow evaluating the requirement `{}: {tri}` (E0275)", self.tn(st)));
                    }
                    _ => {}
                }
                // (and by the trait solver, where the bound has type arguments: a blanket impl's where clauses on its
                // other parameters count (`impl<T, F> FI<F> for T where F: Foo<T>`), which evaluate does not read)
                if inst.is_some() || (tr.contains('<') && !args.iter().any(|&a| self.names_placeholder(a, 0))) {
                    let h = match inst {
                        Some((n, ts)) => self.tdb.holds_with(self, st, &n, ts),
                        None => self.tdb.holds_in(self, st, tr, &names, args),
                    };
                    if h == crate::traits::Ans::No {
                        return Some(format!("the trait bound `{}: {tri}` is not satisfied (E0277)", self.tn(st)));
                    }
                }
            }
        }
        None
    }

    /// A bound `tr` of a fn's where clause: its trait's name, and its type arguments as these arguments `args` of the
    /// fn's parameters `names` make them (pred_subject). None when it has none, or bindings or `Fn(..)` sugar, or one is
    /// not known or names a placeholder or a closure
    fn pred_bound_args(&self, tr: &str, sig: &FnSig, names: &[&str], args: &[Ty]) -> Option<(String, Vec<Ty>)> {
        if !tr.contains('<') || tr.contains('=') || tr.contains('(') {
            return None;
        }
        let (n, a) = crate::ast_summary::bound_args(tr)?;
        if a.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(a.len());
        for x in &a {
            let t = self.pred_subject(x, "", sig, names, args)?;
            if self.has_param(t) || self.names_placeholder(t, 0) || matches!(t, Ty::Struct(s) if self.closure_of_struct.contains_key(&self.base_of(s))) {
                return None;
            }
            out.push(t);
        }
        Some((n, out))
    }

    /// fn_pred_error of a std trait `tr` that the program's struct or enum `t` is of derives: the first of its type
    /// arguments that surely does not implement it, as the derived impl's bounds ask. Surely: a `&mut` for Clone and
    /// Copy, or a struct or enum of the program's, whose impls are all known (the trait solver does not know all of
    /// std's for std's types: `fn(u8) -> u8: Debug`)
    fn derived_pred_error(&self, t: Ty, tr: &str) -> Option<String> {
        if !matches!(tr, "Clone" | "Copy" | "Debug" | "Default" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash") {
            return None;
        }
        let Ty::Struct(s) = t else { return None };
        let b = self.base_of(s);
        if !self.struct_item.get(b as usize).is_some_and(|&i| i < self.prelude_from) || !self.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == tr)) {
            return None;
        }
        let own = |a: Ty| matches!(a, Ty::Struct(x) if !self.is_placeholder(x) && !self.is_tuple(x) && self.struct_item.get(self.base_of(x) as usize).is_some_and(|&i| i < self.prelude_from));
        let fails = |a: Ty| (matches!(a, Ty::Ref(true, _)) && matches!(tr, "Clone" | "Copy")) || (own(a) && matches!(self.evaluate(a, tr), Certainty::No));
        let a = self.structs[s as usize].args.iter().copied().find(|&a| fails(a))?;
        Some(format!("the trait bound `{}: {tr}` is not satisfied (E0277)", self.tn(a)))
    }

    /// The type a where clause on other than a parameter names for the arguments `args` of a fn's parameters
    /// `names` (Insts::request). A projection is a normalizes-to goal: `<T as Tr>::A` by Tr's impls, `T::A` by those of
    /// the traits T's bounds name, which must agree. None when it is not known (a parameter is left, nothing
    /// normalizes it, or a projection is inside another type, which subst would look up by its name alone)
    pub fn pred_subject(&self, syn: &crate::types::TySyn, qtr: &str, sig: &FnSig, names: &[&str], args: &[Ty]) -> Option<Ty> {
        // (a projection is taken apart before it is resolved: resolve_g would look `<u8 as Q>::A`, whose base is
        // concrete, up by the name A alone, whatever trait gives it)
        if let crate::types::TySyn::Assoc(bsyn, name) = syn {
            if let Some(qualified) = name.strip_prefix(crate::ast_types::TARGS_PREFIX) {
                let TySyn::Tuple(parts) = bsyn.as_ref() else { return None };
                let (base, trait_arguments) = parts.split_first()?;
                let (trait_name, member) = qualified.split_once('#')?;
                let member = member.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(member);
                let base = self.pred_subject(base, "", sig, names, args)?;
                let trait_arguments = trait_arguments.iter().map(|arg| self.pred_subject(arg, "", sig, names, args)).collect::<Option<Vec<_>>>()?;
                return self.assoc_of_targs(base, trait_name, &trait_arguments, member);
            }
            // (a qualified path's trait is marked in the name, `#tr:Tr:A` of `<X as Tr>::A` (tysyn): the name without
            // it, and that trait when the caller has none)
            let (name, mtr) = crate::ast_types::split_trait_assoc(name);
            if name.starts_with(crate::ast_types::GAT_PREFIX) {
                return None;
            }
            let qtr = if qtr.is_empty() { mtr.unwrap_or("") } else { qtr };
            // (`<i32 as Local>::Output` is marked as not std's: normalize asks the impls of the trait it names anyway)
            let name = name.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(name);
            let bt = if matches!(bsyn.as_ref(), TySyn::Assoc(_, name) if name.starts_with(crate::ast_types::TARGS_PREFIX)) {
                self.pred_subject(bsyn, "", sig, names, args)?
            } else {
                self.resolve_g(bsyn, names).ok()?
            };
            let a = crate::types::AssocTy { base: bt, name: name.to_string() };
            return self.projection_subject(&a, qtr, sig, args);
        }
        let t = self.resolve_g(syn, names).ok()?;
        if self.mentions_assoc(t) {
            return None;
        }
        let t = self.subst(t, args);
        (!self.has_param(t)).then_some(t)
    }

    /// pred_subject's projection `<base as qtr>::name` (`base::name` when qtr is empty), normalized
    fn projection_subject(&self, a: &crate::types::AssocTy, qtr: &str, sig: &FnSig, args: &[Ty]) -> Option<Ty> {
        {
            let base = match a.base {
                // (a projection of a projection through its trait, `<I::Item as Pair>::First`: the inner one first)
                Ty::Assoc(inner) if !qtr.is_empty() => {
                    let (n, mtr) = crate::ast_types::split_trait_assoc(&inner.name);
                    if n.starts_with(crate::ast_types::GAT_PREFIX) {
                        return None;
                    }
                    let n = n.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(n);
                    self.projection_subject(&crate::types::AssocTy { base: inner.base, name: n.to_string() }, mtr.unwrap_or(""), sig, args)?
                }
                _ => self.subst(a.base, args),
            };
            if self.has_param(base) || self.mentions_assoc(base) {
                return None;
            }
            let mut traits: Vec<String> = if !qtr.is_empty() {
                vec![qtr.to_string()]
            } else if let Ty::Param(i) = a.base {
                let mut v: Vec<String> = sig.generics.get(i as usize)?.1.iter().map(|b| b.split('<').next().unwrap_or(b).trim().to_string()).collect();
                // (`Self::A` in a method of a blanket impl, `impl<T> Tr for T`: by the impl's trait too)
                if let (Some(tr), true) = (sig.impl_trait.as_deref(), sig.self_ty == Some(a.base)) {
                    v.push(tr.split('<').next().unwrap_or(tr).trim().to_string());
                }
                v
            } else {
                // (`Self::A` in a method of `impl Tr for S`: by the impl's trait, and its supertraits below)
                let tr = sig.impl_trait.as_deref()?;
                vec![tr.split('<').next().unwrap_or(tr).trim().to_string()]
            };
            // (a qualified projection is its trait's own associated type when that trait gives one: `<T as Sub>::A`)
            if !qtr.is_empty() {
                if let Some(v) = self.normalize(base, qtr, &a.name) {
                    return Some(v);
                }
            }
            // (and their supertraits, which may declare it: `T::A` of `T: Sub` with `trait Sub: Super` and `Super::A`)
            let mut k = 0;
            while k < traits.len() && traits.len() < 64 {
                for sup in self.trait_supers.get(&traits[k]).into_iter().flatten() {
                    let sup = sup.split('<').next().unwrap_or(sup).trim().to_string();
                    if !traits.contains(&sup) {
                        traits.push(sup);
                    }
                }
                k += 1;
            }
            let mut found = None;
            for tr in &traits {
                if let Some(v) = self.normalize(base, tr, &a.name) {
                    if found.is_some_and(|f| f != v) {
                        return None;
                    }
                    found = Some(v);
                }
            }
            // (an impl whose value is a projection of its own parameter's (`impl<I: L2> L2 for &mut I { type It =
            // I::It; }`), which normalize leaves: by the trait solver's normalization, of the program's traits)
            if found.is_none() {
                for tr in traits.iter().filter(|t| self.tdb.user.contains(t.rsplit("::").next().unwrap_or(t))) {
                    if let Some(v) = self.tdb.normalize(self, base, &a.name, Some(tr)).filter(|&v| !self.has_param(v) && !self.mentions_assoc(v)) {
                        if found.is_some_and(|f| f != v) {
                            return None;
                        }
                        found = Some(v);
                    }
                }
            }
            found
        }
    }

    /// t is a type whose impls of the program's implements does not see: a Box, an array or a slice, or one with a
    /// trait object in it (`dyn T2` and `dyn T2 + 'static` are told apart by their text here, where rustc sees one
    /// type with two lifetimes). A bound on one is not checked: a no would be a false error
    pub fn opaque_to_impls(&self, t: Ty) -> bool {
        matches!(t, Ty::Box(_) | Ty::Array(..) | Ty::Slice(_)) || self.tn(t).contains("dyn ")
    }

    /// t has a projection (`Ty::Assoc`) in it
    pub fn mentions_assoc(&self, t: Ty) -> bool {
        match t {
            Ty::Assoc(_) => true,
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.mentions_assoc(*i),
            Ty::Struct(sid) => self.structs[sid as usize].args.iter().any(|&a| self.mentions_assoc(a)),
            Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| self.mentions_assoc(a)),
            _ => false,
        }
    }

    /// Whether t's associated types fit a bound's bindings, as far as they are known: binding_mismatch's, and the `Item`
    /// of std's `Iterator` / `IntoIterator`, which normalize does not give (assoc_of does: `Vec<A>`'s A). For telling
    /// apart impls of one trait with other arguments, `impl FromIterator<A> for S` / `impl FromIterator<B> for S`,
    /// whose `I: IntoIterator<Item = A>` / `<Item = B>` the argument's Item fits one of
    pub fn bindings_fit(&self, t: Ty, bound: &str, names: &[&str], args: &[Ty]) -> bool {
        if self.binding_mismatch(t, bound, names, args).is_some() {
            return false;
        }
        let tr = bound.split('<').next().unwrap_or(bound).trim();
        if !bound.contains('=') || !matches!(tr, "IntoIterator" | "Iterator") {
            return true;
        }
        // (t's Item of an Iterator / IntoIterator impl, else std's: not an Item of another trait of t's. The impl for
        // t itself, no coercion: `&mut Bag`'s, not that of `&Bag`, which a `&mut Bag` argument would coerce to)
        let item = || {
            let fits = |a: &AssocDef| a.name == "Item" && a.ngat == 0 && matches!(a.trait_name.as_str(), "Iterator" | "IntoIterator") && self.match_ty_exact(a.self_ty, t, &mut vec![None; a.ngen]);
            self.assocs
                .iter()
                .find(|a| fits(a))
                .and_then(|a| {
                    let mut sol = vec![None; a.ngen];
                    self.match_ty_exact(a.self_ty, t, &mut sol);
                    Some(self.subst(a.value, &sol.into_iter().collect::<Option<Vec<Ty>>>()?))
                })
                .or_else(|| self.std_into_iter_assoc(t, "Item"))
        };
        crate::ast_summary::assoc_bindings(bound).iter().filter(|(name, _)| name == "Item").all(|(_, syn)| {
            let Ok(want) = self.resolve_g(syn, names) else { return true };
            let want = self.subst(want, args);
            self.has_param(want) || item().is_none_or(|got| got == want)
        })
    }

    /// A bound's bindings as normalizes-to goals (`T: Trait<AssociatedType = u32>`): with t for its type, each
    /// `<t as Trait>::AssociatedType` against its binding, written with the parameters `names` that `args` give.
    /// The first that normalizes to another type, with that type; a binding that does not normalize, or names a
    /// parameter not given, is not known and is taken to hold (E0271 is for a mismatch, not for not knowing)
    pub fn binding_mismatch(&self, t: Ty, bound: &str, names: &[&str], args: &[Ty]) -> Option<(String, Ty, Ty)> {
        if !bound.contains('=') || parse_fn_bound(bound).is_some() {
            return None;
        }
        let tr = bound.split('<').next().unwrap_or(bound).trim();
        // (the bindings of a bound's text, parsed once: an instance of each call asks again)
        thread_local! {
            static BINDINGS: std::cell::RefCell<FxMap<String, std::rc::Rc<Vec<(String, crate::types::TySyn)>>>> = Default::default();
        }
        let bs = BINDINGS.with(|m| m.borrow_mut().entry(bound.to_string()).or_insert_with(|| std::rc::Rc::new(crate::ast_summary::assoc_bindings(bound))).clone());
        for (name, syn) in bs.iter() {
            let name = name.as_str();
            let Ok(want) = self.resolve_g(syn, names) else { continue };
            let want = self.subst(want, args);
            if self.has_param(want) {
                continue;
            }
            let Some(got) = self.normalize(t, tr, name) else { continue };
            if got != want {
                return Some((format!("<{} as {tr}>::{name}", self.tn(t)), want, got));
            }
        }
        None
    }

    /// The associated type name of concrete type t (u32 for `impl Iterator for Counter { type Item = u32; }`)
    /// The associated type `name` of the impl of trait tr with arguments args for t: the impls whose self type and
    /// trait arguments match exactly (crate::traits::mtch), one definition or none
    pub fn assoc_of_targs(&self, t: Ty, tr: &str, args: &[Ty], name: &str) -> Option<Ty> {
        self.assoc_of_targs_matching(t, tr, args, name, false)
    }

    /// Resolve a projection used as an inference constraint only when one impl matches.
    pub fn unique_assoc_of_targs(&self, t: Ty, tr: &str, args: &[Ty], name: &str) -> Option<Ty> {
        self.assoc_of_targs_matching(t, tr, args, name, true)
    }

    fn assoc_of_targs_matching(&self, t: Ty, tr: &str, args: &[Ty], name: &str, unique: bool) -> Option<Ty> {
        let tr = tr.rsplit("::").next().unwrap_or(tr);
        if name == "Error" && let Some(error) = self.std_reflexive_try_error(t, tr, args) {
            return Some(error);
        }
        if tr == "Index" && name == "Output" && !self.user_traits.contains(tr)
            && let Ty::Slice(element) | Ty::Array(element, _) = t
            && args == [Ty::Usize]
        {
            return Some(*element);
        }
        let mut found: Option<Ty> = None;
        for a in &self.assocs {
            if a.name != name || a.trait_name != tr || a.ngat != 0 {
                continue;
            }
            let Some(ta) = &a.trait_args else { return None };
            if ta.len() != args.len() {
                continue;
            }
            let mut sol = vec![None; a.ngen];
            if !crate::traits::mtch(self, a.self_ty, t, &mut sol, false, 0) || !ta.iter().zip(args).all(|(&p, &x)| crate::traits::mtch(self, p, x, &mut sol, false, 0)) {
                continue;
            }
            let full: Vec<Ty> = sol.iter().copied().collect::<Option<Vec<Ty>>>()?;
            let v = self.subst(a.value, &full);
            if found.is_some_and(|f| unique || f != v) {
                return None;
            }
            found = Some(v);
        }
        found.or_else(|| {
            if name == "Error" {
                if let Some(error) = self.std_fallible_int_try_error(t, tr, args) {
                    return Some(error);
                }
                if tr == "TryInto" && let [target] = args {
                    return self.std_try_into_via_try_from(t, *target).map(|(_, _, error)| error);
                }
            }
            None
        })
    }

    /// The standard `TryFrom<T> for T` and its `TryInto` counterpart cannot fail.
    pub fn std_reflexive_try_error(&self, t: Ty, tr: &str, args: &[Ty]) -> Option<Ty> {
        if !matches!(tr, "TryFrom" | "TryInto") || self.user_traits.contains(tr) || args != [t] || self.has_param(t) || self.maybe_unsized(t) {
            return None;
        }
        let &sid = self.struct_index.get("Infallible")?;
        self.struct_item.get(sid as usize).is_some_and(|&i| i >= self.std_items_from).then_some(Ty::Struct(sid))
    }

    /// Standard integer conversions that can fail use `TryFromIntError` in either direction.
    fn std_fallible_int_try_error(&self, ty: Ty, tr: &str, args: &[Ty]) -> Option<Ty> {
        let [other] = args else { return None };
        if self.user_traits.contains(tr) {
            return None;
        }
        let (source, target) = match tr {
            "TryFrom" => (*other, ty),
            "TryInto" => (ty, *other),
            _ => return None,
        };
        if !source.is_int() || !target.is_int() || prim_from(source, target) {
            return None;
        }
        let &id = self.struct_index.get("TryFromIntError")?;
        self.struct_item.get(id as usize).is_some_and(|&item| item >= self.std_items_from).then_some(Ty::Struct(id))
    }

    /// The concrete `TryFrom<Source> for Target` used by the standard blanket `TryInto` impl.
    pub fn std_try_into_via_try_from(&self, source: Ty, target: Ty) -> Option<(u32, Ty, Ty)> {
        if self.user_traits.contains("TryFrom") || self.user_traits.contains("TryInto") {
            return None;
        }
        let &result = self.struct_index.get("Result")?;
        let mut matches = self.fns_named("try_from")?.iter().copied().filter_map(|id| {
            let sig = &self.sigs[id as usize];
            if sig.is_generic() || sig.self_ty != Some(target) || sig.params != [source]
                || sig.impl_trait.as_deref().is_none_or(|tr| tr.split('<').next().unwrap_or(tr).trim().rsplit("::").next() != Some("TryFrom"))
            {
                return None;
            }
            let Ty::Struct(sid) = sig.ret else { return None };
            let [value, error] = self.structs[sid as usize].args.as_slice() else { return None };
            (self.base_of(sid) == result && *value == target).then_some((id, sig.ret, *error))
        });
        let selected = matches.next()?;
        matches.next().is_none().then_some(selected)
    }

    /// The region codes of the associated type just pushed (the k-th of item ii's summary), if its value names a
    /// lifetime (Summary::assoc_regions), with its impl's self type's
    fn note_assoc_regions(&mut self, items: &[SrcItem], sums: &[Summary], ii: usize, k: usize) {
        let Some((_, codes)) = sums[ii].assoc_regions.iter().find(|x| x.0 as usize == k) else { return };
        let crate::lexer::ItemKind::ImplMember(h) = items[ii].kind else { return };
        // (an impl that names no lifetime has no header regions: no self slots)
        let (self_slots, outlives, trait_lts) = sums[h as usize].hdr_regions.as_ref().map(|r| (r.self_slots.clone(), r.outlives.clone(), r.trait_lts.clone())).unwrap_or_default();
        self.assoc_regions.insert(self.assocs.len() as u32 - 1, (codes.clone(), self_slots, outlives, trait_lts));
    }

    pub fn assoc_of(&self, t: Ty, name: &str) -> Option<Ty> {
        self.assoc_of_with(t, name, true)
    }

    pub(crate) fn is_flat_collection(&self, base: u32) -> bool {
        let base = base as usize;
        matches!(self.structs[base].name.as_str(), "Vec" | "Option" | "Result")
            && self.struct_item.get(base).is_some_and(|&item| item >= self.std_items_from)
    }

    fn flat_collection_item(&self, t: Ty) -> Option<Ty> {
        match t {
            Ty::Struct(sid) if self.is_flat_collection(self.base_of(sid)) => self.structs[sid as usize].args.first().copied(),
            Ty::Ref(false, Ty::Struct(sid)) => {
                let base = self.base_of(*sid) as usize;
                (self.structs[base].name == "BTreeSet" && self.struct_item.get(base).is_some_and(|&i| i >= self.std_items_from))
                    .then(|| self.structs[*sid as usize].args.first().map(|&item| Ty::Ref(false, intern(item))))
                    .flatten()
            }
            _ => None,
        }
    }

    /// The associated type `name` of t that an impl of trait tr gives (`<&J as BitAnd>::Output`), when the impls of
    /// two traits give one of that name for t. For `Owned`, select the trait even when only one impl is recorded,
    /// since the standard `ToOwned` impl for str or a slice need not appear in the impl list.
    pub fn assoc_of_trait(&self, t: Ty, name: &str, tr: &str) -> Option<Ty> {
        if name == "Owned" && tr == "ToOwned" && !self.user_traits.contains(tr) {
            match t {
                Ty::Str => return self.struct_index.get("String").copied().map(Ty::Struct),
                Ty::Slice(element) => {
                    let &base = self.struct_index.get("Vec")?;
                    return self.instantiate(base, vec![*element]).ok().map(Ty::Struct);
                }
                _ => {}
            }
        }
        let fits = |a: &AssocDef| a.name == name && a.ngat == 0 && self.match_ty(a.self_ty, t, &mut vec![None; a.ngen]);
        if name != "Owned" && self.assocs.iter().filter(|a| fits(a)).nth(1).is_none() {
            return None;
        }
        let of_tr = |a: &&AssocDef| a.trait_name == tr && fits(a);
        let concrete = |a: &&AssocDef| !matches!(a.self_ty, Ty::Param(_));
        let a = self
            .assocs
            .iter()
            .filter(concrete)
            .find(|a| of_tr(a) && self.match_ty_exact(a.self_ty, t, &mut vec![None; a.ngen]))
            .or_else(|| self.assocs.iter().filter(|a| !concrete(a)).find(of_tr))
            .or_else(|| self.assocs.iter().find(of_tr))?;
        let mut sol = vec![None; a.ngen];
        self.match_ty(a.self_ty, t, &mut sol);
        // (the parameters the self type leaves open, from their parameters' Fn / Future bounds, as assoc_of0)
        if !self.assoc_param_fn_bounds.is_empty() && sol.iter().any(Option::is_none) {
            self.solve_param_fn_bounds(a, &mut sol);
        }
        if !self.assoc_iter_item_bounds.is_empty() {
            self.solve_iterator_item(a, &mut sol);
        }
        let args = sol.iter().copied().collect::<Option<Vec<Ty>>>()?;
        Some(self.subst(a.value, &args))
    }

    /// How many traits' impls give an associated type of the name
    pub fn assoc_traits_of(&self, name: &str) -> usize {
        let mut trs: Vec<&str> = vec![];
        for a in self.assocs.iter().filter(|a| a.name == name) {
            let t = a.trait_name.as_str();
            if !trs.contains(&t) {
                trs.push(t);
                if trs.len() > 1 {
                    break;
                }
            }
        }
        trs.len()
    }

    /// assoc_of; with std_impls false, not std's impls the prelude does not write out (`<i32 as Local>::Output`)
    pub fn assoc_of_with(&self, t: Ty, name: &str, std_impls: bool) -> Option<Ty> {
        /// A nested lookup: one that is not finished (at this depth), or what it found
        #[derive(Clone, Copy)]
        enum Slot {
            Open(u32),
            Done(Option<Ty>),
        }
        thread_local! {
            static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
            /// The nested lookups of the outermost one that is running (empty outside it, and for most: they do
            /// not nest)
            static NESTED: std::cell::RefCell<FxMap<(Ty, bool), FxMap<String, Slot>>> = std::cell::RefCell::new(FxMap::default());
            /// The lowest depth of an unfinished lookup that one below it ran into (0 for the depth bound): what was
            /// found under it holds only at this place, and is not kept
            static CUT: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
        }
        /// Leaves the depth as it was, also when the lookup panics (a language server goes on after one)
        struct Leave(u32);
        impl Drop for Leave {
            fn drop(&mut self) {
                DEPTH.with(|d| d.set(self.0));
                if self.0 == 0 {
                    CUT.with(|c| c.set(u32::MAX));
                    NESTED.with(|m| {
                        if let Ok(mut m) = m.try_borrow_mut() {
                            if !m.is_empty() {
                                m.clear();
                            }
                        }
                    });
                }
            }
        }
        // (`impl<F: Future> IntoFuture for F { type Item = F::Item; }` refers to another trait's `Item` of the same
        // type: a cycle through the blanket impl. Bounded, and such a definition is not used to answer its own name.
        // A qualified one's too, `<T as B>::Out` in A's impl and `<T as A>::Out` in B's)
        let depth = DEPTH.with(|d| d.get());
        if depth > 32 {
            CUT.with(|c| c.set(0));
            return None;
        }
        // (a nested lookup is made once: typenum's `<Ul as Invert>::Output` asks for itself through each impl that
        // fits, two wide and as deep as the bound, which did not end. One that asks for itself gets no answer there)
        let nested = depth >= 1;
        if nested {
            match NESTED.with(|m| m.borrow().get(&(t, std_impls)).and_then(|by| by.get(name).copied())) {
                Some(Slot::Done(r)) => return r,
                Some(Slot::Open(at)) => {
                    CUT.with(|c| c.set(c.get().min(at)));
                    return None;
                }
                None => {}
            }
            NESTED.with(|m| m.borrow_mut().entry((t, std_impls)).or_default().insert(name.to_string(), Slot::Open(depth)));
        }
        let cut_outside = CUT.with(|c| c.replace(u32::MAX));
        DEPTH.with(|d| d.set(depth + 1));
        let leave = Leave(depth);
        // (`#tr:Tr:Abi`, of a qualified path with a parameter that is known now: Tr's impl gives it)
        let (name0, tr) = crate::ast_types::split_trait_assoc(name);
        let r = self.assoc_of_qualified(t, name0, tr, std_impls);
        let cut = CUT.with(|c| c.get());
        // (what it ran into is this lookup itself, or nothing: its answer is the same wherever it is asked)
        let whole = cut >= depth;
        if nested {
            NESTED.with(|m| {
                let mut m = m.borrow_mut();
                if let Some(by) = m.get_mut(&(t, std_impls)) {
                    if whole {
                        by.insert(name.to_string(), Slot::Done(r));
                    } else {
                        by.remove(name);
                    }
                }
            });
        }
        drop(leave);
        if depth > 0 {
            CUT.with(|c| c.set(cut_outside.min(if whole { u32::MAX } else { cut })));
        }
        r
    }

    fn assoc_of_qualified(&self, t: Ty, name: &str, tr: Option<&str>, std_impls: bool) -> Option<Ty> {
        if name == "__FnOutput" && tr.is_none() {
            return self.callable_sig(t).map(|(_, result)| result);
        }
        if let Some((member, count)) = crate::ast_types::gat_name(name) {
            return self.assoc_of_gat(t, member, tr, count);
        }
        if std_impls && tr == Some("IntoIterator") && !self.user_traits.contains("IntoIterator")
            && let Some(ty) = self.hash_map_iter_assoc(t, name)
        {
            return Some(ty);
        }
        let qualified = tr.and_then(|tr| self.assoc_of_trait(t, name, tr));
        if name == "Owned" && tr.is_some() {
            return qualified;
        }
        // (an impl of the trait fits the type and leaves a parameter to the trait's arguments, which are not known
        // here: not another trait's associated type of the name)
        if qualified.is_none() && !self.targ_traits.is_empty() {
            if let Some(tr) = tr.map(|tr| tr.rsplit("::").next().unwrap_or(tr)).filter(|tr| self.targ_traits.contains(*tr)) {
                let open = |a: &AssocDef| {
                    let mut sol = vec![None; a.ngen];
                    self.match_ty(a.self_ty, t, &mut sol) && sol.iter().any(|x| x.is_none())
                };
                if self.assocs.iter().any(|a| a.name == name && a.trait_name == tr && a.ngat == 0 && open(a)) {
                    return None;
                }
            }
        }
        qualified.or_else(|| self.assoc_of0(t, name, std_impls)).or_else(|| {
            if name != "__FlatItem" || tr.is_some_and(|tr| tr != "__Flat") {
                return None;
            }
            self.flat_collection_item(t).or_else(|| self.assoc_of_trait(t, "Item", "Iterator"))
                .or_else(|| self.assoc_of_with(t, "Item", std_impls))
        })
    }

    fn assoc_of_gat(&self, t: Ty, member: &str, tr: Option<&str>, trait_args: usize) -> Option<Ty> {
        let Ty::Struct(sid) = t else { return None };
        if !self.is_tuple(sid) {
            return None;
        }
        let parts = self.structs[sid as usize].args.clone();
        let (&base, args) = parts.split_first()?;
        if args.len() < trait_args {
            return None;
        }
        let (trait_args, gat_args) = args.split_at(trait_args);
        let tr = tr.map(|name| name.rsplit("::").next().unwrap_or(name));
        let mut found = None;
        for a in &self.assocs {
            if a.name != member || a.ngat != gat_args.len() || tr.is_some_and(|name| a.trait_name != name) {
                continue;
            }
            let mut sol = vec![None; a.ngen];
            let matched = if tr.is_some() && !trait_args.is_empty() {
                let Some(formal) = &a.trait_args else { continue };
                formal.len() == trait_args.len() && crate::traits::mtch(self, a.self_ty, base, &mut sol, false, 0)
                    && formal.iter().zip(trait_args).all(|(&p, &x)| crate::traits::mtch(self, p, x, &mut sol, false, 0))
            } else {
                // Do not let the coercions in match_ty choose a different receiver's impl.
                let coercion = matches!((a.self_ty, base), (Ty::Ptr(..), Ty::Ref(..)))
                    || matches!((a.self_ty, base), (Ty::Ref(m, _), Ty::Ref(n, _)) | (Ty::Ptr(m, _), Ty::Ptr(n, _)) if m != n);
                !coercion && self.match_ty(a.self_ty, base, &mut sol)
            };
            if !matched || sol.iter().enumerate().any(|(i, s)| s.is_none() && self.names_param(a.value, i as u8)) {
                continue;
            }
            let mut args: Vec<Ty> = sol.iter().map(|s| s.unwrap_or(Ty::Unit)).collect();
            args.push(Ty::Unit); // The GAT marker before the associated type's own parameters.
            args.extend_from_slice(gat_args);
            let value = self.subst(a.value, &args);
            if tr.is_none() {
                return Some(value);
            }
            if found.is_some_and(|other| other != value) {
                return None;
            }
            found = Some(value);
        }
        found
    }

    fn assoc_of0(&self, t: Ty, name: &str, std_impls: bool) -> Option<Ty> {
        // (`#targs:Tr#Assoc` of `(S, A..)`: the projection `<S as Tr<A..>>::Assoc` that kept its trait's arguments
        // (resolve_with), now known: the impl whose self type and arguments match)
        if let Some(rest) = name.strip_prefix(crate::ast_types::TARGS_PREFIX) {
            let Ty::Struct(sid) = t else { return None };
            if !self.is_tuple(sid) {
                return None;
            }
            let parts = self.structs[sid as usize].args.clone();
            let (&base, args) = parts.split_first()?;
            let (tr, nm) = rest.split_once('#')?;
            let by_args = self.assoc_of_targs(base, tr, args, nm.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(nm));
            // (an operator trait's, kept with its arguments beside the program's impls that give the type by them
            // (targ_traits): std's impls, `<i32 as Add<i32>>::Output`, are not written out, and are by the self type)
            let std_tr = matches!(tr, "Add" | "Sub" | "Mul" | "Div" | "Rem" | "Neg" | "Not" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr" | "Deref" | "DerefMut");
            return by_args.or_else(|| if std_tr { self.assoc_of_with(base, &format!("{}{tr}:{nm}", crate::ast_types::TRAIT_ASSOC), std_impls) } else { None });
        }
        // (a trait object's own binding: `<dyn Y<F = u8> as Y>::F` is u8, and `dyn for<'x> X<'x, G = fn(&i32) -> &'x
        // i32>`'s G that fn pointer)
        if let Some(v) = self.dyn_binding(t, None, name) {
            return Some(v);
        }
        // An abstract receiver's bounds identify the trait that declares this projection. An unrelated
        // blanket impl can match its self type while requiring a bound the receiver does not have.
        let declared = if let Ty::Struct(sid) = t && self.is_placeholder(sid) {
            if let Some(value) = self.placeholder_binding(sid, name) {
                return Some(value);
            }
            if self.assoc_placeholder_of(sid).is_none() {
                self.assoc_placeholder(sid, name).and_then(|projection| {
                    let (_, bound, _) = self.assoc_placeholder_of(projection)?;
                    let tr = bound.split('<').next()?.trim().rsplit("::").next()?.to_string();
                    Some((projection, tr))
                })
            } else {
                None
            }
        } else {
            None
        };
        // (an impl for the type itself before a blanket one, `impl WasmAbi for WasmSlice` before `impl<T: WasmPrimitive>
        // WasmAbi for T`: when both are written, the blanket impl's bounds leave the type out, or they would overlap)
        // (and first one whose self type is the type with no coercion: `impl Tr for &J` before `impl<T> Tr for *const T`)
        // (one that matches only through a coercion last, `impl<T> Tr for *const T` for a `&J`: a blanket impl's before it)
        let blanket = |a: &&AssocDef| matches!(a.self_ty, Ty::Param(_));
        let exact = self.assocs.iter().filter(|a| !blanket(a)).map(|a| (a, true));
        let rest = self.assocs.iter().filter(blanket).chain(self.assocs.iter().filter(|a| !blanket(a))).map(|a| (a, false));
        // (an impl that fits the type but whose bounds it does not meet gives a projection with nothing behind it:
        // serde's `impl<A: SeqAccess> SeqAccess for &mut A { type Error = A::Error; }` asked the `Error` of a `&mut
        // Serializer<W, F>`, which is no SeqAccess. Another impl's is the answer then (serde_json's `impl
        // ser::Serializer for &mut Serializer<W, F>`), and that projection only where there is none)
        let mut unresolved = None;
        for (a, ex) in exact.chain(rest) {
            // (a generic associated type without its arguments (`<() as Outer>::Ty` of a qualified path): its value
            // when that does not use its own parameters)
            if a.name != name || declared.as_ref().is_some_and(|(_, tr)| a.trait_name != *tr)
                || (a.ngat != 0 && self.uses_params_from(a.value, a.ngen as u8))
            {
                continue;
            }
            if let Ty::Assoc(v) = a.value {
                if v.base == a.self_ty && v.name == name {
                    continue;
                }
            }
            // (match_ty lets `&mut` meet `&` (a coercion): an impl for `&T` and one for `&mut T` are two)
            if let (Ty::Ref(m1, _), Ty::Ref(m2, _)) = (a.self_ty, t) {
                if m1 != m2 {
                    continue;
                }
            }
            // (nor a pointer's impl a reference's: match_ty lets `*const T` meet `&x`, a coercion)
            if matches!((a.self_ty, t), (Ty::Ptr(..), Ty::Ref(..))) {
                continue;
            }
            // (and `*const T`'s impl is not `*mut T`'s)
            if let (Ty::Ptr(m1, _), Ty::Ptr(m2, _)) = (a.self_ty, t) {
                if m1 != m2 {
                    continue;
                }
            }
            let mut sol = vec![None; a.ngen];
            if if ex { self.match_ty_exact(a.self_ty, t, &mut sol) } else { self.match_ty(a.self_ty, t, &mut sol) } {
                // A callable blanket impl can infer parameters from a function or closure signature.
                if let Some((bps, bret)) = &a.fn_bound
                    && let Some((params, ret)) = self.callable_sig(t)
                    && bps.len() == params.len()
                    && bps.iter().zip(params).all(|(&bound, actual)| self.match_ty(bound, actual, &mut sol))
                {
                    self.match_ty(*bret, ret, &mut sol);
                }
                // (and an impl whose self type names an Fn-bounded parameter, `impl<T: FnOnce() -> R, R> Future for
                // BlockingTask<T>`: R from the closure or fn that T is)
                if !self.assoc_param_fn_bounds.is_empty() && sol.iter().any(Option::is_none) {
                    self.solve_param_fn_bounds(a, &mut sol);
                }
                if !self.assoc_iter_item_bounds.is_empty() {
                    self.solve_iterator_item(a, &mut sol);
                }
                let Some(mut args) = sol.iter().copied().collect::<Option<Vec<Ty>>>() else {
                    // (a parameter only a where clause says, `impl<I, T, E> De for Seq<I, E> where I: Iterator<Item =
                    // T>` (serde's SeqDeserializer): the value is known where neither it nor the trait's arguments
                    // name that parameter)
                    if let Some(v) = self.assoc_open_value(a, &sol) {
                        return Some(v);
                    }
                    continue;
                };
                args.extend(std::iter::repeat_n(Ty::Unit, if a.ngat > 0 { a.ngat + 1 } else { 0 }));
                let v = self.subst(a.value, &args);
                if matches!((a.value, v), (Ty::Assoc(_), Ty::Assoc(_))) && !args.iter().any(|&x| self.has_param(x)) {
                    unresolved.get_or_insert(v);
                    continue;
                }
                return Some(v);
            }
        }
        if unresolved.is_some() {
            return unresolved;
        }
        if let Some((projection, _)) = declared {
            return Some(Ty::Struct(projection));
        }
        // (std's impls the prelude does not write out: `<i32 as Add<T>>::Output` is i32 (the operators of a number or
        // bool are Self's, through a reference too: `&i32 + i32`), `<&i32 as Deref>::Target` is i32)
        if !std_impls {
            return None;
        }
        let prim = |t: Ty| t.is_int() || t.is_float() || t == Ty::Bool;
        match (name, t) {
            ("Output", t) if prim(t) => Some(t),
            ("Output", Ty::Ref(_, i)) if prim(*i) => Some(*i),
            ("Target", Ty::Ref(_, i) | Ty::Box(i)) => Some(*i),
            ("Item" | "IntoIter", t) => self.std_into_iter_assoc(t, name),
            // The built-in str::to_owned produces the prelude's String.
            ("Owned", Ty::Str) => self.struct_index.get("String").copied().map(Ty::Struct),
            // (`<String as Deref>::Target` is str, `<Vec<T> as Deref>::Target` is [T]: their Deref is the compiler's)
            ("Target", Ty::Struct(sid)) if self.structs[sid as usize].name == "String" && self.structs[sid as usize].base.is_none() => Some(Ty::Str),
            ("Target", Ty::Struct(sid)) if self.structs[self.base_of(sid) as usize].name == "Vec" => self.structs[sid as usize].args.first().map(|&e| Ty::Slice(intern(e))),
            _ => None,
        }
    }

    fn note_iterator_item_bounds(&mut self, items: &[SrcItem], sums: &[Summary], item: usize, names: &[&str]) {
        let Some(def) = self.assocs.last() else { return };
        let Ty::Param(output) = def.value else { return };
        if def.name != "Item" || def.trait_name != "Iterator" || self.names_param(def.self_ty, output) {
            return;
        }
        let crate::lexer::ItemKind::ImplMember(header) = items[item].kind else { return };
        let mut inputs = Vec::new();
        for (name, bounds) in &sums[header as usize].impl_generics {
            let Some(index) = names.iter().position(|candidate| candidate == name) else { continue };
            if !self.names_param(def.self_ty, index as u8) {
                continue;
            }
            if bounds.iter().any(|bound| {
                bound.split('<').next().is_some_and(|tr| tr.trim().rsplit("::").next() == Some("Iterator"))
                    && crate::ast_summary::assoc_bindings(bound).iter().any(|(name, ty)| {
                        name == "Item" && self.resolve_g(ty, names).ok() == Some(def.value)
                    })
            }) {
                inputs.push(index as u8);
            }
        }
        if !inputs.is_empty() {
            self.assoc_iter_item_bounds.insert(self.assocs.len() as u32 - 1, inputs);
        }
    }

    pub(crate) fn iterator_item_bounds(&self, def: &AssocDef) -> &[u8] {
        if self.assoc_iter_item_bounds.is_empty() {
            return &[];
        }
        let at = (def as *const AssocDef as usize).wrapping_sub(self.assocs.as_ptr() as usize) / std::mem::size_of::<AssocDef>();
        self.assoc_iter_item_bounds.get(&(at as u32)).map_or(&[], Vec::as_slice)
    }

    fn solve_iterator_item(&self, def: &AssocDef, solution: &mut [Option<Ty>]) {
        let Ty::Param(output) = def.value else { return };
        if solution.get(output as usize) != Some(&None) {
            return;
        }
        let mut item = None;
        for &input in self.iterator_item_bounds(def) {
            let Some(ty) = solution[input as usize] else { return };
            let Some(found) = self.assoc_of(ty, ITERATOR_ITEM) else { return };
            if item.is_some_and(|previous| previous != found) {
                return;
            }
            item = Some(found);
        }
        solution[output as usize] = item;
    }

    /// assoc_of0's value of a matched impl whose self type leaves parameters open: known when the value names none
    /// of them, and the trait's arguments (which could tell two impls apart) do not either
    #[cold]
    #[inline(never)]
    fn assoc_open_value(&self, a: &AssocDef, sol: &[Option<Ty>]) -> Option<Ty> {
        let targs = a.trait_args.as_ref()?;
        let open = |t: Ty| sol.iter().enumerate().any(|(i, s)| s.is_none() && self.names_param(t, i as u8));
        if a.ngat != 0 || a.trait_name.is_empty() || open(a.value) || targs.iter().any(|&t| open(t)) || self.mentions_assoc(a.value) {
            return None;
        }
        let v = self.partial_subst(a.value, sol);
        if self.has_param(v) || !self.tdb.open_assoc_bounds_hold(self, a, sol) {
            return None;
        }
        Some(v)
    }

    /// assoc_of0's step for assoc_param_fn_bounds: the parameters a matched impl's self type left open, from what
    /// its Fn-bounded parameters are called as. Out of the lookup's loop, which few impls leave for it
    #[cold]
    #[inline(never)]
    fn solve_param_fn_bounds(&self, a: &AssocDef, sol: &mut [Option<Ty>]) {
        // (a is one of assocs: its index there is the table's key)
        let at = (a as *const AssocDef as usize).wrapping_sub(self.assocs.as_ptr() as usize) / std::mem::size_of::<AssocDef>();
        let Some(bounds) = self.assoc_param_fn_bounds.get(&(at as u32)).filter(|_| self.assocs.get(at).is_some_and(|x| std::ptr::eq(x, a))) else { return };
        for (k, bps, bret) in bounds {
            if sol.iter().all(Option::is_some) {
                break;
            }
            let Some(ct) = sol.get(*k as usize).copied().flatten() else { continue };
            // (a `Future<Output = X>` bound: X from the parameter's future's Output)
            let Some(bps) = bps else {
                if let Some(o) = self.future_output_direct(ct, 0).or_else(|| self.future_output(ct)) {
                    self.match_ty(*bret, o, sol);
                }
                continue;
            };
            let Some((ps, r)) = self.callable_sig(ct) else { continue };
            if bps.len() == ps.len() && bps.iter().zip(&ps).all(|(&b, &x)| self.match_ty(b, x, sol)) {
                self.match_ty(*bret, r, sol);
            }
        }
    }

    /// The Output of a program's or the prelude's `impl Future for S<..>` for t, read from the impls without
    /// assoc_of (whose nested lookups give nothing while one runs: solve_param_fn_bounds asks it in one), its open
    /// parameters solved from their own bounds in turn
    fn future_output_direct(&self, t: Ty, depth: u32) -> Option<Ty> {
        if depth > 4 || !matches!(t, Ty::Struct(_)) {
            return None;
        }
        let at = |a: &AssocDef| (a as *const AssocDef as usize).wrapping_sub(self.assocs.as_ptr() as usize) / std::mem::size_of::<AssocDef>();
        self.assocs.iter().filter(|a| a.name == "Output" && a.trait_name == "Future" && a.ngat == 0 && !matches!(a.self_ty, Ty::Param(_))).find_map(|a| {
            let mut sol = vec![None; a.ngen];
            if !self.match_ty_exact(a.self_ty, t, &mut sol) {
                return None;
            }
            for (k, bps, bret) in self.assoc_param_fn_bounds.get(&(at(a) as u32)).map(Vec::as_slice).unwrap_or(&[]) {
                if let (None, Some(ct)) = (bps, sol.get(*k as usize).copied().flatten())
                    && let Some(o) = self.future_output_direct(ct, depth + 1)
                {
                    self.match_ty(*bret, o, &mut sol);
                }
            }
            Some(self.subst(a.value, &sol.into_iter().collect::<Option<Vec<Ty>>>()?))
        })
    }

    /// Recover a callable's signature from an associated type fixed by the caller.
    pub fn projected_callable(&self, bounds: &[String], name: &str, output: Ty) -> Option<Ty> {
        let (name, trait_name) = crate::ast_types::split_trait_assoc(name);
        let mut inferred = None;
        for def in &self.assocs {
            let Some((params, ret)) = &def.fn_bound else { continue };
            if def.name != name || def.ngat != 0
                || trait_name.is_some_and(|name| name != def.trait_name)
                || !def.trait_args.as_ref().is_some_and(Vec::is_empty)
                || !bounds.iter().any(|bound| bound.rsplit("::").next() == Some(def.trait_name.as_str()))
            {
                continue;
            }
            let mut solution = vec![None; def.ngen];
            if !self.match_ty_exact(def.value, output, &mut solution) || self.partial_subst(def.value, &solution) != output {
                continue;
            }
            let params: Vec<_> = params.iter().map(|&param| self.partial_subst(param, &solution)).collect();
            let ret = self.partial_subst(*ret, &solution);
            if params.iter().chain([&ret]).any(|&ty| self.has_param(ty)) {
                continue;
            }
            let candidate = Ty::Fn(crate::types::intern_fn(crate::types::FnTy { params, ret }));
            if inferred.is_some_and(|previous| previous != candidate) {
                return None;
            }
            inferred = Some(candidate);
        }
        inferred
    }

    /// The F of the prelude's `AssertUnwindSafe<F>`, which is callable as F is, without arguments (std's `impl<R, F:
    /// FnOnce() -> R> FnOnce<()> for AssertUnwindSafe<F>`): `catch_unwind(AssertUnwindSafe(|| ..))`
    pub fn unwind_safe_inner(&self, t: Ty) -> Option<Ty> {
        // (most programs have none: nothing is read of the type then)
        let us = self.unwind_safe?;
        let Ty::Struct(sid) = t else { return None };
        (self.base_of(sid) == us).then(|| self.structs[sid as usize].args.first().copied()).flatten()
    }

    /// The parameters and result of a value of type t called: a fn pointer's, a closure's (a struct's instance), and
    /// those of a `Box` or (without arguments) an `AssertUnwindSafe` of one, as std's impls of the Fn traits say
    pub fn callable_sig(&self, t: Ty) -> Option<(Vec<Ty>, Ty)> {
        match t {
            Ty::Fn(f) => Some((f.params.clone(), f.ret)),
            Ty::Box(i) if !matches!(i, Ty::Dyn(_)) => self.callable_sig(*i),
            Ty::Struct(sid) => {
                if let Some(inner) = self.unwind_safe_inner(t) {
                    return self.callable_sig(inner).filter(|(ps, _)| ps.is_empty());
                }
                let cid = *self.closure_of_struct.get(&self.base_of(sid))?;
                let args = &self.structs[sid as usize].args;
                let s0 = &self.sigs[cid as usize];
                Some((s0.params[1..].iter().map(|&p| self.subst(p, args)).collect(), self.subst(s0.ret, args)))
            }
            _ => None,
        }
    }

    /// Check the type of a hidden callable against its declared call signature.
    pub fn opaque_callable_error(&self, actual: Ty, declared: &crate::parse::Ty, env: &TyEnv) -> Option<String> {
        let (params, output) = self.callable_sig(actual)?;
        let written = crate::ast_summary::opaque_fn_type(declared)?;
        let syn = crate::ast_types::tysyn(&written, None).ok()?;
        let Ty::Fn(expected) = self.resolve_env(&syn, env).ok()? else { return None };
        if params != expected.params {
            let got = Ty::Fn(crate::types::intern_fn(crate::types::FnTy { params, ret: output }));
            return Some(format!("type mismatch in closure arguments: expected `{}`, found `{}` (E0631)", self.tn(Ty::Fn(expected)), self.tn(got)));
        }
        (output != expected.ret).then(|| format!(
            "expected the returned closure to return `{}`, but it returns `{}` (E0271)",
            self.tn(expected.ret), self.tn(output),
        ))
    }

    /// Whether this is the prelude's eager std::future::Ready wrapper.
    pub fn is_std_ready(&self, sid: u32) -> bool {
        let base = self.base_of(sid);
        self.structs[base as usize].name == "__FutReady"
            && self.struct_item.get(base as usize).is_some_and(|&i| i >= self.std_items_from)
    }

    /// The output of `?` on a standard Poll containing a Result.
    pub fn poll_try_output(&self, input: Ty) -> Option<(Ty, bool)> {
        let Ty::Struct(poll) = input else { return None };
        let std_type = |sid: u32, name: &str| {
            let base = self.base_of(sid);
            self.structs[base as usize].name == name
                && self.struct_item.get(base as usize).is_some_and(|&item| item >= self.std_items_from)
        };
        if !std_type(poll, "Poll") {
            return None;
        }
        let [Ty::Struct(payload)] = self.structs[poll as usize].args.as_slice() else { return None };
        let (result, option) = if std_type(*payload, "Option") {
            let [Ty::Struct(result)] = self.structs[*payload as usize].args.as_slice() else { return None };
            (*result, Some(self.base_of(*payload)))
        } else {
            (*payload, None)
        };
        if !std_type(result, "Result") {
            return None;
        }
        let [output, _] = self.structs[result as usize].args.as_slice() else { return None };
        let output = match option {
            Some(option) => Ty::Struct(self.instantiate(option, vec![*output]).ok()?),
            None => *output,
        };
        let output = self.instantiate(self.base_of(poll), vec![output]).ok()?;
        Some((Ty::Struct(output), option.is_some()))
    }

    /// The prelude's `Pin<P>` (not a program's own type of that name)
    pub fn is_prelude_pin(&self, sid: u32) -> bool {
        let base = self.base_of(sid);
        self.structs[base as usize].name == "Pin" && self.struct_item.get(base as usize).is_some_and(|&i| i >= self.std_items_from)
    }

    /// The prelude's `__AsyncFut<T>`: the future an `async fn` / block / closure gives (its body run at the first poll)
    pub fn is_async_fut(&self, sid: u32) -> bool {
        let base = self.base_of(sid);
        self.structs[base as usize].name == "__AsyncFut" && self.struct_item.get(base as usize).is_some_and(|&i| i >= self.std_items_from)
    }

    /// `<t as Future>::Output`, when `t.await` polls t (`__exr_await`): t is a type with a Future impl, other than
    /// std's Ready (which `.await` takes apart itself): an `async fn`'s or block's `__AsyncFut<T>`, or a future the
    /// program implements or gets (`poll_fn`, a hand-written `impl Future`)
    pub fn future_output(&self, t: Ty) -> Option<Ty> {
        // (`(&mut fut).await`: std's `impl Future for &mut F` polls F (`__exr_await_mut`))
        if let Ty::Ref(true, inner) = t {
            return self.future_output(*inner).filter(|_| self.index.contains_key("__exr_await_mut"));
        }
        if !matches!(t, Ty::Struct(_)) || !self.index.contains_key("__exr_await") || !self.traits.contains_key("Future") {
            return None;
        }
        // (a generic body's `F: Future<Output = T>`, checked with a placeholder for F: T, or `<F# as Future>::Output#`)
        if let Ty::Struct(sid) = t
            && let Some(bs) = self.structs[sid as usize].placeholder.as_ref()
        {
            if !bs.iter().any(|b| b.split('<').next().unwrap_or(b).trim().rsplit("::").next() == Some("Future")) {
                return None;
            }
            return self.placeholder_binding(sid, "Output").or_else(|| self.assoc_placeholder(sid, "Output").map(Ty::Struct));
        }
        if matches!(t, Ty::Struct(sid) if self.is_std_ready(sid)) || !self.implements_concrete(t, "Future") {
            return None;
        }
        self.assoc_of_trait(t, "Output", "Future").or_else(|| self.assoc_of(t, "Output")).filter(|&o| !self.has_param(o) || self.has_param(t))
    }

    /// Resolve HashMap iterator projections before the prelude's collection methods are available.
    fn hash_map_iter_assoc(&self, t: Ty, name: &str) -> Option<Ty> {
        let (sid, borrow) = match t {
            Ty::Struct(sid) => (sid, None),
            Ty::Ref(mutable, Ty::Struct(sid)) => (*sid, Some(mutable)),
            _ => return None,
        };
        let base = self.base_of(sid);
        if self.structs[base as usize].name != "HashMap"
            || !self.struct_item.get(base as usize).is_some_and(|&item| item >= self.std_items_from)
        {
            return None;
        }
        let &[key, value, ..] = self.structs[sid as usize].args.as_slice() else { return None };
        let (base, args) = match name {
            "IntoIter" => {
                let iter = match borrow {
                    None => "HmIntoIter",
                    Some(false) => "HmIter",
                    Some(true) => "HmIterMut",
                };
                let &base = self.struct_index.get(iter)?;
                (base, vec![key, value])
            }
            "Item" => {
                let values = if let Some(mutable) = borrow { vec![Ty::Ref(false, intern(key)), Ty::Ref(mutable, intern(value))] }
                    else { vec![key, value] };
                (self.tuple_base(2), values)
            }
            _ => return None,
        };
        self.instantiate(base, args).ok().map(Ty::Struct)
    }

    /// `<t as IntoIterator>::IntoIter` / `::Item` of std's impls, which the prelude does not write out (its
    /// IntoIterator is a name only): the iterator acg makes of `t.into_iter()` and that iterator's Item. `&[T]` /
    /// `&[T; N]` give the slice's `Iter<T>` (`&mut` ones `IterMut<T>`), `&Vec<T>` its `iter()`, a collection its
    /// `into_iter()`, an array `iter().copied()`, and an iterator itself (#313: fastrand's `choice(&[u8])`, `I::Item`)
    pub fn std_into_iter_assoc(&self, t: Ty, name: &str) -> Option<Ty> {
        let is_iter = |t: Ty| matches!(t, Ty::Struct(sid) if self.method(sid, "next").is_some());
        // (a method's result for the receiver type `recv`: the impl's parameters solved from its self type)
        let ret_of = |sid: u32, m: &str, recv: Ty| -> Option<Ty> {
            let id = self.method(sid, m)?;
            let sig = &self.sigs[id as usize];
            let mut sol = vec![None; sig.generics.len()];
            if !self.match_ty(*sig.params.first()?, recv, &mut sol) {
                return None;
            }
            let r = self.subst(sig.ret, &sol.into_iter().collect::<Option<Vec<Ty>>>()?);
            (!self.has_param(r)).then_some(r)
        };
        let slice_iter = |m: bool, e: Ty| {
            let (s, f) = if m { ("IterMut", "__exr_slice_iter_mut") } else { ("Iter", "__exr_slice_iter") };
            let &b = self.struct_index.get(s)?;
            // (or before the fns are read: a struct's field, `<&'a [Content<'de>] as IntoIterator>::IntoIter` (serde))
            (self.prelude_from == u32::MAX || self.index.contains_key(f)).then(|| self.instantiate(b, vec![e]).ok().map(Ty::Struct)).flatten()
        };
        let it = match t {
            // (an iterator is its own, and `&mut I` of one: its Item was looked for already, by the Iterator impl)
            t if is_iter(t) => return (name == "IntoIter").then_some(t),
            Ty::Ref(true, i) if is_iter(*i) => return if name == "IntoIter" { Some(t) } else { self.assoc_of(*i, "Item") },
            Ty::Ref(m, Ty::Slice(e) | Ty::Array(e, _)) => slice_iter(m, **e)?,
            Ty::Array(e, n) if self.struct_index.contains_key("__ArrayIntoIter") => {
                let base = self.struct_index["__ArrayIntoIter"];
                Ty::Struct(self.instantiate(base, vec![*e, Ty::Array(intern(Ty::Unit), n)]).ok()?)
            }
            // (as `xs.into_iter()` of an array of no drop is lowered)
            Ty::Array(e, _) => {
                let &c = self.struct_index.get("Copied")?;
                if self.needs_drop(*e) {
                    return None;
                }
                Ty::Struct(self.instantiate(c, vec![slice_iter(false, *e)?, *e]).ok()?)
            }
            // (`&Vec<T>` / `&mut Vec<T>`: what `for x in &v` iterates, when the collection's own into_iter takes it by
            // value; a collection's into_iter of `&self` is its own)
            Ty::Ref(m, Ty::Struct(sid)) => {
                let by_value = self.method(*sid, "into_iter").is_some_and(|id| !matches!(self.sigs[id as usize].params.first(), Some(Ty::Ref(..))));
                let own = if !by_value {
                    "into_iter"
                } else if m {
                    "iter_mut"
                } else if self.method(*sid, "__ref_into_iter").is_some() {
                    "__ref_into_iter"
                } else {
                    "iter"
                };
                ret_of(*sid, own, t)?
            }
            // (or, before the methods are there, a prelude collection's own iterator by name: a struct's field of type
            // `<Vec<Content> as IntoIterator>::IntoIter` (serde) is laid out before any method is read)
            Ty::Struct(sid) => match ret_of(sid, "into_iter", t) {
                Some(it) => it,
                None => {
                    let sd = &self.structs[sid as usize];
                    let base = &self.structs[self.base_of(sid) as usize];
                    let std_collection = self.struct_item.get(self.base_of(sid) as usize).is_some_and(|&i| i >= self.std_items_from);
                    if sd.base.is_none() || !std_collection {
                        return None;
                    }
                    let iter = match base.name.as_str() {
                        "Vec" => "IntoIter",
                        "VecDeque" => "DqIntoIter",
                        "HashMap" => "HmIntoIter",
                        "HashSet" => "SetIntoIter",
                        "BTreeMap" => "BtIntoIter",
                        _ => return None,
                    };
                    let &b = self.struct_index.get(iter)?;
                    if self.structs[b as usize].generics.len() != sd.args.len() {
                        return None;
                    }
                    Ty::Struct(self.instantiate(b, sd.args.clone()).ok()?)
                }
            },
            _ => return None,
        };
        if name == "IntoIter" {
            return Some(it);
        }
        if it == t {
            return None;
        }
        self.assoc_of(it, "Item")
    }

    /// t names the type parameter i
    fn names_param(&self, t: Ty, i: u8) -> bool {
        match t {
            Ty::Param(j) => j == i,
            Ty::Array(x, n) => n.checked_sub(CONST_LEN_BASE) == Some(i as _) || self.names_param(*x, i),
            Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Slice(x) | Ty::Box(x) => self.names_param(*x, i),
            Ty::Struct(sid) => self.structs[sid as usize].args.iter().any(|&a| self.names_param(a, i)),
            Ty::Assoc(a) => self.names_param(a.base, i),
            Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&p| self.names_param(p, i)),
            Ty::Dyn(s) => s.contains(PMARK) && dyn_marks(s).any(|j| j == i),
            _ => false,
        }
    }

    /// t names a type parameter numbered `from` or above
    fn uses_params_from(&self, t: Ty, from: u8) -> bool {
        match t {
            Ty::Param(i) => i >= from && i != HOLE,
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.uses_params_from(*i, from),
            Ty::Struct(sid) => self.structs[sid as usize].args.iter().any(|&a| self.uses_params_from(a, from)),
            Ty::Assoc(a) => self.uses_params_from(a.base, from),
            Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&p| self.uses_params_from(p, from)),
            Ty::Dyn(s) => s.contains(PMARK) && dyn_marks(s).any(|i| i >= from),
            _ => false,
        }
    }

    /// Substitutes type arguments for type parameters
    pub fn subst(&self, t: Ty, args: &[Ty]) -> Ty {
        match t {
            // (a type parameter with no argument (such as the `_` mark HOLE) stays: inference / checking handle it later)
            Ty::Param(i) => args.get(i as usize).copied().unwrap_or(t),
            Ty::Ref(m, i) => Ty::Ref(m, intern(self.subst(*i, args))),
            Ty::Ptr(m, i) => Ty::Ptr(m, intern(self.subst(*i, args))),
            Ty::Array(i, n) => {
                // (a const parameter with no argument stays, as a type parameter does above: block-buffer's
                // `[u8; N]` substituted with fewer arguments panicked here)
                let n = match n.checked_sub(CONST_LEN_BASE).and_then(|k| args.get(k as usize).copied()) {
                    Some(Ty::Array(_, m)) => m,
                    _ => n,
                };
                Ty::Array(intern(self.subst(*i, args)), n)
            }
            Ty::Slice(i) => Ty::Slice(intern(self.subst(*i, args))),
            Ty::Box(i) => Ty::Box(intern(self.subst(*i, args))),
            Ty::Assoc(a) => {
                let b = self.subst(a.base, args);
                if self.has_param(b) {
                    Ty::Assoc(intern_assoc(AssocTy {
                        base: b,
                        name: a.name.clone(),
                    }))
                } else {
                    self.assoc_of(b, &a.name).unwrap_or(t)
                }
            }
            Ty::Fn(f) if self.has_param(t) => Ty::Fn(intern_fn(FnTy {
                params: f.params.iter().map(|&p| self.subst(p, args)).collect(),
                ret: self.subst(f.ret, args),
            })),
            // (`dyn A<T>`: each parameter's mark becomes its argument's text, or the parameter's name where the
            // program cannot write it, as before the marks)
            Ty::Dyn(s) if s.contains(PMARK) => {
                let r = crate::parse::rewrite_tokens(s, &mut |k, toks| {
                    let (i, n) = dyn_param_mark(&toks[k].text)?;
                    Some(match *args.get(i as usize)? {
                        Ty::Param(HOLE) => "_".to_string(),
                        Ty::Param(j) if j == i => return None,
                        a => self.dyn_src(a, n).unwrap_or_else(|| n.to_string()),
                    })
                });
                r.map_or(t, |r| Ty::Dyn(intern_str(&r)))
            }
            Ty::Struct(sid) if self.has_param(t) => {
                let sd = &self.structs[sid as usize];
                let na: Vec<Ty> = sd.args.iter().map(|&a| self.subst(a, args)).collect();
                match self.instantiate(sd.base.unwrap(), na) {
                    Ok(id) => Ty::Struct(id),
                    Err(_) => t,
                }
            }
            t => t,
        }
    }

    /// Replaces only the known type parameters (unknown ones stay Param)
    pub fn partial_subst(&self, t: Ty, sol: &[Option<Ty>]) -> Ty {
        let args: Vec<Ty> = (0..sol.len())
            .map(|i| sol[i].unwrap_or(Ty::Param(i as u8)))
            .collect();
        if args.is_empty() {
            t
        } else {
            self.subst(t, &args)
        }
    }

    /// t is pattern with its holes (`_`, Param(HOLE)) filled: `Box<_>` and `Box<i32>`. Only when pattern has a hole
    pub fn fits_holes(&self, pattern: Ty, t: Ty, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        let holes = |x: Ty| self.uses_hole(x, 0);
        if !holes(pattern) {
            return false;
        }
        let go = |a: Ty, b: Ty| a == b || self.fits_holes(a, b, depth + 1);
        match (pattern, t) {
            (Ty::Param(HOLE), _) => true,
            (Ty::Ref(m, a), Ty::Ref(n, b)) | (Ty::Ptr(m, a), Ty::Ptr(n, b)) => m == n && go(*a, *b),
            (Ty::Box(a), Ty::Box(b)) | (Ty::Slice(a), Ty::Slice(b)) => go(*a, *b),
            (Ty::Array(a, n), Ty::Array(b, m)) => n == m && go(*a, *b),
            (Ty::Struct(x), Ty::Struct(y)) => {
                let (sx, sy) = (&self.structs[x as usize], &self.structs[y as usize]);
                sx.base.is_some() && sx.base == sy.base && sx.args.len() == sy.args.len() && sx.args.iter().zip(&sy.args).all(|(&a, &b)| go(a, b))
            }
            (Ty::Fn(a), Ty::Fn(b)) => a.params.len() == b.params.len() && a.params.iter().zip(&b.params).chain([(&a.ret, &b.ret)]).all(|(&p, &q)| go(p, q)),
            _ => false,
        }
    }

    fn uses_hole(&self, t: Ty, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        match t {
            Ty::Param(HOLE) => true,
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => self.uses_hole(*i, depth + 1),
            Ty::Struct(s) => self.structs[s as usize].args.iter().any(|&a| self.uses_hole(a, depth + 1)),
            Ty::Fn(f) => f.params.iter().any(|&p| self.uses_hole(p, depth + 1)) || self.uses_hole(f.ret, depth + 1),
            _ => false,
        }
    }

    /// Solves type parameters by matching parameter type pt (with type parameters) against argument type at
    pub fn match_ty(&self, pt: Ty, at: Ty, sol: &mut [Option<Ty>]) -> bool {
        self.match_ty_in(pt, at, sol, false)
    }

    /// match_ty with no coercion: a `&` is no `&mut`, a reference no raw pointer. For the inherent methods of one name
    /// in impls for disjoint instances (`W<&T>::copied` / `W<&mut T>::copied`): the receiver's own
    pub fn match_ty_exact(&self, pt: Ty, at: Ty, sol: &mut [Option<Ty>]) -> bool {
        self.match_ty_in(pt, at, sol, true)
    }

    fn match_ty_in(&self, pt: Ty, at: Ty, sol: &mut [Option<Ty>], exact: bool) -> bool {
        if exact {
            match (pt, at) {
                (Ty::Ref(m1, _), Ty::Ref(m2, _)) | (Ty::Ptr(m1, _), Ty::Ptr(m2, _)) if m1 != m2 => return false,
                (Ty::Ptr(..), Ty::Ref(..)) => return false,
                _ => {}
            }
        }
        match (pt, at) {
            // Not solvable from an associated type (it is replaced once the concrete type is known)
            (Ty::Assoc(_), _) => true,
            (Ty::Param(i), t) => match sol.get(i as usize).copied().flatten() {
                // (a turbofish's type with holes, `f::<Box<_>>(Box::new(100))`: the argument's type that fits it fills
                // them)
                Some(prev) if prev != t && self.fits_holes(prev, t, 0) => {
                    sol[i as usize] = Some(t);
                    true
                }
                Some(prev) => prev == t,
                None => {
                    if let Some(s) = sol.get_mut(i as usize) {
                        *s = Some(t);
                    }
                    true
                }
            },
            (Ty::Ref(_, a), Ty::Ref(_, b))
            | (Ty::Ptr(_, a), Ty::Ptr(_, b))
            // (`&mut x` passed for a `*mut T` coerces)
            | (Ty::Ptr(_, a), Ty::Ref(_, b))
            | (Ty::Slice(a), Ty::Slice(b))
            | (Ty::Box(a), Ty::Box(b)) => self.match_ty_in(*a, *b, sol, exact),
            // (a const generic length: solved with an array Ty::Array(Unit, m) carrying the length)
            (Ty::Array(a, n), Ty::Array(b, m)) if n >= CONST_LEN_BASE && m < CONST_LEN_BASE => {
                self.match_ty_in(Ty::Param((n - CONST_LEN_BASE) as u8), Ty::Array(intern(Ty::Unit), m), sol, exact) && self.match_ty_in(*a, *b, sol, exact)
            }
            (Ty::Array(a, n), Ty::Array(b, m)) => n == m && self.match_ty_in(*a, *b, sol, exact),
            (Ty::Fn(a), Ty::Fn(b)) if a != b => {
                a.params.len() == b.params.len()
                    && a.params
                        .iter()
                        .zip(&b.params)
                        .chain([(&a.ret, &b.ret)])
                        .all(|(&p, &q)| self.match_ty_in(p, q, sol, exact))
            }
            (Ty::Struct(a), Ty::Struct(b)) if a != b => {
                let (sa, sb) = (&self.structs[a as usize], &self.structs[b as usize]);
                // A solved borrowed type can change the representation of a symbolic Cow.
                if let [Ty::Param(param)] = sa.args.as_slice()
                    && matches!(sol.get(*param as usize), Some(Some(Ty::Str | Ty::Slice(_))))
                    && let Some(base) = sa.base
                    && self.struct_index.get("Cow") == Some(&base)
                    && self.struct_item.get(base as usize).is_some_and(|&item| item >= self.std_items_from)
                    && self.partial_subst(pt, sol) == at
                {
                    return true;
                }
                match (sa.base, sb.base) {
                    (Some(x), Some(y)) if x == y => sa
                        .args
                        .iter()
                        .zip(&sb.args)
                        .all(|(&p, &q)| self.match_ty_in(p, q, sol, exact)),
                    _ => false,
                }
            }
            // (`dyn A<T>` against `dyn A<i32>`: their type arguments)
            // (or the same with its parameters' names, the ones known given: a value coerced to the type with them
            // (dyn_unmarked), `Fn(i32) -> U` for `Fn(T) -> U` with T = i32)
            (Ty::Dyn(p), Ty::Dyn(a)) if p != a && p.contains(PMARK) && self.dyn_named_as(p, a, sol) => true,
            (Ty::Dyn(p), Ty::Dyn(a)) if p != a && p.contains(PMARK) => match (self.dyn_parts(p), self.dyn_parts(a)) {
                // (a trait object's arguments are no coercion site: their references' mutabilities agree)
                (Some((n1, x)), Some((n2, y))) => {
                    let (_, send, sync) = crate::types::dyn_autos(p);
                    let (_, actual_send, actual_sync) = crate::types::dyn_autos(a);
                    (!exact || (send, sync) == (actual_send, actual_sync)) && n1 == n2 && x.len() == y.len()
                        && x.iter().zip(&y).all(|(p, q)| p.0 == q.0 && self.refs_agree(p.1, q.1, 0) && self.match_ty(p.1, q.1, sol))
                }
                _ => false,
            },
            (a, b) => a == b,
        }
    }

    /// Whether a is the `dyn` type's text p with its parameters by their names, those of them known then given (sol):
    /// a value coerced to it where only some were known (dyn_unmarked). Which were is not kept, so each subset of
    /// the ones known now is tried
    fn dyn_named_as(&self, p: &'static String, a: &str, sol: &[Option<Ty>]) -> bool {
        let mut known: Vec<u8> = dyn_marks(p).filter(|&i| sol.get(i as usize).copied().flatten().is_some()).collect();
        known.sort_unstable();
        known.dedup();
        if known.len() > 6 {
            return false;
        }
        (0u32..1 << known.len()).any(|mask| {
            let args: Vec<Ty> = (0..sol.len())
                .map(|i| match known.iter().position(|&k| k as usize == i) {
                    Some(b) if mask >> b & 1 == 1 => sol[i].unwrap(),
                    _ => Ty::Param(i as u8),
                })
                .collect();
            matches!(self.dyn_unmarked(self.subst(Ty::Dyn(p), &args)), Ty::Dyn(x) if x == a)
        })
    }

    /// t with each `dyn` type's parameters (dyn_canon's marks) by their names: the type as it was without the marks,
    /// for a value of a type parameter not known yet to be coerced to (a closure passed for `Box<dyn Fn(T) -> T>`)
    pub fn dyn_unmarked(&self, t: Ty) -> Ty {
        if !self.has_param(t) {
            return t;
        }
        match t {
            Ty::Dyn(s) => Ty::Dyn(intern_str(&self.dyn_shown(s, true))),
            Ty::Ref(m, i) => Ty::Ref(m, intern(self.dyn_unmarked(*i))),
            Ty::Ptr(m, i) => Ty::Ptr(m, intern(self.dyn_unmarked(*i))),
            Ty::Box(i) => Ty::Box(intern(self.dyn_unmarked(*i))),
            Ty::Slice(i) => Ty::Slice(intern(self.dyn_unmarked(*i))),
            Ty::Array(i, n) => Ty::Array(intern(self.dyn_unmarked(*i)), n),
            Ty::Fn(f) => Ty::Fn(intern_fn(FnTy { params: f.params.iter().map(|&p| self.dyn_unmarked(p)).collect(), ret: self.dyn_unmarked(f.ret) })),
            Ty::Struct(sid) => match self.structs[sid as usize].base {
                Some(b) => {
                    let args: Vec<Ty> = self.structs[sid as usize].args.iter().map(|&a| self.dyn_unmarked(a)).collect();
                    self.instantiate(b, args).map_or(t, Ty::Struct)
                }
                None => t,
            },
            t => t,
        }
    }

    /// A `dyn` type's text read: its trait's name, and its type arguments (a closure trait's parameters and result,
    /// as `Fn(A) -> R`'s), each with the name of the associated type it binds, if it does
    fn dyn_parts(&self, s: &str) -> Option<(String, Vec<(Option<String>, Ty)>)> {
        use crate::parse::{Bound, GArg, ItemKind, Ty as PTy};
        let f = crate::parse::parse_file(&format!("type __B = dyn {s};")).ok()?;
        let ItemKind::Type(_, _, _, Some(PTy::Dyn(bs))) = &f.items.first()?.kind else { return None };
        let Some(Bound::Trait(_, p)) = bs.first() else { return None };
        let seg = p.segs.last()?;
        let ty = |t: &PTy| self.resolve_with(&crate::ast_types::tysyn(t, None).ok()?, &|_| None).ok();
        let mut out = vec![];
        if let Some((ps, r)) = &seg.fn_args {
            for t in ps {
                out.push((None, ty(t)?));
            }
            out.push((None, match r {
                Some(r) => ty(r)?,
                None => Ty::Unit,
            }));
        }
        for a in &seg.args {
            match a {
                GArg::Ty(t) => out.push((None, ty(t)?)),
                GArg::Bind(n, t) => out.push((Some(n.clone()), ty(t)?)),
                GArg::Lifetime(_) => {}
                GArg::Const(_) => return None,
            }
        }
        Some((seg.name.clone(), out))
    }

    /// A trait's name written as a type behind a pointer before the 2021 edition (`Box<X>`, `&A<T>`): its trait object,
    /// as `dyn X` / `dyn A<T>`. None for any other type
    fn bare_dyn(&self, t: &TySyn, names: &dyn Fn(&str) -> Option<Ty>, edition: u16) -> Option<R<Ty>> {
        if edition >= 2021 {
            return None;
        }
        let (n, args): (&String, &[TySyn]) = match t {
            TySyn::Named(n) => (n, &[]),
            TySyn::App(n, a) => (n, a),
            _ => return None,
        };
        // (not a module's trait (`m__Bar` flattened), whose privacy is not checked here: a private one named through a
        // glob import is an error)
        if !self.is_bare_dyn_trait(n, names) {
            return None;
        }
        if self.deny_bare_trait {
            return Some(Err(format!("trait objects without an explicit `dyn` are deprecated: `dyn {n}` (bare_trait_objects)")));
        }
        if args.is_empty() {
            return Some(Ok(Ty::Dyn(intern_str(n))));
        }
        let mut src = vec![];
        for a in args {
            let t = match self.resolve_with_edition(a, names, edition) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            src.push(self.dyn_src(t, if let TySyn::Named(x) = a { x } else { "" })?);
        }
        Some(Ok(Ty::Dyn(intern_str(&crate::parse::norm_tokens(&format!("{n}<{}>", src.join(", ")))?))))
    }

    fn is_bare_dyn_trait(&self, name: &str, names: &dyn Fn(&str) -> Option<Ty>) -> bool {
        !name.contains("__") && (self.traits.contains_key(name) || self.trait_decls.contains(name))
            && !self.struct_index.contains_key(name) && !self.aliases.contains_key(name) && names(name).is_none()
    }

    /// Make legacy bare trait objects explicit before storing the bound's text
    /// for callers. Insert keywords at parsed type paths to keep their lifetimes.
    fn explicit_legacy_dyn_bounds(&self, bound: &str, names: &dyn Fn(&str) -> Option<Ty>) -> R<Option<String>> {
        use crate::parse::{Bound, GArg, ItemKind, Path, Pos, Ty as PTy, parse_file, tokenize};

        struct BareTraits<'a> {
            program: &'a Program,
            names: &'a dyn Fn(&str) -> Option<Ty>,
            paths: Vec<Pos>,
        }
        impl BareTraits<'_> {
            fn ty(&mut self, ty: &PTy, behind_pointer: bool) -> R<()> {
                match ty {
                    PTy::Path(q, path) => {
                        if let Some(q) = q {
                            self.ty(q, false)?;
                        } else if behind_pointer
                            && let Ok(TySyn::Named(name) | TySyn::App(name, _)) = crate::ast_types::tysyn(ty, None)
                            && self.program.is_bare_dyn_trait(&name, self.names)
                        {
                            if self.program.deny_bare_trait {
                                return Err(format!("trait objects without an explicit `dyn` are deprecated: `dyn {name}` (bare_trait_objects)"));
                            }
                            self.paths.push(path.pos);
                        }
                        let boxed = q.is_none() && !self.program.struct_index.contains_key("Box")
                            && path.segs.last().is_some_and(|seg| seg.name == "Box" && seg.args.len() == 1);
                        self.path(path, boxed)?;
                    }
                    PTy::Ref(_, _, ty) | PTy::Ptr(_, ty) => self.ty(ty, true)?,
                    PTy::Slice(ty) | PTy::Array(ty, _) => self.ty(ty, false)?,
                    PTy::Tuple(types) => self.types(types)?,
                    PTy::Fn(params, ret) => {
                        self.types(params)?;
                        self.ty(ret, false)?;
                    }
                    PTy::Dyn(bounds) | PTy::Impl(bounds) => {
                        for bound in bounds {
                            if let Bound::Trait(_, path) = bound {
                                self.path(path, false)?;
                            }
                        }
                    }
                    PTy::Never | PTy::Infer | PTy::Macro(_) => {}
                }
                Ok(())
            }

            fn path(&mut self, path: &Path, boxed: bool) -> R<()> {
                for (i, seg) in path.segs.iter().enumerate() {
                    for (j, arg) in seg.args.iter().enumerate() {
                        match arg {
                            GArg::Ty(ty) => self.ty(ty, boxed && i + 1 == path.segs.len() && j == 0)?,
                            GArg::Bind(_, ty) => self.ty(ty, false)?,
                            GArg::Lifetime(_) | GArg::Const(_) => {}
                        }
                    }
                    if let Some((params, ret)) = &seg.fn_args {
                        self.types(params)?;
                        if let Some(ret) = ret {
                            self.ty(ret, false)?;
                        }
                    }
                }
                Ok(())
            }

            fn types(&mut self, types: &[PTy]) -> R<()> {
                for ty in types {
                    self.ty(ty, false)?;
                }
                Ok(())
            }
        }

        if !bound.contains(['&', '*']) && !bound.contains("Box") {
            return Ok(None);
        }
        const PREFIX: &str = "type __Bound = dyn ";
        let input = format!("{PREFIX}{bound};");
        let Ok(file) = parse_file(&input) else { return Ok(None) };
        let Some(ItemKind::Type(_, _, _, Some(ty))) = file.items.first().map(|item| &item.kind) else { return Ok(None) };
        let mut legacy = BareTraits { program: self, names, paths: Vec::new() };
        legacy.ty(ty, false)?;
        if legacy.paths.is_empty() {
            return Ok(None);
        }
        let mut text = bound.to_string();
        for token in tokenize(&input)?.into_iter().rev() {
            if legacy.paths.contains(&Pos { line: token.line, col: token.col }) {
                text.insert_str(token.lo as usize - PREFIX.len(), "dyn ");
            }
        }
        Ok(Some(text))
    }

    /// The text of a `dyn` type written with names (a type parameter's, or `Self`), each of them that names gives
    /// a type replaced: a type parameter by its mark `__zp{i}_{name}`, another type by its text (dyn_src). So the
    /// type is the same where it is written in a generic fn's or type's declaration and where it is used, its
    /// parameters given (Program::subst) or named in the env of an instance. None where nothing is replaced
    fn dyn_canon(&self, s: &str, names: &dyn Fn(&str) -> Option<Ty>) -> Option<String> {
        if !s.contains(['<', '(']) {
            return None;
        }
        crate::parse::rewrite_tokens(s, &mut |k, toks| {
            let t = &toks[k];
            // (not the trait's name, a path's segment, an associated type's binding nor a keyword)
            if k == 0 || toks[k - 1].text == ":" || toks.get(k + 1).is_some_and(|n| n.text == ":" || n.text == "=") {
                return None;
            }
            if matches!(t.text.as_str(), "dyn" | "mut" | "const" | "fn" | "for" | "impl" | "as" | "where" | "unsafe" | "extern") {
                return None;
            }
            // (a name the env gives, before a mark: a generic parameter named like one is that parameter; a mark that
            // names nothing here stays as it is)
            match names(&t.text)? {
                Ty::Param(HOLE) => None,
                Ty::Param(i) => Some(format!("{PMARK}{i}_{}", t.text)),
                ty => self.dyn_src(ty, &t.text),
            }
        })
    }

    /// A type spelling that resolves back to `t`, with internal names for placeholders and type parameters.
    /// An unresolved associated type has no such spelling.
    pub fn dyn_src(&self, t: Ty, name: &str) -> Option<String> {
        let r = |t: Ty| self.dyn_src(t, "");
        Some(match t {
            Ty::Param(HOLE) => "_".into(),
            Ty::Param(i) if name.is_empty() => format!("{PMARK}{i}_T{i}"),
            Ty::Param(i) => format!("{PMARK}{i}_{name}"),
            Ty::Ref(m, i) => format!("&{}{}", if m { "mut " } else { "" }, r(*i)?),
            Ty::Ptr(m, i) => format!("*{} {}", if m { "mut" } else { "const" }, r(*i)?),
            Ty::Slice(i) => format!("[{}]", r(*i)?),
            Ty::Array(i, n) if n < CONST_LEN_BASE => format!("[{}; {n}]", r(*i)?),
            Ty::Array(..) | Ty::Assoc(_) => return None,
            Ty::Str => "str".into(),
            Ty::Unit => "()".into(),
            Ty::Never => "!".into(),
            Ty::Box(i) => format!("Box<{}>", r(*i)?),
            Ty::Dyn(s) => format!("dyn {s}"),
            Ty::Fn(f) => {
                let ps: Vec<String> = f.params.iter().map(|&p| r(p)).collect::<Option<_>>()?;
                match f.ret {
                    Ty::Unit => format!("fn({})", ps.join(", ")),
                    rt => format!("fn({}) -> {}", ps.join(", "), r(rt)?),
                }
            }
            Ty::Struct(sid) => {
                let sd = &self.structs[sid as usize];
                let named = |b: u32| Some(&self.structs[b as usize].name).filter(|n| self.struct_index.get(*n) == Some(&b));
                let args = || sd.args.iter().map(|&a| r(a)).collect::<Option<Vec<String>>>();
                let text = match sd.base {
                    Some(b) if self.is_tuple(b) => args().map(|a| if a.len() == 1 { format!("({},)", a[0]) } else { format!("({})", a.join(", ")) }),
                    Some(b) => named(b).and_then(|n| Some(format!("{n}<{}>", args()?.join(", ")))),
                    None => named(sid).cloned(),
                };
                // (a placeholder or a closure as its mark; another struct the program does not name, not at all)
                match text {
                    Some(t) => t,
                    None if self.is_placeholder(sid) || self.closure_of_struct.contains_key(&self.base_of(sid)) => format!("{SMARK}{sid}"),
                    None => return None,
                }
            }
            t => {
                let n = self.tn(t);
                n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_').then_some(n)?
            }
        })
    }

    /// Ty → TySyn (to write instances by name in the cache)
    pub fn ty_syn(&self, t: Ty) -> TySyn {
        match t {
            Ty::Ref(m, i) => TySyn::Ref(m, Box::new(self.ty_syn(*i))),
            Ty::Ptr(m, i) => TySyn::Ptr(m, Box::new(self.ty_syn(*i))),
            Ty::Slice(i) => TySyn::Slice(Box::new(self.ty_syn(*i))),
            Ty::Array(i, n) => TySyn::Array(Box::new(self.ty_syn(*i)), ArrLen::Lit(n as u64)),
            Ty::Str => TySyn::Str,
            // (a struct's mark names it: a placeholder, which no cache keeps)
            Ty::Dyn(s) => TySyn::Dyn(self.dyn_shown(s, false)),
            Ty::Box(i) => TySyn::App("Box".into(), vec![self.ty_syn(*i)]),
            Ty::Assoc(a) => TySyn::Assoc(Box::new(self.ty_syn(a.base)), a.name.clone()),
            Ty::Fn(f) => TySyn::FnPtr(
                f.params.iter().chain([&f.ret]).map(|&t| self.ty_syn(t)).collect(),
            ),
            Ty::Struct(id) => {
                let sd = &self.structs[id as usize];
                match sd.base {
                    Some(b) if self.is_tuple(b) => {
                        TySyn::Tuple(sd.args.iter().map(|&a| self.ty_syn(a)).collect())
                    }
                    Some(b) => TySyn::App(
                        self.structs[b as usize].name.clone(),
                        sd.args.iter().map(|&a| self.ty_syn(a)).collect(),
                    ),
                    None => TySyn::Named(sd.name.clone()),
                }
            }
            t => TySyn::Prim(t),
        }
    }

    fn layout(
        &mut self,
        id: usize,
        sdefs: &[(usize, String, AdtShape, Vec<String>)],
        items: &[SrcItem],
        state: &mut [u8],
        held: &mut HeldMemo,
    ) -> R<()> {
        match state[id] {
            2 => return Ok(()),
            1 => {
                // (at the item's first token past its attributes, as rustc: name_line reads the mark)
                return Err(format!("{}:1: \u{5}\u{5}recursive type `{}` has infinite size", items[sdefs[id].0].line, sdefs[id].1));
            }
            _ => {}
        }
        state[id] = 1;
        let (ii, _, shape, generics) = &sdefs[id];
        let line = items[*ii].line;
        let gnames: Vec<&str> = generics.iter().map(|s| s.as_str()).collect();
        // Lay out first the types held by value (not what references / pointers point to)
        let fields_of = |sh: &AdtShape| -> Vec<TySyn> {
            match sh {
                AdtShape::Struct(f) => f.iter().map(|x| x.1.clone()).collect(),
                AdtShape::Enum(vs) => vs
                    .iter()
                    .flat_map(|v| v.fields.iter().map(|x| x.1.clone()))
                    .collect(),
            }
        };
        let mut todo: Vec<(TySyn, Vec<String>, u32)> = fields_of(shape)
            .into_iter()
            .map(|t| (t, generics.clone(), 0))
            .collect();
        let mut visited_bases = HashSet::default();
        while let Some((t, gs, alias_depth)) = todo.pop() {
            match t {
                TySyn::Named(n) if !gs.contains(&n) => {
                    if let Some(&sid) = self.struct_index.get(&n) {
                        if sdefs[sid as usize].3.is_empty() {
                            self.layout(sid as usize, sdefs, items, state, held)?;
                        }
                    }
                }
                // `Box<T>` is a pointer, so T's layout is not needed
                TySyn::App(n, _) if n == "Box" && !self.struct_index.contains_key(&n) => {}
                // (`C::Assoc<Self>` / `type MaybeBox<T> = <T as A<T, Box<T>>>::B;`: a projection, whose type is the
                // impl's: whether it holds its arguments by value is not known here)
                // (`A::Allocated<Self>` arrives as `Allocated<..>`: a name that is no struct and no alias is such an
                // associated type)
                TySyn::App(n, _) if n.contains("::") || (!self.struct_index.contains_key(&n) && !self.aliases.contains_key(&n)) => {}
                // (`type Alias<T> = (T, <() as Tr>::A);`: its value with the arguments, whose projections are skipped
                // and whose other parts are held as written)
                TySyn::App(n, args) if alias_depth < 64 && self.aliases.get(&n).is_some_and(|a| syn_has_assoc(&a.1)) => {
                    let (ps, body) = self.aliases[&n].clone();
                    if ps.len() == args.len() {
                        todo.push((subst_tysyn(&body, &ps, &args), gs, alias_depth + 1));
                    }
                }
                // (`type MapImpl<K, V> = BTreeMap<K, V>;` held as `MapImpl<String, Value>`: what the alias stands for
                // holds by value, not each of its arguments (serde_json's `Value::Object(Map<String, Value>)`). Not
                // an alias through itself, which resolving reports)
                TySyn::App(n, args) if alias_depth < 64 && self.aliases.get(&n).is_some_and(|a| a.0.len() == args.len()) && !self.struct_index.contains_key(&n) => {
                    let (ps, body) = self.aliases[&n].clone();
                    todo.push((subst_tysyn(&body, &ps, &args), gs, alias_depth + 1));
                }
                TySyn::App(n, args) => {
                    // The type arguments the type holds by value (`Vec<T>`'s T is behind a pointer, so it is not needed)
                    let mut by_value = vec![true; args.len()];
                    // (a generic type holding itself by value: `struct Foo<T> { f: Option<Foo<T>> }`)
                    if self.struct_index.get(&n) == Some(&(id as u32)) {
                        return Err(format!("{line}:1: recursive type `{}` has infinite size", sdefs[id].1));
                    }
                    if let Some(&sid) = self.struct_index.get(&n) {
                        let bg = sdefs[sid as usize].3.clone();
                        let fs = fields_of(&sdefs[sid as usize].2);
                        // (fewer arguments than parameters: the rest are defaults, `HashMap<K, V>` of
                        // `HashMap<K, V, S = RandomState>`)
                        if args.len() <= bg.len() {
                            // (a struct of the build and its number of parameters by its name; its parameters and field
                            // types by its index: for what its fields hold by value)
                            let index = &self.struct_index;
                            let aliases = &self.aliases;
                            let defs = HeldDefs {
                                sid_of: &|m: &str| index.get(m).map(|&d| (d, sdefs[d as usize].3.len())),
                                def_of: &|d: u32| (sdefs[d as usize].3.clone(), fields_of(&sdefs[d as usize].2)),
                                alias_of: &|m: &str| aliases.get(m).cloned(),
                            };
                            for (k, v) in by_value.iter_mut().enumerate() {
                                *v = struct_holds_param(sid, k, &defs, 0, held);
                            }
                        }
                        if visited_bases.insert(sid) {
                            todo.extend(fs.into_iter().map(|t| (t, bg.clone(), alias_depth)));
                        }
                    }
                    todo.extend(args.into_iter().zip(by_value).filter(|(_, v)| *v).map(|(a, _)| (a, gs.clone(), alias_depth)));
                }
                TySyn::Tuple(es) => todo.extend(es.into_iter().map(|a| (a, gs.clone(), alias_depth))),
                TySyn::Array(e, len) => {
                    // (the types its length takes the size of, laid out first: `[u8; size_of::<Pair>()]`)
                    if let ArrLen::Const(text) = &len {
                        let mut deps = vec![];
                        self.size_of_deps(text, 0, &mut deps);
                        todo.extend(deps.into_iter().map(|d| (d, gs.clone(), alias_depth)));
                    }
                    todo.push((*e, gs, alias_depth))
                }
                TySyn::ConstExpr(text) => {
                    let mut deps = vec![];
                    self.size_of_deps(&text, 0, &mut deps);
                    todo.extend(deps.into_iter().map(|d| (d, gs.clone(), alias_depth)));
                }
                _ => {}
            }
        }
        let edition = self.edition_of_item(*ii, self.edition);
        let res = |this: &Program, fs: &[(String, TySyn)]| -> R<Vec<(String, Ty)>> {
            fs.iter()
                .map(|(n, t)| {
                    Ok((
                        n.clone(),
                        this.resolve_g_edition(t, &gnames, edition)
                            .map_err(|e| format!("{line}:1: {e}"))?,
                    ))
                })
                .collect()
        };
        let generic = !generics.is_empty();
        match shape {
            AdtShape::Struct(fields) => {
                let fs = res(self, fields)?;
                if generic {
                    self.structs.get_mut(id).fields =
                        fs.into_iter().map(|(n, t)| (n, t, 0)).collect();
                } else {
                    let (out, size, align) = self.adt_fields_layout(&sdefs[id].1, fs);
                    let sd = self.structs.get_mut(id);
                    sd.fields = out;
                    sd.size = size;
                    sd.align = align;
                }
            }
            AdtShape::Enum(vs) => {
                let mut discrs = vec![0; vs.len()];
                let name = &sdefs[id].1;
                let order = enum_discriminant_order(vs, name, line)?;
                // (a discriminant is a value of the repr type, isize without one: `(1 << 63) >> 63` is -1)
                let dt = self.reprs.get(&self.structs[id as u32 as usize].name).copied().unwrap_or(Ty::Isize);
                let dit = It::of_ty(dt);
                let mut env: Vec<(String, i128, Option<It>, Option<crate::parse::Expr>)> = vec![];
                let needs_env = vs.iter().any(|v| !v.discr_src.is_empty());
                for i in 0..vs.len() {
                    let idx = order.as_ref().map_or(i, |order| order[i]);
                    let v = &vs[idx];
                    let next = || {
                        let Some(prev) = idx.checked_sub(1) else { return Some(0) };
                        let d = discrs[prev] as i128;
                        dit.map_or(d, |it| it.wrap(d)).checked_add(1)
                    };
                    let d = if v.discr_src.is_empty() {
                        match v.discr {
                            Some(x) => x,
                            // (an implicit one past the repr type's range is E0370: `#[repr(u8)]`'s `A = 255, B`)
                            None => match next().filter(|&n| dit.is_none_or(|it| it.fits(n))) {
                                Some(n) => n as i64,
                                None => return Err(format!("{line}:1: enum discriminant overflowed (E0370): `{}`", v.name)),
                            },
                        }
                    } else {
                        // A same-enum dependency already has a value in env.
                        let e = crate::parse::parse_expr(&v.discr_src).map_err(|e| format!("{line}:1: {e}"))?;
                        let x = self.eval_enum_discriminant(&subst_consts(&e, &env), dt).map_err(|e| {
                            format!("{line}:1: \u{6}discriminant {}\u{6}{e}", v.name)
                        })?;
                        i64::try_from(x).or_else(|_| u64::try_from(x).map(|u| u as i64)).map_err(|_| format!("{line}:1: discriminant out of range"))?
                    };
                    if needs_env {
                        // (as a value of the repr type: `#[repr(u64)]`'s `1 << 63` is 2^63, not i64::MIN)
                        let it = It::of_ty(dt);
                        let val = it.map_or(d as i128, |it| it.wrap(d as i128));
                        env.push((format!("{name}::{}", v.name), val, it, None));
                        env.push((format!("Self::{}", v.name), val, it, None));
                    }
                    discrs[idx] = d;
                }
                for (i, d) in discrs.iter().enumerate() {
                    if discrs[..i].contains(d) {
                        return Err(format!(
                            "{line}:1: discriminant value `{d}` assigned more than once"
                        ));
                    }
                }
                let repr = self.reprs.get(&self.structs[id as u32 as usize].name).copied();
                let tag = if let Some(t) = repr {
                    // (`#[repr(u8)]`: the discriminants are values of that type, `!0 as u8` is 255)
                    let bits = t.bits();
                    if bits < 64 {
                        for d in &mut discrs {
                            let m = (1i64 << bits) - 1;
                            let v = *d & m;
                            *d = if t.signed() && v >> (bits - 1) == 1 { v - (1i64 << bits) } else { v };
                        }
                    }
                    t
                } else {
                    // (the smallest integer type that holds every discriminant, as rustc picks)
                    let (lo, hi) = (discrs.iter().copied().min().unwrap_or(0), discrs.iter().copied().max().unwrap_or(0));
                    if lo >= 0 {
                        if hi <= 0xff { Ty::U8 } else if hi <= 0xffff { Ty::U16 } else if hi <= 0xffff_ffff { Ty::U32 } else { Ty::U64 }
                    } else if lo >= -0x80 && hi <= 0x7f {
                        Ty::I8
                    } else if lo >= -0x8000 && hi <= 0x7fff {
                        Ty::I16
                    } else if lo >= -0x8000_0000 && hi <= 0x7fff_ffff {
                        Ty::I32
                    } else {
                        Ty::I64
                    }
                };
                let mut rv = vec![];
                for (v, d) in vs.iter().zip(discrs) {
                    rv.push((v.name.clone(), v.kind, res(self, &v.fields)?, d));
                }
                if generic {
                    let sd = self.structs.get_mut(id);
                    sd.tag = tag;
                    sd.variants = rv
                        .into_iter()
                        .map(|(name, kind, fs, discr)| VariantDef {
                            name,
                            kind,
                            fields: fs.into_iter().map(|(n, t)| (n, t, 0)).collect(),
                            discr,
                        })
                        .collect();
                } else {
                    let (vs, size, align) = self.enum_layout(&sdefs[id].1, rv, tag);
                    let sd = self.structs.get_mut(id);
                    sd.tag = tag;
                    sd.variants = vs;
                    sd.size = size;
                    sd.align = align;
                }
            }
        }
        state[id] = 2;
        self.structs.get_mut(id).laid = true;
        Ok(())
    }

    pub fn resolve(&self, t: &TySyn) -> R<Ty> {
        self.resolve_with(t, &|_| None)
    }

    /// The declared type of a generic fn's `impl` return with its holes (Program::opaque_generic), as this instance's
    /// env resolves it: `Self` the impl's self type
    pub fn opaque_decl(&self, t: &crate::parse::Ty, env: &TyEnv) -> Option<Ty> {
        let me = TySyn::Named("Self".into());
        let ts = crate::ast_types::tysyn(t, Some(&me)).ok()?;
        self.resolve_env(&ts, env).ok()
    }

    pub fn resolve_env(&self, t: &TySyn, env: &TyEnv) -> R<Ty> {
        self.resolve_env_edition(t, env, self.edition)
    }

    pub fn resolve_env_edition(&self, t: &TySyn, env: &TyEnv, edition: u16) -> R<Ty> {
        self.resolve_with_edition(t, &|n| {
            if n == "Self" {
                return env.self_ty.or(env.self_sid.map(Ty::Struct));
            }
            env.params.iter().find(|p| p.0 == n).map(|p| p.1)
        }, edition)
    }

    /// Method `name` of struct `sid`
    /// Whether the references in two types' struct arguments agree, `&` and `&mut` apart (match_ty does not tell them
    /// apart), past any references around the two: `Either<&L, &R>` is not `Either<&mut i32, &mut u8>`'s self type, and
    /// `&W<&T>` (a `&self` receiver) is not `W<&mut i32>`'s
    /// Whether two impls' self types could be one type: they unify, each impl's type and const parameters its own
    /// (`Cake<T>` and `Cake<Box<U>>` could, `[u8; N]` and `[u8; 1]` at N = 1, `fn(T)` and `fn(i32)`; `W<i32>` and
    /// `W<u8>` could not, nor `Either<&L, &R>` and `Either<&mut L, &mut R>`, nor `W<T, T>` and `W<u8, u16>`)
    fn self_tys_overlap(&self, a: Ty, b: Ty, headers: [&Summary; 2]) -> bool {
        use crate::types::CONST_LEN_BASE;
        // (a binding: of impl s's parameter (a type parameter, or a const one), to a type of impl s2's. A const value is
        // `Array(Unit, n)`, as match_ty has it, and an array length `CONST_LEN_BASE + i` is const parameter i: one
        // binding for a const parameter, whether it stands as a type argument or as a length)
        struct U<'a> {
            p: &'a Program,
            tys: FxMap<(u8, u8), (u8, Ty)>,
        }
        fn len_ty(n: u32) -> Ty {
            if n >= CONST_LEN_BASE { Ty::Param((n - CONST_LEN_BASE) as u8) } else { Ty::Array(intern(Ty::Unit), n) }
        }
        impl U<'_> {
            /// Whether impl s's parameter x occurs in t (of impl st), through the bindings so far
            fn occurs(&self, s: u8, x: u8, st: u8, t: Ty, depth: u32) -> bool {
                if depth > 32 {
                    return true;
                }
                match t {
                    Ty::Param(y) if (st, y) == (s, x) => true,
                    Ty::Param(y) => self.tys.get(&(st, y)).is_some_and(|&(s2, t2)| self.occurs(s, x, s2, t2, depth + 1)),
                    Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) => self.occurs(s, x, st, *i, depth + 1),
                    Ty::Array(i, n) => (n >= CONST_LEN_BASE && self.occurs(s, x, st, len_ty(n), depth + 1)) || self.occurs(s, x, st, *i, depth + 1),
                    Ty::Fn(f) => f.params.iter().any(|&u| self.occurs(s, x, st, u, depth + 1)) || self.occurs(s, x, st, f.ret, depth + 1),
                    Ty::Struct(sid) => self.p.structs[sid as usize].args.iter().any(|&u| self.occurs(s, x, st, u, depth + 1)),
                    _ => false,
                }
            }
            fn bind(&mut self, s: u8, x: u8, st: u8, t: Ty) -> bool {
                // (`T = Box<T>` has no finite solution: no overlap)
                if self.occurs(s, x, st, t, 0) {
                    return false;
                }
                self.tys.insert((s, x), (st, t));
                true
            }
            fn ty(&mut self, sa: u8, a: Ty, sb: u8, b: Ty, depth: u32) -> bool {
                if depth > 32 {
                    return true;
                }
                if let Ty::Param(x) = a {
                    if let Some(&(s2, t2)) = self.tys.get(&(sa, x)) {
                        return self.ty(s2, t2, sb, b, depth + 1);
                    }
                }
                if let Ty::Param(y) = b {
                    if let Some(&(s2, t2)) = self.tys.get(&(sb, y)) {
                        return self.ty(sa, a, s2, t2, depth + 1);
                    }
                }
                match (a, b) {
                    (Ty::Param(x), Ty::Param(y)) if sa == sb && x == y => true,
                    (Ty::Param(x), _) => self.bind(sa, x, sb, b),
                    (_, Ty::Param(y)) => self.bind(sb, y, sa, a),
                    // (an associated type, `T::Item`, may be any type)
                    (Ty::Assoc(_), _) | (_, Ty::Assoc(_)) => true,
                    (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => m == n && self.ty(sa, *x, sb, *y, depth + 1),
                    (Ty::Box(x), Ty::Box(y)) | (Ty::Slice(x), Ty::Slice(y)) => self.ty(sa, *x, sb, *y, depth + 1),
                    (Ty::Array(x, n), Ty::Array(y, k)) => {
                        let lens = if n < CONST_LEN_BASE && k < CONST_LEN_BASE { n == k } else { self.ty(sa, len_ty(n), sb, len_ty(k), depth + 1) };
                        lens && self.ty(sa, *x, sb, *y, depth + 1)
                    }
                    (Ty::Fn(f), Ty::Fn(g)) => {
                        f.params.len() == g.params.len()
                            && f.params.iter().zip(&g.params).all(|(&u, &v)| self.ty(sa, u, sb, v, depth + 1))
                            && self.ty(sa, f.ret, sb, g.ret, depth + 1)
                    }
                    (Ty::Struct(x), Ty::Struct(y)) => {
                        let p = self.p;
                        if p.base_of(x) != p.base_of(y) {
                            return false;
                        }
                        let (xa, ya) = (p.structs[x as usize].args.clone(), p.structs[y as usize].args.clone());
                        xa.len() != ya.len() || xa.iter().zip(&ya).all(|(&u, &v)| self.ty(sa, u, sb, v, depth + 1))
                    }
                    _ => a == b,
                }
            }
        }
        let mut u = U { p: self, tys: FxMap::default() };
        if !u.ty(0, a, 1, b, 0) { return false; }
        // Unification can link parameters from both headers before one is fixed to a DST.
        // Check the implicit Sized obligation against the final bindings on both sides.
        fn unsized_binding(u: &U<'_>, side: u8, t: Ty, depth: u32) -> bool {
            if t.is_unsized() { return true; }
            if depth >= 32 { return false; }
            match t {
                Ty::Param(i) => u.tys.get(&(side, i)).is_some_and(|&(s, t)| unsized_binding(u, s, t, depth + 1)),
                Ty::Struct(sid) => {
                    let def = &u.p.structs[sid as usize];
                    def.base.is_some_and(|base| u.p.instance_unsized_with(base, &def.args, &|arg| unsized_binding(u, side, arg, depth + 1)))
                }
                _ => false,
            }
        }
        u.tys.iter().all(|(&(side, i), &(other, ty))| {
            let header = headers[side as usize];
            !unsized_binding(&u, other, ty, 0) || header.impl_generics.get(i as usize).is_some_and(|g| header.adt_unsized.contains(&g.0))
        })
    }

    /// Compare an impl's associated constant with the trait declaration using that impl's type arguments.
    #[cold]
    fn check_associated_constant_types(&self, items: &[SrcItem], sums: &[Summary]) -> R<()> {
        use crate::lexer::ItemKind;
        let mut declared = FxMap::default();
        for (item, summary) in items.iter().zip(sums) {
            let ItemKind::TraitMember(owner) = item.kind else { continue };
            let Some((name, ty)) = summary.assoc_const_decl.as_deref() else { continue };
            let header = &sums[owner as usize];
            if let Some(trait_name) = header.trait_decl.as_deref() {
                declared.insert((trait_name, name.as_str()), (ty, header));
            }
        }
        if declared.is_empty() {
            return Ok(());
        }
        for (index, (item, summary)) in items.iter().zip(sums).enumerate() {
            let ItemKind::ImplMember(owner) = item.kind else { continue };
            if summary.consts.is_empty() {
                continue;
            }
            let implementation = &sums[owner as usize];
            if implementation.impl_trait.is_none() || implementation.impl_generics.len() >= HOLE as usize {
                continue;
            }
            let names: Vec<&str> = implementation.impl_generics.iter().map(|(name, _)| name.as_str()).collect();
            let (trait_name, args) = impl_trait_of(self, items, sums, index, &names);
            let Some(args) = args else { continue };
            let Some(self_ty) = implementation.impl_self_ty.as_ref().and_then(|ty| self.resolve_g(ty, &names).ok()) else { continue };
            let self_sid = if let Ty::Struct(sid) = self_ty { Some(sid) } else { None };
            let actual = TyEnv {
                self_sid,
                self_ty: Some(self_ty),
                params: names.iter().enumerate().map(|(i, &name)| (name.to_string(), Ty::Param(i as u8))).collect(),
            };
            for (name, ty, _) in &summary.consts {
                let name = name.rsplit("::").next().unwrap_or(name).split('#').next().unwrap_or(name);
                let Some(&(decl, trait_header)) = declared.get(&(trait_name.as_str(), name)) else { continue };
                let params: Vec<_> = trait_header.trait_generics.iter().filter(|(name, _)| !name.starts_with('#')).collect();
                if params.len() != args.len() {
                    continue;
                }
                let expected = TyEnv {
                    self_sid,
                    self_ty: Some(self_ty),
                    params: params.into_iter().zip(&args).map(|((name, _), &ty)| (name.clone(), ty)).collect(),
                };
                let (Ok(expected), Ok(actual)) = (self.resolve_env(decl, &expected), self.resolve_env(ty, &actual)) else { continue };
                if expected != actual && !self.has_param(expected) && !self.has_param(actual) {
                    return Err(format!("{}:1: implemented const `{name}` has an incompatible type for trait (E0326)", item.line));
                }
            }
        }
        Ok(())
    }

    fn const_impl_info(&self, items: &[SrcItem], sums: &[Summary], item: usize, header: &Summary, names: &[&str]) -> ConstImpl {
        let self_ty = header.impl_self_ty.as_ref().and_then(|ty| self.resolve_g(ty, names).ok());
        let (trait_name, trait_args) = if header.impl_trait.is_some() {
            let (name, args) = impl_trait_of(self, items, sums, item, names);
            (Some(name), args)
        } else {
            (None, None)
        };
        let maybe_unsized = names.iter().enumerate()
            .filter_map(|(i, name)| header.adt_unsized.iter().any(|p| p == name).then_some(i))
            .collect();
        ConstImpl { self_ty, trait_name, trait_args, ngen: names.len(), maybe_unsized }
    }

    /// The impls of the consts of const_groups, once types resolve: their self types and trait arguments. Two inherent
    /// impls' consts whose self types may be one type are E0592's duplicate after all (`impl<T> W<T> { const C }` and
    /// `impl W<u8> { const C }`), at the first one's line as rustc has it
    fn const_group_impls(&mut self, items: &[SrcItem], sums: &[Summary]) -> R<()> {
        for g in 0..self.const_groups.len() {
            for k in 0..self.const_groups[g].len() {
                let ci = self.const_groups[g][k];
                let ii = self.consts[ci as usize].item as usize;
                let crate::lexer::ItemKind::ImplMember(h) = items[ii].kind else { continue };
                let sm = &sums[h as usize];
                let gn: Vec<&str> = sm.impl_generics.iter().map(|g| g.0.as_str()).collect();
                let info = self.const_impl_info(items, sums, ii, sm, &gn);
                self.const_impls.insert(ci, info);
            }
            let cs = &self.const_groups[g];
            for (k, &b) in cs.iter().enumerate() {
                for &a in &cs[..k] {
                    let (ia, ib) = (&self.const_impls[&a], &self.const_impls[&b]);
                    if ia.trait_name.is_some() || ib.trait_name.is_some() {
                        continue;
                    }
                    let header = |ci: u32| match items[self.consts[ci as usize].item as usize].kind {
                        crate::lexer::ItemKind::ImplMember(h) => Some(&sums[h as usize]),
                        _ => None,
                    };
                    let apart = matches!((ia.self_ty, ib.self_ty, header(a), header(b)),
                        (Some(x), Some(y), Some(ha), Some(hb)) if !self.self_tys_overlap(x, y, [ha, hb]));
                    if !apart {
                        let c = &self.consts[a as usize];
                        return Err(format!("{}:1: duplicate definition of `{}`", items[c.item as usize].line, c.name));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn const_impl_matches(&self, c: u32, t: Option<Ty>, tr: Option<&str>, args: Option<&[Ty]>) -> bool {
        let tr = tr.map(|tr| tr.rsplit("::").next().unwrap_or(tr));
        let Some(im) = self.const_impls.get(&c) else { return false };
        let mut sol = vec![None; im.ngen];
        if let Some(t) = t {
            if !im.self_ty.is_some_and(|st| crate::traits::mtch(self, st, t, &mut sol, false, 0))
                || sol.iter().enumerate().any(|(i, arg)| arg.is_some_and(Ty::is_unsized) && !im.maybe_unsized.contains(&i))
            {
                return false;
            }
        }
        if tr.is_some_and(|tr| im.trait_name.as_deref() != Some(tr)) {
            return false;
        }
        match (args, &im.trait_args) {
            (None, _) => true,
            (Some(a), Some(ta)) => a.len() == ta.len() && ta.iter().zip(a).all(|(&p, &x)| crate::traits::mtch(self, p, x, &mut sol, false, 0)),
            (Some(_), None) => false,
        }
    }

    /// Of the consts of ci's group (const_groups), the one of the impl a use names: by the self type t (an exact match
    /// of the impl's), the trait tr and its arguments args, and else by the type the use expects (want, typenum's
    /// `let x: i16 = Z0::INT`). ci itself when ci has no group, or when none fits
    pub fn pick_const(&self, ci: u32, t: Option<Ty>, tr: Option<&str>, args: Option<&[Ty]>, want: Option<Ty>) -> u32 {
        let Some(&g) = self.const_group.get(&ci) else { return ci };
        let group = &self.const_groups[g as usize];
        let fit: Vec<u32> = group.iter().copied().filter(|&c| self.const_impl_matches(c, t, tr, args)).collect();
        if let [c] = fit[..] {
            return c;
        }
        // (several: the one whose declared type is the one wanted)
        if let (Some(w), true) = (want.filter(|&w| !self.has_param(w)), fit.len() > 1) {
            let by_ty: Vec<u32> = fit.iter().copied().filter(|&c| self.consts[c as usize].ty == w).collect();
            if let [c] = by_ty[..] {
                return c;
            }
        }
        if fit.contains(&ci) { ci } else { fit.first().copied().unwrap_or(ci) }
    }

    /// The self type a path to an associated item names by its segment before the last (`W::<u16>::new`, `Alias::C`
    /// of `type Alias = W<u16>`, `Self::C`, `T::C` of a type parameter), modules before it stripped; None when that is
    /// no type (or a type parameter still)
    pub fn path_self(&self, p: &crate::parse::Path, env: &TyEnv) -> Option<Ty> {
        let n = p.segs.len();
        if n < 2 || (n > 2 && self.strip_mods_p(&PPath::of(p)).is_none_or(|q| q.segs.len() != 2)) {
            return None;
        }
        let ty = crate::parse::Ty::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![p.segs[n - 2].clone()], pos: Default::default() });
        let ts = crate::ast_types::tysyn(&ty, Some(&TySyn::Named("Self".into()))).ok()?;
        self.resolve_env(&ts, env).ok().filter(|t| !matches!(t, Ty::Param(_)))
    }

    /// Of the functions of one name in impls for other instances of a type (self_ty_groups: `impl W<u8> { fn new() }`
    /// beside `impl W<u16> { fn new() }`, `impl From<u8> for W<u8>` beside `impl From<u16> for W<u16>`), one of the impl
    /// for t, the self type the path to it names (path_self): id when it is one, else the first such inherent
    /// function, then the first trait impl's; id when none is
    pub fn fn_for_self_ty(&self, id: u32, t: Ty) -> u32 {
        let name = &self.names[id as usize];
        let Some(group) = self.overloads.get(name.split('#').next().unwrap_or(name)) else { return id };
        let fits = |c: u32| {
            let sig = &self.sigs[c as usize];
            let mut sol = vec![None; sig.generics.len()];
            sig.self_ty.is_some_and(|st| self.match_ty_exact(st, t, &mut sol) && self.impl_sized_args_fit(c, &sol))
        };
        if fits(id) {
            return id;
        }
        let inherent = |c: &u32| self.sigs[*c as usize].impl_trait.is_none();
        group.iter().copied().filter(inherent).find(|&c| fits(c)).or_else(|| group.iter().copied().find(|&c| fits(c))).unwrap_or(id)
    }

    /// fn_for_self_ty of the fn id a path p names (fn_by_p), by the self type the path names in env
    pub fn fn_of_path_self(&self, id: u32, p: &crate::parse::Path, env: &TyEnv) -> u32 {
        if self.self_ty_groups.is_empty() {
            return id;
        }
        let name = &self.names[id as usize];
        let group = name.split('#').next().unwrap_or(name);
        if !self.self_ty_groups.contains(group) {
            return id;
        }
        let sig = &self.sigs[id as usize];
        if sig.impl_trait.is_some() && sig.params.is_empty() && let Some(overloads) = self.overloads.get(group) {
            // A bare constructor such as Vec::new is inherent even when a trait for Vec<u8>
            // declares a function of the same name and was indexed first.
            let owner = self.path_self(p, env);
            let concrete = owner.filter(|&ty| !self.has_param(ty)
                && !matches!(ty, Ty::Struct(s) if !self.structs[s as usize].generics.is_empty() && self.structs[s as usize].args.is_empty()));
            let mut inherent = overloads.iter().copied().filter(|&candidate| {
                let sig = &self.sigs[candidate as usize];
                sig.impl_trait.is_none() && sig.trait_of.is_none() && sig.params.is_empty()
                    && sig.self_ty.is_some_and(|ty| concrete.is_none_or(|owner| {
                        let mut args = vec![None; sig.generics.len()];
                        self.match_ty_exact(ty, owner, &mut args) && self.impl_sized_args_fit(candidate, &args)
                    }))
            });
            if let (Some(candidate), None) = (inherent.next(), inherent.next()) {
                return candidate;
            }
        }
        match self.path_self(p, env) {
            Some(t) => self.fn_for_self_ty(id, t),
            None => id,
        }
    }

    /// Whether each impl parameter bound to a DST was declared `?Sized`.
    pub fn impl_sized_args_fit(&self, id: u32, args: &[Option<Ty>]) -> bool {
        args.iter().enumerate().all(|(i, t)| !t.is_some_and(Ty::is_unsized) || self.fn_maybe_unsized.get(&id).is_some_and(|gens| gens.contains(&i)))
    }

    /// Of the inherent methods with `self` overloading `id` (in impls for other instances of the type), the one whose
    /// self type `t` is (match_ty and arg_refs_agree); `id` when there is not exactly one, or when `id` is not inherent
    pub fn inherent_overload_for(&self, id: u32, t: Ty) -> u32 {
        // (only from an inherent method: a trait impl's (`impl Foo for AtomicUsize { fn store(self, ..) }` beside the
        // inherent `store(&self, ..)`) is chosen by the receiver later, as rustc's by-value step before the autoref)
        if self.sigs[id as usize].impl_trait.is_some() || !self.sigs[id as usize].has_self {
            return id;
        }
        // (by the group's name: self_method may give an overload, `W::f#1`)
        let name = &self.names[id as usize];
        let Some(group) = self.overloads.get(name.split('#').next().unwrap_or(name)) else { return id };
        let fit: Vec<u32> = group
            .iter()
            .copied()
            .filter(|&c| {
                let sig = &self.sigs[c as usize];
                let mut sol = vec![None; sig.generics.len()];
                sig.has_self && sig.impl_trait.is_none() && sig.self_ty.is_some_and(|st| self.match_ty(st, t, &mut sol) && self.impl_sized_args_fit(c, &sol) && self.arg_refs_agree(st, t))
            })
            .collect();
        match fit.as_slice() {
            [c] => *c,
            _ => id,
        }
    }

    pub fn arg_refs_agree(&self, a: Ty, b: Ty) -> bool {
        fn strip(mut t: Ty) -> Ty {
            while let Ty::Ref(_, i) = t {
                t = *i;
            }
            t
        }
        fn deep(p: &Program, a: Ty, b: Ty, depth: u32) -> bool {
            if depth > 16 {
                return true;
            }
            match (a, b) {
                (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => m == n && deep(p, *x, *y, depth + 1),
                (Ty::Ref(..), _) => false,
                // (a raw pointer's self type is not a reference's: `W<*const i32>` is not `W<&i32>`'s, which match_ty lets
                // through as a coercion)
                (Ty::Ptr(..), _) => false,
                // (and beneath arrays, slices and boxes: `W<[&i32; 1]>` is not `W<[&mut i32; 1]>`)
                (Ty::Array(x, _), Ty::Array(y, _)) | (Ty::Slice(x), Ty::Slice(y)) | (Ty::Box(x), Ty::Box(y)) => deep(p, *x, *y, depth + 1),
                // (and in a function pointer's parameters and result: `W<fn(&i32)>` is not `W<fn(&mut i32)>`)
                (Ty::Fn(f), Ty::Fn(g)) => {
                    f.params.len() == g.params.len()
                        && f.params.iter().zip(&g.params).all(|(&u, &v)| deep(p, u, v, depth + 1))
                        && deep(p, f.ret, g.ret, depth + 1)
                }
                (Ty::Struct(x), Ty::Struct(y)) if x != y => {
                    let (xa, ya) = (&p.structs[x as usize].args, &p.structs[y as usize].args);
                    xa.len() != ya.len() || xa.iter().zip(ya).all(|(&u, &v)| deep(p, u, v, depth + 1))
                }
                _ => true,
            }
        }
        match (strip(a), strip(b)) {
            (Ty::Struct(x), Ty::Struct(y)) if x != y => {
                let (xa, ya) = (&self.structs[x as usize].args, &self.structs[y as usize].args);
                xa.len() != ya.len() || xa.iter().zip(ya).all(|(&u, &v)| deep(self, u, v, 0))
            }
            _ => true,
        }
    }

    /// The variance of the prelude's ADT parameters. Its modeled interior-mutability types are invariant.
    fn prelude_adt_covariant(&self, base: u32, prelude_from: u32) -> Option<bool> {
        self.struct_item.get(base as usize).filter(|&&i| i >= prelude_from)?;
        Some(!matches!(self.structs[base as usize].name.as_str(), "Cell" | "RefCell" | "UnsafeCell" | "Mutex" | "RwLock" | "OnceCell" | "OnceLock" | "AtomicPtr" | "MutexGuard"))
    }

    /// Whether the struct base is the prelude's `Rc` / `Arc` (not a program's own of the name)
    pub fn is_prelude_rc(&self, base: u32) -> bool {
        matches!(self.structs[base as usize].name.as_str(), "Rc" | "Arc") && self.struct_item.get(base as usize).is_some_and(|&i| i >= self.prelude_from)
    }

    /// Whether sid's type has a `deref` method, as `method(sid, "deref").is_some()` without building the key
    pub fn has_deref(&self, sid: u32) -> bool {
        let set = self.deref_types.get_or_init(|| self.index.keys().filter_map(|k| k.strip_suffix("::deref")).map(str::to_string).collect());
        set.contains(self.structs[self.base_of(sid) as usize].name.as_str())
    }

    fn method_name(name: &str) -> &str {
        let tail = name.rsplit("::").next().unwrap_or(name);
        tail.rsplit_once('#').filter(|(_, suffix)| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
            .map_or(tail, |(method, _)| method)
    }

    fn method_name_matches(lowered: &str, written: &str) -> bool {
        let method = Self::method_name(lowered);
        let written = written.strip_prefix("r#").unwrap_or(written);
        if method.strip_prefix("r#").unwrap_or(method) == written {
            return true;
        }
        let bare = method.trim_start_matches("__ref_");
        bare.strip_prefix("r#").unwrap_or(bare) == written
    }

    /// An implementation inherits `track_caller` from the corresponding trait method.
    #[cold]
    fn inherit_trait_caller_locations(&mut self) {
        let tracked: Vec<_> = self.track_caller.iter().filter_map(|&id| {
            let trait_name = self.sigs[id as usize].trait_of.as_deref()?;
            Some((trait_name, Self::method_name(&self.names[id as usize])))
        }).collect();
        if tracked.is_empty() {
            return;
        }
        for (index, sig) in self.sigs.iter().enumerate() {
            let Some(trait_name) = sig.impl_trait.as_deref() else { continue };
            let trait_name = trait_name.split('<').next().unwrap_or(trait_name).trim_end();
            let mut methods = tracked.iter().filter(|(tr, _)| *tr == trait_name);
            let Some((_, first)) = methods.next() else { continue };
            let matches_name = |name: &str| Self::method_name_matches(&self.names[index], name);
            if matches_name(first) || methods.any(|(_, name)| matches_name(name)) {
                self.track_caller.insert(index as u32);
            }
        }
    }

    pub fn method(&self, sid: u32, name: &str) -> Option<u32> {
        self.index
            .get(&format!(
                "{}::{name}",
                self.structs[self.base_of(sid) as usize].name
            ))
            .copied()
    }

    /// The method named name a method call on sid's type finds among its impls: one with `self`. An associated
    /// function without it is no method candidate (rustc's probe): `impl Wire for Vec<T> { fn get(r: &[u8]) -> Self }`
    /// does not hide the inherent `Vec::get(&self, i)` from `v.get(i)` (#207). None when every fn of the name lacks it.
    /// For a receiver of the type by value (self_method_at for one reached through a reference)
    pub fn self_method(&self, sid: u32, name: &str) -> Option<u32> {
        self.self_method_at(sid, name, None)
    }

    /// self_method for a receiver that reaches sid's type last through `wrap`: a `&` (Some(false)) or a `&mut`
    /// (Some(true)), or None by value (also through a Box or a deref)
    pub fn self_method_at(&self, sid: u32, name: &str, wrap: Option<bool>) -> Option<u32> {
        let key = format!("{}::{name}", self.structs[self.base_of(sid) as usize].name);
        let &id = self.index.get(&key)?;
        // (the one fn of the name with `self`: it. With others, their receivers' steps decide below, `Big(1).pow(2u8)`
        // with `impl Big { fn pow(&self, u32) }` beside `impl Pow<u8> for Big { fn pow(self, u8) }` is Pow's (num-bigint))
        // (only among plain receivers, `self` / `&self` / `&mut self`: one of `self: Pin<&mut Self>` beside BufRead's
        // `consume(&mut self)` is for a receiver the steps below do not rank)
        let base = self.base_of(sid);
        let plain = |c: u32| match self.sigs[c as usize].params.first() {
            Some(Ty::Ref(..) | Ty::Param(_)) => true,
            Some(Ty::Struct(s)) => self.base_of(*s) == base,
            _ => false,
        };
        let others = |g: &Vec<u32>| {
            let mut with_self = g.iter().copied().filter(|&c| self.sigs[c as usize].has_self);
            with_self.clone().any(|c| c != id) && with_self.all(plain)
        };
        if self.sigs[id as usize].has_self && self.overloads.get(&key).is_none_or(|g| !others(g)) {
            return Some(id);
        }
        // (one with `self` among the fns of the name in other impls of the type, as rustc's probe picks it: the receiver
        // steps in order, the type as the receiver reaches it, then `&` and `&mut` of it (by value: `self`, `&self`,
        // `&mut self`; through a `&`: `&self`, `self`, `&mut self`; through a `&mut`: `&mut self`, `self`, `&self`), and
        // at one step an inherent method before the traits'. So `S(0).f()` with `impl Take for S { fn f(self) }` beside
        // `impl S { fn f(&self) }` is Take's and `(&s).f()` the inherent one; with `impl Other for S { unsafe fn
        // f(&self) }` instead, `S(0).f()` is the inherent one. One for sid's instance first)
        let group = self.overloads.get(&key)?;
        let rank = |c: u32| -> (u8, bool) {
            let sig = &self.sigs[c as usize];
            let step = match (sig.params.first(), wrap) {
                (Some(Ty::Ref(false, _)), Some(false)) | (Some(Ty::Ref(true, _)), Some(true)) => 0,
                (Some(Ty::Struct(_) | Ty::Param(_)), None) => 0,
                (Some(Ty::Struct(_) | Ty::Param(_)), Some(_)) | (Some(Ty::Ref(false, _)), None) => 1,
                (Some(Ty::Ref(..)), _) => 2,
                _ => 3,
            };
            (step, sig.impl_trait.is_some())
        };
        let t = Ty::Struct(sid);
        let fits = |c: u32| {
            let sig = &self.sigs[c as usize];
            sig.self_ty.is_some_and(|st| self.match_ty(st, t, &mut vec![None; sig.generics.len()]) && self.arg_refs_agree(st, t))
        };
        let with_self = || group.iter().copied().filter(|&c| self.sigs[c as usize].has_self);
        with_self().filter(|&c| fits(c)).min_by_key(|&c| rank(c)).or_else(|| with_self().min_by_key(|&c| rank(c)))
    }

    /// self_method resolved for a receiver of sid's own instance: of inherent methods of the name in impls for other
    /// instances (`impl Target<u8> { fn edit(&self) }`, `impl Target<u16> { fn edit(&mut self) }`), the one for sid's
    /// (inherent_overload_for), for what reads how the call takes its receiver
    pub fn self_method_of(&self, sid: u32, name: &str) -> Option<u32> {
        self.self_method(sid, name).map(|id| self.inherent_overload_for(id, Ty::Struct(sid)))
    }

    /// The size and alignment of t when its layout is final, for a constant's `size_of::<T>()`, which may be
    /// evaluated while the definitions are still being laid out (an array length in a field): a primitive or a
    /// pointer; a struct or enum the build has laid out; an instance of a laid-out definition whose arguments are known,
    /// laid out again from them (one made before an argument was laid out holds that argument's blank layout until
    /// relayout_instances); an array of a known element. None for anything else (a type parameter, a placeholder)
    pub fn known_size_align(&self, t: Ty, depth: u32) -> Option<(u32, u32)> {
        if depth > 16 {
            return None;
        }
        match t {
            Ty::Struct(id) => {
                let s = &self.structs[id as usize];
                if s.placeholder.is_some() || s.symbolic {
                    return None;
                }
                match s.base {
                    None => (s.laid && s.generics.is_empty()).then_some((s.size, s.align)),
                    Some(b) => {
                        if !self.structs[b as usize].laid {
                            return None;
                        }
                        for &a in &s.args {
                            self.known_size_align(a, depth + 1)?;
                        }
                        let d = self.instantiate_inner(b, s.args.clone()).ok()?;
                        Some((d.size, d.align))
                    }
                }
            }
            Ty::Array(e, n) => {
                let (sz, al) = self.known_size_align(*e, depth + 1)?;
                Some((sz.checked_mul(n)?, al))
            }
            Ty::Param(_) | Ty::Dyn(_) | Ty::Str | Ty::Slice(_) => None,
            t => Some(self.size_align(t)),
        }
    }

    /// The types a constant expression takes the size or alignment of (`size_of::<Pair>()`), also through the
    /// constants it names (semver's `[u8; TAIL_BYTES]`, TAIL_BYTES from `size_of::<NonNull<u8>>()`): an array length
    /// in a field, whose struct lays them out first
    fn size_of_deps(&self, text: &str, depth: u32, out: &mut Vec<TySyn>) {
        use crate::parse::{Expr, GArg};
        if depth > 8 || !(text.contains("_of") || text.bytes().any(|c| c.is_ascii_uppercase())) {
            return;
        }
        let Ok(e) = crate::parse::parse_expr(text) else { return };
        let mut stack = vec![&e];
        let mut consts: Vec<u32> = vec![];
        while let Some(e) = stack.pop() {
            match e {
                Expr::Call(f, args) => {
                    if let Expr::Path(None, p) = &**f {
                        if let Some(seg) = p.segs.last().filter(|s| matches!(s.name.as_str(), "size_of" | "align_of")) {
                            if let Some(GArg::Ty(t)) = seg.args.first() {
                                out.extend(crate::ast_types::tysyn(t, None).ok());
                            }
                        }
                    }
                    stack.push(f);
                    stack.extend(args.iter());
                }
                Expr::Path(None, p) => {
                    let name = p.segs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("::");
                    consts.extend(self.const_index.get(name.as_str()).copied());
                }
                Expr::Unary(_, x, _) | Expr::Paren(x) | Expr::Cast(x, _) | Expr::Ref(_, x) => stack.push(x),
                Expr::Binary(_, a, b, _) => {
                    stack.push(a);
                    stack.push(b);
                }
                Expr::MethodCall(r, _, _, args, _) => {
                    stack.push(r);
                    stack.extend(args.iter());
                }
                Expr::If(c, _, els) => {
                    stack.push(c);
                    stack.extend(els.iter().map(|x| &**x));
                }
                _ => {}
            }
        }
        for ci in consts {
            let text = self.consts[ci as usize].expr.clone();
            self.size_of_deps(&text, depth + 1, out);
        }
    }

    pub fn size_align(&self, t: Ty) -> (u32, u32) {
        match t {
            Ty::Struct(id) => {
                let s = &self.structs[id as usize];
                (s.size, s.align)
            }
            Ty::Array(e, n) => {
                // (the provisional length of a const generic (CONST_LEN_BASE + i) is large, so wrap around: it is never used)
                let (s, a) = self.size_align(*e);
                (s.wrapping_mul(n), a)
            }
            t if t.is_fat() => (16, 8),
            // (an unsized tail has size 0 and the element's alignment: the tail of `S<[T]>` sits where `S<[T; N]>`'s does)
            Ty::Slice(e) => (0, self.size_align(*e).1),
            Ty::Unit | Ty::Never | Ty::Str | Ty::Dyn(_) | Ty::Param(_) | Ty::ConstArg(_) => (0, 1),
            t => (t.bits() / 8, t.bits() / 8),
        }
    }

    /// The inclusive ranges that implement ExactSizeIterator in the prelude.
    pub fn exact_inclusive_range_elem(&self, sid: u32) -> Option<Ty> {
        let base = self.base_of(sid) as usize;
        if zust_syntax::prelude::unrenamed(&self.structs[base].name) != "RangeInclusive"
            || !self.struct_item.get(base).is_some_and(|&index| index >= self.prelude_from)
        {
            return None;
        }
        match self.structs[sid as usize].args.as_slice() {
            [ty @ (Ty::U8 | Ty::I8 | Ty::U16 | Ty::I16)] => Some(*ty),
            _ => None,
        }
    }

    pub fn field(&self, sid: u32, name: &str) -> Option<(Ty, u32)> {
        self.structs[sid as usize]
            .fields
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|&(_, t, o)| (t, o))
    }

    /// The type name for error messages
    /// A `dyn` type's text with its marks (dyn_canon) as the program writes them: a struct's by its name, and (params)
    /// a type parameter's by the parameter's name
    fn dyn_shown(&self, s: &str, params: bool) -> String {
        if !s.contains(PMARK) && !s.contains(SMARK) {
            return s.to_string();
        }
        crate::parse::rewrite_tokens(s, &mut |k, toks| {
            let w = &toks[k].text;
            if let Some(id) = dyn_struct_mark(w).filter(|&id| (id as usize) < self.structs.len()) {
                return Some(self.tn(Ty::Struct(id)));
            }
            Some(dyn_param_mark(w).filter(|_| params)?.1.to_string())
        })
        .unwrap_or_else(|| s.to_string())
    }

    pub fn tn(&self, t: Ty) -> String {
        match t {
            Ty::Ref(false, i) => format!("&{}", self.tn(*i)),
            Ty::Ref(true, i) => format!("&mut {}", self.tn(*i)),
            Ty::Struct(id) => self.structs[id as usize].name.clone(),
            Ty::Unit => "()".into(),
            Ty::Never => "!".into(),
            Ty::Vec(128) => "v128".into(),
            Ty::Vec(b) => format!("__m{b}"),
            // (a hole of an annotation (`Foo<_>`), as written)
            Ty::Param(HOLE) => "_".into(),
            Ty::Param(i) => format!("T{i}"),
            Ty::Ptr(false, i) => format!("*const {}", self.tn(*i)),
            Ty::Ptr(true, i) => format!("*mut {}", self.tn(*i)),
            Ty::Array(i, n) => format!("[{}; {n}]", self.tn(*i)),
            Ty::ConstArg(n) => n.to_string(),
            Ty::Slice(i) => format!("[{}]", self.tn(*i)),
            Ty::Str => "str".into(),
            Ty::Dyn(s) => format!("dyn {}", self.dyn_shown(s, true).replace(" (", "(").replace("( ", "(").replace(" )", ")")),
            Ty::Box(i) => format!("Box<{}>", self.tn(*i)),
            Ty::Assoc(a) => format!("<{}>::{}", self.tn(a.base), crate::ast_types::split_trait_assoc(&a.name).0),
            Ty::Fn(f) => {
                let ps: Vec<String> = f.params.iter().map(|&p| self.tn(p)).collect();
                match f.ret {
                    Ty::Unit => format!("fn({})", ps.join(", ")),
                    r => format!("fn({}) -> {}", ps.join(", "), self.tn(r)),
                }
            }
            t => format!("{t:?}").to_lowercase(),
        }
    }

    /// The payload of `TypeId::of::<T>()`, based on the type's structural identity.
    pub fn type_id_bits(&self, t: Ty) -> u64 {
        let mut structural = KeyHasher::new();
        self.hash_ty(t, &mut structural);
        let mut bits = 0xcbf2_9ce4_8422_2325_u64;
        for byte in format!("{:032x}", structural.finish()).bytes() {
            bits = (bits ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        bits
    }

    /// For cache keys: hashes a type (a struct by its deep hash)
    pub fn hash_ty(&self, t: Ty, h: &mut KeyHasher) {
        match t {
            Ty::Ref(m, i) => {
                h.add(&(100u8, m));
                self.hash_ty(*i, h);
            }
            Ty::Struct(id) => {
                let sd = &self.structs[id as usize];
                match sd.base {
                    // An instance: the base definition's deep hash + the type arguments
                    // (one item has several closure structs, so the name goes in too)
                    Some(b) => {
                        let cached = self.inst_keys.lock().unwrap().get(&id).copied();
                        let k = match cached {
                            Some(k) => k,
                            None => {
                                let mut hi = KeyHasher::new();
                                hi.add(&(103u8, self.structs[b as usize].deep, sd.args.len()));
                                if self.closure_of_struct.contains_key(&b) {
                                    hi.add(&self.structs[b as usize].name);
                                }
                                for &a in &sd.args {
                                    self.hash_ty(a, &mut hi);
                                }
                                let k = hi.finish();
                                self.inst_keys.lock().unwrap().insert(id, k);
                                k
                            }
                        };
                        h.add(&(103u8, k));
                    }
                    None => h.add(&(101u8, sd.deep)),
                }
            }
            Ty::Param(i) => h.add(&(102u8, i)),
            Ty::Ptr(m, i) => {
                h.add(&(104u8, m));
                self.hash_ty(*i, h);
            }
            Ty::Array(i, n) => {
                h.add(&(105u8, n));
                self.hash_ty(*i, h);
            }
            Ty::Slice(i) => {
                h.add(&106u8);
                self.hash_ty(*i, h);
            }
            Ty::Str => h.add(&107u8),
            // The vtable order (the trait's method order) is embedded in the code too
            Ty::Dyn(s) => {
                h.add(&(108u8, s));
                if let Some((tr, _)) = s.split_once('<') && let Some(defaults) = self.trait_object_defaults.get(tr.trim()) {
                    h.add(defaults);
                }
                // (the trait's methods: of `Tr` for a `dyn Tr + Send`)
                for &f in self.traits.get(crate::types::dyn_autos(s).0).map(|v| &v[..]).unwrap_or(&[]) {
                    h.add(&self.names[f as usize]);
                }
            }
            Ty::Box(i) => {
                h.add(&110u8);
                self.hash_ty(*i, h);
            }
            Ty::Assoc(a) => {
                h.add(&(111u8, a.name.as_str()));
                self.hash_ty(a.base, h);
            }
            Ty::Fn(f) => {
                h.add(&(109u8, f.params.len()));
                for &p in f.params.iter().chain([&f.ret]) {
                    self.hash_ty(p, h);
                }
            }
            Ty::Vec(b) => h.add(&(112u8, b)),
            Ty::ConstArg(n) => match u64::try_from(*n) {
                Ok(n) => h.add(&(113u8, n)),
                Err(_) => h.add(&(114u8, *n)),
            },
            t => h.add(&ty_code(t)),
        }
    }

    pub fn hash_sig(&self, id: u32, h: &mut KeyHasher) {
        let s = &self.sigs[id as usize];
        h.add(self.names[id as usize].as_str());
        h.add(&(
            s.symbol.as_str(),
            s.is_extern,
            s.extern_rust,
            s.is_main,
            s.has_self,
            s.params.len(),
        ));
        // (a C variadic fn takes more arguments than it names: a call's arity check depends on it)
        if s.variadic {
            h.add(&("variadic", true));
        }
        // Fields empty for most fns go in only when non-empty (a no-op build hashes every fn)
        if !s.generics.is_empty() || s.trait_of.is_some() || !s.has_body || s.impl_trait.is_some() {
            h.add(&(&s.generics, &s.trait_of, s.has_body, &s.impl_trait));
        }
        // (which parameters must be sized, which may not: a call's E0277 depends on them)
        if let Some(v) = self.fn_sized_gens.get(&id) {
            h.add(&("sized", v));
        }
        if let Some(v) = self.fn_unsized_gens.get(&id) {
            h.add(&("unsized", v));
        }
        if let Some(v) = self.fn_maybe_unsized.get(&id) {
            h.add(&("maybe_unsized", v));
        }
        if let Some(t) = s.self_ty {
            self.hash_ty(t, h);
        }
        for &p in &s.params {
            self.hash_ty(p, h);
        }
        self.hash_ty(s.ret, h);
        // (what the borrow and region checkers read of the signature: a caller is checked again when it changes)
        // (most fns return no reference: ret_from is "known, none", not hashed)
        if s.ret_from != 1 << 63 {
            h.add(&s.ret_from);
        }
        if let Some(r) = &s.regions {
            h.add(&**r);
        }
        // (an `impl Trait` result that captures no lifetime of the caller's: a call's result regions are 'static,
        // rg_call)
        if let Some(st) = self.opaque_static.get(&id) {
            h.add(&("opaque_static", st));
        }
    }

    /// The next fn (names.len()) into the group of the last segment `last` (by_last, ref_groups)
    fn add_to_group(&mut self, last: String) {
        let id = self.names.len() as u32;
        let groups = &mut self.ref_groups;
        let g = *self.by_last.entry(last).or_insert_with(|| {
            groups.push(vec![]);
            groups.len() as u32 - 1
        });
        let v = &mut self.ref_groups[g as usize];
        if v.last() != Some(&id) {
            v.push(id);
        }
    }

    /// The fns whose last name segment is `last` (`len` → `A::len`, `B::len`), ascending
    pub fn fns_named(&self, last: &str) -> Option<&[u32]> {
        self.by_last.get(last).map(|&g| self.ref_groups[g as usize].as_slice())
    }

    /// The set of names refs looks up (names in any table). Most identifiers (variables, keywords) need one lookup
    /// A fingerprint of what refs_in reads of the program: the names of its fns (with their groups), structs / enums,
    /// consts and aliases, and what each leads to. Two programs of one fingerprint give an item the same refs. Each
    /// entry is hashed on its own and the hashes are added, so no map's order matters
    pub fn ref_tables_fp(&self) -> Key {
        fn sum<'a, K: std::hash::Hash + ?Sized + 'a, V: std::hash::Hash + 'a>(tag: u8, it: impl Iterator<Item = (&'a K, &'a V)>) -> Key {
            let (mut s, mut n): (Key, u64) = (0, 0);
            for (k, v) in it {
                let mut h = KeyHasher::new();
                h.add(&tag);
                h.add(k);
                h.add(v);
                s = s.wrapping_add(h.finish());
                n += 1;
            }
            let mut h = KeyHasher::new();
            h.add(&tag);
            h.add(&n);
            h.add(&s);
            h.finish()
        }
        let mut h = KeyHasher::new();
        h.add(&sum(0, self.by_last.iter()));
        h.add(&sum(1, self.struct_index.iter()));
        h.add(&sum(2, self.const_index.iter()));
        h.add(&sum(3, self.const_by_last.iter()));
        h.add(&sum(4, self.aliases.iter()));
        h.finish()
    }

    pub fn ref_names(&self) -> FxSet<&str> {
        let mut s: FxSet<&str> = FxSet::default();
        s.extend(self.by_last.keys().map(|k| k.as_str()));
        s.extend(self.struct_index.keys().map(|k| k.as_str()));
        s.extend(self.const_index.keys().map(|k| k.as_str()));
        s.extend(self.const_by_last.keys().map(|k| k.as_str()));
        // (`A::V` through `type A = E;`: the alias leads to E)
        s.extend(self.aliases.keys().map(|k| k.as_str()));
        s.insert("for");
        s
    }

    /// The names in the item that name fns (their groups, ref_groups: sorted), and the structs / enums and the consts
    /// / statics it names. An over-approximation that ignores shadowing by local variables, which errs on the safe
    /// side for both cache keys and reachability. Scans the identifiers only once.
    /// names: ref_names (when given, identifiers not in it are skipped)
    pub fn refs_in(&self, src: &str, it: &SrcItem, names: Option<&FxSet<&str>>) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
        let mut fns = vec![];
        let mut sts = vec![];
        let mut cs = vec![];
        let has_consts = !self.const_index.is_empty();
        let has_assoc = !self.const_by_last.is_empty();
        for &(a, b) in &it.idents {
            let s = &src[a as usize..b as usize];
            if names.is_some_and(|n| !n.contains(s)) {
                continue;
            }
            // `for` calls next on an iterator without writing the name
            let s = if s == "for" { "next" } else { s };
            let mut hit = false;
            if let Some(&g) = self.by_last.get(s) {
                fns.push(g);
                hit = true;
            }
            if let Some(&i) = self.struct_index.get(s) {
                sts.push(i);
                hit = true;
            }
            if has_consts {
                if let Some(&i) = self.const_index.get(s) {
                    cs.push(i);
                    hit = true;
                }
                if has_assoc {
                    if let Some(ids) = self.const_by_last.get(s) {
                        cs.extend_from_slice(ids);
                        hit = true;
                    }
                }
            }
            // (a name no table has: an alias, whose structs / enums a fn using `A::V` depends on, so a change to `E`
            // reaches it)
            if !hit {
                if let Some((_, syn)) = self.aliases.get(s) {
                    alias_structs(syn, &self.struct_index, &mut sts);
                }
            }
        }
        for v in [&mut fns, &mut sts, &mut cs] {
            v.sort_unstable();
            v.dedup();
        }
        (fns, sts, cs)
    }

    /// The fn IDs reachable from main (refs: each fn's groups (ref_groups)).
    /// Unreachable fns are not parsed, type-checked or compiled (relax/blaze's demand-driven approach, done AOT).
    pub fn reachable(&self, refs: &[Vec<u32>]) -> Vec<bool> {
        let groups = &self.ref_groups;
        let mut seen = vec![false; self.names.len()];
        // (a group's fns are pushed once: each name is followed once, however many fns name it)
        let mut gseen = vec![false; groups.len()];
        // Roots: main, exported fns, the panic handler (a panic can happen anywhere)
        let mut stack: Vec<u32> = self.index.get("main").copied().into_iter().collect();
        stack.extend(self.index.get(TEST_ENTRY).copied());
        stack.extend((0..self.names.len() as u32).filter(|&i| self.sigs[i as usize].export));
        stack.extend(self.panic_handler);
        // The allocator `Box::new` calls and the free drop calls (the prelude has them only when Box / Drop are used)
        stack.extend(self.index.get(crate::prelude::BOX_ALLOC).copied());
        stack.extend(self.index.get(crate::prelude::BOX_FREE).copied());
        // `vec![..]` / `"..".to_string()` use Vec's realloc / String::from without writing their names
        stack.extend(self.index.get("__exr_realloc").copied());
        stack.extend(self.index.get("String::from").copied());
        // (`process::exit` is called without its name: a root when present; the summaries leave it out when unused)
        stack.extend(self.index.get("__core_process_exit").copied());
        stack.extend(self.index.get("__core_process_abort").copied());
        // (`fs::read_to_string` / `env::args` and the like are looked up by path, so names do not reach them)
        for n in [
            "__exr_fs_read", "__exr_fs_read_to_string", "__exr_fs_write", "__exr_env_args", "__exr_env_var", "__exr_env_set_var", "__exr_env_remove_var",
            "__exr_env_var_os", "__exr_env_split_paths", "__exr_fs_remove_file", "__exr_fs_rename", "__exr_path_new", "__exr_path_is_separator", "__exr_ptr_eq",
            "__core_ptr_swap",
        ] {
            stack.extend(self.index.get(n).copied());
        }
        // Fns called from const expressions (`const N: u32 = sq(4);`: a const is expanded as an expression where used)
        for c in &self.consts {
            if c.expr.contains('(') {
                // A parenthesis inside a string literal does not introduce a call.
                for (kind, start, end) in crate::lexer::tokenize(c.expr.as_bytes()) {
                    if kind == 0 { stack.extend(self.index.get(&c.expr[start..end]).copied()); }
                }
            }
        }

        // `impl Drop`'s drop is called from drop glue, and method `eq` from `==` (without writing their names)
        stack.extend((0..self.names.len() as u32).filter(|&i| {
            let s = &self.sigs[i as usize];
            // (codegen also calls the formatting parts and Display / Debug impls without writing their names)
            matches!(s.impl_trait.as_deref(), Some("Drop"))
                || (s.has_self && self.names[i as usize].ends_with("::eq"))
                // (for `write!(w, ..)` codegen calls w.write_str(..))
                || (s.has_self && self.names[i as usize].ends_with("::write_str"))
                // (codegen calls the prelude's externs such as libm without their names: only declarations, so no extra code)
                || (s.is_extern && self.names[i as usize].starts_with("__exr_"))
                // (codegen turns the operator `a + b` into `a.add(b)`)
                || (s.has_self
                    && matches!(
                        s.impl_trait.as_deref(),
                        Some(
                            "Add" | "Sub" | "Mul" | "Div" | "Rem" | "Neg" | "Not" | "BitAnd" | "BitOr" | "BitXor"
                                | "Shl" | "Shr" | "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign"
                                | "RemAssign" | "BitAndAssign" | "BitOrAssign" | "BitXorAssign" | "ShlAssign"
                                | "ShrAssign" | "Index" | "IndexMut" | "IntoIterator" | "Deref" | "DerefMut"
                        )
                    ))
                // (`<` and sort call partial_cmp / cmp from the comparison glue)
                || (s.has_self
                    && matches!(s.impl_trait.as_deref(), Some("PartialOrd" | "Ord"))
                    && (self.names[i as usize].ends_with("::cmp")
                        || self.names[i as usize].ends_with("::partial_cmp")))
                || self.names[i as usize] == "String::new"
        }));
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut seen[i as usize], true) {
                continue;
            }
            for &g in &refs[i as usize] {
                if !std::mem::replace(&mut gseen[g as usize], true) {
                    stack.extend(groups[g as usize].iter().copied());
                }
            }
        }
        seen
    }
}

/// A decimal float literal and its explicit suffix, through parentheses and unary negation.
fn float_literal(mut expr: &crate::parse::Expr) -> Option<(String, Option<Ty>)> {
    use crate::parse::Expr;
    let mut negative = false;
    while let Expr::Unary(op, inner, _) = strip_parens(expr) {
        if op != "-" {
            return None;
        }
        negative = !negative;
        expr = inner;
    }
    let Expr::Lit(text, _) = strip_parens(expr) else { return None };
    if !text.as_bytes().first().is_some_and(u8::is_ascii_digit)
        || text.starts_with("0x") || text.starts_with("0b") || text.starts_with("0o")
    {
        return None;
    }
    let (digits, suffix) = if let Some(s) = text.strip_suffix("f32") {
        (s, Some(Ty::F32))
    } else if let Some(s) = text.strip_suffix("f64") {
        (s, Some(Ty::F64))
    } else if text.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '_').starts_with(['.', 'e', 'E']) {
        (text.as_str(), None)
    } else {
        return None;
    };
    let mut result = String::with_capacity(digits.len() + usize::from(negative));
    if negative {
        result.push('-');
    }
    result.extend(digits.chars().filter(|&ch| ch != '_'));
    Some((result, suffix))
}

/// Integer, bool, char and byte literals (`0x1F_u8` / `true` / `'a'` / `b'a'`)
pub fn lit_int(t: &str) -> Option<i128> {
    if t == "true" {
        return Some(1);
    }
    if t == "false" {
        return Some(0);
    }
    if t.starts_with('\'') || t.starts_with("b'") {
        let s = t.trim_start_matches('b');
        let inner = &s[1..s.len() - 1];
        return char_lit(inner).map(|c| c as i128);
    }
    if !t.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let s: String = t.chars().filter(|&c| c != '_').collect();
    let (radix, body) = if let Some(h) = s.strip_prefix("0x") {
        (16, h)
    } else if let Some(b) = s.strip_prefix("0b") {
        (2, b)
    } else if let Some(o) = s.strip_prefix("0o") {
        (8, o)
    } else {
        (10, s.as_str())
    };
    let digits: String = body.chars().take_while(|c| c.is_digit(radix)).collect();
    if digits.len() != body.len() && body[digits.len()..].starts_with(|c: char| c == '.' || c == 'e' || c == 'E') && radix == 10 {
        return None;
    }
    if digits.is_empty() {
        return None;
    }
    let mut v: u128 = 0;
    for c in digits.chars() {
        v = v.checked_mul(radix as u128)?.checked_add(c.to_digit(radix)? as u128)?;
    }
    Some(v as i128)
}

pub fn char_lit(s: &str) -> Option<char> {
    let mut cs = s.chars();
    let c = cs.next()?;
    if c != '\\' {
        return Some(c);
    }
    Some(match cs.next()? {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        '\\' => '\\',
        '\'' => '\'',
        '"' => '"',
        'x' => {
            let h: String = cs.take(2).collect();
            u8::from_str_radix(&h, 16).ok()? as char
        }
        'u' => {
            let h: String = cs.filter(|c| c.is_ascii_hexdigit()).collect();
            char::from_u32(u32::from_str_radix(&h, 16).ok()?)?
        }
        _ => return None,
    })
}

/// Compare impl headers with the resolved const and collection arguments that method dispatch uses.
fn normalize_impl_header(p: &Program, ty: &mut TySyn, generics: &[String]) {
    match ty {
        TySyn::App(_, args) => {
            for arg in args {
                normalize_impl_header(p, arg, generics);
            }
        }
        TySyn::Tuple(args) | TySyn::FnPtr(args) => {
            for arg in args {
                normalize_impl_header(p, arg, generics);
            }
        }
        TySyn::Ref(_, inner) | TySyn::Ptr(_, inner) | TySyn::Array(inner, _) | TySyn::Slice(inner) | TySyn::Assoc(inner, _) => {
            normalize_impl_header(p, inner, generics);
        }
        TySyn::ConstExpr(text) if !generics.contains(text) => {
            if let Ok(n) = p.const_argument_value(text) {
                *ty = match Ty::const_argument(n) {
                    Ty::Array(Ty::Unit, length) => TySyn::Array(Box::new(TySyn::Prim(Ty::Unit)), ArrLen::Lit(u64::from(length))),
                    argument => TySyn::Prim(argument),
                };
            }
        }
        _ => {}
    }
}

/// The syntactic unifier marks parameters exempt from the implicit Sized bound.
fn impl_unification_generics(summary: &Summary) -> Vec<String> {
    summary.impl_generics.iter().map(|(name, _)| {
        if summary.adt_unsized.contains(name) { format!("?{name}") } else { name.clone() }
    }).collect()
}

/// The impl of header sm overlaps an earlier impl of trait tr for sn: their self types and trait arguments unify
/// (`impl<T> Tr for (T, T)` and `impl Tr for (usize, isize)` do not; nor `impl Tr<u8> for S` and `impl Tr<u16> for S`)
fn impl_overlaps<'a>(p: &Program, seen: &mut FxMap<(&'a str, &'a str), Vec<usize>>, sums: &[Summary], user: usize, ii: usize, sn: &'a str, tr: &'a str, dup: bool) -> bool {
    let list = seen.entry((sn, tr)).or_default();
    // (only compared when the type already implements the trait: most impls are the first of their pair)
    let key = |sm: &Summary| {
        let mut v = vec![sm.impl_self_ty.clone().unwrap_or(TySyn::Named(sn.to_string()))];
        v.extend(sm.impl_trait_args.iter().cloned());
        let gs = impl_unification_generics(sm);
        let mut header = TySyn::Tuple(v);
        normalize_impl_header(p, &mut header, &gs);
        (header, gs)
    };
    let r = dup && {
        let (t, gs) = key(&sums[ii]);
        list.iter().any(|&k| {
            let (u, g) = key(&sums[k]);
            if crate::types::fn_quals_differ(&sums[ii], &sums[k]) {
                return false;
            }
            let mut sub = vec![];
            // (not when a parameter meets a type its bound cannot hold for: `impl<T: Into<J>, E> Tr for Result<T, E>`
            // beside `impl<E> Tr for Result<(), E>`, with no `impl From<()> for J`)
            syn_unify(&u, &g, &t, &gs, &mut sub)
                && !sub.iter().any(|((side, n), (s2, c))| {
                    let vars = if *s2 { &gs } else { &g };
                    let concrete = !matches!(c, TySyn::Named(m) if vars.iter().any(|x| x.strip_prefix('?').unwrap_or(x) == m));
                    let sm = if *side { &sums[ii] } else { &sums[k] };
                    concrete && sm.impl_generics.iter().find(|x| x.0 == *n).is_some_and(|x| x.1.iter().any(|b| bound_unmet_at(b, c, sums, user, 0, vars)))
                })
        })
    };
    list.push(ii);
    r
}

/// The bound b cannot hold for the type c (one with no parameters of the impls'): b is `Into<X>` of a type X the
/// program defines with no `impl From<c> for X` (nor an `Into<X>` that could be c's), or a trait the program
/// declares with no impl that could be c's. Only for c `()`, a number, a tuple or a named type
fn bound_unmet_syn(b: &str, c: &TySyn, sums: &[Summary], user: usize) -> bool {
    bound_unmet_at(b, c, sums, user, 0, &[])
}

/// bound_unmet_syn, d impls deep: an impl of the bound's trait for a parameter, `impl<T: CustomToken> Token for T`
/// (syn), is one for c only when its own bounds can hold for c
fn bound_unmet_at(b: &str, c: &TySyn, sums: &[Summary], user: usize, d: u32, vars: &[String]) -> bool {
    // (a type alias is the type it names, `impl Tr for W<Alias>` with `type Alias = S;`: S's impls decide. A generic
    // one, or a chain that does not end, decides nothing)
    let mut c = c;
    for _ in 0..16 {
        let TySyn::Named(n) = c else { break };
        match sums.iter().flat_map(|s| s.aliases.iter()).find(|a| a.0 == *n) {
            Some((_, g, t)) if g.is_empty() => c = t,
            Some(_) => return false,
            None => break,
        }
    }
    if matches!(c, TySyn::Named(n) if sums.iter().flat_map(|s| s.aliases.iter()).any(|a| a.0 == *n)) {
        return false;
    }
    // (a closure bound, `F: FnMut(&mut I) -> Result<O, E>`: closures, fns, and references to and boxes of them meet
    // it. Not a number, a tuple, a struct or enum of the program's, nor a `Box<dyn Tr>` of a trait of the program's
    // with no supertrait: winnow's `impl Parser for Box<dyn Parser + '_>` beside `impl<F: FnMut(..)> Parser for F`)
    if is_closure_bound(b) {
        return never_a_closure(c, sums, user.min(sums.len()), vars);
    }
    // (or an instance, `Box<Pat>`, which impls of the trait for its type with parameters may be for, or a fn pointer
    // type: zerocopy's `impl<T: Immutable> Immutable for Option<T>` beside `.. for Option<fn() -> M>`)
    if !matches!(c, TySyn::Prim(_) | TySyn::Tuple(_) | TySyn::Named(_) | TySyn::App(..) | TySyn::FnPtr(_)) {
        return false;
    }
    let user = user.min(sums.len());
    let applies = |s: &Summary, st: &TySyn| {
        let gs = impl_unification_generics(s);
        let mut sub = vec![];
        syn_unify(st, &gs, c, &[], &mut sub)
            && (d >= 3
                || !sub.iter().any(|((side, n), (_, t))| {
                    !*side && s.impl_generics.iter().find(|g| g.0 == *n).is_some_and(|g| g.1.iter().any(|b2| bound_unmet_at(b2, t, sums, user, d + 1, vars)))
                }))
    };
    // (the bound as written, `Into < JsValue >`)
    let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
    let b = b.as_str();
    if let Some(x) = b.strip_prefix("Into<").and_then(|r| r.strip_suffix('>')).map(str::trim) {
        let local = sums[..user].iter().any(|s| s.structs.iter().any(|d| d.0 == x) || s.enums.iter().any(|d| d.0 == x));
        if !local || matches!(c, TySyn::Named(n) if n == x) {
            return false;
        }
        return !sums.iter().any(|s| match s.impl_trait.as_deref() {
            Some("From") => s.impl_self.as_deref() == Some(x) && s.impl_trait_args.first().is_none_or(|a| applies(s, a)),
            Some("Into") => s.impl_self_ty.as_ref().is_none_or(|st| applies(s, st)),
            _ => false,
        });
    }
    if b.chars().all(|ch| ch.is_alphanumeric() || ch == '_') && sums[..user].iter().any(|s| s.trait_decl.as_deref() == Some(b)) {
        return !sums.iter().any(|s| s.impl_trait.as_deref() == Some(b) && s.impl_self_ty.as_ref().is_none_or(|st| applies(s, st)));
    }
    // (std's Error, by the names a crate gives it (`use std::error::Error as StdError;`), for a type of the program's
    // with no impl of it: anyhow's `impl<C, E: StdError> StdError for ContextError<C, E>` beside `impl<C> StdError for
    // ContextError<C, Error>`, its own Error implementing none (#254). Only a struct or enum the program defines, which
    // no std blanket impl reaches)
    let std_error = matches!(b, "Error" | "StdError") || b.ends_with("::Error") && b.rsplit("::").nth(1) == Some("error");
    if std_error && !sums[..user].iter().any(|s| s.trait_decl.as_deref() == Some(b.rsplit("::").next().unwrap_or(b))) {
        let TySyn::Named(n) = c else { return false };
        let local = sums[..user].iter().any(|s| s.structs.iter().any(|d| d.0 == *n) || s.enums.iter().any(|d| d.0 == *n));
        return local
            && !sums.iter().any(|s| {
                matches!(s.impl_trait.as_deref(), Some("Error" | "StdError")) && s.impl_self_ty.as_ref().is_none_or(|st| applies(s, st))
            });
    }
    false
}

/// A bound written `Fn(..)`, `FnMut(..)` or `FnOnce(..)`
fn is_closure_bound(b: &str) -> bool {
    // (as the summary writes it, its tokens apart: `FnMut (& mut I) -> Result < O , E >`)
    let b = b.trim_start();
    ["Fn", "FnMut", "FnOnce"].iter().any(|f| b.strip_prefix(f).is_some_and(|r| r.trim_start().starts_with('(')))
}

/// c can meet no `Fn` / `FnMut` / `FnOnce` bound (bound_unmet_at): no closure, fn, reference or pointer, and a `Box`
/// only of such a type or of a trait object of the program's trait that has no supertrait. Nothing is said when the
/// program implements the Fn traits itself (`#![feature(fn_traits)]`)
fn never_a_closure(mut c: &TySyn, sums: &[Summary], user: usize, vars: &[String]) -> bool {
    if sums.iter().any(|s| matches!(s.impl_trait.as_deref(), Some("Fn" | "FnMut" | "FnOnce"))) {
        return false;
    }
    let local = |n: &str| sums[..user].iter().any(|s| s.structs.iter().any(|d| d.0 == n) || s.enums.iter().any(|d| d.0 == n));
    while let TySyn::App(n, args) = c {
        if n != "Box" || local(n) {
            break;
        }
        let [inner] = args.as_slice() else { return false };
        c = inner;
    }
    match c {
        TySyn::Prim(_) | TySyn::Tuple(_) | TySyn::Str | TySyn::Slice(_) | TySyn::Array(..) => true,
        TySyn::Named(n) => !vars.iter().any(|param| param.strip_prefix('?').unwrap_or(param) == n) && local(n),
        TySyn::App(n, _) => local(n),
        TySyn::Dyn(bounds) => {
            let name = bounds.trim_start().split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).next().unwrap_or("");
            let mut decls = sums[..user].iter().filter(|s| s.trait_decl.as_deref() == Some(name));
            let no_supers = |s: &Summary| s.trait_generics.iter().all(|g| g.0 != "#supers" || g.1.is_empty());
            !name.is_empty() && decls.next().is_some_and(no_supers) && decls.next().is_none()
        }
        _ => false,
    }
}

/// The self types of two impls can be the same type: a and b unify, with the names in ga / gb (the impls' parameters)
/// as variables (bound in `sub`, keyed by side)
fn syn_unify(a: &TySyn, ga: &[String], b: &TySyn, gb: &[String], sub: &mut Vec<((bool, String), (bool, TySyn))>) -> bool {
    fn param<'a>(t: &'a TySyn, gs: &[String]) -> Option<&'a str> {
        match t {
            TySyn::Named(n) | TySyn::ConstExpr(n) if gs.iter().any(|x| x.strip_prefix('?').unwrap_or(x) == n) => Some(n),
            _ => None,
        }
    }
    fn unsized_type(t: &TySyn) -> bool {
        matches!(t, TySyn::Slice(_) | TySyn::Str | TySyn::Dyn(_))
            || matches!(t, TySyn::Named(m) if matches!(m.rsplit("::").next().unwrap_or(m), "Path" | "OsStr" | "CStr"))
    }
    fn go(a: &TySyn, sa: bool, b: &TySyn, sb: bool, g: [&[String]; 2], sub: &mut Vec<((bool, String), (bool, TySyn))>, d: u32) -> bool {
        if d > 32 {
            return true;
        }
        let var = |t: &TySyn, s: bool| param(t, g[s as usize]).map(str::to_owned);
        if let Some(n) = var(a, sa) {
            let sized = !g[sa as usize].iter().any(|x| x.strip_prefix('?') == Some(n.as_str()));
            // (and std's unsized types, `impl<T> AsMut<T>` beside `impl AsMut<::std::path::Path>`: `Path`, `OsStr`,
            // `CStr`, by their last segment)
            // (not the other impl's own parameter of the name, `impl<Path> Pick<Path> for S`)
            if sized && unsized_type(b) && param(b, g[sb as usize]).is_none() {
                return false;
            }
            if let Some((_, (s2, t2))) = sub.iter().find(|x| x.0 == (sa, n.clone())).cloned() {
                return go(&t2, s2, b, sb, g, sub, d + 1);
            }
            if var(b, sb).as_ref() == Some(&n) && sa == sb {
                return true;
            }
            // (the occurs check: `T` is no `Wrapping<T>`, so `impl<T> Tr<T> for M<T>` beside `impl<T> Tr<Wrapping<T>>
            // for M<T>` (zerocopy's SizeEq) do not overlap)
            // (b through the bindings first: a variable bound to n itself is n)
            let (mut rb, mut rs) = (b.clone(), sb);
            for _ in 0..32 {
                let Some(m) = var(&rb, rs) else { break };
                if rs == sa && m == n {
                    return true;
                }
                match sub.iter().find(|x| x.0 == (rs, m.clone())) {
                    Some((_, (s2, t2))) => {
                        rb = t2.clone();
                        rs = *s2;
                    }
                    None => break,
                }
            }
            if occurs(&n, sa, &rb, rs, g, sub, 0) {
                return false;
            }
            sub.push(((sa, n), (sb, b.clone())));
            return true;
        }
        if var(b, sb).is_some() {
            return go(b, sb, a, sa, g, sub, d + 1);
        }
        match (a, b) {
            (TySyn::Infer, _) | (_, TySyn::Infer) | (TySyn::Assoc(..), _) | (_, TySyn::Assoc(..)) => true,
            (TySyn::Ref(m, x), TySyn::Ref(n, y)) | (TySyn::Ptr(m, x), TySyn::Ptr(n, y)) => m == n && go(x, sa, y, sb, g, sub, d + 1),
            (TySyn::Slice(x), TySyn::Slice(y)) => go(x, sa, y, sb, g, sub, d + 1),
            (TySyn::Array(x, l), TySyn::Array(y, k)) => go(x, sa, y, sb, g, sub, d + 1) && (l == k || matches!((l, k), (ArrLen::Const(_), _) | (_, ArrLen::Const(_)))),
            (TySyn::App(n, xs), TySyn::App(m, ys)) => n == m && xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| go(x, sa, y, sb, g, sub, d + 1)),
            (TySyn::Tuple(xs), TySyn::Tuple(ys)) | (TySyn::FnPtr(xs), TySyn::FnPtr(ys)) => {
                xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| go(x, sa, y, sb, g, sub, d + 1))
            }
            (x, y) => x == y,
        }
    }
    /// Whether the variable n of side sn is in t (of side st), through the bindings so far
    fn occurs(n: &str, sn: bool, t: &TySyn, st: bool, g: [&[String]; 2], sub: &[((bool, String), (bool, TySyn))], d: u32) -> bool {
        if d > 32 {
            return false;
        }
        match t {
            TySyn::Named(m) | TySyn::ConstExpr(m) if param(t, g[st as usize]).is_some() => {
                if st == sn && m == n {
                    return true;
                }
                match sub.iter().find(|x| x.0 .0 == st && x.0 .1 == *m) {
                    Some((_, (s2, t2))) => occurs(n, sn, t2, *s2, g, sub, d + 1),
                    None => false,
                }
            }
            TySyn::Ref(_, x) | TySyn::Ptr(_, x) | TySyn::Slice(x) | TySyn::Array(x, _) => occurs(n, sn, x, st, g, sub, d + 1),
            TySyn::App(_, xs) | TySyn::Tuple(xs) | TySyn::FnPtr(xs) => xs.iter().any(|x| occurs(n, sn, x, st, g, sub, d + 1)),
            _ => false,
        }
    }
    let gs = [ga, gb];
    go(a, false, b, true, gs, sub, 0)
        && sub.iter().all(|((side, name), (target_side, target))| {
            if !gs[*side as usize].contains(name) {
                return true;
            }
            // A Sized parameter can have been linked to a ?Sized one before the latter was bound to a concrete type.
            let (mut side, mut ty) = (*target_side, target);
            for _ in 0..=sub.len() {
                let Some(n) = param(ty, gs[side as usize]) else { return !unsized_type(ty) };
                let Some((_, (next_side, next_ty))) = sub.iter().find(|((s, v), _)| *s == side && v == n) else { return true };
                side = *next_side;
                ty = next_ty;
            }
            true
        })
}

/// The prefix of a type parameter's mark in a `dyn` type's text (`__zp{i}_{name}`), and of a struct's (`__zs{id}`):
/// names of the compiler's own, as the prelude's `__core_*` are
const PMARK: &str = "__zp";
const SMARK: &str = "__zs";

/// A type parameter's mark in a `dyn` type's text (Program::dyn_canon): `__zp{i}_{name}`, the parameter i written name
fn dyn_param_mark(n: &str) -> Option<(u8, &str)> {
    let (i, name) = n.strip_prefix(PMARK)?.split_once('_')?;
    Some((i.parse().ok()?, name))
}

/// A struct's mark in a `dyn` type's text (Program::dyn_src): `__zs{id}`, struct id
fn dyn_struct_mark(n: &str) -> Option<u32> {
    n.strip_prefix(SMARK)?.parse().ok()
}

/// The type parameters a `dyn` type's text marks
/// A bound's text with each `<Self as Tr>::X` written `Self::X`, which a binding's text resolves with (Self given as
/// a parameter): `SuperTrait<A = <Self as SuperTrait>::B>` against the type it is of
fn self_qualified_plain(b: &str) -> String {
    let mut out = b.to_string();
    // (from the last, so the earlier positions stay)
    let starts: Vec<usize> = out.match_indices('<').map(|(i, _)| i).collect();
    for &i in starts.iter().rev() {
        let rest = out[i + 1..].trim_start();
        let Some(r) = rest.strip_prefix("Self") else { continue };
        if !r.starts_with(char::is_whitespace) || !r.trim_start().starts_with("as ") {
            continue;
        }
        // (the `>` that closes it, then `::`)
        let mut depth = 0;
        let mut close = None;
        for (j, c) in out[i..].char_indices() {
            match c {
                '<' => depth += 1,
                '>' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i + j);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(c) = close else { continue };
        let after = out[c + 1..].trim_start();
        if !after.starts_with("::") {
            continue;
        }
        let tail = after[2..].trim_start().to_string();
        out = format!("{}Self::{tail}", &out[..i]);
    }
    out
}

fn dyn_marks(s: &str) -> impl Iterator<Item = u8> + '_ {
    s.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter_map(|w| dyn_param_mark(w).map(|x| x.0))
}

/// t names a generic type (`Vec<u8>`) or an alias (one may stand for one)
/// t with each parameter of ps replaced by its argument (a type alias's value with the arguments it is given)
fn subst_tysyn(t: &TySyn, ps: &[String], args: &[TySyn]) -> TySyn {
    let r = |t: &TySyn| subst_tysyn(t, ps, args);
    match t {
        TySyn::Named(n) | TySyn::ConstExpr(n) => ps.iter().position(|p| p == n).map_or_else(|| t.clone(), |k| args[k].clone()),
        TySyn::App(n, a) => TySyn::App(n.clone(), a.iter().map(r).collect()),
        TySyn::Ref(m, i) => TySyn::Ref(*m, Box::new(r(i))),
        TySyn::Ptr(m, i) => TySyn::Ptr(*m, Box::new(r(i))),
        TySyn::Slice(i) => TySyn::Slice(Box::new(r(i))),
        // (a length that is a const parameter takes its argument's: `struct S<const N: usize = 2, const M: usize = N>`
        // used as `S` is `S<2, 2>`, M's default `[(); N]` written with N's argument, not a name of the user's scope)
        TySyn::Array(i, n) => {
            let len = match n {
                ArrLen::Const(c) => match ps.iter().position(|p| p == c).map(|k| &args[k]) {
                    Some(TySyn::Array(e, l)) if matches!(**e, TySyn::Prim(Ty::Unit)) => l.clone(),
                    Some(TySyn::Named(x) | TySyn::ConstExpr(x)) => ArrLen::Const(x.clone()),
                    _ => n.clone(),
                },
                ArrLen::Lit(_) => n.clone(),
            };
            TySyn::Array(Box::new(r(i)), len)
        }
        TySyn::Tuple(v) => TySyn::Tuple(v.iter().map(r).collect()),
        TySyn::FnPtr(v) => TySyn::FnPtr(v.iter().map(r).collect()),
        TySyn::Assoc(b, n) => TySyn::Assoc(Box::new(r(b)), n.clone()),
        t => t.clone(),
    }
}

/// t names an associated type (`T::Item`, `<T as A>::B`) somewhere
/// t names an array or const-argument length past what zustc's u32 lengths hold apart from a const parameter's mark
/// (typenum's `impl ToUInt for Const<4294967296>` on 64-bit targets): an impl for it is left out, as it would wrap
/// onto another's (`Const<0>`, E0119). A use of such a length elsewhere (zmij's `AArch64Mem<1_000_000_000_000_000>`)
/// keeps the wrapped value, as before
pub fn syn_long_len(t: &TySyn) -> bool {
    match t {
        TySyn::Array(i, len) => matches!(len, ArrLen::Lit(n) if *n >= crate::types::CONST_LEN_BASE as u64) || syn_long_len(i),
        TySyn::App(_, a) | TySyn::Tuple(a) | TySyn::FnPtr(a) => a.iter().any(syn_long_len),
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Assoc(i, _) => syn_long_len(i),
        _ => false,
    }
}

/// t names n: the type parameter, a path's first segment or an associated type's base
fn syn_names(t: &TySyn, n: &str) -> bool {
    match t {
        TySyn::Named(m) => m == n || m.strip_prefix('?').is_some_and(|m| m == n),
        TySyn::App(_, a) | TySyn::Tuple(a) | TySyn::FnPtr(a) => a.iter().any(|x| syn_names(x, n)),
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) | TySyn::Assoc(i, _) => syn_names(i, n),
        _ => false,
    }
}

fn syn_has_assoc(t: &TySyn) -> bool {
    match t {
        TySyn::Assoc(..) => true,
        TySyn::App(n, a) => n.contains("::") || a.iter().any(syn_has_assoc),
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => syn_has_assoc(i),
        TySyn::Tuple(a) | TySyn::FnPtr(a) => a.iter().any(syn_has_assoc),
        _ => false,
    }
}

/// Of a fn's own lifetimes, how many are early-bound, and whether it has a late-bound one, as rustc tells them apart:
/// a lifetime is early-bound when a bound or where clause names it, or the result names it and no parameter does;
/// the others are late-bound (an unused one too), and so is every elided lifetime of the parameters (`&self`,
/// `_: &u8`). Lifetime arguments may be written (`f::<'a>()`) only when none is late-bound
pub fn lifetime_params(sig: &FnSig) -> (usize, bool) {
    // (no regions read: an elided reference among the parameters is a late-bound lifetime of its own, `fn a(&self)`'s
    // (lifetimes/late-bound-lifetime-parameters-60622.rs))
    let Some(r) = sig.regions.as_deref() else { return (0, sig.params.iter().any(|p| matches!(p, Ty::Ref(..)))) };
    let np = r.slots.len().saturating_sub(1);
    let (ins, out) = r.slots.split_at(np.min(r.slots.len()));
    if ins.iter().flatten().any(|&c| c == crate::types::R_ELIDED || c == crate::types::R_ELIDED_ADT) {
        let own = r.lts.len().saturating_sub(r.outer as usize);
        return (own, true);
    }
    let mut names = vec![];
    let (early, _) = early_bound(Some(r), &sig.generics, &mut names, None);
    let mut n_early = 0;
    let mut late = false;
    // (a result whose regions are not all read (`impl Sized + use<'a>`, `<T as Tr<'a>>::X`): a lifetime it may name
    // that no parameter does is taken as early-bound, as rustc has one that only the result names)
    let out_unknown = out.iter().flatten().any(|&x| x == crate::types::R_UNKNOWN);
    for (k, &e) in early.iter().enumerate() {
        let c = (r.outer as usize + k) as u8;
        let in_ins = ins.iter().flatten().any(|&x| x == c);
        let in_out = out_unknown || out.iter().flatten().any(|&x| x == c);
        if e || (in_out && !in_ins) {
            n_early += 1;
        } else {
            late = true;
        }
    }
    (n_early, late)
}

/// A method's own early-bound lifetimes: those its bounds name (`'a: 'b`, `T: Tr<'a>`), in their order. Returns
/// whether each of its own lifetimes is early-bound, and its bounds `'a: 'b` among the early-bound ones, to
/// `'static` (-1) and to the impl's or trait's lifetimes (-100 - k, k their name's place in `outer_names`), each own
/// lifetime by its place among the early-bound ones. With `by_use`, also those no parameter names that the result
/// does, or captures (`Some(true)`: a result that captures every lifetime in scope, a trait's or its impl's `async fn`
/// future or `impl Trait`), as lifetime_params tells them
fn early_bound(r: Option<&crate::types::RSigSyn>, g: &[(String, Vec<String>)], outer_names: &mut Vec<String>, by_use: Option<bool>) -> (Vec<bool>, Vec<(i32, i32)>) {
    let Some(r) = r else { return (vec![], vec![]) };
    let in_bounds = |l: &str| g.iter().flat_map(|x| x.1.iter()).any(|b| b.match_indices(l).any(|(k, _)| !b[k + l.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')));
    let (ins, out) = r.slots.split_at(r.slots.len().saturating_sub(1));
    let used = |i: usize| by_use.is_some_and(|all| !ins.iter().flatten().any(|&c| c as usize == i) && (all || out.iter().flatten().any(|&c| c as usize == i)));
    // (also a lifetime a where clause bounds a type by, of the trait's parameters too: `where T: 'a`)
    let idx: Vec<usize> = (r.outer as usize..r.lts.len())
        .filter(|&i| in_bounds(&r.lts[i]) || r.outlives.iter().any(|&(a, b)| a as usize == i || b as usize == i) || r.ty_outlives.iter().any(|x| x.1 as usize == i) || used(i))
        .collect();
    let mut ord = |c: u8| match idx.iter().position(|&k| k == c as usize) {
        Some(p) => Some(p as i32),
        None if c == crate::types::R_STATIC => Some(-1),
        None if c < r.outer => {
            let n = &r.lts[c as usize];
            let k = outer_names.iter().position(|x| x == n).unwrap_or_else(|| {
                outer_names.push(n.clone());
                outer_names.len() - 1
            });
            Some(-100 - k as i32)
        }
        None => None,
    };
    let rel = r.outlives.iter().filter_map(|&(a, b)| Some((ord(a)?, ord(b)?))).collect();
    ((r.outer as usize..r.lts.len()).map(|i| idx.contains(&i)).collect(), rel)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Var {
    Co,
    Contra,
    Inv,
    Bi,
}

impl Var {
    /// The variance of a position inside a position of variance self
    pub fn then(self, inner: Var) -> Var {
        match (self, inner) {
            (Var::Bi, _) | (_, Var::Bi) => Var::Bi,
            (Var::Inv, _) | (_, Var::Inv) => Var::Inv,
            (Var::Contra, Var::Contra) => Var::Co,
            (Var::Contra, _) | (_, Var::Contra) => Var::Contra,
            _ => Var::Co,
        }
    }
    /// Two uses of one parameter
    pub fn join(self, o: Var) -> Var {
        match (self, o) {
            (Var::Bi, x) | (x, Var::Bi) => x,
            (a, b) if a == b => a,
            _ => Var::Inv,
        }
    }
}

/// Reads region codes along a type (see the type and signature summaries)
pub struct RegionCodes<'a> {
    pub codes: Option<&'a [u8]>,
    pub pos: usize,
    pub ok: bool,
    /// The region of the reference directly around the type being read (a trait object's default lifetime)
    pub parent: Option<u32>,
}

impl RegionCodes<'_> {
    pub fn next(&mut self) -> u8 {
        match self.codes {
            None => R_ELIDED,
            Some(c) => match c.get(self.pos) {
                Some(&x) => {
                    self.pos += 1;
                    x
                }
                None => {
                    self.ok = false;
                    R_UNKNOWN
                }
            },
        }
    }
    /// After a trait object's lifetime: the lifetimes its trait's arguments name
    pub fn dyn_args(&mut self) -> &[u8] {
        let Some(c) = self.codes else { return &[] };
        if c.get(self.pos) != Some(&R_DYN_ARGS) {
            return &[];
        }
        let n = c.get(self.pos + 1).copied().unwrap_or(0) as usize;
        let from = (self.pos + 2).min(c.len());
        let to = (from + n).min(c.len());
        self.pos = to;
        &c[from..to]
    }
    /// A path type's marker for lifetimes not written (`Vec<T>`)
    pub fn elided_adt(&mut self) -> bool {
        match self.codes {
            None => true,
            Some(c) if c.get(self.pos) == Some(&R_ELIDED_ADT) => {
                self.pos += 1;
                true
            }
            Some(_) => false,
        }
    }
}

pub fn adt_region_count(prog: &Program, base: u32) -> usize {
    match prog.adt_regions.get(&base) {
        Some(r) => r.lts.len(),
        // (a type parameter's placeholder: one region, the parameter's (what its values may borrow))
        None => prog.is_placeholder(base) as usize,
    }
}

/// A struct's definition, its base (an instance's generic one) and whether it is a tuple, with one lock of the
/// table (an instance of a tuple is named `(A, B)`, the generic one `#tupleN`)
#[inline]
pub fn adt_shape(prog: &Program, sid: u32) -> (&StructDef, u32, bool) {
    let sd = &prog.structs[sid as usize];
    let tuple = sd.name.starts_with('(') || is_tuple_name(&sd.name);
    (sd, sd.base.unwrap_or(sid), tuple)
}

/// Whether a struct's name is a tuple's, `#tupleN`. Not a closure's of a method of an impl for a tuple, whose name
/// starts with its self type's (`#tuple2::to_socket_addrs::{closure#0}` of std's `impl ToSocketAddrs for (&str, u16)`,
/// tokio's `lookup_host`, #743): a closure, not a tuple of its captures and its result
pub fn is_tuple_name(name: &str) -> bool {
    name.strip_prefix("#tuple").is_some_and(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()))
}

/// Variance of ADTs, computed lazily from each definition's fields.
#[derive(Default)]
pub struct VarianceCache {
    prelude_from: Option<u32>,
    variance: FxMap<u32, std::sync::Arc<[Var]>>,
    var_open: Vec<u32>,
    var_cycle: bool,
    var_log: Vec<u32>,
}

impl VarianceCache {
    // During Program::build the driver has not yet recorded the prelude boundary.
    fn before_driver_setup(prelude_from: u32) -> Self {
        Self { prelude_from: Some(prelude_from), ..Self::default() }
    }

    /// The variance of the lifetime and type parameters of a definition (computed once)
    pub fn variance(&mut self, prog: &Program, base: u32, placeholders: &[(u32, u32)]) -> std::sync::Arc<[Var]> {
        if let Some(v) = self.variance.get(&base) {
            // (a type whose variance is being computed: what is known of it so far)
            if self.var_open.contains(&base) {
                self.var_cycle = true;
            }
            return v.clone();
        }
        let sd = &prog.structs[base as usize];
        let nl = adt_region_count(prog, base);
        let ng = sd.generics.len();
        // (a placeholder: covariant in its one region. An associated type's of a bound whose lifetime is no one region
        // of the function's (`T: for<'z> Trait<'z>`): its region is the trait's lifetime argument the projection writes
        // (rg_hr_proj_ann), in which a projection is invariant)
        if sd.placeholder.is_some() {
            let inv = !placeholders.iter().any(|x| x.0 == base) && prog.assoc_placeholder_of(base).is_some();
            let v: std::sync::Arc<[Var]> = vec![if inv { Var::Inv } else { Var::Co }; nl + ng].into();
            self.variance.insert(base, v.clone());
            return v;
        }
        // (the prelude's types stand for std's: raw pointers in them are as `NonNull` (covariant); its cells are
        // invariant)
        if let Some(covariant) = prog.prelude_adt_covariant(base, self.prelude_from.unwrap_or(prog.prelude_from)) {
            let v: std::sync::Arc<[Var]> = vec![if covariant { Var::Co } else { Var::Inv }; nl + ng].into();
            self.variance.insert(base, v.clone());
            return v;
        }
        // (a recursive type: computed again from what the last round found, until it no longer changes. The
        // variances of the types computed meanwhile from a provisional one are computed again too. Each round can
        // only move a variance up (bivariant, co/contra, invariant), so this ends)
        let ar = prog.adt_regions.get(&base).cloned();
        let fields: Vec<Ty> = sd.fields.iter().map(|f| f.1).chain(sd.variants.iter().flat_map(|v| v.fields.iter().map(|f| f.1))).collect();
        let mut cur = vec![Var::Bi; nl + ng];
        self.var_open.push(base);
        let outer_cycle = std::mem::take(&mut self.var_cycle);
        for _ in 0..16 {
            self.variance.insert(base, cur.clone().into());
            let log0 = self.var_log.len();
            self.var_cycle = false;
            let mut acc = vec![Var::Bi; nl + ng];
            for (i, &ft) in fields.iter().enumerate() {
                let codes = ar.as_ref().map(|r| r.fields.get(i).map(|c| c.as_slice()).unwrap_or(&[]));
                let mut c = RegionCodes { codes, pos: 0, ok: true, parent: None };
                self.var_walk(prog, ft, &mut c, Var::Co, nl, &mut acc, 0, placeholders);
            }
            let again = self.var_cycle && acc != cur;
            cur = acc;
            if !again {
                break;
            }
            for b in self.var_log.drain(log0..) {
                self.variance.remove(&b);
            }
        }
        self.var_open.pop();
        // (a cycle through a type still open further out: that one is computed again, and this one with it)
        self.var_cycle |= outer_cycle;
        // (a parameter not used is an error of its own (E0392); as rustc, bivariant)
        let cur: std::sync::Arc<[Var]> = cur.into();
        self.variance.insert(base, cur.clone());
        self.var_log.push(base);
        cur
    }

    /// The variance of each of a signature's lifetimes (the codes below n) in t, one of its types whose region slots
    /// are codes (ng: its type parameters). None when t has what the walk does not follow (a closure's type)
    pub fn code_variances(&mut self, prog: &Program, t: Ty, codes: &[u8], n: usize, ng: usize, placeholders: &[(u32, u32)]) -> Option<Vec<Var>> {
        let mut acc = vec![Var::Bi; n + ng];
        let mut c = RegionCodes { codes: Some(codes), pos: 0, ok: true, parent: None };
        self.var_walk(prog, t, &mut c, Var::Co, n, &mut acc, 0, placeholders);
        acc.truncate(n);
        c.ok.then_some(acc)
    }

    #[allow(clippy::too_many_arguments)]
    fn var_walk(&mut self, prog: &Program, t: Ty, c: &mut RegionCodes, v: Var, nl: usize, acc: &mut Vec<Var>, depth: u32, placeholders: &[(u32, u32)]) {
        if depth > 24 {
            return;
        }
        let lt = |acc: &mut Vec<Var>, code: u8, v: Var| {
            if (code as usize) < nl {
                acc[code as usize] = acc[code as usize].join(v);
            }
        };
        match t {
            Ty::Ref(m, i) => {
                let code = c.next();
                lt(acc, code, v);
                self.var_walk(prog, *i, c, if m { v.then(Var::Inv) } else { v }, nl, acc, depth + 1, placeholders);
            }
            Ty::Ptr(m, i) => self.var_walk(prog, *i, c, if m { v.then(Var::Inv) } else { v }, nl, acc, depth + 1, placeholders),
            Ty::Box(i) => {
                c.elided_adt();
                self.var_walk(prog, *i, c, v, nl, acc, depth + 1, placeholders)
            }
            Ty::Array(i, _) | Ty::Slice(i) => self.var_walk(prog, *i, c, v, nl, acc, depth + 1, placeholders),
            Ty::Struct(sid) => {
                let (sd, base, tuple) = adt_shape(prog, sid);
                if prog.closure_of_struct.contains_key(&base) {
                    c.ok = false;
                    return;
                }
                let n2 = adt_region_count(prog, base);
                let nv = self.variance(prog, base, placeholders);
                if !tuple {
                    // (the marker of lifetimes not written is read whether or not the type has any)
                    let elided = c.elided_adt();
                    if n2 == 0 || elided {
                    } else {
                        for k in 0..n2 {
                            let code = c.next();
                            lt(acc, code, v.then(nv[k]));
                        }
                    }
                }
                for (j, &a) in sd.args.iter().enumerate() {
                    let w = if tuple { Var::Co } else { nv.get(n2 + j).copied().unwrap_or(Var::Inv) };
                    self.var_walk(prog, a, c, v.then(w), nl, acc, depth + 1, placeholders);
                }
            }
            Ty::Param(g) => {
                let k = nl + g as usize;
                if k < acc.len() {
                    acc[k] = acc[k].join(v);
                }
            }
            // (contravariant in its parameters' regions and types, covariant in its result's)
            Ty::Fn(ft) => {
                if c.next() == R_FN {
                    for &p in &ft.params {
                        self.var_walk(prog, p, c, v.then(Var::Contra), nl, acc, depth + 1, placeholders);
                    }
                    self.var_walk(prog, ft.ret, c, v, nl, acc, depth + 1, placeholders);
                } else {
                    // (a type alias: the regions in it are not followed (no codes: each reads as elided), its type
                    // parameters are, after the definition's lifetimes)
                    let mut none = RegionCodes { codes: None, pos: 0, ok: true, parent: None };
                    for &p in &ft.params {
                        self.var_walk(prog, p, &mut none, v.then(Var::Contra), nl, acc, depth + 1, placeholders);
                    }
                    self.var_walk(prog, ft.ret, &mut none, v, nl, acc, depth + 1, placeholders);
                }
            }
            // (invariant in the lifetimes its trait's arguments name)
            Ty::Dyn(_) => {
                let code = c.next();
                lt(acc, code, v);
                for &code in c.dyn_args() {
                    lt(acc, code, Var::Inv);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct MethodRegionSlots {
    paired: Vec<(u8, u8, Var)>,
    /// A missing slot denotes 'static in an ADT's written outlives bounds.
    implied: Vec<(Option<usize>, Option<usize>)>,
}

impl MethodRegionSlots {
    fn push(&mut self, declaration: u8, implementation: u8, variance: Var, outer: Option<usize>) -> usize {
        let index = self.paired.len();
        self.paired.push((declaration, implementation, variance));
        if let Some(outer) = outer { self.implied.push((Some(index), Some(outer))); }
        index
    }
}

struct MethodRegionWalk<'p> {
    program: &'p Program,
    variances: VarianceCache,
    adt_outlives: FxMap<u32, Vec<(u8, u8)>>,
}

impl MethodRegionWalk<'_> {
    fn adt_bounds(&mut self, base: u32, depth: u32) -> &[(u8, u8)] {
        let p = self.program;
        let Some(adt) = p.adt_regions.get(&base) else { return &[] };
        if !self.adt_outlives.contains_key(&base) {
            // An ADT's fields can refer back to it. They may still expose
            // additional bounds on a different path through the definition.
            self.adt_outlives.insert(base, adt.outlives.clone());
            let definition = &p.structs[base as usize];
            let fields = definition.fields.iter().chain(definition.variants.iter().flat_map(|variant| &variant.fields));
            let mut implied = Vec::new();
            for ((_, field, _), written) in fields.zip(&adt.fields) {
                let mut regions = MethodRegionSlots::default();
                let written = written.as_slice();
                visit_method_regions(self, (*field, *field), &mut (written, written), Var::Co, depth + 1, (None, false), &mut regions);
                let code = |slot| match slot {
                    None => Some(R_STATIC),
                    Some(slot) => {
                        let (code, _, _) = *regions.paired.get(slot)?;
                        (code == R_STATIC || (code as usize) < adt.lts.len()).then_some(code)
                    }
                };
                implied.extend(regions.implied.iter().filter_map(|&(long, short)| Some((code(long)?, code(short)?))));
            }
            self.adt_outlives.get_mut(&base).unwrap().extend(implied);
        }
        &self.adt_outlives[&base]
    }
}

// Visit corresponding reference and ADT slots in signature-summary order.
// A type whose slot layout is unavailable ends the walk for this parameter.
fn visit_method_regions(
    walk: &mut MethodRegionWalk<'_>, types: (Ty, Ty), slots: &mut (&[u8], &[u8]), variance: Var, depth: u32,
    scope: (Option<usize>, bool), regions: &mut MethodRegionSlots,
) -> Option<()> {
    fn next(slots: &mut &[u8]) -> Option<u8> {
        let (&code, rest) = slots.split_first()?;
        *slots = rest;
        Some(code)
    }
    fn skip_dyn(slots: &mut &[u8]) -> Option<()> {
        next(slots)?;
        if let [R_DYN_ARGS, count, rest @ ..] = *slots {
            *slots = rest.get(*count as usize..)?;
        }
        Some(())
    }
    if depth > 24 { return None; }
    let p = walk.program;
    let (d, m) = types;
    let (outer, in_fn) = scope;
    match (d, m) {
        (Ty::Ref(dm, di), Ty::Ref(mm, mi)) => {
            let (dc, mc) = (next(&mut slots.0)?, next(&mut slots.1)?);
            if !(dc < R_ELIDED_ADT && mc < R_ELIDED_ADT || is_bound_code(dc) || is_bound_code(mc)) {
                return None;
            }
            let index = regions.push(dc, mc, variance, outer);
            let outer = if in_fn { outer } else { Some(index) };
            visit_method_regions(walk, (*di, *mi), slots, variance.then(if dm || mm { Var::Inv } else { Var::Co }), depth + 1, (outer, in_fn), regions)?;
        }
        (Ty::Ptr(dm, di), Ty::Ptr(mm, mi)) => {
            visit_method_regions(walk, (*di, *mi), slots, variance.then(if dm || mm { Var::Inv } else { Var::Co }), depth + 1, scope, regions)?;
        }
        (Ty::Array(di, _), Ty::Array(mi, _)) | (Ty::Slice(di), Ty::Slice(mi)) => {
            visit_method_regions(walk, (*di, *mi), slots, variance, depth + 1, scope, regions)?;
        }
        (Ty::Box(di), Ty::Box(mi)) => {
            if next(&mut slots.0)? != R_ELIDED_ADT || next(&mut slots.1)? != R_ELIDED_ADT { return None; }
            visit_method_regions(walk, (*di, *mi), slots, variance, depth + 1, scope, regions)?;
        }
        (Ty::Struct(ds), Ty::Struct(ms)) if !d.is_dst_struct() && !m.is_dst_struct() && p.base_of(ds) == p.base_of(ms) => {
            let da = &p.structs[ds as usize].args;
            let ma = &p.structs[ms as usize].args;
            if p.is_tuple(ds) {
                for (&df, &mf) in da.iter().zip(ma) {
                    visit_method_regions(walk, (df, mf), slots, variance, depth + 1, scope, regions)?;
                }
            } else {
                let base = p.base_of(ds);
                let count = adt_region_count(p, base);
                let parameters = walk.variances.variance(p, base, &[]);
                let take = |slots: &mut &[u8]| {
                    if slots.first() == Some(&R_ELIDED_ADT) {
                        next(slots)?;
                        Some(vec![R_ELIDED; count])
                    } else if count != 0 {
                        let (head, rest) = slots.split_at_checked(count)?;
                        if head.iter().any(|&code| code >= R_ELIDED_ADT) { return None; }
                        *slots = rest;
                        Some(head.to_vec())
                    } else {
                        None
                    }
                };
                let first = regions.paired.len();
                for (i, (dc, mc)) in take(&mut slots.0)?.into_iter().zip(take(&mut slots.1)?).enumerate() {
                    regions.push(dc, mc, variance.then(parameters[i]), outer);
                }
                if !in_fn && count != 0 {
                    let slot = |code| match code {
                        R_STATIC => Some(None),
                        code if (code as usize) < count => Some(Some(first + code as usize)),
                        _ => None,
                    };
                    regions.implied.extend(walk.adt_bounds(base, depth).iter().filter_map(|&(long, short)| Some((slot(long)?, slot(short)?))));
                }
                for (i, (&df, &mf)) in da.iter().zip(ma).enumerate() {
                    let variance = variance.then(parameters.get(count + i).copied().unwrap_or(Var::Inv));
                    visit_method_regions(walk, (df, mf), slots, variance, depth + 1, scope, regions)?;
                }
            }
        }
        (Ty::Dyn(_), Ty::Dyn(_)) => { skip_dyn(&mut slots.0)?; skip_dyn(&mut slots.1)?; }
        (Ty::Fn(df), Ty::Fn(mf)) if df.params.len() == mf.params.len() => {
            if next(&mut slots.0)? != R_FN || next(&mut slots.1)? != R_FN { return None; }
            for (&dp, &mp) in df.params.iter().zip(&mf.params) {
                visit_method_regions(walk, (dp, mp), slots, variance.then(Var::Contra), depth + 1, (outer, true), regions)?;
            }
            visit_method_regions(walk, (df.ret, mf.ret), slots, variance, depth + 1, (outer, true), regions)?;
        }
        (Ty::Struct(_) | Ty::Fn(_) | Ty::Assoc(_) | Ty::Vec(_), _) => return None,
        _ if d == m => {}
        _ => return None,
    }
    Some(())
}

/// E0053 beyond the receiver: `unsafe` on one side only, or a parameter's or the result's type other than the
/// trait's, where both are concrete (no type parameter, `Self` or projection) and neither the trait nor the methods
/// have parameters of their own. The part rustc points at, for name_line: `f` the signature, `p{i}` the `i`th
/// parameter's type, `r` the result's
fn sig_incompatible(p: &Program, ds: &FnSig, ms: &FnSig, tr: &str, imp_header: Option<&RImplSyn>, prelude_from: u32) -> Option<String> {
    if ds.has_self != ms.has_self || ds.params.len() != ms.params.len() {
        return None;
    }
    if ds.is_unsafe != ms.is_unsafe {
        return Some("f".into());
    }
    let own = |g: &Vec<(String, Vec<String>)>| g.iter().all(|(n, _)| n == "Self");
    if !own(&ds.generics) || !own(&ms.generics) || tr.contains('<') {
        return None;
    }
    let k0 = usize::from(ds.has_self);
    let header = imp_header.filter(|h| !h.trait_lts.is_empty()).zip(ds.regions.as_deref()).filter(|(h, r)| {
        h.trait_lts.len() == r.outer as usize
    });
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum MethodRegion {
        Static,
        Header(usize),
        Named { declaration: bool, index: usize },
        ElidedInput { declaration: bool, parameter: usize, slot: usize },
    }
    let universal = |r| !matches!(r, MethodRegion::Named { declaration: false, .. } | MethodRegion::ElidedInput { declaration: false, .. });
    let mut requirements = Vec::new();
    let mut assumptions = Vec::new();
    let mut binder_layouts_agree = true;
    if let Some((h, dr)) = header && let Some(mr) = ms.regions.as_deref()
        && dr.slots.iter().any(|slots| slots.contains(&R_DYN_ARGS))
    {
        // References in the signature can share a method lifetime with a trait-object argument.
        let outliving = |edges: &[(u8, u8)], mut fixed: [bool; 256]| {
            loop {
                let mut changed = false;
                for &(long, short) in edges {
                    if fixed[short as usize] && !fixed[long as usize] {
                        fixed[long as usize] = true;
                        changed = true;
                    }
                }
                if !changed { return fixed; }
            }
        };
        let fixed_static = |r: &crate::types::RSigSyn, trait_args: &[u8]| {
            let mut fixed = [false; 256];
            fixed[R_STATIC as usize] = true;
            for (i, &code) in trait_args.iter().enumerate() {
                if code == R_STATIC && let Some(slot) = fixed.get_mut(i) { *slot = true; }
            }
            outliving(&r.outlives, fixed)
        };
        let header_outlives = |long, short| {
            if long == short { return true; }
            let mut fixed = [false; 256];
            fixed[short] = true;
            outliving(&h.outlives, fixed)[long]
        };
        let decl_static = fixed_static(dr, &h.trait_lts);
        let impl_static = fixed_static(mr, &[]);
        let region = |sig: &FnSig, r: &crate::types::RSigSyn, code, parameter, depth, fixed: &[bool], declaration| {
            let (code, parameter, depth) = if code == R_ELIDED && parameter == sig.params.len() {
                // A method's elided result uses the lifetime of its borrowed receiver.
                if !sig.has_self || !matches!(sig.params.first(), Some(Ty::Ref(..))) { return None; }
                (*r.slots.first()?.first()?, 0, 0)
            } else {
                (code, parameter, depth)
            };
            if fixed[code as usize] {
                Some(MethodRegion::Static)
            } else if code < r.outer {
                let i = if declaration {
                    let index = h.trait_lts.get(code as usize).copied()? as usize;
                    h.lts.get(index).map(|_| index)?
                } else {
                    let name = r.lts.get(code as usize)?;
                    h.lts.iter().position(|lifetime| lifetime == name)?
                };
                if i >= R_STATIC as usize { return None; }
                if header_outlives(i, R_STATIC as usize) { Some(MethodRegion::Static) } else { Some(MethodRegion::Header(i)) }
            } else if code == R_ELIDED && parameter < sig.params.len() {
                Some(MethodRegion::ElidedInput { declaration, parameter, slot: depth })
            } else if code >= r.outer && (code as usize) < r.lts.len() {
                Some(MethodRegion::Named { declaration, index: code as usize })
            } else {
                None
            }
        };
        let header_region = |code| match code {
            R_STATIC => Some(MethodRegion::Static),
            code if (code as usize) < h.lts.len() => Some(MethodRegion::Header(code as usize)),
            _ => None,
        };
        assumptions.extend(h.outlives.iter().filter_map(|&(long, short)| Some((header_region(long)?, header_region(short)?))));
        let decl_region = |code| region(ds, dr, code, ds.params.len(), 0, &decl_static, true);
        assumptions.extend(dr.outlives.iter().filter_map(|&(long, short)| Some((decl_region(long)?, decl_region(short)?))));
        let mut walk = MethodRegionWalk {
            program: p, variances: VarianceCache::before_driver_setup(prelude_from), adt_outlives: FxMap::default(),
        };
        let types = ds.params.iter().copied().chain([ds.ret]).zip(ms.params.iter().copied().chain([ms.ret]));
        for (i, ((dt, mt), (dslots, mslots))) in types.zip(dr.slots.iter().zip(&mr.slots)).enumerate() {
            let input = i < ds.params.len();
            let mut slots = MethodRegionSlots::default();
            visit_method_regions(&mut walk, (dt, mt), &mut (dslots.as_slice(), mslots.as_slice()), Var::Co, 0, (None, false), &mut slots);
            if input {
                let declared = |slot| match slot {
                    Some(slot) => {
                        let (code, _, _) = *slots.paired.get(slot)?;
                        if is_bound_code(code) { return None; }
                        region(ds, dr, code, i, slot, &decl_static, true)
                    }
                    None => Some(MethodRegion::Static),
                };
                assumptions.extend(slots.implied.iter().filter_map(|&(long, short)| Some((declared(long)?, declared(short)?))));
            }
            for (depth, (d, m, variance)) in slots.paired.into_iter().enumerate() {
                if is_bound_code(d) || is_bound_code(m) {
                    // A function pointer's local lifetimes cannot be related by
                    // the method's outlives constraints. Keep the ordinary type
                    // comparison where the binder layouts differ.
                    binder_layouts_agree &= d == m;
                    continue;
                }
                if let (Some(d), Some(m)) = (region(ds, dr, d, i, depth, &decl_static, true), region(ms, mr, m, i, depth, &impl_static, false)) {
                    let variance = if input { variance } else { variance.then(Var::Contra) };
                    if matches!(variance, Var::Co | Var::Inv) { requirements.push((d, m, i)); }
                    if matches!(variance, Var::Contra | Var::Inv) { requirements.push((m, d, i)); }
                }
            }
        }
    }
    let mut differ = |parameter| {
        let a = ds.params.get(parameter).copied().unwrap_or(ds.ret);
        let b = ms.params.get(parameter).copied().unwrap_or(ms.ret);
        if a == b && header.is_none() || a != b && (p.has_param(a) || p.has_param(b)) { return false; }
        let (an, bn) = (p.tn(a), p.tn(b));
        // Trait-object arguments retain their region spelling. The region
        // checker compares method lifetimes. Header lifetimes correspond to
        // the arguments of the implemented trait, in the header's order.
        if [&an, &bn].into_iter().all(|name| name.contains("dyn ") && name.contains('\'')) {
            let comparable = ds.comparable_method_regions() && ms.comparable_method_regions();
            if binder_layouts_agree && (comparable || header.is_some())
                && let (Ok(at), Ok(bt)) = (crate::parse::tokenize(&an), crate::parse::tokenize(&bn))
                && at.len() == bt.len()
                // The method region graph cannot represent lifetimes bound
                // inside a trait argument's function pointer.
                && !at.iter().any(|t| matches!(t.text.as_str(), "for" | "fn"))
                && !bt.iter().any(|t| matches!(t.text.as_str(), "for" | "fn"))
            {
                let before = requirements.len();
                let same = at.iter().zip(&bt).all(|(a, b)| {
                    if a.kind != crate::parse::TokKind::Lifetime || b.kind != crate::parse::TokKind::Lifetime {
                        return a.text == b.text;
                    }
                    let Some((h, r)) = header else { return comparable; };
                    let Some(i) = r.lts.iter().position(|name| *name == a.text) else {
                        return comparable || a.text == b.text;
                    };
                    if let Some(&code) = h.trait_lts.get(i) {
                        return if code == R_STATIC { b.text == "'static" }
                            else { h.lts.get(code as usize).is_some_and(|name| *name == b.text) };
                    }
                    if comparable { return true; }
                    let Some(j) = ms.regions.as_deref().and_then(|r| {
                        r.lts.iter().enumerate().skip(r.outer as usize).find_map(|(j, name)| (*name == b.text).then_some(j))
                    }) else { return false; };
                    let d = MethodRegion::Named { declaration: true, index: i };
                    let m = MethodRegion::Named { declaration: false, index: j };
                    requirements.extend([(d, m, parameter), (m, d, parameter)]);
                    true
                });
                let concrete = !an.contains("Self") && !bn.contains("Self");
                if !same || !concrete { requirements.truncate(before); }
                return !same && concrete;
            }
        }
        a != b && !an.contains("Self") && !bn.contains("Self")
    };
    if let Some(i) = (k0..ds.params.len()).find(|&i| differ(i)) {
        return Some(format!("p{i}"));
    }
    // (the result: not when the declaration's is `-> impl Trait` (kept as `()`, a placeholder) or the declaration is an
    // `async fn` (kept as its output): the impl may return any type of those bounds, a future for an `async fn`)
    if ds.ret != Ty::Unit && differ(ds.params.len()) && !p.implements(ms.ret, "Future") { return Some("r".into()); }

    // An impl can choose each method lifetime independently. Every lower bound
    // on that choice must fit beneath every upper bound from the declaration.
    let outlives = |long, short| {
        if long == MethodRegion::Static || long == short { return true; }
        let mut reachable = vec![long];
        let mut i = 0;
        while let Some(&current) = reachable.get(i) {
            for &(a, b) in &assumptions {
                if a != current { continue; }
                if b == short { return true; }
                if !reachable.contains(&b) { reachable.push(b); }
            }
            i += 1;
        }
        false
    };
    for &(long, short, position) in &requirements {
        if !universal(short) { continue; }
        let compatible = if universal(long) {
            outlives(long, short)
        } else {
            requirements.iter().all(|&(bound, inferred, _)| inferred != long || !universal(bound) || outlives(bound, short))
        };
        if !compatible {
            return Some(if position < ds.params.len() { format!("p{position}") } else { "r".into() });
        }
    }
    None
}

/// An impl's method whose `impl Trait` result captures an argument's lifetime that the trait's declaration of it does
/// not (`use<'_>` in the impl, `use<Self>` in the trait; precise-capturing/rpitit-impl-captures-too-much.rs): its
/// result may hold what a caller of the trait's method takes to be free. By SigSyn::ret_from's edition 2024 reading,
/// which is an RPITIT's in every edition
fn captures_more(decl: &FnSig, imp: &FnSig) -> bool {
    let opaque = |s: &FnSig| s.ret_from & (crate::types::OPAQUE_FROM | 1 << 63) == crate::types::OPAQUE_FROM;
    let args = |s: &FnSig| s.ret_from & ((1 << 31) - 1);
    opaque(decl) && opaque(imp) && decl.params.len() == imp.params.len() && args(imp) & !args(decl) != 0
}

/// An impl's method against the trait's declaration: E0195 when they have a different number of early-bound
/// lifetimes, or the same lifetimes with one early-bound where the other's is late-bound; E0276 when the impl's
/// bounds among them are not implied by the declaration's (rustc's order of the checks). The impl's and the trait's
/// own lifetimes are told apart by name: a bound with one of the impl's that the trait has no lifetime of that name for
/// is not compared (the header's trait arguments, which relate them, are not kept). `captures`: whether the
/// declaration's and the impl's results capture every lifetime in scope (an `async fn`'s future, an `impl Trait`)
fn early_mismatch(decl: &FnSig, imp: &FnSig, m: &str, captures: (bool, bool)) -> Option<String> {
    // (a lifetime no parameter names and the result does or captures is early-bound too (`async fn foo<'a>(&self)`
    // in the trait, `async fn foo(&self)` in the impl): where both signatures' parameters are read whole, and their
    // results too unless they capture every lifetime)
    let read = |s: &FnSig, all: bool| {
        s.regions.as_deref().is_none_or(|r| {
            let (ins, out) = r.slots.split_at(r.slots.len().saturating_sub(1));
            ins.iter().chain(if all { &[][..] } else { out }).flatten().all(|&c| c != crate::types::R_UNKNOWN)
        })
    };
    let by_use = read(decl, captures.0) && read(imp, captures.1);
    let mut names = vec![];
    let (de, drel) = early_bound(decl.regions.as_deref(), &decl.generics, &mut names, by_use.then_some(captures.0));
    let n_decl = names.len();
    let (me, mrel) = early_bound(imp.regions.as_deref(), &imp.generics, &mut names, by_use.then_some(captures.1));
    let count = |v: &[bool]| v.iter().filter(|&&x| x).count();
    if count(&de) != count(&me) || de.len() == me.len() && de != me {
        return Some(format!("lifetime parameters or bounds on method `{m}` do not match the trait declaration (E0195)"));
    }
    // (the trait's lifetimes: the declaration's own ones, and the impl's of the same names)
    let decl_outer = |x: i32| x > -100 || ((-100 - x) as usize) < n_decl || decl.regions.as_deref().is_some_and(|r| r.lts[..r.outer as usize].iter().any(|l| *l == names[(-100 - x) as usize]));
    // ('a: 'b holds when the declaration's bounds lead from 'a to 'b, or 'a is 'static)
    let implied = |a: i32, b: i32| {
        if a == b || a == -1 {
            return true;
        }
        let (mut seen, mut work) = (vec![a], vec![a]);
        while let Some(x) = work.pop() {
            for &(p, q) in &drel {
                if p == x && !seen.contains(&q) {
                    if q == b || q == -1 {
                        return true;
                    }
                    seen.push(q);
                    work.push(q);
                }
            }
        }
        false
    };
    // (a bound with none of the method's own lifetimes may be the impl header's (`impl<'a: 'b, 'b>`): not compared)
    if mrel.iter().any(|&(a, b)| (a >= 0 || b >= 0) && decl_outer(a) && decl_outer(b) && !implied(a, b)) {
        return Some(format!("impl has stricter requirements than trait: method `{m}` (E0276)"));
    }
    None
}

fn syn_has_app(t: &TySyn, aliases: &FxMap<String, (Vec<String>, TySyn)>) -> bool {
    match t {
        TySyn::App(..) | TySyn::Dyn(_) => true,
        TySyn::Named(n) => aliases.contains_key(n),
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) | TySyn::Assoc(i, _) => syn_has_app(i, aliases),
        TySyn::Tuple(v) | TySyn::FnPtr(v) => v.iter().any(|x| syn_has_app(x, aliases)),
        _ => false,
    }
}

/// The structs of the build, for what they hold by value: a struct's index and number of parameters by its name, and its
/// parameters and field types by its index; a type alias's parameters and what it stands for, by its name
struct HeldDefs<'a> {
    sid_of: &'a dyn Fn(&str) -> Option<(u32, usize)>,
    def_of: &'a dyn Fn(u32) -> (Vec<String>, Vec<TySyn>),
    alias_of: &'a dyn Fn(&str) -> Option<(Vec<String>, TySyn)>,
}

/// Whether a struct holds its k-th parameter by value, from a depth on: (struct, k, depth) → the answer. Without it, n
/// fields of one wrapper each walk the wrapper below again, n^depth times (#388's review)
type HeldMemo = HashMap<(u32, usize, u32), bool>;

/// Whether struct sid holds its k-th parameter by value: one of its fields does, from depth on (memoized in held)
fn struct_holds_param(sid: u32, k: usize, defs: &HeldDefs, depth: u32, held: &mut HeldMemo) -> bool {
    if let Some(&b) = held.get(&(sid, k, depth)) {
        return b;
    }
    let (ps, fs) = (defs.def_of)(sid);
    let b = ps.get(k).is_some_and(|p| fs.iter().any(|f| syn_holds_by_value(f, p, defs, depth, held)));
    held.insert((sid, k, depth), b);
    b
}

/// Whether t holds the type parameter g by value, in its layout rather than behind a pointer: g itself, in a tuple or an
/// array, or an argument of a generic struct that holds that parameter by value, read from the struct's own fields.
/// `Option<T>` holds its T; `Vec<T>` and `Rc<Vec<T>>` do not, whose T is behind a pointer (proc-macro2's
/// `TokenStream { inner: RcVec<TokenTree> }`, `RcVec<T> { inner: Rc<Vec<T>> }`). A name that is no struct of the build
/// (an alias, a projection), or one past the depth, is taken to hold its arguments
fn syn_holds_by_value(t: &TySyn, g: &str, defs: &HeldDefs, depth: u32, held: &mut HeldMemo) -> bool {
    match t {
        TySyn::Named(n) => n == g,
        TySyn::App(n, _) if n == "Box" => false,
        TySyn::App(n, args) => match (defs.sid_of)(n).filter(|&(_, np)| args.len() <= np && depth < 8) {
            Some((sid, _)) => args.iter().enumerate().any(|(k, a)| syn_holds_by_value(a, g, defs, depth + 1, held) && struct_holds_param(sid, k, defs, depth + 1, held)),
            // (`map: MapImpl<K, V>` with `type MapImpl<K, V> = BTreeMap<K, V>;`: what the alias stands for)
            None => match (defs.alias_of)(n).filter(|a| a.0.len() == args.len() && depth < 8 && (defs.sid_of)(n).is_none()) {
                Some((ps, body)) => syn_holds_by_value(&subst_tysyn(&body, &ps, args), g, defs, depth + 1, held),
                None => args.iter().any(|a| syn_holds_by_value(a, g, defs, depth + 1, held)),
            },
        },
        TySyn::Tuple(es) => es.iter().any(|a| syn_holds_by_value(a, g, defs, depth, held)),
        TySyn::Array(e, _) => syn_holds_by_value(e, g, defs, depth, held),
        _ => false,
    }
}

/// Whether the text e has the word w (`Self` in `size_of::<Self>()`, not in `SelfRef`)
pub fn names_word(e: &str, w: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    e.match_indices(w).any(|(i, _)| !e[..i].ends_with(word) && !e[i + w.len()..].starts_with(word))
}

pub use crate::types::TYS;

pub fn ty_code(t: Ty) -> u8 {
    TYS.iter().position(|&x| x == t).unwrap() as u8
}

/// A path segment (name, and whether it has `<..>` / `(..)` args): lookups convert syn and own-tree paths to it

/// std's modules whose fns the prelude has as `__core_*` (`mem::swap`, `mpsc::channel`, `sync::mpsc::channel`): the
/// module path of a call names std's fn, also where the program has a fn of that name (Program::fn_by_p)
fn std_fn_mod(m: &str) -> bool {
    matches!(m, "mem" | "ptr" | "cmp" | "sync" | "mpsc" | "thread" | "hint" | "convert" | "iter" | "process" | "alloc")
}

/// std's traits that the lowering takes in a path call without a declaration of theirs (`Clone::clone(&x)`,
/// `Add::add(a, b)`, `Ord::cmp(&a, &b)`): the same names its two-segment `Trait::method(x, ..)` rule knows
pub const STD_PATH_TRAITS: &[&str] = &[
    "Clone", "ToString", "Add", "Sub", "Mul", "Div", "Rem", "Neg", "Not", "BitAnd", "BitOr", "BitXor", "Shl", "Shr", "PartialEq",
    "PartialOrd", "Ord", "Eq", "Iterator", "IntoIterator", "Into", "AsRef", "AsMut", "Hash", "Deref", "DerefMut", "Borrow",
    "ToOwned", "AddAssign", "SubAssign", "MulAssign", "DivAssign", "Index", "Fn", "FnMut", "FnOnce", "Debug", "Display",
];

#[derive(Clone, Debug, PartialEq)]
pub struct PSeg {
    pub name: String,
    pub args: bool,
}

/// A path of names (the leading `::` of `::a::b`, and the segments)
#[derive(Clone, Debug, PartialEq)]
pub struct PPath {
    pub global: bool,
    pub segs: Vec<PSeg>,
}

impl PPath {
    /// A path of our own syntax tree
    pub fn of(p: &crate::parse::Path) -> PPath {
        PPath {
            global: p.global,
            segs: p.segs.iter().map(|s| PSeg { name: s.name.clone(), args: !s.args.is_empty() || s.fn_args.is_some() }).collect(),
        }
    }
    fn tail(&self, k: usize) -> PPath {
        PPath { global: false, segs: self.segs[k..].to_vec() }
    }
    fn ident(&self) -> Option<&str> {
        if !self.global && self.segs.len() == 1 && !self.segs[0].args {
            Some(&self.segs[0].name)
        } else {
            None
        }
    }
}

// --- Looking up struct / enum variants / fns by path (front.rs's syn version calls these) ---
impl Program {
    /// The path without its leading module part (`crate::` / `self::` / `super::` / a lowercase module name)
    /// `std::fmt::Write::write_str` / `core::clone::Clone::clone`: a path through std's modules to a fn of a trait, which
    /// its last two segments `Trait::m` name as a two-segment path does (#153). The trait is one the program knows (the
    /// prelude's) or one of std's the lowering takes without a declaration (STD_PATH_TRAITS). strip_mods_p
    /// leaves std paths alone, so that `std::mem::swap` is not a `swap` of the program's: here the segment before the
    /// fn must be such a trait. The number of leading segments to leave out
    /// Whether a standard `Index::index` / `IndexMut::index_mut` path borrows mutably.
    pub fn std_index_call(&self, p: &crate::parse::Path) -> Option<bool> {
        let [prefix @ .., tr, method] = p.segs.as_slice() else { return None };
        if p.segs.iter().any(|s| !s.args.is_empty() || s.fn_args.is_some()) || self.user_traits.contains(&tr.name) {
            return None;
        }
        match prefix {
            [] if !p.global && !self.struct_index.contains_key(&tr.name) && !self.aliases.contains_key(&tr.name) => {}
            [ops] if !p.global && ops.name == "ops" && !self.user_traits.contains(&format!("ops__{}", tr.name)) => {}
            [root, ops] if matches!(root.name.as_str(), "std" | "core") && ops.name == "ops" => {}
            _ => return None,
        }
        match (tr.name.as_str(), method.name.as_str()) {
            ("Index", "index") => Some(false),
            ("IndexMut", "index_mut") => Some(true),
            _ => None,
        }
    }

    pub fn std_trait_path_skip(&self, p: &crate::parse::Path) -> Option<usize> {
        let n = p.segs.len();
        // (most paths stop here: one or two segments, or not std's)
        if n < 4 || !matches!(p.segs[0].name.as_str(), "std" | "core" | "alloc") {
            return None;
        }
        let plain = |s: &crate::parse::Seg| s.args.is_empty() && s.fn_args.is_none();
        // (`std` / `core` / `alloc`, then modules, then the trait: no generic arguments before the fn's own)
        if !plain(&p.segs[0]) || !p.segs[1..n - 2].iter().all(|s| plain(s) && s.name.starts_with(|c: char| c.is_ascii_lowercase())) {
            return None;
        }
        let tr = &p.segs[n - 2];
        // (`std::io::Error::from_raw_os_error(e)` / `std::fmt::Error`: std's error types, not the Error trait (#256))
        if tr.name == "Error" && matches!(p.segs[n - 3].name.as_str(), "io" | "fmt") {
            return None;
        }
        // (not a name the program declares a trait of: `Trait::m` would be the program's trait, where the std path names
        // std's (`std::string::ToString::to_string` beside a program's `trait ToString`). That call stays unread)
        let known = self.traits.contains_key(&tr.name) || STD_PATH_TRAITS.contains(&tr.name.as_str());
        (plain(tr) && known && !self.user_traits.contains(&tr.name)).then_some(n - 2)
    }

    pub fn strip_mods_p(&self, p: &PPath) -> Option<PPath> {
        let mut k = 0;
        let n = p.segs.len();
        while k + 1 < n {
            let s = p.segs[k].name.as_str();
            // (also one with leading underscores, `__rt::f` (wasm-bindgen's): not zustc's own heads, `__slice::m`)
            let internal = matches!(s, "__array" | "__slice" | "__fnptr" | "__ptr" | "__never") || s.starts_with("__dyn_") || s.starts_with("__exr");
            let module = matches!(s, "crate" | "self" | "super")
                || (s.trim_start_matches('_').starts_with(|c: char| c.is_ascii_lowercase())
                    && !internal
                    && !matches!(s, "std" | "core" | "alloc" | "str" | "char" | "bool")
                    && Ty::prim(s).is_none()
                    && !self.struct_index.contains_key(s)
                    && !self.aliases.contains_key(s)
                    // (nor a crate's trait, whose name its crate's prefix starts: `serde_core__de__Expected::fmt`)
                    && !self.traits.contains_key(s)
                    && !p.segs[k].args);
            if !module {
                break;
            }
            k += 1;
        }
        if k == 0 {
            return None;
        }
        Some(p.tail(k))
    }

    pub fn variant_by_p(&self, p: &PPath, self_sid: Option<u32>) -> Option<(u32, usize)> {
        if let Some(r) = self.variant_by_p_inner(p, self_sid) {
            return Some(r);
        }
        let q = self.strip_mods_p(p)?;
        // (a std module's path to its `Error`, `fmt::Error`: that module's item, not a variant a glob brings in by the
        // name (the bare-name lookup's guess, chrono's formatting.rs), where the program has no module of the name with
        // items of its own. Only that name: a module of the program's that only re-exports, `mod fmt { pub use
        // crate::E::*; }`, leaves nothing in the flattened program to tell it from std's, and its `fmt::X` is E's)
        if q.segs.len() == 1 && p.segs.len() == 2 && q.segs[0].name == "Error" {
            let m = p.segs[0].name.as_str();
            let std_mod = matches!(m, "fmt" | "io" | "num" | "str" | "string" | "char" | "error" | "ops" | "cmp" | "mem" | "ptr" | "iter" | "convert" | "collections" | "sync" | "cell" | "rc" | "boxed" | "vec" | "slice" | "time" | "env" | "fs" | "path" | "process" | "thread" | "hash" | "any" | "marker" | "option" | "result" | "array" | "ffi" | "net" | "alloc" | "borrow");
            let prefix = format!("{m}__");
            let own_mod = || self.struct_index.keys().chain(self.index.keys()).any(|k| k.starts_with(&prefix));
            if std_mod && !own_mod() {
                return None;
            }
        }
        self.variant_by_p_inner(&q, self_sid)
    }

    fn variant_by_p_inner(&self, p: &PPath, self_sid: Option<u32>) -> Option<(u32, usize)> {
        // `core::option::Option::Some` / `alloc::borrow::Cow::Borrowed` and the like are matched by the last two
        let segs: &[PSeg] = if p.segs.len() > 2 && matches!(p.segs[0].name.as_str(), "core" | "crate" | "std" | "alloc") {
            &p.segs[p.segs.len() - 2..]
        } else {
            &p.segs
        };
        if segs.len() == 1 {
            return self.variant_by_name(&segs[0].name);
        }
        if segs.len() != 2 {
            return None;
        }
        let tn = segs[0].name.as_str();
        // (`E2::A` of `type E2 = E;`; an alias with arguments, `Lt::<'static>::None`, is not looked through yet)
        let sid = if tn == "Self" { self_sid? } else { self.struct_index.get(tn).copied().or_else(|| self.alias_adt(tn).filter(|_| !segs[0].args))? };
        let sd = &self.structs[sid as usize];
        if !sd.is_enum {
            return None;
        }
        let vn = &segs[1].name;
        sd.variants.iter().position(|v| &v.name == vn).map(|vi| (sid, vi))
    }

    /// The variant `n` of the one enum of the program's that a `use` imports it from (`use E::*;` / `use E::n;`),
    /// when several enums have a variant of the name; None when no such enum, or more than one, is imported. (A
    /// library's enums are named by their module path, `lc__util__over_ride__Override`, the `use` by the last segment)
    fn imported_variant_among(&self, n: &str) -> Option<(u32, usize)> {
        // (most programs import no variant: no pass over the enums for them)
        if !self.use_leaves.iter().any(|(_, m)| m == "*" || m == n) {
            return None;
        }
        let mut found = None;
        for sid in 0..self.structs.len() {
            let sd = &self.structs[sid];
            if !sd.is_enum || sd.base.is_some() || !self.struct_item.get(sid).is_some_and(|&ii| ii < self.prelude_from) {
                continue;
            }
            let Some(vi) = sd.variants.iter().position(|v| v.name == n) else { continue };
            let named = |o: &str| sd.name == o || sd.name.strip_suffix(o).is_some_and(|p| p.ends_with("__"));
            if !self.use_leaves.iter().any(|(o, m)| (m == "*" || m == n) && named(o)) {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some((sid as u32, vi));
        }
        found
    }

    /// Resolve a bare enum variant name without constructing a path.
    pub fn variant_by_name(&self, n: &str) -> Option<(u32, usize)> {
        let en = match n {
            "Some" | "None" => "Option",
            "Ok" | "Err" => "Result",
            // A variant brought in by `use Expr::*;` (it starts uppercase, and no other enum has the name)
            // (a struct of the same name wins: `TokenTree::Punct(Punct { .. })`)
            _ if n.starts_with(|c: char| c.is_ascii_uppercase()) => {
                // (but not a struct with named fields, the prelude's iterator `Skip { .. }` or tokio's `struct
                // Acquire<'a> { .. }`, which only names a type, never a value: `use Ord::*;`'s unit variant `Skip`,
                // `use Ordering::*;`'s `Acquire`, is the variant)
                // (two enums sharing the name leave it to neither: then the one of the program's a `use` brings it
                // in from, darling's `use self::Override::*;` beside another module's `DefaultExpression::Explicit`)
                let v = match self.variant_names.get(n) {
                    Some(None) => self.imported_variant_among(n),
                    v => v.copied().flatten(),
                };
                let unit = v.is_some_and(|(sid, vi)| self.structs[sid as usize].variants[vi].fields.is_empty());
                let named = |id: u32| {
                    let sd = &self.structs[id as usize];
                    !sd.fields.is_empty() && sd.fields[0].0 != "0"
                };
                // (only a variant a `use` brings in, `use E::*;` / `use E::Acquire;` (of a std enum, whose name in the
                // prelude is its own, through any path), and no fn or constant of the program's of the name, which the
                // glob does not shadow: `fn Acquire()` is the fn, and with only `use E::Other;`, `let Acquire = 7;`
                // binds)
                let imported = || {
                    v.is_some_and(|(sid, _)| {
                        let user = self.struct_item.get(sid as usize).is_some_and(|&ii| ii < self.prelude_from);
                        let en = &self.structs[sid as usize].name;
                        self.use_leaves.iter().any(|(o, m)| (!user || o == en) && (m == "*" || m == n))
                    })
                };
                let value_free = || !self.index.contains_key(n) && !self.const_index.contains_key(n);
                let variant_wins = |id: u32| unit && named(id) && value_free() && imported();
                if self.struct_index.get(n).is_some_and(|&id| !self.structs[id as usize].is_enum && !variant_wins(id)) {
                    return None;
                }
                return v;
            }
            // (a lowercase one too, `use color::{red, green};` of `enum color { red, green }`: a variant of an enum
            // of the program's that a `use` goes through (the prelude's own `a` / `b` are its locals), when no fn,
            // constant or struct has the name)
            _ if !self.use_prefixes.is_empty() => {
                let v = self.variant_names.get(n).copied().flatten()?;
                let user = self.struct_item.get(v.0 as usize).is_some_and(|&ii| ii < self.prelude_from);
                let en = &self.structs[v.0 as usize].name;
                let used = self.imported_variants.iter().any(|(e, m)| e == en && (m == "*" || m == n));
                let other = self.index.contains_key(n) || self.const_index.contains_key(n) || self.struct_index.contains_key(n);
                return (user && used && !other).then_some(v);
            }
            _ => return None,
        };
        let sid = *self.struct_index.get(en)?;
        let vi = self.structs[sid as usize].variants.iter().position(|v| v.name == n)?;
        Some((sid, vi))
    }

    /// a const parameter's declared type name, through an alias (`type Switch = bool;` with `const B: Switch`: bool)
    pub fn const_decl<'a>(&self, n: &'a str) -> std::borrow::Cow<'a, str> {
        if Ty::prim(n).is_none() {
            if let Some(ty) = self.const_decl_ty(n) {
                return std::borrow::Cow::Owned(self.tn(ty));
            }
        }
        std::borrow::Cow::Borrowed(n)
    }

    fn const_decl_ty(&self, name: &str) -> Option<Ty> {
        if let Some(ty) = Ty::prim(name) {
            return Some(ty);
        }
        match self.aliases.get(name) {
            Some((params, body)) if params.is_empty() => self.early_prim_ty(body),
            Some(_) => self.early_prim_ty(&TySyn::Named(name.to_string())),
            None => crate::ast_types::ffi_alias(name),
        }
    }

    /// `type E2 = E;` / `type Opt<T> = Option<T>;`: the struct / enum (its base) an alias names directly
    pub fn alias_adt(&self, name: &str) -> Option<u32> {
        let (_, syn) = self.aliases.get(name)?;
        // (`type A = E<u8>;`: its base; a pattern through it is checked against the instance by variant_on)
        let n = match syn {
            TySyn::Named(n) | TySyn::App(n, _) => n.as_str(),
            _ => return None,
        };
        self.struct_index.get(n).copied()
    }

    pub fn struct_by_p(&self, p: &PPath, self_sid: Option<u32>) -> Option<u32> {
        // A braced `fmt::Error {}` uses the same unit struct as the bare constructor.
        if let [prefix @ .., module, name] = p.segs.as_slice()
            && name.name == "Error" && !name.args && module.name == "fmt" && !module.args
            && match prefix {
                [] => !p.global && !self.struct_index.contains_key("fmt__Error"),
                [root] => !root.args && matches!(root.name.as_str(), "std" | "core"),
                _ => false,
            }
        {
            let name = crate::types::std_unit_name(&[module.name.as_str(), name.name.as_str()]);
            return self.struct_index.get(name).copied();
        }
        // `std::cmp::Reverse` / `core::cmp::Ordering` and the like by the last segment (a prelude type)
        if p.segs.len() > 1 && matches!(p.segs[0].name.as_str(), "std" | "core" | "alloc") {
            // (std::process's types, whose prelude names are not std's, as the type paths are read:
            // `std::process::Output { status, stdout, stderr }` (tokio's `wait_with_output`))
            if p.segs.len() == 3 && p.segs[1].name == "process" {
                let ty = match p.segs[2].name.as_str() {
                    "Output" => "__ProcOutput",
                    "ExitStatus" => "__ExitStatus",
                    _ => "",
                };
                if let Some(&sid) = self.struct_index.get(ty) {
                    return Some(sid);
                }
            }
            return self.struct_index.get(&p.segs.last().unwrap().name).copied();
        }
        if p.segs.len() > 1 {
            return self.struct_by_p(&self.strip_mods_p(p)?, self_sid);
        }
        let id = p.ident()?;
        if id == "Self" {
            return self_sid;
        }
        self.struct_index.get(id).copied()
    }

    /// The struct an alias names when the alias passes its own type parameters to it, in order (`type Bar<'a> =
    /// Foo<'a>`, `type P<T> = Pair<T>`): a struct expression written with the alias is one of the struct's (the alias
    /// is a type, not a value: `A(0, 1)` of a tuple struct is not found through it)
    pub fn alias_struct(&self, n: &str) -> Option<u32> {
        let mut a = self.aliases.get(n)?;
        for _ in 0..8 {
            let (s, args): (&String, &[TySyn]) = match &a.1 {
                TySyn::Named(s) => (s, &[]),
                TySyn::App(s, x) => (s, x.as_slice()),
                _ => return None,
            };
            if args.len() != a.0.len() || args.iter().zip(a.0.iter()).any(|(t, p)| !matches!(t, TySyn::Named(x) if x == p)) {
                return None;
            }
            if let Some(&sid) = self.struct_index.get(s) {
                return (self.structs[sid as usize].generics.len() == args.len()).then_some(sid);
            }
            a = self.aliases.get(s)?;
        }
        None
    }

    /// The supertrait named dn of trait tr (through supertraits of supertraits) as written with its type arguments,
    /// tr's own type parameters in them replaced by the object's (args, written as text): `Foo < u64 >` of `trait
    /// Bar<X, Y>: Foo<Y>` through `dyn Bar<u8, u64>`. None when no supertrait on the way writes arguments, or one
    /// deeper than tr's own names its trait's parameters, or one trait names dn twice
    pub fn super_written(&self, tr: &str, args: &[&str], dn: &str) -> Option<String> {
        if self.trait_super_args.is_empty() {
            return None;
        }
        let (mut todo, mut seen) = (vec![tr], Vec::<&str>::new());
        while let Some(t) = todo.pop() {
            if seen.contains(&t) || seen.len() > 16 {
                continue;
            }
            seen.push(t);
            if let Some((tps, sups)) = self.trait_super_args.get(t) {
                let named = |s: &&String| s.split('<').next().map(|h| h.trim().rsplit("::").next().unwrap_or("")) == Some(dn);
                // (the trait twice, with two sets of arguments (`trait CompareToInts: CompareTo<i64> + CompareTo<u64>`):
                // which one a call means is not told here)
                if sups.iter().filter(named).count() > 1 {
                    return None;
                }
                if let Some(s) = sups.iter().find(named) {
                    let mut out = vec![];
                    for tok in s.split(' ') {
                        match tps.iter().position(|p| p == tok) {
                            Some(i) if t == tr => out.push(*args.get(i)?),
                            Some(_) => return None,
                            None => out.push(tok),
                        }
                    }
                    return Some(out.join(" "));
                }
            }
            todo.extend(self.trait_supers.get(t).into_iter().flatten().filter(|x| !x.starts_with('#')).map(|x| x.as_str()));
        }
        None
    }

    /// The type arguments of the supertrait dn of trait tr given args (written as text, by place of tr's type
    /// parameters), through supertraits of supertraits, each one's parameters replaced by the arguments it is given:
    /// `Vec<u8>` of `Get` for `Top<u8>` with `trait Top<C>: Mid<Vec<C>>`, `trait Mid<B>: Sub<B>` and `trait Sub<A>:
    /// Get<A>`; none of a supertrait written without arguments (`trait Sub: Get`). None where dn is not reached, or a
    /// trait on the way names one trait twice (`trait CompareToInts: CompareTo<i64> + CompareTo<u64>`)
    pub fn super_args(&self, tr: &str, args: &[String], dn: &str, depth: u32) -> Option<Vec<String>> {
        if depth > 16 {
            return None;
        }
        let name_of = |s: &str| s.split('<').next().unwrap_or(s).trim().rsplit("::").next().unwrap_or("").trim().to_string();
        let (tps, sups): (&[String], &[String]) = self.trait_super_args.get(tr).map_or((&[], &[]), |(a, b)| (a.as_slice(), b.as_slice()));
        let plain: Vec<&String> = self.trait_supers.get(tr).into_iter().flatten().filter(|x| !x.starts_with('#')).collect();
        let mut names: Vec<String> = sups.iter().map(|s| name_of(s)).collect();
        names.extend(plain.iter().map(|x| name_of(x)).filter(|n| !sups.iter().any(|s| name_of(s) == *n)));
        let mut sorted = names.clone();
        sorted.sort();
        if sorted.windows(2).any(|w| w[0] == w[1]) {
            return None;
        }
        for s in sups {
            let mut missing = false;
            let rewritten = crate::parse::rewrite_tokens(s, &mut |index, tokens| {
                let param = tps.iter().position(|param| param == &tokens[index].text)?;
                let arg = args.get(param);
                missing |= arg.is_none();
                arg.cloned()
            });
            if missing {
                return None;
            }
            let text = rewritten.as_deref().unwrap_or(s);
            let inner = text.split_once('<').map_or("", |x| x.1.trim_end().strip_suffix('>').unwrap_or(""));
            let a: Vec<String> = written_type_args(inner).iter().map(|x| x.to_string()).collect();
            let n = name_of(s);
            if n == dn {
                return Some(a);
            }
            if let Some(r) = self.super_args(&n, &a, dn, depth + 1) {
                return Some(r);
            }
        }
        for p in plain {
            let n = name_of(p);
            if sups.iter().any(|s| name_of(s) == n) {
                continue;
            }
            if n == dn {
                return Some(vec![]);
            }
            if let Some(r) = self.super_args(&n, &[], dn, depth + 1) {
                return Some(r);
            }
        }
        None
    }

    /// The declarations visible through a trait object, including methods that require a sized receiver.
    pub fn dyn_methods(&self, tr: &str) -> Vec<u32> {
        let tr = crate::types::dyn_autos(tr).0;
        let mut out: Vec<u32> = self.traits.get(tr).cloned().unwrap_or_default();
        let mut todo: Vec<String> = self.trait_supers.get(tr).cloned().unwrap_or_default();
        let mut seen = vec![tr.to_string()];
        while let Some(s) = todo.pop() {
            if seen.contains(&s) {
                continue;
            }
            seen.push(s.clone());
            for &d in self.traits.get(&s).into_iter().flatten() {
                if !out.contains(&d) {
                    out.push(d);
                }
            }
            todo.extend(self.trait_supers.get(&s).cloned().unwrap_or_default());
        }
        out
    }

    /// Optional prelude adapters cannot shift the slots in a vtable shared by two crates.
    pub fn dyn_method_has_slot(&self, decl: u32) -> bool {
        let i = decl as usize;
        if self.item_of[i].is_some_and(|item| item < self.prelude_from) {
            return true;
        }
        let name = &self.names[i];
        let name = name.strip_prefix("__p_").unwrap_or(name);
        crate::prelude::ITERATOR_VTABLE_METHODS.iter().find_map(|&(trait_name, methods)| {
            let member = name.strip_prefix(trait_name)?.strip_prefix("::")?;
            // The owner is the prelude trait itself, not a nested item.
            (!member.contains("::")).then(|| methods.contains(&member))
        }).unwrap_or(true)
    }

    pub fn dyn_vtable_methods(&self, tr: &str) -> impl Iterator<Item = u32> + '_ {
        self.dyn_methods(tr).into_iter().filter(move |&decl| self.dyn_method_has_slot(decl))
    }

    /// Whether `ty::from(x)` of a number type is std's `From::from` though the program has a `from` for ty: none of the
    /// program's `ty::from` is a `From` impl's (num-traits' `impl NumCast for u32 { fn from(n: T) }`). rustc reports
    /// E0034 for `u32::from(..)` wherever such a trait is in scope, beside the prelude's From, so a path that compiles
    /// is From's (#318)
    pub fn prim_from_is_std(&self, ty: &str) -> bool {
        let key = format!("{ty}::from");
        let of_from = |i: u32| self.sigs[i as usize].impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == "From");
        !(self.index.get(key.as_str()).is_some_and(|&i| of_from(i)) || self.overloads.get(key.as_str()).is_some_and(|cs| cs.iter().any(|&c| of_from(c))))
    }

    /// The prelude wrapper for a built-in Box method named as a function value.
    pub fn box_fn_value(&self, path: &crate::parse::Path) -> Option<u32> {
        let [owner, method] = path.segs.as_slice() else { return None };
        if owner.name != "Box" || !owner.args.is_empty() || self.struct_index.contains_key("Box") {
            return None;
        }
        let wrapper = match method.name.as_str() {
            "new" => "__exr_box_new",
            "as_ref" => "__exr_box_as_ref",
            "as_mut" => "__exr_box_as_mut",
            "into_raw" => "__exr_box_into_raw",
            _ => return None,
        };
        self.index.get(wrapper).copied()
    }

    pub fn fn_by_p(&self, p: &PPath, self_sid: Option<u32>) -> Option<u32> {
        if let Some(r) = self.fn_by_p_inner(p, self_sid) {
            return Some(r);
        }
        // (`str::from_utf8` with `use core::str;`: the module's fn, as `std::str::from_utf8`)
        if p.segs.len() == 2 && !p.global && matches!(p.segs[0].name.as_str(), "str" | "char") && !p.segs[0].args {
            let mut q = p.clone();
            q.segs.insert(0, q.segs[0].clone());
            q.segs[0].name = "core".into();
            if let Some(r) = self.fn_by_p_inner(&q, self_sid).or_else(|| self.strip_mods_p(&q).and_then(|q| self.fn_by_p_inner(&q, self_sid))) {
                return Some(r);
            }
        }
        // (`mpsc::channel()` / `mem::swap(..)` in a program with a fn of that name of its own: std's, the prelude's
        // `__core_*`, as rustc resolves the module's path. Not in a program with modules: their paths are its own)
        let n = p.segs.len();
        if n >= 2 && !self.has_mods && !p.global && p.segs[..n - 1].iter().all(|s| !s.args && std_fn_mod(&s.name)) {
            if let Some(&id) = self.index.get(&format!("__core_{}", p.segs[n - 1].name)) {
                return Some(id);
            }
        }
        // (a bare name a `use std::fs::{..}` / `use std::env::..` brought in: its module's)
        // (a turbofish too, `read_to_string::<&str>(p)`, on the fn's segment, as the module's path takes it)
        if n == 1 && !p.global {
            if let Some((_, m, orig)) = self.std_fn_imports.iter().find(|(f, _, _)| *f == p.segs[0].name) {
                let mut q = p.clone();
                q.segs[0].name = orig.clone();
                q.segs.insert(0, q.segs[0].clone());
                q.segs[0].name = m.clone();
                q.segs[0].args = false;
                if let Some(r) = self.fn_by_p_inner(&q, self_sid) {
                    return Some(r);
                }
            }
        }
        let q = self.strip_mods_p(p)?;
        // (one a module re-exports, `support::poll_fn` of `mod support { pub use std::future::poll_fn; }` (tokio's
        // `join!` / `select!`): the std fn, as for a bare name)
        if n > 1 && q.segs.len() == 1 && !q.global {
            if let Some((_, m, orig)) = self.std_fn_imports.iter().find(|(f, _, _)| *f == q.segs[0].name) {
                if !self.index.contains_key(&q.segs[0].name) {
                    let mut r = q.clone();
                    r.segs[0].name = orig.clone();
                    r.segs.insert(0, r.segs[0].clone());
                    r.segs[0].name = m.clone();
                    r.segs[0].args = false;
                    if let Some(id) = self.fn_by_p_inner(&r, self_sid) {
                        return Some(id);
                    }
                }
            }
        }
        self.fn_by_p_inner(&q, self_sid)
    }

    fn fn_by_p_inner(&self, p: &PPath, self_sid: Option<u32>) -> Option<u32> {
        // The caller reads the last segment's turbofish (`f::<T>`)
        let n = p.segs.len();
        // (`Buf::<8>::new`: the caller reads a type segment's type arguments too)
        if n == 2 && p.segs[0].args && !p.global {
            let mut q = p.clone();
            q.segs[0].args = false;
            return self.fn_by_p_inner(&q, self_sid);
        }
        // (`::std::mem::swap` is `std::mem::swap`)
        if p.global && p.segs.first().is_some_and(|s| matches!(s.name.as_str(), "std" | "core" | "alloc")) {
            let mut q = p.clone();
            q.global = false;
            return self.fn_by_p_inner(&q, self_sid);
        }
        if p.global || p.segs.iter().take(n.saturating_sub(1)).any(|s| s.args) {
            return None;
        }
        let name = |k: usize| p.segs[k].name.as_str();
        // (`io::Error::from_raw_os_error(e)` / `std::io::Error::last_os_error()`: the prelude's IoError's, as the type
        // `io::Error` is IoError)
        // (std's io only: `std::io::` / `core::io::`, or `io::` where the program has no `io::Error` of its own (a
        // `mod io { pub struct Error; .. }` flattens to `io__Error`), which the ordinary lookup finds)
        let std_io = match n {
            3 => !self.struct_index.contains_key("io__Error"),
            4 => matches!(name(0), "std" | "core"),
            _ => false,
        };
        if std_io && name(n - 3) == "io" && name(n - 2) == "Error" {
            if let Some(&i) = self.index.get(&format!("IoError::{}", name(n - 1))) {
                return Some(i);
            }
        }
        // (`std::process::Stdio::piped()` / `ExitStatus::from_raw(0)` under a `use`, which is written as that path:
        // the prelude's types of std::process, whose names are not std's, as the type paths are read)
        let std_process = match n {
            3 => !self.struct_index.contains_key(&format!("process__{}", name(1))),
            4 => name(0) == "std",
            _ => false,
        };
        if std_process && name(n - 3) == "process" {
            let ty = match name(n - 2) {
                "ExitStatus" => "__ExitStatus",
                "Stdio" => "__Stdio",
                "Child" => "__Child",
                "ChildStdin" => "__ChildStdin",
                "ChildStdout" => "__ChildStdout",
                "ChildStderr" => "__ChildStderr",
                _ => "",
            };
            if !ty.is_empty() {
                if let Some(&i) = self.index.get(&format!("{ty}::{}", name(n - 1))) {
                    return Some(i);
                }
            }
        }
        // (`std::rc::Weak::new()` / `sync::Weak::new()`, as a `use`d `Weak` is written: the prelude's two Weak types,
        // unless the path is the program's own module's)
        if n >= 3 && name(n - 2) == "Weak" && matches!(name(n - 3), "rc" | "sync") {
            let std_weak = match n {
                3 => !self.struct_index.contains_key(&format!("{}__Weak", name(0))),
                4 => matches!(name(0), "std" | "alloc"),
                _ => false,
            };
            if std_weak {
                let ty = if name(n - 3) == "rc" { "__RcWeak" } else { "__ArcWeak" };
                if let Some(&i) = self.index.get(&format!("{ty}::{}", name(n - 1))) {
                    return Some(i);
                }
            }
        }
        let qualified_path = || n == 4 && name(0) == "std" && matches!((name(1), name(2)), ("path", "Path") | ("ffi", "OsStr"));
        let std_path_alias = || qualified_path()
            || !self.struct_index.contains_key(name(n - 2))
                && self.aliases.get(name(n - 2)).is_none_or(|(_, ty)| matches!(ty, TySyn::Str));
        // `std::collections::HashMap::new` and the like are `HashMap::new`
        if n >= 3 && matches!(name(0), "core" | "std" | "alloc") {
            let ty = name(n - 2);
            // (`std::cell::Ref::map`: below, as `Ref::map`; `std::vec::Vec::from_raw_parts` as well, when the prelude's
            // helper stands for it)
            let helper = matches!((ty, name(n - 1)), ("Vec", "from_raw_parts") | ("String", "from_utf8_unchecked"));
            if self.struct_index.contains_key(ty) && !matches!(ty, "Ref" | "RefMut")
                && !(matches!((ty, name(n - 1)), ("Path" | "OsStr", "new") | ("Path", "strip_prefix") | ("OsStr", "from_encoded_bytes_unchecked"))
                    && qualified_path())
                && !(helper && !self.index.contains_key(&format!("{ty}::{}", name(n - 1))))
            {
                return self.index.get(&format!("{ty}::{}", name(n - 1))).copied();
            }
        }
        // `std::process::exit` / `process::exit` (under another name, so it does not clash with the user's `exit`)
        // `fs::read_to_string` / `fs::write` / `env::args` and the like are the prelude's `__core_*`
        if n >= 2 {
            let core = match (name(n - 2), name(n - 1)) {
                ("fs", "read_to_string") => Some("__exr_fs_read_to_string"),
                ("fs", "read_link") => Some("__exr_fs_read_link"),
                ("fs", "read") => Some("__exr_fs_read"),
                ("fs", "write") => Some("__exr_fs_write"),
                ("fs", "copy") if (n == 3 && name(0) == "std") || !self.index.contains_key("fs::copy") => Some("__exr_fs_copy"),
                ("env", "args") => Some("__exr_env_args"),
                ("env", "var") => Some("__exr_env_var"),
                ("env", "set_var") => Some("__exr_env_set_var"),
                ("env", "remove_var") => Some("__exr_env_remove_var"),
                ("env", "var_os") if n == 3 && name(0) == "std"
                    || n == 2 && !self.index.contains_key("var_os") =>
                {
                    Some("__exr_env_var_os")
                }
                ("env", "__vros") => Some("__vros"),
                ("env", "vars_os") if n == 3 && name(0) == "std"
                    || n == 2 && !self.index.contains_key("vars_os") =>
                {
                    Some("__vrsos")
                }
                ("env", "__vrsos") => Some("__vrsos"),
                ("env", "split_paths") => Some("__exr_env_split_paths"),
                ("fs", "remove_file") => Some("__exr_fs_remove_file"),
                ("fs", "rename") => Some("__exr_fs_rename"),
                ("fs", "hard_link" | "soft_link" | "canonicalize") if n == 3 && name(0) == "std"
                    || !self.index.contains_key(&format!("fs::{}", name(n - 1))) => {
                    return self.index.get(&format!("__core_{}", name(n - 1))).copied();
                }
                ("process", "id") if !self.index.contains_key("process::id") => Some("__exr_process_id"),
                ("Path" | "OsStr", "new") if std_path_alias() => Some("__exr_path_new"),
                ("Path", "strip_prefix") if std_path_alias() => Some("__exr_path_strip_prefix"),
                // (`Path::to_owned` as a path, `.map(Path::to_owned)`: a PathBuf, where a `str`'s is a String (a Path
                // is a str here, so only the path's own name tells them apart))
                ("Path", "to_owned") if std_path_alias() => return self.index.get("str::to_path_buf").copied(),
                ("path", "is_separator") if n == 3 && name(0) == "std"
                    || n == 2 && !self.index.contains_key("path::is_separator")
                        && !self.index.contains_key("path__is_separator") =>
                {
                    Some("__exr_path_is_separator")
                }
                // (an OsStr is a str: its encoded bytes are the text's own)
                ("OsStr", "from_encoded_bytes_unchecked") if std_path_alias() => Some("__exr_os_from_bytes"),
                // (std::os::unix::ffi::OsStrExt's `from_bytes`, by the type or by the trait, `Path::new::<OsStr>(
                // OsStrExt::from_bytes(b))` (socket2): the trait has that one fn without a receiver, for OsStr. Not a
                // program's own trait of the name)
                ("OsStr", "from_bytes") if std_path_alias() => Some("__exr_os_str_of_bytes"),
                ("OsStrExt", "from_bytes") if !self.traits.contains_key("OsStrExt") => Some("__exr_os_str_of_bytes"),
                ("str", "from_encoded_bytes_unchecked") if !self.index.contains_key("str::from_encoded_bytes_unchecked") => Some("__exr_os_from_bytes"),
                // (`Self::from_encoded_bytes_unchecked(b)` in an impl for OsStr (clap_lex's OsStrExt): no struct's Self)
                ("Self", "from_encoded_bytes_unchecked") if self_sid.is_none() => Some("__exr_os_from_bytes"),
                ("env", "args_os") => Some("__exr_env_args"),
                // (not a program's own `ptr` type's or module's)
                ("ptr", "eq") if !self.index.contains_key("ptr::eq") => Some("__exr_ptr_eq"),
                ("ptr", "swap") if !self.index.contains_key("ptr::swap") => Some("__core_ptr_swap"),
                ("ptr", "replace") if n == 2 && !self.index.contains_key("ptr::replace") && !(self.has_mods && self.index.contains_key("replace")) => Some("__core_ptr_replace"),
                // (`slice::from_ref(r)`: a one-value slice, not `ptr::from_ref`'s raw pointer)
                ("slice", "from_ref") if !self.index.contains_key("slice::from_ref") => Some("__core_slice_from_ref"),
                ("slice", "from_mut") if !self.index.contains_key("slice::from_mut") => Some("__core_slice_from_mut"),
                ("array", "from_fn") => Some("__exr_array_from_fn"),
                ("fmt", "write") if n == 3 && matches!(name(0), "std" | "core") => Some("__fwr"),
                ("atomic", "spin_loop_hint")
                    if n == 4 && matches!(name(0), "core" | "std") && name(1) == "sync" =>
                {
                    Some("__core_spin_loop")
                }
                ("iter", "from_fn") => Some("__exr_iter_from_fn"),
                ("Box", "pin") if !self.struct_index.contains_key("Box") => Some("__exr_box_pin"),
                ("future", "ready") if !self.index.contains_key("future::ready") => Some("__exr_future_ready"),
                ("future", "pending") if !self.index.contains_key("future::pending") => Some("__exr_future_pending"),
                ("future", "poll_fn") if !self.index.contains_key("future::poll_fn") => Some("__exr_future_poll_fn"),
                ("panic", "catch_unwind") if !self.index.contains_key("panic::catch_unwind") => Some("__exr_panic_catch_unwind"),
                ("hint", "assert_unchecked")
                    if n == 3 && matches!(name(0), "std" | "core")
                        || n == 2 && !self.index.contains_key("hint::assert_unchecked")
                            && !self.index.contains_key("hint__assert_unchecked") =>
                {
                    Some("__core_assert_unchecked")
                }
                // (RefCell's guards: associated functions of the prelude's Ref / RefMut, unless the program has its own)
                ("Ref", "map") if !self.index.contains_key("Ref::map") => Some("__exr_ref_map"),
                ("RefMut", "map") if !self.index.contains_key("RefMut::map") => Some("__exr_refmut_map"),
                ("Ref", "clone") if !self.index.contains_key("Ref::clone") => Some("__exr_ref_clone"),
                ("Ref", "map_split") if !self.index.contains_key("Ref::map_split") => Some("__exr_ref_map_split"),
                ("RefMut", "map_split") if !self.index.contains_key("RefMut::map_split") => Some("__exr_refmut_map_split"),
                ("Vec", "from_raw_parts") if !self.index.contains_key("Vec::from_raw_parts") => Some("__exr_vec_from_raw_parts"),
                ("String", "from_utf8_unchecked") if !self.index.contains_key("String::from_utf8_unchecked") => Some("__exr_string_from_utf8_unchecked"),
                _ => None,
            };
            if let Some(c) = core {
                return self.index.get(c).copied();
            }
        }
        if n >= 2 && name(n - 2) == "process" && name(n - 1) == "exit" {
            return self.index.get("__core_process_exit").copied();
        }
        if n == 3 && name(0) == "std" && name(1) == "process" && name(2) == "abort" {
            return self.index.get("__core_process_abort").copied();
        }
        // (`alloc::alloc(layout)` after `use std::alloc;`, and the crate's `alloc::alloc::alloc(layout)`: std::alloc's
        // functions, the prelude's `__core_*`. `alloc` is kept as a path's head above, as it names the crate too; not
        // a program's own `alloc::f`)
        if n >= 2
            && name(0) == "alloc"
            && (n == 2 || (n == 3 && name(1) == "alloc"))
            && matches!(name(n - 1), "alloc" | "alloc_zeroed" | "dealloc" | "realloc" | "handle_alloc_error")
            && !self.index.contains_key(&format!("alloc::{}", name(n - 1)))
        {
            return self.index.get(&format!("__core_{}", name(n - 1))).copied();
        }
        // `core::cmp::max` / `core::mem::swap` and the like go to the prelude's `__core_*`
        if n >= 2 && matches!(name(0), "core" | "std") {
            if n == 3 && name(1) == "ptr" && name(2) == "replace" {
                return self.index.get("__core_ptr_replace").copied();
            }
            return self.index.get(&format!("__core_{}", name(n - 1))).copied();
        }
        match n {
            1 => {
                let f = name(0);
                // `max(..)` after `use core::cmp::max;`: core's unless the user has the fn
                self.index.get(f).or_else(|| self.index.get(&format!("__core_{f}"))).copied()
            }
            2 => {
                let (ty, m) = (name(0), name(1));
                // `f64::max` / `f64::sqrt` (as fns): the prelude's `__exr_f64_*`; `i32::max` is core::cmp::max
                // (or a trait's method of the program's, `impl From<J> for f64`: `f64::from`)
                if ty == "f64" || ty == "f32" {
                    return self.index.get(&format!("__exr_{ty}_{m}")).or_else(|| self.index.get(&format!("{ty}::{m}"))).copied();
                }
                if Ty::from_suffix(ty).is_some() && matches!(m, "max" | "min") {
                    return self.index.get(&format!("__core_{m}")).copied();
                }
                // `char::from_digit(d, 10)` / `char::from_u32(x)` / `char::from(b)`: the prelude's `__exr_char_*`
                if ty == "char" {
                    if m == "decode_utf16" {
                        return self.index.get("__core_decode_utf16").copied();
                    }
                    let m = match m {
                        "from_u32" => "from_u32_checked",
                        "from" => "from_u8",
                        _ => m,
                    };
                    return self
                        .index
                        .get(&format!("__exr_char_{m}"))
                        .or_else(|| self.index.get(&format!("__exr_charfn_{m}")))
                        .copied();
                }
                let ty = if ty == "Self" { self.structs[self.base_of(self_sid?) as usize].name.clone() } else { ty.to_string() };
                if let Some(&id) = self.index.get(&format!("{ty}::{m}")) {
                    return Some(id);
                }
                // Associated functions belong to the underlying type, even
                // when the path reaches it through several aliases.
                self.alias_base(&ty)
                    .filter(|owner| owner != &ty)
                    .and_then(|owner| self.index.get(&format!("{owner}::{m}")).copied())
            }
            _ => None,
        }
    }
}

/// When name is a const generic argument (`[(); n]`) in the type environment, its value
pub fn const_generic_value(env: &TyEnv, name: &str) -> Option<u128> {
    env.params.iter().find(|(n, _)| n == name).and_then(|(_, t)| t.const_argument_bits())
}

/// e is a bool by its form: `true` / `false`, a comparison, `&&` / `||`, or `!` of one
/// Whether a pattern's one-name path names the variant v: as written, or as module flattening wrote a type of
/// that name (`regex_automata__util__primitives__PatternID` for the variant `PatternID`)
pub fn names_variant(name: &str, v: &str) -> bool {
    name == v || name.strip_suffix(v).is_some_and(|pre| pre.ends_with("__"))
}

pub(crate) fn is_bool_expr(e: &crate::parse::Expr) -> bool {
    use crate::parse::Expr;
    match strip_parens(e) {
        Expr::Path(None, p) => p.segs.len() == 1 && matches!(p.segs[0].name.as_str(), "true" | "false"),
        Expr::Lit(t, _) => t == "true" || t == "false",
        Expr::Binary(op, ..) => matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||"),
        Expr::Unary(op, x, _) => op == "!" && is_bool_expr(x),
        _ => false,
    }
}

/// e without the parentheses around it
pub(crate) fn strip_parens(e: &crate::parse::Expr) -> &crate::parse::Expr {
    match e {
        crate::parse::Expr::Paren(x) => strip_parens(x),
        e => e,
    }
}

/// A value as a literal: with its type's suffix when it has one (`255u8`), so that it keeps the type
pub(crate) fn typed_lit(v: i128, t: Option<It>, pos: crate::parse::Pos) -> crate::parse::Expr {
    use crate::parse::Expr;
    if t == Some(It::BOOL) {
        let text = if v == 0 { "false" } else { "true" };
        return Expr::Lit(text.to_string(), pos);
    }
    let sfx = t.map(|it| it.name()).unwrap_or("");
    // (a u128 past i128::MAX is held as a negative bit pattern: its literal is the unsigned value)
    if t.is_some_and(|it| it.bits == 128 && !it.signed) {
        return Expr::Lit(format!("{}{sfx}", v as u128), pos);
    }
    // (i128::MIN has no positive literal to negate)
    if v == i128::MIN {
        let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
        return Expr::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg("i128"), seg("MIN")], pos });
    }
    if v < 0 {
        Expr::Paren(Box::new(Expr::Unary("-".into(), Box::new(Expr::Lit(format!("{}{sfx}", -v), pos)), Default::default())))
    } else {
        Expr::Lit(format!("{v}{sfx}"), pos)
    }
}

/// e with the names bound in env (the latest binding of each) replaced by their values (typed literals)
/// Discriminants can name later variants of the same fieldless enum.
fn enum_discriminant_order(variants: &[VariantSyn], name: &str, line: usize) -> R<Option<Vec<usize>>> {
    if !variants.iter().any(|v| v.discr_src.contains("::"))
        || variants.iter().any(|v| v.kind != VariantKind::Unit)
    {
        return Ok(None);
    }

    let mut deps = vec![Vec::new(); variants.len()];
    let mut forward = false;
    for (i, variant) in variants.iter().enumerate() {
        if variant.discr_src.is_empty() {
            if variant.discr.is_none() && let Some(previous) = i.checked_sub(1) {
                deps[i].push(previous);
            }
            continue;
        }

        let source = &variant.discr_src;
        let tokens = crate::lexer::tokenize(source.as_bytes());
        let text = |(_, start, end)| &source[start..end];
        for (j, window) in tokens.windows(4).enumerate() {
            if window[0].0 != 0 || window[3].0 != 0
                || !matches!(text(window[0]), "Self") && text(window[0]) != name
                || text(window[1]) != ":" || text(window[2]) != ":"
                || j > 0 && text(tokens[j - 1]) == ":"
            {
                continue;
            }
            if let Some(dep) = variants.iter().position(|v| v.name == text(window[3])) {
                deps[i].push(dep);
                forward |= dep >= i;
            }
        }
    }
    if !forward {
        return Ok(None);
    }

    let mut pending: Vec<usize> = deps.iter().map(Vec::len).collect();
    let mut users = vec![Vec::new(); variants.len()];
    for (i, depends_on) in deps.into_iter().enumerate() {
        for dep in depends_on {
            users[dep].push(i);
        }
    }
    let mut order: Vec<usize> = (0..variants.len()).filter(|&i| pending[i] == 0).collect();
    let mut i = 0;
    while let Some(&variant) = order.get(i) {
        for &user in &users[variant] {
            pending[user] -= 1;
            if pending[user] == 0 {
                order.push(user);
            }
        }
        i += 1;
    }
    if let Some((i, _)) = pending.iter().enumerate().find(|&(i, &count)| count != 0 && !variants[i].discr_src.is_empty()) {
        let variant = &variants[i].name;
        return Err(format!("{line}:1: \u{6}discriminant {variant}\u{6}cycle detected when evaluating an enum discriminant (E0391)"));
    }
    Ok(Some(order))
}

fn const_bool_pattern(pattern: &crate::parse::Pat, value: bool) -> Option<bool> {
    use crate::parse::{Expr, Pat};
    match pattern {
        Pat::Wild => Some(true),
        Pat::Lit(expr) => match &**expr {
            Expr::Lit(text, _) if text == "true" => Some(value),
            Expr::Lit(text, _) if text == "false" => Some(!value),
            _ => None,
        },
        _ => None,
    }
}

fn const_scalar_pattern(pattern: &crate::parse::Pat) -> bool {
    use crate::parse::Pat;
    match pattern {
        Pat::Path(_) => true,
        Pat::Or(alternatives, _) => alternatives.iter().all(const_scalar_pattern),
        _ => const_bool_pattern(pattern, false).is_some(),
    }
}

fn subst_consts(e: &crate::parse::Expr, env: &[(String, i128, Option<It>, Option<crate::parse::Expr>)]) -> crate::parse::Expr {
    use crate::parse::Expr;
    let r = |x: &Expr| Box::new(subst_consts(x, env));
    match e {
        Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => {
            match env.iter().rev().find(|(n, ..)| *n == p.segs[0].name) {
                // (an untyped `let`: its expression, which takes the type of where it is used)
                Some((_, _, None, Some(x))) => Expr::Paren(Box::new(x.clone())),
                Some((_, v, t, _)) => typed_lit(*v, *t, p.pos),
                None => e.clone(),
            }
        }
        // (`Foo::X`: an earlier variant's discriminant, for an enum's discriminant)
        Expr::Path(None, p) if p.segs.len() == 2 && p.segs.iter().all(|s| s.args.is_empty()) && !env.is_empty() => {
            let n = format!("{}::{}", p.segs[0].name, p.segs[1].name);
            match env.iter().rev().find(|(x, ..)| *x == n) {
                Some((_, v, t, _)) => typed_lit(*v, *t, p.pos),
                None => e.clone(),
            }
        }
        Expr::Paren(x) => Expr::Paren(r(x)),
        Expr::Unary(op, x, s) => Expr::Unary(op.clone(), r(x), *s),
        Expr::Binary(op, a, b, s) => Expr::Binary(op.clone(), r(a), r(b), *s),
        Expr::Cast(x, t) => Expr::Cast(r(x), t.clone()),
        Expr::Call(f, args) => Expr::Call(f.clone(), args.iter().map(|a| subst_consts(a, env)).collect()),
        Expr::MethodCall(x, m, g, args, s) => Expr::MethodCall(r(x), m.clone(), g.clone(), args.iter().map(|a| subst_consts(a, env)).collect(), *s),
        Expr::Array(elements) => Expr::Array(elements.iter().map(|element| subst_consts(element, env)).collect()),
        Expr::Struct(path, fields, rest) => Expr::Struct(
            path.clone(), fields.iter().map(|(name, value)| (name.clone(), subst_consts(value, env))).collect(),
            rest.as_ref().map(|value| r(value)),
        ),
        Expr::Index(a, b, s) => Expr::Index(r(a), r(b), *s),
        Expr::Field(x, f, s) => Expr::Field(r(x), f.clone(), *s),
        Expr::If(c, t, els) => {
            let mut t = t.clone();
            for st in &mut t.stmts {
                if let crate::parse::Stmt::Expr(x, semi) = st {
                    *st = crate::parse::Stmt::Expr(subst_consts(x, env), *semi);
                }
            }
            Expr::If(r(c), t, els.as_ref().map(|x| r(x)))
        }
        Expr::Match(scrutinee, arms) if arms.iter().all(|arm| arm.guard.is_none() && const_scalar_pattern(&arm.pat)) => {
            let mut arms = arms.clone();
            for arm in &mut arms {
                arm.body = subst_consts(&arm.body, env);
            }
            Expr::Match(r(scrutinee), arms)
        }
        // (a nested block's own `let x` shadows an outer x from there on: `{ let x = 1u8; { let x = 255u8; x } }`)
        Expr::Block(l, u, b) => {
            let mut b = b.clone();
            let mut env: Vec<(String, i128, Option<It>, Option<Expr>)> = env.to_vec();
            for st in &mut b.stmts {
                match st {
                    crate::parse::Stmt::Expr(x, semi) => *st = crate::parse::Stmt::Expr(subst_consts(x, &env), *semi),
                    crate::parse::Stmt::Let(pat, ty, init, els, pos) => {
                        let init = init.as_ref().map(|x| subst_consts(x, &env));
                        if let crate::parse::Pat::Ident(_, _, n, _) = &*pat {
                            env.retain(|(x, ..)| x != n);
                        }
                        *st = crate::parse::Stmt::Let(pat.clone(), ty.clone(), init, els.clone(), *pos);
                    }
                    _ => {}
                }
            }
            Expr::Block(l.clone(), *u, b)
        }
        e => e.clone(),
    }
}

/// std has `impl From<a> for b` (b losslessly holds every a; `T: From<T>`)
pub fn prim_from(a: Ty, b: Ty) -> bool {
    use Ty::*;
    if a == b {
        return true;
    }
    match a {
        Bool => b.is_int(),
        Char => matches!(b, U32 | U64 | U128),
        U8 => matches!(b, U16 | U32 | U64 | U128 | Usize | I16 | I32 | I64 | I128 | Isize | F32 | F64 | Char),
        U16 => matches!(b, U32 | U64 | U128 | Usize | I32 | I64 | I128 | F32 | F64),
        U32 => matches!(b, U64 | U128 | I64 | I128 | F64),
        U64 => matches!(b, U128 | I128),
        I8 => matches!(b, I16 | I32 | I64 | I128 | Isize | F32 | F64),
        I16 => matches!(b, I32 | I64 | I128 | Isize | F32 | F64),
        I32 => matches!(b, I64 | I128 | F64),
        I64 => matches!(b, I128),
        F32 => matches!(b, F64),
        _ => false,
    }
}

/// the structs / enums a type alias's value names (by the program's index)
fn alias_structs(t: &TySyn, index: &FxMap<String, u32>, out: &mut Vec<u32>) {
    match t {
        TySyn::Named(n) => out.extend(index.get(n).copied()),
        TySyn::App(n, args) => {
            out.extend(index.get(n).copied());
            args.iter().for_each(|a| alias_structs(a, index, out));
        }
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) | TySyn::Assoc(i, _) => alias_structs(i, index, out),
        TySyn::Tuple(ts) | TySyn::FnPtr(ts) => ts.iter().for_each(|a| alias_structs(a, index, out)),
        _ => {}
    }
}

/// A trait object's first trait as written, without spaces or a path (`Obj<u8>` of `dyn m::Obj< u8 >`). Its auto
/// traits are not in it: a type of zustc's has none (`dyn Obj + Send` is `dyn Obj`, ast_types::tysyn)
fn dyn_first(d: &str) -> String {
    let first: String = d.split('+').next().unwrap_or(d).chars().filter(|c| !c.is_whitespace()).collect();
    let cut = first.find(|c: char| c == '<' || c == '(').unwrap_or(first.len());
    match first[..cut].rfind("::") {
        Some(i) => first[i + 2..].to_string(),
        None => first,
    }
}

impl Program {
    /// Whether the program's impl of trait t for the object `dyn tr` (its text) writes the object's lifetime (`impl X
    /// for dyn Obj<u8> + '_`): by the object as written for an impl with no parameters, by its trait's name for a
    /// generic one. Else it is for `dyn Obj + 'static`
    pub fn dyn_impl_writes_lt(&self, t: &str, tr: &str) -> bool {
        let first = dyn_first(tr);
        let name = first.split(|c: char| c == '(' || c == '<').next().unwrap_or(&first).trim().to_string();
        let key = |o: String| (t.to_string(), o);
        (self.dyn_impls_exact.contains(&key(first.clone())) && self.dyn_impls_lt.contains(&key(first))) || (self.dyn_impls.contains(&key(name.clone())) && self.dyn_impls_lt.contains(&key(name)))
    }

    /// The traits the program implements for the trait object `dyn tr` (its text) by an impl of its own (`impl
    /// MyTrait for dyn Tr {}`, generic or not): the candidates for a default method called through the object
    pub fn dyn_impl_traits(&self, tr: &str) -> Vec<&String> {
        if self.dyn_impls_exact.is_empty() && self.dyn_impls.is_empty() {
            return vec![];
        }
        let first = dyn_first(tr);
        let name = first.split(|c: char| c == '(' || c == '<').next().unwrap_or(&first).trim().to_string();
        self.dyn_impls_exact.iter().filter(|(_, o)| *o == first).chain(self.dyn_impls.iter().filter(|(_, o)| *o == name)).map(|(t, _)| t).collect()
    }
}

/// A bound that asks nothing of the type: `?Sized`, a lifetime (`'a`)
fn relaxed_bound(b: &str) -> bool {
    b.starts_with('?') || b.starts_with('\'')
}

/// E0185 / E0186: `fn foo(&self)` in the impl for the trait's `fn foo()`, or the other way round. s: the signature
/// with the receiver
#[cold]
fn receiver_mismatch(line: &str, m: &str, s: &FnSig, in_impl: bool) -> String {
    let recv = match s.params.first() {
        Some(Ty::Ref(false, _)) => "&self",
        Some(Ty::Ref(true, _)) => "&mut self",
        _ => "self",
    };
    if in_impl {
        format!("{line}method `{m}` has a `{recv}` declaration in the impl, but not in the trait (E0185)")
    } else {
        format!("{line}method `{m}` has a `{recv}` declaration in the trait, but not in the impl (E0186)")
    }
}

/// Program::builtin_static: std's own methods of a str (by reference)
const BUILTIN_STR: &[&str] = &[
    "len", "is_empty", "is_char_boundary", "as_bytes", "as_bytes_mut", "as_ptr", "as_mut_ptr", "get", "get_mut", "get_unchecked", "get_unchecked_mut", "split_at",
    "split_at_mut", "split_at_checked", "chars", "char_indices", "bytes", "split_whitespace", "split_ascii_whitespace", "lines", "encode_utf16", "contains", "starts_with", "ends_with",
    "find", "rfind", "split", "rsplit", "split_terminator", "rsplit_terminator", "split_inclusive", "splitn", "rsplitn", "split_once", "rsplit_once", "matches",
    "rmatches", "match_indices", "rmatch_indices", "trim", "trim_start", "trim_end", "trim_matches", "trim_start_matches", "trim_end_matches", "strip_prefix",
    "strip_suffix", "parse", "is_ascii", "eq_ignore_ascii_case", "make_ascii_uppercase", "make_ascii_lowercase", "escape_debug", "escape_default", "escape_unicode",
    "replace", "replacen", "to_lowercase", "to_uppercase", "repeat", "to_ascii_uppercase", "to_ascii_lowercase",
];

/// Program::builtin_static: std's own methods of a slice (by reference)
const BUILTIN_SLICE: &[&str] = &[
    "len", "is_empty", "first", "last", "split_first", "split_last", "get", "get_unchecked", "as_ptr", "as_ptr_range", "iter", "windows", "chunks", "chunks_exact",
    "rchunks", "rchunks_exact", "split_at", "split_at_checked", "split", "splitn", "rsplit", "rsplitn", "contains", "starts_with", "ends_with", "strip_prefix", "strip_suffix",
    "binary_search", "binary_search_by", "binary_search_by_key", "to_vec", "into_vec", "repeat", "concat", "join", "is_sorted", "is_sorted_by", "is_sorted_by_key",
    "partition_point", "is_ascii", "eq_ignore_ascii_case", "to_ascii_uppercase", "to_ascii_lowercase", "escape_ascii", "iter_mut",
];

#[cfg(test)]
mod subst_tests {
    use super::*;

    /// `[u8; N]` substituted with no argument for N keeps its length, as a type parameter with none keeps itself
    /// (block-buffer and the crates that use it panicked here, index out of bounds)
    #[test]
    fn const_len_without_its_argument_stays() {
        let p = Program::build_with(&[], &mut [], false, 0).unwrap();
        let t = Ty::Array(intern(Ty::U8), CONST_LEN_BASE);
        assert_eq!(p.subst(t, &[]), t);
        let t2 = Ty::Array(intern(Ty::U8), CONST_LEN_BASE + 1);
        assert_eq!(p.subst(t2, &[Ty::Array(intern(Ty::Unit), 4)]), t2);
        assert_eq!(p.subst(Ty::Array(intern(Ty::U8), CONST_LEN_BASE), &[Ty::Array(intern(Ty::Unit), 4)]), Ty::Array(intern(Ty::U8), 4));
    }

    #[test]
    fn braced_const_parameter_unifies_with_a_concrete_argument() {
        let header = |source: &str| {
            let file = crate::parse::parse_file(&format!("type Header = {source};")).unwrap();
            let crate::parse::ItemKind::Type(_, _, _, Some(ty)) = &file.items[0].kind else { unreachable!() };
            crate::ast_types::tysyn(ty, None).unwrap()
        };
        let generic = header("Number<{ N }, { N }>");
        let generics = ["N".to_string()];
        assert!(syn_unify(&generic, &generics, &header("Number<3, 3>"), &[], &mut vec![]));
        assert!(!syn_unify(&generic, &generics, &header("Number<3, 4>"), &[], &mut vec![]));
    }

    #[test]
    fn const_method_array_length() {
        let src = "
            type Word = u32;
            const BITS: usize = 8 * core::mem::size_of::<Word>();
            struct Set { mask: [Word; 0x80 / BITS] }
            impl Set {
                const fn contains(&self, byte: u8) -> bool {
                    let chunk = self.mask[byte as usize / BITS];
                    let mask = 1 << (byte as usize % BITS);
                    (chunk & mask) != 0
                }
                const fn negative(&self, number: i128) -> bool { number < 0 }
                const fn small(&self, number: u64) -> bool { number < 16 }
            }
            const CONTROLS: &Set = &Set { mask: [!0u32, 0, 0, 1 << (0x7fu32 % 32)] };
        ";
        let items = crate::lexer::split(src).unwrap();
        let mut sums = Vec::new();
        for it in &items {
            let owner = crate::ast_summary::owner_of(it, &sums);
            sums.push(crate::ast_summary::parse_and_summarize(src, it, owner.as_ref()).unwrap());
        }
        let p = Program::build_with(&items, &mut sums, false, items.len()).unwrap();
        let resolve_array = |expr: &str| {
            let file = crate::parse::parse_file(&format!("type Assert = [u8; {expr}];")).unwrap();
            let crate::parse::ItemKind::Type(_, _, _, Some(ty)) = &file.items[0].kind else { unreachable!() };
            p.resolve(&crate::ast_types::tysyn(ty, None)?)
        };
        for (expr, len) in [
            ("CONTROLS.contains(0x00) as usize", 1),
            ("CONTROLS.contains(0x20) as usize", 0),
            ("!CONTROLS.contains(0x7e) as usize", 1),
            ("!!CONTROLS.contains(0x20) as usize", 0),
            ("(CONTROLS.contains(0x7f)) as usize", 1),
        ] {
            assert_eq!(resolve_array(expr), Ok(Ty::Array(intern(Ty::U8), len)), "{expr}");
        }
        for expr in [
            "CONTROLS.contains(0x00)",
            "CONTROLS.contains(0x00) + 1",
            "CONTROLS.contains(0x00) as bool",
            "CONTROLS.contains(0x00) as i32",
            "CONTROLS.contains(0x00) as char as usize",
            "CONTROLS.contains(0x00) as *const () as usize",
            "CONTROLS.contains(0x80) as usize",
            "CONTROLS.contains(0x100) as usize",
            "CONTROLS.contains(0u16) as usize",
            "CONTROLS.contains(0f32) as usize",
            "CONTROLS.negative(170141183460469231731687303715884105728i128) as usize",
            "CONTROLS.small(1usize) as usize",
        ] {
            assert!(resolve_array(expr).is_err(), "{expr}");
        }
        assert_eq!(p.const_usize("2usize.pow(3)"), Ok(8));
    }
}
