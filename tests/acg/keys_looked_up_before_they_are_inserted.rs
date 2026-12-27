// A lookup in a map or a set takes a `&Q` of `K: Borrow<Q>`: it does not make K the `str` or `[u8]` its argument
// refers to. The insert after it gives K.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

// ucd-trie's compress_postfix_mid
fn compress(chunks: &[u8], size: usize) -> (Vec<u8>, Vec<u8>) {
    let mut root = vec![];
    let mut children = vec![];
    let mut bychild = HashMap::new();
    for i in 0..(chunks.len() / size) {
        let chunk = &chunks[i * size..(i + 1) * size];
        if !bychild.contains_key(chunk) {
            let start = bychild.len();
            bychild.insert(chunk, start as u8);
            children.extend(chunk);
        }
        root.push(bychild[chunk]);
    }
    (root, children)
}

fn count(names: &[&str]) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for name in names {
        match out.get_mut(*name) {
            Some(n) => *n += 1,
            None => {
                out.insert(name.to_string(), 1);
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Id(u32);

fn main() {
    println!("{:?}", compress(&[1, 2, 1, 2, 3, 4], 2));
    println!("{}", count(&["a", "b", "a"])["a"]);

    let bytes = [7u8, 8, 9];
    let part = &bytes[..2];
    let mut boxed = HashMap::new();
    if boxed.get(part).is_none() {
        boxed.insert(Box::<[u8]>::from(part), 'b');
    }
    let mut shared = HashSet::new();
    if !shared.contains(part) {
        shared.insert(Rc::<[u8]>::from(part));
    }
    let mut owned = BTreeMap::new();
    owned.remove(part);
    owned.insert(part.to_vec(), 1.5);
    println!("{boxed:?} {shared:?} {owned:?}");

    // the keys are the references
    let names = [String::from("x"), String::from("y"), String::from("x")];
    let mut seen = HashSet::new();
    let mut sorted = BTreeSet::new();
    for name in &names {
        if !seen.contains(name) {
            seen.insert(name);
        }
        if !sorted.contains(name.as_str()) {
            sorted.insert(name.as_str());
        }
    }
    println!("{} {sorted:?}", seen.len());

    // or what they refer to
    let ids = [Id(1), Id(2), Id(1)];
    let mut firsts = BTreeMap::new();
    for (at, id) in ids.iter().enumerate() {
        if firsts.contains_key(id) {
            continue;
        }
        firsts.insert(*id, at);
    }
    let mut parity = HashMap::new();
    for i in 0..5u8 {
        let key = i % 2;
        if parity.contains_key(&key) {
            *parity.get_mut(&key).unwrap() += 1;
        } else {
            parity.insert(key, 1);
        }
    }
    println!("{firsts:?} {} {}", parity[&0], parity[&1]);
}
