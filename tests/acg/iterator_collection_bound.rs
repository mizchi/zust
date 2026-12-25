use std::collections::{HashMap, HashSet};

trait Gather: Iterator + Sized {
    fn gather<C: FromIterator<Self::Item>>(self) -> C {
        self.collect()
    }
}
impl<I: Iterator> Gather for I {}

struct Pairs<K, V>(Vec<(K, V)>);
impl<K, V> FromIterator<(K, V)> for Pairs<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

fn main() {
    let keys = [("first", 1u32), ("second", 2u32)];
    let map = keys.into_iter().gather::<HashMap<_, _>>();
    let set = keys.iter().map(|(key, _)| *key).gather::<HashSet<_>>();
    let pairs = keys.into_iter().gather::<Pairs<_, _>>();
    println!("{} {} {:?}", map["first"], set.len(), pairs.0);
}
