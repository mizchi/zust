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

fn lookup<I: SliceIndex<[u8]>>(values: &[u8], index: I) -> &I::Output {
    ops::Index::index(values, index)
}

fn main() {
    let s: SV<u8> = SV { v: vec![1, 2] };
    println!("{}", s[1]);
    println!("{:?}", &s[..1]);
    let r = 0..2usize;
    println!("{:?}", &s[r]);

    let mut values = [5u8, 7, 9, 11];
    *::core::ops::IndexMut::index_mut(&mut values, 2usize) = 31;
    println!("{} {:?}", lookup(&values, 2usize), lookup(&values, 1usize..3));
}
