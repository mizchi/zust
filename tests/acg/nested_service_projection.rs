trait Tower<R> {
    type Response;
}
trait Hyper<R> {
    type Response;
}
struct Bridge<S>(S);
impl<S, R> Hyper<R> for Bridge<S>
where
    S: Tower<R> + Clone,
{
    type Response = S::Response;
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
fn serve<S, B>(_: S)
where
    S: Hyper<Request<u8>, Response = Response<B>>,
{
    println!("{}", std::mem::size_of::<B>());
}
fn app<A>() {
    serve(Bridge(Map(Router(()), |req: Request<u8>| {
        Request(req.0 as u32)
    })));
}
fn main() {
    app::<u64>();
}
