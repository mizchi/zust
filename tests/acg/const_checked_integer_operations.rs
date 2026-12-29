// A checked operation's Option and the method that takes its value in constants and array lengths, as crypto-bigint's
// `(size as u32).checked_mul(n).expect("u32 overflow")` behind an associated constant
const PRODUCT: u32 = 5u32.checked_mul(3).expect("too large");
const SUM: usize = 4usize.checked_add(2).unwrap();
const DIFFERENCE: i64 = 9i64.checked_sub(10).unwrap();
const WIDE: u128 = u128::MAX.checked_sub(1).unwrap();
const REMAINDER: u16 = 17u16.checked_rem(5).unwrap();
const OVERFLOWS: [bool; 6] = [
    200u8.checked_add(100).is_none(),
    200u8.checked_add(55).is_some(),
    i32::MIN.checked_div(-1).is_none(),
    i8::MIN.checked_rem(-1).is_none(),
    7u64.checked_div(0).is_none(),
    u128::MAX.checked_mul(2).is_some(),
];

const fn mul(size: usize, n: u32) -> u32 {
    if cfg!(debug_assertions) {
        (size as u32).checked_mul(n).expect("u32 overflow")
    } else {
        size as u32 * n
    }
}

struct Number<const LIMBS: usize>;

impl<const LIMBS: usize> Number<LIMBS> {
    const BITS: u32 = mul(LIMBS, 64);
}

struct Bytes([u8; mul(3, 2) as usize]);

static TABLE: [u8; SUM] = [1; SUM];

fn main() {
    let bytes = [0u8; Number::<4>::BITS as usize / 8];
    println!("{PRODUCT} {SUM} {DIFFERENCE} {WIDE} {REMAINDER} {OVERFLOWS:?}");
    println!("{} {} {}", bytes.len(), Bytes([0; 6]).0.len(), TABLE.len());
}
