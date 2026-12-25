macro_rules! limit {
    ($n:ident, $t:ty, $width:expr) => {
        fn $n() -> bool {
            const BITS: u32 = $width;
            <$t>::BITS > BITS
        }
    };
}
limit!(small, u32, 12);
limit!(large, u64, 64);
fn main() {
    println!("{} {}", small(), large());
}
