// `w.m()` where std has a trait with a method `m`, imported or not, beside a method `m` of the program's
#![allow(warnings)]
mod add_assign_htm0 {
struct W(i32);
impl std::ops::AddAssign for W { fn add_assign(&mut self, o: W) {} }
trait T9 { fn add_assign(&mut self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add_assign(&mut self, o: W) -> u8 { 9 } }
pub fn main() { let x = W(1).add_assign(W(1)); println!("{}", x); }
}
mod add_assign_htm2 {
struct W(i32);
impl std::ops::AddAssign for W { fn add_assign(&mut self, o: W) {} }
trait T9 { fn add_assign(&mut self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add_assign(&mut self, o: W) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.add_assign(W(1))); }
}
mod add_assign_htm3 {
struct W(i32);
impl std::ops::AddAssign for W { fn add_assign(&mut self, o: W) {} }
trait T9 { fn add_assign(&mut self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add_assign(&mut self, o: W) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.add_assign(W(1)); println!("{}", x); }
}
mod add_assign_htr3 {
struct W(i32);
impl std::ops::AddAssign for W { fn add_assign(&mut self, o: W) {} }
trait T9 { fn add_assign(&self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add_assign(&self, o: W) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.add_assign(W(1)); println!("{}", x); }
}
mod add_htm0 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(&mut self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(&mut self, o: W) -> u8 { 9 } }
pub fn main() { let x = W(1).add(W(1)); println!("{}", x); }
}
mod add_htm2 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(&mut self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(&mut self, o: W) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.add(W(1))); }
}
mod add_htr0 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(&self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(&self, o: W) -> u8 { 9 } }
pub fn main() { let x = W(1).add(W(1)); println!("{}", x); }
}
mod add_htr1 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(&self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(&self, o: W) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.add(W(1))); }
}
mod add_htr2 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(&self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(&self, o: W) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.add(W(1))); }
}
mod add_htr3 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(&self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(&self, o: W) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.add(W(1)); println!("{}", x); }
}
mod add_htr5 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(&self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(&self, o: W) -> u8 { 9 } }
pub fn main() { let w = Box::new(W(1)); println!("{}", w.add(W(1))); }
}
mod add_htv0 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(self, o: W) -> u8 { 9 } }
pub fn main() { let x = W(1).add(W(1)); println!("{}", x); }
}
mod add_htv1 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(self, o: W) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.add(W(1))); }
}
mod add_htv2 {
struct W(i32);
impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { o } }
trait T9 { fn add(self, o: W) -> u8 where Self: Sized; } impl T9 for W { fn add(self, o: W) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.add(W(1))); }
}
mod borrow_htr0 {
struct W(i32);
impl std::borrow::Borrow<str> for W { fn borrow(&self) -> &str { "d" } }
trait T9 { fn borrow(&self) -> u8 where Self: Sized; } impl T9 for W { fn borrow(&self) -> u8 { 9 } }
pub fn main() { let x = W(1).borrow(); println!("{}", x); }
}
mod borrow_htr1 {
struct W(i32);
impl std::borrow::Borrow<str> for W { fn borrow(&self) -> &str { "d" } }
trait T9 { fn borrow(&self) -> u8 where Self: Sized; } impl T9 for W { fn borrow(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.borrow()); }
}
mod borrow_htr2 {
struct W(i32);
impl std::borrow::Borrow<str> for W { fn borrow(&self) -> &str { "d" } }
trait T9 { fn borrow(&self) -> u8 where Self: Sized; } impl T9 for W { fn borrow(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.borrow()); }
}
mod borrow_htr3 {
struct W(i32);
impl std::borrow::Borrow<str> for W { fn borrow(&self) -> &str { "d" } }
trait T9 { fn borrow(&self) -> u8 where Self: Sized; } impl T9 for W { fn borrow(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.borrow(); println!("{}", x); }
}
mod borrow_htr4 {
struct W(i32);
impl std::borrow::Borrow<str> for W { fn borrow(&self) -> &str { "d" } }
trait T9 { fn borrow(&self) -> u8 where Self: Sized; } impl T9 for W { fn borrow(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); let r = &w; let x = r.borrow(); println!("{}", x + 1); }
}
mod deref_htr0 {
struct W(i32);
impl std::ops::Deref for W { type Target = str; fn deref(&self) -> &str { "d" } }
trait T9 { fn deref(&self) -> u8 where Self: Sized; } impl T9 for W { fn deref(&self) -> u8 { 9 } }
pub fn main() { let x = W(1).deref(); println!("{}", x); }
}
mod deref_htr1 {
struct W(i32);
impl std::ops::Deref for W { type Target = str; fn deref(&self) -> &str { "d" } }
trait T9 { fn deref(&self) -> u8 where Self: Sized; } impl T9 for W { fn deref(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.deref()); }
}
mod deref_htr2 {
struct W(i32);
impl std::ops::Deref for W { type Target = str; fn deref(&self) -> &str { "d" } }
trait T9 { fn deref(&self) -> u8 where Self: Sized; } impl T9 for W { fn deref(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.deref()); }
}
mod deref_htr3 {
struct W(i32);
impl std::ops::Deref for W { type Target = str; fn deref(&self) -> &str { "d" } }
trait T9 { fn deref(&self) -> u8 where Self: Sized; } impl T9 for W { fn deref(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.deref(); println!("{}", x); }
}
mod deref_htr4 {
struct W(i32);
impl std::ops::Deref for W { type Target = str; fn deref(&self) -> &str { "d" } }
trait T9 { fn deref(&self) -> u8 where Self: Sized; } impl T9 for W { fn deref(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); let r = &w; let x = r.deref(); println!("{}", x + 1); }
}
mod hash_him0 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
impl W { fn hash(&mut self) -> u8 { 9 } }
pub fn main() { let x = W(1).hash(); println!("{}", x); }
}
mod hash_him2 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
impl W { fn hash(&mut self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.hash()); }
}
mod hash_htm0 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&mut self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&mut self) -> u8 { 9 } }
pub fn main() { let x = W(1).hash(); println!("{}", x); }
}
mod hash_htm2 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&mut self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&mut self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.hash()); }
}
mod hash_htr0 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&self) -> u8 { 9 } }
pub fn main() { let x = W(1).hash(); println!("{}", x); }
}
mod hash_htr1 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.hash()); }
}
mod hash_htr2 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.hash()); }
}
mod hash_htr3 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.hash(); println!("{}", x); }
}
mod hash_htr4 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); let r = &w; let x = r.hash(); println!("{}", x + 1); }
}
mod hash_htr5 {
struct W(i32);
impl std::hash::Hash for W { fn hash<H: std::hash::Hasher>(&self, h: &mut H) {} }
trait T9 { fn hash(&self) -> u8 where Self: Sized; } impl T9 for W { fn hash(&self) -> u8 { 9 } }
pub fn main() { let w = Box::new(W(1)); println!("{}", w.hash()); }
}
mod index_him0 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
impl W { fn index(&mut self) -> u8 { 9 } }
pub fn main() { let x = W(1).index(); println!("{}", x); }
}
mod index_him2 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
impl W { fn index(&mut self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.index()); }
}
mod index_htm0 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&mut self) -> u8 where Self: Sized; } impl T9 for W { fn index(&mut self) -> u8 { 9 } }
pub fn main() { let x = W(1).index(); println!("{}", x); }
}
mod index_htm2 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&mut self) -> u8 where Self: Sized; } impl T9 for W { fn index(&mut self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.index()); }
}
mod index_htr0 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&self) -> u8 where Self: Sized; } impl T9 for W { fn index(&self) -> u8 { 9 } }
pub fn main() { let x = W(1).index(); println!("{}", x); }
}
mod index_htr1 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&self) -> u8 where Self: Sized; } impl T9 for W { fn index(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.index()); }
}
mod index_htr2 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&self) -> u8 where Self: Sized; } impl T9 for W { fn index(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.index()); }
}
mod index_htr3 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&self) -> u8 where Self: Sized; } impl T9 for W { fn index(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.index(); println!("{}", x); }
}
mod index_htr4 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&self) -> u8 where Self: Sized; } impl T9 for W { fn index(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); let r = &w; let x = r.index(); println!("{}", x + 1); }
}
mod index_htr5 {
struct W(i32);
impl std::ops::Index<u8> for W { type Output = str; fn index(&self, i: u8) -> &str { "d" } }
trait T9 { fn index(&self) -> u8 where Self: Sized; } impl T9 for W { fn index(&self) -> u8 { 9 } }
pub fn main() { let w = Box::new(W(1)); println!("{}", w.index()); }
}
mod into_iter_htr4 {
struct W(i32);
impl IntoIterator for W { type Item = i32; type IntoIter = std::vec::IntoIter<i32>; fn into_iter(self) -> std::vec::IntoIter<i32> { vec![].into_iter() } }
trait T9 { fn into_iter(&self) -> u8 where Self: Sized; } impl T9 for W { fn into_iter(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); let r = &w; let x = r.into_iter(); println!("{}", x + 1); }
}
mod lt_him1 {
struct W(i32);
impl PartialEq for W { fn eq(&self, o: &W) -> bool { false } } impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { None } }
impl W { fn lt(&mut self, o: &W) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.lt(&W(1))); }
}
mod lt_htm1 {
struct W(i32);
impl PartialEq for W { fn eq(&self, o: &W) -> bool { false } } impl PartialOrd for W { fn partial_cmp(&self, o: &W) -> Option<std::cmp::Ordering> { None } }
trait T9 { fn lt(&mut self, o: &W) -> u8 where Self: Sized; } impl T9 for W { fn lt(&mut self, o: &W) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.lt(&W(1))); }
}
mod ne_him1 {
struct W(i32);
impl PartialEq for W { fn eq(&self, o: &W) -> bool { false } }
impl W { fn ne(&mut self, o: &W) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.ne(&W(1))); }
}
mod ne_htm1 {
struct W(i32);
impl PartialEq for W { fn eq(&self, o: &W) -> bool { false } }
trait T9 { fn ne(&mut self, o: &W) -> u8 where Self: Sized; } impl T9 for W { fn ne(&mut self, o: &W) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.ne(&W(1))); }
}
mod neg_htm0 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(&mut self) -> u8 where Self: Sized; } impl T9 for W { fn neg(&mut self) -> u8 { 9 } }
pub fn main() { let x = W(1).neg(); println!("{}", x); }
}
mod neg_htm2 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(&mut self) -> u8 where Self: Sized; } impl T9 for W { fn neg(&mut self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.neg()); }
}
mod neg_htr0 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(&self) -> u8 where Self: Sized; } impl T9 for W { fn neg(&self) -> u8 { 9 } }
pub fn main() { let x = W(1).neg(); println!("{}", x); }
}
mod neg_htr1 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(&self) -> u8 where Self: Sized; } impl T9 for W { fn neg(&self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.neg()); }
}
mod neg_htr2 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(&self) -> u8 where Self: Sized; } impl T9 for W { fn neg(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.neg()); }
}
mod neg_htr3 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(&self) -> u8 where Self: Sized; } impl T9 for W { fn neg(&self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.neg(); println!("{}", x); }
}
mod neg_htr5 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(&self) -> u8 where Self: Sized; } impl T9 for W { fn neg(&self) -> u8 { 9 } }
pub fn main() { let w = Box::new(W(1)); println!("{}", w.neg()); }
}
mod neg_htv0 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(self) -> u8 where Self: Sized; } impl T9 for W { fn neg(self) -> u8 { 9 } }
pub fn main() { let x = W(1).neg(); println!("{}", x); }
}
mod neg_htv1 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(self) -> u8 where Self: Sized; } impl T9 for W { fn neg(self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.neg()); }
}
mod neg_htv2 {
struct W(i32);
impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { self } }
trait T9 { fn neg(self) -> u8 where Self: Sized; } impl T9 for W { fn neg(self) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.neg()); }
}
mod read_hir3 {
struct W(i32);
impl std::io::Read for W { fn read(&mut self, o: &mut [u8]) -> std::io::Result<usize> { Ok(0) } }
impl W { fn read(&self, o: &mut [u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.read(&mut [0u8; 2]); println!("{}", x); }
}
mod read_htm0 {
struct W(i32);
impl std::io::Read for W { fn read(&mut self, o: &mut [u8]) -> std::io::Result<usize> { Ok(0) } }
trait T9 { fn read(&mut self, o: &mut [u8]) -> u8 where Self: Sized; } impl T9 for W { fn read(&mut self, o: &mut [u8]) -> u8 { 9 } }
pub fn main() { let x = W(1).read(&mut [0u8; 2]); println!("{}", x); }
}
mod read_htm2 {
struct W(i32);
impl std::io::Read for W { fn read(&mut self, o: &mut [u8]) -> std::io::Result<usize> { Ok(0) } }
trait T9 { fn read(&mut self, o: &mut [u8]) -> u8 where Self: Sized; } impl T9 for W { fn read(&mut self, o: &mut [u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.read(&mut [0u8; 2])); }
}
mod read_htm3 {
struct W(i32);
impl std::io::Read for W { fn read(&mut self, o: &mut [u8]) -> std::io::Result<usize> { Ok(0) } }
trait T9 { fn read(&mut self, o: &mut [u8]) -> u8 where Self: Sized; } impl T9 for W { fn read(&mut self, o: &mut [u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.read(&mut [0u8; 2]); println!("{}", x); }
}
mod read_htr3 {
struct W(i32);
impl std::io::Read for W { fn read(&mut self, o: &mut [u8]) -> std::io::Result<usize> { Ok(0) } }
trait T9 { fn read(&self, o: &mut [u8]) -> u8 where Self: Sized; } impl T9 for W { fn read(&self, o: &mut [u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.read(&mut [0u8; 2]); println!("{}", x); }
}
mod to_string_him1 {
struct W(i32);
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("d") } }
impl W { fn to_string(&mut self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.to_string()); }
}
mod to_string_htm1 {
struct W(i32);
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("d") } }
trait T9 { fn to_string(&mut self) -> u8 where Self: Sized; } impl T9 for W { fn to_string(&mut self) -> u8 { 9 } }
pub fn main() { let w = W(1); println!("{}", w.to_string()); }
}
mod write_hir3 {
struct W(i32);
impl std::io::Write for W { fn write(&mut self, o: &[u8]) -> std::io::Result<usize> { Ok(0) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
impl W { fn write(&self, o: &[u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.write(b"q"); println!("{}", x); }
}
mod write_htm0 {
struct W(i32);
impl std::io::Write for W { fn write(&mut self, o: &[u8]) -> std::io::Result<usize> { Ok(0) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
trait T9 { fn write(&mut self, o: &[u8]) -> u8 where Self: Sized; } impl T9 for W { fn write(&mut self, o: &[u8]) -> u8 { 9 } }
pub fn main() { let x = W(1).write(b"q"); println!("{}", x); }
}
mod write_htm2 {
struct W(i32);
impl std::io::Write for W { fn write(&mut self, o: &[u8]) -> std::io::Result<usize> { Ok(0) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
trait T9 { fn write(&mut self, o: &[u8]) -> u8 where Self: Sized; } impl T9 for W { fn write(&mut self, o: &[u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.write(b"q")); }
}
mod write_htm3 {
struct W(i32);
impl std::io::Write for W { fn write(&mut self, o: &[u8]) -> std::io::Result<usize> { Ok(0) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
trait T9 { fn write(&mut self, o: &[u8]) -> u8 where Self: Sized; } impl T9 for W { fn write(&mut self, o: &[u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.write(b"q"); println!("{}", x); }
}
mod write_htr3 {
struct W(i32);
impl std::io::Write for W { fn write(&mut self, o: &[u8]) -> std::io::Result<usize> { Ok(0) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
trait T9 { fn write(&self, o: &[u8]) -> u8 where Self: Sized; } impl T9 for W { fn write(&self, o: &[u8]) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.write(b"q"); println!("{}", x); }
}
mod write_str_hir3 {
struct W(i32);
impl std::fmt::Write for W { fn write_str(&mut self, o: &str) -> std::fmt::Result { Ok(()) } }
impl W { fn write_str(&self, o: &str) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.write_str("q"); println!("{}", x); }
}
mod write_str_htm0 {
struct W(i32);
impl std::fmt::Write for W { fn write_str(&mut self, o: &str) -> std::fmt::Result { Ok(()) } }
trait T9 { fn write_str(&mut self, o: &str) -> u8 where Self: Sized; } impl T9 for W { fn write_str(&mut self, o: &str) -> u8 { 9 } }
pub fn main() { let x = W(1).write_str("q"); println!("{}", x); }
}
mod write_str_htm2 {
struct W(i32);
impl std::fmt::Write for W { fn write_str(&mut self, o: &str) -> std::fmt::Result { Ok(()) } }
trait T9 { fn write_str(&mut self, o: &str) -> u8 where Self: Sized; } impl T9 for W { fn write_str(&mut self, o: &str) -> u8 { 9 } }
pub fn main() { let mut w = W(1); println!("{}", w.write_str("q")); }
}
mod write_str_htm3 {
struct W(i32);
impl std::fmt::Write for W { fn write_str(&mut self, o: &str) -> std::fmt::Result { Ok(()) } }
trait T9 { fn write_str(&mut self, o: &str) -> u8 where Self: Sized; } impl T9 for W { fn write_str(&mut self, o: &str) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.write_str("q"); println!("{}", x); }
}
mod write_str_htr3 {
struct W(i32);
impl std::fmt::Write for W { fn write_str(&mut self, o: &str) -> std::fmt::Result { Ok(()) } }
trait T9 { fn write_str(&self, o: &str) -> u8 where Self: Sized; } impl T9 for W { fn write_str(&self, o: &str) -> u8 { 9 } }
pub fn main() { let mut w = W(1); let r = &mut w; let x: u8 = r.write_str("q"); println!("{}", x); }
}
mod add_no_met_imp_w {
trait Src {}
trait Same { fn add(self, o: i32) -> u8 where Self: Sized; }
impl<T: Src> Same for T { fn add(self, o: i32) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.add(1));
}
}
mod add_std_met_imp_w {
trait Src {}
trait Same { fn add(self, o: i32) -> u8 where Self: Sized; }
impl<T: Src> Same for T { fn add(self, o: i32) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::ops::Add<i32> for W { type Output = i32; fn add(self, o: i32) -> i32 { o } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.add(1));
}
}
mod as_ref_no_met_def_r {
trait Src {}
trait Same { fn as_ref(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).as_ref());
}
}
mod as_ref_no_met_imp_w {
trait Src {}
trait Same { fn as_ref(&self) -> u8; }
impl<T: Src> Same for T { fn as_ref(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.as_ref());
}
}
mod as_ref_std_un_def_w {
trait Src {}
trait Same { fn as_ref(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl AsRef<i32> for W { fn as_ref(&self) -> &i32 { &self.0 } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.as_ref());
}
}
mod borrow_no_met_def_r {
trait Src {}
trait Same { fn borrow(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).borrow());
}
}
mod borrow_no_met_imp_w {
trait Src {}
trait Same { fn borrow(&self) -> u8; }
impl<T: Src> Same for T { fn borrow(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.borrow());
}
}
mod borrow_std_met_def_r {
trait Src {}
trait Same { fn borrow(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::borrow::Borrow<i32> for W { fn borrow(&self) -> &i32 { &self.0 } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).borrow());
}
}
mod borrow_std_met_imp_w {
trait Src {}
trait Same { fn borrow(&self) -> u8; }
impl<T: Src> Same for T { fn borrow(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::borrow::Borrow<i32> for W { fn borrow(&self) -> &i32 { &self.0 } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.borrow());
}
}
mod clone_no_met_def_r {
trait Src {}
trait Same { fn clone(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).clone());
}
}
mod clone_no_met_imp_w {
trait Src {}
trait Same { fn clone(&self) -> u8; }
impl<T: Src> Same for T { fn clone(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.clone());
}
}
mod clone_std_un_def_w {
trait Src {}
trait Same { fn clone(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(Clone)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.clone());
}
}
mod cmp_no_met_def_r {
trait Src {}
trait Same { fn cmp(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).cmp(&W(2)));
}
}
mod cmp_no_met_imp_w {
trait Src {}
trait Same { fn cmp(&self, o: &W) -> u8; }
impl<T: Src> Same for T { fn cmp(&self, o: &W) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.cmp(&W(2)));
}
}
mod cmp_std_un_def_w {
trait Src {}
trait Same { fn cmp(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.cmp(&W(2)));
}
}
mod deref_no_met_def_r {
trait Src {}
trait Same { fn deref(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).deref());
}
}
mod deref_no_met_imp_w {
trait Src {}
trait Same { fn deref(&self) -> u8; }
impl<T: Src> Same for T { fn deref(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.deref());
}
}
mod deref_std_met_def_r {
trait Src {}
trait Same { fn deref(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::ops::Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).deref());
}
}
mod deref_std_met_imp_w {
trait Src {}
trait Same { fn deref(&self) -> u8; }
impl<T: Src> Same for T { fn deref(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::ops::Deref for W { type Target = i32; fn deref(&self) -> &i32 { &self.0 } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.deref());
}
}
mod eq_no_met_def_r {
trait Src {}
trait Same { fn eq(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).eq(&W(2)));
}
}
mod eq_no_met_imp_w {
trait Src {}
trait Same { fn eq(&self, o: &W) -> u8; }
impl<T: Src> Same for T { fn eq(&self, o: &W) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.eq(&W(2)));
}
}
mod eq_std_un_def_w {
trait Src {}
trait Same { fn eq(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(PartialEq)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.eq(&W(2)));
}
}
mod index_no_met_def_r {
trait Src {}
trait Same { fn index(&self, o: usize) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).index(1));
}
}
mod index_no_met_imp_w {
trait Src {}
trait Same { fn index(&self, o: usize) -> u8; }
impl<T: Src> Same for T { fn index(&self, o: usize) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.index(1));
}
}
mod index_std_met_def_r {
trait Src {}
trait Same { fn index(&self, o: usize) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::ops::Index<usize> for W { type Output = i32; fn index(&self, o: usize) -> &i32 { &self.0 } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).index(1));
}
}
mod index_std_met_imp_w {
trait Src {}
trait Same { fn index(&self, o: usize) -> u8; }
impl<T: Src> Same for T { fn index(&self, o: usize) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::ops::Index<usize> for W { type Output = i32; fn index(&self, o: usize) -> &i32 { &self.0 } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.index(1));
}
}
mod into_iter_no_met_imp_w {
trait Src {}
trait Same { fn into_iter(self) -> u8 where Self: Sized; }
impl<T: Src> Same for T { fn into_iter(self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.into_iter());
}
}
mod into_iter_std_un_def_w {
trait Src {}
trait Same { fn into_iter(self) -> u8 where Self: Sized { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl IntoIterator for W { type Item = i32; type IntoIter = std::vec::IntoIter<i32>; fn into_iter(self) -> std::vec::IntoIter<i32> { Vec::new().into_iter() } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.into_iter());
}
}
mod lt_no_met_def_r {
trait Src {}
trait Same { fn lt(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).lt(&W(2)));
}
}
mod lt_no_met_imp_w {
trait Src {}
trait Same { fn lt(&self, o: &W) -> u8; }
impl<T: Src> Same for T { fn lt(&self, o: &W) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.lt(&W(2)));
}
}
mod lt_std_un_def_w {
trait Src {}
trait Same { fn lt(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(PartialEq, PartialOrd)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.lt(&W(2)));
}
}
mod max_no_met_imp_w {
trait Src {}
trait Same { fn max(self, o: W) -> u8 where Self: Sized; }
impl<T: Src> Same for T { fn max(self, o: W) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.max(W(2)));
}
}
mod max_std_un_def_w {
trait Src {}
trait Same { fn max(self, o: W) -> u8 where Self: Sized { 9 } }
impl<T: Src> Same for T {}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.max(W(2)));
}
}
mod ne_no_met_def_r {
trait Src {}
trait Same { fn ne(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).ne(&W(2)));
}
}
mod ne_no_met_imp_w {
trait Src {}
trait Same { fn ne(&self, o: &W) -> u8; }
impl<T: Src> Same for T { fn ne(&self, o: &W) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.ne(&W(2)));
}
}
mod ne_std_un_def_w {
trait Src {}
trait Same { fn ne(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(PartialEq)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.ne(&W(2)));
}
}
mod neg_no_met_imp_w {
trait Src {}
trait Same { fn neg(self) -> u8 where Self: Sized; }
impl<T: Src> Same for T { fn neg(self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.neg());
}
}
mod neg_std_met_imp_w {
trait Src {}
trait Same { fn neg(self) -> u8 where Self: Sized; }
impl<T: Src> Same for T { fn neg(self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::ops::Neg for W { type Output = i32; fn neg(self) -> i32 { 5 } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.neg());
}
}
mod next_no_met_def_r {
trait Src {}
trait Same { fn next(&mut self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&mut w).next());
}
}
mod next_no_met_imp_w {
trait Src {}
trait Same { fn next(&mut self) -> u8; }
impl<T: Src> Same for T { fn next(&mut self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.next());
}
}
mod next_std_un_def_w {
trait Src {}
trait Same { fn next(&mut self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Iterator for W { type Item = i32; fn next(&mut self) -> Option<i32> { Some(self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.next());
}
}
mod partial_cmp_no_met_def_r {
trait Src {}
trait Same { fn partial_cmp(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).partial_cmp(&W(2)));
}
}
mod partial_cmp_no_met_imp_w {
trait Src {}
trait Same { fn partial_cmp(&self, o: &W) -> u8; }
impl<T: Src> Same for T { fn partial_cmp(&self, o: &W) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.partial_cmp(&W(2)));
}
}
mod partial_cmp_std_un_def_w {
trait Src {}
trait Same { fn partial_cmp(&self, o: &W) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(PartialEq, PartialOrd)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.partial_cmp(&W(2)));
}
}
mod to_owned_no_met_def_r {
trait Src {}
trait Same { fn to_owned(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).to_owned());
}
}
mod to_owned_no_met_imp_w {
trait Src {}
trait Same { fn to_owned(&self) -> u8; }
impl<T: Src> Same for T { fn to_owned(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.to_owned());
}
}
mod to_owned_std_un_def_w {
trait Src {}
trait Same { fn to_owned(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(Clone)]
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.to_owned());
}
}
mod to_string_no_met_def_r {
trait Src {}
trait Same { fn to_string(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", (&w).to_string());
}
}
mod to_string_no_met_imp_w {
trait Src {}
trait Same { fn to_string(&self) -> u8; }
impl<T: Src> Same for T { fn to_string(&self) -> u8 { 9 } }
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl Src for W {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.to_string());
}
}
mod to_string_std_un_def_w {
trait Src {}
trait Same { fn to_string(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
struct W(i32);
impl std::fmt::Debug for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }
impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("d") } }
struct Z; impl Src for Z {}
pub fn main() {
    let mut w = W(1);
    println!("{:?}", w.to_string());
}
}
mod b1 {
pub struct V(Vec<i32>); impl std::ops::Add<i32> for V { type Output = V; fn add(self, _: i32) -> V { self } } impl V { fn add(&mut self, o: usize) -> usize { self.0.push(o as i32); o } fn len(&self) -> usize { self.0.len() } }
pub fn main() { let mut v = V(vec![1, 2]); let n = v.add(v.len()); println!("{} {:?}", n, v.0); let r = &mut v; r.add(r.len()); r.add(r.len()); println!("{:?}", v.0); }
}
mod b2 {
#[derive(Clone)] pub struct V(Vec<i32>); impl V { fn hash(&mut self, o: usize) -> &mut V { self.0.push(o as i32); self } } impl std::hash::Hash for V { fn hash<H: std::hash::Hasher>(&self, h: &mut H) { self.0.hash(h) } }
pub fn main() { let mut v = V(vec![1, 2]); v.hash(3).hash(4); println!("{:?}", v.0); }
}
mod b3 {
pub struct V(Vec<i32>); impl V { fn index(&mut self, i: usize) -> &mut i32 { &mut self.0[i] } } impl std::ops::Index<usize> for V { type Output = i32; fn index(&self, i: usize) -> &i32 { &self.0[i] } }
pub fn main() { let mut v = V(vec![1, 2]); *v.index(1) = 5; println!("{} {}", v[1], v.0.len()); let mut b = Box::new(V(vec![1])); *b.index(0) += 3; println!("{}", b[0]); }
}
mod b4 {
pub struct V(Vec<i32>); impl V { fn index(&self, i: usize) -> Option<&i32> { self.0.get(i) } } impl std::ops::Index<usize> for V { type Output = i32; fn index(&self, i: usize) -> &i32 { &self.0[i] } }
struct H { v: V } impl H { fn f(&self) -> Option<&i32> { self.v.index(0) } fn g(&mut self) -> i32 { let x = self.v.index(1).copied(); x.unwrap_or(7) } }
pub fn main() { let mut h = H { v: V(vec![4]) }; println!("{:?}", h.f()); println!("{}", h.g()); }
}
mod b5 {
use std::fmt::Write; pub struct B(String); impl std::fmt::Write for B { fn write_str(&mut self, s: &str) -> std::fmt::Result { self.0.push_str(s); Ok(()) } } impl B { fn write(&mut self, s: &str) -> usize { self.0.push_str(s); s.len() } }
impl std::io::Write for B { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
pub fn main() { let mut b = B(String::new()); let n = b.write("ab"); b.write_str("cd").unwrap(); let r = &mut b; let k = r.write("xyz"); println!("{} {} {}", n, k, b.0); }
}
mod b6 {
pub struct B(Vec<u8>); impl std::io::Write for B { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.extend_from_slice(b); Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } } impl B { fn write(&self, x: i32) -> i32 { x + self.0.len() as i32 } fn flush(&mut self) -> i32 { self.0.clear(); 9 } }
pub fn main() { use std::io::Write; let mut b = B(vec![]); println!("{}", b.write(3)); (&mut b).write_all(b"abc").unwrap(); println!("{}", b.write(3)); let r = &mut b; println!("{}", r.write(b"q").unwrap()); println!("{}", b.flush()); }
}
mod c1 {
struct C(i32); impl C { fn borrow(&self) -> i32 { self.0 } fn borrow_mut(&mut self) -> &mut i32 { &mut self.0 } } impl std::borrow::Borrow<i32> for C { fn borrow(&self) -> &i32 { &self.0 } } pub fn main() { let mut c = C(1); *c.borrow_mut() += 1; println!("{}", c.borrow() + 1); }
}
mod c2 {
use std::cell::RefCell; use std::rc::Rc; use std::ops::Deref; struct W(Rc<RefCell<i32>>); impl Deref for W { type Target = RefCell<i32>; fn deref(&self) -> &RefCell<i32> { &self.0 } } impl W { fn borrow(&mut self) -> i32 { 9 } } pub fn main() { let mut w = W(Rc::new(RefCell::new(4))); println!("{}", w.borrow()); println!("{}", w.deref().borrow()); }
}
mod c3 {
struct R { p: usize } impl std::io::Read for R { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { b[0] = 7; self.p += 1; Ok(1) } } impl R { fn read(&mut self, n: usize) -> usize { self.p += n; self.p } } fn all<T: std::io::Read>(mut t: T) -> u8 { let mut b = [0u8; 2]; t.read(&mut b).unwrap(); b[0] } pub fn main() { let mut r = R { p: 0 }; println!("{}", r.read(5)); println!("{}", all(&mut r)); println!("{}", r.read(1)); }
}
mod c4 {
macro_rules! add { ($a:expr, $b:expr) => { $a.add($b) } }
pub struct W(pub i32); impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { W(self.0 + o.0) } } impl W { pub fn add(&self, o: i32) -> i32 { self.0 * 10 + o } }
pub fn main() {
    println!("{}", add!(W(1), 5));
    {
        use std::ops::Add;
        println!("{}", add!(W(1), W(5)).0);
    }
}
}
mod c5 {
pub struct W(pub i32); impl std::ops::Neg for W { type Output = W; fn neg(self) -> W { W(-self.0) } } trait N { fn neg(&self) -> i32; } impl N for W { fn neg(&self) -> i32 { 100 } } impl std::ops::Not for W { type Output = W; fn not(self) -> W { self } } trait O { fn not(self) -> i32; } impl O for W { fn not(self) -> i32 { 3 } } pub fn main() { println!("{} {}", W(1).neg(), (-W(2)).0); println!("{} {}", W(1).not(), (!W(2)).0); }
}
mod g1 {
use std::ops::Add; #[derive(Clone, Copy, Debug)] struct P<T>(T, T); impl<T: Add<Output = T>> Add for P<T> { type Output = P<T>; fn add(self, o: P<T>) -> P<T> { P(self.0 + o.0, self.1 + o.1) } } impl<T: Copy + Add<Output = T>> P<T> { fn add(&self, o: T) -> P<T> { P(self.0 + o, self.1 + o) } fn f(&self, o: T) -> P<T> { let r = self; r.add(o) } }
pub fn main() { let p = P(1, 2); println!("{:?}", p.add(P(1, 1))); println!("{:?}", p.f(4)); println!("{:?}", (&p).add(3)); }
}
mod g2 {
#[derive(Clone, Copy, Debug)] struct P<T>(T, T); impl<T: std::ops::Add<Output = T>> std::ops::Add for P<T> { type Output = P<T>; fn add(self, o: P<T>) -> P<T> { P(self.0 + o.0, self.1 + o.1) } } impl<T: Copy + std::ops::Add<Output = T>> P<T> { fn add(&self, o: T) -> P<T> { P(self.0 + o, self.1 + o) } fn f(&self, o: T) -> P<T> { let r = self; r.add(o) } fn g(self, o: T) -> P<T> { self.add(o) } }
fn h<T: Copy + std::ops::Add<Output = T>>(p: P<T>, t: T) -> P<T> { p.add(t) } pub fn main() { let p = P(1, 2); println!("{:?}", p.add(1)); println!("{:?}", p.f(4)); println!("{:?}", p.g(3)); println!("{:?}", h(p, 9)); }
}
mod p1 {
#[derive(Clone, Debug)] struct W(i32); impl W { fn clone(&mut self) -> i32 { 9 } fn to_owned(&mut self) -> i32 { 8 } } pub fn main() { let mut w = W(1); println!("{:?} {:?}", w.clone(), w.to_owned()); let r = &mut w; println!("{}", r.clone()); println!("{}", r.to_owned()); }
}
mod p2 {
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone, Copy)] struct W(i32); impl W { fn max(&self, _: W) -> i32 { 9 } fn cmp(&mut self, _: &W) -> i32 { 8 } } pub fn main() { let mut w = W(1); println!("{:?}", w.max(W(4))); println!("{:?}", w.cmp(&W(0))); let r = &w; println!("{}", r.max(W(3))); let q = &mut w; println!("{}", q.cmp(&W(3))); }
}
mod p3 {
struct W(i32); impl std::fmt::Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "d{}", self.0) } } impl W { fn to_string(&mut self) -> i32 { self.0 } } pub fn main() { let mut w = W(1); println!("{}", w.to_string().len()); let r = &mut w; println!("{}", r.to_string() + 1); }
}
mod p4 {
struct W(i32); impl From<W> for i64 { fn from(w: W) -> i64 { w.0 as i64 } } impl W { fn into(&self) -> u8 { 3 } fn try_into(&self) -> u8 { 4 } } pub fn main() { let x: i64 = W(1).into(); println!("{}", x); let y: i64 = W(7).try_into().unwrap(); println!("{}", y); let w = W(2); let r = &w; println!("{} {}", r.into(), r.try_into()); }
}
mod p5 {
trait T9 { fn clone(&self) -> i32; } #[derive(Clone)] struct W(i32); mod m { pub trait T8 { fn clone(&self) -> i32; } impl T8 for super::V { fn clone(&self) -> i32 { 5 } } } #[derive(Clone)] struct V(i32); impl T9 for i32 { fn clone(&self) -> i32 { 3 } } pub fn main() { let v = V(1); println!("{}", v.clone().0); println!("{}", W(3).clone().0); }
}
mod p7 {
trait T9: Sized { fn eq(self, o: &W) -> i32 { 5 } } #[derive(PartialEq)] struct W(i32); impl T9 for W {} pub fn main() { println!("{}", W(1).eq(&W(1))); }
}
mod s1 {
mod m {
use std::ops::Add;
#[derive(Clone, Copy, Debug)]
pub struct W(pub i32);
impl Add for W { type Output = W;
fn add(self, o: W) -> W { W(self.0 + o.0) } }
impl W {
pub fn add(&self, o: i32) -> i32 { self.0 * 10 + o } }
pub fn g(w: W) -> W { w.add(W(5)) }
}
use m::W;
pub fn main() { let w = W(1);
println!("{}", w.add(2));
println!("{:?}", m::g(w));
println!("{:?}", w + W(3));
}
}
mod s2 {
use std::ops::Add;
#[derive(Clone, Copy, Debug)]
pub struct W(pub i32);
impl Add for W { type Output = W;
fn add(self, o: W) -> W { W(self.0 + o.0) } }
impl W {
pub fn add(&self, o: i32) -> i32 { self.0 * 10 + o }
}
mod t {
use super::*;
pub fn g(w: W) -> W { w.add(W(5)) }
}
mod u {
use super::W;
pub fn g(w: W) -> i32 { w.add(5) }
}
pub fn main() { let w = W(1);
println!("{:?}", t::g(w));
println!("{:?}", u::g(w));
}
}
mod s3 {
#[derive(Clone, Copy, Debug)] pub struct W(pub i32); impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { if o.0 > 5 { return o; } self.add(W(9)) } } impl W { pub fn add(&self, o: i32) -> i32 { self.0 * 10 + o } fn f(self) -> i32 { self.add(1) } }
pub fn main() { let w = W(1); println!("{:?}", w + W(1)); println!("{}", w.f()); }
}
mod s4 {
pub struct W(pub i32);
impl std::ops::Add for W { type Output = W;
fn add(self, o: W) -> W { W(self.0 + o.0) } }
impl W {
pub fn add(&self, o: i32) -> i32 { self.0 * 10 + o } }
fn a(w: W) -> i32 {
use std::ops::Add;
w.add(W(5)).0 }
fn b(w: W) -> i32 { w.add(5) }
fn c(w: W) -> i32 { {
use std::ops::Add as _;
let _ = W(1).add(W(5)).0;
} w.add(7) }
pub fn main() { println!("{} {} {}", a(W(1)), b(W(1)), c(W(2)));
}
}
mod s5 {
mod ops2 {
pub use std::ops::Add as Plus;
pub use std::ops::Mul;
}
pub struct W(pub i32);
impl std::ops::Add for W { type Output = W;
fn add(self, o: W) -> W { W(self.0 + o.0) } }
impl std::ops::Mul for W { type Output = W;
fn mul(self, o: W) -> W { W(self.0 * o.0) } }
impl W {
pub fn add(&self, o: i32) -> i32 { self.0 * 10 + o }
fn mul(&self, o: i32) -> i32 { self.0 * 10 + o }
}
mod a {
use crate::s5::ops2::Plus;
use crate::s5::W;
pub fn g(w: W) -> i32 { w.add(W(5)).0 }
pub fn h(w: W) -> i32 { w.mul(5) }
}
mod b {
use crate::s5::ops2::Mul;
use crate::s5::W;
pub fn g(w: W) -> i32 { w.mul(W(5)).0 }
pub fn h(w: W) -> i32 { w.add(5) }
}
pub fn main() { println!("{} {} {} {}", a::g(W(1)), a::h(W(1)), b::g(W(1)), b::h(W(1)));
}
}
mod s6 {
mod p { pub use std::ops::*; } pub struct W(pub i32); impl std::ops::Add for W { type Output = W; fn add(self, o: W) -> W { W(self.0 + o.0) } } impl W { pub fn add(&self, o: i32) -> i32 { self.0 * 10 + o } }
use p::*; pub fn main() { println!("{}", W(1).add(W(5)).0); }
}
mod s7 {
use std::ops::*; pub struct W(pub i32); impl Add for W { type Output = W; fn add(self, o: W) -> W { W(self.0 + o.0) } } trait T9 { fn add(&self, o: i32) -> i32; } impl T9 for W { fn add(&self, o: i32) -> i32 { self.0 * 10 + o } }
pub fn main() { println!("{}", W(1).add(W(5)).0); let w = W(1); let r = &w; println!("{}", r.add(5)); }
}
mod j2 {
trait Src {}
trait Same { fn to_owned(&self) -> u8 { 9 } }
impl<T: Src> Same for T {}
#[derive(Clone)]
struct W;
#[derive(Clone, Debug)]
struct V(u8);
impl Src for W {}
pub fn main() { let v = V(3); println!("{:?}", v.to_owned()); println!("{:?}", v.clone()); }
}
mod j4 {
use std::ops;
trait Src {}
trait Same { fn add(self, o: i32) -> u8 where Self: Sized { 9 } }
impl<T: Src> Same for T {}
struct W;
impl Src for W {}
impl ops::Add<i32> for W { type Output = i32; fn add(self, o: i32) -> i32 { o } }
pub fn main() { println!("{:?}", W.add(1)); }
}
mod j5 {
trait Src {}
trait Same { fn cmp(&self, o: &Self) -> u8 { 9 } fn max(self, o: Self) -> u8 where Self: Sized { 8 } fn to_string(&self) -> u8 { 7 } }
impl<T: Src> Same for T {}
impl Src for i32 {}
struct Q(u8);
impl Src for Q {}
pub fn main() {
    println!("{:?}", "a".cmp("b"));
    println!("{:?}", 5u8.cmp(&6));
    println!("{:?}", String::from("a").max(String::from("b")));
    println!("{:?}", Some(1u8).max(None));
    println!("{:?}", "a".to_string());
    println!("{:?}", Q(1).to_string());
    println!("{:?}", Q(1).cmp(&Q(2)));
    println!("{:?}", Q(1).max(Q(2)));
    let v = vec![3u8, 1];
    println!("{:?}", v.iter().max());
    println!("{:?}", v.cmp(&vec![1]));
}
}
mod j6 {
struct Q(u8);
trait Same { fn cmp(&self, o: &Self) -> u8 { 9 } }
impl<T> Same for T {}
pub fn main() {
    println!("{:?}", Q(1).cmp(&Q(2)));
}
}
mod clone_0 {
trait Src {} struct W; impl Src for W {}
trait Same { fn clone(&self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", "b".clone()); }
}
mod eq_0 {
trait Src {} struct W; impl Src for W {}
trait Same { fn eq(&self, o: &Self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", "b".eq("b")); }
}
mod into_0 {
trait Src {} struct W; impl Src for W {}
trait Same { fn into(&self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", { let s: String = "b".into(); s }); }
}
mod max_3 {
trait Src {} struct W; impl Src for W {}
trait Same { fn max(self, o: Self) -> u8 where Self: Sized { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", Some(1).max(None)); }
}
mod max_3m {
mod o { pub trait Same { fn max(self, o: Self) -> u8 where Self: Sized { 9 } } impl Same for String {} impl Same for i32 {} impl Same for str {} impl<T> Same for Vec<T> {} impl<T> Same for Option<T> {} }
pub fn main() { println!("{:?}", Some(1).max(None)); }
}
mod max_4 {
trait Src {} struct W; impl Src for W {}
trait Same { fn max(self, o: Self) -> u8 where Self: Sized { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", String::new().max(String::from("a"))); }
}
mod partial_cmp_0 {
trait Src {} struct W; impl Src for W {}
trait Same { fn partial_cmp(&self, o: &Self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", "b".partial_cmp("b")); }
}
mod to_owned_0 {
trait Src {} struct W; impl Src for W {}
trait Same { fn to_owned(&self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", "b".to_owned()); }
}
mod to_owned_1 {
trait Src {} struct W; impl Src for W {}
trait Same { fn to_owned(&self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", 1.to_owned()); }
}
mod to_owned_3 {
trait Src {} struct W; impl Src for W {}
trait Same { fn to_owned(&self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", Some(1).to_owned()); }
}
mod to_owned_3m {
mod o { pub trait Same { fn to_owned(&self) -> u8 { 9 } } impl Same for String {} impl Same for i32 {} impl Same for str {} impl<T> Same for Vec<T> {} impl<T> Same for Option<T> {} }
pub fn main() { println!("{:?}", Some(1).to_owned()); }
}
mod to_string_0 {
trait Src {} struct W; impl Src for W {}
trait Same { fn to_string(&self) -> u8 { 9 } } impl<T: Src> Same for T {}
pub fn main() { println!("{:?}", "b".to_string()); }
}
mod two_a {
    trait Src {}
    trait Same { fn to_owned(&self) -> u8 { 9 } }
    impl<T: Src> Same for T {}
    pub fn main() { println!("{:?}", "b".to_owned()); }
}
mod two_b {
    mod o {
        pub trait Same { fn to_owned(&self) -> u8 { 8 } }
        impl Same for str {}
    }
    pub fn main() { println!("{:?}", 1i32.to_owned()); println!("{:?}", "c".to_owned()); }
}
mod use_a {
    mod m {
        pub trait T10 { fn clone(&self) -> i32; }
        impl T10 for super::V { fn clone(&self) -> i32 { 5 } }
    }
    struct V(i32);
    pub fn main() { println!("{}", m::T10::clone(&V(1))); }
}
mod use_b {
    mod m {
        pub struct W(pub i32);
    }
    use m::W;
    pub fn main() { let w = W(1); println!("{}", w.0); }
}
fn main() {
    println!("-- add_assign_htm0"); add_assign_htm0::main();
    println!("-- add_assign_htm2"); add_assign_htm2::main();
    println!("-- add_assign_htm3"); add_assign_htm3::main();
    println!("-- add_assign_htr3"); add_assign_htr3::main();
    println!("-- add_htm0"); add_htm0::main();
    println!("-- add_htm2"); add_htm2::main();
    println!("-- add_htr0"); add_htr0::main();
    println!("-- add_htr1"); add_htr1::main();
    println!("-- add_htr2"); add_htr2::main();
    println!("-- add_htr3"); add_htr3::main();
    println!("-- add_htr5"); add_htr5::main();
    println!("-- add_htv0"); add_htv0::main();
    println!("-- add_htv1"); add_htv1::main();
    println!("-- add_htv2"); add_htv2::main();
    println!("-- borrow_htr0"); borrow_htr0::main();
    println!("-- borrow_htr1"); borrow_htr1::main();
    println!("-- borrow_htr2"); borrow_htr2::main();
    println!("-- borrow_htr3"); borrow_htr3::main();
    println!("-- borrow_htr4"); borrow_htr4::main();
    println!("-- deref_htr0"); deref_htr0::main();
    println!("-- deref_htr1"); deref_htr1::main();
    println!("-- deref_htr2"); deref_htr2::main();
    println!("-- deref_htr3"); deref_htr3::main();
    println!("-- deref_htr4"); deref_htr4::main();
    println!("-- hash_him0"); hash_him0::main();
    println!("-- hash_him2"); hash_him2::main();
    println!("-- hash_htm0"); hash_htm0::main();
    println!("-- hash_htm2"); hash_htm2::main();
    println!("-- hash_htr0"); hash_htr0::main();
    println!("-- hash_htr1"); hash_htr1::main();
    println!("-- hash_htr2"); hash_htr2::main();
    println!("-- hash_htr3"); hash_htr3::main();
    println!("-- hash_htr4"); hash_htr4::main();
    println!("-- hash_htr5"); hash_htr5::main();
    println!("-- index_him0"); index_him0::main();
    println!("-- index_him2"); index_him2::main();
    println!("-- index_htm0"); index_htm0::main();
    println!("-- index_htm2"); index_htm2::main();
    println!("-- index_htr0"); index_htr0::main();
    println!("-- index_htr1"); index_htr1::main();
    println!("-- index_htr2"); index_htr2::main();
    println!("-- index_htr3"); index_htr3::main();
    println!("-- index_htr4"); index_htr4::main();
    println!("-- index_htr5"); index_htr5::main();
    println!("-- into_iter_htr4"); into_iter_htr4::main();
    println!("-- lt_him1"); lt_him1::main();
    println!("-- lt_htm1"); lt_htm1::main();
    println!("-- ne_him1"); ne_him1::main();
    println!("-- ne_htm1"); ne_htm1::main();
    println!("-- neg_htm0"); neg_htm0::main();
    println!("-- neg_htm2"); neg_htm2::main();
    println!("-- neg_htr0"); neg_htr0::main();
    println!("-- neg_htr1"); neg_htr1::main();
    println!("-- neg_htr2"); neg_htr2::main();
    println!("-- neg_htr3"); neg_htr3::main();
    println!("-- neg_htr5"); neg_htr5::main();
    println!("-- neg_htv0"); neg_htv0::main();
    println!("-- neg_htv1"); neg_htv1::main();
    println!("-- neg_htv2"); neg_htv2::main();
    println!("-- read_hir3"); read_hir3::main();
    println!("-- read_htm0"); read_htm0::main();
    println!("-- read_htm2"); read_htm2::main();
    println!("-- read_htm3"); read_htm3::main();
    println!("-- read_htr3"); read_htr3::main();
    println!("-- to_string_him1"); to_string_him1::main();
    println!("-- to_string_htm1"); to_string_htm1::main();
    println!("-- write_hir3"); write_hir3::main();
    println!("-- write_htm0"); write_htm0::main();
    println!("-- write_htm2"); write_htm2::main();
    println!("-- write_htm3"); write_htm3::main();
    println!("-- write_htr3"); write_htr3::main();
    println!("-- write_str_hir3"); write_str_hir3::main();
    println!("-- write_str_htm0"); write_str_htm0::main();
    println!("-- write_str_htm2"); write_str_htm2::main();
    println!("-- write_str_htm3"); write_str_htm3::main();
    println!("-- write_str_htr3"); write_str_htr3::main();
    println!("-- add_no_met_imp_w"); add_no_met_imp_w::main();
    println!("-- add_std_met_imp_w"); add_std_met_imp_w::main();
    println!("-- as_ref_no_met_def_r"); as_ref_no_met_def_r::main();
    println!("-- as_ref_no_met_imp_w"); as_ref_no_met_imp_w::main();
    println!("-- as_ref_std_un_def_w"); as_ref_std_un_def_w::main();
    println!("-- borrow_no_met_def_r"); borrow_no_met_def_r::main();
    println!("-- borrow_no_met_imp_w"); borrow_no_met_imp_w::main();
    println!("-- borrow_std_met_def_r"); borrow_std_met_def_r::main();
    println!("-- borrow_std_met_imp_w"); borrow_std_met_imp_w::main();
    println!("-- clone_no_met_def_r"); clone_no_met_def_r::main();
    println!("-- clone_no_met_imp_w"); clone_no_met_imp_w::main();
    println!("-- clone_std_un_def_w"); clone_std_un_def_w::main();
    println!("-- cmp_no_met_def_r"); cmp_no_met_def_r::main();
    println!("-- cmp_no_met_imp_w"); cmp_no_met_imp_w::main();
    println!("-- cmp_std_un_def_w"); cmp_std_un_def_w::main();
    println!("-- deref_no_met_def_r"); deref_no_met_def_r::main();
    println!("-- deref_no_met_imp_w"); deref_no_met_imp_w::main();
    println!("-- deref_std_met_def_r"); deref_std_met_def_r::main();
    println!("-- deref_std_met_imp_w"); deref_std_met_imp_w::main();
    println!("-- eq_no_met_def_r"); eq_no_met_def_r::main();
    println!("-- eq_no_met_imp_w"); eq_no_met_imp_w::main();
    println!("-- eq_std_un_def_w"); eq_std_un_def_w::main();
    println!("-- index_no_met_def_r"); index_no_met_def_r::main();
    println!("-- index_no_met_imp_w"); index_no_met_imp_w::main();
    println!("-- index_std_met_def_r"); index_std_met_def_r::main();
    println!("-- index_std_met_imp_w"); index_std_met_imp_w::main();
    println!("-- into_iter_no_met_imp_w"); into_iter_no_met_imp_w::main();
    println!("-- into_iter_std_un_def_w"); into_iter_std_un_def_w::main();
    println!("-- lt_no_met_def_r"); lt_no_met_def_r::main();
    println!("-- lt_no_met_imp_w"); lt_no_met_imp_w::main();
    println!("-- lt_std_un_def_w"); lt_std_un_def_w::main();
    println!("-- max_no_met_imp_w"); max_no_met_imp_w::main();
    println!("-- max_std_un_def_w"); max_std_un_def_w::main();
    println!("-- ne_no_met_def_r"); ne_no_met_def_r::main();
    println!("-- ne_no_met_imp_w"); ne_no_met_imp_w::main();
    println!("-- ne_std_un_def_w"); ne_std_un_def_w::main();
    println!("-- neg_no_met_imp_w"); neg_no_met_imp_w::main();
    println!("-- neg_std_met_imp_w"); neg_std_met_imp_w::main();
    println!("-- next_no_met_def_r"); next_no_met_def_r::main();
    println!("-- next_no_met_imp_w"); next_no_met_imp_w::main();
    println!("-- next_std_un_def_w"); next_std_un_def_w::main();
    println!("-- partial_cmp_no_met_def_r"); partial_cmp_no_met_def_r::main();
    println!("-- partial_cmp_no_met_imp_w"); partial_cmp_no_met_imp_w::main();
    println!("-- partial_cmp_std_un_def_w"); partial_cmp_std_un_def_w::main();
    println!("-- to_owned_no_met_def_r"); to_owned_no_met_def_r::main();
    println!("-- to_owned_no_met_imp_w"); to_owned_no_met_imp_w::main();
    println!("-- to_owned_std_un_def_w"); to_owned_std_un_def_w::main();
    println!("-- to_string_no_met_def_r"); to_string_no_met_def_r::main();
    println!("-- to_string_no_met_imp_w"); to_string_no_met_imp_w::main();
    println!("-- to_string_std_un_def_w"); to_string_std_un_def_w::main();
    println!("-- b1"); b1::main();
    println!("-- b2"); b2::main();
    println!("-- b3"); b3::main();
    println!("-- b4"); b4::main();
    println!("-- b5"); b5::main();
    println!("-- b6"); b6::main();
    println!("-- c1"); c1::main();
    println!("-- c2"); c2::main();
    println!("-- c3"); c3::main();
    println!("-- c4"); c4::main();
    println!("-- c5"); c5::main();
    println!("-- g1"); g1::main();
    println!("-- g2"); g2::main();
    println!("-- p1"); p1::main();
    println!("-- p2"); p2::main();
    println!("-- p3"); p3::main();
    println!("-- p4"); p4::main();
    println!("-- p5"); p5::main();
    println!("-- p7"); p7::main();
    println!("-- s1"); s1::main();
    println!("-- s2"); s2::main();
    println!("-- s3"); s3::main();
    println!("-- s4"); s4::main();
    println!("-- s5"); s5::main();
    println!("-- s6"); s6::main();
    println!("-- s7"); s7::main();
    println!("-- j2"); j2::main();
    println!("-- j4"); j4::main();
    println!("-- j5"); j5::main();
    println!("-- j6"); j6::main();
    println!("-- clone_0"); clone_0::main();
    println!("-- eq_0"); eq_0::main();
    println!("-- into_0"); into_0::main();
    println!("-- max_3"); max_3::main();
    println!("-- max_3m"); max_3m::main();
    println!("-- max_4"); max_4::main();
    println!("-- partial_cmp_0"); partial_cmp_0::main();
    println!("-- to_owned_0"); to_owned_0::main();
    println!("-- to_owned_1"); to_owned_1::main();
    println!("-- to_owned_3"); to_owned_3::main();
    println!("-- to_owned_3m"); to_owned_3m::main();
    println!("-- to_string_0"); to_string_0::main();
    two_a::main();
    two_b::main();
    use_a::main();
    use_b::main();
}
