// An operator's `Output` by the trait's argument: of the type's several impls, and of an impl that gives the argument
use std::ops::{Add, Mul};
struct UTerm;
struct W<T>(T);
// (the type the trait's argument is: the self type alone does not say which)
impl<U> Add<U> for UTerm {
    type Output = U;
    fn add(self, r: U) -> U {
        r
    }
}
impl<T: Add<U>, U> Add<W<U>> for W<T> {
    type Output = W<<T as Add<U>>::Output>;
    fn add(self, r: W<U>) -> Self::Output {
        W(self.0 + r.0)
    }
}
impl Mul<u8> for UTerm {
    type Output = &'static str;
    fn mul(self, _: u8) -> &'static str {
        "by u8"
    }
}
impl Mul<UTerm> for UTerm {
    type Output = u32;
    fn mul(self, _: UTerm) -> u32 {
        7
    }
}
fn add<T: Add<U>, U>(t: T, u: U) -> <T as Add<U>>::Output {
    t + u
}
fn mul<T: Mul<U>, U>(t: T, u: U) -> <T as Mul<U>>::Output {
    t * u
}
fn main() {
    println!("{}", add(UTerm, 5));
    println!("{}", add(1, 2));
    println!("{}", add(1.5, 2.0));
    let x: <UTerm as Add<i64>>::Output = UTerm + 9;
    println!("{x}");
    let w: <W<UTerm> as Add<W<&str>>>::Output = W(UTerm) + W("inner");
    println!("{}", w.0);
    println!("{}", (add(W(1), W(2))).0);
    let a: <UTerm as Mul<u8>>::Output = UTerm * 1u8;
    let b: <UTerm as Mul<UTerm>>::Output = UTerm * UTerm;
    println!("{a} {b}");
    println!("{} {}", mul(UTerm, 2u8), mul(UTerm, UTerm));
    println!("{}", mul(3, 4));
}
