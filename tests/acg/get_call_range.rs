use std::ops::Range;

struct Span(usize);
impl Span {
    fn byte_range(&mut self) -> Range<usize> {
        self.0 += 1;
        1..3
    }
}

fn text() -> &'static str {
    print!("receiver ");
    "abcd"
}

fn index() -> Range<usize> {
    print!("index ");
    1..2
}

fn main() {
    let mut span = Span(0);
    println!("{:?}", "abcd".get(span.byte_range()));
    println!("{:?}", "éabc".get(span.byte_range()));
    let mut bytes = vec![1, 2, 3, 4];
    bytes.get_mut(span.byte_range()).unwrap()[0] = 9;
    println!("{:?} {}", bytes, span.0);
    println!("{:?}", text().get(index()));
}
