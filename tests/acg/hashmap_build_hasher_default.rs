// HashMap / HashSet of std's BuildHasherDefault (rustc's FxHashMap shape, minclif's FMap / FSet), #657
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, BuildHasherDefault, Hasher};

#[derive(Default)]
pub struct FxHasher { hash: u64 }
impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes { self.hash = (self.hash.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95); }
    }
    fn finish(&self) -> u64 { self.hash }
}
pub type FMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;
pub type FSet<K> = HashSet<K, BuildHasherDefault<FxHasher>>;

fn main() {
    let mut m: FMap<String, u32> = FMap::default();
    m.insert("a".to_string(), 1);
    m.insert("b".to_string(), 2);
    *m.entry("a".to_string()).or_insert(0) += 10;
    let mut v: Vec<_> = m.iter().map(|(k, v)| (k.clone(), *v)).collect();
    v.sort();
    println!("{:?}", v);
    let mut s: FSet<u32> = FSet::default();
    s.insert(3);
    s.insert(3);
    println!("{} {}", s.len(), s.contains(&3));
    let b: BuildHasherDefault<FxHasher> = BuildHasherDefault::default();
    println!("{}", b.hash_one(7u32) == BuildHasherDefault::<FxHasher>::default().hash_one(7u32));
    let w: FMap<u8, u8> = HashMap::with_hasher(BuildHasherDefault::default());
    println!("{}", w.is_empty());
    // (collect into a map / set of the hasher: built with `S::default()`)
    let c = (0u8..4).map(|i| (i, i * 2)).collect::<FMap<u8, u8>>();
    let mut cv: Vec<_> = c.iter().map(|(k, v)| (*k, *v)).collect();
    cv.sort();
    let cs: FSet<u8> = (0u8..5).chain(0u8..3).collect();
    println!("{:?} {}", cv, cs.len());
}
