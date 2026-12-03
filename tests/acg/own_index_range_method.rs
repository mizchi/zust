use std::ops;
struct W { v: Vec<u8> }
impl ops::Index<ops::RangeFrom<usize>> for W {
    type Output = [u8];
    fn index(&self, i: ops::RangeFrom<usize>) -> &[u8] { &self.v[i] }
}
impl ops::IndexMut<ops::RangeFrom<usize>> for W {
    fn index_mut(&mut self, i: ops::RangeFrom<usize>) -> &mut [u8] { &mut self.v[i] }
}
fn main() {
    let mut u = W { v: vec![1, 2, 3] };
    u[1..].reverse();
    println!("{:?} {}", &u[0..], u[1..].len());
    u[1..].sort();
    println!("{:?} {:?}", u[0..].first(), u[1..].iter().max());
    let a = &mut u[1..];
    a.reverse();
    let b = &u[0..];
    println!("{:?} {}", b, b.len());
    (&mut u[2..]).fill(7);
    println!("{:?}", u.v);
}
