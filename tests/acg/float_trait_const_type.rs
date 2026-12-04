trait FloatTraits {
    const NUM_BITS: i32;
    const EXP_OFFSET: i32 = Self::NUM_BITS * 16 + 51;
    const MAX_DIGITS: u32;
}
impl FloatTraits for f64 {
    const NUM_BITS: i32 = 64;
    const MAX_DIGITS: u32 = 17;
}
impl FloatTraits for f32 {
    const NUM_BITS: i32 = 32;
    const MAX_DIGITS: u32 = 9;
}
fn index(bin_exp: i64) -> usize {
    (bin_exp + i64::from(f64::EXP_OFFSET)) as usize
}
fn main() {
    println!("{}", index(-1000));
    let w = u64::from(f32::MAX_DIGITS) + u64::from(f64::MAX_DIGITS);
    let x = f64::EXP_OFFSET;
    let y = f32::EXP_OFFSET + 1;
    println!("{w} {x} {y} {}", f64::MAX > 1.0);
    println!("{:?}", tags());
}
trait Tag {
    const TAG: u8;
    const WIDE: u64 = Self::TAG as u64 * 1000;
}
impl Tag for u32 {
    const TAG: u8 = 4;
}
impl Tag for f32 {
    const TAG: u8 = 9;
}
fn tags() -> (u16, u64, u16) {
    (u16::from(u32::TAG), u32::WIDE + u64::from(f32::TAG), u16::from(f32::TAG))
}
