static X: u32 = 5;
struct P { p: &'static u32, n: u32 }
fn f() -> &'static P { &P { p: &X, n: 1 } }
fn main() { println!("{}", f().n); }
