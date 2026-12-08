use std::ops::Range;

trait SpanLike {
    fn into_span(self) -> Option<Range<usize>>;
}

impl SpanLike for usize {
    fn into_span(self) -> Option<Range<usize>> {
        Some(self..self + 1)
    }
}

impl SpanLike for Range<usize> {
    fn into_span(self) -> Option<Range<usize>> {
        Some(self)
    }
}

impl SpanLike for Option<Range<usize>> {
    fn into_span(self) -> Option<Range<usize>> {
        self
    }
}

fn span(value: impl SpanLike) -> Option<Range<usize>> {
    value.into_span()
}

fn main() {
    println!("{:?} {:?} {:?}", span(2), span(0..4), span(None));
}
