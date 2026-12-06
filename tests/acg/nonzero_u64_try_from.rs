use std::num::{NonZeroU64, TryFromIntError};

type Conversion = <NonZeroU64 as TryFrom<u64>>::Error;

fn convert(input: u64) -> Result<NonZeroU64, Conversion> {
    input.try_into()
}

fn main() {
    let direct: Result<_, TryFromIntError> = NonZeroU64::try_from(41u64);
    println!("{} {} {}", direct.unwrap().get(), convert(31).unwrap().get(), convert(0).is_err());
}
