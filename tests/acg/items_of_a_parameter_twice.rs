// The item of an iterator that a bound gives, `Self: Iterator<Item = T::Part>` with `impl<A> Group for (A, A)`: both
// parts of the tuple are of one type, which an operator on the first of them asks before anything else names it.
use std::ops::{BitOr, Shl};

trait Group: Sized {
    type Part;
    fn read<I: Iterator<Item = Self::Part>>(it: &mut I) -> Option<Self>;
}
impl<A> Group for (A, A) {
    type Part = A;
    fn read<I: Iterator<Item = A>>(it: &mut I) -> Option<Self> {
        Some((it.next()?, it.next()?))
    }
}
struct Groups<I, T> {
    it: I,
    marker: Option<T>,
}
impl<I: Iterator<Item = T::Part>, T: Group> Iterator for Groups<I, T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        T::read(&mut self.it)
    }
}
trait GroupIter: Iterator + Sized {
    fn groups<T: Group>(self) -> Groups<Self, T>
    where
        Self: Iterator<Item = T::Part>,
    {
        Groups { it: self, marker: None }
    }
}
impl<I: Iterator> GroupIter for I {}

#[derive(Clone, Copy)]
struct V(u32);
struct Start(V);
enum Rel {
    Less,
}
impl BitOr<Rel> for V {
    type Output = Start;
    fn bitor(self, _: Rel) -> Start {
        Start(self)
    }
}
impl BitOr<V> for Start {
    type Output = u32;
    fn bitor(self, rhs: V) -> u32 {
        (self.0).0 * 10 + rhs.0
    }
}
impl Shl<Rel> for V {
    type Output = u32;
    fn shl(self, _: Rel) -> u32 {
        self.0 << 4
    }
}

fn adapter(vs: &[V]) -> u32 {
    let mut n = 0;
    for (&a, &b) in vs.iter().groups() {
        n += a | Rel::Less | b;
    }
    n
}
fn binding(vs: &[V]) -> u32 {
    let g = vs.iter().skip(1).groups();
    let mut n = 0;
    for (&a, &b) in g {
        n += a | Rel::Less | b;
    }
    n
}
fn path(vs: &[V]) -> u32 {
    let mut n = 0;
    for (&a, _) in GroupIter::groups(vs.iter()) {
        let q = a | Rel::Less;
        n += (q.0).0;
    }
    n
}
fn step(vs: &[V]) -> u32 {
    let mut g = vs.iter().groups();
    match g.next() {
        Some((&a, &b)) => (a | Rel::Less | b) + (b << Rel::Less),
        None => 0,
    }
}

fn main() {
    let vs = [V(1), V(2), V(3), V(4), V(5)];
    println!("{} {} {} {}", adapter(&vs), binding(&vs), path(&vs), step(&vs));
}
