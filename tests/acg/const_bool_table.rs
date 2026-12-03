macro_rules! table {
    ($($p:pat_param)|+) => {{
        const fn make_table() -> [bool; 256] {
            let mut values = [false; 256];
            let mut i = 0;
            while i < 256 {
                values[i] = !matches!(i as u8, $($p)|+);
                values[i] = !values[i];
                i += 1;
            }
            values
        }
        make_table()
    }};
}

static ALLOWED: [bool; 256] = table!(b'\t' | b' '..=0x7e | 0x80..=0xff);

fn main() {
    for i in 0..ALLOWED.len() {
        assert_eq!(ALLOWED[i], i == 9 || i >= 32 && i != 127);
    }
}
