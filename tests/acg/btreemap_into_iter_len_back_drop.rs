use std::collections::BTreeMap;
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct K(u32);
impl Drop for K { fn drop(&mut self) { println!("drop k{}", self.0); } }
struct V(u32);
impl Drop for V { fn drop(&mut self) { println!("drop v{}", self.0); } }
fn mk() -> BTreeMap<K, V> { let mut m = BTreeMap::new(); for i in 1..4 { m.insert(K(i), V(i)); } m }
fn main() {
    let mut it = mk().into_keys();
    let k = it.next();
    println!("len {} {:?}", it.len(), it.size_hint());
    drop(k);
    drop(it);
    println!("--");
    let mut it = mk().into_values();
    let v = it.next();
    println!("len {} {:?}", it.len(), it.size_hint());
    drop(v);
    drop(it);
    println!("--");
    let m: BTreeMap<u32, u32> = (1u32..4).map(|i| (i, i * 10)).collect();
    println!("{:?}", m.clone().into_keys().rev().collect::<Vec<_>>());
    let mut it = m.into_values();
    println!("{:?} {:?} {:?} {:?}", it.next(), it.next_back(), it.next(), it.next_back());
}
