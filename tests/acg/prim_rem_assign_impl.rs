// A number's compound assignment by the program's impl, `impl RemAssign<&Big> for u32` (num-bigint's division.rs):
// `x %= &b` calls its rem_assign, on the local itself, also of a `mut self` parameter
use std::ops::{Rem, RemAssign};
#[derive(Debug, Clone)]
struct Big(u64);
impl Big { fn to_u32(&self) -> Option<u32> { u32::try_from(self.0).ok() } }
impl From<u32> for Big { fn from(x: u32) -> Big { Big(x as u64) } }
impl RemAssign<&Big> for u32 {
    fn rem_assign(&mut self, other: &Big) {
        *self = match other.to_u32() { None => *self, Some(0) => panic!("zero"), Some(v) => *self % v };
    }
}
impl RemAssign<Big> for u32 { fn rem_assign(&mut self, other: Big) { self.rem_assign(&other); } }
impl Rem<&Big> for u32 {
    type Output = Big;
    fn rem(mut self, other: &Big) -> Big { self %= other; From::from(self) }
}
impl Rem<Big> for u32 {
    type Output = Big;
    fn rem(mut self, other: Big) -> Big { self %= other; From::from(self) }
}
fn main() {
    let b = Big(7);
    let mut x = 23u32; x %= &b; x %= Big(4);
    println!("{:?} {:?} {x}", 30u32 % &b, 31u32 % Big(10));
}
