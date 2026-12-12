use std::ops::RangeInclusive;

const FRAME_TYPES: RangeInclusive<u64> = RangeInclusive::new(0x08, 0x0f);
const LETTERS: RangeInclusive<char> = core::ops::RangeInclusive::<char>::new('b', 'd');

fn main() {
    println!("{} {} {}", FRAME_TYPES.start(), FRAME_TYPES.end(), FRAME_TYPES.contains(&12));
    println!("{} {} {}", LETTERS.start(), LETTERS.end(), LETTERS.contains(&'e'));
    let empty = RangeInclusive::new(3u32, 2);
    println!("{} {}", empty.is_empty(), empty.contains(&3));
}
