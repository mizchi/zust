const VALUES: [u32; 2] = [41, 1];

const SUM: u32 = {
    let mut i = 0;
    let mut total = 0;
    while i < VALUES.len() {
        total += VALUES[i];
        i += 1;
    }
    total
};

const FIRST: u32 = if VALUES.len() > 0 {
    let mut value = 0;
    value += VALUES[0];
    value
} else {
    0
};

fn main() {
    let i = 10u64;
    assert_eq!(i + u64::from(SUM), 52);
    assert_eq!(FIRST, 41);
}
