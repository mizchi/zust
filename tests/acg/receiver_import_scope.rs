mod a {
    pub trait M { fn abs(&self) -> u32; }
    impl M for u8 { fn abs(&self) -> u32 { 11 } }
    pub fn f() -> u32 { 5u8.abs() }

    pub trait ExtA { fn pick(&self) -> u8 { 1 } }
    impl<T> ExtA for T {}
    pub fn small() -> u8 { 5u8.pick() }
}
mod b {
    pub trait M { fn abs(self) -> u32; }
    impl M for u8 { fn abs(self) -> u32 { 22 } }
    pub fn g() -> u32 { 5u8.abs() }

    pub trait ExtB { fn pick(&self) -> u32 { 1000 } }
    impl<T> ExtB for T {}
}
struct S;
mod d {
    use crate::b::ExtB;
    pub fn number() -> u32 { 5u8.pick() }
    pub fn value() -> u32 { crate::S.pick() }
}
fn main() {
    println!("{} {} {} {} {}", a::f(), b::g(), a::small(), d::number(), d::value());
}
