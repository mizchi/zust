fn select(value: f32) -> u32 {
    match value {
        0.0 => 1,
        -0.5 => 2,
        2.5f32 => 3,
        _ => 4,
    }
}
fn main() {
    println!("{} {} {} {}", select(-0.0), select(-0.5), select(2.5), select(f32::NAN));
    assert!(matches!((0.5f64, true), (0.5, true)));
}
