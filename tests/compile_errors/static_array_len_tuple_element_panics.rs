const fn fail() -> u8 { panic!("bad") }
static E: usize = [(fail(), 1u8)].len();
fn main() { println!("{E}"); }
