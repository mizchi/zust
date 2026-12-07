use std::num::{NonZero, NonZeroI16, NonZeroU64, TryFromIntError};

type Conversion = <NonZeroU64 as TryFrom<u64>>::Error;

mod platform {
    pub type ErrorCode = std::num::NonZeroI32;
}

type ErrorCode = platform::ErrorCode;
type BitMask = std::num::NonZeroU16;
const PERMISSION_DENIED: ErrorCode = unsafe { ErrorCode::new_unchecked(-13) };

fn convert(input: u64) -> Result<NonZeroU64, Conversion> {
    input.try_into()
}

const SIGNED: NonZero<i16> = unsafe { NonZero::new_unchecked(-32i16) };
const MAX_LOG: u32 = NonZeroU64::MAX.ilog2();

fn main() {
    let direct: Result<_, TryFromIntError> = NonZeroU64::try_from(41u64);
    println!("{} {} {}", direct.unwrap().get(), convert(31).unwrap().get(), convert(0).is_err());
    let as_alias: NonZeroI16 = SIGNED;
    let as_generic: NonZero<u64> = NonZeroU64::new(255).unwrap();
    println!("{} {:x} {}", as_alias.get(), as_generic, NonZero::<u64>::new(0).is_none());
    println!("{} {:?} {}", NonZeroU64::MAX, NonZero::new(9u32), MAX_LOG);
    println!("{} {} {}", PERMISSION_DENIED.get(), BitMask::new(65530u16).unwrap().get(),
        ErrorCode::new(0).is_none());
}
