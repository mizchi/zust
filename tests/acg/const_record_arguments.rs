struct Date {
    year: i32,
    day: u16,
}

const fn new_date(year: i32) -> Date {
    Date { year, day: 1 }
}

const fn next_year(date: Date) -> Date {
    Date { year: date.year + 1, day: date.day }
}

const fn days(date: Date) -> i32 {
    date.year * 365 + date.day as i32
}

struct Span<const N: i32>;
struct Check(Span<{ days(next_year(new_date(-11))) }>);

fn main() {
    let _ = Check(Span::<-3649>);
}
