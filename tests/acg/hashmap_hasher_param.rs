// HashMap / HashSet with a hasher type parameter (#657): with_hasher, hasher(),
// trait impls that differ only by the hasher, and a struct generic over it.
use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};

#[derive(Clone, Default)]
struct Fnv;
struct FnvHasher(u64);
impl Hasher for FnvHasher {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    }
}
impl BuildHasher for Fnv {
    type Hasher = FnvHasher;
    fn build_hasher(&self) -> FnvHasher { FnvHasher(0xcbf29ce484222325) }
}

trait Name { fn name() -> &'static str; }
impl<K, V> Name for HashMap<K, V, RandomState> { fn name() -> &'static str { "random" } }
impl<K, V> Name for HashMap<K, V, Fnv> { fn name() -> &'static str { "fnv" } }

struct Index<S> { by_id: HashMap<u32, String, S> }
impl<S: BuildHasher> Index<S> {
    fn get(&self, id: u32) -> Option<&String> { self.by_id.get(&id) }
}

// (a type holding itself through a map is finite: the map holds its keys and values behind a pointer, with the
// hasher left to its default)
struct Room { name: &'static str, exits: HashMap<u8, Room> }
struct Tree { kids: Option<HashMap<u8, Tree>> }

fn sorted<S: BuildHasher>(m: &HashMap<u32, String, S>) -> Vec<(u32, String)> {
    let mut v: Vec<(u32, String)> = m.iter().map(|(k, v)| (*k, v.clone())).collect();
    v.sort();
    v
}

fn main() {
    let mut m: HashMap<u32, String, Fnv> = HashMap::with_hasher(Fnv);
    m.insert(3, "c".to_string());
    m.insert(1, "a".to_string());
    *m.entry(2).or_insert(String::new()) += "b";
    println!("{:?} {}", sorted(&m), m.len());
    let h: &Fnv = m.hasher();
    println!("{}", h.hash_one(1u8) != 0);
    println!("{} {}", <HashMap<u8, u8> as Name>::name(), <HashMap<u8, u8, Fnv> as Name>::name());

    let c = m.clone();
    println!("{:?}", c.get(&2));
    let idx = Index { by_id: c };
    println!("{:?} {:?}", idx.get(1), idx.get(9));

    let mut big: HashMap<u32, u32, Fnv> = HashMap::with_capacity_and_hasher(16, Fnv::default());
    for i in 0..40 { big.insert(i, i * i); }
    let mut total = 0;
    for (_, v) in big { total += v; }
    println!("{}", total);

    let mut s: HashSet<&str, Fnv> = HashSet::with_hasher(Fnv);
    s.insert("x");
    s.insert("y");
    s.insert("x");
    let mut t: HashSet<&str, Fnv> = HashSet::with_capacity_and_hasher(4, Fnv);
    t.insert("y");
    let mut both: Vec<&&str> = s.intersection(&t).collect();
    both.sort();
    println!("{} {:?} {}", s.len(), both, t.is_subset(&s));

    let mut hall = Room { name: "hall", exits: HashMap::new() };
    hall.exits.insert(1, Room { name: "kitchen", exits: HashMap::new() });
    let t = Tree { kids: Some(HashMap::new()) };
    println!("{} {} {}", hall.name, hall.exits[&1].name, t.kids.map_or(0, |k| k.len()));

    let d: HashMap<u8, u8> = HashMap::new();
    let _: &RandomState = d.hasher();
    println!("{}", d.is_empty());
}
