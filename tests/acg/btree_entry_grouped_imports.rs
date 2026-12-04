use std::collections::{btree_map::{self, Entry}, hash_map::{Entry as HEntry, HashMap}, BTreeMap};
mod inner {
    use std::collections::hash_map::Entry;
    use std::collections::HashMap;
    pub fn bump(m: &mut HashMap<&'static str, u32>, k: &'static str) -> bool {
        match m.entry(k) {
            Entry::Occupied(mut e) => { *e.get_mut() += 1; false }
            Entry::Vacant(e) => { e.insert(1); true }
        }
    }
}
fn kind(e: &btree_map::Entry<u32, u32>) -> &'static str {
    match e { Entry::Vacant(_) => "vacant", btree_map::Entry::Occupied(_) => "occupied" }
}
fn main() {
    let mut b: BTreeMap<u32, u32> = BTreeMap::new();
    println!("{}", kind(&b.entry(1)));
    b.insert(1, 2);
    println!("{}", kind(&b.entry(1)));
    let mut h: HashMap<&'static str, u32> = HashMap::new();
    match h.entry("x") { HEntry::Vacant(e) => { e.insert(6); } HEntry::Occupied(_) => {} }
    println!("{} {} {:?}", inner::bump(&mut h, "x"), inner::bump(&mut h, "y"), { let mut v: Vec<_> = h.into_iter().collect(); v.sort(); v });
}
