use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct Frame<T>(T);

trait Body {
    type Data;
    type Error;
    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>>;
}

struct Bytes(u8);
impl Body for Bytes {
    type Data = u8;
    type Error = Box<dyn std::error::Error + Send + Sync>;
    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        Poll::Ready(Some(Ok(Frame(self.0))))
    }
}

struct BoxBody<D, E> {
    inner: Pin<Box<dyn Body<Data = D, Error = E> + Send + Sync + 'static>>,
}
impl<D, E> Body for BoxBody<D, E> {
    type Data = D;
    type Error = E;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        self.inner.as_mut().poll_frame(cx)
    }
}

fn main() {
    let inner: Pin<Box<dyn Body<Data = u8, Error = Box<dyn std::error::Error + Send + Sync>> + Send + Sync>> = Box::pin(Bytes(42));
    let mut body = BoxBody::<u8, Box<dyn std::error::Error + Send + Sync>> { inner };
    let mut context = Context::from_waker(Waker::noop());
    if let Poll::Ready(Some(Ok(Frame(value)))) = Pin::new(&mut body).poll_frame(&mut context) {
        println!("{value}");
    } else {
        panic!("a ready frame was expected");
    }
}
