use std::num::NonZeroI64;
fn cast(height: u32) -> i64 {
    <i64 as From<_>>::from(height) - 1
}
fn main() {
    println!("{} {}", cast(10), i64::from(NonZeroI64::new(7).unwrap()));
}
