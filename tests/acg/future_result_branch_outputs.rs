use std::{
    future::{self, Future},
    pin::Pin,
    task::{Context, Poll},
};

trait TryFuture: Future {
    type Ok;
    type Error;
}

impl<F, O, E> TryFuture for F
where
    F: Future<Output = Result<O, E>>,
{
    type Ok = O;
    type Error = E;
}

enum Either<A, B> {
    Left(A),
    Right(B),
}

impl<A, B> Future for Either<A, B>
where
    A: Future + Unpin,
    B: Future<Output = A::Output> + Unpin,
{
    type Output = A::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match self.get_mut() {
            Self::Left(a) => Pin::new(a).poll(cx),
            Self::Right(b) => Pin::new(b).poll(cx),
        }
    }
}

fn adapt<F, Make>(make: Make) -> F
where
    Make: FnOnce(u32) -> F,
    F: TryFuture<Error = &'static str>,
{
    make(42)
}

fn make(flag: bool) -> impl Future<Output = Result<u32, &'static str>> {
    adapt(|i| {
        if flag {
            Either::Left(Box::pin(async move { Ok(i) }))
        } else {
            Either::Right(future::ready(Err("stopped")))
        }
    })
}


fn main() {
    let mut cx = Context::from_waker(std::task::Waker::noop());
    let mut success = Box::pin(make(true));
    assert!(matches!(success.as_mut().poll(&mut cx), Poll::Ready(Ok(42))));
    let mut failure = Box::pin(make(false));
    assert!(matches!(failure.as_mut().poll(&mut cx), Poll::Ready(Err("stopped"))));
}
