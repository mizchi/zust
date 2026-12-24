type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub trait Service<Req> {
    type Response;
    type Error;
    fn call(&mut self, r: Req) -> Result<Self::Response, Self::Error>;
}
struct Limit<S> { inner: S }
impl<S, Request> Service<Request> for Limit<S> where S: Service<Request> {
    type Response = S::Response;
    type Error = S::Error;
    fn call(&mut self, r: Request) -> Result<S::Response, S::Error> { self.inner.call(r) }
}
struct MakeSend;
struct SendRequest(u32);
impl Service<u32> for MakeSend {
    type Response = SendRequest;
    type Error = BoxError;
    fn call(&mut self, r: u32) -> Result<SendRequest, BoxError> { if r == 0 { Err("zero".into()) } else { Ok(SendRequest(r)) } }
}
impl Service<String> for SendRequest {
    type Response = Vec<u8>;
    type Error = BoxError;
    fn call(&mut self, r: String) -> Result<Vec<u8>, BoxError> { let mut v = r.into_bytes(); v.push(self.0 as u8); Ok(v) }
}
struct Reconnect<M, Target> { mk: M, target: Target }
impl<M, Target, S, Request> Service<Request> for Reconnect<M, Target>
where
    M: Service<Target, Response = S>,
    S: Service<Request>,
    BoxError: From<M::Error> + From<S::Error>,
    Target: Clone,
    <M as Service<Target>>::Error: Into<BoxError>,
{
    type Response = S::Response;
    type Error = BoxError;
    fn call(&mut self, r: Request) -> Result<S::Response, BoxError> {
        let mut s = self.mk.call(self.target.clone()).map_err(Into::into)?;
        Ok(s.call(r)?)
    }
}
fn boxed<T, U, E, S>(mut inner: S, t: T) -> Result<U, E> where S: Service<T, Response = U, Error = E> {
    inner.call(t)
}
fn build(target: u32) -> Result<Vec<u8>, BoxError> {
    let conn = Reconnect { mk: MakeSend, target };
    boxed(Limit { inner: conn }, "ab".to_string())
}
fn main() {
    println!("{:?}", build(7).unwrap());
    println!("{}", build(0).unwrap_err());
}
