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
struct Make;
impl<'a, L: Listen> Service<Incoming<'a, L>> for Make {
    type Response = u32;
}
async fn handle<L: Listen, M, S>(_: &mut M, _: <L as Listen>::Io) -> usize
where
    M: for<'a> Service<Incoming<'a, L>, Response = S>,
{
    std::mem::size_of::<S>()
}
struct Server<L: Listen, M, S> {
    m: M,
    io: L::Io,
    s: S,
}
impl<L: Listen, M, S> Server<L, M, S>
where
    M: for<'a> Service<Incoming<'a, L>, Response = S>,
{
    async fn run(self) {
        let Self { mut m, io, s: _ } = self;
        println!("{}", handle(&mut m, io).await)
    }
}
fn main() {
    block_on(
        Server::<Tcp, _, _> {
            m: Make,
            io: 1,
            s: 1u32,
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
