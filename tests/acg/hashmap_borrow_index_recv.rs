// A HashMap looked up through `impl Borrow<[u8]>` on a receiver that reads through an index: the receiver is read
// before the argument, as in Rust (`maps[i].get({ i = 1; key })` reads `maps[0]`) (#679's review)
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
}
