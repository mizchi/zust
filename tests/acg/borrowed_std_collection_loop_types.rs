// `for` over `&map` of a std collection: the pattern's bindings get the map's key and value types, so
// literals assigned from them are not left to default to i32 (bench/rt/hashmap.rs).
use std::collections::{BTreeMap, HashMap};

fn main() {
    let mut m: HashMap<u64, u64> = HashMap::new();
    m.insert(7, 2);
    let mut best = (0, 0);
    for (&k, &c) in &m {
        if c > best.1 {
            best = (k, c);
        }
    }
    let mut b: BTreeMap<u32, i64> = BTreeMap::new();
    b.insert(1, -5);
    b.insert(2, 9);
    let mut last = (0, 0);
    for (&k, &v) in &b {
        last = (k, v);
    }
    println!("{:?} {:?}", best, last);
}
