use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

enum Either<A, B> { Left(A), Right(B) }

impl<A, B> Future for Either<A, B>
where
    A: Future,
    B: Future<Output = A::Output>,
{
    type Output = A::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // The enum and its active field stay in place while pinned.
        match unsafe { self.get_unchecked_mut() } {
            Either::Left(left) => unsafe { Pin::new_unchecked(left) }.poll(cx),
            Either::Right(right) => unsafe { Pin::new_unchecked(right) }.poll(cx),
        }
    }
}

async fn left() -> u8 { 3 }
async fn right() -> u8 { 7 }

fn choose(first: bool) -> impl Future<Output = u8> {
    match first {
        true => Either::Left(left()),
        false => Either::Right(right()),
    }
}

fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    println!("{:?}", std::pin::pin!(choose(true)).poll(&mut cx));
    println!("{:?}", std::pin::pin!(choose(false)).poll(&mut cx));
}
