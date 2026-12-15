use std::{future::Future, pin::Pin, task::{Context, Poll, Waker}};

struct Reply(u32);
impl Future for Reply {
    type Output = Result<u32, ()>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Ready(Ok(self.0))
    }
}

struct Service(u32);
impl Service {
    fn start(&mut self) -> Pin<Box<dyn Future<Output = Result<u32, ()>> + Send>> {
        Box::pin(Reply(self.0))
    }
}

fn main() {
    let mut service = Service(42);
    let borrowed = &mut service;
    let mut future = borrowed.start();
    service.0 = 0;
    assert_eq!(service.0, 0);
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(future.as_mut().poll(&mut cx), Poll::Ready(Ok(42)));
}
