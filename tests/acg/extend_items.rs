// `extend` of std's collections, whose items are the collection's or references to `Copy` ones: as a method, by a path
// and by a bound, beside `Extend` impls of the program's. The items tell the collection's type
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct E(u8);
#[derive(Debug, Default)]
struct Bag {
    v: Vec<u8>,
}
impl Extend<u8> for Bag {
    fn extend<I: IntoIterator<Item = u8>>(&mut self, i: I) {
        for x in i {
            self.v.push(x);
        }
    }
}
impl<'a> Extend<&'a u8> for Bag {
    fn extend<I: IntoIterator<Item = &'a u8>>(&mut self, i: I) {
        self.v.extend(i);
        self.v.push(0);
    }
}
#[derive(Debug)]
struct Gen<T> {
    v: Vec<T>,
}
impl<T> Extend<T> for Gen<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, i: I) {
        self.v.extend(i);
    }
}
#[derive(Debug)]
struct Named(BTreeMap<String, u8>);
impl<K: Into<String>> Extend<(K, u8)> for Named {
    fn extend<I: IntoIterator<Item = (K, u8)>>(&mut self, i: I) {
        self.0.extend(i.into_iter().map(|(k, v)| (k.into(), v)));
    }
}

fn add<C: Extend<u8>>(c: &mut C, n: u8) {
    c.extend(Some(n));
    c.extend([n, n]);
    c.extend(vec![n]);
    c.extend(0..n);
    Extend::extend(c, [7]);
    C::extend(c, Some(8));
}
fn add_all<T, C: Extend<T>>(c: &mut C, t: Vec<T>) {
    c.extend(t);
}
fn add_refs<'a, T: 'a, C: Extend<&'a T>>(c: &mut C, t: &'a [T]) {
    c.extend(t);
}
fn added<T, C: Extend<T>, I: IntoIterator<Item = T>>(mut c: C, i: I) -> C {
    c.extend(i);
    c
}
fn cloned<T: Clone>(v: &mut Vec<T>, it: &[T]) {
    v.extend(it.iter().cloned());
    v.extend(it.to_vec());
}
fn copied<T: Copy>(v: &mut Vec<T>, it: &[T]) {
    v.extend(it);
    v.extend(it.iter());
}
fn dynamic(v: &mut Vec<u8>, it: &mut dyn Iterator<Item = u8>, mut b: Box<dyn Iterator<Item = u8>>) {
    v.extend(it);
    v.extend((&mut b).take(1));
    v.extend(&mut b);
    v.extend(b);
}

#[allow(warnings)]
// The receiver's index is evaluated before the argument
fn said<T>(name: &str, x: T) -> T {
    print!("{} ", name);
    x
}
fn in_order() {
    let mut v = vec![vec![], vec![0u8]];
    v[said("a", 0)].extend(said("b", 1..3));
    Vec::extend(&mut v[said("c", 1)], said("d", vec![3]));
    let mut i = 0;
    v[i].extend({
        i += 1;
        vec![i as u8]
    });
    v[{
        i -= 1;
        i
    }]
    .extend(Some(i as u8 + 7));
    println!("{:?}", v);
    let mut rows = [[String::new(), String::new()], [String::new(), String::new()]];
    rows[said("e", 1)][said("f", 0)].extend(said("g", vec!["x", "y"]));
    println!("{:?}", rows);
    // (an index that a later one changes, and what is indexed)
    let mut cube = vec![vec![vec![0u8], vec![]], vec![vec![5], vec![]]];
    let mut i = 0;
    cube[i][{
        i = 1;
        0
    }]
    .extend([1u8]);
    cube[i - 1..][i][{
        i = 0;
        i
    }]
    .extend(&[i as u8 + 6]);
    println!("{:?} {}", cube, i);
    first(said("h", &mut cube))[said("i", 1)].extend(said("j", [2u8]));
    let cell = RefCell::new(cube);
    cell.borrow_mut()[said("k", 1)][said("l", 1)].extend(said("m", 3..5));
    println!("{:?}", cell);
}
fn first(v: &mut Vec<Vec<Vec<u8>>>) -> &mut Vec<Vec<u8>> {
    print!("first ");
    &mut v[0]
}

fn main() {
    // every kind of argument, and the type that it tells
    let mut v = Vec::new();
    v.extend([1u8, 2]);
    v.extend(&[3]);
    v.extend(vec![4]);
    v.extend(&vec![5]);
    v.extend(vec![6].iter());
    v.extend(vec![7].into_boxed_slice());
    v.extend(Some(8));
    v.extend("ab".bytes());
    v.extend(b"c");
    v.extend((9..12).map(|x| x * 2));
    println!("{:?}", v);
    let mut v = Vec::default();
    v.extend([E(1)]);
    let mut w = vec![E(2), E(3)];
    v.extend(w.drain(1..));
    v.extend(w.iter().map(|e| E(e.0 + 10)));
    v.extend(w);
    println!("{:?}", v);
    let words = [String::from("x"), String::from("y")];
    let mut refs = Vec::new();
    refs.extend(&words);
    refs.extend(words.iter().filter(|w| w.as_str() == "y"));
    println!("{:?}", refs);
    let mut v: Vec<String> = vec![];
    v.extend(["a".into(), "b".to_string()]);
    v.extend(["c", "d"].map(|s| s.into()));
    println!("{:?}", v);
    let mut v: Vec<Box<dyn Fn() -> u8>> = vec![];
    v.extend([Box::new(|| 1u8) as Box<dyn Fn() -> u8>]);
    println!("{}", v[0]());

    // the other collections
    let mut m = BTreeMap::new();
    m.extend([("a", 1u8)]);
    m.extend(vec![("b", 2)]);
    m.extend(&BTreeMap::from([("c", 3)]));
    m.extend(["d"].iter().map(|k| (*k, 4)));
    println!("{:?}", m);
    let mut m: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    m.extend([("a".to_string(), vec![1])]);
    m.entry("a".into()).or_default().extend([2]);
    m.entry("b".into()).or_default().extend(&[3]);
    println!("{:?}", m);
    let mut m = HashMap::new();
    m.extend([(1u8, E(1))]);
    println!("{:?}", m);
    let mut s = BTreeSet::new();
    s.extend([3u8, 1]);
    s.extend(&[2]);
    println!("{:?}", s);
    let mut s = HashSet::new();
    s.extend(["a"]);
    println!("{:?}", s);
    let mut d = VecDeque::from(vec![1u8]);
    d.extend(&[2]);
    d.extend(vec![3]);
    println!("{:?}", d);
    let mut l = LinkedList::new();
    l.extend(["a", "b"]);
    println!("{:?}", l);
    let mut h = BinaryHeap::new();
    h.extend([2u8, 9, 4]);
    println!("{:?} {}", h.pop(), h.len());
    let mut t = String::new();
    t.extend(["a", "b"]);
    let v = ["c", "d"];
    t.extend(v);
    t.extend(['e', 'f']);
    t.extend([String::from("g")]);
    t.extend("hi".chars().rev());
    println!("{}", t);
    let mut p = PathBuf::from("a");
    p.extend(["b", "c"]);
    p.extend(vec![String::from("d")]);
    p.extend(Path::new("e/f").components());
    println!("{:?}", p);

    // by a path
    let mut v = Vec::new();
    Extend::extend(&mut v, [1u8, 2]);
    Vec::extend(&mut v, &[3]);
    Vec::<u8>::extend(&mut v, vec![4]);
    <Vec<u8> as Extend<u8>>::extend(&mut v, Some(5));
    <Vec<_> as Extend<&u8>>::extend(&mut v, &vec![6]);
    std::iter::Extend::extend(&mut v, 7..9);
    println!("{:?}", v);
    let mut vs = vec![vec![1u8]];
    Extend::extend(&mut vs[0], [2, 3]);
    let guarded = Mutex::new(vec![1u8]);
    Extend::extend(&mut *guarded.lock().unwrap(), [2, 3]);
    let more = |v: &mut Vec<u8>| Extend::extend(v, [4]);
    more(&mut vs[0]);
    println!("{:?} {:?}", vs, guarded);

    // the program's impls, and bounds
    let mut b = Bag::default();
    b.extend(vec![1u8]);
    b.extend(&[2u8]);
    b.extend(Some(3u8));
    <Bag as Extend<u8>>::extend(&mut b, vec![4]);
    add(&mut b, 2);
    println!("{:?}", b);
    let mut g = Gen { v: Vec::new() };
    g.extend("ab".chars());
    println!("{:?}", g);
    let mut n = Named(BTreeMap::new());
    n.extend([("a", 1)]);
    n.extend(vec![(String::from("b"), 2)]);
    println!("{:?}", n);
    let mut v = vec![];
    add(&mut v, 2);
    let mut s = BTreeSet::new();
    add(&mut s, 2);
    println!("{:?} {:?}", v, s);
    let mut v = vec![];
    add_all(&mut v, vec![E(1)]);
    let mut t = String::new();
    add_all(&mut t, vec!["a"]);
    add_all(&mut t, vec!['b']);
    println!("{:?} {}", v, t);
    let elements = [E(4)];
    let mut r = vec![];
    add_refs(&mut r, &elements);
    let mut c: Vec<u8> = vec![];
    add_refs(&mut c, &[1, 2]);
    println!("{:?} {:?}", r, c);
    println!("{:?} {:?} {}", added(Vec::new(), [1u8]), added(HashMap::new(), [("a", 1u8)]), added(String::new(), ["a", "b"]));
    let mut v = vec![];
    cloned(&mut v, &elements);
    copied(&mut c, &[3]);
    println!("{:?} {:?}", v, c);
    let mut v = vec![];
    dynamic(&mut v, &mut (0..2), Box::new(5..9));
    println!("{:?}", v);
    in_order();
}
