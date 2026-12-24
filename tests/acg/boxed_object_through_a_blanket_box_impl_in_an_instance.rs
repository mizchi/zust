// A boxed trait object called through a blanket `impl<S: Service<R> + ?Sized, R> Service<R> for Box<S>` in a generic
// impl's instance (tower's `BoxService`, `self.inner.get_mut().call(request)`): the object of the instance, whose
// associated types are its bindings (`Error = E`), not the generic body's
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

pub trait Service<Request> {
    type Response;
    type Error;
    type Future: Future<Output = Result<Self::Response, Self::Error>>;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>>;
    fn call(&mut self, req: Request) -> Self::Future;
}


impl<'a, S, Request> Service<Request> for &'a mut S
where
    S: Service<Request> + 'a,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        (**self).poll_ready(cx)
    }
    fn call(&mut self, request: Request) -> S::Future {
        (**self).call(request)
    }
}

impl<S, Request> Service<Request> for Box<S>
where
    S: Service<Request> + ?Sized,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        (**self).poll_ready(cx)
    }
    fn call(&mut self, request: Request) -> S::Future {
        (**self).call(request)
    }
}

pub struct Response<B>(B);

pub struct Wrap<S>(S);
impl<S, Req, ResBody> Service<Req> for Wrap<S>
where
    S: Service<Req, Response = Response<ResBody>>,
{
    type Response = Response<Option<ResBody>>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, S::Error>>>>;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.0.poll_ready(cx)
    }
    fn call(&mut self, _req: Req) -> Self::Future {
        todo!()
    }
}

pub struct SyncWrapper<T>(T);
impl<T> SyncWrapper<T> {
    pub fn get_mut(&mut self) -> &mut T { &mut self.0 }
}

type BoxFuture<T, E> = Pin<Box<dyn Future<Output = Result<T, E>> + Send>>;

pub struct BoxService<T, U, E> {
    inner: SyncWrapper<Box<dyn Service<T, Response = U, Error = E, Future = BoxFuture<U, E>> + Send>>,
}

impl<T, U, E> Service<T> for BoxService<T, U, E> {
    type Response = U;
    type Error = E;
    type Future = BoxFuture<U, E>;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), E>> {
        self.inner.get_mut().poll_ready(cx)
    }
    fn call(&mut self, request: T) -> BoxFuture<U, E> {
        self.inner.get_mut().call(request)
    }
}

struct Echo;
impl Service<u32> for Echo {
    type Response = Response<u32>;
    type Error = String;
    type Future = BoxFuture<Response<u32>, String>;
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), String>> { Poll::Ready(Ok(())) }
    fn call(&mut self, req: u32) -> Self::Future { Box::pin(async move { Ok(Response(req + 1)) }) }
}

fn main() {
    let mut b: BoxService<u32, Response<u32>, String> = BoxService { inner: SyncWrapper(Box::new(Echo)) };
    let waker = std::task::Waker::noop();
    let mut cx = Context::from_waker(&waker);
    println!("{:?}", b.poll_ready(&mut cx).is_ready());
    let mut f = b.call(41);
    match f.as_mut().poll(&mut cx) {
        Poll::Ready(Ok(Response(n))) => println!("{n}"),
        _ => println!("other"),
    }
    let _w = Wrap(Echo);
}
