// Std's impls the prelude did not follow: an array into std's collections (`From<[T; N]>`), `X::from([..])` whose
// literals take the expected type's, an array literal into a `Box<[u8]>`, a map keyed by `Box<str>` / `Box<[u8]>` /
// PathBuf looked up by a `&str` / `&[u8]` / `&Path` (`Borrow`), `write!` into a writer under `use std::io::prelude::*`,
// and the sum of Durations and the sum / product of Options and Results of numbers (`Sum` / `Product`)
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque};
use std::io::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn total(ds: &[Duration]) -> Duration {
    ds.iter().sum()
}

fn main() {
    let a: HashSet<i32> = [3, 2, 1].into();
    let b: BTreeSet<u8> = [3, 2, 1].into();
    let c: BTreeMap<u8, char> = [(1, 'a'), (0, 'z')].into();
    let d: VecDeque<i32> = [1, 2].into();
    let e: BinaryHeap<u64> = [1, 5, 2].into();
    let f: LinkedList<i32> = [1].into();
    let g: HashMap<&str, u16> = [("x", 1)].into();
    let h: Box<[u8]> = [7, 8].into();
    println!("{} {:?} {:?} {:?} {:?} {:?} {:?} {:?}", a.len(), b, c, d, e.peek(), f, g, h);

    let m: BTreeMap<String, u8> = BTreeMap::from([("k".to_string(), 200)]);
    let l = LinkedList::from([4u8, 5]);
    let s: HashSet<u64> = HashSet::from([u64::MAX]);
    println!("{:?} {:?} {:?}", m, l, s);

    let mut bs: HashMap<Box<str>, u8> = HashMap::new();
    bs.insert("one".into(), 1);
    let mut bb: HashMap<Box<[u8]>, u8> = HashMap::new();
    bb.insert(vec![1u8, 2].into_boxed_slice(), 2);
    let mut pb: HashMap<PathBuf, u8> = HashMap::new();
    pb.insert(PathBuf::from("/tmp/a"), 3);
    println!("{:?} {:?} {:?} {:?}", bs.get("one"), bb.get(&[1u8, 2][..]), pb.get(Path::new("/tmp/a")), bs.contains_key("two"));

    let mut out = Vec::new();
    write!(out, "{}-{}", 5, 'a').unwrap();
    writeln!(out, "!").unwrap();
    println!("{:?}", String::from_utf8(out).unwrap());

    let ds = vec![Duration::from_millis(5), Duration::from_secs(1)];
    let t: Duration = ds.iter().sum();
    let t2 = ds.clone().into_iter().sum::<Duration>();
    let p: Option<i32> = [Some(2), Some(3)].into_iter().product();
    let q: Option<u8> = vec![Some(1u8), None].into_iter().sum();
    let r: Result<i64, String> = vec![Ok(4), Ok(5)].into_iter().sum();
    let x = vec![Ok(2.5f64), Err("x")].into_iter().product::<Result<f64, &str>>();
    println!("{:?} {:?} {:?} {:?} {:?} {:?} {:?}", t, t2, total(&ds), p, q, r, x);
}
