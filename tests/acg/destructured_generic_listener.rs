struct Tcp;
trait Listen {
    async fn accept(&mut self) -> (u8, u8);
}
impl Tcp {
    async fn accept(&self) -> Result<(u8, u8), ()> {
        Ok((1, 2))
    }
}
impl Listen for Tcp {
    async fn accept(&mut self) -> (u8, u8) {
        Self::accept(self).await.unwrap()
    }
}
struct Server<L> {
    listener: L,
}
impl<L: Listen> Server<L> {
    async fn run(self) {
        let Self { mut listener } = self;
        let pending = (listener.accept(),);
        let (x, y) = std::future::IntoFuture::into_future(pending.0).await;
        println!("{x} {y}");
    }
}
fn main() {
    block_on(Server { listener: Tcp }.run());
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
