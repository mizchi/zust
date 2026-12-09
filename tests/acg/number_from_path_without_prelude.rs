#![no_implicit_prelude]

use ::std::num::NonZero;

trait OtherFrom {
    fn from(value: NonZero<i64>) -> Self;
}

impl OtherFrom for i64 {
    fn from(value: NonZero<i64>) -> Self {
        value.get() + 1000
    }
}

fn input() -> NonZero<i64> {
    NonZero::new(2i64).unwrap()
}

fn main() {
    ::std::println!("{}", i64::from(input()));
}
