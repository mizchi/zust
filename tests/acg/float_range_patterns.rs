// Range patterns of floats: `a..=b`, `a..b`, `..b` and `a..`, each the float's ordered comparisons, which a NaN
// fails (as rustc 1.97).
fn f(x: f64) -> u8 {
    match x {
        1.0..=2.0 => 1,
        2.5..3.0 => 2,
        ..-1.0 => 3,
        10.0.. => 4,
        _ => 0,
    }
}

fn g(x: f32) -> bool {
    matches!(x, 0.0..=0.5)
}

fn main() {
    for x in [0.5, 1.0, 1.5, 2.0, 2.2, 2.5, 2.9, 3.0, -1.0, -1.5, 10.0, 1e9, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        print!("{} ", f(x));
    }
    println!();
    println!("{} {} {}", g(0.25), g(0.75), g(f32::NAN));
}
