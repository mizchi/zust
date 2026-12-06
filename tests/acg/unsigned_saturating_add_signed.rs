const OFFSET: u64 = 4u64.saturating_add_signed(-7);
const WIDE: u128 = (u128::MAX - 10).saturating_add_signed(20);

fn main() {
    let small = 4u8;
    let large = 246u8;
    let middle = 23u64;
    let high = u128::MAX - 1;
    println!("{} {} {}", small.saturating_add_signed(-7), large.saturating_add_signed(13), middle.saturating_add_signed(-5));
    println!("{} {} {}", OFFSET, WIDE == u128::MAX, high.saturating_add_signed(3) == u128::MAX);
    println!("{}", 4u64.saturating_add_signed(i64::MIN));
}
