use std::ops::Mul;
use std::time::Duration;
fn square<F: Copy + Mul<Output = F>>(x: F) -> F {
    x * x
}
fn main() {
    println!("{} {:?}", square(3u32), 2u32 * Duration::from_secs(1));
}
