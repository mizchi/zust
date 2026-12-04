use std::collections::btree_map;
use std::collections::BTreeMap;

struct IntoValues {
    iter: btree_map::IntoValues<String, Vec<u8>>,
}
impl Iterator for IntoValues {
    type Item = Vec<u8>;
    fn next(&mut self) -> Option<Vec<u8>> {
        self.iter.next()
    }
}
struct IntoKeys {
    iter: btree_map::IntoKeys<String, Vec<u8>>,
}

struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn traced_map() -> BTreeMap<D, D> {
    let mut map = BTreeMap::new();
    for k in 1..=3 {
        map.insert(D(k), D(k + 10));
    }
    map
}

fn remaining<I: ExactSizeIterator>(iter: &I) {
    println!("{:?} {}", iter.size_hint(), iter.len());
}

fn main() {
    let mut m = BTreeMap::new();
    m.insert("b".to_string(), vec![2u8, 3]);
    m.insert("a".to_string(), vec![1u8]);
    let m2 = m.clone();
    let mut it = IntoValues { iter: m.into_values() };
    while let Some(v) = it.next() {
        println!("{:?}", v);
    }
    let mut ks = IntoKeys { iter: m2.into_keys() };
    while let Some(k) = ks.iter.next() {
        println!("{}", k);
    }
    let mut d = BTreeMap::new();
    d.insert(2, D(20));
    d.insert(1, D(10));
    for k in d.into_keys() {
        println!("key {}", k);
    }
    let mut e = BTreeMap::new();
    e.insert(D(2), D(21));
    e.insert(D(1), D(11));
    let vs: Vec<D> = e.into_values().collect();
    println!("got {}", vs.len());

    let mut keys = traced_map().into_keys();
    drop(keys.next());
    remaining(&keys);
    drop(keys);

    let mut values = traced_map().into_values();
    drop(values.next());
    remaining(&values);
    drop(values);
}
impl PartialEq for D { fn eq(&self, o: &D) -> bool { self.0 == o.0 } }
impl Eq for D {}
impl PartialOrd for D { fn partial_cmp(&self, o: &D) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) } }
impl Ord for D { fn cmp(&self, o: &D) -> std::cmp::Ordering { self.0.cmp(&o.0) } }
