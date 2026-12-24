use std::ops::{Add, Mul};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Complex<T> { pub re: T, pub im: T }
impl<T> Complex<T> {
    pub const fn new(re: T, im: T) -> Self { Complex { re, im } }
}
impl<T: Add<Output = T>> Add<T> for Complex<T> {
    type Output = Complex<T>;
    fn add(self, other: T) -> Self::Output { Self::Output::new(self.re + other, self.im) }
}
macro_rules! real_arithmetic {
    ($($real:ident),*) => ($(
        impl Mul<Complex<$real>> for $real {
            type Output = Complex<$real>;
            fn mul(self, other: Complex<$real>) -> Self::Output {
                Self::Output::new(self * other.re, self * other.im)
            }
        }
    )*);
}
real_arithmetic!(usize, f64);
fn main() {
    let c = Complex::new(2usize, 3);
    println!("{:?} {:?}", 4usize * c, c + 1);
    println!("{:?}", 0.5f64 * Complex::new(2.0, 4.0));
}
