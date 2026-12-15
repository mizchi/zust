use std::ops::{Range, RangeFrom, RangeFull, RangeInclusive, RangeTo, RangeToInclusive};

struct Bounds {
    exclusive: Range<u16>,
    inclusive: RangeInclusive<u32>,
    from: RangeFrom<u8>,
    to: RangeTo<u16>,
    through: RangeToInclusive<u32>,
    all: RangeFull,
}

enum Entry {
    Bounds(Bounds),
}

static ENTRIES: &[Entry] = &[Entry::Bounds(Bounds {
    exclusive: 2..9,
    inclusive: 2048..=8192,
    from: 7..,
    to: ..15,
    through: ..=32,
    all: ..,
})];

struct Bound(u16);
static CUSTOM: Range<Bound> = Bound(6)..Bound(14);

fn main() {
    let Entry::Bounds(bounds) = &ENTRIES[0];
    let mut inclusive = bounds.inclusive.clone();
    println!("{} {}", bounds.exclusive.start, bounds.exclusive.end);
    println!("{} {} {}", inclusive.next().unwrap(), inclusive.next().unwrap(), inclusive.end());
    println!("{} {} {}", bounds.from.start, bounds.to.end, bounds.through.end);
    println!("{}", [12u8, 23, 34][bounds.all].len());
    println!("{} {}", CUSTOM.start.0, CUSTOM.end.0);
}
