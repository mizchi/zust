// What `extend` puts into a collection holds what the items hold, and not the collection that they came from
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug)]
struct P<'a> {
    k: &'a str,
    n: u8,
}
struct W<'a> {
    v: Vec<&'a str>,
    m: HashMap<&'a str, u8>,
}
fn show(m: &HashMap<&str, u8>) {
    println!("{:?}", m);
}

#[allow(warnings)]
fn main() {
    let s = String::from("a");
    let mut m = BTreeMap::new();
    m.extend([("k", 1u8)]);
    {
        let a = [(s.as_str(), 2)];
        m.extend(a);
        let a = vec![("b", 3)];
        m.extend(a.iter().map(|(k, v)| (*k, *v)));
        let a = BTreeMap::from([("c", 4)]);
        m.extend(&a);
        m.extend(a.iter().map(|(&k, &v)| (k, v + 1)));
        let a = vec![P { k: "d", n: 5 }];
        m.extend(a.iter().map(|p| (p.k, p.n)));
    }
    println!("{:?}", m);
    let mut v = Vec::new();
    {
        let a = [s.as_str()];
        v.extend(a);
        v.extend(&a);
        let a = vec![P { k: &s, n: 1 }, P { k: "z", n: 0 }];
        v.extend(a.iter().map(|p| p.k));
        v.extend(a.iter().filter(|p| p.n == 0).map(|p| p.k));
        let a = HashMap::from([(1u8, s.as_str())]);
        v.extend(a.values().copied());
        v.extend(a.into_iter().map(|(_, v)| v));
    }
    println!("{:?}", v);
    let mut set = HashSet::new();
    let mut tree = BTreeSet::<&str>::new();
    let mut deque = VecDeque::new();
    let mut w = W { v: Vec::new(), m: HashMap::new() };
    {
        let a = [s.as_str()];
        set.extend(a);
        tree.extend(&a);
        deque.extend(a.iter().copied());
        w.v.extend(a);
        let a = [(s.as_str(), 1)];
        w.m.extend(&HashMap::from(a));
    }
    println!("{:?} {:?} {:?} {:?} {:?}", set, tree, deque, w.v, w.m);
    // (a map of an array's pairs, whose integers its uses tell)
    let a = [("k", 1)];
    let m = HashMap::from(a);
    show(&m);
    let a = [("k", 2)];
    show(&HashMap::from(a));
    let a = [3, 1];
    let m = BTreeSet::from(a);
    let x: &u8 = m.first().unwrap();
    let mut b = Vec::default();
    b.push(*x);
    let mut e = HashMap::new();
    e.entry(1u8).or_insert_with(Vec::default).push(2u8);
    let none: Option<Vec<u8>> = None;
    println!("{:?} {:?} {:?}", b, e, none.unwrap_or_else(Vec::default));
}
