use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Service<Request> {
    type Response;
    type Error;
    type Future: Future<Output = Result<Self::Response, Self::Error>>;
    fn call(&mut self, req: Request) -> Self::Future;
}

#[derive(Debug)]
struct MyErr;
impl std::fmt::Display for MyErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "myerr") }
}
impl std::error::Error for MyErr {}

struct AddOrigin<T> { inner: T, ok: bool }

impl<T, R> Service<R> for AddOrigin<T>
where
    T: Service<R>,
    T::Future: Send + 'static,
    T::Error: Into<BoxError>,
{
    type Response = T::Response;
    type Error = BoxError;
    type Future = BoxFuture<'static, Result<Self::Response, Self::Error>>;

    fn call(&mut self, req: R) -> Self::Future {
        if !self.ok {
            let err = MyErr;
            return Box::pin(async move { Err::<Self::Response, _>(err.into()) });
        }
        let fut = self.inner.call(req);
        Box::pin(async move { fut.await.map_err(Into::into) })
    }
}

struct Echo;
impl Service<u32> for Echo {
    type Response = u32;
    type Error = MyErr;
    type Future = std::future::Ready<Result<u32, MyErr>>;
    fn call(&mut self, req: u32) -> Self::Future { std::future::ready(if req > 0 { Ok(req * 2) } else { Err(MyErr) }) }
}

fn block<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) { return v; }
    }
}

fn main() {
    let mut a = AddOrigin { inner: Echo, ok: true };
    let f: Pin<Box<dyn Future<Output = Result<u32, BoxError>> + Send>> = a.call(4);
    let r1 = block(f).map_err(|e| e.to_string());
    let mut v: Vec<BoxFuture<'static, Result<u32, BoxError>>> = Vec::new();
    v.push(a.call(5));
    println!("{:?}", block(v.pop().unwrap()).ok());
    let r2 = block(a.call(0)).map_err(|e| e.to_string());
    a.ok = false;
    let r3 = block(a.call(4)).map_err(|e| e.to_string());
    println!("{:?} {:?} {:?}", r1, r2, r3);
}
