// `a op= b` of a type parameter by a bound with another right side (`T: MulAssign<u8>`, moxcms' Rgb<T>), checked in
// the generic body (macro-written impls that nothing calls with every right side) and run; and a bound's binding by
// the bound's trait arguments (`T: Mul<T, Output = T>` with T = u32: u32's own Mul, not std's `Mul<Duration> for u32`)
use std::ops::{Add, AddAssign, Mul, MulAssign};
use std::time::Duration;
#[derive(Debug, Clone, Copy)]
pub struct Rgb<T> { pub r: T, pub g: T, pub b: T }
macro_rules! gen_mul_assign {
    ($T: ty) => {
        impl<T> MulAssign<$T> for Rgb<T> where T: MulAssign<$T> {
            #[inline]
            fn mul_assign(&mut self, rhs: $T) { self.r *= rhs; self.g *= rhs; self.b *= rhs; }
        }
    };
}
gen_mul_assign!(u8);
gen_mul_assign!(u16);
gen_mul_assign!(f32);
gen_mul_assign!(i16);
impl<T: AddAssign> AddAssign for Rgb<T> {
    fn add_assign(&mut self, rhs: Self) { self.r += rhs.r; self.g += rhs.g; self.b += rhs.b; }
}
fn mlaf<T: Copy + Mul<T, Output = T> + Add<T, Output = T>>(acc: T, a: T, b: T) -> T {
    acc + a * b
}
fn main() {
    let mut c = Rgb { r: 1u8, g: 2, b: 3 };
    c *= 3u8;
    let mut h = Rgb { r: 100u16, g: 200, b: 300 };
    h *= 2u16;
    let mut d = Rgb { r: 1f32, g: 2., b: 3. };
    d *= 0.5f32;
    d += Rgb { r: 1., g: 1., b: 1. };
    let v: u32 = mlaf(1u32, 2, 3);
    let w: f32 = mlaf(0.5f32, 2.0, 3.0);
    let t = 2u32 * Duration::from_millis(5);
    println!("{:?} {:?} {:?} {} {} {:?}", c, h, d, v, w, t);
}
