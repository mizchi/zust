use std::num::{NonZeroU32, NonZeroUsize, TryFromIntError};

fn narrow(value: NonZeroUsize) -> Result<NonZeroU32, TryFromIntError> {
    value.try_into()
}

fn main() {
    let value = NonZeroUsize::new(123).unwrap();
    let narrowed: NonZeroU32 = value.try_into().unwrap();
    assert_eq!(narrowed.get(), 123);
    assert_eq!(narrow(value).unwrap(), narrowed);

    if usize::BITS > u32::BITS {
        let too_large = NonZeroUsize::new((1u64 << 32) as usize).unwrap();
        assert!(narrow(too_large).is_err());
    }
}
