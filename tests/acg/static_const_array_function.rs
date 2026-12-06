const fn build_table(shift: u32) -> [i16; 4] {
    let mut table = [0; 4];
    let mut i = 0;
    while i < table.len() {
        table[i] = (i as i16 - 2) << shift;
        i += 1;
    }
    table
}

static TABLE: [i16; 4] = build_table(3);

fn main() {
    println!("{:?}", TABLE);
}
