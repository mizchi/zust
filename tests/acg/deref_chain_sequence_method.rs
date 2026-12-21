// A slice's or str's method through a smart pointer to a struct that derefs to the sequence: `r.split_at(1)` with
// `r: &Arc<W>` and `W: Deref<Target = [u8]>` (aws-lc-rs 1.20.0's hkdf), as rustc's autoderef takes it
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

struct ZeroizeBoxSlice(Box<[u8]>);
impl Deref for ZeroizeBoxSlice {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}

struct Bytes(Vec<u8>);
impl Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}
impl DerefMut for Bytes {
    fn deref_mut(&mut self) -> &mut [u8] { &mut self.0 }
}

#[derive(Clone)]
struct Name(String);
impl Deref for Name {
    type Target = str;
    fn deref(&self) -> &str { &self.0 }
}

fn halves(r: &Arc<ZeroizeBoxSlice>) -> (Vec<u8>, Vec<u8>) {
    let (a, b) = r.split_at(1);
    (a.to_vec(), b.to_vec())
}

fn main() {
    let s = Arc::new(ZeroizeBoxSlice(vec![1u8, 2, 3].into_boxed_slice()));
    println!("{:?} {:?} {}", halves(&s), s.first(), s.iter().count());
    let mut boxed = Box::new(Bytes(vec![3, 1, 2]));
    boxed.sort();
    println!("{:?} {}", boxed.to_vec(), boxed.contains(&2));
    let rc = Rc::new(Bytes(vec![7, 8]));
    let r = &&rc;
    println!("{:?} {}", r.last(), r.len());
    let name = Arc::new(Name("ab".to_string()));
    println!("{} {} {}", name.to_uppercase(), name.starts_with('a'), Arc::strong_count(&name.clone()));
}
