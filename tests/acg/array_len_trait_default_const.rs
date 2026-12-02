trait FloatTraits {
    const NUM_BITS: i32;
    const NUM_EXP_BITS: i32 = Self::NUM_BITS - 53;
    const EXP_MASK: i32 = (1 << Self::NUM_EXP_BITS) - 1;
}
impl FloatTraits for f64 { const NUM_BITS: i32 = 64; }
struct E { data: [u8; f64::EXP_MASK as usize + 1] }
fn main() {
    let e = E { data: [1; 2048] };
    println!("{}", e.data.len());
}
