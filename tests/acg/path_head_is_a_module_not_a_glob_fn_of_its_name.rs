// The head of a path that goes on, `hash_map::IntoIter<A, B>`, is a module or type, never a fn: here std's module
// that `use crate::std_facade::hash_map;` imports, beside the `fn hash_map` that `use crate::collection::*;` brings
// (proptest's arbitrary/_alloc/collections.rs), where other modules' fns of the name make the glob's renamed
mod std_facade {
    pub use ::std::collections::btree_map;
    pub use ::std::collections::hash_map;
    pub use ::std::collections::HashMap;
}

pub mod collection {
    pub fn hash_map(n: u8) -> u8 {
        n
    }
    pub fn btree_map(n: u8) -> u8 {
        n + 1
    }
}

pub trait Tr {
    fn n(self) -> usize;
}

mod colls {
    use crate::collection::*;
    use crate::std_facade::{btree_map, hash_map, HashMap};
    impl<A, B> crate::Tr for hash_map::IntoIter<A, B> {
        fn n(self) -> usize {
            self.count()
        }
    }
    impl<A, B> crate::Tr for btree_map::IntoIter<A, B> {
        fn n(self) -> usize {
            self.count() + 100
        }
    }
    pub fn go() -> (usize, u8) {
        use crate::Tr;
        let mut m: HashMap<u8, u8> = HashMap::new();
        m.insert(1, 2);
        (m.into_iter().n(), hash_map(3) + btree_map(4))
    }
}

mod other {
    pub fn hash_map() -> u8 {
        9
    }
    pub fn btree_map() -> u8 {
        10
    }
}

use crate::Tr as _;

fn main() {
    let b: std::collections::BTreeMap<u8, u8> = [(1, 1), (2, 2)].into_iter().collect();
    println!("{:?} {} {}", colls::go(), b.into_iter().n(), other::hash_map() + other::btree_map());
}
