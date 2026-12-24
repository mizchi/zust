// `for (k, v) in &mut self.inner` of a map field: the loop's loan of the field is the iterator's, not a second
// borrow that conflicts with it (multimap's retain)
use std::collections::{BTreeMap, HashMap};

struct Multi {
    inner: HashMap<u8, Vec<u8>>,
}

impl Multi {
    fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&u8, &u8) -> bool,
    {
        for (key, vector) in &mut self.inner {
            vector.retain(|value| f(key, value));
        }
        self.inner.retain(|_, v| !v.is_empty());
    }
}

fn bump(pair: &mut (u8, BTreeMap<u8, u8>)) {
    for (_k, v) in &mut pair.1 {
        *v += pair.0;
    }
}

fn main() {
    let mut m = Multi { inner: HashMap::new() };
    m.inner.insert(1, vec![42, 99]);
    m.inner.insert(2, vec![42]);
    m.retain(|&k, &v| k == 1 && v == 42);
    let mut pair = (3, BTreeMap::new());
    pair.1.insert(1, 10);
    pair.1.insert(2, 20);
    bump(&mut pair);
    println!("{} {:?} {:?}", m.inner.len(), m.inner.get(&1), pair.1);
}
