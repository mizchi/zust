// A float type's module of constants imported by its own name (euclid's `use core::$ty::consts;` in a macro,
// `consts::FRAC_PI_2`), in a block and at the top.
use std::f64::consts;

macro_rules! turn {
    ($ty:ident) => {
        fn $ty(x: $ty) -> $ty {
            use core::$ty::consts;
            consts::FRAC_PI_2 - x + consts::PI
        }
    };
}
turn!(f32);
turn!(f64);

fn e() -> f64 {
    consts::E
}

fn tau(x: f32) -> f32 {
    use std::f32::consts;
    consts::TAU * x
}

fn main() {
    println!("{:.4} {:.4}", f32(1.0), f64(1.0));
    println!("{:.4} {:.4}", e(), tau(0.5));
}
