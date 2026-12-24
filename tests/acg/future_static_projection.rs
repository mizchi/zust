// The future's body type B is fixed by the response. Its static bound
// and the one on S::Future both need checking after normalization.
use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::task::{Context, Poll};

trait Service {
    type Response;
    type Future;
}
struct Server<T>(T);
impl<T> Service for Server<T> {
    type Response = Vec<u32>;
    type Future = T;
}

struct Conn<S>(S);
impl<S, B> Future for Conn<S>
where
    S: Service<Response = Vec<B>>,
    S::Future: 'static,
    B: 'static,
{
    type Output = u32;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u32> {
        Poll::Ready(42)
    }
}

async fn run() {
    let mut conn = std::pin::pin!(Conn(Server(std::future::ready(()))));
    let f = &mut conn;
    let result = poll_fn(|cx| {
        let val = match Future::poll(Pin::new(&mut *f), cx) {
            Poll::Ready(v) => v,
            Poll::Pending => return Poll::Pending,
        };
        Poll::Ready(val)
    }).await;
    println!("{}", result);
}

fn main() {
    let mut fut = std::pin::pin!(run());
    let mut cx = Context::from_waker(std::task::Waker::noop());
    assert!(fut.as_mut().poll(&mut cx).is_ready());
}
