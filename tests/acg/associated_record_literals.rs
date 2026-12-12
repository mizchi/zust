use std::ops::Add;

pub struct Span {
    start: usize,
    end: usize,
}

pub struct Length {
    bytes: u16,
}

struct Record<T> {
    value: T,
}

struct Factory;

trait Make<T> {
    type Output;
    fn make(value: T) -> Self::Output;
}

impl<T> Make<T> for Factory {
    type Output = Record<T>;

    fn make(value: T) -> Self::Output {
        Self::Output { value }
    }
}

impl Add<usize> for Span {
    type Output = Self;

    fn add(self, offset: usize) -> Self::Output {
        Self::Output { start: self.start + offset, end: self.end + offset }
    }
}

impl Add<u16> for Span {
    type Output = Length;

    fn add(self, extra: u16) -> Self::Output {
        Self::Output { bytes: (self.end - self.start) as u16 + extra }
    }
}

impl Add<Span> for usize {
    type Output = Span;

    fn add(self, span: Span) -> Self::Output {
        Self::Output { start: self + span.start, end: self + span.end }
    }
}

fn main() {
    let span = Span { start: 1, end: 2 } + 3usize;
    let span = 4usize + span;
    assert_eq!(span.start, 8);
    assert_eq!(span.end, 9);

    let length = span + 6u16;
    assert_eq!(length.bytes, 7);
    let record = Factory::make(11u8);
    assert_eq!(record.value, 11);
}
