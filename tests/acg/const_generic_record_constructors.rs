struct Verified<T>(T);

impl<T> Verified<T> {
    const unsafe fn new(value: T) -> Self {
        Self(value)
    }
}

enum Padding {
    Present,
}

struct Ranged<const LOW: u8, const HIGH: u8>(Verified<u8>, Padding);

impl<const LOW: u8, const HIGH: u8> Ranged<LOW, HIGH> {
    const MIN: Self = Self::new_static::<LOW>();
    const MAX: Self = Self::new_static::<HIGH>();

    const fn new_static<const VALUE: u8>() -> Self {
        const {
            assert!(LOW <= VALUE);
            assert!(VALUE <= HIGH);
        }
        unsafe { Self::new_unchecked(VALUE) }
    }

    const unsafe fn new_unchecked(value: u8) -> Self {
        const { assert!(LOW <= HIGH); }
        unsafe {
            core::hint::assert_unchecked(LOW <= value && value <= HIGH);
            Self(Verified::new(value), Padding::Present)
        }
    }
}

type Hours = Ranged<2, 23>;
struct Span<const N: u8>;
struct Check(Span<{ Hours::MIN.0.0 }>, Span<{ Hours::MAX.0.0 }>);

fn main() {
    let _ = Check(Span::<2>, Span::<23>);
}
