// With `use std::ops::{Add, Neg}`, the traits' by-value methods come before inherent `&self` ones of the name
use std::ops::{Add, Neg};
#[derive(Clone, Copy)]
struct S(u8);
impl S {
    fn add(&self, x: u8) -> u8 { self.0 + x + 10 }
    fn neg(&self) -> i32 { 11 }
}
impl Add<u8> for S { type Output = u8; fn add(self, x: u8) -> u8 { self.0 + x + 20 } }
impl Neg for S { type Output = i32; fn neg(self) -> i32 { 22 } }
fn main() {
    let s = S(1);
    println!("{} {} {} {} {}", s.add(0u8), s + 0u8, -s, s.neg(), (&s).add(0));
}
