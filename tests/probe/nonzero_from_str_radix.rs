use std::num::NonZeroU16;
fn main() {
    println!(
        "{} {}",
        NonZeroU16::from_str_radix("1f", 16).unwrap(),
        NonZeroU16::from_str_radix("0", 16).is_err()
    );
}
