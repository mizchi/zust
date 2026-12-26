use std::rc::Rc;
use std::sync::Arc;
fn copy<T: Copy>(a: &[T], i: usize) -> T {
    a[i]
}
struct Wrap<T>(Vec<T>);
impl<T> std::ops::Deref for Wrap<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}
fn main() {
    let items = Rc::new(vec![1u16, 5, 12]);
    let nums = Arc::new(vec![11u32, 2]);
    let w = Wrap(vec![4u32]);
    println!("{} {} {}", copy(&items, 1), copy(&nums, 0), copy(&w, 0));
}
