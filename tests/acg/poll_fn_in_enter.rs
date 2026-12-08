// tokio's CurrentThread::block_on shape: poll_fn closures over pinned futures inside an FnOnce(&mut Guard) (issue 1365).
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::task::Poll::Ready;
pub struct PollFn<F> { f: F }
impl<F> Unpin for PollFn<F> {}
pub fn poll_fn<T, F>(f: F) -> PollFn<F> where F: FnMut(&mut Context<'_>) -> Poll<T> { PollFn { f } }
impl<T, F> Future for PollFn<F> where F: FnMut(&mut Context<'_>) -> Poll<T> {
    type Output = T;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> { (&mut self.f)(cx) }
}
struct Guard;
#[derive(Debug)] struct AccessError;
impl Guard {
    fn block_on<F: Future>(&mut self, f: F) -> Result<F::Output, AccessError> {
        let mut f = f;
        let mut f = unsafe { Pin::new_unchecked(&mut f) };
        let w = std::task::Waker::noop();
        let mut cx = Context::from_waker(&w);
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) { return Ok(v); }
        }
    }
}
fn enter<F, R>(allow: bool, f: F) -> R where F: FnOnce(&mut Guard) -> R { let _ = allow; let mut b = Guard; f(&mut b) }
struct CoreGuard<'a>(&'a u8);
impl CoreGuard<'_> {
    fn block_on<F: Future>(self, mut future: Pin<&mut F>) -> F::Output {
        let w = std::task::Waker::noop();
        let mut cx = Context::from_waker(&w);
        loop { if let Poll::Ready(v) = future.as_mut().poll(&mut cx) { return v; } }
    }
}
struct CT { core: std::cell::Cell<bool>, x: u8 }
impl CT {
    fn take_core(&self) -> Option<CoreGuard<'_>> { if self.core.take() { Some(CoreGuard(&self.x)) } else { None } }
    fn block_on<F: Future>(&self, future: F) -> F::Output {
        let mut future = future;
        let mut future = unsafe { Pin::new_unchecked(&mut future) };
        enter(false, |blocking| {
            loop {
                if let Some(core) = self.take_core() {
                    return core.block_on(future);
                } else {
                    let notified = std::future::pending::<()>();
                    let mut notified = notified;
                    let mut notified = unsafe { Pin::new_unchecked(&mut notified) };
                    if let Some(out) = blocking.block_on(poll_fn(|cx| {
                        if notified.as_mut().poll(cx).is_ready() {
                            return Ready(None);
                        }
                        if let Ready(out) = future.as_mut().poll(cx) {
                            return Ready(Some(out));
                        }
                        Poll::Pending
                    })).expect("Failed to `Enter::block_on`") {
                        return out;
                    }
                }
            }
        })
    }
}
fn main() {
    let a = CT { core: std::cell::Cell::new(false), x: 0 };
    let b = CT { core: std::cell::Cell::new(true), x: 0 };
    println!("{:?} {:?}", a.block_on(async { "a" }), b.block_on(async { "b" }));
}
