use std::marker::PhantomData;

struct Router<State = ()>(PhantomData<State>);
struct Request<Body>(Body);

impl<State> Router<State> {
    fn new() -> Self { Self(PhantomData) }
}

trait Service<R> {
    fn send(self, request: R) -> u8;
}

impl Service<Request<u8>> for Router<()> {
    fn send(self, request: Request<u8>) -> u8 { request.0 }
}

impl Service<Request<bool>> for Router<bool> {
    fn send(self, request: Request<bool>) -> u8 { if request.0 { 9 } else { 0 } }
}

trait ServiceExt<R>: Service<R> {
    fn oneshot(self, request: R) -> u8 where Self: Sized { self.send(request) }
}

impl<S: Service<R>, R> ServiceExt<R> for S {}

fn main() {
    let router = Router::new();
    let a = router.oneshot(Request(7u8));
    let b = Router::new().oneshot(Request(true));
    assert_eq!((a, b), (7, 9));
    println!("{a} {b}");
}
