// An associated const that is the impl's const parameter, `impl<const LIMBS: usize> Uint<LIMBS> { const LIMBS: usize =
// LIMBS; }`, through an alias in array lengths and impl headers' const arguments (crypto-bigint's
// impl_uint_concat_split_even, `impl Split<{ <U256>::LIMBS / 2 }> for U256`)
pub const fn nlimbs(bits: u32) -> usize {
    ((bits + 63) / 64) as usize
}
#[derive(Clone, Copy, Debug)]
pub struct Uint<const LIMBS: usize> {
    pub limbs: [u64; LIMBS],
}
impl<const LIMBS: usize> Uint<LIMBS> {
    pub const LIMBS: usize = LIMBS;
    pub const BITS: u32 = 64 * LIMBS as u32;
    pub const ZERO: Self = Self { limbs: [0; LIMBS] };
}
pub type U64 = Uint<{ nlimbs(64) }>;
pub type U128 = Uint<{ nlimbs(128) }>;
pub type U256 = Uint<{ nlimbs(256) }>;
pub trait Split<const N: usize> {
    type Output;
}
pub trait Concat<const N: usize> {
    type Output;
}
macro_rules! impl_uint_concat_split_even {
    ($name:ident) => {
        impl Concat<{ <$name>::LIMBS / 2 }> for Uint<{ <$name>::LIMBS / 2 }> {
            type Output = $name;
        }
        impl Split<{ <$name>::LIMBS / 2 }> for $name {
            type Output = Uint<{ <$name>::LIMBS / 2 }>;
        }
    };
    ($($name:ident,)+) => {
        $(
            impl_uint_concat_split_even!($name);
        )+
    }
}
impl_uint_concat_split_even! {
    U128,
    U256,
}
fn half<T: Split<1>>(_: T) -> usize where T::Output: Sized { std::mem::size_of::<T::Output>() }
fn main() {
    let part: Uint<{ U128::LIMBS / 2 }> = Uint { limbs: [5] };
    assert_eq!((part.limbs.len(), part.limbs[0]), (1, 5));
    println!("{} {} {}", U128::LIMBS, U256::BITS, <U64>::LIMBS * 3);
    let z = U256::ZERO;
    let h: <U256 as Split<2>>::Output = Uint { limbs: [1, 2] };
    println!("{:?} {:?} {}", z, h, half(U128::ZERO));
    const H: usize = <U256>::LIMBS / 2;
    let a = [0u8; <U128>::LIMBS];
    let w = [7u16; Uint::<3>::LIMBS];
    println!("{} {} {:?}", H, a.len(), w);
}
