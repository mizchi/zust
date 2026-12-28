// std calls a trait's method (an operator, a `for`, a derive, a collection, a path) of a type with an inherent one of the name
#![allow(warnings)]
mod add_assign_iah {
struct W(i32);
impl W { fn add_assign(&mut self, o: i32) -> u8 { 9 } }
impl std::ops::AddAssign<i32> for W { fn add_assign(&mut self, o: i32) { self.0 += o } }
pub fn main() {
    let mut w = W(1);
    w += 4;
    println!("{}", w.0);
}
}
mod add_iah {
struct W(i32);
impl W { fn add(self, o: W) -> u8 { 9 } }
impl std::ops::Add for W { type Output = i32; fn add(self, o: W) -> i32 { self.0 + o.0 } }
pub fn main() {
    println!("{}", W(1) + W(2));
    fn f<T: std::ops::Add>(a: T, b: T) -> T::Output { a + b } println!("{}", f(W(3), W(4)));
}
}
mod as_ref_iah {
struct W(i32);
impl W { fn as_ref(&self) -> u8 { 9 } }
impl AsRef<str> for W { fn as_ref(&self) -> &str { "r" } }
pub fn main() {
    fn f(x: impl AsRef<str>) -> usize { x.as_ref().len() } println!("{}", f(W(1)));
    fn g<T: AsRef<str>>(x: &[T]) -> String { let mut s = String::new();
    for y in x { s += y.as_ref();
    } s } println!("{}", g(&[W(1), W(2)]));
    println!("{}", AsRef::<str>::as_ref(&W(3)));
}
}
mod borrow_iah {
struct W(i32);
impl W { fn borrow(&self) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl Eq for W {} impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) { self.0.hash(h) } } impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { self.0.partial_cmp(&o.0) } } impl Ord for W { fn cmp(&self, o: &W) -> std::cmp::Ordering { self.0.cmp(&o.0) } } impl std::borrow::Borrow<i32> for W { fn borrow(&self) -> &i32 { &self.0 } }
pub fn main() {
    let m = std::collections::HashMap::from([(W(1), 2)]);
    println!("{:?} {:?}", m.get(&1), m.get(&W(1)));
    let b = std::collections::BTreeMap::from([(W(1), 2)]);
    println!("{:?} {:?}", b.get(&1), b.get(&W(2)));
}
}
mod call_iah {
struct W(i32);
impl W { fn call(&self) -> u8 { 9 } }
impl std::ops::Shl<i32> for W { type Output = i32; fn shl(self, o: i32) -> i32 { self.0 << o } } impl W { fn shl(self, _: i32) -> u8 { 8 } }
pub fn main() {
    println!("{}", W(1) << 3);
}
}
mod clone_iad {
#[derive(Clone)] struct W(i32);
impl W { fn clone(&self) -> u8 { 9 } }

pub fn main() {
    #[derive(Clone)] struct S { a: W, b: Vec<W>, o: Option<W> } let s = S { a: W(1), b: vec![W(2)], o: Some(W(3)) };
    let t = s.clone();
    println!("{} {} {}", t.a.0, t.b[0].0, t.o.as_ref().unwrap().0);
    let v = vec![W(4);
    2];
    println!("{} {}", v[0].0, v[1].0);
    let a = [W(5)];
    println!("{}", a.clone()[0].0);
    let b = Box::new(W(6));
    println!("{}", b.clone().0);
    println!("{}", Some(&W(7)).cloned().unwrap().0);
    println!("{}", s.b.iter().cloned().next().unwrap().0);
    println!("{}", s.b.to_vec()[0].0);
    println!("{}", Clone::clone(&W(8)).0);
    println!("{}", (W(9), 1).clone().0.0);
}
}
mod clone_iah {
struct W(i32);
impl W { fn clone(&self) -> u8 { 9 } }
impl Clone for W { fn clone(&self) -> W { W(self.0 + 100) } }
pub fn main() {
    #[derive(Clone)] struct S { a: W, b: Vec<W>, o: Option<W> } let s = S { a: W(1), b: vec![W(2)], o: Some(W(3)) };
    let t = s.clone();
    println!("{} {} {}", t.a.0, t.b[0].0, t.o.as_ref().unwrap().0);
    let v = vec![W(4);
    2];
    println!("{} {}", v[0].0, v[1].0);
    let a = [W(5)];
    println!("{}", a.clone()[0].0);
    let b = Box::new(W(6));
    println!("{}", b.clone().0);
    println!("{}", Some(&W(7)).cloned().unwrap().0);
    println!("{}", s.b.iter().cloned().next().unwrap().0);
    println!("{}", s.b.to_vec()[0].0);
    println!("{}", Clone::clone(&W(8)).0);
    println!("{}", (W(9), 1).clone().0.0);
}
}
mod cmp_iad {
#[derive(PartialEq, Eq, PartialOrd, Ord)] struct W(i32);
impl W { fn cmp(&self, o: &W) -> u8 { 9 } }

pub fn main() {
    #[derive(PartialEq, Eq, PartialOrd, Ord)] struct S { a: W } let mut v = vec![W(1), W(3), W(2)];
    v.sort();
    println!("{} {}", v[0].0, v[2].0);
    println!("{}", v.iter().max().unwrap().0);
    let mut m = std::collections::BTreeMap::new();
    m.insert(W(1), 1);
    m.insert(W(2), 2);
    println!("{}", m.iter().next().unwrap().1);
    println!("{}", std::cmp::max(W(1), W(2)).0);
    println!("{}", W(5).min(W(6)).0);
    let mut h = std::collections::BinaryHeap::new();
    h.push(W(1));
    h.push(W(2));
    println!("{}", h.pop().unwrap().0);
    let mut s = vec![S { a: W(1) }, S { a: W(2) }];
    s.sort();
    println!("{}", s[0].a.0);
    println!("{}", W(1) < W(2));
    println!("{:?}", std::cmp::Reverse(W(1)) < std::cmp::Reverse(W(2)));
}
}
mod cmp_iah {
struct W(i32);
impl W { fn cmp(&self, o: &W) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl Eq for W {} impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { Some(Ord::cmp(self, o)) } } impl Ord for W { fn cmp(&self, o: &W) -> std::cmp::Ordering { Ord::cmp(&o.0, &self.0) } }
pub fn main() {
    #[derive(PartialEq, Eq, PartialOrd, Ord)] struct S { a: W } let mut v = vec![W(1), W(3), W(2)];
    v.sort();
    println!("{} {}", v[0].0, v[2].0);
    println!("{}", v.iter().max().unwrap().0);
    let mut m = std::collections::BTreeMap::new();
    m.insert(W(1), 1);
    m.insert(W(2), 2);
    println!("{}", m.iter().next().unwrap().1);
    println!("{}", std::cmp::max(W(1), W(2)).0);
    println!("{}", W(5).min(W(6)).0);
    let mut h = std::collections::BinaryHeap::new();
    h.push(W(1));
    h.push(W(2));
    println!("{}", h.pop().unwrap().0);
    let mut s = vec![S { a: W(1) }, S { a: W(2) }];
    s.sort();
    println!("{}", s[0].a.0);
    println!("{}", W(1) < W(2));
    println!("{:?}", std::cmp::Reverse(W(1)) < std::cmp::Reverse(W(2)));
}
}
mod default_iad {
#[derive(Default)] struct W(i32);
impl W { fn default() -> u8 { 9 } }

pub fn main() {
    #[derive(Default)] struct S { a: W, b: (W, u8) } let s = S::default();
    println!("{} {}", s.a.0, s.b.0.0);
    let o: Option<W> = None;
    println!("{}", o.unwrap_or_default().0);
    let mut w = W(1);
    let x = std::mem::take(&mut w);
    println!("{} {}", x.0, w.0);
    let d: W = Default::default();
    println!("{}", d.0);
    let mut m = std::collections::HashMap::<u8, W>::new();
    println!("{}", m.entry(1).or_default().0);
    let a: [W;
    2] = Default::default();
    println!("{}", a[1].0);
}
}
mod default_iah {
struct W(i32);
impl W { fn default() -> u8 { 9 } }
impl Default for W { fn default() -> W { W(7) } }
pub fn main() {
    #[derive(Default)] struct S { a: W, b: (W, u8) } let s = S::default();
    println!("{} {}", s.a.0, s.b.0.0);
    let o: Option<W> = None;
    println!("{}", o.unwrap_or_default().0);
    let mut w = W(1);
    let x = std::mem::take(&mut w);
    println!("{} {}", x.0, w.0);
    let d: W = Default::default();
    println!("{}", d.0);
    let mut m = std::collections::HashMap::<u8, W>::new();
    println!("{}", m.entry(1).or_default().0);
    let a: [W;
    2] = Default::default();
    println!("{}", a[1].0);
}
}
mod deref_iah {
struct W(i32);
impl W { fn deref(&self) -> u8 { 9 } }
impl std::ops::Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } }
pub fn main() {
    println!("{} {}", *W(3), W(4).pow(2));
    fn f(x: &i32) -> i32 { *x } println!("{}", f(&W(5)));
    let w = W(6);
    let r: &i32 = &w;
    println!("{r}");
}
}
mod deref_mut_iah {
struct W(i32);
impl W { fn deref_mut(&mut self) -> u8 { 9 } }
impl std::ops::Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } } impl std::ops::DerefMut for W { fn deref_mut(&mut self) -> &mut i32 { &mut self.0 } }
pub fn main() {
    let mut w = W(1);
    *w += 4;
    println!("{}", w.0);
    fn f(x: &mut i32) { *x += 1 } f(&mut w);
    println!("{}", w.0);
}
}
mod drop_iah {
struct W(i32);
impl W { fn drop(&mut self) -> u8 { print!("bad "); 9 } }
impl Drop for W { fn drop(&mut self) { print!("drop{} ", self.0) } }
pub fn main() {
    struct S { a: W } { let _w = W(1);
    let _s = S { a: W(2) };
    let _v = vec![W(3)];
    let _o = Some(W(4));
    } drop(W(5));
    let b = Box::new(W(6));
    std::mem::drop(b);
    println!();
}
}
mod eq_iad {
#[derive(PartialEq, Eq)] struct W(i32);
impl W { fn eq(&self, o: &W) -> u8 { 9 } }

pub fn main() {
    #[derive(PartialEq)] struct S { a: W, b: Vec<W> } let (x, y) = (S { a: W(1), b: vec![W(2)] }, S { a: W(11), b: vec![W(12)] });
    println!("{} {}", x == y, x != y);
    println!("{} {}", W(1) == W(21), W(1) != W(2));
    println!("{}", vec![W(1)] == vec![W(11)]);
    println!("{}", Some(W(1)) == Some(W(11)));
    println!("{}", [W(1)] == [W(2)]);
    println!("{}", vec![W(1), W(2)].contains(&W(12)));
    println!("{}", (W(1), 2) == (W(11), 2));
    let mut v = vec![W(1), W(11), W(2)];
    v.dedup();
    println!("{}", v.len());
    println!("{}", PartialEq::eq(&W(1), &W(11)));
    println!("{}", Box::new(W(1)) == Box::new(W(11)));
}
}
mod eq_iah {
struct W(i32);
impl W { fn eq(&self, o: &W) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 % 10 == o.0 % 10 } } impl Eq for W {}
pub fn main() {
    #[derive(PartialEq)] struct S { a: W, b: Vec<W> } let (x, y) = (S { a: W(1), b: vec![W(2)] }, S { a: W(11), b: vec![W(12)] });
    println!("{} {}", x == y, x != y);
    println!("{} {}", W(1) == W(21), W(1) != W(2));
    println!("{}", vec![W(1)] == vec![W(11)]);
    println!("{}", Some(W(1)) == Some(W(11)));
    println!("{}", [W(1)] == [W(2)]);
    println!("{}", vec![W(1), W(2)].contains(&W(12)));
    println!("{}", (W(1), 2) == (W(11), 2));
    let mut v = vec![W(1), W(11), W(2)];
    v.dedup();
    println!("{}", v.len());
    println!("{}", PartialEq::eq(&W(1), &W(11)));
    println!("{}", Box::new(W(1)) == Box::new(W(11)));
}
}
mod fmt_iah {
struct W(i32);
impl W { fn fmt(&self) -> u8 { 9 } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "<{}>", self.0) } } impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "[{}]", self.0) } }
pub fn main() {
    #[derive(Debug)] struct S { a: W } println!("{} {:?} {:?}", W(1), W(2), S { a: W(3) });
    println!("{:?} {:?} {}", vec![W(4)], Some(W(5)), W(6).to_string());
    println!("{:>6}|", format!("{}", W(7)));
    let d: &dyn std::fmt::Display = &W(8);
    println!("{d}");
}
}
mod from_iah {
struct W(i32);
impl W { fn from(x: i32) -> u8 { 9 } }
impl From<i32> for W { fn from(x: i32) -> W { W(x) } }
pub fn main() {
    let w: W = 3.into();
    println!("{}", w.0);
    fn f(x: Result<u8, i32>) -> Result<u8, W> { Ok(x?) } println!("{}", f(Err(4)).err().unwrap().0);
    let v: Vec<W> = [1, 2].into_iter().map(Into::into).collect();
    println!("{}", v[1].0);
    println!("{}", <W as From<i32>>::from(6).0);
}
}
mod from_iter_iah {
struct W(i32);
impl W { fn from_iter(x: i32) -> u8 { 9 } }
impl FromIterator<i32> for W { fn from_iter<I: IntoIterator<Item = i32>>(i: I) -> W { W(i.into_iter().fold(0, |a, b| a + b)) } }
pub fn main() {
    println!("{}", [1, 2].into_iter().collect::<W>().0);
    let w: W = (0..4).collect();
    println!("{}", w.0);
}
}
mod from_str_iah {
struct W(i32);
impl W { fn from_str(x: &str) -> u8 { 9 } }
impl std::str::FromStr for W { type Err = u8; fn from_str(x: &str) -> Result<W, u8> { x.len().try_into().map(W).map_err(|_| 1) } }
pub fn main() {
    println!("{}", "abc".parse::<W>().ok().unwrap().0);
    let w: Result<W, _> = "ab".parse();
    println!("{}", w.unwrap().0);
}
}
mod hash_iad {
#[derive(PartialEq, Eq, Hash)] struct W(i32);
impl W { fn hash(&self) -> u8 { 9 } }

pub fn main() {
    #[derive(PartialEq, Eq, Hash)] struct S { a: W } let mut m = std::collections::HashMap::new();
    m.insert(W(1), 5);
    println!("{:?} {:?}", m.get(&W(11)), m.get(&W(2)));
    let s = std::collections::HashSet::from([S { a: W(1) }]);
    println!("{}", s.contains(&S { a: W(11) }));
    let t = std::collections::HashSet::from([(W(1), 1)]);
    println!("{}", t.contains(&(W(11), 1)));
}
}
mod hash_iah {
struct W(i32);
impl W { fn hash(&self) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 % 10 == o.0 % 10 } } impl Eq for W {} impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) { std::hash::Hash::hash(&(self.0 % 10), h) } }
pub fn main() {
    #[derive(PartialEq, Eq, Hash)] struct S { a: W } let mut m = std::collections::HashMap::new();
    m.insert(W(1), 5);
    println!("{:?} {:?}", m.get(&W(11)), m.get(&W(2)));
    let s = std::collections::HashSet::from([S { a: W(1) }]);
    println!("{}", s.contains(&S { a: W(11) }));
    let t = std::collections::HashSet::from([(W(1), 1)]);
    println!("{}", t.contains(&(W(11), 1)));
}
}
mod index_iah {
struct W(i32);
impl W { fn index(&self, i: usize) -> u8 { 9 } }
impl std::ops::Index<usize> for W { type Output = i32; fn index(&self, i: usize) -> &i32 { &self.0 } }
pub fn main() {
    println!("{} {}", W(3)[0], W(4)[1] + 1);
    let w = W(5);
    let r = &w[2];
    println!("{r}");
}
}
mod index_mut_iah {
struct W(i32);
impl W { fn index_mut(&mut self, i: usize) -> u8 { 9 } }
impl std::ops::Index<usize> for W { type Output = i32; fn index(&self, i: usize) -> &i32 { &self.0 } } impl std::ops::IndexMut<usize> for W { fn index_mut(&mut self, i: usize) -> &mut i32 { &mut self.0 } }
pub fn main() {
    let mut w = W(3);
    w[0] = 5;
    w[1] += 2;
    println!("{}", w.0);
    std::mem::swap(&mut w[0], &mut 1);
    println!("{}", w.0);
}
}
mod into_iah {
struct W(i32);
impl W { fn into(self) -> u8 { 9 } }
impl From<W> for i32 { fn from(x: W) -> i32 { x.0 } }
pub fn main() {
    fn f(x: impl Into<i32>) -> i32 { x.into() } println!("{}", f(W(3)));
    println!("{}", i32::from(W(4)));
    let y: i32 = Into::into(W(5));
    println!("{y}");
}
}
mod into_iter_iah {
struct W(i32);
impl W { fn into_iter(self) -> u8 { 9 } }
impl IntoIterator for W { type Item = i32; type IntoIter = std::ops::Range<i32>; fn into_iter(self) -> std::ops::Range<i32> { 0..self.0 } }
pub fn main() {
    for x in W(3) { print!("{x} ");
    } println!();
    let mut v = vec![1];
    v.extend(W(2));
    println!("{v:?}");
    println!("{:?}", [5, 6].iter().zip(W(2)).collect::<Vec<_>>());
    println!("{:?}", IntoIterator::into_iter(W(2)));
}
}
mod neg_iah {
struct W(i32);
impl W { fn neg(self) -> u8 { 9 } }
impl std::ops::Neg for W { type Output = i32; fn neg(self) -> i32 { -self.0 } }
pub fn main() {
    println!("{}", -W(1));
    fn f<T: std::ops::Neg>(a: T) -> T::Output { -a } println!("{}", f(W(3)));
}
}
mod next_iah {
struct W(i32);
impl W { fn next(&mut self) -> u8 { 9 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { if self.0 >= 3 { None } else { self.0 += 1; Some(self.0) } } }
pub fn main() {
    for x in W(0) { print!("{x} ");
    } println!("{:?}", W(0).collect::<Vec<_>>());
    println!("{} {:?}", W(1).map(|x| x * 2).sum::<i32>(), W(0).last());
    let mut w = W(0);
    for x in &mut w { print!("{x} ");
    if x == 2 { break;
    } } println!("{:?}", Iterator::next(&mut w));
    println!("{:?}", W(0).zip(W(1)).next());
}
}
mod not_iah {
struct W(i32);
impl W { fn not(self) -> u8 { 9 } }
impl std::ops::Not for W { type Output = i32; fn not(self) -> i32 { self.0 + 50 } }
pub fn main() {
    println!("{}", !W(1));
}
}
mod partial_cmp_iad {
#[derive(PartialEq, PartialOrd)] struct W(i32);
impl W { fn partial_cmp(&self, o: &W) -> u8 { 9 } }

pub fn main() {
    #[derive(PartialEq, PartialOrd)] struct S { a: W } println!("{} {}", W(1) < W(2), W(1) >= W(2));
    println!("{}", S { a: W(1) } < S { a: W(2) });
    println!("{}", vec![W(1)] < vec![W(2)]);
    println!("{}", (W(1), 1) < (W(2), 1));
    println!("{}", Some(W(1)) < Some(W(2)));
    println!("{:?}", PartialOrd::partial_cmp(&W(1), &W(2)));
    let v = [W(1), W(2)];
    println!("{}", v.is_sorted());
}
}
mod partial_cmp_iah {
struct W(i32);
impl W { fn partial_cmp(&self, o: &W) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { o.0.partial_cmp(&self.0) } }
pub fn main() {
    #[derive(PartialEq, PartialOrd)] struct S { a: W } println!("{} {}", W(1) < W(2), W(1) >= W(2));
    println!("{}", S { a: W(1) } < S { a: W(2) });
    println!("{}", vec![W(1)] < vec![W(2)]);
    println!("{}", (W(1), 1) < (W(2), 1));
    println!("{}", Some(W(1)) < Some(W(2)));
    println!("{:?}", PartialOrd::partial_cmp(&W(1), &W(2)));
    let v = [W(1), W(2)];
    println!("{}", v.is_sorted());
}
}
mod poll_iah {
struct W(i32);
impl W { fn poll(self) -> u8 { 9 } }
impl std::future::Future for W { type Output = i32; fn poll(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<i32> { std::task::Poll::Ready(self.0) } }
pub fn main() {
    async fn f() -> i32 { W(3).await + 1 } let mut b = Box::pin(f());
    let mut c = std::task::Context::from_waker(std::task::Waker::noop());
    println!("{:?}", b.as_mut().poll(&mut c));
    use std::future::Future;
}
}
mod source_iah {
struct W(i32);
impl W { fn source(&self) -> u8 { 9 } }
#[derive(Debug)] struct In; impl std::fmt::Display for In { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "in") } } impl std::error::Error for In {} static IN: In = In; impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W") } } impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "w") } } impl std::error::Error for W { fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&IN) } }
pub fn main() {
    let b: Box<dyn std::error::Error> = Box::new(W(1));
    println!("{} {}", b, b.source().unwrap());
}
}
mod sum_iah {
struct W(i32);
impl W { fn sum(self) -> u8 { 9 } }
impl std::iter::Sum for W { fn sum<I: Iterator<Item = W>>(i: I) -> W { W(i.map(|x| x.0).fold(0, |a, b| a + b)) } }
pub fn main() {
    println!("{}", [W(1), W(2)].into_iter().sum::<W>().0);
}
}
mod to_string_iah {
struct W(i32);
impl W { fn to_string(&self) -> u8 { 9 } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "<{}>", self.0) } }
pub fn main() {
    fn f<T: ToString>(x: T) -> String { x.to_string() } println!("{}", f(W(1)));
    println!("{:?}", [W(1)].iter().map(ToString::to_string).collect::<Vec<_>>());
    println!("{}", ToString::to_string(&W(2)));
}
}
mod try_from_iah {
struct W(i32);
impl W { fn try_from(x: i32) -> u8 { 9 } }
impl TryFrom<i32> for W { type Error = u8; fn try_from(x: i32) -> Result<W, u8> { if x > 0 { Ok(W(x)) } else { Err(1) } } }
pub fn main() {
    let w: Result<W, _> = 3.try_into();
    println!("{}", w.ok().unwrap().0);
    println!("{:?}", <W as TryFrom<i32>>::try_from(-1).err());
}
}
mod write_iah {
struct W(i32);
impl W { fn write(&mut self, b: u8) -> u8 { 9 } }
impl std::io::Write for W { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0 += b.len() as i32; Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
pub fn main() {
    use std::io::Write;
    let mut w = W(0);
    writeln!(w, "ab").unwrap();
    println!("{}", w.0);
    w.write_all(b"xy").unwrap();
    println!("{}", w.0);
}
}
mod write_str_iah {
struct W(i32);
impl W { fn write_str(&mut self, s: &str) -> u8 { 9 } }
impl std::fmt::Write for W { fn write_str(&mut self, s: &str) -> std::fmt::Result { self.0 += s.len() as i32; Ok(()) } }
pub fn main() {
    use std::fmt::Write;
    let mut w = W(0);
    write!(w, "ab{}", 1).unwrap();
    println!("{}", w.0);
    fn f(w: &mut dyn Write) { w.write_str("xyz").unwrap() } f(&mut w);
    println!("{}", w.0);
}
}
mod as_ref_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn as_ref(&self) -> u8 { 9 } }
impl AsRef<str> for W { fn as_ref(&self) -> &str { "w" } }
pub fn main() {
    let w = W(5);
    println!("{:?}", AsRef::<str>::as_ref(&w));
    println!("{:?}", <W as AsRef<str>>::as_ref(&w));
    println!("{:?}", w.as_ref());
}
}
mod borrow_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn borrow(&self) -> u8 { 9 } }
impl std::borrow::Borrow<i32> for W { fn borrow(&self) -> &i32 { &self.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", {let i: &i32 = std::borrow::Borrow::borrow(&w); *i});
    println!("{:?}", {let i: &i32 = <W as std::borrow::Borrow<i32>>::borrow(&w); *i});
    println!("{:?}", w.borrow());
}
}
mod clone_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn clone(&self) -> u8 { 9 } }
impl Clone for W { fn clone(&self) -> W { W(self.0+100) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", Clone::clone(&w).0);
    println!("{:?}", <W as Clone>::clone(&w).0);
    println!("{:?}", w.clone());
}
}
mod cmp_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn cmp(&self, _: &W) -> u8 { 9 } }
#[derive(PartialEq,Eq)] struct Z; impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl Eq for W {} impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { Some(Ord::cmp(self, o)) } } impl Ord for W { fn cmp(&self, o: &W) -> std::cmp::Ordering { o.0.cmp(&self.0) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", Ord::cmp(&w, &W(4)));
    println!("{:?}", <W as Ord>::cmp(&w, &W(4)));
    println!("{:?}", w.cmp(&W(5)));
}
}
mod default_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn default() -> u8 { 9 } }
impl Default for W { fn default() -> W { W(7) } }
pub fn main() {
    
    println!("{:?}", {let w: W = Default::default(); w.0});
    println!("{:?}", <W as Default>::default().0);
    println!("{:?}", W::default());
}
}
mod deref_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn deref(&self) -> u8 { 9 } }
impl Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", *Deref::deref(&w));
    println!("{:?}", *<W as Deref>::deref(&w));
    println!("{:?}", w.deref());
}
}
mod deref_mut_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn deref_mut(&mut self) -> u8 { 9 } }
impl Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } } impl DerefMut for W { fn deref_mut(&mut self) -> &mut i32 { &mut self.0 } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", *DerefMut::deref_mut(&mut w));
    println!("{:?}", *<W as DerefMut>::deref_mut(&mut w));
    println!("{:?}", w.deref_mut());
}
}
mod eq_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn eq(&self, _: &W) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", PartialEq::eq(&w, &W(5)));
    println!("{:?}", <W as PartialEq>::eq(&w, &W(4)));
    println!("{:?}", w.eq(&W(5)));
}
}
mod extend_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn extend(&mut self, _: Vec<i32>) -> u8 { 9 } }
impl Extend<i32> for W { fn extend<I: IntoIterator<Item = i32>>(&mut self, i: I) { for x in i { self.0 += x } } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", {Extend::extend(&mut w, vec![1, 2]); w.0});
    println!("{:?}", {<W as Extend<i32>>::extend(&mut w, vec![1, 2]); w.0});
    println!("{:?}", w.extend(vec![1]));
}
}
mod from_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn from(_: i32) -> u8 { 9 } }
impl From<i32> for W { fn from(i: i32) -> W { W(i) } }
pub fn main() {
    
    println!("{:?}", {let w: W = From::from(4); w.0});
    println!("{:?}", <W as From<i32>>::from(4).0);
    println!("{:?}", W::from(4));
}
}
mod index_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn index(&self, _: usize) -> u8 { 9 } }
impl Index<usize> for W { type Output = i32; fn index(&self, _: usize) -> &i32 { &self.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", *Index::index(&w, 0));
    println!("{:?}", *<W as Index<usize>>::index(&w, 0));
    println!("{:?}", w.index(0));
}
}
mod index_mut_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn index_mut(&mut self, _: usize) -> u8 { 9 } }
impl Index<usize> for W { type Output = i32; fn index(&self, _: usize) -> &i32 { &self.0 } } impl IndexMut<usize> for W { fn index_mut(&mut self, _: usize) -> &mut i32 { &mut self.0 } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", *IndexMut::index_mut(&mut w, 0));
    println!("{:?}", *<W as IndexMut<usize>>::index_mut(&mut w, 0));
    println!("{:?}", w.index_mut(0));
}
}
mod into_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn into(self) -> u8 { 9 } }
impl From<W> for i32 { fn from(w: W) -> i32 { w.0 } }
pub fn main() {
    
    println!("{:?}", {let i: i32 = Into::into(W(5)); i});
    println!("{:?}", <W as Into<i32>>::into(W(6)));
    println!("{:?}", W(5).into());
}
}
mod into_iter_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn into_iter(self) -> u8 { 9 } }
impl IntoIterator for W { type Item = i32; type IntoIter = std::vec::IntoIter<i32>; fn into_iter(self) -> std::vec::IntoIter<i32> { vec![self.0].into_iter() } }
pub fn main() {
    
    println!("{:?}", IntoIterator::into_iter(W(5)).next());
    println!("{:?}", <W as IntoIterator>::into_iter(W(5)).next());
    println!("{:?}", W(5).into_iter());
}
}
mod next_back_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn next_back(&mut self) -> u8 { 9 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { None } } impl DoubleEndedIterator for W { fn next_back(&mut self) -> Option<i32> { Some(self.0) } }
pub fn main() {
    let mut w = W(0);
    println!("{:?}", DoubleEndedIterator::next_back(&mut w));
    println!("{:?}", <W as DoubleEndedIterator>::next_back(&mut w));
    println!("{:?}", w.next_back());
}
}
mod next_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn next(&mut self) -> u8 { 9 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { if self.0 >= 3 { None } else { self.0 += 1; Some(self.0) } } }
pub fn main() {
    let mut w = W(0);
    println!("{:?}", Iterator::next(&mut w));
    println!("{:?}", <W as Iterator>::next(&mut w));
    println!("{:?}", w.next());
}
}
mod not_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn not(self) -> u8 { 9 } }
impl Not for W { type Output = i32; fn not(self) -> i32 { !self.0 } }
pub fn main() {
    
    println!("{:?}", Not::not(W(5)));
    println!("{:?}", <W as Not>::not(W(5)));
    println!("{:?}", W(5).not());
}
}
mod partial_cmp_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn partial_cmp(&self, _: &W) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { o.0.partial_cmp(&self.0) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", PartialOrd::partial_cmp(&w, &W(4)));
    println!("{:?}", <W as PartialOrd>::partial_cmp(&w, &W(4)));
    println!("{:?}", w.partial_cmp(&W(5)));
}
}
mod to_string_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn to_string(&self) -> u8 { 9 } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "disp{}", self.0) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", ToString::to_string(&w));
    println!("{:?}", <W as ToString>::to_string(&w));
    println!("{:?}", w.to_string());
}
}
mod write_str_ia {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
impl W { fn write_str(&mut self, _: &str) -> u8 { 9 } }
impl Write for W { fn write_str(&mut self, s: &str) -> std::fmt::Result { self.0 += s.len() as i32; Ok(()) } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", {Write::write_str(&mut w, "ab").unwrap(); w.0});
    println!("{:?}", {<W as Write>::write_str(&mut w, "ab").unwrap(); w.0});
    println!("{:?}", w.write_str("ab"));
}
}
fn main() {
    println!("-- add_assign_iah"); add_assign_iah::main();
    println!("-- add_iah"); add_iah::main();
    println!("-- as_ref_iah"); as_ref_iah::main();
    println!("-- borrow_iah"); borrow_iah::main();
    println!("-- call_iah"); call_iah::main();
    println!("-- clone_iad"); clone_iad::main();
    println!("-- clone_iah"); clone_iah::main();
    println!("-- cmp_iad"); cmp_iad::main();
    println!("-- cmp_iah"); cmp_iah::main();
    println!("-- default_iad"); default_iad::main();
    println!("-- default_iah"); default_iah::main();
    println!("-- deref_iah"); deref_iah::main();
    println!("-- deref_mut_iah"); deref_mut_iah::main();
    println!("-- drop_iah"); drop_iah::main();
    println!("-- eq_iad"); eq_iad::main();
    println!("-- eq_iah"); eq_iah::main();
    println!("-- fmt_iah"); fmt_iah::main();
    println!("-- from_iah"); from_iah::main();
    println!("-- from_iter_iah"); from_iter_iah::main();
    println!("-- from_str_iah"); from_str_iah::main();
    println!("-- hash_iad"); hash_iad::main();
    println!("-- hash_iah"); hash_iah::main();
    println!("-- index_iah"); index_iah::main();
    println!("-- index_mut_iah"); index_mut_iah::main();
    println!("-- into_iah"); into_iah::main();
    println!("-- into_iter_iah"); into_iter_iah::main();
    println!("-- neg_iah"); neg_iah::main();
    println!("-- next_iah"); next_iah::main();
    println!("-- not_iah"); not_iah::main();
    println!("-- partial_cmp_iad"); partial_cmp_iad::main();
    println!("-- partial_cmp_iah"); partial_cmp_iah::main();
    println!("-- poll_iah"); poll_iah::main();
    println!("-- source_iah"); source_iah::main();
    println!("-- sum_iah"); sum_iah::main();
    println!("-- to_string_iah"); to_string_iah::main();
    println!("-- try_from_iah"); try_from_iah::main();
    println!("-- write_iah"); write_iah::main();
    println!("-- write_str_iah"); write_str_iah::main();
    println!("-- as_ref_ia"); as_ref_ia::main();
    println!("-- borrow_ia"); borrow_ia::main();
    println!("-- clone_ia"); clone_ia::main();
    println!("-- cmp_ia"); cmp_ia::main();
    println!("-- default_ia"); default_ia::main();
    println!("-- deref_ia"); deref_ia::main();
    println!("-- deref_mut_ia"); deref_mut_ia::main();
    println!("-- eq_ia"); eq_ia::main();
    println!("-- extend_ia"); extend_ia::main();
    println!("-- from_ia"); from_ia::main();
    println!("-- index_ia"); index_ia::main();
    println!("-- index_mut_ia"); index_mut_ia::main();
    println!("-- into_ia"); into_ia::main();
    println!("-- into_iter_ia"); into_iter_ia::main();
    println!("-- next_back_ia"); next_back_ia::main();
    println!("-- next_ia"); next_ia::main();
    println!("-- not_ia"); not_ia::main();
    println!("-- partial_cmp_ia"); partial_cmp_ia::main();
    println!("-- to_string_ia"); to_string_ia::main();
    println!("-- write_str_ia"); write_str_ia::main();
}
