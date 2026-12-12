#![allow(dead_code)]

struct NegativeLayout([u8; (Stamp::FIRST.seconds() + 148_000) as usize]);
struct PositiveLayout([u8; EPOCH.seconds() as usize]);

#[derive(Clone, Copy)]
struct Day {
    number: i32,
}

#[derive(Clone, Copy)]
struct Clock {
    hour: u8,
}

#[derive(Clone, Copy)]
struct Stamp {
    day: Day,
    clock: Clock,
}

impl Day {
    const fn components(self) -> (i32, u16) {
        (self.number, 91)
    }

    const fn ordinal(self) -> i32 {
        let (number, offset) = self.components();
        number + offset as i32 - 91
    }
}

impl Clock {
    const fn hour(self) -> u8 {
        self.hour
    }
}

impl Stamp {
    const FIRST: Self = Self { day: Day { number: -2 }, clock: Clock { hour: 7 } };

    const fn day(self) -> Day {
        self.day
    }

    const fn seconds(self) -> i64 {
        let days = self.day().ordinal() as i64 * 86_400;
        days + self.clock.hour() as i64 * 3_600
    }
}

const EPOCH: Stamp = Stamp { day: Day { number: 0 }, clock: Clock { hour: 1 } };

fn main() {
    assert_eq!(core::mem::size_of::<NegativeLayout>(), 400);
    assert_eq!(core::mem::size_of::<PositiveLayout>(), 3_600);
}
