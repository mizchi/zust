// A trait impl whose parameter its self type does not name (`impl<T> RangeBounds<T> for RangeFull`), in an instance
// of a generic fn: the parameter is the fn's bound's argument (regex-automata's ByteClasses::representatives)
fn rep<R: std::ops::RangeBounds<u8>>(range: R) -> (usize, usize) {
    use std::ops::Bound;
    let cur = match range.start_bound() {
        Bound::Included(&i) => usize::from(i),
        Bound::Excluded(&i) => usize::from(i).checked_add(1).unwrap(),
        Bound::Unbounded => 0,
    };
    let end = match range.end_bound() {
        Bound::Included(&i) => Some(usize::from(i).checked_add(1).unwrap()),
        Bound::Excluded(&i) => Some(usize::from(i)),
        Bound::Unbounded => None,
    };
    (cur, end.unwrap_or(256))
}
fn main() { println!("{:?} {:?} {:?}", rep(3..9), rep(..=7), rep(..)); }
