const fn bits_of<T>() -> usize { core::mem::size_of::<T>().saturating_mul(8) }
const D: usize = bits_of::<usize>() / 3;
const M: usize = bits_of::<usize>() % 3;
const W: usize = D + (M != 0) as usize;
const A: u8 = 200u8.saturating_add(100);
const B: u8 = 5u8.saturating_sub(9);
const C: i8 = (-100i8).saturating_mul(2);
const E: i64 = i64::MAX.saturating_add(1);
const F: u128 = u128::MAX.saturating_mul(3);
const G: i128 = i128::MIN.saturating_sub(1);
fn main() {
    let txt: [u8; W + 2] = [b'0'; W + 2];
    println!("{} {} {} {} {} {} {} {} {}", D, M, W, txt.len(), A, B, C, E, F == u128::MAX);
    println!("{}", G == i128::MIN);
}
