// std's impls and methods that a program's everyday code calls: `extend` of a set, a deque, a map or a linked list
// with literals of the collection's element type, a VecDeque's rotations and its other methods, a LinkedList's
// extend, a BTreeSet's `range`, a `Vec<String>` compared with a `vec!` of string literals (also by assert_eq!), a
// range from a tuple start or a borrowed one, and an integer's `try_into()` into a type with its own TryFrom, its
// error type a hole
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, LinkedList, VecDeque};
use std::convert::TryFrom;
use std::ops::Bound::{Excluded, Included, Unbounded};

#[derive(Debug)]
struct Even(u32);

impl TryFrom<u32> for Even {
    type Error = String;
    fn try_from(v: u32) -> Result<Self, Self::Error> {
        if v % 2 == 0 { Ok(Even(v)) } else { Err(format!("{} is odd", v)) }
    }
}

fn sorted<T: Ord + Copy>(s: &HashSet<T>) -> Vec<T> {
    let mut v: Vec<T> = s.iter().copied().collect();
    v.sort();
    v
}

fn main() {
    // extend with literals of the element type
    let mut hs: HashSet<u64> = HashSet::new();
    hs.extend([2, 3]);
    hs.extend(vec![3, 4]);
    let mut bs: BTreeSet<u8> = BTreeSet::new();
    bs.extend([9, 1]);
    bs.extend(vec![5]);
    let mut dq: VecDeque<u16> = VecDeque::new();
    dq.extend(vec![1, 2]);
    dq.extend([3]);
    let mut bm: BTreeMap<u8, u16> = BTreeMap::new();
    bm.extend(vec![(1, 2), (3, 4)]);
    let mut hm: HashMap<u8, i64> = HashMap::new();
    hm.extend(vec![(7, -1)]);
    let mut ll: LinkedList<u8> = LinkedList::new();
    ll.extend([1, 2]);
    ll.extend(vec![3]);
    println!("{:?} {:?} {:?} {:?} {:?} {:?}", sorted(&hs), bs, dq, bm, hm, ll);

    // a VecDeque's rotations and the rest
    let mut q: VecDeque<u32> = (0..6).collect();
    q.rotate_left(2);
    print!("{:?} ", q);
    q.rotate_right(3);
    println!("{:?}", q);
    let t = q.split_off(4);
    println!("{:?} {:?}", q, t);
    println!("{:?} {:?} {:?}", q.swap_remove_back(0), q.swap_remove_front(1), q);
    q.resize(5, 9);
    let mut n = 0;
    q.resize_with(7, || { n += 1; n });
    println!("{:?}", q);
    q.retain_mut(|x| { *x += 1; *x % 2 == 0 });
    let none = q.swap_remove_back(9);
    println!("{:?} {:?}", q, none);

    // a LinkedList's other methods
    ll.push_front(0);
    if let Some(f) = ll.front_mut() { *f = 10; }
    if let Some(b) = ll.back_mut() { *b += 1; }
    let tail = ll.split_off(2);
    println!("{:?} {:?} {} {}", ll, tail, ll.contains(&10), tail.contains(&10));

    // a BTreeSet's range
    let s: BTreeSet<u16> = [1, 5, 9, 12].into_iter().collect();
    println!("{:?} {:?} {:?}", s.range(2..).collect::<Vec<_>>(), s.range(5..=9).collect::<Vec<_>>(), s.range(..9).rev().collect::<Vec<_>>());
    println!("{:?} {} {:?} {:?}", s.range(20..).next(), s.range(5..5).count(), s.range((Excluded(5), Unbounded)).collect::<Vec<_>>(), s.range((Included(1), Excluded(12))).max());
    // (an empty set's, its bounds not checked: std's)
    let none: BTreeSet<u8> = BTreeSet::new();
    println!("{} {}", none.range(2..1).count(), none.range((Excluded(3), Excluded(3))).count());

    // a range from a tuple start
    let mut m = BTreeMap::new();
    m.insert((0, "x"), 1);
    m.insert((1, "a"), 2);
    m.insert((0, "a"), 3);
    for (k, v) in m.range((0, "x")..) {
        print!("{:?}={} ", k, v);
    }
    println!();
    // (a borrowed start, and a tuple start of a usize key whose literal is the key's)
    let lo = (1, "a");
    let mut u: BTreeMap<(usize, &str), u8> = BTreeMap::new();
    u.insert((0, "b"), 1);
    u.insert((2, "a"), 2);
    println!("{} {} {:?}", m.range(&lo..).count(), u.range((1, "z")..).count(), u.range(..(2, "a")).next());

    // a Vec<String> against a vec! of string literals
    let vs: Vec<String> = vec!["a".into(), "b".into()];
    println!("{} {} {}", vs == vec!["a", "b"], vs != vec!["b"], vec!["a", "b"] == vs);
    assert_eq!(vs, vec!["a", "b"]);
    assert_ne!(vs, vec!["b"], "differs from {:?}", vs);
    assert!(vs == vec!["a", "b"]);
    let nums: Vec<u8> = vec![1, 2];
    assert_eq!(nums, vec![1, 2]);

    // an integer's try_into into a type with its own TryFrom, the error a hole
    let e: Result<Even, _> = 8u32.try_into();
    let o: Result<Even, _> = 7u32.try_into();
    let i: Result<u8, _> = 300u32.try_into();
    println!("{:?} {:?} {}", e, o, i.is_err());
}
