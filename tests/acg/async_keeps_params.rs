// An `async fn` keeps its parameters in its future, used or not: they drop when its body ends or with the future
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
struct Guard(&'static str);
impl Drop for Guard { fn drop(&mut self) { println!("drop {}", self.0); } }
async fn hold(_g: Guard) { println!("body"); }
fn noop_raw() -> RawWaker {
    fn clone(_: *const ()) -> RawWaker { noop_raw() }
    fn noop(_: *const ()) {}
    static VT: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    RawWaker::new(std::ptr::null(), &VT)
}
fn main() {
    let f = hold(Guard("a"));
    println!("made");
    let waker = unsafe { Waker::from_raw(noop_raw()) };
    let mut cx = Context::from_waker(&waker);
    let mut f = Box::pin(f);
    let _ = f.as_mut().poll(&mut cx);
    println!("polled");
    let g = hold(Guard("b"));
    drop(g);
    println!("end");
}
