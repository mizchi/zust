//! Region checking against signatures (crates/typeck/src/acg/regionck.rs): "lifetime may not live long enough" where
//! the constraints that are known require it, and nothing on code rustc accepts
use zustc::{Options, Session};

#[test]
fn by_value_reference_receiver_is_live_through_arguments() {
    let src = r#"
struct Owner(String);
trait Length { fn length(self, arg: ()) -> usize; }
impl Length for Owner { fn length(self, _: ()) -> usize { self.0.len() } }
impl Length for &Owner { fn length(self, _: ()) -> usize { self.0.len() } }

fn main() {
    let value = Owner(String::from("abc"));
    let borrowed = &value;
    let _ = borrowed.length(drop(value));
}
"#;
    for receiver in ["borrowed", "(&value)", "({ &value })"] {
        let with_receiver = src.replace("borrowed.length", &format!("{receiver}.length"));
        let errors = check(&with_receiver);
        assert_eq!(errors.len(), 1, "{receiver}: {errors:?}");
        assert!(errors[0].1.contains("cannot move out of `value` because it is borrowed"), "{receiver}: {errors:?}");
    }

    let valid = src.replace("borrowed.length(drop(value));", "borrowed.length(());\n    drop(value);");
    assert!(check(&valid).is_empty());

    let unrelated = src.replace("    let borrowed = &value;\n    let _ = borrowed.length(drop(value));", r#"
    let unrelated = String::from("unrelated");
    let pair = (value, &unrelated);
    let borrowed = &pair.0;
    let _ = borrowed.length(drop(unrelated));"#);
    for receiver in ["borrowed", "({ &pair.0 })"] {
        let with_receiver = unrelated.replace("borrowed.length", &format!("{receiver}.length"));
        let errors = check(&with_receiver);
        assert!(errors.is_empty(), "{receiver}: {errors:?}");
    }
}

#[test]
fn by_value_copy_receiver_ends_its_borrow_before_arguments() {
    let src = r#"
#[derive(Clone, Copy)]
struct Value(u32);
impl Value {
    fn add(self, arg: u32) -> u32 { self.0 + arg }
}
fn main() {
    let mut value = Value(1);
    let borrowed = &value;
    let _ = borrowed.add({ value = Value(2); value.0 });

    let mut number = 1u32;
    let borrowed = &number;
    let _ = borrowed.wrapping_add({ number = 2; number });
}
"#;
    let errors = check(src);
    assert!(errors.is_empty(), "{errors:?}");
}

fn check(src: &str) -> Vec<(usize, String)> {
    let mut s = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
    s.check(src).into_iter().map(|d| (d.line, d.msg)).collect()
}

#[test]
fn slice_iterator_preserves_the_element_regions() {
    let source = r#"struct Entry<'key, 'value>(&'key [u8], &'value [u8]);
fn entries<'a, 'key, 'value>(xs: &'a ARRAY) -> std::slice::Iter<'a, Entry<'key, 'value>> {
    xs.iter()
}
fn main() {}
"#;
    for ty in ["[Entry<'key, 'value>; 3]", "[Entry<'key, 'value>]"] {
        let source = source.replace("ARRAY", ty);
        let errors = check(&source);
        assert!(errors.is_empty(), "{ty}: {errors:?}");

        let invalid = source.replace("Iter<'a, Entry<'key, 'value>>", "Iter<'a, Entry<'key, 'static>>");
        errors_at(&invalid, &[(3, "lifetime may not live long enough")], ty);
    }
}

#[test]
fn captured_callable_accepts_borrows_local_to_the_closure() {
    let source = r#"
struct Counter(u64);
impl Counter {
    fn advance(&mut self) -> u64 { self.0 += 1; self.0 }
}
std::thread_local! { static SLOT: std::cell::Cell<u64> = std::cell::Cell::new(5); }
fn with_counter<R>(f: impl FnOnce(&mut Counter) -> R) -> Result<R, std::thread::AccessError> {
    SLOT.try_with(|slot| {
        let mut counter = Counter(slot.get());
        f(&mut counter)
    })
}
fn main() { assert_eq!(with_counter(Counter::advance).unwrap(), 6); }
"#;
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let too_specific = source.replace("fn advance(&mut self)", "fn advance(self: &'static mut Self)");
    let errors = check(&too_specific);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].1.contains("not general enough"), "{errors:?}");
}

#[test]
fn callable_result_elision_ignores_regions_inside_type_arguments() {
    let source = r#"
struct Guard<T: ?Sized> { owner: Box<T> }
struct Mapped<T: ?Sized, U: ?Sized> { data: *mut U, owner: Box<T> }
impl<T: ?Sized> Guard<T> {
    fn map<F, U: ?Sized>(mut this: Self, f: F) -> Mapped<T, U>
    where F: FnOnce(&mut T) -> &mut U,
    {
        let data = f(&mut *this.owner) as *mut U;
        Mapped { data, owner: this.owner }
    }
    fn into_mapped(this: Self) -> Mapped<T, T> {
        Self::map(this, |value| value)
    }
}
fn main() {}
"#;
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let invalid = source
        .replace("-> Mapped<T, T>", "-> Mapped<T, u32>")
        .replace("|value| value", "|_| { let mut local = 0u32; &mut local }");
    let errors = check(&invalid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].1.contains("cannot return a reference to a local variable"), "{errors:?}");

    let invalid = source
        .replace("into_mapped(this: Self)", "into_mapped(this: Self, other: &mut T)")
        .replace("|value| value", "|_| other");
    let errors = check(&invalid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].1.contains("may not live long enough"), "{errors:?}");
}

#[test]
fn elided_callable_inputs_are_independent() {
    let source = r#"
fn same<'a>(_: &'a mut u32, _: &'a mut u32) {}
fn independent(_: &mut u32, _: &mut u32) {}
fn call(f: impl FnOnce(&mut u32, &mut u32)) {
    let mut first = 0;
    let mut second = 1;
    f(&mut first, &mut second);
}
fn main() { call(independent); }
"#;
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check(&source.replace("call(independent)", "call(same)"));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].1.contains("not general enough"), "{errors:?}");
}

/// A fn pointer given for a type parameter whose callable bound binds its inputs' regions, captured by a closure of
/// the function that passes its own parameter on (`try_with(p, |inner| f(inner))`). The closure's region record is
/// one for every instance of the function: a fn item, a fn pointer and a closure given for `F` in one program.
/// A pointer of a specific region is still refused: one that shadows the parameter, a local's, and a fn item that
/// takes `&'static`; so is a store of the closure's parameter outside it.
#[test]
fn captured_callable_parameter_binds_its_inputs_in_every_instance() {
    let head = r#"
struct P(u32);
struct U(u32);
fn free(p: &P) -> U { U(p.0 + 1) }
fn stat(p: &'static P) -> U { U(p.0) }
fn try_with<T, R>(v: &T, f: impl FnOnce(&T) -> R) -> R { f(v) }
static S: P = P(1);
"#;
    let ok = format!(
        "{head}{}",
        r#"
fn outer<F, R>(p: &P, f: F) -> R where F: FnOnce(&P) -> R { try_with(p, |inner| f(inner)) }
fn shared<F: Fn(&P) -> U>(p: &P, f: F) -> u32 { try_with(p, |inner| f(inner).0 + f(inner).0) }
fn main() {
    let fp: fn(&P) -> U = free;
    let _ = (outer(&S, free).0, outer(&S, |p| p.0), outer(&S, fp).0, shared(&S, free), shared(&S, |p| U(p.0)));
}
"#
    );
    let errors = check(&ok);
    assert!(errors.is_empty(), "{errors:?}");
    let refused = [
        // (a `let` over the parameter: the pointer called is of `'static`)
        ("fn outer<F: FnOnce(&P) -> U>(p: &P, f: F, g: fn(&'static P) -> U) -> U { let _ = f; let f = g; try_with(p, |inner| f(inner)) }\nfn main() { let _ = outer(&S, free, stat); }", "escapes outside of closure"),
        // (a local of a pointer type with `'static`)
        ("fn outer<F: FnOnce(&P) -> U>(p: &P, f: F) -> U { let g: fn(&'static P) -> U = stat; let _ = f; try_with(p, |inner| g(inner)) }\nfn main() { let _ = outer(&S, free); }", "lifetime may not live long enough"),
        // (a fn item that takes `&'static`)
        ("fn outer<F: FnOnce(&P) -> U>(p: &P, f: F) -> U { try_with(p, |inner| f(inner)) }\nfn main() { let _ = outer(&S, stat); }", "not general enough"),
        // (the closure's parameter stored outside it)
        ("fn outer<'x, F: FnOnce(&P) -> U>(p: &P, f: F, slot: &mut &'x P) -> U { try_with(p, |inner| { *slot = inner; f(inner) }) }\nfn main() { let mut s = &S; let _ = outer(&S, free, &mut s); }", "lifetime may not live long enough"),
        // (an input the bound writes as a type parameter, given a reference type)
        ("fn outer<T: Copy, F: FnOnce(T) -> U>(p: &P, f: F) -> U { try_with(p, |inner| f(inner)) }\nfn main() { let _ = outer(&S, free); }", "escapes outside of closure"),
    ];
    for (body, want) in refused {
        let errors = check(&format!("{head}{body}"));
        assert_eq!(errors.len(), 1, "{body}: {errors:?}");
        assert!(errors[0].1.contains(want), "{body}: {errors:?}");
    }
}

/// check in an edition
fn check_ed(src: &str, edition: u16) -> Vec<(usize, String)> {
    let mut s = Session::new(Options { jobs: 1, no_cache: true, edition, ..Options::default() });
    s.check(src).into_iter().map(|d| (d.line, d.msg)).collect()
}

fn temp_error(src: &str, line: usize) {
    let d = check(src);
    assert!(d.len() == 1 && d[0].0 == line && d[0].1.contains("temporary value dropped while borrowed"), "{src}\n{d:?}");
}

fn one_error(src: &str, line: usize) {
    let d = check(src);
    assert!(d.len() == 1 && d[0].0 == line && d[0].1.contains("lifetime may not live long enough"), "{src}\n{d:?}");
}

#[test]
fn owned_callable_capture_preserves_borrow_of_the_captured_value() {
    let src = r#"
struct Cell<T>(T);
impl<T> Cell<T> {
    fn try_init<F: FnOnce() -> Result<T, E>, E>(&self, f: F) -> Result<&T, E> {
        let _ = f()?;
        Ok(&self.0)
    }
    fn init<F: FnOnce() -> T>(&self, f: F) -> &T {
        enum Void {}
        match self.try_init(|| Ok::<T, Void>(f())) {
            Ok(value) => value,
            Err(error) => match error {},
        }
    }
}
fn main() {
    let value = 42u32;
    let cell = Cell(5u32);
    assert_eq!(*cell.init(|| value), 5);
    let first = 5u32;
    let cell = Cell(&first);
    assert_eq!(**cell.init(|| &value), 5);
}
"#;
    let errors = check(src);
    assert!(errors.is_empty(), "{errors:?}");

    for signature in [
        "fn wrap<F: FnOnce() -> u32>(f: F) -> impl FnOnce() -> u32",
        "fn wrap<F>(f: F) -> impl FnOnce() -> u32 where F: FnOnce() -> u32",
        "fn wrap(f: impl FnOnce() -> u32) -> impl FnOnce() -> u32",
    ] {
        let body = r#"
fn bad() -> impl FnOnce() -> u32 {
    let value = 42u32;
    wrap(|| value)
}
fn main() { println!("{}", bad()()); }
"#;
        let source = format!("{signature} {{ || f() }}\n{body}");
        let errors = check(&source);
        assert_eq!(errors.len(), 1, "{signature}: {errors:?}");
        assert!(errors[0].1.contains("borrows `value`") && errors[0].1.contains("E0373"), "{signature}: {errors:?}");
    }
}

#[test]
fn errors_against_signatures() {
    // (a value of 'b returned as 'a)
    one_error("fn f<'a, 'b>(x: &'a u32, y: &'b u32) -> &'a u32 {\n    if *x > 0 { x } else { y }\n}\nfn main() {}\n", 2);
    // (through `Vec<T>::push`: T is invariant under `&mut`)
    one_error("fn foo(x: &mut Vec<&u8>, y: &u8) {\n    x.push(y);\n}\nfn main() {}\n", 2);
    // (into a field of a struct with a lifetime)
    one_error("struct S<'a> { r: &'a u32 }\nfn g<'a, 'b>(s: &mut S<'a>, y: &'b u32) {\n    s.r = y;\n}\nfn main() {}\n", 3);
    // ('static required)
    one_error("fn f<'a>(x: &'a str) -> &'static str {\n    x\n}\nfn main() {}\n", 2);
    // (a method storing a borrow of its own lifetime parameter in self)
    one_error("struct P<'a> { src: &'a str }\nimpl<'a> P<'a> {\n    fn set<'b>(&mut self, s: &'b str) {\n        self.src = s;\n    }\n}\nfn main() {}\n", 4);
}

#[test]
fn accepted() {
    let src = r#"
struct P<'a> { src: &'a str, pos: usize }
impl<'a> P<'a> {
    fn new(src: &'a str) -> P<'a> { P { src, pos: 0 } }
    fn rest(&self) -> &'a str { let s = self.src; &s[self.pos..] }
    fn peek(&self) -> &str { self.src }
    fn take(&mut self) -> &'a str { let r = self.rest(); self.pos += 1; r }
}
fn f1<'a, 'b: 'a>(x: &'a u32, y: &'b u32) -> &'a u32 { if *x > 0 { x } else { y } }
fn f2<'a, 'b>(x: &'a &'b u32) -> &'a u32 { *x }
fn f3<'a>(v: &'a Vec<&'a str>) -> &'a str { v[0] }
fn f4<'a>(x: &'a str, y: &'a str) -> &'a str { if x.len() > y.len() { x } else { y } }
fn f5<'a>(_x: &'a str) -> &'static str { "lit" }
fn f6(x: &mut Vec<u8>, y: &u8) { x.push(*y); }
fn f7<'a>(v: &mut Vec<&'a str>, s: &'a str) { v.push(s); let t: &'a str = s; v.push(t); }
fn f8<'a, 'b>(x: &'a str, _y: &'b str) -> &'a str { let z = x; z }
fn f9<'a>(m: &'a std::collections::HashMap<u32, String>) -> Option<&'a String> { m.get(&1) }
fn f10<'a>(s: &'a String) -> &'a str { s.as_str() }
fn f11<'a>(xs: &'a [u32]) -> &'a u32 { &xs[0] }
fn f12<'a, 'b>(p: &'b P<'a>) -> &'a str { p.src }
fn f13<'a>(v: Vec<&'static str>) -> Vec<&'a str> { v }
fn f14<'a, 'b>(x: &'a mut &'b str, y: &'b str) { *x = y; }
fn main() {
    let s = String::from("abc");
    let mut p = P::new(&s);
    println!("{} {}", p.rest(), p.peek());
    println!("{}", p.take());
    let (a, b) = (1u32, 2u32);
    println!("{} {}", f1(&a, &b), f2(&&a));
    let v = vec!["x"];
    println!("{} {} {}", f3(&v), f4("a", "bb"), f5("q"));
    let mut w = vec![];
    f6(&mut w, &3);
    let mut z = vec![];
    f7(&mut z, "k");
    println!("{} {:?} {:?} {}", f8("u", "v"), w, z, f10(&s));
    let m = std::collections::HashMap::new();
    println!("{:?} {} {} {:?}", f9(&m), f11(&[4, 5]), f12(&p), f13(vec!["y"]));
    let mut r = "a";
    f14(&mut r, "b");
}
"#;
    assert_eq!(check(src), vec![]);
}

/// A callee's signature changed only in its lifetimes: its callers are checked again (the regions are part of the
/// interface's fingerprint)
#[test]
fn lifetime_only_change_rechecks_callers() {
    let v1 = "fn pick<'a>(x: &'a u32, _y: &u32) -> &'a u32 { x }\nfn g<'a, 'b>(x: &'a u32, y: &'b u32) -> &'a u32 {\n    pick(x, y)\n}\nfn main() {}\n";
    let v2 = v1.replace("fn pick<'a>(x: &'a u32, _y: &u32)", "fn pick<'a>(_y: &u32, x: &'a u32)");
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    assert!(s.check(v1).is_empty());
    let d = s.check(&v2);
    assert!(d.len() == 1 && d[0].line == 3 && d[0].msg.contains("lifetime may not live long enough"), "{d:?}");
    assert!(s.check(v1).is_empty());
}

/// A temporary borrowed by what a `let` keeps, dropped at the end of the statement (E0716), and the temporaries that
/// live long enough: extended by the `let`, or not kept
#[test]
fn temporaries() {
    let bad = "struct Defer<'a> { x: &'a [&'a str] }\nfn defer<'r>(x: &'r [&'r str]) -> Defer<'r> { Defer { x } }\nfn main() {\n    let x = defer(&vec![\"a\", \"b\"]);\n    println!(\"{}\", x.x[0]);\n}\n";
    let d = check(bad);
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0716"), "{d:?}");
    let ok = r#"
fn first(v: &Vec<String>) -> &String { &v[0] }
fn len(s: &String) -> usize { s.len() }
struct S<'a> { r: &'a String }
struct K<'a>(&'a ());
fn main() {
    let a = &String::from("x");
    let n = len(&String::from("yy"));
    let s = S { r: &String::from("z") };
    let t = (&String::from("w"), 1);
    let f = first(&vec![String::from("q")]).clone();
    let g = { let k = &String::from("k"); k.len() };
    let k = K(&());
    let _ = k.0;
    println!("{} {} {} {} {} {}", a, n, s.r, t.0, f, g);
}
"#;
    assert_eq!(check(ok), vec![]);
    // (a borrow of a temporary that must be 'static)
    let d = check("fn bar<'a>() -> &'a mut u32 {\n    &mut 4\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2, "{d:?}");
}

/// What the review of the first version found (#19): code rustc accepts that must stay accepted, and errors that must
/// be found
#[test]
fn review_cases() {
    let ok = r#"
fn take_g(_g: fn(&'static u8, &'static u8) -> &u8) {}
fn take_h<F: Fn(&'static u8, &'static u8) -> &u8>(_f: F) {}
trait Source { type Item; }
trait Target { type Out; }
struct Wrap<T>(T);
impl<'a, T: Source<Item = &'a u8>> Target for Wrap<T> { type Out = &'a u8; }
trait Get { fn fetch(&self) -> &'static str; }
impl Get for &'static str { fn fetch(&self) -> &'static str { *self } }
fn make() -> u32 { 1 }
fn label(_: *const u32) -> &'static str { "ok" }
fn main() {
    let r = label(&make());
    println!("{}", r);
    let s: &'static str = "x";
    println!("{}", s.fetch());
}
"#;
    assert_eq!(check(ok), vec![]);
    // (two elided inputs are ambiguous whatever an input not understood holds: E0106)
    let d = check("struct Data;\nfn take(_f: fn(&u8, &Data) -> &u8) {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].1.contains("E0106"), "{d:?}");
    // (`let .. else` whose else block matches another value binds from its own scrutinee)
    assert_eq!(check("fn f<'a, 'b>(x: Option<&'a u32>, y: Option<&'b u32>, d: &'a u32) -> &'a u32 {\n    let Some(r) = x else { match y { Some(_) => return d, None => return d } };\n    r\n}\nfn main() {}\n"), vec![]);
    // (an or-pattern arm with a guard is lowered as one arm per alternative)
    one_error("enum E<'a> { L(&'a u32), R(&'a u32), N }\nfn f<'a, 'b>(x: &'a u32, y: E<'b>, flag: bool) -> &'a u32 {\n    match y { E::L(r) | E::R(r) if flag => r, _ => x }\n}\nfn main() {}\n", 3);
    // (a shadowing `let` reads the value it shadows)
    one_error("fn f<'a, 'b>(_x: &'a u32, y: &'b u32) -> &'a u32 {\n    let y = y;\n    y\n}\nfn main() {}\n", 3);
    // (a struct-like variant)
    one_error("enum E<'a> { V { r: &'a u32 } }\nfn f<'a, 'b>(_x: &'a u32, y: &'b u32) -> E<'a> {\n    E::V { r: y }\n}\nfn main() {}\n", 3);
    // (the receiver's tree is the outer call's, though an argument calls a method too)
    one_error("struct S<'a> { r: &'a u32 }\nimpl<'a> S<'a> {\n    fn set(&mut self, v: &'a u32) { self.r = v; }\n    fn get(&self) -> &'a u32 { self.r }\n}\nfn f<'a, 'b>(s: &mut S<'a>, y: &S<'b>) {\n    s.set(y.get());\n}\nfn main() {}\n", 7);
}

/// Variance of recursive types: a cycle is computed to a fixed point (an invariant use anywhere in it makes the whole
/// cycle invariant; a cycle of covariant uses stays covariant)
#[test]
fn recursive_variance() {
    let inv = "struct A<'a> { b: Option<Box<B<'a>>>, p: *mut &'a u32 }\nstruct B<'a> { a: *const A<'a> }\nfn f<'a, 'b: 'a>(x: B<'b>) -> B<'a> {\n    x\n}\nfn main() {}\n";
    one_error(inv, 4);
    let co = "struct List<'a> { next: Option<Box<List<'a>>>, v: &'a u32 }\nfn g<'a, 'b: 'a>(x: List<'b>) -> List<'a> {\n    x\n}\nfn main() {}\n";
    assert_eq!(check(co), vec![]);
    // (E0207: a lifetime only an outlives predicate names is not constrained)
    let d = check("trait Tr { type Out; }\nstruct S;\nimpl<'a> Tr for S where S: 'a { type Out = &'a u8; }\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].1.contains("E0207"), "{d:?}");
    // (E0261 on the bounds of the type's own parameters)
    let d = check("struct S<'a: 'missing>(&'a u8);\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].1.contains("E0261"), "{d:?}");
}

/// A function the gate leaves out (no two regions in its signature) is checked from a `let` annotated with `'static`:
/// a borrow of a local or of a temporary block cannot be 'static
#[test]
fn static_annotations() {
    let d = check("fn main() {\n    let x: &'static u32 = {\n        let y = 42;\n        &y\n    };\n    println!(\"{}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("does not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let x: &'static u32 = &{\n        let y = 42;\n        y\n    };\n    println!(\"{}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("temporary"), "{d:?}");
    assert_eq!(check("fn main() {\n    let x: &'static u32 = &42;\n    let s: &'static str = \"a\";\n    println!(\"{} {}\", x, s);\n}\n"), vec![]);
}

/// Drop check: a value whose type implements `Drop` uses what it borrows when it is dropped, unless it was moved
#[test]
fn drop_check() {
    let bad = "struct Foo<'a> { x: Option<&'a u32> }\nimpl<'a> Drop for Foo<'a> { fn drop(&mut self) {} }\nfn main() {\n    let mut x = Foo { x: None };\n    let y = 0;\n    x.x = Some(&y);\n}\n";
    let d = check(bad);
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("does not live long enough"), "{d:?}");
    let ok = r#"
struct D<'a>(&'a u32);
impl<'a> Drop for D<'a> { fn drop(&mut self) {} }
struct W<'p> { p: &'p mut i32 }
impl<'p> Drop for W<'p> { fn drop(&mut self) { *self.p += 1; } }
fn main() {
    let y = 1;
    let d = D(&y);
    let v = vec![&y];
    println!("{} {:?}", d.0, v);
    let mut x = 0;
    let w = W { p: &mut x };
    std::mem::drop(w);
    x = 1;
    println!("{}", x);
}
"#;
    assert_eq!(check(ok), vec![]);
}

/// A function the gate leaves out is checked from where something must be 'static: a callee's `T: 'static` or
/// `&'static T`, a struct literal with a field written `'static`; `&(&y)` borrows a temporary
#[test]
fn late_static() {
    let d = check("struct Foo { x: &'static u32 }\nfn foo() {\n    let a = 3;\n    let foo = Foo { x: &a };\n    let _ = foo.x;\n}\nfn main() { foo(); }\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`a` does not live long enough"), "{d:?}");
    let d = check("fn keep(_: &'static u32) {}\nfn main() {\n    let n = 42;\n    keep(&n);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("does not live long enough"), "{d:?}");
    let d = check("fn call1<'a>(_x: &'a usize) {\n    let y: usize = 3;\n    let z: &'a &usize = &(&y);\n    let _ = z;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("struct Foo { x: &'static u32 }\nstatic N: u32 = 1;\nfn keep(_: &'static u32) {}\nfn main() {\n    let foo = Foo { x: &N };\n    keep(&N);\n    keep(&5);\n    let _ = foo.x;\n}\n"), vec![]);
}

/// A local that keeps a loan of a value already dead, through a call of the program's fn whose result borrows from
/// its argument
#[test]
fn keep_through_calls() {
    let d = check("fn gimme(x: &(u32,)) -> &u32 { &x.0 }\nfn main() {\n    let x = gimme({\n        let v = (22,);\n        &v\n    });\n    println!(\"{:?}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`v` does not live long enough"), "{d:?}");
    // (a block's value that borrows its local is used as an argument after the local is gone: E0597 in rustc too,
    // whatever the callee returns (part 16). One that borrows nothing of the block's is fine)
    let d = check("fn first<'a>(_x: &u32, y: &'a u32) -> &'a u32 { y }\nfn main() {\n    let k = 1;\n    let x = first({ let v = 2; &v }, &k);\n    println!(\"{}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`v` does not live long enough"), "{d:?}");
    assert_eq!(check("fn first<'a>(_x: &u32, y: &'a u32) -> &'a u32 { y }\nfn main() {\n    let k = 1;\n    let x = first({ let v = &k; v }, &k);\n    println!(\"{}\", x);\n}\n"), vec![]);
}

/// A cast's type, with the regions written in it: `&x as &'static u32` borrows x for 'static
#[test]
fn casts() {
    let d = check("fn main() {\n    let x = 22_u32;\n    let y: &u32 = (&x) as &'static u32;\n    let _ = y;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    assert_eq!(check("fn main() {\n    let y = (&5u32) as &'static u32;\n    let s = \"a\" as &'static str;\n    let _ = (y, s);\n}\n"), vec![]);
}

/// Tuple literals, and `ref` / `ref mut` bindings (a `&mut` keeps what it points to invariant)
#[test]
fn tuples_and_ref_bindings() {
    one_error("fn foo(z: &mut Vec<(&u8, &u8)>, (x, y): (&u8, &u8)) {\n    z.push((x, y));\n}\nfn main() {}\n", 2);
    one_error("struct S<'b>(&'b i32);\nimpl<'b> S<'b> {\n    fn bar<'a>(&'a mut self) -> &'a mut &'a i32 {\n        let ref mut x = self.0;\n        x\n    }\n}\nfn main() {}\n", 5);
    assert_eq!(check("fn pair<'a>(x: &'a u8, y: &'a u8) -> (&'a u8, &'a u8) { (x, y) }\nfn main() { let (a, b) = (1, 2); let p = pair(&a, &b); let ref q = p.0; println!(\"{} {}\", p.1, q); }\n"), vec![]);
}

/// A trait object's lifetime: written, or the default (the reference around it, the type parameter's one bound,
/// else 'static in a signature)
#[test]
fn object_lifetimes() {
    one_error("trait Test {}\nfn f<'a>(x: Box<dyn Test + 'a>) -> Box<dyn Test> {\n    x\n}\nfn main() {}\n", 3);
    one_error("trait Test {}\nfn f<'a, 'b>(x: &'a dyn Test) -> &'b dyn Test {\n    x\n}\nfn main() {}\n", 3);
    let ok = r#"
trait Test {}
struct Ref<'a, T: 'a + ?Sized> { r: &'a T }
struct SomeStruct<'a> { t: Ref<'a, dyn Test>, u: Ref<'a, dyn Test + 'a> }
fn c<'a>(t: Ref<'a, dyn Test + 'a>, mut ss: SomeStruct<'a>) { ss.t = t; }
fn d<'a>(x: &'a (dyn Test + 'a)) -> &'a dyn Test { x }
fn e(x: Box<dyn Test>) -> Box<dyn Test + 'static> { x }
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
}

/// `Box::new(x)` holds what x does; a value coerced to a trait object outlives the object's lifetime (unsizing)
#[test]
fn unsizing_to_objects() {
    one_error("use std::fmt::Debug;\nfn f<'a>(x: &'a i32) -> Box<dyn Debug> {\n    Box::new(x)\n}\nfn main() {}\n", 3);
    one_error("trait Foo {}\nimpl<'a> Foo for &'a [u8] {}\nfn c(v: &[u8]) -> Box<dyn Foo> {\n    Box::new(v)\n}\nfn main() {}\n", 4);
    one_error("trait Foo {}\nimpl<'a> Foo for &'a [u8] {}\nfn d<'a, 'b>(v: &'a [u8]) -> Box<dyn Foo + 'b> {\n    let x: Box<dyn Foo + 'b> = Box::new(v);\n    x\n}\nfn main() {}\n", 4);
    one_error("fn f<'a, 'b>(x: &'a i32) -> Box<&'b i32> {\n    Box::new(x)\n}\nfn main() {}\n", 2);
    let ok = r#"
use std::fmt::Debug;
trait Foo {}
impl<'a> Foo for &'a [u8] {}
fn e<'a: 'b, 'b>(v: &'a [u8]) -> Box<dyn Foo + 'b> { Box::new(v) }
fn g<'a>(x: &'a i32) -> Box<dyn Debug + 'a> { Box::new(x) }
fn h(x: &i32) -> Box<dyn Debug> { Box::new(*x) }
fn k<'a>(x: &'a i32) -> Box<&'a i32> { Box::new(x) }
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
}

/// `&e` of a value no constant promotion makes static (a call, an operation on a local, a raw pointer comparison):
/// a temporary; a constant expression is promoted
#[test]
fn unpromoted_temporaries() {
    temp_error("fn main() {\n    let x: &'static i32 = &(5_i32.reverse_bits());\n    let _ = x;\n}\n", 2);
    temp_error("fn foo(_: &'static u32) {}\nfn id<T>(t: T) -> T { t }\nfn main() {\n    foo(&id(5u32));\n}\n", 4);
    temp_error("fn main() {\n    let n = 3;\n    let x: &'static i32 = &(n + 1);\n    let _ = x;\n}\n", 3);
    temp_error("fn main() {\n    let x: &'static bool = &(42 as *const i32 == 43 as *const i32);\n    let _ = x;\n}\n", 2);
    temp_error("fn main() {\n    let x: &'static u32 = unsafe { &std::mem::transmute(3.0f32) };\n    let _ = x;\n}\n", 2);
    let ok = r#"
const C: i32 = 4;
fn main() {
    let a: &'static i32 = &(1 + 2);
    let b: &'static i32 = &(C * 2);
    let c: &'static (i32, bool) = &(3, true);
    let d: &'static usize = &std::mem::size_of::<u64>();
    let n = 3;
    let e = &(n + 1);
    let f = &(5_i32.reverse_bits());
    println!("{} {} {:?} {} {} {}", a, b, c, d, e, f);
}
"#;
    assert_eq!(check(ok), vec![]);
}

/// A closure holds what it captures: by value, the value's regions; by reference, a borrow of the local
#[test]
fn closure_captures() {
    one_error("fn f(x: &isize) -> Box<dyn FnMut() -> isize + 'static> {\n    Box::new(move || *x)\n}\nfn main() {}\n", 2);
    one_error("fn consume<T: 'static>(_: T) {}\nfn foo<'a>(u: &'a u8) {\n    let c = move || u;\n    consume(c);\n}\nfn main() {}\n", 4);
    let d = check("fn f(x: &i32) -> Box<dyn Fn() -> i32> {\n    Box::new(|| *x)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2, "{d:?}");
    let ok = r#"
fn g<'a>(x: &'a isize) -> Box<dyn FnMut() -> isize + 'a> { Box::new(move || *x) }
fn consume<T: 'static>(_: T) {}
fn h<F: Fn() -> usize>(f: F) -> usize { f() }
fn main() {
    let v = vec![1, 2];
    let n = h(|| v.len());
    let s = String::from("a");
    consume(move || s.len());
    let w = 3;
    let c = || w + 1;
    println!("{} {}", n, c());
}
"#;
    assert_eq!(check(ok), vec![]);
}

/// Type arguments written at a call (`f::<&'a u32>()`, `x.m::<&'a u8>()`) carry the regions they name
#[test]
fn turbofish_regions() {
    one_error("fn foo<T: 'static>() {}\nfn boo<'a>() {\n    foo::<&'a u32>();\n}\nfn main() {}\n", 3);
    one_error("struct Foo;\nimpl Foo {\n    fn some_method<A: 'static>(self) {}\n}\nfn caller<'a>(_x: &isize) {\n    Foo.some_method::<&'a isize>();\n}\nfn main() {}\n", 6);
    let ok = "fn foo<T: 'static>() {}\nfn id<T>(t: T) -> T { t }\nfn boo<'a>(x: &'a u32) -> &'a u32 {\n    foo::<&'static u32>();\n    id::<&'a u32>(x)\n}\nfn main() {}\n";
    assert_eq!(check(ok), vec![]);
}

/// A borrow of a local that escapes as the returned value is reported where it is returned (E0515); a raw pointer
/// cast may change the regions of what it points to; a projection's self type implies its bounds
#[test]
fn returns_casts_projections() {
    let d = check("fn f<'a, 'b>(x: i32) -> (&'a i32, &'b i32) {\n    let y = &x;\n    (y, y)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0515"), "{d:?}");
    let d = check("fn id<T>(x: T) -> T { x }\nstruct Test;\nfn s<'a>() -> &'a Test {\n    let t = &id(Test);\n    t\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("temporary"), "{d:?}");
    let ok = r#"
struct Foo<'a> { a: &'a () }
fn extend<'a>(v: *const Foo<'a>) -> *const Foo<'static> { v as *const Foo<'static> }
trait Trait { type Type; }
impl<T> Trait for T { type Type = (); }
fn f<'a, 'b>(s: &'b str, _: <&'a &'b () as Trait>::Type) -> &'a str where &'a &'b (): Trait { s }
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
    // (the result of `f<'a, 'b: 'a>(x: &'b T) -> &'a T` may borrow x)
    let d = check("fn f<'a, 'b: 'a>(x: &'b String, _y: &'a u8) -> &'a str { x.as_str() }\nfn main() {\n    let s = String::from(\"a\");\n    let n = 1u8;\n    let r = f(&s, &n);\n    drop(s);\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("because it is borrowed"), "{d:?}");
}

#[test]
fn pin_can_shorten_the_lifetime_of_its_trait_object() {
    let source = r#"
use std::future::Future;
use std::pin::Pin;
struct Holder<'a, T> { value: Pin<Box<dyn Future<Output = T> + Send + 'a>> }
impl<'a, T> Holder<'a, T> {
    fn get(&mut self) -> Pin<&mut (dyn Future<Output = T> + Send)> { self.value.as_mut() }
}
fn main() {}
"#;
    assert_eq!(check(source), vec![]);

    let source = r#"
use std::pin::Pin;
trait Obj {}
fn extend<'a, 'b>(value: Pin<&'a mut (dyn Obj + 'a)>) -> Pin<&'a mut (dyn Obj + 'b)> where 'b: 'a {
    value
}
fn main() {}
"#;
    let errors = check(source);
    assert!(errors.iter().any(|(line, msg)| *line == 5 && msg.contains("must outlive")), "{errors:?}");
}

/// The types an item writes are well formed: `&'a T` needs T: 'a (E0309), `&'static T` T: 'static (E0310),
/// `&'a &'b U` 'b: 'a (E0491), as declared or implied by the signature's or the impl header's types
#[test]
fn written_types_well_formed() {
    let first = |src: &str| check(src).into_iter().next().map(|d| (d.0, d.1)).unwrap_or_default();
    let d = first("struct Foo<T> {\n    foo: &'static T,\n}\nfn main() {}\n");
    assert!(d.0 == 2 && d.1.contains("E0310"), "{d:?}");
    let d = first("pub trait Foo<'a> {\n    type Bar;\n}\nimpl<'a, T> Foo<'a> for T {\n    type Bar = &'a T;\n}\nfn main() {}\n");
    assert!(d.0 == 5 && d.1.contains("E0309"), "{d:?}");
    let d = first("fn ordering4<'a, 'b, F>(a: &'a usize, b: &'b usize, x: F) where F: FnOnce(&'a &'b usize) {}\nfn main() {}\n");
    assert!(d.0 == 1 && d.1.contains("E0491"), "{d:?}");
    // (in a fn pointer's or a trait object's type)
    let d = first("struct Foo<T> {\n    x: fn() -> &'static T,\n}\nfn main() {}\n");
    assert!(d.0 == 2 && d.1.contains("E0310"), "{d:?}");
    let d = first("trait Object<T> {}\nstruct Foo<T> {\n    x: Box<dyn Object<&'static T>>,\n}\nfn main() {}\n");
    assert!(d.0 == 3 && d.1.contains("E0310"), "{d:?}");
    let ok = r#"
pub trait Foo<'a> { type Bar; }
impl<'a, T: 'a> Foo<'a> for T { type Bar = &'a T; }
pub trait Baz<'a> { type Q; }
impl<'a, T> Baz<'a> for &'a T { type Q = &'a T; }
struct Ok<T: 'static> { x: &'static T }
struct Inferred<'a, T> { x: &'a T }
trait Mine {}
fn f1<'a, 'b, F>(a: &'a &'b usize, x: F) where F: FnOnce(&'a &'b usize) {}
fn f2<'a, 'b: 'a, F: FnOnce(&'a &'b usize)>(x: F) {}
fn f3<'a, K: Mine, L: Into<&'a K>>() {}
fn f4<K, F: Fn(&K)>(x: F) {}
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
}

/// A check begun late (a `'static` annotation in a function the gate left out) knows its parameters; array literals
/// and indexed places are followed; a reborrow through a shared reference lives as long as it alone
#[test]
fn late_params_arrays_indexes() {
    one_error("struct Dog { c: usize }\nimpl Dog {\n    fn chase(&mut self) {\n        let p: &'static mut usize = &mut self.c;\n        *p += 1;\n    }\n}\nfn main() {}\n", 4);
    temp_error("static FOO: u32 = 50;\nfn main() {\n    let v: &'static [&'static u32; 1] = &[&FOO];\n    let _ = v;\n}\n", 3);
    one_error("pub struct Buffer<'a> { buf: &'a mut [u8] }\npub fn foo<'a>(buffer: &mut Buffer<'a>) {\n    buffer.buf = &mut buffer.buf[..];\n}\nfn main() {}\n", 3);
    let ok = r#"
fn read(buf: &mut &[u8]) -> u8 {
    let v = buf[0];
    *buf = &buf[1..];
    v
}
fn first<'a>(xs: &'a [u32]) -> &'a u32 { &xs[0] }
fn mid<'a>(v: &'a Vec<u8>) -> &'a [u8] { &v[1..] }
fn main() {
    let a: &'static [u32; 3] = &[1, 2, 3];
    let mut s: &[u8] = &[1, 2];
    println!("{} {} {:?}", read(&mut s), first(a), mid(&vec![1, 2]));
}
"#;
    assert_eq!(check(ok), vec![]);
}

/// Tuple struct constructors (`B(a)`), calls through trait objects, and unit structs that need dropping (not
/// promoted); a constructor of constants is promoted
#[test]
fn ctors_dyn_calls_drop_units() {
    one_error("trait Foo { fn dummy(&self) {} }\nstruct B<'a>(&'a (dyn Foo + 'a));\nfn foo<'a>(a: &dyn Foo) -> B<'a> {\n    B(a)\n}\nfn main() {}\n", 4);
    one_error("trait Foo { fn borrowed<'a>(&'a self) -> &'a (); }\nfn f<'a, 'b>(x: &'a dyn Foo) -> &'b () {\n    x.borrowed()\n}\nfn main() {}\n", 3);
    // (a method of the prelude taking `&self` returns a borrow of self)
    one_error("fn bad<'a>(s: &String) -> &'a str {\n    s.as_str()\n}\nfn main() {}\n", 2);
    assert_eq!(check("fn ok<'a>(s: &'a String) -> &'a str { s.as_str() }\nfn first<'a>(v: &'a [u8]) -> Option<&'a u8> { let mut it = v.iter(); it.next() }\nfn main() {}\n"), vec![]);
    let d = check("struct Test;\nimpl Drop for Test { fn drop(&mut self) {} }\nfn create<'a>() -> &'a Test {\n    let t = &Test;\n    return t;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0515"), "{d:?}");
    let ok = r#"
struct Generic<T>(T);
struct Struct<'a, T>(&'a T);
struct Unit;
trait Foo { fn borrowed<'a>(&'a self) -> &'a (); }
fn fine<'a>() -> Struct<'a, Generic<()>> { Struct(&Generic(())) }
fn unit<'a>() -> &'a Unit { &Unit }
fn same<'a>(x: &'a dyn Foo) -> &'a () { x.borrowed() }
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
}

/// A closure's body is checked against the signature the bound it is passed to gives it (the regions of its
/// parameters are the bound's, higher-ranked; its result's, the bound's), or against its annotations
#[test]
fn closure_bodies() {
    one_error("fn foo(_: impl FnOnce(&u32) -> &u32) {}\nfn bar() {\n    let x = 22;\n    foo(|a| &x);\n}\nfn main() {}\n", 4);
    one_error("fn with<R, F>(f: F) -> R where F: FnOnce(&isize) -> R { f(&3) }\nfn return_it<'a>() -> &'a isize {\n    with(|o| o)\n}\nfn main() {}\n", 3);
    one_error("fn foo(_: impl for<'a> FnOnce(&'a u32, &u32) -> &'a u32) {}\nfn main() {\n    foo(|a, b| b);\n}\n", 3);
    one_error("fn main() {\n    let i = &3;\n    let f = |x: &i32| -> &i32 { x };\n    let _ = f(i);\n}\n", 3);
    let ok = r#"
struct A { name: String }
fn foo(_: impl FnOnce(&u32) -> &u32) {}
fn pick(_: impl for<'a> FnOnce(&'a u32, &u32) -> &'a u32) {}
fn with<R, F>(f: F) -> R where F: FnOnce(&isize) -> R { f(&3) }
fn main() {
    foo(|a| a);
    pick(|a, _b| a);
    let n = with(|o| *o + 1);
    let v = vec![1];
    let g = || &v;
    let h = |x| x;
    let a = [A { name: "1".to_string() }, A { name: "2".to_string() }];
    let s = a.is_sorted_by_key(|a| a.name.as_str());
    println!("{} {:?} {} {}", n, g(), h(1), s);
}
"#;
    assert_eq!(check(ok), vec![]);
}

/// A signature that writes 'static is checked; a by-value `self` keeps the result's named regions; a borrow of a
/// Box's content is a loan; a local bound to a fn with lifetime parameters is that fn at its calls; an impl method
/// ties no region the trait leaves free to its header's lifetimes
#[test]
fn statics_selfs_boxes_aliases_impls() {
    let d = check("fn function(x: isize) -> &'static [isize] {\n    &[x]\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0515"), "{d:?}");
    one_error("struct Flag<'a> { desc: &'a str }\nimpl<'a> Flag<'a> {\n    fn set(self, s: &str) -> Flag<'a> {\n        Flag { desc: s }\n    }\n}\nfn main() {}\n", 4);
    let d = check("struct B { i: isize }\nstruct A<'r> { p: &'r B }\nfn make_a(p: &B) -> A { A { p } }\nfn mk<'a>() -> A<'a> {\n    let b: Box<B> = Box::new(B { i: 1 });\n    let bb: &B = &*b;\n    make_a(bb)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0515"), "{d:?}");
    one_error("use std::cell::Cell;\nfn check<'a, 'b>(_x: Cell<&'a ()>, _y: Cell<&'b ()>) where 'a: 'b {}\nfn test<'a, 'b>(x: Cell<&'a ()>, y: Cell<&'b ()>) {\n    let f = check;\n    f(x, y);\n}\nfn main() {}\n", 5);
    let d = check("struct R<'a, T>(T, &'a ());\nimpl<'a, T: 'a> Iterator for R<'a, T> {\n    type Item = &'a mut T;\n    fn next(&'a mut self) -> Option<Self::Item> { None }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0308"), "{d:?}");
    let ok = r#"
struct R<'a, T>(T, &'a T);
impl<'a, T: 'a> Iterator for R<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> { Some(self.1) }
}
struct Flag<'a> { desc: &'a str }
impl<'a> Flag<'a> { fn set(self, s: &'a str) -> Flag<'a> { Flag { desc: s } } }
fn s() -> &'static str { "a" }
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
}

/// `let _: T = e;` relates e to T; fn pointer types carry their regions (contravariant in the parameters), and so
/// make structs that hold them contravariant; a type argument's well-formedness is implied (`Option<&'s &'l ()>`);
/// `self: &Struct` elides as `&self` does
#[test]
fn wildcards_fn_pointers_typed_self() {
    one_error("struct Co<'a> { f: fn(&'a isize) }\nfn use_<'short, 'long>(c: Co<'long>, _w: Option<&'short &'long ()>) {\n    let _: Co<'short> = c;\n}\nfn main() {}\n", 3);
    one_error("use std::cell::Cell;\nstruct Foo<'a> { x: Cell<Option<&'a isize>> }\nfn use_<'short, 'long>(c: Foo<'short>, _w: Option<&'short &'long ()>) {\n    let _: Foo<'long> = c;\n}\nfn main() {}\n", 4);
    one_error("struct S {}\nimpl S {\n    fn r(self: &S, f: &u32) -> &u32 {\n        f\n    }\n}\nfn main() {}\n", 4);
    let ok = r#"
struct Contra<'a> { f: fn(&'a isize) }
struct S<'a, 'b> { f: &'a isize, g: &'b isize }
type F<'a> = fn(&mut Vec<&'a u8>) -> Option<&'static str>;
fn a<'short, 'long>(c: Contra<'short>, _w: Option<&'short &'long ()>) { let _: Contra<'long> = c; }
fn b<'short, 'long>(c: S<'long, 'short>, _w: Option<&'short &'long ()>) { let _: S<'long, 'short> = c; let _: S<'short, 'short> = c; }
fn apply<'a>(f: fn(&'a u8) -> &'a u8, x: &'a u8) -> &'a u8 { f(x) }
fn g(_: &mut Vec<&u8>) -> Option<&'static str> { None }
fn alias<'a>(v: &'a F<'a>) -> &'a F<'a> { v }
struct T {}
impl T { fn r(self: &T, _f: &u32) -> &T { self } }
fn main() { let f: F = g; let _ = alias(&f); }
"#;
    assert_eq!(check(ok), vec![]);
}

/// A type written in a body (a `let` annotation, a struct literal's) is well formed; `if` / `match` values follow
/// their branches; a Box's content is borrowed for a `&self` method called through a trait object
#[test]
fn body_wf_branches_box_receivers() {
    one_error("fn call2<'a, 'b>(_a: &'a usize, _b: &'b usize) {\n    let _z: Option<&'b &'a usize> = None;\n}\nfn main() {}\n", 2);
    one_error("use std::cell::Cell;\nstruct Foo<'a: 'b, 'b> { x: Cell<&'a u32>, y: Cell<&'b u32> }\nfn bar<'a, 'b>(x: Cell<&'a u32>, y: Cell<&'b u32>) {\n    Foo { x, y };\n}\nfn main() {}\n", 4);
    one_error("struct Inv<'a>(Option<&'a mut &'a mut ()>);\nfn mk() -> Inv<'static> { Inv(None) }\nfn unify<'a>(x: Option<Inv<'a>>, f: fn(Inv<'a>)) {\n    let bad = if x.is_some() {\n        x.unwrap()\n    } else {\n        mk()\n    };\n    f(bad);\n}\nfn main() {}\n", 7);
    let d = check("trait Foo { fn borrowed<'a>(&'a self) -> &'a (); }\nfn owned(x: Box<dyn Foo>) -> &'static () {\n    x.borrowed()\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0515"), "{d:?}");
    let ok = r#"
struct Foo<'a: 'b, 'b> { x: &'a u32, y: &'b u32 }
fn bar<'a, 'b>(x: &'a u32, y: &'b u32) -> u32 { let f = Foo { x, y }; *f.x + *f.y }
fn pick<'a>(c: bool, x: &'a u8, y: &'a u8) -> &'a u8 { let r = if c { x } else if *y > 0 { y } else { panic!() }; r }
fn m<'a>(o: Option<&'a u8>, d: &'a u8) -> &'a u8 { let r = match o { Some(v) => v, None => d }; r }
fn w<'a, 'b: 'a>(_x: &'a u8, _y: &'b u8) { let _z: Option<&'a &'b u8> = None; }
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
}

/// A check begun late that meets a local bound before it began is done again from the function's start
#[test]
fn late_check_from_the_start() {
    let d = check("fn foo<F: FnOnce() + 'static>(_p: F) {}\nfn main() {\n    let x = 3;\n    let y = &x;\n    foo(move || {\n        let _a = *y;\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    let d = check("struct S { p: &'static str }\nfn main() {\n    let p = \"F\".to_string();\n    let p: &str = &p;\n    let s: Box<S> = Box::new(S { p: p });\n    let _: &'static str = \"ok\";\n    let _ = s;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    assert_eq!(check("fn main() {\n    let v = vec![1];\n    let r = &v;\n    let s: &'static str = \"a\";\n    println!(\"{:?} {}\", r, s);\n}\n"), vec![]);
}

/// A trait's `Self: 'x` bounds hold of the types that implement it and of its objects (E0478, E0310)
#[test]
fn trait_self_outlives() {
    let first = |src: &str| check(src).into_iter().next().map(|d| (d.0, d.1)).unwrap_or_default();
    let d = first("trait Wedding<'t>: 't {}\nstruct Prince<'kiss, 'snow> {\n    child: Box<dyn Wedding<'kiss> + 'snow>,\n}\nfn main() {}\n");
    assert!(d.0 == 3 && d.1.contains("E0478"), "{d:?}");
    let d = first("pub trait Arbitrary: Sized + 'static {}\nstruct W<'a, A>(&'a A);\nimpl<'a, A: Clone> Arbitrary for W<'a, A> {}\nfn main() {}\n");
    assert!(d.0 == 3 && d.1.contains("E0478"), "{d:?}");
    // (a struct's own requirements on its arguments are not seen: `V<A>` may require `A: 'static`)
    let d = first("pub trait Arbitrary: 'static {}\nstruct V<A>(A);\nimpl<A: Clone> Arbitrary for Vec<A> {}\nfn main() {}\n");
    assert!(d.0 == 3 && d.1.contains("E0310"), "{d:?}");
    // (a lifetime used only in a bound's `Fn(..)` arguments is used)
    assert_eq!(check("struct Inv<'a> { f: Box<dyn FnOnce(&mut &'a isize) + 'static> }\nfn main() {}\n"), vec![]);
    let ok = r#"
trait Wedding<'t>: 't {}
struct Prince<'kiss, 'snow: 'kiss> { child: Box<dyn Wedding<'kiss> + 'snow> }
pub trait Arbitrary: 'static {}
struct V<A>(A);
impl<A: Clone + 'static> Arbitrary for V<A> {}
struct W<'a, A>(&'a A);
impl<'a, A: Clone> Clone for W<'a, A> { fn clone(&self) -> Self { W(self.0) } }
fn main() {}
"#;
    assert_eq!(check(ok), vec![]);
}

/// The two sides of a comparison are of one type: their invariant parts are the same
#[test]
fn comparisons() {
    one_error("fn cmp<'a, 'b>(x: *mut &'a i32, y: *mut &'b i32) -> bool {\n    x == y\n}\nfn main() {}\n", 2);
    assert_eq!(check("fn hr<'a>(f: fn(&'a i32), g: fn(&i32)) -> bool { f == g }\nfn co<'a, 'b>(x: &'a i32, y: &'b i32) -> bool { x == y }\nfn main() {}\n"), vec![]);
}

/// A receiver of the self type names its lifetimes as the impl's self type does (E0308)
#[test]
fn self_parameter_lifetimes() {
    let d = check("struct Foo<'a, 'b> { x: &'a isize, y: &'b isize }\nimpl<'a, 'b> Foo<'a, 'b> {\n    fn bar(\n        self: Foo<'b, 'a>,\n    ) {}\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0308"), "{d:?}");
    assert_eq!(check("struct Foo<'a, 'b> { x: &'a isize, y: &'b isize }\nimpl<'a, 'b> Foo<'a, 'b> {\n    fn bar(self: Foo<'a, 'b>) {}\n    fn baz(self: &Foo<'a, 'b>) {}\n    fn qux(self: Box<Self>) {}\n}\nfn main() {}\n"), vec![]);
}

/// A closure's captures hold regions of the function it is in, related in its body as that function knows them
#[test]
fn closure_captures_regions() {
    one_error("trait B {}\nimpl<F> B for F {}\nfn produce<'a, 'b: 'a>(data: &'b mut Vec<&'b u32>, value: &'a u32) -> impl B + 'b {\n    let x = move || {\n        let value: &'a u32 = value;\n        data.push(value);\n    };\n    x\n}\nfn main() {}\n", 6);
    let ok = r#"
trait B {}
impl<F> B for F {}
fn produce<'a, 'b: 'a>(data: &'a mut Vec<&'a u32>, value: &'b u32) -> impl B + 'a {
    let x = move || { let value: &'a u32 = value; data.push(value); };
    x
}
pub fn f<'a>(_: &'a i32, _: impl FnOnce(&mut &mut &'a i32)) {}
pub fn h<'a>(p: &'a i32) { f(p, |x: &mut &mut &'a i32| { let _: &mut &mut &'a i32 = x; }) }
fn main() {
    let v = vec![1u8];
    let r = &v;
    let c = || r.len();
    println!("{}", c());
}
"#;
    assert_eq!(check(ok), vec![]);
}

/// An impl's self type is well formed (required of a call of its methods); a for loop's items of a Vec, an array or
/// a slice have their elements' trees; a closure with no bound whose result is not written borrows nothing it owns
/// for its result, and is otherwise free
#[test]
fn self_wf_for_items_soft_results() {
    one_error("struct Foo<'a, 'b: 'a>(&'a &'b ());\nimpl<'a, 'b> Foo<'a, 'b> {\n    fn xmute(_a: &'b ()) -> &'a () { unreachable!() }\n}\npub fn foo<'a, 'b>(u: &'b ()) -> &'a () {\n    Foo::xmute(u)\n}\nfn main() {}\n", 6);
    let d = check("struct D<'a>(&'a ());\nfn f(v: Vec<D<'static>>) {\n    for ref mut d in v {\n        let y = ();\n        *d = D(&y);\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`y` does not live long enough"), "{d:?}");
    let ok = r#"
struct UsizeRef<'a> { a: &'a usize }
type RefTo = Box<dyn for<'r> Fn(&'r Vec<usize>) -> UsizeRef<'r>>;
fn first<'a>(v: &'a [&'a u8]) -> &'a u8 { for x in v { return *x; } &0 }
fn main() {
    let a: RefTo = Box::new(|vec: &Vec<usize>| UsizeRef { a: &vec[0] });
    let _ = a;
}
"#;
    assert_eq!(check(ok), vec![]);
}

/// E0195: an impl method's early-bound lifetimes (those with bounds) are the trait's; E0106 in extern blocks and for
/// `'_` in a field's trait object
#[test]
fn early_bound_and_extern_elision() {
    let d = check("trait Trait {\n    fn bar<'a, 'b: 'a>(x: &'a str, y: &'b str);\n}\nstruct Foo;\nimpl Trait for Foo {\n    fn bar<'a, 'b>(_x: &'a str, _y: &'b str) {}\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0195"), "{d:?}");
    let d = check("extern \"C\" {\n    pub fn g(_: &u8) -> &u8;\n    pub fn f() -> &u8;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0106"), "{d:?}");
    let d = check("use std::fmt::Debug;\nstruct Foo {\n    x: Box<dyn Debug + '_>,\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0106"), "{d:?}");
    assert_eq!(check("trait Trait { fn bar<'a, 'b: 'a>(x: &'a str, y: &'b str); }\nstruct Foo;\nimpl Trait for Foo { fn bar<'a, 'b: 'a>(_x: &'a str, _y: &'b str) {} }\nfn main() {}\n"), vec![]);
}

/// E0106 for an associated type's value that elides, and for a method with no receiver that elides as a free fn
#[test]
fn assoc_type_and_method_elision() {
    let d = check("trait MyTrait { type Output; }\nimpl MyTrait for &i32 {\n    type Output = &i32;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0106"), "{d:?}");
    let d = check("trait Foo {}\nstruct Xyz;\nimpl Xyz {\n    fn do_sth<'a>(\n        foo: &dyn Foo, _bar: &'a dyn Foo\n    ) -> &dyn Foo {\n        foo\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0106"), "{d:?}");
    assert_eq!(check("trait MyTrait { type Output; }\nimpl<'a> MyTrait for &'a i32 { type Output = &'a i32; }\nstruct X;\nimpl X { fn one(x: &u8) -> &u8 { x } }\nfn main() {}\n"), vec![]);
}

/// A closure that borrows a local and is returned: E0373 at the closure
#[test]
fn closure_returned_with_borrows() {
    let d = check("fn f() {\n    let g = |x: usize, y: usize| {\n        let f = |t: bool| if t { x } else { y };\n        return f;\n    };\n    let _ = g;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0373"), "{d:?}");
}

/// E0106 is not reported when a parameter is a struct that may hold lifetimes it does not write; it is reported at the
/// elided reference of a multi-line result type
#[test]
fn elision_with_hidden_lifetimes() {
    assert_eq!(check("struct S<'a> { x: &'a String }\nfn f(s: S) -> &String { s.x }\ntype S2<'a> = S<'a>;\nfn g(s: S2) -> &String { s.x }\nfn main() {}\n"), vec![]);
    let d = check("fn f() -> Vec<\n    &str\n> {\n    vec![]\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0106"), "{d:?}");
}

/// A struct holding a trait object is invariant in the lifetimes the object's trait arguments name
#[test]
fn invariant_through_trait_object_arguments() {
    let d = check("struct Inv<'a> {\n    f: Box<dyn FnOnce(&mut &'a isize) + 'static>,\n}\nfn longer<'r>(b: Inv<'r>) -> Inv<'static> {\n    b\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
    assert_eq!(check("struct Inv<'a> {\n    f: Box<dyn FnOnce(&mut &'a isize) + 'static>,\n}\nfn same<'r>(b: Inv<'r>) -> Inv<'r> {\n    b\n}\nfn main() {}\n"), vec![]);
}

/// A cast of a pointer to a trait object (or to a struct ending in one) may not lengthen the object's lifetime, also
/// when the target is inferred (`as _`)
#[test]
fn pointer_casts_keep_the_object_lifetime() {
    let d = check("trait Trait {}\nfn f<'a>(p: *mut (dyn Trait + 'a)) -> *mut (dyn Trait + 'static) {\n    p as _\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    let d = check("trait Trait {}\nstruct W<T: ?Sized>(T);\nfn f<'a>(p: *mut W<dyn Trait + 'a>) -> *mut W<dyn Trait + 'static> {\n    p as _\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    assert_eq!(check("trait Trait {}\nfn f<'a>(p: *mut (dyn Trait + 'static)) -> *mut (dyn Trait + 'a) {\n    p as _\n}\nfn main() {}\n"), vec![]);
}

/// `Self { .. }` builds the impl's self type, whose `'_` is a lifetime of the impl
#[test]
fn self_literal_has_the_impl_lifetimes() {
    let d = check("pub struct S<'a> {\n    f: &'a [u32],\n}\nimpl S<'_> {\n    pub fn new<'a>(f: &'a [u32]) -> S<'a> {\n        Self { f }\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    assert_eq!(check("pub struct S<'a> {\n    f: &'a [u32],\n}\nimpl<'b> S<'b> {\n    pub fn new(f: &'b [u32]) -> Self {\n        Self { f }\n    }\n}\nimpl S<'_> {\n    pub fn new2<'a>(f: &'a [u32]) -> S<'a> {\n        S { f }\n    }\n}\nfn main() {}\n"), vec![]);
}

/// `&*s` of a String or a Vec borrows the local
#[test]
fn deref_of_owned_string_and_vec() {
    let d = check("fn assert_static<T: 'static>(_t: T) {}\nfn main() {\n    let line = String::new();\n    match [&*line] {\n        [word] => assert_static(word),\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    let d = check("fn keep(_: &'static [u8]) {}\nfn main() {\n    let v: Vec<u8> = Vec::new();\n    keep(&*v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    assert_eq!(check("fn keep(_: &[u8]) {}\nfn main() {\n    let v: Vec<u8> = Vec::new();\n    keep(&*v);\n    let s = String::new();\n    let t: &str = &*s;\n    let _ = t;\n}\n"), vec![]);
}

/// The annotation of a `let` with no initializer is well formed, as is one in code after a `return`
#[test]
fn wf_of_uninitialized_lets() {
    let d = check("fn f<'a>() {\n    let x: &'static &'a ();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2, "{d:?}");
    let d = check("fn f<'a>() {\n    return;\n    let _: &'static &'a () = &&();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("fn f<'a>() {\n    let x: &'a &'static ();\n    x = &&();\n    let _ = x;\n}\nfn main() {}\n"), vec![]);
}

/// A reborrow through a parameter that must outlive one of the signature's lifetimes lives to the end of the
/// function: a later conflicting use of the place is an error
#[test]
fn reborrows_into_universal_regions_live_to_the_end() {
    let d = check("fn f<'a>(v: &'a mut Vec<u8>, keep: &mut Vec<&'a u8>) {\n    keep.push(&v[0]);\n    v.push(1);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("cannot borrow"), "{d:?}");
    let d = check("struct S<'a> {\n    r: Option<&'a mut u8>,\n}\nfn g<'a>(s: &mut S<'a>, x: &'a mut u8) {\n    s.r = Some(&mut *x);\n    *x = 2;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot assign"), "{d:?}");
    // (a reborrow for a shorter region ends where it is last used)
    assert_eq!(check("fn f<'a>(v: &'a mut Vec<u8>) {\n    let mut keep: Vec<&u8> = Vec::new();\n    keep.push(&v[0]);\n    keep.clear();\n    v.push(1);\n}\nfn main() {}\n"), vec![]);
}

/// A closure that returns a mutable borrow of what it captures by reference is `FnMut`: the borrow cannot escape
/// the call
#[test]
fn fnmut_closure_returning_a_captured_borrow() {
    let d = check("fn main() {\n    let mut x = 0;\n    let mut f = || &mut x;\n    let _ = f();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("cannot escape `FnMut`"), "{d:?}");
    let d = check("fn main() {\n    let mut v: Vec<()> = Vec::new();\n    || {\n        &mut v\n    };\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    // (a shared borrow, a closure passed where `FnOnce` is expected, one that returns a parameter)
    assert_eq!(check("fn once<R>(f: impl FnOnce() -> R) -> R {\n    f()\n}\nfn main() {\n    let x = 0;\n    let f = || &x;\n    let _ = f();\n    let mut y = 0;\n    let _ = once(|| &mut y);\n    let g = |z: &mut u8| &mut *z;\n    let mut w = 0;\n    let _ = g(&mut w);\n}\n"), vec![]);
}

/// A region the closure's bound binds flowing into a local of the function the closure is in
#[test]
fn borrowed_data_escapes_the_closure() {
    let d = check("fn with_int<F: FnOnce(&isize)>(f: F) {\n    let x = 3;\n    f(&x);\n}\nfn main() {\n    let mut x: Option<&isize> = None;\n    with_int(|y| x = Some(y));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("escapes outside of closure"), "{d:?}");
    assert_eq!(check("fn with_int<F: FnOnce(&isize)>(f: F) {\n    let x = 3;\n    f(&x);\n}\nfn main() {\n    let mut x: Option<isize> = None;\n    with_int(|y| x = Some(*y));\n    let z = 4;\n    let r = &z;\n    with_int(|y| {\n        let _ = (r, y);\n    });\n}\n"), vec![]);
}

/// A closure with no `move` borrows the copies it reads: one that outlives the block of what it reads is an error
#[test]
fn closures_borrow_the_copies_they_read() {
    let d = check("fn main() {\n    let f = {\n        let x = 0;\n        || x\n    };\n    let _ = f();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("fn main() {\n    let f = {\n        let x = 0;\n        move || x\n    };\n    let _ = f();\n    let y = 1;\n    let g = || y + 1;\n    let _ = (g(), y);\n}\n"), vec![]);
}

/// Returning a borrow of a temporary a call made (not promoted): E0515, also in a function the region check's gate
/// leaves out
#[test]
fn returned_borrow_of_a_temporary() {
    let d = check("fn id<T>(x: T) -> T {\n    x\n}\nfn f(_x: &isize) -> &isize {\n    return &id(3);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0515"), "{d:?}");
    assert_eq!(check("fn h() -> &'static str {\n    \"a\"\n}\nfn g(_x: &u8) -> &'static str {\n    h()\n}\nfn k(x: &u8) -> &u8 {\n    &*x\n}\nfn main() {}\n"), vec![]);
}

/// A closure made where nothing was expected has one region for a parameter with no type written: passed where a
/// bound takes a reference for any region, it is not general enough
#[test]
fn closure_parameter_not_general_enough() {
    let d = check("fn thing(_x: impl FnOnce(&u32)) {}\nfn main() {\n    let f = |_| ();\n    thing(f);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("not general enough"), "{d:?}");
    // (written in place, or with the parameter's type written: higher-ranked)
    assert_eq!(check("fn thing(_x: impl FnOnce(&u32)) {}\nfn main() {\n    thing(|_| ());\n    let f = |_: &u32| ();\n    thing(f);\n    let g = |x: u32| x;\n    let _ = g(1);\n}\n"), vec![]);
}

/// A fn whose result borrows from its parameter, passed where the bound's result is a type parameter: one type
/// for every region, which the fn's result is not
#[test]
fn fn_item_not_general_enough() {
    let d = check("fn all<F, T>(_f: F) where F: FnMut(&String) -> T {}\nfn id(x: &String) -> &String {\n    x\n}\nfn main() {\n    all(id);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("not general enough"), "{d:?}");
    assert_eq!(check("fn all<F, T>(_f: F) where F: FnMut(&String) -> T {}\nfn len(x: &String) -> usize {\n    x.len()\n}\nfn all2<F>(_f: F) where F: FnMut(&String) -> &String {}\nfn id(x: &String) -> &String {\n    x\n}\nfn main() {\n    all(len);\n    all2(id);\n}\n"), vec![]);
}

/// `#![deny(unused_lifetimes)]`, `#![deny(single_use_lifetimes)]`
#[test]
fn unused_and_single_use_lifetime_lints() {
    let d = check("#![deny(unused_lifetimes)]\nstruct Foo {}\nimpl<'a> Foo {}\nfn f<'b>(x: &'b u8) -> &'b u8 {\n    x\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("never used"), "{d:?}");
    let d = check("#![deny(single_use_lifetimes)]\nstruct Foo<'f> {\n    data: &'f u32,\n}\nimpl<'f> Foo<'f> {\n    fn get(&self) -> u32 {\n        *self.data\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("only used once"), "{d:?}");
    // (used twice; once in the result; once in an `impl` type; bounded)
    assert_eq!(check("#![deny(single_use_lifetimes)]\nfn a<'a>(x: &'a u32) -> &'a u32 {\n    x\n}\nfn b<'a>() -> &'a u32 {\n    &1\n}\nfn c<'a>(x: impl IntoIterator<Item = &'a i32>) {\n    for _ in x {}\n}\nfn d<'a, 'b: 'a>(_: &'a u8, _: &'b u8) {}\nfn main() {}\n"), vec![]);
}

/// E0637: `'_` as a bound, a reference with no lifetime in a where clause's bound
#[test]
fn anonymous_lifetimes_in_bounds() {
    let d = check("trait Foo<'a> {}\nimpl<'b: '_> Foo<'b> for i32 {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0637"), "{d:?}");
    let d = check("trait WithType<T> {}\nstruct Foo<T>(T);\nimpl<T> Foo<T>\nwhere\n    T: WithType<&u32>,\n{\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0637"), "{d:?}");
    assert_eq!(check("fn f<F: Fn(&u32) -> u32>(f: F) -> u32 {\n    f(&1)\n}\nfn g<'a, I: Iterator<Item = &'a u32>>(_i: I) {}\nfn main() {\n    let _ = f(|x| *x);\n}\n"), vec![]);
}

/// `for<'a> T: 'a` is `T: 'static`
#[test]
fn higher_ranked_outlives_is_static() {
    let d = check("fn foo<T>() where for<'a> T: 'a {}\nfn bar<'a>() {\n    foo::<&'a i32>();\n}\nfn main() {\n    bar();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("fn foo<T>() where for<'a> T: 'a {}\nfn main() {\n    foo::<&'static i32>();\n    foo::<u8>();\n}\n"), vec![]);
}

/// `sort_by_key` and the like take `FnMut(&T) -> K` for any region, K one type: a key borrowed from the element is an
/// error
#[test]
fn by_key_closures_cannot_return_borrows() {
    let d = check("struct P {\n    name: String,\n}\nfn main() {\n    let mut v: Vec<P> = Vec::new();\n    v.sort_by_key(|p| &p.name);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    assert_eq!(check("struct P {\n    name: String,\n    age: u32,\n}\nfn main() {\n    let mut v: Vec<P> = Vec::new();\n    v.sort_by_key(|p| p.age);\n    v.sort_by_key(|p| p.name.clone());\n    let a = v.iter().max_by_key(|&p| &p.name);\n    let mut w: Vec<&str> = vec![\"a\"];\n    w.sort_by_key(|s| *s);\n    let _ = a;\n}\n"), vec![]);
}

/// A statement's temporary borrowed by an assignment, or by a method of a local holding references, goes away at
/// the statement's end: E0716 when the borrow is used later
#[test]
fn statement_temporaries() {
    let d = check("fn id<T>(x: T) -> T {\n    x\n}\nfn main() {\n    let mut x;\n    x = &id(3);\n    let y = *x;\n    let _ = y;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0716"), "{d:?}");
    let d = check("fn id<T>(x: T) -> T {\n    x\n}\nfn main() {\n    let mut v: Vec<&i32> = Vec::new();\n    v.push(&id(3));\n    let _ = v.len();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check("fn id<T>(x: T) -> T {\n    x\n}\nfn main() {\n    let mut v: Vec<i32> = Vec::new();\n    v.push(*&id(3));\n    let x = &id(3);\n    let _ = (*x, v.len());\n}\n"), vec![]);
}

/// A borrow that must outlive a region of a local's type is held by that local (as NLL: live while the local is):
/// `fn insert(&'a mut self)` in `impl<'a> Foo<'a>`, an argument a `&mut self` method stores
#[test]
fn borrows_held_through_the_regions_of_a_type() {
    let d = check("struct Foo<'a> {\n    v: Vec<&'a str>,\n}\nimpl<'a> Foo<'a> {\n    fn insert(&'a mut self) {}\n}\nfn main() {\n    let mut foo = Foo { v: Vec::new() };\n    foo.insert();\n    foo.insert();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 10, "{d:?}");
    let d = check("struct S<'a> {\n    r: Option<&'a mut u8>,\n}\nimpl<'a> S<'a> {\n    fn set(&mut self, x: &'a mut u8) {\n        self.r = Some(x);\n    }\n    fn get(&self) -> u8 {\n        0\n    }\n}\nfn main() {\n    let mut y = 1;\n    let mut s = S { r: None };\n    s.set(&mut y);\n    y += 1;\n    let _ = s.get();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 16, "{d:?}");
    assert_eq!(check("struct S<'a> {\n    r: Option<&'a mut u8>,\n}\nimpl<'a> S<'a> {\n    fn set(&mut self, x: &'a mut u8) {\n        self.r = Some(x);\n    }\n    fn get(&self) -> u8 {\n        0\n    }\n}\nfn main() {\n    let mut y = 1;\n    let mut s = S { r: None };\n    s.set(&mut y);\n    let _ = s.get();\n    let _ = s.get();\n    y += 1;\n}\n"), vec![]);
}

/// E0261 in a body's `let` annotation, and in a trait's where clause
#[test]
fn undeclared_lifetimes_in_bodies_and_traits() {
    let d = check("fn main() {\n    let x: &'a u8 = &1;\n    let _ = x;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0261"), "{d:?}");
    let d = check("trait Tr<T>\nwhere\n    T: 'b,\n{\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0261"), "{d:?}");
    assert_eq!(check("struct S<'a>(&'a u8);\nimpl<'a> S<'a> {\n    fn f<'b>(&self, x: &'b u8) {\n        let _y: &'a u8 = self.0;\n        let _z: &'b u8 = x;\n        let _w: &'static str = \"\";\n    }\n}\ntrait Tr<'a, T: 'a> where T: 'static {}\nfn main() {}\n"), vec![]);
}

/// A closure made where nothing was expected has one region for its parameters' references in all its calls:
/// `|y| y` called with a local's borrow, then with a parameter returned, returns the local's
#[test]
fn closure_signature_regions_shared_by_its_calls() {
    let d = check("fn foo(x: &i32) -> &i32 {\n    let z = 4;\n    let f = |y| y;\n    let _k = f(&z);\n    f(x)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0515"), "{d:?}");
    assert_eq!(check("fn foo(x: &i32) -> &i32 {\n    let f = |y| y;\n    let _k = f(x);\n    f(x)\n}\nfn bar(x: &i32) -> &i32 {\n    let z = 4;\n    let f = |y: &i32| y;\n    let _k = f(&z);\n    f(x)\n}\nfn main() {}\n"), vec![]);
}

/// A temporary a `match` binds by `ref` goes away at the end of the statement; a `let`'s lives as long as the block
#[test]
fn scrutinee_temporaries_bound_by_ref() {
    let d = check("fn main() {\n    let msg;\n    match Some(\"Hello\".to_string()) {\n        Some(ref m) => {\n            msg = m;\n        }\n        None => panic!(),\n    }\n    println!(\"{}\", *msg);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check("fn main() {\n    let ref x = String::new();\n    match Some(String::new()) {\n        Some(ref m) => println!(\"{} {}\", m, x),\n        None => {}\n    }\n}\n"), vec![]);
}

/// A temporary a `let` extends (`let x = &f();`) goes away with the block's locals
#[test]
fn extended_temporaries_end_with_their_block() {
    let d = check("fn id<T>(x: T) -> T {\n    x\n}\nfn main() {\n    let r;\n    {\n        let x = &id(3);\n        r = x;\n    }\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check("fn id<T>(x: T) -> T {\n    x\n}\nfn main() {\n    let r;\n    let x = &id(3);\n    {\n        r = x;\n    }\n    println!(\"{} {}\", r, x);\n}\n"), vec![]);
}

/// A field, a type alias or an associated type naming a struct with lifetimes writes them (E0106), as many as it
/// has (E0107); a const's or a static's are 'static
#[test]
fn hidden_lifetimes_in_items() {
    let d = check("struct Bar<'a, T>(&'a T);\ntype B = Bar<u8>;\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0106"), "{d:?}");
    let d = check("struct Buzz<'a, 'b>(&'a str, &'b str);\nstruct Baz<'a> {\n    buzz: Buzz<'a>,\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0107"), "{d:?}");
    assert_eq!(check("struct Foo<'a> {\n    b: &'a [bool],\n}\nstatic F: Foo = Foo { b: &[true] };\nstruct W<'a> {\n    f: Foo<'a>,\n    g: fn(Foo) -> u8,\n}\nfn h(_f: Foo) {}\nfn main() {\n    let _ = &F;\n}\n"), vec![]);
}

/// E0195: a lifetime a type parameter's bound names is early-bound, in the trait as in the impl
#[test]
fn early_bound_through_type_parameter_bounds() {
    let d = check("trait Test<'p> {}\ntrait NoLifetime {\n    fn get<'p, T: Test<'p>>(&self) -> u8;\n}\nstruct Foo;\nimpl NoLifetime for Foo {\n    fn get<'p, T>(&self) -> u8 {\n        0\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0195"), "{d:?}");
    assert_eq!(check("trait Test<'p> {}\ntrait NoLifetime {\n    fn get<'p, T: Test<'p>>(&self) -> u8;\n}\nstruct Foo;\nimpl NoLifetime for Foo {\n    fn get<'p, T: Test<'p>>(&self) -> u8 {\n        0\n    }\n}\nfn main() {}\n"), vec![]);
}

/// A call through `dyn Fn(&'static u8)` passes arguments of the regions its bound writes; a static's regions are
/// 'static when it is assigned
#[test]
fn dyn_fn_calls_and_static_assignments() {
    let d = check("static FOO: &'static (dyn Fn(&'static u8) + Send + Sync) = &drop;\nfn main() {\n    let n = 42;\n    FOO(&n);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    let d = check("static FOO: u8 = 42;\nstatic mut BAR: &'static u8 = &FOO;\nfn set() {\n    let n = 42;\n    unsafe {\n        BAR = &n;\n    }\n}\nfn main() {\n    set();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    assert_eq!(check("static FOO: u8 = 42;\nstatic mut BAR: &'static u8 = &FOO;\nfn take(f: &dyn Fn(&u8), n: &u8) {\n    f(n);\n}\nfn main() {\n    unsafe {\n        BAR = &FOO;\n    }\n    take(&|_| {}, &1);\n}\n"), vec![]);
}

/// A pattern's path that writes lifetimes is a type annotation: the value matched outlives them
#[test]
fn pattern_paths_with_lifetimes() {
    let d = check("enum Foo<'a> {\n    Bar { field: &'a u32 },\n}\nfn main() {\n    let y = 22;\n    let foo = Foo::Bar { field: &y };\n    match foo {\n        Foo::Bar::<'static> { field: _z } => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("enum Foo<'a> {\n    Bar(&'a u32),\n}\nfn main() {\n    let y = 22;\n    let foo = Foo::Bar(&y);\n    match foo {\n        Foo::Bar(_z) => {}\n    }\n    static Z: u32 = 1;\n    let Foo::Bar::<'static>(_w) = Foo::Bar(&Z);\n}\n"), vec![]);
}

/// A call through a fn pointer passes its arguments into the pointer's parameters' regions; a fn item with the
/// type arguments written is a value of those regions
#[test]
fn fn_pointer_calls_and_fn_item_values() {
    let d = check("fn take<'a>(f: fn(&'a i32), x: &i32) {\n    f(x);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2, "{d:?}");
    let d = check("fn foo<'a>() {\n    let x = 0;\n    let f = &drop::<&'a i32>;\n    f(&x);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("fn take<'a>(f: fn(&'a i32), x: &'a i32) {\n    f(x);\n}\nfn id<T>(t: T) -> T {\n    t\n}\nfn g<'a>(a: &'a ()) {\n    let x = id::<&'a ()>;\n    let _: &'a () = x(a);\n}\nfn main() {}\n"), vec![]);
}

/// A returned iterator adapter holds the closure passed to it, and with it what the closure borrows (E0373)
#[test]
fn returned_adapter_holds_its_closure() {
    let d = check("struct L {\n    line: u32,\n}\nimpl L {\n    fn lines<'a>(self, s: &'a str) -> impl Iterator<Item = &'a str> {\n        s.split('\\n').enumerate().filter_map(move |(i, l)| if self.line as usize <= i { Some(l) } else { None })\n    }\n    fn lines2<'a>(self, s: &'a str) -> impl Iterator<Item = &'a str> {\n        s.split('\\n').enumerate().filter_map(|(i, l)| if self.line as usize <= i { Some(l) } else { None })\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("E0373"), "{d:?}");
    assert_eq!(check("struct B {\n    v: Vec<u32>,\n}\nimpl B {\n    fn find(&mut self, id: u32) -> Option<&mut u32> {\n        self.v.iter_mut().find(|a| **a == id)\n    }\n}\nfn main() {}\n"), vec![]);
}

/// `vec![&f()]`: a macro's arguments are not extended, the temporary goes away with the statement (not inside
/// `assert_eq!`, whose temporaries live as long as its statement)
#[test]
fn vec_macro_temporaries() {
    let d = check("fn id<T>(x: T) -> T {\n    x\n}\nfn main() {\n    let v = vec![&id(3)];\n    for &&x in &v {\n        let _ = x;\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check("fn one() -> i32 {\n    1\n}\nfn main() {\n    assert_eq!(vec![&one(), &2], vec![&1, &(one() + one())]);\n    let v = vec![&3];\n    let _ = v.len();\n}\n"), vec![]);
}

/// The hidden type of an `impl Trait` result of a fn with no region in its signature captures none: its regions
/// are 'static
#[test]
fn opaque_result_without_lifetimes_is_static() {
    let d = check("pub trait T {}\nstruct S<'a>(&'a ());\nimpl<'a> T for S<'a> {}\nfn foo() -> impl T {\n    let x = ();\n    S(&x)\n}\nfn main() {\n    let _ = foo();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    assert_eq!(check("use std::fmt::Display;\npub trait T {}\nstruct S<'a>(&'a ());\nimpl<'a> T for S<'a> {}\nfn foo() -> impl T {\n    S(&())\n}\nfn bar() -> impl Display {\n    \"x\"\n}\nfn main() {\n    let _ = (foo(), bar());\n}\n"), vec![]);
}

/// `Self(..)` in an impl of an instance that writes 'static (`impl A<&'static u8>`) builds that type
#[test]
fn self_constructor_of_a_static_instance() {
    let d = check("struct A<T>(T);\nimpl A<&'static u8> {\n    fn f() {\n        let x = 0;\n        Self(&x);\n    }\n}\nfn main() {\n    A::f();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
    assert_eq!(check("struct A<T>(T);\nimpl A<&'static u8> {\n    fn f() {\n        static X: u8 = 0;\n        Self(&X);\n        let y = 0;\n        let _ = A(&y);\n    }\n}\nfn main() {\n    A::f();\n}\n"), vec![]);
}

/// A call requires its parameters' types well formed (`&'a Foo<'b>`: 'b: 'a), and a local holds through the regions
/// of its type a borrow made before it is bound
#[test]
fn parameter_well_formedness_at_calls() {
    let d = check("struct Foo<'b>(Option<&'b ()>);\nimpl<'b> Foo<'b> {\n    fn xmute<'a>(&'a self, u: &'b u32) -> &'a u32 {\n        u\n    }\n}\nfn main() {\n    let f2 = Foo(None);\n    let dangling = {\n        let pointer = Box::new(42);\n        f2.xmute(&pointer)\n    };\n    println!(\"{}\", dangling);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("struct Foo<'b>(Option<&'b ()>);\nimpl<'b> Foo<'b> {\n    fn xmute<'a>(&'a self, u: &'b u32) -> &'a u32 {\n        u\n    }\n}\nfn main() {\n    let f2 = Foo(None);\n    let pointer = Box::new(42);\n    let ok = f2.xmute(&pointer);\n    println!(\"{}\", ok);\n}\n"), vec![]);
}

/// A closure made where nothing was expected that stores its parameter in what it captures: the function it is in
/// sees the store, and its calls' arguments flow there
#[test]
fn closure_stores_its_parameter_in_a_capture() {
    let d = check("fn extend<'a, 'b>(x: &mut (&'a str,), y: &'b str) {\n    let mut closure = |input| x.0 = input;\n    closure(y);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2, "{d:?}");
    let d = check("fn main() {\n    let mut v: Vec<&u8> = Vec::new();\n    {\n        let mut add = |s| v.push(s);\n        let x = 1;\n        add(&x);\n    }\n    let _ = v.len();\n}\n");
    assert!(d.len() == 1 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("fn extend<'a>(x: &mut (&'a str,), y: &'a str) {\n    let mut closure = |input| x.0 = input;\n    closure(y);\n}\nfn main() {}\n"), vec![]);
}

/// A destructuring `let` of `&f()` extends the temporary to its block: a binding into it returned is E0515
#[test]
fn destructuring_let_of_a_temporary() {
    let d = check("fn id<T>(x: T) -> T {\n    x\n}\nstruct Foo(isize);\nfn foo<'a>() -> &'a isize {\n    let &Foo(ref x) = &id(Foo(3));\n    x\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0515"), "{d:?}");
    assert_eq!(check("fn id<T>(x: T) -> T {\n    x\n}\nstruct Foo(isize);\nfn main() {\n    let &Foo(ref x) = &id(Foo(3));\n    let _ = *x;\n}\n"), vec![]);
}

/// The receiver's borrow comes before the arguments: a shared one (`v.get({ v.push(2); 0 })`) and a two-phase
/// borrow's reservation (`v.push(v.pop().unwrap())`) last while an argument that names the receiver is evaluated, and
/// a place written through `IndexMut` (`v[v.len() - 1] = 1` of a Vec) is borrowed before its index
#[test]
fn receiver_borrowed_before_the_arguments() {
    let d = check("fn main() {\n    let mut v = vec![0, 1];\n    v.get({\n        v.push(2);\n        0\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("cannot borrow `v` as mutable because it is also borrowed as immutable"), "{d:?}");
    let d = check("fn main() {\n    let mut v = vec![1, 2];\n    v.push(v.pop().unwrap());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("more than once at a time"), "{d:?}");
    let d = check("fn main() {\n    let mut v = vec![0u32; 4];\n    v[v.len() - 1] = 123;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(
        check("fn main() {\n    let mut v = vec![1usize, 2];\n    v.push(v.len());\n    let x = v.get(v.len() - 1).copied();\n    let n = v.len();\n    v[n - 1] = 3;\n    v[0] = v.len();\n    let mut a = [1, 2, 3];\n    a[a.len() - 1] = 4;\n    let mut vv = vec![vec![1]];\n    vv[0][0] = vv.len() as i32;\n    println!(\"{:?} {:?} {:?}\", x, a, vv);\n}\n"),
        vec![]
    );
}

/// A closure that calls a `&mut self` method of what it captures (`|| v.push(4)`), or writes it through an index
/// (`|| v[1] = 4`), captures it by `&mut`
#[test]
fn closure_capture_by_mut_method() {
    let d = check("fn main() {\n    let mut v: Vec<isize> = vec![1, 2, 3];\n    let r = &v[0];\n    let mut c = || {\n        v.push(4);\n    };\n    c();\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("cannot borrow `v` as mutable"), "{d:?}");
    let d = check("fn g<F: FnOnce()>(_a: &isize, f: F) {\n    f();\n}\nfn main() {\n    let mut v: Vec<isize> = vec![1, 2, 3];\n    g(&v[0], || {\n        v[1] = 4;\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    assert_eq!(
        check("fn main() {\n    let mut v: Vec<isize> = vec![1, 2, 3];\n    let mut c = || {\n        v.push(4);\n        v[0] = 2;\n    };\n    c();\n    let r = &v;\n    let n = || r.len();\n    println!(\"{:?} {}\", r, n());\n}\n"),
        vec![]
    );
}

/// A `&mut` local passed where a `&mut` is expected is reborrowed: one that must outlive a lifetime of the signature
/// lives to the function's end, so passing it again in a loop is E0499. `&mut dyn Tr` passed on to `&mut dyn Tr` may
/// shorten the object's lifetime (an unsizing coercion), and is no such reborrow
#[test]
fn implicit_reborrow_of_a_mut_argument() {
    let d = check("struct W<'a> {\n    func: fn(&'a mut u8),\n}\nimpl<'a> W<'a> {\n    fn in_loop(self, arg: &'a mut u8) {\n        loop {\n            (self.func)(arg)\n        }\n    }\n}\nfn main() {\n    let mut a = 1;\n    let w = W { func: |_| {} };\n    w.in_loop(&mut a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("more than once"), "{d:?}");
    let d = check("fn keep<'a>(v: &mut Vec<&'a mut u8>, x: &'a mut u8) {\n    for _ in 0..2 {\n        push(v, x);\n    }\n}\nfn push<'a>(v: &mut Vec<&'a mut u8>, x: &'a mut u8) {\n    v.push(x);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(
        check("fn bump(x: &mut u8) {\n    *x += 1;\n}\nfn ok(x: &mut u8) {\n    for _ in 0..2 {\n        bump(x);\n    }\n    *x += 1;\n}\nfn each(v: &[i32], f: &mut dyn FnMut(&i32)) {\n    for x in v {\n        f(x);\n    }\n}\nfn twice<'a>(v: &'a [i32], f: &mut dyn FnMut(&i32)) -> &'a i32 {\n    each(v, f);\n    each(v, f);\n    &v[0]\n}\nfn main() {\n    let mut b = 2;\n    ok(&mut b);\n    let mut n = 0;\n    twice(&[1], &mut |_| n += 1);\n}\n"),
        vec![]
    );
}

/// `ref` bindings of a value not in memory: `let ref y = a;` borrows a (E0502 below), `let ref x = 0;` binds a
/// temporary, and `let ref mut y = x;` writes x itself
#[test]
fn ref_bindings_of_values() {
    let d = check("fn bar(_x: &mut i32) {}\nfn foo(a: &mut i32) {\n    let ref y = a;\n    bar(a);\n    let v = **y;\n    let _ = v;\n}\nfn main() {\n    let mut n = 1;\n    foo(&mut n);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    let d = check("fn main() {\n    let ref my_ref @ _ = 0;\n    *my_ref = 0;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("behind a `&` reference"), "{d:?}");
    let d = check("fn main() {\n    let var = 10i32;\n    let ref string: String = var;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("mismatched types"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut x = 5;\n    let ref mut y = x;\n    *y += 1;\n    let ref z = 7;\n    match x {\n        ref mut w => *w += 1,\n    }\n    assert_eq!(x + *z, 14);\n}\n"), vec![]);
}

/// Code rustc accepts that the review of #39 found rejected: one lifetime in two inputs of a method with no
/// receiver, a getter through `&mut &'long S` borrowing for 'long, a lint in an allow list after another, a lifetime
/// named in a string literal, a receiver of an impl for a reference, an impl's type parameter named like a struct
#[test]
fn accepted_review_39() {
    assert_eq!(check("struct S;\nimpl S {\n    fn pick<'a>(x: &'a u8, _y: &'a u8) -> &u8 {\n        x\n    }\n}\nfn main() {\n    let a = 1;\n    let b = 2;\n    println!(\"{}\", S::pick(&a, &b));\n}\n"), vec![]);
    assert_eq!(check("struct S {\n    v: u8,\n}\nimpl S {\n    fn get(&self) -> &u8 {\n        &self.v\n    }\n}\nfn f<'short, 'long>(x: &'short mut &'long S) -> &'long u8 {\n    x.get()\n}\nfn main() {\n    let s = S { v: 1 };\n    let mut r = &s;\n    println!(\"{}\", f(&mut r));\n}\n"), vec![]);
    assert_eq!(check("#![deny(unused_lifetimes)]\n#[allow(dead_code, unused_lifetimes)]\nfn f<'a>() {}\nfn main() {\n    f();\n}\n"), vec![]);
    assert_eq!(check("#![deny(single_use_lifetimes)]\nfn f<'a>() {\n    let _ = \"'a\";\n}\nfn main() {\n    f();\n}\n"), vec![]);
    assert_eq!(check("struct View<'a>(&'a u8);\ntrait Read {\n    fn rd(self) -> u8;\n}\nimpl<'a> Read for &'a View<'static> {\n    fn rd(self: &'a View<'static>) -> u8 {\n        *self.0\n    }\n}\nstatic X: u8 = 1;\nfn main() {\n    let v = View(&X);\n    println!(\"{}\", (&v).rd());\n}\n"), vec![]);
    assert_eq!(check("struct View<'a>(&'a u8);\nstruct Holder<T>(T);\ntrait Tr {\n    type Out;\n}\nimpl<View> Tr for Holder<View> {\n    type Out = View;\n}\nfn main() {\n    let _h: Holder<u8> = Holder(1);\n}\n"), vec![]);
    assert_eq!(check("fn pick<'a>(x: &'a u8, _y: &'a u8) -> &u8 {\n    x\n}\nfn main() {\n    let a = 1;\n    println!(\"{}\", pick(&a, &a));\n}\n"), vec![]);
    // (a `//` in a string is no comment: the lifetime's use after it is seen)
    assert_eq!(check("#![deny(unused_lifetimes)]\nfn f<'a>() {\n    let _ = \"https://example\";\n    let _: Option<&'a u8> = None;\n}\nfn main() {\n    f();\n}\n"), vec![]);
    // (still E0106: two lifetimes, and none)
    let d = check("struct S;\nimpl S {\n    fn pick<'a, 'b>(x: &'a u8, _y: &'b u8) -> &u8 {\n        x\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].1.contains("E0106"), "{d:?}");
}

/// zustc check checks a generic fn nothing calls, with a placeholder type for each type parameter: its borrow and
/// region errors are reported; what a placeholder cannot do (a bound's method, a coercion to `dyn`) leaves the fn
/// unchecked, nothing reported
#[test]
fn uncalled_generic_fns() {
    let d = check("struct W<'a, T: 'a> {\n    func: fn(&'a mut T),\n}\nimpl<'a, T: 'a> W<'a, T> {\n    fn in_loop(self, arg: &'a mut T) {\n        loop {\n            (self.func)(arg)\n        }\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("more than once"), "{d:?}");
    let d = check("fn baz<'a, 'b, T>(x: &mut Vec<&'a T>, y: &T) {\n    x.push(y);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (an error of the borrow check's kind lowering returns is reported in a placeholder instance too)
    let d = check("use std::collections::HashMap;\nfn put<T>(m: &HashMap<u8, u8>, _t: T) {\n    m[&1] = 2;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0594"), "{d:?}");
    // (a generic fn's call of a concrete impl's method whose trait declares 'static too is followed)
    let d = check("struct S;\ntrait Tr {\n    fn take(x: &'static u8);\n}\nimpl Tr for S {\n    fn take(_: &'static u8) {}\n}\nfn f<T>(x: &u8) {\n    S::take(x);\n}\nfn main() {\n    let n = 0u8;\n    f::<u8>(&n);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9, "{d:?}");
    // (accepted: a bound's method, a Copy bound, a recursive call through a closure, a trait's impl with 'static)
    assert_eq!(
        check("trait Tr {\n    fn get(&self) -> u8;\n}\nfn a<T: Tr>(x: &T) -> u8 {\n    x.get()\n}\nfn b<T: Copy>(x: T) -> (T, T) {\n    (x, x)\n}\nfn c<F: FnMut(u8)>(n: u8, mut f: F) {\n    if n > 0 {\n        c(n - 1, |x| f(x))\n    }\n}\nfn d<'a, 'b, T>(_: &'a &'b (), v: &'b T, _: &()) -> &'a T {\n    v\n}\nfn main() {}\n"),
        vec![]
    );
}

/// A placeholder's region is a type parameter's: universal, outliving what its `T: 'a` bounds name. One that must
/// outlive another region is "the parameter type `T` may not live long enough" (E0309; E0310 for 'static)
#[test]
fn type_parameter_regions() {
    let d = check("use std::cell::Cell;\nfn outlives<'a, T>(_x: Cell<&'a usize>, _y: T)\nwhere\n    T: 'a,\n{\n}\nfn region_static<'a, T>(cell: Cell<&'a usize>, t: T) {\n    outlives(cell, t)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("the parameter type `T` may not live long enough") && d[0].1.contains("E0309"), "{d:?}");
    assert_eq!(check("use std::cell::Cell;\nfn outlives<'a, T>(_x: Cell<&'a usize>, _y: T)\nwhere\n    T: 'a,\n{\n}\nfn bounded<'a, T: 'a>(cell: Cell<&'a usize>, t: T) {\n    outlives(cell, t)\n}\nfn main() {}\n"), vec![]);
}

/// What a bound's trait requires of its `Self` holds of a placeholder (`trait Tr: 'static`, `trait Q<'a>: 'a`, through
/// supertraits); a raw pointer to a placeholder cast to one to a trait object is an unsizing coercion (review of #42)
#[test]
fn placeholder_trait_outlives() {
    assert_eq!(check("trait Tr: 'static {}\nfn boxed<T: Tr>(v: T) -> Box<dyn Tr + 'static> {\n    Box::new(v)\n}\ntrait Q<'a>: 'a {}\nfn q<'a, T: Q<'a>>(v: T) -> Box<dyn Q<'a> + 'a> {\n    Box::new(v)\n}\ntrait Base: 'static {}\ntrait Sub: Base {}\nfn s<T: Sub>(v: T) -> Box<dyn Sub + 'static> {\n    Box::new(v)\n}\nfn main() {}\n"), vec![]);
    let d = check("trait Tr {}\nfn p<T: Tr>(v: *const T) -> *const (dyn Tr + 'static) {\n    v as *const (dyn Tr + 'static)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0310"), "{d:?}");
    assert_eq!(check("trait Tr {}\nfn p<T: Tr + 'static>(v: *const T) -> *const (dyn Tr + 'static) {\n    v as *const (dyn Tr + 'static)\n}\nfn main() {}\n"), vec![]);
}

/// A placeholder's region is the same wherever its type is: a type argument written (`f::<T>(x)`), an annotation
/// (`let _: &'static T`), not only a value's type. E0311 when the region it must outlive has no name
#[test]
fn placeholder_type_arguments() {
    let w = "fn with_restriction<'b, T: 'b>(x: &'b ()) -> &'b () {\n    x\n}\n";
    let d = check(&format!("fn no_restriction<T>(x: &()) -> &() {{\n    with_restriction::<T>(x)\n}}\n{w}fn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0311"), "{d:?}");
    let d = check("fn test<T>(_: &u8) {\n    let _: &'static T;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0310"), "{d:?}");
    assert_eq!(check(&format!("fn bounded<'b, T: 'b>(x: &'b ()) -> &'b () {{\n    with_restriction::<T>(x)\n}}\nfn local<T>(x: &()) {{\n    with_restriction::<T>(x);\n}}\n{w}fn main() {{}}\n")), vec![]);
}

/// A placeholder bounded by a trait: coerced to `dyn Tr + 'static` (E0310), cast to it; a fn whose body calls the
/// bound's methods is not checked (`dyn Tr + '_` in a parameter is an elided lifetime, not the default)
#[test]
fn placeholder_bounds() {
    let d = check("trait X {\n    fn foo(&self) {}\n}\nfn p1<T>(v: T) -> Box<dyn X + 'static>\nwhere\n    T: X,\n{\n    Box::new(v)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("E0310"), "{d:?}");
    let d = check("trait S {\n    fn get(&self) -> isize;\n}\nfn m<A: S>(v: A) -> Box<dyn S + 'static> {\n    Box::new(v) as Box<dyn S + 'static>\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0310"), "{d:?}");
    assert_eq!(
        check("trait X {\n    fn foo(&self) {}\n}\nfn p1<'a, T: X + 'a>(v: T) -> Box<dyn X + 'a> {\n    Box::new(v)\n}\ntrait G {\n    fn get(&self) -> usize;\n}\nstruct H<'a> {\n    c: &'a usize,\n}\nimpl<'a> G for H<'a> {\n    fn get(&self) -> usize {\n        *self.c\n    }\n}\nfn get_v(gc: Box<dyn G + '_>) -> usize {\n    gc.get()\n}\nfn main() {\n    let c = 22;\n    let h = H { c: &c };\n    println!(\"{}\", get_v(Box::new(h) as Box<dyn G>));\n}\n"),
        vec![]
    );
}

/// The borrow check's mutability: a `ref` binding is not `mut` (E0596 for `&mut x` of it), an immutable static is not
/// assigned (E0594), a slice by range is a loan of the elements (E0596 behind `&`, and a conflict as `&x[i]` is)
#[test]
fn mutability_of_bindings_statics_slices() {
    let d = check("fn main() {\n    let op = Some(2);\n    match op {\n        Some(ref v) => {\n            let _a = &mut v;\n        }\n        None => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("not declared as mutable"), "{d:?}");
    // (two or more such borrows: one error, at the declaration, as rustc reports them)
    let d = check("fn main() {\n    let v = Vec::new();\n    v.push(0);\n    v.push(1);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("not declared as mutable"), "{d:?}");
    let d = check("fn main() {\n    let v: Vec<u8> = Vec::new();\n    v.push(0);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    let d = check("static FOO: isize = 5;\nfn main() {\n    FOO = 6;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("immutable static item `FOO`"), "{d:?}");
    let d = check("fn main() {\n    let x: &[isize] = &[1, 2, 3];\n    let _ = &mut x[0..2];\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("behind a `&` reference"), "{d:?}");
    let d = check("fn main() {\n    let mut v = vec![1, 2, 3];\n    let a = &mut v[0..2];\n    let b = &v[1..];\n    a[0] = 1;\n    println!(\"{:?}\", b);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    assert_eq!(
        check("static mut N: i32 = 0;\nstatic K: i32 = 1;\nfn main() {\n    let op = Some(2);\n    if let Some(ref mut v) = Some(op) {\n        *v = None;\n    }\n    unsafe {\n        N = K;\n    }\n    let mut v = vec![1, 2, 3];\n    let a = &mut v[0..2];\n    a[0] = 1;\n    let b = &v[1..];\n    println!(\"{:?}\", b);\n}\n"),
        vec![]
    );
}

/// A closure that mutates what it captures is `FnMut`: a call of it by name borrows it mutably (E0596 when the binding
/// is not `mut`); one that holds a `&mut` of a capture is not `Copy` (E0382 when moved twice). One that holds a value
/// that is not `Copy` may be `FnOnce`, called by value
#[test]
fn fnmut_closures() {
    let d = check("fn main() {\n    let mut my_var = false;\n    let callback = || {\n        my_var = true;\n    };\n    callback();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("not declared as mutable"), "{d:?}");
    let d = check("fn main() {\n    let mut a = 5;\n    let hello = || {\n        a += 1;\n    };\n    let _b = hello;\n    let _c = hello;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("use of moved value: `hello`"), "{d:?}");
    assert_eq!(
        check("fn main() {\n    let mut a = 5;\n    let mut inc = || {\n        a += 1;\n    };\n    inc();\n    inc();\n    let b = 1;\n    let read = || b + 1;\n    let r1 = read;\n    let r2 = read;\n    let mut foo = Some(Box::new(8));\n    let f = move || {\n        if let Some(x) = foo {\n            foo = Some(x);\n        }\n        println!(\"{:?}\", foo.unwrap());\n    };\n    f();\n    println!(\"{} {}\", r1(), r2());\n}\n"),
        vec![]
    );
}

/// An array matched by value: each element is a place of its own (`let [_, _, x] = a;` moves a[2], not the others)
#[test]
fn array_pattern_moves() {
    let arr = "fn array() -> [(String, String); 3] {\n    Default::default()\n}\n";
    let d = check(&format!("{arr}fn f() {{\n    let a = array();\n    let [_, _, _x] = a;\n    let [.., _y] = a;\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("use of moved value: `a[2]`"), "{d:?}");
    let d = check(&format!("{arr}fn f() {{\n    let a = array();\n    let [_x, _, _] = a;\n    let [_y @ .., _, _] = a;\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
    assert_eq!(check(&format!("{arr}fn f() {{\n    let a = array();\n    let [_x, _, _] = a;\n    let [.., _y] = a;\n    let [_, (_, _z), _] = a;\n}}\nfn main() {{}}\n")), vec![]);
}

/// `for x in v` of a Vec / an array by value takes it (E0382 after); `&mut x;` in a closure is a `&mut` capture (FnMut);
/// a closure whose body moves a capture out is FnOnce, and a call of it by name takes it (E0382 when called again)
#[test]
fn for_moves_and_fnonce() {
    let d = check("fn main() {\n    let v = vec![String::new()];\n    for l in v {\n        let _ = l;\n    }\n    let _w = v;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("use of moved value: `v`"), "{d:?}");
    let d = check("fn main() {\n    let mut my_var = false;\n    let callback = || {\n        &mut my_var;\n    };\n    callback();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("not declared as mutable"), "{d:?}");
    let d = check("fn main() {\n    let counter: Vec<i32> = Vec::new();\n    let tick = || std::mem::drop(counter);\n    tick();\n    tick();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("use of moved value: `tick`"), "{d:?}");
    assert_eq!(
        check("fn main() {\n    let mut w = vec![1];\n    for x in w.iter() {\n        let _ = x;\n    }\n    w.push(1);\n    for x in &w {\n        let _ = x;\n    }\n    w.push(2);\n    let a = [1, 2];\n    for x in a {\n        let _ = x;\n    }\n    let _b = a;\n    let s = String::from(\"x\");\n    let show = move || println!(\"{}\", s);\n    show();\n    show();\n}\n"),
        vec![]
    );
}

/// A closure passed where a bound wants `Fn` may not mutate what it captures: E0594 for an assignment, E0596 for a
/// `&mut` or a `&mut self` method (in a closure inside it too)
#[test]
fn fn_bound_closures() {
    let d = check("pub fn bar<F: Fn()>(_f: F) {}\npub fn foo() {\n    let mut x = 0;\n    bar(move || x = 1);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("captured variable in a `Fn` closure"), "{d:?}");
    let d = check("fn call_it<F>(f: F) where F: Fn() {\n    f();\n}\nstruct A;\nimpl A {\n    fn gen_mut(&mut self) {}\n}\nfn main() {\n    let mut x = A;\n    call_it(|| {\n        call_it(|| x.gen_mut());\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("cannot borrow `x` as mutable"), "{d:?}");
    assert_eq!(check("pub fn bar<F: FnMut()>(mut f: F) {\n    f();\n}\npub fn baz<F: Fn() -> i32>(f: F) -> i32 {\n    f()\n}\nfn main() {\n    let mut x = 0;\n    bar(|| x += 1);\n    let y = 2;\n    baz(|| y + 1);\n}\n"), vec![]);
}

/// Review of #43: an index reads an array pattern's moved element; a move closure that only mutates a capture that is
/// not `Copy` is `FnMut`; a qualified immutable static; a placeholder of another type parameter keeps its bound's
/// lifetimes; a named closure passed where `Fn` is wanted (E0525); `for x in v.iter().copied()` does not take v
#[test]
fn review_of_43() {
    let d = check("fn main() {\n    let a = [String::new(), String::new(), String::new()];\n    let [_, _, _s] = a;\n    let _t = &a[2];\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    let d = check("fn main() {\n    let mut s = String::new();\n    let append = move || s.push_str(\"x\");\n    append();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("not declared as mutable"), "{d:?}");
    let d = check("mod m {\n    pub static N: i32 = 0;\n}\nfn main() {\n    m::N = 1;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("immutable static item `m::N`"), "{d:?}");
    let d = check("trait Get<'a> {\n    fn get(&self) -> &'a u8;\n    fn bad<'b, G: Get<'b>>(&self, g: G) -> &'a u8 {\n        g.get()\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`'b` must outlive `'a`"), "{d:?}");
    let d = check("fn wants_fn<F: Fn()>(_f: F) {}\nfn main() {\n    let mut x = 0;\n    let c = || x += 1;\n    wants_fn(c);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0525"), "{d:?}");
    assert_eq!(
        check("fn wants_mut<F: FnMut()>(mut f: F) {\n    f();\n}\nfn main() {\n    let v = vec![1, 2];\n    for x in v.iter().copied() {\n        let _ = x;\n    }\n    let _n = v.len();\n    let mut x = 0;\n    let c = || x += 1;\n    wants_mut(c);\n    let mut foo = Some(Box::new(8));\n    let f = move || {\n        if let Some(b) = foo {\n            foo = Some(b);\n        }\n        println!(\"{:?}\", foo.unwrap());\n    };\n    f();\n}\n"),
        vec![]
    );
}

/// Review of #43 (2): an `FnMut` closure called through a `&` (E0596) or a `&mut` (accepted); `a[1] = x` does not
/// reinitialize a[0] moved by a pattern; `for x in v.iter()` borrows v for the loop
#[test]
fn review_of_43_2() {
    let d = check("fn main() {\n    let mut x = 0;\n    let c = || x += 1;\n    let r = &c;\n    r();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("behind a `&` reference"), "{d:?}");
    let d = check("fn main() {\n    let mut a = [String::new(), String::new()];\n    let [_x, _y] = a;\n    a[1] = String::new();\n    let _z = &a[0];\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("moved"), "{d:?}");
    let d = check("fn main() {\n    let mut v = vec![1];\n    for x in v.iter() {\n        v.push(*x);\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("also borrowed as immutable"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut x = 0;\n    let mut c = || x += 1;\n    let r = &mut c;\n    r();\n    r();\n    let mut v = vec![1];\n    for x in v.iter_mut() {\n        *x += 1;\n    }\n    v.push(2);\n}\n"), vec![]);
}

/// Review of #43 (3): an `FnMut` closure called through `&&mut` is behind a `&` (E0596), through `&mut &mut` it is not;
/// a long `rest @ ..` moves its elements as one place (a[1..19]), which a[0] is not
#[test]
fn review_of_43_3() {
    let d = check("fn main() {\n    let mut x = 0;\n    let mut c = || x += 1;\n    let m = &mut c;\n    let r = &m;\n    r();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("behind a `&` reference"), "{d:?}");
    let d = check("fn main() {\n    let a: [String; 20] = Default::default();\n    let [_f, _rest @ ..] = a;\n    let _g = &a[5];\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("moved"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut x = 0;\n    let mut c = || x += 1;\n    let mut m = &mut c;\n    let r = &mut m;\n    r();\n    let a: [String; 20] = Default::default();\n    let [_f, _rest @ .., _l] = a;\n}\n"), vec![]);
}

/// A builtin method's result (`v.iter()` of `&[T]`): a placeholder's region in it is its own, not the receiver's
/// (`v.iter().count()` in a generic fn nothing calls was "`'_` must outlive `T#`")
#[test]
fn builtin_results_of_placeholders() {
    assert_eq!(
        check("fn d<T>(v: &[T]) -> usize {\n    v.iter().filter(|_| true).count()\n}\nfn e<T>(v: &[T]) -> Option<&T> {\n    v.iter().next()\n}\nfn f<T>(v: &[T]) -> usize {\n    v.iter().map(|_| 1).count()\n}\nfn main() {}\n"),
        vec![]
    );
}

/// A constant condition is not folded for the borrow check (`false || { i = 5; true }` may leave i uninitialized,
/// E0381); a chain of one operator is one control flow, so `true && { z = 3; true } && z == 3` reads z only after it is
/// set
#[test]
fn constant_conditions_and_chains() {
    let d = check("fn main() {\n    let i: isize;\n    println!(\"{}\", false || { i = 5; true });\n    println!(\"{}\", i);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("isn't initialized"), "{d:?}");
    assert_eq!(check("fn main() {\n    let z;\n    if true && { z = 3; true } && z == 3 {}\n    let y;\n    if false || { y = 3; false } || y == 3 {}\n}\n"), vec![]);
}

/// A receiver a call made, borrowed by a `&self` method whose result borrows it, in a `let`'s initializer: a temporary
/// freed at the end of the statement (E0716 when the result is used after). Not when the result does not borrow it
#[test]
fn receiver_temporaries() {
    let a = "struct A {\n    v: Vec<u8>,\n}\nimpl A {\n    fn get(&self) -> &A {\n        self\n    }\n    fn len(&self) -> usize {\n        self.v.len()\n    }\n    fn name(&self) -> &'static str {\n        \"a\"\n    }\n}\nfn mk() -> A {\n    A { v: vec![1] }\n}\n";
    let d = check(&format!("{a}fn main() {{\n    let x = mk().get();\n    println!(\"{{}}\", x.len());\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 19 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check(&format!("{a}fn main() {{\n    let n = mk().len();\n    let s = mk().name();\n    let k = mk().get().len();\n    println!(\"{{}} {{}} {{}}\", n, s, k);\n}}\n")), vec![]);
}

/// A type alias written without its lifetimes in a signature (`b: A` with `type A<'a> = &'a isize`): its regions are
/// elided, a fresh one each, as `&isize`'s
#[test]
fn alias_with_elided_lifetimes() {
    let d = check("type A<'a> = &'a isize;\nstruct C<'a> {\n    f: A<'a>,\n}\nimpl<'a> C<'a> {\n    fn set_bad(&mut self, b: A) {\n        self.f = b;\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("type A<'a> = &'a isize;\nstruct C<'a> {\n    f: A<'a>,\n}\nimpl<'a> C<'a> {\n    fn set_ok(&mut self, b: A<'a>) {\n        self.f = b;\n    }\n    fn get(&self) -> A {\n        self.f\n    }\n}\nfn main() {}\n"), vec![]);
}

/// A method of the prelude's types whose result holds references holds what its receiver holds: returning
/// `it.next()` or `raw.iter().map(..).collect()` of a local's iterator is E0515, where the chain starts
#[test]
fn prelude_results_hold_receivers() {
    let d = check("fn d<'a>() -> Option<&'a String> {\n    let raw: Vec<String> = Vec::new();\n    let mut it = raw.iter();\n    it.next()\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("cannot return a reference to a local variable"), "{d:?}");
    let d = check("fn r<'a>() -> Vec<&'a str> {\n    let raw: Vec<String> = vec![String::new()];\n    raw\n        .iter()\n        .map(|l| l.trim())\n        .collect()\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("fn ok(s: &str) -> Option<&str> {\n    let parts: Vec<&str> = s.split(',').collect();\n    parts.first().copied()\n}\nfn n() -> usize {\n    let raw: Vec<String> = Vec::new();\n    raw.iter().count()\n}\nfn main() {}\n"), vec![]);
}

/// E0195 for the methods of an impl of a type that is not a struct (`impl<'a> Foo<'a> for &'a isize`): the method's
/// early-bound lifetimes are the trait's
#[test]
fn e0195_for_impls_of_references() {
    let d = check("pub trait Foo<'a> {\n    fn no_bound<'b>(self, b: &'b u8);\n}\nimpl<'a> Foo<'a> for &'a isize {\n    fn no_bound<'b: 'a>(self, b: &'b u8) {}\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].1.contains("E0195"), "{d:?}");
    assert_eq!(check("pub trait Foo<'a> {\n    fn no_bound<'b>(self, b: &'b u8);\n    fn has_bound<'b: 'a>(self, b: &'b u8);\n}\nimpl<'a> Foo<'a> for &'a isize {\n    fn no_bound<'b>(self, b: &'b u8) {}\n    fn has_bound<'b: 'a>(self, b: &'b u8) {}\n}\nfn main() {}\n"), vec![]);
}

/// A capture held by value (a `move` closure's) of a local not declared `mut`: assigning it is E0594, at the
/// assignment; assigning through a `&mut` it holds (`t.0.0 = x`) or reading it is not
#[test]
fn move_closure_assigns_immutable_capture() {
    let d = check("fn main() {\n    let x = 0;\n    (move || {\n        x = 1;\n    })()\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0594"), "{d:?}");
    assert_eq!(check("struct S(String);\nstruct T<'a>(&'a mut S);\nfn main() {\n    let mut s = S(String::new());\n    let t = T(&mut s);\n    let mut c = move || {\n        t.0.0 = String::from(\"new\");\n    };\n    c();\n    let y = 1;\n    let g = move || y + 1;\n    g();\n    let mut z = 0;\n    let mut h = move || z += 1;\n    h();\n}\n"), vec![]);
}

#[test]
fn indexed_writes_through_captured_mutable_slices() {
    errors_at(r#"async fn write(buf: &mut [u8]) {
    buf[0] = 1;
}
fn move_write(buf: &mut [u8]) {
    (move || { buf[0] += 1; })();
}
fn move_write_owned() {
    let buf = [0u8];
    (move || { buf[0] = 2; })();
}
fn move_write_boxed() {
    let buf = Box::new([0u8]);
    (move || { (*buf)[0] = 3; })();
}
fn move_write_nested_boxed() {
    let buf = Box::new([[0u8]]);
    (move || { buf[0][0] = 4; })();
}
fn main() {}
"#, &[(9, "E0594"), (13, "E0594"), (17, "E0594")], "indexed assignments in closures and async functions");
}

/// A type parameter bounded by `Fn` / `FnMut` / `FnOnce` in a generic fn nothing calls: its calls are checked against
/// the bound (`FnMut` borrows it mutably: E0596 when not `mut`; `FnOnce` takes it: E0382 when called twice; `Fn`
/// reads it: E0502 under a `&mut` of it)
#[test]
fn placeholder_fn_calls() {
    let d = check("fn b<F: FnMut(isize, isize) -> isize>(f: F) {\n    f(1, 2);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("not declared as mutable"), "{d:?}");
    let d = check("fn c<F: FnOnce(isize, isize) -> isize>(f: F) {\n    f(1, 2);\n    f(1, 2);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("use of moved value: `f`"), "{d:?}");
    let d = check("fn a<F: Fn(isize, isize) -> isize>(mut f: F) {\n    let g = &mut f;\n    f(1, 2);\n    use_mut(g);\n}\nfn use_mut<T>(_: &mut T) {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("fn a<F: Fn(isize, isize) -> isize>(f: F) -> isize {\n    f(1, 2) + f(3, 4)\n}\nfn b<F: FnMut(isize) -> isize>(mut f: F) -> isize {\n    f(1) + f(2)\n}\nfn c<F: FnOnce() -> String>(f: F) -> String {\n    f()\n}\nfn d<T, F: Fn(&T) -> bool>(v: &[T], f: F) -> usize {\n    v.iter().filter(|x| f(x)).count()\n}\nfn main() {}\n"), vec![]);
}

/// `&*Box::new(1)` borrows what a temporary owns: stored in a map that outlives the statement, E0716; a `let` extends
/// it (`let r = &*Box::new(1);`)
#[test]
fn borrow_of_a_temporarys_contents() {
    let d = check("use std::collections::HashMap;\nfn main() {\n    let mut m: HashMap<usize, &usize> = HashMap::new();\n    m.insert(42, &*Box::new(1));\n    println!(\"{:?}\", m.len());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check("fn main() {\n    let r: &usize = &*Box::new(1);\n    println!(\"{}\", r);\n}\n"), vec![]);
}

/// Review follow-ups of part 7: what rustc accepts (an alias that fixes `'static`, `map` with a closure that does not
/// use its item, a shadowed capture, a receiver a call returns as a reference, a method named `__ref_m` itself) and
/// what it rejects (E0195 for lifetimes early-bound in one and late-bound in the other, E0276 for a stricter bound,
/// `FnMut` through `&F`)
#[test]
fn part7_review_follow_ups() {
    assert_eq!(check("type Static = &'static u8;\nfn keep(x: Static) -> &'static u8 {\n    x\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("fn ok() -> Vec<&'static str> {\n    let raw = vec![String::new()];\n    raw.iter().map(|_| \"ok\").collect()\n}\nfn main() {}\n"), vec![]);
    let d = check("fn bad() -> Vec<&'static str> {\n    let raw = vec![String::new()];\n    raw.iter().map(|s| s.as_str()).collect()\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("fn main() {\n    let x = 0;\n    let mut c = move || {\n        let mut x = x;\n        x += 1;\n        println!(\"{x}\");\n    };\n    c();\n}\n"), vec![]);
    assert_eq!(check("struct A {\n    s: String,\n}\nimpl A {\n    fn get(&self) -> &String {\n        &self.s\n    }\n}\nfn id(a: &A) -> &A {\n    a\n}\nfn main() {\n    let a = A { s: String::new() };\n    let x = id(&a).get();\n    println!(\"{}\", x.len());\n}\n"), vec![]);
    assert_eq!(check("trait Tr {\n    fn foo<'a: 'b, 'b>(x: &'a u8, y: &'b u8);\n    fn __ref_foo();\n}\nimpl Tr for i32 {\n    fn foo<'a: 'b, 'b>(x: &'a u8, y: &'b u8) {}\n    fn __ref_foo() {}\n}\nfn main() {}\n"), vec![]);
    // (the impl's bounds less strict than the trait's: accepted)
    assert_eq!(check("trait Tr {\n    fn f<'a: 'b, 'b: 'a>(x: &'a u8, y: &'b u8);\n}\nimpl Tr for i32 {\n    fn f<'a: 'b, 'b>(x: &'a u8, y: &'b u8) {}\n}\nfn main() {}\n"), vec![]);
    let d = check("trait Tr {\n    fn f<'a, 'b: 'static>(x: &'a u8, y: &'b u8);\n}\nimpl Tr for i32 {\n    fn f<'a: 'static, 'b>(x: &'a u8, y: &'b u8) {}\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0195"), "{d:?}");
    let d = check("trait Tr {\n    fn f<'a: 'b, 'b>(x: &'a u8, y: &'b u8);\n}\nimpl Tr for i32 {\n    fn f<'a, 'b: 'a>(x: &'a u8, y: &'b u8) {}\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0276"), "{d:?}");
    let d = check("fn bad<F: FnMut()>(f: &F) {\n    f();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("behind a `&` reference"), "{d:?}");
}

/// What is stored through a `&mut` a local holds (`*q = &y` with `q = &mut p`) is held by what it points to: p used
/// after y is gone is E0597. Not when p is not used after, nor through a `&mut` of a local that outlives y
#[test]
fn store_through_mut_ref() {
    let d = check("fn deref(_: &i32) {}\nfn main() {\n    let x = 44;\n    let mut p = &x;\n    {\n        let y = 22;\n        let q = &mut p;\n        *q = &y;\n    }\n    deref(p);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("fn deref(_: &i32) {}\nfn main() {\n    let x = 44;\n    let mut p = &x;\n    {\n        let y = 22;\n        let q = &mut p;\n        *q = &y;\n        deref(p);\n    }\n    let z = 1;\n    p = &z;\n    deref(p);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let y = 22;\n    let x = 44;\n    let mut p = &x;\n    let q = &mut p;\n    *q = &y;\n    println!(\"{}\", p);\n}\n"), vec![]);
}

/// A `&mut` local passed for a type parameter not known yet (`fn g<T>(x: T)`) is moved, not reborrowed (E0382 when
/// used after); one passed where the parameter is a `&mut` is reborrowed
#[test]
fn mut_ref_moved_into_type_parameter() {
    let d = check("struct X(u32);\nimpl X {\n    fn f(&mut self) {\n        generic(self);\n        self.0 += 1;\n    }\n}\nfn generic<T>(_x: T) {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("moved"), "{d:?}");
    assert_eq!(check("struct X(u32);\nimpl X {\n    fn f(&mut self) {\n        by_ref(self);\n        self.0 += 1;\n    }\n}\nfn by_ref(_x: &mut X) {}\nfn main() {}\n"), vec![]);
}

/// Two fields of a union are the same memory: `&mut u.s.a` and `&u.z.c` conflict (E0502); fields of the same field
/// do not
#[test]
fn union_fields_overlap() {
    let src = |second: &str| format!("#[derive(Clone, Copy)]\nstruct S {{\n    a: u8,\n    b: u8,\n}}\n#[derive(Clone, Copy)]\nstruct Z {{\n    c: u8,\n    d: u8,\n}}\nunion U {{\n    s: S,\n    z: Z,\n}}\nfn main() {{\n    unsafe {{\n        let mut u = U {{ s: S {{ a: 1, b: 2 }} }};\n        let m = &mut u.s.a;\n        let n = &{second};\n        println!(\"{{}} {{}}\", m, n);\n    }}\n}}\n");
    let d = check(&src("u.z.c"));
    assert!(d.len() == 1 && d[0].0 == 19, "{d:?}");
    assert_eq!(check(&src("u.s.b")), vec![]);
}

/// Review follow-ups of part 8: a write to one union field while another is borrowed is reported (it panicked); a store
/// through a field's `&mut` is not followed into the local's other loans; E0509 for a projected scrutinee and nested
/// patterns; a `&mut` field moved into a type parameter; a static moved out by a module path (E0507)
#[test]
fn part8_review_follow_ups() {
    // (a write to `u.b.x` while `u.a` is borrowed: the same memory)
    let d = check("#[derive(Clone, Copy)]\nstruct P { x: u32, y: u32 }\nunion U { a: u32, b: P }\nfn main() {\n    let mut u = U { a: 1 };\n    let r = unsafe { &u.a };\n    unsafe { u.b.x = 2; }\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("borrowed"), "{d:?}");
    // (a union's field written: the union is, its field moved out before too)
    assert_eq!(check("struct A;\nstruct B;\nunion U {\n    a: std::mem::ManuallyDrop<A>,\n    b: std::mem::ManuallyDrop<B>,\n}\nfn main() {\n    unsafe {\n        let mut u = U { a: std::mem::ManuallyDrop::new(A) };\n        let _a = u.a;\n        u.b = std::mem::ManuallyDrop::new(B);\n        let _a = u.a;\n    }\n}\n"), vec![]);
    // (`*q.0 = &y` with q = (&mut p, &mut z): z is not changed)
    assert_eq!(check("fn sink(_: &u32) {}\nfn main() {\n    let x = 0;\n    let mut p = &x;\n    let mut z = &x;\n    {\n        let y = 1;\n        let q = (&mut p, &mut z);\n        *q.0 = &y;\n        sink(p);\n    }\n    sink(z);\n}\n"), vec![]);
    let drop_d = "struct D { f: Option<String> }\nimpl Drop for D { fn drop(&mut self) {} }\n";
    // (`match d.f { Some(x) => .. }`: x is moved out of d)
    let d = check(&format!("{drop_d}fn main() {{\n    let d = D {{ f: Some(String::new()) }};\n    match d.f {{ Some(x) => drop(x), None => {{}} }}\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0509"), "{d:?}");
    assert_eq!(check(&format!("{drop_d}fn main() {{\n    let d = D {{ f: Some(String::new()) }};\n    match d.f {{ Some(ref x) => println!(\"{{}}\", x), None => {{}} }}\n}}\n")), vec![]);
    // (`let D { f: Some(x) } = d`: deeper than d's own field)
    let d = check(&format!("{drop_d}fn main() {{\n    let d = D {{ f: Some(String::new()) }};\n    let D {{ f: Some(x) }} = d else {{ return }};\n    drop(x);\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0509"), "{d:?}");
    // (a `&mut` field passed for a type parameter is moved)
    let d = check("fn consume<T>(_: T) {}\nfn main() {\n    let mut a = 1;\n    let s = (&mut a,);\n    consume(s.0);\n    *s.0 = 2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("moved"), "{d:?}");
    // (a static by its module's path)
    let d = check("mod m {\n    pub static BAR: String = String::new();\n}\nfn take(_: String) {}\nfn main() {\n    take(m::BAR);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0507"), "{d:?}");
    assert_eq!(check("mod m {\n    pub static BAR: String = String::new();\n}\nfn main() {\n    println!(\"{}\", m::BAR.len());\n}\n"), vec![]);
    // (`*q = &mut y` with q = &mut p, p = &mut *z: p changes, not z, which q holds a loan of through p)
    assert_eq!(check("fn main() {\n    let mut z0 = 0;\n    let z = &mut z0;\n    let mut w = 5;\n    let mut p = &mut w;\n    p = &mut *z;\n    {\n        let mut y = 1;\n        let q = &mut p;\n        *q = &mut y;\n        **q += 1;\n    }\n    *z += 1;\n}\n"), vec![]);
    // (nor what z points to when z is a parameter: `*q = &mut y` does not store y behind it)
    assert_eq!(check("fn f(z: &mut i32) {\n    let mut p = &mut *z;\n    {\n        let mut y = 1;\n        let q = &mut p;\n        *q = &mut y;\n        **q += 1;\n    }\n    *z += 1;\n}\nfn main() {}\n"), vec![]);
    let d = check("fn g(z: &mut &i32) {\n    let y = 1;\n    let q = &mut *z;\n    *q = &y;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    // (a reborrow `q = &mut *p` points to what p points to: `*q = &y` stores into r)
    let d = check("fn sink(_: &i32) {}\nfn main() {\n    let x = 1;\n    let mut r = &x;\n    {\n        let y = 2;\n        let p = &mut r;\n        let q = &mut *p;\n        *q = &y;\n    }\n    sink(r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9, "{d:?}");
    // (but `*q = &mut &y`: the `&mut` is invariant, so z's region is y's)
    let d = check("fn sink(_: &u32) {}\nfn main() {\n    let z0 = 0;\n    let mut z = &z0;\n    let mut p = &mut z;\n    {\n        let y = 1;\n        let q = &mut p;\n        *q = &mut &y;\n    }\n    sink(z);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9, "{d:?}");
    // (E0509 after a `..`, of an array's element, of a field through a box, of a `&mut` field into a type parameter)
    let d = check("struct D(i32, String);\nimpl Drop for D {\n    fn drop(&mut self) {}\n}\nfn main() {\n    let d = D(1, String::new());\n    let D(.., s) = d;\n    drop(s);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0509"), "{d:?}");
    let d = check("struct D {\n    f: [String; 1],\n}\nimpl Drop for D {\n    fn drop(&mut self) {}\n}\nfn main() {\n    let d = D { f: [String::new()] };\n    let D { f: [s] } = d;\n    drop(s);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("E0509"), "{d:?}");
    let d = check("struct D {\n    f: String,\n}\nimpl Drop for D {\n    fn drop(&mut self) {}\n}\nfn main() {\n    let b = Box::new(D { f: String::new() });\n    let s = b.f;\n    drop(s);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("E0509"), "{d:?}");
    let d = check("struct D<'a> {\n    r: &'a mut i32,\n}\nimpl<'a> Drop for D<'a> {\n    fn drop(&mut self) {}\n}\nfn consume<T>(_: T) {}\nfn main() {\n    let mut x = 1;\n    let d = D { r: &mut x };\n    consume(d.r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("E0509"), "{d:?}");
    // (a `ref` binding and a `Copy` part are fine)
    assert_eq!(check("struct D(i32, String);\nimpl Drop for D {\n    fn drop(&mut self) {}\n}\nfn main() {\n    let d = D(1, String::new());\n    let D(n, ref s) = d;\n    let D(.., ref t) = d;\n    println!(\"{} {} {}\", n, s, t);\n}\n"), vec![]);
}

/// E0582: a lifetime a `for<'a>` binder declares that only the bound's result or an associated type's binding names
#[test]
fn e0582_unconstrained_binder() {
    let d = check("fn bar<F>(_t: F)\nwhere\n    F: for<'a> Fn() -> Option<&'a i32>,\n{\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0582"), "{d:?}");
    let d = check("fn baz<F>(_t: F)\nwhere\n    F: for<'a> Iterator<Item = &'a i32>,\n{\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0582"), "{d:?}");
    assert_eq!(check("fn ok<F, T, U>(_t: F)\nwhere\n    F: for<'a> Fn(&'a u8) -> &'a u8,\n    for<'a> &'a T: IntoIterator<Item = &'a U>,\n{\n}\nfn main() {}\n"), vec![]);
    // (a generic associated type's binding names the binder's lifetime in its own arguments: an input)
    assert_eq!(check("trait S {\n    type Item<'a> where Self: 'a;\n}\nfn f<T>() where T: for<'a> S<Item<'a> = &'a i32> {}\nfn main() {}\n"), vec![]);
}

/// A move out of a static (E0507); a constant is a new value at each use
#[test]
fn move_out_of_static() {
    let d = check("struct Foo {\n    foo: String,\n}\nstatic BAR: Foo = Foo { foo: String::new() };\nfn test(_f: Foo) {}\nfn main() {\n    test(BAR);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0507"), "{d:?}");
    assert_eq!(check("struct Foo {\n    foo: u8,\n}\nconst BAR: Foo = Foo { foo: 1 };\nfn test(_f: Foo) {}\nfn main() {\n    test(BAR);\n    println!(\"{}\", BAR.foo);\n}\n"), vec![]);
}

/// A tuple / array / struct literal of a runtime value (`(v,)` of a local) is a temporary, not promoted to a static as
/// `&(1,)` is: borrowed past the statement it is E0716. A `let` extends it
#[test]
fn runtime_literal_temporaries() {
    // (a block, an `if`, a `match` in a literal: the value it ends with; constant ones are promoted)
    let first = "fn first(x: &(i32,)) -> &i32 {\n    &x.0\n}\n";
    assert_eq!(check(&format!("{first}fn main() {{\n    let r = first(&({{ 1 }},));\n    let k = first(&(if true {{ 1 }} else {{ 2 }},));\n    println!(\"{{}} {{}}\", r, k);\n}}\n")), vec![]);
    let d = check(&format!("{first}fn main() {{\n    let c = true;\n    let q = first(&(if c {{ 1 }} else {{ 2 }},));\n    println!(\"{{}}\", q);\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0716"), "{d:?}");
    // (a struct update reads its base)
    let d = check("struct S {\n    a: i32,\n    b: i32,\n}\nfn get(s: &S) -> &i32 {\n    &s.b\n}\nfn main() {\n    let s = S { a: 1, b: 2 };\n    let r = get(&S { a: 3, ..s });\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("E0716"), "{d:?}");
    let d = check("fn gimme(x: &(u32,)) -> &u32 {\n    &x.0\n}\nfn main() {\n    let v = 22;\n    let x = gimme(&(v,));\n    println!(\"{:?}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check("fn gimme(x: &(u32,)) -> &u32 {\n    &x.0\n}\nfn main() {\n    let v = 22;\n    let a = gimme(&(1,));\n    let r = &(v,);\n    let b = gimme(r);\n    println!(\"{} {} {}\", a, b, gimme(&(v,)));\n}\n"), vec![]);
}

/// A block passed as an argument passes what its tail borrows: its temporaries are the call's (E0716). `&{ .. }` is a
/// temporary. `let _ = z;` keeps z live (rustc's fake read)
#[test]
fn block_tail_temporaries() {
    let gimme = "fn gimme(x: &(u32,)) -> &u32 {\n    &x.0\n}\n";
    let d = check(&format!("{gimme}fn main() {{\n    let x = gimme({{ let v = 22; &(v,) }});\n    println!(\"{{:?}}\", x);\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0716"), "{d:?}");
    let d = check(&format!("{gimme}fn main() {{\n    let z = gimme(&{{ let v = 4; (v,) }});\n    let _ = z;\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0716"), "{d:?}");
    let d = check("fn mk() -> String {\n    String::from(\"a\")\n}\nfn main() {\n    let x: &str = { mk().as_str() };\n    println!(\"{}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0716"), "{d:?}");
    // (the `let` extends a block tail's borrow to its own block; a value used within the statement is fine)
    assert_eq!(check(&format!("fn mk() -> String {{\n    String::from(\"a\")\n}}\n{gimme}fn main() {{\n    let n = {{ mk().as_str() }}.len();\n    let s = {{ let v = 1; &(v,) }};\n    let q = *gimme({{ let v = 5; &(v,) }});\n    println!(\"{{}} {{:?}} {{}}\", n, s, q);\n}}\n")), vec![]);
    // (a fake read keeps x live: the write to y while it is borrowed conflicts)
    let d = check("fn main() {\n    let mut y = 1;\n    let r = &y;\n    y = 2;\n    let _ = r;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    // (but it is no use of a moved value)
    assert_eq!(check("fn main() {\n    let x = String::new();\n    drop(x);\n    let _ = x;\n}\n"), vec![]);
}

/// A trait's parameters are invariant: a callee's bound `G: Get<T>` met by the caller's `G: Get<&'max i32>` makes T's
/// region 'max
#[test]
fn trait_bound_regions_invariant() {
    let tr = "trait Get<T> {\n    fn get(&self) -> T;\n}\nfn impls_get<G: Get<T>, T>() {}\n";
    let d = check(&format!("{tr}fn f<'min, 'max: 'min, G: Get<&'max i32>>() {{\n    impls_get::<G, &'min i32>()\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check(&format!("{tr}fn f<'a, G: Get<&'a i32>>() {{\n    impls_get::<G, &'a i32>()\n}}\nfn g<'a, 'b, G: Get<&'a i32>>() where 'a: 'b, 'b: 'a {{\n    impls_get::<G, &'b i32>()\n}}\nfn main() {{}}\n")), vec![]);
}

/// E0510: a match guard must not assign or mutably borrow the place the match tests (or one it is part of, or what it
/// points to); a part of it is fine, as is a match that tests nothing
#[test]
fn match_guard_mutation() {
    let d = check("fn main() {\n    let mut n = 3;\n    match n {\n        0 => {}\n        _ if { n += 1; true } => {}\n        _ => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0510"), "{d:?}");
    let d = check("fn main() {\n    let mut x = &mut Some(&2);\n    match x {\n        &mut None => {}\n        &mut Some(&_) if { (|| { *x = None; })(); false } => {}\n        _ => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0510"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut s = (1, Some(2));\n    match s {\n        (_, Some(_)) if { s.0 = 5; true } => {}\n        _ => {}\n    }\n    let mut v = vec![1];\n    match v.len() {\n        0 if { v.push(2); true } => {}\n        _ => {}\n    }\n    println!(\"{:?} {:?}\", s, v);\n}\n"), vec![]);
}

/// E0713: a borrow through a `&mut` field of a value whose type implements `Drop`, returned: the value's drop may use
/// the field when the function returns
#[test]
fn borrow_in_use_when_destructor_runs() {
    let s = "struct Scribble<'a>(&'a mut u32);\nimpl<'a> Drop for Scribble<'a> {\n    fn drop(&mut self) {\n        *self.0 = 42;\n    }\n}\n";
    let d = check(&format!("{s}fn f<'a>(s: Scribble<'a>) -> &'a mut u32 {{\n    &mut *s.0\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("E0713"), "{d:?}");
    let d = check(&format!("{s}fn f<'a>(s: Box<Scribble<'a>>) -> &'a u32 {{\n    let r: &'a u32 = &*(*s).0;\n    &*r\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("E0713"), "{d:?}");
    // (not through a `&mut Scribble`, nor of a type without `Drop`, nor a borrow not returned)
    assert_eq!(check(&format!("{s}struct Plain<'a>(&'a mut u32);\nfn f<'a>(s: &'a mut Scribble) -> &'a mut u32 {{\n    &mut *s.0\n}}\nfn g<'a>(s: Plain<'a>) -> &'a mut u32 {{\n    &mut *s.0\n}}\nfn h(s: Scribble) -> u32 {{\n    let r = &mut *s.0;\n    *r\n}}\nfn main() {{}}\n")), vec![]);
}

/// E0507: a closure written where a bound wants `Fn` / `FnMut` is that, so moving out what it captures by value is an
/// error at the move; `FnOnce` takes it
#[test]
fn closure_moves_capture_out() {
    let d = check("fn take_mut(_f: impl FnMut()) {}\nfn main() {\n    let val = String::new();\n    take_mut(|| {\n        let _s: String = val;\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0507"), "{d:?}");
    let d = check("fn take_fn<F: Fn()>(_f: F) {}\nfn main() {\n    let v = String::new();\n    take_fn(move || {\n        drop(v);\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`Fn` closure"), "{d:?}");
    assert_eq!(check("fn take_once(_f: impl FnOnce()) {}\nfn take_mut(_f: impl FnMut()) {}\nfn main() {\n    let a = String::new();\n    take_once(|| {\n        let _x: String = a;\n    });\n    let c = 5;\n    take_mut(move || {\n        let _z = c;\n    });\n    let e = vec![1];\n    take_mut(move || drop(e.clone()));\n}\n"), vec![]);
}

/// `for n in v` with v: &mut Vec<T> moves v: `IntoIterator::into_iter` takes a type parameter, so no reborrow
#[test]
fn for_loop_moves_mut_ref() {
    let d = check("fn f(v: &mut Vec<i32>) {\n    for n in v {\n        *n += 1;\n    }\n    for n in v {\n        *n += 1;\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("moved"), "{d:?}");
    assert_eq!(check("fn f(v: &mut Vec<i32>) -> usize {\n    for n in v.iter_mut() {\n        *n += 1;\n    }\n    for n in &mut *v {\n        *n += 1;\n    }\n    v.len()\n}\nfn g(v: &Vec<i32>) {\n    for _ in v {}\n    for _ in v {}\n}\nfn main() {}\n"), vec![]);
}

/// E0507: a match guard sees the arm's bindings by shared reference, so a closure in it must not move one out
#[test]
fn guard_closure_moves_binding() {
    let d = check("fn main() {\n    match Some(&4) {\n        None => {}\n        ref mut foo if {\n            (|| { let mut bar = foo; bar.take() })();\n            false\n        } => {}\n        Some(s) => std::process::exit(*s),\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("in pattern guard (E0507)"), "{d:?}");
    assert_eq!(check("fn main() {\n    let v = Some(String::new());\n    match v {\n        Some(ref s) if (|| s.len() > 0)() => {}\n        Some(s) if s.len() > 1 => drop(s),\n        _ => {}\n    }\n}\n"), vec![]);
}

/// A call through a type parameter's `Fn` bound: the arguments flow into the regions the bound's parameters write, as
/// for a `dyn Fn`
#[test]
fn fn_bound_call_regions() {
    let d = check("fn f<'a>(g: impl FnOnce(&'static i32), x: &'a i32) {\n    g(x);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("fn f<'a>(g: impl FnOnce(fn(&'a i32)), x: fn(&'static i32)) {\n    g(x);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2, "{d:?}");
    assert_eq!(check("fn f<'a, 'b: 'a, G: FnOnce(&'a i32)>(g: G, x: &'b i32) {\n    g(x);\n}\nfn h<G: Fn(&i32)>(g: G) {\n    let v = 1;\n    g(&v);\n}\nfn main() {}\n"), vec![]);
}

/// A copy proves its type `Copy`: with `impl Copy for Foo<'static>`, what a copied Foo borrows is 'static
/// (nll/do-not-ignore-lifetime-bounds-in-copy.rs)
#[test]
fn static_copy_impl() {
    let pre = "#[derive(Clone)] struct Foo<'a>(&'a u32);\nimpl Copy for Foo<'static> {}\n";
    let d = check(&format!("{pre}fn main() {{\n    let s = 2;\n    let a = Foo(&s);\n    drop(a);\n    drop(a);\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`s` does not live long enough"), "{d:?}");
    let d = check(&format!("{pre}fn main() {{\n    let s = 2;\n    let a = (Foo(&s),);\n    drop(a.0);\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
    // (a 'static loan, a promoted constant, an impl for every lifetime, a tuple that also holds another reference)
    let ok = "#[derive(Clone)] struct Bar<'a>(&'a u32);\nimpl<'a> Copy for Bar<'a> {}\nstatic N: u32 = 3;\nfn main() {\n    let s = 2;\n    let a = Foo(&N);\n    drop(a);\n    drop(a);\n    let b = Bar(&s);\n    drop(b);\n    drop(b);\n    let c = Foo(&7);\n    let e = (c, &s);\n    let d = e;\n    drop(d);\n}\n";
    assert_eq!(check(&format!("{pre}{ok}")), vec![]);
}

/// A type alias written without its lifetimes that stands for a Box (`Box<B>` with `type B<'a> = Box<&'a isize>`):
/// each of its regions is elided (regions/regions-infer-paramd-indirect.rs)
#[test]
fn alias_of_box_elided() {
    let pre = "type A<'a> = &'a isize;\ntype B<'a> = Box<A<'a>>;\nstruct C<'a> { f: Box<B<'a>> }\n";
    let d = check(&format!("{pre}impl<'a> C<'a> {{\n    fn set_f_bad(&mut self, b: Box<B>) {{\n        self.f = b;\n    }}\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let ok = "impl<'a> C<'a> {\n    fn set_f_ok(&mut self, b: Box<B<'a>>) { self.f = b; }\n    fn get(&self) -> &B { &self.f }\n}\nfn g(b: Box<B>) -> isize { **b + 1 }\nfn main() {}\n";
    assert_eq!(check(&format!("{pre}{ok}")), vec![]);
}

/// An associated const of an impl for its type's 'static instance (`impl A<'static> { const IC }`): `A::<'a>::IC`
/// requires 'a to be 'static (nll/user-annotations/inherent-associated-constants.rs, nll/issue-58299.rs)
#[test]
fn static_self_const() {
    let pre = "struct A<'a>(&'a ());\nimpl A<'static> {\n    const IC: i32 = 10;\n}\n";
    let d = check(&format!("{pre}fn f<'a>(_x: &'a i32) -> i32 {{\n    A::<'a>::IC\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check(&format!("{pre}fn f<'a>(_x: &'a i32) -> i32 {{\n    A::<'static>::IC + A::IC\n}}\nfn main() {{}}\n")), vec![]);

}

/// From the review of part 9 (#51): guards protect the places the patterns test, and the deref prefixes of where
/// bindings come from; `S { .. }` tests nothing (E0510)
#[test]
fn part9_review_guards() {
    let d = check("fn main() {\n    let mut pair = (Some(0), 0);\n    match pair {\n        (None, _) => (),\n        (Some(_), _) if { pair.0 = None; false } => (),\n        (Some(_), _) => (),\n    }\n    let _ = pair;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`pair.0`"), "{d:?}");
    let d = check("fn main() {\n    let mut ptr: &i32 = &1;\n    let x = match *ptr {\n        value if { ptr = &2; true } => value,\n        _ => 0,\n    };\n    let _ = (x, ptr);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0510"), "{d:?}");
    let d = check("struct S { n: u32, m: u32 }\nfn main() {\n    let mut s = S { n: 0, m: 0 };\n    match s {\n        S { n: 0, .. } if { s.m = 1; false } => (),\n        S { n: 1, .. } if { s.n = 3; false } => (),\n        _ => (),\n    }\n    let _ = s.n;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`s.n`"), "{d:?}");
    assert_eq!(check("struct S { n: u32 }\nfn main() {\n    let mut s = S { n: 0 };\n    match s {\n        S { .. } if { s = S { n: 1 }; false } => (),\n        _ => (),\n    }\n    let mut pair = (Some(0), 0);\n    match pair {\n        (None, _) => (),\n        (Some(_), _) if { pair.1 = 5; false } => (),\n        (Some(_), _) => (),\n    }\n    let _ = (s.n, pair);\n}\n"), vec![]);
}

/// From the review of part 9 (#51): E0713 through a `Drop` value in a field, not past a shared deref; E0507 for a
/// nested `move` closure, not for a name the closure binds again; a receiver reached through `Deref` is borrowed
/// while the arguments are evaluated; a callee's `'static` in a trait bound
#[test]
fn part9_review_follow_ups() {
    let s = "struct Scribble<'a>(&'a mut u32);\nimpl<'a> Drop for Scribble<'a> {\n    fn drop(&mut self) {\n        *self.0 = 42;\n    }\n}\n";
    let d = check(&format!("{s}struct Wrapper<'a>(Scribble<'a>);\nfn f<'a>(w: Wrapper<'a>) -> &'a mut u32 {{\n    &mut *(w.0).0\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("E0713"), "{d:?}");
    assert_eq!(check("struct S<'a> { data: &'a mut &'static u32 }\nimpl<'a> Drop for S<'a> {\n    fn drop(&mut self) {}\n}\nfn f<'a>(s: S<'a>) -> &'static u32 {\n    &**s.data\n}\nfn main() {}\n"), vec![]);
    let d = check("fn take_mut(_: impl FnMut()) {}\nfn main() {\n    let v = String::new();\n    take_mut(|| {\n        let _inner = move || drop(v);\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0507"), "{d:?}");
    assert_eq!(check("fn take_fn(_: impl Fn()) {}\nfn main() {\n    let val = String::new();\n    take_fn(move || {\n        let _len = val.len();\n        let val = String::new();\n        drop(val);\n    });\n}\n"), vec![]);
    // (a move of the capture before a `let` binds its name again is still one; the names an arm, a loop, an `if let`,
    // a nested closure's parameter or a block's `let` bind are not the capture there)
    let d = check("fn take_fn(_: impl Fn()) {}\nfn main() {\n    let val = String::new();\n    take_fn(move || {\n        drop(val);\n        let val = String::new();\n        drop(val);\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0507"), "{d:?}");
    let d = check("fn take_fn(_: impl Fn()) {}\nfn main() {\n    let val = String::new();\n    take_fn(move || {\n        if true {\n            let val = String::new();\n            drop(val);\n        }\n        drop(val);\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("E0507"), "{d:?}");
    assert_eq!(check("fn take_fn(_: impl Fn()) {}\nfn main() {\n    let val = String::new();\n    take_fn(move || match Some(String::new()) {\n        Some(val) => drop(val),\n        None => (),\n    });\n    let val = String::new();\n    take_fn(move || {\n        let f = |val: String| drop(val);\n        f(String::new());\n        let _ = val.len();\n    });\n    let val = String::new();\n    take_fn(move || {\n        if let Some(val) = Some(String::new()) {\n            drop(val)\n        }\n        let _ = val.len();\n    });\n    let val = String::new();\n    take_fn(move || {\n        for val in vec![String::new()] {\n            drop(val);\n        }\n        let _ = val.len();\n    });\n}\n"), vec![]);
    // (a `let` that destructures the capture moves only the parts bound by value that are not Copy)
    assert_eq!(check("struct P {\n    n: u32,\n    s: String,\n}\nfn take_fn(_: impl Fn()) {}\nfn main() {\n    let pair = (1, String::new());\n    take_fn(move || {\n        let (n, _) = pair;\n        let _ = n;\n    });\n    let p = P { n: 1, s: String::new() };\n    take_fn(move || {\n        let P { n, .. } = p;\n        let _ = n;\n    });\n}\n"), vec![]);
    let d = check("fn take_fn(_: impl Fn()) {}\nfn main() {\n    let pair = (1, String::new());\n    take_fn(move || {\n        let (_, s) = pair;\n        drop(s);\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0507"), "{d:?}");
    // (so a named closure that copies out of it and mutates another capture is FnMut only, not maybe FnOnce)
    let d = check("fn take_fn<F: Fn()>(_: F) {}\nfn main() {\n    let pair = (1, String::new());\n    let mut x = 0;\n    let c = move || {\n        let (n, _) = pair;\n        x += n;\n    };\n    take_fn(c);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0525") && d[0].1.contains("only implements `FnMut`"), "{d:?}");
    // (a closure that holds a capture by value holds all of the variable: of one that needs dropping, using a part
    // that is not `Copy` moves all of it, so a part used after is a use of a moved value. Only `Copy` parts used: the
    // variable stays (the closure's copy is emptied of the rest). A variable that needs no dropping: the parts)
    let d = check("fn main() {\n    let q = (String::new(), String::new());\n    let d = move || {\n        let (ref a, _) = q;\n        let _ = a.len();\n    };\n    drop(q.1);\n    d();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("use of moved value"), "{d:?}");
    assert_eq!(check("struct P {\n    n: u32,\n    s: String,\n}\nstruct Q {\n    a: u32,\n    b: u32,\n}\nfn main() {\n    let p = P { n: 1, s: String::new() };\n    let c = move || p.n;\n    drop(p.s);\n    let _ = c();\n    let q = Q { a: 1, b: 2 };\n    let d = move || q.a;\n    let _ = q.b;\n    let _ = d();\n}\n"), vec![]);
    // (a nested closure without `move` whose body moves the capture out takes it by value too; one that borrows it
    // does not)
    let d = check("fn take_mut(_: impl FnMut()) {}\nfn main() {\n    let v = String::new();\n    take_mut(|| {\n        let _inner = || drop(v);\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0507"), "{d:?}");
    assert_eq!(check("fn take_mut(_: impl FnMut()) {}\nfn main() {\n    let v = String::new();\n    take_mut(|| {\n        let inner = || v.len();\n        let _ = inner();\n    });\n}\n"), vec![]);
    let d = check("use std::ops::Deref;\nstruct T;\nimpl T {\n    fn read(&self, _: ()) {}\n}\nstruct W(T);\nimpl Deref for W {\n    type Target = T;\n    fn deref(&self) -> &T {\n        &self.0\n    }\n}\nfn main() {\n    let w = W(T);\n    w.read(drop(w));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 15 && d[0].1.contains("because it is borrowed"), "{d:?}");
    let tr = "trait Get<'a> {\n    fn get(&self) -> &'a i32;\n}\nfn need_static<G: Get<'static>>(_: &G) {}\n";
    let d = check(&format!("{tr}fn f<'a, G: Get<'a>>(g: &G) {{\n    need_static::<G>(g);\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check(&format!("{tr}fn f<G: Get<'static>>(g: &G) {{\n    need_static::<G>(g);\n}}\nfn main() {{}}\n")), vec![]);
    // (an fn in a fn body: E0503 at its own lines, the position the message names too)
    let d = check("fn main() {\n    fn helper() {\n        let mut x = 1;\n        let r = &mut x;\n        let y = x;\n        *r = 2;\n        let _ = y;\n    }\n    helper();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("because it was mutably borrowed (at 4:"), "{d:?}");
    let d = check("struct S {\n    f: u8,\n}\nfn main() {\n    fn helper() {\n        let mut s = S { f: 1 };\n        drop(s);\n        s.f = 2;\n    }\n    helper();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("assign to part of moved value") && d[0].1.contains("(moved at 7:"), "{d:?}");
}

/// `break` / `continue` take the locals of the scopes they leave out of scope (E0597), a `Drop` value's too (E0713,
/// also at a scope's end); `self` is mutable only as `mut self` (E0596)
#[test]
fn scope_exits_and_self() {
    let d = check("fn main() {\n    let r;\n    loop {\n        let x = 1;\n        r = &x;\n        break;\n    }\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let mut r = &0;\n    for i in 0..3 {\n        let x = i;\n        if i == 1 {\n            r = &x;\n            continue;\n        }\n    }\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    let s = "struct Scribble<'a>(&'a mut u32);\nimpl Drop for Scribble<'_> {\n    fn drop(&mut self) {\n        *self.0 = 42;\n    }\n}\n";
    let d = check(&format!("{s}fn main() {{\n    let mut x = 1;\n    let r;\n    {{\n        let s = Scribble(&mut x);\n        r = &mut *s.0;\n    }}\n    *r = 2;\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 12 && d[0].1.contains("E0713"), "{d:?}");
    let d = check("struct S;\nimpl S {\n    fn bar(&mut self) {}\n    fn imm(self) {\n        (&mut self).bar();\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`self` is not declared as mutable"), "{d:?}");
    // (a borrow that ends before the jump, a `Drop` value's borrow that ends in its scope, `mut self`)
    assert_eq!(check(&format!("{s}struct T(u8);\nimpl T {{\n    fn bar(&mut self) {{}}\n    fn a(mut self) -> u8 {{\n        self.bar();\n        self.0 = 1;\n        self.0\n    }}\n    fn b(&mut self) {{\n        self.bar();\n        let r = &mut *self;\n        r.bar();\n    }}\n}}\nfn main() {{\n    let mut v = vec![];\n    for i in 0..3 {{\n        let x = i;\n        let r = &x;\n        if *r == 1 {{\n            break;\n        }}\n        v.push(*r);\n    }}\n    let mut y = 1;\n    {{\n        let s = Scribble(&mut y);\n        let r = &mut *s.0;\n        *r = 3;\n    }}\n    println!(\"{{:?}}\", v);\n}}\n")), vec![]);
}

/// A closure that binds a part of a capture by `ref mut` borrows it mutably: it is `FnMut`, not `Copy`
/// (closures/2229_closure_analysis/diagnostics/closure-origin-*-diagnostics.rs)
#[test]
fn closure_ref_mut_pattern_capture() {
    let d = check("fn main() {\n    let mut p = (1, 2);\n    let c = || {\n        let (ref mut x, _) = p;\n        *x += 1;\n    };\n    let _b = c;\n    let _a = c;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("use of moved value: `c`"), "{d:?}");
    assert_eq!(check("fn main() {\n    let p = (1, 2);\n    let c = || {\n        let (ref x, _) = p;\n        let _ = *x;\n    };\n    let _b = c;\n    let _a = c;\n    let mut q = (1, 2);\n    let mut d = || {\n        let (ref mut x, _) = q;\n        *x += 1;\n    };\n    d();\n    d();\n}\n"), vec![]);
}

/// E0713 through an implicit reborrow: a `&mut` field of a `Drop` value passed where a `&mut` is expected
/// (`v.push(c.raw)` is `v.push(&mut *c.raw)`), the loan stored where it outlives the value, a local or a parameter. The
/// region check is turned on for it in a fn of one region. A reborrow that ends with the call is fine
#[test]
fn drop_field_implicit_reborrow() {
    let d = check("struct C<'a> {\n    raw: &'a mut i32,\n}\nimpl<'a> Drop for C<'a> {\n    fn drop(&mut self) {}\n}\nfn put<'a>(v: &mut Vec<&'a mut i32>, x: &'a mut i32) {\n    v.push(x)\n}\nfn f<'a>(v: &mut Vec<&'a mut i32>, x: &'a mut i32) {\n    let c = C { raw: x };\n    v.push(c.raw);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 12 && d[0].1.contains("E0713"), "{d:?}");
    let d = check("struct C<'a> {\n    raw: &'a mut i32,\n}\nimpl<'a> Drop for C<'a> {\n    fn drop(&mut self) {}\n}\nfn put<'a>(v: &mut Vec<&'a mut i32>, x: &'a mut i32) {\n    v.push(x)\n}\nfn f<'a>(v: &mut Vec<&'a mut i32>, c: C<'a>) {\n    put(v, c.raw);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("E0713"), "{d:?}");
    assert_eq!(check("struct C<'a> {\n    raw: &'a mut i32,\n}\nimpl<'a> Drop for C<'a> {\n    fn drop(&mut self) {}\n}\nfn put<'a>(v: &mut Vec<&'a mut i32>, x: &'a mut i32) {\n    v.push(x)\n}\nfn bump(x: &mut i32) {\n    *x += 1;\n}\nfn f(c: C) {\n    bump(c.raw);\n    bump(c.raw);\n}\nfn g<'a>(v: &mut Vec<C<'a>>, c: C<'a>) {\n    v.push(c)\n}\nfn main() {}\n"), vec![]);
}

/// After a guard that failed, the next arm tests the scrutinee again: what the guard moved out of it is used (E0382,
/// at the match; a binding of all of it, at the arm). A `&mut` captured by value by a `let` in the closure is moved;
/// passed as an argument it may be reborrowed (`drop::<&mut U>(x)` twice is fine)
#[test]
fn guard_moves_and_captured_mut_refs() {
    let d = check("fn main() {\n    let a = Some(String::new());\n    let b = match a {\n        Some(_) if {\n            drop(a);\n            false\n        } => None,\n        x => x,\n    };\n    drop(b);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("use of moved value: `a`"), "{d:?}");
    let d = check("fn main() {\n    let b = &mut true;\n    match b {\n        &mut false => {}\n        _ if {\n            (|| {\n                let bar = b;\n                *bar = false;\n            })();\n            false\n        } => {}\n        &mut true => {}\n        _ => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("use of moved value"), "{d:?}");
    assert_eq!(check("struct U;\nfn main() {\n    let mut u = U;\n    let x = &mut u;\n    let c1 = || drop::<&mut U>(x);\n    c1();\n    let c2 = || drop::<&mut U>(x);\n    c2();\n}\n"), vec![]);
}

/// A struct pattern follows its parts by name (`let S { x: ax, .. } = a;` moves a.x, E0505 while a is borrowed); a
/// pattern of a struct that is no enum does not read the struct itself, and a reference bound in an arm flows out of
/// the match (E0499 for the second `ref mut` of y.0, not for y.1)
#[test]
fn struct_pattern_parts() {
    let d = check("struct S {\n    x: Box<i32>,\n    y: Box<i32>,\n}\nfn g(_: &S) {}\nfn main() {\n    let a = S { x: Box::new(1), y: Box::new(2) };\n    let pb = &a;\n    let S { x: ax, .. } = a;\n    g(pb);\n    drop(ax);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("cannot move out of `a.x` because it is borrowed"), "{d:?}");
    let d = check("struct Y(usize, usize);\nfn main() {\n    let mut y = Y(1, 2);\n    let a = match y {\n        Y(ref mut a, _) => a,\n    };\n    let b = match y {\n        Y(_, ref mut b) => b,\n    };\n    let c = match y {\n        Y(ref mut c, _) => c,\n    };\n    *a += 1;\n    *b += 1;\n    *c += 1;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("more than once"), "{d:?}");
}

/// An assignment drops the old value: a `Drop` that may see what it borrows uses its loans there (E0506). A move out
/// of what an overloaded `Deref` gives (an `Rc`'s field) is E0507; a copy or a borrow of it is fine
#[test]
fn assignment_drop_and_deref_moves() {
    let d = check("struct W<'a>(&'a mut bool);\nimpl<'a> Drop for W<'a> {\n    fn drop(&mut self) {}\n}\nfn main() {\n    let mut base = true;\n    let mut w = W(&mut base);\n    for _ in 0..2 {\n        base = false;\n        w = W(&mut base);\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("cannot assign to `base` because it is borrowed"), "{d:?}");
    let d = check("use std::rc::Rc;\nstruct Bar {\n    field: Vec<i32>,\n    n: u32,\n}\nfn main() {\n    let x = Rc::new(Bar { field: vec![], n: 1 });\n    let n = x.n;\n    let l = x.field.len();\n    let f = x.field;\n    drop((n, l, f));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("cannot move out of an `Rc`"), "{d:?}");
}

/// The fn's tail is a match: what an arm returns (a binding, or a constructor of one: `Some(r)`) is returned while the
/// arm's bindings are in scope, so a `ref mut` binding through a `Drop` value's `&mut` field is E0713
#[test]
fn match_tail_returns_arm_binding() {
    let d = check("enum DropOption<T> {\n    Some(T),\n    None,\n}\nimpl<T> Drop for DropOption<T> {\n    fn drop(&mut self) {}\n}\nfn f(opt: DropOption<&mut i32>) -> Option<&mut i32> {\n    match opt {\n        DropOption::Some(&mut ref mut r) => Some(r),\n        DropOption::None => None,\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("E0713"), "{d:?}");
    assert_eq!(check("fn f(opt: Option<(&mut i32, String)>) -> Option<&mut i32> {\n    match opt {\n        Some((&mut ref mut r, _)) => Some(r),\n        None => None,\n    }\n}\nfn main() {}\n"), vec![]);
}

/// From the review of #51: a `let` that destructures an enum variant of a capture moves only the parts it binds by
/// value whose types are not `Copy`, by the variant's fields (`let E::V(n, _) = e;` with n an integer copies)
#[test]
fn variant_destructuring_moves_by_type() {
    assert_eq!(check("enum E {\n    V(i32, String),\n}\nenum F {\n    W { a: u8, s: String },\n}\nfn take_fn(_: impl Fn()) {}\nfn main() {\n    let e = E::V(1, String::new());\n    take_fn(move || {\n        let E::V(n, _) = e;\n        let _ = n;\n    });\n    let f = F::W { a: 1, s: String::new() };\n    take_fn(move || {\n        let F::W { a, .. } = f;\n        let _ = a;\n    });\n}\n"), vec![]);
    let d = check("enum E {\n    V(i32, String),\n}\nfn take_fn(_: impl Fn()) {}\nfn main() {\n    let e = E::V(1, String::new());\n    take_fn(move || {\n        let E::V(_, s) = e;\n        drop(s);\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("E0507"), "{d:?}");
}

/// The scrutinee of an `if let` or a `match` in a closure for an `Fn` bound comes with the patterns: one that binds a
/// part of a capture by value that is not `Copy` moves it (E0507, at the scrutinee); `ref` and `Copy` parts do not
#[test]
fn closure_match_scrutinee_moves() {
    let d = check("enum E {\n    V(i32, String),\n}\nfn take_fn(_: impl Fn()) {}\nfn main() {\n    let e = E::V(1, String::new());\n    take_fn(move || {\n        if let E::V(_, s) = e {\n            drop(s);\n        }\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("E0507"), "{d:?}");
    let d = check("fn take_fn(_: impl Fn()) {}\nfn main() {\n    let o = Some(String::new());\n    take_fn(move || match o {\n        Some(s) => drop(s),\n        None => {}\n    });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0507"), "{d:?}");
    assert_eq!(check("fn take_fn(_: impl Fn()) {}\nfn main() {\n    let o = Some(String::new());\n    take_fn(move || match o {\n        Some(ref s) => println!(\"{}\", s),\n        None => {}\n    });\n    let p = Some((1, String::new()));\n    take_fn(move || {\n        if let Some((n, _)) = p {\n            let _ = n;\n        }\n    });\n}\n"), vec![]);
}

/// From the review of #53: a `Copy` impl with a `'static` slot and others does not make every copy `'static`; a
/// parenthesized capture moved by a `let` is moved; a block's result that keeps a borrow through a dropped `Drop`
/// value's `&mut` field is E0713; a `ref mut` pattern in a closure borrows only the part it binds; a move through a
/// `&Rc` is E0507; a guard's `let` that binds an arm's name again is not the binding
#[test]
fn part10_review() {
    assert_eq!(check("#[derive(Clone)]\nstruct Foo<'a, 'b>(&'a u32, &'b u32);\nimpl<'b> Copy for Foo<'static, 'b> {}\nstatic S: u32 = 1;\nfn main() {\n    let local = 2;\n    let f = Foo(&S, &local);\n    let g = f;\n    let h = f;\n    println!(\"{} {}\", g.1, h.1);\n}\n"), vec![]);
    let d = check("fn main() {\n    let mut x = 1;\n    let b = &mut x;\n    let c = || { let bar = (b); *bar = 2; };\n    c();\n    *b = 3;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("moved"), "{d:?}");
    let d = check("struct Scribble<'a>(&'a mut u32);\nimpl<'a> Drop for Scribble<'a> { fn drop(&mut self) { *self.0 = 42; } }\nfn main() {\n    let mut x = 1;\n    let r = {\n        let s = Scribble(&mut x);\n        &mut *s.0\n    };\n    *r = 2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0713"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut p = (1u32, 2u32);\n    let r = &p.1;\n    let mut c = || {\n        let (ref mut x, _) = p;\n        *x += p.1;\n    };\n    c();\n    println!(\"{}\", r);\n}\n"), vec![]);
    let d = check("use std::rc::Rc;\nstruct S { value: String, n: u32 }\nfn main() {\n    let rc = Rc::new(S { value: String::new(), n: 1 });\n    let r = &rc;\n    let n = r.n;\n    let v = r.value;\n    drop((n, v));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot move out of an `Rc`"), "{d:?}");
    assert_eq!(check("fn main() {\n    match Some(String::from(\"arm\")) {\n        Some(foo) if {\n            let foo = String::from(\"local\");\n            (|| { let _owned = foo; true })()\n        } => (),\n        _ => (),\n    }\n}\n"), vec![]);
}

/// A block's tail's temporary a method is called on lives until the end of the enclosing statement, after the block's
/// locals: one whose `Drop` may see a local it borrows is E0597 (with `;`, it is dropped first). `a;` in a closure
/// moves a (a closure made in a loop is then E0382). A guard sees a `ref mut` binding as shared (E0596 / E0594)
#[test]
fn tail_temps_stmt_moves_guard_ref_mut() {
    let d = check("#[derive(Debug)]\nstruct D<T: std::fmt::Debug>(T);\nimpl<T: std::fmt::Debug> Drop for D<T> {\n    fn drop(&mut self) {}\n}\nimpl<T: std::fmt::Debug> D<T> {\n    fn end(&self) {}\n}\nfn f() {\n    let t = D(Box::new(1));\n    D(&t).end()\n}\nfn g() {\n    let t = D(Box::new(1));\n    D(&t).end();\n}\nfn main() {\n    f();\n    g();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("does not live long enough"), "{d:?}");
    let d = check("struct NotCopy;\nfn main() {\n    let mut a = NotCopy;\n    loop {\n        || {\n            &mut a;\n            a;\n        };\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("use of moved value: `a`"), "{d:?}");
    assert_eq!(check("fn main() {\n    let n = 5;\n    let s = String::new();\n    for _ in 0..2 {\n        let c = || {\n            n;\n            s.len();\n        };\n        c();\n    }\n}\n"), vec![]);
    let d = check("fn main() {\n    let mut x = Some(1);\n    match x {\n        Some(ref mut r) if {\n            let q = &mut *r;\n            *q == 1\n        } => {}\n        Some(ref mut r) if *r == 1 => {\n            *r = 3;\n        }\n        _ => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0596"), "{d:?}");
}

/// From the second review of #53: `impl Copy for Foo<&'static u32>` (a path written without lifetimes) needs a copy's
/// borrows `'static`; a `ref mut` pattern's part that is not followed is borrowed mutably; a `move` closure in a guard
/// that names an arm's binding moves it (E0507)
#[test]
fn part10_review_2() {
    let d = check("#[derive(Clone)]\nstruct Foo<T>(T);\nimpl Copy for Foo<&'static u32> {}\nfn main() {\n    let local = 2;\n    let f = Foo(&local);\n    let g = f;\n    let h = f;\n    drop((g, h));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("does not live long enough"), "{d:?}");
    let d = check("struct S { value: u32 }\nfn main() {\n    let mut p = (0u32, S { value: 1 });\n    let r = &p.1.value;\n    let mut c = || {\n        let (ref mut x, S { value: ref mut y }) = p;\n        *x += 1;\n        *y += 1;\n    };\n    c();\n    println!(\"{}\", r);\n}\n");
    // (the struct pattern's field is followed (part 32): `p.1.value`, as rustc 1.97 says in edition 2021)
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot borrow `p.1.value` as mutable"), "{d:?}");
    let d = check("fn main() {\n    match Some(String::from(\"arm\")) {\n        Some(foo) if { let c = move || { drop(foo.len()); false }; c() } => (),\n        _ => (),\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0507"), "{d:?}");
}

/// A `&mut` bound by value by a pattern is moved out (no reborrow): in a loop it is E0382 the second time. A receiver
/// written as a borrow (`(&mut x).with(..)`) stays borrowed while the arguments that name x are evaluated (E0499)
#[test]
fn pattern_mut_ref_moves_and_written_receivers() {
    let d = check("fn main() {\n    let mut x = 42_i32;\n    let opt = Some(&mut x);\n    for _ in 0..5 {\n        if let Some(_x) = opt {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("moved value"), "{d:?}");
    assert_eq!(check("struct Node { v: i32, next: Option<Box<Node>> }\nfn main() {\n    let mut x = 1;\n    let mut opt = Some(&mut x);\n    if let Some(r) = opt.as_mut() { **r += 1; }\n    if let Some(ref mut r) = opt { **r += 1; }\n    if let Some(r) = opt { *r += 1; }\n    let mut head = Node { v: 1, next: Some(Box::new(Node { v: 2, next: None })) };\n    let mut cur = &mut head;\n    while let Some(ref mut n) = cur.next { n.v += 1; break; }\n    let mut cur2 = Some(&mut head);\n    while let Some(n) = cur2 { n.v += 1; cur2 = match n.next { Some(ref mut b) => Some(&mut **b), None => None }; }\n    println!(\"{}\", x);\n}\n"), vec![]);
    let d = check("struct X(u32);\nimpl X {\n    pub fn with<F>(&self, blk: F) where F: FnOnce(&u32) { blk(&self.0) }\n    pub fn with_mut<F>(&mut self, blk: F) where F: FnOnce(&u32) { blk(&self.0) }\n}\nfn main() {\n    let mut x = X(1);\n    (&mut x).with(|v| { x = X(*v); });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("more than once"), "{d:?}");
    assert_eq!(check("struct X(u32);\nimpl X { fn get(&self, n: u32) -> u32 { self.0 + n } }\nfn main() {\n    let mut x = X(1);\n    let a = (&x).get(x.0);\n    let b = (&mut x).get(2);\n    let y = &x;\n    let c = (&x).get(y.0);\n    println!(\"{} {} {}\", a, b, c);\n}\n"), vec![]);
}

/// What a returned value borrows is followed through a cast and `Box::new` (`Box::new(B(&*v)) as Box<dyn X>`: E0515)
#[test]
fn returned_borrow_through_cast_and_box() {
    let d = check("trait X { }\nstruct B<'a>(&'a u32);\nimpl<'a> X for B<'a> {}\nfn f(v: Box<u32>) -> Box<dyn X + 'static> {\n    Box::new(B(&*v)) as Box<dyn X>\n}\nfn h(v: Box<u32>) -> Box<dyn X + 'static> {\n    Box::new(B(&*v))\n}\nfn main() {}\n");
    assert!(d.len() == 2 && d[0].0 == 5 && d[1].0 == 8 && d[0].1.contains("cannot return a reference"), "{d:?}");
}

/// `&mut *x` in a closure through a reference it captures is a unique borrow of `*x`: E0596 through a `&`, and two
/// such closures alive at once conflict; one after the other is fine
#[test]
fn closure_mut_through_captured_ref() {
    let d = check("fn set(x: &mut isize) {\n    *x = 4;\n}\nfn a(x: &isize) {\n    let mut c1 = || set(&mut *x);\n    c1();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("behind a `&` reference"), "{d:?}");
    let d = check("fn set(x: &mut isize) {\n    *x = 4;\n}\nfn b(x: &mut isize) {\n    let mut c1 = || set(&mut *x);\n    let mut c2 = || set(&mut *x);\n    c2();\n    c1();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("more than once"), "{d:?}");
    assert_eq!(check("fn set(x: &mut isize) {\n    *x = 4;\n}\nfn ok(x: &mut isize) {\n    let mut c1 = || set(&mut *x);\n    c1();\n    let mut c2 = || set(&mut *x);\n    c2();\n    *x += 1;\n}\nfn main() {}\n"), vec![]);
}

/// From the third review of #53: a reference pattern (`let &mut n = foo;`) matches the referent, so it does not move a
/// guard's `ref mut` binding; a part the capture analysis does not follow is borrowed mutably only if it binds by
/// `ref mut` (`S { value: ref y }` stays shared)
#[test]
fn part10_review_3() {
    assert_eq!(check("fn main() {\n    match Some(7u32) {\n        Some(ref mut foo) if (|| {\n            let &mut n = foo;\n            n == 7\n        })() => {}\n        _ => {}\n    }\n}\n"), vec![]);
    assert_eq!(check("struct S { value: u32 }\nfn main() {\n    let mut p = (0u32, S { value: 1 });\n    let r = &p.1.value;\n    let mut c = || {\n        let (ref mut x, S { value: ref y }) = p;\n        *x += *y;\n    };\n    c();\n    println!(\"{}\", r);\n}\n"), vec![]);
    let d = check("fn main() {\n    match Some(String::new()) {\n        Some(ref mut foo) if (|| { let bar = foo; bar.len() == 0 })() => {}\n        _ => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0507"), "{d:?}");
}

/// From the fourth review of #53: a `&mut` bound by value under a reference pattern (`let &mut bar = foo;` with foo a
/// `&mut &mut u32`) moves it out (E0507); a `Copy` referent (`let &mut n = foo;` with a `&mut u32`) does not
#[test]
fn part10_review_4() {
    let d = check("fn main() {\n    let mut x = 7u32;\n    match Some(&mut x) {\n        Some(ref mut foo) if (|| {\n            let &mut bar = foo;\n            *bar == 7\n        })() => {}\n        _ => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0507"), "{d:?}");
}

/// A capture held by reference is the place the environment points to: the closure's body borrows and assigns it as
/// its own (`let p = &this.x; &mut this.x;` in the body conflicts, borrowck/borrowck-closures-unique-imm.rs); what the
/// body may move or write through it is checked where the closure is made
#[test]
fn closure_body_by_ref_capture() {
    let d = check("struct Foo { x: isize }\nfn main() {\n    let mut this = &mut Foo { x: 1 };\n    let mut r = || {\n        let p = &this.x;\n        let q = &mut this.x;\n        *q += *p;\n    };\n    r();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot borrow `this.x` as mutable because it is also borrowed as immutable"), "{d:?}");
    assert_eq!(check("struct Foo { x: isize, y: isize }\nfn main() {\n    let mut this = Foo { x: 1, y: 2 };\n    let mut r = || {\n        let p = &this.x;\n        let q = &mut this.y;\n        *q += *p;\n    };\n    r();\n    println!(\"{}\", this.y);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let mut v = vec![1];\n    let mut r = || {\n        let p = &mut v;\n        p.push(2);\n        v.push(3);\n    };\n    r();\n    println!(\"{:?}\", v);\n}\n"), vec![]);
}

/// A constructor's path that writes lifetimes gives the value's type (nll/user-annotations/adt-*.rs): a tuple
/// variant's, a struct-like variant's, a unit variant's (`SomeOtherVariant::<Cell<&'static u32>>`, through an
/// invariant `Cell`), a tuple struct's and a struct literal's (which zustc did not accept with a turbofish). A pattern's
/// struct path with a turbofish is resolved (pattern_substs_on_*_struct.rs). A trait's const through a qualified path
/// (`<A<'a> as Tr>::IC`) requires what its impl's self type writes
#[test]
fn written_ctor_lifetimes() {
    let pre = "use std::cell::Cell;\nenum E<T> { V(T), W { t: T }, U }\nstruct P<T>(T);\nstruct S<T> { t: T }\nfn combine<T>(_: T, _: T) {}\n";
    let at = |body: &str| check(&format!("{pre}{body}\nfn main() {{}}\n"));
    for (body, line) in [
        ("fn a() {\n    let c = 66;\n    E::V::<&'static u32>(&c);\n}", 8),
        ("fn a<'a>(_d: &'a u32) {\n    let c = 66;\n    E::W::<&'a u32> { t: &c };\n}", 8),
        ("fn a() {\n    let c = 66;\n    combine(E::V(Cell::new(&c)), E::U::<Cell<&'static u32>>);\n}", 8),
        ("fn a() {\n    let c = 66;\n    P::<&'static u32>(&c);\n}", 8),
        ("fn a<'a>(_d: &'a u32) {\n    let c = 66;\n    S::<&'a u32> { t: &c };\n}", 8),
    ] {
        let d = at(body);
        assert!(d.len() == 1 && d[0].0 == line && d[0].1.contains("does not live long enough"), "{body}: {d:?}");
    }
    for body in [
        "fn a<'a>(c: &'a u32) {\n    E::V::<&'a u32>(c);\n    E::W::<&'a u32> { t: c };\n    combine(E::V(Cell::new(c)), E::U::<Cell<&'a u32>>);\n    P::<&'a u32>(c);\n    S::<&'a u32> { t: c };\n}",
        "fn a() {\n    let c = 66;\n    E::V::<&u32>(&c);\n    P::<&u32>(&c);\n    S::<&u32> { t: &c };\n    let f = P::<&u32>;\n    f(&c);\n}",
    ] {
        assert_eq!(at(body), vec![], "{body}");
    }
    let d = check("struct Foo<'a> { field: &'a u32 }\nfn main() {\n    let y = 22;\n    let foo = Foo { field: &y };\n    let Foo::<'static> { field: _z } = foo;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    let d = check("struct T<'a>(&'a u32);\nfn main() {\n    let z = 23;\n    let t = T(&z);\n    match t {\n        T::<'static>(_w) => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    let d = check("struct A<'a>(&'a ());\ntrait Tr { const IC: i32; }\nimpl Tr for A<'static> { const IC: i32 = 10; }\nfn f<'a>() -> i32 { <A<'a> as Tr>::IC }\nfn g() -> i32 { <A<'static> as Tr>::IC }\nfn main() { println!(\"{}\", f() + g()); }\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("'a` must outlive `'static"), "{d:?}");
}

/// The lifetimes a path call writes on its type are the impl's (nll/user-annotations/method-ufcs-inherent-*.rs):
/// `A::<'a>::new(&v, 22)` and `<A<'a>>::new(&v, 22)` with `impl<'a> A<'a> { fn new(x: &'a u32, ..) }` require v to
/// outlive 'a, in a fn of one region too; a call in the arguments does not take them
#[test]
fn path_call_self_lifetimes() {
    let pre = "struct A<'a> { x: &'a u32 }\nimpl<'a> A<'a> {\n    fn new<T>(x: &'a u32, _y: T) -> Self { Self { x } }\n    fn id(x: &u32) -> u32 { *x }\n}\n";
    let at = |body: &str| check(&format!("{pre}{body}\nfn main() {{}}\n"));
    for body in [
        "fn f<'a>() {\n    let v = 22;\n    let _x = A::<'a>::new(&v, 22);\n}",
        "fn f<'a>() {\n    let v = 22;\n    let _x = <A<'a>>::new(&v, 22);\n}",
        "fn f() {\n    let v = 22;\n    let _x = A::<'static>::new(&v, A::id(&3));\n}",
    ] {
        let d = at(body);
        assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("does not live long enough"), "{body}: {d:?}");
    }
    assert_eq!(at("fn f<'a>(c: &'a u32) -> A<'a> {\n    let v = 22;\n    let _n = A::<'a>::id(&v);\n    A::<'a>::new(c, A::<'a>::id(&v))\n}"), vec![]);
}

/// A trait object's method borrows the receiver by `&self` / `&mut self`, and a result that borrows from self holds
/// the loan (borrowck/borrowck-object-lifetime.rs, borrowck-borrow-mut-object-twice.rs). A blanket impl's method
/// (`impl<T> Fake for T`) is found for `()`, a reference to a number or `()`, and a reference to a `Box`: Self is the
/// referent, and the reference is the receiver
#[test]
fn dyn_receiver_loans_and_blanket_receivers() {
    let pre = "trait Fake { fn use_mut(&mut self) {} fn use_ref(&self) {} }\nimpl<T> Fake for T {}\ntrait Foo { fn borrowed(&self) -> &(); fn mut_borrowed(&mut self) -> &(); }\n";
    let at = |body: &str| check(&format!("{pre}{body}\nfn main() {{}}\n"));
    let d = at("fn f(x: &mut dyn Foo) {\n    let y = x.borrowed();\n    let _z = x.mut_borrowed();\n    y.use_ref();\n}");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot borrow `*x` as mutable"), "{d:?}");
    let d = at("fn f(mut x: Box<dyn Foo>) {\n    let y = x.borrowed();\n    let _z = &mut x;\n    y.use_ref();\n}");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    assert_eq!(at("fn f(x: &dyn Foo, b: Box<dyn Foo>) {\n    let y = x.borrowed();\n    let z = x.borrowed();\n    z.use_ref();\n    y.use_ref();\n    let w = b.borrowed();\n    let v = &b;\n    v.use_ref();\n    w.use_ref();\n}"), vec![]);
    let d = at("fn f() {\n    let mut void = ();\n    let first = &mut void;\n    let second = &mut void;\n    first.use_mut();\n    second.use_mut();\n}");
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
    assert_eq!(at("fn f() {\n    let mut n = 3u8;\n    let r = &mut n;\n    r.use_mut();\n    ().use_ref();\n    let u = &();\n    u.use_ref();\n}"), vec![]);
}

/// A struct whose field nests two of its lifetimes (`p: &'a mut &'b i32`) relates the borrows it is built from: in a
/// fn the gate leaves out (no region in its signature), the region check is on from its start
/// (nll/capture-ref-in-struct.rs). A blanket impl's method on `()` is `()`'s only when the impl's bounds hold of it
#[test]
fn nested_lifetime_struct_gate_and_blanket_bounds() {
    let src = "struct S<'a, 'b: 'a> {\n    p: &'a mut &'b i32,\n    y: &'b i32,\n}\nimpl<'a, 'b> S<'a, 'b> {\n    fn invoke(self) {\n        *self.p = self.y;\n    }\n}\nfn deref(_: &i32) {}\nfn test() {\n    let x = 44;\n    let mut p = &x;\n    {\n        let y = 22;\n        let s = S { p: &mut p, y: &y };\n        s.invoke();\n    }\n    deref(p);\n}\nfn main() {}\n";
    let d = check(src);
    assert!(d.len() == 1 && d[0].0 == 16 && d[0].1.contains("`y` does not live long enough"), "{d:?}");
    assert_eq!(check(&src.replace("let y = 22;", "let y = &x;").replace("y: &y", "y")), vec![]);
    let d = check("trait Tr { fn go(&self) -> u8 { 1 } }\ntrait Other {}\nimpl<T: ?Sized> Tr for T where T: Other {}\nfn main() {\n    let _x = ().go();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("no method `go`"), "{d:?}");
}

/// What a `Deref` with no `DerefMut` reaches (`Rc`, a `Ref` guard) is shared: writing it, borrowing it mutably, or
/// calling a `&mut self` method of it is E0594 / E0596 (borrowck/borrowck-borrow-overloaded-*.rs). A `MutexGuard`,
/// a `RefMut` and a `RefCell` through an `Rc` are written as before
#[test]
fn shared_deref_writes() {
    let pre = "use std::rc::Rc;\nstruct Point { x: isize, y: isize }\nimpl Point {\n    fn set(&mut self, x: isize) { self.x = x; }\n    fn get(&self) -> isize { self.x + self.y }\n}\n";
    for (body, msg) in [
        ("fn f(x: Rc<isize>) {\n    let _p = &mut *x;\n}", "cannot borrow data in an `Rc` as mutable"),
        ("fn f(x: &Rc<isize>) {\n    **x = 3;\n}", "cannot assign to data in an `Rc`"),
        ("fn f(x: Rc<Point>) {\n    let _p = &mut x.y;\n}", "cannot borrow data in an `Rc` as mutable"),
        ("fn f(mut x: Rc<Point>) {\n    x.y = 3;\n}", "cannot assign to data in an `Rc`"),
        ("fn f(x: Rc<Point>) {\n    x.set(1);\n}", "cannot borrow data in an `Rc` as mutable"),
        ("fn f(x: Rc<Vec<u8>>) {\n    x.push(1);\n}", "cannot borrow data in an `Rc` as mutable"),
    ] {
        let d = check(&format!("{pre}{body}\nfn main() {{}}\n"));
        assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains(msg), "{body}: {d:?}");
    }
    assert_eq!(check(&format!("{pre}fn f(x: Rc<Point>) -> isize {{\n    let a = &x.y;\n    *a + x.get() + (*x).x\n}}\nfn main() {{}}\n")), vec![]);
    assert_eq!(check("use std::cell::RefCell;\nuse std::rc::Rc;\nuse std::sync::Mutex;\nfn main() {\n    let m = Mutex::new(vec![1]);\n    let mut g = m.lock().unwrap();\n    g.push(2);\n    *g = vec![3];\n    drop(g);\n    let r = Rc::new(RefCell::new(String::new()));\n    r.borrow_mut().push('a');\n    let mut b = r.borrow_mut();\n    *b = String::from(\"c\");\n}\n"), vec![]);
}

/// A closure that passes a `&mut` it captures where a `&mut` is expected (`|| foo(x)`, `|| s.put(x)`) borrows `*x`
/// uniquely: it is `FnMut`, so calling it through a binding that is not `mut` is E0596
/// (closures/issue-81700-mut-borrow.rs). Where a `&` is expected, the reborrow is shared and the closure is `Fn`
#[test]
fn closure_unique_reborrow_is_fn_mut() {
    let pre = "fn foo(x: &mut u32) { *x += 1; }\nfn look(x: &u32) -> u32 { *x }\nstruct S;\nimpl S {\n    fn put(&self, x: &mut u32) { *x += 1; }\n    fn see(&self, x: &u32) -> u32 { *x }\n}\n";
    for body in ["fn f(x: &mut u32) {\n    let bar = || foo(x);\n    bar();\n}", "fn f(x: &mut u32, s: &S) {\n    let bar = || s.put(x);\n    bar();\n}", "fn f(x: &mut u32) {\n    let bar = || foo(&mut *x);\n    bar();\n}"] {
        let d = check(&format!("{pre}{body}\nfn main() {{}}\n"));
        assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("cannot borrow `bar` as mutable"), "{body}: {d:?}");
    }
    assert_eq!(check(&format!("{pre}fn f(x: &mut u32, s: &S) -> u32 {{\n    let bar = || look(x) + s.see(x);\n    let n = bar();\n    let mut baz = || foo(x);\n    baz();\n    baz();\n    n\n}}\nfn main() {{}}\n")), vec![]);
    // (the closure borrows `*x`: shared for `look(x)`, uniquely for `foo(x)`; E0500 / E0502 against it)
    for body in ["fn f(x: &mut u32) -> u32 {\n    let bar = || look(x);\n    let mut baz = || foo(x);\n    baz();\n    bar()\n}", "fn f(x: &mut u32) -> u32 {\n    let bar = || look(x);\n    let m = &mut *x;\n    *m += 1;\n    bar()\n}"] {
        let d = check(&format!("{pre}{body}\nfn main() {{}}\n"));
        assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("cannot borrow `*x` as mutable"), "{body}: {d:?}");
    }
}

/// From the review of #54: a pattern's turbofish gives the matched value's instance (`let P::<u16>(x, _) =
/// P(300, 1);` makes x a u16) and is checked against it (`S::<u16>(_)` on an `S<u8>`); a struct literal's written
/// arguments are checked against the expected instance, `_` aside; a union's `&mut` field is not `Copy`; the
/// enum's arguments written beside the variant's are E0109; a method call's turbofish and a turbofish on several
/// lines turn the region check on; a blanket impl's bounds hold transitively; a by-value `self` keeps a `&mut`
/// receiver; a guard's closure's parameters are its own; a struct is not taken for a closure by its id
#[test]
fn part11_review() {
    // (reported where the value is built, line 3; rustc reports it at the pattern)
    let d = check("struct S<T>(T);\nfn main() {\n    match S(1u8) {\n        S::<u16>(_) => {}\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("mismatched types"), "{d:?}");
    let d = check("struct S<T>(T);\nfn f(s: S<u8>) {\n    match s {\n        S::<u16>(_) => {}\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("mismatched types"), "{d:?}");
    assert_eq!(check("struct S<T>(T);\nfn main() {\n    match S(1u8) {\n        S::<u8>(_) => {}\n    }\n}\n"), vec![]);
    let d = check("struct S<A, B> { a: A, b: B }\nfn main() {\n    let s: S<u8, u8> = S::<u16, _> { a: 1, b: 2 };\n    let _ = (s.a, s.b);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("expected `S<u8, u8>`, found `S<u16, _>`"), "{d:?}");
    assert_eq!(check("struct S<A, B> { a: A, b: B }\nfn main() {\n    let s: S<u8, u8> = S::<u8, _> { a: 1, b: 2 };\n    let _ = (s.a, s.b);\n}\n"), vec![]);
    let d = check("union U<T: Copy> { a: T }\nfn main() {\n    let mut n = 1u8;\n    let _u = U { a: &mut n };\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`&mut u8: Copy`"), "{d:?}");
    let d = check("enum E<'a, T> { V(&'a u8, T) }\nfn main() {\n    let local = 1u8;\n    let _e = E::<'static>::V::<u8>(&local, 0u8);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0109"), "{d:?}");
    let d = check("struct Q;\nimpl Q {\n    fn take<T>(&self, _t: T) {}\n}\nfn f() {\n    let c = 1u32;\n    Q.take::<&'static u32>(&c);\n}\nfn main() { f() }\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("`c` does not live long enough"), "{d:?}");
    let d = check("use std::cell::Cell;\nenum E<T> { V(T), U }\nfn combine<T>(_: T, _: T) {}\nfn f() {\n    let c = 66;\n    combine(E::V(Cell::new(&c)), E::U::<\n        Cell<&'static u32>,\n    >);\n}\nfn main() { f() }\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`c` does not live long enough"), "{d:?}");
    let d = check("trait Marker {}\ntrait Other {}\nimpl<T: Marker> Other for T {}\ntrait Tr { fn go(&self) {} }\nimpl<T: Other> Tr for T {}\nfn main() {\n    ().go();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("no method `go`"), "{d:?}");
    assert_eq!(check("trait Id { fn id(self) -> Self where Self: Sized { self } }\nimpl<T> Id for T {}\nfn main() {\n    let mut n = 3u8;\n    let r = &mut n;\n    let r2: &mut u8 = r.id();\n    *r2 += 1;\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let mut y = 1;\n    match Some(5) {\n        Some(ref mut r) if (|r: &mut i32| { *r = 2; true })(&mut y) => { *r += 1; }\n        _ => {}\n    }\n}\n"), vec![]);
}

/// A generic fn whose instances all give a `Copy` type for a parameter its bounds do not make `Copy`
/// (`dup(1u32)` of `fn dup<T>(x: T) -> (T, T) { (x, x) }`) is checked with placeholders too: moving a T twice is
/// E0382, as rustc checks the generic body. One with a `T: Copy` bound is not
#[test]
fn generic_moves_behind_copy_instances() {
    let d = check("fn dup<T>(x: T) -> (T, T) {\n    (x, x)\n}\nfn main() {\n    let _ = dup(1u32);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("use of moved value: `x`"), "{d:?}");
    assert_eq!(check("fn dup<T: Copy>(x: T) -> (T, T) {\n    (x, x)\n}\nfn main() {\n    let _ = dup(1u32);\n}\n"), vec![]);
}

/// From the second review of #54: a blanket impl's bound holds by an impl for the type itself (`impl Other for ()`
/// beside `impl<T: Marker> Other for T`); a reference receiver of a blanket method is reborrowed, and a result that
/// borrows from self (`fn get(&mut self) -> &mut Self`, `fn id(self) -> Self`) holds the loan (E0506)
#[test]
fn part11_review_2() {
    assert_eq!(check("trait Marker {}\ntrait Other {}\nimpl<T: Marker> Other for T {}\nimpl Other for () {}\ntrait Tr { fn go(&self) {} }\nimpl<T: Other> Tr for T {}\nfn main() {\n    ().go();\n}\n"), vec![]);
    for (tr, call) in [("trait Fake { fn get(&mut self) -> &mut Self { self } }", "r.get()"), ("trait Fake { fn id(self) -> Self where Self: Sized { self } }", "r.id()")] {
        let src = format!("{tr}\nimpl<T> Fake for T {{}}\nfn main() {{\n    let mut n = 3u8;\n    let r = &mut n;\n    let r2: &mut u8 = {call};\n    *r = 5;\n    *r2 += 1;\n}}\n");
        let d = check(&src);
        assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot assign to `*r` because it is borrowed"), "{call}: {d:?}");
        assert_eq!(check(&src.replace("    *r = 5;\n    *r2 += 1;\n", "    *r2 += 1;\n    *r = 5;\n")), vec![], "{call}");
    }
}

/// From the third and fourth reviews of #54: a blanket method's by-value `self` gives its loan to a result that is
/// Self only (`fn pick<U>(self, v: U) -> U` does not hold `*r`); a `&mut` receiver's loan lasts while arguments that
/// name it are evaluated (`r.touch({ *r = 5; })`, E0506); a trait object's `&mut self` call is two-phase
/// (`x.set(x.get())` with `get` returning a `&u8` is E0502, with a `u8` it is not); the edition is in the check memo's
/// fingerprint (a session that changes it checks the bodies again). From the follow-ups of the second review: a chain
/// of blanket bounds longer than the depth followed holds only by an impl for the type itself (six traits deep from
/// `Marker`, `().go()` is E0599 without `impl Marker for ()`), and a pattern's turbofish with too many arguments is E0107
#[test]
fn part11_review_3() {
    let deep = "trait Marker {}\ntrait A {}\ntrait B {}\ntrait C {}\ntrait D {}\ntrait E {}\nimpl<T: Marker> A for T {}\nimpl<T: A> B for T {}\nimpl<T: B> C for T {}\nimpl<T: C> D for T {}\nimpl<T: D> E for T {}\ntrait Tr {\n    fn go(&self) {}\n}\nimpl<T: E> Tr for T {}\nfn main() {\n    ().go();\n}\n";
    let d = check(deep);
    assert!(d.len() == 1 && d[0].0 == 17 && d[0].1.contains("go"), "{d:?}");
    assert_eq!(check(&deep.replace("trait Marker {}\n", "trait Marker {}\nimpl Marker for () {}\n")), vec![]);
    let d = check("struct S<T>(T);\nfn f(s: S<u8>) -> u8 {\n    match s {\n        S::<u8, u16>(x) => x,\n    }\n}\nfn main() {\n    println!(\"{}\", f(S(1)));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0107"), "{d:?}");
    assert_eq!(check("trait P { fn pick<U>(self, value: U) -> U where Self: Sized { value } }\nimpl<T> P for T {}\nfn main() {\n    let mut n = 3u8;\n    let r = &mut n;\n    let k = 7u8;\n    let v = r.pick(&k);\n    *r = 5;\n    println!(\"{}\", v);\n}\n"), vec![]);
    let d = check("trait Tc { fn touch(&mut self, _u: ()) {} }\nimpl<T> Tc for T {}\nfn main() {\n    let mut n = 3u8;\n    let r = &mut n;\n    r.touch({ *r = 5; });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot assign to `*r` because it is borrowed"), "{d:?}");
    // (the same with a name a primitive has a method of: a `&mut self` method Program::prim_probe leaves to the
    // lookup (#360))
    let d = check("trait Tc { fn abs(&mut self, _u: ()) {} }\nimpl<T> Tc for T {}\nfn main() {\n    let mut n = 3u8;\n    let r = &mut n;\n    r.abs({ *r = 5; });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot assign to `*r` because it is borrowed"), "{d:?}");
    // (an argument that only reads it is the two-phase borrow's, whose reservation is shared)
    assert_eq!(check("trait Tc { fn abs(&mut self, x: u8) -> u8; }\nimpl Tc for u8 { fn abs(&mut self, x: u8) -> u8 { *self += x; *self } }\nfn main() {\n    let mut n = 3u8;\n    n.abs(n);\n    let r = &mut n;\n    r.abs(*r);\n}\n"), vec![]);
    let d = check("trait T {\n    fn get(&self) -> &u8;\n    fn set(&mut self, v: &u8);\n}\nfn f(x: &mut dyn T) {\n    x.set(x.get());\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot borrow `*x` as mutable because it is also borrowed as immutable"), "{d:?}");
    assert_eq!(check("trait T {\n    fn get(&self) -> u8;\n    fn set(&mut self, v: u8);\n}\nfn f(x: &mut dyn T) {\n    x.set(x.get());\n}\nfn main() {}\n"), vec![]);
    let src = "struct D<T>(T);\nimpl<T> Drop for D<T> {\n    fn drop(&mut self) {}\n}\nimpl<T> D<T> {\n    fn end(&self) {}\n}\nfn f() {\n    let t = D(Box::new(1));\n    D(&t).end()\n}\nfn main() {\n    f();\n}\n";
    // (a successful check under 2024 is not reused under 2021)
    let mut s = Session::new(Options { jobs: 1, edition: 2024, ..Options::default() });
    assert!(s.check(src).is_empty());
    s.opts.edition = 2021;
    assert_eq!(s.check(src).len(), 1);
    s.opts.edition = 2024;
    assert!(s.check(src).is_empty());
}

/// A destructuring `let` with a type annotation binds from a value of the annotation's type: the bindings have its
/// lifetimes (nll/issue-55401.rs: `let (ref y, _z): (&'a u32, u32) = (&22, 44); *y` as a `&'static u32`)
#[test]
fn let_pattern_annotation_lifetimes() {
    let d = check("fn f<'a>(_x: &'a u32) -> &'static u32 {\n    let (y, _z): (&'a u32, u32) = (&22, 44);\n    y\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("fn f<'a>(_x: &'a u32) -> &'static u32 {\n    let (ref y, _z): (&'a u32, u32) = (&22, 44);\n    *y\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    let d = check("fn m<'a, 'b>(p: (&'a u32, &'b u32)) -> &'a u32 {\n    let (_, b): (&u32, &'b u32) = p;\n    b\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("`'b` must outlive `'a`"), "{d:?}");
    assert_eq!(check("struct S<'a> {\n    x: &'a u32,\n}\nfn g<'a>(x: &'a u32) -> &'a u32 {\n    let (y, _): (&'a u32, u32) = (x, 1);\n    y\n}\nfn k<'a>(s: S<'a>) -> &'a u32 {\n    let S { x }: S<'_> = s;\n    x\n}\nfn m<'a, 'b>(p: (&'a u32, &'b u32)) -> &'a u32 {\n    let (a, _): (&'a u32, &u32) = p;\n    a\n}\nfn q<'a>(x: &'a mut u32) -> u32 {\n    let (ref mut y, z): (&'a mut u32, u32) = (x, 3);\n    **y += z;\n    **y\n}\nfn main() {\n    let mut w = 4;\n    println!(\"{} {} {} {}\", g(&1), k(S { x: &7 }), m((&1, &2)), q(&mut w));\n}\n"), vec![]);
}

/// A closure made where a trait object of a closure trait is expected is checked with that trait's signature, as with
/// a bound (borrowck/regions-escape-unboxed-closure.rs: `with_int(&mut |y| x = Some(y))` for a
/// `&mut dyn FnMut(&isize)` is E0521)
#[test]
fn closure_dyn_fn_signature() {
    let d = check("fn with_int(_f: &mut dyn FnMut(&isize)) {}\nfn main() {\n    let mut x: Option<&isize> = None;\n    with_int(&mut |y| x = Some(y));\n    let _ = x;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("borrowed data escapes outside of closure"), "{d:?}");
    let d = check("fn main() {\n    let mut x: Option<&isize> = None;\n    let f: &mut dyn FnMut(&isize) = &mut |y| x = Some(y);\n    f(&1);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("borrowed data escapes outside of closure"), "{d:?}");
    assert_eq!(check("fn g<'a>(out: &mut Vec<&'a u32>, a: &'a u32) {\n    let f: &mut dyn FnMut(&'a u32) = &mut |y| out.push(y);\n    f(a);\n}\nfn main() {\n    let mut count = 0;\n    {\n        let f: &mut dyn FnMut(&str) = &mut |s| count += s.len();\n        f(\"abc\");\n    }\n    let k: &dyn Fn(&u32) -> &u32 = &|x| x;\n    let first: &dyn Fn(&Vec<u32>) -> Option<&u32> = &|v| v.first();\n    let v = vec![4u32, 5];\n    let mut all = vec![];\n    g(&mut all, &v[0]);\n    println!(\"{} {} {:?} {}\", count, k(&7), first(&v), all.len());\n}\n"), vec![]);
}

/// An impl's method whose regions make it less general than its trait's declaration: the declaration's regions are
/// placeholders, the method's own lifetimes variables (lifetimes/lifetime-mismatch-between-trait-and-impl.rs,
/// trait-impl-mismatch-elided-lifetime-issue-65866.rs)
#[test]
fn impl_method_regions_against_the_trait() {
    let d = check("trait Foo {\n    fn foo<'a>(x: &i32, y: &'a i32) -> &'a i32;\n}\nimpl Foo for () {\n    fn foo<'a>(x: &'a i32, y: &'a i32) -> &'a i32 {\n        if x > y { x } else { y }\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`impl` item signature doesn't match `trait` item signature"), "{d:?}");
    let d = check("struct Foo;\nstruct Re<'a> {\n    _data: &'a u16,\n}\ntrait Bar {\n    fn bar(&self, r: &mut Re);\n}\nimpl Bar for Foo {\n    fn bar<'a, 'b>(&'a self, _r: &'b mut Re<'a>) {}\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 9, "{d:?}");
    assert_eq!(check("trait B {\n    fn g<'a>(&self, x: &'a u32) -> &'a u32;\n}\ntrait C {\n    fn h<'a>(x: &'a u32, y: &'a u32) -> &'a u32;\n}\ntrait A {\n    fn f(&self) -> &u32;\n}\nstruct S(u32);\nstruct L<'a>(&'a u32);\nimpl B for S {\n    fn g<'b>(&self, x: &'b u32) -> &'b u32 {\n        x\n    }\n}\nimpl C for S {\n    fn h<'a, 'b>(x: &'a u32, _y: &'b u32) -> &'a u32 {\n        x\n    }\n}\nimpl<'a> A for L<'a> {\n    fn f(&self) -> &u32 {\n        self.0\n    }\n}\nfn main() {\n    let n = 5;\n    println!(\"{} {} {}\", S(1).g(&n), S::h(&n, &n), L(&n).f());\n}\n"), vec![]);
}

/// A closure called holds what it borrows until the call, after its arguments (regions/
/// region-bound-on-closure-outlives-call.rs: `(|x| f(x))(call_rec(f))` is E0505; `c(take(v))` with c capturing v)
#[test]
fn closure_call_holds_its_captures_through_the_arguments() {
    let d = check("fn call_rec<F>(mut f: F) -> usize\nwhere\n    F: FnMut(usize) -> usize,\n{\n    (|x| f(x))(call_rec(f))\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot move out of `f` because it is borrowed"), "{d:?}");
    let d = check("fn take(v: Vec<u32>) -> usize {\n    v.len()\n}\nfn main() {\n    let v = vec![1];\n    let c = |x: usize| v.len() + x;\n    let _ = c(take(v));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot move out of `v` because it is borrowed"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut v = vec![1u32];\n    let mut c = |x| v.push(x);\n    c(1);\n    c(2);\n    let w = vec![5u32, 6];\n    let d = |x: usize| w.len() + x;\n    let a = d(w.len());\n    let s = String::from(\"hi\");\n    let e = move |k: usize| s.len() + k;\n    let t = e(e(1));\n    println!(\"{:?} {} {}\", v, a, t);\n}\n"), vec![]);
}

/// An `unsafe fn` of a blanket impl called on `()`, a number, a `&str` or a reference to one, and one of an impl for a
/// number, is E0133 outside `unsafe` (the receivers dispatched before the method call's own check; from the summary
/// review of #54)
#[test]
fn blanket_and_number_unsafe_methods() {
    let d = check("trait T {\n    unsafe fn f(&self) -> u32 {\n        1\n    }\n}\nimpl<X> T for X {}\nfn main() {\n    let r = &5u32;\n    let a = r.f();\n    println!(\"{}\", a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("E0133"), "{d:?}");
    let d = check("trait T {\n    unsafe fn f(&self) -> u32 {\n        1\n    }\n}\nimpl<X> T for X {}\nfn main() {\n    let a = ().f();\n    println!(\"{}\", a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("E0133"), "{d:?}");
    let d = check("trait P {\n    unsafe fn g(&self) -> u32;\n}\nimpl P for u8 {\n    unsafe fn g(&self) -> u32 {\n        2\n    }\n}\nfn main() {\n    let c = 3u8.g();\n    println!(\"{}\", c);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("E0133"), "{d:?}");
    assert_eq!(check("trait T {\n    unsafe fn f(&self) -> u32 {\n        1\n    }\n}\nimpl<X> T for X {}\ntrait P {\n    unsafe fn g(&self) -> u32;\n}\nimpl P for u8 {\n    unsafe fn g(&self) -> u32 {\n        2\n    }\n}\nfn main() {\n    let r = &5u32;\n    let x = unsafe { ().f() + r.f() + 3u8.f() + \"a\".f() + 4u8.g() };\n    println!(\"{}\", x);\n}\n"), vec![]);
}

/// A closure's captures held by value outlive the body's call: what they borrow of the body's own escapes it
/// (borrowck/borrowed-data-escapes-closure-148392.rs: `move || { b = Some(&a); }`, rustc's E0521)
#[test]
fn closure_value_captures_outlive_the_call() {
    let d = check("fn main() {\n    let a = 0;\n    let mut b = None;\n    move || {\n        b = Some(&a);\n    };\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`a` does not live long enough"), "{d:?}");
    assert_eq!(check("fn main() {\n    let a = 0;\n    let mut b: Option<&i32> = None;\n    let mut c = || {\n        b = Some(&a);\n    };\n    c();\n    println!(\"{:?}\", b);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let s = 5;\n    let mut acc: Vec<&i32> = vec![];\n    let r = &s;\n    let mut c = move || {\n        acc.push(r);\n        acc.len()\n    };\n    let t = String::from(\"ab\");\n    let e = move || {\n        let x = &t;\n        x.len()\n    };\n    println!(\"{} {}\", c(), e());\n}\n"), vec![]);
}

/// A closure whose kind nothing decides that returns a closure mutating what it captures by reference: the inner
/// closure's `&mut` of the capture is through the outer's `&mut self` (nll/issue-40510-3.rs,
/// closures/nested-closure-escape-borrow.rs)
#[test]
fn closure_returning_a_closure_that_mutates_its_capture() {
    let d = check("fn main() {\n    let mut x: Vec<()> = Vec::new();\n    || {\n        || {\n            x.push(())\n        }\n    };\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("captured variable cannot escape `FnMut` closure body"), "{d:?}");
    let d = check("fn main() {\n    let mut x = 0;\n    || {\n        || {\n            let _y = &mut x;\n        }\n    };\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    assert_eq!(check("fn once<F: FnOnce() -> G, G: FnMut()>(f: F) -> G {\n    f()\n}\nfn main() {\n    let v = vec![1u32];\n    let f = || {\n        || v.len()\n    };\n    let n = f()();\n    let mut c = 0;\n    let mut g = || {\n        c += 1;\n        c\n    };\n    let k = g();\n    let mut w = vec![1u32];\n    let mut h = once(|| || w.push(2));\n    h();\n    println!(\"{} {} {:?}\", n, k, w);\n}\n"), vec![]);
}

/// A `move` closure holds what its captures held by value hold: returned from a closure that borrows its own capture
/// for it, the borrow escapes (borrowck/do-not-suggest-adding-move-when-closure-is-already-marked-as-move.rs)
#[test]
fn move_closure_holds_what_its_value_captures_hold() {
    let d = check("fn main() {\n    let mut vec: Vec<i32> = Vec::new();\n    let _closure = move || {\n        vec.clear();\n        let mut iter = vec.iter();\n        move || iter.next()\n    };\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    assert_eq!(check("fn f<'a>(s: &'a str) -> impl Fn() -> usize + 'a {\n    move || s.len()\n}\nfn main() {\n    let v = vec![1u32, 2];\n    let r = &v;\n    let g = move || r.len();\n    println!(\"{} {}\", f(\"ab\")(), g());\n}\n"), vec![]);
}

/// `(&x).clone()` with x: T and no `Clone` bound is the reference's copy: it borrows x (borrowck/
/// borrowck-return-variable-on-stack-via-clone.rs, E0515)
#[test]
fn reference_clone_of_an_unbounded_param() {
    let d = check("fn leak<'a, T>(x: T) -> &'a T {\n    (&x).clone()\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("`x`"), "{d:?}");
    // (an instance's `x.clone()` with T a `Clone` type is that type's clone, not the reference's: not followed)
    assert_eq!(check("fn dup<T: Clone>(x: &T) -> T {\n    x.clone()\n}\nfn main() {\n    let s = String::from(\"a\");\n    println!(\"{}\", dup(&s));\n}\n"), vec![]);
}

/// From the review of #64: a session's second check keeps a closure body's kind (its parent taken from the record);
/// a `Deref` whose target is the type itself is not followed forever; a destructuring `let` writing `'static` turns
/// the check on, and one with holes (`(&'static u8, _)`) is related element by element; a closure called holds a
/// borrow of itself through its arguments (`c(drop(c))`, E0505); an impl's `&'static` input elides its result
#[test]
fn part12_review() {
    let src = "fn main() {\n    let mut x: Vec<()> = Vec::new();\n    || {\n        || {\n            x.push(())\n        }\n    };\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Options::default() });
    assert_eq!(s.check(src).len(), 1);
    assert_eq!(s.check(&format!("{src}fn other() {{}}\n")).len(), 1);
    assert_eq!(s.check(&format!("{src}fn other() {{\n    let _ = 1;\n}}\n")).len(), 1);
    assert_eq!(s.check(src).len(), 1);
    let d = check("use std::ops::Deref;\nstruct S {\n    v: u32,\n}\nimpl Deref for S {\n    type Target = S;\n    fn deref(&self) -> &S {\n        self\n    }\n}\nfn main() {\n    let s = S { v: 1 };\n    let c = || s.missing;\n    let _ = c;\n}\n");
    assert!(!d.is_empty(), "{d:?}");
    let d = check("fn main() {\n    let x = 5;\n    let (a, _): (&'static i32, u8) = (&x, 0);\n    println!(\"{}\", a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    let d = check("fn f(r: &u8) -> u8 {\n    let (x, _): (&'static u8, _) = (r, 0u8);\n    *x\n}\nfn main() {\n    let v = 1;\n    println!(\"{}\", f(&v));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let s = String::from(\"a\");\n    let c = move |_: ()| s.len();\n    let _ = c(drop(c));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("cannot move out of `c` because it is borrowed"), "{d:?}");
    let d = check("trait Tr {\n    fn f(x: &u8) -> &u8;\n}\nstruct S;\nimpl Tr for S {\n    fn f(x: &'static u8) -> &u8 {\n        x\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`impl` item signature doesn't match"), "{d:?}");
    assert_eq!(check("trait Tr {\n    fn f(x: &'static u8) -> &u8;\n}\nstruct S;\nimpl Tr for S {\n    fn f(x: &'static u8) -> &u8 {\n        x\n    }\n}\nfn main() {\n    let mut n = 0;\n    let mut f = |x: u32| {\n        n += x;\n        x + 1\n    };\n    let a = f(1);\n    let s = String::from(\"ab\");\n    let e = move |k: usize| s.len() + k;\n    let (p, _): (&'static str, _) = (\"x\", 1u8);\n    println!(\"{} {} {} {}\", a, e(e(1)), n, p);\n}\n"), vec![]);
}

/// From the review of #54 (a follow-up): a chain of blanket impls is followed past eight impls (as far as rustc's
/// recursion limit), so `().go()` through ten of them is accepted when `()` has the first trait and rejected when it
/// does not; a cycle of blanket impls does not hold (E0599 in rustc), and is not followed forever
#[test]
fn blanket_chain_past_eight() {
    let chain = "trait Marker {}\ntrait A {}\ntrait B {}\ntrait C {}\ntrait D {}\ntrait E {}\ntrait F {}\ntrait G {}\ntrait H {}\ntrait I {}\nimpl<T: Marker> A for T {}\nimpl<T: A> B for T {}\nimpl<T: B> C for T {}\nimpl<T: C> D for T {}\nimpl<T: D> E for T {}\nimpl<T: E> F for T {}\nimpl<T: F> G for T {}\nimpl<T: G> H for T {}\nimpl<T: H> I for T {}\ntrait Tr {\n    fn go(&self) -> u32 {\n        7\n    }\n}\nimpl<T: I> Tr for T {}\n";
    assert_eq!(check(&format!("{chain}impl Marker for () {{}}\nfn main() {{\n    println!(\"{{}}\", ().go());\n}}\n")), vec![]);
    let d = check(&format!("{chain}fn main() {{\n    println!(\"{{}}\", ().go());\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 27 && d[0].1.contains("no method `go`"), "{d:?}");
    let d = check("trait A {}\ntrait B {}\nimpl<T: B> A for T {}\nimpl<T: A> B for T {}\ntrait Tr {\n    fn go(&self) -> u32 {\n        7\n    }\n}\nimpl<T: A> Tr for T {}\nfn main() {\n    println!(\"{}\", ().go());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 12 && d[0].1.contains("no method `go`"), "{d:?}");
}

/// From the second review of #64: a write through a chain of 17 `Deref`s with no `DerefMut` is E0594 (the borrow
/// check follows such a chain as far as rustc's recursion limit, not 16 steps), and a read through it is accepted; a
/// destructuring `let` whose annotation writes `'static` turns the check on before its initializer is lowered, so a
/// call in it (`(id(r), 0)`) is related to the annotation
#[test]
fn part12_review_2() {
    let chain = "use std::ops::Deref;\nstruct S0 {\n    field: u32,\n}\nstruct S1(S0);\nimpl Deref for S1 {\n    type Target = S0;\n    fn deref(&self) -> &S0 {\n        &self.0\n    }\n}\nstruct S2(S1);\nimpl Deref for S2 {\n    type Target = S1;\n    fn deref(&self) -> &S1 {\n        &self.0\n    }\n}\nstruct S3(S2);\nimpl Deref for S3 {\n    type Target = S2;\n    fn deref(&self) -> &S2 {\n        &self.0\n    }\n}\nstruct S4(S3);\nimpl Deref for S4 {\n    type Target = S3;\n    fn deref(&self) -> &S3 {\n        &self.0\n    }\n}\nstruct S5(S4);\nimpl Deref for S5 {\n    type Target = S4;\n    fn deref(&self) -> &S4 {\n        &self.0\n    }\n}\nstruct S6(S5);\nimpl Deref for S6 {\n    type Target = S5;\n    fn deref(&self) -> &S5 {\n        &self.0\n    }\n}\nstruct S7(S6);\nimpl Deref for S7 {\n    type Target = S6;\n    fn deref(&self) -> &S6 {\n        &self.0\n    }\n}\nstruct S8(S7);\nimpl Deref for S8 {\n    type Target = S7;\n    fn deref(&self) -> &S7 {\n        &self.0\n    }\n}\nstruct S9(S8);\nimpl Deref for S9 {\n    type Target = S8;\n    fn deref(&self) -> &S8 {\n        &self.0\n    }\n}\nstruct S10(S9);\nimpl Deref for S10 {\n    type Target = S9;\n    fn deref(&self) -> &S9 {\n        &self.0\n    }\n}\nstruct S11(S10);\nimpl Deref for S11 {\n    type Target = S10;\n    fn deref(&self) -> &S10 {\n        &self.0\n    }\n}\nstruct S12(S11);\nimpl Deref for S12 {\n    type Target = S11;\n    fn deref(&self) -> &S11 {\n        &self.0\n    }\n}\nstruct S13(S12);\nimpl Deref for S13 {\n    type Target = S12;\n    fn deref(&self) -> &S12 {\n        &self.0\n    }\n}\nstruct S14(S13);\nimpl Deref for S14 {\n    type Target = S13;\n    fn deref(&self) -> &S13 {\n        &self.0\n    }\n}\nstruct S15(S14);\nimpl Deref for S15 {\n    type Target = S14;\n    fn deref(&self) -> &S14 {\n        &self.0\n    }\n}\nstruct S16(S15);\nimpl Deref for S16 {\n    type Target = S15;\n    fn deref(&self) -> &S15 {\n        &self.0\n    }\n}\nstruct S17(S16);\nimpl Deref for S17 {\n    type Target = S16;\n    fn deref(&self) -> &S16 {\n        &self.0\n    }\n}\n";
    let d = check(&(chain.to_string() + "fn main() {\n    let mut x = S17(S16(S15(S14(S13(S12(S11(S10(S9(S8(S7(S6(S5(S4(S3(S2(S1(S0 { field: 0 })))))))))))))))));\n    x.field = 1;\n}\n"));
    assert!(d.len() == 1 && d[0].1.contains("cannot assign to data in dereference of `S1` (E0594)"), "{d:?}");
    assert_eq!(check(&(chain.to_string() + "fn main() {\n    let x = S17(S16(S15(S14(S13(S12(S11(S10(S9(S8(S7(S6(S5(S4(S3(S2(S1(S0 { field: 0 })))))))))))))))));\n    println!(\"{}\", x.field);\n}\n")), vec![]);
    let id = "fn id(x: &u8) -> &u8 {\n    x\n}\n";
    let d = check(&(id.to_string() + "fn f(r: &u8) {\n    let (_x, _): (&'static u8, u8) = (id(r), 0);\n}\nfn main() {\n    let v = 1;\n    f(&v);\n}\n"));
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check(&(id.to_string() + "static X: u8 = 1;\nfn main() {\n    let (p, _): (&'static u8, u8) = (id(&X), 0);\n    println!(\"{}\", p);\n}\n")), vec![]);
}

/// From the third review of #64: a closure's captures held by value escape at each of its exits, an explicit `return`
/// and a `?` too (E0521 in rustc), not only at the body's end; a `Deref` chain that does not reach the field within
/// rustc's recursion limit (128) is E0055, so the borrow check, which follows a place's derefs as far, does not drop
/// a place the program keeps (a write through 129 `Deref`s), and a chain of 128 is followed
#[test]
fn part12_review_3() {
    let d = check("fn main() {\n    let a = 1;\n    let mut b: Option<&i32> = None;\n    let mut c = move || {\n        b = Some(&a);\n        return;\n    };\n    c();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`a` does not live long enough"), "{d:?}");
    let d = check("fn get() -> Option<u8> {\n    None\n}\nfn main() {\n    let a = 1;\n    let mut b: Option<&i32> = None;\n    let mut c = move || -> Option<u8> {\n        b = Some(&a);\n        let v = get()?;\n        loop {\n            let _ = v;\n        }\n    };\n    let _ = c();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("`a` does not live long enough"), "{d:?}");
    assert_eq!(check("fn main() {\n    let a = 1;\n    let mut c = move |k: bool| -> i32 {\n        let r = &a;\n        if k {\n            return *r;\n        }\n        *r + 1\n    };\n    println!(\"{}\", c(true));\n}\n"), vec![]);
    // (S_n derefs to S_{n-1}; S0 has the field)
    let chain = |n: usize, body: &str| {
        let mut s = String::from("use std::ops::Deref;\nstruct S0 {\n    field: u32,\n}\n");
        let mut v = String::from("S0 { field: 0 }");
        for i in 1..=n {
            s += &format!("struct S{i}(S{});\nimpl Deref for S{i} {{\n    type Target = S{};\n    fn deref(&self) -> &S{} {{\n        &self.0\n    }}\n}}\n", i - 1, i - 1, i - 1);
            v = format!("S{i}({v})");
        }
        s + &body.replace("VALUE", &v)
    };
    let d = check(&chain(129, "fn main() {\n    let mut x = VALUE;\n    x.field = 1;\n}\n"));
    assert!(d.len() == 1 && d[0].1.contains("reached the recursion limit while auto-dereferencing `S129` (E0055)"), "{d:?}");
    let d = check(&chain(128, "fn main() {\n    let mut x = VALUE;\n    x.field = 1;\n}\n"));
    assert!(d.len() == 1 && d[0].1.contains("cannot assign to data in dereference of `S1` (E0594)"), "{d:?}");
    assert_eq!(check(&chain(128, "fn main() {\n    let x = VALUE;\n    println!(\"{}\", x.field);\n}\n")), vec![]);
    // (through a generic target, `W<T>: Deref<Target = T>`: as far, then E0055; a shorter chain's write is E0594)
    let generic = |n: usize, body: &str| {
        let mut v = String::from("S0 { field: 0 }");
        for _ in 0..n {
            v = format!("W({v})");
        }
        "use std::ops::Deref;\nstruct S0 {\n    field: u32,\n}\nstruct W<T>(T);\nimpl<T> Deref for W<T> {\n    type Target = T;\n    fn deref(&self) -> &T {\n        &self.0\n    }\n}\n".to_string() + &body.replace("VALUE", &v)
    };
    let d = check(&generic(129, "fn main() {\n    let mut x = VALUE;\n    x.field = 1;\n}\n"));
    assert!(d.len() == 1 && d[0].1.contains("reached the recursion limit while auto-dereferencing `W<"), "{d:?}");
    let d = check(&generic(20, "fn main() {\n    let mut x = VALUE;\n    x.field = 1;\n}\n"));
    assert!(d.len() == 1 && d[0].1.contains("cannot assign to data in dereference of `W` (E0594)"), "{d:?}");
    assert_eq!(check(&generic(20, "fn main() {\n    let x = VALUE;\n    println!(\"{}\", x.field);\n}\n")), vec![]);
    // (a target that is a reference, `Target = &'static S`: followed through it, as part of the chain; a cycle so is
    // E0055, not lowered again and again until the stack overflows)
    let rr = "use std::ops::Deref;\nstruct S0 {\n    field: u32,\n}\nstatic Z: S0 = S0 { field: 3 };\nstatic RZ: &S0 = &Z;\nstruct W;\nimpl Deref for W {\n    type Target = &'static S0;\n    fn deref(&self) -> &&'static S0 {\n        &RZ\n    }\n}\n";
    assert_eq!(check(&format!("{rr}fn main() {{\n    let w = W;\n    println!(\"{{}}\", w.field);\n}}\n")), vec![]);
    let d = check("use std::ops::Deref;\nstruct S;\nstatic SS: S = S;\nstatic RS: &S = &SS;\nimpl Deref for S {\n    type Target = &'static S;\n    fn deref(&self) -> &&'static S {\n        &RS\n    }\n}\nfn main() {\n    let s = S;\n    println!(\"{}\", s.missing);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 13 && d[0].1.contains("reached the recursion limit while auto-dereferencing `S` (E0055)"), "{d:?}");
    // (a cycle through two types: type inference followed it until the stack overflowed)
    let d = check("use std::ops::Deref;\nstruct A {\n    x: u32,\n}\nstruct B {\n    y: u32,\n}\nstatic BB: B = B { y: 2 };\nstatic AA: A = A { x: 2 };\nimpl Deref for A {\n    type Target = B;\n    fn deref(&self) -> &B {\n        &BB\n    }\n}\nimpl Deref for B {\n    type Target = A;\n    fn deref(&self) -> &A {\n        &AA\n    }\n}\nfn main() {\n    let a = A { x: 1 };\n    println!(\"{}\", a.missing);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 24 && d[0].1.contains("reached the recursion limit while auto-dereferencing `A` (E0055)"), "{d:?}");
}

/// An impl's method against its trait through the header's arguments: `To` of `fn get_relation(&self) -> To` is the
/// header's `&ProofReader`, a lifetime of the impl that `&self` is not known to outlive (traits/param-without-
/// lifetime-constraint.rs); a header's `&'static` is not compared, and an impl's `&'static` input is less general
/// (E0308 in rustc). A struct in a fn's signature with another number of lifetime arguments than it has is E0107
#[test]
fn part13_header_and_arity() {
    let rel = "struct Article {\n    proof_reader: ProofReader,\n}\nstruct ProofReader {\n    name: String,\n}\npub trait HaveRelationship<To> {\n    fn get_relation(&self) -> To;\n}\n";
    let d = check(&format!("{rel}impl HaveRelationship<&ProofReader> for Article {{\n    fn get_relation(&self) -> &ProofReader {{\n        &self.proof_reader\n    }}\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("`impl` item signature doesn't match `trait` item signature"), "{d:?}");
    assert_eq!(check(&format!("{rel}impl HaveRelationship<&'static ProofReader> for Article {{\n    fn get_relation(&self) -> &'static ProofReader {{\n        static P: ProofReader = ProofReader {{ name: String::new() }};\n        &P\n    }}\n}}\nfn main() {{\n    let a = Article {{ proof_reader: ProofReader {{ name: String::new() }} }};\n    println!(\"{{}}\", a.get_relation().name.len() + a.proof_reader.name.len());\n}}\n")), vec![]);
    let take = "trait Take<T> {\n    fn take(&self, t: T) -> usize;\n}\nstruct S;\n";
    assert_eq!(check(&format!("{take}impl Take<&u8> for S {{\n    fn take(&self, t: &u8) -> usize {{\n        *t as usize\n    }}\n}}\nfn main() {{\n    let x = 3;\n    println!(\"{{}}\", S.take(&x));\n}}\n")), vec![]);
    let d = check(&format!("{take}impl Take<&u8> for S {{\n    fn take(&self, t: &'static u8) -> usize {{\n        *t as usize\n    }}\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`impl` item signature doesn't match"), "{d:?}");
    let d = check("struct Foo<'c, 'd>(&'c (), &'d ());\nstruct Bar;\nimpl<'a> Bar {\n    fn boom(&self, foo: &mut Foo<'_, '_, 'a>) -> Option<&'a ()> {\n        let _ = foo;\n        None\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("struct takes 2 lifetime arguments but 3 lifetime arguments were supplied (E0107)"), "{d:?}");
    assert_eq!(check("struct Foo<'c, 'd>(&'c (), &'d ());\nfn f<'a>(x: &Foo<'a, 'a>) -> Foo<'a, 'a> {\n    Foo(x.0, x.1)\n}\nfn g(x: Foo) -> u8 {\n    let _ = x;\n    1\n}\nfn main() {\n    let v = ();\n    let a = Foo(&v, &v);\n    let _ = f(&a);\n    let _ = g(Foo(&v, &v));\n}\n"), vec![]);
}

/// `let _ = s;` in a closure reads nothing of s, so the closure does not capture s for it (edition 2021): a `move`
/// closure leaves s usable after it, and a `Box<dyn Fn()>` of it is `'static`. A typo there is still E0425, and a
/// `let _x = r;` captures r
#[test]
fn part13_wild_let_in_closure() {
    assert_eq!(check("fn main() {\n    let s = String::from(\"a\");\n    let c = move || {\n        let _ = s;\n    };\n    c();\n    println!(\"{}\", s);\n}\n"), vec![]);
    assert_eq!(check("fn keep(_b: Box<dyn Fn()>) {}\nfn main() {\n    let y = 3;\n    let r = &y;\n    keep(Box::new(move || {\n        let _ = r;\n    }));\n}\n"), vec![]);
    assert_eq!(check("struct P {\n    a: String,\n    b: u8,\n}\nfn main() {\n    let p = P { a: String::from(\"x\"), b: 1 };\n    let c = move || {\n        let _ = p.a;\n        p.b\n    };\n    println!(\"{} {}\", c(), p.a);\n}\n"), vec![]);
    let d = check("fn main() {\n    let c = || {\n        let _ = typo;\n    };\n    c();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("cannot find value `typo`"), "{d:?}");
    let d = check("fn keep(_b: Box<dyn Fn()>) {}\nfn main() {\n    let y = 3;\n    let r = &y;\n    keep(Box::new(move || {\n        let _x = r;\n    }));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`y` does not live long enough"), "{d:?}");
}

/// A block's tail's temporary whose `Drop` may see what it holds, holding a loan through another value (`id(rows)`,
/// `rows.wrap()`: what rows held) is dropped after the block's locals: E0597 (nll/issue-54556-stephaneyfx.rs). A
/// constructor's call with an argument known when it runs (`&Some(s)`, `&W(v)`) is a temporary, not promoted: E0716
#[test]
fn part13_tail_and_ctor_temps() {
    let rows = "pub struct Statement;\npub struct Rows<'stmt>(&'stmt Statement);\nimpl<'stmt> Drop for Rows<'stmt> {\n    fn drop(&mut self) {}\n}\nimpl<'stmt> Rows<'stmt> {\n    fn wrap(self) -> Rows<'stmt> {\n        self\n    }\n    fn len(&self) -> usize {\n        0\n    }\n}\nfn id<T>(t: T) -> T {\n    t\n}\n";
    for tail in ["id(rows).len()", "rows.wrap().len()"] {
        let d = check(&format!("{rows}fn get() -> usize {{\n    let stmt = Statement;\n    let rows = Rows(&stmt);\n    {tail}\n}}\nfn main() {{\n    println!(\"{{}}\", get());\n}}\n"));
        assert!(d.len() == 1 && d[0].0 == 19 && d[0].1.contains("`stmt` does not live long enough"), "{tail}: {d:?}");
    }
    // (the tail's value is not a temporary that outlives the locals: `let n = ..; n`)
    assert_eq!(check(&format!("{rows}fn get() -> usize {{\n    let stmt = Statement;\n    let rows = Rows(&stmt);\n    let n = id(rows).len();\n    n\n}}\nfn main() {{\n    println!(\"{{}}\", get());\n}}\n")), vec![]);
    let d = check("fn f(x: &Option<String>) -> &Option<String> {\n    x\n}\nfn main() {\n    let s = String::new();\n    let r = f(&Some(s));\n    println!(\"{:?}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("temporary value dropped while borrowed"), "{d:?}");
    assert_eq!(check("struct W(u32);\nfn f(x: &W) -> &W {\n    x\n}\nfn g(x: &Option<u32>) -> &Option<u32> {\n    x\n}\nfn main() {\n    let r = f(&W(3));\n    let o = g(&Some(4));\n    let v = 5;\n    let k = &Some(v);\n    println!(\"{} {:?} {:?}\", r.0, o, k);\n}\n"), vec![]);
}

/// `#![deny(mismatched_lifetime_syntaxes)]`: an output that writes an input's lifetime another way (`&'a u8` in,
/// `&u8` out; `&u8` in, `S` out) is an error, at the item's line; the same syntax both ways is not. Denied on one
/// item only, the others are not checked. `use<'_>` names the one input lifetime, not a missing one
#[test]
fn part13_mismatched_lifetime_syntaxes() {
    let d = check("#![deny(mismatched_lifetime_syntaxes)]\nfn f<'a>(x: &'a u8) -> &u8 {\n    x\n}\nfn main() {\n    let v = 1;\n    let _ = f(&v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("eliding a lifetime that's named elsewhere is confusing"), "{d:?}");
    let d = check("#![deny(mismatched_lifetime_syntaxes)]\nstruct S<'a>(&'a u8);\nfn g(x: &u8) -> S {\n    S(x)\n}\nfn main() {\n    let v = 1;\n    let _ = g(&v).0;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("hiding a lifetime that's elided elsewhere is confusing"), "{d:?}");
    assert_eq!(check("#![deny(mismatched_lifetime_syntaxes)]\nstruct S<'a>(&'a u8);\nfn f<'a>(x: &'a u8) -> &'a u8 {\n    x\n}\nfn h(x: &u8) -> &u8 {\n    x\n}\nfn k(x: &u8) -> S<'_> {\n    S(x)\n}\nfn s<'a>(_x: &'a u8) -> &'static u8 {\n    &1\n}\nfn main() {\n    let v = 1;\n    let _ = (f(&v), h(&v), k(&v).0, s(&v));\n}\n"), vec![]);
    let d = check("fn f<'a>(x: &'a u8) -> &u8 {\n    x\n}\n#[deny(mismatched_lifetime_syntaxes)]\nfn g<'a>(x: &'a u8) -> &u8 {\n    x\n}\nfn main() {\n    let v = 1;\n    let _ = (f(&v), g(&v));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("eliding a lifetime that's named elsewhere is confusing"), "{d:?}");
    assert_eq!(check("fn f<'a>(x: &'a u8) -> &u8 {\n    x\n}\nfn main() {\n    let v = 1;\n    let _ = f(&v);\n}\n"), vec![]);
    assert_eq!(check("fn e<'a>(v: &'a u8) -> impl FnOnce() + use<'_> {\n    move || {\n        let _ = v;\n    }\n}\nfn main() {\n    let x = 1;\n    e(&x)();\n}\n"), vec![]);
}

/// A closure's `let p: &'static mut usize = &mut self.food;`: the function is checked from the closure on (as for its
/// own `'static` annotation), so what the closure reaches through `self` is borrowed for less than `'static`; a
/// `'static` value there is fine
#[test]
fn part13_static_let_in_closure() {
    let dog = "struct Dog {\n    food: usize,\n}\nimpl Dog {\n    pub fn chase(&mut self) {\n        let _f = || {\n            let p: &'static mut usize = &mut self.food;\n            *p = 3;\n        };\n    }\n}\nfn main() {}\n";
    let d = check(dog);
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("fn f(x: &usize) {\n    let c = || {\n        let p: &'static usize = x;\n        let _ = *p;\n    };\n    c();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("fn f(x: &usize) {\n    let c = || {\n        let p: &'static str = \"lit\";\n        let q: &'static [u8] = &[1, 2];\n        p.len() + q.len() + *x\n    };\n    println!(\"{}\", c());\n}\nfn main() {\n    f(&1);\n}\n"), vec![]);
}

/// Where it is reported: a call that requires `T: 'static` of a function the check left out until there, with no
/// argument (`s::<T>()`), at the call, not at the function's first line; a closure's capture written through a `&`
/// (`z.0.0.0 = ..` with `z.0.0: &(String, String)`), at the closure, as rustc does
#[test]
fn part13_report_lines() {
    let d = check("fn s<T: 'static>() {}\nfn test<T>() {\n    let _ = 1;\n    s::<T>();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("the parameter type `T` may not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let mut x = (String::new(), String::new());\n    let mut y = (&x, 1);\n    let z = (&mut y, 2);\n    let mut c = || {\n        z.0.0.0 = String::from(\"a\");\n    };\n    c();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("is behind a `&` reference"), "{d:?}");
}

/// A `&mut` local: `let b = a;` moves it (the type inference's type is no annotation), so a later use of a is E0382;
/// `let b: &mut T = a;` reborrows `*a`, so a use of `*a` while b lives is E0506. A method's `&mut self` is taken
/// at the call, while the arguments are live: `v.ext(&v)` is E0502 (two-phase borrows)
#[test]
fn part13_mut_ref_moves_and_two_phase() {
    let d = check("fn f(s: &mut String) {\n    let alias = s;\n    let _n = s.len();\n    alias.push('a');\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("use of moved value: `s`"), "{d:?}");
    let d = check("fn f(s: &mut String) {\n    let alias: &mut String = s;\n    *s = String::new();\n    alias.push('a');\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("cannot assign to `*s` because it is borrowed"), "{d:?}");
    let d = check("struct S(Vec<i32>);\nimpl S {\n    fn ext(&mut self, _b: &S) {}\n}\nfn main() {\n    let mut v = S(vec![0]);\n    v.ext(&v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot borrow `v` as mutable because it is also borrowed as immutable"), "{d:?}");
    let ok = "struct S(Vec<i32>);\nimpl S {\n    fn ext(&mut self, _b: &S) {}\n    fn add(&mut self, n: usize) {\n        self.0.push(n as i32);\n    }\n    fn len(&self) -> usize {\n        self.0.len()\n    }\n}\nfn walk<'a>(mut cur: &'a mut Vec<i32>, other: &'a mut Vec<i32>) {\n    let r: &mut Vec<i32> = cur;\n    r.push(1);\n    cur.push(2);\n    let t: &mut Vec<i32> = other;\n    t.push(3);\n    cur = t;\n    cur.push(4);\n}\nfn moves(a: &mut Vec<u8>) {\n    let b = a;\n    b.push(1);\n    let c = b;\n    c.push(2);\n}\nfn main() {\n    let mut v = S(vec![]);\n    let w = S(vec![1]);\n    v.ext(&w);\n    v.add(v.len());\n    let mut a = vec![1];\n    let mut b = vec![2];\n    walk(&mut a, &mut b);\n    let mut x = vec![1, 2];\n    let y = &mut x;\n    let z: &mut Vec<i32> = y;\n    z.push(3);\n    y.push(4);\n    let mut u = vec![];\n    moves(&mut u);\n    println!(\"{} {:?} {:?} {:?}\", v.len(), a, x, u);\n}\n";
    assert_eq!(check(ok), vec![]);
}

/// `v.extend(&v)` / `v.extend(shared)` with `shared = &v`: the iterator the argument becomes holds a loan of v when
/// v's `&mut` is taken (E0502, borrowck/two-phase-reservation-sharing-interference-2.rs). A closure that calls a
/// captured `FnMut` closure borrows it mutably, so is `FnMut` itself: neither may be called through a binding not
/// declared `mut` (unboxed-closures/unboxed-closures-infer-fnmut-calling-fnmut-no-mut.rs)
#[test]
fn part13_extend_and_fnmut_calls() {
    let d = check("fn main() {\n    let mut v = vec![0, 1, 2];\n    let shared = &v;\n    v.extend(shared);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("cannot borrow `v` as mutable because it is also borrowed as immutable"), "{d:?}");
    let d = check("fn main() {\n    let mut v = vec![0, 1, 2];\n    v.extend(&v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("cannot borrow `v` as mutable"), "{d:?}");
    let d = check("fn main() {\n    let mut counter = 0;\n    let tick1 = || {\n        counter += 1;\n    };\n    let tick2 = || {\n        tick1();\n    };\n    let _ = tick2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot borrow `tick1` as mutable, as `tick1` is not declared as mutable"), "{d:?}");
    let d = check("fn main() {\n    let mut counter = 0;\n    let mut tick1 = || {\n        counter += 1;\n    };\n    let tick2 = || {\n        tick1();\n    };\n    tick2();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("cannot borrow `tick2` as mutable"), "{d:?}");
    let ok = "fn main() {\n    let mut v = vec![1, 2];\n    let w = vec![3];\n    v.extend(w.iter());\n    v.extend(v.clone());\n    v.extend(v.iter().copied().collect::<Vec<_>>());\n    v.extend(&w);\n    let mut s = String::new();\n    let o = String::from(\"ab\");\n    s.extend(o.chars());\n    let mut counter = 0;\n    let mut tick1 = || {\n        counter += 1;\n    };\n    let mut tick2 = || {\n        tick1();\n    };\n    tick2();\n    let base = 3;\n    let read = || base + 1;\n    let call = || read() + 1;\n    let mut acc = vec![];\n    let mut push = |x: i32| acc.push(x);\n    let mut twice = |x: i32| {\n        push(x);\n        push(x);\n    };\n    twice(call());\n    println!(\"{:?} {} {} {:?}\", v, s, counter, acc);\n}\n";
    assert_eq!(check(ok), vec![]);
}

/// A reference copied out of what a call's result points into (`*names.first().unwrap()`, `m.first().copied()` with
/// a `Vec<&str>`) holds what the vector holds, not the borrow of the vector: clearing it while the copy lives is fine.
/// Dropping what the copy points to is not, and neither is a loan of the referent itself (`*id(&&s)`)
#[test]
fn part14_copied_out_references() {
    assert_eq!(check("fn main() {\n    let a = String::from(\"a\");\n    let mut names: Vec<&str> = vec![&a];\n    let t = *names.first().unwrap();\n    names.clear();\n    let u = names.first().copied().unwrap_or(t);\n    names.clear();\n    let w = *names.first().unwrap_or(&\"x\");\n    names.clear();\n    println!(\"{} {} {}\", t, u, w);\n}\n"), vec![]);
    assert_eq!(check("struct S<'a> {\n    items: Vec<&'a str>,\n}\nimpl<'a> S<'a> {\n    fn go(&mut self) -> &'a str {\n        let t = *self.items.first().unwrap();\n        self.items.clear();\n        t\n    }\n}\nfn main() {\n    let a = String::from(\"a\");\n    let mut s = S { items: vec![&a] };\n    println!(\"{}\", s.go());\n}\n"), vec![]);
    let d = check("fn main() {\n    let a = String::from(\"a\");\n    let names: Vec<&str> = vec![&a];\n    let t = *names.first().unwrap();\n    drop(a);\n    println!(\"{}\", t);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot move out of `a` because it is borrowed"), "{d:?}");
    let d = check("fn id<T>(t: T) -> T {\n    t\n}\nfn main() {\n    let s = String::from(\"a\");\n    let t = *id(&&s);\n    drop(s);\n    println!(\"{}\", t);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot move out of `s` because it is borrowed"), "{d:?}");
    // (an `index` call's element (`m[&1]` of a HashMap), a `Copied` iterator's item; the iterator itself still holds
    // the borrow)
    assert_eq!(check("use std::collections::HashMap;\nfn main() {\n    let a = String::from(\"a\");\n    let mut m: HashMap<u8, &str> = HashMap::new();\n    m.insert(1, &a);\n    let x = m[&1];\n    m.clear();\n    let mut w: Vec<&str> = vec![&a];\n    let z = w.iter().copied().next().unwrap();\n    w.clear();\n    println!(\"{} {}\", x, z);\n}\n"), vec![]);
    let d = check("fn main() {\n    let mut w: Vec<String> = vec![String::from(\"a\")];\n    let mut it = w.iter().cloned();\n    let z = it.next();\n    w.clear();\n    println!(\"{:?} {:?}\", z, it.next());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot borrow `w` as mutable"), "{d:?}");
}

/// From the review of #67: an item's lint attributes as lists (`#[deny(dead_code, mismatched_lifetime_syntaxes)]`,
/// `#[allow(.., ..)]`, `#[expect(..)]`), a type parameter named as a struct hides no lifetime, `let _ = x;` is a use for
/// the unused-variable lint, a `let .. else` block's `let _ = x;` and `'static` annotation in a closure, a program's own
/// `clone`, a skipped `let _ = s.missing;` (E0609), and `s.take(s.get())` (E0502: the argument's shared loan is held
/// until the `&mut self` is taken)
#[test]
fn part13_review() {
    let d = check("#[deny(dead_code, mismatched_lifetime_syntaxes)]\nfn f<'a>(x: &'a u8) -> &u8 {\n    x\n}\nfn main() {\n    let v = 1;\n    let _ = f(&v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("eliding a lifetime that's named elsewhere is confusing"), "{d:?}");
    assert_eq!(check("#![deny(mismatched_lifetime_syntaxes)]\nstruct S<'s>(&'s u8);\nfn f<'a, S>(x: &'a u8) -> (Option<S>, &'a u8) {\n    (None, x)\n}\nfn main() {\n    let v = 1;\n    let _ = f::<u8>(&v);\n    let _ = S(&v);\n}\n"), vec![]);
    assert_eq!(check("#![deny(mismatched_lifetime_syntaxes)]\n#[allow(dead_code, mismatched_lifetime_syntaxes)]\nfn f<'a>(x: &'a u8) -> &u8 {\n    x\n}\n#[expect(mismatched_lifetime_syntaxes)]\nfn g<'a>(x: &'a u8) -> &u8 {\n    x\n}\nfn main() {\n    let v = 1;\n    let _ = (f(&v), g(&v));\n}\n"), vec![]);
    assert_eq!(check("#![deny(unused_variables)]\nfn main() {\n    let x = 1;\n    let _ = x;\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let x = String::from(\"a\");\n    let o: Option<u8> = None;\n    let c = move || {\n        let Some(_y) = o else {\n            let _ = x;\n            return;\n        };\n    };\n    c();\n}\n"), vec![]);
    let d = check("fn f(x: &usize, o: Option<u8>) {\n    let c = || {\n        let Some(_y) = o else {\n            let _p: &'static usize = x;\n            return;\n        };\n    };\n    c();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("struct S;\nstatic GLOBAL: S = S;\nimpl S {\n    fn clone(&self) -> &'static S {\n        &GLOBAL\n    }\n}\nfn f() -> &'static S {\n    let local = S;\n    (&local).clone()\n}\nfn main() {\n    let _ = f();\n}\n"), vec![]);
    let d = check("struct P {\n    a: u8,\n}\nfn main() {\n    let s = P { a: 1 };\n    let c = || {\n        let _ = s.missing;\n    };\n    c();\n    let _ = s.a;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("no field `missing` on type `P` (E0609)"), "{d:?}");
    let d = check("struct S {\n    n: u8,\n}\nimpl S {\n    fn get(&self) -> &u8 {\n        &self.n\n    }\n    fn take(&mut self, _x: &u8) {}\n}\nfn main() {\n    let mut s = S { n: 1 };\n    s.take(s.get());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 12 && d[0].1.contains("cannot borrow `s` as mutable because it is also borrowed as immutable"), "{d:?}");
    assert_eq!(check("struct S {\n    n: u8,\n}\nimpl S {\n    fn get(&self) -> &u8 {\n        &self.n\n    }\n    fn take(&mut self, _x: &u8) {}\n    fn val(&self) -> u8 {\n        self.n\n    }\n    fn put(&mut self, _x: u8) {}\n}\nfn main() {\n    let mut s = S { n: 1 };\n    s.put(s.val());\n    s.put(*s.get());\n    let t = S { n: 2 };\n    s.take(t.get());\n    let a = String::from(\"a\");\n    let mut v: Vec<&str> = vec![&a];\n    v.push(v.first().unwrap().clone());\n    v.push(*v.last().unwrap());\n    v.push(v[0]);\n    let n = v.len();\n    v.truncate(n - 1);\n    let mut w = vec![1, 2];\n    w.push(w.len());\n    w.push(*w.last().unwrap());\n    let mut st = String::from(\"x\");\n    st.push_str(&st.clone());\n    println!(\"{} {:?} {:?} {}\", s.n, v, w, st);\n}\n"), vec![]);
    assert_eq!(check("trait Dup: Clone {}\n#[derive(Clone)]\nstruct W(u8);\nimpl Dup for W {}\nfn duplicate<T: Dup>(x: T) -> T {\n    (&x).clone()\n}\nfn main() {\n    let w = duplicate(W(3));\n    println!(\"{}\", w.0);\n}\n"), vec![]);
}

/// A local holding a reference passed to a `&mut self` method of what it may borrow (`let w = &v; v.ext(w)`): what
/// it holds is held until the `&mut` is taken (E0502). One that borrows something else is fine
#[test]
fn part14_two_phase_through_a_local() {
    let d = check("struct S(Vec<i32>);\nimpl S {\n    fn ext(&mut self, _b: &S) {}\n    fn add(&mut self, _b: &[i32]) {}\n}\nfn main() {\n    let mut v = S(vec![0]);\n    let w = &v;\n    v.ext(w);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("cannot borrow `v` as mutable because it is also borrowed as immutable"), "{d:?}");
    assert_eq!(check("struct S(Vec<i32>);\nimpl S {\n    fn ext(&mut self, _b: &S) {}\n    fn add(&mut self, _b: &[i32]) {}\n}\nfn main() {\n    let mut v = S(vec![0]);\n    let u = S(vec![1]);\n    let w = &u;\n    v.ext(w);\n    let x = vec![3];\n    let r = &x;\n    v.add(r);\n    let a = String::from(\"a\");\n    let mut names: Vec<&str> = vec![];\n    let s: &str = &a;\n    names.push(s);\n    let t = names[0];\n    names.push(t);\n    println!(\"{}\", v.0.len() + names.len());\n}\n"), vec![]);
}

/// `[_, ref tail @ ..]` of an array borrows the elements between: tail holds the loan (E0506 on `a[2] = 0` while it
/// lives, borrowck/borrowck-vec-pattern-move-tail.rs); once tail is not used, the array may be written
#[test]
fn part14_ref_rest_binding() {
    let d = check("fn main() {\n    let mut a = [1, 2, 3, 4];\n    let t = match a {\n        [_, ref tail @ ..] => tail,\n    };\n    a[2] = 0;\n    println!(\"{}\", t[0]);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("because it is borrowed"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut a = [1, 2, 3, 4];\n    let t = match a {\n        [_, ref tail @ ..] => tail.len(),\n    };\n    a[2] = 0;\n    let [x, ref rest @ .., y] = a;\n    let n = rest.len();\n    a[0] = 9;\n    println!(\"{} {} {} {} {:?}\", t, x, y, n, a);\n}\n"), vec![]);
}

/// A closure's call of a fn that requires `T: 'static` of its function's T (nll/issue-98693.rs): E0310 when no bound
/// of the function gives it (`T: 'static`, a where clause, a trait whose `Self` is `'static`)
#[test]
fn part14_static_param_in_closure() {
    let d = check("fn s2<T: 'static>() {}\nfn test2<T>() {\n    let c = || {\n        s2::<T>();\n    };\n    c();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("the parameter type `T` may not live long enough"), "{d:?}");
    assert_eq!(check("use std::any::Any;\nfn s2<T: 'static>() {}\nfn a<T: 'static>() {\n    let c = || s2::<T>();\n    c();\n}\nfn b<T>()\nwhere\n    T: 'static,\n{\n    let c = || s2::<T>();\n    c();\n}\nfn d<T: Any>() {\n    let c = || s2::<T>();\n    c();\n}\ntrait St: 'static {}\nfn e<T: St>() {\n    let c = || s2::<T>();\n    c();\n}\nfn g<T: Send + 'static>(t: T) {\n    let c = move || {\n        std::thread::spawn(move || drop(t));\n    };\n    c();\n}\nfn main() {\n    a::<u8>();\n    b::<u8>();\n\n    g(1u8);\n}\n"), vec![]);
}

/// An `impl Trait + 'static` result: its hidden type's regions are 'static, whatever the parameters are
/// (impl-trait/type_parameters_captured.rs): returning a T is E0310, a `&'a u8` "lifetime may not live long enough"
#[test]
fn part14_static_opaque_result() {
    let d = check("trait Any {}\nimpl<T> Any for T {}\nfn foo<T>(x: T) -> impl Any + 'static {\n    x\n}\nfn bar<T>(x: T) -> Box<dyn Any + 'static> {\n    Box::new(x)\n}\nfn baz<'a>(x: &'a u8) -> impl Any + 'static {\n    x\n}\nfn main() {}\n");
    assert!(d.len() == 3 && d[0].0 == 4 && d[0].1.contains("E0310") && d[1].0 == 7 && d[2].0 == 10 && d[2].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("use std::fmt::Display;\ntrait Any {}\nimpl<T> Any for T {}\nfn f() -> impl Fn() + 'static {\n    || {}\n}\nfn g(x: u8) -> impl Iterator<Item = u8> + 'static {\n    std::iter::once(x)\n}\nfn h<T: 'static>(x: T) -> impl Any + 'static {\n    x\n}\nfn k(s: &str) -> impl Display + 'static {\n    s.to_string()\n}\nfn m<'a>(x: &'a u8) -> impl Fn() -> u8 + 'static {\n    let v: u8 = *x;\n    move || v\n}\nfn n(v: &[u8]) -> impl Iterator<Item = u8> + 'static {\n    v.to_vec().into_iter()\n}\nstruct W;\nimpl W {\n    fn it(&self) -> impl Display + 'static {\n        5\n    }\n}\nfn main() {\n    f()();\n    let _ = g(1).count();\n    let _ = h(1u8);\n    println!(\"{} {} {} {}\", k(\"a\"), m(&3)(), n(&[1]).count(), W.it());\n}\n"), vec![]);
}

/// Before edition 2024, an `impl Trait` result whose bounds name no lifetime captures none: what it returns may not
/// borrow through a parameter's reference, nor be one (E0700; impl-trait/precise-capturing/forgot-to-capture-lifetime.rs).
/// What is copied or owned, and a `+ '_` or `Item = &'a u8` that names the lifetime, are fine
#[test]
fn part14_rpit_captures_no_lifetime() {
    let d = check("use std::fmt::Display;\nfn s(x: &[u8]) -> impl Iterator<Item = u8> {\n    x.iter().copied()\n}\nfn t(x: &u8) -> impl Display {\n    x\n}\nfn main() {}\n");
    assert!(d.len() == 2 && d[0].0 == 3 && d[1].0 == 6 && d[0].1.contains("E0700"), "{d:?}");
    assert_eq!(check("use std::fmt::Display;\nfn a(x: &[u8]) -> impl Iterator<Item = u8> {\n    x.to_vec().into_iter()\n}\nfn b(x: &str) -> impl Display {\n    x.to_string()\n}\nfn c(x: &u8) -> impl Display {\n    *x\n}\nfn d(x: &[u8]) -> impl Iterator<Item = u8> + '_ {\n    x.iter().copied()\n}\nfn e<'a>(x: &'a [u8]) -> impl Iterator<Item = &'a u8> {\n    x.iter()\n}\nfn f(x: &[u8]) -> impl Fn() -> usize {\n    let n: usize = x.len();\n    move || n\n}\nfn main() {\n    println!(\"{} {} {} {} {} {}\", a(&[1]).count(), b(\"x\"), c(&1), d(&[2]).count(), e(&[3]).count(), f(&[4])());\n}\n"), vec![]);
    // (a parameter whose regions are 'static: `x: &'static u8`, `'a: 'static`)
    assert_eq!(check("use std::fmt::Display;\nfn a(x: &'static u8) -> impl Display {\n    x\n}\nfn b<'a: 'static>(x: &'a [u8]) -> impl Iterator<Item = u8> {\n    x.iter().copied()\n}\nfn c(_y: &u8, x: &'static str) -> impl Display {\n    x\n}\nfn main() {}\n"), vec![]);
    let mut s = Session::new(Options { jobs: 1, no_cache: true, edition: 2024, ..Options::default() });
    assert!(s.check("use std::fmt::Display;\nfn s(x: &[u8]) -> impl Iterator<Item = u8> {\n    x.iter().copied()\n}\nfn t(x: &u8) -> impl Display {\n    x\n}\nfn main() {}\n").is_empty());
}

/// A generic associated type's parameters named as its trait's or impl's (generic-associated-types/shadowing.rs):
/// E0496 for a lifetime, E0403 for a type parameter
#[test]
fn part15_gat_shadowing() {
    let d = check("trait Shadow<'a> {\n    type Bar<'a>;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0496"), "{d:?}");
    let d = check("trait NoShadowT<T> {\n    type Bar<U>;\n}\nimpl<T> NoShadowT<T> for Option<T> {\n    type Bar<T> = i32;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0403"), "{d:?}");
    assert_eq!(check("trait NoShadow<'a> {\n    type Bar<'b>;\n    fn f(&self) -> u8;\n}\nimpl<'a> NoShadow<'a> for &'a u32 {\n    type Bar<'b> = &'b u8;\n    fn f(&self) -> u8 {\n        1\n    }\n}\ntrait NoShadowT<T> {\n    type Bar<U>;\n}\nimpl<T> NoShadowT<T> for Option<T> {\n    type Bar<U> = U;\n}\ntrait WithSelf {\n    type Out<'x>\n    where\n        Self: 'x;\n}\nfn main() {\n    let x = 3u32;\n    println!(\"{}\", (&x).f());\n}\n"), vec![]);
}

/// E0261 in a signature's `impl` and `dyn` types, where the item writes no `for<..>` (which the parser does not keep):
/// `Box<dyn X<Y<'a> = &'a ()>>` with no `'a` (generic-associated-types/issue-67510.rs), `impl Iterator<Item =
/// Self::Item<'missing>>` (impl-trait/in-trait/missing-lt-outlives-in-rpitit-114274.rs)
#[test]
fn part15_undeclared_in_impl_and_dyn() {
    let d = check("trait X {\n    type Y<'a>;\n}\nfn f(x: Box<dyn X<Y<'a> = &'a ()>>) {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("use of undeclared lifetime name `'a` (E0261)"), "{d:?}");
    let d = check("fn g(x: &u8) -> impl std::fmt::Display + 'b {\n    *x\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 1 && d[0].1.contains("E0261"), "{d:?}");
    assert_eq!(check("use std::fmt::Display;\nfn f<'a>(x: &'a u8) -> impl Fn() -> u8 + 'a {\n    move || *x\n}\nfn g(x: &dyn Fn(&u8) -> u8) -> u8 {\n    x(&1)\n}\nfn h(x: Box<dyn Fn() -> u8 + 'static>) -> u8 {\n    x()\n}\nfn k<'a>(x: impl Iterator<Item = &'a u8>) -> usize {\n    x.count()\n}\nstruct S<'a>(&'a [u8]);\nimpl<'a> S<'a> {\n    fn it(&self) -> impl Iterator<Item = &'a u8> + '_ {\n        self.0.iter()\n    }\n    fn d(&self) -> Box<dyn Display + 'a> {\n        Box::new(self.0.len())\n    }\n}\ntrait T<'a> {\n    fn m(&self) -> Option<Box<dyn Display + 'a>>;\n}\nfn u<'a>(x: &'a u8) -> impl Display + use<'a> {\n    x\n}\nfn main() {\n    let v = [1u8];\n    let s = S(&v);\n    println!(\"{} {} {} {} {} {} {}\", f(&1)(), g(&|x| *x), h(Box::new(|| 2)), k(v.iter()), s.it().count(), s.d(), u(&3));\n}\n"), vec![]);
    // (a `for<..>` in the item: not checked)
    assert_eq!(check("fn h(f: &dyn for<'a> Fn(&'a u8) -> &'a u8) -> u8 {\n    *f(&1)\n}\nfn main() {\n    println!(\"{}\", h(&|x| x));\n}\n"), vec![]);
}

/// E0261 in a where clause's type (`&'missing Self: Add<Self>`, traits/eval-caching-error-region.rs), at that
/// predicate, where the item writes no `for<..>`
#[test]
fn part15_undeclared_in_where_types() {
    let d = check("use std::ops::Add;\npub trait Numoid: Sized\nwhere\n    &'missing Self: Add<Self>,\n{\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("use of undeclared lifetime name `'missing` (E0261)"), "{d:?}");
    assert_eq!(check("use std::ops::Add;\ntrait Numoid<'a>: Sized\nwhere\n    &'a Self: Add<Self>,\n{\n}\nfn f<'a, T>(x: &'a T) -> usize\nwhere\n    &'a T: IntoIterator,\n    Vec<&'a T>: Clone,\n{\n    let _ = x;\n    1\n}\nstruct W<'a, T>(&'a T)\nwhere\n    &'a T: Clone;\nfn main() {\n    println!(\"{}\", f(&vec![1u8]));\n}\n"), vec![]);
}

/// A slice's pattern elements are places, counted from the pattern's ends as rustc's MIR does
/// (borrowck/borrowck-slice-pattern-element-loan-slice.rs): the b-th from the start and the e-th from the end may be
/// one element when b + e reaches the least length both patterns need; a rest `ref mut t @ ..` is `&mut [T]` and holds
/// the elements it may be
#[test]
fn part15_slice_pattern_elements() {
    let conflict = |pats: (&str, &str)| {
        let src = format!("fn nop(_s: &[&i32]) {{}}\nfn f(s: &mut [i32]) {{\n    if let {} = *s {{\n        if let {} = *s {{\n            nop(&[a, b]);\n        }}\n    }}\n}}\nfn main() {{}}\n", pats.0, pats.1);
        let d = check(&src);
        assert!(d.len() <= 1 && d.iter().all(|x| x.0 == 4 && x.1.contains("cannot borrow `s[..]` as mutable")), "{src}\n{d:?}");
        !d.is_empty()
    };
    // (the same index from one end; from both ends within the least length)
    assert!(conflict(("[_, ref a, ..]", "[_, ref mut b, ..]")));
    assert!(conflict(("[.., ref a, _]", "[.., ref mut b, _]")));
    assert!(conflict(("[.., ref a, _, _, _]", "[_, ref mut b, ..]")));
    // (apart: other indexes from one end, and from both ends where the least length keeps them apart: of 3 or more
    // elements, the second from the end is not the first; of 4, the fourth from the end may be)
    assert!(!conflict(("[ref a, ..]", "[_, ref mut b, ..]")));
    assert!(!conflict(("[.., ref a]", "[.., ref mut b, _]")));
    assert!(conflict(("[ref a, ..]", "[.., ref mut b, _, _, _]")));
    assert!(!conflict(("[ref a, _, _, ..]", "[.., ref mut b, _]")));
    // (rests: `[_, ref mut t @ ..]` holds the second from the start, not the first; `[ref mut t @ .., _]` not the last)
    let rest = |a: &str, b: &str| check(&format!("fn f(s: &mut [i32]) {{\n    if let {a} = *s {{\n        if let {b} = *s {{\n            t[0] = *x;\n        }}\n    }}\n}}\nfn main() {{}}\n"));
    assert!(rest("[_, ref x, ..]", "[_, ref mut t @ ..]").iter().any(|d| d.0 == 3));
    assert_eq!(rest("[ref x, ..]", "[_, ref mut t @ ..]"), vec![]);
    assert!(rest("[.., ref x, _]", "[ref mut t @ .., _]").iter().any(|d| d.0 == 3));
    assert_eq!(rest("[.., ref x]", "[ref mut t @ .., _]"), vec![]);
    let d = check("fn f(s: &mut [i32]) {\n    if let [_, _, ref x @ ..] = *s {\n        if let [ref mut t @ .., _] = *s {\n            t[0] = x[0];\n        }\n    }\n}\nfn main() {}\n");
    assert!(d.iter().any(|d| d.0 == 3), "{d:?}");
    // (`ref mut t @ ..` of an array is `&mut [T]`)
    assert_eq!(check("fn main() {\n    let mut a = [1, 2, 3];\n    if let [ref mut t @ .., _] = a {\n        t[0] = 5;\n    }\n    println!(\"{}\", a[0]);\n}\n"), vec![]);
}

/// A fn named like a braced struct (`fn AddFlags(..) -> AddFlags`): its call makes a temporary, not a constructor's
/// value promoted to a static (borrowck/rvalue-borrow-scope-error.rs, E0716)
#[test]
fn part15_fn_named_like_a_struct() {
    let d = check("struct AddFlags {\n    bits: u64,\n}\n#[allow(non_snake_case)]\nfn AddFlags(bits: u64) -> AddFlags {\n    AddFlags { bits }\n}\nfn arg(x: &AddFlags) -> &AddFlags {\n    x\n}\nfn main() {\n    let x1 = arg(&AddFlags(1));\n    let y: &'static AddFlags = &AddFlags(2);\n    (x1, y);\n}\n");
    assert!(d.iter().any(|x| x.0 == 12 && x.1.contains("E0716")) && d.iter().all(|x| x.0 == 12 || x.0 == 13), "{d:?}");
    assert_eq!(check("struct W(u8);\nfn arg(x: &W) -> &W {\n    x\n}\nfn main() {\n    let x1 = arg(&W(1));\n    let y: &'static W = &W(2);\n    println!(\"{} {}\", x1.0, y.0);\n}\n"), vec![]);
}

/// Before edition 2021 a closure captures whole variables (nll/issue-51268.rs): `|| x.number += 1` holds all of x,
/// so reading `x.thing` while it lives is E0503; a by-reference capture in a closure's body stays of `*x`
/// (nll/issue-40510-4.rs)
#[test]
fn part15_whole_variable_captures() {
    let src = "struct Foo {\n    thing: u8,\n    number: usize,\n}\nfn f(x: &mut Foo) {\n    let c = || x.number += 1;\n    let d = x.thing;\n    let _ = c;\n    let _ = d;\n}\nfn main() {}\n";
    let d = check_ed(src, 2018);
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
    assert_eq!(check_ed(src, 2021), vec![]);
    assert_eq!(check_ed("struct Foo { read: u8, write: u8 }\nimpl Foo { fn apply(&mut self) { Some(1).map(|n| { self.write = self.read + n; }); } }\nfn main() {}\n", 2015), vec![]);
    assert_eq!(check_ed("fn f() {\n    let x: Vec<()> = Vec::new();\n    || {\n        || {\n            x.len()\n        }\n    };\n}\nfn main() {}\n", 2015), vec![]);
}

/// `copied` / `cloned` of an iterator: the adapter holds the iterator and its borrow (E0700 of
/// `s.0.iter().copied()` returned as `impl Iterator<Item = u8>`, nll/issue-73159-rpit-static.rs; E0502 of
/// `v.push(1)` while `v.iter().copied()` lives), and what is taken out of it, also through other adapters
/// (`.filter(..).collect()`), is the copies, which do not hold it
#[test]
fn part15_iterator_copied() {
    let d = check_ed("struct Foo<'a>(&'a [u8]);\nstruct V(Vec<u8>);\nfn a(x: &[u8]) -> impl Iterator<Item = u8> { x.iter().copied() }\nfn b<'a>(s: &Foo<'a>) -> impl Iterator<Item = u8> { s.0.iter().copied() }\nfn c(s: &V) -> impl Iterator<Item = u8> { s.0.iter().copied() }\nfn d(s: &V) -> impl Iterator<Item = &u8> { s.0.iter() }\nfn e(s: &V) -> impl Iterator<Item = u8> { s.0.iter().map(|x| *x) }\nfn main() {}\n", 2021);
    let mut lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    lines.dedup();
    assert!(lines == vec![3, 4, 5, 7] && d.iter().all(|x| x.1.contains("E0700")), "{d:?}");
    let d = check_ed("fn ok1(mut names: Vec<&str>) -> Vec<&str> {\n    let w: Vec<&str> = names.iter().copied().collect();\n    names.clear();\n    w\n}\nfn ok2(mut names: Vec<&str>) -> usize {\n    let t = names.iter().copied().next().unwrap();\n    names.clear();\n    t.len()\n}\nfn ok3(mut names: Vec<&str>) -> usize {\n    let w: Vec<&str> = names.iter().copied().filter(|s| !s.is_empty()).collect();\n    names.clear();\n    w.len()\n}\nfn ok4(mut names: Vec<&str>) -> usize {\n    let t = names.first().copied();\n    names.clear();\n    t.map_or(0, |s| s.len())\n}\nfn ok5(mut v: Vec<String>) -> usize {\n    let w: Vec<String> = v.iter().cloned().collect();\n    v.clear();\n    w.len()\n}\nfn bad1(mut v: Vec<u8>) -> usize {\n    let it = v.iter().copied();\n    v.push(1);\n    it.count()\n}\nfn bad2(mut v: Vec<u8>) -> usize {\n    let it = v.iter().copied().map(|x| x + 1);\n    v.push(1);\n    it.count()\n}\nfn main() {}\n", 2021);
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert_eq!(lines, vec![28, 33], "{d:?}");
    assert_eq!(check_ed("struct Foo<'a>(&'a [u8]);\nstruct S { r: &'static [u8], v: Vec<u8> }\nfn a(s: &Foo<'static>) -> impl Iterator<Item = u8> { s.0.iter().copied() }\nfn b(s: &S) -> impl Iterator<Item = u8> { s.r.iter().copied() }\nfn c<'a>(s: &Foo<'a>) -> impl Iterator<Item = u8> + 'a { s.0.iter().copied() }\nfn d(s: &S) -> impl Iterator<Item = u8> { s.v.clone().into_iter() }\nfn e<'a>(s: &Foo<'a>) -> impl Iterator<Item = u8> { s.0.to_vec().into_iter() }\nfn f<'a>(s: &Foo<'a>) -> impl std::fmt::Display { s.0.len() }\nfn g<'a>(s: &Foo<'a>) -> impl std::fmt::Display { s.0[0] }\nfn main() {}\n", 2021), vec![]);
}

/// unused_mut under `#![deny(unused_mut)]` (nll/issue-61424.rs, nll/capture-mut-ref.rs,
/// lint/unused/unused-mut-warning-captured-var.rs): a `let mut` that nothing needs mutable. Not a second assignment of
/// `let mut x;` that is assigned once, not a `move` closure that writes through the `&mut` it holds; and what needs it:
/// `&mut`, `+=`, a write of a part, a second assignment, a closure that mutates it, an array's methods
#[test]
fn part15_unused_mut() {
    let d = check("#![deny(unused_mut)]\nfn main() {\n    let mut x;\n    x = String::new();\n    println!(\"{}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("does not need to be mutable"), "{d:?}");
    let d = check("#![deny(unused_mut)]\npub fn f() {\n    let mut x = &mut 0;\n    let _ = move || {\n        *x = 1;\n    };\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    let d = check("#![forbid(unused_mut)]\nfn main() {\n    let mut x = 1;\n    (move || { println!(\"{}\", x); })();\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("#![deny(unused_mut)]\nuse std::collections::HashMap;\nuse std::fmt::Write as _;\nstruct P { n: u32 }\nimpl P { fn inc(&mut self) { self.n += 1; } }\nfn take(_: &mut [u8]) {}\nfn main() {\n    let mut v = vec![]; v.push(1);\n    let mut i = 0; while i < 3 { i += 1; }\n    let mut x; let mut k = 0; loop { x = 1; k += 1; if k > 2 { break; } } let _ = x;\n    let mut it = v.iter(); it.next();\n    let mut s = String::new(); s += \"a\"; s.push_str(\"b\"); write!(s, \"{}\", 1).unwrap();\n    let mut a = [0; 3]; a[1] = 2;\n    let mut t = (1, 2); t.0 = 3;\n    let mut y = 0; let mut c = || y += 1; c();\n    let mut count = 0; let mut inc = move || { count += 1; count }; inc();\n    let mut b = Box::new(1); *b = 2;\n    let mut vv = vec![0]; let mut r = &mut vv; r.push(2); let mut w = vec![0]; r = &mut w; r.push(3);\n    let mut z = 0; let zz = &mut z; *zz += 1;\n    let mut v2 = vec![1]; for e in v2.iter_mut() { *e += 1; }\n    let mut v3 = vec![1]; for e in &mut v3 { *e += 1; }\n    let mut p = P { n: 0 }; p.inc();\n    let mut rng = 0..3; while let Some(_) = rng.next() {}\n    let mut h = HashMap::new(); h.insert(1, 2); *h.entry(1).or_insert(0) += 1;\n    let mut buf = [0u8; 4]; buf.copy_from_slice(&[1, 2, 3, 4]);\n    let mut arr = [3, 2, 1]; arr.sort(); arr.reverse(); arr.swap(0, 1);\n    let mut arr2 = [1u8, 2]; take(&mut arr2);\n    let mut ve: Vec<u8> = vec![]; writeln!(&mut s, \"x\").unwrap(); ve.extend([1]);\n    let mut m = 5; m = 6; let _ = m;\n    let mut q = (vec![1], 2); q.0.push(3);\n    let mut o = Some(vec![1]); if let Some(ref mut l) = o { l.push(1); }\n    let mut o2 = Some(1); o2.take(); o2.replace(3);\n    let mut aa = 1; let mut bb = 2; std::mem::swap(&mut aa, &mut bb);\n    let mut st = String::from(\"x\"); st.clear(); st.truncate(0);\n    let mut sl = [1u8, 2, 3]; sl[..2].copy_from_slice(&[5, 6]);\n    let mut nested = vec![vec![1]]; nested[0].push(2);\n    let mut cl = vec![1]; let f = |x: u8| x; cl.retain(|&e| f(e) > 0);\n    let _ = (v, i, s, a, t, b, p, h, buf, arr, arr2, ve, q, o, o2, aa, bb, st, sl, nested, cl);\n}\n"), vec![]);
    assert_eq!(check("#![deny(unused_mut)]\nfn main() {\n    let mut a = [3, 2, 1]; a.swap(0, 1);\n    let mut b = [1, 2]; if let Some(x) = b.get_mut(0) { *x = 5; }\n\n\n    let mut e = [1, 2]; for x in e.iter_mut() { *x += 1; }\n    let mut f = [1, 2]; let _p = f.as_mut_ptr();\n    let mut g = [1, 2, 3, 4]; let (_l, _r) = g.split_at_mut(2);\n    let mut h = [1, 2]; for x in &mut h { *x += 1; }\n    let mut i = [1u8, 2]; i.fill(0);\n    let mut j = [[0u8; 2]; 2]; j[0][1] = 3;\n    let mut k = [1, 2]; k.iter_mut().for_each(|x| *x += 1);\n    let mut l = vec![1, 2]; l.swap(0, 1); l.iter_mut().for_each(|x| *x += 1);\n    let mut m = [1, 2]; m.chunks_mut(1).for_each(|c| c[0] = 0);\n    let _ = (a, b, e, f, h, i, j, k, l, m);\n}\n"), vec![]);
    // (an allow anywhere turns it off; no deny, no check)
    assert_eq!(check("#![deny(unused_mut)]\nfn main() {\n    #[allow(unused_mut)]\n    let mut x = 1;\n    let _ = x;\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let mut x = 1;\n    let _ = x;\n}\n"), vec![]);
}

/// Edition 2024: a block's tail temporaries go away at the end of the block (lifetimes/tail-expr-in-nested-expr.rs):
/// `{ String::new().as_str() }.len()` and `let x = { String::new().as_str() };` used after are E0716. A block whose
/// value holds no borrow of them is accepted; in 2021 `{ .. }.len()` is accepted (they live to the statement's end)
#[test]
fn part15_tail_temporaries_2024() {
    for src in ["fn main() {\n    let _ = { String::new().as_str() }.len();\n}\n", "fn main() {\n    let x = { String::new().as_str() };\n    let _ = x.len();\n}\n"] {
        let d = check_ed(src, 2024);
        assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0716"), "{src}\n{d:?}");
    }
    assert_eq!(check_ed("fn main() {\n    let _ = { String::new().as_str() }.len();\n}\n", 2021), vec![]);
    assert_eq!(check_ed("use std::cell::RefCell;\nfn a(v: &Vec<u8>) -> usize { { v.iter().count() } }\nfn b() -> usize { let n = { vec![1u8].iter().count() }; n }\nfn c() -> usize { let s = { String::from(\"ab\").as_str().len() }; s }\nfn d(c: &RefCell<Vec<u8>>) -> usize { let n = { c.borrow().len() }; n }\nfn e() -> String { let s = { String::from(\"x\").as_str().to_string() }; s }\nfn f(m: &std::collections::HashMap<u8, String>) -> usize { let n = { m.get(&1).map(|s| s.len()).unwrap_or(0) }; n }\nfn g() -> usize { let x = { let s = String::new(); s.len() }; x }\nfn main() { let _ = (a(&vec![]), b(), c(), e(), g()); }\n", 2024), vec![]);
}

/// From the third review of #69: a closure's call that needs `T: 'static` takes it from `T: 'a` with `'a: 'static`,
/// and from a supertrait whose `Self` must be 'static (`trait Derived: Base`, `trait Base: 'static`); a T in the type
/// argument (`needs_static::<Option<T>>()`) needs it too (E0310)
#[test]
fn part14_review2() {
    assert_eq!(check("fn needs_static<T: 'static>() {}\nfn f<'a, T>()\nwhere\n    T: 'a,\n    'a: 'static,\n{\n    let c = || needs_static::<T>();\n    c();\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("fn needs_static<T: 'static>() {}\ntrait Base: 'static {}\ntrait Derived: Base {}\nfn f<T: Derived>() {\n    let c = || needs_static::<T>();\n    c();\n}\nfn main() {}\n"), vec![]);
    let d = check("fn needs_static<T: 'static>() {}\nfn f<T>() {\n    let c = || needs_static::<Option<T>>();\n    c();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0310"), "{d:?}");
    assert_eq!(check("fn needs_static<T: 'static>() {}\nfn f<T: 'static>() {\n    let c = || needs_static::<Option<Box<T>>>();\n    c();\n}\nfn main() {}\n"), vec![]);
    // (a block argument whose value is such a local reserves the receiver too: `v.ext({ w })` is E0502)
    let d = check("struct V;\nimpl V {\n    fn ext(&mut self, _: &V) {}\n}\nfn main() {\n    let mut v = V;\n    let w = &v;\n    v.ext({ w });\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("cannot borrow `v` as mutable"), "{d:?}");
    assert_eq!(check("struct V;\nimpl V {\n    fn ext(&mut self, _: &V) {}\n}\nfn main() {\n    let mut v = V;\n    let u = V;\n    let w = &u;\n    v.ext({ w });\n    v.ext({ let x = &u; x });\n}\n"), vec![]);
}

/// From the review of #69: a parameter's reference bound to a local (`let y = x;`) is still captured by a no-capture
/// `impl Trait` (E0700); a parameter is 'static through outlives bounds (`'a: 'b, 'b: 'static`) and with an ADT of no
/// lifetime (`&'static String`); `_: &'static T` implies `T: 'static` for a closure's call
#[test]
fn part14_review() {
    let d = check("use std::fmt::Display;\nfn f(x: &u8) -> impl Display {\n    let y = x;\n    y\n}\nfn g(x: &[u8]) -> impl Iterator<Item = u8> {\n    let y = x;\n    y.iter().copied()\n}\nfn main() {}\n");
    assert!(d.iter().any(|x| x.0 == 4) && d.iter().any(|x| x.0 == 8) && d.iter().all(|x| x.0 == 4 || x.0 == 8), "{d:?}");
    assert_eq!(check("fn f<'a: 'b, 'b: 'static>(x: &'a u8) -> impl std::fmt::Display {\n    x\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("fn f(x: &'static String) -> impl std::fmt::Display {\n    x\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("fn needs_static<T: 'static>() {}\nfn f<T>(_: &'static T) {\n    let c = || needs_static::<T>();\n    c();\n}\nfn main() {}\n"), vec![]);
}

/// From the review of #71: `for` and its `<` apart (a line break, spaces) is a binder too; a binding the lowering makes
/// (`#sl0`) is not checked for unused_mut; an array's method that only reads it (`a.len()`) does not need it `mut`, nor
/// a method of a slice through a `&mut` binding (`s.sort()`)
#[test]
fn part15_review() {
    assert_eq!(check("fn f(_x: Box<dyn for\n<'a> Fn(&'a u8)>) {}\nfn g(_x: Box<dyn for  <'b> Fn(&'b u8)>) {}\nfn main() {\n    f(Box::new(|_| {}));\n    g(Box::new(|_| {}));\n}\n"), vec![]);
    assert_eq!(check("#![deny(unused_mut)]\nstruct Foo<T> { value: T }\nstatic X: u32 = 5;\nfn main() {\n    let Foo { value: &n } = Foo::<&'static u32> { value: &X };\n    println!(\"{}\", n);\n}\n"), vec![]);
    let d = check("#![deny(unused_mut)]\nfn main() {\n    let mut a = [1, 2];\n    println!(\"{}\", a.len());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("unused_mut"), "{d:?}");
    let d = check("#![deny(unused_mut)]\nfn main() {\n    let mut a = [3, 1, 2];\n    let mut s: &mut [i32] = &mut a;\n    s.sort();\n    println!(\"{:?}\", a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`s`"), "{d:?}");
    // (the second round: a `&mut self` method of the program's on an array takes it `&mut` (it was a type mismatch):
    // it needs the array `mut` (E0596 without), and so it is not unused_mut's)
    let tr = "trait Touch {\n    fn touch(&mut self);\n    fn look(&self) -> i32;\n}\nimpl Touch for [i32; 2] {\n    fn touch(&mut self) { self[0] += 1; }\n    fn look(&self) -> i32 { self[0] }\n}\n";
    let d = check(&format!("#![deny(unused_mut)]\n{tr}fn main() {{\n    let mut a = [0, 1];\n    a.touch();\n    let mut b = [0, 1];\n    println!(\"{{}} {{}}\", a.look(), b.look());\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 13 && d[0].1.contains("`b`"), "{d:?}");
    let d = check(&format!("{tr}fn main() {{\n    let a = [0, 1];\n    a.touch();\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("as mutable"), "{d:?}");
    // (the third round: an array of a type not `Copy` is borrowed by such a method, not moved; an `unsafe fn` of the
    // trait is E0133 outside `unsafe`; `#[allow (unused_mut)]` with a space allows it too; and in edition 2024 a block's
    // value that holds a reference into its tail's temporaries (`{ (String::new().as_str(),) }.0`) is E0716)
    assert_eq!(check("trait Touch {\n    fn touch(&mut self);\n    fn look(&self) -> usize;\n}\nimpl Touch for [String; 1] {\n    fn touch(&mut self) { self[0].push('y'); }\n    fn look(&self) -> usize { self[0].len() }\n}\nfn main() {\n    let mut a = [String::from(\"x\")];\n    a.touch();\n    println!(\"{} {}\", a.look(), a.look());\n}\n"), vec![]);
    let d = check("trait U {\n    unsafe fn danger(&self) -> i32;\n}\nimpl U for [i32; 2] {\n    unsafe fn danger(&self) -> i32 { self[0] }\n}\nfn main() {\n    let a = [1, 2];\n    println!(\"{}\", a.danger());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("E0133"), "{d:?}");
    assert_eq!(check("#![deny(unused_mut)]\nfn main() {\n    #[allow (unused_mut)]\n    let mut x = 1;\n    let _ = x;\n}\n"), vec![]);
    let src = "fn main() {\n    let n = { (String::new().as_str(),) }.0.len();\n    println!(\"{}\", n);\n}\n";
    let d = check_ed(src, 2024);
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check_ed(src, 2021), vec![]);
    // (the fourth round: such a `&self` method borrows the array, which its result holds (E0505 when the array is
    // moved while it is used); and `allow (unused_mut)` in a comment allows nothing)
    let d = check("trait Head {\n    fn head(&self) -> &String;\n}\nimpl Head for [String; 1] {\n    fn head(&self) -> &String { &self[0] }\n}\nfn main() {\n    let a = [String::from(\"x\")];\n    let r = a.head();\n    drop(a);\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("because it is borrowed"), "{d:?}");
    let d = check("#![deny(unused_mut)]\n// we allow (unused_mut) nowhere\nfn main() {\n    let mut x = 1;\n    let _ = x;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("unused_mut"), "{d:?}");
}

/// `&*b` of a `Box<dyn Tr>` / `Box<[T]>` / `Box<str>` borrows what the box owns, as of a `Box<T>`: moving b while it
/// lives is E0505, and returning it in a `Box<dyn X>` is E0515 (regions/regions-close-object-into-object-*.rs)
#[test]
fn part16_unsized_box_reborrow() {
    let d = check("trait A {}\nfn f(v: Box<dyn A>) {\n    let r = &*v;\n    drop(v);\n    let _ = r;\n}\nfn g(v: Box<[u8]>) {\n    let r = &*v;\n    drop(v);\n    let _ = r;\n}\nfn main() {}\n");
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert!(lines == vec![4, 9] && d.iter().all(|x| x.1.contains("because it is borrowed")), "{d:?}");
    let d = check("trait A {}\nstruct B<'a>(&'a (dyn A + 'a));\ntrait X {}\nimpl<'a> X for B<'a> {}\nfn f(v: Box<dyn A>) -> Box<dyn X> {\n    Box::new(B(&*v))\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
    // (`&mut` through a method's auto-ref: `b.iter_mut()` of a box not declared `mut`, `self.0.sort()` through `&self`
    // (E0596), at the receiver)
    let d = check("struct E(Box<[u8]>);\nimpl E {\n    fn g(&self) {\n        self.0.sort();\n    }\n}\nfn h(b: Box<[u8]>) -> usize {\n    b.iter_mut().count()\n}\nfn main() {}\n");
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert!(lines == vec![4, 8] && d.iter().all(|x| x.1.contains("as mutable")), "{d:?}");
    // (what is fine: the borrow ends before the move, a `&mut *b` of a `mut` box, a box of a `&'static`)
    assert_eq!(check("trait A { fn n(&self) -> u8; }\nimpl A for u8 { fn n(&self) -> u8 { *self } }\nfn f(v: Box<dyn A>) -> u8 {\n    let r = &*v;\n    let n = r.n();\n    drop(v);\n    n\n}\nfn g(mut v: Box<[u8]>) -> u8 {\n    let r = &mut *v;\n    r[0] = 1;\n    v[0]\n}\nfn h(v: Box<&'static str>) -> &'static str {\n    *v\n}\nfn main() {\n    println!(\"{} {} {}\", f(Box::new(3u8)), g(vec![0u8].into_boxed_slice()), h(Box::new(\"x\")));\n}\n"), vec![]);
}

/// `let ref x = e;` binds a reference to e's value (its type is `&T`, as an element of `[x]` too), and a temporary e
/// the `let` extends goes away with the block's locals: returning `x` of `let ref mut x = 1234543;` is E0515
/// (nll/return-ref-mut-issue-46557.rs), and `r = z;` of `let ref z = f();` in an inner block used after is E0716
#[test]
fn part16_let_ref_temporaries() {
    let d = check("fn g() -> &'static mut u32 {\n    let ref mut x = 1234543;\n    x\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0515"), "{d:?}");
    let d = check("fn f() -> u32 { 3 }\nfn main() {\n    let ref mut x = 1234543;\n    *x += 1;\n    let ref y = f();\n    let r;\n    {\n        let ref z = f();\n        r = z;\n    }\n    println!(\"{} {} {}\", x, y, r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("E0716"), "{d:?}");
    assert_eq!(check("fn h() -> &'static u32 {\n    let x = &(5u32 + 1);\n    x\n}\nfn k() -> &'static u32 {\n    let ref x = 5u32;\n    x\n}\nfn main() {\n    let ref init = 0i32;\n    let a: &i32 = init;\n    let out = [init];\n    println!(\"{} {:?} {} {}\", a, out, h(), k());\n}\n"), vec![]);
}

/// A call's `&mut place` argument whose referent shares a lifetime or a type parameter with another argument stores
/// what that argument borrows (`push(&x, &mut v)` of `fn push<'a>(r: &'a i32, v: &mut Vec<&'a i32>)`): `x = 2;` while
/// v is used is E0506 (borrowck/cannot-assign-borrowed-ref-in-slice.rs)
#[test]
fn part16_mut_argument_flows() {
    let d = check("fn push<'a>(r: &'a i32, v: &mut Vec<&'a i32>) { v.push(r) }\nfn save<'a>(r: &'a i32, to: &mut [&'a i32]) { to[0] = r; }\nfn put<T>(a: T, v: &mut Vec<T>) { v.push(a) }\nfn a() {\n    let mut v = vec![];\n    let mut x = 1;\n    push(&x, &mut v);\n    x = 2;\n    println!(\"{:?} {}\", v, x);\n}\nfn b() {\n    let init = 0i32;\n    let mut x = 1;\n    let mut out = [&init];\n    save(&x, &mut out);\n    x = 3;\n    println!(\"{:?} {}\", out, x);\n}\nfn c() {\n    let mut v = vec![];\n    let mut x = 1;\n    put(&x, &mut v);\n    x = 2;\n    println!(\"{:?} {}\", v, x);\n}\nfn main() { a(); b(); c(); }\n");
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert!(lines == vec![8, 16, 23] && d.iter().all(|x| x.1.contains("because it is borrowed")), "{d:?}");
    // (not through an elided or another lifetime, nor after the borrower's last use; behind a reference, what the
    // referent holds: `swap(&mut values, &mut x.values)` stores no loan of values in x (borrowck/borrowck-mut-uniq.rs))
    assert_eq!(check("struct Ints { values: Vec<isize> }\nfn add_int(x: &mut Ints, v: isize) {\n    let mut values = Vec::new();\n    std::mem::swap(&mut values, &mut x.values);\n    values.push(v);\n    std::mem::swap(&mut values, &mut x.values);\n}\nfn main() {\n    let mut i = Ints { values: vec![] };\n    add_int(&mut i, 1);\n    println!(\"{}\", i.values.len());\n}\n"), vec![]);
    let d = check("fn main() {\n    let mut x = 1;\n    let k = 0;\n    let mut a = &k;\n    let mut b = &x;\n    std::mem::swap(&mut a, &mut b);\n    x = 2;\n    println!(\"{} {}\", a, b);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
    assert_eq!(check("fn f(_a: &u8, _v: &mut Vec<&u8>) {}\nfn g<'a, 'b>(_a: &'a u8, _v: &mut Vec<&'b u8>) {}\nfn push<'a>(r: &'a u8, v: &mut Vec<&'a u8>) { v.push(r) }\nfn main() {\n    let k = 0u8;\n    let mut v: Vec<&u8> = vec![&k];\n    let mut x = 1u8;\n    f(&x, &mut v);\n    g(&x, &mut v);\n    x = 2;\n    let mut w = vec![];\n    push(&x, &mut w);\n    println!(\"{:?} {:?}\", v, w);\n    x = 3;\n    println!(\"{}\", x);\n}\n"), vec![]);
}

/// A call through a closure bound whose result borrows an argument by the bound's lifetimes holds that argument's loans:
/// `let y = f(&x); x = 5;` with `F: Fn(&isize) -> &isize` is E0506 (higher-ranked/trait-bounds/hrtb-identity-fn-borrows.rs
/// has the same shape through a trait of its own). Not a result of no reference, a `'static` one, nor one tied to
/// another argument
#[test]
fn part16_fn_bound_results() {
    let d = check("fn g<F: Fn(&isize) -> &isize>(f: F) {\n    let mut x = 3;\n    let y = f(&x);\n    x = 5;\n    drop(y);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("because it is borrowed"), "{d:?}");
    assert_eq!(check("fn g1<F: Fn(&isize) -> isize>(f: F) {\n    let mut x = 3;\n    let y = f(&x);\n    x = 5;\n    drop(y);\n}\nfn g2<F: for<'a> Fn(&'a isize, &isize) -> &'a isize>(f: F) {\n    let mut x = 3;\n    let z = 4;\n    let y = f(&z, &x);\n    x = 5;\n    drop(y);\n}\nfn g3<F: Fn(&isize) -> &'static isize>(f: F) {\n    let mut x = 3;\n    let y = f(&x);\n    x = 5;\n    drop(y);\n}\nfn g4<F: Fn(&isize) -> &isize>(f: F) {\n    let mut x = 3;\n    f(&x);\n    x = 5;\n    drop(x);\n}\nfn main() {}\n"), vec![]);
}

/// A view of a str / slice (`s.chars()`, `s.split(',')`) holds what the receiver does: `v0.chars()` returned as an
/// `impl Iterator<Item = char>` that captures no lifetime is E0700 (lifetimes/issue-105227.rs), and `t.chars()` of
/// `t: &str = &s` kept while `s.push('c')` is E0502
#[test]
fn part16_str_views() {
    let d = check("fn c1(v0: &str, v1: &str) -> impl Iterator<Item = char> {\n    v0.chars().chain(v1.chars())\n}\nfn c2(v0: &str) -> impl Iterator<Item = char> {\n    v0.chars()\n}\nfn main() {}\n");
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert!(lines == vec![2, 5] && d.iter().all(|x| x.1.contains("E0700")), "{d:?}");
    let d = check("fn main() {\n    let mut s = String::from(\"ab\");\n    let t: &str = &s;\n    let it = t.chars();\n    s.push('c');\n    println!(\"{}\", it.count());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
    assert_eq!(check("fn main() {\n    let mut s = String::from(\"ab\");\n    let n = s.as_str().chars().count();\n    s.push('x');\n    let w: Vec<&str> = s.split(',').collect();\n    println!(\"{} {:?}\", n, w);\n    let v = vec![1u8, 2];\n    let sl: &[u8] = &v;\n    let c: Vec<u8> = sl.iter().copied().collect();\n    drop(v);\n    println!(\"{:?}\", c);\n}\n"), vec![]);
}

/// Before edition 2024, a block's value that a statement discards (`{ let t1 = D(1); D("o").next(&t1) };`) is dropped at
/// the statement's end, after the block's locals: when its `Drop` may see a borrow of one, that local does not live long
/// enough (E0597, nll/issue-54382-use-span-of-tail-of-block.rs), also through an inner block. Not a value that borrows
/// none of them, nor one with no `Drop`
#[test]
fn part16_discarded_block_values() {
    let pre = "#[derive(Debug)]\nstruct D<T: std::fmt::Debug>(T);\nimpl<T: std::fmt::Debug> Drop for D<T> {\n    fn drop(&mut self) {\n        println!(\"dropping {:?}\", self);\n    }\n}\nimpl<T: std::fmt::Debug> D<T> {\n    fn next<U: std::fmt::Debug>(&self, o: U) -> D<U> { D(o) }\n}\n";
    let d = check(&format!("{pre}fn a() {{\n    {{\n        let t1 = D(1);\n        D(\"other\").next(&t1)\n    }};\n}}\nfn b() {{\n    {{\n        let t2 = D(2);\n        {{\n            D(\"other\").next(&t2)\n        }}\n    }};\n}}\nfn main() {{ a(); b(); }}\n"));
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert!(lines == vec![14, 21] && d.iter().all(|x| x.1.contains("does not live long enough")), "{d:?}");
    assert_eq!(check(&format!("{pre}struct P<'a>(&'a u8);\nfn main() {{\n    let k = D(0);\n    {{\n        let t1 = D(1);\n        D(\"o\").next(&k)\n    }};\n    {{\n        let t2 = 3u8;\n        P(&t2)\n    }};\n    {{\n        let t3 = D(3);\n        D(\"o\").next(5)\n    }};\n}}\n")), vec![]);
}

/// `&a` of a reference `a: &T` (or `&&T`) where a `&T` is expected is a deref coercion: the pointer a holds, a reborrow
/// of `*a`, not a borrow of the local a. As a result (`fn f(a: &i32) -> &i32 { &a }`, also in an `if`'s branches) it
/// was a type mismatch, and through a `let` or an argument (`g(&a)`) a false E0515. What a holds is still followed:
/// `let a = &x; let b = &a; &b` returned is E0515 of x
#[test]
fn part16_deref_coercion() {
    assert_eq!(check("fn f1(a: &i32) -> &i32 {\n    &a\n}\nfn f2<'x>(a: &'x i32, b: &'x i32) -> &'x i32 {\n    if *a < *b { &a } else { &b }\n}\nfn f3(a: &i32) -> &i32 {\n    let r: &i32 = &a;\n    r\n}\nfn g(x: &i32) -> &i32 {\n    x\n}\nfn f4(a: &i32) -> &i32 {\n    g(&a)\n}\nfn f5<'x>(a: &'x i32) -> &'x i32 {\n    let b = &a;\n    &b\n}\nfn h(x: &mut i32) {\n    *x += 1;\n}\nfn f6(mut a: &mut i32) {\n    h(&mut a);\n}\nfn main() {\n    let (x, y) = (1, 2);\n    let mut z = 3;\n    println!(\"{} {} {} {} {}\", f1(&x), f2(&x, &y), f3(&x), f4(&x), f5(&x));\n    f6(&mut z);\n}\n"), vec![]);
    // (`&mut a` borrows a mutably: E0596 when a is not `mut` (did_you_mean/issue-37139.rs), and what it reborrows
    // through it cannot be returned)
    let d = check("fn h(x: &mut i32) {\n    *x += 1;\n}\nfn main() {\n    let mut v = 1;\n    let ref mut x = v;\n    h(&mut x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("not declared as mutable"), "{d:?}");
    let d = check("fn f() -> &'static i32 {\n    let x = 1;\n    let a = &x;\n    let b = &a;\n    &b\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("`x`"), "{d:?}");
    let d = check("fn main() {\n    let mut x = 1;\n    let mut a = &mut x;\n    let r: &mut i32 = &mut a;\n    let s = &x;\n    *r = 2;\n    println!(\"{}\", s);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
}

/// A guard of the prelude (`c.borrow()`'s `Ref`, a `MutexGuard`) releases what it borrows when it is dropped: one made
/// in a block's tail (`y.borrow().clone()`, `*a.borrow() + 1`), which lives to the end of the enclosing statement
/// before edition 2024, makes the block's local it borrows not live long enough (E0597,
/// span/issue-23338-locals-die-before-temps-of-body.rs, span/destructor-restrictions.rs). Not one made in a statement
#[test]
fn part16_guard_tail_temporaries() {
    let d = check("use std::cell::RefCell;\nfn foo(x: RefCell<String>) -> String {\n    let ret = {\n        let y = x;\n        y.borrow().clone()\n    };\n    ret\n}\nfn main() {\n    let b = {\n        let a = Box::new(RefCell::new(4));\n        *a.borrow() + 1\n    };\n    println!(\"{} {}\", b, foo(RefCell::new(String::new())));\n}\n");
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert!(lines == vec![5, 12] && d.iter().all(|x| x.1.contains("does not live long enough")), "{d:?}");
    assert_eq!(check("use std::cell::RefCell;\nfn main() {\n    let c = RefCell::new(vec![1]);\n    let n = c.borrow().len();\n    let g = c.borrow();\n    let m = g[0];\n    drop(g);\n    c.borrow_mut().push(2);\n    let t = {\n        let d = RefCell::new(5);\n        let v = *d.borrow();\n        v\n    };\n    println!(\"{} {} {}\", n, m, t);\n}\n"), vec![]);
}

#[test]
fn mutable_method_on_a_field_behind_pin_borrows_the_pin() {
    let source = |param: &str| format!("#![deny(unused_mut)]\nuse std::pin::Pin;\nstruct Counter(u8);\nimpl Counter {{ fn next(&mut self) {{ self.0 += 1; }} }}\nstruct Wrap<'a>(&'a mut Counter);\nfn advance({param}) {{\n    pin.0.next();\n}}\nfn main() {{}}\n");
    assert!(check(&source("mut pin: Pin<&mut Wrap<'_>>")).is_empty());
    let d = check(&source("pin: Pin<&mut Wrap<'_>>"));
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot borrow `pin` as mutable"), "{d:?}");
    let d = check(&source("pin: Pin<&Wrap<'_>>"));
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0596"), "{d:?}");
}

#[test]
fn drain_borrows_the_mutex_guard() {
    for receiver in ["mutex.lock().unwrap()", "(*mutex.lock().unwrap())"] {
        let d = check(&format!("use std::sync::Mutex;\nfn main() {{\n    let mutex = Mutex::new(vec![1u8]);\n    let drain = {receiver}.drain(..);\n    let _count = drain.count();\n}}\n"));
        assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0716"), "{receiver}: {d:?}");
    }
    assert!(check("use std::sync::Mutex;\nfn main() {\n    let mutex = Mutex::new(vec![1u8]);\n    let mut guard = mutex.lock().unwrap();\n    let drain = guard.drain(..);\n    let _count = drain.count();\n}\n").is_empty());
}

/// A block's value that holds what one of its locals holds (`{ let x = 1; let y = &x; y }`, or a call's result through
/// a local, `f(a, b)` of `let f = &shorten_lifetime;`, nll/promoted-bounds.rs) used after the block: x does not live
/// long enough (E0597). It was checked only when a `let` took a tail that borrowed directly (`{ let x = 1; &x }`), as
/// the block's names are gone after it. Not a value that holds nothing of the block's (`{ let y = &outer; y }`)
#[test]
fn part16_block_values_through_locals() {
    let d = check("fn a() {\n    let r = { let x = 1; let y = &x; y };\n    println!(\"{}\", r);\n}\nfn s<'a, 'b, 'm>(a: &'a i32, b: &'b i32) -> &'m i32\nwhere\n    'a: 'm,\n    'b: 'm,\n{\n    if *a < *b { &a } else { &b }\n}\nfn b() {\n    let f = &s;\n    let a = &5;\n    let p = {\n        let l = 3;\n        let b = &l;\n        let c = f(a, b);\n        c\n    };\n    println!(\"{}\", p);\n}\nfn main() { a(); b(); }\n");
    let lines: Vec<usize> = d.iter().map(|x| x.0).collect();
    assert!(lines == vec![2, 17] && d.iter().all(|x| x.1.contains("does not live long enough")), "{d:?}");
    // (also where the value is used other than by a `let`: a match's scrutinee (span/issue-40157.rs); not by a
    // statement that discards it)
    let d = check("fn main() {\n    let n = match { let foo = vec![1, 2]; foo.get(1) } { x => x };\n    println!(\"{:?}\", n);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("`foo` does not live long enough"), "{d:?}");
    assert_eq!(check("fn main() {\n    let outer = 1;\n    { let x = 1; let y = &x; y };\n    let n = match { let v = vec![1]; v.len() } { k => k };\n    let m = match { let y = &outer; y } { k => *k };\n    println!(\"{} {}\", n, m);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let outer = 5;\n    let n = { let s = String::from(\"a\"); s.len() };\n    let r = { let y = &outer; y };\n    let v = vec![1, 2];\n    let w = { let it = &v; it.len() };\n    let z: &i32 = { let q = &v; &q[0] };\n    let t = { let k = (1, &outer); k };\n    println!(\"{} {} {} {} {:?}\", n, r, w, z, t);\n}\n"), vec![]);
}

/// A call's argument of a type parameter that outlives a lifetime the result names may be held by the result:
/// `scoped(|| { let _z = y; })` of `fn scoped<'a, F: Fn() + Send + 'a>(f: F) -> Guard<'a>`, a block's value used after
/// the block, holds what the closure holds (span/send-is-not-static-ensures-scoping.rs, E0597)
#[test]
fn part16_type_parameter_arguments() {
    let g = "struct Guard<'a> {\n    f: Box<dyn Fn() + Send + 'a>,\n}\nfn scoped<'a, F: Fn() + Send + 'a>(f: F) -> Guard<'a> {\n    Guard { f: Box::new(f) }\n}\nimpl<'a> Guard<'a> {\n    fn join(self) {}\n}\n";
    let d = check(&format!("{g}fn main() {{\n    let bad = {{\n        let x = 1;\n        let y = &x;\n        scoped(|| {{\n            let _z = y;\n        }})\n    }};\n    bad.join();\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 13 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    assert_eq!(check("struct G<'a> {\n    f: Box<dyn Fn() + 'a>,\n}\nfn scoped<'a, F: Fn() + 'a>(f: F) -> G<'a> {\n    G { f: Box::new(f) }\n}\nfn keep<T: Clone>(t: T) -> Vec<T> {\n    vec![t]\n}\nfn main() {\n    let x = 1;\n    let g = scoped(|| println!(\"{}\", x));\n    (g.f)();\n    let v = { let s = String::from(\"a\"); keep(s.len()) };\n    println!(\"{:?}\", v);\n}\n"), vec![]);
}

/// A borrow of a place in a temporary (`&f().0`, `&x.borrow().1`, `&v.clone()[0]`, `&f().0[..]`, a `&mut` field
/// reborrowed through a guard where a `&mut` is annotated): the temporary goes away at the end of the statement unless
/// the `let` extends it (E0716). Not through a reference the temporary is (`&v.iter().next().unwrap().1`)
#[test]
fn part16_temporary_places() {
    temp_error("fn mk() -> (i32, i32) {\n    (0, 1)\n}\nfn main() {\n    let v;\n    v = &mk().1;\n    println!(\"{}\", v);\n}\n", 6);
    temp_error("use std::cell::RefCell;\nfn id<T>(t: T) -> T {\n    t\n}\nfn main() {\n    let x = RefCell::new((0, 1));\n    let v: &i32 = id(&x.borrow().1);\n    println!(\"{}\", v);\n}\n", 7);
    temp_error("fn main() {\n    let x = vec![(0, 1)];\n    let v;\n    v = &x.clone()[0].1;\n    println!(\"{:?}\", v);\n}\n", 4);
    temp_error("fn main() {\n    let v;\n    v = &Box::new((0, 1)).1;\n    println!(\"{:?}\", v);\n}\n", 3);
    temp_error("fn mk() -> (String, i32) {\n    (String::new(), 1)\n}\nfn main() {\n    let v: &str;\n    v = &mk().0[..];\n    println!(\"{:?}\", v);\n}\n", 6);
    temp_error("use std::cell::RefCell;\nfn main() {\n    let mut r = 0;\n    let x = RefCell::new((&mut r, 0));\n    let val: &mut i32 = x.borrow_mut().0;\n    println!(\"{}\", val);\n}\n", 5);
    assert_eq!(check("use std::cell::RefCell;\nfn main() {\n    let x = RefCell::new((0, 1));\n    let v = &x.borrow().1;\n    println!(\"{}\", v);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let x = vec![(0, 1)];\n    let v = &x.clone()[0].1;\n    println!(\"{:?}\", v);\n}\n"), vec![]);
    assert_eq!(check("static P: (i32, i32) = (0, 1);\nfn mk() -> &'static (i32, i32) {\n    &P\n}\nfn main() {\n    let v;\n    v = &mk().1;\n    println!(\"{}\", v);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let x = vec![(0, 1)];\n    let v;\n    v = &x.iter().next().unwrap().1;\n    println!(\"{:?}\", v);\n}\n"), vec![]);
    assert_eq!(check("fn mk() -> (i32, i32) {\n    (0, 1)\n}\nfn main() {\n    let v;\n    v = &mk().1;\n    let _ = 0;\n}\n"), vec![]);
    assert_eq!(check("use std::cell::RefCell;\nfn main() {\n    let mut r = 0;\n    let x = RefCell::new((&mut r, 0));\n    let val: &mut i32 = &mut *x.borrow_mut().0;\n    *val = 2;\n}\n"), vec![]);
}

/// A returned `match`'s arm after the first whose value flows out as it is (not a block, an `if` or a constructor's
/// call) is reported at the match, as rustc's blame does (regions/regions-free-region-ordering-incorrect.rs); the
/// first arm, an `if`'s branches and what an arm makes are reported where they are
#[test]
fn part16_match_arm_returns() {
    one_error("fn f<'a, 'b>(c: bool, x: &'a i32, y: &'b i32) -> &'b i32 {\n    if c {\n        y\n    } else {\n        x\n    }\n}\nfn main() {}\n", 5);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> &'b i32 {\n    match c {\n        Some(_) => y,\n        None => x,\n    }\n}\nfn main() {}\n", 2);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> &'b i32 {\n    let _ = 1;\n    {\n        match c {\n            Some(_) => y,\n            None => x,\n        }\n    }\n}\nfn main() {}\n", 4);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> &'b i32 {\n    return match c {\n        Some(_) => y,\n        None => x,\n    };\n}\nfn main() {}\n", 2);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> &'b i32 {\n    match c {\n        Some(_) => y,\n        None => {\n            x\n        }\n    }\n}\nfn main() {}\n", 5);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> &'b i32 {\n    match c {\n        Some(_) => x,\n        None => y,\n    }\n}\nfn main() {}\n", 3);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> &'b i32 {\n    match c {\n        Some(0) => return y,\n        Some(_) => x,\n        None => y,\n    }\n}\nfn main() {}\n", 2);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a (i32, i32), y: &'b i32) -> &'b i32 {\n    match c {\n        Some(0) => y,\n        _ => if true { x.0.max(0); &x.1 } else { y },\n    }\n}\nfn main() {}\n", 4);
    one_error("fn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> Option<&'b i32> {\n    match c {\n        Some(0) => Some(y),\n        _ => Some(x),\n    }\n}\nfn main() {}\n", 4);
    one_error("fn id<T>(t: T) -> T { t }\nfn f<'a, 'b>(c: Option<i32>, x: &'a i32, y: &'b i32) -> &'b i32 {\n    match c {\n        Some(0) => y,\n        _ => id(x),\n    }\n}\nfn main() {}\n", 3);
}

/// From the review of #88: a block in an argument of a block tail's watched call keeps the outer tail's position watches
/// (it removed them: an index out of bounds); a discarded block value is drop-checked in edition 2024 too; a `dyn Fn`
/// call's result holds what it borrows, as a generic bound's; a coerced `&x` through a `&mut` lives no longer than it;
/// and what a local passed holds before a later argument assigns it flows too (both loans, as rustc's region)
#[test]
fn part16_review() {
    let d = check("use std::cell::RefCell;\nfn main() {\n    let c = RefCell::new(vec![1, 2]);\n    let n = {\n        let _d = 1;\n        c.borrow().get({ let e = RefCell::new(0usize); let v = *e.borrow(); v }).copied()\n    };\n    let m = {\n        let _d = 1;\n        c.borrow().get({ let e = RefCell::new(1usize); *e.borrow() }).copied()\n    };\n    println!(\"{:?} {:?}\", n, m);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 10 && d[0].1.contains("`e` does not live long enough"), "{d:?}");
    let d = check_ed("struct D<'a>(&'a i32);\nimpl Drop for D<'_> { fn drop(&mut self) { println!(\"{}\", self.0); } }\nfn main() {\n    { let x = 0; D(&x) };\n}\n", 2024);
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let f: &dyn Fn(&i32) -> &i32 = &|v| v;\n    let mut x = 1;\n    let r = f(&x);\n    x = 2;\n    println!(\"{} {}\", r, x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("because it is borrowed"), "{d:?}");
    let d = check("fn f<'short, 'long>(x: &'short mut &'long mut i32) -> &'long i32 {\n    &x\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("fn put<'a>(r: &'a i32, _u: (), v: &mut Vec<&'a i32>) { v.push(r) }\nfn main() {\n    let k = 1;\n    let mut x = 2;\n    let mut r = &k;\n    let mut v = vec![];\n    put(r, { r = &x; }, &mut v);\n    x = 3;\n    println!(\"{:?} {} {}\", v, r, x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("`x` because it is borrowed"), "{d:?}");
    let d = check("fn put<'a>(r: &'a i32, _u: (), v: &mut Vec<&'a i32>) { v.push(r) }\nfn main() {\n    let mut k = 1;\n    let x = 2;\n    let mut r = &k;\n    let mut v = vec![];\n    put(r, { r = &x; }, &mut v);\n    k = 3;\n    println!(\"{:?} {} {}\", v, r, k);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("`k` because it is borrowed"), "{d:?}");
    assert_eq!(check("fn main() {\n    let f: &dyn Fn(&i32) -> &i32 = &|v| v;\n    let g: &dyn Fn(&i32) -> i32 = &|v| *v;\n    let mut x = 1;\n    let r = f(&x);\n    println!(\"{}\", r);\n    let n = g(&x);\n    x = 2;\n    println!(\"{} {}\", n, x);\n}\n"), vec![]);
    assert_eq!(check("fn f<'a, 'b>(x: &'a &'b i32) -> &'b i32 {\n    &x\n}\nfn g<'a, 'b>(x: &'a mut &'b i32) -> &'b i32 {\n    &x\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check_ed("struct D<'a>(&'a i32);\nimpl Drop for D<'_> { fn drop(&mut self) { println!(\"{}\", self.0); } }\nfn main() {\n    let y = 1;\n    { let x = 0; let _ = x; D(&y) };\n}\n", 2024), vec![]);
    // (the second round: a `let ref` temporary of a block ends with it, also when a holder of the enclosing block's
    // value is pushed after it; a coerced `&x` keeps its loan as long as the lifetime it is annotated with, and through
    // `&mut` links only it lives no longer than x (E0515 when returned))
    let d = check("fn make() -> String { String::from(\"a\") }\nfn main() {\n    let r = { let ref x = make(); x };\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("temporary value dropped while borrowed"), "{d:?}");
    let d = check("fn f<'a>(x: &'a mut i32) {\n    let r: &'a i32 = &x;\n    *x = 2;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("because it is borrowed"), "{d:?}");
    let d = check("fn f(x: &mut i32) {\n    let r: &i32 = &x;\n    println!(\"{}\", r);\n    *x = 2;\n}\nfn g<'a>(x: &'a mut i32) -> &'a i32 {\n    &x\n}\nfn h(v: &mut Vec<i32>) -> usize {\n    let s: &Vec<i32> = &v;\n    let n = s.len();\n    v.push(1);\n    n\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("E0515"), "{d:?}");
    assert_eq!(check("fn make() -> String { String::from(\"a\") }\nfn main() {\n    let r = { let ref x = make(); x.len() };\n    println!(\"{}\", r);\n}\n"), vec![]);
    // (the third round: only a place the function owns is bounded by the coercion's borrow of it; one reached through a
    // reference (`&s.f` of `s: &mut S`, `&*x`) is a reborrow through it)
    assert_eq!(check("struct S<'a> { f: &'a mut i32 }\nfn g<'a>(s: &'a mut S<'a>) -> &'a i32 {\n    &s.f\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("fn g<'a>(x: &'a mut &'a mut i32) -> &'a i32 {\n    &*x\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("struct S<'a> {\n    r: &'a mut i32,\n}\nfn f<'a>(s: &'a S<'a>) -> &'a i32 {\n    &s.r\n}\nfn main() {}\n"), vec![]);
    let d = check("struct S<'a> { f: &'a mut i32 }\nfn g<'a>(s: S<'a>) -> &'a i32 {\n    &s.f\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0515"), "{d:?}");
    // (the fourth: such a reborrow is bounded by the references that reach the place too, as the explicit one)
    for s in ["&'short mut S<'long>", "&'short S<'long>"] {
        let d = check(&format!("struct S<'a> {{ r: &'a mut i32 }}\nfn f<'short, 'long>(s: {s}) -> &'long i32 {{\n    &s.r\n}}\nfn main() {{}}\n"));
        assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("`'short` must outlive `'long`"), "{d:?}");
    }
    assert_eq!(check("struct S<'a> { r: &'a mut i32 }\nfn g<'short, 'long>(s: &'short S<'long>) -> &'short i32 {\n    &s.r\n}\nfn h<'short, 'long: 'short>(s: &'short mut S<'long>) -> &'short i32 {\n    &s.r\n}\nfn main() {}\n"), vec![]);
}

/// `c[i]` of a struct whose `Deref` is to a slice (`type Target = [T]`) is `c.deref()[i]` (`deref_mut` for a
/// `&mut c[i]`): it was "cannot index", and what it borrows is the struct, so a write of another field while it is
/// used is E0506 (borrowck/issue-81365-6.rs); two shared ones and a `&mut` one after them are fine
#[test]
fn part17_index_through_deref() {
    let d = check("use std::ops::Deref;\n\nstruct Container {\n    target: Vec<()>,\n    container_field: bool,\n}\n\nimpl Deref for Container {\n    type Target = [()];\n    fn deref(&self) -> &Self::Target {\n        &self.target\n    }\n}\n\nimpl Container {\n    fn bad_borrow(&mut self) {\n        let first = &self[0];\n        self.container_field = true;\n        first;\n    }\n}\n\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 18 && d[0].1.contains("because it is borrowed"), "{d:?}");
    assert_eq!(check("use std::ops::{Deref, DerefMut};\nstruct C { v: Vec<i32>, s: String }\nimpl Deref for C { type Target = [i32]; fn deref(&self) -> &[i32] { &self.v } }\nimpl DerefMut for C { fn deref_mut(&mut self) -> &mut [i32] { &mut self.v } }\nstruct S(String);\nimpl Deref for S { type Target = str; fn deref(&self) -> &str { &self.0 } }\nfn main() {\n    let mut c = C { v: vec![1, 2, 3], s: String::new() };\n    let a = &c[0];\n    let b = &c[1];\n    println!(\"{} {} {}\", a, b, c[2]);\n    c[1] = 20;\n    let m = &mut c[2];\n    *m += 10;\n    println!(\"{:?} {} {}\", &c[..], c.len(), c.s.len());\n    let r = &mut c;\n    r[0] = 7;\n    println!(\"{}\", r[0] + r[1]);\n}\n"), vec![]);
}

/// A move out of what a raw pointer points to (`let y = *x;` with `x: *const Box<isize>`, `(*x).a`, a pattern of `*x`)
/// is E0507, as rustc's "behind a raw pointer" (borrowck/borrowck-move-from-unsafe-ptr.rs); a copy and a `ref` binding
/// are not
#[test]
fn part17_raw_pointer_moves() {
    let d = check("unsafe fn foo(x: *const Box<isize>) -> Box<isize> {\n    let y = *x;\n    return y;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("behind a raw pointer"), "{d:?}");
    let d = check("struct S { a: String }\nunsafe fn foo(x: *const S) -> String {\n    (*x).a\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("behind a raw pointer"), "{d:?}");
    let d = check("unsafe fn foo(x: *const (i32, String)) -> usize {\n    let (a, s) = *x;\n    a as usize + s.len()\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("behind a raw pointer"), "{d:?}");
    assert_eq!(check("unsafe fn foo(x: *const (i32, i32)) -> i32 {\n    let (a, b) = *x;\n    a + b\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("unsafe fn foo(x: *const (i32, String)) -> usize {\n    let (a, ref s) = *x;\n    a as usize + s.len()\n}\nfn main() {}\n"), vec![]);
}

/// A write through a `*const` pointer (`*ptr = 3`, `(*p).a[1] += 1`) is E0594, as rustc's "behind a `*const`
/// pointer" (borrowck/no-invalid-mut-suggestion-for-raw-pointer-issue-127562.rs); through a `*mut` one, or of a
/// `*const` value itself, it is fine
#[test]
fn part17_const_pointer_writes() {
    let d = check("fn main() {\n    let val = 2;\n    let ptr = &raw const val;\n    unsafe { *ptr = 3; }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("behind a `*const` pointer"), "{d:?}");
    let d = check("struct P { x: i32, a: [i32; 2] }\nunsafe fn f(p: *const P, q: *mut P) {\n    (*q).x = 1;\n    (*q).a[0] += 1;\n    (*p).a[1] += 1;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("behind a `*const` pointer"), "{d:?}");
    assert_eq!(check("unsafe fn f(p: *const i32) -> i32 {\n    let mut v = *p;\n    v += 1;\n    v\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("unsafe fn f(p: *mut *const i32, q: *const i32) {\n    *p = q;\n}\nfn main() {}\n"), vec![]);
}

/// A closure boxed where a `Box<dyn Fn()>` / `Box<dyn FnMut()>` is expected is that kind: its body moving out what it
/// captures by value (`Box::new(|| x)`, `Box::new(move || v)`) is E0507, as where a bound wants it. A `Box<dyn FnOnce()>`
/// may move it
#[test]
fn part17_boxed_fn_closures() {
    let d = check("fn f() -> Box<dyn Fn() -> Box<i32>> {\n    let x = Box::new(0);\n    Box::new(|| x)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("a captured variable in an `Fn` closure"), "{d:?}");
    let d = check("fn f() -> Box<dyn Fn() -> Box<i32>> {\n    let x = Box::new(0);\n    Box::new(move || x)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("a captured variable in an `Fn` closure"), "{d:?}");
    let d = check("fn g() -> Box<dyn FnMut() -> Vec<i32>> {\n    let v = vec![1];\n    Box::new(move || v)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("a captured variable in an `FnMut` closure"), "{d:?}");
    assert_eq!(check("fn f() -> Box<dyn FnOnce() -> Box<i32>> {\n    let x = Box::new(0);\n    Box::new(|| x)\n}\nfn g() -> Box<dyn FnMut() -> usize> {\n    let mut v = vec![1];\n    Box::new(move || { v.push(2); v.len() })\n}\nfn main() { println!(\"{} {}\", f()(), g()()); }\n"), vec![]);
}

/// A move out of an array that is no local's place, a constant's or a temporary's (`C[0]`, `mk()[0]`, `[S][0]`): E0508,
/// as out of a local's (borrowck/move-error-in-promoted*.rs). A copy, a borrow and a method's `&self` are fine
#[test]
fn part17_non_place_array_moves() {
    let d = check("fn mk() -> [String; 2] { [String::new(), String::new()] }\nfn main() {\n    let s = mk()[0];\n    println!(\"{}\", s);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("a non-copy array (E0508)"), "{d:?}");
    let d = check("#[derive(Clone)]\nstruct S2;\nfn main() {\n    const C: [S2; 1] = [S2];\n    let _ = C[0].clone();\n    let _s = C[0];\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`[S2; 1]`, a non-copy array"), "{d:?}");
    assert_eq!(check("const C: [i32; 2] = [1, 2];\nfn mk() -> [String; 2] { [String::new(), String::new()] }\nfn main() {\n    let a = C[0];\n    let n = mk()[1].len();\n    let r = &mk()[0];\n    let c = mk()[0].clone();\n    println!(\"{} {} {} {}\", a, n, r, c);\n}\n"), vec![]);
}

/// A `&self` method whose self type is invariant in a lifetime an argument is borrowed for (or that it outlives,
/// `'f: 'c`) stores what the argument borrows in the receiver, as rustc's regions do: `c.push(&mut y)` twice of
/// `fn push(&self, r: &'c mut i32)` with C holding a `RefCell<Vec<&'c mut i32>>` conflicts
/// (borrowck/mut-borrow-conflict-in-closures-vec.rs, E0499). Not a covariant self type, nor once the receiver is gone
#[test]
fn part17_shared_receiver_stores() {
    let d = check("struct C<'c> { v: std::cell::RefCell<Vec<&'c mut i32>> }\nimpl<'c> C<'c> {\n    fn push<'f: 'c>(&self, r: &'f mut i32) { self.v.borrow_mut().push(r) }\n}\nfn main() {\n    let mut y = 1;\n    let c = C { v: std::cell::RefCell::new(vec![]) };\n    c.push(&mut y);\n    c.push(&mut y);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("mutably borrowed"), "{d:?}");
    let d = check("struct C<'c> { v: std::cell::RefCell<Vec<&'c mut i32>> }\nimpl<'c> C<'c> {\n    fn push(&self, r: &'c mut i32) { self.v.borrow_mut().push(r) }\n}\nfn main() {\n    let mut y = 1;\n    let c = C { v: std::cell::RefCell::new(vec![]) };\n    c.push(&mut y);\n    c.push(&mut y);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("mutably borrowed"), "{d:?}");
    let d = check("trait Push<'c> {\n    fn push(&self, r: &'c mut i32);\n}\nimpl<'c> Push<'c> for std::cell::RefCell<Vec<&'c mut i32>> {\n    fn push(&self, r: &'c mut i32) { self.borrow_mut().push(r) }\n}\nfn main() {\n    let mut y = 1;\n    let c = std::cell::RefCell::new(vec![]);\n    c.push(&mut y);\n    c.push(&mut y);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("mutably borrowed"), "{d:?}");
    let d = check("use std::cell::RefCell;\nstruct C<'c> { v: RefCell<Vec<&'c i32>> }\nimpl<'c> C<'c> {\n    fn push(&self, r: &'c i32) { self.v.borrow_mut().push(r) }\n    fn len(&self) -> usize { self.v.borrow().len() }\n}\nfn main() {\n    let mut y = 1;\n    let c = C { v: RefCell::new(vec![]) };\n    c.push(&y);\n    y = 2;\n    println!(\"{} {}\", c.len(), y);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("because it is borrowed"), "{d:?}");
    assert_eq!(check("struct C<'c> { v: Vec<&'c i32> }\nimpl<'c> C<'c> {\n    fn look(&self, r: &'c i32) -> usize { self.v.len() + *r as usize }\n}\nfn main() {\n    let mut y = 1;\n    let c = C { v: vec![] };\n    c.look(&y);\n    y = 2;\n    c.look(&y);\n}\n"), vec![]);
    assert_eq!(check("use std::cell::RefCell;\nstruct C<'c> { v: RefCell<Vec<&'c i32>> }\nimpl<'c> C<'c> {\n    fn push(&self, r: &'c i32) { self.v.borrow_mut().push(r) }\n    fn len(&self) -> usize { self.v.borrow().len() }\n}\nfn main() {\n    let mut y = 1;\n    {\n        let c = C { v: RefCell::new(vec![]) };\n        c.push(&y);\n        println!(\"{}\", c.len());\n    }\n    y = 2;\n    let c2 = C { v: RefCell::new(vec![]) };\n    c2.push(&y);\n    y = 3;\n    println!(\"{}\", y);\n}\n"), vec![]);
}

/// A `&mut` place around a method call (`&mut *s.0.borrow_mut()`) does not make the call's receiver a mutable place:
/// `s.0` of `s: Pin<&S>` / `Pin<&mut S>` / `&Vec<RefCell<()>>` needs no `mut s` (typeck/issue-73592-borrow_mut-through-deref.rs);
/// the prelude's `Pin<&T>` derefs shared
#[test]
fn part17_method_receivers_in_mut_places() {
    assert_eq!(check("//@ check-pass\n//@ run-rustfix\n//\n// rust-lang/rust#73592: borrow_mut through Deref should work.\n//\n// Before #72280, when we see something like `&mut *rcvr.method()`, we\n// incorrectly requires `rcvr` to be type-checked as a mut place. While this\n// requirement is usually correct for smart pointers, it is overly restrictive\n// for types like `Mutex` or `RefCell` which can produce a guard that\n// implements `DerefMut` from `&self`.\n//\n// Making it more confusing, because we use Deref as the fallback when DerefMut\n// is implemented, we won't see an issue when the smart pointer does not\n// implement `DerefMut`. It only causes an issue when `rcvr` is obtained via a\n// type that implements both `Deref` or `DerefMut`.\n//\n// This bug is only discovered in #73592 after it is already fixed as a side-effect\n// of a refactoring made in #72280.\n\n#![warn(unused_mut)]\n\nuse std::pin::Pin;\nuse std::cell::RefCell;\n\nstruct S(RefCell<()>);\n\nfn test_pin(s: Pin<&S>) {\n    // This works before #72280.\n    let _ = &mut *s.0.borrow_mut();\n}\n\nfn test_pin_mut(s: Pin<&mut S>) {\n    // This should compile but didn't before #72280.\n    let _ = &mut *s.0.borrow_mut();\n}\n\nfn test_vec(s: &Vec<RefCell<()>>) {\n    // This should compile but didn't before #72280.\n    let _ = &mut *s[0].borrow_mut();\n}\n\nfn test_mut_pin(mut s: Pin<&S>) {\n    //~^ WARN variable does not need to be mutable\n    let _ = &mut *s.0.borrow_mut();\n}\n\nfn test_mut_pin_mut(mut s: Pin<&mut S>) {\n    //~^ WARN variable does not need to be mutable\n    let _ = &mut *s.0.borrow_mut();\n}\n\nfn main() {\n    let mut s = S(RefCell::new(()));\n    test_pin(Pin::new(&s));\n    test_pin_mut(Pin::new(&mut s));\n    test_mut_pin(Pin::new(&s));\n    test_mut_pin_mut(Pin::new(&mut s));\n    test_vec(&vec![s.0]);\n}\n"), vec![]);
    assert_eq!(check("use std::cell::RefCell;\nuse std::pin::Pin;\nstruct S(RefCell<i32>);\nfn t(s: Pin<&S>) -> i32 {\n    let r = &mut *s.0.borrow_mut();\n    *r += 1;\n    *r\n}\nfn main() { let s = S(RefCell::new(1)); println!(\"{}\", t(Pin::new(&s))); }\n"), vec![]);
}

/// A place read or a call's result of a type that holds no reference (`*d` of `d: &mut bool`, `mem::replace(d, false)`)
/// carries no loan, and a statement's value is discarded: `let (b, log) = match *e { (G(_, log), ref mut d) => (*d, log) };`
/// held d's loan in log (drop/issue-23611-enum-swap-in-drop.rs, a false error). A reference read (`d`) still holds it,
/// and a `break` gives its value to the loop
#[test]
fn part17_values_with_no_references() {
    assert_eq!(check("use std::cell::Cell;\nstruct G<'a>(u32, &'a Cell<u32>);\nfn go<'a>(e: &mut (G<'a>, bool)) {\n    let (b, log) = match *e {\n        (G(_, log), ref mut d) => (*d, log),\n    };\n    let r = &mut *e;\n    let _ = r;\n    log.set(b as u32);\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("use std::cell::Cell;\nuse std::mem;\ntype Log<'a> = &'a Cell<u32>;\nstruct GaspA<'a>(for<'b> fn(u32, &'b str, Log<'a>), u32, Log<'a>);\nenum E<'a> { A(GaspA<'a>, bool) }\nfn f_a(_x: u32, _c: &str, _l: Log) {}\nimpl<'a> Drop for E<'a> {\n    fn drop(&mut self) {\n        let (do_drop, log) = match *self {\n            E::A(GaspA(ref f, ref mut val_a, log), ref mut do_drop) => {\n                f(0xA1A0, &format!(\"a={:x}\", val_a), log);\n                *val_a += 1;\n                (mem::replace(do_drop, false), log)\n            }\n        };\n        if do_drop {\n            mem::replace(self, E::A(GaspA(f_a, 0xA3A0, log), true));\n        }\n    }\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let mut x = 1;\n    let v = {\n        let n = x + 1;\n        let _ = &x;\n        n\n    };\n    x = 2;\n    println!(\"{} {}\", v, x);\n}\n"), vec![]);
    let d = check("use std::cell::Cell;\nstruct G<'a>(u32, &'a Cell<u32>);\nfn go<'a>(e: &mut (G<'a>, bool)) {\n    let (b, log) = match *e {\n        (G(_, log), ref mut d) => (d, log),\n    };\n    let r = &mut *e;\n    let _ = r;\n    *b = true;\n    log.set(1);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("mutably borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut x = 1;\n    let r = loop {\n        let t = &x;\n        if true { break t; }\n    };\n    x = 2;\n    println!(\"{} {}\", r, x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut x = vec![1];\n    let v = {\n        x.push(2);\n        &x\n    };\n    x.push(3);\n    println!(\"{:?}\", v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("also borrowed as immutable"), "{d:?}");
}

/// `BinaryHeap::peek_mut`'s guard holds the heap's `&mut` borrow while it lives: a read of the heap meanwhile conflicts
/// (E0502 in rustc). It was "no method named `peek_mut`"
#[test]
fn part17_peek_mut() {
    let d = check("use std::collections::BinaryHeap;\nfn main() {\n    let mut heap: BinaryHeap<i32> = BinaryHeap::new();\n    heap.push(1);\n    let b = heap.peek_mut();\n    println!(\"{:?}\", heap);\n    drop(b);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("mutably borrowed"), "{d:?}");
}

/// A scrutinee value whose drop may use what it borrows (`match heap.peek_mut() { Some(_) => .. }`, also when an arm
/// moves a part out) is a temporary of the statement: its loans live through the arms (borrowck/issue-85581.rs, E0499).
/// A last statement's temporaries end with it, before the block's locals (borrowck/issue-47646.rs had a false E0597).
/// Not a scrutinee bound whole (`x => drop(x)`), nor one with no drop (`Option<&mut i32>`)
#[test]
fn part17_scrutinee_temporaries() {
    let d = check("use std::collections::BinaryHeap;\nfn main() {\n    let mut heap: BinaryHeap<i32> = BinaryHeap::new();\n    heap.push(1);\n    match heap.peek_mut() {\n        Some(mut t) => { *t = 2; drop(t); heap.pop(); }\n        None => {}\n    }\n    match heap.peek_mut() {\n        Some(_) => {}\n        None => {}\n    }\n    heap.push(3);\n    println!(\"{:?}\", heap.len());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("mutably borrowed"), "{d:?}");
    let d = check("use std::collections::BinaryHeap;\nfn f(heap: &mut BinaryHeap<i32>) {\n    if let Some(_) = heap.peek_mut() {\n        heap.pop();\n    }\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("mutably borrowed"), "{d:?}");
    assert_eq!(check("use std::collections::BinaryHeap;\nfn main() {\n    let mut heap: BinaryHeap<i32> = BinaryHeap::new();\n    let borrow = heap.peek_mut();\n    match (borrow, ()) {\n        (Some(_), ()) => {}\n        _ => {}\n    };\n}\n"), vec![]);
    assert_eq!(check("fn mk(v: &mut Vec<i32>) -> Option<&mut i32> { v.first_mut() }\nfn main() {\n    let mut v = vec![1];\n    match mk(&mut v) {\n        Some(_) => { v.push(2); }\n        None => {}\n    }\n}\n"), vec![]);
    assert_eq!(check("use std::collections::BinaryHeap;\nfn main() {\n    let mut heap: BinaryHeap<i32> = BinaryHeap::new();\n    heap.push(1);\n    match heap.peek_mut() {\n        x => { drop(x); heap.pop(); }\n    }\n}\n"), vec![]);
    // (its `ref` bindings' borrow of its own storage is not what its drop uses: dropck/eager-by-ref-binding-for-guards.rs)
    for p in ["(long2, ref short2) if true", "(ref long2, _) if true", "(_, ref short2) if true"] {
        assert_eq!(check(&format!("struct Struct<T>(T);\nimpl<T> Drop for Struct<T> {{\n    fn drop(&mut self) {{}}\n}}\nfn main() {{\n    match (Struct(&&0), 1) {{\n        {p} => {{ let _ = 0; }}\n        _ => unreachable!(),\n    }}\n}}\n")), vec![]);
    }
}

/// `let x = &*R.m();` with R a temporary a call makes and a result that borrows it: the `let` extends the result, not R,
/// which goes away at the end of the statement (E0716 when x is used after): `&mut *RefCell::new(1).borrow_mut()`,
/// `&*String::from("b").as_str()`. The lowering's copy of a guard's deref keeps what the borrow check follows. Not a
/// result that borrows nothing of R (`&String::from("x").len()`, `&RefCell::new(1).borrow().clone()`)
#[test]
fn part17_receivers_of_extended_borrows() {
    temp_error("use std::cell::RefCell;\nfn main() {\n    let r = &mut *RefCell::new(1).borrow_mut();\n    *r += 1;\n}\n", 3);
    temp_error("use std::cell::RefCell;\nfn main() {\n    let r = &*RefCell::new(vec![1]).borrow();\n    println!(\"{:?}\", r);\n}\n", 3);
    temp_error("fn main() {\n    let r = &String::from(\"a\").clone();\n    let s = &*String::from(\"b\").as_str();\n    println!(\"{} {}\", r, s);\n}\n", 3);
    assert_eq!(check("use std::cell::RefCell;\nfn main() {\n    let c = RefCell::new(1);\n    let r = &mut *c.borrow_mut();\n    *r += 1;\n}\n"), vec![]);
    assert_eq!(check("use std::cell::RefCell;\nfn main() {\n    let a = &*String::from(\"b\");\n    let n = &RefCell::new(1).borrow().clone();\n    let l = &String::from(\"x\").len();\n    let m = &vec![1, 2].iter().count();\n    println!(\"{} {} {} {}\", a, n, l, m);\n}\n"), vec![]);
}

/// A `&mut self` method of what a program's `DerefMut` reaches (`w.push(2)` with `W: DerefMut<Target = Vec<usize>>`)
/// borrows w mutably, as autoderef takes `deref_mut` for it: E0596 without `mut w` or through a `&W`, E0502 against a
/// shared loan of w or a read of w in the arguments (`w.push(w.len())`, as `(&mut *w).push(w.len())`), and a result
/// that borrows from it holds the loan. A `&self` method borrows it shared
#[test]
fn part17_deref_mut_methods() {
    let w = "use std::ops::{Deref, DerefMut};\nstruct W(Vec<usize>);\nimpl Deref for W { type Target = Vec<usize>; fn deref(&self) -> &Vec<usize> { &self.0 } }\nimpl DerefMut for W { fn deref_mut(&mut self) -> &mut Vec<usize> { &mut self.0 } }\n";
    let d = check(&format!("{w}fn main() {{\n    let w = W(vec![1]);\n    w.push(2);\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("not declared as mutable"), "{d:?}");
    let d = check(&format!("{w}fn f(w: &W) {{\n    w.push(1);\n}}\nfn main() {{}}\n"));
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("behind a `&` reference"), "{d:?}");
    let d = check(&format!("{w}fn main() {{\n    let mut w = W(vec![1]);\n    let r = &w;\n    w.push(3);\n    println!(\"{{}}\", r.len());\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("also borrowed as immutable"), "{d:?}");
    let d = check(&format!("{w}fn main() {{\n    let mut w = W(vec![1]);\n    w.push(w.len());\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("mutably borrowed"), "{d:?}");
    let d = check(&format!("{w}fn main() {{\n    let mut w = W(vec![1]);\n    (&mut *w).push(w.len());\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("mutably borrowed"), "{d:?}");
    let d = check(&format!("{w}fn main() {{\n    let mut w = W(vec![1]);\n    let r = w.last_mut().unwrap();\n    let k = w.len();\n    *r = k;\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("mutably borrowed"), "{d:?}");
    assert_eq!(check(&format!("{w}fn main() {{\n    let mut w = W(vec![1]);\n    w.push(2);\n    let n = w.len();\n    w[0] = n;\n    let r = &w;\n    println!(\"{{}}\", r.len());\n}}\n")), vec![]);
    assert_eq!(check(&format!("{w}fn f(w: &mut W) -> usize {{\n    w.push(1);\n    let n = w.len();\n    w.push(n);\n    w.len()\n}}\nfn main() {{}}\n")), vec![]);
}

/// A `ref` binding of a loop's item (`for ref x in 0..3`, `while let Some(ref x) = it.next()`) borrows a temporary of
/// the iteration, gone at its end, as a loop's body is a terminating scope (also the temporaries of the body's tail,
/// `loop { match it.next() { Some(ref x) => .. } }`): E0716 when the borrow is kept past it. A constant scrutinee is
/// promoted (`match Some(1) { Some(ref x) => .. }`), and an item that holds references is copied out (`out.push(*s)`
/// of `for ref s in v.iter()`)
#[test]
fn part17_loop_iteration_temporaries() {
    let tail = "    println!(\"{:?}\", v);\n}\n";
    temp_error(&format!("fn main() {{\n    let mut v = vec![];\n    for ref x in 0..3 {{\n        v.push(x);\n    }}\n{tail}"), 3);
    temp_error(&format!("fn main() {{\n    let mut v = vec![];\n    for ref x in vec![1, 2].into_iter() {{\n        v.push(x);\n    }}\n{tail}"), 3);
    temp_error(&format!("fn main() {{\n    let mut v = vec![];\n    for ref x in [String::new()] {{\n        v.push(x);\n    }}\n{tail}"), 3);
    temp_error(&format!("fn main() {{\n    let mut v = vec![];\n    let mut it = vec![1, 2].into_iter();\n    while let Some(ref x) = it.next() {{\n        v.push(x);\n    }}\n{tail}"), 4);
    temp_error(&format!("fn main() {{\n    let mut v = vec![];\n    let mut it = vec![1, 2].into_iter();\n    loop {{\n        match it.next() {{\n            Some(ref x) => v.push(x),\n            None => break,\n        }}\n    }}\n{tail}"), 5);
    assert_eq!(check(&format!("fn main() {{\n    let mut v: Vec<&i32> = vec![];\n    match Some(1) {{\n        Some(ref x) => v.push(x),\n        None => {{}}\n    }};\n    let r: &i32 = match 5 {{ ref y => y }};\n    println!(\"{{}}\", r);\n{tail}")), vec![]);
    assert_eq!(check("fn main() {\n    let v = vec![String::new(), String::from(\"a\")];\n    let mut out: Vec<&String> = vec![];\n    for ref s in v.iter() {\n        out.push(*s);\n    }\n    for (_i, ref s) in v.iter().enumerate() {\n        out.push(*s);\n    }\n    let mut it = v.iter();\n    while let Some(ref s) = it.next() {\n        out.push(s);\n    }\n    match v.iter().next() {\n        Some(ref s) => out.push(*s),\n        None => {}\n    };\n    let mut n: Vec<i32> = vec![];\n    for ref x in 0..3 {\n        n.push(*x);\n    }\n    println!(\"{} {:?}\", out.len(), n);\n}\n"), vec![]);
}

/// A call's turbofish gives the fn's type arguments to the inference: `let c = 66; id::<&'static u32>(&c)` makes c a
/// u32 (it was "mismatched types: expected `T0`, found `&i32`"), and the borrow must be 'static (E0597), also through a
/// fn item with every type argument written (`let f = id::<&'static u32>; f(&c)`), as
/// nll/user-annotations/adt-tuple-struct-calls.rs writes them
#[test]
fn part17_fn_turbofish_inference() {
    let id = "fn id<T>(t: T) -> T { t }\n";
    for call in ["id::<&'static u32>(&c);", "let f = id::<&'static u32>;\n    f(&c);"] {
        let d = check(&format!("{id}fn main() {{\n    let c = 66;\n    {call}\n}}\n"));
        assert!(d.len() == 1 && d[0].1.contains("does not live long enough"), "{call}: {d:?}");
    }
    assert_eq!(check(&format!("{id}fn main() {{\n    let c = 66;\n    id::<u32>(c);\n    let d = 1;\n    let _r = id::<&u32>(&d);\n    let f = id::<u64>;\n    let _g = f(300);\n}}\n")), vec![]);
}

/// A reference copied out of what a local points to (`*r` of `r: &&String`, `&**s`, a `&&String` where a `&String` is
/// expected) holds what that place holds, not the loan the local is: `let r = &a; t = *r;` used after a's scope is
/// accepted, as in rustc. What a holds is still followed (a borrow of a dead s, a write of the Vec it points into)
#[test]
fn part18_copied_out_references() {
    assert_eq!(check("fn main() {\n    let v = vec![String::new(), String::from(\"a\")];\n    let t: &String;\n    {\n        let a: &String = &v[0];\n        let r = &a;\n        t = *r;\n    }\n    println!(\"{}\", t);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let v = vec![String::new()];\n    let mut out: Vec<&String> = vec![];\n    {\n        let a: &String = &v[0];\n        let r = &a;\n        out.push(r);\n    }\n    println!(\"{}\", out.len());\n}\n"), vec![]);
    let d = check("fn main() {\n    let t: &String;\n    {\n        let s = String::new();\n        let a: &String = &s;\n        let r = &a;\n        t = *r;\n    }\n    println!(\"{}\", t);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("does not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let mut v = vec![String::new()];\n    let a: &String = &v[0];\n    let r = &a;\n    let t = *r;\n    v.push(String::new());\n    println!(\"{}\", t);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("borrowed as immutable"), "{d:?}");
}

/// A `for` loop's item over `&v` / `v.iter()` holds the loop's loan of v: keeping it past the loop and changing v is
/// E0502 (it held nothing). A `ref` binding of an item or a scrutinee that holds references borrows a temporary
/// that holds them: `*s` copies them out, and `s` itself kept past the iteration is E0716
#[test]
fn part18_loop_items() {
    for (head, keep) in [("for x in &v {", "out.push(x);"), ("for x in v.iter() {", "out.push(x);"), ("for ref x in &v {", "out.push(*x);"), ("for x in &v {", "keep = Some(x);")] {
        let d = check(&format!("fn main() {{\n    let mut v = vec![String::new()];\n    let mut out: Vec<&String> = vec![];\n    let mut keep: Option<&String> = None;\n    {head}\n        {keep}\n    }}\n    v.push(String::new());\n    println!(\"{{}} {{:?}}\", out.len(), keep);\n}}\n"));
        assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("borrowed as immutable"), "{head} {keep}: {d:?}");
    }
    temp_error("fn main() {\n    let v = vec![String::new()];\n    let mut out: Vec<&&String> = vec![];\n    match v.iter().next() {\n        Some(ref s) => out.push(s),\n        None => {}\n    };\n    println!(\"{}\", out.len());\n}\n", 4);
    temp_error("fn main() {\n    let v = vec![String::new()];\n    let mut out: Vec<&&String> = vec![];\n    for ref s in v.iter() {\n        out.push(s);\n    }\n    println!(\"{}\", out.len());\n}\n", 4);
    assert_eq!(check("fn main() {\n    let v = vec![String::new(), String::from(\"a\")];\n    let mut out: Vec<&String> = vec![];\n    for ref s in &v {\n        out.push(s);\n    }\n    for (_i, ref s) in v.iter().enumerate() {\n        out.push(*s);\n    }\n    match v.iter().next() {\n        Some(ref s) => out.push(*s),\n        None => {}\n    };\n    println!(\"{}\", out.len());\n}\n"), vec![]);
}

/// The review of #97, each case checked with rustc 1.97:
/// - a `ref` binding of a scrutinee or an item that holds references and owns storage
///   (`(ref s, _)` of `(String::from("x"), n)`) borrows the temporary, E0716 when kept past it;
/// - a `for ref` item's temporary ends on a `break` too, and an `enumerate` pair's `ref` bindings borrow one
///   (E0716);
/// - a write through a `*mut` a `*const` points to (`**p = 1`) is fine
#[test]
fn part17_review() {
    temp_error("fn f(n: &i32) -> usize {\n    let r: &String = match (String::from(\"x\"), n) { (ref s, _) => s };\n    r.len()\n}\nfn main() {}\n", 2);
    temp_error("fn g(n: &i32) -> usize {\n    let mut keep: &String = &String::new();\n    for ref s in [(String::from(\"x\"), n)] { keep = &s.0; }\n    keep.len()\n}\nfn main() {}\n", 3);
    temp_error("fn main() {\n    let mut saved = &0;\n    for ref x in [1, 2] { saved = x; break; }\n    println!(\"{}\", saved);\n}\n", 3);
    temp_error("fn main() {\n    let v = vec![10, 20];\n    let mut saved = &0usize;\n    for (ref i, _) in v.iter().enumerate() { saved = i; }\n    println!(\"{}\", saved);\n}\n", 4);
    assert_eq!(check("fn main() {\n    let mut v = 0;\n    let q: *mut i32 = &mut v;\n    let p: *const *mut i32 = &q;\n    unsafe { **p = 1; }\n    println!(\"{}\", v);\n}\n"), vec![]);
    let d = check("fn main() {\n    let v = 0;\n    let q: *const i32 = &v;\n    let p: *mut *const i32 = &mut (q as *const i32) as *mut *const i32;\n    unsafe { **p = 1; }\n}\n");
    assert!(d.len() == 1 && d[0].1.contains("behind a `*const` pointer"), "{d:?}");
}

#[test]
fn part17_review2() {
    // (a loop's items through `copied` / `cloned` hold no loan of v; a loop over a value inside one over `&v` holds
    // nothing of it)
    assert_eq!(check("fn main() {\n    let n = 1;\n    let mut v = vec![&n];\n    let mut saved = &n;\n    for x in v.iter().copied() { saved = x; }\n    v.clear();\n    println!(\"{}\", saved);\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let n = 1;\n    let mut v = vec![1, 2];\n    let mut saved = &n;\n    for _x in &v { for y in [&n] { saved = y; } }\n    v.clear();\n    println!(\"{}\", saved);\n}\n"), vec![]);
    // (`&**s` with `s: &&i32`: through the shared reference s points to, what that holds, not s's loan of a)
    assert_eq!(check("fn main() {\n    let n = 1;\n    let r;\n    {\n        let a = &n;\n        let s = &a;\n        r = &**s;\n    }\n    println!(\"{}\", r);\n}\n"), vec![]);
    let d = check("fn main() {\n    let mut m = 2;\n    let q;\n    {\n        let a = &mut m;\n        let s = &a;\n        q = &**s;\n    }\n    println!(\"{}\", q);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`a` does not live long enough"), "{d:?}");
    // (a struct whose `deref_mut` gives itself: E0055, not a `&mut self` method through it)
    let d = check("use std::ops::{Deref, DerefMut};\nstruct S;\nimpl Deref for S { type Target = S; fn deref(&self) -> &S { self } }\nimpl DerefMut for S { fn deref_mut(&mut self) -> &mut S { self } }\nfn main() {\n    let mut s = S;\n    s.reverse();\n}\n");
    assert!(d.len() == 1 && d[0].1.contains("E0055"), "{d:?}");
    // (two blanket impls of a generic trait: told apart by the trait's arguments the object type names, `A<u16>`,
    // as rustc does (it prints 16))
    let d = check("trait A<X> { fn get(&self) -> i32; }\nimpl<T> A<u8> for T { fn get(&self) -> i32 { 8 } }\nimpl<T> A<u16> for T { fn get(&self) -> i32 { 16 } }\nfn f(x: &dyn A<u16>) -> i32 { x.get() }\nfn main() {\n    let v = 5u8;\n    let r = &v;\n    println!(\"{}\", f(&r));\n}\n");
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn part17_review3() {
    // (what a `PeekMut`'s `deref_mut` gives borrows the guard: dropping the guard while it is written is E0505)
    let d = check("use std::collections::BinaryHeap;\nuse std::ops::DerefMut;\nfn main() {\n    let mut heap = BinaryHeap::from(vec![1, 5, 3]);\n    let mut g = heap.peek_mut().unwrap();\n    let r = g.deref_mut();\n    drop(g);\n    *r = 0;\n    println!(\"{:?}\", heap.peek());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
    // (two blanket impls of a generic trait that override its default: the one the object type's arguments name, not
    // the default (rustc prints 16))
    let d = check("trait A<X> { fn get(&self) -> i32 { 0 } }\nimpl<T> A<u8> for T { fn get(&self) -> i32 { 8 } }\nimpl<T> A<u16> for T { fn get(&self) -> i32 { 16 } }\nfn f(x: &dyn A<u16>) -> i32 { x.get() }\nfn main() {\n    let v = 5u8;\n    let r = &v;\n    println!(\"{}\", f(&r));\n}\n");
    assert!(d.is_empty(), "{d:?}");
    // (`&g` of a guard where a `&mut T` is expected: a shared borrow, no coercion makes it mutable (E0308))
    let d = check("use std::cell::RefCell;\nfn main() {\n    let c = RefCell::new(1);\n    let mut g2 = c.borrow_mut();\n    let r2: &mut i32 = &g2;\n    *r2 = 2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("mismatched types"), "{d:?}");
    assert_eq!(check("use std::cell::RefCell;\nfn bump(x: &mut i32) { *x += 1; }\nfn main() {\n    let c = RefCell::new(1);\n    let mut g = c.borrow_mut();\n    bump(&mut g);\n    let r: &i32 = &g;\n    println!(\"{}\", r);\n}\n"), vec![]);
}

#[test]
fn part17_review4() {
    // (`w.push(..)` of a `w: &mut W` with a `DerefMut` W is `(&mut **w).push(..)`: its loan of w lasts while the
    // arguments are evaluated, which assign `*w` (E0506))
    let d = check("use std::ops::{Deref, DerefMut};\nstruct W(Vec<usize>);\nimpl Deref for W { type Target = Vec<usize>; fn deref(&self) -> &Vec<usize> { &self.0 } }\nimpl DerefMut for W { fn deref_mut(&mut self) -> &mut Vec<usize> { &mut self.0 } }\nfn main() {\n    let mut x = W(vec![1]);\n    let w = &mut x;\n    w.push({ *w = W(vec![]); 2 });\n    println!(\"{}\", x.0.len());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("cannot assign to `*w`"), "{d:?}");
}

/// A `let` extends a `&` of a temporary within its initializer's extending expressions: a tuple struct's or a
/// variant's constructor's arguments, a tuple's, an array's or a struct literal's fields (`let x = Some(&[name]);`,
/// `let e = X(&temp());`, rustc since 1.79). They were a false E0716. A call of a fn, a method's receiver, are not
/// extended. A call through a fn pointer holds what its arguments borrow when its result holds references
#[test]
fn part18_let_extension_in_constructors() {
    assert_eq!(check("fn temp() -> String { String::from(\"x\") }\n#[derive(Debug)]\nstruct X<'a>(&'a String);\nfn main() {\n    let name = \"Foo\";\n    let a = Some(&[name]);\n    let b = Some(&temp());\n    let e = X(&temp());\n    let t = (&temp(), [&temp()]);\n    let o = Some(X(&temp()));\n    println!(\"{:?} {:?} {:?} {:?} {:?}\", a, b, e, t, o);\n}\n"), vec![]);
    temp_error("fn temp() -> String { String::from(\"x\") }\nfn main() {\n    let h = Some(temp().as_str());\n    println!(\"{:?}\", h);\n}\n", 3);
    temp_error("fn temp() -> String { String::from(\"x\") }\nfn id<T>(t: T) -> T { t }\nfn main() {\n    let f = id::<&String>;\n    let g = f(&temp());\n    println!(\"{:?}\", g);\n}\n", 5);
}

/// A capture of a closure reborrowed where a longer `&mut` is expected is reborrowed through the closure's
/// environment, which the closure has for no longer than a call: `|| doit(data)` with `data: &'static mut ()` and
/// `doit(&'static mut ())` is "lifetime may not live long enough" (nll/issue-42574-diagnostic-in-nested-closure.rs),
/// also for a `move` closure (FnMut). Moved out first (`let d = data; doit(d)`), or a shared reference copied, or a
/// callee that takes any lifetime, is fine
#[test]
fn part18_closure_capture_reborrows() {
    for c in ["|| doit(data)", "move || doit(data)", "|| doit(&mut *data)"] {
        let d = check(&format!("fn doit(_: &'static mut ()) {{}}\nfn f(data: &'static mut ()) {{\n    let mut c = {c};\n    c();\n}}\nfn main() {{}}\n"));
        assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("must outlive `'static`"), "{c}: {d:?}");
    }
    assert_eq!(check("fn doit(_: &'static mut ()) {}\nfn f(data: &'static mut ()) {\n    let c = || { let d = data; doit(d) };\n    c();\n}\nfn keep<'a>(_: &'a mut ()) {}\nfn g<'a>(data: &'a mut ()) {\n    let mut c = || keep(data);\n    c();\n}\nfn keep2(_: &'static ()) {}\nfn h(data: &'static ()) {\n    let c = || keep2(data);\n    c();\n}\nfn main() {}\n"), vec![]);
}

/// A `let` annotation with holes in a fn pointer type (`let f: fn(_) -> _ = foo;`) is the inferred instance: it was
/// "mismatched types: expected `fn(_) -> _`". Its regions are fresh ones the initializer flows into, so a result of
/// `foo<'a>(&'a u32) -> &'a u32` through it is still bounded by the argument (nll/mir_check_cast_reify.rs)
#[test]
fn part18_fn_pointer_annotation_holes() {
    assert_eq!(check("fn foo(x: u32) -> u32 { x + 1 }\nfn bar(x: &u32) -> &u32 { x }\nfn main() {\n    let f: fn(_) -> _ = foo;\n    let g: fn(_) -> _ = bar;\n    let h: fn(u32) -> _ = foo;\n    println!(\"{} {} {}\", f(1), g(&2), h(3));\n}\n"), vec![]);
    let d = check("fn foo<'a>(x: &'a u32) -> &'a u32 where 'a: 'a { x }\nfn bar<'a>(x: &'a u32) -> &'static u32 {\n    let f: fn(_) -> _ = foo;\n    f(x)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("must outlive `'static`"), "{d:?}");
}

/// The constructor of a tuple struct whose field has no size known (`struct Test([i32]);`), used as a value: no
/// fn value takes such a parameter (E0277), also where an annotation `fn(_) -> Test` with a hole types it
#[test]
fn part18_unsized_ctor_value() {
    for src in ["struct Test([i32]);\nfn main() {\n    let _x = Test;\n}\n", "struct Test([i32]);\nfn main() {\n    let _x: fn(_) -> Test = Test;\n}\n"] {
        let d = check(src);
        assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0277"), "{src}\n{d:?}");
    }
    assert_eq!(check("struct Test(i32);\nfn main() {\n    let f: fn(_) -> Test = Test;\n    let _ = f(1);\n}\n"), vec![]);
}

/// A scrutinee whose drop uses what it borrows, with an arm that takes the whole value (`x if flag => drop(x)`): that
/// arm moves it, the others keep it to the end of the statement (E0499 of `_ => heap.push(1)`)
#[test]
fn part18_scrutinee_drop_per_arm() {
    let d = check("use std::collections::BinaryHeap;\nfn main() {\n    let mut heap = BinaryHeap::from(vec![1, 2]);\n    let flag = std::env::args().count() > 5;\n    match heap.peek_mut() {\n        x if flag => drop(x),\n        _ => heap.push(1),\n    };\n    println!(\"{}\", heap.len());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
    let d = check("use std::collections::BinaryHeap;\nfn main() {\n    let mut heap = BinaryHeap::from(vec![1, 2]);\n    match heap.peek_mut() {\n        Some(_) => heap.push(1),\n        x => drop(x),\n    };\n    println!(\"{}\", heap.len());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
    assert_eq!(check("use std::collections::BinaryHeap;\nfn main() {\n    let mut heap = BinaryHeap::from(vec![1, 2]);\n    let flag = std::env::args().count() > 5;\n    match heap.peek_mut() {\n        x if flag => drop(x),\n        x => drop(x),\n    }\n    heap.push(3);\n    let n = match heap.peek_mut() {\n        x if flag => { drop(x); 1 }\n        _ => 2,\n    };\n    heap.push(n);\n    println!(\"{}\", heap.len());\n}\n"), vec![]);
}

/// A `&mut` read by value out of a place where a `let` with no type written is initialized from it: moved, not
/// reborrowed (no coercion site). Out of an array (E0508), through a raw pointer or a reference (E0507). Where a
/// `&mut` is expected (an argument, `let c: &mut i32 = a[0];`), it is reborrowed as before
#[test]
fn part18_mut_refs_moved_by_value() {
    let d = check("fn main() {\n    let mut x = 1;\n    let a = [&mut x];\n    let b = a[0];\n    *b = 2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("cannot move out of"), "{d:?}");
    let d = check("fn main() {\n    let mut x = 1;\n    let mut r = &mut x;\n    let p: *const &mut i32 = &r;\n    let y = unsafe { *p };\n    *y = 2;\n    let _ = &mut r;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0507"), "{d:?}");
    let d = check("fn main() {\n    let mut z = 5;\n    let mut q = &mut z;\n    let qq = &mut q;\n    let u = *qq;\n    *u = 3;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot move out of `*qq`"), "{d:?}");
    assert_eq!(check("fn take(r: &mut i32) { *r += 1; }\nfn main() {\n    let mut x = 1;\n    let mut y = 2;\n    let mut a = [&mut x, &mut y];\n    take(a[0]);\n    *a[1] = 5;\n    let c: &mut i32 = a[0];\n    *c = 3;\n    let v = &mut a;\n    take(v[1]);\n    println!(\"{}\", a.len());\n}\n"), vec![]);
}

/// A trait object's drop is not known: it may use what it borrows (rustc's "when `f` is dropped and runs the
/// destructor for type `Box<dyn FnMut()>`"). A `&dyn` is no owner
#[test]
fn part18_dyn_drops() {
    let d = check("fn main() {\n    let mut v = 1;\n    let mut f: Box<dyn FnMut()> = Box::new(|| v += 1);\n    f();\n    println!(\"{}\", v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
    let d = check("trait Foo { }\nimpl<'a> Foo for &'a isize { }\nfn main() {\n    let blah;\n    {\n        let x: isize = 1;\n        blah = Box::new(&x) as Box<dyn Foo>;\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("`x` does not live long enough"), "{d:?}");
    let d = check("trait Foo { fn get(&self) -> isize; }\nimpl<'a> Foo for &'a isize { fn get(&self) -> isize { **self } }\nfn main() {\n    let mut x: isize = 1;\n    let b: Box<dyn Foo> = Box::new(&x);\n    println!(\"{}\", b.get());\n    x = 2;\n    println!(\"{}\", x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
    assert_eq!(check("trait Foo { }\nimpl<'a> Foo for &'a isize { }\nfn main() {\n    let x: isize = 1;\n    let b = Box::new(&x) as Box<dyn Foo>;\n    drop(b);\n    let mut v = vec![1];\n    let r: &dyn std::fmt::Debug = &v[0];\n    println!(\"{:?}\", r);\n    v.push(2);\n}\n"), vec![]);
}

#[test]
fn part18_review() {
    // (edition 2024: a block's tail is a statement of its own; a constructor's `&` argument there is a call's, not a
    // `let`'s to extend)
    let d = check_ed("fn temp() -> String { String::from(\"x\") }\nfn consume<T: std::fmt::Debug>(t: T) { println!(\"{:?}\", t); }\nfn main() {\n    consume({ (Some(&temp()),) });\n}\n", 2024);
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0716"), "{d:?}");
    // (a local fn pointer named in upper case is no constructor: its arguments are not extended)
    let d = check("fn temp() -> String { String::from(\"x\") }\nfn id(s: &String) -> &String { s }\n#[allow(non_snake_case)]\nfn main() {\n    let F: fn(&String) -> &String = id;\n    let r = F(&temp());\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0716"), "{d:?}");
    // (an or-pattern whose alternatives each take the whole value moves it)
    assert_eq!(check("struct G<'a>(&'a mut i32);\nimpl Drop for G<'_> { fn drop(&mut self) { *self.0 += 1; } }\nfn mk(n: &mut i32) -> Option<G<'_>> { Some(G(n)) }\nfn main() {\n    let mut n = 0;\n    match mk(&mut n) {\n        x @ Some(_) | x @ None => { drop(x); n = 1; }\n    };\n    println!(\"{}\", n);\n}\n"), vec![]);
    // (a lowercase constant in a pattern is compared with, not bound: the arm keeps the scrutinee's drop)
    let d = check("#![allow(non_upper_case_globals)]\n#[derive(PartialEq, Eq)]\nstruct W<'a>(Option<&'a i32>);\nimpl Drop for W<'_> { fn drop(&mut self) {} }\nconst none: Option<W<'static>> = None;\nfn mk(n: &i32) -> Option<W<'_>> { Some(W(Some(n))) }\nfn main() {\n    let mut n = 0;\n    match mk(&n) {\n        none => { n = 1; }\n        _ => {}\n    };\n    println!(\"{}\", n);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 10, "{d:?}");
    // (a fn pointer whose result is `'static`: it holds nothing of its arguments; an elided one does)
    assert_eq!(check("fn fixed(_: &i32) -> &'static i32 { &42 }\nfn main() {\n    let f: fn(&i32) -> &'static i32 = fixed;\n    let r;\n    {\n        let x = 1;\n        r = f(&x);\n    }\n    println!(\"{}\", r);\n}\n"), vec![]);
    let d = check("fn fixed(x: &i32) -> &i32 { x }\nfn main() {\n    let f: fn(&i32) -> &i32 = fixed;\n    let r;\n    {\n        let x = 1;\n        r = f(&x);\n    }\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7, "{d:?}");
}

#[test]
fn part18_review2() {
    // (a `&*` of a method's result in a `let`'s constructor argument or tuple field: the method's receiver is the
    // statement's, as for the `let`'s own `&`)
    let h = "struct H(String);\nimpl H { fn get(&self) -> &String { &self.0 } }\nfn temp() -> H { H(String::from(\"x\")) }\n";
    for init in ["Some(&*temp().get())", "(&*temp().get(),)", "Some(Some(&*temp().get()))"] {
        let d = check(&format!("{h}fn main() {{\n    let r = {init};\n    println!(\"{{:?}}\", r);\n}}\n"));
        assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0716"), "{init}: {d:?}");
    }
    assert_eq!(check(&format!("{h}fn t2() -> String {{ String::from(\"y\") }}\nfn main() {{\n    let a = Some(&temp().get().len());\n    let b = Some((&t2(), Some(&t2())));\n    let c = Some(&temp().0);\n    println!(\"{{:?}} {{:?}} {{:?}}\", a, b, c);\n}}\n")), vec![]);
    // (a binding named as another module's static binds the whole value)
    assert_eq!(check("mod m {\n    #[allow(non_upper_case_globals)]\n    pub static val: i32 = 1;\n}\nstruct G<'a>(&'a mut i32);\nimpl Drop for G<'_> { fn drop(&mut self) { *self.0 += 1; } }\nfn mk(n: &mut i32) -> Option<G<'_>> { Some(G(n)) }\nfn main() {\n    let mut n = 0;\n    match mk(&mut n) {\n        val => { drop(val); n = 1; }\n    };\n    println!(\"{} {}\", n, m::val);\n}\n"), vec![]);
}

/// A fn item passed where a fn pointer type that binds its regions is expected: it must do for every region the type
/// binds. `fn baz(x: &S) -> &S` (`for<'a> fn(&'a S) -> &'a S`) for a `for<'cx> fn(&'cx S) -> &'static S` is E0308 in
/// rustc ("lifetime may not live long enough" here); `foo(x: &S) -> &'static S` for a `for<'cx> fn(&'cx S) -> &'cx S`
/// is fine. A fn item's value elides its result's regions as its signature does
#[test]
fn part19_fn_item_subtyping() {
    let d = check("struct S;\nfn want(f: for<'cx> fn(&'cx S) -> &'static S) {}\nfn baz(x: &S) -> &S { x }\nfn main() { want(baz); }\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("struct S;\nfn want(f: fn(&S) -> &'static S) {}\nfn baz(x: &S) -> &S { x }\nfn main() { want(baz); }\n");
    assert!(d.len() == 1 && d[0].0 == 4, "{d:?}");
    assert_eq!(check("struct S;\nfn foo(x: &S) -> &'static S { panic!() }\nfn baz(x: &S) -> &S { x }\nfn want(f: for<'cx> fn(&'cx S) -> &'cx S) {}\nfn main() { want(foo); want(baz); }\n"), vec![]);
    // (a `let` annotation: the check takes the item's own tree; the local keeps fresh regions for its calls)
    let d = check("struct S;\nfn baz(x: &S) -> &S { x }\nfn main() { let g: for<'cx> fn(&'cx S) -> &'static S = baz; }\n");
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    assert_eq!(check("struct S;\nfn baz(x: &S) -> &S { x }\nfn f<'a>(x: &'a S) -> &'a S {\n    let g: for<'cx> fn(&'cx S) -> &'cx S = baz;\n    g(x)\n}\nfn main() { let s = S; f(&s); }\n"), vec![]);
}

/// A closure's call holds what the arguments its body makes its result of borrow (`|a| Some(a)`, `let some = Some;`),
/// as rustc infers the closure's one signature; not those its body only reads or calls with (`|k| m.get(k)`)
#[test]
fn part19_closure_call_results() {
    let t = "fn temp() -> String { String::from(\"Hello\") }\n";
    for body in ["let some = Some; let g = some(&temp());", "let some = |a| Some(a); let g = some(&temp());", "let some = |a| a; let g: &String = some(&temp());"] {
        let d = check(&format!("{t}fn main() {{\n    {body}\n    println!(\"{{g:?}}\");\n}}\n"));
        assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0716"), "{body}: {d:?}");
    }
    let d = check(&format!("{t}fn main() {{\n    let x = temp(); let some = |a| Some(a); let g = some(&x); drop(x);\n    println!(\"{{g:?}}\");\n}}\n"));
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("cannot move out of `x`"), "{d:?}");
    for body in [
        "let m = vec![temp()]; let look = |k: &String| m.iter().find(|x| *x == k); let g = look(&temp());",
        "let x = temp(); let f = |a: &String| a.len(); let g = f(&x); drop(x);",
        "let x = temp(); let f = |a: &String| -> String { a.clone() }; let g = f(&x); drop(x);",
        "let x = temp(); let f = |a: &String| -> &'static str { if a.is_empty() { \"e\" } else { \"n\" } }; let g = f(&x); drop(x);",
    ] {
        assert_eq!(check(&format!("{t}fn main() {{\n    {body}\n    println!(\"{{g:?}}\");\n}}\n")), vec![], "{body}");
    }
}

/// What a closure's body requires of its parameters (`let y: &'static u32 = x;`, `W::<&'static u32>(x)`) is required
/// of its calls' arguments, as rustc propagates a closure's requirements; and a body that writes a lifetime is checked
/// though nothing else asks for it (nll/user-annotations/adt-tuple-struct-calls.rs)
#[test]
fn part19_closure_requirements() {
    let w = "struct W<T>(T);\nfn id<T>(t: T) -> T { t }\n";
    for body in ["let f = |x| { let _y: &'static u32 = x; };", "let f = |x| W::<&'static u32>(x);", "let f = W::<&'static u32>;", "let f = |x| id::<&'static u32>(x);", "let f = Some::<&'static u32>;"] {
        let d = check(&format!("{w}fn main() {{\n    let c = 66;\n    {body}\n    f(&c);\n}}\n"));
        assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("does not live long enough"), "{body}: {d:?}");
    }
    for body in ["let c = 66; let f = W::<&u32>; f(&c);", "static C: u32 = 1; let f = |x| { let _y: &'static u32 = x; }; f(&C);"] {
        assert_eq!(check(&format!("{w}fn main() {{\n    {body}\n}}\n")), vec![], "{body}");
    }
    // (in a closure's body: `'static`, the function's 'a, and a constructor value that names it)
    let d = check("fn st() {\n    let _c = || {\n        let c = 66;\n        let _y: &'static u32 = &c;\n    };\n}\nfn named<'a>(x: &'a u32) -> &'a u32 {\n    let _c = || {\n        let c = 66;\n        let _y: &'a u32 = &c;\n    };\n    x\n}\nstruct S<T>(T);\nfn ctor<'a>(_: &'a u32) {\n    let _c = || {\n        let c = 66;\n        let f = S::<&'a u32>;\n        f(&c);\n    };\n}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![4, 10, 19], "{d:?}");
    assert_eq!(check("struct S<T>(T);\nfn ok<'a>(c: &'a u32) {\n    let _cl = || {\n        let f = S::<&'a u32>;\n        f(c);\n    };\n}\nfn ok2<'a>(c: &'a u32) -> S<&'a u32> {\n    let f = S::<&'a u32>;\n    f(c)\n}\nfn main() { ok(&1); ok2(&2); }\n"), vec![]);
}

/// An impl's constant whose type names the impl's lifetimes is of the regions its path writes on the self type
/// (nll/user-annotations/constant-in-expr-inherent-1.rs)
#[test]
fn part19_impl_const_regions() {
    let d = check("struct Foo<'a> { x: &'a u32 }\nimpl<'a> Foo<'a> {\n    const C: &'a u32 = &22;\n}\nfn foo<'a>(_: &'a u32) -> &'static u32 {\n    <Foo<'a>>::C\n}\nfn bar<'a>(_: &'a u32) -> &'static u32 {\n    Foo::<'a>::C\n}\nfn ok<'a>(_: &'a u32) -> &'a u32 {\n    <Foo<'a>>::C\n}\nfn ok2() -> &'static u32 {\n    <Foo<'static>>::C\n}\nfn ok3<'a>(_: &'a u32) -> &'static u32 {\n    Foo::C\n}\nfn main() { let f = Foo { x: &1 }; let _ = f.x; }\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![6, 9] && d.iter().all(|x| x.1.contains("lifetime may not live long enough")), "{d:?}");
}

/// The review of #109: a closure's body that writes a lifetime only in a method's turbofish is checked; a `let` that
/// shadows a parameter ends what the body requires of it; an impl's constant takes a lifetime written in a type
/// argument of its path (`Foo::<&'b u32>::C` with `impl<'a> Foo<&'a u32>`)
#[test]
fn part19_review() {
    let d = check("struct S;\nimpl S { fn take<T>(&self, _t: T) {} }\nfn main() {\n    let _c = || {\n        let c = 66;\n        S.take::<&'static u32>(&c);\n    };\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("static C: u32 = 1;\nfn main() {\n    let local = 5;\n    let f = |x| {\n        let x = &C;\n        let _y: &'static u32 = x;\n    };\n    f(&local);\n}\n"), vec![]);
    let d = check("struct Foo<T>(T);\nimpl<'a> Foo<&'a u32> {\n    const C: &'a u32 = &1;\n}\nfn f<'b>(_: &'b u32) -> &'b u32 {\n    Foo::<&'b u32>::C\n}\nfn g<'b>(_: &'b u32) -> &'static u32 {\n    Foo::<&'b u32>::C\n}\nfn main() { let x = 1; f(&x); g(&x); let _ = Foo(&x).0; }\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (a call through a fn pointer local takes the regions its type binds afresh: two calls relate neither argument
    // to the other; the result is still the argument's)
    for src in ["fn id(x: &u32) -> &u32 { x }\nfn f<'a, 'b>(a: &'a u32, b: &'b u32) -> (&'a u32, &'b u32) {\n    let g: fn(&u32) -> &u32 = id;\n    (g(a), g(b))\n}\nfn main() { let (x, y) = (1, 2); let _ = f(&x, &y); }\n", "fn id(x: &u32) -> &u32 { x }\nfn f<'a, 'b>(a: &'a u32, b: &'b u32) -> (&'a u32, &'b u32) {\n    let g = id;\n    (g(a), g(b))\n}\nfn h<'a, 'b>(a: &'a u32, b: &'b u32) -> (&'a u32, &'b u32) {\n    let g: for<'x> fn(&'x u32) -> &'x u32 = id;\n    (g(a), g(b))\n}\nfn main() { let (x, y) = (1, 2); let _ = f(&x, &y); let _ = h(&x, &y); }\n", "fn id<'x>(x: &'x u32) -> &'x u32 { x }\nfn f<'a, 'b>(a: &'a u32, b: &'b u32) -> (&'a u32, &'b u32) {\n    let g: fn(&u32) -> &u32 = id;\n    (g(a), g(b))\n}\nfn h<'a, 'b>(a: &'a u32, b: &'b u32) -> (&'a u32, &'b u32) {\n    let g = id;\n    (g(a), g(b))\n}\nfn main() { let (x, y) = (1, 2); let _ = f(&x, &y); let _ = h(&x, &y); }\n"] {
        assert_eq!(check(src), vec![], "{src}");
    }
    let d = check("fn id(x: &u32) -> &u32 { x }\nfn f1<'a>(x: &'a u32) -> &'static u32 {\n    let g: fn(&u32) -> &u32 = id;\n    g(x)\n}\nfn f2<'a>(x: &'a u32) -> &'static u32 {\n    let g = id;\n    g(x)\n}\nfn f3<'a>(x: &'a u32) -> &'a u32 {\n    let g = id;\n    let _ = g(&5);\n    g(x)\n}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![4, 8] && d.iter().all(|x| x.1.contains("must outlive `'static`")), "{d:?}");
    // (a method's turbofish in a closure's body is required of its calls' arguments too, the receiver's type known)
    let d = check("struct S;\nimpl S {\n    fn take<T>(&self, _: T) {}\n}\nfn main() {\n    let local = 1;\n    let f = |x| S.take::<&'static u32>(x);\n    f(&local);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("struct S;\nimpl S {\n    fn take<T>(&self, _: T) {}\n}\nfn main() {\n    let local = 1;\n    let s = S;\n    let f = |x| s.take::<&u32>(x);\n    f(&local);\n    static C: u32 = 2;\n    let g = |x| S.take::<&'static u32>(x);\n    g(&C);\n}\n"), vec![]);
    // (on a generic impl, the turbofish writes the method's own parameters, which come after the impl's)
    let d = check("struct S<A>(A);\nimpl<A> S<A> {\n    fn take<T>(&self, _: T) {}\n}\nfn main() {\n    let s = S(1u8);\n    let local = 1;\n    let f = |x| s.take::<&'static u32>(x);\n    f(&local);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 9 && d[0].1.contains("does not live long enough"), "{d:?}");
    assert_eq!(check("struct S<A>(A);\nimpl<A> S<A> {\n    fn take<T>(&self, _: T) {}\n}\nfn main() {\n    let s = S(1u8);\n    let local = 1;\n    let f = |x| s.take::<&u32>(x);\n    f(&local);\n}\n"), vec![]);
}

/// A closure whose result is tied to a parameter its bound binds, returning what it captures: the function's region
/// must outlive every region the bound binds ("lifetime may not live long enough", as rustc). Not where the bound has
/// the callee's lifetimes, through which the parameters' implied bounds relate them (closures/explicit-closure-lifetime-
/// issue-87290.rs)
#[test]
fn part20_closure_result_placeholder() {
    let d = check("fn take<F: FnMut(&isize) -> &isize>(_f: F) {}\nfn take2<F: for<'z> FnMut(&'z isize) -> &'z isize>(_f: F) {}\nfn t4<'x>(x: &'x isize) {\n    take(|_z| x);\n}\nfn t5<'x>(x: &'x isize) {\n    take2(|_z| x);\n}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![4, 7] && d.iter().all(|x| x.1.contains("lifetime may not live long enough")), "{d:?}");
    assert_eq!(check("fn take<F: FnMut(&isize) -> &isize>(_f: F) {}\nfn t<'x>(_x: &'x isize) {\n    take(|z| z);\n}\npub fn f<'a>(_: &'a i32, _: impl FnOnce(&mut &mut &'a i32)) {}\npub fn h<'a>(p: &'a i32) {\n    f(p, |x: &mut &mut &'a i32| {\n        let _: &mut &mut &'a i32 = x;\n    })\n}\nfn main() {}\n"), vec![]);
}

/// A closure boxed where a `Box<dyn Fn(..)>` is expected (a `let` annotation, a turbofish): the trait object is its
/// signature, as for `&|x| ..` where a `&dyn Fn(..)` is (lifetimes/closure-lifetime-bounds-10291.rs)
#[test]
fn part20_boxed_closure_signature() {
    let d = check("fn t1<'x>(x: &'x isize) {\n    let _f: Box<dyn for<'z> FnMut(&'z isize) -> &'z isize> = Box::new(|_z| x);\n}\nfn t2<'x>(x: &'x isize) {\n    drop::<Box<dyn for<'z> FnMut(&'z isize) -> &'z isize>>(Box::new(|_z| {\n        x\n    }));\n}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![2, 6], "{d:?}");
    assert_eq!(check("fn t<'x>(_x: &'x isize) {\n    let mut f: Box<dyn FnMut(&isize) -> isize> = Box::new(|z| *z + 1);\n    let g: Box<dyn Fn(&str) -> &str> = Box::new(|s| s.trim());\n    println!(\"{} {}\", f(&1), g(\" a \"));\n}\nfn main() { t(&1); }\n"), vec![]);
}

/// A region of a local of the function a closure is in, captured: from outside, so a region the closure's signature
/// binds must not flow into it ("borrowed data escapes outside of closure", E0521 in rustc: `ay = z` with `ay = &y`
/// captured; regions/regions-nested-fns.rs)
#[test]
fn part20_capture_escape() {
    let d = check("fn ignore<T>(_t: T) {}\nfn a<'x>(x: &'x isize) {\n    let y = 3;\n    let mut ay = &y;\n    ignore::<Box<dyn for<'z> FnMut(&'z isize)>>(Box::new(|z| {\n        ay = z;\n    }));\n    let _ = (x, ay);\n}\nfn b<'x>(x: &'x isize) {\n    let mut ay = x;\n    let mut f = |z: &isize| { ay = z; };\n    f(&1);\n    let _ = ay;\n}\nfn c(v: &mut Vec<&isize>) {\n    let mut f = |z: &isize| { v.push(z); };\n    f(&1);\n}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![6, 12, 17], "{d:?}");
    assert!(d[0].1.contains("escapes outside of closure") && d[1].1.contains("escapes outside of closure"), "{d:?}");
    assert_eq!(check("fn main() {\n    let y = 3;\n    let mut ay = &y;\n    let mut f = |z| { ay = z; };\n    f(&4);\n    let _ = ay;\n}\n"), vec![]);
}

/// A closure's parameter annotated with one of the function's lifetimes where its bound binds the region
/// (`|x: &'x u32|` for `F: Fn(&u32)`): the closure must take every region there ("lifetime may not live long enough",
/// closures/closure-expected-type/expect-region-supply-region-2.rs). Not the callee's lifetime (`F: Fn(&'a u32)`)
#[test]
fn part20_annotated_param_bound() {
    let d = check("fn take<F: Fn(&u32)>(_f: F) {}\nfn take2<'a, F: Fn(&'a u32)>(_: &'a u32, _f: F) {}\nfn take3<F: Fn(&u32) -> u32>(_f: F) {}\nfn g1<'x>(y: &'x u32) { take(|x: &'x u32| { let _ = (x, y); }); }\nfn g2<'x>(y: &'x u32) { take2(y, |x: &'x u32| { let _ = x; }); }\nfn g3() { take(|_x: &'static u32| {}); }\nfn g4() { take3(|x: &u32| *x); take(|_x: &'_ u32| {}); }\nfn main() { g1(&1); g2(&1); g3(); g4(); }\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![4, 6] && d.iter().all(|x| x.1.contains("lifetime may not live long enough")), "{d:?}");
}

#[test]
fn part20_closure_holds_call_args() {
    // (a closure made where nothing was expected, its parameter a reference: the region is its type's, so what its
    // calls' arguments borrow is held while the closure is used)
    let d = check("fn main() {\n    let g = |x| { let _: &u32 = x; };\n    let mut a = 1;\n    g(&a);\n    a = 2;\n    g(&a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("because it is borrowed"), "{d:?}");
    // (also through a reference to it, which the closure it points to holds them for)
    let d = check("fn main() {\n    let g = |x| { let _: &u32 = x; };\n    let mut a = 1;\n    let r = &g;\n    r(&a);\n    a = 2;\n    g(&a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("because it is borrowed"), "{d:?}");
    assert_eq!(check("fn main() {\n    let g = |x| { let _: &u32 = x; };\n    let mut a = 1;\n    let r = &g;\n    r(&a);\n    a = 2;\n    let _ = a;\n}\n"), vec![]);
    // (also called through parentheses: `(g)(&a)`)
    let d = check("fn main() {\n    let g = |x| { let _: &u32 = x; };\n    let mut a = 1;\n    (g)(&a);\n    a = 2;\n    (g)(&a);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let f = |_| {};\n    for a in [1] {\n        f(&a);\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("does not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let m = |x| { let _: &str = x; };\n    let st = String::new();\n    m(st.as_str());\n    drop(st);\n    m(\"b\");\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("because it is borrowed"), "{d:?}");
    // (not a closure whose parameter's type is written (one region for each call), nor one a bound gives its
    // signature, nor one not used after)
    assert_eq!(check("struct S<F: Fn(&u32)> {\n    f: F,\n}\nfn hold<F: Fn(&u32)>(f: F) -> F {\n    f\n}\nfn main() {\n    let k = |x: &u32| { let _ = x; };\n    let mut d = 1;\n    k(&d);\n    d = 2;\n    k(&d);\n    let s = S { f: |x| { let _ = x; } };\n    let mut b = 1;\n    (s.f)(&b);\n    b = 2;\n    (s.f)(&b);\n    let h = hold(|x| { let _ = x; });\n    let mut c = 1;\n    h(&c);\n    c = 2;\n    h(&c);\n    let g = |x| { let _: &u32 = x; };\n    let mut a = 1;\n    g(&a);\n    a = 2;\n    let _ = a;\n}\n"), vec![]);
}

#[test]
fn part20_closure_fnptr_annotated() {
    // (a closure where a fn pointer type binds the region of a parameter annotated with the function's lifetime or
    // 'static: that lifetime would have to be every region there)
    let d = check("fn test<'a>() {\n    let _: fn(&()) = |_: &'a ()| {};\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("fn main() {\n    let g: fn(&u32) = |_: &'static u32| {};\n    g(&1);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (passed to a parameter of such a type, a summary's or not)
    for src in ["fn want(_f: fn(&u32)) {}\nfn main() {\n    want(|_: &'static u32| {});\n}\n", "fn want<'b>(_f: for<'x> fn(&'x u32) -> &'x u32, _y: &'b u32) {}\nfn main() {\n    want(|x: &'static u32| x, &1);\n}\n"] {
        let d = check(src);
        assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{src}: {d:?}");
    }
    // (a closure cast to such a type, as in a `let`)
    let d = check("fn main() {\n    let f = (|_: &'static u32| {}) as fn(&u32);\n    f(&1);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (a struct with no lifetime parameters behind the reference (`&S`): its path's mark stands for no region)
    for (src, line) in [("struct S;\nfn main() {\n    let _: fn(&S) = |_: &'static S| {};\n}\n", 3), ("struct S;\nfn want<'b>(_f: fn(&S), _y: &'b u32) {}\nfn main() {\n    want(|_: &'static S| {}, &1);\n}\n", 4)] {
        let d = check(src);
        assert!(d.len() == 1 && d[0].0 == line && d[0].1.contains("lifetime may not live long enough"), "{src}: {d:?}");
    }
    assert_eq!(check("fn want(_f: fn(&u32)) {}\nfn want2<'a>(_f: fn(&'a u32), _x: &'a u32) {}\nfn want3(_f: fn(&'static u32)) {}\nstatic X: u32 = 1;\nfn main() {\n    want2(|_: &'static u32| {}, &X);\n    want3(|_: &'static u32| {});\n    want(|_: &u32| {});\n}\n"), vec![]);
    let d = check("fn b<'a>(_: &'a ()) {\n    let _: for<'x> fn(&'x ()) = |_: &'static ()| {};\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (not where the type names the lifetime too, nor an annotation that names none)
    assert_eq!(check("fn a<'a>(_: &'a ()) {\n    let _: fn(&'a ()) = |_: &'a ()| {};\n    let _: fn(&()) = |_: &()| {};\n    let _: fn(&'static ()) = |_: &'static ()| {};\n    let f: fn(&'a (), &()) = |_: &'a (), _| {};\n    f(&(), &());\n}\nfn main() {}\n"), vec![]);
}

/// Polonius Alpha (issue #1): a reborrow returned in one branch is live only where what holds it is live, an
/// assignment to a part of a local kills the loans through the reference it held, `for x in v.iter_mut()` with v a
/// reference reborrows `*v`, and a cast to a number holds nothing. Each was checked against rustc 1.102-nightly
/// (Polonius Alpha) and 1.97 (NLL)
#[test]
fn polonius_alpha() {
    let ok = |src: &str| {
        let d = check_ed(src, 2021);
        assert!(d.is_empty(), "{src}\n{d:?}");
    };
    // (a borrow conflict: E0499 / E0502 / E0506 and their kin, not another error)
    let err = |src: &str| {
        let d = check_ed(src, 2021);
        assert!(!d.is_empty() && d.iter().all(|x| x.1.contains("borrow")), "{src}\n{d:?}");
    };
    // (accepted by Alpha, rejected by NLL)
    ok("fn f<'a>(a: &'a mut i32) -> &'a mut i32 {\n    let b = &mut *a;\n    if true { b } else { a }\n}\nfn main() {}\n");
    ok("fn f<'a>(a: &'a mut Option<i32>) -> &'a mut i32 {\n    match a.as_mut() {\n        Some(v) => v,\n        None => {\n            *a = Some(0);\n            a.as_mut().unwrap()\n        }\n    }\n}\nfn main() {}\n");
    ok("fn f<'a>(v: &'a mut Vec<i32>) -> &'a mut i32 {\n    if let Some(x) = v.first_mut() {\n        return x;\n    }\n    v.push(0);\n    v.last_mut().unwrap()\n}\nfn main() {}\n");
    ok("fn g(list: &mut [Option<u8>]) -> &mut Option<u8> {\n    for i in list.iter_mut() {\n        if i.is_none() {\n            return i;\n        }\n    }\n    &mut list[0]\n}\nfn main() {}\n");
    // (accepted by both: assignments to a part of a local, and casts)
    let list = "struct List<T> { value: T, next: Option<Box<List<T>>> }\n";
    ok(&format!("{list}fn f<T>(mut list: Box<&mut List<T>>) -> Vec<&mut T> {{\n    let mut result = vec![];\n    loop {{\n        result.push(&mut list.value);\n        if let Some(n) = list.next.as_mut() {{\n            *list = n;\n        }} else {{\n            return result;\n        }}\n    }}\n}}\nfn main() {{}}\n"));
    ok(&format!("{list}fn f<T>(mut list: (&mut List<T>,)) -> Vec<&mut T> {{\n    let mut result = vec![];\n    loop {{\n        result.push(&mut list.0.value);\n        if let Some(n) = list.0.next.as_mut() {{\n            list.0 = n;\n        }} else {{\n            return result;\n        }}\n    }}\n}}\nfn main() {{}}\n"));
    ok(&format!("{list}fn f<'a>(mut list: &'a mut List<i32>, out: &mut Vec<&'a mut i32>) {{\n    loop {{\n        out.push(&mut list.value);\n        let n = list.next.as_mut().unwrap();\n        list = n;\n    }}\n}}\nfn main() {{}}\n"));
    ok("fn g(list: &mut [u8]) -> &mut u8 { &mut list[0] }\nfn main() {\n    let mut l = [1u8];\n    let v = g(&mut l);\n    assert_eq!(v as *mut u8 as usize, l.as_ptr() as usize);\n}\n");
    // (a returned borrow is not held by `self`, whose type names the region it is returned for: the loop takes a new
    // borrow of `self.b` each turn)
    ok(&"struct D { b: B }\nstruct B;\nimpl B {\n    fn fill(&mut self) -> &[u8] { &[] }\n}\nfn dec(_: &[u8]) -> Option<&str> { None }\nimpl D {\n    fn next<'a>(&'a mut self) -> &'a str {\n        loop {\n            let buf = self.b.fill();\n            if let Some(s) = dec(buf) {\n%s                return s;\n            }\n        }\n    }\n}\nfn main() {}\n".replace("%s", ""));
    // (rejected by both)
    err("fn f<'a>(a: &'a mut i32) -> &'a mut i32 {\n    let b = &mut *a;\n    *a += 1;\n    b\n}\nfn main() {}\n");
    err(&"struct D { b: B }\nstruct B;\nimpl B {\n    fn fill(&mut self) -> &[u8] { &[] }\n}\nfn dec(_: &[u8]) -> Option<&str> { None }\nimpl D {\n    fn next<'a>(&'a mut self) -> &'a str {\n        loop {\n            let buf = self.b.fill();\n            if let Some(s) = dec(buf) {\n%s                return s;\n            }\n        }\n    }\n}\nfn main() {}\n".replace("%s", "                self.b.fill();\n"));
    err("struct D<'a> { r: Option<&'a i32>, v: i32 }\nimpl<'a> D<'a> {\n    fn f(&'a mut self) -> &'a i32 {\n        let x = &self.v;\n        self.r = Some(x);\n        self.v = 1;\n        x\n    }\n}\nfn main() {}\n");
    err("fn f<'a>(a: &'a mut i32) -> &'a mut i32 {\n    let b = &mut *a;\n    let c = b;\n    *a += 1;\n    c\n}\nfn main() {}\n");
    err("fn f<'a>(v: &'a mut Vec<i32>) -> &'a i32 {\n    let r = &v[0];\n    v.push(1);\n    r\n}\nfn main() {}\n");
    err("fn id<T>(t: T) -> T { t }\nfn f<'a>(a: &'a mut i32) -> &'a mut i32 {\n    let r = id(&mut *a);\n    *a += 1;\n    r\n}\nfn main() {}\n");
    err("fn f<'a>(a: &'a mut i32) -> Option<&'a mut i32> {\n    let b = Some(&mut *a);\n    *a += 1;\n    b\n}\nfn main() {}\n");
    err("fn f<'a>(a: &'a mut i32, out: &mut Option<&'a i32>) {\n    let b = &*a;\n    *out = Some(b);\n    *a += 1;\n}\nfn main() {}\n");
    err("fn f(v: &mut Vec<i32>) {\n    for x in v.iter_mut() {\n        v.push(*x);\n    }\n}\nfn main() {}\n");
    err("fn f<'a>(a: &'a mut i32, n: i32) -> &'a mut i32 {\n    let mut i = 0;\n    loop {\n        let b = &mut *a;\n        if i == n {\n            return b;\n        }\n        i += 1;\n        *a += 1;\n        let _ = &b;\n    }\n}\nfn main() {}\n");
    // (rejected by both: two reborrows in one returned value, made in it or through a local read in it (PR #104's
    // review): a reborrow returned is live from where the returned value reads or makes it to the return)
    for body in [
        "(&mut *x, &mut *x)",
        "[&mut *x, &mut *x]",
        "(&mut *x, { *x += 1; &mut *x })",
        "{ let a = &mut *x; (a, &mut *x) }",
        "{ let a = &mut *x; let b = &mut *x; (a, b) }",
        "if true { (&mut *x, &mut *x) } else { panic!() }",
        "match 1 { 1 => (&mut *x, &mut *x), _ => panic!() }",
    ] {
        err(&format!("fn f<'a>(x: &'a mut i32) -> (&'a mut i32, &'a mut i32) {{\n    {body}\n}}\nfn main() {{}}\n").replace("[&mut *x, &mut *x]", "{ let [a, b] = [&mut *x, &mut *x]; (a, b) }"));
    }
    err("fn f<'a>(x: &'a mut i32) -> (&'a mut i32, &'a mut i32) {\n    return (&mut *x, &mut *x);\n}\nfn main() {}\n");
    err("fn f<'a>(x: &'a mut i32) -> Option<(&'a mut i32, &'a i32)> {\n    Some((&mut *x, &*x))\n}\nfn main() {}\n");
    // (the two reborrows are E0499 where rustc reports it, at the second)
    let d = check_ed("fn f<'a>(x: &'a mut i32) -> (&'a mut i32, &'a mut i32) {\n    (&mut *x, &mut *x)\n}\nfn main() {}\n", 2021);
    // (the second `&mut *x` reads `*x` first, which is where zustc reports the conflict with the first, at 2:11)
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("`*x` because it was mutably borrowed (at 2:11)"), "{d:?}");
    // (accepted by Alpha: the returned reborrow made in a loop, which goes on with a new borrow when it does not return)
    ok("fn f<'a>(x: &'a mut i32, n: i32) -> &'a mut i32 {\n    let mut i = 0;\n    loop {\n        let b = &mut *x;\n        if i == n {\n            return b;\n        }\n        i += 1;\n    }\n}\nfn main() {}\n");
}

#[test]
fn part21_fn_item_coerced_wf() {
    // (a fn item coerced to an annotation's fn pointer type: its signature's types are well formed (`&'a &'b ()` needs
    // 'b: 'a), a generic item's type arguments solved from the annotation, a hole's regions fresh and the other parts'
    // as written)
    for src in ["static UNIT: &'static &'static () = &&();\nfn foo<'a, 'b>(_: &'a &'b (), v: &'b u32) -> &'a u32 { v }\nfn bad<'a>(x: &'a u32) -> &'static u32 {\n    let f: fn(_, &'a u32) -> &'static u32 = foo;\n    f(UNIT, x)\n}\nfn main() {}\n", "static UNIT: &'static &'static () = &&();\nfn foo<'a, 'b, T>(_: &'a &'b (), v: &'b T) -> &'a T { v }\nfn bad<'a, T>(x: &'a T) -> &'static T {\n    let f: fn(&'static &'static (), &'a T) -> &'static T = foo;\n    f(UNIT, x)\n}\nfn main() {}\n"] {
        let d = check(src);
        assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("lifetime may not live long enough"), "{src}: {d:?}");
    }
    assert_eq!(check("static UNIT: &'static &'static () = &&();\nfn foo<'a, 'b, T>(_: &'a &'b (), v: &'b T) -> &'a T { v }\nfn id<T>(x: &T) -> &T { x }\nfn pair<T, U>(t: T, _u: U) -> T { t }\nfn ok1<'a, T>(x: &'a T) -> &'a T {\n    let f: fn(_, &'a T) -> &'a T = foo;\n    f(UNIT, x)\n}\nfn ok2<'a>(x: &'a u32) -> &'a u32 {\n    let f: fn(&u32) -> &u32 = id;\n    let g: for<'z> fn(&'z u32) -> &'z u32 = id;\n    let h: fn(&'a u32, u8) -> &'a u32 = pair;\n    let _ = g(x);\n    let _ = h(x, 1);\n    f(x)\n}\nfn ok3(x: &'static u32) -> &'static u32 {\n    let f: fn(&'static &'static (), &'static u32) -> &'static u32 = foo;\n    f(UNIT, x)\n}\nfn main() {\n    let x = 1;\n    ok1(&x);\n    ok2(&x);\n    ok3(&5);\n}\n"), vec![]);
    // (an annotation with holes whose result elides its region keeps the result its parameter's, as one binder: the
    // whole is fresh then, as before)
    let d = check("fn first<T>(x: &u32, _y: T) -> &u32 {\n    x\n}\nfn bad<'a>(x: &'a u32) -> &'static u32 {\n    let f: fn(&u32, _) -> &u32 = first::<u8>;\n    f(x, 0)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (not where the fn pointer type binds a region: rustc accepts it (#25860,
    // implied-bounds-on-nested-references-plus-variance-2.rs))
    assert_eq!(check("static UNIT: &'static &'static () = &&();\nfn foo<'a, 'b, T>(_: &'a &'b (), v: &'b T, _: &()) -> &'a T { v }\nfn bad<'a, T>(x: &'a T) -> &'static T {\n    let f: fn(_, &'a T, &()) -> &'static T = foo;\n    f(UNIT, x, &())\n}\nfn main() {}\n"), vec![]);
}

#[test]
fn part21_deref_coercion_copies_inner() {
    // (a deref coercion of `c: &'1 &'a U` to a `&U` is the reborrow `&**c`: through the shared `&'a U` only, so it
    // holds what `*c` holds, not the loan c is (rustc accepts these; main had false E0515 / "lifetime may not live
    // long enough"))
    assert_eq!(check("fn first<'a>(s: &'a String) -> Option<&'a str> {\n    let parts: Vec<&'a str> = s.split('|').collect();\n    if let [commit, ..] = &parts[..] { Some(commit) } else { None }\n}\nfn second<'a>(s: &'a String) -> &'a str {\n    let parts: Vec<&'a str> = s.split('|').collect();\n    let c: &&'a str = &parts[0];\n    c\n}\nfn main() {\n    let s = String::from(\"a|b\");\n    let _ = first(&s);\n    let _ = second(&s);\n}\n"), vec![]);
    assert_eq!(check("fn f<'a>(x: &'a mut &'static u32) -> &'static u32 { x }\nfn h<'a, 'b>(x: &'a &'b u32) -> &'b u32 { x }\nfn main() {}\n"), vec![]);
    // (not an unsizing to a trait object, which keeps the outer reference: `&'a &'static u32` as `&'static dyn Tr` needs
    // 'a: 'static)
    let d = check("trait Tr {}\nimpl<'x> Tr for &'x u32 {}\nfn bad<'a>(x: &'a &'static u32) -> &'static dyn Tr {\n    x\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (an owned value behind the inner reference is still the local's: E0515)
    let d = check("fn bad1<'a>(s: &'a String) -> &'a String {\n    let v: Vec<String> = vec![s.clone()];\n    let c: &String = &v[0];\n    let d: &&String = &c;\n    d\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5, "{d:?}");
}

#[test]
fn part21_ref_mut_let_invariant() {
    // (a `ref mut` binding of a place in a `let` with a type written: the place is of that type both ways, a `&mut`
    // being invariant (mir/field-projection-mutating-context2.rs); `(x.0)(&string)` is a deref coercion, no borrow of
    // string kept)
    let d = check("struct Foo<T>(T);\nfn foo<'a>(mut x: Foo<fn(&'a str)>, string: &'a str) {\n    let Foo(ref mut y): Foo<fn(&'static str)> = x;\n    *y = |_s| {};\n    (x.0)(&string);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("struct Foo<T>(T);\nfn ok1<'a>(mut x: Foo<fn(&'a str)>) {\n    let Foo(ref mut y): Foo<fn(&'a str)> = x;\n    let _ = y;\n    let mut t = (1u32, 2u32);\n    let (ref mut a, _b): (u32, u32) = t;\n    *a = 3;\n    let s: &'static u32 = &5;\n    let (ref mut r,): (&'a u32,) = (s,);\n    let _ = r;\n    let _ = &mut x;\n}\nfn bad2<'a, 'b: 'a>(mut x: Foo<&'b u32>) {\n    let Foo(ref mut y): Foo<&'a u32> = x;\n    let _ = y;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 14 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
}

#[test]
fn part22_projection_annotations() {
    // (a projection written as a `let`'s type whose associated type's value names lifetimes: of the regions the value
    // writes, the impl's lifetimes those the self type writes (nll/user-annotations/normalization.rs))
    let d = check("trait Foo { type Out; }\nimpl Foo for () { type Out = &'static u32; }\nimpl<'a> Foo for &'a () { type Out = &'a u32; }\nfn main() {\n    let a = 22;\n    let _: <() as Foo>::Out = &a;\n}\nfn h() {\n    let a = 22;\n    let _: <&'static () as Foo>::Out = &a;\n}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![6, 10] && d.iter().all(|x| x.1.contains("does not live long enough")), "{d:?}");
    let d = check("trait Foo { type Out; }\nimpl<'a> Foo for &'a () { type Out = &'a u32; }\nfn g<'a>(r: &'a u32) -> &'static u32 {\n    let x: <&'a () as Foo>::Out = r;\n    let y: <&'static () as Foo>::Out = x;\n    y\n}\nfn main() { let v = 1; g(&v); }\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("trait Foo { type Out; }\nimpl Foo for () { type Out = &'static u32; }\nimpl<'a> Foo for &'a () { type Out = &'a u32; }\nstatic S: u32 = 3;\nfn f<'a>(r: &'a u32) -> &'a u32 {\n    let x: <&'a () as Foo>::Out = r;\n    let a = 22;\n    let _: <&'_ () as Foo>::Out = &a;\n    let _: <() as Foo>::Out = &S;\n    let _: <() as Foo>::Out = &5;\n    x\n}\nfn main() { let v = 1; f(&v); }\n"), vec![]);
    // (a parameter of such a type: what its value implies is known (`'a: 'static` here); main had a false error)
    assert_eq!(check("trait Tr {\n    type Ty;\n}\nimpl<T: 'static> Tr for T {\n    type Ty = &'static T;\n}\nfn test<'a>(x: &'a u8, _wf: <&'a u8 as Tr>::Ty) -> &'static u8 { x }\nfn main() {\n    let _: &'static u8 = test(&3, &&3);\n}\n"), vec![]);
}

#[test]
fn part22_projection_review() {
    // (a `let` with no initializer: the projection's tree, which the assignment flows into)
    let d = check("trait Foo { type Out; }\nimpl Foo for () { type Out = &'static u32; }\nfn f(r: &u32) {\n    let x: <() as Foo>::Out;\n    x = r;\n    let _ = x;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("trait Foo { type Out; }\nimpl Foo for () { type Out = &'static u32; }\nstatic S: u32 = 3;\nfn f() -> u32 {\n    let x: <() as Foo>::Out;\n    x = &S;\n    *x\n}\nfn main() {}\n"), vec![]);
    // (an impl's type argument in its self type: the written type's part there, `&'static u32` of `W<&'static u32>`)
    let d = check("trait Foo { type Out; }\nstruct W<T>(T);\nimpl<T> Foo for W<T> { type Out = (&'static u32, T); }\nfn f(anchor: &'static u32) {\n    let local = 3;\n    let _: <W<&'static u32> as Foo>::Out = (anchor, &local);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("does not live long enough"), "{d:?}");
    // (an impl's lifetime next to a type argument with regions: matched where the self type has it)
    let d = check("trait Foo { type Out; }\nstruct W<'a, T>(&'a u8, T);\nimpl<'a, T> Foo for W<'a, T> { type Out = &'a u32; }\nfn f(r: &u32) {\n    let _: <W<'static, &'static u32> as Foo>::Out = r;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (an impl's lifetime in a fn pointer self type)
    let d = check("trait Foo { type Out; }\nimpl<'a> Foo for fn(&'a ()) { type Out = &'a u32; }\nfn f(r: &u32) {\n    let _: <fn(&'static ()) as Foo>::Out = r;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("trait Foo { type Out; }\nimpl<'a> Foo for fn(&'a ()) { type Out = &'a u32; }\nstatic S: u32 = 1;\nfn f<'b>(r: &'b u32) -> &'b u32 {\n    let _: <fn(&'static ()) as Foo>::Out = &S;\n    let x: <fn(&'b ()) as Foo>::Out = r;\n    x\n}\nfn main() {}\n"), vec![]);
    assert_eq!(check("trait Foo { type Out; }\nstruct W<T>(T);\nimpl<T> Foo for W<T> { type Out = (&'static u32, T); }\nstruct V<'a, T>(&'a u8, T);\nimpl<'a, T> Foo for V<'a, T> { type Out = &'a u32; }\nstatic S: u32 = 3;\nfn f<'b>(anchor: &'static u32, r: &'b u32) -> &'b u32 {\n    let _: <W<&'static u32> as Foo>::Out = (anchor, anchor);\n    let _: <W<&'b u32> as Foo>::Out = (anchor, r);\n    let _: <V<'static, &'b u32> as Foo>::Out = &S;\n    let x: <V<'b, &'static u32> as Foo>::Out = r;\n    x\n}\nfn main() {}\n"), vec![]);
}

#[test]
fn part22_closure_fnptr_named() {
    // (a fn pointer type that names a lifetime where a closure annotates its parameter: the type's region outlives
    // the annotation's, as the closure takes what the type gives. In a cast of a local, a `let`, a cast and a call)
    for (src, line) in [
        ("fn f<'a>(_: &'a u32) {\n    let c = |_: &'static u32| {};\n    let _ = c as fn(&'a u32);\n}\nfn main() {}\n", 3),
        ("fn f<'a>(_: &'a u32) {\n    let _: fn(&'a u32) = |_: &'static u32| {};\n}\nfn main() {}\n", 2),
        ("fn f<'a>(_: &'a u32) {\n    let _ = (|_: &'static u32| {}) as fn(&'a u32);\n}\nfn main() {}\n", 2),
        ("fn want<'a>(_: &'a u32, _f: fn(&'a u32)) {}\nfn f<'a>(x: &'a u32) {\n    want(x, |_: &'static u32| {});\n}\nfn main() {}\n", 3),
    ] {
        let d = check(src);
        assert!(d.len() == 1 && d[0].0 == line && d[0].1.contains("lifetime may not live long enough"), "{src}: {d:?}");
    }
    let g = |w: &str| format!("fn f<'a, 'b>(_: &'a u32, _: &'b u32) where {w} {{\n    let _: fn(&'a u32) = |_: &'b u32| {{}};\n}}\nfn g<'a, 'b>(_: &'a u32, _: &'b u32) where {w} {{\n    let c = |_: &'b u32| {{}};\n    let _ = c as fn(&'a u32);\n}}\nfn main() {{}}\n");
    let d = check(&g("'b: 'a"));
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![2, 6], "{d:?}");
    assert_eq!(check(&g("'a: 'b")), vec![]);
    assert_eq!(check("fn f<'a>(_: &'a u32) {\n    let c = |_: &'a u32| {};\n    let _ = c as fn(&'static u32);\n    let _: fn(&'a u32) = |_: &'a u32| {};\n}\nfn main() {}\n"), vec![]);
}

#[test]
fn part22_local_closure_cast() {
    // (a closure held by a local and cast to a fn pointer type: its annotated parameters against the regions the type
    // binds, reported at the cast (E0308 in rustc, there))
    let d = check("fn main() {\n    let c = |_: &'static u32| {};\n    let f = c as fn(&u32);\n    f(&1);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    assert_eq!(check("fn main() {\n    let c = |_: &u32| {};\n    let f = c as fn(&u32);\n    f(&1);\n    let d = |_: &'static u32| {};\n    let g = d as fn(&'static u32);\n    g(&1);\n}\n"), vec![]);
}

#[test]
fn part23_placeholder_outlived_from_outside() {
    // (a closure's region from outside exempts only a placeholder it is known to outlive: `&'b u32` beside `&'a u32`
    // implies nothing of 'b, so returning a capture for every 'b needs 'x: 'static)
    one_error("fn take<'a, F>(_x: &'a u32, _f: F) where F: for<'b> FnOnce(&'b u32, &'a u32) -> &'b u32 {}\nfn bad<'x>(x: &'x u32) {\n    take(x, |_, _| x);\n}\nfn main() {}\n", 3);
}

#[test]
fn part23_placeholder_bound_type_args() {
    // (a method of a placeholder's bound whose trait's type arguments name lifetimes: the call's argument is of the
    // bound's `&'a isize` (E0597), and the result of a `for<'a>` bound's holds what the argument borrows (E0506))
    let src = |b: &str| format!("trait FnLike<A, R> {{ fn call(&self, arg: A) -> R; }}\nfn c<'a, F: FnLike<{b}>>(f: F) {{\n    let x: isize = 3;\n    let y = f.call(&x);\n    drop(y);\n}}\nfn main() {{}}\n");
    for b in ["&'a isize, &'a isize", "&'a isize, u8"] {
        let d = check(&src(b));
        assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("does not live long enough"), "{b}: {d:?}");
    }
    let d = check("trait FnLike<A, R> { fn call(&self, arg: A) -> R; }\nfn call_repeatedly<F>(f: F) where F: for<'a> FnLike<&'a isize, &'a isize> {\n    let mut x = 3;\n    let y = f.call(&x);\n    x = 5;\n    drop(y);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot assign to `x` because it is borrowed"), "{d:?}");
    assert_eq!(check("trait FnLike<A, R> { fn call(&self, arg: A) -> R; }\nfn a<'a, F: FnLike<&'a isize, &'a isize>>(f: F, x: &'a isize) -> &'a isize {\n    f.call(x)\n}\nfn b<F>(f: F) where F: for<'a> FnLike<&'a isize, &'a isize> {\n    let mut x: isize = 3;\n    f.call(&x);\n    f.call(&x);\n    x = 5;\n    let _ = x;\n}\nfn c<'z, F: FnLike<&'z isize, u8>>(f: F) -> u8 {\n    static S: isize = 1;\n    f.call(&S)\n}\nfn take<'a, F>(_x: &'a u32, _f: F) where F: for<'b> FnOnce(&'b u32, &'a u32) -> &'b u32 {}\nfn d<'x>(x: &'x u32) {\n    take(x, |y, _| y);\n}\nfn e<'a>(_: &'a i32, _: impl FnOnce(&mut &mut &'a i32)) {}\nfn g<'a>(p: &'a i32) { e(p, |x: &mut &mut &'a i32| { let _: &mut &mut &'a i32 = x; }) }\nfn main() {}\n"), vec![]);
}

#[test]
fn part23_diverging_let_annotation_wf() {
    // (a `let` whose initializer diverges: its annotation's type is well formed all the same, a named binding and `_`
    // (regions/regions-outlives-projection-container-wc.rs))
    let d = check("struct S<'b>(&'b ());\nfn f<'a, 'b>() {\n    let _: &'a S<'b> = loop {};\n}\nstruct W<T>(T);\nfn g<'a, 'b>() {\n    let _: &'a W<S<'b>> = loop {};\n}\nfn h<'a, 'b>() {\n    let _x: &'a &'b () = panic!();\n}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![3, 7, 10] && d.iter().all(|x| x.1.contains("lifetime may not live long enough")), "{d:?}");
    assert_eq!(check("struct S<'b>(&'b ());\nfn f<'a, 'b: 'a>() {\n    let _: &'a S<'b> = loop {};\n}\nfn g<'a, 'b: 'a>() {\n    let _x: &'a &'b () = panic!();\n}\nfn main() {}\n"), vec![]);
}

#[test]
fn part23_alias_param_twice() {
    // (an annotation that is a type alias with a hole, its parameter twice in it: one tree for both occurrences
    // (nll/relate_tys/var-appears-twice.rs). Under `Cell` they are invariant: `&'z u32` must be `&'static u32`)
    let d = check("use std::cell::Cell;\ntype DoubleCell<A> = Cell<(A, A)>;\nfn make_cell<'b>(x: &'b u32) -> Cell<(&'static u32, &'b u32)> { panic!() }\nfn f<'z>(z: &'z u32) {\n    let _x: DoubleCell<_> = make_cell(z);\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (a covariant alias, and the parameter written: accepted, as in rustc)
    assert_eq!(check("use std::cell::Cell;\ntype DoubleCell<A> = Cell<(A, A)>;\ntype DoublePair<A> = (A, A);\nfn make_cell<'b>(x: &'b u32) -> Cell<(&'static u32, &'b u32)> { panic!() }\nfn make_pair<'b>(x: &'b u32) -> (&'static u32, &'b u32) { panic!() }\nfn f<'z>(z: &'z u32) {\n    let b = 44;\n    let _y: DoublePair<_> = make_pair(&b);\n    let _w: DoubleCell<&'static u32> = make_cell(&22);\n    let _v: DoublePair<_> = make_pair(z);\n}\nfn main() {}\n"), vec![]);
}

#[test]
fn part23_review() {
    // (a diverging `let` whose annotated type needs Drop: well formed too)
    let d = check("struct S<'b>(&'b ());\nfn f<'a, 'b>() {\n    let _x: Box<&'a S<'b>> = loop {};\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (two bounds of one trait: the bound a call takes is not known, its arguments' regions are not taken (rustc
    // accepts it))
    assert_eq!(check("trait Take<A> { fn take(&self, a: A); }\nfn g<'a, 'b, F: Take<&'a u32> + Take<&'b u64>>(f: F, x: &'b u64) {\n    f.take(x);\n}\nfn main() {}\n"), vec![]);
    // (a bound whose argument binds its own lifetimes (`for<'b> fn(&'b u32)`), and a literal that meets the method's
    // types: accepted, as in rustc)
    assert_eq!(check("trait Get<A> { fn get(&self) -> A; }\nfn h<'z, F: Get<for<'b> fn(&'b u32) -> &'b u32>>(f: F, z: &'z u32) -> &'z u32 {\n    let p = f.get();\n    let a = 1;\n    let _ra = p(&a);\n    p(z)\n}\nfn k<'z, F: Get<&'z u32>>(f: F) {\n    let a = 1;\n    let r = f.get();\n    let _ = *r == a;\n}\nfn main() {}\n"), vec![]);
    // (and a trait whose method writes its parameter's type: the literal's local is of it; main had a false E0308)
    assert_eq!(check("trait Get<'a> { fn get(&self, arg: &'a isize) -> &'a isize; }\nfn c<F>(f: F) where F: for<'a> Get<'a> {\n    let x = 3;\n    let y = f.get(&x);\n    drop(y);\n}\nfn main() {}\n"), vec![]);
    // (`for` in a type's name (`Bufferfor<'a>`) binds nothing: the bound names 'a, and the fn's body is checked (its
    // double move, E0382 in rustc))
    let d = check("struct Bufferfor<'a>(&'a u32);\ntrait Get<A> { fn get(&self) -> A; }\nfn bad<'a, F: Get<Bufferfor<'a>>>(f: F) {\n    f.get();\n    let _x = f;\n    let _y = f;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("use of moved value"), "{d:?}");
}

#[test]
fn part24_static_bound_adt_wf() {
    // (a struct that bounds its type parameter by 'static: a type written in a generic fn nothing calls needs
    // T: 'static (E0310), in an annotation and in a path's type arguments
    // (regions/wf-bound-region-in-local-issue-115175.rs))
    let d = check("struct Static<T: 'static>(T);\nfn a<T>() {\n    let _: Option<Static<T>> = None;\n}\nfn b<T>() {\n    let _ = None::<Static<T>>;\n}\nfn c<T>() {\n    let _ = Vec::<Static<T>>::new();\n}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![3, 6, 9] && d.iter().all(|x| x.1.contains("E0310")), "{d:?}");
    assert_eq!(check("struct Static<T: 'static>(T);\nfn d<T: 'static>() {\n    let _ = None::<Static<T>>;\n    let _: Option<Static<T>> = None;\n}\nfn main() {}\n"), vec![]);
}

#[test]
fn part24_mut_binding_resets_ref_mode() {
    // (`mut m` where the default binding mode is by reference is by value again before edition 2024: a value that is
    // not Copy is moved out of the reference (E0507, rfc-2005-default-binding-mode/for.rs), and a Copy one is the
    // value's type (`m += 1` of a u8, not a `&u8`))
    let src = "struct Foo {}\nfn a() {\n    let tup = (Foo {}, Foo {});\n    let (_n, mut _m) = &tup;\n}\nfn b() {\n    let tups = vec![(Foo {}, Foo {})];\n    for (_n, mut _m) in &tups {}\n}\nfn main() {}\n";
    let d = check_ed(src, 2021);
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![4, 8] && d.iter().all(|x| x.1.contains("E0507")), "{d:?}");
    assert_eq!(check_ed("struct Foo {}\nfn c() {\n    let tup = (Foo {}, Foo {});\n    let (_n, _m) = &tup;\n}\nfn d() {\n    let tup = (1u8, 2u8);\n    let (_n, mut m) = &tup;\n    m += 1;\n    let _ = m;\n}\nfn main() {}\n", 2021), vec![]);
}

#[test]
fn part24_projection_impl_header_outlives() {
    // (a projection requires what the header of the impl it selects declares of the impl's lifetimes: `'d: 'a` of
    // `<&'a () as Visitor<'d>>`, as the result's type, a `let`'s and a parameter's (nll/normalization-bounds-error.rs))
    let src = "trait Visitor<'d> { type Value; }\nimpl<'a, 'd: 'a> Visitor<'d> for &'a () { type Value = (); }\nfn visit_seq<'d, 'a: 'd>() -> <&'a () as Visitor<'d>>::Value {}\nfn visit_let<'d, 'a: 'd>() { let _: <&'a () as Visitor<'d>>::Value = (); }\nfn visit_arg<'d, 'a: 'd>(_x: <&'a () as Visitor<'d>>::Value) {}\nfn main() {}\n";
    let d = check(src);
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![3, 4, 5] && d.iter().all(|x| x.1.contains("lifetime may not live long enough")), "{d:?}");
    // (the impl's where clause, and 'static in the trait path; what the function knows, or a lifetime the path
    // elides, meets it)
    let d = check("trait Visitor<'d> { type Value; }\nimpl<'a, 'd> Visitor<'d> for &'a () where 'd: 'a { type Value = (); }\nfn a1<'d: 'a, 'a>() -> <&'a () as Visitor<'d>>::Value {}\nfn a2<'d, 'a>() { let x: <&'a () as Visitor<'d>>::Value = (); let _ = x; }\nfn a3<'a>() { let _: <&'a () as Visitor<'_>>::Value = (); }\nfn a5<'a>() -> <&'a () as Visitor<'static>>::Value {}\nfn a6<'a>() -> <&'static () as Visitor<'a>>::Value {}\nfn main() {}\n");
    assert!(d.iter().map(|x| x.0).collect::<Vec<_>>() == vec![4, 7] && d.iter().all(|x| x.1.contains("lifetime may not live long enough")), "{d:?}");
}

#[test]
fn part24_review() {
    // (a method call's type arguments are well formed too: `r.use_ty::<Static<T>>()` requires T: 'static (E0310))
    let d = check("struct Static<T: 'static>(T);\nstruct Receiver;\nimpl Receiver { fn use_ty<U>(&self) {} }\nfn bad<T>(r: &Receiver) { r.use_ty::<Static<T>>(); }\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0310"), "{d:?}");
    // (the header's `'d: 'a` holds where the associated type's value is not followed (`<() as Base>::Out`), and of a
    // projection within the written type (`Option<<&'a () as Visitor<'d>>::Value>`))
    let d = check("trait Base { type Out; }\nimpl Base for () { type Out = (); }\ntrait Visitor<'d> { type Value; }\nimpl<'a, 'd: 'a> Visitor<'d> for &'a () { type Value = <() as Base>::Out; }\nfn visit_seq<'d, 'a: 'd>() -> <&'a () as Visitor<'d>>::Value {}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    let d = check("trait Visitor<'d> { type Value; }\nimpl<'a, 'd: 'a> Visitor<'d> for &'a () { type Value = (); }\nfn visit_seq<'d, 'a: 'd>() -> Option<<&'a () as Visitor<'d>>::Value> { None }\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (a `mut` binding of a `&mut` through a shared reference moves it out (E0507))
    let d = check_ed("fn main() {\n    let mut n = 0;\n    let pair = (&mut n,);\n    let (mut r,) = &pair;\n    *r = 1;\n}\n", 2021);
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0507"), "{d:?}");
    // (accepted, as in rustc)
    let src = "struct Static<T: 'static>(T);\nstruct Receiver;\nimpl Receiver { fn use_ty<U>(&self) {} }\nfn good<T: 'static>(r: &Receiver) { r.use_ty::<Static<T>>(); }\ntrait Visitor<'d> { type Value; }\nimpl<'a, 'd: 'a> Visitor<'d> for &'a () { type Value = (); }\nfn ok<'d: 'a, 'a>() -> Option<<&'a () as Visitor<'d>>::Value> { None }\nfn ok2<'d: 'a, 'a>(_x: (u8, <&'a () as Visitor<'d>>::Value)) {}\nfn main() {\n    let t = (1u8, &2u8);\n    let (mut a, mut b) = &t;\n    a += 1;\n    b = &3;\n    let _ = (a, b);\n}\n";
    assert_eq!(check_ed(src, 2021), vec![]);
}

#[test]
fn part24_review_2() {
    // (a `mut` binding of a `&mut` within a Copy enum (`Option<&mut i32>`) through a shared reference moves it out
    // (E0507))
    let d = check_ed("fn main() {\n    let mut n = 0;\n    let t = ((Some(&mut n),),);\n    let ((mut x,),) = &t;\n    let _ = x.take();\n}\n", 2021);
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0507"), "{d:?}");
    // (a projection within a `let`'s annotation with no initializer requires its impl's header outlives)
    let d = check("trait Visitor<'d> { type Value; }\nimpl<'a, 'd: 'a> Visitor<'d> for &'a () { type Value = (); }\nfn bad<'d, 'a: 'd>() {\n    let _x: Option<<&'a () as Visitor<'d>>::Value>;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (accepted, as in rustc: a Copy struct and an `Option<&u8>`)
    assert_eq!(check_ed("#[derive(Clone, Copy)]\nstruct P(u8);\nfn main() {\n    let t = (P(1), Some(&2u8));\n    let (mut a, mut b) = &t;\n    a.0 += 1;\n    b = None;\n    let _ = (a, b);\n}\n", 2021), vec![]);
}

#[test]
fn part25_placeholder_assoc_type_outlives() {
    // (a placeholder's associated type is a type of its own: what it outlives is what the trait declares, what the
    // function's where clauses say, and what its parameter and the bound's lifetimes all outlive
    // (nll/ty-outlives/projection-where-clause-*.rs))
    let bar = "fn bar<'a, T>() -> &'a () where T: 'a { &() }\nfn main() {}\n";
    let d = check(&format!("trait MyTrait<'a> {{ type Output; }}\nfn foo<'a, T>() -> &'a () where T: MyTrait<'a> {{\n    bar::<T::Output>()\n}}\n{bar}"));
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("the associated type `<T as MyTrait<'a>>::Output` may not live long enough") && d[0].1.contains("E0309"), "{d:?}");
    let d = check(&format!("trait MyTrait {{ type Output; }}\nfn foo<'a, T>() -> &'a () where T: MyTrait {{\n    bar::<T::Output>()\n}}\n{bar}"));
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0309"), "{d:?}");
    // (a where clause of another lifetime that is not known to outlive 'a)
    let d = check(&format!("trait MyTrait<'a> {{ type Output; }}\nfn foo1<'a, 'b, T>() -> &'a () where T: MyTrait<'a>, <T as MyTrait<'a>>::Output: 'b {{\n    bar::<T::Output>()\n}}\n{bar}"));
    assert!(d.len() == 1 && d[0].0 == 3, "{d:?}");
    // (accepted: the where clause, with `'b: 'a`, or of 'a; the trait's `type Output: 'a`; `T: 'a` with the trait's
    // 'a; `T: 'static` and a trait with no lifetime)
    for src in [
        "trait MyTrait<'a> { type Output; }\nfn foo2<'a, 'b, T>() -> &'a () where T: MyTrait<'a>, <T as MyTrait<'a>>::Output: 'b, 'b: 'a {\n    bar::<T::Output>()\n}\n",
        "trait MyTrait<'a> { type Output; }\nfn foo<'a, T>() -> &'a () where T: MyTrait<'a>, T::Output: 'a {\n    bar::<T::Output>()\n}\n",
        "trait MyTrait<'a> { type Output: 'a; }\nfn foo<'a, T>() -> &'a () where T: MyTrait<'a> {\n    bar::<T::Output>()\n}\n",
        "trait MyTrait<'a> { type Output; }\nfn foo<'a, T>() -> &'a () where T: MyTrait<'a> + 'a {\n    bar::<T::Output>()\n}\n",
        "trait MyTrait { type Output; }\nfn foo<'a, T: 'static>() -> &'a () where T: MyTrait {\n    bar::<T::Output>()\n}\n",
    ] {
        assert_eq!(check(&format!("{src}{bar}")), vec![], "{src}");
    }
}

#[test]
fn part25_path_type_arg_ref_to_placeholder() {
    // (a type argument a path writes that is a reference to a placeholder's type is well formed: `wf::<&'x T>()`
    // requires T: 'x, which `&'x T::Foo` does not imply (regions/regions-implied-bounds-projection-gap-1.rs); `&'x T`
    // and `&'x T::Foo` as the parameter's type imply what their own use needs)
    let src = "trait Trait1<'x> { type Foo; }\nfn wf<T>() {}\nfn func<'x, T: Trait1<'x>>(_t: &'x T::Foo) {\n    wf::<&'x T>();\n}\nfn caller2<'x, T: Trait1<'x>>(_t: &'x T) {\n    wf::<&'x T::Foo>();\n}\nfn caller3<'x, T: Trait1<'x>>(_t: &'x T::Foo) {\n    wf::<&'x T::Foo>();\n}\nfn main() {}\n";
    let d = check(src);
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("the parameter type `T` may not live long enough"), "{d:?}");
    // (a where clause on a type the summaries do not read (a type alias of a projection): nothing is required of the
    // placeholder's associated types (nll/ty-outlives/issue-53789-1.rs))
    let src = "trait Tr<'a> { type S; }\ntype SFor<A> = <A as Tr<'static>>::S;\nfn need<K: 'static>() {}\nfn f<A: Tr<'static>>() where SFor<A>: 'static {\n    need::<A::S>();\n}\nfn main() {}\n";
    assert_eq!(check(src), vec![]);
}

#[test]
fn part25_where_clause_self_invariant() {
    // (a callee's `G: Get` filled by a type only the caller's where clause makes implement Get (`&'max G: Get`, no
    // impl for a reference): the type is the where clause's, and `Self` is invariant (variance/variance-*-self-trait-
    // match.rs))
    let src = "trait Get { fn get(&self); }\nfn get_min_from_max<'min, 'max, G>() where 'max: 'min, G: 'max, &'max G: Get {\n    impls_get::<&'min G>();\n}\nfn impls_get<G>() where G: Get {}\nfn main() {}\n";
    let d = check(src);
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (the same lifetime, or two known to be equal: accepted, as in rustc)
    let src = "trait Get { fn get(&self); }\nfn ok1<'a, G: 'a>() where &'a G: Get { impls_get::<&'a G>(); }\nfn ok2<'min, 'max, G: 'max>() where 'max: 'min, 'min: 'max, &'max G: Get { impls_get::<&'min G>(); }\nfn impls_get<G>() where G: Get {}\nfn main() {}\n";
    assert_eq!(check(src), vec![]);
}

#[test]
fn part25_assoc_placeholder_copy() {
    // (a placeholder's associated type is taken for Copy: its trait's where clause may make it so
    // (associated-type-bounds/assoc-type-bound-through-where-clause.rs, rustc accepts it))
    assert_eq!(check("trait Op where Self::Output: Copy { type Output; }\nfn duplicate<T: Op>(x: T::Output) -> (T::Output, T::Output) {\n    (x, x)\n}\nfn main() {}\n"), vec![]);
}

#[test]
fn part25_assoc_placeholder_as_typeck_finds_it() {
    // (an associated type an impl gives (`impl<T> Trait for T { type Assoc = T; }`) is that type, not a placeholder of
    // its own, in the region check as in typeck: the body's values are of it)
    assert_eq!(check("trait Trait { type Assoc; }\nimpl<T> Trait for T { type Assoc = T; }\nfn id<'a, T: Trait>(x: T::Assoc, _r: &'a u8) -> T::Assoc { let y = x; y }\nfn main() {}\n"), vec![]);
    // (the message names the placeholder's type by its parameter: no `#`)
    let d = check("trait MyTrait { type Output; }\nfn foo<'a, T>() -> &'a () where T: MyTrait {\n    bar::<T::Output>()\n}\nfn bar<'a, T>() -> &'a () where T: 'a { &() }\nfn main() {}\n");
    assert!(d.len() == 1 && !d[0].1.contains('#'), "{d:?}");
}

#[test]
fn part25_assoc_value_trait_bound() {
    // (an impl's associated type's value outlives what its trait's declaration bounds it by, with the trait's
    // lifetimes the impl's trait path writes (E0477, regions/regions-assoc-type-*-bound-in-trait-not-met.rs))
    let d = check("trait Foo<'a> { type Value: 'a; }\nimpl<'a> Foo<'static> for &'a i32 {\n    type Value = &'a i32;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0477"), "{d:?}");
    let d = check("trait Foo { type Value: 'static; }\nimpl<'a> Foo for &'a i32 {\n    type Value = &'a i32;\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("E0477"), "{d:?}");
    // (accepted: the same lifetime, one the header makes outlive it, 'static, a lifetime a `for<..>` binds)
    assert_eq!(check("trait Foo<'a> { type Value: 'a; }\nimpl<'a> Foo<'a> for &'a i16 { type Value = &'a i32; }\nimpl<'a: 'b, 'b> Foo<'b> for &'a i64 { type Value = &'a i32; }\nimpl<'a> Foo<'a> for &'a u8 { type Value = &'static i32; }\nimpl<'a> Foo<'a> for &'a u16 { type Value = for<'x> fn(&'x u8); }\nfn main() {}\n"), vec![]);
}

#[test]
fn part25_review() {
    // (a callee's `V::Out` is of the placeholder that fills V (`take::<U>(x)`), not the caller's parameter at V's
    // place: accepted, as in rustc; and a real requirement through it is still found)
    assert_eq!(check("trait Tr { type Out; }\nfn take<V: Tr>(_: &V::Out) {}\nfn f<'a, T: Tr, U: Tr>(x: &'a U::Out) {\n    take::<U>(x);\n}\nfn main() {}\n"), vec![]);
    let d = check("trait Tr { type Out; }\nfn take<'b, V: Tr>(_: &'b V::Out) -> &'b V::Out { loop {} }\nfn bad<'a, T: Tr, U: Tr>(x: &'a U::Out) -> &'static U::Out {\n    take::<U>(x)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (a type alias in the associated type's value is not read for E0477: `type Erased<'a> = ();` names a lifetime
    // its body does not use)
    assert_eq!(check("type Erased<'a> = ();\ntrait Foo { type Value: 'static; }\nimpl<'a> Foo for &'a i32 {\n    type Value = Erased<'a>;\n}\nfn main() {}\n"), vec![]);
    // (an impl in a fn body: E0477 at the line it is written on)
    let d = check("trait Foo { type Value: 'static; }\nfn main() {\n    let _x = 1;\n    impl<'a> Foo for &'a i32 {\n        type Value = &'a i32;\n    }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("E0477"), "{d:?}");
}

#[test]
fn part25_review_2() {
    // (two where clauses on the same type with the same trait, other arguments: which one meets a callee's bound is
    // not known from the trees, so neither is taken; one that fits alone still is)
    assert_eq!(check("trait Get<T> {}\nfn need8<X: Get<u8>>() {}\nfn need16<X: Get<u16>>() {}\nfn caller<'a, 'b, G: 'a + 'b>()\nwhere\n    &'a G: Get<u8>,\n    &'b G: Get<u16>,\n{\n    need8::<&'a G>();\n    need16::<&'b G>();\n}\nfn main() {}\n"), vec![]);
    let d = check("trait Get<T> {}\nfn need8<X: Get<u8>>() {}\nfn caller<'a, 'b: 'a, G: 'b>()\nwhere\n    &'b G: Get<u8>,\n{\n    need8::<&'a G>();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("lifetime may not live long enough"), "{d:?}");
    // (E0477: what the trait's type arguments in the impl's header imply is known (`&'a &'b ()`: 'b: 'a))
    assert_eq!(check("trait Foo<'a, T> { type Value: 'a; }\nimpl<'a, 'b> Foo<'a, &'a &'b ()> for () { type Value = &'b i32; }\nfn main() {}\n"), vec![]);
    let d = check("trait Foo<'a, T> { type Value: 'a; }\nimpl<'a, 'b> Foo<'a, &'b ()> for () { type Value = &'b i32; }\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("E0477"), "{d:?}");
    // (a value with a where clause of its own (`where Self: 'b`) is not checked: the clause is not read)
    assert_eq!(check("trait Foo<'a> { type Value: 'a where Self: 'a; }\nimpl<'a, 'b> Foo<'b> for &'a i32 { type Value = &'a i32 where Self: 'b; }\nfn main() {}\n"), vec![]);
    // (a self type whose declaration bounds its lifetime (`struct Static<'a: 'static>`) implies the bound: not
    // checked; one that does not is)
    assert_eq!(check("struct Static<'a: 'static>(&'a ());\ntrait Foo { type Value: 'static; }\nimpl<'a> Foo for Static<'a> {\n    type Value = &'a ();\n}\nfn main() {}\n"), vec![]);
    let d = check("struct W<'a>(&'a ());\ntrait Foo { type Value: 'static; }\nimpl<'a> Foo for W<'a> {\n    type Value = &'a ();\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("E0477"), "{d:?}");
}

#[test]
fn part26_mut_ref_passed_as_shared() {
    // (`let x = &mut v; f(x);` with f taking `&T`: x stays a `&mut T` (inference does not make it the `&T` it is
    // coerced to), so writing through it after is accepted, as in rustc; and the explicit and implicit self-reborrows
    // `y = &mut *y;` / `y = y;` (nll/self-assign-ref-mut.rs)
    assert_eq!(check("fn g(_: &i32) {}\nfn main() {\n    let mut r: i32 = 0;\n    let x = &mut r;\n    g(x);\n    *x = 1;\n}\n"), vec![], "a2f");
    assert_eq!(check("fn g(_: &Vec<i32>) {}\nfn main() {\n    let mut r = Vec::new();\n    r.push(1);\n    let x = &mut r;\n    g(x);\n    x.push(2);\n}\n"), vec![], "a2h");
    assert_eq!(check("fn g(_: &i32) {}\nfn main() {\n    let mut r: i32 = 0;\n    let x = &mut r;\n    *x = 2;\n    g(x);\n    *x = 1;\n}\n"), vec![], "b2");
    assert_eq!(check("fn main() {\n    let mut r = 0;\n    let x = &mut r;\n    let v: &i32 = x;\n    println!(\"{}\", v);\n    *x = 1;\n    println!(\"{}\", x);\n}\n"), vec![], "a2");
    assert_eq!(check("struct S<'a> { f: &'a i32 }\nfn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let s = S { f: x };\n    println!(\"{}\", s.f);\n    *x = 1;\n}\n"), vec![], "f4");
    assert_eq!(check("struct S<'a> { f: &'a mut i32 }\nfn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let s = S { f: x };\n    *s.f = 2;\n    *x = 1;\n}\n"), vec![], "g1");
    assert_eq!(check("fn main() {\n    let mut a = 0;\n    let mut b = 0;\n    let y = &mut a;\n    let mut x = &mut b;\n    *x = 0;\n    x = y;\n    *x = 2;\n    *y = 1;\n}\n"), vec![], "h2");
    assert_eq!(check("fn main() {\n    let mut a = 0;\n    let mut b = 0;\n    let mut x = &mut a;\n    let v: &i32 = x;\n    x = &mut b;\n    *x = 1;\n    println!(\"{}\", v);\n}\n"), vec![], "c1");
    assert_eq!(check("fn main() {\n    let mut x = 1;\n    {\n        let mut y = &mut x;\n        y = &mut *y;\n        y = &mut *y;\n        *y = 2;\n    }\n    x;\n}\n"), vec![], "i1");
    assert_eq!(check("fn main() {\n    let mut v = vec![1, 2];\n    let x = &mut v;\n    for _ in 0..2 {\n        let s: &[i32] = x;\n        println!(\"{}\", s.len());\n        x.push(3);\n    }\n}\n"), vec![], "c7");
    assert_eq!(check("fn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let v: &i32 = x;\n    let w: &i32 = x;\n    println!(\"{} {}\", v, w);\n    *x += 1;\n}\n"), vec![], "c9");
}

#[test]
fn part26_let_reborrow_of_places() {
    // (`let v: &T = p;` with p a place of a `&mut T` (a local, a field, through a Box or a guard): v reborrows `*p`)
    let d = check("fn main() {\n    let mut r = 0;\n    let x = &mut r;\n    let v: &i32 = x;\n    *x = 1;\n    println!(\"{}\", v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut r = 0;\n    let t = (&mut r, 0);\n    let v: &i32 = t.0;\n    *t.0 = 1;\n    println!(\"{}\", v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot assign to `*t.0` because it is borrowed"), "{d:?}");
    let d = check("use std::cell::RefCell;\nfn main() {\n    let mut r = 0;\n    let s = 0;\n    let x = RefCell::new((&mut r, s));\n    let val: &i32 = x.borrow().0;\n    println!(\"{}\", val);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("E0716"), "{d:?}");
    let d = check("fn main() {\n    let mut r = 0;\n    let t = (&mut r, 0);\n    let b = Box::new(t);\n    let val: &i32 = b.0;\n    drop(b);\n    println!(\"{}\", val);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot move out of `b` because it is borrowed"), "{d:?}");
}

#[test]
fn part26_reborrow_at_coercion_sites() {
    // (a constructor's field (`S { f: x }`, `Some(x)`) and an assignment's right side reborrow a place of a `&mut`)
    let d = check("struct S<'a> { f: &'a i32 }\nfn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let s = S { f: x };\n    *x = 1;\n    println!(\"{}\", s.f);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let v: Option<&mut i32> = Some(x);\n    *x = 1;\n    if let Some(r) = v { *r = 3; }\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let v: &i32;\n    v = x;\n    *x = 1;\n    println!(\"{}\", v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut a = 0;\n    let mut b = 0;\n    let y = &mut a;\n    let mut x = &mut b;\n    x = y;\n    *y = 1;\n    *x = 2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot assign to `*y` because it is borrowed"), "{d:?}");
}

#[test]
fn part26_call_arg_reborrows() {
    // (a call's `&mut` / `&` argument from a place of a `&mut` borrows `*x` at the call, also without the region
    // check; a result the signature says borrows from it holds the loan)
    let d = check("fn pick<'a>(a: &'a i32, _b: &i32) -> &'a i32 { a }\nfn main() {\n    let mut a = 0;\n    let b = 0;\n    let x = &mut a;\n    let r = pick(x, &b);\n    *x = 1;\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
    let d = check("fn take(_: &mut i32) {}\nfn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let v = &*x;\n    take(x);\n    println!(\"{}\", v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot borrow `*x` as mutable because it is also borrowed as immutable"), "{d:?}");
    let d = check("fn take(_: &mut i32) {}\nfn main() {\n    let mut a = 0;\n    let x = &mut a;\n    let v: &i32 = x;\n    take(x);\n    println!(\"{}\", v);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot borrow `*x` as mutable because it is also borrowed as immutable"), "{d:?}");
}

#[test]
fn part26_mut_ref_in_aggregate_moves() {
    // (a tuple holding a `&mut` is not Copy: `let t2 = t;` moves t)
    let d = check("fn main() {\n    let mut a = 0;\n    let t = (&mut a, 0);\n    let v = &*t.0;\n    let t2 = t;\n    println!(\"{} {}\", v, t2.1);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot move out of `t` because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut a = 0;\n    let t = (&mut a, 0);\n    let u = t;\n    *t.0 = 1;\n    println!(\"{}\", u.1);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("assign to part of moved value"), "{d:?}");
}

#[test]
fn part26_annotation_hole_mutability() {
    // (`let y: &mut [_] = &x[..];`: the annotation's holes are filled keeping the mutability it writes)
    let d = check("fn main() {\n    let x: &[i32] = &[1, 2];\n    let y: &mut [_] = &x[..];\n    let _ = y;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains("mismatched types"), "{d:?}");
}

#[test]
fn part26_review() {
    // (a self-reborrow assigned to its local drops only the loans through a reference: a loan of an owned field
    // (`s = S { r: &s.n, .. }`) stays, so writing `s.n` while it lives is E0506)
    let d = check("struct S<'a> { r: &'a i32, n: i32 }\nfn main() {\n    let zero = 0;\n    let mut s = S { r: &zero, n: 0 };\n    s = S { r: &s.n, n: 1 };\n    s.n = 5;\n    println!(\"{}\", s.r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot assign to `s.n` because it is borrowed"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut x = 1;\n    let mut y = &mut x;\n    y = &mut *y;\n    *y = 2;\n    let mut v = vec![1];\n    let mut r = &mut v;\n    r = r;\n    r.push(2);\n}\n"), vec![]);
    // (a deref coercion through the reference a `&mut` points to (`&mut &i32` to `&i32`): the loan is of `**x`, which
    // overwriting `*x` does not touch; `&mut &i32` to `&&i32` borrows `*x`)
    assert_eq!(check("fn main() {\n    let a = 1;\n    let b = 2;\n    let mut slot = &a;\n    let x = &mut slot;\n    let y: &i32 = x;\n    *x = &b;\n    println!(\"{}\", y);\n}\n"), vec![]);
    let d = check("fn main() {\n    let a = 1;\n    let mut slot = &a;\n    let x = &mut slot;\n    let y: &&i32 = x;\n    *x = &a;\n    println!(\"{}\", y);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
    // (a fn pointer's result that holds references holds the reborrow of the argument's place, without the region
    // check too; one that holds none does not)
    let d = check("fn id(x: &i32) -> &i32 { x }\nfn main() {\n    let mut a = 0;\n    let f: fn(&i32) -> &i32 = id;\n    let x = &mut a;\n    let r = f(x);\n    *x = 1;\n    println!(\"{}\", r);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 7 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
    assert_eq!(check("fn id(x: &i32) -> &i32 { x }\nfn len(x: &i32) -> usize { *x as usize }\nfn main() {\n    let mut a = 0;\n    let f: fn(&i32) -> &i32 = id;\n    let g: fn(&i32) -> usize = len;\n    let x = &mut a;\n    let r = f(x);\n    println!(\"{}\", r);\n    let n = g(x);\n    *x = 1;\n    println!(\"{}\", n);\n}\n"), vec![]);
}

#[test]
fn part26_review_2() {
    // (a value that holds what its local holds, assigned to the local (`r = &mut *r;`, `r = r;`): it keeps the old
    // value's loans of what r points to, so `x = 1` while r lives is E0506; and once r is assigned another place, it
    // holds those no longer)
    let d = check("fn main() {\n    let mut x = 0;\n    let mut r = &mut x;\n    r = &mut *r;\n    x = 1;\n    *r = 2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot assign to `x` because it is borrowed"), "{d:?}");
    let d = check("fn main() {\n    let mut x = 0;\n    let mut r = &mut x;\n    r = r;\n    x = 1;\n    *r = 2;\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot assign to `x` because it is borrowed"), "{d:?}");
    assert_eq!(check("fn main() {\n    let mut x = 0;\n    let mut r = &mut x;\n    r = &mut *r;\n    *r = 2;\n    x = 1;\n}\n"), vec![]);
    assert_eq!(check("fn main() {\n    let mut x = 0;\n    let mut y = 0;\n    let mut r = &mut x;\n    r = &mut *r;\n    *r = 2;\n    r = &mut y;\n    x = 1;\n    *r = 3;\n    println!(\"{}\", x);\n}\n"), vec![]);
    // (toward a trait object: `&mut &i32` as a `&dyn Tr` unsizes the `&i32` itself, so the loan is of `*x`, and
    // `*x = &b` while y lives is E0506)
    let d = check("trait Tr { fn get(&self) -> i32; }\nimpl Tr for &i32 {\n    fn get(&self) -> i32 { **self }\n}\nfn main() {\n    let a = 1;\n    let b = 2;\n    let mut slot = &a;\n    let x: &mut &i32 = &mut slot;\n    let y: &dyn Tr = x;\n    *x = &b;\n    println!(\"{}\", y.get());\n}\n");
    assert!(d.len() == 1 && d[0].0 == 11 && d[0].1.contains("cannot assign to `*x` because it is borrowed"), "{d:?}");
}

#[test]
fn part27_two_phase_arg_reborrows() {
    // (a call's implicit `&mut` argument reborrow is a two-phase borrow, also without the region check: reserved (a
    // shared loan) until the arguments are evaluated, then taken. `f(x, *x)` and `f(x, x.len())` read `*x` while it
    // is reserved; `f(x, &*x)` conflicts when it is taken, `f(x, g(x))` while it is reserved; a `&` argument's reborrow
    // lives until the call (`f(x, x)` with `f(&i32, &mut i32)`)
    assert_eq!(check("fn f(_a: &mut i32, _b: i32) {}\nfn main() {\n    let mut v = 0;\n    let x = &mut v;\n    f(x, *x);\n}\n"), vec![], "m3");
    assert_eq!(check("fn f(_a: &mut Vec<i32>, _b: usize) {}\nfn main() {\n    let mut v = vec![1];\n    let x = &mut v;\n    f(x, x.len());\n}\n"), vec![], "m4");
    assert_eq!(check("fn main() {\n    let mut a = 1;\n    let mut b = 2;\n    let x = &mut a;\n    let y = &mut b;\n    std::mem::swap(x, y);\n    std::mem::swap(x, y);\n    println!(\"{} {}\", x, y);\n}\n"), vec![], "n2");
    assert_eq!(check("fn first<'a>(v: &'a mut Vec<i32>, _k: usize) -> &'a mut i32 { &mut v[0] }\nfn main() {\n    let mut v = vec![1, 2];\n    let x = &mut v;\n    let r = first(x, x.len());\n    *r = 5;\n    x.push(3);\n}\n"), vec![], "n4");
    assert_eq!(check("use std::collections::HashMap;\nfn ins(m: &mut HashMap<i32, i32>, k: i32, v: i32) { m.insert(k, v); }\nfn main() {\n    let mut m = HashMap::new();\n    let r = &mut m;\n    ins(r, 1, r.len() as i32);\n    let n = r.len();\n    ins(r, 2, n as i32);\n    let s = String::from(\"a\");\n    let t = &mut s.clone();\n    t.push_str(&s);\n    println!(\"{:?}\", m);\n}\n"), vec![], "n5");
    let d = check("fn f(_a: &mut i32, _b: &i32) {}\nfn main() {\n    let mut v = 0;\n    let x = &mut v;\n    f(x, &*x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot borrow `*x` as mutable because it is also borrowed as immutable"), "{d:?}");
    let d = check("fn f(_a: &i32, _b: &mut i32) {}\nfn main() {\n    let mut v = 0;\n    let x = &mut v;\n    f(x, x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("cannot borrow `*x` as mutable because it is also borrowed as immutable"), "{d:?}");
    let d = check("fn g(x: &mut i32) -> i32 { *x }\nfn f(_a: &mut i32, _b: i32) {}\nfn main() {\n    let mut v = 0;\n    let x = &mut v;\n    f(x, g(x));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot borrow `*x` as mutable more than once at a time"), "{d:?}");
}

#[test]
fn part27_ptr_swap() {
    // (`ptr::swap` takes two raw pointers, which may be the same: `ptr::swap(t, t)` is no two unique borrows (as
    // `mem::swap(x, x)` is, E0499), raw pointers can be passed, and a call outside `unsafe` is E0133)
    assert_eq!(check("use std::ptr;\nfn main() {\n    let mut a = 1;\n    let mut b = 2;\n    unsafe { ptr::swap(&mut a, &mut b); }\n    let pa: *mut i32 = &mut a;\n    let pb: *mut i32 = &mut b;\n    unsafe { std::ptr::swap(pa, pb); ptr::swap(pa, pa); }\n    let mut x = 5;\n    let mut y = 6;\n    std::mem::swap(&mut x, &mut y);\n    println!(\"{} {} {} {}\", a, b, x, y);\n}\n"), vec![], "o1");
    assert_eq!(check("use std::ptr;\nfn d(t: &mut i32) {\n    unsafe { ptr::swap(t, t); }\n}\nfn main() {\n    let mut a = 1;\n    d(&mut a);\n    println!(\"{}\", a);\n}\n"), vec![], "q3");
    let d = check("use std::ptr;\nfn main() {\n    let mut a = 1;\n    let mut b = 2;\n    ptr::swap(&mut a, &mut b);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 5 && d[0].1.contains("call to unsafe function `ptr::swap` is unsafe and requires unsafe block (E0133)"), "{d:?}");
    let d = check("fn main() {\n    let mut a = 1;\n    let x = &mut a;\n    std::mem::swap(x, x);\n}\n");
    assert!(d.len() == 1 && d[0].0 == 4 && d[0].1.contains("cannot borrow `*x` as mutable more than once at a time"), "{d:?}");
}

#[test]
fn part27_review() {
    // (#151's review: a program's own `ptr` type keeps its `swap` and `eq`; a call's result passed for a reference
    // holds its loans until the call, as a `&x` argument does: `f(x, id(&*x))` is E0502 when the first argument's
    // reborrow is taken. A result that is no reference (`f2(x, n(&*x))`), or that borrows something else, does not)
    assert_eq!(check("#[allow(non_camel_case_types)]\nstruct ptr;\nimpl ptr {\n    fn swap() -> i32 { 42 }\n    fn eq() -> i32 { 1 }\n}\nfn main() {\n    println!(\"{} {}\", ptr::swap(), ptr::eq());\n}\n"), vec![], "r1");
    assert_eq!(check("fn f(_: &mut i32, _: &i32) {}\nfn f2(_: &mut i32, _: i32) {}\nfn id<'a>(x: &'a i32, _y: &i32) -> &'a i32 { x }\nfn n(x: &i32) -> i32 { *x }\nstruct W(i32);\nimpl W { fn get(&self) -> &i32 { &self.0 } }\nfn main() {\n    let mut v = 1;\n    let w = 3;\n    let ww = W(4);\n    let x = &mut v;\n    f2(x, n(&*x));\n    f(x, id(&w, &*x));\n    f(x, ww.get());\n    println!(\"{}\", x);\n}\n"), vec![], "r4");
    let d = check("fn f(_: &mut i32, _: &i32) {}\nfn id(x: &i32) -> &i32 { x }\nfn main() {\n    let mut v = 1;\n    let x = &mut v;\n    f(x, id(&*x));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("cannot borrow `*x` as mutable because it is also borrowed as immutable"), "{d:?}");
}

#[test]
fn part27_assoc_type_into_dyn() {
    // (a generic fn whose signature names a lifetime or `'static`, calling a bound's method that returns its `Self`'s
    // associated type: checked with placeholders, so `Box::new(v.into_item())` as a `Box<dyn X + 'static>` is E0310;
    // with `where T::Item: 'a` it is accepted)
    let d = check("trait X {}\ntrait Iter {\n    type Item: X;\n    fn into_item(self) -> Self::Item;\n}\nfn bad1<T: Iter>(v: T) -> Box<dyn X + 'static> {\n    let item = v.into_item();\n    Box::new(item)\n}\nfn main() {}\n");
    assert!(d.len() == 1 && d[0].0 == 8 && d[0].1.contains("the associated type `<T as Iter>::Item` may not live long enough (it must outlive `'static`) (E0310)"), "{d:?}");
    assert_eq!(check("trait X {}\ntrait Iter {\n    type Item: X;\n    fn into_item(self) -> Self::Item;\n}\nfn ok1<'a, T: Iter>(v: T) -> Box<dyn X + 'a>\n    where T::Item: 'a\n{\n    let item = v.into_item();\n    Box::new(item)\n}\nfn ok2<T: Iter>(v: T) -> Box<dyn X + 'static>\n    where T::Item: 'static\n{\n    Box::new(v.into_item())\n}\nfn main() {}\n"), vec![], "t3");
}

#[test]
fn associated_type_inherits_static_supertrait() {
    let source = r#"
trait Owned: 'static {}
trait Element: Owned {}
trait Values {
    type Item: Element;
}
struct Stored<N>(N);

impl<N: 'static> Stored<N> {
    fn get(&self) -> &N { &self.0 }
}

fn read<T: Values>(x: &Stored<T::Item>) -> &T::Item {
    x.get()
}
fn main() {}
"#;
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");

    let without_static = source.replace("trait Owned: 'static", "trait Owned");
    let errors = check(&without_static);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].1.contains("the associated type `<T as Values>::Item` may not live long enough"), "{errors:?}");
}

#[test]
fn part28_generic_dyn_args() {
    // (a trait object's type arguments that name a type parameter: in a generic type's field (`Box<dyn Fn(U) -> U>`,
    // `&dyn A<T>`), a generic fn's parameter and result. They are given as the type's or fn's arguments are; the
    // parameters' names were looked up where the type was used ("cannot find type `U`"), and nothing inferred them)
    assert_eq!(check("struct S<U> { f: Box<dyn Fn(U) -> U> }\nfn mk() -> S<i32> { S { f: Box::new(|x| x + 1) } }\nfn app<T>(s: &S<T>, x: T) -> T { (s.f)(x) }\nfn app2(s: &S<i32>, x: i32) -> i32 { (s.f)(x) * 2 }\nfn main() {\n    let s = mk();\n    println!(\"{} {}\", app(&s, 3), app2(&s, 3));\n}\n"), vec![], "u1");
    assert_eq!(check("trait A<T> { fn get(&self) -> T; }\nstruct B<'a, T: 'a>(&'a (dyn A<T> + 'a));\nimpl A<i32> for i32 { fn get(&self) -> i32 { *self } }\nfn f(v: &dyn A<i32>) -> i32 {\n    let b = B(v);\n    b.0.get()\n}\nfn g<'a>(v: &'a dyn A<i32>) -> B<'a, i32> { B(v) }\nfn main() { println!(\"{} {}\", f(&3), g(&4).0.get()); }\n"), vec![], "u2");
    assert_eq!(check("fn bar<'a, T: Clone + 'a>(t: T) -> Box<dyn FnMut() -> T + 'a> { Box::new(move || t.clone()) }\nfn main() {\n    let mut f = bar(42_u32);\n    assert_eq!(f(), 42);\n    let mut g = bar(\"forty-two\");\n    assert_eq!(g(), \"forty-two\");\n}\n"), vec![], "u3");
    assert_eq!(check("trait Clam<A> { fn chowder(&self, y: A); }\nstruct Foo<A> { x: A }\nimpl<A> Clam<A> for Foo<A> { fn chowder(&self, _y: A) {} }\nfn f<A>(x: Box<dyn Clam<A>>, a: A) { x.chowder(a); }\nfn main() {\n    let c = Foo { x: 42isize };\n    let d: Box<dyn Clam<isize>> = Box::new(c) as Box<dyn Clam<isize>>;\n    f(d, 3);\n}\n"), vec![], "u4");
    // (a closure where the parameter is not known yet: coerced to the trait object as written, as before)
    assert_eq!(check("fn apply<T>(f: Box<dyn Fn(T) -> T>, x: T) -> T { f(x) }\nfn twice<T: Copy>(f: &dyn Fn(T) -> T, x: T) -> T { f(f(x)) }\nfn each<T>(v: Vec<T>, f: &mut dyn FnMut(T)) { for x in v { f(x); } }\nfn main() {\n    let typed: Box<dyn Fn(i64) -> i64> = Box::new(|x| x * 3);\n    let mut s = 0;\n    each(vec![1, 2, 3], &mut |x| s += x);\n    println!(\"{} {} {} {}\", apply(Box::new(|x| x + 1), 3), apply(typed, 5), twice(&|x| x * 2, 3), s);\n}\n"), vec![], "u5");
    // (the region check of a generic type's trait object that refers to a local, which a type annotation error
    // hid: regions/regions-close-object-into-object-1.rs)
    let d = check("trait A<T> {}\nstruct B<'a, T: 'a>(&'a (dyn A<T> + 'a));\ntrait X {}\nimpl<'a, T> X for B<'a, T> {}\nfn f<'a, T: 'static, U>(v: Box<dyn A<T> + 'static>) -> Box<dyn X + 'static> {\n    Box::new(B(&*v)) as Box<dyn X>\n}\nfn g(v: Box<dyn A<i32> + 'static>) -> Box<dyn X + 'static> {\n    Box::new(B(&*v))\n}\nfn main() {}\n");
    assert!(d.len() == 2 && d[0].0 == 6 && d[1].0 == 9 && d.iter().all(|x| x.1.contains("cannot return a reference to a local variable: `*v` is dropped when the function returns")), "{d:?}");
}

#[test]
fn part28_review() {
    // (#154's review: a trait's name behind a pointer in a 2015 edition's signature and struct field is its trait
    // object (the edition is known when they are resolved); a closure for `Box<dyn Fn(T) -> U>` coerced where T is known
    // and U not yet; a program's own type named like a mark (`__S0`) is that type)
    let mut s = Session::new(Options { jobs: 1, no_cache: true, edition: 2015, ..Options::default() });
    let d: Vec<(usize, String)> = s.check("trait X { fn v(&self) -> i32; }\nimpl X for i32 { fn v(&self) -> i32 { *self } }\nstruct H<'a> { x: &'a X }\nfn take(x: &X) -> i32 { x.v() }\nfn main() { let h = H { x: &5 }; println!(\"{} {}\", take(&3), h.x.v()); }\n").into_iter().map(|d| (d.line, d.msg)).collect();
    assert_eq!(d, vec![], "v1");
    // (the `bare_trait_objects` lint denied: such an object is an error, at the line that names it)
    let mut s = Session::new(Options { jobs: 1, no_cache: true, edition: 2018, ..Options::default() });
    let d: Vec<(usize, String)> = s.check("#[deny(bare_trait_objects)]\nfn function(x: &SomeTrait) {\n    let _ = x;\n}\ntrait SomeTrait {}\nfn main() {}\n").into_iter().map(|d| (d.line, d.msg)).collect();
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("trait objects without an explicit `dyn` are deprecated"), "{d:?}");
    assert_eq!(check("fn f<T, U>(a: T, cb: Box<dyn Fn(T) -> U>, b: U) -> U { let _ = b; cb(a) }\nstruct S2<T, U> { a: T, cb: Box<dyn Fn(T) -> U>, b: U }\nfn main() {\n    println!(\"{}\", f(1i32, Box::new(|x: i32| x), 2i32));\n    let s = S2 { a: 1i32, cb: Box::new(|x: i32| x + 10), b: 2i32 };\n    println!(\"{} {}\", (s.cb)(s.a), s.b);\n}\n"), vec![], "v2");
    assert_eq!(check("struct A;\n#[allow(non_camel_case_types)]\nstruct __S0(i32);\nfn main() { let x: __S0 = __S0(4); let _a: A = A; println!(\"{}\", x.0); }\n"), vec![], "v3");
    // (a generic parameter named like a mark is that parameter; a name like a struct's mark that names nothing is
    // no type; a crate's `allow` after its `deny` of bare_trait_objects allows them)
    assert_eq!(check("#[allow(non_camel_case_types)]\nfn f<T: Copy, __zp0_U>(_a: T, x: __zp0_U) -> __zp0_U { x }\nfn main() { let y: u8 = f(1i32, 7u8); println!(\"{}\", y); }\n"), vec![], "v4");
    assert_eq!(check("#[allow(non_camel_case_types)]\ntrait A<X> { fn get(&self) -> X; }\nimpl A<u8> for u8 { fn get(&self) -> u8 { *self } }\n#[allow(non_camel_case_types)]\nfn f<T, __zp0_U>(_t: T, x: &dyn A<__zp0_U>) -> __zp0_U { x.get() }\nfn main() { let y: u8 = f(1i32, &7u8 as &dyn A<u8>); println!(\"{}\", y); }\n"), vec![], "v4b");
    let d = check("fn main() { let _x: __zs0 = todo!(); }\n");
    assert!(d.len() == 1 && d[0].1.contains("cannot find type `__zs0`"), "{d:?}");
    let mut s = Session::new(Options { jobs: 1, no_cache: true, edition: 2018, ..Options::default() });
    let d: Vec<(usize, String)> = s.check("#![deny(bare_trait_objects)]\n#![allow(bare_trait_objects)]\ntrait X {}\nimpl X for i32 {}\nfn take(_x: &X) {}\nfn main() { take(&1); }\n").into_iter().map(|d| (d.line, d.msg)).collect();
    assert_eq!(d, vec![], "v5");
    // (an item's deny of the lint with others before it; a trait object's argument `&mut i32` is no `&T`)
    let mut s = Session::new(Options { jobs: 1, no_cache: true, edition: 2018, ..Options::default() });
    let d: Vec<(usize, String)> = s.check("#[deny(unused, bare_trait_objects)]\nfn function(x: &SomeTrait) {\n    let _ = x;\n}\ntrait SomeTrait {}\nfn main() {}\n").into_iter().map(|d| (d.line, d.msg)).collect();
    assert!(d.len() == 1 && d[0].0 == 2 && d[0].1.contains("trait objects without an explicit `dyn` are deprecated"), "{d:?}");
    // (such an attribute inside a string or a comment is none)
    let mut s = Session::new(Options { jobs: 1, no_cache: true, edition: 2018, ..Options::default() });
    let d: Vec<(usize, String)> = s.check("const NOTE: &str = r\"#[deny(unused, bare_trait_objects)]\";\n// #[deny(bare_trait_objects)]\ntrait X {}\nimpl X for i32 {}\nfn take(_x: &X) {}\nfn main() { take(&1); println!(\"{}\", NOTE.len()); }\n").into_iter().map(|d| (d.line, d.msg)).collect();
    assert_eq!(d, vec![], "v6");
    let d = check("trait A<T> { fn get(&self) -> i32; }\nimpl<'a> A<&'a mut i32> for u8 { fn get(&self) -> i32 { 1 } }\nfn f<T>(x: &dyn A<&T>) -> i32 { x.get() }\nfn main() {\n    let b: &dyn A<&mut i32> = &1u8;\n    println!(\"{}\", f(b));\n}\n");
    assert!(d.len() == 1 && d[0].0 == 6, "{d:?}");
}

/// Each error of the program: its line, and a part of its message (one error for each fn)
fn errors_at(src: &str, exp: &[(usize, &str)], what: &str) {
    let d = check(src);
    assert!(d.len() == exp.len() && d.iter().zip(exp).all(|(d, e)| d.0 == e.0 && d.1.contains(e.1)), "{what}\n{d:?}");
}

#[test]
fn unchecked_utf8_conversions_borrow_the_input() {
    errors_at(r#"fn shared<'a>(bytes: &'a [u8; 1]) -> &'static str {
    unsafe { std::str::from_utf8_unchecked(&bytes[..]) }
}
fn mutable<'a>(bytes: &'a mut [u8; 1]) -> &'static mut str {
    unsafe { std::str::from_utf8_unchecked_mut(&mut bytes[..]) }
}
fn main() {}
"#, &[(2, "'a` must outlive `'static"), (5, "'a` must outlive `'static")], "slice to string lifetime");
}

#[test]
fn collected_closure_keeps_borrows_that_escape() {
    errors_at(r#"fn inspect<'a>(item: &'a u32, limit: &u32) -> &'a u32 {
    assert!(item > limit);
    item
}
fn retained<'a>(nodes: &'a [u32]) -> impl Iterator<Item = &'a u32> + 'a {
    let limit = 4;
    nodes.iter().map(|item| inspect(item, &limit))
}
fn borrowed<'a>(nodes: &'a [u32]) -> Vec<&'a u32> {
    let limit = 4;
    nodes.iter().map(|_| keep(&limit)).collect()
}
fn keep(value: &u32) -> &u32 { value }
fn main() {}
"#, &[(7, "closure may outlive the current function"), (11, "closure may outlive the current function")], "a returned adapter and a collected borrowed item");
    errors_at(r#"struct Reader;
impl Reader { fn clone_from<'a>(&self, source: &'a u32) -> &'a u32 { source } }
fn borrowed<'a>(nodes: &'a [u32]) -> Vec<&'a u32> {
    let limit = 4;
    nodes.iter().map(|_| Reader.clone_from(&limit)).collect()
}
fn main() {}
"#, &[(5, "closure may outlive the current function")], "an inherent method named clone_from can return its borrow");
}

#[test]
fn part29_drop_temporaries() {
    // (a temporary whose type implements `Drop` lives to the end of its statement, also where it is a field access's
    // base or a method's receiver (`D(&*v).0.len()`, `D(&*v).iter()`), and a loop's header's to the end of the loop
    // (`for x in D(&*v).iter()`, `while let Some(_) = D(&*v).0.first()`). The condition of an `if` / `while` and a
    // match guard end their temporaries: no false error for `if D(&*v).0.len() > 0 { v.push(1) }`. A temporary of the
    // tail of a block outlives the block's locals (E0597). Each case was checked with rustc 1.97: zustc reports each
    // fn's first error on rustc's line)
    errors_at(r#"struct D<'a>(&'a [i32]);
impl Drop for D<'_> { fn drop(&mut self) {} }
impl D<'_> { fn iter(&self) -> std::slice::Iter<'_, i32> { self.0.iter() } }
struct W<'a>(&'a [i32]);
impl W<'_> { fn iter(&self) -> std::slice::Iter<'_, i32> { self.0.iter() } }
fn a() { let mut v = vec![1, 2]; for x in D(&*v).iter() { v.push(*x); break; } }
fn b() { let mut v = vec![1, 2]; for x in W(&*v).iter() { v.push(*x); break; } }
fn c() { let mut v = vec![1, 2]; let n = D(&*v).0.len(); v.push(n as i32); }
fn d() { let mut v = vec![1, 2]; match D(&*v).0.len() { n => v.push(n as i32) } }
fn main() { a(); b(); c(); d(); }
"#, &[(6, r#"cannot borrow `v` as mutable because it is also borrowed as immutable"#), (9, r#"`v` does not live long enough"#)], "dr1");
    errors_at(r#"struct D<'a>(&'a [i32]);
impl Drop for D<'_> { fn drop(&mut self) {} }
fn e() { let mut v = vec![1, 2]; let _g = D(&*v); v.push(1); }
fn f() { let mut v = vec![1, 2]; { let _n = D(&*v).0.len(); v.push(1); } }
fn g() { let mut v = vec![1, 2]; if D(&*v).0.len() > 0 { v.push(1); } }
fn h() { let mut v = vec![1, 2]; while D(&*v).0.len() < 5 { v.push(1); } }
fn main() { e(); f(); g(); h(); }
"#, &[(3, r#"cannot borrow `v` as mutable because it is also borrowed as immutable"#)], "dr2");
    errors_at(r#"struct D<'a>(&'a [i32]);
impl Drop for D<'_> { fn drop(&mut self) {} }
impl D<'_> { fn iter(&self) -> std::slice::Iter<'_, i32> { self.0.iter() } fn len(&self) -> usize { self.0.len() } }
fn a1() { let mut v = vec![1, 2]; for x in D(&*v).0.iter() { v.push(*x); break; } }
fn a2() { let mut v = vec![1, 2]; for _ in 0..D(&*v).len() { v.push(1); break; } }
fn a3() { let mut v = vec![1, 2]; for x in D(&*v).iter() { v.push(*x); break; } }
fn a4() { let mut v = vec![1, 2]; while let Some(_) = D(&*v).0.first() { v.push(1); break; } }
fn main() { a1(); a2(); a3(); a4(); }
"#, &[(4, r#"cannot borrow `v` as mutable because it is also borrowed as immutable"#), (5, r#"cannot borrow `v` as mutable because it is also borrowed as immutable"#), (6, r#"cannot borrow `v` as mutable because it is also borrowed as immutable"#), (7, r#"cannot borrow `v` as mutable because it is also borrowed as immutable"#)], "dr3");
    errors_at(r#"struct D<'a>(&'a [i32]);
impl Drop for D<'_> { fn drop(&mut self) {} }
fn b1() { let mut v = vec![1, 2]; while let Some(_) = D(&*v).0.first() { v.push(1); } }
fn b2() { let mut v = vec![1, 2]; let n = D(&*v).0.len(); v.push(n as i32); }
fn b3() { let mut v = vec![1, 2]; match D(&*v).0.len() { n => { v.push(n as i32); } } }
fn b4() { let mut v = vec![1, 2]; if let Some(_) = D(&*v).0.first() { v.push(1); } }
fn main() { b1(); b2(); b3(); b4(); }
"#, &[(3, r#"cannot borrow `v` as mutable because it is also borrowed as immutable"#), (5, r#"`v` does not live long enough"#), (6, r#"`v` does not live long enough"#)], "dr4");
    // (the scopes that end such temporaries, where rustc ends them: a statement, a block's tail, the condition of an
    // `if` / `while`, a guard, a loop that is a statement or a tail; none of these is an error in rustc 1.97)
    errors_at(r#"struct D<'a>(&'a [i32]);
impl Drop for D<'_> { fn drop(&mut self) {} }
impl D<'_> { fn iter(&self) -> std::slice::Iter<'_, i32> { self.0.iter() } }
fn t1() { let mut v = vec![1]; for x in D(&*v).iter() { let _ = x; } v.push(1); }
fn t2() -> usize { let mut v = vec![1]; let n = { for x in D(&*v).iter() { let _ = x; } 1 }; v.push(1); n }
fn t3() { let v = vec![1]; while let Some(_) = D(&*v).0.first() { break; } }
fn t4() { let v = vec![1]; while D(&*v).0.len() > 5 { } }
fn t5() { let v = vec![1]; if D(&*v).0.len() > 5 { } }
fn t6() { let v = vec![1]; loop { if D(&*v).0.len() > 0 { break; } } }
fn t7() { let v = vec![1]; for x in D(&*v).iter() { let _ = x; } }
fn t8() { let v = vec![1]; match 1 { n if D(&*v).0.len() > n => {} _ => {} } }
fn t9() -> usize { let v = vec![1]; if D(&*v).0.len() > 5 { 1 } else { 2 } }
fn main() { t1(); t2(); t3(); t4(); t5(); t6(); t7(); t8(); t9(); }
"#, &[], "ts");
    errors_at(r#"struct D<'a>(&'a [i32]);
impl Drop for D<'_> { fn drop(&mut self) {} }
fn c1() { let v = vec![1, 2]; for x in D(&*v).0.iter() { let _ = x; } }
fn c2() { let v = vec![1, 2]; match D(&*v).0.len() { _ => {} } }
fn c3() { let v = vec![1, 2]; while let Some(_) = D(&*v).0.first() { break; } }
fn c4() { let v = vec![1, 2]; if let Some(_) = D(&*v).0.first() { } }
fn c5() -> usize { let v = vec![1, 2]; D(&*v).0.len() }
fn main() { c1(); c2(); c3(); c4(); c5(); }
"#, &[(4, r#"`v` does not live long enough"#), (6, r#"`v` does not live long enough"#), (7, r#"`v` does not live long enough"#)], "dr5");
}

#[test]
fn part29_returned_temporaries() {
    // (a temporary's loan that the returned value holds is E0515 where it is returned, as in rustc, not E0716 where it
    // goes away: `for ref x in xs { result.push(x) } result`, also where a loop over a `&mut Iter` makes the temporary
    // in its header, after a use (`println!`) or an assignment of the returned local. One that no return holds stays
    // E0716 (`*result[0]`, line 17))
    errors_at(r#"fn f(xs: Vec<i32>) -> Vec<&'static i32> {
    let mut result = Vec::new();
    for ref x in xs {
        result.push(x);
    }
    result
}
fn g<'a>(xs: &mut std::slice::Iter<'a, i32>) -> Vec<&'a &'a i32> {
    let mut result = Vec::new();
    for ref x in xs {
        result.push(x);
    }
    result
}
fn h(xs: Vec<i32>) -> i32 {
    let mut result = Vec::new();
    for ref x in xs {
        result.push(x);
    }
    *result[0]
}
fn main() {}
"#, &[(6, r#"cannot return value referencing temporary value (E0515)"#), (13, r#"cannot return value referencing temporary value (E0515)"#), (17, r#"temporary value dropped while borrowed"#)], "p28/fr1");
    errors_at(r#"fn f(xs: Vec<i32>) -> Vec<&'static i32> {
    let mut result = Vec::new();
    for ref x in xs {
        result.push(x);
    }
    println!("{:?}", result);
    result
}
fn g(xs: Vec<i32>) -> Vec<&'static i32> {
    let mut result = Vec::new();
    for ref x in xs {
        result.push(x);
    }
    let r2 = result;
    r2
}
fn main() {}
"#, &[(7, r#"cannot return value referencing temporary value (E0515)"#), (15, r#"cannot return value referencing temporary value (E0515)"#)], "p28/fr2");
    errors_at(r#"fn h<'a>(xs: &mut std::slice::Iter<'a, i32>) -> Vec<&'a &'a i32> {
    let mut result = Vec::new();
    for ref x in xs {
        result.push(x);
    }
    println!("{}", result.len());
    result = Vec::new();
    result
}
fn h2(xs: Vec<i32>) -> Vec<&'static i32> {
    let mut result = Vec::new();
    for ref x in xs {
        result.push(x);
    }
    println!("{}", result.len());
    result = Vec::new();
    result
}
fn main() {}
"#, &[(8, r#"cannot return value referencing temporary value (E0515)"#), (17, r#"cannot return value referencing temporary value (E0515)"#)], "p29t/g3");
}

#[test]
fn part29_positions() {
    // (an error's earlier borrow at a node the lowering made (`&*v` of a Vec, read as `&v[..]`) is at its operand,
    // not at the start of the fn ("(at 1:1)"), where rustc 1.97 points. A `&` has no position of its own, so `D(&v)`
    // and `&*b` of a Box are at their operand (4:43, 1:45), one column after rustc's `&`, as on main)
    errors_at(r#"struct D<'a>(&'a [i32]);
fn k() { let mut v = vec![1]; let r = &*v; v.push(1); let _ = r; }
fn k2() { let mut v = vec![1]; let r = D(&*v); v.push(1); let _ = r; }
fn k3() { let mut v = vec![1]; let r = D(&v); v.push(1); let _ = r; }
fn main() {}
"#, &[(2, r#"cannot borrow `v` as mutable because it is also borrowed as immutable (at 2:41)"#), (3, r#"cannot borrow `v` as mutable because it is also borrowed as immutable (at 3:44)"#), (4, r#"cannot borrow `v` as mutable because it is also borrowed as immutable (at 4:43)"#)], "pos1");
    errors_at(r#"fn k1() { let mut b = Box::new(5); let r = &*b; *b = 1; let _ = r; }
fn k2() { let mut v = vec![1]; let r = &v[0]; v.push(1); let _ = r; }
fn k3() { let mut v = vec![1]; let r = &*v; v.push(1); let _ = r; }
fn k4() { let mut s = String::new(); let r = &*s; s.push('a'); let _ = r; }
fn main() {}
"#, &[(1, r#"cannot assign to `*b` because it is borrowed (at 1:45)"#), (2, r#"cannot borrow `v` as mutable because it is also borrowed as immutable (at 2:41)"#), (3, r#"cannot borrow `v` as mutable because it is also borrowed as immutable (at 3:42)"#), (4, r#"cannot borrow `s` as mutable because it is also borrowed as immutable (at 4:48)"#)], "pos2");
}

#[test]
fn part29_review() {
    // (a temporary receiver that a method takes by value (`consume(self)`) holds nothing of what it borrowed after
    // the call: no E0506 for the assignment after it. One borrowed (`peek(&self)`) holds it to the end of the
    // statement, E0506 as in rustc 1.97)
    errors_at("struct D<'a>(&'a i32);\nimpl Drop for D<'_> { fn drop(&mut self) {} }\nimpl D<'_> { fn consume(self) -> i32 { *self.0 } }\nfn main() {\n    let mut x = 1;\n    let t = (D(&x).consume(), { x = 2; });\n    let _ = t;\n    println!(\"{}\", x);\n}\n", &[], "r3");
    errors_at("struct D<'a>(&'a i32);\nimpl Drop for D<'_> { fn drop(&mut self) {} }\nimpl D<'_> { fn peek(&self) -> i32 { *self.0 } }\nfn main() {\n    let mut x = 1;\n    let t = (D(&x).peek(), { x = 2; });\n    let _ = t;\n}\n", &[(6, "cannot assign to `x` because it is borrowed")], "r4");
    // (the call takes such a receiver after its arguments: an argument that writes what it borrows is E0506, as in
    // rustc 1.97; a write after the call is not)
    errors_at("struct D<'a>(&'a i32);\nimpl Drop for D<'_> { fn drop(&mut self) {} }\nimpl D<'_> {\n    fn consume(self, _: ()) -> i32 { *self.0 }\n}\nfn a() { let mut x = 1; let _ = D(&x).consume({ x = 2; }); }\nfn c() { let mut x = 1; let r = D(&x).consume(()); x = 2; println!(\"{} {}\", r, x); }\nfn main() { a(); c(); }\n", &[(6, "cannot assign to `x` because it is borrowed")], "r6");
    // (a returned local assigned after the use of a temporary it borrowed: rustc 1.97 reports E0515 at the return,
    // as zustc does)
    errors_at("fn f() -> &'static str {\n    let mut r = String::new().as_str();\n    println!(\"{}\", r);\n    r = \"ok\";\n    r\n}\nfn main() { println!(\"{}\", f()); }\n", &[(5, "cannot return value referencing temporary value (E0515)")], "r2");
}

#[test]
fn part30_pattern_moves() {
    // (a by-value binding's move out of what the scrutinee owns is at its arm, where rustc 1.97 reports a use after
    // it (8, 20); a move through a reference, which cannot be made, stays at the scrutinee (E0507, 12))
    errors_at(r#"fn array() -> [(String, String); 3] { Default::default() }
fn f() {
    let a = array();
    match a {
        [_, _, _x] => {}
    }
    match a {
        [.., _y] => {}
    }
}
fn g(x: &Option<String>) {
    match *x {
        Some(_s) => {}
        None => {}
    }
}
fn h() {
    let t = (String::new(), 1);
    let s = match t { (s, _) => s };
    let _u = t.0;
    let _ = s;
}
fn main() { f(); g(&None); h(); }
"#, &[(8, r#"use of moved value"#), (12, r#"cannot move out of"#), (20, r#"use of moved value"#)], "pm");
}

#[test]
fn part30_outlives_bounds() {
    // (an outlives bound on a type implies its parts': `Self: 'b` in an impl's method, `D<'a>: 'b`, `E<'a, T>: 'b`
    // and `&'a T: 'b` give 'a: 'b, so returning a `&'a` for a `&'b` is no error; without the bound it is (8). A caller
    // must meet it (4, 6). Lines as rustc 1.97's)
    errors_at(r#"struct D<'a>(&'a i32);
impl<'a> D<'a> {
    fn keep<'b>(self) -> &'b i32 where Self: 'b { self.0 }
}
struct E<'a, T>(&'a T);
fn f<'a, 'b>(x: D<'a>) -> &'b i32 where D<'a>: 'b { x.0 }
fn g<'a, 'b, T>(x: E<'a, T>) -> &'b T where E<'a, T>: 'b { x.0 }
fn h<'a, 'b>(x: D<'a>) -> &'b i32 { x.0 }
fn main() { let v = 1; let d = D(&v); println!("{}", d.keep()); println!("{} {} {}", f(D(&v)), g(E(&v)), h(D(&v))); }
"#, &[(8, r#"lifetime may not live long enough"#)], "w1");
    errors_at(r#"struct D<'a>(&'a i32);
fn f<'a, 'b>(x: D<'a>) -> &'b i32 where D<'a>: 'b { x.0 }
fn k<'a, 'b, T>(x: &'a T) -> &'b T where &'a T: 'b { x }
fn caller<'x>(d: D<'x>) -> &'static i32 { f(d) }
fn caller2<'x>(d: D<'x>) -> &'x i32 { f(d) }
fn caller3<'x>(v: &'x i32) -> &'static i32 { k(v) }
fn main() { let v = 1; println!("{} {}", caller2(D(&v)), k(&v)); }
"#, &[(4, r#"lifetime may not live long enough"#), (6, r#"lifetime may not live long enough"#)], "w2");
}

#[test]
fn part30_index_deref_and_box_self() {
    // (a field read through a type's own Index and then its Deref (`v[0].f` with `Output = MyPtr<Foo>`) type-checks,
    // and its borrow is checked: E0506 for the assignment of `v` while `&v[0].f` lives, at rustc 1.97's line. A
    // `self: Box<Self>` method called on a temporary Box (`Box::new(S).f()`, `mk().f()`) type-checks)
    errors_at(r#"use std::ops::{Deref, Index};
struct MyVec<T> { x: T }
impl<T> Index<usize> for MyVec<T> { type Output = T; fn index(&self, _: usize) -> &T { &self.x } }
struct MyPtr<T> { x: T }
impl<T> Deref for MyPtr<T> { type Target = T; fn deref(&self) -> &T { &self.x } }
struct Foo { f: usize }
fn ok() -> usize {
    let v = MyVec { x: MyPtr { x: Foo { f: 22 } } };
    let i = &v[0].f;
    *i + v[0].f
}
fn bad() {
    let mut v = MyVec { x: MyPtr { x: Foo { f: 22 } } };
    let i = &v[0].f;
    v = MyVec { x: MyPtr { x: Foo { f: 23 } } };
    let _ = *i;
    let _ = v;
}
fn main() { println!("{}", ok()); bad(); }
"#, &[(15, r#"cannot assign to `v` because it is borrowed"#)], "ix");
    errors_at(r#"struct S;
impl S { fn f(self: Box<Self>) -> i32 { 1 } fn g(self: Box<Self>, k: i32) -> i32 { k } }
struct D<'a>(&'a i32);
impl D<'_> { fn get(self: Box<Self>) -> i32 { *self.0 } }
fn mk() -> Box<S> { Box::new(S) }
fn main() {
    let x = 5;
    println!("{} {} {} {}", Box::new(S).f(), mk().f(), Box::new(S).g(2), Box::new(D(&x)).get());
}
"#, &[], "bxall");
}

#[test]
fn part30_trait_object_lifetime_bounds() {
    // (std's `Any` is `trait Any: 'static`: a field `Box<dyn Any + 'a>` is E0478, as for a trait of the program's with
    // a `'static` bound. An elided object lifetime defaults to the trait's own bound, which it then meets: `&'a dyn
    // MyAny` is no error, `&'a (dyn MyAny + 'a)` is (line 4). Lines as rustc 1.97's)
    errors_at(r#"struct H<'a> { v: Box<dyn std::any::Any + 'a> }
struct G { v: Box<dyn std::any::Any> }
struct K<'a> { v: &'a (dyn std::any::Any + 'static) }
fn main() {}
"#, &[(1, r#"lifetime bound not satisfied"#)], "any2");
    errors_at(r#"trait MyAny: 'static {}
impl MyAny for i32 {}
struct S<'a> { v: &'a dyn MyAny }
struct T<'a> { v: &'a (dyn MyAny + 'a) }
fn main() { let x = 1; let s = S { v: &x }; let _ = s.v; }
"#, &[(4, r#"lifetime bound not satisfied"#)], "any4");
}

#[test]
fn part30_review() {
    // (a bound on a type alias implies nothing of the parts written in it, which what it stands for may not have:
    // `Erased<'a>: 'static` with `type Erased<'a> = ();` is no `'a: 'static` (2), where `W<'a>: 'static` of a struct
    // is, and its caller must meet it (5). Lines as rustc 1.97's)
    errors_at(r#"type Erased<'a> = ();
fn f<'a>(x: &'a i32) -> &'static i32 where Erased<'a>: 'static { x }
struct W<'a>(&'a i32);
fn g<'a>(x: &'a i32) -> &'static i32 where W<'a>: 'static { x }
fn main() { let v = 1; let _ = (f(&v), g(&v)); }
"#, &[(2, "lifetime may not live long enough"), (5, "does not live long enough")], "a1");
    // (an `unsafe fn` with `self: Box<Self>` called on a temporary Box outside `unsafe` is E0133; inside it is not)
    // (a `self: Box<Self>` method's result that borrows through the Box's value is tied to what it borrows, on a
    // Box local and on a temporary one: E0515 at each return, as in rustc 1.97)
    errors_at(r#"struct S<'a>(&'a i32);
impl<'a> S<'a> { fn get(self) -> &'a i32 { self.0 } fn getb(self: Box<Self>) -> &'a i32 { self.0 } }
fn f<'x>() -> &'x i32 { let x = 5; S(&x).get() }
fn g<'x>() -> &'x i32 { let x = 5; let b = Box::new(S(&x)); b.getb() }
fn h<'x>() -> &'x i32 { let x = 5; Box::new(S(&x)).getb() }
fn main() { let _ = (f(), g(), h()); }
"#, &[(3, "E0515"), (4, "E0515"), (5, "E0515")], "b2");
    // (`Self: 'static` of an impl whose self type is a type alias that drops its lifetime (`Erased<'a>` with
    // `type Erased<'a> = ();`) implies nothing of 'a; of a struct's (`D<'a>`) it implies 'a: 'b)
    errors_at(r#"type Erased<'a> = ();
trait Leak<'a> { fn leak(x: &'a i32) -> &'static i32 where Self: 'static; }
impl<'a> Leak<'a> for Erased<'a> { fn leak(x: &'a i32) -> &'static i32 where Self: 'static { x } }
struct D<'a>(&'a i32);
impl<'a> D<'a> { fn keep<'b>(self) -> &'b i32 where Self: 'b { self.0 } }
fn main() {}
"#, &[(3, "lifetime may not live long enough")], "sa");
    // (what `Self: 'b` implies of the self type's lifetimes is dropped only for those inside a type alias's arguments:
    // not for an impl's type parameter `T` that shadows a `type T`, nor `D<'a, T>` naming the alias `T` beside 'a,
    // nor 'a also written outside `Erased<'a>`, nor a trait object's lifetime; `W<Erased<'a>>` is an error (9))
    errors_at(r#"type T = ();
struct D<'a, X>(&'a i32, X);
impl<'a, T> D<'a, T> { fn keep<'b>(&self, x: &'a i32) -> &'b i32 where Self: 'b { x } }
fn f<'a, 'b, T>(x: E<'a, T>) -> &'b i32 where E<'a, T>: 'b { x.0 }
struct E<'a, X>(&'a i32, X);
fn g<'a, 'b>(x: &'a i32) -> &'b i32 where D<'a, T>: 'b { x }
fn main() { let n = 1; let d = D(&n, ()); println!("{} {} {}", d.keep(&n), f(E(&n, 0u8)), g(&n)); let _: T = (); }
"#, &[], "sh");
    errors_at(r#"type T = ();
type Erased<'a> = ();
struct D<'a, X>(&'a i32, X);
impl<'a> D<'a, T> { fn k1<'b>(&self, x: &'a i32) -> &'b i32 where Self: 'b { x } }
impl<'a> D<'a, Erased<'a>> { fn k2<'b>(&self, x: &'a i32) -> &'b i32 where Self: 'b { x } }
trait Tr {}
impl<'a> dyn Tr + 'a { fn k3<'b>(&self, x: &'a i32) -> &'b i32 where Self: 'b { x } }
struct W<X>(X);
impl<'a> W<Erased<'a>> { fn k4<'b>(&self, x: &'a i32) -> &'b i32 where Self: 'b { x } }
fn main() {}
"#, &[(9, "lifetime may not live long enough")], "sh2");
    // (a bound on a generic associated type with lifetime arguments (`T::A<'a>: 'static`) is one component of its
    // own: it implies nothing of 'a)
    errors_at(r#"trait Tr { type A<'x>; }
fn bad<'a, T: Tr>(x: &'a i32) -> &'static i32 where T::A<'a>: 'static { x }
fn main() {}
"#, &[(2, "lifetime may not live long enough")], "g1");
    // (an inherent `unsafe fn` with `self: Box<Self>` is chosen before a trait's method of the name, as in rustc:
    // E0133 outside `unsafe`)
    errors_at(r#"struct S;
impl S { unsafe fn f(self: Box<Self>) -> i32 { 1 } }
trait T { fn f(self: Box<Self>) -> i32; }
impl T for S { fn f(self: Box<Self>) -> i32 { 2 } }
fn main() { println!("{}", Box::new(S).f()); }
"#, &[(5, "call to unsafe function")], "un2");
    errors_at(r#"struct S;
impl S { unsafe fn f(self: Box<Self>) -> i32 { 1 } }
fn main() { let a = unsafe { Box::new(S).f() }; let b = Box::new(S).f(); println!("{} {}", a, b); }
"#, &[(3, "call to unsafe function")], "u1");
}

#[test]
fn part31_closure_error_position() {
    // (an error with no position of its own in a closure's body (a move out of a reference by its parameter's
    // pattern) is at the closure, on rustc 1.97's line, not at the line of the fn it is in)
    errors_at("use std::collections::HashMap;\n\nfn main() {\n    let _ = HashMap::<String, i32>::new().iter().filter(|&(&_k, &_v)| { true });\n}\n", &[(4, "cannot move out of")], "cp");
}

#[test]
fn part31_const_local_borrow() {
    // (a const's or a static's initializer block that ends in a borrow of one of its own locals is E0597, the value
    // being 'static: at rustc 1.97's line, also for one written inside a fn body (hoisted); a borrow of a literal is
    // promoted and is not)
    errors_at("const Z: &'static isize = {\n    let p = 3;\n    &p\n};\nfn main() { println!(\"{}\", Z); }\n", &[(3, "`p` does not live long enough")], "c1");
    errors_at("fn main() {\n    static Y: &'static isize = { let q = 4; &q };\n    println!(\"{}\", Y);\n}\n", &[(2, "`q` does not live long enough")], "c2");
    errors_at("const OK: &'static i32 = { let _p = 3; &5 };\nfn main() { println!(\"{}\", OK); }\n", &[], "c3");
}

#[test]
fn part31_collect_and_temporary_scrutinee() {
    // (a `collect` into a written `Vec<_>` yields the iterator's items (`&str`), as rustc selects `FromIterator` at the
    // `let`: `&parts[0]` returned as a `&'a str` is a `&&str` coerced, no E0515 (borrowck/
    // cannot-return-ref-to-fn-param-in-filter-map.rs's make_entry). Returning `&parts[0]` itself is E0515 (6))
    errors_at(r#"fn e1<'a>(s: &'a String) -> Option<&'a str> {
    let parts: Vec<_> = s.split('|').collect();
    if let [commit, ..] = &parts[..] { Some(commit) } else { None }
}
fn e2<'a>(s: &'a String) -> &'a str { let parts: Vec<_> = s.split('|').collect(); let c = &parts[0]; c }
fn bad<'a>(s: &'a String) -> &'a &'a str { let parts: Vec<_> = s.split('|').collect(); &parts[0] }
fn main() { let s = "1|2".to_string(); let _ = (e1(&s), e2(&s), bad(&s)); }
"#, &[(6, "cannot return")], "cl");
    // (a temporary scrutinee matched by a `&` pattern that binds by value moves out through the reference: E0508 /
    // E0507 at the scrutinee (2, 3, 4), as of a local; not by `ref` (1), nor a `Copy` binding (5). Lines as rustc 1.97's)
    errors_at(r#"fn f1(l1: &[String], l2: &[String]) { match (l1, l2) { (&[], &[ref hd, ..]) => { let _ = hd; } _ => {} } }
fn f2(l1: &[String], l2: &[String]) { match (l1, l2) { (&[], &[hd, ..]) => { drop(hd); } _ => {} } }
fn f3(a: &String, b: &String) { match (a, b) { (_, &s) => { drop(s); } } }
fn f4(a: &Option<String>) { match (1, a) { (_, &Some(s)) => { drop(s); } _ => {} } }
fn f5(a: &Option<u32>) -> u32 { match (1, a) { (_, &Some(n)) => n, _ => 0 } }
fn main() {}
"#, &[(2, "cannot move out of"), (3, "cannot move out of"), (4, "cannot move out of")], "ts");
    // (of the uses of what one move moved, the one rustc reports: after the loop the move is in, before its next
    // iteration's, also of a loop over a range and of nested loops)
    errors_at(r#"fn a(n: usize) {
    let s = String::new();
    for _ in 0..n { if s.len() > 0 { drop(s); continue; } }
    drop(s);
}
fn b(v: Vec<String>, w: Vec<&str>) {
    for foo in v { for bar in &w { if foo == *bar {
        drop(foo);
        continue;
    } }
    drop(foo);
    }
}
fn main() {}
"#, &[(4, "use of moved value"), (11, "use of moved value")], "mv");
}

#[test]
fn part31_review() {
    // (a `collect` in parentheses yields the iterator's items at its `let` too: no false E0515)
    errors_at(r#"fn e2<'a>(s: &'a String) -> &'a str { let parts: Vec<_> = (s.split('|').collect()); let c = &parts[0]; c }
fn main() { let s = "1|2".to_string(); println!("{}", e2(&s)); }
"#, &[], "pc");
    // (a `&&&u8` passed as a `&&u8` keeps its type: `***c` is a `u8`)
    errors_at(r#"fn take(_: &&u8) {}
fn main() { let x = 1u8; let c = &&&x; take(c); let y: u8 = ***c; println!("{}", y); }
"#, &[], "dd");
    // (a const's block that borrows through a local reference (`let p = &DATA; &p.0`) borrows DATA: no E0597 (2);
    // of a local tuple's field it is E0597 (3), as in rustc 1.97)
    errors_at(r#"static DATA: (i32,) = (3,);
const OK: &'static i32 = { let p = &DATA; &p.0 };
const BAD: &'static i32 = { let p = (3,); &p.0 };
fn main() { println!("{} {}", OK, BAD); }
"#, &[(3, "does not live long enough")], "cr");
    // (nor through a local whose written type is an alias of a reference (3): the summary does not know aliases, so a
    // written path counts as the local's own storage only where its value is built there (5))
    errors_at(r#"static DATA: (i32,) = (3,);
type Alias = &'static (i32,);
const OK: &'static i32 = { let p: Alias = &DATA; &p.0 };
type Pair = (i32,);
const BAD: &'static i32 = { let p: Pair = (4,); &p.0 };
fn main() { println!("{} {}", OK, BAD); }
"#, &[(5, "does not live long enough")], "ca");
    // (a move out through a `&mut` pattern of a temporary scrutinee is out of a mutable reference)
    errors_at(r#"fn f(a: &mut Option<String>) { match (1, a) { (_, &mut Some(s)) => { drop(s); } _ => {} } }
fn main() {}
"#, &[(1, "cannot move out of a mutable reference")], "mr");
}

#[test]
fn part32_shared_ref_captures_by_deref() {
    // (edition 2021: a closure that uses a shared reference it captures (`h: &T`, `&self`) only through a deref of it
    // (`h.mk()`, `self.n()`, `o.name.cmp(..)`) captures `*h` by reference, the same as a copy of h: collected from a
    // `filter_map` or boxed, it may outlive the fn (no E0373), as in rustc 1.97. A local String it borrows (10) is
    // E0373; using `h` itself (`let x = h`, 11) is rustc's E0373 too, not reported yet)
    errors_at(r#"struct H<'a>(&'a str);
impl<'a> H<'a> {
    fn mk(&self) -> Option<&str> { Some(self.0) }
    fn n(&self) -> usize { self.0.len() }
    fn all<'s>(&'s self, v: &[u8]) -> Vec<&'s str> { v.iter().filter_map(|_| self.mk()).collect() }
    fn boxed<'s>(&'s self) -> Box<dyn Fn() -> usize + 's> { Box::new(|| self.n()) }
}
fn f4<'r>(h: &'r H<'r>, v: Vec<u8>) -> Vec<&'r str> { v.iter().filter_map(|_| h.mk()).collect() }
fn f5<'r>(h: &'r H<'r>) -> Box<dyn Fn() -> usize + 'r> { Box::new(|| h.n()) }
fn f6<'r>(h: &'r H<'r>) -> Box<dyn Fn() -> usize + 'r> { let s = String::new(); Box::new(|| s.len() + h.n()) }
fn f7<'r>(h: &'r H<'r>) -> Box<dyn Fn() -> &'r H<'r> + 'r> { Box::new(|| { let x = h; x }) }
fn main() { let h = H("ab"); println!("{:?} {} {:?} {} {}", h.all(&[1, 2]), h.boxed()(), f4(&h, vec![1]), f5(&h)(), f7(&h)().0); let _ = f6(&h); }
"#, &[(10, "closure may outlive")], "dr");
    errors_at(r#"use std::cmp::Ordering;
struct Task { pri: u32, name: String }
fn c1(s: &Task, o: &Task) -> Ordering { s.pri.cmp(&o.pri).then_with(|| o.name.cmp(&s.name)) }
fn c2(s: &Task, o: &Task) -> bool { let f = || o.name.len() > s.name.len(); f() }
fn c3(s: &Task) -> usize { let f = || s.name.len(); f() }
fn main() { let t = Task { pri: 1, name: "a".into() }; println!("{:?} {} {}", c1(&t, &t), c2(&t, &t), c3(&t)); }
"#, &[], "dc");
    // (a `for` over an Option's `iter()` binds its pattern at the iterable: a move out through `&a` is E0507 at
    // `x.iter()` (3), as in rustc 1.97, not at the fn's line)
    errors_at(r#"fn main() {
    let x: Option<Box<i32>> = Some(Box::new(1));
    for &a in x.iter() {
        let _ = a;
    }
    let y = Some(String::new());
    for s in y.iter() { println!("{}", s); }
}
"#, &[(3, "cannot move out of a shared reference")], "fo");
    // (a `&mut T` wanted of a `&mut &T`: the deref coercion borrows mutably through a `&`, E0596 where the value is
    // coerced (2; rustc also reports the `let .. else` at 6, zustc a fn's first error); not of a `&mut &mut T` (4))
    errors_at(r#"fn main() {
    let a: &mut Option<i32> = &mut &Some(5i32);
    let mut o = Some(1);
    let b: &mut Option<i32> = &mut &mut o;
    let _ = (a, b);
    let Some(n): &mut Option<i32> = &mut &Some(5i32) else { return };
    *n += 1;
}
"#, &[(2, "E0596")], "ms");
}

#[test]
fn part32_const_nested_block_borrow() {
    // (a block in a const's initializer whose value borrows one of its own locals, also inside a call in an `unsafe`
    // block: E0597 (1), as in rustc 1.97; a block whose value copies its local out is not (2, 3))
    // (of a raw pointer's type, a borrow of the block's own local is no E0597 but a dangling pointer, at the item)
    errors_at("const FOO: *const u32 = { let x = 42; &x };\nfn main() {}\n", &[(1, "encountered dangling pointer")], "dp");
    // (a local with no value: E0381 at the borrow, whatever the const's type (consts/issue-78655.rs))
    errors_at("const FOO: *const u32 = {\n    let x;\n    &x\n};\nfn main() {}\n", &[(3, "E0381")], "ui");
    errors_at(r#"const A: &'static [i32; 3] = unsafe { std::mem::transmute({ let _ = 1; { let s = [0i32; 3]; &s } }) };
const B: usize = { let v = [1, 2]; v.len() };
const C: &'static i32 = &{ let q = 5; q };
fn main() { println!("{:?} {} {}", A, B, C); }
"#, &[(1, "`s` does not live long enough")], "cn");
}

#[test]
fn part32_closure_pattern_captures() {
    // (edition 2021: a closure's pattern that tests nothing captures nothing: the unit variant of an enum of one
    // variant (5), a unit struct (6); a struct pattern captures the fields it names (7). An enum of two variants is
    // read (8: E0505, as in rustc 1.97))
    errors_at(r#"enum SingleVariant { A }
enum Two { A, B }
struct Unit;
struct SStruct { a: u32, b: u32 }
fn a() { let sv = SingleVariant::A; let c = || { match sv { SingleVariant::A => () } }; let _m = sv; c(); }
fn b(mut x: (Unit, u32)) { let r = &mut x.0; let _ = || { let (Unit, a) = x; a }; let _ = *r; }
fn c(mut x: SStruct) { let r = &mut x.a; let _ = || { let SStruct { b, .. } = x; b }; let _ = *r; }
fn d() { let t = Two::A; let c = || { match t { Two::A => (), Two::B => () } }; let _m = t; c(); }
fn main() { a(); }
"#, &[(8, "cannot move out of `t` because it is borrowed")], "pc");
}

#[test]
fn part32_review() {
    // (review of #159, each case checked with rustc 1.97: a `let` of a raw pointer's type in a const coerces its
    // block's tail before the block ends (1: no error), a reference's does not (4: E0597))
    errors_at("const C: () = {\n    let _: *const u32 = { let x = 42; &x };\n};\nconst E: () = {\n    let _: *const u32 = { let y: &u32 = { let x = 42; &x }; y };\n};\nfn main() { let _ = C; let _ = E; }\n", &[(5, "`x` does not live long enough")], "rp");
    // (a closure's pattern that binds a `&mut` field by value moves it (6, 12: E0382 after the call; the closure is
    // `FnOnce`, 17), one that binds a Copy field reads it (22: no error))
    errors_at(r#"struct S<'a> { p: &'a mut i32, q: i32 }
struct T<'a>(&'a mut i32);
fn a(mut n: i32) {
    let s = S { p: &mut n, q: 1 };
    let c = || { let S { p, .. } = s; p };
    c(); let _ = &s.p;
}
fn b(mut n: i32) {
    let s = T(&mut n);
    let c = || { let T(p) = s; p };
    c();
    let _ = &s.0;
}
fn d(mut n: i32) {
    let s = (&mut n, 1);
    let mut c = || { let (p, _) = s; *p += 1; };
    c(); c();
}
fn e(mut n: i32) {
    let s = S { p: &mut n, q: 1 };
    let c = || { let S { q, .. } = s; q };
    c(); let _ = &s.p;
}
fn main() {}
"#, &[(6, "use of moved value: `s.p`"), (12, "use of moved value: `s.0`"), (17, "use of moved value: `c`")], "rm");
    // (a constant of an enum of one variant in a closure's pattern compares the value: it is read (7: E0506); a
    // union's pattern captures the union (12: E0506 for a write to another field), and names one field)
    errors_at(r#"#[derive(PartialEq, Eq)]
enum E { V(u32) }
impl E { const ZERO: E = E::V(0); }
union U { a: u32, b: u32 }
fn f() {
    let mut e = E::V(1);
    let c = || match e { E::ZERO => 1, _ => 0 };
    e = E::V(2);
    c();
}
fn g() {
    let mut u = U { a: 1 };
    let c = || unsafe { let U { a: ref x } = u; };
    u.b = 2;
    c();
}
fn h() -> u32 { let u = U { a: 1 }; unsafe { let U { b } = u; b } }
fn main() {}
"#, &[(8, "cannot assign to `e` because it is borrowed"), (14, "cannot assign to `u.b` because it is borrowed")], "rc");
    // (second review: a union's pattern borrows the union's memory, so a write to the field it binds or to another one
    // is E0506 while the binding lives (6, 14); a pattern that binds nothing of the union (`U { a: _ }`) captures
    // nothing (21: no error))
    errors_at(r#"union U { a: u32, b: u32 }
fn f() {
    let mut u = U { a: 1 };
    unsafe {
        let U { a: ref x } = u;
        u.b = 2;
        println!("{}", x);
    }
}
fn g() {
    let mut u = U { a: 1 };
    unsafe {
        let U { a: ref x } = u;
        u.a = 2;
        println!("{}", x);
    }
}
fn h() {
    let mut u = U { a: 1 };
    let c = || { let U { a: _ } = u; };
    u.b = 2;
    c();
}
fn main() {}
"#, &[(6, "cannot assign to `u.b` because it is borrowed"), (14, "cannot assign to `u.a` because it is borrowed")], "ru");
    // (a constant of another type with the variant's name (`Other::V`) compares the value: it is read (10: E0506); the
    // variant itself (`E::V`) is not (16: no error))
    errors_at(r#"#[derive(PartialEq, Eq)]
enum E { V }
struct Other;
impl Other {
    const V: E = E::V;
}
fn f() {
    let mut e = E::V;
    let c = || match e { Other::V => 1, _ => 0 };
    e = E::V;
    c();
}
fn g() {
    let mut e = E::V;
    let c = || match e { E::V => 1 };
    e = E::V;
    c();
}
fn main() {}
"#, &[(10, "cannot assign to `e` because it is borrowed")], "ro");
}

#[test]
fn part33_pattern_moves_and_guards() {
    // (each case checked with rustc 1.97: zustc reports each fn's first error on rustc's line)
    // (a `ref mut` binding where the default binding mode is by shared reference: E0596 at the binding (2, 5); an
    // explicit `&` pattern's binding through a `&` is the borrow check's (8); through a `&mut`, accepted (11))
    errors_at(r#"enum Foo { Bar(i32) }
fn a(arr: Vec<Foo>) { if let (Some(Foo::Bar(ref mut val)), _) = (&arr.get(0), 0) { *val = 1; } }
fn b(o: &Option<i32>) {
    match o {
        Some(ref mut v) => *v = 1,
        None => {}
    }
}
fn c(o: &(i32, i32)) { let &(ref mut x, _) = o; *x = 1; }
fn d(o: &mut Option<(i32, String)>) { if let Some((ref mut x, ref mut s)) = o { *x = 1; s.push('x'); } }
fn main() {}
"#, &[(2, "cannot borrow data in a `&` reference as mutable"), (5, "cannot borrow data in a `&` reference as mutable"), (9, "as mutable")], "rm");
    // (a pattern that moves a field reached through an overloaded deref: E0507 at the scrutinee, also where the
    // binding needs no drop (6, 9); a Copy field and a `ref` binding are accepted (12, 15); a `Box`'s field moves (18))
    errors_at(r#"use std::ops::Deref;
struct Wrap<T>(T);
struct NonCopy(());
struct St { field: Option<NonCopy>, n: Option<i32>, s: Option<String> }
impl<T> Deref for Wrap<T> { type Target = T; fn deref(&self) -> &T { &self.0 } }
fn a(w: Wrap<St>) -> usize { if let Some(_v) = w.field { 1 } else { 0 } }
fn b(w: Wrap<St>) -> usize {
    match w.s {
        Some(v) => v.len(),
        None => 0,
    }
}
fn c(w: Wrap<St>) -> i32 { if let Some(n) = w.n { n } else { 0 } }
fn d(w: Wrap<St>) -> usize {
    match w.s { Some(ref v) => v.len(), None => 0 }
}
fn e(w: Box<St>) -> usize {
    match w.s { Some(v) => v.len(), None => 0 }
}
fn main() {}
"#, &[(6, "cannot move out of dereference of `Wrap<St>`"), (8, "cannot move out of dereference of `Wrap<St>`")], "od");
    // (a move out of what a reference that is no place points to: E0507 (2, 3, 5); a borrow of it, a Copy part, a
    // method call through it are accepted (6))
    errors_at(r#"struct A(String);
fn a(x: A) { let _y = *&x; }
fn b(v: Vec<String>) -> String { *v.first().unwrap() }
fn id<T>(x: &T) -> &T { x }
fn c(v: String) -> String { *id(&v) }
fn d(v: Vec<String>) -> usize { let r = &*v.first().unwrap(); let n = (*v.first().unwrap()).len(); r.len() + n }
fn main() {}
"#, &[(2, "cannot move out of a shared reference"), (3, "cannot move out of a shared reference"), (5, "cannot move out of a shared reference")], "nr");
    // (in a match guard the arm's bindings are seen by shared reference: a move (3), an assignment (9), a mutable
    // borrow (14), one through a `&mut` binding (19) are E0507 / E0594 / E0596; reads, clones and the arm's own uses
    // are accepted (23))
    errors_at(r#"fn a(x: Option<String>) -> usize {
    match x {
        Some(v) if { drop(v); false } => 1,
        _ => 0,
    }
}
fn b(x: Option<i32>) -> usize {
    match x {
        Some(mut y) if { y += 1; false } => 1,
        _ => 0,
    }
}
fn c(x: Option<Vec<i32>>) -> usize {
    match x { Some(v) if { v.push(1); true } => 1, _ => 0 }
}
fn d(o: Option<&mut Vec<i32>>) -> usize {
    match o {
        Some(r) if r.len() > 1 => { r.push(1); r.len() }
        Some(r) if { r.push(1); true } => 0,
        _ => 0,
    }
}
fn e(x: Option<String>) -> usize {
    match x { Some(v) if { let w = v.clone(); w.len() > 1 } => v.len(), Some(mut v) => { v.push('a'); v.len() }, None => 0 }
}
fn main() {}
"#, &[(3, "cannot move out of `v` in pattern guard"), (9, "cannot assign to `y`, as it is immutable for the pattern guard"), (14, "cannot borrow `v` as mutable, as it is immutable for the pattern guard"), (19, "cannot borrow `*r` as mutable, as it is immutable for the pattern guard")], "pg");
}

#[test]
fn part33_receivers_returned_closures_and_aggregates() {
    // (each case checked with rustc 1.97: zustc reports each fn's first error on rustc's line)
    // (a `self: Box<Self>` or `self: Pin<&mut Self>` receiver moves into the call: a use after is E0382 (10, 16))
    errors_at(r#"use std::pin::Pin;
struct Foo(i32);
impl Foo {
    fn bar(self: Box<Self>) {}
    fn baz(self: Pin<&mut Self>) {}
}
fn a() {
    let b = Box::new(Foo(1));
    b.bar();
    b.bar();
}
fn c() {
    let mut f = Foo(1);
    let p = Pin::new(&mut f);
    p.baz();
    p.baz();
}
fn main() {}
"#, &[(10, "use of moved value: `b`"), (16, "use of moved value: `p`")], "rv");
    // (a closure that borrows a local, held in a local returned as an `impl Trait`: rustc's E0597 at the use in its
    // body of what it captures (7, the `p` that `println!` names, not `p.x`); returned itself or in a `Box<dyn ..>`,
    // E0373 at the closure (13))
    errors_at(r#"#[derive(Debug)]
struct Point { x: i32, y: i32 }
fn foo() -> impl FnMut() {
    let mut p = Point { x: 1, y: 2 };
    let c = || {
        p.x += 5;
        println!("{:?}", p);
    };
    c
}
fn bar() -> Box<dyn Fn() -> i32> {
    let p = Point { x: 1, y: 2 };
    let d = || p.x;
    Box::new(d)
}
fn main() {}
"#, &[(7, "`p` does not live long enough"), (13, "closure may outlive the current function")], "rc");
    // (a tuple, an array or a struct's literal returned holds what its parts borrow: E0515 also where the signature
    // has one region (1, 2, 3))
    errors_at(r#"fn a(x: &str) -> (&str, &&str) { (x, &x) }
fn b(x: &i32) -> [&i32; 1] { let y = *x; [&y] }
struct W<'a> { r: &'a i32 }
fn c(x: &i32) -> W<'_> { let y = *x; W { r: &y } }
fn d(x: &i32) -> (&i32, u8) { (x, 1) }
fn main() {}
"#, &[(1, "cannot return"), (2, "cannot return"), (4, "cannot return")], "ag");
}

#[test]
fn part33_review_of_159() {
    // (the minor findings of #159's third review, each checked with rustc 1.97: a variant written through a type alias
    // of the enum (`A::V`) captures nothing (5: no error); a guard's write to another field of a union the pattern
    // tests is E0510 (13), as one to the field itself (21))
    errors_at(r#"enum E { V }
type A = E;
fn f() {
    let mut e = E::V;
    let c = || match e { A::V => 1 };
    e = E::V;
    c();
}
union U { a: u32, b: u32 }
fn g(mut u: U) {
    unsafe {
        match u {
            U { a: 0 } if { u.b = 1; true } => (),
            _ => (),
        }
    }
}
fn h(mut u: U) {
    unsafe {
        match u {
            U { a: 0 } if { u.a = 1; true } => (),
            _ => (),
        }
    }
}
fn main() {}
"#, &[(13, "cannot assign `u.b` in match guard"), (21, "cannot assign `u.a` in match guard")], "r3");
}

#[test]
fn part33_review_of_160() {
    // (#160's review, each checked with rustc 1.97: a unit struct's name in a `let` binds and moves nothing, through a
    // Deref too (no error); a struct update whose base gives only fields that hold no reference keeps none of the
    // base's loans (no E0515 at 13), one whose base gives a reference field does (E0515 at 19))
    errors_at(r#"use std::ops::Deref;
#[derive(Debug)]
struct Unit;
struct W(Unit);
impl Deref for W { type Target = Unit; fn deref(&self) -> &Unit { &self.0 } }
fn a() { let w = W(Unit); let Unit = *w; }
fn b() { let u = Unit; let Unit = u; println!("{:?}", u); }
struct S<'a> { r: &'a i32, n: usize }
fn c<'a>(x: &'a i32) -> S<'a> {
    let y = 5;
    let s = S { r: &y, n: 1 };
    let _ = s.r;
    S { r: x, ..s }
}
struct V<'a> { r: &'a i32, q: &'a i32 }
fn d<'a>(x: &'a i32) -> V<'a> {
    let y = 5;
    let s = V { r: &y, q: x };
    V { r: x, ..s }
}
fn main() { a(); b(); let z = 3; c(&z); d(&z); }
"#, &[(19, "`y` is dropped when the function returns")], "rv1");
    // (where a written field may hold a reference too, the base's loan may be in its region only: kept for a struct
    // of one lifetime that a given field has (E0515 at 6), not for one of two (2), a field of 'static (4) or type
    // parameters (8))
    errors_at(r#"struct V<'a, 'b> { r: &'a i32, q: &'b i32 }
fn d<'a, 'b>(x: &'a i32, z: &'b i32) -> V<'a, 'b> { let y = 5; let s = V { r: &y, q: z }; V { r: x, ..s } }
struct S<'a> { st: &'static str, r: &'a i32 }
fn a<'a>(x: &'a i32) -> S<'a> { let y = 5; let s = S { st: "x", r: &y }; S { r: x, ..s } }
struct T2<'a> { r: &'a i32, v: Vec<&'a i32> }
fn b<'a>(x: &'a i32) -> T2<'a> { let y = 5; let s = T2 { r: &y, v: vec![] }; T2 { r: x, ..s } }
struct G<A, B> { a: A, b: B }
fn c<'a>(x: &'a i32) -> G<&'a i32, &'static i32> { let y = 5; let s = G { a: &y, b: &3 }; G { a: x, ..s } }
fn main() { let z = 3; d(&z, &z); a(&z); b(&z); c(&z); }
"#, &[(6, "`y` is dropped when the function returns")], "rv3");
    // (in a guard, a closure that borrows an arm's binding mutably (E0596 at 4), and a write to an outer arm's binding
    // in a guard nested in its guard (E0594 at 12))
    errors_at(r#"fn e() {
    let x = Some(3);
    match x {
        Some(mut y) if { let mut c = || { y += 1; }; c(); true } => { let _ = y; }
        _ => {}
    }
}
fn f() {
    let x = Some(3);
    match x {
        Some(mut y) if match 0 {
            _ if { y += 1; true } => true,
            _ => false,
        } => { let _ = y; }
        _ => {}
    }
}
fn main() { e(); f(); }
"#, &[(4, "cannot borrow `y` as mutable, as it is immutable for the pattern guard"), (12, "cannot assign to `y`, as it is immutable for the pattern guard")], "rv2");
}

#[test]
fn part34_static_bounds_of_impl_args_and_fields() {
    // (an `impl Trait + 'static` argument's bound reaches the caller, as a written `T: 'static` does: E0310 at 2,
    // named `impl Debug` as rustc names it; one bounded so itself passes it on (4). Each checked with rustc 1.97)
    errors_at(r#"use std::fmt::Debug;
fn foo(d: impl Debug) { bar(d); }
fn bar(d: impl Debug + 'static) { let _ = d; }
fn ok(d: impl Debug + 'static) { bar(d); }
fn main() {}
"#, &[(2, "the parameter type `impl Debug` may not live long enough")], "sb1");
    // (a field that passes a type parameter to a type of the program that bounds it by 'static: rustc does not infer
    // `U: 'static` from it (RFC 2093), E0310 at the field; also in an enum's variant, through a Vec)
    errors_at(r#"struct Bar<T: 'static> { x: T }
struct Foo<U> { bar: Bar<U> }
fn main() {}
"#, &[(2, "the parameter type `U` may not live long enough")], "sb2");
    errors_at(r#"struct Bar<T: 'static> { x: T }
enum E<U> { A(Vec<Bar<U>>) }
fn main() {}
"#, &[(2, "the parameter type `U` may not live long enough")], "sb3");
    // (declared inline, in a where clause, through a trait that implies it (Any), or of 'static data: accepted; a
    // fn's parameter type is implied well formed)
    errors_at(r#"struct Bar<T: 'static> { x: T }
struct Ok1<U: 'static> { bar: Bar<U> }
struct Ok2<U> where U: 'static { bar: Bar<U> }
struct Ok3<U: std::any::Any> { bar: Bar<U> }
struct Ok4 { b: Bar<&'static str> }
fn f<T>(x: Bar<T>) { let _ = x; }
fn main() {}
"#, &[], "sb4");
}

#[test]
fn part34_array_element_coercions_and_cell_stores() {
    // (an array's and a repeat's element coerced by deref to the element type the context gives: `[&x, x]` with x:
    // `&[u8]` as `[&[u8]; 2]`, `[&s, "b"]` of a String as `[&str; 2]`. Checked with rustc 1.97)
    errors_at(r#"fn g(x: &[u8]) -> [&[u8]; 2] { [&x, x] }
fn h(x: &[u8]) -> [&[u8]; 1] { [&x; 1] }
fn main() { let s = String::from("a"); let a: [&str; 2] = [&s, "b"]; let _ = a; let v = vec![1u8]; g(&v); h(&v); }
"#, &[], "ac1");
    // (a Cell's `set` stores what its argument borrows in the cell: a value whose Drop may see it, holding a borrow
    // of one dropped before it (6), or of itself (10), also through a Vec's element (15), is E0597 at the borrow; a
    // type with no Drop is accepted (19-23))
    errors_at(r#"use std::cell::Cell;
struct D<'a>(Cell<Option<&'a D<'a>>>);
impl Drop for D<'_> { fn drop(&mut self) {} }
fn a() {
    let (d1, d2) = (D(Cell::new(None)), D(Cell::new(None)));
    d1.0.set(Some(&d2));
}
fn b() {
    let d = D(Cell::new(None));
    d.0.set(Some(&d));
}
struct C<'a> { v: Vec<D<'a>> }
fn c() {
    let (c1, c2) = (C { v: vec![D(Cell::new(None))] }, C { v: vec![] });
    c1.v[0].0.set(Some(&c2.v[0]));
}
struct N<'a>(Cell<Option<&'a N<'a>>>);
fn n() {
    let d = N(Cell::new(None));
    d.0.set(Some(&d));
    let (n1, n2) = (N(Cell::new(None)), N(Cell::new(None)));
    n1.0.set(Some(&n2));
    n2.0.set(Some(&n1));
}
fn main() { a(); b(); c(); n(); }
"#, &[(6, "`d2` does not live long enough"), (10, "`d` does not live long enough"), (15, "`c2` does not live long enough")], "cs1");
}

#[test]
fn part34_review_of_161() {
    // (#161's review, each checked with rustc 1.97: an `impl Trait + 'static` inside a parameter's type requires what
    // the argument borrows to be 'static, as a top-level one does (E0597 at 5, the fn's first); `let _ = d;` is no drop,
    // so a value with no Drop holding a loan of itself is accepted there (13); a move of a Drop value on one path does
    // not hide a loan of itself on another (E0597 at 20))
    errors_at(r#"fn take(_: Option<impl Copy + 'static>) {}
fn take2(_: impl Copy + 'static) {}
fn a() {
    let x = 1;
    take(Some(&x));
    take2(&x);
}
use std::cell::Cell;
struct N<'a>(Cell<Option<&'a N<'a>>>);
fn b() {
    let d = N(Cell::new(None));
    d.0.set(Some(&d));
    let _ = d;
}
struct D<'a>(Cell<Option<&'a D<'a>>>);
impl Drop for D<'_> { fn drop(&mut self) {} }
fn c(k: bool) {
    let d = D(Cell::new(None));
    if k {
        d.0.set(Some(&d));
    } else {
        drop(d);
    }
}
fn main() { a(); b(); c(true); }
"#, &[(5, "`x` does not live long enough"), (20, "`d` does not live long enough")], "rv1");
    // (a cell reached through a deref (`Rc<Cell<..>>`) stores the borrow in the local it is rooted at (E0597 at 7);
    // an array's element coerced from a `&mut &mut i32` reborrows `**rr`, which the array holds (E0506 at 13))
    errors_at(r#"use std::rc::Rc;
use std::cell::Cell;
fn a() {
    let c: Rc<Cell<Option<&i32>>> = Rc::new(Cell::new(None));
    {
        let x = 1;
        c.set(Some(&x));
    }
    let _ = c.get();
}
fn b(rr: &mut &mut i32) {
    let a: [&mut i32; 1] = [rr];
    **rr = 1;
    println!("{}", *a[0]);
}
fn main() { a(); let mut v = 0; let mut r = &mut v; b(&mut r); }
"#, &[(7, "`x` does not live long enough"), (13, "cannot assign to `**rr` because it is borrowed")], "rv2");
}

#[test]
fn part35_elided_lifetimes_in_impl_headers_and_async_fns() {
    // (an impl header writes a path's lifetimes: `impl MyTrait for Foo` with `struct Foo<'a>` is E0726 at Foo (4), as
    // `impl Lt for u32` with `trait Lt<'a>` is at Lt; `Foo<'_>` and the impl's own are accepted (5-7). Each checked
    // with rustc 1.97)
    errors_at(r#"trait MyTrait {}
trait Lt<'a> {}
struct Foo<'a>(&'a u8);
impl MyTrait for Foo {}
impl MyTrait for &Foo<'_> {}
impl<'a> Lt<'a> for Foo<'a> {}
impl Lt<'_> for u32 {}
fn main() {}
"#, &[(4, "implicit elided lifetime not allowed here (E0726)")], "el1");
    errors_at(r#"trait Lt<'a> {}
impl Lt for u32 {}
fn main() {}
"#, &[(2, "implicit elided lifetime not allowed here (E0726)")], "el2");
    // (an `async fn`'s parameter too: its future captures the lifetime; a fn that is not async elides it (6))
    errors_at(r#"struct HasLifetime<'a>(&'a bool);
async fn error(lt: HasLifetime) {
    if *lt.0 {}
}
async fn ok(lt: HasLifetime<'_>) { if *lt.0 {} }
fn no_error(lt: HasLifetime) { if *lt.0 {} }
fn main() {}
"#, &[(2, "implicit elided lifetime not allowed here (E0726)")], "el3");
}

#[test]
fn part35_drop_of_a_type_that_holds_no_reference() {
    // (#161's last finding, checked with rustc 1.97: the `Drop` of a type that holds no reference (`Token`) sees no
    // loan, so a tuple with it that holds a borrow of its own field (5), or of a local gone before it (11), is accepted;
    // a `Drop` type that holds the borrow still sees it (E0597 at 21))
    errors_at(r#"use std::cell::Cell;
struct Token;
impl Drop for Token { fn drop(&mut self) {} }
fn a() {
    let d = (Cell::new(None), 1, Token);
    d.0.set(Some(&d.1));
}
fn b() {
    let mut d = (None, Token);
    {
        let x = 1;
        d.0 = Some(&x);
    }
}
struct D<'a>(Option<&'a i32>);
impl Drop for D<'_> { fn drop(&mut self) {} }
fn c() {
    let mut d = D(None);
    {
        let x = 1;
        d.0 = Some(&x);
    }
}
fn main() { a(); b(); c(); }
"#, &[(21, "`x` does not live long enough")], "dk1");
}

#[test]
fn part36_fn_bounded_parameters_boxed_as_trait_objects() {
    // (zustc check of a generic fn nothing calls boxes a placeholder bounded by `FnMut(..)` into a `Box<dyn FnMut(..)>`:
    // it was "not a closure", so the fn went unchecked. Each was checked with rustc 1.97: f is moved (E0382 at 3), F
    // must outlive `'static` for a `Box<dyn FnMut(bool)>` (E0310 at 6), and the body's other errors are found (E0382
    // at 11); d and e are accepted)
    errors_at(r#"fn a<F: FnMut(bool)>(f: F) {
    let b: Box<dyn FnMut(bool)> = Box::new(f);
    drop(f);
}
fn b<F: FnMut(bool)>(f: F) -> Box<dyn FnMut(bool)> {
    Box::new(f)
}
fn c<F: FnMut(bool) + 'static>(f: F) -> Box<dyn FnMut(bool)> {
    let s = String::new();
    drop(s);
    drop(s);
    Box::new(f)
}
fn d<F: Fn() + 'static>(f: F) -> Box<dyn Fn()> {
    Box::new(f)
}
fn e<'a, F: FnOnce() -> u8 + 'a>(f: F) -> Box<dyn FnOnce() -> u8 + 'a> {
    Box::new(f)
}
fn main() {}
"#, &[(3, "use of moved value: `f`"), (6, "the parameter type `F` may not live long enough"), (11, "use of moved value: `s`")], "fb1");
}

#[test]
fn part36_items_in_const_and_static_initializers() {
    // (a fn written in a `const` / `static` initializer's block is hoisted as one in a fn body is, so it is checked:
    // E0507 at 3 and E0596 at 9, as in rustc 1.97 (borrowck/borrowck-fn-in-const-a.rs, span/borrowck-fn-in-const-b.rs);
    // the two `broken` are two fns)
    errors_at(r#"const MOVE: fn(&String) -> String = {
    fn broken(x: &String) -> String {
        return *x
    }
    broken
};
static MUTATE: fn(&Vec<String>) = {
    fn broken(x: &Vec<String>) {
        x.push(String::new());
    }
    broken
};
const OK: fn() -> i32 = {
    fn fine() -> i32 { 1 }
    fine
};
fn main() { let _ = OK(); }
"#, &[(3, "cannot move out of `*x`"), (9, "cannot borrow `*x` as mutable")], "ci1");
}

#[test]
fn part36_bindings_after_at() {
    // (rustc's check of `x @ sub` patterns, and the moves of their bindings, each checked with rustc 1.97 at the same
    // position (the parameter's, at its fn): a by-move x with a `ref` in sub (5, 12), a `ref` x with a move in sub
    // (6, 13), `ref mut` with `ref` (7, 9) and with `ref mut` (8), and x moved after sub moved a part of it (10) or all
    // of it (11). Copy parts, two `ref`s, `ref x @ copy` and default binding modes are accepted, as is `ref x` as a
    // parameter)
    errors_at(r#"struct U;
#[derive(Clone, Copy)]
struct C;
struct NC<A, B>(A, B);
fn a() { let a @ ref b = U; }
fn b() { let ref a @ b = U; }
fn c() { let ref mut a @ ref b = U; }
fn d() { let ref mut a @ ref mut b = U; }
fn e() { let ref a @ ref mut b = U; }
fn f() { let a @ NC(b, c @ NC(d, e)) = NC(C, NC(C, C)); }
fn g() { let a @ b = U; }
fn h(x: Option<String>) { match x { s @ Some(ref t) => {} None => {} } }
fn i(ref a @ b: U) {}
fn ok() {
    let a @ NC(b, c) = NC(C, C);
    let ref a @ ref b = U;
    let ref a @ b = C;
    match &Some(U) { a @ Some(b) => {} None => {} }
}
fn ok2(ref x: U) -> usize { let _ = x; 0 }
fn main() { ok(); ok2(U); }
"#, &[
        (5, "borrow of moved value"),
        (6, "cannot move out of value because it is borrowed"),
        (7, "cannot borrow value as immutable because it is also borrowed as mutable"),
        (8, "cannot borrow value as mutable more than once at a time"),
        (9, "cannot borrow value as mutable because it is also borrowed as immutable"),
        (10, "use of partially moved value: `a`"),
        (11, "use of moved value: `a`"),
        (12, "borrow of moved value"),
        (13, "cannot move out of value because it is borrowed"),
    ], "at1");
}

#[test]
fn part36_lifetime_bounds_of_impl_methods() {
    // (checked with rustc 1.97: a trait method's lifetime that a where clause bounds a type by (`where T: 'a`) is
    // early-bound, so the impl's, which nothing bounds, does not match it (E0195 at 9); a type parameter of an impl's
    // method bounded by `'static` where the trait's is bounded by its `'a` is stricter (E0276 at 7), not where the
    // impl gives the trait `'static` (C); a GAT's `where 'b2: 'a2` for the trait's `where 'a1: 'b1` is stricter (E0276
    // at 7, the bound), its `'a2: 'b2` is not)
    errors_at(r#"use std::fmt::Debug;
struct State;
trait Foo<T> {
    fn foo<'a>(&self, state: &'a State) -> &'a T
    where
        T: 'a;
}
impl<T> Foo<T> for Vec<T> {
    fn foo<'a>(&self, state: &'a State) -> &'a T {
        &self[0]
    }
}
fn main() {}
"#, &[(9, "lifetime parameters or bounds on method `foo` do not match the trait declaration")], "lb1");
    errors_at(r#"use std::fmt::Debug;
trait A<'a> {
    fn put<F>(&mut self, f: F) where F: Debug + 'a;
}
struct B;
impl<'a> A<'a> for B {
    fn put<F>(&mut self, f: F) where F: Debug + 'static {}
}
struct C;
impl A<'static> for C {
    fn put<F>(&mut self, f: F) where F: Debug + 'static {}
}
fn main() {}
"#, &[(7, "impl has stricter requirements than trait")], "lb2");
    errors_at(r#"trait G {
    type T<'a1, 'b1>
    where
        'a1: 'b1;
}
impl G for () {
    type T<'a2, 'b2> = () where 'b2: 'a2;
}
impl G for u8 {
    type T<'a2, 'b2> = () where 'a2: 'b2;
}
fn main() {}
"#, &[(7, "impl has stricter requirements than trait")], "lb3");
}

#[test]
fn part36_moves_of_at_patterns_after_a_return() {
    // (by-move-sub-pat-unreachable.rs: the moves of `a @ (b, c)` are the borrow check's, which rustc does not give the
    // code after `return;`; its check of the pattern itself still holds there (a by-move `a @ ref b`))
    errors_at(r#"fn f() {
    return;
    struct S;
    let a @ (b, c) = (S, S);
}
fn g() {
    return;
    struct S;
    let a @ ref b = S;
}
fn main() { f(); g(); }
"#, &[(9, "borrow of moved value")], "at2");
}

#[test]
fn part36_review_of_182() {
    // (#182's review, each checked with rustc 1.97: a `'static` bound the trait's signature implies (`x: &'static T`)
    // is not stricter (rv1); a GAT's outlives that follows through the trait's own lifetime (`'a: 't, 't: 'b`) is not
    // compared (rv2); a comment in a bound is no bound (rv3); a `;` in an array type ends no item, so the fn in a
    // `const _: [(); 1]` block is checked (rv4) and one in a fn with an array parameter is hoisted (rv7); a `rest @ ..`
    // is one of the bindings of an `x @ sub` (rv5); the verdict of a method's bounds is by its impl's header too (rv6))
    errors_at(r#"trait Tr {
    fn f<T>(x: &'static T);
}
impl Tr for () {
    fn f<T: 'static>(x: &'static T) {}
}
fn main() {}
"#, &[], "rv1");
    errors_at(r#"trait Tr<'t> {
    type A<'a, 'b> where 'a: 't, 't: 'b;
}
impl<'t> Tr<'t> for () {
    type A<'a, 'b> = () where 'a: 't, 't: 'b, 'a: 'b;
}
fn main() {}
"#, &[], "rv2");
    errors_at(r#"trait G {
    type T<'a1, 'b1>
    where
        'a1: /* c */ 'b1;
}
impl G for () {
    type T<'a2, 'b2> = () where 'a2: 'b2;
}
fn main() {}
"#, &[], "rv3");
    errors_at(r#"const _: [(); 1] = {
    fn bad<'a>(x: &'a u8) -> &'static u8 { x }
    [()]
};
fn main() {}
"#, &[(2, "lifetime may not live long enough")], "rv4");
    errors_at(r#"fn f() {
    return;
    let ref mut a @ [ref b @ ..] = [1u8];
}
fn g() {
    let ref mut a @ [ref b @ ..] = [1u8];
}
fn h() {
    let ref a @ [ref b @ ..] = [1u8];
}
fn main() { f(); g(); h(); }
"#, &[(3, "cannot borrow value as immutable because it is also borrowed as mutable"), (6, "cannot borrow value as immutable because it is also borrowed as mutable")], "rv5");
    errors_at(r#"trait Tr<'a> { fn f<T: 'a>(); }
struct A;
struct B;
impl Tr<'static> for A { fn f<T: 'static>() {} }
impl<'a> Tr<'a> for B { fn f<T: 'static>() {} }
fn main() {}
"#, &[(5, "impl has stricter requirements than trait")], "rv6");
    errors_at(r#"fn foo(a: [u8; 4]) -> u8 {
    fn inner() -> u8 { 1 }
    inner() + a[0]
}
fn main() { println!("{}", foo([1, 2, 3, 4])); }
"#, &[], "rv7");
}

#[test]
fn part36_second_review_of_182() {
    // (#182's second review, checked with rustc 1.97: a `'static` in the trait's signature implies nothing of a type
    // parameter it does not name (`x: &'static u8`), so the impl's `T: 'static` is stricter (rv8); `mut b @ ..` where
    // the default binding mode is by reference binds by value before edition 2024, so it borrows nothing beside the
    // `ref mut a` around it (rv9))
    errors_at(r#"trait Tr {
    fn f<T>(x: &'static u8);
}
impl Tr for () {
    fn f<T: 'static>(x: &'static u8) {}
}
fn main() {}
"#, &[(5, "impl has stricter requirements than trait")], "rv8");
    errors_at(r#"fn main() {
    let ref mut a @ [mut b @ ..] = &[1u8];
    let _ = (a, b);
}
"#, &[], "rv9");
}

#[test]
fn part36_third_review_of_182() {
    // (#182's review of 68c598c, checked with rustc 1.97: a `'static` implies a type parameter's bound only in the
    // type of a parameter or of the result that names both: `x: T, s: &'static str` does not, so `T: 'static` is
    // stricter (rv10); `x: W<'static, T>` with `struct W<'a, T: 'a>` may, and is accepted, as in rustc (rv11))
    errors_at(r#"trait Tr {
    fn f<T>(x: T, s: &'static str);
}
impl Tr for () {
    fn f<T: 'static>(x: T, s: &'static str) {}
}
fn main() {}
"#, &[(5, "impl has stricter requirements than trait")], "rv10");
    errors_at(r#"struct W<'a, T: 'a>(&'a T);
trait Tr {
    fn f<T>(x: W<'static, T>);
}
impl Tr for () {
    fn f<T: 'static>(x: W<'static, T>) {}
}
fn main() {}
"#, &[], "rv11");
}

#[test]
fn part37_impl_where_clauses_through_the_header() {
    // (an impl's method's where clause against the trait's, read through the impl header's trait arguments, each
    // checked with rustc 1.97: the trait's `T: 'a` is the impl's `U: 'a`, so `V: 'a` is stricter (E0276 at the bound,
    // 5:23, compare-method/region-unrelated.rs), as is `'a: 'b` that nothing gives (5:24, region-extra.rs). What the
    // trait's and the impl's headers give, what follows from the trait's outlives, and what a signature's type
    // implies (`x: &'a T`) are accepted; so are a `'static` the trait's signature implies by its type (`W<'static, T>`,
    // `&'static T` beside `[u8; 1]`))
    errors_at(r#"trait Master<'a, T, U> { fn foo() where T: 'a; }
impl<'a, U, V> Master<'a, U, V> for () { fn foo() where U: 'a {} }
trait Tr2<'a, 'b: 'a> { fn foo(); }
impl<'a, 'b: 'a> Tr2<'a, 'b> for () { fn foo() where 'b: 'a {} }
trait Tr3<'a, T> { fn foo(x: &'a T); }
impl<'a, T> Tr3<'a, T> for () { fn foo(x: &'a T) where T: 'a {} }
trait Tr4<'a> { fn foo() where Self: 'a; }
impl<'a, T> Tr4<'a> for Vec<T> { fn foo() where Vec<T>: 'a {} }
trait Tr5<'a, T> { fn foo(); }
impl<'a, T: 'a> Tr5<'a, T> for () { fn foo() where T: 'a {} }
trait Tr7<'a, 'b, 'c> { fn foo() where 'a: 'b, 'b: 'c; }
impl<'x, 'y, 'z> Tr7<'x, 'y, 'z> for () { fn foo() where 'x: 'z {} }
trait Tr8<'a> { fn foo(); }
impl<'a> Tr8<'a> for &'a u8 { fn foo() where 'a: 'a {} }
trait Tr11<'a, 'b> { fn foo(x: &'b &'a u8); }
impl<'a, 'b> Tr11<'a, 'b> for () { fn foo(x: &'b &'a u8) where 'a: 'b {} }
trait S4 { fn f<T>(x: W<'static, T>); }
struct W<'a, T: 'a>(&'a T);
impl S4 for () { fn f<T: 'static>(x: W<'static, T>) {} }
trait S5 { fn f<T>(a: [u8; 1], x: &'static T); }
impl S5 for () { fn f<T: 'static>(a: [u8; 1], x: &'static T) {} }
fn main() {}
"#, &[], "iw1");
    errors_at(r#"trait Master<'a, T: ?Sized, U> {
    fn foo() where T: 'a;
}
impl<'a, U, V> Master<'a, U, V> for () {
    fn foo() where V: 'a { }
}
fn main() {}
"#, &[(5, "impl has stricter requirements than trait")], "iw2");
    errors_at(r#"trait Master<'a, 'b> {
    fn foo();
}
impl<'a, 'b> Master<'a, 'b> for () {
    fn foo() where 'a: 'b { }
}
fn main() {}
"#, &[(5, "impl has stricter requirements than trait")], "iw3");
    // (#182's last finding: `(T, &'static str)` implies nothing of T, so `T: 'static` is stricter, 5:13)
    errors_at(r#"trait Tr {
    fn f<T>(x: (T, &'static str));
}
impl Tr for () {
    fn f<T: 'static>(x: (T, &'static str)) {}
}
fn main() {}
"#, &[(5, "impl has stricter requirements than trait")], "iw4");
}

#[test]
fn part37_closures_by_reference_and_moved_fields() {
    // (checked with rustc 1.97: `&func` is an `Fn` only where func is, so an `FnMut` closure passed by reference where
    // `Fn` is wanted is E0525 at the closure (5:20, closures/fnmut-shared-reference-requires-fn.rs); `&mut func` where
    // `FnMut` is wanted and `&g` of an `Fn` closure are accepted, as is a move closure that moves a field of what it
    // captures out (`let t = s.1;`), which was "not supported")
    errors_at(r#"fn requires_fn<F: Fn()>(_: F) {}
fn requires_fnmut<F: FnMut()>(_: F) {}
fn a() {
    let mut value = 0;
    let mut func = || value += 1;
    requires_fn(&func);
}
fn b() {
    let mut value = 0;
    let mut func = || value += 1;
    requires_fnmut(&mut func);
    requires_fnmut(&mut func);
}
fn c() {
    let s = String::new();
    let g = || drop(&s);
    requires_fn(&g);
}
struct S(String, String);
fn d() {
    let s = S(String::new(), String::new());
    let c = move || {
        let t = s.1;
        drop(t);
    };
    c();
}
fn main() { a(); b(); c(); d(); }
"#, &[(5, "expected a closure that implements the `Fn` trait, but this closure only implements `FnMut`")], "cl1");
}

#[test]
fn part37_mut_rest_bindings_by_value() {
    // (before edition 2024, `mut rest @ ..` where the default binding mode is by reference binds by value: an array
    // of the elements between (`let [mut b @ ..] = &[1u8];` makes b a `[u8; 1]`), as rustc 1.97 does; a `ref` rest
    // stays a slice)
    errors_at(r#"fn main() {
    let [mut b @ ..] = &[1u8];
    let _: [u8; 1] = b;
    let [x, mut rest @ .., y] = &[1u8, 2, 3, 4];
    rest[0] = 9;
    println!("{} {:?} {}", x, rest, y);
    let arr = [10u32, 20, 30];
    if let [_, ref tail @ ..] = arr {
        println!("{:?}", tail);
    }
    let r = &[5i32, 6];
    let [ref a @ ..] = r;
    println!("{:?}", a);
}
"#, &[], "rb1");
}

#[test]
fn part37_where_clauses_with_the_parts_of_a_type() {
    // (the first cycle's regression, traits/elaborate-type-region.rs (run-pass): the trait's `T: 'a` is the impl's
    // `[U]: 'a`, `&'b U: 'a`, `Bar<'b, T>: 'a` or `fn(T): 'a`, which give what their parts outlive (RFC 1214); a
    // projection's (`U::Item: 'a`) gives nothing of U. And the impl's `Self` is its self type. Each as rustc 1.97)
    errors_at(r#"trait Master<'a, T: ?Sized> {
    fn foo() where T: 'a;
}
impl<'a, U> Master<'a, [U]> for () {
    fn foo() where U: 'a { }
}
impl<'a, 'b, U> Master<'a, &'b U> for () {
    fn foo() where 'b: 'a, U: 'a { }
}
struct Bar<'a, T: 'a> { x: &'a T }
impl<'a, 'b, T> Master<'a, Bar<'b, T>> for () {
    fn foo() where 'b: 'a, T: 'a { }
}
impl<'a, T> Master<'a, fn(T)> for () {
    fn foo() where T: 'a { }
}
trait Leak<'a> { fn leak() where Self: 'a; }
struct D<'a>(&'a i32);
impl<'a, 'b> Leak<'a> for D<'b> { fn leak() where Self: 'a {} }
fn main() {}
"#, &[], "ep1");
}

#[test]
fn part37_review_impl_where_clauses() {
    // (#221's review, each checked with rustc 1.97. Accepted: a trait's method whose array type holds a `;`, a method
    // named `f` with its own parameter, an impl's `where` on its own line, nested references (`&'b &'a u8` gives
    // `'a: 'b`), what a signature's type gives through `Self`, a defaulted trait argument left out, and `&F` where the
    // bound is on F)
    errors_at(r#"trait Tr<'a, T> { fn run(_: [u8; 1]) where T: 'a; }
impl<'a, T> Tr<'a, T> for () { fn run(_: [u8; 1]) where T: 'a {} }
trait Tf<'a> { fn f<T>() where T: 'a; }
impl<'a> Tf<'a> for () { fn f<U>() where U: 'a {} }
trait Tw<'a> { fn f() where Self: 'a; }
struct W<T>(T);
impl<'a, T> Tw<'a> for W<T>
where T: Copy {
    fn f() where W<T>: 'a {}
}
trait Tn<'a, 'b> { fn run(_: &'b &'a u8); }
impl<'a, 'b> Tn<'a, 'b> for () { fn run(_: &'b &'a u8) where 'a: 'b {} }
trait Ts<'a> { fn foo(x: &'a Self); }
impl<'a, T> Ts<'a> for W<T> { fn foo(x: &'a W<T>) where T: 'a {} }
trait Td<'a, T = ()> { fn run() where T: 'a; }
impl<'a, U> Td<'a> for W<U> { fn run() where (): 'a {} }
fn inspect<F: FnMut()>(_: &F) {}
fn main() {
    let mut n = 0;
    let c = || n += 1;
    inspect(&c);
}
"#, &[], "rw1");
    // (stricter: the impl header's types give nothing here (`for &'a T`, `Tr<'a, &'a T>`), two parts of a tuple give
    // no order of their lifetimes, a trait's method's bound of its own parameter is not the impl's of that name, and a
    // defaulted argument left out is the default; at the failing predicate's bound, on the line an impl in a fn body
    // is written on)
    let e = "impl has stricter requirements than trait";
    errors_at("trait Tr8<'a> { fn foo(); }\nimpl<'a, T> Tr8<'a> for &'a T { fn foo() where T: 'a {} }\nfn main() {}\n", &[(2, e)], "rw2");
    errors_at("trait Tr<'a, X> { fn foo(); }\nimpl<'a, T> Tr<'a, &'a T> for () { fn foo() where T: 'a {} }\nfn main() {}\n", &[(2, e)], "rw3");
    errors_at("trait Tr<'a, 'b> { fn run(_: (&'a u8, &'b u8)); }\nimpl<'a, 'b> Tr<'a, 'b> for () { fn run(_: (&'a u8, &'b u8)) where 'a: 'b {} }\nfn main() {}\n", &[(2, e)], "rw4");
    errors_at("struct W<U>(U);\ntrait Tr<'a> { fn run<U>() where U: 'a; }\nimpl<'a, U> Tr<'a> for W<U> { fn run<V>() where V: 'a, U: 'a {} }\nfn main() {}\n", &[(3, e)], "rw5");
    errors_at("struct W<U>(U);\ntrait Tr<'a, T = ()> { fn run(); }\nimpl<'a, U> Tr<'a> for W<U> { fn run() where U: 'a {} }\nfn main() {}\n", &[(3, e)], "rw6");
    errors_at("trait Tr<'a, T> { fn f() where T: 'a; }\nimpl<'a, T, U> Tr<'a, T> for (U,) {\n    fn f() where T: 'a,\n        U: 'a {}\n}\nfn main() {}\n", &[(4, e)], "rw7");
    errors_at("fn main() {\n    trait Tr<'a, T> { fn f() where T: 'a; }\n    impl<'a, T, U> Tr<'a, T> for (U,) {\n        fn f() where U: 'a {}\n    }\n}\n", &[(4, e)], "rw8");
    // (`&c` where the parameter is `&F` and F: Fn: c, which mutates what it captures, is only an FnMut (E0525 at the
    // closure, 4:13))
    errors_at("fn inspect<F: Fn()>(_: &F) {}\nfn main() {\n    let mut n = 0;\n    let c = || n += 1;\n    inspect(&c);\n}\n", &[(4, "expected a closure that implements the `Fn` trait")], "rw9");
}

#[test]
fn part37_review_impl_where_clauses_2() {
    // (#221's second review, each checked with rustc 1.97. Accepted: a `b']'` in an array length before the
    // declaration's `;`, a `:` in a default (`T = fn(x: u8)`), a bound that holds for every lifetime (`fn(u8): 'a`))
    errors_at(r#"trait Tr<'a, T> { fn f(_: [u8; b']' as usize]) where T: 'a; }
impl<'a, T> Tr<'a, T> for () { fn f(_: [u8; b']' as usize]) where T: 'a {} }
trait Td<'a, T = fn(x: u8)> { fn f() where T: 'a; }
impl<'a, U> Td<'a, U> for () { fn f() where U: 'a {} }
trait Tz<'a, T = fn(x: u8)> { fn f(); }
impl<'a> Tz<'a> for () { fn f() where fn(u8): 'a {} }
fn main() {}
"#, &[], "rw10");
    // (stricter: `&'a <T as Has>::Item` gives nothing of T, the trait's method's own `T` is not the impl header's,
    // and a header whose `for` starts a line is compared too)
    let e = "impl has stricter requirements than trait";
    errors_at("trait Has { type Item; }\ntrait Tr<'a, T: Has> { fn f(_: &'a <T as Has>::Item); }\nimpl<'a, T: Has> Tr<'a, T> for () { fn f(_: &'a <T as Has>::Item) where T: 'a {} }\nfn main() {}\n", &[(3, e)], "rw11");
    errors_at("trait Tr<'a> { fn f<T>(_: &'a T); }\nimpl<'a, T> Tr<'a> for (T,) { fn f<U>(_: &'a U) where T: 'a {} }\nfn main() {}\n", &[(2, e)], "rw12");
    errors_at("trait Tr<'a, T> { fn f(); }\nimpl<'a, T> Tr<'a, T>\nfor () { fn f() where T: 'a {} }\nfn main() {}\n", &[(3, e)], "rw13");
    errors_at("trait Tr<'a, T> { fn f(); }\nimpl<'a, T> Tr<'a, for<'b> fn(&'b T)>\nfor () { fn f() where T: 'a {} }\nfn main() {}\n", &[(3, e)], "rw14");
}

#[test]
fn part37_review_impl_where_clauses_3() {
    // (#221's third review, each checked with rustc 1.97. Accepted: a `b'['` in an array length before the method's
    // body, and a bound that a signature's type gives with the header's outlives (`x: &'b T` and `'b: 'a` give
    // `T: 'a`))
    errors_at(r#"trait Tr<'a, T> {
    fn f(_: [u8; b'[' as usize]) where T: 'a;
}
impl<'a, T> Tr<'a, T> for () {
    fn f(_: [u8; b'[' as usize]) where T: 'a {}
}
trait Tb<'a, 'b: 'a, T> {
    fn f(_: &'b T);
}
impl<'a, 'b: 'a, T> Tb<'a, 'b, T> for () {
    fn f(_: &'b T) where T: 'a {}
}
fn main() {}
"#, &[], "rw15");
    // (stricter: a default with a `b'>'` in it is read as the default, so the impl's `U: 'a` is compared, 7:21)
    errors_at(r#"trait Has<A> {}
impl Has<[u8; b'>' as usize]> for () {}
trait Tr<'a, T: Has<[u8; b'>' as usize]> = ()> {
    fn f();
}
impl<'a, U> Tr<'a> for (U,) {
    fn f() where U: 'a {}
}
fn main() {}
"#, &[(7, "impl has stricter requirements than trait")], "rw16");
}

#[test]
fn part38_methods_of_impls_for_trait_objects() {
    // (#169: methods of `impl dyn Tr { .. }` and of a trait's impl for the object, `impl X for dyn Tr`, found through
    // the object and called with it as `&self`; each checked with rustc 1.97. A header's object not behind a reference
    // is `dyn Tr + 'static` (a written `+ '_` is not), so the call needs the receiver's object to be 'static, rustc's
    // E0521: none here, where it is or the impl says `'_`)
    errors_at(r#"trait Tr { fn name(&self) -> u8; }
impl dyn Tr { fn m(&self) -> u8 { self.name() + 1 } }
struct S;
impl Tr for S { fn name(&self) -> u8 { 1 } }
trait ObjectTrait {}
trait MyTrait { fn use_self(&self) -> &() { panic!() } }
impl MyTrait for dyn ObjectTrait + '_ {}
trait Other { fn other(&self) -> &(); }
impl Other for dyn ObjectTrait + '_ { fn other(&self) -> &() { panic!() } }
fn a<'a>(val: &'a dyn ObjectTrait) -> &'a () { val.use_self() }
fn b<'a>(val: &'a dyn ObjectTrait) -> &'a () { val.other() }
fn c<'a>(val: &'a (dyn Tr + 'static)) -> u8 { val.m() }
fn main() {
    let r: &dyn Tr = &S;
    let x: Box<dyn Tr> = Box::new(S);
    let _ = (r.m(), (*x).m(), x.m());
}
"#, &[], "dy1");
    let e = "lifetime may not live long enough";
    // (an inherent method of `impl dyn ObjectTrait`, the trait's method for the object, its default, and the default
    // named as `MyTrait::use_self(val)`: each requires 'a: 'static)
    errors_at("trait ObjectTrait {}\nimpl dyn ObjectTrait { fn use_self(&self) -> &() { panic!() } }\nfn use_it<'a>(val: &'a dyn ObjectTrait) -> &'a () {\n    val.use_self()\n}\nfn main() {}\n", &[(4, e)], "dy2");
    errors_at("trait ObjectTrait {}\ntrait MyTrait { fn use_self(&self) -> &(); }\nimpl MyTrait for dyn ObjectTrait { fn use_self(&self) -> &() { panic!() } }\nfn use_it(val: &dyn ObjectTrait) -> &() {\n    val.use_self()\n}\nfn main() {}\n", &[(5, e)], "dy3");
    errors_at("trait ObjectTrait {}\ntrait MyTrait { fn use_self(&self) -> &() { panic!() } }\nimpl MyTrait for dyn ObjectTrait {}\nfn use_it<'a>(val: &'a dyn ObjectTrait) -> &'a () {\n    val.use_self()\n}\nfn main() {}\n", &[(5, e)], "dy4");
    errors_at("trait ObjectTrait {}\ntrait MyTrait { fn use_self(&self) -> &() { panic!() } }\nimpl MyTrait for dyn ObjectTrait {}\nfn use_it<'a>(val: &'a dyn ObjectTrait) -> &'a () {\n    MyTrait::use_self(val)\n}\nfn main() {}\n", &[(5, e)], "dy5");
    // (a generic impl for an object of a generic trait, its parameter from the object's arguments, and a method's
    // turbofish)
    errors_at("trait ObjectTrait<T> {}\ntrait MyTrait<T> { fn use_self<K>(&self) -> &(); }\nimpl<T> MyTrait<T> for dyn ObjectTrait<T> { fn use_self<K>(&self) -> &() { panic!() } }\nfn use_it<'a>(val: &'a dyn ObjectTrait<u8>) -> &'a () {\n    val.use_self::<u16>()\n}\nfn main() {}\n", &[(5, e)], "dy6");
    // (an `impl Trait` result whose type is such a method's: `&'a ()` for `impl OtherTrait<'a> + 'a`)
    errors_at("trait OtherTrait<'a> {}\nimpl<'a> OtherTrait<'a> for &'a () {}\ntrait ObjectTrait {}\nimpl dyn ObjectTrait { fn use_self(&self) -> &() { panic!() } }\nfn use_it<'a>(val: &'a dyn ObjectTrait) -> impl OtherTrait<'a> + 'a {\n    val.use_self()\n}\nfn main() {}\n", &[(6, e)], "dy7");
    // (two traits whose defaults of the name the object has: ambiguous, E0034)
    errors_at("trait ObjectTrait {}\ntrait A { fn f(&self) {} }\ntrait B { fn f(&self) {} }\nimpl A for dyn ObjectTrait + '_ {}\nimpl B for dyn ObjectTrait + '_ {}\nfn g(val: &dyn ObjectTrait) {\n    val.f()\n}\nfn main() {}\n", &[(7, "multiple applicable items in scope")], "dy8");
}

#[test]
fn part38_review_methods_of_impls_for_trait_objects() {
    // (#237's review, each checked with rustc 1.97. Accepted: an object whose trait takes a lifetime (`trait Obj<'a>:
    // 'a`, the default its own bound), an impl for `dyn Obj<u8> + '_` (the object's arguments in the lookup), and
    // `Ext::pick(x)` beside the object's own `pick`, which picks Ext's)
    errors_at(r#"trait Obj<'a>: 'a {}
impl<'a> dyn Obj<'a> { fn get(&self) -> u8 { 1 } }
fn f<'a>(x: &'a dyn Obj<'a>) -> u8 { x.get() }
trait O2<T> {}
trait Ext { fn e(&self) -> u8 { 1 } }
impl Ext for dyn O2<u8> + '_ {}
fn g<'a>(x: &'a dyn O2<u8>) -> u8 { x.e() }
trait O3 { fn pick(&self) -> u8 { 1 } }
trait E3 { fn pick(&self) -> u8 { 2 } }
impl E3 for dyn O3 {}
fn h(x: &(dyn O3 + 'static)) -> u8 { E3::pick(x) }
fn main() {}
"#, &[], "rv1");
    // (rejected: a `&self` result borrowed from the receiver, not only its object (3:50); an unsafe method outside
    // `unsafe` (E0133); a `&mut self` method through `&` (E0596); a local Box's borrow returned (E0515))
    errors_at("trait Tr {}\nimpl dyn Tr { fn get(&self) -> &u8 { panic!() } }\nfn leak(x: &(dyn Tr + 'static)) -> &'static u8 { x.get() }\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "rv2");
    errors_at("trait Obj {}\nimpl dyn Obj { unsafe fn dangerous(&self) -> u8 { 1 } }\nfn f(x: &(dyn Obj + 'static)) -> u8 { x.dangerous() }\nfn main() {}\n", &[(3, "E0133")], "rv3");
    errors_at("trait Obj {}\nimpl dyn Obj { fn change(&mut self) {} }\nfn f(x: &(dyn Obj + 'static)) { x.change() }\nfn main() {}\n", &[(3, "E0596")], "rv4");
    errors_at("trait Tr {}\nimpl dyn Tr { fn get<'a>(&'a self) -> &'a u8 { panic!() } }\nstruct S;\nimpl Tr for S {}\nfn g() -> &'static u8 { let b: Box<dyn Tr> = Box::new(S); b.get() }\nfn main() {}\n", &[(5, "E0515")], "rv5");
    // (an explicit deref of the Box (`(*b).get()`), through `impl dyn Tr` and through the vtable: its content
    // borrowed as `b.get()`'s (E0515); of `b: &Box<dyn Tr>` or a field's Box through `&W` a reborrow, not a loan; and
    // `(*x).get()` of `x: &'a (dyn Tr + 'static)` borrowed for `'a`, not `'static` (9:54))
    errors_at(r#"trait Tr {}
impl dyn Tr { fn get<'a>(&'a self) -> &'a u8 { panic!() } }
struct S; impl Tr for S {}
fn f() -> &'static u8 { let b: Box<dyn Tr> = Box::new(S); (*b).get() }
fn g(b: &Box<dyn Tr>) -> &u8 { (*b).get() }
fn h(b: &Box<dyn Tr>) -> &u8 { (**b).get() }
struct W { b: Box<dyn Tr> }
fn k(w: &W) -> &u8 { (*w.b).get() }
fn l<'a>(x: &'a (dyn Tr + 'static)) -> &'static u8 { (*x).get() }
fn main() {}
"#, &[(4, "E0515"), (9, "lifetime may not live long enough")], "rv6");
    errors_at(r#"trait Tr { fn get<'a>(&'a self) -> &'a u8; }
fn f(b: Box<dyn Tr>) -> &'static u8 { (*b).get() }
fn g(b: &Box<dyn Tr>) -> &u8 { (*b).get() }
fn h(b: &Box<dyn Tr>) -> &u8 { (**b).get() }
fn main() {}
"#, &[(2, "E0515")], "rv7");
    // (#237's second review, accepted by rustc 1.97: an object among a user type's arguments takes that type's bound
    // (`impl<'a> W<'a, dyn Obj>` with `T: ?Sized + 'a`), not `'static`; a result type solved from the type expected
    // and, in an `impl Trait` body's inference, from the object's arguments)
    errors_at(r#"struct W<'a, T: ?Sized + 'a>(&'a T);
trait Obj {}
impl<'a> W<'a, dyn Obj> { fn get(&self) -> u8 { 1 } }
fn f<'a>(w: W<'a, dyn Obj + 'a>) -> u8 { w.get() }
trait Tr {}
impl dyn Tr { fn make<T: Default>(&self) -> T { T::default() } }
fn g(x: &(dyn Tr + 'static)) -> u8 { x.make() }
trait O<T> {}
trait Get<T> { fn get(&self) -> T; }
impl<T: Default> Get<T> for dyn O<T> + '_ { fn get(&self) -> T { T::default() } }
fn h(x: &dyn O<u8>) -> impl std::fmt::Display { x.get() }
fn main() {}
"#, &[], "rv8");
    // (the third review's, accepted by rustc 1.97: a user type named as a std one (`RwLock<'a, T: ?Sized + 'a>`) gives
    // its object its bound, not `'static`; a method's turbofish in an `impl Trait` body's inference)
    errors_at(r#"struct RwLock<'a, T: ?Sized + 'a>(&'a T);
trait Obj {}
impl<'a> RwLock<'a, dyn Obj> { fn get(&self) -> u8 { 1 } }
fn f<'a>(w: RwLock<'a, dyn Obj + 'a>) -> u8 { w.get() }
impl dyn Obj { fn make<T: Default>(&self) -> T { T::default() } }
fn g(x: &(dyn Obj + 'static)) -> impl std::fmt::Display { x.make::<u8>() }
fn main() {}
"#, &[], "rv9");
    // (the fourth review's, checked with rustc 1.97: a default's trait parameters from the impl's trait arguments
    // (`impl Ext<u8> for dyn Obj + '_`, `x.value()` with no annotation); an object that writes `'static` asks for it,
    // as the default does (4:41, E0521 for rustc))
    errors_at(r#"trait Obj {}
trait Ext<T> { fn value(&self) -> Option<T> { None } }
impl Ext<u8> for dyn Obj + '_ {}
fn f(x: &dyn Obj) -> Option<u8> { let v = x.value(); v }
trait Obj2<T> {}
trait Ext2<T> { fn get(&self) -> Vec<T> { Vec::new() } }
impl<T> Ext2<T> for dyn Obj2<T> + '_ {}
fn g(y: &dyn Obj2<u16>) -> usize { let w = y.get(); w.len() }
fn main() {}
"#, &[], "rv10");
    errors_at("trait Obj {}\ntrait Ext { fn e(&self) -> u8 { 1 } }\nimpl Ext for dyn Obj + 'static {}\nfn f<'a>(x: &'a (dyn Obj + 'a)) -> u8 { x.e() }\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "rv11");
}

#[test]
fn part39_dyn_error_is_deferred_lets_closures_as_fn_pointers_trait_results() {
    // (each checked with rustc 1.97. `<dyn Error + 'static>::is` asks for a `'static` object (E0521 for rustc), and
    // accepts one)
    errors_at("use std::error::Error;\nfn err_is<T: Error + 'static>(err: &dyn Error) -> bool {\n    err.is::<T>()\n}\n#[derive(Debug)]\nstruct A;\nimpl std::fmt::Display for A { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, \"A\") } }\nimpl Error for A {}\nfn ok(e: &(dyn Error + 'static)) -> bool { e.is::<A>() }\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "p1");
    // (a `let` assigned later through an overloaded deref: its type is the target's, and the borrow of `b` escapes
    // its block (E0597))
    errors_at(r#"use std::cell::RefCell;
fn main() {
    let m = RefCell::new(0);
    let p;
    {
        let b = m.borrow();
        p = &*b;
    }
    let _ = *p;
}
"#, &[(7, "does not live long enough")], "p2");
    // (a closure held as `fn(_, _) -> _`: its parameters from how the pointer is used, and its value, the second
    // parameter, flows into its result: returned as `fn(&'a u32, &'b u32) -> &'a u32`, `'b: 'a` (3:5))
    errors_at("fn bar<'a, 'b>() -> fn(&'a u32, &'b u32) -> &'a u32 {\n    let g: fn(_, _) -> _ = |_x, y| y;\n    g\n}\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "p3");
    errors_at(r#"fn bar<'a, 'b>() -> fn(&'a u32, &'b u32) -> &'a u32 {
    let g: fn(_, _) -> _ = |x, _y| x;
    g
}
fn baz<'a>() -> fn(&'a u32, &'a u32) -> &'a u32 {
    let g: fn(_, _) -> _ = |_x, y| y;
    g
}
fn quux<'a, 'b: 'a>() -> fn(&'a u32, &'b u32) -> &'a u32 {
    let g: fn(_, _) -> _ = |_x, y| y;
    g
}
fn main() {}
"#, &[], "p4");
    // (a trait method's elided result is the receiver's borrow: through the vtable (a local Box's returned, E0515),
    // and a default through `impl Ext for dyn Tr {}` returned as `&'static` (4:50))
    errors_at("trait Tr { fn get(&self) -> &u8; }\nfn f() -> &'static u8 { let b: Box<dyn Tr> = Box::new(S(1)); b.get() }\nstruct S(u8); impl Tr for S { fn get(&self) -> &u8 { &self.0 } }\nfn main() {}\n", &[(2, "E0515")], "p5");
    errors_at("trait Tr {}\ntrait Ext { fn get(&self) -> &u8 { &0 } }\nimpl Ext for dyn Tr {}\nfn leak(x: &(dyn Tr + 'static)) -> &'static u8 { x.get() }\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "p6");
    errors_at("trait Tr { fn get(&self) -> &u8; }\nfn h(t: &dyn Tr) -> &u8 { t.get() }\nfn k(t: &(dyn Tr + 'static)) -> &'static u8 { t.get() }\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "p7");
}

#[test]
fn part40_static_bound_constructors_called_generic_fns_elided_self_types() {
    // (each checked with rustc 1.97. A tuple struct's or an enum's value built in a generic fn, of a type that bounds
    // its parameter by 'static: the type is well formed only with T: 'static (E0310))
    errors_at("struct St<T: 'static>(Option<T>);\nfn h1<T>(x: T) {\n    let _ = St(Some(x));\n}\nfn main() {}\n", &[(3, "may not live long enough")], "q1");
    errors_at("enum En<T: 'static> { A(T), B }\nfn h3<T>(x: T) {\n    let _ = En::A(x);\n}\nfn main() {}\n", &[(3, "may not live long enough")], "q2");
    errors_at("enum En<T: 'static> { A(T), B }\nfn h4<T>() {\n    let _ = En::<T>::B;\n}\nfn main() {}\n", &[(3, "may not live long enough")], "q3");
    errors_at("struct St<T: 'static>(Option<T>);\nfn g5<T>(x: T) {\n    let _ = St::<T>(Some(x));\n}\nfn main() {}\n", &[(3, "may not live long enough")], "q4");
    // (and where the parameter is 'static: by its bound, by an impl's, by a type of the signature)
    errors_at(r#"use std::marker::PhantomData;
struct St<T: 'static>(Option<T>);
enum En<T: 'static> { A(T), B }
struct Ph<T: 'static>(PhantomData<T>);
impl<T: 'static> St<T> {
    fn new(x: T) -> Self { Self(Some(x)) }
}
fn f2<T: 'static>(x: T) -> En<T> {
    if true { En::A(x) } else { En::<T>::B }
}
fn f3<T>(s: St<T>) -> usize {
    let f = || { let _ = Ph::<T>(PhantomData); };
    f();
    s.0.is_some() as usize
}
fn main() {
    let _ = St::new(1u8);
    let _ = f2(2u8);
    let _ = f3(St(Some(3u8)));
}
"#, &[], "q5");
    // (a generic fn that is called is checked with placeholders too when its body names such a type: an instance
    // does not tell, with `&u8` or `u8` for T)
    errors_at("struct St<T: 'static>(Option<T>);\nfn g4<T>() {\n    let _: Option<St<T>> = None;\n}\nfn main() {\n    g4::<&u8>();\n    g4::<u8>();\n}\n", &[(3, "may not live long enough")], "q6");
    errors_at(r#"use std::cell::OnceCell;
use std::fmt::Display;
use std::marker::PhantomData;
use std::rc::Rc;
type Storage = Rc<OnceCell<Box<dyn Display + 'static>>>;
struct Inner<T: Display + 'static>(PhantomData<T>);
struct Outer<T, U> { input: Option<T>, output: Storage, _p: PhantomData<U> }
fn extend<T: Display>(x: T) -> Box<dyn Display + 'static> {
    let storage = Rc::new(OnceCell::new());
    {
        let _ = Outer::<T, Inner<T>> { input: Some(x), output: storage.clone(), _p: PhantomData };
    }
    Rc::into_inner(storage).unwrap().into_inner().unwrap()
}
fn main() {
    let data = String::from("abc");
    let _ = extend::<&String>(&data);
}
"#, &[(11, "may not live long enough")], "q7");
    // (OnceCell is not Sync)
    errors_at("fn require_sync<T: Sync>() {}\nfn main() {\n    require_sync::<std::cell::OnceCell<()>>();\n}\n", &[(3, "Sync")], "q8");
    // (a receiver that writes the impl's self type with an elided lifetime: one of the method's own, not the impl's
    // (E0308))
    errors_at("struct Pair<T, V>(T, V);\nimpl Pair<&str, isize> {\n    fn say(self: &Pair<&str, isize>) {}\n}\nfn main() {}\n", &[(3, "mismatched `self` parameter type")], "q9");
    errors_at("struct Foo<'a>(&'a ());\nimpl<'a> Foo<'a> {\n    fn f(self: Foo<'_>) {}\n}\nfn main() {}\n", &[(3, "mismatched `self` parameter type")], "q10");
    errors_at("struct Foo<'a>(&'a ());\nimpl<'a> Foo<'a> {\n    fn f(self: Foo) {}\n}\nfn main() {}\n", &[(3, "mismatched `self` parameter type")], "q11");
    errors_at("use std::rc::Rc;\nstruct W<T>(T);\ntrait Tr { fn f(self: Rc<Self>); }\nimpl Tr for W<&u8> {\n    fn f(self: Rc<W<&u8>>) {}\n}\nfn main() {}\n", &[(5, "mismatched `self` parameter type")], "q12");
    errors_at(r#"struct Pair<T, V>(T, V);
impl<'a> Pair<&'a str, isize> {
    fn say(self: &Pair<&'a str, isize>) {}
}
struct W<T>(T);
impl W<fn(&u8)> {
    fn f(self: &W<fn(&u8)>) {}
}
impl W<Box<dyn Fn(&u8)>> {
    fn g(self: &W<Box<dyn Fn(&u8)>>) {}
}
struct Foo<'a>(&'a ());
impl<'a> Foo<'a> {
    fn f(self: &Self) {}
    fn g(self: Box<Self>) {}
    fn h(&self) -> Foo<'_> { Foo(&()) }
}
impl W<&'static u8> {
    fn k(self: &W<&'static u8>) {}
}
fn main() {}
"#, &[], "q13");
    // (the review's: an impl lifetime that the self type does not have (`impl<'a> S`) is not the receiver's; a
    // constructor in a returned position is checked too; `St<Option<T>>` in the signature implies T: 'static in a
    // closure; a closure of a fn whose T is 'static builds St and En of it)
    errors_at("struct S;\nimpl<'a> S {\n    fn f(self: S, _: &'a u8) {}\n}\nfn main() { S.f(&1); }\n", &[], "q14");
    errors_at("struct S<T: 'static>(T);\nfn bad<T>(x: T) -> impl Sized {\n    return S(x);\n}\nfn main() {}\n", &[(3, "may not live long enough")], "q15");
    errors_at(r#"struct St<U: 'static>(U);
fn needs_static<T: 'static>() {}
fn f<T>(_: St<Option<T>>) {
    let c = || needs_static::<T>();
    c();
}
fn main() { f::<u8>(St(None)); }
"#, &[], "q16");
    errors_at(r#"struct St<T: 'static>(T);
enum En<T: 'static> { A(T), B }
fn c<T: 'static + Copy>(x: T) -> usize {
    let f = move || {
        let _ = St(x);
        En::A(x)
    };
    let _ = f();
    1
}
fn main() { let _ = c(3u8); let _ = En::<u8>::B; }
"#, &[], "q17");
}

#[test]
fn part41_drop_impls_specialized_or_requiring_more_ref_bindings_of_owned_places() {
    // (each checked with rustc 1.97. A Drop impl's self type writes the impl's own parameters, each once (E0366))
    errors_at("struct P<T>(*const T);\nimpl Drop for P<i8> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "cannot be specialized (E0366)")], "r1");
    errors_at("struct N<'n>(&'n i8);\nimpl Drop for N<'static> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "cannot be specialized (E0366)")], "r2");
    errors_at("struct V<A, B>(*const A, *const B);\nimpl<One> Drop for V<One, One> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "cannot be specialized (E0366)")], "r3");
    errors_at("struct W<'a, 'b>(&'a i8, &'b u8);\nimpl<'l> Drop for W<'l, 'l> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "cannot be specialized (E0366)")], "r4");
    errors_at("struct X<const C: usize>;\nimpl Drop for X<3> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "cannot be specialized (E0366)")], "r5");
    // (and requires of them only what the definition does, or its fields imply (E0367))
    errors_at("struct K<'a, 'b>(&'a i8, &'b u8);\nimpl<'a, 'b: 'a> Drop for K<'a, 'b> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "requires `'b: 'a`")], "r6");
    errors_at("struct L<'a, 'b>(&'a i8, &'b u8);\nimpl<'a, 'b> Drop for L<'a, 'b>\nwhere\n    'b: 'a,\n{\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "requires `'b: 'a`")], "r7");
    errors_at("trait Bound {}\nstruct Q<T>(*const T);\nimpl<T: Bound> Drop for Q<T> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(3, "requires `T: Bound` but the struct")], "r8");
    errors_at("struct Wrapper<'a, T>(&'a T)\nwhere\n    T: 'a;\nimpl<'a, T> Drop for Wrapper<'a, T>\nwhere\n    T: 'static,\n{\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(6, "requires `T: 'static`")], "r9");
    errors_at("struct G<T: ?Sized>(*const T);\nimpl<T> Drop for G<T> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(2, "requires `T: Sized`")], "r10");
    errors_at("trait Tr { type Assoc; }\nstruct Foo<T: Tr, U: ?Sized>(T, U);\nimpl<T: Tr<Assoc = U>, U: ?Sized> Drop for Foo<T, U> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(3, "requires `<T as Tr>::Assoc == U`")], "r11");
    errors_at("trait Bound {}\nenum E<T> { A(T) }\nimpl<T: Bound> Drop for E<T> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(3, "but the enum it is implemented for")], "r12");
    errors_at("trait Bound {}\nunion U<T: Copy> { f: T }\nimpl<T: Copy + Bound> Drop for U<T> {\n    fn drop(&mut self) {}\n}\nfn main() {}\n", &[(3, "but the union it is implemented for")], "r13");
    // (what the definition gives: its bounds, supertraits, the outlives its fields imply, transitively)
    errors_at(r#"use std::fmt::{Debug, Display};
struct A<T>(T);
impl<T> Drop for A<T> { fn drop(&mut self) {} }
struct B<'a, T: ?Sized + 'a>(&'a T);
impl<'a, T: ?Sized> Drop for B<'a, T> { fn drop(&mut self) {} }
struct D<T: Ord>(T);
impl<T: Ord + PartialOrd + PartialEq> Drop for D<T> { fn drop(&mut self) {} }
struct E<T> where T: Clone + Debug { t: T }
impl<T: Clone + Debug> Drop for E<T> where T: Debug { fn drop(&mut self) {} }
struct G<'a, 'b: 'a, T: 'b>(&'a &'b T);
impl<'x, 'y: 'x, U: 'y> Drop for G<'x, 'y, U> { fn drop(&mut self) {} }
struct H<'a>(&'a u8);
impl Drop for H<'_> { fn drop(&mut self) {} }
trait Tr: Debug {}
struct J<T: Tr>(T);
impl<T: Tr + Debug> Drop for J<T> { fn drop(&mut self) {} }
struct K<'a, T>(&'a T);
impl<'a, T: 'a> Drop for K<'a, T> { fn drop(&mut self) {} }
struct L<'a, T>(&'a T);
impl<'a, T> Drop for L<'a, T> where 'static: 'a { fn drop(&mut self) {} }
struct R<T>(*const T);
impl<'r, T: 'r> Drop for R<T> { fn drop(&mut self) {} }
struct M<'a, 'b: 'a, 'c: 'b>(&'a u8, &'b u8, &'c u8);
impl<'a, 'b, 'c> Drop for M<'a, 'b, 'c> where 'c: 'a { fn drop(&mut self) {} }
struct S<T: Display>(T);
impl<T: Display> Drop for S<T> { fn drop(&mut self) {} }
fn main() {}
"#, &[], "r14");
    // (a `ref` binding of a place the function owns borrows it: a closure's parameter bound `ref` (a loan of its
    // parameter) returned through an impl's lifetime is E0515)
    errors_at(r#"pub struct History<'a> { pub s: &'a str }
fn make_entry<'x, 'a>(_h: &'x History<'a>, _s: &'a String) -> Option<&'x str> { None }
impl<'a> History<'a> {
    fn me(&self, _s: &'a String) -> Option<&str> { None }
    pub fn page(&self) -> usize {
        let f = |ref line: String| make_entry(self, line);
        f(String::new()).is_some() as usize
    }
    pub fn page2(&self) -> usize {
        let g = |ref line: String| self.me(line);
        g(String::new()).is_some() as usize
    }
}
fn main() {}
"#, &[(6, "cannot return value referencing function parameter (E0515)"), (10, "cannot return value referencing function parameter (E0515)")], "r15");
    errors_at("fn mk(s: &String) -> &str { s.as_str() }\nfn f() -> usize {\n    let g = |ref s: String| mk(s);\n    g(String::new()).len()\n}\nfn main() {}\n", &[(3, "referencing function parameter (E0515)")], "r16");
    // (and is fine where the borrow does not escape)
    errors_at(r#"pub struct History<'a> { pub s: &'a str }
impl<'a> History<'a> {
    fn me(&self, _s: &String) -> usize { self.s.len() }
    pub fn page(&self) -> usize {
        let f = |ref line: String| self.me(line) + line.len();
        let (ref a, b) = (String::from("x"), 1);
        f(String::new()) + a.len() + b
    }
}
fn main() {
    let h = History { s: "abc" };
    let v: Vec<usize> = vec![String::from("ab")].into_iter().map(|ref s| s.len()).collect();
    let _ = (h.page(), v);
}
"#, &[], "r17");
    // (a `ref` binding through a reference borrows what it points to, not the place matched: `|&ref ints| ints`,
    // `match self { Imp::Owned(ref x) => x }` of `self: &Imp`)
    errors_at(r#"fn with<'a, F>(_: F) where F: FnOnce(&'a Vec<isize>) -> &'a Vec<isize> {}
enum Imp<'a> { Borrowed(&'a [u8]), Owned(Box<[u8]>) }
impl<'a> Imp<'a> {
    fn as_slice(&self) -> &[u8] {
        match self {
            Imp::Owned(ref x) => x,
            Imp::Borrowed(x) => x,
        }
    }
}
fn keep<'a>(x: &'a String) -> &'a str {
    let ref r = *x;
    r.as_str()
}
fn opt<'a>(o: &'a Option<String>) -> Option<&'a str> {
    match *o {
        Some(ref s) => Some(s.as_str()),
        None => None,
    }
}
fn main() {
    with(|&ref ints| ints);
    let _ = (Imp::Borrowed(&[1]).as_slice().len(), keep(&String::new()), opt(&None));
}
"#, &[], "r18");
    // (the review's: a definition's bound written twice gives its equation (`T: Iterator` and `where T: Iterator<Item =
    // u8>`), and a bound that makes a `?Sized` parameter Sized (Clone, Copy, a trait of the program's `: Sized`))
    errors_at(r#"struct S<T: Iterator>(T) where T: Iterator<Item = u8>;
impl<T: Iterator<Item = u8>> Drop for S<T> { fn drop(&mut self) {} }
struct C<T: ?Sized + Clone>(Box<T>);
impl<T: Clone> Drop for C<T> { fn drop(&mut self) {} }
struct P<T: ?Sized + Copy>(Box<T>);
impl<T: Copy> Drop for P<T> { fn drop(&mut self) {} }
trait Tr: Sized {}
struct Q<T: ?Sized + Tr>(Box<T>);
impl<T: Tr> Drop for Q<T> { fn drop(&mut self) {} }
fn main() {}
"#, &[], "r19");
    // (a trait of the program's makes the parameter Sized only through its header (`: Sized`, `where Self: Sized`,
    // a supertrait that is Clone): an empty one does not, E0367)
    errors_at("trait Tr {}\nstruct S<T: ?Sized + Tr>(Box<T>);\nimpl<T: Tr> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(3, "requires `T: Sized`")], "r20");
    errors_at(r#"trait B: Clone {}
trait Tr: B {}
struct S<T: ?Sized + Tr>(Box<T>);
impl<T: Tr> Drop for S<T> { fn drop(&mut self) {} }
trait W where Self: Sized {}
struct V<T: ?Sized + W>(Box<T>);
impl<T: W> Drop for V<T> { fn drop(&mut self) {} }
fn main() {}
"#, &[], "r21");
}

#[test]
fn part42_drop_impl_trait_headers_equation_values_and_dyn_argument_lifetimes() {
    // (each checked with rustc 1.97. A trait makes a `?Sized` parameter Sized only through its supertraits or a
    // `Self: Sized` (Clone, Copy, Default, Sized), read from its parsed header: not a bound of its own parameters, nor
    // one on another type, nor a word in a comment)
    errors_at("trait Tr<U: ?Sized> {}\nstruct S<T: ?Sized + Tr<u8>>(Box<T>);\nimpl<T: Tr<u8>> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(3, "requires `T: Sized`")], "s1");
    errors_at("trait Tr<U: Clone> {}\nstruct S<T: ?Sized + Tr<u8>>(Box<T>);\nimpl<T: Tr<u8>> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(3, "requires `T: Sized`")], "s2");
    errors_at("trait Tr where u8: Clone {}\nstruct S<T: ?Sized + Tr>(Box<T>);\nimpl<T: Tr> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(3, "requires `T: Sized`")], "s3");
    errors_at("trait Tr: /* Default */ std::fmt::Debug {}\nstruct S<T: ?Sized + Tr>(Box<T>);\nimpl<T: Tr> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(3, "requires `T: Sized`")], "s7");
    errors_at(r#"trait A: Sized {}
struct SA<T: ?Sized + A>(Box<T>);
impl<T: A> Drop for SA<T> { fn drop(&mut self) {} }
trait B0: Clone {}
trait B: B0 {}
struct SB<T: ?Sized + B>(Box<T>);
impl<T: B> Drop for SB<T> { fn drop(&mut self) {} }
trait C where Self: Sized {}
struct SC<T: ?Sized + C>(Box<T>);
impl<T: C> Drop for SC<T> { fn drop(&mut self) {} }
trait D: std::default::Default {}
struct SD<T: ?Sized + D>(Box<T>);
impl<T: D> Drop for SD<T> { fn drop(&mut self) {} }
fn main() {}
"#, &[], "s4-s8");
    // (an equation of the impl's bounds has the definition's value, its parameters renamed)
    errors_at("struct S<T: Iterator<Item = u8>>(T);\nimpl<T: Iterator<Item = u16>> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(2, "requires `<T as Iterator>::Item == u16`")], "e1");
    errors_at("struct S<T: Iterator<Item = U>, U>(T, U);\nimpl<A: Iterator<Item = u8>, B> Drop for S<A, B> { fn drop(&mut self) {} }\nfn main() {}\n", &[(2, "requires `<A as Iterator>::Item == u8`")], "e4");
    errors_at(r#"struct S2<T: Iterator<Item = u8>>(T);
impl<T: Iterator<Item = u8>> Drop for S2<T> { fn drop(&mut self) {} }
struct S3<T: Iterator<Item = U>, U>(T, U);
impl<A: Iterator<Item = B>, B> Drop for S3<A, B> { fn drop(&mut self) {} }
struct S5<'a, T: Iterator<Item = &'a u8>>(T, &'a u8);
impl<'x, A: Iterator<Item = &'x u8>> Drop for S5<'x, A> { fn drop(&mut self) {} }
struct S6<T: Iterator>(T) where T: Iterator<Item = u8>;
impl<T: Iterator<Item = u8>> Drop for S6<T> { fn drop(&mut self) {} }
trait Trait { type Assoc; }
struct Foo<T: Trait>(T);
impl<T: Trait<Assoc = U>, U: ?Sized> Drop for Foo<T> { fn drop(&mut self) {} }
struct S8<T: Iterator<Item = (u8, Vec<String>)>>(T);
impl<T: Iterator<Item = (u8, Vec<String>)>> Drop for S8<T> { fn drop(&mut self) {} }
fn main() {}
"#, &[], "e2-e8");
    // (the review's: values the same type spelled apart (a path's prefix, an alias of the program's) are not
    // reported; ones surely apart are, std's and the program's types among them)
    errors_at(r#"type B = u8;
struct S1<T: Iterator<Item = String>>(T);
impl<T: Iterator<Item = std::string::String>> Drop for S1<T> { fn drop(&mut self) {} }
struct S2<T: Iterator<Item = u8>>(T);
impl<T: Iterator<Item = B>> Drop for S2<T> { fn drop(&mut self) {} }
struct S4<T: Iterator<Item = Option<u8>>>(T);
impl<T: Iterator<Item = core::option::Option<u8>>> Drop for S4<T> { fn drop(&mut self) {} }
fn main() {}
"#, &[], "q1-q4");
    errors_at("struct S<T: Iterator<Item = Vec<u8>>>(T);\nimpl<T: Iterator<Item = std::vec::Vec<u16>>> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(2, "requires `<T as Iterator>::Item == std::vec::Vec<u16>`")], "v1");
    errors_at("struct Foo;\nstruct S<T: Iterator<Item = Foo>>(T);\nimpl<T: Iterator<Item = u8>> Drop for S<T> { fn drop(&mut self) {} }\nfn main() {}\n", &[(3, "requires `<T as Iterator>::Item == u8`")], "v3");
    // (a trait object's arguments are invariant: a `'static` of the value's there makes `let _`'s annotation's
    // lifetime 'static (variance/variance-associated-types2.rs))
    errors_at("trait Foo { type Bar; }\nfn make() -> Box<dyn Foo<Bar = &'static u32>> { panic!() }\nfn take<'a>(_: &'a u32) {\n    let _: Box<dyn Foo<Bar = &'a u32>> = make();\n}\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "d1");
    errors_at("trait Foo<T> {}\nfn take<'a>(x: &'a dyn Foo<&'static u32>) {\n    let _: &dyn Foo<&'a u32> = x;\n}\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "d2");
    errors_at("fn take<'a>(x: Box<dyn Fn(&'static u32)>, _: &'a u32) {\n    let _: Box<dyn Fn(&'a u32)> = x;\n}\nfn main() {}\n", &[(2, "lifetime may not live long enough")], "d3");
    // (and are fine where the lifetimes agree, are elided (inferred), or are the object's own)
    errors_at(r#"trait Foo { type Bar; }
trait Gen<T> {}
fn make() -> Box<dyn Foo<Bar = &'static u32>> { panic!() }
fn take<'a>(_: &'a u32, x: Box<dyn Gen<&'static u32> + 'static>, y: Box<dyn Gen<&'static u32>>) {
    let _: Box<dyn Foo<Bar = &'static u32>> = make();
    let _: Box<dyn Foo<Bar = &u32>> = make();
    let _: Box<dyn Gen<&'static u32> + 'a> = x;
    let _: Box<dyn Gen<&u32>> = y;
}
fn take2<'a: 'static>(x: Box<dyn Gen<&'static u32>>, _: &'a u32) {
    let _: Box<dyn Gen<&'a u32>> = x;
}
fn main() {}
"#, &[], "d4");
}

#[test]
fn part43_trait_obligations_of_calls_relate_the_impls_they_select() {
    // (each checked with rustc 1.97. A bound of the callee that selects one of the program's impls: the impl's head is
    // the goal's type. A lifetime the bound binds (`for<'a>`) is a placeholder of the call, which no region of the
    // impl's may be but its own)
    errors_at("trait Foo<X> {}\nfn want_hrtb<T>() where T: for<'a> Foo<&'a isize> {}\nstruct StaticInt;\nimpl Foo<&'static isize> for StaticInt {}\nfn give_static() {\n    want_hrtb::<StaticInt>()\n}\nfn main() {}\n", &[(6, "implementation of `Foo` is not general enough")], "static");
    errors_at("trait Foo<X> {}\nfn want_hrtb<T>() where T: for<'a> Foo<&'a isize> {}\nimpl<'a> Foo<&'a isize> for &'a u32 {}\nfn give_some<'a>() {\n    want_hrtb::<&'a u32>()\n}\nfn main() {}\n", &[(5, "implementation of `Foo` is not general enough")], "some");
    errors_at("trait Foo<X> {}\nfn want_foo2<T: for<'a, 'b> Foo<(&'a isize, &'b isize)>>() {}\nstruct SomeStruct;\nimpl<'a> Foo<(&'a isize, &'a isize)> for SomeStruct {}\nfn b() { want_foo2::<SomeStruct>(); }\nfn main() {}\n", &[(5, "implementation of `Foo` is not general enough")], "conflate");
    errors_at("trait Bar<'x> {}\nimpl Bar<'static> for u16 {}\nfn want_bar_hr<T: for<'q> Bar<'q>>() {}\nfn f() { want_bar_hr::<u16>(); }\nfn main() {}\n", &[(4, "implementation of `Bar` is not general enough")], "lifetime arg");
    // (the impl's where clauses of such traits are obligations in turn, with its header's `'de: 'a`)
    errors_at(r#"trait Deserialize<'de> {}
trait DeserializeOwned: for<'de> Deserialize<'de> {}
impl<T> DeserializeOwned for T where T: for<'de> Deserialize<'de> {}
impl<'de: 'a, 'a> Deserialize<'de> for &'a str {}
fn main() {
    fn assert_deserialize_owned<T: DeserializeOwned>() {}
    assert_deserialize_owned::<&'static str>();
}
"#, &[(7, "implementation of `Deserialize` is not general enough")], "where clause");
    // (not only under a binder: an impl for `'static` makes the callee's lifetime 'static)
    errors_at("trait Foo<X> {}\nstruct St;\nimpl Foo<&'static isize> for St {}\nfn want_a<'a, T: Foo<&'a isize>>(_: &'a isize) {}\nfn f() { let x = 5; want_a::<St>(&x); }\nfn main() {}\n", &[(5, "does not live long enough")], "static arg");
    errors_at("trait Bar<'x> {}\nimpl Bar<'static> for u16 {}\nfn want_bar<'q, T: Bar<'q>>(_: &'q u8) {}\nfn f() { let x = 5u8; want_bar::<u16>(&x); }\nfn main() {}\n", &[(4, "does not live long enough")], "static lifetime arg");
    // (and impls that hold for every lifetime, or for the ones given, are fine)
    errors_at(r#"trait Foo<X> { fn foo(&self, _x: X) { } }
fn want_hrtb<T>() where T : for<'a> Foo<&'a isize> {}
fn want_foo1<T>() where T : for<'z> Foo<(&'z isize, &'z isize)> {}
fn want_a<'a, T: Foo<&'a isize>>(_: &'a isize) {}
struct AnyInt;
impl<'a> Foo<&'a isize> for AnyInt { }
struct SomeStruct;
impl<'a> Foo<(&'a isize, &'a isize)> for SomeStruct {}
struct Pair;
impl<'a, 'b> Foo<(&'a isize, &'b isize)> for Pair {}
struct St;
impl Foo<&'static isize> for St {}
impl<'a> Foo<&'a isize> for &'a u32 { }
trait Bar<'x> {}
impl<'x> Bar<'x> for u8 {}
impl Bar<'static> for u16 {}
fn want_bar<'q, T: Bar<'q>>(_: &'q u8) {}
fn want_bar_hr<T: for<'q> Bar<'q>>() {}
fn caller<'c>(r: &'c isize, q: &'c u8) {
    want_hrtb::<AnyInt>();
    want_foo1::<SomeStruct>();
    want_foo1::<Pair>();
    want_a::<AnyInt>(r);
    want_a::<&u32>(r);
    want_bar::<u8>(q);
    want_bar_hr::<u8>();
    static S: isize = 1;
    want_a::<St>(&S);
    want_bar::<u16>(&7);
}
fn main() { caller(&1, &2); }
"#, &[], "ok");
}

#[test]
fn part44_placeholders_universes_and_outlives_and_fn_pointer_binders() {
    // (each checked with rustc 1.97. A trait obligation's placeholder is none of the regions of the outer universe:
    // the reference's region of `&u32`, which inference makes, is not the impl's `'a` for every `'a`)
    errors_at("trait Foo<X> {}\nfn want_hrtb<T>() where T: for<'a> Foo<&'a isize> {}\nimpl<'a> Foo<&'a isize> for &'a u32 {}\nfn give() { want_hrtb::<&u32>(); }\nfn main() {}\n", &[(4, "implementation of `Foo` is not general enough")], "universe");
    // (and outlives only itself)
    errors_at(r#"fn main() {
    test::<FooS>(&mut 42);
}
trait Foo<'a> {}
struct FooS<'a> {
    data: &'a mut u32,
}
impl<'a, 'b: 'a> Foo<'b> for FooS<'a> {}
fn test<'a, F>(_data: &'a mut u32) where F: for<'b> Foo<'b> {}
"#, &[(2, "implementation of `Foo` is not general enough")], "outlives");
    // (a region a goal's fn pointer type binds is none of the impl's that its head does not bind there, both ways)
    errors_at("trait X {}\nimpl<'a> X for fn(&'a ()) {}\nfn indirect<T: X>() {}\nfn f() { indirect::<fn(&())>(); }\nfn main() {}\n", &[(4, "implementation of `X` is not general enough")], "fn binds");
    errors_at("trait Foo {}\nimpl<A> Foo for fn(A) {}\nfn assert_foo<T: Foo>() {}\nfn main() { assert_foo::<fn(&i32)>(); }\n", &[(4, "implementation of `Foo` is not general enough")], "fn(A)");
    errors_at("trait X {}\nimpl X for fn(&()) {}\nfn indirect<T: X>() {}\nfn f<'a>() { indirect::<fn(&'a ())>(); }\nfn main() {}\n", &[(4, "implementation of `X` is not general enough")], "head binds");
    errors_at("trait Trait<T> {}\nfn foo<T>() where T: Trait<for<'b> fn(fn(&'b u32))> {}\nimpl<'a> Trait<fn(fn(&'a u32))> for () {}\nfn main() { foo::<()>(); }\n", &[(4, "implementation of `Trait` is not general enough")], "bound's fn");
    errors_at("trait Foo {}\nimpl<A> Foo for Vec<fn(A)> {}\nimpl<'a> Foo for &'a u8 {}\nfn f<T: Foo>() {}\nfn main() { f::<Vec<fn(&u8)>>(); }\n", &[(5, "implementation of `Foo` is not general enough")], "Vec<fn(A)>");
    // (a type parameter of the impl that stands for the whole fn pointer type has its binder in it: fine)
    errors_at("trait Foo {}\nimpl<T> Foo for Box<T> {}\nimpl<T> Foo for Vec<T> {}\nimpl<T> Foo for (T, u8) {}\nimpl<'a, T> Foo for &'a [T] {}\nimpl<'a> Foo for &'a u8 {}\nfn f<T: Foo>() {}\nfn main() {\n    f::<Box<fn(&u8)>>();\n    f::<Vec<fn(&u8)>>();\n    f::<(fn(&u8), u8)>();\n    f::<&[fn(&u8)]>();\n}\n", &[], "T around fn");
    // (and impls general enough for them are fine; a region inference makes is either)
    errors_at(r#"trait X {}
impl X for fn(&()) {}
fn indirect<T: X>() {}
trait Y {}
impl<'a> Y for fn(&'a ()) {}
fn ind_y<T: Y>() {}
trait Foo {}
impl<A> Foo for fn(A) {}
fn assert_foo<T: Foo>() {}
trait Bar<'b> {}
struct FooS<'a>(&'a u8);
impl<'a, 'b> Bar<'b> for FooS<'a> {}
fn want_bar<F: for<'b> Bar<'b>>() {}
trait Baz<'x> {}
struct G<'y>(&'y u8);
impl<'a, 'b: 'a> Baz<'a> for G<'b> {}
fn want_baz<F: for<'x> Baz<'x>>() {}
trait Q<T> {}
impl<'a> Q<&'a u8> for u8 {}
fn want_q<T: for<'z> Q<&'z u8>>(_: T) {}
fn f<'a>(h: fn(&())) {
    indirect::<fn(&())>();
    indirect::<for<'b> fn(&'b ())>();
    ind_y::<fn(&'a ())>();
    ind_y::<fn(&'static ())>();
    assert_foo::<fn(i32)>();
    assert_foo::<fn(&'static i32)>();
    assert_foo::<fn(&'a i32)>();
    want_bar::<FooS>();
    want_baz::<G>();
    want_q(5u8);
    let _ = h;
}
fn main() { f(|_| {}); }
"#, &[], "ok");
}

#[test]
fn part45_higher_ranked_subtyping_of_fn_pointer_types() {
    // (each checked with rustc 1.97. A region the place's fn pointer type binds is a placeholder of the flow: no
    // region the value's type names there but where 'static may outlive it)
    errors_at("fn foo<'a>() -> fn(&'a u32) {\n    panic!()\n}\nfn main() {\n    let _: for<'b> fn(&'b u32) = foo();\n}\n", &[(5, "one type is more general than the other (E0308)")], "callee's");
    errors_at("fn mk<'a>() -> fn(&'a u8) -> &'static u8 { |_| &1 }\nfn main() { let _f: for<'b> fn(&'b u8) -> &'static u8 = mk(); }\n", &[(2, "one type is more general than the other (E0308)")], "param");
    errors_at("fn h<'a>(f: fn(&'a u8)) { let _g: fn(&u8) = f; }\nfn main() {}\n", &[(1, "one type is more general than the other (E0308)")], "universal");
    errors_at("fn h(f: fn(&'static u8)) { let _g: for<'b> fn(&'b u8) = f; }\nfn main() {}\n", &[(1, "one type is more general than the other (E0308)")], "static");
    // (behind a `ref mut` binding both ways)
    errors_at(r#"struct Foo<T>(T);
fn foo() {
    let mut x: Foo<for<'a> fn(&'a str)> = Foo(|_| ());
    let Foo(ref mut y): Foo<fn(&'static str)> = x;
    let _ = y;
}
fn main() { foo(); }
"#, &[(4, "one type is more general than the other (E0308)")], "ref mut");
    // (and a more general value where a less general type is written, or a region inference makes, is fine)
    errors_at(r#"fn id(x: &u8) -> &u8 { x }
fn mk3() -> fn(&u8) -> &'static u8 { |_| &1 }
fn mk2<'a>() -> fn() -> &'a u8 { || &1 }
struct S { f: fn(&u8) }
fn take(_: fn(&u8)) {}
fn h<'a>(f: fn(&'a u8), g: for<'b> fn(&'b u8)) -> fn(&'a u8) {
    let _x: fn(&'a u8) = f;
    let _y: fn(&'static u8) = g;
    let _z: fn(&'a u8) = g;
    let _w: for<'c> fn(&'c u8) = g;
    let _i: for<'c> fn(&'c u8) -> &'c u8 = id;
    let _m: for<'c> fn(&'c u8) -> &'static u8 = mk3();
    let _n: fn() -> &'static u8 = mk2();
    let _c: for<'c> fn(&'c u8) = |_x| {};
    let s = S { f: g };
    take(s.f);
    let v: Vec<fn(&u8)> = vec![g, |_| {}];
    let _ = v;
    f
}
fn main() { h(|_| {}, |_| {}); }
"#, &[], "ok");
}

#[test]
fn part46_higher_ranked_bounds_of_generic_bodies_and_the_impls_type_outlives() {
    // (each checked with rustc 1.97. A higher-ranked bound of a call in a generic body, of a type parameter that has
    // the trait by its bounds and their supertraits for some lifetime only: E0277)
    errors_at(r#"trait Foo<'tcx> {}
trait Bar<'ccx>: for<'tcx> Foo<'tcx> {}
trait Qux: Bar<'static> {}
fn want_foo<F: for<'tcx> Foo<'tcx>>(_: &F) {}
fn want_bar<B>(_: &B) where B: for<'ccx> Bar<'ccx> {}
fn some<'x, F: Foo<'x>>(f: &'x F) { want_foo(f); }
fn qux<B: Qux>(b: &B) { want_foo(b); want_bar(b); }
fn st<F: Foo<'static>>(f: &F) { want_foo(f); }
fn main() {}
"#, &[(6, "the trait bound `for<'tcx> F: Foo<'tcx>` is not satisfied"), (7, "the trait bound `for<'ccx> B: Bar<'ccx>` is not satisfied"), (8, "the trait bound `for<'tcx> F: Foo<'tcx>` is not satisfied")], "env");
    errors_at(r#"trait Two<'a, 'b> {}
fn want<F: for<'a, 'b> Two<'a, 'b>>(_: &F) {}
fn same<F: for<'p> Two<'p, 'p>>(f: &F) { want(f); }
fn main() {}
"#, &[(3, "the trait bound `for<'a, 'b> F: Two<'a, 'b>` is not satisfied")], "two");
    // (a bound as general, a supertrait that is, a callee's own lifetime, a blanket impl: fine)
    errors_at(r#"trait Foo<'tcx> {}
trait Bar<'c>: Foo<'c> {}
trait Baz where Self: for<'a> Foo<'a> {}
trait Two<'a, 'b> {}
fn want_foo<F: for<'tcx> Foo<'tcx>>(_: &F) {}
fn want_two<'c, F: for<'a> Two<'a, 'c>>(_: &'c F) {}
fn a<F: for<'a> Foo<'a>>(f: &F) { want_foo(f); }
fn b<F: for<'z> Bar<'z>>(f: &F) { want_foo(f); }
fn c<F: Baz>(f: &F) { want_foo(f); }
fn d<'x, F: for<'p> Two<'p, 'x>>(f: &'x F) { want_two(f); }
fn e<F: for<'p, 'q> Two<'p, 'q>>(f: &F) { want_two(f); }
trait All<'t> {}
impl<'a, T> All<'a> for T {}
fn want_all<F: for<'t> All<'t>>(_: &F) {}
fn g<'x, F: All<'x>>(f: &'x F) { want_all(f); }
fn main() {}
"#, &[], "env ok");
    // (an impl's `T: 'a` where 'a is a placeholder of the call: T's regions outlive every lifetime, so a borrow of a
    // local does not live long enough)
    errors_at(r#"pub trait Outlives<'this> {}
impl<'this, T> Outlives<'this> for T where T: 'this {}
fn hr<G>(_: G) where for<'a> G: Outlives<'a> {}
fn one<'a, G: Outlives<'a>>(_: G) {}
static S: i32 = 0;
fn main() {
    hr(&S);
    hr(5u8);
    let s = String::new();
    hr(s);
    let local = 1;
    one(&local);
    hr(&local);
}
"#, &[(13, "`local` does not live long enough")], "ty outlives");
    errors_at(r#"pub trait Tr<'a> {}
struct W<T>(T);
impl<'a, T: 'a> Tr<'a> for W<T> {}
fn hr<G>(_: G) where for<'a> G: Tr<'a> {}
fn main() { hr(W(1)); let local = 1; hr(W(&local)); }
"#, &[(5, "`local` does not live long enough")], "ty outlives W");
    // (E0212: an associated type by its parameter's name alone in a signature, of a bound whose binder its trait's
    // arguments name. Not in a body, a qualified path, a bound without one, or one whose supertrait declares it)
    errors_at("trait Foo<T> { type A; }\nfn f<I: for<'x> Foo<&'x isize>>(\n    x: I::A) {}\nfn main() {}\n", &[(3, "(E0212)")], "E0212 fn");
    errors_at("trait Banana<'a> { type Assoc: Default; }\nstruct P<X>(X);\nimpl<X: for<'a> Banana<'a>> P<X> {\n    fn mango(&self) -> X::Assoc { Default::default() }\n}\nfn main() {}\n", &[(4, "(E0212)")], "E0212 impl");
    errors_at("trait Foo<'a> { type A; }\nfn f<I>(x: I::A) where I: for<'a> Foo<'a> {}\nfn main() {}\n", &[(2, "(E0212)")], "E0212 where");
    errors_at(r#"pub trait Foo<T> { type A; }
fn a<I: for<'x> Foo<&'x isize>>(_: <I as Foo<&isize>>::A) {}
fn b<'a, I: for<'x> Foo<&'x isize>>(x: <I as Foo<&'a isize>>::A) { let _y: I::A = x; }
fn c<'a, I: Foo<&'a isize>>(_: I::A) {}
trait Tr<'a, I: Foo<&'a isize>> { fn m(&self, x: I::A); }
trait Base { type B; }
trait Sub<'a>: Base {}
fn d<I: for<'a> Sub<'a>>(_: I::B) {}
fn e<I: Foo<for<'x> fn(&'x u8)>>(_: I::A) {}
trait Plain { type C; }
fn g<I: for<'a> Plain>(_: I::C) {}
trait Fun { type F<'a>; }
impl<T> Fun for T { type F<'a> = Self; }
fn h<'a, T: for<'b> Fun<F<'b> = T>>(t: T) -> T::F<'a> { t }
fn main() {}
"#, &[], "E0212 ok");
}

#[test]
fn part47_binders_of_bounds_nested_impl_types_and_quantification() {
    // (each checked with rustc 1.97. An `impl` type in the arguments of an `impl` / `dyn` type's higher-ranked bound
    // that names the binder's lifetime: E0657, or in an argument's `impl` type "can only mention lifetimes from an fn
    // or impl")
    errors_at("trait Foo<'a> { type Assoc; }\nimpl Foo<'_> for () { type Assoc = (); }\nfn a() -> impl for<'a> Foo<'a, Assoc = impl Sized + 'a> {}\nfn main() {}\n", &[(3, "cannot capture higher-ranked lifetime from outer `impl Trait` (E0657)")], "ret");
    errors_at("trait Foo<'a> { type Assoc; }\nfn a(_: impl for<'a> Foo<'a, Assoc = impl Copy + 'a>) {}\nfn main() {}\n", &[(2, "can only mention lifetimes from an fn or impl")], "arg");
    errors_at("trait Id<T> {}\ntrait Lt<'a> {}\nimpl<'a> Lt<'a> for () {}\nimpl<T> Id<T> for T {}\nfn f() -> Box<dyn for<'a> Id<impl Lt<'a>>> { Box::new(()) }\nfn main() {}\n", &[(5, "cannot capture higher-ranked lifetime from `dyn` type (E0657)")], "dyn");
    // (a where clause's predicate with a binder takes no bound with another (E0316); the binder goes before `?`)
    errors_at("trait Bar<'a> {}\nfn foo<T>(x: &T) where for<'a> &'a T: for<'b> Bar<'b> {}\nfn main() {}\n", &[(2, "nested quantification of lifetimes (E0316)")], "E0316");
    errors_at("fn f<T: ?for<'a> Sized>() {}\nfn main() {}\n", &[(1, "`for<...>` binder should be placed before trait bound modifiers")], "placement");
    // (a nested `impl` type that names the fn's lifetime or its own binder's, associated type bounds, a predicate's
    // binder with `Fn(..)` sugar or a `dyn` binder inside its bounds: fine)
    errors_at(r#"trait Foo<'a> { type Assoc; }
trait Qux<'a> {}
impl Foo<'_> for () { type Assoc = (); }
impl Qux<'_> for () {}
fn a<'b>() -> impl for<'a> Foo<'a, Assoc = impl Qux<'b>> {}
fn b() -> impl for<'a> Foo<'a, Assoc = impl for<'c> Qux<'c>> {}
fn c(_: impl for<'a> Foo<'a, Assoc: Copy>) {}
fn d(_: &dyn for<'a> Fn(&'a u8) -> &'a u8) {}
fn e(_: impl for<'a> Fn(&'a u8) -> &'a u8) {}
fn f<T>() where for<'a> &'a T: Qux<'a> {}
fn g<T>() where for<'a> T: Fn(&'a u8) + Qux<'a>, T: for<'b> Qux<'b> {}
fn h<T>() where for<'a> &'a T: Into<Box<dyn for<'b> Qux<'b>>> {}
fn i<F>() where for<'b> F: Iterator<Item: for<'c> Qux<'c>> {}
fn main() {}
"#, &[], "ok");
}

#[test]
fn part48_fn_pointer_types_written_through_type_aliases() {
    // (each checked with rustc 1.97. An alias without parameters of a fn pointer type has the region codes of its
    // body: where a signature or a `let`'s annotation writes it, part 45's rules apply as to the type written out)
    errors_at("type F1 = fn(fn(&'static ()));\ntype F2 = for<'a> fn(fn(&'a ()));\nfn issue_134410(a: &mut F1) {\n    let _: &mut F2 = a;\n}\nfn main() {}\n", &[(4, "one type is more general than the other (E0308)")], "let");
    errors_at("use std::cell::Cell;\ntype Ty = for<'r> fn(Cell<(&'r i32, &'r i32)>);\nfn f<'r>(f: fn(Cell<(&'r i32, &i32)>)) -> Ty {\n    f\n}\nfn main() {}\n", &[(4, "one type is more general than the other (E0308)")], "ret");
    errors_at("use std::marker::PhantomData;\ntype Sup = fn(&'static ());\ntype Sub = for<'a> fn(&'a ());\nstruct Thing<S>(PhantomData<S>);\nfn foo(x: &mut Thing<Sub>) -> &mut Thing<Sup> {\n    x\n}\nfn main() {}\n", &[(6, "one type is more general than the other (E0308)")], "invariant");
    errors_at("struct S;\ntype G = for<'cx> fn(&'cx S) -> &'static S;\nfn want_g(_f: G) {}\nfn foo(_x: &S) -> &'static S { panic!() }\nfn baz(_x: &S) -> &S { panic!() }\nfn main() {\n    want_g(foo);\n    want_g(baz);\n}\n", &[(8, "")], "no regions");
    // (the same aliases where what flows is as general: fine)
    errors_at(r#"type Cb = fn(&str) -> &str;
type St = fn(&'static str);
type Gen = for<'a> fn(&'a str);
type Hr = for<'a> fn(&'a u8) -> &'a u8;
struct S { f: Cb, v: Vec<Hr> }
impl S {
    fn new(f: Cb) -> S { S { f, v: vec![] } }
    fn call<'a>(&self, x: &'a str) -> &'a str { (self.f)(x) }
    fn get(&self) -> Cb { self.f }
    fn set(&mut self, f: Cb) { self.f = f; }
}
fn id(x: &str) -> &str { x }
fn idu(x: &u8) -> &u8 { x }
fn gen(_: &str) {}
fn want_st(_f: St) {}
fn conv(f: Gen) -> St { f }
fn main() {
    let mut s = S::new(id);
    let a = String::from("hi");
    let _ = s.call(&a);
    s.set(s.get());
    want_st(gen);
    let g: Gen = gen;
    let _s: St = g;
    let _ = conv(gen);
    let h: Hr = idu;
    s.v.push(h);
}
"#, &[], "ok");
}

#[test]
fn part49_fn_pointer_values_whose_type_inference_gives_in_obligations() {
    // (each checked with rustc 1.97. A type argument inference takes from an argument of a fn pointer type takes
    // that argument's tree: the regions its `let`'s annotation binds or names)
    let src = |call: &str| format!("fn x(_: &()) {{}}\ntrait HR {{}}\nimpl HR for fn(&()) {{}}\nfn hr<T: HR>(_: T) {{}}\ntrait NotHR {{}}\nimpl<'a> NotHR for fn(&'a ()) {{}}\nfn not_hr<T: NotHR>(_: T) {{}}\nfn a<'a>() {{\n    let not_hr_func: fn(&'a ()) = x;\n    let hr_func: fn(&()) = x;\n    let hr_func2: for<'b> fn(&'b ()) = x;\n    let _ = (&not_hr_func, &hr_func, &hr_func2);\n    {call};\n}}\nfn main() {{}}\n");
    errors_at(&src("hr(not_hr_func)"), &[(13, "implementation of `HR` is not general enough")], "hr");
    errors_at(&src("not_hr(hr_func)"), &[(13, "implementation of `NotHR` is not general enough")], "not hr");
    errors_at(&src("not_hr(hr_func2)"), &[(13, "implementation of `NotHR` is not general enough")], "not hr 2");
    // (the impls as general as the values, and a blanket impl: fine)
    errors_at(r#"fn x(_: &()) {}
trait HR {}
impl HR for fn(&()) {}
fn hr<T: HR>(_: T) {}
trait NotHR {}
impl<'a> NotHR for fn(&'a ()) {}
fn not_hr<T: NotHR>(_: T) {}
trait Any2 {}
impl<T> Any2 for T {}
fn any<T: Any2>(_: T) {}
fn a<'a>() {
    let not_hr_func: fn(&'a ()) = x;
    let hr_func: fn(&()) = x;
    hr(hr_func);
    not_hr(not_hr_func);
    any(hr_func);
    any(not_hr_func);
    hr(x as fn(&()));
}
fn main() {}
"#, &[], "ok");
}

#[test]
fn part50_the_identity_of_the_lifetimes_a_fn_pointer_type_binds() {
    // (each checked with rustc 1.97. A lifetime a fn pointer type binds by name is one region wherever it is written in
    // it: a value whose binder joins two of the place's bound regions through invariant positions is not as general)
    errors_at("struct Inv<T>(*mut T);\nfn main() {\n    let x: for<'a, 'b> fn(Inv<&'a &'b ()>, Inv<&'b &'a ()>, Inv<&'a ()>) = |_, _, _| ();\n    let _y: for<'a, 'b> fn(Inv<&'a &'b ()>, Inv<&'b &'a ()>, Inv<&'b ()>) = x;\n}\n", &[(4, "one type is more general than the other (E0308)")], "let");
    errors_at("struct Inv<T>(*mut T);\ntype A = for<'a, 'b> fn(Inv<&'a &'b ()>, Inv<&'b &'a ()>, Inv<&'a ()>);\ntype B = for<'a, 'b> fn(Inv<&'a &'b ()>, Inv<&'b &'a ()>, Inv<&'b ()>);\nfn f(x: A) -> B { x }\nfn main() {}\n", &[(4, "one type is more general than the other (E0308)")], "alias");
    errors_at("struct Inv<T>(*mut T);\nfn f(x: for<'a> fn(Inv<&'a u8>, Inv<&'a u8>)) -> for<'a, 'b> fn(Inv<&'a u8>, Inv<&'b u8>) { x }\nfn main() {}\n", &[(2, "one type is more general than the other (E0308)")], "sig");
    // (one named twice where the other binds two: fine one way, and where the positions are covariant; what a
    // signature implies within its fn pointer types (`&'a fn(&'d ())`: 'd: 'a) holds)
    errors_at(r#"struct Inv<T>(*mut T);
fn g(x: for<'a, 'b> fn(Inv<&'a u8>, Inv<&'b u8>)) -> for<'a> fn(Inv<&'a u8>, Inv<&'a u8>) { x }
fn h(x: for<'a> fn(&'a u8, &'a u8)) -> for<'a, 'b> fn(&'a u8, &'b u8) { x }
fn k<'a, 'd>(x: for<'c> fn(fn(&'c fn(&'c ())))) -> fn(fn(&'a fn(&'d ()))) { x }
fn pick<'a>(x: &'a u8, _y: &'a u8) -> &'a u8 { x }
fn main() {
    let f: for<'a> fn(&'a u8, &'a u8) -> &'a u8 = pick;
    let g2: for<'a, 'b> fn(&'a u8, &'b u8) -> &'a u8 = |x, _| x;
    let h2: for<'a> fn(&'a u8, &'a u8) -> &'a u8 = g2;
    let a = 1;
    let b = 2;
    let _ = (f(&a, &b), h2(&a, &b));
}
"#, &[], "ok");
    // (but a binder that names one lifetime at two levels against one that names two: `'a` must outlive `'d`)
    errors_at("pub fn f<'a, 'd>(x: for<'c> fn(&'c fn(&'c ()))) -> fn(&'a fn(&'d ())) { x }\nfn main() {}\n", &[(1, "lifetime may not live long enough")], "two levels");
}

#[test]
fn part51_qualified_paths_and_closure_parameters_with_fn_pointer_types() {
    // (each checked with rustc 1.97. A path to a trait's item on a type it writes is an obligation of that type, as a
    // call's bound: a fn pointer type that binds its region where the impl's parameter is one type is not general enough)
    errors_at("trait Foo {\n    const ASSOC: bool = true;\n}\nimpl<T> Foo for fn(T) {}\nfn main() {\n    let _ = <fn(&u8) as Foo>::ASSOC;\n}\n", &[(6, "implementation of `Foo` is not general enough")], "binder");
    errors_at("trait Foo {\n    const X: u8 = 1;\n}\nimpl<'a> Foo for fn(&'a u8) {}\nfn main() {\n    let _ = <for<'b> fn(&'b u8) as Foo>::X;\n}\n", &[(6, "implementation of `Foo` is not general enough")], "one lifetime");
    errors_at("trait Foo {\n    const X: u8 = 1;\n}\nimpl Foo for fn(&'static u32) {}\nfn main() {\n    let _ = <fn(&u32) as Foo>::X;\n}\n", &[(6, "implementation of `Foo` is not general enough")], "static");
    errors_at("trait Foo {\n    fn f() -> u8 { 2 }\n}\nimpl Foo for &'static u8 {}\nfn g<'a>() -> u8 {\n    <&'a u8 as Foo>::f()\n}\nfn main() { g(); }\n", &[(6, "lifetime may not live long enough")], "call");
    errors_at(r#"trait Foo {
    const X: u8 = 1;
    fn f() -> u8 { 2 }
}
impl<'b> Foo for &'b u8 {}
impl<T> Foo for fn(T) {}
impl Foo for for<'c> fn(&'c u16) {}
trait Bar {
    const Y: u8 = 1;
}
impl Bar for fn(&'static u32) {}
impl<T> Bar for Box<T> {}
fn g<'a>() -> u8 {
    <&'a u8 as Foo>::X + <&'a u8 as Foo>::f() + <fn(&'a u8) as Foo>::X + <fn(&u16) as Foo>::X + <fn(&'static u32) as Bar>::Y + <Box<fn(&'a u8)> as Bar>::Y
}
fn main() {
    let _ = g() + <&'static u8 as Foo>::X + <fn(u8) as Foo>::X + <for<'x> fn(&'x u16) as Foo>::X + <Box<fn(&u8)> as Bar>::Y;
}
"#, &[], "ok paths");
    // (a closure's parameter written with a fn pointer type where the bound gives one: the two must be equal, the
    // bound's binder where the bound has it)
    errors_at("fn w<F: for<'a> FnOnce(fn(&'a u32), &i32)>(_: F) {}\nfn f<'x>(_: &'x u32) {\n    w(|x: fn(&'x u32), y| {});\n}\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "named");
    errors_at("fn w<F: for<'a> FnOnce(fn(&'a u32), &i32)>(_: F) {}\nfn main() {\n    w(|x: fn(&u32), y| {});\n}\n", &[(3, "one type is more general than the other (E0308)")], "binds");
    errors_at("fn w<F: FnOnce(fn(&u32), &i32)>(_: F) {}\nfn f<'x>(_: &'x u32) {\n    w(|x: fn(&'x u32), y| {});\n}\nfn main() {}\n", &[(3, "one type is more general than the other (E0308)")], "names");
    errors_at("fn w<F: FnOnce(fn(&u8) -> fn(&u16))>(_: F) {}\nfn main() {\n    w(|x: fn(&u8) -> fn(&'static u16)| {});\n}\n", &[(3, "one type is more general than the other (E0308)")], "result");
    errors_at(r#"fn w<F: FnOnce(for<'b> fn(&'b u8))>(_: F) {}
fn w2<'c, F: FnOnce(fn(&'c u8))>(_: F, _: &'c u8) {}
fn w3<F: FnOnce(fn(&u32), &i32)>(_: F) {}
fn w4<F: for<'a> FnOnce(fn(&'a u32), &i32)>(_: F) {}
fn g<'x>(y: &'x u8) {
    w(|x: fn(&u8)| {});
    w(|x: for<'q> fn(&'q u8)| {});
    w2(|x: fn(&'x u8)| {}, y);
    w3(|x: for<'z> fn(&'z u32), y| {});
    w4(|_x: fn(&u32), y| {});
}
fn main() {}
"#, &[(10, "one type is more general than the other (E0308)")], "closures");
    // (a generic fn whose parameter is its type parameter, passed where the bound binds the region of that
    // parameter's type: the type parameter is one type, of one region)
    errors_at("fn take<T>(_: T) {}\nfn w<F: Fn(&u8)>(_: F) {}\nfn main() {\n    w(take);\n}\n", &[(4, "implementation of `Fn` is not general enough")], "generic fn");
    errors_at("fn id<T>(t: T) -> T { t }\nfn w<F: for<'a> FnOnce(&'a u8) -> &'a u8>(_: F) {}\nfn main() {\n    w(id);\n}\n", &[(4, "implementation of `FnOnce` is not general enough")], "id");
    errors_at("struct W<'a>(&'a u8);\nfn take<T>(_: T) {}\nfn w<F: Fn(W<'_>)>(_: F) {}\nfn main() {\n    w(take);\n}\n", &[(5, "implementation of `Fn` is not general enough")], "struct");
    errors_at(r#"fn take<T>(_: T) {}
fn take2<T>(_: u8, _: &T) {}
fn take3<T: ?Sized>(_: &T) {}
fn w<F: Fn(u8, &u8)>(_: F) {}
fn w2<'c, F: Fn(&'c u8)>(_: F, _: &'c u8) {}
fn w3<F: Fn(&str)>(_: F) {}
fn w4<F: Fn(u8)>(_: F) {}
fn main() {
    w(take2);
    w2(take, &1);
    w3(take3);
    w4(take);
    let v = vec![1u8];
    v.iter().for_each(take);
}
"#, &[], "ok fns");
}

#[test]
fn part52_associated_types_of_a_binder_in_fields_and_outlives_no_region_proves() {
    // (each checked with rustc 1.97. A field that names an associated type of a parameter by its name alone, where
    // the parameter's bound binds the lifetimes its trait's arguments name: which of them is not known (E0212))
    errors_at("pub trait Foo<T> {\n    type A;\n}\nstruct S1<I: for<'x> Foo<&'x isize>> {\n    field: Option<I::A>,\n}\nfn main() {}\n", &[(5, "uninferred generic parameters")], "struct");
    errors_at("pub trait Foo<T> {\n    type A;\n}\nstruct S2<'a, I: for<'x> Foo<&'x isize>> {\n    field: <I as Foo<&'a isize>>::A,\n}\nstruct S3<I> where I: for<'x> Foo<&'x isize> {\n    f: Box<I::A>,\n}\nfn main() {}\n", &[(8, "uninferred generic parameters")], "where");
    errors_at("pub trait Foo<T> {\n    type A;\n}\nenum E<'b, I: for<'a> Foo<&'a isize>> {\n    V(&'b usize),\n    W { f: I::A },\n}\nfn main() {}\n", &[(6, "uninferred generic parameters")], "enum");
    // (before an unused parameter of the same struct, which rustc does not judge then)
    errors_at("pub trait Foo<T> {\n    type A;\n}\nstruct Why<'q, I: for<'l> Foo<&'l isize>> {\n    field: I::A,\n}\nfn main() {}\n", &[(5, "uninferred generic parameters")], "unused");
    errors_at("pub trait Foo<T> {\n    type A;\n}\nstruct Ok1<'a, I: Foo<&'a isize>> {\n    field: I::A,\n}\nstruct Unused<'q, I: for<'l> Foo<&'l isize>> {\n    field: Option<I>,\n}\nfn main() {}\n", &[(7, "is never used")], "ok");
    // (a where clause whose type names a lifetime its binder declares and that outlives a lifetime: no region but an
    // empty one satisfies it, so neither a call proves it nor a closure of the fn's, whose predicates are the fn's)
    errors_at("fn foo<'a>(_a: &'a u32) where for<'b> &'b (): 'a {}\nfn main() {\n    foo(&10);\n}\n", &[(3, "higher-ranked lifetime error")], "call");
    errors_at("pub fn crash() where for<'a> &'a (): 'static {\n    || {};\n}\nfn main() {}\n", &[(2, "higher-ranked lifetime error")], "closure");
    errors_at("struct W<'a>(&'a u8);\nfn crash() where for<'a> W<'a>: 'static {}\nfn main() {\n    crash();\n}\n", &[(4, "higher-ranked lifetime error")], "struct");
    // (`for<'a> &'a T: 'a` holds of `T = u8` at the call; the closure in the fn proves it of T, which it does not)
    errors_at("fn a<T>(x: T) -> u8 where for<'a> &'a T: 'a {\n    let f = || 1u8;\n    f() + { let _ = x; 0 }\n}\nfn main() { a(1u8); }\n", &[(2, "higher-ranked lifetime error")], "type parameter");
    errors_at(r#"fn ok1<I>(i: I) -> usize where for<'a> &'a I: IntoIterator { let f = || 0; f() + { let _ = i; 0 } }
fn ok2<F>(f: F) where for<'a> F: Fn(&'a u8) + 'static { let g = |y: &u8| f(y); g(&1) }
fn ok3<'q>(x: &'q u8) -> u8 where &'q u8: Copy { let f = || *x; f() }
fn ok4<T>(x: T) -> u8 where for<'a> &'a T: 'a { let _ = x; 0 }
fn ok5() where for<'a> &'a (): 'a { let f = || 1u8; f(); }
fn main() { ok1(vec![1]); ok2(|_| ()); ok3(&2); ok4(1u8); ok5(); }
"#, &[], "ok outlives");
}

#[test]
fn part53_methods_of_impls_for_references_in_generic_bodies() {
    // (each checked with rustc 1.97. In a generic body, `x.m()` of `x: &T` where T has no bound of the trait takes the
    // impl for references by the autoref (Self = &T), and a where clause on a reference to a parameter (`for<'a> &'a
    // V: Trait`) gives its trait's `&self` methods)
    errors_at(r#"trait Tr { fn m(&self) -> u8 { 1 } fn n(&self) -> u8; }
impl<'a, T> Tr for &'a T { fn n(&self) -> u8 { 2 } }
fn g<T>(x: &T) -> u8 { x.m() + x.n() + (&x).m() }
fn h<T>(x: &T) -> u8 where for<'a> &'a T: Tr { x.m() }
pub trait Trait { fn t<F: Fn() -> u8>(&self, f: F) -> u8 { f() } }
pub fn k<V>(v: &V) -> u8 where for<'a> &'a V: Trait { v.t(f) }
fn f() -> u8 { 3 }
impl Trait for &u8 {}
fn main() { let _ = g(&1u8) + h(&2u8) + k(&3u8); }
"#, &[], "ok");
    // (and so the closure in such a fn proves its where clause, which no region does: higher-ranked/trait-bounds/
    // issue-59311.rs)
    errors_at("pub trait Trait {\n    fn t<F: Fn()>(&self, _: F) {}\n}\npub fn crash<V>(v: &V)\nwhere\n    for<'a> &'a V: Trait + 'static,\n{\n    v.t(|| {});\n}\nfn main() {}\n", &[(8, "higher-ranked lifetime error")], "closure");
}

#[test]
fn part54_binder_scopes_of_where_clauses_and_generic_fns_as_fn_pointers() {
    // (each checked with rustc 1.97. A binder within a where clause's type declares its lifetimes for that type only:
    // the bounds name them undeclared (E0261))
    errors_at("trait Trait1<'a> {}\nfn f() where\n    for<'a> dyn Trait1<'a>: Trait1<'a>,\n    (dyn for<'a> Trait1<'a>): Trait1<'a>,\n{}\nfn main() {}\n", &[(4, "use of undeclared lifetime name `'a` (E0261)")], "dyn binder");
    errors_at("trait Tr1<'a> {}\nfn g() where (for<'a> fn(&'a u8)): Tr1<'a> {}\nfn main() {}\n", &[(2, "use of undeclared lifetime name `'a` (E0261)")], "fn binder");
    errors_at(r#"trait Tr1<'a> {}
trait Tr2<'a, 'b> {}
struct S<'x>(&'x u8);
fn f() where for<'a> dyn for<'b> Tr2<'a, 'b>: Tr2<'a, 'a> {}
fn g() where (dyn for<'a> Tr1<'a>): for<'a> Tr1<'a> {}
impl<'x> S<'x> { fn h() where dyn for<'y> Tr2<'x, 'y>: Tr1<'x> {} }
fn k<F>() where F: for<'a> Fn(&'a u8), for<'c> fn(&'c u8): Copy {}
fn main() {}
"#, &[], "ok binders");
    // (a generic fn whose parameter is its type parameter, as a fn pointer type that binds that parameter's region:
    // the type parameter is one type, of one region)
    errors_at("fn take<T>(_: T) {}\nfn main() {\n    let _f: fn(&u8) = take;\n}\n", &[(3, "one type is more general than the other (E0308)")], "let");
    errors_at("fn take<T>(_: T) {}\nfn take2<T>(_: &T) {}\nfn g<'a>(_: &'a u8) { let _f: fn(&'a u8) = take; }\nfn main() { let _a: fn(u8) = take; let _b: fn(&u8) = take2; }\n", &[], "ok lets");
}

#[test]
fn part55_closure_parameters_written_with_another_type_than_the_bound_gives() {
    // (each checked with rustc 1.97. A closure's parameter written with another type than the bound of a callee of the
    // program's gives it, regions aside: E0631, at the call)
    errors_at("fn f1<F>(_: F) where F: Fn(&(), &()) {}\nfn main() {\n    f1(|_: (), _: ()| {});\n}\n", &[(3, "type mismatch in closure arguments")], "unit");
    errors_at("fn g2<F>(_: F) where F: Fn(&(), fn(&())) {}\nfn main() {\n    g2(|_: (), _: ()| {});\n}\n", &[(3, "type mismatch in closure arguments")], "fn pointer");
    errors_at(r#"struct W<'a>(&'a u8);
type Foo<'a> = fn(&'a u32);
fn w<T, F: Fn(T)>(t: T, f: F) { f(t) }
fn w2<F: Fn(&str, W<'_>, Foo<'_>)>(_: F) {}
fn w3<F: FnMut(&mut Vec<u8>) -> usize>(mut f: F) -> usize { let mut v = vec![1]; f(&mut v) }
fn w4<F: Fn((u8, &u16))>(_: F) {}
fn main() {
    w(1, |x: u8| { let _ = x; });
    w(1u16, |x: u16| { let _ = x; });
    w2(|s: &str, x: W<'_>, f: Foo<'_>| { let _ = (s, x, f); });
    let _ = w3(|v: &mut Vec<u8>| v.len());
    w4(|(a, b): (u8, &u16)| { let _ = (a, b); });
}
"#, &[], "ok");
}

#[test]
fn part56_where_clauses_of_an_impl_for_references_against_the_environment() {
    // (each checked with rustc 1.97. In a generic body, a goal of a reference to a type parameter (`&t` for `U: for<'a>
    // Bar<&'a isize>`) through the impl for references asks its where clause of the parameter, with the goal's
    // binder: what the parameter's bounds give for one lifetime only is not general enough)
    errors_at("trait Bar<X> { fn bar(&self, _x: X) {} }\nimpl<'a, X, F: Bar<X>> Bar<X> for &'a F {}\nfn g<U: for<'a> Bar<&'a isize>>(_u: U) {}\nfn h<'b, T: Bar<&'b isize>>(t: T) {\n    g(&t)\n}\nfn main() {}\n", &[(5, "not general enough")], "via impl");
    // (and a bound a parameter's bounds give for one lifetime only, of type arguments with references)
    errors_at("trait Bar<X> { fn bar(&self, _x: X) {} }\nfn need<U: for<'a> Bar<&'a isize>>(_u: U) {}\nfn h<'b, T: Bar<&'b isize>>(t: T) {\n    need(t)\n}\nfn main() {}\n", &[(4, "is not satisfied")], "direct");
    errors_at(r#"trait Bar<X> { fn bar(&self, _x: X) {} }
impl<'a, X, F: Bar<X>> Bar<X> for &'a F {}
fn g<U: for<'a> Bar<&'a isize>>(_u: U) {}
fn f<T>(t: T) where T: for<'a> Bar<&'a isize> { g(&t) }
fn k<'b, T: for<'a> Bar<&'a isize> + Bar<&'b u8>>(t: T) { g(&t) }
struct S;
impl<X> Bar<X> for S {}
fn main() { f(S); k(S); }
"#, &[], "ok");
}

#[test]
fn part56_generic_fns_as_higher_ranked_trait_objects() {
    // (each checked with rustc 1.97. A generic fn coerced to a `dyn Fn` whose parameter is a reference of every
    // lifetime: its type parameter is one type, of one lifetime, so `Fn` is not general enough; in a static's
    // initializer too)
    errors_at("fn id<T>(t: T) -> T { t }\nfn main() {\n    let f: &dyn for<'a> Fn(&'a u8) -> &'a u8 = &id;\n    let _ = f(&1);\n}\n", &[(3, "not general enough")], "let");
    errors_at("fn id<T>(t: T) -> T { t }\nstatic F: &(dyn for<'a> Fn(&'a u8) -> &'a u8 + Sync) = &id;\nfn main() { let _ = F(&1); }\n", &[(2, "not general enough")], "static");
    // (a fn whose signature is higher-ranked itself is fine)
    errors_at("fn id(t: &u8) -> &u8 { t }\nfn main() {\n    let f: &dyn for<'a> Fn(&'a u8) -> &'a u8 = &id;\n    let _ = f(&1);\n}\n", &[], "ok");
}

#[test]
fn part56_struct_expressions_through_type_aliases() {
    // (an alias that passes its own parameters to a struct names the struct in a struct expression, as rustc reads
    // `Bar { .. }` of `type Bar<'a> = Foo<'a>`)
    errors_at(r#"struct Foo<'a> { b: &'a [bool] }
type Bar<'a> = Foo<'a>;
static S: &Bar = &Bar { b: &[true] };
struct P<T> { t: T }
type Q<T> = P<T>;
fn main() { let f = Bar { b: &[false] }; let _ = f.b; let _ = S.b; let q = Q { t: 1u8 }; let _: u8 = q.t; }
"#, &[], "ok");
    errors_at("struct P<T> { t: T }\ntype Q<T> = P<T>;\nfn main() { let q = Q { t: 1u8 }; let _: u16 = q.t; }\n", &[(3, "mismatched types")], "mismatch");
    // (the alias is a type, not a value: a tuple struct's constructor is not found through it, as rustc's E0423)
    errors_at("struct S(u8, u16);\ntype A = S;\nfn main() {\n    let _s = A(0, 1);\n}\n", &[(4, "cannot find value")], "tuple ctor");
}

#[test]
fn part56_literals_passed_to_methods_of_generic_trait_objects() {
    // (each checked with rustc 1.97. A method of a generic trait object takes the object's arguments for the trait's
    // parameters: an integer literal passed to it is of that type, through a higher-ranked object too
    // (hrtb-fn-like-trait-object.rs))
    errors_at(r#"trait FnLike<A, R> { fn call(&self, arg: A) -> R; }
struct Identity;
impl<'a, T> FnLike<&'a T, &'a T> for Identity { fn call(&self, arg: &'a T) -> &'a T { arg } }
fn call_repeatedly(f: &dyn for<'a> FnLike<&'a isize, &'a isize>) {
    let x = 3;
    let y = f.call(&x);
    assert_eq!(3, *y);
}
fn g(f: &dyn FnLike<isize, isize>) -> isize { let x = 3; f.call(x) }
fn main() { call_repeatedly(&Identity); }
"#, &[], "ok");
    errors_at("trait FnLike<A, R> { fn call(&self, arg: A) -> R; }\nfn g(f: &dyn FnLike<isize, isize>) {\n    let x = 3u8;\n    let _ = f.call(x);\n}\nfn main() {}\n", &[(4, "mismatched types")], "mismatch");
}

#[test]
fn part57_supertraits_written_with_references() {
    // (each checked with rustc 1.97. A supertrait's arguments are well formed under the trait's own bounds: `&'a Y`
    // needs `Y: 'a` (E0309), `&'static Y` `Y: 'static` (E0310), `&'a &'b u8` `'b: 'a` (E0491))
    errors_at("trait Foo<T> {}\ntrait Baz<'a, Y>: Foo<&'a Y> {}\nfn main() {}\n", &[(2, "may not live long enough (E0309)")], "E0309");
    errors_at("trait Foo<T> {}\ntrait Baz<'a, Y>: Foo<Vec<&'a Y>> {}\nfn main() {}\n", &[(2, "may not live long enough (E0309)")], "nested");
    errors_at("trait Foo<T> {}\ntrait Baz<Y>: Foo<&'static Y> {}\nfn main() {}\n", &[(2, "may not live long enough (E0310)")], "E0310");
    errors_at("trait Foo<T> {}\ntrait Baz<'a, 'b>: Foo<&'a &'b u8> {}\nfn main() {}\n", &[(2, "E0491")], "E0491");
    // (the bound written on the parameter or in a where clause; a higher-ranked supertrait is not checked so)
    errors_at(r#"trait Foo<T> {}
trait A<'a, Y: 'a>: Foo<&'a Y> {}
trait B<'a, Y>: Foo<&'a Y> where Y: 'a {}
trait C<Y>: for<'a> Foo<&'a Y> {}
trait D<'a, 'b: 'a>: Foo<&'a &'b u8> {}
fn main() {}
"#, &[], "ok");
}

#[test]
fn part58_lifetime_arguments_of_calls() {
    // (each checked with rustc 1.97. A path that writes lifetime arguments for a fn with a late-bound lifetime (one
    // its parameters name and no bound does, an elided one of its parameters, an unused one) is E0794 unless it
    // writes as many as the early-bound ones; without a late-bound one, one for each own lifetime (E0107))
    errors_at("fn late<'a>(x: &'a u8) -> &'a u8 { x }\nfn main() {\n    let _ = late::<'static>(&1);\n}\n", &[(3, "E0794")], "late");
    errors_at("fn early<'a>() -> &'a u8 { &1 }\nfn main() {\n    let _ = early::<'static>();\n    let _ = early::<'static, 'static>();\n}\n", &[(4, "function takes 1 lifetime argument but 2 lifetime arguments were supplied (E0107)")], "count");
    errors_at("fn f() {}\nfn main() {\n    f::<'static>();\n}\n", &[(3, "function takes 0 lifetime arguments but 1 lifetime argument was supplied (E0107)")], "none");
    errors_at("struct S;\nimpl S { fn early<'a, 'b>(self) -> (&'a u8, &'b u8) { loop {} } }\nfn main() {\n    S.early::<'static>();\n}\n", &[(4, "method takes 2 lifetime arguments but 1 lifetime argument was supplied (E0107)")], "method count");
    // (a method call's, and a path's that writes as many as the early-bound ones: the late_bound_lifetime_arguments
    // lint, an error only where it is denied)
    errors_at("struct S;\nimpl S { fn late<'a>(self, _x: &'a u8) {} fn late_early<'a, 'b>(self, _: &'a u8) -> &'b u8 { loop {} } }\nfn main() {\n    S.late::<'static>(&0);\n    let _ = S::late_early::<'static>(S, &0);\n}\n", &[], "lint warn");
    errors_at("#![deny(late_bound_lifetime_arguments)]\nstruct S;\nimpl S { fn late<'a>(self, _x: &'a u8) {} }\nfn main() {\n    S.late::<'static>(&0);\n}\n", &[(5, "cannot specify lifetime arguments explicitly if late bound lifetime parameters are present")], "lint deny");
    // (the lifetimes written are the callee's: `lt::<'a>()` is a `&'a ()`, which is no `&'upper ()` of `'upper: 'a`)
    errors_at(r#"fn lt<'a: 'a>() -> &'a () { &() }
fn covariance<'a, 'upper>() where 'upper: 'a {
    let _: &'upper () = lt::<'a>();
}
fn ok<'a, 'lower>() where 'a: 'lower {
    let _: &'lower () = lt::<'a>();
    let _: &'static () = lt::<'static>();
    fn g<'a, T>(_x: T) -> &'a u8 { &1 }
    let _: &'static u8 = g::<'static, u8>(1);
}
fn main() {}
"#, &[(3, "lifetime may not live long enough")], "region");
    // (copies of a value whose type is Copy for 'static lifetimes only: `[mk_foo::<'a>(); 100]` needs 'a to be 'static)
    errors_at(r#"#[derive(Clone)]
struct Foo<'a>(fn(&'a ()) -> &'a ());
impl Copy for Foo<'static> {}
fn mk_foo<'a>() -> Foo<'a> { Foo(|x| x) }
fn foo<'a>() -> [Foo<'a>; 100] {
    [mk_foo::<'a>(); 100]
}
fn foo2() -> [Foo<'static>; 100] { [mk_foo::<'static>(); 100] }
fn foo3<'a>() -> [Foo<'a>; 1] { [mk_foo::<'a>(); 1] }
fn main() { foo(); foo2(); foo3(); }
"#, &[(6, "lifetime may not live long enough")], "repeat");
    // (a constant where a type goes, after the lifetime arguments, in a generic body too (E0747))
    errors_at("struct S;\nimpl S { fn func<'a, U>(self) -> U { todo!() } }\nfn dont_crash<'a, U>() {\n    S.func::<'a, 10_u32>()\n}\nfn main() {}\n", &[(4, "constant provided when a type was expected (E0747)")], "E0747");
}

#[test]
fn part59_lifetime_arguments_of_type_aliases() {
    // (each checked with rustc 1.97. A use of an alias of the program's in a signature that writes another number of
    // lifetime arguments than the alias has is E0107; one that writes none elides them)
    errors_at("trait Trait<'a> { type Assoc; }\ntype Alias<'a, T> = <T as Trait<'a>>::Assoc;\nfn bar<'a, T: Trait<'a>>(_: Alias<'a, 'a, T>) {}\nfn main() {}\n", &[(3, "type alias takes 1 lifetime argument but 2 lifetime arguments were supplied (E0107)")], "too many");
    errors_at("type A<'a, 'b> = (&'a u8, &'b u8);\nfn f<'a>(_: A<'a>) {}\nfn main() {}\n", &[(2, "type alias takes 2 lifetime arguments but 1 lifetime argument was supplied (E0107)")], "too few");
    errors_at("type A<'a, 'b> = (&'a u8, &'b u8);\nfn g(_: A) {}\nfn h<'a, 'b>(_: A<'a, 'b>) {}\nfn main() {}\n", &[], "ok");
}

#[test]
fn part59_generic_fns_for_higher_ranked_bounds_in_generic_bodies() {
    // (each checked with rustc 1.97. A generic fn passed where a bound gives its parameter a reference of every
    // lifetime is not general enough, in a generic caller too, and std's `convert::identity` is one: `f(data,
    // identity)` with `impl Fn(&T) -> S` (lifetimes/lifetime-errors/issue_74400.rs))
    errors_at("use std::convert::identity;\nfn f<T, S>(_data: &[T], _key: impl Fn(&T) -> S) {}\nfn g<T>(data: &[T]) {\n    f(data, identity)\n}\nfn main() {}\n", &[(4, "is not general enough")], "identity");
    errors_at("fn id<X>(x: X) -> X { x }\nfn f<T, S, F: Fn(&T) -> S>(_data: &[T], _key: F) {}\nfn g<T>(data: &[T]) {\n    f(data, id)\n}\nfn main() {}\n", &[(4, "is not general enough")], "generic caller");
    errors_at("use std::convert::identity;\nfn main() {\n    let v: Vec<u8> = vec![1u8, 2].into_iter().map(identity).collect();\n    let _ = (v, identity(5));\n}\n", &[], "ok");
}

#[test]
fn part60_constants_of_impls_through_their_traits_lifetimes() {
    // (each checked with rustc 1.97. A constant of an impl whose type names a lifetime the impl's trait path writes
    // (`impl<'a, T> Foo<'a> for T { const C: &'a u32 }`) is of the lifetime the path gives the trait there: the
    // trait segment's (`<() as Foo<'a>>::C`), or a type parameter's bound's (`T::C` with `T: Foo<'a>`)
    // (nll/user-annotations/constant-in-expr-trait-item-1.rs, -2.rs, -3.rs)
    let foo = "trait Foo<'a> { const C: &'a u32; }\nimpl<'a, T> Foo<'a> for T { const C: &'a u32 = &22; }\n";
    errors_at(&format!("{foo}fn foo<'a>(_: &'a u32) -> &'static u32 {{\n    <() as Foo<'a>>::C\n}}\nfn main() {{}}\n"), &[(4, "lifetime may not live long enough")], "qualified, concrete");
    errors_at(&format!("{foo}fn foo<'a, T: Foo<'a>>() -> &'static u32 {{\n    <T as Foo<'a>>::C\n}}\nfn main() {{}}\n"), &[(4, "lifetime may not live long enough")], "qualified, parameter");
    errors_at(&format!("{foo}fn foo<'a, T: Foo<'a>>() -> &'static u32 {{\n    T::C\n}}\nfn main() {{}}\n"), &[(4, "lifetime may not live long enough")], "bound");
    errors_at(&format!("{foo}fn g<'a, 'b, T: Foo<'a>>(_: &'a u8, _: &'b u8) -> &'b u32 {{\n    <T as Foo<'a>>::C\n}}\nfn main() {{}}\n"), &[(4, "lifetime may not live long enough")], "unrelated");
    errors_at("trait Bar<'a> { const D: &'a u32; }\nstruct S;\nimpl<'a> Bar<'a> for S { const D: &'a u32 = &7; }\nfn e<'a>(_: &'a u8) -> &'static u32 {\n    <S as Bar<'a>>::D\n}\nfn main() {}\n", &[(5, "lifetime may not live long enough")], "impl for a type");
    errors_at(&format!("{foo}fn a<T: Foo<'static>>() -> &'static u32 {{ T::C }}\nfn b<'a, T: Foo<'a>>(_: &'a u8) -> &'a u32 {{ T::C }}\nfn c() -> &'static u32 {{ <() as Foo<'static>>::C }}\nfn d<'a>(_: &'a u8) -> &'a u32 {{ <() as Foo<'a>>::C }}\nfn g<'a: 'b, 'b, T: Foo<'a>>() -> &'b u32 {{ <T as Foo<'a>>::C }}\nfn main() {{}}\n"), &[], "ok");
}

#[test]
fn part61_qualified_projections_need_their_trait() {
    // (each checked with rustc 1.97. A qualified projection whose self type is a type parameter, `<T as Tr<A>>::X`
    // in the signature, a `let`'s annotation or a value path, needs `T: Tr<A>` of the fn's bounds, by the trait itself
    // or through a supertrait: E0277 (associated-types/associated-types-no-suitable-bound.rs,
    // associated-types-invalid-trait-ref-issue-18865.rs, suggestions/assoc-const-as-fn.rs))
    errors_at("trait Get { type Value; }\nstruct S;\nimpl S {\n    fn uhoh<T>(foo: <T as Get>::Value) {}\n}\nfn main() {}\n", &[(4, "the trait bound `T: Get` is not satisfied (E0277)")], "signature");
    errors_at("trait Foo<T> { type Bar; fn get_bar(&self) -> Self::Bar; }\nfn f<T: Foo<isize>>(t: &T) {\n    let u: <T as Foo<usize>>::Bar = t.get_bar();\n}\nfn main() {}\n", &[(3, "the trait bound `T: Foo<usize>` is not satisfied (E0277)")], "other arguments");
    errors_at("trait U {}\ntrait G: U { const F: fn(Self); }\nfn foo<T: U>(v: T) {\n    <T as G>::F(v);\n}\nfn main() {}\n", &[(4, "the trait bound `T: G` is not satisfied (E0277)")], "a subtrait's bound");
    errors_at("trait Trait1<T> {}\ntrait Trait2<'a, 'b> { type Foo; }\nfn callee<'x, 'y, T>(t: &'x dyn for<'z> Trait1<<T as Trait2<'y, 'z>>::Foo>) {}\nfn main() {}\n", &[(3, "the trait bound `T: Trait2<'y, 'z>` is not satisfied (E0277)")], "in a trait object's arguments");
    errors_at("trait Trait1<T> {}\ntrait Trait2<'a> { type Ty; }\nfn ice(_p: Box<dyn for<'a> Trait1<<() as Trait2<'a>>::Ty>>) {}\nfn main() {}\n", &[(3, "the trait bound `(): Trait2<'a>` is not satisfied (E0277)")], "a concrete type with no impl");
    errors_at("trait Tr { type X; }\nenum E { A }\nimpl Tr for E { type X = u8; }\nstruct G<T>(T);\nimpl<T> Tr for G<T> { type X = T; }\nimpl Tr for [u8] { type X = u32; }\nfn f(_: <E as Tr>::X, _: <G<u8> as Tr>::X, _: <[u8] as Tr>::X) {}\nfn main() {}\n", &[], "concrete types with impls");
    errors_at("trait Get { type V; const C: u8; fn g(&self) -> Self::V; }\ntrait Sub: Get {}\ntrait Pair<A> { type O; }\nstruct S<T>(T);\nimpl<T: Get> S<T> { fn f(_: Option<<T as Get>::V>) -> u8 { <T as Get>::C } }\nimpl<T> S<T> where T: Sub { fn h(x: &T) -> <T as Get>::V { x.g() } }\nfn p<T: Pair<u8>>(_: Option<<T as Pair<u8>>::O>) {}\nfn r<T: Iterator>(_: Option<<T as Iterator>::Item>) {}\nfn v<'a, T>(_: &'a T) where for<'x> T: Pair<&'x u8> { let _o: Option<<T as Pair<&'a u8>>::O> = None; }\nfn main() {}\n", &[], "ok");
}

#[test]
fn part61_generic_fns_rechecked_with_placeholders_for_static() {
    // (each checked with rustc 1.97. A generic fn of which an instance is made, `bb(&a)`, is checked with
    // placeholders too when its signature requires 'static of what it returns (`-> Box<dyn Foo>`, the object's default
    // lifetime) or its body calls a fn of the program's that bounds a parameter by 'static: the instance's fresh
    // regions do not tell (suggestions/lifetimes/implicit-static-lifetime-in-dyn-trait-return-type.rs,
    // suggestions/suggest-impl-trait-lifetime.rs))
    errors_at("trait Foo {}\nstruct Bar<R>(R);\nimpl<R> Foo for Bar<R> {}\nfn bb<R>(r: R) -> Box<dyn Foo> {\n    Box::new(Bar(r))\n}\nfn main() { let a = 1; let _b = bb(&a); }\n", &[(5, "may not live long enough (it must outlive `'static`) (E0310)")], "Box<dyn>");
    errors_at("fn foo<T>(d: T) {\n    bar(d);\n}\nfn bar<T: 'static>(_d: T) {}\nfn main() { foo(1u8); }\n", &[(2, "may not live long enough (it must outlive `'static`) (E0310)")], "a 'static callee");
    errors_at("use std::fmt::Debug;\nfn foo(d: impl Debug) {\n    bar(d);\n}\nfn bar(d: impl Debug + 'static) { println!(\"{:?}\", d) }\nfn main() { foo(\"hi\"); }\n", &[(3, "may not live long enough (it must outlive `'static`) (E0310)")], "impl Debug + 'static");
    errors_at("trait Foo {}\nimpl<R> Foo for R {}\nfn ok<R: 'static>(r: R) -> Box<dyn Foo> { Box::new(r) }\nfn ok3<'a, R: Foo + 'a>(r: R) -> Box<dyn Foo + 'a> { Box::new(r) }\nfn ok4<R: Clone>(_r: &R) -> Box<dyn Fn() -> usize> { let n = 3; Box::new(move || n) }\nfn main() { let _ = ok(1u8); let _ = ok3(3u8); let _ = ok4(&1u8); }\n", &[], "ok");
}

#[test]
fn implied_bounds_through_phantom_data_three_structs_down() {
    // (each checked with rustc 1.97. A tuple or a `PhantomData` holds its arguments only: what a field
    // `PhantomData<(&'a K, &'a V)>` implies (K: 'a) is implied through three structs around it as through one
    // (hashbrown's set::Iter<'a, K> { iter: Keys<'a, K, ()> }, whose Clone impl is checked with placeholders))
    errors_at("mod raw {\n    pub struct RawIter<T> { pub p: *const T, pub items: usize }\n    impl<T> Clone for RawIter<T> { fn clone(&self) -> Self { Self { p: self.p, items: self.items } } }\n}\nmod map {\n    use std::marker::PhantomData;\n    use crate::raw::RawIter;\n    pub struct Iter<'a, K, V> { pub inner: RawIter<(K, V)>, pub marker: PhantomData<(&'a K, &'a V)> }\n    impl<K, V> Clone for Iter<'_, K, V> { fn clone(&self) -> Self { Iter { inner: self.inner.clone(), marker: PhantomData } } }\n    pub struct Keys<'a, K, V> { pub inner: Iter<'a, K, V> }\n    impl<K, V> Clone for Keys<'_, K, V> { fn clone(&self) -> Self { Keys { inner: self.inner.clone() } } }\n}\nmod set {\n    use crate::map::Keys;\n    pub struct Iter<'a, K> { pub iter: Keys<'a, K, ()> }\n    impl<K> Clone for Iter<'_, K> { fn clone(&self) -> Self { Iter { iter: self.iter.clone() } } }\n}\nfn main() {}\n", &[], "set::Iter clone");
    errors_at("use std::marker::PhantomData;\npub struct A<'a, K> { m: PhantomData<(&'a K, &'a ())> }\npub struct B<'a, K> { a: A<'a, K> }\npub struct C<'a, K> { b: B<'a, K> }\npub fn h<'a, K: Send>(_c: &C<'a, K>, k: K) -> Box<dyn Send + 'a> { Box::new(k) }\nfn main() {}\n", &[], "K: 'a implied");
    errors_at("use std::marker::PhantomData;\npub struct A<'a, K> { m: PhantomData<(&'a (), K)> }\npub struct B<'a, K> { a: A<'a, K> }\npub struct C<'a, K> { b: B<'a, K> }\npub fn h<'a, K: Send>(_c: &C<'a, K>, k: K) -> Box<dyn Send + 'a> { Box::new(k) }\nfn main() {}\n", &[(5, "the parameter type `K` may not live long enough (it must outlive `'a`) (E0309)")], "nothing implied");
}

#[test]
fn placeholder_comparisons_and_opaque_trait_returns() {
    // (each checked with rustc 1.97. `a == b` of placeholders compares through a `PartialEq<U>` bound of the
    // parameter's or of the fn's where clause, `where Ident: PartialEq<I>` (syn's Path::is_ident); a fn whose
    // `-> impl Parser<Output = ()>` is no `impl Fn` returns its tail closure (syn's meta::parser))
    let src = "pub trait Parser: Sized {\n    type Output;\n    fn parse_str(self, s: &str) -> Result<Self::Output, String>;\n}\nimpl<F, T> Parser for F\nwhere\n    F: FnOnce(&str) -> Result<T, String>,\n{\n    type Output = T;\n    fn parse_str(self, s: &str) -> Result<T, String> {\n        self(s)\n    }\n}\npub fn parser(mut logic: impl FnMut(&str) -> Result<(), String>) -> impl Parser<Output = ()> {\n    move |input: &str| logic(input)\n}\npub fn f<U: ?Sized, T: PartialEq<U>>(a: &T, b: &U) -> bool {\n    a == b\n}\npub struct Ident(pub u8);\nimpl PartialEq<str> for Ident {\n    fn eq(&self, o: &str) -> bool {\n        o.len() == self.0 as usize\n    }\n}\npub fn g<I: ?Sized>(a: &Ident, b: &I) -> bool\nwhere\n    Ident: PartialEq<I>,\n{\n    a == b\n}\nfn main() {}\n";
    errors_at(src, &[], "placeholder ==, opaque Parser");
}

#[test]
fn part61_qualified_projections_review_cases() {
    // (each checked with rustc 1.97: a `let` in an `if`'s body is read too; a bound that leaves an argument to the
    // trait's default, or a trait with a where clause on Self, gives the trait)
    errors_at("trait Get { type Value; }\nfn f<T>() {\n    if true { let _x: Option<<T as Get>::Value> = None; }\n}\nfn main() {}\n", &[(3, "the trait bound `T: Get` is not satisfied (E0277)")], "in an if");
    errors_at("trait Pick<A, B = u8> { type Out; }\nfn f<T: Pick<u16>>(_: Option<<T as Pick<u16, u8>>::Out>) {}\nfn main() {}\n", &[], "defaults");
    errors_at("trait Get { type Value; }\ntrait Sub where Self: Get {}\nfn f<T: Sub>(_: Option<<T as Get>::Value>) {}\nfn main() {}\n", &[], "where Self");
    // (the defaults filled in before the arguments are compared: `T: Pick<u16>` is `Pick<u16, u8>`, not `Pick<u16,
    // u32>`; `Rhs = Self` is the self type)
    errors_at("trait Pick<A, B = u8> { type Out; }\nfn f<T: Pick<u16>>(_: Option<<T as Pick<u16, u32>>::Out>) {}\nfn main() {}\n", &[(2, "the trait bound `T: Pick<u16, u32>` is not satisfied (E0277)")], "defaults differ");
    errors_at("trait Pick<A, B = u8> { type Out; }\nfn h<T: Pick<u16, u8>>(_: Option<<T as Pick<u16>>::Out>) {}\nfn main() {}\n", &[], "defaults on the path");
    errors_at("trait Add2<Rhs = Self> { type Output; }\nfn g<T: Add2>(_: Option<<T as Add2<T>>::Output>) {}\nfn main() {}\n", &[], "Self default");
    errors_at("trait Add2<Rhs = Self> { type Output; }\nfn g<T: Add2>(_: Option<<T as Add2<u8>>::Output>) {}\nfn main() {}\n", &[(2, "the trait bound `T: Add2<u8>` is not satisfied (E0277)")], "Self default differs");
    // (a default that names the trait's parameters, with the arguments in their places: `B = A`, `B = Vec<A>`)
    errors_at("trait Pick<A, B = A> { type Out; }\nfn f<T: Pick<u16>>(_: Option<<T as Pick<u16, u32>>::Out>) {}\nfn main() {}\n", &[(2, "the trait bound `T: Pick<u16, u32>` is not satisfied (E0277)")], "default of a parameter differs");
    errors_at("trait Wrap<A, B = Vec<A>> { type Out; }\nfn g<T: Wrap<u8>>(_: Option<<T as Wrap<u8, Vec<u16>>>::Out>) {}\nfn main() {}\n", &[(2, "the trait bound `T: Wrap<u8, Vec<u16>>` is not satisfied (E0277)")], "default naming a parameter differs");
    errors_at("trait Pick<A, B = A> { type Out; }\ntrait Wrap<A, B = Vec<A>> { type Out; }\nfn f<T: Pick<u16>>(_: Option<<T as Pick<u16, u16>>::Out>) {}\nfn g<T: Wrap<u8>>(_: Option<<T as Wrap<u8, Vec<u8>>>::Out>) {}\nfn k<T: Pick<u16, u16>>(_: Option<<T as Pick<u16>>::Out>) {}\nfn main() {}\n", &[], "defaults naming parameters match");
    // (a supertrait's arguments with the bound's in place of its trait's parameters: `T: Sub<u8>` with `trait Sub<A>:
    // Get<A>` gives `Get<u8>`, not `Get<u16>`)
    errors_at("trait Get<A> { type Out; }\ntrait Sub<A>: Get<A> {}\nfn f<T: Sub<u8>>(_: Option<<T as Get<u16>>::Out>) {}\nfn main() {}\n", &[(3, "the trait bound `T: Get<u16>` is not satisfied (E0277)")], "supertrait args differ");
    errors_at("trait Get<A> { type Out; }\ntrait Sub2: Get<u8> {}\nfn g<T: Sub2>(_: Option<<T as Get<u16>>::Out>) {}\nfn main() {}\n", &[(3, "the trait bound `T: Get<u16>` is not satisfied (E0277)")], "supertrait writes args");
    errors_at("trait Get<A> { type Out; }\ntrait Sub<A>: Get<A> {}\ntrait Sub2: Get<u8> {}\ntrait Mid<B>: Sub<B> {}\nfn f<T: Sub<u8>>(_: Option<<T as Get<u8>>::Out>) {}\nfn g<T: Sub2>(_: Option<<T as Get<u8>>::Out>) {}\nfn h<T: Mid<u8>>(_: Option<<T as Get<u8>>::Out>) {}\nfn main() {}\n", &[], "supertrait args match");
    // (through supertraits of supertraits, each one's parameters replaced by the arguments it is given)
    errors_at("trait Get<A> { type Out; }\ntrait Sub<A>: Get<A> {}\ntrait Mid<B>: Sub<B> {}\nfn f<T: Mid<u8>>(_: Option<<T as Get<u16>>::Out>) {}\nfn main() {}\n", &[(4, "the trait bound `T: Get<u16>` is not satisfied (E0277)")], "two levels differ");
    errors_at("trait Get<A> { type Out; }\ntrait Sub<A>: Get<A> {}\ntrait Mid<B>: Sub<B> {}\ntrait Top<C>: Mid<Vec<C>> {}\nfn g<T: Top<u8>>(_: Option<<T as Get<Vec<u16>>>::Out>) {}\nfn main() {}\n", &[(5, "the trait bound `T: Get<Vec<u16>>` is not satisfied (E0277)")], "three levels differ");
    errors_at("trait Get<A> { type Out; }\ntrait Sub<A>: Get<A> {}\ntrait Mid<B>: Sub<B> {}\ntrait Plain: Mid<u8> {}\nfn h<T: Plain>(_: Option<<T as Get<u16>>::Out>) {}\nfn main() {}\n", &[(5, "the trait bound `T: Get<u16>` is not satisfied (E0277)")], "plain through levels differs");
    errors_at("trait Get<A> { type Out; }\ntrait Sub<A>: Get<A> {}\ntrait Mid<B>: Sub<B> {}\ntrait Top<C>: Mid<Vec<C>> {}\ntrait Plain: Mid<u8> {}\nfn f<T: Mid<u8>>(_: Option<<T as Get<u8>>::Out>) {}\nfn g<T: Top<u8>>(_: Option<<T as Get<Vec<u8>>>::Out>) {}\nfn h<T: Plain>(_: Option<<T as Get<u8>>::Out>) {}\nfn main() {}\n", &[], "levels match");
    // (a blanket impl's constant by its const arguments too: `PickN<(), 4>` is not `impl<T> PickN<T, 3> for T`'s)
    errors_at("trait PickN<A, const N: usize> { const Q: u32; }\nimpl<T> PickN<T, 3> for T { const Q: u32 = 3; }\nfn main() { println!(\"{}\", <() as PickN<(), 4>>::Q); }\n", &[(3, "cannot find value")], "const argument differs");
}

#[test]
fn part62_fn_pointer_impls_and_their_binders() {
    // (each checked with rustc 1.97. An impl for a fn pointer type of one lifetime (`impl<'a> X for fn(&'a ())`) is
    // not one for the type that binds it (`fn(&())`, `for<'a> fn(&'a ())`): its items are not found on that type
    // (E0599, nll/issue-57362-2.rs); and two impls of one trait that differ in that alone are the coherence_leak_check
    // lint, an error where it is denied (coherence/coherence-free-vs-bound-region.rs))
    errors_at("trait X { fn m() -> u8; }\nimpl<'a> X for fn(&'a ()) { fn m() -> u8 { 1 } }\nfn main() {\n    let _ = <for<'a> fn(&'a ())>::m();\n}\n", &[(4, "no function or associated item named `m` found for fn pointer")], "bound against one lifetime");
    errors_at("trait X { fn m() -> u8; }\nimpl X for fn(&()) { fn m() -> u8 { 1 } }\nimpl<'a> X for fn(&'a u8) { fn m() -> u8 { 2 } }\nfn f<'b>() -> u8 { <fn(&())>::m() + <for<'c> fn(&'c ())>::m() + <fn(&'b u8)>::m() }\nfn main() { f(); }\n", &[], "ok");
    errors_at("#![deny(coherence_leak_check)]\ntrait TheTrait {}\nimpl<'a> TheTrait for fn(&'a u8) {}\nimpl TheTrait for fn(&u8) {}\nfn main() {}\n", &[(4, "conflicting implementations of trait `TheTrait`")], "coherence_leak_check denied");
    errors_at("trait TheTrait {}\nimpl<'a> TheTrait for fn(&'a u8) {}\nimpl TheTrait for fn(&u8) {}\nfn main() {}\n", &[], "the lint warns by default");
    // (a callee's where clause a binder's lifetime outlives, `for<'a> &'a T: 'a`, of a caller's type parameter not
    // bounded by 'static: rustc proves it from no where clause, the caller's same one included; of `u8`, or of a `T:
    // 'static`, it holds. Each checked with rustc 1.97)
    errors_at("fn self_wf2<T>()\nwhere\n    for<'a> &'a T: 'a,\n{\n    self_wf2::<T>();\n}\nfn main() {}\n", &[(5, "`T` does not live long enough")], "forall-wf-ref-reflexive");
    errors_at("fn self_wf2<T>() where for<'a> &'a T: 'a {}\nfn a() { self_wf2::<u8>(); }\nfn b<T: 'static>() { self_wf2::<T>(); }\nfn c<T: 'static>() { self_wf2::<T>(); }\nfn main() { a(); b::<u8>(); }\n", &[], "forall-wf holds");
}

#[test]
fn part63_trait_where_clauses_on_associated_types() {
    // (a trait's where clause on one of its own associated types, `<Self as X>::U: Clone`, `Self::U: Clone`, or
    // higher-ranked, `for<'b> <Self as X<'b>>::U: Clone`: each impl's definition meets it, as a declared `type U:
    // Clone`, at the definition. Each checked with rustc 1.97)
    errors_at("trait X where <Self as X>::U: Clone { type U: ?Sized; }\nimpl X for i32 { type U = str; }\nfn main() {}\n", &[(2, "the trait bound `str: Clone` is not satisfied (E0277)")], "qualified");
    errors_at("trait X where Self::U: Clone { type U: ?Sized; }\nimpl X for i32 {\n    type U = str;\n}\nfn main() {}\n", &[(3, "the trait bound `str: Clone` is not satisfied (E0277)")], "Self::U");
    errors_at("trait X<'a> where for<'b> <Self as X<'b>>::U: Clone { type U: ?Sized; }\nimpl X<'_> for i32 { type U = str; }\nimpl X<'_> for u8 { type U = u8; }\nfn main() {}\n", &[(2, "the trait bound `str: Clone` is not satisfied (E0277)")], "higher-ranked");
    // (one that holds, a supertrait's associated type (`Self::Item` of `Iterator`, not the trait's own: not taken),
    // a default method that uses the bound, and a trait object binding the type)
    errors_at("use std::fmt::Debug;\ntrait Sub: Iterator where Self::Item: Debug {}\nimpl Sub for std::vec::IntoIter<u8> {}\ntrait X where Self::U: Clone { type U; fn f(&self, x: &Self::U) -> Self::U { x.clone() } }\nimpl X for i32 { type U = u8; }\nfn g(_d: &dyn X<U = u8>) {}\nfn main() { let v = 1i32.f(&3); println!(\"{v}\"); }\n", &[], "holds");}

#[test]
fn part64_fn_pointer_binders_e0581_and_coherence() {
    // (E0581: a lifetime a fn pointer type's binder declares that its result names but none of its parameters, in
    // a signature or a field. Each checked with rustc 1.97)
    errors_at("fn f(_x: for<'a> fn() -> &'a u32) {}\nfn main() {}\n", &[(1, "return type references lifetime `'a`, which is not constrained by the fn input types (E0581)")], "E0581 param");
    errors_at("struct S {\n    a: for<'a> fn(&'a u32) -> &'a u32,\n    d: for<'a> fn() -> &'a u32,\n}\nfn main() {}\n", &[(3, "(E0581)")], "E0581 field");
    errors_at("struct S {\n    a: for<'a> fn(&'a u32) -> &'a u32,\n    b: for<'a, 'b> fn(&'a u32, &'b u32) -> &'b u32,\n}\nfn main() {}\n", &[], "E0581 none");
    // (impls of one trait for fn pointer types of one shape: E0119 where they are one type, and where the lint is
    // denied, a conflict where they differ by what their types bind)
    errors_at("trait Tr {}\nimpl Tr for fn(&u8, &u8) {}\nimpl Tr for for<'a, 'b> fn(&'a u8, &'b u8) {}\nfn main() {}\n", &[(3, "(E0119)")], "one type");
    errors_at("#![deny(coherence_leak_check)]\ntrait Tr {}\nimpl Tr for for<'a, 'b> fn(&'a u8, &'b u8) {}\nimpl Tr for for<'a> fn(&'a u8, &'a u8) {}\nfn main() {}\n", &[(4, "(coherence_leak_check)")], "binders differ");
    errors_at("#![deny(coherence_leak_check)]\ntrait Tr {}\nimpl Tr for for<'a> fn(&'a u8) {}\nimpl Tr for fn(&'static u8) {}\nfn main() {}\n", &[(4, "(coherence_leak_check)")], "bound against 'static");
    errors_at("trait Tr {}\nimpl Tr for for<'a> fn(&'a u8) {}\nimpl Tr for fn(&'static u8) {}\nimpl Tr for fn(&u16) {}\nfn main() {}\n", &[], "lint not denied");
}

#[test]
fn part64_review_cases() {
    // (from the review of #473, each checked with rustc 1.97: an elided result takes the inputs' one lifetime, so
    // `fn(&u8) -> &u8` is `for<'a> fn(&'a u8) -> &'a u8`, nested fn pointer types binding their own)
    errors_at("trait Tr {}\nimpl Tr for fn(&u8) -> &u8 {}\nimpl Tr for for<'a> fn(&'a u8) -> &'a u8 {}\nfn main() {}\n", &[(3, "(E0119)")], "elided result");
    errors_at("trait Tr {}\nimpl Tr for fn(&u8) -> fn(&u8) -> &u8 {}\nimpl Tr for for<'a> fn(&'a u8) -> for<'b> fn(&'b u8) -> &'b u8 {}\nfn main() {}\n", &[(3, "(E0119)")], "nested");
    errors_at("trait Tr {}\nimpl Tr for fn(&u8) -> &u8 {}\nimpl Tr for for<'a> fn(&'a u8) -> &'static u8 {}\nfn main() {}\n", &[], "a 'static result");
    // (the trait's arguments: impls of other arguments are not one, lifetimes in them left out as coherence does)
    errors_at("trait Tr<X> {}\nimpl Tr<u8> for fn(&u8) {}\nimpl Tr<u16> for fn(&u8) {}\nfn main() {}\n", &[], "trait args differ");
    errors_at("trait Tr<X> {}\nimpl<'a> Tr<&'a u8> for fn(&u8) {}\nimpl<'b> Tr<&'b u8> for fn(&u8) {}\nfn main() {}\n", &[(3, "(E0119)")], "trait args renamed");
    errors_at("trait Tr<X> {}\nimpl<'a> Tr<&'a u8> for fn(&u8) {}\nimpl Tr<&'static u8> for fn(&u8) {}\nfn main() {}\n", &[(3, "(E0119)")], "trait args overlap");
    // (`unsafe` and the ABI are the type's: `extern` alone is `extern "C"`)
    errors_at("trait Tr {}\nimpl Tr for fn(&u8) {}\nimpl Tr for unsafe fn(&u8) {}\nimpl Tr for extern \"C\" fn(&u8) {}\nunsafe trait U {}\nunsafe impl U for unsafe fn(&u8) {}\nunsafe impl U for fn(&u8) {}\nfn main() {}\n", &[], "qualifiers differ");
    errors_at("trait Tr {}\nimpl Tr for extern fn(&u8) {}\nimpl Tr for extern \"C\" fn(&u8) {}\nfn main() {}\n", &[(3, "(E0119)")], "extern is C");
    errors_at("trait Tr {}\nimpl Tr for unsafe fn(&u8) {}\nimpl Tr for for<'a> unsafe fn(&'a u8) {}\nfn main() {}\n", &[(3, "(E0119)")], "unsafe alike");
    // (E0581 in an item of a fn body, at its line)
    errors_at("fn main() {\n    type Bad = for<'a> fn() -> &'a u8;\n}\n", &[(2, "(E0581)")], "local alias");
}

#[test]
fn part65_hidden_adt_lifetimes_in_fn_elision() {
    // (E0106 of a fn pointer type's or an `Fn(..)` bound's elided result where an input writes a struct with a
    // lifetime parameter without it: `&X` of `struct X<'a>` has two elided lifetimes. Each checked with rustc 1.97)
    errors_at("struct X<'a>(&'a ());\nfn c(_f: fn(&X) -> &u8) {}\nfn main() {}\n", &[(2, "missing lifetime specifier (E0106)")], "fn pointer");
    errors_at("struct X<'a>(&'a ());\nstruct S<'a>(&'a dyn Fn(&X) -> &X);\nfn main() {}\n", &[(2, "missing lifetime specifier (E0106)")], "Fn sugar in a field");
    errors_at("struct X<'a>(&'a ());\nfn ok1(_f: fn(&X<'_>) -> &u8) {}\nfn main() {}\n", &[(2, "missing lifetime specifier (E0106)")], "written '_");
    errors_at("struct X<'a>(&'a ());\nfn ok(_f: for<'b> fn(&'b X<'b>) -> &'b u8, _g: &dyn Fn(&u8) -> &u8) {}\nfn main() {}\n", &[], "named");
    errors_at("struct Ref<'a>(&'a ());\nfn ok(_f: fn(Ref) -> &u8) {}\nfn main() {}\n", &[], "one hidden");
}

#[test]
fn part65_adt_fn_pointer_items_and_ambiguous_qpaths() {
    // (E0599 of an item named on a type of the program's with a fn pointer type among its arguments whose impls are
    // for that type with other binders: a path's type is matched invariantly. Each checked with rustc 1.97)
    let b = "struct B<T>(T);\nimpl B<fn(&'static ())> {\n    fn method(self) {}\n}\n";
    errors_at(&format!("{b}fn foo(y: B<fn(&'static ())>) {{\n    B::<for<'a> fn(&'a ())>::method(y);\n}}\nfn main() {{}}\n"), &[(6, "no associated function or constant named `method` found for struct")], "bound against 'static");
    errors_at(&format!("{b}fn foo(y: B<fn(&'static ())>) {{\n    <B<for<'a> fn(&'a ())>>::method(y);\n}}\nfn main() {{}}\n"), &[(6, "(E0599)")], "qualified");
    errors_at(&format!("{b}fn foo(y: B<fn(&'static ())>) {{\n    B::<fn(&'static ())>::method(y);\n}}\nfn main() {{}}\n"), &[], "the impl's type");
    let hb = "struct B<T>(T);\nimpl B<for<'a> fn(&'a ())> {\n    fn method(self) {}\n}\n";
    errors_at(&format!("{hb}fn foo(y: B<fn(&())>) {{\n    B::<fn(&())>::method(y);\n}}\nfn main() {{}}\n"), &[], "bound alike");
    errors_at(&format!("{hb}fn foo<'x>(y: B<fn(&'x ())>) {{\n    B::<fn(&'x ())>::method(y);\n}}\nfn main() {{}}\n"), &[(6, "(E0599)")], "the fn's lifetime against bound");
    errors_at("struct B<T>(T);\nimpl<T> B<T> {\n    fn method(self) {}\n}\nimpl B<fn(&'static ())> {\n    fn other(self) {}\n}\nfn foo(y: B<fn(&())>) {\n    B::<fn(&())>::method(y);\n}\nfn main() {}\n", &[], "a generic impl's");
    errors_at("struct B<T>(T);\ntrait Tr { fn m(self); }\nimpl Tr for B<fn(&'static ())> {\n    fn m(self) {}\n}\nfn foo(y: B<fn(&'static ())>) {\n    B::<for<'a> fn(&'a ())>::m(y);\n}\nfn main() {}\n", &[(7, "(E0599)")], "a trait's");
    // (E0223: an associated type of a reference, a tuple or a generic type's named without a trait)
    errors_at("pub struct Bar<S>(S);\npub trait Foo {}\nimpl<S> Foo for Bar<S> where for<'a> <&'a S>::Item: Foo {}\nfn main() {}\n", &[(3, "ambiguous associated type `Item`")], "a reference's in a where clause");
    errors_at("pub struct Bar<S>(S);\npub trait Foo {}\nimpl<S> Foo for Bar<S> where <Vec<S>>::Item: Foo {}\nfn main() {}\n", &[(3, "(E0223)")], "a generic type's in a where clause");
    errors_at("fn f<S>(_: <Vec<S>>::Item) {}\nfn main() {}\n", &[(1, "(E0223)")], "in a signature");
    errors_at("pub trait Foo {}\nfn f<S: Iterator>(_: <S>::Item) where S::Item: Foo {}\nfn g<S>() where for<'a> &'a S: IntoIterator, for<'a> <&'a S as IntoIterator>::Item: Foo {}\nfn main() {}\n", &[], "a type parameter's, and with the trait");
}

#[test]
fn part65_review_cases() {
    // (from the review of #480, each checked with rustc 1.97)
    let fr = "struct Frame<'a>(&'a ());\n";
    // (a type parameter that takes a struct's name is the parameter's)
    errors_at(&format!("{fr}fn f<Frame>(_: fn(&Frame) -> &u8) {{}}\nfn main() {{}}\n"), &[], "a type parameter of the struct's name");
    // (fn types nested in an `Fn(..)`'s parameters, a `fn (..)` spaced, and the bounds of a fn's parameters)
    errors_at(&format!("{fr}struct Holder<'a>(&'a dyn Fn(fn(&Frame) -> &u8));\nfn main() {{}}\n"), &[(2, "(E0106)")], "nested in Fn sugar");
    errors_at(&format!("{fr}fn f(_: fn (&Frame) -> &u8) {{}}\nfn main() {{}}\n"), &[(2, "(E0106)")], "spaced");
    errors_at(&format!("{fr}fn f<F: Fn(&Frame) -> &u8>(_: F) {{}}\nfn main() {{}}\n"), &[(2, "(E0106)")], "a parameter's bound");
    errors_at(&format!("{fr}fn f<F>(_: F) where F: Fn(&Frame) -> &u8 {{}}\nfn main() {{}}\n"), &[(2, "(E0106)")], "a where clause's bound");
    // (an impl with parameters that has the item may be the path's)
    errors_at("struct B<T>(T);\ntrait Tr { fn method(self); }\nimpl<T> B<T> { fn method(self) {} }\nimpl Tr for B<fn(&'static ())> { fn method(self) {} }\nfn foo(y: B<fn(&())>) {\n    B::<fn(&())>::method(y);\n}\nfn main() {}\n", &[], "a generic inherent impl");
    // (E0223 in a trait object's bound and in a where clause's bounds)
    errors_at("struct S;\nfn f() where Box<dyn Fn(<&'static S>::Item)>: Sized {}\nfn main() {}\n", &[(2, "(E0223)")], "in a trait object");
    errors_at("struct S;\ntrait Marker<X> {}\nfn f<T>() where T: Marker<<&'static S>::Item> {}\nfn main() {}\n", &[(3, "(E0223)")], "in a bound");
    errors_at("struct S;\ntrait Marker<X> {}\ntrait Tr { type Item; }\nimpl Tr for S { type Item = u8; }\nfn f<T>() where T: Marker<<S as Tr>::Item> {}\nfn g<T: Marker<<S as Tr>::Item>>() {}\nfn main() {}\n", &[], "with the trait");
}

#[test]
fn part66_impl_header_projections_and_trait_where_clauses() {
    // (the trait a qualified projection in an impl's header needs, through the program's type aliases too. Each
    // checked with rustc 1.97)
    let tu = "trait ToUnit<'a> {\n    type Unit;\n}\ntrait Overlap<T> {}\n";
    errors_at(&format!("{tu}type Assoc<'a, T> = <T as ToUnit<'a>>::Unit;\nimpl<T> Overlap<T> for T {{}}\nimpl<T> Overlap<for<'a> fn(&'a (), Assoc<'a, T>)> for T {{}}\nfn main() {{}}\n"), &[(7, "the trait bound `T: ToUnit<'a>` is not satisfied (E0277)")], "through an alias");
    errors_at(&format!("{tu}type Assoc<'a, T> = <T as ToUnit<'a>>::Unit;\nimpl<T: for<'b> ToUnit<'b>> Overlap<for<'a> fn(&'a (), Assoc<'a, T>)> for T {{}}\nfn main() {{}}\n"), &[], "an alias with the bound");
    errors_at(&format!("{tu}impl<T> Overlap<for<'a> fn(&'a (), <T as ToUnit<'a>>::Unit)> for T where T: for<'b> ToUnit<'b> {{}}\nfn main() {{}}\n"), &[], "the where clause's");
    errors_at(&format!("{tu}impl<T> Overlap<<T as ToUnit<'static>>::Unit> for T {{}}\nfn main() {{}}\n"), &[(5, "(E0277)")], "a trait's argument");
    errors_at("trait Sup { type Unit; }\ntrait Sub: Sup {}\ntrait Overlap<T> {}\nimpl<T: Sub> Overlap<<T as Sup>::Unit> for T {}\nfn main() {}\n", &[], "by a supertrait");
    // (a trait's where clause on a type with `Self` in it other than `Self`: a bound of the trait must give it)
    let foo = "trait Foo where for<'b> &'b Self: Bar {}\ntrait Bar {}\nimpl Bar for &() {}\nimpl Foo for () {}\n";
    errors_at(&format!("{foo}fn foo<T: Foo>() {{}}\nfn main() {{}}\n"), &[(5, "the trait bound `for<'b> &'b T: Bar` is not satisfied (E0277)")], "a fn's bound");
    errors_at(&format!("{foo}fn foo<T: Foo>() where for<'a> &'a T: Bar {{}}\nfn main() {{}}\n"), &[], "given");
    errors_at(&format!("{foo}struct W<T>(T);\nimpl<T: Foo> W<T> {{}}\nfn main() {{}}\n"), &[(6, "(E0277)")], "an impl's bound");
    errors_at("trait Foo where for<'b> &'b Self: Bar {}\ntrait Bar {}\nimpl<T> Bar for &T {}\nfn foo<T: Foo>() {}\nfn main() {}\n", &[], "a generic impl gives it");
    errors_at("trait Foo: Sized where Vec<Self>: Bar {}\ntrait Bar {}\nimpl Bar for Vec<u8> {}\nfn foo<T>() where T: Foo {}\nfn bar<T>() where T: Foo, Vec<T>: Bar {}\nfn main() {}\n", &[(4, "the trait bound `Vec<T>: Bar` is not satisfied (E0277)")], "a generic type");
    errors_at("trait Foo where Self: Bar {}\ntrait Bar {}\nfn foo<T: Foo>() {}\nfn main() {}\n", &[], "a supertrait");
}

#[test]
fn part66_trait_where_clauses_on_associated_types_are_given() {
    // (a trait's where clause on its own generic associated type is the bound's: associated-type-bounds/
    // nested-gat-projection.rs, checked with rustc 1.97)
    errors_at("trait Trait\nwhere\n    for<'a> Self::Gat<'a>: OtherTrait,\n{\n    type Gat<'a>;\n}\ntrait OtherTrait {}\nfn f<T: Trait>() {}\nfn main() {}\n", &[], "Self::Gat");
}

#[test]
fn part66_bound_argument_types_are_well_formed() {
    // (the types a fn's bounds write under no binder are well-formed at the fn, as rustc checks them; those under a
    // binder (`for<'a>`, or an elided lifetime of `Fn(&X)`) are not. Each checked with rustc 1.97)
    let nb = "trait Bound {}\nstruct NeedsBound<T: Bound>(T);\ntrait Tr<X> {}\n";
    errors_at(&format!("{nb}fn c<T, F: FnOnce(NeedsBound<T>)>(_: T, _: F) {{}}\nfn main() {{}}\n"), &[(4, "the trait bound `T: Bound` is not satisfied (E0277)")], "Fn sugar");
    errors_at(&format!("{nb}fn c<T, F>(_: T, _: F) where F: Fn() -> NeedsBound<T> {{}}\nfn main() {{}}\n"), &[(4, "(E0277)")], "a where clause's result");
    errors_at(&format!("{nb}fn c<T, F: Tr<NeedsBound<T>>>(_: T, _: F) {{}}\nfn main() {{}}\n"), &[(4, "(E0277)")], "a trait's argument");
    errors_at(&format!("{nb}fn c<T: Bound, F: Tr<NeedsBound<T>>>(_: T, _: F) {{}}\nfn main() {{}}\n"), &[], "bounded");
    errors_at(&format!("{nb}fn c<T, F: FnOnce(&NeedsBound<T>)>(_: T, _: F) {{}}\nfn d<T, F: for<'a> Tr<&'a NeedsBound<T>>>(_: T, _: F) {{}}\nfn main() {{}}\n"), &[], "under a binder");
}

#[test]
fn part66_review_cases() {
    // (from the review of #481, each checked with rustc 1.97)
    // (a trait's where clause with the trait's parameters: the bound's arguments in their places; `Self` replaced
    // before the spaces go; a `'static` or the item's own lifetime does not give a binder's)
    errors_at("trait Bar {}\ntrait Foo<A>: Sized where (Self, A): Bar {}\nfn f<T: Foo<u8>>() where (T, u8): Bar {}\nfn main() {}\n", &[], "the trait's arguments");
    errors_at("trait Bar {}\ntrait Foo<A>: Sized where (Self, A): Bar {}\nfn f<T: Foo<u8>>() {}\nfn main() {}\n", &[(3, "the trait bound `(T, u8): Bar` is not satisfied (E0277)")], "the trait's arguments missing");
    errors_at("trait Bar {}\ntrait Foo where for<'a> &'a mut Self: Bar {}\nfn f<T: Foo>() where for<'b> &'b mut T: Bar {}\nfn main() {}\n", &[], "a mutable reference");
    errors_at("trait Bar {}\ntrait Foo where for<'a> &'a Self: Bar {}\nfn f<T: Foo + 'static>() where &'static T: Bar {}\nfn main() {}\n", &[(3, "(E0277)")], "'static for a binder's");
    errors_at("trait Bar {}\ntrait Foo where for<'a> &'a Self: Bar {}\nfn f<'x, T: Foo>() where &'x T: Bar {}\nfn main() {}\n", &[(3, "(E0277)")], "the fn's for a binder's");
    // (`as` and `>::` across lines and tabs)
    errors_at("trait ToUnit<'a> { type Unit; }\ntrait Overlap<T> {}\nimpl<T> Overlap<<T\tas ToUnit<'static>>\n::Unit> for T {}\nfn main() {}\n", &[(3, "(E0277)")], "a header over lines");
    // (E0106: an array's `;` in a result, a where clause on another type than a parameter)
    errors_at("struct Frame<'a>(&'a u8);\nfn f(_: fn() -> ([u8; 1], Frame)) {}\nfn main() {}\n", &[(2, "(E0106)")], "an array in the result");
    errors_at("struct Frame<'a>(&'a u8);\nstruct Wrap<F>(F);\nfn f<F>() where Wrap<F>: Fn(&Frame) -> &Frame {}\nfn main() {}\n", &[(3, "(E0106)")], "a where clause on Wrap<F>");
    // (a bound's binder defers only the types that name its lifetime: `NeedsBound<T>` is checked)
    errors_at("trait Bound {}\nstruct NeedsBound<T: Bound>(T);\ntrait Tr<'a, X> {}\nfn c<T, F: for<'a> Tr<'a, NeedsBound<T>>>(_: T, _: F) {}\nfn main() {}\n", &[(4, "the trait bound `T: Bound` is not satisfied (E0277)")], "under a binder, not naming it");
}

#[test]
fn part67_anonymous_lifetimes_through_projections() {
    // (a fn type's elided result where the inputs' one elided lifetime is written only inside a qualified projection:
    // E0582 of `Fn(..)` sugar, E0581 of a fn pointer type; more elided inputs with one in a projection: E0106. Each
    // checked with rustc 1.97)
    let h = "struct S {}\ntrait T<'a> {\n    type A;\n}\nimpl T<'_> for S {\n    type A = u32;\n}\n";
    errors_at(&format!("{h}fn foo(x: impl Fn(<S as T<'_>>::A) -> <S as T<'_>>::A) {{}}\nfn main() {{}}\n"), &[(8, "binding for associated type `Output` references an anonymous lifetime, which does not appear in the trait input types (E0582)")], "impl Fn");
    errors_at(&format!("{h}fn foo(x: fn(<S as T<'_>>::A) -> <S as T<'_>>::A) {{}}\nfn main() {{}}\n"), &[(8, "return type references an anonymous lifetime, which is not constrained by the fn input types (E0581)")], "fn pointer");
    errors_at(&format!("{h}fn foo(x: impl Fn(<S as T<'_>>::A) -> &u8) {{}}\nfn main() {{}}\n"), &[(8, "(E0582)")], "a reference's");
    errors_at(&format!("{h}fn foo(x: Box<dyn Fn(<S as T<'_>>::A) -> <S as T<'_>>::A>) {{}}\nfn main() {{}}\n"), &[(8, "(E0582)")], "dyn Fn");
    errors_at(&format!("{h}fn foo<F>(x: F) where F: Fn(<S as T<'_>>::A) -> <S as T<'_>>::A {{}}\nfn main() {{}}\n"), &[(8, "(E0582)")], "a where clause");
    errors_at(&format!("{h}fn foo(x: impl Fn(<S as T<'_>>::A, &u8) -> &u8) {{}}\nfn main() {{}}\n"), &[(8, "missing lifetime specifier (E0106)")], "two inputs");
    errors_at(&format!("{h}fn foo(x: impl Fn(&u8) -> <S as T<'_>>::A) {{}}\nfn bar(x: impl for<'a> Fn(<S as T<'a>>::A, &'a u8) -> &'a u8) {{}}\nfn main() {{}}\n"), &[], "constrained");
}

#[test]
fn part67_gat_binding_lifetimes() {
    // (E0261 of a lifetime in a generic associated type's binding's arguments that neither the item's generics nor a
    // `for<..>` declares, the parser leaving the arguments out. Each checked with rustc 1.97)
    let t = "trait X {\n    type Y<'x>;\n}\n";
    errors_at(&format!("{t}fn f(_: Box<dyn for<'a> X<Y<'x> = &'a [u32]>>) {{}}\nfn main() {{}}\n"), &[(4, "use of undeclared lifetime name `'x` (E0261)")], "in a trait object");
    errors_at(&format!("{t}fn f<T>() where T: for<'a> X<Y<'b> = &'a u8> {{}}\nfn main() {{}}\n"), &[(4, "(E0261)")], "in a where clause");
    errors_at(&format!("{t}struct S<T>(T) where T: for<'a> X<Y<'c> = u8>;\nfn main() {{}}\n"), &[(4, "(E0261)")], "in a struct's where clause");
    errors_at(&format!("{t}fn f<'b, T>() where T: for<'a> X<Y<'b> = &'b u8> {{}}\nfn g<T>() where T: for<'a> X<Y<'a> = &'a u8> {{}}\nstruct S<'b, T>(T, &'b u8) where T: for<'a> X<Y<'b> = &'b u8>;\nfn main() {{}}\n"), &[], "declared");
    errors_at("fn f(a: u8, b: char) -> bool { let _g: Box<dyn for<'q> Fn(&'q u8)>; g(a, b < 'c', 1 >= 2) }\nfn g(_: u8, _: bool, _: bool) -> bool { true }\nfn main() {}\n", &[], "a body's comparisons");
}

#[test]
fn part68_named_binder_lifetimes_through_projections() {
    // (a binder's lifetime that the inputs name only inside a qualified projection is no input's: E0582 of `Fn(..)`
    // sugar, E0581 of a fn pointer type. Each checked with rustc 1.97)
    let h = "struct S {}\ntrait T<'a> {\n    type A;\n}\nimpl T<'_> for S {\n    type A = u32;\n}\n";
    errors_at(&format!("{h}fn foo(x: impl for<'a> Fn(<S as T<'a>>::A) -> &'a u8) {{}}\nfn main() {{}}\n"), &[(8, "binding for associated type `Output` references lifetime `'a`, which does not appear in the trait input types (E0582)")], "impl Fn");
    errors_at(&format!("{h}fn foo(x: for<'a> fn(<S as T<'a>>::A) -> &'a u8) {{}}\nfn main() {{}}\n"), &[(8, "return type references lifetime `'a`, which is not constrained by the fn input types (E0581)")], "fn pointer");
    errors_at(&format!("{h}fn foo<F>(f: F) where F: for<'a> Fn(<S as T<'a>>::A) -> <S as T<'a>>::A {{}}\nfn main() {{}}\n"), &[(8, "(E0582)")], "a projection's result");
    errors_at(&format!("{h}fn foo(x: impl for<'a> Fn(<S as T<'a>>::A, &'a u8) -> &'a u8) {{}}\nfn main() {{}}\n"), &[], "a reference constrains it");
}

#[test]
fn part68_where_clauses_on_the_programs_types() {
    // (a free fn's where clause on a type of the program's whose trait has no impl for it: a higher-ranked one at the
    // first call, another at the fn. Each checked with rustc 1.97)
    errors_at("struct Foo;\nfn f()\nwhere\n    for<'a> Foo: From<&'a String>,\n{\n}\nfn main() {\n    f();\n}\n", &[(8, "the trait bound `for<'a> Foo: From<&'a String>` is not satisfied (E0277)")], "From at the call");
    errors_at("struct Foo;\ntrait Tr<X> {}\nfn f()\nwhere\n    for<'a> Foo: Tr<&'a u8>,\n{\n}\nfn g() { let _ = 1; }\nfn main() {\n    g();\n    f();\n}\n", &[(11, "(E0277)")], "a trait of the program's at the call");
    errors_at("struct Foo;\ntrait Tr {}\nfn f() where Foo: Tr {}\nfn main() {}\n", &[(3, "the trait bound `Foo: Tr` is not satisfied (E0277)")], "at the fn");
    errors_at("struct Foo;\ntrait Tr {}\nimpl<T> Tr for T {}\nfn f() where Foo: Tr {}\nfn main() { f(); }\n", &[], "a blanket impl");
    errors_at("struct Foo;\nimpl From<&String> for Foo { fn from(_: &String) -> Foo { Foo } }\nfn f() where for<'a> Foo: From<&'a String> {}\nfn main() { f(); }\n", &[], "an impl");
    errors_at("struct Foo;\nfn f() where for<'a> Foo: From<&'a Foo> {}\nfn main() {}\n", &[], "not called");
    // (from the review of #483: an alias of the type is the type; a call is a call expression, not a string's text)
    errors_at("struct Foo;\ntype Alias = Foo;\nfn f() where Foo: From<Alias> {}\nfn main() { f(); }\n", &[], "From of an alias of the type");
    errors_at("struct Foo;\nfn f() where for<'a> Foo: From<&'a String> {}\nfn main() { let _ = \"f(\"; }\n", &[], "a string's text");
}

#[test]
fn part69_concrete_where_clauses_of_traits_and_structs() {
    // (a trait's or a struct's where clause on a concrete type that no impl can meet (the trait's impls each ask a
    // trait no impl gives): at a bound of the trait, or an impl of the struct. Each checked with rustc 1.97)
    let h = "trait BufferMut {}\nstruct Ctx<D>(D);\ntrait Buf<B> {}\nimpl<B: BufferMut, C> Buf<B> for C {}\n";
    errors_at(&format!("{h}trait Stack where Ctx<()>: for<'a> Buf<&'a ()> {{}}\nfn f<C: Stack>() {{}}\nfn main() {{}}\n"), &[(6, "the trait bound `for<'a> Ctx<()>: Buf<&'a ()>` is not satisfied (E0277)")], "a fn's bound");
    errors_at(&format!("{h}trait Stack where Ctx<()>: for<'a> Buf<&'a ()> {{\n    type D;\n}}\ntrait Timer {{}}\nimpl<C> Timer for C\nwhere\n    C: Stack,\n    // a comment\n{{\n}}\nfn main() {{}}\n"), &[(11, "(E0277)")], "a blanket impl's where clause");
    errors_at(&format!("{h}struct W<C>(C) where Ctx<()>: for<'a> Buf<&'a ()>;\nimpl<C> W<C> {{}}\nfn main() {{}}\n"), &[(6, "(E0277)")], "an impl of the struct");
    errors_at(&format!("{h}trait Stack where Ctx<()>: for<'a> Buf<&'a ()> {{}}\nfn main() {{}}\n"), &[], "not used");
    errors_at("trait BufferMut {}\nimpl BufferMut for &() {}\nstruct Ctx<D>(D);\ntrait Buf<B> {}\nimpl<B: BufferMut, C> Buf<B> for C {}\ntrait Stack where Ctx<()>: for<'a> Buf<&'a ()> {}\nfn f<C: Stack>() {}\nfn main() {}\n", &[], "an impl gives it");
}

#[test]
fn part70_fn_pointer_branches_without_a_common_type() {
    // (a `match`'s arms or an `if`'s branches of fn pointer types that bind their lifetimes differently, the value
    // of a `let` with no type: no least upper bound (E0308). Each checked with rustc 1.97)
    let f = "fn foo(x: fn(&u8, &u8), y: for<'a> fn(&'a u8, &'a u8)) {\n";
    errors_at(&format!("{f}    let z = match 22 {{\n        0 => x,\n        _ => y,\n    }};\n}}\nfn main() {{}}\n"), &[(4, "`match` arms have incompatible types (E0308)")], "match");
    errors_at(&format!("{f}    let z = if true {{ x }} else {{ y }};\n}}\nfn main() {{}}\n"), &[(2, "`if` and `else` have incompatible types (E0308)")], "if");
    errors_at(&format!("{f}    let z: fn(&u8, &u8) = y;\n    let w: for<'a> fn(&'a u8, &'a u8) = x;\n}}\nfn main() {{}}\n"), &[], "subtypes both ways");
    errors_at("fn foo(x: fn(&u8, &u8), y: for<'a, 'b> fn(&'a u8, &'b u8), w: for<'a> fn(&'a u8, &'a u8)) {\n    let z = match 22 {\n        0 => x,\n        _ => y,\n    };\n    let v = match 22 {\n        0 => x as for<'a> fn(&'a u8, &'a u8),\n        _ => w,\n    };\n    let u: fn(&u8, &u8) = if true { x } else { w };\n}\nfn main() {}\n", &[], "one pattern, a cast, a type");
}

#[test]
fn part70_review_cases() {
    // (#485's review: a fn pointer type's elided result is its one input's lifetime (`fn(&u8) -> &u8` is `for<'a>
    // fn(&'a u8) -> &'a u8`); a parameter's name bound again in the body is not the parameter. Each checked with
    // rustc 1.97)
    errors_at("fn foo(x: fn(&u8) -> &u8, y: for<'a> fn(&'a u8) -> &'a u8) {\n    let z = if true { x } else { y };\n}\nfn main() {}\n", &[], "elided result");
    errors_at("fn foo(x: fn(&u8, &u8) -> &'static u8, y: for<'a> fn(&'a u8, &'a u8) -> &'static u8) {\n    let z = if true { x } else { y };\n}\nfn main() {}\n", &[(2, "`if` and `else` have incompatible types (E0308)")], "two inputs");
    errors_at("fn foo(x: fn(&u8, &u8), y: for<'a> fn(&'a u8, &'a u8)) {\n    let x = y;\n    let z = if true { x } else { y };\n}\nfn main() {}\n", &[], "shadowed by a let");
    errors_at("fn foo(x: fn(&u8, &u8), y: for<'a> fn(&'a u8, &'a u8)) {\n    let z = match 1 {\n        0 => { let x = y; x }\n        _ => y,\n    };\n    let v = match Some(y) { Some(x) => x, None => y };\n}\nfn main() {}\n", &[], "shadowed in a block and an arm");
}

#[test]
fn part71_result_types_well_formed_at_the_caller() {
    // (a callee's result type with a struct that bounds a type parameter by 'static: what it requires of the result's
    // regions is the caller's to prove; a fn whose own result type gives the bound is accepted. Each checked with
    // rustc 1.97)
    let s = "struct S<T: 'static>(T);\nfn foo<'a, T>(x: &'a T) -> S<&'a T> { S(x) }\nfn bar<T>(x: T) -> S<T> { S(x) }\n";
    errors_at(&format!("{s}fn main() {{\n    let s = String::new();\n    let _y = foo(&s);\n}}\n"), &[(6, "`s` does not live long enough")], "local");
    errors_at(&format!("{s}fn main() {{\n    let s = String::new();\n    let _y = bar(&s);\n}}\n"), &[(6, "`s` does not live long enough")], "type parameter");
    errors_at(&format!("{s}fn main() {{\n    let _y = foo(&\"hello\".to_string());\n}}\n"), &[(5, "temporary value dropped while borrowed")], "temporary");
    errors_at(
        &format!("{s}static X: u8 = 1;\nfn g1<T: 'static>(x: T) -> S<T> {{ bar(x) }}\nfn g2<T>(x: T) -> S<T> {{ bar(x) }}\nfn g3<'a, T>(x: &'a T) -> S<&'a T> {{ foo(x) }}\nfn main() {{\n    let _a = foo(&X);\n    let _b = foo(&5);\n    let _c = bar(3u8);\n    let _d = bar(\"str\");\n    let _e = g2(1u8);\n    let _f = g1(2u8);\n    let _g = g3(&X);\n}}\n"),
        &[],
        "static and implied",
    );
}

#[test]
fn part71_fn_pointer_binders_through_lets_and_written_type_arguments() {
    // (a local with no type binds the regions its initializer's fn pointer types bind; the type arguments written on a
    // path's type give the impl's parameters their binders. Each checked with rustc 1.97)
    let h = "type One = for<'a> fn(&'a (), &'a ());\ntype Two = for<'a, 'b> fn(&'a (), &'b ());\nstruct Foo<T: 'static> { _p: std::marker::PhantomData<*mut T> }\nimpl<T: 'static> Foo<T> {\n    fn mk() -> Foo<T> { Foo { _p: std::marker::PhantomData } }\n}\n";
    let e = "mismatched types: one type is more general than the other (E0308)";
    errors_at(&format!("{h}fn a(p: Foo<One>) {{\n    let x = p;\n    let _y: Foo<Two> = x;\n}}\nfn main() {{}}\n"), &[(9, e)], "let");
    errors_at(&format!("{h}fn b() {{\n    let x = Foo::<One>::mk();\n    let _y: Foo<Two> = x;\n}}\nfn main() {{}}\n"), &[(9, e)], "written type argument");
    errors_at(
        &format!("{h}fn a(p: Foo<One>, q: Foo<fn(&(), &())>) {{\n    let x = p;\n    let _y: Foo<for<'c> fn(&'c (), &'c ())> = x;\n    let w = q;\n    let _z: Foo<Two> = w;\n    let v = Foo::<Two>::mk();\n    let _u: Foo<fn(&(), &())> = v;\n    let f: One = |_, _| ();\n    let g = f;\n    let _h: Two = g;\n}}\nfn main() {{}}\n"),
        &[],
        "alike",
    );
}

#[test]
fn part71_dyn_any_downcasts_and_unit_for_trait_objects() {
    // (`dyn Any`'s downcast_ref / downcast_mut, the result borrowing the receiver; a `()` where a type with a trait
    // object is expected in a generic fn nothing calls. Each checked with rustc 1.97)
    errors_at("use std::any::Any;\nfn f(a: &dyn Any) -> Option<&u8> { a.downcast_ref::<u8>() }\nfn g(a: &mut (dyn Any + Send)) -> Option<&mut u32> { a.downcast_mut::<u32>() }\nfn h(b: &Box<dyn Any + Send + Sync>) -> bool { b.downcast_ref::<String>().is_some() }\nfn main() {\n    let mut x: Box<dyn Any + Send> = Box::new(3u32);\n    if let Some(v) = g(&mut *x) { *v += 1; }\n    println!(\"{:?} {:?} {}\", f(&7u8), x.downcast_ref::<u32>(), h(&(Box::new(1u8) as Box<dyn Any + Send + Sync>)));\n}\n", &[], "downcasts");
    errors_at("use std::any::Any;\nfn f(a: &dyn Any) -> Option<&'static u8> { a.downcast_ref::<u8>() }\nfn main() {}\n", &[(2, "lifetime may not live long enough")], "result borrows");
    errors_at("use std::any::Any;\nfn main() {\n    let r;\n    {\n        let b: Box<dyn Any> = Box::new(1u8);\n        r = b.downcast_ref::<u8>();\n    }\n    println!(\"{:?}\", r);\n}\n", &[(6, "does not live long enough")], "box dropped");
    errors_at("use std::rc::Rc;\nfn f<T>(x: &dyn Fn(&T)) -> Rc<&dyn Fn(&T)> {\n    let _r = Rc::new(x);\n}\nfn main() {}\n", &[(2, "mismatched types")], "unit for dyn");
    errors_at("trait Empty<T> {}\nfn g<T>() -> Box<dyn Empty<T>> {\n}\nfn main() {}\n", &[(2, "mismatched types")], "unit for dyn trait");
    errors_at("use std::rc::Rc;\nfn a<T>() -> Box<dyn Fn(T)> { Box::new(|_| ()) }\nfn b<T>() -> Box<dyn Fn(T)> { unimplemented!() }\nfn c<T>() -> Box<dyn Fn(T)> { loop {} }\nfn d<T>(x: bool) -> Box<dyn Fn(T)> { if x { return Box::new(|_| ()); } panic!() }\nfn e<T>(x: &dyn Fn(&T)) -> Rc<&dyn Fn(&T)> { Rc::new(x) }\nfn g<T: 'static>(x: Box<dyn Fn(T)>) -> Box<dyn Fn(T)> { let y = x; return y; }\nfn main() { let _ = (a::<u8>, b::<u8>, c::<u8>, d::<u8>, e::<u8>, g::<u8>); }\n", &[], "diverging and coerced");
}

#[test]
fn part71_where_clauses_of_derived_traits_and_binders_of_impl_clauses() {
    // (a fn's where clause of a std trait that the program's struct derives (`where for<'a> S<'a, T>: Clone`): the
    // derived impl asks it of each type argument, surely unmet by a `&mut` or a type of the program's without it; an
    // impl's where clause under a binder (`(): for<'a> Array<'a, Element = ()>`) is read by its body. Each checked
    // with rustc 1.97)
    errors_at("#[derive(Clone, Debug, PartialEq)]\nstruct S<'a, T>(&'a T);\nfn require<T>() where for<'a> S<'a, T>: Clone {}\nfn main() {\n    require::<&'static mut u8>();\n}\n", &[(5, "the trait bound `&mut u8: Clone` is not satisfied")], "derived under a binder");
    errors_at("#[derive(Clone)]\nstruct C<T>(T);\nstruct NoClone;\nfn rc<T>() where C<T>: Clone {}\nfn main() {\n    rc::<NoClone>();\n}\n", &[(6, "the trait bound `NoClone: Clone` is not satisfied")], "a type of the program's");
    errors_at("use std::rc::Rc;\nuse std::collections::HashMap;\n#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]\nstruct S<'a, T>(&'a T);\n#[derive(Clone, Copy, Debug)]\nstruct C<T>(T);\nfn rc<T>() where for<'a> S<'a, T>: Clone {}\nfn rd<T>() where for<'a> S<'a, T>: std::fmt::Debug {}\nfn re<T>() where for<'a> S<'a, T>: PartialEq + Eq + std::hash::Hash {}\nfn rcopy<T>() where C<T>: Copy {}\nfn ro<T>() where for<'a> S<'a, T>: Ord {}\nfn main() {\n    rc::<u8>(); rc::<String>(); rc::<Vec<u8>>(); rc::<&'static u8>(); rc::<(u8, String)>(); rc::<fn(u8)>(); rc::<[u8; 3]>();\n    rc::<Box<u8>>(); rc::<Rc<u8>>(); rc::<Option<String>>(); rc::<HashMap<u8, u8>>(); rc::<&'static str>(); rc::<()>(); rc::<char>();\n    rd::<u8>(); rd::<&'static str>(); rd::<Vec<String>>(); rd::<Option<Box<u8>>>(); rd::<fn(u8) -> u8>();\n    re::<u8>(); re::<String>(); re::<&'static [u8]>(); re::<(u8, bool)>();\n    rcopy::<u8>(); rcopy::<&'static String>(); rcopy::<(u8, char)>(); rcopy::<fn()>();\n    ro::<u8>(); ro::<String>(); ro::<Vec<u8>>();\n}\n", &[], "derived and met");
    errors_at("trait Array<'a> { type Element: 'a; }\ntrait Visit { fn visit() {} }\nimpl<'a> Array<'a> for () { type Element = &'a (); }\nimpl Visit for () where (): for<'a> Array<'a, Element = ()> {}\nfn main() { <() as Visit>::visit(); }\n", &[(5, "is not satisfied")], "impl clause under a binder");
    errors_at("trait Array<'a> { type Element: 'a; }\ntrait Visit { fn visit() {} }\nimpl<'a> Array<'a> for () { type Element = &'a (); }\nimpl Visit for () where (): for<'a> Array<'a, Element = &'a ()> {}\ntrait Tr<'a> {}\nimpl<'a> Tr<'a> for u8 {}\ntrait V2 { fn v() {} }\nimpl V2 for () where u8: for<'a> Tr<'a> {}\nstruct W<T>(T);\nimpl<T> V2 for W<T> where for<'b> &'b T: Clone {}\nfn main() { <() as Visit>::visit(); <() as V2>::v(); <W<u8> as V2>::v(); }\n", &[], "impl clauses under binders met");
}

#[test]
fn part72_closure_and_fn_item_arguments_against_bounds() {
    // (E0631: a closure's annotated parameter against what the prelude's bound gives (`map(|_: (u32, u32)| 45)` on a
    // slice's iterator); two parameters for one type parameter of the bound written as two types; a fn item whose
    // parameter is another kind of reference than the bound's, as the earlier arguments solved it. Each checked with
    // rustc 1.97)
    errors_at("fn main() {\n    let a = [(1u32, 2u32)];\n    a.iter().map(|_: (u32, u32)| 45);\n}\n", &[(3, "type mismatch in closure arguments")], "prelude map");
    errors_at("fn main() {\n    let v = vec![\"a\"];\n    let _n = v.iter().filter(|a: &&str| true).count();\n    let _m = v.into_iter().filter(|a: &str| true).count();\n}\n", &[(3, "type mismatch in closure arguments")], "prelude filter");
    errors_at("fn with_closure<F, A>(_: F) where F: FnOnce(A, A) {}\nfn main() {\n    with_closure(|x: u32, y| {});\n    with_closure(|x, y: i32| {});\n    with_closure(|x: u32, y: i32| {});\n}\n", &[(5, "type mismatch in closure arguments")], "one type parameter twice");
    errors_at("fn takes_imm(x: &isize) {}\nfn takes_mut(x: &mut isize) {}\nfn apply<T, F>(t: T, f: F) where F: FnOnce(T) { f(t) }\nfn main() {\n    apply(&3, takes_imm);\n    apply(&mut 3, takes_mut);\n    apply(&3, takes_mut);\n}\n", &[(7, "type mismatch in function arguments")], "fn item reference");
    errors_at("fn takes_val(x: isize) {}\nfn takes_str(x: &str) {}\nfn takes_imm(x: &isize) {}\nfn apply<T, F>(t: T, f: F) where F: FnOnce(T) { f(t) }\nfn main() {\n    apply(3, takes_val);\n    apply(\"x\", takes_str);\n    apply(&3, takes_imm);\n    let v = [(1u32, 2u32)];\n    let _: Vec<u32> = v.iter().map(|&(a, _): &(u32, u32)| a).collect();\n    let _ = v.iter().map(|x: &(u32, u32)| x.0).count();\n    let mut w = vec![3, 1];\n    w.sort_by(|a: &i32, b: &i32| a.cmp(b));\n    let _ = Some(2u8).map(|x: u8| x + 1);\n}\n", &[], "met");
    // (a closure made before and passed by name, its parameter annotated with another type than the bound gives)
    errors_at("struct W;\nimpl W {\n    fn set(&mut self, f: impl Fn(&mut W) + 'static) { let _ = f; }\n}\nfn main() {\n    let c = |w: W| { let _ = w; };\n    let mut w = W;\n    w.set(c);\n}\n", &[(8, "type mismatch in closure arguments")], "closure by name");
    errors_at("fn call<F: Fn(u8) -> u8>(f: F) -> u8 { f(1) }\nfn callr<F: Fn(&u8) -> u8>(f: F) -> u8 { f(&1) }\nfn callg<T, F: Fn(T) -> T>(t: T, f: F) -> T { f(t) }\nstruct W;\nimpl W { fn set(&mut self, f: impl Fn(&mut W) + 'static) { let _ = f; } }\nfn main() {\n    let c = |x: u8| x + 1; call(c);\n    let d = |x| x + 1; call(d);\n    let e = |x: &u8| *x; callr(e);\n    let g = |x: &u8| *x; let _ = [1u8].iter().map(g).count();\n    let h = |x: u8| x; let _ = Some(3u8).map(h);\n    let k = |x: &u8| *x; let _ = vec![1u8].iter().map(&k).count();\n    let m = |x: String| x; let _ = callg(String::new(), m);\n    let n = |w: &mut W| { let _ = w; }; let mut ww = W; ww.set(n);\n    let p = |a: &u8, b: &u8| a.cmp(b); let mut v = vec![2u8, 1]; v.sort_by(p);\n}\n", &[], "closures by name met");
    // (#487's review: a closure by name with two annotated parameters for one type parameter of the bound)
    errors_at("fn accept<A, F: FnOnce(A, A)>(_: F) {}\nfn main() {\n    let c = |_: u32, _: i32| {};\n    accept(c);\n}\n", &[(4, "type mismatch in closure arguments")], "closure by name, one type parameter twice");
    errors_at("fn accept<A, F: FnOnce(A, A)>(_: F) {}\nfn main() {\n    let c = |_: u32, _| {};\n    accept(c);\n    let d = |_: u8, _: u8| {};\n    accept(d);\n}\n", &[], "closure by name, one type parameter once or alike");
}

#[test]
fn part73_array_receivers_of_slice_methods_and_two_fn_bounds() {
    // (an array's receiver of a slice method (`iter`, `first`, a prelude slice fn) is borrowed by the autoref, and a
    // result that borrows from self holds the loan (E0506, E0597; before 2024 an `impl Trait` of a parameter's array's
    // iterator is E0700); two closure-trait bounds of one parameter with other kinds of references (E0631). Each
    // checked with rustc 1.97 (edition 2015 for E0700))
    errors_at("fn main() {\n    let mut a = [1u32, 2, 3];\n    let it = a.iter();\n    a[0] = 5;\n    let _ = it.count();\n}\n", &[(4, "because it is borrowed")], "iter then assign");
    errors_at("fn main() {\n    let mut a = [1u32, 2, 3];\n    let r = a.first();\n    a[0] = 5;\n    println!(\"{:?}\", r);\n}\n", &[(4, "because it is borrowed")], "first then assign");
    errors_at("fn main() {\n    let r;\n    {\n        let a = [1u32, 2, 3];\n        r = a.first();\n    }\n    println!(\"{:?}\", r);\n}\n", &[(5, "`a` does not live long enough")], "first out of its block");
    errors_at("struct A {\n    x: [u32; 3],\n}\nimpl A {\n    fn values(&self) -> impl Iterator<Item = u32> {\n        self.x.iter().map(|a| *a)\n    }\n}\nfn main() {}\n", &[(6, "captures lifetime that does not appear in bounds (E0700)")], "field's array iterator");
    errors_at("fn head(a: &[u32; 3]) -> impl Iterator<Item = u32> {\n    a.iter().copied()\n}\nfn main() {}\n", &[(2, "captures lifetime that does not appear in bounds (E0700)")], "parameter's array iterator");
    errors_at("fn foo<F: Fn(&char) -> bool + Fn(char) -> bool>(f: F) {}\nfn main() {\n    let v = true;\n    foo(move |x| v);\n}\n", &[(4, "type mismatch in closure arguments")], "two fn bounds");
    errors_at("fn foo<F: Fn(&char) -> bool + FnMut(&char) -> bool>(f: F) -> bool { f(&'a') }\nfn main() {\n    let mut a = [1u32, 2, 3];\n    let n = a.iter().count();\n    a[0] = n as u32;\n    for x in a.iter() { let _ = x; }\n    a[1] = 2;\n    let s: u32 = a.iter().sum();\n    let f = a.first().copied();\n    a[2] = s;\n    let _ = (f, foo(|_| true));\n}\n", &[], "met");
    errors_at("fn main() {\n    let mut lst: [([i32; 10], bool); 10] = [([0; 10], false); 10];\n    lst.sort_by_key(|&(v, _)| v.iter().sum::<i32>());\n    let a = [1u32, 2, 3];\n    let s: u32 = a.iter().sum();\n    let m = a.iter().max().copied();\n    let f = |x: [u8; 2]| x.iter().map(|b| *b as u32).sum::<u32>();\n    let g = |x: [u8; 2]| x.first().copied();\n    println!(\"{:?} {} {:?} {} {:?}\", lst, s, m, f([1, 2]), g([3, 4]));\n}\n", &[], "arrays in closures");
}

#[test]
fn part74_projection_self_types_and_receivers_of_impls_for_primitives() {
    // (a parameter's projection whose trait's impls all bound their self type by 'static (`<&'a u8 as Tr>::Ty` with
    // `impl<T: 'static> Tr for T`) asks 'a: 'static of each call (E0597); a `&self` / `&mut self` method of an impl
    // for a primitive, a tuple or `()` returns a borrow of its receiver, called as a method or through the trait's
    // path. Each checked with rustc 1.97)
    errors_at("trait Tr { type Ty; }\nimpl<T: 'static> Tr for T { type Ty = &'static T; }\nfn test<'a>(x: &'a u8, _wf: <&'a u8 as Tr>::Ty) -> &'static u8 { x }\nfn main() {\n    let x: u8 = 3;\n    let _: &'static u8 = test(&x, &&3);\n}\n", &[(6, "`x` does not live long enough")], "projection asks 'static of its self type");
    errors_at("trait Tr { type Ty; }\nimpl<T: 'static> Tr for T { type Ty = &'static T; }\nfn test<'a>(x: &'a u8, _wf: <&'a u8 as Tr>::Ty) -> &'static u8 { x }\nstatic Y: &u8 = &3;\nfn main() {\n    let x: u8 = 3;\n    let _: &'static u8 = test(&x, &Y);\n}\n", &[(7, "`x` does not live long enough")], "projection with a static's reference");
    errors_at("trait Tr { type Ty; }\nimpl<T: 'static> Tr for T { type Ty = &'static T; }\nfn test<'a>(x: &'a u8, _wf: <&'a u8 as Tr>::Ty) -> &'static u8 { x }\nfn main() { let _: &'static u8 = test(&3, &&3); }\n", &[], "promoted arguments");
    errors_at("trait Tr { type Ty; }\nimpl<T> Tr for T { type Ty = u8; }\ntrait Tr2 { type Ty; }\nimpl Tr2 for &u16 { type Ty = u8; }\ntrait Tr3 { type Ty; }\nimpl<T: Clone> Tr3 for T { type Ty = u8; }\nfn t1<'a>(x: &'a u8, _wf: <&'a u8 as Tr>::Ty) -> u8 { *x }\nfn t2<'a>(x: &'a u16, _wf: <&'a u16 as Tr2>::Ty) -> u16 { *x }\nfn t3<'a>(x: &'a u8, _wf: <&'a u8 as Tr3>::Ty) -> u8 { *x }\nfn main() {\n    let x: u8 = 3;\n    let y: u16 = 4;\n    let _ = t1(&x, 0);\n    let _ = t2(&y, 0);\n    let _ = t3(&x, 0);\n}\n", &[], "impls that ask no 'static");
    errors_at("pub trait X {\n    type Y<'a> where Self: 'a;\n    fn m(&self) -> Self::Y<'_>;\n}\nimpl X for () {\n    type Y<'a> = &'a ();\n    fn m(&self) -> Self::Y<'_> {\n        self\n    }\n}\nfn h(x: &()) -> &'static () {\n    x.m()\n}\nfn main() {}\n", &[(12, "lifetime may not live long enough")], "GAT result of an impl for ()");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nimpl X for (u8, u8) { fn m(&self) -> &u8 { &self.0 } }\nfn h(x: &u8) -> &'static u8 { x.m() }\nfn k(x: &(u8, u8)) -> &'static u8 { x.m() }\nfn main() {}\n", &[(4, "lifetime may not live long enough"), (5, "lifetime may not live long enough")], "impls for u8 and a tuple");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nfn a() -> &'static u8 { let v = 1u8; v.m() }\nfn b(x: &&u8) -> &'static u8 { x.m() }\nfn c<'a>(x: &'a &'static u8) -> &'static u8 { x.m() }\nfn d(x: &'static u8) -> &'static u8 { x.m() }\nfn e(x: &mut u8) -> &'static u8 { x.m() }\nfn f<'a>(x: &'a &'static mut u8) -> &'a u8 { x.m() }\nfn main() {}\n", &[(3, "cannot return value referencing local variable `v`"), (4, "lifetime may not live long enough"), (7, "lifetime may not live long enough")], "receivers of an impl for u8");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nimpl X for (u8, u8) { fn m(&self) -> &u8 { &self.0 } }\nfn h(x: &u8) -> &'static u8 { X::m(x) }\nfn h2(x: &u8) -> &'static u8 { let y = x.m(); y }\nfn main() {}\n", &[(4, "lifetime may not live long enough"), (5, "lifetime may not live long enough")], "the trait's path and a let");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nfn h(x: &u8) -> &'static u8 { X::m(x) }\nfn h3(x: &u8) -> &'static u8 { <u8 as X>::m(x) }\nfn main() {}\n", &[(3, "lifetime may not live long enough"), (4, "lifetime may not live long enough")], "the trait's path and a qualified path");
    errors_at("trait X { fn m(&mut self) -> &mut u8; }\nimpl X for u8 { fn m(&mut self) -> &mut u8 { self } }\nfn h(x: &mut u8) -> &'static mut u8 { x.m() }\nfn k() -> &'static mut u8 { let mut v = 1u8; v.m() }\nfn main() {}\n", &[(3, "lifetime may not live long enough"), (4, "cannot return value referencing local variable `v`")], "&mut self of an impl for u8");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nfn a<'a>(x: &'a u8) -> &'a u8 { x.m() }\nfn b(x: &u8) -> &u8 { x.m() }\nfn d() -> u8 { let v = 1u8; *v.m() }\nfn e(v: Vec<u8>) -> u8 { *v[0].m() }\nfn main() { let s = String::new(); let _ = s.len(); }\n", &[], "borrows that live long enough");
}

#[test]
fn part74_review_cases() {
    // (each accepted by rustc 1.97)
    errors_at("type Erased<'a> = ();\ntrait Tr { type Ty; }\nimpl<T: 'static> Tr for T { type Ty = (); }\nfn take<'a>(_: &'a u8, _: <Erased<'a> as Tr>::Ty) {}\nfn main() { let x = 1u8; take(&x, ()); }\n", &[], "an alias that erases the lifetime");
    errors_at("trait Tr<X> { type Ty; }\nimpl<T: 'static> Tr<u8> for T { type Ty = (); }\nimpl<'a> Tr<u16> for &'a u8 { type Ty = (); }\nfn take<'a>(_: &'a u8, _: <&'a u8 as Tr<u16>>::Ty) {}\nfn main() { let x = 1u8; take(&x, ()); }\n", &[], "an impl for a reference too");
    errors_at("trait X { fn m(&self) -> &'static u8; }\nimpl X for u8 {\n    fn m(&self) -> &'static u8 { &3 }\n}\nfn id(x: &u8) -> &u8 { x }\nfn h(x: &u8) -> &'static u8 { id(x).m() }\nfn main() {}\n", &[], "a 'static result of a method of an impl for u8 on a call's value");
    errors_at("trait X { fn m(self) -> &'static u8; }\nimpl X for &u8 { fn m(self) -> &'static u8 { &3 } }\nfn id(x: &u8) -> &u8 { x }\nfn h(x: &u8) -> &'static u8 { id(x).m() }\nfn main() {}\n", &[], "a 'static result of a method of an impl for &u8 on a call's value");
}

#[test]
fn part75_unsized_elements_under_binders_mut_self_loans_and_fn_pointer_projections() {
    // (an unsized element of a slice or an array inside a fn pointer type or a trait object's `Fn(..)` sugar, which
    // rustc checks where it names no region of the binder (E0277); the loan of the `&mut self` receiver of a method of
    // an impl for a primitive, reached through `&mut` references (E0499); a qualified path's fn pointer self type that
    // the program's impls give the trait only with other binders. Each checked with rustc 1.97)
    errors_at("fn f(_: for<'a> fn(&'a [str])) {}\nfn main() {}\n", &[(1, "the size for values of type `str` cannot be known at compilation time (E0277)")], "str under a binder");
    errors_at("fn f(_: Box<dyn Fn(&[[u8]])>) {}\nfn main() {}\n", &[(1, "cannot be known at compilation time (E0277)")], "a slice of slices in Fn sugar");
    errors_at("fn g(_: &dyn Fn([u8; 2]) -> [str; 1]) {}\nfn main() {}\n", &[(1, "the size for values of type `str` cannot be known at compilation time (E0277)")], "an array of str in Fn sugar's result");
    errors_at("fn g(_: fn(&[dyn Send])) {}\nfn h(_: Box<fn(&[[&u8]])>) {}\nfn k(_: fn(&mut [&dyn Send])) {}\nfn i(_: impl Fn(&[str])) {}\ntype A = fn(&[str]);\nfn main() {}\n", &[], "elements that name the binder's region, an impl Trait's bound, an alias");
    errors_at("trait X { fn static_mut(&'static mut self) -> &'static mut u8; }\nimpl X for u8 { fn static_mut(&'static mut self) -> &'static mut u8 { self } }\nfn repeat(x: &'static mut u8) {\n    x.static_mut();\n    x.static_mut();\n}\nfn main() {}\n", &[(5, "cannot use `*x` because it was mutably borrowed")], "&'static mut self twice");
    errors_at("trait X { fn m(&mut self) -> &mut u8; fn n(&mut self, v: u8); }\nimpl X for u8 { fn m(&mut self) -> &mut u8 { self } fn n(&mut self, v: u8) { *self = v; } }\nfn f(x: &mut u8) { let p = x.m(); x.n(1); *p = 2; }\nfn main() {}\n", &[(3, "cannot use `*x` because it was mutably borrowed")], "through a &mut");
    errors_at("trait X { fn m(&mut self) -> &mut u8; fn n(&mut self, v: u8); }\nimpl X for u8 { fn m(&mut self) -> &mut u8 { self } fn n(&mut self, v: u8) { *self = v; } }\nfn g(x: &mut &mut u8) { let p = x.m(); x.n(1); *p = 2; }\nfn main() {}\n", &[(3, "cannot use `**x` because it was mutably borrowed")], "through two &mut");
    errors_at("trait X { fn m(&mut self) -> &mut u8; fn n(&mut self, v: u8); }\nimpl X for u8 { fn m(&mut self) -> &mut u8 { self } fn n(&mut self, v: u8) { *self = v; } }\nstruct W<'a>(&'a mut u8);\nfn w(s: &mut W) { let p = s.0.m(); s.0.n(2); *p = 1; }\nfn main() {}\n", &[(4, "cannot use `*s.0` because it was mutably borrowed")], "through a field");
    errors_at("trait X { fn m(&mut self) -> &mut u8; fn n(&mut self, v: u8); }\nimpl X for u8 { fn m(&mut self) -> &mut u8 { self } fn n(&mut self, v: u8) { *self = v; } }\nfn d2<'a>(x: &mut &'a mut u8) -> &'a mut u8 { x.m() }\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "through a shorter &mut");
    errors_at("trait X { fn m(&mut self) -> &mut u8; fn n(&mut self, v: u8); }\nimpl X for u8 { fn m(&mut self) -> &mut u8 { self } fn n(&mut self, v: u8) { *self = v; } }\nfn a(x: &mut u8) { let p = x.m(); *p = 1; let q = x.m(); *q = 2; }\nfn b(x: &mut u8) { x.n(*x); }\nfn c(x: &mut &mut u8) { let p = x.m(); *p = 1; x.n(3); }\nfn e(mut v: u8) { v.n(v); }\nfn h<'a>(x: &'a mut &'a mut u8) -> &'a mut u8 { x.m() }\nfn k(x: &mut u8) -> &mut u8 { let p = x.m(); p }\nfn l(x: &mut u8) { for _ in 0..3 { x.n(1); } let r = &mut *x; r.n(2); x.n(3); }\nstruct W<'a>(&'a mut u8);\nfn w(s: &mut W) { let p = s.0.m(); *p = 1; s.0.n(2); }\nfn main() {}\n", &[], "loans that end in time");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nfn h(x: &&mut u8) -> &'static u8 { x.m() }\nfn k(x: &mut &mut u8) -> &'static u8 { x.m() }\nfn main() {}\n", &[(3, "lifetime may not live long enough"), (4, "lifetime may not live long enough")], "&self through references to &mut");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nfn a(x: &mut u8) { let p = x.m(); *x = 1; let _ = p; }\nfn main() {}\n", &[(3, "cannot assign to `*x` because it is borrowed")], "&self of a &mut, then a write");
    errors_at("trait X { fn m(&self) -> &u8; }\nimpl X for u8 { fn m(&self) -> &u8 { self } }\nfn a(x: &mut u8) { let p = x.m(); let q = x.m(); let _ = (p, q); *x = 1; }\nfn c<'a>(x: &'a mut &mut u8) -> &'a u8 { x.m() }\nfn d(x: &&mut u8) -> u8 { let p = x.m(); *p }\nfn main() {}\n", &[], "&self loans that end in time");
    errors_at("trait Trait { type Assoc; }\nimpl Trait for fn(&()) { type Assoc = (); }\nfn g<'a>(_: <fn(&'a ()) as Trait>::Assoc) {}\nfn main() {}\n", &[(3, "implementation of `Trait` is not general enough")], "a fn's lifetime");
    errors_at("trait Trait { type Assoc; }\nimpl Trait for fn(&()) { type Assoc = (); }\nfn f(_: for<'a> fn(<fn(&'a ()) as Trait>::Assoc)) {}\nfn main() {}\n", &[(3, "implementation of `Trait` is not general enough")], "an enclosing binder's lifetime");
    errors_at("trait Trait { type Assoc; }\nimpl Trait for fn(&'static u8) { type Assoc = (); }\nfn b(_: <fn(&u8) as Trait>::Assoc) {}\nfn main() {}\n", &[(3, "implementation of `Trait` is not general enough")], "an impl for 'static");
    errors_at("trait Trait { type Assoc; }\nimpl<'x> Trait for fn(&'x u16, &'x u16) { type Assoc = (); }\nfn c(_: <fn(&u16, &u16) as Trait>::Assoc) {}\nfn main() {}\n", &[(3, "implementation of `Trait` is not general enough")], "an impl's parameter");
    errors_at("trait Trait { type Assoc; }\nimpl Trait for fn(&()) { type Assoc = (); }\nimpl Trait for fn(&'static u8) { type Assoc = (); }\nimpl<'x> Trait for fn(&'x u16, &'x u16) { type Assoc = (); }\nfn a(_: <fn(&()) as Trait>::Assoc) {}\nfn b(_: <fn(&'static u8) as Trait>::Assoc) {}\nfn c<'q>(_: <fn(&'q u16, &'q u16) as Trait>::Assoc) {}\nfn d(_: for<'q> fn(<fn(&'q u16, &'q u16) as Trait>::Assoc)) {}\nfn main() {}\n", &[], "impls that bind as the types do");
}

#[test]
fn part75_review_cases() {
    // (each checked with rustc 1.97)
    errors_at("trait Tr<X> { type A; }\nimpl Tr<u8> for fn(&()) { type A = (); }\nimpl<T> Tr<u16> for T { type A = (); }\nfn take<'a>(_: <fn(&'a ()) as Tr<u16>>::A) {}\nfn main() {}\n", &[], "a blanket impl for the projection's trait arguments");
    errors_at("trait Tr<X> { type A; }\nimpl Tr<u8> for fn(&()) { type A = (); }\nimpl<'x> Tr<u16> for fn(&'x ()) { type A = (); }\nfn take<'a>(_: <fn(&'a ()) as Tr<u16>>::A) {}\nfn take2<'a>(_: <fn(&'a ()) as Tr<u8>>::A) {}\nfn main() {}\n", &[(5, "implementation of `Tr` is not general enough")], "impls told apart by their trait arguments");
    errors_at("struct W<T: ?Sized>(T);\nfn take(_: fn(&[W<str>])) {}\nfn main() {}\n", &[(2, "cannot be known at compilation time (E0277)")], "a generic struct of str under a binder");
    errors_at("fn take(_: &dyn Iterator<Item = fn(&[str])>) {}\nfn main() {}\n", &[(1, "the size for values of type `str` cannot be known at compilation time (E0277)")], "an associated type binding of a trait object");
}

#[test]
fn part76_implied_bounds_of_normalized_impl_headers() {
    // (an impl's implied bounds come from its header with each projection normalized: `<&'a &'b () as GoodBye>::Forget`
    // with `type Forget = ();` implies nothing, so `type Assoc = &'a &'b ();` is E0491. Each checked with rustc 1.97)
    errors_at("struct Foo<T>(T);\ntrait GoodBye { type Forget; }\nimpl<T> GoodBye for T { type Forget = (); }\ntrait NeedsWf<'a, 'b> { type Assoc; }\nimpl<'a, 'b> NeedsWf<'a, 'b> for Foo<<&'a &'b () as GoodBye>::Forget> {\n    type Assoc = &'a &'b ();\n}\nfn main() {}\n", &[(6, "reference has a longer lifetime than the data it references (E0491)")], "a projection in the self type");
    errors_at("struct Foo<T>(T);\ntrait GoodBye { type Forget; }\nimpl<T> GoodBye for T { type Forget = (); }\ntrait NeedsWf<'a, 'b> { type Assoc; }\nimpl<'a, 'b> NeedsWf<'a, 'b> for Foo<<&'a &'b () as GoodBye>::Forget> { type Assoc = &'b &'a (); }\nfn main() {}\n", &[(5, "reference has a longer lifetime than the data it references (E0491)")], "the other way");
    errors_at("struct Foo<T>(T);\ntrait GoodBye { type Forget; }\nimpl<T> GoodBye for T { type Forget = (); }\ntrait NeedsT<'a, 'b, X> { type Assoc; }\nimpl<'a, 'b> NeedsT<'a, 'b, <&'a &'b () as GoodBye>::Forget> for Foo<()> { type Assoc = &'a &'b (); }\nfn main() {}\n", &[(5, "reference has a longer lifetime than the data it references (E0491)")], "a projection in the trait's arguments");
    errors_at("struct Foo<T>(T);\ntrait GoodBye { type Forget; }\nimpl<T> GoodBye for T { type Forget = (); }\ntrait NeedsWf<'a, 'b> { type Assoc; }\nimpl<'a, 'b> NeedsWf<'a, 'b> for Foo<(<&'a &'b () as GoodBye>::Forget, &'a &'b ())> { type Assoc = &'a &'b (); }\nfn main() {}\n", &[], "implied by another type of the header");
    errors_at("struct Foo<T>(T);\ntrait GoodBye { type Forget; }\nimpl<T> GoodBye for T { type Forget = (); }\ntrait NeedsWf<'a, 'b> { type Assoc; }\nimpl<'a, 'b> NeedsWf<'a, 'b> for Foo<<&'a &'b () as GoodBye>::Forget> { type Assoc = (&'a (), &'b ()); }\nstruct Bar<'a, 'b>(&'a &'b ());\nimpl<'a, 'b> NeedsWf<'a, 'b> for Bar<'a, 'b> { type Assoc = &'a &'b (); }\nfn main() {}\n", &[], "no reference to a reference, or a header without projections");
}

#[test]
fn part76_review_cases() {
    // (each checked with rustc 1.97)
    errors_at("struct Foo<T>(T);\ntrait GoodBye { type Forget; }\nimpl<T> GoodBye for T { type Forget = (); }\ntrait NeedsWf<'a, 'b> { type Assoc; }\nimpl<'a, 'b> NeedsWf<'a, 'b> for Foo<<&'a &'b () as GoodBye> :: Forget> { type Assoc = &'a &'b (); }\nfn main() {}\n", &[(5, "reference has a longer lifetime than the data it references (E0491)")], "a projection written with spaces");
    errors_at("struct Foo<T>(T);\ntrait GoodBye { type Forget; }\nimpl<T> GoodBye for T { type Forget = (); }\ntrait NeedsWf<'a, 'b> { type Assoc where 'b: 'a; }\nimpl<'a, 'b> NeedsWf<'a, 'b> for Foo<<&'a &'b () as GoodBye>::Forget> { type Assoc = &'a &'b () where 'b: 'a; }\nfn main() {}\n", &[], "an associated type's own where clause");
}

#[test]
fn part77_dyn_coercions_of_placeholders_and_static_captures() {
    // (a generic fn whose type parameters have only the bounds written on them: `Box::new(Wrapper(p))` as a `Box<dyn
    // Wrap>` needs `P: Process` of the impl's where clause (E0277); a closure's capture of a type parameter the fn
    // bounds by 'static is 'static there too. Each checked with rustc 1.97)
    errors_at("trait Wrap { fn foo(&self); }\nstruct Wrapper<P>(P);\nimpl<P> Wrap for Wrapper<P> where P: Process { fn foo(&self) {} }\npub trait Process { fn bar(&self); }\nimpl Process for u8 { fn bar(&self) {} }\nfn f<P>(p: P) { let _: Box<dyn Wrap> = Box::new(Wrapper(p)); }\nfn main() {}\n", &[(6, "the trait bound `Wrapper<P>: Wrap` is not satisfied (E0277)")], "an unbounded parameter");
    errors_at("trait Wrap { fn foo(&self); }\nstruct Wrapper<P>(P);\nimpl<P> Wrap for Wrapper<P> where P: Process { fn foo(&self) {} }\npub trait Process { fn bar(&self); }\nimpl Process for u8 { fn bar(&self) {} }\ntrait Sub: Process {}\nfn a<P: Process + 'static>(p: P) { let _: Box<dyn Wrap + 'static> = Box::new(Wrapper(p)); }\nfn b<P: Sub + 'static>(p: P) { let _: Box<dyn Wrap + 'static> = Box::new(Wrapper(p)); }\nfn c<P: 'static>(p: P) where P: Process { let _: Box<dyn Wrap + 'static> = Box::new(Wrapper(p)); }\nstruct S<P>(P);\nimpl<P: Process + 'static> S<P> { fn g(p: P) -> Box<dyn Wrap + 'static> { Box::new(Wrapper(p)) } }\nimpl<P: 'static> S<P> where P: Process { fn h(p: P) -> Box<dyn Wrap + 'static> { Box::new(Wrapper(p)) } }\nfn main() {}\n", &[], "bounds that give it");
    errors_at("trait Wrap {}\nstruct Wrapper<P>(P);\nimpl<P> Wrap for Wrapper<P> {}\nfn e<P: 'static>(p: P) -> Box<dyn Wrap + 'static> { let f = move || Box::new(Wrapper(p)) as Box<dyn Wrap + 'static>; f() }\nfn e2<P>(p: P) -> Box<dyn Wrap + 'static> where P: 'static { let f = move || Box::new(Wrapper(p)) as Box<dyn Wrap + 'static>; f() }\nfn g<'a, P: 'a>(p: P) -> Box<dyn Wrap + 'a> { let f = move || Box::new(Wrapper(p)) as Box<dyn Wrap + 'a>; f() }\nfn main() {}\n", &[], "captures of 'static parameters");
    errors_at("trait Wrap {}\nstruct Wrapper<P>(P);\nimpl<P> Wrap for Wrapper<P> {}\nfn e<P>(p: P) -> Box<dyn Wrap + 'static> { let f = move || Box::new(Wrapper(p)) as Box<dyn Wrap + 'static>; f() }\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "a capture of a parameter with no bound");
}

#[test]
fn part78_holes_of_fn_pointer_annotations() {
    // (a `let`'s fn pointer type with holes, `fn(u32) -> _`: its parameters and result are what the uses give, as a
    // `let`'s `Option<_>` is. Each checked with rustc 1.97)
    errors_at("fn make<T>() -> T { panic!() }\nfn main() {\n    let x: fn(u32) -> _ = make();\n    let y: u8 = x(22);\n    let _ = y;\n}\n", &[], "the result from a use");
    errors_at("fn make<T>() -> T { panic!() }\nfn main() {\n    let x: fn(&u32) -> _ = make();\n    let y: &'static u32 = x(&22);\n    let _ = y;\n}\n", &[], "a reference result");
    errors_at("fn make<T>() -> T { panic!() }\nfn take<T>(x: T) {}\nfn main() {\n    let x: for<'a> fn(&'a u32) -> _ = make();\n    let y: &'static u32 = x(&22);\n    take::<for<'b> fn(&'b u32) -> &'b u32>(x);\n}\n", &[], "higher-ranked/subtype/return-static.rs");
    errors_at("fn id(v: u32) -> u8 { v as u8 }\nfn main() {\n    let x: fn(_) -> _ = id;\n    let y: u8 = x(22);\n    let g: fn(_, _) -> _ = |a: u8, b: u8| a + b;\n    let _ = (y, g(1, 2));\n}\n", &[], "a fn item and a closure");
    errors_at("fn make<T>() -> T { panic!() }\nfn main() {\n    let x: fn(u32) -> _ = make();\n    let y: u8 = x(22);\n    let z: u16 = x(1);\n    let _ = (y, z);\n}\n", &[(5, "mismatched types")], "two uses that disagree");
    errors_at("fn make<T>() -> T { panic!() }\nfn main() {\n    let x: fn(u32) -> _ = make();\n}\n", &[(3, "cannot infer type parameter `T`")], "no use");
}

#[test]
fn part79_integer_literals_through_reference_where_clauses_and_deep_reference_receivers() {
    // (an integer literal passed where a where clause bounds a reference to the parameter, and receivers under more
    // references than an impl for `&X` takes. Each checked with rustc 1.97)
    errors_at("trait Bar<'a> { fn bar(&self); }\nimpl<'a, 'b> Bar<'b> for &'a u32 { fn bar(&self) {} }\nfn foo1<T>(x: &T) where for<'a, 'b> &'a T: Bar<'b> { x.bar() }\nfn main() {\n    let x = 42;\n    foo1(&x);\n}\n", &[], "self/where-for-self.rs: the one integer type whose reference has the impl");
    errors_at("trait Bar<'a> { fn bar(&self); }\nimpl<'a, 'b> Bar<'b> for &'a u32 { fn bar(&self) {} }\nimpl<'a, 'b> Bar<'b> for &'a u64 { fn bar(&self) {} }\nfn foo1<T>(x: &T) where for<'a, 'b> &'a T: Bar<'b> { x.bar() }\nfn main() {\n    let x = 42;\n    foo1(&x);\n}\n", &[(7, "the trait bound")], "two integer types: the i32 default, which has none");
    errors_at("trait Bar<'a> { fn bar(&self); }\nimpl<'a, 'b> Bar<'b> for &'a mut u8 { fn bar(&self) {} }\nfn foo1<T>(x: &mut T) where for<'a, 'b> &'a mut T: Bar<'b> {}\nfn main() {\n    let mut x = 42;\n    foo1(&mut x);\n    let y: u8 = x;\n    let _ = y;\n}\n", &[], "a `&mut` where clause");
    errors_at("trait T { fn f(&self) -> u32; }\nimpl<'a> T for &'a u32 { fn f(&self) -> u32 { **self } }\nfn main() {\n    let v = 42u32;\n    let x: &u32 = &v;\n    let y = &x;\n    let _ = ((&x).f(), y.f(), (&y).f());\n}\n", &[], "`&&u32` and `&&&u32` receivers of `impl T for &u32`");
    errors_at("struct S;\ntrait T { fn g(self) -> u32; }\nimpl<'a> T for &'a S { fn g(self) -> u32 { 3 } }\nfn main() {\n    let v = S;\n    let x = &v;\n    let _ = ((&x).g(), (&&x).g());\n}\n", &[], "a `self` method of `impl T for &S` at `&&S`");
    errors_at("struct S;\ntrait T { fn g(self) -> u32; }\nimpl<'a> T for &'a mut S { fn g(self) -> u32 { 3 } }\nfn main() {\n    let mut v = S;\n    let x = &mut v;\n    let _ = (&x).g();\n}\n", &[(7, "cannot borrow data in a `&` reference as mutable")], "a `self` method of `impl T for &mut S` at `&&mut S`: its reborrow through a shared reference (E0596)");
    // (a closure whose result holds no reference: what it captures by reference reaches only the values that may hold
    // the closure, not a `Vec<&str>` collected from the chain)
    let names = "struct Item { name: String }\nfn names(v: &[Item], prefix: String) -> Vec<&str> {\n    v.iter().filter(|i| i.name.starts_with(&prefix)).map(|i| i.name.as_str()).collect()\n}\nfn main() {}\n";
    errors_at(names, &[], "a filter's capture, the chain collected and returned");
    errors_at("fn h(v: &[String]) -> Vec<&String> {\n    let local = String::from(\"x\");\n    let r: Vec<&String> = v.iter().filter(|s| s.len() > local.len()).collect();\n    drop(local);\n    r\n}\nfn main() {}\n", &[], "collected into a local, the capture dropped before it is returned");
    errors_at("fn g<'a>(v: &'a [u32], k: u32) -> impl Iterator<Item = &'a u32> + 'a {\n    v.iter().filter(|x| **x == k)\n}\nfn main() {}\n", &[(2, "closure may outlive the current function")], "the adapter itself returned: it holds the closure (E0373)");
    errors_at("fn h(v: &[String]) -> Vec<String> {\n    let local = String::from(\"x\");\n    let it = v.iter().filter(|s| s.len() > local.len());\n    drop(local);\n    it.cloned().collect()\n}\nfn main() {}\n", &[(4, "cannot move out of `local` because it is borrowed")], "the adapter used after the capture moved (E0505)");
    // (a closure whose results are literals: a `&'static str` borrows nothing it captures)
    errors_at("fn label(v: Option<u32>, threshold: u32) -> Option<&'static str> {\n    v.map(|x| if x > threshold { \"big\" } else { \"small\" })\n}\nfn labels(v: &[u32], threshold: u32) -> Vec<&'static str> {\n    v.iter().map(|&x| if x > threshold { \"big\" } else { \"small\" }).collect()\n}\nfn main() {}\n", &[], "literal results of closures that capture a parameter");
    errors_at("fn keep<'a>(v: Option<u32>, s: String) -> Option<&'a String> {\n    v.map(|_| &s)\n}\nfn keep2<'a>(v: Option<u32>, s: &'a String, t: String) -> Option<&'a str> {\n    v.map(|x| if x > 0 { s.as_str() } else { \"none\" }).filter(|r| r.len() < t.len())\n}\nfn main() {}\n", &[(2, "closure may outlive the current function")], "a result that is the capture itself (E0373), beside a filter's capture");
}

#[test]
fn part80_static_from_supertraits_and_trait_object_arguments() {
    // (a type argument the callee needs 'static of: by its `T: 'static`, or by a bound whose trait asks 'static of its
    // `Self` (`trait Animal<X>: 'static`), and the lifetimes a trait object written as the argument names in its
    // trait's arguments. Each checked with rustc 1.97)
    errors_at("trait Animal<X>: 'static {}\nfn baz<T: 'static + ?Sized>() {}\nfn foo<Y: Animal<X> + ?Sized, X>() {}\nfn b1<'a>(_arg: &'a i32) {\n    baz::<&'a i32>();\n}\nfn b2<'a>(_arg: &'a i32) {\n    baz::<dyn Animal<&'a i32>>();\n}\nfn b3<'a>(_arg: &'a i32) {\n    foo::<dyn Animal<&'a i32>, &'a i32>();\n}\nfn main() {}\n", &[(5, "lifetime may not live long enough"), (8, "lifetime may not live long enough"), (11, "lifetime may not live long enough")], "traits/object/issue-44454-1.rs and its parts");
    errors_at("trait Animal<X>: 'static {}\nfn foo<Y: Animal<X> + ?Sized, X>() {}\nfn g<'a>(x: &'a u8) { foo::<dyn Animal<&'a u8>, &'a u8>(); let _ = x; }\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "a `'static` supertrait at a call of a function's lifetime");
    errors_at("use std::any::Any;\ntrait Animal<X>: 'static {}\ntrait Pet<X>: Animal<X> {}\nfn foo<Y: Animal<X> + ?Sized, X>() {}\nfn pet<Y: Pet<X> + ?Sized, X>() {}\nfn g1<T: Animal<u8> + ?Sized>() { foo::<T, u8>() }\nfn g2<T>() where T: Animal<u8> + ?Sized { foo::<T, u8>() }\nfn g3<'a, T: Animal<&'a u8> + ?Sized>() { foo::<T, &'a u8>() }\nfn g4<T: Pet<u8> + ?Sized>() { pet::<T, u8>(); foo::<T, u8>() }\nstruct S;\nimpl Animal<u8> for S {}\nfn g5() { foo::<S, u8>(); foo::<dyn Animal<u8>, u8>(); foo::<dyn Animal<&'static u8>, &'static u8>() }\nfn h<T: Any>(_t: T) {}\nfn g6<'a>(x: &'a u8) { h(5u8); let _ = x; }\nfn main() {}\n", &[], "type parameters with such a bound, 'static arguments, a std bound");
}

#[test]
fn part80_projections_in_fields_of_blanket_impls_that_ask_outlives() {
    // (a field whose type is a projection of a type parameter, through a trait whose one impl is a blanket impl that
    // asks `T: 'a` (rfcs/rfc-2093-infer-outlives/regions-enum-not-wf.rs): E0309 / E0310 unless the definition bounds T
    // by 'a or by the trait, or names 'a elsewhere. Each checked with rustc 1.97)
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nstruct S2<'a, T>(<T as Dummy<'a>>::Out);\nfn main() {}\n", &[(4, "E0309")], "w1");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nenum E2<'a, T> { A, V(isize, RequireOutlives<'a, T>) }\nfn main() {}\n", &[(4, "E0309")], "w2");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nenum D<'a, 'b, T> { V(&'a RequireOutlives<'b, T>) }\nfn main() {}\n", &[(4, "E0309")], "w3");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nstruct K1<'a, T: 'a>(<T as Dummy<'a>>::Out);\nfn main() {}\n", &[], "w4");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nstruct K2<'a, T>(<T as Dummy<'a>>::Out) where T: Dummy<'a>;\nfn main() {}\n", &[], "w5");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nstruct K3<'a, T>(&'a T, <T as Dummy<'a>>::Out);\nfn main() {}\n", &[], "w6");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nstruct K4<'a, T>(RequireOutlives<'a, T>) where T: 'a;\nfn main() {}\n", &[], "w7");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nstruct K5<T>(<T as Dummy<'static>>::Out);\nfn main() {}\n", &[(4, "E0310")], "w8");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nstruct K6<T: 'static>(<T as Dummy<'static>>::Out);\nfn main() {}\n", &[], "w9");
}

#[test]
fn part80_review_cases() {
    // (review of #495, each checked with rustc 1.97: a trait object of a 'static-bounded trait behind a reference, a
    // bound through another lifetime, an alias that drops its lifetime, a fn pointer in a trait object's arguments, an
    // alias written after the definition that uses it, an alias of an array)
    errors_at("trait Animal: 'static {}\nfn take<T: Animal + ?Sized>(_: &T) {}\nfn g<'a>(x: &'a dyn Animal) { take(x); }\nfn main() {}\n", &[], "`take(x)` of `x: &'a dyn Animal`, the object 'static");
    errors_at("trait Dummy<'a> { type Out; }\nimpl<'a, T: 'a> Dummy<'a> for T { type Out = (); }\nstruct S<'a, 'b: 'a, T: 'b>(<T as Dummy<'a>>::Out, &'b ());\nfn main() {}\n", &[], "`T: 'b` with `'b: 'a`");
    errors_at("trait Animal<X>: 'static {}\ntype Erased<'a> = u8;\nfn baz<T: 'static + ?Sized>() {}\nfn g<'a>(x: &'a u8) { baz::<dyn Animal<Erased<'a>>>(); let _ = x; }\nfn h<'a>(x: &'a u8) { baz::<dyn Animal<fn(&'a i32)>>(); let _ = x; }\nfn main() {}\n", &[(5, "lifetime may not live long enough")], "`dyn Animal<Erased<'a>>` (an alias to u8), `dyn Animal<fn(&'a i32)>`");
    errors_at("trait Dummy<'a> { type Out; }\nenum E<'a, T> { V(RequireOutlives<'a, T>) }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype A<'x, X> = [<X as Dummy<'x>>::Out; 1];\nstruct S<'a, T>(A<'a, T>);\nfn main() {}\n", &[(2, "may not live long enough")], "an alias after the enum");
    errors_at("trait Dummy<'a> { type Out; }\ntype RequireOutlives<'a, T> = <T as Dummy<'a>>::Out;\nimpl<'a, T> Dummy<'a> for T where T: 'a { type Out = (); }\ntype A<'x, X> = [<X as Dummy<'x>>::Out; 1];\nstruct S<'a, T>(A<'a, T>);\nfn main() {}\n", &[(5, "may not live long enough")], "an alias of an array");
}

#[test]
fn part81_default_object_lifetimes_of_impl_headers() {
    // (an impl for `Box<dyn L>`, whose object lifetime is 'static: a goal's `Box<dyn L + 'a>` must be one, so 'a must
    // outlive 'static (impl-header-lifetime-elision/dyn-trait.rs). Each checked with rustc 1.97)
    errors_at("trait L {}\nimpl L for u8 {}\ntrait B {}\nimpl B for Box<dyn L> {}\nfn fb<T: B>(_: T) {}\nfn gb<'a>(y: Box<dyn L + 'a>) { fb(y) }\nfn main() {}\n", &[(6, "lifetime may not live long enough")], "a function's lifetime");
    errors_at("trait L {}\nimpl L for u8 {}\ntrait B {}\nimpl B for Box<dyn L> {}\ntrait N {}\nimpl N for Box<dyn L + '_> {}\nfn fb<T: B>(_: T) {}\nfn fnn<T: N>(_: T) {}\nfn hb() { let x = 42u8; let y: Box<dyn L + '_> = Box::new(x); fb(y); }\nfn hs(y: Box<dyn L>) { fb(y) }\nfn gn<'a>(y: Box<dyn L + 'a>) { fnn(y) }\ntrait S { fn s(&self) {} }\nimpl S for dyn L {}\nfn f<T: S + ?Sized>(_: &T) {}\nfn h() { let x = 42u8; let y: &dyn L = &x; f(y); }\nfn main() {}\n", &[], "an inferred object lifetime, 'static, `+ '_`, an impl for the object itself");
}

#[test]
fn part81_default_methods_of_impls_for_boxes() {
    // (a default method of `impl B for Box<dyn L>` / `Box<u8>` / `Box<Box<u8>>`, called on the Box: the impl's, with
    // Self the Box, not one of what the Box holds (E0599 / E0277 before). Its `Box<dyn L + 'a>` receiver must then be
    // 'static. Each checked with rustc 1.97)
    errors_at("trait L {}\ntrait B { fn b(&self) {} }\nimpl B for Box<dyn L> {}\nfn g<'a>(y: Box<dyn L + 'a>) { y.b() }\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "a receiver of a shorter object lifetime");
    errors_at("trait L {}\ntrait B { fn b(&self) {} fn c(&mut self) {} }\nimpl B for Box<dyn L> {}\ntrait C { fn k(&self) -> u8 { 9 } }\nimpl C for Box<u8> {}\nimpl C for u8 { fn k(&self) -> u8 { 2 } }\ntrait D { fn d(&self) {} }\nimpl D for Box<Box<u8>> {}\nfn g(y: &Box<dyn L>) { y.b(); B::b(y); }\nfn h(mut y: Box<dyn L>, z: Box<u8>, w: Box<Box<u8>>) { y.b(); y.c(); let _ = z.k() + (*z).k(); w.d(); }\nfn main() {}\n", &[], "Box<dyn L>, Box<u8>, Box<Box<u8>>");
}

#[test]
fn part81_written_object_lifetimes_of_type_arguments() {
    // (a trait object type argument's own lifetime where it is written, `take::<dyn Animal + 'a>()` with `trait Animal:
    // 'static`: 'a must outlive 'static; not where it is the default or 'static. Each checked with rustc 1.97)
    errors_at("trait Animal: 'static {}\nfn take<T: Animal + ?Sized>() {}\nfn g<'a>(x: &'a u8) { take::<dyn Animal + 'a>(); let _ = x; }\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "`dyn Animal + 'a`");
    errors_at("trait Animal: 'static {}\nfn take<T: Animal + ?Sized>(_: &T) {}\nfn takeb<T: Animal + ?Sized>() {}\nfn g<'a>(x: &'a (dyn Animal + 'static)) { take(x); takeb::<dyn Animal + 'static>(); takeb::<dyn Animal>(); }\nfn h<'a>(x: &'a dyn Animal) { take::<dyn Animal>(x); }\nfn main() {}\n", &[], "'static and default object lifetimes");
}

#[test]
fn part82_hidden_types_of_impl_trait_results_capture_lifetimes_of_their_bounds() {
    // (before edition 2024, each region of an `impl Trait` result's hidden type is one of the lifetimes its bounds name,
    // or 'static: E0700 where none is outlived by all that flows into it and outlives all it flows into
    // (impl-trait/region-escape-via-bound.rs, impl-trait/multiple-lifetimes/ordinary-bounds-unsuited.rs, -unrelated.rs).
    // (and the least of those that fit: none of two unrelated ones (impl-trait/member-constraints/
    // min-choice-reject-ambiguous.rs); a nested `impl Trait`, whose hidden type's regions have choices of their own, is
    // not read (nested-impl-trait-pass.rs))
    errors_at("trait Cap<'a> {}\nimpl<T> Cap<'_> for T {}\nfn amb<'a, 'b, 'c>(s: &'a u8) -> impl Cap<'b> + Cap<'c> where 'a: 'b, 'a: 'c {\n    s\n}\nfn one<'a, 'b, 'c>(s: &'a u8) -> impl Cap<'b> + Cap<'c> where 'a: 'b, 'b: 'c {\n    s\n}\nfn main() {}\n", &[(4, "(E0700)")], "two unrelated lifetimes that fit, one least of two");
    // (a trait with a lifetime parameter written without it, `impl Tr + Cap<'b>`: it elides one, which rustc takes from
    // the signature (review of #497): not read)
    errors_at("use std::cell::Cell;\ntrait Tr<'r> {}\nimpl<'r, T> Tr<'r> for T {}\ntrait Cap<'r> {}\nimpl<'r, T> Cap<'r> for T {}\nfn f<'a, 'b>(x: Cell<&'a u8>) -> impl Tr + Cap<'b> {\n    x\n}\nfn main() {}\n", &[], "a trait's elided lifetime");
    errors_at("trait Cap<'a> {}\nimpl<T> Cap<'_> for T {}\nfn pass<'s, 'a, 'b>(a: &'s u8) -> impl IntoIterator<Item = impl Cap<'a>> + Cap<'b> where 's: 'a, 's: 'b, 'a: 'b {\n    [a]\n}\nfn main() {}\n", &[], "a nested impl Trait");
    // Each checked with rustc 1.97)
    errors_at("use std::cell::Cell;\ntrait Trait<'a> {}\nimpl<'a, 'b> Trait<'b> for Cell<&'a u32> {}\nfn foo<'x, 'y>(x: Cell<&'x u32>) -> impl Trait<'y> where 'x: 'y {\n    x\n}\nfn main() {}\n", &[(5, "(E0700)")], "an invariant region not among the bounds'");
    errors_at("trait Trait<'a, 'b> {}\nimpl<T> Trait<'_, '_> for T {}\nstruct Ordinary<'a>(&'a u8);\nfn upper<'a, 'b>(a: Ordinary<'a>, b: Ordinary<'b>) -> impl Trait<'a, 'b> {\n    if c() { a } else { b }\n}\nfn c() -> bool { true }\nfn main() {}\n", &[(5, "(E0700)")], "two lifetimes, neither outlived by both");
    errors_at("trait Trait<'a, 'b> {}\nimpl<T> Trait<'_, '_> for T {}\nstruct Ordinary<'a>(&'a u8);\nfn upper<'a, 'b, 'd, 'e>(a: Ordinary<'a>, b: Ordinary<'b>) -> impl Trait<'d, 'e> where 'a: 'e, 'b: 'd {\n    if c() { a } else { b }\n}\nfn c() -> bool { true }\nfn main() {}\n", &[(5, "(E0700)")], "each outlives another of the bounds'");
    errors_at("use std::cell::Cell;\ntrait Trait<'a> {}\nimpl<'a, T> Trait<'a> for T {}\nstruct S<'a> { v: &'a [u8], c: Cell<&'a u8> }\nimpl<'a> S<'a> {\n    fn it(&self) -> impl Iterator<Item = &'a u8> + 'a { self.v.iter() }\n    fn cell(self) -> impl Trait<'a> { self.c }\n    fn first(&self) -> impl Sized + 'a { self.v.first() }\n}\nfn a<'a>(x: &'a [u8]) -> impl Iterator<Item = &'a u8> { x.iter() }\n\nfn c<'a, 'b>(x: &'a u8, y: &'b u8) -> impl Trait<'a> + 'a where 'b: 'a { if *x > 0 { x } else { y } }\nfn d<'x, 'y>(x: &'x u32) -> impl Trait<'y> where 'x: 'y { x }\nfn e<'a>(x: &'a u8) -> impl Sized + 'a { (x, 5u8, \"lit\") }\nfn f<'a>(x: &'a str) -> impl Iterator<Item = &'a str> + 'a { x.split(' ').map(|s| s.trim()) }\nfn g<'a>(x: Cell<&'a u8>) -> impl Trait<'a> { x }\nfn h<'a, 'b>(x: &'a u8, y: &'b u8) -> impl Sized + 'a + 'b where 'a: 'b, 'b: 'a { (x, y) }\nfn i<'a>(x: &'a [u8]) -> impl Iterator<Item = u8> + 'a { x.iter().copied().filter(|v| *v > 1) }\nfn j<'a>(x: &'static u8, _y: &'a u8) -> impl Sized + 'a { x }\nfn main() {\n    let v = vec![1u8, 2];\n    let s = S { v: &v, c: Cell::new(&v[0]) };\n    println!(\"{}\", s.it().count() + a(&v).count());\n    let _ = (s.first(), e(&v[0]), j(&3, &v[0]));\n}\n", &[], "covariant regions shortened to a bound's, 'static, two equal lifetimes, an impl's lifetime");
}

#[test]
fn part83_default_object_lifetimes_of_impl_headers_trait_arguments() {
    // (an impl whose trait's type argument is a trait object of the default lifetime (`impl W<dyn DC> for Foo`): the
    // object is 'static, and a call of the trait's default method takes the trait's type parameter as the impl's head
    // gives it, so what it passes must be 'static too (nll/issue-54779-anon-static-lifetime.rs). Each checked with rustc
    // 1.97)
    errors_at("use std::fmt::Debug;\ntrait DC {}\ntrait W<Cx: ?Sized> {\n    fn w<'me>(&'me self, cx: &'me Cx) {}\n    fn own(&self, cx: Box<Cx>) {}\n}\nstruct Foo;\nimpl W<dyn DC> for Foo {}\nimpl W<Box<dyn DC>> for u8 {}\ntrait Conv<T: ?Sized> { fn conv(&self, t: &T) {} }\nimpl Conv<dyn Debug> for u8 {}\nfn e1(x: &Foo, cx: &dyn DC) { x.w(cx) }\nfn main() {}\n", &[(12, "lifetime may not live long enough")], "a reference's object");
    errors_at("use std::fmt::Debug;\ntrait DC {}\ntrait W<Cx: ?Sized> {\n    fn w<'me>(&'me self, cx: &'me Cx) {}\n    fn own(&self, cx: Box<Cx>) {}\n}\nstruct Foo;\nimpl W<dyn DC> for Foo {}\nimpl W<Box<dyn DC>> for u8 {}\ntrait Conv<T: ?Sized> { fn conv(&self, t: &T) {} }\nimpl Conv<dyn Debug> for u8 {}\nfn e2<'a>(x: &Foo, b: Box<dyn DC + 'a>) { x.own(b) }\nfn main() {}\n", &[(12, "lifetime may not live long enough")], "a Box's object");
    errors_at("use std::fmt::Debug;\ntrait DC {}\ntrait W<Cx: ?Sized> {\n    fn w<'me>(&'me self, cx: &'me Cx) {}\n    fn own(&self, cx: Box<Cx>) {}\n}\nstruct Foo;\nimpl W<dyn DC> for Foo {}\nimpl W<Box<dyn DC>> for u8 {}\ntrait Conv<T: ?Sized> { fn conv(&self, t: &T) {} }\nimpl Conv<dyn Debug> for u8 {}\nfn e3<'a>(d: &'a dyn Debug) { 1u8.conv(d) }\nfn main() {}\n", &[(12, "lifetime may not live long enough")], "another trait's object");
    errors_at("use std::fmt::Debug;\ntrait DC {}\ntrait W<Cx: ?Sized> {\n    fn w<'me>(&'me self, cx: &'me Cx) {}\n    fn own(&self, cx: Box<Cx>) {}\n}\nstruct Foo;\nimpl W<dyn DC> for Foo {}\nimpl W<Box<dyn DC>> for u8 {}\ntrait Conv<T: ?Sized> { fn conv(&self, t: &T) {} }\nimpl Conv<dyn Debug> for u8 {}\nfn e4<'a>(b: Box<dyn DC + 'a>) { 1u8.w(&b) }\nfn main() {}\n", &[(12, "lifetime may not live long enough")], "a Box in the trait's argument");
    errors_at("use std::fmt::Debug;\ntrait DC {}\ntrait W<Cx: ?Sized> {\n    fn w<'me>(&'me self, cx: &'me Cx) {}\n    fn own(&self, cx: Box<Cx>) {}\n}\nstruct Foo;\nimpl W<dyn DC> for Foo {}\nimpl W<Box<dyn DC>> for u8 {}\ntrait Conv<T: ?Sized> { fn conv(&self, t: &T) {} }\nimpl Conv<dyn Debug> for u8 {}\nfn e5(x: &Foo, cx: &dyn DC) { W::w(x, cx) }\nfn main() {}\n", &[(12, "lifetime may not live long enough")], "a path call");
    errors_at("use std::fmt::Debug;\ntrait DC { fn n(&self) -> u8 { 1 } }\nimpl DC for u8 {}\ntrait W<Cx: ?Sized> {\n    fn w<'me>(&'me self, cx: &'me Cx) -> u8 { 0 }\n    fn own(&self, cx: Box<Cx>) -> u8 { 0 }\n}\nstruct Foo;\nimpl W<dyn DC> for Foo {}\nstruct Bar;\nimpl<'a> W<dyn DC + 'a> for Bar {}\nfn ok1(x: &Foo, cx: &'static dyn DC) -> u8 { x.w(cx) }\nfn ok2(x: &Bar, cx: &dyn DC) -> u8 { x.w(cx) }\nfn ok3(x: &Foo) -> u8 { x.own(Box::new(5u8)) }\nfn ok4(x: &Foo, y: u8) -> u8 { let b: Box<dyn DC> = Box::new(y); x.own(b) }\ntrait Conv<T: ?Sized> { fn conv(&self, t: &T) -> usize { 0 } }\nimpl Conv<dyn Debug> for u8 {}\nimpl Conv<[u8]> for u8 {}\nfn ok5(v: &[u8], d: &'static dyn Debug) -> usize { 1u8.conv(v) + 1u8.conv(d) }\nfn main() {\n    let f = Foo;\n    println!(\"{} {} {} {} {}\", ok1(&f, &3u8), ok2(&Bar, &4u8), ok3(&f), ok4(&f, 2), ok5(&[1], &2));\n}\n", &[], "'static objects, `+ 'a` in the header, a Box of a value, a slice argument");
}

#[test]
fn part83_associated_type_values_well_formed_by_their_impl_headers() {
    // (an impl's associated type's value is well formed by what the impl's header implies and declares: a type whose
    // fields need one lifetime to outlive another, which the header does not give, is E0478
    // (regions/lifetime-not-long-enough-suggestion-regression-test-124563.rs). Each checked with rustc 1.97)
    errors_at("use std::marker::PhantomData;\npub trait Foo { type Bar; }\npub struct FooImpl<'a, 'b>(PhantomData<&'a &'b ()>);\npub struct BarImpl<'a, 'b>(&'b mut FooImpl<'a, 'b>);\nimpl<'a, 'b> Foo for FooImpl<'a, 'b> {\n    type Bar = BarImpl<'a, 'b>;\n}\npub struct Baz<'a, 'b>(&'b &'a ());\nimpl<'a, 'b> Foo for (&'a (), &'b ()) {\n    type Bar = Baz<'a, 'b>;\n}\nfn main() {}\n", &[(6, "(E0478)")], "a field of a reference to a type that needs it");
    errors_at("pub trait Foo { type Bar; }\npub struct Baz<'a, 'b>(&'b &'a ());\nimpl<'a, 'b> Foo for (&'a (), &'b ()) {\n    type Bar = Baz<'a, 'b>;\n}\nfn main() {}\n", &[(4, "(E0478)")], "a field of a reference");
    errors_at("use std::marker::PhantomData;\npub trait Trait {}\npub trait Foo { type Bar; }\npub struct FooImpl<'a, 'b, A: Trait>(PhantomData<&'a &'b A>);\npub struct BarImpl<'a, 'b, T: Trait>(&'b mut FooImpl<'a, 'b, T>);\nimpl<'a, 'b, T> Foo for FooImpl<'a, 'b, T> where T: Trait {\n    type Bar = BarImpl<'a, 'b, T>;\n}\nfn main() {}\n", &[(7, "(E0478)")], "with type parameters");
    errors_at("use std::marker::PhantomData;\npub trait Foo { type Bar; }\npub struct Baz<'a, 'b>(&'b &'a ());\npub struct X<'a, 'b>(PhantomData<(&'a (), &'b ())>);\nimpl<'a, 'b: 'a> Foo for X<'a, 'b> { type Bar = Baz<'b, 'a>; }\npub struct Y<'a, 'b>(&'a &'b ());\nimpl<'a, 'b> Foo for Y<'a, 'b> { type Bar = Baz<'b, 'a>; }\nimpl<'a, 'b> Foo for (&'a &'b (), u8) { type Bar = Baz<'b, 'a>; }\npub struct Pair<'a, 'b, T>(&'a T, &'b T);\nimpl<'a, 'b, T> Foo for Pair<'a, 'b, T> { type Bar = Pair<'b, 'a, T>; }\nimpl<'a> Foo for &'a u8 { type Bar = Baz<'static, 'a>; }\nimpl<'a, 'b> Foo for (Y<'a, 'b>, u16) where 'b: 'a { type Bar = Option<Baz<'b, 'a>>; }\nstruct It<'a, 'b> { v: &'a [&'b u8] }\nimpl<'a, 'b> Iterator for It<'a, 'b> { type Item = &'a &'b u8; fn next(&mut self) -> Option<Self::Item> { None } }\nfn main() {}\n", &[], "declared, implied by the self type, the header's where clause, 'static, an Iterator's reference");
}

#[test]
fn part84_projections_of_higher_ranked_bounds_told_apart_by_their_lifetimes() {
    // (a projection of a placeholder's bound that binds the trait's lifetime (`T: for<'z> Trait<'z>`) is invariant in
    // the lifetime its path gives the trait: `<T as Trait<'a>>::Type` is no `<T as Trait<'b>>::Type` unless 'a and 'b
    // are one (associated-types/associated-types-subtyping-1.rs, -project-from-hrtb-in-fn-body.rs). Each checked with
    // rustc 1.97)
    errors_at("fn make_any<T>() -> T { loop {} }\ntrait Trait<'a> { type Type; }\nfn m<'a, 'b, T>(x: &'a T, y: &'b T) where T: for<'z> Trait<'z>, 'a: 'b {\n    let a: <T as Trait<'a>>::Type = make_any();\n    let _c: <T as Trait<'b>>::Type = a;\n}\nfn main() {}\n", &[(5, "lifetime may not live long enough")], "a let of another lifetime");
    errors_at("pub trait Foo<T> { type A; }\nfn bar<'a, 'b, I: for<'x> Foo<&'x isize>>(x: <I as Foo<&'a isize>>::A, y: <I as Foo<&'b isize>>::A, cond: bool) {\n    let z: I::A = if cond { x } else { y };\n}\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "parameters of two lifetimes into the shorthand");
    errors_at("fn make_any<T>() -> T { loop {} }\ntrait Trait<'a> { type Type; }\npub trait Foo<T> { type A; }\nfn m1<'a, 'b, T>(x: &'a T, y: &'b T) where T: for<'z> Trait<'z>, 'a: 'b {\n    let a: <T as Trait<'a>>::Type = make_any();\n    let b: <T as Trait<'b>>::Type = make_any();\n    let _c: <T as Trait<'a>>::Type = a;\n    let _d: <T as Trait<'b>>::Type = b;\n}\nfn m2<'a, T>(x: &'a T) where T: for<'z> Trait<'z> {\n    let a: <T as Trait<'static>>::Type = make_any();\n    let _c: <T as Trait<'static>>::Type = a;\n}\nfn foo<'a, I: for<'x> Foo<&'x isize>>(x: <I as Foo<&'a isize>>::A) {\n    let y: I::A = x;\n}\nfn m3<'a, 'b, T: Trait<'a>>(x: &'b T) {\n    let a: <T as Trait<'a>>::Type = make_any();\n    let _c: <T as Trait<'a>>::Type = a;\n}\nfn main() {}\n", &[], "the same lifetime, 'static, the shorthand, a bound that names the function's lifetime");
}

#[test]
fn part85_nested_impl_trait_in_higher_ranked_bindings() {
    // (a nested `impl Trait` in a higher-ranked bound's associated type binding (`-> impl for<'a> Trait<'a, Assoc =
    // impl Sized>`): its hidden type, the associated type's value in the impl the result's hidden type selects, may
    // not name the binder's lifetime (E0700, impl-trait/nested-rpit-hrtb-2.rs). Each checked with rustc 1.97)
    errors_at("trait Trait<'a> { type Assoc; }\nimpl<'a> Trait<'a> for () { type Assoc = &'a str; }\nfn test() -> impl for<'a> Trait<'a, Assoc = impl Sized> {}\nfn main() {}\n", &[(3, "(E0700)")], "a value that names the binder's lifetime");
    // (an associated type bound, `Assoc: Sized`, is no nested `impl Trait`, though the type is written alike
    // (associated-type-bounds/higher-ranked.rs, a check-pass test))
    errors_at("trait A<'a> { type Assoc: ?Sized; }\nimpl<'a> A<'a> for () { type Assoc = &'a (); }\nfn hello() -> impl for<'a> A<'a, Assoc: Sized> {\n    ()\n}\nfn main() {}\n", &[], "an associated type bound");
    errors_at("trait Trait<'a> { type Assoc; }\nstruct S;\nimpl<'a> Trait<'a> for S { type Assoc = u8; }\nfn t1() -> impl for<'a> Trait<'a, Assoc = impl Sized> { S }\nfn t3() -> impl for<'a> Trait<'a, Assoc = impl Sized + 'static> { S }\nfn main() {}\n", &[], "values that name none");
    // (a parenthesized binding is one too; a bound beside a binding is not (review of #499))
    errors_at("trait Trait<'a> { type Assoc; }\nimpl<'a> Trait<'a> for () { type Assoc = &'a str; }\nfn test() -> impl for<'a> Trait<'a, Assoc = (impl Sized)> {}\nfn main() {}\n", &[(3, "(E0700)")], "a parenthesized binding");
    errors_at("trait Tr<'a> { type X; type Y; }\nimpl<'a> Tr<'a> for () { type X = &'a str; type Y = u8; }\nfn f() -> impl for<'a> Tr<'a, X: Sized, Y = impl Sized> {}\nfn main() {}\n", &[], "a bound beside a binding");
    errors_at("trait A<'a> { type X; }\ntrait B<'a> { type X; }\nimpl<'a> A<'a> for () { type X = &'a str; }\nimpl<'a> B<'a> for () { type X = u8; }\nfn f() -> impl for<'a> A<'a, X: Sized> + for<'b> B<'b, X = impl Sized> { () }\nfn main() {}\n", &[], "a bound and a binding of one name in two traits");
}

#[test]
fn part86_where_clauses_of_impls_under_binders_of_their_own() {
    // (an impl's where clause on what is not a parameter, read from the header's text, with its subject's regions as
    // written and its own binder's lifetimes placeholders (`impl<T> RefFoo for T where for<'a> &'a T: Foo<'static>`):
    // an impl of Foo for `&'s u32` that needs `'s: 'static` is not general enough for it (nll/issue-54302-cases.rs). Each
    // checked with rustc 1.97)
    errors_at("trait Foo<'x> { fn foo(self) -> u8; }\ntrait Foo2<'x> {}\nimpl<'s, 'x> Foo<'x> for &'s u32 where &'s u32: Foo2<'x> { fn foo(self) -> u8 { 0 } }\nimpl<'x> Foo2<'x> for &'x u32 {}\ntrait RefFoo { fn ref_foo(&self) -> u8; }\nimpl<T> RefFoo for T where for<'a> &'a T: Foo<'static> { fn ref_foo(&self) -> u8 { 0 } }\nfn f(a: &u32) -> u8 { <u32 as RefFoo>::ref_foo(a) }\nfn main() {}\n", &[(7, "implementation of `Foo` is not general enough")], "a nested where clause that needs 'static");
    errors_at("trait Foo<'x> { fn foo(self) -> u8; }\ntrait Foo2<'x> {}\nimpl<'s, 'x> Foo<'x> for &'s u32 where &'s u32: Foo2<'x> { fn foo(self) -> u8 { 0 } }\nimpl<'s, 'x> Foo2<'x> for &'s u32 {}\nimpl<'s, 'x> Foo<'x> for &'s i32 { fn foo(self) -> u8 { 1 } }\ntrait RefFoo { fn ref_foo(&self) -> u8; }\nimpl<T> RefFoo for T where for<'a> &'a T: Foo<'static> { fn ref_foo(&self) -> u8 { 2 } }\nfn f(a: &u32) -> u8 { <u32 as RefFoo>::ref_foo(a) }\nfn g(a: &i32) -> u8 { <i32 as RefFoo>::ref_foo(a) + a.ref_foo() }\ntrait Any2<'a> {}\nimpl<'a, T: ?Sized> Any2<'a> for T {}\ntrait UsesAny { fn u(&self) {} }\nimpl<T> UsesAny for T where for<'a> &'a T: Any2<'a> {}\nfn h(x: &u8) { <u8 as UsesAny>::u(x); x.u(); }\nfn main() { println!(\"{} {}\", f(&1), g(&2)); h(&3); }\n", &[], "impls general enough, a blanket impl under a binder");
    // (`Self` in the subject stands for the head's self type; a qualified path's trait arguments are related to the
    // impl's head (review of #499))
    errors_at("trait Need {}\nimpl<U> Need for (&'static (), U) {}\ntrait Outer { fn go(self) -> u8; }\nimpl<'s, T> Outer for &'s T where for<'a> (&'a (), Self): Need { fn go(self) -> u8 { 0 } }\nfn f(x: &u8) -> u8 { <&u8 as Outer>::go(x) }\nfn main() {}\n", &[(5, "implementation of `Need` is not general enough")], "Self in the subject");
    errors_at("trait Tr<T> { fn f() {} }\nimpl<T> Tr<&'static T> for u8 {}\nfn g<'s>(_: &'s u8) { <u8 as Tr<&'s u8>>::f() }\nfn main() {}\n", &[(3, "lifetime may not live long enough")], "a trait argument that must be 'static");
    errors_at("trait Tr<T> { fn f() {} }\nimpl<'x, T> Tr<&'x T> for u8 {}\nfn g<'s>(_: &'s u8) { <u8 as Tr<&'s u8>>::f() }\nfn main() {}\n", &[], "a trait argument of any lifetime");
}

#[test]
fn part87_higher_ranked_bounds_of_impl_trait_results() {
    // (an `impl Trait` result's bound that binds a lifetime of its own (`-> impl for<'a> MyTrait<&'a str>`): its hidden
    // type's impl must hold for every such lifetime, reported at the value returned. Each checked with rustc 1.97)
    errors_at("trait MyTrait<T> {}\nstruct Foo;\nimpl MyTrait<&'static str> for Foo {}\nfn foo() -> impl for<'a> MyTrait<&'a str> {\n    Foo\n}\nfn main() {}\n", &[(5, "implementation of `MyTrait` is not general enough")], "an impl for 'static of a type argument");
    errors_at("trait MyTrait<'x> {}\nstruct Foo;\nimpl MyTrait<'static> for Foo {}\nfn foo() -> impl for<'a> MyTrait<'a> {\n    Foo\n}\nfn main() {}\n", &[(5, "implementation of `MyTrait` is not general enough")], "an impl for 'static of a lifetime argument");
    errors_at("trait Tr<'x> {}\nimpl<'c> Tr<'c> for &'c u8 {}\nfn e<'b>(x: &'b u8) -> impl for<'a> Tr<'a> + 'b { x }\nfn main() {}\n", &[(3, "implementation of `Tr` is not general enough")], "a hidden type whose impl needs its own lifetime");
    errors_at("trait Tr<'x> {}\ntrait MyTrait<T> {}\ntrait Tb<'x> { type Assoc; }\nstruct Foo;\nimpl<'x> Tr<'x> for Foo {}\nimpl<T> MyTrait<T> for Foo {}\nimpl<'x> Tb<'x> for Foo { type Assoc = (); }\nimpl<'a, 'c> Tr<'a> for &'c u8 {}\nstruct S;\nfn o1() -> impl for<'a> Tr<'a> { Foo }\nfn o2() -> impl for<'a> MyTrait<&'a str> { Foo }\nfn o3<'b>(x: &'b u8) -> impl for<'a> Tr<'a> + 'b { x }\nfn o4() -> impl for<'a> Tb<'a, Assoc = ()> { Foo }\nimpl S { fn m(&self) -> impl for<'a> Tr<'a> + '_ { Foo } }\nfn o5(b: bool) -> impl for<'a> Tr<'a> { if b { return Foo; } Foo }\nfn main() { let _ = (o1(), o2(), o3(&1), o4(), S.m(), o5(true)); }\n", &[], "impls general enough");
}

#[test]
fn part87_nested_impl_trait_through_another_fns_result() {
    // (a result whose value is another fn's `impl Trait` that does not bind the associated type: the nested `impl
    // Sized` is the projection, of the binder's lifetime (E0700 at the value, rfcs/impl-trait/higher-ranked-regions-diag.rs);
    // one that binds it is not)
    errors_at("trait Trait<E> { type Assoc; }\nstruct Foo;\nimpl<'a> Trait<&'a ()> for Foo { type Assoc = (); }\nfn foo() -> impl for<'a> Trait<&'a ()> { Foo }\nfn bar() -> impl for<'a> Trait<&'a (), Assoc = impl Sized> { foo() }\nfn main() {}\n", &[(5, "(E0700)")], "a projection of the binder's lifetime");
    errors_at("trait Trait<E> { type Assoc; }\nstruct Foo;\nimpl<'a> Trait<&'a ()> for Foo { type Assoc = (); }\nfn foo() -> impl for<'a> Trait<&'a (), Assoc = ()> { Foo }\nfn bar() -> impl for<'a> Trait<&'a (), Assoc = impl Sized> { foo() }\nfn foo2() -> impl for<'a> Trait<&'a ()> { Foo }\nfn baz() -> impl for<'a> Trait<&'a ()> { foo2() }\nfn main() {}\n", &[], "a bound that binds the associated type");
}

#[test]
fn part87_where_clauses_of_fns_under_binders_of_their_own() {
    // (a fn's where clause on a type under a binder of its own (`fn need<T>() where for<'a> &'a T: Foo2<'static>`): an
    // obligation of each call, the binder's lifetimes placeholders. Each checked with rustc 1.97)
    errors_at("trait Foo2<'x> {}\nimpl<'x> Foo2<'x> for &'x u32 {}\nfn need<T>() where for<'a> &'a T: Foo2<'static> {}\nfn f() { need::<u32>(); }\nfn main() {}\n", &[(4, "implementation of `Foo2` is not general enough")], "an impl for one lifetime");
    errors_at("trait Foo<'x> {}\ntrait Foo2<'x> {}\nimpl<'s, 'x> Foo<'x> for &'s u32 where &'s u32: Foo2<'x> {}\nimpl<'x> Foo2<'x> for &'x u32 {}\nfn need<T>() where for<'a> &'a T: Foo<'static> {}\nfn f() { need::<u32>(); }\nfn main() {}\n", &[(6, "implementation of `Foo` is not general enough")], "through an impl's where clause");
    errors_at("trait Foo2<'x> {}\nimpl<'x> Foo2<'x> for &'x u32 {}\nfn need<'b, T>(_: &'b T) where for<'a> &'a T: Foo2<'b> {}\nfn f(x: &u32) { need(x); }\nfn main() {}\n", &[(4, "not general enough")], "a lifetime of the callee's");
    errors_at("trait Any2<'a> {}\nimpl<'a, T: ?Sized> Any2<'a> for T {}\ntrait Foo2<'x> {}\nimpl<'x> Foo2<'x> for &'x u32 {}\ntrait Foo3<'x> {}\nimpl<'s, 'x> Foo3<'x> for &'s u32 {}\nfn need1<T>() where for<'a> &'a T: Any2<'a> {}\nfn need2<T>() where for<'a> &'a T: Foo2<'a> {}\nfn need3<T>() where for<'a> &'a T: Foo3<'static> {}\nfn need4<'b, T>(_: &'b T) where for<'a> &'a T: Foo2<'a> {}\nfn f() { need1::<u32>(); need2::<u32>(); need3::<u32>(); need4(&1u32); }\nfn main() { f() }\n", &[], "impls general enough");
}

#[test]
fn part87_unsafe_fns_are_no_closures() {
    // (an `unsafe fn` passed where a closure trait bounds the parameter, by value or behind a reference: E0277, as
    // unboxed-closures/unboxed-closures-unsafe-extern-fn.rs; safe fns and calls of the unsafe one are fine. Checked with
    // rustc 1.97)
    errors_at("unsafe fn square(x: &isize) -> isize { *x * *x }\nfn safe(x: &isize) -> isize { *x }\nfn call_it<F: Fn(&isize) -> isize>(_: &F, _: isize) -> isize { 0 }\nfn call_it_once<F: FnOnce(&isize) -> isize>(_: F, _: isize) -> isize { 0 }\nfn a() { let _x = call_it(&safe, 22); let _y = call_it_once(safe, 1); let _z = unsafe { square(&2) }; }\nfn b() { let _x = call_it_once(square, 22); }\nfn main() { a() }\n", &[(6, "found `unsafe fn` `square` (E0277)")], "an unsafe fn as FnOnce");
}

#[test]
fn part88_gat_where_clauses_under_binders_ask_static() {
    // (a fn's where clause on a projection of its parameter's GAT under a binder (`for<'a> I::Item<'a>: Sized`), where
    // the GAT asks `Self: 'a`: for every 'a, so the parameter must outlive 'static, as rustc takes it
    // (generic-associated-types/bugs/hrtb-implied-3.rs). A GAT that asks nothing of Self, and 'static arguments, are fine.
    // Each checked with rustc 1.97)
    errors_at("trait LendingIterator { type Item<'a> where Self: 'a; }\nimpl LendingIterator for &str { type Item<'a> = () where Self: 'a; }\nfn trivial_bound<I>(_: I) where I: LendingIterator, for<'a> I::Item<'a>: Sized {}\nfn fails(iter: &str) {\n    trivial_bound(iter);\n}\nfn main() {}\n", &[(5, "lifetime may not live long enough")], "the shorthand projection");
    errors_at("trait LendingIterator { type Item<'a> where Self: 'a; }\nimpl LendingIterator for &str { type Item<'a> = () where Self: 'a; }\nfn qualified<I>(_: I) where I: LendingIterator, for<'a> <I as LendingIterator>::Item<'a>: Sized {}\nfn fails(iter: &str) {\n    qualified(iter);\n}\nfn main() {}\n", &[(5, "lifetime may not live long enough")], "a qualified projection");
    errors_at("trait LendingIterator { type Item<'a> where Self: 'a; }\nimpl LendingIterator for &str { type Item<'a> = () where Self: 'a; }\ntrait Plain { type Item<'a>; }\nimpl Plain for &str { type Item<'a> = (); }\nfn plain_bound<I>(_: I) where I: Plain, for<'a> I::Item<'a>: Sized {}\nfn trivial_bound<I>(_: I) where I: LendingIterator, for<'a> I::Item<'a>: Sized {}\nfn qualified<I>(_: I) where I: LendingIterator, for<'a> <I as LendingIterator>::Item<'a>: Sized {}\nfn ok(iter: &str) { plain_bound(iter); trivial_bound(\"lit\"); qualified(\"lit\"); }\nfn main() { ok(\"x\") }\n", &[], "a GAT without the clause, 'static arguments");
    // (a binder written `for <'a>`; a method whose body writes a declaration's text (review of #501))
    errors_at("trait LendingIterator { type Item<'a> where Self: 'a; }\nimpl LendingIterator for &str { type Item<'a> = () where Self: 'a; }\nfn trivial_bound<I>(_: I) where I: LendingIterator, for <'a> I::Item<'a>: Sized {}\nfn fails(iter: &str) {\n    trivial_bound(iter);\n}\nfn main() {}\n", &[(5, "lifetime may not live long enough")], "a spaced binder");
    errors_at("trait Plain {\n    type Item<'a>;\n    fn d(&self) -> &'static str { \"type Item<'a> where Self: 'a;\" }\n}\nimpl Plain for &str { type Item<'a> = (); }\nfn plain_bound<I>(_: I) where I: Plain, for<'a> I::Item<'a>: Sized {}\nfn ok(iter: &str) { plain_bound(iter); }\nfn main() {}\n", &[], "a declaration's text in a string");
}

#[test]
fn part89_where_clauses_of_methods_under_binders_of_their_own() {
    // (a method's where clause on a type under a binder of its own, of an impl or a trait (`fn need<T>(&self) where
    // for<'a> &'a T: Foo2<'static>`): an obligation of each call, by method call or path, the binder's lifetimes
    // placeholders. Each checked with rustc 1.97)
    errors_at("trait Foo2<'x> {}\nimpl<'x> Foo2<'x> for &'x u32 {}\nstruct S;\nimpl S {\n    fn need<T>(&self) where for<'a> &'a T: Foo2<'static> {}\n}\ntrait Tr { fn need2<T>(&self) where for<'a> &'a T: Foo2<'static> {} }\nimpl Tr for S {}\nfn f(s: &S) { s.need::<u32>(); }\nfn g(s: &S) { s.need2::<u32>(); }\nfn h(s: &S) { S::need::<u32>(s); }\nfn main() {}\n", &[(9, "implementation of `Foo2` is not general enough"), (10, "not general enough"), (11, "not general enough")], "methods of an impl and a trait");
    errors_at("trait Any2<'a> {}\nimpl<'a, T: ?Sized> Any2<'a> for T {}\ntrait Foo2<'x> {}\nimpl<'x> Foo2<'x> for &'x u32 {}\nstruct W<T>(T);\nimpl<T> W<T> {\n    fn m<U>(&self) where for<'a> &'a U: Any2<'a> {}\n    fn n<U>(&self) where for<'a> &'a U: Foo2<'a> {}\n}\ntrait Tr { fn t<U>(&self) where for<'a> &'a U: Any2<'a> {} }\nimpl<T> Tr for W<T> {}\nfn f(w: &W<u8>) { w.m::<u32>(); w.n::<u32>(); w.t::<u32>(); W::<u8>::m::<u8>(w); }\nfn main() { f(&W(1)) }\n", &[], "impls general enough, generic impls");
}

#[test]
fn part89_gat_where_clauses_under_fn_pointer_binders() {
    // (a fn pointer type's binder lifetime as a GAT's argument where the GAT asks `T: 'a` of it (`let _: for<'a>
    // fn(<() as Foo<T>>::Type<'a>, &'a T)` with `type Type<'a> where T: 'a`): T outlives every lifetime, so 'static
    // (generic-associated-types/issue-91139.rs). A 'static parameter, a concrete argument, a lifetime of the fn's are
    // fine. Each checked with rustc 1.97)
    errors_at("trait Foo<T> { type Type<'a> where T: 'a; }\nimpl<T> Foo<T> for () { type Type<'a> = () where T: 'a; }\nfn foo<T>() {\n    let _: for<'a> fn(<() as Foo<T>>::Type<'a>, &'a T) = |_, _| ();\n}\nfn ok<T: 'static>() {\n    let _: for<'a> fn(<() as Foo<T>>::Type<'a>, &'a T) = |_, _| ();\n}\nfn ok2<T>() {\n    let _: for<'a> fn(<() as Foo<u8>>::Type<'a>, &'a T) = |_, _| ();\n}\nfn main() {}\n", &[(4, "`T` does not live long enough")], "a type parameter under the binder");
    errors_at("trait Foo<T> { type Type<'a> where T: 'a; }\nimpl<T> Foo<T> for () { type Type<'a> = () where T: 'a; }\ntrait Lend { type Item<'a> where Self: 'a; }\nfn ok<T: 'static>() {\n    let _: for<'a> fn(<() as Foo<T>>::Type<'a>, &'a T) = |_, _| ();\n}\nfn ok2<T>() {\n    let _: for<'a> fn(<() as Foo<u8>>::Type<'a>, &'a T) = |_, _| ();\n}\nfn ok3<'b, T>() where T: 'b {\n    let _: fn(<() as Foo<T>>::Type<'b>) = |_| ();\n}\nfn ok4<T>() where T: 'static {\n    let _: for<'a> fn(<() as Foo<T>>::Type<'a>) = |_| ();\n}\nfn main() {}\n", &[], "'static parameters, concrete arguments, the fn's lifetimes");
}

#[test]
fn part89_gat_bindings_under_binders_at_closures() {
    // (a where clause that binds a GAT under a binder, `for<'a> T: Get<Value<'a> = ()>` with `type Value<'a> where Self:
    // 'a`: rustc proves it again at each closure of the body, for every 'a, so T must be 'static there
    // (generic-associated-types/collectivity-regression.rs). No closure, a 'static T, a GAT without the clause are fine.
    // Each checked with rustc 1.97)
    errors_at("pub trait Get { type Value<'a> where Self: 'a; }\nfn a<T>(x: T) where for<'a> T: Get<Value<'a> = ()> { let _x = x; }\nfn b<T>(x: T) where for<'a> T: Get<Value<'a> = ()> { || { let _x = x; }; }\nfn c<T>(x: T) where for<'a> T: Get<Value<'a> = ()> { let f = || 1; f(); }\nfn d<T: 'static>(x: T) where for<'a> T: Get<Value<'a> = ()> { || { let _x = x; }; }\nfn e<T>(x: T) where for<'a> T: Get<Value<'a> = ()> { || 1; }\nfn main() {}\n", &[(3, "`T` does not live long enough")], "a closure in the body");
    errors_at("pub trait Get { type Value<'a> where Self: 'a; }\npub trait Plain { type Value<'a>; }\nfn a<T>(x: T) where for<'a> T: Get<Value<'a> = ()> { let _x = x; }\nfn d<T: 'static>(x: T) where for<'a> T: Get<Value<'a> = ()> { || { let _x = x; }; }\nfn p<T>(x: T) where for<'a> T: Plain<Value<'a> = ()> { || { let _x = x; }; }\nfn main() {}\n", &[], "no closure, a 'static T, a GAT without the clause");
}

#[test]
fn part90_method_calls_of_impls_with_where_clauses_under_binders() {
    // (a method call of an impl whose where clause is under a binder of its own (`x.go()` with `impl<'s, T> Outer for
    // &'s T where for<'a> (&'a (), Self): Need`): the impl's obligation of the receiver's type, as the qualified path's
    // (part 86). Checked with rustc 1.97, which reports E0599 there)
    errors_at("trait Need {}\nimpl<U> Need for (&'static (), U) {}\ntrait Outer { fn go(self) -> u8; }\nimpl<'s, T> Outer for &'s T where for<'a> (&'a (), Self): Need { fn go(self) -> u8 { 0 } }\nfn f(x: &u8) -> u8 { x.go() }\nfn main() {}\n", &[(5, "implementation of `Need` is not general enough")], "a method call on a reference");
}

#[test]
fn part90_trait_objects_with_binders_of_their_own() {
    // (`dyn for<'a> Tr<..>`: the trait past the object's binder, for E0038 (a GAT) and E0191 (an associated type left
    // without a value, shown with the binder and reported from its `for`, as rustc 1.97))
    errors_at("trait StreamingIterator {\n    type Item<'a> where Self: 'a;\n    fn size_hint(&self) -> (usize, Option<usize>);\n}\n\nfn min_size(x: &mut dyn for<'a> StreamingIterator<Item<'a> = &'a i32>) -> usize {\n    x.size_hint().0\n}\n\nfn main() {}\n", &[(6, "the trait `StreamingIterator` is not dyn compatible (E0038)")], "a GAT under the object's binder");
    errors_at("trait Tr<'a> {\n    type Out;\n    fn get(&self) -> u8;\n}\n\nfn f(x: &dyn for<'a> Tr<'a>) -> u8 {\n    x.get()\n}\n\nfn main() {}\n", &[(6, "the value of the associated type `Out` in `for<'a> Tr<'a>` must be specified (E0191)")], "an associated type left out");
    errors_at("trait Tr<'a> {\n    type Out;\n    fn get(&self) -> u8;\n}\nstruct S;\nimpl<'a> Tr<'a> for S {\n    type Out = u8;\n    fn get(&self) -> u8 { 1 }\n}\ntrait Plain<'a> {\n    fn get(&self) -> u8;\n}\nimpl<'a> Plain<'a> for S {\n    fn get(&self) -> u8 { 2 }\n}\nfn f(x: &dyn for<'a> Tr<'a, Out = u8>) -> u8 {\n    x.get()\n}\nfn g(x: &dyn for<'a> Plain<'a>) -> u8 {\n    x.get()\n}\nfn h(x: &dyn for<'a> Fn(&'a u8) -> &'a u8) -> u8 {\n    *x(&3)\n}\nfn k(x: Box<dyn for<'a> Plain<'a> + Send>) -> u8 {\n    x.get()\n}\nfn main() {\n    let s = S;\n    println!(\"{} {} {} {}\", f(&s), g(&s), h(&|x| x), k(Box::new(S)));\n}\n", &[], "binders of objects whose types are given");
}

#[test]
fn part90_associated_type_values_of_impls_are_well_formed() {
    // (an impl's associated type value names a struct of the program's whose parameter's bound does not hold: at the
    // struct's name in the value, as rustc 1.97 (wf/wf-impl-associated-type-trait.rs, wf/wf-complex-assoc-type.rs))
    errors_at("pub trait MyHash { }\npub struct MySet<T: MyHash> {\n    data: Vec<T>\n}\npub trait Foo {\n    type Bar;\n}\nimpl<T> Foo for T {\n    type Bar = MySet<T>;\n}\nfn main() { }\n", &[(9, "the trait bound `T: MyHash` is not satisfied (E0277)")], "a parameter of a blanket impl");
    errors_at("trait MyTrait {}\nstruct AssertMyTrait<T: MyTrait>(T);\ntrait HelperTrait {\n    type MyItem;\n}\nimpl HelperTrait for () {\n    type MyItem = Option<((AssertMyTrait<bool>, u8))>;\n}\nfn main() {}\n", &[(7, "the trait bound `bool: MyTrait` is not satisfied (E0277)")], "a concrete type in a tuple");
    errors_at("pub trait MyHash { }\nimpl MyHash for u8 {}\n\npub struct MySet<T: MyHash> {\n    data: Vec<T>\n}\n\npub trait Foo {\n    type Bar;\n}\n\nimpl<T: MyHash> Foo for T {\n    type Bar = MySet<T>;\n}\n\npub trait Foo2 {\n    type Bar;\n}\n\nimpl<T> Foo2 for Vec<T> where T: MyHash {\n    type Bar = Option<(MySet<T>, u8)>;\n}\n\npub trait Foo3 {\n    type Bar;\n}\n\nimpl Foo3 for () {\n    type Bar = (MySet<u8>, Vec<MySet<u8>>);\n}\n\npub trait Lend {\n    type Item<'a> where Self: 'a;\n}\n\nimpl<T> Lend for Option<T> {\n    type Item<'a> = &'a T where Self: 'a;\n}\n\nfn main() { }\n", &[], "bounds that hold, by the impl's parameters, where clauses or impls; a GAT's own");
}

#[test]
fn part90_closure_parameters_and_lets_are_well_formed() {
    // (a closure's parameter whose type, as the callee's higher-ranked bound gives it, names a struct of the
    // program's whose parameter's bound does not hold: rustc checks it at the closure, the binder keeping it from the
    // callee's signature (wf/closure-wf.rs); written on the parameter, or on a `let`, the same (rustc 1.97))
    errors_at("trait Bound {}\nstruct NeedsBound<T: Bound>(T);\n\nfn constrain_inner<T, F: for<'a> FnOnce(&'a (), NeedsBound<T>)>(_: T, _: F) {}\n\nfn main() {\n    constrain_inner(1u32, |&(), _| ());\n}\n", &[(7, "the trait bound `u32: Bound` is not satisfied (E0277)")], "a parameter the bound gives");
    errors_at("trait Bound {}\nstruct NeedsBound<T: Bound>(T);\n\nfn constrain_inner<T, F: for<'a> FnOnce(&'a (), NeedsBound<T>)>(_: T, _: F) {}\n\nfn main() {\n    constrain_inner(1u32, |&(), _: NeedsBound<u32>| ());\n}\n", &[(7, "the trait bound `u32: Bound` is not satisfied (E0277)")], "a parameter written");
    errors_at("trait Bound {}\nstruct NeedsBound<T: Bound>(T);\n\nfn main() {\n    let f = |_: NeedsBound<u32>| ();\n}\n", &[(5, "the trait bound `u32: Bound` is not satisfied (E0277)")], "a closure's own parameter");
    errors_at("trait Bound {}\nstruct NeedsBound<T: Bound>(T);\n\nfn main() {\n    let x: Option<NeedsBound<u32>> = None;\n}\n", &[(5, "the trait bound `u32: Bound` is not satisfied (E0277)")], "a let's type");
    errors_at("trait Bound {}\nimpl Bound for u32 {}\nstruct NeedsBound<T: Bound>(T);\n\nfn constrain_inner<T, F: for<'a> FnOnce(&'a (), NeedsBound<T>)>(_: T, _: F) {}\n\nfn main() {\n    constrain_inner(1u32, |&(), _| ());\n}\n", &[], "a bound that holds");
    errors_at("trait Bound {}\nimpl Bound for u8 {}\nimpl<'a> Bound for &'a u16 {}\ntrait Blanket {}\nimpl<T: Copy> Blanket for T {}\ntrait Wide {}\nimpl<T> Wide for Vec<T> {}\nstruct NeedsBound<T: Bound>(T);\nstruct NeedsBlanket<T: Blanket>(T);\nstruct NeedsWide<T: Wide>(T);\nstruct NeedsClone<T: Clone>(T);\n\nfn constrain_inner<T, F: for<'a> FnOnce(&'a (), NeedsBound<T>)>(_: T, _: F) {}\n\nfn generic<T: Bound>(x: T) -> NeedsBound<T> {\n    let y: NeedsBound<T> = NeedsBound(x);\n    y\n}\n\nfn main() {\n    constrain_inner(1u8, |&(), _| ());\n    let a: NeedsBound<u8> = NeedsBound(1);\n    let b: Option<NeedsBound<&u16>> = None;\n    let c: NeedsBlanket<u32> = NeedsBlanket(3);\n    let d: NeedsWide<Vec<String>> = NeedsWide(vec![]);\n    let e: NeedsClone<String> = NeedsClone(String::new());\n    let f = |x: NeedsBound<u8>, y: &NeedsBlanket<char>| x.0 as u32 + y.0 as u32;\n    let g: Box<NeedsBound<u8>> = Box::new(generic(2u8));\n    println!(\"{} {} {} {} {} {}\", a.0, b.is_none(), c.0, d.0.len(), e.0, f(NeedsBound(1), &NeedsBlanket('a')) + g.0 as u32);\n}\n", &[], "bounds that hold, by impls, blanket impls, the fn's parameters; std's traits not read");
}

#[test]
fn part90_gat_shorthands_of_higher_ranked_bounds() {
    // (`T::Ty<dyn Inner>` of `T: for<'r> Outer<'r>`, a generic associated type applied to type arguments: the trait's
    // lifetime is the binder's, which nothing infers there (E0212, object-lifetime/object-lifetime-default-type-relative-
    // gat.rs, rustc 1.97))
    errors_at("trait Outer<'a> { type Ty<T: 'a + ?Sized>; }\ntrait Inner {}\n\nfn escaping<T: for<'r> Outer<'r>>(_: T::Ty<dyn Inner>) {}\n\nfn main() {}\n", &[(4, "cannot use the associated type of a trait with uninferred generic parameters")], "a GAT applied to a type");
    errors_at("trait Outer<'a> { type Ty<T: 'a + ?Sized>; }\ntrait Inner {}\ntrait Plain { type Ty<T: ?Sized>; }\n\nfn ok<'b, T: for<'r> Outer<'r>>(_: <T as Outer<'b>>::Ty<dyn Inner + 'b>) {}\nfn ok2<'b, T: Outer<'b>>(_: T::Ty<u8>) {}\nfn ok3<T: Plain>(_: T::Ty<dyn Inner>) {}\n\nfn main() {}\n", &[], "the trait's lifetime given, or the trait without one");
    // (a generic associated type's arguments are no tuple's elements: two `?Sized` ones, in the shorthand and in the
    // qualified form, whose impl has a parameter its self type does not say (object-lifetime/object-lifetime-default-
    // resolved-gat.rs); a slice of an unsized type in one is still refused)
    errors_at("trait Inner {}\ntrait Outer<'a, P> {\n    type Ty<P1, T: 'a + ?Sized, P2, U: ?Sized>;\n}\nimpl<'a, P> Outer<'a, P> for () {\n    type Ty<P1, T: 'a + ?Sized, P2, U: ?Sized> = ();\n}\nfn h<'r>(_: <() as Outer<'r, u8>>::Ty<(), dyn Inner, (), dyn Inner>) {}\nfn g<'r, X: Outer<'r, u8>>(_: X::Ty<(), dyn Inner, (), [u8]>) {}\nfn main() {}\n", &[], "unsized arguments of a generic associated type");
    errors_at("trait Inner {}\ntrait Outer {\n    type Ty<T: ?Sized, U: ?Sized>;\n}\nimpl Outer for () {\n    type Ty<T: ?Sized, U: ?Sized> = ();\n}\nfn g<X: Outer>(_: X::Ty<[dyn Inner], u8>) {}\nfn main() {}\n", &[(8, "the size for values of type `(dyn Inner + 'static)` cannot be known")], "a slice of trait objects as an argument");
}

#[test]
fn part91_references_to_fn_items_are_no_references_to_fn_pointers() {
    // (`&my_fn as _` where a `&for<'a, 'b> fn(&'a Event<'b>)` is expected: no coercion makes a reference to a fn item
    // one to a fn pointer (E0605, cast/func-pointer-issue-140491.rs), in a constant used or not, and in a body (rustc
    // 1.97))
    errors_at("fn my_fn(event: &Event<'_>) {}\n\nstruct Event<'a>(&'a ());\n\nfn main() {\n    const ptr: &fn(&Event<'_>) = &my_fn as _;\n}\n", &[(6, "non-primitive cast")], "a constant's value");
    errors_at("fn f(_: u8) {}\nfn main() {\n    let p = &f as &fn(u8);\n    let q: &fn(u8) = &f as _;\n}\n", &[(3, "non-primitive cast")], "a cast in a body");
    errors_at("fn f(_: u8) {}\nconst P: fn(u8) = f as fn(u8);\nconst Q: &fn(u8) = &(f as fn(u8));\nfn main() {\n    let g: fn(u8) = f;\n    let r = &g as &fn(u8);\n    let p = f as fn(u8);\n    let q = &f as *const _ as usize;\n    r(1);\n    p(2);\n    P(3);\n    Q(4);\n    let _ = q;\n}\n", &[], "fn items cast to fn pointers first, and fn pointers' references");
}

#[test]
fn part91_ambiguous_projections_at_their_place() {
    // (E0223 of `<&'iter I>::Item` in a where clause under a binder: at the projection, not the impl (typeck/issue-110052.rs,
    // rustc 1.97 at 5:30 here))
    errors_at("pub trait Validator<T> {}\n\nimpl<I> Validator<I> for ()\nwhere\n    for<'iter> dyn Validator<<&'iter I>::Item>:,\n{}\n\nfn main() {}\n", &[(5, "ambiguous associated type `Item`")], "a projection in a where clause");
}

#[test]
fn part91_gat_bounds_under_binders_of_their_own() {
    // (`type Gat<'a>: for<'b> Lengthen<Self::Gat<'b>>` and `type Gat<'a> = &'a str;` with only `impl<'a> Lengthen<&'a str>
    // for &'a str`: `&'a str: Lengthen<&'b str>` for every 'a and 'b, which the impl gives where they are one: "not
    // general enough" at the value (generic-associated-types/gat-bounds-not-checked-with-right-substitutions.rs, rustc
    // 1.97))
    errors_at("trait Lengthen<T> {\n    fn lengthen(self) -> T;\n}\n\nimpl<'a> Lengthen<&'a str> for &'a str {\n    fn lengthen(self) -> &'a str { self }\n}\n\ntrait Gat {\n    type Gat<'a>: for<'b> Lengthen<Self::Gat<'b>>;\n}\n\nimpl Gat for () {\n    type Gat<'a> = &'a str;\n}\n\nfn main() {}\n", &[(14, "implementation of `Lengthen` is not general enough")], "an impl for one lifetime");
    errors_at("trait Lengthen<T> {\n    fn lengthen(self) -> T;\n}\nimpl<'a, 'b> Lengthen<&'b u8> for &'a u8 {\n    fn lengthen(self) -> &'b u8 { &0 }\n}\nimpl<'a> Lengthen<&'a str> for &'a str {\n    fn lengthen(self) -> &'a str { self }\n}\ntrait Gat {\n    type Gat<'a>: for<'b> Lengthen<Self::Gat<'b>>;\n}\nimpl Gat for () {\n    type Gat<'a> = &'a u8;\n}\ntrait Plain {\n    type Gat<'a>: Lengthen<Self::Gat<'a>>;\n}\nimpl Plain for () {\n    type Gat<'a> = &'a str;\n}\nfn main() {}\n", &[], "an impl for two lifetimes, and a bound under no binder");
}

#[test]
fn part93_gat_lifetimes_bounded_by_static() {
    // (`type Y<'a: 'static>;` projected with a lifetime the struct or the fn does not bound by 'static: E0478 at the
    // projection (generic-associated-types/unsatisfied-item-lifetime-bound.rs, rustc 1.97); the impl's `where 'a:
    // 'static` is what the declaration's generic list asks, no stricter requirement (E0276))
    errors_at("pub trait X {\n    type Y<'a: 'static>;\n}\nimpl X for () {\n    type Y<'a> = &'a () where 'a: 'static;\n}\nstruct D<'a> { f: <() as X>::Y<'a> }\nfn main() {}\n", &[(7, "lifetime bound not satisfied")], "a struct's field");
    errors_at("pub trait X {\n    type Y<'a: 'static>;\n}\nimpl X for () {\n    type Y<'a> = &'a () where 'a: 'static;\n}\nfn g<'a>(_x: <() as X>::Y<'a>) {}\nfn main() {}\n", &[(7, "lifetime bound not satisfied")], "a fn's parameter");
    errors_at("pub trait X {\n    type Y<'a: 'static>;\n}\nimpl X for () {\n    type Y<'a> = &'a () where 'a: 'static;\n}\nstruct D<'a: 'static> { f: <() as X>::Y<'a> }\nstruct E { f: <() as X>::Y<'static> }\nfn g<'a>(_x: <() as X>::Y<'a>) where 'a: 'static {}\nfn main() {}\n", &[], "lifetimes bounded by 'static, and 'static itself");
}

#[test]
fn part94_impls_of_gats_bounded_by_static() {
    // (an impl's value of `type Y<'a: 'static>;` whose own generic list or where clause does not repeat the bound: E0478
    // at the value, whatever it names (rustc 1.97, generic-associated-types/unsatisfied-item-lifetime-bound.rs))
    errors_at("pub trait X {\n    type Y<'a: 'static>;\n}\nimpl X for () {\n    type Y<'a> = &'a ();\n}\nfn main() {}\n", &[(5, "lifetime bound not satisfied")], "a value naming the lifetime");
    errors_at("pub trait X {\n    type Y<'a: 'static>;\n}\nimpl X for () {\n    type Y<'b> = u8;\n}\nfn main() {}\n", &[(5, "lifetime bound not satisfied")], "a value naming none");
    errors_at("pub trait X {\n    type Y<'a: 'static>;\n}\nimpl X for () {\n    type Y<'a> = &'a () where 'a: 'static;\n}\nfn main() {}\n", &[], "the bound in a where clause");
    errors_at("pub trait X {\n    type Y<'a: 'static>;\n}\nimpl X for () {\n    type Y<'a: 'static> = &'a ();\n}\nfn main() {}\n", &[], "the bound in the generic list");
}

#[test]
fn part94_supertraits_implemented_for_other_lifetimes() {
    // (`impl<'a> T2<'static, 'a> for U<'a>` asks `U<'a>: T1<'static>` of `trait T2<'x, 'y>: T1<'x>`, and `impl<'a>
    // T1<'a> for U<'a>` gives it where 'a is 'static: E0803 at the self type (rustc 1.97,
    // traits/impl-of-supertrait-has-wrong-lifetime-parameters.rs); impls that give it, by one lifetime or a free one, are
    // fine)
    errors_at("trait T1<'x> {\n    fn x(&self) -> &'x isize;\n}\ntrait T2<'x, 'y>: T1<'x> {\n    fn y(&self) -> &'y isize;\n}\nstruct S<'a, 'b> {\n    a: &'a isize,\n    b: &'b isize,\n}\nimpl<'a, 'b> T1<'b> for S<'a, 'b> {\n    fn x(&self) -> &'b isize { self.b }\n}\nimpl<'a, 'b> T2<'b, 'a> for S<'a, 'b> {\n    fn y(&self) -> &'a isize { self.a }\n}\nstruct U<'a>(&'a u8);\nimpl<'a> T1<'a> for U<'a> {\n    fn x(&self) -> &'a isize { &0 }\n}\nimpl<'a> T2<'static, 'a> for U<'a> {\n    fn y(&self) -> &'a isize { &0 }\n}\nstruct V<'a>(&'a u8);\nimpl<'a, 'z> T1<'z> for V<'a> {\n    fn x(&self) -> &'z isize { &0 }\n}\nimpl<'a, 'q> T2<'q, 'a> for V<'a> {\n    fn y(&self) -> &'a isize { &0 }\n}\nfn main() {}\n", &[(21, "cannot infer an appropriate lifetime for lifetime parameter `'a`")], "'static for a parameter");
    errors_at("// Check that when we test the supertrait we ensure consistent use of\n// lifetime parameters. In this case, implementing T2<'a,'b> requires\n// an impl of T1<'a>, but we have an impl of T1<'b>.\n\ntrait T1<'x> {\n    fn x(&self) -> &'x isize;\n}\n\ntrait T2<'x, 'y> : T1<'x> {\n    fn y(&self) -> &'y isize;\n}\n\nstruct S<'a, 'b> {\n    a: &'a isize,\n    b: &'b isize\n}\n\nimpl<'a,'b> T1<'b> for S<'a, 'b> {\n    fn x(&self) -> &'b isize {\n        self.b\n    }\n}\n\nimpl<'a,'b> T2<'a, 'b> for S<'a, 'b> { //~ ERROR cannot infer an appropriate lifetime\n    fn y(&self) -> &'b isize {\n        self.b\n    }\n}\n\npub fn main() {\n}\n", &[(24, "cannot infer an appropriate lifetime for lifetime parameter `'b`")], "two parameters");
    errors_at("trait T1<'x> {\n    fn x(&self) -> &'x isize;\n}\ntrait T2<'x, 'y>: T1<'x> {\n    fn y(&self) -> &'y isize;\n}\nstruct S<'a, 'b> {\n    a: &'a isize,\n    b: &'b isize,\n}\nimpl<'a, 'b> T1<'b> for S<'a, 'b> {\n    fn x(&self) -> &'b isize { self.b }\n}\nimpl<'a, 'b> T2<'b, 'a> for S<'a, 'b> {\n    fn y(&self) -> &'a isize { self.a }\n}\nstruct U<'a>(&'a u8);\nimpl<'a> T1<'a> for U<'a> {\n    fn x(&self) -> &'a isize { &0 }\n}\nimpl<'a> T2<'a, 'a> for U<'a> {\n    fn y(&self) -> &'a isize { &0 }\n}\nstruct V<'a>(&'a u8);\nimpl<'a, 'z> T1<'z> for V<'a> {\n    fn x(&self) -> &'z isize { &0 }\n}\nimpl<'a, 'q> T2<'q, 'a> for V<'a> {\n    fn y(&self) -> &'a isize { &0 }\n}\nfn main() {}\n", &[], "impls that give the supertrait");
}

#[test]
fn part94_where_clauses_on_projections_whose_impl_asks_an_outlives() {
    // (`<() as Project<'a, 'b>>::Item: Eq` in a fn's where clause, with `impl<'a, 'b> Project<'a, 'b> for () where 'a:
    // 'b`: the fn must declare `'a: 'b`, E0803 at the bound otherwise (rustc 1.97,
    // regions/regions-normalize-in-where-clause-list.rs); 'static outlives every lifetime)
    errors_at("trait Project<'a, 'b> {\n    type Item;\n}\nimpl<'a, 'b> Project<'a, 'b> for ()\nwhere\n    'a: 'b,\n{\n    type Item = ();\n}\nfn bar<'a, 'b>() where <() as Project<'a, 'b>>::Item: Eq {}\nfn main() {}\n", &[(10, "cannot infer an appropriate lifetime for lifetime parameter `'a`")], "two lifetimes");
    errors_at("trait Project<'a, 'b> {\n    type Item;\n}\nimpl<'a, 'b> Project<'a, 'b> for ()\nwhere\n    'a: 'b,\n{\n    type Item = ();\n}\nfn bar<'a>() where <() as Project<'a, 'static>>::Item: Eq {}\nfn main() {}\n", &[(10, "cannot infer an appropriate lifetime for lifetime parameter `'a`")], "a lifetime outliving 'static");
    errors_at("trait Project<'a, 'b> {\n    type Item;\n}\nimpl<'a, 'b> Project<'a, 'b> for ()\nwhere\n    'a: 'b,\n{\n    type Item = ();\n}\nfn f1<'a: 'b, 'b>() where <() as Project<'a, 'b>>::Item: Eq {}\nfn f2<'a, 'b>() where 'a: 'b, <() as Project<'a, 'b>>::Item: Eq {}\nfn f3<'a>() where <() as Project<'static, 'a>>::Item: Eq {}\nfn f4<'a>() where <() as Project<'a, 'a>>::Item: Eq {}\nfn main() {}\n", &[], "declared, 'static, or one lifetime");
}

#[test]
fn part95_gat_values_against_their_declarations_lifetime_bounds() {
    // (`type Item<'a>: 'a;` asks the impl's value to outlive the GAT's own lifetime, and `type Item<'a>: 'static;` asks it
    // of the GAT's own lifetimes too: E0477 at the value (rustc 1.97,
    // generic-associated-types/unsatisfied-outlives-bound.rs); a where clause of the impl's is not read)
    errors_at("trait ATy {\n    type Item<'a>: 'a;\n}\nimpl<'b> ATy for &'b () {\n    type Item<'a> = &'b ();\n}\nfn main() {}\n", &[(5, "the type `&'b ()` does not fulfill the required lifetime")], "a lifetime of the impl's");
    errors_at("trait StaticTy {\n    type Item<'a>: 'static;\n}\nimpl StaticTy for () {\n    type Item<'a> = &'a ();\n}\nfn main() {}\n", &[(5, "the type `&'a ()` does not fulfill the required lifetime")], "the GAT's own lifetime against 'static");
    errors_at("pub trait A {\n    type Item<'a, 'c>: 'c;\n}\nimpl A for () {\n    type Item<'a, 'c> = &'a ();\n}\nfn main() {}\n", &[(5, "the type `&'a ()` does not fulfill the required lifetime")], "another of the GAT's own lifetimes");
    errors_at("pub trait Tr<'t> {\n    type I<'a>: 't;\n}\nimpl<'b> Tr<'b> for () {\n    type I<'a> = &'a ();\n}\nfn main() {}\n", &[(5, "the type `&'a ()` does not fulfill the required lifetime")], "the GAT's own lifetime against the trait's");
    errors_at("pub struct R<'x, 'y>(&'x (), &'y ());\npub trait A {\n    type Item<'a>: 'a;\n}\nimpl<'b> A for &'b () {\n    type Item<'a> = R<'a, 'static>;\n}\nimpl A for u8 {\n    type Item<'a> = &'a u8 where Self: 'a;\n}\nimpl A for &'static u8 {\n    type Item<'a> = &'static ();\n}\nimpl<'b: 'static> A for &'b u16 {\n    type Item<'a> = &'b ();\n}\npub trait S2 {\n    type Item<'a>: 'static;\n}\nimpl S2 for () {\n    type Item<'a> = ();\n}\nimpl S2 for u8 {\n    type Item<'a> = &'static str;\n}\nfn main() {}\n", &[], "values that outlive the bound");
}

#[test]
fn part95_gat_where_clauses_that_hold_whatever_the_lifetimes() {
    // (`where Self: 'a` of an impl without generics for `u8` holds for every 'a, and rustc accepts it though the
    // declaration does not write it; of an impl for `&'b u8` or `Vec<T>` it is stricter (E0276, rustc 1.97))
    errors_at("pub trait A {\n    type Item<'a>;\n}\nimpl A for u8 {\n    type Item<'a> = &'a u8 where Self: 'a;\n}\nfn main() {}\n", &[], "a type with no lifetime");
    errors_at("pub trait A {\n    type Item<'a>;\n}\nimpl<'b> A for &'b u8 {\n    type Item<'a> = &'a u8 where Self: 'a;\n}\nfn main() {}\n", &[(5, "impl has stricter requirements than trait")], "a reference");
    errors_at("pub trait A {\n    type Item<'a>;\n}\nimpl<T> A for Vec<T> {\n    type Item<'a> = &'a u8 where Self: 'a;\n}\nfn main() {}\n", &[(5, "impl has stricter requirements than trait")], "a type parameter");
}

#[test]
fn part95_gat_where_clauses_the_impl_must_repeat() {
    // (`type I<'a> where Self: 'a;`, and an impl's `type I<'a> = ..;` with no where clause: rustc asks the impl to repeat
    // the outlives, where it does not hold whatever the lifetimes are: E0477 of a self type with a lifetime, E0309 of
    // one with a type parameter, E0478 of lifetimes, at the value (rustc 1.97, generic-associated-types/issue-92033.rs);
    // one of a type with no lifetime, or with the where clause repeated, is fine)
    errors_at("struct Texture;\ntrait Surface {\n    type TextureIter<'a>: Iterator<Item = &'a Texture>\n    where\n        Self: 'a;\n}\nimpl<'s> Surface for &'s Texture {\n    type TextureIter<'a> = std::option::IntoIter<&'a Texture>;\n}\nfn main() {}\n", &[(8, "the type `&'s Texture` does not fulfill the required lifetime")], "a lifetime of the self type");
    errors_at("pub trait S {\n    type I<'a> where Self: 'a;\n}\nimpl<'s> S for &'s u8 {\n    type I<'a> = u8;\n}\nfn main() {}\n", &[(5, "the type `&'s u8` does not fulfill the required lifetime")], "a value naming no lifetime");
    errors_at("pub trait S {\n    type I<'a> where Self: 'a;\n}\nimpl<T> S for Vec<T> {\n    type I<'a> = u8;\n}\nfn main() {}\n", &[(5, "the parameter type `T` may not live long enough")], "a type parameter");
    errors_at("pub trait S<'t> {\n    type I<'a> where 't: 'a;\n}\nimpl<'s> S<'s> for u8 {\n    type I<'a> = u8;\n}\nfn main() {}\n", &[(5, "lifetime bound not satisfied")], "the trait's lifetime");
    errors_at("pub trait S {\n    type I<'a> where Self: 'a;\n}\nimpl S for u8 {\n    type I<'a> = &'a u8;\n}\nimpl<'s> S for &'s u16 {\n    type I<'a> = &'a u16 where Self: 'a;\n}\nimpl<T: 'static> S for Vec<T> {\n    type I<'a> = u8;\n}\nimpl S for &'static str {\n    type I<'a> = u8;\n}\nfn main() {}\n", &[], "outlives that hold");
}

#[test]
fn part95_lifetimes_only_an_impl_trait_result_names() {
    // (a lifetime that only the `impl Trait` result names (`use<'a>`, `+ 'a`) is early-bound, as rustc has it: a path
    // may write it (rustc 1.97, impl-trait/member-constraints/incomplete-constraint.rs); an unused one is late-bound)
    errors_at("fn new_defining_use<F: FnOnce(T) -> R, T, R>(_: F) {}\nfn rpit1<'a, 'b: 'b>(x: &'b ()) -> impl Sized + use<'a, 'b> {\n    new_defining_use(rpit1::<'a, 'b>);\n    x\n}\nfn r3<'a>(_x: ()) -> impl Sized + use<'a> {\n    let _ = r3::<'a>;\n}\nfn main() {}\n", &[], "use<..>");
    errors_at("fn unused<'a, 'b: 'b>(x: &'b ()) -> &'b () {\n    let _ = unused::<'a, 'b>;\n    x\n}\nfn main() {}\n", &[(2, "E0794")], "an unused lifetime");
}

#[test]
fn part95_review_gat_checks_in_other_shapes() {
    // (each checked with rustc 1.97: a generic list spaced `< 'a`; an attribute before the value, which is reported at
    // the value's line; an impl header split over lines; a self type through an alias that drops its lifetime, and an
    // outlives that the trait's type arguments imply, are fine)
    errors_at("pub trait A {\n    type X< 'a>: 'a;\n}\nimpl<'s> A for &'s () {\n    type X<'a> = &'s ();\n}\nfn main() {}\n", &[(5, "does not fulfill the required lifetime")], "spaced generic list");
    errors_at("pub trait A {\n    type X<'a>: 'a;\n}\nimpl<'s> A for &'s () {\n    #[doc = \"a value\"]\n    type X<'a> =\n        &'s ();\n}\nfn main() {}\n", &[(7, "does not fulfill the required lifetime")], "an attribute");
    errors_at("pub trait A {\n    type X<'a>;\n}\nimpl A for \n    &u8 {\n    type X<'a> = () where Self: 'a;\n}\nfn main() {}\n", &[(6, "impl has stricter requirements than trait")], "a header over lines");
    errors_at("pub type Erased<'s> = ();\npub trait A<T> {\n    type X<'a> where Self: 'a;\n}\nimpl<'s> A<&'s ()> for Erased<'s> {\n    type X<'a> = ();\n}\npub trait B<'x, T> {\n    type X<'a> where Self: 'x;\n}\nimpl<'s, 't> B<'s, &'s &'t ()> for &'t () {\n    type X<'a> = ();\n}\nfn main() {}\n", &[], "an alias, the trait's arguments");
}

#[test]
fn part96_implied_bounds_of_an_impls_self_type() {
    // (`&'a self` of `impl<K> M<K>` implies `K: 'a`, so a method's where clause may write `&'a K` (indexmap's
    // `binary_search_by`); without it, `&'a Self` in a bound needs `K: 'a` (E0309, rustc 1.97))
    errors_at("use std::cmp::Ordering;\npub struct M<K, V> {\n    k: Vec<K>,\n    v: Vec<V>,\n}\nimpl<K, V> M<K, V> {\n    pub fn bs<'a, F>(&'a self, f: F) -> usize\n    where\n        F: FnMut(&'a K, &'a V) -> Ordering,\n    {\n        let _ = f;\n        0\n    }\n}\nfn main() {}\n", &[], "a where clause");
    errors_at("pub struct M2<'b, K> {\n    k: &'b Vec<K>,\n}\nimpl<'b, K> M2<'b, K> {\n    pub fn f<'a, F: Fn(&'a &'b u8)>(&'a self, f: F) {\n        let _ = f;\n    }\n}\nimpl<K: Clone> M<K> {\n    pub fn g<'a, F>(&'a self, f: F) where F: FnMut(&'a K) {\n        let _ = f;\n    }\n}\npub struct M<K> {\n    k: Vec<K>,\n}\nfn main() {}\n", &[], "a lifetime of the self type, a bounded impl");
    errors_at("pub struct M<K> {\n    k: Vec<K>,\n}\nimpl<K> M<K> {\n    pub fn f<'a, F: Fn(&'a Self)>(f: F) {\n        let _ = f;\n    }\n}\nfn main() {}\n", &[(5, "the parameter type `K` may not live long enough")], "no receiver");
}

#[test]
fn part96_self_assoc_types_of_trait_impl_methods() {
    // (`fn next(&mut self) -> Option<Self::Item>` of `type Item = MutBorrowedBit<'a>`, invariant in 'a: the result is
    // the impl's 'a, not the `&mut self` borrow's (bit-vec's IterMut; rustc 1.97 accepts it); a reference to a local
    // returned as `Self::Item` is still E0515)
    errors_at("use std::cell::RefCell;\npub struct MutBorrowedBit<'a> {\n    vec: RefCell<&'a mut Vec<u8>>,\n}\npub struct IterMut<'a> {\n    vec: &'a mut Vec<u8>,\n}\nimpl<'a> IterMut<'a> {\n    fn get(&mut self) -> Option<MutBorrowedBit<'a>> {\n        None\n    }\n}\nimpl<'a> Iterator for IterMut<'a> {\n    type Item = MutBorrowedBit<'a>;\n    fn next(&mut self) -> Option<Self::Item> {\n        self.get()\n    }\n}\nfn main() {}\n", &[], "an invariant item");
    errors_at("pub struct It<'a> {\n    v: &'a [u8],\n}\nimpl<'a> Iterator for It<'a> {\n    type Item = &'a u8;\n    fn next(&mut self) -> Option<Self::Item> {\n        let x = 5u8;\n        Some(&x)\n    }\n}\nfn main() {}\n", &[(8, "E0515")], "a local");
}

#[test]
fn part96_fn_once_parameters_called_in_a_closure_are_held_by_value() {
    // (`|| Ok(f())` of `f: F` with `F: FnOnce() -> T` takes f by value, so the closure holds it and borrows nothing of
    // the fn's (once_cell's get_or_init, rustc 1.97 accepts it); of `F: Fn() -> T` the closure borrows f, which a
    // returned closure may not)
    errors_at("pub struct C<T> {\n    v: Option<T>,\n}\nimpl<T> C<T> {\n    pub fn a<F: FnOnce() -> T>(&self, f: F) -> &T {\n        match self.b(|| Ok::<T, u8>(f())) {\n            Ok(v) => v,\n            Err(_) => loop {},\n        }\n    }\n    pub fn b<F: FnOnce() -> Result<T, E>, E>(&self, f: F) -> Result<&T, E> {\n        let _ = f;\n        Ok(self.v.as_ref().unwrap())\n    }\n}\npub fn make<T, F: FnOnce() -> T>(f: F) -> impl FnOnce() -> T {\n    || f()\n}\npub fn boxed<T: 'static, F: 'static>(f: F) -> Box<dyn FnOnce() -> T> where F: FnOnce() -> T {\n    Box::new(|| f())\n}\nfn main() {}\n", &[], "FnOnce");
    errors_at(r#"struct Cell<T> { value: T }
impl<T> Cell<T> {
    fn get_or_init<F>(&self, f: F) -> &T
    where F: FnOnce() -> T,
    {
        match self.try_init(|| Ok::<T, u8>(f())) {
            Ok(value) => value,
            Err(_) => unreachable!(),
        }
    }
    fn try_init<F, E>(&self, f: F) -> Result<&T, E>
    where F: FnOnce() -> Result<T, E>,
    {
        let _ = f()?;
        Ok(&self.value)
    }
}
fn wrap<F: FnOnce() -> u8>(f: F) -> impl FnOnce() -> u8 { || f() }
fn main() {
    let cell = Cell { value: 42u8 };
    assert_eq!(*cell.get_or_init(|| 1), wrap(|| 42)());
}
"#, &[], "FnOnce instantiated with a Copy closure");
}

#[test]
fn part96_value_captures_are_not_what_a_closures_result_borrows() {
    // (`o.map(|i| &s[i..end])` with `end: usize`: the closure borrows `end` but reads it as a value, so the result,
    // which holds a reference, holds none to it (mime's `suffix`, rustc 1.97 accepts it); a `Map` that holds the
    // closure, returned, still borrows it (E0373))
    errors_at("pub fn f<'a>(s: &'a str, o: Option<usize>) -> Option<&'a str> {\n    let end = s.len();\n    o.map(|i| &s[i..end])\n}\npub struct M {\n    source: &'static str,\n    plus: Option<usize>,\n}\npub struct Name<'a> {\n    source: &'a str,\n}\nimpl M {\n    pub fn suffix<'a>(&'a self) -> Option<Name<'a>> {\n        let end = self.source.len();\n        self.plus.map(|idx| Name { source: &self.source[idx + 1..end] })\n    }\n}\nfn main() {}\n", &[], "a value capture");
    errors_at("pub fn bad<'a>(v: &'a Vec<u8>) -> impl Iterator<Item = u8> + 'a {\n    let end = 3u8;\n    v.iter().map(|x| x + end)\n}\nfn main() {}\n", &[(3, "closure may outlive the current function, but it borrows `end`")], "a returned Map");
}

#[test]
fn part96_review_captures_and_self_assoc_in_other_shapes() {
    // (each checked with rustc 1.97: a `let ref` of the capture in the closure borrows it (E0506 after); a `FnOnce +
    // Copy` parameter is copied by the call, so the returned closure borrows it; a GAT with lifetime arguments keeps
    // them apart, `Self::Out<'a>` is no `Self::Out<'b>`)
    errors_at("pub fn f() {\n    let mut n = 1u8;\n    let r = Some(()).map(|_| {\n        let ref x = n;\n        x\n    }).unwrap();\n    n = 2;\n    println!(\"{} {}\", r, n);\n}\nfn main() {}\n", &[(7, "cannot assign to `n` because it is borrowed")], "let ref");
    errors_at("pub fn make<F: FnOnce() + Copy>(f: F) -> impl FnOnce() { || f() }\nfn main() {}\n", &[(1, "")], "FnOnce + Copy");
    errors_at(r#"trait IndirectCopy: Copy {}
impl<T: Copy> IndirectCopy for T {}
fn make<F: FnOnce() -> u8 + IndirectCopy>(f: F) -> impl FnOnce() -> u8 { || f() }
fn main() { let _ = make(|| 42)(); }
"#, &[(3, "E0373")], "FnOnce with Copy inherited from a supertrait");
    errors_at(r#"fn wrap<F: FnOnce() -> u8>(f: F) -> impl FnOnce() -> u8 { || f() }
fn escapes() -> impl FnOnce() -> u8 {
    let local = 42u8;
    wrap(|| local)
}
fn main() { let _ = escapes()(); }
"#, &[(4, "borrows `local`")], "FnOnce wrapper holds a callback borrowing a local");
    errors_at("pub trait T {\n    type Out<'a>;\n    fn cast<'a, 'b>(x: Self::Out<'a>) -> Self::Out<'b>;\n}\nimpl T for () {\n    type Out<'a> = &'a u8;\n    fn cast<'a, 'b>(x: Self::Out<'a>) -> Self::Out<'b> {\n        x\n    }\n}\nfn main() {}\n", &[(8, "lifetime may not live long enough")], "a GAT's lifetimes");
}

#[test]
fn part97_copies_out_of_a_matched_reference() {
    // (a Copy value holding references read out through a pattern's binding of a reference (`*next`), or bound by value
    // where `mut` resets the binding mode (`Linked { mut next }`), holds what the place holds, not the loan of it: the
    // place may be assigned after (anyhow's Chain::next_back, rustc 1.97 accepts each))
    let state = "pub enum State<'a> {\n    Linked { next: Option<&'a u8> },\n    Other,\n}\npub struct Chain<'a> {\n    state: State<'a>,\n}\npub struct W<'a> {\n    next: Option<&'a u8>,\n}\npub struct C2<'a> {\n    state: W<'a>,\n}\n";
    errors_at(&format!("{state}impl<'a> Chain<'a> {{\n    pub fn a(&mut self) -> Option<&'a u8> {{\n        match &mut self.state {{\n            State::Linked {{ next }} => {{\n                let n = *next;\n                self.state = State::Other;\n                n\n            }}\n            State::Other => None,\n        }}\n    }}\n    pub fn b(&mut self) -> Option<&'a u8> {{\n        match &mut self.state {{\n            State::Linked {{ mut next }} => {{\n                let n = next.take();\n                self.state = State::Other;\n                n\n            }}\n            State::Other => None,\n        }}\n    }}\n    pub fn c(&mut self) -> Option<&'a u8> {{\n        let r = &mut self.state;\n        let n = match r {{\n            State::Linked {{ next }} => *next,\n            State::Other => None,\n        }};\n        self.state = State::Other;\n        n\n    }}\n}}\nimpl<'a> C2<'a> {{\n    pub fn d(&mut self) -> Option<&'a u8> {{\n        let W {{ next }} = &mut self.state;\n        let n = *next;\n        self.state = W {{ next: None }};\n        n\n    }}\n}}\nfn main() {{}}\n"), &[], "copies");
    // (a reference into the place itself still borrows it)
    errors_at("pub struct W {\n    next: Option<u8>,\n}\npub struct C {\n    state: W,\n}\nimpl C {\n    pub fn f(&mut self) -> u8 {\n        let W { next } = &mut self.state;\n        let r = &*next;\n        self.state = W { next: None };\n        r.unwrap_or(0)\n    }\n}\nfn main() {}\n", &[(11, "cannot assign to `self.state` because it is borrowed")], "a reference into it");
}

#[test]
fn part97_copy_captures_holding_references() {
    // (a capture of a Copy type that holds references, which the closure only reads as a value: the result holds what
    // the capture holds, not a borrow of it (jobserver's `.map(|&env| env::var_os(env).map(|var| (env, var)))`,
    // chrono's `parsed.to_naive_date().map(|d| (d, remainder))`, rustc 1.97 accepts each))
    errors_at("pub fn g(e: &'static str) -> Option<(&'static str, u8)> {\n    Some(1u8).map(|x| (e, x))\n}\npub fn h(e: &'static str) -> Option<(&'static str, u8)> {\n    let r = Some(1u8).map(|x| (e, x));\n    r\n}\npub fn f() -> Option<(&'static str, String)> {\n    [\"A\", \"B\"].iter().map(|&env| std::env::var(env).ok().map(|var| (env, var))).find_map(|p| p)\n}\npub fn p<'a>(s: &'a str) -> Result<(u8, &'a str), ()> {\n    let rem = &s[1..];\n    Ok::<u8, ()>(1).map(|d| (d, rem))\n}\nfn main() {}\n", &[], "value captures");
    // (what the capture holds is still checked, and a borrow of the capture itself still borrows it)
    errors_at("pub fn n<'a>(_: &'a u8) -> Option<(&'a str, u8)> {\n    let s = String::from(\"a\");\n    let e = s.as_str();\n    Some(1u8).map(|x| (e, x))\n}\npub fn m(e: &'static str) -> Option<(&'static &'static str, u8)> {\n    Some(1u8).map(|x| (&e, x))\n}\nfn main() {}\n", &[(4, "cannot return a reference to a local variable: `s`"), (7, "closure may outlive the current function, but it borrows `e`")], "what they hold");
}

#[test]
fn part97_moves_of_values_whose_shared_references_are_borrowed() {
    // (a borrow through a shared reference a value holds is not of the value: the value may be moved while it lives
    // (lock_api's `let raw = &s.mutex.raw; mem::forget(s);`, rustc's ignore_borrow))
    errors_at("pub struct M {\n    pub raw: u8,\n}\npub struct G<'a> {\n    pub m: &'a M,\n}\npub struct MG<'a> {\n    pub raw: &'a u8,\n}\npub fn map<'a>(s: G<'a>) -> MG<'a> {\n    let raw = &s.m.raw;\n    std::mem::forget(s);\n    MG { raw }\n}\nfn main() {}\n", &[], "shared");
    // (not through a field it owns, nor through a `&mut` it holds (E0505))
    errors_at("pub struct M {\n    pub raw: u8,\n}\npub struct G<'a> {\n    pub m: &'a M,\n    pub own: M,\n}\npub struct H<'a> {\n    pub m: &'a mut M,\n}\npub fn b<'a>(s: G<'a>) -> u8 {\n    let r = &s.own.raw;\n    drop(s);\n    *r\n}\npub fn c<'a>(s: H<'a>) -> u8 {\n    let r = &s.m.raw;\n    drop(s);\n    *r\n}\nfn main() {}\n", &[(13, "cannot move out of `s` because it is borrowed"), (18, "cannot move out of `s` because it is borrowed")], "owned and mutable");
}

#[test]
fn part97_matches_of_a_borrow_of_a_shared_reference() {
    // (`match &s` with `s: &B`, by a pattern that does not bind the whole: its bindings go through both references, so
    // they reborrow `*s` (rustc's `&**tmp`), not the borrow of s (rustls-pki-types' BytesInner::as_ref, rustc 1.97
    // accepts each))
    errors_at("pub enum B<'a> {\n    Owned(Vec<u8>),\n    Borrowed(&'a [u8]),\n}\nimpl B<'_> {\n    pub fn as_ref(&self) -> &[u8] {\n        match &self {\n            B::Owned(vec) => vec.as_ref(),\n            B::Borrowed(slice) => slice,\n        }\n    }\n}\npub fn k<'a>(s: &'a B) -> &'a [u8] {\n    match &s {\n        &B::Owned(ref v) => v,\n        _ => &[],\n    }\n}\npub fn m<'a>(s: &'a B) -> &'a [u8] {\n    if let B::Owned(v) = &s { v } else { &[] }\n}\nfn main() {}\n", &[], "through both");
    // (one that binds the whole, a `ref` binding of s itself, or through a `&mut`, borrows s (E0515))
    errors_at("pub enum B {\n    Owned(Vec<u8>),\n    Other,\n}\npub fn f<'a>(s: &'a B) -> &'a &'a B {\n    match &s { x => x }\n}\npub fn g<'a>(s: &'a B) -> &'a &'a B {\n    match &s { &ref y => y }\n}\npub fn h<'a>(s: &'a mut B) -> &'a [u8] {\n    match &s { B::Owned(v) => v, _ => &[] }\n}\nfn main() {}\n", &[(6, "cannot return a reference to a local variable: `s`"), (9, "cannot return a reference to a local variable: `s`"), (12, "cannot return a reference to a local variable: `s`")], "s itself");
}

#[test]
fn part97_mut_receivers_that_cannot_hold_an_arguments_borrow() {
    // (a `&mut self` method of a type with no lifetime and no type parameter stores no borrow its arguments make but a
    // 'static one: `dbg.field("description", &err)`, then `dbg.finish()` after err's buffer is gone (getrandom's
    // `impl Debug for Error`, rustc 1.97 accepts it))
    errors_at("use std::fmt;\npub struct E(u32);\nfn os_err(_e: i32, buf: &mut [u8]) -> Option<&str> {\n    core::str::from_utf8(&buf[..1]).ok()\n}\nimpl fmt::Debug for E {\n    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {\n        let mut dbg = f.debug_struct(\"Error\");\n        if self.0 > 0 {\n            dbg.field(\"os_error\", &self.0);\n            let mut buf = [0u8; 128];\n            if let Some(err) = os_err(1, &mut buf) {\n                dbg.field(\"description\", &err);\n            }\n        }\n        dbg.finish()\n    }\n}\nfn main() {}\n", &[], "no parameters");
    // (one whose method asks a 'static argument, or whose type has a lifetime parameter the argument's borrow is
    // for, still holds it (E0597))
    errors_at("pub struct P {\n    n: Vec<&'static str>,\n}\nimpl P {\n    pub fn add(&mut self, s: &'static str) {\n        self.n.push(s);\n    }\n}\npub fn b() {\n    let mut p = P { n: vec![] };\n    let s = String::from(\"a\");\n    p.add(&s);\n}\npub struct Q<'a> {\n    v: Vec<&'a str>,\n}\nimpl<'a> Q<'a> {\n    pub fn add(&mut self, s: &'a str) {\n        self.v.push(s);\n    }\n    pub fn len(&self) -> usize {\n        self.v.len()\n    }\n}\npub fn c() -> usize {\n    let mut q = Q { v: vec![] };\n    {\n        let s = String::from(\"a\");\n        q.add(&s);\n    }\n    q.len()\n}\nfn main() {}\n", &[(12, "`s` does not live long enough"), (29, "`s` does not live long enough")], "a lifetime");
}

#[test]
fn part97_two_phase_reborrows_in_generic_impls_and_nonnull_as_ref() {
    // (an implicit reborrow of `&mut self` passed to a fn is two-phase with the region check on too: `self.head` is
    // read while it is reserved (cordyceps' `CursorMut::new(self, self.head, 0)` in `impl<T> List<T>`); and
    // `NonNull::as_ref`'s result, of a lifetime of its own, does not borrow the pointer (cordyceps' List::front, rustc
    // 1.97 accepts each))
    errors_at("use core::ptr::NonNull;\npub struct List<T> {\n    head: Option<NonNull<T>>,\n}\npub struct CursorMut<'a, T> {\n    list: &'a mut List<T>,\n    cur: Option<NonNull<T>>,\n    i: usize,\n}\nimpl<'a, T> CursorMut<'a, T> {\n    fn new(list: &'a mut List<T>, cur: Option<NonNull<T>>, i: usize) -> Self {\n        Self { list, cur, i }\n    }\n}\nimpl<T> List<T> {\n    pub fn cursor_front_mut(&mut self) -> CursorMut<'_, T> {\n        CursorMut::new(self, self.head, 0)\n    }\n    pub fn front(&self) -> Option<&T> {\n        let head = self.head?;\n        let r = unsafe { head.as_ref() };\n        Some(r)\n    }\n}\nfn main() {}\n", &[], "two-phase");
    // (a write or a `&mut` of the place while it is reserved still conflicts (E0506, E0499))
    errors_at("pub struct L1<T> {\n    head: Option<T>,\n    n: usize,\n}\npub struct C1<'a, T> {\n    l: &'a mut L1<T>,\n    h: usize,\n}\nimpl<'a, T> C1<'a, T> {\n    fn new(l: &'a mut L1<T>, h: usize) -> Self {\n        C1 { l, h }\n    }\n    fn two(l: &'a mut L1<T>, _m: &mut usize) -> Self {\n        C1 { l, h: 0 }\n    }\n}\nimpl<T> L1<T> {\n    pub fn a(&mut self) -> C1<'_, T> {\n        C1::new(self, { self.n = 1; 0 })\n    }\n    pub fn b(&mut self) -> C1<'_, T> {\n        C1::two(self, &mut self.n)\n    }\n}\nfn main() {}\n", &[(19, "cannot assign to `self.n` because it is borrowed"), (22, "cannot borrow `*self` as mutable more than once at a time")], "reserved");
}

#[test]
fn part98_iterator_methods_of_mut_references_to_type_parameters_in_macros() {
    // (a by-value method of `Iterator` called on `&mut L` with `L: Iterator`, written by a macro: the impl for `&mut I`
    // takes the reference (either's `wrap_either!(&mut self.inner => .all(f))`, rustc 1.97 accepts each))
    errors_at("pub enum Either<L, R> {\n    Left(L),\n    Right(R),\n}\nuse Either::*;\nmacro_rules! wrap_either {\n    ($value:expr => $( $tail:tt )*) => {\n        match $value {\n            Left(inner) => inner.map(Left) $($tail)*,\n            Right(inner) => inner.map(Right) $($tail)*,\n        }\n    };\n}\npub struct IterEither<L, R> {\n    inner: Either<L, R>,\n}\nimpl<L, R> Iterator for IterEither<L, R>\nwhere\n    L: Iterator,\n    R: Iterator,\n{\n    type Item = Either<L::Item, R::Item>;\n    fn next(&mut self) -> Option<Self::Item> {\n        None\n    }\n    fn all<F>(&mut self, f: F) -> bool\n    where\n        F: FnMut(Self::Item) -> bool,\n    {\n        wrap_either!(&mut self.inner => .all(f))\n    }\n}\nmacro_rules! w0 {\n    ($v:ident) => {\n        $v.count()\n    };\n}\npub fn g<L: Iterator>(r: &mut L) -> usize {\n    w0!(r)\n}\nfn main() {}\n", &[], "&mut L");
    // (through a shared reference, the method still moves L out (E0507; rustc 1.97 reports it in the macro, at the
    // `$v` of line 3, from the call at line 7, and zustc does too since part 127))
    errors_at("macro_rules! w0 {\n    ($v:ident) => {\n        $v.count()\n    };\n}\npub fn f<L: Iterator>(r: &L) -> usize {\n    w0!(r)\n}\nfn main() {}\n", &[(3, "cannot move out of a shared reference")], "&L");
    // (nor through a `&` above the `&mut`, among the receiver's references or in its place: the `&mut` cannot be
    // reborrowed from behind it (rustc 1.97's E0596 at lines 7, 14 and 21; `&mut self` at line 17 is accepted))
    errors_at("macro_rules! w0 {\n    ($v:expr) => {\n        $v.count()\n    };\n}\npub fn f<L: Iterator>(r: &&mut L) -> usize {\n    w0!(r)\n}\npub struct S<'a, L> {\n    it: &'a mut L,\n}\nimpl<'a, L: Iterator> S<'a, L> {\n    pub fn k(&self) -> usize {\n        w0!(self.it)\n    }\n    pub fn m(&mut self) -> usize {\n        w0!(self.it)\n    }\n}\npub fn c(r: &&mut std::slice::Iter<'_, u8>) -> usize {\n    r.count()\n}\nfn main() {}\n", &[(7, "cannot move out of a shared reference"), (14, "cannot move out of a shared reference"), (21, "cannot move out of a shared reference")], "& &mut L");
}

#[test]
fn part98_closures_that_copy_items_out() {
    // (an adapter or a `find_map` whose closure takes the items' referents by value (`|&e| ..`, `|&(_, s)| s`, `|e| *e`):
    // what it makes holds what the items point to, not the borrow of the collection (rustc 1.97 accepts each))
    errors_at("pub fn a(v: Vec<&'static str>) -> Vec<&'static str> {\n    v.iter().map(|&e| e).collect()\n}\npub fn d(v: Vec<&'static str>) -> Option<&'static str> {\n    v.iter().find_map(|&e| Some(e))\n}\npub fn e(v: Vec<&'static str>) -> Option<(&'static str, u8)> {\n    v.iter().map(|&e| Some(1u8).map(|x| (e, x))).find_map(|p| p)\n}\npub fn f(v: Vec<&'static str>) -> Option<&'static str> {\n    v.iter().map(|e| *e).next()\n}\npub fn k(v: Vec<(u8, &'static str)>) -> Option<&'static str> {\n    v.iter().map(|&(_, s)| s).next()\n}\npub fn h(v: Vec<&'static str>, n: &str) -> Option<&'static str> {\n    v.iter().filter(|e| e.len() > n.len()).map(|&e| e).next()\n}\nfn main() {}\n", &[], "copies");
    // (what the items point to is still checked, and a closure that keeps the item's reference, or borrows through it,
    // still borrows the collection (E0515))
    errors_at("pub fn n<'a>(_x: &'a u8) -> Option<&'a str> {\n    let s = String::from(\"a\");\n    let v = vec![s.as_str()];\n    v.iter().map(|&e| e).next()\n}\npub fn m<'a>(_x: &'a u8) -> Option<&'a &'a str> {\n    let v: Vec<&'static str> = vec![\"a\"];\n    v.iter().map(|e| e).next()\n}\npub fn g(v: Vec<String>) -> Option<&'static str> {\n    v.iter().map(|e| e.as_str()).next()\n}\nfn main() {}\n", &[(4, "`s` is dropped"), (8, "`v` is dropped"), (11, "`v` is dropped")], "borrows");
    // (and what the copying closure captures by reference, its result holds (E0373, rustc 1.97 at lines 3 and 7))
    errors_at("pub fn a<'a>() -> Vec<&'a u8> {\n    let v: Vec<u8> = vec![0, 1];\n    v.iter().map(|&e| &v[e as usize]).collect()\n}\npub fn b<'a>() -> Option<&'a u8> {\n    let v: Vec<u8> = vec![0, 1];\n    v.iter().find_map(|&e| v.get(e as usize))\n}\nfn main() {}\n", &[(3, "closure may outlive the current function"), (7, "closure may outlive the current function")], "captures");
}

#[test]
fn part98_nonnull_and_phantomdata_are_copy_whatever_their_argument() {
    // (a by-value method through a reference of `NonNull<T>`, or of an `Option<NonNull<T>>`, copies it: std's
    // `NonNull<T>` is Copy whatever T is (hashlink's `(*node.as_ptr())` and `self.values.as_ptr()`, rustc 1.97 accepts
    // each))
    errors_at("use std::ptr::{self, NonNull};\npub struct Node<K> {\n    k: K,\n}\nimpl<K> Node<K> {\n    fn key(&self) -> &K {\n        &self.k\n    }\n}\npub fn f<'a, K>(node: &'a NonNull<Node<K>>) -> &'a K {\n    unsafe { (*node.as_ptr()).key() }\n}\ntrait OptNonNullExt<T> {\n    fn as_ptr(self) -> *mut T;\n}\nimpl<T> OptNonNullExt<T> for Option<NonNull<T>> {\n    fn as_ptr(self) -> *mut T {\n        match self {\n            Some(ptr) => ptr.as_ptr(),\n            None => ptr::null_mut(),\n        }\n    }\n}\npub struct E<'a, K> {\n    values: &'a mut Option<NonNull<Node<K>>>,\n}\nimpl<'a, K> E<'a, K> {\n    pub fn g(&mut self) -> *mut Node<K> {\n        self.values.as_ptr()\n    }\n}\nfn main() {}\n", &[], "copies");
    // (an `Option<String>`, or a type of the program that is not Copy, still moves out (E0507))
    errors_at("pub fn a(o: &Option<String>) -> usize {\n    o.unwrap().len()\n}\npub struct W<T>(T);\nimpl<T> W<T> {\n    fn take(self) -> T {\n        self.0\n    }\n}\npub fn b(w: &W<String>) -> String {\n    w.take()\n}\nfn main() {}\n", &[(2, "cannot move out of a shared reference"), (11, "cannot move out of a shared reference")], "moves");
}

#[test]
fn part99_borrows_through_raw_pointers_of_temporaries() {
    // (`&*p.as_ptr()`: a reference to what a temporary raw pointer points to, which the temporary does not own
    // (hashlink's `&*(*self.values.as_ptr()).links.value.prev.as_ptr()` in `LinkedHashMap::back`, rustc 1.97 accepts
    // each))
    errors_at("use std::ptr::NonNull;\npub fn a<'a>(p: NonNull<u8>) -> &'a u8 {\n    unsafe {\n        let r = &*p.as_ptr();\n        r\n    }\n}\npub fn d<'a, K>(p: NonNull<(K, u16)>) -> (&'a K, &'a u16) {\n    unsafe {\n        let r = &*p.as_ptr();\n        let (x, y) = r;\n        (x, y)\n    }\n}\nfn main() {}\n", &[], "raw");
    // (what a temporary Box owns still goes away with it (E0515))
    // (and `&*` of a method's `&mut T` result, a reference whose referent is not the temporary's (thread_local's
    // `&*unsafe { &mut *value_ptr }.write(data)`, rustc 1.97 accepts it))
    errors_at("use std::cell::UnsafeCell;\nuse std::mem::MaybeUninit;\npub struct Entry<T> {\n    value: UnsafeCell<MaybeUninit<T>>,\n}\nimpl<T> Entry<T> {\n    pub fn insert(&self, data: T) -> &T {\n        let value_ptr = self.value.get();\n        let data_ref = &*unsafe { &mut *value_ptr }.write(data);\n        data_ref\n    }\n}\nfn main() {}\n", &[], "write");
    errors_at("pub fn e<'a>() -> &'a u8 {\n    let r = &*Box::new(1u8);\n    r\n}\nfn main() {}\n", &[(3, "cannot return reference to temporary value")], "box");
}

#[test]
fn part99_generic_structs_that_cannot_hold_this_bodys_closures() {
    // (a value of a generic struct of the program whose fields, as the instance has them, cannot hold a closure: a type
    // parameter is the caller's, never the type of a closure this body makes (cordyceps' `self.try_lock_consumer().map(|_|
    // Consumer { q: self })` in `impl<T> MpscQueue<T>`, rustc 1.97 accepts each))
    errors_at("pub struct Q<T> {\n    v: T,\n    locked: bool,\n}\npub struct Consumer<'a, T> {\n    q: &'a Q<T>,\n}\nimpl<T> Q<T> {\n    fn try_lock_consumer(&self) -> Option<()> {\n        if self.locked { None } else { Some(()) }\n    }\n    pub fn try_consume(&self) -> Option<Consumer<'_, T>> {\n        self.try_lock_consumer().map(|_| Consumer { q: self })\n    }\n}\npub struct E<'a, T> {\n    r: &'a T,\n    n: u8,\n}\npub fn d<'a, T>(t: &'a T) -> Option<E<'a, T>> {\n    let n = 3u8;\n    Some(()).map(|_| E { r: t, n })\n}\nfn main() {}\n", &[], "generic");
    // (one whose field holds the closure itself, or a boxed one, still borrows what it captures: zustc reports it at
    // both closures of each line, rustc once, on the line)
    errors_at("pub struct W<F> {\n    f: F,\n}\npub fn b() -> Option<W<impl Fn() -> u8>> {\n    let x = 1u8;\n    Some(()).map(|_| W { f: || x })\n}\npub struct D<'a> {\n    f: Box<dyn Fn() -> u8 + 'a>,\n}\npub fn c<'a>(_v: &'a u8) -> D<'a> {\n    let x = 1u8;\n    Some(()).map(|_| D { f: Box::new(|| x) }).unwrap()\n}\nfn main() {}\n", &[(6, "closure may outlive"), (6, "closure may outlive"), (13, "closure may outlive"), (13, "closure may outlive")], "closure");
    // (fields of the prelude's types and raw pointers, read by their instances' fields too: cordyceps' `MpscQueue<T>`
    // with `AtomicPtr<T>`, `UnsafeCell<*mut T>` and `NonNull<T>` fields, rustc 1.97 accepts it)
    errors_at("use std::cell::UnsafeCell;\nuse std::ptr::NonNull;\nuse std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};\npub struct Links<T> {\n    next: AtomicPtr<T>,\n}\npub unsafe trait Linked<L> {\n    type Handle;\n}\n#[repr(align(64))]\npub struct CachePadded<T>(T);\npub struct MpscQueue<T: Linked<Links<T>>> {\n    head: CachePadded<AtomicPtr<T>>,\n    tail: CachePadded<UnsafeCell<*mut T>>,\n    has_consumer: CachePadded<AtomicBool>,\n    stub_is_static: bool,\n    stub: NonNull<T>,\n}\npub struct Consumer<'q, T: Linked<Links<T>>> {\n    q: &'q MpscQueue<T>,\n}\nimpl<T: Linked<Links<T>>> MpscQueue<T> {\n    fn try_lock_consumer(&self) -> Option<()> {\n        if self.has_consumer.0.swap(true, Ordering::AcqRel) { None } else { Some(()) }\n    }\n    pub fn try_consume(&self) -> Option<Consumer<'_, T>> {\n        self.try_lock_consumer().map(|_| Consumer { q: self })\n    }\n}\nfn main() {}\n", &[], "prelude fields");
    // (a prelude type whose type argument is the closure still holds it (rustc 1.97's E0597 at lines 4 and 8): zustc
    // reports it at both closures of each line, as the constructor's result holds its argument of a type parameter)
    errors_at("use std::cell::{Cell, UnsafeCell};\npub fn a() -> Option<Cell<impl Fn() -> u8>> {\n    let x = 1u8;\n    Some(()).map(|_| Cell::new(|| x))\n}\npub fn b() -> Option<UnsafeCell<impl Fn() -> u8>> {\n    let x = 1u8;\n    Some(()).map(|_| UnsafeCell::new(|| x))\n}\nfn main() {}\n", &[(4, "closure may outlive"), (4, "closure may outlive"), (8, "closure may outlive"), (8, "closure may outlive")], "prelude closure");
}

#[test]
fn part99_copy_captures_of_fields() {
    // (a closure's capture of a field of a local (edition 2021's disjoint fields), of a Copy type that holds references
    // and that its body reads as a value only: what the result holds of it is what the local holds (syn's
    // `self.s.get(self.i).map(|&b| (b, Cursor { s: self.s, i: self.i + 1 }))`, rustc 1.97 accepts each))
    errors_at("#[derive(Clone, Copy)]\npub struct Cursor<'a> {\n    s: &'a [u8],\n    i: usize,\n}\nimpl<'a> Cursor<'a> {\n    pub fn punct(self) -> Option<(u8, Cursor<'a>)> {\n        self.s.get(self.i).map(|&b| (b, Cursor { s: self.s, i: self.i + 1 }))\n    }\n    pub fn rest(self) -> Option<&'a [u8]> {\n        Some(self.i).map(|i| &self.s[i..])\n    }\n}\nfn main() {}\n", &[], "fields");
    // (a field the body borrows, or one of a type that holds no reference borrowed, is still the closure's (E0373))
    errors_at("#[derive(Clone, Copy)]\npub struct Cursor<'a> {\n    s: &'a [u8],\n    i: usize,\n}\nimpl<'a> Cursor<'a> {\n    pub fn index(self) -> Option<&'a usize> {\n        Some(0).map(|_| &self.i)\n    }\n    pub fn whole(self) -> Option<&'a &'a [u8]> {\n        Some(0).map(|_| &self.s)\n    }\n}\nfn main() {}\n", &[(8, "closure may outlive the current function, but it borrows `self.i`"), (11, "closure may outlive the current function, but it borrows `self.s`")], "borrowed fields");
}

#[test]
fn part99_copies_out_of_overloaded_derefs() {
    // (`*sc` of a `Deref` type whose target is Copy: a copy of what sc holds, not a borrow of sc (syn's
    // `input.step(|cursor| { let mut cursor = *cursor; .. })`, rustc 1.97 accepts each))
    errors_at("use std::ops::Deref;\n#[derive(Clone, Copy)]\npub struct Cursor<'a> {\n    s: &'a [u8],\n    i: usize,\n}\nimpl<'a> Cursor<'a> {\n    pub fn punct(self) -> Option<(u8, Cursor<'a>)> {\n        if self.i < self.s.len() { Some((self.s[self.i], Cursor { s: self.s, i: self.i + 1 })) } else { None }\n    }\n}\npub struct StepCursor<'c> {\n    cursor: Cursor<'c>,\n}\nimpl<'c> Deref for StepCursor<'c> {\n    type Target = Cursor<'c>;\n    fn deref(&self) -> &Cursor<'c> {\n        &self.cursor\n    }\n}\npub fn a<'c>(sc: StepCursor<'c>) -> Cursor<'c> {\n    let c = *sc;\n    c\n}\npub fn b<'c>(cursor: StepCursor<'c>) -> Option<Cursor<'c>> {\n    let mut cursor = *cursor;\n    for i in 0..3 {\n        match cursor.punct() {\n            Some((p, rest)) => {\n                if p == 0 {\n                    break;\n                } else if i == 2 {\n                    return Some(rest);\n                }\n                cursor = rest;\n            }\n            None => break,\n        }\n    }\n    None\n}\npub fn c<'c>(sc: StepCursor<'c>) -> Cursor<'c> {\n    let c = *sc;\n    drop(sc);\n    c\n}\nfn main() {}\n", &[], "copies");
    // (a borrow through the deref still borrows the local, and the copy holds what the local holds (E0515))
    errors_at("use std::ops::Deref;\n#[derive(Clone, Copy)]\npub struct Cursor<'a> {\n    s: &'a [u8],\n}\npub struct StepCursor<'c> {\n    cursor: Cursor<'c>,\n}\nimpl<'c> Deref for StepCursor<'c> {\n    type Target = Cursor<'c>;\n    fn deref(&self) -> &Cursor<'c> {\n        &self.cursor\n    }\n}\npub fn a<'c>(sc: StepCursor<'c>) -> &'c Cursor<'c> {\n    &*sc\n}\npub fn b<'c>(_x: &'c u8) -> Cursor<'c> {\n    let v = vec![1u8];\n    let sc = StepCursor { cursor: Cursor { s: &v } };\n    *sc\n}\nfn main() {}\n", &[(16, "`sc` is dropped"), (21, "`v` is dropped")], "borrows");
}

#[test]
fn part99_returned_borrows_through_overloaded_derefs() {
    // (`&*w` of a `Deref` type, the program's or `Rc`, returned: the deref borrows w, which the function owns (E0515,
    // rustc 1.97 at lines 10, 13, 16 and 19); through a reference parameter it does not)
    errors_at("use std::ops::Deref;\npub struct W(u8);\nimpl Deref for W {\n    type Target = u8;\n    fn deref(&self) -> &u8 {\n        &self.0\n    }\n}\npub fn a(w: W) -> &'static u8 {\n    &*w\n}\npub fn b(w: W) -> &'static u8 {\n    return &*w;\n}\npub fn c(w: W) -> Option<&'static u8> {\n    Some(&*w)\n}\npub fn d(w: std::rc::Rc<u8>) -> &'static u8 {\n    &*w\n}\npub fn e<'a>(w: &'a W) -> &'a u8 {\n    &**w\n}\npub fn f(w: W) -> &'static u8 {\n    &(*w)\n}\nfn main() {}\n", &[(10, "`w` is dropped"), (13, "`w` is dropped"), (16, "`w` is dropped"), (19, "`w` is dropped"), (25, "`w` is dropped")], "derefs");
    // (a temporary Box's content reached through its `as_ref`, and a local Vec's element through `first`, are still
    // the temporary's and the local's (E0515, rustc 1.97 at lines 3 and 8); through a reference parameter it is not)
    errors_at("pub fn b() -> &'static u8 {\n    let r = &*Box::new(1u8).as_ref();\n    r\n}\npub fn c() -> &'static u8 {\n    let v = vec![1u8];\n    let r = &*v.first().unwrap();\n    r\n}\npub fn d<'a>(v: &'a Vec<u8>) -> &'a u8 {\n    let r = &*v.first().unwrap();\n    r\n}\nfn main() {}\n", &[(3, "cannot return reference to temporary value"), (8, "`v` is dropped")], "owners");
}

#[test]
fn part100_builtin_methods_through_mut_references_to_shared_references() {
    // (a slice's or a str's method through `&mut &'a [u8]` (`s.split_at(i)`, `&**s`): the reborrow lives as long as the
    // shared reference it is through, not the `&mut` (quick-xml's `self.split_at(i)` in `impl XmlSource<'a> for &'a
    // [u8]`, rustc 1.97 accepts each))
    errors_at("pub trait Src<'a> {\n    fn read(&mut self, i: usize) -> &'a [u8];\n}\nimpl<'a> Src<'a> for &'a [u8] {\n    fn read(&mut self, i: usize) -> &'a [u8] {\n        let (bytes, rest) = self.split_at(i);\n        *self = rest;\n        bytes\n    }\n}\npub fn f<'a>(s: &mut &'a [u8]) -> &'a [u8] {\n    let (b, r) = s.split_at(1);\n    *s = r;\n    b\n}\npub fn g<'a>(s: &mut &'a [u8]) -> &'a [u8] {\n    let b = &s[..1];\n    b\n}\npub fn h<'a>(s: &mut &'a [u8]) -> &'a u8 {\n    s.first().unwrap()\n}\npub fn k<'a>(s: &mut &'a str) -> &'a str {\n    let r = s.trim();\n    r\n}\nfn main() {}\n", &[], "shared");
    // (through a `&mut` the reborrow lives no longer than the reference it is behind, and a shared one's region is
    // still its own (rustc 1.97 at lines 2, 5 and 8))
    errors_at("pub fn a<'a, 'm>(s: &'m &'a mut [u8]) -> &'a [u8] {\n    s.split_at(1).0\n}\npub fn b<'a, 'm>(s: &'m mut &'a mut [u8]) -> &'a [u8] {\n    s.split_at(1).0\n}\npub fn c<'a>(v: &'a [u8]) -> &'static [u8] {\n    v.split_at(1).0\n}\npub fn d<'a, 'm>(s: &'m mut &'a str) -> &'m str {\n    s.trim()\n}\nfn main() {}\n", &[(2, "`'m` must outlive `'a`"), (5, "`'m` must outlive `'a`"), (8, "`'a` must outlive `'static`")], "mut");
}

#[test]
fn part100_deref_only_captures_of_shared_reference_locals() {
    // (a closure's capture of a local that is a shared reference, used through derefs only (`|&(a, b)| Name { source:
    // &source.as_ref()[a..b] }` with `source: &'a Source` bound by a match): edition 2021 captures `*source` by
    // reference, a reborrow of what it points to (mime's `Params::next`, rustc 1.97 accepts it))
    errors_at("pub enum Source {\n    Atom(u8, &'static str),\n    Dynamic(String),\n}\nimpl Source {\n    fn as_ref(&self) -> &str {\n        match *self {\n            Source::Atom(_, s) => s,\n            Source::Dynamic(ref s) => s,\n        }\n    }\n}\npub struct Name<'a> {\n    source: &'a str,\n}\npub enum Inner<'a> {\n    Custom { source: &'a Source, params: std::slice::Iter<'a, (usize, usize)> },\n    None,\n}\npub struct Params<'a>(Inner<'a>);\nimpl<'a> Iterator for Params<'a> {\n    type Item = Name<'a>;\n    fn next(&mut self) -> Option<Name<'a>> {\n        match self.0 {\n            Inner::Custom { source, ref mut params } => params.next().map(|&(a, b)| Name { source: &source.as_ref()[a..b] }),\n            Inner::None => None,\n        }\n    }\n}\npub fn f<'a>(source: &'a Source, it: &mut std::slice::Iter<'a, (usize, usize)>) -> Option<&'a str> {\n    it.next().map(|&(a, b)| &source.as_ref()[a..b])\n}\nfn main() {}\n", &[], "deref");
    // (a closure that uses the reference itself still borrows it (E0373), and what it points to is still checked
    // (E0515, rustc 1.97 at lines 9 and 16))
    errors_at("pub struct S(String);\nimpl S {\n    fn get(&self) -> &str {\n        &self.0\n    }\n}\npub fn a<'a>(o: Option<&'a S>, it: Option<u8>) -> Option<&'a &'a S> {\n    match o {\n        Some(source) => it.map(|_| &source),\n        None => None,\n    }\n}\npub fn b<'a>(_x: &'a u8, it: Option<u8>) -> Option<&'a str> {\n    let st = S(String::from(\"x\"));\n    match Some(&st) {\n        Some(source) => it.map(|_| source.get()),\n        None => None,\n    }\n}\nfn main() {}\n", &[(9, "closure may outlive the current function, but it borrows `source`"), (16, "`st` is dropped")], "borrows");
}

#[test]
fn part100_by_value_captures_of_adapter_closures() {
    // (an adapter's closure that holds a capture by value (`it.map(|_| r)` with `r = st.as_str()`): its result holds
    // what the capture holds (E0515, rustc 1.97 at lines 4, 9 and 14; the first was missed))
    errors_at("pub fn e1<'a>(_x: &'a u8, it: Option<u8>) -> Option<&'a str> {\n    let st = String::from(\"x\");\n    let r = st.as_str();\n    it.map(|_| r)\n}\npub fn e2<'a>(_x: &'a u8, it: Option<u8>) -> Option<(&'a str, u8)> {\n    let st = String::from(\"x\");\n    let r = st.as_str();\n    it.map(|x| (r, x))\n}\npub fn e3<'a>(_x: &'a u8) -> Option<(&'a str, u8)> {\n    let st = String::from(\"x\");\n    let r = st.as_str();\n    Some(1u8).map(|x| (r, x))\n}\nfn main() {}\n", &[(4, "`st` is dropped"), (9, "`st` is dropped"), (14, "`st` is dropped")], "held");
}

#[test]
fn part100_returns_of_match_arms_at_their_values() {
    // (a fn's tail `match` whose arm returns a borrow of a local: at the arm's value, as rustc 1.97 reports it, not
    // at the match's scrutinee or the fn; the arm's closure holding the reference by value was missed)
    errors_at("pub struct S(String);\nimpl S {\n    fn get(&self) -> &str {\n        &self.0\n    }\n}\npub fn b<'a>(_x: &'a u8, it: Option<u8>) -> Option<&'a str> {\n    let st = S(String::from(\"x\"));\n    match Some(&st) {\n        Some(source) => {\n            let r = source;\n            it.map(|_| r.get())\n        }\n        None => None,\n    }\n}\npub fn c<'a>(_x: &'a u8, it: Option<u8>) -> Option<&'a str> {\n    let st = S(String::from(\"x\"));\n    match Some(&st) {\n        Some(source) => {\n            let r = source.get();\n            it.map(|_| r)\n        }\n        None => None,\n    }\n}\nfn main() {}\n", &[(12, "`st` is dropped"), (22, "`st` is dropped")], "closures");
    errors_at("pub struct S(String);\nimpl S {\n    fn get(&self) -> &str {\n        &self.0\n    }\n}\npub fn d<'a>(_x: &'a u8) -> Option<&'a str> {\n    let st = S(String::from(\"x\"));\n    match Some(&st) {\n        Some(source) => {\n            let r = source.get();\n            Some(r)\n        }\n        None => None,\n    }\n}\npub fn e<'a>(_x: &'a u8, it: Option<u8>) -> Option<&'a str> {\n    let st = S(String::from(\"x\"));\n    let r = st.get();\n    it.map(|_| r)\n}\nfn main() {}\n", &[(12, "`st` is dropped"), (20, "`st` is dropped")], "blocks");
    errors_at("pub struct S(String);\nimpl S {\n    fn get(&self) -> &str {\n        &self.0\n    }\n}\npub fn b<'a>(_x: &'a u8, it: Option<u8>) -> Option<&'a str> {\n    let st = S(String::from(\"x\"));\n    let source = &st;\n    it.map(|_| source.get())\n}\npub fn c<'a>(_x: &'a u8) -> Option<&'a str> {\n    let st = S(String::from(\"x\"));\n    match Some(&st) {\n        Some(source) => Some(source.get()),\n        None => None,\n    }\n}\nfn main() {}\n", &[(10, "`st` is dropped"), (15, "`st`")], "lets");
}

#[test]
fn part100_derived_clones_of_places() {
    // (a derived `Clone`'s `clone()` of a place, through a guard's `Deref` (`Data::clone(&lock)`, `(*lock).clone()`):
    // a copy of what the place holds, not a borrow of it, which may be stored back into the guard
    // (signal-hook-registry's `SignalData::clone(&lock)` then `lock.store(sigdata)`, rustc 1.97 accepts each))
    errors_at("use std::ops::Deref;\nuse std::sync::Arc;\n#[derive(Clone)]\npub struct Data {\n    v: Vec<Arc<dyn Fn() + Send + Sync>>,\n    n: u32,\n}\npub struct Guard<'a, T> {\n    data: &'a T,\n    slot: Option<Box<T>>,\n}\nimpl<'a, T> Deref for Guard<'a, T> {\n    type Target = T;\n    fn deref(&self) -> &T {\n        self.data\n    }\n}\nimpl<'a, T> Guard<'a, T> {\n    pub fn store(&mut self, val: T) {\n        self.slot = Some(Box::new(val));\n    }\n}\npub fn f(d: &Data) {\n    let mut lock = Guard { data: d, slot: None };\n    let mut sd = Data::clone(&lock);\n    sd.n += 1;\n    lock.store(sd);\n}\npub fn g(d: &Data) {\n    let mut lock = Guard { data: d, slot: None };\n    let mut sd = (*lock).clone();\n    sd.n += 1;\n    lock.store(sd);\n}\nfn main() {}\n", &[], "guard");
    // (the copy holds what the original does: a clone of a struct that borrows a local, returned, is E0515 (rustc 1.97
    // at lines 8 and 13; both were missed); of a 'static one, or through a reference parameter, it is not)
    errors_at("#[derive(Clone)]\npub struct H<'a> {\n    r: &'a str,\n}\npub fn f<'a>(_x: &'a u8) -> H<'a> {\n    let s = String::new();\n    let h = H { r: &s };\n    h.clone()\n}\npub fn g<'a>(_x: &'a u8) -> H<'a> {\n    let s = String::new();\n    let h = H { r: &s };\n    H::clone(&h)\n}\npub fn k() -> H<'static> {\n    let h = H { r: \"x\" };\n    H::clone(&h)\n}\npub fn m<'a>(h: &H<'a>) -> H<'a> {\n    let r = &h;\n    H::clone(r)\n}\nfn main() {}\n", &[(8, "`s` is dropped"), (13, "`s` is dropped")], "copies");
}

#[test]
fn part101_type_parameters_of_fn_pointers_solved_by_closures() {
    // (a closure for a constructor's field or a callee's parameter of a fn pointer type over a type parameter (`D(|_|
    // 3)` with `struct D<O>(fn(u8) -> O)`, `g(|x| x as i64)` with `fn g<O>(f: fn(u8) -> O)`, through a projection under
    // a binder, `for<'a> fn(<I as Lt<'a>>::T) -> O` of normalize-under-binder/issue-62529-2): its parameters and result
    // decide them, as a written `fn(u8) -> _` does (rustc 1.97 accepts each))
    errors_at("use std::marker::PhantomData;\npub struct D<O>(fn(u8) -> O);\npub struct E<I>(fn(I) -> u8);\npub fn a() -> i32 {\n    let c = D(|_| 3);\n    c.0(1)\n}\npub fn b() -> i32 {\n    let c = D::<_>(|x| x as i32);\n    c.0(1)\n}\npub fn d() -> u8 {\n    let c = E(|x: u16| x as u8);\n    c.0(1)\n}\npub fn g<O>(f: fn(u8) -> O) -> O {\n    f(1)\n}\npub fn h() -> i64 {\n    g(|x| x as i64)\n}\ntrait Lt<'a> {\n    type T;\n}\npub struct Id<T>(PhantomData<T>);\nimpl<'a, T> Lt<'a> for Id<T> {\n    type T = T;\n}\npub struct C<I, O>(for<'a> fn(<I as Lt<'a>>::T) -> O)\nwhere\n    I: for<'a> Lt<'a>;\npub fn k() -> i32 {\n    let c = C::<Id<u8>, _>(|x| x as i32);\n    c.0(1)\n}\nfn main() {}\n", &[], "solved");
    // (a closure whose types do not fit what is given, or that captures (no fn pointer), is still E0308 (rustc 1.97 at
    // lines 3, 10 and 14))
    errors_at("pub struct D<O>(fn(u8) -> O);\npub fn a() -> String {\n    let c = D::<String>(|_| 3);\n    c.0(1)\n}\npub fn g<O>(f: fn(u8) -> O) -> O {\n    f(1)\n}\npub fn h() -> u8 {\n    g::<u8>(|_| \"x\")\n}\npub fn k() -> i32 {\n    let y = 2;\n    let c = D(|_| y);\n    c.0(1)\n}\nfn main() {}\n", &[(3, "mismatched types"), (10, "mismatched types"), (14, "mismatched types")], "mismatched");
}

#[test]
fn part102_paths_through_associated_types_of_type_parameters() {
    // (`P::E::inject(&())` in an instance where P::E is `Fam<usize>`, of `impl<T: 'static> Inject for Fam<T>`: the impl's
    // type arguments come from that type, as `T::dec(r)`'s do (normalize-under-binder/issue-62529-1, rustc 1.97 accepts
    // it))
    errors_at("use std::marker::PhantomData;\npub trait Inject {\n    fn inject(_: &()) -> u8;\n}\npub struct Fam<T>(PhantomData<T>);\nimpl<T: 'static> Inject for Fam<T> {\n    fn inject(_: &()) -> u8 {\n        1\n    }\n}\npub trait Execute {\n    type E: Inject;\n    fn execute(self, v: u8);\n}\npub struct W<Q>(PhantomData<Q>);\nimpl<Q: Inject> Execute for W<Q> {\n    type E = Q;\n    fn execute(self, _v: u8) {}\n}\npub fn task<P: Execute>(p: P) {\n    let q = P::E::inject(&());\n    p.execute(q);\n}\npub fn main2() {\n    task(W::<Fam<usize>>(PhantomData));\n}\nfn main() {}\n", &[], "assoc path");
}

#[test]
fn part102_type_parameters_from_where_clauses_only_candidate() {
    // (a type parameter that only a where clause on another type names: the one impl of the trait for that type
    // decides it, under a binder too, and in a generic body the caller's where clause does
    // (normalize-under-binder/issue-80706); each checked against rustc 1.97)
    errors_at("trait Tr<S> {}\nstruct A;\nstruct M;\nimpl Tr<M> for A {}\nfn run<S>() where A: Tr<S> {}\ntrait Hr<S> { fn get(&self) -> S; }\nstruct B<'a>(&'a u8);\nimpl<'a> Hr<u32> for B<'a> { fn get(&self) -> u32 { *self.0 as u32 } }\nfn make<S: Default>() -> S where for<'a> B<'a>: Hr<S> { S::default() }\nfn inner<S>() -> usize where for<'a> B<'a>: Hr<S> { std::mem::size_of::<S>() }\nfn outer<S>() -> usize where for<'a> B<'a>: Hr<S> { inner() }\npub fn f() -> u32 {\n    run();\n    let x = make();\n    x + outer::<u32>() as u32\n}\nfn main() {}\n", &[], "only candidate");
    // (two impls (rustc's E0283), or none for the type (E0277): still not inferred)
    errors_at("trait Tr<S> {}\nstruct A;\nstruct C;\nstruct M;\nstruct N;\nimpl Tr<M> for A {}\nimpl Tr<N> for A {}\nimpl Tr<M> for C {}\nfn run<S>() where A: Tr<S> {}\nfn other<S>() where M: Tr<S> {}\npub fn f() {\n    run();\n}\npub fn g() {\n    other();\n}\nfn main() {}\n", &[(12, "cannot infer type parameter `S`"), (15, "cannot infer type parameter `S`")], "no single candidate");
}

#[test]
fn part102_default_methods_of_impls_for_raw_and_fn_pointers() {
    // (`p.get()` with `impl Tr for *mut String {}` and Tr's default `get(&self)`, in a generic body too, and of an impl
    // for a fn pointer type (normalize-under-binder/issue-62529-6's `self.1.unpack()`); each checked against rustc 1.97)
    errors_at("trait Tr { fn get(&self) -> u8 { 7 } fn own(&self) -> u8; }\nimpl Tr for *mut String { fn own(&self) -> u8 { 3 } }\ntrait Fp { fn twice(&self) -> u8 { 2 } }\nimpl Fp for fn() -> u8 {}\nfn g<U: Tr>(u: U) -> u8 { u.get() + u.own() }\nfn h() -> u8 { 1 }\npub fn f() -> u8 {\n    let mut s = String::new();\n    let p: *mut String = &mut s;\n    let k: fn() -> u8 = h;\n    p.own() + p.get() + g(p) + k.twice()\n}\nfn main() {}\n", &[], "pointer defaults");
    // (a pointer type the impl is not for: rustc's E0599)
    errors_at("trait Tr { fn get(&self) -> u8 { 7 } }\nimpl Tr for *mut String {}\npub fn f() -> u8 {\n    let s = String::new();\n    let q: *const String = &s;\n    q.get()\n}\nfn main() {}\n", &[(6, "raw pointer method `get`")], "other pointer type");
    // (a fn item is not a fn pointer: an impl's method for a fn pointer type, its trait's default, or a where clause on
    // Self that only such an impl gives (`main.do_stuff()`, traits/fn-pointer/suggest-wrap-parens-method.rs) is an error
    // on it (rustc's E0599, E0277))
    errors_at("trait Tr { fn get(&self) -> u8 { 7 } fn own(&self) -> u8; }\nimpl Tr for fn() -> u8 { fn own(&self) -> u8 { 3 } }\ntrait Foo {}\nimpl Foo for fn() {}\ntrait Bar { fn do_stuff(&self) where Self: Foo {} }\nimpl<T> Bar for T {}\nfn h() -> u8 { 1 }\nfn k() {}\npub fn a() -> u8 { h.own() }\npub fn b() -> u8 { h.get() }\npub fn c() { k.do_stuff() }\npub fn d() -> u8 { let p: fn() -> u8 = h; p.own() + p.get() }\nfn main() {}\n", &[(9, "no method named `own` found for fn item"), (10, "no method named `get` found for fn item"), (11, "`fn(): Foo` is not satisfied")], "fn items");
}

#[test]
fn part102_unit_patterns_of_closure_parameters() {
    // (`E::<_>(|()| 3)` with `struct E<I>(fn(I) -> u8)`: the `()` pattern makes the parameter the unit type, not the
    // struct of an empty tuple (normalize-under-binder/issue-62529-2's `C::<Id<_>, _>(|()| 3)`, checked against rustc 1.97))
    errors_at("struct E<I>(fn(I) -> u8);\nstruct C<I, O>(fn(I) -> O);\nfn g<I>(f: fn(I) -> u8, i: I) -> u8 { f(i) }\npub fn f() -> String {\n    let e = E::<_>(|()| 3);\n    let e2: E<()> = E(|()| 4);\n    let r = g(|()| 5, ());\n    let c = |()| 6u8;\n    let d = C(|()| 7u8);\n    let h = C::<(), _>(|()| 8u16);\n    let k = |((), x): ((), u8)| x;\n    format!(\"{} {} {} {} {} {} {}\", (e.0)(()), (e2.0)(()), r, c(()), (d.0)(()), (h.0)(()), k(((), 9)))\n}\nfn main() {}\n", &[], "unit patterns");
}

#[test]
fn part103_impl_where_clauses_on_rigid_projections_of_placeholders() {
    // (a coercion to a trait object whose impl asks a trait of a projection of its parameter (`<P as ProcA>::Item:
    // Clone`), in a generic body whose parameter's bounds are all it has: the projection is rigid, and only the
    // bounds the trait puts on the associated type give it a trait (rustc's E0277,
    // leak-check/trait-object-assoc-type-bound-unsatisfied.rs); each checked against rustc 1.97)
    errors_at("trait Wrap { fn foo(&mut self); }\npub trait ProcA { type Item; }\npub trait MyT {}\nimpl MyT for u8 {}\nstruct WA<P>(P); struct WB<P>(P); struct WC<P>(P);\nimpl<P> Wrap for WA<P> where P: ProcA, <P as ProcA>::Item: Clone { fn foo(&mut self) {} }\nimpl<P> Wrap for WB<P> where P: ProcA, <P as ProcA>::Item: MyT { fn foo(&mut self) {} }\nimpl<P> Wrap for WC<P> where P: ProcA, P::Item: Iterator { fn foo(&mut self) {} }\npub fn a<P: ProcA + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WA(p)) }\npub fn b<P: ProcA + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WB(p)) }\npub fn c<P: ProcA + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WC(p)) }\nfn main() {}\n", &[(9, "`WA<P>: Wrap` is not satisfied"), (10, "`WB<P>: Wrap` is not satisfied"), (11, "`WC<P>: Wrap` is not satisfied")], "rigid projections");
    // (the declaration's bounds, the trait's where clauses on it, a blanket impl, Sized, and the fn's own where clause
    // on the projection give it)
    errors_at("trait Wrap { fn foo(&mut self); }\nstruct Wrapper<P>(P);\npub trait Process<'a> { type Item; fn bar(&'a self); }\npub trait ProcB { type Item: Iterator<Item = u8>; }\npub trait ProcC where Self::Item: Clone { type Item; }\npub trait ProcD { type Item: DoubleEndedIterator; }\npub trait Mine {}\nimpl<T> Mine for T {}\nstruct WB<P>(P); struct WC<P>(P); struct WD<P>(P); struct WE<P>(P); struct WF<P>(P);\nimpl<P> Wrap for WB<P> where P: ProcB, <P as ProcB>::Item: Iterator { fn foo(&mut self) {} }\nimpl<P> Wrap for WC<P> where P: ProcC, <P as ProcC>::Item: Clone { fn foo(&mut self) {} }\nimpl<P> Wrap for WD<P> where P: ProcD, <P as ProcD>::Item: Iterator { fn foo(&mut self) {} }\nimpl<P> Wrap for WE<P> where P: ProcB, <P as ProcB>::Item: Mine { fn foo(&mut self) {} }\nimpl<P> Wrap for WF<P> where P: ProcB, <P as ProcB>::Item: Sized { fn foo(&mut self) {} }\npub fn b<P: ProcB + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WB(p)) }\npub fn c<P: ProcC + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WC(p)) }\npub fn d<P: ProcD + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WD(p)) }\npub fn e<P: ProcB + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WE(p)) }\npub fn f<P: ProcB + 'static>(p: P) -> Box<dyn Wrap> { Box::new(WF(p)) }\npub fn g<P>(p: P) -> Box<dyn Wrap> where P: ProcB + 'static, <P as ProcB>::Item: Clone { Box::new(WB(p)) }\nfn main() {}\n", &[], "projections given");
}

#[test]
fn part103_where_clauses_that_a_shared_reference_is_an_iterator() {
    // (`need(c)` with `fn need<I>(_: I) where for<'b> &'b I: Iterator<Item = &'b ()>` and c a Map: no impl makes a
    // shared reference an iterator, in a generic body too (rustc's E0277, relate-bound-region-ice-144033); each checked
    // against rustc 1.97)
    errors_at("fn need<I>(_: I) where for<'b> &'b I: Iterator<Item = &'b ()> {}\nfn need2<I>(_: I) where for<'b> &'b I: Iterator {}\npub fn a() { let c = std::iter::empty::<()>().map(|_| &()); need(c); }\npub fn b() { need2(vec![1u8]); }\npub fn g<T>(_: T) { let c = std::iter::empty::<()>().map(|_| &()); need(c); }\nfn main() {}\n", &[(3, "is not an iterator"), (4, "`&Vec<u8>` is not an iterator"), (5, "is not an iterator")], "shared reference iterators");
    // (an impl of the program's for a reference, `&mut I`, the fn's own clause, and a caller's clause on its parameter)
    errors_at("pub struct MyIter(u8);\nimpl<'a> Iterator for &'a MyIter { type Item = u8; fn next(&mut self) -> Option<u8> { None } }\nfn need<I>(_: I) where for<'b> &'b I: Iterator {}\nfn needm<I>(_: I) where for<'b> &'b mut I: Iterator {}\npub fn own<I>(_: I) where for<'b> &'b I: Iterator {}\npub fn fwd<T>(t: T) where for<'b> &'b T: Iterator { need(t) }\npub fn a() { need(MyIter(1)); needm(std::iter::empty::<u8>()); needm(vec![1u8].into_iter()); }\nfn main() {}\n", &[], "reference iterators given");
}

#[test]
fn part103_closure_trait_objects_under_binders() {
    // (`dyn for<'b> Fn(&'b u8) -> u8` is `dyn Fn(&u8) -> u8`, and a higher-ranked one is a subtype of its instances
    // (`&dyn Fn(&'static i32) -> &'static i32`): codegen/issue-55976, codegen/sub-principals-in-codegen; each checked
    // against rustc 1.97)
    errors_at("pub fn a() -> u8 {\n    let f: Box<dyn for<'b> Fn(&'b u8) -> u8> = Box::new(|x| *x);\n    let g: Box<dyn Fn(&u8) -> u8> = f;\n    g(&1)\n}\npub fn b() -> i32 {\n    let subtype: &(dyn for<'a> Fn(&'a i32) -> &'a i32) = &|x| x;\n    let supertype: &(dyn Fn(&'static i32) -> &'static i32) = subtype;\n    *supertype(&3)\n}\nfn type_error<T>(_selector: for<'a> fn(&'a Vec<Box<dyn for<'b> Fn(&'b u8)>>) -> &'a Vec<Box<dyn Fn(T)>>) {}\npub fn c() { type_error(|x| &x); }\nfn main() {}\n", &[], "dyn binders");
    // (an instance is no higher-ranked one, and `for<'b> Fn(&'b u8, &'b u8)` is not `Fn(&u8, &u8)`: rustc's E0308)
    errors_at("pub fn a(supertype: &(dyn Fn(&'static i32) -> &'static i32)) -> i32 {\n    let back: &(dyn Fn(&i32) -> &i32) = supertype;\n    *back(&1)\n}\npub fn b(f: Box<dyn for<'b> Fn(&'b u8, &'b u8) -> u8>) -> u8 {\n    let g: Box<dyn Fn(&u8, &u8) -> u8> = f;\n    g(&1, &2)\n}\nfn main() {}\n", &[(2, "mismatched types"), (6, "mismatched types")], "dyn binders apart");
}

#[test]
fn part103_moves_of_placeholders_associated_types() {
    // (a value of a placeholder's associated type that nothing bounds by Copy is moved: `a(g1) + a(g1)` with `g1:
    // B::Gamma` (rustc's E0382, moves/region-var-in-moved-ty-issue-133118's shape); each checked against rustc 1.97)
    errors_at("pub trait Alpha { fn y(self) -> usize; }\npub trait Beta { type Gamma; }\npub fn a<T>(_x: T) -> usize { 0 }\npub fn r<B: Beta>(g1: B::Gamma) -> usize where B::Gamma: Alpha { a(g1) + a(g1) }\npub fn s<B: Beta>(g1: B::Gamma) -> (B::Gamma, B::Gamma) { (g1, g1) }\nfn main() {}\n", &[(4, "use of moved value: `g1`"), (5, "use of moved value: `g1`")], "projection moves");
    // (Copy from the declaration, the trait's where clause, the fn's where clause, qualified or not; a reference)
    errors_at("pub trait Alpha { fn y(self) -> usize; }\npub trait Beta { type Gamma; }\npub trait Cpy { type Out: Copy; }\npub trait Wc where Self::Out: Copy { type Out; }\npub fn a<T>(_x: T) -> usize { 0 }\npub fn c1<B: Cpy>(g: B::Out) -> usize { a(g) + a(g) }\npub fn c2<B: Wc>(g: B::Out) -> usize { a(g) + a(g) }\npub fn c3<B: Beta>(g: B::Gamma) -> usize where B::Gamma: Copy { a(g) + a(g) }\npub fn c4<B: Beta>(g: <B as Beta>::Gamma) -> usize where <B as Beta>::Gamma: Copy { a(g) + a(g) }\npub fn c5<B: Beta>(g: &B::Gamma) -> usize { a(g) + a(g) }\nfn main() {}\n", &[], "projection copies");
}

#[test]
fn part103_struct_where_clauses_on_themselves_with_no_bounds() {
    // (`struct Bar where for<'a> &'a mut Self:;`: a predicate with no bounds asks its type to be well formed, which asks
    // the struct's where clauses again: rustc's E0275 (higher-ranked/trait-bounds/issue-95230.rs); each checked against
    // rustc 1.97)
    errors_at("pub struct Bar\nwhere\n    for<'a> &'a mut Self:;\nfn main() {}\n", &[(3, "overflow evaluating whether")], "self wf");
    errors_at("pub struct Bar(u8) where Vec<Bar>:;\nfn main() {}\n", &[(1, "overflow evaluating whether `Vec")], "self wf vec");
    // (with bounds, or of another type: no overflow)
    errors_at("pub struct Bar where for<'a> &'a Self: Sized;\npub struct Baz<T>(T) where Vec<T>:, for<'a> &'a mut T:;\nfn main() {}\n", &[], "no overflow");
}

#[test]
fn part104_projections_of_bounds_under_binders_as_type_arguments() {
    // (`bar::<<T as MyTrait<'a>>::Output>()` with `for<'x> T: MyTrait<'x>` and `fn bar<'a, T: 'a>`: the projection
    // outlives what T and 'a both outlive, unless a where clause on that very projection gives more (one on `<T as
    // MyTrait<'b>>::Output` does not): nll/ty-outlives/projection-where-clause-env-wrong-lifetime; each checked against
    // rustc 1.97)
    errors_at("trait MyTrait<'a> { type Output; }\nfn bar<'a, T>() -> &'a () where T: 'a { &() }\npub fn none<'a, T>() -> &'a () where for<'x> T: MyTrait<'x> { bar::<<T as MyTrait<'a>>::Output>() }\npub fn wrong<'a, 'b, T>() -> &'a () where for<'x> T: MyTrait<'x>, <T as MyTrait<'b>>::Output: 'a { bar::<<T as MyTrait<'a>>::Output>() }\npub fn stat<'a, T: 'a>() -> &'static () where for<'x> T: MyTrait<'x> { bar::<'static, <T as MyTrait<'a>>::Output>() }\nfn main() {}\n", &[(3, "may not live long enough"), (4, "may not live long enough"), (5, "lifetime may not live long enough")], "hr projection targs");
    errors_at("trait MyTrait<'a> { type Output; }\nfn bar<'a, T>() -> &'a () where T: 'a { &() }\npub fn right<'a, 'b, T>() -> &'a () where for<'x> T: MyTrait<'x>, <T as MyTrait<'a>>::Output: 'a { bar::<<T as MyTrait<'a>>::Output>() }\npub fn tstat<'a, T: 'static>() -> &'a () where for<'x> T: MyTrait<'x> { bar::<<T as MyTrait<'a>>::Output>() }\npub fn ta<'a, T: 'a>() -> &'a () where for<'x> T: MyTrait<'x> { bar::<<T as MyTrait<'a>>::Output>() }\nfn main() {}\n", &[], "hr projection targs given");
}

#[test]
fn part104_trait_objects_under_binders_as_their_instances() {
    // (`&dyn for<'a> Tr<&'a ()>` as `&dyn Tr<&'static ()>`, by a cast or a `let`: one of its instances
    // (traits/trait-upcasting/multiple-supertraits-modulo-binder); the other way is E0308; each checked against rustc
    // 1.97)
    errors_at("pub trait Tr<T> { fn hi(&self) -> u8 { 1 } }\nimpl<T> Tr<T> for () {}\npub fn a() -> u8 {\n    let a = &() as &'static dyn for<'a> Tr<&'a ()>;\n    let b = a as &'static dyn Tr<&'static ()>;\n    let c: &dyn Tr<&'static ()> = a;\n    b.hi() + c.hi()\n}\nfn main() {}\n", &[], "dyn binder instances");
    errors_at("pub trait Tr<T> { fn hi(&self) -> u8 { 1 } }\nimpl<T> Tr<T> for () {}\npub fn h(a: &'static dyn Tr<&'static ()>) -> u8 { let c: &dyn for<'x> Tr<&'x ()> = a; c.hi() }\nfn main() {}\n", &[(3, "mismatched types")], "dyn binder instances apart");
    let trait_decl = "pub trait Pair<A, B> { fn hi(&self) {} }\n";
    errors_at(&format!("{trait_decl}pub fn f<'x>(v: &'x dyn for<'a> Pair<&'a (), &'a ()>) {{ let p: &dyn Pair<&'x (), &'static ()> = v; p.hi(); }}\nfn main() {{}}\n"), &[(2, "lifetime may not live long enough")], "one bound lifetime in two slots");
    errors_at(&format!("{trait_decl}pub fn f<'x>(v: &'x dyn for<'a> Pair<&'static (), &'a ()>) {{ let p: &dyn Pair<&'x (), &'x ()> = v; p.hi(); }}\nfn main() {{}}\n"), &[(2, "lifetime may not live long enough")], "fixed static slot");
    let call = "pub trait Arg<'a> {}\nfn join<'a>(_: &dyn Arg<'a>, _: &dyn Arg<'a>) {}\n";
    errors_at(&format!("{call}pub fn f<'x,'y>(a: &dyn Arg<'x>, b: &dyn Arg<'y>) {{ join(a, b); }}\nfn main() {{}}\n"), &[(3, "lifetime may not live long enough")], "one lifetime for both arguments");
    errors_at(&format!("{call}pub fn f<'x:'y,'y:'x>(a: &dyn Arg<'x>, b: &dyn Arg<'y>) {{ join(a, b); }}\nfn main() {{}}\n"), &[], "equivalent argument lifetimes");

}

#[test]
fn part104_impl_where_clauses_under_binders_on_gats_with_self_bounds() {
    // (`impl<T> Pmt for T where T: Project, for<'a> T::Projected<'a>: MyTrait` with `type Projected<'a> where Self:
    // 'a`: the impl asks 'static of T, so a goal of it on `Option<T>` in a generic fn needs `T: 'static`, also through
    // another impl's where clause (lifetimes/issue-105507); a where clause on the very type gives it; each checked
    // against rustc 1.97)
    let decls = "pub struct Wrapper<'a, T: ?Sized>(&'a T);\npub trait Project { type Projected<'a> where Self: 'a; }\npub trait MyTrait {}\npub trait Pmt {}\nimpl<T> Project for Option<T> { type Projected<'a> = Option<Wrapper<'a, T>> where T: 'a; }\nimpl<T: MyTrait> MyTrait for Option<Wrapper<'_, T>> {}\nimpl<T: Pmt> MyTrait for Wrapper<'_, T> {}\nimpl<T> Pmt for T where T: Project, for<'a> T::Projected<'a>: MyTrait {}\nfn req<T: MyTrait>(_: T) {}\nfn req_p<T: Pmt>(_: T) {}\n";
    errors_at(&format!("{decls}pub fn foo<T: MyTrait>(w: Wrapper<'_, Option<T>>) {{ req(w); }}\nfn main() {{}}\n"), &[(11, "may not live long enough")], "impl gat 'static via where clause");
    errors_at(&format!("{decls}pub fn foo<T: MyTrait>(x: Option<T>) {{ req_p(x); }}\nfn main() {{}}\n"), &[(11, "may not live long enough")], "impl gat 'static");
    errors_at(&format!("{decls}pub fn foo<T: MyTrait + 'static>(w: Wrapper<'_, Option<T>>, x: Option<T>) {{ req(w); req_p(x); }}\nfn main() {{}}\n"), &[], "impl gat 'static given");
    errors_at(&format!("{decls}pub fn foo<T: MyTrait>(w: Wrapper<'_, Option<T>>) where Option<T>: Pmt {{ req(w); }}\npub fn bar<T: Pmt>(t: T) {{ req_p(t); }}\nfn main() {{}}\n"), &[], "impl gat 'static by the environment");
}

#[test]
fn part104_fn_where_clauses_with_type_arguments_of_blanket_impls() {
    // (`where u8: FI<X>` with `impl<T, F> FI<F> for T where F: Foo<T>`: the bound's type arguments for the call's
    // types, and the blanket impl's where clause on its other parameter, by the trait solver; `T::It` through an impl
    // whose value is its parameter's projection (`type It = I::It`); a trait method's `for<'a> Self::Item<'a>:
    // FI<'a, Self::Item<'a>>` (generic-associated-types/issue-101020); each checked against rustc 1.97)
    errors_at("pub trait FI<F> {}\nimpl<T, F> FI<F> for T where F: Foo<T> {}\npub trait Foo<T> {}\nimpl Foo<u8> for u16 {}\nfn n1<X>() where u8: FI<X> {}\npub fn m1() { n1::<u16>(); }\npub fn m2() { n1::<u32>(); }\nfn main() {}\n", &[(7, "is not satisfied")], "fn where clause bound arguments");
    errors_at("pub trait L2 { type It; }\nimpl<I: L2 + ?Sized> L2 for &mut I { type It = I::It; }\npub struct E;\nimpl L2 for E { type It = u8; }\npub struct G;\nimpl L2 for G { type It = u16; }\npub trait Bar {}\nimpl Bar for u16 {}\nfn n2<T: L2>() where T::It: Bar {}\npub fn m1() { n2::<&mut G>(); }\npub fn m2() { n2::<&mut E>(); }\nfn main() {}\n", &[(11, "is not satisfied")], "fn where clause nested projection");
    let li = "pub trait LI {\n    type Item<'a> where Self: 'a;\n    fn consume<F>(self, _f: F) where Self: Sized, for<'a> Self::Item<'a>: FI<'a, Self::Item<'a>> {}\n}\nimpl<I: LI + ?Sized> LI for &mut I { type Item<'a> = I::Item<'a> where Self: 'a; }\npub struct E;\nimpl LI for E { type Item<'a> = &'a mut () where Self: 'a; }\npub trait FI<'a, F> {}\nimpl<'a, T, F: 'a> FI<'a, F> for T where F: Foo<T> {}\npub trait Foo<T> {}\n";
    errors_at(&format!("{li}pub fn m1() {{ (&mut E).consume(()); }}\nfn main() {{}}\n"), &[(11, "is not satisfied")], "method where clause gat bound arguments");
    errors_at(&format!("{li}impl<'a, 'b> Foo<&'a mut ()> for &'b mut () {{}}\npub fn m1() {{ E.consume(()); }}\nfn main() {{}}\n"), &[], "method where clause gat bound arguments met");
}

#[test]
fn part104_trait_objects_with_the_callees_lifetimes_and_impls_for_unit() {
    // (`fn g<'a>(x: &dyn Bar<'a>)` given a `&dyn Bar<'b>` or a `&dyn Bar<'static>`: the call's instance of g's 'a;
    // a `&dyn Bar<'c>` for a `&dyn Bar<'static>` is still an error (rustc's E0521); `impl Tr<()> for ()`'s method of a
    // `dyn Tr<()>` made of a `()` (traits/trait-object-lifetime-bounds-57156); each checked against rustc 1.97)
    let decls = "trait Bar<'a> { fn cb(&self) -> u8; }\nstruct S;\nimpl<'a> Bar<'a> for S { fn cb(&self) -> u8 { 1 } }\nfn g<'a>(x: &dyn Bar<'a>) -> u8 { x.cb() }\nfn k(x: &dyn Bar<'static>) -> u8 { x.cb() }\n";
    errors_at(&format!("{decls}pub fn h<'b>(y: &dyn Bar<'b>) -> u8 {{ g(y) }}\npub fn m2() -> u8 {{ let b: Box<dyn Bar<'static>> = Box::new(S); g(&*b) + k(&*b) }}\nfn main() {{}}\n"), &[], "dyn callee lifetimes");
    errors_at(&format!("{decls}pub fn m3<'c>(y: &dyn Bar<'c>) -> u8 {{ k(y) }}\nfn main() {{}}\n"), &[(6, "")], "dyn callee static");
    errors_at("trait Tr<T> { fn hi(&self) -> u8; }\nimpl Tr<()> for () { fn hi(&self) -> u8 { 2 } }\npub fn m5() -> u8 { let b: Box<dyn Tr<()>> = Box::new(()); b.hi() }\nfn main() {}\n", &[], "dyn of unit impl");
    // (a trait whose where clause names `Self` in its trait arguments is not dyn compatible (E0038,
    // traits/issue-38604), whatever the subject; one in the subject or a binding's value is)
    errors_at("trait Q<T: ?Sized> {}\nimpl<T: ?Sized> Q<T> for u32 {}\ntrait Foo where u32: Q<Self> { fn foo(&self); }\nimpl Foo for () { fn foo(&self) {} }\npub fn f() { let _f: Box<dyn Foo> = Box::new(()); }\nfn main() {}\n", &[(5, "not dyn compatible")], "where clause naming Self");
    errors_at("trait Q<T: ?Sized> { type Out: ?Sized; }\nimpl<T: ?Sized> Q<T> for u32 { type Out = T; }\ntrait A where Box<Self>: Send { fn a(&self); }\ntrait B where u32: Q<(), Out = Self> { fn b(&self); }\npub fn fa(_: &dyn A) {}\npub fn fb(_: &dyn B) {}\nfn main() {}\n", &[], "where clause subjects naming Self");
}

#[test]
fn part105_trait_objects_eliding_the_callees_lifetimes() {
    let bare = "trait T<'a> {} trait Api { fn visit<'a>(&self, x: &T<'a>); } struct S; impl Api for S { fn visit<'b>(&self, x: &T<'b>) {} } fn main() {}";
    assert!(check_ed(bare, 2018).is_empty());
    assert!(!check_ed(&bare.replace("x: &T<'b>", "x: &T<'static>"), 2018).is_empty());
    let auto = "trait T<'a> {}\nfn take<'a>(_: &(dyn T<'a> + Send)) {}\n";
    errors_at(&format!("{auto}fn f(x: &(dyn T + Send)) {{ take(x); }}\nfn main() {{}}"), &[], "elided argument before an auto trait");
    errors_at(&format!("{auto}fn f(x: &dyn T) {{ take(x); }}\nfn main() {{}}"), &[(3, "mismatched types")], "the required auto trait is absent");
    let fresh = "trait T<'a> {} struct S; impl<'a> T<'a> for S {}\nfn get<'a>(_: &dyn T<'a>) -> Option<&'a u8> { None }\n";
    errors_at(&format!("{fresh}fn f(s: &S) -> Option<&'static u8> {{ let x: &dyn T = s; let y = x; get(y) }}\nfn main() {{}}"), &[], "concrete unsizing introduces a selectable lifetime");
    let boxed = "trait T<'a> {}\nfn id<'a>(x: Box<dyn T<'a>>) -> Box<dyn T<'a>> { x }\n";
    errors_at(&format!("{boxed}fn f(x: Box<dyn T<'_>>) {{ let _ = id(x); }}\nfn main() {{}}"), &[], "trait object returned and discarded");
    errors_at(&format!("{boxed}fn f<'b>(x: Box<dyn T<'b>>) -> Box<dyn T<'b>> {{ id(x) }}\nfn main() {{}}"), &[], "return carries the caller's named trait argument");
    errors_at(&format!("{boxed}fn f<'a>(x: Box<dyn T<'_>>) -> Box<dyn T<'a>> {{ id(x) }}\nfn main() {{}}"), &[(3, "mismatched types")], "caller and callee binders with the same spelling");

    // (`&dyn Bar` for `fn g<'a>(x: &dyn Bar<'a>)`, and `dyn Bar<()>` for `dyn Bar<'a, ()>`: an elided lifetime there is
    // the call's too; another type argument is still E0308; each checked against rustc 1.97)
    errors_at("trait Bar<'a, T> { fn cb(&self) -> u8; }\nstruct S;\nimpl<'a> Bar<'a, ()> for S { fn cb(&self) -> u8 { 1 } }\nfn g<'a>(x: &dyn Bar<'a, ()>) -> u8 { x.cb() }\npub fn m4() -> u8 { let b: Box<dyn Bar<()>> = Box::new(S); g(&*b) }\nfn main() {}\n", &[], "elided dyn lifetimes for the callee's");
    errors_at("trait Bar<'a, T> { fn cb(&self) -> u8; }\nfn g<'a>(x: &dyn Bar<'a, ()>) -> u8 { x.cb() }\npub fn m5(b: &dyn Bar<'_, u8>) -> u8 { g(b) }\nfn main() {}\n", &[(3, "mismatched types")], "elided dyn lifetimes, other type argument");
    errors_at("trait Bar<'a> { fn cb(&self) -> u8; }\nstruct S;\nimpl<'a> Bar<'a> for S { fn cb(&self) -> u8 { 1 } }\nfn g<'a>(x: &dyn Bar<'a>) -> u8 { x.cb() }\npub fn m4() -> u8 { let b: Box<dyn Bar> = Box::new(S); g(&*b) }\nfn main() {}\n", &[], "elided dyn lifetime argument list");
    let borrows = "trait T<'a> {}\nfn get<'a>(_: &dyn T<'a>) -> Option<&'a u8> { None }\n";
    errors_at(&format!("{borrows}fn f<'o>(x: &'o dyn T) -> Option<&'o u8> {{ get(x) }}\nfn main() {{}}"), &[], "unnamed argument reaches the result");
    errors_at(&format!("{borrows}fn f<'o>(x: &'o dyn T) -> Option<&'o u8> {{ let y = x; let z = y; get(z) }}\nfn main() {{}}"), &[], "a copied input keeps its outer lifetime");
    errors_at(&format!("{borrows}fn f(x: &dyn T<'_>) {{ let _ = get(x); }}\nfn main() {{}}"), &[], "discarding a result with a fixed unnamed lifetime");
    errors_at(&format!("{borrows}fn f(x: &dyn T) -> Option<&'static u8> {{ get(x) }}\nfn main() {{}}"), &[(3, "may not live long enough")], "unnamed result cannot escape");
    errors_at(&format!("{borrows}fn f<'b>(x: &dyn T<'b>) -> Option<&'static u8> {{ get(x) }}\nfn main() {{}}"), &[(3, "may not live long enough")], "named result cannot escape");
    errors_at(&format!("{borrows}fn f(x: Box<dyn T<'_>>) -> Option<&'static u8> {{ get(&*x) }}\nfn main() {{}}"), &[(3, "may not live long enough")], "reborrowing a boxed object keeps its argument lifetime");
    let shared = "trait T<'a> {}\nfn take<'a>(_: &dyn T<'a>, _: &dyn T<'a>) {}\n";
    errors_at(&format!("{shared}fn f(x: Box<dyn T<'_>>) {{ take(&*x, &*x); }}\nfn main() {{}}"), &[], "two shared reborrows of the same box");
    errors_at(&format!("{shared}fn f(x: Box<dyn T<'_>>, y: Box<dyn T<'_>>) {{ take(&*x, &*y); }}\nfn main() {{}}"), &[(3, "mismatched types")], "different boxed objects retain their own origins");
    let concrete = format!("{shared}struct S; impl<'a> T<'a> for S {{}}\n");
    errors_at(&format!("{concrete}fn f(s: &S) {{ let x: &dyn T = s; let y: &dyn T = s; take(x, y); }}\nfn main() {{}}"), &[], "two independent concrete unsizings can share a lifetime");
    errors_at(&format!("{concrete}fn f(s: &S, y: &dyn T) {{ let x: &dyn T = s; take(x, y); }}\nfn main() {{}}"), &[], "fresh and fixed lifetimes can unify");
    errors_at(&format!("{concrete}fn f(s: &S, x: &dyn T, y: &dyn T) {{ let a: &dyn T = s; take(a, x); take(a, y); }}\nfn main() {{}}"), &[(4, "may not live long enough")], "a fresh lifetime stays bound across calls");
    errors_at(&format!("{shared}pub fn f(a: &dyn T, b: &dyn T) {{ take(a, b) }}\nfn main() {{}}\n"), &[(3, "mismatched types")], "distinct unnamed input lifetimes");
    errors_at(&format!("{shared}pub fn f(a: &dyn T) {{ take(a, a) }}\nfn main() {{}}\n"), &[], "repeated use of one unnamed input");
    errors_at(&format!("{shared}fn f(x: &dyn T) {{ take(x, &*x) }}\nfn main() {{}}"), &[], "shared reborrow of one input");
    errors_at(&format!("{shared}fn f(x: &dyn T, y: &dyn T) {{ take(x, &*y) }}\nfn main() {{}}"), &[(3, "mismatched types")], "shared reborrow of a distinct input");
    errors_at("trait T<'a, 'b> {}\nfn take<'a, 'b>(_: &dyn T<'a, 'b>, _: &dyn T<'b, 'a>) {}\npub fn f(x: &dyn T<'_, '_>) { take(x, x) }\nfn main() {}\n", &[(3, "mismatched types")], "reusing an input does not swap its lifetimes");
    errors_at("trait T<'a, 'b> {}\nfn take<'a>(_: &dyn T<'a, 'static>) {}\npub fn f(x: &dyn T<'_, 'static>) { take(x) }\nfn main() {}\n", &[], "matching a fixed slot beside an elided slot");
    let by_type = "trait T<'a, U> {}\nstruct S;\nimpl<'a> T<'a, ()> for S {}\nimpl T<'static, u8> for S {}\n";
    errors_at(&format!("{by_type}fn f<'a>(s: &'a S) -> &'a dyn T<'a, ()> {{ let x: &dyn T<()> = s; x }}\nfn main() {{}}"), &[], "fresh lifetime of the impl selected by its type argument");
    errors_at(&format!("{by_type}fn f<'a>(s: &'a S) -> &'a dyn T<'a, u8> {{ let x: &dyn T<u8> = s; x }}\nfn main() {{}}"), &[(5, "mismatched types")], "fixed lifetime of another impl for the same concrete type");
    let second = "trait T<'a, 'b> {}\nfn take<'a>(_: &dyn T<'static, 'a>, _: &dyn T<'static, 'a>) {}\n";
    errors_at(&format!("{second}fn f(x: &dyn T<'static, '_>) {{ take(x, x) }}\nfn main() {{}}"), &[], "an elided trait argument after a static argument");
    errors_at(&format!("{second}fn f(x: &dyn T<'static, '_>, y: &dyn T<'static, '_>) {{ take(x, y) }}\nfn main() {{}}"), &[(3, "mismatched types")], "distinct inputs after a static argument");
    // (a default object lifetime of the callee's, from its trait's `T: 'a` (`Box<dyn Outer<'r, dyn Inner>>`), given a
    // `dyn Inner + 'r` (object-lifetime/object-lifetime-default-trait-ref, a check-pass test of the suite's rustc;
    // rustc 1.97 reports E0228 there, the off-by-one the test is about))
    errors_at("trait Outer<'a, T: 'a + ?Sized> { fn o(&self) {} }\ntrait Inner {}\nfn dyn_trait<'r>(_: Box<dyn Outer<'r, dyn Inner>>) {}\npub fn check_dyn_trait<'r>(x: Box<dyn Outer<'r, dyn Inner + 'r>>) { dyn_trait(x) }\nfn main() {}\n", &[], "default object lifetime of the callee's");
    errors_at("trait Outer<'a, T: 'a + ?Sized> {}\ntrait Inner {}\nfn take<'a>(_: Box<dyn Outer<'a, dyn Inner>>) {}\npub fn f<'x, 'y>(x: Box<dyn Outer<'x, dyn Inner + 'y>>) { take(x) }\nfn main() {}\n", &[(4, "may not live long enough")], "a distinct nested object lifetime");
    // (one that names no lifetime of the callee's is still apart: `Box<dyn Tr>` is `+ 'static`)
    errors_at("trait Tr {}\nfn take(_: Box<dyn Tr>) {}\npub fn give<'a>(x: Box<dyn Tr + 'a>) { take(x) }\nfn main() {}\n", &[(3, "")], "default 'static object lifetime");
}

#[test]
fn trait_object_method_comparison_keeps_nested_binders() {
    let src = "trait T<A> {} struct S;\ntrait M { fn f<'a>(&self, x: &dyn T<for<'b> fn(&'b u8, &'a u8)>); }\nimpl M for S { fn f<'a>(&self, _: &dyn T<for<'b> fn(&'a u8, &'b u8)>) {} }\nfn main() {}";
    errors_at(src, &[(3, "incompatible type")], "a function pointer binder cannot exchange its region with a method lifetime");
    errors_at(&src.replace("fn(&'a u8, &'b u8)", "fn(&'b u8, &'a u8)"), &[], "identical nested binders agree");
}

#[test]
fn trait_object_coercions_keep_concrete_reborrow_regions() {
    let header = "trait T<'a> {} struct S<'a>(&'a u8); impl<'a> T<'a> for S<'a> {}\n";
    errors_at(&format!("{header}fn f<'o, 'a>(s: &'o S<'a>) -> &'o dyn T<'a> {{ let x: &dyn T = &*s; x }}\nfn main() {{}}"), &[], "a reborrow keeps the concrete source lifetime");
    errors_at(&format!("{header}fn f<'o, 'a>(s: &'o &'o S<'a>) -> &'o dyn T<'a> {{ let x: &dyn T = &**s; x }}\nfn main() {{}}"), &[], "a nested reborrow finds the same concrete source lifetime");
    errors_at(&format!("{header}fn f<'o, 'a, 'b>(s: &'o S<'a>) -> &'o dyn T<'b> {{ let x: &dyn T = &*s; x }}\nfn main() {{}}"), &[(2, "lifetime may not live long enough")], "a reborrow cannot choose an unrelated source lifetime");
}

#[test]
fn trait_object_coercions_respect_concrete_slot_variance() {
    let src = "trait T<'a> {}\nstruct S<'a>(&'a u8);\nimpl<'a> T<'a> for S<'a> {}\nfn f<'o, 'a: 'b, 'b>(s: &'o S<'a>) -> &'o dyn T<'b> { let x: &dyn T = s; x }\nfn main() {}";
    errors_at(src, &[], "a covariant source lifetime can shorten to a proven lower bound");
    let generic = src.replace("struct S<'a>(&'a u8);", "struct S<'a, U>(&'a u8, U);")
        .replace("impl<'a> T<'a> for S<'a>", "impl<'a, U> T<'a> for S<'a, U>")
        .replace("s: &'o S<'a>", "s: &'o S<'a, u8>");
    errors_at(&generic, &[], "independent type parameters preserve the source lifetime's covariance");
    let repeated = src.replace("S<'a>", "S<'a, 'a>").replace("struct S<'a, 'a>(&'a u8)", "struct S<'a, 'b>(&'a u8, &'b u8)");
    errors_at(&repeated, &[], "every occurrence of a repeated covariant lifetime can shorten");
    let repeated_invariant = repeated.replace("&'b u8);", "std::cell::Cell<&'b u8>);");
    errors_at(&repeated_invariant, &[(4, "mismatched types")], "an invariant occurrence prevents shortening");
    let contra = src.replace("S<'a>(&'a u8)", "S<'a>(fn(&'a u8))")
        .replace("'a: 'b, 'b", "'a, 'b: 'a");
    errors_at(&contra, &[], "a contravariant source lifetime can lengthen");
    let reversed = contra.replace("'a, 'b: 'a", "'a: 'b, 'b");
    errors_at(&reversed, &[(4, "lifetime may not live long enough")], "a contravariant lifetime cannot shorten");
    let invariant = src.replace("S<'a>(&'a u8)", "S<'a>(std::cell::Cell<&'a u8>)");
    errors_at(&invariant, &[(4, "mismatched types")], "a one-directional bound cannot vary an invariant slot");
    let equivalent = invariant.replace("'a: 'b, 'b>", "'a: 'b, 'b: 'a>");
    errors_at(&equivalent, &[], "reciprocal outlives bounds prove an invariant source lifetime equivalent");
    let reference = "trait T<'a> {}\nimpl<'a> T<'a> for &'a u8 {}\nfn f<'a>(s: &'a &'static u8) -> &'a dyn T<'a> { let x: &dyn T = s; x }\nfn main() {}";
    errors_at(reference, &[], "the concrete reference's lifetime can shorten during unsizing");
    let boxed = reference.replace("for &'a u8", "for Box<&'a u8>")
        .replace("s: &'a &'static u8", "s: &'a Box<&'static u8>");
    errors_at(&boxed, &[], "the compiler aligns the written lifetime with the boxed source's region tree");
    let invariant_reference = reference.replace("for &'a u8", "for &'a mut &'a u8")
        .replace("s: &'a &'static u8", "s: &'a &'static mut &'static u8");
    errors_at(&invariant_reference, &[(3, "")], "a lifetime used under a mutable reference is invariant");
}

#[test]
fn trait_object_coercions_infer_omitted_adt_lifetime_arguments() {
    let src = "trait T<U> {}\nstruct W<'a>(&'a u8);\nstruct S;\nimpl<'a> T<W<'a>> for S {}\nfn f<'a>(s: &'a S) -> &'a dyn T<W<'a>> { let x: &dyn T<W> = s; x }\nfn main() {}";
    errors_at(src, &[], "an omitted lifetime on a named trait argument remains selectable");
    let generic = src.replace("struct W<'a>(&'a u8)", "struct W<'a, U>(&'a U)");
    let generic = generic.replace("T<W<'a>>", "T<W<'a, u8>>").replace("T<W> =", "T<W<u8>> =");
    errors_at(&generic, &[], "insert the lifetime before an already-written type argument");
}

#[test]
fn trait_object_coercions_keep_concrete_block_regions() {
    let header = "trait T<'a> {} struct S<'a>(&'a u8); impl<'a> T<'a> for S<'a> {}\n";
    let plain = format!("{header}fn f<'o, 'a>(s: &'o S<'a>) -> &'o dyn T<'a> {{ let x: &dyn T = {{ s }}; x }}\nfn main() {{}}");
    errors_at(&plain, &[], "a block tail supplies the region of its concrete value");
    let shadow = format!("{header}fn f<'o, 'a, 'b>(s: &'o S<'a>, other: &'o S<'b>) -> &'o dyn T<'b> {{ let x: &dyn T = {{ let s = other; {{ s }} }}; x }}\nfn main() {{}}");
    errors_at(&shadow, &[], "the recorded tail refers to the shadowing local");
    let bad = shadow.replace("dyn T<'b>", "dyn T<'a>");
    errors_at(&bad, &[(2, "")], "the outer local's region does not determine the block's result");
    let branch = format!("{header}fn f<'o, 'a: 'b, 'b>(go: bool, a: &'o S<'a>, b: &'o S<'b>) -> &'o dyn T<'b> {{ let x: &dyn T = if go {{ a }} else {{ b }}; x }}\nfn main() {{}}");
    errors_at(&branch, &[], "a branch may shorten to a lifetime shared by both values");
    errors_at(&branch.replace("'a: 'b", "'a"), &[(2, "lifetime may not live long enough")], "every branch constrains the result's lifetime");
    let matched = branch.replace("if go { a } else { b }", "match go { true => a, false => b }");
    errors_at(&matched, &[], "match arms also supply the region of their concrete values");
}

#[test]
fn trait_object_coercions_keep_concrete_call_result_regions() {
    let header = "trait T<'a> {} struct S<'a>(&'a u8); impl<'a> T<'a> for S<'a> {}\nfn get<'o, 'a>(s: &'o S<'a>) -> &'o S<'a> { s }\n";
    let good = format!("{header}fn f<'o, 'a>(s: &'o S<'a>) -> &'o dyn T<'a> {{ let x: &dyn T = get(s); x }}\nfn main() {{}}");
    errors_at(&good, &[], "a call result retains its inferred concrete region");
    let bad = good.replace("fn f<'o, 'a>", "fn f<'o, 'a, 'b>").replace("-> &'o dyn T<'a>", "-> &'o dyn T<'b>");
    let errors = check(&bad);
    assert!(errors.iter().any(|(line, message)| *line == 3 && message.contains("lifetime may not live long enough")), "{errors:?}");
}

#[test]
fn borrowed_associated_types_keep_their_object_regions() {
    errors_at(r#"use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
trait Behavior<T> {}
struct Inner<'a, P: Behavior<T> + ?Sized, T>(&'a P, PhantomData<T>);
struct Outer<'a, T>(Inner<'a, dyn Behavior<T> + 'a, T>);
impl<'a, T> Deref for Outer<'a, T> {
    type Target = Inner<'a, dyn Behavior<T> + 'a, T>;
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl<'a, T> DerefMut for Outer<'a, T> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}
struct Wrong<'a, 'b, T>(Inner<'a, dyn Behavior<T> + 'a, T>, Inner<'b, dyn Behavior<T> + 'b, T>);
trait BorrowTarget {
    type Target: ?Sized;
    fn borrow_target(&self) -> &Self::Target;
}
impl<'a, 'b, T> BorrowTarget for Wrong<'a, 'b, T> {
    type Target = Inner<'a, dyn Behavior<T> + 'a, T>;
    fn borrow_target(&self) -> &Self::Target { &self.1 }
}
trait Identity {
    type Item;
    fn identity<'s>(value: &'s Self::Item) -> &'s Self::Item;
}
impl<'a, T> Identity for Outer<'a, T> {
    type Item = Inner<'a, dyn Behavior<T> + 'a, T>;
    fn identity<'s>(value: &'s Self::Item) -> &'s Self::Item { value }
}
fn main() {}
"#, &[(20, "'b` must outlive `'a")], "borrowed associated types and their object lifetimes");
}

#[test]
fn trait_objects_in_legacy_methods_use_impl_header_regions() {
    let src = "#![allow(bare_trait_objects)]\ntrait Obj<'a> {}\ntrait Tr<'a, 'b> { fn f(&self, x: &Obj<'a>); }\nstruct S;\nimpl<'q, 'p> Tr<'p, 'q> for S { fn f(&self, _: &Obj<'p>) {} }\nfn main() {}";
    let errors = check_ed(src, 2018);
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check_ed(&src.replace("_: &Obj<'p>", "_: &Obj<'q>"), 2018);
    assert!(errors.iter().any(|(line, msg)| *line == 5 && msg.contains("incompatible type")), "{errors:?}");

    let swapped = "#![allow(bare_trait_objects)]\ntrait Obj<'a> {}\ntrait Tr<'a, 'b> { fn f(&self, x: &Obj<'a>); }\nstruct S;\nimpl<'a, 'b> Tr<'b, 'a> for S { fn f(&self, _: &Obj<'b>) {} }\nfn main() {}";
    assert!(check_ed(swapped, 2018).is_empty());
    let errors = check_ed(&swapped.replace("_: &Obj<'b>", "_: &Obj<'a>"), 2018);
    assert!(errors.iter().any(|(line, msg)| *line == 5 && msg.contains("incompatible type")), "{errors:?}");

    let mixed = "#![allow(bare_trait_objects)]\ntrait Obj<'a, 'b> {}\ntrait Tr<'a> { fn f<'b, 'c>(&self, x: &Obj<'a, 'b>, y: &Obj<'a, 'c>); }\nstruct S;\nimpl<'x> Tr<'x> for S { fn f<'y, 'z>(&self, _: &Obj<'x, 'y>, _: &Obj<'x, 'z>) {} }\nfn main() {}";
    let errors = check_ed(mixed, 2018);
    assert!(errors.is_empty(), "{errors:?}");
    for conflicting in ["'x", "'y"] {
        let errors = check_ed(&mixed.replace("&Obj<'x, 'z>", &format!("&Obj<'x, {conflicting}>")), 2018);
        assert!(errors.iter().any(|(line, msg)| *line == 5 && msg.contains("incompatible type")), "{errors:?}");
    }

    let unused = "trait Obj<'a> {}\ntrait Tr<'a> { fn f(&self, x: &dyn Obj<'static>); }\nstruct S;\nimpl<'a> Tr<'a> for S { fn f(&self, _: &dyn Obj<'_>) {} }\nfn main() {}";
    let errors = check_ed(unused, 2021);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn trait_object_method_regions_include_implied_input_bounds() {
    let header = "trait Obj<'t, 'a> {}\ntrait Tr<'t> { fn f<'a, 'b>(&self, x: &dyn Obj<'t, 'a>, y: &'a &'b u8); }\nstruct S;\n";
    let method = "impl<'t> Tr<'t> for S { fn f<'a, 'b>(&self, _: &dyn Obj<'t, 'a>, _: &'a &'a u8) {} }";
    let src = format!("{header}{method}\nfn main() {{}}");
    errors_at(&src, &[], "the declaration input implies that the inner reference outlives the outer one");
    let reversed = src.replace("y: &'a &'b u8", "y: &'b &'a u8");
    errors_at(&reversed, &[(4, "incompatible type")], "the implied bound is directional");
    let wrapped = src.replace("&'a &'b u8", "Option<&'a &'b u8>").replace("&'a &'a u8", "Option<&'a &'a u8>");
    errors_at(&wrapped, &[], "a nested reference in a well-formed type argument implies the same bound");
    let adt = src.replace("&'a &'b u8", "W<'a, 'b>").replace("&'a &'a u8", "W<'a, 'a>");
    let adt = format!("struct W<'a, 'b: 'a>(&'a u8, &'b u8);\n{adt}");
    errors_at(&adt, &[], "an input type's declared outlives bound applies at the call");
    let nested = adt.replace("struct W<'a, 'b: 'a>(&'a u8, &'b u8);", "struct W<'a, 'b>(&'a &'b u8);");
    errors_at(&nested, &[], "an input type's fields also imply outlives bounds");
    let pointer = src.replace("&'a &'b u8", "fn(&'a &'b u8)").replace("&'a &'a u8", "fn(&'a &'a u8)");
    errors_at(&pointer, &[(4, "incompatible type")], "a function pointer input's own reference bounds do not constrain the method");
}

#[test]
fn trait_object_method_regions_agree_with_ordinary_references() {
    let header = "trait Obj<'t, 'a> {}\ntrait Tr<'t> { fn f<'a, 'b>(&self, x: &dyn Obj<'t, 'a>, y: &'b u8); }\nstruct S;\n";
    let implementation = "impl<'x> Tr<'x> for S { fn f<'b, 'a>(&self, x: &dyn Obj<'x, 'b>, y: &'a u8) {} }";
    let errors = check_ed(&format!("{header}{implementation}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");
    let narrower = implementation.replace("y: &'a u8", "y: &'b u8");
    let errors = check_ed(&format!("{header}{narrower}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");

    for (decl, renamed, tied) in [
        ("(u8, &'b u8)", "(u8, &'a u8)", "(u8, &'b u8)"),
        ("([&'b u8; 2],)", "([&'a u8; 2],)", "([&'b u8; 2],)"),
    ] {
        let header = header.replace("y: &'b u8", &format!("y: {decl}"));
        let good = implementation.replace("y: &'a u8", &format!("y: {renamed}"));
        let errors = check_ed(&format!("{header}{good}\nfn main() {{}}"), 2021);
        assert!(errors.is_empty(), "{errors:?}");
        let bad = implementation.replace("y: &'a u8", &format!("y: {tied}"));
        let errors = check_ed(&format!("{header}{bad}\nfn main() {{}}"), 2021);
        assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");
    }

    for shape in ["fn({reference})", "fn() -> {reference}"] {
        let declared = shape.replace("{reference}", "&'b u8");
        let renamed = shape.replace("{reference}", "&'a u8");
        let header = header.replace("y: &'b u8", &format!("y: {declared}"));
        let good = implementation.replace("y: &'a u8", &format!("y: {renamed}"));
        let errors = check_ed(&format!("{header}{good}\nfn main() {{}}"), 2021);
        assert!(errors.is_empty(), "{errors:?}");
        let bad = implementation.replace("y: &'a u8", &format!("y: {declared}"));
        let errors = check_ed(&format!("{header}{bad}\nfn main() {{}}"), 2021);
        assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");
    }

    let higher_ranked = "trait Obj<'t, 'a> {}\ntrait Tr<'t> { fn f<'a>(&self, x: &dyn Obj<'t, 'a>, y: for<'b> fn(&'b u8, &'a u8)); }\nstruct S;\nimpl<'x> Tr<'x> for S { fn f<'c>(&self, _x: &dyn Obj<'x, 'c>, _y: for<'d> fn(&'d u8, &'c u8)) {} }\nfn main() {}";
    let errors = check_ed(higher_ranked, 2021);
    assert!(errors.is_empty(), "renaming both binders preserves the signature: {errors:?}");
    let swapped = higher_ranked.replace("fn(&'d u8, &'c u8)", "fn(&'c u8, &'d u8)");
    let errors = check_ed(&swapped, 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");

    let wrapped = format!("struct W<'a>(&'a u8);\n{}", header.replace("y: &'b u8", "y: W<'b>"));
    let independent = implementation.replace("y: &'a u8", "y: W<'a>");
    let errors = check_ed(&format!("{wrapped}{independent}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");
    let tied = independent.replace("y: W<'a>", "y: W<'b>");
    let errors = check_ed(&format!("{wrapped}{tied}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 5 && msg.contains("incompatible type")), "{errors:?}");

    let covariant = wrapped.replace("y: W<'b>", "y: W<'static>");
    let errors = check_ed(&format!("{covariant}{tied}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");
    let unrelated = covariant.replace("W<'a>(&'a u8)", "W<'a>(&'a u8, std::cell::Cell<u8>)");
    let errors = check_ed(&format!("{unrelated}{tied}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "an unrelated invariant field does not change the lifetime's variance: {errors:?}");
    let invariant = covariant.replace("W<'a>(&'a u8)", "W<'a>(std::cell::Cell<&'a u8>)");
    let errors = check_ed(&format!("{invariant}{tied}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 5 && msg.contains("incompatible type")), "{errors:?}");

    let mixed = covariant.replace("W<'a>(&'a u8)", "W<'a, 'b>(&'a u8, std::cell::Cell<&'b u8>)")
        .replace("y: W<'static>", "y: W<'static, 'static>");
    let first = tied.replace("y: W<'b>", "y: W<'b, 'static>");
    let errors = check_ed(&format!("{mixed}{first}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");
    let second = tied.replace("y: W<'b>", "y: W<'static, 'b>");
    let errors = check_ed(&format!("{mixed}{second}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 5 && msg.contains("incompatible type")), "{errors:?}");

    let linked = header.replace("fn f<'a, 'b>", "fn f<'a>").replace("y: &'b u8", "y: &'a u8");
    let errors = check_ed(&format!("{linked}{implementation}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "an impl may accept an independent ordinary input: {errors:?}");

    let elided = header.replace("fn f<'a, 'b>", "fn f<'a>").replace("y: &'b u8", "y: &u8");
    let errors = check_ed(&format!("{elided}{implementation}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check_ed(&format!("{elided}{narrower}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");

    let static_parameter = implementation.replace("y: &'a u8", "y: &'static u8");
    let errors = check_ed(&format!("{header}{static_parameter}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");
    let static_parameter_in_trait = header.replace("y: &'b u8", "y: &'static u8");
    let errors = check_ed(&format!("{static_parameter_in_trait}{implementation}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");

    let bounded_header = "trait Obj<'t, 'a> {}\ntrait Tr<'t> { fn f<'a: 'static>(&self, x: &dyn Obj<'t, 'a>, y: &'a u8); }\nstruct S;\n";
    let bounded = "impl<'x> Tr<'x> for S { fn f<'b: 'static>(&self, x: &dyn Obj<'x, 'b>, y: &'static u8) {} }";
    let errors = check_ed(&format!("{bounded_header}{bounded}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");

    let returning = "trait Obj<'t, 'a> {}\ntrait Tr<'t> { fn f<'a>(&self, x: &dyn Obj<'t, 'a>) -> &u8; }\nstruct S;\n";
    let tied_to_receiver = "impl<'x> Tr<'x> for S { fn f<'b, 'r>(&'r self, x: &dyn Obj<'x, 'b>) -> &'r u8 { &0 } }";
    let errors = check_ed(&format!("{returning}{tied_to_receiver}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");
    let tied_to_argument = tied_to_receiver.replace("-> &'r u8", "-> &'b u8");
    let errors = check_ed(&format!("{returning}{tied_to_argument}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");

    let static_return_in_trait = returning.replace("-> &u8", "-> &'static u8");
    let errors = check_ed(&format!("{static_return_in_trait}{tied_to_receiver}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");
    let static_return = tied_to_receiver.replace("-> &'r u8", "-> &'static u8");
    let errors = check_ed(&format!("{returning}{static_return}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");

    let header_ref = "trait Obj<'t, 'a> {}\ntrait Tr<'t, 'u> { fn f<'a>(&self, x: &dyn Obj<'t, 'a>, y: &'t u8); }\nstruct S;\n";
    let mapped = "impl<'x, 'y> Tr<'y, 'x> for S { fn f<'b>(&self, x: &dyn Obj<'y, 'b>, y: &'y u8) {} }";
    let errors = check_ed(&format!("{header_ref}{mapped}\nfn main() {{}}"), 2021);
    assert!(errors.is_empty(), "{errors:?}");
    let wrong_header = mapped.replace("y: &'y u8", "y: &'x u8");
    let errors = check_ed(&format!("{header_ref}{wrong_header}\nfn main() {{}}"), 2021);
    assert!(errors.iter().any(|(line, msg)| *line == 4 && msg.contains("incompatible type")), "{errors:?}");
}

#[test]
fn trait_object_auto_traits_can_only_be_erased_by_direct_unsizing() {
    let source = "use std::sync::Arc;\ntrait T<'a> {}\nfn take<'a>(_: &mut Arc<dyn T<'a>>) {}\nfn pass<'b>(x: &mut Arc<dyn T<'b> + Send + Sync>) { take(x); }\nfn main() {}";
    errors_at(source, &[(4, "mismatched types")], "a mutable reference to a sized owner is invariant");
    let direct = source.replace("&mut Arc<dyn T<'a>>", "&mut dyn T<'a>").replace("&mut Arc<dyn T<'b> + Send + Sync>", "&mut (dyn T<'b> + Send + Sync)");
    errors_at(&direct, &[], "a directly unsized mutable pointee can lose auto traits");
}

#[test]
fn trait_object_pointer_mutability_weakens_only_at_the_outer_pointer() {
    let src = "trait T<'a> {}\nfn take<'a>(_: *const dyn T<'a>) {}\nfn pass<'b>(x: *mut dyn T<'b>) { take(x); }\nfn main() {}";
    errors_at(src, &[], "an outer mutable pointer can become const");
    let boxed = src.replace("_: *const dyn T<'a>", "_: Box<*const dyn T<'a>>").replace("x: *mut dyn T<'b>", "x: Box<*mut dyn T<'b>>");
    errors_at(&boxed, &[(3, "mismatched types")], "a mutable pointer inside a box cannot become const");
}

#[test]
fn inferred_dyn_argument_groups_use_outlives_equivalence() {
    let header = "trait T<'a, 'b> {} struct S; impl<'a> T<'a, 'a> for S {}\n";
    let source = |bounds| format!("{header}fn f<'o, {bounds}>(s: &'o S) -> &'o dyn T<'a, 'b> {{ let x: &dyn T = s; x }}\nfn main() {{}}");
    errors_at(&source("'a: 'b, 'b: 'a"), &[], "reciprocal outlives bounds equate inferred trait arguments");
    errors_at(&source("'a: 'b, 'b"), &[(2, "lifetime may not live long enough")], "one outlives bound does not equate trait arguments");
    let tuple = format!("{header}fn f<'o, 'a: 'b, 'b: 'a>(s: &'o S) -> (&'o dyn T<'a, 'b>,) {{ let x: &dyn T = s; let pair = (x,); pair }}\nfn main() {{}}");
    errors_at(&tuple, &[], "tuple elements use region equivalence too");
}

#[test]
fn method_signatures_compare_anonymous_dyn_arguments() {
    let header = "trait T<'a> {} struct S;\n";
    let source = |decl, imp| format!("{header}trait M {{ fn f(&self, x: &dyn T<{decl}>); }}\nimpl M for S {{ fn f(&self, x: &dyn T<{imp}>) {{}} }}\nfn main() {{}}");
    errors_at(&source("'_", "'static"), &[(3, "item signature doesn't match")], "an anonymous trait argument is independent");
    errors_at(&source("'static", "'_"), &[], "an anonymous impl trait argument may instantiate to static");
    errors_at(&source("'_", "'_"), &[], "both signatures may elide the same trait argument");

    let pair = "trait P<'a, 'b> {} struct S;\ntrait M { fn f(&self, x: &dyn P<'_, '_>); }\nimpl M for S { fn f<'a>(&self, x: &dyn P<'a, 'a>) {} }\nfn main() {}";
    errors_at(pair, &[(3, "item signature doesn't match")], "two anonymous trait arguments supply distinct regions");
}

#[test]
fn nested_boxes_preserve_elided_dyn_lifetimes() {
    let head = "trait T<'a> {} struct S; impl<'a> T<'a> for S {}\n";
    errors_at(&format!("{head}fn f<'a>() -> Box<dyn T<'a>> {{ let inner: Box<dyn T> = Box::new(S); inner }}\nfn main() {{}}"), &[], "a Box constructor preserves inference of its object arguments");
    errors_at(&format!("{head}fn f<'a>() -> Box<Box<dyn T<'a>>> {{ let inner: Box<dyn T> = Box::new(S); let outer = Box::new(inner); outer }}\nfn main() {{}}"), &[], "a nested Box local retains the inner object's origin");
    errors_at(&format!("{head}fn f<'a>() -> Box<Box<Box<dyn T<'a>>>> {{ let inner: Box<dyn T> = Box::new(S); Box::new(Box::new(inner)) }}\nfn main() {{}}"), &[], "nested Box expressions retain the inner object's origin");
    errors_at(&format!("{head}fn f<'a>(x: Box<Box<dyn T<'a>>>) -> Box<Box<dyn T<'static>>> {{ x }}\nfn main() {{}}"), &[(2, "mismatched types")], "a fixed input can not change the inner trait argument");

    let pair = "trait P<'a, 'b> {} struct S; impl<'a> P<'a, 'a> for S {}\n";
    errors_at(&format!("{pair}fn f<'a, 'b>() -> Box<Box<dyn P<'a, 'b>>> {{ let inner: Box<dyn P> = Box::new(S); let outer = Box::new(inner); outer }}\nfn main() {{}}"), &[(2, "lifetime may not live long enough")], "nested boxes cannot split one inferred lifetime into two");
}

#[test]
fn elided_dyn_call_arguments_follow_trait_lifetime_constraints() {
    let repeated = concat!(
        "trait T<'a, 'b> {} struct S; impl<'a, 'b> T<'a, 'b> for S {}\n",
        "fn take<'a>(_: &dyn T<'a, 'a>) {}\n",
    );
    errors_at(&format!("{repeated}fn f(s: &S) {{ let x: &dyn T = s; take(x); }}\nfn main() {{}}"), &[], "fresh slots may unify");
    errors_at(&format!("{repeated}fn f(x: &dyn T) {{ take(x); }}\nfn main() {{}}"), &[(3, "mismatched types")], "fixed input slots remain independent");

    let method = "trait T<'a> {} trait M { fn f<'a, 'b>(&self, x: &dyn T<'a>, y: &dyn T<'b>); } struct S;\n";
    errors_at(&format!("{method}impl M for S {{ fn f<'b, 'a>(&self, x: &dyn T<'a>, y: &dyn T<'b>) {{}} }}\nfn main() {{}}"), &[], "a reordered method binder preserves its lifetime relationships");
    errors_at(&format!("{method}impl M for S {{ fn f<'a, 'b>(&self, x: &dyn T<'a>, y: &dyn T<'a>) {{}} }}\nfn main() {{}}"), &[(2, "item signature doesn't match")], "a shared method lifetime differs from two independent ones");

    let mixed_method = "trait T<'a> {} trait M { fn f<'a, 'b>(&self, x: &dyn T<'a>, y: &'b u8); } struct S;\n";
    errors_at(&format!("{mixed_method}impl M for S {{ fn f<'q, 'p>(&self, x: &dyn T<'p>, y: &'q u8) {{}} }}\nfn main() {{}}"), &[], "reordered lifetimes keep their relationships with ordinary references");
    errors_at(&format!("{mixed_method}impl M for S {{ fn f<'a, 'b>(&self, x: &dyn T<'b>, y: &'b u8) {{}} }}\nfn main() {{}}"), &[(2, "item signature doesn't match")], "a trait object cannot acquire a relationship with an independent parameter");

    let static_method = "trait T<'a> {} trait M { fn f<'a>(&self, x: &dyn T<'a>, y: &'a u8); } struct S;\n";
    errors_at(&format!("{static_method}impl M for S {{ fn f<'b>(&self, x: &dyn T<'b>, y: &'b u8) {{}} }}\nfn main() {{}}"), &[], "renaming both object and ordinary references preserves their relationship");
    errors_at(&format!("{static_method}impl M for S {{ fn f<'b>(&self, x: &dyn T<'b>, y: &'static u8) {{}} }}\nfn main() {{}}"), &[(2, "item signature doesn't match")], "a fixed static parameter is distinct from a method lifetime");


    let elided = "trait T<'a> {} trait M { fn f<'a>(&self, x: &dyn T<'a>, y: &u8); } struct S;\n";
    errors_at(&format!("{elided}impl M for S {{ fn f<'b>(&self, x: &dyn T<'b>, y: &'b u8) {{}} }}\nfn main() {{}}"), &[(2, "item signature doesn't match")], "an elided parameter is independent of the trait argument");
    errors_at(&format!("{elided}impl M for S {{ fn f<'a>(&self, x: &dyn T<'a>, y: &'a u8) {{}} }}\nfn main() {{}}"), &[(2, "item signature doesn't match")], "identical trait-argument spelling does not erase the relationship");
    errors_at(&format!("{elided}impl M for S {{ fn f<'b, 'c>(&self, x: &dyn T<'b>, y: &'c u8) {{}} }}\nfn main() {{}}"), &[], "an independent elided parameter can be written explicitly");
    errors_at(&format!("{elided}impl M for S {{ fn f<'b>(&self, x: &dyn T<'b>, y: &'static u8) {{}} }}\nfn main() {{}}"), &[(2, "item signature doesn't match")], "an elided input cannot be narrowed to static");
    errors_at(&format!("{static_method}impl M for S {{ fn f<'b>(&self, x: &dyn T<'b>, y: &u8) {{}} }}\nfn main() {{}}"), &[], "the impl may generalize an ordinary input");

    let result = "trait T<'a> {} trait M { fn f<'a>(&self, x: &dyn T<'a>) -> &u8; } struct S;\n";
    errors_at(&format!("{result}impl M for S {{ fn f<'b, 'c>(&'c self, x: &dyn T<'b>) -> &'c u8 {{ &0 }} }}\nfn main() {{}}"), &[], "the receiver may name the region shared with the result");
    errors_at(&format!("{result}impl M for S {{ fn f<'b>(&self, x: &dyn T<'b>) -> &'b u8 {{ &0 }} }}\nfn main() {{}}"), &[(2, "item signature doesn't match")], "an elided result takes its region from the receiver");
    errors_at(&format!("{result}impl M for S {{ fn f<'b>(&self, x: &dyn T<'b>) -> &'static u8 {{ &0 }} }}\nfn main() {{}}"), &[], "the impl may return a static reference");

    let many = "trait T<'a> {} struct S; impl<'a> T<'a> for S {}\nfn take<'a>(_: &dyn T<'a>, _: &dyn T<'a>, _: &dyn T<'a>) {}\n";
    errors_at(&format!("{many}fn f<'b>(s: &S, y: &dyn T<'b>, z: &dyn T<'b>) {{ let x: &dyn T = s; take(x, y, z); }}\nfn main() {{}}"), &[], "distinct sources may carry the same named lifetime");
    errors_at(&format!("{many}fn f<'b, 'c>(s: &S, y: &dyn T<'b>, z: &dyn T<'c>) {{ let x: &dyn T = s; take(x, y, z); }}\nfn main() {{}}"), &[(3, "mismatched types")], "different named lifetimes remain independent");

    let forwarded = "trait T<'a> {}\nfn id<'o, 'a>(x: &'o dyn T<'a>) -> &'o dyn T<'a> { x }\nfn take<'a>(_: &dyn T<'a>, _: &dyn T<'a>) {}\n";
    errors_at(&format!("{forwarded}fn f(x: &dyn T) {{ let y = id(x); take(x, y); take(id(y), x); }}\nfn main() {{}}"), &[], "call results can forward an unnamed input lifetime");
    errors_at(&format!("{forwarded}fn f(x: &dyn T, y: &dyn T) {{ let z = id(y); take(x, z); }}\nfn main() {{}}"), &[(4, "mismatched types")], "unrelated inputs keep distinct lifetimes across calls");

    let result = "trait T<'a> {}\nfn id<'o, 'a>(x: &'o dyn T<'a>) -> &'o dyn T<'a> { x }\nfn get<'o, 'a>(_: &'o dyn T<'a>) -> &'a u8 { &0 }\n";
    errors_at(&format!("{result}fn f<'o>(x: &'o dyn T) -> &'o u8 {{ get(id(x)) }}\nfn main() {{}}"), &[], "the forwarded trait lifetime still outlives the original borrow");
    errors_at(&format!("{result}fn f<'o>(x: &'o dyn T) -> &'static u8 {{ get(id(x)) }}\nfn main() {{}}"), &[(4, "may not live long enough")], "forwarding a borrow does not make it static");

    let nested = "trait T<U> {}\nfn take<'a>(_: &dyn T<&'a u8>) {}\n";
    errors_at(&format!("{nested}fn f(x: &dyn T<&u8>) {{ take(x); }}\nfn main() {{}}"), &[], "a reference lifetime inside a trait argument");
    let static_nested = "trait T<U> {}\nfn take(_: &dyn T<&'static u8>) {}\n";
    errors_at(&format!("{static_nested}fn f(x: &dyn T<&u8>) {{ take(x); }}\nfn main() {{}}"), &[(3, "mismatched types")], "a fixed unnamed reference lifetime cannot lengthen to static");

    let bounded = "trait T<'a> {}\nfn take<'a, 'b>(_: &dyn T<'a>, _: &'b u8) where 'a: 'b {}\n";
    errors_at(&format!("{bounded}fn f(x: &dyn T) {{ let byte = 0; take(x, &byte); }}\nfn main() {{}}"), &[], "the borrow fits within the object argument's lifetime");
    let static_bound = "trait T<'a> {}\nfn take<'a>(_: &dyn T<'a>) where 'a: 'static {}\n";
    errors_at(&format!("{static_bound}fn f(x: &dyn T) {{ take(x); }}\nfn main() {{}}"), &[(3, "may not live long enough")], "the outlives bound is enforced");
}

#[test]
fn trait_object_coercions_preserve_projected_source_regions() {
    let types = "trait T<'a> {}\nstruct S<'a>(&'a u8);\nimpl<'a> T<'a> for S<'a> {}\nstruct W<'a, 'b> { first: S<'b>, last: S<'a> }\n";
    let borrowed = "fn f<'o, 'a, 'b>(w: &'o W<'a, 'b>) -> &'o dyn T<'b> { let x: &dyn T = &w.first; x }";
    errors_at(&format!("{types}{borrowed}\nfn main() {{}}"), &[], "the first field uses the second lifetime of the structure");
    let other = borrowed.replace("dyn T<'b>", "dyn T<'a>");
    errors_at(&format!("{types}{other}\nfn main() {{}}"), &[(5, "`'b` must outlive `'a`")], "the other field's lifetime is independent");

    let reference = "struct WRef<'a, 'b> { field: &'a S<'b> }\nfn f<'a, 'b>(w: WRef<'a, 'b>) -> &'a dyn T<'b> { let x: &dyn T = w.field; x }";
    errors_at(&format!("{types}{reference}\nfn main() {{}}"), &[], "a projected reference keeps the field's pointee region");
}

#[test]
fn inferred_trait_object_regions_use_the_impl_type_argument_bounds() {
    let types = "trait T<'a> {}\nstruct S<U>(U);\nimpl<'a, U: 'a> T<'a> for S<U> {}\n";
    for ty in ["u8", "&'a u8", "Vec<&'a u8>"] {
        let f = format!("fn f<'a>(s: &'a S<{ty}>) -> &'a dyn T<'a> {{ let x: &dyn T = s; x }}");
        errors_at(&format!("{types}{f}\nfn main() {{}}"), &[], ty);
    }

    let known = "fn f<'a, 'b, U: 'b>(s: &'a S<U>, _: &'b ()) -> &'a dyn T<'b> { let x: &dyn T = s; x }";
    errors_at(&format!("{types}{known}\nfn main() {{}}"), &[], "the caller's type parameter bound");
    let unknown = known.replace("U: 'b", "U");
    errors_at(&format!("{types}{unknown}\nfn main() {{}}"), &[(4, "the parameter type `U` may not live long enough")], "the caller needs the type parameter bound");

    let shorter = "fn f<'a, 'b>(s: &'a S<&'a u8>, _: &'b ()) -> &'a dyn T<'b> { let x: &dyn T = s; x }";
    errors_at(&format!("{types}{shorter}\nfn main() {{}}"), &[(4, "lifetime may not live long enough")], "the inferred region must fit within the borrow");
}

#[test]
fn trait_object_coercions_carry_fixed_and_selectable_lifetimes() {
    let fresh = "trait T<'a> {} struct S; impl<'a> T<'a> for S {}\nfn take<'a>(_: &dyn T<'a>, _: &dyn T<'a>) {}\n";
    errors_at(&format!("{fresh}fn f<'b>(s: &S, y: &dyn T<'b>) {{ let x: &dyn T = s; take(x, y); take(y, x); }}\nfn main() {{}}"), &[], "named and inferred arguments in either order");
    errors_at(&format!("{fresh}fn f<'b>(x: &dyn T, y: &dyn T<'b>) {{ take(x, y); }}\nfn main() {{}}"), &[(3, "mismatched types")], "an unnamed input stays fixed");
    errors_at(&format!("{fresh}fn f<'s, 'b>(s: &'s S, y: &dyn T<'b>) -> &'s dyn T<'b> {{ let x: &dyn T = s; take(x, y); x }}\nfn main() {{}}"), &[], "the return agrees with the call's lifetime");
    errors_at(&format!("{fresh}fn f<'s, 'b>(s: &'s S, y: &dyn T<'b>) -> &'s dyn T<'static> {{ let x: &dyn T = s; take(x, y); x }}\nfn main() {{}}"), &[(3, "may not live long enough")], "returning a local cannot undo an earlier call constraint");

    errors_at(&format!("{fresh}fn f<'b>(s: &S, y: &dyn T<'b>) {{ let x: &dyn T = s; take(x, y); let _: &dyn T<'b> = x; }}\nfn main() {{}}"), &[], "a wildcard annotation can use a constrained lifetime");
    errors_at(&format!("{fresh}fn f<'b>(s: &S, y: &dyn T<'b>) {{ let x: &dyn T = s; take(x, y); let _: &dyn T<'static> = x; }}\nfn main() {{}}"), &[(3, "may not live long enough")], "a wildcard annotation cannot replace the chosen lifetime");

    errors_at(&format!("{fresh}fn f<'a>(s: &'a S) -> (&'a dyn T<'a>,) {{ let x: &dyn T = s; let pair = (x,); pair }}\nfn main() {{}}"), &[], "a tuple preserves an inferred trait lifetime");
    errors_at(&format!("{fresh}fn f<'a>(s: &'a S) -> ((&'a dyn T<'a>, u8), u8) {{ let x: &dyn T = s; let pair = ((x, 2), 3); let copy = pair; copy }}\nfn main() {{}}"), &[], "copying a nested tuple preserves the object's origin");
    errors_at(&format!("{fresh}fn f<'o, 'a>(s: &'o S, y: &dyn T<'a>) -> (&'o dyn T<'static>,) {{ let x: &dyn T = s; let pair = (x,); take(x, y); pair }}\nfn main() {{}}"), &[(3, "may not live long enough")], "a tuple cannot replace the lifetime fixed by an earlier call");
    errors_at(&format!("{fresh}fn f<'o>(s: &'o dyn T) -> (&'o dyn T<'static>,) {{ let pair = (s,); pair }}\nfn main() {{}}"), &[(3, "mismatched types")], "a tuple cannot make an unnamed input lifetime static");

    errors_at(&format!("{fresh}fn f<'a>(s: &'a S) -> &'a dyn T<'a> {{ let x: &dyn T = s; let pair = ((x,),); (pair.0).0 }}\nfn main() {{}}"), &[], "projection retains the nested object's origin");

    errors_at(&format!("{fresh}fn f<'a>(s: *const S) -> *const dyn T<'a> {{ let x: *const dyn T = s; x }}\nfn main() {{}}"), &[], "a raw pointer unsizes with an inferred trait argument");
    errors_at(&format!("{fresh}fn f<'a>(s: *mut S) -> *mut dyn T<'a> {{ let x: *mut dyn T = s; x }}\nfn main() {{}}"), &[], "a mutable raw pointer keeps the same inferred trait argument");
    errors_at(&format!("{fresh}fn f<'a>(s: *mut S) -> *const dyn T<'a> {{ let x: *mut dyn T = s; x }}\nfn main() {{}}"), &[], "changing pointer mutability preserves the inferred lifetime");
    errors_at(&format!("{fresh}fn f(s: *const dyn T) -> *const dyn T<'static> {{ let x = s; x }}\nfn main() {{}}"), &[(3, "mismatched types")], "an incoming raw pointer has a fixed trait lifetime");

    let qualified = "mod m { pub trait T<'a> {} pub struct S; impl<'a> T<'a> for S {} }\n";
    errors_at(&format!("{qualified}fn f<'a>(s: &'a m::S) -> &'a dyn m::T<'a> {{ let x: &dyn m::T = s; x }}\nfn main() {{}}"), &[], "a qualified principal keeps the impl's inferred lifetimes");

    let partial = "trait T<'a, 'b> {} struct S; impl<'a, 'b> T<'a, 'b> for S {}\n";
    errors_at(&format!("{partial}fn f<'a>(s: &'a S) -> &'a dyn T<'a, 'a> {{ let x: &dyn T<'a, '_> = s; x }}\nfn main() {{}}"), &[], "an explicit trait argument leaves other slots open");
    let tied = "trait T<'a, 'b> {} struct S; impl<'a> T<'a, 'a> for S {}\n";
    errors_at(&format!("{tied}fn f<'a>(s: &'a S) -> &'a dyn T<'a, 'a> {{ let x: &dyn T<'_, 'a> = s; x }}\nfn main() {{}}"), &[], "an earlier inferred slot can share a later explicit lifetime");
    errors_at(&format!("{tied}fn f<'a, 'b>(s: &'a S) -> &'a dyn T<'b, 'a> {{ let x: &dyn T<'_, 'a> = s; x }}\nfn main() {{}}"), &[(2, "mismatched types")], "a repeated slot remains tied to the explicit lifetime");

    let mixed = "trait T<'a, 'b> {} struct S; impl<'a> T<'static, 'a> for S {}\n";
    errors_at(&format!("{mixed}fn f<'a>(s: &'a S) -> &'a dyn T<'static, 'a> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[], "a fixed static slot beside a selectable slot");
    errors_at(&format!("{mixed}fn f<'a>(s: &'a S) -> &'a dyn T<'a, 'static> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[(2, "mismatched types")], "the static slot cannot be rebound");

    let source = "trait T<'a> {} struct S<'a>(&'a u8); impl<'a> T<'a> for S<'a> {}\n";
    errors_at(&format!("{source}fn f<'a>(s: &'a S<'a>) -> &'a dyn T<'a> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[], "the trait slot of a concrete source's lifetime");
    errors_at(&format!("{source}fn f<'a, 'b>(s: &'b S<'a>) -> &'b dyn T<'static> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[(2, "lifetime may not live long enough")], "the source lifetime cannot become static");

    let nested = "trait T<U> {} struct S; impl<'a> T<(&'a u8, &'a u8)> for S {}\n";
    errors_at(&format!("{nested}fn f<'a>(s: &'a S) -> &'a dyn T<(&'a u8, &'a u8)> {{ let x: &dyn T<(&u8, &u8)> = s; x }}\nfn main() {{}}"), &[], "equal inferred lifetimes in a tuple argument");
    errors_at(&format!("{nested}fn f<'a, 'b>(s: &'a S) -> &'a dyn T<(&'a u8, &'b u8)> {{ let x: &dyn T<(&u8, &u8)> = s; x }}\nfn main() {{}}"), &[(2, "lifetime may not live long enough")], "the impl equates lifetimes within the tuple argument");

    let bounded = "trait T<'a, 'b> {} struct S; impl<'a: 'b, 'b> T<'a, 'b> for S {}\n";
    errors_at(&format!("{bounded}fn f<'a>(s: &'a S) -> &'a dyn T<'a, 'a> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[], "equal lifetime arguments satisfy an impl's outlives bound");
    errors_at(&format!("{bounded}fn f<'o, 'a: 'b, 'b>(s: &'o S) -> &'o dyn T<'a, 'b> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[], "the caller proves the impl's bound");
    errors_at(&format!("{bounded}fn f<'o, 'a, 'b>(s: &'o S) -> &'o dyn T<'a, 'b> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[(2, "may not live long enough")], "independent lifetimes do not prove the bound");
    errors_at(&format!("{bounded}fn f<'a, 'b>() -> Box<dyn T<'a, 'b>> {{ Box::new(S) as Box<dyn T> }}\nfn main() {{}}"), &[(2, "may not live long enough")], "a direct unsizing proves the same bound");

    let static_arg = "trait T<U> {} struct S; impl T<&'static u8> for S {}\n";
    errors_at(&format!("{static_arg}fn f(s: &S) -> &dyn T<&'static u8> {{ let x: &dyn T<&u8> = s; x }}\nfn main() {{}}"), &[], "a fixed lifetime inside a trait type argument");
    errors_at(&format!("{fresh}fn f<'a>(s: &'a mut S) -> &'a dyn T<'a> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[], "a mutable concrete reference unsizes to a shared object reference");

    for (module, owner) in [("rc", "Rc"), ("sync", "Arc")] {
        let prefix = format!("use std::{module}::{owner}; trait T<'a> {{}} struct S; impl<'a> T<'a> for S {{}}\n");
        errors_at(&format!("{prefix}fn f<'a>() -> {owner}<dyn T<'a>> {{ let x: {owner}<dyn T> = {owner}::new(S); x }}\nfn main() {{}}"), &[], owner);
        errors_at(&format!("{prefix}fn f(x: {owner}<dyn T>) -> {owner}<dyn T<'static>> {{ x }}\nfn main() {{}}"), &[(2, "mismatched types")], owner);
        let id = format!("{prefix}fn id<'a>(x: {owner}<dyn T<'a>>) -> {owner}<dyn T<'a>> {{ x }}\n");
        errors_at(&format!("{id}fn f<'b>(x: {owner}<dyn T<'b>>) -> {owner}<dyn T<'b>> {{ id(x) }}\nfn main() {{}}"), &[], owner);
    }
}

#[test]
fn part105_placeholders_of_the_function_in_closures_under_binders() {
    // (`takes(|x| need::<T>(x))` with `F: for<'hr> FnOnce(*mut &'hr ())` and `fn need<'a, T: 'a>(_: *mut &'a ())`:
    // T must outlive the closure's own placeholder, so 'static (E0310,
    // nll/closure-requirements/thread_scope_incorrect_implied_bound); not through a covariant `&'hr ()`, nor with
    // `T: 'static`; each checked against rustc 1.97)
    let decls = "fn takes<F: for<'hr> FnOnce(*mut &'hr ())>(_f: F) {}\nfn need<'a, T: 'a>(_: *mut &'a ()) {}\nfn takes2<F: for<'hr> FnOnce(&'hr ())>(_f: F) {}\nfn need2<'a, T: 'a>(_: &'a ()) {}\n";
    errors_at(&format!("{decls}pub fn r<T>() {{ takes(|x| need::<T>(x)); }}\nfn main() {{}}\n"), &[(5, "may not live long enough")], "placeholder in a closure under a binder");
    errors_at(&format!("{decls}pub fn r<T: 'static>() {{ takes(|x| need::<T>(x)); }}\npub fn r2<T>() {{ takes2(|x| need2::<T>(x)); }}\nfn main() {{}}\n"), &[], "placeholder in a closure under a binder, met");
    errors_at("struct Outlives<'hr: 'scope, 'scope>(*mut (&'scope (), &'hr ()));\nimpl<'hr, 'scope> Outlives<'hr, 'scope> {\n    fn outlives_hr<T: 'hr>(self) {}\n}\nfn takes_closure_implied_bound<'scope>(_f: impl for<'hr> FnOnce(Outlives<'hr, 'scope>)) {}\npub fn requires_external_outlives_hr<T>() {\n    takes_closure_implied_bound(|proof| proof.outlives_hr::<T>());\n}\nfn main() {}\n", &[(7, "may not live long enough")], "thread_scope_incorrect_implied_bound");
}

#[test]
fn part105_trait_objects_eliding_the_fns_lifetimes() {
    // (`tup as Box<dyn Trait>` returned for a `Box<dyn Trait<'t>>` of the impl's 't, a `let o: &dyn Trait` returned for a
    // `&'a dyn Trait<'a>`, and a `Box<dyn Fn(&u8, &u8)>` returned for a `Box<dyn for<'b> Fn(&'b u8, &'b u8)>`, more
    // general than it: each accepted, as by rustc 1.97; the other way is still E0308)
    errors_at("pub trait Trait<'a> { fn short(&self) -> isize; }\nimpl<'s> Trait<'s> for (isize, isize) { fn short(&self) -> isize { self.1 } }\npub trait MakerTrait { fn mk() -> Self; }\nimpl<'t> MakerTrait for Box<dyn Trait<'t> + 'static> {\n    fn mk() -> Box<dyn Trait<'t> + 'static> {\n        let tup: Box<(isize, isize)> = Box::new((4, 5));\n        tup as Box<dyn Trait>\n    }\n}\npub fn f<'a>(t: &'a (isize, isize)) -> &'a dyn Trait<'a> { let o: &dyn Trait = t; o }\npub fn g() -> Box<dyn for<'b> Fn(&'b u8, &'b u8)> { let b: Box<dyn Fn(&u8, &u8)> = Box::new(|_, _| ()); b }\nfn main() {}\n", &[], "elided dyn lifetimes of the fn's");
    errors_at("trait T<'a> {}\npub fn f(v: Box<dyn T<'_>>) -> Box<dyn T<'static>> { v }\nfn main() {}\n", &[(2, "mismatched types")], "an unnamed input lifetime is fixed");
    errors_at("trait T<'a> {}\npub fn f<'a>(v: &'a dyn T) -> &'a dyn T<'static> { let local = v; local }\nfn main() {}\n", &[(2, "mismatched types")], "a local copied from an elided input");
    errors_at("trait T<'a> {}\nstruct S; impl<'a> T<'a> for S {}\nfn f<'a>(s: &'a S) -> &'a dyn T<'a> { let x: &dyn T<'_> = s; x }\nfn main() {}\n", &[], "explicit inference at concrete unsizing");
    assert!(check_ed("trait T<'a> {}\nfn f<'a>(s: &'a mut T<'a>) -> &'a mut dyn T<'a> { s }\nfn main() {}\n", 2015).is_empty());
    let reb = "trait T<'a> {} struct S; impl<'a> T<'a> for S {}\n";
    errors_at(&format!("{reb}fn f<'a>(s: &'a S) -> &'a dyn T<'a> {{ let x: &dyn T = s; &*x }}\nfn main() {{}}"), &[], "reborrow of a freshly unsized object");
    errors_at(&format!("{reb}fn f<'a>(s: &'a mut S) -> &'a mut dyn T<'a> {{ let x: &mut dyn T = s; &mut *x }}\nfn main() {{}}"), &[], "a mutable reborrow keeps the freshly unsized object’s lifetime");
    errors_at(&format!("{reb}fn f<'a>(x: &'a mut dyn T) -> &'a mut dyn T<'static> {{ &mut *x }}\nfn main() {{}}"), &[(2, "mismatched types")], "a mutable reborrow cannot choose a new lifetime for an input");
    errors_at(&format!("{reb}fn f<'a>(s: &'a S) -> &'a dyn T<'a> {{ let mut x: &dyn T = s; x }}\nfn main() {{}}"), &[], "an unmodified mutable binding keeps its coercion");
    errors_at(&format!("{reb}fn f<'a>(s: &'a S, a: &'a dyn T) -> &'a dyn T<'static> {{ let mut x: &dyn T = s; x = a; x }}\nfn main() {{}}"), &[(2, "mismatched types")], "a later assignment prevents choosing the initial trait lifetime");
    errors_at(&format!("{reb}fn f<'a>(s: &'a S, a: &'a dyn T) -> &'a dyn T<'static> {{ let mut x: &dyn T = s; let ref mut y = x; *y = a; x }}\nfn main() {{}}"), &[(2, "mismatched types")], "a mutable pattern can write the binding");

    let fixed = "trait T<'a> {} struct S; impl T<'static> for S {}\n";
    errors_at(&format!("{fixed}fn f(s: &S) -> &dyn T<'static> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[], "the selected impl fixes the omitted argument to static");
    errors_at(&format!("{fixed}fn f<'a>(s: &'a S) -> &'a dyn T<'a> {{ let x: &dyn T = s; x }}\nfn main() {{}}"), &[(2, "")], "a fixed static argument cannot become an arbitrary lifetime");
    let obj = "trait T<'a,'b> {}\nstruct S;\n";
    let body = "pub fn f<'a,'b>(s: &'a S) -> &'a dyn T<'a,'b> { let x: &dyn T = s; x }\nfn main() {}\n";
    errors_at(&format!("{obj}impl<'a,'b> T<'a,'b> for S {{}}\n{body}"), &[], "each trait lifetime is independently selectable");
    errors_at(&format!("{obj}impl<'a> T<'a,'a> for S {{}}\n{body}"), &[(4, "lifetime may not live long enough")], "the selected impl equates the trait lifetimes");
    errors_at(&format!("{obj}impl<'a> T<'a,'a> for S {{}}\nfn f<'a>(s: &'a S) -> &'a dyn T<'a,'a> {{ let x: &dyn T = s; let y = x; y }}\nfn main() {{}}"), &[], "a destination can preserve equal impl slots");
    let repeated = "trait T<'a> {}\nfn take<'a>(_: &dyn T<'a>, _: &dyn T<'a>) {}\n";
    errors_at(&format!("{repeated}fn f(x: &dyn T) {{ take({{ let _ = 0; x }}, x); }}\nfn main() {{}}"), &[], "a block tail has the input's origin");
    errors_at(&format!("{repeated}fn f(x: &dyn T, y: &dyn T) {{ take({{ let x = y; x }}, x); }}\nfn main() {{}}"), &[(3, "mismatched types")], "a shadowed block tail does not take the outer origin");
    errors_at("pub fn h() -> Box<dyn Fn(&u8, &u8)> { let b: Box<dyn for<'b> Fn(&'b u8, &'b u8)> = Box::new(|_, _| ()); b }\nfn main() {}\n", &[(1, "mismatched types")], "dyn binder less general");
}

#[test]
fn part105_casts_to_an_expected_slice_reference() {
    // (`&[1] as _` where a `&[i32]` or a `&mut &'static [i32]`'s referent is expected: the unsizing coercion, as `&[1]
    // as &[i32]` is (rustc 1.97 accepts each))
    errors_at("pub fn b() -> usize { let x: &[i32] = &[1] as _; x.len() }\npub fn c() -> usize { let out: &mut &'static [i32] = &mut (&[1] as _); out.len() }\nfn main() {}\n", &[], "as _ to an expected slice reference");
}

#[test]
fn part106_ref_mut_bindings_of_parameter_patterns() {
    // (`(ref mut v, _w): (u8, u8)`, `ref mut x: u8`, `[ref mut a, _]` and `P { ref mut a }` as parameters, and a
    // closure's `|(ref mut a, _b): (u8, u8)|`: the argument's own place, which rustc lets them borrow mutably
    // (async-await/argument-patterns); a `let (ref mut a, _) = t;` of a local `t` not `mut` is still E0596; each checked
    // against rustc 1.97)
    errors_at("pub fn f5((ref mut v, _w): (u8, u8)) -> u8 { *v = 1; *v }\npub fn f6(ref mut x: u8) -> u8 { *x += 1; *x }\npub fn f7([ref mut a, _]: [u8; 2]) -> u8 { *a = 3; *a }\npub struct P { pub a: u8 }\npub fn f8(P { ref mut a }: P) -> u8 { *a = 4; *a }\npub fn g() -> u8 { let c = |(ref mut a, _b): (u8, u8)| { *a += 1; *a }; c((1, 2)) }\nfn main() {}\n", &[], "ref mut parameter patterns");
    errors_at("pub fn k(t: (u8, u8)) -> u8 { let (ref mut a, _) = t; *a += 1; *a }\nfn main() {}\n", &[(1, "not declared as mutable")], "ref mut of a local not mut");
}

#[test]
fn part106_bounds_apart_in_lifetimes_only() {
    errors_at("trait Tr<'a> {}\ntype S<'a,'b,T> where T: Tr<'a> + Tr<'b> = T;\nfn main() {}\n", &[], "unenforced alias bounds");
    errors_at("trait Tr<'a> {}\nfn f<'a,'b>() where unsafe fn(&'a ()): Tr<'a>, fn(&'b ()): Tr<'a> {}\nfn main() {}\n", &[], "different function pointer safety");
    errors_at("trait Tr<'a> {}\nfn f<'a,'b>() where extern \"C\" fn(&'a ()): Tr<'a>, fn(&'b ()): Tr<'a> {}\nfn main() {}\n", &[], "different function pointer ABIs");
    errors_at("trait Tr<'a> {}\nfn f() where for<'x> fn(&'x ()): Tr<'static>, for<'y> fn(&'y ()): Tr<'static> {}\nfn main() {}\n", &[], "bound lifetimes inside function-pointer subjects");
    errors_at("trait Tr {}\nfn f<'a,'b>() where &'a (for<'x> fn(&'x ())): Tr, &'b (for<'y> fn(&'y ())): Tr {}\nfn main() {}\n", &[(2, "cannot satisfy")], "nested binders do not bind the outer reference");
    errors_at("trait Tr<'a,T> {}\nfn f<'a,'b,T:Tr<'a,[u8;1]> + Tr<'b,[u8;2]>>() {}\nfn main() {}\n", &[], "two distinct array lengths");
    errors_at("trait Tr<'a,T> {}\nfn f<'a,'b,T:Tr<'a,[u8;2]> + Tr<'b,[u8;2]>>() {}\nfn main() {}\n", &[(2, "cannot satisfy")], "one array length");
    errors_at("fn f<'a,'b>() where &'a (): Sized, &'b (): Sized {}\nfn main() {}\n", &[], "the built-in Sized bound");
    errors_at("trait Tr<'a,'b> {}\nfn f<T:for<'x,'y> Tr<'x,'y> + for<'z> Tr<'z,'z>>() {}\nfn main() {}\n", &[], "different higher-ranked requirements");
    errors_at("trait Tr<'a> {}\nstruct S<'a,'b>(&'a u8, &'b u8);\nimpl<'a,'b> S<'a,'b> { fn f<T:Tr<'a>+Tr<'b>>() {} }\nfn main() {}\n", &[(3, "cannot satisfy")], "method bounds name lifetimes from the impl");
    // (two bounds of one trait on one type that differ in lifetimes only, as parameters' bounds or where clauses, on a
    // struct, a fn or a trait's `Self` (lifetimes/issue-34979): E0283 at the first not under a binder of its own; the
    // same bound twice, or other types, is not; each checked against rustc 1.97)
    errors_at("pub trait Foo {}\nimpl<'a, T> Foo for &'a T {}\nstruct Ctx<'a>(&'a ())\nwhere\n    &'a (): Foo,\n    &'static (): Foo;\nfn main() {}\n", &[(5, "cannot satisfy")], "where clauses apart in lifetimes");
    errors_at("pub trait Tr<'x> {}\npub fn f2<'a, T: Tr<'a> + Tr<'static>>(_t: T) {}\nfn main() {}\n", &[(2, "cannot satisfy `T: Tr<'a>`")], "bounds apart in lifetimes");
    errors_at("pub trait Tr<'x> {}\npub fn f6<'a, T>(_t: T)\nwhere\n    T: for<'x> Tr<'x>,\n    T: Tr<'a>,\n{}\nfn main() {}\n", &[(5, "cannot satisfy `T: Tr<'a>`")], "one under a binder");
    errors_at("pub trait Tr<'x> {}\npub trait Tr2<X> {}\npub fn f1<'a, T: Tr<'a> + Tr<'a>>(_t: T) {}\npub fn f4<T: Tr2<u8> + Tr2<u16>>(_t: T) {}\npub fn f8<'a, 'b, T: Tr2<&'a u8> + Tr2<&'b u16>>(_t: T) {}\nfn main() {}\n", &[], "bounds told apart");
    // (one bound under binders of two names, `T: for<'a> Lifetime<'a>` and `for<'x> T: Lifetime<'x>`, is one bound
    // (dropck/dropck_traits))
    errors_at("pub trait Lifetime<'a> {}\npub struct Foo2<T: for<'a> Lifetime<'a>>(T) where for<'x> T: Lifetime<'x>;\nfn main() {}\n", &[], "one bound under two binders");
}

#[test]
fn part107_arguments_flow_by_callee_outlives() {
    // (`f(&x, &mut d)` with `fn f<'a, 'b: 'a>(x: &'b str, d: &mut &'a str)`: what x's borrow is may be stored in d's
    // referent by the callee's `'b: 'a`, as with one lifetime for both: E0597 when d is used after x goes, also with the
    // bound in a where clause; nothing when d is not used after, as rustc 1.97)
    let body = "fn main() { let mut d: &str = \"hi\"; { let x = String::from(\"a\"); f(&x, &mut d); } println!(\"{}\", d); }\n";
    errors_at(&format!("fn f<'a, 'b: 'a>(x: &'b str, d: &mut &'a str) {{ *d = x; }}\n{body}"), &[(2, "does not live long enough")], "outlives bound");
    errors_at(&format!("fn f<'a, 'b>(x: &'b str, d: &mut &'a str) where 'b: 'a {{ *d = x; }}\n{body}"), &[(2, "does not live long enough")], "where clause");
    errors_at("fn f<'a, 'b: 'a>(x: &'b str, d: &mut &'a str) { let _ = (x, d); }\nfn main() { let mut d: &str = \"hi\"; { let x = String::from(\"a\"); f(&x, &mut d); } }\n", &[], "not used after");
}

#[test]
fn part107_fn_pointer_subjects_under_binders() {
    // (two where clauses on fn pointer types under binders of their own that differ in the binders' names only are
    // not E0283; one on a fn pointer type of a declared lifetime and one under a binder are, as rustc 1.97 reports)
    errors_at("trait Tr<'a> {}\nfn f() where for<'x> fn(&'x ()): Tr<'static>, for<'y> fn(&'y ()): Tr<'static> {}\nfn main() {}\n", &[], "alpha-equivalent");
    errors_at("trait Tr<'a> {}\nfn g<'a>() where fn(&'a ()): Tr<'static>, for<'y> fn(&'y ()): Tr<'static> {}\nfn main() {}\n", &[(2, "cannot satisfy")], "one of a declared lifetime");
}

#[test]
fn part107_bounds_proved_by_where_clauses() {
    // (a callee's bound on a type parameter of the caller's, which the caller's where clause of the trait proves (`G:
    // Get<&'a i32>`): a trait's arguments are invariant, so the bound's regions are the where clause's, and the
    // argument's anonymous lifetime must outlive 'a (variance/variance-trait-matching, rustc's E0621), also when an
    // instance of the caller is made (main's `get1(&c)`). Not where the where clause is under a binder of its own, names
    // the same lifetime as the argument, or 'static; each checked against rustc 1.97)
    let pre = "trait Get<T> { fn get(&self) -> T; }\nfn pick<'b, G>(get: &'b G, x: &'b i32) -> i32 where G: Get<&'b i32> { let _ = (get, x); 0 }\n";
    errors_at(&format!("{pre}fn get1<'a, G>(get: &G) -> i32 where G: Get<&'a i32> {{ pick(get, &22) }}\nfn main() {{}}\n"), &[(3, "lifetime may not live long enough")], "proved by a where clause");
    errors_at(&format!("{pre}struct C;\nimpl<'x> Get<&'x i32> for C {{ fn get(&self) -> &'x i32 {{ &5 }} }}\nfn get1<'a, G>(get: &G) -> i32 where G: Get<&'a i32> {{ pick(get, &22) }}\nfn main() {{ get1(&C); }}\n"), &[(5, "lifetime may not live long enough")], "with an instance");
    errors_at(&format!("{pre}fn hr<G>(get: &G) -> i32 where G: for<'x> Get<&'x i32> {{ pick(get, &22) }}\nfn same<'a, G>(get: &'a G) -> i32 where G: Get<&'a i32> {{ pick(get, &22) }}\nfn st<G>(get: &'static G) -> i32 where G: Get<&'static i32> {{ pick(get, &22) }}\nfn main() {{}}\n"), &[], "where clauses that prove it");
}

#[test]
fn part107_opaque_tail_not_general() {
    // (a result `impl for<'a> MyTrait<&'a str>` whose body's tail calls a generic fn returning `impl MyTrait<Input>`,
    // Input written by none of its parameters: the trait is implemented for one type, no type of the binder's lifetime
    // (nll/relate_tys/opaque-hrtb): not general enough at the call, as rustc 1.97 reports)
    let pre = "trait MyTrait<T> {}\nstruct Foo;\nimpl<T> MyTrait<T> for Foo {}\nfn bar<Input>() -> impl MyTrait<Input> { Foo }\n";
    errors_at(&format!("{pre}fn foo() -> impl for<'a> MyTrait<&'a str> {{\n    bar()\n}}\nfn main() {{}}\n"), &[(6, "not general enough")], "binder lifetime");
}

#[test]
fn part108_block_values_through_type_parameters() {
    // (a block's value made by a call whose result holds its argument of a type parameter: the program's `fn id<T>(t:
    // T) -> T`, `W::new`, and the prelude's `Mutex::new`, `RefCell::new`, `Rc::new`; a borrow of the block's local
    // in it is E0597 when the value is used after the block, as rustc 1.97 reports at each)
    let pre = "use std::cell::RefCell;\nuse std::rc::Rc;\nuse std::sync::Mutex;\nstruct W<T>(T);\nimpl<T> W<T> {\n    fn new(t: T) -> W<T> {\n        W(t)\n    }\n}\nfn id<T>(t: T) -> T {\n    t\n}\n";
    for (i, call) in ["id(&x)", "W::new(&x)", "Mutex::new(&x)", "RefCell::new(&x)", "Rc::new(&x)"].iter().enumerate() {
        errors_at(&format!("{pre}fn d() {{\n    let c = {{\n        let x = 1;\n        {call}\n    }};\n    let _d = c;\n}}\nfn main() {{}}\n"), &[(16, "`x` does not live long enough")], &format!("call {i}"));
    }
    // (a result that holds no type parameter of the argument's, or a value not used after: nothing)
    errors_at(&format!("{pre}fn len<T>(_t: T) -> usize {{\n    0\n}}\nfn d() {{\n    let c = {{\n        let x = 1;\n        len(&x)\n    }};\n    let _d = c;\n    let e = {{\n        let x = 1;\n        Mutex::new(&x);\n    }};\n    let _f = e;\n}}\nfn main() {{}}\n"), &[], "no flow");
}

#[test]
fn part108_returned_holders_of_dropped_locals() {
    // (a local whose loan a value holds that is returned: rustc 1.97's E0515 where it is returned, through a block, a
    // loop, a `let` and a constructor; E0597 at the borrow when the value is only used)
    let src = "fn a() -> Vec<&'static u8> {\n    let mut r = vec![];\n    {\n        let x = 1u8;\n        r.push(&x);\n    }\n    r\n}\nfn b<'a>(_y: &'a u8) -> Option<Vec<&'a u8>> {\n    let mut r = vec![];\n    for x in vec![1u8] {\n        r.push(&x);\n    }\n    Some(r)\n}\nfn c() -> usize {\n    let mut r = vec![];\n    {\n        let x = 1u8;\n        r.push(&x);\n    }\n    r.len()\n}\nfn f() -> &'static u8 {\n    let y = {\n        let z = 0;\n        &z\n    };\n    y\n}\nfn main() {}\n";
    errors_at(src, &[(7, "cannot return value referencing local variable `x`"), (14, "cannot return value referencing local variable `x`"), (20, "`x` does not live long enough"), (29, "cannot return value referencing local variable `z`")], "returned");
}

#[test]
fn part108_stores_through_method_chains() {
    // (what `.push(x)` stores through `m.entry(k).or_insert(v)` is stored into m, whose `&mut` the chain's results
    // hold: returned after the loop's `ref` binding is gone, E0515 (borrowck/return-local-binding-from-desugaring.rs,
    // rustc 1.97 at line 7))
    errors_at("use std::collections::HashMap;\nfn b(xs: Vec<u8>) -> HashMap<u8, Vec<&'static u8>> {\n    let mut result = HashMap::new();\n    for ref x in xs {\n        result.entry(1).or_insert(Vec::new()).push(x);\n    }\n    result\n}\nfn main() {}\n", &[(7, "cannot return value referencing temporary value")], "entry");
}

#[test]
fn part108_generic_fns_with_std_bounds() {
    // (a generic fn nothing calls, its parameter bounded by a std trait the program's table leaves out (Clone,
    // PartialEq, Default, Ord, Into): checked with placeholders as any other, E0515 as rustc 1.97 reports)
    for b in ["Clone", "PartialEq", "Default", "Ord", "Into<u8>"] {
        errors_at(&format!("fn g<I: {b}>(_xs: I) -> &'static u8 {{\n    let x = 1u8;\n    &x\n}}\nfn main() {{}}\n"), &[(3, "`x` is dropped when the function returns")], b);
    }
    // (and a parameter bounded by Iterator, looped over by `for`: its own iterator, as std's blanket IntoIterator
    // impl makes it)
    errors_at("fn g<I: Iterator<Item = u8>>(xs: I) -> &'static u8 {\n    for x in xs {\n        return &x;\n    }\n    panic!()\n}\nfn h<I: Iterator>(xs: &mut I) -> Vec<&I::Item> {\n    let mut result = Vec::new();\n    for ref x in xs {\n        result.push(x);\n    }\n    result\n}\nfn main() {}\n", &[(3, "`x` is dropped when the function returns"), (12, "cannot return value referencing temporary value")], "iterator");
}

#[test]
fn part108_aliases_with_lifetime_parameters() {
    // (`type Putter<'a> = Box<dyn FnMut(String) + 'a>` written `Putter`, `Putter<'_>` or `Putter<'b>` in a signature:
    // an object of that lifetime, so a closure that borrows a local may be passed for it; `Putter<'static>` is
    // 'static (E0597, rustc 1.97, which reports E0502 at line 8 too))
    let pre = "pub type Putter<'a> = Box<dyn FnMut(String) + 'a>;\n";
    for (i, sig) in ["mut emit: Putter", "mut emit: Putter<'_>"].iter().enumerate() {
        errors_at(&format!("{pre}pub fn map({sig}) {{\n    emit(String::new());\n}}\nfn main() {{\n    let mut v = vec![];\n    map(Box::new(|a| v.push(a)));\n    println!(\"{{}}\", v.len());\n}}\n"), &[], &format!("elided {i}"));
    }
    errors_at(&format!("{pre}pub fn map<'b>(mut emit: Putter<'b>) {{\n    emit(String::new());\n}}\nfn main() {{\n    let mut v = vec![];\n    map(Box::new(|a| v.push(a)));\n    println!(\"{{}}\", v.len());\n}}\n"), &[], "named");
    errors_at(&format!("{pre}pub fn map(mut emit: Putter<'static>) {{\n    emit(String::new());\n}}\nfn main() {{\n    let mut v = vec![];\n    map(Box::new(|a| v.push(a)));\n    println!(\"{{}}\", v.len());\n}}\n"), &[(7, "`v` does not live long enough")], "static");
}

#[test]
fn part108_raw_pointer_casts_and_empty_repeats() {
    // (a cast to a raw pointer holds no loan (mir/mir_autoderef.rs), and `&[x; 0]` is promoted whatever x is
    // (drop/repeat-drop.rs): rustc 1.97 accepts each)
    errors_at("struct D(u8);\nimpl Drop for D {\n    fn drop(&mut self) {}\n}\nfn dm(x: &mut (u32,)) -> &mut u32 {\n    &mut x.0\n}\nfn a() {\n    let mut r = (2u32,);\n    let p = &(dm(&mut r) as *mut _);\n    let q = &(&mut r.0 as *mut _);\n    println!(\"{}\", *p == *q);\n}\nfn b() {\n    let d = D(1);\n    let v: &'static [D; 0] = &[d; 0];\n    println!(\"{}\", v.len());\n}\nfn main() {}\n", &[], "accepted");
    // (`&[x; 2]` of a local is still a temporary, E0716)
    errors_at("fn b() {\n    let x = 1u8;\n    let v: &'static [u8; 2] = &[x; 2];\n    println!(\"{}\", v.len());\n}\nfn main() {}\n", &[(3, "temporary value dropped while borrowed")], "nonempty");
}

#[test]
fn part108_higher_ranked_object_subtypes_returned() {
    // (a body's value that is the result type's higher-ranked subtype, behind references: no deref coercion
    // (traits/object/trait-object-lifetime-conversion.rs); the other way is still a mismatch, as rustc 1.97 reports)
    errors_at("fn id<'c, 'b>(f: &'c &'b dyn Fn(&i32)) -> &'c &'b dyn Fn(&'static i32) {\n    f\n}\nfn main() {}\n", &[], "subtype");
    errors_at("fn id<'c, 'b>(f: &'c &'b dyn Fn(&'static i32)) -> &'c &'b dyn Fn(&i32) {\n    f\n}\nfn main() {}\n", &[(2, "mismatched types")], "supertype");
}

#[test]
fn part109_self_literals_in_closures() {
    // (`Self { .. }` in a closure of an impl's method is of the impl's self type, its lifetime the impl's: a value of
    // the closure's parameter's invariant lifetime in its field is "lifetime may not live long enough" both ways
    // (borrowck/issue-102209.rs), as rustc 1.97 reports at line 7; `N { .. }` takes the parameter's lifetime)
    let pre = "use std::marker::PhantomData;\npub struct B<'b> {\n    p: PhantomData<&'b mut &'b mut ()>,\n}\npub struct N<'n> {\n    p: PhantomData<&'n mut &'n mut ()>,\n}\nfn with<R, F: FnOnce(B<'_>) -> R>(f: F) -> R {\n    f(B { p: PhantomData })\n}\n";
    errors_at(&format!("{pre}impl<'n> N<'n> {{\n    pub fn a(&self) -> u8 {{\n        with(|b| {{\n            let _n = Self {{ p: b.p }};\n            0\n        }})\n    }}\n}}\nfn main() {{}}\n"), &[(14, "lifetime may not live long enough")], "self");
    errors_at(&format!("{pre}impl<'n> N<'n> {{\n    pub fn a(&self) -> u8 {{\n        with(|b| {{\n            let _n = N {{ p: b.p }};\n            0\n        }})\n    }}\n}}\nfn main() {{}}\n"), &[], "named");
}

#[test]
fn part109_aliases_with_type_parameters() {
    // (`type BF<'a, T> = Option<Box<dyn Fn(T) + 'a>>` written `BF<'a, A>`: its object's lifetime is 'a, so a closure
    // returned as a `Box<dyn FnOnce() -> ..>` ('static) that holds one is "lifetime may not live long enough", as
    // rustc 1.97 reports at line 4)
    errors_at("type BF<'a, T> = Option<Box<dyn Fn(T) + 'a>>;\nfn e<'a, A: 'a>(v: &'a u8) -> Box<dyn FnOnce() -> BF<'a, A>> {\n    let fut: BF<'a, A> = Some(Box::new(move |_x: A| { let _ = v; }));\n    Box::new(move || fut)\n}\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "generic");
}

#[test]
fn part109_borrows_tied_to_their_places() {
    // (a parameter or a field borrowed for a lifetime its referent's type names too (`&'a mut &'a str`, `&'a mut
    // Vec<&'a str>`, `struct P<'a>(&'a mut &'a str)`): the borrow lasts as long as the borrowed local's own type, so a
    // later use of the local is an error, as rustc 1.97 reports at lines 7, 12 and 18; none where the local is not used
    // after, or only before)
    errors_at("fn f<'a>(_x: &'a mut &'a str) {}\nfn g<'a>(_x: &'a mut Vec<&'a str>) {}\nstruct P<'a>(&'a mut &'a str);\nfn a() {\n    let mut d = \"hi\";\n    f(&mut d);\n    println!(\"{}\", d);\n}\nfn b() {\n    let mut v: Vec<&str> = Vec::new();\n    g(&mut v);\n    v.push(\"a\");\n}\nfn c() {\n    let mut d = \"hi\";\n    let p = P(&mut d);\n    let _ = p;\n    println!(\"{}\", d);\n}\nfn ok1() {\n    let mut d = \"hi\";\n    f(&mut d);\n}\nfn ok2() {\n    let mut d = \"hi\";\n    println!(\"{}\", d);\n    f(&mut d);\n}\nfn main() { a(); b(); c(); ok1(); ok2(); }\n", &[(7, "cannot use `d` because it was mutably borrowed"), (12, "cannot use `v` because it was mutably borrowed"), (18, "cannot use `d` because it was mutably borrowed")], "tied");
}

#[test]
fn part109_impl_outlives_at_prelude_receivers() {
    // (`impl<'a, 'b: 'a> Supertrait for (&'b str, &mut &'a str)` selected for `soup((x.as_str(), &mut d))` and
    // `(x.as_str(), &mut d).action()`: x's borrow, made by a prelude method, outlives d's type, so x is E0597 where d
    // is used after it is dropped (implied-bounds/implied-bounds-on-trait-hierarchy-1.rs's impl), as rustc 1.97 reports
    // at lines 16 and 24; none where x outlives d)
    errors_at("trait Supertrait {\n    fn action(self);\n}\nfn soup<T: Supertrait>(x: T) {\n    x.action();\n}\nimpl<'a, 'b: 'a> Supertrait for (&'b str, &mut &'a str) {\n    fn action(self) {\n        *self.1 = self.0;\n    }\n}\nfn a() {\n    let mut d = \"hi\";\n    {\n        let x = \"Hello World\".to_string();\n        soup((x.as_str(), &mut d));\n    }\n    println!(\"{}\", d);\n}\nfn b() {\n    let mut d = \"hi\";\n    {\n        let x = \"Hello World\".to_string();\n        (x.as_str(), &mut d).action();\n    }\n    println!(\"{}\", d);\n}\nfn ok() {\n    let x = \"Hello World\".to_string();\n    let mut d = \"hi\";\n    soup((x.as_str(), &mut d));\n    println!(\"{}\", d);\n}\nfn main() { a(); b(); ok(); }\n", &[(16, "`x` does not live long enough"), (24, "`x` does not live long enough")], "impl outlives");
}

#[test]
fn part110_type_arguments_only_bounds_name() {
    // (`U` of `fn subs<T, U>(x: T) where T: Subtrait<U>` is the one impl's `&'a &'b str`, with `impl<'a, 'b>
    // Subtrait<&'a &'b str> for (&'b str, &mut &'a str)`: inferred from that impl or written (`subs::<_, &&str>`), it
    // is well formed, so 'b: 'a, and x's borrow outlives d's type: E0597 where d is used after x is dropped
    // (implied-bounds/implied-bounds-on-trait-hierarchy-1.rs), as rustc 1.97 reports at lines 8 and 16; none where x
    // outlives d)
    errors_at("trait Subtrait<T> {}\nfn subs<T, U>(_x: T) where T: Subtrait<U> {}\nimpl<'a, 'b> Subtrait<&'a &'b str> for (&'b str, &mut &'a str) {}\nfn a() {\n    let mut d = \"hi\";\n    {\n        let x = \"Hello World\".to_string();\n        subs((x.as_str(), &mut d));\n    }\n    println!(\"{}\", d);\n}\nfn b() {\n    let mut d = \"hi\";\n    {\n        let x = \"Hello World\".to_string();\n        subs::<_, &&str>((x.as_str(), &mut d));\n    }\n    println!(\"{}\", d);\n}\nfn ok() {\n    let x = \"Hello World\".to_string();\n    let mut d = \"hi\";\n    subs((x.as_str(), &mut d));\n    println!(\"{}\", d);\n}\nfn main() { a(); b(); ok(); }\n", &[(8, "`x` does not live long enough"), (16, "`x` does not live long enough")], "bound-only");
}

#[test]
fn part110_struct_bounds_of_parameter_types() {
    // (a parameter's type `Bar<(&'a str,)>` of `struct Bar<T: Trait>` is well formed only if `(&'a str,): Trait`
    // holds, and its impl `impl<X: 'static> Trait for (X,)` asks 'a: 'static, which the fn's implied bounds do not
    // give (they are the type's own declarations, not an impl's): E0477 at the signature, as rustc 1.97 reports at
    // line 7 (implied-bounds/from-trait-impl.rs); none for `(&'static str,)` or an impl that asks nothing)
    errors_at("trait Trait {}\nimpl<X: 'static> Trait for (X,) {}\nimpl<'a> Trait for &'a u8 {}\nstruct Bar<T: Trait>(T);\nfn ok1(_bar: Bar<(&'static str,)>) {}\nfn ok2(_bar: Bar<&u8>) {}\nfn bad<'a>(_x: &'a u8, _bar: Bar<(&'a str,)>) {}\nfn main() {}\n", &[(7, "does not fulfill the required lifetime")], "struct bounds");
}

#[test]
fn part111_associated_type_bounds() {
    // (`A: Iterator<Item: Copy>` is `A: Iterator` and `A::Item: Copy`, in a fn's generics and where clauses and in a
    // trait's (for<'a> bounds too), and an impl's or a trait's where clause on its parameter's associated type is its
    // members' environment: no error but the last fn's, where Item is only Clone, E0277 at line 15 as rustc 1.97
    // (associated-type-bounds/trait-params.rs))
    errors_at("pub fn assert_copy<T: Copy>() {}\npub fn assert_forall_into<T: for<'a> Into<&'a u8>>() {}\nfn f<A: Iterator<Item: Copy>>() { assert_copy::<A::Item>(); }\nfn g<A>() where A: Iterator<Item: Copy> { assert_copy::<A::Item>(); }\ntrait Case1<A> where A: Iterator<Item: Copy> {\n    fn _a() { assert_copy::<A::Item>(); }\n}\ntrait Case2<D> where D: Iterator<Item: for<'a> Into<&'a u8>> {\n    fn _d() { assert_forall_into::<D::Item>(); }\n}\nstruct S<A>(A);\nimpl<A: Iterator> S<A> where A::Item: Copy {\n    fn _a() { assert_copy::<A::Item>(); }\n}\nfn bad<A: Iterator<Item: Clone>>() { assert_copy::<A::Item>(); }\nfn main() {}\n", &[(15, "the trait bound")], "atb");
}

#[test]
fn part111_trait_object_bindings_against_their_traits_bounds() {
    // (a trait object for a parameter's bound: its bindings meet the bounds its trait declares on them, with
    // bindings too (`type U: Is<T = Self::V>`, E0271), a supertrait's associated types' (E0277), and its supertraits'
    // bindings (`trait Trait: SuperTrait<A = <Self as SuperTrait>::B>`, E0271), each as rustc 1.97
    // (traits/associated_type_bound/check-trait-object-bounds-4.rs to -6.rs, traits/object/enforce-supertrait-projection.rs))
    let is = "trait Is {\n    type T;\n}\nimpl<U> Is for U {\n    type T = U;\n}\n";
    errors_at(&format!("{is}trait Obj {{\n    type U: Is<T = Self::V>;\n    type V;\n}}\nfn is_obj<T: ?Sized + Obj>(_: &T) {{}}\nfn f(x: &dyn Obj<U = i32, V = i64>) {{\n    is_obj(x)\n}}\nfn main() {{}}\n"), &[(13, "(E0271)")], "binding of a bound");
    errors_at(&format!("{is}trait Obj {{\n    type U: Is<T = Self::V>;\n    type V;\n}}\nfn is_obj<T: ?Sized + Obj>(_: &T) {{}}\nfn f(x: &dyn Obj<U = i64, V = i64>) {{\n    is_obj(x)\n}}\nfn main() {{}}\n"), &[], "binding of a bound met");
    errors_at("trait Super {\n    type Y: Clone;\n}\ntrait X: Super {}\nfn f<T: X + ?Sized>() {}\nfn main() {\n    f::<dyn X<Y = str>>();\n}\n", &[(7, "(E0277)")], "a supertrait's associated type");
    let sup = "trait SuperTrait {\n    type A;\n    type B;\n}\ntrait Trait: SuperTrait<A = <Self as SuperTrait>::B> {}\nfn foo<A, B, T: ?Sized>(_: A) where T: Trait<B = B> {}\n";
    errors_at(&format!("{sup}fn main() {{\n    foo::<u8, u16, dyn Trait<A = u8, B = u16>>(1u8);\n}}\n"), &[(8, "(E0271)")], "a supertrait's binding");
    errors_at(&format!("{sup}fn main() {{\n    foo::<u16, u16, dyn Trait<A = u16, B = u16>>(1u16);\n}}\n"), &[], "a supertrait's binding met");
}

#[test]
fn part111_bindings_to_impl_trait_and_late_bound_method_arguments() {
    // (`Output = impl IntoIterator<..>` in a trait object is a binding, not an associated type bound
    // (impl-trait/in-trait/late-bound-in-object-assocty.rs); a method's `&self` lifetime is late-bound, so `b.a::<'_>()`
    // is the late_bound_lifetime_arguments lint, not E0107, and a type argument for it is E0107 (in a generic fn
    // nothing calls too, lifetimes/late-bound-lifetime-parameters-60622.rs), each as rustc 1.97)
    errors_at("trait Test {\n    fn foo<'a>(&'a self) -> Box<dyn Iterator<Item = impl Copy>> {\n        Box::new([1u8].into_iter())\n    }\n}\nfn main() {}\n", &[], "binding to impl Trait in dyn");
    let b = "struct B;\nimpl B {\n    fn a(&self) {}\n}\n";
    errors_at(&format!("{b}fn main() {{\n    B.a::<'_>();\n}}\n"), &[], "late-bound lifetime argument");
    errors_at(&format!("{b}fn main() {{\n    B.a::<u8>();\n}}\n"), &[(6, "(E0107)")], "type argument");
    errors_at(&format!("{b}fn f<T>(b: &B) {{\n    b.a::<'_, T>();\n}}\nfn main() {{}}\n"), &[(6, "(E0107)")], "type argument in an uncalled generic fn");
}

#[test]
fn part111_review_object_bindings_of_other_traits_and_qualified_where_clauses() {
    // (CodeRabbit on #628, each as rustc 1.97: an impl of another trait for an object gives that trait's A, not the
    // object's binding; a where clause on a projection that is an object checks its bindings (E0271); a where clause
    // `<A as Iterator>::Item: Copy` of a fn or an impl is as `A::Item: Copy`; and the other arguments of a bound with an
    // associated type bound keep their text, `(u8,)` and `3`)
    errors_at("trait Obj { type A; }\ntrait Other { type A; }\nimpl Other for dyn Obj<A = u8> { type A = u16; }\nfn f<T: Other<A = u16> + ?Sized>() {}\nfn main() { f::<dyn Obj<A = u8>>(); }\n", &[], "another trait's impl for the object");
    errors_at("trait Is { type T; }\nimpl<U> Is for U { type T = U; }\ntrait Obj { type U: Is<T = Self::V>; type V; }\ntrait Carrier { type A: ?Sized; }\nstruct C;\nimpl Carrier for C { type A = dyn Obj<U = i32, V = i64>; }\nfn need<T: Carrier>() where T::A: Obj {}\nfn main() { need::<C>(); }\n", &[(8, "(E0271)")], "a projection that is an object");
    errors_at("pub fn assert_copy<T: Copy>() {}\nstruct S<A>(A);\nimpl<A: Iterator> S<A> where <A as Iterator>::Item: Copy {\n    fn _a() { assert_copy::<A::Item>(); }\n}\nfn f<A: Iterator>() where <A as Iterator>::Item: Copy { assert_copy::<A::Item>(); }\nfn main() {}\n", &[], "qualified where clauses");
    errors_at("trait Tr<X> { type Item; }\nimpl Tr<(u8,)> for u32 { type Item = u8; }\nfn g<T: Tr<(u8,), Item: Copy>>() {}\ntrait Tc<const N: usize> { type Item; }\nimpl Tc<3> for u32 { type Item = u8; }\nfn h<T: Tc<3, Item: Copy>>() {}\nfn main() { g::<u32>(); h::<u32>(); }\n", &[], "other arguments as written");
}

#[test]
fn part111_shorthand_of_a_bound_with_bindings() {
    // (`T::G` in a signature with `T: for<'r> X<'r, G = u8>`: the binding does not say which 'r the trait's argument
    // is, E0212 as without it; a binder that the trait's arguments do not name is no error, each as rustc 1.97)
    errors_at("trait X<'a> {\n    type G;\n}\nfn a<T: for<'r> X<'r, G = u8>>(g: T::G) {}\nfn main() {}\n", &[(4, "(E0212)")], "binding");
    errors_at("trait X<'a> {\n    type G;\n}\nfn b<T: for<'r> X<'r, G = &'r u8>>(g: T::G) {}\nfn main() {}\n", &[(4, "(E0212)")], "binding with the binder's lifetime");
    errors_at("trait X<'a> {\n    type G;\n}\nfn c<'a, T: for<'r> X<'a, G = u8>>(g: T::G) -> u8 { g }\nfn main() {}\n", &[], "binder not in the arguments");
}

#[test]
fn part112_implied_bounds_of_a_projection_result() {
    // (`fn extend_inner<'a, 'b>(x: &'a str) -> <&'b &'a () as ToArg<&'b str>>::Arg`: the result's projection's self type
    // implies 'a: 'b in the body, and a caller must prove it, called directly, through a fn pointer annotation or a cast
    // with holes (implied-bounds/implied-bounds-on-nested-references-plus-variance-unnormalized.rs); one whose own
    // bounds give it is no error, each as rustc 1.97)
    let p = "trait ToArg<T> {\n    type Arg;\n}\nimpl<T, U> ToArg<T> for U {\n    type Arg = T;\n}\nfn extend_inner<'a, 'b>(x: &'a str) -> <&'b &'a () as ToArg<&'b str>>::Arg { x }\n";
    errors_at(&format!("{p}fn extend<'a, 'b>(x: &'a str) -> &'b str {{\n    extend_inner(x)\n}}\nfn main() {{}}\n"), &[(9, "lifetime may not live long enough")], "direct call");
    errors_at(&format!("{p}fn extend<'a, 'b>(x: &'a str) -> &'b str {{\n    let f: fn(&'a str) -> &'b str = extend_inner;\n    f(x)\n}}\nfn main() {{}}\n"), &[(9, "lifetime may not live long enough")], "fn pointer");
    errors_at(&format!("{p}fn extend<'a, 'b>(x: &'a str) -> &'b str {{\n    (extend_inner as fn(_) -> _)(x)\n}}\nfn main() {{}}\n"), &[(9, "lifetime may not live long enough")], "cast with holes");
    errors_at(&format!("{p}fn ok<'a: 'b, 'b>(x: &'a str) -> &'b str {{\n    extend_inner(x)\n}}\nfn ok2<'a: 'b, 'b>(x: &'a str) -> &'b str {{\n    (extend_inner as fn(_) -> _)(x)\n}}\nfn main() {{}}\n"), &[], "bounds that give it");
    // (CodeRabbit on #629: the result's regions are the part the impl's value is, not one whose type is alike (`type
    // Out = &'static str;` of `impl<'a> Ret for &'a str`), and a part that names a type alias is not taken (its regions
    // are in another order expanded))
    errors_at("trait Ret { type Out; }\nimpl<'a> Ret for &'a str {\n    type Out = &'static str;\n}\nfn projected<'a>(_: &'a str) -> <&'a str as Ret>::Out {\n    \"ok\"\n}\nfn keep<'a>(x: &'a str) -> &'static str {\n    projected(x)\n}\nfn main() {}\n", &[], "a value of the impl's own");
    errors_at("type Flip<'a, 'b> = (&'b str, &'a str);\ntrait Identity { type Out; }\nimpl<T> Identity for T { type Out = T; }\nfn projected<'a, 'b>(x: &'b str, y: &'a str) -> <Flip<'a, 'b> as Identity>::Out {\n    (x, y)\n}\nfn use_it<'a, 'b>(x: &'b str, y: &'a str) -> (&'b str, &'a str) {\n    projected(x, y)\n}\nfn main() {}\n", &[], "a part that names an alias");
}

#[test]
fn part113_closure_stores_a_parameter_in_a_capture() {
    // (a closure passed where the bound gives its parameter the callee's lifetime (`impl FnOnce(&'a i32)` next to `_:
    // &'a i32`), whose body stores the parameter in a capture: the capture holds what the argument for 'a borrows
    // (closures/issue-113087.rs, as rustc's closure region requirements); not a copy of it, a vector of the loop's
    // own, a local the body declares, nor a higher-ranked bound's parameter, each as rustc 1.97)
    let f = "fn some_fn<'a>(_: &'a i32, f: impl FnOnce(&'a i32)) { f(&0) }\n";
    errors_at(&format!("{f}fn main() {{\n    let mut v: Vec<&i32> = vec![];\n    for a in [1] {{\n        some_fn(&a, |c| v.push(c));\n    }}\n    drop(v);\n}}\n"), &[(5, "does not live long enough")], "push into a capture");
    errors_at(&format!("{f}fn main() {{\n    let some_closure = |_| {{}};\n    for a in [1] {{\n        some_fn(&a, |c| {{\n            some_closure(c);\n        }});\n    }}\n}}\n"), &[(5, "does not live long enough")], "a captured closure of one region");
    errors_at(&format!("{f}fn main() {{\n    let mut r: &i32 = &0;\n    for a in [1] {{\n        some_fn(&a, |c| r = c);\n    }}\n    println!(\"{{}}\", r);\n}}\n"), &[(5, "does not live long enough")], "an assignment to a capture");
    errors_at(&format!("{f}fn main() {{\n    for a in [1] {{\n        let mut v: Vec<&i32> = vec![];\n        some_fn(&a, |c| v.push(c));\n        println!(\"{{}}\", v.len());\n    }}\n    let mut w: Vec<i32> = vec![];\n    for a in [1] {{\n        some_fn(&a, |c| w.push(*c));\n    }}\n    println!(\"{{}}\", w.len());\n    let mut s: Vec<&i32> = vec![];\n    for a in [1] {{\n        some_fn(&a, |c| {{ let mut s: Vec<&i32> = vec![]; s.push(c); }});\n    }}\n    s.push(&0);\n}}\n"), &[], "no error");
}

#[test]
fn a_reference_pattern_still_borrows_the_match_temporary() {
    let src = r#"fn make() -> Result<&'static str, String> { Err(String::from("owned")) }
fn main() {
    let value = match make() {
        Ok(item) => item,
        Err(ref error) => error.as_str(),
    };
    println!("{value}");
}
"#;
    errors_at(src, &[(3, "temporary value dropped while borrowed")], "reference pattern");
}

#[test]
fn rust_2018_closure_result_can_copy_through_a_captured_reference() {
    let src = r#"
struct Cursor<'a> { text: Option<&'a str>, offset: usize }
impl<'a> Cursor<'a> {
    fn next(&mut self) -> Option<(usize, &'a str)> {
        self.text.take().map(|s| (s.as_ptr() as usize - self.offset, s))
    }
}
fn main() {
    let mut cursor = Cursor { text: Some("hello"), offset: 0 };
    let _ = cursor.next();
}
"#;
    let diagnostics = check_ed(src, 2018);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let escaping = r#"
struct Cursor { offset: usize }
fn bad<'a>(cursor: &mut Cursor) -> Option<&'a usize> {
    Some(()).map(|_| &cursor.offset)
}
fn main() {}
"#;
    let diagnostics = check_ed(escaping, 2018);
    assert!(diagnostics.iter().any(|(_, error)| error.contains("E0373") || error.contains("lifetime may not live long enough")), "{diagnostics:?}");
}

#[test]
fn part114_lifetime_errors_in_generics_and_bounds() {
    // (E0658: a where clause's binder declares only lifetimes, also an impl's associated type's
    // (associated-type-where-non-lifetime-type))
    let tr = "trait Foo { type Bar<'a> where Self: Sized; }\n";
    errors_at(&format!("{tr}impl Foo for () {{ type Bar<'a> = () where for<T> T:; }}\nfn main() {{}}\n"), &[(2, "only lifetime parameters can be used in this context")], "a type parameter in a binder");
    errors_at(&format!("{tr}impl Foo for () {{ type Bar<'a> = () where for<'b> &'b (): Sized; }}\nfn f<T>() where for<'a, 'b> &'a &'b T: Sized {{}}\nfn main() {{ f::<u8>(); }}\n"), &[], "lifetimes in binders");
    // (E0107: a std marker trait takes no arguments; lifetimes are reported first (typeck-builtin-bound-type-parameters,
    // maybe-bound-generics-deny); `Sized<>` and a name of the program's are fine)
    errors_at("fn foo1<T: Copy<U>, U>(x: T) {}\nfn main() {}\n", &[(1, "trait takes 0 generic arguments but 1 generic argument was supplied")], "Copy<U>");
    errors_at("fn main() {}\nstruct S<'a, T: Copy<'a, T>>(&'a T);\n", &[(2, "trait takes 0 lifetime arguments but 1 lifetime argument was supplied")], "Copy<'a, T>");
    errors_at("fn h<T>() where T: ?Sized + Unpin<u8, u16> {}\nfn main() {}\n", &[(1, "trait takes 0 generic arguments but 2 generic arguments were supplied")], "Unpin<u8, u16>");
    errors_at("mod m { pub trait Tr<T> {} impl Tr<u8> for u8 {} }\nuse m::Tr as Unpin;\nfn f<T: Unpin<u8> + Sized<>>(_: T) {}\nfn main() { f(0u8); }\n", &[], "a trait renamed Unpin");
    // (E0207: an impl's lifetime nothing constrains, named by the result of a method that implements one of the trait's
    // with a result `impl Trait`, or captured by an `async fn` there (unconstrained-lt); not by the result of a method
    // whose declaration has none, nor in a body)
    errors_at("trait Foo { fn test() -> impl Sized; }\nimpl<'a, T> Foo for T {\n    fn test() -> Option<&'a ()> { None }\n}\nfn main() {}\n", &[(2, "the lifetime parameter `'a` is not constrained by the impl trait, self type, or predicates")], "RPITIT");
    errors_at("trait Foo { async fn test(&self); }\nstruct S;\nimpl<'a> Foo for S { async fn test(&self) {} }\nfn main() {}\n", &[(3, "the lifetime parameter `'a` is not constrained")], "async fn");
    errors_at("trait Foo { fn test(&self) -> impl Sized; fn other(&self) -> u8; }\nimpl<'a, T> Foo for T {\n    fn test(&self) -> u8 { 0 }\n    fn other(&self) -> u8 { let _x: Option<&'a ()> = None; 0 }\n}\nfn main() {}\n", &[], "only in another method");
    // (E0261: a method call's lifetime arguments are the function's (method-call-lifetime-args-unresolved))
    errors_at("fn main() {\n    0.clone::<'a>();\n}\n", &[(2, "use of undeclared lifetime name `'a`")], "turbofish");
    errors_at("struct S<'a>(&'a u8);\nimpl<'a> S<'a> {\n    fn m<'b>(&self) {}\n    fn f() { let x = 0u8; S(&x).m::<'a>(); S(&x).m::<'static>(); }\n}\nfn k<'c>(s: &S<'c>) { s.m::<'c>(); }\nfn main() { S::f(); k(&S(&0)); }\n", &[], "declared lifetimes");
}

#[test]
fn part114_allowed_lifetime_lints_where_denied() {
    // (elided_lifetimes_in_paths, redundant_lifetimes and explicit_outlives_requirements are allowed by default, not
    // by `deny(warnings)`; denied for the crate, a group (`rust_2018_idioms`) or a module (lifetimes/elided-lint-in-mod.rs):
    // a path with hidden lifetimes at its name, a lifetime that bounds make equal to another or 'static
    // (regions/transitively-redundant-lifetimes.rs), and a bound its fields infer (rust-2018/edition-lint-infer-outlives.rs),
    // each as rustc 1.97)
    errors_at("struct Foo<'a>(&'a u8);\n#[deny(elided_lifetimes_in_paths)]\nmod w {\n    pub struct Bar<'a>(pub &'a u8);\n    pub fn f(_: Bar) {}\n}\nfn g(_: Foo) {}\nfn main() {}\n", &[(5, "hidden lifetime parameters in types are deprecated")], "a module's");
    errors_at("#![deny(elided_lifetimes_in_paths)]\nstruct Foo<'a>(&'a u8);\nfn g<T: Fn(Foo<'_>)>(_: T) {}\nfn h(_: &dyn Fn(Foo)) {}\nfn main() {}\n", &[(4, "hidden lifetime parameters in types are deprecated")], "in a bound's arguments");
    errors_at("#![deny(rust_2018_idioms)]\nstruct Foo<'a>(&'a u8);\nfn g(_: Foo<'_>, _: &dyn Fn(Foo<'_>)) {}\n#[allow(elided_lifetimes_in_paths)]\nmod w {\n    pub fn f(_: super::Foo) {}\n}\nfn main() {}\n", &[], "written or allowed");
    errors_at("#![deny(redundant_lifetimes)]\nfn a<'a, 'b>(_: &'a &'b &'a ()) {}\nfn main() {}\n", &[(2, "unnecessary lifetime parameter `'b`")], "equal by implied bounds");
    errors_at("#![deny(redundant_lifetimes)]\nfn s<'a>(_: &'a u8) where 'a: 'static {}\nfn main() {}\n", &[(2, "unnecessary lifetime parameter `'a`")], "equal to 'static");
    errors_at("#![deny(redundant_lifetimes)]\nfn a1<'a, 'b>(_: &'a &'b ()) {}\nfn a2<'a>(_: &'a u8) where 'static: 'a {}\nstruct P<'a, 'b>(&'a &'b ());\nimpl<'a, 'b> P<'a, 'b> { fn m(&self) {} }\ntrait Tr<'a> { fn t<'b>(&self, _: &'a &'b ()); }\nfn main() {}\n", &[], "one way");
    errors_at("#![deny(explicit_outlives_requirements)]\nstruct S<'a, T: 'a>(&'a T);\nfn main() {}\n", &[(2, "outlives requirements can be inferred")], "inline");
    errors_at("#![deny(rust_2018_idioms)]\nstruct S<'a, T>(&'a T) where T: 'a;\nfn main() {}\n", &[(2, "outlives requirements can be inferred")], "a where clause");
    errors_at("#![deny(explicit_outlives_requirements)]\nstruct C2<'a, T: 'static>(&'a T);\nstruct C3<'a, T: 'a>(std::marker::PhantomData<&'a ()>, T);\nstruct C4<'a, 'b: 'a>(&'a (), &'b ());\n#[allow(explicit_outlives_requirements)]\nstruct C5<'a, T: 'a>(&'a T);\nfn main() {}\n", &[], "not inferred");
    // (nor a type parameter's bound a field: `T: 'a` of `struct S<'a, T: 'a>` is no "structure field `T`")
    errors_at("#![deny(warnings)]\nstruct S<'a, T: 'a>(&'a T);\nfn a<'a, 'b>(_: &'a &'b &'a ()) {}\nfn g(s: S<u8>) -> u8 { *s.0 }\nfn main() { a(&&&()); g(S(&0)); }\n", &[], "warnings");
}

#[test]
fn part114_gat_required_bounds() {
    // (a generic associated type that the trait's methods use with lifetimes their signatures relate: rustc asks its
    // declaration for the bounds (`where Self: 'a` for `fn f(&self) -> Self::G<'_>`; an `async fn`'s future and another
    // associated type's bounds use it too), generic-associated-types/issue-70304.rs; `'_` or a `&` without a lifetime in
    // a generic associated type binding's arguments (E0637); and a struct whose field names it with a projection of a
    // parameter a lifetime bounds (implied-bounds/overflow.rs). Each as rustc 1.97)
    errors_at("trait A1 { type G<'a>; fn f(&self) -> Self::G<'_>; }\nfn main() {}\n", &[(1, "missing required bound on `G`")], "a receiver's lifetime");
    errors_at("trait E2 {\n    type G<'a>;\n    async fn foo(&self) -> Self::G<'_>;\n}\nfn main() {}\n", &[(2, "missing required bound on `G`")], "an async fn");
    errors_at("trait D5 {\n    type H<'a>: Into<Self::G<'a>>;\n    type G<'a> where Self: 'a;\n    fn g<'a>(&'a self) -> Self::H<'a>;\n}\nfn main() {}\n", &[(2, "missing required bound on `H`")], "through another associated type");
    errors_at("trait C2<'t> { type G<T>; fn m(&'t self) -> Self::G<u8>; }\nfn main() {}\n", &[(1, "missing required bounds on `G`")], "the trait's lifetime");
    errors_at("trait D9 {\n    type G<'a, T>;\n    fn f<'a, T>(&self, x: &'a [T]) -> Self::G<'a, T>;\n}\nfn main() {}\n", &[(2, "missing required bound on `G`")], "a parameter's type");
    errors_at("trait Doc { type C<'a>; }\nfn f1<T: Doc<C<'_> = u8>>() {}\nfn main() {}\n", &[(2, "`'_` cannot be used here (E0637)")], "an anonymous lifetime in a binding's arguments");
    errors_at("trait Doc { type D<'a, T>; }\nfn f1<T: Doc<D<'static, &u8> = u8>>() {}\nfn main() {}\n", &[(2, "`&` without an explicit lifetime name cannot be used here (E0637)")], "a reference without a lifetime there");
    errors_at("trait Tailed<'a>: 'a { type Tail: Tailed<'a>; }\nstruct List<'a, T: Tailed<'a>> {\n    next: Box<List<'a, T::Tail>>,\n    node: &'a T,\n}\nfn main() {}\n", &[(2, "overflow computing implied lifetime bounds for `List`")], "a recursive projection");
    errors_at(r#"trait A3 { type G<'a> where Self: 'a; fn f(&self) -> Self::G<'_>; }
trait A4 { type G<'a>; fn f<'a>(&self, x: &'a u8) -> Self::G<'a>; }
trait A8 { type G<'a>; fn a<'a>(&'a self) -> Self::G<'a>; fn b(&self, x: fn(Self::G<'_>)); }
trait A11 { type G<'a>; fn a<'a>(&'a self) -> Self::G<'a>; type H: Iterator<Item = Self::G<'static>>; }
trait C3 { type G<'a>; fn f<'a, 'b>(&'a self, x: Self::G<'b>) -> impl Into<Self::G<'a>>; }
trait C6: Clone + 'static { type G<'a>; fn f(&self) -> Self::G<'_>; }
trait D4 { type G<'a>; type H<'a>: Into<Self::G<'a>>; fn f<'a>(&'a self) -> Self::G<'a>; }
trait D13 { type G<'a> where Self: 'static; fn f<'a>(&'a self) -> Self::G<'a>; }
trait Doc { type C<'a>; type D<'a, T>; }
fn f3<T: Doc<D<'static, fn(&u8)> = u8>>() {}
fn f4<'x, T: Doc<C<'x> = &'x u8>>() {}
trait Tr { type X: Tr; }
struct S<'a, T: Tr> { x: &'a T, next: Option<Box<S<'a, T>>> }
struct P<'a, T: Tr> { x: for<'x> fn(&'x T), next: Option<Box<P<'a, T::X>>>, p: std::marker::PhantomData<&'a ()> }
fn main() {}
"#, &[], "no error");
}

#[test]
fn part114_lifetime_and_generic_argument_syntax() {
    // (rustc's parser rejects a lifetime named by a keyword wherever it reads one: in cfg'd-out code and in a macro's
    // `$i:item` it drops (parser/cfg-keyword-lifetime), not in a `tt` / `lifetime` fragment, a macro call's or an
    // attribute's tokens, nor `'r#ref` / `'static` / `'_` / a weak keyword's. Arguments after a constraint
    // (suggestions/suggest-move-types), a lifetime argument after a type one (parser/issues/issue-14303-fncall) and
    // lifetime arguments to a struct that has none (box/box-lifetime-argument-not-allowed). Each as rustc 1.97)
    errors_at("#[cfg(false)]\nfn hello() -> &'ref () {}\nfn main() {}\n", &[(2, "lifetimes cannot use keyword names")], "cfg'd out");
    errors_at("macro_rules! m { ($i:item) => {} }\nm! {\n    fn hello() -> &'self () {}\n}\nfn main() {}\n", &[(3, "lifetimes cannot use keyword names")], "an item fragment");
    errors_at("fn f<'ref>(x: &'ref u8) {}\nfn main() {}\n", &[(1, "lifetimes cannot use keyword names")], "a parameter");
    errors_at("macro_rules! m { ($e:expr) => {} }\nfn main() {\n    m!(loop { break 'ref; });\n}\n", &[(3, "labels cannot use keyword names")], "a label in an expr fragment");
    errors_at("#[cfg(false)] fn a() -> &'r#ref () {}\n#[cfg(false)] fn b() -> &'static () {}\n#[cfg(false)] fn c() -> &'_ () {}\n#[cfg(false)] fn d() -> &'union () {}\n#[cfg(false)] fn e() -> &'default () {}\n#[cfg(false)] fn f() { m!('ref); }\nmacro_rules! tt { ($($t:tt)*) => {} }\ntt!('ref);\nmacro_rules! lt { ($l:lifetime) => {} }\nlt!('ref);\nmacro_rules! it { ($i:item) => {} }\nit!(fn g() { m!('ref); });\nit!(#[foo('ref)] fn h() {});\nfn main() {}\n", &[], "no keyword lifetime read");
    errors_at("trait One<T> { type A; }\nstruct A<T, M: One<A = (), T>>(M, T);\nfn main() {}\n", &[(2, "generic arguments must come before the first constraint")], "an argument after a constraint");
    errors_at("struct S<'a, T> { a: &'a T }\nfn foo<'a>(start: &'a usize) {\n    let _x = vec![S { a: start }].into_iter().collect::<Vec<S<_, 'a>>>();\n}\nfn main() {}\n", &[(3, "placeholder provided when a lifetime was expected")], "a placeholder before the lifetime");
    errors_at("struct S<'a, T> { a: &'a T }\nfn main() {\n    let _x: Option<S<u8, 'static>> = None;\n}\n", &[(3, "type provided when a lifetime was expected")], "a type before the lifetime");
    errors_at("struct Foo<'a> {\n    x: Box<'a, isize>,\n    y: &'a (),\n}\nfn main() {}\n", &[(2, "struct takes 0 lifetime arguments but 1 lifetime argument was supplied")], "Box");
    errors_at("struct S<T>(T);\nstruct Foo<'a> {\n    x: S<'a, isize>,\n    y: &'a (),\n}\nfn main() {}\n", &[(3, "struct takes 0 lifetime arguments but 1 lifetime argument was supplied")], "a struct without lifetimes");
    errors_at("use std::borrow::Cow;\ntrait One<T> { type A; }\ntrait Two<'a, T> { type A; type B; }\nstruct S<'a, T> { a: &'a T }\nstruct W<T, M: One<T, A = ()>>(T, M);\nstruct X<'a, T, M: Two<'a, T, A = (), B = u8>>(&'a T, M);\nstruct Y<'a> { x: S<'a, u8>, y: Cow<'a, str>, z: Box<dyn Fn(&'a u8) + 'a>, w: Vec<Box<S<'a, u8>>> }\nfn f<I: Iterator<Item = u8>>(i: I) -> impl Iterator<Item = u8> { i }\nfn h<'a>(x: &'a u8) -> Vec<S<'a, u8>> {\n    let v: Vec<S<'_, _>> = vec![S { a: x }];\n    v.into_iter().collect::<Vec<S<'a, u8>>>()\n}\nfn main() {}\n", &[], "arguments in order");
}

#[test]
fn part115_async_fn_body_against_its_signature() {
    // (an `async fn`'s body, the closure its future runs, is checked as the fn's: what it returns against the output
    // as written, of the fn's lifetimes and elision (self/elision/*-async.rs, async-await/issues/issue-63388-1.rs,
    // async-await/issue-76547.rs), and its type parameters' placeholders as the fn's (`let _: &'static T;`,
    // async-await/spurious-static-bound-issue-115376.rs). Each as rustc 1.97)
    errors_at("struct S;\nimpl S {\n    async fn f(self: &S, f: &u32) -> &u32 {\n        f\n    }\n}\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "elided from the receiver");
    errors_at("async fn g<'a, 'b>(a: &'a u8, b: &'b u8) -> &'a u8 {\n    let _ = a;\n    b\n}\nfn main() {}\n", &[(3, "`'b` must outlive `'a`")], "named lifetimes");
    errors_at("use std::pin::Pin;\nstruct Foo;\nimpl Foo {\n    async fn a(self: Pin<&Foo>, f: &Foo) -> &Foo { f }\n}\nfn main() {}\n", &[(4, "lifetime may not live long enough")], "a pinned receiver");
    errors_at("trait Foo {}\nstruct X;\nimpl X {\n    async fn d<'a>(&'a self, foo: &dyn Foo) -> &dyn Foo {\n        foo\n    }\n}\nfn main() {}\n", &[(5, "lifetime may not live long enough")], "a trait object");
    errors_at("async fn test<T>(_: &u8) {\n    let _: &'static T;\n}\nfn main() {}\n", &[(2, "the parameter type `T` may not live long enough")], "a placeholder");
    errors_at(r#"use std::fmt::Debug;
struct S<'a> { d: &'a u32 }
impl<'a> S<'a> {
    async fn get(&self) -> &u32 { self.d }
    async fn data(&self) -> &'a u32 { self.d }
    async fn pick<'b>(&'b self, _f: &u32) -> &'b u32 { &self.d }
    async fn new(d: &'a u32) -> Self { S { d } }
}
async fn t1<T: 'static>(_: &u8) { let _: &'static T; }
async fn t2<'a, T: 'a>(x: &'a T) -> &'a T { x }
async fn t3<'a, 'b: 'a>(a: &'a u8, b: &'b u8) -> &'a u8 { if *a > 0 { a } else { b } }
async fn t4<T: Debug>(x: T) -> String { format!("{:?}", x) }
async fn t5(v: &mut Vec<u8>, x: &u8) -> usize { v.push(*x); v.len() }
async fn t6<'a>(v: &'a [u8], _w: &[u8]) -> Option<&'a u8> { v.first() }
async fn t7(x: &str, _y: &str) -> String { x.to_string() }
async fn t8<'a>(x: &'a str, y: &str) -> Vec<&'a str> { let _ = y; x.split(',').collect() }
async fn t9<T: Clone>(x: &T, _y: &u8) -> T { x.clone() }
async fn t10<'a, T>(x: &'a Vec<T>, _: &u8) -> impl Iterator<Item = &'a T> { x.iter() }
async fn t11(a: &u8, b: &u8) -> u8 { let r = async { *a + *b }.await; r }
async fn t12<'a>(m: &'a std::collections::HashMap<String, String>, k: &str) -> Option<&'a String> { m.get(k) }
fn main() {}
"#, &[], "no error");
}

#[test]
fn part115_early_bound_lifetimes_of_captured_results() {
    // (E0195: a method's own lifetime that no parameter names is early-bound when the result names it, or captures it:
    // a trait's or its impl's `async fn` future, `impl Future<Output = T>` or `impl Trait`
    // (async-await/in-trait/lifetime-mismatch.rs); one a parameter names, or none names, is late-bound. Each as rustc 1.97)
    let e = "lifetime parameters or bounds on method `foo` do not match the trait declaration";
    errors_at("trait T { async fn foo<'a>(&self); }\nimpl T for i32 { async fn foo(&self) {} }\nfn main() {}\n", &[(2, e)], "an async fn's own lifetime");
    errors_at("trait T { fn foo<'a>(&self) -> impl Sized; }\nimpl T for i32 { fn foo(&self) -> impl Sized {} }\nfn main() {}\n", &[(2, e)], "captured by impl Trait");
    errors_at("trait T { fn foo<'a>(&self) -> &'a u8; }\nimpl T for i32 { fn foo(&self) -> &'static u8 { &0 } }\nfn main() {}\n", &[(2, e)], "named by the result only");
    errors_at("trait T { async fn foo<'a>(&self, x: &'a u8); }\nimpl T for i32 { async fn foo<'a>(&self, x: &u8) {} }\nfn main() {}\n", &[(2, e)], "late-bound in the trait, early-bound in the impl");
    errors_at("trait T { fn foo<'a>(&self) -> impl std::future::Future<Output = ()>; }\nimpl T for i32 { async fn foo(&self) {} }\nfn main() {}\n", &[(2, e)], "impl Future in the trait");
    errors_at("struct W<X>(X);\ntrait T { async fn foo<'a>(&self); }\nimpl<X> T for W<X> { async fn foo(&self) {} }\nfn main() {}\n", &[(3, e)], "a generic impl");
    errors_at(r#"use std::future::Future;
trait T1 { async fn foo<'a>(&self); }
impl T1 for i32 { fn foo<'a>(&self) -> impl Future<Output = ()> { async {} } }
trait T2 { async fn foo<'a>(&self) -> &'a u8; }
impl T2 for i32 { async fn foo<'b>(&self) -> &'b u8 { &0 } }
trait T3 { async fn foo<'a, 'b>(&self, x: &'b u8); }
impl T3 for i32 { async fn foo<'c>(&self, x: &u8) {} }
trait T4 { async fn foo<'a>(&self) {} }
impl T4 for i32 {}
struct S;
impl S { async fn foo<'a>(&self) {} }
trait T5 { fn foo<'a>(&self) -> impl Sized; }
impl T5 for i32 { fn foo<'a>(&self) -> impl Sized {} }
trait T6 { async fn foo<'a>(&self) where 'a: 'a; }
impl T6 for i32 { async fn foo<'a>(&self) {} }
trait T7 { async fn foo<'a>(&self, x: &'a u8); }
impl T7 for i32 { async fn foo(&self, x: &u8) {} }
trait T8 { async fn foo<'a>(&self, x: Option<&'a u8>); }
impl T8 for i32 { async fn foo(&self, x: Option<&u8>) {} }
trait T9 { fn foo<'a>(); }
impl T9 for i32 { fn foo() {} }
trait T10 { async fn foo<'a>(&self, f: impl Fn(&'a u8)); }
impl T10 for i32 { async fn foo<'a>(&self, f: impl Fn(&'a u8)) {} }
trait Tr<'x> {}
trait T11 { async fn foo<'a>(&self, f: &dyn Tr<'a>); }
impl T11 for i32 { async fn foo(&self, f: &dyn Tr<'_>) {} }
trait T12 { fn foo<'a, 'b>(&self, x: &'a u8) -> impl Sized; }
impl T12 for i32 { fn foo<'b>(&self, x: &u8) -> impl Sized {} }
trait T13 { fn foo<'a>(&self) -> Option<impl Sized>; }
impl T13 for i32 { fn foo<'a>(&self) -> Option<impl Sized> { None::<u8> } }
fn main() {}
"#, &[], "no error");
}

#[test]
fn part115_trait_static_nested_opaque() {
    // (E0310: a trait's method whose result's opaque type (an `async fn`'s future, `impl Trait`) writes `&'static impl
    // Tr`: the nested `impl Tr` captures Self, which nothing makes 'static where the outer one's bounds are checked
    // (impl-trait/in-trait/async-and-ret-ref.rs); not where the trait, Tr, a where clause or a parameter `&'static Self`
    // gives it, nor `&'static impl Tr` that is the whole result, as its implied bounds give it. Each as rustc 1.97)
    let e = "the associated type `impl T` may not live long enough";
    errors_at("trait T {}\ntrait MyTrait {\n    async fn foo() -> &'static impl T;\n}\nfn main() {}\n", &[(3, e)], "an async fn");
    errors_at("trait T {}\ntrait MyTrait {\n    async fn foo(&self, x: u8) -> Option<&'static impl T>;\n}\nfn main() {}\n", &[(3, e)], "in an Option, with a receiver");
    errors_at("trait T {}\ntrait MyTrait {\n    fn foo() -> impl Iterator<Item = &'static impl T>;\n}\nfn main() {}\n", &[(3, e)], "in an impl Trait's bounds");
    errors_at("trait T {}\ntrait MyTrait: Sized + Send {\n    async fn foo() -> &'static (impl T + Send);\n}\nfn main() {}\n", &[(3, "the associated type `impl T + Send` may not live long enough")], "plain supertraits");
    errors_at(r#"use std::future::Future;
trait T {}
impl T for u8 {}
trait Sup: 'static {}
trait Static: 'static {}
trait A { fn foo() -> &'static impl T; }
trait B { async fn foo() -> &'static (impl T + 'static); }
trait C: 'static { async fn foo() -> &'static impl T; }
trait D { async fn foo() -> &'static impl Static; }
trait E { async fn foo() -> &'static impl std::any::Any; }
trait F { async fn foo(x: &'static Self) -> &'static impl T; }
trait G { async fn foo() -> &'static impl T where Self: 'static; }
trait H: Sup { async fn foo() -> &'static impl T; }
trait I { fn foo() -> Box<dyn Iterator<Item = &'static impl T>>; }
trait J { fn foo() -> impl Future<Output = &'static u8>; }
struct S;
impl S { async fn foo() -> &'static impl T { &0u8 } }
async fn foo() -> &'static impl T { &0u8 }
fn main() {}
"#, &[], "no error");
}

#[test]
fn part115_opaque_future_result_captures() {
    // (E0700: before edition 2024, a result `impl Future<Output = T>` whose bounds name no lifetime (its nested `impl`s'
    // neither) captures none, so its hidden type may hold no parameter's borrow: an async block that captures one
    // (impl-trait/nested-return-type4.rs), a future of an `async fn` called with one. Not where the bounds name the
    // lifetime, nor a trait's method's (which captures every lifetime), nor what holds no borrow. Each as rustc 1.97)
    let e = "hidden type for `impl Trait` captures lifetime that does not appear in bounds";
    errors_at("fn test<'s: 's>(s: &'s str) -> impl std::future::Future<Output = impl Sized> {\n    async move { let _s = s; }\n}\nfn main() {}\n", &[(2, e)], "a nested impl in the output");
    errors_at("use std::future::Future;\nfn a(s: &str) -> impl Future<Output = ()> {\n    let f = async move { let _s = s; };\n    f\n}\nfn main() {}\n", &[(4, e)], "through a local");
    errors_at("use std::future::Future;\nasync fn g(_x: &str) {}\nfn b(s: &str) -> impl Future<Output = ()> { g(s) }\nfn main() {}\n", &[(3, e)], "an async fn's future");
    errors_at("use std::future::Future;\nstruct S(u8);\nimpl S {\n    fn c(&self) -> impl Future<Output = u8> + Send { async move { self.0 } }\n}\nfn main() {}\n", &[(4, e)], "a method's receiver");
    let edition = "use std::future::Future;\nfn a(s: &str) -> impl Future<Output = ()> {\n    async move { let _s = s; }\n}\nfn main() {}\n";
    let d = check_ed(edition, 2018);
    assert!(d.len() == 1 && d[0].0 == 3 && d[0].1.contains(e), "edition 2018\n{d:?}");
    let d = check_ed(edition, 2024);
    assert!(d.is_empty(), "edition 2024\n{d:?}");
    errors_at(r#"use std::future::Future;
struct S(u8);
trait Tr { fn f(&self) -> impl Future<Output = ()>; }
impl Tr for S { fn f(&self) -> impl Future<Output = ()> { async move { let _ = self.0; } } }
fn a<'s>(s: &'s str) -> impl Future<Output = ()> + 's { async move { let _s = s; } }
fn b(s: &str) -> impl Future<Output = ()> + '_ { async move { let _s = s; } }
fn c(s: &str) -> impl Future<Output = usize> { let n = s.len(); async move { n } }
fn d(s: &'static str) -> impl Future<Output = ()> { async move { let _s = s; } }
fn e(s: String) -> impl Future<Output = usize> { async move { s.len() } }
fn f(s: &str) -> impl Future<Output = impl Sized> { let n = s.to_string(); async move { n } }
fn g<'a>(s: &'a str) -> impl Future<Output = &'a str> { async move { s } }
fn h<'a: 'static>(s: &'a str) -> impl Future<Output = ()> { async move { let _s = s; } }
fn i(s: &str) -> impl Future<Output = ()> { let _ = s; async {} }
fn main() {}
"#, &[], "no error");
    // (a parameter's trait object that writes no lifetime is 'static outside a reference: what holds it holds no
    // borrow. One that writes a lifetime, or a struct's elided one, does)
    errors_at("use std::future::Future;\nuse std::pin::Pin;\nfn f<'a>(fut: Pin<Box<dyn Future<Output = ()> + 'a>>) -> impl Future<Output = ()> { fut }\nfn main() {}\n", &[(3, e)], "an object's lifetime");
    errors_at("fn f<'a>(b: Box<dyn std::fmt::Debug + 'a>) -> impl std::fmt::Debug { b }\nfn main() {}\n", &[(1, e)], "an object's lifetime in `impl Debug`");
    errors_at("use std::future::Future;\nstruct S<'a>(&'a u8);\nfn f(b: Box<S>) -> impl Future<Output = u8> { async move { *b.0 } }\nfn main() {}\n", &[(3, e)], "a struct's elided lifetime");
    errors_at(r#"use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
fn a(fut: Pin<Box<dyn Future<Output = ()>>>) -> impl Future<Output = ()> { fut }
fn b(f: Box<dyn Fn() -> u8>) -> impl Future<Output = u8> { async move { f() } }
fn c(f: Box<dyn Debug>) -> impl Debug { f }
fn d<'a>(_x: &'a u8, f: Box<dyn Debug>) -> impl Debug { f }
fn e<'a>(_x: &'a u8, fut: Pin<Box<dyn Future<Output = ()>>>) -> impl Future<Output = ()> { fut }
fn g(v: Vec<Box<dyn Fn() -> u8>>) -> impl Future<Output = usize> { async move { v.len() } }
fn h(f: Box<dyn Fn(&u8) -> u8>) -> impl Future<Output = u8> { async move { f(&1) } }
fn i(f: fn(&u8) -> u8) -> impl Future<Output = u8> { async move { f(&1) } }
fn j(t: (u8, Box<dyn Send>)) -> impl Future<Output = u8> { async move { t.0 } }
fn k(_x: &u8, b: Box<dyn Send>) -> impl Future<Output = ()> { async move { let _b = b; } }
fn l(b: Box<dyn Debug + 'static>) -> impl Debug { b }
fn main() {}
"#, &[], "trait objects 'static by default");
}

#[test]
fn part115_dropping_an_async_block_uses_what_it_holds() {
    // (an `async` block that holds a value whose type implements `Drop` (moved in, or by an `async move` block, also in
    // a `Box`) uses it where the block is dropped at the end of its scope: moving what that value borrows before is
    // E0505 (async-await/drop-live-upvar). Not what it holds by reference, nor a value without drop glue, nor once the
    // block is dropped, given away, awaited, never bound (`let _ =`) or out of scope. Each as rustc 1.97)
    let nd = "struct NeedsDrop<'a>(&'a Vec<i32>);\nimpl Drop for NeedsDrop<'_> { fn drop(&mut self) {} }\n";
    errors_at(&format!("{nd}{}", r#"fn moved_in() {
    let v = vec![1, 2, 3];
    let x = NeedsDrop(&v);
    let _c = async { drop(x); };
    drop(v);
}
fn async_move() {
    let v = vec![1, 2, 3];
    let x = NeedsDrop(&v);
    let _c = async move { let _ = &x; };
    drop(v);
}
fn boxed() {
    let v = vec![1, 2, 3];
    let x = Box::new(NeedsDrop(&v));
    let _c = async { drop(x); };
    drop(v);
}
fn main() {}
"#), &[(7, "cannot move out of `v` because it is borrowed"), (13, "cannot move out of `v` because it is borrowed"), (19, "cannot move out of `v` because it is borrowed")], "a block's drop");
    errors_at(&format!("{nd}{}", r#"struct NoDrop<'a>(&'a Vec<i32>);
fn consume<T>(_t: T) {}
fn by_ref() {
    let v = vec![1, 2, 3];
    let _c = async { let _ = &v; };
    drop(v);
}
fn no_drop() {
    let v = vec![1, 2, 3];
    let x = NoDrop(&v);
    let _c = async { drop(x); };
    drop(v);
}
fn dropped_first() {
    let v = vec![1, 2, 3];
    let x = NeedsDrop(&v);
    let c = async { drop(x); };
    drop(c);
    drop(v);
}
fn consumed() {
    let v = vec![1, 2, 3];
    let x = NeedsDrop(&v);
    let c = async { drop(x); };
    consume(c);
    drop(v);
}
fn underscore() {
    let v = vec![1, 2, 3];
    let x = NeedsDrop(&v);
    let _ = async { drop(x); };
    drop(v);
}
fn in_block() {
    let v = vec![1, 2, 3];
    {
        let x = NeedsDrop(&v);
        let _c = async { drop(x); };
    }
    drop(v);
}
async fn awaited() {
    let v = vec![1, 2, 3];
    let x = NeedsDrop(&v);
    let c = async { drop(x); };
    c.await;
    drop(v);
}
fn main() {}
"#), &[], "no error");
}

#[test]
fn part115_async_block_given_for_a_static_bound() {
    // (an `async` block given for a type parameter bounded by 'static borrows what it uses by reference: a local the
    // fn owns is E0373 at the block (async-await/issues/issue-78938-async-block): `&room_ref`, a `Copy` value, a
    // method's `&self`. Not an `async move` block's, a bound without 'static, what a `&'static str` local points to,
    // a static, nor a value the block uses by value (`for x in v`, `s + ".."`, a call's argument, `if let`, a field
    // of a struct literal, `into_iter()`), also after a borrow of it. An `async move` block's reference to a local, to
    // a parameter's or to `self`'s place: the region check (`'_` must outlive `'static`, E0597). Each as rustc 1.97)
    let sp = "use std::future::Future;\nfn spawn<F: Future + Send + 'static>(_f: F) {}\n";
    errors_at(&format!("{sp}{}", r#"use std::sync::Arc;
fn game_loop(_v: Arc<Vec<usize>>) {}
struct S { v: Vec<u8> }
impl S { fn len(&self) -> usize { self.v.len() } }
fn explicit_borrow() {
    let room_ref = Arc::new(Vec::new());
    spawn(async {
        game_loop(Arc::clone(&room_ref))
    });
}
fn copy_value() {
    let n = 5;
    spawn(async { n + 1 });
}
fn method_receiver() {
    let s = S { v: vec![] };
    spawn(async { s.len(); });
}
fn main() {}
"#), &[(9, "async block may outlive the current function, but it borrows `room_ref`"), (15, "async block may outlive the current function, but it borrows `n`"), (19, "async block may outlive the current function, but it borrows `s`")], "a borrow of a local");
    errors_at(&format!("{sp}{}", r#"fn need<F: Future>(_f: F) {}
struct S { v: Vec<u8> }
static G: i32 = 5;
fn async_move() {
    let n = 5;
    spawn(async move { n + 1 });
}
fn not_static() {
    let n = 5;
    need(async { n + 1 });
}
fn static_str() {
    let s: &'static str = "a";
    spawn(async { s.len(); });
}
fn global() {
    spawn(async { G + 1 });
}
fn by_value() {
    let v = vec![1u8];
    spawn(async { for _x in v {} });
    let s = String::new();
    spawn(async { let _t = s + "a"; });
    let r = 0..3;
    spawn(async { for _i in r {} });
    let w = vec![1u8];
    spawn(async { let _ = &w; drop(w); });
    let o = Some(String::new());
    spawn(async { if let Some(s) = o { drop(s); } });
    let x = vec![1u8];
    spawn(async { let _s = S { v: x }; });
    let y = vec![1u8];
    spawn(async { let _ = &y; let _b = Some(y); });
    let z = vec![1u8];
    spawn(async { z.into_iter().count(); });
}
fn main() {}
"#), &[], "no error");
    errors_at(r#"fn require_static<T: 'static>(val: T) -> T { val }
struct Problem;
impl Problem {
    pub fn start(&self) {
        require_static(async move { &self; });
    }
    pub fn ok_static(&'static self) {
        require_static(async move { &self; });
    }
}
pub fn local() {
    let x = 5;
    let r = &x;
    require_static(async move { r; });
}
pub fn ok_owned() {
    let s = String::new();
    let t: &'static str = "a";
    require_static(async move { drop(s); t.len(); });
}
pub fn param<'a>(p: &'a u8) {
    require_static(async move { p; });
}
pub fn ok_generic<T: 'static>(t: T) {
    require_static(async move { t; });
}
fn main() {}
"#, &[(5, "lifetime may not live long enough"), (13, "`x` does not live long enough"), (22, "lifetime may not live long enough")], "an async move block's references");
}

#[test]
fn part115_awaited_future_holds_what_its_arguments_borrow() {
    // (awaiting the program's `async fn`'s future gives a value that borrows what the arguments its result's lifetimes
    // name borrow: an elided result's (`-> &i32` of one reference, `Self` of `Foo<'a>`), a named one's: a block's
    // local so borrowed dies before the value (E0597, async-await/feature-self-return-type). Not an argument whose
    // lifetime the result does not name, a result without references nor a `&'static` one. Each as rustc 1.97)
    errors_at(r#"pub struct Foo<'a> { pub bar: &'a i32 }
impl<'a> Foo<'a> {
    pub async fn new(_bar: &'a i32) -> Self { Foo { bar: &22 } }
    pub async fn new2(_bar: &'a i32) -> Foo<'a> { Foo { bar: &22 } }
    pub async fn get(&self) -> &i32 { self.bar }
    pub async fn get2(&self, _x: &i32) -> &'a i32 { self.bar }
}
async fn first<'a, 'b>(x: &'a i32, _y: &'b i32) -> &'a i32 { x }
async fn one(x: &i32) -> &i32 { x }
async fn two(_x: &i32, _y: &i32) -> usize { 0 }
async fn stat(_x: &i32) -> &'static i32 { &1 }
pub async fn err_self() {
    let x = {
        let bar = 22;
        Foo::new(&bar).await
    };
    drop(x);
}
pub async fn err_named() {
    let x = {
        let bar = 22;
        Foo::new2(&bar).await
    };
    drop(x);
}
pub async fn err_one() {
    let x = {
        let bar = 22;
        one(&bar).await
    };
    drop(x);
}
pub async fn ok_first() {
    let v = 1;
    let x = {
        let bar = 22;
        first(&v, &bar).await
    };
    drop(x);
}
pub async fn ok_two() {
    let x = {
        let bar = 22;
        two(&bar, &bar).await
    };
    drop(x);
}
pub async fn ok_stat() {
    let x = {
        let bar = 22;
        stat(&bar).await
    };
    drop(x);
}
pub async fn err_first() {
    let v = 1;
    let x = {
        let bar = 22;
        first(&bar, &v).await
    };
    drop(x);
}
fn main() {}
"#, &[(15, "`bar` does not live long enough"), (22, "`bar` does not live long enough"), (29, "`bar` does not live long enough"), (59, "`bar` does not live long enough")], "an awaited future's borrows");
}

#[test]
fn part115_closure_result_is_an_async_fns_future_of_its_parameter() {
    // (a closure given for `F: Fn(&u8) -> T` whose result is the program's `async fn`'s future of the closure's
    // parameter: the future holds the parameter's region, which `T` cannot name ("lifetime may not live long enough",
    // async-await/issue-74497-lifetime-in-opaque). Not a future of a copy of what it points to, a bound whose
    // parameter's lifetime is named (`Fn(&'a u8)`), of another reference, nor an `impl Future` fn's (whose captures
    // are the signature's). Each as rustc 1.97)
    errors_at(r#"use std::future::Future;
pub async fn foo<F, T>(_: F) where F: Fn(&u8) -> T, T: Future<Output = ()> {}
pub async fn foo_a<'a, F, T>(_: F) where F: Fn(&'a u8) -> T, T: Future<Output = ()> {}
pub fn foo_s<F, T>(_: F) where F: Fn(&u8) -> T {}
pub async fn bar(_: &u8) {}
pub async fn baz(_: u8) {}
pub async fn qux(_: &'static u8) {}
pub fn rpit(_: &u8) -> impl Future<Output = ()> { async {} }
pub fn e1() { let _ = foo(|x| bar(x)); }
pub fn ok1() { let _ = foo(|x| baz(*x)); }
pub fn ok2() { let _ = foo_a(|x| bar(x)); }
pub fn ok3() { let _ = foo(|_x| bar(&1)); }
pub fn ok4() { let _ = foo(|x| rpit(x)); }
pub fn e2() { foo_s(|x| bar(x)); }
pub fn e3() { let _ = foo(|x| { bar(x) }); }
pub fn ok5() { let y = 5u8; foo_s(|_x| { let _ = &y; }); }
fn main() {}
"#, &[(9, "lifetime may not live long enough"), (14, "lifetime may not live long enough"), (15, "lifetime may not live long enough")], "a closure's future");
}

#[test]
fn part115_static_async_block_in_an_async_fn() {
    // (an `async fn` whose signature has one region and writes no lifetime is checked too: its body's closure, where an
    // `async move` block given for a 'static bound holds the reference it captures (async-await/issues/issue-72312.rs).
    // Not what it copies out or clones, nor a 'static reference. Each as rustc 1.97)
    errors_at(r#"fn require_static<T: 'static>(val: T) -> T { val }
async fn g(x: &u8) { require_static(async move { let _y = x; }); }
fn main() {}
"#, &[(2, "lifetime may not live long enough")], "a parameter's reference");
    errors_at(r#"fn require_static<T: 'static>(val: T) -> T { val }
struct P;
impl P { async fn s(&self) { let r = self; require_static(async move { let _y = r; }); } }
fn main() {}
"#, &[(3, "lifetime may not live long enough")], "self's, through a local");
    errors_at(r#"fn require_static<T: 'static>(val: T) -> T { val }
struct P { v: Vec<u8> }
impl P {
    pub async fn a(&self) -> usize { let n = self.v.len(); require_static(async move { n }); n }
    pub async fn b(&self) { let v = self.v.clone(); require_static(async move { let _ = v.len(); }); }
    pub async fn c(&self, s: &str) -> String { format!("{}{}", s, self.v.len()) }
    pub async fn d(&mut self, x: u8) { self.v.push(x); }
    pub async fn e(&self) -> &[u8] { &self.v }
    pub async fn f(&self, w: &mut Vec<u8>) { w.extend(self.v.iter().copied()); }
}
async fn g(x: &u8) -> u8 { let y = *x; require_static(async move { y }).await }
async fn h(x: &str) -> Option<&str> { x.split(',').next() }
async fn i(v: &Vec<String>) -> Vec<&str> { v.iter().map(|s| s.as_str()).collect() }
async fn j(x: &u8) { let b: Box<dyn Fn() -> u8> = Box::new(move || 1); let _ = b(); let _ = x; }
async fn k(x: &'static str) { require_static(async move { x.len() }); }
fn main() {}
"#, &[], "no error");
}

#[test]
fn nested_iterator_fields_imply_declared_outlives_bounds() {
    let source = r#"
struct Entries<'a, T>(std::slice::Iter<'a, T>);
struct Keys<'a, T>(Entries<'a, T>);
struct Iter<'a, T>(Keys<'a, T>);

impl<'a, T> Clone for Entries<'a, T> {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}
impl<'a, T> Clone for Keys<'a, T> {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}
impl<'a, T> Clone for Iter<'a, T> {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}

fn main() {}
"#;
    let errors = check(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn part116_calls_of_impl_trait_results_that_capture_no_lifetime() {
    // (a call of a fn whose `impl Trait` result captures no lifetime holds no region of its arguments, whatever its
    // hidden type: before edition 2024 a result whose bounds name none, in every edition one written `+ 'static`.
    // regex-syntax 0.8's hir/translate.rs returns `ascii_class(kind).map(..)` from such a fn, and ascii_class's hidden
    // type `Copied<slice::Iter<'static, _>>` has the region of the prelude's slice iterator, which elision gave the
    // argument's. In edition 2024 a result that names none captures the argument's lifetime, and returning it where
    // 'static is required is an error. Each as rustc 1.97)
    let e = "lifetime may not live long enough";
    let class = "fn class(k: &u8) -> impl Iterator<Item = (u8, u8)> {\n    let s: &'static [(u8, u8)] = if *k == 0 { &[(1, 2)] } else { &[(3, 4)] };\n    s.iter().copied()\n}\n";
    let cases: &[(&str, &str, Option<usize>)] = &[
        ("regex-syntax's", "fn chars(k: &u8) -> impl Iterator<Item = (char, char)> {\n    class(k).map(|(s, e)| (char::from(s), char::from(e)))\n}\nfn main() { for (a, b) in chars(&0) { println!(\"{a}{b}\"); } }\n", None),
        ("returned as it is", "fn again(k: &u8) -> impl Iterator<Item = (u8, u8)> { class(k) }\nfn main() { for (a, b) in again(&0) { println!(\"{a}{b}\"); } }\n", None),
        ("where 'static is written", "fn st(k: &u8) -> impl Iterator<Item = (u8, u8)> + 'static { class(k) }\nfn main() { for (a, b) in st(&0) { println!(\"{a}{b}\"); } }\n", Some(5)),
        ("a method's receiver", "struct S(u8);\nimpl S {\n    fn it(&self) -> impl Iterator<Item = u8> {\n        let s: &'static [u8] = if self.0 == 0 { &[1] } else { &[2] };\n        s.iter().copied()\n    }\n}\nfn st(s: &S) -> impl Iterator<Item = u8> + 'static { s.it() }\nfn main() { for x in st(&S(0)) { println!(\"{x}\"); } }\n", Some(12)),
    ];
    for &(what, rest, err_2024) in cases {
        let src = format!("{class}{rest}");
        let d = check_ed(&src, 2021);
        assert!(d.is_empty(), "{what}, edition 2021\n{d:?}");
        let d = check_ed(&src, 2024);
        match err_2024 {
            None => assert!(d.is_empty(), "{what}, edition 2024\n{d:?}"),
            Some(line) => assert!(d.len() == 1 && d[0].0 == line && d[0].1.contains(e), "{what}, edition 2024\n{d:?}"),
        }
    }
    // (a method whose result maps a call of class: no error in edition 2021. In edition 2024 rustc rejects `st`, as
    // the method's result captures the receiver's lifetime through class's; zustc does not see it there yet, on main
    // as here)
    let src = format!("{class}struct S(u8);\nimpl S {{\n    fn it(&self) -> impl Iterator<Item = u8> {{ class(&self.0).map(|p| p.0) }}\n}}\nfn st(s: &S) -> impl Iterator<Item = u8> + 'static {{ s.it() }}\nfn main() {{ for x in st(&S(0)) {{ println!(\"{{x}}\"); }} }}\n");
    let d = check_ed(&src, 2021);
    assert!(d.is_empty(), "a method mapping class, edition 2021\n{d:?}");
    // (the regions of a fn pointer's signature in such a result are what its caller gives it, not 'static: `make(x)(x)`
    // calls it with any reference (review of #1389))
    for src in [
        "fn eat(_: &u8) {}\nfn make(_: &u8) -> impl Fn(&u8) + 'static { eat as fn(&u8) }\npub fn run<'a>(x: &'a u8) { make(x)(x); }\nfn main() { run(&1); }\n",
        "fn eat(_: &u8) {}\nfn make(_: &u8) -> impl Iterator<Item = fn(&u8)> + 'static { let v: Vec<fn(&u8)> = vec![eat]; v.into_iter() }\npub fn run<'a>(x: &'a u8) { for f in make(x) { f(x); } }\nfn main() { run(&1); }\n",
    ] {
        for ed in [2021, 2024] {
            let d = check_ed(src, ed);
            assert!(d.is_empty(), "fn pointer, edition {ed}\n{src}\n{d:?}");
        }
    }
    // (a result written `+ 'static`: its call holds no region of the argument in edition 2024 too)
    let src = "fn class(k: &u8) -> impl Iterator<Item = u8> + 'static {\n    let s: &'static [u8] = if *k == 0 { &[1] } else { &[2] };\n    s.iter().copied()\n}\nfn st(k: &u8) -> impl Iterator<Item = u8> + 'static { class(k).map(|x| x + 1) }\nfn main() { for x in st(&0) { println!(\"{x}\"); } }\n";
    for ed in [2021, 2024] {
        let d = check_ed(src, ed);
        assert!(d.is_empty(), "+ 'static, edition {ed}\n{d:?}");
    }
}

#[test]
fn part117_precise_capturing_lists_and_impl_trait_capture_lints() {
    // (each case as rustc 1.97, in editions 2021 and 2024 unless said)
    let err = |src: &str, ed: u16, line: usize, msg: &str| {
        let d = check_ed(src, ed);
        assert!(d.len() == 1 && d[0].0 == line && d[0].1.contains(msg), "edition {ed}\n{src}\n{d:?}");
    };
    let ok = |src: &str, ed: u16| {
        let d = check_ed(src, ed);
        assert!(d.is_empty(), "edition {ed}\n{src}\n{d:?}");
    };
    // (a lifetime the other bounds name is captured whatever `use<..>` says, so the list must name it: through `Self`
    // of an impl, a trait's own lifetime parameters for its method, the elided lifetime a `'_` or a `&` gives)
    let not_listed = "captures lifetime parameter, but it is not mentioned in `use<...>` precise captures list";
    for (src, line) in [
        ("trait Tr { type Assoc; }\nstruct W<'a>(&'a ());\nimpl Tr for W<'_> { type Assoc = (); }\nimpl<'a> W<'a> {\n    fn good1() -> impl Into<<W<'a> as Tr>::Assoc> + use<'a> {}\n    fn bad1() -> impl Into<<Self as Tr>::Assoc> + use<> {}\n}\nfn main() {}\n", 6),
        ("trait Foo<'a> {\n    fn hello() -> impl PartialEq + use<Self>;\n}\nfn main() {}\n", 2),
        ("fn f(x: &u8) -> impl Sized + '_ + use<> { let _ = x; }\nfn main() {}\n", 1),
        ("struct S;\nimpl S { fn g(&self) -> impl Sized + '_ + use<> {} }\nfn main() {}\n", 2),
        ("fn f(x: &u8) -> impl Iterator<Item = &u8> + use<> { std::iter::once(x) }\nfn main() {}\n", 1),
    ] {
        for ed in [2021, 2024] {
            err(src, ed, line, not_listed);
        }
    }
    for src in [
        "struct S;\nimpl S { fn g<'a>(&'a self) -> impl Sized + '_ + use<'a> {} }\nfn h<'a>(x: &'a u8) -> impl Sized + '_ + use<'a> { let _ = x; }\nfn k(x: &u8) -> impl Sized + '_ + use<'_> { let _ = x; }\nfn main() {}\n",
        "fn f(_x: &u8) -> impl Fn(&u8) + use<> { |_| () }\nfn g(_x: &u8) -> impl for<'b> Fn(&'b u8) -> &'b u8 + use<> { |y| y }\nfn main() {}\n",
        "struct W<'a>(&'a ());\nimpl<'a> W<'a> { fn g(&self) -> impl Sized + use<'_> {} }\nfn main() {}\n",
    ] {
        for ed in [2021, 2024] {
            ok(src, ed);
        }
    }
    // (an impl's `impl Trait` may not capture more of the method's lifetimes than its trait's: neither by its list,
    // nor without one against a trait's `use<Self>`)
    let more = "return type captures more lifetimes than trait definition";
    for (src, line) in [
        ("trait Foo {\n    fn bar<'tr: 'tr>(&'tr mut self) -> impl Sized + use<Self>;\n}\nimpl Foo for () {\n    fn bar<'im: 'im>(&'im mut self) -> impl Sized + use<'im> {}\n}\nfn main() {}\n", 5),
        ("trait T { fn f(&self) -> impl Sized + use<Self>; }\nimpl T for () { fn f(&self) -> impl Sized {} }\nfn main() {}\n", 2),
    ] {
        for ed in [2021, 2024] {
            err(src, ed, line, more);
        }
    }
    let src = "trait Tr<'a> { fn h() -> impl Sized + use<'a, Self>; fn k(&self) -> impl Sized + use<'a, '_, Self>; }\nimpl<'a> Tr<'a> for () { fn h() -> impl Sized + use<'a> {} fn k(&self) -> impl Sized + use<'a, '_> {} }\ntrait U { fn m<'x>(&self, y: &'x u8) -> impl Sized + use<'x, Self>; }\nimpl U for () { fn m<'x>(&self, y: &'x u8) -> impl Sized + use<'x> { let _ = y; } }\ntrait V { fn m(&self, y: &u8) -> impl Sized; }\nimpl V for () { fn m(&self, y: &u8) -> impl Sized + use<'_> { let _ = y; } }\nfn main() {}\n";
    for ed in [2021, 2024] {
        ok(src, ed);
    }
    // (impl_trait_overcaptures, before edition 2024: an `impl Trait` without `use<..>` that edition 2024 would make
    // capture a lifetime in scope it does not capture now; not where the one it does capture is shorter and the
    // lifetime is only in the parameters' types)
    let over = "will capture more lifetimes than possibly intended in edition 2024";
    let lint = "#![deny(impl_trait_overcaptures)]\n";
    for (body, line) in [
        ("fn named<'a>(x: &'a i32) -> impl Sized { *x }\n", 2),
        ("fn implicit(x: &i32) -> impl Sized { *x }\n", 2),
        ("struct W;\nimpl W {\n    fn hello(&self, x: &i32) -> impl Sized + '_ { let _ = x; self }\n}\n", 4),
        ("trait Higher<'a> { type Output; }\nimpl Higher<'_> for () { type Output = (); }\nfn hrtb() -> impl for<'a> Higher<'a, Output = impl Sized> {}\n", 4),
        ("fn apit(_: &impl Sized) -> impl Sized {}\n", 2),
        ("pub fn parens(x: &i32) -> &impl Clone { x }\n", 2),
        ("fn f<'a, 'b>(x: &'a u8, y: &'b mut &'b u8) -> impl Sized + 'a { let _ = (x, y); }\n", 2),
        ("fn f<'a>(x: &'a u8) -> (impl Sized, &'a u8) { ((), x) }\n", 2),
        ("struct S<'a>(&'a u8);\nimpl<'a> S<'a> { fn f() -> impl Sized {} }\n", 3),
        ("fn f<'a, 'b>(x: &'a &'b u8) -> impl Sized + 'b { let _ = x; }\n", 2),
    ] {
        let src = format!("{lint}{body}fn main() {{}}\n");
        err(&src, 2018, line, over);
        ok(&src, 2024);
    }
    for body in [
        "struct Ctxt<'tcx>(&'tcx ());\nimpl<'tcx> Ctxt<'tcx> { fn compute(&self) -> impl Sized + '_ {} }\n",
        "fn f<'a, 'b: 'a>(x: &'a u8, y: &'b u8) -> impl Sized + 'a { let _ = (x, y); }\n",
        "fn f<'a, 'b>(x: &'a &'b u8) -> impl Sized + 'a { let _ = x; }\n",
        "fn f<T>(x: T) -> impl Sized { x }\nfn g(x: &'static u8) -> impl Sized { *x }\n",
        "fn f<'a>(x: &'a u8) -> impl Sized + use<'a> { let _ = x; }\n",
        "trait T { fn f(&self) -> impl Sized; }\nimpl T for () { fn f(&self) -> impl Sized {} }\n",
    ] {
        ok(&format!("{lint}{body}fn main() {{}}\n"), 2018);
    }
    // (impl_trait_redundant_captures: in edition 2024, or of a trait's method, a `use<..>` listing every parameter in
    // scope)
    let redundant = "all possible in-scope parameters are already captured";
    let lint = "#![deny(impl_trait_redundant_captures)]\n";
    for (body, line) in [
        ("fn hello<'a>() -> impl Sized + use<'a> {}\n", 2),
        ("struct Inherent;\nimpl Inherent {\n    fn inherent(&self) -> impl Sized + use<'_> {}\n}\n", 4),
        ("trait Test<'a> {\n    fn in_trait() -> impl Sized + use<'a, Self>;\n}\n", 3),
        ("fn start_position() -> impl use<> + Sized {}\n", 2),
    ] {
        err(&format!("{lint}{body}fn main() {{}}\n"), 2024, line, redundant);
    }
    for body in [
        "fn f<'a>(x: &'a u8) -> impl Sized + use<> { let _ = x; }\n",
        "struct S;\nimpl S { fn f(&self, x: &u8) -> impl Sized + use<'_> { let _ = x; } }\n",
    ] {
        ok(&format!("{lint}{body}fn main() {{}}\n"), 2024);
    }
    // (an `impl Trait` argument's type is in scope, and no list can name it)
    for ed in [2021, 2024] {
        err("fn f(_: impl Sized) -> impl Sized + use<> {}\nfn g(_: &impl Sized) -> impl Sized + use<> {}\nfn main() {}\n", ed, 1, "`impl Trait` must mention all type parameters in scope");
    }
    ok(&format!("{lint}fn hello<'a>() -> impl Sized + use<'a> {{}}\nfn main() {{}}\n"), 2021);
}

#[test]
fn part117_calls_of_impl_trait_results_that_name_an_elided_lifetime() {
    // (before edition 2024 an `impl Trait` result captures the lifetime the elision gives where its bounds write `'_`
    // or an elided `&`; and in any edition, borrow checking keeps live only the region of an outlives bound that is
    // the only lifetime the bounds name (rustc's FreeRegionsVisitor), whatever else the result captures. Each as rustc
    // 1.97)
    let class = "fn class(k: &u8) -> impl Iterator<Item = u8> + '_ {\n    let s: &'static [u8] = if *k == 0 { &[1] } else { &[2] };\n    s.iter().copied()\n}\n";
    let meth = "struct S(Vec<u8>);\nimpl S { fn it(&self, k: &u8) -> impl Iterator<Item = u8> + '_ { let _ = k; self.0.iter().copied() } }\n";
    let cases: &[(String, Option<(usize, &str)>)] = &[
        (format!("{class}fn main() {{ let it = {{ let k = 0u8; class(&k) }}; for x in it {{ println!(\"{{x}}\"); }} }}\n"), Some((5, "`k` does not live long enough"))),
        ("fn f(x: &u8) -> impl Iterator<Item = &u8> { std::iter::once(x) }\nfn main() { let it = { let k = 0u8; f(&k) }; for x in it { println!(\"{x}\"); } }\n".into(), Some((2, "`k` does not live long enough"))),
        (format!("{meth}fn main() {{ let s = S(vec![1]); let it = {{ let k = 0u8; s.it(&k) }}; for x in it {{ println!(\"{{x}}\"); }} }}\n"), None),
        (format!("{meth}fn main() {{ let k = 0u8; let it = {{ let s = S(vec![1]); s.it(&k) }}; for x in it {{ println!(\"{{x}}\"); }} }}\n"), Some((3, "`s` does not live long enough"))),
        ("fn f(x: &u8) -> impl Iterator<Item = u8> + '_ { std::iter::once(*x) }\nfn g(x: &u8) -> impl Iterator<Item = u8> + '_ { f(x) }\nfn main() { let k = 0u8; for x in g(&k) { println!(\"{x}\"); } }\n".into(), None),
    ];
    for (src, e) in cases {
        for ed in [2021, 2024] {
            let d = check_ed(src, ed);
            match e {
                None => assert!(d.is_empty(), "edition {ed}\n{src}\n{d:?}"),
                Some((line, msg)) => assert!(d.len() == 1 && d[0].0 == *line && d[0].1.contains(msg), "edition {ed}\n{src}\n{d:?}"),
            }
        }
    }
}

/// Each case's expected error in editions 2021 and 2024 (line, part of the message), or none
fn part118_cases(cases: &[(&str, Option<(usize, &str)>, Option<(usize, &str)>)]) {
    for (src, e21, e24) in cases {
        for (ed, e) in [(2021, e21), (2024, e24)] {
            let src = format!("{src}fn main() {{}}\n");
            let d = check_ed(&src, ed);
            match e {
                None => assert!(d.is_empty(), "edition {ed}\n{src}\n{d:?}"),
                Some((line, msg)) => assert!(d.len() == 1 && d[0].0 == *line && d[0].1.contains(msg), "edition {ed}\n{src}\n{d:?}"),
            }
        }
    }
}

#[test]
fn part118_closures_as_hidden_types_of_impl_fn_results() {
    // (a free fn's `impl Fn*` result is a closure: before edition 2024, one that captures no lifetime may not hold a
    // reference parameter (E0700); in every edition, one with an outlives bound may not hold a reference parameter
    // whose region does not outlive the bound ("lifetime may not live long enough"). Each as rustc 1.97)
    const E0700: &str = "captures lifetime that does not appear in bounds (E0700)";
    const OUTLIVES: &str = "lifetime may not live long enough";
    part118_cases(&[
        ("fn f(x: &u8) -> impl Fn() -> u8 { move || *x }\n", Some((1, E0700)), None),
        ("fn f<'a>(x: &'a u8) -> impl Fn() -> u8 { move || *x }\n", Some((1, E0700)), None),
        ("fn f(x: &u8) -> impl Fn(u8) -> u8 { move |a| a + *x }\n", Some((1, E0700)), None),
        ("fn f(x: &u8) -> impl FnOnce() -> u8 { let r = x; move || *r }\n", Some((1, E0700)), None),
        ("fn f(x: &mut u8) -> impl FnMut() -> u8 { move || { *x += 1; *x } }\n", Some((1, E0700)), None),
        ("fn f<'a>(a: &'a String) -> impl Fn() -> usize { let s = a; move || s.len() }\n", Some((1, E0700)), None),
        // (what the closure holds is a copy, or 'static, or the result names the lifetime)
        ("fn f(x: &u8) -> impl Fn() -> u8 { let y = *x; move || y }\n", None, None),
        ("fn f(x: &str) -> impl Fn() -> usize { let n = x.len(); move || n }\n", None, None),
        ("struct S { a: u8 }\nfn f(s: &S) -> impl Fn() -> u8 { let a = s.a; move || a }\n", None, None),
        ("fn f(x: &'static u8) -> impl Fn() -> u8 { move || *x }\n", None, None),
        ("fn f(x: &u8, n: u8) -> impl Fn() -> u8 { let _ = x; move || n }\n", None, None),
        ("fn f<'a>(x: &'a u8) -> impl Fn() -> u8 + 'a { move || *x }\nfn g(x: &u8) -> impl Fn() -> u8 + '_ { move || *x }\n", None, None),
        // (outlives bounds)
        ("fn f<'a, 'b>(a: &'a u8, b: &'b u8) -> impl Fn() -> u8 + 'a { move || *a + *b }\n", Some((1, OUTLIVES)), Some((1, OUTLIVES))),
        ("fn f<'a, 'b>(a: &'a u8, b: &'b u8) -> impl Fn() -> u8 + 'b { move || *a + *b }\n", Some((1, OUTLIVES)), Some((1, OUTLIVES))),
        ("fn f(x: &u8) -> impl FnOnce() -> u8 + 'static { move || *x }\n", Some((1, OUTLIVES)), Some((1, OUTLIVES))),
        ("fn f(a: &String) -> impl Fn() -> usize + 'static { let s = a; move || s.len() }\n", Some((1, OUTLIVES)), Some((1, OUTLIVES))),
        ("fn f<'a>(a: &'a String) -> impl Fn() -> usize + 'static { move || a.len() }\n", Some((1, OUTLIVES)), Some((1, OUTLIVES))),
        (
            "fn f<'a, 'b: 'a>(a: &'a u8, b: &'b u8) -> impl Fn() -> u8 + 'a { move || *a + *b }\nfn g<'a>(a: &'a u8, b: &'static u8) -> impl Fn() -> u8 + 'a { move || *a + *b }\nfn h(b: &'static u8) -> impl Fn() -> u8 + 'static { move || *b }\nfn k<'a, 'b>(a: &'a u8, b: &'b u8) -> impl Fn() -> u8 + 'a { let y = *b; move || *a + y }\nfn m<'a>(a: &'a u8, n: u8) -> impl FnOnce() -> u8 + 'static { let _ = a; move || n }\n",
            None,
            None,
        ),
        // (edition 2021: a closure with no `move` that uses a parameter only through a `&'static` field of what it
        // points to holds that field's reference, which is 'static (closures/2229_closure_analysis/optimization/
        // edge_case_run_pass.rs). Only against an outlives bound: zustc's closure holds the parameter, so a result
        // that captures nothing (no bound before 2024, `use<>`) stays E0700, where rustc accepts it. Not a use of
        // another field, or with `move`)
        ("struct Int(i32);\nstruct B<'a>(&'a i32);\nstruct M<'a> { a: &'static Int, b: B<'a>, x: i32 }\nfn f<'a, 'b>(m: &'a M<'b>) -> impl FnMut() + 'static { let c = || drop(&m.a.0); c }\n", None, None),
        ("struct Int(i32);\nstruct M { a: &'static Int, x: i32 }\nfn f(m: &M) -> impl Fn() -> i32 { let c = || m.a.0; c }\n", Some((3, E0700)), None),
        ("struct Int(i32);\nstruct M { a: &'static Int, x: i32 }\nfn f(m: &M) -> impl Fn() -> i32 + use<> { let c = || m.a.0; c }\n", Some((3, E0700)), Some((3, E0700))),
        ("struct Int(i32);\nstruct M { a: &'static Int, x: i32 }\nfn f(m: &M) -> impl Fn() -> i32 { let c = || m.x; c }\n", Some((3, E0700)), None),
        ("struct Int(i32);\nstruct B<'a>(&'a i32);\nstruct M<'a> { a: &'static Int, b: B<'a>, x: i32 }\nfn f<'a, 'b>(m: &'a M<'b>) -> impl FnMut() + 'static { let c = || drop(&m.x); c }\n", Some((4, OUTLIVES)), Some((4, OUTLIVES))),
        ("struct Int(i32);\nstruct B<'a>(&'a i32);\nstruct M<'a> { a: &'static Int, b: B<'a>, x: i32 }\nfn f<'a, 'b>(m: &'a M<'b>) -> impl FnMut() + 'static { let c = || drop(&m.b.0); c }\n", Some((4, OUTLIVES)), Some((4, OUTLIVES))),
        ("struct Int(i32);\nstruct B<'a>(&'a i32);\nstruct M<'a> { a: &'static Int, b: B<'a>, x: i32 }\nfn f<'a, 'b>(m: &'a M<'b>) -> impl FnMut() + 'static { let c = move || drop(&m.a.0); c }\n", Some((4, OUTLIVES)), Some((4, OUTLIVES))),
    ]);
}

#[test]
fn part118_use_lists_in_every_edition() {
    // (a `use<..>` list says what an `impl Trait` result captures in every edition: `use<>` none, `use<'a>` only 'a,
    // so its hidden type may hold no other parameter's lifetime (E0700, in 2024 too). Each as rustc 1.97)
    const E0700: &str = "captures lifetime that does not appear in bounds (E0700)";
    part118_cases(&[
        ("fn f(x: &u8) -> impl Sized + use<> { x }\n", Some((1, E0700)), Some((1, E0700))),
        ("fn f(x: &u8) -> impl Fn() -> u8 + use<> { move || *x }\n", Some((1, E0700)), Some((1, E0700))),
        ("struct S(u8);\nimpl S { fn h(&self) -> impl Sized + use<> { &self.0 } }\n", Some((2, E0700)), Some((2, E0700))),
        ("struct S(u8);\nimpl S { fn f(&self) -> impl Fn() -> u8 + use<> { move || self.0 } }\n", Some((2, E0700)), Some((2, E0700))),
        ("fn f<'a>(_x: &'a u8, y: &u8) -> impl Sized + use<'a> { y }\n", Some((1, E0700)), Some((1, E0700))),
        ("fn f<'a, 'b>(x: &'a u8, y: &'b u8) -> impl Sized + use<'a> { (x, y) }\n", Some((1, E0700)), Some((1, E0700))),
        ("struct S<'a>(&'a u8);\nimpl<'a> S<'a> { fn f(&self) -> impl Sized + use<'a> { self } }\n", Some((2, E0700)), Some((2, E0700))),
        (
            "fn f<'a>(x: &'a u8, _y: &u8) -> impl Sized + use<'a> { x }\nfn g<'a, 'b: 'a>(x: &'b u8) -> impl Sized + use<'a> { x }\nfn h<'a>(x: &'a u8, y: &u8) -> impl Sized + use<'a> { (x, *y) }\nfn k<'a>(x: &'a [u8], y: &[u8]) -> impl Iterator<Item = u8> + use<'a> { let n = y.len(); x.iter().copied().take(n) }\nfn m<'a>(x: &'a u8) -> impl Fn() -> u8 + use<'a> { move || *x }\n",
            None,
            None,
        ),
        ("struct S<'a>(&'a u8);\nimpl<'a> S<'a> { fn f(&self) -> impl Sized + use<'a> { self.0 } }\n", None, None),
        ("fn f(x: &u8) -> impl Sized + use<> { *x }\nfn g(x: &str) -> impl std::fmt::Debug + use<> { x.to_string() }\nfn h(x: Box<u8>) -> impl Sized + use<> { x }\n", None, None),
    ]);
}

#[test]
fn part118_calls_of_impl_trait_results_whose_hidden_type_holds_no_reference() {
    // (a call's result `impl Trait` holds what its bounds capture whatever its hidden type is (`Once<u8>`): also the
    // call a block ends with, and a method's. Each as rustc 1.97)
    const E0597K: &str = "`k` does not live long enough";
    const E0597S: &str = "`s` does not live long enough";
    const E0505: &str = "cannot move out of `s` because it is borrowed";
    let m = "struct S(u8);\nimpl S { fn it(&self) -> impl Iterator<Item = u8> + '_ { std::iter::once(self.0) } }\n";
    let m21 = "struct S(u8);\nimpl S { fn it(&self) -> impl Iterator<Item = u8> { std::iter::once(self.0) } }\n";
    let cases = [
        ("fn f(x: &u8) -> impl Iterator<Item = u8> + '_ { std::iter::once(*x) }\nfn g() { let it = { let k = 0u8; f(&k) }; for _ in it {} }\n".to_string(), Some((2, E0597K)), Some((2, E0597K))),
        ("fn f<'a>(x: &'a u8) -> impl Iterator<Item = u8> + 'a { std::iter::once(*x) }\nfn g() { let it = { let k = 0u8; f(&k) }; let _n = it.count(); }\n".to_string(), Some((2, E0597K)), Some((2, E0597K))),
        ("fn f<'a>(x: &'a u8) -> impl Iterator<Item = u8> + '_ { std::iter::once(*x) }\nfn g() { let it = { let k = 0u8; f(&k) }; drop(it); }\n".to_string(), Some((2, E0597K)), Some((2, E0597K))),
        ("fn f(x: &u8) -> impl Iterator<Item = u8> { std::iter::once(*x) }\nfn g() { let it = { let k = 0u8; f(&k) }; for _ in it {} }\n".to_string(), None, Some((2, E0597K))),
        (format!("{m}fn g() {{ let it = {{ let s = S(1); s.it() }}; for _ in it {{}} }}\n"), Some((3, E0597S)), Some((3, E0597S))),
        (format!("{m}fn g() {{ let s = S(1); let it = s.it(); drop(s); for _ in it {{}} }}\n"), Some((3, E0505)), Some((3, E0505))),
        (format!("{m21}fn g() {{ let s = S(1); let it = s.it(); drop(s); for _ in it {{}} }}\n"), None, Some((3, E0505))),
        ("fn f<'a>(x: &'a u8, _y: &u8) -> impl Iterator<Item = u8> + 'a { std::iter::once(*x) }\nfn g() { let j = 1u8; let it = { let k = 0u8; f(&j, &k) }; for _ in it {} }\n".to_string(), None, None),
        (format!("{m}fn g() {{ let s = S(1); let n = {{ let k = 0u8; s.it().map(|x| x + k).count() }}; let _ = n; }}\n"), None, None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, a, b)| (s.as_str(), *a, *b)).collect();
    part118_cases(&cases);
}

#[test]
fn part119_copies_and_borrows_through_static_fields() {
    // (what a value read through a `&'static` field of what a parameter points to holds (`let a = m.a;`, a copy of
    // the `&'static` reference; `&m.a.0`, a borrow through its deref) is 'static, not the parameter's reference: a
    // returned closure that holds it captures no lifetime. Not the field's own place (`&m.a`), nor another field's.
    // Each as rustc 1.97)
    const E0700: &str = "captures lifetime that does not appear in bounds (E0700)";
    const OUTLIVES: &str = "lifetime may not live long enough";
    let m = "struct M { a: &'static (u8, u8), b: (u8, u8) }\n";
    let cases = [
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 {{ let a = m.a; move || a.0 }}\n"), None, None),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + use<> {{ let a = m.a; move || a.0 }}\n"), None, None),
        (format!("{m}fn f<'x>(m: &'x M) -> impl Fn() -> u8 + 'static {{ let a = m.a; move || a.0 }}\n"), None, None),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + use<> {{ let a = &m.a.0; move || *a }}\n"), None, None),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + use<> {{ let a = m.a.1; move || a }}\n"), None, None),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + 'static {{ let a: &'static u8 = &m.a.0; move || *a }}\n"), None, None),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + use<> {{ let a = &m.a.0; let b = m.a; move || *a + b.1 }}\n"), None, None),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 {{ let a = &m.a.0; move || *a }}\n"), None, None),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + use<> {{ let a = &m.a; move || a.0 }}\n"), Some((2, E0700)), Some((2, E0700))),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + use<> {{ let a = &m.b.0; move || *a }}\n"), Some((2, E0700)), Some((2, E0700))),
        (format!("{m}fn f(m: &M) -> impl Fn() -> u8 + 'static {{ let a = &(*m.a).1; let b = &m.b; move || *a + b.0 }}\n"), Some((2, OUTLIVES)), Some((2, OUTLIVES))),
        ("struct M<'x> { a: &'x u8 }\nfn f<'x>(m: &M<'x>) -> impl Fn() -> u8 + use<> { let a = m.a; move || *a }\n".to_string(), Some((2, E0700)), Some((2, E0700))),
        ("struct M { a: &'static u8, b: Box<u8> }\nfn f(m: &M) -> impl Fn() -> u8 { let a = &m.b; move || **a }\n".to_string(), Some((2, E0700)), None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, a, b)| (s.as_str(), *a, *b)).collect();
    part118_cases(&cases);
    // (in edition 2024 the result without a bound captures the parameter's lifetime all the same: a call's result
    // holds the borrow it was given (E0597), where `use<>` and `+ 'static` hold none)
    let src = "struct M { a: &'static u8 }\nfn f(m: &M) -> impl Fn() -> u8 { let a = m.a; move || *a }\nfn g(m: &M) -> impl Fn() -> u8 + use<> { let a = m.a; move || *a }\nfn h<'x>(m: &'x M) -> impl Fn() -> u8 + 'static { let a = m.a; move || *a }\nfn main() {\n    let c = { let m = Box::new(M { a: &7 }); f(&*m) };\n    let d = { let m = Box::new(M { a: &8 }); g(&*m) };\n    let e = { let m = Box::new(M { a: &9 }); h(&*m) };\n    println!(\"{} {} {}\", c(), d(), e());\n}\n";
    let d = check_ed(src, 2021);
    assert!(d.is_empty(), "edition 2021\n{d:?}");
    let d = check_ed(src, 2024);
    assert!(d.len() == 1 && d[0].0 == 6 && d[0].1.contains("`m` does not live long enough"), "edition 2024\n{d:?}");
}

#[test]
fn part119_generic_fns_whose_closures_call_bound_methods() {
    // (a generic fn whose body calls a method of its parameter's bound is checked with placeholders when it also calls
    // a fn of the program's that bounds a type parameter by 'static: a `move` closure that holds the parameter is not
    // 'static (E0310), whatever the closure does with it. Each as rustc 1.97)
    const E0310: &str = "may not live long enough (it must outlive `'static`) (E0310)";
    let pre = "trait Test { fn test(&self); }\nfn need<F: FnOnce() + 'static>(f: F) { f() }\n";
    let cases = [
        ("fn a<T: Test>(t: T) { need(move || t.test()); }\n", Some((3, E0310))),
        ("fn a<T: Test>(t: T) { need(move || { t.test(); }); }\n", Some((3, E0310))),
        ("fn a<T: Test>(t: T) { need(move || drop(t)); }\n", Some((3, E0310))),
        ("fn a<T: Test>(t: T) { need(move || { let x = &t; x.test() }); }\n", Some((3, E0310))),
        ("fn a<T: Test>(t: T) { let c = move || t.test(); need(c); }\n", Some((3, E0310))),
        ("fn a<T: Test>(t: T) { need(move || Test::test(&t)); }\n", Some((3, E0310))),
        ("fn a<T: Test + 'static>(t: T) { need(move || t.test()); }\n", None),
        ("fn a<T: Test>(t: T) where T: 'static { need(move || { let x = &t; x.test() }); }\n", None),
        ("fn a<T: Test>(t: T) { let c = move || t.test(); c(); }\n", None),
    ];
    let cases: Vec<(String, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (format!("{pre}{s}"), *e, *e)).collect();
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, a, b)| (s.as_str(), *a, *b)).collect();
    part118_cases(&cases);
    // (also a callee that bounds it by another lifetime, `F: 'a` of a method of `impl<'a> Foo<'a>`: the closure must
    // outlive the region the receiver's type gives 'a (E0311, suggestions/lifetimes/missing-lifetimes-in-signature-2.rs))
    const E0311: &str = "may not live long enough (it must outlive `'_`) (E0311)";
    let pre = "struct Foo<'a> { x: &'a mut &'a i32 }\nimpl<'a> Foo<'a> {\n    fn bar<F, T>(&self, f: F) where F: FnOnce(&Foo<'a>) -> T, F: 'a {}\n}\ntrait Test { fn test(&self); }\n";
    let cases = [
        ("fn func<T: Test>(_dummy: &Foo, foo: &Foo, t: T) { foo.bar(move |_| { t.test(); }); }\n", Some((6, E0311))),
        ("fn func<T: Test>(foo: &Foo, t: T) { foo.bar(move |_| t.test()); }\n", Some((6, E0311))),
        ("fn func<'a, T: Test + 'a>(_dummy: &Foo, foo: &Foo<'a>, t: T) { foo.bar(move |_| { t.test(); }); }\n", None),
        ("fn func<'a, T: Test>(foo: &Foo<'a>, t: T) where T: 'a { foo.bar(move |_| t.test()); }\n", None),
        ("fn func<T: Test>(foo: &Foo, t: T) { t.test(); foo.bar(move |_| ()); }\n", None),
        ("fn func<T: Test + 'static>(foo: &Foo, t: T) { foo.bar(move |_| t.test()); }\n", None),
    ];
    let cases: Vec<(String, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (format!("{pre}{s}"), *e, *e)).collect();
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, a, b)| (s.as_str(), *a, *b)).collect();
    part118_cases(&cases);
}

#[test]
fn part120_mut_refs_moved_into_type_parameters() {
    // (a `&mut` place where the expected type is a type parameter not known yet is moved, not reborrowed: a field of an
    // ADT literal or a tuple element whose type is a parameter (also under an unannotated `let`, whose inferred type is
    // no expectation), `Box::new`'s argument, and what an argument for a generic fn's parameter holds. With the type
    // known (an annotation, a turbofish, an earlier field, a parameter's type), it is reborrowed. Each as rustc 1.97)
    const MOVED: &str = "moved value";
    let cases = [
        ("fn f(v: &mut u8) { let _o = Some(v); *v = 1; }\n", Some((1, MOVED))),
        ("struct P<T>(T);\nfn f(v: &mut u8) { let _p = P(v); *v = 1; }\n", Some((2, MOVED))),
        ("struct P<T> { t: T }\nfn f(v: &mut u8) { let _p = P { t: v }; *v = 1; }\n", Some((2, MOVED))),
        ("fn f(v: &mut u8) { let _t = (v, 1); *v = 1; }\n", Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _b = Box::new(v); *v = 1; }\n", Some((1, MOVED))),
        ("fn f(v: &mut u8) { drop(Box::new(v)); *v = 1; }\n", Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _b = (Box::new(v), 1); *v = 1; }\n", Some((1, MOVED))),
        ("fn g<T>(_t: T) {}\nfn f(v: &mut u8) { g(Some(v)); *v = 1; }\n", Some((2, MOVED))),
        ("fn id<T>(t: T) -> T { t }\nfn f(v: &mut u8) { let _o = id(v); *v = 1; }\n", Some((2, MOVED))),
        ("fn f(v: &mut u8) { let o: Option<&mut u8> = Some(v); drop(o); *v = 1; }\n", None),
        ("fn h(_o: Option<&mut u8>) {}\nfn f(v: &mut u8) { h(Some(v)); *v = 1; }\n", None),
        ("struct P2<T>(T, T);\nfn f(x: &mut u8, v: &mut u8) { let _p = P2(x, v); *v = 1; }\n", None),
        ("fn f(v: &mut u8) { let b = Box::<&mut u8>::new(v); drop(b); *v = 1; }\n", None),
        ("fn f(v: &mut u8) { let b: Box<&mut u8> = Box::new(v); drop(b); *v = 1; }\n", None),
        ("fn g<T>(_t: T) {}\nfn f(v: &mut u8) { g::<Option<&mut u8>>(Some(v)); *v = 1; }\n", None),
        ("fn f(v: &mut u8) { let o = Some(&mut *v); drop(o); *v = 1; }\n", None),
        ("fn f(v: &mut u8) { let o = Some(v); if let Some(x) = o { *x = 2; } }\n", None),
        ("fn f<'a>(v: &'a mut u8, w: &mut Vec<Option<&'a mut u8>>) { w.push(Some(v)); }\n", None),
        ("fn f(v: &mut u8) -> Option<Box<&mut u8>> { Some(Box::new(v)) }\n", None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|&(s, e)| (s, e, e)).collect();
    part118_cases(&cases);
}

#[test]
fn part120_mut_refs_moved_by_loops_and_trait_paths() {
    // (`for _ in s` with s: `&mut S` and an `impl IntoIterator for &mut S` (or a `&mut` iterator) moves s, as
    // `IntoIterator::into_iter(s)` does; so does a trait path call whose declaration takes the argument at a type the
    // path leaves open: `Self` by value through the trait's path (`Tr::h(v)`), or a type parameter of the trait where
    // two impls may be for the type (`Other::handle(v)`, borrowck/mut-borrow-in-loop-2.rs). With one impl, a qualified
    // path, a reborrow written or a method call, it is reborrowed. Each as rustc 1.97)
    const MOVED: &str = "moved value";
    let s = "struct S;\nimpl IntoIterator for &mut S { type IntoIter = std::vec::IntoIter<()>; type Item = (); fn into_iter(self) -> Self::IntoIter { vec![].into_iter() } }\nfn h(_s: &mut S) {}\n";
    let o = "struct Other;\ntrait Trait<T> { fn handle(value: T) -> Self; }\nimpl<'a> Trait<&'a mut u8> for Other { fn handle(_: &'a mut u8) -> Self { Other } }\n";
    let u = "impl Trait<u32> for Other { fn handle(_: u32) -> Self { Other } }\n";
    let t = "trait Tr { fn h(self); }\nimpl Tr for &mut u8 { fn h(self) {} }\n";
    let cases = [
        (format!("{s}fn f(s: &mut S) {{ for _ in s {{}} h(s); }}\n"), Some((4, MOVED))),
        (format!("{s}fn f(s: &mut S) {{ for _ in &mut *s {{}} h(s); for _ in s {{}} }}\n"), None),
        ("fn f(it: &mut std::slice::Iter<u8>) { for _ in it {} it.next(); }\n".to_string(), Some((1, MOVED))),
        ("fn f(it: &mut std::slice::Iter<u8>) { for _ in &mut *it {} it.next(); for _ in it.by_ref() {} it.next(); }\n".to_string(), None),
        (format!("{o}fn f(v: &mut u8) {{ for _ in 0..3 {{ Other::handle(v); }} }}\n"), None),
        (format!("{o}{u}fn f(v: &mut u8) {{ for _ in 0..3 {{ Other::handle(v); }} }}\n"), Some((5, MOVED))),
        (format!("{o}{u}fn f(v: &mut u8) {{ for _ in 0..3 {{ Other::handle(&mut *v); <Other as Trait<&mut u8>>::handle(v); }} }}\n"), None),
        (format!("{o}impl<T, U> Trait<U> for T where T: From<U> {{ fn handle(_: U) -> Self {{ unimplemented!() }} }}\nfn f(v: &mut u8) {{ for _ in 0..3 {{ Other::handle(v); }} }}\n"), Some((5, MOVED))),
        (format!("{o}impl<T: std::fmt::Display, U> Trait<U> for T {{ fn handle(_: U) -> Self {{ unimplemented!() }} }}\nfn f(v: &mut u8) {{ for _ in 0..3 {{ Other::handle(v); }} }}\n"), None),
        (format!("{t}fn f(v: &mut u8) {{ Tr::h(v); *v = 1; }}\n"), Some((3, MOVED))),
        (format!("{t}fn f(v: &mut u8) {{ v.h(); <&mut u8 as Tr>::h(v); Tr::h(&mut *v); *v = 1; }}\n"), None),
        ("fn f(v: &mut Vec<u8>) { let it = IntoIterator::into_iter(v); drop(it); v.push(1); }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut Vec<u8>) { let it = v.into_iter(); drop(it); v.push(1); }\n".to_string(), None),
        ("use std::collections::HashMap;\nfn f(m: &mut HashMap<u8, u8>) { for (_, v) in m { *v = 1; } m.clear(); }\n".to_string(), Some((2, MOVED))),
        ("use std::collections::HashMap;\nfn f(m: &mut HashMap<u8, u8>) { for (_, v) in &mut *m { *v = 1; } m.clear(); }\n".to_string(), None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part120_placeholder_checks_of_fns_calling_lifetime_bounded_fns() {
    // (the placeholder checks part 119 widened to generic fns calling a fn that bounds a type parameter by any lifetime
    // (url's dependencies, each accepted by rustc 1.97): not a fn with a const parameter, whose body reads `N`; not a
    // trait's default method calling the trait's own method, of which only an impl bounds a parameter by 'static; and of
    // one with no instance, only what a type parameter must outlive, not its bound methods' results)
    const E0310: &str = "may not live long enough (it must outlive `'static`) (E0310)";
    let need = "pub fn need<'a, T: 'a>(t: T) -> T { t }\n";
    let konst = format!("{need}pub struct Str<const N: usize> {{ bytes: [u8; N] }}\nimpl<const N: usize> Str<N> {{\n    pub fn len(&self) -> usize {{ need(self.bytes.len()) }}\n    pub fn cap(&self) -> usize {{ need(N) }}\n}}\npub fn sum<const N: usize>(src: &[u8; N]) -> u32 {{ let mut out = 0u32; let mut i = 0; while i < N {{ out += src[i] as u32; i += 1; }} need(out) }}\n");
    let encode = "pub unsafe trait VarULE: 'static { fn as_bytes(&self) -> &[u8]; }\nunsafe impl VarULE for [u8] { fn as_bytes(&self) -> &[u8] { self } }\npub unsafe trait Encode<T: VarULE + ?Sized> {\n    fn as_slices<R>(&self, cb: impl FnOnce(&[&[u8]]) -> R) -> R;\n    fn len(&self) -> usize { self.as_slices(|s| s.iter().map(|x| x.len()).sum()) }\n}\nunsafe impl<T: VarULE + ?Sized> Encode<T> for T {\n    fn as_slices<R>(&self, cb: impl FnOnce(&[&[u8]]) -> R) -> R { cb(&[T::as_bytes(self)]) }\n}\nunsafe impl<T: Copy + 'static> Encode<[u8]> for Vec<T> {\n    fn as_slices<R>(&self, cb: impl FnOnce(&[&[u8]]) -> R) -> R { cb(&[&[self.len() as u8]]) }\n}\n".to_string();
    let into = format!("{need}pub struct Cp(u32);\nimpl From<Cp> for u32 {{ fn from(c: Cp) -> u32 {{ c.0 }} }}\npub fn deconstruct<T: Into<u32> + Copy>(b: &T) -> u32 {{ need((*b).into()) }}\npub fn pick<T: Into<u32> + Copy>(v: &[T], i: usize) -> Cp {{ Cp(need(v[i].into())) }}\n");
    // (still reported: a `move` closure that holds the parameter, given a fn that requires 'static of it)
    let static_closure = "trait Test { fn test(&self) -> u32; }\nfn needs<F: FnOnce() + 'static>(f: F) { f() }\npub fn n<T: Into<u32> + Copy>(b: &T) -> u32 { (*b).into() }\nfn bad<T: Test>(t: T) { needs(move || { t.test(); }); }\n".to_string();
    let concrete_mismatch = "trait Test { fn test(&self) -> u32; }\nfn needs<F: FnOnce() + 'static>(f: F) { f() }\nfn bad<T: Test>(t: T) { let _: String = 1; needs(move || { t.test(); }); }\n".to_string();
    let cases = [(konst, None), (encode, None), (into, None), (static_closure, Some((4, E0310))),
        (concrete_mismatch, Some((3, "mismatched types: expected `String`, found `i32`")))];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part121_mut_refs_moved_under_inferred_and_holed_lets() {
    // (a `&mut` place where the expected type is a type parameter not known yet is moved, not reborrowed, also where
    // only an unannotated `let`'s inferred type or a hole of its annotation gives it: a generic fn's argument
    // (`Rc::new(v)`, `Cell::new(v)`, `W::new2(v)`), an ADT literal's field or a tuple element under `Option<_>` /
    // `(_, u8)` / `W<_>`, `Box::new(v)` under `Box<_>`, and the first element of `vec![..]` or an array literal (the later
    // ones are coerced to the first's type, reborrowed). With the type known before (an annotation, a turbofish, the
    // receiver, an earlier argument or field), it is reborrowed. Each as rustc 1.97)
    const MOVED: &str = "moved value";
    let w = "struct W<T>(T);\nimpl<T> W<T> { fn new2(t: T) -> W<T> { W(t) } fn put(&self, t: T) -> T { t } }\n";
    let two = "fn two<T>(a: T, b: T) -> (T, T) { (a, b) }\n";
    let p = "struct P<T> { a: T, b: T }\n";
    let cases = [
        ("use std::rc::Rc;\nfn f(v: &mut u8) { let _r = Rc::new(v); *v = 1; }\n".to_string(), Some((2, MOVED))),
        ("use std::cell::Cell;\nfn f(v: &mut u8) { let _c = Cell::new(v); *v = 1; }\n".to_string(), Some((2, MOVED))),
        ("use std::cell::RefCell;\nfn f(v: &mut u8) { let _c = RefCell::new(v); *v = 1; }\n".to_string(), Some((2, MOVED))),
        (format!("{w}fn f(v: &mut u8) {{ let _o = W::new2(v); *v = 1; }}\n"), Some((3, MOVED))),
        (format!("{w}fn f(v: &mut u8) {{ let _o: W<_> = W::new2(v); *v = 1; }}\n"), Some((3, MOVED))),
        ("fn f(v: &mut u8) { let _o: Option<_> = Some(v); *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o: (_, u8) = (v, 1); *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o: Box<_> = Box::new(v); *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("use std::rc::Rc;\nfn f(v: &mut u8) { let _o: Option<Rc<_>> = Some(Rc::new(v)); *v = 1; }\n".to_string(), Some((2, MOVED))),
        ("use std::rc::Rc;\nfn f(v: &mut u8) { let _o = Rc::new(Some(v)); *v = 1; }\n".to_string(), Some((2, MOVED))),
        ("fn f(v: &mut u8) { let _w = vec![v]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { vec![v]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _w: Vec<_> = vec![v]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _w = vec![Some(v)]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _w: Vec<Option<_>> = vec![Some(v)]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, w: &mut u8) { let _x = vec![v, w]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, w: &mut u8) { let _x = [v, w]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _x: [_; 1] = [v]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { [v]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        (format!("{two}fn f(r: &mut u8, v: &mut u8) {{ let _x = two(r, v); *r = 1; }}\n"), Some((2, MOVED))),
        (format!("{p}fn f(v: &mut u8, w: &mut u8) {{ let _p: P<_> = P {{ a: v, b: w }}; *v = 1; }}\n"), Some((2, MOVED))),
        ("fn f(v: &mut u8, w: &mut u8) { let _p: (&mut u8, _) = (v, w); *w = 1; }\n".to_string(), Some((1, MOVED))),
        ("use std::rc::Rc;\nfn f(v: &mut u8) { let _o = Some::<&mut u8>(v); *v = 1; }\n".to_string(), None),
        ("use std::rc::Rc;\nfn f(v: &mut u8) { let _o: Rc<&mut u8> = Rc::new(v); *v = 1; }\n".to_string(), None),
        ("use std::rc::Rc;\nfn f(v: &mut u8) { let _p = Rc::new(&mut *v); *v = 1; }\n".to_string(), None),
        ("use std::rc::Rc;\nfn f(v: &mut u8) { let _r = Rc::new(v); }\n".to_string(), None),
        (format!("{w}fn f(v: &mut u8) {{ let _o = W::<&mut u8>::new2(v); *v = 1; }}\n"), None),
        (format!("{w}fn f(v: &mut u8) {{ let _o: W<&mut u8> = W::new2(v); *v = 1; }}\n"), None),
        (format!("{w}fn f(x: &W<&mut u8>, v: &mut u8) {{ let _o = x.put(v); *v = 1; }}\n"), None),
        (format!("{two}fn f(r: &mut u8, v: &mut u8) {{ let _x = two(r, v); *v = 1; }}\n"), None),
        (format!("{p}fn f(v: &mut u8, w: &mut u8) {{ let _p = P {{ a: v, b: w }}; *w = 1; }}\n"), None),
        (format!("{p}fn f(v: &mut u8, w: &mut u8) {{ let _p: P<_> = P {{ a: v, b: w }}; *w = 1; }}\n"), None),
        ("fn f(v: &mut u8, w: &mut u8) { let _p: (&mut u8, _) = (v, w); *v = 1; }\n".to_string(), None),
        ("fn f(v: &mut u8, w: &mut u8) { let _x = vec![v, w]; *w = 1; }\n".to_string(), None),
        ("fn f(v: &mut u8, w: &mut u8) { let _x = [v, w]; *w = 1; }\n".to_string(), None),
        ("fn f(v: &mut u8) { let _w: Vec<&mut u8> = vec![v]; *v = 1; }\n".to_string(), None),
        ("fn f(v: &mut u8) { let _x: [&mut u8; 1] = [v]; *v = 1; }\n".to_string(), None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part121_reborrows_held_by_generic_results_and_vec_elements() {
    // (an argument for a type parameter the expected result gives (`let r: &mut u8 = one(v);`, a non-hint expected
    // type) is at a coercion site: v is reborrowed, not moved (a false "moved value" before), and the result holds the
    // reborrow, as `one::<&mut u8>(v)`'s does; so does a Vec of the elements of `vec![..]` coerced to a reference type
    // (the expected one's, or the first element's). Each as rustc 1.97)
    const BORROWED: &str = "cannot assign to `*v` because it is borrowed";
    let one = "fn one<T>(a: T) -> T { a }\nfn take(_: &mut u8) {}\n";
    let cases = [
        (format!("{one}fn f(v: &mut u8) {{ let r: &mut u8 = one(v); drop(r); *v = 1; }}\n"), None),
        (format!("{one}fn f(v: &mut u8) {{ let r: &mut u8 = one(v); *v = 1; drop(r); }}\n"), Some((3, BORROWED))),
        (format!("{one}fn f(v: &mut u8) {{ let r: &u8 = one(v); drop(r); *v = 1; }}\n"), None),
        (format!("{one}fn f(v: &mut u8) {{ let r: &u8 = one(v); *v = 1; drop(r); }}\n"), Some((3, BORROWED))),
        (format!("{one}fn f(v: &mut u8) {{ take(one(v)); *v = 1; }}\n"), None),
        (format!("{one}fn f(v: &mut u8) {{ let r = one::<&mut u8>(v); *v = 1; drop(r); }}\n"), Some((3, BORROWED))),
        (format!("{one}fn f(v: &mut u8) {{ let r = one::<&mut u8>(v); drop(r); *v = 1; }}\n"), None),
        ("fn f(v: &mut u8) { let x: Vec<&mut u8> = vec![v]; *v = 1; drop(x); }\n".to_string(), Some((1, BORROWED))),
        ("fn f(v: &mut u8) { let x: Vec<&mut u8> = vec![v]; drop(x); *v = 1; }\n".to_string(), None),
        ("fn f(w: &mut u8, v: &mut u8) { let x = vec![w, v]; *v = 1; drop(x); }\n".to_string(), Some((1, BORROWED))),
        ("fn f(w: &mut u8, v: &mut u8) { let x = vec![w, v]; drop(x); *v = 1; }\n".to_string(), None),
        ("fn f(w: &mut u8, v: &mut u8) { let x = [w, v]; *v = 1; drop(x); }\n".to_string(), Some((1, BORROWED))),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part122_mut_refs_moved_through_branch_values_of_lets() {
    // (an unannotated `let`'s initializer gives no coercion site to the values of its `if`/`match` branches, its
    // block's tail, its `loop`'s or labeled block's `break` values, or what a parenthesis holds: a `&mut` place there
    // (`v`, or in `Some(v)`, `P(v)`, `(v, 1)`, `vec![v]`) is moved, not reborrowed, in every branch. So it is where an
    // argument for a type parameter or an ADT literal's field holds such a branch (`Some(if c { v } else { w })`).
    // Under an annotation with holes (`Option<_>`), the branches until one gives the type. Each as rustc 1.97)
    const MOVED: &str = "moved value";
    let p = "struct P<T>(T);\n";
    let id = "fn id<T>(t: T) -> T { t }\n";
    let cases = [
        ("fn f(v: &mut u8, c: bool) { let _o = if c { Some(v) } else { None }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = if c { None } else { Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = if c { Some(w) } else { Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool, d: bool) { let _o = if c { None } else if d { Some(v) } else { None }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, o: Option<u8>) { let _o = if let Some(_) = o { None } else { Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o = { Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        (format!("{p}fn f(v: &mut u8) {{ let _o = {{ let k = 1; P(v) }}; *v = 1; }}\n"), Some((2, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = { if c { Some(v) } else { None } }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: u8) { let _o = match c { 0 => None, _ => Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, w: &mut u8, c: u8) { let _o = match c { 0 => Some(w), _ => Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: u8) { let _o = match c { 0 if c > 1 => Some(v), _ => None }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = if c { vec![v] } else { vec![] }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = if c { (v, 1) } else { (&mut 0, 2) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o = loop { break Some(v); }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = loop { if c { break None; } break Some(v); }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = 'a: { if c { break 'a Some(v); } None }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = 'a: { if c { break 'a None; } Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o = (Some(v)); *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { Some(v) } else { None }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { None } else { Some(v) }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: u8) { let _o: Option<_> = match c { 0 => Some(v), _ => None }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = if c { v } else { &mut 0 }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = if c { w } else { v }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: u8) { let _o = match c { 0 => v, _ => &mut 0 }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o = { v }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o = loop { break v; }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o: _ = if c { v } else { &mut 0 }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = Some(if c { v } else { &mut 0 }); *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8) { let _o = Some({ v }); *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = (if c { v } else { &mut 0 }, 1); *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = [if c { v } else { &mut 0 }]; *v = 1; }\n".to_string(), Some((1, MOVED))),
        (format!("{id}fn f(v: &mut u8, c: bool) {{ id(if c {{ Some(v) }} else {{ None }}); *v = 1; }}\n"), Some((2, MOVED))),
        // (a `break` to an outer loop or labeled block, past a loop of its own)
        ("fn f(v: &mut u8) { let _o = 'a: loop { loop { break 'a Some(v); } }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, w: &mut u8) { let _o = loop { let _i = loop { break Some(&mut *w); }; break Some(v); }; *v = 1; }\n".to_string(), Some((1, MOVED))),
        ("fn f(v: &mut u8, c: bool) { let _o = 'a: { loop { if c { break 'a Some(v); } break; } None }; *v = 1; }\n".to_string(), Some((1, MOVED))),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part122_branches_after_the_type_is_given_reborrow() {
    // (what a branch's value is coerced to, once an earlier one gave it: a later `match` arm's or `break`'s `&mut`
    // place (`0 => w, _ => v`, `break w; .. break v`) is reborrowed to it, and so is an ADT literal's field after an
    // annotation's holes were filled (`let o: Option<_> = if c { Some(w) } else { Some(v) }`). An annotation, a
    // reborrow written out or a value used only before the place is used again is no move. Each as rustc 1.97)
    let cases = [
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o: Option<_> = if c { Some(w) } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: u8) { let _o: Option<_> = match c { 0 => Some(w), _ => Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: u8) { let _o = match c { 0 => w, _ => v }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = loop { if c { break Some(w); } break Some(v); }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = loop { if c { break w; } break v; }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o: Option<_> = loop { if c { break Some(w); } break Some(v); }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = 'a: { if c { break 'a w; } v }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<&mut u8> = if c { Some(v) } else { None }; *v = 1; }\n",
        "fn f(v: &mut u8, c: u8) { let _o: Option<&mut u8> = match c { 0 => Some(v), _ => None }; *v = 1; }\n",
        "fn f(v: &mut u8) { let _o: Option<&mut u8> = loop { break Some(v); }; *v = 1; }\n",
        "fn f(v: &mut u8) { let _o: Option<&mut u8> = { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: &mut _ = if c { v } else { &mut 0 }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o = if c { Some(&mut *v) } else { None }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o = if c { &mut *v } else { &mut 0 }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let o = if c { Some(v) } else { None }; if let Some(x) = o { *x = 1; } }\n",
        "fn f(v: &mut u8, c: bool) { let r = if c { v } else { &mut 0 }; *r = 1; }\n",
        "fn f(v: &mut u8, c: bool) -> Option<&mut u8> { if c { Some(v) } else { None } }\n",
        "fn f(v: &mut u8, c: u8) { let o = match c { 0 => Some(&mut *v), _ => None }; drop(o); *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let x = if c { *v } else { 0 }; *v = x; }\n",
        // (the loop's own `break Some(w)` gave the type: a closure's or an inner labeled block's `break` is another's)
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = loop { if c { break Some(w); } let _f = || { let _q = loop { break Some(1); }; }; break Some(v); }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = loop { if c { break Some(w); } let _q = 'b: { if c { break 'b Some(1); } None }; break Some(v); }; *v = 1; }\n",
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|s| (*s, None, None)).collect();
    part118_cases(&cases);
}

#[test]
fn part122_into_iter_of_references_and_vecdeque_iter_mut() {
    // (`IntoIterator::into_iter(&mut w)`: the method takes `self` by value, so Self is the reference, and the iterator
    // holds the loan of w and yields `&mut T` (it was `w.into_iter()`, which moved w and yielded T); a VecDeque's
    // `iter_mut()` (and `for x in &mut d`) holds the loan of d. Each as rustc 1.97)
    const MUT_BORROWED: &str = "cannot use `w` because it was mutably borrowed";
    const SHARED: &str = "cannot borrow `w` as mutable because it is also borrowed as immutable";
    const D_MUT: &str = "cannot use `d` because it was mutably borrowed";
    let dq = "use std::collections::VecDeque;\n";
    let cases = [
        ("fn f(mut w: Vec<u8>) { for x in IntoIterator::into_iter(&mut w) { *x = 1; } w.push(1); }\n".to_string(), None),
        ("fn f(w: &mut Vec<u8>) { for x in IntoIterator::into_iter(&mut *w) { *x = 1; } }\n".to_string(), None),
        ("fn f(w: Vec<u8>) { for x in IntoIterator::into_iter(&w) { let _y: &u8 = x; } drop(w); }\n".to_string(), None),
        ("fn f(mut w: Vec<u8>) { let it = IntoIterator::into_iter(&mut w); w.push(1); drop(it); }\n".to_string(), Some((1, MUT_BORROWED))),
        ("fn f(mut w: Vec<u8>) { let it = IntoIterator::into_iter(&w); w.push(1); drop(it); }\n".to_string(), Some((1, SHARED))),
        (format!("{dq}fn f(mut d: VecDeque<u8>) {{ for x in d.iter_mut() {{ *x = 1; }} d.push_back(1); }}\n"), None),
        (format!("{dq}fn f(mut d: VecDeque<u8>) {{ for x in &mut d {{ *x += 1; }} }}\n"), None),
        (format!("{dq}fn f(d: &mut VecDeque<u8>) {{ for x in d {{ *x += 1; }} }}\n"), None),
        (format!("{dq}fn f(mut d: VecDeque<u8>) {{ let it = d.iter_mut(); d.push_back(1); drop(it); }}\n"), Some((2, D_MUT))),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part123_branch_values_that_give_no_type_and_labeled_block_tails() {
    // (a branch's value that gives no type to what the branches are coerced to: `None` written as `Option::None` or
    // `std::option::Option::None`, or in blocks nested in the branch (`{ { None } }`): the next branch's `Some(v)` still
    // moves v. A labeled block's tail, until a `break 'a w` gives the type (one that diverges, `break 'a panic!()`,
    // gives none): a bare `&mut` place there is moved too, and under holes so is `Some(v)`. Each as rustc 1.97)
    const MOVED: &str = "moved value";
    let cases = [
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { { { None } } } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { Option::None } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: u8) { let _o: Option<_> = match c { 0 => Option::None, _ => Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { std::option::Option::None } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { core::option::Option::None } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o = 'a: { if c { break 'a panic!(); } v }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o = 'a: { if c { break 'a return; } v }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = 'a: { if c { break 'a None; } Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = 'a: { if c { break 'a Option::None; } Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = 'a: { if c { break 'a None; } { Some(v) } }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o = loop { if c { break panic!(); } break v; }; *v = 1; }\n",
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|s| (*s, Some((1, MOVED)), Some((1, MOVED)))).collect();
    part118_cases(&cases);
}

#[test]
fn part123_values_that_give_the_type_reborrow() {
    // (`None::<T>` and `Option::<T>::None` give the type; after a labeled block's `break 'a w` gave it, the tail is
    // checked against it with or without an annotation: `Some(v)`, a bare `v` and an `if`'s branches reborrow. Each as
    // rustc 1.97)
    let cases = [
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { None::<&mut u8> } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: bool) { let _o: Option<_> = if c { Option::<&mut u8>::None } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, c: u8) { let _o: Option<_> = match c { 0 => Option::<&mut u8>::None, _ => Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o: Option<_> = if c { { { Some(w) } } } else { Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = 'a: { if c { break 'a Some(w); } Some(v) }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o: Option<_> = 'a: { if c { break 'a Some(w); } { Some(v) } }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o = 'a: { if c { break 'a w; } if c { v } else { &mut 0 } }; *v = 1; }\n",
        "fn f(v: &mut u8, w: &mut u8, c: bool) { let _o: &mut u8 = 'a: { if c { break 'a w; } v }; *v = 1; }\n",
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|s| (*s, None, None)).collect();
    part118_cases(&cases);
}

#[test]
fn part123_format_arguments_borrowed_together() {
    // (format_args! takes a reference to each argument in turn and holds them all until the text is made: a later
    // argument that mutably borrows, assigns or moves an earlier one's place is an error, in println!, format!,
    // write!, panic! and assert! alike. Not one before it (`{}` of `{ v.push(1); 1 }` first), nor an implicit
    // `{v:?}`, which is taken after the explicit ones. Each as rustc 1.97)
    const SHARED: &str = "cannot borrow `v` as mutable because it is also borrowed as immutable";
    const SHARED_DEREF: &str = "cannot borrow `*v` as mutable because it is also borrowed as immutable";
    const ASSIGN: &str = "cannot assign to `x` because it is borrowed";
    const MOVE: &str = "cannot move out of `v` because it is borrowed";
    let w = "use std::fmt::Write;\n";
    let cases = [
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {}\", v, v.iter_mut().count()); }\n".to_string(), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {}\", v, { v.push(1); 1 }); }\n".to_string(), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { let _s = format!(\"{:?} {}\", &v, { v.push(1); 1 }); }\n".to_string(), Some((1, SHARED))),
        ("fn f(v: &mut Vec<u8>) { println!(\"{:?} {}\", v, { v.push(1); 1 }); }\n".to_string(), Some((1, SHARED_DEREF))),
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {}\", v[0], { v.push(1); 1 }); }\n".to_string(), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {x}\", v, x = { v.push(1); 1 }); }\n".to_string(), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { panic!(\"{:?} {}\", v, { v.push(1); 1 }); }\n".to_string(), Some((1, SHARED))),
        (format!("{w}fn f(mut v: Vec<u8>) {{ let _ = write!(String::new(), \"{{:?}} {{}}\", v, v.iter_mut().count()); }}\n"), Some((2, SHARED))),
        ("fn f(mut x: u8) { println!(\"{} {}\", x, { x += 1; x }); }\n".to_string(), Some((1, ASSIGN))),
        ("fn f(v: Vec<u8>) { println!(\"{:?} {:?}\", v, drop(v)); }\n".to_string(), Some((1, MOVE))),
        ("fn f(mut v: Vec<u8>) { println!(\"{} {:?}\", { v.push(1); 1 }, v); }\n".to_string(), None),
        ("fn f(mut v: Vec<u8>) { println!(\"{} {:?}\", v.iter_mut().count(), v); }\n".to_string(), None),
        ("fn f(mut v: Vec<u8>) { let n = v.len(); println!(\"{v:?} {}\", { v.push(1); n }); }\n".to_string(), None),
        ("fn f(mut v: (u8, u8)) { println!(\"{} {}\", v.0, { v.1 = 2; 1 }); }\n".to_string(), None),
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {:?} {}\", v, &v, v.len()); v.push(1); }\n".to_string(), None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part123_break_values_held_until_stored() {
    // (a `break`'s value is stored after the jump leaves the scopes, when their locals are gone and the value's
    // temporaries are dropped (a `break` is no extending expression): `let o = loop { let s = ..; break &s; };` is E0597,
    // `break &String::new()` E0716, also out of a labeled block and in `let _ =`. Not where a statement discards the
    // value (`loop { .. break &s; };`, `{ loop { .. } };`, `'a: { .. &s };`), nor of a promoted constant (`&5`) or of an
    // outer local. Each as rustc 1.97)
    const DEAD: &str = "`s` does not live long enough";
    const TEMP: &str = "temporary value dropped while borrowed";
    let cases = [
        ("fn f() { let o = loop { let s = String::new(); break &s; }; let _ = o.len(); }\n", Some((1, DEAD))),
        ("fn f() { let _o = loop { let s = String::new(); break &s; }; }\n", Some((1, DEAD))),
        ("fn f() { let _ = loop { let s = String::new(); break &s; }; }\n", Some((1, DEAD))),
        ("fn f() { let o = 'a: { let s = String::new(); if s.is_empty() { break 'a s.as_str(); } \"x\" }; let _ = o.len(); }\n", Some((1, DEAD))),
        ("fn f() { let o = loop { let s = String::new(); break (&s, 1); }; let _ = o.0.len(); }\n", Some((1, DEAD))),
        ("fn f() { let _ = { loop { let s = String::new(); break &s; } }; }\n", Some((1, DEAD))),
        ("fn f() { let o = loop { break &String::new(); }; let _ = o.len(); }\n", Some((1, TEMP))),
        ("fn f() { let o = 'a: { break 'a &String::new(); }; let _ = o.len(); }\n", Some((1, TEMP))),
        ("fn f() { let o = loop { break Some(&String::new()); }; let _ = o; }\n", Some((1, TEMP))),
        ("fn f() { let o = loop { break String::new().as_str(); }; let _ = o.len(); }\n", Some((1, TEMP))),
        ("fn f() { loop { let s = String::new(); break &s; }; }\n", None),
        ("fn f() { { loop { let s = String::new(); break &s; } }; }\n", None),
        ("fn f() { 'a: { let s = String::new(); &s }; }\n", None),
        ("fn f() { 'a: { let s = String::new(); break 'a &s; }; }\n", None),
        ("fn f() { let s = String::new(); let o = loop { let t = &s; break (t, 1); }; let _ = o.0.len(); }\n", None),
        ("fn f() { let o = loop { break &5; }; let _ = o; }\n", None),
        ("fn f() { let o = loop { let s = String::new(); break s.len(); }; let _ = o; }\n", None),
        ("fn f() { let o = 'a: { let s = String::new(); loop { break 'a s.len(); } }; let _ = o; }\n", None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (*s, *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part124_values_reborrowed_through_reference_locals() {
    // (`s.as_str()`, `s.first()` or `&s[..]` with s: `&T` reborrow `*s`, which keeps what s points to borrowed as long
    // as the value is used: a `break`'s value or a block's tail that is used after the scope of what s borrows is gone is
    // E0597, as one that borrows t directly. Not one that holds no reference (`s.len()`), nor of an outer local. Each as
    // rustc 1.97)
    const DEAD: &str = "`t` does not live long enough";
    part118_cases(&[
        ("fn f() { let o = loop { let t = String::new(); let s = &t; break s.as_str(); }; let _ = o.len(); }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = loop { let t = (1, String::new()); let (_, s) = &t; break s.as_str(); }; let _ = o.len(); }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = loop { let t = vec![1u8]; let s = &t; break s.first(); }; let _ = o; }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = 'a: { let t = vec![1u8]; let s = &t; break 'a &s[..]; }; let _ = o.len(); }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = { let t = String::new(); let s = &t; s.as_str() }; let _ = o.len(); }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let u = String::new(); let o = loop { let s = &u; break s.as_str(); }; let _ = o.len(); }\n", None, None),
        ("fn f() { let o = loop { let t = vec![1u8]; let s = &t; break s.len(); }; let _ = o; }\n", None, None),
    ]);
}

#[test]
fn part124_format_arguments_that_hold_references() {
    // (format_args! holds a reference to each argument until the text is made, and so what the argument holds: a
    // reference local (`r`, `*r`, `&&v`) or a method's result that borrows (`v.first()`, `v.last()`) keeps its referent
    // borrowed while a later argument mutates it (E0502). Not a copy out of it (`r.len()` before), nor an iterator's
    // items taken in turn (`it.next()` twice). Each as rustc 1.97)
    const SHARED: &str = "cannot borrow `v` as mutable because it is also borrowed as immutable";
    part118_cases(&[
        ("fn f(mut v: Vec<u8>) { let r = &v; println!(\"{:?} {}\", r, { v.push(1); 1 }); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { let r = &v; println!(\"{:?} {}\", *r, { v.push(1); 1 }); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {}\", &&v, { v.push(1); 1 }); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {}\", v.first(), { v.push(1); 1 }); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { println!(\"{:?} {:?}\", v.last(), v.pop()); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f(mut v: Vec<u8>) { let r = &v; let n = r.len(); println!(\"{} {}\", n, { v.push(1); 1 }); }\n", None, None),
        ("fn f(mut v: Vec<u8>) { let mut it = v.iter(); println!(\"{:?} {:?}\", it.next(), it.next()); v.push(1); }\n", None, None),
        ("fn f(v: Vec<u8>) { println!(\"{:?} {}\", v.iter().max(), v.len()); }\n", None, None),
    ]);
}

#[test]
fn part124_write_destination_borrowed_for_the_arguments() {
    // (`write!(d, ..)` is `d.write_fmt(format_args!(..))`: a two-phase `&mut` borrow of d, reserved while the arguments
    // are evaluated (they may read d: `s.len()`) and taken once they are, while they are all still held. An argument
    // that mutates d is E0499, one that is d E0502, as is a loan of d live there. An element of an overloaded index
    // (`v[0]` of a Vec) is borrowed by `index_mut` before the arguments, of a slice or an array it is reserved. Each as
    // rustc 1.97)
    const TWICE: &str = "cannot borrow `s` as mutable more than once at a time";
    const SHARED: &str = "cannot borrow `s` as mutable because it is also borrowed as immutable";
    const ELEM: &str = "cannot borrow `a[..]` as mutable because it is also borrowed as immutable";
    const USE: &str = "cannot use `v` because it was mutably borrowed";
    let w = "use std::fmt::Write;\n";
    let cases = [
        (format!("{w}fn f(mut s: String, t: String) {{ let _ = write!(s, \"{{}} {{}}\", t, {{ s.push('a'); 1 }}); }}\n"), Some((2, TWICE))),
        (format!("{w}fn f(mut s: String) {{ let _ = write!(s, \"{{}}\", s); }}\n"), Some((2, SHARED))),
        (format!("{w}fn f(mut s: String) {{ let r = &s; let _ = write!(s, \"x\"); let _ = r.len(); }}\n"), Some((2, SHARED))),
        (format!("{w}fn f(mut a: [String; 2]) {{ let _ = write!(a[0], \"{{}}\", a[1]); }}\n"), Some((2, ELEM))),
        (format!("{w}fn f(v: &mut Vec<String>) {{ let _ = write!(v[0], \"{{}}\", v.len()); }}\n"), Some((2, USE))),
        (format!("{w}fn f(mut s: String) {{ let _ = write!(s, \"{{}}\", s.len()); }}\n"), None),
        (format!("{w}fn f(s: &mut String, t: &str) {{ let _ = write!(s, \"{{}}{{}}\", t, s.len()); }}\n"), None),
        (format!("{w}fn f(v: &mut [String]) {{ let _ = write!(v[0], \"{{}}\", v.len()); }}\n"), None),
        (format!("{w}fn f(f: &mut std::fmt::Formatter<'_>, x: u8) -> std::fmt::Result {{ write!(f, \"{{}} {{}}\", x, f.alternate()) }}\n"), None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part125_values_reborrowed_through_mut_reference_locals() {
    // (a `break`'s value or a block's tail that reborrows through a `&mut` local (`let s = &mut t; break
    // s.as_mut_str();`) keeps what s borrows borrowed while it is used, as through a shared one (part 124). Each as
    // rustc 1.97)
    const DEAD: &str = "`t` does not live long enough";
    const USE: &str = "cannot use `t` because it was mutably borrowed";
    part118_cases(&[
        ("fn f() { let o = loop { let mut t = String::new(); let s = &mut t; break s.as_mut_str(); }; let _ = o.len(); }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = { let mut t = vec![1u8]; let s = &mut t; s.first_mut() }; let _ = o; }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = 'a: { let mut t = [1u8; 2]; let s = &mut t; break 'a &mut s[0]; }; *o = 1; }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = loop { let mut t = vec![1u8]; let s = &mut t; break s.iter_mut().next(); }; let _ = o; }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let o = loop { let mut t = (1u8, String::new()); let (_, s) = &mut t; break s.as_mut_str(); }; let _ = o.len(); }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let mut t = String::new(); let o = { let s = &mut t; s.as_mut_str() }; t.push('a'); let _ = o.len(); }\n", Some((1, USE)), Some((1, USE))),
        ("fn f() { let mut u = String::new(); let o = loop { let s = &mut u; break s.as_mut_str(); }; let _ = o.len(); }\n", None, None),
        ("fn f() { let o = loop { let mut t = vec![1u8]; let s = &mut t; break s.len(); }; let _ = o; }\n", None, None),
        ("fn f(v: &mut Vec<u8>) -> &mut u8 { let o = loop { let s = &mut *v; break s.last_mut().unwrap(); }; o }\n", None, None),
        ("fn f(v: &mut Vec<u8>) { let o = { let s = &mut *v; s.first_mut() }; let _ = o; v.push(1); }\n", None, None),
    ]);
}

#[test]
fn part125_drains_of_vectors_behind_mut_references() {
    // (collecting or partitioning a drain ends its `&mut` borrow of the vector, of `*v` with v: `&mut Vec<T>` too: what
    // the result holds is what the elements do. A drain or an iterator still used is a borrow. Each as rustc 1.97)
    const USE: &str = "cannot use `v` because it was mutably borrowed";
    const SHARED: &str = "cannot borrow `*v` as mutable because it is also borrowed as immutable";
    part118_cases(&[
        ("fn f(v: &mut Vec<&str>) -> usize { let o: Vec<_> = v.drain(..).collect(); *v = Vec::new(); o.len() }\n", None, None),
        ("fn f(v: &mut Vec<&str>) -> usize { let (a, b): (Vec<_>, Vec<_>) = v.drain(..).partition(|s| s.len() > 1); *v = a; b.len() }\n", None, None),
        ("fn f<'a>(v: &mut Vec<&'a str>) -> Vec<&'a str> { let o = v.drain(..).collect(); *v = Vec::new(); o }\n", None, None),
        ("fn f(v: &mut Vec<&str>) -> usize { let o: Vec<&str> = v.drain(..).collect(); v.push(\"a\"); o.len() + v.len() }\n", None, None),
        ("fn f(v: &mut &mut Vec<u8>) { let o: Vec<u8> = v.drain(..).collect(); v.push(1); let _ = o; }\n", None, None),
        ("struct S<'a> { b: Vec<&'a str> }\nimpl<'a> S<'a> { fn f(&mut self) -> usize { let o: Vec<_> = self.b.drain(..).collect(); self.b = Vec::new(); o.len() } }\n", None, None),
        ("fn f(v: &mut Vec<u8>) { let d = v.drain(..); v.push(1); drop(d); }\n", Some((1, USE)), Some((1, USE))),
        ("fn f(v: &mut Vec<u8>) -> usize { let o: Vec<&u8> = v.iter().collect(); v.clear(); o.len() }\n", Some((1, SHARED)), Some((1, SHARED))),
    ]);
}

#[test]
fn part125_str_methods_of_strings_hold_their_borrow() {
    // (`s.trim()` of a String is `s.as_str().trim()`: a result that holds references holds the loan of s, and any str
    // method's does, as a format argument held while a later one clears s (E0502) and as a `break`'s value or a
    // block's tail (E0597). A result that holds none (`s.trim().len()`, `.to_string()`) holds nothing. Each as rustc
    // 1.97)
    const SHARED: &str = "cannot borrow `s` as mutable because it is also borrowed as immutable";
    const DEAD: &str = "`s` does not live long enough";
    part118_cases(&[
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{} {:?}\", s.trim(), s.clear()); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{} {:?}\", s.as_str().trim(), s.clear()); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{:?} {:?}\", s.split(' ').next(), s.clear()); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{} {:?}\", s.trim_start(), s.clear()); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{:?} {:?}\", s.strip_prefix(' '), s.clear()); }\n", Some((1, SHARED)), Some((1, SHARED))),
        ("fn f() { let o = loop { let s = String::from(\" a \"); break s.as_str().trim(); }; let _ = o; }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let ws: Vec<&str> = { let s = String::from(\"a b\"); s.split(' ').collect() }; let _ = ws; }\n", Some((1, DEAD)), Some((1, DEAD))),
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{} {}\", s.trim(), s.len()); }\n", None, None),
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{} {:?}\", s.trim().to_string(), s.clear()); }\n", None, None),
        ("fn f() { let mut s = String::from(\" a \"); println!(\"{} {}\", s.trim().len(), { s.clear(); 0 }); }\n", None, None),
        ("fn f() { let o = loop { let s = String::from(\" a \"); break s.trim().len(); }; let _ = o; }\n", None, None),
        ("fn f() { let ws: Vec<String> = { let s = String::from(\"a b\"); s.split(' ').map(|w| w.to_string()).collect() }; let _ = ws; }\n", None, None),
        ("fn f(input: &str) { let first = loop { let line = input.trim(); break line.split(',').next(); }; let _ = first; }\n", None, None),
        // (`parse`'s value is made from the str, not a borrow of it)
        ("struct P<T>(T);\nimpl std::str::FromStr for P<&'static str> { type Err = (); fn from_str(_: &str) -> Result<Self, Self::Err> { Ok(P(\"ok\")) } }\nfn f() -> Result<P<&'static str>, ()> { let s = String::from(\"input\"); s.parse::<P<&'static str>>() }\n", None, None),
        ("struct P<T>(T);\nimpl std::str::FromStr for P<&'static str> { type Err = (); fn from_str(_: &str) -> Result<Self, Self::Err> { Ok(P(\"ok\")) } }\nfn f() -> Result<P<&'static str>, ()> { let s = String::from(\"input\"); s.as_str().parse::<P<&'static str>>() }\n", None, None),
        // (a str method of a String in a program that formats nothing: its `as_str`)
        ("fn f() { let s = String::new(); let _ = s.trim(); let _ = s.split(',').count(); let _ = s.contains(\"a\"); }\n", None, None),
    ]);
}

#[test]
fn part125_write_into_a_writer_through_deref() {
    // (`write!(d, ..)` is `d.write_fmt(..)`, whose method call derefs d to what writes: a `RefMut<String>`, a
    // `MutexGuard<String>`, a `Box<String>`, a type of the program's with `DerefMut<Target = String>`, through a `&mut`
    // too. A Box that is not `mut` is E0596. Each as rustc 1.97)
    const NOT_MUT: &str = "as `b` is not declared as mutable";
    let w = "use std::fmt::Write;\n";
    let g = "struct G(String);\nimpl std::ops::Deref for G { type Target = String; fn deref(&self) -> &String { &self.0 } }\nimpl std::ops::DerefMut for G { fn deref_mut(&mut self) -> &mut String { &mut self.0 } }\n";
    let cases = [
        (format!("{w}fn f(c: &std::cell::RefCell<String>, n: u8) {{ let _ = write!(c.borrow_mut(), \"{{}}\", n); }}\n"), None),
        (format!("{w}fn f(c: &std::cell::RefCell<String>) {{ let _ = write!(c.borrow_mut(), \"{{}}\", c.borrow().len()); }}\n"), None),
        (format!("{w}fn f(m: &std::sync::Mutex<String>) {{ let _ = write!(m.lock().unwrap(), \"x\"); }}\n"), None),
        (format!("{w}fn f(mut b: Box<String>) -> String {{ let _ = write!(b, \"{{}}\", 1); *b }}\n"), None),
        (format!("{w}fn f(b: &mut Box<String>) {{ let _ = write!(b, \"{{}}\", 1); }}\n"), None),
        (format!("{w}fn f(c: &std::cell::RefCell<String>) {{ let mut g = c.borrow_mut(); let _ = write!(&mut g, \"x\"); let _ = write!(g, \"y\"); }}\n"), None),
        (format!("{w}{g}fn f(mut g: G) -> String {{ let _ = writeln!(g, \"x\"); g.0 }}\n"), None),
        (format!("{w}fn f() {{ let b = Box::new(String::new()); let _ = write!(b, \"{{}}\", 1); }}\n"), Some((2, NOT_MUT))),
        // (the deref is borrowed while the arguments are evaluated: a Box's two-phase (reads are accepted), an
        // overloaded `deref_mut`'s before them (E0505 / E0506 / E0499 / E0502 in rustc, at the same line). A move
        // among the arguments conflicts with the reservation (E0505 at the move, part 126))
        (format!("{w}fn f(mut b: Box<String>) {{ let _ = write!(b, \"{{}}\", {{ drop(b); 1 }}); }}\n"), Some((2, "cannot move out of `b` because it is borrowed"))),
        (format!("{w}fn f(b: &mut Box<String>) {{ let _ = write!(b, \"{{}}\", {{ *b = Box::new(String::new()); 1 }}); }}\n"), Some((2, "cannot assign to `*b` because it is borrowed"))),
        (format!("{w}fn f(mut b: Box<String>) {{ let _ = write!(b, \"{{}}\", {{ b.push('a'); 1 }}); }}\n"), Some((2, "cannot borrow `*b` as mutable more than once at a time"))),
        (format!("{w}fn f(mut b: Box<String>) {{ let _ = write!(b, \"{{}} {{}}\", b, 1); }}\n"), Some((2, "cannot borrow `*b` as mutable because it is also borrowed as immutable"))),
        (format!("{w}fn f(mut b: Box<String>) {{ let _ = write!(b, \"{{}}\", b.len()); }}\n"), None),
        (format!("{w}fn f(b: &mut Box<String>) {{ let _ = write!(b, \"{{}}\", b.len()); }}\n"), None),
        (format!("{w}{g}fn f(mut g: G) {{ let _ = write!(g, \"{{}}\", g.0.len()); }}\n"), Some((5, "cannot use `g.0` because it was mutably borrowed"))),
        (format!("{w}{g}fn f(mut g: G) {{ let _ = write!(g, \"{{}}\", {{ drop(g); 1 }}); }}\n"), Some((5, "cannot use `g` because it was mutably borrowed"))),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part126_write_into_boxed_trait_objects() {
    // (`write!(b, ..)` of a `Box<dyn io::Write>` or a `Box<dyn fmt::Write>`, through a `&mut` too, writes through the
    // object: a two-phase borrow of b, reserved while the arguments are evaluated. A Box that is not `mut` is E0596 at
    // the write. Each as rustc 1.97)
    const NOT_MUT: &str = "as `b` is not declared as mutable";
    let io = "use std::io::Write;\n";
    let fw = "use std::fmt::Write;\n";
    let cases = [
        (format!("{io}fn f(mut b: Box<dyn Write>) {{ let _ = write!(b, \"{{}}\", 1); }}\n"), None),
        (format!("{io}fn f(b: &mut Box<dyn Write>) {{ let _ = writeln!(b, \"{{}}\", 1); }}\n"), None),
        (format!("{io}fn f(mut b: Box<dyn Write + Send>) {{ let _ = write!(b, \"{{}}\", 1); }}\n"), None),
        (format!("{fw}fn f(mut b: Box<dyn Write>) {{ let _ = write!(b, \"x\"); }}\n"), None),
        (format!("{fw}fn f(s: &mut String) {{ let mut b: Box<dyn Write + '_> = Box::new(s); let _ = write!(b, \"x\"); }}\n"), None),
        (format!("{fw}fn f(b: &mut Box<dyn Write>, n: usize) {{ let _ = write!(b, \"{{}}\", n); let _ = b.write_str(\"x\"); }}\n"), None),
        (format!("{io}fn f(mut b: Box<dyn Write>) {{ let _ = write!(b, \"{{}}\", {{ b.flush().unwrap(); 1 }}); }}\n"), Some((2, "as mutable more than once at a time"))),
        (format!("{io}fn f(b: &mut Box<dyn Write>) {{ let _ = write!(b, \"{{}}\", {{ b.flush().unwrap(); 1 }}); }}\n"), Some((2, "as mutable more than once at a time"))),
        (format!("{io}fn f() {{\n    let b: Box<dyn Write> = Box::new(std::io::sink());\n    let _ = write!(b, \"x\");\n}}\n"), Some((4, NOT_MUT))),
        (format!("{io}fn f(mut b: Box<dyn Write>) {{\n    let c = &b;\n    let _ = write!(b, \"x\");\n    let _ = c;\n}}\n"), Some((4, "cannot borrow `b` as mutable because it is also borrowed as immutable"))),
        (format!("{io}fn f(mut b: Box<dyn Write>) {{\n    let _ = write!(b, \"{{}}\",\n        {{ drop(b); 1 }});\n}}\n"), Some((4, "cannot move out of `b` because it is borrowed"))),
        (format!("{io}fn f(mut b: Box<dyn Write>) {{\n    let _ = write!(b, \"{{}}\",\n        {{ b = Box::new(std::io::sink()); 1 }});\n}}\n"), Some((4, "cannot assign to `b` because it is borrowed"))),
        // (through a `&`: E0596 at the destination, as rustc's `&mut *r` of the call)
        (format!("{io}fn f(b: &Box<dyn Write>) {{\n    let _ = write!(b, \"x\");\n}}\n"), Some((3, "cannot borrow `*b` as mutable"))),
        (format!("{io}fn f(mut b: Box<dyn Write>) {{\n    let r = &mut b;\n    let rr = &r;\n    let _ = write!(rr, \"x\");\n}}\n"), Some((5, "cannot borrow `**rr` as mutable"))),
        (format!("{io}fn f(mut b: Box<dyn Write>) {{ let mut r = &mut b; let rr = &mut r; let _ = write!(rr, \"x\"); }}\n"), None),
        // (`write!(&mut b, ..)`: the `&mut` borrow, held for the arguments: a move among them is an error at the move
        // (E0505 in rustc))
        (format!("{io}fn f(mut b: Box<dyn Write>) {{ let _ = write!(&mut b, \"{{}}\", 1); let _ = write!(&mut b, \"x\"); }}\n"), None),
        (format!("{io}fn f(mut b: Box<dyn Write>) {{\n    let _ = write!(&mut b, \"{{}}\",\n        {{ drop(b); 1 }});\n}}\n"), Some((4, "`b` because it"))),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part126_moves_among_the_arguments_of_two_phase_borrows() {
    // (a move of the place a two-phase borrow reserves, among the arguments (a `&mut self` method's receiver,
    // write!'s destination, a compound assignment's left side), conflicts with the reservation: E0505 at the move, not
    // a use of a moved value where the borrow is taken. A move before the call is E0382 at the call. Each as rustc 1.97)
    const MOVE: &str = "cannot move out of `b` because it is borrowed";
    const MOVED: &str = "of moved value: `b`";
    part118_cases(&[
        ("fn f() {\n    let mut b = vec![1u8];\n    b.extend_from_slice(\n        { drop(b); &[1] });\n}\n", Some((4, MOVE)), Some((4, MOVE))),
        ("use std::fmt::Write;\nfn f(mut b: String) {\n    let _ = write!(b, \"{}\",\n        { drop(b); 1 });\n}\n", Some((4, MOVE)), Some((4, MOVE))),
        ("fn f(mut b: Vec<u8>, c: bool) {\n    b.extend_from_slice(\n        if c { drop(b); &[1] } else { &[2] });\n}\n", Some((3, MOVE)), Some((3, MOVE))),
        ("fn f(mut b: String) {\n    b +=\n        { drop(b); \"a\" };\n}\n", Some((3, MOVE)), Some((3, MOVE))),
        ("fn f(mut a: String, b: String) {\n    a.clone_from(\n        { drop(a); &b });\n}\n", Some((3, "cannot move out of `a` because it is borrowed")), Some((3, "cannot move out of `a` because it is borrowed"))),
        ("fn f(mut b: Vec<u8>) {\n    drop(b);\n    b.push(1);\n}\n", Some((3, MOVED)), Some((3, MOVED))),
        ("fn f(mut b: Vec<u8>) {\n    drop(b);\n    b.extend_from_slice(\n        &[{ 1 }]);\n}\n", Some((3, MOVED)), Some((3, MOVED))),
        ("use std::fmt::Write;\nfn f(mut b: String) {\n    drop(b);\n    let _ = write!(b, \"x\");\n}\n", Some((4, MOVED)), Some((4, MOVED))),
        ("fn f(mut b: Vec<u8>) {\n    loop {\n        b.push(1);\n        drop(b);\n    }\n}\n", Some((3, MOVED)), Some((3, MOVED))),
        ("fn f(mut b: Vec<u8>) {\n    b.push(\n        { let n = b.len(); n as u8 });\n}\n", None, None),
    ]);
}

#[test]
fn part126_mut_ref_destinations_held_for_the_arguments() {
    // (`write!(&mut s, ..)` is `(&mut s).write_fmt(..)`: the `&mut` borrow of s is made before the arguments and held
    // while they are evaluated, as an overloaded `deref_mut`'s. A move, a use or a write of s among them is an error
    // at its line (E0505 / E0502 / E0506 in rustc 1.97). On main they were accepted, the write then going through
    // a String that was dropped)
    const HELD: &str = "`s` because it";
    let fw = "use std::fmt::Write;\n";
    let io = "use std::io::Write;\n";
    let cases = [
        (format!("{fw}fn f(mut s: String) -> String {{\n    let _ = write!(&mut s, \"{{}}\",\n        {{ drop(s); 1 }});\n    String::new()\n}}\n"), Some((4, HELD))),
        (format!("{fw}fn f(mut s: String) {{\n    let _ = write!(&mut s, \"{{}}\",\n        s.len());\n}}\n"), Some((4, HELD))),
        (format!("{fw}fn f(mut s: String) {{\n    let _ = write!(&mut s, \"{{}}\",\n        {{ s = String::new(); 1 }});\n}}\n"), Some((4, HELD))),
        (format!("{io}fn f(mut v: Vec<u8>) {{\n    let _ = write!(&mut v, \"{{}}\",\n        {{ drop(v); 1 }});\n}}\n"), Some((4, "`v` because it"))),
        (format!("{fw}fn f(mut s: String, t: &str) -> String {{ let n = s.len(); let _ = write!(&mut s, \"{{}}{{}}\", n, t.len()); s }}\n"), None),
        (format!("{fw}fn f(mut s: String) -> String {{ for i in 0..3 {{ let _ = write!(&mut s, \"{{}}\", i); }} s }}\n"), None),
    ];
    let cases: Vec<(&str, Option<(usize, &str)>, Option<(usize, &str)>)> = cases.iter().map(|(s, e)| (s.as_str(), *e, *e)).collect();
    part118_cases(&cases);
}

#[test]
fn part127_clone_through_deref() {
    // (`w.clone()` on a type that is not Clone but derefs to one (an own Deref impl, a LazyLock / LazyCell) is the
    // target's clone through autoderef; with a target that is not Clone either it is E0599 at the call. As rustc 1.97)
    part118_cases(&[
        ("use std::ops::Deref;\nstruct W(String);\nimpl Deref for W { type Target = String; fn deref(&self) -> &String { &self.0 } }\nfn f(w: W) -> String { w.clone() }\n", None, None),
        ("use std::sync::LazyLock;\nstatic V: LazyLock<Vec<String>> = LazyLock::new(|| vec![String::new()]);\nfn f() -> Vec<String> { V.clone() }\n", None, None),
        ("use std::ops::Deref;\nstruct N;\nstruct W(N);\nimpl Deref for W { type Target = N; fn deref(&self) -> &N { &self.0 } }\nfn f(w: W) { let _ = w.clone(); }\n", Some((5, "no method named `clone`")), Some((5, "no method named `clone`"))),
        // (through two Deref steps, to the first that has a clone: `(**w).clone()`; with none, E0599 at the call)
        ("use std::ops::Deref;\nstruct U(String);\nimpl Deref for U { type Target = String; fn deref(&self) -> &String { &self.0 } }\nstruct W(U);\nimpl Deref for W { type Target = U; fn deref(&self) -> &U { &self.0 } }\nfn f(w: W) -> String { w.clone() }\n", None, None),
        ("use std::ops::Deref;\nstruct N;\nstruct U(N);\nimpl Deref for U { type Target = N; fn deref(&self) -> &N { &self.0 } }\nstruct W(U);\nimpl Deref for W { type Target = U; fn deref(&self) -> &U { &self.0 } }\nfn f(w: W) {\n    let _ = w.clone();\n}\n", Some((8, "no method named `clone`")), Some((8, "no method named `clone`"))),
    ]);
}

#[test]
fn part127_for_loops_over_iterator_references() {
    // (`for x in &mut it` loops over the iterator itself; `for x in &it` is E0277 (`&I` is not an iterator); a map
    // is looped over by value, and a `for` over a captured Vec moves it out of an `Fn` closure (E0507). As rustc 1.97)
    part118_cases(&[
        ("fn f(v: Vec<u8>) -> u32 { let mut n = 0; for x in &mut v.iter() { n += *x as u32; } n }\n", None, None),
        ("fn f(v: Vec<u8>) {\n    for _ in &v.iter().enumerate() {}\n}\n", Some((2, "is not an iterator")), Some((2, "is not an iterator"))),
        ("use std::collections::HashMap;\nfn f(m: HashMap<u8, u8>) -> u32 { let mut n = 0; for (k, v) in m { n += (k + v) as u32; } n }\n", None, None),
        ("fn f(v: Vec<u8>) { v.into_iter(); }\n", None, None),
        ("fn call<F: Fn()>(f: F) { f() }\nfn f(v: Vec<u8>) {\n    call(move || for _ in v {});\n}\n", Some((3, "cannot move out of `v`")), Some((3, "cannot move out of `v`"))),
    ]);
}

#[test]
fn part127_adapters_on_iterator_typed_values_and_io_prelude() {
    // (an adapter on a value typed as an iterator (vec::IntoIter, Chars, Range) without an `.iter()` in the source, and
    // the traits that `use std::io::prelude::*` brings. Each accepted by rustc 1.97)
    part118_cases(&[
        ("use std::vec::IntoIter;\nfn f(it: &mut IntoIter<u8>) -> Vec<u8> { it.take_while(|&x| x < 3).collect() }\n", None, None),
        ("fn f(it: std::str::Chars) -> usize { it.skip(1).count() }\n", None, None),
        ("fn f(it: std::ops::Range<u8>) -> u32 { it.map(|x| x as u32).sum() }\n", None, None),
        ("use std::io::prelude::*;\nfn f(mut r: std::fs::File) -> String { let mut s = String::new(); r.read_to_string(&mut s).unwrap(); s }\n", None, None),
        ("use std::io::prelude::*;\nfn f(w: &mut Vec<u8>) { w.write_all(b\"x\").unwrap(); }\n", None, None),
    ]);
}

#[test]
fn part127_try_into_strings() {
    // (`x.try_into()` into its own type is the reflexive `Ok(x)`, `"a".try_into()` into a String is
    // `Ok("a".to_owned())`; compared with a String, the target is ambiguous (E0283). As rustc 1.97)
    part118_cases(&[
        ("use std::convert::TryInto;\nfn f(s: String) -> String { s.try_into().unwrap() }\n", None, None),
        ("use std::convert::TryInto;\nfn f() -> String { \"a\".try_into().unwrap() }\n", None, None),
        ("use std::convert::TryInto;\nfn f() -> Result<String, std::convert::Infallible> { let r: Result<String, _> = \"b\".try_into(); r }\n", None, None),
        ("use std::convert::TryInto;\nfn f() -> String {\n    match \"_\".try_into() { Ok(a) => a, Err(_) => \"\".into() }\n}\n", None, None),
        ("use std::convert::TryInto;\nfn f(s: String) {\n    if s == \"a\".try_into().unwrap() {}\n}\n", Some((3, "type annotations needed")), Some((3, "type annotations needed"))),
        ("fn f(s: String) {\n    if s == \"a\".into() {}\n}\n", Some((2, "type annotations needed")), Some((2, "type annotations needed"))),
    ]);
}

#[test]
fn part127_errors_in_local_macro_expansions() {
    // (an error on a token of a local `macro_rules!` body is at the body; on an argument's token (an `expr`
    // fragment, an unresolved name, a method's name) at the call. A moved `ident` fragment is at the body's use,
    // a moved `expr` fragment at the argument. Each as rustc 1.97)
    part118_cases(&[
        ("macro_rules! m {\n    ($e:expr) => { let _x: u8 = $e.len(); };\n}\nfn f(s: &str) {\n    m!(s);\n}\n", Some((2, "mismatched types")), Some((2, "mismatched types"))),
        ("macro_rules! m {\n    ($e:expr) => { let _x = $e; };\n}\nfn f() {\n    m!(nope);\n}\n", Some((5, "cannot find value `nope`")), Some((5, "cannot find value `nope`"))),
        ("macro_rules! m {\n    () => { let _x = nope; };\n}\nfn f() {\n    m!();\n}\n", Some((2, "cannot find value `nope`")), Some((2, "cannot find value `nope`"))),
        ("struct S;\nmacro_rules! m {\n    ($a:expr) => { let _ = $a + 1; };\n}\nfn f(s: S) {\n    m!(s);\n}\n", Some((3, "cannot add")), Some((3, "cannot add"))),
        ("macro_rules! m {\n    ($e:expr) => {{ let a = $e; let b = $e; (a, b) }};\n}\nfn f(s: String) {\n    let _ = m!(s);\n}\n", Some((5, "use of moved value")), Some((5, "use of moved value"))),
        ("macro_rules! m {\n    ($e:expr, $id:ident) => { $e.$id() };\n}\nfn f(s: u8) {\n    m!(s, nope);\n}\n", Some((5, "`nope`")), Some((5, "`nope`"))),
        ("macro_rules! m {\n    ($e:ident) => { drop($e); drop($e); };\n}\nfn f(s: String) {\n    m!(s);\n}\n", Some((2, "use of moved value")), Some((2, "use of moved value"))),
        ("macro_rules! m {\n    ($e:expr) => { let _x: usize = $e.len(); };\n}\nfn f(s: &str) {\n    m!(s);\n}\n", None, None),
        ("macro_rules! m {\n    ($e:expr) => { let _x: u8 = $e; };\n}\nfn f() {\n    m!(\"a\");\n}\n", Some((5, "mismatched types")), Some((5, "mismatched types"))),
        // (a receiver's or a place's borrow check error is at the fragment itself: an `ident` fragment's at the `$x`
        // in the body, an `expr` fragment's at the argument; a by-value method's E0507 at its receiver, not its name)
        ("macro_rules! w0 {\n    ($v:ident) => {\n        $v.count()\n    };\n}\npub fn f<L: Iterator>(r: &L) -> usize {\n    w0!(r)\n}\n", Some((3, "cannot move out of")), Some((3, "cannot move out of"))),
        ("macro_rules! w0 {\n    ($v:expr) => {\n        $v.count()\n    };\n}\npub fn f<L: Iterator>(r: &L) -> usize {\n    w0!(r)\n}\n", Some((7, "cannot move out of")), Some((7, "cannot move out of"))),
        ("macro_rules! w0 {\n    ($v:expr) => {\n        $v.count()\n    };\n}\npub struct S<'a, L> {\n    it: &'a mut L,\n}\nimpl<'a, L: Iterator> S<'a, L> {\n    pub fn k(&self) -> usize {\n        w0!(self.it)\n    }\n}\n", Some((11, "cannot ")), Some((11, "cannot "))),
        ("macro_rules! p {\n    ($v:expr) => {\n        $v.push(1)\n    };\n}\npub fn f(v: &Vec<u8>) {\n    p!(v);\n}\n", Some((7, "cannot borrow")), Some((7, "cannot borrow"))),
        ("macro_rules! q {\n    ($v:ident) => {\n        $v.push(1)\n    };\n}\npub fn f(v: &Vec<u8>) {\n    q!(v);\n}\n", Some((3, "cannot borrow")), Some((3, "cannot borrow"))),
        ("macro_rules! m {\n    ($e:expr) => {{\n        let a = $e;\n        (a, $e.len())\n    }};\n}\npub fn f(s: String) {\n    let _ = m!(s);\n}\n", Some((8, "moved value")), Some((8, "moved value"))),
        ("macro_rules! m {\n    ($e:ident) => {{\n        let a = $e;\n        (a, $e.len())\n    }};\n}\npub fn f(s: String) {\n    let _ = m!(s);\n}\n", Some((4, "moved value")), Some((4, "moved value"))),
    ]);
}

#[test]
fn part127_review_cases() {
    // (the review's cases of part 127, each as rustc 1.97: a LazyLock is Sync when its closure is Send (a moved `Cell`);
    // a non-ASCII name before a `for` over a map, or in a comment, is no place to scan by byte; a trait whose name
    // starts with `Iterator` is not Iterator; `x.into()` compared with a String in a generic fn is the body's
    // `T: Into<String>`; a `for` over a shadowing local of a captured name moves the local, not the capture; the
    // `_` of a fn parameter's type is at its own line; a hoisted fn's first borrow is at its line in the macro, and a
    // `$v:expr` in a comment of the rule is not its matcher)
    part118_cases(&[
        ("use std::{cell::Cell, sync::LazyLock};\nfn needs_sync<T: Sync>(_: &T) {}\nfn f() {\n    let cell = Cell::new(7u32);\n    let lazy = LazyLock::new(move || cell.get());\n    needs_sync(&lazy);\n}\n", None, None),
        ("use std::collections::HashMap;\nfn f() {\n    let mut café: HashMap<u8, u8> = HashMap::new();\n    café.insert(1, 2);\n    for (k, v) in café {\n        let _ = (k, v);\n    }\n}\n", None, None),
        ("use std::collections::HashMap;\nfn f(m: HashMap<u8, u8>) {\n    if m.len() > 0 // café\n    {\n        let _ = m.len();\n    }\n}\n", None, None),
        ("trait IteratorLike { type Item; fn get(&mut self) -> Option<Self::Item>; }\nstruct S(u8);\nimpl Iterator for S { type Item = u8; fn next(&mut self) -> Option<u8> { None } }\nimpl IteratorLike for S { type Item = &'static u8; fn get(&mut self) -> Option<&'static u8> { None } }\nfn take<I: IteratorLike<Item = &'static u8>>(mut i: I) -> Option<&'static u8> { i.get() }\nfn f() { let _ = take(S(0)); }\n", None, None),
        ("fn cmp<T: Into<String>>(s: String, x: T) -> bool { s == x.into() }\nfn f() -> bool { cmp(String::new(), String::new()) }\n", None, None),
        ("fn call<F: Fn()>(f: F) { f() }\nfn f() {\n    let v = vec![1];\n    call(move || {\n        {\n            let v = vec![2];\n            for _ in v {}\n        }\n        for _ in v {}\n    });\n}\n", Some((9, "cannot move out of `v`")), Some((9, "cannot move out of `v`"))),
        ("fn g(x: Vec<\n_>) {}\n", Some((2, "the placeholder `_` is not allowed")), Some((2, "the placeholder `_` is not allowed"))),
        ("macro_rules! m {\n    () => {\n        fn helper() {\n            let mut v = vec![1];\n            let a = &mut v;\n            let b = &mut v;\n            a.push(1);\n            b.push(2);\n        }\n    };\n}\nfn g() {\n    m!();\n    helper();\n}\n", Some((6, "mutably borrowed (at 5:")), Some((6, "mutably borrowed (at 5:"))),
        ("macro_rules! q {\n    ($v:ident) => {\n        // $v:expr\n        $v.push(1)\n    };\n}\npub fn f(v: &Vec<u8>) {\n    q!(v);\n}\n", Some((4, "cannot borrow")), Some((4, "cannot borrow"))),
    ]);
}

#[test]
fn part127_ref_item_bounds_of_iterators_yielding_values() {
    // (`it.cloned()` / `it.copied()` need `Item = &T`: of an iterator that yields values (a Vec's into_iter, a
    // range) it is E0271 at the call; on main the first two were accepted and the third "cannot infer". As rustc 1.97)
    part118_cases(&[
        ("fn f(v: Vec<u8>) -> Vec<u8> {\n    v.into_iter()\n        .cloned()\n        .collect()\n}\n", Some((3, "to be an iterator that yields `&_`, but it yields `u8`")), Some((3, "to be an iterator that yields `&_`, but it yields `u8`"))),
        ("fn f(v: Vec<u32>) -> u32 {\n    v.into_iter().copied().sum()\n}\n", Some((2, "to be an iterator that yields `&_`, but it yields `u32`")), Some((2, "to be an iterator that yields `&_`, but it yields `u32`"))),
        ("fn f() -> Vec<i32> {\n    (0..3).cloned().collect()\n}\n", Some((2, "to be an iterator that yields `&_`")), Some((2, "to be an iterator that yields `&_`"))),
        ("fn f(v: &[u8]) -> Vec<u8> { v.iter().cloned().collect() }\n", None, None),
        ("fn f(v: &[u32]) -> u32 { v.iter().copied().sum() }\n", None, None),
    ]);
}

#[test]
fn part128_inference_failures_behind_other_errors() {
    // (rustc reports E0282/E0283 only in a body with no other type error: the fn is checked again with `!` for what
    // inference left, and an error of the rest of it is the one reported, its `!`s printed `_`. On main each was
    // "cannot infer type parameter". Lines and kinds as rustc 1.97)
    part118_cases(&[
        ("fn f() {\n    let v = Vec::new();\n    let _x: u8 = \"a\";\n    v.len();\n}\n", Some((3, "mismatched types")), Some((3, "mismatched types"))),
        ("fn f() {\n    let primes = Vec::new();\n    primes.contains(3);\n}\n", Some((3, "expected `&_`, found `i32`")), Some((3, "expected `&_`, found `i32`"))),
        ("fn f() {\n    let mut r = vec![1];\n    let mut v = Vec::new();\n    v.sort();\n    r.push(v);\n}\n", Some((5, "expected `i32`, found `Vec<_>`")), Some((5, "expected `i32`, found `Vec<_>`"))),
        ("use std::collections::HashSet;\nfn g(_: &mut HashSet<u32>) {}\nfn f() {\n    let mut v = Vec::new();\n    g(&mut v);\n}\n", Some((5, "found `&mut Vec<_>`")), Some((5, "found `&mut Vec<_>`"))),
        ("fn g<T>(_: T, _: u8, _: u8) {}\nfn f() {\n    let x = Vec::new();\n    g(x, 1);\n}\n", Some((4, "expected 3 arguments, found 2")), Some((4, "expected 3 arguments, found 2"))),
        ("fn f() {\n    let t = Err(0);\n    match t {\n        Some(_) => (),\n        None => (),\n    }\n}\n", Some((4, "mismatched types")), Some((4, "mismatched types"))),
        ("fn f() {\n    let v = Vec::new();\n    let w = v.clone();\n    let _: u8 = w;\n}\n", Some((4, "expected `u8`, found `Vec<_>`")), Some((4, "expected `u8`, found `Vec<_>`"))),
        ("fn f() {\n    let v = Vec::new();\n    let _n: u16 = v.len();\n}\n", Some((3, "expected `u16`, found `usize`")), Some((3, "expected `u16`, found `usize`"))),
        ("fn f() {\n    let x = None;\n    let _y: u8 = x.unwrap();\n    let _z: u16 = x.unwrap();\n}\n", Some((4, "expected `u16`, found `u8`")), Some((4, "expected `u16`, found `u8`"))),
        // (no other error: the inference failure itself)
        ("fn f() {\n    let v = Vec::new();\n    let _n = v.len();\n}\n", Some((2, "cannot infer type parameter")), Some((2, "cannot infer type parameter"))),
        // (a borrow check's error is not one: rustc does not borrow-check a body its type check failed in, E0283 only)
        ("fn h<T: Default>() -> T { T::default() }\nfn f() {\n    let a = h();\n    let s = String::new();\n    drop(s);\n    drop(s);\n    let _ = &a;\n}\n", Some((3, "cannot infer type parameter")), Some((3, "cannot infer type parameter"))),
        // (a call of the `!`, where rustc must know the type and reports E0282 first, in a closure's body checked in
        // place: unboxed-closures-failed-recursive-fn-2)
        ("fn f() {\n    let mut c0 = None;\n    let v = vec![1];\n    loop {\n        let c1 = || match c0.take() { Some(c) => { return c(); } None => {} };\n        c1();\n        c0 = || v;\n    }\n}\n", Some((2, "type annotations needed")), Some((2, "type annotations needed"))),
        // (nor two types one where the `!`s are any type: `Option<(!, !)>` and a `None`'s `Option<!>`)
        ("struct S<A, B>(Option<(A, B)>);\nfn f() {\n    let _s = S(None);\n}\n", Some((3, "type annotations needed")), Some((3, "type annotations needed"))),
    ]);
}

#[test]
fn part128_tuple_struct_constructors_as_struct_literal_fields() {
    // (`Bar { bar: Foo }` with `struct Foo(char, u16);`: the constructor, a fn item, as the field's value. On main
    // "cannot find value `Foo`"; a struct's, an enum's variant's field types stay types. As rustc 1.97)
    part118_cases(&[
        ("struct Foo(char, u16);\nstruct Bar<T> { bar: T, n: u8 }\nfn f() -> u16 {\n    let thing = Bar { bar: Foo, n: 1 };\n    (thing.bar)('b', 2).1 + thing.n as u16\n}\n", None, None),
        ("struct Foo(char, u16);\nstruct Bar<T> { bar: T }\nfn f() {\n    let thing = Bar { bar: Foo };\n    thing.bar.0;\n}\n", Some((5, "no field `0`")), Some((5, "no field `0`"))),
        ("struct Foo(u8);\nstruct Baz { bar: Foo }\nenum E { V { bar: Foo }, W(Foo) }\nfn f(b: Baz, e: E) -> u8 {\n    let (E::V { bar: x } | E::W(x)) = e;\n    b.bar.0 + x.0\n}\n", None, None),
        ("enum E { V { f: fn(u8) -> Foo } }\nstruct Foo(u8);\nfn g() -> E { E::V { f: Foo } }\nfn h() -> u8 { let E::V { f } = g(); f(3).0 }\n", None, None),
    ]);
}
