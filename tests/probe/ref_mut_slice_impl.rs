use std::io::Read;
trait Wr {
    fn wr(&mut self, k: usize) -> usize;
}
impl Wr for &mut [u8] {
    fn wr(&mut self, k: usize) -> usize {
        let n = self.len();
        self[0] = 7;
        let s = std::mem::replace(self, &mut []);
        *self = &mut s[k..];
        n
    }
}
fn main() {
    let data = [5u8; 8];
    let mut r = &data[..];
    let mut b = [0u8; 3];
    println!("{}", r.read(&mut b).unwrap());
    println!("{}", r.len());
    let mut m = [0u8; 8];
    let mut w = &mut m[..];
    println!("{}", w.wr(2));
    println!("{}", w.len());
    println!("{}", Wr::wr(&mut w, 1));
    println!("{}", w.len());
    println!("{:?}", m);
}
