const POINT: bool = 0u8.is_multiple_of(0);
const BIG: bool = u128::MAX.is_multiple_of(3);
fn multiple(value: usize, divisor: usize) -> bool {
    value.is_multiple_of(divisor)
}
fn wide(value: u128, divisor: u128) -> bool {
    value.is_multiple_of(divisor)
}
fn main() {
    println!("{POINT} {BIG} {} {} {} {}", multiple(6, 3), multiple(7, 3), multiple(0, 0), multiple(6, 0));
    println!("{} {} {} {}", wide(u128::MAX, 3), wide(u128::MAX, 2), wide(0, 0), wide(u128::MAX, 0));
    println!("{}", u16::is_multiple_of(256, 32));
}
