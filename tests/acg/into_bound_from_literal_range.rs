#[derive(Debug, Clone, Copy)]
pub struct ValueRange { lo: usize, hi: usize }
impl From<usize> for ValueRange { fn from(n: usize) -> Self { ValueRange { lo: n, hi: n } } }
impl From<std::ops::RangeFrom<usize>> for ValueRange { fn from(r: std::ops::RangeFrom<usize>) -> Self { ValueRange { lo: r.start, hi: usize::MAX } } }
impl From<std::ops::Range<usize>> for ValueRange { fn from(r: std::ops::Range<usize>) -> Self { ValueRange { lo: r.start, hi: r.end - 1 } } }
pub enum Resettable<T> { Value(T), Reset }
pub trait IntoResettable<T> { fn into_resettable(self) -> Resettable<T>; }
impl<I: Into<ValueRange>> IntoResettable<ValueRange> for I { fn into_resettable(self) -> Resettable<ValueRange> { Resettable::Value(self.into()) } }
fn num_args(q: impl IntoResettable<ValueRange>) -> Option<ValueRange> { match q.into_resettable() { Resettable::Value(v) => Some(v), Resettable::Reset => None } }
fn main() {
    println!("{:?}", num_args(1..));
    println!("{:?}", num_args(2..5));
    println!("{:?}", num_args(3));
}
