use std::mem::{size_of, MaybeUninit};
use std::num::{NonZeroI8, NonZeroI32, NonZeroU16, NonZeroU32, NonZeroU128, NonZeroUsize};

#[repr(transparent)]
struct Id(NonZeroU32);

const _: () = assert!(size_of::<Option<NonZeroU32>>() == 4);
const _: () = assert!(size_of::<Option<Id>>() == 4);
const _: () = assert!(size_of::<Option<NonZeroUsize>>() == size_of::<usize>());
static EMPTY: Option<NonZeroU32> = NonZeroU32::new(0);
static PRESENT: Option<NonZeroU32> = NonZeroU32::new(42);

fn main() {
    println!("{} {}", EMPTY.is_none(), PRESENT.unwrap().get());
    println!(
        "{} {} {} {} {} {} {}",
        size_of::<Option<NonZeroI8>>(),
        size_of::<Option<NonZeroU16>>(),
        size_of::<Option<NonZeroU32>>(),
        size_of::<Option<Id>>(),
        size_of::<Option<NonZeroU128>>(),
        size_of::<Option<Option<NonZeroU32>>>(),
        size_of::<Option<MaybeUninit<NonZeroU32>>>()
    );
    for n in [0, 1, -1, i32::MIN] {
        let value = NonZeroI32::new(n);
        println!("{} {}", value.is_some(), value.map(|v| v.get()).unwrap_or(0));
    }
    for n in [0, 1, 1u128 << 100, u128::MAX] {
        let value = NonZeroU128::new(n);
        println!("{} {}", value.is_some(), value.map(|v| v.get()).unwrap_or(0));
    }
}

mod local {
    #[repr(transparent)]
    struct NonZero<T>(T);
    const _: () = assert!(std::mem::size_of::<Option<NonZero<u32>>>() > 4);
}
