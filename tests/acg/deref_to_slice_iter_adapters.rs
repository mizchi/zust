// `w.iter()` of a type that reaches a slice through its own `Deref` is the slice's iterator: the iterator's
// methods follow (`max`, `map`, `rev`), as with a Vec or a slice.
use std::ops::{Deref, DerefMut};

pub trait Array {
    type Item;
}
impl<T, const N: usize> Array for [T; N] {
    type Item = T;
}

struct SV<A: Array> {
    v: Vec<A::Item>,
}
impl<A: Array> Deref for SV<A> {
    type Target = [A::Item];
    fn deref(&self) -> &[A::Item] {
        &self.v
    }
}
impl<A: Array> DerefMut for SV<A> {
    fn deref_mut(&mut self) -> &mut [A::Item] {
        &mut self.v
    }
}

struct W<T> {
    v: Vec<T>,
}
impl<T> Deref for W<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.v
    }
}

struct Arr([u8; 3]);
impl Deref for Arr {
    type Target = [u8; 3];
    fn deref(&self) -> &[u8; 3] {
        &self.0
    }
}

// (a type with its own `iter` keeps it)
struct Own(Vec<i32>);
impl Deref for Own {
    type Target = [i32];
    fn deref(&self) -> &[i32] {
        &self.0
    }
}
impl Own {
    fn iter(&self) -> std::vec::IntoIter<i32> {
        vec![-1, -2].into_iter()
    }
}

fn longest(w: &W<String>) -> Option<&String> {
    w.iter().max_by_key(|s| s.len())
}

fn main() {
    let w: W<u32> = W { v: vec![1, 5, 3] };
    println!("{:?} {:?}", w.iter().max(), w.iter().map(|x| x + 1).min());
    let it = w.iter();
    println!("{:?}", it.rev().collect::<Vec<_>>());

    let mut s: SV<[u32; 4]> = SV { v: vec![1, 5, 3] };
    println!("{:?} {:?}", s.iter().max(), s.iter().map(|x| x + 1).min());
    println!("{}", s.iter().copied().sum::<u32>());
    for x in s.iter_mut() {
        *x *= 2;
    }
    println!("{:?}", s.iter().collect::<Vec<_>>());
    println!("{:?}", s.iter_mut().map(|x| *x + 1).max());

    let a = Arr([7, 2, 9]);
    println!("{:?} {}", a.iter().min(), a.iter().count());

    let o = Own(vec![1, 2, 3]);
    println!("{:?}", o.iter().max());

    let ws = W { v: vec![String::from("a"), String::from("ccc"), String::from("bb")] };
    println!("{:?}", longest(&ws));
    let r = &w;
    println!("{:?} {:?}", r.iter().position(|&x| x == 5), (&&w).iter().last());
}
