use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct Countdown(u32);
impl Future for Countdown {
    type Output = u32;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
        let count = self.get_mut();
        if count.0 == 31 { return Poll::Ready(count.0); }
        count.0 += 1;
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

fn run<F: Future>(mut future: F)
where F::Output: std::fmt::Debug {
    let mut cx = Context::from_waker(Waker::noop());
    let mut future = unsafe { Pin::new_unchecked(&mut future) };
    println!("{:?} {:?}", future.as_mut().poll(&mut cx), future.poll(&mut cx));
}

fn main() { run(AssertUnwindSafe(Countdown(30))); }
