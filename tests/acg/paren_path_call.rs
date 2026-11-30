// a parenthesized path called, `($method)(self, n)` with `$method:expr` = `u64::pow` (#259, num-traits' pow_impl!):
// the call of the path, u64's inherent pow, not the program's `impl Pow<u8> for u64`'s
trait Pow<R> { type Output; fn pow(self, rhs: R) -> Self::Output; }
macro_rules! pow_impl {
    ($t:ty, $rhs:ty, $desired_rhs:ty, $method:expr) => {
        impl Pow<$rhs> for $t {
            type Output = $t;
            fn pow(self, rhs: $rhs) -> $t { ($method)(self, <$desired_rhs>::from(rhs)) }
        }
    };
}
pow_impl!(u64, u8, u32, u64::pow);
pow_impl!(i32, u16, u32, i32::pow);
fn main() {
    println!("{} {}", Pow::pow(3u64, 4u8), Pow::pow(-2i32, 3u16));
}
