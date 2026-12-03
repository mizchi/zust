// An operator's impl is chosen by Self exactly: `W<*const T>`'s is not one for `W<&T>` (#682's review)
use std::ops::Sub;
trait Mark {}
impl Mark for [u8; 1] {}
struct W<T>(T);
impl<'a, T: Mark> Sub<u8> for W<&'a T> { type Output = u8; fn sub(self, r: u8) -> u8 { 1 + r } }
impl<T> Sub<u8> for W<*const T> { type Output = u16; fn sub(self, _r: u8) -> u16 { 2 } }
fn main() {
    let x = W(&[0u8; 1]) - 0u8;
    let y = W(&[0u8; 1] as *const [u8; 1]) - 0u8;
    println!("{} {} {}", x, y, std::mem::size_of_val(&x));
}
