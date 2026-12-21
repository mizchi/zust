use std::ops::DerefMut;
use std::pin::Pin;
struct Buf(u8);
trait OtherRead {
    fn poll_read(self: Pin<&mut Self>, buf: &mut Buf) -> usize;
}
impl<P: DerefMut> OtherRead for Pin<P>
where
    P::Target: OtherRead,
{
    fn poll_read(self: Pin<&mut Self>, buf: &mut Buf) -> usize {
        self.as_deref_mut().poll_read(buf)
    }
}
trait AsyncRead {
    fn poll_read(self: Pin<&mut Self>, buf: &mut [u8]) -> usize;
}
impl<P: DerefMut> AsyncRead for Pin<P>
where
    P::Target: AsyncRead,
{
    fn poll_read(self: Pin<&mut Self>, buf: &mut [u8]) -> usize {
        self.as_deref_mut().poll_read(buf)
    }
}
impl<T: OtherRead + Unpin + ?Sized> OtherRead for &mut T {
    fn poll_read(mut self: Pin<&mut Self>, buf: &mut Buf) -> usize {
        Pin::new(&mut **self).poll_read(buf)
    }
}
impl<T: AsyncRead + Unpin + ?Sized> AsyncRead for &mut T {
    fn poll_read(mut self: Pin<&mut Self>, buf: &mut [u8]) -> usize {
        Pin::new(&mut **self).poll_read(buf)
    }
}
struct Reader;
impl AsyncRead for Reader {
    fn poll_read(self: Pin<&mut Self>, buf: &mut [u8]) -> usize {
        buf.len()
    }
}
fn main() {
    let mut x: Pin<Box<dyn AsyncRead>> = Box::pin(Reader);
    println!("{}", via(Pin::new(&mut &mut x)));
}
fn via<R: AsyncRead>(x: Pin<&mut R>) -> usize {
    x.poll_read(&mut [0; 2])
}
