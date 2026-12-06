// An `impl FnOnce` parameter the body binds again (`let mut f = Some(f);`): a closure that takes it out of the Option
// captures the Option by `&mut`, so a second closure can take it too, and the closure's own `let f` that shadows the
// capture is moved as a local (tokio's `with_scheduler`)
use std::cell::Cell;
struct Scoped<T> { inner: Cell<*const T> }
impl<T> Scoped<T> {
    fn with<F, R>(&self, f: F) -> R where F: FnOnce(Option<&T>) -> R {
        let val = self.inner.get();
        if val.is_null() { f(None) } else { unsafe { f(Some(&*val)) } }
    }
}
struct Context { scheduler: Scoped<u8>, entered: Cell<bool> }
thread_local! {
    static CONTEXT: Context = const { Context { scheduler: Scoped { inner: Cell::new(std::ptr::null()) }, entered: Cell::new(true) } };
}
fn with_scheduler<R>(f: impl FnOnce(Option<&u8>) -> R) -> R {
    let mut f = Some(f);
    CONTEXT.try_with(|c| {
        let f = f.take().unwrap();
        if matches!(c.entered.get(), true) {
            c.scheduler.with(f)
        } else {
            f(None)
        }
    })
    .unwrap_or_else(|_| (f.take().unwrap())(None))
}
fn main() { let s = String::from("abc"); println!("{}", with_scheduler(move |o| o.copied().unwrap_or(7) as usize + s.len())); }
