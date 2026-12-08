// Inherent `neg(&self)` / `not(&self)` beside `impl Neg` / `impl Not`, the traits not imported: a method call is
// the inherent one, the operator the trait's
#[derive(Clone, Copy)]
struct S(u8);
impl S {
    fn add(&self, x: u8) -> u8 { self.0 + x + 10 }
    fn neg(&self) -> i32 { 11 }
    fn not(&self) -> u8 { 33 }
}
impl std::ops::Add<u8> for S { type Output = u8; fn add(self, x: u8) -> u8 { self.0 + x + 20 } }
impl std::ops::Neg for S { type Output = i32; fn neg(self) -> i32 { 22 } }
impl std::ops::Not for S { type Output = u8; fn not(self) -> u8 { 44 } }
fn main() {
    let s = S(1);
    println!("{} {} {} {} {} {}", s.add(0u8), s + 0u8, -s, s.neg(), !s, s.not());
}
