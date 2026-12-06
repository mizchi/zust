use std::pin::Pin;
trait ABR {
    fn consume(self: Pin<&mut Self>, amt: usize);
}
trait ABRExt: ABR {
    fn consume(&mut self, amt: usize) where Self: Unpin { println!("ext"); std::pin::Pin::new(self).consume(amt) }
}
impl<R: ABR + ?Sized> ABRExt for R {}
impl<P> ABR for Pin<P> where P: std::ops::DerefMut + Unpin, P::Target: ABR {
    fn consume(self: Pin<&mut Self>, amt: usize) { println!("pin"); self.get_mut().as_mut().consume(amt) }
}
struct R(usize);
impl ABR for R {
    fn consume(self: Pin<&mut Self>, amt: usize) { println!("r"); self.get_mut().0 -= amt; }
}
fn go<T: ABR>(p: Pin<&mut T>) { p.consume(1); }
fn main() {
    let mut r = R(10);
    let p = Pin::new(&mut r);
    p.consume(3);
    go(Pin::new(&mut r));
    r.consume(2);
    println!("{}", r.0);
}
