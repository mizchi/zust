// a `&mut self` method of an impl for `&mut [u8]` / `&[u16]`: through the reference itself, a borrow of it, and UFCS
trait Wr {
    fn ln(&mut self) -> usize;
}
impl Wr for &mut [u8] {
    fn ln(&mut self) -> usize {
        self.len()
    }
}
impl Wr for &[u16] {
    fn ln(&mut self) -> usize {
        self.len() * 10
    }
}
fn main() {
    let mut m = [0u8; 8];
    let mut w = &mut m[..];
    println!("{}", Wr::ln(&mut w));
    println!("{}", (&mut w).ln());
    println!("{}", w.ln());
    let mut m2 = [0u8; 4];
    let mut w2: &mut [u8] = &mut m2;
    println!("{}", w2.ln());
    let k = [0u16; 5];
    let mut r = &k[..];
    println!("{}", r.ln());
    println!("{}", (&mut r).ln());
}
