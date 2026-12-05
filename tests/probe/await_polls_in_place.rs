// An async fn's future runs its body at its first poll, and `.await` of a program's own Future in it polls that
// future in place until it is ready (a pending poll yields the thread); its value is the impl's `Output`. The
// program's own executor drives the async fns (see docs/language.md)
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}
struct CountDown { left: u32, value: u64, polls: u32 }
impl Future for CountDown {
    type Output = u64;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u64> {
        self.polls += 1;
        if self.left == 0 {
            println!("ready after {} polls", self.polls);
            Poll::Ready(self.value)
        } else {
            self.left -= 1;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}
struct Fallible(bool);
impl Future for Fallible {
    type Output = Result<u8, String>;
    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Ready(if self.0 { Ok(7) } else { Err("no".to_string()) })
    }
}
async fn add(a: u64) -> u64 {
    a + CountDown { left: 2, value: 40, polls: 0 }.await
}
async fn try_it(ok: bool) -> Result<u8, String> {
    Ok(Fallible(ok).await? + 1)
}
async fn by_ref() -> u64 {
    let mut f = CountDown { left: 1, value: 5, polls: 0 };
    let y = (&mut f).await;
    println!("f polled {} times", f.polls);
    let z = Box::pin(CountDown { left: 0, value: 7, polls: 0 }).await;
    y + z
}
fn main() {
    println!("{}", block_on(add(1)));
    println!("{:?} {:?}", block_on(try_it(true)), block_on(try_it(false)));
    println!("{}", block_on(by_ref()));
}
