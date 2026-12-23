// crypto-bigint's shapes: a const fn whose body starts with an inline const's assertion, before its tail
// (`u32_to_usize`); a const-generic impl's associated const that is its parameter, through an alias and a
// qualified path, in a type's const argument and an array length (`<U128>::LIMBS / 2`); and a GAT of lifetimes
// only named without them before an associated fn, in an expression (`<F as Form>::Multiplier::from(p)`, with a
// turbofish `::tagged::<u8>(p)`)
use std::fmt::Debug;

const fn u32_to_usize(n: u32) -> usize {
    const {
        assert!(usize::BITS >= u32::BITS, "usize too small");
    }

    n as usize
}

pub const fn nlimbs(bits: u32) -> usize {
    u32_to_usize(bits.div_ceil(64))
}

#[derive(Clone, Copy, Debug)]
pub struct Uint<const LIMBS: usize> {
    limbs: [u64; LIMBS],
}

impl<const LIMBS: usize> Uint<LIMBS> {
    pub const LIMBS: usize = LIMBS;
    pub const BYTES: usize = LIMBS * 8;
}

pub type U64 = Uint<{ nlimbs(64) }>;
pub type U128 = Uint<{ nlimbs(128) }>;
pub type U256 = Uint<{ nlimbs(256) }>;

#[derive(Clone, Copy, Debug)]
pub struct Signed<const N: i8>;

impl<const N: i8> Signed<N> {
    pub const TWICE: i16 = N as i16 * 2;
}

pub trait Split<const N: usize> {
    type Output;
    fn split(&self) -> (Self::Output, Self::Output);
}

pub trait SplitEven {
    type Output;
}

impl Split<{ <U128>::LIMBS / 2 }> for U128 {
    type Output = Uint<{ <U128>::LIMBS / 2 }>;
    fn split(&self) -> (U64, U64) {
        (Uint { limbs: [self.limbs[0]] }, Uint { limbs: [self.limbs[1]] })
    }
}

impl SplitEven for U256 {
    type Output = Uint<{ <U256>::LIMBS / 2 }>;
}

pub trait Multiply<'a>: Sized {
    fn from_params(p: &'a u32) -> Self;
    fn get(&self) -> u32;
    fn tagged<T: Default>(p: &'a u32) -> (Self, T) {
        (Self::from_params(p), T::default())
    }
}

pub trait Form {
    type Multiplier<'a>: Debug + Multiply<'a>;
}

#[derive(Debug)]
pub struct FixedMultiplier<'a>(&'a u32);

impl<'a> Multiply<'a> for FixedMultiplier<'a> {
    fn from_params(p: &'a u32) -> Self {
        FixedMultiplier(p)
    }
    fn get(&self) -> u32 {
        *self.0 * 2
    }
}

impl<'a> From<&'a u32> for FixedMultiplier<'a> {
    fn from(p: &'a u32) -> Self {
        FixedMultiplier(p)
    }
}

pub struct Fixed;

impl Form for Fixed {
    type Multiplier<'a> = FixedMultiplier<'a>;
}

fn run<F: Form>(p: &u32) -> u32
where
    for<'a> F::Multiplier<'a>: From<&'a u32>,
{
    let m = <F as Form>::Multiplier::from_params(p);
    let n = <F as Form>::Multiplier::from(p);
    let (t, z) = <F as Form>::Multiplier::tagged::<u8>(p);
    m.get() + n.get() + t.get() + u32::from(z)
}

const K: usize = U256::LIMBS;
const J: usize = <Uint<6>>::BYTES / 2;

fn main() {
    let x = U128 { limbs: [1, 2] };
    let y: <U256 as SplitEven>::Output = Uint { limbs: [7, 8] };
    println!("{:?} {:?} {} {}", x.split(), y, <U256>::LIMBS, U64::BYTES);
    let a = [0u8; U128::LIMBS];
    let b: [i16; Signed::<-3>::TWICE.unsigned_abs() as usize] = [5; 6];
    println!("{K} {J} {a:?} {b:?} {}", Signed::<-3>::TWICE);
    println!("{}", run::<Fixed>(&21));
}
