// A type with an inherent `deref` / `deref_mut` beside its Deref / DerefMut impl: a call `w.deref()` is the inherent
// one, but the overloaded deref of a field, a method, `*w`, an index, a range and a deref coercion is the trait's, and
// so is `Deref::deref(&w)`. Also to a str: `n.len()` and `n.to_uppercase()` are the str's.
use std::ops::{Deref, DerefMut, Index};

struct Grid(Vec<u8>);

impl Grid {
    fn size(&self) -> usize {
        self.0.len()
    }
    fn add(&mut self, v: u8) {
        self.0.push(v)
    }
}

impl Index<usize> for Grid {
    type Output = u8;
    fn index(&self, i: usize) -> &u8 {
        &self.0[i]
    }
}

struct W<T> {
    a: T,
    b: T,
}

impl<T> Deref for W<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.a
    }
}

impl<T> DerefMut for W<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.a
    }
}

#[allow(dead_code)]
impl<T> W<T> {
    fn deref(&self) -> &T {
        &self.b
    }
    fn deref_mut(&mut self) -> &mut T {
        &mut self.b
    }
}

struct Name(String, u8);

impl Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl Name {
    fn deref(&self) -> &u8 {
        &self.1
    }
}

fn show(g: &Grid) -> usize {
    g.size()
}

fn main() {
    let mut w = W { a: Grid(vec![1]), b: Grid(vec![2, 3]) };
    w.add(9);
    (*w).add(8);
    w.0[0] = 7;
    println!("{} {} {} {} {}", w.size(), show(&w), w[0], (*w)[1], w.0.len());
    println!("{} {} {}", w.a.size(), w.b.size(), w.deref().size());
    w.deref_mut().add(4);
    println!("{} {}", w.a.size(), w.b.size());

    let mut v = W { a: vec![1u8], b: vec![2, 3, 4] };
    v.push(5);
    v[0] = 6;
    println!("{:?} {:?} {} {:?}", v.a, v.b, v.len(), &v[..1]);
    let s = &mut v[..1];
    s[0] = 5;
    println!("{:?} {:?} {}", v.a, v.b, Deref::deref(&v).len());

    let n = Name("abc".into(), 7);
    println!("{} {} {} {} {:?} {}", n.len(), n.is_empty(), n.to_uppercase(), n.deref(), Deref::deref(&n), &n[1..]);
}
