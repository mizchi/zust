use core::ffi::{c_int, c_uint};

fn main() {
    let good: i64 = 42;
    let too_big: i64 = 1 << 42;
    let negative: i64 = -1;
    println!(
        "{} {} {} {}",
        c_uint::try_from(good).unwrap(),
        c_uint::try_from(too_big).is_err(),
        c_uint::try_from(negative).is_err(),
        c_int::try_from(negative).unwrap(),
    );
}
