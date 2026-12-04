mod fmt {
    pub trait Write { fn put(&self) -> u8; }
    pub struct W;
    impl Write for W { fn put(&self) -> u8 { 3 } }
}
mod btree_map { pub struct Entry(pub u8); pub struct VacantEntry; }
use std::fmt::Write as _;
fn main() {
    let e = crate::btree_map::Entry(7);
    let f = self::btree_map::Entry(8);
    let _v = btree_map::VacantEntry;
    let mut s = String::new();
    write!(s, "{} {}", e.0, f.0).unwrap();
    println!("{} {}", s, fmt::Write::put(&fmt::W));
    let mut m = std::collections::BTreeMap::new();
    if let std::collections::btree_map::Entry::Vacant(v) = m.entry(1u8) { v.insert(2u8); }
    println!("{:?}", m);
}
