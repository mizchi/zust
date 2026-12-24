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
struct Wrap<F> {
    future: F,
}
struct Project<'a, F> {
    future: Pin<&'a mut F>,
}
impl<F: Unpin> Wrap<F> {
    fn project(self: Pin<&mut Self>) -> Project<'_, F> {
        Project {
            future: Pin::new(&mut self.get_mut().future),
        }
    }
}
impl<F: TryFuture + Unpin> Future for Wrap<F> {
    type Output = F::Output;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.project().future.try_poll(cx)
    }
}
fn dispatch<F: TryFuture>(future: Pin<&mut F>, cx: &mut Context<'_>) -> Poll<F::Output> {
    future.try_poll(cx)
}
fn main() {
    let mut ctx = Context::from_waker(std::task::Waker::noop());
    let mut fut = Box::pin(Wrap {
        future: Job(std::future::ready(42)),
    });
    println!("{:?}", fut.as_mut().poll(&mut ctx));
    let mut fut = Box::pin(Job(std::future::ready(43)));
    println!("{:?}", dispatch(fut.as_mut(), &mut ctx));
}
