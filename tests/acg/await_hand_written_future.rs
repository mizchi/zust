// `.await` of a program's own Future type: its value is the impl's `Output` (`CountDown`'s u64, `Fallible`'s
// Result, which `?` takes apart), also through `&mut F`, `Pin<&mut F>` and `Box::pin`. The async fns are built
// and dropped here (zustc runs them as it builds them; they print nothing); a plain `block_on` polls the futures
use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::task::{Context, Poll};
struct CountDown { left: u32, value: u64 }
impl Future for CountDown {
    type Output = u64;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u64> {
        if self.left == 0 {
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
struct Delayed(u64);
impl IntoFuture for Delayed {
    type Output = u64;
    type IntoFuture = CountDown;

    fn into_future(self) -> CountDown {
        CountDown { left: 1, value: self.0 + 1 }
    }
}
async fn converted() -> u64 {
    let output = Delayed(41).await;
    output
}
async fn add(a: u64) -> u64 {
    let b: u64 = CountDown { left: 2, value: 40 }.await;
    a + b
}
async fn try_it(ok: bool) -> Result<u8, String> {
    let v: u8 = Fallible(ok).await?;
    Ok(v + 1)
}
async fn by_ref() -> u64 {
    let mut f = CountDown { left: 1, value: 5 };
    let y: u64 = (&mut f).await;
    let mut g = CountDown { left: 1, value: 6 };
    let z: u64 = unsafe { Pin::new_unchecked(&mut g) }.await;
    let w: u64 = Box::pin(CountDown { left: 0, value: 7 }).await;
    y + z + w
}
fn block_on<F: Future>(f: F) -> F::Output {
    let mut cx = Context::from_waker(std::task::Waker::noop());
    let mut f = f;
    let mut f = unsafe { Pin::new_unchecked(&mut f) };
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}
fn main() {
    drop(add(1));
    drop(try_it(true));
    drop(by_ref());
    let mut c = CountDown { left: 2, value: 4 };
    println!("{}", block_on(&mut c));
    println!("{} {:?}", block_on(CountDown { left: 1, value: 3 }), block_on(Fallible(false)));
    println!("{}", block_on(converted()));
}
