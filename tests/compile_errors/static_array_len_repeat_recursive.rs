const fn recurse() -> usize { [0u8; recurse()].len() }
static N: usize = recurse();
fn main() { println!("{}", N); }
