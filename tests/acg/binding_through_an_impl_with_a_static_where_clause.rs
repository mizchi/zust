trait Service<Req> {
    type Response;
    fn call(&mut self, r: Req) -> Self::Response;
}
struct Limit<S> { inner: S }
impl<S, Request> Service<Request> for Limit<S> where S: Service<Request> {
    type Response = S::Response;
    fn call(&mut self, r: Request) -> S::Response { self.inner.call(r) }
}
struct MakeSend<C> { connector: C }
struct SendRequest(u32);
impl<C> Service<u32> for MakeSend<C> where C: Service<u32> + 'static {
    type Response = SendRequest;
    fn call(&mut self, r: u32) -> SendRequest { let _ = self.connector.call(r); SendRequest(r) }
}
impl Service<String> for SendRequest {
    type Response = Vec<u8>;
    fn call(&mut self, r: String) -> Vec<u8> { let mut v = r.into_bytes(); v.push(self.0 as u8); v }
}
struct Reconnect<M, Target> { mk: M, target: Target }
impl<M, Target, S, Request> Service<Request> for Reconnect<M, Target>
where
    M: Service<Target, Response = S>,
    S: Service<Request>,
    Target: Clone,
{
    type Response = S::Response;
    fn call(&mut self, r: Request) -> S::Response {
        let mut s = self.mk.call(self.target.clone());
        s.call(r)
    }
}
fn boxed<T, U, S>(mut inner: S, t: T) -> U where S: Service<T, Response = U> {
    inner.call(t)
}
fn build<C>(connector: C) -> Vec<u8> where C: Service<u32> + 'static {
    let conn = Reconnect { mk: MakeSend { connector }, target: 7u32 };
    boxed(Limit { inner: conn }, "ab".to_string())
}
struct Dial;
impl Service<u32> for Dial {
    type Response = u8;
    fn call(&mut self, r: u32) -> u8 { r as u8 }
}
fn main() {
    println!("{:?}", build(Dial));
}
