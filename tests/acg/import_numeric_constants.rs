use std::f64::{MANTISSA_DIGITS, RADIX};

fn main() {
    println!("{} {}", RADIX, MANTISSA_DIGITS);

    use core::u32::MAX;
    use std::f64::consts;
    println!("{} {}", MAX, consts::PI > 3.0);
    {
        use core::f32::*;
        println!("{} {}", MAX_EXP, INFINITY.is_infinite());
    }
}
