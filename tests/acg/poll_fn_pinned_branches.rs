use std::future::{Future, pending, poll_fn, ready};
use std::task::{Context, Poll};
type Error = Box<dyn std::error::Error + Send + Sync>;
async fn run() {
    let mut conn = std::pin::pin!(ready(Ok::<(), Error>(())));
    let mut signal = std::pin::pin!(pending::<()>());
    let value = {
        let mut futures = (conn.as_mut(), &mut signal);
        let futures = &mut futures;
        poll_fn(|cx| {
            let (request, stop) = &mut *futures;
            if let Poll::Ready(out) = request.as_mut().poll(cx) {
                return Poll::Ready(Some(out));
            }
            if stop.as_mut().poll(cx).is_ready() {
                return Poll::Ready(None);
            }
            Poll::Pending
        })
        .await
    };
    let _again = conn.as_mut();
    println!("{}", value.unwrap().is_ok());
}
fn main() {
    let mut fut = std::pin::pin!(run());
    let mut cx = Context::from_waker(std::task::Waker::noop());
    assert!(fut.as_mut().poll(&mut cx).is_ready());
}
