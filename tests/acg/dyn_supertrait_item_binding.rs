// A supertrait's method through the trait's object, `next` of `dyn IterTrait<'a, T>` with `trait IterTrait<'a, T>:
// Iterator<Item = &'a T>` (syn's punctuated.rs): `Self::Item` is the bound type, and `&ManuallyDrop<dyn Tr>` derefs
// to `&dyn Tr`
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};
#[repr(transparent)]
pub struct NoDrop<T: ?Sized>(ManuallyDrop<T>);
impl<T> NoDrop<T> {
    pub fn new(value: T) -> Self {
        NoDrop(ManuallyDrop::new(value))
    }
}
impl<T: ?Sized> Deref for NoDrop<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T: ?Sized> DerefMut for NoDrop<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
pub trait IterTrait<'a, T: 'a>: Iterator<Item = &'a T> {}
impl<'a, T: 'a, I: Iterator<Item = &'a T>> IterTrait<'a, T> for I {}
pub struct Iter<'a, T: 'a> {
    inner: Box<NoDrop<dyn IterTrait<'a, T> + 'a>>,
}
impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next()
    }
}
pub struct Punct<T> {
    inner: Vec<T>,
}
impl<T> Punct<T> {
    pub fn iter(&self) -> Iter<'_, T> {
        Iter { inner: Box::new(NoDrop::new(self.inner.iter())) }
    }
}
fn main() {
    let p = Punct { inner: vec![1u8, 2, 3] };
    let it = p.iter();
    let s: u32 = it.map(|x| *x as u32).sum();
    println!("{}", s);
}
