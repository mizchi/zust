// A unary operator of a struct's impl gives the impl's Output: `-&d` of `impl Neg for &F51` is an F51, which a
// reference then takes to the next operator (curve25519-dalek's `&(-&constants::EDWARDS_D) * &u1.square()`), and
// `!m` of `impl Not for Mask` is a Flags.
use std::ops::{Mul, Neg, Not, Sub};

#[derive(Clone, Copy, Debug)]
pub struct F51(i64);

pub type F = F51;

impl<'a> Mul<&'a F51> for &F51 {
    type Output = F51;
    fn mul(self, o: &'a F51) -> F51 {
        F51(self.0 * o.0)
    }
}

impl<'a> Sub<&'a F51> for &F51 {
    type Output = F51;
    fn sub(self, o: &'a F51) -> F51 {
        F51(self.0 - o.0)
    }
}

impl Neg for &F51 {
    type Output = F51;
    fn neg(self) -> F51 {
        F51(-self.0)
    }
}

impl F51 {
    fn square(&self) -> F51 {
        F51(self.0 * self.0)
    }
}

mod constants {
    use super::F;
    pub const D: F = super::F51(3);
}

#[derive(Clone, Copy, Debug)]
struct Mask(u8);

#[derive(Debug)]
struct Flags(u8);

impl Flags {
    fn count(&self) -> u32 {
        self.0.count_ones()
    }
}

impl Not for Mask {
    type Output = Flags;
    fn not(self) -> Flags {
        Flags(!self.0)
    }
}

fn main() {
    let u1 = F51(2);
    let u2_sqr = F51(5);
    let v = &(&(-&constants::D) * &u1.square()) - &u2_sqr;
    println!("{v:?}");
    let d = F51(3);
    let n = -&d;
    let w = &n * &u1;
    println!("{w:?} {:?}", (-&w).square());
    let m = Mask(0b1010_0000);
    let f = !m;
    println!("{f:?} {}", f.count());
    println!("{}", (!m).count());
}
