// A HashMap keyed by a program's type with `impl Borrow<[u8]> for State`, looked up by `&[u8]` (`get`, `get_mut`,
// `contains_key`) and by `&State` (#304; regex-automata's determinize cache)
use std::borrow::Borrow;
use std::collections::HashMap;
#[derive(Hash, PartialEq, Eq, Clone, Debug)]
struct State(Vec<u8>);
impl Borrow<[u8]> for State {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}
struct Cache {
    map: HashMap<State, u32>,
}
impl Cache {
    fn lookup(&self, b: &[u8]) -> Option<u32> {
        if let Some(&id) = self.map.get(b) {
            return Some(id);
        }
        None
    }
}
fn main() {
    let mut m: HashMap<State, u32> = HashMap::new();
    m.insert(State(vec![1, 2]), 7);
    m.insert(State(vec![3]), 9);
    let k: Vec<u8> = vec![1, 2];
    println!("{:?} {:?}", m.get(k.as_slice()), m.contains_key(&[3u8][..]));
    if let Some(v) = m.get_mut(&[3u8][..]) {
        *v += 1;
    }
    println!("{:?} {:?}", m.get(&State(vec![3])), m.contains_key(&[4u8][..]));
    let c = Cache { map: m };
    println!("{:?} {:?}", c.lookup(&[1, 2]), c.lookup(&[]));
}
