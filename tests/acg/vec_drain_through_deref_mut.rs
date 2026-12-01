// A Vec field reached through a type's own DerefMut: its deref_mut runs before the drain's bounds, as rustc
use std::ops::{Deref, DerefMut};
struct Inner {
    data: Vec<u8>,
}
struct W(Inner);
impl Deref for W {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        println!("deref");
        &self.0
    }
}
impl DerefMut for W {
    fn deref_mut(&mut self) -> &mut Inner {
        println!("deref_mut");
        &mut self.0
    }
}
struct S {
    bytes: Vec<u8>,
}
impl S {
    fn len(&self) -> usize {
        self.bytes.len()
    }
    fn cut(&mut self, n: usize) -> Vec<u8> {
        self.bytes.drain(..self.len() - n).collect()
    }
}
fn main() {
    let mut w = W(Inner { data: vec![1, 2, 3] });
    let d: Vec<u8> = w.data.drain(..{
        println!("bound");
        1
    }).collect();
    println!("{:?} {:?}", d, w.0.data);
    let mut s = S { bytes: vec![1, 2, 3, 4] };
    println!("{:?} {:?}", s.cut(1), s.bytes);
}
