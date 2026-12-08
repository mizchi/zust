use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
struct JoinHandle<T>(Option<T>);
impl<T> Unpin for JoinHandle<T> {}
#[derive(Debug)] struct JoinError;
impl<T> Future for JoinHandle<T> {
    type Output = Result<T, JoinError>;
    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> { Poll::Ready(Ok(self.0.take().unwrap())) }
}
fn spawn<F: Future>(f: F) -> JoinHandle<F::Output> { let _ = f; JoinHandle(None) }
fn mk<T>(t: T) -> JoinHandle<T> { JoinHandle(Some(t)) }
async fn run() {
    let mut hs = Vec::new();
    for i in 0..3u32 { hs.push(mk(i * 10)); }
    let mut v = Vec::new();
    v.push(1);
    for h in hs { v.push(h.await.unwrap()); }
    println!("vec {:?}", v);
    let _ = spawn(async { 1 });
}
fn main() {
    let w = std::task::Waker::noop();
    let mut cx = Context::from_waker(&w);
    let mut f = std::pin::pin!(run());
    while f.as_mut().poll(&mut cx).is_pending() {}
}
