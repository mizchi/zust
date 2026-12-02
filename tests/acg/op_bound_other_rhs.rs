// An operator on a type parameter whose bound gives another right side (`A: Add<B>`), in a program that has its own
// `impl Add` too
use std::ops::{Add, Sub};
#[derive(Debug, Clone, Copy)]
struct Z(i32);
impl Add for Z { type Output = Z; fn add(self, o: Z) -> Z { Z(self.0 + o.0) } }
struct W<U> { m: U }
struct V<U> { m: U }
impl<A: Add<B>, B> Add<W<B>> for V<A> { type Output = W<A::Output>; fn add(self, b: W<B>) -> Self::Output { W { m: self.m + b.m } } }
fn diff<A, B>(a: A, b: B) -> <A as Sub<B>>::Output where A: Sub<B> { a - b }
#[derive(Debug)] struct Meters(f64);
#[derive(Debug)] struct Feet(f64);
impl Sub<Feet> for Meters { type Output = Meters; fn sub(self, f: Feet) -> Meters { Meters(self.0 - f.0 * 0.3048) } }
impl Add<Feet> for Meters { type Output = Meters; fn add(self, f: Feet) -> Meters { Meters(self.0 + f.0 * 0.3048) } }
fn main() {
    let w = V { m: Meters(1.0) } + W { m: Feet(10.0) };
    println!("{:?}", w.m);
    println!("{:?}", diff(Meters(10.0), Feet(1.0)));
    println!("{:?}", Z(1) + Z(2));
}
