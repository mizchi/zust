use std::future::{poll_fn, Future};
use std::ops::{Deref, DerefMut};
use std::task::{Context, Poll, Waker};

trait Service {}

trait ServiceExt {
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<u8>;
}

impl<T: Service> ServiceExt for T {
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<u8> {
        Poll::Ready(1)
    }
}

struct Client;

impl Client {
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<u16> {
        Poll::Ready(2)
    }
}

struct Pooled<T>(T);

impl<T> Deref for Pooled<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Pooled<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

fn ready(mut client: Pooled<Client>) -> impl Future<Output = u16> {
    async move { poll_fn(|cx| client.poll_ready(cx)).await }
}

fn main() {
    let mut future = Box::pin(ready(Pooled(Client)));
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(future.as_mut().poll(&mut cx), Poll::Ready(2));
}
