// An entry used only through `or_*` and `key()`, with no match on its kinds: the methods of the kinds themselves are
// not taken into the program, and these still work for both maps
use std::collections::{BTreeMap, HashMap};
fn main() {
    let mut h: HashMap<String, u32> = HashMap::new();
    let e = h.entry("a".to_string());
    println!("{}", e.key());
    *e.or_insert(1) += 1;
    *h.entry("a".to_string()).or_insert_with(|| 9) += 1;
    *h.entry("b".to_string()).or_insert_with_key(|k| k.len() as u32) += 1;
    *h.entry("c".to_string()).or_default() += 5;
    h.entry("c".to_string()).and_modify(|v| *v *= 2).or_insert(0);
    let mut v: Vec<_> = h.iter().collect();
    v.sort();
    println!("{:?}", v);
    let mut b: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    b.entry("x").or_default().push(1);
    b.entry("x").or_insert_with(Vec::new).push(2);
    b.entry("y").or_insert(vec![7]).push(3);
    let e = b.entry("z");
    println!("{}", e.key());
    e.or_insert_with_key(|k| k.as_bytes().to_vec()).push(0);
    println!("{:?}", b);
}
