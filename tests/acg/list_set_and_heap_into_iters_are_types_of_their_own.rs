// std's linked_list, btree_set and binary_heap IntoIter are types of their own, apart from VecDeque's and Vec's.
use std::collections::{binary_heap, btree_set, linked_list, vec_deque, BTreeSet, BinaryHeap, LinkedList, VecDeque};
use std::fmt::Debug;
trait Name {
    fn name(&self) -> String;
}
impl<A> Name for std::vec::IntoIter<A> {
    fn name(&self) -> String { format!("vec {}", self.len()) }
}
impl<A> Name for vec_deque::IntoIter<A> {
    fn name(&self) -> String { format!("vec_deque {:?}", self.size_hint()) }
}
impl<A: Debug> Name for linked_list::IntoIter<A> {
    fn name(&self) -> String { format!("linked_list {:?}", self) }
}
impl<A> Name for btree_set::IntoIter<A> {
    fn name(&self) -> String { format!("btree_set {}", self.len()) }
}
impl<A: Debug> Name for binary_heap::IntoIter<A> {
    fn name(&self) -> String { format!("binary_heap {:?}", self) }
}
// (and the heap's through an import of the type itself)
mod explicit {
    use std::collections::binary_heap::IntoIter;
    use std::collections::{btree_set, BTreeSet, BinaryHeap};
    trait K {
        fn k(&self) -> u8;
    }
    impl<T> K for IntoIter<T> {
        fn k(&self) -> u8 { 1 }
    }
    impl<T> K for btree_set::IntoIter<T> {
        fn k(&self) -> u8 { 2 }
    }
    impl<T> K for std::vec::IntoIter<T> {
        fn k(&self) -> u8 { 3 }
    }
    pub fn run() {
        let h = BinaryHeap::from(vec![1, 2]);
        let s: BTreeSet<i32> = BTreeSet::new();
        let i: IntoIter<i32> = h.into_iter();
        println!("{} {} {} {}", i.k(), s.into_iter().k(), vec![0].into_iter().k(), i.len());
    }
}
fn lists<A>(l: LinkedList<A>) -> linked_list::IntoIter<A> { l.into_iter() }
fn main() {
    let l: LinkedList<u8> = [1, 2, 3].into_iter().collect();
    let mut it = lists(l);
    println!("{} {:?} {}", it.name(), it.size_hint(), it.len());
    println!("{:?} {:?}", it.next(), it.next_back());
    let c = it.clone();
    println!("{} {:?}", c.name(), it.collect::<Vec<_>>());
    let s: BTreeSet<u8> = [5, 4, 6].into_iter().collect();
    let f: fn(BTreeSet<u8>) -> btree_set::IntoIter<u8> = BTreeSet::into_iter;
    let mut si = f(s);
    println!("{:?} {} {:?} {}", si.next_back(), si.name(), si.size_hint(), si.len());
    let h: BinaryHeap<u8> = [7].into_iter().collect();
    let hi: binary_heap::IntoIter<u8> = h.into_iter();
    println!("{} {}", hi.name(), hi.clone().len());
    let total: u32 = BinaryHeap::from(vec![3u8, 9, 4]).into_iter().rev().map(u32::from).sum();
    println!("{}", total);
    println!("{}", vec![1].into_iter().name());
    println!("{}", VecDeque::from(vec![1, 2]).into_iter().name());
    let ll: LinkedList<u8> = [4, 5].into_iter().collect();
    for x in ll {
        print!("{} ", x);
    }
    for x in BTreeSet::from([2u8, 1]) {
        print!("{} ", x);
    }
    println!();
    explicit::run();
}
