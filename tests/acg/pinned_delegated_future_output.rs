use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

trait Call<A> {
    type Output;
    fn call_once(self, input: A) -> Self::Output;
}

impl<F, A, R> Call<A> for F
where
    F: FnOnce(A) -> R,
{
    type Output = R;

    fn call_once(self, input: A) -> R {
        self(input)
    }
}

struct Map<F, M>(F, Option<M>);

impl<F, M, R> Future for Map<F, M>
where
    F: Future,
    M: Call<F::Output, Output = R>,
{
    type Output = R;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<R> {
        // The future stays in place, and the callback is stored separately.
        let Map(future, callback) = unsafe { self.get_unchecked_mut() };
        let value = match unsafe { Pin::new_unchecked(future) }.poll(cx) {
            Poll::Ready(value) => value,
            Poll::Pending => return Poll::Pending,
        };
        let callback = callback.take().unwrap();
        Poll::Ready(callback.call_once(value))
    }
}

fn map<F, M, R>(future: F, callback: M) -> Map<F, M>
where
    F: Future,
    M: Call<F::Output, Output = R>,
{
    Map(future, Some(callback))
}

struct Delegated<F, M>(Map<F, M>);

impl<F, M> Future for Delegated<F, M>
where
    Map<F, M>: Future,
{
    type Output = <Map<F, M> as Future>::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // The inner future remains at the same address as its enclosing field.
        unsafe { self.map_unchecked_mut(|wrapper| &mut wrapper.0) }.poll(cx)
    }
}

struct Twice(bool);
impl Future for Twice {
    type Output = u32;

    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u32> {
        if self.0 {
            Poll::Ready(41)
        } else {
            self.0 = true;
            Poll::Pending
        }
    }
}

fn boxed(
    future: Pin<Box<dyn Future<Output = u32> + Send>>,
) -> Pin<Box<dyn Future<Output = u64> + Send>> {
    Box::pin(Delegated(map(future, |n: u32| u64::from(n) + 1)))
}

fn main() {
    let mut p = boxed(Box::pin(Twice(false)));
    let mut cx = Context::from_waker(std::task::Waker::noop());
    assert!(matches!(p.as_mut().poll(&mut cx), Poll::Pending));
    assert!(matches!(p.as_mut().poll(&mut cx), Poll::Ready(42)));
}
