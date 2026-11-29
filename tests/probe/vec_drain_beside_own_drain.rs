// `vec::Drain` and `vec::IntoIter` beside the program's own `Drain` and `IntoIter` (slab's, through
// `use alloc::vec::{self, Vec};`, #254): the paths are std's types, the bare names the program's
use std::vec::{self, Vec};

pub struct Drain<'a, T> {
    inner: vec::Drain<'a, T>,
    len: usize,
}

impl<'a, T> Iterator for Drain<'a, T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        let x = self.inner.next();
        if x.is_some() {
            self.len -= 1;
        }
        x
    }
}

pub struct IntoIter<T> {
    entries: std::iter::Enumerate<vec::IntoIter<T>>,
}

impl<T> Iterator for IntoIter<T> {
    type Item = (usize, T);
    fn next(&mut self) -> Option<(usize, T)> {
        self.entries.next()
    }
}

fn main() {
    let mut v: Vec<i32> = vec![1, 2, 3, 4];
    let n = v.len();
    let d = Drain { inner: v.drain(1..3), len: n };
    let got: Vec<i32> = d.collect();
    println!("{:?} {:?}", got, v);
    let it = IntoIter { entries: v.into_iter().enumerate() };
    println!("{:?}", it.collect::<Vec<_>>());
}
