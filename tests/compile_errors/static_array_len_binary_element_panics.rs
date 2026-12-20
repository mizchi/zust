const fn fail() -> u8 { panic!("bad") }
static C: usize = [fail() + 1].len();
fn main() { println!("{C}"); }
