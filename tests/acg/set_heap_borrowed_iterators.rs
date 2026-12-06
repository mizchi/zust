use std::collections::{BTreeSet, BinaryHeap, binary_heap, btree_set};
use std::slice;

trait Source {
    fn source(&self) -> u8;
}
impl<'a, T> Source for btree_set::Iter<'a, T> {
    fn source(&self) -> u8 { 1 }
}
impl<'a, T> Source for binary_heap::Iter<'a, T> {
    fn source(&self) -> u8 { 2 }
}
impl<'a, T> Source for slice::Iter<'a, T> {
    fn source(&self) -> u8 { 3 }
}

fn main() {
    let mut set = BTreeSet::new();
    set.insert(8u8);
    set.insert(3u8);
    let mut heap = BinaryHeap::new();
    heap.push(6u8);
    heap.push(9u8);
    let mut a = set.iter();
    let mut b = heap.iter();
    let mut c = b.clone();
    let mut d = a.clone();
    println!("{} {} {} {} {:?}", a.source(), b.source(), [0u8].iter().source(), a.len(), b.size_hint());
    println!("{:?} {:?} {:?} {:?}", a.next(), d.next_back(), b.next(), c.next_back());
}
