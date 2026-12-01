use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use Left::*;
use Right::*;
use std::ops::ControlFlow::{Break, Continue};

enum Left { Break(u8), Continue }
enum Right { Break, Continue(u16) }

fn numbers<E: Extend<u8>>(mut e: E) -> E {
    e.extend([3u8, 2, 3]);
    e
}

fn pairs<E: Extend<(u8, u16)>>(mut e: E) -> E {
    e.extend([(1u8, 7u16), (2u8, 6u16), (1u8, 5u16)]);
    e
}

fn refs<'a, E: Extend<&'a u8>>(e: &mut E, data: &'a [u8]) {
    e.extend(data.iter());
}

fn pair_refs<'a, E: Extend<(&'a u8, &'a u16)>>(e: &mut E, key: &'a u8, val: &'a u16) {
    e.extend([(key, val)]);
}

fn edit<A: AsMut<[u8]>, B: AsMut<Vec<u8>>>(a: &mut A, b: &mut B) {
    a.as_mut()[0] = 5;
    b.as_mut().push(9);
}

struct MoveOnly(u8);

fn main() {
    let mut set = numbers(HashSet::<u8>::new());
    let mut tree = numbers(BTreeSet::<u8>::new());
    let mut queue = numbers(VecDeque::<u8>::new());
    let mut heap = numbers(BinaryHeap::<u8>::new());
    let data = [4u8, 5];
    refs(&mut set, &data);
    refs(&mut tree, &data);
    refs(&mut queue, &data);
    refs(&mut heap, &data);
    println!("{} {} {:?} {:?}", set.len(), tree.len(), queue.pop_back(), heap.pop());
    let mut map = pairs(HashMap::<u8, u16>::new());
    let mut ordered = pairs(BTreeMap::<u8, u16>::new());
    pair_refs(&mut map, &3, &8);
    pair_refs(&mut ordered, &3, &8);
    println!("{:?} {:?} {:?} {:?}", map.get(&1), ordered.get(&1), map.get(&3), ordered.get(&3));
    let mut a = vec![1u8];
    let mut b = vec![2u8];
    edit(&mut a, &mut b);
    println!("{:?} {:?}", a, b);
    let mut moved = VecDeque::<MoveOnly>::new();
    moved.extend([MoveOnly(4), MoveOnly(7)]);
    println!("{}", moved.pop_back().unwrap().0);
    let cf: ControlFlow<u8, ()> = Break(3);
    match cf { Break(x) => println!("{}", x), Continue(()) => {} }
}
