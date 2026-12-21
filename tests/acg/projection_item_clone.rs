// The clone of an iterator's item in generic code: `a.clone()` of `a: I::Item` is `<I::Item as Clone>::clone`,
// whatever type I::Item is, so an iterator of `&i32` gives back the `&i32` (not the i32 a monomorphic `&i32`'s
// method probe would find)
use std::fmt::Debug;

fn first<I: Iterator>(mut i: I) -> Vec<I::Item> where I::Item: Clone {
    let a = i.next().unwrap();
    vec_of(a.clone())
}

fn first_expect<I: Iterator>(mut i: I) -> Option<I::Item> where I::Item: Clone {
    let a = i.next().expect("an item");
    Some(a.clone())
}

fn vec_of<T>(t: T) -> Vec<T> {
    let mut o = Vec::new();
    o.push(t);
    o
}

fn every<I: Iterator>(i: I) -> Vec<I::Item> where I::Item: Clone {
    let mut o = Vec::new();
    for a in i {
        o.push(a.clone());
    }
    o
}

fn every_annotated<I: Iterator>(i: I) -> Vec<I::Item> where I::Item: Clone {
    let mut o: Vec<I::Item> = Vec::new();
    for a in i.skip(1) {
        o.push(a.clone());
    }
    o
}

fn indexed<I: Iterator>(i: I) -> Vec<(usize, I::Item)> where I::Item: Clone {
    let mut o = Vec::new();
    for (k, a) in i.enumerate() {
        o.push((k, a.clone()));
    }
    o
}

fn drained<I: Iterator>(i: I) -> Vec<I::Item> where I::Item: Clone {
    let mut o = Vec::new();
    let mut i = i;
    while let Some(a) = i.next() {
        o.push(a.clone());
    }
    o
}

fn by_ref<I: Iterator>(mut i: I) -> (Vec<I::Item>, usize) where I::Item: Clone {
    let mut o = Vec::new();
    for a in i.by_ref().take(2) {
        o.push(a.clone());
    }
    for a in &mut i {
        o.push(a.clone());
    }
    let n = o.len();
    (o, n)
}

fn into_items<I: Iterator>(i: I) -> Vec<I::Item> where I::Item: Clone + Debug {
    let mut o = Vec::new();
    for a in i.into_iter().fuse().peekable().step_by(1) {
        o.push(a.clone());
    }
    o
}

fn pairs<I: Iterator>(mut i: I) -> Vec<(I::Item, I::Item)> where I::Item: Clone {
    let mut out = Vec::new();
    let Some(mut prev) = i.next() else { return out };
    for a in i {
        out.push((prev.clone(), a.clone()));
        prev = a;
    }
    out
}

fn groups<I: Iterator>(i: I) -> Vec<Vec<I::Item>> where I::Item: PartialEq + Clone {
    let mut out: Vec<Vec<I::Item>> = Vec::new();
    let mut i = i.peekable();
    while let Some(a) = i.next() {
        let mut g = vec_of(a.clone());
        while i.peek() == Some(&a) {
            g.push(i.next().unwrap());
        }
        out.push(g);
    }
    out
}

fn first_or<I: Iterator>(mut i: I, d: I::Item) -> I::Item where I::Item: Clone {
    let f = i.next().unwrap_or(d.clone());
    if let Some(g) = i.next() {
        let _ = g.clone();
    }
    f.clone()
}

fn longest<I: Iterator<Item = J>, J: Clone + AsRef<str>>(i: I) -> Option<J> {
    let mut best: Option<J> = None;
    for a in i {
        if best.as_ref().is_none_or(|b| a.as_ref().len() > b.as_ref().len()) {
            best = Some(a.clone());
        }
    }
    best
}

fn main() {
    let v = [1, 2, 3];
    let r: Vec<&i32> = first(v.iter());
    println!("{:?} {}", r, std::ptr::eq(r[0], &v[0]));
    let r: Option<&i32> = first_expect(v.iter());
    println!("{:?}", r);
    let r: Vec<&i32> = every(v.iter());
    println!("{:?} {}", r, std::ptr::eq(r[2], &v[2]));
    let r: Vec<&i32> = every_annotated(v.iter());
    println!("{:?}", r);
    let r: Vec<(usize, &i32)> = indexed(v.iter());
    println!("{:?}", r);
    let r: Vec<&i32> = drained(v.iter());
    println!("{:?}", r);
    let (r, n): (Vec<&i32>, usize) = by_ref(v.iter());
    println!("{:?} {}", r, n);
    let w = vec![String::from("x"), String::from("y")];
    let r: Vec<&String> = into_items(w.iter());
    println!("{:?} {}", r, std::ptr::eq(r[1], &w[1]));
    let r: Vec<String> = into_items(w.clone().into_iter());
    println!("{:?}", r);
    let r: Vec<i32> = every(v.iter().copied());
    println!("{:?}", r);
    let p: Vec<(&i32, &i32)> = pairs(v.iter());
    println!("{:?} {}", p, std::ptr::eq(p[1].1, &v[2]));
    let g: Vec<Vec<&i32>> = groups([1, 1, 2].iter());
    println!("{:?}", g);
    let z = 0;
    let f: &i32 = first_or(v.iter(), &z);
    println!("{} {}", f, std::ptr::eq(f, &v[0]));
    let m: Option<&String> = longest(w.iter());
    println!("{:?}", m);
}
