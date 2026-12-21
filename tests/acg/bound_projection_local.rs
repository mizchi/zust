// `let f: H::Future` in an instance whose H is a closure: the projection of H's bound with the bound's arguments,
// as the signature's `-> H::Future` reads it (the impl leaves S to the trait's arguments)
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

trait Handler<T, S>: Clone + Sized + 'static {
    type Future: Future<Output = String> + 'static;
    fn call(self, req: u32, state: S) -> Self::Future;
}

impl<F, Fut, Res, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + 'static,
    Fut: Future<Output = Res>,
    Res: ToString,
{
    type Future = Pin<Box<dyn Future<Output = String>>>;
    fn call(self, req: u32, _state: S) -> Self::Future {
        Box::pin(async move { format!("{}-{}", self().await.to_string(), req) })
    }
}

struct W<H, T, S> {
    h: H,
    s: S,
    _m: PhantomData<fn() -> T>,
}

impl<H: Handler<T, S>, T, S: Clone> W<H, T, S> {
    fn go(&mut self, req: u32) -> H::Future {
        let handler = self.h.clone();
        let future: H::Future = Handler::call(handler, req, self.s.clone());
        future
    }
}

fn block_on<F: Future>(f: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());
    let mut f = Box::pin(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn main() {
    let mut w = W::<_, ((),), ()> { h: || async { "hi" }, s: (), _m: PhantomData };
    println!("{:?}", block_on(w.go(1)));
    println!("{:?}", block_on(w.go(2)));
}
