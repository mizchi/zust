// A parameter of the fn is of the type it declares, no opaque type's value: `buf.put(..)` of `buf: &mut Buf` takes
// Buf's own `put` (the probe's first step, `&mut self` of Self = Buf), not the impl for `&mut T`
trait Put {
    fn put(&mut self, b: u8) -> usize;
}
struct Buf {
    v: Vec<u8>,
}
impl Put for Buf {
    fn put(&mut self, b: u8) -> usize {
        self.v.push(b);
        1
    }
}
impl<T: Put + ?Sized> Put for &mut T {
    fn put(&mut self, b: u8) -> usize {
        (**self).put(b) + 100
    }
}
fn wrap<T: Put>(t: T) -> impl Put {
    t
}
fn fill(buf: &mut Buf) -> usize {
    buf.put(7) + buf.put(9)
}
fn main() {
    let mut b = Buf { v: vec![] };
    println!("{}", fill(&mut b));
    {
        let mut w = wrap(&mut b);
        println!("{}", w.put(8));
    }
    println!("{:?}", b.v);
}
