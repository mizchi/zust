// A const fn's table filled from a local array of tuples whose integers take their type from a later write, and one
// that starts from another const fn's array (zune-inflate's `construct_litlen_decode_table`).
const LITERAL: u32 = 0x8000_0000;

const fn table() -> [u32; 8] {
    let mut results: [u32; 8] = [0; 8];
    let mut i = 0;
    while i < 3 {
        results[i] = ((i as u32) << 16) | LITERAL;
        i += 1;
    }
    results[i] = 7;
    i += 1;
    let base_and_bits = [(003, 0), (004, 1), (131, 5), (258, 0)];
    let mut j = 0;
    while i < 8 {
        let (length_base, extra_bits) = base_and_bits[j];
        results[i] = (length_base << 16) | extra_bits;
        i += 1;
        j += 1;
    }
    results
}

const fn stream_table() -> [u32; 8] {
    let mut results = table();
    let mut i = 0;
    while i < 3 {
        results[i] = ((i as u32) << 16) | 1 << 12;
        i += 1;
    }
    results
}

const fn grid() -> [[i8; 2]; 2] {
    let mut g = [[1; 2]; 2];
    g[1][0] = -5;
    g
}

const fn moved_grid() -> [[i8; 2]; 2] {
    let mut g: [[i8; 2]; 2] = grid();
    g[0][1] = 9;
    g
}

static TABLE: [u32; 8] = table();
static STREAM: [u32; 8] = stream_table();
static GRID: [[i8; 2]; 2] = moved_grid();

fn main() {
    println!("{:?}", TABLE);
    println!("{:?}", STREAM);
    println!("{:?}", GRID);
}
