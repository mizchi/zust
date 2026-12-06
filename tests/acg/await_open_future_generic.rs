use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
struct Timeout<T> { value: T }
#[derive(Debug)] struct Elapsed;
impl<T> Future for Timeout<T> where T: Future {
    type Output = Result<T::Output, Elapsed>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let v = unsafe { self.map_unchecked_mut(|s| &mut s.value) };
        match v.poll(cx) { Poll::Ready(x) => Poll::Ready(Ok(x)), Poll::Pending => Poll::Ready(Err(Elapsed)) }
    }
}
fn timeout<F>(f: F) -> Timeout<F::IntoFuture> where F: IntoFuture { Timeout { value: f.into_future() } }
struct S<T>(T);
struct Permit<'a, T>(&'a T);
impl<T: Copy> S<T> { async fn reserve(&self) -> Result<Permit<'_, T>, ()> { Ok(Permit(&self.0)) }
 async fn send_timeout(&self) -> Option<T> {
    let permit = match timeout(self.reserve()).await { Err(_) => return None, Ok(Err(())) => return None, Ok(Ok(p)) => p };
    Some(*permit.0)
} }
fn noop_raw() -> RawWaker { fn c(_: *const ()) -> RawWaker { noop_raw() } fn n(_: *const ()) {} static V: RawWakerVTable = RawWakerVTable::new(c, n, n, n); RawWaker::new(std::ptr::null(), &V) }
fn main() {
    let w = unsafe { Waker::from_raw(noop_raw()) };
    let mut cx = Context::from_waker(&w);
    let s = S(7);
    let mut f = Box::pin(s.send_timeout());
    println!("{:?}", f.as_mut().poll(&mut cx));
}
