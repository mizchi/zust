use std::ops::Range;

// `Range<T>: ExactSizeIterator<Item = T>` on an impl: `self.range.len()` is the bound's method, not the impl for
// one integer's range (proptest's RangeSubset)
trait Strat {
    type Value;
    fn make(&self) -> Self::Value;
}

struct Sub<T> {
    range: Range<T>,
}

impl<T> Strat for Sub<T>
where
    T: Copy + std::fmt::Debug,
    Range<T>: ExactSizeIterator<Item = T>,
{
    type Value = Vec<T>;
    fn make(&self) -> Vec<T> {
        let n = self.range.len();
        self.range.clone().take(n / 2).collect()
    }
}

struct Unused<T> {
    range: Range<T>,
}

impl<T> Strat for Unused<T>
where
    Range<T>: ExactSizeIterator<Item = T>,
{
    type Value = usize;
    fn make(&self) -> usize {
        self.range.len() + 1
    }
}

fn main() {
    let a = Sub { range: 3u8..10 };
    let b = Sub { range: 100u16..106 };
    let c = Sub { range: -4i32..5 };
    println!("{:?} {:?} {:?}", a.make(), b.make(), c.make());
    let _ = Unused::<u32> { range: 0..1 }.range;
}
