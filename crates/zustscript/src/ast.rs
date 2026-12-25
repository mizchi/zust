//! zustscript's syntax tree. Every expression carries an id: the checker records what it resolved (callee kind,
//! types) in side tables keyed by it, and the JS emitter reads those tables. (A small stand-in for the typed IR the
//! design calls for: zust's acg has no such layer, it type-checks and records low-level instructions in one pass.)

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

pub type Id = u32;

/// Where the names are that the tree holds without a position. (An editor's questions need them, nothing else does)
#[derive(Default)]
pub struct Names {
    /// what the parser warns of
    pub warnings: Vec<(Pos, String)>,
    /// an expression's: a record literal's fields, a closure's parameters, the name after `::`, a `for`'s variable, the
    /// `let mut`s of a block, the continuations of a `handle`, an assigned local
    pub expr: HashMap<Id, Vec<Pos>>,
    /// by its start, a pattern's: the fields it names, or the variant after `Enum::`; and a JSX element's: its tag, its
    /// attributes, its closing tag
    pub pat: HashMap<Pos, Vec<Pos>>,
    /// a declaration's, by its `pos`
    pub item: HashMap<Pos, ItemNames>,
}

#[derive(Default)]
pub struct ItemNames {
    pub name: Pos,
    /// the generic parameters (an `impl`'s first)
    pub params: Vec<Pos>,
    /// a record's fields, an enum's variants, a function's parameters, an import's names
    pub members: Vec<Pos>,
}

/// A type as written
#[derive(Clone, Debug)]
pub enum TyS {
    /// `Int`, `Array<T>`, `Todo`, a generic parameter
    Name(String, Vec<TyS>, Pos),
    Tuple(Vec<TyS>),
    /// `{ x: f64, note?: String }`: the fields, which are optional (each with its `T`), and where
    Rec(Vec<(String, TyS, bool, Pos)>),
    /// `(id: i32) => ()`: the parameters, each with its name ("" when none is written), and the result
    Fn(Vec<(String, TyS)>, Box<TyS>),
    Unit,
}

#[derive(Clone, Debug)]
pub enum Lit {
    Int(i64),
    /// (the source text)
    Float(String),
    Str(String),
    Bool(bool),
    Unit,
}

#[derive(Clone, Debug)]
pub enum Pat {
    Wild,
    Bind(String, Pos),
    Lit(Lit, Id),
    Tuple(Vec<Pat>),
    /// (enum named by a path `Shape::Circle`, variant, sub-patterns)
    Variant(Option<String>, String, Vec<Pat>, Pos),
    /// `A | B(x)`: any of them (each binds the same names, of the same types)
    Or(Vec<Pat>),
    /// `Point { x, y: py, .. }`: a record's fields (`..`: the others are not looked at)
    Record(String, Vec<(String, Pat)>, bool, Pos),
}

/// An arm of a `match`: `pat if guard => body` (the guard sees the pattern's names)
#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}

impl Arm {
    pub fn new(pat: Pat, body: Expr) -> Arm {
        Arm { pat, guard: None, body }
    }
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub id: Id,
    pub pos: Pos,
    pub kind: EK,
}

#[derive(Clone, Debug)]
pub enum EK {
    Lit(Lit),
    Var(String),
    /// `Shape::Circle`
    Path(String, String),
    Call(Box<Expr>, Vec<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
    Field(Box<Expr>, String),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Un(&'static str, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    Match(Box<Expr>, Vec<Arm>),
    Block(Vec<Stmt>, Option<Box<Expr>>),
    Closure(Vec<(String, Option<TyS>)>, Box<Expr>),
    /// `Todo { ...t, done: true }`. The name is empty in one without (`{ x: 1 }`), until [`desugar_methods`] writes that
    /// of the type it was given
    Record(String, Vec<(String, Expr)>, Option<Box<Expr>>),
    Array(Vec<Expr>),
    Tuple(Vec<Expr>),
    Jsx(Box<Jsx>),
    /// `x = e` (`x += e` is `x = x + e`): only a local declared `let mut`
    Assign(String, Box<Expr>),
    /// `a[i] = e` is `a = SetAt(a, i, e)`: the array with that element replaced. Only the value of an `Assign` of the
    /// same local. The index is evaluated first, then `e`; then the local is read
    SetAt(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `while c { .. }`
    While(Box<Expr>, Box<Expr>),
    /// `for x in xs { .. }` / `for i in range(a, b) { .. }`
    For(String, Box<Expr>, Box<Expr>),
    /// `loop { .. }`: until a `break` (without one, it gives no value: it has any type)
    Loop(Box<Expr>),
    Break,
    Continue,
    /// `return e` / `return`: from the innermost function or closure (its result; `()` without a value)
    Return(Option<Box<Expr>>),
    /// `xs[i]` (i32 index; out of range is an error, in JS as in wasm)
    Index(Box<Expr>, Box<Expr>),
    /// `x as f64` (numeric conversions only: there is no implicit one)
    Cast(Box<Expr>, TyS),
    /// `perform Log("hi")`: an operation of an effect (an enum whose variants are `Op(Args) -> Result`)
    Perform(Option<String>, String, Vec<Expr>),
    /// `handle body { Log(s), k => .. }`: a deep handler; `k` resumes the body once
    Handle(Box<Expr>, Vec<HArm>),
    /// `` `hi ${name}, ${n}` ``: the literal parts (one more than the holes) and the holes (strings, numbers, bools)
    Interp(Vec<String>, Vec<Expr>),
    /// `await e`: the value of the `Promise<T>` `e` (in an `async fn` or an `async` closure)
    Await(Box<Expr>),
    /// `async (x) => e`: the closure inside, which gives a `Promise` of its body's value
    Async(Box<Expr>),
    /// `e?`: the value inside the `Result` / `Option` `e`; an `Err` / `None` is returned from the innermost function
    /// or closure as it is
    Try(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct HArm {
    pub variant: String,
    pub pats: Vec<Pat>,
    /// the continuation's name
    pub k: String,
    pub body: Expr,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub struct Jsx {
    /// "" for a fragment `<>..</>`
    pub tag: String,
    pub attrs: Vec<(String, Expr)>,
    pub children: Vec<JsxChild>,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub enum JsxChild {
    Text(String),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let(Pat, Option<TyS>, Expr),
    /// `let mut x = e;`: a local that can be assigned. Mutation stays local: records and arrays are immutable,
    /// and a closure cannot capture a mutable local, so a function stays pure from the outside
    LetMut(String, Option<TyS>, Expr),
    Expr(Expr),
}

/// A type that can cross the JS / wasm boundary (the signature of a `wasm fn`, in Rust's spelling)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WTy {
    I32,
    U32,
    I64,
    F32,
    F64,
    Bool,
    Unit,
    /// `&[f64]` / `&[i32]` / `&[u32]` / `&[i64]` (argument: copied into linear memory for the call)
    Slice(Elem),
    /// `&str` (argument: UTF-16 → UTF-8 into linear memory for the call)
    Str,
    /// `String` / `Vec<f64>` / ... (result: copied out, then freed by the glue)
    String,
    Vec(Elem),
    /// a result for a typed-array type (`F64Array` ..): copied out with `.slice()`
    TVec(Elem),
    /// A record or an enum of a `@wasm fn`'s signature: crosses as its scalar slots (no linear memory for an
    /// argument; a result is written to the glue's out area, 8 bytes a slot)
    Value(Box<VTy>),
    /// A JS function handed to wasm. `&dyn Fn(A) -> R` (false): borrowed for the call, the glue releases it when the
    /// call returns. `Box<dyn Fn(A) -> R>` (true): owned by the wasm side, released when Rust drops it.
    /// Arguments and result are scalars (i32 u32 f64 bool ()).
    Callback(Vec<WTy>, Box<WTy>, bool),
    /// A value that crosses as bytes in the format of zustscript-helper / zustscript_helper (a record holding a
    /// string or an array, an array of records, strings or arrays, an enum that does not fit the slots), its owned
    /// Rust type, and whether the Rust side takes it by reference (not Copy)
    Wire(Box<WS>, String, bool),
}

/// A type of a `native fn`'s signature, as Rust spells it: nothing crosses a boundary, so it is the value itself
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NTy {
    /// i32 u32 i64 f32 f64 bool ()
    Scalar(WTy),
    /// `&str` (true) / `String`
    Str(bool),
    /// `&[T]` (true) / `Vec<T>`
    Array(Box<NTy>, bool),
    /// (results only: std's, turned into the file's own `Option` / `Result` by the caller)
    Option(Box<NTy>),
    Result(Box<NTy>, Box<NTy>),
}

impl NTy {
    pub fn borrowed(&self) -> bool {
        matches!(self, NTy::Str(true) | NTy::Array(_, true))
    }

    /// Uses the prelude's `Option` / `Result`, by name
    pub fn prelude(&self, out: &mut Vec<&'static str>) {
        match self {
            NTy::Option(t) => {
                out.push("Option");
                t.prelude(out);
            }
            NTy::Result(t, e) => {
                out.push("Result");
                t.prelude(out);
                e.prelude(out);
            }
            _ => {}
        }
    }
}

impl std::fmt::Display for NTy {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            NTy::Scalar(WTy::Unit) => f.write_str("()"),
            NTy::Scalar(t) => f.write_str(&format!("{t:?}").to_lowercase()),
            NTy::Str(b) => f.write_str(if *b { "&str" } else { "String" }),
            NTy::Array(t, true) => write!(f, "&[{t}]"),
            NTy::Array(t, false) => write!(f, "Vec<{t}>"),
            NTy::Option(t) => write!(f, "Option<{t}>"),
            NTy::Result(t, e) => write!(f, "Result<{t}, {e}>"),
        }
    }
}

/// The schema of a value that crosses as bytes (helper/rust/src/lib.rs has the format)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WS {
    /// i32 u32 i64 f32 f64 bool
    Scalar(WTy),
    Str,
    Arr(Box<WS>),
    /// (Rust type, fields)
    Rec(String, Vec<(String, WS)>),
    /// An enum: its variant's index as a u32, then that variant's fields. Each variant: its Rust name, its
    /// JS tag, and its fields by JS name
    Enum { rt: String, held: Held, variants: Vec<(String, String, Vec<(String, WS)>)> },
}

/// How JS tells the variants of an enum that crosses to wasm
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// by the tag in this property
    Key(String),
    /// the value is the tag, a string
    Text,
    /// the prelude's `Option`: `None` is `undefined`, `Some(x)` is `x` (an `x` that may be one itself: in a box, see
    /// `$some` in js.rs)
    Option,
}

/// The shape of a value that crosses the boundary as slots
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VTy {
    /// i32 u32 i64 f64 bool
    Scalar(WTy),
    /// (Rust type, fields)
    Record(String, Vec<(String, VTy)>),
    /// (Rust type, how JS tells the variants, variants: Rust name, JS tag, fields by JS
    /// name): one i32 slot for the tag, then the slots of every variant's fields
    Enum(String, Held, Vec<(String, String, Vec<(String, VTy)>)>),
}

impl VTy {
    pub fn slots(&self) -> usize {
        match self {
            VTy::Scalar(_) => 1,
            VTy::Record(_, fs) => fs.iter().map(|f| f.1.slots()).sum(),
            VTy::Enum(_, _, vs) => 1 + vs.iter().flat_map(|v| v.2.iter()).map(|f| f.1.slots()).sum::<usize>(),
        }
    }
}

/// An element type of an array that crosses the boundary
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elem {
    I32,
    U32,
    I64,
    F32,
    F64,
}

impl Elem {
    pub fn parse(s: &str) -> Option<Elem> {
        Some(match s {
            "i32" => Elem::I32,
            "u32" => Elem::U32,
            "i64" => Elem::I64,
            "f32" => Elem::F32,
            "f64" => Elem::F64,
            _ => return None,
        })
    }
    /// (Rust type, JS typed array, size in bytes)
    pub fn info(self) -> (&'static str, &'static str, usize) {
        match self {
            Elem::I32 => ("i32", "Int32Array", 4),
            Elem::U32 => ("u32", "Uint32Array", 4),
            Elem::I64 => ("i64", "BigInt64Array", 8),
            Elem::F32 => ("f32", "Float32Array", 4),
            Elem::F64 => ("f64", "Float64Array", 8),
        }
    }
}

/// A property or a method of an `extern type`, and its name in JS
#[derive(Clone, Debug)]
pub enum Member {
    /// `status: i32` / `text: String = "textContent"`: read with `x.status`
    Prop { name: String, ty: TyS, js: String, pos: Pos },
    /// `fn json() -> Promise<Json>;` / `fn set(k: String, v: String) = "setItem";`: called with `x.json()`. A JS name
    /// that ends with `=` (`"textContent="`) assigns that property to the one argument
    Method { name: String, args: Vec<TyS>, ret: TyS, js: String, pos: Pos },
}

/// Where a record read from TS comes from
#[derive(Clone, Debug)]
pub struct TsFrom {
    /// the TS file (canonical)
    pub path: std::path::PathBuf,
    pub exported: bool,
    /// each member as the TS file writes it (`readonly tags: string[]`): a type the file does not export is declared
    /// again in the `.d.ts` with these, so it is the same type to TS
    pub members: Vec<String>,
    /// the fields TS may hold a `null` in (`zip?: string | null`): (the variant, or "" of a record; the field in JS, or
    /// "" of another name for a type)
    pub nulls: Vec<(String, String)>,
    /// an enum's union as the file writes it (`"draft" | "published"`), for the same
    pub text: String,
    /// an enum's values in JS: TS's, not zustscript's `{ TAG, _0 }`
    pub repr: Option<TsEnum>,
    /// a type of another zustscript module: that module's file (canonical). `path` is then the specifier of its JS
    /// from the module that uses the type (`./lib/leaf.js`), written again at each import
    pub zsc: Option<std::path::PathBuf>,
}

/// How the values of an enum look in JS: TS's own for one read from a TS union, what an enum of ours says (variants.rs)
#[derive(Clone, Debug, PartialEq)]
pub struct TsEnum {
    /// the tag field (`kind`); None: a union of string literals, each value its tag
    pub key: Option<String>,
    /// each variant's tag (`"circle"`)
    pub tags: Vec<String>,
    /// each variant's fields by name, in order (`r` for `Circle(f64)`)
    pub fields: Vec<Vec<String>>,
}

/// `@js` / `@native`: the one side a function runs on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only {
    Js,
    Native,
}

/// A function imported from another zustscript module
#[derive(Clone, Debug)]
pub struct ZscFn {
    /// the module's file (canonical)
    pub file: std::path::PathBuf,
    /// it runs in native code only
    pub native: bool,
}

impl Item {
    pub fn only(&self) -> Option<Only> {
        if let Item::Fn { only, .. } = self { *only } else { None }
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    /// (`from`: read from a TS file by an `import type`, see tsimport.rs)
    /// (`optional`: the fields written `note?: T`: an `Option<T>` a literal may leave out)
    Record { name: String, params: Vec<String>, fields: Vec<(String, TyS)>, optional: Vec<String>, pos: Pos, from: Option<TsFrom> },
    /// `type OnToggle = (id: i32) => ()`: another name for a type that is not a record's fields (those are a type of their own)
    Alias { name: String, params: Vec<String>, ty: TyS, pos: Pos, from: Option<TsFrom> },
    /// `import type { User, Post } from "./model.ts";` (replaced by the records before checking, see tsimport.rs)
    /// `import { greet, Shape } from "./lib.zsc";` (`values`: functions too; replaced by the types and `extern`s of
    /// the other module before checking, see zscimport.rs)
    ImportType { names: Vec<(String, Pos)>, from: String, values: bool, pos: Pos },
    /// (a variant with `-> R` is an effect operation)
    Enum { name: String, params: Vec<String>, variants: Vec<(String, Vec<TyS>, Option<TyS>)>, pos: Pos, from: Option<TsFrom>, shape: Option<crate::variants::Shape> },
    /// (bounds: `T: Num` / `T: Integer` / `T: Float`; a function with one is monomorphized per numeric type)
    /// (`wasm`: written `@wasm fn`: lowered to Rust and compiled to wasm, see lower.rs)
    /// (`simd`: written `@simd fn`: an array kernel vectorized with v128, see simd.rs)
    /// (`relaxed`: `@simd(relaxed)`: relaxed SIMD allowed: fused multiply-add, relaxed min / max)
    /// (`is_async`: written `async fn`: its callers get a `Promise<T>` of its result `T`, and its body may `await`)
    /// (`only`: written `@js fn` / `@native fn`: it runs only there, see target.rs)
    Fn { name: String, public: bool, wasm: bool, simd: bool, only: Option<Only>, relaxed: bool, is_async: bool, generics: Vec<String>, bounds: Vec<(String, String)>, args: Vec<(String, TyS)>, ret: Option<TyS>, body: Expr, pos: Pos },
    /// `extern "react" fn useState<T>(init: T) -> (T, (next: T) => ()) = "useState";`
    /// (`zsc`: Some: an `export fn` of another zustscript module (zscimport.rs): its values are zustscript's, not converted
    /// as JS's are)
    Extern { name: String, module: Option<String>, generics: Vec<String>, args: Vec<TyS>, ret: TyS, js: String, pos: Pos, zsc: Option<ZscFn> },
    /// `extern type Response;` / `extern "react" type RefObject<T>;` / `extern type El = "HTMLElement" { .. }`: a JS
    /// value zustscript does not look inside, with the properties and methods declared for it. `ts`: its name in
    /// TS (and in JS, for a module's: the name imported)
    /// (`origin`: the .zsc file that declares it, when it came from another module: one declaration reached through
    /// two imports is the same type)
    ExternType { name: String, module: Option<String>, params: Vec<String>, ts: String, members: Vec<Member>, pos: Pos, origin: Option<std::path::PathBuf> },
    /// `wasm fn` (the text is the whole Rust function, handed to zustc; it starts at `at`)
    WasmFn { name: String, public: bool, args: Vec<(String, WTy)>, ret: WTy, text: String, pos: Pos, at: Pos },
    /// `wasm { .. }`: Rust items for the wasm side only (helpers, structs), and where the text starts
    WasmRaw(String, Pos),
    /// `native fn f(p: &str) -> Result<String, String> { .. }`: Rust that only native code calls (it may use the OS).
    /// The text starts at `at` (None: it is a standard module's, not the file's)
    NativeFn { name: String, public: bool, args: Vec<(String, NTy)>, ret: NTy, text: String, pos: Pos, at: Option<Pos> },
    /// `native { .. }`: Rust items the `native fn`s use, and where the text starts
    NativeRaw(String, Pos),
}

/// The prelude's types, which a file uses without declaring them: `enum Option<T> { None, Some(T) }` and
/// `enum Result<T, E> { Ok(T), Err(E) }` (ordinary enums otherwise: the same JS, `.d.ts` and Rust as if declared)
/// (name, type parameters, variants with their fields' types)
pub type PreludeType = (&'static str, &'static [&'static str], &'static [(&'static str, &'static [&'static str])]);
pub const PRELUDE: &[PreludeType] = &[("Option", &["T"], &[("None", &[]), ("Some", &["T"])]), ("Result", &["T", "E"], &[("Ok", &["T"]), ("Err", &["E"])])];

/// A prelude type is at line 0 (no source line is)
pub fn is_prelude(pos: Pos) -> bool {
    pos.line == 0
}

/// Does `variants` declare the prelude type `name` as the prelude does (a file written before the prelude)
pub fn prelude_shaped(name: &str, params: &[String], variants: &[(String, Vec<TyS>, Option<TyS>)]) -> bool {
    let Some((_, ps, vs)) = PRELUDE.iter().find(|p| p.0 == name) else { return false };
    params.len() == ps.len()
        && variants.len() == vs.len()
        && variants.iter().zip(vs.iter()).all(|((v, ts, r), (pv, pts))| {
            v == pv
                && r.is_none()
                && ts.len() == pts.len()
                && ts.iter().zip(pts.iter()).all(|(t, pt)| matches!(t, TyS::Name(n, a, _) if a.is_empty() && Some(n) == ps.iter().position(|p| p == pt).map(|k| &params[k])))
        })
}

/// Is the enum `name` of a file the prelude's (or the same)
pub fn prelude_enum(items: &[Item], name: &str) -> bool {
    items.iter().any(|it| matches!(it, Item::Enum { name: n, params, variants, .. } if n == name && prelude_shaped(name, params, variants)))
}

/// The items with the prelude's types in front, each unless the file declares a type of its name, or a variant of
/// another enum takes one of its variants' names (variant names are unique in a file: that enum keeps its own)
pub fn with_prelude(items: Vec<Item>) -> Vec<Item> {
    let p0 = Pos { line: 0, col: 0 };
    let mut out = vec![];
    for (name, ps, vs) in PRELUDE {
        let taken = items.iter().any(|it| match it {
            Item::Record { name: n, .. } | Item::Alias { name: n, .. } => n == name,
            Item::Enum { name: n, variants, .. } => n == name || variants.iter().any(|v| vs.iter().any(|pv| pv.0 == v.0)),
            _ => false,
        });
        if taken {
            continue;
        }
        let params: Vec<String> = ps.iter().map(|p| p.to_string()).collect();
        let variants = vs.iter().map(|(v, ts)| (v.to_string(), ts.iter().map(|t| TyS::Name(t.to_string(), vec![], p0)).collect(), None)).collect();
        out.push(Item::Enum { name: name.to_string(), params, variants, pos: p0, from: None, shape: None });
    }
    out.extend(items);
    out
}

/// Each expression in `e`, children first, mutably
pub fn each_expr_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match &mut e.kind {
        EK::Lit(_) | EK::Var(_) | EK::Path(..) | EK::Break | EK::Continue | EK::Return(None) => {}
        EK::Call(c, args) => {
            each_expr_mut(c, f);
            args.iter_mut().for_each(|a| each_expr_mut(a, f));
        }
        EK::Method(r, _, args) => {
            each_expr_mut(r, f);
            args.iter_mut().for_each(|a| each_expr_mut(a, f));
        }
        EK::Field(x, _) | EK::Un(_, x) | EK::Cast(x, _) | EK::Assign(_, x) | EK::Loop(x) | EK::Return(Some(x)) | EK::Await(x) | EK::Async(x) | EK::Try(x) => each_expr_mut(x, f),
        EK::Bin(_, a, b) | EK::While(a, b) | EK::For(_, a, b) | EK::Index(a, b) => {
            each_expr_mut(a, f);
            each_expr_mut(b, f);
        }
        EK::SetAt(a, i, v) => {
            each_expr_mut(i, f);
            each_expr_mut(v, f);
            each_expr_mut(a, f);
        }
        EK::If(c, t, el) => {
            each_expr_mut(c, f);
            each_expr_mut(t, f);
            if let Some(x) = el {
                each_expr_mut(x, f);
            }
        }
        EK::Match(s, arms) => {
            each_expr_mut(s, f);
            for a in arms {
                if let Some(g) = &mut a.guard {
                    each_expr_mut(g, f);
                }
                each_expr_mut(&mut a.body, f);
            }
        }
        EK::Block(stmts, tail) => {
            for s in stmts {
                match s {
                    Stmt::Let(_, _, x) | Stmt::LetMut(_, _, x) | Stmt::Expr(x) => each_expr_mut(x, f),
                }
            }
            if let Some(t) = tail {
                each_expr_mut(t, f);
            }
        }
        EK::Closure(_, b) => each_expr_mut(b, f),
        EK::Record(_, fs, base) => {
            fs.iter_mut().for_each(|x| each_expr_mut(&mut x.1, f));
            if let Some(b) = base {
                each_expr_mut(b, f);
            }
        }
        EK::Array(xs) | EK::Tuple(xs) | EK::Interp(_, xs) | EK::Perform(_, _, xs) => xs.iter_mut().for_each(|x| each_expr_mut(x, f)),
        EK::Jsx(j) => jsx_mut(j, f),
        EK::Handle(b, arms) => {
            each_expr_mut(b, f);
            arms.iter_mut().for_each(|a| each_expr_mut(&mut a.body, f));
        }
    }
    f(e);
}

fn jsx_mut(j: &mut Jsx, f: &mut dyn FnMut(&mut Expr)) {
    j.attrs.iter_mut().for_each(|a| each_expr_mut(&mut a.1, f));
    for c in &mut j.children {
        if let JsxChild::Expr(x) = c {
            each_expr_mut(x, f);
        }
    }
}

/// After checking: a method call of an `impl`'s function, `p.len()`, becomes the call `Point$len(p)`, and
/// `Point::origin` the name `Point$origin`, so the JS and the Rust write them as any call. And a value given to an
/// optional field as it is, `note: "x"`, becomes `Some("x")`
pub fn desugar_methods(items: &mut [Item], info: &mut crate::check::Info) {
    let mut next = 0;
    for it in items.iter_mut() {
        if let Item::Fn { body, .. } = it {
            each_expr_mut(body, &mut |e| next = next.max(e.id + 1));
        }
    }
    // (`{ x, y }` as a pattern: of the type of what it takes apart)
    fn name_pat(p: &mut Pat, info: &crate::check::Info) {
        match p {
            Pat::Record(n, fs, _, pos) => {
                if n.is_empty()
                    && let Some(t) = info.pat_rec.get(pos)
                {
                    n.clone_from(t);
                }
                fs.iter_mut().for_each(|f| name_pat(&mut f.1, info));
            }
            Pat::Tuple(ps) | Pat::Variant(_, _, ps, _) | Pat::Or(ps) => ps.iter_mut().for_each(|p| name_pat(p, info)),
            _ => {}
        }
    }
    for it in items.iter_mut() {
        let Item::Fn { body, .. } = it else { continue };
        each_expr_mut(body, &mut |e| {
            match &mut e.kind {
                _ if info.pat_rec.is_empty() => {}
                EK::Block(ss, _) => ss.iter_mut().for_each(|s| if let Stmt::Let(p, ..) = s { name_pat(p, info) }),
                EK::Match(_, arms) => arms.iter_mut().for_each(|a| name_pat(&mut a.pat, info)),
                EK::Handle(_, arms) => arms.iter_mut().for_each(|a| a.pats.iter_mut().for_each(|p| name_pat(p, info))),
                _ => {}
            }
            if let Some((fname, ft)) = info.method_fn.remove(&e.id) {
                let EK::Method(recv, _, args) = std::mem::replace(&mut e.kind, EK::Break) else { unreachable!() };
                let id = next;
                next += 1;
                info.callee.insert(id, crate::check::Callee::Fn);
                info.callee.remove(&e.id);
                if let Some(t) = info.inst.remove(&e.id) {
                    info.inst.insert(id, t);
                }
                if let Some(t) = info.rust_inst.remove(&e.id) {
                    info.rust_inst.insert(id, t);
                }
                info.ty.insert(id, ft);
                let callee = Expr { id, pos: e.pos, kind: EK::Var(fname) };
                e.kind = EK::Call(Box::new(callee), std::iter::once(*recv).chain(args).collect());
            } else if let EK::Path(tn, c) = &e.kind
                && matches!(info.callee.get(&e.id), Some(crate::check::Callee::Fn))
            {
                e.kind = EK::Var(format!("{tn}${c}"));
            }
            // (`Stats { ...s }` of a record without a name: the fields one by one, read before those written are evaluated)
            if let Some(names) = info.spread.remove(&e.id) {
                let EK::Record(_, fs, base) = &mut e.kind else { unreachable!() };
                let b = base.take().unwrap();
                for (k, (f, t)) in names.into_iter().enumerate() {
                    let (from, id) = (next, next + 1);
                    next += 2;
                    info.ty.insert(from, info.ty[&b.id].clone());
                    info.callee.insert(from, info.callee[&b.id].clone());
                    info.ty.insert(id, t);
                    let x = Expr { id: from, pos: b.pos, kind: b.kind.clone() };
                    fs.insert(k, (f.clone(), Expr { id, pos: b.pos, kind: EK::Field(Box::new(x), f) }));
                }
            }
            if let EK::Record(n, ..) = &mut e.kind
                && n.is_empty()
                && let Some(crate::check::Ty::Named(t, _)) = info.ty.get(&e.id)
            {
                n.clone_from(t);
            }
            if info.implicit_some.remove(&e.id) {
                let (id, some) = (next, next + 1);
                next += 2;
                let t = crate::check::Ty::Named("Option".into(), vec![info.ty[&e.id].clone()]);
                info.ty.insert(id, t);
                info.callee.insert(some, crate::check::Callee::Variant("Option".into()));
                let pos = e.pos;
                let x = std::mem::replace(e, Expr { id, pos, kind: EK::Break });
                e.kind = EK::Call(Box::new(Expr { id: some, pos, kind: EK::Var("Some".into()) }), vec![x]);
            }
        });
    }
}

/// An `|` somewhere in the pattern
pub fn has_or(p: &Pat) -> bool {
    match p {
        Pat::Or(_) => true,
        Pat::Tuple(ps) | Pat::Variant(_, _, ps, _) => ps.iter().any(has_or),
        Pat::Record(_, fs, _, _) => fs.iter().any(|f| has_or(&f.1)),
        Pat::Wild | Pat::Bind(..) | Pat::Lit(..) => false,
    }
}
