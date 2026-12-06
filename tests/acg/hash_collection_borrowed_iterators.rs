use std::collections::{HashMap, HashSet, hash_map, hash_set};

trait Origin {
    fn origin(&self) -> u8;
}
impl<'a, K, V> Origin for hash_map::Iter<'a, K, V> {
    fn origin(&self) -> u8 { 1 }
}
impl<'a, K, V> Origin for hash_map::Keys<'a, K, V> {
    fn origin(&self) -> u8 { 2 }
}
impl<'a, K, V> Origin for hash_map::Values<'a, K, V> {
    fn origin(&self) -> u8 { 3 }
}
impl<'a, T> Origin for hash_set::Iter<'a, T> {
    fn origin(&self) -> u8 { 4 }
}

#[derive(Eq, PartialEq, Hash)]
struct Key(u8);
struct Value(u8);

fn main() {
    let mut map = HashMap::new();
    map.insert(Key(4), Value(8));
    let mut set = HashSet::new();
    set.insert(Key(9));

    let mut entries = map.iter();
    let mut keys = map.keys();
    let mut values = map.values();
    let mut members = set.iter();
    println!("{} {} {} {}", entries.origin(), keys.origin(), values.origin(), members.origin());

    let entry = entries.clone().next().unwrap();
    println!("{} {} {} {} {}", entry.0.0, entry.1.0, keys.clone().next().unwrap().0,
        values.clone().next().unwrap().0, members.clone().next().unwrap().0);
    println!("{} {} {} {}", entries.next().is_some(), keys.next().is_some(),
        values.next().is_some(), members.next().is_some());

    let unit_map = HashMap::from([(3u8, ())]);
    println!("{}", unit_map.keys().origin());
}
