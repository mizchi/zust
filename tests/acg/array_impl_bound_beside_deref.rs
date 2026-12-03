use std::ops;
pub trait Array { type Item; fn size() -> usize; }
impl<T, const N: usize> Array for [T; N] { type Item = T; fn size() -> usize { N } }
struct SV<A: Array> { v: Vec<A::Item> }
impl<A: Array> SV<A> { fn first(&self) -> &A::Item { &self.v[0] } }
impl<A: Array> ops::Deref for SV<A> {
    type Target = [A::Item];
    fn deref(&self) -> &[A::Item] { &self.v }
}
trait Tr { fn n(&self) -> usize; }
impl<A: Array> Tr for SV<A> { fn n(&self) -> usize { A::size() } }
fn main() {
    let s: SV<[u8; 2]> = SV { v: vec![1, 2] };
    println!("{} {}", s.first(), s.n());
}
