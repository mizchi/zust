// `get_mut` on a map behind two indices: each index is hoisted into its own local (#682's review). The rewrite is
// taken for a program-defined key with a `Borrow` impl, so `State` is the case that reaches it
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
    let key: &[u8] = &[1];
    let mut sm: [[HashMap<State, u8>; 2]; 2] = Default::default();
    sm[0][1].insert(State(vec![1]), 10);
    sm[1][1].insert(State(vec![1]), 20);
    if let Some(v) = sm[0usize][1usize].get_mut(key) { *v += 1; }
    println!("{:?} {:?}", sm[0][1].get(key), sm[1][1].get(key));
    let mut so: [[HashMap<State, u8>; 2]; 1] = Default::default();
    so[0][1].insert(State(vec![1]), 5);
    if let Some(v) = so[0usize][1usize].get_mut(key) { *v += 1; }
    println!("{:?}", so[0][1].get(key));
    let (mut si, mut sj) = (0, 1);
    if let Some(v) = sm[si][sj].get_mut({ si = 1; sj = 0; key }) { *v += 1; }
    println!("{:?} {:?} {} {}", sm[0][1].get(key), sm[1][1].get(key), si, sj);
    let mut maps: [[HashMap<u8, u8>; 2]; 2] = Default::default();
    maps[0][1].insert(1, 10);
    maps[1][1].insert(1, 20);
    let mut i = 0;
    let mut j = 1;
    if let Some(v) = maps[i][j].get_mut(&{ i = 1; j = 0; 1 }) { *v += 1; }
    println!("{:?} {:?} {} {}", maps[0][1].get(&1), maps[1][1].get(&1), i, j);
    let mut one: [[HashMap<u8, u8>; 2]; 1] = Default::default();
    one[0][1].insert(2, 5);
    if let Some(v) = one[0][1].get_mut(&2) { *v += 1; }
    println!("{:?}", one[0][1].get(&2));
    // (literal indices and a key looked up through `Borrow<[u8]>`)
    let mut bm: [[HashMap<Vec<u8>, u8>; 2]; 2] = Default::default();
    bm[0][1].insert(b"k".to_vec(), 10);
    bm[1][1].insert(b"k".to_vec(), 20);
    if let Some(v) = bm[0usize][1usize].get_mut(&b"k"[..]) { *v += 1; }
    println!("{:?} {:?}", bm[0][1].get(&b"k"[..]), bm[1][1].get(&b"k"[..]));
    let mut bo: [[HashMap<Vec<u8>, u8>; 2]; 1] = Default::default();
    bo[0][1].insert(b"q".to_vec(), 5);
    if let Some(v) = bo[0usize][1usize].get_mut(&b"q"[..]) { *v += 1; }
    println!("{:?}", bo[0][1].get(&b"q"[..]));
}
