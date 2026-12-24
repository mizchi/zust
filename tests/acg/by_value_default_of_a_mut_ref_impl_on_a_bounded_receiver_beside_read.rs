trait BufMut {
    fn put<T: Buf>(&mut self, src: T)
    where
        Self: Sized;
}
trait Buf {
    fn remaining(&self) -> usize;
    fn advance(&mut self, n: usize);
    fn take(self, limit: usize) -> Take<Self>
    where
        Self: Sized,
    {
        Take { inner: self, limit }
    }
    fn copy_to_vec(&mut self, len: usize) -> Vec<u8> {
        let mut ret = Vec::with_capacity(len);
        ret.put(self.take(len));
        ret
    }
}
struct Take<T> {
    inner: T,
    limit: usize,
}
impl<T: Buf + ?Sized> Buf for &mut T {
    fn remaining(&self) -> usize {
        (**self).remaining()
    }
    fn advance(&mut self, n: usize) {
        (**self).advance(n)
    }
}
impl<T: Buf> Buf for Take<T> {
    fn remaining(&self) -> usize {
        self.inner.remaining().min(self.limit)
    }
    fn advance(&mut self, n: usize) {
        self.inner.advance(n);
        self.limit -= n;
    }
}
impl BufMut for Vec<u8> {
    fn put<T: Buf>(&mut self, mut src: T) {
        let n = src.remaining();
        for i in 0..n {
            self.push(i as u8);
        }
        src.advance(n);
    }
}
struct Bytes(Vec<u8>);
impl Buf for Bytes {
    fn remaining(&self) -> usize {
        self.0.len()
    }
    fn advance(&mut self, n: usize) {
        self.0.drain(..n);
    }
}
fn copy_from<B: Buf + ?Sized>(b: &mut B, len: usize) -> Vec<u8> {
    let mut ret = Vec::with_capacity(len);
    ret.put(b.take(len));
    ret
}
fn main() {
    use std::io::Read;
    let mut b = Bytes(vec![9, 8, 7, 6, 5]);
    println!("{:?}", b.copy_to_vec(3));
    println!("{:?}", b.0);
    println!("{:?}", copy_from(&mut b, 1));
    println!("{:?}", b.0);
    let mut r = std::io::Cursor::new(vec![7u8, 8, 9]).take(2);
    let mut s = vec![];
    r.read_to_end(&mut s).unwrap();
    println!("{:?}", s);
}
