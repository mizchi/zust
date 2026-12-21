use std::ops::DerefMut;
use std::pin::Pin;
trait OtherRead {}
impl<P: DerefMut> OtherRead for Pin<P> where P::Target: OtherRead {}
trait AsyncRead {}
impl<P: DerefMut> AsyncRead for Pin<P> where P::Target: AsyncRead {}
trait Ext1: OtherRead {
    fn read(&mut self) -> u8 {
        1
    }
}
impl<R: OtherRead + ?Sized> Ext1 for R {}
trait Ext2: AsyncRead {
    fn read(&mut self) -> u8 {
        2
    }
}
impl<R: AsyncRead + ?Sized> Ext2 for R {}
struct Reader;
impl AsyncRead for Reader {}
fn main() {
    let mut x: Pin<Box<dyn AsyncRead>> = Box::pin(Reader);
    println!("{}", x.as_mut().read());
}
