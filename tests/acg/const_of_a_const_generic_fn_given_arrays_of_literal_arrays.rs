// A constant whose initializer gives a const generic fn arrays of arrays of integer literals, rav1e's
// `const default_partition_w8_cdf: [[u16; 4]; N] = cdf_2d([[19132, 25510, 30392], ..])`: the literals are of the
// parameter's element type, `vars: [[u16; VARS]; ROWS]`, not i32s

const fn invert<const VARS: usize, const LEN: usize>(vars: [u16; VARS]) -> [u16; LEN] {
    let mut out = [0; LEN];
    let mut i = 0;
    while i < VARS {
        out[i] = 32768 - vars[i];
        i += 1;
    }
    out
}

const fn invert_2d<const VARS: usize, const LEN: usize, const ROWS: usize>(
    vars: [[u16; VARS]; ROWS],
) -> [[u16; LEN]; ROWS] {
    let mut out = [[0u16; LEN]; ROWS];
    let mut r = 0;
    while r < ROWS {
        out[r] = invert(vars[r]);
        r += 1;
    }
    out
}

const ROWS: usize = 2;
const SMALL: [[u16; 4]; ROWS] = invert_2d([[19132, 25510, 30392], [9896, 18783, 25853]]);
const WIDE: [[u16; 3]; 3] = invert_2d([[100, 200], [300, 400], [500, 600]]);

fn main() {
    println!("{:?} {:?}", SMALL, WIDE[2]);
}
