use std::future::{poll_fn, Future};
use std::pin::Pin;
fn run<T>(f: impl Future<Output = T>) -> T {
    let mut f = f;
    let mut f = unsafe { Pin::new_unchecked(&mut f) };
    let w = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(&w);
    loop { if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) { return v; } }
}
fn main() {
    let mut fut = async { "a" };
    let mut pin = unsafe { Pin::new_unchecked(&mut fut) };
    let pf = poll_fn(|cx| pin.as_mut().poll(cx));
    drop(fut);
    println!("{}", run(pf));
}
