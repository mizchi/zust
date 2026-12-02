trait Float { const MANTISSA_DIGITS: u32; }
impl Float for f64 { const MANTISSA_DIGITS: u32 = Self::MANTISSA_DIGITS; }
fn g<T: Float>() -> u32 { T::MANTISSA_DIGITS }
fn main() { println!("{} {}", g::<f64>(), <f64 as Float>::MANTISSA_DIGITS); }
