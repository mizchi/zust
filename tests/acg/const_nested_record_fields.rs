use core::num::{NonZero, NonZeroI32};

struct Date {
    year: NonZeroI32,
    day: NonZero<u16>,
}

struct Calendar {
    first: Date,
}

const fn days(year: i32) -> i32 {
    let calendar = Calendar {
        first: Date {
            year: unsafe { NonZeroI32::new_unchecked(year) },
            day: unsafe { NonZero::new_unchecked(1) },
        },
    };
    calendar.first.year.get() * 365 + calendar.first.day.get() as i32
}

struct Span<const N: i32>;
struct Check(Span<{ days(-10) }>);

fn main() {
    let _ = Check(Span::<-3649>);
}
