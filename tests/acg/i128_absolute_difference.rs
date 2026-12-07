fn distance(a: i128, b: i128) -> u128 { a.abs_diff(b) }
fn main() {
    println!("{} {} {}", distance(-7, 2), distance(2, -7), distance(i128::MIN, i128::MAX));
}
