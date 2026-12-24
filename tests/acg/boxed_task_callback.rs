use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};
struct Task<T> {
    func: Option<T>,
}
impl<T> Unpin for Task<T> {}
impl<T: FnOnce() -> R, R> Future for Task<T> {
    type Output = R;
    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<R> {
        let me = &mut *self;
        let func = me.func.take().expect("twice");
        Poll::Ready(func())
    }
}
fn main() {
    let data = String::from("data");
    let mut task = Task {
        func: Some(Box::new(move || data)),
    };
    let mut cx = Context::from_waker(Waker::noop());
    if let Poll::Ready(v) = Pin::new(&mut task).poll(&mut cx) {
        println!("{}", v);
    }
}
