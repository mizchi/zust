use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
fn bad() -> &'static str {
    let s = String::from("x");
    let mut fut = async { s.as_str() };
    let mut future = unsafe { Pin::new_unchecked(&mut fut) };
    let w = std::task::Waker::noop();
    let mut cx = Context::from_waker(&w);
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) { return out; }
    }
}
fn main() { println!("{}", bad()); }
