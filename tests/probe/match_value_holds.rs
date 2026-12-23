// What the value of a `match` or an `if let` holds, where rustc accepts it
use std::collections::HashMap;

struct W<'a>(&'a str);
impl<'a> W<'a> {
    fn get(&self) -> &'a str {
        self.0
    }
}

fn through<'a>(o: Option<W<'a>>) -> &'a str {
    let x = match o {
        Some(w) => w.get(),
        None => "none",
    };
    x
}

fn element<'a>(v: Vec<&'a str>) -> &'a str {
    let x = match v.first() {
        Some(s) => *s,
        None => "none",
    };
    drop(v);
    x
}

enum Two {
    A(String),
    B(String),
}

fn or_pattern(first: bool, t: Two) {
    match first {
        true => match t {
            Two::A(s) | Two::B(s) => s.as_str(),
        },
        false => "",
    };
}

fn main() {
    or_pattern(true, Two::A("a".into()));
    or_pattern(true, Two::B("b".into()));
    println!("{} {} {}", through(Some(W("w"))), through(None), element(vec!["e"]));
    // a discarded value may borrow what the arm drops
    match Some(String::from("a")) {
        Some(a) => match a.strip_prefix("a") {
            Some(b) => b,
            None => "",
        },
        None => "",
    };
    if let Some(a) = Some(String::from("a")) { a.trim() } else { "" };
    // a borrow in one round of a loop is not that of the next
    let mut v = vec![None, Some(String::from("abc")), None];
    let mut n = 0;
    while let Some(s) = v.pop() {
        let t = match &s {
            Some(b) => b.as_str(),
            None => "z",
        };
        n += t.len();
        drop(s);
    }
    let mut m: HashMap<i32, i32> = HashMap::new();
    let r = match m.get(&1) {
        Some(x) => *x,
        None => {
            m.insert(1, 2);
            3
        }
    };
    let q = if let Some(x) = m.get_mut(&1) { x } else { return };
    *q += 1;
    println!("{n} {r} {:?}", m.get(&1));
}
