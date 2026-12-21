// A handler's parameter T from the one impl the callable can match, where that impl's where clauses name standard
// traits the call does not decide (a closure's Clone, an async block's Send): rustc selects the only candidate
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

trait Handler<T, S>: Clone + Sized + 'static {
    type Future: Future<Output = String> + 'static;
    fn call(self, req: u32, state: S) -> Self::Future;
}

impl<F, Fut, Res, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Res> + Send,
    Res: ToString,
{
    type Future = Pin<Box<dyn Future<Output = String>>>;
    fn call(self, req: u32, _state: S) -> Self::Future {
        Box::pin(async move { format!("{}-{}", self().await.to_string(), req) })
    }
}

trait FromReq<M> {
    fn make() -> Self;
}
struct ViaDefault;
impl<A: Default> FromReq<ViaDefault> for A {
    fn make() -> Self {
        A::default()
    }
}

impl<F, Fut, Res, S, M, A> Handler<(M, A), S> for F
where
    F: FnOnce(A) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Res> + Send,
    Res: ToString,
    A: FromReq<M> + 'static,
    M: 'static,
{
    type Future = Pin<Box<dyn Future<Output = String>>>;
    fn call(self, req: u32, _state: S) -> Self::Future {
        Box::pin(async move { format!("{}-{}", self(A::make()).await.to_string(), req) })
    }
}

type Route<S> = Box<dyn Fn(u32, S) -> Pin<Box<dyn Future<Output = String>>>>;

fn get<H, T, S>(handler: H) -> Route<S>
where
    H: Handler<T, S>,
    T: 'static,
    S: 'static,
{
    Box::new(move |req, s| Box::pin(handler.clone().call(req, s)))
}

fn run<H: Handler<T, ()>, T>(h: H) -> H::Future {
    Handler::call(h, 2, ())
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

async fn user(id: u32) -> u32 {
    id + 1
}

fn main() {
    println!("{}", block_on(run(|| async { "hi" })));
    let routes: Vec<Route<()>> = vec![get(|| async { "root" }), get(user)];
    for (i, route) in routes.iter().enumerate() {
        println!("{}", block_on(route(i as u32, ())));
    }
}
