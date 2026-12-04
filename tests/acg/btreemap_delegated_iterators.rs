use std::collections::{btree_map, BTreeMap};
use std::iter::FusedIterator;

pub struct Map {
    map: BTreeMap<String, u32>,
}

macro_rules! delegate_iterator {
    (($name:ident $($generics:tt)*) => $item:ty) => {
        impl $($generics)* Iterator for $name $($generics)* {
            type Item = $item;
            #[inline]
            fn next(&mut self) -> Option<Self::Item> {
                self.iter.next()
            }
            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                self.iter.size_hint()
            }
        }

        impl $($generics)* DoubleEndedIterator for $name $($generics)* {
            #[inline]
            fn next_back(&mut self) -> Option<Self::Item> {
                self.iter.next_back()
            }
        }

        impl $($generics)* ExactSizeIterator for $name $($generics)* {
            #[inline]
            fn len(&self) -> usize {
                self.iter.len()
            }
        }

        impl $($generics)* FusedIterator for $name $($generics)* {}
    }
}

impl<'a> IntoIterator for &'a Map {
    type Item = (&'a String, &'a u32);
    type IntoIter = Iter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        Iter { iter: self.map.iter() }
    }
}
pub struct Iter<'a> {
    iter: btree_map::Iter<'a, String, u32>,
}
delegate_iterator!((Iter<'a>) => (&'a String, &'a u32));

impl<'a> IntoIterator for &'a mut Map {
    type Item = (&'a String, &'a mut u32);
    type IntoIter = IterMut<'a>;
    fn into_iter(self) -> Self::IntoIter {
        IterMut { iter: self.map.iter_mut() }
    }
}
pub struct IterMut<'a> {
    iter: btree_map::IterMut<'a, String, u32>,
}
delegate_iterator!((IterMut<'a>) => (&'a String, &'a mut u32));

impl IntoIterator for Map {
    type Item = (String, u32);
    type IntoIter = IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        IntoIter { iter: self.map.into_iter() }
    }
}
pub struct IntoIter {
    iter: btree_map::IntoIter<String, u32>,
}
delegate_iterator!((IntoIter) => (String, u32));

pub struct Keys<'a> {
    iter: btree_map::Keys<'a, String, u32>,
}
delegate_iterator!((Keys<'a>) => &'a String);
pub struct Values<'a> {
    iter: btree_map::Values<'a, String, u32>,
}
delegate_iterator!((Values<'a>) => &'a u32);
pub struct ValuesMut<'a> {
    iter: btree_map::ValuesMut<'a, String, u32>,
}
delegate_iterator!((ValuesMut<'a>) => &'a mut u32);
pub struct IntoValues {
    iter: btree_map::IntoValues<String, u32>,
}
delegate_iterator!((IntoValues) => u32);
pub struct IntoKeys {
    iter: btree_map::IntoKeys<String, u32>,
}
delegate_iterator!((IntoKeys) => String);

impl Map {
    fn keys(&self) -> Keys<'_> { Keys { iter: self.map.keys() } }
    fn values(&self) -> Values<'_> { Values { iter: self.map.values() } }
    fn values_mut(&mut self) -> ValuesMut<'_> { ValuesMut { iter: self.map.values_mut() } }
    fn into_values(self) -> IntoValues { IntoValues { iter: self.map.into_values() } }
    fn into_keys(self) -> IntoKeys { IntoKeys { iter: self.map.into_keys() } }
}

fn mk() -> Map {
    let mut map = BTreeMap::new();
    for (i, k) in ["a", "b", "c", "d"].iter().enumerate() {
        map.insert(k.to_string(), i as u32 * 10);
    }
    Map { map }
}

fn main() {
    let mut m = mk();
    let mut it = (&m).into_iter();
    println!("{} {:?} {:?} {}", it.len(), it.next(), it.next_back(), it.len());
    println!("{:?}", it.size_hint());
    {
        let mut it = (&mut m).into_iter();
        println!("{}", it.len());
        if let Some((_, v)) = it.next_back() { *v += 1; }
        if let Some((_, v)) = it.next() { *v += 2; }
        println!("{} {:?}", it.len(), it.rev().map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>());
    }
    let mut k = m.keys();
    println!("{} {:?} {:?} {}", k.len(), k.next_back(), k.next(), k.len());
    let mut v = m.values();
    println!("{} {:?} {:?} {}", v.len(), v.next_back(), v.next(), v.len());
    {
        let mut v = m.values_mut();
        println!("{}", v.len());
        if let Some(x) = v.next_back() { *x += 100; }
        println!("{} {:?}", v.len(), v.rev().map(|x| *x).collect::<Vec<_>>());
    }
    let mut it = m.into_iter();
    println!("{} {:?} {:?} {}", it.len(), it.next_back(), it.next(), it.len());
    println!("{:?}", it.rev().collect::<Vec<_>>());
    let mut v = mk().into_values();
    println!("{} {:?} {:?} {}", v.len(), v.next_back(), v.next(), v.len());
    let mut k = mk().into_keys();
    println!("{} {:?} {:?} {}", k.len(), k.next_back(), k.next(), k.len());
}
