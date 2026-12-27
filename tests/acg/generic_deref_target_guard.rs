use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
struct Guard<W> {
    inner: W,
}
impl<T: ?Sized, W: DerefMut<Target = T>> Deref for Guard<W> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        self.inner.deref()
    }
}
impl<T: ?Sized, W: DerefMut<Target = T>> DerefMut for Guard<W> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.inner.deref_mut()
    }
}
fn main() {
    let holder = RefCell::new(Some(8u32));
    let mut guard = Guard {
        inner: holder.borrow_mut(),
    };
    if let Some(x) = guard.as_mut() {
        *x += 1;
    }
    println!("{} {}", *guard.as_ref().unwrap(), (*guard).unwrap());
    let boxed = Guard {
        inner: Box::new(Some(42u32)),
    };
    println!("{}", *boxed.as_ref().unwrap());
}
