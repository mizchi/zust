use std::time::Duration;

fn main() {
    let delay = Duration::new(2, 700_000_000);
    assert_eq!(delay.mul_f32(3.14), Duration::new(8, 478_000_283));
    assert_eq!(delay.mul_f32(0.0), Duration::ZERO);
    assert_eq!(delay.mul_f32(-0.0), Duration::ZERO);
    assert_eq!(Duration::from_secs_f64(1.0 / 1024.0), Duration::from_nanos(976_562));
    assert_eq!(Duration::from_secs_f64(3.0 / 1024.0), Duration::from_nanos(2_929_688));
    assert_eq!(Duration::from_secs_f32(3.0 / 1024.0), Duration::from_nanos(2_929_688));
    assert_eq!(Duration::from_secs_f64(0.999_999_999_6), Duration::from_secs(1));
}
