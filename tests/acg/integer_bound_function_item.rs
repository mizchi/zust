#![allow(deprecated)]
type Count = usize;

fn limit(maximum: Option<usize>) -> usize {
    maximum.unwrap_or_else(usize::max_value)
}
fn main() {
    let max_count: fn() -> usize = Count::max_value;
    let min_signed: fn() -> i128 = ::core::primitive::i128::min_value;
    let max_wide = u128::max_value;
    println!("{} {}", limit(None) == usize::MAX, limit(Some(7)));
    println!("{} {}", max_count() == usize::MAX, min_signed() == i128::MIN);
    println!("{} {}", max_wide() == u128::MAX, i8::min_value() == i8::MIN);
}
