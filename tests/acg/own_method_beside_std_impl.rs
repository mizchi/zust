// calls that are the type's own method, or a derive's, beside std's trait's or a trait's default one of the name
#![allow(warnings)]
mod in1 {
#[derive(Debug, Clone, PartialEq, PartialOrd)] struct W(i32);
impl W { fn next(&mut self) -> u8 { self.0 += 10; 9 } fn index(&self, i: usize) -> u8 { i as u8 } fn deref(&self) -> u8 { 3 } fn neg(self) -> u8 { 4 }
 fn into_iter(self) -> u8 { 5 } fn hash(&self) -> u8 { 6 } fn drop(&self) -> u8 { 7 } fn eq(&self, o: &W) -> u8 { 8 } fn default() -> u8 { 1 } fn from(x: i32) -> u8 { x as u8 } fn as_ref(&self) -> u8 { 2 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { self.0 += 1; if self.0 < 5 { Some(self.0) } else { None } } }
impl std::ops::Index<usize> for W { type Output = i32; fn index(&self, _: usize) -> &i32 { &self.0 } }
impl std::ops::Neg for W { type Output = i32; fn neg(self) -> i32 { -self.0 } }
impl Default for W { fn default() -> W { W(0) } }
impl From<i32> for W { fn from(x: i32) -> W { W(x) } }
impl AsRef<i32> for W { fn as_ref(&self) -> &i32 { &self.0 } }
impl Drop for V { fn drop(&mut self) { println!("drop V"); } }
struct V; impl V { fn drop(&self) -> u8 { 7 } }
fn ar<T: AsRef<i32>>(t: T) -> i32 { *t.as_ref() }
pub fn main() {
    let mut w = W(1);
    println!("{} {} {} {} {}", w.next(), w.index(4), w.deref(), w.clone().neg(), w.clone().into_iter());
    println!("{} {} {} {} {}", w.hash(), w.drop(), W::default(), W::from(7), w.as_ref());
    println!("{} {} {:?} {:?} {}", w[0], -w.clone(), <W as Default>::default(), <W as From<i32>>::from(3), ar(w.clone()));
    let x: W = Default::default(); let y: W = 2.into(); println!("{x:?} {y:?} {:?}", y.clone().collect::<Vec<_>>());
    for i in y { print!("{i} "); }
    println!("{}", w == W(11)); let v = V; println!("{}", v.drop());
}
}
mod in2 {
#[derive(Debug, Clone, PartialEq, PartialOrd)] struct W(i32);
impl W { fn into_iter(self) -> u8 { 5 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { None } }
pub fn main() { let w = W(1); println!("{}", w.clone().into_iter()); println!("{}", w.into_iter()); }
}
mod in3 {
#[derive(Debug, Clone, PartialEq, PartialOrd)] struct W(i32);
impl W { fn next(&mut self) -> u8 { 5 } fn count(self) -> u8 { 6 } fn map(self, x: i32) -> u8 { 7 } fn sum(self) -> u8 { 8 } fn rev(self) -> u8 { 9 } fn size_hint(&self) -> u8 { 1 } fn nth(&mut self, i: usize) -> u8 { 2 } fn by_ref(&mut self) -> u8 { 3 } fn collect(self) -> u8 { 4 } fn fold(self, i: u8) -> u8 { i } fn last(self) -> u8 { 10 } fn enumerate(self) -> u8 { 11 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { None } }
pub fn main() { let mut w = W(1); println!("{} {} {} {} {}", w.next(), w.clone().count(), w.clone().map(3), w.clone().sum(), w.clone().rev());
 println!("{} {} {} {} {} {} {}", w.size_hint(), w.nth(0), w.by_ref(), w.clone().collect(), w.clone().fold(3), w.clone().last(), w.clone().enumerate()); }
}
mod in4 {
#[derive(Debug, Clone, PartialEq, PartialOrd)] struct W(i32);
impl W { fn neg(self) -> u8 { 4 } fn deref(&self) -> u8 { 3 } fn as_ref(&self) -> u8 { 2 } fn hash(&self) -> u8 { 6 } fn drop(&self) -> u8 { 7 } fn ne(&self, o: &W) -> u8 { 8 } fn lt(&self, o: &W) -> u8 { 9 } }
impl std::ops::Neg for W { type Output = i32; fn neg(self) -> i32 { -self.0 } }
pub fn main() { let mut w = W(1); println!("{} {} {} {} {} {} {}", w.clone().neg(), w.deref(), w.as_ref(), w.hash(), w.drop(), w.ne(&W(1)), w.lt(&W(0))); println!("{} {} {}", -w.clone(), w < W(3), w != W(0)); }
}
mod al1 {
use std::ops::Add as Plus; use std::iter::Iterator as It; use std::convert::From as Fr; use std::ops as o;
#[derive(Debug, Clone, Copy)] struct W(i32);
impl W { fn add(self, x: W) -> u8 { 1 } fn next(&mut self) -> u8 { 2 } fn from(x: u8) -> u8 { x } fn mul(self, k: i32) -> u8 { 3 } }
impl Plus for W { type Output = W; fn add(self, x: W) -> W { W(self.0 + x.0) } }
impl It for W { type Item = i32; fn next(&mut self) -> Option<i32> { self.0 -= 1; if self.0 > 0 { Some(self.0) } else { None } } }
impl Fr<u8> for W { fn from(x: u8) -> W { W(x as i32) } }
impl o::Mul<i32> for W { type Output = W; fn mul(self, k: i32) -> W { W(self.0 * k) } }
pub fn main() {
    let w = W(3); println!("{:?} {:?} {}", w + w, Plus::add(w, w), w.add(w));
    for i in w { print!("{i} "); } println!("{}", w.sum::<i32>());
    let mut z = w; println!("{} {:?} {:?}", z.next(), It::next(&mut z), <W as It>::next(&mut z));
    let q: W = 4u8.into(); println!("{q:?} {} {:?}", W::from(4), <W as Fr<u8>>::from(4));
    println!("{:?} {} {:?}", w * 2, w.mul(2), o::Mul::mul(w, 2));
}
}
mod bl1 {
trait Src { fn get(&mut self) -> Option<i32>; }
#[derive(Clone, Debug)] struct W(i32);
impl Src for W { fn get(&mut self) -> Option<i32> { self.0 += 1; if self.0 < 4 { Some(self.0) } else { None } } }
trait Same { fn next(&mut self) -> u8 { 77 } fn eq(&self, _: &Self) -> u8 { 5 } fn clone(&self) -> u8 { 6 } fn fmt(&self) -> u8 { 7 } }
impl<T: Src> Same for T {}
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { self.get() } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "w{}", self.0) } }
pub fn main() {
    let w = W(0); let v = vec![W(1), W(2)];
    println!("{} {} {:?}", w, w == W(0), v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    println!("{} {:?}", v == v, v.contains(&W(2)));
    println!("{}", Same::next(&mut W(3)));
    println!("{:?}", v[0].clone_it());
    for x in w { print!("{x} "); } println!();
    println!("{:?}", [W(5), W(6)].to_vec());
}
trait C2 { fn clone_it(&self) -> W; } impl C2 for W { fn clone_it(&self) -> W { Clone::clone(self) } }
}
mod bl2 {
trait Src { fn get(&self) -> i32; }
#[derive(Clone, Debug)] struct W(i32);
impl Src for W { fn get(&self) -> i32 { self.0 } }
trait Same { fn clone(&self) -> u8 { 6 } }
impl<T: Src> Same for T {}
trait C2 { fn c(&self) -> W; } impl C2 for W { fn c(&self) -> W { Clone::clone(self) } }
pub fn main() { println!("{:?} {:?} {}", W(3).c(), <W as Clone>::clone(&W(4)), Same::clone(&W(1))); }
}
mod bl4 {
trait Src { fn get(&self) -> i32; }
#[derive(Clone, Debug, PartialEq, PartialOrd, Default, Hash)] struct W(i32);
impl Src for W { fn get(&self) -> i32 { self.0 } }
trait Same { fn eq(&self, o: &Self) -> u8 { 6 } fn partial_cmp(&self, o: &Self) -> u8 { 7 } fn default() -> u8 { 8 } fn fmt(&self) -> u8 { 11 } }
impl<T: Src> Same for T {}
impl From<W> for i32 { fn from(w: W) -> i32 { w.0 } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "w{}", self.0) } }
pub fn main() { let w = W(3); println!("{} {} {:?}", PartialEq::eq(&w, &W(3)), w == W(3), PartialOrd::partial_cmp(&w, &W(4))); println!("{:?} {:?}", <W as Default>::default(), <W as Default>::default() < w);
 println!("{} {}", ToString::to_string(&w), format!("{w}")); println!("{}", Same::eq(&w, &w)); }
}
mod cg1 {
trait Mk {} impl Mk for W {} struct W;
mod o { pub trait Other: Sized { fn clone(&self) -> u8 { 9 } } }
impl<T: Mk> o::Other for T {}
#[derive(Clone)] struct S { a: i32 }
pub fn main() { let s = S { a: 1 }; let t = s.clone(); println!("{}", t.a); }
}
mod cg2 {
trait Mk {} impl Mk for W {} struct W;
mod o { pub trait Other: Sized { fn eq(&self, x: &Self) -> u8 { 9 } fn clone_it(&self) -> u8 { 9 } } }
impl<T: Mk> o::Other for T {}
#[derive(PartialEq)] struct S { a: i32 }
pub fn main() { let s = S { a: 1 }; println!("{}", s.eq(&S { a: 1 })); println!("{}", s == S { a: 2 }); }
}
mod dr1 {
struct V; impl V { fn drop(&self) -> u8 { 7 } } impl Drop for V { fn drop(&mut self) { println!("drop V"); } }
struct U; impl U { fn drop(&mut self) -> u8 { 8 } } impl Drop for U { fn drop(&mut self) { println!("drop U"); } }
struct X(i32); impl X { fn drop(self) -> i32 { let n = self.0; std::mem::forget(self); n } } impl Drop for X { fn drop(&mut self) { println!("drop X"); } }
trait T { fn drop(&self) -> u8 { 9 } } struct Y; impl T for Y {} impl Drop for Y { fn drop(&mut self) { println!("drop Y"); } }
pub fn main() { let v = V; println!("{}", v.drop()); let mut u = U; println!("{}", u.drop()); println!("{}", X(3).drop()); let y = Y; println!("{}", y.drop()); println!("{}", (&v).drop()); }
}
mod gn1 {
use std::ops::{Index, IndexMut, Deref, DerefMut}; use std::fmt;
#[derive(Clone, Default)] struct M<T> { v: Vec<T>, n: usize }
impl<T: Clone> M<T> { fn index(&self, i: usize) -> T { self.v[i].clone() } fn index_mut(&mut self, i: usize) -> usize { self.n += i; self.n } fn deref(&self) -> usize { self.n } fn deref_mut(&mut self) -> usize { 0 } fn iter(&self) -> std::slice::Iter<'_, T> { self.v.iter() } fn extend(&mut self, x: T) { self.v.push(x) } fn from_iter(x: T) -> M<T> { M { v: vec![x], n: 1 } } fn fmt(&self) -> usize { 11 } fn into_iter(&self) -> usize { 12 } }
impl<T> Index<usize> for M<T> { type Output = T; fn index(&self, i: usize) -> &T { &self.v[i] } }
impl<T> IndexMut<usize> for M<T> { fn index_mut(&mut self, i: usize) -> &mut T { &mut self.v[i] } }
impl<T> Deref for M<T> { type Target = Vec<T>; fn deref(&self) -> &Vec<T> { &self.v } }
impl<T> DerefMut for M<T> { fn deref_mut(&mut self) -> &mut Vec<T> { &mut self.v } }
impl<T> Extend<T> for M<T> { fn extend<I: IntoIterator<Item = T>>(&mut self, i: I) { for x in i { self.v.push(x); } } }
impl<T> FromIterator<T> for M<T> { fn from_iter<I: IntoIterator<Item = T>>(i: I) -> Self { M { v: i.into_iter().collect(), n: 0 } } }
impl<T> IntoIterator for M<T> { type Item = T; type IntoIter = std::vec::IntoIter<T>; fn into_iter(self) -> Self::IntoIter { self.v.into_iter() } }
impl<'a, T> IntoIterator for &'a M<T> { type Item = &'a T; type IntoIter = std::slice::Iter<'a, T>; fn into_iter(self) -> Self::IntoIter { self.v.iter() } }
impl<T: fmt::Debug> fmt::Debug for M<T> { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.debug_list().entries(self.v.iter()).finish() } }
fn sum<T: Copy + Into<i64>>(m: &M<T>) -> i64 { let mut s = 0; for x in m { s += (*x).into(); } s + m[0].into() }
pub fn main() {
    let mut m: M<i32> = (1..4).collect(); m[0] = 7; m[1] += 2; m.push(9); m.sort();
    println!("{:?} {} {} {}", m, m.len(), m.index(1), m[1]); println!("{} {} {:?}", m.index_mut(3), m.deref(), m.clone().into_iter().next());
    Extend::extend(&mut m, vec![5, 6]); m.extend(8); println!("{:?} {}", m, sum(&m)); println!("{}", m.fmt());
    let k = M::from_iter(3); println!("{k:?} {:?}", <M<_> as FromIterator<_>>::from_iter([1, 2]));
    let (a, b): (Vec<i32>, Vec<i32>) = m.iter().partition(|x| **x > 5); println!("{a:?}{b:?}"); for x in m { print!("{x} "); }
}
}
mod lp1 {
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] struct W(i32);
impl W { fn index(&self) -> u8 { 1 } fn add(&self) -> u8 { 2 } fn cmp(&self) -> u8 { 3 } fn partial_cmp(&self) -> u8 { 4 } fn hash(&self) -> u8 { 5 } fn borrow(&self) -> u8 { 6 } fn to_owned(&self) -> u8 { 7 } fn try_from(x: i32) -> u8 { 8 } fn from_str(x: &str) -> u8 { 9 } }
impl std::ops::Index<i32> for W { type Output = i32; fn index(&self, i: i32) -> &i32 { &self.0 } }
impl core::ops::Add<i32> for W { type Output = i32; fn add(self, i: i32) -> i32 { self.0 + i } }
impl core::cmp::PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<core::cmp::Ordering> { Some(core::cmp::Ord::cmp(self, o)) } }
impl core::cmp::Ord for W { fn cmp(&self, o: &W) -> core::cmp::Ordering { o.0.cmp(&self.0) } }
impl TryFrom<i64> for W { type Error = (); fn try_from(x: i64) -> Result<W, ()> { if x < 9 { Ok(W(x as i32)) } else { Err(()) } } }
impl std::str::FromStr for W { type Err = std::num::ParseIntError; fn from_str(s: &str) -> Result<W, Self::Err> { Ok(W(s.parse()?)) } }
pub fn main() {
    let w = W(4); println!("{} {} {}", *std::ops::Index::index(&w, 0), core::ops::Add::add(w, 2), ::std::ops::Add::add(w, 3));
    println!("{:?} {:?} {}", w.partial_cmp(), std::cmp::PartialOrd::partial_cmp(&w, &W(9)), w > W(5));
    println!("{:?} {:?} {:?}", std::cmp::max(w, W(1)), std::cmp::Ord::min(w, W(1)), [w, W(8), W(2)].iter().max());
    let r: Result<W, ()> = 5i64.try_into(); println!("{r:?} {:?} {:?} {}", <W as TryFrom<i64>>::try_from(10), "12".parse::<W>(), W::from_str(""));
    let mut v = vec![w, W(8), W(2)]; v.sort(); println!("{v:?} {}", W::try_from(3)); v.sort_by(|a, b| b.cmp2(a)); println!("{v:?}");
    let mut s = std::collections::BTreeSet::new(); s.extend(v.iter().copied()); println!("{s:?} {:?}", s.first()); let mut h = std::collections::HashSet::new(); h.insert(w); println!("{} {}", h.contains(&W(4)), w.to_owned());
    use std::borrow::Borrow; let q: &W = Borrow::borrow(&w); println!("{q:?} {}", w.borrow()); let c: std::borrow::Cow<W> = std::borrow::Cow::Borrowed(&w); println!("{:?}", c.into_owned());
}
trait C { fn cmp2(&self, o: &Self) -> std::cmp::Ordering; } impl C for W { fn cmp2(&self, o: &W) -> std::cmp::Ordering { Ord::cmp(self, o) } }
}
mod st1 {
trait Ext { fn add(&self, o: i32) -> u8 { 1 } fn eq(&self, o: i32) -> u8 { 2 } fn into_iter(&self, z: ()) -> u8 { 3 } fn len2(&self) -> usize { 4 } fn index(&self, i: u8) -> u8 { 5 } fn deref(&self, x: ()) -> u8 { 6 } fn cmp(&self) -> u8 { 7 } fn hash(&self) -> u8 { 8 } fn fmt(&self) -> u8 { 9 } fn from(x: i32) -> Self where Self: Sized; fn default() -> u8 { 10 } }
impl Ext for String { fn from(x: i32) -> String { format!("e{x}") } } impl Ext for Vec<i32> { fn from(x: i32) -> Self { vec![x] } } impl Ext for i32 { fn from(x: i32) -> i32 { x + 1 } } impl<T> Ext for Option<T> { fn from(_: i32) -> Self { None } } impl<T> Ext for Box<T> where T: From<i32> { fn from(x: i32) -> Self { Box::new(<T as From<i32>>::from(x)) } }
use std::collections::HashMap;
pub fn main() {
    let s = String::new() + "ab"; let v = vec![1, 2, 3];
    println!("{} {} {} {}", s == "ab", s.len(), &s[1..], s < "b".to_owned());
    println!("{} {} {}", v[1], v == [1, 2, 3], v.len2()); for x in &v { print!("{x} "); } for x in v.clone() { print!("{x} "); }
    let mut m = HashMap::new(); m.insert(s.clone(), 1); m.insert("k".into(), 2); println!("{} {}", m["ab"], m[&s]);
    println!("{} {} {:?}", 1 + 2, 3 == 3, v.iter().max()); let b = Box::new(5); println!("{} {}", *b, *b + 1);
    println!("{:?} {:?}", Some(1) == Some(1), Some(1).max(Some(2))); let d: String = Default::default(); println!("[{d}] {}", <String as From<&str>>::from("q"));
    let mut w = vec![3, 1, 2]; w.sort(); println!("{w:?} {}", <String as Ext>::from(3));
    fn g<T: PartialEq + Clone + std::fmt::Debug + Default>(a: &T) -> bool { let b = a.clone(); print!("{:?}", T::default()); *a == b } println!("{} {} {}", g(&s), g(&w), g(&1));
}
}
mod n2 {
mod o { pub trait Same { fn clone(&self) -> u8 { 6 } } pub trait Src {} impl<T: Src> Same for T {} }
#[derive(Clone, Debug)] struct W(i32);
impl W { fn get(&self) -> i32 { self.0 } }
pub fn main() { let w = W(1); let y = w.clone(); println!("{}", y.get() + w.clone().get()); let z = w.clone().0; let v = vec![w.clone()]; println!("{:?} {}", v, z); let c = |a: &W| a.clone(); println!("{:?}", c(&w)); println!("{:?}", v.iter().map(|x| x.clone()).map(|x| x.0).collect::<Vec<_>>()); let s = String::from("a"); println!("{}", s.clone() + "b"); let q = (1, s).clone(); println!("{:?}", q); }
}
mod n3 {
mod o { pub trait Same { fn clone(&self) -> u8 { 6 } } pub trait Src {} impl<T: Src> Same for T {} }
#[derive(Clone, Copy, Debug, PartialEq)] struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { W(self.0 + o.0) } }
impl std::ops::Not for W { type Output = W; fn not(self) -> W { W(!self.0) } }
pub fn main() { let w = W(1); println!("{:?} {:?} {:?}", w.clone() + w.clone(), !w.clone(), w.clone() == w); for i in vec![1, 2].clone() { print!("{i}"); } println!("{:?}", -1i32.clone()); println!("{:?}", *Box::new(3).clone()); }
}
mod n4 {
mod o { pub trait Same { fn clone(&self) -> u8 { 6 } fn eq(&self, o: &Self) -> u8 { 7 } fn cmp(&self, o: &Self) -> u8 { 8 } fn hash(&self) -> u8 { 9 } } pub trait Src {} impl<T: Src> Same for T {} impl Src for super::W {} }
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)] struct W(i32);
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)] struct V<T>(T);
impl std::ops::Neg for W { type Output = i32; fn neg(self) -> i32 { -self.0 } }
mod p { use super::o::Same; pub fn f(w: &super::Z) -> (u8, u8) { (w.clone(), Same::clone(w)) } }
pub struct Z; impl o::Src for Z {}
impl o::Same for V<i32> { fn clone(&self) -> u8 { 16 } }
pub fn main() { let w = W(1); let y = w.clone(); println!("{} {}", y.0, -w.clone()); let v = V(w.clone()); let z = v.clone(); println!("{:?} {} {:?}", z.0, z.eq(&v), z.cmp(&v)); let e = w.eq(&y); println!("{}", if e { 1 } else { 2 }); println!("{:?}", w.cmp(&y).reverse()); println!("{:?}", p::f(&Z)); let q = V(1i32); println!("{:?} {}", q.clone().0, o::Same::clone(&q)); }
}
mod write_macro {
use std::fmt;
struct A(String); impl A { fn write_fmt(&mut self, a: fmt::Arguments<'_>) -> usize { self.0 += &a.to_string(); self.0.len() } }
struct B(String); impl B { fn write_fmt(&mut self, a: fmt::Arguments<'_>) -> u8 { 9 } fn write_str(&mut self, s: &str) -> u8 { 8 } }
impl fmt::Write for B { fn write_str(&mut self, s: &str) -> fmt::Result { self.0.push_str(s); Ok(()) } }
struct C(Vec<u8>); impl C { fn write(&mut self, b: &[u8]) -> u8 { 7 } fn flush(&mut self) -> u8 { 6 } fn write_all(&mut self) -> u8 { 5 } }
impl std::io::Write for C { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.extend_from_slice(b); Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
fn g(w: &mut impl fmt::Write) { write!(w, "g{}", 1).unwrap(); }
pub fn main() {
    let mut a = A(String::new()); println!("{}", write!(a, "a{}", 1)); println!("{}", writeln!(a, "b"));
    let mut b = B(String::new()); println!("{} {}", write!(b, "x"), b.write_str("y")); g(&mut b); println!("{}", b.0);
    { use std::fmt::Write; println!("{:?} {:?}", Write::write_str(&mut b, "z"), <B as Write>::write_fmt(&mut b, format_args!("w"))); } println!("{}", b.0);
    use std::io::Write; let mut c = C(vec![]); write!(c, "c{}", 2).unwrap(); println!("{} {} {}", c.write(b"q"), c.flush(), c.write_all()); Write::write_all(&mut c, b"k").unwrap(); println!("{:?}", c.0);
}
}
mod write_value {
use std::fmt::{self, Write};
#[derive(Clone)] struct B(String); impl B { fn write_fmt(&mut self, a: fmt::Arguments<'_>) -> u8 { self.0.push(char::from(33)); 9 } }
impl fmt::Write for B { fn write_str(&mut self, s: &str) -> fmt::Result { self.0.push_str(s); Ok(()) } }
pub fn main() { let mut b = B(String::new()); println!("{}", write!(b, "q{}", 1)); t(b.clone()); println!("{}", b.0); }
fn t(b: B) { fn g<W: Write>(mut w: W) -> W { write!(w, "a{}", 1).unwrap(); writeln!(&mut w, "b").unwrap(); w } println!("{}", g(b).0); }
}
mod write_field {
use std::fmt::{self, Write};
#[derive(Clone)] struct B(String); impl B { fn write_fmt(&mut self, a: fmt::Arguments<'_>) -> u8 { self.0.push(char::from(33)); 9 } }
impl fmt::Write for B { fn write_str(&mut self, s: &str) -> fmt::Result { self.0.push_str(s); Ok(()) } }
pub fn main() { let mut b = B(String::new()); println!("{}", write!(b, "q{}", 1)); t(b.clone()); println!("{}", b.0); }
struct P<W> { w: W } impl<W: Write> P<W> { fn f(&mut self) -> fmt::Result { write!(self.w, "a{}", 1)?; writeln!(&mut self.w, "b") } } fn t(b: B) { let mut p = P { w: b }; p.f().unwrap(); println!("{}", p.w.0); }
}
mod write_reborrow {
use std::fmt::{self, Write};
#[derive(Clone)] struct B(String); impl B { fn write_fmt(&mut self, a: fmt::Arguments<'_>) -> u8 { self.0.push(char::from(33)); 9 } }
impl fmt::Write for B { fn write_str(&mut self, s: &str) -> fmt::Result { self.0.push_str(s); Ok(()) } }
pub fn main() { let mut b = B(String::new()); println!("{}", write!(b, "q{}", 1)); t(b.clone()); println!("{}", b.0); }
fn t(mut b: B) { fn g<W>(w: &mut W) where W: Write { write!(&mut *w, "a{}", 1).unwrap(); let w2 = w; write!(w2, "c").unwrap(); } g(&mut b); println!("{}", b.0); }
}
mod write_closure {
use std::fmt::{self, Write};
#[derive(Clone)] struct B(String); impl B { fn write_fmt(&mut self, a: fmt::Arguments<'_>) -> u8 { self.0.push(char::from(33)); 9 } }
impl fmt::Write for B { fn write_str(&mut self, s: &str) -> fmt::Result { self.0.push_str(s); Ok(()) } }
pub fn main() { let mut b = B(String::new()); println!("{}", write!(b, "q{}", 1)); t(b.clone()); println!("{}", b.0); }
fn t(mut b: B) { fn g<W: Write>(w: &mut W) { let mut f = |x: i32| write!(w, "a{}", x); f(1).unwrap(); f(2).unwrap(); } g(&mut b); println!("{}", b.0); }
}
mod write_supertrait {
use std::fmt::{self, Write};
#[derive(Clone)] struct B(String); impl B { fn write_fmt(&mut self, a: fmt::Arguments<'_>) -> u8 { self.0.push(char::from(33)); 9 } }
impl fmt::Write for B { fn write_str(&mut self, s: &str) -> fmt::Result { self.0.push_str(s); Ok(()) } }
pub fn main() { let mut b = B(String::new()); println!("{}", write!(b, "q{}", 1)); t(b.clone()); println!("{}", b.0); }
fn t(mut b: B) { trait Q: Write { fn q(&mut self) { write!(self, "a{}", 1).unwrap(); } } impl Q for B {} b.q(); println!("{}", b.0); }
}
mod own_clone {
#[derive(Clone, Debug)] struct W(i32);
impl W { fn clone(&self) -> u8 { 9 } }
#[derive(Clone, Debug)] struct X(i32);
trait T { fn clone(&mut self) -> u8; } impl T for X { fn clone(&mut self) -> u8 { 8 } }
#[derive(Clone, Debug)] struct Y(i32);
impl Y { fn clone(self) -> u8 { 7 } }
fn f<T: Clone>(t: &T) -> T { t.clone() }
pub fn main() {
    println!("{} {:?} {:?}", W(1).clone(), f(&W(2)), Some(W(3)).clone());
    let mut x = X(4);
    println!("{:?} {:?}", x.clone(), (&x).clone());
    println!("{}", (&mut x).clone());
    let y = Y(5);
    println!("{:?} {}", (&y).clone(), y.clone());
}
}
fn main() {
    println!("-- in1"); in1::main();
    println!("-- in2"); in2::main();
    println!("-- in3"); in3::main();
    println!("-- in4"); in4::main();
    println!("-- al1"); al1::main();
    println!("-- bl1"); bl1::main();
    println!("-- bl2"); bl2::main();
    println!("-- bl4"); bl4::main();
    println!("-- cg1"); cg1::main();
    println!("-- cg2"); cg2::main();
    println!("-- dr1"); dr1::main();
    println!("-- gn1"); gn1::main();
    println!("-- lp1"); lp1::main();
    println!("-- st1"); st1::main();
    println!("-- n2"); n2::main();
    println!("-- n3"); n3::main();
    println!("-- n4"); n4::main();
    println!("-- write_macro"); write_macro::main();
    println!("-- write_value"); write_value::main();
    println!("-- write_field"); write_field::main();
    println!("-- write_reborrow"); write_reborrow::main();
    println!("-- write_closure"); write_closure::main();
    println!("-- write_supertrait"); write_supertrait::main();
    println!("-- own_clone"); own_clone::main();
}
