// The two values just above a midpoint distinguish direct rounding to
// binary32 from rounding via binary64, and exercise the sticky tail.
fn main() {
    for s in [
        "4.5e1", ".125", "-0", "-0.0e99999999999", "0.30000000000000004",
        "1.000000059604644775390625", "1.000000059604644775390626",
        "1e-45", "3.4028235e38", "2.2250738585072014e-308",
        "1.7976931348623157e308", "1.7976931348623159e308",
        "2.4703282292062327e-324", "2.4703282292062328e-324",
        "-infinity", "+INF", "1e-999999999999999",
    ] {
        let a = s.parse::<f32>().unwrap();
        let b = s.parse::<f64>().unwrap();
        println!("{} {} {:?} {:?}", a.to_bits(), b.to_bits(), a, b);
    }
    let tail = format!("1.00000000000000011102230246251565404236316680908203125{}1", "0".repeat(850));
    println!("{}", tail.parse::<f64>().unwrap().to_bits());
    println!("{} {}", "nAn".parse::<f32>().unwrap().is_nan(), "1e-".parse::<f64>().is_err());
    println!("{}", 0.1f64 + 0.2);
}
