// A static built by a const fn's statements (num-bigint's `generate_radix_bases`, issue 898): an array of tuples set
// element by element, `while let Some(b) = x.checked_mul(y)` with a `break`, `if let` of a checked operation,
// `is_power_of_two`, and a local whose written type is an alias
type Digit = u64;
const MAX: Digit = !0;

const fn radix_bases(max: Digit) -> [(Digit, usize); 257] {
    let mut bases = [(0, 0); 257];
    let mut radix: Digit = 3;
    while radix < 256 {
        if !radix.is_power_of_two() {
            let mut power = 1;
            let mut base = radix;
            while let Some(b) = base.checked_mul(radix) {
                if b > max {
                    break;
                }
                base = b;
                power += 1;
            }
            bases[radix as usize] = (base, power)
        }
        radix += 1;
    }
    bases
}

const fn checked_table() -> [(u8, i16, u32); 6] {
    let mut t = [(0, 0, 0), (1, 1, 1), (2, 2, 2), (3, 3, 3), (4, 4, 4), (5, 5, 5)];
    let mut i: u8 = 0;
    while i < 6 {
        let mut hits: u32 = 0;
        if let Some(x) = i.checked_sub(2) {
            hits += 1;
            t[i as usize] = (x, -1, hits);
        }
        if let Some(y) = 250u8.checked_add(i) {
            hits += 10;
            t[i as usize] = (y, 7, hits);
        }
        if let Some(_) = (-32768i16).checked_div(i as i16 - 1) {
            hits += 100;
        }
        if let Some(_) = (-128i8).checked_rem(i as i8 - 1) {
            hits += 10000;
        }
        if let None = 1u32.checked_shl(30 + i as u32) {
            hits += 1000;
        }
        let a = t[i as usize].0;
        t[i as usize] = (a, t[i as usize].1, hits);
        i += 1;
    }
    t
}

const fn wide() -> [u128; 3] {
    let mut out = [0u128; 3];
    let mut x: u128 = 3;
    let mut n = 0;
    while let Some(y) = x.checked_mul(x) {
        x = y;
        n += 1;
    }
    out[0] = x;
    out[1] = n;
    out[2] = match 2u128.checked_pow(127) { Some(v) => v, None => 0 };
    out
}

static BASES: [(Digit, usize); 257] = radix_bases(MAX);
static CHECKED: [(u8, i16, u32); 6] = checked_table();
static WIDE: [u128; 3] = wide();

fn main() {
    println!("{:?} {:?} {:?} {:?} {:?}", BASES[3], BASES[10], BASES[255], BASES[4], BASES[16]);
    let sum: u128 = BASES.iter().map(|&(b, p)| b as u128 % 1_000_003 + p as u128).sum();
    println!("{sum}");
    println!("{:?}", CHECKED);
    println!("{:?}", WIDE);
}
