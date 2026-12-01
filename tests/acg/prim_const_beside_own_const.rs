// A primitive type's constant in a discriminant beside the program's constant of the same name (#479 review):
// `usize::BITS` is usize's, not the program's `BITS`
const BITS: u32 = 7;
const MAX: u8 = 3;
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum E { V = usize::BITS as isize, W = u8::MAX as isize, X = BITS as isize + MAX as isize }
mod ffi {
    pub const C: i32 = 5;
}
#[allow(dead_code)]
enum F { A = ffi::C as isize, B = u16::MAX as isize }
fn main() {
    println!("{} {} {} {} {}", E::V as isize, E::W as isize, E::X as isize, F::A as isize, F::B as isize);
}
