// a trait with a number's method names (`checked_mul`) implemented for numbers by a macro (rustls-pki-types'
// ReadNumberHelper, #306): `Self::checked_mul` in the impl is the number's; `r.checked_mul(radix)` of `r = T::ZERO` with
// `T: Helper` is the trait's, and T::ZERO is the instance's constant
trait Helper: Sized {
    const ZERO: Self;
    fn checked_mul(&self, other: u32) -> Option<Self>;
    fn checked_add(&self, other: u32) -> Option<Self>;
}

macro_rules! impl_helper {
    ($($t:ty)*) => ($(impl Helper for $t {
        const ZERO: Self = 0;
        fn checked_mul(&self, other: u32) -> Option<Self> {
            Self::checked_mul(*self, other.try_into().ok()?)
        }
        fn checked_add(&self, other: u32) -> Option<Self> {
            Self::checked_add(*self, other.try_into().ok()?)
        }
    })*)
}

impl_helper! { u8 u16 u32 }

fn read<T: Helper>(digits: &[u32], radix: u32) -> Option<T> {
    let mut result = T::ZERO;
    for &d in digits {
        result = result.checked_mul(radix)?;
        result = result.checked_add(d)?;
    }
    Some(result)
}

fn main() {
    println!("{:?} {:?} {:?}", read::<u8>(&[2, 5, 5], 10), read::<u8>(&[2, 5, 6], 10), read::<u16>(&[1, 2], 16));
}
