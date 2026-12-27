const fn to_bytes<const N: usize>(ch: char) -> [u8; N] {
    assert!(ch.len_utf8() == N);
    let mut bytes = [0u8; N];
    ch.encode_utf8(&mut bytes);
    bytes
}
const BYTES: [u8; 3] = to_bytes('\u{FFFD}');
const FIRST: u8 = BYTES[0];
const DEL: u8 = 0x7f;
struct Table([bool; 5]);
impl Table {
    const fn new(bytes: [bool; 5]) -> Self {
        let mut table = Self([false; 5]);
        let mut i = 0;
        loop {
            table.0[i] = bytes[i];
            i += 1;
            if i == 5 {
                break;
            }
        }
        table
    }
}
static TABLE: Table = Table::new([
    matches!(1u8, 0 | FIRST),
    matches!(0xefu8, 0 | FIRST),
    matches!(0xefu8, FIRST),
    matches!(127u8, DEL | FIRST),
    matches!(2u8, 1..=5 | FIRST),
]);
fn main() {
    println!(
        "{} {} {} {} {}",
        TABLE.0[0], TABLE.0[1], TABLE.0[2], TABLE.0[3], TABLE.0[4]
    );
}
