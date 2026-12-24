// The two service bounds have different inputs, even with M = S = Router.
trait Listen {
    type Io;
}
struct Tcp;
impl Listen for Tcp {
    type Io = u8;
}
struct Incoming<'a, L: Listen>(&'a L::Io);

trait Service<T> {
    type Response;
}
trait ServiceExt<T>: Service<T> {
    fn ready(&mut self) -> usize {
        std::mem::size_of::<T>()
    }
}
impl<T, R> ServiceExt<R> for T where T: Service<R> {}
struct Router;
impl<'a, L: Listen> Service<Incoming<'a, L>> for Router {
    type Response = Router;
}
impl Service<u8> for Router {
    type Response = u8;
}

async fn handle<L: Listen, M, S>(m: &mut M, s: &mut S, _: L::Io)
where
    M: for<'a> Service<Incoming<'a, L>, Response = S>,
    S: Service<u8, Response = u8>,
{
    println!("{} {}", m.ready() == std::mem::size_of::<&u8>(), s.ready());
}
struct Server<L: Listen, M, S> {
    m: M,
    io: L::Io,
    s: S,
}
impl<L: Listen, M, S> Server<L, M, S>
where
    M: for<'a> Service<Incoming<'a, L>, Response = S>,
    S: Service<u8, Response = u8>,
{
    async fn run(self) {
        let Self { mut m, io, mut s } = self;
        handle(&mut m, &mut s, io).await;
    }
}
fn main() {
    block_on(
        Server::<Tcp, _, _> {
            m: Router,
            io: 1,
            s: Router,
        }
        .run(),
    )
}
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
            return out;
        }
    }
}
