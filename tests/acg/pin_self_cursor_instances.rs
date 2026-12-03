use std::pin::Pin;
use std::io::Cursor;
trait AR { fn rd(self: Pin<&mut Self>, n: usize) -> usize; }
impl AR for &[u8] {
    fn rd(mut self: Pin<&mut Self>, n: usize) -> usize {
        let amt = std::cmp::min(self.len(), n);
        let (_a, b) = self.split_at(amt);
        *self = b;
        amt
    }
}
trait AW { fn fl(self: Pin<&mut Self>) -> u8; fn sh(self: Pin<&mut Self>) -> u8; }
impl AW for Cursor<Vec<u8>> { fn fl(self: Pin<&mut Self>) -> u8 { 1 } fn sh(self: Pin<&mut Self>) -> u8 { self.fl() } }
impl AW for Cursor<&mut Vec<u8>> { fn fl(self: Pin<&mut Self>) -> u8 { 2 } fn sh(self: Pin<&mut Self>) -> u8 { self.fl() } }
fn main() {
    let mut s: &[u8] = b"hello";
    let n = Pin::new(&mut s).rd(2);
    println!("{n} {:?}", s);
    let mut c = Cursor::new(vec![1u8]);
    let mut v = vec![2u8];
    let mut d = Cursor::new(&mut v);
    println!("{} {}", Pin::new(&mut c).sh(), Pin::new(&mut d).sh());
}
