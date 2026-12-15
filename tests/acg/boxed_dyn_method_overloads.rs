trait SharedCall<R> {
    type Output;
    fn call(&self, input: R) -> Self::Output;
}

impl<R, T: SharedCall<R> + ?Sized> SharedCall<R> for Box<T> {
    type Output = T::Output;
    fn call(&self, input: R) -> Self::Output { (**self).call(input) }
}

use std::pin::Pin;

trait Sink {
    fn poll_ready(self: Pin<&mut Self>) -> u32;
}

impl<T: Sink + Unpin + ?Sized> Sink for Box<T> {
    fn poll_ready(self: Pin<&mut Self>) -> u32 {
        Pin::new(&mut **self.get_mut()).poll_ready()
    }
}

trait Service<R> {
    type Response;
    fn poll_ready(&mut self) -> u32;
    fn call(&mut self, request: R) -> Self::Response;
}

impl<R, S: Service<R> + ?Sized> Service<R> for Box<S> {
    type Response = S::Response;
    fn poll_ready(&mut self) -> u32 {
        27
    }
    fn call(&mut self, request: R) -> Self::Response {
        (**self).call(request)
    }
}

trait CloneService<R>: Service<R> {
    fn clone_box(&self) -> Box<dyn CloneService<R, Response = Self::Response> + Send + Sync>;
}

impl<R, T> CloneService<R> for T
where
    T: Service<R> + Send + Sync + Clone + 'static,
{
    fn clone_box(&self) -> Box<dyn CloneService<R, Response = T::Response> + Send + Sync> {
        Box::new(self.clone())
    }
}

struct BoxCloneService<R, O>(Box<dyn CloneService<R, Response = O> + Send + Sync>);
impl<R, O> Service<R> for BoxCloneService<R, O> {
    type Response = O;
    fn poll_ready(&mut self) -> u32 { self.0.poll_ready() }
    fn call(&mut self, request: R) -> O { self.0.call(request) }
}

impl<R, O> Clone for BoxCloneService<R, O> {
    fn clone(&self) -> Self { Self(self.0.clone_box()) }
}

#[derive(Clone)]
struct Echo(u32);
impl Service<u32> for Echo {
    type Response = u32;
    fn poll_ready(&mut self) -> u32 { self.0 }
    fn call(&mut self, request: u32) -> u32 { self.0 + request }
}

fn main() {
    let original = BoxCloneService::<u32, u32>(Box::new(Echo(4)));
    let mut copy = original.clone();
    assert_eq!(copy.poll_ready(), 27);
    assert_eq!(copy.call(5), 9);
}
