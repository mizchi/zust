// the same beside a method of a trait of the program's, its default one or the impl's
#![allow(warnings)]
mod add_assign_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn add_assign(&mut self, o: i32) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::AddAssign<i32> for W { fn add_assign(&mut self, o: i32) { self.0 += o } }
pub fn main() {
    let mut w = W(1);
    w += 4;
    println!("{}", w.0);
}
}
mod add_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn add(self, o: Self) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::Add for W { type Output = i32; fn add(self, o: W) -> i32 { self.0 + o.0 } }
pub fn main() {
    println!("{}", W(1) + W(2));
    fn f<T: std::ops::Add>(a: T, b: T) -> T::Output { a + b } println!("{}", f(W(3), W(4)));
}
}
mod as_ref_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn as_ref(&self) -> u8 { 9 } } } impl o::Other for W {}
impl AsRef<str> for W { fn as_ref(&self) -> &str { "r" } }
pub fn main() {
    fn f(x: impl AsRef<str>) -> usize { x.as_ref().len() } println!("{}", f(W(1)));
    fn g<T: AsRef<str>>(x: &[T]) -> String { let mut s = String::new();
    for y in x { s += y.as_ref();
    } s } println!("{}", g(&[W(1), W(2)]));
    println!("{}", AsRef::<str>::as_ref(&W(3)));
}
}
mod borrow_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn borrow(&self) -> u8 { 9 } } } impl o::Other for W {}
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl Eq for W {} impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) { self.0.hash(h) } } impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { self.0.partial_cmp(&o.0) } } impl Ord for W { fn cmp(&self, o: &W) -> std::cmp::Ordering { self.0.cmp(&o.0) } } impl std::borrow::Borrow<i32> for W { fn borrow(&self) -> &i32 { &self.0 } }
pub fn main() {
    let m = std::collections::HashMap::from([(W(1), 2)]);
    println!("{:?} {:?}", m.get(&1), m.get(&W(1)));
    let b = std::collections::BTreeMap::from([(W(1), 2)]);
    println!("{:?} {:?}", b.get(&1), b.get(&W(2)));
}
}
mod call_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn call(&self) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::Shl<i32> for W { type Output = i32; fn shl(self, o: i32) -> i32 { self.0 << o } } impl W { fn shl(self, _: i32) -> u8 { 8 } }
pub fn main() {
    println!("{}", W(1) << 3);
}
}
mod clone_sad {
#[derive(Clone)] struct W(i32);
mod o { pub trait Other: Sized { fn clone(&self) -> u8 { 9 } } } impl o::Other for W {}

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
mod clone_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn clone(&self) -> u8 { 9 } } } impl o::Other for W {}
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
mod cmp_sad {
#[derive(PartialEq, Eq, PartialOrd, Ord)] struct W(i32);
mod o { pub trait Other: Sized { fn cmp(&self, o: &Self) -> u8 { 9 } } } impl o::Other for W {}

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
mod cmp_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn cmp(&self, o: &Self) -> u8 { 9 } } } impl o::Other for W {}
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
mod default_sad {
#[derive(Default)] struct W(i32);
mod o { pub trait Other: Sized { fn default() -> u8 { 9 } } } impl o::Other for W {}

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
mod default_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn default() -> u8 { 9 } } } impl o::Other for W {}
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
mod deref_mut_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn deref_mut(&mut self) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } } impl std::ops::DerefMut for W { fn deref_mut(&mut self) -> &mut i32 { &mut self.0 } }
pub fn main() {
    let mut w = W(1);
    *w += 4;
    println!("{}", w.0);
    fn f(x: &mut i32) { *x += 1 } f(&mut w);
    println!("{}", w.0);
}
}
mod deref_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn deref(&self) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } }
pub fn main() {
    println!("{} {}", *W(3), W(4).pow(2));
    fn f(x: &i32) -> i32 { *x } println!("{}", f(&W(5)));
    let w = W(6);
    let r: &i32 = &w;
    println!("{r}");
}
}
mod drop_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn drop(&mut self) -> u8 { print!("bad "); 9 } } } impl o::Other for W {}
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
mod eq_sad {
#[derive(PartialEq, Eq)] struct W(i32);
mod o { pub trait Other: Sized { fn eq(&self, o: &Self) -> u8 { 9 } } } impl o::Other for W {}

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
mod eq_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn eq(&self, o: &Self) -> u8 { 9 } } } impl o::Other for W {}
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
mod fmt_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn fmt(&self) -> u8 { 9 } } } impl o::Other for W {}
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "<{}>", self.0) } } impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "[{}]", self.0) } }
pub fn main() {
    #[derive(Debug)] struct S { a: W } println!("{} {:?} {:?}", W(1), W(2), S { a: W(3) });
    println!("{:?} {:?} {}", vec![W(4)], Some(W(5)), W(6).to_string());
    println!("{:>6}|", format!("{}", W(7)));
    let d: &dyn std::fmt::Display = &W(8);
    println!("{d}");
}
}
mod from_iter_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn from_iter(x: i32) -> u8 { 9 } } } impl o::Other for W {}
impl FromIterator<i32> for W { fn from_iter<I: IntoIterator<Item = i32>>(i: I) -> W { W(i.into_iter().fold(0, |a, b| a + b)) } }
pub fn main() {
    println!("{}", [1, 2].into_iter().collect::<W>().0);
    let w: W = (0..4).collect();
    println!("{}", w.0);
}
}
mod from_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn from(x: i32) -> u8 { 9 } } } impl o::Other for W {}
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
mod from_str_gah {
struct W(i32);
trait Mk {} impl Mk for W {} mod o { pub trait Other: Sized { fn from_str(x: &str) -> u8 { 9 } } } impl<T: Mk> o::Other for T {}
impl std::str::FromStr for W { type Err = u8; fn from_str(x: &str) -> Result<W, u8> { x.len().try_into().map(W).map_err(|_| 1) } }
pub fn main() {
    println!("{}", "abc".parse::<W>().ok().unwrap().0);
    let w: Result<W, _> = "ab".parse();
    println!("{}", w.unwrap().0);
}
}
mod from_str_hah {
struct W(i32);
trait Mk {} impl Mk for W {} mod o { pub trait Other: Sized { fn from_str(x: &str) -> u8; } } impl<T: Mk> o::Other for T { fn from_str(x: &str) -> u8 { 9 } }
impl std::str::FromStr for W { type Err = u8; fn from_str(x: &str) -> Result<W, u8> { x.len().try_into().map(W).map_err(|_| 1) } }
pub fn main() {
    println!("{}", "abc".parse::<W>().ok().unwrap().0);
    let w: Result<W, _> = "ab".parse();
    println!("{}", w.unwrap().0);
}
}
mod from_str_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn from_str(x: &str) -> u8 { 9 } } } impl o::Other for W {}
impl std::str::FromStr for W { type Err = u8; fn from_str(x: &str) -> Result<W, u8> { x.len().try_into().map(W).map_err(|_| 1) } }
pub fn main() {
    println!("{}", "abc".parse::<W>().ok().unwrap().0);
    let w: Result<W, _> = "ab".parse();
    println!("{}", w.unwrap().0);
}
}
mod hash_sad {
#[derive(PartialEq, Eq, Hash)] struct W(i32);
mod o { pub trait Other: Sized { fn hash(&self) -> u8 { 9 } } } impl o::Other for W {}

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
mod hash_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn hash(&self) -> u8 { 9 } } } impl o::Other for W {}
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
mod index_mut_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn index_mut(&mut self, i: usize) -> u8 { 9 } } } impl o::Other for W {}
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
mod index_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn index(&self, i: usize) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::Index<usize> for W { type Output = i32; fn index(&self, i: usize) -> &i32 { &self.0 } }
pub fn main() {
    println!("{} {}", W(3)[0], W(4)[1] + 1);
    let w = W(5);
    let r = &w[2];
    println!("{r}");
}
}
mod into_iter_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn into_iter(self) -> u8 { 9 } } } impl o::Other for W {}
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
mod into_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn into(self) -> u8 { 9 } } } impl o::Other for W {}
impl From<W> for i32 { fn from(x: W) -> i32 { x.0 } }
pub fn main() {
    fn f(x: impl Into<i32>) -> i32 { x.into() } println!("{}", f(W(3)));
    println!("{}", i32::from(W(4)));
    let y: i32 = Into::into(W(5));
    println!("{y}");
}
}
mod neg_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn neg(self) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::Neg for W { type Output = i32; fn neg(self) -> i32 { -self.0 } }
pub fn main() {
    println!("{}", -W(1));
    fn f<T: std::ops::Neg>(a: T) -> T::Output { -a } println!("{}", f(W(3)));
}
}
mod next_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn next(&mut self) -> u8 { 9 } } } impl o::Other for W {}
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
mod not_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn not(self) -> u8 { 9 } } } impl o::Other for W {}
impl std::ops::Not for W { type Output = i32; fn not(self) -> i32 { self.0 + 50 } }
pub fn main() {
    println!("{}", !W(1));
}
}
mod partial_cmp_sad {
#[derive(PartialEq, PartialOrd)] struct W(i32);
mod o { pub trait Other: Sized { fn partial_cmp(&self, o: &Self) -> u8 { 9 } } } impl o::Other for W {}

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
mod partial_cmp_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn partial_cmp(&self, o: &Self) -> u8 { 9 } } } impl o::Other for W {}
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
mod poll_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn poll(self) -> u8 { 9 } } } impl o::Other for W {}
impl std::future::Future for W { type Output = i32; fn poll(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<i32> { std::task::Poll::Ready(self.0) } }
pub fn main() {
    async fn f() -> i32 { W(3).await + 1 } let mut b = Box::pin(f());
    let mut c = std::task::Context::from_waker(std::task::Waker::noop());
    println!("{:?}", b.as_mut().poll(&mut c));
    use std::future::Future;
}
}
mod source_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn source(&self) -> u8 { 9 } } } impl o::Other for W {}
#[derive(Debug)] struct In; impl std::fmt::Display for In { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "in") } } impl std::error::Error for In {} static IN: In = In; impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W") } } impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "w") } } impl std::error::Error for W { fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&IN) } }
pub fn main() {
    let b: Box<dyn std::error::Error> = Box::new(W(1));
    println!("{} {}", b, b.source().unwrap());
}
}
mod sum_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn sum(self) -> u8 { 9 } } } impl o::Other for W {}
impl std::iter::Sum for W { fn sum<I: Iterator<Item = W>>(i: I) -> W { W(i.map(|x| x.0).fold(0, |a, b| a + b)) } }
pub fn main() {
    println!("{}", [W(1), W(2)].into_iter().sum::<W>().0);
}
}
mod to_string_gah {
struct W(i32);
trait Mk {} impl Mk for W {} mod o { pub trait Other: Sized { fn to_string(&self) -> u8 { 9 } } } impl<T: Mk> o::Other for T {}
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "<{}>", self.0) } }
pub fn main() {
    fn f<T: ToString>(x: T) -> String { x.to_string() } println!("{}", f(W(1)));
    println!("{:?}", [W(1)].iter().map(ToString::to_string).collect::<Vec<_>>());
    println!("{}", ToString::to_string(&W(2)));
}
}
mod to_string_hah {
struct W(i32);
trait Mk {} impl Mk for W {} mod o { pub trait Other: Sized { fn to_string(&self) -> u8; } } impl<T: Mk> o::Other for T { fn to_string(&self) -> u8 { 9 } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "<{}>", self.0) } }
pub fn main() {
    fn f<T: ToString>(x: T) -> String { x.to_string() } println!("{}", f(W(1)));
    println!("{:?}", [W(1)].iter().map(ToString::to_string).collect::<Vec<_>>());
    println!("{}", ToString::to_string(&W(2)));
}
}
mod to_string_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn to_string(&self) -> u8 { 9 } } } impl o::Other for W {}
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "<{}>", self.0) } }
pub fn main() {
    fn f<T: ToString>(x: T) -> String { x.to_string() } println!("{}", f(W(1)));
    println!("{:?}", [W(1)].iter().map(ToString::to_string).collect::<Vec<_>>());
    println!("{}", ToString::to_string(&W(2)));
}
}
mod try_from_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn try_from(x: i32) -> u8 { 9 } } } impl o::Other for W {}
impl TryFrom<i32> for W { type Error = u8; fn try_from(x: i32) -> Result<W, u8> { if x > 0 { Ok(W(x)) } else { Err(1) } } }
pub fn main() {
    let w: Result<W, _> = 3.try_into();
    println!("{}", w.ok().unwrap().0);
    println!("{:?}", <W as TryFrom<i32>>::try_from(-1).err());
}
}
mod write_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn write(&mut self, b: u8) -> u8 { 9 } } } impl o::Other for W {}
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
mod write_str_gah {
struct W(i32);
trait Mk {} impl Mk for W {} mod o { pub trait Other: Sized { fn write_str(&mut self, s: &str) -> u8 { 9 } } } impl<T: Mk> o::Other for T {}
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
mod write_str_hah {
struct W(i32);
trait Mk {} impl Mk for W {} mod o { pub trait Other: Sized { fn write_str(&mut self, s: &str) -> u8; } } impl<T: Mk> o::Other for T { fn write_str(&mut self, s: &str) -> u8 { 9 } }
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
mod write_str_sah {
struct W(i32);
mod o { pub trait Other: Sized { fn write_str(&mut self, s: &str) -> u8 { 9 } } } impl o::Other for W {}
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
mod as_ref_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn as_ref(&self) -> u8; } impl Own for W { fn as_ref(&self) -> u8 { 9 } }
impl AsRef<str> for W { fn as_ref(&self) -> &str { "w" } }
pub fn main() {
    let w = W(5);
    println!("{:?}", AsRef::<str>::as_ref(&w));
    println!("{:?}", <W as AsRef<str>>::as_ref(&w));
}
}
mod borrow_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn borrow(&self) -> u8; } impl Own for W { fn borrow(&self) -> u8 { 9 } }
impl std::borrow::Borrow<i32> for W { fn borrow(&self) -> &i32 { &self.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", {let i: &i32 = std::borrow::Borrow::borrow(&w); *i});
    println!("{:?}", {let i: &i32 = <W as std::borrow::Borrow<i32>>::borrow(&w); *i});
}
}
mod clone_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn clone(&self) -> u8; } impl Own for W { fn clone(&self) -> u8 { 9 } }
impl Clone for W { fn clone(&self) -> W { W(self.0+100) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", Clone::clone(&w).0);
    println!("{:?}", <W as Clone>::clone(&w).0);
}
}
mod cmp_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn cmp(&self, _: &W) -> u8; } impl Own for W { fn cmp(&self, _: &W) -> u8 { 9 } }
#[derive(PartialEq,Eq)] struct Z; impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl Eq for W {} impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { Some(Ord::cmp(self, o)) } } impl Ord for W { fn cmp(&self, o: &W) -> std::cmp::Ordering { o.0.cmp(&self.0) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", Ord::cmp(&w, &W(4)));
    println!("{:?}", <W as Ord>::cmp(&w, &W(4)));
}
}
mod default_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn default() -> u8; } impl Own for W { fn default() -> u8 { 9 } }
impl Default for W { fn default() -> W { W(7) } }
pub fn main() {
    
    println!("{:?}", {let w: W = Default::default(); w.0});
    println!("{:?}", <W as Default>::default().0);
}
}
mod deref_mut_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn deref_mut(&mut self) -> u8; } impl Own for W { fn deref_mut(&mut self) -> u8 { 9 } }
impl Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } } impl DerefMut for W { fn deref_mut(&mut self) -> &mut i32 { &mut self.0 } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", *DerefMut::deref_mut(&mut w));
    println!("{:?}", *<W as DerefMut>::deref_mut(&mut w));
}
}
mod deref_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn deref(&self) -> u8; } impl Own for W { fn deref(&self) -> u8 { 9 } }
impl Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", *Deref::deref(&w));
    println!("{:?}", *<W as Deref>::deref(&w));
}
}
mod eq_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn eq(&self, _: &W) -> u8; } impl Own for W { fn eq(&self, _: &W) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", PartialEq::eq(&w, &W(5)));
    println!("{:?}", <W as PartialEq>::eq(&w, &W(4)));
}
}
mod extend_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn extend(&mut self, _: Vec<i32>) -> u8; } impl Own for W { fn extend(&mut self, _: Vec<i32>) -> u8 { 9 } }
impl Extend<i32> for W { fn extend<I: IntoIterator<Item = i32>>(&mut self, i: I) { for x in i { self.0 += x } } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", {Extend::extend(&mut w, vec![1, 2]); w.0});
    println!("{:?}", {<W as Extend<i32>>::extend(&mut w, vec![1, 2]); w.0});
}
}
mod from_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn from(_: i32) -> u8; } impl Own for W { fn from(_: i32) -> u8 { 9 } }
impl From<i32> for W { fn from(i: i32) -> W { W(i) } }
pub fn main() {
    
    println!("{:?}", {let w: W = From::from(4); w.0});
    println!("{:?}", <W as From<i32>>::from(4).0);
}
}
mod index_mut_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn index_mut(&mut self, _: usize) -> u8; } impl Own for W { fn index_mut(&mut self, _: usize) -> u8 { 9 } }
impl Index<usize> for W { type Output = i32; fn index(&self, _: usize) -> &i32 { &self.0 } } impl IndexMut<usize> for W { fn index_mut(&mut self, _: usize) -> &mut i32 { &mut self.0 } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", *IndexMut::index_mut(&mut w, 0));
    println!("{:?}", *<W as IndexMut<usize>>::index_mut(&mut w, 0));
}
}
mod index_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn index(&self, _: usize) -> u8; } impl Own for W { fn index(&self, _: usize) -> u8 { 9 } }
impl Index<usize> for W { type Output = i32; fn index(&self, _: usize) -> &i32 { &self.0 } }
pub fn main() {
    let w = W(5);
    println!("{:?}", *Index::index(&w, 0));
    println!("{:?}", *<W as Index<usize>>::index(&w, 0));
}
}
mod into_iter_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn into_iter(self) -> u8; } impl Own for W { fn into_iter(self) -> u8 { 9 } }
impl IntoIterator for W { type Item = i32; type IntoIter = std::vec::IntoIter<i32>; fn into_iter(self) -> std::vec::IntoIter<i32> { vec![self.0].into_iter() } }
pub fn main() {
    
    println!("{:?}", IntoIterator::into_iter(W(5)).next());
    println!("{:?}", <W as IntoIterator>::into_iter(W(5)).next());
}
}
mod into_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn into(self) -> u8; } impl Own for W { fn into(self) -> u8 { 9 } }
impl From<W> for i32 { fn from(w: W) -> i32 { w.0 } }
pub fn main() {
    
    println!("{:?}", {let i: i32 = Into::into(W(5)); i});
    println!("{:?}", <W as Into<i32>>::into(W(6)));
}
}
mod next_back_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn next_back(&mut self) -> u8; } impl Own for W { fn next_back(&mut self) -> u8 { 9 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { None } } impl DoubleEndedIterator for W { fn next_back(&mut self) -> Option<i32> { Some(self.0) } }
pub fn main() {
    let mut w = W(0);
    println!("{:?}", DoubleEndedIterator::next_back(&mut w));
    println!("{:?}", <W as DoubleEndedIterator>::next_back(&mut w));
}
}
mod next_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn next(&mut self) -> u8; } impl Own for W { fn next(&mut self) -> u8 { 9 } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { if self.0 >= 3 { None } else { self.0 += 1; Some(self.0) } } }
pub fn main() {
    let mut w = W(0);
    println!("{:?}", Iterator::next(&mut w));
    println!("{:?}", <W as Iterator>::next(&mut w));
}
}
mod not_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn not(self) -> u8; } impl Own for W { fn not(self) -> u8 { 9 } }
impl Not for W { type Output = i32; fn not(self) -> i32 { !self.0 } }
pub fn main() {
    
    println!("{:?}", Not::not(W(5)));
    println!("{:?}", <W as Not>::not(W(5)));
}
}
mod partial_cmp_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn partial_cmp(&self, _: &W) -> u8; } impl Own for W { fn partial_cmp(&self, _: &W) -> u8 { 9 } }
impl PartialEq for W { fn eq(&self, o: &W) -> bool { self.0 == o.0 } } impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { o.0.partial_cmp(&self.0) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", PartialOrd::partial_cmp(&w, &W(4)));
    println!("{:?}", <W as PartialOrd>::partial_cmp(&w, &W(4)));
}
}
mod to_string_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn to_string(&self) -> u8; } impl Own for W { fn to_string(&self) -> u8 { 9 } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "disp{}", self.0) } }
pub fn main() {
    let w = W(5);
    println!("{:?}", ToString::to_string(&w));
    println!("{:?}", <W as ToString>::to_string(&w));
}
}
mod write_str_ta {
use std::ops::{Index,IndexMut,Deref,DerefMut,Not};use std::fmt::Write;
#[allow(dead_code)]struct W(i32);
trait Own { fn write_str(&mut self, _: &str) -> u8; } impl Own for W { fn write_str(&mut self, _: &str) -> u8 { 9 } }
impl Write for W { fn write_str(&mut self, s: &str) -> std::fmt::Result { self.0 += s.len() as i32; Ok(()) } }
pub fn main() {
    let mut w = W(5);
    println!("{:?}", {Write::write_str(&mut w, "ab").unwrap(); w.0});
    println!("{:?}", {<W as Write>::write_str(&mut w, "ab").unwrap(); w.0});
}
}
fn main() {
    println!("-- add_assign_sah"); add_assign_sah::main();
    println!("-- add_sah"); add_sah::main();
    println!("-- as_ref_sah"); as_ref_sah::main();
    println!("-- borrow_sah"); borrow_sah::main();
    println!("-- call_sah"); call_sah::main();
    println!("-- clone_sad"); clone_sad::main();
    println!("-- clone_sah"); clone_sah::main();
    println!("-- cmp_sad"); cmp_sad::main();
    println!("-- cmp_sah"); cmp_sah::main();
    println!("-- default_sad"); default_sad::main();
    println!("-- default_sah"); default_sah::main();
    println!("-- deref_mut_sah"); deref_mut_sah::main();
    println!("-- deref_sah"); deref_sah::main();
    println!("-- drop_sah"); drop_sah::main();
    println!("-- eq_sad"); eq_sad::main();
    println!("-- eq_sah"); eq_sah::main();
    println!("-- fmt_sah"); fmt_sah::main();
    println!("-- from_iter_sah"); from_iter_sah::main();
    println!("-- from_sah"); from_sah::main();
    println!("-- from_str_gah"); from_str_gah::main();
    println!("-- from_str_hah"); from_str_hah::main();
    println!("-- from_str_sah"); from_str_sah::main();
    println!("-- hash_sad"); hash_sad::main();
    println!("-- hash_sah"); hash_sah::main();
    println!("-- index_mut_sah"); index_mut_sah::main();
    println!("-- index_sah"); index_sah::main();
    println!("-- into_iter_sah"); into_iter_sah::main();
    println!("-- into_sah"); into_sah::main();
    println!("-- neg_sah"); neg_sah::main();
    println!("-- next_sah"); next_sah::main();
    println!("-- not_sah"); not_sah::main();
    println!("-- partial_cmp_sad"); partial_cmp_sad::main();
    println!("-- partial_cmp_sah"); partial_cmp_sah::main();
    println!("-- poll_sah"); poll_sah::main();
    println!("-- source_sah"); source_sah::main();
    println!("-- sum_sah"); sum_sah::main();
    println!("-- to_string_gah"); to_string_gah::main();
    println!("-- to_string_hah"); to_string_hah::main();
    println!("-- to_string_sah"); to_string_sah::main();
    println!("-- try_from_sah"); try_from_sah::main();
    println!("-- write_sah"); write_sah::main();
    println!("-- write_str_gah"); write_str_gah::main();
    println!("-- write_str_hah"); write_str_hah::main();
    println!("-- write_str_sah"); write_str_sah::main();
    println!("-- as_ref_ta"); as_ref_ta::main();
    println!("-- borrow_ta"); borrow_ta::main();
    println!("-- clone_ta"); clone_ta::main();
    println!("-- cmp_ta"); cmp_ta::main();
    println!("-- default_ta"); default_ta::main();
    println!("-- deref_mut_ta"); deref_mut_ta::main();
    println!("-- deref_ta"); deref_ta::main();
    println!("-- eq_ta"); eq_ta::main();
    println!("-- extend_ta"); extend_ta::main();
    println!("-- from_ta"); from_ta::main();
    println!("-- index_mut_ta"); index_mut_ta::main();
    println!("-- index_ta"); index_ta::main();
    println!("-- into_iter_ta"); into_iter_ta::main();
    println!("-- into_ta"); into_ta::main();
    println!("-- next_back_ta"); next_back_ta::main();
    println!("-- next_ta"); next_ta::main();
    println!("-- not_ta"); not_ta::main();
    println!("-- partial_cmp_ta"); partial_cmp_ta::main();
    println!("-- to_string_ta"); to_string_ta::main();
    println!("-- write_str_ta"); write_str_ta::main();
}
