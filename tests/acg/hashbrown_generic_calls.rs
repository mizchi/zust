// Calls of hashbrown 0.17's generic code as a program makes them:
// - a generic fn's closure (`fn equivalent_key<Q, K, V>(k: &Q) -> impl Fn(&(K, V)) -> bool`) passed to
//   `impl FnMut(&T) -> bool`: the bound gives K and V (and `make_hasher::<_, V, S>(..)` its `_`)
// - `q.equivalent(k)` of `q: &Q`, `Q: Equivalent<K>`, by equivalent's blanket `impl<Q: ?Sized, K: ?Sized>
//   Equivalent<K> for Q where K: Borrow<Q>`: Self is Q (`str`, `String`), not the reference, also in a closure that
//   captures q
// - `get(&3)` of a table of u64 keys: the literal is a u64, as `Q: Equivalent<K>` (and `K: Borrow<Q>`) select it
// - `NonNull<[u8]>::len` (what hashbrown's allocator gives)
use std::borrow::Borrow;
use std::hash::{BuildHasher, Hash, Hasher};
use std::ptr::NonNull;

trait Equivalent<K: ?Sized> {
    fn equivalent(&self, key: &K) -> bool;
}

impl<Q: ?Sized, K: ?Sized> Equivalent<K> for Q
where
    Q: Eq,
    K: Borrow<Q>,
{
    fn equivalent(&self, key: &K) -> bool {
        PartialEq::eq(self, key.borrow())
    }
}

struct Fnv(u64);
impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    }
}
struct FnvBuild;
impl BuildHasher for FnvBuild {
    type Hasher = Fnv;
    fn build_hasher(&self) -> Fnv {
        Fnv(0xcbf29ce484222325)
    }
}

fn equivalent_key<Q, K, V>(k: &Q) -> impl Fn(&(K, V)) -> bool + '_
where
    Q: Equivalent<K> + ?Sized,
{
    move |x| k.equivalent(&x.0)
}

fn make_hash<Q: Hash + ?Sized, S: BuildHasher>(hb: &S, val: &Q) -> u64 {
    hb.hash_one(val)
}

fn make_hasher<Q: Hash, V, S: BuildHasher>(hb: &S) -> impl Fn(&(Q, V)) -> u64 + '_ {
    move |val| make_hash::<Q, S>(hb, &val.0)
}

struct Table<T> {
    v: Vec<T>,
}

impl<T> Table<T> {
    fn find(&self, mut eq: impl FnMut(&T) -> bool) -> Option<&T> {
        self.v.iter().find(|x| eq(x))
    }
    fn reserve(&mut self, n: usize, hasher: impl Fn(&T) -> u64) -> u64 {
        self.v.reserve(n);
        self.v.iter().map(|x| hasher(x) % 7).sum()
    }
}

struct Map<K, V, S> {
    t: Table<(K, V)>,
    hb: S,
}

impl<K: Eq + Hash, V, S: BuildHasher> Map<K, V, S> {
    fn get<Q: ?Sized + Equivalent<K>>(&self, k: &Q) -> Option<&V> {
        self.t.find(equivalent_key(k)).map(|e| &e.1)
    }
    fn reserve(&mut self, n: usize) -> u64 {
        self.t.reserve(n, make_hasher::<_, V, S>(&self.hb))
    }
}

fn find<Q: Equivalent<K> + ?Sized, K>(q: &Q, ks: &[K]) -> Option<usize> {
    ks.iter().position(|k| q.equivalent(k))
}

fn main() {
    let mut m = Map { t: Table { v: vec![(1u64, "a"), (3, "b")] }, hb: FnvBuild };
    println!("{:?} {:?}", m.get(&3), m.get(&4));
    println!("{}", m.reserve(4));
    let s = Map { t: Table { v: vec![(String::from("x"), 7)] }, hb: FnvBuild };
    println!("{:?} {:?}", s.get("x"), s.get(&String::from("y")));
    let ks = vec![String::from("a"), String::from("b")];
    println!("{:?} {:?} {:?}", find("b", &ks), find(&String::from("a"), &ks), find(&3u64, &[1u64, 3]));
    let mut buf = [1u8, 2, 3, 4];
    let block: NonNull<[u8]> = NonNull::new(&mut buf[..] as *mut [u8]).unwrap();
    println!("{} {}", block.len(), block.is_empty());
}
