// A HashMap looked up through `impl Borrow<[u8]>` on a receiver that reads through an index: the receiver is read
// before the argument, as in Rust (`maps[i].get({ i = 1; key })` reads `maps[0]`) (#679's review). A reference the
// slot holds is taken before an argument that stores another, and `get_mut`'s argument may read the map (#682's review)
use std::borrow::Borrow;
use std::collections::HashMap;
#[derive(Hash, PartialEq, Eq, Debug)]
struct State(Vec<u8>);
impl Borrow<[u8]> for State {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}
fn main() {
    let mut a: HashMap<State, u32> = HashMap::new();
    a.insert(State(vec![1]), 10);
    let mut b: HashMap<State, u32> = HashMap::new();
    b.insert(State(vec![1]), 20);
    let mut maps = vec![a, b];
    let key: &[u8] = &[1];
    let mut i = 0;
    let r = maps[i].get({ i = 1; key }).copied();
    println!("{:?} {}", r, i);
    if let Some(v) = maps[i].get_mut(key) {
        *v += 1;
    }
    println!("{:?} {:?} {}", maps[0].get(key), maps[1].get(key), maps[1].contains_key(&[2u8][..]));
    let (first, second) = maps.split_at(1);
    let mut refs = [&first[0], &second[0]];
    let r = refs[0].get({ refs[0] = &second[0]; key }).copied();
    println!("{:?} {:?}", r, refs[0].get(key));
    let mut arr = [maps.remove(0), maps.remove(0)];
    let mut j = 0;
    if let Some(v) = arr[j].get_mut({ let n = arr[j].len(); j = n; key }) {
        *v += 100;
    }
    println!("{} {:?} {:?}", j, arr[0].get(key), arr[1].get(key));
}
