// The body field depends on a projection through two service adapters.
// The mapping closure fixes the request type and the router defaults to ().
trait Tower<R> {
    type Response;
}
trait Hyper<R> {
    type Response;
    type Error;
}
struct Bridge<S>(S);
impl<S, R> Hyper<R> for Bridge<S>
where
    S: Tower<R> + Clone,
{
    type Response = S::Response;
    type Error = std::convert::Infallible;
}
#[derive(Clone)]
struct Map<S, F>(S, F);
impl<S, F, R1, R2> Tower<R1> for Map<S, F>
where
    S: Tower<R2>,
    F: FnMut(R1) -> R2,
{
    type Response = S::Response;
}
struct Router<T = ()>(T);
impl<T: Clone> Clone for Router<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
struct Request<A>(A);
struct Response<A>(A);
impl Tower<Request<u32>> for Router {
    type Response = Response<u64>;
}
impl Tower<u8> for Router {
    type Response = u8;
}
trait Body {}
impl Body for u64 {}
trait Http<Req> {
    type ResBody;
}
impl<T, B1, B2> Http<B1> for T
where
    T: Hyper<Request<B1>, Response = Response<B2>>,
    B2: Body,
    T::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    type ResBody = B2;
}
struct Conn<S: Http<u8>> {
    service: S,
    data: Option<S::ResBody>,
}
fn serve<S: Http<u8>>(service: S, body: S::ResBody) -> Conn<S> {
    Conn {
        service,
        data: Some(body),
    }
}
fn main() {
    let s = Bridge(Map(Router(()), |req: Request<u8>| Request(req.0 as u32)));
    let c = serve(s, 42u64);
    println!("{}", c.data.unwrap());
}
impl<'a> Hyper<u8> for &'a u8 {
    type Response = ();
    type Error = ();
}
