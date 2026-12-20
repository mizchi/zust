use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
struct Wait<F>(F);
impl<T, F: FnMut(&mut Context<'_>) -> Poll<T>> Future for Wait<F> {
    type Output = T;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        unsafe { (self.as_mut().get_unchecked_mut().0)(cx) }
    }
}
fn wait<T, F: FnMut(&mut Context<'_>) -> Poll<T>>(f: F) -> Wait<F> {
    Wait(f)
}
fn drive<F: Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = Context::from_waker(Waker::noop());
    match f.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!(),
    }
}
fn main() {
    let (x, y) = drive(async {
        wait(move |_: &mut Context<'_>| {
            if true {
                Poll::Ready((2i32, 3i32))
            } else {
                Poll::Pending
            }
        })
        .await
    });
    println!("{} {}", x, y);
}
