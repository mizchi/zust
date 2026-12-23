// A trait impl's associated fn called through a path whose owner writes its arguments, `W::<Uint<1>>::from(3)` of
// `impl<const N: usize> From<u64> for W<Uint<N>>`: the impl's parameters are the written ones, so the methods
// called on its result and the fields reached through its Deref are those of that instance (crypto-bigint's
// `NonZero::<Uint<1>>::from(*self).gcd(&Uint::from(*rhs)).limbs[0]`).
use std::ops::Deref;

#[derive(Clone, Copy, Debug)]
pub struct Uint<const N: usize> {
    limbs: [u64; N],
}

#[derive(Clone, Copy, Debug)]
pub struct G<T> {
    v: T,
}

#[derive(Clone, Copy, Debug)]
pub struct W<T: ?Sized>(T);

impl<T: ?Sized> Deref for W<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

pub trait Mk {
    fn mk(x: u64) -> Self;
}

impl<const N: usize> From<u64> for W<Uint<N>> {
    fn from(x: u64) -> Self {
        W(Uint::from(x))
    }
}

impl<const N: usize> From<u64> for Uint<N> {
    fn from(x: u64) -> Self {
        let mut limbs = [0; N];
        limbs[0] = x;
        Uint { limbs }
    }
}

impl<const N: usize> Mk for W<Uint<N>> {
    fn mk(x: u64) -> Self {
        W(Uint { limbs: [x; N] })
    }
}

impl<T: From<u8> + Copy> Mk for W<G<T>> {
    fn mk(x: u64) -> Self {
        W(G { v: T::from(x as u8) })
    }
}

impl<const N: usize> W<Uint<N>> {
    fn twice(&self) -> Self {
        let mut limbs = self.0.limbs;
        for l in limbs.iter_mut() {
            *l *= 2;
        }
        W(Uint { limbs })
    }
}

impl<T: Copy> W<G<T>> {
    fn same(&self) -> Self {
        *self
    }
}

pub trait Gcd<Rhs = Self>: Sized {
    type Output;
    fn gcd(&self, rhs: &Rhs) -> Self::Output;
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl<const N: usize> Gcd<Uint<N>> for W<Uint<N>> {
    type Output = W<Uint<N>>;
    fn gcd(&self, rhs: &Uint<N>) -> Self::Output {
        let mut limbs = [0; N];
        limbs[0] = gcd_u64(self.0.limbs[0], rhs.limbs[0]);
        W(Uint { limbs })
    }
}

impl<const N: usize> Gcd<W<Uint<N>>> for W<Uint<N>> {
    type Output = W<Uint<N>>;
    fn gcd(&self, rhs: &W<Uint<N>>) -> Self::Output {
        self.gcd(&rhs.0)
    }
}

fn main() {
    let a = W::<Uint<1>>::from(3).twice().limbs[0];
    let b = W::<Uint<2>>::mk(4).twice().limbs[1];
    let c = W::<G<u32>>::mk(5).same().v;
    println!("{a} {b} {c}");

    let g = W::<Uint<1>>::from(12).gcd(&Uint::from(18)).limbs[0];
    let h = W::<Uint<3>>::from(14).gcd(&W::<Uint<3>>::from(21)).limbs;
    println!("{g} {h:?}");
}
