// each operator, by its symbol, by its trait's path and by a bound, beside a method of the name
#![allow(warnings)]
mod op_add_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn add(self, o: W) -> u8 { 9 } fn add_assign(&mut self, o: W) -> u8 { 8 } }
impl Add for W { type Output = W; fn add(self, o: W) -> W { W(self.0 + o.0) } }
impl AddAssign for W { fn add_assign(&mut self, o: W) { self.0 = self.0 + o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x + W(5), Add::add(x, W(5)), <W as Add>::add(x, W(5)), std::ops::Add::add(x, W(5))); x += W(3); AddAssign::add_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Add::add)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a + b)); fn g<T: Add<Output = T>>(a: T, b: T) -> T { a + b } fn h<T: Add<Output = T>>(a: T, b: T) -> T { a.add(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_bitand_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn bitand(self, o: W) -> u8 { 9 } fn bitand_assign(&mut self, o: W) -> u8 { 8 } }
impl BitAnd for W { type Output = W; fn bitand(self, o: W) -> W { W(self.0 & o.0) } }
impl BitAndAssign for W { fn bitand_assign(&mut self, o: W) { self.0 = self.0 & o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x & W(5), BitAnd::bitand(x, W(5)), <W as BitAnd>::bitand(x, W(5)), std::ops::BitAnd::bitand(x, W(5))); x &= W(3); BitAndAssign::bitand_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(BitAnd::bitand)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a & b)); fn g<T: BitAnd<Output = T>>(a: T, b: T) -> T { a & b } fn h<T: BitAnd<Output = T>>(a: T, b: T) -> T { a.bitand(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_bitor_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn bitor(self, o: W) -> u8 { 9 } fn bitor_assign(&mut self, o: W) -> u8 { 8 } }
impl BitOr for W { type Output = W; fn bitor(self, o: W) -> W { W(self.0 | o.0) } }
impl BitOrAssign for W { fn bitor_assign(&mut self, o: W) { self.0 = self.0 | o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x | W(5), BitOr::bitor(x, W(5)), <W as BitOr>::bitor(x, W(5)), std::ops::BitOr::bitor(x, W(5))); x |= W(3); BitOrAssign::bitor_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(BitOr::bitor)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a | b)); fn g<T: BitOr<Output = T>>(a: T, b: T) -> T { a | b } fn h<T: BitOr<Output = T>>(a: T, b: T) -> T { a.bitor(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_bitxor_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn bitxor(self, o: W) -> u8 { 9 } fn bitxor_assign(&mut self, o: W) -> u8 { 8 } }
impl BitXor for W { type Output = W; fn bitxor(self, o: W) -> W { W(self.0 ^ o.0) } }
impl BitXorAssign for W { fn bitxor_assign(&mut self, o: W) { self.0 = self.0 ^ o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x ^ W(5), BitXor::bitxor(x, W(5)), <W as BitXor>::bitxor(x, W(5)), std::ops::BitXor::bitxor(x, W(5))); x ^= W(3); BitXorAssign::bitxor_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(BitXor::bitxor)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a ^ b)); fn g<T: BitXor<Output = T>>(a: T, b: T) -> T { a ^ b } fn h<T: BitXor<Output = T>>(a: T, b: T) -> T { a.bitxor(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_div_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn div(self, o: W) -> u8 { 9 } fn div_assign(&mut self, o: W) -> u8 { 8 } }
impl Div for W { type Output = W; fn div(self, o: W) -> W { W(self.0 / o.0) } }
impl DivAssign for W { fn div_assign(&mut self, o: W) { self.0 = self.0 / o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x / W(5), Div::div(x, W(5)), <W as Div>::div(x, W(5)), std::ops::Div::div(x, W(5))); x /= W(3); DivAssign::div_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Div::div)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a / b)); fn g<T: Div<Output = T>>(a: T, b: T) -> T { a / b } fn h<T: Div<Output = T>>(a: T, b: T) -> T { a.div(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_mul_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn mul(self, o: W) -> u8 { 9 } fn mul_assign(&mut self, o: W) -> u8 { 8 } }
impl Mul for W { type Output = W; fn mul(self, o: W) -> W { W(self.0 * o.0) } }
impl MulAssign for W { fn mul_assign(&mut self, o: W) { self.0 = self.0 * o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x * W(5), Mul::mul(x, W(5)), <W as Mul>::mul(x, W(5)), std::ops::Mul::mul(x, W(5))); x *= W(3); MulAssign::mul_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Mul::mul)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a * b)); fn g<T: Mul<Output = T>>(a: T, b: T) -> T { a * b } fn h<T: Mul<Output = T>>(a: T, b: T) -> T { a.mul(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_neg_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn neg(self) -> u8 { 9 } }
impl Neg for W { type Output = W; fn neg(self) -> W { W(-self.0) } }
pub fn main() { let x = W(12); println!("{:?} {:?} {:?} {:?}", -x, Neg::neg(x), <W as Neg>::neg(x), [x].map(Neg::neg)); fn g<T: Neg<Output = T>>(a: T) -> T { -a } fn h<T: Neg<Output = T>>(a: T) -> T { a.neg() } println!("{:?} {:?}", g(x), h(x)); }
}
mod op_not_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn not(self) -> u8 { 9 } }
impl Not for W { type Output = W; fn not(self) -> W { W(!self.0) } }
pub fn main() { let x = W(12); println!("{:?} {:?} {:?} {:?}", !x, Not::not(x), <W as Not>::not(x), [x].map(Not::not)); fn g<T: Not<Output = T>>(a: T) -> T { !a } fn h<T: Not<Output = T>>(a: T) -> T { a.not() } println!("{:?} {:?}", g(x), h(x)); }
}
mod op_rem_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn rem(self, o: W) -> u8 { 9 } fn rem_assign(&mut self, o: W) -> u8 { 8 } }
impl Rem for W { type Output = W; fn rem(self, o: W) -> W { W(self.0 % o.0) } }
impl RemAssign for W { fn rem_assign(&mut self, o: W) { self.0 = self.0 % o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x % W(5), Rem::rem(x, W(5)), <W as Rem>::rem(x, W(5)), std::ops::Rem::rem(x, W(5))); x %= W(3); RemAssign::rem_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Rem::rem)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a % b)); fn g<T: Rem<Output = T>>(a: T, b: T) -> T { a % b } fn h<T: Rem<Output = T>>(a: T, b: T) -> T { a.rem(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_shl_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn shl(self, o: W) -> u8 { 9 } fn shl_assign(&mut self, o: W) -> u8 { 8 } }
impl Shl for W { type Output = W; fn shl(self, o: W) -> W { W(self.0 << o.0) } }
impl ShlAssign for W { fn shl_assign(&mut self, o: W) { self.0 = self.0 << o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x << W(5), Shl::shl(x, W(5)), <W as Shl>::shl(x, W(5)), std::ops::Shl::shl(x, W(5))); x <<= W(3); ShlAssign::shl_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Shl::shl)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a << b)); fn g<T: Shl<Output = T>>(a: T, b: T) -> T { a << b } fn h<T: Shl<Output = T>>(a: T, b: T) -> T { a.shl(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_shr_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn shr(self, o: W) -> u8 { 9 } fn shr_assign(&mut self, o: W) -> u8 { 8 } }
impl Shr for W { type Output = W; fn shr(self, o: W) -> W { W(self.0 >> o.0) } }
impl ShrAssign for W { fn shr_assign(&mut self, o: W) { self.0 = self.0 >> o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x >> W(5), Shr::shr(x, W(5)), <W as Shr>::shr(x, W(5)), std::ops::Shr::shr(x, W(5))); x >>= W(3); ShrAssign::shr_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Shr::shr)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a >> b)); fn g<T: Shr<Output = T>>(a: T, b: T) -> T { a >> b } fn h<T: Shr<Output = T>>(a: T, b: T) -> T { a.shr(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_sub_ia {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
impl W { fn sub(self, o: W) -> u8 { 9 } fn sub_assign(&mut self, o: W) -> u8 { 8 } }
impl Sub for W { type Output = W; fn sub(self, o: W) -> W { W(self.0 - o.0) } }
impl SubAssign for W { fn sub_assign(&mut self, o: W) { self.0 = self.0 - o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x - W(5), Sub::sub(x, W(5)), <W as Sub>::sub(x, W(5)), std::ops::Sub::sub(x, W(5))); x -= W(3); SubAssign::sub_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Sub::sub)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a - b)); fn g<T: Sub<Output = T>>(a: T, b: T) -> T { a - b } fn h<T: Sub<Output = T>>(a: T, b: T) -> T { a.sub(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_add_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn add(self, o: Self) -> u8; fn add_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn add(self, o: W) -> u8 { 9 } fn add_assign(&mut self, o: W) -> u8 { 8 } }
impl Add for W { type Output = W; fn add(self, o: W) -> W { W(self.0 + o.0) } }
impl AddAssign for W { fn add_assign(&mut self, o: W) { self.0 = self.0 + o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x + W(5), Add::add(x, W(5)), <W as Add>::add(x, W(5)), std::ops::Add::add(x, W(5))); x += W(3); AddAssign::add_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Add::add)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a + b)); fn g<T: Add<Output = T>>(a: T, b: T) -> T { a + b } fn h<T: Add<Output = T>>(a: T, b: T) -> T { a.add(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_bitand_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn bitand(self, o: Self) -> u8; fn bitand_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn bitand(self, o: W) -> u8 { 9 } fn bitand_assign(&mut self, o: W) -> u8 { 8 } }
impl BitAnd for W { type Output = W; fn bitand(self, o: W) -> W { W(self.0 & o.0) } }
impl BitAndAssign for W { fn bitand_assign(&mut self, o: W) { self.0 = self.0 & o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x & W(5), BitAnd::bitand(x, W(5)), <W as BitAnd>::bitand(x, W(5)), std::ops::BitAnd::bitand(x, W(5))); x &= W(3); BitAndAssign::bitand_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(BitAnd::bitand)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a & b)); fn g<T: BitAnd<Output = T>>(a: T, b: T) -> T { a & b } fn h<T: BitAnd<Output = T>>(a: T, b: T) -> T { a.bitand(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_bitor_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn bitor(self, o: Self) -> u8; fn bitor_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn bitor(self, o: W) -> u8 { 9 } fn bitor_assign(&mut self, o: W) -> u8 { 8 } }
impl BitOr for W { type Output = W; fn bitor(self, o: W) -> W { W(self.0 | o.0) } }
impl BitOrAssign for W { fn bitor_assign(&mut self, o: W) { self.0 = self.0 | o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x | W(5), BitOr::bitor(x, W(5)), <W as BitOr>::bitor(x, W(5)), std::ops::BitOr::bitor(x, W(5))); x |= W(3); BitOrAssign::bitor_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(BitOr::bitor)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a | b)); fn g<T: BitOr<Output = T>>(a: T, b: T) -> T { a | b } fn h<T: BitOr<Output = T>>(a: T, b: T) -> T { a.bitor(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_bitxor_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn bitxor(self, o: Self) -> u8; fn bitxor_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn bitxor(self, o: W) -> u8 { 9 } fn bitxor_assign(&mut self, o: W) -> u8 { 8 } }
impl BitXor for W { type Output = W; fn bitxor(self, o: W) -> W { W(self.0 ^ o.0) } }
impl BitXorAssign for W { fn bitxor_assign(&mut self, o: W) { self.0 = self.0 ^ o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x ^ W(5), BitXor::bitxor(x, W(5)), <W as BitXor>::bitxor(x, W(5)), std::ops::BitXor::bitxor(x, W(5))); x ^= W(3); BitXorAssign::bitxor_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(BitXor::bitxor)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a ^ b)); fn g<T: BitXor<Output = T>>(a: T, b: T) -> T { a ^ b } fn h<T: BitXor<Output = T>>(a: T, b: T) -> T { a.bitxor(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_div_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn div(self, o: Self) -> u8; fn div_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn div(self, o: W) -> u8 { 9 } fn div_assign(&mut self, o: W) -> u8 { 8 } }
impl Div for W { type Output = W; fn div(self, o: W) -> W { W(self.0 / o.0) } }
impl DivAssign for W { fn div_assign(&mut self, o: W) { self.0 = self.0 / o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x / W(5), Div::div(x, W(5)), <W as Div>::div(x, W(5)), std::ops::Div::div(x, W(5))); x /= W(3); DivAssign::div_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Div::div)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a / b)); fn g<T: Div<Output = T>>(a: T, b: T) -> T { a / b } fn h<T: Div<Output = T>>(a: T, b: T) -> T { a.div(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_mul_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn mul(self, o: Self) -> u8; fn mul_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn mul(self, o: W) -> u8 { 9 } fn mul_assign(&mut self, o: W) -> u8 { 8 } }
impl Mul for W { type Output = W; fn mul(self, o: W) -> W { W(self.0 * o.0) } }
impl MulAssign for W { fn mul_assign(&mut self, o: W) { self.0 = self.0 * o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x * W(5), Mul::mul(x, W(5)), <W as Mul>::mul(x, W(5)), std::ops::Mul::mul(x, W(5))); x *= W(3); MulAssign::mul_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Mul::mul)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a * b)); fn g<T: Mul<Output = T>>(a: T, b: T) -> T { a * b } fn h<T: Mul<Output = T>>(a: T, b: T) -> T { a.mul(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_neg_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn neg(self) -> u8; } } impl o::Other for W { fn neg(self) -> u8 { 9 } }
impl Neg for W { type Output = W; fn neg(self) -> W { W(-self.0) } }
pub fn main() { let x = W(12); println!("{:?} {:?} {:?} {:?}", -x, Neg::neg(x), <W as Neg>::neg(x), [x].map(Neg::neg)); fn g<T: Neg<Output = T>>(a: T) -> T { -a } fn h<T: Neg<Output = T>>(a: T) -> T { a.neg() } println!("{:?} {:?}", g(x), h(x)); }
}
mod op_not_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn not(self) -> u8; } } impl o::Other for W { fn not(self) -> u8 { 9 } }
impl Not for W { type Output = W; fn not(self) -> W { W(!self.0) } }
pub fn main() { let x = W(12); println!("{:?} {:?} {:?} {:?}", !x, Not::not(x), <W as Not>::not(x), [x].map(Not::not)); fn g<T: Not<Output = T>>(a: T) -> T { !a } fn h<T: Not<Output = T>>(a: T) -> T { a.not() } println!("{:?} {:?}", g(x), h(x)); }
}
mod op_rem_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn rem(self, o: Self) -> u8; fn rem_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn rem(self, o: W) -> u8 { 9 } fn rem_assign(&mut self, o: W) -> u8 { 8 } }
impl Rem for W { type Output = W; fn rem(self, o: W) -> W { W(self.0 % o.0) } }
impl RemAssign for W { fn rem_assign(&mut self, o: W) { self.0 = self.0 % o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x % W(5), Rem::rem(x, W(5)), <W as Rem>::rem(x, W(5)), std::ops::Rem::rem(x, W(5))); x %= W(3); RemAssign::rem_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Rem::rem)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a % b)); fn g<T: Rem<Output = T>>(a: T, b: T) -> T { a % b } fn h<T: Rem<Output = T>>(a: T, b: T) -> T { a.rem(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_shl_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn shl(self, o: Self) -> u8; fn shl_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn shl(self, o: W) -> u8 { 9 } fn shl_assign(&mut self, o: W) -> u8 { 8 } }
impl Shl for W { type Output = W; fn shl(self, o: W) -> W { W(self.0 << o.0) } }
impl ShlAssign for W { fn shl_assign(&mut self, o: W) { self.0 = self.0 << o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x << W(5), Shl::shl(x, W(5)), <W as Shl>::shl(x, W(5)), std::ops::Shl::shl(x, W(5))); x <<= W(3); ShlAssign::shl_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Shl::shl)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a << b)); fn g<T: Shl<Output = T>>(a: T, b: T) -> T { a << b } fn h<T: Shl<Output = T>>(a: T, b: T) -> T { a.shl(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_shr_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn shr(self, o: Self) -> u8; fn shr_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn shr(self, o: W) -> u8 { 9 } fn shr_assign(&mut self, o: W) -> u8 { 8 } }
impl Shr for W { type Output = W; fn shr(self, o: W) -> W { W(self.0 >> o.0) } }
impl ShrAssign for W { fn shr_assign(&mut self, o: W) { self.0 = self.0 >> o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x >> W(5), Shr::shr(x, W(5)), <W as Shr>::shr(x, W(5)), std::ops::Shr::shr(x, W(5))); x >>= W(3); ShrAssign::shr_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Shr::shr)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a >> b)); fn g<T: Shr<Output = T>>(a: T, b: T) -> T { a >> b } fn h<T: Shr<Output = T>>(a: T, b: T) -> T { a.shr(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
mod op_sub_ta {
use std::ops::*;
#[derive(Clone, Copy, Debug)] struct W(i32);
mod o { pub trait Other: Sized { fn sub(self, o: Self) -> u8; fn sub_assign(&mut self, o: Self) -> u8; } } impl o::Other for W { fn sub(self, o: W) -> u8 { 9 } fn sub_assign(&mut self, o: W) -> u8 { 8 } }
impl Sub for W { type Output = W; fn sub(self, o: W) -> W { W(self.0 - o.0) } }
impl SubAssign for W { fn sub_assign(&mut self, o: W) { self.0 = self.0 - o.0; } }
pub fn main() { let mut x = W(12); println!("{:?} {:?} {:?} {:?}", x - W(5), Sub::sub(x, W(5)), <W as Sub>::sub(x, W(5)), std::ops::Sub::sub(x, W(5))); x -= W(3); SubAssign::sub_assign(&mut x, W(2)); println!("{x:?}"); println!("{:?}", [W(12), W(5)].into_iter().reduce(Sub::sub)); println!("{:?}", [W(12), W(5)].into_iter().reduce(|a, b| a - b)); fn g<T: Sub<Output = T>>(a: T, b: T) -> T { a - b } fn h<T: Sub<Output = T>>(a: T, b: T) -> T { a.sub(b) } println!("{:?} {:?}", g(W(12), W(5)), h(W(12), W(5))); }
}
// (the trait's arguments in its path, of a type with two impls of the trait)
mod path_shl {
use std::ops::Shl;
struct W(i32);
struct X(i32);
impl W { fn shl(&self, _: u8) -> u8 { 9 } }
impl std::ops::Shl<X> for W { type Output = i32; fn shl(self, o: X) -> i32 { self.0 * 10 + o.0 } }
impl std::ops::Shl<i32> for W { type Output = i32; fn shl(self, o: i32) -> i32 { self.0 * 100 + o } }
fn g<A: Shl<B>, B>(a: A, b: B) -> A::Output { <A as std::ops::Shl<B>>::shl(a, b) }
fn h<A, B>(a: A, b: B) -> <A as Shl<B>>::Output where A: Shl<B> { a.shl(b) }
pub fn main() {
    println!("{} {}", <W as std::ops::Shl<X>>::shl(W(1), X(2)), <W as core::ops::Shl<i32>>::shl(W(1), 2));
    println!("{} {} {} {}", <W as Shl<i32>>::shl(W(1), 2), g(W(3), X(4)), h(W(3), 4), W(1).shl(1));
}
}
// (typenum's: a call whose impl a bound of a structured type gives)
mod bound_shl {
use std::ops::{Shl, Sub};
trait Number { fn value(&self) -> u32; }
struct End;
struct B0;
struct B1;
struct UInt<U, B> { msb: U, lsb: B }
impl Number for End { fn value(&self) -> u32 { 0 } }
impl Number for B0 { fn value(&self) -> u32 { 0 } }
impl Number for B1 { fn value(&self) -> u32 { 1 } }
impl<U: Number, B: Number> Number for UInt<U, B> { fn value(&self) -> u32 { self.msb.value() * 2 + self.lsb.value() } }
type Sub1<A> = <A as Sub<B1>>::Output;
type Shleft<A, B> = <A as Shl<B>>::Output;
impl Sub<B1> for UInt<End, B1> { type Output = End; fn sub(self, _: B1) -> End { End } }
impl<U: Number, B: Number> Shl<End> for UInt<U, B> { type Output = UInt<U, B>; fn shl(self, _: End) -> UInt<U, B> { self } }
impl<U: Number, B: Number, Ur: Number, Br: Number> Shl<UInt<Ur, Br>> for UInt<U, B>
where
    UInt<Ur, Br>: Sub<B1>,
    UInt<UInt<U, B>, B0>: Shl<Sub1<UInt<Ur, Br>>>,
{
    type Output = Shleft<UInt<UInt<U, B>, B0>, Sub1<UInt<Ur, Br>>>;
    fn shl(self, rhs: UInt<Ur, Br>) -> Self::Output { (UInt { msb: self, lsb: B0 }).shl(rhs - B1) }
}
pub fn main() { println!("{}", (UInt { msb: UInt { msb: End, lsb: B1 }, lsb: B1 } << UInt { msb: End, lsb: B1 }).value()); }
}
fn main() {
    println!("-- op_add_ia"); op_add_ia::main();
    println!("-- op_bitand_ia"); op_bitand_ia::main();
    println!("-- op_bitor_ia"); op_bitor_ia::main();
    println!("-- op_bitxor_ia"); op_bitxor_ia::main();
    println!("-- op_div_ia"); op_div_ia::main();
    println!("-- op_mul_ia"); op_mul_ia::main();
    println!("-- op_neg_ia"); op_neg_ia::main();
    println!("-- op_not_ia"); op_not_ia::main();
    println!("-- op_rem_ia"); op_rem_ia::main();
    println!("-- op_shl_ia"); op_shl_ia::main();
    println!("-- op_shr_ia"); op_shr_ia::main();
    println!("-- op_sub_ia"); op_sub_ia::main();
    println!("-- op_add_ta"); op_add_ta::main();
    println!("-- op_bitand_ta"); op_bitand_ta::main();
    println!("-- op_bitor_ta"); op_bitor_ta::main();
    println!("-- op_bitxor_ta"); op_bitxor_ta::main();
    println!("-- op_div_ta"); op_div_ta::main();
    println!("-- op_mul_ta"); op_mul_ta::main();
    println!("-- op_neg_ta"); op_neg_ta::main();
    println!("-- op_not_ta"); op_not_ta::main();
    println!("-- op_rem_ta"); op_rem_ta::main();
    println!("-- op_shl_ta"); op_shl_ta::main();
    println!("-- op_shr_ta"); op_shr_ta::main();
    println!("-- op_sub_ta"); op_sub_ta::main();
    println!("-- path_shl"); path_shl::main();
    println!("-- bound_shl"); bound_shl::main();
}
