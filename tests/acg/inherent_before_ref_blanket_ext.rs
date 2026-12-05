// An inherent `take(&self)` at a `&mut Cell` receiver, not an extension trait's `take(self, n)` whose blanket impl
// asks `R: Rd`: `&mut Cell` is no Rd by `impl<R: Rd + ?Sized> Rd for &mut R`, Cell being none (tokio's AtomicCell)
trait Rd {
    fn rd(&mut self) -> u8;
}
impl<R: Rd + ?Sized> Rd for &mut R {
    fn rd(&mut self) -> u8 { (**self).rd() }
}
struct Take<R> { inner: R, n: u64 }
trait RdExt: Rd {
    fn take(self, n: u64) -> Take<Self> where Self: Sized { Take { inner: self, n } }
}
impl<R: Rd + ?Sized> RdExt for R {}
struct File(u8);
impl Rd for File { fn rd(&mut self) -> u8 { self.0 } }
struct Cell { v: Option<u32> }
impl Cell {
    fn take(&self) -> Option<u32> { self.v }
}
impl Drop for Cell {
    fn drop(&mut self) {
        let _ = self.take();
        println!("drop {:?}", self.take());
    }
}
fn main() {
    let c = Cell { v: Some(3) };
    println!("{:?}", c.take());
    let mut f = File(4);
    let t = (&mut f).take(2);
    println!("{}", t.n);
}
