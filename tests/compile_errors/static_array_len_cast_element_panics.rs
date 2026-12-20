const fn fail() -> u8 { panic!("bad") }
static B: usize = [fail() as u16].len();
fn main() { println!("{B}"); }
