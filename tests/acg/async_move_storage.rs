use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct Step(&'static str, usize);

impl Drop for Step {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
impl Future for Step {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        let address = &*self as *const Step as usize;
        if self.1 == 0 {
            println!("pending {}", self.0);
            self.1 = address;
            Poll::Pending
        } else {
            assert_eq!(address, self.1);
            println!("ready {}", self.0);
            Poll::Ready(())
        }
    }
}

fn left() -> Step {
    Step("left", 0)
}
fn right() -> Step {
    Step("right", 0)
}
fn first() -> Step {
    Step("first", 0)
}
fn second() -> Step {
    Step("second", 0)
}
fn note() {
    println!("note");
}

struct Pair {
    a: Option<Step>,
    b: Option<Step>,
}
impl Future for Pair {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let _ = &self.b;
        Pin::new(self.a.as_mut().unwrap()).poll(cx)
    }
}

async fn sequence() {
    let a = left();
    let b = right();
    let c = first();
    let d = second();
    let pair = Pair {
        a: Some(a),
        b: Some(b),
    };
    c.await;
    d.await;
    pair.await;
}
async fn single() {
    let c = first();
    note();
    c.await;
}
async fn joined() {
    let a = left();
    let b = right();
    let pair = Pair {
        a: Some(a),
        b: Some(b),
    };
    pair.await
}
fn fail() -> Step {
    panic!("fail");
}
fn stop() {
    panic!("stop");
}

async fn interrupted() {
    let s = first();
    stop();
    s.await;
}
async fn constructing() {
    let a = left();
    let b = right();
    let c = fail();
    let pair = Pair {
        a: Some(a),
        b: Some(b),
    };
    c.await;
    pair.await;
}
fn check_unwind() {
    let mut cx = Context::from_waker(Waker::noop());
    let mut f = Box::pin(interrupted());
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f.as_mut().poll(&mut cx)));
    println!("failed {}", result.is_err());
    drop(f);
    let mut f = Box::pin(constructing());
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f.as_mut().poll(&mut cx)));
    println!("failed {}", result.is_err());
    drop(f);
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    check_unwind();
    let mut cx = Context::from_waker(Waker::noop());
    for i in 0..=4 {
        println!("polls {}", i);
        let mut f = Box::pin(sequence());
        for j in 0..i {
            assert_eq!(f.as_mut().poll(&mut cx).is_ready(), j == 3);
        }
        drop(f);
    }
    let mut f = Box::pin(single());
    assert!(f.as_mut().poll(&mut cx).is_pending());
    drop(f);
    let mut f = Box::pin(joined());
    assert!(f.as_mut().poll(&mut cx).is_pending());
    assert!(f.as_mut().poll(&mut cx).is_ready());
}
