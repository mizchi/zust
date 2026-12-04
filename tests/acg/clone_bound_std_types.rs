use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque};
use std::task::Poll;

fn dup<T: Clone>(x: &T) -> T {
    x.clone()
}

fn twice<I: Iterator<Item = u8> + Clone>(it: I) -> (u32, u32) {
    let a: u32 = it.clone().map(|x| x as u32).sum();
    let b: u32 = it.map(|x| x as u32 * 2).sum();
    (a, b)
}

struct NoClone;

fn main() {
    let mut a: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    a.insert("k".to_string(), vec![1, 2]);
    let mut b = dup(&a);
    b.insert("z".to_string(), vec![]);
    println!("{:?} {:?}", a, b);
    let mut s: BTreeSet<String> = BTreeSet::new();
    s.insert("s".to_string());
    println!("{:?}", dup(&s));
    let mut h: HashSet<u8> = HashSet::new();
    h.insert(4);
    println!("{:?}", dup(&h));
    let mut d: VecDeque<u8> = VecDeque::new();
    d.push_back(5);
    println!("{:?}", dup(&d));
    let mut m: HashMap<u8, u8> = HashMap::new();
    m.insert(6, 7);
    println!("{:?}", dup(&m));
    let mut l: LinkedList<u8> = LinkedList::new();
    l.push_back(8);
    println!("{:?}", dup(&l));
    let mut bh: BinaryHeap<u8> = BinaryHeap::new();
    bh.push(9);
    bh.push(3);
    println!("{:?}", dup(&bh).into_sorted_vec());
    println!("{:?} {:?} {:?}", dup(&(1u8..4)), dup(&(1u8..=4)), dup(&(2u8..)).start);
    println!("{:?} {:?}", dup(&Cell::new(3u8)).get(), dup(&Poll::Ready(1u8)).is_ready());
    // a RefCell's clone is borrowed by no one
    let c = RefCell::new(vec![1u8]);
    let r = c.borrow();
    let c2 = dup(&c);
    c2.borrow_mut().push(2);
    println!("{:?} {:?}", r, c2);
    drop(r);
    let c3 = c.clone();
    c3.borrow_mut().push(9);
    println!("{:?} {:?}", c, c3);
    // iterators that hold only their source
    println!("{:?}", twice(1u8..4));
    println!("{:?}", twice((1u8..9).rev().skip(1).take(5).step_by(2)));
    println!("{:?}", twice([1u8, 2, 3].iter().copied()));
    println!("{:?}", twice(vec![1u8, 2, 3].iter().cloned().chain(4..6)));
    println!("{:?}", twice(a.iter().map(|(k, v)| k.len() as u8 + v.len() as u8)));
    println!("{:?}", twice((1u8..9).filter(|x| x % 2 == 0)));
    println!("{:?}", twice((1u8..4).zip(5u8..9).map(|(x, y)| x + y)));
    println!("{:?}", twice((1u8..4).enumerate().map(|(i, x)| i as u8 + x)));
    let mut p = (1u8..5).peekable();
    p.peek();
    println!("{:?}", twice(p));
    let _ = NoClone;
}
