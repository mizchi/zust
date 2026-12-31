// Values that a bound of a std trait gives or takes: an array for `I: IntoIterator`, a number's own `Output` beside an
// operator of the program's, boxes of one trait object with other lifetimes, and the branches of an `if` that meet at a
// box's value.
use std::borrow::Cow;
use std::iter::FromIterator;
use std::ops::{Add, Mul, Neg};
use std::rc::Rc;

struct Name(String);
struct Id(u8);
struct Loud(u8);
impl Drop for Loud {
    fn drop(&mut self) {
        print!("drop {} ", self.0);
    }
}

fn lengths<I: IntoIterator<Item = Name>>(names: I) -> usize {
    names.into_iter().map(|name| name.0.len()).sum()
}
fn first<I: IntoIterator<Item = Id>>(ids: I) -> u8 {
    let mut ids = ids.into_iter();
    ids.next().map_or(0, |id| id.0)
}
fn count<I: IntoIterator>(items: I) -> usize {
    let mut n = 0;
    items.into_iter().for_each(|_| n += 1);
    n
}
fn swallow<I>(items: I)
where
    I: IntoIterator<Item = Loud>,
{
    items.into_iter().for_each(drop);
}
struct Total(usize);
impl FromIterator<Name> for Total {
    fn from_iter<I: IntoIterator<Item = Name>>(names: I) -> Total {
        let mut n = 0;
        let mut names = IntoIterator::into_iter(names);
        while let Some(name) = names.next() {
            n += name.0.len();
        }
        Total(n)
    }
}
fn two_ids() -> [Id; 2] {
    [Id(4), Id(5)]
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct V(f32);
impl Mul<V> for f32 {
    type Output = V;
    fn mul(self, other: V) -> V {
        V(self * other.0)
    }
}
impl Mul for V {
    type Output = f32;
    fn mul(self, other: V) -> f32 {
        self.0 * other.0
    }
}
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, other: f32) -> V {
        V(self.0 * other)
    }
}
fn minus<T: Mul>(a: T, b: T) -> <T::Output as Neg>::Output
where
    T::Output: Neg,
{
    -(a * b)
}
fn dot<T>(a: &[T], b: &[T]) -> T::Output
where
    T: Copy + Mul,
    T::Output: Add<Output = T::Output> + Default,
{
    a.iter().zip(b).map(|(&x, &y)| x * y).fold(Default::default(), |a, b| a + b)
}
fn same_sum<T: Mul, U: Add<Output = T::Output>>(_: T, a: U, b: U) -> T::Output {
    a + b
}

trait Part<'a> {
    fn bytes(&self) -> &'a [u8];
}
struct Piece<'a>(&'a [u8]);
impl<'a> Part<'a> for Piece<'a> {
    fn bytes(&self) -> &'a [u8] {
        self.0
    }
}
fn part<'a>(all: &'a [u8], n: usize) -> Option<Box<dyn Part<'a> + 'a>> {
    if n > all.len() {
        return None;
    }
    Some(Box::new(Piece(&all[..n])))
}
fn parts(all: &[u8], ends: &[usize]) -> Option<usize> {
    let parts = ends.iter().map(|&n| part(all, n)).collect::<Option<Vec<Box<dyn Part<'_>>>>>()?;
    Some(parts.iter().map(|part| part.bytes().len()).sum())
}

struct List {
    value: u8,
    next: Option<Box<List>>,
}
fn second(list: &List) -> &List {
    if let Some(ref next) = list.next {
        next
    } else {
        list
    }
}
fn last(list: &List) -> u8 {
    let mut at = list;
    loop {
        let next = match at.next {
            Some(ref next) => next,
            None => at,
        };
        if next.next.is_none() {
            return next.value;
        }
        at = next;
    }
}
fn raise(first: &mut Box<u8>, other: &mut u8, boxed: bool) -> u8 {
    let place = if boxed { first } else { other };
    *place += 1;
    *place
}

#[derive(Clone, Debug)]
struct Level(u8);
impl Default for Level {
    fn default() -> Level {
        Level(7)
    }
}
fn made<T: Default>() -> T {
    T::default()
}

fn main() {
    let names = [Name("ab".to_string()), Name("cde".to_string())];
    println!("{} {}", lengths(names), lengths([Name("x".to_string())]));
    println!("{} {} {}", first([Id(3), Id(1)]), first(two_ids()), count([Id(1), Id(2), Id(3)]));
    swallow([Loud(1), Loud(2)]);
    println!();
    println!("{}", Total::from_iter([Name("abcd".to_string()), Name("e".to_string())]).0);

    println!("{:?} {:?}", minus(2.0f32, 3.0), minus(V(2.0), V(4.0)));
    println!("{:?} {:?}", dot(&[2.0f32, 1.0], &[3.0, 5.0]), dot(&[V(1.0)], &[V(7.0)]));
    println!("{:?} {:?}", same_sum(1.0f32, 2.0f32, 3.0), same_sum(V(1.0), 2.0f32, 4.0));

    println!("{:?} {:?}", parts(&[1, 2, 3], &[1, 3]), parts(&[1, 2, 3], &[1, 4]));

    let three = List { value: 3, next: None };
    let list = List { value: 1, next: Some(Box::new(List { value: 2, next: Some(Box::new(three)) })) };
    println!("{} {} {}", second(&list).value, last(&list), last(second(second(second(&list)))));
    println!("{} {}", raise(&mut Box::new(1), &mut 5, true), raise(&mut Box::new(1), &mut 5, false));

    println!("{:?} {:?} {:?}", made::<Cow<str>>(), made::<Cow<[u8]>>(), made::<Cow<Level>>());
    let (levels, text): (Rc<[Level]>, Rc<str>) = (Rc::default(), Rc::default());
    println!("{:?} {:?} {:?}", levels, text, None::<Cow<Level>>.unwrap_or_default());
}
