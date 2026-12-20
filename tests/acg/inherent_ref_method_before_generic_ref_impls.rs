// An inherent `&self` method comes first at the receiver's own step, before a generic impl's for a reference to the
// instance (`impl<const N: usize> Shr<i32> for &Uint<N>`): crypto-bigint's `lhs.shr(i)` of an `lhs: &Uint<LIMBS>`
// beside its `Shr<i32 | u32 | usize>` impls for `Uint<LIMBS>` and `&Uint<LIMBS>`, whose const parameter is no bound
use std::ops::Shr;

#[derive(Clone, Copy, Debug)]
pub struct Uint<const LIMBS: usize> {
    pub limbs: [u64; LIMBS],
}

impl<const LIMBS: usize> Uint<LIMBS> {
    pub const fn shr(&self, shift: u32) -> Self {
        let mut limbs = self.limbs;
        let mut i = 0;
        while i < LIMBS {
            limbs[i] >>= shift;
            i += 1;
        }
        Uint { limbs }
    }
    pub const fn trailing_zeros(&self) -> u32 {
        self.limbs[0].trailing_zeros()
    }
}

macro_rules! impl_shr {
    ($($shift:ty),+) => {
        $(
            impl<const LIMBS: usize> Shr<$shift> for Uint<LIMBS> {
                type Output = Uint<LIMBS>;
                fn shr(self, shift: $shift) -> Uint<LIMBS> {
                    <&Self>::shr(&self, shift)
                }
            }
            impl<const LIMBS: usize> Shr<$shift> for &Uint<LIMBS> {
                type Output = Uint<LIMBS>;
                fn shr(self, shift: $shift) -> Uint<LIMBS> {
                    Uint::<LIMBS>::shr(self, u32::try_from(shift).expect("invalid shift"))
                }
            }
        )+
    };
}
impl_shr!(i32, u32);

const fn halve<const LIMBS: usize>(lhs: &Uint<LIMBS>) -> Uint<LIMBS> {
    let i = lhs.trailing_zeros();
    lhs.shr(i)
}

// (a type parameter's instance too: `S::foo(&self, u32)` beside `impl<T: Copy> Foo<u32> for &S<T>`)
pub trait Foo<R> {
    type Output;
    fn foo(self, r: R) -> Self::Output;
}

#[derive(Clone, Copy, Debug)]
pub struct S<T>(u64, T);

impl<T: Copy> S<T> {
    pub fn foo(&self, shift: u32) -> S<T> {
        S(self.0 >> shift, self.1)
    }
}

impl<T: Copy> Foo<u32> for &S<T> {
    type Output = S<T>;
    fn foo(self, r: u32) -> S<T> {
        S(self.0 * r as u64, self.1)
    }
}

fn go(s: &S<u8>) -> S<u8> {
    s.foo(2u32)
}

fn main() {
    let u = Uint { limbs: [12u64, 40] };
    println!("{:?}", halve(&u));
    println!("{:?}", go(&S(40, 1)));
    println!("{:?}", Foo::foo(&S(40, 1u8), 2u32));
}
