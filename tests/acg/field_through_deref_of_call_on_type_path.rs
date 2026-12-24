// A field through the Deref of a method's result whose receiver is a call by a type path with arguments, of a generic
// impl: `NonZero::<Uint<1>>::from(x).gcd(..).limbs[0]` (crypto-bigint's limb/gcd.rs), `NonZero<Uint<N>>`'s N is the
// path's
use std::ops::Deref;

#[derive(Clone, Copy, Debug)]
pub struct Uint<const N: usize> {
    pub limbs: [u64; N],
}

#[derive(Clone, Copy, Debug)]
pub struct NonZero<T: ?Sized>(T);

impl<T: ?Sized> Deref for NonZero<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<const N: usize> From<u64> for NonZero<Uint<N>> {
    fn from(l: u64) -> Self {
        NonZero(Uint { limbs: [l; N] })
    }
}

pub trait Twice {
    type Output;
    fn twice(&self) -> Self::Output;
}

impl<const N: usize> Twice for NonZero<Uint<N>> {
    type Output = Self;
    fn twice(&self) -> Self {
        let mut limbs = self.0.limbs;
        for l in &mut limbs {
            *l *= 2;
        }
        NonZero(Uint { limbs })
    }
}

impl<const N: usize> NonZero<Uint<N>> {
    fn plus(&self, k: u64) -> Self {
        let mut limbs = self.0.limbs;
        limbs[0] += k;
        NonZero(Uint { limbs })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Wrap<T>(T);

impl<T> Deref for Wrap<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: From<u8>> From<u8> for Wrap<Vec<T>> {
    fn from(x: u8) -> Self {
        Wrap(vec![T::from(x), T::from(x + 1)])
    }
}

impl<T: Copy> Wrap<Vec<T>> {
    fn rev(&self) -> Self {
        Wrap(self.0.iter().rev().copied().collect())
    }
}

fn main() {
    println!("{}", NonZero::<Uint<2>>::from(21).twice().limbs[1]);
    println!("{}", <NonZero<Uint<3>> as From<u64>>::from(5).twice().limbs[2]);
    println!("{}", <NonZero<Uint<1>>>::from(7).plus(3).limbs[0]);
    println!("{:?}", Wrap::<Vec<u32>>::from(4).rev().len());
    println!("{:?}", Wrap::<Vec<u16>>::from(9).rev().first());
}
