// An async fn's future held first in a wrapper future (a timeout) is not run inline by the wrapper's .await: the
// wrapper still polls its own part while the inner one waits
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
struct Never;
impl Future for Never { type Output = (); fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> { Poll::Pending } }
// polls `a`; gives up after `left` polls
struct Timeout<F> { a: F, left: u32 }
impl<F: Future> Future for Timeout<F> {
    type Output = Option<F::Output>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<F::Output>> {
        let me = unsafe { self.get_unchecked_mut() };
        if let Poll::Ready(v) = unsafe { Pin::new_unchecked(&mut me.a) }.poll(cx) { return Poll::Ready(Some(v)); }
        if me.left == 0 { return Poll::Ready(None); }
        me.left -= 1;
        Poll::Pending
    }
}
async fn forever() -> u32 { Never.await; 1 }
async fn body() -> &'static str {
    match (Timeout { a: forever(), left: 3 }).await { Some(_) => "done", None => "timed out" }
}
fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    let mut f = std::pin::pin!(body());
    for i in 0..10 {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) { println!("{} after {} polls", v, i + 1); return; }
    }
    println!("still pending after 10 polls");
}
