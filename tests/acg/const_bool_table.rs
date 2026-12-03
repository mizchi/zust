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

const OFF: bool = false;
static ANNOTATED: [bool; 1] = {
    let mut table: [bool; 1] = [true & false; 1];
    table[0] = !table[0];
    table[0] = table[0] == true;
    table
};
static EXPECTED_BOOL: [bool; 1] = {
    let mut table = [OFF];
    table[0] = !table[0];
    table[0] = table[0] == true;
    table
};
static INTERMEDIATE_BOOL: [u8; 3] = {
    let mut annotated: [bool; 1] = [true ^ true];
    annotated[0] = !annotated[0];
    let mut named = [OFF];
    named[0] = !named[0];
    let mut bits = [!(!OFF | true); 1];
    bits[0] = !bits[0];
    let values = [(annotated[0] == true) as u8, (named[0] == true) as u8, (bits[0] == true) as u8];
    values
};

fn main() {
    for i in 0..ALLOWED.len() {
        assert_eq!(ALLOWED[i], i == 9 || i >= 32 && i != 127);
    }
    assert_eq!(ANNOTATED, [true]);
    assert_eq!(EXPECTED_BOOL, [true]);
    assert_eq!(INTERMEDIATE_BOOL, [1, 1, 1]);
}
