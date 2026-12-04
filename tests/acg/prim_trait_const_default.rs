// A trait's default const through a primitive's name, `f64::EXP_MASK` with `impl FloatTraits for f64` (zmij)
trait Float: Copy {
    const MANTISSA_DIGITS: u32;
}
impl Float for f64 {
    const MANTISSA_DIGITS: u32 = Self::MANTISSA_DIGITS;
}
trait FloatTraits: Float {
    const NUM_BITS: i32;
    const EXP_MASK: i32 = Self::NUM_BITS - 1;
    const SIG: i32 = Self::MANTISSA_DIGITS as i32 - 1;
}
impl FloatTraits for f64 {
    const NUM_BITS: i32 = 64;
}
trait Limits { const EPSILON: f64 = 7.0; }
impl Limits for f64 {}

fn main() {
    println!("{}", f64::NUM_BITS);
    println!("{}", <f64 as FloatTraits>::EXP_MASK);
    println!("{}", f64::EXP_MASK);
    println!("{}", f64::SIG);
    let a = f64::EXP_MASK + 1;
    println!("{}", a);
    println!("{} {}", f64::EPSILON < 1.0, <f64 as Limits>::EPSILON == 7.0);
}
