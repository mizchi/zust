// std's `impl<H> Default for BuildHasherDefault<H>` (and Clone, PartialEq): a `S: Default` bound holds of it, as of
// gimli 0.34's `FnvIndexSet::default()` (`IndexSet<T, BuildHasherDefault<FnvHasher>>`)
use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, Hasher};

#[derive(Default)]
struct Fnv(u64);

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
}

type FnvBuildHasher = BuildHasherDefault<Fnv>;

struct Set<T, S> {
    items: Vec<T>,
    hasher: S,
}

impl<T, S: Default> Default for Set<T, S> {
    fn default() -> Self {
        Set { items: Vec::new(), hasher: S::default() }
    }
}

impl<T, S: Clone> Set<T, S> {
    fn same_hasher(&self) -> S {
        self.hasher.clone()
    }
}

fn make<S: Default + BuildHasher>() -> u64 {
    S::default().hash_one(7u32)
}

fn main() {
    let s: Set<u32, FnvBuildHasher> = Set::default();
    let h = s.same_hasher();
    println!("{} {}", s.items.len(), h == FnvBuildHasher::default());
    println!("{}", make::<FnvBuildHasher>() == FnvBuildHasher::default().hash_one(7u32));
    let mut m: HashMap<u32, &str, FnvBuildHasher> = HashMap::default();
    m.insert(1, "one");
    println!("{:?}", m.get(&1));
}
