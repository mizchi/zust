trait Homogeneous: Group {}
impl<A: Group> Homogeneous for A {}
trait Group {
    type Part;
    fn read<I: Iterator<Item = Self::Part>>(it: &mut I) -> Option<Self>
    where
        Self: Sized;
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
impl<I, T> Iterator for Groups<I, T>
where
    I: Iterator<Item = T::Part>,
    T: Homogeneous,
{
    type Item = T;
    fn next(&mut self) -> Option<T> {
        T::read(&mut self.it)
    }
}
trait GroupIter: Iterator {
    fn groups<T>(self) -> Groups<Self, T>
    where
        Self: Sized + Iterator<Item = T::Part>,
        T: Homogeneous,
    {
        Groups {
            it: self,
            marker: None,
        }
    }
}
impl<I: Iterator> GroupIter for I {}
use std::ops::BitOr;
#[derive(Clone, Copy)]
struct V(u32);
struct Start(V);
enum Relation {
    Less,
}
impl BitOr<Relation> for V {
    type Output = Start;
    fn bitor(self, _: Relation) -> Start {
        Start(self)
    }
}
impl BitOr<f64> for Start {
    type Output = u32;
    fn bitor(self, _: f64) -> u32 {
        0
    }
}
impl BitOr<V> for Start {
    type Output = u32;
    fn bitor(self, rhs: V) -> u32 {
        self.0.0 + rhs.0
    }
}
fn check(vs: &[V]) {
    for (&a, &b) in vs.iter().skip(1).groups() {
        println!("{}", a | Relation::Less | b);
    }
}
fn main() {
    check(&[V(1), V(2), V(3)]);
    let data = [1u32, 2, 3, 4];
    for (&a, &b) in data.iter().skip(1).groups() {
        println!("{}", a + b);
    }
    let xs: Vec<_> = data.iter().skip(1).groups().map(|(a, b)| *a + *b).collect();
    println!("{:?}", xs);
}
