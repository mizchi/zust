const FIRST: u16 = 0xef;
struct Table([bool; 1]);
impl Table {
    const fn new(src: [bool; 1]) -> Self {
        let mut v = Self([false]);
        v.0[0] = src[0];
        v
    }
}
static MATCH: Table = Table::new([matches!(0xefu8, FIRST)]);
fn main() {
    println!("{}", MATCH.0[0]);
}
