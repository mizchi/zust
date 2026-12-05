use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

// A poll loop over a pinned future, as executors write it: `f.as_mut().poll(cx)` reborrows the pin each turn.
fn budget<R>(f: impl FnOnce() -> R) -> R {
    f()
}
fn block_on<F: Future>(f: F) -> (F::Output, u32) {
    let waker = Waker::noop().clone();
    let mut cx = Context::from_waker(&waker);
    let mut f = f;
    let mut f = unsafe { Pin::new_unchecked(&mut f) };
    let mut turns = 0;
    loop {
        turns += 1;
        if let Poll::Ready(v) = budget(|| f.as_mut().poll(&mut cx)) {
            return (v, turns);
        }
    }
}
struct Countdown(u32);
impl Future for Countdown {
    type Output = String;
    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<String> {
        if self.0 == 0 {
            Poll::Ready("done".to_string())
        } else {
            self.0 -= 1;
            Poll::Pending
        }
    }
}
// A future that holds another and polls it through a projection
struct Twice<F> {
    inner: F,
    left: u32,
}
impl<F: Future<Output = u32>> Future for Twice<F> {
    type Output = u32;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
        let mut total = 0;
        while self.left > 0 {
            let inner = unsafe { self.as_mut().map_unchecked_mut(|s| &mut s.inner) };
            match inner.poll(cx) {
                Poll::Ready(v) => total += v,
                Poll::Pending => return Poll::Pending,
            }
            unsafe { self.as_mut().get_unchecked_mut().left -= 1 };
        }
        Poll::Ready(total)
    }
}
struct Always(u32);
impl Future for Always {
    type Output = u32;
    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<u32> {
        Poll::Ready(self.as_ref().get_ref().0)
    }
}
struct Named {
    name: String,
    n: u32,
}
fn main() {
    println!("{:?}", block_on(Countdown(3)));
    println!("{:?}", block_on(Twice { inner: Always(21), left: 2 }));
    // `set` replaces the value in place; `as_ref` / `into_ref` give shared pins
    let mut v = Named { name: "a".to_string(), n: 1 };
    let mut p = Pin::new(&mut v);
    p.set(Named { name: "b".to_string(), n: 2 });
    println!("{} {}", p.as_ref().get_ref().name, p.as_ref().n);
    p.as_mut().get_mut().n += 40;
    let r: Pin<&Named> = p.into_ref();
    let name: Pin<&String> = unsafe { r.map_unchecked(|x| &x.name) };
    println!("{} {}", name.get_ref(), r.n);
    println!("{}", v.n);
    // a boxed pin: the same reborrows
    let mut b: Pin<Box<Countdown>> = Pin::new(Box::new(Countdown(2)));
    let waker = Waker::noop().clone();
    let mut cx = Context::from_waker(&waker);
    let mut polls = vec![];
    for _ in 0..4 {
        polls.push(b.as_mut().poll(&mut cx).is_ready());
    }
    println!("{:?} {}", polls, b.as_ref().get_ref().0);
}
