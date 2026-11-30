// num-traits' forwarding impls: float rem_euclid / div_euclid / to_*_bytes / from_*_bytes / to_int_unchecked by
// path in a trait of the same method names, 128-bit checked euclid, Wrapping as a fn value, its Neg / Shl / Shr and Debug
use std::num::Wrapping;
pub trait Euclid: Sized {
    fn div_euclid(&self, v: &Self) -> Self;
    fn rem_euclid(&self, v: &Self) -> Self;
}
macro_rules! euclid_forward_impl {
    ($($t:ty)*) => {$(
        impl Euclid for $t {
            fn div_euclid(&self, v: &$t) -> Self { <$t>::div_euclid(*self, *v) }
            fn rem_euclid(&self, v: &$t) -> Self { <$t>::rem_euclid(*self, *v) }
        }
    )*}
}
euclid_forward_impl!(i32 i128 f32 f64);
pub trait CheckedEuclid: Sized {
    fn checked_div_euclid(&self, v: &Self) -> Option<Self>;
    fn checked_rem_euclid(&self, v: &Self) -> Option<Self>;
}
macro_rules! checked_impl {
    ($($t:ty)*) => {$(
        impl CheckedEuclid for $t {
            fn checked_div_euclid(&self, v: &$t) -> Option<Self> { <$t>::checked_div_euclid(*self, *v) }
            fn checked_rem_euclid(&self, v: &$t) -> Option<Self> { <$t>::checked_rem_euclid(*self, *v) }
        }
    )*}
}
checked_impl!(i64 i128 u128);
pub trait ToFromBytes {
    type Bytes;
    fn to_ne_bytes(&self) -> Self::Bytes;
    fn from_ne_bytes(bytes: &Self::Bytes) -> Self;
}
macro_rules! float_bytes {
    ($T:ty, $L:expr) => {
        impl ToFromBytes for $T {
            type Bytes = [u8; $L];
            fn to_ne_bytes(&self) -> Self::Bytes { <$T>::to_ne_bytes(*self) }
            fn from_ne_bytes(bytes: &Self::Bytes) -> Self { <$T>::from_ne_bytes(*bytes) }
        }
    };
}
float_bytes!(f32, 4);
float_bytes!(f64, 8);
fn trunc(x: f64) -> Option<i32> {
    if x > -2147483649.0 && x < 2147483648.0 { Some(unsafe { x.to_int_unchecked::<i32>() }) } else { None }
}
fn parse_w(s: &str) -> Result<Wrapping<u8>, std::num::ParseIntError> {
    u8::from_str_radix(s, 10).map(Wrapping)
}
fn main() {
    println!("{} {} {} {}", Euclid::div_euclid(&-7i32, &2), Euclid::rem_euclid(&-7i128, &2), Euclid::rem_euclid(&-7.5f32, &2.0), Euclid::div_euclid(&-7.5f64, &2.0));
    println!("{:?} {:?} {:?}", CheckedEuclid::checked_div_euclid(&-7i128, &0), CheckedEuclid::checked_rem_euclid(&7u128, &3), CheckedEuclid::checked_div_euclid(&9i64, &2));
    let b = ToFromBytes::to_ne_bytes(&1.5f32);
    let c: f64 = ToFromBytes::from_ne_bytes(&2.25f64.to_ne_bytes());
    println!("{:?} {} {}", b, <f32 as ToFromBytes>::from_ne_bytes(&b), c);
    println!("{:?} {:?} {}", trunc(3.9), trunc(1e10), unsafe { (-2.5f32).to_int_unchecked::<i8>() });
    println!("{:?} {}", parse_w("200"), (-Wrapping(255u8)).0);
    let w = Wrapping(5u8);
    println!("{:?} {:?} {:?}", w, Some(w), std::num::Saturating(3i32));
    println!("{} {} {}", (Wrapping(255u8) << 8).0, (Wrapping(255u8) >> 9).0, (Wrapping(1i32) << 33).0);
}
