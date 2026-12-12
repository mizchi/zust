const fn residue(value: i8, divisor: i8) -> i8 {
    value.rem_euclid(divisor)
}

static SIGNED: [i8; 4] = [
    residue(-7, 4),
    residue(-7, -4),
    residue(-1, i8::MIN),
    residue(i8::MIN, 3),
];
static UNSIGNED: u128 = u128::MAX.rem_euclid((1u128 << 127) + 1);
const SIZE: usize = (-8i64).rem_euclid(5) as usize;
static ARRAY: [u8; SIZE] = [1; SIZE];

fn main() {
    println!("{SIGNED:?} {UNSIGNED} {ARRAY:?}");
}
