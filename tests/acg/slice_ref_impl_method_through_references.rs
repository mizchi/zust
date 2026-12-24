// A method of `impl Buf for &[u8]` on a receiver of more references to it, `rr.chunk()` of `rr: &mut &mut &[u8]`
// (bytes' `Take<&mut &mut &[u8]>`, whose `self.inner.chunk()` goes through `impl<T: Buf + ?Sized> Buf for &mut T`):
// the probe's autoderef reaches `&[u8]`, and the autoref takes its `&self` method
trait Buf {
    fn chunk(&self) -> &[u8];
    fn advance(&mut self, n: usize);
}
impl Buf for &[u8] {
    fn chunk(&self) -> &[u8] { self }
    fn advance(&mut self, n: usize) { *self = &self[n..]; }
}
impl<T: Buf + ?Sized> Buf for &mut T {
    fn chunk(&self) -> &[u8] { (**self).chunk() }
    fn advance(&mut self, n: usize) { (**self).advance(n) }
}
struct W<T> { inner: T }
impl<T: Buf> W<T> {
    fn first(&self) -> &[u8] { self.inner.chunk() }
}
fn main() {
    let data = [1u8, 2, 3, 4, 5];
    let mut s: &[u8] = &data;
    let mut r = &mut s;
    let mut rr = &mut r;
    {
        let rrr = &mut rr;
        rrr.advance(1);
        println!("{:?}", rrr.chunk());
        let v = vec![&mut **rrr];
        println!("{:?}", v[0].chunk());
    }
    rr.advance(1);
    println!("{:?}", rr.chunk());
    let w = W { inner: rr };
    println!("{:?}", w.first());
    println!("{:?}", s);
}
