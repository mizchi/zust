use std::ops;
use std::slice::SliceIndex;
struct SV<T> { v: Vec<T> }
impl<T> ops::Deref for SV<T> {
    type Target = [T];
    fn deref(&self) -> &[T] { &self.v }
}
impl<T, I: SliceIndex<[T]>> ops::Index<I> for SV<T> {
    type Output = I::Output;
    fn index(&self, index: I) -> &I::Output { &(**self)[index] }
}
fn main() {
    let s: SV<u8> = SV { v: vec![1, 2] };
    println!("{}", s[1]);
    println!("{:?}", &s[..1]);
    let r = 0..2usize;
    println!("{:?}", &s[r]);
}
