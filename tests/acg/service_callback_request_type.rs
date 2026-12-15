use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

struct Request;

trait Service<R> {
    type Response;
    type Future: Future<Output = Self::Response>;

    fn call(&mut self, request: R) -> Self::Future;
}

struct ServiceFn<F>(F);

fn service_fn<F>(callback: F) -> ServiceFn<F> {
    ServiceFn(callback)
}

impl<F, Fut, R, O> Service<R> for ServiceFn<F>
where
    F: FnMut(R) -> Fut,
    Fut: Future<Output = O>,
{
    type Response = O;
    type Future = Fut;

    fn call(&mut self, request: R) -> Fut {
        (self.0)(request)
    }
}

struct Connector<S>(S);

impl<S, Config: Into<u8>> From<(S, Config)> for Connector<S> {
    fn from((service, _): (S, Config)) -> Self {
        Self(service)
    }
}

impl<S: Service<Request>> Service<Request> for Connector<S> {
    type Response = S::Response;
    type Future = S::Future;

    fn call(&mut self, request: Request) -> Self::Future {
        self.0.call(request)
    }
}

async fn send(payload: u8) -> u8 {
    let service = service_fn(move |_| async move { payload });
    let mut connector = Connector::from((service, 0u8));
    connector.call(Request).await
}

fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(pin!(send(7)).as_mut().poll(&mut cx), Poll::Ready(7)));
}
