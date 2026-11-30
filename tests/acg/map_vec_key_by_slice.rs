// #304: a map or set keyed by Vec<u8> looked up by a &[u8] (std's Vec<T>: Borrow<[T]>; regex-automata's
// determinize cache): get, contains_key, contains, remove, of HashMap, HashSet and BTreeMap
use std::collections::{BTreeMap, HashMap, HashSet};
fn main() {
    let mut v: HashMap<Vec<u8>, u8> = HashMap::new();
    v.insert(vec![1, 2], 3);
    let k: &[u8] = &[1, 2];
    println!("{:?} {:?} {}", v.get(k), v.get(&[9u8][..]), v.contains_key(k));
    let mut s: HashSet<Vec<u8>> = HashSet::new();
    s.insert(vec![7]);
    println!("{} {}", s.contains(&[7u8][..]), s.contains(&[8u8][..]));
    let mut b: BTreeMap<Vec<u8>, &str> = BTreeMap::new();
    b.insert(vec![4, 5], "x");
    println!("{:?}", b.get(&[4u8, 5][..]));
    println!("{:?} {}", v.remove(k), v.len());
}
