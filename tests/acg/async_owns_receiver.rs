use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
            return out;
        }
    }
}
struct Receiver(u32);
impl Drop for Receiver {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
impl Future for Receiver {
    type Output = Result<u32, ()>;
    fn poll(self: std::pin::Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Ready(Ok(self.0))
    }
}
fn main() {
    let rx = Receiver(7);
    let f = async move { rx.await.map_err(|_| 0u8) };
    println!("{:?}", block_on(f));
    let rx = Receiver(9);
    let f = async move { rx.await };
    drop(f);
}
