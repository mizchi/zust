// Lookups by a borrowed form of a program's key type (`impl Borrow<[u8]> for Key`, #304): a BTreeMap's `get` /
// `get_mut` / `contains_key` / `remove`, a HashMap's `remove`, and a HashSet's and a BTreeSet's `contains` / `remove`
use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Hash, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Key(Vec<u8>);

impl Borrow<[u8]> for Key {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        println!("drop {:?}", self.0);
    }
}

fn main() {
    let mut b: BTreeMap<Key, u8> = BTreeMap::new();
    b.insert(Key(vec![2]), 2);
    b.insert(Key(vec![1]), 1);
    let s: &[u8] = &[2];
    println!("{:?} {}", b.get(s), b.contains_key(&[3u8][..]));
    if let Some(v) = b.get_mut(&[1u8][..]) {
        *v += 10;
    }
    println!("{:?}", b.remove(&[1u8][..]));
    println!("{:?} {}", b.remove(&[9u8][..]), b.len());

    let mut h: HashMap<Key, u8> = HashMap::new();
    h.insert(Key(vec![5]), 5);
    println!("{:?} {:?} {}", h.remove(&[5u8][..]), h.remove(&[5u8][..]), h.len());

    let mut hs: HashSet<Key> = HashSet::new();
    hs.insert(Key(vec![7]));
    println!("{} {}", hs.contains(&[7u8][..]), hs.contains(&[8u8][..]));
    println!("{} {}", hs.remove(&[7u8][..]), hs.len());

    let mut bs: BTreeSet<Key> = BTreeSet::new();
    bs.insert(Key(vec![4]));
    bs.insert(Key(vec![3]));
    println!("{} {}", bs.contains(&[3u8][..]), bs.remove(&[4u8][..]));
    println!("{} {:?}", bs.remove(&[9u8][..]), bs);
}
