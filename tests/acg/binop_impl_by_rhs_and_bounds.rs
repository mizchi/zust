// A binary operator on a struct with impls for several right operands: the impl whose self type and right operand
// take the operands' types and whose bounds hold (typenum's `impl Sub<B1> for UInt<UTerm, B1>` beside
// `impl<Ul, Bl, Ur: Unsigned> Sub<Ur> for UInt<Ul, Bl>`, where B1 is no Unsigned) (#660)
use std::ops::Sub;
pub trait Unsigned {}
pub struct B1;
pub struct UTerm;
pub struct UInt<U, B>(U, B);
impl Unsigned for UTerm {}
impl<U: Unsigned, B> Unsigned for UInt<U, B> {}
impl Sub<B1> for UInt<UTerm, B1> {
    type Output = u8;
    fn sub(self, _: B1) -> u8 {
        1
    }
}
impl<Ul: Unsigned, Bl, Ur: Unsigned> Sub<Ur> for UInt<Ul, Bl> {
    type Output = u16;
    fn sub(self, _: Ur) -> u16 {
        2
    }
}
impl<Ul: Unsigned> Sub<B1> for UInt<UInt<Ul, B1>, B1> {
    type Output = u32;
    fn sub(self, _: B1) -> u32 {
        3
    }
}
fn main() {
    let a = UInt(UTerm, B1) - B1;
    let b = UInt(UTerm, B1) - UTerm;
    let c = UInt(UInt(UTerm, B1), B1) - B1;
    let d = UInt(UInt(UTerm, B1), B1) - UInt(UTerm, B1);
    println!("{} {} {} {}", a, b, c, d);
    println!("{}", std::mem::size_of_val(&a) + std::mem::size_of_val(&b) * 10 + std::mem::size_of_val(&c) * 100 + std::mem::size_of_val(&d) * 1000);
}
