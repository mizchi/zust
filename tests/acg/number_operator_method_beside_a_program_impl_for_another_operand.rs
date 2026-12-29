// An operator trait's method on a number whose program impls take another right operand, `impl Mul<Big> for u32` or
// `impl<O> Mul<F32<O>> for f32` (num-bigint's, zerocopy's): at a right operand of the number's own type, or an
// unsuffixed literal of its kind, the method is std's impl for the number, the operator, as rustc picks the impl by
// the operand (image's `src.as_().mul(coeff)` in a generic fn instantiated with f32 and u32); and the operator at an
// operand the generic impl takes, `2.0f32 * F32::<BE>(..)`, is that impl's
use std::marker::PhantomData;
use std::ops::{Add, Mul, Shl, Sub};
#[derive(Clone, Copy, Debug)]
pub struct F32<O>(f32, PhantomData<O>);
#[derive(Clone, Copy, Debug)]
pub struct BE;
impl<O> Mul<F32<O>> for f32 {
    type Output = F32<O>;
    fn mul(self, r: F32<O>) -> F32<O> { F32(self * r.0, PhantomData) }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Big(u64);
impl Mul<Big> for u32 {
    type Output = Big;
    fn mul(self, r: Big) -> Big { Big(self as u64 * r.0) }
}
impl Add<Big> for u32 {
    type Output = Big;
    fn add(self, r: Big) -> Big { Big(self as u64 + r.0) }
}
impl Sub<Big> for i64 {
    type Output = Big;
    fn sub(self, r: Big) -> Big { Big(self as u64 - r.0) }
}
impl Shl<Big> for u32 {
    type Output = Big;
    fn shl(self, r: Big) -> Big { Big((self as u64) << r.0) }
}
fn scale<F: Copy + Mul<F, Output = F>>(xs: &mut [F], c: F) {
    for x in xs.iter_mut() {
        *x = x.mul(c);
    }
}
fn main() {
    let mut a = [1.5f32, 0.0, 2.0];
    scale(&mut a, 2.0);
    let mut b = [3u32, 4, 0];
    scale(&mut b, 5);
    let n = 3u32;
    let w = 2.5f32;
    let mut v = 2.5f32;
    let r = &mut v;
    *r = r.mul(4.0);
    println!("{a:?} {b:?} {} {} {} {} {v}", n.mul(5), n.add(n), w.mul(2.0), (&n).mul(&n));
    println!("{} {} {}", 9i64.sub(4), n.shl(2u8), n.shl(1));
    println!("{:?} {:?} {} {:?}", n.mul(Big(7)), 2u32 * Big(7), (2.0f32 * F32::<BE>(3.0, PhantomData)).0, 5i64 - Big(2));
}
