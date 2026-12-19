use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

trait Ext: Future {
    fn boxed<'a>(self) -> BoxFuture<'a, Self::Output>
    where
        Self: Sized + Send + 'a,
    {
        Box::pin(self)
    }
}
impl<F: ?Sized + Future> Ext for F {}

fn make(n: u32) -> BoxFuture<'static, u32> { async move { n + 1 }.boxed() }
fn main() {
    let mut job = make(41);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(job.as_mut().poll(&mut cx), Poll::Ready(42)));
}
