// A `&self` method whose result names no lifetime (tokio's oneshot `inner.poll_recv(cx)` of
// `fn poll_recv(&self, cx: &mut Context<'_>) -> Poll<Result<T, RecvError>>`) holds what the receiver points to,
// not the loan of the place the receiver was borrowed from: that place can be assigned while the result lives
use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
struct Inner<T> { v: Cell<Option<T>> }
impl<T> Inner<T> {
    fn poll_recv(&self, _cx: &mut Context<'_>) -> Poll<Result<T, ()>> {
        match self.v.take() { Some(v) => Poll::Ready(Ok(v)), None => Poll::Ready(Err(())) }
    }
    fn take(&self) -> Option<T> { self.v.take() }
}
struct Receiver<T> { inner: Option<Arc<Inner<T>>> }
impl<T> Future for Receiver<T> {
    type Output = Result<T, ()>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = unsafe { self.get_unchecked_mut() };
        let inner = this.inner.as_ref().unwrap();
        let ret = match inner.poll_recv(cx) { Poll::Ready(r) => r, Poll::Pending => return Poll::Pending };
        this.inner = None;
        Poll::Ready(ret)
    }
}
struct Boxed<T> { inner: Option<Box<Inner<T>>> }
fn take_out<T>(this: &mut Boxed<T>) -> Option<T> {
    let inner = this.inner.as_ref().unwrap();
    let ret = inner.take();
    this.inner = None;
    ret
}
trait Stream: Unpin { fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<()>>; }
struct Signal(u8);
impl Stream for Signal {
    fn poll_next(&mut self, _cx: &mut Context<'_>) -> Poll<Option<()>> {
        self.0 += 1;
        if self.0 > 1 { Poll::Ready(Some(())) } else { Poll::Pending }
    }
}
struct Reaper<W, S> { inner: Option<W>, signal: S }
impl<W, S> Reaper<W, S> { fn inner_mut(&mut self) -> &mut W { self.inner.as_mut().unwrap() } }
impl<W: Unpin + Iterator<Item = u8>, S: Stream> Future for Reaper<W, S> {
    type Output = u8;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u8> {
        loop {
            let registered = self.signal.poll_next(cx).is_pending();
            if let Some(status) = self.inner_mut().next() {
                return Poll::Ready(status);
            }
            if registered { return Poll::Pending; }
        }
    }
}
fn main() {
    let w = std::task::Waker::noop();
    let mut cx = Context::from_waker(&w);
    let mut r = Receiver { inner: Some(Arc::new(Inner { v: Cell::new(Some("one")) })) };
    println!("{:?} {}", Pin::new(&mut r).poll(&mut cx), r.inner.is_none());
    let mut b = Boxed { inner: Some(Box::new(Inner { v: Cell::new(Some(String::from("two"))) })) };
    println!("{:?} {}", take_out(&mut b), b.inner.is_none());
    let mut reaper = Reaper { inner: Some(vec![3u8].into_iter()), signal: Signal(0) };
    println!("{:?}", Pin::new(&mut reaper).poll(&mut cx));
}
