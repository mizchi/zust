// A method call on a parameter is its bound's, also where the module imports another trait with a method of the name
// that the type implements.
mod a {
    pub trait A {
        fn get(&self) -> u8;
    }
}
mod b {
    pub trait B {
        fn get(&self) -> &'static str;
    }
}
struct S;
impl a::A for S {
    fn get(&self) -> u8 {
        1
    }
}
impl b::B for S {
    fn get(&self) -> &'static str {
        "b"
    }
}
struct T;
impl b::B for T {
    fn get(&self) -> &'static str {
        "tb"
    }
}
impl a::A for T {
    fn get(&self) -> u8 {
        2
    }
}
mod c {
    use super::{S, T, a::A};
    pub fn g<X: crate::b::B>(x: &X) -> usize {
        let y = x.get();
        y.len()
    }
    pub fn h<X>(x: X) -> usize
    where
        X: crate::b::B,
    {
        let y = x.get();
        y.len()
    }
    pub fn f() {
        println!("{} {} {} {}", g(&S), g(&T), h(S), h(T));
        let z = S.get();
        let w = T.get();
        println!("{} {}", z.pow(2), w.pow(2));
    }
}
mod d {
    use super::{S, T, b::B};
    pub fn g<X: crate::a::A>(x: &X) -> u8 {
        let y = x.get();
        y.pow(3)
    }
    pub fn h<X>(x: X) -> u8
    where
        X: crate::a::A,
    {
        let y = x.get();
        y.pow(3)
    }
    pub fn f() {
        println!("{} {} {} {}", g(&S), g(&T), h(S), h(T));
        let z = S.get();
        let w = T.get();
        println!("{} {}", z.len(), w.len());
    }
}
fn main() {
    c::f();
    d::f();
}
