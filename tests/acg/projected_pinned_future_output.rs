use std::future::Future;
use std::pin::Pin;

trait Service<Request> {
    type Response;
    type Future: Future<Output = Result<Self::Response, ()>>;

    fn call(&mut self, request: Request) -> Self::Future;
}

struct Layer<S>(S);
struct Response<T>(T);

impl<S> Service<u32> for Layer<S>
where
    S: Service<u32>,
    <S as Service<u32>>::Future: Send + 'static,
{
    type Response = Response<S::Response>;
    type Future = Pin<Box<dyn Future<Output = Result<Response<S::Response>, ()>> + Send>>;

    fn call(&mut self, request: u32) -> Self::Future {
        let future = self.0.call(request);
        Box::pin(async move {
            let value = future.await?;
            Ok(Response(value))
        })
    }
}

struct Ready<'a, T>(T, &'a u32);

impl<'a> Service<u32> for Ready<'a, u32> {
    type Response = u32;
    type Future = std::future::Ready<Result<u32, ()>>;

    fn call(&mut self, request: u32) -> Self::Future {
        std::future::ready(Ok(request + self.0 + *self.1))
    }
}

async fn forward<S>(svc: S) -> Result<Response<S::Response>, ()>
where
    S: Service<u32>,
    <S as Service<u32>>::Future: Send + 'static,
{
    let mut layer = Layer(svc);
    let result = layer.call(41).await?;
    Ok(result)
}

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(output) = f.as_mut().poll(&mut cx) {
            return output;
        }
    }
}

fn main() {
    let local = 1;
    let Response(value) = block_on(forward(Ready(0, &local))).unwrap();
    println!("{}", value);
}
