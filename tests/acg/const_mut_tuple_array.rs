struct Table([bool; 4]);
impl Table {
    const fn new(bytes: [bool; 4]) -> Self {
        let mut table = Self([false; 4]);
        let mut any = false;
        let mut i = 0;
        loop {
            let matched = bytes[i];
            table.0[i] = !table.0[i] && matched;
            if matched {
                any = true;
            }
            i += 1;
            if i == 4 {
                break;
            }
        }
        assert!(any, "no matches");
        table
    }
}
static TEST: Table = Table::new([
    b'A'.is_ascii_alphabetic(),
    b'0'.is_ascii_alphabetic(),
    b'7'.is_ascii_digit(),
    200u8.is_ascii(),
]);
static FLAGS: [bool; 7] = [
    0u8.is_ascii_control(),
    b'!'.is_ascii_graphic(),
    b'F'.is_ascii_hexdigit(),
    b'a'.is_ascii_lowercase(),
    b'A'.is_ascii_uppercase(),
    b'/'.is_ascii_punctuation(),
    b' '.is_ascii_whitespace(),
];
static UPPER: u8 = b'q'.to_ascii_uppercase();
fn main() {
    println!("{:?} {:?} {}", TEST.0, FLAGS, UPPER);
}
