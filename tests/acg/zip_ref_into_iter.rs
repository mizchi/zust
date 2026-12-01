// `zip(x)` of a value whose IntoIterator is the program's impl for a reference to it (regex-syntax's
// `bytes.iter().zip(self)` with `impl<'a> IntoIterator for &'a Utf8Sequence`)
#[derive(Debug, Clone, Copy)]
struct Range { lo: u8, hi: u8 }
impl Range {
    fn matches(&self, b: u8) -> bool { self.lo <= b && b <= self.hi }
}
struct Seq(Vec<Range>);
impl Seq {
    fn as_slice(&self) -> &[Range] { &self.0 }
    fn matches(&self, bytes: &[u8]) -> bool {
        if bytes.len() < self.0.len() {
            return false;
        }
        for (&b, r) in bytes.iter().zip(self) {
            if !r.matches(b) {
                return false;
            }
        }
        true
    }
}
impl<'a> IntoIterator for &'a Seq {
    type IntoIter = std::slice::Iter<'a, Range>;
    type Item = &'a Range;
    fn into_iter(self) -> Self::IntoIter { self.as_slice().iter() }
}
fn main() {
    let s = Seq(vec![Range { lo: b'a', hi: b'c' }, Range { lo: b'0', hi: b'9' }]);
    let n = (&s).into_iter().count();
    println!("{} {} {}", s.matches(b"b5"), s.matches(b"z5"), n);
}
