#![allow(dead_code, unused_variables, unused_assignments)]
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct Resource(u8);

impl Resource {
    fn first() -> Self {
        println!("make 1");
        Resource(1)
    }

    fn second() -> Self {
        println!("make 2");
        Resource(2)
    }
}

impl Drop for Resource {
    fn drop(&mut self) {
        println!("release {}", self.0);
    }
}

struct Pair {
    a: Option<Resource>,
    b: Option<Resource>,
}

struct Step(bool);

impl Drop for Step {
    fn drop(&mut self) {
        println!("drop child");
    }
}

impl Future for Step {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            Poll::Pending
        }
    }
}

fn step() -> Step {
    println!("start child");
    Step(false)
}

fn note() {
    println!("resumed");
}

async fn assigned() {
    let pair;
    let a = Resource::first();
    let b = Resource::second();
    step().await;
    note();
    pair = Pair { a: Some(a), b: Some(b) };
    note();
}

async fn returned() -> Pair {
    let a = Resource::first();
    let b = Resource::second();
    step().await;
    Pair { a: Some(a), b: Some(b) }
}

async fn deferred() {
    let a;
    step().await;
    a = Resource::first();
}

fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    drop(assigned());
    let mut a = Box::pin(assigned());
    assert!(a.as_mut().poll(&mut cx).is_pending());
    drop(a);
    let mut b = Box::pin(assigned());
    assert!(b.as_mut().poll(&mut cx).is_pending());
    assert!(b.as_mut().poll(&mut cx).is_ready());
    println!("assigned");
    drop(b);
    let mut c = Box::pin(returned());
    assert!(c.as_mut().poll(&mut cx).is_pending());
    drop(c);
    let mut d = Box::pin(returned());
    assert!(d.as_mut().poll(&mut cx).is_pending());
    let Poll::Ready(pair) = d.as_mut().poll(&mut cx) else { panic!() };
    drop(d);
    println!("returned");
    drop(pair);
    let mut e = Box::pin(deferred());
    assert!(e.as_mut().poll(&mut cx).is_pending());
    assert!(e.as_mut().poll(&mut cx).is_ready());
    println!("deferred");
}
