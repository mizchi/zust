use std::io;
use std::pin::Pin;
trait ABR { fn consume(self: Pin<&mut Self>, amt: usize); }
impl<T: AsRef<[u8]> + Unpin> ABR for io::Cursor<T> {
    fn consume(self: Pin<&mut Self>, amt: usize) { self.get_mut().set_position(amt as u64); }
}
fn k<T: AsRef<[u8]> + Unpin>(c: &mut io::Cursor<T>) { io::BufRead::consume(c, 1) }
fn k2(c: &mut io::Cursor<Vec<u8>>) { io::BufRead::consume(c, 1) }
fn main() {
    let mut c = io::Cursor::new(vec![1u8, 2, 3]);
    k(&mut c); k2(&mut c);
    Pin::new(&mut c).consume(0);
    println!("{}", c.position());
}
