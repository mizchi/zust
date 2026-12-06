const fn classify(value: u8) -> Option<u8> {
    match value {
        0..=2 => Some(value + 7),
        _ => None,
    }
}

const fn build_table() -> [i16; 5] {
    let mut table = [0; 5];
    let mut i = 0;
    while i < table.len() {
        table[i] = match classify(i as u8) {
            Some(8) => 50,
            Some(value) if value > 8 => value as i16 * 2,
            Some(value) => value as i16,
            None => -1,
        };
        i += 1;
    }
    table
}

static TABLE: [i16; 5] = build_table();

fn main() {
    println!("{:?}", TABLE);
}
