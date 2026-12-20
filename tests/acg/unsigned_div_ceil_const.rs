const LIMBS: usize = (53usize * 102).div_ceil(64);
const LARGE: u64 = u64::MAX.div_ceil(2);
fn main() {
    println!("{} {}", [0u8; LIMBS].len(), LARGE);
}
