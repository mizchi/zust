// `Option::as_pin_mut` / `as_pin_ref` on a pinned Option, as a projection gives it (tokio's `Sleep` with an
// `Option<Timer>` field): a pinned `Some`'s value, pinned, and `None` stays `None`
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
struct Count(u32);
impl Future for Count {
    type Output = u32;
    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<u32> {
        self.0 += 1;
        if self.0 < 3 { Poll::Pending } else { Poll::Ready(self.0) }
    }
}
fn step(o: Pin<&mut Option<Count>>, cx: &mut Context<'_>) -> Option<Poll<u32>> {
    o.as_pin_mut().map(|f| f.poll(cx))
}
fn main() {
    let mut cx = Context::from_waker(std::task::Waker::noop());
    let mut a = Some(Count(0));
    let mut n: Option<Count> = None;
    let mut pa = Pin::new(&mut a);
    println!("{:?} {:?}", step(pa.as_mut(), &mut cx), step(pa.as_mut(), &mut cx));
    println!("{:?}", step(Pin::new(&mut n), &mut cx));
    let r = Some(Count(5));
    println!("{:?}", Pin::new(&r).as_pin_ref().map(|c| c.get_ref().0));
}
