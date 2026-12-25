use std::{
    future::Future,
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll, Waker},
};
trait Listener {}
struct Tcp;
impl Listener for Tcp {}
struct Incoming<'a, L>(&'a L);
struct Request<B>(B);
trait Service<R> {
    type Error;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>>;
}
impl<R, S: Service<R> + ?Sized> Service<R> for &mut S {
    type Error = S::Error;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        println!("forward");
        (**self).poll_ready(cx)
    }
}
struct Router;
impl<L: Listener> Service<Incoming<'_, L>> for Router {
    type Error = ();
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
        println!("incoming");
        Poll::Ready(Ok(()))
    }
}
impl<B> Service<Request<B>> for Router {
    type Error = ();
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
        println!("request");
        Poll::Ready(Ok(()))
    }
}
struct Ready<T, R> {
    inner: Option<T>,
    _p: PhantomData<R>,
}
impl<T, R> Unpin for Ready<T, R> {}
impl<T, R> Future for Ready<T, R>
where
    T: Service<R>,
{
    type Output = Result<T, T::Error>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        std::task::ready!(self.inner.as_mut().expect("polled").poll_ready(cx))?;
        Poll::Ready(Ok(self.inner.take().expect("used")))
    }
}
fn main() {
    let mut r = Router;
    let mut task = Ready::<&mut Router, Incoming<'_, Tcp>> {
        inner: Some(&mut r),
        _p: PhantomData,
    };
    let mut cx = Context::from_waker(Waker::noop());
    assert!(Pin::new(&mut task).poll(&mut cx).is_ready());
    let mut task = Ready::<&mut Router, Request<u8>> {
        inner: Some(&mut r),
        _p: PhantomData,
    };
    assert!(Pin::new(&mut task).poll(&mut cx).is_ready());
}
