use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};
trait TryFuture: Future {
    fn try_poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output>;
}
impl<T, E, F: Future<Output = Result<T, E>>> TryFuture for F {
    fn try_poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.poll(cx)
    }
}
struct Job<T>(T);
impl<T: Unpin> Job<T> {
    fn try_poll<I>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        poll: impl Fn(Pin<&mut T>, &mut Context<'_>) -> Poll<I>,
    ) -> Poll<Result<I, ()>> {
        let task = Pin::new(&mut self.get_mut().0);
        poll(task, cx).map(Ok)
    }
}
impl<F: Future + Unpin> Future for Job<F> {
    type Output = Result<F::Output, ()>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.try_poll(cx, |fut, cx| fut.poll(cx))
    }
}
fn main() {
    let fut = Job(std::future::ready(42));
    let mut fut = Box::pin(fut);
    let mut ctx = Context::from_waker(std::task::Waker::noop());
    println!("{:?}", TryFuture::try_poll(fut.as_mut(), &mut ctx));
}
