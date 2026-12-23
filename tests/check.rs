//! check (LSP diagnostics) does not stop on errors and returns the diagnostics of all fns
use zustc::{Options, Session};

#[test]
fn higher_ranked_reference_comparison_uses_the_exact_rhs() {
    let source = r#"
fn compare<T>(left: &str, right: &T) -> bool
where for<'a> &'a str: PartialEq<T>,
{
    left == *right
}
struct Text(&'static str);
impl<T> PartialEq<T> for Text
where for<'a> &'a str: PartialEq<T>,
{
    fn eq(&self, other: &T) -> bool { self.0 == *other }
}
fn main() {}
"#;
    let check = |src: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(src);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let different_rhs = source.replace("compare<T>(left: &str, right: &T)", "compare<T, U>(left: &str, right: &U)");
    let diagnostics = check(&different_rhs);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types")), "{diagnostics:?}");
    let static_only = source.replace("for<'a> &'a str: PartialEq<T>", "&'static str: PartialEq<T>");
    let diagnostics = check(&static_only);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types") || d.msg.contains("lifetime")), "{diagnostics:?}");

    let through_alias = source.replace("&'a str: PartialEq<T>", "TextRef<'a>: PartialEq<T>");
    let universal_alias = format!("type TextRef<'a> = &'a str;\n{through_alias}");
    let diagnostics = check(&universal_alias);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let static_alias = format!("type TextRef<'a> = &'static str;\n{through_alias}");
    let diagnostics = check(&static_alias);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types") || d.msg.contains("lifetime")), "{diagnostics:?}");

    for operator in ["==", "!="] {
        let const_comparison = source.replace("fn compare", "const fn compare").replace("left == *right", &format!("left {operator} *right"));
        let diagnostics = check(&const_comparison);
        assert!(diagnostics.iter().any(|d| d.msg.contains("E0015")), "{diagnostics:?}");
    }
}

#[test]
fn item_compile_error_reports_its_message_at_the_macro_name() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let direct = check("compile_error!(\"custom text from compile_error\");\nfn main() {}\n");
    assert_eq!(direct.len(), 1, "{direct:?}");
    assert_eq!((direct[0].line, direct[0].col, direct[0].msg.as_str()), (1, 1, "custom text from compile_error"));

    let expanded = check("macro_rules! need { () => { compile_error!(\"from a macro\"); } }\nneed!();\nfn main() {}\n");
    assert_eq!(expanded.len(), 1, "{expanded:?}");
    assert_eq!((expanded[0].line, expanded[0].col, expanded[0].msg.as_str()), (1, 29, "from a macro"));

    for spelling in ["compile_error", "std::compile_error", "core :: r#compile_error"] {
        let source = format!(
            "macro_rules! need {{ () => {{ {spelling}!(r#\"cannot infer from here\"#); }} }}\nneed!();\nfn main() {{}}\n"
        );
        let raw = check(&source);
        assert_eq!(raw.len(), 1, "{spelling}: {raw:?}");
        assert_eq!((raw[0].line, raw[0].col, raw[0].msg.as_str()), (1, 29, "cannot infer from here"), "{spelling}");
    }

    let concat = check("std::compile_error!(concat!(\"part \", \"two\"),);\nfn main() {}\n");
    assert_eq!(concat.len(), 1, "{concat:?}");
    assert_eq!((concat[0].line, concat[0].col, concat[0].msg.as_str()), (1, 1, "part two"));

    let disabled = check("#[cfg(any())]\ncompile_error!(\"disabled\");\nfn main() {}\n");
    assert!(disabled.is_empty(), "{disabled:?}");
}

#[test]
fn imports_of_keywords_and_std_crates_resolve_as_rustc_does() {
    let check = |edition: u16, source: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    let first = |edition: u16, source: &str| check(edition, source).first().map(|d| (d.line, d.col, d.msg.clone()));
    // (E0433: a global path cannot start with a keyword, in a `use` or not)
    for (edition, source, col, kw) in [
        (2021, "struct S;\nmod m {\n    use ::super::S;\n}\nfn main() {}\n", 11, "super"),
        (2015, "fn f() {}\nmod m {\n    fn g() { ::crate::f(); }\n}\nfn main() {}\n", 16, "crate"),
        (2021, "struct S;\nmod m {\n    fn g() { let _: ::super::S = todo!(); }\n}\nfn main() {}\n", 23, "super"),
    ] {
        assert_eq!(first(edition, source), Some((3, col, format!("global paths cannot start with `{kw}` (E0433)"))), "{source}");
    }
    let global_std = "macro_rules! mk { () => { ::std::vec::Vec::<u8>::new() } }\nfn g(x: ::std::string::String) -> usize { x.len() }\nfn main() { let v: Vec<u8> = mk!(); let _ = (v, g(String::new())); }\n";
    assert!(check(2021, global_std).is_empty(), "{:?}", check(2021, global_std));

    // (E0365: a module re-exported by `self` / `super` wider than it is declared)
    let reexports = [
        ("mod foo { pub mod bar { pub use self::super as p; } }\nfn main() {}\n", 33, "`super` is only public within the crate, and cannot be re-exported outside"),
        ("mod foo { pub use self::{self as t}; }\nfn main() {}\n", 26, "`self` is only public within the crate, and cannot be re-exported outside"),
        ("mod foo { mod inner {} pub use self::inner::{self as t}; }\nfn main() {}\n", 46, "`self` is private, and cannot be re-exported"),
        ("mod a { pub mod b { pub use super::{self as up}; } }\npub use a::b::up;\nfn main() {}\n", 37, "`self` is only public within the crate, and cannot be re-exported outside"),
    ];
    for (source, col, msg) in reexports {
        assert_eq!(first(2021, source), Some((1, col, format!("{msg} (E0365)"))), "{source}");
    }
    for source in [
        "pub mod foo { pub use self::{self as this}; }\nfn main() {}\n",
        "mod foo { pub(crate) use self::{self as this}; }\nfn main() {}\n",
        "pub mod a { pub use super as root; pub use crate::{self as root2}; }\nfn main() {}\n",
        "pub mod a { pub mod b { pub use super::super as root; pub use self::super::{self as a}; } }\nfn main() {}\n",
        "mod foo { pub mod inner {} pub use self::inner::{self as t}; }\nfn main() {}\n",
    ] {
        assert!(check(2021, source).is_empty(), "{source}: {:?}", check(2021, source));
    }

    // (edition 2015's `use` paths start at the crate root: `core` is there only by an `extern crate` or `#![no_std]`)
    let core = "use core::mem;\nfn main() { let _ = mem::size_of::<u8>(); }\n";
    assert_eq!(first(2015, core), Some((1, 1, "unresolved import `core` (E0432)".to_string())));
    // (an `extern crate` binds its name where it is, and only a crate there is: not another module's, not a missing one)
    for (edition, source, line, name) in [
        (2015, "mod a {\n    extern crate alloc;\n    use alloc::vec::Vec;\n    pub fn f() -> Vec<u8> { Vec::new() }\n}\nfn main() { let _ = a::f(); }\n", 3, "alloc"),
        (2015, "fn main() {\n    extern crate core;\n    use core::mem;\n    let _ = mem::size_of::<u8>();\n}\n", 3, "core"),
    ] {
        assert!(first(edition, source).is_some_and(|d| d.0 == line && d.2.contains(&format!("unresolved import `{name}`"))), "{source}: {:?}", check(edition, source));
    }
    // An extern crate alias resolves the original crate before importing it.
    let alias = "extern crate fake_crate as extra;\nfn main() {}\n";
    assert_eq!(first(2021, alias), Some((1, 1, "can't find crate for `fake_crate` (E0463)".into())));
    for (edition, source) in [
        (2018, core.to_string()),
        (2015, format!("extern crate core;\n{core}")),
        (2015, format!("#![no_std]\n{core}")),
        (2015, "extern crate alloc;\nuse alloc::vec::Vec;\nfn main() { let v: Vec<u8> = Vec::new(); let _ = v; }\n".to_string()),
        (2021, "extern crate alloc;\nuse alloc::vec::Vec;\nfn main() { let v: Vec<u8> = Vec::new(); let _ = v; }\n".to_string()),
        // (an `extern crate`'s `#[macro_use]`, its macros invoked: no attribute of the next item, under `deny(unused)`)
        (2021, "#![deny(warnings)]\n#[macro_use]\nextern crate core;\nfn main() { assert!(true); }\n".to_string()),
        (2015, "#![deny(unused)]\n#[macro_use] extern crate alloc;\nstruct S;\nfn main() { let v = vec![S]; let _ = v; }\n".to_string()),
        (2021, "#![deny(unused)]\n#[macro_use]\nextern crate core;\n#[derive(Debug, Clone)]\nstruct S;\nfn main() { let _ = S.clone(); }\n".to_string()),
        (2021, "#![deny(unused)]\n#[macro_use]\nextern crate core;\n#[cfg_attr(all(), derive(Clone))]\nstruct S;\nfn main() { let _ = S; }\n".to_string()),
    ] {
        assert!(check(edition, &source).is_empty(), "{edition} {source}: {:?}", check(edition, &source));
    }
    // (unused_extern_crates, in the `unused` group: an `extern crate` of std's that nothing needs)
    for (edition, source, msg) in [
        (2018, "#![deny(unused)]\nextern crate core;\nuse core::mem;\nfn main() { mem::drop(1); }\n", "unused extern crate"),
        (2015, "#![deny(unused_extern_crates)]\nextern crate alloc;\nfn main() {}\n", "unused extern crate"),
        (2018, "#![deny(unused)]\nextern crate std;\nfn main() {}\n", "`extern crate` is not idiomatic in the new edition"),
    ] {
        assert_eq!(first(edition, source), Some((2, 1, msg.to_string())), "{source}");
    }
    for (edition, source) in [
        (2018, "#![deny(unused)]\nextern crate alloc;\nmod m { pub use alloc::vec::Vec; }\nfn main() { let _ = m::Vec::<u8>::new(); }\n"),
        (2015, "#![deny(unused)]\nextern crate core;\nuse core::mem;\nfn main() { mem::drop(1); }\n"),
        (2018, "#![deny(warnings)]\nextern crate core;\nfn main() {}\n"),
    ] {
        assert!(check(edition, source).is_empty(), "{edition} {source}: {:?}", check(edition, source));
    }
    // (an `extern crate`'s `#[macro_use]` that brings none of the macros the program invokes)
    for source in [
        "#![deny(unused)]\n#[macro_use]\nextern crate core;\nfn main() { println!(\"x\"); }\n",
        "#![deny(unused)]\n#[macro_use(panic, assert)]\nextern crate core;\nfn main() { if false { panic!() } }\n",
    ] {
        assert_eq!(first(2021, source).map(|d| (d.0, d.2)), Some((2, "unused `#[macro_use]` import".to_string())), "{source}");
    }
    // (on an item that is not one, still `unused_attributes`)
    let misplaced = "#![deny(unused)]\n#[macro_use]\nfn f() {}\nfn main() { f(); }\n";
    assert_eq!(first(2021, misplaced).map(|d| d.2), Some("the `macro_use` attribute cannot be used on functions".to_string()));
}

#[test]
fn unused_io_trait_imports_and_the_test_harness() {
    let check = |test: bool, source: &str| {
        let source = if test { zustc::test_harness::apply(source) } else { source.to_string() };
        Session::new(Options { edition: 2021, jobs: 1, test, ..Options::default() }).check(&source)
    };
    // (std's io traits: unused when nothing names the trait or a method of it)
    let unused = "#![deny(unused_imports)]\nuse std::io::BufRead;\nfn main() { println!(\"x\"); }\n";
    for test in [false, true] {
        let diagnostics = check(test, unused);
        assert!(diagnostics.first().is_some_and(|d| d.line == 2 && d.msg == "unused import: `std::io::BufRead`"), "{test}: {diagnostics:?}");
    }
    for source in [
        unused.replace("println!(\"x\")", "for l in std::io::stdin().lock().lines() { let _ = l; }"),
        unused.replace("BufRead;", "Write;").replace("println!(\"x\")", "std::io::stdout().flush().unwrap()"),
        unused.replace("BufRead;", "Write as _W;").replace("println!(\"x\")", "std::io::stdout().flush().unwrap()"),
        unused.replace("fn main()", "fn f<R: BufRead>(_r: R) {}\nfn main()"),
        unused.replace("BufRead;", "{self, Write};").replace("println!(\"x\")", "writeln!(io::stdout(), \"x\").unwrap()"),
    ] {
        assert!(check(false, &source).is_empty(), "{source}: {:?}", check(false, &source));
    }
    // (`--test`'s harness calls each test by its path, past the privacy of its module)
    let tests = "fn a() -> i32 { 1 }\nmod tests {\n    use super::a;\n    #[test]\n    fn adds() { assert_eq!(a(), 1); }\n    mod inner { #[test] fn deeper() {} }\n}\nfn main() {}\n";
    assert!(check(true, tests).is_empty(), "{:?}", check(true, tests));
    let private = "mod a { fn f() {} }\nfn main() { a::f(); }\n";
    assert!(check(true, private).first().is_some_and(|d| d.msg.contains("function `f` is private (E0603)")), "{:?}", check(true, private));
}

#[test]
fn into_option_infers_the_payload_of_none_when_unique() {
    let source = r#"
struct Id;
fn accept(parent: impl Into<Option<Id>>) {
    let _ = parent.into();
}
fn main() { accept(None); }
"#;
    let check = |text: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let ambiguous = source.replace("Into<Option<Id>>", "Into<Option<Option<Id>>>");
    let diagnostics = check(&ambiguous);
    assert!(diagnostics.iter().any(|d| d.msg.contains("type annotations needed")), "{diagnostics:?}");
}

#[test]
fn function_pointer_associated_types_infer_borrowed_tuple_arguments() {
    let source = r#"
#[derive(Clone)]
struct Text(usize);
impl From<&str> for Text {
    fn from(text: &str) -> Self { Text(text.len()) }
}

trait Signature {
    type Return;
}
trait Signature1: Signature {
    type Arg1;
    fn call1(&self, value: &Self::Arg1) -> Self::Return;
}

impl<A, R> Signature for fn(A) -> R {
    type Return = R;
}
impl<A: Clone, R> Signature1 for fn(A) -> R {
    type Arg1 = A;
    fn call1(&self, value: &A) -> R { self(value.clone()) }
}

struct Function<F>(F);
trait Arguments<F: Signature> {
    fn apply(self, function: &Function<F>) -> F::Return;
}
impl<A: Clone, R, F: Signature1<Arg1 = A, Return = R>> Arguments<F> for (&A,) {
    fn apply(self, function: &Function<F>) -> R { function.0.call1(self.0) }
}
impl<F: Signature> Function<F> {
    fn call<A: Arguments<F>>(&self, args: A) -> F::Return {
        args.apply(self)
    }
}

fn call(name: &str) -> usize {
    let f: Function<fn(Text) -> usize> = Function(|text: Text| text.0);
    f.call((&name.into(),))
}

fn main() {
    assert_eq!(call("Rust"), 4);
}
"#;
    let diagnostics = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn function_pointer_binding_types_a_chained_match_scrutinee() {
    let source = r#"
use std::marker::PhantomData;

#[derive(Clone, Copy)]
struct Js;
impl JsCast for Js {}
trait JsCast: Sized {
    fn dyn_into<T: JsCast + Default>(self) -> Result<T, Self> { Ok(T::default()) }
}
trait JsGeneric: JsCast { fn placeholder() -> Self; }
impl JsGeneric for Js { fn placeholder() -> Self { Self } }
trait Signature { type Ret; }
impl<R> Signature for fn() -> R { type Ret = R; }
impl<A, R> Signature for fn(A) -> R { type Ret = R; }

struct Function<F: Signature = fn(Js) -> Js>(PhantomData<F>);
impl<F: Signature> Function<F> {
    fn call0<Ret: JsGeneric>(&self, _context: &Js) -> Result<Ret, Js>
    where F: Signature<Ret = Ret> {
        Ok(Ret::placeholder())
    }
}
struct Iterator<T = Js>(PhantomData<T>);
impl<T> Default for Iterator<T> { fn default() -> Self { Self(PhantomData) } }
impl<T> JsCast for Iterator<T> {}
fn try_iter(value: &Js) -> Result<Option<Iterator<Js>>, Js> {
    let iter_fn: Function = Function(PhantomData);
    let it: Iterator = match iter_fn.call0(value)?.dyn_into() {
        Ok(it) => it,
        Err(_) => return Ok(None),
    };
    Ok(Some(it))
}
fn main() { assert!(matches!(try_iter(&Js), Ok(Some(_)))); }
"#;
    let diagnostics = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn boxed_callback_bound_supplies_the_full_closure_signature() {
    let source = r#"
trait ClosureObject {}
impl<A, R> ClosureObject for dyn FnMut(A) -> R {}

trait IntoCallback<T: ?Sized> {
    fn convert(self: Box<Self>) -> Box<T>;
}

impl<F, A, R> IntoCallback<dyn FnMut(A) -> R> for F
where
    F: FnMut(A) -> R + 'static,
{
    fn convert(self: Box<Self>) -> Box<dyn FnMut(A) -> R> { self }
}

impl<T: ?Sized + ClosureObject> IntoCallback<T> for T {
    fn convert(self: Box<Self>) -> Box<T> { self }
}

struct Closure<T: ?Sized>(Box<T>);
impl<T: ?Sized + ClosureObject> Closure<T> {
    fn new<F: IntoCallback<T> + 'static>(f: F) -> Self { Self(Box::new(f).convert()) }
}

struct Queue {
    callback: Closure<dyn FnMut(usize) -> Result<(), u32>>,
}

fn make_queue() -> Queue {
    let count = 41;
    Queue { callback: Closure::new(move |_| { assert_eq!(count + 1, 42); Ok(()) }) }
}

fn main() {
    let mut queue = make_queue();
    assert_eq!((queue.callback.0)(1), Ok(()));
}
"#;
    let check = |text: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong_result = source.replace("assert_eq!(count + 1, 42); Ok(())", "assert_eq!(count + 1, 42); Ok(7u32)");
    let diagnostics = check(&wrong_result);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types")), "{diagnostics:?}");
}

#[test]
fn associated_constants_of_callable_trait_objects_resolve_through_bounds() {
    let source = r#"
use std::marker::PhantomData;
trait Callback { const MUTABLE: bool; }
impl<R> Callback for dyn Fn() -> R { const MUTABLE: bool = false; }
impl<R> Callback for dyn FnMut() -> R { const MUTABLE: bool = true; }
impl<A, R> Callback for dyn Fn(A) -> R { const MUTABLE: bool = false; }
impl<A, R> Callback for dyn FnMut(A) -> R { const MUTABLE: bool = true; }
trait Describe { fn describe() -> bool; }
struct Wrapper<T: ?Sized, const POLL: bool>(PhantomData<T>);
impl<T, const POLL: bool> Describe for Wrapper<T, POLL>
where
    T: Callback + ?Sized,
{
    fn describe() -> bool { T::MUTABLE }
}
fn main() {
    let _: bool = <dyn FnMut(usize) -> u32 as Callback>::MUTABLE;
    assert!(Wrapper::<dyn FnMut(usize) -> u32, true>::describe());
    assert!(!Wrapper::<dyn Fn(usize) -> u32, false>::describe());
}
"#;
    let diagnostics = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn static_trait_methods_resolve_for_concrete_callable_objects() {
    let source = r#"
trait Describe { fn describe() -> u32; }
impl<A, R> Describe for dyn Fn(A) -> R + '_ {
    fn describe() -> u32 { 9 }
}
impl<A, R> Describe for dyn FnMut(A) -> R + '_ {
    fn describe() -> u32 { 42 }
}
impl<T: Describe + ?Sized> Describe for &mut T {
    fn describe() -> u32 { T::describe() }
}
fn main() {
    assert_eq!(<&mut dyn FnMut(usize) -> u32 as Describe>::describe(), 42);
    assert_eq!(<&mut dyn Fn(usize) -> u32 as Describe>::describe(), 9);
}
"#;
    let diagnostics = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn blanket_impl_can_take_unit_by_value() {
    let source = r#"
trait Primitive { fn number() -> u32; }
impl Primitive for () { fn number() -> u32 { 42 } }
trait Value { fn extract(self) -> u32; }
impl<T: Primitive> Value for T { fn extract(self) -> u32 { T::number() } }
fn main() { assert_eq!(().extract(), 42); }
"#;
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn where_self_supertrait_selects_the_bound_method_impl() {
    let source = r#"
#[derive(Clone)]
struct Value(u32);
#[derive(Clone)]
struct Object<T>(T);
#[derive(Clone)]
struct Widget(Object<Value>);
impl AsRef<Object<Value>> for Widget {
    fn as_ref(&self) -> &Object<Value> { &self.0 }
}
impl AsRef<Value> for Widget {
    fn as_ref(&self) -> &Value { &self.0.0 }
}
impl AsRef<Widget> for Widget {
    fn as_ref(&self) -> &Widget { self }
}
trait Cast where Self: AsRef<Value> {}
impl Cast for Widget {}
fn convert<T: Cast>(value: &T) -> Value { value.as_ref().clone() }
fn main() {
    let widget = Widget(Object(Value(42)));
    assert_eq!(convert(&widget).0, 42);
}
"#;
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_supertrait_methods_self_result_times_a_reference_through_a_higher_ranked_bound() {
    // (#2146: ff 0.14's `helpers::sqrt_ratio_generic`, `div.invert().unwrap_or(F::ZERO) * num` with `F: PrimeField`, in a generic fn
    // that the library does not instantiate. `invert` is a method of the supertrait `Field`, so the left operand is `F`, and `F * &F`
    // comes from `Field: for<'a> Mul<&'a Self, Output = Self>`. `check` took the left operand to be `&F` (E0369) until part 203
    // (#2224) looked for a method in the bound's supertraits)
    let source = r#"
use std::ops::{Add, Mul};

pub trait Field: Sized + for<'a> Mul<&'a Self, Output = Self> + for<'a> Add<&'a Self, Output = Self> {
    fn invert(&self) -> Self;
}

pub trait PrimeField: Field {}

#[allow(dead_code)]
pub fn ratio<F: PrimeField>(num: &F, div: &F) -> F {
    div.invert() * num
}

#[derive(Debug)]
struct G(u64);

impl<'a> Mul<&'a G> for G {
    type Output = G;
    fn mul(self, o: &G) -> G { G(self.0 * o.0 % 7) }
}

impl<'a> Add<&'a G> for G {
    type Output = G;
    fn add(self, o: &G) -> G { G((self.0 + o.0) % 7) }
}

impl Field for G {
    fn invert(&self) -> G { G((1..7).find(|x| x * self.0 % 7 == 1).unwrap()) }
}

impl PrimeField for G {}

fn main() {
    println!("{:?}", G(2).invert() * &G(3));
}
"#;
    for body in ["div.invert() * num", "(*div).invert() * num", "div.invert().invert() * num", "div.invert() + num"] {
        let program = source.replace("    div.invert() * num\n", &format!("    {body}\n"));
        for edition in [2021, 2024] {
            let diagnostics = Session::new(Options { edition, jobs: 1, ..Options::default() }).check(&program);
            assert!(diagnostics.is_empty(), "`{body}`, edition {edition}: {diagnostics:?}");
        }
    }
}

#[test]
fn enum_field_keeps_its_generic_into_bound() {
    let source = r#"
struct Code(u32);
impl From<&str> for Code { fn from(value: &str) -> Code { Code(value.len() as u32) } }
trait Abi { fn encode(self) -> u32; }
impl Abi for &str { fn encode(self) -> u32 { self.len() as u32 } }
impl Abi for Code { fn encode(self) -> u32 { self.0 } }
fn lower<E: Into<Code>>(value: Result<(), E>) -> u32 {
    match value {
        Ok(()) => 0,
        Err(error) => { let converted = error.into(); converted.encode() }
    }
}
fn main() { assert_eq!(lower(Err(Code(42))), 42); }
"#;
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn generic_clone_item_uses_the_callback_parameter_type() {
    let source = r#"
fn with<F>(callback: F) -> Option<String>
where F: FnOnce(&Option<String>) -> Option<String> {
    let value = Some(String::from("value"));
    callback(&value)
}
fn main() {
    let f: fn(&Option<u32>) -> Option<u32> = Option::clone;
    assert_eq!(f(&Some(42)), Some(42));
    assert_eq!(with(Option::clone).unwrap(), "value");
}
"#;
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn closure_uses_the_declared_consuming_method_of_a_generic_field() {
    let source = r#"
trait CallOnce<T> {
    type Output;
    fn call_once(self, value: T) -> Self::Output;
}
impl<F: FnOnce(T) -> U, T, U> CallOnce<T> for F {
    type Output = U;
    fn call_once(self, value: T) -> U { self(value) }
}
struct Map<F>(F);
impl<F: CallOnce<T>, T, E> CallOnce<Result<T, E>> for Map<F> {
    type Output = Result<F::Output, E>;
    fn call_once(self, value: Result<T, E>) -> Self::Output {
        value.map(|value| self.0.call_once(value))
    }
}
fn main() {
    let n = 42;
    let reference = &n;
    let map = Map(move |_: u16| -> Box<&u32> { Box::new(reference) });
    let result = map.call_once(Ok::<u16, u16>(5)).unwrap();
    assert_eq!(**result, 42);
}
"#;
    for edition in [2018, 2021] {
        let diagnostics = Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
        assert!(diagnostics.is_empty(), "edition {edition}: {diagnostics:?}");
    }
}

#[test]
fn method_probe_checks_the_projected_predicate_before_following_deref() {
    let source = r#"
use std::{ops::DerefMut, pin::Pin};
trait Readable {}
impl<P: DerefMut> Readable for Pin<P> where P::Target: Readable {}
trait Extension: Readable + Sized {
    fn take(self, amount: u32) -> u32 { amount }
}
impl<T: Readable> Extension for T {}
fn main() {
    let mut value = Some(42u32);
    assert_eq!(Pin::new(&mut value).take(), Some(42));
}
"#;
    let check = |text: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let eligible = source.replace("fn main()", "impl Readable for Option<u32> {}\nfn main()")
        .replace("take(), Some(42)", "take(7), 7");
    let diagnostics = check(&eligible);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let missing = source.replace("fn main()", "fn require_readable<T: Readable>(_: T) {}\nfn main()")
        .replace("assert_eq!(Pin::new(&mut value).take(), Some(42));", "require_readable(Pin::new(&mut value));");
    let diagnostics = check(&missing);
    assert!(diagnostics.iter().any(|d| d.msg.contains("Readable") && d.msg.contains("not satisfied")), "{diagnostics:?}");
}

#[test]
fn trait_bound_method_borrows_its_receiver_after_the_argument() {
    let source = r#"
struct Counter(u32);
trait Update {
    fn count(&self) -> u32;
    fn add(&mut self, delta: u32) -> &mut u32;
}
impl Update for Counter {
    fn count(&self) -> u32 { self.0 }
    fn add(&mut self, delta: u32) -> &mut u32 {
        self.0 += delta;
        &mut self.0
    }
}
fn twice<T: Update>(mut value: T) -> u32 {
    let result = value.add(value.count());
    *result
}
fn main() { assert_eq!(twice(Counter(21)), 42); }
"#;
    let check = |text: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let explicit = source.replace("value.add(value.count())", "T::add(&mut value, value.count())");
    let diagnostics = check(&explicit);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mutably borrowed")), "{diagnostics:?}");

    let still_borrowed = source.replace("*result", "value.count(); *result");
    let diagnostics = check(&still_borrowed);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mutably borrowed")), "{diagnostics:?}");
}

#[test]
fn boxed_slice_as_ref_matches_its_element_type() {
    let source = r#"
fn accept<T: AsRef<[u8]>>(_value: T) {}
fn byte_count<T: AsRef<[u8]>>(value: &T) -> usize { value.as_ref().len() }

fn main() {
    let data: Box<[u8]> = vec![1, 2, 3].into_boxed_slice();
    assert_eq!(byte_count(&data), 3);
    accept(data);
}
"#;
    let check = |text: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let diagnostics = check(&source.replace("AsRef<[u8]>", "AsRef<[u16]>"));
    assert!(diagnostics.iter().any(|d| d.msg.contains("Box<[u8]>: AsRef<[u16]>")), "{diagnostics:?}");
}

#[test]
fn opaque_future_infers_inherited_output_binding() {
    let source = r#"
use std::{future::{self, Future}, pin::Pin, task::{Context, Poll}};
trait Started: Future {}
struct Wrapper<F>(F);
impl<F: Future + Unpin> Started for Wrapper<F> {}
impl<F: Future + Unpin> Future for Wrapper<F> {
    type Output = F::Output;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.get_mut().0).poll(cx)
    }
}
enum Either<A, B> { Left(A), Right(B) }
impl<A, B> Future for Either<A, B>
where
    A: Future + Unpin,
    B: Future<Output = A::Output> + Unpin,
{
    type Output = A::Output;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match self.get_mut() {
            Self::Left(future) => Pin::new(future).poll(cx),
            Self::Right(future) => Pin::new(future).poll(cx),
        }
    }
}
fn make(flag: bool) -> impl Started<Output = Result<u32, &'static str>> {
    Wrapper(if flag {
        Either::Left(future::ready(Ok::<u32, &'static str>(42)))
    } else {
        Either::Right(future::ready(Err("stopped")))
    })
}
async fn consume() { let _: Result<u32, _> = make(true).await; }
fn main() { let _ = consume(); }
"#;
    let check = |text: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let invalid = source.replace("Err(\"stopped\")", "Err::<u64, _>(\"stopped\")");
    let diagnostics = check(&invalid);
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0271")), "{diagnostics:?}");
}

#[test]
fn generic_opaque_return_uses_its_defining_module() {
    let source = r#"
mod transport {
    pub struct Client<T> { connector: T }

    impl<T: Clone> Client<T> {
        pub fn new(connector: T) -> Self { Self { connector } }

        pub fn connect(&self) -> impl Iterator<Item = T> + use<T> {
            std::iter::once(self.connector.clone())
        }
    }
}

mod application {
    pub fn read() -> String {
        let client = super::transport::Client::new(String::from("socket"));
        client.connect().next().unwrap()
    }
}

fn main() { assert_eq!(application::read(), "socket"); }
"#;
    let check = |text: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let invalid = source.replace("client.connect().next().unwrap()", "client.connector");
    let diagnostics = check(&invalid);
    assert!(diagnostics.iter().any(|d| d.msg.contains("private")), "{diagnostics:?}");
}

#[test]
fn future_output_equality_rejects_conflicting_branches() {
    let source = include_str!("acg/future_result_branch_outputs.rs");
    let check = |text: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let invalid = source.replace("future::ready(Err(\"stopped\"))", "future::ready(Err::<u64, _>(\"stopped\"))");
    assert_ne!(invalid, source);
    let adapter = invalid.lines().position(|line| line.contains("adapt(|i|")).unwrap() + 1;
    let diagnostics = check(&invalid);
    assert!(diagnostics.iter().any(|d| d.line == adapter), "{diagnostics:?}");
}

#[test]
fn iterator_callback_parameter_requires_the_method_bound() {
    let source = r#"
trait BitBlock { fn count_ones(self) -> u32; }
impl BitBlock for u32 {
    fn count_ones(self) -> u32 { self.count_ones() }
}
struct Blocks<B>(Option<B>);
impl<B> Iterator for Blocks<B> {
    type Item = B;
    fn next(&mut self) -> Option<B> { self.0.take() }
}
fn count<B: Copy>(blocks: Blocks<B>) -> u32 {
    blocks.fold(0, |acc, block| acc + block.count_ones())
}
fn main() { let _ = count(Blocks(Some(1u32))); }
"#;
    let diagnostics = Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("no method named `count_ones` found for type parameter `B`")), "{diagnostics:?}");
}

#[test]
fn let_chains_require_edition_2024() {
    let source = r#"
fn main() {
    match Some(3u8) {
        Some(_) if let _ = (if let Some(0) = None && true {}) && let Some(3u32) = None => {}
        _ => {}
    }
}
"#;
    let check = |edition| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(2021);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, 4, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("let chains are only allowed in Rust 2024 or later"));
    assert!(check(2024).is_empty());
}

#[test]
fn forwarded_receiver_inference_requires_a_unique_applicable_impl() {
    let source = include_str!("acg/forwarded_nominal_receiver.rs");
    let check = |text: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        source.replace("Request<bool>", "Request<u8>")
            .replace("if request.0 { 9 } else { 0 }", "request.0")
            .replace("Request(true)", "Request(9u8)"),
        source.replace("impl<S: Service<R>, R> ServiceExt<R> for S {}", "trait Additional {}\nimpl<S: Service<R> + Additional, R> ServiceExt<R> for S {}"),
    ] {
        let line = invalid.lines().position(|line| line.contains("let router = Router::new()")).unwrap() + 1;
        let diagnostics = check(&invalid);
        assert!(diagnostics.iter().any(|diagnostic| diagnostic.line == line), "{diagnostics:?}");
    }
}

#[test]
fn qualified_dyn_projection_checks_the_trait_arguments() {
    let source = r#"
trait Service<Request> { type Response; }
trait CloneService<Request>: Service<Request> {}
fn ok() -> <dyn CloneService<u8, Response = u16> as Service<u8>>::Response { 42 }
fn main() {}
"#;
    assert!(Session::new(Options::default()).check(source).is_empty());
    let wrong_argument = source.replace("as Service<u8>", "as Service<u32>");
    let diagnostics = Session::new(Options::default()).check(&wrong_argument);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("Service<u32>` is not satisfied (E0277)"), "{diagnostics:?}");
}

#[test]
fn trait_object_bindings_resolve_closed_type_aliases() {
    let source = r#"
use std::future::Future;
use std::pin::Pin;
mod error {
    pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
}
type Expanded = Pin<Box<dyn Future<Output = Result<u32, Box<dyn std::error::Error + Send + Sync>>> + Send>>;
type Named = Pin<Box<dyn Future<Output = Result<u32, error::BoxError>> + Send>>;
fn into_alias(f: Expanded) -> Named { f }
fn expand_alias(f: Named) -> Expanded { f }
fn main() {}
"#;
    let check = |text| Session::new(Options { jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let different_auto_traits = source.replace("Error + Send + Sync>>>", "Error + Send>>>");
    let different_regions = r#"
use std::future::Future;
use std::pin::Pin;
type Long = &'static str;
type Short<'a> = &'a str;
type Named<'a> = Pin<Box<dyn Future<Output = Short<'a>> + 'a>>;
fn convert<'a>(f: Named<'a>) -> Pin<Box<dyn Future<Output = Long> + 'a>> { f }
fn main() {}
"#;
    let different_principals = r#"
use std::pin::Pin;
mod left { pub trait Future { type Output; } }
mod right { pub trait Future { type Output; } }
type ResultAlias = Result<u32, ()>;
type Left = Pin<Box<dyn left::Future<Output = ResultAlias>>>;
type Right = Pin<Box<dyn right::Future<Output = Result<u32, ()>>>>;
fn convert(f: Left) -> Right { f }
fn main() {}
"#;
    for invalid in [&different_auto_traits, different_regions, different_principals] {
        let diagnostics = check(invalid);
        assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types")), "{diagnostics:?}");
    }
}

#[test]
fn higher_ranked_object_arguments_do_not_erase_borrows_during_inference() {
    let source = r#"
trait Output {}
impl<T> Output for T {}
trait Family<Arg: 'static>: 'static {
    type Item: Output;
}
fn prove<T: ?Sized, A>(value: T::Item) -> Box<dyn Output>
where T: Family<A> {
    Box::new(value)
}
fn escape(value: &str) -> Box<dyn Output> {
    type Obj = dyn for<'a> Family<&'a str, Item = &'a str>;
    prove::<Obj, _>(value)
}
fn main() {}
"#;
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    let call_line = source.lines().position(|line| line.contains("prove::<")).unwrap() + 1;
    assert!(diagnostics.iter().any(|d| d.line == call_line), "{diagnostics:?}");

    let static_object = source.replace("for<'a> ", "").replace("'a", "'static").replace("value: &str", "value: &'static str");
    let diagnostics = check(&static_object);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn slice_equality_leaves_an_empty_array_ambiguous_with_two_element_impls() {
    let source = r#"
struct Other;
impl PartialEq<Other> for u8 {
    fn eq(&self, _: &Other) -> bool { false }
}
fn cmp(slice: &[u8]) -> bool { slice == [] }
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("type annotations needed for an empty array")), "{diagnostics:?}");
}

#[test]
fn ambiguous_static_trait_call_needs_an_owner_type() {
    let declarations = include_str!("acg/static_trait_owner_inference.rs").split("fn main()").next().unwrap();
    let source = format!("{declarations}fn main() {{ let _ = Count::from_bytes(3usize).unwrap(); }}");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("Count<..>") && d.msg.contains("E0283")), "{diagnostics:?}");
}

#[test]
fn ambiguous_static_trait_function_item_needs_a_signature() {
    let declarations = include_str!("acg/static_trait_function_item_owner.rs").split("fn main()").next().unwrap();
    let source = format!("{declarations}fn main() {{ let _ = Count::from_count; }}");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("Count<..>") && d.msg.contains("E0283")), "{diagnostics:?}");
}

#[test]
fn format_arguments_cannot_outlive_their_temporary() {
    let cases = [
        (r#"
fn escape(n: &u32) -> std::fmt::Arguments<'_> {
    format_args!("{n}")
}
fn main() {}
"#, "E0515"),
        (r#"
fn main() {
    let escaped;
    {
        let n = 4;
        let args = format_args!("{n}");
        escaped = args;
    }
    println!("{escaped}");
}
"#, "E0716"),
    ];
    for (source, code) in cases {
        let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
        assert!(diagnostics.iter().any(|d| d.msg.contains(code)), "{diagnostics:?}");
    }
}

#[test]
fn foreign_function_pointers_keep_their_calling_convention() {
    let declarations = r#"
#[repr(transparent)]
struct Count(u64);
unsafe extern "C" { fn foreign(value: Count) -> Count; }
type Callback = unsafe extern "C" fn(Count) -> Count;
fn call(f: Callback, n: Count) -> Count { unsafe { f(n) } }
"#;
    let valid = format!("{declarations}fn main() {{ call(foreign, Count(2)); }}");
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(&valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong_abi = format!("{declarations}fn main() {{ let _: unsafe fn(Count) -> Count = foreign; }}");
    let diagnostics = check(&wrong_abi);
    assert!(diagnostics.iter().any(|error| error.msg.contains("mismatched types") && error.msg.contains("extern \"C\"")), "{diagnostics:?}");
}

#[test]
fn fn_trait_bounds_check_function_item_signatures() {
    let declarations = r##"
extern "C" fn foreign() {}
unsafe fn unchecked() {}
extern "Rust" fn rust() {}
extern r#"Rust"# fn raw_rust() {}
extern "R\x75st" fn escaped_rust() {}
fn by_value<F: FnOnce()>(_: F) {}
fn by_reference<F: Fn()>(_: &F) {}
fn by_mut_reference<F: FnMut()>(_: &mut F) {}
"##;
    for (expression, item) in [
        ("by_value(foreign)", "foreign"),
        ("by_reference(&foreign)", "foreign"),
        ("by_mut_reference(&mut foreign)", "foreign"),
        ("by_value(unchecked)", "unchecked"),
    ] {
        let source = format!("{declarations}fn main() {{\n    {expression};\n}}");
        let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&source);
        assert!(diagnostics.iter().any(|error| error.line == 11 && error.msg.contains(item) && error.msg.contains("E0277")), "{diagnostics:?}");
    }
    let valid = format!("{declarations}fn main() {{ by_value(rust); by_value(raw_rust); by_value(escaped_rust); by_value(|| unsafe {{ unchecked() }}); }}");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn unsafe_function_pointers_keep_their_qualifier_in_blanket_bounds() {
    let declarations = r#"
type UnsafeCallback = unsafe fn() -> u8;
trait Dispatch<T> {}
impl<F: FnOnce() -> u8> Dispatch<()> for F {}
fn dispatch<F: Dispatch<()>>(_: F) {}
fn safe() -> u8 { 1 }
unsafe fn unchecked() -> u8 { 2 }
fn invoke(f: UnsafeCallback) -> u8 { unsafe { f() } }
"#;
    let check = |body| {
        let source = format!("{declarations}fn main() {{ {body} }}");
        Session::new(Options { jobs: 1, ..Options::default() }).check(&source)
    };
    let diagnostics = check("dispatch(safe); let f: fn() -> u8 = safe; invoke(f); invoke(safe as UnsafeCallback);");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for body in ["dispatch(unchecked);", "let f: UnsafeCallback = unchecked; dispatch(f);"] {
        let diagnostics = check(body);
        assert!(diagnostics.iter().any(|d| d.msg.contains("unsafe fn() -> u8") && d.msg.contains("E0277")), "{diagnostics:?}");
    }
}

#[test]
fn an_ignored_future_parameter_still_checks_fixed_regions() {
    let source = r#"
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

struct Request<'a>(&'a u8);
struct Lazy<F>(F);
fn lazy<F, R>(callback: F) -> Lazy<F> where F: FnOnce(&mut Request<'_>) -> R {
    Lazy(callback)
}
impl<F, R> Future for Lazy<F> where F: FnOnce(&mut Request<'_>) -> R {
    type Output = R;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<R> { unreachable!() }
}

trait Apply<Input> { type Output; }
impl<F, Input, Output> Apply<Input> for F where F: FnOnce(Input) -> Output {
    type Output = Output;
}
struct Mapped<Source, F>(Source, F);
impl<Source: Future, F, R> Future for Mapped<Source, F>
where F: Apply<Source::Output, Output = R>,
{
    type Output = R;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<R> { unreachable!() }
}
fn result<F: Future>(_: F) -> F::Output { unreachable!() }

type Fixed = Request<'static>;

impl Request<'static> {
    fn run() {
        let value = result(Mapped(lazy(|_: &mut PARAMETER| 2u8), |x: u8| x * 10));
        println!("{value}");
    }
}
fn main() { Request::run(); }
"#;
    let check = |ty| Session::new(Options { jobs: 1, ..Options::default() }).check(&source.replace("PARAMETER", ty));
    let diagnostics = check("Request<'_>");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for ty in ["Request<'static>", "Fixed", "Self"] {
        let diagnostics = check(ty);
        assert!(!diagnostics.is_empty(), "accepted {ty}");
    }
}

#[test]
fn callable_impl_inference_requires_the_future_bounds() {
    let source = include_str!("acg/callable_impl_arguments.rs");
    let check = |text: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for body in [
        "async fn zero() -> u16 { 7 }",
        "async fn zero() -> u8 { let value = std::rc::Rc::new(7u8); async {}.await; *value }",
    ] {
        let invalid = source.replace("async fn zero() -> u8 { 7 }", body);
        let call_line = invalid.lines().position(|line| line.contains("dispatch(zero")).unwrap() + 1;
        let diagnostics = check(&invalid);
        assert!(diagnostics.iter().any(|d| d.line == call_line), "{diagnostics:?}");
    }
}

#[test]
fn let_bound_async_closure_handler_requires_send_futures() {
    let source = include_str!("acg/let_async_closure_handler.rs");
    let check = |text: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for (valid, invalid) in [
        // (an Rc held across an await: the async block suspends, so its future is not Send)
        ("let hi = || async { \"hi\" };", "let hi = || async { let r = std::rc::Rc::new(1u8); async {}.await; *r };"),
        // (an Rc input moved into the future, where A's own bound does not ask Send)
        ("let plus = |x: u32| async move { x + 1 };", "let plus = |x: std::rc::Rc<u32>| async move { *x + 1 };"),
        // (an Rc capture moved into the future)
        ("let count = move || async move { n };", "let rc = std::rc::Rc::new(n); let count = move || async move { *rc };"),
        // (a borrow of a local captured: the impl's `F: 'static` does not hold of it (E0597))
        ("let count = move || async move { n };", "let borrowed = &n; let count = move || async move { *borrowed };"),
    ] {
        let mut invalid = source.replace(valid, invalid);
        if valid.contains("plus") {
            invalid = invalid.replace("A: Default + Send,", "A: Default,");
        }
        assert_ne!(invalid, source);
        let diagnostics = check(&invalid);
        assert!(!diagnostics.is_empty(), "{invalid}");
    }
}

#[test]
fn clone_state_handler_requires_send_futures() {
    let source = include_str!("acg/clone_state_handler.rs");
    let check = |text: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(text);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for (valid, invalid) in [
        // (an Rc state: its clone is no Send)
        ("let state = Arc::new(State", "let state = std::rc::Rc::new(State"),
        // (a state borrowed by the closure: the clone of a `&String` is a String the closure's type does not show)
        ("let name = String::from(\"n\");", "let owned = String::from(\"n\"); let name = &owned;"),
        // (an Rc held across an await in the async block, through a std macro's argument)
        ("async move { state.name.len() }", "async move { let r = std::rc::Rc::new(1u8); format!(\"{}\", async {}.await == ()); state.name.len() + *r as usize }"),
    ] {
        let invalid = source.replace(valid, invalid);
        assert_ne!(invalid, source);
        let diagnostics = check(&invalid);
        assert!(!diagnostics.is_empty(), "{invalid}");
    }
}

#[test]
fn callable_blankets_require_unique_applicable_impl() {
    let source = include_str!("acg/callable_blanket_methods.rs")
        .replace("Fut: Future", "Fut: ToString");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0034")), "{diagnostics:?}");
}

#[test]
fn each_mut_requires_exclusive_array_access() {
    for source in [
        "fn main() { let v = [0u8]; let refs = v.each_mut(); *refs[0] += 1; }",
        "fn main() { let mut v = [0u8]; let refs = v.each_mut(); v[0] += 1; *refs[0] += 1; }",
        "fn f(v: &[u8; 1]) { let refs = v.each_mut(); *refs[0] += 1; } fn main() { f(&[0]); }",
    ] {
        let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
        assert!(diagnostics.iter().any(|d| d.msg.contains("mutable") || d.msg.contains("mutably")), "{diagnostics:?}");
    }
}

#[test]
fn bound_closure_must_still_produce_a_send_future() {
    let src = include_str!("acg/async_handler_infer.rs");
    for body in [
        r#"let hi = || async { let v = std::rc::Rc::new("hi"); async {}.await; *v };"#,
        r#"let v = std::rc::Rc::new("hi"); let hi = move || async move { *v };"#,
    ] {
        let invalid = src.replace(r#"let hi = || async { "hi" };"#, body);
        let line = invalid.lines().position(|s| s.contains("get(hi)")).unwrap() + 1;
        let ds = Session::new(Options { jobs: 1, ..Options::default() }).check(&invalid);
        assert!(ds.iter().any(|d| d.line == line), "{ds:?}");
    }
}

#[test]
fn iterator_map_with_future_extension_in_scope() {
    let source = r#"
use std::future::Future;

trait FutureExt: Future + Sized {
    fn map<F, T>(self, _: F) -> T where F: FnOnce(Self::Output) -> T {
        unreachable!()
    }
}
impl<F: Future> FutureExt for F {}

fn main() {
    let iter = (0..3u32).map(|value| value * 2);
    let _: Vec<u32> = iter.collect();
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn calls_through_type_parameters_require_callable_bounds() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "fn invoke<F CALLABLE>(f: F) { f(); }\nfn main() { invoke(|| {}); }";
    let errors = check(&source.replace(" CALLABLE", ""));
    assert!(errors.iter().any(|error| error.line == 1 && error.msg.contains("expected function, found `F`") && error.msg.contains("E0618")), "{errors:?}");

    for valid in [
        source.replace("CALLABLE", ": FnOnce()"),
        "fn invoke<F>(f: F) { let f = || {}; f(); }\nfn main() { invoke(0); }".to_string(),
        "fn invoke<F: std::ops::Deref<Target = fn()>>(f: F) { f(); }\nfn main() {}".to_string(),
    ] {
        let errors = check(&valid);
        assert!(errors.is_empty(), "{valid}\n{errors:?}");
    }

    let errors = check("struct Unit;\nfn main() { Unit(); }");
    assert!(errors.iter().any(|error| error.line == 2 && error.msg.contains("unit struct `Unit`") && error.msg.contains("E0618")), "{errors:?}");
    let errors = check("struct EmptyTuple();\nfn main() { EmptyTuple(); }");
    assert!(errors.is_empty(), "{errors:?}");
    let deref = r#"
fn target() -> u32 { 42 }
struct Unit;
impl std::ops::Deref for Unit {
    type Target = fn() -> u32;
    fn deref(&self) -> &Self::Target { &(target as fn() -> u32) }
}
fn main() { let _: u32 = Unit(); }
"#;
    let errors = check(deref);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn constant_initializers_preserve_unsafe_call_errors() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let source = "const unsafe fn flip(x: u32) -> u32 { !x }\nconst VALUE: u32 = {\n    flip(1)\n};\nfn main() {}";
    let diagnostics = session.check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, 3, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("call to unsafe function `flip`") && diagnostics[0].msg.ends_with("(E0133)"), "{diagnostics:?}");

    let allowed = source.replace("flip(1)", "unsafe { flip(1) }");
    let diagnostics = session.check(&allowed);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn wrapped_raw_pointer_casts_preserve_the_metadata_kind() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let declarations = "trait Super {}\ntrait Sub: Super {}\nstruct Wrap<T: ?Sized>(T);\nstruct Other<T: ?Sized>(T);\n";
    for valid in [
        "fn cast(p: *const Wrap<dyn Super + Send>) -> *const Other<dyn Super> { p as _ }",
        "fn cast(p: *const Wrap<dyn Sub>) -> *const Wrap<dyn Super> { p as _ }",
        "fn cast(p: *const Wrap<str>) -> *const Other<[u8]> { p as _ }",
    ] {
        let errors = check(&format!("{declarations}{valid}\nfn main() {{}}"));
        assert!(errors.is_empty(), "{valid}\n{errors:?}");
    }
    for invalid in [
        "fn cast(p: *const dyn Sub) -> *const Wrap<dyn Super> { p as _ }",
        "fn cast(p: *const Wrap<dyn Sub>) -> *const Other<dyn Super> { p as _ }",
        "fn cast(p: *const Wrap<[u8]>) -> *const Other<dyn Super> { p as _ }",
        "const _: *const Wrap<[u8]> = &[] as *const Wrap<[u8]>;",
    ] {
        let errors = check(&format!("{declarations}{invalid}\nfn main() {{}}"));
        assert!(errors.iter().any(|error| error.line == 5 && error.msg.contains("E0606")), "{invalid}\n{errors:?}");
    }
    let constant = "impl Super for () {}\nconst P: *const (dyn Super + Send) = &();\nconst _: *const Wrap<dyn Send> = P as _;";
    let errors = check(&format!("{declarations}{constant}\nfn main() {{}}"));
    assert!(errors.iter().any(|error| error.line == 7 && error.msg.contains("E0606")), "{errors:?}");
}

#[test]
fn const_drop_checks_live_values() {
    let check = |body| {
        let preamble = "struct Resource; impl Drop for Resource { fn drop(&mut self) {} }";
        Session::new(Options::default()).check(&format!("{preamble}\n{body}\nfn main() {{}}"))
    };
    for source in [
        "const fn consume(_: Box<u32>) {}",
        "const VALUE: Resource = { let mut value = Resource; value = Resource; value };",
        "const VALUE: i32 = (Resource, 2).1;",
        "const VALUE: () = { let value = Some(Resource); let _other = value; };",
        "const VALUE: Option<Resource> = { let mut never_returned = Some(Resource); let mut returned = None; let mut i = 0; loop { returned = never_returned; never_returned = None; i += 1; if i == 5 { break returned; } } };",
        "const fn shadow() { let value = Some(Resource); let value = value; }",
        "const fn reassign() { let mut value = Some(Resource); value = value; }",
        "const fn partial() -> Resource { let pair = (Resource, Resource); pair.0 }",
        "const fn fields() -> (Resource, Resource) { let pair = (Resource, Resource); let first = pair.0; let second = pair.1; (first, second) }",
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 2, "{source}\n{diagnostics:?}");
        assert!(diagnostics[0].msg.contains("E0493"), "{source}\n{diagnostics:?}");
    }
    for source in [
        "const fn identity(value: Resource) -> Resource { value }",
        "const VALUE: Resource = { let value; value = Resource; value };",
        "const VALUE: () = { let value: Option<Resource> = None; let _other = value; };",
        "const fn shadow() { let value: Option<Resource> = None; let value = value; }",
        "const fn reassign() { let mut value: Option<Resource> = None; value = value; }",
        "const VALUE: &i32 = &(Resource, 2).1;",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
    let enum_drop = check("enum E { A } impl Drop for E { fn drop(&mut self) {} } const VALUE: u32 = (E::A, 2).1;");
    assert_eq!(enum_drop.len(), 1, "{enum_drop:?}");
    assert!(enum_drop[0].msg.contains("destructor of `E`"), "{enum_drop:?}");
}

#[test]
fn doc_attributes_validate_aliases_and_follow_lint_levels() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for source in [
        "#![deny(invalid_doc_attributes)]\n#[allow(invalid_doc_attributes)]\n#[doc(unknown)]\npub fn item() {}\nfn main() {}",
        "#![deny(invalid_doc_attributes)]\n#[allow(invalid_doc_attributes)] mod nested { #[doc(unknown)] pub fn item() {} }\nfn main() {}",
        "#![deny(invalid_doc_attributes)]\n#[cfg(any())] #[doc(unknown)] pub fn item() {}\nfn main() {}",
        "#![deny(unused_attributes)]\n#[allow(unused_attributes)]\n#[doc(alias = \"lookup\", alias(\"lookup\"))]\npub fn item() {}\nfn main() {}",
        "macro_rules! compile_error { ($message:literal) => { \"generated docs\" } }\n#[doc = compile_error!(\"shadowed\")] pub fn item() {}\nfn main() {}",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
    for (source, line, message) in [
        ("#![deny(invalid_doc_attributes)]\n#[doc(unknown)] mod nested {}\nfn main() {}", 2, "unknown `doc` attribute"),
        ("#![deny(invalid_doc_attributes)]\n#[cfg_attr(all(), doc(test(unknown)))] pub fn item() {}\nfn main() {}", 2, "unknown `doc(test)` attribute"),
        ("#![allow(invalid_doc_attributes)]\n#[doc(alias(5))] pub struct Item;\nfn main() {}", 2, "expected a string literal"),
        ("#[doc(alias = \"Item\")] pub struct Item;\nfn main() {}", 1, "same as the item's name"),
        ("#![deny(unused_attributes)]\n#[doc(alias = \"find me\")]\n#[doc(alias(\"find me\"))] pub struct Item;\nfn main() {}", 3, "doc alias is duplicated"),
        ("#[doc = compile_error!(\"invalid docs\")] pub fn item() {}\nfn main() {}", 1, "invalid docs"),
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{diagnostics:?}");
    }
}

#[test]
fn no_mangle_checks_the_configuration_and_item_name() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (source, line, message) in [
        ("#[no_mangle]\npub const NUMBER: usize = 1;\nfn main() {}", 1, "const items should never be `#[no_mangle]`"),
        ("#[no_mangle]\npub fn obrázek() {}\nfn main() {}", 2, "requires ASCII identifier"),
        ("#![no_std]\n#![no_main]\n#[unsafe(no_mangle)]\n#[panic_handler]\nfn fail(_: &core::panic::PanicInfo) -> ! { loop {} }", 3, "cannot be used on internal language items"),
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{source}\n{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{source}\n{diagnostics:?}");
    }
    let allowed = "#![deny(unused_attributes)]\n#[allow(no_mangle_const_items)] mod m { #[no_mangle] pub const NUMBER: usize = 1; }\n#[cfg(any())] #[no_mangle] pub fn obrázek() {}\n#[no_mangle] pub const fn valid() {}\nfn main() {}";
    assert!(check(allowed).is_empty(), "{allowed}");
}

#[test]
fn extern_items_are_parsed_before_configuration() {
    let check = |source| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    for (source, line, message) in [
        ("fn main() {}\n#[cfg(any())]\nextern \"C\" {\n    const X: u8;\n}", 4, "extern items cannot be `const`"),
        ("fn main() {}\nextern \"C\" {\n    #[cfg(any())]\n    #[allow(dead_code)]\n}", 3, "expected item after attributes"),
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{diagnostics:?}");
    }
    let diagnostics = check("fn main() {}\nextern \"C\" { #[cfg(any())] static X: u8; }");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn extern_items_require_an_unsafe_block_for_safety_qualifiers() {
    let check = |source: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    for item in ["unsafe fn foreign();", "safe fn foreign();", "safe static FOREIGN: i32;"] {
        let diagnostics = check(&format!("extern \"C\" {{\n    {item}\n}}\nfn main() {{}}"));
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 2, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains("cannot have safety qualifiers"), "{diagnostics:?}");
    }
    let diagnostics = check("unsafe extern \"C\" { safe fn foreign(); }\nfn main() { foreign(); }");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let configured = "#[cfg(any())] extern \"C\" { unsafe fn foreign(); }\nextern \"C\" { #[cfg(any())] safe fn ignored(); static PTR: unsafe extern \"C\" fn(); }\nfn main() {}";
    let diagnostics = check(configured);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn extern_block_safety_respects_edition_and_lint_scope() {
    let check = |edition, source| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    let compatibility = "#![deny(rust_2024_compatibility)]\n#[allow(missing_unsafe_on_extern)]\nextern \"C\" {}\nextern \"C\" {}\nfn main() {}";
    let unsafe_code = "#![deny(unsafe_code)]\n#[allow(unsafe_code)]\nunsafe extern \"C\" {}\nunsafe extern \"C\" {}\nfn main() {}";
    for (edition, source, line, message) in [
        (2021, compatibility, 4, "missing_unsafe_on_extern"),
        (2024, compatibility, 3, "extern blocks must be unsafe"),
        (2021, unsafe_code, 4, "usage of an `unsafe extern` block"),
    ] {
        let diagnostics = check(edition, source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{diagnostics:?}");
    }
    assert!(check(2021, "extern \"C\" {}\nfn main() {}").is_empty());
    assert!(check(2024, "unsafe extern \"C\" {}\nfn main() {}").is_empty());
    let allowed = "#![deny(unsafe_code)]\n#[allow(unsafe_code)] mod ffi { unsafe extern \"C\" {} }\nunsafe extern \"C\" { #![allow(unsafe_code)] fn other(); }\nfn main() {}";
    assert!(check(2024, allowed).is_empty());
}

#[test]
fn associated_calls_report_ambiguity_between_trait_impls() {
    let source = r#"struct S;
trait A { fn get(); }
trait B { fn get(); }
impl A for S { fn get() {} }
impl B for S { fn get() {} }
fn main() { S::get(); }"#;
    let check = |source: &str| Session::new(Options::default()).check(source);
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 6 && d.msg.contains("E0034")), "{errors:?}");
    for call in ["<S as A>::get()", "<S as B>::get()"] {
        let errors = check(&source.replace("S::get()", call));
        assert!(errors.is_empty(), "{call}: {errors:?}");
    }
    let inherent = source.replace("fn main()", "impl S { fn get() {} } fn main()");
    assert!(check(&inherent).is_empty());
    let variant = source.replace("struct S;", "enum S { Get(u8) }")
        .replace("get", "Get")
        .replace("S::Get();", "let _: S = S::Get(1);");
    let errors = check(&variant);
    assert!(errors.is_empty(), "{errors:?}");
    let hidden = r#"struct S;
trait Outer { fn pick() -> u16; }
impl Outer for S { fn pick() -> u16 { 16 } }
const _: () = {
    trait Inner { fn pick() -> u8; }
    impl Inner for S { fn pick() -> u8 { 8 } }
};
fn main() { let _: u16 = S::pick(); }"#;
    let errors = check(hidden);
    assert!(errors.is_empty(), "{errors:?}");
    let hidden_in_function = hidden.replace("const _: () = {", "fn block() {").replace("};", "}");
    let errors = check(&hidden_in_function);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn trait_object_calls_report_ambiguity_with_an_inherent_method() {
    let source = r#"trait T { fn get(&self); }
impl dyn T + '_ { fn get(&self) {} }
impl T for i32 { fn get(&self) {} }
fn main() { let x: &dyn T = &0; x.get(); }"#;
    let check = |source: &str| Session::new(Options::default()).check(source);
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 4 && d.msg.contains("E0034")), "{errors:?}");
    let errors = check(&source.replace("x.get()", "T::get(x)"));
    assert!(errors.is_empty(), "{errors:?}");
    let private = r#"mod api {
    pub trait T { fn get(&self); }
    impl dyn T { fn get(&self) {} }
}
fn call(x: &dyn api::T) { x.get(); }
fn main() {}"#;
    let errors = check(private);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn generic_receiver_reports_ambiguity_from_its_supertraits() {
    let source = r#"trait A { fn get(&self); }
trait B: A { fn get(&self); }
fn call<T: B>(value: &T) { value.get(); }
fn main() {}"#;
    let check = |source: &str| Session::new(Options::default()).check(source);
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("E0034")), "{errors:?}");
    let concrete = source.replace("fn main() {}", "impl A for u8 { fn get(&self) {} } impl B for u8 { fn get(&self) {} } fn main() { call(&0u8); }");
    let errors = check(&concrete);
    assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("E0034")), "{errors:?}");
    let inherited = source.replace("trait B: A { fn get(&self); }", "trait B: A {} trait C: A {}")
        .replace("T: B>", "T: B + C>");
    assert!(check(&inherited).is_empty());
    let errors = check(&source.replace("value.get()", "B::get(value)"));
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check(&source.replacen("get(&self)", "get(&mut self)", 1));
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn generic_operators_require_bounds_even_when_a_concrete_call_works() {
    let check = |source: &str| Session::new(Options::default()).check(source);
    for source in [
        "fn add<T>(value: T) -> T { value + 1 }\nfn main() { add(0i32); }",
        "fn multiply<T>(value: &T) -> f64 { value * 2.0 }\nfn main() { multiply(&1.0f64); }",
        "struct Pair<T>(T);\nfn compare<T>(a: Pair<T>, b: Pair<T>) -> bool { a == b }\nfn main() {}",
    ] {
        let errors = check(source);
        assert!(errors.iter().any(|error| error.msg.ends_with("(E0369)")), "{source}\n{errors:?}");
    }
    for source in [
        "fn add<T: std::ops::Add<i32, Output = T>>(value: T) -> T { value + 1 }\nfn main() { add(0i32); }",
        "fn multiply<T>(value: &T) -> f64 where for<'a> &'a T: std::ops::Mul<f64, Output = f64> { value * 2.0 }\nfn main() { multiply(&1.0f64); }",
        "#[derive(PartialEq)] struct Pair<T>(T);\nfn compare<T: PartialEq>(a: Pair<T>, b: Pair<T>) -> bool { a == b }\nfn main() {}",
        "struct Pair<T>(T);\nfn compare<T>(a: Pair<T>, b: Pair<T>) -> bool where Pair<T>: PartialEq { a == b }\nfn main() {}",
    ] {
        let errors = check(source);
        assert!(errors.is_empty(), "{source}\n{errors:?}");
    }
}

#[test]
fn generic_ordering_uses_the_rhs_from_its_bound() {
    let source = r#"use std::cmp::Ordering;
struct Score(i32);
impl PartialEq<i32> for Score {
    fn eq(&self, other: &i32) -> bool { self.0 == *other }
}
impl PartialOrd<i32> for Score {
    fn partial_cmp(&self, other: &i32) -> Option<Ordering> { self.0.partial_cmp(other) }
}
fn compare<N: PartialOrd<i32>>(value: N) -> bool { value < RHS }
fn main() {}
"#;
    let check = |rhs| Session::new(Options::default()).check(&source.replace("RHS", rhs));
    let accepted = check("0");
    assert!(accepted.is_empty(), "{accepted:?}");
    let rejected = check("true");
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    assert!(rejected[0].msg.contains("found `bool`"), "{rejected:?}");
}

#[test]
fn default_method_requires_an_impl_for_its_inferred_trait_arguments() {
    let source = r#"trait Choose<T> { fn choose<M>(&self, value: T, _marker: M) -> T { value } }
struct Choice;
impl Choose<u8> for Choice {}
impl Choose<u16> for Choice {}
fn main() { let choice = Choice; choice.choose(VALUE, true); }"#;
    let check = |value| Session::new(Options::default()).check(&source.replace("VALUE", value));
    for (value, trait_arg) in [("1usize", "usize"), ("1i32", "i32"), ("1", "i32")] {
        let errors = check(value);
        let goal = format!("Choice: Choose<{trait_arg}>");
        assert!(errors.iter().any(|error| error.line == 5 && error.msg.contains(&goal) && error.msg.contains("E0277")), "{value}: {errors:?}");
    }
    for value in ["1u8", "1u16"] {
        let errors = check(value);
        assert!(errors.is_empty(), "{value}: {errors:?}");
    }
    let expected = source.replace("choice.choose(VALUE, true);", "let _: u16 = choice.choose(1, true);");
    let errors = Session::new(Options::default()).check(&expected);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn standard_operator_impl_requires_a_local_type() {
    let check = |source: &str| Session::new(Options::default()).check(source);
    let nonlocal = r#"struct Local;
impl std::ops::AddAssign<[Local; 1]> for &[u8] {
    fn add_assign(&mut self, _rhs: [Local; 1]) {}
}
fn main() {}"#;
    let errors = check(nonlocal);
    assert!(errors.iter().any(|error| error.line == 2 && error.msg.contains("E0117")), "{errors:?}");

    let local = r#"struct Local;
impl std::ops::Add<Local> for u8 {
    type Output = u8;
    fn add(self, _rhs: Local) -> Self::Output { self }
}
impl std::ops::Neg for &Local {
    type Output = i32;
    fn neg(self) -> Self::Output { 0 }
}
fn main() {}"#;
    let errors = check(local);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn concrete_impl_projection_requires_its_trait_arguments() {
    let source = r#"trait Project<A = u8> { type Item; }
trait Uses<T> {}
struct Subject;
struct Owner;
impl Project for Subject { type Item = bool; }
impl Uses<<Subject as Project<u16>>::Item> for Owner {}
fn main() {}"#;
    let check = |source: &str| Session::new(Options::default()).check(source);
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 6 && d.msg.contains("Subject: Project<u16>")
        && d.msg.contains("E0277")), "{errors:?}");
    for projection in ["Project<u8>", "Project"] {
        let errors = check(&source.replace("Project<u16>", projection));
        assert!(errors.is_empty(), "{projection}: {errors:?}");
    }
}

#[test]
fn coherence_normalizes_projected_trait_arguments_after_matching() {
    let source = r#"trait Map<R> { type Output; }
trait Target<R, V> {}
struct S;
impl Map<u8> for S { type Output = u16; }
impl Map<u16> for S { type Output = u32; }
impl Target<u8, u16> for S {}
impl<T: Map<R>, R> Target<R, PROJECTED> for T {}
fn main() {}"#;
    for projection in ["T::Output", "<T as Map<R>>::Output"] {
        let source = source.replace("PROJECTED", projection);
        let check = |s: &str| Session::new(Options::default()).check(s);
        let errors = check(&source);
        assert!(errors.iter().any(|d| d.line == 7 && d.msg.contains("E0119")), "{projection}: {errors:?}");
        let disjoint = source.replace("impl Target<u8, u16>", "impl Target<u16, u16>");
        let errors = check(&disjoint);
        assert!(errors.is_empty(), "{projection}: {errors:?}");
    }
}

#[test]
fn coherence_distinguishes_projected_arguments_on_the_same_nominal_type() {
    let source = r#"trait Map<R> { type Output; }
trait Target<R, V> {}
struct S;
struct Wrapper<T>(T);
impl Map<u8> for S { type Output = u16; }
impl Map<u16> for S { type Output = u32; }
impl Target<u8, u16> for Wrapper<S> {}
impl<T: Map<R>, R> Target<R, PROJECTED> for Wrapper<T> {}
fn main() {}"#;
    let check = |source: &str| Session::new(Options::default()).check(source);
    for projection in ["T::Output", "<T as Map<R>>::Output"] {
        let source = source.replace("PROJECTED", projection);
        let errors = check(&source);
        assert!(errors.iter().any(|d| d.line == 8 && d.msg.contains("E0119")), "{projection}: {errors:?}");
        let disjoint = source.replace("impl Target<u8, u16>", "impl Target<u16, u16>");
        let errors = check(&disjoint);
        assert!(errors.is_empty(), "{projection}: {errors:?}");
    }
}

#[test]
fn callable_output_constrains_impl_parameter_when_input_is_a_projection() {
    let source = r#"
trait Source { type Error; }
trait Service { type Error; }
struct Map<S, F>(S, F);

impl<S, F, Error> Service for Map<S, F>
where
    S: Source,
    F: FnOnce(INPUT) -> Error,
{
    type Error = Error;
}
fn main() {}
"#;
    for projection in ["S::Error", "<S as Source>::Error"] {
        let errors = Session::new(Options::default()).check(&source.replace("INPUT", projection));
        assert!(errors.is_empty(), "{projection}: {errors:?}");
    }
    let errors = Session::new(Options::default()).check(&source.replace("INPUT", "Error"));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].msg.contains("E0207"), "{errors:?}");
}

#[test]
fn dyn_associated_type_requires_its_lifetime_to_constrain_the_impl() {
    let source = r#"trait Out { type Item: ?Sized; }
struct Subject;
impl<'a> Out for Subject { type Item = dyn std::fmt::Debug + 'a; }
fn main() {}
"#;
    let check = |source: &str| Session::new(Options::default()).check(source);
    let errors = check(source);
    assert!(errors.iter().any(|error| error.line == 3 && error.msg.contains("E0207")), "{errors:?}");

    let constrained = source.replace("struct Subject;", "struct Subject<'a>(&'a u8);")
        .replace("Out for Subject", "Out for Subject<'a>");
    let errors = check(&constrained);
    assert!(errors.is_empty(), "{errors:?}");

    let higher_ranked = source.replace("dyn std::fmt::Debug + 'a", "dyn for<'b> Fn(&'b u8)");
    let errors = check(&higher_ranked);
    assert!(errors.is_empty(), "{errors:?}");

    let erased = source.replace("struct Subject;", "type Ignore<'a> = (); struct Subject;")
        .replace("dyn std::fmt::Debug + 'a", "dyn Fn(Ignore<'a>)");
    let errors = check(&erased);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn trait_where_self_outlives_bounds_apply_to_generic_callers() {
    let source = r#"
trait Layer<S> where Self: 'static {}
fn need_static<T: 'static>() {}
fn use_layer<S, L: Layer<S>>() {
    need_static::<Option<L>>();
}
fn main() {}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let diagnostics = check(&source.replace("where Self: 'static", ""));
    assert!(diagnostics.iter().any(|diagnostic| diagnostic.msg.contains("E0310")), "{diagnostics:?}");
}

#[test]
fn nonzero_char_in_a_c_signature_is_not_ffi_safe() {
    let source = r#"
#![deny(improper_ctypes)]
use std::num;
unsafe extern "C" {
    fn take(value: Result<num::NonZero<char>, ()>);
}
fn main() {}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let imported = source.replace("use std::num;", "use std::num::NonZero;").replace("num::NonZero<char>", "NonZero<char>");
    let local = imported.replace("use std::num::NonZero;", "#[repr(transparent)] struct NonZero<T>(*const T);");
    let reports_char = |diagnostics: Vec<zustc::Diagnostic>| {
        diagnostics.iter().any(|d| d.msg.contains("type `char`, which is not FFI-safe"))
    };
    assert!(reports_char(check(source)));
    assert!(reports_char(check(&imported)));
    assert!(!reports_char(check(&local)));
}

#[test]
fn foreign_signatures_check_value_layouts_and_fat_pointers() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(concat!(
        "#![deny(improper_ctypes)]\n",
        "struct Inner(u32);\n",
        "#[repr(C)] struct Outer(Inner);\n",
        "type Alias = Outer;\n",
        "unsafe extern \"C\" { fn receive(value: Alias); }\n",
        "fn main() {}\n",
    ));
    assert!(diagnostics.iter().any(|d| d.line == 5 && d.msg.contains("type `Inner`, which is not FFI-safe")), "{diagnostics:?}");

    let diagnostics = check("#![deny(improper_ctypes_definitions)]\nextern \"C\" fn receive(_: *const [u8]) {}\nfn main() {}\n");
    assert!(diagnostics.iter().any(|d| d.line == 2 && d.msg.contains("type `[u8]`, which is not FFI-safe")), "{diagnostics:?}");

    let diagnostics = check(concat!(
        "#![deny(improper_ctypes, improper_ctypes_definitions)]\n",
        "#[repr(C)] struct Node { next: *const Node, value: u8 }\n",
        "struct RustOnly(u8);\n",
        "unsafe extern \"C\" { fn use_node(_: *const Node); }\n",
        "extern \"C\" fn opaque(_: *const RustOnly) {}\n",
        "#[expect(improper_ctypes_definitions)] extern \"C\" fn suppressed(_: &[u8]) {}\n",
        "fn main() {}\n",
    ));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_generic_where_bound_can_supply_methods_on_a_slice_reference() {
    let source = r#"
trait Compare<T> {
    fn compare(&self, other: T) -> bool;
}

impl<'a, 'b> Compare<&'b [u8]> for &'a [u8] {
    fn compare(&self, other: &'b [u8]) -> bool { *self == other }
}

struct Bytes(Vec<u8>);

impl Bytes {
    fn as_bytes(&self) -> &[u8] { &self.0 }
}

impl<'a, T> Compare<T> for &'a Bytes
where
    &'a [u8]: Compare<T>,
{
    fn compare(&self, other: T) -> bool {
        let bytes = (*self).as_bytes();
        bytes.compare(other)
    }
}

fn main() {}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong = source.replace("bytes.compare(other)", "let result: u16 = bytes.compare(other); result != 0");
    let diagnostics = session.check(&wrong);
    assert!(diagnostics.iter().any(|diagnostic| diagnostic.msg.contains("mismatched types")), "{diagnostics:?}");
}

#[test]
fn bufreader_satisfies_a_bufread_bound_without_direct_method_calls() {
    let source = r#"
use std::{fs::File, io::{BufRead, BufReader}};
fn accepts_bufread<T: BufRead>(_: T) {}
fn load(file: File) {
    accepts_bufread(BufReader::new(file));
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn bound_method_calls_in_macro_expansions_check_like_written_calls() {
    let source = include_str!("acg/spaced_bound_method_calls.rs");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn const_unit_arguments_require_a_matching_trait_instance() {
    let source = include_str!("acg/const_unit_argument_bound_inference.rs");
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let wrong_owner = source.replace("Tick::scale::<i64>(Window)", "Tick::scale::<i64>(Window::<3>)");
    let errors = check(&wrong_owner);
    assert!(errors.iter().any(|error| error.msg.contains("Window<") && error.msg.contains("MultipleOf") && error.msg.contains("E0277")), "{errors:?}");

    let ambiguous = format!("{source}\nimpl MultipleOf<Tick, i64> for Window<5> {{ const VALUE: i64 = 5; }}");
    let errors = check(&ambiguous);
    assert!(!errors.is_empty(), "ambiguous const arguments should require a type annotation");

    // An impl that leaves a defaulted trait argument out does not stop the search.
    let defaulted = r#"
#[derive(Clone, Copy)]
struct Tick;
#[derive(Clone, Copy)]
struct Window<const N: u128 = 1>;
trait MultipleOf<Unit, Output = u32> { const VALUE: Output; }
impl MultipleOf<Tick> for Window<3> { const VALUE: u32 = 3; }
impl MultipleOf<Tick, u16> for Window<2> { const VALUE: u16 = 2; }
fn scale<Output, Larger: MultipleOf<Tick, Output> + Copy>(_: Larger) -> Output { Larger::VALUE }
fn main() {
    let narrow: u16 = scale(Window);
    let wide: u32 = scale(Window);
    assert_eq!((narrow, wide), (2, 3));
}
"#;
    let errors = check(defaulted);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_macro_can_borrow_a_field_through_a_generic_receiver() {
    let source = r#"
macro_rules! field { ($receiver:expr) => { $receiver.0 }; }
macro_rules! forward { ($receiver:expr) => { field!($receiver) }; }
trait Measure { fn measure(self: &Self) -> usize; }
struct Wrapper<T>(T);

impl<T: Measure> Measure for Wrapper<T> {
    fn measure(self: &Self) -> usize { forward!(self).measure() }
}

struct Owned(Vec<u8>);
impl Measure for Owned {
    fn measure(self: &Self) -> usize { self.0.len() }
}

fn main() {
    let wrapper = Wrapper(Owned(vec![1, 2]));
    println!("{}", wrapper.measure());
}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let block = source.replace("forward!(self)", "({ self.0 })");
    let diagnostics = session.check(&block);
    assert!(diagnostics.iter().any(|error| error.msg.contains("cannot move out")), "{diagnostics:?}");
}

#[test]
fn explicit_slice_index_calls_keep_the_receivers_index_bound() {
    let source = r#"
use std::ops::{Index, IndexMut};

struct Items<T>(Vec<T>);

impl<T, I> Index<I> for Items<T>
where
    [T]: Index<I>,
{
    type Output = <[T] as Index<I>>::Output;

    fn index(&self, index: I) -> &Self::Output {
        Index::index(self.0.as_slice(), index)
    }
}

impl<T, I> IndexMut<I> for Items<T>
where
    [T]: IndexMut<I>,
{
    fn index_mut(&mut self, index: I) -> &mut Self::Output {
        IndexMut::index_mut(self.0.as_mut_slice(), index)
    }
}

fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn opaque_returned_closure_must_match_its_declared_signature() {
    let source = r#"
fn make() -> u32 { 17 }
fn wrapped() -> impl FnMut(u32) -> u32 {
    let n = make();
    move |value: bool| if value { n } else { 0 }
}
fn main() {}
"#;
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let diagnostics = check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("type mismatch in closure arguments")), "{diagnostics:?}");

    let eager = source.replace("let n = make();", "let n: u32 = make();");
    let diagnostics = check(&eager);
    assert!(diagnostics.iter().any(|d| d.msg.contains("type mismatch in closure arguments")), "{diagnostics:?}");

    let wrong_return = source.replace("move |value: bool| if value { n } else { 0 }", "move |value| -> bool { n == value }");
    let diagnostics = check(&wrong_return);
    assert!(diagnostics.iter().any(|d| d.msg.contains("but it returns `bool`")), "{diagnostics:?}");
}

#[test]
fn trait_arguments_constrain_an_inferred_impl_type() {
    let source = r#"
use std::{marker::PhantomData, mem::MaybeUninit};

trait PointsTo<T> {}
struct Shared<T>(MaybeUninit<T>);
impl<T> PointsTo<T> for Shared<T> {}

struct Slot<T>(PhantomData<T>);
impl<T> Slot<T> {
    fn store<P: PointsTo<T>>(&self, _: P) {}
}

fn populate<T>(slot: &Slot<T>) {
    let value = Shared(MaybeUninit::uninit());
    slot.store(value);
}

fn main() {
    populate(&Slot::<u8>(PhantomData));
}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let ambiguous = source
        .replace("impl<T> PointsTo<T> for Shared<T> {}", "impl<T> PointsTo<T> for Shared<T> {}\nimpl PointsTo<u8> for Shared<u16> {}")
        .replace("fn populate<T>(slot: &Slot<T>)", "fn populate(slot: &Slot<u8>)");
    let diagnostics = check(&ambiguous);
    assert!(diagnostics.iter().any(|d| d.msg.contains("cannot infer type parameter `T`")), "{diagnostics:?}");

    let literal = source
        .replace("struct Shared<T>(MaybeUninit<T>);", "struct Shared<T>(T);")
        .replace("fn populate<T>(slot: &Slot<T>)", "fn populate(slot: &Slot<u32>)")
        .replace("Shared(MaybeUninit::uninit())", "Shared(9)")
        .replace("Slot::<u8>(PhantomData)", "Slot::<u32>(PhantomData)");
    let diagnostics = check(&literal);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn opaque_trait_arguments_constrain_a_forwarded_closure() {
    let source = r#"
trait Stream {
    type Item;
    fn take(&mut self) -> Self::Item;
}

impl Stream for u8 {
    type Item = u8;
    fn take(&mut self) -> u8 { *self }
}

trait Parser<I, O, E> {
    fn parse(&mut self, input: &mut I) -> Result<O, E>;
}

impl<I, O, E, F> Parser<I, O, E> for F
where F: FnMut(&mut I) -> Result<O, E>,
{
    fn parse(&mut self, input: &mut I) -> Result<O, E> { self(input) }
}

fn forward<I, O, E>(parser: impl Parser<I, O, E>) -> impl Parser<I, O, E> {
    parser
}

fn token<I: Stream, E>(input: &mut I) -> Result<I::Item, E> {
    Ok(input.take())
}

fn wrapped<I: Stream, E>() -> impl Parser<I, I::Item, E> {
    forward(|input: &mut I| token(input))
}

fn direct<I: Stream, E>() -> impl Parser<I, I::Item, E> {
    |input: &mut I| token(input)
}

fn main() {
    let _: Result<u8, u16> = wrapped::<u8, u16>().parse(&mut 1);
    let _: Result<u8, u16> = direct::<u8, u16>().parse(&mut 2);
}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong = source.replace("forward(|input: &mut I| token(input))", "forward(|input: &mut I| token::<I, u8>(input))");
    let diagnostics = session.check(&wrong);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types")), "{diagnostics:?}");
}

#[test]
fn trait_arguments_constrain_bare_integer_literals() {
    let source = r#"
trait Sample {}
impl Sample for u32 {}
impl Sample for i32 {}
trait SampleBorrow<X: Sample> { fn get(&self) -> &X; }
impl<X: Sample> SampleBorrow<X> for X { fn get(&self) -> &X { self } }
impl<X: Sample> SampleBorrow<X> for &X { fn get(&self) -> &X { self } }

struct Uniform<X>(X);
impl<X: Sample + Copy> Uniform<X> {
    fn new<B: SampleBorrow<X>>(value: B) -> Uniform<X> { Uniform(*value.get()) }
    fn sample(&self) -> X { self.0 }
}
fn main() {
    let uniform = Uniform::new(42);
    let value = uniform.sample();
    let result: u32 = value;
    println!("{result}");
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn trait_argument_candidates_use_the_same_type_variable() {
    let source = r#"
struct Shared<T>(std::mem::MaybeUninit<T>);
trait Pick<X> { fn pick(&self); }
impl Pick<Shared<u8>> for Shared<u8> { fn pick(&self) {} }
impl Pick<Shared<u16>> for Shared<u8> { fn pick(&self) {} }
fn consume<P: Pick<P>>(_: P) {}
fn main() {
    consume(Shared(std::mem::MaybeUninit::uninit()));
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn trait_argument_inference_applies_the_impl_bound() {
    let source = r#"
use std::mem::MaybeUninit;
trait Choice<T> {}
trait Marker { fn marker(&self); }
impl Marker for MaybeUninit<u32> { fn marker(&self) {} }
struct Wrap<T>(T);
impl<T: Marker> Choice<u8> for Wrap<T> {}
fn choose<R: Choice<u8>>(_: R) {}
fn main() {
    choose(Wrap(MaybeUninit::uninit()));
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn trait_arguments_infer_the_receiver_seen_by_a_closure() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = r#"
trait Pointer {
    type Target;
    fn as_const_ptr(&self) -> *const Self::Target;
}
trait IntoPointer<P> { fn into_pointer(self) -> Option<P>; }
impl<T> IntoPointer<*mut T> for *mut T {
    fn into_pointer(self) -> Option<*mut T> { if self.is_null() { None } else { Some(self) } }
}
struct Whole { part: i32 }
impl Pointer for *mut Whole {
    type Target = Whole;
    fn as_const_ptr(&self) -> *const Whole { *self }
}
type Owner<T> = ManagedPointer<*mut T>;
struct ManagedPointer<P: Pointer>(P);
struct View<'a, T>(*const T, std::marker::PhantomData<&'a T>);
impl<P: Pointer> ManagedPointer<P> {
    fn new<V: IntoPointer<P>>(value: V) -> Result<Self, ()> { value.into_pointer().map(Self).ok_or(()) }
    fn as_const_ptr(&self) -> *const P::Target { self.0.as_const_ptr() }
    fn project<'a, C>(&'a self, f: unsafe fn(&'a Self) -> *const C) -> Result<View<'a, C>, ()> {
        let ptr = unsafe { f(self) };
        if ptr.is_null() { return Err(()); }
        Ok(View(ptr, std::marker::PhantomData))
    }
}
unsafe extern "C" fn part(ptr: *const Whole) -> *const i32 { unsafe { &(*ptr).part } }
fn sample() -> Result<(), ()> {
    let mut val = Whole { part: 7 };
    let owner = Owner::new(&mut val as *mut Whole)?;
    let field = owner.project(unsafe { |owner| part(owner.as_const_ptr()) })?;
    assert_eq!(unsafe { *field.0 }, 7);
    Ok(())
}
fn main() { sample().unwrap(); }
    "#;
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let forwarding = r#"
struct Forward<T>(T);
impl<T, P> IntoPointer<P> for Forward<T> where T: IntoPointer<P> {
    fn into_pointer(self) -> Option<P> { self.0.into_pointer() }
}
    "#;
    let forwarded = format!("{forwarding}{}", source.replace(
        "Owner::new(&mut val as *mut Whole)", "Owner::new(Forward(&mut val as *mut Whole))",
    ));
    let diagnostics = check(&forwarded);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let alternative = r#"
struct Other;
impl Pointer for *mut Other {
    type Target = Other;
    fn as_const_ptr(&self) -> *const Other { *self }
}
impl IntoPointer<*mut Other> for *mut Whole {
    fn into_pointer(self) -> Option<*mut Other> { None }
}
    "#;
    let ambiguous = format!("{alternative}{source}");
    let diagnostics = check(&ambiguous);
    assert!(diagnostics.iter().any(|d| d.msg.contains("cannot infer type parameter `P`")), "{diagnostics:?}");
    let explicit = ambiguous.replace("Owner::new", "Owner::<Whole>::new");
    let diagnostics = check(&explicit);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn trait_argument_inference_preserves_omitted_defaults() {
    let source = r#"
use std::mem::MaybeUninit;
trait Choice<T, U = u8> { fn marker(&self); }
struct Wrap<T>(MaybeUninit<T>);
impl Choice<u16, u8> for Wrap<u32> { fn marker(&self) {} }
fn choose<R: Choice<u16>>(_: R) {}
fn main() {
    choose(Wrap(MaybeUninit::uninit()));
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn impl_trait_is_checked_in_nested_type_positions() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let valid = "fn accept(_: impl Iterator<Item = Option<impl Copy>>) {}\nfn main() {}";
    let diagnostics = check(valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let nested = "trait Outer<T> {}\nfn invalid(_: impl Outer<Option<\nimpl\nCopy>>) {}\nfn main() {}";
    let diagnostics = check(nested);
    assert!(diagnostics.iter().any(|error| error.line == 3 && error.msg.contains("nested `impl Trait` is not allowed")), "{diagnostics:?}");
    let projected = "trait Outer<T> { type Part; }\nfn invalid(_: <() as Outer<\nimpl\nCopy>>::Part) {}\nfn main() {}";
    let diagnostics = check(projected);
    assert!(diagnostics.iter().any(|error| error.line == 3 && error.msg.contains("`impl Trait` is not allowed in paths")), "{diagnostics:?}");
}

#[test]
fn const_raw_pointer_operations_check_known_allocations() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "const DATA: [u32; 2] = [1, 2];\n\
                  const PTR: *const u32 = unsafe { DATA.as_ptr().add(2) };\n\
                  const VALUE: u32 = unsafe { DATA.as_ptr().byte_add(1).read_unaligned() };\n\
                  const UNUSED: u32 = if false { unsafe { PTR.read() } } else { 0 };\n\
                  fn main() {}";
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for (bad, line, message) in [
        (source.replace("if false", "if true"), 4, "at or beyond the end of the allocation"),
        (source.replace("add(2)", "add(3)"), 2, "pointer offset is outside its allocation"),
        (source.replace(".read_unaligned()", ".read()"), 3, "but alignment 4 is required"),
    ] {
        let diagnostics = check(&bad);
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains(message) && d.msg.contains("E0080")), "{diagnostics:?}");
    }
}

#[test]
fn raw_pointer_byte_offsets_check_safety_and_arguments() {
    let check = |call: &str| {
        let source = format!("fn main() {{ let word = 1u32; let ptr = &raw const word; let _ = {call}; }}");
        Session::new(Options { jobs: 1, ..Options::default() }).check(&source)
    };
    let diagnostics = check("ptr.wrapping_byte_offset(-1)");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for (call, code) in [
        ("ptr.byte_add(0)", "E0133"),
        ("ptr.wrapping_byte_add()", "E0061"),
        ("ptr.wrapping_byte_sub::<u16>(0)", "E0107"),
        ("ptr.wrapping_byte_offset(0usize)", "mismatched types"),
    ] {
        let diagnostics = check(call);
        assert!(diagnostics.iter().any(|d| d.msg.contains(code)), "{call}: {diagnostics:?}");
    }
}

#[test]
fn byte_literals_reject_unescaped_non_ascii() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(r#"fn main() { let _ = b'\xE9'; let _ = b"\xE9"; let _ = br"abc"; let _ = "é"; }"#);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for (literal, kind, line) in [
        ("b'é'", "byte literal", 1),
        ("b\"\né\"", "byte string literal", 2),
        ("br#\"\né\"#", "raw byte string literal", 2),
    ] {
        let diagnostics = check(&format!("fn main() {{ let _ = {literal}; }}"));
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains(&format!("non-ASCII character in {kind}"))), "{diagnostics:?}");
    }
}

#[test]
fn trait_method_argument_opaque_parameters_are_part_of_the_signature() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "trait Accept { fn accept(_: Option<impl Copy>); }\n\
                  impl Accept for () { fn accept(_: Option<impl Copy>) {} }\n\
                  fn main() {}";
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let named = source.replace("fn accept(_: Option<impl Copy>) {}", "fn accept<__impl0: Copy>(_: Option<__impl0>) {}");
    let diagnostics = check(&named);
    assert!(diagnostics.iter().any(|error| error.line == 2 && error.msg.contains("E0643")), "{diagnostics:?}");
    let concrete = source.replace("fn accept(_: Option<impl Copy>) {}", "fn accept(_: Option<i32>) {}");
    let diagnostics = check(&concrete);
    assert!(diagnostics.iter().any(|error| error.line == 2 && error.msg.contains("E0049")), "{diagnostics:?}");
}

#[test]
fn nested_shared_closure_requires_fn() {
    let source = r#"
fn accept<F: Fn(&str) -> usize>(_: F) {}
fn main() {
    let mut value = String::new();
    let append = |part: &str| {
        value.push_str(part);
        value.len()
    };
    accept(&&append);
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("only implements the `FnMut` trait") || d.msg.contains("only implements `FnMut`")), "{diagnostics:?}");
}

#[test]
fn well_formed_trait_bounds_check_type_arguments() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "trait Requires<T: Eq + ?Sized> {}\n\
                  fn check<A, T: PartialEq + Eq>()\n\
                      where A: Requires<T> {}\n\
                  trait Caller: Eq { fn call<A>() where A: Requires<Self> {} }\n\
                  fn main() {}\n";
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check(&source.replace("PartialEq + Eq", "PartialEq"));
    assert!(errors.iter().any(|error| error.line == 3 && error.msg.contains("T: Eq") && error.msg.contains("E0277")), "{errors:?}");
    let errors = check(&source.replace("Caller: Eq", "Caller"));
    assert!(errors.iter().any(|error| error.line == 4 && error.msg.contains("Self: Eq") && error.msg.contains("E0277")), "{errors:?}");
}

#[test]
fn trait_method_types_check_their_type_argument_bounds() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "struct NeedsEq<T: Eq + ?Sized>(Box<T>);\n\
                  trait Key: Eq {}\n\
                  trait Caller OWNER_BOUND {\n\
                      fn call(&self, _: &NeedsEq<Self>) METHOD_BOUND {}\n\
                  }\n\
                  fn main() {}\n";
    let signature = |owner, method| source.replace("OWNER_BOUND", owner).replace("METHOD_BOUND", method);
    for valid in [signature("where Self: Key", ""), signature(": Eq", ""), signature("", "where Self: Eq")] {
        let errors = check(&valid);
        assert!(errors.is_empty(), "{valid}\n{errors:?}");
    }
    let invalid = signature("", "");
    let errors = check(&invalid);
    assert!(errors.iter().any(|error| error.line == 4 && error.msg.contains("Self: Eq") && error.msg.contains("E0277")), "{errors:?}");
}

#[test]
fn well_formed_types_use_blanket_impls_for_parameters() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = r#"
trait Parent {}
trait Child: Parent {}
impl<T: Parent> Child for T {}
struct NeedsChild<T: Child + ?Sized>(*const T);
struct Holds<T: Parent> { field: NeedsChild<T> }
fn takes<T: Parent>(_: NeedsChild<T>) {}
fn main() {}
"#;
    assert!(check(source).is_empty());
    for invalid in [
        source.replace("struct Holds<T: Parent>", "struct Holds<T>"),
        source.replace("struct Holds<T: Parent>", "struct Holds<T: Parent + ?Sized>"),
        source.replace("impl<T: Parent> Child for T {}", "impl<T: Parent + 'static> Child for T {}"),
    ] {
        let errors = check(&invalid);
        assert!(errors.iter().any(|error| error.msg.contains("T: Child") && error.msg.contains("E0277")), "{errors:?}");
    }

    let source = r#"
trait Feed { type Item; }
trait TryFeed: Feed {}
impl<S: ?Sized, T, E> TryFeed for S where S: Feed<Item = Result<T, E>> {}
struct Needs<S: ?Sized + TryFeed>(*const S);
impl<S: ?Sized, T, E> Needs<S> where S: Feed<Item = Result<T, E>> {}
fn main() {}
"#;
    for valid in [source.to_string(), source.replace("impl<S: ?Sized, T, E> Needs", "impl<E, S: ?Sized, T> Needs")] {
        let errors = check(&valid);
        assert!(errors.is_empty(), "{errors:?}");
    }
    for invalid in [
        source.replace("Needs<S> where S: Feed<Item = Result<T, E>>", "Needs<S> where S: Feed<Item = (T, E)>"),
        source.replace("S: ?Sized, T, E> TryFeed", "S: ?Sized, T: Copy, E> TryFeed"),
    ] {
        let errors = check(&invalid);
        assert!(errors.iter().any(|error| error.msg.contains("S: TryFeed") && error.msg.contains("E0277")), "{errors:?}");
    }
}

#[test]
fn numeric_tuple_patterns_respect_field_visibility() {
    let check = |src| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let src = r#"
mod fields {
    #[derive(Default)]
    pub struct Pair(pub Option<Result<u8, u16>>, u8);
}
fn main() {
    let fields::Pair { 0: _, .. } = fields::Pair::default();
    let fields::Pair { 1: _, .. } = fields::Pair::default();
}
"#;
    let errors = check(src);
    assert!(errors.iter().any(|d| d.line == 8 && d.msg == "field `1` of struct `Pair` is private (E0451)"), "{errors:?}");
    let public = src.replace("u16>>, u8", "u16>>, pub u8");
    let errors = check(&public);
    assert!(errors.is_empty(), "{errors:?}");
    for src in [
        "fn main() { let Box { 1: _, .. }: Box<()>; }",
        "fn main() { let std::boxed::Box::<()> { 1: _, .. }; }",
    ] {
        let errors = check(src);
        assert!(errors.iter().any(|d| d.msg == "field `1` of struct `Box` is private (E0451)"), "{errors:?}");
    }
    let errors = check("struct Box<T>(T, u16);\nfn main() { let Box::<()> { 1: _, .. }; }");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn utf16_iterator_cannot_outlive_its_string() {
    let source = r#"
fn main() {
    let iter;
    {
        let text = String::from("😀");
        iter = text.encode_utf16();
    }
    for unit in iter { println!("{unit}"); }
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("`text` does not live long enough")), "{diagnostics:?}");
}

#[test]
fn slice_observers_follow_multiple_deref_steps() {
    let source = r#"use std::ops::Deref;
use std::sync::Arc;
struct Slice(Box<[u8]>);
impl Deref for Slice {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}
fn read(value: &Arc<Slice>) -> u8 {
    assert_eq!(value.len(), 2);
    assert!(!value.is_empty());
    unsafe { *value.as_ptr() }
}
fn main() {
    let value = Arc::new(Slice(Box::new([7, 9])));
    assert_eq!(read(&value), 7);
}
"#;
    let mut s = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
    let errors = s.check(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn reference_trait_method_precedes_deref_to_a_slice() {
    let source = r#"
use std::ops::Deref;

struct Bytes([u8]);

impl Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}

trait Stream {
    type Checkpoint;
    fn checkpoint(&self) -> Self::Checkpoint;
}

impl<T> Stream for &[T] {
    type Checkpoint = bool;
    fn checkpoint(&self) -> Self::Checkpoint { self.is_empty() }
}

impl Stream for &Bytes {
    type Checkpoint = usize;
    fn checkpoint(&self) -> Self::Checkpoint { self.len() }
}

fn checkpoint(bytes: &&Bytes) -> usize { bytes.checkpoint() }

fn main() {}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn loop_loans_end_at_break_and_ref_patterns_copy_out_referents() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (the iterated loan is used where the loop asks for its next item: still live through a `continue`, a later
    // turn, or an item used after the mutation)
    for (src, msg) in [
        ("fn main() { let mut s = vec![1, 2]; for e in s.iter() { if *e == 2 { s.clear(); continue; } } }", "also borrowed as immutable"),
        ("fn main() { let mut s = vec![1, 2]; for e in s.iter() { if *e == 2 { s.clear(); } } }", "also borrowed as immutable"),
        ("fn main() { let mut s = vec![1, 2]; for e in &s { s.clear(); println!(\"{e}\"); break; } }", "also borrowed as immutable"),
        ("fn main() { let mut s = std::collections::HashMap::<u8, u8>::new(); for (k, _) in s.iter() { s.clear(); println!(\"{k}\"); break; } }", "also borrowed as immutable"),
        // (below a `&` pattern, a copied reference still holds what it points to borrows)
        ("fn main() { let mut x = 5; let r = &x; let rr = &r; let &e = rr; x = 6; println!(\"{e}\"); }", "because it is borrowed"),
        ("fn main() { let mut v = vec![1]; let e = { let &e = &&v[0]; e }; v.push(2); println!(\"{e}\"); }", "also borrowed as immutable"),
        ("fn main() { let mut v = vec![1]; let w: Vec<&i32> = vec![&v[0]]; for &e in w.iter() { v.push(2); println!(\"{e}\"); } }", "also borrowed as immutable"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        "fn main() { let mut s = vec![1, 2]; for (i, e) in s.iter().enumerate().rev() { if *e == 2 { s.truncate(i); break; } } }",
        "fn main() { let mut s = vec![1, 2]; for e in s.iter() { s.push(*e); break; } }",
        "fn main() { let mut s = vec![1, 2]; 'o: for _ in 0..2 { for e in s.iter() { if *e == 2 { s.clear(); continue 'o; } } } }",
        "fn main() { let x = 1; let mut w: Vec<&i32> = vec![&x]; if let Some(&e) = w.first() { w.clear(); println!(\"{e}\"); } }",
        "use std::collections::HashMap; struct E(u32); struct A<'a> { m: HashMap<u8, &'a E>, n: u32 }
         impl<'a> A<'a> { fn v(&mut self, e: &'a E) -> u32 { self.n += 1; e.0 }
             fn g(&mut self) -> u32 { if let Some(&e) = self.m.get(&1) { self.v(e) } else { 0 } } } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn a_callback_reborrowing_through_a_shared_reference_copies_it_out() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let program = |body: &str| format!("use std::collections::HashMap; struct E(u32); struct A<'a> {{ m: HashMap<u8, &'a E>, n: u32 }}
         impl<'a> A<'a> {{ fn v(&mut self, e: &E) -> u32 {{ self.n += 1; e.0 }}
             fn g(&mut self) -> u32 {{ match self.m.get(&1).map({body}) {{ Some(e) => {{ let n = self.v(e); n + e.0 }} None => 0 }} }} }} fn main() {{}}");
    // (`&**e` of a `&&'a E`: the `&'a E` the map holds, not a loan of the map)
    let ds = check(&program("|e| &**e"));
    assert!(ds.is_empty(), "{ds:?}");
    // (`&*e`: a borrow of the map's own entry; nor through a `&mut` the shared reference points to)
    let ds = check(&program("|e| &*e"));
    assert!(ds.iter().any(|d| d.msg.contains("also borrowed as immutable")), "{ds:?}");
    let src = "fn main() { let mut x = 1; let mut v: Vec<&mut i32> = vec![&mut x]; let r = v.first().map(|e| &**e); v.clear(); println!(\"{:?}\", r); }";
    let ds = check(src);
    assert!(ds.iter().any(|d| d.msg.contains("also borrowed as immutable")), "{ds:?}");
}

#[test]
fn a_reference_five_structs_down_implies_its_outlives_bound() {
    // (png's `&mut StreamWriter<'a, W>`: a `Wrapper<'a, W>` of a `ChunkWriter<'a, W>` of a `ChunkOutput<'a, W>` of a
    // `&'a mut Writer<W>` implies W: 'a, so the method's `Wrapper<'a, W>` values are well formed)
    let src = "pub struct Writer<W> { w: W }
pub enum ChunkOutput<'a, W> { Borrowed(&'a mut Writer<W>) }
pub struct ChunkWriter<'a, W> { writer: ChunkOutput<'a, W>, index: usize }
pub enum Wrapper<'a, W> { Chunk(ChunkWriter<'a, W>), None }
impl<'a, W> Wrapper<'a, W> {
    fn take(&mut self) -> Wrapper<'a, W> { std::mem::replace(self, Wrapper::None) }
}
pub struct StreamWriter<'a, W> { writer: Wrapper<'a, W> }
impl<'a, W> StreamWriter<'a, W> {
    pub fn finish(&mut self) -> usize { match self.writer.take() { Wrapper::Chunk(c) => c.index, Wrapper::None => 0 } }
    pub fn reset(&mut self, w: Wrapper<'a, W>) { let old = self.writer.take(); self.writer = w; drop(old); }
}
// (and one struct more, as dashmap's set::Iter around its map::Iter)
pub struct Outer<'a, W> { inner: StreamWriter<'a, W> }
impl<'a, W> Outer<'a, W> {
    pub fn finish(&mut self) -> usize { match self.inner.writer.take() { Wrapper::Chunk(c) => c.index, Wrapper::None => 0 } }
}
fn main() {}
";
    let ds = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn borrowing_an_unsized_deref_target_mutably_requires_deref_mut() {
    let src = r#"
use std::ops::Deref;
trait Target {}
struct Inner;
impl Target for Inner {}
struct Wrapper(Inner);
impl Deref for Wrapper {
    type Target = dyn Target;
    fn deref(&self) -> &Self::Target { &self.0 }
}
fn borrow(wrapper: &mut Wrapper) -> &mut dyn Target { &mut **wrapper }
fn main() {}
"#;
    let errors = Session::new(Options::default()).check(src);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, 11);
    assert!(errors[0].msg.contains("without `DerefMut` (E0596)"), "{errors:?}");
}

#[test]
fn dynamic_formatters_check_the_receiver_type_and_object_lifetime() {
    let cases = [
        (r#"
trait Tr<T> {}
struct S;
impl Tr<u16> for S {}
impl std::fmt::Display for dyn Tr<u8> + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("u8") }
}
fn main() { let value: &dyn Tr<u16> = &S; println!("{}", value); }
"#, "doesn't implement `Display`"),
        (r#"
trait Tr {}
struct S;
impl Tr for S {}
impl std::fmt::Display for dyn Tr + Send + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Send") }
}
fn main() { let value: &dyn Tr = &S; println!("{}", value); }
"#, "doesn't implement `Display`"),
        (r#"
trait Tr {}
struct S<'a>(&'a u8);
impl Tr for S<'_> {}
impl std::fmt::Display for dyn Tr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("static") }
}
fn show<'a>(s: &'a S<'a>) { let value: &(dyn Tr + 'a) = s; println!("{}", value); }
fn main() { let data = 7; show(&S(&data)); }
"#, "`'a` must outlive `'static`"),
    ];
    for (source, message) in cases {
        let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
        assert!(diagnostics.iter().any(|d| d.msg.contains(message)), "{diagnostics:?}");
    }
}

#[test]
fn body_error_column_on_an_items_first_line() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    for (prefix, body, expected) in [
        ("fn f(x: u8) -> u8 { x } ", "fn g(y: u16) -> u16 { let q: u8 = y; 0 }", (1, 59)),
        ("/* あ */  ", "fn g(y: u16) -> u16 { let q: u8 = y; 0 }", (1, 44)),
        ("fn f() {} ", "fn g(y: u16) -> u16 {\n    let q: u8 = y; 0 }", (2, 17)),
    ] {
        let diagnostics = s.check(&format!("{prefix}{body}\nfn main() {{}}"));
        let d = diagnostics.iter().find(|d| d.msg.contains("mismatched types")).unwrap();
        assert_eq!((d.line, d.col), expected, "{prefix}{body}");
    }
    let src = "fn main() { fn inner() { let x = String::new(); drop(x); drop(x); } inner(); }";
    let diagnostics = s.check(src);
    let d = diagnostics.iter().find(|d| d.msg.contains("use of moved value")).unwrap();
    assert_eq!((d.line, d.col), (1, 63));
    assert!(d.msg.contains("(moved at 1:54)"), "{d:?}");
}

#[test]
fn generic_operators_move_their_operands() {
    let mut session = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    for (source, moved) in [
        ("\nfn f<T: std::ops::Not<Output = T>>(value: T) {\n    let _ = !value;\n    drop(value);\n}\nfn main() {}", "value"),
        ("use std::ops::Sub;\nfn f<L: Sub<R, Output = ()>, R>(left: L, right: R) {\n    let _ = left - right;\n    drop(left);\n}\nfn main() {}", "left"),
        ("use std::ops::Sub;\nfn f<L: Sub<R, Output = ()>, R>(left: L, right: R) {\n    let _ = left - right;\n    drop(right);\n}\nfn main() {}", "right"),
    ] {
        let diagnostics = session.check(source);
        assert!(diagnostics.iter().any(|d| d.line == 4 && d.msg.contains(&format!("use of moved value: `{moved}`"))), "{diagnostics:?}");
    }
    let source = "use std::ops::Not;\nfn f<T: Copy + Not<Output = T>>(value: T) {\n    let _ = !value;\n    drop(value);\n}\nfn main() { f(false); }";
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn reports_all_errors_and_recovers() {
    let src = "enum E { A(i64), B }\nfn f(e: E) -> i64 {\n    match e {\n        E::A(x, y) => x,\n        E::B => 0,\n    }\n}\nfn g() -> bool { 1 }\nfn h() -> u8 { 2 }\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.len(), 2, "{d:?}");
    assert_eq!((d[0].line, d[1].line), (4, 8));
    // After the fix the diagnostics disappear, and unchanged fns are skipped by their checked marks
    let fixed = src
        .replace("E::A(x, y)", "E::A(x)")
        .replace("-> bool { 1 }", "-> bool { true }");
    assert!(s.check(&fixed).is_empty());
    assert!(s.check(&fixed).is_empty());
}

/// Even if a caller hits the cache as "checked", type errors in a generic fn's body are reported
/// (because the checked mark stores the instances that fn requested, and they are requested again)
#[test]
fn generic_body_errors_with_cached_callers() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/traits.rs"))
        .unwrap();
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    assert!(s.check(&src).is_empty());
    let bad = src.replace(
        "    a.area() + b.area()\n",
        "    a.area() + b.area() + true\n",
    );
    assert_ne!(bad, src);
    let d = s.check(&bad);
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].msg.contains("expected `i64`, found `bool`"), "{d:?}");
    assert!(s.check(&src).is_empty());
}

/// Errors in a closure's body are reported on the right line (even if it is not called), and disappear once fixed.
/// Even after the checked mark is set, only the edited closure body is checked again
#[test]
fn closure_and_dyn_errors() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/closures.rs"))
        .unwrap();
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    assert!(s.check(&src).is_empty());
    let bad = src.replace("let add_k = |x| x + k;", "let add_k = |x| x + k + nope;");
    assert_ne!(bad, src);
    let d = s.check(&bad);
    assert_eq!(d.len(), 1, "{d:?}");
    let line = src.lines().position(|l| l.contains("let add_k")).unwrap() + 1;
    assert_eq!(d[0].line, line, "{d:?}");
    assert!(s.check(&src).is_empty());

    let dy = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/dyn_trait.rs"))
        .unwrap();
    assert!(s.check(&dy).is_empty());
    let bad = dy.replace("let d: &dyn Shape = &q;", "let d: &dyn Shape = &5u32;");
    assert_ne!(bad, dy);
    let d = s.check(&bad);
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].msg.contains("not implemented for `u32`"), "{d:?}");
}

/// Using the check record across edits (ChkMemo) gives the same diagnostics as checking with a new Session each time.
/// Keeps adding and removing statements that do / do not cause type errors in the bodies of the examples' fns (generic fns too)
#[test]
fn check_memo_matches_fresh_check() {
    edits_match_fresh_check(false);
}

/// And so does a session kept for edits (zust-analyzer's: the summaries, the items' refs and the program built are
/// kept from one analysis to the next, the program while no edit changes what its build reads)
#[test]
fn kept_session_matches_fresh_check() {
    edits_match_fresh_check(true);
}

fn edits_match_fresh_check(keep: bool) {
    let root = env!("CARGO_MANIFEST_DIR");
    let mut ps: Vec<_> = std::fs::read_dir(format!("{root}/examples")).unwrap().map(|e| e.unwrap().path()).collect();
    ps.sort();
    let stmts = ["let _q: u32 = 1;\n", "let _q: u32 = true;\n", "let _w = 1u8 + 2u16;\n", "let _e: i64 = 3;\n"];
    let mut rng: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |n: usize| -> usize {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % n as u64) as usize
    };
    let mut compared = 0;
    for p in ps.iter().filter(|p| p.extension().is_some_and(|e| e == "rs")).take(20) {
        let src = std::fs::read_to_string(p).unwrap();
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        if keep {
            s.keep_for_edits();
        }
        let mut cur = src.clone();
        for _ in 0..8 {
            let d1 = s.check(&cur);
            let d2 = Session::new(Options { jobs: 1, ..Options::default() }).check(&cur);
            let f = |d: &[zustc::Diagnostic]| d.iter().map(|x| (x.line, x.col, x.msg.clone())).collect::<Vec<_>>();
            assert_eq!(f(&d1), f(&d2), "{}", p.display());
            compared += 1;
            // (Add a statement at the start of a fn body (after `{\n`), or remove one that was added)
            let at: Vec<usize> = cur.match_indices(") {\n").map(|(i, _)| i + 4).collect();
            if at.is_empty() {
                break;
            }
            if next(3) == 0 && cur != src {
                cur = src.clone();
            } else {
                let i = at[next(at.len())];
                cur = format!("{}    {}{}", &cur[..i], stmts[next(stmts.len())], &cur[i..]);
            }
        }
    }
    assert!(compared > 50, "{compared}");
}

#[test]
fn associated_item_constraints_are_rejected_in_value_arguments() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let errors = check("fn main() {\n    0u8.clone::<\n        T = u8,\n    >();\n}\n");
    assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("associated item constraints are not allowed here (E0229)")), "{errors:?}");
    let errors = check("trait S { type C<T>; }\ntrait T { type A: S<C<i32 = u32> = ()>; }\nfn main() {}\n");
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("associated item constraints are not allowed here (E0229)")), "{errors:?}");
    let errors = check("fn f() -> std\n    <N = ()>::option::Option<()> { None }\nfn main() {}\n");
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("associated item constraints are not allowed here (E0229)")), "{errors:?}");
    let errors = check("trait S { type C; }\nfn borrow(_: &dyn S<C = u8>) {}\nfn main() {}\n");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn associated_type_of_an_unbounded_parameter_is_rejected() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for input in [
        "fn f<T>(\n    _: Option<T::Item>,\n) {}\nfn main() {}\n",
        "fn f<'a, T: 'a>()\nwhere 'a: 'a, <T>::Item: Copy {}\nfn main() {}\n",
    ] {
        let errors = check(input);
        assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("associated type `Item` not found for `T` (E0220)")), "{errors:?}");
    }
    let errors = check("trait Has { type Item; }\nfn f<T>(_: T::Item) where T: Has, T::Item: Copy {}\nfn g<T: Has>(_: <T as Has>::Item) {}\nfn main() {}\n");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn shorthand_projection_requires_a_unique_associated_type() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let declarations = "trait A { type Item; }\ntrait B { type Item; }\n";
    for source in [
        format!("{declarations}fn f<T: A>(_: T::Item) where T: B {{}}\nfn main() {{}}"),
        format!("{declarations}fn f<T: A + B>(_: T /* comment */ :: /* comment */ Item) {{}}\nfn main() {{}}"),
        format!("{declarations}fn f<T: A + B>(_: T // comment\n    ::Item) {{}}\nfn main() {{}}"),
        format!("{declarations}struct Wrap<T>(T);\nimpl<T: A> Wrap<T> {{\n    fn f(_: <T>::Item) where T: B {{}}\n}}\nfn main() {{}}"),
        format!("{declarations}trait Both: A + B {{}}\nfn f<T: Both>(_: T::Item) {{}}\nfn main() {{}}"),
        "trait A<P> { type Item; }\nfn f<T: A<u8> + A<u16>>(_: T::Item) {}\nfn main() {}".into(),
        "trait A<P = u8> { type Item; }\nfn f<T: A + A<u16>>(_: T::Item) {}\nfn main() {}".into(),
        "trait A<P, Q = u8> { type Item; }\nfn f<T: A<u8> + A<u16, u8>>(_: T::Item) {}\nfn main() {}".into(),
        "trait A<P> { type Item; }\ntrait L<T>: A<T> {}\ntrait R: A<u16> {}\ntrait Both: L<u8> + R {}\nfn f<T: Both>(_: T::Item) {}\nfn main() {}".into(),
    ] {
        let errors = check(&source);
        assert!(errors.iter().any(|d| d.msg.contains("ambiguous associated type `Item` in bounds of `T` (E0221)")), "{source}\n{errors:?}");
    }
    let qualified = format!("{declarations}fn f<T: A + B>(_: <T as A>::Item) {{}}\nfn main() {{}}");
    let shared = "trait Base { type Item; }\ntrait Left: Base {}\ntrait Right: Base {}\nfn f<T: Left + Right>(_: T::Item) {}\nfn main() {}";
    let equivalent_arguments = "type Byte = u8;\ntrait A<P> { type Item; }\nfn f<T: A<Byte> + A<u8>>(_: T::Item) {}\nfn main() {}";
    let same_default = "trait A<P = u8> { type Item; }\nfn f<T: A + A<u8>>(_: T::Item) {}\nfn main() {}";
    let shared_generic = "trait A<P> { type Item; }\ntrait L<T>: A<T> {}\ntrait R: A<u8> {}\nfn f<T: L<u8> + R>(_: T::Item) {}\nfn main() {}";
    for source in [qualified.as_str(), shared, equivalent_arguments, same_default, shared_generic] {
        let errors = check(source);
        assert!(errors.is_empty(), "{source}\n{errors:?}");
    }
}

#[test]
fn shorthand_projection_in_supertrait_arguments_reports_cycles() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "trait Parent<T> { type Item; }\ntrait Child: Parent<Self::Item> {}\nfn main() {}";
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("cycle detected when computing the super traits of `Child` with associated type name `Item` (E0391)")), "{errors:?}");
    let source = "trait Parent<T> { type Item; }\ntrait Child: Parent<<Self as Child>::Item> { type Item; }\nfn main() {}";
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn shorthand_projection_in_a_parameters_own_bound_reports_cycles() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = "trait Family<X = ()> { type A; type B; }\ntrait Other { type C; }\n";
    for signature in [
        "fn f<T: Family<A = T::B>>()",
        "fn f<T>() where T: Family<A = T::B>",
        "fn f<T: Family<Option<T::B>>>()",
        "fn f<T: crate::Family<A = T::B>>()",
    ] {
        let source = format!("{prefix}{signature} {{}}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg.contains("computing the bounds for type parameter `T` (E0391)")), "{source}\n{diagnostics:?}");
    }
    for signature in ["fn f<T: Family<A = <T as Family>::B>>()", "fn f<T: Family<A = T::C> + Other>()", "fn f<T: Family<A = U::B>, U: Family>()"] {
        let source = format!("{prefix}{signature} {{}}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn impl_where_projections_require_a_bound_on_their_subject() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = "trait Family { type Item; }\ntrait Child: Family {}\ntrait Marker {}\ntrait Other<X: ?Sized> {}\n";
    for predicate in [
        "<T as Family>::Item: Sized",
        "T: Other<<T as Family>::Item>",
        "T: FnOnce(<T as Family>::Item)",
        "T: FnOnce() -> <T as Family>::Item",
        "T: Other<dyn Fn() -> <T as Family>::Item>",
    ] {
        let source = format!("{prefix}impl<T> Marker for T\nwhere {predicate} {{}}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.line == 5 && d.msg.contains("the trait bound `T: Family` is not satisfied (E0277)")), "{source}\n{diagnostics:?}");
        for given in ["Family", "Child"] {
            let source = source.replace("impl<T>", &format!("impl<T: {given}>"));
            let diagnostics = check(&source);
            assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
        }
    }
}

#[test]
fn trait_object_alias_needs_indirection_in_a_return_type() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let errors = check("type Output = dyn std::fmt::Debug;\nfn f() ->\n    Output { loop {} }\nfn main() {}\n");
    assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("cannot be known at compilation time (E0277)")), "{errors:?}");
    let errors = check("type Output = dyn std::fmt::Debug;\nfn f() -> Box<Output> { loop {} }\nfn main() {}\n");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn named_array_lengths_require_usize() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (source, line, actual) in [
        ("struct Buffer {\n    bytes: [u8; SIZE],\n}\nconst SIZE: u32 = 2;\nfn main() {}", 2, "u32"),
        ("const SIZE: bool = true;\nenum Buffer {\n    Bytes([u8; SIZE]),\n}\nfn main() {}", 3, "bool"),
        ("type Count = u8;\nconst SIZE: Count = 2;\nfn main() { let _ = [0u8; SIZE]; }", 3, "u8"),
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains(&format!("expected `usize`, found `{actual}`"))), "{diagnostics:?}");
    }
    let diagnostics = check("type Count = usize;\nconst SIZE: Count = 2;\nstruct Buffer([u8; SIZE]);\nfn main() { let _ = Buffer([0; SIZE]); }");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn array_lengths_check_const_constructor_literals_before_wrapping() {
    let source = r#"
struct Word<T>(T);
impl<T> Word<T> { const fn new(value: T) -> Self { Self(value) } }
impl Word<u8> { const fn size(&self) -> usize { self.0 as usize } }
struct Buffer([u8; Word::new(256).size()]);
fn main() { let _ = Buffer([]); }
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    session.keep_for_edits();
    let rejected = session.check(source);
    assert!(rejected.iter().any(|d| d.msg.contains("literal out of range for `u8`")), "{rejected:?}");
    let allowed = session.check(&format!("#![allow(overflowing_literals)]\n{source}"));
    assert!(allowed.is_empty(), "{allowed:?}");
    let rejected = session.check(source);
    assert!(rejected.iter().any(|d| d.msg.contains("literal out of range for `u8`")), "{rejected:?}");
    let unsafe_method = source.replace("const fn size", "const unsafe fn size").replace("256", "0");
    assert!(!session.check(&unsafe_method).is_empty());
}

#[test]
fn path_and_str_trait_arguments_stay_distinct_on_const_generic_receivers() {
    let source = r#"
use std::path::Path;
use std::ffi::OsStr;
struct Text<const N: usize>;
impl<const N: usize> AsRef<str> for Text<N> {
    fn as_ref(&self) -> &str { "" }
}
impl<const CAP: usize> AsRef<Path> for Text<CAP> {
    fn as_ref(&self) -> &Path { Path::new("") }
}
impl<const N: usize> AsRef<OsStr> for Text<N> {
    fn as_ref(&self) -> &OsStr { OsStr::new("") }
}
fn main() {}
"#;
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let shadowed = source.replace("use std::path::Path;", "type Path = str;").replace("Path::new(\"\")", "\"\"");
    let errors = check(&shadowed);
    assert!(errors.iter().any(|d| d.msg.contains("E0119")), "{errors:?}");

    let duplicate = source.replace("use std::ffi::OsStr;", "use std::path::Path as OsStr;").replace("OsStr::new(\"\")", "Path::new(\"\")");
    let errors = check(&duplicate);
    assert!(errors.iter().any(|d| d.msg.contains("E0119")), "{errors:?}");
}

#[test]
fn specialized_const_methods_cannot_compare_pointers() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(r#"
struct Pair<T>(*const T, *const [T]);
impl Pair<u8> {
    const fn same_thin(&self) -> bool { self.0 == self.0 }
    const fn same_fat(&self) -> bool { self.1 == self.1 }
    fn runtime(&self) -> bool { self.0 == self.0 }
}
fn main() {}
"#);
    let lines: Vec<_> = errors.iter().filter(|d| d.msg.contains("pointers cannot be reliably compared")).map(|d| d.line).collect();
    assert_eq!(lines, [4, 5], "{errors:?}");

    let closure = session.check(r#"
struct Pair<T>(*const T);
impl Pair<u8> {
    const fn comparison() -> fn(*const u8, *const u8) -> bool { |a, b| a == b }
}
fn main() {}
"#);
    assert!(closure.is_empty(), "{closure:?}");
}

/// A kept program is built again when an impl moves to the line of another: the build reports an unbounded blanket
/// impl and another impl of its trait (E0119) unless they are on one line (a macro's expansion; a later check finds
/// that one)
#[test]
fn kept_program_follows_the_lines_of_impls() {
    let one = "trait Tr {}\nimpl<T> Tr for T {} impl Tr for u8 {}\nfn main() {\n    let _a = 1;\n}\n";
    let two = one.replace("{} impl", "{}\nimpl");
    let f = |d: Vec<zustc::Diagnostic>| d.into_iter().map(|x| (x.line, x.col, x.msg)).collect::<Vec<_>>();
    let fresh = |src: &str| f(Session::new(Options { jobs: 1, ..Options::default() }).check(src));
    assert_eq!(fresh(&two).iter().map(|d| (d.0, d.2.as_str())).collect::<Vec<_>>(), [(3, "conflicting implementations of trait `Tr` (E0119)")]);
    assert_ne!(fresh(one), fresh(&two));
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    s.keep_for_edits();
    // (the second and third analyses read what the first built: the program is kept, then used)
    for src in [one.to_string(), one.replace("_a = 1", "_a = 2"), one.replace("_a = 1", "_a = 3"), two.clone(), one.to_string(), two] {
        assert_eq!(f(s.check(&src)), fresh(&src), "{src}");
    }
}

#[test]
fn slice_iterator_fields_imply_outlives_for_drop_impls() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let standard = check(r#"
use std::slice;
struct Shared<'a, T>(::core::slice::Iter<'a, T>);
struct Mut<'a, T>(slice::IterMut<'a, T>);
impl<'a, T: 'a> Drop for Shared<'a, T> { fn drop(&mut self) {} }
impl<'a, T: 'a> Drop for Mut<'a, T> { fn drop(&mut self) {} }
fn main() {}
"#);
    assert!(standard.is_empty(), "{standard:?}");

    let custom = check(r#"
mod slice {
    pub struct IterMut<'a, T>(core::marker::PhantomData<(&'a (), T)>);
}
struct Mut<'a, T>(slice::IterMut<'a, T>);
impl<'a, T: 'a> Drop for Mut<'a, T> { fn drop(&mut self) {} }
fn main() {}
"#);
    assert!(custom.iter().any(|diagnostic| diagnostic.msg.contains("E0367")), "{custom:?}");
}

/// Each constant and static is checked against its type where it is defined, used or not (as rustc does), with the
/// inference of a fn body (`{ let mut b = 1; b }` is a u32). Fixing one clears its diagnostic
#[test]
fn constants_checked_where_defined() {
    let src = "const LIMIT: u8 = 300u16;\nconst SIZES: [u8; 3] = [1, 2];\nstatic NAME: &[u8] = \"abc\";\nconst FINE: u32 = { let mut b = 1; b += 1; b };\nconst LABEL: &str = \"ok\";\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![1, 2, 3], "{d:?}");
    assert!(d.iter().all(|d| d.msg.starts_with("mismatched types")), "{d:?}");
    let fixed = src.replace("300u16", "200").replace("[1, 2]", "[1, 2, 3]").replace("\"abc\"", "b\"abc\"");
    assert!(s.check(&fixed).is_empty(), "{:?}", s.check(&fixed));
}

#[test]
fn const_context_rejects_non_const_calls() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(r#"fn runtime() -> u8 { 8 }
const BAD: u8 = runtime();
const fn bad() -> u8 {
    runtime()
}
fn hidden() { return; let _ = const { runtime() }; }
const fn untaken() -> u8 { if false { runtime() } else { 7 } }
fn main() { let _ = const { runtime() }; }
"#);
    assert_eq!(diagnostics.len(), 5, "{diagnostics:?}");
    for (diagnostic, line) in diagnostics.iter().zip([2, 4, 6, 7, 8]) {
        assert_eq!(diagnostic.line, line, "{diagnostic:?}");
        assert!(diagnostic.msg.contains("cannot call non-const function `runtime`"), "{diagnostic:?}");
        assert!(diagnostic.msg.ends_with("(E0015)"), "{diagnostic:?}");
    }

    let diagnostics = session.check(r#"fn runtime() -> u8 { 8 }
const fn id<T>(value: T) -> T { value }
const GOOD: u8 = id(7u8);
const fn make_fn() -> fn() -> u8 { || runtime() }
const fn after_loop(x: u8) -> u8 {
    if false {
        loop {}
        #[allow(unreachable_code)]
        runtime()
    } else {
        x
    }
}
fn main() { let _ = (GOOD, make_fn()(), after_loop(7)); }
"#);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn const_deref_requires_a_const_impl_with_or_without_the_feature() {
    let source = r#"use std::ops::Deref;
struct Num(i32);
impl Deref for Num {
    type Target = i32;
    fn deref(&self) -> &i32 { &self.0 }
}
const BAD: &i32 =
    &Num(7);
fn main() { assert_eq!(*BAD, 7); }
"#;
    let feature = format!("#![feature(const_trait_impl)]\n{source}");
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    session.keep_for_edits();
    for (source, line, code) in [
        (source, 8, "(E0015)"),
        (&feature, 9, "(E0277)"),
        (source, 8, "(E0015)"),
    ] {
        let diagnostics = session.check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{diagnostics:?}");
        assert!(diagnostics[0].msg.ends_with(code), "{diagnostics:?}");
    }
}

#[test]
fn const_call_errors_keep_both_initializers_on_the_same_line() {
    let source = r#"struct S;
impl S { fn make() -> u32 { 1 } const A: u32 = S::make(); } const B: u32 = S::make();
fn main() { let _ = (S::A, B); }
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    let columns: Vec<_> = source.lines().nth(1).unwrap().match_indices("S::make()").map(|(col, _)| col + 1).collect();
    assert_eq!(diagnostics.iter().map(|d| (d.line, d.col)).collect::<Vec<_>>(),
        columns.into_iter().map(|col| (2, col)).collect::<Vec<_>>(), "{diagnostics:?}");
    assert!(diagnostics.iter().all(|d| d.msg.ends_with("(E0015)")), "{diagnostics:?}");
}

#[test]
fn constant_evaluation_rejects_function_pointer_calls() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(r#"const fn make_fn() -> fn() { || {} }
static STAT: () = make_fn()();
const C: () = make_fn()();
const fn bad() { make_fn()(); }
fn main() { make_fn()(); }
"#);
    assert_eq!(diagnostics.iter().map(|d| d.line).collect::<Vec<_>>(), [2, 3, 4], "{diagnostics:?}");
    assert!(diagnostics.iter().all(|d| d.msg.starts_with("function pointer calls are not allowed")), "{diagnostics:?}");
}

#[test]
fn traits_and_trait_impls_reject_explicit_const_methods() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for (src, line) in [
        ("trait T {\n    const fn f();\n}\nfn main() {}\n", 2),
        ("trait T {\n    const fn f() {}\n}\nfn main() {}\n", 2),
        ("trait T { fn f(); }\nstruct S;\nimpl T for S {\n    const fn f() {}\n}\nfn main() {}\n", 4),
    ] {
        let diagnostics = session.check(src);
        let first = diagnostics.first().map(|d| (d.line, d.msg.as_str()));
        assert!(first.is_some_and(|(actual, msg)| actual == line && msg.ends_with("(E0379)")), "{diagnostics:?}");
    }
    let diagnostics = session.check("struct S;\nimpl S { const fn f() {} }\nconst C: () = S::f();\nfn main() {}\n");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn ptr_to_integer_transmute_lint_uses_const_context_and_source_scope() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let body = r#"
        const fn convert(value: *const u8) -> usize {
            unsafe { std::mem::transmute(value) }
        }
        fn main() {}
    "#;
    let level = "#![deny(ptr_to_integer_transmute_in_consts)]";
    let source = format!("{level}\n{body}");
    let diagnostics = session.check(&source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, 4, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("pointers cannot be transmuted to integers"), "{diagnostics:?}");

    for source in [
        body.to_owned(),
        format!("{level}\n{}", body.replace("const fn", "fn")),
        format!("{level}\n#[allow(ptr_to_integer_transmute_in_consts)]{body}"),
        format!("#![deny(warnings)]\n#![allow(dead_code)]\n#[allow(warnings)]{body}"),
        format!("{level}\n#[allow(ptr_to_integer_transmute_in_consts)]\nconst VALUE: usize = unsafe {{ core::mem::transmute(0usize as *const u8) }};\nfn main() {{}}"),
    ] {
        let diagnostics = session.check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn imported_assert_unchecked_preserves_const_and_unsafe_checks() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let good = r#"
use core::hint::assert_unchecked as guaranteed;
const fn valid(flag: bool) -> bool {
    unsafe { guaranteed(flag) };
    flag
}
const OK: bool = valid(true);
fn main() { unsafe { guaranteed(OK) }; }
"#;
    let diagnostics = check(good);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let diagnostics = check(&good.replace("unsafe { guaranteed(OK) }", "guaranteed(OK)"));
    assert!(diagnostics.iter().any(|d| d.msg.ends_with("(E0133)")), "{diagnostics:?}");

    let diagnostics = check(&good.replace("valid(true)", "valid(false)"));
    assert!(diagnostics.iter().any(|d| d.msg.contains("`assume` called with `false` (E0080)")), "{diagnostics:?}");
}

#[test]
fn imported_const_hints_keep_their_standard_path_in_modules() {
    let source = include_str!("acg/qualified_hints_in_module_const_layout.rs");
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    for call in ["struct Early([u8; assumed(", "type Late = [u8; guard::assumed("] {
        let false_hint = source.replace(&format!("{call}true)"), &format!("{call}false)"));
        let diagnostics = check(&false_hint);
        assert!(diagnostics.iter().any(|d| d.msg.contains("`assume` called with `false` (E0080)")), "{diagnostics:?}");
    }
}

#[test]
fn const_parameter_types_follow_aliases() {
    let src = r#"
mod widths { pub type Register = core::ffi::c_uint; }
type Code = widths::Register;
type SwitchBase = bool;
type DefaultSwitch<T = SwitchBase> = T;
type Switch = DefaultSwitch;

struct Command<const CODE: Code>;
impl<const CODE: Code> Command<CODE> {
    fn code(&self) -> Code { CODE }
}
struct Flag<const VALUE: Switch>;
fn flag<const VALUE: Switch>() -> Switch { VALUE }
type CommandAlias<const CODE: Code> = Command<CODE>;
trait Requested<const CODE: Code> {}
impl<const CODE: Code> Requested<CODE> for Command<CODE> {}
fn check_requested<const CODE: Code, T: Requested<CODE>>(_t: T) {}

fn main() {
    let command = Command::<7>;
    assert_eq!(command.code(), 7);
    let _: Flag<false> = Flag::<false>;
    assert!(flag::<true>());
    let _: Option<CommandAlias<3>> = None;
    check_requested::<7, _>(command);
}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for bad in [src.replace("Flag::<false>", "Flag::<3>"), src.replace("flag::<true>", "flag::<3>")] {
        let diagnostics = session.check(&bad);
        assert!(diagnostics.iter().any(|d| d.msg.contains("expected `bool`, found integer (const argument)")), "{diagnostics:?}");
    }
}

#[test]
fn const_borrow_tracks_the_variant_of_a_local_across_assignments() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "use std::cell::Cell;\nconst X: &Option<Cell<u32>> = {\n    let mut pair: (Option<Cell<u32>>, Option<Cell<u32>>) = (Some(Cell::new(1)), None);\n    pair.0 = None;\n    &{pair.0}\n};\nfn main() {}";
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 5 && d.msg.contains("E0492")), "{errors:?}");
    let other = source.replace("&{pair.0}", "&{pair.1}");
    let errors = check(&other);
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check("use std::cell::Cell; const X: &Option<Cell<u8>> = &None; fn main() {}");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn unconditional_recursion_at_entry_is_an_error_when_evaluated_or_denied() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let recursive = "const fn f<T>(x: T) { f(x); }\nconst X: () = f(1);\nfn main() {}";
    let errors = check(recursive);
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("E0080")), "{errors:?}");
    let denied = "#![deny(unconditional_recursion)]\nfn f() { f(); }\nfn main() {}";
    let errors = check(denied);
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("without recursing")), "{errors:?}");
    let errors = check(&denied.replace("f();", "if false { f(); }"));
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn recursive_specialization_stops_at_the_growing_call() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "const fn grow<T>() {\n    const { grow::<&T>() }\n}\nconst X: () = grow::<u8>();\nfn main() {}";
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("recursion limit")), "{errors:?}");

    let same = "fn recur<T>(n: u8) { if n > 0 { recur::<T>(n - 1); } } fn main() { recur::<u8>(3); }";
    let errors = check(same);
    assert!(errors.is_empty(), "{errors:?}");
    let mut siblings = String::from("fn take<T>() {} fn main() {");
    for len in 1..=140 {
        siblings.push_str(&format!("take::<[u8; {len}]>();"));
    }
    siblings.push('}');
    let errors = check(&siblings);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn expanded_standard_assertions_are_checked_during_const_evaluation() {
    let source = include_str!("acg/expanded_const_assertions.rs");
    let bad = source.replace("guard::assumed(true)", "guard::assumed(false)");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&bad);
    assert!(diagnostics.iter().any(|d| d.msg.contains("`assume` called with `false` (E0080)")), "{diagnostics:?}");
}

#[test]
fn named_const_arguments_keep_their_declared_types() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = include_str!("acg/named_integer_const_arguments.rs");
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong_type = source.replace("const MIN: i32 = -99;", "const MIN: i64 = -99;");
    let diagnostics = check(&wrong_type);
    assert!(diagnostics.iter().any(|d| d.msg.contains("expected `i32`, found `i64`")), "{diagnostics:?}");
}

#[test]
fn const_generic_record_getter_checks_an_out_of_range_value() {
    let source = include_str!("acg/const_generic_record_methods_during_layout.rs");
    let source = source.replace("value: -3", "value: -4");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("`assume` called with `false` (E0080)")), "{diagnostics:?}");
}

#[test]
fn impl_owners_resolve_through_associated_type_aliases() {
    let source = r#"
mod hidden {
    trait HasOutput { type Output; }
    impl<T> HasOutput for fn() -> T { type Output = T; }

    type Never = <fn() -> ! as HasOutput>::Output;
    type Callback = <fn() -> fn(u8) -> u16 as HasOutput>::Output;
    type Pointer = <fn() -> *const u8 as HasOutput>::Output;

    trait Marker {}
    impl Marker for Never {}
    impl Marker for Callback {}
    impl Marker for Pointer {}

    fn require_marker<T: Marker>() {}
    pub fn check() {
        require_marker::<Never>();
        require_marker::<Callback>();
        require_marker::<Pointer>();
    }
}
fn main() { hidden::check(); }
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn scalar_extension_method_lookup_uses_the_call_site_imports() {
    let source = include_str!("acg/scoped_primitive_extension_method.rs");
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let ambiguous = source.replace("let byte =", "use conversions::sealed::NarrowTo as _; let byte =");
    let diagnostics = check(&ambiguous);
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0034")), "{diagnostics:?}");
}

#[test]
fn a_method_named_like_a_scalar_method_on_a_closure_parameter_typed_by_a_turbofish() {
    // (#2172: sec1 0.8.1 `src/private_key.rs:108`, `reader.context_specific::<BitStringRef<'_>>(..)?.map(|bs| bs.as_bytes()..)` with
    // `R: Reader<'a>`. `as_bytes` is in the table of built-in scalar and `&str` methods, and with `b`'s type not known yet, `check`
    // gave the call the built-in's result type by name (`bool` for `as_bytes`, `u32` for `count_ones`, `usize` for `len`). Since
    // part 203 (#2224) the turbofish of a type parameter's method types `read::<Bits>()`, so `b` is a `Bits`)
    let source = r#"
pub struct Bits(u8);

impl Bits {
    pub fn as_bytes(&self) -> Option<u8> {
        Some(self.0)
    }
}

impl From<u8> for Bits {
    fn from(x: u8) -> Bits {
        Bits(x)
    }
}

pub trait Reader<'r> {
    fn read<T: From<u8>>(&mut self) -> Option<T> {
        Some(T::from(7))
    }
}

pub struct Slice;

impl<'a> Reader<'a> for Slice {}

fn key<'a, R: Reader<'a>>(reader: &mut R) -> Option<Option<u8>> {
    let key = reader.read::<Bits>().map(|b| b.as_bytes());
    key
}

fn main() {
    println!("{:?}", key(&mut Slice));
}
"#;
    // (`key` not called: the generic body alone)
    let uncalled = source
        .replace("fn key<", "#[allow(dead_code)]\nfn key<")
        .replace("println!(\"{:?}\", key(&mut Slice));", "println!(\"none\");");
    assert!(uncalled.contains("dead_code") && !uncalled.contains("key(&mut Slice)"), "{uncalled}");
    for name in ["as_bytes", "is_ascii", "as_ptr", "to_le_bytes", "count_ones", "len"] {
        for program in [source, uncalled.as_str()] {
            let program = program.replace("as_bytes", name);
            for edition in [2021, 2024] {
                let diagnostics = Session::new(Options { edition, jobs: 1, ..Options::default() }).check(&program);
                assert!(diagnostics.is_empty(), "`{name}`, edition {edition}: {diagnostics:?}\n{program}");
            }
        }
    }
}

#[test]
fn conditional_integer_literals_follow_callable_bounds() {
    let source = r#"
use std::collections::HashMap;
fn encoded_length<K, V, KL, VL>(values: &HashMap<K, V>, key_len: KL, value_len: VL, default: &V)
where
    K: Eq + Default + std::hash::Hash,
    V: PartialEq,
    KL: Fn(u32, &K) -> usize,
    VL: Fn(u32, &V) -> usize,
{
    for (key, value) in values.iter() {
        let length = (if key == &K::default() { 0 } else { key_len(1, key) })
            + (if value == default { 0 } else { value_len(2, value) });
        let _ = length as u64;
    }
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn anonymous_constants_require_a_nongeneric_self_type() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for case in [
        "struct Value<T>(T);\nimpl<T> Value<T> { const N: usize = 1; fn f() -> [u8; Self::N] { [0] } }",
        "struct Value<'a>(&'a u8);\nimpl<'a> Value<'a> { const N: usize = 1; fn f() -> [u8; Self::N] { [0] } }",
        "struct Value<'a>(&'a u8);\nimpl Value<'_> { const N: usize = 1; fn f() -> [u8; Self::N] { [0] } }",
        "struct Value<'a>(&'a u8, [u8; Self::N]);\nimpl<'a> Value<'a> { const N: usize = 1; }",
        "struct Value<T>(T);\nimpl<T> Value<T> { fn f() { let _: [u8; std::mem::size_of::<Self>()]; } }",
    ] {
        let diagnostics = check(&format!("{case}\nfn main() {{}}"));
        assert!(diagnostics.iter().any(|error| error.msg.contains("generic `Self` types")), "{case}\n{diagnostics:?}");
    }
    for case in [
        "struct Value<T>(T);\nimpl Value<u8> { fn f() { let _: [u8; std::mem::size_of::<Self>()] = [0]; } }",
        "struct Value<'a>(&'a u8);\nimpl Value<'static> { const N: usize = 1; fn f() -> [u8; Self::N] { [0] } }",
        "struct Value<'a>(&'a u8);\nimpl<'a> Value<'a> { const N: usize = 1; fn f() { let _ = [0; Self::N]; } }",
        "trait Value<T> { const N: usize; type Array; }\nimpl<T> Value<T> for u8 { const N: usize = 1; type Array = [u8; Self::N]; }",
    ] {
        let diagnostics = check(&format!("{case}\nfn main() {{}}"));
        assert!(diagnostics.is_empty(), "{case}\n{diagnostics:?}");
    }
}

#[test]
fn stable_const_arguments_require_standalone_parameters() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let valid = r#"
struct Id<const N: usize>;
fn take<const N: usize>(_: Id<{ N }>, _: [u8; N]) {}
fn main() {}
"#;
    let errors = check(valid);
    assert!(errors.is_empty(), "{errors:?}");

    let invalid = [
        "struct Id<const N: usize>;\nfn take<const N: usize>(_: Id<{{N}}>) {}\nfn main() {}",
        "fn take<const N: usize>() { let _: [u8; (N)]; }\nfn main() {}",
        "fn call<const N: usize>() {}\nfn take<const N: usize>() { call::<{N + 1}>(); }\nfn main() {}",
        "trait Dim { fn dim() -> usize; }\nstruct Vector<T, D: Dim> {\n    entries: [T; D::dim()],\n    dim: D,\n}\nfn main() {}",
    ];
    for (source, line) in invalid.into_iter().zip([2, 1, 2, 3]) {
        let errors = check(source);
        assert!(errors.iter().any(|d| d.line == line && d.msg == "generic parameters may not be used in const operations"), "{errors:?}");
    }
}

#[test]
fn const_parameter_aliases_are_validated_after_resolution() {
    let cases = [
        (
            "type Width = u8;\ntype CopyWidth = Width;\nstruct Number<const X: CopyWidth = { 250 + 10 }>;\nfn main() {}",
            "which would overflow (E0080)",
        ),
        (
            "type Bad = f32;\ntype AlsoBad = Bad;\ntype Use<const N: AlsoBad> = ();\nfn main() {}",
            "`f32` is forbidden as the type of a const generic parameter",
        ),
        (
            "struct Data;\ntype AlsoBad = Data;\nfn bad<const N: AlsoBad>() {}\nfn main() {}",
            "is forbidden as the type of a const generic parameter",
        ),
    ];
    for (src, message) in cases {
        let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
        assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg.contains(message)), "{diagnostics:?}");
    }
}

/// An enum's discriminants are of its `#[repr(..)]` integer type (isize without one), and a constant or an enum
/// written in a fn body is reported at the line it was written on (not where it was hoisted to)
#[test]
fn discriminants_and_nested_constants() {
    let src = "enum Level {\n    Low = 1i64,\n    High = 2,\n}\nfn f() {\n    #[repr(u8)]\n    enum Small {\n        A = 1,\n        B = 2i8,\n    }\n    const LIMIT: u8 = 300u16;\n    let _ = Small::A;\n}\nfn main() {\n    let _ = Level::Low;\n    f();\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![2, 9, 11], "{d:?}");
}

/// A generic fn nothing calls is checked with placeholders for its type parameters: a mismatch of types written out,
/// and an operator its bounds do not give, are reported; not a mismatch a bound may explain (`Tr<X = T>`, `&T: Add`)
#[test]
fn uncalled_generic_fns() {
    let src = "use std::fmt::Debug;\nfn shown(x: impl Debug) -> String {\n    x\n}\nfn total<T>(a: T, b: T) -> T {\n    a + b\n}\ntrait Layout { type Unit; }\nfn unit<L: Layout<Unit = U>, U>(u: U) -> U { u }\nfn add_refs<T>(a: &T, b: &T) -> T where for<'x> &'x T: std::ops::Add<&'x T, Output = T> {\n    a + b\n}\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![3, 6], "{d:?}");
    assert!(d[1].msg.contains("cannot add `T` to `T`"), "{d:?}");
}

/// A constant whose value needs its own is E0391 at the constant, not an endless evaluation
#[test]
fn constant_cycles() {
    let src = "const A: i32 = B;\nconst B: i32 = A;\nconst SELF_SIZE: usize = SELF_SIZE;\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.iter().all(|d| d.msg.contains("(E0391)")), "{d:?}");
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![1, 2, 3], "{d:?}");
}

/// E0038 for `dyn Tr` in a signature when Tr is not dyn compatible (a method without `self` nor `where Self: Sized`),
/// called or not; not when that method is `where Self: Sized`
#[test]
fn dyn_incompatible_in_signature() {
    let bad = "trait Shape {\n    fn new() -> Self;\n    fn area(&self) -> f64;\n}\n#[inline]\nfn total(shapes: &[Box<dyn Shape>]) -> f64 {\n    shapes.iter().map(|s| s.area()).sum()\n}\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(bad);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![6], "{d:?}");
    assert!(d[0].msg.contains("(E0038)"), "{d:?}");
    let good = bad.replace("fn new() -> Self;", "fn new() -> Self\n    where\n        Self: Sized;");
    assert!(s.check(&good).is_empty(), "{:?}", s.check(&good));
}

#[test]
fn errors_of_items_in_fn_bodies_at_their_lines() {
    // an item in a fn body is checked after the text, and its error is reported where it is written
    let bad = "fn outer<T>(x: T) {\n    fn inner(y: T) {}\n}\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(bad);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![2], "{d:?}");
    // (rustc's E0401: the inner fn cannot name the outer one's parameter)
    assert!(d[0].msg.contains("can't use generic parameters from outer item (E0401)"), "{d:?}");
    let dir = std::env::temp_dir().join(format!("zust-unhoist-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let e = Session::new(Options { jobs: 1, ..Options::default() }).build(bad, &dir.join("a")).unwrap_err();
    assert!(e.starts_with("2:"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A raw string with quotes and brackets in an enum's body is no part of its discriminants; a program that writes
/// the probes' names gets probes of other names
#[test]
fn discriminants_past_raw_strings_and_probe_names_of_the_program() {
    let src = "#[repr(u8)]\nenum E {\n    #[doc = r#\"\"{\"#]\n    A = 1,\n    B = 2i8,\n}\nfn main() {\n    let _ = E::A;\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![5], "{d:?}");
    let named = "fn __zust_const_0() {}\nconst BAD: u8 = 300u16;\nfn main() {\n    __zust_const_0();\n}\n";
    let d = s.check(named);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![2], "{d:?}");
    assert!(d[0].msg.contains("mismatched types"), "{d:?}");
}

/// What the scans for discriminants and constants read past (review of #52): a char literal's quote, a doc's
/// `repr(`, a doc's bracket; a mismatch with a raw pointer to an expected type that is none; a repeat of `Self::C`
#[test]
fn discriminants_and_constants_past_literals() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let lines = |s: &mut Session, src: &str| s.check(src).iter().map(|d| d.line).collect::<Vec<_>>();
    let quote = "#[repr(u8)]\nenum E {\n    A = b'\"',\n    /* } */\n    B = 2i8,\n}\nfn main() {\n    let _ = E::A;\n}\n";
    assert_eq!(lines(&mut s, quote), vec![5]);
    let doc = "#[doc = \"repr(u8)\"]\nenum E {\n    A = 1isize,\n}\nfn main() {\n    let _ = E::A;\n}\n";
    assert_eq!(lines(&mut s, doc), Vec::<usize>::new());
    let bracket = "#[repr(u8)]\nenum E {\n    #[doc = \"(\"]\n    A = 1i8,\n}\nfn main() {\n    let _ = E::A;\n}\n";
    assert_eq!(lines(&mut s, bracket), vec![4]);
    let ptr = "const BAD: bool = 0 as *const u8;\nfn main() {}\n";
    assert_eq!(lines(&mut s, ptr), vec![1]);
    let repeat = "struct S;\nimpl S {\n    const C: S = S;\n    fn make() {\n        let _ = [Self::C; 2];\n    }\n}\nfn main() {\n    S::make();\n}\n";
    assert_eq!(lines(&mut s, repeat), Vec::<usize>::new());
}

/// A scrutinee's type from the arms: a unit struct pattern (`Some(S)`), a reference pattern of a type not known yet
/// (`&S`), as rustc infers `fn get<T>() -> T` from them (rust-lang/rust#55810)
#[test]
fn scrutinee_types_from_unit_struct_and_reference_patterns() {
    let src = "struct S;\nimpl S {\n    fn method(&self) -> bool {\n        true\n    }\n}\nfn get<T>() -> T {\n    unimplemented!()\n}\nfn opt<T>() -> Option<T> {\n    None\n}\nfn main() {\n    match opt() {\n        Some(S) => {}\n        None => {}\n    }\n    let w = opt();\n    if let Some(S) = w {}\n    match get() {\n        x if x.method() => {}\n        &S => {}\n    }\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

/// Review of #55: an operator a bound's supertrait gives, a mismatch a bound's equation may make (`Deref<Target = i32>`,
/// in a where clause too) are no errors of an uncalled generic fn; `dyn` in a fn pointer of a signature is read; an
/// item's `#[allow(deprecated)]` allows its intrinsics paths
#[test]
fn uncalled_generic_fns_with_supertraits_and_equations() {
    let ok = "trait Sum: std::ops::Add<Output = Self> + Sized {}\nfn f<T: Sum>(a: T, b: T) -> T {\n    a + b\n}\nfn g<T: std::ops::Deref<Target = i32>>(x: &T) -> &i32 {\n    x\n}\nfn h<T>(x: &T) -> &i32\nwhere\n    T: std::ops::Deref<Target = i32>,\n{\n    x\n}\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    assert!(s.check(ok).is_empty(), "{:?}", s.check(ok));
    let fnptr = "trait Bad {\n    fn make() -> Self;\n}\nfn unused<T>(_: fn(&dyn Bad)) {}\nfn main() {}\n";
    let d = s.check(fnptr);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![4], "{d:?}");
    assert!(d[0].msg.contains("(E0038)"), "{d:?}");
    let allowed = "#![deny(deprecated)]\n#[allow(deprecated)]\nfn conv(x: f32) -> u32 {\n    unsafe { std::intrinsics::transmute(x) }\n}\nfn main() {\n    let _ = conv(1.0);\n}\n";
    assert!(s.check(allowed).is_empty(), "{:?}", s.check(allowed));
    // (a string that says `allow(deprecated` allows nothing)
    let in_str = "#![deny(deprecated)]\nfn main() {\n    let _ = \"allow(deprecated\";\n    let _: u32 = unsafe { std::intrinsics::transmute(0u32) };\n}\n";
    assert_eq!(s.check(in_str).iter().map(|d| d.line).collect::<Vec<_>>(), vec![4]);
    // (an equation fixes `T::Target`, not T: a T returned as i32 is mismatched types, inline or in a where clause)
    let by_value = "trait Tr {\n    type Out;\n}\nfn bad<T: Tr<Out = i32>>(x: T) -> i32 {\n    x\n}\nfn bad2<T>(x: T) -> i32\nwhere\n    T: Tr<Out = i32>,\n{\n    x\n}\nfn main() {}\n";
    let d = s.check(by_value);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![5, 11], "{d:?}");
}

/// Review of #66: a constant's overflowing literal is reported at the constant, used or not; taking an
/// `#![allow(overflowing_literals)]` out leaves the declarations as they were, and the check memo is not reused then
#[test]
fn overflowing_literals_in_constants_and_after_allow_removed() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let unused = "fn main() {}\n\nconst BAD: i8 = -129;\n";
    let d = s.check(unused);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![3], "{d:?}");
    assert!(d[0].msg.contains("literal out of range for `i8`"), "{d:?}");
    let allowed = "#![allow(overflowing_literals)]\nfn main() {\n    let x: i8 = -129;\n    println!(\"{x}\");\n}\n";
    assert!(s.check(allowed).is_empty(), "{:?}", s.check(allowed));
    let denied = allowed.replace("#![allow(overflowing_literals)]", "");
    let d = s.check(&denied);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![3], "{d:?}");
}

/// Two type parameters nothing relates (no equation, no fn bound, no where clause) are mismatched in a generic fn
/// nothing calls, a trait's default method too; `x.clone()` of `x: &T` without `T: Clone` is the reference's, and an
/// operator on a reference to a parameter its bounds do not give is E0369. Parameters an equation, a bound or a where
/// clause relates are not
#[test]
fn free_parameters_mismatch_and_reference_operators() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let src = "fn f<X, Y>(x: X, y: Y) -> X {\n    y\n}\ntrait Tr: Sized {\n    fn test<X>(u: X) -> Self {\n        u\n    }\n}\nfn ok<T>(x: &T) -> &T {\n    x.clone()\n}\nfn add_ref<T: Copy>(a: T) {\n    let _ = &a + a;\n}\nfn main() {}\n";
    let d = s.check(src);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![2, 6, 13], "{d:?}");
    assert!(d[2].msg.contains("cannot add `T` to `&T`"), "{d:?}");
    let related = "trait Tr { type Out; }\nfn g<T: Tr<Out = U>, U>(x: T::Out) -> U {\n    x\n}\nfn h<T, U>(x: T) -> U\nwhere\n    T: Into<U>,\n{\n    x.into()\n}\nfn r<T>(a: &T, b: T) -> T\nwhere\n    for<'x> &'x T: std::ops::Add<T, Output = T>,\n{\n    a + b\n}\nfn swap<A, B>(p: (A, B)) -> (B, A) {\n    (p.1, p.0)\n}\nfn pick<A: Clone, B>(a: &A, _b: B) -> A {\n    a.clone()\n}\nfn main() {}\n";
    assert!(s.check(related).is_empty(), "{:?}", s.check(related));
}

/// `[x; 3]` of a free parameter without Copy is E0277 in a generic fn nothing calls; a bound with Copy or Clone among
/// its supertraits (`trait Num: Copy`, `trait Dup: Clone`) makes the parameter Copy / Clone there
#[test]
fn repeat_needs_copy_and_marker_supertraits() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let src = "trait Num: Copy {}\nfn ok<T: Num>(x: T) -> [T; 3] { [x; 3] }\nfn ok2<T: Copy, const N: usize>(x: T) -> [T; N] { [x; N] }\nfn g<T, const N: usize>(x: T) -> [T; N] {\n    [x; N]\n}\nfn h<T>(x: T) -> [T; 3] {\n    [x; 3]\n}\nfn main() {}\ntrait Dup: Clone {}\nfn dup<T: Dup>(x: &T) -> T { x.clone() }\ntrait Cp: Copy {}\nfn dup2<T: Cp>(x: &T) -> T { x.clone() }\n";
    let d = s.check(src);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), vec![5], "{d:?}");
    assert!(d[0].msg.contains("the trait bound `T: Copy` is not satisfied"), "{d:?}");
    let literal_length = "fn repeat<T>(x: T) -> [T; 3] {\n    [x; 3]\n}\nfn main() {}";
    assert!(s.check(literal_length).iter().any(|d| d.line == 2 && d.msg.contains("`T: Copy`")), "{literal_length}");
    let block_length = "fn repeat<T, const N: usize>(x: T) -> [T; N] {\n    [x; { N }]\n}\nfn main() {}";
    assert!(s.check(block_length).iter().any(|d| d.line == 2 && d.msg.contains("`T: Copy`")), "{block_length}");
}

#[test]
fn zero_repeat_of_never_constants_does_not_diverge() {
    let cases = [
        "fn f() -> u32 { [const { panic!() } as !; 0]; }",
        "fn f() -> u32 { let _: [_; 0] = [const { panic!() } as !; _]; }",
        "struct Error;\nimpl Error { const VALUE: ! = panic!(); }\nfn f() -> u32 { [Error::VALUE; 0]; }",
    ];
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for body in cases {
        let diagnostics = check(&format!("{body}\nfn main() {{}}"));
        assert!(diagnostics.iter().any(|error| error.msg.contains("expected `u32`, found `()`")), "{body}\n{diagnostics:?}");
    }
    let invalid = "fn main() { let _ = [const { missing } as !; 0]; }";
    let diagnostics = check(invalid);
    assert!(diagnostics.iter().any(|error| error.msg.contains("cannot find") && error.msg.contains("missing")), "{diagnostics:?}");
}

/// Review of #68: a supertrait chain gives no Copy it does not have, and its equation however deep it is (or in a
/// `where Self:` predicate); `where Self: Copy` is a supertrait; a parameter bounded by a trait with a supertrait
/// equation is not free; a variant pattern may leave defaulted arguments out
#[test]
fn review68_supertraits_equations_defaults() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let long = "trait A9 {}\ntrait A8: A9 {}\ntrait A7: A8 {}\ntrait A6: A7 {}\ntrait A5: A6 {}\ntrait A4: A5 {}\ntrait A3: A4 {}\ntrait A2: A3 {}\ntrait A1: A2 {}\ntrait A0: A1 {}\nfn rep<T: A0>(x: T) -> [T; 3] {\n    [x; 3]\n}\nfn main() {}\n";
    assert_eq!(s.check(long).iter().map(|d| d.line).collect::<Vec<_>>(), vec![12], "{:?}", s.check(long));
    for ok in ["trait A8<U>: std::ops::Deref<Target = U> {}\ntrait A7<U>: A8<U> {}\ntrait A6<U>: A7<U> {}\ntrait A5<U>: A6<U> {}\ntrait A4<U>: A5<U> {}\ntrait A3<U>: A4<U> {}\ntrait A2<U>: A3<U> {}\ntrait A1<U>: A2<U> {}\ntrait A0<U>: A1<U> {}\nfn project<T: A0<U>, U>(x: &T) -> &U {\n    x\n}\nfn main() {}\n", "trait View<U> where Self: std::ops::Deref<Target = U> {}\nfn project<T: View<U>, U>(x: &T) -> &U {\n    x\n}\nfn main() {}\n", "trait Num where Self: Copy {}\nfn repeat<T: Num>(x: T) -> [T; 3] {\n    [x; 3]\n}\nfn main() {}\n", "trait View<U>: std::ops::Deref<Target = U> {}\nfn project<T: View<U>, U>(x: &T) -> &U {\n    x\n}\nfn main() {}\n", "enum E<T, U = ()> {\n    V(T, U),\n}\nfn main() {\n    let e = E::<u8, ()>::V(1, ());\n    match e {\n        E::<u8>::V(..) => {}\n    }\n}\n"] {
        assert!(s.check(ok).is_empty(), "{:?}", s.check(ok));
    }
}

/// A struct field or an impl's self type naming a struct of the program's with a bounded parameter: the bound is held
/// by the enclosing item's own bound, a where clause, a supertrait, a bound with arguments, an impl for a concrete
/// argument, or a parameter's implicit `Sized`, and then nothing is reported
#[test]
fn wf_bounds_held_by_bounds_where_clauses_and_supertraits() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let src = "trait Tr {}\ntrait Sub: Tr {}\nstruct S<T: Tr>(T);\nstruct A<K: Tr> {\n    s: S<K>,\n}\nstruct B<K>\nwhere\n    K: Tr,\n{\n    s: S<K>,\n}\nstruct C<K: Sub> {\n    s: S<K>,\n}\nstruct D<K: Tr + Clone> {\n    s: Vec<S<K>>,\n}\nimpl<K: Tr> S<K> {\n    fn get(&self) -> &K {\n        &self.0\n    }\n}\nimpl Tr for u8 {}\nstruct E {\n    s: S<u8>,\n}\ntrait G<X> {}\nstruct H<T: G<u8>>(T);\nstruct I<K: G<u8>> {\n    h: H<K>,\n}\nstruct Sz<T: Sized>(T);\nstruct J<K> {\n    s: Sz<K>,\n}\nimpl<K> Clone for A<K>\nwhere\n    K: Tr + Clone,\n{\n    fn clone(&self) -> Self {\n        A { s: S(self.s.get().clone()) }\n    }\n}\nfn main() {}\n";
    assert!(s.check(src).is_empty(), "{:?}", s.check(src));
}

/// A parameter that says `?Sized` (in its bounds or a where clause) does not hold a `Sized` bound, even with the word
/// `Sized` in its `?Sized`, unless another of its bounds has `Sized` as a supertrait (`Clone`); another parameter of the
/// same item still does, and a `?Sized` in a string declares nothing
#[test]
fn wf_maybe_unsized_parameter_does_not_hold_sized() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let bad = "struct Sz<T: Sized>(T);\nstruct J<K: ?Sized> {\n    s: Box<Sz<K>>,\n}\nfn main() {}\n";
    let ds = s.check(bad);
    assert_eq!(ds.iter().map(|d| d.line).collect::<Vec<_>>(), vec![3], "{ds:?}");
    assert!(ds[0].msg.contains("`K: Sized`"), "{ds:?}");
    let wher = "struct Sz<T: Sized>(T);\nstruct J<K>\nwhere\n    K: std::fmt::Debug + ?Sized,\n{\n    s: Box<Sz<K>>,\n}\nfn main() {}\n";
    let ds = s.check(wher);
    assert_eq!(ds.iter().map(|d| (d.line, d.msg.contains("`K: Sized`"))).collect::<Vec<_>>(), vec![(6, true)], "{ds:?}");
    // (std's `Clone` has `Sized` as a supertrait, before or after the `?Sized`: `T: ?Sized + Clone` is Sized)
    let clone_first = "struct Sz<T: Sized>(T);\nstruct W<T: ?Sized + Clone> {\n    value: Sz<T>,\n}\nfn main() {}\n";
    assert!(s.check(clone_first).is_empty(), "{:?}", s.check(clone_first));
    let ok = "struct Sz<T: Sized>(T);\nstruct J<K, V: ?Sized> {\n    s: Sz<K>,\n    v: Box<V>,\n}\nfn main() {}\n";
    assert!(s.check(ok).is_empty(), "{:?}", s.check(ok));
    // (`Clone` has `Sized` as a supertrait: `K: Clone + ?Sized` is Sized; a `?Sized` in a string declares nothing)
    let clone = "struct Sz<T: Sized>(T);\nstruct J<K>\nwhere\n    K: Clone + ?Sized,\n{\n    s: Box<Sz<K>>,\n}\nfn main() {}\n";
    assert!(s.check(clone).is_empty(), "{:?}", s.check(clone));
    let doc = "struct Sz<T: Sized>(T);\n#[doc = \"K: ?Sized\"]\nstruct J<K> {\n    s: Sz<K>,\n}\nfn main() {}\n";
    assert!(s.check(doc).is_empty(), "{:?}", s.check(doc));
}

/// A name nothing declares, in a generic fn nothing calls or a trait's default method, is E0425 there too, whatever it
/// is spelled; one an item or a `use` declares is not (zustc may not lower a generic fn as a value), a word in a
/// comment in the `use` declares nothing, and `use` then a newline is a `use` too
/// (a fn whose parameter is bounded by a trait whose methods the body may call, `T: PartialEq` with `==`, gets no
/// placeholder instance in zustc, so the name is not looked up in it)
#[test]
fn undeclared_names_in_uncalled_generic_fns() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let src = "fn f() -> i32 {\n    foo + 1\n}\nfn g<T: Copy>() {\n    foo == 2;\n}\ntrait B<A> {\n    fn a() -> A {\n        this.a\n    }\n}\nfn main() { f(); }\n";
    let ds = s.check(src);
    assert_eq!(ds.iter().map(|d| d.line).collect::<Vec<_>>(), vec![2, 5, 9], "{ds:?}");
    assert!(ds.iter().all(|d| d.msg.contains("cannot find value `foo`") || d.msg.contains("cannot find value `this`")), "{ds:?}");
    let named = "fn f<T>() {\n    unsupported_value;\n}\nfn main() {}\n";
    assert_eq!(s.check(named).iter().map(|d| d.line).collect::<Vec<_>>(), vec![2], "{:?}", s.check(named));
    let comment = "use std::convert::identity /* ghost */;\nfn f<T>() {\n    ghost;\n}\nfn main() {}\n";
    assert_eq!(s.check(comment).iter().map(|d| d.line).collect::<Vec<_>>(), vec![3], "{:?}", s.check(comment));
    let ok = "use std::convert::identity;\nfn g<T: Copy>(x: T) -> T {\n    let f = identity;\n    f(x)\n}\nfn h<T>() -> fn(T) -> T {\n    fn id<U>(x: U) -> U {\n        x\n    }\n    id\n}\nfn main() {}\n";
    assert!(s.check(ok).is_empty(), "{:?}", s.check(ok));
    let newline = "use\nstd::convert::identity;\nfn g<T: Copy>(x: T) -> T {\n    let f = identity;\n    f(x)\n}\nfn main() {}\n";
    assert!(s.check(newline).is_empty(), "{:?}", s.check(newline));
    let semi = "use std::convert::{ /* ; */ identity };\nfn g<T: Copy>(x: T) -> T {\n    let f = identity;\n    f(x)\n}\nfn main() {}\n";
    assert!(s.check(semi).is_empty(), "{:?}", s.check(semi));
}

/// `#![deny(dead_code)]` below the item level: a field nothing reads (a derived Debug / Clone reads none), a variant
/// nothing constructs (a pattern does not, a `match` scrutinee does), an inherent impl's const nothing names, a type
/// alias nothing names. `#![allow(unused_variables)]` leaves dead_code denied; a type named only in `*const T` or an
/// impl header, a union field something writes and a tuple struct's `()` field are used
#[test]
fn dead_code_fields_variants_members_aliases() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let field = "#![allow(unused_variables)]\n#![deny(dead_code)]\n#[derive(Debug, Clone)]\nstruct A {\n    x: u8,\n    f: u8,\n}\nfn main() {\n    let a = A { x: 1, f: 2 };\n    let _ = a.x;\n}\n";
    assert_eq!(first(field), Some((6, "field `f` is never read".to_string())));
    let scoped = "struct A {\n    warning: u8,\n    #[deny(dead_code)]\n    error: u8,\n}\nfn main() { let _ = A { warning: 1, error: 2 }; }\n";
    assert_eq!(first(scoped), Some((4, "field `error` is never read".to_string())));
    let tuple = "#![deny(dead_code)]\nstruct T(u8, u8);\nstruct U(u8, u8);\nfn main() {\n    let t = T(1, 2);\n    let u = U(1, 2);\n    let _ = (t.0, u.0, u.1);\n}\n";
    assert_eq!(first(tuple), Some((2, "field `1` is never read".to_string())));
    let variant = "#![deny(dead_code)]\nenum E {\n    A,\n    B,\n}\nfn main() {\n    match E::A {\n        E::A => {}\n        E::B => {}\n    }\n}\n";
    assert_eq!(first(variant), Some((4, "variant `B` is never constructed".to_string())));
    let member = "#![deny(dead_code)]\nstruct S;\nimpl S {\n    const C: u8 = 1;\n}\nfn main() {\n    let _ = S;\n}\n";
    assert_eq!(first(member), Some((4, "associated constant `C` is never used".to_string())));
    let alias = "#![deny(dead_code)]\ntype Used = u8;\ntype Unused = u8;\nfn id(x: Used) -> Used {\n    x\n}\nfn main() {\n    id(0);\n}\n";
    assert_eq!(first(alias), Some((3, "type alias `Unused` is never used".to_string())));
    let ok = "#![deny(dead_code)]\nstruct W;\ntype WI = W;\ntrait T {\n    fn t(&self) {}\n}\nimpl T for WI {}\nenum V {}\nextern \"C\" {\n    fn free(p: *const V);\n}\nunion U {\n    a: u8,\n    b: u8,\n}\nstruct P(u8, ());\nfn main() {\n    W.t();\n    unsafe { free(std::ptr::null()) };\n    let u = U { a: 1 };\n    let _ = unsafe { u.b };\n    let p = P(1, ());\n    let _ = p.0;\n}\n";
    assert_eq!(first(ok), None);
}

#[test]
fn a_doc_comment_a_crate_file_ends_in() {
    // (rustc 1.100: the same error for a crate built from its files, at the file's comment)
    let dir = std::env::temp_dir().join(format!("zust-doc-at-end-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("main.rs");
    std::fs::write(&f, "fn main() {}\n/// hi\n").unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_zustc")).arg("check").arg(&f).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    std::fs::remove_dir_all(&dir).ok();
    assert!(err.contains(":2:1: expected item after doc comment"), "{err}");
}

#[test]
fn no_main_at_the_end_of_the_file_as_written() {
    // (E0601 is at the end of the crate's last item as written (rustc 1.97), for `zustc check` and a build: one a
    // macro expands to items, one `cfg` takes away, and before a comment after it)
    let dir = std::env::temp_dir().join(format!("zust-no-main-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases = [
        ("macro_rules! m {\n    () => {\n        fn g() {}\n        fn h() {}\n    };\n}\nm!();\n", ":7:6: no `main` function"),
        ("fn g() {}\n#[cfg(any())]\nfn h() {\n}\n", ":4:2: no `main` function"),
        ("macro_rules! m {\n    ($i:ident) => {\n        fn $i() {}\n    };\n}\nm!(g);\nm!(h);\n// trailing\n", ":7:7: no `main` function"),
        // (in characters, a non-ASCII name before it)
        ("const é: u8 = 0;\n", ":1:17: no `main` function"),
    ];
    for (i, (src, want)) in cases.iter().enumerate() {
        let f = dir.join(format!("c{i}.rs"));
        std::fs::write(&f, src).unwrap();
        for args in [vec!["check".into(), f.clone().into_os_string()], vec![f.clone().into_os_string(), "-o".into(), dir.join(format!("c{i}")).into_os_string()]] {
            let o = std::process::Command::new(env!("CARGO_BIN_EXE_zustc")).args(&args).output().unwrap();
            let err = String::from_utf8_lossy(&o.stderr).replace(": ", ":").replace(":no", ": no");
            assert!(err.contains(want), "{args:?}\n{src}\n{err}");
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// Positions after and inside the code `include!` puts in (#2167), as rustc gives them: after it, the including
/// file's own (`zustc check` and a build); in it, the included file's and its lines (a build, which names a file
/// other than the root as it names a module's file: `src/<path>`; `zustc check`, which reports the root's lines, at
/// the `include!`, as rustc's test harness places it, with the included file's place). `include_str!` does not move them
#[test]
fn include_positions_like_rustc() {
    let dir = std::env::temp_dir().join(format!("zust-include-positions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in [
        ("consts.rs", "pub const A: u32 = 1;\n// two\n// three\n"),
        ("bad_fn.rs", "// first\npub fn g() -> u32 {\n    \"s\"\n}\n"),
        ("bad_expr.rs", "{\n    let y: u32 = \"s\";\n    y\n}\n"),
        ("arr.rs", "[\n    1u32,\n    2,\n    3,\n]\n"),
        ("text.txt", "one\ntwo\nthree\nfour\n"),
    ] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    // (the program, and where rustc reports its error: in it, or in an included file (and the `include!` call))
    let cases = [
        ("after", "include!(\"consts.rs\");\n\nfn main() {\n    let x: u32 = \"s\";\n    println!(\"{} {}\", A, x);\n}\n", None, "4:18"),
        ("before", "fn f() -> u32 {\n    \"s\"\n}\n\ninclude!(\"consts.rs\");\n\nfn main() {\n    println!(\"{} {}\", A, f());\n}\n", None, "2:5"),
        ("inside", "// line 1\n// line 2\ninclude!(\"bad_fn.rs\");\n\nfn main() {\n    println!(\"{}\", g());\n}\n", Some(("bad_fn.rs", "3:1")), "3:5"),
        ("expr", "fn main() {\n    let v: [u32; 3] = include!(\"arr.rs\");\n    let x: u32 = \"s\";\n    println!(\"{:?} {}\", v, x);\n}\n", None, "3:18"),
        ("inside_expr", "// one\nfn main() {\n    let v: u32 = include!(\"bad_expr.rs\");\n    println!(\"{}\", v);\n}\n", Some(("bad_expr.rs", "3:18")), "2:18"),
        ("str", "const S: &str = include_str!(\"text.txt\");\n\nfn main() {\n    let x: u32 = \"s\";\n    println!(\"{} {}\", S.len(), x);\n}\n", None, "4:18"),
        ("in_mod", "mod m {\n    include!(\"consts.rs\");\n}\n\nfn main() {\n    let x: u32 = \"s\";\n    println!(\"{} {}\", m::A, x);\n}\n", None, "6:18"),
    ];
    let message = "mismatched types: expected `u32`, found `&str`";
    for (name, text, included, at) in cases {
        let f = dir.join(format!("{name}.rs"));
        std::fs::write(&f, text).unwrap();
        let run = |command: &mut std::process::Command| String::from_utf8_lossy(&command.output().unwrap().stderr).into_owned();
        let zustc = || std::process::Command::new(env!("CARGO_BIN_EXE_zustc"));
        let build = run(zustc().arg("--edition=2021").arg(&f).arg("-o").arg(dir.join(name)));
        let want = match included {
            Some((file, _)) => format!("error: {}: src/{file}:{at}: {message}\n", f.display()),
            None => format!("error: {}: {at}: {message}\n", f.display()),
        };
        assert_eq!(build, want, "build {name}");
        let check = run(zustc().args(["check", "--edition=2021"]).arg(&f));
        let want = match included {
            Some((file, call)) => format!("error: {}:{call}: {message} (in src/{file}:{at})\n", f.display()),
            None => format!("error: {}:{at}: {message}\n", f.display()),
        };
        assert_eq!(check, want, "check {name}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A parse error in the code an expression's `include!` puts in (rustc's ui test include-macros/shebang-in-expr-ctxt.rs:
/// a shebang is not taken out of it): `zustc check` reports it at the call, with where it is in the included file (#2167)
#[test]
fn include_parse_error_is_at_the_call() {
    let dir = std::env::temp_dir().join(format!("zust-include-parse-error-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("auxiliary")).unwrap();
    std::fs::write(dir.join("auxiliary/shebang-expr.rs"), "#!/usr/bin/env my-rust-expr-evaluator\n\n2 * (1 + 3)\n").unwrap();
    let f = dir.join("main.rs");
    std::fs::write(&f, "fn main() {\n    let _ = include!(\"auxiliary/shebang-expr.rs\");\n}\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_zustc")).args(["check", "--edition=2021"]).arg(&f).output().unwrap();
    let want = format!("error: {}:2:13: expected an expression (found `#`) (in src/auxiliary/shebang-expr.rs:1:1)\n", f.display());
    assert_eq!(String::from_utf8_lossy(&out.stderr), want);
    std::fs::remove_dir_all(&dir).ok();
}

/// `#![deny(unreachable_code)]` inside expressions: an argument after one that diverges, a call whose last argument
/// diverges, an operation whose operand diverges, and the statement after a `match` on an empty enum or an
/// `if`/`else` whose branches both diverge; not the right of `||`, which may not run
#[test]
fn unreachable_code_in_expressions() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let arg = "#![deny(unreachable_code)]\nfn foo(x: u8, y: usize) {}\nfn a() {\n    foo(return, 22);\n}\nfn main() {}\n";
    assert_eq!(first(arg), Some((4, "unreachable expression".to_string())));
    let call = "#![deny(unreachable_code)]\nfn bar(x: u8) {}\nfn b() {\n    bar(return);\n}\nfn main() {}\n";
    assert_eq!(first(call), Some((4, "unreachable call".to_string())));
    let op = "#![deny(unreachable_code)]\nfn c() -> u8 {\n    let x = 1 + return 2;\n    x\n}\nfn main() {}\n";
    assert_eq!(first(op).map(|f| f.0), Some(3));
    let empty = "#![deny(unreachable_code)]\nenum Void {}\nfn d(v: Void) {\n    match v {}\n    let x = 2;\n}\nfn main() {}\n";
    assert_eq!(first(empty), Some((5, "unreachable statement".to_string())));
    let both = "#![deny(unreachable_code)]\nfn e(b: bool) {\n    if b {\n        return;\n    } else {\n        return;\n    }\n    println!(\"dead\");\n}\nfn main() {}\n";
    assert_eq!(first(both), Some((8, "unreachable statement".to_string())));
    let ok = "#![deny(unreachable_code)]\nfn f(b: bool) -> bool {\n    let x = b || return false;\n    if b {\n        return true;\n    }\n    x\n}\nfn main() {}\n";
    assert_eq!(first(ok), None);
}

#[test]
fn unreachable_code_tracks_never_calls_and_scoped_levels() {
    let check = |source| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    for (source, line, message) in [
        ("#![deny(unreachable_code)]\nfn stop() -> ! { loop {} }\nfn main() {\n    stop();\n    println!();\n}", 5, "unreachable statement"),
        ("#![deny(unreachable_code)]\nfn main() {\n    let stop = || -> ! { loop {} };\n    stop();\n    println!();\n}", 5, "unreachable statement"),
        ("#![deny(unreachable_code)]\nasync fn stop() -> ! { loop {} }\nasync fn f() {\n    stop().await;\n    println!();\n}\nfn main() {}", 5, "unreachable statement"),
        ("fn main() {\n    #[deny(unreachable_code)]\n    loop {\n        break;\n        println!();\n    }\n}", 5, "unreachable statement"),
        ("#![deny(unreachable_code)]\nfn main() {\n    while {return} {\n        println!();\n    }\n}", 3, "unreachable block"),
        // (an item's own `deny`, beside the `allow` of another, as tracing's `#[instrument]` writes it)
        ("#[allow(unknown_lints, unreachable_code)]\nfn g() {}\n#[deny(unreachable_code)]\nfn main() {\n    return;\n    println!();\n}", 6, "unreachable statement"),
        ("#[allow(unknown_lints)]\n#[cfg_attr(all(), deny(unreachable_code))]\nfn main() {\n    return;\n    println!();\n}", 5, "unreachable statement"),
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{source}\n{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{source}\n{diagnostics:?}");
    }
    for source in [
        "#![deny(unreachable_code)]\nfn stop() -> ! { loop {} }\nfn main() { let stop = || 1; stop(); println!(); }",
        "#![deny(unreachable_code)]\nasync fn stop() -> ! { loop {} }\nfn main() { let _future = stop(); println!(); }",
        "#![deny(unreachable_code)]\n#[allow(unreachable_code)] mod m { pub fn f() { return; println!(); } }\nfn main() { m::f(); }",
        "#![deny(unreachable_code)]\nfn main() { 'outer: loop { loop { break 'outer; } } println!(); }",
        // (named only where it is allowed: no level is raised)
        "#[allow(unknown_lints, unreachable_code, clippy::needless_return)]\nfn main() { return; println!(); }",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

/// `#![deny(unused_variables)]` beyond `let`: a `match` arm's binding its guard and body never read (an or-pattern's
/// names once), a closure's parameter its body never reads, a `for` loop's binding the body never reads
#[test]
fn unused_variables_in_arms_closures_and_loops() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let arm = "#![deny(unused_variables)]\nfn main() {\n    let v = match 0u8 {\n        a => 0,\n    };\n    let _ = v;\n}\n";
    assert_eq!(first(arm), Some((4, "unused variable: `a`".to_string())));
    let or = "#![deny(unused_variables)]\nenum E {\n    A(i32),\n    B(i32),\n}\nfn main() {\n    match E::A(1) {\n        E::A(x) | E::B(x) => {}\n    }\n}\n";
    assert_eq!(first(or), Some((8, "unused variable: `x`".to_string())));
    let closure = "#![deny(unused_variables)]\nfn main() {\n    let f = |x: u8| 1;\n    let _ = f(2);\n}\n";
    assert_eq!(first(closure), Some((3, "unused variable: `x`".to_string())));
    let ok = "#![deny(unused_variables)]\nfn main() {\n    let v = [1u8, 2];\n    for x in v.iter() {\n        let _ = x;\n    }\n    let n = match 3u8 {\n        k if k > 2 => 1,\n        _ => 0,\n    };\n    let g = |y: u8| y + n;\n    let _ = g(1);\n}\n";
    assert_eq!(first(ok), None);
}

#[test]
fn dead_code_follows_trait_impls_when_their_receiver_is_used() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let prefix = "#![deny(dead_code)]\npub trait Action { fn act(&self); }\nstruct Receiver;\nimpl Action for Receiver { fn act(&self) { let _ = Receiver; helper(); } }\nfn helper() {}\n";
    let diagnostics = check(&format!("{prefix}fn main() {{}}"));
    assert_eq!(diagnostics[0].line, 3, "{diagnostics:?}");
    assert_eq!(diagnostics[0].msg, "struct `Receiver` is never constructed");
    let diagnostics = check(&format!("{prefix}fn main() {{ Receiver.act(); }}"));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let allowed = prefix.replace("struct Receiver;", "#[allow(dead_code)] struct Receiver;");
    let diagnostics = check(&format!("{allowed}fn main() {{}}"));
    assert_eq!(diagnostics[0].line, 5, "{diagnostics:?}");
    assert_eq!(diagnostics[0].msg, "function `helper` is never used");

    let unused_trait = "#![deny(dead_code)]\ntrait Tr { const VALUE: Self; }\nstruct Value;\nimpl Tr for Value { const VALUE: Self = Value; }\nfn main() {}";
    let diagnostics = check(unused_trait);
    assert_eq!(diagnostics[0].line, 2, "{diagnostics:?}");
    assert_eq!(diagnostics[0].msg, "trait `Tr` is never used");
}

/// Review of #72: a variant in a `match` arm's body (`true => E::A, false => E::B`) is constructed; a value a fn
/// returns (`let s = make()`) is no struct's own; a comma in a tuple field's type (`Result<u8, u8>`) splits nothing;
/// `warn(dead_code)` (of the crate, a field) denies nothing, but `deny(warnings)` makes it an error; `export_name`
/// uses an inherent fn; an empty braced struct is a 1-ZST field; `F::B` of another enum constructs no `E::B`; block
/// comments nest in a `use`; `Iterator<Item = u8> + ?Sized` is still `?Sized`
#[test]
fn review72_dead_code_and_sized() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let flag = true;\n    let _e = match flag { true => E::A, false => E::B };\n}\n";
    assert!(s.check(src).is_empty(), "arms_ok: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let flag = true;\n    let _e = match flag {\n        true => { E::A }\n        false => E::B,\n    };\n}\n";
    assert!(s.check(src).is_empty(), "block_arm_ok: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\nstruct S { value: u8 }\nfn make() -> S { S { value: 1 } }\nfn main() {\n    let s = make();\n    let _ = s.value;\n}\n";
    assert!(s.check(src).is_empty(), "factory_ok: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\nstruct Pair(Result<u8, u8>, u8);\nfn main() {\n    let p = Pair(Ok(1), 2);\n    let _ = (p.0, p.1);\n}\n";
    assert!(s.check(src).is_empty(), "tuple_result_ok: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\n#![warn(dead_code)]\nfn unused() {}\nfn main() {}\n";
    assert!(s.check(src).is_empty(), "warn_ok: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\nstruct S {\n    x: u8,\n    #[warn(dead_code)]\n    y: u8,\n}\nfn main() {\n    let s = S { x: 1, y: 2 };\n    let _ = s.x;\n}\n";
    assert!(s.check(src).is_empty(), "field_warn_ok: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\nstruct S;\nimpl S {\n    #[unsafe(export_name = \"entry\")]\n    extern \"C\" fn dispatch() {}\n}\nfn main() {\n    let _ = S;\n}\n";
    assert!(s.check(src).is_empty(), "export_ok: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\nstruct Marker {}\nstruct Pair(u8, Marker);\nfn main() {\n    let p = Pair(1, Marker {});\n    let _ = p.0;\n}\n";
    assert!(s.check(src).is_empty(), "marker_ok: {:?}", s.check(src));
    let src = "use std::convert::{ /* a /* b */ ; */ identity };\nfn g<T: Copy>(x: T) -> T {\n    let f = identity;\n    f(x)\n}\nfn main() {}\n";
    assert!(s.check(src).is_empty(), "nested_comment_ok: {:?}", s.check(src));
    let src = "#![expect(dead_code)]\n#![deny(dead_code)]\nfn unused() {}\nfn main() {}\n";
    assert_eq!(s.check(src).first().map(|d| d.line), Some(3), "expect_then_deny_err: {:?}", s.check(src));
    let src = "#![deny(warnings)]\n#![allow(dead_code)]\n#![warn(dead_code)]\nfn unused() {}\nfn main() {}\n";
    assert_eq!(s.check(src).first().map(|d| d.line), Some(4), "warnings_warn_err: {:?}", s.check(src));
    let src = "#![deny(dead_code)]\nenum E {\n    A,\n    B,\n}\nenum F {\n    B,\n}\nfn main() {\n    let _ = E::A;\n    let _ = F::B;\n}\n";
    assert_eq!(s.check(src).first().map(|d| d.line), Some(4), "owner_err: {:?}", s.check(src));
    let src = "struct Sz<T: Sized>(T);\nstruct J<K: Iterator<Item = u8> + ?Sized> {\n    s: Box<Sz<K>>,\n}\nfn main() {}\n";
    assert_eq!(s.check(src).first().map(|d| d.line), Some(3), "iter_unsized_err: {:?}", s.check(src));
}

/// Second review of #72: `forbid(warnings)` reaches only the lints left at warn (an `allow(dead_code)` after it
/// stands); `Fn() + ?Sized` / `FnOnce(u8) -> u8 + ?Sized` are still `?Sized`; `<<` in a discriminant is a shift, not
/// a type's arguments; `#[derive (PartialEq)]` is a derive; `self.f` in an `impl` of an alias reads the aliased
/// struct's field
#[test]
fn review72_second_round() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let src = "#![forbid(warnings)]\n#![allow(dead_code)]\nfn unused() {}\nfn main() {}\n";
    assert_eq!(first(src), None, "forbid_warnings_allow_ok");
    let src = "#![forbid(warnings)]\nfn unused() {}\nfn main() {}\n";
    assert_eq!(first(src).map(|d| d.0), Some(2), "forbid_warnings_err");
    let src = "struct Sz<T: Sized>(T);\nstruct J<K: Fn() + ?Sized> {\n    s: Box<Sz<K>>,\n}\nfn main() {}\n";
    assert_eq!(first(src).map(|d| (d.0, d.1.contains("`K: Sized`"))), Some((3, true)), "fn_unsized_err");
    let src = "struct Sz<T: Sized>(T);\nstruct J<K: FnOnce(u8) -> u8 + ?Sized> {\n    s: Box<Sz<K>>,\n}\nfn main() {}\n";
    assert_eq!(first(src).map(|d| d.0), Some(3), "fnonce_unsized_err");
    let src = "struct Sz<T: Sized>(T);\nstruct J<K: Fn() + Clone + ?Sized> {\n    s: Box<Sz<K>>,\n}\nfn main() {}\n";
    assert_eq!(first(src), None, "fn_clone_sized_ok");
    let src = "#![deny(dead_code)]\nenum E {\n    A = 1 << 0,\n    B,\n}\nfn main() {\n    let _ = E::A;\n}\n";
    assert_eq!(first(src), Some((4, "variant `B` is never constructed".to_string())), "shift_discr_err");
    let src = "#![deny(dead_code)]\nenum E {\n    A = 1 << 0,\n    B = 1 << 1,\n    C,\n}\nfn main() {\n    let _ = (E::A, E::B, E::C);\n}\n";
    assert_eq!(first(src), None, "shift_discr_ok");
    let src = "#![deny(dead_code)]\n#[derive (PartialEq)]\nstruct S {\n    value: u8,\n}\nfn main() {\n    let a = S { value: 1 };\n    let b = S { value: 2 };\n    let _ = a == b;\n}\n";
    assert_eq!(first(src), None, "spaced_derive_ok");
    let src = "#![deny(dead_code)]\nstruct S {\n    value: u8,\n}\ntype Alias = S;\nimpl Alias {\n    fn read(&self) -> u8 {\n        self.value\n    }\n}\nfn main() {\n    let s = S { value: 1 };\n    let _ = s.read();\n}\n";
    assert_eq!(first(src), None, "alias_impl_ok");
    // (third round: an arm's body in parentheses is an expression; `fn S()` beside `struct S { .. }` constructs no
    // S; an item's or a field's own warn is an error under the crate's `deny(warnings)`)
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let flag = true;\n    let _e = match flag {\n        true => (E::A),\n        false => (E::B),\n    };\n}\n";
    assert_eq!(first(src), None, "paren_arms_ok");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let _e = match 1 {\n        0 => Some((E::A)),\n        _ => Some(E::B),\n    };\n}\n";
    assert_eq!(first(src), None, "nested_paren_arm_ok");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn f(e: Option<E>) -> u8 {\n    match e {\n        Some(E::A) => 1,\n        _ => 0,\n    }\n}\nfn main() {\n    let _ = f(Some(E::B));\n}\n";
    assert_eq!(first(src), Some((2, "variant `A` is never constructed".to_string())), "pattern_in_some_err");
    let src = "#![deny(dead_code)]\n#![allow(non_snake_case)]\nstruct S {\n    other: u8,\n}\nstruct T {\n    value: u8,\n}\nfn S() -> T {\n    T { value: 1 }\n}\nfn main() {\n    let _ = S { other: 1 }.other;\n    let t = S();\n    let _ = t.value;\n}\n";
    assert_eq!(first(src), None, "fn_named_like_struct_ok");
    let src = "#![deny(warnings)]\n#[allow(dead_code)]\n#[warn(dead_code)]\nfn unused() {}\nfn main() {}\n";
    assert_eq!(first(src).map(|d| d.0), Some(4), "item_allow_then_warn_err");
    let src = "#![deny(dead_code)]\n#[warn(dead_code)]\nfn unused() {}\nfn main() {}\n";
    assert_eq!(first(src), None, "item_warn_ok");
    let src = "#![deny(warnings)]\nstruct S {\n    x: u8,\n    #[warn(dead_code)]\n    y: u8,\n}\nfn main() {\n    let s = S { x: 1, y: 2 };\n    let _ = s.x;\n}\n";
    assert_eq!(first(src), Some((5, "field `y` is never read".to_string())), "field_warn_warnings_err");
    let src = "#![deny(warnings)]\nmod m {\n    #[allow(unused_variables)]\n    fn _foo() {}\n}\nfn main() {}\n";
    assert_eq!(first(src), None, "underscore_in_module_ok");
    // (fourth round: an element of a group is what the group is (a struct literal's field, a call's argument, a
    // tuple pattern's element); a closure's body is an expression; `S { .. }.inner` binds no S)
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let make = || E::A;\n    let _ = make();\n    let id = |x: u8| E::B;\n    let _ = id(1);\n}\n";
    assert_eq!(first(src), None, "closure_body_ok");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nstruct Holder {\n    a: E,\n    b: u8,\n}\nfn main() {\n    let h = Holder { a: E::A, b: 0 };\n    let _ = (h.a, h.b, E::B);\n}\n";
    assert_eq!(first(src), None, "struct_field_ok");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn f(_: E, _: u8) {}\nfn main() {\n    f(E::A, 1);\n    let _ = [E::B, E::B];\n}\n";
    assert_eq!(first(src), None, "call_and_array_ok");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn g(t: (E, u8)) -> u8 {\n    match t {\n        (E::A, x) => x,\n        _ => 0,\n    }\n}\nfn main() {\n    let _ = g((E::B, 1));\n}\n";
    assert_eq!(first(src), Some((2, "variant `A` is never constructed".to_string())), "tuple_pattern_err");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nstruct Holder {\n    a: E,\n}\nfn h(x: Holder) -> u8 {\n    match x {\n        Holder { a: E::A } => 1,\n        _ => 0,\n    }\n}\nfn main() {\n    let _ = h(Holder { a: E::B });\n}\n";
    assert_eq!(first(src), Some((2, "variant `A` is never constructed".to_string())), "struct_pattern_err");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn k(e: E) -> u8 {\n    match e {\n        E::B | E::A => 1,\n    }\n}\nfn main() {\n    let _ = k(E::B);\n}\n";
    assert_eq!(first(src), Some((2, "variant `A` is never constructed".to_string())), "or_pattern_err");
    let src = "#![deny(dead_code)]\nstruct Inner {\n    value: u8,\n}\nstruct Outer {\n    inner: Inner,\n}\nfn main() {\n    let t = Outer { inner: Inner { value: 1 } }.inner;\n    let _ = t.value;\n}\n";
    assert_eq!(first(src), None, "projected_initializer_ok");
    // (fifth round, with patterns from the parsed program: `matches!`'s first argument is an expression, its second a
    // pattern; `!(..)` after `=` is no macro; a leading `|` of an or-pattern is a pattern's; `|` between two values
    // is a bitwise or; a closure's parameter shadowing a `let` gives no owner)
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let _ = matches!(E::A, E::B);\n    let _ = E::B;\n}\n";
    assert_eq!(first(src), None, "matches_first_ok");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let _ = matches!(E::A, E::B);\n}\n";
    assert_eq!(first(src), Some((2, "variant `B` is never constructed".to_string())), "matches_second_err");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let _ = !(E::A as u8 == 0);\n    let _ = E::B;\n}\n";
    assert_eq!(first(src), None, "not_operator_ok");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    match (E::A, 0) {\n        (| E::A | E::B, _) => (),\n    }\n}\n";
    assert_eq!(first(src), Some((2, "variant `B` is never constructed".to_string())), "leading_pipe_err");
    let src = "#![deny(dead_code)]\nenum E { A, B }\nfn main() {\n    let _ = E::A as u8 | E::B as u8;\n}\n";
    assert_eq!(first(src), None, "bitwise_or_ok");
    let src = "#![deny(dead_code)]\nstruct S {\n    other: u8,\n}\nstruct T {\n    value: u8,\n}\nfn main() {\n    let x = S { other: 1 };\n    let _ = x.other;\n    let f = |x: T| x.value;\n    let _ = f(T { value: 1 });\n}\n";
    assert_eq!(first(src), None, "closure_shadow_ok");
    // (sixth round: the parsed region runs through an impl's closing brace after the last member; a `matches!` guard
    // is an expression; a closure's parameter inside a macro's arguments is a binding too)
    let src = "#![deny(dead_code)]\nenum E {\n    A,\n}\nfn main() {\n    let _ = E::A;\n    E::ping();\n}\nimpl E {\n    fn ping() {}\n}\n";
    assert_eq!(first(src), None, "impl_last_ok");
    let src = "#![deny(dead_code)]\nenum E {\n    A,\n    B,\n}\nfn main() {\n    let _ = matches!(E::A, _ if E::B as u8 == 1);\n}\n";
    assert_eq!(first(src), None, "matches_guard_ok");
    let src = "#![deny(dead_code)]\nstruct S {\n    other: u8,\n}\nstruct T {\n    value: u8,\n}\nfn main() {\n    let x = S { other: 1 };\n    let t = T { value: 1 };\n    assert!((|x: T| x.value)(t) == x.other);\n}\n";
    assert_eq!(first(src), None, "closure_in_macro_ok");
}

/// E0308 where rustc points: the branch whose type differs from the ones before it (its tail, the last statement of
/// a block without one, the arm of an empty block), a loop body with a value (its tail), a struct literal's field (its
/// value, the name of a shorthand field)
#[test]
fn mismatch_at_the_branch_rustc_points_at() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut line = |src: &str| s.check(src).first().map(|d| d.line);
    let if_else = "fn main() {\n    let _ = if true {\n        1i32\n    } else {\n        2u32\n    };\n}\n";
    assert_eq!(line(if_else), Some(5));
    let empty_else = "fn f() -> impl std::fmt::Debug {\n    if true {\n        \"value\"\n    } else {\n    }\n}\nfn main() {}\n";
    assert_eq!(line(empty_else), Some(4));
    let semi = "fn main() {\n    let _ = match 3u8 {\n        0 => {\n            1i32\n        }\n        _ => {\n            0;\n        }\n    };\n}\n";
    assert_eq!(line(semi), Some(7));
    let empty = "fn f() {\n    match Some(0u32) {\n        Some(x) => {\n            x\n        }\n        None => {}\n    };\n}\nfn main() {}\n";
    assert_eq!(line(empty), Some(6));
    let lp = "fn main() {\n    let _a: i8 = loop {\n        1\n    };\n}\n";
    assert_eq!(line(lp), Some(3));
    let short = "struct Foo {\n    t: Thing,\n}\nstruct Thing;\nfn main() {\n    let t = &Thing;\n    let _f = Foo {\n        t\n    };\n}\n";
    assert_eq!(line(short), Some(8));
    // (no else: at the `if`, as rustc reports E0317)
    let no_else = "fn main() {\n    let _x: i32 = if true {\n        1\n    };\n}\n";
    assert_eq!(line(no_else), Some(2));
}

/// A condition (or iterator) that took the block meant to follow it: rustc's error at the `if` / `for`
#[test]
fn swallowed_block_at_the_keyword() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let bare = "fn a() {\n    if {}\n}\nfn main() {}\n";
    assert_eq!(first(bare), Some((2, "missing condition for `if` expression".to_string())));
    let unfinished = "fn main() {\n    let n = 1;\n    if n == {\n        println!(\"five\");\n    }\n}\n";
    assert_eq!(first(unfinished), Some((3, "this `if` expression is missing a block after the condition".to_string())));
    let for_in = "fn main() {\n    for i in {\n    }\n}\n";
    assert_eq!(first(for_in), Some((2, "missing expression to iterate on in `for` loop".to_string())));
    // (a block as the condition, followed by the block: fine)
    let ok = "fn main() {\n    if { true } {\n        println!(\"ok\");\n    }\n}\n";
    assert_eq!(first(ok), None);
}

#[test]
fn opaque_arguments_keep_their_relaxed_sized_bound() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for spec in ["impl ?Sized", "impl Iterator<Item = u8> + ?Sized"] {
        let source = format!("fn by_value(_: {spec}) {{}} fn main() {{}}");
        let diagnostics = session.check(&source);
        assert!(diagnostics.iter().any(|d| d.line == 1 && d.msg.contains("cannot be known at compilation time (E0277)")), "{diagnostics:?}");
    }
    let source = r#"fn by_ref(_: &impl ?Sized) {} fn b<T: ?Sized>(v: &T) { by_ref(v); } fn main() { by_ref("abc"); }"#;
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn associated_types_in_variant_constructors_can_stay_abstract() {
    let source = r#"
trait Pair {
    type First;
    type Second;
    fn split(self) -> (Self::First, Self::Second);
}

type First<P> = <P as Pair>::First;
type Second<P> = <P as Pair>::Second;

struct Pairs<I> { iter: I }

impl<I> Pairs<I>
where
    I: Iterator,
    I::Item: Pair,
{
    fn next_pair(&mut self) -> Option<(First<I::Item>, Second<I::Item>)> {
        match self.iter.next() {
            Some(kv) => Some(Pair::split(kv)),
            None => None,
        }
    }
}

fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn generic_returns_compare_a_bound_methods_associated_result() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = "trait Output { type Value; fn get(self) -> Self::Value; }\n";
    for expr in ["t.get()", "Output::get(t)"] {
        let source = format!("{prefix}fn f<T: Output, R>(t: T) -> R {{\n    return {expr};\n}}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg.contains("<T as Output>::Value") && d.msg.ends_with("(E0308)")), "{source}\n{diagnostics:?}");
        let source = source.replace("T: Output, R", "T: Output<Value = R>, R");
        let diagnostics = check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn associated_types_are_sized_unless_relaxed() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for value in ["[u8]", "dyn Marker", "Wrapper<[u8]>"] {
        let source = format!("trait Marker {{}} struct Wrapper<T: ?Sized>(T);\ntrait Tr {{ type Output; }}\nimpl Tr for () {{\n    type Output = {value};\n}}\nfn main() {{}}");
        let diagnostics = session.check(&source);
        assert!(diagnostics.iter().any(|d| d.line == 4 && d.msg.contains("cannot be known at compilation time (E0277)")), "{diagnostics:?}");
    }
    for (bound, value) in [("", "&'static [u8]"), (": ?Sized", "[u8]"), (": ?Sized", "dyn Marker")] {
        let source = format!("trait Marker {{}} trait Tr {{ type Output{bound}; }} impl Tr for () {{ type Output = {value}; }} fn main() {{}}");
        assert!(session.check(&source).is_empty(), "{source}");
    }
}

#[test]
fn associated_type_locals_require_a_sized_result() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let source = "trait Get { type Value: ?Sized; fn get(&self) -> Self::Value; }\nfn use_value<T: Get>(t: T) {\n    let _value = t.get();\n}\nfn main() {}";
    let instantiated = source.replace("fn main() {}", "struct Value;\nimpl Get for Value { type Value = u8; fn get(&self) -> u8 { 0 } }\nfn main() { use_value(Value); }");
    let uninitialized = source.replace("let _value = t.get();", "let _value: T::Value;");
    for source in [source, &instantiated, &uninitialized] {
        let diagnostics = session.check(source);
        assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg.contains("<T as Get>::Value") && d.msg.ends_with("(E0277)")), "{diagnostics:?}");
    }
    for source in [
        source.replace("(t: T) {", "(t: T) where T::Value: Sized {"),
        source.replace("T: Get>", "T: Get<Value = u8>>"),
        source.replace("-> Self::Value", "-> &Self::Value"),
        source.replace("?Sized", "?Sized + Clone"),
        format!("trait Cap: Sized {{}}\n{}", source.replace("?Sized", "?Sized + Cap")),
        format!("trait Cap where Self: Sized {{}}\n{}", source.replace("?Sized", "?Sized + Cap")),
    ] {
        let diagnostics = session.check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn associated_type_feature_gates() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for (input, expected) in [
        ("trait T {\n    type Result = u8;\n}\nfn main() {}", "associated type defaults are unstable (E0658)"),
        ("struct T; impl T {\n    pub type Result = u8;\n}\nfn main() {}", "inherent associated types are unstable (E0658)"),
    ] {
        let diagnostics = session.check(input);
        assert_eq!(diagnostics.first().map(|d| (d.line, d.col, d.msg.as_str())), Some((2, 5, expected)), "{input}");
    }
    for input in [
        "#![feature(associated_type_defaults)]\ntrait T { type Result = u8; }\nfn main() {}",
        "#![feature(inherent_associated_types)]\nstruct T; impl T { pub type Result = u8; }\nfn main() {}",
        "trait B { type Out; } trait T { type Result: B<Out = u8>; }\nfn main() {}",
        "trait T { type Result; } struct S; impl T for S { type Result = u8; }\nfn main() {}",
    ] {
        assert!(session.check(input).is_empty(), "{input}");
    }
}

#[test]
fn method_turbofish_preserves_the_trait_bound_arguments() {
    let source = r#"
trait Marker {}
struct Internal;
impl Marker for Internal {}
trait Compare<R = u16> {
    type Output;
    fn compare<M: Marker>(&self, rhs: &R) -> Self::Output;
}
fn abstract_right<L: Compare<R>, R>(left: L, right: R) {
    let _value = left.compare::<Internal>(&right);
    let _value = <L as Compare<R>>::compare::<Internal>(&left, &right);
}
fn fixed_right<L: Compare<u16>>(left: L, right: u16) {
    let _value = left.compare::<Internal>(&right);
}
struct Value;
impl Compare<u16> for Value {
    type Output = u16;
    fn compare<M: Marker>(&self, rhs: &u16) -> u16 { *rhs }
}
struct DefaultValue;
impl Compare for DefaultValue {
    type Output = u16;
    fn compare<M: Marker>(&self, rhs: &u16) -> u16 { *rhs }
}
fn main() {
    let _value: u16 = Compare::compare::<Internal>(&Value, &7u16);
    let _value: u16 = Compare::compare::<Internal>(&DefaultValue, &7u16);
}
"#;
    let check = |input| Session::new(Options { jobs: 1, ..Options::default() }).check(input);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let invalid = source.replace("left.compare::<Internal>(&right);\n}\n", "left.compare::<Internal>(&true);\n}\n");
    let diagnostics = check(&invalid);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("expected `&u16`, found `&bool`"), "{diagnostics:?}");
}

#[test]
fn receiver_with_associated_argument_uses_its_declared_method_bound() {
    let source = r#"
trait Get<I> { type Output; fn get(&self, index: I) -> Self::Output; }
trait Compare<R> { fn compare(&self, rhs: &R); }
struct Input<A, B>(A, B);
struct Empty;
impl<A, B> Compare<Empty> for Input<A, B> { fn compare(&self, _: &Empty) {} }
fn from_bound<A, B, D, I>(a: A, n: B, d: D, i: I)
where
    B: Get<I>,
    Input<A, B::Output>: Compare<D>,
{
    let pair = Input(a, n.get(i));
    pair.compare(&d);
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn receiver_types_follow_the_declared_self() {
    let check = |source| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    let valid = r#"use std::{pin::Pin, rc::Rc, sync::Arc};
struct Owner<T>(T);
type Owned<T> = Box<Rc<Arc<T>>>;
trait Trait {
    fn pinned(self: Pin<Box<Self>>);
}
impl<T> Trait for Owner<T> {
    fn pinned(self: Pin<Box<Self>>) {}
}
impl<T> Owner<T> {
    fn owned(self: Owned<Self>) {}
    fn nested(self: &&Self) {}
}
trait Input { type Output; }
struct Flatten<F, O>(F, O);
trait Status {
    fn status(&self);
    fn projection(self: Pin<&Self>);
}
impl<F: Input> Status for Flatten<F, F::Output> {
    fn status(&self) {}
    fn projection(self: Pin<&Self>) {}
}
fn main() {}
"#;
    let errors = check(valid);
    assert!(errors.is_empty(), "{errors:?}");

    let raw = "struct S;\nimpl S { fn invalid(self: *const Self) {} }\nfn main() {}";
    let invalid = "trait Test<T> {\n    fn invalid(self: T);\n}\nfn main() {}";
    let wrapper = r#"struct Wrapper<T: ?Sized>(Box<T>);
impl<T: ?Sized> std::ops::Deref for Wrapper<T> {
    type Target = T;
    fn deref(&self) -> &T { &*self.0 }
}
struct S;
impl S { fn invalid(self: Box<Wrapper<Self>>) {} }
fn main() {}
"#;
    let trait_wrapper = wrapper.replace("impl S { fn invalid(self: Box<Wrapper<Self>>) {} }",
        "trait Method { fn invalid(self: Box<Wrapper<Self>>); }");
    let invalid_projection = "trait Input { type Output; }\nstruct Flatten<F, O>(F, O);\nimpl<F: Input> Flatten<F, F::Output> {\n    fn invalid(self: Box<Flatten<u8, F::Output>>) {}\n}\nfn main() {}";
    for (source, line, message) in [
        (raw, 2, "without the `arbitrary_self_types_pointers` feature"),
        (invalid, 2, "invalid `self` parameter type: `T`"),
        (wrapper, 7, "without the `arbitrary_self_types` feature"),
        (&trait_wrapper, 7, "without the `arbitrary_self_types` feature"),
        (invalid_projection, 4, "invalid `self` parameter type"),
    ] {
        let errors = check(source);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].line, line, "{errors:?}");
        assert!(errors[0].msg.contains(message), "{errors:?}");
    }
}

#[test]
fn receiver_syntax_is_restricted_to_the_first_parameter() {
    let mut session = Session::new(Options { edition: 2024, ..Options::default() });
    for (source, line, col, message) in [
        ("fn f(a: u8, self) {} fn main() {}", 1, 13, "unexpected `self` parameter"),
        ("struct S; impl S { fn f(&'a self::S: &S) {} }", 1, 26, "unexpected lifetime `'a` in pattern"),
        ("fn f(a: u8, &mut self: &mut ()) {} fn main() {}", 1, 24, "type not allowed for shorthand `self` parameter"),
    ] {
        let errors = session.check(source);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!((errors[0].line, errors[0].col), (line, col));
        assert!(errors[0].msg.contains(message), "{errors:?}");
    }
    let source = "const VALUE: () = (); fn f(self::VALUE: ()) {} fn main() { f(()); }";
    assert!(session.check(source).is_empty());
}

#[test]
fn proc_macro_exports_respect_configuration() {
    let check = |src| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let inactive = r#"#![crate_type = "proc-macro"]
#[cfg(any())]
pub fn disabled() {}
#[cfg_attr(all(), cfg(any()))]
pub fn disabled_by_attr() {}
mod private_module { pub fn visible_inside() {} }
"#;
    let errors = check(inactive);
    assert!(errors.is_empty(), "{errors:?}");
    let active = r#"#![crate_type = "proc-macro"]
#[cfg(all())]
pub fn exported() {}
"#;
    let errors = check(active);
    assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("cannot export any items")), "{errors:?}");
}

#[test]
fn bare_carriage_returns_in_doc_comments_are_rejected() {
    let first = |src| {
        Session::new(Options { jobs: 1, ..Options::default() })
            .check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let line_message = "bare CR not allowed in doc-comment".to_string();
    let block_message = "bare CR not allowed in block doc-comment".to_string();
    assert_eq!(first("/// before\rafter\nfn main() {}"), Some((1, 11, line_message.clone())));
    assert_eq!(first("//! before\rafter\nfn main() {}"), Some((1, 11, line_message)));
    assert_eq!(first("/** first\n  before\rafter */\nfn main() {}"), Some((2, 9, block_message)));
    assert_eq!(first("/// before\r\nfn main() {}\r\n"), None);
    assert_eq!(first("// before\rafter\nfn main() {}"), None);
}

#[test]
fn raw_string_delimiters_allow_at_most_255_hashes() {
    let mut session = Session::new(Options { edition: 2024, ..Options::default() });
    let valid = "#".repeat(255);
    let excess = "#".repeat(256);
    for prefix in ["r", "br"] {
        let source = format!("fn main() {{ let _ = {prefix}{valid}\"hello\"{valid}; }}");
        let errors = session.check(&source);
        assert!(errors.is_empty(), "{errors:?}");
    }
    for prefix in ["r", "br", "cr"] {
        let source = format!("fn main() {{ let _ = {prefix}{excess}\"hello\"{excess}; }}");
        let errors = session.check(&source);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!((errors[0].line, errors[0].col), (1, 21));
        assert!(errors[0].msg.contains("up to 255 `#` symbols, but found 256"), "{errors:?}");
    }
    let source = format!("// r{excess}\"hello\"{excess}\nfn main() {{}}");
    assert!(session.check(&source).is_empty());
}

/// E0658 for the attributes and ABIs behind a feature gate the source does not enable, with rustc's messages; none
/// when the source enables it
#[test]
fn feature_gated_attributes_and_abis() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let cases = [
        ("#[lang = \"foo\"]\nfn f() {}\nfn main() {}\n", 1, "lang items are subject to change", "lang_items"),
        ("#![needs_allocator]\nfn main() {}\n", 1, "the `needs_allocator` attribute is an experimental feature", "allocator_internals"),
        ("fn f() {}\n#[rustc_nonnull_optimization_guaranteed]\nstruct S {}\nfn main() {}\n", 2, "use of an internal attribute", "rustc_attrs"),
        ("#[stable(feature = \"a\", since = \"1.0.0\")]\nfn f() {}\nfn main() {}\n", 1, "stability attributes may not be used outside of the standard library", "staged_api"),
        ("#[repr(simd)]\nstruct F([f32; 4]);\nfn main() {}\n", 1, "SIMD types are experimental and possibly buggy", "repr_simd"),
        ("#[repr(transparent)]\nunion U {\n    f: u8,\n}\nfn main() {}\n", 2, "transparent unions are unstable", "transparent_unions"),
        ("#[doc(cfg(unix))]\nfn main() {}\n", 1, "the `doc(cfg)` and `doc(auto_cfg)` attributes are experimental", "doc_cfg"),
        ("extern \"rust-cold\" fn f() {}\nfn main() {}\n", 1, "the extern \"rust-cold\" ABI is experimental and subject to change", "rust_cold_cc"),
    ];
    for (src, line, msg, feat) in cases {
        assert_eq!(first(src), Some((line, format!("{msg} (E0658)"))), "{src}");
        let enabled = format!("#![feature({feat})]\n{src}");
        assert!(first(&enabled).is_none_or(|d| !d.1.contains("E0658")), "enabled: {enabled}");
    }
    // (a stable `doc` / `repr`: no gate)
    assert_eq!(first("#[doc = \"x\"]\n#[repr(C)]\nstruct S;\nfn main() {}\n"), None);
}

#[test]
fn rustc_splat_gates_parameters_in_definitions() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for declaration in [
        "trait F { fn f(#[rustc_splat] _: ()); }",
        "unsafe extern \"C\" { fn f(#[rustc_splat] value: u32); }",
    ] {
        let errors = session.check(&format!("{declaration}\nfn main() {{}}"));
        assert!(errors.is_empty(), "{errors:?}");
    }
    for (definition, line, column) in [
        ("trait F { fn f(#[rustc_splat] _: ()) {} }", 1, 18),
        ("fn f(/* ( */ #[rustc_splat] _: ()) {}", 1, 16),
        ("fn /* { */ f(#[rustc_splat] _: ()) {}", 1, 16),
        ("struct S<const N: usize>;\nfn f<T: Into<S<{ 1 << 2 }>>>(#[rustc_splat] _: ()) {}", 2, 32),
    ] {
        let errors = session.check(&format!("{definition}\nfn main() {{}}"));
        assert!(errors.iter().any(|d| d.line == line && d.col == column
            && d.msg.contains("the `rustc_splat` attribute is an experimental feature (E0658)")), "{errors:?}");
    }
}

#[test]
fn linkage_attribute_argument_feature_gates() {
    let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    for (attr, item, feat, line, col, message) in [
        ("#[link(name = \"m\", /*注*/ cfg(false))]", "extern \"C\" {}", "link_cfg", 1, 26, "link cfg is unstable"),
        ("#[used(linker)]", "static X: u8 = 0;", "used_with_arg", 1, 1, "`#[used(linker)]` is currently unstable"),
        ("#[used(r#compiler,)]", "static X: u8 = 0;", "used_with_arg", 1, 1, "`#[used(compiler)]` is currently unstable"),
        ("#[link(name = \"cfg(foo)\",\n  /* note */ cfg(any(unix, windows)))]", "extern \"C\" {}", "link_cfg", 2, 14, "link cfg is unstable"),
    ] {
        let src = format!("{attr}\n{item}\nfn main() {{}}");
        assert_eq!(first(&src), Some((line, col, format!("{message} (E0658)"))));
        assert_eq!(first(&format!("#![feature({feat})]\n{src}")), None);
    }
    assert_eq!(first("#[used]\nstatic X: u8 = 0;\n#[link(name = \"cfg(foo)\")]\nextern \"C\" {}\nfn main() {}"), None);
}

#[test]
fn gated_attr_stops_before_macro_input_in_a_function_body() {
    let src = r##"#[doc = r#"]"#]
#[doc = stringify!(#[used(linker)])]
fn main() { let _ = stringify!(#[used(linker)]); }"##;
    let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    let diagnostics = s.check(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// unused_imports reads a `use` past its outer attributes: `#[deprecated] #[cfg(not(FALSE))] use std::fs;` is unused;
/// a `cfg` that is false strips it, an allow of the lint leaves it alone
#[test]
fn unused_import_after_attributes() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let src = "#![deny(unused_imports)]\n#[deprecated]\n#[cfg(not(FALSE))]\nuse std::fs;\nfn main() {}\n";
    assert_eq!(first(src), Some((4, "unused import: `std::fs`".to_string())));
    assert_eq!(first("#![deny(unused_imports)]\n#[cfg(FALSE)]\nuse std::fs;\nfn main() {}\n"), None);
    assert_eq!(first("#![deny(unused_imports)]\n#[allow(unused_imports)]\nuse std::fs;\nfn main() {}\n"), None);
}

#[test]
fn unused_imports_without_bindings() {
    let mut session = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    for (src, expected) in [
        ("mod m {}\npub use m::*;", Some((3, "m::*"))),
        ("mod m { const HIDDEN: u8 = 0; }\npub use m::*;", Some((3, "m::*"))),
        ("mod m { pub struct Kept; }\npub use m::*;", None),
        ("mod m { pub use std::fs::*; }\npub use m::*;", None),
        ("mod m { pub mod n {} }\nuse m::{n::{}};", Some((3, "n::{}"))),
        ("mod m { pub trait T {} }\npub use m::T as _;", None),
        ("mod m { pub struct S; }\npub use m::S as _;", Some((3, "m::S as _"))),
        ("mod m { pub struct S; }\n#[allow(unused_imports)] pub use m::S as _;", None),
        ("#[allow(unused_imports)] mod m { pub mod n {} pub use n::*; }", None),
        ("#[allow(unused_imports)] mod m { pub mod n {} #[deny(unused_imports)] pub use n::*; }", Some((2, "n::*"))),
    ] {
        let source = format!("#![deny(unused_imports)]\n{src}\nfn main() {{}}");
        let diagnostics = session.check(&source);
        let first = diagnostics.first().map(|d| (d.line, d.msg.clone()));
        assert_eq!(first, expected.map(|(line, name)| (line, format!("unused import: `{name}`"))), "{source}");
    }
    let diagnostics = session.check("mod m {}\n#[deny(unused_imports)]\npub use m::*;\nfn main() {}");
    assert_eq!(diagnostics.first().map(|d| (d.line, d.msg.as_str())), Some((3, "unused import: `m::*`")));
}

#[test]
fn must_use_discarded_values() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for (statement, message) in [
        ("(7, (Ok::<(), ()>(()),));", "unused `Result` in tuple element"),
        ("[Ok::<(), ()>(()); 1];", "unused array of `Result`"),
        ("&true;", "unused borrow"),
        ("true && false;", "unused logical operation"),
    ] {
        let source = format!("#![deny(unused_must_use)]\nfn main() {{\n    {statement}\n}}");
        let diagnostics = session.check(&source);
        assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg.starts_with(message)), "{diagnostics:?}");
    }

    let source = "#![deny(unused_must_use)]\nstruct Wrapper(Result<(), ()>);\nfn main() {\n    Wrapper(Ok(()));\n    (7, &true);\n    [Ok::<(), ()>(()); 0];\n    let _ = true && false;\n}";
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn must_use_at_type_and_trait_declarations() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let declarations = "#![deny(unused_must_use)]\n#[must_use = \"consume the receipt\"] struct Receipt;\n#[must_use] trait Work {}\nstruct Task;\nimpl Work for Task {}\nfn work() -> impl Work { Task }\n";
    for (statement, expected) in [
        ("[Receipt; 1];", "unused array of `Receipt`"),
        ("Box::new(Receipt);", "unused boxed `Receipt`"),
        ("Box::pin(Receipt);", "unused pinned boxed `Receipt`"),
        ("work();", "unused implementer of `Work`"),
    ] {
        let source = format!("{declarations}fn main() {{\n    {statement}\n}}");
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.line == 8 && d.msg.starts_with(expected)), "{source}\n{diagnostics:?}");
    }
    let allowed = format!("{declarations}#[allow(unused_must_use)] fn discard() {{ work(); }}\nfn main() {{ let _ = work(); [Receipt; 0]; Task; }}");
    let diagnostics = check(&allowed);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let source = "#![deny(unused_must_use)]\nfn make() -> i32 { 1 }\nfn main() { make(); }";
    assert!(session.check(source).is_empty());
    let marked = source.replace("fn make()", "#[must_use] fn make()");
    let diagnostics = session.check(&marked);
    assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg.starts_with("unused return value of `make`")), "{diagnostics:?}");
    assert!(session.check(source).is_empty());
}

#[test]
fn trait_arity_at_impls() {
    // (E0107 at an impl of the program's trait with the wrong number of generic arguments; messages, lines and
    // columns as rustc 1.100 gives them. Lifetimes and defaulted parameters are counted as rustc does)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let src = "trait Seq {}\nimpl Seq<bool> for u32 {}\nfn main() {}\n";
    assert_eq!(first(src), Some((2, 6, "trait takes 0 generic arguments but 1 generic argument was supplied (E0107)".to_string())), "too_many");
    let src = "trait Tr<T> {}\nimpl Tr for u8 {}\nfn main() {}\n";
    assert_eq!(first(src), Some((2, 6, "missing generics for trait `Tr` (E0107)".to_string())), "missing");
    let src = "trait Tr<'a, T, U = u8> {}\nimpl<'a> Tr<'a, i32, u16, u32> for u8 {}\nfn main() {}\n";
    assert_eq!(first(src), Some((2, 10, "trait takes at most 2 generic arguments but 3 generic arguments were supplied (E0107)".to_string())), "at_most");
    let src = "fn main() {\n    trait Tr<T> {}\n    impl Tr<u8, u8> for u8 {}\n}\n";
    assert_eq!(first(src), Some((3, 10, "trait takes 1 generic argument but 2 generic arguments were supplied (E0107)".to_string())), "in_fn_body");
    let src = "trait Tr<'a, T, U = u8> {}\nimpl<'a> Tr<'a, i32> for u8 {}\nimpl<'a> Tr<'a, i32, u16> for u16 {}\nfn main() {}\n";
    assert_eq!(first(src), None, "lifetime_and_default_ok");
    let src = "trait It { type Item; }\nimpl It for u8 { type Item = u8; }\nfn main() {}\n";
    assert_eq!(first(src), None, "assoc_type_ok");
    // (review of #91: an `=` inside a bound is no default; a braced const argument's `<`)
    let src = "trait Tr<T: Iterator<Item = u8>> {}\nimpl Tr for u8 {}\nfn main() {}\n";
    assert_eq!(first(src), Some((2, 6, "missing generics for trait `Tr` (E0107)".to_string())), "eq_in_bound");
    let src = "trait Tr<const B: bool, T> {}\nimpl Tr<{ 0 < 1 }> for u8 {}\nfn main() {}\n";
    assert_eq!(first(src), Some((2, 6, "trait takes 2 generic arguments but 1 generic argument was supplied (E0107)".to_string())), "braced_const");
    // (second round: a braced comparison inside a bound does not hide the parameter's default)
    let src = "trait Flag<const B: bool> {}\ntrait Tr<T: Flag<{ 1 > 0 }> = u8> {}\nimpl Tr for () {}\nfn main() {}\n";
    assert_eq!(first(src).filter(|d| d.2.contains("E0107")), None, "braced_bound_default");
}

#[test]
fn review91_attributes_imports_unreachable() {
    // (review of #91, each checked with rustc 1.100)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    // (unused_imports: a `]` in an attribute's string; `expect(unused_must_use)` is another lint; a name another
    // `use` starts with is used)
    let src = "#![deny(unused_imports)]\n#[doc = \"]\"]\nuse std::fs as unused_fs;\nfn main() {}\n";
    assert_eq!(first(src), Some((3, "unused import: `std::fs as unused_fs`".to_string())), "bracket_in_string");
    let src = "#![deny(unused_imports)]\n#[expect(unused_must_use)]\nuse std::fs as unused_fs;\nfn main() {}\n";
    assert_eq!(first(src), Some((3, "unused import: `std::fs as unused_fs`".to_string())), "other_lint");
    let src = "#![deny(unused_imports)]\n#[deprecated]\nuse std::fs as files;\nuse files::File;\nfn main() { let _: Option<File> = None; }\n";
    // (zustc does not yet resolve `File` through the alias; only the lint is checked here)
    assert_eq!(first(src).filter(|d| d.1.starts_with("unused import")), None, "used_by_use");
    // (fourth round: the last lint attribute that names the lint or its group sets the level, and a warn is not an
    // error; a `*` in an attribute is not a glob)
    let unused_fs = Some((2, "unused import: `std::fs`".to_string()));
    for (attrs, want) in [
        ("#[warn(unused_imports)]", None),
        ("#[warn(unused)]", None),
        ("#[allow(unused)] #[warn(unused_imports)]", None),
        ("#[warn(unused_imports)] #[allow(unused)]", None),
        ("#[deny(unused_imports)] #[allow(unused_imports)]", None),
        ("#[allow(unused_imports)] #[deny(unused_imports)]", unused_fs.clone()),
        ("#[allow(unused_imports, warnings)] #[forbid(unused_imports)]", unused_fs.clone()),
        ("#[allow(warnings)]", unused_fs.clone()),
    ] {
        let src = format!("#![deny(unused_imports)]\n{attrs} use std::fs;\nfn main() {{}}\n");
        assert_eq!(first(&src), want, "lint_level {attrs}");
    }
    // (fifth round: a warn is still an error where `warnings` is denied, by the crate or the item)
    for (krate, attrs, want) in [
        ("#![deny(warnings)]", "#[warn(unused_imports)]", unused_fs.clone()),
        ("#![deny(warnings)]", "#[warn(unused)]", unused_fs.clone()),
        ("#![deny(warnings)]", "", unused_fs.clone()),
        ("#![deny(warnings)]", "#[allow(warnings)]", None),
        ("#![deny(warnings)]", "#[allow(warnings)] #[warn(unused_imports)]", None),
        ("#![deny(warnings)]", "#[warn(unused_imports)] #[allow(warnings)]", None),
        ("#![deny(warnings)]", "#[warn(warnings)] #[warn(unused_imports)]", None),
        ("#![deny(unused_imports)]", "#[warn(unused_imports)] #[deny(warnings)]", unused_fs.clone()),
    ] {
        let src = format!("{krate}\n{attrs} use std::fs;\nfn main() {{}}\n");
        assert_eq!(first(&src), want, "warnings_level {krate} {attrs}");
    }
    let src = "#![deny(unused_imports)]\n#[doc = \"*\"] use std::fs as unused_fs;\nfn main() {}\n";
    assert_eq!(first(src), Some((2, "unused import: `std::fs as unused_fs`".to_string())), "star_in_attribute");
    // (the unstable ABIs: after any number of attributes; a raw string)
    let src = "#[doc = \"a\"]\n#[doc = \"b\"]\n#[doc = \"c\"]\n#[allow(dead_code, unused)]\npub extern \"rust-cold\" fn f() {}\nfn main() {}\n";
    assert_eq!(first(src), Some((5, "the extern \"rust-cold\" ABI is experimental and subject to change (E0658)".to_string())), "abi_after_attrs");
    let src = "extern r\"rust-cold\" fn f() {}\nfn main() {}\n";
    assert_eq!(first(src), Some((1, "the extern \"rust-cold\" ABI is experimental and subject to change (E0658)".to_string())), "raw_abi");
    // (repr(transparent): the item it is on, past a raw-string attribute and `pub(crate)`; no slice inside a char)
    let src = "#[repr(transparent)]\n#[doc = r\"note\"]\nstruct Wrap(u8);\nunion Slot { x: u8 }\nfn main() { let _ = Wrap(1); let _ = Slot { x: 1 }; }\n";
    assert_eq!(first(src), None, "transparent_struct_then_union");
    let src = "#[repr(transparent)]\npub(crate) union U { x: u8 }\nfn main() {}\n";
    assert_eq!(first(src), Some((2, "transparent unions are unstable (E0658)".to_string())), "transparent_pub_crate_union");
    let src = format!("#[repr(transparent)]\n#[doc = \"{}\"]\npub union U {{ x: u8 }}\nfn main() {{}}\n", "a".repeat(600));
    assert_eq!(first(&src), Some((3, "transparent unions are unstable (E0658)".to_string())), "transparent_after_long_attribute");
    // (a window that ends inside `union`: grown until the name is whole)
    for n in 470..490 {
        let src = format!("#[repr(transparent)]\n#[doc = \"{}\"]\nunion U {{ x: u8 }}\nfn main() {{}}\n", "a".repeat(n));
        assert_eq!(first(&src), Some((3, "transparent unions are unstable (E0658)".to_string())), "transparent_window_edge_{n}");
    }
    for n in 480..510 {
        for vis in ["", "pub ", "pub(crate) "] {
            let src = format!("#[repr(transparent)]\n#[doc = \"{}\"]\n{vis}union U {{ x: u8 }}\nfn main() {{}}\n", "a".repeat(n));
            assert_eq!(first(&src), Some((3, "transparent unions are unstable (E0658)".to_string())), "transparent_window_edge_{vis}{n}");
        }
    }
    let pad = "é".repeat(300);
    let src = format!("#[repr(transparent)]\nstruct W(u8);\nfn main() {{ let _s = \"{pad}\"; let _ = W(1); }}\n");
    for k in 0..4 {
        let src = format!("{}{src}", " ".repeat(k));
        assert_eq!(first(&src), None, "multibyte_after_{k}");
    }
    // (unreachable_code: the program's own `process::exit` returns)
    let src = "#![deny(unreachable_code)]\nmod process { pub fn exit() -> u8 { 1 } }\nfn take(_: u8, _: u8) {}\nfn main() { take(process::exit(), 2); }\n";
    // (zustc resolves `process::exit` to std's here, a separate gap; only the lint is checked)
    assert_eq!(first(src).filter(|d| d.1.starts_with("unreachable")), None, "user_process_exit");
    // (third round: `mod` and `process` apart; std's `process::exit` still diverges beside the program's module)
    let src = "#![deny(unreachable_code)]\nmod\n    process { pub fn exit() -> u8 { 1 } }\nfn take(_: u8, _: u8) {}\nfn main() { take(process::exit(), 2); }\n";
    assert_eq!(first(src).filter(|d| d.1.starts_with("unreachable")), None, "user_process_split");
    let src = "#![deny(unreachable_code)]\nmod process { pub fn exit() -> u8 { 1 } }\nfn take(_: u8, _: u8) {}\nfn main() { take(std::process::exit(0), 2); }\n";
    assert_eq!(first(src), Some((4, "unreachable expression".to_string())), "std_process_exit");
}

#[test]
fn fn_item_cannot_capture() {
    // (E0434 at the use, at rustc 1.100's line and column; a nested fn's own parameters, the program's items and
    // closures are left alone)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let e = |l: usize, c: usize| Some((l, c, "can't capture dynamic environment in a fn item (E0434)".to_string()));
    assert_eq!(first("fn foo() {\n    let y = 5;\n    fn bar() -> u32 {\n        y\n    }\n}\nfn main() {}\n"), e(4, 9), "let");
    assert_eq!(first("fn main() {\n    let bar: isize = 5;\n    fn foo() -> isize { return bar; }\n}\n"), e(3, 32), "one_line");
    assert_eq!(first("fn foo(x: isize) {\n    fn mth() {\n        fn bar() -> isize { x }\n    }\n}\nfn main() { foo(2); }\n"), e(3, 29), "two_levels");
    assert_eq!(first("struct A;\nimpl A {\n    fn m(&self) {\n        fn x() {\n            self.m()\n        }\n    }\n}\nfn main() {}\n"), e(5, 13), "self");
    let ok = "const N: u32 = 7;\nfn main() {\n    let x = 1u32;\n    let n2 = 2;\n    fn inner(x: u32) -> u32 { x + N }\n    let c = || x + n2;\n    println!(\"{} {}\", inner(x), c());\n}\n";
    assert_eq!(first(ok), None, "own_params_items_closures_ok");
}

#[test]
fn visibility_where_it_means_nothing() {
    // (E0449 at the `pub`, at rustc 1.100's line and column; a visibility where it means something is left alone)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let e = |l: usize, c: usize| Some((l, c, "visibility qualifiers are not permitted here (E0449)".to_string()));
    assert_eq!(first("struct B;\npub impl B {}\nfn main() {}\n"), e(2, 1), "impl");
    assert_eq!(first("trait A { fn f(&self); }\nstruct B;\nimpl A for B {\n    #[inline]\n    pub fn f(&self) {}\n}\nfn main() {}\n"), e(5, 5), "trait_impl_item");
    assert_eq!(first("trait A {\n    pub const N: u8;\n}\nfn main() {}\n"), e(2, 5), "trait_item");
    assert_eq!(first("pub extern \"C\" {\n    pub fn bar();\n}\nfn main() {}\n"), e(1, 1), "extern_block");
    assert_eq!(first("enum Foo {\n    V1 { pub f: i32 },\n}\nfn main() { let _ = Foo::V1 { f: 1 }; }\n"), e(2, 10), "variant_field");
    assert_eq!(first("enum Foo {\n    V2(pub i32),\n}\nfn main() { let _ = Foo::V2(1); }\n"), e(2, 8), "tuple_variant_field");
    let ok = "#[derive(Clone, Debug, PartialEq)]\npub enum E { A(u8), B { x: u8 } }\npub struct S { pub x: u8 }\nimpl S {\n    pub fn new() -> S { S { x: 1 } }\n}\npub trait T { fn f(&self) -> u8; }\nimpl T for S { fn f(&self) -> u8 { self.x } }\npub extern \"C\" fn g() {}\nfn main() { let s = S::new(); let _ = (s.f(), E::A(1).clone(), E::B { x: 2 }); g(); }\n";
    assert_eq!(first(ok), None, "valid_visibility");
}

#[test]
fn dyn_without_associated_types() {
    // (E0191 at a trait object written in a type that leaves an associated type of its trait, or of a supertrait,
    // without a value, as rustc 1.100 reports it)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let e = |line: usize, col: usize, what: &str| Some((line, col, format!("the value of the associated {what} must be specified (E0191)")));
    let src = "trait Trait {\n    type Bar;\n}\ntype Foo = dyn Trait;\nfn main() {}\n";
    assert_eq!(first(src), e(4, 16, "type `Bar` in `Trait`"), "type_alias");
    let src = "trait Foo { type A; fn dummy(&self) {} }\nfn bar(_x: &dyn Foo) {}\nfn main() {}\n";
    assert_eq!(first(src), e(2, 17, "type `A` in `Foo`"), "parameter");
    let src = "trait Tr { type A; type B; }\nfn f(_: &dyn Tr<A = u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), e(2, 14, "type `B` in `Tr`"), "one_bound");
    let src = "trait T3 { type A; type B; type C; }\nfn f(_: &dyn T3) {}\nfn main() {}\n";
    assert_eq!(first(src), e(2, 14, "types `A`, `B` and `C` in `T3`"), "three_in_one_trait");
    // (several traits: each `X` in `Tr`, sorted)
    let src = "trait Sub: Super + Zed { type Y; }\ntrait Zed { type Z; }\ntrait Super { type X; }\nfn f(_: &dyn Sub) {}\nfn main() {}\n";
    assert_eq!(first(src), e(4, 14, "types `X` in `Super`, `Y` in `Sub`, `Z` in `Zed`"), "supertraits");
    // (a binding on the object goes to its own trait first; a supertrait's binding in the trait's header counts,
    // unless it names `Self`)
    let src = "pub trait Super { type X; }\npub trait Sub: Super { type X; }\nfn f<T>(_: Box<dyn Sub<X = T>>) {}\nfn main() {}\n";
    assert_eq!(first(src), e(3, 20, "type `X` in `Super`"), "shadowed");
    let src = "trait Super { type X; }\ntrait Sub: Super<X = u8> { type Y; }\nfn f(_: &dyn Sub<Y = u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "bound_in_header");
    let src = "trait Base { type Output; }\ntrait Helper: Base<Output = <Self as Helper>::Target> { type Target; }\nfn f(_: Box<dyn Helper<Target = i32>>) {}\nfn main() {}\n";
    assert_eq!(first(src), e(3, 17, "type `Output` in `Base`"), "self_in_header_binding");
    // (the trait's own arguments as written)
    let src = "trait G<T> { type A; }\nfn f<'a>(_: Box<dyn G<&'a str> + Send + 'a>) {}\nfn main() {}\n";
    assert_eq!(first(src), e(2, 21, "type `A` in `G<&'a str>`"), "arguments_shown");
    // (std's traits; a path to std's beside the program's trait of the name)
    let src = "fn f(_: &dyn Iterator) {}\nfn main() {}\n";
    assert_eq!(first(src), e(1, 14, "type `Item` in `Iterator`"), "std_iterator");
    let src = "fn f(_: &dyn DoubleEndedIterator) {}\nfn main() {}\n";
    assert_eq!(first(src), e(1, 14, "type `Item` in `Iterator`"), "std_supertrait");
    let src = "fn g(_: Box<dyn std::ops::Deref>) {}\nfn main() {}\n";
    assert_eq!(first(src), e(1, 17, "type `Target` in `Deref`"), "std_path");
    let src = "trait Iterator { fn go(&self); }\nfn f(_: &dyn Iterator) {}\nfn g(_: &dyn std::iter::Iterator) {}\nfn main() {}\n";
    assert_eq!(first(src), e(3, 14, "type `Item` in `std::iter::Iterator`"), "own_trait_of_std_name");
    // (before E0038, as rustc: `fn new() -> Self` alone does not hide it)
    let src = "trait Tr { type A; fn new() -> Self; }\nfn f(_: &dyn Tr) {}\nfn main() {}\n";
    assert_eq!(first(src), e(2, 14, "type `A` in `Tr`"), "before_e0038");
    // (left alone: every type bound, `where Self: Sized`, `Fn(..)` sugar, a generic associated type (E0038), a
    // `dyn` in a string or a comment, a name that only contains `dyn`)
    let src = "trait S { type A where Self: Sized; type B; fn g(&self) {} }\nfn f(_: &dyn S<B = u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "where_self_sized");
    let src = "fn f(_: &dyn Fn(u8) -> u8, _: Box<dyn Iterator<Item = u8> + Send>, _: &dyn IntoIterator<Item = u8, IntoIter = std::vec::IntoIter<u8>>) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "all_bound");
    let src = "trait Ga { type A<'a>; }\nfn f(_: &dyn Ga) {}\nfn main() {}\n";
    assert!(first(src).is_none_or(|d| !d.2.contains("E0191")), "gat");
    let src = "trait Tr { type A; }\n// dyn Tr\nfn dyn_tr() -> &'static str { \"dyn Tr\" }\nfn main() { let _ = dyn_tr(); }\n";
    assert_eq!(first(src), None, "string_and_comment");
    // (a bound that implies Sized; a supertrait bound by two paths, one type each (rust-lang/rust#102933))
    let src = "trait Other: Sized {}\ntrait Boo { type Assoc where Self: Other; }\nfn boo(_: &dyn Boo) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "implies_sized");
    let src = "pub trait Service { type Response; type Fut; }\npub trait A1: Service<Response = i32> {}\npub trait A2: Service<Fut = u8> + A1 { fn foo(&self) {} }\nfn f(_: &dyn A2) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "bound_by_two_paths");
    // (a binding two supertraits could take binds neither (E0222 too); a wrong count of arguments is E0107 alone)
    let src = "pub trait Vehicle { type Color; }\npub trait Bx { type Color; }\npub trait BoxCar: Bx + Vehicle {}\nfn d<C>(_: &dyn BoxCar<Color = C>) {}\nfn main() {}\n";
    assert_eq!(first(src), e(4, 17, "types `Color` in `Bx`, `Color` in `Vehicle`"), "ambiguous_binding");
    let src = "trait T<X, Y = u8> { type A; }\nfn f(_: &dyn T<u8, A = u8>) {}\nfn g(_: &dyn T<u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), e(3, 14, "type `A` in `T<u8>`"), "defaulted_parameter");
    let src = "pub trait T<X, Y> { type A; type B; type C; }\npub struct Foo { i: Box<dyn T<usize, usize, usize, usize, B = usize>> }\nfn main() {}\n";
    assert_eq!(first(src), Some((2, 29, "trait takes 2 generic arguments but 4 generic arguments were supplied (E0107)".to_string())), "too_many_arguments");
}

#[test]
fn review100_capture_visibility_dyn_gat() {
    // (each expected line, column and message is rustc 1.100's on the same source; None where rustc accepts it)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    // (E0449: past a nested comment; `pub(crate)` and `unsafe` before `extern`; not an item in a discriminant)
    let vis = "visibility qualifiers are not permitted here (E0449)";
    let src = "trait T { fn f(&self); }\nstruct S;\nimpl T for S { #[inline] /* a /* b */ c */ pub fn f(&self) {} }\nfn main() {}\n";
    assert_eq!(first(src), at(3, 44, vis), "nested_comment");
    let src = "pub(crate) unsafe extern \"C\" { fn f(); }\npub unsafe extern \"C\" { fn g(); }\nfn main() {}\n";
    assert_eq!(first(src), at(1, 1, vis), "pub_crate_unsafe_extern");
    let src = "unsafe extern \"C\" { fn f(); }\npub unsafe extern \"C\" { fn g(); }\nfn main() {}\n";
    assert_eq!(first(src), at(2, 1, vis), "pub_unsafe_extern");
    let src = "enum E { A = { pub const N: isize = 1; N } }\nfn main() { let _ = E::A; }\n";
    assert_eq!(first(src), None, "discriminant_block");
    let src = "enum E { A = { pub const N: isize = 1; N }, B(pub u8) }\nfn main() {}\n";
    assert_eq!(first(src), at(1, 47, vis), "field_after_discriminant");
    // (E0434: at the free use, not one a nested block or a closure binds; not a sibling fn's parameter on the same
    // line; columns in characters)
    let cap = "can't capture dynamic environment in a fn item (E0434)";
    let src = "fn outer(x: u32) -> u32 {\n    fn inner() -> u32 { { let x = 1u32; let _ = x; } x }\n    x\n}\nfn main() { outer(1); }\n";
    assert_eq!(first(src), at(2, 54, cap), "free_use_after_block");
    let src = "fn outer() {\n    let s = 1u8;\n    fn inner() -> u8 { let f = |s: u8| s; f(1) + s }\n}\nfn main() { outer(); }\n";
    assert_eq!(first(src), at(3, 50, cap), "free_use_after_closure");
    let src = "    fn unrelated(drop: u8) { let _ = drop; } fn outer() { fn inner() { drop(0u8); } inner(); }\nfn main() { unrelated(1); outer(); }\n";
    assert_eq!(first(src), None, "sibling_on_one_line");
    let src = "fn main() {\n    let x = 1u8;\n    fn inner() -> u8 { let _s = \"ああああああああああああああ\"; x }\n}\n";
    assert_eq!(first(src), at(3, 51, cap), "non_ascii_first_line");
    // (E0191: a turbofish; a `<..>` far after the name; the principal trait after auto traits and a lifetime; each
    // instantiation of a supertrait; `where Self: Base` as a supertrait)
    let src = "fn f(_: &dyn Iterator::<Item = u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "turbofish");
    let src = format!("fn f(_: &dyn Iterator{}<Item = u8>) {{}}\nfn main() {{}}\n", " ".repeat(49));
    assert_eq!(first(&src), None, "far_arguments");
    let src = "fn f(_: Box<dyn Fn(u8) -> u8 + Send>, _: &dyn Send, _: &(dyn Sync + Send)) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "auto_traits_alone");
    let item = |what: &str| format!("the value of the associated {what} must be specified (E0191)");
    let src = "type Obj = dyn Send + Iterator;\nfn main() {}\n";
    assert_eq!(first(src), at(1, 23, &item("type `Item` in `Iterator`")), "after_auto_trait");
    let src = "fn f<'a>(_: &(dyn 'a + Iterator)) {}\nfn main() {}\n";
    assert_eq!(first(src), at(1, 24, &item("type `Item` in `Iterator`")), "after_lifetime");
    let src = "trait Sup<T> { type Assoc: Default; }\nimpl<T: Default> Sup<T> for () { type Assoc = T; }\nimpl<T: Default, U: Default> Dyn<T, U> for () {}\ntrait Dyn<A, B>: Sup<A, Assoc = A> + Sup<B> {}\nfn main() { let _q: <dyn Dyn<i32, u32> as Sup<u32>>::Assoc = Default::default(); }\n";
    assert_eq!(first(src), at(5, 26, &item("type `Assoc` in `Sup<u32>`")), "per_instantiation");
    let src = "trait Sup<T> { type Assoc; }\ntrait Dyn<A>: Sup<A, Assoc = A> + Sup<u8, Assoc = u8> {}\nfn f(_: &dyn Dyn<i32>) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "both_instantiations_bound");
    let src = "trait Base { type A; }\ntrait Sub where Self: Base {}\nfn f(_: &dyn Sub) {}\nfn main() {}\n";
    assert_eq!(first(src), at(3, 14, &item("type `A` in `Base`")), "where_self");
    let src = "trait Base { type A; }\ntrait Other {}\ntrait Sub where Self: Other, Self: Fn(u8, u8) + Base {}\nfn f(_: &dyn Sub) {}\nfn main() {}\n";
    assert_eq!(first(src), at(4, 14, &item("type `A` in `Base`")), "where_self_clauses");
    let src = "trait Base { type A; }\ntrait Sub where Self: Base<A = u8> {}\nfn f(_: &dyn Sub) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "where_self_bound");
    // (a supertrait walk cut short at 64 traits says nothing about the ones it did not reach: here the binding of
    // `Base::A` is past the cut, and rustc accepts the object)
    let mut src = String::from("trait Base { type A; }\ntrait T0: Base + T1 {}\n");
    for i in 1..70 {
        src += &format!("trait T{i}: T{} {{}}\n", i + 1);
    }
    src += "trait T70: Base<A = u8> {}\nfn f(_: &dyn T0) {}\nfn main() {}\n";
    assert_eq!(first(&src), None, "long_chain");
    // (E0107: a GAT's turbofish; a qualified path whose trait has arguments; a dyn's count of trait arguments)
    let src = "trait Lend { type Item<'a> where Self: 'a; fn next<'a>(&'a mut self) -> Self::Item::<'a>; }\nfn main() {}\n";
    assert_eq!(first(src), None, "gat_turbofish");
    let src = "trait Tr<T> { type Item<'a>; }\nfn f<U: Tr<u8>>() { let _: Option<<U as Tr<u8>>::Item> = None; }\nfn main() {}\n";
    assert_eq!(first(src), at(2, 50, "missing generics for associated type `Tr::Item` (E0107)"), "qualified_trait_arguments");
    let src = "trait T<X> { type A; }\nfn f(_: &dyn T<A = u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), at(2, 14, "trait takes 1 generic argument but 0 generic arguments were supplied (E0107)"), "dyn_binding_only");
    let src = "trait T<X> { type A; }\nfn f(_: &dyn T) {}\nfn main() {}\n";
    assert_eq!(first(src), at(2, 14, "missing generics for trait `T` (E0107)"), "dyn_no_arguments");
    let src = "trait T<X, Y = u8> { type A; }\nfn f(_: &dyn T<u8, u8, u8, A = u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), at(2, 14, "trait takes at most 2 generic arguments but 3 generic arguments were supplied (E0107)"), "dyn_too_many");
}

#[test]
fn malformed_attribute_input() {
    // (a built-in attribute in a shape rustc cannot read, as rustc 1.100 reports it; a `cfg` predicate is read from
    // the source as written, as the configuring takes the attributes away)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let lit = |found: &str| format!("expected a literal (`1u8`, `1.0f32`, `\"string\"`, etc.) here, found {found}");
    let cases: &[(&str, Option<String>)] = &[
        // (deprecated: known keys with string values, each once)
        ("#[deprecated(since = \"a\", note = \"a\", reason)]\nfn f() {}\nfn main() { }\n", Some("malformed `deprecated` attribute input".into())),
        ("#[deprecated(reason = \"x\")]\nfn f() {}\nfn main() { }\n", Some("malformed `deprecated` attribute input".into())),
        ("#[deprecated(\"since\")]\nfn f() {}\nfn main() { }\n", Some("malformed `deprecated` attribute input".into())),
        ("#[deprecated(since = b\"1.29\", note = \"hi\")]\nfn f() {}\nfn main() { }\n", Some("malformed `deprecated` attribute input".into())),
        ("#[deprecated(since = \"a\", since = \"b\", note = \"c\")]\nfn f() {}\nfn main() { }\n", Some("malformed `deprecated` attribute input".into())),
        ("#[deprecated(note = test)]\nfn f() {}\nfn main() { }\n", Some(lit("expression"))),
        ("#[deprecated(note = concat!(\"a\", \"b\"))]\nfn f() {}\nfn main() { }\n", Some(lit("macro call"))),
        ("#[deprecated(since = r\"1.0\", note = \"a, b\")]\nfn f() {}\n#[deprecated()]\nfn g() {}\nfn main() { }\n", None),
        // (repr, windows_subsystem, link)
        ("#[repr(\"C\")]\nstruct A {}\nfn main() {}\n", Some("malformed `repr` attribute input".into())),
        ("#[repr(C, align(8))]\nstruct A { x: u8 }\nfn main() { let _ = A { x: 1 }.x; }\n", None),
        ("#![windows_subsystem = \"wrong\"]\nfn main() {}\n", Some("malformed `windows_subsystem` attribute input".into())),
        ("#![windows_subsystem = \"console\"]\nfn main() {}\n", None),
        ("#[link(kind = \"wonderful_unicorn\")] extern \"C\" {}\nfn main() {}\n", Some("malformed `link` attribute input".into())),
        // (cfg predicates: a name, `name = \"value\"`, all / any of any number, not of one)
        ("#[cfg(foo(bar))]\nfn check() {}\nfn main() {}\n", Some("malformed `cfg` attribute input".into())),
        ("fn main() {}\n#[cfg(not())]\nfn f() {}\n", Some("malformed `cfg` attribute input".into())),
        ("fn main() {}\n#[cfg(a, b)]\nfn f() {}\n", Some("malformed `cfg` attribute input".into())),
        ("fn main() {}\n#[cfg(foo = 1)]\nfn f() {}\n", Some("malformed `cfg` attribute input".into())),
        ("fn main() {}\n#[cfg(feature = -1)]\nfn f() {}\n", Some(lit("expression"))),
        ("fn main() {}\n#[cfg(target-os = \"windows\")]\nfn f() {}\n", Some("expected one of `(`, `,`, `::`, or `=`, found `-`".into())),
        ("#![cfg_attr(a())]\nfn main() {}\n", Some("malformed `cfg_attr` attribute input".into())),
        ("#[cfg_attr(foo(bar), inline)]\nfn f() {}\nfn main() {}\n", Some("malformed `cfg_attr` attribute input".into())),
        ("#[cfg(all())]\nfn f() {}\n#[cfg(not(any()))]\nfn g() {}\n#[cfg(all(unix,))]\nfn h() {}\n#[cfg(feature = \"a\")]\nfn i() {}\nfn main() {}\n", None),
        // (cfg! of one predicate)
        ("fn main() {\n    let _ = cfg!();\n}\n", Some("macro requires a cfg-pattern as an argument".into())),
        ("fn main() {\n    if cfg!(not()) { }\n}\n", Some("malformed `cfg` macro input".into())),
        ("fn main() {\n    let _ = cfg!(a, b);\n}\n", Some("expected 1 cfg-pattern".into())),
        // (not one in a comment, a string or a macro's pattern)
        ("// #[cfg(foo(bar))]\nfn main() { let _ = \"#[cfg(foo(bar))]\"; let _ = cfg!(unix); }\nmacro_rules! m { ($p:meta) => { #[cfg($p)] fn x() {} } }\n", None),
    ];
    for (src, want) in cases {
        let got = first(src);
        match want {
            Some(m) => assert_eq!(got.as_ref().map(|d| d.1.as_str()), Some(m.as_str()), "{src}"),
            None => assert_eq!(got, None, "{src}"),
        }
    }
}

#[test]
fn attribute_duplicates_and_paths_as_doc_values() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let cases = [
        ("#![deprecated]\n#![deprecated]\nfn main() {}", 2, "multiple `deprecated` attributes"),
        ("#![allow(deprecated)]\n#[deprecated]\n#[deprecated = \"note\"]\nfn f() {}\nfn main() {}", 3, "multiple `deprecated` attributes"),
        ("trait T {\n#[doc = T]\nfn f();\n}\nfn main() {}", 2, "attribute value must be a literal"),
        ("#[doc =\ncrate::DOC]\nfn f() {}\nfn main() {}", 2, "attribute value must be a literal"),
        ("#![debugger_visualizer(random_file = \"viewer\")]\nfn main() {}", 1, "malformed `debugger_visualizer` attribute input"),
        ("#![debugger_visualizer(natvis_file = \"a\", gdb_script_file = \"b\")]\nfn main() {}", 1, "malformed `debugger_visualizer` attribute input"),
    ];
    for (src, line, msg) in cases {
        let diagnostics = session.check(src);
        assert_eq!(diagnostics.first().map(|d| (d.line, d.msg.as_str())), Some((line, msg)), "{src}");
    }
    let src = "#[deprecated]\nfn f() {}\n#[deprecated]\n#[doc = concat!(\"a\", \"b\")]\nfn g() {}\nfn main() {}";
    assert!(session.check(src).is_empty());
    let src = "macro_rules! with_doc { ($doc:expr) => { #[doc = $doc] fn f() {} }; }\nwith_doc!(concat!(\"\"));\nfn main() {}";
    assert!(session.check(src).is_empty());
}

#[test]
fn crate_attribute_values() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    assert_eq!(
        first("#![crate_name = /* name */\n   r#\"\"#]\nfn main() {}\n"),
        Some((2, 4, "crate name must not be empty".into())),
    );
    assert_eq!(
        first("#![crate_type=\"unknown\"]\nfn main() {}\n"),
        Some((1, 15, "invalid `crate_type` value".into())),
    );
    for level in ["allow", "warn", "expect"] {
        assert_eq!(
            first(&format!("#![{level}(unknown_crate_types)]\n#![crate_type=\"unknown\"]\nfn main() {{}}\n")),
            None,
        );
    }
    assert_eq!(
        first("#![warn(unknown_crate_types)]\n#![deny(warnings)]\n#![crate_type=\"unknown\"]\nfn main() {}\n"),
        Some((3, 15, "invalid `crate_type` value".into())),
    );
    assert_eq!(first("#![crate_name=\"valid\"]\n#![crate_type=\"bin\"]\nfn main() {}\n"), None);
}

#[test]
fn gat_arity_at_uses() {
    // (E0107 at a use of a generic associated type without its arguments or with the wrong number of lifetimes,
    // as rustc 1.100 reports them; valid uses, bindings with arguments and other traits' names are left alone)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let src = "trait StreamingIterator {\n    type Item<'a>;\n    fn next(&mut self) -> Option<Self::Item>;\n}\nfn main() {}\n";
    assert_eq!(first(src), Some((3, 40, "missing generics for associated type `StreamingIterator::Item` (E0107)".to_string())), "self_path");
    let src = "trait Provider {\n    type A<'a>;\n}\nstruct Holder<B> {\n    inner: Box<dyn Provider<A = B>>,\n}\nfn main() {}\n";
    assert_eq!(first(src), Some((5, 29, "missing generics for associated type `Provider::A` (E0107)".to_string())), "binding");
    let src = "trait Foo {\n    type Assoc<'a, const N: usize>;\n}\nfn foo<T: Foo>() {\n    let _: <T as Foo>::Assoc<3>;\n}\nfn main() {}\n";
    assert_eq!(first(src), Some((5, 24, "associated type takes 1 lifetime argument but 0 lifetime arguments were supplied (E0107)".to_string())), "qualified_lifetime");
    let src = "trait Lend {\n    type Item<'a> where Self: 'a;\n    fn next<'a>(&'a mut self) -> Option<Self::Item<'a>>;\n}\nstruct W(Vec<u8>);\nimpl Lend for W {\n    type Item<'a> = &'a u8;\n    fn next<'a>(&'a mut self) -> Option<Self::Item<'a>> { self.0.first() }\n}\nfn take<T: for<'a> Lend<Item<'a> = &'a u8>>(t: &mut T) -> u8 { *t.next().unwrap() }\nfn main() {\n    let v: Vec<u8> = vec![1];\n    let _: Box<dyn Iterator<Item = &u8>> = Box::new(v.iter());\n    let _ = take(&mut W(vec![3]));\n}\n";
    assert_eq!(first(src), None, "valid_uses_ok");
}

#[test]
fn gat_type_arguments_meet_declared_bounds() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "trait Provider { type Item<T: Copy, U> where U: Copy; }\n\
        impl Provider for () { type Item<T: Copy, U> = () where U: Copy; }\n\
        fn main() { let _: <() as Provider>::Item<u8, u16>; }\n";
    assert!(check(source).is_empty());
    for args in ["String, u16", "u8, String"] {
        let errors = check(&source.replace("u8, u16", args));
        assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("String: Copy")), "{errors:?}");
    }
    let source = "trait Accept<const N: usize> {}\n\
        impl Accept<3> for u16 {}\n\
        trait Provider { type Item<T: Accept<N>, const N: usize>; }\n\
        impl Provider for () { type Item<T: Accept<N>, const N: usize> = (); }\n\
        fn main() { let _: <() as Provider>::Item<u16, 3>; }\n";
    assert!(check(source).is_empty());
    let errors = check(&source.replace("u16, 3", "u16, 4"));
    assert!(errors.iter().any(|d| d.line == 5 && d.msg.contains("u16: Accept")), "{errors:?}");
}

#[test]
fn unsafe_attributes() {
    // (`#[unsafe(..)]` around an attribute that is not an unsafe one, the keyword where a path goes, and an unsafe
    // attribute without `unsafe` where that is an error, as rustc 1.100 reports them)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    let f = "pub extern \"C\" fn f() {}\nfn main() {}\n";
    for a in ["repr(C)", "inline", "link_name = \"x\"", "doc = \"x\"", "diagnostic::on_unimplemented(message = \"m\")"] {
        let name = a.split(['(', ' ']).next().unwrap();
        assert_eq!(check(2021, &format!("#[unsafe({a})]\n{f}")), at(1, &format!("`{name}` is not an unsafe attribute")), "{a}");
    }
    for a in ["no_mangle", "export_name = \"x\"", "link_section = \".x\""] {
        assert_eq!(check(2021, &format!("#[unsafe({a})]\n{f}")), None, "unsafe_{a}");
        assert_eq!(check(2021, &format!("#[{a}]\n{f}")), None, "bare_2021_{a}");
        assert_eq!(check(2024, &format!("#[{a}]\n{f}")), at(1, "unsafe attribute used without unsafe"), "bare_2024_{a}");
    }
    assert_eq!(check(2015, &format!("#![deny(rust_2024_compatibility)]\n#[no_mangle]\n{f}")), at(2, "unsafe attribute used without unsafe"), "denied_lint");
    assert_eq!(check(2021, "#[unsafe(unsafe(no_mangle))]\nfn a() {}\nfn main() {}\n"), at(1, "expected identifier, found keyword `unsafe`"), "double");
    assert_eq!(check(2021, "#[derive(unsafe(Debug))]\nstruct Foo;\nfn main() {}\n"), at(1, "expected identifier, found keyword `unsafe`"), "in_derive");
    assert_eq!(check(2021, "#[derive(Debug, unsafety)]\nstruct Foo;\nfn main() {}\n").is_some_and(|d| d.1.contains("keyword")), false, "a_name_starting_with_unsafe");
    assert_eq!(check(2024, "#[unsafe(does_not_exist)]\nfn aa() {}\nfn main() {}\n"), at(1, "cannot find attribute `does_not_exist` in this scope"), "unknown_first");
}

#[test]
fn crate_only_outer_attribute_lint() {
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    for (outer, name) in [("feature(rustc_attrs)", "feature"), ("no_core", "no_core"), ("compiler_builtins", "compiler_builtins")] {
        let src = format!("#[deny(unused_attributes)]\n#[{outer}]\nfn f() {{}}\nfn main() {{ f(); }}");
        assert_eq!(check(&src), Some((2, format!("crate-level attribute should be an inner attribute: add an exclamation mark: `#![{name}]`"))));
        let allowed = src.replace("deny(", "allow(");
        if name == "feature" {
            assert_eq!(check(&allowed), None);
        } else {
            // Allowing the lint leaves the independent feature gate in force.
            assert!(check(&allowed).is_some_and(|(_, msg)| msg.contains("E0658")));
            assert_eq!(check(&format!("#![feature({name})]\n{allowed}")), None);
        }
    }
    let error = |line| Some((line, "crate-level attribute should be an inner attribute: add an exclamation mark: `#![crate_name]`".to_string()));
    assert_eq!(check("#![deny(unused)]\n#[crate_name = \"example\"]\nfn main() {}"), error(2));
    assert_eq!(check("#[deny(unused_attributes)]\n#[crate_name = \"example\"]\nfn main() {}"), error(2));
    assert_eq!(check("#![deny(unused_attributes)]\n#[crate_name = \"example\"]\n#[allow(unused_attributes)]\nfn main() {}"), None);
    assert_eq!(check("#![allow(unused_attributes)]\n#[deny(warnings)]\n#[crate_name = \"example\"]\nfn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(warnings)]\n#[crate_name = \"example\"]\nfn main() {}"), error(3));
    assert_eq!(check("#![deny(warnings)]\n#[warn(unused_attributes)]\n#[crate_name = \"example\"]\nfn main() {}"), error(3));
    assert_eq!(check("#[crate_name = \"example\"]\nfn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#![crate_name = \"example\"]\nfn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[cfg(any())]\n#[crate_name = \"example\"]\nfn disabled() {}\nfn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(unused_attributes)] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), None);
    assert_eq!(check("#[deny(/* module policy */ unused_attributes)] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), error(1));
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(unused_attributes)] mod m { #[crate_name = \"inside\"] pub fn f() {} } #[crate_name = \"outside\"] fn main() { m::f(); }"), error(2));
    assert_eq!(check("#![deny(warnings)]\nmod m { #![allow(unused_attributes)] #[warn(unused_attributes)] mod n { #[crate_name = \"example\"] pub fn f() {} } pub fn run() { n::f(); } }\nfn main() { m::run(); }"), error(2));
    assert_eq!(check("#[forbid(unused_attributes)] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), error(1));
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(unused_attributes)] mod m { pub fn f() { #[crate_name = \"example\"] fn nested() {} nested(); } }\nfn main() { m::f(); }"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(unused_attributes)] fn main() { #[crate_name = \"example\"] fn nested() {} nested(); }"), None);
    assert_eq!(check("#[deny(unused_attributes)] fn main() { #[crate_name = \"example\"] fn nested() {} nested(); }"), error(1));
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(unused_attributes)] fn main() { #[deny(unused_attributes)] #[crate_name = \"example\"] fn nested() {} nested(); }"), error(2));
    let siblings = "#![deny(unused_attributes)]\n#[allow(unused_attributes)] fn a() { #[crate_name = \"same\"] fn child_a() {} child_a(); } fn b() { #[crate_name = \"same\"] fn child_b() {} child_b(); }\nfn main() { a(); b(); }";
    assert_eq!(check(siblings), error(2));
    assert_eq!(check(&siblings.replace("child_b", "child_a")), error(2));
    let block = "#![deny(unused_attributes)]\nfn main() { #[allow(unused_attributes)] { #[crate_name = \"example\"] fn nested() {} nested(); } }";
    assert_eq!(check(block), None);
    assert_eq!(check(&block.replace("allow(unused_attributes)", "deny(unused_attributes)")), error(2));
    assert_eq!(check("#![deny(unused_attributes)]\nfn main() { #[allow(unused_attributes)] if false {} /* branch */ else { #[crate_name = \"example\"] fn nested() {} nested(); } }"), None);
    let generic_let = "#![deny(unused_attributes)]\nfn main() { #[allow(unused_attributes)] let _: Result<(), ()> = { #[crate_name = \"example\"] fn nested() {} nested(); Ok(()) }; }";
    assert_eq!(check(generic_let), None);
    assert_eq!(check(&generic_let.replace("Ok(()) };", "Ok(()) }; #[crate_name = \"next\"] fn next() {} next();")), error(2));
    assert_eq!(check("#![deny(unused_attributes)]\nfn main() { #[allow(unused_attributes)] if { true } { #[crate_name = \"example\"] fn nested() {} nested(); } }"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(r#unused_attributes)] #[crate_name = \"example\"] fn main() {}"), None);
    assert_eq!(check("#![deny(r#warnings)]\n#[allow(r#unused)] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), None);
    assert_eq!(check("#![deny(r#unused_attributes)]\n#[crate_name = \"example\"] fn main() {}"), error(2));
    assert_eq!(check("#[deny(r#unused_attributes)] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), error(1));
    assert_eq!(check("#![deny(unused_attributes)]\n#[r#allow(unused_attributes)] #[crate_name = \"example\"] fn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[crate_name = \"example\"] fn main() { #![allow(unused_attributes)] }"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[crate_name = \"example\"] mod m {}\nfn main() {}"), error(2));
    assert_eq!(check("#![deny(unused_attributes)]\n#[crate_name = \"example\"] mod m { #![allow(unused_attributes)] }\nfn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[crate_name = \"example\"] #[cfg(any())] mod m {}\nfn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[cfg_attr(all(), no_std)] pub(crate) mod r#gen {}\nfn main() {}"),
        Some((2, "crate-level attribute should be an inner attribute: add an exclamation mark: `#![no_std]`".into())));
    assert_eq!(check("#![deny(unused_attributes)]\nmacro_rules! unused { () => { #[crate_name = \"example\"] mod m {} }; }\nfn main() {}"), None);
    assert_eq!(check("#[crate_name = \"example\"] fn main() { #![deny(unused_attributes)] }"), error(1));
    assert_eq!(check("#![deny(unused_attributes)]\nstruct S;\n#[crate_name = \"example\"] impl S { #![allow(unused_attributes)] fn f() {} }\nfn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[crate_name = \"example\"] trait Tr { #![allow(unused_attributes)] fn f(); }\nfn main() {}"), None);
    assert_eq!(check("#[crate_name = \"example\"] trait Tr { #![deny(unused_attributes)] fn f(); }\nfn main() {}"), error(1));
    assert_eq!(check("#![deny(unused_attributes)]\n#[crate_name = \"example\"] extern \"C\" { #![allow(unused_attributes)] }\nfn main() {}"), None);
    assert_eq!(check("#[crate_name = \"example\"] unsafe extern \"C\" { # /* lint */ ! [deny(unused_attributes)] }\nfn main() {}"), error(1));
    assert_eq!(check("#![deny(unused_attributes)]\n#[cfg_attr(all(), allow(unused_attributes), allow(dead_code))] #[crate_name = \"example\"] fn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[cfg_attr(all(), doc = \"docs\", allow(unused_attributes))] #[crate_name = \"example\"] fn main() {}"), None);
    let configured_module = "#![deny(unused_attributes)]\n#[cfg_attr(all(), allow(unused_attributes), allow(dead_code))] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }";
    assert_eq!(check(configured_module), None);
    assert_eq!(check(&configured_module.replace("allow(unused_attributes), allow(dead_code)", "doc = \"docs\", allow(unused_attributes)")), None);
    assert_eq!(check(&configured_module.replace("allow(dead_code)", "deny(unused_attributes)")), error(2));
    assert_eq!(check(&configured_module.replace("allow(dead_code)", "allow(r#unused_attributes)").replace("allow(unused_attributes)", "deny(unused_attributes)")), None);
    assert_eq!(check("#[deny(dead_code, reason = \"policy,unused_attributes,details\")] #[crate_name = \"example\"] fn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(dead_code, reason = \"policy,unused_attributes,details\")] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), error(2));
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(r#unused_attributes, reason = \"policy,reason,details\")] #[crate_name = \"example\"] fn main() {}"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n# /* policy */ [allow(unused_attributes)] # [doc = \"docs\"] mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n#[allow(unused_attributes)] pub(in crate /* ) */) mod m { #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), None);
    assert_eq!(check("#! /* policy */ [deny(unused_attributes)]\n# [crate_name = \"example\"] fn main() {}"), error(2));
    assert_eq!(check("# /* crate */ ! [deny(unused_attributes)]\nmod m { # /* module */ ! [allow(unused_attributes)] #[crate_name = \"example\"] pub fn f() {} }\nfn main() { m::f(); }"), None);
    assert_eq!(check("#![deny(unused_attributes)]\n# [crate_name = \"example\"] fn main() { # /* local */ ! [allow(unused_attributes)] }"), None);
    let expanded_module = "#![deny(unused_attributes)]\nmacro_rules! make { () => { #[allow(unused_attributes)] mod m { #[crate_name = \"example\"] pub fn f() {} } }; }\nmake!();\nfn main() { m::f(); }";
    assert_eq!(check(expanded_module), None);
    assert_eq!(check(&expanded_module.replace("allow(unused_attributes)", "deny(unused_attributes)")), error(3));
    assert_eq!(check("#![deny(unused_attributes)]\nmacro_rules! make { () => { #[crate_name = \"example\"] mod m {} }; }\nmake!();\nfn main() {}"), error(3));
    let mut session = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    session.keep_for_edits();
    assert!(session.check(expanded_module).is_empty());
    assert!(session.check(&expanded_module.replace("m::f();", "m::f(); m::f();")).is_empty());
    let denied_module = expanded_module.replace("allow(unused_attributes)", "deny(unused_attributes)");
    assert_eq!(session.check(&denied_module).first().map(|d| (d.line, d.msg.clone())), error(3));
}

#[test]
fn proc_macro_attributes_outside_a_proc_macro_crate() {
    // (a proc macro's attribute in a crate that is not `proc-macro`, as rustc 1.100 reports it: on a fn, the crate
    // type; on another item, the item's kind. A comment that names the crate type does not make the crate one)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    for a in ["proc_macro", "proc_macro_derive", "proc_macro_attribute"] {
        let input = if a == "proc_macro_derive" { "(Foo)" } else { "" };
        let src = format!("// `proc-macro`\n#[{a}{input}]\npub fn f(a: u8) -> u8 {{ a }}\nfn main() {{}}\n");
        assert_eq!(first(&src), at(2, &format!("the `{a}` attribute is only usable with crates of the `proc-macro` crate type")), "{a}_fn");
        let src = format!("#[{a}{input}]\npub struct S;\nfn main() {{}}\n");
        assert_eq!(first(&src), at(1, &format!("the `{a}` attribute cannot be used on structs")), "{a}_struct");
    }
}

#[test]
fn review100_second_round() {
    // (each expected line, column and message is rustc 1.100's on the same source; None where rustc accepts it)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    let item = |what: &str| format!("the value of the associated {what} must be specified (E0191)");
    let cap = "can't capture dynamic environment in a fn item (E0434)";
    // (E0449: a comment inside `pub(..)`)
    let src = "pub(in crate /* ) */) unsafe extern \"C\" { fn f(); }\nfn main() {}\n";
    assert_eq!(first(src), at(1, 1, "visibility qualifiers are not permitted here (E0449)"), "comment_in_restricted_visibility");
    // (E0434: a format string's capture, and `matches!`'s operands)
    let src = "fn outer(x: u8) {\n    fn inner() {\n        let _ = format!(\"{x}\");\n    }\n}\nfn main() { outer(1); }\n";
    assert_eq!(first(src), at(3, 27, cap), "format_capture");
    let src = "fn outer(x: u8) {\n    fn inner() -> bool {\n        matches!(\n            x, 1)\n    }\n}\nfn main() { outer(1); }\n";
    assert_eq!(first(src), at(4, 13, cap), "matches_operand");
    let src = "fn outer(x: u8) {\n    fn inner(y: u8) -> bool {\n        matches!(y,\n            1 if x > 0)\n    }\n}\nfn main() { outer(1); }\n";
    assert_eq!(first(src), at(4, 18, cap), "matches_guard");
    // (E0107: an associated fn of a GAT's name is a value; a trait that requires arguments is not settled by its name)
    let src = "trait Tr { type A<'a>; #[allow(non_snake_case)] fn A() {} fn f() { Self::A(); } }\nfn main() {}\n";
    assert_eq!(first(src), None, "assoc_fn_of_the_name");
    let src = "trait Tr { type A<'a>; fn f() -> Self::A; }\nfn main() {}\n";
    assert_eq!(first(src), at(1, 40, "missing generics for associated type `Tr::A` (E0107)"), "type_use_still_reported");
    let src = "trait T<X> {}\ntype Obj = dyn T;\nfn main() {}\n";
    assert_eq!(first(src), at(2, 16, "missing generics for trait `T` (E0107)"), "dyn_of_trait_without_types");
    // (E0191: an instantiation with its defaults is one, however written; a lifetime is not a type argument)
    let src = "trait Base<T = u8> { type A; type B; }\ntrait Mid: Base<A = u8> {}\ntrait Root: Base<u8, B = u8> + Mid {}\nfn f(_: &dyn Root) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "defaults_merge");
    let src = "trait Base<T = u8> { type A; type B; }\ntrait Mid: Base<A = u8> {}\ntrait Root: Base<u8> + Mid {}\nfn f(_: &dyn Root) {}\nfn main() {}\n";
    assert_eq!(first(src), at(4, 14, &item("type `B` in `Base`")), "defaults_left_out_of_the_message");
    let src = "trait Base<T = u8> { type A; }\ntrait Mid: Base<u16, A = u8> {}\ntrait Root: Base + Mid {}\nfn f(_: &dyn Root) {}\nfn main() {}\n";
    assert_eq!(first(src), at(4, 14, &item("type `A` in `Base`")), "other_instantiation_apart");
    let src = "trait Base<T> { type A; }\ntrait Obj<'a, T>: Base<T, A = u8> + Base<u8> {}\nfn f(_: &dyn Obj<'static, u8>) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "lifetime_argument_not_substituted");
}

#[test]
fn review100_third_round() {
    // (each expected line, column and message is rustc 1.100's on the same source; None where rustc accepts it)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    let cap = "can't capture dynamic environment in a fn item (E0434)";
    // (E0434: a raw string's `\` is no escape; a sibling block's `let` is not in scope at the nested fn, an enclosing
    // block's is; a pattern's names are its bindings, not its fields or types)
    let src = "fn outer(x: u8) {\n    fn inner() {\n        let _ = format!(r\"{x}\\\");\n    }\n}\nfn main() { outer(1); }\n";
    assert_eq!(first(src), at(3, 28, cap), "raw_string_capture");
    let src = "fn outer() {\n    fn inner() { drop(0u8); }\n    { let drop = 1u8; let _ = drop; }\n    inner();\n}\nfn main() { outer(); }\n";
    assert_eq!(first(src), None, "sibling_block_let");
    let src = "fn outer() {\n    let x = 1u8;\n    {\n        let y = 2u8;\n        fn inner() -> u8 { y }\n        let _ = (x, inner());\n    }\n}\nfn main() { outer(); }\n";
    assert_eq!(first(src), at(5, 28, cap), "enclosing_block_let");
    let src = "fn outer(p: u8) {\n    let Point { x: a, y } = Point { x: 1, y: 2 };\n    let (m, mut n): (u8, u8) = (1, 2);\n    fn inner() -> u8 { a + y + m + n + p }\n    let _ = (a, y, m, n);\n}\nstruct Point { x: u8, y: u8 }\nfn main() { outer(1); }\n";
    assert_eq!(first(src), at(4, 24, cap), "pattern_bindings");
    // (E0191: a default that names an earlier parameter takes its argument)
    let item = |what: &str| format!("the value of the associated {what} must be specified (E0191)");
    let src = "trait Base<T, U = T> { type A; type B; }\ntrait Mid: Base<u8, A = u8> {}\ntrait Root: Base<u8, u8, B = u8> + Mid {}\nfn f(_: &dyn Root) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "default_of_an_earlier_parameter");
    let src = "trait Base<T, U = T> { type A; type B; }\ntrait Mid: Base<u8, A = u8> {}\ntrait Root: Base<u8, u8> + Mid {}\nfn f(_: &dyn Root) {}\nfn main() {}\n";
    assert_eq!(first(src), at(4, 14, &item("type `B` in `Base<u8>`")), "default_of_an_earlier_parameter_shown");
}

#[test]
fn review100_fourth_round() {
    // (each expected line, column and message is rustc 1.100's on the same source; None where rustc accepts it)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    let cap = "can't capture dynamic environment in a fn item (E0434)";
    // (E0434: an `if let`'s names are in its body only; a `let`'s start after its `;`, not in its initializer)
    let src = "fn outer() {\n    if let Some(drop) = Some(1u8) {\n        let _ = drop;\n    }\n    fn inner() { drop(0u8); }\n    inner();\n}\nfn main() { outer(); }\n";
    assert_eq!(first(src), None, "if_let_ends_with_its_body");
    let src = "fn outer() {\n    if let Some(y) = Some(1u8) {\n        fn inner() -> u8 { y }\n        let _ = (y, inner());\n    }\n}\nfn main() { outer(); }\n";
    assert_eq!(first(src), at(3, 28, cap), "if_let_in_its_body");
    let src = "fn outer() {\n    let drop = {\n        fn inner() { drop(0u8); }\n        inner();\n        1u8\n    };\n    let _ = drop;\n}\nfn main() { outer(); }\n";
    assert_eq!(first(src), None, "let_not_in_its_initializer");
    let src = "fn outer() {\n    let Some(z) = Some(1u8) else { return };\n    fn inner() -> u8 { z }\n    let _ = (z, inner());\n}\nfn main() { outer(); }\n";
    assert_eq!(first(src), at(3, 24, cap), "let_else_after_its_semicolon");
    // (E0191: an associated type's segment in a default is not a parameter)
    let src = "trait Id { type T; }\nimpl Id for u8 { type T = u8; }\ntrait Base<T, U = <u8 as Id>::T> { type A; type B; }\ntrait Mid: Base<u8, A = u8> {}\ntrait Root: Base<u8, <u8 as Id>::T, B = u8> + Mid {}\nfn f(_: &dyn Root) {}\nfn main() {}\n";
    assert_eq!(first(src), None, "associated_segment_in_a_default");
}

#[test]
fn e0434_with_renamed_heads() {
    // (each expected line, column and message is rustc's on the same source; None where rustc accepts it)
    // (two modules with a `P` each: flattening writes the outer fn's `&a::P` as `&a__P`, which its line as written does
    // not have. Two nested fns named `inner`: one is hoisted as `inner__h0`)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    let cap = "can't capture dynamic environment in a fn item (E0434)";
    let two = "mod a { pub struct P; }\nmod b { pub struct P; }\n";
    // (a `let .. else`'s bare capitalized name is a path: `None` binds nothing)
    let src = format!("{two}fn f(_: &a::P, o: Option<u8>) -> u8 {{\n    let None = o else {{ return 0 }};\n    fn g() -> Option<u8> {{ None }}\n    g().unwrap_or(1)\n}}\nfn main() {{ let _ = b::P; f(&a::P, None); }}\n");
    assert_eq!(first(&src), None, "let_else_path");
    let src = format!("{two}fn f(_: &a::P, o: Option<u8>) -> u8 {{\n    let Some(v) = o else {{ return 0 }};\n    fn g() -> u8 {{ v }}\n    g()\n}}\nfn main() {{ let _ = b::P; f(&a::P, None); }}\n");
    assert_eq!(first(&src), at(5, 20, cap), "let_else_binding");
    let src = format!("{two}fn f(_: &a::P) -> u8 {{\n    let Value = 1u8;\n    fn g() -> u8 {{ Value }}\n    g()\n}}\nfn main() {{ let _ = b::P; f(&a::P); }}\n");
    assert_eq!(first(&src), at(5, 20, cap), "uppercase_binding_with_renamed_head");
    // (a sibling block's `let` is not in scope at the nested fn)
    let src = format!("{two}fn f(_: &a::P) {{\n    {{ let drop = 1u8; let _ = drop; }}\n    fn inner() {{ drop(0u8); }}\n    inner();\n}}\nfn main() {{ let _ = b::P; f(&a::P); }}\n");
    assert_eq!(first(&src), None, "sibling_block_let_renamed_outer");
    let src = "fn f() {\n    { let drop = 1u8; let _ = drop; }\n    fn inner() { drop(0u8); }\n    inner();\n}\nfn g() {\n    fn inner() {}\n    inner();\n}\nfn main() { f(); g(); }\n";
    assert_eq!(first(src), None, "sibling_block_let_renamed_inner");
    let src = "fn f() {\n    let y = 1u8;\n    fn inner() -> u8 { y }\n    inner();\n}\nfn g() {\n    fn inner() {}\n    inner();\n}\nfn main() { f(); g(); }\n";
    assert_eq!(first(src), at(3, 24, cap), "enclosing_let_renamed_inner");
    let src = "fn outer(BadName: u8) {\n    fn inner() {\n        let before = BadName;\n        let (Some(BadName) | Some(BadName)) = None::<u8> else { return };\n    }\n}\nfn main() {}\n";
    assert_eq!(first(src), at(3, 22, cap), "capture_before_a_shadowing_or_pattern");
}

#[test]
fn naming_lint_distinguishes_let_else_bindings_from_value_paths() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let bad = "#![deny(non_snake_case)]\nfn main() {\n    let Some(BadName) = Some(1u8) else { return };\n    let _ = BadName;\n}\n";
    let diagnostics = s.check(bad);
    assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg == "variable `BadName` should have a snake case name"), "{diagnostics:?}");

    let paths = "#![deny(non_snake_case)]\nenum Flag { Off, On }\nuse Flag::Off as Idle;\nstruct Token;\nconst Limit: u8 = 7;\nfn main() {\n    let None = None::<u8> else { return };\n    let Idle = Flag::Off else { return };\n    let Token = Token;\n    let Limit = 7u8 else { return };\n}\n";
    let diagnostics = s.check(paths);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let local_path = "#![deny(non_snake_case)]\nfn main() {\n    const LocalName: u8 = 1;\n    let LocalName = 1u8 else { return };\n}\n";
    let diagnostics = s.check(local_path);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let sibling_fn = "#![deny(non_snake_case)]\nfn other() { const BadName: u8 = 0; }\nfn main() {\n    let BadName = 1u8;\n    let _ = BadName;\n}\n";
    let sibling_block = "#![deny(non_snake_case)]\nfn main() {\n    { const BadName: u8 = 0; let BadName = 0u8 else { return }; }\n    let BadName = 1u8;\n    let _ = BadName;\n}\n";
    for source in [sibling_fn, sibling_block] {
        let diagnostics = s.check(source);
        assert!(diagnostics.iter().any(|d| d.line == 4 && d.msg == "variable `BadName` should have a snake case name"), "{diagnostics:?}");
    }
}

#[test]
fn attributes_at_crate_level_and_misplaced() {
    // (as rustc 1.100 reports them: an attribute macro an item takes, written at the crate; an attribute on an item
    // of a kind it does not apply to, an error or, for those rustc only warns about, an error where the lint is denied)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.msg.clone()));
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    for a in ["derive(Debug)", "test", "test_case", "bench", "global_allocator"] {
        let name = a.split('(').next().unwrap();
        assert_eq!(first(&format!("#![{a}]\nfn main() {{}}\n")), at(1, &format!("`{name}` attribute cannot be used at crate level")), "{a}");
    }
    let cases: &[(&str, &str, Option<&str>)] = &[
        ("inline", "const FOO: u8 = 0;", Some("the `inline` attribute cannot be used on constants")),
        ("used", "fn foo() {}", Some("the `used` attribute cannot be used on functions")),
        ("used", "static FOO: u32 = 0;", None),
        ("target_feature(enable = \"sse2\")", "struct S;", Some("the `target_feature` attribute cannot be used on structs")),
        ("debugger_visualizer(natvis_file = \"a.natvis\")", "fn foo() {}", Some("the `debugger_visualizer` attribute cannot be used on functions")),
        ("repr(packed)", "enum E { A }", Some("the `repr(packed)` attribute cannot be used on enums")),
        ("repr(C)", "fn foo() {}", Some("the `repr(C)` attribute cannot be used on functions")),
        ("repr(C)", "enum E { A }", None),
        ("no_mangle", "const C: u8 = 0;", Some("const items should never be `#[no_mangle]`")),
        // (warnings only: not an error)
        ("cold", "struct S;", None),
        ("macro_use", "struct S;", None),
        ("no_mangle", "struct S;", None),
    ];
    for (a, item, want) in cases {
        assert_eq!(first(&format!("#[{a}]\n{item}\nfn main() {{}}\n")), want.and_then(|m| at(1, m)), "{a} {item}");
    }
    // (a comment between attributes does not hide the ones after it)
    assert_eq!(first("#[inline]\n// a comment\n#[target_feature(enable = \"sse2\")]\nconst FOO: u8 = 0;\nfn main() {}\n"), at(1, "the `inline` attribute cannot be used on constants"), "comment_between");
    assert_eq!(first("#[inline = \"\"]\nfn f() {}\nfn main() {}\n"), at(1, "valid forms for the attribute are `inline`, `inline(always)`, and `inline(never)`"), "inline_eq");
    assert_eq!(first("#![deny(unused_attributes)]\n#[macro_export]\n#[macro_use]\n// a comment\n#[path = \"foo\"]\nmacro_rules! foo {\n    () => {};\n}\nfn main() {}\n"), at(3, "the `macro_use` attribute cannot be used on macro defs"), "macro_def");
    assert_eq!(first("#[macro_use]\nmacro_rules! foo {\n    () => {};\n}\nfn main() {}\n"), None, "macro_def_not_denied");
    // (a warned one is an error where `unused_attributes` is denied)
    assert_eq!(first("#![deny(unused_attributes)]\n#[cold]\nstruct S;\nfn main() {}\n"), at(2, "the `cold` attribute cannot be used on structs"), "denied");
}

#[test]
fn global_allocator_inside_configured_attribute() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let valid = "#[cfg_attr(all(), allow(dead_code), global_allocator)]\nstatic A: std::alloc::System = std::alloc::System;\nfn main() {}\n";
    assert!(session.check(valid).is_empty());

    let invalid = "#[cfg_attr(all(), allow(dead_code), global_allocator)]\nstatic A:\n    u64 = 0;\nfn main() {}\n";
    let diagnostics = session.check(invalid);
    let first = &diagnostics[0];
    assert_eq!((first.line, first.col), (3, 5));
    assert_eq!(first.msg, "the trait bound `u64: GlobalAlloc` is not satisfied (E0277)");
}

#[test]
fn review106_attribute_scans() {
    // (each expected line and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    // (cfg: a candidate in a block comment or a string is not an attribute; `cfg!` takes a trailing comma)
    assert_eq!(check(2021, "/* #[cfg(not())] */\nfn main() {}\n"), None, "block_comment");
    assert_eq!(check(2021, "fn main() { let _ = \"#[cfg(not())]\"; let _ = r#\"#[cfg(not())]\"#; }\n"), None, "strings");
    assert_eq!(check(2021, "fn main() { let _ = cfg!(unix,); }\n"), None, "trailing_comma");
    assert_eq!(check(2021, "/* a */ #[cfg(not())]\nfn g() {}\nfn main() {}\n"), at(1, "malformed `cfg` attribute input"), "after_a_comment");
    // (a hashed raw string is a string literal)
    assert_eq!(check(2021, "#[deprecated(note = r#\"reason\"#)]\npub fn f() {}\nfn main() {}\n"), None, "raw_note");
    assert_eq!(check(2021, "#[cfg(feature = r#\"x\"#)]\nfn g() {}\nfn main() {}\n"), None, "raw_cfg_value");
    // (a lint's level is the last inner attribute that names it, not any `deny`)
    let f = "#[no_mangle]\npub fn f() {}\nfn main() { f(); }\n";
    assert_eq!(check(2021, &format!("#![deny(dead_code)]\n#![warn(unsafe_attr_outside_unsafe)]\n{f}")), None, "other_lint_denied");
    assert_eq!(check(2021, &format!("#![deny(unsafe_attr_outside_unsafe)]\n{f}")), at(2, "unsafe attribute used without unsafe"), "named_lint_denied");
    // (a comment that names the crate type does not make the crate a proc-macro one)
    assert_eq!(check(2021, "// crate_type = \"proc-macro\"\n#[proc_macro]\npub fn m(a: u8) -> u8 { a }\nfn main() {}\n"), at(2, "the `proc_macro` attribute is only usable with crates of the `proc-macro` crate type"), "comment_crate_type");
}

#[test]
fn review478_deprecated_safe_scans() {
    // (each expected line and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let call = "fn main() {\n    std::env::set_var(\"ZK\", \"1\");\n}\n";
    // (an attribute in a comment denies nothing)
    assert_eq!(check(2021, &format!("/* #![deny(deprecated_safe_2024)] */\n// #![forbid(rust_2024_compatibility)]\n{call}")), None, "comments");
    // (warn under `deny(warnings)` is denied; warn alone is not)
    let msg = "call to deprecated safe function `set_var` is unsafe and requires unsafe block";
    assert_eq!(check(2021, &format!("#![deny(warnings)]\n#![warn(deprecated_safe_2024)]\n{call}")).map(|d| d.1), Some(msg.to_string()), "warn_denied");
    assert_eq!(check(2021, &format!("#![warn(deprecated_safe_2024)]\n{call}")), None, "warn");
}

#[test]
fn review106_second_round() {
    // (each expected line and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    let crate_type = "the `proc_macro` attribute is only usable with crates of the `proc-macro` crate type";
    // (a value is compared as text: a raw string is the same string)
    let src = "#![windows_subsystem = r\"console\"]\n#[link(name = \"m\", kind = r\"static\")]\nextern \"C\" {}\nfn main() {}\n";
    assert_eq!(check(2021, src), None, "raw_values");
    assert_eq!(check(2021, "#![windows_subsystem = \"con\\x73ole\"]\nfn main() {}\n"), None, "escaped_value");
    assert_eq!(check(2021, "#![windows_subsystem = r\"gui\"]\nfn main() {}\n"), at(1, "malformed `windows_subsystem` attribute input"), "raw_unknown_value");
    // (an inner attribute may span lines; one in a block comment is no attribute)
    let src = "#![crate_type =\n    \"proc-macro\"]\nextern crate proc_macro;\n#[proc_macro]\npub fn m(a: proc_macro::TokenStream) -> proc_macro::TokenStream { a }\n";
    assert!(check(2021, src).is_none_or(|(_, m)| m != crate_type), "multiline_crate_type");
    let src = "#[proc_macro]\npub fn m(a: u8) -> u8 { a }\nfn main() {}\n\n/*\n#![crate_type = \"proc-macro\"]\n*/\n";
    assert_eq!(check(2021, src), at(1, crate_type), "block_comment_crate_type");
    // (an escaped backslash ends no string: the entries after it are split)
    assert_eq!(check(2021, "#[deprecated(note = \"\\\\\", since = \"1.0\",)]\npub fn f() {}\nfn main() {}\n"), None, "escaped_backslash");
    // (comments in a cfg predicate are whitespace)
    assert_eq!(check(2021, "#[cfg(all(/* note */))]\nfn f() {}\nfn main() {}\n"), None, "comment_in_predicate");
    assert_eq!(check(2021, "#[cfg(not(/* a */ unix, windows))]\nfn f() {}\nfn main() {}\n"), at(1, "malformed `cfg` attribute input"), "comment_and_two_patterns");
    // (a macro's pattern is tokens, checked only when expanded)
    assert_eq!(check(2021, "macro_rules! eat { (cfg!(not())) => {}; }\nfn main() {}\n"), None, "macro_pattern");
    assert_eq!(check(2021, "macro_rules! eat { () => {}; }\nfn main() { let _ = cfg!(not()); }\n"), at(2, "malformed `cfg` macro input"), "after_a_macro");
    // (an item's `allow` among other lints lowers the level again)
    let src = "#![deny(unsafe_attr_outside_unsafe)]\n\n#[allow(dead_code, unsafe_attr_outside_unsafe)]\n#[no_mangle]\npub fn f() {}\n\nfn main() { f(); }\n";
    assert_eq!(check(2021, src), None, "allow_in_a_list");
}

#[test]
fn private_paths() {
    // (E0603: each expected line, column and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |l: usize, c: usize, m: &str| Some((l, c, format!("{m} (E0603)")));
    let m = "mod a {\n    fn f() {}\n    mod b { pub fn g() {} }\n    struct U;\n    struct T(u8);\n    struct S { x: u8 }\n    const C: u8 = 1;\n    type Al = u8;\n    enum E { V }\n    pub(super) fn sup() {}\n    pub mod c { pub(super) fn cs() {} pub(in crate::a) fn ci() {} }\n}\nfn main() {\n";
    let main = |line: &str| format!("{m}{line}\n}}\n");
    for (line, col, msg) in [
        ("    a::f();", 8, "function `f` is private"),
        ("    a::b::g();", 8, "module `b` is private"),
        ("    let _ = a::U;", 16, "unit struct `U` is private"),
        ("    let _ = &a::U;", 17, "unit struct `U` is private"),
        ("    let _: a::U;", 15, "struct `U` is private"),
        ("    let _ = a::T(1);", 16, "tuple struct constructor `T` is private"),
        ("    let _ = a::S { x: 1 };", 16, "struct `S` is private"),
        ("    let _ = a::C;", 16, "constant `C` is private"),
        ("    let _: a::Al = 1;", 15, "type alias `Al` is private"),
        ("    let _ = a::E::V;", 16, "enum `E` is private"),
        ("    a::c::cs();", 11, "function `cs` is private"),
        ("    a::c::ci();", 11, "function `ci` is private"),
        ("    struct Z { u: u8 } let _ = Z { u: { let _ = a::U; 1 } };", 52, "unit struct `U` is private"),
    ] {
        assert_eq!(check(2021, &main(line)), at(14, col, msg), "{line}");
    }
    assert_eq!(check(2021, &main("    a::sup();")), None, "pub_super_from_the_parent");
    // (an import: what rustc calls a struct of any kind there; 2015 and later read `use a::f` from the crate root here)
    for ed in [2015, 2021] {
        assert_eq!(check(ed, "mod a { struct U; }\nuse a::U;\nfn main() {}\n"), at(2, 8, "struct `U` is private"), "use_{ed}");
    }
    // (a child module sees its parent's private items; a re-export, a glob, a macro's item and a module of a fn body are
    // not followed)
    let src = "mod a {\n    fn f() {}\n    pub mod b { pub fn g() { super::f(); crate::a::f(); } }\n    mod c { pub fn j() {} }\n    pub use self::c::j;\n    macro_rules! mk { () => { pub fn made() {} } }\n    mk!();\n    pub struct S;\n    impl S { pub fn new() -> S { S } }\n}\nuse a::*;\nfn main() {\n    a::j();\n    a::made();\n    let _ = a::S::new();\n    mod a2 { pub fn z() {} }\n    a2::z();\n}\n";
    for ed in [2015, 2021] {
        assert_eq!(check(ed, src), None, "visible_{ed}");
    }
    // (a syntax error first, as rustc)
    let src = "mod foo { mod bar { struct B; } }\nstruct Foo {\n    a: foo:A,\n    b: foo::bar::B,\n}\nfn main() {}\n";
    assert!(check(2021, src).is_some_and(|(l, _, m)| l == 3 && !m.contains("E0603")), "syntax_error_first");
}

#[test]
fn restricted_visibility_requires_an_ancestor_module() {
    let check = |edition: u16, source: &str| {
        Session::new(Options { jobs: 1, edition, ..Options::default() }).check(source)
    };
    for (edition, source, line, message) in [
        (2021, "mod sibling {}\nmod m { pub(in crate::sibling) struct S; }\nfn main() {}", 2, "ancestor modules (E0742)"),
        (2021, "mod m { pub(in m) struct S; }\nfn main() {}", 1, "relative paths are not supported in visibilities"),
        (2021, "mod m { pub(in ::core) struct S; }\nfn main() {}", 1, "ancestor modules (E0742)"),
        (2015, "enum E {}\npub(in E) struct S;\nfn main() {}", 2, "expected module, found enum `::E` (E0577)"),
        (2015, "pub /* comment */ ( in /* another */ missing ) mod m {}\nfn main() {}", 1, "cannot find module or crate `missing`"),
    ] {
        let diagnostics = check(edition, source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{diagnostics:?}");
    }
    for (edition, source) in [
        (2015, "mod m { mod n { pub(in m) struct S; } }\nfn main() {}"),
        (2021, "mod m { mod n { pub(in crate::m) struct S; pub(in super) struct T; } }\nfn main() {}"),
        (2021, "#[cfg(any())] pub(in unknown) struct S;\nfn main() {}"),
    ] {
        let diagnostics = check(edition, source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn review106_third_round() {
    // (each expected line and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    // (a comment in an attribute's input is whitespace)
    assert_eq!(check(2021, "#![windows_subsystem = /* reason */ \"console\"]\nfn main() {}\n"), None, "comment_in_inner_input");
    assert_eq!(check(2021, "#[deprecated(note = /* why */ \"old\")]\npub fn f() {}\nfn main() {}\n"), None, "comment_in_item_input");
    // (a Unicode escape's digits may have `_` between them)
    assert_eq!(check(2021, "#![windows_subsystem = \"\\u{6_3}onsole\"]\nfn main() {}\n"), None, "unicode_escape_underscore");
    // (`macro_rules !` with a space; one in a comment defines nothing)
    // (zustc reads no `macro_rules !` with a space yet: only no cfg error is asked of it)
    assert!(check(2021, "macro_rules ! eat { (cfg!(not())) => {}; }\nfn main() {}\n").is_none_or(|(_, m)| !m.contains("cfg")), "spaced_macro_rules");
    assert_eq!(check(2021, "// macro_rules! x {\nfn main() { let _ = cfg!(not()); }\n"), at(2, "malformed `cfg` macro input"), "macro_rules_in_a_comment");
    // (what a false `cfg` takes away is not read: an item, a statement or a block of one, an attribute after one)
    for src in [
        "#[cfg(any())]\nfn f() { let _ = cfg!(not()); }\nfn main() {}\n",
        "#[cfg(any())]\n#[cfg(not())]\nfn f() {}\nfn main() {}\n",
        "#[cfg(any())]\nmod m {\n    #[cfg(not())]\n    fn f() {}\n}\nfn main() {}\n",
        "fn main() {\n    #[cfg(any())]\n    let _ = cfg!(not());\n    #[cfg(any())]\n    {\n        let _ = cfg!(not());\n    }\n}\n",
    ] {
        assert_eq!(check(2021, src), None, "{src}");
    }
    assert_eq!(check(2021, "#[cfg(not())]\n#[cfg(any())]\nfn f() {}\nfn main() {}\n"), at(1, "malformed `cfg` attribute input"), "malformed_first");
    assert_eq!(check(2021, "#[cfg(all())]\n#[cfg(not())]\nfn f() {}\nfn main() {}\n"), at(2, "malformed `cfg` attribute input"), "after_a_true_cfg");
    assert_eq!(check(2021, "fn main() { let _ = cfg!(not()); }\n"), at(1, "malformed `cfg` macro input"), "kept_macro");
    // (a char escape the text ends in: no crash)
    let _ = check(2021, "fn main() { let _ = cfg!(x '\\");
    let _ = check(2021, "#[cfg(a = '\\");
}

#[test]
fn attributes_on_variants_params_and_prototypes() {
    // (each expected line and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    let params = "allow, cfg, cfg_attr, deny, expect, forbid, and warn are the only allowed built-in attributes in function parameters";
    for (src, line, msg) in [
        ("enum Foo {\n    #[inline]\n    Variant,\n}\nfn main() {}\n", 2, "the `inline` attribute cannot be used on enum variants"),
        ("enum Foo {\n    #[repr(u8)]\n    Variant,\n}\nfn main() {}\n", 2, "the `repr(u8)` attribute cannot be used on enum variants"),
        ("fn f(#[inline] p: u32) {}\nfn main() {}\n", 1, params),
        ("fn f(#[r#inline] p: u32) {}\nfn main() {}\n", 1, params),
        ("enum Foo {\n    #[r#repr(u8)]\n    Variant,\n}\nfn main() {}\n", 2, "the `repr(u8)` attribute cannot be used on enum variants"),
        ("enum Foo {\n    # /* lint */ [r#repr(u8)]\n    Variant,\n}\nfn main() {}\n", 2, "the `repr(u8)` attribute cannot be used on enum variants"),
        ("fn f(#[allow(unused)] a: u8, #[doc = \"x\"] b: u8) {}\nfn main() {}\n", 1, params),
        ("struct S;\nimpl S {\n    fn g(&self, #[inline] a: u8) {}\n}\nfn main() {}\n", 3, params),
        ("#[link_ordinal(123)]\nstruct Foo {}\nfn main() {}\n", 1, "the `link_ordinal` attribute cannot be used on structs"),
        ("#[repr(i128)]\nstruct Foo;\nfn main() {}\n", 1, "the `repr(i128)` attribute cannot be used on structs"),
        ("#[repr(C, u8)]\nstruct S;\nfn main() {}\n", 1, "the `repr(u8)` attribute cannot be used on structs"),
        ("#![deny(unused_attributes)]\ntrait Trait {\n    #[inline]\n    fn foo();\n}\nfn main() {}\n", 3, "the `inline` attribute cannot be used on required trait methods"),
    ] {
        assert_eq!(check(src), at(line, msg), "{src}");
    }
    // (accepted, or only warned of: a lint attribute or `cfg` on a parameter, `non_exhaustive` / `cold` on a variant,
    // `inline` on a required trait method where `unused_attributes` only warns, an enum's integer repr)
    for src in [
        "fn f(#[allow(unused)] a: u8, #[cfg(all())] b: u8) {}\nfn main() {}\n",
        "enum E {\n    #[cold]\n    A,\n    #[non_exhaustive]\n    B,\n}\nfn main() {}\n",
        "trait T {\n    #[inline]\n    fn f();\n}\nfn main() {}\n",
        "#[repr(u8)]\nenum E { A }\nfn main() {}\n",
        "fn f<F: Fn(u8) -> u8>(#[allow(unused)] g: F) {}\nfn main() {}\n",
    ] {
        assert_eq!(check(src), None, "{src}");
    }
}

#[test]
fn unknown_attributes_anywhere() {
    // (each expected line is rustc 1.100's "cannot find attribute" on the same source; None where rustc accepts it)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, n: &str| Some((l, format!("cannot find attribute `{n}` in this scope")));
    for (src, line) in [
        ("#[foobar] macro_rules! m { () => {} }\nfn main() {}\n", 1),
        ("#[foobar] mod m { pub fn f() {} }\nfn main() {}\n", 1),
        ("enum E {\n    #[foobar] A,\n}\nfn main() {}\n", 2),
        ("struct S {\n    #[foobar] x: u8,\n}\nfn main() {}\n", 2),
        ("fn main() {\n    #[foobar] let x = 1;\n}\n", 2),
        ("fn f(#[foobar] x: u8) {}\nfn main() {}\n", 1),
        ("extern \"C\" {\n    #[foobar] fn g();\n}\nfn main() {}\n", 2),
    ] {
        assert_eq!(check(src), at(line, "foobar"), "{src}");
    }
    // (`diagnostic` is a namespace, not an attribute)
    assert_eq!(check("#[diagnostic]\npub struct Bar;\nfn main() {}\n"), at(1, "diagnostic"), "bare_diagnostic");
    // (accepted: a macro's input or body, a tool's path, a derive's helper, a comment, a namespaced one)
    for src in [
        "macro_rules! m { ($i:item) => { $i } }\nm!(#[foobar] fn f() {});\nfn main() {}\n",
        "macro_rules! m { () => { #[foobar] fn f() {} } }\nfn main() {}\n",
        "#[rustfmt::skip]\nfn main() {}\n",
        "#[derive(Default)]\nenum E {\n    #[default]\n    A,\n}\nfn main() {}\n",
        "// #[foobar]\nfn main() { let _ = \"#[foobar]\"; }\n",
        "#[diagnostic::on_unimplemented(message = \"m\")]\ntrait T {}\nfn main() {}\n",
    ] {
        assert_eq!(check(src), None, "{src}");
    }
}

#[test]
fn unresolved_imports() {
    // (each expected line, column and message is rustc 1.100's on the same source, in both editions unless one is
    // given; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    for edition in [2015, 2021] {
        // (a name the module does not define; on through a struct, a fn, a type alias's glob)
        assert_eq!(check(edition, "mod m {}\nuse m::nothing as _;\nfn main() {}\n"), at(2, "unresolved import `m::nothing` (E0432)"), "missing");
        assert_eq!(check(edition, "mod m { pub struct S; impl S { pub const C: u8 = 1; } }\nuse m::S::C;\nfn main() {}\n"), at(2, "unresolved import `m::S` (E0432)"), "through_struct");
        assert_eq!(check(edition, "mod a { pub fn f() {} }\nfn main() { use a::f::g; }\n"), at(2, "unresolved import `a::f` (E0432)"), "through_fn");
        assert_eq!(check(edition, "mod m { pub type A = u8; }\nuse m::A::*;\nfn main() {}\n"), at(2, "unresolved import `m::A` (E0432)"), "glob_of_alias");
        assert_eq!(check(edition, "mod foo { pub fn f() {} }\nuse foo::f::{self};\nfn main() {}\n"), at(2, "unresolved import `foo::f` (E0432)"), "self_of_fn");
        // (what else could define the name there: an `extern` block, a glob, a macro, an import; an enum's variant, a
        // module of the same name as a fn)
        for src in [
            "mod m { extern \"C\" { pub fn abs(x: i32) -> i32; } }\nuse m::abs;\nfn main() {}\n",
            "mod m { pub use std::fmt::*; }\nuse m::Debug;\nfn main() {}\n",
            "mod m { macro_rules! mk { () => { pub fn g() {} } } mk!(); }\nuse m::g;\nfn main() {}\n",
            "mod m { pub enum E { A } }\nuse m::E::A;\nfn main() { let _ = A; }\n",
            "mod m { pub use std::fmt as f; }\nuse m::f::Debug;\nfn main() {}\n",
            "mod m { pub mod n { pub fn f() {} } pub fn n() {} }\nuse m::n::f;\nfn main() { f() }\n",
            "mod a { pub mod b {} }\nuse a::b::{self as c};\nfn main() {}\n",
        ] {
            assert_eq!(check(edition, src), None, "{edition} {src}");
        }
    }
    // (an `extern crate` binds its name in the module: `use crate::m::alloc::..` is no unresolved import there)
    assert_eq!(check(2021, "mod m { pub extern crate alloc; }\nuse crate::m::alloc::vec::Vec;\nfn main() { let _: Vec<u8> = Vec::new(); }\n"), None, "extern_crate_in_module");
    // (E0433: `super` and `self` past the start of a path)
    let src = "pub mod x {\n    pub use crate::x::super::{self as c1};\n    pub fn foo() {}\n}\nfn main() {}\n";
    assert_eq!(check(2015, src), at(2, "`super` in paths can only be used in start position (E0433)"), "super_in_middle");
    let src = "pub mod x {\n    pub fn foo() {}\n}\nfn main() {\n    crate::x::self::foo();\n}\n";
    assert_eq!(check(2021, src), at(5, "`self` in paths can only be used in start position or last position (E0433)"), "self_in_middle");
    // (2015: a path from the crate root, whose `main` is a fn)
    assert_eq!(check(2015, "use main::bar;\nfn main() {}\n"), at(1, "unresolved import `main` (E0432)"), "from_root_2015");
}

#[test]
fn patterns_cannot_bind_over_constants_or_constructors() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (source, line, message) in [
        ("struct wrapped(u8);\nfn main() {\n    let wrapped = 1;\n}", 3, "let bindings cannot shadow tuple structs"),
        ("struct wrapped(u8);\nfn main() {\n    let (wrapped, _) = (1, 2);\n}", 3, "let bindings cannot shadow tuple structs"),
        ("const C: u8 = 2;\nfn main() {\n    match 1u8 {\n        mut C => (),\n        _ => (),\n    }\n}", 4, "match bindings cannot shadow constants"),
        ("fn main() {\n    match Some(1) {\n        None @ _ => (),\n    }\n}", 3, "match bindings cannot shadow unit variants"),
        ("static value: u8 = 1;\nfn f(value: u8) {}\nfn main() {}", 2, "function parameters cannot shadow statics"),
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains(message)), "{diagnostics:?}");
    }
    let diagnostics = check("struct record { field: u8 }\nconst C: u8 = 1;\nfn main() { let record = 1; match record { C => (), _ => () } }");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let diagnostics = check("fn main() { let mut PhantomData = 1; }");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn qualified_const_patterns_require_resolved_paths() {
    let src = "mod known { pub mod nested { pub const KEY: i32 = 7; } }\n\
               fn main() { let _ = match 7 { crate::missing::nested::KEY => true, _ => false }; }";
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(src);
    assert_eq!(errors.first().map(|error| error.line), Some(2), "{errors:?}");
}

#[test]
fn competing_cow_conversions_leave_the_borrowed_type_open() {
    let source = r#"
use std::borrow::Cow;

struct Input;
impl From<Input> for Cow<'static, str> {
    fn from(_: Input) -> Self { Cow::Borrowed("text") }
}
impl From<Input> for Cow<'static, [u8]> {
    fn from(_: Input) -> Self { Cow::Borrowed(&[1]) }
}

fn convert<'a, I, B: ToOwned + ?Sized + 'a>(input: I) -> Cow<'a, B>
where I: Into<Cow<'a, B>>,
{
    input.into()
}

fn main() { let _ = convert(Input); }
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("cannot infer type parameter `B`")), "{diagnostics:?}");
}

#[test]
fn field_privacy() {
    // (E0451 / E0616: a field a module may not see, in a struct literal or pattern, a `..base`, an access; each
    // expected line, column and message is rustc 1.100's on the same source, in both editions; None where rustc
    // accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    for edition in [2015, 2021] {
        let src = "mod a { pub struct Foo { x: isize } }\nfn main() {\n    let _ = a::Foo { x: 1 };\n}\n";
        assert_eq!(check(edition, src), at(3, 22, "field `x` of struct `Foo` is private (E0451)"), "literal");
        let src = "mod a { pub struct Foo { x: isize } pub fn make() -> Foo { Foo { x: 3 } } }\nuse a::Foo;\nfn main() {\n    match a::make() {\n        Foo { x: _ } => {}\n    }\n}\n";
        assert_eq!(check(edition, src), at(5, 15, "field `x` of struct `Foo` is private (E0451)"), "pattern");
        let src = "mod a { pub struct S { pub a: u8, b: u8 } pub fn mk() -> S { S { a: 1, b: 2 } } }\nfn main() {\n    let s = a::mk();\n    let _ = a::S { a: 3, ..s };\n}\n";
        assert_eq!(check(edition, src), at(4, 28, "field `b` of struct `S` is private (E0451)"), "base");
        let src = "mod m { pub struct S { pub v: bool, a: u8 } }\nfn main() {\n    let _ = m::S { v: true };\n}\n";
        assert_eq!(check(edition, src), at(3, 13, "cannot construct `S` with struct literal syntax due to private fields"), "left_out");
        let src = "mod a {\n    pub struct Foo { x: u32 }\n    impl Foo { pub fn new() -> Foo { Foo { x: 0 } } }\n}\nfn main() {\n    let f = a::Foo::new();\n    let _ = f.x;\n}\n";
        assert_eq!(check(edition, src), at(7, 15, "field `x` of struct `Foo` is private (E0616)"), "access");
        let src = r#"mod owner {
    pub struct State {
        payload: String,
    }

    impl State {
        pub fn new() -> State {
            State { payload: String::from("private") }
        }
    }
}

fn main() {
    let state = owner::State::new();
    let capture = move || -> String { state.payload };
    drop(capture());
}
"#;
        assert_eq!(check(edition, src), at(15, 45, "field `payload` of struct `State` is private (E0616)"), "closure capture");
        let src = "mod a {\n    pub struct Wrapper(u32);\n    pub fn make() -> Wrapper { Wrapper(2) }\n    impl std::ops::Deref for Wrapper { type Target = u32; fn deref(&self) -> &u32 { &self.0 } }\n}\nfn main() {\n    let f = a::make();\n    let _ = f.0;\n}\n";
        assert_eq!(check(edition, src), at(8, 15, "field `0` of struct `Wrapper` is private (E0616)"), "tuple access");
        let src = "mod m { pub union U { pub a: u8, c: u8 } }\nfn main() {\n    let _ = m::U { c: 0 };\n}\n";
        assert_eq!(check(edition, src), at(3, 20, "field `c` of union `U` is private (E0451)"), "union");
        // (the type check's error first: rustc's privacy pass does not run after it)
        let src = "mod foo { pub struct Foo { x: u32 } impl Foo { fn method(&self) {} } }\nfn main() {\n    let f = foo::Foo { x: 0 };\n    f.method;\n}\n";
        assert_eq!(check(edition, src).map(|x| x.0), Some(4), "type_error_first");
        // (in the module, `pub(super)` from the parent, a child module, `pub` and `pub(crate)`)
        for src in [
            "mod a { pub struct Foo { x: u8 } pub fn f() -> u8 { let s = Foo { x: 1 }; s.x } }\nfn main() { let _ = a::f(); }\n",
            "mod a { pub mod b { pub struct S { pub(super) x: u8 } } pub fn f() -> u8 { let s = b::S { x: 1 }; s.x } }\nfn main() { let _ = a::f(); }\n",
            "mod a { pub struct S { x: u8 } pub mod c { pub fn g(s: &super::S) -> u8 { s.x } } pub fn mk() -> S { S { x: 1 } } }\nfn main() { let _ = a::c::g(&a::mk()); }\n",
            "mod a { pub struct S { pub x: u8, pub(crate) y: u8 } }\nfn main() { let s = a::S { x: 1, y: 2 }; let _ = s.x + s.y; }\n",
        ] {
            assert_eq!(check(edition, src), None, "{edition} {src}");
        }
    }
}

#[test]
fn method_privacy() {
    // (E0624: a fn or const of an inherent impl, not `pub`, used outside the module of the impl; each expected line,
    // column and message is rustc 1.100's on the same source, in both editions; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    for edition in [2015, 2021] {
        let src = "mod a { pub struct S; impl S { fn new() -> S { S } } }\nfn main() {\n    let _ = a::S::new();\n}\n";
        assert_eq!(check(edition, src), at(3, 19, "associated function `new` is private (E0624)"), "path");
        let src = "mod a { pub struct Foo; impl Foo { fn f(&self) {} } }\nfn main() {\n    let x = a::Foo;\n    x.f();\n}\n";
        assert_eq!(check(edition, src), at(4, 7, "method `f` is private (E0624)"), "method");
        let src = "mod a { pub struct Foo; impl Foo { const ID: i32 = 1; } }\nfn main() {\n    let _ = a::Foo::ID;\n}\n";
        assert_eq!(check(edition, src), at(3, 21, "associated constant `ID` is private (E0624)"), "const");
        // (the impl's module, not the type's)
        let src = "mod a { pub struct S; }\nmod b { impl crate::a::S { fn g(&self) {} } }\nfn main() {\n    a::S.g();\n}\n";
        assert_eq!(check(edition, src), at(4, 10, "method `g` is private (E0624)"), "impl_elsewhere");
        // (in the impl's module, `pub(crate)`, a child module, a trait's fn of the name, an impl in a fn of the root)
        for src in [
            "mod a { pub struct S; impl S { fn new() -> S { S } pub fn make() -> S { S::new() } } }\nfn main() { let _ = a::S::make(); }\n",
            "mod a { pub struct S; impl S { pub(crate) fn new() -> S { S } } }\nfn main() { let _ = a::S::new(); }\n",
            "mod a { pub struct S; impl S { fn f(&self) {} } pub mod c { pub fn g() { super::S.f(); } } }\nfn main() { a::c::g(); }\n",
            "mod a { pub struct S; impl S { fn f(&self) {} } pub trait T { fn f(&self); } impl T for S { fn f(&self) {} } }\nuse a::T;\nfn main() { a::S.f(); }\n",
            "mod a { pub struct Foo; }\nfn f() { impl a::Foo { fn bar(&self) {} } }\nfn main() { a::Foo.bar(); f(); }\n",
        ] {
            assert_eq!(check(edition, src), None, "{edition} {src}");
        }
    }
}

#[test]
fn import_privacy_and_reexports() {
    // (E0603 through a private import; E0364 / E0365: a re-export wider than what it names. Each expected line,
    // column and message is rustc 1.100's on the same source, in both editions; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    for edition in [2015, 2021] {
        let src = "mod public { pub struct Hi; }\nmod testing { use super::public::Hi; }\nuse testing::Hi;\nfn main() {}\n";
        assert_eq!(check(edition, src), at(3, 14, "struct import `Hi` is private (E0603)"), "use");
        let src = "mod a { pub struct S; }\nmod b { use crate::a::S; }\nfn main() {\n    let _ = b::S;\n}\n";
        assert_eq!(check(edition, src), at(4, 16, "unit struct import `S` is private (E0603)"), "value");
        let src = "fn f() {}\nmod m { pub use crate::f; }\nfn main() {}\n";
        assert_eq!(check(edition, src), at(2, 17, "`f` is only public within the crate, and cannot be re-exported outside (E0364)"), "crate_item");
        let src = "mod a { fn foo() {} pub mod b { pub use super::foo; } }\nfn main() {}\n";
        assert_eq!(check(edition, src), at(1, 41, "`foo` is private, and cannot be re-exported (E0364)"), "private_item");
        let src = "mod a { mod inner {} pub mod b { pub use super::inner; } }\nfn main() {}\n";
        assert_eq!(check(edition, src), at(1, 42, "`inner` is private, and cannot be re-exported (E0365)"), "module");
        // (a `pub` item, a `pub(crate)` or `pub(super)` re-export as narrow as the item, a `pub use` re-exported, a
        // private import used in its module)
        for src in [
            "pub fn f() {}\nmod m { pub use crate::f; }\nfn main() {}\n",
            "fn f() {}\nmod m { pub(crate) use crate::f; }\nfn main() {}\n",
            "mod a { fn foo() {} pub mod b { pub(super) use super::foo; } }\nfn main() {}\n",
            "mod a { pub struct S; }\nmod b { pub use crate::a::S; }\nuse b::S;\nfn main() { let _ = S; }\n",
            "mod a { pub struct S; }\nmod b { use crate::a::S; pub fn f() -> S { S } }\nfn main() { let _ = b::f(); }\n",
        ] {
            assert_eq!(check(edition, src), None, "{edition} {src}");
        }
    }
}

#[test]
fn import_cycles() {
    // (E0432: an import that names only itself through other imports, a glob of a module into itself; each expected
    // line, column and message is rustc 1.100's on the same source, in both editions; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    for edition in [2015, 2021] {
        assert_eq!(check(edition, "mod y {\n    pub use crate::y::x;\n}\nfn main() {}\n"), at(2, 13, "unresolved import `crate::y::x` (E0432)"), "self");
        let src = "mod a { pub use crate::b::foo; }\nmod b { pub use crate::a::foo; }\nfn main() {}\n";
        assert_eq!(check(edition, src), at(1, 17, "unresolved import `crate::b::foo` (E0432)"), "two");
        let src = "mod a { use crate::b::foo; }\nmod b { use crate::a::foo; }\nfn main() {}\n";
        assert_eq!(check(edition, src), at(1, 13, "unresolved import `crate::b::foo` (E0432)"), "private");
        assert_eq!(check(edition, "use self::*;\nfn main() {}\n"), at(1, 5, "unresolved import `self::*` (E0432)"), "glob_self");
        // (a cycle of globs, an import of an item, one through another crate's)
        for src in [
            "mod a { pub use crate::b::*; pub fn f() {} }\nmod b { pub use crate::a::*; }\nfn main() { b::f(); }\n",
            "mod a { pub use crate::b::x; }\nmod b { pub fn x() {} }\nfn main() { a::x(); }\n",
            "mod a { pub use std::fmt::Debug; }\nmod b { pub use crate::a::Debug; }\nfn main() {}\n",
        ] {
            assert_eq!(check(edition, src), None, "{edition} {src}");
        }
    }
    let src = "use ops::{self as std};\nuse std::collections::{self as ops};\nfn main() {}\n";
    assert_eq!(check(2021, src), at(1, 5, "unresolved import `ops` (E0432)"));
    assert_eq!(check(2021, "use std::path as std;\nfn main() {}\n"), None);
}

#[test]
fn tuple_constructors_and_leading_super() {
    // (a tuple struct with a field a module may not see: its constructor is as private as that field; more leading
    // `super`s than the module has parents. Each expected line, column and message is rustc 1.100's on the same source,
    // in both editions; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    for edition in [2015, 2021] {
        let src = "mod a { pub struct S(u8); }\nfn main() {\n    let _ = a::S(1);\n}\n";
        assert_eq!(check(edition, src), at(3, 16, "tuple struct constructor `S` is private (E0603)"), "path");
        let src = "mod a { pub struct S(pub u8, u8); }\nuse a::S;\nfn main() {\n    let _ = S(1, 2);\n}\n";
        assert_eq!(check(edition, src), at(4, 13, "cannot initialize a tuple struct which contains private fields (E0423)"), "call");
        let src = "mod a { pub struct S(u8); }\nuse a::S;\nfn f(s: S) { let S(_) = s; }\nfn main() {}\n";
        assert_eq!(check(edition, src), at(3, 18, "cannot match against a tuple struct which contains private fields (E0532)"), "pattern");
        let src = "mod outer {\n    mod inner {\n        struct Example(super::super::super::Impl);\n    }\n}\nstruct Impl;\nfn main() {}\n";
        assert_eq!(check(edition, src), at(3, 38, "too many leading `super` keywords within `crate::outer::inner` (E0433)"), "super");
        // (a `pub` field, the constructor in its module, the struct as a type, `super` within the crate)
        for src in [
            "mod a { pub struct S(pub u8); }\nuse a::S;\nfn main() {\n    let _ = S(1);\n}\n",
            "mod a { pub struct S(u8); pub fn f() -> S { S(1) } }\nfn main() { let _ = a::f(); }\n",
            "mod a { pub struct S(u8); pub fn f() -> S { S(1) } }\nfn g(_: a::S) {}\nfn main() { g(a::f()); }\n",
            "mod a { pub fn f() {} mod b { fn g() { super::f(); } } }\nfn main() {}\n",
        ] {
            assert_eq!(check(edition, src), None, "{edition} {src}");
        }
    }
}

#[test]
fn generic_parameters_from_outer_item() {
    // (E0401: an item in a fn body that names a generic parameter or `Self` of an item around it; each expected line,
    // column and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    let src = "fn foo<U>(v: Vec<U>) -> U {\n    fn bar(w: Vec<U>) -> u8 { 0 }\n    v.into_iter().next().unwrap()\n}\nfn main() {}\n";
    assert_eq!(check(src), at(2, 19, "can't use generic parameters from outer item (E0401)"), "type");
    let src = "fn foo<const X: u32>() {\n    fn bar() -> u32 {\n        X\n    }\n}\nfn main() {}\n";
    assert_eq!(check(src), at(3, 9, "can't use generic parameters from outer item (E0401)"), "const");
    let src = "struct S;\nimpl S {\n    fn f() {\n        fn g(_: Self) {}\n    }\n}\nfn main() {}\n";
    assert_eq!(check(src), at(4, 17, "can't use `Self` from outer item (E0401)"), "self_type");
    let src = "struct S0<T>(T);\nimpl<T> S0<T> {\n    fn foo() {\n        fn bar() -> S0<i32> {\n            Self(0)\n        }\n    }\n}\nfn main() {}\n";
    assert_eq!(check(src), at(5, 13, "can't reference `Self` constructor from outer item (E0401)"), "self_ctor");
    // (the item's own parameter of the name, a non-generic impl's constructor (a warning), lifetimes, an impl of a
    // local struct)
    for src in [
        "fn foo<T>(x: T) {\n    fn bar<T>(y: T) {}\n}\nfn main() {}\n",
        "struct S0(usize);\nimpl S0 {\n    fn foo() {\n        fn bar() -> S0 { Self(0) }\n    }\n}\nfn main() {}\n",
        "fn f<'a>(x: &'a str) -> usize {\n    fn g<'b>(y: &'b str) -> usize { y.len() }\n    g(x)\n}\nfn main() {}\n",
        "fn f<T>() {\n    struct L;\n    impl L { fn new() -> Self { L } }\n}\nfn main() {}\n",
    ] {
        assert_eq!(check(src), None, "{src}");
    }
}

#[test]
fn glob_ambiguity() {
    // (E0659: a name two glob imports bring with different definitions, where a path names it; each expected line
    // and column is rustc 1.100's on the same source, in both editions; None where rustc accepts it)
    let check = |edition: u16, src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let two = "mod a { pub struct S; }\nmod b { pub struct S; }\nuse a::*;\nuse b::*;\n";
    let fns = "mod a { pub fn f() {} }\nmod b { pub fn f() {} }\nuse a::*;\nuse b::*;\n";
    let at = |l: usize, c: usize, n: &str| Some((l, c, format!("`{n}` is ambiguous (E0659)")));
    for edition in [2015, 2021] {
        // (a type, a call, an enum's variants, a path through a module's globs, an import)
        assert_eq!(check(edition, &format!("{two}fn f(_: S) {{}}\nfn main() {{}}\n")), at(5, 9, "S"), "type");
        assert_eq!(check(edition, &format!("{fns}fn main() {{\n    f();\n}}\n")), at(6, 5, "f"), "call");
        assert_eq!(check(edition, "use self::A::*;\nuse self::B::*;\nenum A { V }\nenum B { V }\nfn main() { let _ = V; }\n"), at(5, 21, "V"), "variants");
        let src = "mod a {\n    mod c { pub struct E; }\n    mod d { pub struct E; }\n    pub use self::c::*;\n    pub use self::d::*;\n}\nfn main() { let _ = a::E; }\n";
        assert_eq!(check(edition, src), at(7, 24, "E"), "through_module");
        let src = "mod a { pub struct S; }\nmod b { pub struct S; }\nmod m { pub use crate::a::*; pub use crate::b::*; }\nuse m::S;\nfn main() {}\n";
        assert_eq!(check(edition, src), at(4, 8, "S"), "import");
        // (one definition both globs bring, an item or an import of the module that takes the name, a private item a
        // glob does not bring, no use of the name, a generic parameter, a `mut` binding, a field and a method, ..)
        for src in [
            "mod a { pub struct S; }\nmod b { pub use crate::a::S; }\nuse a::*;\nuse b::*;\nfn main() { let _ = S; }\n".to_string(),
            format!("{two}struct S;\nfn main() {{ let _ = S; }}\n"),
            format!("{two}use a::S;\nfn main() {{ let _ = S; }}\n"),
            "mod a { pub struct S; }\nmod b { struct S; }\nuse a::*;\nuse b::*;\nfn main() { let _ = S; }\n".to_string(),
            format!("{two}fn main() {{}}\n"),
            format!("{two}fn f<S>(_: S) {{}}\nfn main() {{}}\n"),
            format!("{fns}fn main() {{ let mut f = 1; f += 1; let _ = f; }}\n"),
            format!("{fns}struct P {{ f: u8 }}\nimpl P {{ fn f(&self) -> u8 {{ self.f }} }}\nfn main() {{ let p = P {{ f: 1 }}; let _ = p.f(); }}\n"),
            // (an enum of a block: its variant's name as defined)
            format!("{two}fn main() {{ enum E {{ S }} let _ = E::S; }}\n"),
        ] {
            assert_eq!(check(edition, &src), None, "{edition} {src}");
        }
    }
}

#[test]
fn fn_qualifier_order() {
    // (each expected line, column and message is rustc 1.100's on the same source; None where rustc accepts it)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    for (q, col, msg) in [
        ("unsafe async", 8, "expected one of `extern` or `fn`, found keyword `async`"),
        ("async const", 7, "expected one of `extern`, `fn`, `safe`, or `unsafe`, found keyword `const`"),
        ("extern \"C\" unsafe", 12, "expected `fn`, found keyword `unsafe`"),
        ("async unsafe const", 14, "expected one of `extern` or `fn`, found keyword `const`"),
        ("unsafe extern \"C\" async", 19, "expected `fn`, found keyword `async`"),
        ("extern extern", 8, "expected `fn`, found keyword `extern`"),
    ] {
        assert_eq!(check(&format!("{q} fn f() {{}}\nfn main() {{}}\n")), Some((1, col, msg.to_string())), "{q}");
    }
    // (an item a false `cfg` takes away is parsed too; a fn pointer type's qualifiers are read the same way)
    assert_eq!(check("#[cfg(false)]\nunsafe async fn f() {}\nfn main() {}\n").map(|x| (x.0, x.1)), Some((2, 8)), "configured_away");
    assert_eq!(check("type F = extern \"C\" unsafe fn(u8);\nfn main() {}\n").map(|x| (x.0, x.1)), Some((1, 21)), "fn_pointer");
    // (in order, or not before a `fn`, or in a comment or a macro: nothing)
    let src = "const unsafe extern \"C\" fn f() {}\ntype G = *const unsafe fn(u8);\nfn main() { unsafe { let _ = async { 1 }; } }\nextern \"C\" { fn x(); }\nconst C: u8 = 1;\n// unsafe async fn bad() {}\nmacro_rules! m { () => { unsafe async fn z() {} } }\n";
    assert_eq!(check(src), None, "in_order");
}

#[test]
fn review106_fourth_round() {
    // (each expected line and message is rustc 1.100's on the same source, or the error it reports there; None where
    // rustc accepts it)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    // (accepted: comments between attributes and in a `macro_rules!` head, a `cfg!` that `stringify!` quotes, a raw
    // C string's text, a `cfg_attr` that does not hold, a crate a false `#![cfg]` takes away, `$` in a comment or a
    // literal, `#[unsafe(..)]` and `#![..]` with comments or spaces before the name)
    for src in [
        "#[cfg(any())] /* note */ #[cfg(not())] fn f() {}\nfn main() {}\n",
        "#[cfg(any())] /// doc\n#[cfg(not())] fn f() {}\nfn main() {}\n",
        "macro_rules! m /* {} */ { (cfg!(not())) => {}; }\nfn main() {}\n",
        "const S: &str = stringify!(a (cfg!(not())));\nfn main() {}\n",
        "#[cfg_attr(any(), cfg(not()))]\nfn f() {}\nfn main() {}\n",
        "#[cfg_attr(all(), cfg_attr(any(), cfg(not())))]\nfn f() {}\nfn main() {}\n",
        "fn main() { let _ = cfg!(feature = \"$\"); let _ = cfg!(unix /* $x */); }\n",
        "#[unsafe(/* safety */ no_mangle)]\npub extern \"C\" fn f() {}\nfn main() {}\n",
        "#![windows_subsystem = \"con\\u{7_3}ole\"]\nfn main() {}\n",
    ] {
        assert_eq!(check(src), None, "{src}");
    }
    // (a false `#![cfg]` takes the crate away, `main` too: rustc reports only that, E0601)
    assert!(check("#![cfg(any())]\nfn g() {}\n#[cfg(not())] fn f() {}\nfn main() {}\n").is_none_or(|(_, m)| !m.contains("cfg")), "crate_cfg_false");
    // (zustc's lexer reads no raw C string yet: only no cfg error is asked of it)
    assert!(check("fn main() { let _ = cr#\"text\" #[cfg(not())] \"#; }\n").is_none_or(|(_, m)| !m.contains("cfg")), "raw_c_string");
    // (`#![ crate_type = "proc-macro"]` is a proc-macro crate: zustc has no `proc_macro` crate, so only the crate-type
    // error is asked of it)
    let pm = "#![ crate_type = \"proc-macro\"]\nextern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro]\npub fn m(t: TokenStream) -> TokenStream { t }\n";
    assert!(check(pm).is_none_or(|(_, m)| !m.contains("crate type")), "spaced_crate_type");
    // (rejected: `cfg!` with spaces or another delimiter, a `$` only in a comment, a value with more after its
    // literal, a Unicode escape without its brace, a nested `cfg` of a `cfg_attr` that holds, an attribute after a
    // true `#![cfg]`)
    for (src, line, msg) in [
        ("fn main() { let _ = cfg ! (not()); }\n", 1, "malformed `cfg` macro input"),
        ("fn main() { let _ = cfg![not()]; }\n", 1, "malformed `cfg` macro input"),
        ("fn main() { let _ = cfg!{not()}; }\n", 1, "malformed `cfg` macro input"),
        ("fn main() { let _ = cfg!(not() /* $ */); }\n", 1, "malformed `cfg` macro input"),
        ("fn main() { let _ = cfg!(feature = \"a\" + \"b\"); }\n", 1, "malformed `cfg` macro input"),
        ("fn main() { let _ = cfg!(feature = \"\\u{61\"); }\n", 1, "malformed `cfg` macro input"),
        ("fn main() { let _ = cfg!(feature = \"\\u{_61}\"); }\n", 1, "malformed `cfg` macro input"),
        ("#![windows_subsystem = \"con\\u{_73}ole\"]\nfn main() {}\n", 1, "malformed `windows_subsystem` attribute input"),
        ("#[cfg(feature = \"a\" + \"b\")]\nfn f() {}\nfn main() {}\n", 1, "malformed `cfg` attribute input"),
        ("#[cfg_attr(all(), cfg(not()))]\nfn f() {}\nfn main() {}\n", 1, "malformed `cfg` attribute input"),
        ("#[cfg_attr(all(), inline,\n    cfg(not()))]\nfn f() {}\nfn main() {}\n", 2, "malformed `cfg` attribute input"),
        ("#[cfg_attr(all(), cfg_attr(all(), cfg(not())))]\nfn f() {}\nfn main() {}\n", 1, "malformed `cfg` attribute input"),
        ("#![cfg(all())]\n#[cfg(not())] fn f() {}\nfn main() {}\n", 2, "malformed `cfg` attribute input"),
    ] {
        assert_eq!(check(src), at(line, msg), "{src}");
    }
}

#[test]
fn item_errors_at_their_part() {
    // (an error of an item's definition at the part rustc points at: the union field that needs dropping, the derive
    // a union cannot have or that is unknown, the variant whose implicit discriminant overflows, also in a fn body;
    // each expected line is rustc 1.100's on the same source)
    let line = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let src = "union U {\n    a: u8,\n    b: String,\n}\nfn main() {}\n";
    assert_eq!(line(src).map(|d| d.0), Some(3), "union field");
    let src = "#[derive(\n    Clone,\n    Copy,\n    PartialEq,\n)]\nunion U {\n    a: u8,\n}\nfn main() {}\n";
    assert_eq!(line(src).map(|d| d.0), Some(4), "union derive");
    let src = "#[derive(Clone,\n         Sync,\n         Copy)]\nenum Foo {}\nfn main() {}\n";
    assert_eq!(line(src), Some((2, "cannot find derive macro `Sync` in this scope".to_string())), "unknown derive");
    let src = "#[repr(u8)]\nenum A {\n    Ok = 254,\n    Ok2,\n    OhNo,\n}\nfn main() {}\n";
    assert_eq!(line(src).map(|d| d.0), Some(5), "E0370");
    let src = "fn f() {\n    #[repr(i8)]\n    enum A {\n        Ok = i8::MAX - 1,\n        Ok2,\n        OhNo,\n    }\n    let _ = A::Ok;\n}\nfn main() {}\n";
    assert_eq!(line(src).map(|d| d.0), Some(6), "E0370 in a fn body");
}

#[test]
fn errors_at_their_statement() {
    // (an error whose expression has no position of its own, at the statement's line, and the checks that come with
    // it; each expected line and message is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(first("fn main() {\n    let x = 1;\n    [];\n}\n"), at(3, "type annotations needed for an empty array"), "empty array");
    assert_eq!(first("fn main() {\n    let x = 1;\n    match () {}\n}\n"), at(3, "non-exhaustive patterns: type `()` is non-empty (E0004)"), "match without arms");
    assert_eq!(first("fn f() -> u8 {\n    let x = 1;\n    return;\n}\nfn main() {}\n"), at(3, "`return;` in a function whose return type is not `()` (E0069)"), "E0069");
    assert_eq!(first("fn main() {\n    for _ in ..10 {}\n}\n"), at(2, "`RangeTo<{integer}>` is not an iterator (E0277)"), "RangeTo");
    assert_eq!(first("fn f(x: &mut i32) {\n    for _ in *x {}\n}\nfn main() {}\n"), at(2, "`i32` is not an iterator (E0277)"), "i32 iterated");
    assert_eq!(first("fn main() {\n    const { 2 } - const { 1 };\n}\n"), at(2, "mismatched types: expected `()`, found `i32`"), "block-like statement");
    assert_eq!(first("fn f() {\n    if let Some(v) = Some(1) {\n        const { v }\n    }\n}\nfn main() {}\n"), at(3, "attempt to use a non-constant value in a constant (E0435)"), "E0435");
    assert_eq!(first("fn f() -> str {\n    loop {}\n}\nfn main() {}\n"), at(1, "the size for values of type `str` cannot be known at compilation time (E0277)"), "unsized return");
    // (union patterns: one field, reading it is unsafe, `_` reads nothing)
    let u = "union U { a: u8, b: u16 }\n";
    assert_eq!(first(&format!("{u}fn f(U {{ a }}: U) -> u8 {{\n    a\n}}\nfn main() {{}}\n")), at(2, "access to union field is unsafe and requires unsafe function or block (E0133)"), "union parameter");
    assert_eq!(first(&format!("{u}fn f(u: U) {{\n    let U {{ a, b }} = u;\n}}\nfn main() {{}}\n")), at(3, "union patterns should have exactly one field"), "two fields");
    assert_eq!(first(&format!("{u}fn f(u: U) {{\n    let U {{ a: _ }} = u;\n    unsafe {{ let U {{ b }} = u; }}\n}}\nfn main() {{}}\n")), None, "wildcard and unsafe");
}

#[test]
fn bare_return_at_its_keyword() {
    // (E0069 at the `return`, also where it has no statement of its own: a match arm, also of a value or in a
    // closure, an argument (issue #177); the statement forms stay where they were, and a `return` with a value is
    // blamed at the value. Each expected line, column and message is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e0069 = "`return;` in a function whose return type is not `()` (E0069)";
    let at = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    for (src, line, col) in [
        ("fn c(n: u8) -> u8 {\n    match n {\n        0 => return,\n        k => k,\n    }\n}\nfn main() { c(0); }\n", 3, 14),
        ("fn c(n: Option<u8>) -> u8 {\n    let x = match n { Some(k) => k, None => return };\n    x\n}\nfn main() { c(None); }\n", 2, 45),
        ("fn c(n: u8) -> u8 {\n    let _ = Some(return);\n    n\n}\nfn main() { c(0); }\n", 2, 18),
        ("fn c(n: u8) -> ! {\n    match n {\n        0 => return,\n        _ => loop {},\n    }\n}\nfn main() { c(0); }\n", 3, 14),
        ("fn c(n: u8) -> u8 {\n    let f = || -> u8 { match n { 0 => return, k => k } };\n    f()\n}\nfn main() { c(0); }\n", 2, 39),
        // (a statement's own `return`, a block's tail: where they were)
        ("fn c(b: bool) -> u8 {\n    let x = if b { return } else { 1 };\n    x\n}\nfn main() { c(true); }\n", 2, 20),
        ("fn c(b: bool) -> u8 {\n    if b { return; }\n    1\n}\nfn main() { c(true); }\n", 2, 12),
        ("fn c(n: Option<u8>) -> u8 {\n    let Some(k) = n else { return };\n    k\n}\nfn main() { c(None); }\n", 2, 28),
        ("fn c() -> u8 {\n    loop { if true { return; } }\n}\nfn main() { c(); }\n", 2, 22),
        ("fn c() -> u8 {\n    let x = 1;\n    return;\n}\nfn main() { c(); }\n", 3, 5),
    ] {
        assert_eq!(first(src), at(line, col, e0069), "{src}");
    }
    let src = "fn c(n: u8) -> u8 {\n    match n {\n        0 => return \"x\",\n        k => k,\n    }\n}\nfn main() { c(0); }\n";
    assert_eq!(first(src), at(3, 21, "mismatched types: expected `u8`, found `&str`"), "with a value");
}

#[test]
fn blanket_impls_must_prove_iterator_supertraits() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let src = "trait Ext: Iterator + Sized + ExactSizeIterator {}\nimpl<I: Iterator<Item = u8>> Ext for I {}\nfn main() {}\n";
    let errors = check(src);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, 2);
    assert!(errors[0].msg.contains("I: ExactSizeIterator"), "{errors:?}");
    let src = "trait Ext: Iterator {}\nimpl<I: DoubleEndedIterator<Item = u8>> Ext for I {}\nfn main() {}\n";
    let errors = check(src);
    assert!(errors.is_empty(), "{errors:?}");
    let src = "trait Ext: IntoIterator {}\nimpl<I: Iterator<Item = u8>> Ext for I {}\nfn main() {}\n";
    let errors = check(src);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn generic_methods_require_the_receiver_traits() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let pre = "trait Enabled { fn run(&self) {} }\nstruct Wrap<T>(T);\nimpl<T: Copy> Enabled for Wrap<T> {}\n";
    let bad = format!("{pre}impl<T> Wrap<T> {{ fn call(&self) {{ self.run(); }} }}\nfn main() {{}}");
    let errors = check(&bad);
    assert!(errors.iter().any(|d| d.msg.contains("trait bounds were not satisfied") && d.msg.contains("Enabled") && d.msg.contains("E0599")), "{errors:?}");
    let instantiated = bad.replace("fn main() {}", "fn main() { Wrap(0u8).call(); }");
    let errors = check(&instantiated);
    assert!(errors.iter().any(|d| d.msg.contains("trait bounds were not satisfied") && d.msg.contains("Enabled") && d.msg.contains("E0599")), "{errors:?}");
    let good = bad.replace("impl<T> Wrap<T>", "impl<T: Copy> Wrap<T>");
    assert!(check(&good).is_empty(), "{:?}", check(&good));
    let deref = format!("{pre}struct Target;\nimpl Enabled for Target {{}}\nimpl<T> std::ops::Deref for Wrap<T> {{ type Target = Target; fn deref(&self) -> &Target {{ &Target }} }}\nimpl<T> Wrap<T> {{ fn call(&self) {{ self.run(); }} }}\nfn main() {{}}");
    assert!(check(&deref).is_empty(), "{:?}", check(&deref));
    let same_name = "trait Enabled { fn run(&self) {} }\nstruct Wrap<T: Enabled>(T);\nimpl<T: Enabled + Copy> Enabled for Wrap<T> {}\nimpl<T: Enabled> Wrap<T> { fn call(&self) { self.run(); } }\nfn main() {}";
    let errors = check(same_name);
    assert!(errors.iter().any(|d| d.msg.contains("trait bounds were not satisfied") && d.msg.contains("Enabled") && d.msg.contains("E0599")), "{errors:?}");

    let missing = "trait Other {}\ntrait HasMethod { fn run(&self); }\nfn f<T: Other>(arg: T) { arg.run(); }\nfn main() {}";
    let errors = check(missing);
    assert!(errors.iter().any(|d| d.msg.contains("no method named `run` found for type parameter `T`")), "{errors:?}");
    // (rustc 1.97's words: a reference to the parameter has Ord's `cmp` by its impl for `&A`, whose bound is unmet;
    // the parameter itself has no method of the name)
    let comparison = "fn f<T>(a: &T, b: &T) -> std::cmp::Ordering { a.cmp(b) }\nfn main() {}";
    let errors = check(comparison);
    assert!(errors.iter().any(|d| d.msg.contains("the method `cmp` exists for reference `&T`, but its trait bounds were not satisfied")), "{errors:?}");
    let by_value = "fn f<T>(a: T, b: T) -> std::cmp::Ordering { a.cmp(&b) }\nfn main() {}";
    let errors = check(by_value);
    assert!(errors.iter().any(|d| d.msg.contains("no method named `cmp` found for type parameter `T`")), "{errors:?}");
    let comparison = comparison.replace("fn f<T>", "fn f<T: Ord>");
    assert!(check(&comparison).is_empty(), "{:?}", check(&comparison));

    let ufcs = "trait ToNumber { fn number(&self) -> isize; }\ntrait Getter { type Value; fn get(&self) -> Self::Value; }\nfn f<T: Getter>(arg: T) -> isize { ToNumber::number(&arg.get()) }\nfn main() {}";
    let errors = check(ufcs);
    assert!(errors.iter().any(|d| d.msg.contains("Value: ToNumber") && d.msg.contains("E0277")), "{errors:?}");
    let valid = ufcs.replace("T: Getter", "T: Getter<Value: ToNumber>");
    assert!(check(&valid).is_empty(), "{:?}", check(&valid));
}

/// An impl is for a type only when the type meets the impl's bounds, its where clauses' too (issue #2): nested goals of
/// traits of the program's. Also a trait's supertraits must be implemented by an impl's self type, and an impl for a
/// reference is not for the type it refers to. Each was checked against rustc 1.97
#[test]
fn impl_bounds_are_nested_goals() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let pre = "trait Bar {}\ntrait Foo { fn foo(&self) {} }\nstruct W<T>(T);\nimpl Bar for i32 {}\nfn need<F: Foo>(_: F) {}\n";
    let bad = |body: &str| {
        let src = format!("{pre}{body}\n");
        let d = check(&src);
        assert!(d.len() == 1 && d[0].msg.contains("is not satisfied"), "{src}\n{d:?}");
    };
    let ok = |body: &str| {
        let src = format!("{pre}{body}\n");
        let d = check(&src);
        assert!(d.is_empty(), "{src}\n{d:?}");
    };
    for (imp, call) in [
        ("impl<T: Bar> Foo for W<T> {}", "need(W(_))"),
        ("impl<T> Foo for W<T> where T: Bar {}", "need(W(_))"),
        ("impl<T: Bar> Foo for T {}", "need(_)"),
        ("impl<T: Bar> Foo for W<T> {}", "W(_).foo()"),
        ("impl Foo for W<i32> {}", "need(W(_))"),
        ("impl<T: Bar> Foo for W<T> {}\nimpl<T: Foo> Bar for Vec<T> {}", "need(W(vec![W(_)]))"),
    ] {
        bad(&format!("{imp}\nfn main() {{ {}; }}", call.replace('_', "1u8")));
        ok(&format!("{imp}\nfn main() {{ {}; }}", call.replace('_', "1i32")));
    }
    // (a cycle of blanket impls through each other's bounds is not followed forever. An obligation through it is
    // E0275: goals_have_a_certainty)
    ok("trait P {}\ntrait Q {}\nimpl<T: Q> P for T {}\nimpl<T: P> Q for T {}\nfn main() {}");
    // (a goal asked again and again on the way (`T{i}: T{i-1} + T{i-2}`) is proved once: without that, 2^n goals)
    let fib = |n: usize, imp0: &str| {
        let mut s = format!("trait T0 {{}}\ntrait T1 {{}}\n{imp0}\nimpl T1 for i32 {{}}\n");
        for i in 2..=n {
            s += &format!("trait T{i} {{}}\nimpl<X: T{} + T{}> T{i} for X {{}}\n", i - 1, i - 2);
        }
        s + &format!("fn need2<X: T{n}>(_: X) {{}}\nfn main() {{ need2(1i32); }}")
    };
    ok(&fib(60, "impl T0 for i32 {}"));
    bad(&fib(60, "impl T0 for u8 {}"));
    // (a trait object implements its trait's supertraits, whatever a blanket impl of one asks)
    ok("trait Sup {}\ntrait Sub2: Sup {}\ntrait Imp {}\nimpl<T: ?Sized + Sub2 + Imp> Sup for T {}\nfn n<T: ?Sized + Sup>() {}\nfn main() { n::<dyn Sub2>(); }");
    // (supertraits)
    bad("trait A {}\ntrait B: A {}\nstruct C;\nimpl B for C {}\nfn main() {}");
    ok("trait A {}\ntrait B: A {}\nstruct C;\nimpl A for C {}\nimpl B for C {}\nfn main() {}");
    // (an impl of the supertrait for exactly the self type, of a type implements does not see the program's impls of)
    for t in ["[u8; 1]", "[u8]", "Box<u8>"] {
        ok(&format!("trait A {{}}\ntrait B: A {{}}\nimpl A for {t} {{}}\nimpl B for {t} {{}}\nfn main() {{}}"));
    }
    // (two blanket impls of one trait each have their own bounds: one that holds is enough)
    ok("trait A {}\ntrait B {}\ntrait Tr<X> {}\nimpl<T: A> Tr<u8> for T {}\nimpl<T: B> Tr<u16> for T {}\nimpl A for i32 {}\nfn need2<T: Tr<u8>>(_: T) {}\nfn main() { need2(1i32); }");
    // (tuples: the impl's self type and bounds, as for a struct)
    bad("impl Foo for (i32,) {}\nfn main() { need((1u8,)); }");
    ok("impl Foo for (i32,) {}\nfn main() { need((1i32,)); }");
    bad("impl<T: Bar> Foo for (T,) {}\nfn main() { need((1u8,)); }");
    ok("impl<T: Bar> Foo for (T,) {}\nfn main() { need((1i32,)); }");
    ok("impl Foo for (i32, u8) {}\nimpl Foo for (u8, i32) {}\nfn main() { need((1u8, 2i32)); }");
    // (a raw pointer's mutability is part of the impl's self type)
    bad("impl Foo for W<*const i32> {}\nfn main() { let mut x = 1; need(W(&mut x as *mut i32)); }");
    ok("impl Foo for W<*const i32> {}\nfn main() { let x = 1; need(W(&x as *const i32)); }");
    bad("impl Foo for W<*const i32> {}\nfn main() { let x = 1; need(W(&x)); }");
    // (and inside a fn pointer's parameters)
    bad("impl Foo for (fn(*const i32),) {}\nfn f(_: *mut i32) {}\nfn main() { need((f as fn(*mut i32),)); }");
    ok("impl Foo for (fn(*const i32),) {}\nfn f(_: *const i32) {}\nfn main() { need((f as fn(*const i32),)); }");
    // (an impl for `&mut i32` is not for i32)
    bad("trait Tr {}\nimpl Tr for &mut i32 {}\nfn f<T: Tr>(_: T) {}\nfn main() { f(1i32); }");
    ok("trait Tr {}\nimpl Tr for &mut i32 {}\nfn f<T: Tr>(_: T) {}\nfn main() { let mut x = 1i32; f(&mut x); }");
}

/// A goal's answer is Yes, Maybe or No (Program::evaluate, issue #2). A bound whose goal needs itself (an inductive
/// cycle) is E0275, as rustc gives; a cycle no obligation goes through, or one another impl gets around, is not an
/// error. Each was checked against rustc 1.97
#[test]
fn goals_have_a_certainty() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let e0275 = |src: &str, at: &str| {
        let d = check(src);
        assert!(d.len() == 1 && d[0].msg.contains("overflow evaluating the requirement") && d[0].msg.contains(at), "{src}\n{d:?}");
    };
    let ok = |src: &str| {
        let d = check(src);
        assert!(d.is_empty(), "{src}\n{d:?}");
    };
    let pq = "trait P {}\ntrait Q {}\nimpl<T: Q> P for T {}\nimpl<T: P> Q for T {}\nfn need<X: P>(_: X) {}\n";
    e0275(&format!("{pq}fn main() {{ need(1u8); }}"), "`u8: P`");
    ok(&format!("{pq}fn main() {{}}"));
    // (a generic fn's own bound is a where clause: not followed)
    ok(&format!("{pq}fn g<Y: P>(y: Y) {{ need(y); }}\nfn main() {{}}"));
    // (a trait with arguments)
    e0275("trait Loop<U> {}\nimpl<T: Loop<u8>> Loop<u8> for T {}\nfn need<T: Loop<u8>>() {}\nfn main() { need::<i32>(); }", "`i32: Loop");
    ok("trait A {}\ntrait Tr<U> {}\nimpl<T: A> Tr<u8> for T {}\nimpl A for i32 {}\nfn need<T: Tr<u8>>() {}\nfn main() { need::<i32>(); }");
    // (an impl whose bound is its own trait)
    e0275("trait P {}\nimpl<T: P> P for T {}\nfn need<X: P>(_: X) {}\nfn main() { need(1u8); }", "`u8: P`");
    // (through a supertrait's blanket impl: traits/inductive-overflow/simultaneous.rs)
    e0275("trait A {}\ntrait B {}\nimpl<T: A> B for T {}\nimpl<T: B> A for T {}\ntrait C {}\nimpl<T: B + A> C for T {}\nfn need<X: C>(_: X) {}\nfn main() { need(4); }", "`i32: C`");
    // (struct impls through each other end at a concrete impl: no cycle)
    ok("trait P {}\ntrait Q {}\nstruct W<T>(T);\nimpl<T: Q> P for W<T> {}\nimpl<T: P> Q for W<T> {}\nimpl Q for u8 {}\nfn need<X: P>(_: X) {}\nfn main() { need(W(1u8)); }");
    // (a recursive type list)
    ok("trait P {}\nimpl P for () {}\nimpl<H: P, T: P> P for (H, T) {}\nfn need<X: P>(_: X) {}\nfn main() { need(((), ((), ((), ())))); }");
    // (two blanket impls of one trait: the one that holds is taken, whatever the other's goals do)
    ok("trait A {}\ntrait B {}\ntrait Tr<X> {}\nimpl<T: B> Tr<u8> for T {}\nimpl<T: A> Tr<u16> for T {}\nimpl<T: Tr<u8>> B for T {}\nimpl A for i32 {}\nfn need<T: Tr<u16>>(_: T) {}\nfn main() { need(1i32); }");
}

#[test]
fn format_string_errors_at_their_char() {
    // (an invalid format string at the char rustc points at, escapes, line continuations and raw strings counted;
    // each expected line, column and message is rustc 1.100's on the same source)
    let first = |body: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(&format!("fn main() {{\n    {body}\n}}\n")).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |c: usize, m: &str| Some((2, c, format!("invalid format string: {m}")));
    assert_eq!(first(r#"let _ = format!("{ x}", x = 1);"#), at(24, "expected `}`, found `x`"), "space before the argument");
    assert_eq!(first(r#"let _ = format!("{x", x = 1);"#), at(24, "expected `}` but string was terminated"), "unterminated");
    assert_eq!(first(r#"let _ = format!("ab}");"#), at(24, "unmatched `}` found"), "unmatched");
    assert_eq!(first(r#"let _ = format!("{\n x}", x = 1);"#), at(26, "expected `}`, found `x`"), "after an escape");
    assert_eq!(first(r##"let _ = format!(r#"{ \n"#);"##), at(26, "expected `}`, found `\\`"), "raw");
    assert_eq!(first(r#"let _ = format!("{ }", 1);"#), None, "white space only");
    assert_eq!(first(r#"let _ = format!("{x }", x = 1);"#), None, "white space after");
    assert_eq!(first(r#"let _ = format!("{:}>3}", 2);"#), None, "closing brace as fill");
    // (a line continuation: the next line's char)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check("fn main() {\n    let _ = format!(\"  \\\n    { \\\n    b\");\n}\n");
    assert_eq!(d.first().map(|d| (d.line, d.msg.clone())), Some((4, "invalid format string: expected `}`, found `b`".to_string())), "continuation");
}

#[test]
fn formatting_macros_report_unused_explicit_arguments() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for (body, error) in [
        (r#"println!("{}",
    1,
    2);"#, Some((4, "argument never used"))),
        (r#"println!("text",
    first = 1,
    second = 2);"#, Some((3, "multiple unused formatting arguments"))),
        (r#"println!("{used}", used = 1, extra = 2);"#, Some((2, "named argument never used"))),
        (r#"let x = 1; println!("{x}", x);"#, Some((2, "redundant argument"))),
        (r#"let x = 1; let y = 2; println!("{x} {y}", x, y);"#, Some((2, "redundant arguments"))),
        (r#"let x = 1; println!("{1}", x, x = 2);"#, Some((2, "argument never used"))),
        (r#"println!("{x}", x = 1, x = 2);"#, Some((2, "duplicate argument named `x`"))),
        (r#"println!("{0} {0}", 1);"#, None),
        (r#"println!("{0:1$}", 1, 3usize);"#, None),
        (r#"println!("{0}", named = 1);"#, None),
        (r#"println!("{:0$}", 3usize);"#, None),
        (r#"println!("{:.*}", 2usize, 1.0);"#, None),
        (r#"let width = 3usize; println!("{value:width$}", value = 1);"#, None),
    ] {
        let src = format!("fn main() {{\n{body}\n}}");
        let diagnostics = session.check(&src);
        let first = diagnostics.first().map(|d| (d.line, d.msg.as_str()));
        assert_eq!(first, error, "{src}");
    }
}

#[test]
fn fn_value_mismatch_at_its_origin() {
    // (a fn body's value that is not of the return type, where rustc points: the tail `()`, a `loop`'s `break`, the
    // `match` arm that does not diverge, an `unsafe` block; each expected line is rustc 1.100's on the same source)
    let line = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| d.line)
    };
    assert_eq!(line("fn foo() -> usize {\n    ()\n}\nfn main() {}\n"), Some(2), "unit tail");
    assert_eq!(line("fn f() -> i32 {\n    loop {\n        if false { break; }\n        return 42;\n    }\n}\nfn main() {}\n"), Some(3), "break");
    assert_eq!(line("fn f(a: Option<u32>) -> u32 {\n    match a {\n        Some(v) => return v,\n        None => (),\n    }\n}\nfn main() {}\n"), Some(4), "arm");
    assert_eq!(line("fn g() -> u8 { 0 }\nfn main() {\n    match () {\n        () => g()\n    }\n}\n"), Some(4), "arm of main");
    assert_eq!(line("fn f() -> ! {\n    unsafe {\n        let _x = 1;\n    }\n}\nfn main() {}\n"), Some(2), "unsafe block");
}

#[test]
fn parse_errors_where_rustc_points() {
    // (a missing `;` before a token on a later line: right after the expression; a struct field's missing `:` in a
    // fn body's struct: at its line, not past the file. Each expected line and column is rustc 1.100's)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col))
    };
    assert_eq!(first("fn f() -> f32 {\n    3\n    5.0\n}\nfn main() {}\n"), Some((2, 6)), "missing semicolon");
    assert_eq!(first("fn main() {\n    struct Test {\n        Very\n        Bad\n        Stuff\n    }\n}\n").map(|d| d.0), Some(4), "struct in a fn body");
}

#[test]
fn dyn_compatibility() {
    // (E0038: a `dyn` of a trait that is not dyn compatible, at the `dyn`, naming the trait whose own definition
    // makes it so; each expected line, column and message is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, t: &str| Some((l, c, format!("the trait `{t}` is not dyn compatible (E0038)")));
    let use_a = "fn f(_: &dyn A) {}\nfn main() {}\n";
    assert_eq!(first("trait Bar {\n    const X: usize;\n}\nfn f(_: &dyn Bar) {}\nfn main() {}\n"), e(4, 10, "Bar"), "associated const");
    assert_eq!(first(&format!("trait A {{\n    fn new() -> u8;\n}}\n{use_a}")), e(4, 10, "A"), "no receiver");
    assert_eq!(first(&format!("trait A {{\n    fn g<T>(&self, t: T);\n}}\n{use_a}")), e(4, 10, "A"), "generic method");
    assert_eq!(first(&format!("trait A {{\n    fn eq(&self, o: &Self) -> bool;\n}}\n{use_a}")), e(4, 10, "A"), "Self parameter");
    assert_eq!(first(&format!("trait A: Clone {{}}\n{use_a}")), e(2, 10, "A"), "Clone supertrait");
    assert_eq!(first("trait Super {\n    type G<T>;\n}\ntrait Child: Super {}\nfn f(_: &dyn Child) {}\nfn main() {}\n"), e(5, 14, "Super"), "through a supertrait");
    // (a method that requires `Self: Sized`, and a projection of `Self`, keep it dyn compatible)
    assert_eq!(first("trait A {\n    fn new() -> Self where Self: Sized;\n    type T;\n    fn get(&self) -> Self::T;\n}\nfn f(_: &dyn A<T = u8>) {}\nfn main() {}\n"), None, "exempt");
}

#[test]
fn method_signature_mismatch() {
    // (E0053: an impl's method whose parameter, result or `unsafe` is not the trait's, at the part rustc points at;
    // each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, m: &str| Some((l, c, format!("method `{m}` has an incompatible type for trait `Foo` (E0053)")));
    let tr = |decl: &str, imp: &str| format!("trait Foo {{\n    {decl}\n}}\nstruct A;\nimpl Foo for A {{\n    #[inline]\n{imp}\n}}\nfn main() {{}}\n");
    assert_eq!(first(&tr("fn foo(&self, x: u8) -> bool;", "    fn foo(\n        &self,\n        x: i16,\n    ) -> bool { x > 0 }")), e(9, 12, "foo"), "parameter");
    assert_eq!(first(&tr("fn foo(&self) -> u8;", "    fn foo(&self)\n        -> i8 { 0 }")), e(8, 12, "foo"), "result");
    assert_eq!(first(&tr("fn foo(&self) -> u8;", "    unsafe fn foo(&self) -> u8 { 0 }")), e(7, 5, "foo"), "unsafe");
    assert_eq!(first(&tr("fn foo(&self) -> u8;", "    fn foo(self) -> u8 { 0 }")), e(7, 12, "foo"), "receiver");
    assert_eq!(first(&tr("fn foo(&self) -> u8;", "    fn foo(self: Box<Self>) -> u8 { 0 }")), e(7, 18, "foo"), "receiver's type");
    // (an `-> impl Trait` or `async fn` declaration: the impl may return a type of its own)
    assert_eq!(first("use std::fmt::Display;\ntrait Foo {\n    fn bar(&self) -> impl Display;\n}\nimpl Foo for i32 {\n    fn bar(&self) -> i32 { *self }\n}\nfn main() {}\n"), None, "impl Trait");
}

#[test]
fn generic_method_signatures_match_by_parameter_position() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, line) in [
        ("trait Tr { fn take<T, U>(_: T) -> T; }\nimpl Tr for () { fn take<A, B>(_: B) -> B { loop {} } }\nfn main() {}", 2),
        ("trait Tr<T> { fn take<U>(_: T, _: U); }\nimpl Tr<u8> for () { fn take<U>(_: u16, _: U) {} }\nfn main() {}", 2),
        ("trait Tr { fn size<const N: u32>(); }\nimpl Tr for () { fn size<const N: i32>() {} }\nfn main() {}", 2),
        ("trait Tr { fn size<T>(); }\nimpl Tr for () { fn size<const N: u32>() {} }\nfn main() {}", 2),
        ("trait Tr { type Value<const N: u8>; }\nimpl Tr for () {\n    type Value<const N: u16> = u32;\n}\nfn main() {}", 3),
        ("struct W<T>(T);\ntrait Tr { fn get() -> W<impl Sized>; }\nimpl Tr for () { fn get() -> i32 { 0 } }\nfn main() {}", 3),
        ("struct S;\nimpl From<fn(&())> for S { fn from(_: fn(&mut ())) -> Self { S } }\nfn main() {}", 2),
        ("struct S;\nimpl Iterator for S {\n    type Item = i32;\n    fn next(&mut self) -> Result<i32, i32> { Ok(0) }\n}\nfn main() {}", 4),
        ("struct W<T, const N: usize>(T);\ntrait Tr<T> { fn get<const A: usize, const B: usize>() -> W<T, A>; }\nimpl<T> Tr<T> for [T] { fn get<const X: usize, const Y: usize>() -> W<T, Y> { loop {} } }\nfn main() {}", 3),
    ] {
        let diagnostics = check(src);
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains("E0053")), "{src}\n{diagnostics:?}");
    }
    for src in [
        "trait Tr<T = u8> { fn take<U>(_: T, _: U); }\nimpl Tr for () { fn take<V>(_: u8, _: V) {} }\nfn main() {}",
        "struct S<T>(T);\ntrait Tr<T> { fn give<U>(t: T, u: U) -> (T, U); }\nimpl<X> Tr<X> for S<X> { fn give<V>(x: X, v: V) -> (X, V) { (x, v) } }\nfn main() {}",
        "trait Tr { fn size<const N: u8>(); }\ntype Byte = u8;\nimpl Tr for () { fn size<const M: Byte>() {} }\nfn main() {}",
        "trait Tr { type Value<const N: u8>; }\nimpl Tr for () { type Value<const M: u8> = u32; }\nfn main() {}",
        "trait Tr<T> { type Value; fn get(self, t: T) -> Self::Value; }\nstruct S;\nimpl Tr<u8> for S { type Value = u8; fn get(self, t: u8) -> u8 { t } }\nimpl Tr<bool> for S { type Value = bool; fn get(self, t: bool) -> bool { t } }\nfn main() {}",
        "trait Tr { fn take(&self, _: u16); fn __ref_take(&self, _: u8); }\nstruct S;\nimpl Tr for S { fn take(&self, _: u16) {} fn __ref_take(&self, _: u8) {} }\nfn main() {}",
        "struct W<'a, T, const N: usize>(&'a [T]);\ntrait Tr<T> { fn get<const N: usize>(&self) -> W<'_, T, N>; }\nimpl<T> Tr<T> for [T] { fn get<const M: usize>(&self) -> W<'_, T, {M}> { W(self) } }\nfn main() {}",
        "struct W<T>(T);\ntrait Tr { fn get() -> W<impl Sized>; }\nimpl Tr for () { fn get() -> W<u8> { W(0u8) } }\nfn main() {}",
    ] {
        let diagnostics = check(src);
        assert!(diagnostics.is_empty(), "{src}\n{diagnostics:?}");
    }
}

#[test]
fn unused_mut_reports_parameter_binding_positions() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let source = r#"#![deny(unused_mut)]
struct Data(u32);
impl Data {
    fn by_value(mut self) -> u32 { self.0 }
    fn boxed(mut self: Box<Data>) -> u32 { self.0 }
    fn by_ref(&mut self) { self.0 += 1; }
}
fn update(
    mut value: u32,
    mut _quiet: u32,
) -> u32 {
    value
}
fn main() {}
"#;
    let errors = session.check(source);
    let positions: Vec<_> = errors.iter().map(|d| (d.line, d.col)).collect();
    assert_eq!(positions, [(4, 17), (5, 14), (9, 5)], "{errors:?}");
    assert!(errors.iter().all(|d| d.msg.contains("variable does not need to be mutable")));

    let valid = source
        .replace("-> u32 { self.0 }", "-> u32 { self.0 += 1; self.0 }")
        .replace("    value\n", "    value += 1;\n    value\n");
    let errors = session.check(&valid);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn unused_variables_where_the_lint_is_denied() {
    // (unused_variables at the levels its attributes give: the crate's, the fn's, a statement's or an arm's; each
    // expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2024, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, n: &str| Some((l, c, format!("unused variable: `{n}`")));
    let deny = "#![deny(unused_variables)]\n";
    // (an `allow` on a statement covers what is in it, a `let`'s `else` block too)
    assert_eq!(
        first(&format!("{deny}fn main() {{\n    #[allow(unused_variables)]\n    let Some(_) = Some(1) else {{\n        let x = 1;\n        return;\n    }};\n    let y = 2;\n}}\n")),
        e(8, 9, "y"),
        "allow on a statement"
    );
    assert_eq!(first("#[deny(unused)]\nfn main() {\n    let unused = ();\n}\nfn other() {\n    let fine = ();\n}\n"), e(3, 9, "unused"), "deny on the fn");
    // (an arm's or a statement's own level is read where some item of the program, or the crate, names the lint's
    // level: a `deny` on an arm alone, with none on an item, is not seen)
    assert_eq!(
        first("fn f() {\n    match 0 {\n        #[deny(unused_variables)]\n        y => (),\n    }\n}\n#[deny(unused_variables)]\nfn g() {\n    match 0 {\n        #[allow(unused_variables)]\n        z => (),\n    }\n}\nfn main() {}\n"),
        e(4, 9, "y"),
        "deny on an arm"
    );
    assert_eq!(first(&format!("{deny}fn main() {{\n    match () {{\n        () if let Some(b) = Some(()) => {{}}\n        _ => {{}}\n    }}\n}}\n")), e(4, 24, "b"), "guard");
    assert_eq!(first(&format!("{deny}fn main() {{\n    let o = Some(1);\n    if let Some(b) = o {{}}\n}}\n")), e(4, 17, "b"), "if let");
    // (a crate's `allow(unused)` does not undo its `forbid(unused_variables)`; a parameter's pattern)
    assert_eq!(first("#![allow(unused)]\n#![forbid(unused_variables)]\nstruct Inner { i: i32 }\nfn foo(Inner { i }: Inner) {}\nfn main() {}\n"), e(4, 16, "i"), "forbid");
    assert_eq!(first(&format!("{deny}fn main() {{\n    #[allow(unused_variables)]\n    let a = 1;\n    let b = {{\n        #[allow(unused_variables)]\n        let c = 3;\n        4\n    }};\n    println!(\"{{b}}\");\n}}\n")), None, "allowed");
    // (a group's `forbid` lets a member be allowed)
    assert_eq!(first("#![forbid(unused)]\n#[allow(unused_variables)]\nfn main() {\n    let a: ();\n}\n"), None, "forbid of a group");
}

#[test]
fn copy_with_a_field_that_is_not() {
    // (E0204: `Copy` for a type with a field that is not Copy, at the type's name for a derive and at the self type
    // for an impl; each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize| Some((l, c, "the trait `Copy` cannot be implemented for this type (E0204)".to_string()));
    assert_eq!(first("use std::ops::Range;\n#[derive(Copy, Clone)]\nstruct R(Range<usize>);\nfn main() {}\n"), e(3, 8), "derive");
    assert_eq!(first("struct Foo {\n    foo: Vec<u32>,\n}\nimpl Clone for Foo { fn clone(&self) -> Self { loop {} } }\nimpl Copy for Foo {}\nfn main() {}\n"), e(5, 15), "impl");
    assert_eq!(first("#[derive(Clone)]\nstruct Wrapper<T>(T);\nimpl<S> Copy for Wrapper<S> {}\nfn main() {}\n"), e(3, 18), "an impl's parameter without a bound");
    assert_eq!(first("#[derive(Clone, Copy)]\nenum E { A(String), B }\nfn main() {}\n"), e(2, 6), "enum");
    assert_eq!(first("#[derive(Clone, Copy)]\nstruct M<'a> {\n    r: &'a mut bool,\n}\nfn main() {}\n"), e(2, 8), "&mut");
    // (a derive bounds the type's parameters; PhantomData is Copy for every type, ManuallyDrop when its type is; a
    // union with a written `impl Copy` may derive Clone alone)
    let ok = "#[derive(Clone, Copy)]\nstruct Ok1<T>(T, u8, &'static str, [u16; 3], (u8, char), fn(u8) -> u8, *const u8);\n#[derive(Clone)]\nstruct W<S>(S);\nimpl<S: Copy> Copy for W<S> {}\n#[derive(Clone, Copy)]\nenum E2 { A(u8), B { x: Option<u8> }, C }\n#[derive(Clone, Copy)]\nstruct P(std::marker::PhantomData<String>, std::mem::ManuallyDrop<u8>, std::ops::RangeTo<u8>, core::cmp::Ordering);\n#[derive(Clone)]\nunion U {\n    a: u8,\n}\nimpl Copy for U {}\nfn main() {}\n";
    assert_eq!(first(ok), None, "Copy");
}

#[test]
fn gated_cfg_names() {
    // (E0658: a `cfg` predicate of a name behind a feature gate, at the name, unless the crate enables the feature;
    // each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, n: &str| Some((l, c, format!("`cfg({n})` is experimental and subject to change (E0658)")));
    assert_eq!(first("#[cfg(not(sanitize = \"thread\"))]\nfn main() {}\n"), e(1, 11, "sanitize"), "attribute");
    assert_eq!(first("fn main() {\n    let _ = cfg!(overflow_checks);\n}\n"), e(2, 18, "overflow_checks"), "cfg!");
    assert_eq!(
        first("#[cfg_attr(target(os = \"linux\"), allow(unused))]\nfn main() {}\n"),
        Some((1, 12, "compact `cfg(target(..))` is experimental and subject to change (E0658)".to_string())),
        "compact target"
    );
    // (enabled, a value of a name that is not gated, and an attribute of what a cfg_attr puts on the item)
    assert_eq!(first("#![feature(cfg_overflow_checks)]\nfn main() {\n    let _ = cfg!(overflow_checks);\n}\n"), None, "enabled");
    assert_eq!(first("#[cfg(feature = \"version\")]\nfn f() {}\n#[cfg_attr(unix, doc = \"sanitize\")]\nfn main() {}\n"), None, "not gated");
}

#[test]
fn integer_literal_where_a_float_is_expected() {
    // (an unsuffixed integer literal is never a float: E0308 where a float is expected, E0277 for arithmetic with a
    // float, at the operator; each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    assert_eq!(first("fn main() {\n    let y: f64 = 2;\n    println!(\"{y}\");\n}\n"), e(2, 18, "mismatched types: expected `f64`, found integer"), "let");
    assert_eq!(first("fn g(x: f32) -> f32 { x }\nfn main() {\n    let z = g(3);\n    println!(\"{z}\");\n}\n"), e(3, 15, "mismatched types: expected `f32`, found integer"), "argument");
    assert_eq!(first("fn f(x: f32) -> f32 {\n    x + 100\n}\nfn main() {}\n"), e(2, 7, "cannot add `{integer}` to `f32` (E0277)"), "x + 100");
    assert_eq!(first("fn f(x: f64) -> f64 {\n    100 + x\n}\nfn main() {}\n"), e(2, 9, "cannot add `f64` to `{integer}` (E0277)"), "100 + x");
    assert_eq!(first("fn g(mut x: f64) -> f64 {\n    x += 1;\n    x\n}\nfn main() {}\n"), e(2, 7, "cannot add-assign `{integer}` to `f64` (E0277)"), "x += 1");
    // (a float literal, or one with a float suffix, is one)
    assert_eq!(first("fn main() {\n    let a: f64 = 2.0 + 1e3 + 2f64;\n    let b: f32 = 3.;\n    println!(\"{a} {b}\");\n}\n"), None, "floats");
}

#[test]
fn unsized_where_sized_is_needed() {
    // (E0277: an unsized type written where a Sized one is needed: an argument of std's containers or of a type of the
    // program's whose parameter does not say `?Sized`, an enum variant's field, a struct's field before the last; each
    // expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, t: &str| Some((l, c, format!("the size for values of type `{t}` cannot be known at compilation time (E0277)")));
    assert_eq!(first("fn iceman(c: Vec<[i32]>) {}\nfn main() {}\n"), e(1, 14, "[i32]"), "Vec");
    assert_eq!(first("trait Foo {}\nimpl Foo for Option<[u8]> {}\nfn main() {}\n"), e(2, 14, "[u8]"), "impl");
    assert_eq!(first("struct A<T>(T);\nstruct B(A<[u8]>);\nfn main() {}\n"), e(2, 10, "[u8]"), "a type of the program's");
    assert_eq!(first("enum E {\n    V([Box<E>]),\n}\nfn main() {}\n"), e(2, 7, "[Box<E>]"), "variant");
    assert_eq!(first("struct S<X: ?Sized> {\n    f1: X,\n    f2: isize,\n}\nfn main() {}\n"), e(2, 9, "X"), "field before the last");
    // (a parameter that says `?Sized`, std's that allow it, the last field)
    let ok = "struct W<T: ?Sized>(Box<T>);\nstruct P<T: ?Sized> {\n    a: u8,\n    b: T,\n}\nfn f(_: W<[u8]>, _: Box<str>, _: std::rc::Rc<dyn Fn()>, _: &P<str>) {}\nfn main() {}\n";
    assert_eq!(first(ok), None, "Sized");
}

#[test]
fn method_of_an_unbounded_type_parameter() {
    // (E0599: a method of a type parameter with no bounds but markers, in a fn nothing instantiates; each expected line
    // and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, m: &str| Some((l, c, format!("no method named `{m}` found for type parameter `T` in the current scope (E0599)")));
    assert_eq!(first("fn foo<T>(t: T) {\n    t.clone();\n}\nfn main() {}\n"), e(2, 7, "clone"), "clone");
    // (behind a reference: rustc names `&T`, zustc the parameter; the place is the same)
    assert_eq!(first("fn foo<T: Send + 'static>(x: &T) {\n    x.method();\n}\nfn main() {}\n").map(|d| (d.0, d.1)), Some((2, 7)), "behind a reference");
    // (a blanket impl's method, std's `into`, a where clause of the impl's)
    assert_eq!(first("trait Ext { fn ext(&self) {} }\nimpl<T> Ext for T {}\nfn foo<T>(t: T) -> u8 {\n    t.ext();\n    let _x: T = t.into();\n    0\n}\nfn main() {}\n"), None, "blanket");
    assert_eq!(
        first("trait Trait { fn method(self) -> isize; }\nstruct W<T> { field: T }\nimpl<'a, T> Trait for &'a W<T> where &'a T: Trait {\n    fn method(self) -> isize {\n        let r: &'a T = &self.field;\n        r.method()\n    }\n}\nfn main() {}\n"),
        None,
        "where clause"
    );
}

#[test]
fn attribute_paths_that_resolve_to_nothing() {
    // (E0433: an attribute written as a path whose first segment is no tool and no module, or a module's that has no
    // such attribute; each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, m: &str| Some((l, c, format!("{m} (E0433)")));
    assert_eq!(first("#[foo::bar]\nfn main() {}\n"), e(1, 3, "cannot find module or crate `foo` in this scope"), "unknown");
    assert_eq!(first("mod existent {}\n\n#[existent::nonexistent]\nfn main() {}\n"), e(3, 13, "cannot find `nonexistent` in `existent`"), "a module's");
    assert_eq!(first("mod rustfmt {}\n\n#[rustfmt::skip]\nfn main() {}\n"), e(3, 12, "cannot find `skip` in `rustfmt`"), "a module shadows a tool");
    // (a tool's attribute)
    assert_eq!(first("#[rustfmt::skip]\n#[allow(clippy::all)]\n#[diagnostic::on_unimplemented(message = \"x\")]\ntrait T {}\nfn main() {}\n"), None, "tools");
}

#[test]
fn local_where_a_constant_goes() {
    // (E0435: a local of a fn in a value a constant holds, or in an array's length; each expected line and column is
    // rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize| Some((l, c, "attempt to use a non-constant value in a constant (E0435)".to_string()));
    assert_eq!(first("fn main() {\n    let foo = 42u32;\n    const FOO: u32 = foo;\n}\n"), e(3, 22), "a const in a fn");
    assert_eq!(first("fn f(x: isize) {\n    static CHILD: isize = x + 1;\n}\nfn main() {}\n"), e(2, 27), "a static, a parameter");
    assert_eq!(first("struct P { v: u8 }\nimpl P {\n    fn get(&self) -> u8 {\n        static V: u8 = self.v;\n        V\n    }\n}\nfn main() {}\n"), e(4, 24), "self");
    assert_eq!(first("fn main() {\n    let n: usize = 0;\n    struct Foo;\n    impl Foo {\n        const N: usize = n;\n    }\n}\n"), e(5, 26), "an associated const");
    assert_eq!(first("fn main() {\n    let foo: isize = 100;\n    enum Stuff {\n        Bar = foo,\n    }\n}\n"), e(4, 15), "a discriminant");
    assert_eq!(first("fn main() {\n    let n = 3;\n    let _a = [0u8; n];\n}\n"), e(3, 20), "a repeat's length");
    assert_eq!(first("fn main() {\n    let n = 3;\n    let _a: [u8; n];\n}\n"), e(3, 18), "an array type's length");
    assert_eq!(first("const fn test_me<T>(a: usize) -> usize {\n    const { a }\n}\nfn main() {}\n"), e(2, 13), "an inline const in a generic fn");
    // (an item of the name, a `let` of the value's own, a `let` in a block already closed)
    assert_eq!(first("const FOO: u32 = 1;\nfn main() {\n    let x = 2;\n    const BAR: u32 = FOO + 1;\n    static Z: u32 = { let x = 3; x };\n    let _ = (x, BAR, Z);\n}\n"), None, "items and the value's own let");
    assert_eq!(first("fn main() {\n    {\n        let a = 1;\n        let _ = a;\n    }\n    const A: i32 = 2;\n    let _ = A;\n}\n"), None, "a closed block's let");
}

#[test]
fn errors_in_a_fn_written_in_another() {
    // (a fn written inside another one is checked hoisted out of it: the type errors that hold wherever it is are
    // reported where it was written; each expected line (and column, where given) is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let at = |src: &str| first(src).map(|d| (d.0, d.1));
    assert_eq!(
        first("fn main() {\n    fn g(n: usize) {\n        let _x = [0; n];\n    }\n    g(1);\n}\n"),
        Some((3, 22, "attempt to use a non-constant value in a constant (E0435)".to_string())),
        "E0435"
    );
    assert_eq!(at("unsafe fn f() {}\nfn main() {\n    fn g() {\n        f();\n    }\n    g();\n}\n"), Some((4, 9)), "E0133");
    assert_eq!(first("fn main() {\n    fn g() -> Missing {\n        loop {}\n    }\n}\n").map(|d| (d.0, d.2)), Some((2, "cannot find type `Missing`".to_string())), "E0412");
    // (E0023, rustc's wording: zustc points at the pattern's path, rustc at its fields)
    assert_eq!(
        first("enum E { A(u8, u8, u8), B }\nfn main() {\n    fn g(e: E) {\n        match e { E::A(a, b) => {}, _ => {} }\n    }\n}\n").map(|d| (d.0, d.2)),
        Some((4, "this pattern has 2 fields, but the corresponding tuple variant has 3 fields (E0023)".to_string())),
        "E0023 of a variant"
    );
    assert_eq!(
        first("struct S(u8, u8);\nfn main() {\n    let S(x) = S(1, 2);\n}\n").map(|d| (d.0, d.2)),
        Some((3, "this pattern has 1 field, but the corresponding tuple struct has 2 fields (E0023)".to_string())),
        "E0023 of a struct"
    );
    // (a tuple pattern of a unit variant (E0532) or a struct variant (E0164), at its path)
    assert_eq!(
        first("enum C { A, B(u8) }\nfn g(c: C) { if let C::A(..) = c {} }\nfn main() {}\n"),
        Some((2, 21, "expected tuple struct or tuple variant, found unit variant `C::A` (E0532)".to_string())),
        "E0532"
    );
    assert_eq!(
        first("enum C { D { x: u8 }, E }\nfn g(c: C) { match c { C::D(x) => {}, _ => {} } }\nfn main() {}\n"),
        Some((2, 24, "expected tuple struct or tuple variant, found struct variant `C::D` (E0164)".to_string())),
        "E0164"
    );
    assert_eq!(
        first("use C::D;\nenum C { D { x: u8 }, A }\nfn g(c: C) { match c { D(x) => {}, _ => {} } }\nfn main() {}\n"),
        Some((3, 24, "cannot find tuple struct or tuple variant `D` in this scope (E0532)".to_string())),
        "a struct variant by its name alone"
    );
    // (`Self` of the impl around it, which rustc takes from an outer item with a warning)
    assert_eq!(first("struct S0(usize);\nimpl S0 {\n    fn foo() {\n        fn bar() -> S0 {\n            Self(0)\n        }\n    }\n}\nfn main() {}\n"), None, "Self");
}

#[test]
fn diff_markers_and_mismatched_delimiters() {
    // (rustc 1.100's lexer and parser errors on the same source: a merge's diff marker at its line's first column; a
    // closing delimiter that does not close the innermost open one at its line, where rustc labels it)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let marker = |l: usize| Some((l, 1, "encountered diff marker".to_string()));
    assert_eq!(first("fn main() {\n<<<<<<< HEAD\n    let _a = 1;\n=======\n    let _b = 2;\n>>>>>>> branch\n}\n"), marker(2), "in a body");
    assert_eq!(first("struct S {\n<<<<<<< HEAD\n    x: u8,\n=======\n    y: u8,\n>>>>>>> branch\n}\nfn main() {}\n"), marker(2), "in a struct");
    assert_eq!(first("use std::{\n<<<<<<< HEAD\n    fmt,\n=======\n    io,\n>>>>>>> branch\n};\nfn main() {}\n"), marker(2), "in a use tree");
    // (not in a string or a comment)
    assert_eq!(first("fn main() {\n    let _s = \"\n<<<<<<< HEAD\n\";\n    /*\n<<<<<<< HEAD\n    */\n}\n"), None, "in a string");
    let mismatch = |src: &str| first(src).map(|d| (d.0, d.2));
    assert_eq!(mismatch("impl A {\n    fn b(self>\n}\n\nfn main() {}\n"), Some((3, "mismatched closing delimiter: `}`".to_string())), "brace for a paren");
    assert_eq!(
        mismatch("trait Foo {\n    fn bar() {\n        let x = foo();\n    )\n}\nfn main() {}\n"),
        Some((4, "mismatched closing delimiter: `)`".to_string())),
        "paren for a brace"
    );
    // (a closing delimiter none open matches is skipped; the one left over with none open is "unexpected", in place of
    // the mismatch)
    assert_eq!(
        mismatch("fn main() {\n    if 1 < 2 {\n        let _a = vec!];\n    }\n}\n"),
        Some((5, "unexpected closing delimiter: `}`".to_string())),
        "unexpected"
    );
    // (an unclosed one at the end is the lexer's other error, before a diff marker)
    assert_eq!(first("mod tests {\n<<<<<<< HEAD\n    fn a() {\n=======\n    fn b() {\n>>>>>>> x\n    }\n}\n").map(|d| d.2), Some("this file contains an unclosed delimiter".to_string()), "unclosed");
}

#[test]
fn unnamed_imports_atomic_orderings_and_variant_bindings() {
    // (E0431, invalid_atomic_ordering and bindings_with_variant_name (E0170); each expected line and column is
    // rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let unnamed = |l: usize, c: usize| Some((l, c, "imports need to be explicitly named".to_string()));
    assert_eq!(first("use {self};\nfn main() {}\n"), unnamed(1, 6), "use {{self}}");
    assert_eq!(first("use self;\nfn main() {}\n"), unnamed(1, 5), "use self");
    assert_eq!(first("use crate::{self};\nfn main() {}\n"), unnamed(1, 13), "crate");
    // (a module's `self`, one with a name, `use ::{self}` (another error))
    assert_eq!(first("use std::fmt::{self, Write};\nuse crate::{self as y};\nfn main() {}\n"), None, "named");
    assert_eq!(
        first("use std::sync::atomic::{AtomicUsize, Ordering};\nfn main() {\n    let x = AtomicUsize::new(0);\n    x.store(1, Ordering::Acquire);\n}\n"),
        Some((4, 16, "atomic stores cannot have `Acquire` or `AcqRel` ordering".to_string())),
        "store"
    );
    assert_eq!(
        first("use std::sync::atomic::{AtomicI32, Ordering};\nfn main() {\n    let x = AtomicI32::new(0);\n    let _ = x.compare_exchange(0, 1, Ordering::SeqCst, Ordering::AcqRel);\n}\n"),
        Some((4, 56, "`compare_exchange`'s failure ordering may not be `Release` or `AcqRel`, since a failed `compare_exchange` does not result in a write".to_string())),
        "compare_exchange"
    );
    assert_eq!(
        first("use std::sync::atomic::{AtomicBool, Ordering};\nfn main() {\n    let x = AtomicBool::new(true);\n    let _ = x.load(Ordering::Acquire);\n    x.store(false, Ordering::Release);\n}\n"),
        None,
        "orderings it can have"
    );
    assert_eq!(
        first("enum E { A, B }\nfn f(e: E) -> u8 {\n    match e {\n        A => 1,\n    }\n}\nfn main() {}\n"),
        Some((4, 9, "pattern binding `A` is named the same as one of the variants of the type `E` (E0170)".to_string())),
        "a variant's name"
    );
    // (allowed by the crate, or the variants in scope by a `use`)
    assert_eq!(first("#![allow(bindings_with_variant_name)]\nenum E { A, B }\nfn f(e: E) -> u8 {\n    match e {\n        A => 1,\n    }\n}\nfn main() {}\n"), None, "allowed");
    assert_eq!(first("mod m {\n    pub enum E { A, B }\n}\nuse m::E::*;\nfn f(e: m::E) -> u8 {\n    match e {\n        A => 1,\n        B => 2,\n    }\n}\nfn main() {}\n"), None, "imported");
}

#[test]
fn stricter_bounds_than_the_trait() {
    // (E0276: an impl's method whose own type parameter has a bound the trait's method does not give; each expected
    // line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize| Some((l, c, "impl has stricter requirements than trait (E0276)".to_string()));
    assert_eq!(first("trait Foo {\n    fn foo<T>(x: T);\n}\nimpl Foo for bool {\n    fn foo<T>(x: T) where T: Copy {}\n}\nfn main() {}\n"), e(5, 30), "a where clause");
    assert_eq!(
        first("trait A {}\ntrait B: A {}\ntrait Foo {\n    fn f<T: A>(&self);\n    fn g<T: Eq>(&self);\n}\nimpl Foo for u8 {\n    fn f<T: A>(&self) {}\n    fn g<T: Ord>(&self) {}\n}\nfn main() {}\n"),
        e(9, 13),
        "Ord where the trait says Eq"
    );
    // (the trait's bounds' supertraits, and fewer bounds than the trait's)
    assert_eq!(first("trait Foo {\n    fn f<T: Ord + Copy>(&self);\n}\nimpl Foo for u8 {\n    fn f<T: Eq + Clone + PartialOrd>(&self) {}\n}\nfn main() {}\n"), None, "supertraits");
    assert_eq!(first("trait A {}\ntrait B: A {}\ntrait Foo {\n    fn f<T: B>(&self);\n}\nimpl Foo for u8 {\n    fn f<T: A>(&self) {}\n}\nfn main() {}\n"), None, "a supertrait of the program's");
    // (#264: a parameter the impl leaves Sized where the trait's is `?Sized`, at the parameter, or at its `Sized`
    // bound, after a bound of another trait; not where the impl's `?Sized` is in its where clause, nor where a bound
    // of the trait's has Sized for a supertrait. Each expected line and column is rustc 1.97's)
    let w = "use std::fmt;\ntrait Foo {\n    fn f<W: fmt::Write + ?Sized>(&self, w: &mut W);\n}\nimpl Foo for u8 {\n";
    assert_eq!(first(&format!("{w}    fn f<W: fmt::Write>(&self, w: &mut W) {{}}\n}}\nfn main() {{}}\n")), e(6, 10), "left Sized");
    assert_eq!(first(&format!("{w}    fn f<W: std::fmt::Write + Sized>(&self, w: &mut W) {{}}\n}}\nfn main() {{}}\n")), e(6, 31), "a Sized bound");
    assert_eq!(first(&format!("{w}    fn f<W: fmt::Debug>(&self, w: &mut W) {{}}\n}}\nfn main() {{}}\n")), e(6, 13), "another bound first");
    assert_eq!(
        first("trait Foo {\n    fn f<'a, T: ?Sized, const N: usize, U: ?Sized>(&self, t: &'a T, u: &U);\n}\nimpl Foo for u8 {\n    fn f<'a, T: ?Sized, const N: usize, U>(&self, t: &'a T, u: &U) {}\n}\nfn main() {}\n"),
        e(5, 41),
        "past a lifetime and a const"
    );
    assert_eq!(
        first("use std::fmt;\ntrait Foo {\n    fn f<W>(&self, w: &mut W) where W: ?Sized + fmt::Write;\n    fn g<T: Clone + ?Sized>(&self, t: &T);\n}\nimpl Foo for u8 {\n    fn f<W: ?Sized>(&self, w: &mut W) where W: core::fmt::Write {}\n    fn g<T: Clone>(&self, t: &T) {}\n}\nfn main() {}\n"),
        None,
        "where clauses, and Clone's Sized"
    );
    assert_eq!(first("trait B: Sized {}\ntrait Foo {\n    fn f<T: B + ?Sized>(&self, t: &T);\n}\nimpl Foo for u8 {\n    fn f<T: B>(&self, t: &T) {}\n}\nfn main() {}\n"), None, "a supertrait Sized");
    // (a trait's where clause's `Self: ..` bounds are its supertraits too; its parameters' are not)
    assert_eq!(first("trait B: Send where Self: Sized {}\ntrait Foo {\n    fn f<T: B + ?Sized>(&self, t: &T);\n}\nimpl Foo for u8 {\n    fn f<T: B>(&self, t: &T) {}\n}\nfn main() {}\n"), None, "Sized by `where Self: Sized`");
    assert_eq!(first("trait A {}\ntrait B where Self: A + Clone {}\ntrait Foo {\n    fn f<U: B>(&self);\n}\nimpl Foo for u8 {\n    fn f<U: Clone + A>(&self) {}\n}\nfn main() {}\n"), None, "supertraits by `where Self:`");
    assert_eq!(first("trait C<T>: Send where T: Sized {}\ntrait Foo {\n    fn f<U: C<u8> + ?Sized>(&self, u: &U);\n}\nimpl Foo for u8 {\n    fn f<U: C<u8>>(&self, u: &U) {}\n}\nfn main() {}\n"), e(6, 10), "a parameter's Sized");
    assert_eq!(first("trait B<T> where T: Clone {}\ntrait Foo {\n    fn f<U: B<u8>>(&self);\n}\nimpl Foo for u8 {\n    fn f<U: B<u8> + Clone>(&self) {}\n}\nfn main() {}\n"), e(6, 21), "a parameter's bound");
    // (#264: by the trait a path names: `io::Write` is not `fmt::Write`)
    assert_eq!(first("use std::fmt;\ntrait Foo {\n    fn f<W: fmt::Write>(&self, w: W);\n}\nimpl Foo for u8 {\n    fn f<W: std::io::Write>(&self, w: W) {}\n}\nfn main() {}\n"), e(6, 13), "io's Write");
}

#[test]
fn duplicate_items_in_an_impl() {
    // (E0201 in a trait's impl, E0592 in an inherent one: the second item of a name in one namespace, at its start;
    // each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(
        first("struct Foo;\nimpl Foo {\n    const bar: bool = true;\n    fn bar() {}\n}\nfn main() {}\n"),
        Some((4, 5, "duplicate definitions with name `bar` (E0592)".to_string())),
        "a const and a fn"
    );
    assert_eq!(
        first("trait Bar { fn bar(&self) -> isize; }\nstruct Foo;\nimpl Bar for Foo {\n    fn bar(&self) -> isize { 1 }\n    fn bar(&self) -> isize { 2 }\n}\nfn main() {}\n"),
        Some((5, 5, "duplicate definitions with name `bar`: (E0201)".to_string())),
        "two fns of a trait's impl"
    );
    assert_eq!(
        first("trait Foo { type Bar; }\nstruct Baz;\nimpl Foo for Baz {\n    type Bar = i16;\n    type Bar = u16;\n}\nfn main() {}\n"),
        Some((5, 5, "duplicate definitions with name `Bar`: (E0201)".to_string())),
        "two types"
    );
    // (a `const fn` is a fn; items of other names)
    assert_eq!(first("struct S;\nimpl S {\n    const fn f() {}\n    const F: u8 = 0;\n}\nimpl S {\n    fn g() {}\n}\nfn main() {}\n"), None, "no duplicate");
}

#[test]
fn into_alias_preserves_nested_reference_mutability() {
    let src = r#"
struct W<T>(T);
type Target = W<&'static mut u8>;
impl From<()> for W<&'static u8> {
    fn from(_: ()) -> Self { W(&3) }
}
fn take(_: impl Into<Target>) {}
fn main() { take(()); }
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(src);
    assert!(errors.iter().any(|d| d.msg.contains("Into<Target>")), "{errors:?}");
    let legal = src.replace("W<&'static mut u8>", "W<&'static u8>");
    let errors = session.check(&legal);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn trait_bounds_that_name_no_trait_in_scope() {
    // (E0405 / E0404 at a fn's bound; each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, n: &str, code: &str| Some((l, c, format!("cannot find trait `{n}` in this scope ({code})")));
    assert_eq!(first("fn f<T: Nope>(_x: T) {}\nfn main() {}\n"), e(1, 9, "Nope", "E0405"), "inline");
    assert_eq!(first("fn f<T>(_x: T) where T: Nope {}\nfn main() {}\n"), e(1, 25, "Nope", "E0405"), "where clause");
    assert_eq!(first("fn f(_x: impl Nope) {}\nfn main() {}\n"), e(1, 15, "Nope", "E0405"), "impl Trait");
    // (std's traits outside its prelude, not imported: E0404 for the ones with a derive macro of the name)
    assert_eq!(
        first("fn foobar<T: Debug>(_x: T) {}\nfn main() {}\n"),
        Some((1, 14, "expected trait, found derive macro `Debug` (E0404)".to_owned())),
        "Debug"
    );
    assert_eq!(first("fn g(_x: impl Display) {}\nfn main() {}\n"), e(1, 15, "Display", "E0405"), "Display");
    // (imported, by a path, a derive)
    assert_eq!(first("use std::fmt::Debug;\nfn f<T: Debug>(_x: T) {}\nfn main() {}\n"), None, "imported");
    assert_eq!(first("use std::fmt;\nfn f<T: fmt::Debug + Clone>(_x: T) {}\n#[derive(Debug)]\nstruct S;\nfn main() {}\n"), None, "a path and a derive");
}

#[test]
fn trait_names_on_projected_where_bounds() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    let cases = [
        ("trait Source { type Value; }\nfn f<T: Source>() where T::Value: Missing {}\nfn main() {}",
            2, "cannot find trait `Missing` in this scope (E0405)"),
        ("trait Source { type Value; }\nstruct S<T: Source> where T::Value: String { value: T }\nfn main() {}",
            2, "expected trait, found struct `String` (E0404)"),
        ("trait Source { type Value; }\ntype Value = u8;\nfn f<T: Source>() where T::Value: Value {}\nfn main() {}",
            3, "expected trait, found type alias `Value` (E0404)"),
        ("use std::io::Read;\nfn f<T: Read, Read>() {}\nfn main() {}",
            2, "expected trait, found type parameter `Read` (E0404)"),
    ];
    for (source, line, message) in cases {
        let diagnostics = check(source);
        assert_eq!(diagnostics.first().map(|diagnostic| (diagnostic.line, diagnostic.msg.as_str())), Some((line, message)), "{diagnostics:?}");
    }
    let valid = "use std::fmt::Debug;\ntrait Source { type Value; }\nfn f<T: Source>() where T::Value: Debug {}\nstruct S<T>(T);\nimpl<T: Source> S<T> { fn f<Source>(_: Source) {} }\nfn main() {}";
    let diagnostics = check(valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let prefix = "trait Source { type Value; }\n";
    let positions = [
        ("struct S<T: Source> where T::Value: u8 { value: T }\nfn main() {}", 2, 37, "expected trait, found builtin type `u8` (E0404)"),
        ("fn main() {\n    struct Local<T: Source> where T::Value: Missing { value: T }\n}", 3, 45, "cannot find trait `Missing` in this scope (E0405)"),
        ("struct Sé<T: Source> where T::Value: Missing { value: T }\nfn main() {}", 2, 38, "cannot find trait `Missing` in this scope (E0405)"),
        ("fn f<T: Source, U>()\nwhere T::Value: Missing,\n      U: AlsoMissing,\n{}\nfn main() {}", 3, 17, "cannot find trait `Missing` in this scope (E0405)"),
        ("fn f<T: Source>() /* { */ where T::Value: Missing {}\nfn main() {}", 2, 43, "cannot find trait `Missing` in this scope (E0405)"),
    ];
    for (source, line, column, message) in positions {
        let diagnostics = check(&format!("{prefix}{source}"));
        assert_eq!(diagnostics.first().map(|d| (d.line, d.col, d.msg.as_str())), Some((line, column, message)), "{diagnostics:?}");
    }
    let source = format!("{prefix}struct S<T: Source> where T::Value: AsyncFn() + AsyncFnMut() + AsyncFnOnce() {{ value: T }}\nfn main() {{}}");
    let diagnostics = Session::new(Options { jobs: 1, edition: 2024, ..Options::default() }).check(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn unstable_items_of_std() {
    // (E0658 of a `use` of an unstable item of std's; each expected line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, f: &str| Some((l, c, format!("use of unstable library feature `{f}` (E0658)")));
    assert_eq!(first("use std::ops::FnPtr;\nfn main() {}\n"), e(1, 5, "fn_static"), "a path");
    assert_eq!(first("use std::marker::{Copy, Reborrow};\nfn main() {}\n"), e(1, 25, "reborrow"), "a braced list");
    assert_eq!(first("use core::io::ErrorKind;\nfn main() {}\n"), e(1, 11, "core_io"), "core::io");
    assert_eq!(first("#[allow(unused_imports)] use core::unicode::UNICODE_VERSION;\nfn main() {}\n"), e(1, 30, "unicode_internals"), "after attributes");
    assert_eq!(
        first("use std::intrinsics;\nfn main() {}\n").map(|d| (d.0, d.1)),
        Some((1, 5)),
        "intrinsics"
    );
    // (a stable item of the module, the feature enabled)
    assert_eq!(first("use std::intrinsics::transmute;\nfn main() {}\n"), None, "a stable item");
    assert_eq!(first("#![feature(reborrow)]\nuse std::marker::Reborrow;\nfn main() {}\n"), None, "enabled");
}

#[test]
fn calls_of_the_fn_traits_methods() {
    // (E0658: `call` / `call_mut` / `call_once` of a closure or an `F: Fn..` parameter need `fn_traits`; each expected
    // line and column is rustc 1.100's on the same source)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize| Some((l, c, "use of unstable library feature `fn_traits` (E0658)".to_string()));
    assert_eq!(first("fn main() {\n    let f = || ();\n    f.call(());\n}\n"), e(3, 7), "a closure's method");
    assert_eq!(first("fn main() {\n    let f = || ();\n    Fn::call(&f, ());\n}\n"), e(3, 5), "by its trait's path");
    assert_eq!(first("fn foo<F: Fn()>(mut f: F) {\n    f.call_mut(());\n}\nfn main() {}\n"), e(2, 7), "a parameter's");
    // (the feature enabled (zustc does not call a closure's `call` yet: another error, not this one); a method of the
    // program's of the name)
    assert_ne!(first("#![feature(fn_traits)]\nfn main() {\n    let f = || ();\n    f.call(());\n}\n").map(|d| d.2), e(4, 7).map(|d| d.2), "enabled");
    assert_eq!(first("trait Call { fn call(&self, _x: ()) {} }\nimpl Call for u8 {}\nfn main() {\n    1u8.call(());\n}\n"), None, "the program's");
    assert_eq!(first("trait FnLike { fn call(&self); }\nfn c<F: FnLike>(f: F) {\n    f.call();\n}\nfn main() {}\n"), None, "a trait of the program's named Fn..");
    let wrapper = r#"
struct Guard<F>(F);
impl<F: FnOnce() -> u32> Guard<F> {
    fn call(self) -> u32 { self.0() }
}
fn main() {
    let guard = Guard(|| 31);
    assert_eq!(guard.call(), 31);
}
"#;
    assert_eq!(first(wrapper), None, "an inherent method of a closure wrapper");
    let handlers = r#"
        trait Handler { fn call(self) -> u8; }
        impl<F: FnOnce() -> u8> Handler for F {
            fn call(self) -> u8 { self() }
        }
        fn named<H: Handler>(handler: H) -> u8 { handler.call() }
        fn opaque(handler: impl Handler) -> u8 { handler.call() }
        fn main() {
            assert_eq!(named(|| 6u8), 6u8);
            assert_eq!(opaque(|| 7u8), 7u8);
        }
    "#;
    assert_eq!(first(handlers), None, "a program trait used with a closure");
    assert_eq!(
        first("fn invoke(f: impl Fn()) { f.call(()); }\nfn main() { invoke(|| ()); }"), e(1, 29),
        "an unstable method of an argument-position impl Fn",
    );
    let callable = "trait Callable where Self: Fn() {}\nimpl<F: Fn()> Callable for F {}\nfn invoke<F: Callable>(f: F) { f.call(()); }\nfn main() { invoke(|| ()); }";
    assert_eq!(first(callable), e(3, 34), "a Fn bound inherited through where Self");
}

#[test]
fn malformed_link_attributes() {
    // (`link_name` takes `= "name"`, `link_ordinal` an integer: E0539, at the attribute's line as rustc 1.100)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(first("#[link_name]\nextern \"C\" {\n    fn bar() -> u32;\n}\nfn main() {}\n"), Some((1, "malformed `link_name` attribute input".to_string())), "link_name");
    assert_eq!(first("extern \"C\" {\n    #[link_ordinal(\"x\")]\n    fn foo();\n}\nfn main() {}\n"), Some((2, "malformed `link_ordinal` attribute input".to_string())), "link_ordinal");
    assert_eq!(first("extern \"C\" {\n    #[link_name = \"foo\"]\n    fn bar();\n}\n#[export_name = \"x\"]\npub fn f() {}\nfn main() {}\n"), None, "well formed");
}

#[test]
fn derived_fields_respect_container_trait_bounds() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (invalid, diagnostic) in [
        ("#[derive(Clone)] struct Outer(Vec<Option<Missing>>);", "Missing: Clone"),
        ("#[derive(Default)] struct Outer(Missing);", "Missing: Default"),
        ("#[derive(PartialEq)] struct Outer(std::rc::Rc<dyn Fn()>);", "E0369"),
    ] {
        let errors = check(&format!("struct Missing;\n{invalid}\nfn main() {{}}"));
        assert!(errors.iter().any(|error| error.line == 2 && error.msg.contains(diagnostic)), "{invalid}\n{errors:?}");
    }
    for valid in [
        "#[derive(Clone)] struct Outer(std::rc::Rc<Missing>);",
        "#[derive(Default)] struct Outer(Option<Missing>);",
        "#[derive(Default)] struct Outer([Missing; 0]);",
        "#[derive(Default)] enum Outer { #[default] Empty, Occupied(Missing) }",
    ] {
        let errors = check(&format!("struct Missing;\n{valid}\nfn main() {{}}"));
        assert!(errors.is_empty(), "{valid}\n{errors:?}");
    }
}

#[test]
fn derive_on_an_item_of_another_kind() {
    // (E0774: a derive is a struct's, an enum's or a union's; at the attribute's line as rustc 1.100)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize| Some((l, "`derive` may only be applied to `struct`s, `enum`s and `union`s (E0774)".to_string()));
    assert_eq!(first("trait Foo {\n    #[derive(Clone)]\n    type Bar;\n}\nfn main() {}\n"), e(2), "a trait's item");
    assert_eq!(first("#[derive(Debug)]\nfn f() {}\nfn main() {}\n"), e(1), "a fn");
    assert_eq!(first("extern \"C\" {\n    #[derive(Copy)]\n    fn f();\n}\nfn main() {}\n"), e(2), "an extern block's item");
    assert_eq!(first("#[derive(Clone, Copy)]\nunion U { f: i32 }\n#[derive(Debug)]\nenum E {}\nfn main() {}\n"), None, "a union and an enum");
}

#[test]
fn item_declarations_rustc_rejects() {
    // (E0646, E0128, E0109, E0116, E0091, E0130, E0118, E0229, E0040: errors of an item's own declaration or a call, at the lines rustc 1.100
    // reports them)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(first("fn main() where (): Copy {}\n"), e(1, "`main` function is not allowed to have a `where` clause (E0646)"), "main's where clause");
    let fwd = "generic parameter defaults cannot reference parameters before they are declared (E0128)";
    assert_eq!(first("struct Foo<T = U, U = ()> {\n    a: T,\n    b: U,\n}\nfn main() {}\n"), e(1, fwd), "a later parameter");
    assert_eq!(first("pub struct Foo<Bar = Bar>(Bar);\nfn main() {}\n"), e(1, fwd), "the parameter itself");
    assert_eq!(first("struct Foo<T, U = Vec<T>>(T, U);\nfn main() {}\n"), None, "an earlier parameter");
    assert_eq!(first("type X = u32<i32>;\nfn main() {}\n"), e(1, "type arguments are not allowed on builtin type `u32` (E0109)"), "a builtin type");
    assert_eq!(first("type X = u32<'static>;\nfn main() {}\n"), e(1, "lifetime arguments are not allowed on builtin type `u32` (E0109)"), "a builtin type's lifetime");
    assert_eq!(first("fn is_copy<T: ::std::marker<i32>::Copy>() {}\nfn main() {}\n"), e(1, "type arguments are not allowed on module `marker` (E0109)"), "a module of std");
    let foreign = "cannot define inherent `impl` for a type outside of the crate where the type is defined (E0116)";
    assert_eq!(first("impl Vec<u8> {}\nfn main() {}\n"), e(1, foreign), "a type of std");
    assert_eq!(first("use std::rc::Rc;\npub struct Foo;\npub type Function = Rc<Foo>;\nimpl Function {}\nfn main() {}\n"), e(4, foreign), "through an alias");
    assert_eq!(first("struct Vec<T>(T);\nimpl<T> Vec<T> {\n    fn get(&self) -> &T {\n        &self.0\n    }\n}\nfn main() {}\n"), None, "the crate's own type of that name");
    assert_eq!(first("type Foo<T> = u32;\nfn main() {}\n"), e(1, "type parameter `T` is never used (E0091)"), "an unused parameter");
    assert_eq!(first("type Foo<\n    Unused\n> = u8;\nfn main() {}\n"), e(2, "type parameter `Unused` is never used (E0091)"), "at the parameter's line");
    assert_eq!(first("fn main() {\n    type E<T> = u8;\n}\n"), e(2, "type parameter `T` is never used (E0091)"), "in a fn body");
    assert_eq!(first("type Foo<'a, T: 'a, const N: usize> = [&'a T; 2];\nfn main() {}\n"), None, "lifetimes and consts may go unused");
    let pat = "patterns aren't allowed in foreign function declarations (E0130)";
    assert_eq!(first("extern \"C\" {\n    fn foo((a, b): (u32, u32));\n}\nfn main() {}\n"), e(2, pat), "a tuple pattern");
    assert_eq!(first("extern \"C\" {\n    fn foo(mut a: u32);\n}\nfn main() {}\n"), e(2, pat), "a `mut` binding");
    assert_eq!(first("extern \"C\" {\n    fn foo(a: usize, _: u8);\n}\nfn main() {}\n"), None, "names and `_`");
    assert_eq!(first("impl<T> T {\n    fn get(&self) {}\n}\nfn main() {}\n"), e(1, "no nominal type found for inherent implementation (E0118)"), "a type parameter");
    assert_eq!(first("type A<T> = B;\ntype B = _;\nfn main() {}\n").map(|d| d.0), Some(2), "an alias of an alias rustc rejects");
    let cons = "associated item constraints are not allowed here (E0229)";
    assert_eq!(first("trait A {}\nstruct Foo;\npub trait D {\n    fn f<T>(self)\n        where T<Bogus = Foo>: A;\n}\nfn main() {}\n"), e(5, cons), "on a type parameter");
    assert_eq!(first("trait Foo {\n    type A;\n}\nstruct Bar;\nfn baz<I: Foo>(x: &<I as Foo<A = Bar>>::A) {}\nfn main() {}\n"), e(5, cons), "in a qualified path");
    assert_eq!(first("fn f<I: Iterator<Item = u8>>(i: I) where I: Clone {}\nfn main() {}\n"), None, "in a bound");
    let dtor = "explicit use of destructor method (E0040)";
    let foo = "struct Foo;\nimpl Drop for Foo {\n    fn drop(&mut self) {}\n}\n";
    assert_eq!(first(&format!("{foo}fn main() {{\n    let mut x = Foo;\n    x.drop();\n}}\n")), e(7, dtor), "a method call");
    assert_eq!(first(&format!("{foo}fn main() {{\n    Drop::drop(&mut Foo);\n}}\n")), e(6, dtor), "a path call");
    assert_eq!(first(&format!("{foo}fn main() {{\n    let x = Foo;\n    drop(x);\n}}\n")), None, "std's drop");
}

#[test]
fn returns_ranges_and_receivers_rustc_rejects() {
    // (E0572, E0586, E0185 / E0186, at the lines rustc 1.100 reports them)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    let ret = "return statement outside of function body (E0572)";
    assert_eq!(first("const FOO: u32 = return 0;\nfn main() {}\n"), e(1, ret), "a const's value");
    assert_eq!(first("const X: () = {\n    return;\n};\nfn main() {}\n"), e(2, ret), "a const's block");
    assert_eq!(first("enum Bug {\n    V1 = return [0][0],\n}\nfn main() {}\n"), e(2, ret), "a discriminant");
    assert_eq!(first("fn main() {\n    [(); return];\n}\n"), e(2, ret), "a repeat's length");
    assert_eq!(first("const F: fn() -> u8 = || { return 1; };\nconst G: u8 = { const fn g() -> u8 { return 2; } g() };\nfn main() {}\n"), None, "a closure's or a fn's body in a const");
    let no_end = "inclusive range with no end (E0586)";
    assert_eq!(first("fn main() {\n    let v = [1, 2, 3];\n    let x = &v[1..=];\n}\n"), e(3, no_end), "an index");
    assert_eq!(first("fn main() {\n    for _ in 1..= {}\n}\n"), e(2, no_end), "a for loop's head");
    assert_eq!(first("fn main() {\n    match 3u8 {\n        0..= => {}\n        _ => {}\n    }\n}\n"), e(3, no_end), "a pattern");
    assert_eq!(first("fn main() {\n    let v = [1, 2, 3];\n    let _ = &v[..=1];\n    let _ = &v[1..];\n}\n"), None, "ranges with an end or exclusive");
    let tr = "trait Foo {\n    fn foo();\n    fn bar(&self);\n}\nstruct Bar;\n";
    assert_eq!(first(&format!("{tr}impl Foo for Bar {{\n    fn foo(&self) {{}}\n    fn bar(&self) {{}}\n}}\nfn main() {{}}\n")), e(7, "method `foo` has a `&self` declaration in the impl, but not in the trait (E0185)"), "a receiver in the impl only");
    assert_eq!(first(&format!("{tr}impl Foo for Bar {{\n    fn foo() {{}}\n    fn bar() {{}}\n}}\nfn main() {{}}\n")), e(8, "method `bar` has a `&self` declaration in the trait, but not in the impl (E0186)"), "a receiver in the trait only");
}

#[test]
fn link_names_and_members_rustc_rejects() {
    // (E0454, E0459, E0648, E0437, E0438, at the lines rustc 1.100 reports them)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(first("#[export_name = \"\\0foo\"]\npub fn bar() {}\nfn main() {}\n"), e(1, "`export_name` may not contain null characters (E0648)"), "an export name's NUL");
    assert_eq!(first("#[export_name = \"\"]\npub fn bar() {}\nfn main() {}\n"), e(1, "`export_name` may not be empty"), "an empty export name");
    assert_eq!(first("#[link(name = \"\")]\nextern \"C\" {}\nfn main() {}\n"), e(1, "link name must not be empty (E0454)"), "an empty link name");
    assert_eq!(first("#[link(name = \"a\\0\")]\nextern \"C\" {}\nfn main() {}\n"), e(1, "link name may not contain null characters (E0648)"), "a link name's NUL");
    assert_eq!(first("extern \"C\" {\n    #[link_name = \"\"]\n    fn f();\n}\nfn main() {}\n"), e(2, "link name must not be empty (E0454)"), "an empty link_name");
    assert_eq!(first("#[link(kind = \"dylib\")]\nextern \"C\" {}\nfn main() {}\n"), e(1, "`#[link]` attribute requires a `name = \"string\"` argument (E0459)"), "a link with no name");
    assert_eq!(first("#[link(name = \"  \")]\nextern \"C\" {}\n#[export_name = \"  \"]\npub fn bar() {}\nfn main() {}\n"), None, "names of spaces");
    assert_eq!(first("trait Foo {}\nimpl Foo for i32 {\n    type Bar = bool;\n}\nfn main() {}\n"), e(3, "type `Bar` is not a member of trait `Foo` (E0437)"), "a type the trait does not declare");
    assert_eq!(first("trait Bar {}\nimpl Bar for i32 {\n    const BAR: bool = true;\n}\nfn main() {}\n"), e(3, "const `BAR` is not a member of trait `Bar` (E0438)"), "a const the trait does not declare");
    assert_eq!(first("trait Tr {\n    type A;\n    const C: u8;\n}\nimpl Tr for i32 {\n    type A = u8;\n    const C: u8 = 1;\n}\nstruct Counter;\nimpl Iterator for Counter {\n    type Item = u8;\n    fn next(&mut self) -> Option<u8> { None }\n}\nfn main() {}\n").map(|d| d.1.contains("not a member")), None, "declared members, a std trait");
    assert_eq!(first("trait Sealed {\n    #[doc(hidden)]\n    type Buffer: Copy;\n}\nimpl Sealed for u8 {\n    type Buffer = u8;\n}\nfn main() {}\n"), None, "a member with an attribute");
    assert_eq!(first("#[link(kind = \"wonderful_unicorn\")]\nextern \"C\" {}\nfn main() {}\n"), e(1, "malformed `link` attribute input"), "a kind rustc does not know, before the name");
    // (E0197, E0084, E0777, E0184)
    assert_eq!(first("struct Foo;\nunsafe impl Foo {}\nfn main() {}\n"), e(2, "inherent impls cannot be unsafe (E0197)"), "an unsafe inherent impl");
    assert_eq!(first("unsafe trait U {}\nstruct Foo;\nunsafe impl U for Foo {}\nfn main() {}\n"), None, "an unsafe trait's impl");
    assert_eq!(first("#[repr(i32)]\nenum Foo {}\nfn main() {}\n"), e(1, "unsupported representation for zero-variant enum (E0084)"), "a zero-variant enum's repr");
    assert_eq!(first("#[repr(i32)]\nenum Foo { A }\nenum Bar {}\nfn main() {}\n"), None, "an enum with a variant, one with no repr");
    assert_eq!(first("#[derive(\"Clone\")]\nstruct Foo;\nfn main() {}\n"), e(1, "expected path to a trait, found literal (E0777)"), "a literal in a derive");
    assert_eq!(first("#[derive(Copy, Clone)]\nstruct Foo;\nimpl Drop for Foo {\n    fn drop(&mut self) {}\n}\nfn main() {}\n"), e(2, "the trait `Copy` cannot be implemented for this type; the type has a destructor (E0184)"), "Copy and Drop");
}

#[test]
fn documented_associated_type_in_macro_expansion() {
    let src = r#"
macro_rules! members {
    () => {
        /// Error type.
        #[doc = "May contain a closing ] in its documentation."]
        type Error;
        fn make() -> Result<Self, Self::Error>;
    };
}
trait Fallible: Sized { members!(); }
struct W;
impl Fallible for W {
    type Error = u8;
    fn make() -> Result<Self, Self::Error> { Err(42) }
}
fn main() { assert_eq!(W::make().err(), Some(42)); }
"#;
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = s.check(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn elided_lifetimes_and_foreign_bodies() {
    // (E0726, and a fn with a body in an extern block, at the lines rustc 1.100 reports them)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    let lt = "implicit elided lifetime not allowed here (E0726)";
    assert_eq!(first("trait MyTrait {}\nstruct Foo<'a> {\n    x: &'a u32,\n}\nimpl MyTrait for Foo {}\nfn main() {}\n"), e(5, lt), "the self type's lifetime");
    assert_eq!(first("trait MyTrait<'a> {}\nimpl MyTrait for u32 {}\nfn main() {}\n"), e(2, lt), "the trait's lifetime");
    assert_eq!(first("struct HasLifetime<'a>(&'a bool);\nasync fn error(lt: HasLifetime) {\n    if *lt.0 {}\n}\nfn main() {}\n"), e(2, lt), "an async fn's parameter");
    assert_eq!(
        first("trait MyTrait<'a> {}\nstruct Foo<'a>(&'a u8);\nimpl<'a> MyTrait<'a> for Foo<'a> {}\nimpl MyTrait<'_> for &Foo<'_> {}\nfn no_error(x: Foo) -> u8 { *x.0 }\nfn main() {}\n"),
        None,
        "lifetimes written, and a plain fn's elided one"
    );
    assert_eq!(first("extern \"C\" {\n    fn foo() -> i32 {\n        0\n    }\n}\nfn main() {}\n"), e(2, "incorrect function inside `extern` block"), "a foreign fn with a body");
}

#[test]
fn impl_method_arity_is_checked_on_the_implementation() {
    let check = |src| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let invalid = [
        ("trait A { fn a(&self, x: u8); }\nimpl A for i32 {\n    fn a(\n        &self,\n    ) {}\n}\nfn main() {}", 4, "E0050"),
        ("trait A { fn a(); }\nimpl A for i32 {\n    fn a(&self) {}\n}\nfn main() {}", 3, "E0185"),
        ("trait A { fn a(&self); }\nimpl A for &i32 {\n    fn a() {}\n}\nfn main() {}", 3, "E0186"),
        ("trait A { fn a(&self) -> impl Sized; }\nimpl A for i32 {\n    fn a<T>(&self) {}\n}\nfn main() {}", 3, "E0049"),
        ("trait A { fn a<const N: usize>(); }\nimpl A for i32 {\n    fn a() {}\n}\nfn main() {}", 3, "E0049"),
    ];
    for (source, line, code) in invalid {
        let diagnostics = check(source);
        assert!(diagnostics.first().is_some_and(|d| d.line == line && d.msg.contains(code)), "{source}\n{diagnostics:?}");
    }
    let valid = "trait A { fn a<T, const N: usize>(&self, x: T); }\nimpl A for &i32 {\n    fn a<U, const M: usize>(&self, _: U) {}\n}\nfn main() {}";
    assert!(check(valid).is_empty());
}

#[test]
fn type_parameter_counts_against_the_trait() {
    // (E0049, at the impl's method as rustc 1.100)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(
        first("trait Foo {\n    fn foo<T: Default>(x: T) -> Self;\n}\nstruct Bar;\nimpl Foo for Bar {\n    fn foo(x: bool) -> Self { Bar }\n}\nfn main() {}\n"),
        e(6, "associated function `foo` has 0 type parameters but its trait declaration has 1 type parameter (E0049)"),
        "fewer"
    );
    assert_eq!(
        first("trait Fuzz {\n    fn fuzz<A: Default, B>(&self, x: A, y: B);\n}\nstruct Baz;\nimpl Fuzz for Baz {\n    fn fuzz(&self, x: bool, y: bool) {}\n}\nfn main() {}\n"),
        e(6, "method `fuzz` has 0 type parameters but its trait declaration has 2 type parameters (E0049)"),
        "a method"
    );
    assert_eq!(first("trait Foo {\n    fn foo<T: Default>(x: T) -> T;\n}\nstruct Bar;\nimpl Foo for Bar {\n    fn foo<U: Default>(x: U) -> U { x }\n}\nfn main() {}\n"), None, "the same count");
    assert_eq!(
        first("trait Foo {\n    fn foo<T>();\n}\nstruct Bar;\nimpl Foo for Bar {\n    fn foo<const N: u8>() {}\n}\nfn main() {}\n"),
        e(6, "associated function `foo` has an incompatible generic parameter for trait `Foo` (E0053)"),
        "the same count with an incompatible parameter kind"
    );
}

#[test]
fn item_errors_at_the_part_rustc_points_at() {
    // (E0072 at the type's name, E0746 at the return type, a fn's `static X: T;` at its line)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(first("#[derive(Hash)]\npub enum Elem {\n    A(Elem),\n}\nfn main() {}\n"), e(2, "recursive type `Elem` has infinite size"), "past the derive");
    assert_eq!(
        first("pub trait R {}\nfn create(_: &()) ->\n    dyn R\n{\n    unimplemented!()\n}\nfn main() {}\n"),
        e(3, "return type cannot be a trait object without pointer indirection (E0746)"),
        "the return type's line"
    );
    assert_eq!(first("fn foo() {\n    static symbol: [u32];\n}\nfn main() {}\n").map(|d| d.0), Some(2), "a static without a body in a fn");
}

#[test]
fn awaits_and_binders_where_rustc_points() {
    // (E0728 at the `await`; a `for<..>` binder as rustc's parser reads it)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(
        first("fn main() {\n    async {\n        let _ = 1;\n    }.await\n}\n"),
        Some((4, "`await` is only allowed inside `async` functions and blocks (E0728)".to_string())),
        "the `await`'s line, not the next token's"
    );
    assert_eq!(first("type A = for<'a:> fn();\ntype B = for<'a, 'b> fn();\nfn main() {}\n"), None, "a binder's lifetimes, an empty bound");
    assert_eq!(first("type A = for<,> fn();\nfn main() {}\n").map(|d| d.0), Some(1), "a comma alone");
    // (rustc rejects a binder's bounds and type parameters after parsing: a later syntax error comes first)
    assert_eq!(first("type A = for<'b, 'a: 'b> fn();\nfn main() {}\n"), Some((1, "bounds cannot be used in this context".to_string())), "a binder's bounds");
    assert_eq!(first("type D = for<'a, T> fn();\nfn main() {}\n"), Some((1, "only lifetime parameters can be used in this context".to_string())), "a binder's type parameter");
    assert_eq!(first("type A = for<'a: 'b> fn();\ntype B = for<,> fn();\nfn main() {}\n").map(|d| d.0), Some(2), "the later syntax error first");
}

#[test]
fn macro_fragments_and_unit_patterns() {
    // (a matcher's fragment specifier rustc does not know, E0533, at the lines rustc 1.100 reports them)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(first("macro_rules! test {\n    ($wrong:id) => {};\n}\nfn main() {}\n"), e(2, "invalid fragment specifier `id`"), "an unknown fragment");
    assert_eq!(
        first("macro_rules! m {\n    ($($x:expr),* ; $t:ty, $p:pat_param, $l:lifetime) => { $x:id };\n}\nfn main() {}\n"),
        None,
        "known fragments, and the transcriber's text"
    );
    assert_eq!(first("fn main() {\n    macro_rules! m {\n        ($x:guard) => {};\n    }\n}\n"), e(3, "`guard` fragments in macro are unstable (E0658)"), "a gated fragment");
    // (a `ty` fragment whose tokens begin a type that does not parse is an error of the call, as rustc's: no later
    // rule is tried. `?Sized` is a type, a bare trait object)
    assert_eq!(
        first("macro_rules! m {\n    ($ty:ty) => { compile_error!(\"whoops\"); };\n    (impl async) => {};\n}\nm!(impl async);\nfn main() {}\n"),
        e(5, "the tokens of `m!`'s `ty` fragment do not parse as a type"),
        "a `ty` that does not parse"
    );
    assert_eq!(first("macro_rules! m {\n    ($ty:ty) => {};\n    (?$t:path) => { compile_error!(\"no\"); };\n}\nm!(?Sized);\nfn main() {}\n"), None, "`?Sized` for a `ty`");
    // (also an item after a repetition's separator, and an array type with no length, as rustc rejects both)
    assert_eq!(
        first("macro_rules! m {\n    ($($t:ty),*) => {};\n    (u8, impl async) => {};\n}\nm!(u8, impl async);\nfn main() {}\n"),
        e(5, "the tokens of `m!`'s `ty` fragment do not parse as a type"),
        "a `ty` after a separator"
    );
    assert_eq!(
        first("macro_rules! m {\n    ($t:ty) => {};\n}\nm!([u8;]);\nfn main() {}\n"),
        e(4, "the tokens of `m!`'s `ty` fragment do not parse as a type"),
        "`[u8;]` for a `ty`"
    );
    assert_eq!(first("macro_rules! m {\n    ($t:ty) => {};\n}\nm!([u8; 2]);\nfn main() {}\n"), None, "`[u8; 2]` for a `ty`");
    // (a parenthesized bound and more: one `ty`, as rustc reads `(Debug) + Send`)
    assert_eq!(
        first("macro_rules! m {\n    ($t:ty) => {};\n    (($t:ty) + $u:ident) => { compile_error!(\"no\"); };\n}\nm!((std::fmt::Debug) + Send);\nfn main() {}\n"),
        None,
        "`(Debug) + Send` for a `ty`"
    );
    // (`<=` begins no type: the call takes the literal rule, as rustc's)
    assert_eq!(first("macro_rules! m {\n    ($t:ty ,) => { compile_error!(\"no\"); };\n    (<=) => {};\n}\nm!(<=);\nfn main() {}\n"), None, "`<=` for a `ty`");
    assert_eq!(first("pub mod break {\n}\nfn main() {}\n"), e(1, "expected identifier, found keyword `break`"), "a keyword for a module's name");
    assert_eq!(first("mod breaks {\n    pub fn f() {}\n}\nfn main() { breaks::f(); }\n"), None, "a name a keyword starts");
    assert_eq!(first("#![some_nonexistent_attribute]\nfn main() {}\n"), e(1, "cannot find attribute `some_nonexistent_attribute` in this scope"), "an unknown inner attribute");
    assert_eq!(first("#![allow(dead_code)]\n#![recursion_limit = \"256\"]\n#![no_implicit_prelude]\nfn main() {}\n").map(|d| d.1.contains("cannot find attribute")), None, "known inner attributes");
    assert_eq!(
        first("enum E {\n    T(i32),\n    S { s: i32 },\n}\nfn f(e: E) -> u8 {\n    match e {\n        E::T => 0,\n        _ => 1,\n    }\n}\nfn main() {}\n"),
        e(7, "expected unit struct, unit variant or constant, found tuple variant `E::T` (E0533)"),
        "a tuple variant as a path pattern"
    );
}

#[test]
fn names_defined_twice_in_one_item_or_by_macro_export() {
    // (E0428 of two variants, two foreign items, two `#[macro_export]` macros, as rustc 1.100)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, n: &str| Some((l, format!("the name `{n}` is defined multiple times (E0428)")));
    assert_eq!(first("enum E {\n    A,\n    B,\n    A,\n}\nfn main() {}\n"), e(4, "A"), "two variants");
    assert_eq!(first("fn main() {\n    enum E {\n        A,\n        A(u8),\n    }\n}\n"), e(4, "A"), "in a fn's enum");
    assert_eq!(first("extern \"C\" {\n    fn foo();\n    pub\n    fn foo();\n}\nfn main() {}\n"), e(3, "foo"), "two foreign fns, at the `pub`");
    assert_eq!(first("#[macro_export]\nmacro_rules! foo { () => {} }\n#[macro_export]\nmacro_rules! foo { () => {} }\nfn main() {}\n"), e(4, "foo"), "two exported macros");
    assert_eq!(first("macro_rules! foo { () => {} }\nmacro_rules! foo { () => {} }\nfn main() { foo!(); }\n"), None, "a macro shadowing one, neither exported");
}

#[test]
fn keyword_labels_and_limit_values() {
    // (rustc 1.100's `eat_label` and limit attributes, at their place)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let kw = |l: usize, c: usize| Some((l, c, "labels cannot use keyword names".to_string()));
    assert_eq!(first("fn main() {\n    'static: loop {}\n}\n"), kw(2, 5), "a label definition");
    assert_eq!(first("fn main() {\n    'a: loop {\n        break '_;\n    }\n}\n"), kw(3, 15), "at the `break`");
    assert_eq!(first("fn main() {\n    'a: loop {\n        continue 'while;\n    }\n}\n"), kw(3, 18), "at the `continue`");
    assert_eq!(first("fn main() {\n    'r#break: loop {\n        break 'r#break;\n    }\n    'a: while false { continue 'a; }\n}\n"), None, "a raw name, and an ordinary one");
    let lim = |l: usize| Some((l, 1, "`limit` must be a non-negative integer".to_string()));
    assert_eq!(first("#![recursion_limit = \"-1\"]\nfn main() {}\n"), lim(1), "a negative limit");
    assert_eq!(first("// a limit\n#![type_length_limit = \"\"]\nfn main() {}\n"), lim(2), "an empty one");
    assert_eq!(first("#![recursion_limit = \"99999999999999999999999\"]\nfn main() {}\n"), lim(1), "one too large");
    assert_eq!(first("#![recursion_limit = \"256\"]\nfn main() {}\n"), None, "a limit");
}

#[test]
fn generic_parameter_defaults_where_rustc_rejects_them() {
    // (rustc 1.100: a const parameter's default on a fn or an impl; a default before a parameter without one)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let here = |l: usize, c: usize| Some((l, c, "defaults for generic parameters are not allowed here".to_string()));
    let trail = |l: usize, c: usize| Some((l, c, "generic parameters with a default must be trailing".to_string()));
    assert_eq!(first("fn foo<const N: usize = 5>() {}\nfn main() {}\n"), here(1, 8), "a fn's, at the `const`");
    assert_eq!(first("struct Foo<const N: usize>;\nimpl<const N: usize = 1> Foo<N> {}\nfn main() {}\n"), here(2, 6), "an impl's");
    assert_eq!(first("struct S;\nimpl S {\n    fn f<const N: u8 = 1>() {}\n}\nfn main() {}\n"), here(3, 10), "a method's");
    assert_eq!(first("struct A<T = u32, const N: usize> {\n    arg: T,\n}\nfn main() {}\n"), trail(1, 10), "a type parameter's");
    assert_eq!(first("struct Foo<const N: u8 = 3, T>(T);\nfn main() {}\n"), trail(1, 18), "a const parameter's, at its name");
    assert_eq!(first("trait Tr<T = u8, U> { fn f(&self, u: U) -> T; }\nfn main() {}\n"), trail(1, 10), "a trait's");
    assert_eq!(first("struct P<'a, T = u8, const N: usize = 2>(&'a T);\nenum E<T, U = T> { A(T, U) }\nfn main() {}\n"), None, "trailing defaults");
    let forward = |l: usize, c: usize| Some((l, c, "generic parameter defaults cannot reference parameters before they are declared (E0128)".to_string()));
    assert_eq!(first("struct F<const N: usize = M, const M: usize = 1>;\nfn main() {}\n"), forward(1, 27));
    assert_eq!(first("struct F<const N: usize = { 1 + M }, const M: usize = 1>;\nfn main() {}\n"), forward(1, 33));
    assert_eq!(first("struct F<const N: usize = N>;\nfn main() {}\n"), forward(1, 27));
    assert_eq!(first("struct F<const N: usize = { Self; 1 }>;\nfn main() {}\n"), Some((1, 29, "generic parameters cannot use `Self` in their defaults (E0735)".to_string())));
    assert_eq!(first("struct F<const N: usize = 1, const M: usize = N>;\nfn main() {}\n"), None);
    assert_eq!(first("mod N { pub const VALUE: usize = 1; }\nstruct F<const N: usize = { N::VALUE }>;\nfn main() {}\n"), None);
    assert_eq!(first("#![feature(generic_const_exprs)]\nstruct F<const N: usize = { let N = 1; N }>;\nfn main() {}\n"), None);
}

#[test]
fn trait_solver_checks_associated_types_of_the_selected_impl() {
    let declarations = "trait Select<T> { type Output; }\n\
        struct Chooser;\n\
        impl Select<u8> for Chooser { type Output = u8; }\n\
        impl Select<u16> for Chooser { type Output = u16; }\n\
        trait Accept {}\n";
    let body = "fn require<T: Accept>(_: T) {}\nfn main() { require(Chooser); }\n";
    let check = |output| {
        Session::new(Options { jobs: 1, ..Options::default() }).check(&format!(
            "{declarations}impl<T: Select<u16, Output = {output}>> Accept for T {{}}\n{body}"
        ))
    };
    let errors = check("u8");
    assert!(errors.iter().any(|d| d.line == 8 && d.msg.contains("Chooser: Accept")), "{errors:?}");
    assert!(check("u16").is_empty());
}

#[test]
fn trait_objects_require_arguments_for_defaults_that_name_self() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let declarations = "trait Value { type Output; }\ntrait Plain<T = Self> {}\ntrait Projected<T = u8, U = <Self as Value>::Output> {}\ntrait Defaulted<T = u8> {}\n";
    for (object, parameter) in [("Plain", "T"), ("Projected<u16>", "U")] {
        let source = format!("{declarations}type Object = dyn {object};\nfn main() {{}}");
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 5, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(&format!("the type parameter `{parameter}` must be explicitly specified")), "{diagnostics:?}");
    }
    let source = format!("{declarations}type PlainObject = dyn Plain<u8>;\ntype ProjectedObject = dyn Projected<u8, u16>;\ntype DefaultObject = dyn Defaulted;\nfn main() {{}}");
    let diagnostics = check(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn trait_solver_checks_associated_bounds_of_object_type_arguments() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "trait Setup { type From: Copy; }\n\
        fn copy<U: Setup + ?Sized>(from: &U::From) -> U::From { *from }\n\
        fn call<T>(value: &T) -> T { copy::<dyn Setup<From = T>>(value) }\n\
        fn main() {}\n";
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("T: Copy")), "{errors:?}");
    assert!(check(&source.replace("call<T>", "call<T: Copy>")).is_empty());

    let source = "trait Accept<T> {}\n\
        impl Accept<u32> for u16 {}\n\
        trait Object<T> { type Item: Accept<T>; }\n\
        fn require<T: ?Sized>() {}\n\
        fn main() { require::<dyn Object<u32, Item = u16>>(); }\n";
    assert!(check(source).is_empty());
    let errors = check(&source.replace("dyn Object<u32", "dyn Object<u8"));
    assert!(errors.iter().any(|d| d.line == 5 && d.msg.contains("u16: Accept<u8>")), "{errors:?}");
}

#[test]
fn impls_prove_the_written_supertrait_arguments_and_bindings() {
    let check = |source: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(source);
    let cases = [
        ("trait Parent<T> {}\ntrait Child<T>: Parent<T> {}\nstruct S;\nimpl Parent<u8> for S {}\nimpl Child<u16> for S {}\nfn main() {}", 5, "S: Parent<u16>"),
        ("trait Parent<T> {}\ntrait Child<T>: Parent<T> {}\nimpl<T> Child<u16> for T where T: Parent<u8> {}\nfn main() {}", 3, "T: Parent<u16>"),
        ("trait Parent { type Item; }\ntrait Child: Parent<Item = u8> {}\nstruct S;\nimpl Parent for S { type Item = u16; }\nimpl Child for S {}\nfn main() {}", 5, "E0271"),
        ("use std::vec::IntoIter;\ntrait Child: Iterator<Item = <Self as Child>::Key> { type Key; }\nimpl Child for IntoIter<i32> {\n    type Key = u32;\n}\nfn main() {}", 4, "E0271"),
    ];
    for (source, line, message) in cases {
        let diagnostics = check(source);
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains(message)), "{source}\n{diagnostics:?}");
    }
    for source in [
        "trait Parent<T> { type Item; }
         trait Child<T = u8>: Parent<T, Item = T> {}
         struct S;
         impl Parent<u8> for S { type Item = u8; }
         impl Child for S {}
         fn main() {}",
        "trait Parent<T> { type Item; }
         trait Child<T>: Parent<T, Item = T> {}
         struct S<T>(T);
         impl<T> Parent<T> for S<T> { type Item = T; }
         impl<T> Child<T> for S<T> {}
         fn main() {}",
        "trait Parent<T> {}
         trait Child<T>: Parent<T> {}
         struct S<T>(T);
         impl<T> Child<T> for S<T> where S<T>: Parent<T> {}
         fn main() {}",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }

    let mut many = String::from("trait Parent<T> {} trait Child<T>: Parent<T> {}\n");
    for i in 0..20 {
        many.push_str(&format!("struct Other{i}; impl Parent<u8> for Other{i} {{}}\n"));
    }
    many.push_str("struct S<T>(T); impl<T> Parent<T> for S<T> {}\n");
    many.push_str("impl Child<u16> for S<u16> {}\nfn main() {}");
    assert!(check(&many).is_empty());
    let errors = check(&many.replace("Child<u16> for S<u16>", "Child<u8> for S<u16>"));
    assert!(errors.iter().any(|d| d.line == 23 && d.msg.contains("Parent<u8>")), "{errors:?}");
}

#[test]
fn supertrait_proof_substitutes_omitted_parent_arguments() {
    let check = |source: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(source);
    for (source, line) in [
        ("trait Parent<T = u8> {}\ntrait Child: Parent {}\nstruct S;\nimpl Parent<u16> for S {}\nimpl Child for S {}\nfn main() {}", 5),
        ("trait Parent<X, Y = X> {}\ntrait Child<T>: Parent<T> {}\nstruct S;\nimpl Parent<u32, u16> for S {}\nimpl Child<u32> for S {}\nfn main() {}", 5),
        ("trait Parent<T: ?Sized = Self> {}\ntrait Child: Parent {}\nstruct S;\nimpl Parent<u16> for S {}\nimpl Child for S {}\nfn main() {}", 5),
        ("trait Parent<T = u8> {}\ntrait Child: Parent {}\nimpl<T: Parent<u16>> Child for T {}\nfn main() {}", 3),
    ] {
        let errors = check(source);
        assert!(errors.iter().any(|d| d.line == line && d.msg.contains("E0277")), "{source}\n{errors:?}");
    }
    for source in [
        "trait Parent<T = u8> {} trait Child: Parent {} struct S; impl Parent for S {} impl Child for S {} fn main() {}",
        "trait Parent<X, Y = X> {} trait Child<T>: Parent<T> {} struct S; impl Parent<u32> for S {} impl Child<u32> for S {} fn main() {}",
        "trait Parent<T: ?Sized = Self> {} trait Child: Parent {} struct S; impl Parent<S> for S {} impl Child for S {} fn main() {}",
        "trait Parent<T = u8> {} trait Child: Parent {} impl<T: Parent> Child for T {} fn main() {}",
    ] {
        let errors = check(source);
        assert!(errors.is_empty(), "{source}\n{errors:?}");
    }
}

#[test]
fn supertrait_proof_normalizes_projections_with_defaulted_arguments() {
    let source = r#"trait Parent<X = u8> { type A; }
struct S;
impl Parent for S { type A = u8; }
trait Need<T> {}
impl Need<u16> for S {}
trait Child: Parent + Need<<Self as Parent>::A> {}
impl Child for S {}
fn main() {}"#;
    for implementation in ["impl Parent for", "impl Parent<u8> for"] {
        for projected in ["Parent>::A", "Parent<u8>>::A"] {
            let source = source.replace("impl Parent for", implementation).replace("Parent>::A", projected);
            let diagnostics = Session::new(Options::default()).check(&source);
            assert!(diagnostics.iter().any(|d| d.line == 7 && d.msg.contains("E0277")), "{source}\n{diagnostics:?}");
            let valid = Session::new(Options::default()).check(&source.replace("Need<u16>", "Need<u8>"));
            assert!(valid.is_empty(), "{source}\n{valid:?}");
        }
    }
}

#[test]
fn const_callable_layout_keeps_written_impl_arguments() {
    let source = r#"
trait Callable<Args, Defaulted = u8> { type Output; }
impl<F, A, R> Callable<(A,)> for F
where
    F: FnOnce(A) -> R,
{
    type Output = R;
}
const fn layout<F, Args, R>(_: F) -> usize
where
    F: Callable<Args, Output = R> + Copy,
{
    ::core::mem::size_of::<R>()
}
fn callback(_: u8) -> u16 { 0 }
const SIZE: usize = layout::<_, _, _>(callback);
static STORAGE: [u8; SIZE] = [0; SIZE];
fn main() { assert_eq!(STORAGE.len(), 2); }
"#;
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn trait_solver_instantiates_associated_declaration_bounds() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "trait Accept<A> {}\n\
        impl Accept<u8> for u16 {}\n\
        trait Select<A> { type Output: Accept<A>; }\n\
        impl Select<u8> for () { type Output = u16; }\n\
        fn main() {}\n";
    assert!(check(source).is_empty());
    let errors = check(&source.replace("impl Select<u8>", "impl Select<u32>"));
    assert!(errors.iter().any(|d| d.line == 4 && d.msg.contains("u16: Accept<u32>")), "{errors:?}");

    let source = "trait Accept<const N: usize> {}\n\
        impl Accept<3> for u16 {}\n\
        trait Select<const N: usize> { type Output: Accept<N>; }\n\
        impl<const N: usize> Select<N> for () { type Output = u16; }\n\
        fn main() {}\n";
    let errors = check(source);
    assert!(errors.iter().any(|d| d.line == 4 && d.msg.contains("u16: Accept")), "{errors:?}");
    let source = source.replace("impl Accept<3>", "impl<const K: usize> Accept<K>");
    assert!(check(&source).is_empty());

    let source = "trait Accept<A> {}\n\
        trait Indirect<A> {}\n\
        struct Wrap<T>(T);\n\
        impl<A, T: Accept<A>> Indirect<A> for Wrap<T> {}\n\
        trait Select<A> { type Output: Indirect<A>; }\n\
        impl<T: Accept<u16>> Select<u16> for T { type Output = Wrap<T>; }\n\
        fn main() {}\n";
    assert!(check(source).is_empty());
    let errors = check(&source.replace("impl<T: Accept<u16>>", "impl<T: Accept<u8>>"));
    assert!(errors.iter().any(|d| d.line == 6 && d.msg.contains("Indirect<u16>")), "{errors:?}");
}

/// The trait solver's `No` of a goal with no type parameter in it (`Vec<u8>: Foo` with `impl<T: Bar> Foo for Vec<T>`
/// and no `u8: Bar`) is reported from a generic fn nothing calls: it holds whatever the fn's parameters are
#[test]
fn trait_solver_no_in_uncalled_generic_fn() {
    let src = "trait Foo {}\ntrait Bar {}\nimpl<T: Bar> Foo for Vec<T> {}\nfn needs_foo<T: Foo>(_: T) {}\nfn hello<T>(_: T) {\n    needs_foo(Vec::<u8>::new());\n}\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].line, 6, "{d:?}");
    assert!(d[0].msg.contains("Vec<u8>: Foo") && d[0].msg.contains("not satisfied"), "{d:?}");
    // (with `impl Bar for u8` the goal holds)
    let ok = src.replace("trait Bar {}\n", "trait Bar {}\nimpl Bar for u8 {}\n");
    assert!(s.check(&ok).is_empty());
}

/// An auto trait of a type parameter holds only by its bounds (also through a supertrait of the program's), and a
/// struct is Send when its fields are, also when it contains itself (coinductive)
#[test]
fn trait_solver_auto_traits_of_type_parameters() {
    let src = "fn is_send<T: Send>(_: T) {}\ntrait Shared: Send {}\nstruct List<T> { v: T, next: Option<Box<List<T>>> }\nfn by_sync<S: Sync>(s: S) {\n    is_send(s);\n}\nfn by_super<S: Shared>(s: S) {\n    is_send(s);\n}\nfn by_list<S: Send>(s: List<S>) {\n    is_send(s);\n}\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].line, 5, "{d:?}");
    assert!(d[0].msg.contains("cannot be sent between threads safely"), "{d:?}");
}

/// `-> impl Tr` of a scalar or `()` for std's traits the solver believes `implements` about: zustc accepts exactly
/// what rustc accepts (the expected column is rustc 1.100.0's answer for each)
#[test]
fn trait_solver_opaque_std_traits_like_rustc() {
    let cases: &[(&str, &str, bool)] = &[
        ("1u8", "Copy", true),
        ("1u8", "Clone", true),
        ("1u8", "std::fmt::Debug", true),
        ("1u8", "std::fmt::Display", true),
        ("1u8", "Default", true),
        ("1u8", "PartialEq", true),
        ("1u8", "Eq", true),
        ("1u8", "PartialOrd", true),
        ("1u8", "Ord", true),
        ("1u8", "std::hash::Hash", true),
        ("1u8", "Send", true),
        ("1u8", "Sync", true),
        ("1i32", "Copy", true),
        ("1i32", "Clone", true),
        ("1i32", "std::fmt::Debug", true),
        ("1i32", "std::fmt::Display", true),
        ("1i32", "Default", true),
        ("1i32", "PartialEq", true),
        ("1i32", "Eq", true),
        ("1i32", "PartialOrd", true),
        ("1i32", "Ord", true),
        ("1i32", "std::hash::Hash", true),
        ("1i32", "Send", true),
        ("1i32", "Sync", true),
        ("1u64", "Copy", true),
        ("1u64", "Clone", true),
        ("1u64", "std::fmt::Debug", true),
        ("1u64", "std::fmt::Display", true),
        ("1u64", "Default", true),
        ("1u64", "PartialEq", true),
        ("1u64", "Eq", true),
        ("1u64", "PartialOrd", true),
        ("1u64", "Ord", true),
        ("1u64", "std::hash::Hash", true),
        ("1u64", "Send", true),
        ("1u64", "Sync", true),
        ("1.0f64", "Copy", true),
        ("1.0f64", "Clone", true),
        ("1.0f64", "std::fmt::Debug", true),
        ("1.0f64", "std::fmt::Display", true),
        ("1.0f64", "Default", true),
        ("1.0f64", "PartialEq", true),
        ("1.0f64", "Eq", false),
        ("1.0f64", "PartialOrd", true),
        ("1.0f64", "Ord", false),
        ("1.0f64", "std::hash::Hash", false),
        ("1.0f64", "Send", true),
        ("1.0f64", "Sync", true),
        ("true", "Copy", true),
        ("true", "Clone", true),
        ("true", "std::fmt::Debug", true),
        ("true", "std::fmt::Display", true),
        ("true", "Default", true),
        ("true", "PartialEq", true),
        ("true", "Eq", true),
        ("true", "PartialOrd", true),
        ("true", "Ord", true),
        ("true", "std::hash::Hash", true),
        ("true", "Send", true),
        ("true", "Sync", true),
        ("'a'", "Copy", true),
        ("'a'", "Clone", true),
        ("'a'", "std::fmt::Debug", true),
        ("'a'", "std::fmt::Display", true),
        ("'a'", "Default", true),
        ("'a'", "PartialEq", true),
        ("'a'", "Eq", true),
        ("'a'", "PartialOrd", true),
        ("'a'", "Ord", true),
        ("'a'", "std::hash::Hash", true),
        ("'a'", "Send", true),
        ("'a'", "Sync", true),
        ("()", "Copy", true),
        ("()", "Clone", true),
        ("()", "std::fmt::Debug", true),
        ("()", "std::fmt::Display", false),
        ("()", "Default", true),
        ("()", "PartialEq", true),
        ("()", "Eq", true),
        ("()", "PartialOrd", true),
        ("()", "Ord", true),
        ("()", "std::hash::Hash", true),
        ("()", "Send", true),
        ("()", "Sync", true),
        ("1usize", "Copy", true),
        ("1usize", "Clone", true),
        ("1usize", "std::fmt::Debug", true),
        ("1usize", "std::fmt::Display", true),
        ("1usize", "Default", true),
        ("1usize", "PartialEq", true),
        ("1usize", "Eq", true),
        ("1usize", "PartialOrd", true),
        ("1usize", "Ord", true),
        ("1usize", "std::hash::Hash", true),
        ("1usize", "Send", true),
        ("1usize", "Sync", true),
        ("1i128", "Copy", true),
        ("1i128", "Clone", true),
        ("1i128", "std::fmt::Debug", true),
        ("1i128", "std::fmt::Display", true),
        ("1i128", "Default", true),
        ("1i128", "PartialEq", true),
        ("1i128", "Eq", true),
        ("1i128", "PartialOrd", true),
        ("1i128", "Ord", true),
        ("1i128", "std::hash::Hash", true),
        ("1i128", "Send", true),
        ("1i128", "Sync", true),
        ("1.0f32", "Copy", true),
        ("1.0f32", "Clone", true),
        ("1.0f32", "std::fmt::Debug", true),
        ("1.0f32", "std::fmt::Display", true),
        ("1.0f32", "Default", true),
        ("1.0f32", "PartialEq", true),
        ("1.0f32", "Eq", false),
        ("1.0f32", "PartialOrd", true),
        ("1.0f32", "Ord", false),
        ("1.0f32", "std::hash::Hash", false),
        ("1.0f32", "Send", true),
        ("1.0f32", "Sync", true),
    ];
    let mut bad = vec![];
    for &(v, tr, ok) in cases {
        let src = format!("fn f() -> impl {tr} {{ {v} }}\nfn main() {{ let _ = f(); }}\n");
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        let d = s.check(&src);
        // (a no is the bound's own error, naming the trait: not another error of the program)
        let names_bound = |m: &str| m.contains(tr.rsplit("::").next().unwrap_or(tr)) && (m.contains("not satisfied") || m.contains("E0277"));
        if d.is_empty() != ok || (!ok && !d.iter().any(|x| names_bound(&x.msg))) {
            bad.push(format!("{v}: {tr}: rustc {ok}, zustc {d:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A type parameter is Copy only by its bounds (a method's own where clause among them): a call needing it from a
/// method without one is E0277, reported from the generic method nothing calls
#[test]
fn trait_solver_placeholder_lacks_copy() {
    let src = "fn require_copy<T: Copy>(_x: T) {}\nstruct Bar<T> {\n    x: T,\n}\nimpl<T> Bar<T> {\n    fn needs_copy(self) where T: Copy {\n        require_copy(self.x);\n    }\n    fn fails_copy(self) {\n        require_copy(self.x);\n    }\n}\nfn main() {}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].line, 10, "{d:?}");
    assert!(d[0].msg.contains("`T: Copy` is not satisfied"), "{d:?}");
}

/// `b.clone()` of a Box whose integer literal is not settled yet keeps it open for what the clone must be
/// (`Box<isize>`), and a clone coerced to a trait object does not make the receiver one
#[test]
fn clone_of_box_keeps_its_literal_open() {
    let src = "#[derive(Clone)]\nstruct B1;\ntrait A {}\nimpl A for B1 {}\nstruct Holder { a: Box<isize> }\nfn main() {\n    let k = Box::new(22);\n    let h = Holder { a: k.clone() };\n    let v: Box<_> = Box::new(B1);\n    let _c: Box<dyn A> = v.clone();\n    let _ = (h.a, k, v);\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

/// A struct with an unsized tail (`Foo<[u8]>`): `&Foo<[u8; 3]>` coerces to it (through a let, a generic call, a
/// box), the literal's elements take the slice's element type, and a pattern on the pointee checks
#[test]
fn dst_struct_tail_coercions_check() {
    let src = "struct Foo<T: ?Sized> { a: i32, inner: T }\nfn g<T: Copy>(x: &Foo<[T]>) -> T { x.inner[0] }\nfn main() {\n    let f: &Foo<[u8]> = &Foo { a: 32, inner: [1, 2, 3] };\n    let Foo { a, inner } = f;\n    let _ = (a, inner.len(), g(f));\n    let _: u8 = g(&Foo { a: 0, inner: [1u8, 2] });\n    let b: Box<Foo<[u8; 2]>> = Box::new(Foo { a: 1, inner: [4, 5] });\n    let b: Box<Foo<[u8]>> = b;\n    let _ = b.inner.len();\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

/// A method's own `where Self: Pair<u8, u16> + Parent` (nested commas) gives `Self: Parent`; an uninferred const
/// argument takes the value a bound meets, so the impl's where clause on it is checked with that value
#[test]
fn review_where_self_nested_and_const_refined() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let src = "trait Parent { type X; }\ntrait Pair<A, B> {}\ntrait Child {\n    fn get(&self) -> <Self as Parent>::X where Self: Pair<u8, u16> + Parent;\n}\nfn main() {}\n";
    assert!(s.check(src).is_empty(), "{:?}", s.check(src));
    let src = "struct Const<const N: usize>;\ntrait Bar<const N: usize> {}\nimpl Bar<3> for () {}\ntrait Foo<const N: usize> {}\nimpl<const N: usize> Foo<N> for Const<N> where (): Bar<N> {}\nfn f(_: impl Foo<3>) {}\nfn main() { f(Const); }\n";
    assert!(s.check(src).is_empty(), "{:?}", s.check(src));
}

/// Third review of #128, each checked against rustc: a trait's own `where Self: Parent` is a supertrait for
/// `<Self as Parent>::A`; `&T` (T: Sized) and `&Tail<[u8]>` do not overlap; a std trait written as a path
/// (`core::fmt::Debug`) is that trait; an impl's `-> impl Tr` whose arms all name one type is checked; an unsized
/// field read by value is E0277
#[test]
fn review_three_cases() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    for src in [
        "trait Parent { type A; }\ntrait Child where Self: Parent { fn get(&self) -> <Self as Parent>::A; }\nfn main() {}\n",
        "struct Tail<T: ?Sized>(T);\ntrait Flag {}\nimpl<T> Flag for &T {}\nimpl Flag for &Tail<[u8]> {}\nfn main() {}\n",
        "trait Local {}\nstruct S;\nimpl Local for S where u8: core::fmt::Debug {}\nfn need<X: Local>(_: X) {}\nfn main() { need(S); }\n",
        "trait Parent {}\ntrait Child: Parent {}\nstruct W<T>(T);\nimpl<T: Copy> Parent for W<T> {}\nimpl<T> Child for W<T> where W<T>: Parent {}\nfn main() {}\n",
        "fn main() { let a = vec![1.0]; let b = vec![1.0f32]; assert_eq!(a, b); }\n",
    ] {
        let d = check(src);
        assert!(d.is_empty(), "{src}\n{d:?}");
    }
    // (a predicate on another subject gives nothing about the self type: `T: Parent` is not `W<T>: Parent`)
    let d = check("trait Parent {}\ntrait Child: Parent {}\nstruct W<T>(T);\nimpl<T: Copy> Parent for W<T> {}\nimpl<T> Child for W<T> where T: Parent {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].msg.contains("Parent"), "{d:?}");
    let d = check("trait Local {}\nstruct S;\nfn f(b: bool) -> impl Local { if b { S } else { S } }\nfn main() { let _ = f(true); }\n");
    assert!(d.len() == 1 && d[0].msg.contains("S: Local"), "{d:?}");
    let d = check("struct S<T: ?Sized> { a: u8, tail: T }\nfn main() { let r: &S<[u8]> = &S { a: 1, tail: [1, 2] }; let _m = r.tail; let _ = r.a; }\n");
    assert!(d.len() == 1 && d[0].msg.contains("cannot be known at compilation time"), "{d:?}");
}

/// Fourth review of #128, each checked against rustc: `size_of_val` of a raw pointer and `drop_in_place` of a
/// `*const` are E0308; a tail `if` whose arms are `S` and a call returning `S` is checked as one `S`; a qualified
/// projection whose const argument zustc cannot evaluate takes the one impl that fits, and is not the first impl by
/// self type when several do
#[test]
fn review_four_cases() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let d = check("fn main() { let a = [1u8, 2, 3]; let p: *const [u8] = &a; let _ = std::mem::size_of_val(p); }\n");
    assert!(d.len() == 1 && d[0].msg.contains("mismatched types"), "{d:?}");
    let d = check("struct Tail<T: ?Sized>(u8, T);\nfn main() { let b: Box<Tail<[u8]>> = Box::new(Tail(1, [1, 2])); let p: *const Tail<[u8]> = &*b; unsafe { std::ptr::drop_in_place(p); } }\n");
    assert!(d.len() == 1 && d[0].msg.contains("mismatched types"), "{d:?}");
    let d = check("trait Local {}\nstruct S;\nfn make_s() -> S { S }\nfn f(b: bool) -> impl Local { if b { S } else { make_s() } }\nfn main() { let _ = f(true); }\n");
    assert!(d.len() == 1 && d[0].msg.contains("S: Local"), "{d:?}");
    let one = "trait Pick<const N: usize> { type Out; }\nstruct S;\nimpl Pick<2> for S { type Out = u8; }\nfn main() { let _x: <S as Pick<{ match true { true => 2, false => 3 } }>>::Out = 0u8; }\n";
    let d = check(one);
    assert!(d.is_empty(), "{d:?}");
    let two = "trait Pick<const N: usize> { type Out; }\nstruct S;\nimpl Pick<3> for S { type Out = u64; }\nimpl Pick<2> for S { type Out = u8; }\nfn main() { let _x: <S as Pick<{ match true { true => 2, false => 3 } }>>::Out = 0; }\n";
    let d = check(two);
    assert!(d.len() == 1 && d[0].msg.contains("cannot be evaluated"), "{d:?}");
    // (an impl whose trait argument is not resolved (`{ <u8 as K>::N }`, 2) may be the one: not the other impl)
    let unres = "trait K { const N: usize; }\nimpl K for u8 { const N: usize = 2; }\ntrait Pick<const N: usize> { type Out; }\nstruct S;\nimpl Pick<3> for S { type Out = u64; }\nimpl Pick<{ <u8 as K>::N }> for S { type Out = u8; }\nfn main() { let _x: <S as Pick<{ match true { true => 2, false => 3 } }>>::Out = 0; }\n";
    let d = check(unres);
    assert!(d.len() == 1 && d[0].msg.contains("cannot be evaluated"), "{d:?}");
}

/// Projections as normalizes-to goals (issue #2 step 3), each checked against rustc 1.97:
/// - a bound's bindings (`T: Tr<A = u32>`): `<t as Tr>::A`, by Tr's impls, must be the bound type (E0271);
/// - where clauses on a projection (`where T::A: Bar`, `where <T as Tr>::A: Bar`) or another type (`where W<T>:
///   Bar`) are goals of the instance;
/// - an impl's associated type meets the bounds its trait declares for it (`type A: Bar;`).
#[test]
fn projections_are_goals() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let bad = |src: &str, want: &str| {
        let d = check(src);
        assert!(d.len() == 1 && d[0].msg.contains(want), "{src}\n{d:?}");
    };
    let ok = |src: &str| {
        let d = check(src);
        assert!(d.is_empty(), "{src}\n{d:?}");
    };
    let tr = "trait Tr { type A; }\nimpl Tr for u8 { type A = u16; }\nimpl Tr for i8 { type A = i16; }\n";
    // (bindings)
    bad(&format!("{tr}fn f<X: Tr<A = u32>>(_: X) {{}}\nfn main() {{ f(1u8); }}"), "type mismatch resolving `<u8 as Tr>::A == u32`");
    ok(&format!("{tr}fn f<X: Tr<A = u16>>(_: X) {{}}\nfn main() {{ f(1u8); }}"));
    ok(&format!("{tr}fn f<X>(_: X) where X: Tr<A = u16> {{}}\nfn main() {{ f(1u8); }}"));
    // (the binding names another parameter, given by the call)
    ok(&format!("{tr}fn f<X: Tr<A = Y>, Y>(_: X, _: Y) {{}}\nfn main() {{ f(1u8, 2u16); }}"));
    bad(&format!("{tr}fn f<X: Tr<A = Y>, Y>(_: X, _: Y) {{}}\nfn main() {{ f(1u8, 2u32); }}"), "E0271");
    // (an impl for a generic struct; two impls of one struct)
    bad("trait Tr { type A; }\nstruct W<T>(T);\nimpl<T> Tr for W<T> { type A = T; }\nfn f<X: Tr<A = u8>>(_: X) {}\nfn main() { f(W(1u16)); }", "E0271");
    bad("trait Tr { type A; }\nstruct W<T>(T);\nimpl Tr for W<i32> { type A = u32; }\nimpl Tr for W<u32> { type A = i32; }\nfn f<T: Tr<A = ()>>() {}\nfn main() { f::<W<i32>>(); }", "E0271");
    // (two traits with an associated type of one name: each by its own trait)
    ok("trait P { type A; }\ntrait Q { type A; }\nimpl P for u8 { type A = u16; }\nimpl Q for u8 { type A = u32; }\nfn f<X: P<A = u16> + Q<A = u32>>(_: X) {}\nfn main() { f(1u8); }");
    // (a generic trait's impls that disagree: not known, not an error)
    ok("trait Tr<T> { type A; }\nimpl Tr<u8> for i32 { type A = u8; }\nimpl Tr<u16> for i32 { type A = u16; }\nfn f<X: Tr<u16, A = u16>>(_: X) {}\nfn main() { f(1i32); }");
    // (std's iterators: a reference item is not the item; the prelude's own bindings (`sum`) are hints, not checked)
    bad("fn f<I: Iterator<Item = u8>>(_: I) {}\nfn main() { let v = vec![1u8]; f(v.iter()); }", "E0271");
    ok("fn f<I: Iterator<Item = u8>>(_: I) {}\nfn main() { let v = vec![1u8]; f(v.iter().copied()); f(v.into_iter()); }");
    ok("fn main() { let v = vec![1i32, 2]; let a: i32 = v.iter().sum(); let b = v.iter().product::<i32>(); println!(\"{a} {b}\"); }");
    // The standard slice-to-array conversion requires a matching, Copy element.
    bad("fn f<A: TryFrom<&'static [u8]>>() {}\nfn main() { f::<[u16; 2]>(); }", "the trait bound `[u16; 2]: TryFrom");
    bad("struct S; fn f<A: TryFrom<&'static [S]>>() {}\nfn main() { f::<[S; 2]>(); }", "the trait bound `[S; 2]: TryFrom");
    // (where clauses on a projection, and on another type)
    let wb = format!("{tr}trait Bar {{}}\nimpl Bar for i16 {{}}\n");
    bad(&format!("{wb}fn f<X: Tr>(_: X) where X::A: Bar {{}}\nfn main() {{ f(1u8); }}"), "the trait bound `u16: Bar` is not satisfied");
    ok(&format!("{wb}fn f<X: Tr>(_: X) where X::A: Bar {{}}\nfn main() {{ f(1i8); }}"));
    bad(&format!("{wb}fn f<X: Tr>(_: X) where <X as Tr>::A: Bar {{}}\nfn main() {{ f(1u8); }}"), "`u16: Bar`");
    ok(&format!("{wb}fn f<X: Tr>(_: X) where <X as Tr>::A: Bar {{}}\nfn main() {{ f(1i8); }}"));
    bad("trait Bar {}\nimpl Bar for u8 {}\nfn f<I: Iterator>(_: I) where I::Item: Bar {}\nfn main() { f(vec![1u16].into_iter()); }", "`u16: Bar`");
    ok("trait Bar {}\nimpl<'a> Bar for &'a u8 {}\nfn f<I: Iterator>(_: I) where I::Item: Bar {}\nfn main() { let v = vec![1u8]; f(v.iter()); }");
    bad("trait Bar {}\nstruct W<T>(T);\nimpl Bar for W<i32> {}\nfn f<T>(_: T) where W<T>: Bar {}\nfn main() { f(1u8); }", "`W<u8>: Bar`");
    ok("trait Bar {}\nstruct W<T>(T);\nimpl Bar for W<i32> {}\nfn f<T>(_: T) where W<T>: Bar {}\nfn main() { f(1i32); }");
    // (a Box, an array, a slice, a type with a trait object: implements does not see the program's impls for them,
    // so a where clause on one is not checked)
    for (imp, pred) in [("impl Mark for [u8; 1] {}", "[T; 1]"), ("impl<T> Mark for [T; 1] {}", "[T; 1]"), ("impl Mark for Box<u8> {}", "Box<T>"), ("impl Mark for [u8] {}", "[T]")] {
        ok(&format!("trait Mark {{}}\n{imp}\nfn f<T>(_: T) where {pred}: Mark {{}}\nfn main() {{ f(1u8); }}"));
    }
    ok("trait Mark {}\ntrait D {}\nimpl Mark for Box<dyn D> {}\nfn f<T: ?Sized>(_: &T) where Box<dyn D>: Mark {}\nfn main() { f(&1u8); }");
    // (an associated type a supertrait declares: `T::A` of `T: Sub`)
    let sup = "trait Mark {}\ntrait Super { type A; }\ntrait Sub: Super {}\nimpl Super for u8 { type A = u16; }\nimpl Sub for u8 {}\nfn f<T: Sub>(_: T) where T::A: Mark {}\nfn main() { f(1u8); }";
    bad(sup, "`u16: Mark`");
    ok(&format!("impl Mark for u16 {{}}\n{sup}"));
    // (a qualified projection of a concrete type is normalized by its own trait, not by the name of the associated
    // type: P's A is u16, Q's is u32)
    let pq = "trait P { type A; }\ntrait Q { type A; }\ntrait Bar {}\nimpl P for u8 { type A = u16; }\nimpl Q for u8 { type A = u32; }\nfn f<T>(_: T) where <u8 as Q>::A: Bar {}\nfn main() { f(1i8); }";
    ok(&format!("impl Bar for u32 {{}}\n{pq}"));
    bad(&format!("impl Bar for u16 {{}}\n{pq}"), "`u32: Bar`");
    // (a binding of a where clause on another type; a qualified projection is its trait's own associated type,
    // before a supertrait's of the same name)
    bad("trait Tr { type A; }\nstruct W<T>(T);\nimpl Tr for W<u8> { type A = u16; }\nfn f<T>() where W<T>: Tr<A = u32> {}\nfn main() { f::<u8>(); }", "E0271");
    ok("trait Tr { type A; }\nstruct W<T>(T);\nimpl Tr for W<u8> { type A = u16; }\nfn f<T>() where W<T>: Tr<A = u16> {}\nfn main() { f::<u8>(); }");
    let sub = "trait Mark {}\ntrait Super { type A; }\ntrait Sub: Super { type A; }\nimpl Super for u8 { type A = u8; }\nimpl Sub for u8 { type A = u16; }\nfn f<T: Sub>() where <T as Sub>::A: Mark {}\nfn main() { f::<u8>(); }";
    bad(&format!("impl Mark for u8 {{}}\n{sub}"), "`u16: Mark`");
    ok(&format!("impl Mark for u16 {{}}\n{sub}"));
    // (an impl's value with a projection in it, `type A = T::A;` with `T: Q`, is not known: looked up by the name A
    // alone, P's u16 would be taken for Q's u32)
    let iv = "trait P { type A; }\ntrait Q { type A; }\nimpl P for u8 { type A = u16; }\nimpl Q for u8 { type A = u32; }\nstruct W<T>(T);\ntrait Tr { type A; }\nimpl<T: Q> Tr for W<T> { type A = T::A; }\n";
    ok(&format!("{iv}fn f<T>() where W<T>: Tr<A = u32> {{}}\nfn main() {{ f::<u8>(); }}"));
    ok(&format!("{iv}fn f<X: Tr<A = u32>>() {{}}\nfn main() {{ f::<W<u8>>(); }}"));
    // (an uncalled generic fn's own where clause is what its body may assume, not an obligation: checking the body
    // with placeholders does not prove it)
    ok("trait Get { fn get() -> Self; }\nfn g<'a, G: 'a>() where &'a G: Get {}\nfn main() {}");
    // (a where clause on a concrete type)
    bad("trait Bar {}\nstruct S;\nfn f<T>(_: T) where S: Bar {}\nfn main() { f(1u8); }", "`S: Bar`");
    ok("trait Bar {}\nstruct S;\nimpl Bar for S {}\nfn f<T>(_: T) where S: Bar {}\nfn main() { f(1u8); }");
    // (an impl's associated type against its trait's bounds for it)
    bad("trait Bar {}\ntrait Tr { type A: Bar; }\nimpl Tr for u8 { type A = u16; }\nfn main() {}", "`u16: Bar`");
    ok("trait Bar {}\nimpl Bar for u16 {}\ntrait Tr { type A: Bar; }\nimpl Tr for u8 { type A = u16; }\nfn main() {}");
}

#[test]
fn associated_equalities_infer_impl_parameters_in_source_types() {
    let sample = "
        trait Source { type Value; }
        impl Source for () { type Value = bool; }
        impl Source for bool { type Value = u8; }
        trait Good {}
        impl Good for u8 {}
        trait Plain { type Item; }
        impl<V: Good, U: Source<Value = V>, T: Source<Value = U>> Plain for [T; 1] {
            type Item = V;
        }
        trait Select<K> { type Item; }
        impl<T: Source<Value = U>, U> Select<()> for [T; 1] { type Item = U; }
        impl<T: Source<Value = U>, U> Select<bool> for [T; 1] { type Item = (U,); }
        trait Reject {}
        impl<T: Source<Value = U>, U: Good> Reject for (T,) {}
        fn needs<T: Reject>(_: T) {}
    ";
    let check = |main| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(&format!("{sample}{main}"));
    let diagnostics = check("
        fn main() {
            let _: <[(); 1] as Plain>::Item = 42u8;
            let _: <[(); 1] as Select<()>>::Item = true;
            let _: <[(); 1] as Select<bool>>::Item = (false,);
        }
    ");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let diagnostics = check("fn main() { needs(((),)); }");
    assert!(diagnostics.len() == 1 && diagnostics[0].msg.contains("E0277"), "{diagnostics:?}");
}

/// Sized (E0277) is not asked where rustc does not ask it: a `?Sized` parameter given `str` or a struct with an unsized
/// tail, `Box<X>` of a `X: ?Sized`, `T: Clone + ?Sized` in a slice (Clone implies Sized), an unsized last tuple
/// element behind a reference, `size_of_val` of a str (checked against rustc)
#[test]
fn sized_accepts() {
    let d = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check("trait Tr { fn n(&self) -> u8 { 1 } }\nimpl Tr for u8 {}\nstruct W<T: ?Sized>(u8, T);\nfn relaxed<X: ?Sized>(_: &X) {}\nfn boxed<X: ?Sized + Tr>(x: Box<X>) -> u8 { x.n() }\nfn cloned<T: Clone + ?Sized>(x: &[T]) -> usize { x.to_vec().len() }\nfn main() {\n    relaxed(\"abc\");\n    let w: &W<[u8]> = &W(1, [2u8, 3]);\n    relaxed(w);\n    let t: Option<&(u8, [u8])> = None;\n    let b: Box<dyn Tr> = Box::new(3u8);\n    println!(\"{} {} {} {}\", t.is_none(), boxed(b), std::mem::size_of_val(\"abcd\"), w.0 + cloned(&[1u8]) as u8);\n}\n");
    assert!(d.is_empty(), "{d:?}");
}

/// A `?Sized` parameter passed on to one that must be sized, in a generic fn nothing calls (`zustc check` checks it
/// with placeholders): E0277, as rustc
#[test]
fn sized_rejects_maybe_unsized_param() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let d = check("fn sized<X>(_: &X) {}\nfn relaxed<X: ?Sized>(x: &X) {\n    sized::<X>(x);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].msg.contains("`X` cannot be known"), "{d:?}");
    let d = check("struct Foo<T>(T);\nfn not_sized<T: ?Sized>() {}\nfn f<T: ?Sized>() { not_sized::<Foo<T>>() }\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].msg.contains("`T` cannot be known"), "{d:?}");
}

#[test]
fn async_main_and_test_attributes_where_rustc_rejects_them() {
    // (rustc 1.100: E0752 at the fn; the test macro's error at the `#[test]` on what is no free fn, `--test` or not)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(first("async fn main() {}\n"), Some((1, 1, "`main` function is not allowed to be `async` (E0752)".to_string())), "async main");
    assert_eq!(first("#![crate_type = \"lib\"]\npub async fn main() {}\n"), None, "a library's async fn named main");
    let t = |l: usize, c: usize| Some((l, c, "the `test` attribute may only be used on a free function".to_string()));
    assert_eq!(first("struct S;\nimpl S {\n    #[test]\n    fn new() {}\n}\nfn main() {}\n"), t(3, 5), "a method");
    assert_eq!(first("#[test]\nstruct A;\nfn main() {}\n"), t(1, 1), "a struct");
    assert_eq!(first("#[derive(Clone)]\n#[test]\nconst X: u8 = 1;\nfn main() {}\n"), t(2, 1), "a const, after another attribute");
    assert_eq!(first("fn main() {\n    #[test]\n    struct A5(u32, u8);\n}\n").map(|d| (d.0, d.2)), t(2, 5).map(|d| (d.0, d.2)), "an item in a fn body, at its line");
    assert_eq!(first("#[test]\nfn t() {}\n#[test]\npub(crate) unsafe extern \"C\" fn u() {}\nmacro_rules! m { () => {} }\nfn main() {}\n"), None, "free fns");
}

#[test]
fn macro_definitions_rustc_rejects_and_rules_with_doc_comments() {
    // (rustc 1.100 reads each `macro_rules!` definition, used or not: no rule, a matcher outside delimiters, a rule cut
    // short; a rule's doc comment is a warning, and the rule after it is read)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(first("fn main() {}\n\nmacro_rules! test {}\n"), e(3, "macros must contain at least one rule"), "no rule");
    assert_eq!(first("macro_rules! foo()\nfn main() {}\n"), e(1, "macros that expand to items must be delimited with braces or followed by a semicolon"), "parentheses, no `;`");
    assert_eq!(first("macro_rules! b {\n    0 => {}\n}\nfn main() {}\n"), e(2, "invalid macro matcher; matchers must be contained in balanced delimiters"), "a bare matcher");
    assert_eq!(first("macro_rules! a { {} => }\nfn main() {}\n"), e(1, "macro definition ended unexpectedly"), "no body");
    assert_eq!(first("macro_rules! e {\n    {}\n}\nfn main() {}\n"), e(2, "expected `=>`, found end of macro arguments"), "no `=>`");
    assert_eq!(first("macro_rules! m {\n    /// the empty one\n    () => { 1 };\n    /// a value\n    ($x:expr) => { $x };\n}\nfn main() { let _ = m!() + m!(2); }\n"), None, "doc comments on rules");
}

#[test]
fn items_of_one_name_in_two_blocks_of_a_fn() {
    // (each block's item is its own: moved out of the fn, they are named apart)
    let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    let src = "fn main() {\n    {\n        struct Bar { x: u8 }\n        let _ = Bar { x: 1 };\n    }\n    {\n        struct Bar { y: u16 }\n        let b = Bar { y: 2 };\n        let _ = b.y;\n    }\n    if true {\n        enum E { A }\n        let _ = E::A;\n    } else {\n        enum E { B }\n        let _ = E::B;\n    }\n}\n";
    assert_eq!(s.check(src).first().map(|d| (d.line, d.msg.clone())), None);
    // (an `unsafe fn` in a body is moved out too: it was left there, "nested items are not supported")
    let src = "fn main() {\n    unsafe fn g(x: u8) -> u8 {\n        x + 1\n    }\n    let _ = unsafe { g(1) };\n}\n";
    assert_eq!(s.check(src).first().map(|d| (d.line, d.msg.clone())), None, "an unsafe fn in a body");
    // (and one with other qualifiers: `async fn`, `const fn`, `extern "C" fn`)
    let src = "fn main() {\n    async fn a() {}\n    const fn c(x: u8) -> u8 {\n        x + 1\n    }\n    extern \"C\" fn e(x: u8) -> u8 {\n        x\n    }\n    const K: u8 = c(1);\n    let _ = (a(), K, e(2));\n}\n";
    assert_eq!(s.check(src).first().map(|d| (d.line, d.msg.clone())), None, "fns with qualifiers in a body");
}

#[test]
fn std_trait_path_beside_a_program_trait_of_its_name() {
    // (from #153's review: `std::string::ToString::to_string(&42u8)` names std's trait, and rustc prints 42. Read as
    // its last two segments it was the program's own `trait ToString`, which printed "local". zustc leaves such a std
    // path unread, an error, rather than calling the other trait; the unqualified `ToString::to_string` is the
    // program's, as in rustc)
    let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    let src = "trait ToString {\n    fn to_string(&self) -> String;\n}\nimpl ToString for u8 {\n    fn to_string(&self) -> String {\n        \"local\".into()\n    }\n}\nfn main() {\n    println!(\"{}\", std::string::ToString::to_string(&42u8));\n    println!(\"{}\", ToString::to_string(&42u8));\n}\n";
    let d = s.check(src);
    assert_eq!(d.first().map(|d| (d.line, d.col, d.msg.clone())), Some((10, 20, "cannot find value `std::string::ToString::to_string` (unsupported path)".to_string())));
    assert_eq!(d.len(), 1, "{:?}", d.iter().map(|d| &d.msg).collect::<Vec<_>>());
}

#[test]
fn literals_and_comments_a_file_ends_in() {
    // (rustc 1.100's lexer errors at the literal's or the comment's start, before the delimiters it leaves open)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    assert_eq!(first("fn main() {\n    let s = \"abc;\n}\n"), e(2, 13, "unterminated double quote string (E0765)"), "a string");
    assert_eq!(first("fn main() {\n    let s = r##\"abc\"#;\n}\n"), e(2, 13, "unterminated raw string (E0748)"), "a raw string");
    assert_eq!(first("fn main() {\n    let s = b\"abc;\n}\n"), e(2, 13, "unterminated double quote byte string (E0766)"), "a byte string");
    assert_eq!(first("fn main() {\n    /* a /* b */\n}\n"), e(2, 5, "unterminated block comment (E0758)"), "a block comment");
    // (#181: after the last item, where every item splits; with a non-ASCII character, nested; doc comments, as rustc
    // names them; and a literal before it, which is the error)
    assert_eq!(first("fn main() {}\n/*x"), e(2, 1, "unterminated block comment (E0758)"), "a block comment after the last item");
    assert_eq!(first("fn main() {}\n/*é\n"), e(2, 1, "unterminated block comment (E0758)"), "with a non-ASCII character");
    assert_eq!(first("fn main() {}\n  /* a /* b */ c\n"), e(2, 3, "unterminated block comment (E0758)"), "nested");
    assert_eq!(first("fn main() {}\n/** doc\n"), e(2, 1, "unterminated block doc-comment (E0758)"), "a doc comment");
    assert_eq!(first("/*! inner\n"), e(1, 1, "unterminated block doc-comment (E0758)"), "an inner doc comment");
    assert_eq!(first("fn main() {\n    /** a\n}\n"), e(2, 5, "unterminated block doc-comment (E0758)"), "a doc comment in a body");
    assert_eq!(first("fn main() {}\n/*** x\n"), e(2, 1, "unterminated block comment (E0758)"), "`/***` is no doc comment");
    assert_eq!(first("fn main() {}\nconst S: &str = \"abc /* x\n"), e(2, 17, "unterminated double quote string (E0765)"), "a string before it");
    assert_eq!(first("fn main() {}\n/* a */ /* b */\n").map(|d| d.2), None, "closed comments after the last item");
    // (after a mismatched closing delimiter, rustc reports the literal or the comment the file ends in; a closing
    // delimiter with none open still comes first)
    assert_eq!(first("fn main() { let _ = (1; }\n/* x"), e(2, 1, "unterminated block comment (E0758)"), "a mismatch before a comment");
    assert_eq!(first("fn main() { let _ = (1; }\nfn g() { /* x\n"), e(2, 10, "unterminated block comment (E0758)"), "a mismatch before a comment in an item");
    assert_eq!(first("fn main() { let _ = (1; }\nconst S: &str = \"abc\n"), e(2, 17, "unterminated double quote string (E0765)"), "a mismatch before a string");
    assert_eq!(first("fn main() { let _ = (1; }\nconst S: &str = r#\"abc\n"), e(2, 17, "unterminated raw string (E0748)"), "a mismatch before a raw string");
    assert_eq!(first("fn main() { let _ = ([)]; }\n/*"), e(1, 27, "unexpected closing delimiter: `}`"), "an unexpected closing delimiter before a comment");
    assert_eq!(first("fn main() { let _ = (1; }\n"), e(1, 25, "mismatched closing delimiter: `}`"), "a mismatch alone");
    assert_eq!(first("fn main() {\n    let c = '\"'; let l: &'static str = \"}\"; let r = r#\"\"\"#;\n").map(|d| d.2), Some("this file contains an unclosed delimiter".to_string()), "closed literals: the delimiter's error");
}

#[test]
fn a_struct_field_without_its_comma() {
    // (rustc 1.100: right after the field, where the comma goes)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(first("pub struct S {\n    pub foo: u32\n    pub bar: u32\n}\nfn main() {}\n"), Some((2, 17, "expected `,`, or `}`, found keyword `pub`".to_string())));
    assert_eq!(first("struct F {\n    owo: bool\n    #[allow(unused)]\n    uwu: bool,\n}\nfn main() {}\n"), Some((2, 14, "expected `,`, or `}`, found `#`".to_string())));
    assert_eq!(first("struct G { a: u8 b: u8 }\nfn main() {}\n"), Some((1, 17, "expected `,`, or `}`, found `b`".to_string())));
    assert_eq!(first("struct H { a: u8, b: Vec<u8> }\nfn main() {}\n"), None);
}

#[test]
fn const_and_static_items_without_a_type() {
    // (rustc 1.100: right after the name, or after its colon)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, kw: &str| Some((l, c, format!("missing type for `{kw}` item")));
    assert_eq!(first("const A = 1;\nfn main() {}\n"), e(1, 8, "const"), "no colon");
    assert_eq!(first("const _A: = 123;\nfn main() {}\n"), e(1, 10, "const"), "a colon");
    assert_eq!(first("static B = 2;\nfn main() {}\n"), e(1, 9, "static"), "a static");
    assert_eq!(first("fn main() {\n    const FOO = \"hello\";\n    let _ = FOO;\n}\n").map(|d| (d.0, d.2)), e(2, 0, "const").map(|d| (d.0, d.2)), "in a fn body, at its line");
    assert_eq!(first("const A: u8 = 1;\nstatic B: u8 = 2;\nfn main() {}\n"), None, "with types");
}

#[test]
fn attributes_with_no_item_after_them_in_an_impl() {
    // (rustc 1.100: "expected item after attributes", at the first)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(first("struct Foo;\nimpl Foo {\n    fn foo() {}\n    #[inline]\n    #[allow(dead_code)]\n}\nfn main() {}\n"), Some((4, 5, "expected item after attributes".to_string())));
    assert_eq!(first("struct Foo;\nimpl Foo {\n    #[inline]\n    fn foo() {}\n}\nfn main() { Foo::foo(); }\n"), None);
}

#[test]
fn abis_no_one_has_and_raw_pointers_without_their_keyword() {
    // (rustc 1.100: E0703 at the ABI's string; a raw pointer type's `const` or `mut`, at the `*`)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(first("pub extern \"fictional\" fn lol() {}\nfn main() {}\n"), Some((1, 12, "invalid ABI: found `fictional` (E0703)".to_string())));
    assert_eq!(first("extern \"\\x43\" fn foo() {}\nextern \"C-unwind\" { fn bar(); }\nfn main() {}\n"), None, "an escaped C, C-unwind");
    let p = |l: usize, c: usize| Some((l, c, "expected `mut` or `const` keyword in raw pointer type".to_string()));
    assert_eq!(first("fn foo(_: *()) {}\nfn main() {}\n"), p(1, 11), "a bare pointer");
    assert_eq!(first("fn main() {\n    let x = 5u8;\n    let p: *const u8 = &x;\n    let _d: **const u8 = &p;\n}\n"), p(4, 13), "a pointer to a pointer");
}

#[test]
fn extern_statics_in_a_static_value() {
    // (rustc 1.100's E0080 for the value, at its line; a fn reads one in `unsafe`)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(first("extern \"C\" {\n    static X: i32 = __exr_extern_static;\n}\nfn main() {}\n"), Some((2, "incorrect `static` inside `extern` block".to_string())));
    assert_eq!(first("extern \"C\" {\n    pub static symbol: u32;\n}\nstatic CRASH: u32 = symbol;\nfn main() {}\n"), Some((4, "cannot access extern static `symbol` (E0080)".to_string())));
    assert_eq!(first("extern \"C\" {\n    static symbol: u32;\n}\nstatic OK: u32 = 1;\nfn main() {\n    let _ = unsafe { symbol };\n}\n"), None);
    // (its address is no read; a read through it is, `*&X`)
    assert_eq!(first("extern \"C\" {\n    static Q: [u8; 0];\n}\nstatic R: &'static [u8; 0] = unsafe { &Q };\nfn main() {}\n"), None, "its address");
    assert_eq!(first("extern \"C\" {\n    static Q: u32;\n}\npub static B: u32 = *&Q;\nfn main() {}\n").map(|d| d.0), Some(4), "a read through its address");
}

/// #176: an overflow or a division by zero in a constant is rustc's E0080, with its text, at the operation (its
/// parentheses included): each constant's, used or not, not only the first one a fn reads; one that reads such a
/// constant has no error of its own
#[test]
fn evaluated_constant_panics_and_assertions_are_reported() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let src = r#"
const BAD: () = std::panic!("message");
const _: () = { assert!(false); };
const fn bad() -> u8 { core::panic!("const fn") }
const VIA_FN: u8 = bad();
const _: () = assert!(true);
const SAFE: u8 = if true { 7 } else { panic!("untaken") };
const TODO: () = todo!("detail");
const FLAG: bool = false;
const _: () = assert!(!FLAG == true);
const _: () = assert!(!(FLAG | false));
const _: () = assert!(!{ FLAG } == true);
const _: () = assert!(!{ let value = false; value } == true);
const _: () = assert!(!{ let flag: bool = { let value = FLAG; value }; flag });
const _: () = assert!({ let mut value = false; value = !value; value });
const _: () = assert!({ let flag = false; !{ let flag = 0u8; flag } == 255u8 && !flag });
const _: () = assert!(!(false,).0 == true);
const _: () = assert!(![false; 1][0]);
const _: () = assert!(!*&FLAG);
struct Record { flag: bool }
const _: () = assert!(!(Record { flag: false }).flag == true);
trait Flag { const OFF: bool; }
impl Flag for Record { const OFF: bool = false; }
const _: () = assert!(!<Record as Flag>::OFF);
const fn flip(value: bool) -> bool {
    let mut local = value;
    local = !local;
    local
}
const _: () = assert!(flip(false) == true);
struct Flags;
impl Flags { const OFF: bool = false; }
const _: () = assert!(!Flags::OFF == true);
const _: () = assert!(!(true,).0 == true);
fn main() {}
"#;
    let errors = check(src);
    let diagnostics = errors.iter().map(|d| (d.line, d.msg.as_str())).collect::<Vec<_>>();
    assert_eq!(diagnostics, [
        (2, "evaluation panicked: message (E0080)"),
        (3, "assertion failed (E0080)"),
        (5, "evaluation panicked: const fn (E0080)"),
        (8, "evaluation panicked: not yet implemented: detail (E0080)"),
        (34, "assertion failed (E0080)"),
    ]);

    // A let pattern that names an existing constant uses that constant.
    let constant_pattern = "const FLAG: bool = false;\nconst _: () = assert!(!{ let FLAG = 0u8; FLAG } == 255u8);\nfn main() {}";
    let errors = check(constant_pattern);
    let diagnostics = errors.iter().map(|d| (d.line, d.msg.as_str())).collect::<Vec<_>>();
    assert_eq!(diagnostics, [(2, "mismatched types: expected `u8`, found `bool`")]);

    let shadowed = "macro_rules! panic { () => { () }; }\nconst OK: () = panic!();\nfn main() {}";
    let errors = check(shadowed);
    assert!(errors.is_empty(), "{errors:?}");

    let statements = r#"static A: u64 = { { panic!("inner"); 0 } };
const B: u64 = {
    { panic!("before tail"); };
    0
};
const C: u64 = { if false { panic!("untaken") } else { 5 }; 6 };
const D: u64 = { if true { 5 } else { panic!("untaken") }; 6 };
const E: u64 = { 1 + 2; 7 };
const extern "C" fn aborts() { panic!(); }
const _: () = aborts();
fn main() {}"#;
    let errors = check(statements);
    let diagnostics = errors.iter().map(|d| (d.line, d.col, d.msg.as_str())).collect::<Vec<_>>();
    assert_eq!(diagnostics, [
        (1, 21, "evaluation panicked: inner (E0080)"),
        (3, 7, "evaluation panicked: before tail (E0080)"),
        (10, 15, "evaluation panicked: explicit panic (E0080)"),
    ]);
}

#[test]
fn constant_union_reads_validate_scalar_storage() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let source = r#"union U { byte: u8, flag: bool, wide: u32, pointer: &'static u32, word: usize }
const VALUE: U = U { byte: 2 };
const BAD_BOOL: bool = unsafe { VALUE.flag };
const BAD_INT: u32 = unsafe { VALUE.wide };
const BAD_PTR: usize = unsafe { U { pointer: &3 }.word };
const OK: bool = unsafe { U { byte: 1 }.flag };
fn main() {}
"#;
    let diagnostics = session.check(source);
    assert_eq!(diagnostics.len(), 3, "{diagnostics:?}");
    for (line, message) in [
        (3, "expected a boolean"),
        (4, "reading uninitialized memory"),
        (5, "unable to turn pointer into integer"),
    ] {
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains(message)), "{diagnostics:?}");
    }
}

#[test]
fn constants_validate_uninhabited_storage() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let empty = "enum Void {}\nstruct Empty(Void);\n";
    let array = format!("{empty}const INVALID: [Empty; 1] = [unsafe {{ std::mem::transmute(()) }}];\nfn main() {{}}");
    let diagnostics = session.check(&array);
    assert!(diagnostics.iter().any(|d| d.line == 3 && d.msg.contains("uninhabited type")), "{diagnostics:?}");

    let references = format!("{empty}const VALID: &[Void; 0] = &[];\nconst INVALID: &[Void; 1] = unsafe {{ &*(1usize as *const [Void; 1]) }};\nfn main() {{}}");
    let diagnostics = session.check(&references);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].line == 4 && diagnostics[0].msg.contains("pointing to uninhabited type"), "{diagnostics:?}");
}

#[test]
fn constant_index_out_of_bounds_reports_e0080() {
    let src = r#"
const EMPTY: [u8; 0] = [];
const SLICE: &[u8] = &[];
const A: u8 = EMPTY[1];
const B: u8 = (&SLICE)[1];
const C: u8 = [9; 0][0];
static D: u8 = [][0];
const E: u8 = b""[0];
const OK: u8 = [9; 1][0];
fn main() {}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(src);
    let lines = errors.iter().filter(|d| d.msg.contains("the length is 0") && d.msg.contains("E0080"))
        .map(|d| d.line).collect::<Vec<_>>();
    assert_eq!(lines, [4, 5, 6, 7, 8], "{errors:?}");
}

#[test]
fn evaluated_dereference_of_an_integer_pointer_is_rejected() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let errors = check("const BAD: i32 = unsafe {\n    *(42 as *const i32)\n};\nfn main() {}\n");
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("dereferencing a dangling pointer (E0080)")), "{errors:?}");
    let errors = check(r#"
const VALID: i32 = unsafe { *(&5 as *const i32) };
const SKIP: i32 = if false { unsafe { *(42 as *const i32) } } else { 7 };
const HOLD: *const i32 = 42 as *const i32;
const ZST: () = unsafe { *(1 as *const ()) };
fn main() { let _ = (VALID, SKIP, HOLD, ZST); }
"#);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn const_overflow_and_division_by_zero_are_e0080_at_the_operation() {
    let all = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2024, ..Options::default() });
        s.check(src).into_iter().map(|d| (d.line, d.col, d.msg)).collect::<Vec<_>>()
    };
    let e = |l: usize, c: usize, m: &str| (l, c, format!("{m} (E0080)"));
    let over = |l: usize, c: usize, op: &str| e(l, c, &format!("attempt to compute `{op}`, which would overflow"));
    let src = "enum E {\n    OK = 1,\n    BAD = 1 << 99,\n}\nfn main() {}\n";
    assert_eq!(all(src), vec![e(3, 11, "attempt to shift left by `99_i32`, which would overflow")]);
    // (rustc 1.97's errors and places)
    assert_eq!(all("const A: u8 = u8::MAX + 1;\nconst B: i32 = 1 / 0;\nfn main() { let _ = (A, B); }\n"), vec![over(1, 15, "u8::MAX + 1_u8"), e(2, 16, "attempt to divide `1_i32` by zero")], "the issue's");
    let src = "const C: u8 = 200 + 100;\nconst D: i32 = i32::MIN / -1;\nconst E: u32 = 5 % 0;\nconst F: i8 = 0 - 1 - 127 - 1;\nfn main() { let _ = (C, D, E, F); }\n";
    assert_eq!(all(src), vec![over(1, 15, "200_u8 + 100_u8"), over(2, 16, "i32::MIN / -1_i32"), e(3, 16, "attempt to calculate the remainder of `5_u32` with a divisor of zero"), over(4, 15, "i8::MIN - 1_i8")]);
    // (unused; MIN and MAX by name, usize's too; u128's MAX; a shift's right operand of its own type; `-`)
    let src = "const A: u8 = 0 - 255;\nconst B: usize = usize::MAX + 1;\nconst C: u128 = u128::MAX + 1;\nconst D: i16 = -5 / 0;\nconst E: u8 = 1 << 9;\nconst F: u8 = 1u8 << 9u32;\nconst G: i32 = 1 >> 40;\nconst H: i8 = -i8::MIN;\nstatic S: u32 = (1 + 2) * u32::MAX;\nfn main() {}\n";
    assert_eq!(
        all(src),
        vec![
            over(1, 15, "0_u8 - u8::MAX"),
            over(2, 18, "usize::MAX + 1_usize"),
            over(3, 17, "u128::MAX + 1_u128"),
            e(4, 16, "attempt to divide `-5_i16` by zero"),
            e(5, 15, "attempt to shift left by `9_i32`, which would overflow"),
            e(6, 15, "attempt to shift left by `9_u32`, which would overflow"),
            e(7, 16, "attempt to shift right by `40_i32`, which would overflow"),
            e(8, 15, "attempt to negate `i8::MIN`, which would overflow"),
            over(9, 17, "3_u32 * u32::MAX"),
        ]
    );
    // (inside parentheses: at the `(` when they hold just the operation, not a call's; over lines; in a module and a
    // fn body)
    let src = "const A: u8 = 1 + (255 + 1);\nconst B: u8 = ((255 + 1));\nconst C: u8 = (255 + 1 + 0);\nconst D: u8 = id(255 + 1);\nconst E: u16 =   3\n    / 0;\nconst fn id(x: u8) -> u8 { x }\nmod m {\n    pub const Z: i32 = 1 / 0;\n}\nfn main() {\n    const V: i16 = i16::MAX * 2;\n}\n";
    assert_eq!(
        all(src),
        vec![over(1, 19, "u8::MAX + 1_u8"), over(2, 15, "u8::MAX + 1_u8"), over(3, 16, "u8::MAX + 1_u8"), over(4, 18, "u8::MAX + 1_u8"), e(5, 18, "attempt to divide `3_u16` by zero"), e(9, 24, "attempt to divide `1_i32` by zero"), over(12, 20, "i16::MAX * 2_i16")]
    );
    // (in a const fn: at the call; `<<` keeps the bits, so `-` overflows)
    let src = "const fn f(x: u8) -> u8 {\n    x + 1\n}\nconst CF: u8 = 1 + f(255);\nconst N: i32 = -(1 << 31);\nconst OK1: u64 = 1 << 40;\nconst OK2: u8 = !(1 << 7);\nconst OK3: u8 = b'z' - b'a' + f(3);\nfn main() {}\n";
    assert_eq!(all(src), vec![over(4, 20, "u8::MAX + 1_u8"), e(5, 16, "attempt to negate `i32::MIN`, which would overflow")]);
    // (an initializer with a `;` in a literal or a comment)
    let src = "const A: u8 = b';' + 255;\nconst B: u8 = 255 /* ; */ + 1;\nconst C: u8 = 255 // ;\n    + 1;\nconst D: u8 = '\\'' as u8 + 255;\nconst E: u8 = b\"a;b\"[1] + 255;\nfn main() {}\n";
    assert_eq!(all(src), vec![over(1, 15, "59_u8 + u8::MAX"), over(2, 15, "u8::MAX + 1_u8"), over(3, 15, "u8::MAX + 1_u8"), over(5, 15, "39_u8 + u8::MAX"), over(6, 15, "59_u8 + u8::MAX")]);
    // (in a condition, an index, `&&` / `||`, and an array, a tuple or a struct written in the initializer)
    let src = "const C: u8 = if 1u8 / 0 == 0 { 1 } else { 2 };\nconst D: u8 = [1u8, 2][(255u8 + 1) as usize];\nconst E: bool = 1u8 / 0 == 0 && true;\nconst F: bool = false || 255u8 + 1 == 0;\nconst G: u8 = [255u8 + 1][0];\nconst H: u8 = (255u8 + 1,).0;\nstruct S { x: u8 }\nconst I: u8 = S { x: 255u8 + 1 }.x;\nfn main() {}\n";
    let div = |l: usize, c: usize| e(l, c, "attempt to divide `1_u8` by zero");
    let max1 = |l: usize, c: usize| over(l, c, "u8::MAX + 1_u8");
    assert_eq!(all(src), vec![div(1, 18), max1(2, 24), div(3, 17), max1(4, 26), max1(5, 16), max1(6, 16), max1(8, 22)]);
    // Referenced associated constants and macro-generated declarations point to the failing operator.
    let src = "struct T;\nimpl T {\n    const W: u8 = 0 - 1;\n}\nconst X: u8 = T::W + 0;\nmacro_rules! k {\n    ($n:ident) => {\n        const $n: u8 = 255 + 1;\n    };\n}\nk!(M);\nfn main() {}\n";
    assert_eq!(all(src), vec![over(3, 19, "0_u8 - 1_u8"), max1(8, 24)]);
    // Independent constants with identical messages both have a primary diagnostic.
    let src = "const A: u8 = 200 + 100;\nstruct T;\nimpl T {\n    const W: u8 = 200 + 100;\n}\nconst X: u8 = T::W + 0;\nfn main() {}\n";
    assert_eq!(all(src), vec![over(1, 15, "200_u8 + 100_u8"), over(4, 19, "200_u8 + 100_u8")]);
    // (one a macro writes that reads a constant whose error is placed: that one's only)
    let src = "const Y: u8 = 200 + 100;\nmacro_rules! k {\n    ($n:ident) => {\n        const $n: u8 = Y + 0;\n    };\n}\nk!(X);\nfn main() {}\n";
    assert_eq!(all(src), vec![over(1, 15, "200_u8 + 100_u8")]);
    // These uses all report the operation in the same associated constant.
    let src = "struct T;\nimpl T {\n    const W: u8 = 255 + 1;\n}\nconst X: u8 = T::W & 1;\nconst B: bool = T::W == 0;\nconst C: u8 = T::W ^ 1 | 0;\nconst D: u8 = !T::W;\nfn main() {}\n";
    assert_eq!(all(src), vec![max1(3, 19)]);
    let src = "macro_rules! unused { () => { const A: u8 = 1 / 0; }; }\nconst A: u8 = 255 + 1;\nfn main() {}";
    assert_eq!(all(src), vec![max1(2, 15)]);
    let src = "static mut A: u8 = 255 + 1;\nfn main() {}";
    assert_eq!(all(src), vec![max1(1, 20)]);
    let src = "const B: u8 = 255+1;\nconst A: u8 = if false { B } else { 255+1 };\nfn main() { let _ = A; }";
    assert_eq!(all(src), vec![max1(1, 15), max1(2, 37)]);
    let src = "struct S { bytes: [u8; 2] }\nconst _: u8 = 255+1;\nconst _: (u8, u8) = (1, 255+1);\nconst X: S = S { bytes: [0, 255+1] };\nfn main() {}";
    assert_eq!(all(src), vec![max1(2, 15), max1(3, 25), max1(4, 29)]);
    let src = "#![allow(arithmetic_overflow)]\nstruct T<X>(X);\nimpl<X> T<X> { const BAD: u8 = 255+1; }\nfn main() {}";
    assert!(all(src).is_empty());
    // (the declaration, not one in a comment or a string)
    let src = "// const A: u8 = 1 / 0;\n/* const A: u8 = 1 / 0; */\nconst S: &str = \"const A: u8 = 1 / 0;\";\nconst A: u8 = 255 + 1;\nfn main() {}\n";
    assert_eq!(all(src), vec![max1(4, 15)]);
    // (`pow` and `abs`: the operation in core that overflows, at the call)
    let src = "const P: u8 = 2u8.pow(8);\nconst Q: i8 = i8::MIN.abs();\nconst V: i32 = (3i32.pow(21));\nconst W: u64 = 10u64.pow(20);\nconst X: i16 = (-2i16).pow(15) - 1;\nconst Y: u8 = 3u8.pow(5) + 2u8.pow(7);\nconst OK: u32 = 2u32.pow(31) + 7i8.abs() as u32;\nfn main() {}\n";
    assert_eq!(
        all(src),
        vec![
            over(1, 15, "16_u8 * 16_u8"),
            e(2, 15, "attempt to negate `i8::MIN`, which would overflow"),
            over(3, 16, "243_i32 * 43046721_i32"),
            over(4, 16, "10000_u64 * 10000000000000000_u64"),
            over(5, 16, "i16::MIN - 1_i16"),
            over(6, 15, "243_u8 + 128_u8"),
        ]
    );
    // (a constant that reads one: rustc's error is the one it reads, used or not)
    let src = "const Y: u8 = 200 + 100;\nconst X: u8 = Y + 0;\nfn main() { let _ = X; }\n";
    assert_eq!(all(src), vec![over(1, 15, "200_u8 + 100_u8")]);
    assert_eq!(all("const Y: u8 = 200 + 100;\nconst X: u8 = Y + 0;\nfn main() {}\n"), vec![over(1, 15, "200_u8 + 100_u8")]);
    assert_eq!(all("const A: u8 = 255;\nconst B: i8 = -128;\nconst C: u32 = !0 >> 1;\nconst D: usize = usize::MAX / 2 + 1;\nfn main() { let _ = (A, B, C, D); }\n"), vec![], "no overflow");
}

#[test]
fn macro_parameters_no_matcher_binds() {
    // (rustc 1.100, where the rule is used: at the `$name` in its body; an inner `macro_rules!`'s own `$x` is fine)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(first("macro_rules! m {\n    (begin $ard:ident end) => {\n        [$arg]\n    };\n}\nfn main() {\n    let x = 1;\n    let _ = m![begin x end];\n}\n"), Some((3, "cannot find macro parameter `$arg` in this scope".to_string())), "a typo");
    assert_eq!(first("macro_rules! m {\n    (begin $($ard:ident),* end) => {\n        [$($arg),*]\n    };\n}\nfn main() {\n    let x = 1;\n    let _ = m![begin x end];\n}\n"), Some((3, "attempted to repeat an expression containing no syntax variables matched as repeating at this depth".to_string())), "a repetition");
    assert_eq!(first("macro_rules! outer {\n    ($n:ident) => {\n        macro_rules! $n {\n            ($x:expr) => { $x + 1 };\n        }\n    };\n}\nouter!(inner);\nfn main() {\n    let _ = inner!(2);\n}\n"), None, "an inner macro's own parameter");
}

#[test]
fn a_for_loop_over_a_struct_with_its_own_next() {
    // (rustc 1.100: E0277 at the expression; an Iterator impl's `next` is fine)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let s = "struct M { x: isize }\nimpl M {\n    fn next(&mut self) -> Option<isize> { Some(self.x) }\n}\nfn main() {\n    let bogus = M { x: 1 };\n    for x in bogus {\n        let _ = x;\n    }\n}\n";
    assert_eq!(first(s), Some((7, 14, "`M` is not an iterator (E0277)".to_string())));
    let ok = "struct C(u8);\nimpl Iterator for C {\n    type Item = u8;\n    fn next(&mut self) -> Option<u8> { None }\n}\nfn main() {\n    for x in C(3) { let _ = x; }\n}\n";
    assert_eq!(first(ok), None);
}

#[test]
fn renamed_groups_and_derives_by_std_paths() {
    // (rustc 1.100: a group or a glob has no name to rename; a derive of a name std's root does not have. `extern "C"
    // mod foo;` is srcmap's, missing_mod_tests)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let m = "mod foo {\n    pub fn bar() {}\n}\nfn main() {}\n";
    assert_eq!(first(&format!("use foo::{{bar}} as baz;\n{m}")), Some((1, 16, "expected `;`, found keyword `as`".to_string())));
    assert_eq!(first(&format!("use foo::* as baz;\n{m}")), Some((1, 12, "expected `;`, found keyword `as`".to_string())));
    assert_eq!(first(&format!("use foo::{{bar as baz}};\n{m}")).map(|e| e.2).filter(|e| e.contains("found keyword")), None);
    let e = first("#[derive(\n    core::RustcDecodable,\n)]\nstruct S;\nfn main() {}\n");
    assert_eq!(e.map(|e| (e.0, e.2)), Some((2, "cannot find `RustcDecodable` in `core`".to_string())));
    assert_eq!(first("#[derive(core::clone::Clone, ::std::marker::Copy)]\nstruct S;\nfn main() {}\n"), None);
}

#[test]
fn macro_matchers_rustc_rejects_what_follows_a_fragment_in_and_names_bound_twice() {
    // (rustc 1.100's check_matcher: `expr` is followed by `=>` `,` `;` only, `ty` / `path` by a few more, `pat` by
    // `|` before edition 2021 only; a name bound twice in one matcher)
    let first = |src: &str, edition: u16| {
        let mut s = Session::new(Options { jobs: 1, edition, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e = |l: usize, m: &str| Some((l, m.to_string()));
    assert_eq!(first("macro_rules! m {\n    ($e:expr +) => ()\n}\nfn main() {}\n", 2021), e(2, "`$e:expr` is followed by `+`, which is not allowed for `expr` fragments"));
    assert_eq!(first("macro_rules! m {\n    ( $a:expr $($b:tt)* ) => { };\n}\nfn main() {}\n", 2021), e(2, "`$a:expr` is followed by `$b:tt`, which is not allowed for `expr` fragments"));
    assert_eq!(first("macro_rules! m {\n    ($($ty:ty)-+) => ();\n}\nfn main() {}\n", 2021), e(2, "`$ty:ty` is followed by `-`, which is not allowed for `ty` fragments"));
    let or = "macro_rules! m { ($x:pat | $y:pat) => {} }\nfn main() {}\n";
    assert_eq!(first(or, 2021), e(1, "`$x:pat` is followed by `|`, which is not allowed for `pat` fragments"));
    assert_eq!(first(or, 2018), None);
    let ok = "macro_rules! m {\n    ($e:expr => $t:ty, $p:path { $b:block }) => {};\n    ($($e:expr),* ; $($t:ty)|*) => {};\n    ($($x:pat_param)|+ if $c:expr) => {};\n}\nfn main() {}\n";
    assert_eq!(first(ok, 2021), None);
    assert_eq!(first("macro_rules! m {\n    ($a:ident, $($a:ident),*) => {};\n}\nfn main() {}\n", 2021), e(2, "duplicate matcher binding"));
    assert_eq!(first("macro_rules! m {\n    ($a:ident) => {};\n    ($a:path) => {};\n}\nfn main() {}\n", 2021), None);
}

#[test]
fn macro_matchers_with_no_fragment_no_repetition_operator_or_an_empty_repetition() {
    // (rustc 1.100, at its line and column: a `$name` with no fragment specifier, at the `$`; a `$( .. )` with no `*` /
    // `+` / `?` (a closing delimiter after it is no separator), and a repetition with no separator that can match
    // nothing, at the `(` of `$(`. `$crate` and a separator before the operator are fine)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize, m: &str| Some((l, c, m.to_string()));
    assert_eq!(first("macro_rules! m {\n    ($a) => {};\n}\nfn main() {}\n"), e(2, 6, "missing fragment specifier"));
    assert_eq!(first("macro_rules! m {\n    (($($b:tt))*) => {};\n}\nfn main() {}\n"), e(2, 8, "expected one of: `*`, `+`, or `?`"));
    assert_eq!(first("macro_rules! m {\n    ($()*) => {};\n}\nfn main() {}\n"), e(2, 7, "repetition matches empty token tree"));
    assert_eq!(first("macro_rules! m {\n    ($($v:vis)*) => {};\n}\nfn main() {}\n"), e(2, 7, "repetition matches empty token tree"));
    assert_eq!(first("macro_rules! m {\n    ($($a:ident),* $crate) => {};\n    ($($x:tt);* ) => {};\n}\nfn main() {}\n"), None);
    // (a nested repetition separated by `::` can match nothing too; one that must match a token is fine)
    assert_eq!(first("macro_rules! m { ($($($i:ident)::*)*) => {} }\nfn main() {}\n"), e(1, 20, "repetition matches empty token tree"));
    assert_eq!(first("macro_rules! m { ($($($i:ident)::+)*) => {} }\nfn main() {}\n"), None);
}

#[test]
fn a_doc_comment_the_source_ends_in() {
    // (rustc 1.100: "expected item after doc comment" at the comment; one before an item documents it)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let e = |l: usize, c: usize| Some((l, c, "expected item after doc comment".to_string()));
    assert_eq!(first("fn main() {}\n/// hi\n"), e(2, 1));
    // (the last of several, past plain comments; a block doc comment at its start)
    assert_eq!(first("fn main() {}\n/// a\n/// b\n// plain\n"), e(3, 1));
    assert_eq!(first("fn main() {}\n/** a */\n"), e(2, 1));
    assert_eq!(first("fn main() {}\n//// four slashes are a plain comment\n"), None);
    assert_eq!(first("fn main() {}\n/// hi\nfn f() {}\n"), None);
    // (a plain block comment after the doc is whitespace; a `/**` inside a line comment or a block comment opens no doc)
    assert_eq!(first("fn main() {}\n/// hi\n/* plain */\n"), e(2, 1));
    assert_eq!(first("fn main() {} // /** text */\n"), None);
    assert_eq!(first("fn main() {}\n/* outer /** nested */ */\n"), None);
    assert_eq!(first("fn main() {}\nconst S: &str = \"/// in a string\";\n"), None);
    // (the doc comment of a `macro_rules!` the source ends in, which the expansion takes out of the text: cfg-if's)
    assert_eq!(first("fn main() {}\n/// The macro.\n#[macro_export]\nmacro_rules! m { () => {} }\n"), None);
}

#[test]
fn types_that_nothing_declares_in_impl_headers_and_type_aliases() {
    // (rustc 1.100's E0412 "cannot find type `B` in this scope": at the impl header (not a member that uses it), at a
    // type alias's right-hand side (not the fn that names the alias), and in an impl with no members)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let at = |src: &str| first(src).map(|e| e.0);
    assert_eq!(at("struct Core<T>(T);\nimpl Core<XXX> {\n    pub fn spawn(self) {}\n}\nfn main() {}\n"), Some(2));
    assert_eq!(at("type Foo = Bar;\nfn check(f: impl FnOnce(Foo), val: Foo) {\n    f(val);\n}\nfn main() {}\n"), Some(1));
    assert_eq!(first("struct A;\nimpl A<B> {}\nfn main() {}\n"), Some((2, "cannot find type `B` in this scope (E0412)".to_string())));
    // (not a lifetime of a higher-ranked binder, or a fn pointer's parameter name)
    assert_eq!(first("trait Tr {}\nimpl<F> Tr for (F, for<'A> fn(&'A ())) {}\nfn main() {}\n"), None);
    assert_eq!(first("trait Local {}\nimpl Local for fn(Arg: u8) {}\nfn main() {}\n"), None);
    // (not a const generic argument's const, std's types and traits, an impl's own parameters, or `->` in a bound)
    let ok = "struct V<const N: usize>;\nconst L: usize = 2;\ntrait Tr {}\nimpl Tr for V<L> {}\nimpl<T> Tr for Box<T> {}\n\
              impl<'a, F: Fn(&'a i32) -> &'a i32> Tr for Option<F> {}\nimpl<'a, A> Tr for &'a (dyn for<'x> Fn(&'x A) + 'a) {}\nfn main() {}\n";
    assert_eq!(first(ok), None);
}

#[test]
fn a_name_a_macro_argument_writes_is_reported_at_the_argument() {
    // (rustc 1.100: "cannot find value `x` in this scope" at the `x` the call passes, not at the call)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check("macro_rules! foo {\n    ($id: ident) => {\n        $id\n    }\n}\nfn main() {\n    foo!(\n        x\n    );\n}\n");
    assert_eq!(d.first().map(|d| (d.line, d.col)), Some((8, 9)), "{d:?}");
    // (by tokens: a `)` in a string argument closes nothing)
    let d = s.check("macro_rules! m { ($s:literal, $id:ident) => { $id } }\nfn main() {\n    m!(\")\",\n        x\n    );\n}\n");
    assert_eq!(d.first().map(|d| (d.line, d.col)), Some((4, 9)), "{d:?}");
    // (a name the definition writes itself: in its body, as rustc reports it)
    let d = s.check("macro_rules! m {\n    ($unused:ident) => { x };\n}\nfn main() {\n    m!(\n        x\n    );\n}\n");
    assert_eq!(d.first().map(|d| (d.line, d.col)), Some((2, 26)), "{d:?}");
}

#[test]
fn an_unimported_constant_does_not_make_a_match_non_exhaustive() {
    let src = r#"
mod vals {
    pub const lowercase: i32 = 2;
}

fn main() {
    match 3i32 {
        lowercase => { let _ = lowercase; }
    }
}
"#;
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = s.check(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn literal_patterns_wrap_to_the_scrutinee_type() {
    // (rustc 1.100: with overflowing_literals allowed, `256` and `512` of a `u8` are both 0, so the second arm is
    // unreachable under deny(unreachable_patterns))
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check("#![allow(overflowing_literals)]\n#![deny(unreachable_patterns)]\nfn t(v: u8) {\n    match v {\n        256 => {}\n        512 => {}\n        _ => {}\n    }\n}\nfn main() { t(1); }\n");
    assert_eq!(d.first().map(|d| (d.line, d.msg.as_str())), Some((6, "unreachable pattern")), "{d:?}");
}

#[test]
fn match_arms_preserve_the_type_of_pattern_bound_numbers() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let bad = "fn main() {\n    let _ = match Some(42) {\n        Some(value) => value,\n        None => { 0; },\n    };\n}";
    let diagnostics = check(bad);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, 4, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("expected `i32`, found `()`"), "{diagnostics:?}");

    let good = "fn main() { let value: i16 = match Some(42) { Some(value) => value, None => 0 }; assert_eq!(value, 42); }";
    let diagnostics = check(good);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn no_rules_expected_at_the_furthest_token_a_rule_reaches() {
    // (rustc 1.100: "no rules expected `!`" at the `//!` a `(#[$m:meta])` rule cannot take, not at the call)
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check("macro_rules! outer {\n    (#[$outer:meta]) => ()\n}\nouter! {\n    //! Inner\n}\nfn main() {}\n");
    assert_eq!(d.first().map(|d| (d.line, d.msg.as_str())), Some((5, "no rules expected `!`")), "{d:?}");
}

#[test]
fn integer_ranges_in_exhaustiveness_and_usefulness() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let exhaustive = r#"
        const CUT: i8 = -4 - 1;
        fn main() {
            match (-9i8, true) {
                (i8::MIN..CUT, _) => {}
                (CUT..=i8::MAX, true) => {}
                (CUT..=i8::MAX, false) => {}
            }
            match u128::MAX {
                0..u128::MAX => {}
                u128::MAX => {}
            }
        }
    "#;
    let errors = check(exhaustive);
    assert!(errors.is_empty(), "{errors:?}");

    let guarded = "fn main() { match 0u8 { 0..128 => {}, 128..=255 if true => {} } }";
    let errors = check(guarded);
    assert!(errors.iter().any(|d| d.msg.contains("non-exhaustive patterns: `128`")), "{errors:?}");

    let unreachable = "#![deny(unreachable_patterns)]\nfn main() { match -1i8 { -4..=4 => {}, -2..=2 => {}, _ => {} } }";
    let errors = check(unreachable);
    assert!(errors.iter().any(|d| d.msg.contains("unreachable pattern")), "{errors:?}");
}

#[test]
fn structural_constant_patterns_cover_their_values() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let declarations = "#[derive(PartialEq)] enum Kind { A, B }\n#[derive(PartialEq)] struct Key(Kind, i8);\nimpl Key { const FIRST: Key = Key(Kind::A, -1); }\n";
    let source = format!("{declarations}fn examine(key: Key) {{\n    match key {{ Key::FIRST => {{}} }}\n}}\nfn main() {{}}");
    let diagnostics = check(&source);
    assert!(diagnostics.iter().any(|d| d.line == 5 && d.msg.contains("non-exhaustive patterns")), "{diagnostics:?}");

    let source = format!("{declarations}fn examine(key: Key) {{\n    match key {{ Key::FIRST => {{}}, Key(Kind::A, ..=-2 | 0..) => {{}}, Key(Kind::B, _) => {{}} }}\n}}\nfn main() {{}}");
    let diagnostics = check(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn byte_literals_participate_in_integer_pattern_checks() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let errors = check("fn main() { match 0u8 { b'a' => {} } }");
    assert!(errors.iter().any(|d| d.msg.contains("non-exhaustive patterns")), "{errors:?}");

    let errors = check("#![deny(unreachable_patterns)]\nfn main() { match b'a' { b'a' => {}, 97 => {}, _ => {} } }");
    assert!(errors.iter().any(|d| d.msg.contains("unreachable pattern")), "{errors:?}");
}

#[test]
fn range_patterns_need_ordered_constant_endpoints() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (items, value, pattern, code) in [
        ("", "0i32", "-1..=-12", "E0030"),
        ("", "0i32", "-2..-2", "E0579"),
        ("", "0u64", "0xFFFF_FFFF_FFFF_FFFF..=1", "E0030"),
        ("", "0u128", "u128::MAX..=1", "E0030"),
        ("", "'x'", "'z'..='a'", "E0030"),
        ("const LOW: u8 = 4 + 2;", "0u8", "LOW..=5", "E0030"),
        ("static TOP: u8 = 5;", "0u8", "0..=TOP", "E0158"),
        ("mod m { pub static TOP: u8 = 5; }", "0u8", "0..=m::TOP", "E0158"),
        ("", "0i32", "0..=local", "E0080"),
    ] {
        let source = format!("{items}\nfn main() {{\n    let local = 5;\n    match {value} {{\n        {pattern} => {{}}, _ => {{}}\n    }}\n}}");
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 5, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(code), "{diagnostics:?}");
    }
    let good = "const LOW: i32 = -7; fn main() { match -5 { LOW..-1 => {}, -1..=-1 => {}, _ => {} } }";
    let diagnostics = check(good);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn unreachable_slice_patterns() {
    // (rustc 1.100 under deny(unreachable_patterns): a slice pattern of `[T]` covered by the arms before it, by length
    // and elements; `[x, ..]` covers every length from 1 on)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let un = |l: usize| Some((l, "unreachable pattern".to_string()));
    assert_eq!(first("#![deny(unreachable_patterns)]\nfn f(s: &[bool]) {\n    match s {\n        [true, ..] => {}\n        [true] => {}\n        [..] => {}\n    }\n}\nfn main() { f(&[]); }\n"), un(5));
    assert_eq!(first("#![deny(unreachable_patterns)]\nfn f(s: &[u8]) {\n    match *s {\n        [] => {}\n        [_, ..] => {}\n        _ => {}\n    }\n}\nfn main() { f(&[]); }\n"), un(6));
    assert_eq!(first("#![deny(unreachable_patterns)]\nfn f(s: &[u8]) {\n    match s {\n        [1, ..] => {}\n        [.., 2] => {}\n        [_, _] => {}\n        _ => {}\n    }\n}\nfn main() { f(&[]); }\n"), None);
    assert_eq!(first("#![deny(unreachable_patterns)]\nfn f(s: &[bool]) {\n    match s {\n        [] => {}\n        [true, ..] => {}\n        [.., false] => {}\n        _ => {}\n    }\n}\nfn main() { f(&[false, true]); }\n"), None);
    assert_eq!(first("#![deny(unreachable_patterns)]\nfn f(s: &[u8]) {\n    match s {\n        b\"\\x41B\" => {}\n        [b'A', 66] => {}\n        _ => {}\n    }\n}\nfn main() { f(&[]); }\n"), un(5));
    assert_eq!(first("#![deny(unreachable_patterns)]\nfn f(s: &[u8]) {\n    match s {\n        b\"X\" => {}\n        b\"A\" | b\"B\" => {}\n        b\"B\" => {}\n        _ => {}\n    }\n}\nfn main() { f(&[]); }\n"), un(6));
    assert_eq!(first("#![deny(unreachable_patterns)]\nconst AB: &[u16] = &[65, 66];\nfn f(s: &[u16]) {\n    match s {\n        AB => {}\n        [65, 66] => {}\n        _ => {}\n    }\n}\nfn main() { f(&[]); }\n"), un(6));
    assert_eq!(first("#![deny(unreachable_patterns)]\nconst BYTES: [u8; 2] = [65, 66];\nfn f(s: [u8; 2]) {\n    match s {\n        [65, 66] => {}\n        BYTES => {}\n        _ => {}\n    }\n}\nfn main() { f([0, 0]); }\n"), un(6));
    assert_eq!(first("fn f(s: &[u8]) {\n    match s {\n        b\"\" => {}\n    }\n}\nfn main() { f(&[]); }\n"), Some((2, "non-exhaustive patterns: `&[_]` not covered (E0004)".to_string())));
}

#[test]
fn const_patterns_with_required_reference_cycles() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let cyclic = "#[derive(PartialEq)]\nstruct Node(&'static Node);\nstatic LOOP: Node = Node(&LOOP);\nconst C: &Node = &LOOP;\nfn main() {\n    if let C = C {}\n}\n";
    assert_eq!(first(cyclic), Some((6, "constant C cannot be used as pattern: its type references itself".to_string())));
    let finite = "#[derive(PartialEq)]\nstruct Node(Option<&'static Node>);\nstatic END: Node = Node(None);\nconst C: &Node = &END;\nfn main() {\n    if let C = C {}\n}\n";
    assert_eq!(first(finite), None);
}

#[test]
fn a_macro_export_beside_a_reexport_of_std_s_macro() {
    // (rustc 1.100: `pub use std::panic;` brings the macro `panic!` too, so a `#[macro_export] macro_rules! panic` is
    // E0255 at the macro; a re-export of a fn or a module of another name is no conflict)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(first("pub use std::panic;\n\n#[macro_export]\nmacro_rules! panic { () => {} }\n\nfn main() {}\n"), Some((4, 1, "the name `panic` is defined multiple times (E0255)".to_string())));
    assert_eq!(first("pub use std::mem::swap;\n#[macro_export]\nmacro_rules! swap { () => {} }\nfn main() {}\n"), None);
}

#[test]
fn std_deref_calls_of_bounded_parameters_in_library_bodies() {
    // (`v.deref_mut()` of a `&mut T` with `T: DerefMut`, `b.deref()` of a `&B` with `B: ByteSlice` (Deref its
    // supertrait): the bound's impl, T's / B's own, not std's of the reference (wasm-bindgen's Nullable, zerocopy's
    // Ref::bytes))
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("std_deref_bounded_parameters");
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("lib.rs");
    let library = zustc::session::CrateSpec {
        name: "bounded_deref".into(), root: source.clone(), display: "lib.rs".into(), lib: true,
        edition: None, exe: None, deps: vec![], aliases: vec![], features: vec![], cfgs: vec![],
        env: vec![], native_archives: vec![], proc_macro: None, proc_macro_key: None, derive_helpers: vec![], shared: false, cap_lints: false, test: false,
    };
    std::fs::write(&source, r#"
use std::ops::{Deref, DerefMut};
pub struct Nullable<T>(Option<T>);
impl<T: Deref> Nullable<T> {
    pub fn as_deref(&self) -> Option<&T::Target> { self.0.as_ref().map(|v| v.deref()) }
}
impl<T: DerefMut> Nullable<T> {
    pub fn as_deref_mut(&mut self) -> Option<&mut T::Target> { self.0.as_mut().map(|v| v.deref_mut()) }
}
pub trait ByteSlice: Deref<Target = [u8]> + Sized {}
impl<'a> ByteSlice for &'a [u8] {}
pub struct Ref<B>(B);
impl<B: ByteSlice> Ref<B> {
    fn as_byte_slice(&self) -> &B { &self.0 }
    pub fn bytes(r: &Self) -> &[u8] { r.as_byte_slice().deref() }
}
"#).unwrap();
    let mut session = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
    let checked = session.check_workspace(std::slice::from_ref(&library), &dir.join("target"), vec![]).unwrap();
    assert!(checked[0].errors.is_empty(), "{:?}", checked[0].errors);
}

#[test]
fn btreemap_lookup_uses_borrow_bounds_in_library_bodies() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("btreemap_borrow_bounds");
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("lib.rs");
    let valid = r#"
use std::borrow::Borrow;
use std::collections::BTreeMap;

pub fn get<'a, Q: ?Sized + Ord>(map: &'a BTreeMap<String, i32>, key: &Q) -> Option<&'a i32>
where
    String: Borrow<Q>,
{
    map.get(key)
}
"#;
    let library = zustc::session::CrateSpec {
        name: "borrowed_keys".into(), root: source.clone(), display: "lib.rs".into(), lib: true,
        edition: None, exe: None, deps: vec![], aliases: vec![], features: vec![], cfgs: vec![],
        env: vec![], native_archives: vec![], proc_macro: None, proc_macro_key: None, derive_helpers: vec![], shared: false, cap_lints: false, test: false,
    };
    let check = |text: &str| {
        std::fs::write(&source, text).unwrap();
        let mut session = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
        let mut checked = session.check_workspace(std::slice::from_ref(&library), &dir.join("target"), vec![]).unwrap();
        std::mem::take(&mut checked[0].errors)
    };
    let errors = check(valid);
    assert!(errors.is_empty(), "{errors:?}");
    let invalid = valid.replace("where\n    String: Borrow<Q>,\n", "");
    let errors = check(&invalid);
    assert!(errors.iter().any(|error| error.contains("String: Borrow<") && error.contains("E0277")), "{errors:?}");

    let errors = check(r#"
use std::collections::BTreeMap;
pub fn get(map: &BTreeMap<String, i32>) -> Option<&i32> {
    map.get(&0u8)
}
"#);
    assert!(errors.iter().any(|error| error.contains("String: Borrow<u8>") && error.contains("E0277")), "{errors:?}");

    let errors = check(r#"
use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct Query(u8);
impl Borrow<Query> for String {
    fn borrow(&self) -> &Query { unreachable!() }
}
pub fn get<'a>(map: &'a BTreeMap<String, i32>, key: &Query) -> Option<&'a i32> {
    map.get(key)
}
pub fn get_cstr<'a>(map: &'a BTreeMap<CString, i32>, key: &CStr) -> Option<&'a i32> {
    map.get(key)
}
"#);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn standard_borrow_ufcs_needs_an_import_or_a_qualified_path() {
    let unimported = r#"fn main() { let _ = Borrow::<u32>::borrow(&7u32); }"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    session.keep_for_edits();
    let mut check = |src: &str| session.check(src);
    for import in [
        "use std::borrow::Borrow;",
        "use core::borrow::{self, Borrow};",
        "use std::borrow::*;",
        "use std::borrow::Borrow as r#Borrow;",
        "mod traits { pub use core::borrow::Borrow; } use traits::Borrow;",
        "mod traits { pub use core::borrow::Borrow; } use traits::*;",
        "mod traits { pub use core::borrow::Borrow as r#temporary; } use traits::r#temporary as Borrow;",
    ] {
        let diagnostics = check(&format!("{import}\n{unimported}"));
        assert!(diagnostics.is_empty(), "{import}: {diagnostics:?}");
    }
    for import in ["", "use std::borrow::Borrow as _;", "use std::borrow::Borrow as Alias;",
        "fn elsewhere() { use std::borrow::Borrow; }",
    ] {
        let diagnostics = check(&format!("{import}\n{unimported}"));
        assert!(diagnostics.iter().any(|d| d.msg.contains("cannot find")), "{import}: {diagnostics:?}");
    }

    let method = r#"use std::borrow::Borrow as _; fn main() { let _: &u32 = 7u32.borrow(); }"#;
    let diagnostics = check(method);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let qualified = unimported.replace("Borrow", "std::borrow::Borrow");
    let diagnostics = check(&qualified);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn std_function_and_macro_reexports_in_check_and_build() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("std_macro_reexports");
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("main.rs");
    let crates = [zustc::session::CrateSpec {
        name: "app".into(), root: source.clone(), display: "main.rs".into(), lib: false, edition: None, exe: Some("app".into()),
        deps: vec![], aliases: vec![], features: vec![], cfgs: vec![], env: vec![], native_archives: vec![], proc_macro: None, proc_macro_key: None, derive_helpers: vec![], shared: false, cap_lints: false, test: false,
    }];
    for (path, name, conflict) in [
        ("std::fmt::write", "write", false),
        ("std::fmt::format", "format", false),
        ("std::fmt::write as w", "w", false),
        ("std::write", "write", true),
        ("::core::{write as w}", "w", true),
        ("std::prelude::v1::write", "write", true),
    ] {
        let src = format!("pub use {path};\n#[macro_export]\nmacro_rules! {name} {{ () => {{}} }}\nfn main() {{}}\n");
        std::fs::write(&source, &src).unwrap();
        let mut session = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
        let expected = conflict.then(|| format!("the name `{name}` is defined multiple times (E0255)"));
        session.keep_for_edits();
        for text in [&src, &src.replace("fn main() {}", "fn main() { let _ = 0; }")] {
            assert_eq!(session.check(text).first().map(|d| d.msg.clone()), expected, "check {path}");
        }
        let err = session.build_path(&source, "main.rs", &dir.join("app")).err();
        assert_eq!(err, expected.as_ref().map(|msg| format!("3:1: {msg}")), "build {path}");
        let workspace = session.check_workspace(&crates, &dir.join("target"), vec![]).unwrap();
        assert_eq!(workspace[0].errors, expected.iter().map(|s| format!("main.rs:3:1: {s}")).collect::<Vec<_>>(), "workspace {path}");
    }
}

#[test]
fn dependency_crate_import_can_shadow_the_std_crate() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("std_macro_dep_import");
    std::fs::create_dir_all(&dir).unwrap();
    let spec = |name: &str, lib| zustc::session::CrateSpec {
        name: name.into(), root: dir.join(format!("{name}.rs")), display: format!("{name}.rs"), lib, edition: None,
        exe: None, deps: vec![], aliases: vec![], features: vec![], cfgs: vec![], env: vec![], native_archives: vec![], proc_macro: None, proc_macro_key: None, derive_helpers: vec![], shared: false, cap_lints: false, test: false,
    };
    let helper = spec("helper", true);
    std::fs::write(&helper.root, "pub fn write() {} pub mod platform { pub fn write() {} } pub use crate::platform as api;").unwrap();
    for dep in ["helper", "renamed"] {
        let mut app = spec("app", false);
        app.deps.push("helper".into());
        if dep != "helper" { app.aliases.push((dep.into(), "helper".into())); }
        for (suffix, conflict) in [("", false), ("::platform", false), ("::api", false), ("::write", true)] {
            // Module reexports exercise the namespace check alone. Direct module imports also
            // exercise value lookup at the call.
            let call = if suffix == "::api" { "" } else { "write();" };
            let src = format!("use {dep}{suffix} as std; use std::write;
#[macro_export] macro_rules! write {{ () => {{}} }}
fn main() {{ {call} }}");
            std::fs::write(&app.root, src).unwrap();
            for lib in [false, true] {
                app.lib = lib;
                let mut s = Session::new(Options { no_cache: true, ..Options::default() });
                let checks = s.check_workspace(&[helper.clone(), app.clone()], &dir.join(dep), vec![]).unwrap();
                if !conflict { assert!(checks.iter().all(|c| c.errors.is_empty() && c.blocked_by.is_none()), "{dep}{suffix} lib={lib}: {checks:?}"); }
                assert_eq!(checks.iter().any(|c| c.errors.iter().any(|e| e.contains("E0255"))), conflict, "{dep}{suffix}: {checks:?}");
            }
        }
    }
    // A successful preparation that imported a dependency module must be invalidated if the
    // dependency replaces it with a function. The unchanged consumer then imports std's macro.
    let mut app = spec("cached_app", false);
    app.deps.push("helper".into());
    std::fs::write(&app.root, "use helper::name as std; use std::write;
#[macro_export] macro_rules! write { () => {} }
fn main() {}").unwrap();
    let target = dir.join(format!("cache-{}", std::process::id()));
    let mut s = Session::new(Options::default());
    for (item, conflict) in [("pub mod name { pub fn write() {} }", false), ("pub fn name() {}", true)] {
        std::fs::write(&helper.root, item).unwrap();
        let checks = s.check_workspace(&[helper.clone(), app.clone()], &target, vec![]).unwrap();
        assert_eq!(checks.iter().any(|c| c.errors.iter().any(|e| e.contains("E0255"))), conflict, "{item}: {checks:?}");
    }
}

#[test]
fn macro_reexport_respects_local_root_modules() {
    let mut session = Session::new(Options::default());
    for (import, local, conflict) in [
        ("std::write", "mod std { pub fn write() {} }", false),
        ("{core::{write}}", "mod core { pub fn write() {} }", false),
        ("alloc::format", "mod alloc { pub fn format() {} }", false),
        ("std::write", "mod local { pub fn write() {} } use local as std;", false),
        ("std::write", "use std::fmt::write as std;", true),
        ("std::write", "mod local { pub fn f() {} } use local::f as std;", true),
        ("std::write", "mod outer { pub mod local { pub fn write() {} } } use outer::local as std;", false),
        ("std::write", "mod inner { pub mod implementation { pub fn write() {} } pub use implementation as renamed; } use inner::renamed as std;", false),
        ("std::write", "mod inner { pub mod item { pub fn f() {} } pub use item::f as renamed; } use inner::renamed as std;", true),
        ("std::write", "mod inner { pub use ::std as renamed; } use inner::renamed as std;", true),
        ("self::std::write", "mod inner { pub mod local { pub mod std { pub fn write() {} } } pub use local::*; } use inner::*;", false),
        ("std::write", "mod inner { pub mod std { pub fn write() {} } } use inner::*;", true),
        ("inner::write", "mod inner { pub use ::std::*; }", true),
        ("inner::write", "mod leaf { pub use ::std::write; } mod inner { pub use crate::leaf::*; }", true),
        ("::std::fmt::write", "mod leaf { pub use ::std::write; } use leaf::*;", false),
        ("std::write", "mod hidden { mod std { pub fn write() {} } } use hidden::*;", true),
        ("std::write", "mod hidden { use ::std::fmt as std; } use hidden::*;", true),
        ("outer::write", "mod outer { mod inner { pub(in crate::outer) use ::std::write; } pub use inner::*; }", false),
        ("std::write", "use std;", true),
        ("platform::write", "use std as platform;", true),
        ("::std::{write}", "mod std { pub fn write() {} }", true),
        ("{::core::write}", "mod core { pub fn write() {} }", true),
    ] {
        let name = if import.contains("format") { "format" } else { "write" };
        let src = format!("use {import};\n{local}\n#[macro_export] macro_rules! {name} {{ () => {{}} }}\nfn main() {{}}");
        let ds = session.check(&src);
        assert_eq!(ds.iter().any(|d| d.msg.contains("E0255")), conflict, "{src}: {ds:?}");
    }
}

#[test]
fn macro_generated_modules_and_uses_in_reexport_resolution() {
    let wrapper = "macro_rules! emit { ($item:item) => { $item }; }";
    let make = |item: &str, import: &str| format!("{wrapper}\nemit! {{ {item} }}\n{import}\n#[macro_export] macro_rules! write {{ () => {{}} }}\nfn main() {{}}");
    let valid = make("mod local { pub fn write() {} }", "use local as std; use std::write;");
    let invalid = make("pub use std::write;", "");
    let mut session = Session::new(Options::default());
    session.keep_for_edits();
    for src in [&valid, &invalid, &valid] {
        let ds = session.check(src);
        assert_eq!(ds.iter().any(|d| d.msg.contains("E0255")), src == &invalid, "{src}: {ds:?}");
    }
}

#[test]
fn macro_wrapper_reexport_collision() {
    let mut session = Session::new(Options::default());
    let wrap = "macro_rules! wrap { ($item:item) => { $item }; }";
    let src = format!("pub use std::panic;\n{wrap}\nwrap![ #[macro_export] macro_rules! panic {{ () => {{}} }} ];\nfn main() {{}}");
    let d = session.check(&src);
    assert!(d.iter().any(|d| d.line == 3 && d.col == 24 && d.msg.contains("E0255")), "{d:?}");

    let discard = src.replace("=> { $item }", "=> {}");
    assert!(session.check(&discard).is_empty());
}

#[test]
fn use_paths_with_a_lone_colon_or_a_bad_token_in_a_list() {
    // (rustc 1.100, at its line and column: `use std:fs::File;` is "expected `::`, found `:`" at the `:`, and
    // `use x::{A. B};` "expected one of `,`, `::`, `as`, or `}`, found `.`" at the `.`)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(first("use std:fs::File;\nfn main() {}\n"), Some((1, 8, "expected `::`, found `:`".to_string())));
    assert_eq!(first("pub mod x {\n    pub struct A;\n    pub struct B;\n}\nuse x::{A. B};\nfn main() {}\n"), Some((5, 10, "expected one of `,`, `::`, `as`, or `}`, found `.`".to_string())));
    assert_eq!(first("pub mod x {\n    pub mod y { pub struct A; }\n}\nuse x::{y::A, y::{self}};\nuse std::fmt::{self, Write as _};\nfn main() {}\n"), None);
}

#[test]
fn a_binding_mode_shorthand_with_a_pattern_and_a_dollar_bracket_in_a_macro_body() {
    // (rustc 1.100, at its line and column: `Foo { ref x: ref x }` is "expected `,`" at the `:`; `$[count($i)]` in a
    // rule's body "expected `(` or `{`, found `[`" at the `[`, used or not)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    assert_eq!(first("struct Foo { x: isize }\nfn main() {\n    match (Foo { x: 10 }) {\n        Foo { ref x: ref x } => {},\n    }\n}\n"), Some((4, 20, "expected `,`".to_string())));
    assert_eq!(first("macro_rules! foo {\n    ( $( $i:ident ),* ) => {\n        $[count($i)]\n    };\n}\nfn main() {}\n"), Some((3, 10, "expected `(` or `{`, found `[`".to_string())));
    assert_eq!(first("struct Foo { x: isize }\nfn main() {\n    let Foo { ref x } = Foo { x: 1 };\n    let _ = x;\n}\n"), None);
}

#[test]
fn a_mismatch_at_the_use_of_a_value_made_with_another_type_argument() {
    // (rustc 1.100, at its line: `let foo = Foo(1u8); takes_foo(foo);` with `fn takes_foo(_: Foo<i32>)` is at the
    // call, not at the `let` (the value keeps the type it was made with); so is `Option<u8>` for
    // `Option<i32>`. A closure's first `return` gives its type: `Foo(())` after `return Foo(0)` is the mismatch)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(first("struct Foo<T>(T);\nfn takes_foo(_: Foo<i32>) {}\nfn main() {\n    let foo = Foo(1u8);\n    takes_foo(foo);\n}\n"), Some((5, "mismatched types: expected `Foo<i32>`, found `Foo<u8>`".to_string())));
    assert_eq!(first("fn main() {\n    let some = Some(1u8);\n    let Some(a): Option<i32> = some else { return };\n    let _ = a;\n}\n"), Some((3, "mismatched types: expected `Option<i32>`, found `Option<u8>`".to_string())));
    // (a turbofish writes the type: the field is the mismatch)
    assert_eq!(first("struct Foo<T> { value: T }\nfn main() {\n    let f = Foo::<u8> { value: 300u16 };\n    let _ = f.value;\n}\n").map(|x| x.1), Some("mismatched types: expected `u8`, found `u16`".to_string()));
    assert_eq!(first("struct Foo<T>(T);\nfn main() {\n    let _ = || {\n        if false {\n            return Foo(0);\n        }\n        Foo(())\n    };\n}\n").map(|x| x.0), Some(7));
    // (an unsuffixed literal takes its type from the use)
    assert_eq!(first("struct Foo<T>(T);\nfn takes_foo(_: Foo<u8>) {}\nfn main() {\n    let foo = Foo(1);\n    takes_foo(foo);\n}\n"), None);
}

#[test]
fn a_method_of_another_instance_only() {
    // (rustc 1.100: `impl Point<f64> { fn distance(&self) }` has no method for a `Point<i32>`, E0599 at the call)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let src = "struct Point<T> { x: T }\nimpl Point<f64> {\n    fn distance(&self) -> f64 { self.x }\n}\nfn main() {\n    let p = Point { x: 1_i32 };\n    let _ = p.distance();\n}\n";
    assert_eq!(first(src), Some((7, "no method named `distance` found for struct `Point<i32>` in the current scope (E0599)".to_string())));
    assert_eq!(first(&src.replace("1_i32", "1.0")), None);
}

#[test]
fn where_a_value_that_is_not_the_type_its_place_wants_is() {
    // (rustc 1.100, at its line: a `match` statement without `;` that is not `()` is its block arm's tail (`foo()`);
    // `let _: i32 = 'a: loop { break };` the `break`; a function's tail `&mut if c { .. }` the `&`)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| d.line)
    };
    assert_eq!(first("fn main() {\n    match 3 {\n        4 => 1,\n        3 => {\n            foo()\n        }\n        _ => 2\n    }\n    let _ = ();\n}\nfn foo() -> i32 { 42 }\n"), Some(5));
    assert_eq!(first("fn main() {\n    let _: i32 =\n        'a:\n        loop { break };\n}\n"), Some(4));
    assert_eq!(first("fn main() {}\nfn f() -> bool {\n    &\n    mut\n    if true { true } else { false }\n}\n"), Some(3));
    // (an `if let` guard's pattern of another type: at the pattern; a float assigned to an integer literal's local: at
    // the assignment)
    assert_eq!(first("fn ok() -> Result<Option<bool>, ()> { Ok(Some(true)) }\nfn main() {\n    match ok() {\n        Ok(x) if let Err(_) = x => {},\n        _ => {}\n    }\n}\n"), Some(4));
    assert_eq!(first("fn main() {\n    let mut x\n        =\n        2;\n    x = 5.0;\n    let _ = x;\n}\n"), Some(5));
}

#[test]
fn layout_queries_accept_a_sized_supertrait() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for requirement in [": Sized", ": core::marker::Sized", "where Self: core::marker::Sized"] {
        let source = format!("trait Parent {requirement} {{}}\ntrait Child: Parent {{}}\nconst fn measure<T: Child + ?core::marker::Sized>() -> usize {{\n    core::mem::size_of::<T>()\n}}\nfn main() {{}}\n");
        let diagnostics = check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
    let source = "mod local { pub trait Sized {} }\ntrait Child: local::Sized {}\nconst fn measure<T: Child + ?core::marker::Sized>() -> usize {\n    core::mem::size_of::<T>()\n}\nfn main() {}\n";
    let diagnostics = check(source);
    assert!(diagnostics.iter().any(|error| error.msg.contains("`T` cannot be known")), "{diagnostics:?}");
}

/// Review of #180, each checked against rustc: a struct whose tail is a `?Sized` parameter is unsized by value in a
/// signature (E0277); a program trait whose supertrait is Clone makes a `?Sized` parameter sized; a closure does not
/// make its parent's `?Sized` parameter sized
#[test]
fn sized_review_cases() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    let d = check("struct W<T: ?Sized>(T);\nfn bad<T: ?Sized>(_: W<T>) {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].msg.contains("`T` cannot be known"), "{d:?}");
    // (at the argument's type in a signature over lines, as rustc; a let's annotation whatever its initializer)
    for src in [
        "fn bad<T: ?Sized>(\n    x: T,\n) {}\nfn main() {}\n",
        // (a generic bound's `Fn()` and a `pub(crate)` are not the parameters' parentheses)
        "fn bad<F: Fn(), T: ?Sized>(\n    x: T,\n) {}\nfn main() {}\n",
        "pub(crate) fn bad<T: ?Sized>(\n    x: T,\n) {}\nfn main() {}\n",
    ] {
        let d = check(src);
        assert!(d.len() == 1 && (d[0].line, d[0].col) == (2, 8), "{src}\n{d:?}");
    }
    for src in ["fn main() { let _: Vec<str> = loop {}; }\n", "fn main() { let (_a, _b): (Vec<str>, u8) = loop {}; }\n"] {
        let d = check(src);
        assert!(d.len() == 1 && d[0].msg.contains("`str` cannot be known"), "{src}\n{d:?}");
    }
    // (a `?Sized` parameter as a trait argument for the trait's parameter not declared `?Sized`)
    let d = check("trait Tr<T> {}\nimpl<T: ?Sized> Tr<T> for () {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].msg.contains("`T` cannot be known"), "{d:?}");
    // (with a defaulted parameter the impl does not write)
    let d = check("trait Tr<T, U = ()> {}\nimpl<T: ?Sized> Tr<T> for () {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].msg.contains("`T` cannot be known"), "{d:?}");
    for src in [
        "struct W<T: ?Sized>(T);\nfn good<T: ?Sized>(_: &W<T>) {}\nfn main() {}\n",
        "trait Tr<T: ?Sized> {}\nimpl<T: ?Sized> Tr<T> for () {}\nfn main() {}\n",
        "#[doc = \"{\"]\ntrait Tr<T: ?Sized> {}\nimpl<T: ?Sized> Tr<T> for () {}\nfn main() {}\n",
        "trait Dup: Clone {}\nfn f<T: Dup + ?Sized>(_: &T) { let _v: Vec<T> = Vec::new(); }\nfn main() {}\n",
        "use std::fmt::Display;\nfn f<T: ?Sized + Display>(x: &T) -> String { let c = |y: &T| format!(\"{y}\"); c(x) }\nfn main() { println!(\"{}\", f(\"abc\")); }\n",
    ] {
        let d = check(src);
        assert!(d.is_empty(), "{src}\n{d:?}");
    }
}

#[test]
fn sized_requirements_of_trait_arguments() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    for (source, line, ty) in [
        ("trait Super<T> {}\ntrait Bad:\n    Super<[u8]> {}\nfn main() {}", 3, "[u8]"),
        ("trait Super<T = Self> {}\ntrait Bad:\n    Super {}\nfn main() {}", 3, "Self"),
        ("trait Bad: std::ops::Add<Output = Self> {}\nfn main() {}", 1, "Self"),
        ("trait Super<T: Sized = [Self]> {}\nimpl Super for () {}\nfn main() {}", 2, "[()]"),
        ("trait Super<T> { type Item; }\ntrait Bad {\n    fn make() -> impl Super<(), Item = impl Super<[u8]>>;\n}\nfn main() {}", 3, "[u8]"),
        ("trait Super<T> {}\ntrait Bad {\n    fn make() -> impl Super<Self>;\n}\nfn main() {}", 3, "Self"),
        ("trait Super { type Item<T>; }\nimpl Super for () {\n    type Item<T> = [T];\n}\nfn main() {}", 3, "[T]"),
    ] {
        let diags = check(source);
        assert!(diags.iter().any(|d| d.line == line && d.msg.contains(&format!("type `{ty}` cannot be known"))), "{source}\n{diags:?}");
    }
    for source in [
        "trait Super<T = Self> {}\ntrait Base: Sized {}\ntrait Good: Super + Base {}\nfn main() {}",
        "trait Super<T: ?core::marker::Sized = Self> {}\ntrait Good: Super {}\nfn main() {}",
        "trait Super<T = Self> where T: ?Sized {}\ntrait Good: Super {}\nfn main() {}",
        "trait Super<T = Self> {}\ntrait Good: Super where Self: Sized {}\nfn main() {}",
        "trait Super<T> {}\ntrait Good<T: Clone + ?Sized>: Super<T> {}\nfn main() {}",
        "trait Good: std::ops::Add<u8, Output = Self> {}\nfn main() {}",
        "trait Super { type Item<T>: ?Sized; }\nimpl Super for () { type Item<T> = [T]; }\nfn main() {}",
    ] {
        let diags = check(source);
        assert!(diags.is_empty(), "{source}\n{diags:?}");
    }
}

#[test]
fn macro_rules_with_whitespace_before_the_bang() {
    // (rustc 1.100 accepts `macro_rules ! m { .. }`, also with a line break before the `!`; the lines after it keep
    // their numbers)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(first("macro_rules ! m { () => { 1 } }\nfn main() { let _x: i32 = m!(); }\n"), None);
    assert_eq!(first("macro_rules\n  ! m { () => { 1 } }\nfn main() { let _x: u8 = m!(); let _y: i32 = \"a\"; }\n"), Some((3, "mismatched types: expected `i32`, found `&str`".to_string())));
    // (a name that only starts with it is no definition)
    assert_eq!(first("macro_rules! m { () => { 1 } }\nfn main() { let my_macro_rules = 1; let _x = my_macro_rules != m!(); }\n"), None);
}

#[test]
fn a_parse_error_in_a_macro_expansion_is_at_the_token_of_the_rule() {
    // (rustc reports a parse error of the expansion at the token of the `macro_rules!` body it found, not at the
    // call; a token that is part of a longer one (`x` of `xs`, `=` of `==`) is not it)
    let at = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col))
    };
    assert_eq!(at("macro_rules! m {\n    () => {{\n        let x = 5 \"\";\n    }}\n}\nfn main() {\n    m!();\n}\n"), Some((3, 19)));
    assert_eq!(at("macro_rules! t {\n    () => ( String ; );\n}\nfn main() {\n    let _i: Vec<t!()>;\n}\n").map(|p| p.0), Some(2));
    assert_eq!(at("macro_rules! m {\n    () => {{\n        let xs = 1;\n        let y = 5 x;\n    }}\n}\nfn main() {\n    m!();\n}\n"), Some((4, 19)));
    // (a token the arguments could have brought stays at the call)
    assert_eq!(at("macro_rules! m {\n    ($e:tt) => {{\n        let x = 5 $e;\n    }}\n}\nfn main() {\n    m!(x);\n}\n").map(|p| p.0), Some(7));
    assert_eq!(at("macro_rules! m {\n    () => {{ let y = 5 x; }};\n    (a) => {{ let x = 1; }};\n}\nfn main() {\n    m!();\n}\n").map(|p| p.0), Some(2));
    assert_eq!(at(r#"macro_rules! bad { () => { let _ = ";"; let x = ; } }
fn main() { bad!{} }"#), Some((1, 49)));
    assert_eq!(at("macro_rules! bad { (ok) => { let other = 1; }; () => { let y = 1;\n    let x = ; } }\nfn main() { bad!{} }"), Some((2, 13)));
    let src = "macro_rules! bad { () => { let _ = \"éé\"; let x = ; } }\nfn main() { bad!{} }";
    let col = src[..src.find("= ;").unwrap() + 2].chars().count() + 1;
    assert_eq!(at(src), Some((1, col)));
    // (other characters than ASCII in the rules)
    assert_eq!(at("macro_rules! m {\n    () => {{\n        let \u{e9} = 5 \"\";\n    }}\n}\nfn main() {\n    m!();\n}\n").map(|p| p.0), Some(3));
}

#[test]
fn patterns_of_another_type_than_the_value() {
    // (rustc's E0308 for each, at the pattern's line)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let line = |src: &str| first(src).map(|x| x.0);
    // (a reference's pattern on a value that is not one: a let, a parameter, one through a reference)
    assert_eq!(line("fn main() {\n    let &_a = 5u32;\n}\n"), Some(2));
    assert_eq!(line("#[derive(Clone, Copy)]\nstruct Foo {}\nfn foo(&_a: Foo) {}\nfn main() {}\n"), Some(3));
    assert_eq!(line("fn agh(&&_a: &u32) {}\nfn main() {}\n"), Some(1));
    assert_eq!(first("fn main() {\n    let &a = &5u32;\n    let _b: u32 = a;\n}\n"), None);
    // (a unit struct's name is that struct, also in a closure and as a field's shorthand; a braced struct's is not)
    assert_eq!(line("struct Test;\nfn main() {\n    || {\n        let Test = 1;\n    };\n}\n"), Some(4));
    assert_eq!(line("#[allow(non_camel_case_types)]\nstruct foo;\nstruct Thing { foo: String }\nfn f(t: Thing) {\n    let Thing { foo } = t;\n}\nfn main() {}\n"), Some(5));
    assert_eq!(first("struct Foo {}\nfn main() {\n    let Foo = 1;\n    let _x: i32 = Foo;\n}\n"), None);
    assert_eq!(first("struct Unit;\nfn main() {\n    let Unit = Unit;\n}\n"), None);
    // (a string or byte string takes no reference off: `&&str`, `&mut [u8; N]`)
    assert_eq!(line("fn main() {\n    let s: &'static str = \"abc\";\n    match &s {\n        \"abc\" => {}\n        _ => {}\n    }\n}\n"), Some(4));
    assert_eq!(line("fn main() {\n    let mut v = [97u8, 10u8];\n    match &mut v {\n        b\"a\\n\" => {}\n        _ => {}\n    }\n}\n"), Some(4));
    assert_eq!(first("fn main() {\n    let v: Vec<&str> = vec![\"a\"];\n    for x in &v {\n        match *x {\n            \"a\" => {}\n            _ => {}\n        }\n    }\n    let s: &[u8] = b\"ab\";\n    match s {\n        b\"ab\" => {}\n        _ => {}\n    }\n}\n"), None);
    // (the scrutinee's type is inferred from the literal without taking its reference off: `[u8; 4]`)
    assert_eq!(first("fn load<L>() -> Option<L> {\n    todo!()\n}\nfn main() {\n    while let Some(tag) = load() {\n        match &tag {\n            b\"NAME\" => {}\n            _ => {}\n        }\n    }\n}\n"), None);
}

#[test]
fn reference_patterns_breaks_and_destructuring_of_another_type() {
    // (rustc's E0308 for each)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let line = |src: &str| first(src).map(|x| x.0);
    // (a `&` pattern on a `&mut` value and a `&mut` one on a `&` value: the types differ in mutability)
    assert_eq!(line("fn main() {\n    let foo = &mut 1;\n    let &_ = foo;\n}\n"), Some(3));
    assert_eq!(line("fn main() {\n    let bar = &1;\n    match bar {\n        &mut _ => {}\n    }\n}\n"), Some(4));
    assert_eq!(first("fn main() {\n    let mut v = vec![1, 2];\n    for &mut x in v.iter_mut() { let _ = x; }\n    for &x in v.iter() { let _ = x; }\n    let w = vec![(1, &2)];\n    for &(a, &b) in w.iter() { let _ = (a, b); }\n}\n"), None);
    // (`break;` makes a loop's value `()`: a `break 3` after it, or before it, is another type)
    assert_eq!(line("fn main() {\n    let _a = loop {\n        if true {\n            break;\n        }\n        break 3;\n    };\n}\n"), Some(6));
    assert_eq!(line("fn main() {\n    let _a = loop {\n        if true {\n            break 1;\n        }\n        break;\n    };\n}\n"), Some(6));
    assert_eq!(first("fn main() {\n    let _b = loop { break; };\n    let _c: i32 = loop { if true { break 2; } break 3; };\n    loop { if true { break; } break; }\n    while true { break; }\n}\n"), None);
    // (a destructuring assignment takes no reference off its right side)
    assert_eq!(line("fn main() {\n    let mut x = &0;\n    let mut y = &0;\n    (x, y) = &(1, 2);\n    let _ = (x, y);\n}\n"), Some(4));
    assert_eq!(first("fn main() {\n    let (mut a, mut b) = (1, 2);\n    (a, b) = (b, a);\n    [a, b] = [5, 6];\n    let r = &(7, 8);\n    (a, b) = *r;\n    let _ = (a, b);\n}\n"), None);
}

#[test]
fn operators_on_a_unit_or_a_reference_to_a_number() {
    // (a `()` operand is a value that does not diverge: no number adds it (E0277), and `()` adds nothing (E0369); a
    // reference to a number compares with no number (no `PartialEq<i32>` for `&i32`, E0277), though `+` has its impl)
    let line = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| d.line)
    };
    assert_eq!(line("fn main() {\n    let x = ();\n    let _y = 1 +\n        x;\n}\n"), Some(3));
    assert_eq!(line("fn main() {\n    let _y = () + ();\n}\n"), Some(2));
    assert_eq!(line("fn f(a: &i32, b: i32) -> bool {\n    a == b\n}\nfn main() {}\n"), Some(2));
    assert_eq!(line("fn f(a: &u8, b: u8) -> bool {\n    a < b\n}\nfn main() {}\n"), Some(2));
    assert_eq!(line("fn f(a: &i32, b: i32) -> i32 {\n    let _ = *a == b;\n    let _ = a == &b;\n    a + b\n}\nfn main() {\n    let _ = () == ();\n    let _ = f(&1, 2);\n}\n"), None);
}

#[test]
fn a_line_continuation_and_a_named_width_argument() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| (d.line, d.msg)).collect::<Vec<_>>()
    };
    // (a `\` line continuation skips spaces, tabs and line ends only, as rustc: a form feed stays in the string)
    assert!(errs("fn main() {\n    let s = b\"a\\\n    \u{c}b\";\n    let _t: &[u8; 3] = s;\n}\n").is_empty());
    assert!(errs("fn main() {\n    let s = b\"a\\\n    \tb\";\n    let _t: &[u8; 2] = s;\n}\n").is_empty());
    // (a named argument used as a width or a precision (`{r:rw$}`, `rw = width`): the variable it is given is a usize)
    assert!(errs("fn main() {\n    let width = 8;\n    let p = 2;\n    println!(\"[{:w$.pr$}]\", 1.5f64, w = width, pr = p);\n}\n").is_empty());
    assert_eq!(errs("fn main() {\n    let width = 8;\n    println!(\"{:w$}\", 1, w = width);\n    let _n: i32 = width;\n}\n").first().map(|e| e.0), Some(4));
}

#[test]
fn a_tuple_struct_in_a_fn_pointer_type_or_an_fn_bound() {
    // (`fn(Foo)` and `dyn Fn(Foo)` name the type: the rewrite of a tuple struct passed as a function (`.map(Foo)`)
    // does not take them for a call's argument)
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    let foo = "struct Foo<'a>(&'a ());\n";
    for body in [
        "fn with_fn() -> fn(Foo) {\n    |_| ()\n}\n",
        "fn with_impl_fn() -> impl Fn(Foo) {\n    |_| ()\n}\n",
        "fn g(_: Box<dyn FnMut(Foo)>) {}\n",
        "type F = fn(Foo);\nstruct S { f: fn(Foo) }\n",
        "fn w<T>() where T: FnOnce(Foo) {}\n",
    ] {
        assert!(errs(&format!("{foo}{body}fn main() {{}}\n")).is_empty(), "{body}");
    }
    // (a tuple struct passed as a function is still its constructor)
    assert!(errs("struct W(u8);\nfn main() {\n    let v: Vec<W> = vec![1u8].into_iter().map(W).collect();\n    let _ = v.len();\n}\n").is_empty());
}

#[test]
fn modules_that_rename_a_union_or_a_name_a_lifetime_shares() {
    // (with modules, colliding names are renamed: not the `union` keyword of `union union { .. }`, nor a lifetime of
    // the same name (`fn union<'union>() -> &'union union`), which binds no type `union`)
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    let src = "#![allow(non_camel_case_types, non_upper_case_globals)]\n\
        mod u { pub type union = i32; pub fn union() -> union { 1 } }\n\
        mod su {\n    pub struct union { pub union: u32 }\n    static union: union = union { union: 0 };\n    impl union {\n        pub fn union<'union>() -> &'union union { &union }\n    }\n}\n\
        mod uu {\n    pub union union { pub union: u32 }\n    const union: union = union { union: 0 };\n    impl union { pub fn union() -> union { union } }\n}\n\
        fn main() {\n    let _ = u::union();\n    let _ = su::union::union().union;\n    let x = uu::union::union();\n    let _ = unsafe { x.union };\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
}

#[test]
fn associated_type_bounds_in_generics_and_trait_arguments_they_do_not_give() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| (d.line, d.msg)).collect::<Vec<_>>()
    };
    // Traits accept associated type bounds, but still reject nested `impl Trait` in their generics.
    assert!(errs("trait Case<A: Iterator<Item: Copy>> {}\nfn main() {}\n").is_empty());
    assert_eq!(errs("trait Foo {}\ntrait Case<A: Iterator<Item = impl Foo>> {}\nfn main() {}\n").first().map(|e| e.0), Some(2));
    // (a bound that gives one of the program's traits too few or too many generic arguments: E0107 at the trait's
    // name; an associated type's bound or binding is no argument, a default lets one out)
    let e = errs("trait Trait<Type> {\n    type Type;\n    fn one(&self, val: impl Trait<Type: Default>);\n}\nfn main() {}\n");
    assert_eq!(e.first().map(|e| e.0), Some(3), "{e:?}");
    assert!(e[0].1.contains("trait takes 1 generic argument but 0 generic arguments were supplied"), "{e:?}");
    assert_eq!(errs("trait Tr<A> {}\nfn f<T: Tr<u8, u16>>() {}\nfn main() {}\n").first().map(|e| e.0), Some(2));
    assert!(errs("trait Tr<A, B = u8> { type O; type G<'a>; }\nfn f<T: Tr<u8>>() {}\nfn g<T: Tr<u8, u16, O = u8>>() {}\nfn h<'r, T>() where T: Tr<i32, O: Copy, G<'r> = ()> {}\nfn main() {}\n").is_empty());
}

#[test]
fn a_bound_selects_the_associated_type_before_an_unrelated_blanket_impl() {
    let source = r#"
mod legacy {
    pub trait Pin {}
    pub trait Fallible { type Error; }
    impl<T: Pin> Fallible for T { type Error = (); }
}
mod pwm {
    pub trait Error {}
    pub trait ErrorType { type Error: Error; }
    impl<T: ErrorType + ?Sized> ErrorType for &mut T { type Error = T::Error; }
}
fn main() {}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let ok = session.check(source);
    assert!(ok.is_empty(), "{ok:?}");
    let invalid = source.replace("type Error = T::Error;", "type Error = ();");
    let errors = session.check(&invalid);
    assert!(errors.iter().any(|error| error.msg.contains("E0277")), "{errors:?}");
}

#[test]
fn assumed_associated_types_shadow_blanket_impl_values() {
    let source = r#"
trait Base { type Output; }
trait Derived: Base {}
impl<T: Derived> Base for T { type Output = u8; }
struct Concrete;
impl Derived for Concrete {}
fn byte<T: Derived + Base<Output = u8>>() -> T::Output { 1u8 }
fn concrete() -> <Concrete as Base>::Output { 1u8 }
fn main() {}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(source);
    assert!(errors.is_empty(), "{errors:?}");
    let unbound = source.replace(" + Base<Output = u8>", "");
    let errors = session.check(&unbound);
    assert!(errors.iter().any(|error| error.line == 7 && error.msg.contains("mismatched types")), "{errors:?}");
}

#[test]
fn a_raw_pointer_s_drop_in_place() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`p.drop_in_place()`, also of a temporary pointer `(&raw mut s)`)
    assert!(errs("struct S;\nfn main() {\n    unsafe {\n        let mut s = std::mem::ManuallyDrop::new(S);\n        let p: *mut S = &mut *s;\n        p.drop_in_place();\n        let mut t = S;\n        (&raw mut t).drop_in_place();\n        std::mem::forget(t);\n    }\n}\n").is_empty());
}

#[test]
fn a_vtable_method_whose_where_clause_fails_and_or_patterns_of_one_binding_type() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (a method whose where clause the type does not meet has no vtable entry; a call of it is E0277)
    let tr = "pub trait Foo {\n    type Bar;\n}\npub trait Broken {\n    type Assoc;\n    fn broken(&self) where Self::Assoc: Foo;\n}\nimpl<T> Broken for T {\n    type Assoc = ();\n    fn broken(&self) where Self::Assoc: Foo {\n        let _x: <Self::Assoc as Foo>::Bar;\n    }\n}\n";
    assert!(errs(&format!("{tr}fn main() {{\n    let _m: &dyn Broken<Assoc = ()> = &();\n}}\n")).is_empty());
    let e = errs(&format!("{tr}fn main() {{\n    ().broken();\n}}\n"));
    assert!(e.iter().any(|m| m.contains("the trait bound `(): Foo` is not satisfied")), "{e:?}");
    // (the alternatives of an or-pattern bind each name at one type: the error type is the ok one, also under an
    // annotation with holes, each its own)
    assert!(errs("fn main() {\n    let (Ok(y) | Err(y)) = Ok(1);\n    let (Ok(z) | Err(z)): Result<_, _> = Ok(1);\n    let _: i32 = y + z;\n}\n").is_empty());
    let tri = "enum Tri<S, T, U> {\n    V1(S),\n    V2(T),\n    V3(U),\n}\nuse Tri::*;\n";
    assert!(errs(&format!("{tri}fn main() {{\n    let (Ok((V1(a) | V2(a) | V3(a), b)) | Err(Ok((a, b)) | Err((a, b)))): Result<_, Result<_, _>> = Ok((V1(1), 1));\n    let _: i32 = a + b;\n}}\n")).is_empty());
}

#[test]
fn assert_eq_of_two_calls_one_of_a_type_known_in_full() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`Some(v)` against a call of a known type makes `let v = 46;` that type's)
    assert!(errs("fn get() -> Option<&'static usize> {\n    None\n}\nfn main() {\n    let v = 46;\n    assert_eq!(get(), Some(&v));\n    let w = 1;\n    assert_eq!(get().copied(), Some(w));\n}\n").is_empty());
    // (but not against a generic call whose type inference does not know: an integer literal is not an i32 yet)
    let src = "pub trait K {\n    type V;\n}\npub struct N<T: K>(T, T::V);\nfn foo<T: K<V = Option<U>>, U: Clone>(n: &N<T>) -> Option<U> {\n    n.1.clone()\n}\nimpl K for i32 {\n    type V = Option<u32>;\n}\nfn main() {\n    let n: N<i32> = N(1, Some(22));\n    assert_eq!(foo(&n), Some(22));\n}\n";
    assert!(errs(src).is_empty());
}

#[test]
fn raw_pointer_coercions_at_a_tail_and_in_a_comparison() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (a `*mut T` where a `*const T` is expected, at a fn's tail, through blocks; a reference to a raw pointer)
    let src = "fn m() -> *mut i32 {\n    std::ptr::null_mut()\n}\nfn a() -> *const i32 {\n    m()\n}\nfn b() -> *const i32 {\n    unsafe { m() }\n}\nfn c(x: &i32) -> *const i32 {\n    x\n}\nfn main() {\n    let x = 1;\n    let p: *const i32 = &x;\n    let _ = p == m();\n    let _ = p == &x;\n    let _ = (a(), b(), c(&x));\n}\n";
    assert!(errs(src).is_empty());
    // (not the other way: a `*const T` is no `*mut T`, nor a `&T`)
    let e = errs("fn p() -> *const i32 {\n    std::ptr::null()\n}\nfn a() -> *mut i32 {\n    p()\n}\nfn main() {\n    let _ = a();\n}\n");
    assert!(e.iter().any(|m| m.contains("mismatched types")), "{e:?}");
    let e = errs("fn c(x: &i32) -> *mut i32 {\n    x\n}\nfn main() {\n    let _ = c(&1);\n}\n");
    assert!(e.iter().any(|m| m.contains("mismatched types")), "{e:?}");
}

#[test]
fn line_and_column_are_u32s_and_a_float_s_constants_its_type() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`(column!(), line!())` beside `(0, 0)`: the literals are u32s; `x == f32::NAN` makes x an f32)
    let src = "fn main() {\n    let c = || (column!(), line!());\n    let a = if true { c() } else { (0, 0) };\n    assert_eq!(a, (1, 2));\n    let x = 42.0;\n    let _b = x == f32::NAN;\n    let d = 1;\n    let _e = d == f64::MANTISSA_DIGITS;\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
}

#[test]
fn a_string_macro_s_methods_and_a_slice_s_first_mut_and_last_mut() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`concat!(..)` / `stringify!(..)` as a method's receiver is a `&str`)
    assert!(errs("fn main() {\n    let a = concat!(\"qux\", \"quux\",).to_string();\n    let b = stringify!(x).len();\n    let _ = (a, b);\n}\n").is_empty());
    // (`first_mut` / `last_mut` of an array, a Vec and a slice)
    let src = "fn main() {\n    let mut arr = [1u8, 2, 3];\n    *arr.last_mut().unwrap() = 30;\n    *arr.first_mut().unwrap() += 10;\n    let mut v = vec![1, 2];\n    let s: &mut [i32] = &mut v;\n    *s.first_mut().unwrap() = 5;\n    if let Some(x) = v.last_mut() {\n        *x = 20;\n    }\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
}

#[test]
fn an_or_pattern_whose_alternatives_bind_differently_is_reported_at_the_alternative() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| (d.line, d.msg)).collect::<Vec<_>>()
    };
    // (at the arm's pattern, not the `match`: rustc's E0408 there)
    let e = errs("fn main() {\n    let x = Some(1);\n    match x {\n        Some(y) | None => {}\n    }\n}\n");
    assert!(e.iter().any(|(l, m)| *l == 4 && m.contains("is not bound in all patterns (E0408)")), "{e:?}");
}

#[test]
fn an_array_length_or_a_discriminant_zustc_cannot_evaluate_is_reported_where_it_is_written() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| (d.line, d.msg)).collect::<Vec<_>>()
    };
    // (at the length or the discriminant, not the item's first line: a field's type, a `let`'s, a repeat's, a variant)
    let e = errs("fn main() {}\n\nstruct Bar {\n    a: u8,\n    b: [u8; || 1],\n}\n");
    assert!(e.iter().any(|(l, m)| *l == 5 && m.contains("array length")), "{e:?}");
    let e = errs("fn main() {\n    let _ = 1;\n    let _ = [0u8;\n        || 1];\n}\n");
    assert!(e.iter().any(|(l, m)| *l == 4 && m.contains("array length")), "{e:?}");
    let e = errs("enum E {\n    A,\n    B = || {},\n}\nfn main() {}\n");
    assert!(e.iter().any(|(l, _)| *l == 3), "{e:?}");
}

#[test]
fn standard_iterator_aggregates_check_the_item_type() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (source, message) in [
        ("fn main() {\n    let values: &[f64] = &[1.0];\n    let _: Vec<f64> = values.into_iter().collect();\n}", "cannot be built from an iterator over elements of type `&f64`"),
        // (in rustc's words for Sum and Product)
        ("fn main() {\n    let _: i32 = [()].iter().sum();\n}", "a value of type `i32` cannot be made by summing an iterator over elements of type `&()`"),
        ("fn main() {\n    let _ = [()].iter().product::<i32>();\n}", "a value of type `i32` cannot be made by multiplying all elements of type `&()` from an iterator"),
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.iter().any(|d| d.msg.contains(message)), "{diagnostics:?}");
    }
    let diagnostics = check("fn main() { let values: &[f64] = &[1.0]; let _: Vec<&f64> = values.iter().collect(); let _: Vec<f64> = values.iter().copied().collect(); let _: i32 = [1, 2].iter().sum(); let _: i32 = [1, 2].iter().product(); }");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_turbofish_collect_s_elements_a_ref_array_s_and_an_unimported_collection_beside_another_error() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| (d.line, d.msg)).collect::<Vec<_>>()
    };
    // (`collect::<Vec<_>>()` takes its elements from the iterator at its `let`, so a later comparison decides the
    // literals: the Vec is a `Vec<usize>`)
    let e = errs("fn main() {\n    let expected: &[usize] = &[0, 1, 2];\n    let x = (0..3).collect::<Vec<_>>();\n    let _ = x == expected;\n    let _: () = x;\n}\n");
    assert!(e.iter().any(|(_, m)| m.contains("found `Vec<usize>`")), "{e:?}");
    // (a `&[_]` initialized from an array, against a `[usize; 3]`)
    let e = errs("static ORDER: [usize; 3] = [1, 2, 3];\nfn main() {\n    let expected: &[_] = &[1, 2, 3];\n    assert_eq!(expected, ORDER);\n    let _: () = expected;\n}\n");
    assert!(e.iter().any(|(_, m)| m.contains("usize")), "{e:?}");
    // (a std collection with no `use` of it, beside another error: E0433 at it, as rustc reports first)
    let e = errs("fn main() {\n    let mut m = HashMap::new();\n    m.insert(1u8, 2u8);\n    let _: () = 1;\n}\n");
    assert!(e.iter().any(|(l, m)| *l == 2 && m.contains("use of undeclared type `HashMap` (E0433)")), "{e:?}");
    let e = errs("use std::collections::HashMap;\nfn main() {\n    let mut m = HashMap::new();\n    m.insert(1u8, 2u8);\n    let _: () = 1;\n}\n");
    assert!(!e.iter().any(|(_, m)| m.contains("E0433")), "{e:?}");
    // (a value of the name is none: `let HashMap = 1;` and its use, beside another error (CodeRabbit on #224))
    let e = errs("fn main() {\n    let HashMap = 1;\n    let _ = HashMap;\n    let _: u8 = \"s\";\n}\n");
    assert!(!e.iter().any(|(_, m)| m.contains("E0412") || m.contains("E0433")), "{e:?}");
    assert!(e.iter().any(|(_, m)| m.contains("mismatched types")), "{e:?}");
}

#[test]
fn a_raw_identifier_s_name_an_imported_lowercase_variant_and_self_as_a_constructor() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`r#foo` is `foo`; `r#struct` stays a name of its own)
    assert!(errs("fn main() {\n    let foo = 2;\n    assert_eq!(2, r#foo);\n    let r#bar = 3;\n    assert_eq!(3, bar);\n    let r#struct = 1;\n    assert_eq!(1, r#struct);\n}\n").is_empty());
    // (a lowercase variant a `use` brings: a value, and a pattern that is no binding (no E0170))
    let src = "#![allow(non_camel_case_types)]\nuse color::{red, green};\n#[derive(Clone, Copy, PartialEq)]\nenum color {\n    red = 1,\n    green = 2,\n}\nfn name(c: color) -> u8 {\n    match c {\n        red => 1,\n        green => 2,\n    }\n}\nfn main() {\n    assert_eq!(name(red), 1);\n    let _ = green;\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
    // (`Self` passed as the constructor of the impl's tuple struct, also through a type alias)
    let src = "struct W(u8);\ntype T = W;\nimpl T {\n    fn f(o: Option<u8>) -> Option<Self> {\n        o.map(Self)\n    }\n}\nfn main() {\n    let _ = W::f(None);\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
}

#[test]
fn a_trait_object_of_auto_traits_alone() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`dyn Send` / `dyn Sync + 'static` / `dyn Unpin` as a type anywhere, not only behind a pointer)
    let src = "struct Wrap(dyn Sync + 'static);\ntrait Foo {}\nimpl Foo for dyn Send {}\ntype Z = dyn Unpin;\nfn f(_: &Wrap, _: &Z) {}\nfn main() {}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
    // (`let _: Rc<dyn Send> = Rc::new(x);`: dropped at once, with the value's own type)
    let src = "use std::rc::Rc;\nstruct S;\nfn main() {\n    let _: Rc<dyn Send> = Rc::new(S);\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
    // (a `dyn` with no trait at all stays an error)
    assert!(!errs("type Z = dyn 'static;\nfn main() {}\n").is_empty());
}

#[test]
fn mut_ref_cast_to_shared_is_a_reborrow() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (`r as &i32` reborrows `*r`: assigning through r while the result is live is E0506, as rustc)
    for (src, msg) in [
        ("fn main() { let mut x = 1; let r = &mut x; let s = r as &i32; *r = 2; println!(\"{s}\"); }", "because it is borrowed"),
        ("fn main() { let mut x = 1; let r = &mut x; let s = r as &_; *r = 2; println!(\"{s}\"); }", "because it is borrowed"),
        ("fn main() { let x = 1; let r = &x; let m = r as &mut i32; *m = 2; }", "cast `&i32` as `&mut i32`"),
        ("fn main() { let mut x = 1u8; let r = &mut x; let s = r as &u16; println!(\"{s}\"); }", "cast `&mut u8` as `&u16`"),
        ("#![deny(trivial_casts)]\nfn main() { let mut x = 1; let r = &mut x; let s = r as &i32; println!(\"{s}\"); }", "trivial cast: `&mut i32` as `&i32`"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src}: {ds:?}");
    }
    let ds = check("fn main() { let mut x = 1; let r = &mut x; let s = r as &i32; println!(\"{s}\"); *r = 2; }");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn a_reference_cast_to_a_raw_pointer_tells_what_it_refers_to() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`&data as *const *const ()` with `let data = ptr::null();`: data is a `*const ()`)
    assert!(errs("fn main() {\n    let data = std::ptr::null();\n    let _ = &data as *const *const ();\n    if data.is_null() {}\n}\n").is_empty());
    // (not when what it refers to is known: `&x as *const u8` with x a u32 stays an error)
    assert!(!errs("fn main() {\n    let x = 1u32;\n    let _ = &x as *const u8;\n}\n").is_empty());
}

#[test]
fn a_raw_method_name_in_an_impl_and_a_string_behind_an_rc() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`fn r#trait` of an impl is the trait's `r#trait`, not a method `r` (E0407))
    assert!(errs("trait Trait {\n    fn r#trait(&self) -> u32;\n}\nstruct G;\nimpl Trait for G {\n    fn r#trait(&self) -> u32 {\n        1\n    }\n}\nfn main() {\n    assert_eq!(G.r#trait(), 1);\n}\n").is_empty());
    // (`&**s` with s: `Rc<String>` / a RefCell's guard of one: its `str`)
    let src = "use std::cell::RefCell;\nuse std::rc::Rc;\nfn main() {\n    let s = Rc::new(\"foo\".to_string());\n    assert_eq!(&**s, \"foo\");\n    let m = Rc::new(RefCell::new(String::from(\"x\")));\n    assert_eq!(&**m.borrow(), \"x\");\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
}

#[test]
fn a_path_from_the_crate_root_names_the_root_s_item_beside_a_module_s_own() {
    let errs = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).into_iter().map(|d| d.msg).collect::<Vec<_>>()
    };
    // (`::f` in module m is the root's `f`, as in 2015, not m's: their types tell them apart)
    let src = "pub fn f() -> u8 {\n    1\n}\nmod m {\n    pub fn f() -> String {\n        String::new()\n    }\n    pub fn g() -> u8 {\n        let _s: String = f();\n        ::f() + crate::f()\n    }\n}\nfn main() {\n    m::g();\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
    // (`::outer::dyn::dyn` from a macro in another module, a path from the root that a module name starts)
    let src = "mod outer {\n    pub mod inner {\n        pub struct S;\n    }\n}\nmod user {\n    pub fn make() -> ::outer::inner::S {\n        ::outer::inner::S\n    }\n}\nfn main() {\n    let _ = user::make();\n}\n";
    assert!(errs(src).is_empty(), "{:?}", errs(src));
}

/// #174: E0408, an or-pattern whose alternatives do not all bind a name, at the first alternative that does not (each
/// expected line, column and message is rustc 1.100's on the same source); a name of a unit variant or a constant
/// binds nothing
#[test]
fn or_pattern_missing_bindings() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let e = |line: usize, col: usize, n: &str| Some((line, col, format!("variable `{n}` is not bound in all patterns (E0408)")));
    let src = "enum E { A(u8), B(u8, u8) }\nfn main() {\n    match E::A(1) {\n        E::A(x) | E::B(_, _) => println!(\"{x}\"),\n    }\n}\n";
    assert_eq!(first(src), e(4, 19, "x"), "issue");
    // (a variable of that name outside is not what the alternative binds)
    let src = "enum E { A(u8), B(u16) }\nfn main() {\n    let x = 7u8;\n    match E::B(1) {\n        E::A(x) | E::B(_) => println!(\"{x}\"),\n    }\n}\n";
    assert_eq!(first(src), e(5, 19, "x"), "outer_variable");
    // (several alternatives lack it: the first of them)
    let src = "enum E { A(u8), B(u8), C }\nfn main() {\n    let e = E::A(1);\n    match e {\n        E::C | E::A(x) | E::B(_) => { let _ = x; }\n        _ => {}\n    }\n}\n";
    assert_eq!(first(src), e(5, 9, "x"), "first_lacking");
    let src = "enum E { A(u8, u8), B(u8) }\nfn main() {\n    let e = E::A(1, 2);\n    let (E::A(a, b) | E::B(a)) = e;\n    let _ = (a, b);\n}\n";
    assert_eq!(first(src), e(4, 23, "b"), "let");
    let src = "enum E<T> { A(T, T), B(T) }\nuse E::*;\nconst X: E<u8> = B(0);\nfn main() {\n    let (_ | B(a)) = X;\n    let _ = a;\n}\n";
    assert_eq!(first(src), e(5, 10, "a"), "wild_first");
    let src = "fn main() {\n    let o: Option<u8> = Some(1);\n    if let Some(x) | None = o {\n        let _ = x;\n    }\n}\n";
    assert_eq!(first(src), e(3, 22, "x"), "if_let");
    // (nested in a pattern; of two names, the one the first alternative lacks)
    let src = "fn main() {\n    let v = Some((1u8, 2u8));\n    while let Some((x, _) | (_, y)) = v {\n        let _ = (x, y);\n        break;\n    }\n}\n";
    assert_eq!(first(src), e(3, 20, "y"), "while_let");
    let src = "fn main() {\n    for (a, _) | (_, b) in [(1u8, 2u8)] {\n        let _ = (a, b);\n    }\n}\n";
    assert_eq!(first(src), e(2, 9, "b"), "for");
    // (an or-pattern inside an alternative is checked first)
    let src = "enum E<T> { A(T, T), B(T) }\nuse E::*;\nconst Y: E<E<u8>> = B(B(0));\nfn main() {\n    let (A(A(..) | B(a), _) | B(A(a, _) | B(a))) = Y;\n    let _ = a;\n}\n";
    assert_eq!(first(src), e(5, 12, "a"), "nested");
    // (an arm with a guard; a constant is no binding)
    let src = "const C: u8 = 3;\nfn main() {\n    let v = (1u8, 2u8);\n    match v {\n        (C, x) | (x, C) => { let _ = x; }\n        (a, _) | (_, a) if a > 0 => { let _ = a; }\n        _ => {}\n    }\n    match v {\n        (x, y) | (y, _) if x > 0 => { let _ = (x, y); }\n        _ => {}\n    }\n}\n";
    assert_eq!(first(src), e(10, 18, "x"), "guard");
    let ok = "enum E { A(u8), B(u8), C }\nconst K: u8 = 1;\nstruct U;\nfn main() {\n    let e = E::A(1);\n    match e {\n        E::B(x) | E::A(x) => { let _ = x; }\n        E::C => {}\n    }\n    match (e, 1u8) {\n        (E::A(K), _) | (E::C, _) => {}\n        (E::B(n), _) | (_, n) => { let _ = n; }\n    }\n    match (Some(U), 2u8) {\n        (None, v) | (Some(U), v) => { let _ = v; }\n    }\n    for (a, _) | (_, a) in [(1u8, 2u8)] {\n        let _ = a;\n    }\n}\n";
    assert_eq!(first(ok), None, "same_names");
    // (the same names of different types: E0308, at the alternative (rustc: at its binding, 4:24))
    let src = "enum E { A(u8), B(u16) }\nfn main() {\n    match E::A(1) {\n        E::A(x) | E::B(x) => { let _ = x; }\n    }\n}\n";
    assert_eq!(first(src), Some((4, 19, "mismatched types: expected `u8`, found `u16`".to_string())), "types");
    // (and of a local the arm moves out of, whose alternatives become arms of their own)
    let src = "enum E { A(String), B(Vec<u8>) }\nfn main() {\n    let e = E::A(String::new());\n    match e {\n        E::A(x) | E::B(x) => { let _ = x; }\n    }\n}\n";
    assert_eq!(first(src), Some((5, 19, "mismatched types: expected `String`, found `Vec<u8>`".to_string())), "types of a local");
}

/// The checked / wrapping / overflowing Euclidean division of a 128-bit integer, which codegen does not build in: the
/// checked forms are lowered (num-traits' CheckedEuclid), the wrapping and overflowing ones come from the prelude's
/// 128-bit integer methods (once a diagnostic, not a crash: CodeRabbit on #224)
#[test]
fn euclidean_division_of_a_128_bit_integer_checks() {
    for m in ["wrapping_div_euclid", "wrapping_rem_euclid", "overflowing_div_euclid", "overflowing_rem_euclid", "checked_div_euclid", "checked_rem_euclid"] {
        for t in ["u128", "i128"] {
            let src = format!("fn main() {{\n    let a: {t} = 7;\n    let _ = a.{m}(2);\n}}\n");
            let mut s = Session::new(Options { jobs: 1, ..Options::default() });
            let d = s.check(&src);
            assert!(d.is_empty(), "{t}::{m}: {:?}", d.first().map(|d| &d.msg));
        }
    }
}

/// PathBuf's `reserve` calls its String's, which the prelude takes only for a program that writes `reserve`: so does
/// PathBuf's, not with the name that Vec's `push` needs (every build script with a PathBuf and a push)
#[test]
fn a_path_buf_with_a_push_checks() {
    let src = "use std::path::PathBuf;\nfn main() {\n    let p = PathBuf::from(\"a/b\");\n    let mut v = Vec::new();\n    v.push(1);\n    println!(\"{} {}\", p.display(), v.len());\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{:?}", d.first().map(|d| &d.msg));
}

#[test]
fn a_use_of_a_lowercase_enum_brings_only_the_variants_it_names_and_or_bindings_of_two_modes() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    // (`use bar::foo::{alpha, charlie};` does not bring beta: `alpha | beta` binds beta in one alternative (E0408))
    let src = "mod bar {\n    #[allow(non_camel_case_types)]\n    pub enum foo {\n        alpha,\n        beta,\n        charlie,\n    }\n}\nfn main() {\n    use bar::foo::{alpha, charlie};\n    match alpha {\n        alpha | beta => {}\n        charlie => {}\n    }\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.2)), Some((12, "variable `beta` is not bound in all patterns (E0408)".to_string())));
    // (`ref y` in one alternative and `y` in the other: the alternative's mismatch (rustc's E0308 at 5:22), not one
    // inference finds at the scrutinee's literal)
    let src = "fn main() {\n    let x = (0, 2);\n\n    match x {\n        (0, ref y) | (y, 0) => {}\n        _ => (),\n    }\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.1)), Some((5, 22)));
}

#[test]
fn socket_addr_from_and_into_infer_tuple_fields() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let diagnostics = check(r#"
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

struct Host;
impl Into<IpAddr> for Host {
    fn into(self) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))
    }
}

fn main() {
    let v4: SocketAddr = ([127, 0, 0, 1], 80).into();
    let v6: SocketAddr = ([0, 0, 0, 0, 0, 0, 0, 1], 443).into();
    let bytes = [192, 0, 2, 1];
    let local = SocketAddr::from((bytes, 8080));
    let repeated: SocketAddr = ([0; 4], 8081).into();
    let custom: SocketAddr = (Host, 9).into();
    assert!(v4.is_ipv4() && v4.port() == 80);
    assert!(v6.is_ipv6() && v6.port() == 443);
    assert!(local.ip() == IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)) && local.port() == 8080);
    assert!(repeated.ip() == IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)) && repeated.port() == 8081);
    assert!(custom.ip() == IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)) && custom.port() == 9);
}
    "#);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    for argument in ["[0u8; 8]", "[0u16; 4]"] {
        let source = format!(
            "use std::net::SocketAddr; fn main() {{ let _ = SocketAddr::from(({argument}, 80u16)); }}"
        );
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.msg.contains("Into<IpAddr>")), "{diagnostics:?}");
    }
}

#[test]
fn vec_from_and_into_a_vec_by_std_s_from_impls() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    // (an array, literal or not, a `&[T]` / `&[T; N]` / `&mut [T]`, a `&str`, a String, a Vec; `.into()` the same)
    let src = "fn main() {\n    let a = [String::new()];\n    let s = [1u8, 2];\n    let mut m = [3, 4];\n    let _v: Vec<u32> = Vec::from([1, 2]);\n    let _ = Vec::from(a);\n    let _ = Vec::from(&s[..]);\n    let _ = Vec::from(&s);\n    let _ = Vec::from(&mut m[..]);\n    let _ = Vec::from(\"ab\");\n    let _ = Vec::from(String::new());\n    let _ = Vec::from(vec![1]);\n    let _: Vec<u8> = \"ab\".into();\n    let _: Vec<u16> = [1, 2].into();\n}\n";
    assert_eq!(first(src), None);
    // (E0277: `[foo]` is an array of foo's fn item type, so `Vec::from` of it is no `Vec<fn()>`; `vec![foo]` and an
    // unannotated `Vec::from([foo])` are)
    let src = "fn foo() {}\nfn main() {\n    let _: Vec<fn()> = vec![foo];\n    let _ = Vec::from([foo]);\n    let _: Vec<fn()> = Vec::from([foo as fn()]);\n    let _: Vec<fn()> = Vec::from([foo]);\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.1)), Some((6, 24)));
    let src = "fn foo() {}\nfn main() {\n    let _v: Vec<(&str, fn())> = Vec::from([(\"foo\", foo)]);\n}\n";
    assert_eq!(first(src).map(|x| x.0), Some(3));
}

#[test]
fn a_dyn_call_s_where_clause_an_unsafe_drop_in_place_patterns_through_references_and_scans_of_names() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    // (E0277: a method `where Self::A: Foo` through a `dyn Tr<A = ()>` that does not meet it; met, it is called)
    let src = "trait Foo {}\ntrait Tr { type A; fn m(&self) where Self::A: Foo; }\nimpl<T> Tr for T { type A = (); fn m(&self) where Self::A: Foo {} }\nfn main() {\n    let x: &dyn Tr<A = ()> = &5u8;\n    x.m();\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.2)), Some((6, "the trait bound `(): Foo` is not satisfied (E0277)".to_string())));
    let src = "trait Foo {}\nimpl Foo for u8 {}\ntrait Tr { type A; fn m(&self) where Self::A: Foo; }\nimpl<T> Tr for T { type A = u8; fn m(&self) where Self::A: Foo {} }\nfn main() {\n    let x: &dyn Tr<A = u8> = &5u8;\n    x.m();\n}\n";
    assert_eq!(first(src), None);
    // (E0133: a raw pointer's `drop_in_place` outside `unsafe`)
    let src = "fn main() {\n    let mut v = 5u32;\n    let p = &mut v as *mut u32;\n    unsafe { p.drop_in_place() };\n    p.drop_in_place();\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.2.contains("E0133"))), Some((5, true)));
    // (a unit struct's name matches through a reference)
    let src = "struct U;\nfn main() {\n    let U = &U;\n    let U = U;\n}\n";
    assert_eq!(first(src), None);
    // (`Vec::<u8>::from(x)`: x's elements must be u8s; `[foo, bar]` and `[foo as fn(), foo]` are arrays of fn pointers)
    let src = "fn main() {\n    let _ = Vec::<u8>::from([1, 2]);\n    let _ = Vec::<u8>::from([300u16]);\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.2.contains("E0277"))), Some((3, true)));
    let src = "fn foo() {}\nfn bar() {}\nfn main() {\n    let _f: Vec<fn()> = Vec::from([foo, bar]);\n    let _g: Vec<fn()> = Vec::from([foo as fn(), foo]);\n}\n";
    assert_eq!(first(src), None);
    // (a generic parameter named like a std collection is no use of it, beside another error)
    let src = "fn f<HashMap>(_x: HashMap) {}\nfn main() {\n    let _x: u8 = \"s\";\n}\n";
    assert_eq!(first(src).map(|x| x.0), Some(3));
    // (a type alias with a where clause names the type, not its constructor)
    let src = "struct W(u8);\ntype A where W: Sized = W;\nfn main() {\n    let a: A = W(3);\n    let _ = a.0;\n}\n";
    assert_eq!(first(src).filter(|x| !x.2.starts_with("warning")), None);
    // (a raw string's text is no named argument: `w` is the width's)
    let src = "fn main() {\n    let width = 6;\n    let decoy = 1u8;\n    println!(\"{:w$}|\", r#\"\", w = decoy, \"\"#, w = width);\n    let _ = decoy;\n}\n";
    assert_eq!(first(src), None);
    // (`dbg!(a, b)` is the tuple of them)
    let src = "fn main() {\n    assert_eq!((1u8, 2u32), dbg!(1, 2));\n}\n";
    assert_eq!(first(src), None);
    // (a string literal over a CR LF line end of the source holds a LF, as rustc reads the file normalized)
    let src = "fn main() {\r\n    let s = b\"a\r\nb\";\r\n    let _: &[u8; 3] = s;\r\n    let t = r\"a\r\nb\";\r\n    assert_eq!(t.len(), 3);\r\n}\r\n";
    assert_eq!(first(src), None);
}

#[test]
fn foreign_functions_use_the_integer_abi_of_fieldless_enums() {
    let source = r#"
#[repr(u32)]
enum Form { Short = 2, Long = 4 }
unsafe extern "C" {
    fn round_trip(form: Form) -> Form;
}
fn main() {
    let form = unsafe { round_trip(Form::Short) };
    assert_eq!(form as u32, 2);
}
    "#;
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let payload = source.replace("Long = 4", "Long(String)")
        .replace("-> Form;", "-> u32;").replace("assert_eq!(form as u32, 2);", "assert_eq!(form, 2);");
    let diagnostics = check(&payload);
    assert!(diagnostics.iter().any(|d| d.msg.contains("passing this struct by value")), "{diagnostics:?}");
}

#[test]
fn a_transmute_of_fn_pointers_that_pass_differently_and_a_constant_array_s_len() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    // The C ABI returns a fieldless repr(u32) enum in the u32 register.
    let src = "#[repr(u32)]\nenum Foo {\n    A = 0,\n    B = 23,\n}\nextern \"C\" fn foo(_x: usize) -> Foo {\n    Foo::B\n}\nfn main() {\n    let _f: extern \"C\" fn(usize) -> u32 = unsafe { std::mem::transmute(foo as extern \"C\" fn(usize) -> Foo) };\n}\n";
    assert_eq!(first(src), None);
    // Rust ABI aggregates still use a hidden result place. Also reject a
    // pointer cast to a scalar of a different width under the C ABI.
    for source in [src.replace("extern \"C\" ", ""), src.replace("-> u32", "-> u64")] {
        assert_eq!(first(&source).map(|x| (x.0, x.2.contains("is not supported"))), Some((10, true)));
    }
    let src = "fn f(x: u32) -> u32 {\n    x\n}\nfn main() {\n    let _g: fn(i32) -> i32 = unsafe { std::mem::transmute(f as fn(u32) -> u32) };\n}\n";
    assert_eq!(first(src), None);
    // A single impl fixes T. Two possible impls still need an annotation
    // to avoid using an uninstantiated field layout at run time.
    let src = "trait X<T> {}\nstruct S<T> {\n    f: Box<dyn X<T>>,\n}\nstruct F;\nimpl X<isize> for F {}\nfn main() {\n    let _ = S { f: Box::new(F) };\n}\n";
    assert_eq!(first(src), None);
    let ambiguous = src.replace("struct F;", "struct F; impl X<u8> for F {}");
    assert_eq!(first(&ambiguous).map(|x| (x.0, x.2)), Some((8, "type annotations needed for `S<..>`".to_string())));
    let src = "enum Register<const N: u16> {\n    A = 40,\n    B,\n}\nfn main() {\n    let _b = Register::<0>::B as u16;\n    let _a = Register::<1>::A as u16;\n}\n";
    assert_eq!(first(src), None);
    // (a constant array's length from its type: a 32 MiB array is not built on the stack for it)
    let src = "const DATA: [u8; 32 * 1024 * 1024] = [42; 32 * 1024 * 1024];\nfn main() {\n    assert_eq!(DATA.len(), 32 << 20);\n    assert!(!DATA.is_empty());\n}\n";
    assert_eq!(first(src), None);
}

#[test]
fn a_method_of_a_trait_implemented_for_unit() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    // (a trait of the root's implemented for `()`: `().b()`, `B::b(())`, through a `&()`)
    let src = "trait B {\n    fn b(self) -> u8;\n    fn r(&self) -> u8 {\n        4\n    }\n}\nimpl B for () {\n    fn b(self) -> u8 {\n        7\n    }\n}\nfn f(x: &()) -> u8 {\n    x.r() + x.b()\n}\nfn main() {\n    let _ = ().b() + B::b(()) + f(&());\n}\n";
    assert_eq!(first(src), None);
    // (more type arguments than the method has: E0107 at the method)
    let src = "pub trait Ice {\n    fn f(&self, _: ());\n}\nimpl Ice for () {\n    fn f(&self, _: ()) {}\n}\nfn main() {\n    ().f::<()>(());\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.2.contains("method takes 0 generic arguments but 1 generic argument was supplied"))), Some((8, true)));
    // (an opaque result where a `let` writes a type: E0308)
    let src = "use std::fmt::Display;\ntrait Foo {\n    fn bar(&self) -> impl Display;\n}\nimpl Foo for () {\n    fn bar(&self) -> impl Display {\n        \"Hello\"\n    }\n}\nfn main() {\n    let _x: &str = ().bar();\n    println!(\"{}\", ().bar());\n}\n";
    assert_eq!(first(src).map(|x| (x.0, x.2.contains("found opaque type"))), Some((11, true)));
}

#[test]
fn a_mut_accessor_through_a_shared_slice_and_a_macro_call_after_a_string_with_slashes() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    // (`first_mut` / `last_mut` / `get_mut` (of an index or a range) of a `&[T]`: E0596 at the receiver, as rustc; of a `&mut [T]`, none)
    for m in ["first_mut()", "last_mut()", "get_mut(0)", "get_mut(0..1)"] {
        let src = format!("fn main() {{\n    let a = [1, 2, 3];\n    let s: &[i32] = &a;\n    let _ = s.{m};\n}}\n");
        assert_eq!(first(&src).map(|x| (x.0, x.1, x.2.contains("E0596"))), Some((4, 13, true)), "{m}");
        let src = format!("fn main() {{\n    let mut a = [1, 2, 3];\n    let s: &mut [i32] = &mut a;\n    let _ = s.{m};\n}}\n");
        assert_eq!(first(&src), None, "{m}");
        // (through a `&mut Vec` and a range index, which are borrowed `&mut` for the method: `v.get_mut(a..b)`)
        let src = format!("fn main() {{\n    let mut v = vec![1, 2, 3];\n    let r = &mut v;\n    let _ = r.{m};\n    let _ = v[1..].{m};\n}}\n");
        assert_eq!(first(&src), None, "{m}");
    }
    // (a parse error in a macro's expansion, at the rule's token: also when a string before the call has `//`)
    let src = "macro_rules! bad { () => { let x = ; } }\nfn main() { let _ = \"https://host\"; bad!{} }\n";
    assert_eq!(first(src).map(|x| (x.0, x.1)), Some((1, 36)));
    // (the program's definition, not one in a comment before it (CodeRabbit on #224))
    let src = "// macro_rules! bad { () => { let x = ; } }\nmacro_rules! bad { () => { let x = ; } }\nfn main() { bad!{} }\n";
    assert_eq!(first(src).map(|x| (x.0, x.1)), Some((2, 36)));
}

/// unused_parens (#175), at rustc's places: denied by an item's own attribute (the issue's program, each of its five
/// in turn as the ones before are blanked) or for the crate (also through `unused` and `warnings`), at the other places
/// it looks at; not where rustc keeps them (a struct literal before a block, `(a + b) * c`, a tuple, `({ 0 } + 1)`,
/// `if (return 0) {}`, a lazy `let` scrutinee), not without a deny or under an allow, not around what a macro's
/// expansion put in parentheses
#[test]
fn unused_parens_under_deny() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let e = |line: usize, col: usize, what: &str| Some((line, col, format!("unnecessary parentheses around {what}")));
    let mut src = "#[deny(unused_parens)]\nfn f(x: i32) -> i32 {\n    if (x > 3) { return (x); }\n    let y = (x + 1);\n    match (y) { _ => {} }\n    while (false) {}\n    y\n}\nfn main() { println!(\"{}\", f(1)); }\n".to_string();
    for (line, col, what, from, to) in [
        (3, 8, "`if` condition", "(x > 3)", " x > 3 "),
        (3, 25, "`return` value", "(x);", " x ;"),
        (4, 13, "assigned value", "(x + 1)", " x + 1 "),
        (5, 11, "`match` scrutinee expression", "(y)", " y "),
        (6, 11, "`while` condition", "(false)", " false "),
    ] {
        assert_eq!(first(&src), e(line, col, what), "{what}");
        src = src.replace(from, to);
    }
    assert_eq!(first(&src), None);
    let crate_deny = |lint: &str, body: &str| format!("#![deny({lint})]\nstruct S {{ a: i32 }}\nfn f(x: i32, s: S, t: (i32, i32), o: Option<i32>, v: &[i32]) -> i32 {{\n{body}\n}}\nfn main() {{}}\n");
    for (lint, body, want) in [
        ("unused", "    if let Some(y) = (o) { return y; }\n    0", e(4, 22, "`let` scrutinee expression")),
        ("warnings", "    for _ in (0..x) {}\n    0", e(4, 14, "`for` iterator expression")),
        ("unused_parens", "    let mut n = 0;\n    n += (1);\n    n", e(5, 10, "assigned value")),
        ("unused_parens", "    let _ = v[(0)];\n    0", e(4, 15, "index expression")),
        ("unused_parens", "    let _ = Some((1));\n    let _ = x.max((1));\n    0", e(4, 18, "function argument")),
        ("unused_parens", "    let _ = x.max((1));\n    0", e(4, 19, "method argument")),
        ("unused_parens", "    let _ = || (1);\n    0", e(4, 16, "closure body")),
        ("unused_parens", "    match x { _ => (1) }", e(4, 20, "match arm expression")),
        ("unused_parens", "    loop { break (1); }", e(4, 18, "`break` value")),
        ("unused_parens", "    let r = (&x);\n    *r", e(4, 13, "assigned value")),
        ("unused_parens", "    let _ = &s;\n    (t.0)", e(5, 5, "block return value")),
        // (the arms before the scrutinee, as rustc's lint pass meets them; the outer of two)
        ("unused_parens", "    match (x) { _ => (1) }", e(4, 22, "match arm expression")),
        ("unused_parens", "    if ((S { a: 1 }.a == s.a)) {}\n    0", e(4, 8, "`if` condition")),
        ("unused_parens", "    if (S { a: 1 }.a == s.a) {}\n    match (S { a: 2 }) { _ => {} }\n    let b = (t.0 + 1) * 2;\n    let c = (1, 2);\n    let d = ({ 0 } + 1);\n    if (return 0) {}\n    if let true = (b > 0 && c.0 > d) {}\n    b", None),
    ] {
        assert_eq!(first(&crate_deny(lint, body)), want, "{body}");
    }
    // (no deny; an allow of the item, of the statement, of the crate, of a module around it)
    let body = "fn f(x: i32) -> i32 {\n    let y = (x);\n    y\n}\nfn main() { f(1); }\n";
    let padding = " ".repeat(450);
    assert_eq!(first(&format!("#![{padding}deny(unused_parens)]\n{body}")), e(3, 13, "assigned value"));
    assert_eq!(first(&format!("#[cfg_attr(all(), {padding}deny(unused_parens))]\n{body}")), e(3, 13, "assigned value"));
    assert_eq!(first(body), None);
    assert_eq!(first(&format!("#![deny(unused_parens)]\n#[allow(unused_parens)]\n{body}")), None);
    assert_eq!(first(&format!("#![deny(unused_parens)]\n{}", body.replace("    let y", "    #[allow(unused_parens)]\n    let y"))), None);
    assert_eq!(first(&format!("#![deny(warnings)]\n#![allow(unused_parens)]\n{body}")), None);
    let module = "#![deny(unused_parens)]\n#[allow(unused_parens)]\nmod m {\n    pub fn f(x: i32) -> i32 {\n        let y = (x);\n        y\n    }\n}\nfn main() { m::f(1); }\n";
    assert_eq!(first(module), None);
    assert_eq!(first(&module.replace("#[allow(unused_parens)]\n", "")), e(4, 17, "assigned value"));
    // (`allow(warnings)` does not undo a deny of the lint)
    assert_eq!(first(&format!("#![deny(unused_parens)]\n#![allow(warnings)]\n{body}")), e(4, 13, "assigned value"));
    // (the parentheses of a macro's expansion are not the program's: rustc reports none here)
    let mac = "#![deny(unused_parens)]\nmacro_rules! pick {\n    ($c:expr) => {\n        if $c { 1 } else { 2 }\n    };\n}\nfn f(x: i32) -> i32 {\n    let y = pick!(x > 1);\n    y\n}\nfn main() { println!(\"{}\", f(1)); }\n";
    assert_eq!(first(mac), None);
}

/// unused_parens' levels as rustc 1.97 has them (the review of #244): each by the last attribute naming it, the lint's
/// own and `warnings` apart (`allow(warnings)` leaves a deny of the lint; `warn(unused_parens)` is an error under
/// `deny(warnings)`; a crate's later `allow(warnings)` undoes its `deny(warnings)`, a group's forbid lets the lint be
/// allowed); an item's deny under the crate's allow; no attribute read from a string or a comment; and the levels of a
/// module, an impl or a trait for what is in it, not for the items beside it. The accepted ones have no error at all
#[test]
fn unused_parens_levels() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let e = |line: usize, col: usize, what: &str| Some((line, col, format!("unnecessary parentheses around {what}")));
    // (the review's finding each is for: 1 the crate's `warnings`, 2 an item's deny under the crate's allow, 4 strings
    // and comments, 5 the lint and `warnings` apart, 6 modules, impls and traits, 7 source scopes and activation)
    for (finding, src, want) in [
        (1, "#![deny(warnings)]\n#![allow(warnings)]\nfn main() { let _ = (1); }\n", None),
        (1, "#![deny(warnings)]\n#![warn(warnings)]\nfn main() { let _ = (1); }\n", None),
        (1, "#![forbid(warnings)]\n#![allow(warnings)]\nfn main() { let _ = (1); }\n", None),
        (1, "#![forbid(unused)]\n#![allow(unused_parens)]\nfn main() { let _ = (1); }\n", None),
        (1, "#![deny(unused_parens)]\n#![deny(warnings)]\n#![allow(warnings)]\nfn main() { let _ = (1); }\n", e(4, 21, "assigned value")),
        (4, "#[deny(unused_variables)] fn main() { let _ = \"#[deny(unused_parens)]\"; let _ = (1); }\n", None),
        (4, "#[deny(unused_variables)] fn main() { let _ = r#\"#[deny(unused_parens)]\"#; let _ = (1); }\n", None),
        (4, "#[deny(unused_variables)] fn main() {\n    // #[deny(unused_parens)]\n    /* #[deny(unused_parens)] */\n    let _ = (1);\n}\n", None),
        (4, "#![deny(unused_parens)]\nfn main() { let _ = \"#[allow(unused_parens)]\"; let _ = (1); }\n", e(2, 56, "assigned value")),
        (4, "#![deny(unused_parens)]\nfn main() {\n    // #[allow(unused_parens)]\n    let _ = (1);\n}\n", e(4, 13, "assigned value")),
        (2, "#![allow(unused_parens)]\n#[deny(unused_parens)]\nfn main() { let _ = (1); }\n", e(3, 21, "assigned value")),
        (2, "#![allow(unused_parens)]\n#[deny(unused)]\nfn main() { let _ = (1); }\n", e(3, 21, "assigned value")),
        (2, "#![allow(unused_parens)]\n#[deny(warnings)]\nfn main() { let _ = (1); }\n", None),
        (5, "#![deny(unused_parens)]\n#[allow(warnings)]\nfn main() { let _ = (1); }\n", e(3, 21, "assigned value")),
        (5, "#![deny(unused_parens)]\nfn main() {\n    #[allow(warnings)]\n    let _ = (1);\n}\n", e(4, 13, "assigned value")),
        (5, "#![deny(warnings)]\n#[warn(unused_parens)]\nfn main() { let _ = (1); }\n", e(3, 21, "assigned value")),
        (5, "#![deny(warnings)]\nfn main() {\n    #[warn(unused_parens)]\n    let _ = (1);\n}\n", e(4, 13, "assigned value")),
        (5, "#![deny(warnings)]\n#[allow(warnings)]\nfn main() { let _ = (1); }\n", None),
        (6, "#![deny(unused_parens)]\n#[allow(unused_parens)]\nmod m {\n    pub fn f() { let _ = (1); }\n}\nfn main() { m::f(); let _ = (2); }\n", e(6, 29, "assigned value")),
        (6, "#![deny(unused_parens)]\nstruct S;\n#[allow(unused_parens)]\nimpl S {\n    fn f() { let _ = (1); }\n}\nfn main() { S::f(); let _ = (2); }\n", e(7, 29, "assigned value")),
        (6, "#![deny(unused_parens)]\nmod m {\n    #![allow(unused_parens)]\n    pub fn f() { let _ = (1); }\n}\nfn main() { m::f(); let _ = (2); }\n", e(6, 29, "assigned value")),
        (6, "#![deny(unused_parens)]\nfn g() {\n    #![allow(unused_parens)]\n    let _ = (1);\n}\nfn main() { g(); let _ = (2); }\n", e(6, 26, "assigned value")),
        (6, "#![deny(warnings)]\n#[allow(warnings)]\nmod m {\n    pub fn f() { let _ = (1); }\n}\nfn main() { m::f(); }\n", None),
        (6, "#![deny(warnings)]\nstruct S;\n#[allow(warnings)]\nimpl S {\n    fn f() { let _ = (1); }\n}\nfn main() { S::f(); }\n", None),
        (6, "#![deny(warnings)]\nmod m {\n    #![allow(warnings)]\n    pub fn f() { let _ = (1); }\n}\nfn main() { m::f(); let _ = (2); }\n", e(6, 29, "assigned value")),
        (7, "#![deny(unused_parens)]\n#[allow(unused_parens)]\nmod allowed {\n    fn f() { let _ = (1); }\n} fn main() { let _ = (2); }\n", e(5, 23, "assigned value")),
        (7, "#![deny(unused_parens)]\n#[allow(unused_parens)] mod a { pub fn ok() { let _ = (1); } } mod b { pub fn bad() { let _ = (2); } }\nfn main() {}\n", e(2, 95, "assigned value")),
        (7, "#[allow(unused_parens)] mod outer { #[deny(unused_parens)] mod inner { pub fn bad() { let _ = (1); } } }\nfn main() {}\n", e(1, 95, "assigned value")),
        (7, "#[deny(unused_parens)] mod outer { #[allow(unused_parens)] mod inner { pub fn ok() { let _ = (1); } } pub fn bad() { let _ = (2); } }\nfn main() {}\n", e(1, 126, "assigned value")),
        (7, "struct S;\n#[deny(unused_parens)] impl S { fn f() { let _ = (3); } }\nfn main() {}\n", e(2, 50, "assigned value")),
        (7, "fn main() {\n    #[deny(unused_parens)]\n    let _ = (17);\n}\n", e(3, 13, "assigned value")),
        (7, "#[allow(unused_parens)]\nfn main() {\n    #![deny(unused_parens)]\n    #[allow(unused_parens)] let _ = (1);\n    let _ = (2);\n}\n", e(5, 13, "assigned value")),
        (7, "#[allow(unused_parens)]\nfn main() {\n    #![deny(unused_parens)]\n    let _ = (1);\n}\n", e(4, 13, "assigned value")),
        (7, "#![deny(unused_parens)]\nfn f(_: (u8)) { #![allow(unused_parens)] }\nfn main() {}\n", None),
        (7, "struct S;\nimpl S {\n    fn f(_: (u8)) { #![deny(unused_parens)] }\n}\nfn main() {}\n", e(3, 13, "type")),
    ] {
        let d = s.check(src);
        match want {
            None => assert!(d.is_empty(), "finding {finding}: {src:?}: {d:?}"),
            Some(w) => assert_eq!(d.first().map(|d| (d.line, d.col, d.msg.clone())), Some(w), "finding {finding}: {src:?}"),
        }
    }
    let padded = format!("// {}\n#![deny(unused_parens)]\nfn main() {{ let _ = (1); }}", "x".repeat(4500));
    let ds = s.check(&padded);
    assert_eq!(ds.first().map(|d| (d.line, d.col, d.msg.clone())), e(3, 21, "assigned value"));
}

#[test]
fn derive_names_are_macros_not_glob_items() {
    // (#251: a derive's names are macros, in no namespace of a module's items. typenum's `#[derive(Eq, ..)]` beside the
    // `pub type Eq<A, B>` that `operator_aliases::*` brings took the alias, flattened to
    // `typenum__operator_aliases__Eq`: "cannot find derive macro". Each name is defined in two modules here, so that the
    // flattening renames it; rustc 1.97 accepts the programs without an error, and reports the others' on the line
    // given)
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let mods = "mod operator_aliases {\n    pub type Eq<A, B> = (A, B);\n    pub type Cmp<A, B> = Result<A, B>;\n}\nmod other {\n    pub type Eq<A, B> = (B, A);\n    pub type Cmp = u8;\n}\n";
    // (the glob's alias beside the derive, and the alias still the type)
    let src = format!("{mods}use operator_aliases::*;\n#[derive(Eq, PartialEq, Ord, PartialOrd, Clone, Copy, Hash, Debug, Default)]\npub struct Greater;\nfn main() {{\n    let _: Eq<u8, u16> = (1u8, 2u16);\n    let _: Cmp<u8, u16> = Ok(1u8);\n    let _ = Greater == Greater;\n    println!(\"{{:?}}\", Greater.clone());\n}}\n");
    assert_eq!(first(&src), None, "{src}");
    let src = format!("{mods}use operator_aliases::*;\n#[derive(Eq, PartialEq)]\npub struct Greater;\nfn main() {{\n    let _: Eq<u8, u16> = 1u8;\n}}\n");
    assert_eq!(first(&src).map(|d| (d.0, d.2)), Some((13, "mismatched types: expected `(u8, u16)`, found `u8`".to_string())), "{src}");
    // (a glob's `type Debug`, `struct Clone` and `fn Hash`, the module's own `type Ord`, and std's derives by their
    // paths)
    let src = "mod a {\n    pub type Debug = u8;\n    pub struct Clone(pub u8);\n    pub fn Hash() {}\n    pub type Ord = u32;\n    #[derive(PartialEq, Eq, PartialOrd, Ord)]\n    pub struct K(pub Ord);\n}\nmod b {\n    pub type Debug = u16;\n    pub struct Clone;\n    pub fn Hash() {}\n    pub type Ord = i8;\n}\nuse a::*;\n#[derive(Debug, Clone, Hash, PartialEq, core::cmp::Eq)]\nstruct S(u8);\n#[derive(::core::fmt::Debug, std::clone::Clone)]\nstruct T;\nfn main() {\n    let d: Debug = 5;\n    let s = S(Clone(d).0);\n    Hash();\n    println!(\"{:?} {:?} {}\", s.clone(), T.clone(), a::K(1) < a::K(2));\n}\n";
    assert_eq!(first(src), None, "{src}");
    // (an unknown derive beside a glob's alias of its name: by the name as written, at its line)
    let src = "mod a {\n    pub type Foo = u8;\n}\nmod b {\n    pub type Foo = u16;\n}\nuse a::*;\n#[derive(Debug, Foo)]\nstruct S;\nfn main() {\n    let _: Foo = 1;\n}\n";
    assert_eq!(first(src).map(|d| (d.0, d.2)), Some((8, "cannot find derive macro `Foo` in this scope".to_string())), "{src}");
}

/// Inline bounds on functions can bind an associated type to `impl Trait`.
/// Struct generics still reject that syntax.
#[test]
fn impl_in_generics_but_not_a_raw_identifier() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| d.msg.clone())
    };
    assert_eq!(first("fn f<T: Iterator<Item = impl Copy>>() {}\nfn main() {}\n"), None);
    assert_eq!(first("struct S<T: Iterator<Item = impl Copy>>(T);\nfn main() {}\n").as_deref(), Some("`impl Trait` is not allowed in generics"));
    assert_eq!(first("trait r#impl {}\nfn f<T: Iterator<Item: r#impl>>() {}\nfn main() {}\n"), None);
}

#[test]
fn reference_coercion_in_assignment_preserves_the_source_type() {
    let source = r#"trait Number { fn number(&self) -> u8; }
struct Record { field: u8 }
impl Number for Record { fn number(&self) -> u8 { self.field } }
fn number(value: &Record) -> u8 {
    let erased: &dyn Number;
    erased = value;
    let a = value.field;
    let named: &dyn Number = value;
    a + value.field + erased.number() + named.number()
}
fn main() { assert_eq!(number(&Record { field: 3 }), 12); }
"#;
    let mut s = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
    let errors = s.check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let invalid = source.replace("impl Number for Record { fn number(&self) -> u8 { self.field } }", "");
    let errors = s.check(&invalid);
    assert!(errors.iter().any(|error| error.msg.contains("Number")), "{errors:?}");
}

/// `let _: Rc<dyn Tr> = ..` drops its annotation only for an Rc (an Arc for an Arc): another value is a mismatch, as
/// rustc reports it (CodeRabbit on #224)
#[test]
fn a_wildcard_rc_of_dyn_annotation_checks_an_other_value() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(first("use std::rc::Rc;\nfn main() {\n    let _: Rc<dyn Send> = 1u8;\n}\n"), Some((3, "mismatched types: expected `Rc<dyn Send>`, found `u8`".to_string())));
    assert_eq!(first("use std::rc::Rc;\nuse std::fmt::Debug;\nfn main() {\n    let _: Rc<dyn Debug> = Rc::new(5u8);\n}\n"), None);
    assert_eq!(first("use std::sync::Arc;\nuse std::fmt::Debug;\nfn main() {\n    let _: Arc<dyn Debug> = Arc::new(5u8);\n}\n"), None);
}

/// Check-mode cases from CodeRabbit's review of #224 (each against rustc 1.97): a char literal is a const argument of a
/// bound, a comparison `1 + pair < 3` is no bound; a glob in braces brings the collections; `use color::red as
/// renamed;` brings no `red` (so a `red` arm is a binding, E0170); `implé` is no `impl`; a macro's expansion error at
/// its rule's token past a block comment, and at the call when the macro is defined twice
#[test]
fn bounds_imports_and_macro_error_places() {
    let first = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()))
    };
    let tag = "trait Tag<const C: char> {}\nfn f<T: Tag<'x'>>(_t: T) {}\n";
    assert_eq!(first(&format!("{tag}fn main() {{}}\n")), None);
    assert_eq!(first(&format!("{tag}fn g<T: Tag<'x', 'y'>>(_t: T) {{}}\nfn main() {{}}\n")), Some((3, 9, "trait takes 1 generic argument but 2 generic arguments were supplied (E0107)".to_string())));
    let pair = "#[allow(non_camel_case_types)]\ntrait pair<A, B> {}\n";
    assert_eq!(first(&format!("{pair}fn main() {{\n    let pair = 1;\n    let _r = (1 + pair < 3);\n}}\n")), None);
    assert_eq!(first(&format!("{pair}fn g<T: pair<u8>>() {{}}\nfn main() {{}}\n")), Some((3, 9, "trait takes 2 generic arguments but 1 generic argument was supplied (E0107)".to_string())));
    let src = "use std::collections::{*};\nfn main() {\n    let h = HashMap::<u8, u8>::new();\n    println!(\"{}\", h.len());\n    let s: u32 = \"oops\";\n}\n";
    assert_eq!(first(src).map(|d| d.0), Some(5), "{src}");
    let src = "#![allow(non_camel_case_types, unused_imports, unreachable_patterns)]\nenum color { red, green }\nuse color::red as renamed;\nfn main() {\n    let r = match color::green { red => 1, _ => 2 };\n    println!(\"{}\", r);\n}\n";
    assert_eq!(first(src), Some((5, 34, "pattern binding `red` is named the same as one of the variants of the type `color` (E0170)".to_string())));
    assert_eq!(first("trait implé {}\nfn f<T: Iterator<Item: implé>>() {}\nfn main() {}\n"), None);
    let src = "macro_rules! m { () => { /* } */ let x = ; } }\nfn main() { m!{} }\n";
    assert_eq!(first(src).map(|d| (d.0, d.1)), Some((1, 42)), "{src}");
    let src = "macro_rules! m { () => { let y = 0; } }\nmacro_rules! m { () => { let x = ; } }\nfn main() { m!{} }\n";
    assert_eq!(first(src).map(|d| (d.0, d.1)), Some((3, 25)), "{src}");
    // (a `;` in a block comment of the transcriber is no token of it)
    let src = "macro_rules! bad { () => { /* ; */ let x = ; } }\nfn main() { bad!{} }\n";
    assert_eq!(first(src).map(|d| (d.0, d.1)), Some((1, 44)), "{src}");
}

/// unused_parens around types, at rustc 1.97's places: a field's, a generic argument's, a where clause's subject (with a
/// binder of the predicate's own; not a fn pointer type with a binder that is the whole subject without one, whose
/// parentheses keep the binder the type's, rust-lang/rust#105061), an impl's self type, an array type's length (a const
/// expression's); not `dyn` with bounds behind a reference, a tuple or `()`, nor without a deny
#[test]
fn unused_parens_around_types() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col, d.msg.clone()));
    let e = |line: usize, col: usize, what: &str| Some((line, col, format!("unnecessary parentheses around {what}")));
    assert_eq!(first("#![deny(unused_parens)]\nstruct A { a: (u8) }\nfn main() {}\n"), e(2, 15, "type"));
    assert_eq!(first("#![deny(unused_parens)]\n#![allow(dead_code)]\nstruct A(u8, Vec<(u16)>);\nfn main() {}\n"), e(3, 18, "type"));
    assert_eq!(first("#![deny(unused_parens)]\n#![allow(dead_code)]\ntrait Tr {}\nimpl Tr for fn(&u8) {}\nfn f() where (for<'a> fn(&'a u8)): Tr {}\nfn main() {}\n"), None);
    assert_eq!(first("#![deny(unused_parens)]\n#![allow(dead_code)]\ntrait Tr {}\nimpl Tr for fn(&u8) {}\nfn f() where for<'b> (for<'a> fn(&'a u8)): Tr {}\nfn main() {}\n"), e(5, 22, "type"));
    assert_eq!(first("#![deny(unused_parens)]\n#![allow(dead_code)]\ntrait Tr {}\nfn f(_: &mut (dyn Tr + Send)) {}\nfn g(_: Box<(dyn Tr + Send)>) {}\nfn main() {}\n"), e(5, 13, "type"));
    assert_eq!(first("#![deny(warnings)]\nfn main() {\n    let _x: [u8; (3)] = [0; 3];\n}\n"), e(3, 18, "const expression"));
    assert_eq!(first("#![deny(warnings)]\n#![allow(dead_code)]\ntrait Tr {}\nimpl Tr for (u16) {}\nfn main() {}\n"), e(4, 13, "type"));
    assert_eq!(first("#![allow(dead_code)]\nstruct A { a: (u8) }\nfn main() {}\n"), None);
    assert_eq!(first("#![deny(unused_parens)]\n#![allow(dead_code)]\nstruct A { a: (u8,), b: (), c: (u8, u16) }\nfn f() -> u8 { 1u8 as u8 }\nfn main() {}\n"), None);
}

#[test]
fn unused_parens_in_grouped_patterns_and_expressions() {
    let mut session = Session::new(Options { no_cache: true, ..Default::default() });
    for (body, at, what) in [
        ("fn main(){let (x)=3;}", 15, "pattern"),
        ("fn main(){let _=({1});}", 17, "assigned value"),
        ("fn main(){let _=(..3);}", 17, "assigned value"),
        ("fn main(){if let Some(n)=(Some(1)) {}}", 26, "`let` scrutinee expression"),
        ("struct S;impl S{const C:u8=1;}fn main(){let _=(<S>::C);}", 47, "assigned value"),
        ("fn main(){fn n()->i32{let v=(1);v} let _=n();}", 29, "assigned value"),
    ] {
        let ds = session.check(&format!("#![deny(unused_parens)]\n{body}"));
        assert_eq!(ds.first().map(|d| (d.line, d.col, d.msg.clone())), Some((2, at, format!("unnecessary parentheses around {what}"))), "{body}");
    }
    for body in [
        "fn main(){loop { break (_ = 42); } return (_ = 42);}",
        "fn main(){match &1 { &(1 | 2) => (), _ => () }}",
        "fn main(){match 1 { n @ (1 | 2) => (), _ => () }}",
        "fn main(){let (1 | 2) = 1 else {return;};}",
        "fn main(){#[allow(unused_parens)] fn nested()->i32 { let v=(1);v } let _=nested();}",
        "fn main(){#[cfg(any())] fn nested()->i32 {let v=(1);v} }",
    ] {
        let ds = session.check(&format!("#![deny(unused_parens)]\n{body}"));
        assert!(ds.is_empty(), "{body}: {ds:?}");
    }
}

/// A constant's or a static's initializer is checked in a fn of its own (const_check_item): an error in it is at its place
/// in the initializer, as rustc 1.97 reports it, not at the line the initializer starts on; a constant written in a fn
/// (hoisted) keeps its line
#[test]
fn constant_errors_at_their_place() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let mut first = |src: &str| s.check(src).first().map(|d| (d.line, d.col));
    assert_eq!(first("fn f(x: u8) -> u8 { x }\nstatic Y: u8 = {\n    let a: u8 = 1;\n    f(\n        1u16\n    )\n};\nfn main() {}\n"), Some((5, 9)), "a static's block");
    assert_eq!(first("const A: u8 = 1;\nconst C: u8 = 1u16;\nfn main() {}\n"), Some((2, 15)), "a constant's first line");
    assert_eq!(first("pub const X: (u8, u16) = (1,\n    2u8);\nfn main() {}\n"), Some((2, 5)), "a constant's second line");
    assert_eq!(first("fn id<T>(t: T) -> T {\n    t\n}\nstruct S<'y> {\n    f: &'y dyn for<'a> Fn(&'a u8) -> &'a u8,\n}\nunsafe impl<'y> Sync for S<'y> {}\nstatic X: &S = &S {\n    f: &id,\n};\nfn main() {}\n").map(|x| x.0), Some(9), "a generic fn as a higher-ranked trait object in a static");
    assert_eq!(first("fn main() {\n    const C: u8 = 1u16;\n}\n"), Some((2, 1)), "a constant in a fn");
}

#[test]
fn impl_trait_result_of_a_match_or_if_on_a_parameter() {
    // (edition 2021, whose `impl Trait` result captures no lifetime of its own: what a match's scrutinee or an if's
    // condition reads is not in its value unless an arm binds from it (regex-syntax's ascii_class). Each expected line
    // is rustc 1.100's; None where rustc accepts the source)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    let e0700 = |l: usize| Some((l, "hidden type for `impl Trait` captures lifetime that does not appear in bounds (E0700)".to_string()));
    for (src, want) in [
        ("#[derive(Clone, Copy)]\nenum K { A, B }\nfn f(k: &K) -> impl Iterator<Item = u8> {\n    use K::*;\n    let s: &'static [u8] = match *k {\n        A => &[1],\n        B => &[2],\n    };\n    s.iter().copied()\n}\nfn main() { let _ = f(&K::A); }\n", None),
        ("fn f(k: &u8) -> impl Iterator<Item = u8> {\n    let s: &'static [u8] = if *k > 1 { &[1] } else { &[2] };\n    s.iter().copied()\n}\nfn main() { let _ = f(&3); }\n", None),
        ("fn g(k: &[u8]) -> impl Iterator<Item = u8> {\n    match k {\n        x => x.iter().copied(),\n    }\n}\nfn main() { let _ = g(&[1]); }\n", e0700(3)),
        ("fn g(k: &[u8]) -> impl Iterator<Item = u8> {\n    let s = if k.is_empty() { k } else { &k[1..] };\n    s.iter().copied()\n}\nfn main() { let _ = g(&[1]); }\n", e0700(3)),
    ] {
        assert_eq!(check(src), want, "{src}");
    }
}

#[test]
fn ref_binding_through_a_returned_reference() {
    // (edition 2021: `match hirs[0].kind() { K::Concat(ref xs) => &**xs, .. }` borrows what the returned `&K` points
    // to, not the temporary (regex-syntax's lift_common_prefix); a `ref` binding of a value a call returns still borrows
    // the temporary. Each expected line is rustc 1.100's; None where rustc accepts the source)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(check("// `match hirs[0].kind() { K::Concat(ref xs) => &**xs, .. }`: xs borrows what the `&K` the call returns points to,\n// which outlives the match (regex-syntax's lift_common_prefix)\n#[derive(Debug, PartialEq)]\nenum Kind {\n    Lit(u8),\n    Concat(Vec<Hir>),\n}\n#[derive(Debug, PartialEq)]\nstruct Hir {\n    kind: Kind,\n}\nimpl Hir {\n    fn kind(&self) -> &Kind { &self.kind }\n}\nfn common(hirs: Vec<Hir>) -> Result<usize, Vec<Hir>> {\n    if hirs.len() <= 1 {\n        return Err(hirs);\n    }\n    let mut prefix = match hirs[0].kind() {\n        Kind::Concat(ref xs) => &**xs,\n        _ => return Err(hirs),\n    };\n    for h in hirs.iter().skip(1) {\n        let concat = match h.kind() {\n            Kind::Concat(ref xs) => xs,\n            _ => return Err(hirs),\n        };\n        let n = prefix.iter().zip(concat.iter()).take_while(|(x, y)| x == y).count();\n        prefix = &prefix[..n];\n    }\n    Ok(prefix.len())\n}\nfn main() {\n    let c = |v: &[u8]| Hir { kind: Kind::Concat(v.iter().map(|&b| Hir { kind: Kind::Lit(b) }).collect()) };\n    println!(\"{:?}\", common(vec![c(&[1, 2, 3]), c(&[1, 2, 4]), c(&[1, 2])]));\n    println!(\"{:?}\", common(vec![c(&[1]), Hir { kind: Kind::Lit(0) }]).is_err());\n}\n"), None);
    assert_eq!(check("fn f() -> Option<String> { Some(\"a\".into()) }\nfn main() {\n    let r = match f() { Some(ref x) => x, None => return };\n    println!(\"{}\", r);\n}\n"), Some((3, "temporary value dropped while borrowed: it is freed while still in use (E0716)".to_string())));
}

#[test]
fn mutex_guard_cannot_outlive_loop_binding() {
    let src = r#"
use std::sync::{Arc, Mutex, MutexGuard};
fn bad(parent: &Arc<Mutex<u32>>) -> u32 {
    let mut previous: Option<MutexGuard<'_, u32>> = None;
    for _ in 0..2 {
        let local = parent.clone();
        if let Some(guard) = previous.take() { return *guard; }
        previous = Some(match local.try_lock() {
            Ok(guard) => guard,
            Err(_) => local.lock().unwrap(),
        });
    }
    0
}
fn main() { let _ = bad(&Arc::new(Mutex::new(31))); }
"#;
    let diagnostics = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    assert!(diagnostics.iter().any(|d| d.line == 8 && d.msg.contains("`local` does not live long enough")), "{diagnostics:?}");
}

#[test]
fn mut_self_method_stores_only_what_its_signature_lets() {
    // (a `&mut self` method of a type that holds references stores an argument borrowed for one of the type's own
    // lifetimes, not one borrowed for an elided lifetime. Each expected line is rustc 1.100's; None where rustc
    // accepts the source)
    let check = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
        s.check(src).first().map(|d| (d.line, d.msg.clone()))
    };
    assert_eq!(check("struct H<'a> {\n    v: Vec<&'a u8>,\n}\nimpl<'a> H<'a> {\n    fn add(&mut self, x: &'a u8) {\n        self.v.push(x);\n    }\n}\nfn main() {\n    let mut h = H { v: vec![] };\n    {\n        let y = 1;\n        h.add(&y);\n    }\n    println!(\"{}\", h.v.len());\n}\n"), Some((13, "`y` does not live long enough (dropped while still borrowed)".to_string())));
    assert_eq!(check("struct H<'a> {\n    v: Vec<&'a u8>,\n    n: usize,\n}\nimpl<'a> H<'a> {\n    fn look(&mut self, x: &u8) -> usize {\n        self.n += *x as usize;\n        self.n\n    }\n}\nfn main() {\n    let z = 2;\n    let mut h = H { v: vec![&z], n: 0 };\n    {\n        let y = 1;\n        h.look(&y);\n    }\n    println!(\"{} {}\", h.v.len(), h.n);\n}\n"), None);
}

/// `inner.as_ref()` of a type parameter bounded `L: AsRef<Target>`, in a macro's match (either's `for_both!`): a
/// `&Target`, the bound's, not the `&L` the prelude's name-only `AsRef` declares
#[test]
fn as_ref_of_a_bound_with_its_target() {
    let src = "pub enum Either<L, R> { Left(L), Right(R) }
macro_rules! for_both {
    ($value:expr, $pattern:pat => $result:expr) => {
        match $value {
            $crate::Either::Left($pattern) => $result,
            $crate::Either::Right($pattern) => $result,
        }
    };
}
impl<L, R, Target> AsRef<Target> for Either<L, R> where L: AsRef<Target>, R: AsRef<Target> {
    fn as_ref(&self) -> &Target { for_both!(self, inner => inner.as_ref()) }
}
impl<L, R, Target> AsMut<Target> for Either<L, R> where L: AsMut<Target>, R: AsMut<Target> {
    fn as_mut(&mut self) -> &mut Target { for_both!(self, inner => inner.as_mut()) }
}
impl<L, R> AsRef<str> for Either<L, R> where L: AsRef<str>, R: AsRef<str> {
    fn as_ref(&self) -> &str { for_both!(self, inner => inner.as_ref()) }
}
fn main() {}
";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

/// A std iterator type named by its module's path only in a macro's argument (itertools' `peeking_next_impl!
/// (alloc::collections::btree_map::Iter<'a, K, V>)`): the prelude's type for it is brought in by the module's name
#[test]
fn btree_map_iter_by_its_path_in_a_macro() {
    let src = r#"extern crate alloc;
pub trait Peeking: Iterator {
    fn peek_count(&self) -> usize;
}
macro_rules! peeking_impl {
    ($t:ty) => {
        impl<'a, K, V> Peeking for $t {
            fn peek_count(&self) -> usize {
                self.len()
            }
        }
    };
}
peeking_impl!(alloc::collections::btree_map::Iter<'a, K, V>);
fn main() {}
"#;
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn copy_through_a_supertrait_bound_on_a_type_parameter() {
    // `O: ByteOrder` where `ByteOrder: Copy` makes the derived `U16<O>: Copy`.
    let src = r#"use std::marker::PhantomData;
use std::fmt::Debug;
pub trait ByteOrder: Copy + Clone + Debug + Eq + PartialEq {}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BE {}
impl ByteOrder for BE {}
#[derive(Copy, Clone, Eq, PartialEq)]
pub struct U16<O>([u8; 2], PhantomData<O>);
impl<O: ByteOrder> U16<O> {
    pub const fn new(n: u16) -> U16<O> { U16(n.to_be_bytes(), PhantomData) }
    pub fn get(self) -> u16 { u16::from_be_bytes(self.0) }
}
impl<O: ByteOrder> PartialOrd for U16<O> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.get().partial_cmp(&other.get())
    }
}
impl<O: ByteOrder> Debug for U16<O> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("U16").field(&self.get()).finish()
    }
}
fn main() {
    let a: U16<BE> = U16::new(3);
    let b: U16<BE> = U16::new(5);
    println!("{:?} {:?}", a.partial_cmp(&b), a);
}
"#;
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn impls_for_distinct_simd_vector_types_do_not_conflict() {
    let src = r#"use core::arch::x86_64::{__m128, __m128i, __m128d};
pub trait Tr { fn k() -> u8; }
impl Tr for __m128 { fn k() -> u8 { 1 } }
impl Tr for __m128i { fn k() -> u8 { 2 } }
impl Tr for __m128d { fn k() -> u8 { 3 } }
fn main() { println!("{}", <__m128i as Tr>::k()); }
"#;
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn a_type_named_like_the_preludes_imported_from_an_inline_module() {
    // (`Error`, a name the prelude has too: the program's own, through `use foo::Error`, no false E0432)
    let src = r#"mod foo {
    #[derive(Debug)]
    pub struct Error {
        pub k: u8,
    }
}
pub use foo::Error;
fn main() {
    let e = Error { k: 1 };
    println!("{:?}", e);
}
"#;
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    let d = s.check(src);
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn imports_of_names_starting_with_the_prelude_prefix() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    for names in ["__u_Local", "{__u_Local, Other}"] {
        let src = format!("mod foo {{ pub struct __u_Local; pub struct Other; }}\nuse foo::{names};\nfn main() {{ let _ = __u_Local; }}");
        let d = s.check(&src);
        assert!(d.is_empty(), "{d:?}");
    }
}

// `std::process::ExitStatus` / `Output` named in a program with no Command (autocfg, pkg-config: #250)
#[test]
fn process_exit_status_and_output_without_a_command() {
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    for src in [
        "use std::process::{ExitStatus, Output};\nfn ok(o: &Output) -> bool { let s: ExitStatus = o.status; s.success() && o.stdout.is_empty() }\nfn main() {}\n",
        "fn code(s: std::process::ExitStatus) -> Option<i32> { s.code() }\nfn main() {}\n",
    ] {
        let d = s.check(src);
        assert!(d.is_empty(), "{d:?}");
    }
}

/// A path call to a generic trait's method in a generic body, `Contains::contains(self, x)` under
/// `where Self: Contains<T>`, with impls for one type that differ in the trait's arguments: the call is the bound's,
/// not one impl's (ipnet's `IpNet::contains`). The body is checked with no caller
#[test]
fn trait_path_call_under_a_self_bound() {
    let src = "pub trait Contains<T> {\n    fn contains(&self, other: T) -> bool;\n}\npub struct Net(u32, u32);\nimpl Net {\n    pub fn contains<T>(&self, other: T) -> bool where Self: Contains<T> {\n        Contains::contains(self, other)\n    }\n}\nimpl<'a> Contains<&'a Net> for Net {\n    fn contains(&self, other: &Net) -> bool { self.0 <= other.0 && other.1 <= self.1 }\n}\nimpl<'a> Contains<&'a u32> for Net {\n    fn contains(&self, other: &u32) -> bool { self.0 <= *other && *other <= self.1 }\n}\nfn main() {}\n";
    let d = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    assert!(d.is_empty(), "{d:?}");
}

/// An index of a parameter bound by std's `SliceIndex`, in a generic body with no caller: the place is the
/// projection's, `<I as SliceIndex<[A::Item]>>::Output` (smallvec's `Index` / `IndexMut`)
#[test]
fn slice_index_parameter_in_a_generic_body() {
    let src = "use std::ops;\nuse std::ptr;\nuse std::slice::SliceIndex;\npub unsafe trait Array {\n    type Item;\n    fn size() -> usize;\n}\nunsafe impl<T, const N: usize> Array for [T; N] {\n    type Item = T;\n    fn size() -> usize { N }\n}\npub struct SV<A: Array> { v: Vec<A::Item> }\nimpl<A: Array> ops::Deref for SV<A> {\n    type Target = [A::Item];\n    fn deref(&self) -> &[A::Item] { &self.v }\n}\nimpl<A: Array> ops::DerefMut for SV<A> {\n    fn deref_mut(&mut self) -> &mut [A::Item] { &mut self.v }\n}\nimpl<A: Array, I: SliceIndex<[A::Item]>> ops::Index<I> for SV<A> {\n    type Output = I::Output;\n    fn index(&self, index: I) -> &I::Output { &(**self)[index] }\n}\nimpl<A: Array, I: SliceIndex<[A::Item]>> ops::IndexMut<I> for SV<A> {\n    fn index_mut(&mut self, index: I) -> &mut I::Output { &mut (&mut **self)[index] }\n}\nimpl<A: Array> SV<A> {\n    fn zap(&mut self) {\n        unsafe { ptr::drop_in_place(&mut self[..]); }\n        unsafe { self.v.set_len(0); }\n    }\n}\npub fn main() {}\n";
    let d = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn packed_fields_require_aligned_references() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let invalid = r#"#[repr(packed)]
struct Packed { a: u8, b: u32 }
fn main() {
    let value = Packed { a: 0, b: 1 };
    let _ = &value.b;
}
"#;
    let diagnostics = session.check(invalid);
    assert!(diagnostics.iter().any(|d| d.line == 5 && d.msg.contains("(E0793)")), "{diagnostics:?}");

    let valid = r#"#[repr(packed)]
struct Packed { b: u32, pointer: &'static u32, bytes: [u8; 2] }
fn main() {
    let value = Packed { b: 1, pointer: &2, bytes: [3, 4] };
    let _ = &raw const value.b;
    let _ = &*value.pointer;
    let _ = &value.bytes[1];
}
"#;
    let diagnostics = session.check(valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn shallow_generic_aliases_do_not_share_an_expansion_limit() {
    let mut source = String::from("type Link<T> = *const T;\nstruct Node {\n");
    for index in 0..65 {
        source.push_str(&format!("    field{index}: Link<Node>,\n"));
    }
    source.push_str("}\nfn main() {}\n");
    let errors = Session::new(Options::default()).check(&source);
    assert!(errors.is_empty(), "{errors:?}");
}

/// A type alias whose body comes back to it is rustc's E0391 (`type A = B; type B = A;`), reported where the alias is
/// used; resolving it had no end. A long chain of aliases that ends is not one
#[test]
fn type_alias_cycles_are_errors() {
    let first = |src: &str| Session::new(Options::default()).check(src).first().map(|d| (d.line, d.msg.clone()));
    let cycle = |name: &str| format!("cycle detected when expanding type alias `{name}`");
    for (src, line, name) in [
        ("type A = B;\ntype B = A;\nfn main() {\n    let _x: A;\n}\n", 4, "A"),
        ("type A<T> = B<T>;\ntype B<T> = A<T>;\nstruct S {\n    x: A<u8>,\n}\nfn main() {}\n", 3, "A"),
        ("type A<T> = A<T>;\nstruct S {\n    x: A<u8>,\n}\nfn main() {}\n", 2, "A"),
        ("type A = Vec<B>;\ntype B = Option<A>;\nfn f(_: &B) {}\nfn main() {}\n", 3, "B"),
    ] {
        assert_eq!(first(src), Some((line, cycle(name))), "{src}");
    }
    let recursive_default = "type Defaulted<T = Defaulted> = Option<T>;\nfn use_alias(_: &Defaulted) {}\nfn main() {}";
    assert_eq!(first(recursive_default), Some((2, cycle("Defaulted"))));
    let finite_default = "type Defaulted<T = Defaulted<u8>> = Option<T>;\nfn main() { let _: Defaulted = Some(Some(7)); }";
    assert_eq!(first(finite_default), None);
    // (each alias inside the one before: 200 deep, past the count after which the names are kept)
    let mut chain = String::from("type A0 = u8;\n");
    for i in 1..200 {
        chain.push_str(&format!("type A{i} = Option<A{}>;\n", i - 1));
    }
    chain.push_str("fn f(_: &A199) {}\nfn main() {\n    let _x: Option<A0> = Some(1u8);\n    let _y: A1 = _x;\n}\n");
    assert_eq!(first(&chain), None);
    let mut defaults = String::from("type Defaulted<T = Defaulted<u8>, U = u16> = (T, U);\ntype D0 = Defaulted;\n");
    for i in 1..70 {
        defaults.push_str(&format!("type D{i} = D{};\n", i - 1));
    }
    defaults.push_str("fn f(_: &D69) {}\nfn main() { f(&((1u8, 2u16), 3u16)); }\n");
    assert_eq!(first(&defaults), None);
    // (an alias of a std type of its own name is that type, not the alias again)
    assert_eq!(first("use std::fmt;\ntype Error = Box<fmt::Error>;\ntype Result<T> = Option<std::result::Result<T, Error>>;\nfn f() -> Result<u8> {\n    Some(Err(Box::new(fmt::Error)))\n}\nfn main() {\n    println!(\"{:?}\", f());\n}\n"), None);
}

#[test]
fn competing_reference_trait_defaults_are_ambiguous() {
    let source = "struct Value;\n\
        trait First: Sized { fn which(self) -> u8 { 1 } }\n\
        trait Second: Sized { fn which(self) -> u8 { 2 } }\n\
        impl First for &Value {}\n\
        impl Second for &Value {}\n\
        fn main() { let value = Value; let _ = (&value).which(); }";
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0034")), "{diagnostics:?}");
}

#[test]
fn question_mark_uses_declared_from_argument() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = r#"
pub struct ParseError(u8);
fn read() -> Result<u8, ParseError> { Err(ParseError(1)) }
pub fn parse<E: From<ParseError>>() -> Result<u8, E> { Ok(read()?) }
fn parse_generic<E, Source>(value: Result<u8, Source>) -> Result<u8, E>
where E: core::convert::From<Source> + From<()> {
    Ok(value?)
}
trait Decoder {
    type Error: From<ParseError>;
    fn decode() -> Result<u8, Self::Error> { Ok(read()?) }
}
fn main() {}
"#;
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong_argument = source.replace("parse<E: From<ParseError>>", "parse<E: From<()>>")
        .replace("fn main() {}", "struct Other; impl From<()> for Other { fn from(_: ()) -> Self { Self } } fn main() { let _ = parse::<Other>(); }");
    let wrong_trait = format!("mod other {{ pub trait From<T> {{}} }}\n{source}")
        .replace("parse<E: From<ParseError>>", "parse<E: other::From<ParseError>>");
    for (source, line) in [(wrong_argument, 4), (wrong_trait, 5)] {
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|error| error.line == line && error.msg.contains("ParseError")), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn primitive_self_uses_numeric_from_conversion() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = r#"
trait Convert: Sized {
    fn convert(high: i64, low: u64) -> Self;
}
impl Convert for i128 {
    fn convert(high: i64, low: u64) -> Self {
        Some(high).map(|high| Self::from(high) << 64 | Self::from(low)).unwrap()
    }
}
fn main() { assert_eq!(i128::convert(-1, 0), -(1i128 << 64)); }
"#;
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let narrows = r#"
trait Convert { fn convert(value: u16) -> Self; }
impl Convert for u8 {
    fn convert(value: u16) -> Self { Self::from(value) }
}
fn main() { let _ = u8::convert(10); }
"#;
    let diagnostics = check(narrows);
    assert!(diagnostics.iter().any(|d| d.msg.contains("From<u16>") && d.msg.contains("E0277")), "{diagnostics:?}");
}

#[test]
fn standard_borrow_mut_uses_the_call_sites_trait_scope() {
    let source = r#"
mod imported {
    use std::borrow::BorrowMut as _;
    pub fn run() {
        let mut value = 0u8;
        let _: &mut u8 = value.borrow_mut();
    }
}
fn main() {
    imported::run();
    let mut value = 0u8;
    let _: &mut u8 = value.borrow_mut();
}
"#;
    let mut session = Session::new(Options { edition: 2024, jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("no method `borrow_mut`"), "{diagnostics:?}");

    let source = format!("use std::borrow::BorrowMut as _;\n{source}");
    let diagnostics = session.check(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn competing_numeric_from_uses_the_call_sites_trait_scope() {
    let definition = "mod cast {
        pub trait NumCast: Sized { fn from(arg: u8) -> Option<Self>; }
        impl NumCast for i64 { fn from(arg: u8) -> Option<Self> { Some(arg as i64 + 1000) } }
    }
    mod exports { pub use crate::cast::NumCast as Cast; }
    fn value() -> u8 { 2 }
    ";
    let mut session = Session::new(Options::default());
    let unqualified = "fn main() { let _: i64 = i64::from(value()); }";
    for body in [
        unqualified,
        "use exports::Cast as _;
         fn main() { let _ = <i64 as cast::NumCast>::from(value()); }",
        "use cast::NumCast;
         fn convert<T: NumCast>(x: u8) -> Option<T> { T::from(x) }
         fn main() { let _ = convert::<i64>(value()); }",
        "use cast::NumCast; fn main() { let _: i64 = From::from(value()); }",
        "fn main() {
             { use crate::cast::NumCast as _; let _ = <i64 as cast::NumCast>::from(value()); }
             let _: i64 = i64::from(2u8);
         }",
        "use cast::NumCast;
         mod nested { pub fn f() -> i64 { i64::from(2u8) } }
         fn main() { let _ = nested::f(); }",
    ] {
        let diagnostics = session.check(&format!("{definition}{body}"));
        assert!(diagnostics.is_empty(), "{body}: {diagnostics:?}");
    }
    for body in [
        "use cast::NumCast; fn main() { let _: i64 = i64::from(value()); }",
        "use cast::NumCast; fn main() {
             let no_implicit_prelude = 0;
             let _ = [no_implicit_prelude];
             let _: i64 = i64::from(value());
         }",
        "fn main() {
             use crate::cast::NumCast as _;
             fn inner() -> i64 { i64::from(2u8) }
             let _ = inner();
         }",
        "use cast::NumCast; fn main() { let _: fn(u8) -> i64 = i64::from; }",
        "use cast as numeric; use numeric::NumCast as _; fn main() { let _: i64 = i64::from(value()); }",
        "use exports::Cast as _; fn main() { let _: i64 = i64::from(value()); }",
        "fn main() { use crate::cast::*; let _: i64 = i64::from(2u8); }",
        "fn main() { let _: i64 = i64::from(2u8); use crate::cast::NumCast as _; }",
    ] {
        let diagnostics = session.check(&format!("{definition}{body}"));
        assert!(diagnostics.iter().any(|d| d.msg.contains("E0034")), "{body}: {diagnostics:?}");
    }
    assert!(session.check(&format!("{definition}{unqualified}")).is_empty());

    let distinct = "trait NumCast: Sized { fn from(x: u8) -> Option<Self>; }
        impl NumCast for i64 { fn from(x: u8) -> Option<Self> { Some(x as i64) } }
        mod unrelated { pub trait NumCast {} }
        mod nested {
            use crate::unrelated::NumCast as _;
            pub fn convert() -> i64 { i64::from(2u8) }
        }
        fn main() { let _ = nested::convert(); }";
    let diagnostics = session.check(distinct);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let hoisted = "fn main() {
        fn inner() -> i64 { i64::from(2u8) }
        let _ = inner();
    }";
    assert!(session.check(&format!("{definition}{hoisted}")).is_empty());
    let imported = hoisted.replace("fn main() {", "fn main() { use crate::cast::NumCast as _;");
    let diagnostics = session.check(&format!("{definition}{imported}"));
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0034")), "{diagnostics:?}");
}

#[test]
fn numeric_from_scope_resolution_handles_reexports_and_shortcuts() {
    let definition = "mod source {
        pub mod nested {
            pub trait Cast { fn from(x: i64) -> Self; }
            impl Cast for i64 { fn from(x: i64) -> Self { x + 1000 } }
        }
    }
    struct Marker;
    impl From<Marker> for i64 { fn from(_: Marker) -> Self { 1 } }
    ";
    for extra in [
        "use source::nested::Cast; fn main() { let _ = i64::from(1i64); }",
        "use source::*; use nested::Cast; fn main() { let _ = i64::from(1i64); }",
        "mod prelude { pub use crate::source::nested::Cast as _; }
         use prelude::*; fn main() { let _ = i64::from(1i64); }",
    ] {
        let diagnostics = Session::new(Options::default()).check(&format!("{definition}{extra}"));
        assert!(diagnostics.iter().any(|d| d.msg.contains("E0034")), "{extra}: {diagnostics:?}");
    }
    for extra in [
        "mod shadow { pub struct Cast; }
         use source::nested::*; use shadow::Cast;
         fn main() { let _ = i64::from(1i64); }",
        "use source::nested::Cast; fn main() { let _: i64 = From::from(1i64); }",
        "struct Input;
         impl From<Input> for i64 { fn from(_: Input) -> Self { 2 } }
         fn main() { let f: fn(Input) -> i64 = i64::from; let _ = f(Input); }",
    ] {
        let diagnostics = Session::new(Options::default()).check(&format!("#![deny(trivial_numeric_casts)]\n{definition}{extra}"));
        assert!(diagnostics.is_empty(), "{extra}: {diagnostics:?}");
    }
}

#[test]
fn poll_clone_requires_a_clonable_payload() {
    let source = "use std::task::Poll;\n\
        struct NotClone;\n\
        fn needs_clone<T: Clone>(_: T) {}\n\
        fn main() { needs_clone(Poll::Ready(NotClone)); }";
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("Clone")), "{diagnostics:?}");
    let valid = source.replace("Ready(NotClone)", "Ready(1u8)");
    let diagnostics = Session::new(Options::default()).check(&valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn destructuring_assignments_do_not_implicitly_dereference() {
    let check = |body| {
        let source = format!("struct Pair(u8, u8); struct Record {{ value: u8 }}\nfn main() {{ {body} }}");
        Session::new(Options::default()).check(&source)
    };
    for body in [
        "(..) = &();",
        "Pair(..) = &Pair(1, 2);",
        "let r = &Record { value: 3 }; Record { .. } = r;",
        "let mut x = 0u8; ((..), x) = (&(), 1);",
    ] {
        let errors = check(body);
        assert!(errors.iter().any(|error| error.msg.contains("mismatched types")), "{body}: {errors:?}");
    }
    let errors = check("(..) = (); Pair(..) = Pair(1, 2); let (..) = &(); let Pair(..) = &Pair(1, 2);");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn struct_expression_requires_a_base_even_in_an_unused_generic() {
    let source = "struct Record { value: u8 }
fn unused<T>() { let _ = Record { value: 1, .. }; }
fn main() {}";
    let errors = Session::new(Options::default()).check(source);
    assert!(errors.iter().any(|error| error.msg.contains("base expression required")), "{errors:?}");
}

#[test]
fn constructor_values_obey_sized_requirements() {
    let check = |src: &str| Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(src);
    for source in [
        "fn main() {\n    let _ = Option::<[u8]>::None;\n}",
        "enum E<T> { Some(T), Empty }\nfn main() { let _ = E::<[u8]>::Empty; }",
    ] {
        let diags = check(source);
        assert!(diags.iter().any(|d| d.line == 2 && d.msg.contains("type `[u8]` cannot be known")), "{source}\n{diags:?}");
    }
    for source in [
        "enum E<T: ?Sized> { Some(Box<T>), Empty }\nfn main() { let _ = E::<[u8]>::Empty; }",
        "struct Wrapper<T: ?Sized>(Box<T>);\nfn main() { let _: Option<Wrapper<[u8]>> = None; }",
    ] {
        let diags = check(source);
        assert!(diags.is_empty(), "{source}\n{diags:?}");
    }
}

#[test]
fn standalone_const_and_static_need_sized_storage() {
    let valid = "struct Wide([u8]); const BYTES: &[u8] = &[1, 2]; static TEXT: &str = \"ok\"; fn main() {}";
    let diagnostics = Session::new(Options::default()).check(valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    for source in [
        "struct Wide([u8]); const VALUE: Wide = panic!(\"unused\"); fn main() {}",
        "static VALUE: [u8] = *b\"abc\"; fn main() {}",
    ] {
        let diagnostics = Session::new(Options::default()).check(source);
        assert!(diagnostics.iter().any(|error| error.msg.contains("cannot be known at compilation time")), "{source}: {diagnostics:?}");
    }
}

#[test]
fn comment_only_asm_checks_unsafety_and_inout_places() {
    for (source, message) in [
        (
            "fn main() { let mut x = 1u64; core::arch::asm!(\"/*{0}*/\", inout(reg) x); }",
            "use of inline assembly is unsafe",
        ),
        (
            "fn main() { let x = 1u64; unsafe { core::arch::asm!(\"/*{0}*/\", inout(reg) x); } }",
            "cannot assign twice to immutable variable",
        ),
        (
            "fn main() { unsafe { core::arch::asm!(\"/*{0}*/\", inout(reg) 1u64); } }",
            "invalid asm output",
        ),
    ] {
        let errors = Session::new(Options::default()).check(source);
        assert!(errors.iter().any(|e| e.msg.contains(message)), "{errors:?}");
    }
}

#[test]
fn unchecked_integer_arithmetic_checks_calls_and_const_overflow() {
    for (source, code) in [
        ("fn main() { let _ = 1u8.unchecked_add(1); }", "E0133"),
        ("fn main() { let _ = u8::unchecked_add(1, 1); }", "E0133"),
        ("fn main() { let _ = core::primitive::u8::unchecked_add(1, 1); }", "E0133"),
        ("const VALUE: u8 = 1u8.unchecked_add(1); fn main() {}", "E0133"),
        ("const VALUE: u8 = u8::unchecked_add(1, 1); fn main() {}", "E0133"),
        ("const VALUE: i8 = unsafe { i8::MAX.unchecked_add(1) }; fn main() {}", "E0080"),
        ("const VALUE: u128 = unsafe { u128::unchecked_mul(u128::MAX, 2) }; fn main() {}", "E0080"),
        ("fn main() { unsafe { 1u8.unchecked_mul(); } }", "E0061"),
        ("fn main() { unsafe { u8::unchecked_sub(1); } }", "E0061"),
        ("fn main() { unsafe { 1u8.unchecked_mul::<u8>(2); } }", "E0107"),
        ("fn main() { unsafe { u8::unchecked_sub::<u8>(1, 1); } }", "E0107"),
    ] {
        let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
        assert!(diagnostics.iter().any(|diagnostic| diagnostic.msg.contains(code)), "{source}: {diagnostics:?}");
    }
}

#[test]
fn unchecked_slice_split_checks_unsafety_on_each_receiver_path() {
    for source in [
        "fn main() { let x = [1, 2]; let _ = x.split_at_unchecked(1); }",
        "fn main() { let mut x = [1, 2]; let _ = x[..].split_at_mut_unchecked(1); }",
        "fn main() { let mut x = vec![1, 2]; let _ = x.split_at_mut_unchecked(1); }",
    ] {
        let mut session = Session::new(Options { jobs: 1, ..Options::default() });
        let errors = session.check(source);
        assert!(errors.iter().any(|diagnostic| diagnostic.msg.contains("E0133")), "{source}");
    }
}

#[test]
fn closure_coherence_keeps_nested_header_parameters_generic() {
    let source = "struct F; struct W<T>(T); trait Tr {} impl<T: Fn()> Tr for W<T> {} impl<F> Tr for W<Box<F>> {} fn main() {}";
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(source);
    assert!(errors.iter().any(|diagnostic| diagnostic.msg.contains("conflicting implementations")));
}

#[test]
fn boxed_impl_coherence_checks_trait_arguments() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let disjoint = "trait Bound {} impl Bound for u32 {} trait Encode<T: Bound + ?Sized> {} \
        impl<T: Bound + ?Sized> Encode<T> for T {} \
        impl<T: Bound + ?Sized> Encode<T> for Box<T> {} \
        impl<T: Bound + ?Sized> Encode<T> for &Box<T> {} fn main() {}";
    let errors = session.check(disjoint);
    assert!(errors.is_empty(), "{errors:?}");

    let overlapping = "trait Encode<T> {} impl<T> Encode<u8> for T {} \
        impl Encode<u8> for Box<u32> {} fn main() {}";
    let errors = session.check(overlapping);
    assert!(errors.iter().any(|diagnostic| diagnostic.msg.contains("conflicting implementations")), "{errors:?}");
}

#[test]
fn compound_assignment_method_requires_an_import() {
    let source = "fn main() { let mut v = 7u32; v.bitand_assign(5); }";
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(source);
    assert!(errors.iter().any(|diagnostic| diagnostic.msg.contains("no method") && diagnostic.msg.contains("bitand_assign")));
}

#[test]
fn compound_assignment_method_reserves_its_receiver() {
    let source = "use std::ops::BitAndAssign; fn main() { let mut n = 7u32; n.bitand_assign(n + 1); n.bitand_assign({ n = 5; 1 }); }";
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(source);
    assert!(errors.iter().any(|diagnostic| diagnostic.msg.contains("cannot assign to") && diagnostic.msg.contains("because it is borrowed")));
}

/// typenum's `Trim` of a difference: `<U as Invert>::Output` asks for itself through each impl that fits (an unresolved
/// projection is kept aside and the other impls are tried), two wide and as deep as the depth bound. The check ended
/// only once each nested lookup is made once (Program::assoc_of_with)
#[test]
fn typenum_trim_of_a_difference_ends() {
    let source = r#"// typenum's Trim: `<U as Invert>::Output`, then its trailing zeros, then inverted again
use std::marker::PhantomData;
pub trait Bit { const V: u64; }
pub struct B0;
pub struct B1;
impl Bit for B0 { const V: u64 = 0; }
impl Bit for B1 { const V: u64 = 1; }
pub trait Unsigned { fn to_u64() -> u64; }
pub struct UTerm;
pub struct UInt<U, B>(PhantomData<(U, B)>);
impl Unsigned for UTerm { fn to_u64() -> u64 { 0 } }
impl<U: Unsigned, B: Bit> Unsigned for UInt<U, B> { fn to_u64() -> u64 { U::to_u64() * 2 + B::V } }
pub trait InvertedUnsigned { fn to_u64() -> u64; }
pub struct InvertedUTerm;
pub struct InvertedUInt<IU: InvertedUnsigned, B: Bit>(PhantomData<(IU, B)>);
impl InvertedUnsigned for InvertedUTerm { fn to_u64() -> u64 { 0 } }
impl<IU: InvertedUnsigned, B: Bit> InvertedUnsigned for InvertedUInt<IU, B> { fn to_u64() -> u64 { IU::to_u64() * 2 + B::V } }

pub trait Trim { type Output; }
pub type TrimOut<A> = <A as Trim>::Output;
pub trait TrimTrailingZeros { type Output; }
pub trait Invert { type Output; }
pub trait PrivateInvert<Rhs> { type Output; }
pub type PrivateInvertOut<A, Rhs> = <A as PrivateInvert<Rhs>>::Output;

impl Invert for UTerm { type Output = InvertedUTerm; }
impl<U: Unsigned, B: Bit> Invert for UInt<U, B>
where U: PrivateInvert<InvertedUInt<InvertedUTerm, B>>,
{ type Output = PrivateInvertOut<U, InvertedUInt<InvertedUTerm, B>>; }
impl<IU: InvertedUnsigned> PrivateInvert<IU> for UTerm { type Output = IU; }
impl<IU: InvertedUnsigned, U: Unsigned, B: Bit> PrivateInvert<IU> for UInt<U, B>
where U: PrivateInvert<InvertedUInt<IU, B>>,
{ type Output = PrivateInvertOut<U, InvertedUInt<IU, B>>; }
impl Invert for InvertedUTerm { type Output = UTerm; }
impl<IU: InvertedUnsigned, B: Bit> Invert for InvertedUInt<IU, B>
where IU: PrivateInvert<UInt<UTerm, B>>,
{ type Output = <IU as PrivateInvert<UInt<UTerm, B>>>::Output; }
impl<U: Unsigned> PrivateInvert<U> for InvertedUTerm { type Output = U; }
impl<U: Unsigned, IU: InvertedUnsigned, B: Bit> PrivateInvert<U> for InvertedUInt<IU, B>
where IU: PrivateInvert<UInt<U, B>>,
{ type Output = <IU as PrivateInvert<UInt<U, B>>>::Output; }
impl TrimTrailingZeros for InvertedUTerm { type Output = InvertedUTerm; }
impl<IU: InvertedUnsigned> TrimTrailingZeros for InvertedUInt<IU, B1> { type Output = Self; }
impl<IU: InvertedUnsigned> TrimTrailingZeros for InvertedUInt<IU, B0>
where IU: TrimTrailingZeros,
{ type Output = <IU as TrimTrailingZeros>::Output; }
impl<U: Unsigned> Trim for U
where
    U: Invert,
    <U as Invert>::Output: TrimTrailingZeros,
    <<U as Invert>::Output as TrimTrailingZeros>::Output: Invert,
{ type Output = <<<U as Invert>::Output as TrimTrailingZeros>::Output as Invert>::Output; }

pub trait PrivateSub<Rhs = Self> { type Output; }
pub type PrivateSubOut<A, Rhs> = <A as PrivateSub<Rhs>>::Output;
pub trait Minus<Rhs> { type Output; }
impl Minus<UTerm> for UTerm { type Output = UTerm; }
impl<Ul: Unsigned, Bl: Bit, Ur: Unsigned> Minus<Ur> for UInt<Ul, Bl>
where
    UInt<Ul, Bl>: PrivateSub<Ur>,
    PrivateSubOut<UInt<Ul, Bl>, Ur>: Trim,
{ type Output = TrimOut<PrivateSubOut<UInt<Ul, Bl>, Ur>>; }
impl<U: Unsigned> PrivateSub<UTerm> for U { type Output = U; }
impl<Ul: Unsigned, Ur: Unsigned> PrivateSub<UInt<Ur, B0>> for UInt<Ul, B0>
where Ul: PrivateSub<Ur>,
{ type Output = UInt<PrivateSubOut<Ul, Ur>, B0>; }
impl<Ul: Unsigned, Ur: Unsigned> PrivateSub<UInt<Ur, B0>> for UInt<Ul, B1>
where Ul: PrivateSub<Ur>,
{ type Output = UInt<PrivateSubOut<Ul, Ur>, B1>; }
impl<Ul: Unsigned, Ur: Unsigned> PrivateSub<UInt<Ur, B1>> for UInt<Ul, B1>
where Ul: PrivateSub<Ur>,
{ type Output = UInt<PrivateSubOut<Ul, Ur>, B0>; }

// (of a type parameter: nothing is known of `Ul`'s Invert but that it has one)
fn trimmed<Ul: Unsigned + Trim>() -> u64
where TrimOut<Ul>: Unsigned,
{ <TrimOut<Ul> as Unsigned>::to_u64() }

type U4 = UInt<UInt<UInt<UTerm, B1>, B0>, B0>;
type U6 = UInt<UInt<UInt<UTerm, B1>, B1>, B0>;
// 0b0110, with a zero in front: trimmed, 6
type U6z = UInt<UInt<UInt<UInt<UTerm, B0>, B1>, B1>, B0>;
fn main() {
    println!("{}", <<U4 as Invert>::Output as InvertedUnsigned>::to_u64());
    println!("{}", trimmed::<U4>());
    println!("{}", trimmed::<U6>());
    println!("{}", <U6z as Unsigned>::to_u64());
    println!("{}", trimmed::<U6z>());
    // 6 - 4 = 2, and 6 - 6 = 0 (all its digits trimmed)
    println!("{}", <<U6 as Minus<U4>>::Output as Unsigned>::to_u64());
    println!("{}", <<U6 as Minus<U6>>::Output as Unsigned>::to_u64());
}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let errors = session.check(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn an_explicit_crate_forbid_applies_to_active_item_lint_levels() {
    let check = |src| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    for (source, line, message) in [
        (
            "#![forbid(/* keep this lint */ deprecated)]\n#[allow(deprecated)]\nfn main() {}\n",
            2,
            "allow(deprecated) incompatible with previous forbid (E0453)",
        ),
        (
            "#![forbid(unused_variables)]\n#[allow(unused)]\nfn main() {}\n",
            2,
            "allow(unused) incompatible with previous forbid (E0453)",
        ),
        (
            "#![forbid(overflowing_literals)]\n#[allow(overflowing_literals)]\nfn main() {}\n",
            2,
            "allow(overflowing_literals) incompatible with previous forbid (E0453)",
        ),
        (
            "#![forbid(non_snake_case)]\n#[allow(bad_style)]\nfn main() {}\n",
            2,
            "allow(bad_style) incompatible with previous forbid (E0453)",
        ),
    ] {
        let errors = check(source);
        assert!(errors.iter().any(|diagnostic| diagnostic.line == line && diagnostic.msg == message), "{errors:?}");
    }
    for source in [
        "#![forbid(deprecated)]\n#[cfg(any())]\n#[allow(deprecated)]\nfn disabled() {}\nfn main() {}\n",
        "#![forbid(deprecated)]\n#[deny(deprecated)]\nfn main() {}\n",
        "#![forbid(unused)]\n#[allow(unused_variables)]\nfn main() {}\n",
    ] {
        let errors = check(source);
        assert!(errors.is_empty(), "{errors:?}");
    }
}

#[test]
fn explicit_reference_outlives_bounds_apply_to_impl_members() {
    let source = r#"
use std::io::Write;
use std::sync::Arc;

trait MakeWriter<'a> {
    type Writer: Write;
    fn make(&'a self) -> Self::Writer;
}

impl<'a, W> MakeWriter<'a> for Arc<W> where &'a W: Write + 'a {
    type Writer = &'a W;
    fn make(&'a self) -> Self::Writer { self }
}

fn main() {}
"#;
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let missing = source.replace("Write + 'a", "Write");
    let diagnostics = check(&missing);
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0309")), "{diagnostics:?}");
}

/// A method of an impl for a reference (`impl<T: Buf> Buf for &mut T`): its `&'b self` is `&'b &'_ mut T`, so `T: 'b`
/// holds in the body (bytes' forwarding `chunks_vectored`), and a real region error there is still reported
#[test]
fn receiver_of_an_impl_for_a_reference_implies_its_parameter_outlives() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let head = r#"trait Buf {
    fn chunk(&self) -> &[u8];
    fn chunks<'a>(&'a self, dst: &mut [&'a [u8]]) -> usize {
        if dst.is_empty() {
            return 0;
        }
        dst[0] = self.chunk();
        1
    }
    fn pick<'a, 'b>(&'a self, other: &'b u8) -> &'a u8;
}
"#;
    let forwarding = |receiver: &str, body: &str| {
        format!(
            "{head}impl<T: Buf + ?Sized> Buf for {receiver} {{
    fn chunk(&self) -> &[u8] {{
        (**self).chunk()
    }}
    fn chunks<'b>(&'b self, dst: &mut [&'b [u8]]) -> usize {{
        (**self).chunks(dst)
    }}
    fn pick<'a, 'b>(&'a self, other: &'b u8) -> &'a u8 {{
        {body}
    }}
}}
fn main() {{}}
"
        )
    };
    for receiver in ["&mut T", "&T", "Box<T>", "&mut &T"] {
        let body = if receiver == "&mut &T" { "(***self).pick(other)" } else { "(**self).pick(other)" };
        let source = forwarding(receiver, body).replace("(**self).ch", if receiver == "&mut &T" { "(***self).ch" } else { "(**self).ch" });
        let errors = check(&source);
        assert!(errors.is_empty(), "{receiver}: {errors:?}");
    }
    for receiver in ["&mut T", "Box<T>"] {
        let errors = check(&forwarding(receiver, "other"));
        assert!(errors.iter().any(|d| d.line == 20 && d.msg.contains("lifetime may not live long enough")), "{receiver}: {errors:?}");
    }
}

#[test]
fn opaque_callable_captures_follow_edition() {
    let source = r#"
use std::sync::Arc;
fn capture<'a>(callback: Arc<dyn Fn() + 'a>) -> impl Fn() {
    move || callback()
}
fn main() {}
"#;
    let mut rust_2021 = Session::new(Options { jobs: 1, edition: 2021, ..Options::default() });
    let errors = rust_2021.check(source);
    assert!(errors.iter().any(|err| err.msg.ends_with("(E0700)")), "{errors:?}");

    let static_capture = source.replace(" + 'a", "");
    let errors = rust_2021.check(&static_capture);
    assert!(errors.is_empty(), "{errors:?}");

    let mut rust_2024 = Session::new(Options { jobs: 1, edition: 2024, ..Options::default() });
    let errors = rust_2024.check(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn opaque_result_keeps_the_loans_of_a_captured_generic_value() {
    let source = r#"
trait Put { fn put(&mut self, byte: u8); }
impl Put for Vec<u8> { fn put(&mut self, byte: u8) { self.push(byte) } }
impl<T: Put + ?Sized> Put for &mut T { fn put(&mut self, byte: u8) { (**self).put(byte) } }
fn wrap<T: Put>(value: T) -> impl Put { value }

fn main() {
    let mut bytes: Vec<u8> = vec![];
    let mut writer = wrap(&mut bytes);
    writer.put(8);
    println!("{:?}", bytes);
}
"#;
    for edition in [2021, 2024] {
        let mut session = Session::new(Options { jobs: 1, edition, ..Options::default() });
        for (before_read, line) in [("", 11), ("let _moved = writer;\n    ", 12)] {
            let source = source.replace("println!", &format!("{before_read}println!"));
            let diagnostics = session.check(&source);
            assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains("mutably borrowed")), "{diagnostics:?}");
        }
        let dropped = source.replace("println!", "drop(writer);\n    println!");
        let diagnostics = session.check(&dropped);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

#[test]
fn map_entries_keep_the_map_borrowed() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for (map, module) in [("HashMap", "hash_map"), ("BTreeMap", "btree_map")] {
        let expressions = [
            "*map.entry(1).or_insert(2)",
            "*map.entry(1).or_insert_with(|| 2)",
            "*map.entry(1).key()",
        ];
        for expr in expressions {
            let source = format!(
                "use std::collections::{map};\nfn example(map: &mut {map}<i32, i32>) -> i32 {{\n    let value = {expr};\n    value + map.len() as i32\n}}\nfn main() {{}}"
            );
            let diagnostics = session.check(&source);
            assert!(diagnostics.is_empty(), "{diagnostics:?}");
        }
        for (binding, result) in [
            ("let value = map.entry(1).or_insert(2);", "*value"),
            ("let value = map.entry(1).or_insert_with(|| 2);", "*value"),
            ("let entry = map.entry(1);", "*entry.key()"),
            ("let value = match map.entry(1) { Entry::Occupied(e) => e.into_mut(), Entry::Vacant(e) => e.insert(2) };", "*value"),
        ] {
            let source = format!(
                "use std::collections::{{{map}, {module}::Entry}};\nfn example(map: &mut {map}<i32, i32>) -> i32 {{\n    {binding}\n    let length = map.len();\n    {result} + length as i32\n}}\nfn main() {{}}"
            );
            let diagnostics = session.check(&source);
            assert!(
                diagnostics.iter().any(|d| d.line == 4 && d.msg.contains("mutably borrowed")),
                "{source}\n{diagnostics:?}"
            );
        }
    }
}

#[test]
fn dyn_callable_reference_requires_the_right_kind_and_signature() {
    let source = r#"
fn require_fn<F: Fn(u8) -> u8>(_: F) {}
fn require_mut<F: FnMut(u8) -> u8>(_: F) {}
fn wrong_mutability(f: &mut dyn Fn(u8) -> u8) { require_fn(f); }
fn wrong_mutability_shared(f: &dyn FnMut(u8) -> u8) { require_mut(f); }
fn wrong_input(f: &dyn Fn(u32) -> u8) { require_fn(f); }
fn wrong_result(f: &dyn Fn(u8) -> u32) { require_fn(f); }
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert_eq!(diagnostics.len(), 4, "{diagnostics:?}");
    for line in 4..=7 {
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains("trait bound")), "{diagnostics:?}");
    }
}

#[test]
fn callable_blanket_impl_fills_unwritten_closure_inputs() {
    let source = r#"
struct Uri;
struct Request;
trait Resolve {
    fn resolve(&self, uri: &Uri) -> Result<u32, String>;
}

impl<F, E> Resolve for F
where
    F: Fn(&Uri) -> Result<u32, E>,
    E: Into<String>,
{
    fn resolve(&self, uri: &Uri) -> Result<u32, String> {
        self(uri).map_err(Into::into)
    }
}

impl Request {
    fn resolved(self, resolver: impl Resolve + 'static + Sync + Send) -> u32 {
        resolver.resolve(&Uri).unwrap()
    }

    fn with_override(self, override_value: u32) -> u32 {
        self.resolved(move |_: &_| Ok::<u32, String>(override_value))
    }
}

fn main() {
    assert_eq!(Request.with_override(42), 42);
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn impl_types_use_associated_equalities_to_constrain_parameters() {
    let checked = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let input = checked("trait Marker {}\nimpl<F, T> Marker for F where F: Fn(T) {}\nfn main() {}\n");
    assert_eq!(input.len(), 1, "{input:?}");
    assert_eq!(input[0].line, 2);
    assert!(input[0].msg.contains("the type parameter `T` is not constrained"), "{input:?}");

    let projection = checked("trait Assoc { type Output; }\ntrait Marker {}\nimpl<T: Assoc> Marker for (<T as Assoc>::Output,) {}\nfn main() {}\n");
    assert_eq!(projection.len(), 1, "{projection:?}");
    assert_eq!(projection[0].line, 3);
    assert!(projection[0].msg.contains("the type parameter `T` is not constrained"), "{projection:?}");

    let missing = checked("trait Listener { type Addr; }\ntrait Connected<T> {}\nimpl<L: Listener> Connected<L> for L::Missing {}\nfn main() {}\n");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].line, 3);
    assert!(missing[0].msg.contains("associated type `Missing` not found"), "{missing:?}");

    let output = checked("trait Marker {}\nimpl<F, T> Marker for F where F: Fn() -> T {}\nfn main() {}\n");
    assert!(output.is_empty(), "{output:?}");
    let chain = checked("trait Assoc { type Output; }\ntrait Marker {}\nimpl<I, T, U> Marker for I where U: Assoc<Output = T>, I: Assoc<Output = U> {}\nfn main() {}\n");
    assert!(chain.is_empty(), "{chain:?}");
}

#[test]
fn await_requires_a_future_and_points_at_the_await_token() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for source in [
        "async fn f() {\n    ()\n        .await;\n}\nfn main() {}",
        "async fn f() {}\nasync fn g() {\n    (&f()).await;\n}\nfn main() {}",
        "async fn f<T>(_: T) {\n    1u8\n        .await;\n}\nfn main() {}",
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 3, "{source}\n{diagnostics:?}");
        assert!(diagnostics[0].msg.ends_with("is not a future (E0277)"), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn await_moves_a_named_mutable_reference() {
    let check = |body| {
        let source = format!("use std::future::Ready; async fn run(future: &mut Ready<()>) {{ {body} }} fn main() {{}}");
        Session::new(Options::default()).check(&source)
    };
    for body in ["future.await; let _again = future;", "let next = async { future.await }; next.await; let _again = future;"] {
        let errors = check(body);
        assert_eq!(errors.len(), 1, "{body}: {errors:?}");
        assert!(errors[0].msg.contains("use of moved value: `future`"), "{body}: {errors:?}");
    }
    let errors = check("(&mut *future).await; let _again = future;");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn directly_recursive_async_impl_methods_need_boxing() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let src = "struct Value;\nimpl Value {\n    async fn count(&self, n: usize) {\n        if n > 0 { self.count(n - 1).await; }\n    }\n}\nfn main() {}\n";
    let errors = check(src);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, 3);
    assert!(errors[0].msg.contains("recursion in an async fn requires boxing"), "{errors:?}");
    assert!(check(&src.replace("self.count(n - 1).await", "Box::pin(self.count(n - 1)).await")).is_empty());

    let shadowed = "struct Value;\ntrait Count { async fn count(&self); }\nimpl Count for Value { async fn count(&self) { self.count().await; } }\nimpl Value { async fn count(&self) {} }\nfn main() {}\n";
    assert!(check(shadowed).is_empty());
}

#[test]
fn required_trait_members_belong_to_their_own_impl() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let requirements = r#"
trait Values<T> {
    type Output;
    const NUMBER: usize;
    const DEFAULT: usize = 2;
    fn run(&self);
    fn provided(&self) {}
}
"#;
    let valid = r#"
impl Values<u8> for &i32 {
    type Output = u32;
    const NUMBER: usize = 1;
    fn run(&self) {}
}
impl Values<u16> for &i32 {
    type Output = u64;
    const NUMBER: usize = 3;
    fn run(&self) {}
}
fn main() {}
"#;
    let complete = format!("{requirements}{valid}");
    assert!(check(&complete).is_empty());
    let incomplete = complete.replace(
        "    const NUMBER: usize = 3;\n    fn run(&self) {}\n",
        "",
    );
    let errors = check(&incomplete);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        errors[0].line,
        incomplete.lines().position(|line| line.starts_with("impl Values<u16>")).unwrap() + 1,
    );
    assert!(errors[0].msg.contains("missing: `NUMBER`, `run`"), "{errors:?}");
}

#[test]
fn mutable_reference_copy_and_clone_bounds() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let bad_call = r#"
fn requires_copy<T: Copy>(_: T) {}
fn unused<X>(value: &mut i32) {
    requires_copy(value);
}
fn main() {}
"#;
    let errors = check(bad_call);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, 4);
    assert!(errors[0].msg.contains("&mut i32: Copy"), "{errors:?}");

    let bad_derive = r#"
#[derive(Clone)]
struct Holder<'a, T> {
    value: &'a mut T,
}
fn main() {}
"#;
    let errors = check(bad_derive);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, 4);
    assert!(errors[0].msg.contains("&mut T: Clone"), "{errors:?}");

    let assumed_bounds = r#"
fn requires_copy<T: Copy>(_: T) {}
fn unused<'a, X>(value: &'a mut i32)
where
    &'a mut i32: Copy,
{
    requires_copy(value);
}

#[derive(Clone)]
struct Holder<'a, T>
where
    &'a mut T: Clone,
{
    value: &'a mut T,
}

fn main() {}
"#;
    let errors = check(assumed_bounds);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn direct_static_access_during_initialization() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let invalid = r#"
static mut STATE: u8 = 0;
static WRITES_STATE: () = unsafe {
    STATE = 1;
};
static RECURSIVE: u8 = { RECURSIVE };
static WRITES_ITSELF: (u8, ()) = (0, unsafe {
    (&raw const WRITES_ITSELF.0).cast_mut().write(1);
});
fn main() {}
"#;
    let errors = check(invalid);
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert_eq!(errors.iter().map(|e| e.line).collect::<Vec<_>>(), [4, 6, 8]);
    assert!(errors[0].msg.contains("modifying a static's initial value"), "{errors:?}");
    for error in &errors[1..] {
        assert!(error.msg.contains("access itself during initialization"), "{errors:?}");
    }

    let valid = r#"
#![allow(static_mut_refs)]
static mut STATE: u8 = 0;
static ZST: () = ();
static EMPTY_WRITE: () = unsafe { (&raw const ZST).cast_mut().write(()) };
static UNTAKEN_WRITE: () = unsafe { if false { STATE = 1; } };
static REFERENT: u8 = 4;
static REFERENCE: &u8 = &REFERENT;

struct Storage(u8);
impl Storage {
    const fn write(&mut self, _: u8) {}
}
static mut STORAGE: Storage = Storage(0);
static USES_INHERENT_METHOD: () = unsafe { (&mut STORAGE).write(1); };
fn main() {}
"#;
    let errors = check(valid);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn associated_type_needs_bounds_of_where_only_parameter() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let src = r#"
trait Marker {}
impl Marker for u8 {}

trait Driver { type Value; }
struct Adapter<I>(I);

impl<I, T> Driver for Adapter<I>
where
    I: Iterator<Item = T>,
    T: Marker,
{
    type Value = u32;
}

"#;
    let valid = format!("{src}\nfn read<D: Driver>(_: D, x: D::Value) -> D::Value {{ x }}\n\
        fn main() {{ assert_eq!(read(Adapter(vec![1u8].into_iter()), 7), 7); }}");
    let errors = check(&valid);
    assert!(errors.is_empty(), "{errors:?}");

    for ty in ["()", "std::vec::IntoIter<u16>"] {
        let invalid = format!("{src}\nfn read(x: <Adapter<{ty}> as Driver>::Value) -> u32 {{ x }}\n\
            fn main() {{ let _ = read(7); }}");
        let errors = check(&invalid);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].msg.contains("cannot find associated type `Value`"), "{errors:?}");
    }
}

#[test]
fn const_and_static_array_length_errors_point_to_the_length() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    for declaration in ["const NUMBERS:", "static NUMBERS:"] {
        let source = format!("{declaration}\n    [u32; (i8::MAX + 1i8) as usize]\n    = [0; 1];\nfn main() {{}}");
        let errors = check(&source);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].line, 2);
        assert!(errors[0].msg.contains("would overflow (E0080)"), "{errors:?}");
    }
}

#[test]
fn structured_where_bound_selects_the_generic_method() {
    let source = r#"
use std::ops::BitAnd;

trait Unsigned {}
trait Bit {}
struct End;
struct First;
struct Second;
struct Word<H, L>(H, L);
impl Unsigned for End {}
impl<H: Unsigned, L: Bit> Unsigned for Word<H, L> {}
impl Bit for First {}
impl Bit for Second {}

trait Normalize { type Output; fn normalize(self) -> Self::Output; }
impl Normalize for End {
    type Output = Self;
    fn normalize(self) -> Self::Output { self }
}
impl<H, L> Normalize for Word<H, L> {
    type Output = Self;
    fn normalize(self) -> Self::Output { self }
}

trait Inner<R> { type Output; fn run(self, rhs: R) -> Self::Output; }
impl<H: Unsigned, L: Bit> Inner<End> for Word<H, L> {
    type Output = End;
    fn run(self, _: End) -> Self::Output { End }
}
impl<H: Unsigned, G: Unsigned> Inner<Word<G, Second>> for Word<H, First> {
    type Output = Self;
    fn run(self, _: Word<G, Second>) -> Self::Output { self }
}

impl<H: Unsigned, L: Bit, R: Unsigned> BitAnd<R> for Word<H, L>
where
    Word<H, L>: Inner<R>,
    <Word<H, L> as Inner<R>>::Output: Normalize,
{
    type Output = <<Word<H, L> as Inner<R>>::Output as Normalize>::Output;
    fn bitand(self, rhs: R) -> Self::Output { self.run(rhs).normalize() }
}

fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn generic_trait_calls_use_the_structured_caller_bound() {
    let source = r#"
struct Slots<T, S, A = ()>(T, S, A);

trait Visit<N> {
    fn visited(&self, node: &N) -> bool;
}

impl<N: Eq, S> Visit<N> for Slots<N, S> {
    fn visited(&self, node: &N) -> bool { &self.0 == node }
}

trait Filter<N> {
    fn by_method(&self, node: N) -> bool;
    fn by_qualified_call(&self, node: N) -> bool;
}

impl<N, S> Filter<N> for Slots<N, S>
where
    Slots<N, S>: Visit<N>,
{
    fn by_method(&self, node: N) -> bool { self.visited(&node) }
    fn by_qualified_call(&self, node: N) -> bool {
        <Slots<N, S> as Visit<N>>::visited(self, &node)
    }
}

fn main() {}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong_bound = source.replace("Slots<N, S>: Visit<N>,", "Slots<N, S>: Visit<u16>,");
    let diagnostics = session.check(&wrong_bound);
    assert!(!diagnostics.is_empty(), "a bound with different arguments cannot justify the calls");
}

#[test]
fn structured_operator_bounds_select_the_right_operand_type() {
    let source = r#"
use std::ops::Mul;

#[derive(Copy, Clone)]
struct Scalar<T>(T);
struct Zero;
struct Pair<L, R>(L, R);

impl<T> Mul<Zero> for Scalar<T> {
    type Output = Zero;
    fn mul(self, _: Zero) -> Zero { Zero }
}

impl<T: Copy, L, R> Mul<Pair<L, R>> for Scalar<T>
where
    Scalar<T>: Mul<L> + Mul<R>,
{
    type Output = Pair<<Scalar<T> as Mul<L>>::Output, <Scalar<T> as Mul<R>>::Output>;
    fn mul(self, rhs: Pair<L, R>) -> Self::Output {
        Pair(self * rhs.0, self * rhs.1)
    }
}

fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn debug_delegation_uses_the_receiver_where_bound() {
    let source = r#"
use std::fmt;

struct Inner<T>(T);
impl<T: fmt::Debug> fmt::Debug for Inner<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Inner").field(&self.0).finish()
    }
}

struct Outer<T> { inner: Inner<T> }
impl<T> fmt::Debug for Outer<T> where Inner<T>: fmt::Debug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Debug::fmt(&self.inner, f)
    }
}
fn main() {}
"#;
    let errors = Session::new(Options::default()).check(source);
    assert!(errors.is_empty(), "{errors:?}");
    let unbounded = source.replace(" where Inner<T>: fmt::Debug", "");
    let errors = Session::new(Options::default()).check(&unbounded);
    assert!(errors.iter().any(|error| error.msg.contains("E0277") && error.msg.contains("Debug")), "{errors:?}");
}

#[test]
fn async_default_method_moves_an_unbounded_associated_type() {
    let source = r#"
use std::future::Future;

trait Task {
    type Params;

    fn start(&self, params: Self::Params) -> impl Future<Output = Start<Self>>
    where
        Self: Sized,
    {
        async { Start { params } }
    }
}

struct Start<T: Task> { params: T::Params }
fn main() {}
"#;
    let errors = Session::new(Options::default()).check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let copy = source.replace("type Params;", "type Params: Copy;");
    let errors = Session::new(Options::default()).check(&copy);
    assert!(errors.iter().any(|error| error.msg.contains("E0373")), "{errors:?}");
}

#[test]
fn dyn_coercion_infers_callable_outputs_from_a_unique_impl() {
    let common = r#"
trait Choose {}
struct Wrapper<G, F, T> { callback: F, inner: Option<G>, value: Option<T> }
impl<G, F, T> Wrapper<G, F, T> {
    fn new(callback: F) -> Self { Self { callback, inner: None, value: None } }
}
fn choose() -> Box<dyn Choose> { Box::new(Wrapper::new(|| || 7)) }
fn main() {}
"#;
    let check = |impls| Session::new(Options::default()).check(&format!("{common}{impls}"));
    let errors = check("impl<G, F, T> Choose for Wrapper<G, F, T> where G: Fn() -> T, F: Fn() -> G {}");
    assert!(errors.is_empty(), "{errors:?}");

    let errors = check(
        "impl<G: Fn() -> u8, F: Fn() -> G> Choose for Wrapper<G, F, u8> {}\n\
         impl<G: Fn() -> u16, F: Fn() -> G> Choose for Wrapper<G, F, u16> {}",
    );
    assert!(errors.iter().any(|error| error.msg.contains("cannot infer type parameter")), "{errors:?}");
}

#[test]
fn collected_map_items_keep_borrows_from_the_iterator_when_used() {
    let source = r#"
enum Output<'a> { Owned(Vec<u8>), Borrowed(&'a [u8]) }
fn view(data: &[u8]) -> Result<&[u8], ()> { Ok(data) }

fn direct<'a>(input: Vec<Vec<u8>>) -> Vec<Output<'a>> {
    input.iter().map(|data| Output::Borrowed(data.as_slice())).collect()
}

fn early<'a>(input: Vec<Vec<u8>>) -> Vec<Output<'a>> {
    input.iter().map(|data| {
        if data.is_empty() { return Output::Borrowed(data.as_slice()); }
        Output::Owned(data.to_vec())
    }).collect()
}

fn through_result<'a>(input: Vec<Vec<u8>>) -> Result<Vec<Output<'a>>, ()> {
    input.iter().map(|data| view(data).map(Output::Borrowed)).collect()
}
fn main() {}
"#;
    let errors = Session::new(Options::default()).check(source);
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors.iter().all(|error| error.msg.contains("E0515")), "{errors:?}");
}

#[test]
fn a_pin_receiver_bound_does_not_hide_an_unpinned_extension_method() {
    let source = r#"
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
pub trait Stream { type Item; fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>>; }

macro_rules! ready {
    ($e:expr) => {
        match $e {
            Poll::Ready(value) => value,
            Poll::Pending => return Poll::Pending,
        }
    };
}

pub trait StreamExt: Stream {
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Self::Item>>
    where
        Self: Unpin,
    {
        Stream::poll_next(Pin::new(self), cx)
    }
}
impl<S: Stream + ?Sized> StreamExt for S {}

pub struct TryNextFuture<'a, S: ?Sized> {
    stream: &'a mut S,
}

impl<S: Unpin + ?Sized> Unpin for TryNextFuture<'_, S> {}

impl<T, E, S> Future for TryNextFuture<'_, S>
where
    S: Stream<Item = Result<T, E>> + Unpin + ?Sized,
{
    type Output = Result<Option<T>, E>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let res = ready!(self.stream.poll_next(cx));
        Poll::Ready(res.transpose())
    }
}

pub fn next<S: Stream + ?Sized>(stream: &mut S) -> TryNextFuture<'_, S> {
    TryNextFuture { stream }
}

fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn expected_future_output_resolves_a_pinned_argument() {
    let source = r#"use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
struct Value<T>(T);
impl<T> Future for Value<T> {
    type Output = T;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<T> { Poll::Pending }
}
struct Reply;
fn accepts<F: Future<Output = Result<Reply, ()>>>(_: F) {}
fn error<T>(value: ()) -> Value<Result<T, ()>> { Value(Err(value)) }
fn main() { accepts(Box::pin(error(()))); }
"#;
    let mut s = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
    let errors = s.check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let mismatched = source.replace("Box::pin(error(()))", "Box::pin(error::<u8>(()))");
    let errors = s.check(&mismatched);
    assert!(errors.iter().any(|error| error.msg.contains("type mismatch resolving")), "{errors:?}");
}

#[test]
fn boxed_futures_keep_borrows_from_async_captures() {
    let source = r#"
use std::future::Future;
fn from_closure() -> Box<dyn Future<Output = u32>> {
    let x = 31;
    Box::new((async || x)())
}
fn from_block() -> Box<dyn Future<Output = u32>> {
    let x = 32;
    Box::new(async { x })
}
fn owned() -> Box<dyn Future<Output = u32>> {
    let x = 33;
    Box::new(async move { x })
}
fn main() {}
"#;
    let errors = Session::new(Options::default()).check(source);
    assert_eq!(errors.len(), 2, "{errors:?}");
    for line in [5, 9] {
        assert!(errors.iter().any(|error| error.line == line && error.msg.contains("E0373")), "{errors:?}");
    }
}

#[test]
fn future_poll_callbacks_preserve_returned_borrows() {
    let common = r#"
use std::{pin::Pin, task::{Context, Poll, Waker}};
fn call<R>(f: impl FnOnce() -> R) -> R { f() }
fn main() {}
"#;
    let inherent = r#"
struct Task;
impl Task {
    fn poll<'a>(self: Pin<&mut Self>, context: &mut Context<'a>) -> Poll<&'a Waker> {
        Poll::Ready(context.waker())
    }
}
impl std::future::Future for Task {
    type Output = &'static Waker;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Ready(Waker::noop())
    }
}
fn escape() -> &'static Waker {
    let waker = Waker::noop().clone();
    let mut context = Context::from_waker(&waker);
    let mut task = Task;
    let mut task = Pin::new(&mut task);
    if let Poll::Ready(value) = call(|| task.as_mut().poll(&mut context)) {
        return value;
    }
    panic!("pending")
}
"#;
    let recursive = r#"
use std::future::Future;
struct Task<'a>(Option<&'a Task<'a>>);
impl<'a> Future for Task<'a> {
    type Output = Option<&'a Task<'a>>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Ready(self.0)
    }
}
fn escape() -> Option<&'static Task<'static>> {
    let local = Task(None);
    let mut task = Task(Some(&local));
    let mut task = Pin::new(&mut task);
    let mut context = Context::from_waker(Waker::noop());
    if let Poll::Ready(value) = call(|| task.as_mut().poll(&mut context)) {
        return value;
    }
    None
}
"#;
    for (fixture, local) in [(inherent, "waker"), (recursive, "local")] {
        let errors = Session::new(Options::default()).check(&format!("{common}{fixture}"));
        assert!(errors.iter().any(|error| error.msg.contains("E0515") && error.msg.contains(local)), "{errors:?}");
    }
}

#[test]
fn result_error_conversion_keeps_real_error_borrows() {
    let src = r#"
struct Error<'a>(&'a str);
fn fallback() -> Result<(), Error<'static>> {
    let local = String::from("fallback");
    match None::<()>.ok_or_else(|| Error(local.as_str())) {
        Ok(value) => Ok(value),
        Err(error) => Err(error),
    }
}
fn borrowed_error() -> Result<(), Error<'static>> {
    let local = String::from("error");
    let result = Err::<(), _>(local.as_str());
    match result.map_err(Error) {
        Ok(value) => Ok(value),
        Err(error) => Err(error),
    }
}
fn main() {}
"#;
    let errors = Session::new(Options::default()).check(src);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().any(|d| d.line == 5 && d.msg.contains("E0373")), "{errors:?}");
    assert!(errors.iter().any(|d| d.line == 15 && d.msg.contains("E0515")), "{errors:?}");
}

#[test]
fn boxed_error_conversion_does_not_erase_a_local_borrow() {
    let source = r#"
use std::{error::Error, fmt};
#[derive(Debug)]
struct Borrowed<'a>(&'a u32);
impl fmt::Display for Borrowed<'_> {
    fn fmt(&self, writer: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(writer, "{}", self.0)
    }
}
impl Error for Borrowed<'_> {}
fn wrap<C: Into<Box<dyn Error + Send + Sync>>>(cause: C) -> Box<dyn Error + Send + Sync> {
    cause.into()
}
fn main() {
    let local = 42;
    println!("{}", wrap(Borrowed(&local)));
}
"#;
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("the trait bound `Borrowed: Into")), "{diagnostics:?}");
}

#[test]
fn placeholder_projection_through_supertrait_is_one_type() {
    // `L: Item` with `trait Item: Link`: `L::Handle` is `Link`'s, the same type the list's method gives, so the
    // popped handle holds no borrow of the guard it came through (tokio's ShardedList::pop_back)
    let src = r#"
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;
pub struct G<'a, T: ?Sized>(std::sync::MutexGuard<'a, T>);
impl<'a, T: ?Sized> Deref for G<'a, T> { type Target = T; fn deref(&self) -> &T { &*self.0 } }
impl<'a, T: ?Sized> DerefMut for G<'a, T> { fn deref_mut(&mut self) -> &mut T { &mut *self.0 } }
pub unsafe trait Link { type Handle; type Target; unsafe fn from_raw(ptr: NonNull<Self::Target>) -> Self::Handle; }
pub struct LinkedList<L: Link> { tail: Option<NonNull<L::Target>> }
impl<L: Link> LinkedList<L> {
    pub fn pop_back(&mut self) -> Option<L::Handle> { unsafe { let last = self.tail?; self.tail = None; Some(L::from_raw(last)) } }
}
pub unsafe trait Item: Link {}
pub struct Sharded<L: Item> { list: std::sync::Mutex<LinkedList<L>> }
impl<L: Item> Sharded<L> {
    pub fn pop_back(&self) -> Option<L::Handle> { let mut lock = G(self.list.lock().unwrap()); let node = lock.pop_back(); node }
}
fn main() {}
"#;
    let errors = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn placeholder_projection_bound_on_one_supertrait_path_is_kept() {
    // `Fixed: Base<A = u32>` binds `A` whichever way `Base` is reached first: `T::A` is a u32, copied, not moved
    for both in ["Fixed + Plain", "Plain + Fixed"] {
        let src = format!(
            "pub trait Base {{ type A; }}\npub trait Plain: Base {{}}\npub trait Fixed: Base<A = u32> {{}}\npub trait Both: {both} {{}}\npub fn duplicate<T: Both>(x: T::A) -> (T::A, T::A) {{ (x, x) }}\nfn main() {{}}\n"
        );
        let errors = Session::new(Options { jobs: 1, ..Options::default() }).check(&src);
        assert!(errors.is_empty(), "{both}: {errors:?}");
    }
}

#[test]
fn fnonce_parameter_rebound_only_by_an_earlier_top_level_let() {
    // A by-value `FnOnce` parameter called from two closures is moved into the first. An `if let` binding of the same
    // name before them, or a `let` after them, does not change what they capture; a top-level `let` before them does.
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    for body in [
        "if let Some(f) = o { return f; } let c = || f(); let d = || f(); c() + d()",
        "let c = || f(); let d = || f(); let f = o.unwrap_or(0); c() + d() + f",
    ] {
        let src = format!("fn run(f: impl FnOnce() -> u8, o: Option<u8>) -> u8 {{ {body} }}\nfn main() {{ println!(\"{{}}\", run(|| 1, None)); }}\n");
        let errors = check(&src);
        assert!(errors.iter().any(|e| e.msg.contains("use of moved value: `f`")), "{body}: {errors:?}");
    }
    let src = "fn run(f: impl FnOnce() -> u8) -> u8 { let mut f = Some(f); let c = || f.take().map_or(0, |g| g()); let mut c = c; c() }\nfn main() { println!(\"{}\", run(|| 1)); }\n";
    let errors = check(src);
    assert!(errors.is_empty(), "{errors:?}");
}

/// `LocalKey::try_with`'s Err is std's `AccessError`, which `?` converts with the caller's `From<AccessError>` (tokio's
/// `self.inner.try_with(..)??` in `task_local`'s `LocalKey::scope_inner`, #743). The prelude's gave `()`: "mismatched
/// types: expected `ScopeInnerErr`, found `()`"
#[test]
fn local_key_try_with_fails_with_an_access_error() {
    let source = r#"
use std::cell::RefCell;
use std::thread::{AccessError, LocalKey};
enum ScopeInnerErr { BorrowError, AccessError }
impl From<std::cell::BorrowMutError> for ScopeInnerErr { fn from(_: std::cell::BorrowMutError) -> Self { Self::BorrowError } }
impl From<AccessError> for ScopeInnerErr { fn from(_: AccessError) -> Self { Self::AccessError } }
struct Key<T: 'static> { inner: &'static LocalKey<RefCell<Option<T>>> }
impl<T: 'static> Key<T> {
    fn scope_inner(&'static self, slot: &mut Option<T>) -> Result<(), ScopeInnerErr> {
        self.inner.try_with(|inner| inner.try_borrow_mut().map(|mut r| std::mem::swap(slot, &mut *r)))??;
        Ok(())
    }
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn static_closure_checks_capture_types() {
    let check = |src| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let input = r#"
async fn static_task<F: FnOnce() -> usize + Send + 'static>(f: F) -> usize { f() }
async fn query<T: Send>(value: T) -> usize {
    static_task(move || std::mem::size_of::<T>()).await
}
fn main() {}
"#;
    let errors = check(input);
    assert!(errors.is_empty(), "{errors:?}");

    let capture = input.replace("std::mem::size_of::<T>()", "{ drop(value); 0 }");
    let errors = check(&capture);
    assert!(errors.iter().any(|error| error.msg.contains("E0310")), "{errors:?}");
}

#[test]
fn async_outlives_separates_captures_from_output() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let source = r#"
use std::future::Future;
use std::pin::Pin;

struct Slot<'a, T>(Pin<Box<dyn Future<Output = T> + Send + 'a>>);

impl<'a, T> Slot<'a, T> {
    fn new<F: Future<Output = T> + Send + 'a>(future: F) -> Self {
        Self(Box::pin(future))
    }
}

struct NeedsStatic<T: 'static>(T);
struct Holder<T>(Slot<'static, T>);

impl<T: Send> Holder<T> {
    fn empty(value: T) -> Self {
        Self(Slot::new(async { unreachable!() }))
    }
}

fn main() {
    let local = 42;
    let _ = Holder::empty(&local);
    let _ = NeedsStatic(());
}
"#;
    for block in [
        "async { unreachable!() }",
        "async { let pending: Option<T> = None; std::future::pending::<()>().await; pending.unwrap() }",
    ] {
        let modified = source.replace("async { unreachable!() }", block);
        let diagnostics = check(&modified);
        assert!(diagnostics.is_empty(), "{block}: {diagnostics:?}");
    }

    let captured = source.replace("async { unreachable!() }", "async move { value }");
    let diagnostics = check(&captured);
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0310")), "{diagnostics:?}");
}

/// A generic function that bounds its parameter by 'static (`S: 'static`) knows that in its closures too: a method of
/// `impl<S: 'static> Task<S>` called on a capture there asks it of the capture's `S` (tokio's
/// `LocalOwnedTasks::remove`, `self.with_inner(|inner| inner.list.remove(task.header_ptr()))`, #743). The closure's
/// regions from outside lost what the function knew outlives 'static: "lifetime may not live long enough (`'_` must
/// outlive `'static`)". Without the function's bound it is E0310, as rustc says
#[test]
fn a_closure_knows_its_function_bounds_a_parameter_by_static() {
    let source = r#"
use std::marker::PhantomData;
struct Task<S> { h: u32, _p: PhantomData<S> }
impl<S: 'static> Task<S> {
    fn id(&self) -> u32 { self.h }
}
fn with<F: FnOnce(u32) -> u32>(f: F) -> u32 { f(1) }
fn remove<S: 'static>(task: &Task<S>) -> u32 {
    with(|x| x + task.id())
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let unbounded = source.replace("fn remove<S: 'static>", "fn remove<S>");
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&unbounded);
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0310")), "{diagnostics:?}");
}

/// A callee's `impl Trait` result bound changed from `+ 'static` to `+ '_` (and back): the check record of its caller
/// is not reused across the edit, as the call's result regions depend on it (Program::opaque_static, part 116)
#[test]
fn check_memo_sees_a_changed_impl_trait_result_bound() {
    let a = "fn class(k: &u8) -> impl Iterator<Item = u8> + 'static {\n    let s: &'static [u8] = if *k == 0 { &[1] } else { &[2] };\n    s.iter().copied()\n}\nfn st(k: &u8) -> impl Iterator<Item = u8> + 'static { class(k) }\nfn main() { for x in st(&0) { println!(\"{x}\"); } }\n";
    let b = a.replacen("+ 'static {\n    let s", "+ '_ {\n    let s", 1);
    assert_ne!(a, b);
    let f = |d: &[zustc::Diagnostic]| d.iter().map(|x| (x.line, x.col, x.msg.clone())).collect::<Vec<_>>();
    for keep in [false, true] {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        if keep {
            s.keep_for_edits();
        }
        for src in [a, b.as_str(), a, b.as_str()] {
            let d1 = s.check(src);
            let d2 = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
            assert_eq!(f(&d1), f(&d2), "keep {keep}\n{src}");
        }
        assert!(f(&s.check(&b)).iter().any(|d| d.0 == 5 && d.2.contains("lifetime may not live long enough")), "keep {keep}");
    }
}

/// A callee's `-> &'a (impl Trait + 'a)` result edited to `-> &'a impl Trait` (and back): the check record of its
/// caller is not reused across the edit, as the call's result regions depend on whether the opaque type outlives 'a by
/// its own bound (Program::opaque_ref_captures, part 164; SigSyn::opaque_static's 3)
#[test]
fn check_memo_sees_a_changed_ref_impl_trait_result_bound() {
    let a = "pub trait Trait {}\npub struct Foo;\nimpl Trait for Foo {}\nfn mk<'a, F: Fn()>(_f: F, x: &'a Foo) -> &'a (impl Trait + 'a) { x }\nfn use_<'a>(x: &'a Foo) -> &'a impl Trait { let n = 1; mk(|| { let _ = &n; }, x) }\nfn main() { let f = Foo; let _ = use_(&f); }\n";
    let b = a.replacen("-> &'a (impl Trait + 'a) { x }", "-> &'a impl Trait { x }", 1);
    assert_ne!(a, b);
    let f = |d: &[zustc::Diagnostic]| d.iter().map(|x| (x.line, x.col, x.msg.clone())).collect::<Vec<_>>();
    for keep in [false, true] {
        let mut s = Session::new(Options { jobs: 1, ..Options::default() });
        if keep {
            s.keep_for_edits();
        }
        for src in [a, b.as_str(), a, b.as_str()] {
            let d1 = s.check(src);
            let d2 = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
            assert_eq!(f(&d1), f(&d2), "keep {keep}\n{src}");
        }
        assert!(f(&s.check(&b)).iter().any(|d| d.0 == 5 && d.2.contains("cannot return value referencing local variable `n`")), "keep {keep}");
    }
}

#[test]
fn patterns_and_attributes_are_validated_before_configuration() {
    let check = |source: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(source);
    let cases = [
        ("#[cfg(any())]\nfn hidden((true) | false: bool) {}\nfn main() {}", 2, "function parameters require top-level or-patterns in parentheses"),
        ("fn main() {\n    let | true = true;\n}", 2, "`let` bindings require top-level or-patterns in parentheses"),
        ("fn main() {\n    match true { true |\n        if true => {}, _ => {} }\n}", 2, "a trailing `|` is not allowed in an or-pattern"),
        ("struct S;\nfn main() {\n    let S { #[cfg(any())] .. } = S;\n}", 3, "expected identifier, found `..`"),
        ("struct S { x: u8 }\nfn main() {\n    let _ = S { #[cfg(all())] ..S { x: 1 } };\n}", 3, "expected identifier, found `..`"),
        ("fn main() {\n    let _ = [#[cfg(any())] ..];\n}", 2, "attributes are not allowed on range expressions starting with `..`"),
        ("fn main() {\n    #[cfg(any())]\n}", 2, "expected statement after outer attribute"),
        ("#[cfg(any())]\nfn hidden<T>() where <T>::Item: Copy {}\nfn main() {}", 2, "generic parameters on `where` clauses are reserved for future use"),
    ];
    for (source, line, message) in cases {
        let diagnostics = check(source);
        assert_eq!(diagnostics.first().map(|d| (d.line, d.msg.as_str())), Some((line, message)), "{source}\n{diagnostics:?}");
    }

    let valid = "
        trait A { type Item; }
        fn projection<T: A>() where <T as A>::Item: Copy {}
        fn grouped((true | false): bool) {}
        struct S { x: u8 }
        fn main() {
            let (true | false) = true;
            for true | false in [true] {}
            match true { | true | false => {} }
            let S { #[cfg(any())] x, .. } = S { x: 1 };
            grouped(false);
        }
    ";
    let diagnostics = check(valid);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn rest_patterns_are_checked_in_their_enclosing_pattern() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (source, line, message) in [
        ("fn main() { let [a @ ..,\n b @ ..] = [1, 2]; }", 2, "once per slice pattern"),
        ("fn main() { let (..,\n ..) = (1, 2); }", 2, "once per tuple pattern"),
        ("struct Pair(i32, i32);\nfn main() { let Pair(..,\n ..) = Pair(1, 2); }", 3, "once per tuple struct pattern"),
        ("fn main() { let &.. = &0; }", 1, "`..` patterns are not allowed here"),
        ("fn main() { let (x @ ..,) = (0,); }", 1, "`..` patterns are not allowed here"),
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{source}\n{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{source}\n{diagnostics:?}");
    }
    let valid = "fn main() { let (..) = (0, 1); let [first, rest @ ..] = [0, 1]; let ((..), ..) = ((0, 1), 2); }";
    assert!(check(valid).is_empty(), "{valid}");
    assert!(check("#[cfg(any())] fn disabled() { let (.., ..) = (0, 1); } fn main() {}").is_empty());
}

#[test]
fn a_slice_as_ref_uses_the_expected_user_type() {
    let source = r#"
#[repr(transparent)]
struct Bytes([u8]);

impl AsRef<Bytes> for [u8] {
    fn as_ref(&self) -> &Bytes { unsafe { std::mem::transmute(self) } }
}

fn convert(slice: &[u8]) -> &Bytes { slice.as_ref() }

fn identity(slice: &[u8]) -> &[u8] { slice.as_ref() }

fn main() {}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn opaque_deref_targets_constrain_inference_and_report_mismatches() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = "use std::ops::Deref;\n";
    for item in [
        "fn f() -> impl Deref<Target = u16> { &1u32 }",
        "fn f() -> impl Deref<Target = u16> { Box::new(1u32) }",
        "trait Trait { fn f(&self) -> impl Deref<Target = u16> { &1u32 } }",
    ] {
        let src = format!("{prefix}{item}\nfn main() {{}}");
        let diagnostics = check(&src);
        assert_eq!(diagnostics.len(), 1, "{src}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 2, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains("Deref>::Target == u16") && diagnostics[0].msg.ends_with("(E0271)"), "{diagnostics:?}");
    }
    for item in [
        "fn f() -> impl Deref<Target = u16> { &1 }",
        "fn f() -> impl Deref<Target = u16> { Box::new(1) }",
        "trait Trait { fn f(&self) -> impl Deref<Target = u16> { &1 } }",
        "fn f<T>(value: T) -> impl Deref<Target = T> { Box::new(value) }",
    ] {
        let src = format!("{prefix}{item}\nfn main() {{}}");
        let diagnostics = check(&src);
        assert!(diagnostics.is_empty(), "{src}\n{diagnostics:?}");
    }
}

#[test]
fn generic_return_types_treat_unbound_projections_as_rigid() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for source in [
        "trait Family { type Value; }\nfn f<T: Family>(v: T::Value) -> u32 { v }\nfn main() {}",
        "trait Family { type Value; }\nfn f<T: Family>(v: Option<T>) -> Option<T::Value> { v }\nfn main() {}",
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 2, "{diagnostics:?}");
        assert!(diagnostics[0].msg.ends_with("(E0308)"), "{diagnostics:?}");
    }
    let good = "trait Family { type Value; }\nfn f<T: Family<Value = u32>>(v: T::Value) -> u32 { v }\nfn main() {}";
    assert!(check(good).is_empty(), "{good}");
}

#[test]
fn generic_calls_check_their_callable_bounds() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = "fn take(_: impl FnMut(i32) -> bool) {}\n";
    for bound in ["FnMut(u32) -> bool", "FnMut(i32, i32) -> bool", "FnMut(i32) -> u8", "FnOnce(i32) -> bool"] {
        let source = format!("{prefix}fn forward(f: impl {bound}) {{\n    take(f);\n}}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 3, "{diagnostics:?}");
        assert!(diagnostics[0].msg.ends_with("(E0277)"), "{diagnostics:?}");
    }
    for bound in ["FnMut(i32) -> bool", "Fn(i32) -> bool + Send"] {
        let source = format!("{prefix}fn forward(f: impl {bound}) {{ take(f); }}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

#[test]
fn suffixed_arguments_keep_their_types_in_trait_goals() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let declarations = "trait Convert<U> {}\nimpl Convert<u32> for i32 {}\nfn dispatch<T: Convert<U>, U>(_: T, _: U) {}\n";
    for argument in ["44u32", "44"] {
        let source = format!("{declarations}fn main() {{ dispatch(22i32, {argument}); }}");
        let diagnostics = check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
    for previous_call in ["", "dispatch(22i32, 44);"] {
        let source = format!("{declarations}fn main() {{ {previous_call}\n    dispatch(22i32, 44i32); }}");
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 5, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains("the trait bound `i32: Convert"), "{diagnostics:?}");
    }
}

#[test]
fn associated_call_types_unsuffixed_arithmetic_arguments() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = "trait Number: Sized { fn take(value: Self) -> Self { value } }\nimpl Number for u32 {}\nimpl Number for u64 {}\n";
    let source = format!("{prefix}fn main() {{ let _ = u32::take(32 - 23); let _ = <u64 as Number>::take((70 - 6) - 52); }}");
    let diagnostics = check(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let source = format!("{prefix}fn main() {{ let _ = u32::take(32i32 - 23); }}");
    let diagnostics = check(&source);
    assert!(diagnostics.iter().any(|error| error.msg.contains("expected `u32`, found `i32`")), "{diagnostics:?}");
}

#[test]
fn generic_slice_comparisons_need_an_element_bound() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = "fn compare<T>(a: &[T], b: &[T]) -> bool {\n    a == b\n}\nfn main() {}";
    let diagnostics = check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, 2, "{diagnostics:?}");
    assert!(diagnostics[0].msg.ends_with("(E0369)"), "{diagnostics:?}");
    let good = source.replace("<T>", "<T: PartialEq>");
    let diagnostics = check(&good);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn generic_calls_require_the_right_associated_type_equality() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = r#"
trait Properties {
    type X;
    type Y;
}
fn requires_y<T: Properties<Y = i32>>(_: &T) {}
"#;
    for bound in ["Properties<X = u32>", "Properties<Y = u32>"] {
        let source = format!("{prefix}fn caller<T: {bound}>(value: &T) {{ requires_y(value); }}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 7, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains("type mismatch resolving") && diagnostics[0].msg.ends_with("(E0271)"), "{diagnostics:?}");
    }
    let source = format!("{prefix}fn caller<T: Properties<X = u32, Y = i32>>(value: &T) {{ requires_y(value); }}\nfn main() {{}}");
    let diagnostics = check(&source);
    assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
}

#[test]
fn call_inference_uses_the_associated_types_declaring_trait() {
    let source = r#"
trait Other { type Item; }
trait Wanted<K = u8> { type Item; }
trait Inherited<K>: Wanted<K> {}
struct Value;
struct Unique;
impl Other for Value { type Item = bool; }
impl Wanted<u16> for Value { type Item = char; }
impl Wanted for Value { type Item = u32; }
impl Inherited<u16> for Value {}
impl Wanted<u16> for Unique { type Item = bool; }
fn defaulted<T: Wanted<Item = E>, E>(_: T) -> Option<E> { None }
fn inherited<T: Inherited<u16, Item = E>, E>(_: T) -> Option<E> { None }
fn inferred<T: Wanted<K, Item = E>, K, E>(_: T) -> Option<E> { None }
fn main() {
    let a = defaulted(Value);
    let b = inherited(Value);
    let c = inferred(Unique);
    let _: Option<u32> = a;
    let _: Option<char> = b;
    let _: Option<bool> = c;
}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn associated_bindings_use_the_declaring_supertrait() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let prefix = r#"
trait Parent<P = u8> { type Item; }
trait Left<T>: Parent<T> {}
trait Right: Parent {}
trait Both<T>: Left<T> + Right {}
struct Value;
impl Parent for Value { type Item = bool; }
impl Parent<u16> for Value { type Item = char; }
impl Left<u8> for Value {}
impl Right for Value {}
impl Both<u8> for Value {}
fn requires<T: Both<u8, Item = bool>>(_: T) {}
"#;
    let valid = format!("{prefix}fn main() {{ requires(Value); }}");
    assert!(check(&valid).is_empty(), "{valid}");
    let invalid = valid.replace("Item = bool>>", "Item = char>>");
    let through_where = invalid.replace("trait Left<T>: Parent<T>", "trait Left<T> where Self: Parent<T>");
    for source in [invalid, through_where] {
        let errors = check(&source);
        assert!(errors.iter().any(|d| d.msg.contains("<Value as Parent<u8>>::Item") && d.msg.contains("E0271")), "{source}\n{errors:?}");
    }
    let via_impl = valid.replace("fn requires<T: Both<u8, Item = bool>>(_: T) {}", "trait Accepted {}\nimpl<T: Both<u8, Item = bool>> Accepted for T {}\nfn requires<T: Accepted>(_: T) {}");
    assert!(check(&via_impl).is_empty(), "{via_impl}");
    let invalid_impl = via_impl.replace("Item = bool>>", "Item = char>>");
    let diagnostics = check(&invalid_impl);
    assert!(diagnostics.iter().any(|d| d.msg.contains("Accepted") && d.msg.contains("E0277")), "{diagnostics:?}");

    let own = r#"
trait Parent { type Item; }
trait Child: Parent { type Item; }
struct Value;
impl Parent for Value { type Item = u8; }
impl Child for Value { type Item = u16; }
fn requires<T: Child<Item = u16>>(_: T) {}
fn main() { requires(Value); }
"#;
    assert!(check(own).is_empty(), "{own}");
}

#[test]
fn caller_bounds_normalize_an_impls_associated_type() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let source = r#"
trait Source<K> { type Item; }
trait Child<K>: Source<K> {}
trait Output { type Value; }
struct Adapter<I>(I);
impl<I, T> Output for Adapter<I> where I: Source<u8, Item = Option<T>> {
    type Value = T;
}
fn need<R, A: Output<Value = R>>(_: &A) {}
fn check<T, I: Source<u16, Item = Option<bool>> + Source<u8, Item = Option<T>>>(i: I) {
    let value = Adapter(i);
    need::<T, _>(&value);
    need::<Option<T>, _>(&value);
}
fn main() {}
"#;
    for source in [source.to_owned(), source.replace(" + Source<u8", " + Child<u8")] {
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 13, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains("as Output>::Value") && diagnostics[0].msg.ends_with("(E0271)"), "{diagnostics:?}");
        let good = source.replace("    need::<Option<T>, _>(&value);", "");
        let diagnostics = check(&good);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

#[test]
fn generic_calls_compare_inherited_associated_equalities() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let invalid = [
        ("trait Family { type Output; }\ntrait Child: Family {}", "Family<Output = bool>", "Child<Output = char>"),
        ("trait Family { type Output; }\ntrait Child: Family {}", "Child<Output = bool>", "Child + Family<Output = char>"),
        ("trait Family<A> { type Output; }\ntrait Child<A> where Self: Family<A, Output = A> {}", "Family<char, Output = bool>", "Child<char>"),
    ];
    for (traits, required, given) in invalid {
        let source = format!("{traits}\nfn require<T: {required}>(_: &T) {{}}\nfn caller<T: {given}>(t: &T) {{ require(t); }}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 4, "{diagnostics:?}");
        assert!(diagnostics[0].msg.contains("as Family") && diagnostics[0].msg.ends_with("(E0271)"), "{diagnostics:?}");
        let source = source.replace("Output = bool", "Output = char");
        let diagnostics = check(&source);
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
    for source in [r#"
trait Family<A = u8> { type Output; }
trait Child: Family {}
fn require<T: Family<u16, Output = bool>>(_: &T) {}
fn caller<T: Child<Output = char> + Family<u16, Output = bool>>(t: &T) { require(t); }
fn main() {}
"#, r#"
trait Family<A> { type Output; }
trait Child<A> where Self: Family<A, Output = A> {}
fn require<T: Family<char, Output = char>>(_: &T) {}
fn caller<T: Child<char> + Family<char>>(t: &T) { require(t); }
fn main() {}
"#] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

#[test]
fn const_arguments_keep_their_types_before_instantiation() {
    let check = |source| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (source, line, message) in [
        ("struct S<const N: u8>([u8;\n    N]);\nfn main() {}", 2, "the constant `N` is not of type `usize`"),
        ("trait Object<'a, const N: usize> {}\nfn f<const B: bool>(_: &dyn Object<'static, B>) {}\nfn main() {}", 2, "the constant `B` is not of type `usize`"),
        ("fn f<const N: u8>() {}\nfn g<T>() {\n    f::<{ true }>();\n}\nfn main() {}", 3, "expected `u8`, found `bool`"),
        ("struct S<T, const N: u8>(T);\nfn f<const N: usize>(_: S<(), N>) {}\nfn main() {}", 2, "the constant `N` is not of type `u8`"),
        ("trait Switch<const B: bool> {}\nimpl Switch<{}> for () {}\nfn main() {}", 2, "expected `bool`, found `()`"),
        ("trait Switch<const B: bool> {}\nimpl Switch<{()}> for () {}\nfn main() {}", 2, "expected `bool`, found `()`"),
    ] {
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, line, "{source}\n{diagnostics:?}");
        assert!(diagnostics[0].msg.contains(message), "{source}\n{diagnostics:?}");
    }
    let source = "type Size = usize;\nstruct S<const N: Size>([u8; N]);\ntrait Switch<const B: bool> {}\nimpl Switch<{true}> for () {}\nfn f<const B: bool>(_: &dyn Switch<B>) {}\nfn g<const N: u8>() {}\nfn h<T>() { g::<{ 1u8 }>(); }\nfn main() {}";
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
}

#[test]
fn type_parameter_method_skips_blanket_impl_whose_bounds_it_lacks() {
    // (object's `impl<T: Read + Seek> ReadCacheOps for T` with a `read(&mut self, &mut [u8])` beside its
    // `R: ReadRef` bodies: `data.read::<u8>(&mut offset)` is ReadRef's, and fixes the literal as u64)
    let source = r#"
use std::io::{Read, Seek, SeekFrom};
pub trait ReadCacheOps {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, ()>;
    fn len(&mut self) -> Result<u64, ()>;
}
impl<T: Read + Seek> ReadCacheOps for T {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, ()> { Read::read(self, buf).map_err(|_| ()) }
    fn len(&mut self) -> Result<u64, ()> { self.seek(SeekFrom::End(0)).map_err(|_| ()) }
}
pub trait ReadRef<'a>: Copy {
    fn bytes(self, offset: &mut u64, n: u64) -> Result<&'a [u8], ()>;
    fn read<T: Copy>(self, offset: &mut u64) -> Result<&'a T, ()> {
        let b = self.bytes(offset, 1)?;
        Ok(unsafe { &*(b.as_ptr() as *const T) })
    }
}
pub fn header<'d, R: ReadRef<'d>>(data: R) -> u64 {
    let mut offset = 0;
    let _ = data.read::<u8>(&mut offset);
    offset
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn const_parameters_cannot_appear_in_patterns() {
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (body, message) in [
        ("let (x, N) = (1, 2);", "constant parameters cannot be referenced in patterns (E0158)"),
        ("let N @ _ = 1;", "let bindings cannot shadow const parameters (E0530)"),
        ("match 1 { N @ _ => () }", "match bindings cannot shadow const parameters (E0530)"),
        ("match 1 { 0..=N => (), _ => () }", "constant parameters cannot be referenced in patterns (E0158)"),
    ] {
        let source = format!("mod m {{\nfn f<T, const N: i32>(_: T) {{\n{body}\n}}\n}}\nfn main() {{}}");
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{source}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 3, "{diagnostics:?}");
        assert!(diagnostics[0].msg.ends_with(message), "{diagnostics:?}");
    }
    assert!(check("fn f<const N: i32>() { let n = N; match n { 0..=2 => (), _ => () } }\nfn main() { f::<1>(); }").is_empty());
    assert!(check("mod m { pub const N: i32 = 1; }\nfn f<const N: i32>() { use crate::m::N; let N = 1 else { return }; }\nfn main() { f::<2>(); }").is_empty());
}

/// itertools 0.15's `impl Clone for MergeBy<I, J, F> where PutBack<Fuse<I>>: Clone` (and Diff's, `where PutBack<I>:
/// Clone`) checked with placeholders: `self.left.clone()` is the where clause's `<PutBack<..> as Clone>::clone(&..)`,
/// which is not lowered back as the method call it came from (a cycle that overflowed the stack)
#[test]
fn where_clause_clone_of_a_structured_type_ends() {
    let source = r#"
use std::iter::Fuse;
macro_rules! clone_fields {
    ($($field:ident),*) => {
        fn clone(&self) -> Self {
            Self { $($field: self.$field.clone(),)* }
        }
    };
}
macro_rules! clone_variants {
    () => {
        fn clone(&self) -> Self {
            match self {
                Self::FirstMismatch(idx, i, j) => Self::FirstMismatch(*idx, i.clone(), j.clone()),
                Self::Shorter(idx, i) => Self::Shorter(*idx, i.clone()),
            }
        }
    };
}
#[derive(Clone, Debug)]
pub struct PutBack<I> where I: Iterator { top: Option<I::Item>, iter: I }
pub struct MergeBy<I: Iterator, J: Iterator, F> { left: PutBack<Fuse<I>>, right: PutBack<Fuse<J>>, cmp_fn: F }
impl<I, J, F> Clone for MergeBy<I, J, F>
where I: Iterator, J: Iterator, PutBack<Fuse<I>>: Clone, PutBack<Fuse<J>>: Clone, F: Clone
{
    clone_fields!(left, right, cmp_fn);
}
pub enum Diff<I: Iterator, J: Iterator> { FirstMismatch(usize, PutBack<I>, PutBack<J>), Shorter(usize, PutBack<I>) }
impl<I, J> Clone for Diff<I, J> where I: Iterator, J: Iterator, PutBack<I>: Clone, PutBack<J>: Clone {
    clone_variants!();
}
fn main() {}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // (the bodies are checked: an error in one is reported)
    let broken = source.replace("Self { $($field", "let _z: u8 = \"x\"; Self { $($field");
    let diagnostics = check(&broken);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("mismatched types"), "{diagnostics:?}");
}

#[test]
fn generic_record_alias_requires_consistent_arguments() {
    let declarations = r#"
struct Pair<T, U> { left: T, right: U }
type Same<T> = Pair<T, T>;
type Left<T> = Pair<u8, T>;
type Default<T, U = T> = Pair<U, T>;
"#;
    for body in [
        "let _: Pair<u8, u16> = Same { left: 1u8, right: 2u16 };",
        "let _: Pair<u16, u8> = Left { left: 1u16, right: 2u8 };",
        "let _ = Default::<Option<_>> { left: Some(1u8), right: Some(2u16) };",
    ] {
        let source = format!("{declarations} fn main() {{ {body} }}");
        let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(&source);
        assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types")), "{body}: {diagnostics:?}");
    }
}

/// A struct pattern through an alias to another instance of the struct is a mismatch, as rustc says (the literal and
/// pattern through an alias to an instance: tests/acg/alias_instance_struct_literal.rs)
#[test]
fn alias_instance_pattern_of_another_instance() {
    let source = r#"
pub struct Vector3<T> { pub v: [T; 3] }
pub type Vector3f = Vector3<f32>;
pub type Vector3u = Vector3<u16>;
fn main() {
    let d = Vector3f { v: [4.0, 5.0, 6.0] };
    let Vector3u { v } = d;
    let _ = v;
}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, 7, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("expected `Vector3<f32>`, found `Vector3<u16>`"), "{diagnostics:?}");
    let diagnostics = check(&source.replace("let Vector3u { v }", "let Vector3f { v }"));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // (a literal of the alias with a field of the other type)
    let diagnostics = check(&source.replace("Vector3f { v: [4.0, 5.0, 6.0] }", "Vector3f { v: [4u8, 5, 6] }"));
    assert!(diagnostics.iter().any(|d| d.line == 6 && d.msg.contains("mismatched types")), "{diagnostics:?}");
}

/// A result that no impl of the trait for the receiver gives is still an error after the impl is left to a later use
/// (tests/acg/trait_result_overload_later_use.rs)
#[test]
fn trait_result_overload_without_an_impl_for_the_use() {
    let source = r#"
pub trait AsPrimitive<T: 'static + Copy>: 'static + Copy { fn as_(self) -> T; }
impl AsPrimitive<u8> for u32 { fn as_(self) -> u8 { self as u8 } }
impl AsPrimitive<f32> for u32 { fn as_(self) -> f32 { self as f32 } }
fn main() {
    let f = 9u32.as_();
    let g: f32 = f;
    let _ = g;
}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let diagnostics = check(&source.replace("let g: f32", "let g: char"));
    assert!(!diagnostics.is_empty(), "{diagnostics:?}");
}

/// A bound's binding is checked against the impl of the bound's trait arguments: `T: Mul<T, Output = u8>` with T = u32
/// is u32's own Mul, whose Output is u32 (not std's `Mul<Duration> for u32` beside it, nor a pass); the op-assign
/// impl through a bound with the right side checks clean (tests/acg/op_assign_bound_rhs.rs)
#[test]
fn bound_binding_by_trait_arguments() {
    let source = r#"
use std::ops::{Mul, MulAssign};
fn sq<T: Copy + Mul<T, Output = u8>>(a: T) -> u8 { a * a }
pub struct W<T> { pub v: T }
impl<T> MulAssign<u8> for W<T> where T: MulAssign<u8> {
    fn mul_assign(&mut self, rhs: u8) { self.v *= rhs; }
}
fn main() {
    let _ = sq(3u32);
    let mut w = W { v: 2u8 };
    w *= 3u8;
}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("type mismatch resolving `<u32 as Mul>::Output == u8`: it is `u32`"), "{diagnostics:?}");
    let diagnostics = check(&source.replace("let _ = sq(3u32);", ""));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// An integer's own shift by another integer gives the shifted integer: `T: Shl<u8, Output = u8>` with `u32` is E0271
/// even beside a program's `impl Shl<Scale> for u32`, and `Output = u32` holds; `sin_cos` takes no generic arguments
/// and `round_ties_even` no arguments
#[test]
fn shift_output_and_float_method_arity() {
    let source = r#"
use std::ops::Shl;
struct Scale;
impl Shl<Scale> for u32 {
    type Output = u32;
    fn shl(self, _: Scale) -> u32 { self }
}
fn need<T: Shl<u8, Output = u8>>(_: T) {}
fn main() { need(1u32); }
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("E0271"), "{diagnostics:?}");
    let diagnostics = check(&source.replace("Output = u8>", "Output = u32>"));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let diagnostics = check("fn main() { let _ = 0f32.sin_cos::<u8>(); }");
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0107")), "{diagnostics:?}");
    let diagnostics = check("fn main() { let _ = 2.5f64.round_ties_even(1); }");
    assert!(diagnostics.iter().any(|d| d.msg.contains("E0061")), "{diagnostics:?}");
    let diagnostics = check("fn main() { let _ = 0f32.sin_cos(); let _ = 2.5f64.round_ties_even(); }");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// A struct literal through an alias to an instance whose arguments do not meet the struct's bounds is E0277 at the
/// path, as rustc says (structs/struct-path-alias-bounds.rs)
#[test]
fn alias_instance_literal_checks_the_struct_bounds() {
    let source = r#"
struct S<T: Clone> { a: T }
struct NoClone;
type A = S<NoClone>;
fn main() {
    let s = A { a: NoClone };
}
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, 6, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("the trait bound `NoClone: Clone` is not satisfied"), "{diagnostics:?}");
    let diagnostics = check(&source.replace("struct NoClone;", "#[derive(Clone)]\nstruct NoClone;"));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// A str method's pattern that is a reference to a type parameter bounded by a function of a char (rayon's
/// `impl<FN: Sync + Send + Fn(char) -> bool> Pattern for FN`, its `chars.matches(self)`), in a generic body no call
/// instantiates
#[test]
fn str_pattern_of_fn_bounded_parameter() {
    let source = r#"
pub trait Pattern { fn count(&self, s: &str) -> usize; fn first(&self, s: &str) -> Option<usize>; }
impl<FN: Sync + Send + Fn(char) -> bool> Pattern for FN {
    fn count(&self, s: &str) -> usize { s.matches(self).count() + s.split_inclusive(self).count() + s.match_indices(self).count() }
    fn first(&self, s: &str) -> Option<usize> { s.find(self) }
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// A type with a default parameter written bare where its instance is expected: `St::DEFAULT` of `struct St<S =
/// String>` in `impl<S> Default for St<S>` is `St<S>`'s, inferred as rustc does, not `St<String>`'s (taffy's Style)
#[test]
fn associated_alias_owner_constraints() {
    let definitions = r#"
struct Pair<A, B>(A, B);
impl<A: Default, B: Default> Pair<A, B> {
    fn empty() -> Self { Self(A::default(), B::default()) }
}
impl Pair<u32, u8> { fn specific() -> Self { Self(1, 2) } }
impl Pair<u32, u16> { fn specific() -> Self { Self(3, 4) } }
type Same<T = u8> = Pair<T, T>;
type Fixed<T = u8> = Pair<u32, T>;
"#;
    for (body, message) in [
        ("let _: Pair<u8, u16> = Same::empty();", "mismatched types"),
        ("let _: Pair<u8, u16> = Same::<_>::empty();", "mismatched types"),
        ("let _: Pair<u32, u16> = <Fixed>::empty();", "mismatched types"),
        ("let _: Pair<u32, u16> = Fixed::specific();", "multiple applicable items"),
        ("let _ = Fixed::empty();", "cannot infer"),
    ] {
        let source = format!("{definitions} fn main() {{ {body} }}");
        let errors = Session::new(Options { jobs: 1, ..Options::default() }).check(&source);
        assert!(errors.iter().any(|error| error.msg.contains(message)), "{body}: {errors:?}");
    }
}

#[test]
fn bare_defaulted_type_in_generic_const_use() {
    let source = r#"
pub trait Cs: AsRef<str> + Clone + Default + 'static {}
impl<T> Cs for T where T: AsRef<str> + Clone + Default + 'static {}
pub struct St<S: Cs = String> { dummy: std::marker::PhantomData<S>, w: f32 }
impl<S: Cs> St<S> { pub const DEFAULT: St<S> = St { dummy: std::marker::PhantomData, w: 1.5 }; }
impl<S: Cs> Default for St<S> { fn default() -> Self { St::DEFAULT } }
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn edition_2018_closure_copies_a_field_of_a_whole_capture() {
    // Before edition 2021 `record` is captured whole; a closure whose result only copies its fields does not hold the
    // borrow of `record` (ttf-parser's svg.rs). A result that borrows a field still does (E0373, as rustc).
    let source = r#"
#[derive(Clone, Copy, Debug)] struct G(u16);
#[derive(Clone, Copy)] struct R { off: usize, id: G }
#[derive(Debug)] struct Doc<'a> { data: &'a [u8], id: G }
fn get<'a>(data: &'a [u8], i: u8) -> Option<Doc<'a>> {
    let record = R { off: i as usize, id: G(7) };
    data.get(record.off..).map(|data| Doc { data, id: record.id })
}
fn field<'a>(data: &'a [u8]) -> Option<&'a usize> {
    let record = R { off: 0, id: G(7) };
    data.get(0).map(|_| BODY)
}
fn main() { let _ = (get(&[1], 0), field(&[1])); }
"#;
    let check = |body| Session::new(Options { edition: 2018, jobs: 1, ..Options::default() }).check(&source.replace("BODY", body));
    let accepted = check("&0");
    assert!(accepted.is_empty(), "{accepted:?}");
    let rejected = check("&record.off");
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    assert!(rejected[0].msg.contains("E0373") && rejected[0].line == 11, "{rejected:?}");
}


#[test]
fn a_field_receiver_moves_the_whole_capture_in_edition_2018() {
    let source = r#"
struct Pair { first: String, second: String }
fn main() {
    let pair = Pair { first: "abc".into(), second: "d".into() };
    let consume = || pair.first.into_bytes().len();
    println!("{}", consume());
    println!("{}", pair.second);
}
"#;
    for edition in [2018, 2021, 2024] {
        let diagnostics = Session::new(Options { edition, jobs: 1, no_cache: true, ..Options::default() }).check(source);
        if edition == 2018 {
            assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
            assert!(diagnostics[0].msg.contains("use of moved value: `pair.second`"), "{diagnostics:?}");
        } else {
            assert!(diagnostics.is_empty(), "edition {edition}: {diagnostics:?}");
        }
    }
}

#[test]
fn borrowed_key_lookups_of_an_uncalled_generic_fn_are_not_reported() {
    // (serde_json's `Map::contains_key<Q>(&self, key: &Q) where String: Borrow<Q>, Q: Ord` of a `BTreeMap<String, _>`,
    // which nothing calls: its placeholder instance gives `&Q` to the prelude's `contains_key(&K)`. A gap of zustc's
    // model, not the program's error: the mismatch names the parameter, `&K`, which the placeholder check passes
    // over, not `&String`, which it would report. A program's `impl Ord` puts Ord's declaration in the table, so the
    // fn is made with placeholders)
    let source = "use std::borrow::Borrow;\nuse std::cmp::Ordering;\nuse std::collections::BTreeMap;\npub struct Map { map: BTreeMap<String, i32> }\nimpl Map {\n    pub fn contains_key<Q>(&self, key: &Q) -> bool\n    where\n        String: Borrow<Q>,\n        Q: ?Sized + Ord,\n    {\n        self.map.contains_key(key)\n    }\n}\nstruct Key(u8);\nimpl PartialEq for Key { fn eq(&self, o: &Key) -> bool { self.0 == o.0 } }\nimpl Eq for Key {}\nimpl PartialOrd for Key { fn partial_cmp(&self, o: &Key) -> Option<Ordering> { Some(self.cmp(o)) } }\nimpl Ord for Key { fn cmp(&self, o: &Key) -> Ordering { self.0.cmp(&o.0) } }\nfn main() {\n    let mut m = Map { map: BTreeMap::new() };\n    m.map.insert(String::new(), 1);\n    assert!(m.map.contains_key(&String::new()) && Key(1) < Key(2));\n}\n";
    let diagnostics = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_supertrait_method_of_an_associated_type_bound_is_found_beside_another_traits_blanket_impl() {
    // (chrono's `self.offset.fmt(f)` of `Tz::Offset: Offset` with `trait Offset: fmt::Debug`, while serde's
    // `impl<T: Visitor> Expected for T` has a `fmt` too: rustc takes Debug's, through the bound's supertrait. Not
    // "the method `fmt` exists for `<Tz as TimeZone>::Offset`, but its trait bounds were not satisfied")
    let source = "use std::fmt;\npub trait Visitor {\n    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result;\n}\npub trait Expected {\n    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result;\n}\nimpl<T: Visitor> Expected for T {\n    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {\n        self.expecting(f)\n    }\n}\npub trait Offset: Sized + Clone + fmt::Debug {\n    fn fix(&self) -> i32;\n}\npub trait TimeZone: Sized + Clone {\n    type Offset: Offset;\n}\npub struct Date<Tz: TimeZone> {\n    offset: Tz::Offset,\n}\nimpl<Tz: TimeZone> fmt::Debug for Date<Tz> {\n    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {\n        self.offset.fmt(f)\n    }\n}\nfn main() {}\n";
    let diagnostics = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_supertrait_method_uses_the_bound_instead_of_a_compatibility_blanket_impl() {
    let source = r#"
pub mod first {
    pub trait Probe { fn state(&self) -> bool; }
    pub trait Change { fn change(&mut self); }
    pub mod toggleable {
        use super::{Change, Probe};
        pub trait Default: Probe {}
        impl<P: Default> Change for P {
            fn change(&mut self) { if self.state() {} }
        }
    }
}
pub mod second {
    pub trait Probe { fn state(&self) -> Result<bool, ()>; }
    pub trait Change { fn change(&mut self); }
    pub mod toggleable {
        use super::{Change, Probe};
        pub trait Default: Probe {}
        impl<P: Default> Change for P {
            fn change(&mut self) { if self.state().unwrap() {} }
        }
    }
}

mod compat {
    use super::{first, second};
    impl<T: first::Probe> second::Probe for T {
        fn state(&self) -> Result<bool, ()> { Ok(self.state()) }
    }
    impl<T: first::toggleable::Default> second::toggleable::Default for T {}
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn optimized_check_solves_associated_bounds_of_placeholder_methods() {
    let source = r#"
use std::marker::PhantomData;
trait Producer { type Item; }
struct Marker<T>(PhantomData<T>);
trait Other { type Item; }
impl<T> Other for Marker<T> { type Item = u16; }
impl<T> Producer for Marker<T> { type Item = T; }
trait Callback<T> {
    type Output;
    fn callback<P: Producer<Item = T>>(self, producer: P) -> Self::Output;
}
struct Empty<T>(PhantomData<T>);
impl<T> Empty<T> {
    fn with_producer<C: Callback<T>>(self, c: C) -> C::Output {
        c.callback(Marker(PhantomData))
    }
}
fn drive<C: Callback<u8>>(c: C) -> C::Output {
    Empty::<u8>(PhantomData).with_producer(c)
}
fn main() {}
"#;
    let mut session = Session::new(Options { opt: true, jobs: 1, no_cache: true, ..Options::default() });
    let diagnostics = session.check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let wrong_item = source.replace("c.callback(Marker(PhantomData))", "c.callback(Marker::<u16>(PhantomData))");
    let diagnostics = session.check(&wrong_item);
    assert!(diagnostics.iter().any(|d| d.msg.contains("(E0271)")), "{diagnostics:?}");
}

#[test]
fn dynamic_method_result_can_still_borrow_its_owner() {
    let source = include_str!("acg/dyn_method_owned_result.rs")
        .replace("-> Option<Box<dyn Item>>", "-> Option<Box<dyn Item + '_>>");
    let diagnostics = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() }).check(&source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("`owner`") && d.msg.contains("E0515")), "{diagnostics:?}");
}

#[test]
fn qualified_numeric_bytes_require_the_written_scalar_type() {
    let source = r#"
fn narrowed(n: u64) { let _ = u32::to_be_bytes(n); }
fn borrowed(n: &u32) { let _ = u32::to_ne_bytes(n); }
fn wrong_float() { let _ = f32::to_le_bytes(1.0f64); }
fn main() {}
"#;
    let diagnostics = Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for (expected, actual) in [("u32", "u64"), ("u32", "&u32"), ("f32", "f64")] {
        let mismatch = format!("expected `{expected}`, found `{actual}`");
        assert!(diagnostics.iter().any(|d| d.msg.contains(&mismatch)), "{diagnostics:?}");
    }
}

#[test]
fn filter_map_next_keeps_capture_loans_in_items() {
    let source = r#"
trait Algorithm {}
struct Sample;
impl Algorithm for Sample {}

fn invalid(input: &[u8]) -> Option<&dyn Algorithm> {
    let captured = Sample;
    input.iter()
        .filter_map(|data| if *data > 0 { Some(&captured as &dyn Algorithm) } else { None })
        .next()
}

fn main() {}
"#;
    let diagnostics = Session::new(Options::default()).check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].msg.contains("`captured`") && diagnostics[0].msg.contains("E0373"), "{diagnostics:?}");
}

#[test]
fn generic_try_into_requires_the_try_from_impls_bounds() {
    let src = include_str!("acg/generic_try_into_from_try_from.rs");
    for bad in [
        src.replace("let bytes: &[u8] = &[7u8];", "let bytes: &[u16] = &[7u16];"),
        src.replace("B: TryInto<Decoded>", "B: TryInto<Decoded, Error = ()>"),
    ] {
        let mut session = Session::new(Options { jobs: 1, ..Options::default() });
        let diagnostics = session.check(&bad);
        assert!(diagnostics.iter().any(|d| d.msg.contains("TryInto<Decoded") && d.msg.contains("not satisfied")), "{diagnostics:?}");
    }
}

#[test]
fn generic_trait_object_bindings_infer_a_pinned_future() {
    let source = r#"
use std::future::Future;
use std::task::{Context, Poll};
struct Immediate(u32);
impl Future for Immediate {
    type Output = Result<u32, BoxError>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> { Poll::Ready(Ok(self.0)) }
}
use std::pin::Pin;
type BoxError = Box<dyn std::error::Error + Send + Sync>;
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
trait Service<Request> {
    type Response;
    type Error;
    type Future: Future<Output = Result<Self::Response, Self::Error>>;
    fn call(&mut self, request: Request) -> Self::Future;
}
trait CloneService<Request>: Service<Request> {}
impl<S, Request> CloneService<Request> for S where S: Service<Request> {}
struct Handler;
impl Service<u32> for Handler {
    type Response = u32;
    type Error = BoxError;
    type Future = Immediate;
    fn call(&mut self, request: u32) -> Self::Future { Immediate(request + 1) }
}
struct Mapped<S, F>(S, F);
impl<S, F, Output, Request, Error> Service<Request> for Mapped<S, F>
where
    S: Service<Request>,
    F: FnMut(S::Future) -> Output,
    Output: Future<Output = Result<S::Response, Error>>,
    Error: From<S::Error>,
{
    type Response = S::Response;
    type Error = Error;
    type Future = Output;
    fn call(&mut self, request: Request) -> Output { (self.1)(self.0.call(request)) }
}
trait ServiceExt<Request>: Service<Request> {
    fn map_future<F, Output, Error>(self, f: F) -> Mapped<Self, F>
    where Self: Sized,
        F: FnMut(Self::Future) -> Output,
        Error: From<Self::Error>,
        Output: Future<Output = Result<Self::Response, Error>>
    { Mapped(self, f) }
}
impl<S, Request> ServiceExt<Request> for S where S: Service<Request> {}
struct Erased<Request, Response, Error>(
    Box<dyn CloneService<Request, Response = Response, Error = Error, Future = BoxFuture<'static, Result<Response, Error>>>>,
);
fn erase<S, Request, Response, Error>(service: S) -> Erased<Request, Response, Error>
where
    S: Service<Request, Response = Response, Error = Error> + 'static,
    S::Future: Send + 'static,
{
    let mapped = service.map_future(|job| Box::pin(job) as _);
    Erased(Box::new(mapped))
}
fn main() { let _ = erase(Handler).0.call(41); }
"#;
    let check = |source: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(source);
    for owner in ["Service", "CloneService"] {
        let source = source.replace("Box<dyn CloneService<", &format!("Box<dyn {owner}<"));
        let diagnostics = check(&source);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    let competing = "impl Service<u16> for Handler {
    type Response = u32;
    type Error = BoxError;
    type Future = Immediate;
    fn call(&mut self, request: u16) -> Self::Future { Immediate(u32::from(request)) }
}
";
    let ambiguous = source.replace("struct Mapped", &format!("{competing}struct Mapped"));
    let (declarations, _) = ambiguous.split_once("fn main()").unwrap();
    let ambiguous = format!("{declarations}
fn main() {{
    let mapped = Handler.map_future(|job| Box::pin(job) as _);
    let _: Erased<u32, u32, BoxError> = Erased(Box::new(mapped));
}}
");
    let diagnostics = check(&ambiguous);
    assert!(diagnostics.iter().any(|d| d.msg.contains("cannot infer type parameter `Request`")), "{diagnostics:?}");
}

#[test]
fn dyn_future_rejects_incompatible_delegated_output() {
    let src = include_str!("acg/pinned_delegated_future_output.rs").replacen(
        "-> Pin<Box<dyn Future<Output = u64> + Send>>",
        "-> Pin<Box<dyn Future<Output = u8> + Send>>",
        1,
    );
    let mut session = Session::new(Options { jobs: 1, edition: 2024, ..Options::default() });
    let diagnostics = session.check(&src);
    assert!(diagnostics.iter().any(|d| d.msg.contains("as Future>::Output == u8") && d.msg.contains("it is `u64` (E0271)")), "{diagnostics:?}");
}

#[test]
fn boxed_associated_function_requires_the_named_trait() {
    let src = r#"
struct Pattern;
struct Other;
trait Parse { fn parse() -> Self; }
impl Parse for Pattern { fn parse() -> Self { Self } }
impl<T: Parse> Parse for Box<T> { fn parse() -> Self { Box::new(T::parse()) } }
trait ParseQuote { fn parse() -> Self; }
impl ParseQuote for Box<Other> { fn parse() -> Self { Box::new(Other) } }
fn main() {
    let parse = <Box<Pattern> as ParseQuote>::parse;
    let _ = parse();
}
"#;
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let diagnostics = session.check(src);
    assert!(diagnostics.iter().any(|d| d.msg.contains("ParseQuote")), "{diagnostics:?}");
}

#[test]
fn if_branch_cannot_coerce_a_capturing_closure_to_a_function_pointer() {
    let source = r#"
fn call(first: bool, add: u8) -> u8 {
    let function = if first { |value: u8| value } else { |value: u8| value + add };
    function(1)
}
fn main() {}
"#;
    let diagnostics = Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("mismatched types")), "{diagnostics:?}");
}

#[test]
fn pin_comparison_and_hash_bounds_follow_the_deref_target() {
    let source = r#"
use std::{hash::Hash, ops::Deref, pin::Pin};
struct Pointer(u8);
impl Deref for Pointer {
    type Target = u8;
    fn deref(&self) -> &u8 { &self.0 }
}
#[derive(Hash, PartialEq, Eq, PartialOrd, Ord)]
struct Wrapper(Pin<Pointer>);

fn requires<T: Hash + Ord>() {}
fn main() { requires::<Pin<Pointer>>(); }
"#;
    let check = |source: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let without_hash = source
        .replace("struct Pointer(u8);", "struct NoHash; struct Pointer(NoHash);")
        .replace("Target = u8", "Target = NoHash")
        .replace("-> &u8", "-> &NoHash");
    let diagnostics = check(&without_hash);
    assert!(diagnostics.iter().any(|d| d.msg.contains("NoHash") && d.msg.contains("Hash")), "{diagnostics:?}");
}

#[test]
fn derives_keep_user_type_names_in_diagnostics() {
    let source = r#"
struct IoError;
#[derive(Debug)]
struct Wrapper(IoError);
fn main() {}
"#;
    let diagnostics = Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("`IoError`") && d.msg.contains("Debug")), "{diagnostics:?}");
    assert!(!diagnostics.iter().any(|d| d.msg.contains("std::io::Error")), "{diagnostics:?}");
}

#[test]
fn standard_collections_check_nested_function_pointer_hash_bounds() {
    for source in [
        r#"
use std::hash::Hash;
fn require_hash<T: Hash>() {}
fn main() { require_hash::<Option<Vec<fn()>>>(); }
"#,
        r#"
use std::hash::Hash;
struct LinkedList;
fn require_hash<T: Hash>() {}
fn main() { require_hash::<std::collections::LinkedList<fn()>>(); }
"#,
    ] {
        let diagnostics = Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(source);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

#[test]
fn standard_wrappers_default_empty_arrays_without_default_elements() {
    let source = r#"
use std::num::{Saturating, Wrapping};
struct NoDefault;
#[derive(Default)]
struct Wrappers(Wrapping<[NoDefault; 0]>, Saturating<[NoDefault; 0]>);
fn require_default<T: Default>() {}
fn main() {
    require_default::<Wrapping<[NoDefault; 0]>>();
    require_default::<Saturating<[NoDefault; 0]>>();
}
"#;
    let check = |source: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(source);
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let nonempty = source.replace("[NoDefault; 0]", "[NoDefault; 1]");
    let diagnostics = check(&nonempty);
    assert!(diagnostics.iter().any(|d| d.msg.contains("NoDefault") && d.msg.contains("Default")), "{diagnostics:?}");
}

#[test]
fn adapter_errors_name_the_prelude_instead_of_a_nonexistent_source_line() {
    let source = "fn main() { let _: Vec<_> = std::iter::from_fn(|| Some(1)).rev().collect(); }";
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.iter().any(|d| d.line == 1 && d.msg.contains("<zustc prelude>") && d.msg.contains("next_back")), "{diagnostics:?}");
}

#[test]
fn scoped_threads_keep_borrows_until_scope_exit() {
    for (body, message) in [
        ("let mut v = vec![1]; std::thread::scope(|s| { s.spawn(|| v.push(2)); s.spawn(|| v.push(3)); });", "cannot borrow"),
        ("std::thread::scope(|s| { let a = String::from(\"a\"); s.spawn(|| a.len()); });", "does not live long enough"),
        ("let h = std::thread::scope(|s| s.spawn(|| 1)); h.join().unwrap();", "lifetime may not live long enough"),
        ("let a = std::rc::Rc::new(1u32); std::thread::scope(|s| { s.spawn(move || *a); });", "Send"),
    ] {
        let src = format!("fn main() {{ {body} }}");
        let diagnostics = Session::new(Options::default()).check(&src);
        assert!(diagnostics.iter().any(|d| d.msg.contains(message)), "{src}: {diagnostics:?}");
    }
}

#[test]
fn allocation_lint_uses_its_own_scope_and_method_mutability() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    let source = r#"
struct S(i32);
impl S {
    fn get(&self) -> i32 { self.0 }
    fn change(&mut self) -> i32 { self.0 }
}
#[deny(unused)]
#[allow(unused_variables)]
fn main() { let _ = Box::new(S(1)).change(); }
"#;
    for (method, borrow) in [("change", "&mut"), ("get", "&")] {
        let src = source.replace(".change()", &format!(".{method}()"));
        let diagnostics = session.check(&src);
        assert!(diagnostics.iter().any(|d| d.msg.contains(&format!("unnecessary allocation, use `{borrow}` instead"))), "{diagnostics:?}");
        for lint in ["unused_allocation", "unused"] {
            let errors = session.check(&src.replace("allow(unused_variables)", &format!("allow({lint})")));
            assert!(errors.is_empty(), "{errors:?}");
        }
    }
    let array = "#![deny(warnings)]\n#![allow(unused_variables)]\nfn main() { let _ = Box::new([1, 2]).len(); }";
    assert!(session.check(array).iter().any(|d| d.msg.contains("unnecessary allocation")));
}

#[test]
fn never_const_reports_initializer_failure() {
    let mut session = Session::new(Options { jobs: 1, ..Options::default() });
    for (name, text) in [("todo", "not yet implemented"), ("panic", "explicit panic"), ("unimplemented", "not implemented")] {
        let src = format!("const C: ! = {name}!();\nfn main() {{ let _x = C; }}");
        let errors = session.check(&src);
        assert!(errors.iter().any(|d| d.msg.contains(&format!("evaluation panicked: {text}"))), "{errors:?}");
    }
}

#[test]
fn stricter_impl_negative_cases() {
    for src in [
        "trait Tr<'a> { fn f(); } impl<'a, T> Tr<'a> for Vec<T> { fn f() where Self: 'a {} }",
        "trait Any {} trait Tr { fn f<T: Any>(); } impl Tr for () { fn f<T: Any + 'static>() {} }",
    ] {
        let errors = Session::new(Options { jobs: 1, ..Options::default() }).check(&format!("{src}\nfn main() {{}}"));
        assert!(errors.iter().any(|d| d.msg.contains("stricter requirements")), "{errors:?}");
    }
}

#[test]
fn callable_blanket_impl_obligations() {
    let cases = [
        (r#"
trait A: Clone + Send { fn a(self) -> u8 { 1 } }
impl<F: FnOnce() -> u8 + Send + 'static> A for F {}
fn main() { let f = || 3u8; println!("{}", f.a()); }
"#, "F: Clone", "FnOnce()", "Clone + FnOnce()"),
        (r#"
use std::future::Future;
use std::pin::Pin;
trait Tr { fn f(self) -> Pin<Box<dyn Future<Output = u8> + Send>>; }
impl<F: FnOnce() -> u8 + 'static> Tr for F {
    fn f(self) -> Pin<Box<dyn Future<Output = u8> + Send>> { Box::pin(async move { self() }) }
}
fn main() { let g = || 1u8; let _ = g.f(); }
"#, "future cannot be sent", "FnOnce()", "Send + FnOnce()"),
        (r#"
trait Handler<T, S> { fn call(self, state: S) -> u32; }
impl<F, S> Handler<((),), S> for F where F: FnOnce() -> u32 + Clone + Send + 'static {
    fn call(self, _state: S) -> u32 { self() }
}
fn get<H: Handler<T, ()>, T>(h: H) -> u32 { h.call(()) }
fn main() {
    let m = std::sync::Mutex::new(1u32);
    let r = &m;
    println!("{}", get(move || *r.lock().unwrap()));
}
"#, "does not live long enough", " + 'static", ""),
    ];
    for (src, msg, from, to) in cases {
        let mut session = Session::new(Options { edition: 2024, jobs: 1, ..Options::default() });
        let errors = session.check(src);
        assert!(errors.iter().any(|d| d.msg.contains(msg)), "{errors:?}");
        let ok = session.check(&src.replace(from, to));
        assert!(ok.is_empty(), "{ok:?}");
    }
}

#[test]
fn macro_globs_keep_function_scopes_and_declared_imports_separate() {
    let modules = "mod a { pub use core::prelude::v1::*; }\nmod b { pub use std::prelude::v1::*; }\n";
    let check = |body: &str| Session::new(Options { jobs: 1, edition: 2024, ..Options::default() }).check(&format!("{modules}{body}"));
    let ds = check("use a::*; fn f() { use b::*;\n    panic!(); } fn main() {}");
    assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("`panic` is ambiguous")), "{ds:?}");
    for source in [
        "fn f() { use a::*; } fn main() { use b::*; panic!(); }",
        "fn main() { use a::*; use b::*; std::panic!(); }",
        "fn main() { use a::*; use b::*; use std::panic; panic!(); }",
    ] {
        let ds = check(source);
        assert!(!ds.iter().any(|d| d.msg.contains("ambiguous")), "{source}\n{ds:?}");
    }
}

#[test]
fn macro_export_alone_does_not_bind_a_module_member() {
    let source = "mod m { #[macro_export] macro_rules! exported { () => {} }\nmod user {\n    use super::{exported};\n} } fn main() {}";
    let check = |s: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(s);
    let ds = check(source);
    assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains("unresolved import `super::exported`")), "{ds:?}");
    let ds = check(&source.replace("super::", "crate::"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn written_declarations_report_the_invalid_member() {
    for (src, line, expected) in [
        ("extern \"C\" {\n    type Opaque;\n} fn main() {}", 2, "extern types are experimental"),
        ("extern \"C\" {\n    type Alias = u8;\n} fn main() {}", 2, "incorrect `type`"),
        ("trait T {\n    field: String,\n} fn main() {}", 2, "fields are not allowed"),
        ("trait T {\n    const _: () = ();\n} fn main() {}", 2, "need a name"),
        ("enum E { A,\n    _ = 1,\n} fn main() {}", 2, "unnamed enum"),
        ("fn main() {\n    #[inline] struct S;\n}", 2, "cannot be used"),
        ("fn main() {\n    foo::/* type args */(123, 456);\n}", 2, "expected"),
        ("fn main() {\n    let _ = { name: () };\n}", 2, "struct literal body"),
        ("#[deprecated(\n since = \"1\" note = \"n\")] fn f() {} fn main() {}", 2, "not separated"),
        ("fn main() {\n    #[cfg(any())] f()\n    #[allow(unused)] let x = 1;\n}", 2, "expected `;`"),
    ] {
        let errors = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
        assert!(errors.iter().any(|d| d.line == line && d.msg.contains(expected)), "{src}\n{errors:?}");
    }
    for src in [
        "const _: () = (); trait T { fn f(); } fn main() {}",
        "macro_rules! sink { ($($x:tt)*) => {} } sink! { extern { type T; } #[cfg(any())] f() #[attr] } fn main() {}",
        "#[deprecated(since = \"1\", note = \"n\")] fn f() {} fn main() {}",
    ] {
        let errors = Session::new(Options { jobs: 1, ..Options::default() }).check(src);
        assert!(errors.is_empty(), "{src}\n{errors:?}");
    }
}

#[test]
fn written_syntax_reports_errors_before_expansion() {
    for (edition, src, expected) in [
        (2015, "#![deny(rust_2018_compatibility)]\nfn async() {}\nfn main() {}", "keyword in the 2018 edition"),
        (2015, "mod a { pub fn f() {} }\n#[deny(absolute_paths_not_starting_with_crate)] use a::f;\nfn main() { f(); }", "absolute paths"),
        (2015, "fn main() {}\nasync fn f() {}", "E0670"),
        (2018, "fn main() {\nlet try = 1;\n}", "reserved keyword"),
        (2024, "fn main() {\nlet gen = 1;\n}", "reserved keyword"),
        (2021, "fn main() {\nlet mut _ = 1;\n}", "named binding"),
        (2021, "mod nested {\n/// misplaced\n}\nfn main() {}", "documentation comment"),
        (2021, "fn main() {\nlet x = 1｝;\n}", "unknown start of token"),
        (2021, "macro_rules! sink { ($($x:tt)*) => {} }\nfn main() { sink! { 1 ) }", "mismatched closing delimiter"),
    ] {
        let ds = Session::new(Options { edition, jobs: 1, ..Options::default() }).check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(expected)), "{src}\n{ds:?}");
    }
}

#[test]
fn written_syntax_distinguishes_raw_identifiers_and_token_trees() {
    for (edition, src) in [
        (2015, "#![deny(keyword_idents)]\n#[allow(keyword_idents)] fn async() {} fn main() {}"),
        (2015, "#![deny(keyword_idents)]\nfn r#async() {} fn main() {}"),
        (2018, "fn main() { let r#try = 1; let _ = r#try; }"),
        (2021, "\u{feff}fn main() { let\u{200e}_x = 1; }"),
        (2021, "fn take(_: *mut dyn Send, _: &'static fn()) {} fn main() {}"),
        (2024, "macro_rules! ignore { ($($x:tt)*) => {} } fn main() { ignore!(let gen = 0;); }"),
        (2024, "fn main() { let _ = \"/// }\"; /* /** nested */ */ let 日本語 = 1; }"),
    ] {
        let ds = Session::new(Options { edition, jobs: 1, ..Options::default() }).check(src);
        assert!(ds.is_empty(), "{src}\n{ds:?}");
    }
}

#[test]
fn lint_inputs_preserve_tools_groups_and_scope() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("#![deny(unknown_lints)]\n#[allow(does_not_exist)] fn main() {}", "unknown lint"),
        ("#![deny(warnings)]\n#[diagnostic::invalid] trait T {} fn main() {}", "unknown diagnostic"),
        ("#[warn(other_tool::check)] fn main() {}", "unknown tool"),
        ("#[ignore(abc)] fn main() {}", "valid forms"),
        ("#[should_panic(expected)] fn main() {}", "malformed"),
        ("#![deny(while_true)]\nfn main() { while true {} }", "infinite loops"),
        ("#![deny(non_ascii_idents)]\nfn main() { let 数 = 3; }", "non-ASCII"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src}\n{ds:?}");
    }
    for src in [
        "#![deny(unknown_lints)]\n#[allow(clippy::pedantic, unused, reason = \"why\")] fn main() {}",
        "#![deny(while_true)]\n#[allow(while_true)] fn main() { while true {} }",
        "fn main() { let _ = \"#[deny(foo::bar)]\"; }",
        "#[allow(unknown_lints, future_lint)] fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}\n{ds:?}");
    }
}

#[test]
fn written_import_prefixes_resolve_before_namespace_conflicts() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, expected, line) in [
        ("mod a { pub mod b { pub trait C {} } }\nuse a::*;\nuse e as b;\nuse b::C as e;\nfn e() {}\nfn main() {}", "cannot determine resolution", 4),
        ("mod m { mod hidden {} }\nuse m::hidden::{};\nfn main() {}", "is private", 2),
        ("type Alias = ();\nuse Alias::*;\nfn main() {}", "unresolved import", 2),
        ("extern crate self;\nfn main() {}", "requires renaming", 1),
        ("mod m { fn f() {}\n pub fn g() { m::f(); } }\nfn main() {}", "cannot find module", 2),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "mod m { pub enum Same { Same } }\nuse m::*;\nuse Same::Same;\nfn main() {}",
        "mod m { pub mod inner {} }\nuse m::inner::{};\nfn main() {}",
        "extern crate self as this;\nfn main() {}",
        "mod m { use super::m; fn f() {} pub fn g() { m::f(); } }\nfn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn const_loops_report_the_original_length_and_leave_the_next_evaluation_clean() {
    let mut session = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() });
    for (src, line) in [
        ("static X: () = loop {};\nfn main() {}", 1),
        ("fn main() {\n let _ = [(); loop {}];\n}", 2),
        ("fn main() {\n let _ = [(); {\n let mut n = 0;\n while n < 2 { n = (n + 1) % 2; }\n 0 }];\n}", 4),
    ] {
        let ds = session.check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains("constant evaluation is taking a long time")), "{ds:?}");
    }
    for src in [
        "fn f() -> ! { loop {} } fn main() {}",
        "const X: () = if false { loop {} } else { () }; fn main() {}",
        "const X: usize = { let mut n = 0; while n < 4 { n += 1; } n }; fn main() { let _ = [(); X]; }",
    ] {
        let ds = session.check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn denied_expression_lints_keep_call_and_statement_boundaries() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, line, msg) in [
        ("#![deny(dangling_pointers_from_temporaries)]\nfn main() { let p = String::new().as_ptr(); }", 2, "dangling pointer"),
        ("#![deny(map_unit_fn)]\nfn main() { vec![1].iter().map(drop); }", 2, "Iterator::map"),
        ("#![deny(for_loops_over_fallibles)]\nfn main() { for _ in Some(1) {} }", 2, "for loop over"),
        ("use std::sync::atomic::{fence, Ordering};\nfn main() { fence(Ordering::Relaxed); }", 2, "memory fences"),
        ("#![forbid(nonstandard_style)]\n#[allow(warnings)] fn main() { let X: (); }", 2, "snake case"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        "#![deny(dangling_pointers_from_temporaries)]\nfn use_ptr(_: *const u8) {} fn main() { use_ptr(String::new().as_ptr()); }",
        "#![deny(dangling_pointers_from_temporaries)]\nfn main() { let s = String::new(); let _p = s.as_ptr(); }",
        "#![deny(map_unit_fn)]\nfn main() { let _it = vec![1].into_iter().map(drop); }",
        "use std::sync::atomic::{compiler_fence, Ordering};\nfn main() { compiler_fence(Ordering::Acquire); }",
        "enum Ordering { Relaxed } fn fence(_: Ordering) {} fn main() { fence(Ordering::Relaxed); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn macro_definition_lints_check_unused_arms_and_preserve_nested_bindings() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (arm, msg) in [
        ("($( $x:expr ),*) => { $( $x; )+ }", "different Kleene"),
        ("($( $x:expr ),*) => { $x }", "still repeating"),
        ("($x:expr) => { $y }", "unknown macro variable"),
        ("() => { macro_rules! nested { ($x:tt $x:tt) => {} } }", "duplicate matcher"),
        ("($( $x:expr ),*) => { ${count($x)} }", "unstable"),
    ] {
        let src = format!("#![deny(meta_variable_misuse)]\nmacro_rules! m {{ () => {{}};\n{arm}\n}}\nfn main() {{ m!(); }}");
        let ds = check(&src);
        assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains(msg)), "{arm}: {ds:?}");
    }
    for src in [
        "#![warn(meta_variable_misuse)]\nmacro_rules! m { ($($x:tt)*) => { $($x)+ } } fn main() {}",
        "#![deny(meta_variable_misuse)]\nmacro_rules! m { ($a:tt, $($x:tt)*) => { $(($a,$x)),* } } fn main() {}",
        "#![deny(meta_variable_misuse)]\nmacro_rules! m { ($a:tt) => { macro_rules! n { ($b:expr) => { ($a, $b) } } } } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn macro_expression_context_and_repetition_arity() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, expected) in [
        ("macro_rules! m { () => { 1; } }\nfn main() { let _ = m!(); }", "trailing semicolon"),
        ("macro_rules! m { () => {} }\nfn main() { m!() }", "incomplete expression"),
        ("macro_rules! m { () => {} (x) => {} }\nfn main() {}", "between macro rules"),
        ("macro_rules! m { ($($a:ident),* ; $($b:ident),*) => { $(let $a = $b;)* } }\nfn main() { m!(x,y;z); }", "repeats 2 times"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "macro_rules! m { () => { let _ = 1; } } fn main() { m!(); }",
        "macro_rules! m { () => { struct S; } } fn main() { m!{} }",
        "macro_rules! m { () => {} } fn main() { m!(); }",
        "macro_rules! m { ($($a:ident),* ; $($b:literal),*) => { $(let $a = $b;)* } } fn main() { m!(x,y;1,2); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn macro_template_diagnostics_use_the_selected_arm_and_opaque_fragment_kind() {
    let check = |source: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(source);
    for (source, message) in [
        ("macro_rules! m { ($t:ty) => {\nenum E { $t } } }\nm!(String); fn main() {}", "expected identifier"),
        ("macro_rules! m { ($b:block) => {\nunsafe $b } }\nfn main() { m!({}); }", "block` macro fragment"),
        ("macro_rules! m { ($v:literal) => {\n(1, 2).$v } }\nfn main() { m!(0); }", "metavariable after"),
        ("macro_rules! m { ($($v:tt)*) => {\n$v } }\nfn main() { m!(0); }", "still repeating"),
        ("macro_rules! m { ($v:expr) => {\n$v } }\ntrait T { m!(2); } fn main() {}", "item context"),
        ("macro_rules! m { () => {\n#[allow_internal_unsafe] macro_rules! n { () => {} } } }\nm!(); fn main() {}", "side-steps"),
    ] {
        let errors = check(source);
        assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains(message)), "{source}\n{errors:?}");
    }
    for source in [
        "macro_rules! m { ($v:tt) => { (1, 2).$v } } fn main() { let _ = m!(0); }",
        "macro_rules! m { ($v:ident) => { enum E { $v } } } m!(Some); fn main() {}",
        "macro_rules! m { () => {}; (bad) => { #[allow_internal_unsafe] macro_rules! n { () => {} } } } m!(); fn main() {}",
        "macro_rules! m { ($b:block) => { unsafe { $b } } } fn main() { m!({}); }",
    ] {
        let errors = check(source);
        assert!(errors.is_empty(), "{source}\n{errors:?}");
    }
}

#[test]
fn item_style_and_static_borrow_lints_respect_scope_and_edition() {
    let check = |src: &str, edition| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(src);
    for (src, expected) in [
        ("#![deny(nonstandard_style)]\nmod Upper {} fn main() {}", "snake case"),
        ("#![deny(non_upper_case_globals)]\nstruct Array<const size: usize>; fn main() {}", "upper case"),
        ("#![deny(non_shorthand_field_patterns)] struct S { x: u8 }\nfn f(s: S) { let S { x: ref x } = s; } fn main() {}", "redundant"),
        ("static mut X: u32 = 0;\nfn main() { unsafe { let _ = &X; } }", "shared reference"),
        ("static mut X: u32 = 0;\nfn main() { unsafe { let _ = &mut X; } }", "mutable reference"),
    ] {
        let ds = check(src, 2024);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for (src, edition) in [
        ("#![deny(nonstandard_style)] #[allow(non_snake_case)] mod Upper {} fn main() {}", 2024),
        ("#![deny(non_shorthand_field_patterns)] struct S { x: u8 } fn main() { let x = 0; let S { x: y } = S { x: x }; }", 2024),
        ("static mut X: u32 = 0; fn main() { unsafe { let _ = &X; } }", 2021),
        ("static mut X: u32 = 0; #[allow(static_mut_refs)] fn main() { unsafe { let _ = &X; } }", 2024),
        ("static mut X: u32 = 0; fn main() { let _ = &raw mut X; }", 2024),
    ] {
        let ds = check(src, edition);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn public_copy_suggestions_and_cfg_expectations() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    for (src, expected) in [
        ("#![deny(missing_copy_implementations)]\nmod m { pub struct Pair(i32, bool); } pub fn f(p: m::Pair) {} fn main() {}", "could implement"),
        ("#[expect(unused(unused_mut))]\n#[cfg(any())] fn f() {} fn main() {}", "malformed lint"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "#![deny(missing_copy_implementations)] mod m { pub struct Private; } fn main() {}",
        "#![deny(missing_copy_implementations)] #[derive(Clone, Copy)] pub struct S(u8); fn main() {}",
        "#![deny(missing_copy_implementations)] pub struct Handle(*mut ()); fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn import_visibility_preludes_and_method_only_trait_uses() {
    let check = |src: &str, edition| Session::new(Options { jobs: 1, edition, ..Options::default() }).check(src);
    for (src, edition, expected) in [
        ("mod m { pub struct S {} } mod n { use crate::m::*; }\nuse crate::n::S; fn main() {}", 2021, "private"),
        ("use std::time::{Instant, InvalidTime}; fn main() {}", 2021, "unresolved import"),
        ("static x: u8 = 1; fn f(x: u8) {} fn main() {}", 2021, "shadow statics"),
        ("pub use core as _; fn main() {}", 2015, "unresolved import"),
        ("#![deny(unused_imports)] use std::io::BufRead; fn main() {}", 2021, "unused import"),
        ("#![deny(redundant_imports)] use std::primitive::u8; fn main() {}", 2021, "redundantly"),
        ("#![deny(redundant_imports)] struct S; fn main() { use S; let _ = S; }", 2015, "redundantly"),
    ] {
        let ds = check(src, edition);
        assert!(ds.iter().any(|d| d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "mod m { pub struct S {} } mod n { pub use crate::m::*; } use n::S; fn main() {}",
        "use std::time::{Instant, Duration as D, UNIX_EPOCH}; fn main() {}",
        "fn f(x: u8) {} fn main() { static x: u8 = 0; f(x); }",
        "pub use core as _; fn main() {}",
        "#![deny(unused_imports)] use std::io::BufRead; fn main() { let mut b = std::io::stdin().lock(); let _ = b.read_line(&mut String::new()); }",
        "#![deny(redundant_imports)] use std::primitive::u8 as Byte; fn main() { let _: Byte = 0; }",
    ] {
        let ds = check(src, 2021);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn macro_expanded_externs_use_ordinary_aliases_and_check_root_conflicts() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, expected) in [
        ("macro_rules! m { () => {\nextern crate std as core; } }\nm!(); fn main() {}", "cannot shadow"),
        ("extern crate core; macro_rules! m { () => {\nextern crate std as core; } }\nm!(); fn main() {}", "defined multiple times"),
        ("macro_rules! m { ($name:ident) => {\nextern crate core as $name; } }\nm!(std); fn main() {}", "cannot shadow"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "thread_local! { static S: u8 = 0; } fn main() { let a = S; let b = S; }",
        "macro_rules! alias { ($n:ident) => { extern crate self as $n; } } alias!(local); fn f() {} fn main() { local::f(); }",
        "macro_rules! m { () => { extern crate core; } } m!(); fn main() {}",
        "macro_rules! m { () => {}; (bad) => { extern crate std as core; } } m!(); fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn representation_checks_follow_by_value_fields() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, line, msg) in [
        ("#[repr(C)]\n#[repr(u8)] enum E { A, B } fn main() {}", 1, "conflicting representation"),
        ("#[repr(transparent, C)] struct T(u8); fn main() {}", 1, "other repr"),
        ("#[repr(transparent)]\nenum E { A(u8), B(u8) } fn main() {}", 2, "exactly one variant"),
        ("#[repr(C)] struct Z(());\n#[repr(transparent)] struct T(u8, Z); fn main() {}", 2, "non-trivial field"),
        ("#[repr(align(8))] struct A(u8); struct B(A);\n#[repr(packed)] struct C(B); fn main() {}", 2, "transitively contain"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        "#[repr(C, u8)] enum E { A(u8), B } fn main() {}",
        "#[repr(transparent)] struct T((), u32); fn main() {}",
        "#[repr(align(8))] struct A(u8); #[repr(packed)] struct B(*const A); fn main() {}",
        "#[allow(conflicting_repr_hints)] #[repr(C, u8)] enum E { A, B } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn unsafe_function_values_and_raw_address_cancellation() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, expected) in [
        ("unsafe fn f() {} fn main() { let p = f; p(); }", "call to unsafe function"),
        ("fn main() { let p = std::ptr::null::<u8>(); let _ = &raw mut *p; }", "cannot borrow"),
        ("fn main() { let p = std::ptr::null::<*const u8>(); let _ = &raw const **p; }", "dereference of raw pointer"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "unsafe fn f() {} fn main() { let p = f; unsafe { p(); } }",
        "fn main() { let p = std::ptr::null::<u8>(); let _ = &raw const *p; }",
        "fn main() { let p = std::ptr::null_mut::<u8>(); let _ = &raw mut *p; }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn unused_unsafe_distinguishes_empty_blocks_from_raw_reads() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for src in [
        "#![deny(unused_unsafe)]\nfn main() { unsafe {} }",
        "#![deny(unused_unsafe)]\nfn main() { unsafe { println!(\"hello\"); } }",
        "#![deny(unused_unsafe)]\nasync fn f() { unsafe { async {}.await; } } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("unnecessary `unsafe`")), "{src}: {ds:?}");
    }
    for src in [
        "#![deny(unused_unsafe)] fn main() { let x = 0; let p = &x as *const i32; let _ = unsafe { *p }; }",
        "#![deny(unused_unsafe)] unsafe fn f() {} fn main() { unsafe { f(); } }",
        "#![deny(unused_unsafe)] #[allow(unused_unsafe)] fn main() { unsafe {} }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn const_pointer_operations_retain_their_location_and_borrow_origin() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, message, line) in [
        ("fn main() { let _ = [0; {\n(&0 as *const i32) as usize\n}]; }", "cannot be cast to integers", 2),
        ("const C: bool = 0 as *const i32 == 0 as *const i32; fn main() {}", "cannot be reliably compared", 1),
        ("const S: *const [u8] = 1usize as *const [i32; 0] as *const [u8]; fn main() {}", "thin pointer", 1),
        ("static mut A: &[u32] = &[1];\nstatic B: [u32; 1] = [0; unsafe { A.len() }]; fn main() {}", "mutable global memory", 2),
        ("const C: () = unsafe { let x = 0; let p = &x as *const i32 as *mut i32;\n*p = 3; }; fn main() {}", "immutable memory", 2),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(message)), "{src}: {ds:?}");
    }
    for src in [
        "fn main() { let p = &1 as *const i32; let _ = p == p; let _ = p as usize; }",
        "const S: *const [u8] = 1usize as *const [u8; 0] as *const [u8]; fn main() {}",
        "const C: () = unsafe { let mut x = 0i32; let p = &mut x as *mut i32; *p = 1; }; fn main() {}",
        "const C: () = unsafe { let x = 0; let p = &x as *const i32 as *mut i32; if false { *p = 3; } }; fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn foreign_entry_points_and_function_attributes() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, message) in [
        (r#"extern "C" fn main() {}"#, "wrong type"),
        (r#"#[no_mangle] pub fn other() {} extern "C" fn main() {}"#, "wrong type"),
        ("extern { fn main(); }", "cannot be declared"),
        ("#[track_caller] extern fn f() {} fn main() {}", "Rust ABI"),
        ("#[target_feature(enable = \"sse2\")] fn main() {}", "target_feature"),
        ("trait T { #[target_feature(enable = \"sse2\")] fn f() {} } fn main() {}", "safe trait method"),
        ("#[deny(improper_ctypes_definitions)] type F = extern \"C\" fn(&[i32]); fn main() {}", "not FFI-safe"),
        ("#![deny(c_void_returns)] use std::ffi::c_void; fn f() -> c_void { loop {} } fn main() {}", "return type"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(message)), "{src}: {ds:?}");
    }
    for src in [
        r#"#[track_caller] extern "Rust" fn f() {} fn main() {}"#,
        r#"#[no_mangle] pub extern "C" fn main() -> i32 { 0 }"#,
        "mod m { pub extern \"C\" fn main() {} } fn main() {}",
        "trait T { #[target_feature(enable = \"sse2\")] unsafe fn f() {} } fn main() {}",
        "#![deny(c_void_returns)] use std::ffi::c_void; fn f() -> *mut c_void { loop {} } fn main() {}",
        "#![allow(improper_ctypes_definitions)] type F = extern \"C\" fn(&[i32]); fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn slice_patterns_use_the_declared_type_and_check_enum_coverage() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, message) in [
        ("#![deny(unreachable_patterns)] const C: &[u8] = b\"ab\"; fn main() { match &[0; 2][..] { C => (), [97, 98] => (), _ => () } }", "unreachable pattern"),
        ("#[derive(PartialEq)] enum E { A } const C: &[E] = &[E::A]; fn main() { match &[][..] { C => () } }", "non-exhaustive"),
        ("#![deny(irrefutable_let_patterns)] fn main() { if let _ = 3 {} }", "irrefutable"),
        ("struct Z; impl Into<[u8; 2]> for Z { fn into(self) -> [u8; 2] { [0; 2] } } fn main() { if let [a, b] = Z.into() {} }", "type annotations"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(message)), "{src}: {ds:?}");
    }
    for src in [
        "#![deny(unreachable_patterns)] const C: &[u32] = &[3, 5]; fn main() { match &[0; 2][..] { C => (), [3, 4] => (), _ => () } }",
        "struct Z; impl Z { fn into(self) -> [u8; 2] { [0; 2] } } fn main() { if let [a, b] = Z.into() {} }",
        "#![deny(irrefutable_let_patterns)] fn main() { if let Some(x) = Some(3) {} }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn sibling_modules_do_not_share_unqualified_constructors() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, message) in [
        ("mod a { pub struct S(pub u8); } mod b { fn f() { S(1); } } fn main() {}", "cannot find function"),
        ("mod a { pub enum E { Item } } fn main() { Item; }", "cannot find value"),
        ("mod a { struct S; } mod b { use crate::a::*; type T = S; } fn main() {}", "cannot find type"),
        ("mod a { use std::mem; } fn main() { use crate::a::mem; }", "private"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(message)), "{src}: {ds:?}");
    }
    for src in [
        "mod a { pub struct S(pub u8); } mod b { use crate::a::S; fn f() { S(1); } } fn main() {}",
        "mod a { pub enum E { Item } } use a::E::*; fn main() { Item; }",
        "mod a { pub struct S; } mod b { use crate::a::*; type T = S; } fn main() {}",
        "mod a { pub use std::mem; } fn main() { use crate::a::mem; }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn symbolic_const_arguments_are_checked_before_instantiation() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, expected) in [
        ("fn f<const A: usize, const B: usize>() -> [u8; A] { [0; B] } fn main() {}", "different array length"),
        ("struct X<const N: usize>; fn f<const N: usize>() -> X<{ N }> { X::<2> } fn main() {}", "different const argument"),
        ("struct X<const N: usize = { (||1usize)() }>; fn main() {}", "non-const closure"),
        ("type N = i32; struct X<const V: usize>; fn f<const N: usize>() -> X<N> { X } fn main() {}", "type provided"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(expected)), "{src}: {ds:?}");
    }
    let src = "macro_rules! arg { () => { { N } }; }\nstruct X<const N: usize>;\nfn f<const N: usize>() -> X<{ arg!() }> { loop {} } fn main() {}";
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 1 && d.msg.contains("generic parameters")), "{ds:?}");
    for src in [
        "fn f<const N: usize>() -> [u8; N] { [0; N] } fn main() {}",
        "type N = i32; struct X<const V: usize>; fn f<const N: usize>() -> X<{ N }> { X } fn main() {}",
        "macro_rules! arg { () => { N }; } struct X<const N: usize>; fn f<const N: usize>() -> X<{ arg!() }> { loop {} } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn macro_syntax_diagnostics_keep_pattern_and_rule_locations() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for (src, line, expected) in [
        ("macro_rules! m {\n (0o98) => {} } fn main() {}", 2, "invalid digit"),
        ("macro_rules! m { ($p:pat) => { if let $p = 1 {} } }\nfn main() { m!(0X1); }", 2, "invalid base prefix"),
        ("macro_rules! m { ($e:expr) => {}; (box $e:expr) => {} }\nm!(box 1); fn main() {}", 2, "reserved keyword"),
        ("macro_rules! m { ($e:expr) => { $e } }\nfn main() { m!(#[test] 3); }", 2, "macro attributes"),
        ("macro_rules! m { () => {\n let } }\nextern \"C\" { m!(); } fn main() {}", 2, "macro expansion ignores"),
        ("macro_rules! m { ($i:ident) => {\n $i as u32 < 3 } }\nfn main() { let n = 0; m!(n); }", 2, "generic arguments"),
        ("fn main() {\n panic!(@); }", 2, "arguments"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "macro_rules! m { (box $e:expr) => {}; ($e:expr) => {} } m!(box 1); fn main() {}",
        "fn main() { match 1i32 { -0x1i32 | 0b11 => {}, _ => {} } let _ = (2i32 as u32) < 3; }",
        "fn main() { if false { panic!(); } }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn ambiguous_conversions_and_pointer_method_receivers() {
    let check = |edition, src: &str| Session::new(Options { jobs: 1, edition, ..Options::default() }).check(src);
    for src in [
        "fn main() { let x: u8 = 1; let _: u32 = 4u32 + x.into(); }",
        "fn main() { let v = vec![1u8]; let _: Option<&u8> = v.get(0u32 as _); }",
        "fn main() { let v: std::collections::HashMap<String, i32> = std::collections::HashMap::new(); let _ = v.get(&\"k\".into()); }",
        "fn main() { panic!(std::default::Default::default()); }",
    ] {
        let ds = check(2018, src);
        assert!(ds.iter().any(|d| d.msg.contains("type annotations needed")), "{src}: {ds:?}");
    }
    let ds = check(2021, "const INVALID: char = 0x100 as char; fn main() {}");
    assert!(ds.iter().any(|d| d.msg.contains("only `u8`")), "{ds:?}");
    let ptr = "fn main() { let x = 1;\nlet p = &x as *const _;\nlet _ = p.is_null(); }";
    assert!(check(2015, ptr).is_empty());
    for (edition, line) in [(2015, 3), (2018, 2), (2021, 2)] {
        let ds = check(edition, &format!("#[deny(warnings)] {ptr}"));
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains("type annotations needed")), "{edition}: {ds:?}");
    }
    for src in [
        "fn main() { let x: u8 = 1; let y: u32 = x.into(); let _ = 4u32 + y; }",
        "fn main() { let v = vec![0u8]; let _ = v.get(0u32 as usize); }",
        "fn main() { let x = 1; let p: *const i32 = &x as *const _; let _ = p.is_null(); }",
        "const C: char = 255 as char; fn main() {}",
    ] {
        let ds = check(2021, src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn anonymous_array_lengths_preserve_blocks_and_local_patterns() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    for src in [
        "struct A([(); match || 0 { _f => 5 }]); type B = [(); { let _ = || 3; 7 }]; fn main() {}",
        "fn main() { let _: [i32; 3] = [0; { let a = 2; let addr = &raw const a; 3 }]; }",
        "fn main() { let _: [(); { let r = Ok(3); let (Ok(y) | Err(y)) = r; y }]; }",
        "fn main() { let _: [u8; 3] = [0; { let a = 2; if let Some(n) = Some(a) { n + 1 } else { 1 } }]; }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
    for src in [
        "fn main() { let _: [u8; 4] = [0; { let a = 2; if let Some(n) = Some(a) { n + 1 } else { 1 } }]; }",
        "fn main() { let _: [u8; 3] = [0; { let a = 1; let addr = &raw const a; 4 }]; }",
        "fn main() { let _ = [0u8; { let x = 1 / 0; 5 }]; }",
        "fn f() -> [u8; { () }] { loop {} } fn main() {}",
        "struct S<T = [(); { let a = [1u8; !0usize]; 3 }]>(T); fn main() {}",
    ] {
        let ds = check(src);
        assert!(!ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn async_lints_and_bounds_distinguish_callables_from_their_futures() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2024, ..Options::default() }).check(src);
    for (src, error) in [
        ("#![deny(async_fn_in_trait)] pub trait T { async fn foo(); } fn main() {}", "public traits"),
        ("#![deny(closure_returning_async_block)] fn main() { let c = move || async move {}; }", "async closure"),
        ("macro_rules! take { ($x:item) => {} } take! { fn f() -> impl async Fn() {} } fn main() {}", "trait bounds"),
        ("async fn f<O>() -> O { Ok::<(), ()>(())?; loop {} } fn main() {}", "operator"),
        ("fn send<T: Send>(_: T) {} fn f<F: AsyncFn() + Send>(g: F) { send(g()); } fn main() {}", "cannot be sent"),
        ("use std::pin::Pin; struct S(std::marker::PhantomPinned); fn main() { let s = S(std::marker::PhantomPinned); let _ = Pin::new(&s); }", "unpinned"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(error)), "{src}: {ds:?}");
    }
    for src in [
        "#![deny(async_fn_in_trait)] trait Private { async fn f(); } fn main() {}",
        "#![deny(async_fn_in_trait)] mod m { pub trait T { async fn f(); } } fn main() {}",
        "#![deny(closure_returning_async_block)] fn main() { let _c = async || {}; }",
        "macro_rules! take { ($x:tt) => {} } take! { (impl async Fn()) } fn main() {}",
        "async fn f<T>(t: T) -> Result<T, ()> { Ok::<(), ()>(())?; Ok(t) } fn main() {}",
        "use std::pin::Pin; fn main() { let mut v = 0; let _ = Pin::new(&mut v); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn borrowed_const_calls_evaluate_unconditional_panics_with_opaque_arguments() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    let errors = check(r#"
const X: &() = &f(&|_| {});
const fn f<F>(_: &F) where F: FnMut(&u8) { panic!() }
fn main() {}
"#);
    assert!(errors.iter().any(|e| e.line == 2 && e.msg.contains("explicit panic") && e.msg.contains("E0080")), "{errors:?}");
    let errors = check(r#"
const OK: &() = &f(false);
const fn f(p: bool) { if p { panic!() } }
fn main() {}
"#);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn expression_fragments_in_patterns_keep_input_spans_and_allow_guards() {
    let check = |src: &str| Session::new(Options { jobs: 1, ..Options::default() }).check(src);
    for (src, line, msg) in [
        ("macro_rules! p { ($e:expr) => { $e } }\nmacro_rules! bad { () => { p!(1 + 2) } }\nfn main(){let _ = matches!(Some(1), Some(bad!()));}", 2, "arbitrary expressions"),
        ("macro_rules! p { ($e:expr) => { if let $e = Some(1) {} } }\nfn main() { p!(Some(2)); }", 2, "arbitrary expressions"),
        ("macro_rules! p { ($($e:expr),*) => { match 3 { $($e => {},)* _ => {} } } }\nfn main() { p!(1,\n 2 + 3); }", 3, "arbitrary expressions"),
        ("fn main() { match 1 { x if x == 1 {\nself.f();\n} } }", 2, "expected identifier"),
        ("struct S;\nimpl S {\ndefault do\n} fn main() {}", 3, "not followed by an item"),
        ("impl ! {}\nimpl Tr S {} fn main() {}", 2, "missing `for`"),
        ("impl ! {} fn main() {}", 1, "E0390"),
    ] {
        let errors = check(src);
        assert!(errors.iter().any(|e| e.line == line && e.msg.contains(msg)), "{src}: {errors:?}");
    }
    let errors = check("macro_rules! g { ($p:pat if $e:expr) => { match 2 { $p if $e => {}, _ => {} } } } fn main() { g!(x if x > 1); }");
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check("macro_rules! p { ($e:expr) => { $e } } fn main() { let _ = matches!(p!(1+2), 3 if p!(true)); }");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn recursive_box_assignments_point_to_unification() {
    for src in [
        "fn main(){let x;\nx = Box::new(x);}",
        "fn main(){let x; let y;\ny = x;\nx = Box::new(y);}",
        "fn main(){let mut x; loop {\nx = Box::new(x); }}",
    ] {
        let ds = Session::new(Options::default()).check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("overflow assigning")), "{src}: {ds:?}");
    }
}

#[test]
fn auto_object_sets_and_blanket_conversions_check_for_overlap() {
    let check = |src: &str| Session::new(Options::default()).check(src);
    for src in [
        "trait X {} impl X for dyn Sync + Send {} impl X for dyn Send + Sync {} fn main() {}",
        "trait X {} impl X for dyn Unpin {} impl X for dyn Unpin + Unpin {} fn main() {}",
        "struct S; impl From<()> for S { fn from(_: ()) -> Self { S } } impl<I: Iterator> From<I> for S { fn from(_: I) -> Self { S } } fn main() {}",
        "struct Wrapper<T>(T); impl<T> Into<T> for Wrapper<T> { fn into(self) -> T { self.0 } } fn main() {}",
    ] {
        let errors = check(src);
        assert!(errors.iter().any(|d| d.msg.contains("E0119")), "{src}: {errors:?}");
    }
    for src in [
        "trait X {} impl X for dyn Sync {} impl X for dyn Send + Sync {} impl X for dyn Send + Unpin {} impl X for dyn Send {} fn main() {}",
        "trait Local {} struct S; impl From<()> for S { fn from(_: ()) -> Self { S } } impl<I: Local> From<I> for S { fn from(_: I) -> Self { S } } fn main() {}",
    ] {
        let errors = check(src);
        assert!(errors.is_empty(), "{src}: {errors:?}");
    }
}

#[test]
fn written_lints_respect_expression_context_and_aliases() {
    let check = |src: &str| Session::new(Options::default()).check(src);
    for (src, msg) in [
        ("#![deny(redundant_semicolons)] fn main() { fn inside() {}; }", "unnecessary trailing semicolon"),
        ("#![deny(unused_parens)] macro_rules! m { () => { 1 } } fn main() { let _ = (m!{}); }", "parentheses"),
        ("fn main() { unsafe { let _ = *(0 as *const u8); } }", "dereferencing a null pointer"),
        ("fn main() { unsafe { let _ = *std::ptr::null_mut::<i32>(); } }", "dereferencing a null pointer"),
        ("fn main() { for _ in 0..256 as u8 {} }", "out of range"),
        ("#![deny(non_upper_case_globals)]\n#[allow(non_upper_case_globals)] const low: u8 = 1;\nfn main() { match 1u8 { low => (), _ => () } }", "constant in pattern"),
        ("#![deny(unused_imports)] use std::io::BufRead; fn f(s: &str) { let _ = s.lines(); } fn main() {}", "unused import"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        "#![deny(redundant_semicolons)] fn main() { struct S(i32); let _ = S(1); }",
        "#![deny(unused_parens)] macro_rules! m { () => { Some(1) } } fn main() { let Some(x) = (m!{}) else { return }; }",
        "#![allow(deref_nullptr)] fn main() { unsafe { let _ = *(0 as *const u8); } }",
        "fn main() { let _ = 256i32 as u8; }",
        "#![deny(non_upper_case_globals)] mod m { #[allow(non_upper_case_globals)] pub const low: u8 = 1; }\nuse m::low as HIGH;\nfn main() { match 1u8 { HIGH => (), _ => () } }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn pre_2021_capture_changes_follow_lint_scopes_and_move_semantics() {
    let source = r#"#![deny(rust_2021_incompatible_closure_captures)]
struct X;
impl Drop for X { fn drop(&mut self) {} }
fn main() {
    let x = X;
    let c = move || { let _ = x; };
    c();
}"#;
    for edition in [2018, 2021] {
        let mut sess = Session::new(Options { edition, jobs: 1, ..Options::default() });
        let errors = sess.check(source);
        if edition == 2018 {
            assert!(errors.iter().any(|d| d.line == 6 && d.msg.contains("affect drop order")), "{errors:?}");
        } else { assert!(errors.is_empty(), "{errors:?}"); }
        let errors = sess.check(&source.replace("deny(", "allow("));
        assert!(errors.is_empty(), "{errors:?}");
    }
    let src = r#"#![deny(rust_2021_incompatible_closure_captures)]
struct Pair(String, String);
fn main() {
    let p = Pair(String::new(), String::new());
    let _ = move || p.0;
}"#;
    let mut sess = Session::new(Options { edition: 2018, jobs: 1, ..Options::default() });
    let errors = sess.check(src);
    assert!(errors.iter().any(|d| d.msg.contains("affect drop order")), "{errors:?}");
    let errors = sess.check(&src.replace("|| p.0", "|| p"));
    assert!(!errors.iter().any(|d| d.msg.contains("changes to closure capture")), "{errors:?}");
}

#[test]
fn shared_const_referents_must_be_copy_to_move_into_calls() {
    let src = "struct X(u8); const A: X = X(2); const fn take(x: X) -> u8 { x.0 }\nstatic Y: u8 = take(*&A); fn main() {}";
    let mut sess = Session::new(Options::default());
    let errors = sess.check(src);
    assert!(errors.iter().any(|d| d.line == 2 && d.msg.contains("E0507")), "{errors:?}");
    let errors = sess.check(&format!("#[derive(Copy, Clone)] {src}"));
    assert!(!errors.iter().any(|d| d.msg.contains("E0507")), "{errors:?}");
}

#[test]
fn proc_macro_exports_check_attribute_grammar_scope_and_duplicates() {
    let check = |body: &str| {
        let source = format!("#![crate_type = \"proc-macro\"]\nextern crate proc_macro;\nuse proc_macro::TokenStream;\n{body}");
        Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(&source)
    };
    let valid = check("#[proc_macro_derive(A, attributes(b, c))] pub fn derive_a(_: TokenStream) -> TokenStream { TokenStream::new() }");
    assert!(valid.is_empty(), "{valid:?}");
    for (body, line, msg) in [
        ("#[proc_macro()] pub fn a(t: TokenStream) -> TokenStream { t }", 4, "malformed"),
        ("#[proc_macro_derive(A, attributes(foo = 1))] pub fn a(t: TokenStream) -> TokenStream { t }", 4, "malformed"),
        ("#[proc_macro_derive(A)] pub fn a(t: TokenStream) -> TokenStream { t }\n#[proc_macro_derive(A)] pub fn b(t: TokenStream) -> TokenStream { t }", 5, "defined multiple times"),
        ("fn f() { #[proc_macro]\npub fn nested(t: TokenStream) -> TokenStream { t } }", 5, "root of the crate"),
        ("#[proc_macro_attribute] pub fn cfg(a: TokenStream, b: TokenStream) -> TokenStream { a }", 4, "reserved"),
        ("#[proc_macro] pub fn a(t: TokenStream) -> TokenStream { t }\nfn f(){ crate::a!(); }", 5, "same crate"),
    ] {
        let errors = check(body);
        assert!(errors.iter().any(|d| d.line == line && d.msg.contains(msg)), "{body}: {errors:?}");
    }
}

#[test]
fn constructor_and_alias_visibility_survives_module_flattening() {
    let check = |body: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(body);
    for (src, message) in [
        ("mod m { pub struct A(i32); } impl m::A { fn f(&self) { let Self(x) = self; } }", "constructor `A` is private"),
        ("pub use m::A; mod m { pub struct A(i32); mod sub { fn f() { crate::A(1); } } }", "constructor `A` is private"),
        ("mod m { struct A; pub type T = A; } struct S { field: m::T }", "type `A` is private"),
        ("mod m { pub struct S { x: u8 } } fn f() { use crate::m::S; let s = S { x: 0 }; }", "field `x`"),
        ("struct A; pub trait T { type Item; } impl T for u8 { type Item = A; }", "private type `A` in public interface"),
        ("trait Priv { type Item; } pub trait T { type A; } impl T for u8 { type A = <u8 as Priv>::Item; }", "private associated type"),
    ] {
        let errors = check(&format!("{src} fn main() {{}}"));
        assert!(errors.iter().any(|d| d.msg.contains(message)), "{src} {errors:?}");
    }
    for src in [
        "mod m { pub struct A(i32); impl A { fn f(&self) { let Self(x) = self; } } }",
        "mod m { pub struct S { pub(crate) x: u8 } } fn f() { use crate::m::S; let s = S { x: 0 }; }",
        "struct A; trait T { type Item; } impl T for u8 { type Item = A; }",
        "struct A; pub trait T { type Item; } impl T for A { type Item = A; }",
    ] {
        let errors = check(&format!("{src} fn main() {{}}"));
        assert!(errors.is_empty(), "{src} {errors:?}");
    }
}

#[test]
fn module_import_lints_and_public_record_fields() {
    let check = |body: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(body);
    for (src, msg) in [
        ("#![deny(unused_imports)] mod a { pub static X: i32 = 0; } mod b { use crate::a::X; }", "unused import"),
        ("#![deny(unused)] #[macro_use] extern crate core;", "unused `#[macro_use]` import"),
        ("#![deny(dead_code)] #[derive(Debug)] pub struct Data { pub x: i32, hidden: i32 }", "field `hidden` is never read"),
        ("#![deny(dead_code)] struct S { a: i32, b: i32 } pub fn f() { std::mem::offset_of!(S, a); }", "field `b` is never read"),
        ("struct S<T>(T); impl<T> S<T> { fn make(x: T) -> Self { Self::<T>(x) } }", "self constructor"),
    ] {
        let errors = check(&format!("{src} fn main() {{}}"));
        assert!(errors.iter().any(|d| d.msg.contains(msg)), "{src} {errors:?}");
    }
    for src in [
        "#![deny(unused_imports)] mod a { pub fn f() {} } mod b { pub(super) use crate::a::f; } mod c { use super::b::*; fn g() { f(); } }",
        "#![deny(unused_imports)] mod a { pub fn f() {} } mod b { #[allow(unused_imports)] use crate::a::f; }",
        "#![deny(dead_code)] pub struct Data { pub x: i32, hidden: i32 } pub fn get(x: Data) -> i32 { x.hidden }",
        "#![deny(dead_code)] struct S { a: i32 } pub fn f() { std::mem::offset_of!(S, a); }",
    ] {
        let errors = check(&format!("{src} fn main() {{}}"));
        assert!(errors.is_empty(), "{src} {errors:?}");
    }
}

#[test]
fn module_and_type_paths_resolve_before_flattening() {
    let check = |edition, body: &str| {
        Session::new(Options { edition, jobs: 1, ..Options::default() }).check(&format!("{body} fn main() {{}}"))
    };
    for (edition, src, msg) in [
        (2021, "type A = Self::Item;", "cannot find `Self`"),
        (2015, "type A = crate::r#break;", "cannot find type `r#break` in the crate root"),
        (2015, "struct S { #[rustfmt::skip] pub(in nowhere) f: u8 }", "cannot find module or crate `nowhere`"),
        (2015, "mod a { pub trait T {} } mod b { use T; }", "unresolved import `T`"),
        (2018, "mod core { use crate::*; use core; }", "`core` is ambiguous"),
        (2018, "mod a { pub struct S; } fn f() { let s = S {}; }", "cannot find struct"),
        (2015, "#![deny(unused_qualifications)] mod a { pub fn f() {} } fn g() { use a::f; a::f(); f(); }", "unnecessary qualification"),
    ] {
        let errors = check(edition, src);
        assert!(errors.iter().any(|d| d.msg.contains(msg)), "{src} {errors:?}");
    }
    for src in [
        "trait T { type Output; fn f() -> Self::Output; }",
        "struct S; type A = crate::S;",
        "mod r#ref { pub struct X; } fn f() { let x = crate::r#ref::X; }",
        "mod a { pub trait T {} } mod b { use crate::a::T; }",
        "#![deny(unused_qualifications)] mod a { pub fn f() {} } fn g() { use crate::a::f as h; a::f(); h(); }",
    ] {
        let errors = check(2021, src);
        assert!(errors.is_empty(), "{src} {errors:?}");
    }
}

#[test]
fn record_and_constant_patterns_keep_their_namespaces() {
    let check = |body: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(body);
    for (src, msg) in [
        ("fn main() { const limit: i32 = 7; let limit = 1; }", "refutable pattern"),
        ("const n: u8 = 2; mod other {} fn main() { let n = 1; }", "refutable pattern"),
        ("struct Item {} fn main() { let x = Item; }", "cannot find value `Item`"),
        ("fn main() { let Box(x) = loop {}; }", "private fields"),
        ("struct Data { a: u8 } fn f<Data>() { let d = Data { a: 0 }; } fn main() {}", "found type parameter `Data`"),
    ] {
        let errors = check(src);
        assert!(errors.iter().any(|d| d.msg.contains(msg)), "{src} {errors:?}");
    }
    for src in [
        "const a: isize = 1; const b: isize = a + 2; fn main() { assert_eq!(b, 3); }",
        "mod m { pub const n: i32 = 1; } fn main() { let n = 2; assert_eq!(n, 2); }",
        "const n: u8 = 2; fn main() { if let n = 1u8 {} }",
        "struct Item; fn main() { let x = Item; }",
        "struct Data { a: u8 } fn f<T>() { let d = Data { a: 0 }; } fn main() {}",
    ] {
        let errors = check(src);
        assert!(errors.is_empty(), "{src} {errors:?}");
    }
}

#[test]
fn written_signatures_and_panic_arguments_preserve_their_context() {
    let check = |edition, body: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(body);
    for (src, msg) in [
        ("struct S<T>(T); impl S<_> {} fn main() {}", "placeholder"),
        ("#[derive(Debug)]\nstruct S<S> { x: S } fn main() {}", "type parameter `S`"),
        ("fn main() { let Some(x) = { Some(1) } else { return; }; }", "right curly brace"),
        ("fn main() { panic!(1); }", "format argument"),
        ("fn main() { debug_assert!(false, 1); }", "format argument"),
        ("fn main() { assert_eq!(1, 2, 1); }", "format argument"),
    ] {
        let errors = check(2021, src);
        assert!(errors.iter().any(|d| d.msg.contains(msg)), "{src} {errors:?}");
    }
    for (ed, src) in [
        (2018, "fn main() { panic!(1); }"),
        (2021, "struct S<'a>(&'a u8); impl S<'_> {} fn main() {}"),
        (2021, "fn main() { let Some(x) = ({ Some(1) }) else { return; }; }"),
    ] {
        let errors = check(ed, src);
        assert!(errors.is_empty(), "{src} {errors:?}");
    }
}

#[test]
fn boxed_slice_iterator_borrows_before_2024_but_ufcs_always_consumes() {
    let check = |edition, body: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(body);
    let borrowed = "fn main() { let b = vec![1,2].into_boxed_slice(); let _: std::slice::Iter<'_, i32> = b.into_iter(); }";
    let owned = "fn main() { let b = Box::new([1,2]) as Box<[_]>; let _: std::vec::IntoIter<i32> = b.into_iter(); }";
    let ufcs = "fn main() { let b = vec![1,2].into_boxed_slice(); let _: std::vec::IntoIter<i32> = IntoIterator::into_iter(b); }";
    for (edition, src) in [(2021, borrowed), (2024, owned), (2021, ufcs), (2024, ufcs)] {
        let errors = check(edition, src);
        assert!(errors.is_empty(), "{edition} {src} {errors:?}");
    }
    for (edition, src) in [(2021, owned), (2024, borrowed)] {
        let errors = check(edition, src);
        assert!(errors.iter().any(|d| d.msg.contains("mismatched types")), "{edition} {errors:?}");
    }
}

#[test]
fn constant_blocks_and_storage_respect_the_declared_type() {
    let check = |src: &str| Session::new(Options { edition: 2018, jobs: 1, ..Options::default() }).check(src);
    for (src, message, line) in [
        ("struct S<'a, const N: usize = {\nlet _: &'a u8; 1\n}>(&'a u8); fn main() {}", "generic parameters", 2),
        ("struct S<const N: usize = {\nlet s: &str; s.len()\n}>; fn main() {}", "isn't initialized", 2),
        ("static A: [u32; 1] = vec![1]; fn main() {}", "mismatched types", 1),
        ("const fn f() {\npanic!(123);\n} fn main() {}", "const context", 2),
        ("const fn f() {\npanic!(\"{:?}\", 42);\n} fn main() {}", "non-const formatting", 2),
        ("union U<'a> { short: &'a (), long: &'static () }\nconst A: &() = { let x = (); unsafe { U { short: &x }.long } }; fn main() {}", "dangling reference", 2),
        ("union U { empty: (), value: u32 }\nconst A: [u32; 1] = unsafe { std::mem::transmute([U { empty: () }]) }; fn main() {}", "uninitialized memory", 2),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(message)), "{src} {ds:?}");
    }
    for src in [
        "struct S<'a, const N: usize = { let _: &'static u8; 1 }>(&'a u8); fn main() {}",
        "static A: [u32; 1] = [1]; fn main() {}",
        "const fn f() { panic!(\"plain\"); } fn main() {}",
        "union U { empty: (), value: u32 } const A: [u32; 1] = unsafe { std::mem::transmute([U { value: 1 }]) }; fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn macro_template_names_use_definition_scope() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, message, line) in [
        ("macro_rules! stop { () => {\nbreak 'outside;\n} }\nfn main() { 'outside: loop { stop!(); } }", "undeclared label", 2),
        ("macro_rules! get { () => { self.0 } }\nstruct S(u8); impl S { fn f(&self) -> u8 { get!() } } fn main() {}", "cannot find value", 1),
        ("macro_rules! get { () => (v) }\nfn main() { let v = 3; let _ = get!(); }", "cannot find value", 1),
        ("macro_rules! pat { () => (a) }\nfn main() { let pat!() = 3; let _ = a; }", "cannot find value", 2),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(message)), "{src} {ds:?}");
    }
    for src in [
        "trait Marker {} impl Marker for u32 {} macro_rules! ty { () => (u32) } fn main() { let _: ty!() = 1; }",
        "macro_rules! get { ($x:ident) => ($x) } fn main() { let v = 3; let _ = get!(v); }",
        "fn main() { let v = 3; macro_rules! get { () => (v) } let _ = get!(); }",
        "macro_rules! inner { () => (\"text\") } macro_rules! outer { () => (inner!()) } fn main() { format_args!(outer!()); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn inference_requires_an_owner_before_projecting_a_default_binding() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, line) in [
        ("fn main() {\nlet x = Default::default();\nlet _ = x.0; let _: (i32,) = x; }", 2),
        ("fn main() { let rows = Default::default();\nfor row in &mut rows { for cell in row {\n*cell = 0; } } let _: [[usize; 2]; 2] = rows; }", 3),
        ("use std::marker::PhantomData; struct Tag<T>(PhantomData<T>);\nfn main() { let x = Tag(PhantomData); let _ = || x; }", 2),
        ("struct Tag<T>(T); impl<T> Tag<T> { fn f<U>() {} fn g() {\nSelf::f(); } } fn main() {}", 2),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains("type annotations needed")), "{src} {ds:?}");
    }
    for src in [
        "fn main() { let x = Default::default(); let _: (i32,) = x; let _ = x.0; }",
        "use std::marker::PhantomData; struct Tag<T>(PhantomData<T>); fn main() { let x = Tag(PhantomData); let _: Tag<u8> = x; }",
        "struct Tag<T>(T); impl<T> Tag<T> { fn f<U>() {} fn g() { Self::f::<u8>(); } } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn variadic_declarations_and_definitions_have_distinct_rules() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        (r#"extern "Rust" { fn f(n: i32, ...); } fn main() {}"#, "E0045"),
        (r#"unsafe extern "C" fn f(n: i32, ...) {} fn main() {}"#, "missing pattern"),
        (r#"unsafe extern "C" fn f(n: i32, ap: ...) -> core::ffi::VaList<'static> { ap } fn main() {}"#, "lifetime"),
        (r#"trait T { unsafe extern "C" fn f(&self, ap: ...); } fn bad(_: &dyn T) {} fn main() {}"#, "E0038"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        r#"extern "C" { fn f(n: i32, ap: ...); } fn main() { unsafe { f(1, 2); } }"#,
        r#"macro_rules! eat { ($i:item) => {} } eat!(unsafe extern "C" fn f(n: i32, ...) {}) fn main() {}"#,
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn private_extern_reexports_and_conflicting_inline_attributes() {
    let check = |src: &str| Session::new(Options { edition: 2015, jobs: 1, ..Options::default() }).check(src);
    for (src, line, msg) in [
        ("pub use std as a; fn main() {}", 1, "E0365"),
        ("extern crate core;\npub use core as c; fn main() {}", 2, "E0365"),
        ("#[doc(no_inline)]\n#[doc(inline)] pub extern crate core; fn main() {}", 1, "conflicting"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "pub extern crate core; pub use core as c; fn main() {}",
        "#[doc(inline)] pub extern crate core; #[doc(no_inline)] pub extern crate alloc; fn main() {}",
        "#![allow(pub_use_of_private_extern_crate)] extern crate core; pub use core as c; fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn identifiers_use_nfc_and_unicode_lints_ignore_literal_contents() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for src in [
        "struct Résumé; fn main() { let _ = Re\u{301}sume\u{301}; }",
        "fn f<'K, K>(a: &'K K) {} fn main() {}",
        "#![deny(confusable_idents)] fn main() { let s = \"ｓ\"; /* ｓ */ }",
        "#![deny(mixed_script_confusables)] fn main() { let Α = 1; let γλώσσα = Α; }",
        "const K: i32 = 2; extern crate core; fn main() { let _ = K; }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
    for (src, msg) in [
        ("#![deny(confusable_idents)] const ｓ: i32 = 0;\nfn main() { let s = 1; }", "look alike"),
        ("#![deny(mixed_script_confusables)]\nstruct Αpple; fn main() {}", "Greek"),
        ("#![deny(uncommon_codepoints)]\nconst µ: i32 = 1; fn main() {}", "NFKC"),
        ("\nextern crate ьаг; fn main() {}", "non-ascii"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
}

#[test]
fn rust_2015_statement_and_predicate_boundaries() {
    let check = |src: &str| Session::new(Options { edition: 2015, jobs: 1, ..Options::default() }).check(src);
    for (src, line, msg) in [
        ("fn main() { return as (); loop { return break as (); }\nreturn enum; }", 2, "keyword `enum`"),
        ("type A where for<'a> for<'b> First + ?Second: 'a + Third = u8;\ntype B where T, = u8; fn main() {}", 2, "expected `:`"),
        ("struct S\nwhere\n (): Sized,\n (usize); fn main() {}", 2, "before tuple struct"),
        ("fn first() {}\n//! misplaced\nfn f() {}\n#![cfg(any())]\nfn main() {}", 2, "expected outer doc comment"),
        ("trait T {\n fn f([x,y]: [i32; 2]) {} } fn main() {}", 2, "found `,`"),
        ("fn main() {\n fn nested();\n}", 2, "free function without a body"),
        ("fn main() { match &2 {\n&1..=2 => {}, _ => {} } }", 2, "ambiguous interpretation"),
        ("fn main() { println!(\"{}\", {\n#[rustc_intrinsic] unsafe fn f(); 1 }); }", 2, "declare intrinsics"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "fn main() { match &2 { &1...2 => {}, _ => {} } }",
        "struct S(usize) where (): Sized; fn main() {}",
        "trait T { fn f(x: [i32; 2]); } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
    let ds = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() })
        .check("trait T { fn f([x,y]: [i32; 2]) {} } fn main() {}");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn check_uninstantiated_generic_declarations_and_receiver_limits() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("trait T<X> { fn f<X>(&self); } fn main() {}", "E0403"),
        ("struct S; impl Copy for &'static mut S {} fn main() {}", "E0206"),
        ("fn main() { let _: &dyn Iterator<Item=u8, Item=u8>; }", "E0719"),
        ("fn f<const N: usize>(x: [u8; N]) { match x { [0, 1] => {}, _ => {} } } fn main() {}", "E0308"),
        ("fn f<const N: usize>(x: [u8; N]) { match x { [0, ..] => {}, _ => {} } } fn main() {}", "E0730"),
        ("use std::sync::atomic::AtomicUsize; const A: AtomicUsize = AtomicUsize::new(1); const B: &AtomicUsize = &A; fn main() {}", "E0492"),
        (r#"#![recursion_limit="3"] struct S; impl S { fn m(&self) {} } fn main() { let r = &&&&S; r.m(); }"#, "E0055"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "trait T<X> { fn f<Y>(&self); } fn main() {}",
        "trait Copy {} struct S; impl Copy for &'static mut S {} fn main() {}",
        "fn f<const N: usize>(x: [u8; N]) { match x { [..] => {} } } fn main() {}",
        "fn f<const N: usize>(x: [u8; N]) { let x = [1,2]; match x { [0, ..] => {}, _ => {} } } fn main() {}",
        r#"#![recursion_limit="4"] struct S; impl S { fn m(&self) {} } fn main() { let r = &&&S; r.m(); }"#,
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn constant_pointer_validation_follows_addresses_through_expressions() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("const fn invalid(x: i32) -> &'static i32 { unsafe { std::mem::transmute(&x) } }\nconst X: i32 = *invalid(1); fn main() {}", "dangling"),
        ("use std::ptr::NonNull; const P: NonNull<u8> = NonNull::dangling();\nconst _: () = assert!(1 == *unsafe { P.as_ref() }); fn main() {}", "dangling"),
        ("const fn read(p: *const bool) { unsafe { let _b = *p as u8; } }\nconst _: () = { let n = 2u8; read(&n as *const u8 as *const bool); }; fn main() {}", "invalid 8-bit"),
        ("const _: () = { let x = 0i32; let p = &x as *const i32;\nassert!(!p.wrapping_sub(7).is_null()); }; fn main() {}", "null-ness"),
        ("use std::cell::Cell;\nconst P: *mut i32 = Cell::new(2).as_ptr(); fn main() {}", "dangling"),
        ("trait T {}\nconst R: &dyn T = unsafe { std::mem::transmute((&1u8, &[0usize, 1, 2])) }; fn main() {}", "vtable"),
        ("const _: () = { let x = [1u32,2]; let raw = std::ptr::slice_from_raw_parts(x.as_ptr(), usize::MAX);\nunsafe { let _x = (*raw)[usize::MAX - 1]; } }; fn main() {}", "overflow"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "const _: () = { let x = 0i32; let p = &x as *const i32; assert!(!p.wrapping_byte_add(17).is_null()); }; fn main() {}",
        "const fn read(p: *const bool) { unsafe { let _b = *p as u8; } } const _: () = { let n = 1u8; read(&n as *const u8 as *const bool); }; fn main() {}",
        "const _: () = { let x = 1u8; let p = &x as *const u8; let q = p.wrapping_add(2).wrapping_sub(2); let v = unsafe { *q }; }; fn main() {}",
        "const _: () = { if false { let n = 2u8; let b = unsafe { *(&n as *const u8 as *const bool) }; } }; fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn entry_imports_and_signature_names_follow_their_namespaces() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn main() {\n#[cfg(false)] <() as module>::mac!(); }", "qualified paths"),
        ("trait Foo {}\n#[derive(Foo::Missing)] struct S; fn main() {}", "cannot find"),
        ("// feature(rustc_private)\nextern crate cfg_if; fn main() {}", "rustc_private"),
        ("\nstruct S<const N: u8>(N); fn main() {}", "cannot find type"),
        ("fn main() {\nlet _: Option<impl Send> = None; }", "variable bindings"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    let ds = check("mod inner { pub fn main() {} }");
    assert!(ds.iter().any(|d| d.msg.contains("main")), "{ds:?}");
    for src in [
        "mod inner { pub fn entry() {} } use inner::entry as main;",
        "mod inner { pub fn main() {} } use inner::main;",
        "mod inner { pub fn main() {} } fn main() { inner::main() }",
        "struct N; struct S<const N: u8>(N); fn main() {}",
        "#![feature( rustc_private )] extern crate cfg_if; fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn static_let_promotion_tracks_the_borrowed_place_across_branches() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("use std::cell::Cell; const A: Option<Cell<u8>> = { let mut x = None; if false { x = Some(Cell::new(1)); } x };\nfn main() { let _: &'static _ = &A; }", "temporary value"),
        ("use std::cell::Cell; use std::mem::ManuallyDrop; union U { x: u8, y: ManuallyDrop<Cell<u8>> } const A: U = U { x: 0 };\nfn main() { let _: &'static _ = &A; }", "temporary value"),
        ("const C: () = {\nlet _: &'static _ = &String::new(); }; fn main() {}", "destructor"),
        ("fn main() {\nlet _: &'static _ = &String::new(); }", "temporary value"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "use std::cell::Cell; const A: Option<Cell<u8>> = { let x = None; x }; fn main() { let _: &'static _ = &A; }",
        "use std::cell::Cell; const A: Option<Cell<u8>> = { let x = None; let y = Some(Cell::new(0)); x }; fn main() { let _: &'static _ = &A; }",
        "fn main() { let s = &String::new(); let _ = s.len(); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn foreign_ordinals_and_unbound_trait_qualifiers_are_checked_at_use() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("#[link(name=\"foo\")] extern \"C\" { #[link_name=\"bar\"]\n#[link_ordinal(1)] fn x(); } fn main() {}", "cannot use"),
        ("#[link(name=\"foo\")] extern \"C\" {\n#[link_ordinal(0x1_0000)] fn x(); } fn main() {}", "too large"),
        ("#[link(name=\"foo\")] extern \"C\" {\n#[link_ordinal(7)] fn x(); } fn main() {}", "raw-dylib"),
        ("struct S;\nimpl fmt::Debug for S { fn fmt(&self, _: &mut fmt::Formatter) -> fmt::Result { Ok(()) } } fn main() {}", "module or crate `fmt`"),
        ("\ntype T = <u8 as absent::Trait>::Item; fn main() {}", "module or crate `absent`"),
        ("\nfn f() -> impl Missing<Item = [(); { 4 }]> {} fn main() {}", "cannot find trait"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "mod a { pub trait Test {} } struct S; impl a::Test for S {} fn main() {}",
        "use std::fmt; fn f() -> impl fmt::Debug { 1 } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn configured_impl_blocks_and_renamed_derive_attributes() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("#![deny(unused)]\n#[cfg_attr(false,)] fn f() {} fn main() {}", "does not expand"),
        ("#![deny(unexpected_cfgs)]\n#[cfg(target_arch=\"gnu\")] fn f() {} fn main() {}", "target_env"),
        ("\n#[cfg(crate)] fn f() {} fn main() {}", "malformed"),
        ("use std as derive;\n#[derive(Clone)] struct S; fn main() {}", "cannot determine resolution"),
        ("enum E {\n#[test] V } fn main() {}", "non-macro attribute"),
        ("macro_rules! wrap { () => {\n#[cfg_attr(true, missing)] fn f() {} } }\nwrap!(); fn main() {}", "cannot find attribute"),
        ("fn main() { let _ = cfg_select! {\nfalse => { 1 ++ 2 } _ => { 0 } }; }", "postfix increment"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "struct S; impl S { #![cfg(false)] fn method() -> bool { false } } impl S { fn method() -> bool { true } } fn main() { assert!(S::method()); }",
        "use derive as copy_impls; #[copy_impls(Clone, Copy)] struct S; fn main() { let _ = S.clone(); }",
        "#![allow(unused_attributes)] #[cfg_attr(false,)] fn f() {} fn main() {}",
        "fn main() { let _ = cfg_select! { false => { stringify!(x++) } _ => { 0 } }; }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn pattern_type_context_and_range_endpoint_lints() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("#![deny(non_contiguous_range_endpoints)]\nfn main() { match 0u8 { 1..4 => (), 5..=10 => (), _ => () } }", "one apart"),
        ("#![deny(overlapping_range_endpoints)]\nfn main() { match 0i8 { -4..=0 => (), 0..=3 => (), _ => () } }", "overlap"),
        ("union U { x: u8, b: bool }\nfn main() { unsafe { match (U { x: 1 }) { U { b: true } => (), U { x: 1.. } => () } } }", "not covered"),
        ("#[derive(PartialEq)] struct S<const N: usize>; impl<const N: usize> S<N> { const A: Self = S; }\nfn f<const N: usize>(x: S<N>) { match x { <S<N>>::A => (), _ => () } } fn main() {}", "generic parameters"),
        ("\nfn f() where &str: {} fn main() {}", "explicit lifetime"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "#![deny(non_contiguous_range_endpoints)] fn main() { match 0u8 { 1..4 => (), 4 => (), 5..=10 => (), _ => () } }",
        "#![deny(overlapping_range_endpoints)] fn main() { match 0u8 { 1..4 => (), 4..=10 => (), _ => () } }",
        "trait Zero { const Z: Self; } impl Zero for i32 { const Z: Self = 0; } fn main() { match 1 { Zero::Z..=1 => (), _ => () } }",
        "union U { x: u8, b: bool } fn main() { unsafe { match (U { x: 1 }) { U { b: true } => (), U { b: false } => (), U { x: 1.. } => () } } }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn lexical_scopes_and_macro_generated_module_roots() {
    let check = |src: &str| Session::new(Options { edition: 2018, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn f<T>() {\nuse T as _; } fn main() {}", "imports cannot refer"),
        ("struct S; impl S { fn f(self) {\nlet self = S; } } fn main() {}", "found local variable"),
        ("fn f() { 'outside: loop { fn g() { loop {\nbreak 'outside; } } } } fn main() {}", "unreachable label"),
        ("fn f() { fn outer() {} mod m { fn inner() {\nouter(); } } } fn main() {}", "cannot find function"),
        ("fn main() { const {\n#![path = absent!()] } }", "cannot find macro"),
        ("\nuse std::absent::{a,b}; fn main() {}", "unresolved import"),
        ("macro_rules! m { () => { mod std { pub struct io; } } }\nuse std::io;\nm!(); fn main() {}", "ambiguous"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "use std::io; mod std { pub struct io; } fn main() {}",
        "fn f() { fn g() {} mod m { fn h() {} } g() } fn main() {}",
        "fn main() { 'outer: loop { loop { break 'outer; } } }",
        "use std::collections::{BTreeMap,HashSet}; fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn lint_levels_use_effective_visibility_and_the_written_argument() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("#![deny(let_underscore_drop)] async fn f() {}\nfn main() { let _ = f(); }", "non-binding let"),
        ("#![deny(named_arguments_used_positionally)]\nfn main() { println!(\"{:?}\", thing=3); }", "not used by name"),
        ("use std::mem::offset_of; struct S { v: [i32] }\nfn main() { offset_of!(S,v); }", "size for values"),
        ("#![deny(dead_code)] fn main() { let _ = m::S { x: 0 }; }\nmod m { pub struct S { pub x: u8 } }", "never read"),
        ("#![deny(dead_code)] fn main() {}\nmod m { pub fn main() {} }", "never used"),
        ("#![crate_type=\"lib\"]\nthread_local! { #[rustc_align_static(16)] static X: u8 = 0; }", "experimental"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "#![deny(let_underscore_drop)] fn main() { let _ = 123; }",
        "#![deny(named_arguments_used_positionally)] fn main() { println!(\"{thing:?}\", thing=3); }",
        "#![deny(dead_code)] fn main() { let s = m::S { x: 0 }; let _ = s.x; } mod m { pub struct S { pub x: u8 } }",
        "#![deny(dead_code)] fn main() { f(); } fn f() { g(); } fn g() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn pointer_receivers_of_bounds_and_methods_of_one_name() {
    let check = |source: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    let first = |source: &str| check(source).first().map(|d| (d.line, d.col, d.msg.clone()));
    // (E0599: a method whose receiver is a pointer of Self, `self: Box<Self>`, called on a type parameter or a
    // reference to one, whose probe steps are T, &T and &mut T)
    for (source, line, col, ty) in [
        ("trait Foo { fn m(self: Box<Self>); }\nfn foo<T: Foo>(a: T) { a.m(); }\nfn main() {}\n", 2, 26, "type parameter `T`"),
        ("use std::sync::Arc;\ntrait Bar { fn m(self: Arc<Self>); }\nfn bar(b: impl Bar) { b.m(); }\nfn main() {}\n", 3, 25, "type parameter `impl Bar`"),
        ("trait Foo { fn m(self: &Box<Self>) -> u8; }\nfn foo<T: Foo>(a: &T) -> u8 { a.m() }\nfn main() {}\n", 2, 33, "reference `&T`"),
        ("use std::rc::Rc;\ntrait Base { fn m(self: Rc<Self>) -> u8; }\nstruct W<T>(T);\nimpl<T: Base> W<T> { fn k(&self) -> u8 { self.0.m() } }\nfn main() {}\n", 4, 49, "type parameter `T`"),
    ] {
        assert_eq!(first(source), Some((line, col, format!("no method named `m` found for {ty} in the current scope (E0599)"))), "{source}");
    }
    // (beside a method of the name of another bound, by value or by reference, the call is that one's; through the
    // pointer, the pointer's)
    let traits = "trait Foo { fn m(self: Box<Self>) -> u8; }\ntrait Bar { fn m(&self) -> u8; }\n";
    for body in [
        "fn f<T: Foo + Bar>(a: T) -> u8 { a.m() }",
        "fn f<T: Foo + Bar>(a: &T) -> u8 { a.m() }",
        "fn f<T: Foo + Bar>(a: &&T) -> u8 { a.m() }",
        "fn f<T: Bar + Foo>(a: Box<T>) -> u8 { Bar::m(&*a) + a.m() }",
        "struct W<T>(T);\nimpl<T: Foo + Bar> W<T> { fn f(&self) -> u8 { self.0.m() } }",
        "struct W<T>(Vec<T>);\nimpl<T: Foo + Bar> W<T> { fn f(&self) -> u32 { self.0.iter().map(|x| x.m() as u32).sum() } }",
    ] {
        let source = format!("{traits}{body}\nfn main() {{}}\n");
        assert!(check(&source).is_empty(), "{source}: {:?}", check(&source));
    }
}

#[test]
fn restricted_imports_and_exported_macro_origins() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("mod a { pub use self as this; } fn main() {}", "only public within"),
        ("struct S; mod a { use ::super::S; } fn main() {}", "global paths cannot"),
        ("macro_rules! pass { ($i:item) => { $i }; }\npass! { #[macro_export] macro_rules! a { () => {} } }\n#[macro_export] macro_rules! a { () => {} } fn main() {}", "defined multiple times"),
        ("macro_rules! def { () => { #[macro_export] macro_rules! f { () => {} } }; } def!(); mod m { use crate::f; } fn main() {}", "absolute paths"),
        ("macro_rules! pass { ($($t:tt)*) => { $($t)* }; } struct S; impl S { pass! { pub(super) fn f() {} } } fn main() {}", "too many leading"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "pub mod a { pub use self as this; } fn main() {}",
        "struct S; mod a { use super::S; } fn main() {}",
        "macro_rules! pass { ($($t:tt)*) => { $($t)* }; } mod m { struct S; impl S { pass! { pub(super) fn f() {} } } } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn enum_layout_and_associated_item_checks() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, message) in [
        ("enum E { X=2, Y() } fn main() {}", "repr(inttype)"),
        ("#[repr(u16)] enum E { V = -1 } fn main() {}", "cannot apply unary"),
        ("struct W<T>(T); type A = W<S>; struct S(W<A>); fn main() {}", "infinite size"),
        ("#![deny(variant_size_differences)]\nenum E { A(u8), B([u8; 40]) } fn main() {}", "three times larger"),
        ("enum E { X } trait T { type X; fn f() -> Self::X; } impl T for E { type X=u8; fn f() -> Self::X { 1 } } fn main() {}", "ambiguous associated item"),
        ("fn f() -> Result<u32, !> { Ok(1) } fn main() { let Ok(x) = &f(); }", "refutable pattern"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(message)), "{src} {ds:?}");
    }
    for src in [
        "#[repr(i16)] enum E { X=-2, Y() } fn main() {}",
        "enum E { X = (|_: u8| {}, 3).1 } fn main() {}",
        "struct W<T>(T); type A = W<Box<S>>; struct S(W<A>); fn main() {}",
        "#![deny(variant_size_differences)]\nenum E { A(u8), B([u8; 3]) } fn main() {}",
        "enum E { X } trait T { type X; fn f() -> Self::X; } impl T for E { type X=u8; fn f() -> <Self as T>::X { 1 } } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn formatting_imports_and_numeric_count_arguments() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for import in ["", "use std::io::Write;", "fn elsewhere() { use std::fmt::Write; }"] {
        let src = format!("{import}\nfn main() {{ let mut s=String::new(); let _=write!(s, \"hi\"); }}");
        let ds = check(&src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("cannot write into")), "{src} {ds:?}");
    }
    for src in [
        "fn emit<W: std::fmt::Write>(mut w: W) -> std::fmt::Result { write!(w, \"ok\") } fn main() { emit(&mut String::new()).unwrap(); }",
        "fn main() { use std::fmt::Write as _; let mut s=String::new(); let _=write!(s, \"hi\"); }",
        "fn main() { let width=5; println!(\"{:0$}\", w=width); }",
        "fn main() { let n=2; println!(\"{:.1$}\", 1.23, n); }",
        "use std::collections::HashMap; fn f(m: HashMap<String, u32>) { println!(\"{}\", m[\"key\"]); } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn public_interfaces_and_lint_scopes() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("#![deny(deprecated)]\n#[deprecated] pub mod old { pub struct Foo; } use old::Foo; fn main(){}", "deprecated unit struct"),
        ("#![deny(deprecated)]\nmod m { #[deprecated] type Old=u8; struct New(Old); } fn main(){}", "deprecated type alias"),
        ("#![deny(unsafe_op_in_unsafe_fn)]\nunsafe fn a(){} unsafe fn b(){a();} fn main(){}", "requires unsafe"),
        ("#![deny(unnecessary_transmutes)]\nfn f(x:u32)->[u8;4]{ unsafe { std::mem::transmute(x) } } fn main(){}", "unnecessary transmute"),
        ("#![deny(unnameable_types)]\nmod m { pub struct S; } pub trait T<X>{} impl T<m::S> for i32{} fn main(){}", "cannot be named"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "#![deny(deprecated)]\n#[deprecated] mod m { type A=u8; struct B(A); } fn main(){}",
        "#![deny(non_snake_case)]\nfn main() {\n    #[allow(non_snake_case)]\n    let FOOBAR: () = {\n        fn SYLADEX() {}\n    };\n}\n",
        "#![deny(rust_2024_compatibility)]\nunsafe fn a(){} unsafe fn b(){unsafe {a();}} fn main(){}",
        "#![deny(unnecessary_transmutes)]\n#[allow(unnecessary_transmutes)] fn f(x:u32)->[u8;4]{ unsafe {std::mem::transmute(x)} } fn main(){}",
        "#![deny(unnameable_types)]\npub mod m { pub struct S; } pub trait T<X>{} impl T<m::S> for i32{} fn main(){}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}
#[test]
fn invalid_expression_forms_and_storage_limits() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn main() { let a=1; if a<-2 {} }", "unexpected token"),
        ("fn main() { let true = true || false else {return}; }", "directly assigned"),
        ("fn f(){} fn main() { let _: &fn() = &f; }", "fn item"),
        ("fn main() { &panic!() }", "mismatched types"),
        ("fn main() { let _ = i8::checked_sub::<true>(1,2); }", "generic arguments"),
        ("#[repr(u8)] enum E { A()=1, B } fn main(){let _=E::A() as u8;}", "non-primitive cast"),
        ("extern \"cmse-nonsecure-entry\" fn f() {} fn main() {}", "supported ABI"),
        ("const N:usize=1<<61; struct S([u8; N]); const _: &[S] = &[]; fn main() {}", "too big"),
        ("const N:usize=1<<60; extern \"C\" { static X: [u16; N]; } fn main() {}", "extern static is too large"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "fn main() { let a=1; if a < -2 {} let true = (true || false) else {return}; }",
        "fn f(){} fn main() { let _x = &f; let _: &fn() = &(f as fn()); }",
        "#[repr(u8)] enum E { A(), B=1 } fn main(){let _=E::A() as u8;}",
        "const N:usize=(1<<61)-1; extern \"C\" { static X: [u8; N]; } fn main() {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn syntax_checks_before_cfg_and_after_parameter_attributes() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn main(){ match 2 { 1...3 => {}, _ => {} } }", "range patterns"),
        ("trait T { fn f(#[allow(unused)] i32); } fn main(){}", "parameter name"),
        ("fn f(x: &dyn Fn<(), Output=()>){} fn main(){}", "Fn`-family"),
        ("struct S {} const Z:S=S(1); fn main(){}", "tuple struct or tuple variant"),
        ("#[cfg(false)] fn f(){let _ = static || {}; } fn main(){}", "coroutine syntax"),
        ("fn main(){#[cfg(false)] { let _ = &&let Some(x) = Some(1); }}", "found `let`"),
        ("#![deny(improper_ctypes)]\nunion U { x:u8 } extern \"C\" { static X: U; } fn main(){}", "not FFI-safe"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "fn main(){ match 2 { 1..=3 => {}, _ => {} } }",
        "trait T { fn f(#[allow(unused)] x:i32); } fn main(){}",
        "struct S(u8); const Z:S=S(1); fn main(){}",
        "#![deny(improper_ctypes)]\n#[repr(C)] union U { x:u8 } extern \"C\" { static X: U; } fn main(){}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn standalone_extern_errors_precede_dependent_imports() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check("\nextern crate absent;\nuse absent::Thing;\nfn main(){}");
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("E0463")), "{ds:?}");
    let ds = check("#![deny(unused_extern_crates)]\nextern crate core;\nfn main(){}");
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("unused extern crate")), "{ds:?}");
    let ds = check("#[cfg(false)] extern crate absent;\nextern crate alloc; fn main(){}");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn template_identifier_errors_and_method_lookup_order() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check("macro_rules! m { () => {\nstruct $crate {}\n} }\nm!(); fn main(){}");
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("reserved identifier")), "{ds:?}");
    let ds = check("use std::borrow::Borrow; struct A; impl A {fn borrow(&mut self, _:u8){}} fn main(){let mut a=A; a.borrow(1);}");
    assert!(ds.iter().any(|d| d.msg.contains("E0061")), "{ds:?}");
    let ds = check("fn main(){let v=vec![1u8]; Vec::contains(&v, &1);}");
    assert!(ds.iter().any(|d| d.msg.contains("E0599")), "{ds:?}");
    for src in [
        "fn f(){} macro_rules! m { () => { $crate::f() } } fn main(){ m!(); }",
        "struct A; impl A {fn borrow(&mut self, _:u8){}} fn main(){let mut a=A; a.borrow(1);}",
        "fn main(){let v=vec![1u8]; v.contains(&1);}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn annotated_and_inferred_aggregate_coercions() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn main(){ let x=(&[1u8],); let _:(&[u8],)=x; }", "mismatched types"),
        ("fn f(_:Option<&[u8]>){ } fn main(){let x=Some(&[1u8]);f(x);}", "mismatched types"),
        ("struct X<T>(T); impl X<bool> {const C:X<u32> = Self(1);} fn main(){}", "mismatched types"),
        ("struct A(i32); impl Drop for A {fn drop(&mut self){}} union U {a:A} fn main(){}", "field must implement"),
        ("fn main(){let a:core::range::Range<u8> = 1..2;}", "mismatched types"),
        ("#[link(name=\"m\",modifiers=\"+bundle\",modifiers=\"-bundle\")] extern \"C\" {} fn main(){}", "malformed"),
        ("extern \"C\" {\nfn foo()\n}\nfn main(){}", "expected `;`"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "fn main(){let x:(&[u8],)=(&[1u8],); let _:(&[u8],)=x;}",
        "fn f(_:Option<&[u8]>){} fn main(){f(Some(&[1u8]));}",
        "fn main(){let union=1; let _=union as u8;}",
        "fn main(){let f=|#[allow(unused)] x:i32| 1; f(2);}",
        "struct X<T>(T); impl X<bool> {const C:X<bool> = Self(true);} fn main(){}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn forwarded_items_private_aliases_and_parametric_fields() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for src in [
        "macro_rules! swallow { ($i:tt) => {} } macro_rules! pass { ($i:item) => { swallow!{$i} } } pass!(fn foo(){}) fn main(){}",
        "macro_rules! m { () => { macro_rules! f { () => {} } use f as alias; } } m!{} use alias as call; call!{} fn main(){}",
        "struct S{a:i32} fn get(s:&S)->i32{s.a} fn main(){ get(&S{a:1}); }",
        "fn foo<T>(_:T,_:T){} fn main(){foo([1],[2]);}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
    for (src, msg) in [
        ("struct S{a:i32} fn get<T>(s:&T)->i32{s.a} fn main(){get(&S{a:1});}", "no field"),
        ("fn foo<T>(_:T,_:T){} fn test<X,Y>(x:X,y:Y){foo([x],Some(y));} fn main(){}", "mismatched types"),
        ("mod m {thread_local!(static X:u32=1);} fn main(){m::X.with(|_|());}", "private"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
}

#[test]
fn inner_dyn_drop_deny_does_not_leak_to_preceding_functions() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = "#![allow(dyn_drop)]\nfn allowed(_:Box<dyn Drop>) {}\nstruct S;\nimpl S { #![deny(dyn_drop)]\n fn denied(_:Box<dyn Drop>) {}\n}\nfn main() {}";
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 5 && d.msg.contains("drop glue")), "{ds:?}");
}

#[test]
fn uninstantiated_loops_reference_impls_and_constructor_values() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn hello<Q>() -> Vec<Q> { Vec::<Q>::mew() } fn main(){}", "no associated function"),
        ("trait T {fn f(&self,_:()){None::<()>.map(Self::f);}} fn main(){}", "function is expected"),
        ("fn f<const N:usize>()->[u8;N]{loop{break;}} fn main(){}", "mismatched types"),
        ("fn main(){[();{while true{break 1;} 2}];}", "break` with value"),
        ("fn main(){let mut x=Default::default();x.0;x=1;}", "type annotations needed"),
        ("struct X; impl Clone for &mut X { fn clone(&self)->Self{loop{}} } fn main(){}", "both positive and negative"),
        ("struct S();struct W<T>{x:T} impl S{fn f(&self){}} fn main(){W{x:S}.x.f();}", "no method"),
        ("enum S{V()} struct W<T>{x:T} impl S{fn f(&self){}} fn main(){W{x:S::V}.x.f();}", "no method"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "struct S();struct W<T>{x:T} fn main(){let w=W{x:S};let _:S=(w.x)();}",
        "enum S{V()} struct W<T>{x:T} fn main(){let w=W{x:S::V};let _:S=(w.x)();}",
        "fn main(){while false{let _:u8=loop{break 1;};}}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn constant_initializers_and_expansions_point_to_the_original_expression() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, line, msg) in [
        ("const N:usize=1 && 2;\nconst A:[u8;N]=[];fn main(){}", 1, "mismatched types"),
        ("const N:(usize,)=5usize << 64;\nconst A:[u8;N.0]=[];fn main(){}", 1, "mismatched types"),
        ("struct S{\nx:[u8;std::mem::size_of::<S>()]} fn main(){}", 2, "cycle detected"),
        ("const A:[u8;2]={\n1,2};fn main(){}", 1, "block expression"),
        ("fn main() {\n    enum E {\n        A = assert_eq!(0, 0),\n    }\n}", 3, "mismatched types"),
        ("const A:()={\nlet a=[1u8;1<<47];\n};fn main(){}", 2, "allocation limit"),
        ("extern \"C\"{\nthread_local!{\nstatic X:u32=0;\n}\n}fn main(){}", 3, "incorrect `static`"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(msg)), "{src} {ds:?}");
    }
    let ds = check("thread_local!{\nstatic A:u32=0;\nstatic B:u32=1;\n}\nfn main(){ A.with(|_|());B.with(|_|()); }");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn item_fragments_and_array_length_metavariables() {
    for (source, msg) in [
        ("macro_rules! m{($i:item)=>{}} m!{trait T{fn f(c self);}} fn main(){}", "found keyword `self`"),
        ("macro_rules! m{($t:ty)=>{struct S([u8;$t]);}} m!(String);fn main(){}", "expected expression"),
    ] {
        let ds = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{source} {ds:?}");
    }
}

#[test]
fn cli_inferred_crate_names_and_private_test_dispatch() {
    let dir = std::env::temp_dir().join(format!("zust-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cli = || std::process::Command::new(env!("CARGO_BIN_EXE_zustc"));
    let f = dir.join("bad-name$.rs");
    std::fs::write(&f, "fn main(){}").unwrap();
    let out = cli().arg("check").arg(&f).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid character '$' in crate name: `bad_name$`"));
    std::fs::write(&f, "#![crate_name=\"good\"]\nfn main(){}").unwrap();
    assert!(cli().arg("check").arg(&f).status().unwrap().success());
    let f = dir.join("tests.rs");
    std::fs::write(&f, "mod m { #[test] fn test_me(){} }").unwrap();
    assert!(cli().args(["check","--test"]).arg(&f).status().unwrap().success());
    std::fs::write(&f, "#![deny(unused_attributes)]\nmod child;fn main(){}").unwrap();
    std::fs::write(dir.join("child.rs"), "#![crate_name=\"inner\"]").unwrap();
    let out = cli().arg("check").arg(&f).output().unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert!(String::from_utf8_lossy(&out.stderr).contains("can only be used at the crate root"));
}

#[test]
fn unsized_results_array_comparisons_and_callable_kinds() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn main(){let _=&[0u8]==[0u8];}", "can't compare"),
        ("fn main(){assert_eq!([1u8;2],b\"aa\");}", "can't compare"),
        ("trait A{const C:[u8];} fn f<T:A>(){let _=[T::C;2];} fn main(){}", "size for values"),
        ("trait A{fn f(&self)->[u8];} fn g(x:&dyn A){let _=x.f();} fn main(){}", "cannot move"),
        ("fn f()->Box<dyn Fn()->Vec<u8>>{let v=vec![1u8];let c=move ||{v};Box::new(c)} fn main(){}", "FnOnce"),
        ("fn a(){} fn b(){} fn main(){let mut v=vec![];v.push(a);v.push(b);}", "different fn items"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "fn main(){let a=[1u8;2]; let b=[2u8;2]; let _=a==b; let _=&a==&b;}",
        "trait A{fn f(&self)->&[u8];} fn g(x:&dyn A){let _=x.f();} fn main(){}",
        "fn a(){} fn b(){} fn main(){let mut v:Vec<fn()>=vec![];v.push(a);v.push(b);}",
        "fn f()->Box<dyn FnOnce()->Vec<u8>>{let v=vec![1u8];let c=move ||{v};Box::new(c)} fn main(){}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn report_missing_impl_types_and_invalid_calls_at_their_source() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn main(){struct X; impl Iterator for X{fn next(&mut self)->Option<u8>{None}}}", "missing: `Item`"),
        ("fn main(){use std::ops::Deref;struct X;impl Deref for X{fn deref(&self)->i8{0}}}", "missing: `Target`"),
        ("trait T{type A;} impl T for (){} struct S{a:<() as T>::A} fn main(){}", "missing: `A`"),
        ("mod m{pub struct S<T>(pub T);} fn main(){m::<u8>::S(0);}", "not allowed on module"),
        ("fn main(){let f=|_,_|(); f(f);}", "takes 2 arguments"),
        ("fn main(){main(foo）;}", "unknown start of token"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "mod m{pub struct S<T>(pub T);} fn main(){m::S::<u8>(0);}",
        "trait Iterator{fn step(&self);} struct S; impl Iterator for S{fn step(&self){}} fn main(){}",
        "fn main(){let f=|x:u8| x; f(1);}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn constant_patterns_and_calls_preserve_their_declared_types() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("const C:[u8;1]=[2];fn main(){match &[2u8]{C=>(),_=>()}}", "mismatched types"),
        ("use std::mem::{ManuallyDrop,transmute};const C:ManuallyDrop<&i32>=unsafe{transmute(4_usize)};fn main(){if let C=C{}}", "dangling reference"),
        ("fn g(_:i32)->u8{1} fn f()->!{g(panic!())} fn main(){}", "mismatched types"),
        ("struct S<T:?Sized>(Box<T>);impl<T:?Sized> S<T>{fn f(x:&T)->&i32{unsafe{std::mem::transmute(x)}}} fn main(){}", "E0512"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "const C:[u8;1]=[2];fn main(){match &[2u8]{&C=>(),_=>()}}",
        "struct S<T:?Sized>(Box<T>);impl<T:?Sized> S<T>{fn f(x:&T)->&i32 where T:Sized{unsafe{std::mem::transmute(x)}}}fn main(){}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
    let mut session = Session::new(Options { test: true, jobs: 1, ..Options::default() });
    let ds = session.check(&zustc::test_harness::apply("#[test]\nfn fails()->Result<f32,()>{Ok(1.0)}"));
    assert!(ds.iter().any(|d| d.msg.contains("Termination")), "{ds:?}");
}

#[test]
fn local_types_resolve_before_patterns_and_conversions() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, msg) in [
        ("fn main(){const _: Range = 0..1;}", "cannot find type `Range`"),
        ("enum A{B} fn main(){let _:Vec<A:B>=A::B;}", "cannot find trait `B`"),
        ("mod m{pub struct item;}fn main(){let item=5;use m::item;}", "mismatched types"),
        ("trait T:Sized{fn f(&self){let _=*self as &dyn std::fmt::Debug;}}fn main(){}", "non-primitive cast"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src} {ds:?}");
    }
    for src in [
        "use std::ops::Range;fn main(){const _:Range<i32>=0..1;}",
        "struct Range;fn main(){const _:Range=Range;}",
        "mod m{pub struct item;}fn main(){let item=5;let _=item+1;}",
        "trait T:std::fmt::Debug+Sized{fn f(&self){let _=self as &dyn std::fmt::Debug;}}fn main(){}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn method_self_bounds_refine_only_the_blanket_impl_receiver() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
        struct Pair<T,U>(T,U);
        impl<T,U> Pair<T,U> { fn new(t:T, u:U) -> Self { Pair(t,u) } }
        trait Join { fn join<U>(self, other:U) -> Pair<Self,U> where Self:Sized; }
        impl<T> Join for T where T:?Sized {
            fn join<U>(self, other:U) -> Pair<Self,U> where Self:Sized {
                Pair::new(self,other)
            }
        }
        fn main() {}
    "#;
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    let ds = check("struct S<T:?Sized>(Box<T>); impl<T:?Sized>S<T>{fn f(x:&T)->&i32 where Self:Sized{unsafe{std::mem::transmute(x)}}} fn main(){}");
    assert!(ds.iter().any(|d| d.msg.contains("E0512")), "{ds:?}");
}

#[test]
fn fmt_of_a_type_whose_own_fmt_is_another_fmt_traits() {
    let check = |source: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    // (E0034: Pointer (or LowerHex) in scope beside Display or Debug, imported or the trait of the impl the call is in:
    // an Rc's, an Arc's and a program's type's `fmt` of the one and the other)
    for (source, line, col) in [
        ("use std::fmt::{self, Display, Pointer};\nuse std::rc::Rc;\nstruct S;\nimpl fmt::Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\nstruct D(Rc<S>);\nimpl fmt::Debug for D {\n    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {\n        self.0.fmt(f)\n    }\n}\nfn main() {}\n", 8, 16),
        ("use std::fmt::{self, Pointer};\nuse std::sync::Arc;\nstruct S;\nimpl fmt::Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\nstruct D(Arc<S>);\nimpl fmt::Display for D {\n    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {\n        let r = &self.0;\n        r.fmt(f)\n    }\n}\nfn main() {}\n", 9, 11),
        ("use std::fmt::{self, Display, LowerHex};\nstruct S;\nimpl fmt::Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\nimpl fmt::LowerHex for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"h\") } }\nfn show(s: &S, f: &mut fmt::Formatter) -> fmt::Result {\n    s.fmt(f)\n}\nfn main() {}\n", 6, 7),
        // (LowerHex imported in the call's own module, a submodule)
        ("mod b {\n    use std::fmt;\n    pub struct B;\n    impl fmt::Debug for B { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"b\") } }\n    impl fmt::LowerHex for B { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"h\") } }\n}\nmod c {\n    use std::fmt::{self, LowerHex};\n    pub struct D(pub crate::b::B);\n    impl fmt::Debug for D {\n        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {\n            self.0.fmt(f)\n        }\n    }\n}\nfn main() {}\n", 12, 20),
    ] {
        let first = check(source).first().map(|d| (d.line, d.col, d.msg.clone()));
        assert_eq!(first, Some((line, col, "multiple applicable items in scope (E0034)".to_string())), "{source}");
    }
    // (without them in scope, the Rc's `fmt` of `impl Pointer` and a type's of `impl LowerHex` / `impl Pointer` are not
    // the call's: Display's or Debug's, by the bound of the Rc's T in a generic impl; a fmt trait of the type's own
    // impl in scope beside one out of scope, that one)
    for source in [
        "use std::fmt;\nuse std::rc::Rc;\nstruct S;\nimpl fmt::Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\nstruct D(Rc<S>);\nimpl fmt::Display for D { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) } }\nfn main() {}\n",
        "use std::fmt::{self, Pointer};\nuse std::rc::Rc;\nstruct S;\nfn show(r: &Rc<S>, f: &mut fmt::Formatter) -> fmt::Result { r.fmt(f) }\nfn main() {}\n",
        "use std::fmt;\nuse std::rc::Rc;\nstruct H<T>(Rc<T>);\nimpl<T: fmt::Debug> fmt::Display for H<T> { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) } }\nfn main() {}\n",
        "use std::fmt::{self, Display};\nstruct S;\nimpl fmt::Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\nimpl fmt::LowerHex for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"h\") } }\nimpl fmt::Pointer for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"p\") } }\nfn show(s: &S, f: &mut fmt::Formatter) -> fmt::Result { s.fmt(f) }\nfn main() {}\n",
        "use std::fmt;\nstruct S;\nimpl fmt::Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\nimpl fmt::LowerHex for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"h\") } }\nimpl fmt::Pointer for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"p\") } }\nstruct X(S);\nimpl fmt::LowerHex for X { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) } }\nfn main() {}\n",
        // (LowerHex imported in another module only, as a dependency's `use core::fmt::{LowerHex, UpperHex};` beside
        // h2's `self.0.fmt(f)` of a Bytes in an `impl fmt::Debug`: not in scope at the call)
        "mod b {\n    use std::fmt::{self, LowerHex};\n    pub struct B;\n    impl fmt::Debug for B { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"b\") } }\n    impl LowerHex for B { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"h\") } }\n}\nuse std::fmt;\nstruct D(b::B);\nimpl fmt::Debug for D { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) } }\nfn main() {}\n",
    ] {
        assert!(check(source).is_empty(), "{source}: {:?}", check(source));
    }
}

#[test]
fn a_projection_the_drop_of_a_value_reaches_that_does_not_normalize() {
    let check = |source: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(source);
    // (E0277 of rustc's drop check (dropck-only-error): `S<U::AuthnBackend>`'s field `<<B as AuthnBackend>::User as
    // AuthUser>::Id` normalizes to `<U as AuthUser>::Id`, and U is no AuthUser. At the parameter's pattern, the result's
    // type, the `let`'s pattern; "in" the type where its size depends on the projection, at the type)
    for (source, line, col, msg) in [
        ("pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn run<U: Authz>(auth: S<U::AuthnBackend>) {}\nfn main() {}\n", 5, 22, "the trait bound `U: AuthUser` is not satisfied (E0277)"),
        ("pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn make<U: Authz>() -> S<U::AuthnBackend> { todo!() }\nfn main() {}\n", 5, 28, "the trait bound `U: AuthUser` is not satisfied (E0277)"),
        ("pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn local<U: Authz>() {\n    let a: Option<S<U::AuthnBackend>> = None;\n}\nfn main() {}\n", 6, 9, "the trait bound `U: AuthUser` is not satisfied (E0277)"),
        ("pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn many<U: Authz>(mut v: Vec<S<U::AuthnBackend>>) { v.clear(); }\nfn main() {}\n", 5, 23, "the trait bound `U: AuthUser` is not satisfied (E0277)"),
        ("pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub enum E<B: AuthnBackend> { Id(<<B as AuthnBackend>::User as AuthUser>::Id), None }\npub fn run<U: Authz>(e: E<U::AuthnBackend>) {}\nfn main() {}\n", 5, 22, "the trait bound `U: AuthUser` is not satisfied (E0277)"),
        ("pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct T<B: AuthnBackend> { id: <<B as AuthnBackend>::User as AuthUser>::Id }\npub fn run<U: Authz>(t: T<U::AuthnBackend>) {}\nfn main() {}\n", 5, 25, "the trait bound `U: AuthUser` is not satisfied in `T<<U as Authz>::AuthnBackend>` (E0277)"),
    ] {
        let first = check(source).first().map(|d| (d.line, d.col, d.msg.clone()));
        assert_eq!(first, Some((line, col, msg.to_string())), "{source}");
    }
    // (what rustc accepts: the value behind a reference; U an AuthUser by its bounds, a supertrait, an impl's where
    // clause, a blanket impl, a where clause of the projection; a drop that does not reach the field (a Weak, a
    // ManuallyDrop, an empty array, a fn pointer, a raw pointer); the struct's own parameter, whose bound gives it)
    for source in [
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn run<U: Authz>(auth: &S<U::AuthnBackend>) {}\nfn main() {}\n",
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn run<U: Authz + AuthUser>(auth: S<U::AuthnBackend>) {}\nfn main() {}\n",
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub trait Both: Authz + AuthUser {}\npub fn run<U: Both>(auth: S<U::AuthnBackend>) {}\nfn main() {}\n",
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub struct Q<U>(U);\nimpl<U: Authz> Q<U> where U: AuthUser { pub fn run(self, auth: S<U::AuthnBackend>) {} }\nfn main() {}\n",
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\nimpl<T> AuthUser for T { type Id = u8; }\npub fn run<U: Authz>(auth: S<U::AuthnBackend>) {}\nfn main() {}\n",
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn run<U: Authz>(auth: S<U::AuthnBackend>) where <U::AuthnBackend as AuthnBackend>::User: AuthUser {}\nfn main() {}\n",
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn run<U: Authz>(a: std::rc::Weak<S<U::AuthnBackend>>, b: std::mem::ManuallyDrop<S<U::AuthnBackend>>, c: [S<U::AuthnBackend>; 0], d: fn(S<U::AuthnBackend>), e: *const S<U::AuthnBackend>) {}\nfn main() {}\n",
        "pub trait AuthUser { type Id; }\npub trait AuthnBackend { type User: AuthUser; }\npub trait Authz: Sized { type AuthnBackend: AuthnBackend<User = Self>; }\npub struct S<B: AuthnBackend> { data: Option<<<B as AuthnBackend>::User as AuthUser>::Id> }\npub fn run<B: AuthnBackend>(auth: S<B>) {}\nfn main() {}\n",
    ] {
        let ds = check(source);
        assert!(ds.is_empty(), "{source}: {ds:?}");
    }
}

#[test]
fn imports_of_the_prelude_a_cycle_and_a_relative_path_of_2018() {
    let check = |edition: u16, source: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    // (redundant_imports, denied: an import of a trait of the edition's prelude that the program uses, by its name or
    // its method's; E0603: a private single import that shadows a glob, named through the import being checked
    // (issue-55884-2); E0432: a 2018 relative path from a module that has no such name, of a module of the crate root)
    for (edition, source, line, col, msg) in [
        (2021, "#![deny(redundant_imports)]\nuse std::convert::TryFrom;\nfn main() { let _ = u8::try_from(3u32); }\n", 2, 5, "the item `TryFrom` is imported redundantly"),
        (2018, "#![deny(redundant_imports)]\nfn main() {\n    use std::convert::{AsMut, Into};\n    let _a: u32 = (5u8).into();\n}\n", 3, 31, "the item `Into` is imported redundantly"),
        (2015, "mod options {\n    pub struct ParseOptions {}\n}\nmod parser {\n    pub use options::*;\n    #[allow(hidden_glob_reexports)]\n    use ParseOptions;\n}\npub use parser::ParseOptions;\nfn main() {}\n", 9, 17, "struct import `ParseOptions` is private (E0603)"),
        (2018, "mod options { pub struct P; }\nmod parser { use options::P; pub fn f() -> P { P } }\nfn main() { parser::f(); }\n", 2, 18, "unresolved import `options` (E0432)"),
        (2021, "mod options { pub struct P; }\nmod parser { pub use options::*; }\nfn main() {}\n", 2, 22, "unresolved import `options` (E0432)"),
    ] {
        let first = check(edition, source).first().map(|d| (d.line, d.col, d.msg.clone()));
        assert_eq!(first, Some((line, col, msg.to_string())), "{source}");
    }
    // (what rustc accepts: TryFrom outside 2015's prelude, an unused or renamed import (unused_imports's), the lint
    // not denied; the name through a glob of super or of the crate, an import of it, a module of its own, a macro's)
    for (edition, source) in [
        (2018, "#![deny(redundant_imports)]\nuse std::convert::TryFrom;\nfn main() { let _ = u8::try_from(3u32); }\n"),
        (2021, "#![deny(redundant_imports)]\nuse std::convert::From;\nfn main() {}\n"),
        (2021, "use std::convert::TryFrom;\nfn main() { let _ = u8::try_from(3u32); }\n"),
        (2018, "mod options { pub struct P; }\nmod parser { use super::*; use options::P; pub fn f() -> P { P } }\nfn main() { parser::f(); }\n"),
        (2018, "mod options { pub struct P; }\nmod parser { use crate::*; use options::P; pub fn f() -> P { P } }\nfn main() { parser::f(); }\n"),
        (2018, "mod options { pub struct P; }\nmod parser { use crate::options; use options::P; pub fn f() -> P { P } }\nfn main() { parser::f(); }\n"),
        (2018, "mod options { pub struct P; }\nmod parser { mod options { pub struct P; } use options::P; pub fn f() -> P { P } }\nfn main() { parser::f(); }\n"),
        (2018, "mod options { pub struct P; }\nmod parser {\n    macro_rules! m { () => { mod options { pub struct P; } } }\n    m!();\n    use options::P;\n    pub fn f() -> P { P }\n}\nfn main() { parser::f(); }\n"),
        (2015, "mod options { pub struct P; }\nmod parser { use options::P; pub fn f() -> P { P } }\nfn main() { parser::f(); }\n"),
    ] {
        let ds = check(edition, source);
        assert!(ds.is_empty(), "{source}: {ds:?}");
    }
}

#[test]
fn renames_of_root_and_glob_items_2015_paths_from_the_root_and_std_deref_calls() {
    let check = |edition: u16, source: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    // (E0432: 2015's one-name import from a module, a path from the crate root that names no item of the root (the
    // module's own S, a glob's), and 2018's of an item of the root; a rename of a root item used at the wrong type;
    // `.deref()` without the trait in scope; the lints suspicious_double_ref_op and noop_method_call, denied;
    // `deref_mut` of a binding not declared `mut`)
    for (edition, source, line, col, msg) in [
        (2015, "mod r { pub struct S; pub use S as Z; }\nfn main() { let _z = r::Z; }\n", 1, 31, "unresolved import `S` (E0432)"),
        (2015, "mod r { mod m { pub struct S; } pub use m::*; pub use S as Z; }\nfn main() { let _z = r::Z; }\n", 1, 41, "unresolved import `m` (E0432)"),
        (2015, "mod m { pub struct S; }\nmod user { use crate::m::*; use S as Z; pub fn go() { let _z = Z; } }\nfn main() { user::go(); }\n", 2, 33, "unresolved import `S` (E0432)"),
        (2021, "pub struct Foo;\nuse Foo as Bar;\nfn f(_: Bar) {}\nfn main() { f(1); }\n", 4, 15, "mismatched types: expected `Foo`, found `i32`"),
        (2021, "mod a { pub use std::ops::Deref as Shadow; }\nmod c {\n    pub fn f(x: &u8) -> &u8 { x.deref() }\n}\nfn main() { let _ = c::f(&1); }\n", 3, 33, "no method `deref` on type `u8`"),
        (2021, "#![deny(suspicious_double_ref_op)]\nuse std::ops::Deref;\nfn main() {\n    let x = 3;\n    let rr = &&x;\n    let _y: &i32 = rr.deref();\n}\n", 6, 23, "using `.deref()` on a double reference, which returns `&i32` instead of dereferencing the inner type"),
        (2021, "#![deny(noop_method_call)]\nuse std::ops::Deref;\nfn main() {\n    let x = 3;\n    let r = &x;\n    let _y: &i32 = r.deref();\n}\n", 6, 22, "call to `.deref()` on a reference in this situation does nothing"),
        (2021, "use std::ops::DerefMut;\nfn main() {\n    let mut x = 1;\n    let r = &mut x;\n    *r.deref_mut() += 1;\n}\n", 5, 6, "cannot borrow `r` as mutable, as `r` is not declared as mutable"),
        (2018, "pub struct S;\nmod r { use S as Z; pub fn f() { let _ = Z; } }\nfn main() { r::f(); }\n", 2, 13, "unresolved import `S` (E0432)"),
        (2018, "pub fn g() {}\nmod r { use g; pub fn f() { g(); } }\nfn main() { r::f(); }\n", 2, 13, "unresolved import `g` (E0432)"),
    ] {
        let first = check(edition, source).first().map(|d| (d.line, d.col, d.msg.clone()));
        assert_eq!(first, Some((line, col, msg.to_string())), "{source}");
    }
    // (what rustc accepts: a rename of a root item by its name, through `crate::` or `self::`, in a macro; of a name a
    // glob brings; 2015's root item renamed in a module; the module's own item, or the root's through `super::*`, in
    // 2018; std's `deref` / `deref_mut` of a Box, a String and a reference; the trait imported as `_` by a cycle; a
    // method of the target of a program's Deref, through a `&&Bytes` and a Box)
    for (edition, source) in [
        (2021, "pub struct Foo;\nuse Foo as Bar;\nfn f(_: Bar) {}\nfn main() { f(Foo); }\n"),
        (2018, "pub trait Shape { fn area(&self) -> u8; }\nuse crate::Shape as S;\nstruct Sq;\nimpl S for Sq { fn area(&self) -> u8 { 4 } }\nfn main() { let _ = Sq.area(); }\n"),
        (2021, "fn helper() -> u8 { 1 }\nuse self::helper as h;\nfn main() { let _ = h(); }\n"),
        (2021, "pub struct Foo;\nmacro_rules! reexport { () => { use Foo as Bar; } }\nreexport!();\nfn main() { fn f(_: Bar) {} f(Foo); }\n"),
        (2021, "mod r { mod m { pub struct S {} } pub use m::*; pub use S as Z; }\nfn main() { r::Z {}; }\n"),
        (2021, "mod m { pub fn f() -> u8 { 1 } }\nuse m::*;\nuse f as g;\nfn main() { let _ = g(); }\n"),
        (2015, "pub struct S;\nmod r { pub use S as Z; }\nfn main() { let _z = r::Z; }\n"),
        (2021, "use std::ops::{Deref, DerefMut};\nfn main() {\n    let b = Box::new(4);\n    let _x: &i32 = b.deref();\n    let s = String::from(\"ab\");\n    let _n = s.deref().len();\n    let mut v = Box::new(1);\n    *v.deref_mut() += 1;\n    let r = &5;\n    let _y: &i32 = r.deref();\n    let rr = &&5u8;\n    let _z: &u8 = rr.deref();\n}\n"),
        (2021, "mod x { pub use crate::y::*; pub use std::ops::Deref as _; }\nmod y { pub use crate::x::*; pub use std::ops::Deref as _; }\nfn main() { use x::*; let _ = (&0).deref(); }\n"),
        (2015, "pub struct S;\nmod r { pub use S; }\nfn main() { let _z = r::S; }\n"),
        (2018, "pub struct S;\nmod r { pub struct S; pub use S as Z; }\nfn main() { let _ = r::Z; }\n"),
        (2018, "pub struct S;\nmod r { use super::*; use S as Z; pub fn f() { let _ = Z; } }\nfn main() { r::f(); }\n"),
        (2021, "use std::ops::Deref;\nstruct Bytes(Vec<u8>);\nimpl Deref for Bytes {\n    type Target = [u8];\n    fn deref(&self) -> &[u8] { &self.0 }\n}\nfn n(b: &&Bytes) -> usize { b.len() }\nfn k(b: &Box<Bytes>) -> usize { b.len() }\nfn j(b: Box<Bytes>) -> usize { b.len() + b.deref().len() }\nfn main() { let x = Bytes(vec![1]); let _ = (n(&&x), k(&Box::new(Bytes(vec![2]))), j(Box::new(Bytes(vec![4])))); }\n"),
    ] {
        let ds = check(edition, source);
        assert!(ds.is_empty(), "{source}: {ds:?}");
    }
}

#[test]
fn std_traits_out_of_scope_and_std_f64_constants_without_consts() {
    let check = |edition: u16, source: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    // (E0405 / E0404: a std trait outside the prelude, not imported, by its name alone: in a `dyn` type, an impl
    // header, a bound of an impl's or a struct's parameter, before the conflict with std's impl (resolve/issue-102946);
    // a constant of std::f64::consts without the `consts`: E0425 in the module, E0599 of the type, E0432 imported)
    for (edition, source, line, col, msg) in [
        (2021, "fn main() -> Result<(), Box<dyn Error>> { Ok(()) }\n", 1, 33, "cannot find trait `Error` in this scope (E0405)"),
        (2021, "struct P(i32);\nimpl FromStr for P { type Err = (); fn from_str(s: &str) -> Result<P, ()> { s.parse().map(P).map_err(|_| ()) } }\nfn main() {}\n", 2, 6, "cannot find trait `FromStr` in this scope (E0405)"),
        (2021, "struct S;\nimpl Debug for S { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { Ok(()) } }\nfn main() {}\n", 2, 6, "expected trait, found derive macro `Debug` (E0404)"),
        (2021, "struct W<T>(T);\nimpl<T: Display> W<T> { fn s(&self) -> String { format!(\"{}\", self.0) } }\nfn main() { W(1).s(); }\n", 2, 9, "cannot find trait `Display` in this scope (E0405)"),
        (2021, "struct W<T: Display>(T);\nfn main() {}\n", 1, 13, "cannot find trait `Display` in this scope (E0405)"),
        (2021, "fn all() -> Vec<Box<dyn Error>> { Vec::new() }\nfn main() { all(); }\n", 1, 25, "cannot find trait `Error` in this scope (E0405)"),
        (2021, "struct P;\nimpl Hasher for P { fn finish(&self) -> u64 { 0 } fn write(&mut self, _: &[u8]) {} }\nfn main() {}\n", 2, 6, "cannot find trait `Hasher` in this scope (E0405)"),
        (2021, "fn main() { let x = std::f64::PI; println!(\"{}\", x); }\n", 1, 31, "cannot find value `PI` in module `std::f64` (E0425)"),
        (2021, "fn main() { let x = f64::PI; println!(\"{}\", x); }\n", 1, 26, "no associated function or constant named `PI` found for type `f64` in the current scope (E0599)"),
        (2021, "use std::f64::PI;\nfn main() { println!(\"{}\", PI); }\n", 1, 5, "unresolved import `std::f64::PI` (E0432)"),
        (2021, "impl Error for str::Utf8Error {}\nfn main() {}\n", 1, 6, "cannot find trait `Error` in this scope (E0405)"),
    ] {
        let first = check(edition, source).first().map(|d| (d.line, d.col, d.msg.clone()));
        assert_eq!(first, Some((line, col, msg.to_string())), "{source}");
    }
    // (what rustc accepts: the traits imported (in braces, a glob, renamed, in a module, in a fn body, used by a macro),
    // a program's trait or type of the name, derives, words in strings and comments; std::f64::consts's constants
    // through the module, imported, renamed, and std::f64's own)
    for (edition, source) in [
        (2021, "use std::fmt::{self, Display};\nstruct S;\nimpl Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\nfn main() { println!(\"{}\", S); }\n"),
        (2021, "use std::error::Error;\nuse std::fmt;\n#[derive(Debug)]\nstruct E;\nimpl fmt::Display for E { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"e\") } }\nimpl Error for E {}\nfn run() -> Result<(), Box<dyn Error>> { Err(Box::new(E)) }\nfn main() { println!(\"{}\", run().is_err()); }\n"),
        (2021, "mod e { pub trait Error { fn code(&self) -> u8; } }\nuse e::Error;\nstruct X;\nimpl Error for X { fn code(&self) -> u8 { 3 } }\nfn f(x: &dyn Error) -> u8 { x.code() }\nfn main() { println!(\"{}\", f(&X)); }\n"),
        (2015, "#[derive(Debug, Hash, PartialEq, Eq, Clone, Copy, PartialOrd, Ord, Default)]\nstruct P { x: i32 }\nfn main() { let p = P::default(); println!(\"{:?}\", p); }\n"),
        (2018, "use std::fmt::Display;\nmacro_rules! imp { ($t:ident) => { impl Display for $t { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, \"m\") } } } }\nstruct S;\nimp!(S);\nfn main() { println!(\"{}\", S); }\n"),
        (2021, "struct Error;\nfn f() -> Result<(), Error> { Err(Error) }\nfn main() { println!(\"{}\", f().is_err()); println!(\"Box<dyn Error> and impl Error for X\"); }\n// a comment: impl Display for X, Box<dyn Error>\n"),
        (2021, "use std::error::Error as StdError;\n#[derive(Debug)]\nstruct E;\nimpl std::fmt::Display for E { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, \"e\") } }\nimpl StdError for E {}\nfn g() -> Result<(), Box<dyn StdError + Send + Sync>> { Ok(()) }\nfn main() { println!(\"{}\", g().is_ok()); }\n"),
        (2021, "trait Display { fn show(&self) -> String; }\nimpl Display for i32 { fn show(&self) -> String { format!(\"<{}>\", self) } }\nfn p(x: &dyn Display) -> String { x.show() }\nfn main() { println!(\"{}\", p(&3)); }\n"),
        (2021, "mod m {\n    use std::fmt::{self, Display};\n    pub struct S;\n    impl Display for S { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"s\") } }\n    pub fn b() -> Box<dyn Display> { Box::new(S) }\n}\nfn main() { println!(\"{}\", m::b()); }\n"),
        (2021, "use std::{error::Error, fmt::{Debug, Display}};\nfn show<T: Display + Debug>(t: T) -> String { format!(\"{} {:?}\", t, t) }\nfn e() -> Box<dyn Error> { \"x\".into() }\nfn main() { println!(\"{} {}\", show(1), e()); }\n"),
        (2021, "use std::f64::consts::PI;\nfn main() { println!(\"{}\", PI); }\n"),
        (2021, "use std::f64::consts;\nfn main() { println!(\"{}\", consts::PI); }\n"),
        (2021, "use std::f64;\nfn main() { println!(\"{} {}\", f64::consts::LN_2, f64::EPSILON); }\n"),
        (2021, "fn main() { println!(\"{} {} {} {}\", f64::MAX, f32::MIN_POSITIVE, std::f64::NAN.is_nan(), std::f32::INFINITY); }\n"),
        (2021, "fn main() { let pi = std::f64::consts::PI; let e = ::std::f64::consts::E; println!(\"{} {}\", pi, e); }\n"),
        // (a tab or a newline after the `use`, tests/probe/fmt_result_use_newline.rs)
        (2021, "use\tstd::fmt::{Display, Formatter};\nstruct P(u8);\nimpl Display for P { fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result { write!(f, \"P{}\", self.0) } }\nfn main() { println!(\"{}\", P(1)); }\n"),
        (2021, "use\n    std::error::Error;\nfn f() -> Result<(), Box<dyn Error>> { Ok(()) }\nfn main() { println!(\"{}\", f().is_ok()); }\n"),
        (2021, "use\tstd::fmt::Display;\nfn show<T: Display>(t: T) -> String { format!(\"{}\", t) }\nfn main() { println!(\"{}\", show(1)); }\n"),
        (2021, "use\n    std::fmt::Debug;\nfn show(t: impl Debug) -> String { format!(\"{:?}\", t) }\nfn main() { println!(\"{}\", show(1)); }\n"),
        (2021, "pub\tuse\tstd::fmt::Debug;\nstruct W<T: Debug>(T);\nimpl<T: Debug> W<T> { fn s(&self) -> String { format!(\"{:?}\", self.0) } }\nfn main() { println!(\"{}\", W(3).s()); }\n"),
    ] {
        let ds = check(edition, source);
        assert!(ds.is_empty(), "{source}: {ds:?}");
    }
}

#[test]
fn unresolved_names_in_constants_and_statics_and_constants_beside_variants() {
    let check = |edition: u16, source: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    // (E0425 / E0433: a name a constant's or a static's value writes that resolves to nothing, used or not, at rustc's
    // place: a value, a fn called, a module's item, a type or a module the path starts with; in an associated
    // constant, a fn body's constant, a macro's in a fn body at the argument that wrote it (imports/point_macro_input))
    for (edition, source, line, col, msg) in [
        (2021, "const X: u32 = nope;\nfn main() {}\n", 1, 16, "cannot find value `nope` in this scope (E0425)"),
        (2021, "const X: u32 = nope;\nfn main() { let _ = X; }\n", 1, 16, "cannot find value `nope` in this scope (E0425)"),
        (2021, "static X: u32 = nope;\nfn main() { let _ = X; }\n", 1, 17, "cannot find value `nope` in this scope (E0425)"),
        (2021, "const X: u32 = foo() + 1;\nfn main() {}\n", 1, 16, "cannot find function `foo` in this scope (E0425)"),
        (2021, "const X: Option<u32> = Som(1);\nfn main() {}\n", 1, 24, "cannot find function, tuple struct or tuple variant `Som` in this scope (E0425)"),
        (2021, "mod things { pub const A: u32 = 1; }\nconst X: u32 = things::B;\nfn main() {}\n", 2, 24, "cannot find value `B` in module `things` (E0425)"),
        (2021, "mod things {}\nconst X: u32 = things::nope(1);\nfn main() {}\n", 2, 24, "cannot find function `nope` in module `things` (E0425)"),
        (2021, "const X: u32 = Nope::A;\nfn main() {}\n", 1, 16, "cannot find type `Nope` in this scope (E0433)"),
        (2015, "const X: u32 = nope::A;\nfn main() {}\n", 1, 16, "cannot find module or crate `nope` in this scope (E0433)"),
        (2021, "const X: u32 = { let a = 1; a + b };\nfn main() {}\n", 1, 33, "cannot find value `b` in this scope (E0425)"),
        (2021, "const X: [u32; 2] = [1, Y];\nfn main() {}\n", 1, 25, "cannot find value `Y` in this scope (E0425)"),
        (2021, "struct S;\nimpl S { const X: u32 = nope; }\nfn main() { let _ = S::X; }\n", 2, 25, "cannot find value `nope` in this scope (E0425)"),
        (2021, "mod things {}\nfn foo() {\n    const _X: u32 = things::what1;\n}\nfn main() {}\n", 3, 29, "cannot find value `what1` in module `things` (E0425)"),
        (2021, "macro_rules! mac { ($t:ident) => {{ const _X: u32 = $t; }} }\nfn foo() {\n    mac!(\n\n        what1\n    );\n}\nfn main() {}\n", 5, 9, "cannot find value `what1` in this scope (E0425)"),
        (2021, "macro_rules! mac { ($t:ident) => { const _X: u32 = $t; } }\nmac!(\n    what1\n);\nfn main() {}\n", 3, 5, "cannot find value `what1` in this scope (E0425)"),
    ] {
        let first = check(edition, source).first().map(|d| (d.line, d.col, d.msg.clone()));
        assert_eq!(first, Some((line, col, msg.to_string())), "{source}");
    }
    // (what rustc accepts: names a pattern of the value binds, items of the program's (of a module, of an impl, in a fn
    // body, a macro's), imports (renamed, of a std module, a glob), std's prelude and its types' constants, a const
    // parameter of the impl, `Self`; a module's constant of the name of another enum's variant, which no `use` brings
    // in (it was the variant); a loop's `break` value of the constant's type (it was `i32`))
    for (edition, source) in [
        (2021, "use std::f64::consts::PI;\nuse std::u32::MAX as M;\nconst A: f64 = PI * 2.0;\nconst B: u32 = M - 1;\nconst C: Option<u32> = None;\nconst D: Result<u8, ()> = Ok(1);\nfn main() { let _ = (A, B, C, D); }\n"),
        (2021, "const H: u32 = { let a = 1; let (b, c) = (2, 3); a + b + c };\nconst I: u32 = match 3 { n @ 1..=5 => n, _ => 0 };\nconst J: u32 = if let Some(x) = Some(5) { x } else { 0 };\nfn main() { let _ = (H, I, J); }\n"),
        (2021, "const fn helper() -> u32 { 7 }\nconst K: fn() -> u32 = helper;\nconst L: u32 = helper() + u32::MAX / 2;\nstruct T(u32);\nenum En { X, Y(u32) }\nuse En::*;\nconst M2: T = T(3);\nconst M3: En = X;\nconst M4: En = Y(2);\nfn main() { let _ = (K, L, M2, M3, M4); }\n"),
        (2021, "mod inner { pub const Q: u32 = 4; pub const fn f() -> u32 { 1 } pub mod n { pub const D: u32 = super::Q + 3; } pub use self::n::D as DD; }\nuse inner::n;\nconst N1: u32 = inner::Q + inner::f() + n::D + inner::DD + self::inner::Q + crate::inner::Q;\nfn main() { let _ = N1; }\n"),
        (2021, "struct S;\nimpl S { const Z: u32 = 1; const ZZ: u32 = Self::Z + S::Z; }\nstruct G2<const N: usize>;\nimpl<const N: usize> G2<N> { const LEN: usize = N * 2; }\ntrait Tr { const V: u32; const W: u32 = Self::V + 1; }\nimpl Tr for S { const V: u32 = 3; }\nstruct Gen<T>(T);\nimpl<T: Tr> Gen<T> { const VV: u32 = T::V; }\nconst P: u32 = <S as Tr>::V;\nfn main() { let _ = (S::ZZ, G2::<3>::LEN, P); }\n"),
        (2021, "macro_rules! mk { ($n:ident, $v:expr) => { const $n: u32 = $v; }; }\nmk!(MA, 3);\nmk!(MB, MA + 1);\nfn main() {\n    const LOCAL: u32 = 3;\n    const LOCAL2: u32 = LOCAL + MB;\n    fn h() -> u32 { 1 }\n    const LF: fn() -> u32 = h;\n    let _ = (LOCAL2, LF);\n}\n"),
        (2021, "use std::cell::Cell;\nuse std::sync::{Mutex, OnceLock};\nuse std::f32::consts as c;\nthread_local! { static T: Cell<u32> = Cell::new(0); }\nstatic M: Mutex<Vec<u32>> = Mutex::new(Vec::new());\nstatic ONCE: OnceLock<String> = OnceLock::new();\nconst PI1: f32 = c::PI;\nfn main() { T.with(|t| t.set(1)); let _ = (&M, &ONCE, PI1); }\n"),
        (2021, "mod m { pub const A: u32 = 1; }\nuse m::*;\nconst X: u32 = A;\nfn main() { let _ = X; }\n"),
        (2021, "mod m {\n    pub const B: u32 = 2;\n    pub fn f() -> u32 { B }\n    pub mod n { pub const E: u32 = crate::m::B; }\n}\nenum E2 { A, B }\nconst E: u32 = m::B;\nfn main() { let x: u32 = m::B + m::f() + m::n::E + E; let _ = (x, E2::A, E2::B); }\n"),
        (2021, "enum E2 { A, B }\nconst B: u32 = 2;\nfn main() { let x: u32 = B; let _ = (x, E2::A, E2::B); }\n"),
        (2021, "struct S<T, F: FnOnce() -> T = fn() -> T> { f: F, x: Option<T> }\nimpl<T, F: FnOnce() -> T> S<T, F> { const fn new(f: F) -> Self { S { f, x: None } } }\n#[derive(Default)]\nstruct Foo;\nstatic L: S<Foo> = S::new(Default::default);\nconst B: fn(u8) -> u32 = From::from;\nfn main() { let _ = (&L, B); }\n"),
        // (a literal a `break` takes out of a loop is the constant's type)
        (2021, "const L1: u32 = loop { break 5; };\nconst L2: u32 = 'outer: loop { break 'outer 5; };\nconst L3: u64 = { let mut i = 0; loop { if i == 3 { break i * 2; } i += 1; } };\nfn main() { let _ = (L1, L2, L3); }\n"),
    ] {
        let ds = check(edition, source);
        assert!(ds.is_empty(), "{source}: {ds:?}");
    }
}

#[test]
fn methods_of_impls_for_both_references_and_std_f64_constants_in_constants() {
    let check = |edition: u16, source: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(source);
    // (a method of `impl Foo for &X` / `impl Foo for &mut X` called on `self` in the other's body, or in a default
    // method's: the impl whose self is the receiver as it is (resolve/pointer-type-impls-14254); a default one impl
    // overrides is the other's default; a default `&mut self` method of an impl for `&S` or `u32` that writes no
    // `&mut self` one takes the local's address)
    for (edition, source) in [
        (2021, "trait Named: Sized {\n    fn name(self) -> &'static str { \"default\" }\n}\nstruct S;\nimpl<'a> Named for &'a S {}\nimpl<'a> Named for &'a mut S { fn name(self) -> &'static str { \"mut\" } }\nfn main() { let mut s = S; let a = &s; let _ = (a.name(), <&S as Named>::name(a)); let b = &mut s; let _ = b.name(); }\n"),
        (2021, "mod a { pub trait Foo: Sized { fn baz(&self) -> u32 { 1 } } }\nmod b { pub trait Foo: Sized { fn baz(&self) -> u32 { 2 } } }\nmod c { pub trait Named: Sized { fn name(self) -> &'static str { \"c\" } } }\nstruct X;\nimpl<'a> a::Foo for &'a X {}\nimpl<'a> b::Foo for &'a X {}\nimpl<'a> c::Named for &'a X {}\nimpl<'a> c::Named for &'a mut X { fn name(self) -> &'static str { \"mut\" } }\nuse c::Named;\nfn main() { use b::Foo; let mut x = X; let _ = ((&x).baz(), (&x).name(), (&mut x).name()); }\n"),
        (2021, "trait Bump: Sized {\n    fn bump(&mut self) -> u32 { self.get() + 1 }\n    fn get(&self) -> u32;\n}\nstruct S(u32);\nimpl<'a> Bump for &'a S { fn get(&self) -> u32 { self.0 } }\nimpl Bump for u32 { fn get(&self) -> u32 { *self } }\nfn main() { let s = S(5); let mut a = &s; let mut x = 5u32; let _ = (a.bump(), x.bump()); }\n"),
        (2021, "trait Bump: Sized {\n    fn bump(&mut self) -> u32 { self.get() + 1 }\n    fn get(&self) -> u32;\n}\nstruct S(u32);\nimpl<'a> Bump for &'a S { fn get(&self) -> u32 { self.0 } }\nimpl<'a> Bump for &'a mut S { fn get(&self) -> u32 { self.0 * 2 } }\nfn main() { let mut s = S(5); let mut a = &s; let _ = a.bump(); let mut b = &mut s; let _ = b.bump(); }\n"),
        (2021, "trait Foo {\n    fn bar(&self) -> u32;\n    fn req(&self) -> u32;\n}\nstruct BarTy;\nimpl<'a> Foo for &'a BarTy { fn bar(&self) -> u32 { self.req() } fn req(&self) -> u32 { 1 } }\nimpl<'a> Foo for &'a mut BarTy { fn bar(&self) -> u32 { self.req() } fn req(&self) -> u32 { 2 } }\nfn main() { let mut b = BarTy; let _ = ((&b).bar(), (&mut b).bar()); }\n"),
        (2021, "trait Foo {\n    fn bar(&self) -> u32;\n    fn req(&self) -> u32;\n}\nstruct BarTy;\nimpl<'a> Foo for &'a mut BarTy { fn bar(&self) -> u32 { self.req() } fn req(&self) -> u32 { 2 } }\nimpl<'a> Foo for &'a BarTy { fn bar(&self) -> u32 { self.req() } fn req(&self) -> u32 { 1 } }\nfn main() { let mut b = BarTy; let _ = ((&b).bar(), (&mut b).bar()); }\n"),
        (2021, "trait Foo {\n    fn bar(&mut self) -> u32;\n    fn req(&mut self) -> u32;\n}\nstruct BarTy;\nimpl<'a> Foo for &'a BarTy { fn bar(&mut self) -> u32 { self.req() } fn req(&mut self) -> u32 { 1 } }\nimpl<'a> Foo for &'a mut BarTy { fn bar(&mut self) -> u32 { self.req() } fn req(&mut self) -> u32 { 2 } }\nfn main() { let mut b = BarTy; let _ = ((&b).bar(), (&mut b).bar()); }\n"),
        (2021, "trait Foo: Sized {\n    fn bar(&self);\n    fn baz(&self) {}\n}\nstruct BarTy { x: isize }\nimpl<'a> Foo for &'a BarTy {\n    fn bar(&self) { self.baz(); let _ = self.x; }\n}\nimpl<'a> Foo for &'a mut BarTy {\n    fn bar(&self) { self.baz(); let _ = self.x; }\n}\nfn main() {}\n"),
        (2021, "trait Foo {\n    fn baz(&self) -> u32 { self.req() + 1 }\n    fn req(&self) -> u32;\n}\nstruct BarTy;\nimpl<'a> Foo for &'a BarTy { fn req(&self) -> u32 { 10 } }\nimpl<'a> Foo for &'a mut BarTy { fn req(&self) -> u32 { 20 } }\nfn main() { let mut b = BarTy; let _ = ((&b).baz(), (&mut b).baz()); }\n"),
    ] {
        let ds = check(edition, source);
        assert!(ds.is_empty(), "{source}: {ds:?}");
    }
    // (E0425: a constant of std::f64::consts written without the `consts` in a constant's value, as in a fn body's
    // (resolve/issue-50599))
    for (edition, source, line, col, msg) in [
        (2015, "fn main() {\n    const N: u32 = 1_000;\n    const M: usize = (f64::from(N) * std::f64::LOG10_2) as usize;\n    let mut digits = [0u32; M];\n}\n", 3, 48, "cannot find value `LOG10_2` in module `std::f64` (E0425)"),
        (2021, "const X: f32 = core::f32::PI;\nfn main() {}\n", 1, 27, "cannot find value `PI` in module `core::f32` (E0425)"),
    ] {
        let first = check(edition, source).first().map(|d| (d.line, d.col, d.msg.clone()));
        assert_eq!(first, Some((line, col, msg.to_string())), "{source}");
    }
}

#[test]
fn std_conversions_as_values_and_collects_into_vecs_as_rustc_does() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (accepted: std's constructors and conversions as values, Cow::from in a closure, String::from of a char)
    let accepted = r#"
use std::borrow::Cow;
use std::path::PathBuf;
fn main() {
    let some = Some;
    let options = [Some, |x: i32| Some(x + 1)];
    let arrays: Vec<Vec<u8>> = vec![[1u8, 2]].into_iter().map(Vec::from).collect();
    let paths: Vec<PathBuf> = ["a", "b"].iter().map(PathBuf::from).collect();
    let cows: Vec<Cow<str>> = vec!["x", "y"].into_iter().map(Cow::from).collect();
    let trimmed: Vec<Cow<str>> = [" a "].iter().map(|s| Cow::from(s.trim())).collect();
    let owned: Vec<Cow<str>> = vec![String::from("o")].into_iter().map(|s| Cow::from(s)).collect();
    let slices: Vec<Cow<[i32]>> = vec![vec![1], vec![2]].into_iter().map(Cow::from).collect();
    let letters: Vec<String> = "ab".chars().map(String::from).collect();
    let c = 'z';
    let one = String::from(c);
    println!("{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {}", some(1), options[1](2), arrays, paths, cows, trimmed, owned, slices, letters, one);
}
"#;
    let diagnostics = check(accepted);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // (rejected: a Vec collected from items of another type, E0277, as rustc)
    for (items, element) in [
        ("vec![String::from(\"a\")].into_iter()", "u32"),
        ("vec![String::from(\"a\")].iter()", "String"),
        ("vec![String::from(\"a\")].into_iter()", "&str"),
        ("vec![\"a\"].into_iter().map(Cow::from)", "Cow<[u8]>"),
        ("vec![\"a\"].into_iter().map(|s| Cow::from(s.trim()))", "Cow<[u8]>"),
    ] {
        let source = format!("use std::borrow::Cow;\nfn main() {{ let v: Vec<{element}> = {items}.collect(); println!(\"{{}}\", v.len()); }}\n");
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.msg.contains("cannot be built from an iterator") && d.msg.contains("E0277")), "{source}: {diagnostics:?}");
    }
    // (a type of the program's whose name holds a prelude form's is shown as written)
    let source = "struct My__CowStr;\nfn main() { let v: Vec<u8> = std::iter::once(My__CowStr).collect(); println!(\"{}\", v.len()); }\n";
    let diagnostics = check(source);
    assert!(diagnostics.iter().any(|d| d.msg.contains("elements of type `My__CowStr`")), "{diagnostics:?}");
}

#[test]
fn orphan_rule_and_projections_of_own_associated_types_as_rustc_does() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (accepted: std's traits for std's types where a local type comes first among the trait's arguments, and
    // signatures that write an associated type's value where the trait writes `Self::X`)
    let accepted = r#"
use std::borrow::Cow;
use std::fmt;
use std::ops::{Add, Index};
struct L(i32);
struct W<T>(T);
#[derive(PartialEq)]
enum E { A, B }
impl From<L> for i32 { fn from(l: L) -> i32 { l.0 } }
impl<'a> From<&'a L> for Vec<u8> { fn from(l: &L) -> Vec<u8> { vec![l.0 as u8] } }
impl<T> From<W<T>> for Vec<T> { fn from(w: W<T>) -> Vec<T> { vec![w.0] } }
impl From<E> for Cow<'static, str> { fn from(e: E) -> Self { Cow::Borrowed(if e == E::A { "a" } else { "b" }) } }
impl PartialEq<L> for i32 { fn eq(&self, o: &L) -> bool { *self == o.0 } }
impl Add<L> for f64 { type Output = f64; fn add(self, o: L) -> f64 { self + o.0 as f64 } }
impl Index<E> for Vec<u8> { type Output = u8; fn index(&self, e: E) -> &u8 { &self[if e == E::A { 0 } else { 1 }] } }
impl fmt::Display for L { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "L{}", self.0) } }
trait Shape { type Unit: Copy; fn area(&self) -> Self::Unit; fn scale(&self, by: Self::Unit) -> Self; fn pair(&self) -> (Self::Unit, Self::Unit); }
struct Sq(f64);
impl Shape for Sq { type Unit = f64; fn area(&self) -> f64 { self.0 * self.0 } fn scale(&self, by: f64) -> Sq { Sq(self.0 * by) } fn pair(&self) -> (f64, f64) { (self.0, self.0) } }
struct G<T>(T);
impl<T: Copy + std::ops::Mul<Output = T>> Shape for G<T> { type Unit = T; fn area(&self) -> T { self.0 * self.0 } fn scale(&self, by: T) -> G<T> { G(self.0 * by) } fn pair(&self) -> (T, T) { (self.0, self.0) } }
trait Gat { type Item<'a> where Self: 'a; fn first<'a>(&'a self) -> Option<Self::Item<'a>>; }
struct Vs(Vec<String>);
impl Gat for Vs { type Item<'a> = &'a str; fn first<'a>(&'a self) -> Option<&'a str> { self.0.first().map(|s| s.as_str()) } }
trait Sup { type X; }
trait Sub: Sup { fn x(&self) -> Self::X; }
impl Sup for L { type X = i32; }
impl Sub for L { fn x(&self) -> i32 { self.0 } }
trait Conv<T> { type Out; fn conv(&self, t: T) -> Self::Out; }
impl Conv<u8> for L { type Out = u16; fn conv(&self, t: u8) -> u16 { t as u16 } }
impl Conv<u16> for L { type Out = u32; fn conv(&self, t: u16) -> u32 { t as u32 } }
fn main() {
    let n: i32 = L(8).into();
    let v: Vec<u8> = Vec::from(&L(7));
    let w: Vec<i32> = W(1).into();
    let c: Cow<str> = E::B.into();
    println!("{n} {v:?} {w:?} {c} {} {} {} {}", 4 == L(4), 2.0 + L(3), vec![5u8, 6][E::B], L(1));
    println!("{} {} {:?} {} {}", Sq(2.0).area(), G(3).scale(2).0, Vs(vec!["hi".into()]).first(), L(5).x(), L(1).conv(2u8) as u32 + L(1).conv(3u16));
}
"#;
    let diagnostics = check(accepted);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // (rejected: std's trait for a foreign type with no local type before a type parameter, E0117 / E0210)
    for (header, code) in [
        ("impl fmt::Display for Vec<i32>", "E0117"),
        ("impl fmt::Display for Vec<L>", "E0117"),
        ("impl fmt::Display for (L, L)", "E0117"),
        ("impl fmt::Display for Box<i32>", "E0117"),
        ("impl<T> fmt::Display for Option<T>", "E0117"),
        ("impl From<u8> for Vec<L>", "E0117"),
        ("impl<T> PartialEq<T> for Vec<L>", "E0210"),
    ] {
        let body = if header.contains("PartialEq") { "fn eq(&self, _: &T) -> bool { true }" } else if header.contains("From") { "fn from(_: u8) -> Self { Vec::new() }" } else { "fn fmt(&self, _: &mut fmt::Formatter) -> fmt::Result { Ok(()) }" };
        let source = format!("use std::fmt;\nstruct L;\n{header} {{ {body} }}\nfn main() {{}}\n");
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.msg.contains(code)), "{source}: {diagnostics:?}");
    }
    // (rejected: an impl's method whose type is not the impl's value of the trait's `Self::X`, E0053)
    for method in ["fn a(&self) -> u8 { 1 }", "fn b(&self, _: u8) {}", "fn c(&self) -> Option<u8> { None }"] {
        let source = format!("trait T {{ type A; fn a(&self) -> Self::A {{ todo!() }} fn b(&self, _: Self::A) {{}} fn c(&self) -> Option<Self::A> {{ None }} }}\nstruct S;\nimpl T for S {{ type A = i32; {method} }}\nfn main() {{}}\n");
        let diagnostics = check(&source);
        assert!(diagnostics.iter().any(|d| d.msg.contains("E0053")), "{source}: {diagnostics:?}");
    }
}

#[test]
fn inference_preserves_const_slots_and_reference_arguments() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (source, message) in [
        ("struct Flags<const N: u8>; impl<T> Flags<T> {} fn main() {}", "type provided when a constant was expected"),
        ("fn take(_: Vec<u32>) {} fn main() { let v = vec![&2u32]; take(v); }", "mismatched types"),
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.iter().any(|d| d.msg.contains(message)), "{source}: {diagnostics:?}");
    }
    let diagnostics = check(r#"
struct Pair<const A: u8, const B: bool>;
enum State<const N: usize> { Init, Done([u8; N]) }
fn main() {
    let _: Pair<_, true> = Pair::<4, _>;
    match State::Init { State::<4>::Done(_) => (), State::<4>::Init => () }
}
"#);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn diagnostics_in_hoisted_macro_items_use_the_template_token() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, message, line) in [
        ("macro_rules! field_ty { () => {\n_\n} }\nfn main() { struct Record(field_ty!()); }", "placeholder", 2),
        ("macro_rules! generate { () => { fn f() {\nlet s: &str;\ns = String::new();\n} } }\nfn main() { generate!(); }", "mismatched types", 3),
        ("macro_rules! inner { ($($a:tt)*) => { format_args!($($a)*) } }\nmacro_rules! outer { () => { inner!(concat!(\"{}\", \"!\")) } }\nfn main() { outer!(); }", "format string refers", 2),
        ("struct Sink; impl Sink { fn put(&mut self) {} }\nfn main() { let mut s = Sink; (&s).put(); }", "as mutable", 2),
        ("struct Key; impl PartialEq for Key { fn eq(&self, _: &Self) -> bool { true } }\nconst fn compare() -> bool { Key == Key } fn main() {}", "non-const comparison", 2),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(message)), "{src} {ds:?}");
    }
    // Caller-provided items can depend on bounds the hoisted check cannot reproduce.
    let ds = check("fn main() { println!(\"{:?}\", { type T = (); fn f(x: &mut T) -> &mut T where for<'a> &'a mut T: Clone { x.clone() } }); }");
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn formatting_arguments_are_neither_send_nor_sync() {
    for bound in ["Send", "Sync"] {
        let code = format!(r#"fn require<T: {bound}>(_: T) {{}}
fn main() {{ require(format_args!("{{:?}}", 42)); }}"#);
        let ds = Session::new(Options { jobs: 1, ..Options::default() }).check(&code);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(bound)), "{ds:?}");
    }
}

#[test]
fn overlap_with_bounds_of_generic_traits_as_rustc_does() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (accepted: a blanket impl's bound with trait arguments, `T: Encode<Buf>`, that no impl of the program's trait
    // meets for the other impl's type, and that no downstream crate could implement for it)
    for source in [
        "trait Encode<W> { fn enc(&self, w: &mut W); }\nstruct Buf;\nimpl<T: Encode<Buf>> Encode<Buf> for Vec<T> { fn enc(&self, w: &mut Buf) { for x in self { x.enc(w) } } }\nimpl Encode<Buf> for Vec<u8> { fn enc(&self, _: &mut Buf) {} }\nfn main() {}\n",
        "trait Encode<W> {}\nstruct Buf;\nimpl<T> Encode<Buf> for Vec<T> where T: Encode<Buf> {}\nimpl Encode<Buf> for Vec<u8> {}\nfn main() {}\n",
        "trait De<'a, W> {}\nstruct Buf;\nimpl<'a, T: De<'a, Buf>> De<'a, Buf> for Vec<T> {}\nimpl<'a> De<'a, Buf> for Vec<u8> {}\nfn main() {}\n",
        "trait Foo<P> {}\nstruct Q<T>(T);\nimpl<P, T: Foo<P>> Foo<P> for Option<T> {}\nimpl<T> Foo<u8> for Option<Q<T>> {}\nimpl<T> Foo<u16> for Q<T> {}\nfn main() {}\n",
        "trait Conv<T> {}\nstruct A; struct B; struct C;\nimpl Conv<B> for A {}\nimpl<X: Conv<B>> Conv<B> for Option<X> {}\nimpl Conv<B> for Option<C> {}\nfn main() {}\n",
        "use std::marker::PhantomData;\npub trait Foo<P> {}\nimpl<P, T: Foo<P>> Foo<P> for Option<T> {}\npub struct Qux<T>(PhantomData<*mut T>);\nimpl<T> Foo<*mut T> for Option<Qux<T>> {}\npub trait Bar { type Output: 'static; }\nimpl<T: 'static, W: Bar<Output = T>> Foo<*mut T> for W {}\nfn main() {}\n",
        // (postgres-types' FromSql, with only a lifetime; valuable's Listable for `Rc<T>` and `Rc<[T]>`, beside `&Path`)
        "trait FromSql<'a> {}\nimpl<'a> FromSql<'a> for i8 {}\nimpl<'a, T: FromSql<'a>> FromSql<'a> for Vec<T> {}\nimpl<'a> FromSql<'a> for Vec<u8> {}\nfn main() {}\n",
        "use std::rc::Rc;\ntrait Valuable {}\ntrait Listable {}\nimpl<T: ?Sized + Listable> Listable for Rc<T> {}\nimpl<T: Valuable> Listable for Rc<[T]> {}\nimpl Listable for &std::path::Path {}\nfn main() {}\n",
        // (std's traits a type of the crate's own does not implement: Display, Future (aws-smithy-async's
        // NowOrLater), Into<String>, Add)
        "use std::fmt::Display;\npub struct L;\npub struct W<T>(T);\npub trait Show {}\nimpl<T: Display> Show for W<T> {}\nimpl Show for W<L> {}\nfn main() {}\n",
        "use std::future::Future;\nuse std::pin::Pin;\nuse std::task::{Context, Poll};\npub enum OnlyReady {}\npub struct NowOrLater<T, F>(Option<T>, Option<F>);\nimpl<T, F> Future for NowOrLater<T, F> where F: Future<Output = T> { type Output = T; fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<T> { Poll::Pending } }\nimpl<T> Future for NowOrLater<T, OnlyReady> { type Output = T; fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<T> { Poll::Pending } }\nfn main() {}\n",
        "pub struct L;\npub struct W<T>(T);\npub trait Show {}\nimpl<T: Into<String>> Show for W<T> {}\nimpl<T: std::ops::Add<Output = T>> Show for Option<T> {}\nimpl Show for W<L> {}\nimpl Show for Option<L> {}\nfn main() {}\n",
        // (ptr_meta's Pointee for every sized T and for std's unsized types)
        "pub unsafe trait Pointee {}\nunsafe impl<T> Pointee for T {}\nunsafe impl<T> Pointee for [T] {}\nunsafe impl Pointee for str {}\nunsafe impl Pointee for std::ffi::CStr {}\nunsafe impl Pointee for std::ffi::OsStr {}\nfn main() {}\n",
        // (an impl's own bound for a type with the other impl's parameter in it, where no downstream crate's type can
        // stand: `Vec<T>: Z` beside `impl<T: Z> V for Q<T>`, no impl for a tuple)
        "trait V {}\ntrait Tr {}\ntrait Z {}\nstruct W<X>(X);\nstruct Q<T>(T);\nimpl<X: V> Tr for W<X> {}\nimpl<T> Tr for W<Q<Vec<T>>> {}\nimpl<T: Z> V for Q<T> {}\nfn main() {}\n",
        "trait V {}\ntrait Tr {}\nstruct W<X>(X);\nimpl<X: V> Tr for W<X> {}\nimpl<T> Tr for W<(T, u8)> {}\nimpl V for (u8, u16) {}\nfn main() {}\n",
        // (a trait object is no downstream crate's type: postgres-types' `impl<T: ToSql> Sealed for T` beside `impl Sealed
        // for Box<dyn ToSql + Sync + '_>`, with `impl<T: ToSql> ToSql for Box<T>` for sized Ts only)
        "pub trait ToSql {}\nmod sealed { pub trait Sealed {} }\nimpl<T: ToSql> ToSql for Box<T> {}\nimpl<T: ToSql> ToSql for Box<[T]> {}\nimpl<T> ToSql for &T where T: ToSql {}\nimpl ToSql for u8 {}\nimpl sealed::Sealed for &dyn ToSql {}\nimpl sealed::Sealed for Box<dyn ToSql + Sync + '_> {}\nimpl<T> sealed::Sealed for T where T: ToSql {}\nfn main() {}\n",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    }
    // (rejected, E0119: an impl meets the bound, `impl Encode<Buf> for u8`; the bound's argument is the other impl's
    // parameter, which a downstream crate's type may be; or the type is a Box of one)
    for source in [
        "trait Encode<W> {}\nstruct Buf;\nimpl Encode<Buf> for u8 {}\nimpl<T: Encode<Buf>> Encode<Buf> for Vec<T> {}\nimpl Encode<Buf> for Vec<u8> {}\nfn main() {}\n",
        "trait Foo<P> {}\nstruct Q<T>(T);\nimpl<P, T: Foo<P>> Foo<P> for Option<T> {}\nimpl<P, T> Foo<P> for Option<Q<T>> {}\nfn main() {}\n",
        "trait Foo<P> {}\nstruct Q<T>(T);\nimpl<T: Foo<u8>> Foo<u8> for Option<T> {}\nimpl<T> Foo<u8> for Option<Q<T>> {}\nimpl Foo<u8> for Q<i32> {}\nfn main() {}\n",
        "trait Foo<P> {}\nimpl<T: Foo<u8>> Foo<u8> for Option<T> {}\nimpl<T> Foo<u8> for Option<Box<T>> {}\nfn main() {}\n",
        // (std's trait that the crate's type has, by an impl or a derive, or that a std type may get)
        "use std::fmt::Display;\npub struct L;\npub struct W<T>(T);\npub trait Show {}\nimpl<T: Display> Show for W<T> {}\nimpl Show for W<L> {}\nimpl Display for L { fn fmt(&self, _: &mut std::fmt::Formatter) -> std::fmt::Result { Ok(()) } }\nfn main() {}\n",
        "#[derive(Debug)]\npub struct L;\npub struct W<T>(T);\npub trait Show {}\nimpl<T: std::fmt::Debug> Show for W<T> {}\nimpl Show for W<L> {}\nfn main() {}\n",
        "pub struct L;\npub struct W<T>(T);\npub trait Show {}\nimpl<T: Into<String>> Show for W<T> {}\nimpl Show for W<L> {}\nimpl From<L> for String { fn from(_: L) -> String { String::new() } }\nfn main() {}\n",
        "pub struct W<T>(T);\npub trait Show {}\nimpl<T: std::fmt::Display> Show for W<T> {}\nimpl Show for W<Vec<u8>> {}\nfn main() {}\n",
        // (an impl that may be one for the type, its parameter being any type: `impl<T: V> V for [T]` beside valuable's pair,
        // `impl V for Vec<u8>` for `Vec<T>`, `impl<T: Z> V for Q<T>` with T a downstream crate's type)
        "use std::rc::Rc;\ntrait V {}\nimpl<T: ?Sized + V> V for Rc<T> {}\nimpl<T: V> V for Rc<[T]> {}\nimpl<T: V> V for [T] {}\nfn main() {}\n",
        "trait V {}\ntrait Tr {}\nstruct W<X>(X);\nimpl<X: V> Tr for W<X> {}\nimpl<T> Tr for W<Vec<T>> {}\nimpl V for Vec<u8> {}\nfn main() {}\n",
        "trait V {}\ntrait Tr {}\ntrait Z {}\nstruct W<X>(X);\nstruct Q<T>(T);\nimpl<X: V> Tr for W<X> {}\nimpl<T> Tr for W<Q<T>> {}\nimpl<T: Z> V for Q<T> {}\nfn main() {}\n",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.iter().any(|d| d.msg.contains("conflicting implementations")), "{source}: {diagnostics:?}");
    }
}

#[test]
fn overlap_through_aliases_and_trait_objects_as_rustc_does() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (accepted)
    for source in [
        // (valuable's `impl Valuable for NonZeroU8`, std's alias of `NonZero<u8>`, is no impl for a slice; nor one for
        // the program's alias of a struct)
        "use std::rc::Rc;\nuse std::num::NonZeroU8;\ntrait Valuable {}\nimpl<T: ?Sized + Valuable> Valuable for Rc<T> {}\nimpl<T: Valuable> Valuable for Rc<[T]> {}\nimpl Valuable for NonZeroU8 {}\nfn main() {}\n",
        "use std::rc::Rc;\ntrait Valuable {}\nstruct S;\ntype A = S;\nimpl<T: ?Sized + Valuable> Valuable for Rc<T> {}\nimpl<T: Valuable> Valuable for Rc<[T]> {}\nimpl Valuable for A {}\nfn main() {}\n",
        // (metrics' `T: Into<SharedString>`, an alias of the program's with no parameters: the impls of From for the
        // type it names decide)
        "use std::sync::Arc;\nmod cow {\n    use std::sync::Arc;\n    pub struct Cow<'a, T: ?Sized + 'a>(&'a T);\n    impl<'a, T> From<&'a T> for Cow<'a, T> { fn from(t: &'a T) -> Self { Cow(t) } }\n    impl<'a, T> From<Arc<T>> for Cow<'a, T> { fn from(_: Arc<T>) -> Self { todo!() } }\n    impl From<String> for Cow<'_, str> { fn from(_: String) -> Self { todo!() } }\n}\npub type SharedString = cow::Cow<'static, str>;\npub struct KeyName(SharedString);\nimpl<T> From<T> for KeyName where T: Into<SharedString> { fn from(n: T) -> Self { KeyName(n.into()) } }\npub trait IntoLabels {}\npub struct Key;\nimpl<T> From<T> for Key where T: Into<KeyName> { fn from(_: T) -> Self { Key } }\nimpl<N, L> From<(N, L)> for Key where N: Into<KeyName>, L: IntoLabels { fn from(_: (N, L)) -> Self { Key } }\nfn main() { let _ = Arc::new(1); }\n",
        // (a Box of a trait object of the program's trait meets no bound of the program's trait its trait and
        // supertraits are not, and that no impl is one for: rmcp's `impl<R: ServiceRole> Service<R> for Box<dyn
        // DynService<R>>` beside `impl<H: ClientHandler> Service<RoleClient> for H`)
        "pub trait ServiceRole: 'static {}\npub struct RoleClient;\nimpl ServiceRole for RoleClient {}\npub trait Service<R: ServiceRole>: 'static { fn f(&self) {} }\npub trait DynService<R: ServiceRole> { fn g(&self) {} }\npub trait ClientHandler: 'static { fn h(&self) {} }\nimpl<T: ClientHandler + ?Sized> ClientHandler for Box<T> {}\nimpl<R: ServiceRole> Service<R> for Box<dyn DynService<R>> {}\nimpl<H: ClientHandler> Service<RoleClient> for H {}\nfn main() {}\n",
        "pub trait DynService<R> { fn g(&self) {} }\npub trait Service<R> { fn f(&self) {} }\npub trait ClientHandler { fn h(&self) {} }\npub struct RoleClient;\nimpl<R> Service<R> for Box<dyn DynService<R>> {}\nimpl<H: ClientHandler> Service<RoleClient> for H {}\nfn main() {}\n",
        "pub trait ClientHandler { fn h(&self) {} }\npub trait Mid {}\npub trait DynService: Mid + Send { fn g(&self) {} }\npub trait Service<R> { fn f(&self) {} }\nimpl<T: ClientHandler + ?Sized> ClientHandler for Box<T> {}\nimpl ClientHandler for dyn Mid {}\nimpl<R> Service<R> for Box<dyn DynService + Send + 'static> {}\nimpl<H: ClientHandler, R> Service<R> for H {}\nfn main() {}\n",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    }
    // (rejected, E0119)
    for source in [
        // (through an alias, of a slice or of a reference, or a std alias whose impls may be one)
        "use std::rc::Rc;\ntrait Valuable {}\ntype Sl<T> = [T];\nimpl<T: ?Sized + Valuable> Valuable for Rc<T> {}\nimpl<T: Valuable> Valuable for Rc<[T]> {}\nimpl<T> Valuable for Sl<T> {}\nfn main() {}\n",
        "use std::rc::Rc;\ntrait V {}\nimpl<T: ?Sized + V> V for Rc<T> {}\nimpl<T: V> V for Rc<[T]> {}\ntype A = [u8];\nimpl V for A {}\nimpl V for u8 {}\nfn main() {}\n",
        "use std::rc::Rc;\ntrait V {}\nimpl<T: ?Sized + V> V for Rc<T> {}\nimpl<T: V> V for Rc<[T]> {}\ntype Sl<T> = [T];\nimpl<T: V> V for Sl<T> {}\nfn main() {}\n",
        "trait V {}\nstruct W<T>(T);\nimpl<T: V> V for W<T> {}\nimpl V for W<[u8; 2]> {}\nimpl V for core::num::NonZeroU8 {}\nimpl<const N: usize> V for [u8; N] {}\nfn main() {}\n",
        "trait V {}\nstruct W<T>(T);\nimpl<T: V> V for W<T> {}\nimpl V for W<&str> {}\ntype Txt<'a> = &'a str;\nimpl<'a> V for Txt<'a> {}\nfn main() {}\n",
        "mod cow {\n    pub struct Cow<'a, T: ?Sized + 'a>(&'a T);\n    impl From<String> for Cow<'_, str> { fn from(_: String) -> Self { todo!() } }\n    impl<A, B> From<(A, B)> for Cow<'_, str> { fn from(_: (A, B)) -> Self { todo!() } }\n}\npub type SharedString = cow::Cow<'static, str>;\npub struct KeyName(SharedString);\nimpl<T> From<T> for KeyName where T: Into<SharedString> { fn from(n: T) -> Self { KeyName(n.into()) } }\npub trait IntoLabels {}\npub struct Key;\nimpl<T> From<T> for Key where T: Into<KeyName> { fn from(_: T) -> Self { Key } }\nimpl<N, L> From<(N, L)> for Key where N: Into<KeyName>, L: IntoLabels { fn from(_: (N, L)) -> Self { Key } }\nfn main() {}\n",
        "mod cow { pub struct Cow<'a, T: ?Sized + 'a>(&'a T); }\npub type SharedString = std::borrow::Cow<'static, str>;\npub struct KeyName(SharedString);\nimpl<T> From<T> for KeyName where T: Into<SharedString> { fn from(n: T) -> Self { KeyName(n.into()) } }\npub trait IntoLabels {}\npub struct Key;\nimpl<T> From<T> for Key where T: Into<KeyName> { fn from(_: T) -> Self { Key } }\nimpl<N, L> From<(N, L)> for Key where N: Into<KeyName>, L: IntoLabels { fn from(_: (N, L)) -> Self { Key } }\nfn main() {}\n",
        // (the trait object's supertrait, an impl for the object, or a blanket impl for a `?Sized` parameter its trait
        // meets)
        "pub trait ClientHandler { fn h(&self) {} }\npub trait DynService: ClientHandler { fn g(&self) {} }\npub trait Service { fn f(&self) {} }\nimpl<T: ClientHandler + ?Sized> ClientHandler for Box<T> {}\nimpl Service for Box<dyn DynService> {}\nimpl<H: ClientHandler> Service for H {}\nfn main() {}\n",
        "pub trait ClientHandler { fn h(&self) {} }\npub trait DynService<R> { fn g(&self) {} }\npub trait Service<R> { fn f(&self) {} }\npub struct RoleClient;\nimpl ClientHandler for Box<dyn DynService<RoleClient>> {}\nimpl<R> Service<R> for Box<dyn DynService<R>> {}\nimpl<H: ClientHandler> Service<RoleClient> for H {}\nfn main() {}\n",
        "pub trait ClientHandler { fn h(&self) {} }\npub trait DynService { fn g(&self) {} }\npub trait Service { fn f(&self) {} }\nimpl<T: ?Sized + DynService> ClientHandler for T {}\nimpl<T: ClientHandler + ?Sized> ClientHandler for Box<T> {}\nimpl Service for Box<dyn DynService> {}\nimpl<H: ClientHandler> Service for H {}\nfn main() {}\n",
        "pub trait ClientHandler { fn h(&self) {} }\npub trait DynService { fn g(&self) {} }\npub trait Service { fn f(&self) {} }\nimpl ClientHandler for dyn DynService {}\nimpl<T: ClientHandler + ?Sized> ClientHandler for Box<T> {}\nimpl Service for Box<dyn DynService> {}\nimpl<H: ClientHandler> Service for H {}\nfn main() {}\n",
        "pub trait ClientHandler { fn h(&self) {} }\npub trait Mid: ClientHandler {}\npub trait DynService: Mid + Send { fn g(&self) {} }\npub trait Service<R> { fn f(&self) {} }\nimpl<T: ClientHandler + ?Sized> ClientHandler for Box<T> {}\nimpl<R> Service<R> for Box<dyn DynService + Send + 'static> {}\nimpl<H: ClientHandler, R> Service<R> for H {}\nfn main() {}\n",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.iter().any(|d| d.msg.contains("conflicting implementations")), "{source}: {diagnostics:?}");
    }
}

#[test]
fn macro_rules_an_expansion_defines_again_as_rustc_does() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (each call's definition for the calls after it: wide's `impl_formatting_trait!` in each `define_simd!` call,
    // which gave the last type's impls for every call, E0119)
    for source in [
        "macro_rules! define {\n    ($S:ident) => {\n        pub struct $S(u8);\n        macro_rules! fmt_impl {\n            ($Trait:path) => {\n                impl $Trait for $S {\n                    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result { write!(f, \"{}\", self.0) }\n                }\n            };\n        }\n        fmt_impl!(core::fmt::Debug);\n        fmt_impl!(core::fmt::Display);\n    };\n}\ndefine!(A);\ndefine!(B);\ndefine!(C);\nfn main() { println!(\"{:?} {} {:?}\", A(1), B(2), C(3)); }\n",
        "macro_rules! define {\n    ($S:ident) => {\n        pub struct $S(u8);\n        macro_rules! inner { () => { impl $S { pub fn get(&self) -> u8 { self.0 } } }; }\n        inner!();\n    };\n}\ndefine!(A);\ndefine!(B);\nfn main() { let _ = (A(1).get(), B(2).get()); }\n",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    }
}

#[test]
fn arrows_in_macro_calls_a_body_makes_bind_nothing_as_rustc_does() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (enumflags2's `for_each_uint!`, whose body calls `implement! { u8 => }`: no match arm binds `u8` there, and hygiene
    // made it `u8__mh`)
    for source in [
        "macro_rules! for_each_uint {\n    ( $d:tt $tyvar:ident $dd:tt $docattr:ident => $($input:tt)* ) => {\n        macro_rules! implement {\n            ( $d $tyvar:ty => $d($d $docattr:meta)? ) => { $($input)* }\n        }\n        implement! { u8 => }\n        implement! { u16 => doc(hidden) }\n    }\n}\npub trait A { fn a(self) -> Self; }\nfor_each_uint! { $ty $hide_docs => impl A for $ty { fn a(self) -> Self { self } } }\nfn main() { println!(\"{}\", 3u8.a()); }\n",
        "macro_rules! pick { (u8 => $v:expr) => { $v as u8 }; (u16 => $v:expr) => { $v as u16 } }\nmacro_rules! both { ($e:expr) => {{\n    let a: u8 = pick!(u8 => 1);\n    let b: u16 = pick!(u16 => 2);\n    let c = match (a, b).0.checked_add(1) { Some(k) => k as i32, None => 0 };\n    let d = match [a, 3][1] { k => k as i32 + $e };\n    (a, b, c, d)\n}} }\nfn main() { let k = 50; println!(\"{:?}\", both!(k)); }\n",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    }
}

#[test]
fn a_consts_type_projects_the_impls_parameter_inside_it_as_rustc_does() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    // (enumflags2's `pub const CONST_TOKEN: ConstToken<T, T::Numeric>` in `impl<T> BitFlags<T> where T: BitFlag`, and
    // elliptic-curve's `Odd<C::Uint>`: the projection is not the whole type, and `T` was not found)
    for source in [
        "pub trait B { type N; }\npub struct W<T>(T);\nimpl<T> W<T> where T: B {\n    pub const NONE: Option<T::N> = None;\n}\nfn main() {}\n",
        "pub trait B { type N; }\npub struct W<T>(T);\nimpl<T> W<T> where T: B {\n    pub const NONE: Option<<T as B>::N> = None;\n}\nfn main() {}\n",
        "pub trait B { type N; }\npub struct Tok<T, N>(Option<T>, Option<N>);\npub struct W<T>(T);\nimpl<T> W<T> where T: B {\n    pub const NONE: Tok<T, Option<T::N>> = Tok(None, None);\n}\nimpl B for u8 { type N = u16; }\nfn main() { let _t = W::<u8>::NONE; }\n",
        "pub trait B { type N: Default + std::fmt::Debug + 'static; fn n() -> Self::N; }\npub struct W<T>(T);\nimpl<T> W<T> where T: B {\n    pub const NONE: Option<T::N> = None;\n    pub const EMPTY: &'static [T::N] = &[];\n    pub const PAIR: (Option<T::N>, u8) = (None, 7);\n    pub fn get() -> Option<T::N> { Self::NONE }\n}\nimpl B for u8 { type N = u16; fn n() -> u16 { 3 } }\nimpl B for i8 { type N = String; fn n() -> String { \"s\".into() } }\nfn main() {\n    let a = W::<u8>::NONE;\n    let b: Option<u16> = W::<u8>::get();\n    println!(\"{:?} {:?} {} {:?}\", a, b, W::<i8>::EMPTY.len(), W::<u8>::PAIR);\n    let c: Option<String> = W::<i8>::NONE;\n    println!(\"{:?} {:?}\", c.unwrap_or_default(), u8::n());\n}\n",
    ] {
        let diagnostics = check(source);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    }
    // (a use still compares the type the impl selects, `u8`'s `N` = `u16`, E0308)
    let source = "pub trait B { type N; }\npub struct W<T>(T);\nimpl<T: B> W<T> {\n    pub const X: Option<T::N> = None;\n}\nimpl B for u8 { type N = u16; }\nfn main() { let x: Option<u32> = W::<u8>::X; }\n";
    let diagnostics = check(source);
    assert!(diagnostics.iter().any(|d| d.line == 7 && d.msg.contains("mismatched types")), "{diagnostics:?}");
}

#[test]
fn scoped_local_lints_follow_the_binding_and_its_reads() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, message, line) in [
        ("#![deny(unused_variables)]\nfn f(\n  #[allow(unused_variables)] x: i32,\n  y: i32,\n) {} fn main() {}", "unused variable: `y`", 4),
        ("#[deny(unused_mut)] fn f() {\n#[allow(unused_mut)] let mut a = 1;\nlet mut b = 2;\n} fn main() {}", "mutable: `b`", 3),
        ("#![deny(unused_mut)]\nfn main() { let _ = |(mut x, _): (u8, u8)| (); }", "mutable: `x`", 2),
        ("#![deny(unused_assignments)]\nfn main() {\nlet mut x = 1;\nx = 2; assert_eq!(x, 2); }", "assigned to `x`", 3),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(message)), "{src} {ds:?}");
    }
    for src in [
        "#![deny(unused_assignments)]\nfn main() { let mut x = 1; x = x + 1; assert_eq!(x, 2); }",
        "#![deny(unused_mut)]\nfn main() { let _ = |(mut x, _): (u8, u8)| { x += 1; x }; }",
        "#![deny(dead_code)]\nfn main() { struct R<T> { n: T } type A = R<u16>; let f = |A { n }| n; let _: u16 = f(R { n: 1 }); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn unit_receiver_traits_respect_lexical_imports_and_shadowing() {
    let check = |body: &str| {
        let src = format!("mod a {{ pub trait Ping {{ fn ping(self); }} impl Ping for () {{ fn ping(self) {{}} }} }}\nfn main() {{ {body} }}");
        Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(&src)
    };
    for body in ["use a::Ping as _; ().ping();", "use a::*; ().ping();"] {
        let ds = check(body);
        assert!(ds.is_empty(), "{body} {ds:?}");
    }
    for body in ["use a::*; struct Ping; ().ping();", "().ping();"] {
        let ds = check(body);
        assert!(ds.iter().any(|d| d.msg.contains("no method")), "{body} {ds:?}");
    }
}

#[test]
fn block_tail_drop_lint_observes_the_edition_and_borrowed_receivers() {
    let check = |edition, body: &str| {
        let src = format!("#![deny(tail_expr_drop_order)]\nstruct Guard; impl Drop for Guard {{ fn drop(&mut self) {{}} }}\nimpl Guard {{ fn len(&self) -> usize {{ 0 }} }}\nfn main() {{ let _ = {{ {body} }}; }}");
        Session::new(Options { edition, jobs: 1, ..Options::default() }).check(&src)
    };
    for body in ["let g = Guard; g.len() + Guard.len()", "let g = Guard; Guard.len() + g.len()"] {
        let ds = check(2021, body);
        assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("relative drop order")), "{ds:?}");
        let ds = check(2024, body);
        assert!(ds.is_empty(), "{ds:?}");
    }
    for body in ["let g = Guard; g.len()", "let g = Guard; drop(g); Guard.len()", "let g = Guard; (g.len(), Guard)"] {
        let ds = check(2021, body);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn projections_obey_the_assumptions_of_their_declaration() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(&format!("{src} fn main() {{}}"));
    for src in [
        "struct S; trait Read { type Out; } enum E<'a> where &'a S: Read { V(<&'a S as Read>::Out) }",
        "trait Base { type Out; } trait Ext: Base { const K: Self::Out; } impl<T: Base<Out=u8>> Ext for T { const K: u8 = 1; }",
        "trait Base { type Out; } trait Ext: Base { const K: Self::Out; } impl<T: Base> Ext for T { const K: T::Out = panic!(); }",
        "trait A {} trait B: A {} trait C {} impl A for &dyn C {} impl B for &dyn C {}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
    for (src, msg) in [
        ("trait Base { type Out; } trait Ext<T: Base> { const K: T::Out; } impl<T: Base> Ext<T> for () { const K: T::Out = 7u8; }", "E0308"),
        ("struct S; trait Read { type Out; } enum E<'a> { V(<&'a S as Read>::Out) }", "E0277"),
        ("trait Base { type Out; } trait Ext: Base { const K: Self::Out; } impl<T: Base> Ext for T { const K: u8 = 1; }", "E0326"),
        ("trait A {} trait B: A {} trait C {} impl<'a> A for &'a (dyn C + 'static) {} impl B for &dyn C {}", "E0308"),
        ("trait A { const N: usize; } impl A<N\n = 3> for () {}", "associated const equality"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 1 && d.msg.contains(msg)), "{src} {ds:?}");
    }
}

#[test]
fn braced_macro_calls_and_forwarded_expressions_end_statements() {
    let src = r#"
        macro_rules! make { ($e:expr) => { let _: fn(i32) -> i32 = { $e |x| x }; } }
        fn main() {
            println! { "ok" }
            [1];
            make!(if true {});
            let _: usize = vec! { 1, 2 }.len();
        }
    "#;
    let ds = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn static_initializers_distinguish_addresses_and_reads() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(&format!("{src} fn main() {{}}"));
    let valid = "struct Node { link: &'static Node } static A: Node = Node { link: &A };";
    let ds = check(valid);
    assert!(ds.is_empty(), "{ds:?}");
    for (src, detail) in [
        ("extern \"C\" { static EXTERN: u8; }\nstatic mut PTR: *const &u8 = [unsafe { &EXTERN }].as_ptr();", "dangling pointer"),
        ("use std::cell::UnsafeCell; static N: u32 = 0;\nconst CELL: &UnsafeCell<u32> = unsafe { &*(&N as *const _ as *const UnsafeCell<u32>) };", "read-only memory"),
        ("const fn load(x: &u32) -> u32 { unsafe { std::ptr::read(x) } }\nstatic S: u32 = load(&S);", "access itself"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(detail)), "{src} {ds:?}");
    }
}

#[test]
fn patterns_constrain_const_arguments_and_reference_lifetimes() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(&format!("{src} fn main() {{}}"));
    let constants = "trait Key<'a> { const VALUE: &'a u32; }
        impl<'a> Key<'a> for () { const VALUE: &'a u32 = &42; }";
    let ds = check(&format!("{constants}
        fn good(x: &u32) {{ match x {{ <() as Key<'static>>::VALUE => (), _ => () }} }}"));
    assert!(ds.is_empty(), "{ds:?}");
    let ds = check(&format!("{constants}
        fn bad<'a>(x: &'static u32) {{ match x {{ <() as Key<'a>>::VALUE => (), _ => () }} }}"));
    assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains("lifetime may not live long enough")), "{ds:?}");
    for src in [
        "struct Marker<const N: usize>; fn f() { match Marker { x @ Marker::<4> => { let _: Marker<4> = x; } } }",
        "struct N; struct Wrap<const N: usize = 2, T = N>(T); fn f() -> Wrap { Wrap(N) }",
        "struct Slots<const N: usize>; impl<const K: usize> Slots<K> { const WIDTH: usize = K + 1; }
         struct Row { data: [u8; Slots::<4>::WIDTH] } fn f(r: Row) -> [u8; 5] { r.data }",
        "enum One { Only } fn f() { One::Only = One::Only; }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn constructor_and_repeat_inference_respect_their_context() {
    for src in [
        "enum E { A(String), B(String) } fn choose(x: u8) { loop { let f = match x { 0 => break, 1 => E::A, _ => E::B }; let _: E = f(String::new()); break; } }",
        "struct Flag(bool); impl std::ops::Not for Flag { type Output = bool; fn not(self) -> bool { !self.0 } } fn check() { assert!(Flag(true)); }",
        "#[derive(Default, Clone)] struct Slot<T>(T); impl Copy for Slot<u16> {} fn require<T: Copy>(_: T) {} fn test() { require(Slot::default()); [Slot::default(); 3]; }",
        "struct Wrapper(u32); impl std::ops::Deref for Wrapper { type Target = u32; fn deref(&self) -> &u32 { &self.0 } } fn get(x: &Wrapper) -> u32 { let &n: &u32 = x; n }",
        "enum Kind { V = { mod inner { pub struct Unit; } let _ = inner::Unit; 2 } }",
    ] {
        let ds = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(&format!("{src} fn main() {{}}"));
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn coherence_checks_substitutions_and_reports_unresolved_pointees() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(&format!("{src} fn main() {{}}"));
    for (src, line, detail) in [
        ("trait Assoc { type P; } impl Assoc for () {\n type P = *mut Undefined; }\nstruct Use(<() as Assoc>::P);", 2, "cannot find type `Undefined`"),
        ("trait Same<X> {} impl<T> Same<i16> for T {}\nimpl<X> Same<X> for u16 {}", 2, "conflicting implementations"),
        ("#![deny(coherence_leak_check)]\ntrait Export {} impl<A, R> Export for &dyn Fn(A) -> R {}\nimpl<A, R> Export for &dyn for<'a> Fn(&'a A) -> R {}", 3, "coherence_leak_check"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(detail)), "{src} {ds:?}");
    }
    for src in [
        "trait Local {} trait Tag {} impl<T: Local> Tag for T {} impl Tag for u16 {}",
        "trait Tag<X> {} impl<T> Tag<i16> for T {} impl Tag<u32> for i16 {}",
        "trait Local {} trait Tag<X> {} impl<T> Tag<u8> for T {} impl<X: Local> Tag<X> for i16 {}",
        "trait Mark<P> {} struct S<T>(T); impl<P, T: Mark<P>> Mark<P> for Option<T> {}
         impl<T> Mark<*mut T> for Option<S<T>> {}
         trait Base { type Item; } impl<T, V: Base<Item = T>> Mark<*mut T> for V {}",
        "fn data<const N: usize>() -> &'static [u8; N] { &[7; N] }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src} {ds:?}");
    }
}

#[test]
fn const_byte_writes_are_checked_when_the_pointer_is_read() {
    let check = |src: &str| Session::new(Options { jobs: 1, edition: 2021, ..Options::default() }).check(src);
    let setup = "const C: () = unsafe { let mut r = &42; let p: *mut _ = &mut r;\n*(p as *mut u8) = 0;\n";
    let ds = check(&format!("{setup}let x = *r; }}; fn main() {{}}"));
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(ds[0].line == 3 && ds[0].msg.contains("parts of a pointer"), "{ds:?}");
    for src in [
        format!("{setup}}}; fn main() {{}}"),
        "fn f() -> impl Copy { const _: () = (); 0u8 } fn main() {}".into(),
        "const C: () = unsafe { let r = &42; let p = &r as *const _ as *const &i32; let x = p.read(); }; fn main() {}".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn pin_projection_and_unwind_safety_follow_the_stored_value() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, expected) in [
        ("use std::pin::{Pin, pin}; fn f<T>(x: &mut T, call: impl FnOnce(Pin<&mut T>)) { call(pin!(x)); } fn main() {}", "mismatched types"),
        ("use std::pin::Pin; use std::marker::PhantomPinned; fn main() { let mut x = PhantomPinned; let p = unsafe { Pin::new_unchecked(&mut x) }; p.get_mut(); }", "cannot be unpinned"),
        ("fn need(_: impl std::panic::UnwindSafe) {} fn main() { need(async { let mut a = 0; let x = &mut a; async {}.await; *x += 1; }); }", "unwind boundary"),
        ("use std::fs::File; fn main() { let x: Option<&str> = None; let _ = File::open(x); }", "AsRef<Path>"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "use std::pin::{Pin, pin}; fn f<T>(x: &mut T, call: impl FnOnce(Pin<&mut &mut T>)) { call(pin!(x)); } fn main() {}",
        "use std::pin::Pin; fn main() { let mut x = 42; let p = Pin::new(&mut x); *p.get_mut() += 1; }",
        "fn need(_: impl std::panic::UnwindSafe) {} fn main() { need(async { let mut a = 0; let x = &mut a; *x += 1; async {}.await; }); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn older_macro_tokens_and_forwarded_statements_keep_their_meaning() {
    let check = |edition, src: &str| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(src);
    let lifetime = "macro_rules! m { ('r # name) => {}; ($l:lifetime) => {compile_error!(\"new lifetime\")}; } m!('r#name); fn main() {}";
    let string = r#"macro_rules! m { (c $s:literal) => {}; ($s:literal) => {compile_error!("new literal")}; } m!(c"ok"); fn main() {}"#;
    for src in [lifetime, string] {
        for edition in [2015, 2018] {
            let ds = check(edition, src);
            assert!(ds.is_empty(), "{src}: {ds:?}");
        }
        assert!(check(2021, src).iter().any(|d| d.msg.contains("new ")), "{src}");
    }
    for src in [
        "macro_rules! m { ($s:stmt) => {{ $s }}; } fn main() { m!(#[allow(unused)] let t = 7); }",
        "macro_rules! m { ($e:expr) => {{ (|x| $e)(9u8) }}; } fn main() { let x = false; let _: bool = m!(x); }",
        "fn main() { let x = 9; let _: u64 = x.clone(); let _: (u64,) = (#[cfg(any())] false, x); }",
        "fn main() { let _: () = (#[cfg(any())] 1, #[cfg(any())] 2); }",
        "fn f<T: Send + 'static>(x: T) { panic!(x) } fn main() { panic!(\"{\") }",
    ] {
        let ds = check(2018, src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn moves_across_try_closure_patterns_and_trait_calls() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (src, expected) in [
        ("fn f(x: Option<String>) -> Option<()> { let _s = x?; let _t = x?; Some(()) } fn main() {}", "moved value"),
        ("fn f(mut x: &[&[i32]]) -> i32 { x[0][{ x = &[]; 0 }] } fn main() {}", "cannot assign"),
        ("fn main() { let a = vec![String::new()]; let _ = a.iter().enumerate().find(|(_, &s)| s.is_empty()); }", "cannot move out"),
        ("trait T { fn take(self); } impl T for i32 { fn take(self) {} } fn twice<U: T>(x: U) { x.take(); x.take(); } fn main() { twice(1); }", "moved value"),
        ("use std::marker::PhantomData; #[derive(Clone, Copy)] struct W<T>(PhantomData<T>); trait S { fn h<T>(&self, x: W<T>); fn f<T>(&self, x: W<T>) { self.h(x); self.h(x); } } fn main() {}", "moved value"),
        ("struct S<T: 'static>(&'static T); impl<T> Copy for S<T> where S<T>: Copy {} impl<T> Clone for S<T> { fn clone(&self) -> Self { *self } } fn main() {}", "cannot move out"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(expected)), "{src}: {ds:?}");
    }
    for src in [
        "fn f(x: Option<u32>) -> Option<u32> { Some(x? + x?) } fn main() {}",
        "fn f(mut x: &[&[i32]; 1]) -> i32 { x[0][{ x = &[&[0]]; 0 }] } fn main() {}",
        "fn main() { let a = vec![1]; let _ = a.iter().enumerate().find(|(_, &s)| s == 1); }",
        "use std::marker::PhantomData; #[derive(Clone, Copy)] struct W<T>(PhantomData<T>); trait S { fn h<T>(&self, x: W<T>); fn f<T: Copy>(&self, x: W<T>) { self.h(x); self.h(x); } } fn main() {}",
        "struct X<T>(T); impl<T: Clone> Clone for X<T> { fn clone(&self) -> Self { X(self.0.clone()) } } struct Y; fn main() { let x = X(Y); let r = &x; let _: &X<Y> = r.clone(); }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn bare_callable_objects_respect_edition_and_extension_traits_infer_float_receivers() {
    let check = |src: &str, edition| Session::new(Options { edition, jobs: 1, ..Options::default() }).check(src);
    let bare = "fn invoke(f: &mut FnMut(u32)) { f(5); } fn main() {}";
    assert!(check(bare, 2018).is_empty());
    assert!(!check(bare, 2021).is_empty());
    assert!(check(&format!("#![deny(bare_trait_objects)]\n{bare}"), 2018).iter().any(|d| d.msg.contains("bare_trait_objects")));
    assert!(check(&bare.replace("FnMut", "dyn FnMut"), 2021).is_empty());

    let source = r#"
        trait Read { fn try_into(self) -> Result<u32, ()>; }
        impl Read for &f32 { fn try_into(self) -> Result<u32, ()> { Ok(*self as u32) } }
        fn main() { let _: u32 = 5.0.try_into().unwrap(); }
    "#;
    let ds = check(source, 2018);
    assert!(ds.is_empty(), "{ds:?}");
    assert!(!check(&source.replace("5.0", "5.0f64"), 2018).is_empty());
}

#[test]
fn small_recursion_limits_cover_auto_traits_and_attribute_expansion() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"#![recursion_limit="2"]
struct Inner(u8);
struct Outer(Inner);
fn need<T: Send>() {}
fn main() { need::<Outer>(); }"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 5 && d.msg.contains("overflow evaluating")), "{ds:?}");
    assert!(check(&src.replace("\"2\"", "\"3\"")).is_empty());
    assert!(check(&src.replace("fn need", "unsafe impl Send for Outer {} fn need")).is_empty());
    let ds = check("#![recursion_limit=\"1\"]\n#![unavailable]\n#![unavailable]\nfn main() {}");
    assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains("recursion limit")), "{ds:?}");
    let ds = check("const N: usize = {\n !let x = 1; 0 };\nstruct S([u8; N]); fn main() {}");
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("expected expression")), "{ds:?}");
}

#[test]
fn a_struct_can_shadow_a_primitive_in_the_type_namespace() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check("struct bool; fn f(x: bool) {} fn main() { f(true); }");
    assert!(ds.iter().any(|d| d.msg.contains("mismatched types")), "{ds:?}");
    for src in [
        "struct bool; fn f(x: std::primitive::bool) {} fn main() { f(true); }",
        "mod m { struct f32 { value: u8 } fn f(x: f32) -> u8 { x.value } } fn main() { let _: f32 = 1.0; }",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn copy_predicates_apply_to_array_elements_and_method_receivers() {
    let src = r#"
use std::marker::PhantomData;
#[derive(Copy, Clone)] struct Wrapper<T>(PhantomData<T>);
impl<T> Wrapper<T> { fn take(self) -> u8 { 1 } }
struct Pair<T>([Wrapper<T>; 2]);
trait Test { fn get(&self) -> u8; }
impl<T> Test for Pair<T> where Wrapper<T>: Copy {
    fn get(&self) -> u8 { let w = self.0[1]; self.0[0].take() + w.take() }
}
impl<T> Test for Wrapper<T> where Self: Copy {
    fn get(&self) -> u8 { let w = *self; w.take() }
}
fn main() {}
"#;
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    for other in ["", "where Wrapper<u8>: Copy", "where Self: Copy"] {
        let ds = check(&src.replace("where Wrapper<T>: Copy", other));
        assert!(ds.iter().any(|d| d.msg.contains("cannot move out")), "{ds:?}");
    }
}

#[test]
fn method_items_and_trait_results_need_enough_type_information() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let source = r#"
struct Wrap<T>(T);
trait Read { fn get(&self); }
impl Read for Wrap<u16> { fn get(&self) {} }
impl Read for Wrap<u32> { fn get(&self) {} }
trait Convert<T> { fn convert(self, n: usize) -> T; }
impl<U> Convert<u8> for Wrap<U> { fn convert(self, n: usize) -> u8 { 1 } }
impl<U> Convert<u16> for Wrap<U> { fn convert(self, n: usize) -> u16 { 2 } }
fn main() {
    let _: fn(&Wrap<u32>) = <Wrap<_>>::get;
    let v = Wrap(false).convert(1);
    let _: u16 = v;
}
"#;
    let ds = check(source);
    assert!(ds.is_empty(), "{ds:?}");
    for constraint in [": fn(&Wrap<u32>)", "let _: u16 = v;"] {
        let ds = check(&source.replace(constraint, ""));
        assert!(ds.iter().any(|d| d.msg.contains("type annotations needed")), "{ds:?}");
    }
    let source = r#"
use std::marker::PhantomData;
struct Wrap<T>(PhantomData<T>);
trait Read { type Out; fn get(&self) -> Self::Out { panic!() } }
impl<T> Read for Wrap<T> { type Out = T; }
fn main() { Wrap(PhantomData).get(); }
"#;
    let ds = check(source);
    assert!(ds.iter().any(|d| d.msg.contains("E0282")), "{ds:?}");
    let ds = check(&source.replace("Wrap(PhantomData).get()", "let _: u16 = Wrap(PhantomData).get()"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn object_field_coercion_infers_the_trait_argument() {
    let source = r#"
trait Read<T> {}
struct Reader;
impl Read<u16> for Reader {}
struct Holder<T> { reader: Box<dyn Read<T>> }
fn main() { Holder { reader: Box::new(Reader) }; }
"#;
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(source);
    assert!(ds.is_empty(), "{ds:?}");
    let ds = check(&source.replace("struct Holder", "impl Read<u32> for Reader {} struct Holder"));
    assert!(!ds.is_empty());
}

#[test]
fn overlap_uses_projection_equalities_and_structural_unwind_safety() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let projection = r#"
struct Local;
trait Id { type Out; }
impl<T> Id for T { type Out = T; }
trait Test {}
impl<T> Test for T where (): Id<Out = T> {}
impl<T: Iterator> Test for T {}
fn main() {}
"#;
    let ds = check(projection);
    assert!(ds.iter().any(|d| d.msg.contains("E0119") && d.msg.contains("`()`")), "{ds:?}");
    let ds = check(&projection.replace("(): Id", "Local: Id"));
    assert!(ds.is_empty(), "{ds:?}");
    let unwind = r#"
use std::panic::RefUnwindSafe;
struct Local(u8);
trait Test {}
impl<T: RefUnwindSafe> Test for T {}
impl Test for Local {}
fn main() {}
"#;
    let ds = check(unwind);
    assert!(ds.iter().any(|d| d.msg.contains("E0119")), "{ds:?}");
    let ds = check(&unwind.replace("Local(u8)", "Local(std::cell::Cell<u8>)"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn derived_equality_overlaps_a_generic_rhs_only_if_its_bounds_can_hold() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
use std::borrow::Borrow;
#[derive(PartialEq)]
struct Value<T>(T);
impl<T, Q> PartialEq<Q> for Value<T> where T: Borrow<Q>, Q: PartialOrd {
    fn eq(&self, _: &Q) -> bool { true }
}
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    let ord = r#"
impl<T, Q> PartialOrd<Q> for Value<T> where T: Borrow<Q>, Q: PartialOrd {
    fn partial_cmp(&self, _: &Q) -> Option<std::cmp::Ordering> { None }
}
"#;
    for overlap in [src.replace(", Q: PartialOrd", ""), format!("{src}{ord}")] {
        let ds = check(&overlap);
        assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains("E0119")), "{ds:?}");
    }
}

#[test]
fn nested_const_items_and_method_bounds_respect_generic_parameter_scopes() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
struct Value<T>(T);
impl<T> Value<T> {
    const MAKE: fn() = || { struct Inner(T); };
}
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("E0401")), "{ds:?}");
    let ds = check(&src.replace("struct Inner(T)", "struct Inner<U>(U)"));
    assert!(ds.is_empty(), "{ds:?}");
    let src = r#"
trait Test<A> {}
trait Run { fn go<B, C: Test<C>>(&self, x: C); }
impl Run for () { fn go<X, Y: Test<X>>(&self, x: Y) {} }
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("E0276")), "{ds:?}");
    let ds = check(&src.replace("Test<X>", "Test<Y>"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn infer_vec_temporaries_before_slice_borrows_and_unsize_projected_tails() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
struct View<'a>(&'a [Box<u32>]);
trait Storage { type Tail: ?Sized; }
struct Bytes;
impl Storage for Bytes { type Tail = [u8]; }
struct Packet { data: <Bytes as Storage>::Tail }
unsafe fn packet(bytes: &[u8]) -> &Packet { unsafe { std::mem::transmute(bytes) } }
fn main() {
    let view = View(&Vec::new());
    let other = View(&Vec::with_capacity(2));
}
"#;
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    let ds = check(&src.replace("type Tail = [u8]", "type Tail = [u8; 4]"));
    assert!(ds.iter().any(|d| d.msg.contains("E0512")), "{ds:?}");
    let ds = check(&src.replace("Vec::new()", "Vec::<u8>::new()"));
    assert!(!ds.is_empty(), "a different element type cannot coerce");
    let src = r#"
use std::marker::PhantomData;
trait Storage { type Tail<'a>: ?Sized where Self: 'a; }
struct Buf<'a, T: Storage + 'a>(T::Tail<'a>);
struct Holder<T: ?Sized>(PhantomData<T>);
impl<T: ?Sized> Storage for Holder<T> { type Tail<'a> = T where Self: 'a; }
fn main() {
    let x = Buf::<'_, Holder<()>>(());
    let y: &Buf<'_, Holder<dyn std::fmt::Debug>> = &x;
}
"#;
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    let ds = check(&src.replace("dyn std::fmt::Debug", "[u32]"));
    assert!(!ds.is_empty(), "a unit cannot unsize to a slice");
}

#[test]
fn c_variadic_arguments_consume_generic_and_mutable_reference_values() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
extern "C" { fn consume(n: i32, ...); }
fn twice<T>(x: T) {
    unsafe { consume(2, x, x) }
}
fn main() {}
"#;
    for bad in [src.to_owned(), src.replace("<T>(x: T)", "(x: &mut i32)")] {
        let ds = check(&bad);
        assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("use of moved value")), "{ds:?}");
    }
    for good in [src.replace("<T>", "<T: Copy>"), src.replace("<T>(x: T)", "(x: &i32)"),
        src.replace("<T>(x: T)", "(x: &mut i32)").replace("2, x, x", "2, &mut *x as *mut i32, x")] {
        let ds = check(&good);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn sized_blanket_method_borrows_the_reference_to_an_unsized_receiver() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
trait Modify { fn modify(&mut self); }
impl<T> Modify for T { fn modify(&mut self) {} }
trait Run { fn run(&mut self) { self.modify(); } }
fn main() {}
"#;
    for bad in [src.to_owned(), src.replace("trait Run { fn run(&mut self) { self.modify(); } }",
                                           "fn run<T: ?Sized>(x: &mut T) { x.modify(); }")] {
        let ds = check(&bad);
        assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("as mutable")), "{ds:?}");
    }
    for good in [src.replace("impl<T>", "impl<T: ?Sized>"), src.replace("trait Run", "trait Run: Sized"),
        src.replace("fn run(&mut self)", "fn run(mut self: &mut Self)"),
        src.replace("trait Run", "trait Run: Modify"),
        src.replace("fn run(&mut self)", "fn run(&mut self) where Self: Sized")] {
        let ds = check(&good);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn closures_in_static_and_const_initializers_report_errors_at_the_body() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
static MAKE: &'static (dyn Fn() -> Box<dyn Fn() -> Box<i32>> + Sync) = &|| {
    let x = Box::new(1);
    Box::new(|| x)
};
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("E0507")), "{ds:?}");
    let ds = check(&src.replace("|| x", "move || Box::new(*x)"));
    assert!(ds.is_empty(), "{ds:?}");
    let src = r#"
const _: fn(bool) = |done| {
    if done { return; }
    let _: String = 1;
};
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("mismatched types")), "{ds:?}");
    let ds = check(&src.replace("String", "i32"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn cloned_function_items_infer_generics_from_the_immediate_call() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
fn take<A, B: Clone>(x: B, y: A) {}
fn main() {
    let x = String::new();
    take.clone()(x, 0u32);
    take(x, ());
}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 6 && d.msg.contains("use of moved value")), "{ds:?}");
    let ds = check(&src.replace("String::new()", "0u8"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn array_lengths_can_read_unambiguous_primitive_trait_defaults() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
trait Len<T> { const SIZE: usize = 3; }
impl Len<()> for u16 {}
fn fill() -> [u8; u16::SIZE] { [1; 3] }
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    for change in ["", "impl Len<()> for u16 { const SIZE: usize = 2; }",
        "impl Len<()> for u16 {} impl Len<i32> for u16 {}"] {
        let ds = check(&src.replace("impl Len<()> for u16 {}", change));
        assert!(!ds.is_empty(), "incorrectly accepted {change}");
    }
}

#[test]
fn unused_aliases_defer_array_length_evaluation_and_dyn_compatibility() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
type Bytes = [u8; panic!()];
trait T { type Item<const N: usize>; }
type Object = dyn T<Item<{ if 0 < 1 { 2 } else { 3 } }> = u32>;
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    for (name, code) in [("Bytes", "E0080"), ("&Object", "E0038")] {
        let ds = check(&src.replace("fn main() {}", &format!("fn main() {{ let _: {name}; }}")));
        assert!(ds.iter().any(|d| d.msg.contains(code)), "{ds:?}");
    }
}

#[test]
fn bare_field_types_need_imports_even_when_flattening_finds_the_name() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = r#"
pub struct Parent;
mod child {
    pub struct Wrap(Parent);
}
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 4 && d.msg.contains("E0412")), "{ds:?}");
    for good in [src.replace("(Parent)", "(super::Parent)"),
        src.replace("pub struct Wrap", "use super::Parent; pub struct Wrap"),
        src.replace("pub struct Wrap", "use super::*; pub struct Wrap")] {
        let ds = check(&good);
        assert!(ds.is_empty(), "{good}: {ds:?}");
    }
    let src = r#"
struct Wrap<A> {
    _p: PhantomData,
}
fn main() {}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains("E0412")), "{ds:?}");
    let ds = check(&src.replace("PhantomData,", "std::marker::PhantomData<A>,"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn a_mutable_literal_temporary_is_reported_before_a_dependent_array_length() {
    let src = r#"
const NAME: &'static mut str = &mut "hello";
fn size() -> [(); unsafe {
    let s = std::mem::transmute::<(*const u8, usize), &str>((NAME.as_ptr(), 3));
    0
}] { [] }
fn main() {}
"#;
    let ds = Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("E0764")), "{ds:?}");
}

#[test]
fn same_named_scalar_traits_respect_glob_order_and_explicit_bindings() {
    let declarations = r#"
mod left {
    pub trait Ext { fn left(&self) {} }
    impl Ext for u8 {}
}
mod right {
    pub trait Ext { fn right(&self) {} }
    impl Ext for u8 {}
}
"#;
    for (imports, call, ok) in [
        ("use left::*; use right::*;", "left", true),
        ("use right::*; use left::*;", "left", false),
        ("use right::*; use left::Ext;", "left", true),
        ("use left::*; use right::Ext;", "left", false),
        ("use right::*; use left::Ext as _;", "left", true),
        ("use right::*; use left::Ext as Other;", "right", true),
    ] {
        let source = format!("{declarations}fn main() {{ {imports} 0u8.{call}(); }}");
        let errors = Session::new(Options::default()).check(&source);
        if ok {
            assert!(errors.is_empty(), "{imports} {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.msg.contains("E0599")), "{imports} {errors:?}");
        }
    }
}

#[test]
fn source_locations_for_declaration_and_statement_errors() {
    for (source, line, expected) in [
        ("#[derive(Debug)]\nstruct Record {\n    field: vec![u8],\n}\nfn main() {}", 3, "items with type macros"),
        ("struct Array([bool; size as usize]);\nfn size() -> Missing {}\nfn main() {}", 2, "cannot find type `Missing`"),
        ("fn main() {\n    |x| println!(\"{}\", x);\n    Some(x * 3)\n}", 3, "cannot find value `x`"),
        ("macro_rules! decl { ($n:ident) => {\n    mod $n;\n} }\nfn main() { decl!(sub); }", 2, "file module inside a block"),
        ("#![deny(redundant_semicolons)]\nmacro_rules! forward { ($s:stmt) => {\n #[allow(non_snake_case)] $s\n} }\nfn main() { forward!(;); }", 3, "unnecessary trailing semicolon"),
        ("macro_rules! len { () => {\n    N\n} }\nstruct Array<const N: usize>;\nfn f<const N: usize>() -> Array<{ len!{} len!{} }> { loop {} }\nfn main() {}", 2, "generic parameters may not be used"),
    ] {
        let diagnostics = Session::new(Options::default()).check(source);
        assert!(diagnostics.iter().any(|d| d.line == line && d.msg.contains(expected)), "{source}\n{diagnostics:?}");
    }
    let source = "macro_rules! forward { ($s:stmt) => { #[allow(non_snake_case)] $s } } fn main() { forward!(;); }";
    let diagnostics = Session::new(Options::default()).check(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn dyn_obligations_distinguish_sized_bounds_and_object_lifetimes() {
    let mut session = Session::new(Options::default());
    let mut check = |source: &str, expected: Option<&str>| {
        let ds = session.check(source);
        match expected {
            None => assert!(ds.is_empty(), "{source} {ds:?}"),
            Some(code) => assert!(ds.iter().any(|d| d.msg.contains(code)), "{source} {ds:?}"),
        }
    };
    let decl = "trait Foo<T> { type Assoc where Self: Foo<()>; }\nfn f(_: &dyn Foo<u8>) {}\nfn main() {}";
    check(decl, Some("E0191"));
    check(&decl.replace("Self: Foo<()>", "Self: Sized"), None);
    check(&decl.replace("Foo<u8>", "Foo<u8, Assoc = u8>"), None);
    let lifetimes = "trait L<'a>: 'a {}\ntrait R<'b>: 'b {}\ntrait Both<'a, 'b>: L<'a> + R<'b> {}\nstruct S<'a, 'b> { value: dyn Both<'a, 'b> }\nfn main() {}";
    check(lifetimes, Some("E0227"));
    check(&lifetimes.replace("Both<'a, 'b> }", "Both<'a, 'b> + 'a }"), None);
    let overlap = "trait Pair<A, B> {} trait Tag {}\nimpl Tag for dyn Pair<(), ()> {}\nimpl<A, B> Tag for dyn Pair<A, B> {}\nfn main() {}";
    check(overlap, Some("E0119"));
    check(&overlap.replace("impl<A, B> Tag for dyn Pair<A, B>", "impl Tag for dyn Pair<u8, ()>"), None);
}

#[test]
fn dyn_inference_combines_complementary_object_arguments() {
    let source = "trait Pair<T, U> {} impl<T, U> Pair<T, U> for () {}\nfn main() { let x: &dyn Pair<u32, _> = &(); let y: &dyn Pair<_, bool> = x; }";
    let mut session = Session::new(Options::default());
    let ds = session.check(source);
    assert!(ds.is_empty(), "{ds:?}");
    let ds = session.check(&source.replace("Pair<_, bool>", "Pair<u8, bool>"));
    assert!(ds.iter().any(|d| d.msg.contains("mismatched types")), "{ds:?}");
}

#[test]
fn a_bound_on_a_destructured_scalar_is_available_despite_a_shadowed_glob() {
    let source = r#"
mod left {
    pub trait Ext { fn increment(self) -> u32; }
    impl Ext for u32 { fn increment(self) -> u32 { self + 1 } }
}
mod right {
    pub trait Ext { fn other(self) -> u32; }
    impl Ext for u32 { fn other(self) -> u32 { self + 2 } }
}
fn read<T: left::Ext>(v: Option<T>) -> u32 {
    use left::*;
    use right::Ext;
    match v { None => 0, Some(x) => x.increment() }
}
fn main() { assert_eq!(read(Some(4u32)), 5); }
"#;
    let errors = Session::new(Options::default()).check(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_closure_inferred_as_fn_once_can_be_reused_only_when_copy() {
    for (constraint, expected) in [("", true), ("Copy + ", false)] {
        let source = format!(r#"
fn wrap<F: FnOnce()>(f: F) -> F {{ f }}
fn show<T: {constraint}std::fmt::Display>(x: T) {{
    let call = wrap(move || println!("{{}}", x));
    call();
    call();
}}
fn main() {{ show(7); }}
"#);
        let errors = Session::new(Options::default()).check(&source);
        if expected {
            assert!(errors.iter().any(|e| e.line == 6 && e.msg.contains("use of moved value")), "{errors:?}");
        } else {
            assert!(errors.is_empty(), "{errors:?}");
        }
    }
}

#[test]
fn returning_a_pattern_capture_requires_the_inner_reference_to_outlive_the_closure() {
    for (lt, ok) in [("'long", true), ("'short", false)] {
        let source = format!(r#"
fn make<'long: 'short, 'short>(x: &'short mut &{lt} [u8]) -> impl Fn() -> bool + 'long {{
    || match *x {{ &[] => true, _ => false }}
}}
fn main() {{}}
"#);
        let errors = Session::new(Options { edition: 2021, ..Default::default() }).check(&source);
        if ok {
            assert!(errors.is_empty(), "{errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.msg.contains("lifetime")), "{errors:?}");
        }
    }
}

#[test]
fn patterns_report_the_binding_or_branch_imposing_the_constraint() {
    for (src, line, message) in [
        ("enum E { A, B }\nfn check(x: &E) { match x { &\nA if true => (), _ => () } }\nfn main() {}", 3, "E0170"),
        ("fn main() {\nlet v;\nmatch v { (..) => (), _ => () }\nv = 1; }", 2, "E0282"),
        ("fn stop() -> ! { loop {} }\nfn main() { match false { true => 1, false => {\nstop() } } }", 3, "match` arms have incompatible types"),
        ("#![deny(unreachable_patterns)]\nfn main() { match Box::new(1) { Box { .. } => (),\n_ => () } }", 3, "unreachable pattern"),
        ("fn main() {\nlet v = Some(vec![1u8]);\nlet Some(ref x): Option<&[u8]> = v else { return }; }", 3, "mismatched types"),
    ] {
        let errors = Session::new(Options { edition: 2021, ..Default::default() }).check(src);
        assert!(errors.iter().any(|e| e.line == line && e.msg.contains(message)), "{src}\n{errors:?}");
    }
}

#[test]
fn a_variant_pattern_moves_only_when_the_binding_moves_its_payload() {
    for (variant, ok) in [("Count", true), ("Text", false)] {
        let src = format!(r#"
enum Data {{ Count(usize), Text(String) }}
fn main() {{
    let data = Data::Count(42);
    let read = || {{ let Data::{variant}(value) = data else {{ return }}; drop(value); }};
    read();
    drop(data);
}}
"#);
        let errors = Session::new(Options { edition: 2021, ..Default::default() }).check(&src);
        if ok {
            assert!(errors.is_empty(), "{errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.msg.contains("use of moved value")), "{errors:?}");
        }
    }
}

#[test]
fn implemented_trait_remains_in_scope_for_a_primitive_field() {
    let source = r#"
mod wire {
    pub trait Encode { fn encode(self) -> u8; }
    impl Encode for u8 { fn encode(self) -> u8 { self } }
}
mod other {
    pub trait Encode { fn other(self) -> u8; }
    impl Encode for u8 { fn other(self) -> u8 { self } }
}
struct Wrap(u8);
impl wire::Encode for Wrap {
    fn encode(self) -> u8 {
        use wire::*;
        use other::Encode;
        self.0.encode()
    }
}
fn main() { assert_eq!(wire::Encode::encode(Wrap(3)), 3); }
"#;
    let errors = Session::new(Options::default()).check(source);
    assert!(errors.is_empty(), "{errors:?}");
    let unrelated = source.replace("impl wire::Encode for Wrap", "impl Wrap").replace("wire::Encode::encode(Wrap(3))", "Wrap(3).encode()");
    let errors = Session::new(Options::default()).check(&unrelated);
    assert!(errors.iter().any(|e| e.msg.contains("E0599")), "{errors:?}");
}

#[test]
fn imports_respect_block_type_bindings_and_builtin_aliases() {
    let check = |src: &str| Session::new(Options { edition: 2018, jobs: 1, ..Options::default() }).check(src);
    for (src, line, message) in [
        ("mod m {pub struct T;} fn main(){struct T;\nuse m::T;}", 2, "E0255"),
        ("trait A {fn new() -> Self;}\nuse A::{new};\nfn main(){}", 2, "E0658"),
        ("use inline as attr;\n#[attr] fn main(){}", 2, "built-in attribute"),
        ("use clippy as tool;\n#[tool::skip] fn main(){}", 2, "tool module"),
        ("type A = dyn;\ntype B = dyn::dyn; fn main(){}", 2, "found keyword"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(message)), "{src}: {ds:?}");
    }
    for src in [
        "mod m {pub struct T;} fn main(){struct T; use m::T as Other;}",
        "mod m {pub struct T;} fn main(){ {struct T;} {use m::T;} }",
        "mod m {pub fn f(){}} use m::{f}; #[inline] fn main(){f();}",
    ] {
        let ds = check(src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn auto_traits_and_projected_bounds_are_checked_at_the_use() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let handler = "trait H {} impl<F, R> H for F where F: FnOnce() -> R, R: Send {} fn take<T:H>(_:T){}\nasync fn task(){ let p = &1 as *const i32; async{}.await; let _q = p; }\nfn main(){take(task)}";
    let send = "struct S<T>(T); unsafe impl Send for S<u32> {} trait A {type Out;} impl<T:Send> A for T {type Out=();}\nfn f<T>(_: <S<T> as A>::Out) {} fn main(){}";
    let copy = "#[derive(Clone)] struct W<T>(T); struct X<T>(std::marker::PhantomData<T>); impl<T: Copy> Clone for X<T>{fn clone(&self)->Self{*self}} impl<T:Copy> Copy for X<T>{}\nimpl<T> Copy for W<X<T>>{} fn main(){}";
    for (src, line, msg) in [
        (handler, 3, "future cannot be sent"),
        (send, 2, "cannot be sent"),
        (copy, 2, "E0204"),
        ("use std::borrow::Borrow;\nconst F: for<'a> fn(&'a &'static String)->&'a str = <&'static String as Borrow<str>>::borrow; fn main(){}", 2, "E0277"),
        ("trait A{fn f();} trait B where Self:A {}\nstruct S(Box<dyn B>); fn main(){}", 2, "E0038"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        handler.replace("R: Send", "R: Sized"),
        handler.replace("&1 as *const i32", "1u32"),
        copy.replace("impl<T> Copy", "impl<T:Copy> Copy"),
        send.replace("unsafe impl Send for S<u32>", "unsafe impl<T> Send for S<T>"),
        "struct S<T>(T); unsafe impl Send for S<u32> {} struct Local(*const u8); unsafe impl Send for Local {} fn need<T:Send>(){} fn main(){need::<Local>();}".into(),
        "use std::borrow::Borrow; const F: fn(&String)->&str = <String as Borrow<str>>::borrow; fn main(){}".into(),
        "trait A{fn f(&self);} trait B where Self:A {} struct S(Box<dyn B>); fn main(){}".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn ambiguous_array_lengths_and_operator_casts_stay_unresolved() {
    let check = |s: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(s);
    let candidates = "trait Pick {} impl Pick for [u8;2] {} impl Pick for [u8;5] {} struct S<const K:usize>; impl<const K:usize> S<K> where [u8;K]: Pick {fn f(){}}\nfn main(){S::f();}";
    for (src, line, msg) in [
        (candidates, 2, "cannot infer"),
        ("trait T {} impl<'a,'b,F> T for F where\n F:FnMut(&'a ()),\n F:FnMut(&'b ()) {} fn main(){}", 2, "E0283"),
        ("fn main(){ let x = [1,2].iter().sum();\nlet _ = (x+1) as usize; }", 2, "E0282"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == line && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        candidates.replace("S::f", "S::<2>::f"),
        "trait T {} impl<'a,'b,F> T for F where F:FnMut(&'a u8), F:FnMut(&'b u16) {} fn main(){}".into(),
        "fn main(){let x: i32 = [1,2].iter().sum(); let _ = (x+1) as usize;}".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn bindings_and_generic_diagnostics_survive_lowering() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let nested = "fn use_cb<T>(_:impl FnMut()->T) {} fn call<T>(f:impl FnMut()->T){\nuse_cb(async || f as _); } fn main(){}";
    let callback = "fn set<V>(value:&mut Option<V>, create:impl FnOnce()->V){\nif value.is_none(){value.get_or_insert_with(create)} } fn main(){}";
    let iter = "fn take<I:IntoIterator<Item=i32>>(_:I){} fn f<I:Iterator<Item=i32>>(x:&dyn IntoIterator<Item=i32,IntoIter=I>){\ntake(x); } fn main(){}";
    for (src, msg) in [
        ("fn main(){match &Some((1,2)) {\n Some((x, 3)) | &Some((ref x, 4)) => (), _=>() }}", "E0409"),
        ("fn main(){match (1,2) {\n (mut x,1) | (2,x) => (), _=>() }}", "E0409"),
        ("trait T {fn f(&self){\n || self.missing() }} fn main(){}", "E0599"),
        (nested, "E0282"),
        (callback, "mismatched types"),
        (iter, "not an iterator"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        "fn main(){match (1,2) {(mut x,1) | (2,mut x) => {x+=1;}, _=>() }}".to_string(),
        "trait T {fn g(&self); fn f(&self){let _c = || self.g();}} fn main(){}".into(),
        callback.replace("with(create)", "with(create);"),
        "fn take<I:IntoIterator<Item=i32>>(_:I){} fn f<I:Iterator<Item=i32>>(x:I){take(x);} fn main(){}".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn associated_type_obligations_and_scoped_diagnostics() {
    let check = |src: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(src);
    let projection = "trait Trait {type Out;} struct S<T>(T); impl<T> Trait for S<T> {\ntype Out = <S<T> as Trait>::Out; } fn main(){}";
    let gat = "trait Alloc { const N: u32; } trait Family { type Member<X>: Alloc; } fn count<T: Family>() -> u32 {\nT::Member::N } fn main(){}";
    let key = "trait Identify {type Id; fn identify(&self)->Self::Id;} fn need<Q>(_: &Q){} fn f(x: &impl Identify){\nneed(x.identify()); } fn main(){}";
    let reader = "use std::io::{Read,BufReader}; fn f<R: Read>(mut r:R){\nlet _reader = BufReader::new(&r); } fn main(){}";
    let nested = "fn main() { fn inner() {match 1 {\nx => dbg!(x) } todo!() } }";
    let guard = "fn main(){ match Some(None) { Some(x) if let Some(y)=x => (x,y),\n_ => y, } }";
    for (src, msg) in [
        (projection, "E0275"),
        (gat, "type annotations needed"),
        (key, "mismatched types"),
        (reader, "Read"),
        (nested, "mismatched types"),
        (guard, "cannot find value"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        "trait Tr{type Out;} impl<T> Tr for T where T:Tr {type Out=<T as Tr>::Out;} fn main(){}".to_string(),
        gat.replace("Member::N", "Member::<u8>::N"),
        key.replace("need(x", "need(&x"),
        reader.replace("new(&r)", "new(&mut r)"),
        reader.replace("r:R){", "r:R) where for<'a> &'a R: Read {"),
        nested.replace(" } todo!", " }; todo!"),
        "fn main(){ let y=2; match Some(Some(1)) { Some(x) if let Some(y)=x => y, _ => y, }; }".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn loop_headers_updates_and_generic_obligations_keep_their_locations() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let lifetime = "#![deny(warnings)] struct S {} impl S {fn f(&self){}} fn unused<T>(s:&S){\ns.f::<'_,T>(); } fn main(){}";
    let update = "struct S<T>{a:T, b:i32} struct A; struct B; fn main(){ let x=S{a:A,b:2}; let _:S<B> = S{a:B,\n..x}; }";
    let chunks = "use std::slice::ChunksMut; fn f<T>(xs:ChunksMut<'_,T>) {for\n&mut part\nin xs {} } fn main(){}";
    let borrow = "fn main(){let v=vec![1,2]; for _ in\n&\nv.iter().enumerate() {} }";
    let cycle = "trait X<'a>{type U;}\nimpl X<'_> for u32 where for<'b> <Self as X<'b>>::U: Clone {type U=u32;} fn main(){}";
    for (src, msg) in [
        (lifetime, "late bound lifetime"),
        (update, "mismatched types"),
        (chunks, "size for values"),
        (borrow, "not an iterator"),
        (cycle, "overflow evaluating"),
        ("#![deny(dead_code)] fn main(){\n fn unused(){}\n }", "never used"),
    ] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        update.replace("S<B> = S{a:B", "S<A> = S{a:A"),
        chunks.replace("&mut part", "part"),
        borrow.replace("&\n", ""),
        cycle.replace("where for<'b> <Self as X<'b>>::U: Clone", ""),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn diverging_arguments_keep_their_type_obligations() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let generic = "trait Marker{} impl Marker for (){} fn use_it(_:impl Marker){} fn main(){let x=return;\nuse_it(x);}";
    let ds = check(generic);
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("!: Marker") && d.msg.contains("E0277")), "{ds:?}");
    for src in [
        generic.replace("impl Marker for ()", "impl<T> Marker for T"),
        generic.replace("let x=", "let x:()="),
        "fn main(){let x=Some({return;}); x.unwrap();}".into(),
        "fn main(){let x=Some({return;}); let _:Option<u16>=x;}".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn associated_types_are_checked_before_normalization() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let gat = "trait Family { type Member<T: FnMut()>; } impl Family for () { type Member<T: FnMut()> = T; } struct S<U> {\nf: <() as Family>::Member<U> } fn main(){}";
    let nested = "trait A{type X;} trait B{type Y;} trait C{ type Z<'a>: B;\nfn f<'a>(_: &<<Self::Z<'a> as B>::Y as A>::X); } fn main(){}";
    let union = "trait Id{type Out;} trait Mark{} impl<T:Mark> Id for T{type Out=Self;} type Byte=u8; union U {\nx:<Byte as Id>::Out, y:u8} fn main(){}";
    let object = "trait Trait<T>{} struct Store{\nf: Box<dyn Trait<dyn Trait<()>>>} fn main(){}";
    let dst = "struct Bytes([u8]); static DATA:&Bytes = { const D:&[u8]=b\"\";\n&Bytes(*D) }; fn main(){}";
    for (src, msg) in [(gat, "FnMut"), (nested, "as B>::Y: A"), (union, "u8: Id"), (object, "size for values"), (dst, "size for values")] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg) && d.msg.contains("E0277")), "{src}: {ds:?}");
    }
    let hidden = "trait Res<'a> {} struct View<'a,R:'a+Res<'a>>(&'a R); trait Buf<'a,R:Res<'a>> {\nfn m(&self)->View<R>; } fn main(){}";
    let ds = check(hidden);
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("lifetime mismatch")), "{ds:?}");
    for src in [
        hidden.replace("->View<R>", "->View<'a,R>"),
        gat.replace("S<U>", "S<U:FnMut()>"),
        nested.replace("type Y;", "type Y:A;"),
        union.replace("type Byte", "impl Mark for u8 {} type Byte"),
        object.replace("Trait<T>", "Trait<T:?Sized>"),
        "struct Bytes([u8]); fn view(x:&Bytes)->&[u8]{ &x.0 } fn main(){}".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn concrete_mismatches_precede_inference_and_lints() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let cast = "enum Mode { One = 1 }\nstatic N:f32 = Mode::One as f32; fn main(){}";
    let branch = "fn value()->(u8,&'static [u8]){ (1, &[2]) } fn main(){let (a,b) = if true{value()} else {\n(2u8,&[])};}";
    let hidden = "trait Make<T>{fn f()->Option<T>;} impl<bool> Make<bool> for bool { fn f()->Option<bool>{\nSome(false) } } fn main(){}";
    let block = "fn main(){let _v=\"42\".parse(); if false {\nlet r:&bool=unsafe{&42}; }}";
    for (src, msg) in [(cast,"casting"),(branch,"incompatible types"),(hidden,"type parameter"),(block,"mismatched types")] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        cast.replace("as f32", "as u8 as f32"),
        branch.replace("(a,b) =", "(a,b):(u8,&[u8]) ="),
        hidden.replace("impl<bool>", "impl"),
        block.replace(".parse()", ".parse::<i32>()").replace("&42", "&true"),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn async_recursion_through_an_associated_result_requires_an_instantiation() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = "trait Next { type Result: Step; async fn next(self)->Self::Result; } struct A;
impl Next for A { type Result=A; async fn next(self)->Self::Result{A} }
trait Step { async fn step(self); }
impl<T:Next> Step for T {
    async fn step(self){self.next().await.step().await;}
}
fn main(){let _=async{ A.step().await; };}";
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line==5 && d.msg.contains("E0733")), "{ds:?}");
    for other in [src.replace("A.step().await;", ""), src.replace("self.next().await.step().await", "Box::pin(self.next().await.step()).await")] {
        let ds = check(&other);
        assert!(ds.is_empty(), "{other}: {ds:?}");
    }
}

#[test]
fn generic_calls_keep_their_definition_site_obligations() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let method = "trait Mark<const N:usize>{} struct Row<T,const N:usize>([T;N]); impl<T,const N:usize> Row<T,N> { fn run(self){\nself.consume()} fn consume(self) where T:Mark<N>{} } fn main(){}";
    let param = "trait Make<T>:Sized{fn make(_:T)->Self;} trait Base:Make<Self>{fn make_any<U>(v:U)-> Self {\nMake::make(v)}} fn main(){}";
    let closure = "fn run<F:FnOnce()->Option<i32>>(f:F){\nf().or_else(|| -> ! {panic!()});} fn main(){}";
    let display = "fn show(xs:impl IntoIterator){ for v in xs.into_iter(){\nprintln!(\"{v}\"); }} fn main(){}";
    for (src, msg) in [(method,"Mark<N>"),(param,"Self: Make<U>"),(closure,"to return"),(display,"Display")] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        method.replace("run(self)", "run(self) where T: Mark<N>"),
        param.replace("-> Self", "-> Self where Self:Make<U>"),
        closure.replace(" -> !", " -> Option<i32>"),
        display.replace("impl IntoIterator", "impl IntoIterator<Item=i32>"),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn deref_target_traits_require_ordinary_method_lookup() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let scope = "mod m {pub trait Read {fn read(&self);}}\nuse std::ops::Deref; fn run(x:impl Deref<Target: m::Read>){\nx.read();} fn main(){}";
    let conflict = "trait A{fn get(&self){}} impl<T> A for T{} trait B{fn get(&self){}} impl<T> B for T{}\nuse std::ops::Deref; fn run<T,U>(x:T) where T:Deref<Target=U>, U:A {\nx.get();} fn main(){}";
    for (src, code) in [(scope,"E0599"),(conflict,"E0034")] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains(code)), "{src}: {ds:?}");
    }
    for src in [scope.replace("use std", "use m::Read; use std"), conflict.replace("impl<T> B for T{}", "")] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn lifetime_dependent_self_predicates_and_private_uninhabited_fields() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let stream = "trait Source{type Err;} trait Read:Source {fn read(&self)->Result<(),Self::Err>;} impl<'a> Read for &'a str where Self:Source {fn read(&self)->Result<(),Self::Err>{Ok(())}} fn main(){}";
    let hidden = "enum Empty{}\nmod m {\npub struct Secret(super::Empty);\n}\nfn f(x:m::Secret){match x{}}\nfn main(){}";
    let pin = "use std::pin::Pin; enum Void {} fn f(x:Pin<Void>){match x{}} fn main(){}";
    for src in [stream.to_owned(), hidden.replace("Secret(super", "Secret(pub super"), pin.replace("match x{}", "match x{_=>()}")] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
    for (src, code) in [(stream.replace("where Self:Source", ""), "cannot find associated type"), (hidden.to_owned(),"E0004"), (pin.to_owned(),"E0004")] {
        let ds = check(&src);
        assert!(ds.iter().any(|d| d.msg.contains(code)), "{src}: {ds:?}");
    }
}

#[test]
fn forwarded_const_args_and_cast_closure_results() {
    let check = |src: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(src);
    let bound = "trait Needed{} fn take<T:Needed,const N:usize>(){} fn caller<const N:usize>(){take::<(),N>();} fn main(){}";
    let cast = "fn main(){let _c = Box::new(||{panic!();}) as Box<dyn Fn()>;}";
    let after = "enum E{A} fn make()->E{panic!()} fn f(){let x=1;let e=make();x+=1;drop(e);} fn main(){}";
    for (src, msg) in [(bound, "(): Needed"), (cast, "but it returns `!`"), (after, "cannot assign twice")] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        bound.replace("trait Needed{}", "trait Needed{} impl Needed for (){}"),
        cast.replace("||{", "|| -> () {"),
        cast.replace("panic!();", "if true {return;} panic!();"),
        after.replace("E{A}", "E{}"),
        "use std::iter::Once; fn f(_:Once<u8>,_:std::sync::Once){} fn main(){}".into(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn owned_array_pattern_moves_non_copy_elements() {
    let src = "fn twice<F:Fn()>(_:F){} fn main(){let xs=[String::new()];let c=||{let [v]=xs;};twice(c);}";
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.msg.contains("E0525")), "{ds:?}");
    for ok in [src.replace("String::new()", "1"), src.replace("[v]", "[ref v]")] {
        let ds = check(&ok);
        assert!(ds.is_empty(), "{ok}: {ds:?}");
    }
}

#[test]
fn deferred_argument_errors_and_rigid_deref_target() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ptr = "fn take(_:fn(&str)){} fn main(){let p:fn(_)=unimplemented!();\ntake(p);}";
    let ret = "fn get<T>(_:Vec<T>)->Option<T>{None} fn main(){let v;\nlet x:char=get(v);}";
    let args = "struct S<T>(Option<T>); impl<T> S<T>{fn take(&self,_:T,_:T){}} fn main(){let s=S(None);\ns.take(1u32);}";
    let gat = "use std::ops::Deref; trait A<U>{type I<'a>:Deref<Target=U>;} impl<T:Copy+Deref> A<T> for T{\ntype I<'a>=T;} fn main(){}";
    for (src, msg) in [(ptr, "more general"), (ret, "mismatched types"), (args, "E0061"), (gat, "E0271")] {
        let ds = check(src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains(msg)), "{src}: {ds:?}");
    }
    for src in [
        ptr.replace("&str", "&'static str"),
        ptr.replace("fn(_)", "fn(&str)"),
        ret.replace("let v;", "let v=vec!['x'];").replace("x:char","x:Option<char>"),
        args.replace("S(None)", "S(None::<u32>)").replace("take(1u32)", "take(1,2)"),
        gat.replace("Copy+Deref>", "Copy+Deref<Target=T>>"),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn local_receiver_inference_and_borrow_scopes() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let call = "struct F<T>(T); impl<T> std::ops::Deref for F<T>{type Target=dyn Fn(T); fn deref(&self)->&Self::Target{unimplemented!()}} fn main(){let f=F(Default::default());f(2u8);}";
    let index = "fn main(){let v=&Default::default();v[0];let _: &Vec<u8>=v;}";
    let borrowed = "use std::rc::Rc; struct S(u8); impl S{fn view(self:&Box<Rc<Self>>)->&u8{&self.0}} fn main(){let r=Box::new(Rc::new(S(1))).view();println!(\"{}\",r);}";
    let shadow = "mod m {pub trait Tr{}} mod n {pub struct m<T:m::Tr>(T);} fn main(){}";
    for (src, error) in [
        (call.replace("f(2u8);", ""), "cannot infer"),
        (index.into(), "E0282"),
        (borrowed.into(), "E0716"),
        (shadow.into(), "cannot find trait"),
    ] {
        let ds = check(&src);
        assert!(ds.iter().any(|d| d.msg.contains(error)), "{src}: {ds:?}");
    }
    for src in [
        call.to_owned(),
        index.replace("let v=", "let v:&Vec<u8>="),
        shadow.replace("T:m::Tr", "T:crate::m::Tr"),
        "use std::io; mod output { pub use std::io; } fn main(){let _=io::stdout();let _=output::io::stdout();}".to_owned(),
    ] {
        let ds = check(&src);
        assert!(ds.is_empty(), "{src}: {ds:?}");
    }
}

#[test]
fn uninitialized_alternatives_require_coverage_and_assignment() {
    let check = |src: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(src);
    let missing = check("fn main(){let (Some(x) | Some(x)): Option<u8>;}");
    assert!(missing.iter().any(|d| d.msg.contains("refutable pattern")), "{missing:?}");
    let early = check("fn main(){let (Ok(x) | Err(x)): Result<u8,u8>; let _n = x;}");
    assert!(early.iter().any(|d| d.msg.contains("isn't initialized")), "{early:?}");
    let ok = check("fn main(){let (Ok(x) | Err(x)): Result<u8,u8>; x = 1; let _n = x;}");
    assert!(ok.is_empty(), "{ok:?}");
}

#[test]
fn statement_vec_propagates_types_through_unwind_safe_deref() {
    let check = |src: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(src);
    let src = r#"use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::cell::RefCell;
fn append(x: Rc<RefCell<Vec<u16>>>) { x.borrow_mut().push(12); }
fn main() {
    let held = Rc::new(RefCell::new(Vec::new()));
    let wrapped = AssertUnwindSafe(held.clone());
    vec![append(wrapped.clone())];
    assert_eq!(held.borrow()[0], 12);
}
"#;
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    for tr in ["Clone", "Copy"] {
        let src = format!("use std::panic::AssertUnwindSafe; fn bound<T: {tr}>() {{}} fn main() {{ bound::<AssertUnwindSafe<u32>>(); }}");
        let ds = check(&src);
        assert!(ds.iter().any(|d| d.msg.contains(tr) && d.msg.contains("not satisfied")), "{tr}: {ds:?}");
    }
}

#[test]
fn constructor_checks_associated_output_after_filling_holes() {
    let check = |src: &str| Session::new(Options { edition: 2024, jobs: 1, ..Options::default() }).check(src);
    for definition in [
        "struct Entry<K: Key<Value=V>, V>(K, V);",
        "struct Entry<K, V>(K, V) where K: Key<Value=V>;",
    ] {
        let bad = format!(r#"
trait Key {{ type Value; }}
impl Key for u8 {{ type Value = u16; }}
{definition}
fn main() {{ let _: Entry<_, u32> = Entry(1u8, 2u32); }}
"#);
        let ds = check(&bad);
        assert!(ds.iter().any(|d| d.msg.contains("expected `u16`, found `u32`")), "{ds:?}");
        let ds = check(&bad.replace("u32", "u16"));
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn standalone_iterator_construction_does_not_require_a_consumer() {
    for receiver in ["&mut [i32]", "&mut Vec<i32>"] {
        for method in ["iter", "iter_mut"] {
            let source = format!("fn inspect(xs: {receiver}) {{ xs.{method}(); }} fn main() {{}}");
            let diagnostics = Session::new(Options::default()).check(&source);
            assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
        }
    }
}

#[test]
fn slice_method_auto_borrow_checks_static_place() {
    let src = "static TABLE: [&mut [u8]; 0] = []; fn main() { TABLE[0].iter_mut(); }";
    let check = |src: &str| Session::new(Options::default()).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.msg.contains("immutable static item") && d.msg.contains("E0596")), "{ds:?}");
    for ok in [src.replace("iter_mut", "iter"), src.replace("TABLE[0].iter", "let mut table = [[0]]; table[0].iter")] {
        let ds = check(&ok);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn associated_constant_checks_the_owner_projection() {
    let src = r#"
trait Key { type Value; }
impl<T> Key for T { type Value = T; }
struct Entry<K: Key<Value=V>, V>(K);
impl Entry<u8, u8> { const ID: usize = 0; }
fn main() { let _ = Entry::<u8, u16>::ID; }
"#;
    for bad in [src.to_string(), src.replace("Entry::<u8, u16>", "<Entry<u8, u16>>")] {
        let check = |src: &str| Session::new(Options::default()).check(src);
        let ds = check(&bad);
        assert!(ds.iter().any(|d| d.line == 6 && d.msg.contains("E0271")), "{ds:?}");
        let ds = check(&bad.replace("u16", "u8"));
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn deferred_trait_receiver_keeps_assignment_inputs_distinct() {
    let src = r#"
trait Store<A, B>: Sized { fn put(self, a: Option<A>, b: Option<B>) {} }
struct Left;
struct Right;
impl Store<Left, Right> for () {}
impl Store<u32, u32> for bool {}
fn main() {
    let mut a = None;
    let b = None;
    let mut key = None;
    Store::put(key.unwrap(), a, b);
    a = b;
    key = Some(());
}
"#;
    let check = |src: &str| Session::new(Options::default()).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 12 && d.msg.contains("Option<Left>") && d.msg.contains("Option<Right>")), "{ds:?}");
    for ok in [src.replace("Some(())", "Some(true)"), src.replace("a = b;", "")] {
        let ds = check(&ok);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn marker_record_points_to_the_unsolved_field() {
    let src = r#"
use std::sync::mpsc::channel;
use std::marker::PhantomData;
struct Tag<T> { marker: PhantomData<T> }
fn main() {
    let (tx, rx) = channel();
    tx.send(Tag { marker: PhantomData });
}
"#;
    let check = |src: &str| Session::new(Options::default()).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 7 && d.msg.contains("type annotations needed")), "{ds:?}");
    let ds = check(&src.replace("channel()", "channel::<Tag<i32>>()"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn manual_drop_union_mutation_requires_explicit_dereference() {
    for (ty, place) in [("ManuallyDrop<(T,)>", "u.f"), ("(ManuallyDrop<(T,)>,)", "u.f.0")] {
        for expr in ["FIELD.0 = Vec::new()", "&mut FIELD.0", "FIELD.0.push(0)"] {
            let src = format!(r#"
use std::mem::ManuallyDrop;
union U<T> {{ f: {ty} }}
fn change(mut u: U<Vec<i32>>) {{
    unsafe {{ {expr} }};
}}
fn main() {{}}
"#);
            let check = |src: &str| Session::new(Options::default()).check(src);
            let ds = check(&src.replace("FIELD", place));
            assert!(ds.iter().any(|d| d.line == 5 && d.msg.contains("not automatically applying `DerefMut`")), "{src} {ds:?}");
            let ds = check(&src.replace("FIELD", &format!("(*{place})")));
            assert!(ds.is_empty(), "{src} {ds:?}");
        }
    }
}

#[test]
fn captured_parentheses_and_hidden_lifetimes_use_their_source_spans() {
    let calls = r#"#![deny(unused_parens)]
macro_rules! apply { ($f:ident $arg:expr) => { $f($arg) }; }
fn consume(_: u32) {}
fn main() {
    apply!(consume (42));
}
"#;
    let result = Session::new(Options::default()).check(calls);
    assert!(result.iter().any(|d| d.line == 5 && d.col == 20 && d.msg.contains("unnecessary parentheses")), "{result:?}");
    let generated = calls.replace("$f($arg)", "$f(($arg))").replace("(42)", "42");
    let result = Session::new(Options::default()).check(&generated);
    assert!(result.is_empty(), "{result:?}");

    let lifetime = r#"#![deny(mismatched_lifetime_syntaxes)]
struct RefView<'a>(&'a u8);
macro_rules! pair {
    ($t:ident) => { ($t, $t) };
}
fn wrap<'a>(x: &'a u8) -> pair!(RefView) {
    (RefView(x), RefView(x))
}
fn main() {}
"#;
    let result = Session::new(Options::default()).check(lifetime);
    assert!(result.iter().any(|d| d.line == 4 && d.msg.contains("hiding a lifetime")), "{result:?}");
}

#[test]
fn explicit_type_arguments_fix_inherent_impl_defaults() {
    let source = r#"struct Slot<T, U = bool>(T, U);
impl<T> Slot<T, u8> {
    fn with_byte(x: T) -> Self { Slot(x, 1) }
}
fn main() {
    let _ = Slot::<u32>::with_byte(2);
}
"#;
    let result = Session::new(Options::default()).check(source);
    assert!(result.iter().any(|d| d.line == 6 && d.msg.contains("no associated function")), "{result:?}");
    for path in ["Slot", "Slot::<u32, u8>"] {
        let result = Session::new(Options::default()).check(&source.replace("Slot::<u32>", path));
        assert!(result.is_empty(), "{result:?}");
    }
}

#[test]
fn layout_follows_normalized_projections_only_by_value() {
    let source = r#"trait Identity { type Out; }
impl<T> Identity for T { type Out = Self; }
struct Node(Option<<Node as Identity>::Out>);
fn main() {}
"#;
    let errors = Session::new(Options::default()).check(source);
    assert!(errors.iter().any(|d| d.line == 3 && d.msg.contains("cycle detected when computing layout")), "{errors:?}");
    let boxed = source.replace("Option<<Node as Identity>::Out>", "Option<Box<<Node as Identity>::Out>>");
    let errors = Session::new(Options::default()).check(&boxed);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn dyn_supertrait_precedes_deref_in_inference() {
    let source = r#"trait Get<T> {}
trait Sub: Get<i32> {}
impl<T, U> Get<U> for T {}
impl Sub for () {}
impl<'a> std::ops::Deref for dyn Sub + 'a {
    type Target = dyn Get<u32> + 'a;
    fn deref(&self) -> &Self::Target { panic!() }
}
fn get<T>(_: &dyn Get<T>) -> T { panic!() }
fn main() {
    let obj: &dyn Sub = &();
    let x = get(obj);
    let _: u32 = x;
}
"#;
    let errors = Session::new(Options::default()).check(source);
    assert!(errors.iter().any(|d| d.line == 13 && d.msg.contains("found `i32`")), "{errors:?}");
    let good = source.replace("let _: u32", "let _: i32");
    let errors = Session::new(Options::default()).check(&good);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn associated_type_sized_proofs_retain_the_receiver_region() {
    let source = r#"trait View { type Target: ?Sized; }
fn take<'a, T: 'static>(x: Box<<&'a T as View>::Target>)
where for<'b> &'b T: View, <&'static T as View>::Target: Sized {
    let _owned = *x;
}
fn main() {}
"#;
    let check = |src: &str| Session::new(Options::default()).check(src);
    let diagnostics = check(source);
    assert!(diagnostics.iter().any(|d| d.line == 4 && d.msg.contains("must outlive")), "{diagnostics:?}");
    for good in [source.replace("&'static T", "&'a T"), source.replace("let _owned = *x", "let _borrow = &*x")] {
        let diagnostics = check(&good);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

#[test]
fn mutable_tree_views_preserve_key_and_value_types() {
    for kind in ["IterMut", "RangeMut", "OccupiedEntry", "VacantEntry"] {
        let src = format!("use std::collections::btree_map::{kind};
fn narrow<'a>(x: {kind}<'static, u8, u8>) -> {kind}<'a, u8, u8> {{ x }}
fn convert<'a, 'b>(x: {kind}<'a, &'static u8, u8>) -> {kind}<'a, &'b u8, u8> {{
    x
}}
fn main() {{}}");
        let diagnostics = Session::new(Options::default()).check(&src);
        assert!(diagnostics.iter().any(|d| d.line == 4 && d.msg.contains("lifetime may not live long enough")), "{kind} {diagnostics:?}");
        let good = src.replace("&'b u8", "&'static u8");
        let diagnostics = Session::new(Options::default()).check(&good);
        assert!(diagnostics.is_empty(), "{kind} {diagnostics:?}");
    }
}

#[test]
fn recursive_opaque_results_distinguish_defining_uses() {
    let check = |src: &str| Session::new(Options::default()).check(src);
    let source = r#"fn nested<T>(x: T) -> Option<&'static T> { None }
fn recurse<T>(x: &'static T) -> &'static impl Sized {
    if let Some(y) = nested(x) { return recurse(y); }
    panic!()
}
fn main() {}
"#;
    let ds = check(source);
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("cannot resolve opaque type")), "{ds:?}");
    let ds = check(&source.replace("Option<&'static T>", "Option<T>"));
    assert!(ds.is_empty(), "{ds:?}");

    let source = r#"fn collect(x: impl AsRef<str>) -> impl IntoIterator<Item = u8> {
    let _: Vec<u8> = collect(x.as_ref());
    Vec::new()
}
fn main() {}
"#;
    let ds = check(source);
    assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("E0792")), "{ds:?}");
    let ds = check(&source.replace("_: Vec<u8>", "_"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn object_binding_uses_the_impl_lifetime() {
    let source = r#"trait Sink { type Value; }
trait Source<'a> {
    type Item;
    fn attach(&mut self, sink: Box<dyn Sink<Value=Self::Item> + 'a>);
}
struct Outlet<'a>(Box<dyn Sink<Value=u64> + 'a>);
impl<'a> Source<'a> for Outlet<'a> {
    type Item = u64;
    fn attach(&mut self, sink: Box<dyn Sink<Value=<Self as Source>::Item> + 'a>) {
        self.0 = sink;
    }
}
fn main() {}
"#;
    let ds = Session::new(Options::default()).check(source);
    assert!(ds.iter().any(|d| d.line == 9 && d.msg.contains("E0803")), "{ds:?}");
    let ds = Session::new(Options::default()).check(&source.replace("as Source>", "as Source<'a>>"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn const_trait_tuple_projection_checks_the_whole_temporary() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let src = "trait Source<T> { const VALUE: T; }
trait Pick<T, S: Source<T>> {
    const N: usize = (10, S::VALUE).0;
}
fn main() {}";
    for bad in [src.to_owned(), src.replace("N: usize", "N: T").replace(").0", ").1")] {
        let ds = check(&bad);
        assert!(ds.iter().any(|d| d.line == 3 && d.msg.contains("E0493")), "{bad} {ds:?}");
    }
    for ok in [src.replace("Pick<T,", "Pick<T: Copy,"), src.replace("S: Source<T>", "S: Source<u8>")] {
        let ds = check(&ok);
        assert!(ds.is_empty(), "{ok} {ds:?}");
    }
}

#[test]
fn const_union_cannot_borrow_data_from_vtable_metadata() {
    let src = "trait Marker {}
impl Marker for u8 {}
const OBJECT: &dyn Marker = &5u8;
#[derive(Copy, Clone)]
struct Parts(&'static u8, &'static u32);
union View { object: &'static dyn Marker, parts: Parts }
const P: Parts = unsafe { View { object: OBJECT }.parts };
fn main() {}";
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 7 && d.msg.contains("dangling reference")), "{ds:?}");
    let ds = check(&src.replace("&'static u32", "*const u32"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn self_bound_infers_a_projected_constructor_argument() {
    let src = r#"
trait Source { type Item; }
struct Input;
impl Source for Input { type Item = u16; }
struct Wrap<I, V>(I, std::marker::PhantomData<fn() -> <Self as Source>::Item>) where Self: Source;
impl<I: Source> Source for Wrap<I, I::Item> { type Item = (); }
fn main() {
    let _w = Wrap::<Input, _>(Input, std::marker::PhantomData);
}
"#;
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.is_empty(), "{ds:?}");
    let ds = check(&src.replace("impl<I: Source> Source for Wrap<I, I::Item>", "impl<I, V> Source for Wrap<I, V>"));
    assert!(ds.iter().any(|d| d.msg.contains("type annotations needed")), "{ds:?}");
}

#[test]
fn collection_of_function_items_does_not_coerce_at_a_record_field() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for (collection, insert, args) in [
        ("HashMap", "insert(1, f)", "u8, fn()"),
        ("BTreeMap", "insert(1, f)", "u8, fn()"),
        ("Vec", "push(f)", "fn()"),
    ] {
        let src = format!("use std::collections::{{HashMap, BTreeMap}};\nfn f() {{}}\nstruct Store {{ items: {collection}<{args}> }}\nfn main() {{\n    let mut items = {collection}::new();\n    items.{insert};\n    let _ = Store {{ items }};\n}}");
        let ds = check(&src);
        assert!(ds.iter().any(|d| d.line == 7 && d.msg.contains("fn item") && d.msg.contains("E0308")), "{src}: {ds:?}");
        for ok in [
            src.replace("(f)", "(f as fn())").replace("1, f)", "1, f as fn())"),
            src.replace("mut items =", &format!("mut items: {collection}<{args}> =")),
            src.replace("::new()", &format!("::<{args}>::new()")),
        ] {
            let ds = check(&ok);
            assert!(ds.is_empty(), "{ok}: {ds:?}");
        }
    }
}

#[test]
fn object_coercions_keep_explicit_lifetimes_and_cast_fallback() {
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    for lifetime in ["'b", "'static"] {
        let src = format!("trait View<'a> {{}}\nfn convert<'a, 'b>(x: &'a dyn View<'a>) -> &'a dyn View<{lifetime}> {{ x }}\nfn main() {{}}");
        let ds = check(&src);
        assert!(ds.iter().any(|d| d.line == 2 && d.msg.contains("mismatched types")), "{ds:?}");
    }
    let src = r#"
trait Pair { fn n(&self) -> isize; }
impl Pair for (isize, isize) { fn n(&self) -> isize { self.0 } }
fn main() {
    let pair = (1, 2);
    let _v = &pair as &dyn Pair;
}
"#;
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 6 && d.msg.contains("i32")), "{ds:?}");
    let ds = check(&src.replace("(1, 2)", "(1isize, 2isize)"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn higher_ranked_gat_equality_in_default_method() {
    let src = r#"
trait Source {
    type Item<'a> where Self: 'a;
    fn get(&self) -> Self::Item<'_>;
}
trait View<T> where Self: 'static, for<'a> Self: Source<Item<'a> = &'a T> {
    fn view(&self) -> Self::Item<'_> where T: Copy {
        *self.get()
    }
}
fn main() {}
"#;
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 8 && d.msg.contains("expected `&T`, found `T`")), "{ds:?}");
    let ds = check(&src.replace("*self.get()", "self.get()"));
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn chained_gat_methods_require_the_result_bound() {
    let src = r#"
trait Family { type Item<B>; }
trait Map<A>: Family {
    fn map<B>(self, f: impl Fn(A) -> B) -> Self::Item<B> where Self::Item<B>: Map<B>;
}
fn apply<T, A, B, C>(t: T, f: impl Fn(A) -> B, g: impl Fn(B) -> C) -> T::Item<C>
where T: Map<A>, T::Item<B>: Map<B, Item<C> = T::Item<C>> {
    t.map(f).map(g)
}
fn main() {}
"#;
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 8 && d.msg.contains("<T as Family>::Item<C>: Map<C>")), "{ds:?}");
    for valid in [src.replace("where T:", "where T::Item<C>: Map<C>, T:"), src.replace("type Item<B>;", "type Item<B>: Map<B>;")] {
        let ds = check(&valid);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn projection_in_adt_where_clause_requires_blanket_impl_prerequisite() {
    let src = r#"
trait Known {}
trait Convert { type Out; }
impl<X: Known> Convert for X { type Out = X; }
impl Convert for u8 { type Out = u8; }
trait Input { type Item; }
trait Column: Input {}
struct Pair<T, U> where T: Column,
    U: Input<Item = <T::Item as Convert>::Out> { a: T, b: U }
fn main() {}
"#;
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 9 && d.msg.contains("<T as Input>::Item: Convert") && d.msg.contains("Known")), "{ds:?}");
    for valid in [src.replace("T: Column,", "T: Column, T::Item: Known,"), src.replace("type Item;", "type Item: Known;")] {
        let ds = check(&valid);
        assert!(ds.is_empty(), "{ds:?}");
    }
}

#[test]
fn borrowing_await_result_respects_sized_expectation() {
    let src = r#"
fn take<T: ?Sized>(_: &T) {}
async fn read() {
    take::<i32>(&Box::new(1i32));
    take::<[i32]>(&async { vec![1i32] }.await);
    take::<i32>(&async { Box::new(1i32) }.await);
}
fn main() {}
"#;
    let check = |src: &str| Session::new(Options { edition: 2021, jobs: 1, ..Options::default() }).check(src);
    let ds = check(src);
    assert!(ds.iter().any(|d| d.line == 6 && d.msg.contains("expected `i32`, found `Box<i32>`")), "{ds:?}");
    let ds = check(&src.replace("&async { Box", "&*async { Box"));
    assert!(ds.is_empty(), "{ds:?}");
}
