trait Layout {
    const BITS: u32;
    const FRACTION_BITS: u32 = 23;
    const EXP_BITS: u32 = Self::BITS - Self::FRACTION_BITS - 1;
    const EPSILON: Self;
    const INFINITY: Self;
    const MAX: Self;
}
impl Layout for f32 {
    const BITS: u32 = 31;
    const EPSILON: Self = <f32>::EPSILON;
    const INFINITY: Self = Self::INFINITY;
    const MAX: Self = 2.0;
}
const MASK: u32 = 1 << f32::EXP_BITS;
const NEAR: f32 = <f32 as Layout>::EPSILON;
const FAR: f32 = <f32 as Layout>::INFINITY;
const TRAIT_MAX: f32 = <f32 as Layout>::MAX;
const INHERENT_MAX: f32 = <f32>::MAX;
fn main() {
    println!("{} {} {} {} {}", MASK, NEAR.to_bits(), FAR.to_bits(), TRAIT_MAX.to_bits(), INHERENT_MAX.to_bits());
}
