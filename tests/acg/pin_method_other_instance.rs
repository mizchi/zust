use std::pin::Pin;
trait ABR { fn consume(self: Pin<&mut Self>, amt: usize); }
trait Ext { fn consume(&mut self, amt: usize); }
struct S<T>(T);
impl ABR for S<u8> { fn consume(self: Pin<&mut Self>, amt: usize) { println!("abr {amt}"); } }
impl<'a, T> Ext for Pin<&'a mut S<T>> { fn consume(&mut self, amt: usize) { println!("ext {amt}"); } }
fn main() {
    let mut a = S(1u8);
    let mut b = S(2u16);
    let mut pa = Pin::new(&mut a);
    let mut pb = Pin::new(&mut b);
    pa.as_mut().consume(1);
    pb.consume(2);
}
