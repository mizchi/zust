// rayon's blanket impls: `IntoParallelRefIterator` (and its `&mut` twin) for any `I` whose reference converts, beside
// `IntoParallelIterator` for every `ParallelIterator`. Their `Item`s ask for each other's through ever more references.
use std::collections::BTreeMap;

pub trait ParallelIterator: Sized + Send {
    type Item: Send;
    fn count_items(self) -> usize;
}
pub trait IntoParallelIterator {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item: Send;
    fn into_par_iter(self) -> Self::Iter;
}
impl<T: ParallelIterator> IntoParallelIterator for T {
    type Iter = T;
    type Item = T::Item;
    fn into_par_iter(self) -> T { self }
}
pub trait IntoParallelRefIterator<'data> {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item: Send + 'data;
    fn par_iter(&'data self) -> Self::Iter;
}
impl<'data, I: 'data + ?Sized> IntoParallelRefIterator<'data> for I
where &'data I: IntoParallelIterator {
    type Iter = <&'data I as IntoParallelIterator>::Iter;
    type Item = <&'data I as IntoParallelIterator>::Item;
    fn par_iter(&'data self) -> Self::Iter { self.into_par_iter() }
}
pub trait IntoParallelRefMutIterator<'data> {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item: Send + 'data;
    fn par_iter_mut(&'data mut self) -> Self::Iter;
}
impl<'data, I: 'data + ?Sized> IntoParallelRefMutIterator<'data> for I
where &'data mut I: IntoParallelIterator {
    type Iter = <&'data mut I as IntoParallelIterator>::Iter;
    type Item = <&'data mut I as IntoParallelIterator>::Item;
    fn par_iter_mut(&'data mut self) -> Self::Iter { self.into_par_iter() }
}

pub struct VecIter<T> { items: Vec<T> }
impl<T: Send> ParallelIterator for VecIter<T> {
    type Item = T;
    fn count_items(self) -> usize { self.items.len() }
}
pub struct IterMut<'a, K, V> { inner: VecIter<(&'a K, &'a mut V)> }
impl<'a, K: Ord + Sync + 'a, V: Send + 'a> ParallelIterator for IterMut<'a, K, V> {
    type Item = (&'a K, &'a mut V);
    fn count_items(self) -> usize { self.inner.count_items() }
}
impl<'a, K: Ord + Sync, V: Send> IntoParallelIterator for &'a mut BTreeMap<K, V> {
    type Item = <&'a mut BTreeMap<K, V> as IntoIterator>::Item;
    type Iter = IterMut<'a, K, V>;
    fn into_par_iter(self) -> Self::Iter { IterMut { inner: VecIter { items: self.iter_mut().collect() } } }
}

fn main() {
    let mut m = BTreeMap::new();
    m.insert(1, "a".to_string());
    m.insert(2, "b".to_string());
    println!("{}", m.par_iter_mut().count_items());
    println!("{}", (&mut m).into_par_iter().count_items());
}
