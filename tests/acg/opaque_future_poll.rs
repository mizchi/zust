use std::future::Future;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

struct CountPolls(bool);

impl Future for CountPolls {
    type Output = u8;

    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u8> {
        if self.0 {
            Poll::Ready(42)
        } else {
            self.0 = true;
            Poll::Pending
        }
    }
}

fn opaque() -> impl Future<Output = u8> {
    CountPolls(false)
}

async fn immediate() -> u8 {
    9
}

fn main() {
    let mut future = pin!(opaque());
    let mut cx = Context::from_waker(Waker::noop());
    println!("{:?} {:?}", future.as_mut().poll(&mut cx), future.as_mut().poll(&mut cx));
    println!("{:?}", pin!(immediate()).poll(&mut cx));
}
