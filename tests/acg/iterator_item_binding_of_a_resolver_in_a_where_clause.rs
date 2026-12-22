use std::marker::PhantomData;
pub trait Service<Req> {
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
impl<C> Service<u32> for MakeSend<C> where C: Service<u32>, C::Response: Send {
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
fn build<C>(connector: C) -> Vec<u8> where C: Service<u32>, C::Response: Send {
    let conn = Reconnect { mk: MakeSend { connector }, target: 7u32 };
    boxed(Limit { inner: conn }, "ab".to_string())
}
pub struct Addrs { v: Vec<u32>, i: usize }
impl Iterator for Addrs {
    type Item = u32;
    fn next(&mut self) -> Option<u32> { let x = self.v.get(self.i).copied(); self.i += 1; x }
}
pub trait Resolve { type Addrs: Iterator<Item = u32>; fn resolve(&mut self) -> Self::Addrs; }
impl<S> Resolve for S where S: Service<u8>, S::Response: Iterator<Item = u32> {
    type Addrs = S::Response;
    fn resolve(&mut self) -> S::Response { self.call(1) }
}
#[derive(Clone)]
pub struct Gai;
impl Service<u8> for Gai {
    type Response = Addrs;
    fn call(&mut self, r: u8) -> Addrs { Addrs { v: vec![r as u32, 2], i: 0 } }
}
struct Dial<R> { resolver: R }
impl<R> Service<u32> for Dial<R> where R: Resolve + Clone + Send + Sync + 'static {
    type Response = Stream;
    fn call(&mut self, r: u32) -> Stream { let n: u32 = self.resolver.resolve().sum(); Stream(r + n - 3, None) }
}
fn main() {
    println!("{:?}", build(Dial { resolver: Gai }));
}
