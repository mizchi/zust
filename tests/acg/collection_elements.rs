// In generic code, an element of std's Vec, VecDeque, HashMap or BTreeMap of a type parameter, and a field of one: its
// clone is the bound's, a T, so of a reference the reference itself (the addresses compared show it); and callbacks
// that read a captured collection only by value at an index, whose collected results outlive the capture
use std::collections::{BTreeMap, HashMap, VecDeque};

fn first<T: Clone>(v: Vec<T>) -> T { v[0].clone() }
fn front<T: Clone>(d: &VecDeque<T>) -> T { d[0].clone() }
fn get<K: std::hash::Hash + Eq, V: Clone>(m: &HashMap<K, V>, k: &K) -> V { m[k].clone() }
fn at<K: Ord, V: Clone>(m: &BTreeMap<K, V>, k: &K) -> V { m[k].clone() }
fn corner<T: Clone>(g: &Vec<Vec<T>>) -> T { g[0][0].clone() }

struct Bag<T> { items: Vec<T> }
impl<T: Clone> Bag<T> {
    fn first(&self) -> T { self.items[0].clone() }
    fn all(&self) -> Vec<T> { (0..self.items.len()).map(|i| self.items[i].clone()).collect() }
}
struct Reg<V> { by_name: BTreeMap<String, V> }
impl<V: Clone> Reg<V> { fn lookup(&self, k: &str) -> V { self.by_name[k].clone() } }

#[derive(Clone)]
struct Tok<'a> { s: &'a str }
fn firsts<'a>(v: Vec<&'a i32>) -> Vec<&'a i32> { (0..v.len()).map(|i| v[i]).collect() }
fn pick<T: Clone>(v: Vec<T>, idx: &[usize]) -> Vec<T> { idx.iter().map(|&i| v[i].clone()).collect() }
fn toks<'a>(v: Vec<Tok<'a>>) -> Vec<Tok<'a>> { (0..v.len()).map(|i| v[i].clone()).collect() }
fn mixed<'a>(v: Vec<&'a str>) -> Vec<(&'a str, usize)> { (0..v.len()).map(|i| (v[i], v.len())).collect() }
fn arr<'a>(v: [&'a str; 3], idx: &[usize]) -> Vec<&'a str> { idx.iter().map(|&i| v[i]).collect() }
fn names<'a>(m: HashMap<u32, &'a str>, ids: &[u32]) -> Vec<&'a str> { ids.iter().map(|k| m[k]).collect() }

fn main() {
    let (x, y) = (3, 4);
    let a: &i32 = first(vec![&x, &y]);
    let d: VecDeque<&i32> = VecDeque::from(vec![&y, &x]);
    let b: &i32 = front(&d);
    let mut h = HashMap::new();
    h.insert(1, &x);
    let c: &i32 = get(&h, &1);
    let mut t = BTreeMap::new();
    t.insert("k", &y);
    let e: &i32 = at(&t, &"k");
    let g: &i32 = corner(&vec![vec![&x]]);
    println!("{} {} {} {} {}", a, b, c, e, g);
    println!("{} {} {} {} {}", std::ptr::eq(a, &x), std::ptr::eq(b, &y), std::ptr::eq(c, &x), std::ptr::eq(e, &y), std::ptr::eq(g, &x));
    let (p, q) = (String::from("p"), String::from("q"));
    let bag = Bag { items: vec![&p, &q] };
    let f: &String = bag.first();
    let all: Vec<&String> = bag.all();
    println!("{} {:?} {} {}", f, all, std::ptr::eq(f, &p), std::ptr::eq(all[1], &q));
    let z = 1.5f64;
    let mut m = BTreeMap::new();
    m.insert("a".to_string(), &z);
    let reg = Reg { by_name: m };
    let v: &f64 = reg.lookup("a");
    println!("{} {}", v, std::ptr::eq(v, &z));
    println!("{:?} {:?}", firsts(vec![&x, &y]), pick(vec![&x, &y], &[1, 0, 1]));
    println!("{:?} {:?}", toks(vec![Tok { s: "t" }]).iter().map(|t| t.s).collect::<Vec<_>>(), mixed(vec!["m", "n"]));
    let mut names_of = HashMap::new();
    names_of.insert(1, "one");
    names_of.insert(2, "two");
    println!("{:?} {:?}", arr(["r", "s", "u"], &[2, 0]), names(names_of, &[2, 1]));
}
