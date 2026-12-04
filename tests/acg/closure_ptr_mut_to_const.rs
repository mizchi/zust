// A `*mut T` given to a closure whose parameter is `*const T` by its bound (tokio's `UnsafeCell::with`)
use std::cell::UnsafeCell;
struct Cell2<T>(UnsafeCell<T>);
impl<T> Cell2<T> {
    fn with<R>(&self, f: impl FnOnce(*const T) -> R) -> R {
        f(self.0.get())
    }
    fn with_mut<R>(&self, f: impl FnOnce(*mut T) -> R) -> R {
        f(self.0.get())
    }
}
struct Slot {
    v: Cell2<Option<u64>>,
}
impl Slot {
    fn get(&self) -> Option<u64> {
        self.v.with(|ptr| unsafe { *ptr })
    }
    fn set(&self, x: u64) {
        self.v.with_mut(|ptr| unsafe { *ptr = Some(x) });
    }
}
fn main() {
    let s = Slot { v: Cell2(UnsafeCell::new(None)) };
    s.set(4);
    println!("{:?}", s.get());
    let c = Cell2(UnsafeCell::new(String::from("a")));
    c.with_mut(|p| unsafe { (*p).push('b') });
    println!("{}", c.with(|p| unsafe { (&*p).len() }));
}
