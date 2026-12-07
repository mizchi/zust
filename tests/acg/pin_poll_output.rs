// A pinned future polled in place: the output does not borrow the pin local (issue 1365).
use std::future::poll_fn;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
fn block_on<F: Future>(future: F) -> F::Output {
    let mut fut = future;
    let mut future = unsafe { Pin::new_unchecked(&mut fut) };
    let w = std::task::Waker::noop();
    let mut cx = Context::from_waker(&w);
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) { return out; }
    }
}

fn run<T>(f: impl Future<Output = T>) -> Option<T> {
    let mut f = f;
    let mut f = unsafe { Pin::new_unchecked(&mut f) };
    let w = std::task::Waker::noop();
    let mut cx = Context::from_waker(&w);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) { return Some(v); }
    }
}
fn block_on2<F: Future>(future: F) -> F::Output {
    let mut future = future;
    let mut future = unsafe { Pin::new_unchecked(&mut future) };
    loop {
        let notified = std::future::pending::<()>();
        let mut notified = notified;
        let mut notified = unsafe { Pin::new_unchecked(&mut notified) };
        if let Some(out) = run(poll_fn(|cx| {
            if notified.as_mut().poll(cx).is_ready() {
                return Poll::Ready(None);
            }
            if let Poll::Ready(out) = future.as_mut().poll(cx) {
                return Poll::Ready(Some(out));
            }
            Poll::Pending
        })).expect("x") {
            return out;
        }
    }
}

fn main() {
    println!("{:?}", block_on(async { "a" }));
    println!("{:?}", block_on2(async { "b" }));
    let s = String::from("c");
    let r: &str = block_on(async { s.as_str() });
    println!("{}", r);
}
