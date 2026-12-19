// Debug and Clone of std's containers through a generic bound: each formats and clones what it holds
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, LinkedList, VecDeque};
use std::fmt::Debug;
use std::num::Wrapping;

#[derive(Debug, Clone, PartialEq)]
struct P {
    x: i32,
    tag: &'static str,
}

fn show<T: Debug>(t: &T) -> String {
    format!("{t:?}")
}

fn dup<T: Clone>(t: &T) -> T {
    t.clone()
}

fn main() {
    let p = P { x: 1, tag: "a" };
    let v = vec![p.clone(), P { x: 2, tag: "b" }];
    println!("{}", show(&v));
    let mut d: VecDeque<P> = VecDeque::new();
    d.push_back(p.clone());
    d.push_front(P { x: 0, tag: "z" });
    println!("{}", show(&d));
    let d2 = dup(&d);
    println!("{} {}", d2.len(), d2 == d);
    let mut l: LinkedList<P> = LinkedList::new();
    l.push_back(p.clone());
    let l2 = dup(&l);
    println!("{} {}", show(&l2), l2.len());
    let mut m: BTreeMap<u8, P> = BTreeMap::new();
    m.insert(2, P { x: 3, tag: "c" });
    m.insert(1, p.clone());
    println!("{}", show(&m));
    let s: BTreeSet<u8> = [3, 1, 2].into_iter().collect();
    println!("{}", show(&s));
    let mut h: HashMap<u8, P> = HashMap::new();
    h.insert(7, p.clone());
    let h2 = dup(&h);
    println!("{} {}", show(&h2), h2 == h);
    let hs: HashSet<u8> = [5].into_iter().collect();
    println!("{}", show(&dup(&hs)));
    let c = Cell::new(9u8);
    println!("{}", show(&c));
    let r = RefCell::new(vec![p.clone()]);
    println!("{}", show(&r));
    println!("{}", show(&Wrapping(4u8)));
    let o: Option<fn(u8) -> u8> = Some(|a| a + 1);
    println!("{}", dup(&o).map(|f| f(1)).unwrap_or(0));
}
