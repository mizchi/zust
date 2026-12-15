trait Service<R> {
    type Response;

    fn call(&self, request: R) -> Self::Response;
}

struct Base;
impl Service<u8> for Base {
    type Response = u16;

    fn call(&self, request: u8) -> u16 {
        request as u16 + 10
    }
}

struct Map<S, F>(S, F);
impl<A, B, S: Service<B>, F: Fn(A) -> B> Service<A> for Map<S, F> {
    type Response = S::Response;

    fn call(&self, request: A) -> Self::Response {
        self.0.call((self.1)(request))
    }
}

fn erase<R, O, S: Service<R, Response = O> + 'static>(service: S) -> Box<dyn Service<R, Response = O>> {
    Box::new(service)
}

struct Request(u8);

fn main() {
    let service = erase(Map(Base, |request: Request| request.0));
    assert_eq!(service.call(Request(7)), 17);
}
