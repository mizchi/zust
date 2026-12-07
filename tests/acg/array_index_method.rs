use std::ops::Index;
use std::cell::UnsafeCell;
struct Values<T>([UnsafeCell<Option<T>>; 4]);
impl<T> Index<usize> for Values<T> {
    type Output = UnsafeCell<Option<T>>;
    fn index(&self, index: usize) -> &Self::Output { self.0.index(index) }
}
fn main() {
    let v = Values([UnsafeCell::new(Some(1u32)), UnsafeCell::new(None), UnsafeCell::new(None), UnsafeCell::new(None)]);
    let a = [10u8, 20, 30];
    println!("{:?} {}", unsafe { *v[0].get() }, a.index(1));
    let s: &[u8] = &a;
    println!("{}", s.index(2));
    println!("{:?} {:?}", a.index(1..3), s.index(2..));
}
