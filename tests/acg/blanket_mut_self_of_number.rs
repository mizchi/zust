// a blanket impl's `&mut self` method of a number: of the place, not of a copy
trait Z0 { fn zero(&mut self); fn peek(&self) -> u8; }
impl<T: Copy + Default + Into<u64>> Z0 for T {
    fn zero(&mut self) { *self = T::default(); }
    fn peek(&self) -> u8 { 1 }
}
struct W { n: u32, a: [u16; 2] }
fn main() {
    let mut x = 7u8;
    (&mut x).zero();
    println!("{x}");
    let mut y = 9u32;
    y.zero();
    println!("{y} {}", y.peek());
    let mut w = W { n: 3, a: [4, 5] };
    w.n.zero();
    w.a[1].zero();
    println!("{} {:?}", w.n, w.a);
    let r = &mut w.a[0];
    r.zero();
    println!("{:?}", w.a);
}
