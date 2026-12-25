#![allow(dead_code)]
trait Numeric {}
impl Numeric for f64 {}
impl Numeric for i32 {}

trait Extrema {
    fn max(self, other: Self) -> Self;
    fn min(self, other: Self) -> Self;
}

impl<T: Numeric> Extrema for T {
    fn max(self, _: T) -> T { self }
    fn min(self, _: T) -> T { self }
}

fn main() {
    let widths = vec![4i32, 2, 9];
    let low = widths.iter().min().unwrap_or(&1).max(&1);
    let high = widths.iter().max().unwrap_or(&1).min(&7);
    println!("{} {}", low, high);
}
