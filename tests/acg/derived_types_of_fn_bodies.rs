// types of fn bodies with derives, on one line with their attributes too, and of one name in several bodies
#![allow(warnings)]
mod a {
mod m { #[derive(Debug)] struct S; pub fn f() { #[derive(Debug)] struct S { a: i32 } println!("{:?}", S { a: 1 }); } pub fn g() { println!("{:?}", S); } }
mod n { pub fn f() { #[derive(Debug)] struct S { a: i32 } println!("{:?}", S { a: 1 }); } }
pub fn main() { m::f(); m::g(); n::f(); }
}
mod b {
mod m { pub fn f() {
#[derive(Debug)] struct S { a: i32 } println!("{:?}", S { a: 1 }); } }
mod n { pub fn f() {
#[derive(Debug)] struct S { a: i32 } println!("{:?}", S { a: 1 }); } }
pub fn main() { m::f(); n::f(); }
}
mod c {
fn f() { #[derive(Debug)] struct S { a: i32 } println!("{:?}", S { a: 1 }); }
fn g() { #[derive(Debug)] struct S(u8); #[derive(Debug)] enum E { A, B(S) } println!("{:?} {:?} {:?}", S(1), E::A, E::B(S(2))); }
pub fn main() { f(); g(); { #[derive(Debug)] struct S; println!("{:?}", S); } }
}
mod f2 {
pub fn main() {
    #[derive(Debug)] struct S { a: i32 }
    println!("{:?}", S { a: 3 });
}
}
mod f5 {
pub fn main() {
    println!("x");
    #[derive(Debug)] struct S { a: i32 }
    println!("{:?}", S { a: 3 });
}
}
mod g3 {
mod m {
    pub fn f() {
        #[derive(Debug)] struct S { a: i32 }
        println!("{:?}", S { a: 3 });
    }
}
pub fn main() { m::f(); }
}
mod a1 {
use std::fmt; use std::any::type_name;
fn f() { #[derive(Debug, Clone, PartialEq, Default)] struct Conf { name: String, n: Option<u8> } impl Conf { fn new() -> Self { Conf { name: "a".into(), n: Some(1) } } } let c = Conf::new(); println!("{c:?} {:#?} {}", Conf::default(), c == c.clone()); println!("{}", type_name::<Conf>().rsplit("::").next().unwrap()); }
fn g() { #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)] enum Conf { A, B { x: i32 }, C(u8, u8) } let v = [Conf::A, Conf::B { x: 1 }, Conf::C(1, 2)]; println!("{v:?} {:?}", v.iter().max()); println!("{}", type_name::<Conf>().rsplit("::").next().unwrap()); }
pub fn main() { f(); g(); }
}
mod a2 {
pub fn main() {
    #[derive(Debug)] struct A(i32);
    #[derive(Debug)] struct B<T> { a: T }
    impl A { fn get(&self) -> i32 { self.0 } }
    #[inline] fn h(x: i32) -> i32 { x + 1 }
    #[allow(dead_code)] const K: i32 = 3;
    #[allow(dead_code)] static Z: i32 = 4;
    #[allow(dead_code)] type T = B<A>;
    #[allow(dead_code)] trait Tr { fn t(&self) -> i32 { 9 } }
    impl Tr for A {}
    #[derive(Debug)] #[repr(u8)] enum E { X = 3 }
    let b: T = B { a: A(h(K) + Z) };
    println!("{:?} {} {} {:?} {}", b, b.a.get(), b.a.t(), E::X, E::X as u8);
}
}
mod a3 {
mod m { pub fn f() -> impl std::fmt::Debug {
        #[derive(Debug)] struct S { a: i32 }
        S { a: 1 }
    }
    pub fn g() -> Box<dyn std::fmt::Debug> {
        #[derive(Debug)] struct S(&'static str);
        Box::new(S("x"))
    }
    #[derive(Debug)] pub struct S; }
pub fn main() { println!("{:?} {:?} {:?}", m::f(), m::g(), m::S); let c = || { #[derive(Debug)] struct S(u8); S(1) }; println!("{:?}", c()); }
}
mod a4 {
macro_rules! mk { ($n:ident) => {{ #[derive(Debug)] struct $n { v: i32 } $n { v: 1 } }} }
macro_rules! mk2 { () => {{ #[derive(Debug)] struct Tmp(i32); Tmp(2) }} }
pub fn main() { println!("{:?} {:?} {:?} {:?}", mk!(Foo), mk!(Bar), mk2!(), mk2!()); }
}
mod a5 {
fn f<T: std::fmt::Debug>(t: T) -> String {
    #[derive(Debug)] struct Wrap<'a, U> { inner: &'a U }
    format!("{:?}", Wrap { inner: &t })
}
struct Q;
impl Q { fn go(&self) -> String {
    #[derive(Debug)] struct Wrap(u8);
    format!("{:?}", Wrap(1)) } }
impl std::fmt::Display for Q { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    #[derive(Debug)] enum Wrap { P(i32) }
    write!(f, "{:?}", Wrap::P(1)) } }
pub fn main() { println!("{} {} {}", f(1), Q.go(), Q); }
}
mod a6 {
pub fn main() {
    for i in 0..2 {
        #[derive(Debug, Clone)] struct Item { i: i32 }
        let x = Item { i };
        if i == 1 { #[derive(Debug)] struct Item(char); println!("{:?}", Item('a')); }
        println!("{:?}", x.clone());
    }
    match 1 { 1 => { #[derive(Debug)] struct M; println!("{:?}", M) } _ => {} }
    let v = { #[derive(Debug, Default)] struct M { z: u8 } M::default() };
    println!("{v:?} {:?}", std::mem::size_of_val(&v));
}
}
mod a7 {
pub fn main() {
    #[derive(Debug)]
    #[allow(dead_code)] struct A { x: i32 }
    /// doc
    #[derive(Debug)] struct B;
    #[doc = "x]"] #[derive(Debug)] struct C;
    #[cfg(test)] struct D;
    #[cfg(not(test))] #[derive(Debug)] struct D;
    println!("{:?} {:?} {:?} {:?}", A { x: 1 }, B, C, D);
}
}
mod a8 {
use std::error::Error;
fn parse(s: &str) -> Result<i32, Box<dyn Error>> {
    #[derive(Debug)] struct Bad(String);
    impl std::fmt::Display for Bad { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "bad {}", self.0) } }
    impl Error for Bad {}
    s.parse::<i32>().map_err(|_| Bad(s.to_string()).into())
}
fn other() { #[derive(Debug)] struct Bad; println!("{:?}", Bad); }
pub fn main() { println!("{:?} {:?}", parse("1"), parse("x")); other(); }
}
fn main() {
    println!("-- a"); a::main();
    println!("-- b"); b::main();
    println!("-- c"); c::main();
    println!("-- f2"); f2::main();
    println!("-- f5"); f5::main();
    println!("-- g3"); g3::main();
    println!("-- a1"); a1::main();
    println!("-- a2"); a2::main();
    println!("-- a3"); a3::main();
    println!("-- a4"); a4::main();
    println!("-- a5"); a5::main();
    println!("-- a6"); a6::main();
    println!("-- a7"); a7::main();
    println!("-- a8"); a8::main();
}
