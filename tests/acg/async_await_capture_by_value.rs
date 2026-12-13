use std::future::{self, Future};
use std::task::{Context, Poll, Waker};

fn driver(payload: String) -> impl Future<Output = String> {
    async move { payload }
}

async fn connection() -> String {
    let task = driver(String::from("connected"));
    let nested = async {
        let payload = task.await;
        payload
    };
    nested.await
}

async fn borrowed_future() -> u8 {
    let mut task = future::ready(9u8);
    let view = &mut task;
    let nested = async { view.await };
    nested.await
}

fn main() {
    let mut context = Context::from_waker(Waker::noop());
    assert_eq!(Box::pin(connection()).as_mut().poll(&mut context), Poll::Ready(String::from("connected")));
    assert_eq!(Box::pin(borrowed_future()).as_mut().poll(&mut context), Poll::Ready(9));
}
