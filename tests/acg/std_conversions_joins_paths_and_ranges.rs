// std's impls that everyday code calls (part 247), each as rustc's: a Vec boxed as a slice and a value in an Rc or an
// Arc by `from`, the join of Vecs or slices with a separator element or slice, the concat of `Cow<str>`s, a generic
// fn's `P: AsRef<Path>` at a PathBuf, `write!` to a Cursor of a `Vec::new()`, and the range of a BTreeMap or a
// BTreeSet of `&str` keys
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

fn show<P: AsRef<Path>>(p: P) -> String {
    p.as_ref().display().to_string()
}

fn parts<P: AsRef<Path>>(p: P) -> (usize, String) {
    let q = p.as_ref();
    (q.as_os_str().len(), q.to_str().unwrap_or("").to_string())
}

fn main() {
    // (Box<[T]> from a Vec; Rc<T> and Arc<T> from a value)
    let b: Box<[u8]> = Box::from(vec![1u8, 2, 3]);
    let r: Rc<String> = Rc::from(String::from("rc"));
    let a: Arc<Vec<i32>> = Arc::from(vec![4, 5]);
    println!("{:?} {} {:?} {}", b, r, a, b.len() + r.len() + a.len());

    // (the join of Vecs and of slices, by an element or a slice; a concat of Cow<str>s)
    let vv = vec![vec![1u8], vec![2, 3], vec![]];
    let ss: Vec<&[u8]> = vec![b"ab", b"c"];
    println!("{:?} {:?}", vv.join(&0u8), vv.join(&[9u8, 9][..]));
    println!("{:?} {:?}", ss.join(&b'-'), ss.join(&b"--"[..]));
    let one: Vec<Vec<i32>> = vec![vec![5]];
    println!("{:?} {:?}", one.join(&7), Vec::<Vec<i32>>::new().join(&7));
    // (the result is a Vec, whose methods a chain calls)
    println!("{} {:?} {}", vv.join(&0u8).as_slice().len(), ss.join(&b'+').first(), ss.concat().as_slice().len());
    let cows: Vec<Cow<str>> = vec!["x".into(), String::from("y").into(), Cow::Borrowed("z")];
    let joined: String = cows.concat();
    println!("{} {}", joined, cows.join("+"));

    // (a P: AsRef<Path> at a PathBuf, a &PathBuf, a &str and a String)
    let pb = PathBuf::from("a/b");
    println!("{} {} {} {}", show(&pb), show(pb.clone()), show("c/d"), show(String::from("e")));
    println!("{:?} {:?}", parts(pb), parts("xyz"));

    // (write! and writeln! to a Cursor of a Vec::new())
    let mut cur = Cursor::new(Vec::new());
    write!(cur, "{}-{}", 1, "a").unwrap();
    writeln!(cur, "!").unwrap();
    println!("{:?} {}", cur.position(), String::from_utf8(cur.into_inner()).unwrap().trim_end());

    // (the ranges of `&str` keys)
    let m: BTreeMap<&str, usize> = BTreeMap::from([("x", 1), ("w", 2), ("v", 3)]);
    let s: BTreeSet<&str> = ["a", "b", "c"].into_iter().collect();
    let from: Vec<_> = m.range("w"..).collect();
    let between: Vec<_> = m.range("v".."x").map(|(k, _)| *k).collect();
    let upto: Vec<_> = m.range(..="w").map(|(_, v)| *v).collect();
    let key = String::from("b");
    println!("{:?} {:?} {:?} {:?}", from, between, upto, s.range(key.as_str()..).collect::<Vec<_>>());
}
