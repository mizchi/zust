// A program's own `I: Iterator` takes no IntoIterator in its place (rustc's E0277, "`Ts` is not an iterator"): only the
// prelude's `I: Iterator` parameters stand for std's `I: IntoIterator`
struct Ts {
    v: Vec<u8>,
}
impl IntoIterator for Ts {
    type Item = u8;
    type IntoIter = std::vec::IntoIter<u8>;
    fn into_iter(self) -> Self::IntoIter {
        self.v.into_iter()
    }
}
fn total<I: Iterator<Item = u8>>(i: I) -> u8 {
    i.sum()
}
fn main() {
    println!("{}", total(Ts { v: vec![1, 2] }));
}
