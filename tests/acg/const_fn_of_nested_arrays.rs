// Const fns over arrays of arrays whose lengths only the arguments give, each calling the one of a dimension less
// (rav1e's `cdf_2d` .. `cdf_5d`).
const fn cdf<const VARS: usize, const LEN: usize>(vars: [u16; VARS]) -> [u16; LEN] {
    assert!(LEN > VARS);
    let mut out = [0; LEN];
    let mut i = 0;
    while i < vars.len() {
        assert!(vars[i] <= 32768);
        out[i] = 32768 - vars[i];
        i += 1;
    }
    out
}

const fn cdf_2d<const VARS: usize, const LEN: usize, const N: usize>(vars: [[u16; VARS]; N]) -> [[u16; LEN]; N] {
    let mut out = [[0u16; LEN]; N];
    let mut c = 0;
    while c < vars.len() {
        out[c] = cdf(vars[c]);
        c += 1;
    }
    out
}

const fn cdf_3d<const VARS: usize, const LEN: usize, const N: usize, const M: usize>(
    vars: [[[u16; VARS]; N]; M],
) -> [[[u16; LEN]; N]; M] {
    let mut out = [[[0u16; LEN]; N]; M];
    let mut c = 0;
    while c < vars.len() {
        out[c] = cdf_2d(vars[c]);
        c += 1;
    }
    out
}

const fn transposed(m: [[i8; 3]; 2]) -> [[i8; 2]; 3] {
    let mut out = [[0; 2]; 3];
    let mut i = 0;
    while i < 2 {
        let mut j = 0;
        while j < 3 {
            out[j][i] = m[i][j];
            j += 1;
        }
        i += 1;
    }
    out
}

const M: [[i8; 3]; 2] = [[1, -2, 3], [4, 5, -6]];

static ONE: [u16; 4] = cdf([100, 200]);
static NONE: [u16; 2] = cdf([]);
static TWO: [[u16; 3]; 2] = cdf_2d([[1000], [2000]]);
static THREE: [[[u16; 3]; 2]; 2] = cdf_3d([[[128 * 125, 2], [3, 4]], [[5, 6], [7, 32768]]]);
static MIXED: [[[u16; 3]; 1]; 2] = [cdf_2d([[1, 2]]), cdf_2d([[3, 4]])];
static T: [[i8; 2]; 3] = transposed(M);
static BACK: [[i8; 3]; 2] = M;

struct Tables {
    a: [[u16; 3]; 2],
    b: [u16; 2],
}

static TABLES: Tables = Tables {
    a: cdf_2d([[7, 8], [9, 10]]),
    b: cdf([11]),
};

fn main() {
    println!("{:?} {:?}", ONE, NONE);
    println!("{:?}", TWO);
    println!("{:?}", THREE);
    println!("{:?}", MIXED);
    println!("{:?} {:?}", T, BACK);
    println!("{:?} {:?}", TABLES.a, TABLES.b);
}
