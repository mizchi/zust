// A map's or set's key that an insert after a lookup by a borrowed key decides (ucd-trie 0.1's `if
// !bychild.contains_key(chunk) { bychild.insert(chunk, start as u8); }` with `chunk: &[u8]`): rustc's `K: Borrow<Q>`
// leaves K to the insert, `&[u8]` there and `String` for a lookup by `&str`.
use std::collections::{BTreeSet, HashMap};

fn main() {
    let chunks = vec![1u8, 2, 1, 2, 3, 4];
    let mut bychild = HashMap::new();
    let mut root = vec![];
    for i in 0..3 {
        let chunk = &chunks[i * 2..(i + 1) * 2];
        if !bychild.contains_key(chunk) {
            let start = bychild.len();
            bychild.insert(chunk, start as u8);
        }
        root.push(bychild[chunk]);
    }
    println!("{:?} {}", root, bychild.len());

    let mut names = HashMap::new();
    if names.get("a").is_none() {
        names.insert(String::from("a"), 1);
    }
    let mut seen = BTreeSet::new();
    let fresh = !seen.contains("x");
    seen.insert("x".to_string());
    println!("{} {:?} {} {}", names.len(), names.get("a"), fresh, seen.contains("x"));
}
