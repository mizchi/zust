// An inline const block in a const fn the const argument of a type alias calls (crypto-bigint's u32_to_usize,
// `const { assert!(usize::BITS >= u32::BITS) }`, under `type U256 = Uint<{ nlimbs(256) }>`)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limb(pub u64);
impl Limb {
    pub const BITS: u32 = 64;
    pub const BYTES: usize = 8;
    pub const LOG2_BITS: u32 = u32_bits(Self::BITS - 1);
}
pub(crate) const fn u32_bits(n: u32) -> u32 {
    u32::BITS - n.leading_zeros()
}
const fn div_ceil_pow2(n: u32, log2: u32) -> u32 {
    let mask = (1 << log2) - 1;
    (n >> log2).wrapping_add(((n & mask).wrapping_add(mask)) >> log2)
}
const fn u32_to_usize(n: u32) -> usize {
    const {
        assert!(usize::BITS >= u32::BITS, "usize too small");
    }
    n as usize
}
pub(crate) const fn to_limbs_u32(nbits: u32) -> u32 {
    div_ceil_pow2(nbits, Limb::LOG2_BITS)
}
pub(crate) const fn to_limbs(nbits: u32) -> usize {
    u32_to_usize(to_limbs_u32(nbits))
}
pub const fn nlimbs(bits: u32) -> usize {
    to_limbs(bits)
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Uint<const LIMBS: usize> {
    pub limbs: [Limb; LIMBS],
}
pub type U64 = Uint<{ nlimbs(64) }>;
pub type U256 = Uint<{ nlimbs(256) }>;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Params<U> {
    pub one: U,
    pub mod_inv: U64,
}
fn main() {
    const N: usize = const { 2 };
    let bytes = [0u8; N];
    assert_eq!(bytes.len(), 2);
    let p = Params { one: U256 { limbs: [Limb(1); 4] }, mod_inv: U64 { limbs: [Limb(7)] } };
    println!("{} {} {:?}", nlimbs(64), nlimbs(130), p);
}
