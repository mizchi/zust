const N: usize = 3;
fn f() -> &'static [u8; 2] { &[0; N] }
fn main() { println!("{:?}", f()); }
