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
trait Make {
    fn clone(&mut self) -> u8;
}
trait Checked {
    fn checked_add(&self, x: u8) -> Option<Self> where Self: Sized;
}
impl Make for u8 {
    fn clone(&mut self) -> u8 { 7 }
}
impl Checked for u8 {
    fn checked_add(&self, _: u8) -> Option<u8> { Some(99) }
}
fn other_clone<T: Clone + Make + Checked>(x: &mut T) -> u8 {
    let acc = x.clone();
    acc.checked_add(1).unwrap()
}
trait Indirect: Make {}
impl Indirect for u8 {}
fn supertrait_clone<T: Copy + Indirect + Checked>(x: &mut T) -> u8 {
    let acc = x.clone();
    acc.checked_add(1).unwrap()
}
fn shared_clone<T: Clone + Make + Checked>(x: &T) -> T {
    let acc = x.clone();
    acc.checked_add(1).unwrap()
}

fn main() {
    println!("{} {} {}", other_clone(&mut 3u8), supertrait_clone(&mut 3u8), shared_clone(&3u8));
    println!("{:?} {:?}", pow(2u8, 2), pow(3u8, 4));
}
