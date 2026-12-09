// The length of VecDeque's iter / iter_mut (ExactSizeIterator) after next and next_back, and `for x in &mut(d)` of a
// VecDeque, HashMap and BTreeMap (their iter_mut, which no word of the source names)
use std::collections::{BTreeMap, HashMap, VecDeque};
fn main() {
    let mut d: VecDeque<u8> = VecDeque::new();
    d.push_back(1); d.push_back(2); d.push_front(0); d.push_back(3);
    let mut it = d.iter_mut();
    println!("{} {:?}", it.len(), it.size_hint());
    it.next();
    it.next_back();
    println!("{} {:?}", it.len(), it.size_hint());
    it.next_back();
    it.next();
    println!("{} {:?} {}", it.len(), it.size_hint(), it.next().is_none());
    let mut j = d.iter();
    j.next_back();
    println!("{} {:?}", j.len(), j.size_hint());
    for x in &mut(d) { *x += 10; }
    println!("{:?}", d);
    let mut m: HashMap<u8, u8> = HashMap::new();
    m.insert(1, 2);
    for (_, x) in &mut(m) { *x *= 3; }
    let mut b: BTreeMap<u8, u8> = BTreeMap::new();
    b.insert(1, 2); b.insert(0, 5);
    for (_, x) in &mut(b) { *x += 1; }
    println!("{:?} {:?}", m, b);
}
