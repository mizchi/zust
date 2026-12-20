use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
trait Svc<T> {
    type Response;
    type Error;
    type Future: Future<Output = Result<Self::Response, Self::Error>>;
}
trait Ext<T>: Svc<T> {
    fn map_future<F, Fut, R, E>(self, f: F) -> Map<Self, F>
    where
        Self: Sized,
        F: FnMut(Self::Future) -> Fut,
        Fut: Future<Output = Result<R, E>>,
        E: From<Self::Error>,
    {
        Map(self, f)
    }
}
impl<T, S: Svc<T>> Ext<T> for S {}
struct Map<S, F>(S, F);
impl<T, S, F, Fut, R, E> Svc<T> for Map<S, F>
where
    S: Svc<T>,
    F: FnMut(S::Future) -> Fut,
    Fut: Future<Output = Result<R, E>>,
{
    type Response = R;
    type Error = E;
    type Future = Fut;
}
struct Request<B>(B);

type BoxFut<R, E> = Pin<Box<dyn Future<Output = Result<R, E>> + Send>>;
struct BoxSvc<T, U, E>(Box<dyn Svc<T, Response = U, Error = E, Future = BoxFut<U, E>>>);
impl<T, U, E> BoxSvc<T, U, E> {
    fn new<S>(s: S) -> Self
    where
        S: Svc<T, Response = U, Error = E> + 'static,
        S::Future: Send + 'static,
    {
        let inner = s.map_future(|f| Box::pin(f) as _);
        BoxSvc(Box::new(inner))
    }
}

trait Handler<T, S> {
    type Future: Future<Output = Result<u16, ()>>;
}
impl<F, Fut, Res, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Res>,
    Res: Into<u16>,
{
    type Future = Pin<Box<dyn Future<Output = Result<u16, ()>> + Send>>;
}
struct Hsvc<H, T, S>(H, PhantomData<(T, S)>);
struct Wrap<S>(S);
impl<H, T, S, B> Svc<Request<B>> for Hsvc<H, T, S>
where
    H: Handler<T, S>,
{
    type Response = u16;
    type Error = ();
    type Future = H::Future;
}
impl<S, B> Svc<Request<B>> for Wrap<S>
where
    S: Svc<Request<B>>,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;
}
fn main() {
    let _ = BoxSvc::<Request<u8>, u16, ()>::new(Wrap(Hsvc::<_, ((),), ()>(
        || async { 3u16 },
        PhantomData,
    )));
    println!("ok");
}
