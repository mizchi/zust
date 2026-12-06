use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

fn call<R>(f: impl FnOnce() -> R) -> R {
    f()
}

fn run<F: Future>(future: F) -> F::Output {
    let waker = Waker::noop().clone();
    let mut context = Context::from_waker(&waker);
    let mut future = future;
    let mut future = unsafe { Pin::new_unchecked(&mut future) };
    loop {
        if let Poll::Ready(value) = call(|| future.as_mut().poll(&mut context)) {
            return value;
        }
    }
}

fn main() {
    let value = 31u32;
    println!("{}", run(async { &value }));
}
