// Methods of one name from two traits for one type: the trait in scope gives a method call's, a path's trait its own,
// in fns of modules that import one of them.
mod a {
    pub trait A {
        fn get(&self) -> u8;
    }
    pub trait D {
        fn put(&self) -> u8 {
            5
        }
    }
}
mod b {
    pub trait B {
        fn get(&self) -> &'static str;
    }
    pub trait E {
        fn put(&self) -> &'static str {
            "e"
        }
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
impl a::D for S {}
impl b::E for S {}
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
impl b::E for T {}
impl a::D for T {}
mod c {
    use super::{
        S, T,
        a::{A, D},
    };
    pub fn f() {
        let x = crate::b::B::get(&S);
        let y = crate::b::B::get(&T);
        println!("{} {}", x.len(), y.len());
        let z = S.get();
        let w = T.get();
        println!("{} {}", z.pow(2), w.pow(2));
        let x = crate::b::E::put(&S);
        let y = crate::b::E::put(&T);
        println!("{} {}", x.len(), y.len());
        let z = S.put();
        let w = T.put();
        println!("{} {}", z.pow(2), w.pow(2));
    }
}
mod d {
    use super::{
        S, T,
        b::{B, E},
    };
    pub fn f() {
        let x = crate::a::A::get(&S);
        let y = crate::a::A::get(&T);
        println!("{} {}", x.pow(2), y.pow(2));
        let z = S.get();
        let w = T.get();
        println!("{} {}", z.len(), w.len());
        let x = crate::a::D::put(&S);
        let y = crate::a::D::put(&T);
        println!("{} {}", x.pow(2), y.pow(2));
        let z = S.put();
        let w = T.put();
        println!("{} {}", z.len(), w.len());
    }
}
fn main() {
    c::f();
    d::f();
}
