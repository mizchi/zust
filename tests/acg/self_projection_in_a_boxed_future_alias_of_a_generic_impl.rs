use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub trait Service<R> {
    type Response;
    type Future: Future<Output = Self::Response>;
    fn call(&mut self, r: R) -> Self::Future;
}
pub struct Mk<C> { c: C }
impl<C> Service<u32> for Mk<C> where C: Send + 'static {
    type Response = u64;
    type Future = BoxFuture<'static, Self::Response>;
    fn call(&mut self, r: u32) -> Self::Future {
        Box::pin(async move { r as u64 + 1 })
    }
}
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop { if let Poll::Ready(v) = f.as_mut().poll(&mut cx) { return v; } }
}
fn main() {
    let mut m = Mk { c: 1u8 };
    println!("{}", block_on(m.call(4)) + 1);
}
