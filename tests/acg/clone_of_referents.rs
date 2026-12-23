// Clones of what a Vec's references point to, made in a callback and returned as the fn's value: the copies hold
// what the elements point to, not the Vec's borrow; and the to_owned of a `&&str` is a `&str`

use std::collections::HashSet;

#[derive(Clone, Debug)]
struct Tok<'a> {
    text: &'a str,
    n: usize,
}

fn names<'a>(x: Vec<&'a str>) -> Vec<&'a str> {
    x.iter().map(|a| a.clone()).collect()
}

fn toks<'a>(s: &'a str) -> Vec<Tok<'a>> {
    let all: Vec<Tok<'a>> = s.split(',').map(|t| Tok { text: t, n: t.len() }).collect();
    all.iter().filter(|t| t.n > 1).map(|t| t.clone()).rev().collect()
}

fn texts<'a>(all: Vec<Tok<'a>>) -> Vec<&'a str> {
    all.iter().map(|t| t.text.clone()).collect()
}

fn first<'a>(x: Vec<&'a str>) -> Option<&'a str> {
    x.iter().map(|a| a.clone()).next()
}

fn longest<'a>(x: Vec<&'a str>) -> Option<&'a str> {
    return x.iter().map(|a| Clone::clone(a)).max_by_key(|s| s.len());
}

fn uniq<'a>(x: Vec<&'a str>) -> HashSet<&'a str> {
    x.iter().map(|a| a.to_owned()).collect()
}

fn dup<T: Clone>(x: Vec<T>) -> Vec<T> {
    x.iter().map(|a| a.clone()).collect()
}

fn pairs<'a>(x: Vec<(&'a str, &'a str)>) -> Vec<(&'a str, &'a str)> {
    x.iter().map(|p| (p.0.clone(), p.1.clone())).collect()
}

fn main() {
    let s = String::from("ab,c,def");
    let v: Vec<&str> = s.split(',').collect();
    println!("{:?}", names(v.clone()));
    let t = toks(&s);
    println!("{:?}", t);
    println!("{:?}", texts(t));
    println!("{:?} {:?}", first(v.clone()), longest(v.clone()));
    let mut u: Vec<&str> = uniq(vec!["b", "a", "b"]).into_iter().collect();
    u.sort();
    println!("{:?}", u);
    let n = [1, 2, 3];
    let r: Vec<&i32> = dup(n.iter().collect());
    println!("{:?} {}", r, std::ptr::eq(r[0], &n[0]));
    println!("{:?}", pairs(vec![("k", "v")]));
    // (the to_owned of a `&&str` is the `&str`; of a `&str`, a String)
    let w: Vec<&str> = v.iter().map(|x| x.to_owned()).collect();
    let o: Vec<String> = v.iter().map(|x| (*x).to_owned()).collect();
    let d: &&str = &v[0];
    let e: &str = d.to_owned();
    println!("{:?} {:?} {} {}", w, o, e, std::ptr::eq(e, v[0]));
}
