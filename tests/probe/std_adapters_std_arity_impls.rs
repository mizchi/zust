// impls of a local trait for std's adapters named with std's parameters (#266; itertools' `impl<I> PeekingNext for
// Peekable<I>`)
use std::iter::{Cloned, Copied, Flatten, Map, Peekable};
use std::slice;

trait PeekingNext: Iterator {
    fn peeking_next<F: FnOnce(&Self::Item) -> bool>(&mut self, accept: F) -> Option<Self::Item>;
}

impl<I: Iterator> PeekingNext for Peekable<I> {
    fn peeking_next<F: FnOnce(&Self::Item) -> bool>(&mut self, accept: F) -> Option<Self::Item> {
        if let Some(r) = self.peek() {
            if !accept(r) {
                return None;
            }
        }
        self.next()
    }
}

trait Describe {
    fn describe(&self) -> String;
}

impl<'a, I: Iterator<Item = &'a u8>> Describe for Copied<I> {
    fn describe(&self) -> String {
        "copied bytes".to_string()
    }
}

impl<'a, I: Iterator<Item = &'a String>> Describe for Cloned<I> {
    fn describe(&self) -> String {
        "cloned strings".to_string()
    }
}

impl<'a> Describe for Map<slice::Iter<'a, u8>, fn(&u8) -> u16> {
    fn describe(&self) -> String {
        "widened bytes".to_string()
    }
}

impl<I: Iterator<Item = Vec<u8>>> Describe for Flatten<I> {
    fn describe(&self) -> String {
        "flattened".to_string()
    }
}

fn widen(x: &u8) -> u16 {
    *x as u16 * 300
}

fn main() {
    let mut p = vec![1, 2, 3, 10, 4].into_iter().peekable();
    let mut small = vec![];
    while let Some(x) = p.peeking_next(|&x| x < 5) {
        small.push(x);
    }
    println!("{:?} then {:?}", small, p.next());
    let b = [7u8, 8];
    let c = b.iter().copied();
    println!("{}: {:?}", c.describe(), c.collect::<Vec<_>>());
    let s = vec!["a".to_string()];
    let cl = s.iter().cloned();
    println!("{}: {:?}", cl.describe(), cl.collect::<Vec<_>>());
    let m = b.iter().map(widen as fn(&u8) -> u16);
    println!("{}: {:?}", m.describe(), m.collect::<Vec<_>>());
    let f = vec![vec![1u8], vec![2, 3]].into_iter().flatten();
    println!("{}: {:?}", f.describe(), f.collect::<Vec<_>>());
}
