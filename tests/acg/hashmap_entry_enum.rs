use std::collections::btree_map::{self, BTreeMap, Entry};
use std::collections::hash_map::{self, HashMap};
fn bump(m: &mut BTreeMap<String, u32>, k: &str) -> u32 {
    match m.entry(k.to_string()) {
        Entry::Vacant(v) => {
            println!("vacant {}", v.key());
            *v.insert(1)
        }
        Entry::Occupied(mut o) => {
            println!("occupied {} = {}", o.key(), o.get());
            *o.get_mut() += 1;
            *o.into_mut()
        }
    }
}
struct Wrap<'a> { occupied: btree_map::OccupiedEntry<'a, String, u32> }
impl<'a> Wrap<'a> {
    fn remove(self) -> u32 { self.occupied.remove() }
}
fn take(m: &mut BTreeMap<String, u32>, k: &str) -> Option<u32> {
    match m.entry(k.to_string()) {
        btree_map::Entry::Occupied(occupied) => Some(Wrap { occupied }.remove()),
        btree_map::Entry::Vacant(_) => None,
    }
}
fn hbump(m: &mut HashMap<u8, Vec<u8>>, k: u8) -> usize {
    match m.entry(k) {
        hash_map::Entry::Vacant(v) => v.insert(vec![k]).len(),
        hash_map::Entry::Occupied(mut o) => {
            o.get_mut().push(k);
            let n = o.get().len();
            if n == 3 { let (kk, vv) = o.remove_entry(); println!("removed {} {:?}", kk, vv); }
            n
        }
    }
}
fn main() {
    let mut m = BTreeMap::new();
    println!("{} {} {}", bump(&mut m, "a"), bump(&mut m, "a"), bump(&mut m, "b"));
    *m.entry("c".to_string()).or_insert(10) += 5;
    m.entry("a".to_string()).and_modify(|v| *v *= 10).or_default();
    println!("{:?}", m);
    println!("{:?} {:?} {:?}", take(&mut m, "a"), take(&mut m, "zz"), m);
    if let Entry::Occupied(mut o) = m.entry("b".to_string()) {
        let old = o.insert(99);
        println!("old {} new {}", old, o.get());
    }
    let mut h = HashMap::new();
    println!("{} {} {} {}", hbump(&mut h, 1), hbump(&mut h, 1), hbump(&mut h, 1), hbump(&mut h, 2));
    println!("{} {:?}", h.len(), h.get(&2));
    println!("{:?}", m);
}
