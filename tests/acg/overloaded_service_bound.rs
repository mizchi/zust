use std::task::Poll;
trait Svc<T> {
    type Response;
    type Error;
    fn poll_ready(&mut self, _: &mut u8) -> Poll<Result<(), Self::Error>>;
}
struct Request<B>(B);
struct Stream<L>(L);
struct H<T>(T);
trait Payload {}
impl Payload for u8 {}
trait Listener {}
impl<T, B: Payload> Svc<Request<B>> for H<T> {
    type Response = u8;
    type Error = ();
    fn poll_ready(&mut self, _: &mut u8) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
}
const _: () = {
    impl<T, L: Listener> Svc<Stream<L>> for H<T> {
        type Response = Self;
        type Error = ();
        fn poll_ready(&mut self, _: &mut u8) -> Poll<Result<(), Self::Error>> {
            Poll::Pending
        }
    }
};
struct Wrap<S>(S);
impl<S, B: Payload> Svc<Request<B>> for Wrap<S>
where
    S: Svc<Request<B>>,
    S::Response: Clone,
{
    type Response = u8;
    type Error = S::Error;
    fn poll_ready(&mut self, cx: &mut u8) -> Poll<Result<(), Self::Error>> {
        self.0.poll_ready(cx)
    }
}
fn main() {
    println!(
        "{:?}",
        <Wrap<H<u8>> as Svc<Request<u8>>>::poll_ready(&mut Wrap(H(0)), &mut 0)
    );
}
