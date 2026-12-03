use std::ptr;
pub trait Array { type Item; }
impl<T, const N: usize> Array for [T; N] { type Item = T; }
struct SV<A: Array> { v: Vec<A::Item> }
impl<A: Array> SV<A> {
    fn as_mut_ptr(&mut self) -> *mut A::Item { self.v.as_mut_ptr() }
    fn len(&self) -> usize { self.v.len() }
}
impl<A: Array> SV<A> where A::Item: Copy {
    fn ins(&mut self, index: usize, slice: &[A::Item]) {
        let len = self.len() - slice.len();
        unsafe {
            let slice_ptr = slice.as_ptr();
            let ptr = self.as_mut_ptr().add(index);
            ptr::copy(ptr, ptr.add(slice.len()), len - index);
            ptr::copy_nonoverlapping(slice_ptr, ptr, slice.len());
        }
    }
}
fn main() {
    let mut s: SV<[u32; 4]> = SV { v: vec![1, 2, 3, 0, 0] };
    s.ins(1, &[8, 9]);
    println!("{:?}", s.v);
}
