use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
struct MaybeDone<F: Future> { f: F, out: Option<F::Output> }
fn maybe_done<F: IntoFuture>(future: F) -> MaybeDone<F::IntoFuture> { MaybeDone { f: future.into_future(), out: None } }
async fn val(x: u32) -> u32 { x * 2 }
fn noop_raw() -> RawWaker { fn c(_: *const ()) -> RawWaker { noop_raw() } fn n(_: *const ()) {} static V: RawWakerVTable = RawWakerVTable::new(c, n, n, n); RawWaker::new(std::ptr::null(), &V) }
fn main() {
    let w = unsafe { Waker::from_raw(noop_raw()) };
    let mut cx = Context::from_waker(&w);
    let mut m = maybe_done(val(21));
    let f = unsafe { Pin::new_unchecked(&mut m.f) };
    if let Poll::Ready(v) = f.poll(&mut cx) { m.out = Some(v); }
    println!("{:?}", m.out);
}
