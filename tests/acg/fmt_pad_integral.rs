use std::fmt;
struct N(i64);
impl fmt::Display for N {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let d = self.0.unsigned_abs().to_string();
        f.pad_integral(self.0 >= 0, "0d", &d)
    }
}
struct Prefixed;
impl fmt::Display for Prefixed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad_integral(false, "λ", "42")
    }
}
fn main() {
    println!("[{:#08}] [{:#8}] [{:*^#8}]", Prefixed, Prefixed, Prefixed);
    println!("[{}] [{}] [{:+}] [{:6}] [{:<6}] [{:06}] [{:#}] [{:#08}] [{:.1}]", N(42), N(-42), N(42), N(-42), N(42), N(-42), N(7), N(-7), N(123));
}
