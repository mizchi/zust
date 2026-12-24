// A pin of a projected field that is a reference to the type parameter, `Pin::new(me.reader)` of a `&mut &'a mut R`
// (hyper-timeout's ReadFut): poll_read is that of the `impl for &mut T` of R's bound, hyper's Read, not that of
// another trait's `impl for &mut T` declared before it (tokio's AsyncRead)
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

mod tok {
    use super::*;
    pub struct ReadBuf<'a> { pub b: &'a mut Vec<u8> }
    pub trait AsyncRead {
        fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>>;
    }
    impl<T: ?Sized + AsyncRead + Unpin> AsyncRead for &mut T {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut **self).poll_read(cx, buf)
        }
    }
}
mod hyp {
    use super::*;
    pub struct Cursor<'a> { pub buf: &'a mut Vec<u8> }
    pub trait Read {
        fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: Cursor<'_>) -> Poll<Result<(), io::Error>>;
    }
    impl<T: ?Sized + Read + Unpin> Read for &mut T {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: Cursor<'_>) -> Poll<Result<(), io::Error>> {
            Pin::new(&mut **self).poll_read(cx, buf)
        }
    }
}
use hyp::{Cursor, Read};

struct ReadFut<'a, R: ?Sized> { reader: &'a mut R, buf: &'a mut Vec<u8> }
struct Proj<'p, 'a, R: ?Sized> { reader: &'p mut &'a mut R, buf: &'p mut &'a mut Vec<u8> }
impl<'a, R: ?Sized> ReadFut<'a, R> {
    fn project<'p>(self: Pin<&'p mut Self>) -> Proj<'p, 'a, R> {
        let me = unsafe { self.get_unchecked_mut() };
        Proj { reader: &mut me.reader, buf: &mut me.buf }
    }
}
impl<R> Future for ReadFut<'_, R> where R: Read + Unpin + ?Sized {
    type Output = io::Result<usize>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let me = self.project();
        match Pin::new(me.reader).poll_read(cx, Cursor { buf: &mut **me.buf }) {
            Poll::Ready(r) => { r?; Poll::Ready(Ok(me.buf.len())) }
            Poll::Pending => Poll::Pending,
        }
    }
}
struct Src;
impl Read for Src {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: Cursor<'_>) -> Poll<Result<(), io::Error>> {
        buf.buf.extend_from_slice(b"abc");
        Poll::Ready(Ok(()))
    }
}
fn main() {
    let mut s = Src;
    let mut v = Vec::new();
    let mut f = ReadFut { reader: &mut s, buf: &mut v };
    let mut cx = Context::from_waker(Waker::noop());
    if let Poll::Ready(Ok(n)) = Pin::new(&mut f).poll(&mut cx) { println!("{n}"); }
    let mut w = Vec::new();
    let _ = tok::ReadBuf { b: &mut w };
}
