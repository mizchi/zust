// std's futures as a generic fn bounded by Future / IntoFuture sees them: future::ready / pending, `&mut F`,
// AssertUnwindSafe, and IntoFuture's into_future
use std::future::{self, Future, IntoFuture};
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

fn poll_once<F: Future + Unpin>(f: &mut F) -> Poll<F::Output> {
    let mut cx = Context::from_waker(Waker::noop());
    Pin::new(f).poll(&mut cx)
}

fn into<F: IntoFuture>(f: F) -> F::IntoFuture {
    f.into_future()
}

fn main() {
    let mut r = future::ready(5);
    println!("{:?}", poll_once(&mut r));
    let mut p = future::pending::<i32>();
    println!("{:?}", poll_once(&mut p));
    let mut r2 = future::ready("a");
    let mut by_ref = &mut r2;
    println!("{:?}", poll_once(&mut by_ref));
    let mut a = AssertUnwindSafe(future::ready(7));
    println!("{:?}", poll_once(&mut a));
    let mut i = into(future::ready(9));
    println!("{:?}", poll_once(&mut i));
    let mut j = <future::Ready<u8> as IntoFuture>::into_future(future::ready(3));
    println!("{:?}", poll_once(&mut j));
}
