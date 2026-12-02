// `let mut acc = base.clone();` of `base: T` is a value of T: its method is the bound's, `CheckedMul::checked_mul(&self,
// &Self)`, not u8's inherent `checked_mul(self, u8)` (num-traits' checked_pow)
pub trait CheckedMul: Sized {
    fn checked_mul(&self, v: &Self) -> Option<Self>;
}
impl CheckedMul for u8 {
    fn checked_mul(&self, v: &u8) -> Option<u8> {
        u8::checked_mul(*self, *v)
    }
}
fn pow<T: Clone + CheckedMul>(mut base: T, mut exp: usize) -> Option<T> {
    let mut acc = base.clone();
    while exp > 1 {
        exp -= 1;
        acc = acc.checked_mul(&base)?;
    }
    base = base.checked_mul(&acc)?;
    let r = &base;
    let again = r.clone();
    again.checked_mul(&acc)
}
fn main() {
    println!("{:?} {:?}", pow(2u8, 2), pow(3u8, 4));
}
