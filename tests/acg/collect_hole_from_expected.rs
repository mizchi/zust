// `collect::<C<_>>()` whose hole is not the item: the parameter is the array the field's type names (smallvec)
pub unsafe trait Array { type Item; fn size() -> usize; }
unsafe impl<T> Array for [T; 4] { type Item = T; fn size() -> usize { 4 } }
pub struct Small<A: Array> { items: Vec<A::Item> }
impl<A: Array> FromIterator<A::Item> for Small<A> {
    fn from_iter<I: IntoIterator<Item = A::Item>>(it: I) -> Self { Small { items: it.into_iter().collect() } }
}
impl<A: Array> IntoIterator for Small<A> {
    type Item = A::Item;
    type IntoIter = SmallIter<A>;
    fn into_iter(self) -> Self::IntoIter { SmallIter { it: self.items.into_iter() } }
}
pub struct SmallIter<A: Array> { it: std::vec::IntoIter<A::Item> }
impl<A: Array> Iterator for SmallIter<A> { type Item = A::Item; fn next(&mut self) -> Option<A::Item> { self.it.next() } }
impl<A: Array> DoubleEndedIterator for SmallIter<A> { fn next_back(&mut self) -> Option<A::Item> { self.it.next_back() } }
type Arr = [u32; 4];
pub struct Holder { spans: std::iter::Rev<SmallIter<Arr>> }
fn make() -> (Holder, usize) {
    type Buf<T> = Small<T>;
    let n = <Arr as Array>::size();
    (Holder { spans: (1..4u32).collect::<Buf<_>>().into_iter().rev() }, n)
}
fn main() {
    let (h, n) = make();
    let v: Vec<u32> = h.spans.collect();
    println!("{:?} {}", v, n);
}
