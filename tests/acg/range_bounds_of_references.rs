// A range of references as a `RangeBounds<T>` of the referent (clap_builder's `.range(value.start()..=value.end())`
// into `fn range<B: RangeBounds<i64>>`): std's impls for `Range<&T>` and the like beside the ones for `Range<T>`, and,
// in the generic fn, the one the bound's argument names
use std::ops::{Bound, RangeBounds};

fn lo<B: RangeBounds<i64>>(range: B) -> (Bound<i64>, Bound<i64>) {
    let start = match range.start_bound() {
        l @ Bound::Included(_) => l.cloned(),
        l @ Bound::Excluded(_) => l.cloned(),
        Bound::Unbounded => Bound::Unbounded,
    };
    let end = range.end_bound();
    (start, end.cloned())
}

// (a program's trait with two such impls, the method chosen in the same way)
trait Pick<T> {
    fn pick(&self) -> &T;
}
struct W<X>(X);
impl<T> Pick<T> for W<T> {
    fn pick(&self) -> &T {
        &self.0
    }
}
impl<T> Pick<T> for W<&T> {
    fn pick(&self) -> &T {
        self.0
    }
}
fn twice<P: Pick<i64>>(p: P) -> i64 {
    let v = p.pick();
    v * 2
}

fn main() {
    let r = 3i64..=7;
    println!("{:?}", lo(r.start()..=r.end()));
    let (a, b) = (1i64, 9i64);
    println!("{:?}", lo(&a..&b));
    println!("{:?}", lo(&a..));
    println!("{:?}", lo(..&b));
    println!("{:?}", lo(..=&b));
    println!("{:?}", lo((Bound::Included(&a), Bound::Excluded(&b))));
    println!("{:?}", lo(2..5));
    println!("{:?}", lo(..));
    println!("{} {}", twice(W(&a)), twice(W(b)));
}
