struct Request<T>(T);
struct Endpoint;

trait Service<T> {
    type Error;
    type Response;

    fn call(&self, request: T) -> Self::Response;
}

impl<T> Service<Request<T>> for Endpoint {
    type Error = u8;
    type Response = Result<Self, Self::Error>;

    fn call(&self, _: Request<T>) -> Self::Response {
        Err(7)
    }
}

impl Service<u16> for Endpoint {
    type Error = u16;
    type Response = Result<Self, Self::Error>;

    fn call(&self, request: u16) -> Self::Response {
        Err(request)
    }
}

struct NotFound;

impl<T> Service<Request<T>> for NotFound {
    type Error = std::convert::Infallible;
    type Response = std::future::Ready<Result<u16, Self::Error>>;

    fn call(&self, _: Request<T>) -> Self::Response {
        std::future::ready(Ok(404))
    }
}

fn main() {
    let first: Result<Endpoint, u8> = <Endpoint as Service<Request<()>>>::call(&Endpoint, Request(()));
    let second: Result<Endpoint, u16> = <Endpoint as Service<u16>>::call(&Endpoint, 1000u16);
    assert_eq!(first.err(), Some(7));
    assert_eq!(second.err(), Some(1000));
    let _: std::future::Ready<Result<u16, std::convert::Infallible>> = NotFound.call(Request(()));
}
