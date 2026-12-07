const BELOW: i128 = -1;
struct Number<const N: usize>;
fn consume(_: Number<{ BELOW }>) {}
fn main() { consume(Number); }
