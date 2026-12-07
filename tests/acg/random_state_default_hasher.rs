use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;

fn mk<K: std::hash::Hash + Eq, V, S: BuildHasher + Default>() -> HashMap<K, V, S> {
    HashMap::with_hasher(S::default())
}

fn main() {
    let mut m: HashMap<u8, u8, RandomState> = mk();
    m.insert(1, 2);
    println!("{:?}", m.get(&1));
}
