use std::ops::Mul;
use std::time::Duration;
trait AsPrimitive<T> {
    fn as_(self) -> T;
}
impl AsPrimitive<u32> for u8 {
    fn as_(self) -> u32 {
        self as u32
    }
}
impl AsPrimitive<f32> for u8 {
    fn as_(self) -> f32 {
        self as f32
    }
}
fn scale<T: Copy + AsPrimitive<F>, F: Mul<F, Output = F>>(src: &T, coeff: F) -> F {
    src.as_().mul(coeff)
}
fn main() {
    println!(
        "{} {:?}",
        scale(&4u8, 2u32),
        3u32.mul(Duration::from_secs(2))
    );
}
