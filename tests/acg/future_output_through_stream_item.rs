use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

trait Source {
    type Item;
    fn take(&mut self) -> Option<Self::Item>;
}

struct ReadyNext<'a, S: ?Sized> {
    stream: &'a mut S,
}
impl<S: Source<Item = Result<T, E>> + ?Sized, T, E> Future for ReadyNext<'_, S> {
    type Output = Result<Option<T>, E>;
    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Ready(self.stream.take().transpose())
    }
}

struct Iter<I>(I);
impl<I: Iterator> Source for Iter<I> {
    type Item = I::Item;
    fn take(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
}

fn block_on<T>(mut f: impl Future<Output = T> + Unpin) -> T {
    let mut cx = Context::from_waker(Waker::noop());
    match Pin::new(&mut f).poll(&mut cx) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("pending"),
    }
}

fn main() {
    let mut stream = Iter([Ok::<u8, u16>(7)].into_iter());
    println!("{:?}", block_on(ReadyNext { stream: &mut stream }));
}
