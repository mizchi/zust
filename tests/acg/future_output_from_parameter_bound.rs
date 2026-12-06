use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

trait Other { type Output; fn other(&self) -> Self::Output; }
struct Work;
impl Other for Work { type Output = u8; fn other(&self) -> u8 { 1 } }
impl Future for Work {
    type Output = u64;
    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<u64> {
        Poll::Ready(1u64 << 40)
    }
}
fn future_output<F: Future + Unpin>(mut value: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());
    match Pin::new(&mut value).poll(&mut cx) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("pending"),
    }
}
fn main() {
    let value: u64 = future_output(Work);
    println!("{value} {}", Work.other());
}
