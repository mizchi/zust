// A trait's default `take(self)` of `impl<T: Buf + ?Sized> Buf for &mut T`: Self is the `&mut`, not a copy of
// what it points to, beside `impl Buf for &[u8]` a deref further (bytes' `buf.take(len)` in prost)
trait Buf {
    fn remaining(&self) -> usize;
    fn advance(&mut self, n: usize);
    fn byte(&self) -> u8;
    fn take(self, limit: usize) -> Take<Self> where Self: Sized { Take { inner: self, limit } }
    fn eat(mut self) -> usize where Self: Sized { self.advance(1); self.remaining() }
}
struct Take<T> { inner: T, limit: usize }
impl<T: Buf> Take<T> {
    fn drain(&mut self) -> Vec<u8> {
        let mut out = vec![];
        while self.limit > 0 {
            out.push(self.inner.byte());
            self.inner.advance(1);
            self.limit -= 1;
        }
        out
    }
}
impl Buf for &[u8] {
    fn remaining(&self) -> usize { self.len() }
    fn advance(&mut self, n: usize) { *self = &self[n..]; }
    fn byte(&self) -> u8 { self[0] }
}
impl<T: Buf + ?Sized> Buf for &mut T {
    fn remaining(&self) -> usize { (**self).remaining() }
    fn advance(&mut self, n: usize) { (**self).advance(n) }
    fn byte(&self) -> u8 { (**self).byte() }
}
fn one(buf: &mut impl Buf, len: usize) -> Vec<u8> {
    let mut t = buf.take(len);
    t.drain()
}
fn two<B: Buf>(buf: &mut B) -> Vec<u8> {
    buf.take(1).drain()
}
fn three(buf: &mut &[u8]) -> Vec<u8> {
    buf.take(1).drain()
}
fn main() {
    let data = [1u8, 2, 3, 4, 5, 6];
    let mut s: &[u8] = &data;
    let a = one(&mut s, 2);
    println!("{:?} {}", a, s.remaining());
    let b = two(&mut s);
    println!("{:?} {}", b, s.remaining());
    let c = three(&mut s);
    println!("{:?} {}", c, s.remaining());
    let r = &mut s;
    println!("{} {}", r.eat(), s.len());
}
