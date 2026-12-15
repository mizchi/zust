use std::sync::Arc;
struct Shared(u8);
trait Service<R> {
    type Response;
    type Error;
    type Future;
    fn call(&mut self, request: R) -> Self::Future;
}
struct Request<T>(T);
struct Response<T>(T);
trait Body {}
#[derive(Clone, Default)]
struct Bytes(u8);
impl Body for Bytes {}
#[derive(Clone)]
struct Base;
struct Done<T>(T);
impl Service<Request<Bytes>> for Base {
    type Response = Response<u8>;
    type Error = ();
    type Future = Done<u8>;
    fn call(&mut self, request: Request<Bytes>) -> Self::Future {
        Done(request.0.0)
    }
}
trait Policy<B, E> {}
#[derive(Clone)]
struct Standard {
    resource: Option<Arc<Shared>>,
    history: Vec<String>,
}
impl<B: Body, E> Policy<B, E> for Standard {}
struct FollowRedirect<S, P = Standard>(S, P);
struct ResponseFuture<S, B, P>(S, B, P)
where
    S: Service<Request<B>>;
impl<B, R, S, P> Service<Request<B>> for FollowRedirect<S, P>
where
    S: Service<Request<B>, Response = Response<R>> + Clone,
    B: Body + Default,
    P: Policy<B, S::Error> + Clone,
{
    type Response = Response<R>;
    type Error = S::Error;
    type Future = ResponseFuture<S, B, P>;
    fn call(&mut self, request: Request<B>) -> Self::Future {
        ResponseFuture(self.0.clone(), request.0, self.1.clone())
    }
}
impl Service<&mut u16> for Base {
    type Response = u32;
    type Error = ();
    type Future = Done<u16>;
    fn call(&mut self, request: &mut u16) -> Self::Future {
        Done(*request)
    }
}
type LayeredService = FollowRedirect<Base>;
type LayeredFuture = <LayeredService as Service<Request<Bytes>>>::Future;
enum Deferred {
    Follow(LayeredFuture),
}
fn main() {
    let policy = Standard {
        resource: Some(Arc::new(Shared(11))),
        history: vec![String::from("redirect")],
    };
    let mut service = FollowRedirect(Base, policy);
    let Deferred::Follow(future) = Deferred::Follow(service.call(Request(Bytes(7))));
    assert_eq!(future.1.0, 7);
    assert_eq!(future.2.resource.unwrap().0, 11);
    assert_eq!(future.2.history.len(), 1);
}
