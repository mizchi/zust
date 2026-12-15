use std::{fmt, marker::PhantomData};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug)]
struct Failed(u8);

impl fmt::Display for Failed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "request {}", self.0)
    }
}

impl std::error::Error for Failed {}

trait Service<R> {
    type Error;
    fn error(&self, request: R) -> Self::Error;
}

struct Convert<S, E>(S, PhantomData<E>);

impl<R, S: Service<R>, E: From<S::Error>> Service<R> for Convert<S, E> {
    type Error = E;

    fn error(&self, request: R) -> E {
        E::from(self.0.error(request))
    }
}

trait ServiceExt<R>: Service<R> {
    fn convert<E>(self) -> Convert<Self, E>
    where
        Self: Sized,
        E: From<Self::Error>,
    {
        Convert(self, PhantomData)
    }
}

impl<R, S: Service<R>> ServiceExt<R> for S {}

struct MapRequest<S, F>(S, F);

impl<A, B, S, F> Service<A> for MapRequest<S, F>
where
    S: Service<B>,
    F: Fn(A) -> B,
{
    type Error = S::Error;

    fn error(&self, request: A) -> Self::Error {
        self.0.error((self.1)(request))
    }
}

fn erase<R, S: Service<R, Error = BoxError> + 'static>(service: S) -> Box<dyn Service<R, Error = BoxError>> {
    let converted = service.convert::<BoxError>();
    Box::new(converted)
}

struct Base;
impl Service<u8> for Base {
    type Error = BoxError;
    fn error(&self, request: u8) -> BoxError { Box::new(Failed(request)) }
}

struct Request(u8);

fn main() {
    let source = MapRequest(Base, |request: Request| request.0);
    let converted: Box<dyn Service<Request, Error = BoxError>> = erase(source);
    assert_eq!(converted.error(Request(7)).to_string(), "request 7");
}
