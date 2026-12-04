// The literals of a collected iterator take the element type of the collection written for the result, as with a Vec:
// `FromIterator<T>` of a set or a deque, `FromIterator<(K, V)>` of a map.
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque};

struct Wide(u64);

fn main() {
    let m: BTreeMap<u32, u64> = (1..4).map(|i| (i, i as u64 * 10)).collect();
    println!("{:?}", m);
    let m: BTreeMap<u8, i16> = vec![(200, -300), (1, 2)].into_iter().collect();
    println!("{:?}", m);
    let h: HashMap<u64, u8> = (1..2).map(|i| (i << 40, 7)).collect();
    println!("{:?}", h);
    let s: BTreeSet<u8> = (250..255).map(|i| i + 1).collect();
    println!("{:?}", s);
    let s: HashSet<u64> = (0..1).map(|i| i + (1 << 40)).collect();
    println!("{:?}", s);
    let d: VecDeque<i64> = (1..4).map(|i| i * -4_000_000_000).collect();
    println!("{:?}", d);
    let l: LinkedList<u16> = (1..4).map(|i| i * 20_000).collect();
    println!("{:?}", l);
    let b: BinaryHeap<u8> = (1..4).map(|i| i * 80).collect();
    println!("{:?}", b.into_sorted_vec());
    // (the element decides a field's literal too)
    let w: BTreeSet<u64> = [Wide(1 << 33), Wide(5)].iter().map(|w| w.0 + 1).collect();
    println!("{:?}", w);
    // (a turbofish on the call, and a call's parameter)
    println!("{:?}", (1..3).map(|i| (i, i)).collect::<BTreeMap<u8, u8>>());
    println!("{}", total((1..4).map(|i| i * 1_000_000_000_000).collect()));
}

fn total(s: BTreeSet<u64>) -> u64 {
    s.iter().sum()
}
