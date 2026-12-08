use std::collections::HashSet;
use std::hash::{BuildHasherDefault, DefaultHasher, Hash, Hasher};

struct Member(u8, String);

impl PartialEq for Member {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for Member {}

impl Hash for Member {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

fn main() {
    let mut set = HashSet::with_hasher(BuildHasherDefault::<DefaultHasher>::default());
    assert!(set.replace(Member(7, String::from("old"))).is_none());
    let old = set.replace(Member(7, String::from("new"))).unwrap();
    assert_eq!(set.len(), 1);
    assert!(set.contains(&Member(7, String::from("query"))));
    assert!(set.replace(Member(8, String::from("other"))).is_none());
    let stored = set.get(&Member(7, String::new())).unwrap();
    println!("{} {} {}", old.1, stored.1, set.len());
}
