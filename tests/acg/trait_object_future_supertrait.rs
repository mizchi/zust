use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

trait Timer: Send + Sync + Future<Output = u32> {}

struct Done(u32);

impl Future for Done {
    type Output = u32;

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u32> {
        Poll::Ready(self.0)
    }
}

impl Timer for Done {}

async fn owned(timer: Pin<Box<dyn Timer>>) -> u32 {
    timer.await
}

async fn borrowed(timer: &mut Pin<Box<dyn Timer>>) -> u32 {
    timer.await
}

fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    let timer: Pin<Box<dyn Timer>> = Box::pin(Done(3));
    println!("{:?}", std::pin::pin!(owned(timer)).poll(&mut cx));
    let mut timer: Pin<Box<dyn Timer>> = Box::pin(Done(7));
    println!("{:?}", std::pin::pin!(borrowed(&mut timer)).poll(&mut cx));
}
