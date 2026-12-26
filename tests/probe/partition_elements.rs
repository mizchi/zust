// The element of the Vecs that `partition` makes, from the iterator's item as std's Extend impls give it, before the
// statements after the `let`: a push that coerces or a literal does not decide it. And a `&str` looked up in a map or
// a set keyed by String.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

// (string_cache_codegen's write_to_string: the static atoms, with a dummy pushed when there are none)
fn atoms(names: &BTreeSet<String>) -> (Vec<String>, usize) {
    let (mut static_strs, inline_strs): (Vec<_>, Vec<_>) = names.iter().map(String::as_str).partition(|s| s.len() > 7);
    let dummy;
    if static_strs.is_empty() {
        dummy = " ".repeat(8);
        static_strs.push(&dummy);
    }
    let map = vec![0usize];
    let atoms: Vec<&str> = map.iter().map(|&idx| static_strs[idx]).collect();
    (atoms.iter().map(|a| a.trim().to_string()).collect(), inline_strs.len())
}

fn words() -> String {
    let words = vec![String::from("alpha"), String::from("be")];
    let extra = String::from("gamma");
    let (mut long, short): (Vec<_>, Vec<_>) = words.iter().partition(|w| w.len() > 3);
    long.push(&extra);
    let first: &String = long[0];
    format!("{} {:?} {:?}", first, long, short)
}

fn numbers() -> String {
    let v = vec![1u8, 2, 3];
    let (mut big, small): (Vec<_>, Vec<_>) = v.iter().copied().partition(|x| *x > 1);
    big.push(9);
    let (mut r, rest): (Vec<_>, Vec<_>) = v.iter().partition(|x| **x > 2);
    r.push(&7);
    let (even, odd): (Vec<_>, Vec<_>) = (0..10).partition(|x| x % 2 == 0);
    let sum: u64 = even.iter().sum();
    format!("{:?} {:?} {:?} {:?} {} {:?}", big, small, r, rest, sum, odd)
}

fn lookups() -> String {
    let mut m: HashMap<String, u8> = HashMap::new();
    m.insert("a".to_string(), 1);
    let s: HashSet<String> = ["b".to_string()].into_iter().collect();
    let mut b: BTreeMap<String, u8> = BTreeMap::new();
    b.insert("c".to_string(), 3);
    let key = "a";
    format!("{:?} {} {} {} {:?} {}", m.get(key), m.contains_key("a"), s.contains("b"), m["a"], b.get("c"), b["c"])
}

// (the items that std's Extend impls take: T, and `&T` of a T: Copy, in a generic fn too)
fn copies<T: Clone + std::fmt::Debug>(v: &[T]) -> (Vec<&T>, Vec<T>) {
    let (a, b): (Vec<&T>, Vec<&T>) = v.iter().partition(|_| true);
    (a, b.into_iter().cloned().collect())
}

fn copied<T: Copy>(v: &[T]) -> (Vec<T>, Vec<T>) {
    v.iter().partition(|_| false)
}

fn kinds() -> String {
    let r = (0..10).partition::<Vec<u32>, _>(|x| x % 3 == 0);
    let m: BTreeMap<u8, &str> = [(1, "a"), (2, "b")].into_iter().collect();
    let (k, l): (Vec<(&u8, &&str)>, Vec<_>) = m.iter().partition(|(k, _)| **k > 1);
    let (o, p): (Vec<Option<u8>>, Vec<_>) = vec![Some(1u8), None].into_iter().partition(|x| x.is_some());
    let (t, u): (Vec<char>, Vec<char>) = "aBc".chars().partition(|c| c.is_lowercase());
    let (w, x): (Vec<&[u8]>, Vec<_>) = [&b"ab"[..], &b"c"[..]].iter().partition(|s| s.len() > 1);
    let n = vec![1u8, 2];
    let (c, _): (Vec<&u8>, Vec<&u8>) = n.iter().partition(|x| **x > 1);
    let (d, _): (Vec<u8>, Vec<u8>) = n.iter().partition(|x| **x > 1);
    format!("{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}", copies(&[1, 2]), copied(&[3u8]), r, k, l, o, p, t, u, w, x, c, d)
}

// (Iterator's Item, beside another trait's of the name: the element of the Vecs is a u64, not Other's u8)
trait Other {
    type Item;
}

struct Numbers(u64);

impl Other for Numbers {
    type Item = u8;
}

impl Iterator for Numbers {
    type Item = u64;

    fn next(&mut self) -> Option<u64> {
        if self.0 == 0 {
            return None;
        }
        self.0 -= 1;
        Some(self.0 + 300)
    }
}

fn items() -> String {
    let all: Vec<_> = Numbers(2).collect();
    let (a, b): (Vec<_>, Vec<_>) = Numbers(3).partition(|x| *x > 300);
    format!("{:?} {:?} {:?} {} {}", all, a, b, std::mem::size_of_val(&all[0]), std::mem::size_of_val(&a[0]))
}

fn main() {
    let mut names = BTreeSet::new();
    names.insert("ab".to_string());
    println!("{:?}", atoms(&names));
    names.insert("abcdefghij".to_string());
    println!("{:?}", atoms(&names));
    println!("{}", words());
    println!("{}", numbers());
    println!("{}", lookups());
    println!("{}", kinds());
    println!("{}", items());
}
