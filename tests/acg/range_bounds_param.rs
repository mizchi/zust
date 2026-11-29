// `R: RangeBounds<usize>` given a range literal: its ends are of that type, not the literals' i32 (proc-macro2's
// `lit.subspan(1..2)`), and every range type has std's start_bound / end_bound, `..7` and `..` among them
use std::ops::{Bound, RangeBounds};

fn span<R: RangeBounds<usize>>(r: R) -> (usize, usize) {
    let lo = match r.start_bound() {
        Bound::Included(&n) => n,
        Bound::Excluded(&n) => n + 1,
        Bound::Unbounded => 0,
    };
    let hi = match r.end_bound() {
        Bound::Included(&n) => n + 1,
        Bound::Excluded(&n) => n,
        Bound::Unbounded => usize::MAX,
    };
    (lo, hi)
}

fn main() {
    println!("{:?} {:?} {:?} {:?}", span(1..2), span(3..=4), span(5..), span(..7));
}
