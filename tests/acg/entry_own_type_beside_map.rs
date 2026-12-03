// The program's own `Entry` / `VacantEntry` / `OccupiedEntry` beside a map whose `entry()` gives the prelude's
use std::collections::{BTreeMap, HashMap};

#[derive(Debug)]
struct Entry {
    n: u32,
}
struct VacantEntry(u8);
struct OccupiedEntry;

impl OccupiedEntry {
    fn get(&self) -> u8 {
        9
    }
}

fn main() {
    let mut m: HashMap<&str, Entry> = HashMap::new();
    m.entry("a").or_insert(Entry { n: 1 }).n += 1;
    let e = m.entry("b").or_insert_with(|| Entry { n: 7 });
    println!("{:?}", e);
    println!("{:?}", m.get("a"));
    let mut b: BTreeMap<u8, Entry> = BTreeMap::new();
    b.entry(1).or_insert(Entry { n: 3 }).n += 1;
    println!("{:?}", b.get(&1));
    let v = VacantEntry(3);
    let o = OccupiedEntry;
    println!("{} {}", v.0, o.get());
}
