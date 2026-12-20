fn cmp<const K: u64>(w: f64) -> bool {
    const MASK: u64 = 0x1fff_ffff;
    const HALF: u64 = 0x1000_0000;
    (w.to_bits() & MASK).wrapping_sub(HALF - K) <= 2 * K
}
fn main() {
    println!("{}", cmp::<3>(1.0));
}
