struct Date {
    year: i32,
    day: u16,
}

type RawDate = Date;
type CalendarDate = RawDate;

const fn new_date(year: i32) -> Date {
    Date { year, day: 1 }
}

impl Date {
    const FIRST: Self = Self::first();

    const fn first() -> Self {
        new_date(-11)
    }
}

const fn next_year(date: Date) -> Date {
    Date { year: date.year + 1, day: date.day }
}

const fn days(date: CalendarDate) -> i32 {
    date.year * 365 + date.day as i32
}

struct Span<const N: i32>;
struct Check(Span<{ days(next_year(Date::FIRST)) }>);

fn main() {
    let _ = Check(Span::<-3649>);
}
