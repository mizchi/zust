// A generic call whose value is boxed as a trait object: the object's bindings (its own, or those its trait's
// supertraits write) give the call's type parameters, as rustc's coercion does (syn's punctuated.rs
// `Box::new(NoDrop::new(iter::empty()))` as a `Box<NoDrop<dyn IterTrait<'a, T>>>`)
use std::iter;
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};

struct NoDrop<T: ?Sized>(ManuallyDrop<T>);
impl<T> NoDrop<T> {
    fn new(t: T) -> Self
    where
        T: TrivialDrop,
    {
        NoDrop(ManuallyDrop::new(t))
    }
}
impl<T: ?Sized> Deref for NoDrop<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T: ?Sized> DerefMut for NoDrop<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}
trait TrivialDrop {}
impl<T> TrivialDrop for iter::Empty<T> {}
impl<T> TrivialDrop for std::slice::Iter<'_, T> {}

trait IterTrait<'a, T: 'a>: Iterator<Item = &'a T> + DoubleEndedIterator + ExactSizeIterator {
    fn clone_box(&self) -> Box<NoDrop<dyn IterTrait<'a, T> + 'a>>;
}
impl<'a, T, I> IterTrait<'a, T> for I
where
    T: 'a,
    I: DoubleEndedIterator<Item = &'a T> + ExactSizeIterator<Item = &'a T> + Clone + TrivialDrop + 'a,
{
    fn clone_box(&self) -> Box<NoDrop<dyn IterTrait<'a, T> + 'a>> {
        Box::new(NoDrop::new(self.clone()))
    }
}

struct Iter<'a, T: 'a> {
    inner: Box<NoDrop<dyn IterTrait<'a, T> + 'a>>,
}
fn empty_iter<'a, T>() -> Iter<'a, T> {
    Iter { inner: Box::new(NoDrop::new(iter::empty())) }
}
fn of<'a, T>(v: &'a [T]) -> Iter<'a, T> {
    Iter { inner: Box::new(NoDrop::new(v.iter())) }
}

fn boxed() -> Box<dyn Iterator<Item = u8>> {
    Box::new(iter::empty())
}
fn boxed_ref<'a, T>() -> Box<dyn Iterator<Item = &'a T> + 'a> {
    Box::new(iter::empty())
}
fn boxed_opt<T: 'static>() -> Box<dyn Iterator<Item = Option<T>>> {
    Box::new(iter::empty())
}

fn exact<I: ExactSizeIterator>(i: I) -> usize {
    i.len()
}
fn exact_clone<'a, I: ExactSizeIterator<Item = &'a u8> + Clone>(i: I) -> usize {
    i.clone().len()
}
fn back<I: DoubleEndedIterator<Item = u8>>(mut i: I) -> Option<u8> {
    i.next_back()
}

fn main() {
    let e: Iter<u8> = empty_iter();
    let v = [1u8, 2, 3];
    let mut i = of(&v);
    println!("{} {:?} {}", e.inner.len(), i.inner.next(), i.inner.len());
    let (e2, mut i2) = (e.inner.clone_box(), i.inner.clone_box());
    println!("{} {:?} {:?}", e2.len(), i2.next_back(), i2.next());
    let (mut a, mut b, mut c) = (boxed(), boxed_ref::<u8>(), boxed_opt::<u8>());
    println!("{:?} {:?} {:?}", a.next(), b.next(), c.next());
    println!("{} {}", exact(iter::empty::<u8>()), exact_clone(iter::empty::<&u8>()));
    let mut x = iter::empty::<u8>();
    println!("{:?} {:?} {:?} {}", x.next_back(), back(iter::empty()), x.size_hint(), x.clone().count());
}
