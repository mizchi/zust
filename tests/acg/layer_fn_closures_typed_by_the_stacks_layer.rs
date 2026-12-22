// tower's ServiceBuilder as tonic's Endpoint builds its stack: `layer_fn` closures whose parameters only the stack's
// `layer(conn)` gives, through `Stack`'s `Outer: Layer<Inner::Service>` and `LayerFn`'s `F: Fn(S) -> Out`
trait Layer<S> {
    type Service;
    fn layer(&self, inner: S) -> Self::Service;
}
struct LayerFn<F> { f: F }
impl<F, S, Out> Layer<S> for LayerFn<F> where F: Fn(S) -> Out {
    type Service = Out;
    fn layer(&self, inner: S) -> Out { (self.f)(inner) }
}
struct Identity;
impl<S> Layer<S> for Identity {
    type Service = S;
    fn layer(&self, s: S) -> S { s }
}
struct Stack<I, O> { inner: I, outer: O }
impl<S, I, O> Layer<S> for Stack<I, O> where I: Layer<S>, O: Layer<I::Service> {
    type Service = O::Service;
    fn layer(&self, s: S) -> O::Service { self.outer.layer(self.inner.layer(s)) }
}
enum Either<A, B> { Left(A), Right(B) }
impl<S, A: Layer<S>, B: Layer<S>> Layer<S> for Either<A, B> {
    type Service = Either<A::Service, B::Service>;
    fn layer(&self, s: S) -> Self::Service {
        match self {
            Either::Left(a) => Either::Left(a.layer(s)),
            Either::Right(b) => Either::Right(b.layer(s)),
        }
    }
}
struct ServiceBuilder<L> { layer: L }
impl ServiceBuilder<Identity> {
    fn new() -> Self { ServiceBuilder { layer: Identity } }
}
impl<L> ServiceBuilder<L> {
    fn layer<T>(self, layer: T) -> ServiceBuilder<Stack<T, L>> { ServiceBuilder { layer: Stack { inner: layer, outer: self.layer } } }
    fn layer_fn<F>(self, f: F) -> ServiceBuilder<Stack<LayerFn<F>, L>> { self.layer(LayerFn { f }) }
    fn option_layer<T>(self, layer: Option<T>) -> ServiceBuilder<Stack<Either<T, Identity>, L>> {
        self.layer(match layer { Some(l) => Either::Left(l), None => Either::Right(Identity) })
    }
    fn into_inner(self) -> L { self.layer }
}
struct AddOrigin<T> { inner: T, origin: String }
impl<T> AddOrigin<T> { fn new(inner: T, origin: String) -> Self { AddOrigin { inner, origin } } }
struct UserAgent<T> { inner: T, agent: Option<String> }
impl<T> UserAgent<T> { fn new(inner: T, agent: Option<String>) -> Self { UserAgent { inner, agent } } }
struct GrpcTimeout<T> { inner: T, timeout: Option<u64> }
impl<T> GrpcTimeout<T> { fn new(inner: T, timeout: Option<u64>) -> Self { GrpcTimeout { inner, timeout } } }
struct Limit<T> { inner: T, max: usize }
struct LimitLayer { max: usize }
impl LimitLayer { fn new(max: usize) -> Self { LimitLayer { max } } }
impl<S> Layer<S> for LimitLayer {
    type Service = Limit<S>;
    fn layer(&self, inner: S) -> Limit<S> { Limit { inner, max: self.max } }
}
struct Endpoint { origin: Option<String>, uri: String, user_agent: Option<String>, timeout: Option<u64>, limit: Option<usize>, rate: Option<usize> }
struct Conn(u32);
fn main() {
    let endpoint = Endpoint { origin: None, uri: "http://x".to_string(), user_agent: Some("zz".to_string()), timeout: Some(5), limit: Some(3), rate: None };
    let stack = ServiceBuilder::new()
        .layer_fn(|s| {
            let origin = endpoint.origin.as_ref().unwrap_or(&endpoint.uri).clone();
            AddOrigin::new(s, origin)
        })
        .layer_fn(|s| UserAgent::new(s, endpoint.user_agent.clone()))
        .layer_fn(|s| GrpcTimeout::new(s, endpoint.timeout))
        .option_layer(endpoint.limit.map(LimitLayer::new))
        .option_layer(endpoint.rate.map(LimitLayer::new))
        .into_inner();
    let svc = stack.layer(Conn(7));
    let ua = &svc.inner;
    let gt = &ua.inner;
    match &gt.inner {
        Either::Left(limited) => match &limited.inner {
            Either::Left(_) => println!("rate"),
            Either::Right(conn) => println!("{} {:?} {:?} {} {}", svc.origin, ua.agent, gt.timeout, limited.max, conn.0),
        },
        Either::Right(_) => println!("no limit"),
    }
}
