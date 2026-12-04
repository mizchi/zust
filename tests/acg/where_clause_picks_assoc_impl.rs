use std::ops::Mul;
trait Conv<R> {
    type Out;
    fn conv(self, r: R) -> Self::Out;
}
struct A;
impl Conv<u8> for A {
    type Out = u8;
    fn conv(self, r: u8) -> u8 {
        r
    }
}
impl Conv<bool> for A {
    type Out = bool;
    fn conv(self, r: bool) -> bool {
        r
    }
}
impl Mul<u8> for A {
    type Output = u8;
    fn mul(self, r: u8) -> u8 {
        r * 2
    }
}
impl Mul<A> for A {
    type Output = &'static str;
    fn mul(self, _: A) -> &'static str {
        "squared"
    }
}
// (the where clause says which impl: R is not known here)
fn go<R>(r: R) -> <A as Conv<R>>::Out
where
    A: Conv<R>,
{
    A.conv(r)
}
fn twice<R>(r: R) -> <A as Mul<R>>::Output
where
    A: Mul<R>,
{
    A * r
}
fn main() {
    println!("{} {}", go(3u8), go(true));
    println!("{} {}", twice(4u8), twice(A));
}
