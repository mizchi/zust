// A negative literal as an argument of a generic call in assert_eq! (num-traits' test_saturating_traits): the
// arguments are read again, and `-128` takes inference's i8 by its shape, not i32 (i32 would give -129 here)
pub trait SaturatingAdd: Sized + core::ops::Add<Self, Output = Self> {
    fn saturating_add(&self, v: &Self) -> Self;
}
macro_rules! saturating_impl {
    ($trait_name:ident, $method:ident, $t:ty) => {
        impl $trait_name for $t {
            #[inline]
            fn $method(&self, v: &Self) -> Self {
                <$t>::$method(*self, *v)
            }
        }
    };
}
saturating_impl!(SaturatingAdd, saturating_add, u8);
saturating_impl!(SaturatingAdd, saturating_add, i8);
saturating_impl!(SaturatingAdd, saturating_add, i32);
fn main() {
    fn saturating_add<T: SaturatingAdd>(a: T, b: T) -> T {
        a.saturating_add(&b)
    }
    assert_eq!(saturating_add(255, 1), 255u8);
    assert_eq!(saturating_add(127, 1), 127i8);
    assert_eq!(saturating_add(-128, -1), -128i8);
    println!("{} {}", saturating_add(-128i8, -1), saturating_add(250u8, 9));
}
