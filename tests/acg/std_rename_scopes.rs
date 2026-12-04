mod model { pub struct LocalEntry(pub u8); }
mod outer {
    pub mod btree_map { pub use crate::model::LocalEntry as Entry; }
    pub fn build() -> self::btree_map::Entry { self::btree_map::Entry(8) }
    pub mod inner {
        pub fn build() -> super::btree_map::Entry { super::btree_map::Entry(9) }
    }
}
mod local {
    pub mod fmt {
        pub trait Write { fn local(&self) -> u8; }
        pub struct Value;
        impl Write for Value { fn local(&self) -> u8 { 7 } }
    }
    pub fn get() -> u8 { fmt::Write::local(&fmt::Value) }
}
use crate::outer::{btree_map, btree_map::Entry as Local};
use std::collections::{BTreeMap, HashMap, hash_map};
use std::fmt;

fn main() {
    let a = crate::outer::btree_map::Entry(6);
    let b = btree_map::Entry(7);
    let c = outer::build();
    let d = outer::inner::build();
    let e = Local(10);
    println!("{} {} {} {} {}", a.0, b.0, c.0, d.0, e.0);

    let mut s = String::new();
    fmt::Write::write_str(&mut s, "o").unwrap();
    self::fmt::Write::write_str(&mut s, "k").unwrap();
    println!("{} {}", s, local::get());

    let mut h = HashMap::<u8, u8>::new();
    let mut b = BTreeMap::<u8, u8>::new();
    let get_hash = hash_map::Entry::key;
    let get_btree = std::collections::btree_map::Entry :: key;
    println!("{} {}", get_hash(&h.entry(3)), get_btree(&b.entry(4)));
}
