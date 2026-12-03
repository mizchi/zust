use std::pin::Pin;
trait Adv {
    fn adv(&mut self, n: usize);
}
impl Adv for &[u8] {
    fn adv(&mut self, n: usize) {
        *self = &self[n..];
    }
}
fn step(mut p: Pin<&mut &[u8]>) -> usize {
    p.adv(1);
    p.len()
}
fn main() {
    let data = [1u8, 2, 3];
    let mut s: &[u8] = &data;
    let n = step(Pin::new(&mut s));
    println!("{} {}", n, s.len());
}
