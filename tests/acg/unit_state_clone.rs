use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
trait Handler<T, S> {
    type Future: Future<Output = u8>;
    fn call(self, s: S) -> Self::Future;
}
impl<F, Fut, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone,
    Fut: Future<Output = u8> + 'static,
{
    type Future = Pin<Box<dyn Future<Output = u8>>>;
    fn call(self, _: S) -> Self::Future {
        Box::pin(self())
    }
}
impl<F, Fut, S> Handler<((), u8), S> for F
where
    F: FnOnce(u8) -> Fut + Clone,
    Fut: Future<Output = u8> + 'static,
{
    type Future = Pin<Box<dyn Future<Output = u8>>>;
    fn call(self, _: S) -> Self::Future {
        Box::pin(self(3))
    }
}
struct Service<H, T, S> {
    handler: H,
    state: S,
    marker: PhantomData<T>,
}
struct Map<A, B>(A, B);
trait Ext: Future + Sized {
    fn map<U, F: FnOnce(Self::Output) -> U>(self, f: F) -> Map<Self, F> {
        Map(self, f)
    }
}
impl<T: Future> Ext for T {}
struct Done<A>(Map<A, fn(u8) -> Result<u8, ()>>);
impl<A> Done<A> {
    fn new(x: Map<A, fn(u8) -> Result<u8, ()>>) -> Self {
        Self(x)
    }
}
impl<H: Handler<T, S> + Clone, T, S: Clone> Service<H, T, S> {
    fn call(&mut self) -> Done<H::Future> {
        let handler = self.handler.clone();
        let future = Handler::call(handler, self.state.clone());
        let future = future.map(Ok as _);
        Done::new(future)
    }
}
fn main() {
    let mut s = Service::<_, ((),), ()> {
        handler: || async { 1u8 },
        state: (),
        marker: PhantomData,
    };
    let x = s.call();
    println!("{:?}", (x.0.1)(9u8));
}
