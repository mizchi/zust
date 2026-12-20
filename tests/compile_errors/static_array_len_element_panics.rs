const fn fail() -> u8 { panic!("bad") }
static B: usize = [fail()].len();
fn main() { println!("{}", B); }
