// A std trait's method through std's module path as a fn value, `other.map(core::convert::Into::into)` (rgb's legacy
// conversions) and `std::convert::From::from`, as `Into::into` / `From::from` are
#[derive(Debug, Clone, Copy)]
pub struct RGB<T> { pub r: T, pub g: T, pub b: T }
impl<T> RGB<T> {
    pub fn map<U, F: FnMut(T) -> U>(self, mut f: F) -> RGB<U> { RGB { r: f(self.r), g: f(self.g), b: f(self.b) } }
}
macro_rules! rgb_impl_from {
    ($typename:ident, $from:ty, $to:ty) => {
        impl From<$typename<$from>> for $typename<$to> {
            #[inline(always)]
            fn from(other: $typename<$from>) -> Self {
                other.map(core::convert::Into::into)
            }
        }
    };
}
rgb_impl_from! {RGB, u8, i16}
rgb_impl_from! {RGB, u16, f64}
fn main() {
    let a: RGB<i16> = RGB { r: 1u8, g: 2, b: 3 }.into();
    let b: RGB<f64> = RGB::from(RGB { r: 1u16, g: 2, b: 300 });
    let c: Vec<u32> = vec![1u8, 2].into_iter().map(std::convert::From::from).collect();
    println!("{:?} {:?} {:?}", a, b, c);
}
