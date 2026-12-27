// `m.extend(&other)` of a map gives `(&K, &V)`: m has K and V by value or by reference, by what else tells its types;
// and `extend(&mut pairs)` of an iterator of literals
use std::collections::*;
fn f(s: &HashMap<u8, usize>) -> HashMap<u8, usize> {
    let mut m = HashMap::new();
    m.extend(s);
    m.extend(s.iter());
    m
}
fn g<'a>(s: &'a HashMap<u8, usize>) -> HashMap<&'a u8, &'a usize> {
    let mut m = HashMap::new();
    m.extend(s);
    m
}
fn h(s: &BTreeMap<u8, usize>) -> BTreeMap<u8, usize> {
    let mut m = BTreeMap::new();
    m.extend(s);
    let mut n = BTreeMap::new();
    n.insert(7u8, 1);
    n.extend(s);
    n.extend(&m);
    n
}
fn i<'a>(s: &'a HashMap<String, usize>) -> usize {
    let mut m = HashMap::new();
    m.extend(s);
    m.len()
}
fn j<'a>(s: &'a BTreeMap<&'a str, u8>) -> HashMap<&'a str, u8> {
    let mut m = HashMap::new();
    m.extend(s.iter().filter(|e| *e.1 > 1));
    m
}
fn main() {
    let mut a = HashMap::new();
    a.insert(1, 2);
    println!("{:?} {:?}", f(&a), g(&a));
    let mut b = BTreeMap::new();
    b.insert(1, 2);
    println!("{:?}", h(&b));
    let mut c = HashMap::new();
    c.insert(String::new(), 2);
    println!("{:?}", i(&c));
    let mut c = BTreeMap::new();
    c.insert("a", 2);
    c.insert("b", 1);
    println!("{:?}", j(&c));
    let mut m: BTreeMap<u8, u16> = BTreeMap::new();
    let mut p = [(1, 2), (3, 4)].into_iter();
    m.extend(p.by_ref().take(1));
    m.extend(&mut p);
    println!("{m:?}");
    let mut s: HashSet<u8> = HashSet::new();
    let mut p = vec![5].into_iter();
    s.extend(&mut p);
    println!("{s:?}");
}
