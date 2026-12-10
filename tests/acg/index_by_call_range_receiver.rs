// A method on a slice indexed by a call's range keeps the call's written target (`try_into` into `&[u8; 2]`), a mutable
// receiver through an indexed row (`aa[i][r()].copy_from_slice(..)`), and `x *= rhs(&x)` by a bound's right side
// reserves the mutable borrow as a compound assignment does
use std::ops::MulAssign;
#[derive(Debug)]
struct W(u32);
impl MulAssign<u8> for W {
    fn mul_assign(&mut self, r: u8) {
        self.0 *= r as u32;
    }
}
fn r() -> std::ops::Range<usize> {
    0..2
}
fn rhs<T>(_: &T) -> u8 {
    3
}
fn f<T: MulAssign<u8>>(mut x: T) -> T {
    x *= rhs(&x);
    x
}
fn main() {
    let a = [1u8, 2, 3];
    let x: Result<&[u8; 2], _> = a[r()].try_into();
    let mut v = vec![10, 11, 12];
    v[r()].copy_from_slice(&[7, 8]);
    let mut aa = vec![vec![10, 11], vec![20, 21]];
    let i = 1;
    aa[i][r()].copy_from_slice(&[5, 6]);
    println!("{:?} {:?} {:?} {:?}", x, f(W(5)), v, aa);
}
