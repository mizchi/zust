// std's `Bound<&T>::cloned`, `RangeBounds::contains` and a pair of bounds as a range (clap's RangedI64ValueParser),
// and a struct whose parameter is bounded by `TryFrom<i64>`, i64 itself by std's reflexive impl.
use std::convert::TryFrom;
use std::ops::{Bound, RangeBounds};

#[derive(Debug, Clone, Copy)]
struct Ranged<T: TryFrom<i64> + Clone = i64> {
    bounds: (Bound<i64>, Bound<i64>),
    target: std::marker::PhantomData<T>,
}

impl<T: TryFrom<i64> + Clone> Ranged<T> {
    fn new<B: RangeBounds<i64>>(range: B) -> Self {
        Ranged { bounds: (range.start_bound().cloned(), range.end_bound().cloned()), target: Default::default() }
    }
    fn narrow<B: RangeBounds<i64>>(mut self, range: B) -> Self {
        let start = match range.start_bound() {
            l @ Bound::Included(i) => {
                assert!(self.bounds.contains(i));
                l.cloned()
            }
            l @ Bound::Excluded(i) => {
                assert!(self.bounds.contains(&i.saturating_add(1)));
                l.cloned()
            }
            Bound::Unbounded => self.bounds.start_bound().cloned(),
        };
        self.bounds = (start, self.bounds.1);
        self
    }
    fn accepts(&self, v: i64) -> bool {
        self.bounds.contains(&v)
    }
}

fn main() {
    let r: Ranged<i64> = Ranged::new(-5i64..10);
    let r = r.narrow(0i64..);
    println!("{:?} {} {} {}", r.bounds, r.accepts(-1), r.accepts(0), r.accepts(10));
    let s: Ranged<u8> = Ranged::new(..=200i64);
    println!("{:?} {} {}", s.bounds, s.accepts(200), s.accepts(201));
    let u: (Bound<i64>, Bound<i64>) = (Bound::Excluded(0), Bound::Unbounded);
    println!("{} {} {}", u.contains(&0), u.contains(&99), (1..=5).contains(&5));
}
