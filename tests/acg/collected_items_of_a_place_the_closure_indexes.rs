// Items a `map` closure takes out of a place its argument only gives an index or a key of (`|dir| &watches[dir].desc`):
// the collection holds what the place borrows, not the temporary iterated.

use std::collections::{BTreeMap, HashMap, HashSet};
#[derive(Debug, PartialEq, Eq, Hash)]
struct Desc(u32);
#[derive(Debug)]
struct Watch {
    desc: Desc,
    names: Vec<String>,
}
fn walked() -> Vec<String> {
    vec!["a".to_string(), "b".to_string()]
}
fn places() -> Vec<(usize, Vec<usize>)> {
    vec![(1, vec![0]), (0, vec![1])]
}
fn by_key(m: &HashMap<String, Watch>) -> usize {
    let above: HashSet<_> = walked().iter().map(|dir| &m[dir].desc).collect();
    above.len()
}
fn by_str(m: &BTreeMap<&str, Watch>) -> Vec<u32> {
    let above: Vec<_> = walked().iter().map(|dir| &m[dir.as_str()].desc).collect();
    above.iter().map(|d| d.0).collect()
}
fn by_get(m: &HashMap<String, Watch>) -> Vec<u32> {
    let above: Vec<_> = walked().iter().map(|dir| &m.get(dir).unwrap().desc).collect();
    above.iter().map(|d| d.0).collect()
}
fn by_index(v: &[Watch]) -> String {
    let above: Vec<_> = places().iter().map(|at| &v[at.0].names[at.1[0]]).collect();
    format!("{above:?}")
}
fn by_method(v: &[Watch]) -> String {
    let above: Vec<_> = places().iter().map(|at| v[at.0].names.first()).collect();
    format!("{above:?}")
}
fn by_block(v: &[Watch]) -> String {
    let above: Vec<_> = {
        let places = places();
        places.iter().map(|(at, _)| &v[*at].names[0]).collect()
    };
    format!("{above:?}")
}
fn main() {
    let watch = |d, names: [&str; 2]| Watch {
        desc: Desc(d),
        names: names.iter().map(|n| n.to_string()).collect(),
    };
    let m = HashMap::from([
        ("a".to_string(), watch(1, ["x", "y"])),
        ("b".to_string(), watch(2, ["z", "w"])),
    ]);
    let b = BTreeMap::from([("a", watch(3, ["x", "y"])), ("b", watch(4, ["z", "w"]))]);
    let v = [watch(1, ["x", "y"]), watch(2, ["z", "w"])];
    println!("{} {:?} {:?}", by_key(&m), by_str(&b), by_get(&m));
    println!("{} {} {}", by_index(&v), by_method(&v), by_block(&v));
}
