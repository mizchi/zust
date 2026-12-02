use std::pin::Pin;
trait AR { fn rd(self: Pin<&mut Self>, n: usize) -> usize; }
impl AR for &[u8] {
    fn rd(mut self: Pin<&mut Self>, n: usize) -> usize {
        let amt = std::cmp::min(self.len(), n);
        let (_a, b) = self.split_at(amt);
        *self = b;
        amt
    }
}
fn go<R: AR + Unpin>(r: &mut R, n: usize) -> usize { Pin::new(r).rd(n) }
fn main() {
    let mut s: &[u8] = b"hello";
    let n = go(&mut s, 2);
    println!("{n} {:?}", s);
    let n = go(&mut s, 9);
    println!("{n} {:?}", s);
}
