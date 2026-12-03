pub trait Array { type Item; }
impl<T, const N: usize> Array for [T; N] { type Item = T; }
struct SV<A: Array> { v: Vec<A::Item> }
impl<A: Array> SV<A> {
    fn push(&mut self, x: A::Item) { self.v.push(x) }
}
fn main() {
    let mut s: SV<[u32; 4]> = SV { v: vec![] };
    for i in 0..3 {
        s.push(i * 2);
    }
    println!("{:?}", s.v);
}
