use std::marker::PhantomData;
trait Service<Req> {
    type Response;
    fn call(&mut self, r: Req) -> Self::Response;
}
pub trait PinnedFieldsOfHelperTrait { type Actual: ?Sized; }
pub struct PinnedFieldsOfHelperStruct<T: ?Sized>(T);
impl<T: ?Sized> PinnedFieldsOfHelperTrait for PinnedFieldsOfHelperStruct<T> { type Actual = T; }
pub type PinnedFieldsOf<T> = <PinnedFieldsOfHelperStruct<T> as PinnedFieldsOfHelperTrait>::Actual;
pub struct Io<T> { inner: T }
#[allow(non_snake_case, dead_code)]
pub struct __Origin<'__pin, T> { __dummy_lifetime: PhantomData<&'__pin ()>, inner: T }
impl<'__pin, T> Unpin for Io<T> where PinnedFieldsOf<__Origin<'__pin, T>>: Unpin {}
pub struct Stream(u32, Option<std::net::TcpStream>);

struct Limit<S> { inner: S }
impl<S, Request> Service<Request> for Limit<S> where S: Service<Request> {
    type Response = S::Response;
    fn call(&mut self, r: Request) -> S::Response { self.inner.call(r) }
}
struct MakeSend<C> { connector: C }
struct SendRequest(u32);
impl<C> Service<u32> for MakeSend<C> where C: Service<u32>, C::Response: Unpin + Send {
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
fn build<C>(connector: C) -> Vec<u8> where C: Service<u32>, C::Response: Unpin + Send {
    let conn = Reconnect { mk: MakeSend { connector }, target: 7u32 };
    boxed(Limit { inner: conn }, "ab".to_string())
}
struct Dial;
impl Service<u32> for Dial {
    type Response = Io<Stream>;
    fn call(&mut self, r: u32) -> Io<Stream> { Io { inner: Stream(r, None) } }
}
fn main() {
    println!("{:?}", build(Dial));
}
