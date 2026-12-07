trait FloatBits: Sized {
    type Bits;
    fn from_bits(value: Self::Bits) -> Self;
    fn decode(value: Self::Bits) -> Self { Self::from_bits(value) }
}

impl FloatBits for f64 {
    type Bits = u64;
    fn from_bits(value: u64) -> Self { Self::from_bits(value) }
}
impl FloatBits for f32 {
    type Bits = u32;
    fn from_bits(value: u32) -> Self { Self::from_bits(value) }
}

fn main() {
    let double = <f64 as FloatBits>::decode(3.5f64.to_bits());
    let single = <f32 as FloatBits>::decode(2.25f32.to_bits());
    println!("{} {}", double, single);
}
