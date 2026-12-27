// A `next` of a program's own trait, or an inherent one, does not make the type an iterator: std's IntoIterator and
// `for` take the collection's into_iter (bindgen's `TraversalQueue` for Vec and VecDeque). A type that has Iterator's
// `next` too keeps it in std's own code, in `for`, and where the bound or the path names Iterator
use std::collections::VecDeque;

trait Queue: Default {
    fn put(&mut self, n: u32);
    fn next(&mut self) -> Option<u32>;
}
impl Queue for Vec<u32> {
    fn put(&mut self, n: u32) { self.push(n); }
    fn next(&mut self) -> Option<u32> { self.pop() }
}
impl Queue for VecDeque<u32> {
    fn put(&mut self, n: u32) { self.push_back(n); }
    fn next(&mut self) -> Option<u32> { self.pop_front() }
}
#[derive(Default, Clone, Debug)]
struct Bag(Vec<u32>);
impl Queue for Bag {
    fn put(&mut self, n: u32) { self.0.push(n); }
    fn next(&mut self) -> Option<u32> { self.0.pop() }
}
impl IntoIterator for Bag {
    type Item = u32;
    type IntoIter = std::vec::IntoIter<u32>;
    fn into_iter(self) -> Self::IntoIter { self.0.into_iter() }
}
fn walk<Q: Queue>() -> Vec<u32> {
    let mut queue = Q::default();
    for n in 0..3 { queue.put(n); }
    let mut seen = Vec::new();
    while let Some(n) = queue.next() { seen.push(n); }
    seen
}

// a cursor whose own `next` goes backwards, given to `for` through IntoIterator
#[derive(Clone, Debug)]
struct Tokens { all: Vec<u32>, taken: usize }
impl Tokens {
    fn new(all: &[u32]) -> Self { Tokens { all: all.to_vec(), taken: 0 } }
    fn next(&mut self) -> Option<u32> {
        self.taken += 1;
        self.all.len().checked_sub(self.taken).map(|at| self.all[at])
    }
}
impl IntoIterator for Tokens {
    type Item = u32;
    type IntoIter = std::vec::IntoIter<u32>;
    fn into_iter(self) -> Self::IntoIter { self.all.into_iter() }
}
impl<'a> IntoIterator for &'a Tokens {
    type Item = &'a u32;
    type IntoIter = std::slice::Iter<'a, u32>;
    fn into_iter(self) -> Self::IntoIter { self.all.iter() }
}
impl<'a> IntoIterator for &'a mut Tokens {
    type Item = &'a mut u32;
    type IntoIter = std::slice::IterMut<'a, u32>;
    fn into_iter(self) -> Self::IntoIter { self.all.iter_mut() }
}

fn digits<I: IntoIterator<Item = u32>>(items: I) -> u32 {
    let mut n = 0;
    for x in items { n = n * 10 + x; }
    n
}
fn held<I: IntoIterator>(items: I) -> I::IntoIter { items.into_iter() }
struct Hold<I: IntoIterator> { items: I::IntoIter }

fn collections() {
    println!("{:?} {:?} {:?}", walk::<Vec<u32>>(), walk::<VecDeque<u32>>(), walk::<Bag>());
    let mut v = vec![1u32, 2, 3];
    let mut d: VecDeque<u32> = [4u32, 5].into();
    let bag = Bag(vec![6, 7]);
    v.splice(0..1, vec![8u32, 9]);
    for x in &mut v { *x += 1; }
    for x in &mut d { *x += 1; }
    for x in &v { print!("{x} "); }
    for x in &d { print!("{x} "); }
    println!("{} {} {}", digits(v.clone()), digits(d.clone()), digits(bag.clone()));
    let mut back = held(d.clone());
    println!("{:?} {:?}", back.next_back(), Hold::<Vec<u32>> { items: v.clone().into_iter() }.items.len());
    for x in v { print!("{x} "); }
    for x in d { print!("{x} "); }
    for x in bag { print!("{x} "); }
    println!();
}

fn tokens() {
    let mut t = Tokens::new(&[1, 2, 3]);
    for x in &mut t { *x += 1; }
    for x in &t { print!("{x} "); }
    for x in t.clone() { print!("{x} "); }
    println!("{} {:?} {:?}", digits(t.clone()), t.next(), t.next());
    println!("{:?}", vec![t.clone(), t].into_iter().flatten().collect::<Vec<_>>());
}

// iterators that have a program's `next` as well, with another result
trait Source {
    fn next(&mut self) -> Result<Option<u32>, String>;
    fn two(&mut self) -> Vec<u32> {
        let mut seen = vec![];
        while let Ok(Some(x)) = self.next() {
            seen.push(x);
            if seen.len() == 2 { break; }
        }
        seen
    }
}
impl Source for std::vec::IntoIter<u32> {
    fn next(&mut self) -> Result<Option<u32>, String> { Ok(Some(77)) }
}
impl Source for std::ops::Range<u32> {
    fn next(&mut self) -> Result<Option<u32>, String> {
        self.end -= 1;
        if self.end < 3 { Err("short".to_string()) } else { Ok(Some(self.end)) }
    }
}
struct Down(u32);
impl Iterator for Down {
    type Item = u32;
    fn next(&mut self) -> Option<u32> { self.0 = self.0.checked_sub(1)?; Some(self.0) }
}
impl Source for Down {
    fn next(&mut self) -> Result<Option<u32>, String> { Ok(Some(99)) }
}
struct Pair<S> { source: S }
impl<S: Source> Pair<S> {
    fn first(&mut self) -> Result<u32, String> { Ok(self.source.next()?.unwrap_or(0)) }
}
fn sourced<S: Source>(mut s: S) -> Option<u32> { S::next(&mut s).ok().flatten() }
fn iterated<I: Iterator<Item = u32>>(mut i: I) -> u32 {
    let mut n = 0;
    while let Some(x) = i.next() { n = n * 10 + x; }
    n
}
fn both<I: Source + Iterator<Item = u32>>(mut i: I) -> (Option<u32>, Option<u32>) {
    (Iterator::next(&mut i), Source::next(&mut i).unwrap_or(None))
}

fn iterators() {
    let v = || vec![1u32, 2];
    println!("{:?} {:?} {:?}", Pair { source: v().into_iter() }.first(), Pair { source: 0..2u32 }.first(), Pair { source: Down(4) }.first());
    println!("{:?} {:?} {:?}", v().into_iter().two(), (0..9u32).two(), Down(4).two());
    println!("{:?} {:?} {:?}", sourced(v().into_iter()), sourced(0..9u32), sourced(Down(4)));
    println!("{} {} {}", iterated(v().into_iter()), iterated(1..4u32), iterated(Down(4)));
    println!("{:?} {:?} {:?}", both(v().into_iter()), both(1..6u32), both(Down(4)));
    let mut out = v();
    out.extend(v().into_iter());
    out.extend(Down(2));
    out.splice(0..1, Down(3));
    println!("{out:?} {:?}", (0..2u32).flat_map(|i| vec![i, i]).chain(Down(1)).collect::<Vec<_>>());
    let mut down = Down(3);
    println!("{:?} {:?}", <Down as Iterator>::next(&mut down), <Down as Source>::next(&mut down));
    for x in &mut down { print!("{x} "); if x == 1 { break; } }
    for x in down { print!("{x} "); }
    for x in 0..2u32 { print!("{x} "); }
    for x in v() { print!("{x} "); }
    println!();
}

fn main() {
    collections();
    tokens();
    iterators();
}
