// std's collection iterator types by their module paths (ahash's `type IntoIter = hash_map::Iter<'a, K, V>`)
use std::collections::{btree_map, hash_map, hash_set, vec_deque, BTreeMap, HashMap, HashSet, VecDeque};
struct M<K, V>(HashMap<K, V>);
impl<'a, K, V> IntoIterator for &'a M<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = hash_map::Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter { (&self.0).iter() }
}
impl<K, V> IntoIterator for M<K, V> {
    type Item = (K, V);
    type IntoIter = hash_map::IntoIter<K, V>;
    fn into_iter(self) -> Self::IntoIter { self.0.into_iter() }
}
struct S<T>(HashSet<T>);
impl<'a, T> IntoIterator for &'a S<T> {
    type Item = &'a T;
    type IntoIter = hash_set::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter { (&self.0).iter() }
}
impl<T> IntoIterator for S<T> {
    type Item = T;
    type IntoIter = hash_set::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter { self.0.into_iter() }
}
fn keys<'a>(m: &'a HashMap<i32, i32>) -> hash_map::Keys<'a, i32, i32> { m.keys() }
fn vals<'a>(m: &'a mut HashMap<i32, i32>) -> hash_map::ValuesMut<'a, i32, i32> { m.values_mut() }
fn bt<'a>(m: &'a BTreeMap<i32, char>) -> btree_map::Iter<'a, i32, char> { m.iter() }
fn bt_keys<'a>(m: &'a BTreeMap<i32, char>) -> btree_map::Keys<'a, i32, char> { m.keys() }
fn bt_vals<'a>(m: &'a BTreeMap<i32, char>) -> btree_map::Values<'a, i32, char> { m.values() }
fn dq<'a>(d: &'a VecDeque<u8>) -> vec_deque::Iter<'a, u8> { d.iter() }
fn dq_own(d: VecDeque<u8>) -> vec_deque::IntoIter<u8> { d.into_iter() }
fn main() {
    let mut m = M(HashMap::new());
    m.0.insert(1, 10);
    for v in vals(&mut m.0) { *v += 1; }
    let mut n = 0;
    for (k, v) in &m { n += k + v; }
    n += keys(&m.0).sum::<i32>();
    let s = S([3, 4].into_iter().collect());
    let mut t = 0;
    for x in &s { t += x; }
    for x in s { t += x; }
    let v: Vec<(i32, i32)> = m.into_iter().collect();
    println!("{n} {t} {:?}", v);
    let b: BTreeMap<i32, char> = [(2, 'b'), (1, 'a')].into_iter().collect();
    println!("{:?} {:?} {:?}", bt(&b).collect::<Vec<_>>(), bt_keys(&b).collect::<Vec<_>>(), bt_vals(&b).collect::<String>());
    let d: VecDeque<u8> = [5u8, 6].into_iter().collect();
    let first: Vec<&u8> = dq(&d).collect();
    println!("{:?}", first);
    println!("{:?}", dq_own(d).rev().collect::<Vec<_>>());
}
