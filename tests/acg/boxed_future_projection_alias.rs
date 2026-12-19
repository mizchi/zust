use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

trait Other {
    type Output;
}

struct ManualFuture(u32);

impl Other for ManualFuture {
    type Output = bool;
}

impl Future for ManualFuture {
    type Output = u32;

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Ready(self.0)
    }
}

trait Ext: Future {
    fn boxed<'a>(self) -> BoxFuture<'a, Self::Output>
    where
        Self: Sized + Send + 'a,
    {
        Box::pin(self)
    }

    fn boxed_qualified<'a>(self) -> BoxFuture<'a, <Self as Future>::Output>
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

    let mut job: BoxFuture<'static, u32> = ManualFuture(43).boxed();
    assert!(matches!(job.as_mut().poll(&mut cx), Poll::Ready(43)));

    let mut job: BoxFuture<'static, u32> = ManualFuture(44).boxed_qualified();
    assert!(matches!(job.as_mut().poll(&mut cx), Poll::Ready(44)));
}
