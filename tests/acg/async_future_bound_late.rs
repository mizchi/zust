// A `Fut: Future<Output = R>` bound whose future comes from a closure: R is known only once the closure is
use std::future::Future;
use std::task::{Context, Poll, Waker};
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}
fn run<F: FnOnce() -> Fut, Fut: Future<Output = R>, R>(f: F) -> R {
    block_on(f())
}
fn main() {
    let v = run(|| async { 41 + 1 });
    let s = run(|| async { String::from("deferred") });
    println!("{v} {s}");
}
