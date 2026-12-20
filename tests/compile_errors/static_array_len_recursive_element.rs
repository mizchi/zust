const fn recurse() -> usize { [recurse()].len() }
static N: usize = recurse();
fn main() { println!("{}", N); }
