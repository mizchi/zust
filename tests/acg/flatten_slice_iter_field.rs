// A struct field of std's `Flatten<Iter<'a, Vec<T>>>` (clap_builder's ValuesRef / RawValues) given what a fn
// returning that type makes, `self.vals.iter().flatten()`, mapped further
use std::iter::{Flatten, Map};
use std::slice::Iter;

struct ValuesRef<'a, T> {
    iter: Map<Flatten<Iter<'a, Vec<String>>>, fn(&String) -> &T>,
    len: usize,
}

struct Lens<'a> {
    iter: Flatten<Iter<'a, Vec<u32>>>,
}

fn same(s: &String) -> &String {
    s
}

struct Matched {
    vals: Vec<Vec<String>>,
    nums: Vec<Vec<u32>>,
}

impl Matched {
    fn vals_flatten(&self) -> Flatten<Iter<'_, Vec<String>>> {
        self.vals.iter().flatten()
    }
    fn values(&self) -> ValuesRef<'_, String> {
        ValuesRef { iter: self.vals_flatten().map(same), len: self.vals.iter().map(Vec::len).sum() }
    }
    fn lens(&self) -> Lens<'_> {
        Lens { iter: self.nums.iter().flatten() }
    }
}

impl<'a, T: 'a> Iterator for ValuesRef<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<&'a T> {
        let v = self.iter.next()?;
        self.len -= 1;
        Some(v)
    }
}

fn main() {
    let m = Matched { vals: vec![vec!["a".into(), "b".into()], vec![], vec!["c".into()]], nums: vec![vec![1, 2], vec![3]] };
    let v = m.values();
    println!("{}", v.len);
    let all: Vec<&String> = v.collect();
    println!("{:?}", all);
    let total: u32 = m.lens().iter.sum();
    println!("{}", total);
}
