// A trait method taking `self` is found at the receiver's by-value step, before an inherent `&self` method of the
// same name at the autoref step (num-bigint's `Pow<u8> for BigUint` beside `BigUint::pow(&self, u32)`, issue 898).
// At a reference's by-value step the inherent `&self` method comes before `impl Pow<u8> for &Big`'s, and the path
// call `Pow::pow(&b, ..)` is the impl for `&Big`, Self being the argument's type
trait Pow<Rhs> {
    type Output;
    fn pow(self, rhs: Rhs) -> Self::Output;
}
struct Big(u64);
impl Big {
    fn pow(&self, rhs: u32) -> Big { Big(self.0 * 1000 + rhs as u64) }
}
impl Pow<u8> for Big {
    type Output = Big;
    fn pow(self, rhs: u8) -> Big { Big(self.0 + rhs as u64) }
}
impl<'a> Pow<u8> for &'a Big {
    type Output = Big;
    fn pow(self, rhs: u8) -> Big { Big(self.0 * 10 + rhs as u64) }
}
fn pow_small(base: Big, rhs: u8) -> Big { base.pow(rhs) }
fn main() {
    let b = Big(2);
    println!("{}", pow_small(Big(1), 3).0);
    println!("{}", (&b).pow(3u32).0);
    println!("{}", Big(7).pow(4u8).0);
    let r = &b;
    println!("{}", r.pow(9).0);
    println!("{}", Pow::pow(&b, 1u8).0);
    println!("{}", Pow::pow(r, 4u8).0);
    println!("{}", <&Big as Pow<u8>>::pow(&b, 5u8).0);
    println!("{}", Pow::pow(Big(4), 1u8).0);
}
