use std::collections::{btree_map, BTreeMap};
use std::collections::HashMap;
pub enum Entry<'a> {
    Vacant(VacantEntry<'a>),
    Occupied(OccupiedEntry<'a>),
}
pub struct VacantEntry<'a> { vacant: VacantEntryImpl<'a> }
pub struct OccupiedEntry<'a> { occupied: OccupiedEntryImpl<'a> }
type VacantEntryImpl<'a> = btree_map::VacantEntry<'a, String, u32>;
type OccupiedEntryImpl<'a> = btree_map::OccupiedEntry<'a, String, u32>;
struct Map { map: BTreeMap<String, u32> }
impl Map {
    fn entry<S: Into<String>>(&mut self, key: S) -> Entry {
        use std::collections::btree_map::Entry as EntryImpl;
        match self.map.entry(key.into()) {
            EntryImpl::Vacant(vacant) => Entry::Vacant(VacantEntry { vacant }),
            EntryImpl::Occupied(occupied) => Entry::Occupied(OccupiedEntry { occupied }),
        }
    }
}
impl<'a> Entry<'a> {
    fn key(&self) -> &String {
        match self {
            Entry::Vacant(e) => e.vacant.key(),
            Entry::Occupied(e) => e.occupied.key(),
        }
    }
    fn or_insert(self, default: u32) -> &'a mut u32 {
        match self {
            Entry::Vacant(entry) => entry.vacant.insert(default),
            Entry::Occupied(entry) => entry.occupied.into_mut(),
        }
    }
}
impl<'a> OccupiedEntry<'a> {
    fn get(&self) -> &u32 { self.occupied.get() }
    fn insert(&mut self, v: u32) -> u32 { self.occupied.insert(v) }
    fn remove_entry(self) -> (String, u32) { self.occupied.remove_entry() }
}
fn main() {
    let mut m = Map { map: BTreeMap::new() };
    *m.entry("x").or_insert(1) += 10;
    *m.entry("x").or_insert(1) += 10;
    println!("{}", m.entry("y").key());
    if let Entry::Occupied(mut o) = m.entry("x") {
        let before = *o.get();
        let old = o.insert(3);
        println!("{} {}", before, old);
        println!("{:?}", o.remove_entry());
    }
    println!("{:?}", m.map);
    // the prelude's own entry types beside the program's
    let mut h: HashMap<u8, u8> = HashMap::new();
    *h.entry(1).or_insert(0) += 2;
    *h.entry(1).or_insert_with(|| 9) += 2;
    *h.entry(7).or_insert_with_key(|k| *k * 2) += 1;
    h.entry(7).and_modify(|v| *v += 100).or_default();
    let k = *h.entry(3).key();
    println!("{:?} {:?} {} {}", h.get(&1), h.get(&7), k, h.len());
    let mut b: BTreeMap<u8, String> = BTreeMap::new();
    b.entry(2).or_default().push('a');
    b.entry(2).and_modify(|s| s.push('b')).or_insert_with(String::new);
    b.entry(1).or_insert_with_key(|k| k.to_string());
    println!("{:?}", b);
}
