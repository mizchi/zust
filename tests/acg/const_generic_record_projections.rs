struct Ranged<const LOW: i32, const HIGH: i32>(i32);

impl<const LOW: i32, const HIGH: i32> Ranged<LOW, HIGH> {
    const FIRST: Self = Self(LOW);
    const LAST: Self = {
        let next = HIGH - 1;
        Self(next)
    };
}

type DayHour<const LOW: i32> = Ranged<LOW, 23>;
type Hours = DayHour<2>;
type Early = Ranged<-5, 13>;

struct Span<const N: i32>;
struct Check(
    Span<{ Hours::FIRST.0 }>,
    Span<{ Hours::LAST.0 }>,
    Span<{ Early::FIRST.0 }>,
);

fn main() {
    let _ = Check(Span::<2>, Span::<22>, Span::<-5>);
}
