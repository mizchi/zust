fn chunks(number: u32) -> u32 {
    let count = number.ilog2() / 7 + 1;
    let mut result = 0;
    for shift in (0..count).rev() {
        result += (number >> (shift * 7)) & 0x7f;
    }
    result
}

fn decimal_places(number: u64) -> u32 {
    let count = number.ilog10() + 1;
    let mut result = 0;
    for _ in 0..count {
        result += 1;
    }
    result
}

fn main() {
    assert_eq!(chunks(128), 1);
    assert_eq!(chunks(129), 2);
    assert_eq!(decimal_places(1234), 4);
}
