use std::pin::Pin;
trait ABR { fn consume(self: Pin<&mut Self>, amt: usize); }
trait Ext { fn consume(&mut self, amt: usize); }
struct R(usize);
impl ABR for R { fn consume(self: Pin<&mut Self>, amt: usize) { println!("r {amt}"); self.get_mut().0 -= amt; } }
impl<'a> Ext for Pin<&'a mut R> { fn consume(&mut self, amt: usize) { println!("ext {amt}"); } }
fn main() {
    let mut r = R(10);
    let mut p = Pin::new(&mut r);
    Ext::consume(&mut p, 2);
    p.as_mut().consume(1);
    println!("{}", r.0);
}
