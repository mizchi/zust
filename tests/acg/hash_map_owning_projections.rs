use std::collections::{HashMap, hash_map::{IntoKeys as Keys, IntoValues}};

fn keys(map: HashMap<u8, u8>) -> Keys<u8, u8> { map.into_keys() }
fn values(map: HashMap<u8, u8>) -> IntoValues<u8, u8> { map.into_values() }

fn main() {
    let mut map = HashMap::new();
    map.insert(1u8, 9u8);
    let mut it = keys(map);
    println!("{} {:?} {} {:?}", it.len(), it.next(), it.len(), it.next());
    let mut map = HashMap::new();
    map.insert(1u8, 9u8);
    let mut it = values(map);
    println!("{} {:?} {} {:?}", it.len(), it.next(), it.len(), it.next());
}
