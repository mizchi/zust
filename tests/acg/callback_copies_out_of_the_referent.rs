// A `map` / `and_then` of an `Option` of references whose callback makes its result of what they point to (`|s| *s`,
// `|(k, v)| (*k, *v)`, `|p| p.1`, `|&s| s`, `|t| t.clone()`, `|s| s.trim()` of a `&&str`, a fn naming only the
// referent's lifetime), and an iterator's `map` of that kind collected or reduced: the result holds what the
// receiver's references point to, not their loans, so the collection can change after it. Also of a named `Option` /
// `Result` receiver (and its `copied()` / `cloned()`), and as a block's value.
use std::collections::{BTreeMap, HashMap, VecDeque};

#[derive(Debug, Clone, Copy)]
struct Tok<'a> {
    text: &'a str,
    at: usize,
}

fn text<'a>(s: &&'a str) -> &'a str {
    *s
}

fn second<'a>(p: &(u8, &'a str)) -> &'a str {
    p.1
}

fn main() {
    let mut v: Vec<&str> = vec!["a", "bbb", "cc"];
    let f = v.first().map(|s| *s);
    let l = v.last().map(|&s| s);
    let t = v.get(1).map(text);
    let n = v.first().and_then(|s| Some((*s, s.len())));
    let last = v.iter().map(|s| *s).last();
    let longest = v.iter().map(|s| *s).max_by_key(|s| s.len());
    let big: Vec<&str> = v.iter().map(|s| *s).filter(|s| s.len() > 1).collect();
    let named = v.first();
    let q = named.map(|s| *s);
    let r: Result<&&str, u8> = v.last().ok_or(0);
    let rq = r.map(|s| *s);
    v.clear();
    println!("{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}", f, l, t, n, last, longest, big, q, rq);

    let mut m: BTreeMap<u32, &str> = BTreeMap::from([(1, "x"), (2, "y")]);
    let kv = m.first_key_value().map(|(k, v)| (*k, *v));
    let lk = m.last_key_value().map(|(_, v)| *v);
    let vals: Vec<(u32, &str)> = m.iter().map(|(k, v)| (*k, *v)).rev().collect();
    m.pop_first();
    let mut h: HashMap<&str, &str> = HashMap::from([("k", "v")]);
    let g = h.get("k").map(|v| *v);
    h.insert("k2", "w");
    let mut d: VecDeque<&str> = VecDeque::from(vec!["q"]);
    let fr = d.front().map(|s| *s);
    d.push_back("r");
    println!("{:?} {:?} {:?} {:?} {:?} {}", kv, lk, vals, g, fr, m.len() + h.len() + d.len());

    let src = String::from("let x = 1;");
    let mut toks: Vec<Tok> = src.split(' ').enumerate().map(|(i, t)| Tok { text: t, at: i }).collect();
    let first = toks.first().map(|t| t.text);
    let at = toks.last().map(|t| (t.at, t.text));
    let copy = toks.get(1).map(|t| t.clone());
    let texts: Vec<&str> = toks.iter().map(|t| t.text).collect();
    toks.clear();
    let mut pairs: Vec<(u8, &str)> = vec![(1, "p"), (2, "qq")];
    let names: Vec<&str> = pairs.iter().map(|p| p.1).collect();
    let pats: Vec<&str> = pairs.iter().map(|&(_, s)| s).collect();
    let s2 = pairs.first().map(second);
    pairs.clear();
    println!("{:?} {:?} {:?} {:?} {:?} {:?} {:?}", first, at, copy, texts, names, pats, s2);

    let line = String::from("k: v :w");
    let field = {
        let parts: Vec<&str> = line.split(':').collect();
        parts.get(1).map(|s| s.trim())
    };
    let mut words: Vec<&str> = line.split(' ').collect();
    let trimmed: Vec<&str> = words.iter().map(|s| s.trim_end_matches(':')).collect();
    let head = {
        let f = words.first();
        f.copied()
    };
    let named = words.last();
    let tail = named.cloned();
    let split = words.first().and_then(|s| s.split_once(':'));
    words.clear();
    let mut bytes: Vec<&[u8]> = vec![b"xyz"];
    let b0 = bytes.first().map(|s| s.first());
    bytes.clear();
    println!("{:?} {:?} {:?} {:?} {:?} {:?}", field, trimmed, head, tail, split, b0);
}
