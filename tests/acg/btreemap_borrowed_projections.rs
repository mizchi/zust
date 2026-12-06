use std::collections::{BTreeMap, btree_map::{Keys, Values}};

trait Origin {
    fn origin(&self) -> u8;
}
impl<'a, K, V> Origin for Keys<'a, K, V> {
    fn origin(&self) -> u8 { 1 }
}
impl<'a, K, V> Origin for Values<'a, K, V> {
    fn origin(&self) -> u8 { 2 }
}
impl<'a, T> Origin for std::slice::Iter<'a, T> {
    fn origin(&self) -> u8 { 3 }
}

fn main() {
    let mut map = BTreeMap::new();
    map.insert(8u8, 18u8);
    map.insert(3u8, 13u8);
    let mut keys = map.keys();
    let mut values = map.values();
    let mut values_copy = values.clone();
    let mut entries_copy = map.iter().clone();
    let array = [0u8];
    println!("{} {} {} {} {:?}", keys.origin(), values.origin(), array.iter().origin(), keys.len(), values.size_hint());
    println!("{:?} {:?} {:?} {:?}", keys.next_back(), values.next(), values_copy.next_back(), entries_copy.next());
}
