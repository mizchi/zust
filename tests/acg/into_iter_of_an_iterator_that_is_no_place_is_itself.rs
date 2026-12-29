// `x.into_iter()` of an iterator that is no place (a range literal, a clone, a call's result) is the iterator itself,
// as std's `impl<I: Iterator> IntoIterator for I`: an `-> impl Iterator` body that ends with it (proptest's SizeRange)
use std::ops::Range;
#[derive(Clone, Debug)]
pub struct SizeRange(Range<usize>);
impl SizeRange {
    fn iter(&self) -> impl Iterator<Item = usize> {
        self.0.clone().into_iter()
    }
    fn span(&self) -> Range<usize> {
        self.0.clone()
    }
}
fn upto(n: u8) -> impl Iterator<Item = u8> {
    (0..n).into_iter()
}
fn closed(n: u8) -> impl DoubleEndedIterator<Item = u8> {
    (1..=n).into_iter()
}
fn spans(s: &SizeRange) -> impl Iterator<Item = usize> + '_ {
    s.span().into_iter().chain(s.iter().into_iter())
}
fn main() {
    let s = SizeRange(2..5);
    println!("{:?} {}", s.iter().collect::<Vec<_>>(), s.iter().sum::<usize>());
    println!("{:?} {:?}", upto(3).collect::<Vec<_>>(), closed(3).rev().collect::<Vec<_>>());
    println!("{:?}", spans(&s).collect::<Vec<_>>());
}
