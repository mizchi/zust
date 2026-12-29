use std::{cell::RefCell, ops::Deref};
struct Wrap<R: Deref>(R);
impl<T: ?Sized, R: Deref<Target = T>> Deref for Wrap<R> {
    type Target = T;
    fn deref(&self) -> &T {
        &*self.0
    }
}
fn main() {
    let cell = RefCell::new(String::from("value"));
    let get = || Wrap(cell.borrow()).clone();
    let explicit = || (*Wrap(cell.borrow())).clone();
    let num = 42u32;
    let get_num = || Wrap(&num).clone();
    println!("{} {} {}", get(), explicit(), get_num());
}
