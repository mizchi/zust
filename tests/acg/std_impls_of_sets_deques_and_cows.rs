// std's impls that part 232 left out: a VecDeque compared with a Vec, a slice or an array; the set operators of two
// borrowed HashSets or BTreeSets and a BTreeSet's set methods; `+` and `+=` of a Cow<str>; an Rc<[T]> or an Arc<[T]>
// from an array; a Vec<u8> given by `&mut` for a `W: Write`; `.chain(None)` and `.chain(Some(4))`; and a sum or a
// product into an Option or a Result that a `return` or a later assignment takes
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::sync::Arc;

fn copy_all<R: Read, W: Write>(mut r: R, mut w: W) -> usize {
    let mut buf = Vec::new();
    r.read_to_end(&mut buf).unwrap();
    w.write_all(&buf).unwrap();
    buf.len()
}

fn emit<W: Write>(mut w: W, n: u8) -> io::Result<()> {
    writeln!(w, "n={}", n)
}

fn sorted<'a>(s: &HashSet<&'a str>) -> Vec<&'a str> {
    let mut v: Vec<&str> = s.iter().copied().collect();
    v.sort();
    v
}

fn greet(name: &str) -> Cow<'_, str> {
    let mut c = Cow::Borrowed("hello");
    if !name.is_empty() {
        c += ", ";
        c += name;
    }
    c
}

fn evens(v: &[i32]) -> Option<i32> {
    return v.iter().map(|&x| if x % 2 == 0 { Some(x) } else { None }).sum();
}

fn parse_all(v: &[&str]) -> Result<u64, std::num::ParseIntError> {
    let total;
    total = v.iter().map(|s| s.parse::<u64>()).product();
    total
}

fn main() {
    let mut d: VecDeque<u8> = VecDeque::new();
    d.push_back(2);
    d.push_front(1);
    d.push_back(3);
    let v = vec![1u8, 2, 3];
    let mut m = [1u8, 2, 3];
    let sl: &mut [u8] = &mut m;
    println!("{} {} {} {} {}", d == v, d == &v[..], d == sl, d == [1, 2, 3], d == &[1, 2, 4]);
    d.pop_front();
    println!("{} {}", d == vec![2, 3], d != vec![2, 3]);
    let mut w = vec![1u8, 2, 3];
    let ws: &mut [u8] = &mut w[..];
    println!("{}", v == ws);

    let a: HashSet<&str> = ["x", "y", "z"].into_iter().collect();
    let b: HashSet<&str> = ["y", "w"].into_iter().collect();
    println!("{:?} {:?} {:?} {:?}", sorted(&(&a & &b)), sorted(&(&a | &b)), sorted(&(&a - &b)), sorted(&(&a ^ &b)));
    let mut x: Vec<&&str> = a.symmetric_difference(&b).collect();
    x.sort();
    println!("{:?}", x);
    let c: BTreeSet<String> = ["b".to_string(), "a".to_string()].into();
    let e: BTreeSet<String> = ["c".to_string(), "a".to_string()].into();
    println!("{:?} {:?} {}", &c | &e, &c - &e, (&c ^ &e).len());
    let i: Vec<&String> = c.intersection(&e).collect();
    let s: Vec<&String> = c.symmetric_difference(&e).collect();
    let u: Vec<&String> = c.union(&e).collect();
    let df: Vec<&String> = c.difference(&e).collect();
    println!("{:?} {:?} {:?} {:?} {:?}", i, s, u, df, &c & &e);

    let empty: Cow<str> = Cow::Borrowed("");
    let tail = empty + "tail";
    println!("{} {} {} {}", greet("bob"), greet(""), tail, matches!(tail, Cow::Borrowed(_)));
    let o: Cow<str> = Cow::Owned(String::from("o"));
    let ok = o + Cow::Borrowed("k");
    let ab = Cow::Borrowed("ab") + "cd";
    println!("{} {} {}", ok, matches!(ok, Cow::Owned(_)), ab);

    let r: Rc<[i64]> = Rc::from([1, 2, 3]);
    let ra: Rc<[u8]> = [4, 5].into();
    let arc: Arc<[String]> = [String::from("a"), String::from("b")].into();
    let arc2 = Arc::clone(&arc);
    println!("{} {:?} {:?} {}", r.iter().sum::<i64>(), ra, arc2, Arc::strong_count(&arc));

    let src: &[u8] = b"hello";
    let mut out = Vec::new();
    let n = copy_all(src, &mut out);
    let mut log = Vec::new();
    emit(&mut log, 4).unwrap();
    emit(&mut log, 5).unwrap();
    println!("{} {:?} {:?}", n, out, String::from_utf8(log).unwrap());

    let first: Option<u8> = Some(3);
    let ch: Vec<u8> = first.into_iter().chain(None).chain(Some(4)).collect();
    let letters: String = Some('a').into_iter().chain(None).chain(Some('b')).collect();
    let nums: Vec<u64> = (1..3).chain(None).chain(Some(9)).collect();
    let t: u32 = [1u32, 2].iter().copied().chain(Some(3)).sum();
    println!("{:?} {} {:?} {}", ch, letters, nums, t);

    println!("{:?} {:?} {:?} {}", evens(&[2, 4]), evens(&[2, 3]), parse_all(&["2", "3"]), parse_all(&["x"]).is_err());
}
