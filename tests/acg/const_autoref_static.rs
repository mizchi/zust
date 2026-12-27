// References into constants by autoref, by a deref, by a pattern: into static data, past the call that makes them
use std::borrow::Borrow;
#[derive(Clone, Copy, Debug)]
struct P { a: u64, b: [u32; 3] }
impl P { fn r(&self) -> &u64 { &self.a } fn me(&self) -> &P { self } fn b(&self) -> &[u32] { &self.b } }
impl AsRef<[u32]> for P { fn as_ref(&self) -> &[u32] { &self.b } }
impl std::ops::Deref for W { type Target = [u32; 3]; fn deref(&self) -> &[u32; 3] { &self.0 } }
struct W([u32; 3]);
const fn mk(n: u64) -> P { let mut p = P { a: n, b: [1, 2, 3] }; let mut i = 0; while i < 3 { p.b[i] += n as u32; p.a = p.a.rotate_left(3); i += 1; } p }
const E: P = P { a: 1, b: [4, 5, 6] };
const X: P = mk(5);
const EA: [u32; 3] = [7, 8, 9];
const XA: [u32; 3] = mk(6).b;
const EW: W = W([1, 1, 2]);
const XW: W = W(mk(7).b);
const XO: Option<P> = Some(mk(8));
macro_rules! fs { ($($n:ident: $t:ty = $e:expr;)*) => {
    $(#[inline(never)] fn $n() -> $t { $e })*
    fn main() { $( { let v = $n(); clobber(7); println!("{} {:?}", stringify!($n), v); } )* } } }
#[inline(never)] fn clobber(n: u64) -> u64 { let a = [n; 400]; a.iter().sum() }
fs! {
    e1: &'static u64 = E.r(); x1: &'static u64 = X.r();
    e2: &'static P = E.me(); x2: &'static P = X.me();
    e3: &'static [u32] = E.b(); x3: &'static [u32] = X.b();
    e4: &'static [u32] = E.as_ref(); x4: &'static [u32] = X.as_ref();
    e5: std::slice::Iter<'static, u32> = EA.iter(); x5: std::slice::Iter<'static, u32> = XA.iter();
    e6: &'static [u32] = EA.as_slice(); x6: &'static [u32] = XA.as_slice();
    e7: Option<&'static u32> = EA.first(); x7: Option<&'static u32> = XA.first();
    e8: Option<&'static u32> = EA.get(1); x8: Option<&'static u32> = XA.get(1);
    e9: Option<&'static u32> = E.b.last(); x9: Option<&'static u32> = X.b.last();
    e10: std::slice::Chunks<'static, u32> = EA.chunks(2); x10: std::slice::Chunks<'static, u32> = XA.chunks(2);
    e11: Option<&'static u32> = EW.first(); x11: Option<&'static u32> = XW.first();
    e12: &'static [u32; 3] = &*EW; x12: &'static [u32; 3] = &*XW;
    x13: Option<&'static P> = XO.as_ref();
    x14: &'static u64 = match X { P { ref a, .. } => a };
    x15: &'static P = match &XO { Some(p) => p, None => &E };
    x16: &'static u32 = XA.iter().max().unwrap();
    x17: (&'static [u32], &'static [u32]) = XA.split_at(1);
    x18: &'static [u32] = XA.borrow();
    x19: Vec<&'static u32> = { let mut v = vec![]; for x in &XA { v.push(x); } v };
    x20: &'static P = { let r = &X; let q = r; q };
    x21: Vec<&'static u32> = XA.iter().filter(|x| **x > 7).collect();
}
