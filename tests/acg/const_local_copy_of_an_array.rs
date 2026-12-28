// A local of a const fn that is a copy of an array parameter or of another local, `let mut r = s;` (rav1e's `invert`).
const fn invert<const N: usize>(scan: [u16; N]) -> [u16; N] {
    let mut iscan = scan;
    let mut i = 0;
    while i < N {
        iscan[scan[i] as usize] = i as u16;
        i += 1;
    }
    iscan
}

const fn first_is_nine(s: [u8; 3]) -> [u8; 3] {
    let a = s;
    let mut b = (a);
    b[0] = 9;
    // (the copy changed alone)
    [b[0], a[0], b[2]]
}

const fn flags(s: [bool; 2]) -> [bool; 2] {
    let mut r = s;
    r[1] = !s[1];
    r
}

static SCAN: [u16; 4] = [2, 0, 3, 1];
static ISCAN: [u16; 4] = invert(SCAN);
static NINE: [u8; 3] = first_is_nine([1, 2, 3]);
static FLAGS: [bool; 2] = flags([true, false]);

fn main() {
    println!("{:?} {:?} {:?} {:?}", SCAN, ISCAN, NINE, FLAGS);
}
