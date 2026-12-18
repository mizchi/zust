// Trait impls of std's holder types, used where a generic fn's bound asks for them: HashSet keys that are VecDeque,
// LinkedList, BTreeMap and Range values hash by their elements (two equal ones are one key), VecDeque, LinkedList and
// BTreeMap order element by element (a BTreeMap by each key and then its value), HashMap and HashSet compare as
// sets, and `entry().or_default()` makes an empty Rc
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, LinkedList, VecDeque};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

fn e<T: Eq>(a: &T, b: &T) -> bool { a == b }
fn o<T: Ord>(a: &T, b: &T) -> Ordering { a.cmp(b) }
fn po<T: PartialOrd>(a: &T, b: &T) -> Option<Ordering> { a.partial_cmp(b) }
fn d<T: Default>() -> T { T::default() }
fn h<T: Hash>(x: &T) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    x.hash(&mut s);
    s.finish()
}
fn uniq<T: Hash + Eq + Clone>(v: &[T]) -> usize {
    let mut s = HashSet::new();
    for x in v {
        s.insert(x.clone());
    }
    s.len()
}

#[derive(Hash, PartialEq, Eq, Debug)]
struct K { m: BTreeMap<u8, u8>, r: std::ops::Range<u32> }

fn hashed_keys() {
    let mut s = HashSet::new();
    s.insert(VecDeque::from(vec![1u8]));
    let mut q = VecDeque::new();
    q.push_front(1u8);
    s.insert(q);
    let mut a = LinkedList::new();
    a.push_back(1u8);
    let mut b = LinkedList::new();
    b.push_front(1u8);
    let mut t = HashSet::new();
    t.insert(a);
    t.insert(b);
    let x: BTreeMap<u8, u8> = [(1, 2), (3, 4)].into_iter().collect();
    let y: BTreeMap<u8, u8> = [(3, 4), (1, 2)].into_iter().collect();
    let mut u = HashSet::new();
    u.insert(x.clone());
    u.insert(y.clone());
    println!("keys {} {} {} {}", s.len(), t.len(), u.len(), h(&x) == h(&y));
    let v = vec![VecDeque::from(vec![1u8]), VecDeque::from(vec![1u8])];
    let r = vec![0u8..2, 0..2, 0..3];
    println!("uniq {} {}", uniq(&v), uniq(&r));
    let mut hm: HashMap<VecDeque<u8>, u8> = HashMap::new();
    for i in 0..40u8 {
        let mut q = VecDeque::new();
        q.push_front(i);
        q.push_front(i + 1);
        hm.insert(q, i);
    }
    for i in 0..20u8 {
        hm.remove(&VecDeque::from(vec![i + 1, i]));
    }
    let mut k: Vec<u8> = hm.values().copied().collect();
    k.sort();
    println!("map {} {:?}", hm.len(), &k[..3]);
    let k1 = K { m: x.clone(), r: 0..2 };
    let k2 = K { m: y, r: 0..2 };
    let mut hk = HashSet::new();
    hk.insert(k1);
    println!("derived {}", hk.contains(&k2));
}

fn ordered() {
    let a = VecDeque::from(vec![1u8, 2]);
    let c = VecDeque::from(vec![1u8, 3]);
    println!("vd {:?} {:?} {} {}", o(&a, &c), po(&a, &c), a < c, e(&a, &a.clone()));
    let mut a = LinkedList::new();
    a.push_back(1u8);
    let mut c = LinkedList::new();
    c.push_back(9u8);
    println!("ll {:?} {:?} {} {}", o(&a, &c), po(&a, &c), a < c, e(&a, &a.clone()));
    let a: BTreeMap<u8, u8> = [(1, 9), (2, 0)].into_iter().collect();
    let b: BTreeMap<u8, u8> = [(1, 0), (3, 0)].into_iter().collect();
    println!("bm {:?} {} {:?}", o(&a, &b), a < b, a.partial_cmp(&b));
    let mut bs = BTreeSet::new();
    bs.insert(VecDeque::from(vec![3u8]));
    bs.insert(VecDeque::from(vec![1u8]));
    bs.insert(VecDeque::from(vec![2u8]));
    println!("set {:?}", bs);
    let x: VecDeque<f64> = VecDeque::from(vec![f64::NAN]);
    println!("nan {:?}", x.partial_cmp(&x));
    let a = RefCell::new(1u8);
    let c = RefCell::new(9u8);
    let p = Cell::new(1u8);
    let q = Cell::new(9u8);
    println!("cells {:?} {:?} {:?}", o(&a, &c), o(&p, &q), po(&q, &p));
}

fn compared_as_sets() {
    let mut a: HashMap<u8, u8> = HashMap::new();
    let mut b = HashMap::new();
    for i in 0..20u8 {
        a.insert(i, i);
    }
    for i in (0..20u8).rev() {
        b.insert(i, i);
    }
    a.remove(&3);
    b.remove(&3);
    let mut c = HashMap::new();
    c.insert(1u8, 1u8);
    println!("hm {} {} {}", e(&a, &b), e(&a, &c), a == b);
    let x: HashSet<u8> = (0..20).collect();
    let y: HashSet<u8> = (0..20).rev().collect();
    let z: HashSet<u8> = (0..19).collect();
    println!("hs {} {} {}", e(&x, &y), e(&x, &z), x == y);
}

fn defaults() {
    let mut m: HashMap<u8, Rc<Vec<u8>>> = HashMap::new();
    let v = m.entry(1).or_default();
    println!("rc {}", v.len());
    let r: RefCell<u8> = d();
    let p: *mut u32 = d();
    let s: &str = d();
    println!("default {} {} {:?} {}", r.borrow(), p.is_null(), s, d::<std::cmp::Reverse<u8>>().0);
}

fn main() {
    hashed_keys();
    ordered();
    compared_as_sets();
    defaults();
}
