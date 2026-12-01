// (#474 review, round 1) a trait const not of Self's type beside a number-named method; a bound's supertrait's
// number-named method; a static method of the name before a receiver one; a unit `struct Wrapping`; a nested `fn len`
// beside an impl's `fn len`; an attribute before an empty braced macro call; String::drain of a temporary, once;
// to_int_unchecked of a `&f64`; 128-bit checked euclid
use std::num::Wrapping as W;
trait H { const N: u32; fn checked_mul(self, rhs: Self) -> Option<Self> where Self: Sized; }
impl H for u8 { const N: u32 = 7; fn checked_mul(self, _rhs: Self) -> Option<Self> { Some(99) } }
fn h<T: H>() -> Option<u32> { let n = T::N; n.checked_mul(2) }
trait Base { fn checked_add(self, rhs: Self) -> bool; }
trait Child: Base {}
impl Base for u16 { fn checked_add(self, rhs: Self) -> bool { self == rhs } }
impl Child for u16 {}
fn c<T: Child + Copy>(x: T) -> bool { x.checked_add(x) }
trait S2 { fn checked_neg(a: Self) -> Self; }
impl S2 for i8 { fn checked_neg(a: Self) -> Self { a } }
trait S3 { fn checked_neg(self) -> u8; }
impl S3 for i8 { fn checked_neg(self) -> u8 { 5 } }
fn s2<T: S3>(x: T) -> u8 { x.checked_neg() }
struct Wrapping;
fn unit() -> Option<Wrapping> { Some(Wrapping) }
macro_rules! e { () => {} }
fn make(n: &mut u32) -> String { *n += 1; String::from("hey") }
fn main() {
    println!("{:?} {} {}", h::<u8>(), c(3u16), s2(1i8));
    println!("{} {}", unit().is_some(), (W(250u8) + W(10)).0);
    struct L;
    impl L { fn len(&self) -> usize { 1 } }
    fn len() -> usize { 2 }
    println!("{} {}", L.len(), len());
    { #[allow(unused)] e!{} }
    let mut calls = 0;
    let s: String = make(&mut calls).drain(1..).collect();
    let r = &3.5f64;
    let i: i32 = unsafe { r.to_int_unchecked() };
    let a: i128 = std::hint::black_box(-7);
    println!("{} {} {} {:?} {:?}", s, calls, i, a.checked_div_euclid(2), a.checked_rem_euclid(2));
}
