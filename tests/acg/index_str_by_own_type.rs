// `impl Index<Span> for str` / `for [u8]` whose body indexes self by a range, `&self[index.range()]`
// (aho-corasick's Span): self is the str or the slice, and a span indexes either; a range a call gives indexes a str,
// a slice or a Vec
use std::ops::Range;
#[derive(Clone, Copy, Debug)]
struct Span { start: usize, end: usize }
impl Span {
    fn range(&self) -> Range<usize> { self.start..self.end }
}
impl std::ops::Index<Span> for str {
    type Output = str;
    fn index(&self, index: Span) -> &str { &self[index.range()] }
}
impl std::ops::Index<Span> for [u8] {
    type Output = [u8];
    fn index(&self, index: Span) -> &[u8] { &self[index.range()] }
}
fn main() {
    let s = "hello world";
    let sp = Span { start: 6, end: 11 };
    println!("{} {:?}", &s[sp], &s.as_bytes()[sp]);
    let mut v = vec![1u8, 2, 3, 4, 5, 6];
    let w = &mut v[Span { start: 1, end: 3 }.range()];
    w[0] = 9;
    println!("{:?} {} {:?}", v, &"abcdef"[sp.range().start - 4..sp.range().end - 6], &v[(Span { start: 4, end: 6 }).range()]);
}
