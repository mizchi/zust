use std::future::Future;
use std::marker::PhantomData;
struct ServiceFn<F>(F);
fn service_fn<F>(f: F) -> ServiceFn<F> {
    ServiceFn(f)
}
trait Service<T> {
    type Response;
    type Error;
    type Future: Future<Output = Result<Self::Response, Self::Error>>;
    fn call(&mut self, t: T) -> Self::Future;
}
impl<F, Fut, T, R, E> Service<T> for ServiceFn<F>
where
    F: FnMut(T) -> Fut,
    Fut: Future<Output = Result<R, E>>,
{
    type Response = R;
    type Error = E;
    type Future = Fut;
    fn call(&mut self, t: T) -> Fut {
        (self.0)(t)
    }
}
struct Route<E>(PhantomData<E>);
impl<E> Route<E> {
    fn new<T: Service<u8, Error = E>>(_: T) -> Self {
        Self(PhantomData)
    }
}
struct Router<E> {
    fallback: Route<E>,
}
impl<E> Router<E> {
    fn new() -> Self {
        let fallback = Route::new(service_fn(|_: u8| async { Ok(42u16) }));
        Self { fallback }
    }
}
fn main() {
    let _ = Router::<String>::new();
    println!("ok");
}
