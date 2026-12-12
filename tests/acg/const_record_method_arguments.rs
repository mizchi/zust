struct Date { day: i32 }

impl Date {
    const FIRST: Self = Self { day: -3 };
    const LAST: Self = Self { day: 5 };

    const fn with_time(self, time: Clock, quantum: i32) -> Moment {
        Moment { date: self, time, quantum }
    }
}

struct BoundedClock<const MAX: i32> { hour: i32 }

impl<const MAX: i32> BoundedClock<MAX> {
    const fn new_static<const HOUR: i32>() -> Self {
        const { assert!(0 <= HOUR && HOUR <= MAX); }
        Self::new_hour(HOUR)
    }

    const fn new_hour(hour: i32) -> Self {
        assert!(0 <= hour && hour <= MAX);
        Self { hour }
    }

    const fn hour(self) -> i32 {
        self.hour
    }
}

type Clock = BoundedClock<23>;

struct Moment { date: Date, time: Clock, quantum: i32 }

impl Moment {
    const fn timestamp(self) -> i64 {
        (self.date.day * 24 + self.time.hour * self.quantum) as i64
    }
}

struct Range<const MIN: i64, const MAX: i64>;

impl<const MIN: i64, const MAX: i64> Range<MIN, MAX> {
    const fn contains(value: i64) -> bool {
        MIN <= value && value <= MAX
    }
}

static EARLIEST: Moment = Date::FIRST.with_time(Clock::new_static::<0>(), 1);

fn allowed(value: i64) -> bool {
    type Limits = Range<
        { Date::FIRST.with_time(Clock::new_static::<0>(), 1).timestamp() },
        { Date::LAST.with_time(Clock::new_hour(23), 1).timestamp() + Clock::new_static::<0>().hour() as i64 },
    >;
    Limits::contains(value)
}

struct Step { x: i32 }

impl Step {
    const fn plus(self, n: i32) -> Self {
        Self { x: self.x + n }
    }

    // A local bound to a record method's result is a receiver again.
    const fn twice(self, n: i32) -> Self {
        let next = self.plus(n);
        next.plus(n)
    }

    const fn choose(self, keep: bool) -> Step {
        Step { x: if keep { self.x } else { -self.x } }
    }

    const fn letter(self, c: char) -> Step {
        Step { x: self.x + c as i32 }
    }
}

static TWICE: Step = (Step { x: 1 }).twice(2);
static CHOSEN: Step = Step { x: 7 }.choose(false);
static LETTER: Step = Step { x: 1 }.letter('a');

fn main() {
    assert_eq!(EARLIEST.date.day, -3);
    assert_eq!(EARLIEST.time.hour, 0);
    assert_eq!(EARLIEST.quantum, 1);
    assert!(!allowed(-73));
    assert!(allowed(-72));
    assert!(allowed(143));
    assert!(!allowed(144));
    assert_eq!(TWICE.x, 5);
    assert_eq!(CHOSEN.x, -7);
    assert_eq!(LETTER.x, 98);
}
