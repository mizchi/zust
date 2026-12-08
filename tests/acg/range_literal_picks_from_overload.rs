// A range written as the argument of an overloaded `from` / `into` (clap's ValueRange): the impl for that range
// type, also from inside another of the type's From impls, and an unsuffixed literal endpoint a usize.
#[derive(Debug, Clone, Copy)]
struct ValueRange {
    start: usize,
    end: usize,
}

impl From<usize> for ValueRange {
    fn from(fixed: usize) -> Self {
        (fixed..=fixed).into()
    }
}

impl From<std::ops::Range<usize>> for ValueRange {
    fn from(r: std::ops::Range<usize>) -> Self {
        ValueRange { start: r.start, end: r.end - 1 }
    }
}

impl From<std::ops::RangeFrom<usize>> for ValueRange {
    fn from(r: std::ops::RangeFrom<usize>) -> Self {
        ValueRange { start: r.start, end: usize::MAX }
    }
}

impl From<std::ops::RangeInclusive<usize>> for ValueRange {
    fn from(r: std::ops::RangeInclusive<usize>) -> Self {
        ValueRange { start: *r.start(), end: *r.end() }
    }
}

fn main() {
    let a: ValueRange = 3usize.into();
    let b: ValueRange = (1..).into();
    let c = ValueRange::from(2..5);
    let n = 7usize;
    let d = ValueRange::from(n..=n + 2);
    let mut slot: Option<ValueRange> = None;
    slot.get_or_insert_with(|| (0..).into());
    println!("{:?}\n{:?}\n{:?}\n{:?}\n{:?}", a, b, c, d, slot);
}
