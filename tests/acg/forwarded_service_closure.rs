trait Service<Request> {
    type Response;

    fn call(&mut self, request: Request) -> Self::Response;
}

struct ServiceFn<F>(F);

fn service_fn<F>(f: F) -> ServiceFn<F> {
    ServiceFn(f)
}

impl<Request, F> Service<Request> for ServiceFn<F>
where
    F: FnMut(Request) -> u32,
{
    type Response = u32;

    fn call(&mut self, request: Request) -> Self::Response {
        (self.0)(request)
    }
}

struct Relay<S>(S);

impl<S, Request> Service<Request> for Relay<S>
where
    S: Service<Request>,
{
    type Response = u32;

    fn call(&mut self, request: Request) -> Self::Response {
        let _ = self.0.call(request);
        42
    }
}

fn main() {
    let callback = service_fn(|_| 42u32);
    let mut relay = Relay(callback);
    assert_eq!(relay.call(8u8), 42);
}
