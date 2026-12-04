use std::collections::btree_map::{BTreeMap, Entry};
use std::collections::hash_map::{Entry as HashEntry, HashMap};
fn bump(m: &mut BTreeMap<String, u32>, k: &str) -> u32 {
    match m.entry(k.to_string()) {
        Entry::Vacant(v) => *v.insert(1),
        Entry::Occupied(mut o) => { *o.get_mut() += 1; *o.into_mut() }
    }
}
fn main() {
    let mut m = BTreeMap::new();
    println!("{} {} {}", bump(&mut m, "a"), bump(&mut m, "a"), bump(&mut m, "b"));
    let mut hash = HashMap::new();
    match hash.entry("hash") {
        HashEntry::Vacant(entry) => { entry.insert(7u32); }
        HashEntry::Occupied(_) => {}
    }
    println!("{:?}", hash.get("hash"));
}
