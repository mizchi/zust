use std::ops;
use std::ptr;
use std::slice::SliceIndex;
pub unsafe trait Array {
    type Item;
    fn size() -> usize;
}
unsafe impl<T, const N: usize> Array for [T; N] {
    type Item = T;
    fn size() -> usize { N }
}
struct SV<A: Array> { v: Vec<A::Item> }
impl<A: Array> ops::Deref for SV<A> {
    type Target = [A::Item];
    fn deref(&self) -> &[A::Item] { &self.v }
}
impl<A: Array> ops::DerefMut for SV<A> {
    fn deref_mut(&mut self) -> &mut [A::Item] { &mut self.v }
}
impl<A: Array, I: SliceIndex<[A::Item]>> ops::Index<I> for SV<A> {
    type Output = I::Output;
    fn index(&self, index: I) -> &I::Output { &(**self)[index] }
}
impl<A: Array, I: SliceIndex<[A::Item]>> ops::IndexMut<I> for SV<A> {
    fn index_mut(&mut self, index: I) -> &mut I::Output { &mut (&mut **self)[index] }
}
impl<A: Array> SV<A> {
    fn zap(&mut self) {
        unsafe { ptr::drop_in_place(&mut self[..]); }
        unsafe { self.v.set_len(0); }
    }
}
struct D(u8);
impl Drop for D { fn drop(&mut self) { println!("drop {}", self.0); } }
fn main() {
    let mut s: SV<[D; 2]> = SV { v: vec![D(1), D(2)] };
    println!("{}", s[1].0);
    s[0].0 = 9;
    println!("{}", s[..1][0].0);
    s.zap();
    println!("end");
    let mut u: SV<[u8; 4]> = SV { v: vec![1, 2, 3] };
    u[1..].reverse();
    println!("{:?}", &u[..]);
}
