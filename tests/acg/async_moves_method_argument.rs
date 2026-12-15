use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};

static DROPS: AtomicUsize = AtomicUsize::new(0);

struct Request(u16);
impl Drop for Request {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::Relaxed);
    }
}

struct Service(u16);
impl Service {
    fn send(&mut self, request: Request) -> u16 {
        self.0 + request.0
    }

    fn inspect(&self, request: &Request) -> u16 {
        self.0 + request.0
    }
}

fn main() {
    let mut service = Service(2);
    let request = Request(40);
    let mut future = Box::pin(async move { service.send(request) });
    let mut context = Context::from_waker(Waker::noop());
    assert_eq!(future.as_mut().poll(&mut context), Poll::Ready(42));
    drop(future);
    assert_eq!(DROPS.load(Ordering::Relaxed), 1);

    let service = Service(2);
    let request = Request(40);
    let inspect = move || service.inspect(&request);
    assert_eq!(inspect(), 42);
    assert_eq!(inspect(), 42);
    drop(inspect);
    assert_eq!(DROPS.load(Ordering::Relaxed), 2);
}
