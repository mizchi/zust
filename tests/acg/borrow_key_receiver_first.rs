// A borrowed-key lookup through a reference the argument reassigns: Rust takes the receiver first, so the map
// searched is the one the reference held before. And `impl Borrow` with its arguments on the next line
use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap};
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
struct K(u8);
impl Borrow
    <u8> for K {
    fn borrow(&self) -> &u8 { &self.0 }
}
fn main() {
    let mut first = BTreeMap::new();
    let mut second = BTreeMap::new();
    first.insert(K(1), 10);
    second.insert(K(1), 20);
    let mut r = &mut first;
    let got = r.remove({ r = &mut second; &1u8 });
    let _ = r;
    let mut q = &first;
    let g2 = q.get({ q = &second; &1u8 }).copied();
    let _ = q;
    let mut h = HashMap::new();
    h.insert(K(3), 30);
    let plain = &mut h;
    let g3 = plain.remove(&3u8);
    println!("{:?} {:?} {} {} {:?} {}", got, g2, first.len(), second.len(), g3, h.len());
}
