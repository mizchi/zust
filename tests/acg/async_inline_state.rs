use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct Step(usize);

impl Drop for Step {
    fn drop(&mut self) {
        println!("drop step");
    }
}

impl Future for Step {
    type Output = u16;
    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u16> {
        let addr = &*self as *const Step as usize;
        if self.0 == 0 {
            self.0 = addr;
            Poll::Pending
        } else {
            assert_eq!(self.0, addr);
            Poll::Ready(7)
        }
    }
}

fn step() -> Step {
    println!("create");
    Step(0)
}

async fn sum() -> u16 {
    step().await + step().await
}

async fn forward(f: impl Future<Output = ()>) {
    f.await
}

async fn consume(_input: [u32; 4]) {}

struct Wait;
impl Drop for Wait {
    fn drop(&mut self) {
        println!("drop wait");
    }
}
impl Future for Wait {
    type Output = ();
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        Poll::Pending
    }
}

fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    drop(sum());
    drop(forward(Wait));
    let mut a = Box::pin(sum());
    assert!(a.as_mut().poll(&mut cx).is_pending());
    drop(a);
    let mut b = Box::pin(sum());
    assert!(b.as_mut().poll(&mut cx).is_pending());
    assert!(b.as_mut().poll(&mut cx).is_pending());
    assert_eq!(b.as_mut().poll(&mut cx), Poll::Ready(14));
    drop(b);
    let mut c = Box::pin(forward(Wait));
    assert!(c.as_mut().poll(&mut cx).is_pending());
    drop(c);
    let mut d = Box::pin(forward(consume([1; 4])));
    assert!(d.as_mut().poll(&mut cx).is_ready());
}
