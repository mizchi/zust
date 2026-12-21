use std::pin::Pin;
trait Read {
    fn read(self: Pin<&mut Self>) -> u32;
}
struct Reader(u32);
impl Read for Reader {
    fn read(self: Pin<&mut Self>) -> u32 {
        self.get_mut().0
    }
}
impl<P: std::ops::DerefMut> Read for Pin<P>
where
    P::Target: Read,
{
    fn read(self: Pin<&mut Self>) -> u32 {
        self.as_deref_mut().read()
    }
}
fn main() {
    let mut x: Pin<Box<dyn Read>> = Box::pin(Reader(6));
    println!("{}", Pin::new(&mut x).read());
    let mut y = Reader(7);
    let mut z = Pin::new(&mut y);
    println!("{}", Pin::new(&mut z).read());
}
