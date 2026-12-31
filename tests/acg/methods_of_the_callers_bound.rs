// In a generic fn a method on a parameter is the one of the impl its bound names, where the type it stands for has
// several impls of the trait: `B: RangeBounds<i64>` of a `RangeInclusive<&i64>`, `T: Conv<bool>` of a u8
use std::ops::{Bound, RangeBounds};
use std::fmt::Debug;
trait Conv<X> { fn conv(&self) -> X; fn both(&self, x: X) -> X; }
impl Conv<u64> for u8 { fn conv(&self) -> u64 { *self as u64 } fn both(&self, x: u64) -> u64 { x + 1 } }
impl Conv<bool> for u8 { fn conv(&self) -> bool { *self > 1 } fn both(&self, x: bool) -> bool { !x } }
impl Conv<u64> for [u8; 2] { fn conv(&self) -> u64 { self[0] as u64 } fn both(&self, x: u64) -> u64 { x + 2 } }
impl Conv<bool> for [u8; 2] { fn conv(&self) -> bool { self[0] > 1 } fn both(&self, x: bool) -> bool { !x } }
impl Conv<u64> for (u8, u8) { fn conv(&self) -> u64 { self.0 as u64 } fn both(&self, x: u64) -> u64 { x + 3 } }
impl Conv<bool> for (u8, u8) { fn conv(&self) -> bool { self.0 > 1 } fn both(&self, x: bool) -> bool { !x } }
struct W<T>(T);
impl<T: Copy> Conv<T> for W<T> { fn conv(&self) -> T { self.0 } fn both(&self, x: T) -> T { x } }
impl<T: Copy> Conv<Vec<T>> for W<T> { fn conv(&self) -> Vec<T> { vec![self.0] } fn both(&self, mut x: Vec<T>) -> Vec<T> { x.push(self.0); x } }
fn u<T: Conv<u64>>(t: T) -> Vec<u64> { let a = t.conv(); let b = t.both(a); let mut v = Vec::new(); v.push(a); v.push(b); v }
fn b<T: Conv<bool>>(t: T) -> Vec<bool> { let a = t.conv(); let b = t.both(a); let mut v = Vec::new(); v.push(a); v.push(b); v }
fn br<T: Conv<bool>>(t: &T) -> Option<bool> { let a = Some(t.conv()); match a { Some(x) => Some(!x), None => None } }
fn wv<T: Conv<Vec<u8>>>(t: T) -> usize { let a = t.conv(); let b = t.both(a.clone()); a.len() + b.len() }
fn ww<X, T>(t: T) -> Vec<X> where T: Conv<Vec<X>> { let mut a = t.conv(); let x = a.pop(); a.extend(x); a }
fn wx<X: Debug, T>(t: &T) -> String where W<T>: Conv<X>, T: Copy { let w = W(*t); let a = w.conv(); let s = format!("{:?}", a); s }
fn w2<X: Debug, T>(t: &T) -> String where W<T>: Conv<Vec<T>>, T: Copy + Debug { let w = W(*t); let a = w.conv(); let s = format!("{:?}{}", a, a.len()); s }
fn len<R: RangeBounds<usize>>(r: &R, n: usize) -> usize { let s = match r.start_bound() { Bound::Included(&s) => s, Bound::Excluded(&s) => s + 1, Bound::Unbounded => 0 }; let e = match r.end_bound() { Bound::Included(e) => *e + 1, Bound::Excluded(e) => *e, Bound::Unbounded => n }; e - s }
fn has<R: RangeBounds<u8>>(r: R, n: u8) -> bool { r.contains(&n) }
fn cl<R: RangeBounds<u8>>(r: R) -> Vec<bool> { let f = |n: u8| { let b = r.start_bound(); match b { Bound::Included(i) => *i <= n, _ => true } }; vec![f(0), f(9)] }
fn dynr(r: &dyn Conv<u64>) -> u64 { let a = r.conv(); a }
struct H<B> { b: B }
impl<B: RangeBounds<u8>> H<B> { fn lo(&self) -> Option<u8> { let l = match self.b.start_bound() { Bound::Included(i) => Some(*i), _ => None }; l } fn hi(&self) -> Bound<u8> { let h = self.b.end_bound(); h.cloned() } }
fn low<B: RangeBounds<i64>>(range: B, d: Bound<i64>) -> Bound<i64> { let l = match range.start_bound() { l @ Bound::Included(i) => l.cloned(), _ => d }; l }
fn low2<B: RangeBounds<i64>>(range: B, d: Bound<i64>) -> Bound<i64> { let l = if let Bound::Included(i) = range.start_bound() { Bound::Included(*i) } else { d }; l }
fn high<B: RangeBounds<i64>>(range: B) -> Bound<i64> { let l = range.end_bound().cloned(); l }
fn lows<B: RangeBounds<i64>>(range: B) -> Vec<i64> { let mut v = Vec::new(); if let Bound::Included(i) = range.start_bound() { v.push(*i); } v }
fn first<B: RangeBounds<i64>>(range: B) -> Option<i64> { let v = match range.start_bound() { Bound::Included(i) => Some(*i), Bound::Excluded(i) => i.checked_add(1), Bound::Unbounded => None }; v }
fn all<B: RangeBounds<i64>>(range: B) -> Vec<Bound<i64>> { vec![Bound::Unbounded, range.start_bound().cloned(), range.end_bound().cloned()] }
fn main() {
    println!("{:?} {:?} {:?}", u(2u8), u([2u8, 3]), u((2u8, 3u8)));
    println!("{:?} {:?} {:?}", b(2u8), b([2u8, 3]), b((2u8, 3u8)));
    println!("{:?} {:?} {:?}", br(&2u8), br(&[2u8, 3]), br(&(2u8, 3u8)));
    println!("{} {:?}", wv(W(3u8)), ww(W(4u8)));
    println!("{} {}", wx::<u8, u8>(&5), w2::<u8, u8>(&6));
    println!("{}", wx::<Vec<u8>, u8>(&5));
    println!("{} {} {} {}", len(&(1..3), 9), len(&(&1..&3), 9), len(&(&1..=&3), 9), len(&(..), 9));
    println!("{} {} {}", len(&(..&3), 9), len(&(&2..), 9), len(&(..=&3), 9));
    println!("{} {}", has(1..3, 3), has(&1..=&3, 3));
    println!("{:?} {:?}", cl(1..3), cl(&1..=&3));
    println!("{}", dynr(&7u8));
    println!("{:?} {:?} {:?} {:?}", H { b: &1..&4 }.lo(), H { b: &1..&4 }.hi(), H { b: 1..4 }.lo(), H { b: &1..=&4 }.hi());
    let r = 1i64..=5;
    println!("{:?} {:?} {:?} {:?} {:?} {:?}", low(r.start()..=r.end(), Bound::Unbounded), low2(r.start()..=r.end(), Bound::Unbounded), high(r.start()..=r.end()), lows(r.start()..=r.end()), first(r.start()..=r.end()), all(r.start()..=r.end()));
    println!("{:?} {:?} {:?}", low(r.start()..r.end(), Bound::Unbounded), high(..r.end()), all(r.start()..));
    println!("{:?} {:?}", low((Bound::Included(&1), Bound::Unbounded), Bound::Unbounded), all((Bound::Included(&1), Bound::Excluded(&2))));
}
