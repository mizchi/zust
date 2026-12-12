use std::convert::{Infallible, TryInto};
use std::num::TryFromIntError;

fn signed_to_usize(value: i32) -> Result<usize, TryFromIntError> {
    TryInto::<usize>::try_into(value)
}

fn widen(value: i16) -> Result<i64, Infallible> {
    <i16 as core::convert::TryInto<i64>>::try_into(value)
}

fn main() {
    let direct = std::convert::TryInto::<usize>::try_into((-4i16).abs()).unwrap();
    let converted = TryInto::<usize>::try_into(value_from_call()).expect("fits") / 8;
    println!("{} {} {} {} {}", signed_to_usize(24).unwrap(), signed_to_usize(-1).is_err(), widen(-36).unwrap(), direct, converted);
}

fn value_from_call() -> i32 {
    32
}
