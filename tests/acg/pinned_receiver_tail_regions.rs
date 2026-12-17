use std::future::Future;
use std::pin::Pin as Pinned;
use std::task::{Context, Poll, Waker};

struct Value(u32);

impl Value {
    fn shared(self: Pinned<&Self>) -> &'static str {
        "shared"
    }

    fn unique(self: Pinned<&mut Self>) -> &'static str {
        "unique"
    }

    fn read(self: Pinned<&Self>, _other: &u32) -> &u32 {
        &self.get_ref().0
    }

    fn independent<'a>(self: Pinned<&Self>, other: &'a u32) -> &'a u32 {
        other
    }
}

fn shared_tail() -> &'static str {
    let local = Value(1);
    Pinned::new(&local).shared()
}

fn mutable_tail() -> &'static str {
    let mut local = Value(2);
    Pinned::new(&mut local).unique()
}

fn mutable_return() -> &'static str {
    let mut local = Value(3);
    let mut pinned = Pinned::new(&mut local);
    return pinned.as_mut().unique();
}

fn read_tail(value: &Value) -> &u32 {
    let other = 4;
    Pinned::new(value).read(&other)
}

fn independent_tail(other: &u32) -> &u32 {
    let local = Value(1);
    Pinned::new(&local).independent(other)
}

struct Ready<'a>(&'a u32);

impl<'a> Future for Ready<'a> {
    type Output = &'a u32;

    fn poll(self: Pinned<&mut Self>, _: &mut Context<'_>) -> Poll<&'a u32> {
        Poll::Ready(self.get_mut().0)
    }
}

fn poll_tail(value: &u32) -> Poll<&u32> {
    let mut future = Ready(value);
    let mut cx = Context::from_waker(Waker::noop());
    Pinned::new(&mut future).poll(&mut cx)
}

fn main() {
    println!("{}", shared_tail());
    println!("{}", mutable_tail());
    println!("{}", mutable_return());
    println!("{}", read_tail(&Value(5)));
    println!("{:?}", poll_tail(&6));
    println!("{}", independent_tail(&7));
}
