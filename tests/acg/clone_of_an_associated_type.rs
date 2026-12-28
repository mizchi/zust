// `x.clone()` of a value whose written type is an associated type (`x: I::Item` with `I::Item: Clone`) is that value,
// also where the instance's type is a reference: `&&T`'s clone is `&&T`, not the `&T` or the T behind it. std's
// `Cloned`, whose items are the `&T` of an unnamed bound in the prelude, still gives the T.
use std::fmt::Debug;

// (an impl for references that does more than forward: the written types of a generic body's values are followed)
trait Size {
    fn size(&self) -> usize;
}

impl Size for u8 {
    fn size(&self) -> usize {
        *self as usize
    }
}

impl<T: Size> Size for &T {
    fn size(&self) -> usize {
        (**self).size() + 100
    }
}

impl<T: Size, U> Size for (T, U) {
    fn size(&self) -> usize {
        self.0.size()
    }
}

// criterion's violin plot
fn violin(all: &[&(&u8, Vec<f64>)]) -> usize {
    let curves = all.iter().rev().cloned().collect::<Vec<_>>();
    let curves: &[&(&u8, Vec<f64>)] = &curves;
    curves.iter().map(|x| x.size()).sum()
}

trait Walk {
    type Item;
    fn step(&mut self) -> Option<Self::Item>;
}

struct Steps<'a, T>(&'a [T], usize);

impl<'a, T> Walk for Steps<'a, T> {
    type Item = &'a T;
    fn step(&mut self) -> Option<&'a T> {
        self.1 += 1;
        self.0.get(self.1 - 1)
    }
}

impl Walk for u8 {
    type Item = u8;
    fn step(&mut self) -> Option<u8> {
        Some(*self)
    }
}

fn stepped<W: Walk>(mut walk: W) -> Option<W::Item>
where
    W::Item: Clone,
{
    match walk.step() {
        Some(x) => Some(x.clone()),
        None => None,
    }
}

fn first<I: Iterator>(mut items: I) -> Option<I::Item>
where
    I::Item: Clone,
{
    match items.next() {
        Some(x) => Some(x.clone()),
        None => None,
    }
}

fn first_let<I: Iterator>(mut items: I) -> Option<I::Item>
where
    I::Item: Clone,
{
    let x = items.next()?;
    let y = x.clone();
    Some(y)
}

// (a bound that names the item: the T behind it)
fn first_of<'a, I: Iterator<Item = &'a T>, T: Clone + 'a>(mut items: I) -> Option<T> {
    match items.next() {
        Some(x) => Some(x.clone()),
        None => None,
    }
}

fn twice<I: Iterator>(items: I) -> Vec<I::Item>
where
    I::Item: Clone,
{
    let mut out = vec![];
    for x in items {
        out.push(x.clone());
        out.push(x);
    }
    let last = &out[1];
    let last = last.clone();
    out.push(last);
    out
}

fn show<T: Debug>(value: T) {
    println!("{} {value:?}", std::any::type_name::<T>());
}

fn main() {
    println!("{}", violin(&[&(&3, vec![1.0])]));
    let values = vec![(1u8, "a")];
    let refs: Vec<&(u8, &str)> = values.iter().collect();
    show(stepped(Steps(&refs, 0)));
    show(stepped(Steps(&values, 0)));
    show(stepped(7u8));
    show(first(refs.iter()));
    show(first(values.iter()));
    show(first_let(refs.iter()));
    show(first_let(values.iter()));
    show(first_of(refs.iter()));
    show(first_of(values.iter()));
    show(twice(refs.iter()));
    show(twice(values.iter()));
    show(refs.iter().cloned().collect::<Vec<_>>());
}
