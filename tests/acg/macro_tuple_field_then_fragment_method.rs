// A macro body's `self.0.$method(..)` (ordered-float's binary operator impls):
// the tuple field `0`, then the method the fragment names, not a float `0.`
use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, PartialEq)]
struct NotNan(f64);

macro_rules! binop {
    ($imp:ident, $method:ident) => {
        impl $imp for NotNan {
            type Output = Self;
            fn $method(self, other: Self) -> Self {
                NotNan(self.0.$method(other.0))
            }
        }
    };
}

binop! {Add, add}
binop! {Sub, sub}
binop! {Mul, mul}

macro_rules! second {
    ($t:expr, $m:ident) => {
        $t.1.$m()
    };
}

fn main() {
    let (a, b) = (NotNan(1.5), NotNan(2.0));
    println!("{:?} {:?} {:?}", a + b, a - b, a * b);
    let pair = (1u8, -3i32);
    println!("{}", second!(pair, abs));
    let x = 2.;
    println!("{}", x * 0.5);
}
