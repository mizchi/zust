const fn table() -> [[u8; 3]; 256] {
    let mut buf = [[0; 3]; 256];
    let mut i = 0;
    while i < 256 {
        buf[i] = [
            b'0' + (i / 100) as u8,
            b'0' + ((i / 10) % 10) as u8,
            b'0' + (i % 10) as u8,
        ];
        i += 1;
    }
    buf
}
const CODE: [[u8; 3]; 256] = table();
enum Side {
    Left,
    Right,
}
const fn make(c: u8, side: Side) -> [u8; 4] {
    let mut buf = match side {
        Side::Left => *b"L---",
        Side::Right => *b"R---",
    };
    let digits = CODE[c as usize];
    buf[1] = digits[0];
    buf[2] = digits[1];
    buf[3] = digits[2];
    buf
}
struct Label<const C: u8>;
impl<const C: u8> Label<C> {
    const BYTES: [u8; 4] = make(C, Side::Left);
    const OTHER: [u8; 4] = make(C, Side::Right);
}
const fn text(b: &'static [u8]) -> &'static str {
    match std::str::from_utf8(b) {
        Ok(s) => s,
        Err(_) => panic!(),
    }
}
trait Tag {
    const LEFT: &'static str;
    const RIGHT: &'static str;
}
impl<const C: u8> Tag for Label<C> {
    const LEFT: &'static str = text(&Self::BYTES);
    const RIGHT: &'static str = text(&Self::OTHER);
}
fn label(i: usize) -> &'static str {
    match i {
        0 => Label::<39>::LEFT,
        1 => Label::<40>::RIGHT,
        2 => Label::<41>::LEFT,
        _ => "miss",
    }
}
fn main() {
    for i in 0..3 {
        println!("{}", label(i));
    }
}
