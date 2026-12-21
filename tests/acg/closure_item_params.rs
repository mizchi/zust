// A callback's parameter of an iterator's item in generic code: an `I::Item`, whose clone is the bound's, also at a
// reference to one (`(*a).clone()` in filter's callback); printed with the addresses compared where the item is a
// reference, so a clone of the referent would show
use std::collections::HashMap;
use std::fmt::Debug;

fn every<I: Iterator>(i: I) -> Vec<I::Item> where I::Item: Clone {
    i.map(|a| a.clone()).collect()
}

fn dup<I: Iterator>(i: I) -> Vec<(I::Item, I::Item)> where I::Item: Clone {
    i.map(|a| (a.clone(), a)).collect()
}

fn top<I: Iterator>(i: I) -> Option<I::Item> where I::Item: Clone + Ord {
    i.map(|a| a.clone()).max()
}

fn count<I: Iterator>(i: I) -> HashMap<I::Item, usize> where I::Item: std::hash::Hash + Eq + Clone {
    let mut m = HashMap::new();
    i.for_each(|a| *m.entry(a.clone()).or_insert(0) += 1);
    m
}

fn keep<I: Iterator>(i: I, n: usize) -> Vec<I::Item> where I::Item: Clone + Debug {
    i.filter(|a| {
        let b: I::Item = (*a).clone();
        format!("{:?}", b).len() > 2
    })
    .take(n)
    .collect()
}

fn all<I: Iterator>(i: I) -> Vec<I::Item> where I::Item: Clone {
    i.fold(Vec::new(), |mut acc, a| {
        acc.push(a.clone());
        acc
    })
}

fn seen<I: Iterator>(mut i: I) -> Option<I::Item> where I::Item: Clone + PartialEq {
    let mut s: Vec<I::Item> = Vec::new();
    i.find(|a| {
        let b: I::Item = (*a).clone();
        let new = !s.contains(&b);
        s.push(b);
        !new
    })
}

fn group<I: Iterator>(i: I) -> Vec<Vec<I::Item>> where I::Item: Clone + PartialEq {
    let mut out: Vec<Vec<I::Item>> = Vec::new();
    i.for_each(|a| match out.last_mut() {
        Some(g) if g[0] == a => g.push(a.clone()),
        _ => out.push(vec![a.clone()]),
    });
    out
}

fn written<I: Iterator<Item = T>, T: Clone>(i: I) -> Vec<T> {
    i.filter(|_| true).map(|a| a.clone()).collect()
}

fn main() {
    let v = vec![1, 2, 2, 3];
    let w: Vec<&i32> = every(v.iter());
    println!("{:?} {}", w, std::ptr::eq(w[0], &v[0]));
    let d = dup(v.iter());
    println!("{:?} {}", d[0], std::ptr::eq(d[0].0, &v[0]));
    println!("{:?}", top(v.iter()));
    let mut c: Vec<_> = count(v.iter()).into_iter().collect();
    c.sort();
    println!("{:?}", c);
    let s = vec![String::from("ab"), String::from("abc"), String::from("abcd")];
    let k: Vec<&String> = keep(s.iter(), 1);
    println!("{:?} {}", k, std::ptr::eq(k[0], &s[0]));
    let words = vec!["x", "y"];
    let a: Vec<&&str> = all(words.iter());
    println!("{:?} {}", a, std::ptr::eq(a[1], &words[1]));
    println!("{:?}", seen(v.iter()));
    println!("{:?}", group(v.iter()));
    let t: Vec<&char> = written(['p', 'q'].iter());
    println!("{:?}", t);
    println!("{:?}", every(s.into_iter()));
}
