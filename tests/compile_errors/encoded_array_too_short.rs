const fn chars(c: char) -> [u8; 1] {
    let mut b = [0u8; 1];
    c.encode_utf8(&mut b);
    b
}
const DATA: [u8; 1] = chars('é');
struct Table([bool; 1]);
impl Table {
    const fn new(src: [bool; 1]) -> Self {
        let mut v = Self([false]);
        v.0[0] = src[0];
        v
    }
}
const FIRST: u8 = DATA[0];
static MATCH: Table = Table::new([matches!(0xefu8, FIRST)]);
fn main() {
    println!("{}", MATCH.0[0]);
}
