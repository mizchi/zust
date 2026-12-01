struct N(u64);
impl N {
    fn low(&self) -> f32 {
        const MUL: f32 = 1.0 / (1u64 << 63) as f32;
        (self.0 >> 1) as f32 * MUL
    }
    fn high(&self) -> f64 {
        const MUL: f64 = 1.0 / (1u64 << 63) as f64;
        (self.0 >> 1) as f64 * MUL
    }
}
fn main() {
    const BOTH: f32 = -1.0 / 4.0;
    let reference: f32 = -1.0 * &4.0f32;
    assert_eq!(BOTH, -0.25f32);
    assert_eq!(reference, -4.0f32);
    let n = N(u64::MAX);
    println!("{} {}", n.low().to_bits(), n.high().to_bits());
}
