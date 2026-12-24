// `s.index_mut(range)` / `s.index(range)` of a slice by a pair of Bounds, std's SliceIndex for
// `(Bound<usize>, Bound<usize>)` (deflate64's buffer over `[MaybeUninit<u8>]` and `[u8]`)
use std::mem::MaybeUninit;
use std::ops::{Bound, Index, IndexMut, RangeBounds};
enum Buffer<'a> {
    Uninit(&'a mut [MaybeUninit<u8>]),
    Init(&'a mut [u8]),
}
impl<'b> Buffer<'b> {
    fn index_mut(self, range: impl RangeBounds<usize>) -> Self {
        let range = (range.start_bound().cloned(), range.end_bound().cloned());
        match self {
            Buffer::Uninit(uninit) => Buffer::Uninit(uninit.index_mut(range)),
            Buffer::Init(init) => Buffer::Init(init.index_mut(range)),
        }
    }
    fn len(&self) -> usize {
        match self { Buffer::Uninit(u) => u.len(), Buffer::Init(i) => i.len() }
    }
}
fn main() {
    let mut raw = [MaybeUninit::<u8>::uninit(); 8];
    let mut data = [1u8, 2, 3, 4, 5, 6];
    let a = Buffer::Uninit(&mut raw).index_mut(2..5);
    println!("{}", a.len());
    let b = Buffer::Init(&mut data).index_mut(1..=3);
    if let Buffer::Init(s) = b { s[0] = 9; println!("{:?}", s); }
    let v = vec![10, 20, 30, 40];
    println!("{:?}", &v[(Bound::Included(1usize), Bound::Excluded(3))]);
    let s = &v[..];
    println!("{:?}", s.index((Bound::Excluded(0usize), Bound::<usize>::Unbounded)));
    println!("{:?}", data);
}
