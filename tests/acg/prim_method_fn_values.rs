#[inline(always)]
fn apply3(x: f64, fma: fn(f64, f64, f64) -> f64) -> f64 { fma(x, 2.0, 1.0) }
fn apply1(x: f32, r: impl Fn(f32) -> f32) -> f32 { r(x) }
fn main() {
    println!("{}", apply3(3.0, f64::mul_add));
    println!("{}", apply1(2.5, f32::sqrt));
    println!("{}", apply1(2.5, f32::round_ties_even));
    println!("{} {}", 2.5f64.round_ties_even(), 3.5f32.round_ties_even());
    let v: Vec<f64> = [1.5f64, 2.25].iter().map(|x| x.mul_add(2.0, 0.5)).collect();
    println!("{v:?}");
    more();
}
fn more() {
    let (s, c) = 0.5f64.sin_cos();
    let (s2, c2) = 1.25f32.sin_cos();
    let a = 2.0f64;
    let r = &a;
    println!("{s:.6} {c:.6} {s2:.5} {c2:.5} {:?}", r.sin_cos());
    for x in [-2.5f64, -1.5, -0.5, 0.5, 1.5, 2.5, 2.4, 2.6, 1e300, -0.0, f64::INFINITY] {
        print!("{} ", x.round_ties_even());
    }
    println!();
    let f: fn(u32, u32) -> u32 = u32::wrapping_add;
    let m = [3.0f64, 1.0, 2.0].iter().copied().fold(f64::MIN, f64::max);
    println!("{} {} {}", f(u32::MAX, 2), m, [1i32, 5, -3].iter().copied().fold(0, i32::max));
    println!("{}", f32::NAN.round_ties_even().is_nan());
}
