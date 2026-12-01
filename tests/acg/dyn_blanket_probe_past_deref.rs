// A `Box<NoDrop<dyn IterTrait>>` (syn's punctuated.rs): `clone_box` through the deref past the blanket impl whose bounds
// NoDrop does not meet, a supertrait's `next_back` through the object, its generic `position` / `any` left out of
// the vtable, the option iterator's `len` / `next_back` / `clone`, and quote's `RepToTokensExt::next` (a blanket impl
// for `T: ToTokens`, whose only other blanket impls are for references) not NoDrop's
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};
use std::option;
use std::slice;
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
trait IterTrait<'a, T: 'a>: Iterator<Item = &'a T> + DoubleEndedIterator + ExactSizeIterator {
    fn clone_box(&self) -> Box<NoDrop<dyn IterTrait<'a, T> + 'a>>;
}
struct PrivateIter<'a, T: 'a, P: 'a> {
    inner: slice::Iter<'a, (T, P)>,
    last: option::IntoIter<&'a T>,
}
impl<'a, T, P> Clone for PrivateIter<'a, T, P> {
    fn clone(&self) -> Self {
        PrivateIter { inner: self.inner.clone(), last: self.last.clone() }
    }
}
impl<'a, T, P> Iterator for PrivateIter<'a, T, P> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|pair| &pair.0).or_else(|| self.last.next())
    }
}
impl<'a, T, P> DoubleEndedIterator for PrivateIter<'a, T, P> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.last.next().or_else(|| self.inner.next_back().map(|pair| &pair.0))
    }
}
impl<'a, T, P> ExactSizeIterator for PrivateIter<'a, T, P> {
    fn len(&self) -> usize {
        self.inner.len() + self.last.len()
    }
}
impl<'a, T, I> IterTrait<'a, T> for I
where
    T: 'a,
    I: DoubleEndedIterator<Item = &'a T> + ExactSizeIterator<Item = &'a T> + Clone + 'a,
{
    fn clone_box(&self) -> Box<NoDrop<dyn IterTrait<'a, T> + 'a>> {
        Box::new(NoDrop::new(self.clone()))
    }
}
pub struct PIter<'a, T: 'a> {
    inner: Box<NoDrop<dyn IterTrait<'a, T> + 'a>>,
}
impl<'a, T> Iterator for PIter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next()
    }
}
impl<'a, T> DoubleEndedIterator for PIter<'a, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.inner.next_back()
    }
}
impl<'a, T> ExactSizeIterator for PIter<'a, T> {
    fn len(&self) -> usize {
        self.inner.len()
    }
}
impl<'a, T> Clone for PIter<'a, T> {
    fn clone(&self) -> Self {
        PIter { inner: self.inner.clone_box() }
    }
}
pub struct Punctuated<T, P> {
    inner: Vec<(T, P)>,
    last: Option<Box<T>>,
}
impl<T, P> Punctuated<T, P> {
    pub fn iter(&self) -> PIter<'_, T> {
        PIter { inner: Box::new(NoDrop::new(PrivateIter { inner: self.inner.iter(), last: self.last.as_ref().map(Box::as_ref).into_iter() })) }
    }
}
pub trait ToTokens {
    fn to_tokens(&self, out: &mut String);
}
impl<T: ?Sized + ToTokens> ToTokens for &T {
    fn to_tokens(&self, out: &mut String) {
        (**self).to_tokens(out)
    }
}
impl<T: ?Sized + ToTokens> ToTokens for Box<T> {
    fn to_tokens(&self, out: &mut String) {
        (**self).to_tokens(out)
    }
}
impl<T: ToTokens> ToTokens for Option<T> {
    fn to_tokens(&self, out: &mut String) {
        if let Some(t) = self {
            t.to_tokens(out)
        }
    }
}
impl ToTokens for u8 {
    fn to_tokens(&self, out: &mut String) {
        out.push_str(&self.to_string())
    }
}
pub trait RepToTokensExt {
    fn next(&self) -> Option<&Self> {
        Some(self)
    }
}
impl<T: ToTokens + ?Sized> RepToTokensExt for T {}
fn main() {
    let mut out = String::new();
    7u8.next().unwrap().to_tokens(&mut out);
    println!("{}", out);
    let p = Punctuated { inner: vec![(1u8, ','), (2, ',')], last: Some(Box::new(3u8)) };
    let it = p.iter();
    let c = it.clone();
    let any3 = p.iter().any(|x| *x == 3);
    let pos = p.iter().position(|x| *x == 2);
    let fw: Vec<u8> = it.copied().collect();
    let bw: Vec<u8> = c.rev().copied().collect();
    println!("{:?} {:?} {} {} {:?}", fw, bw, p.iter().len(), any3, pos);
    let v = vec![1u8, 5, 7];
    println!("{} {:?}", v.iter().any(|x| *x == 5), v.iter().position(|x| *x == 7));
}
