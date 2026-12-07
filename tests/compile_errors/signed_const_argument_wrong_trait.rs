const BELOW: i128 = -1;
trait Tag<const N: usize> { fn number(&self) -> u8; }
struct Number;
impl Tag<{ BELOW }> for Number { fn number(&self) -> u8 { 15 } }
fn main() { println!("{}", Number.number()); }
