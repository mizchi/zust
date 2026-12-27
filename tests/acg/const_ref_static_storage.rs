// `&C` and parts of it, of constants the compile-time evaluator does not read: static data of their own
use std::fmt::Debug;
use std::num::NonZeroU64;
// not evaluated by the compiler: a loop over a struct, wrapping calls, recursion
#[derive(Clone, Copy, Debug, PartialEq)]
struct P { a: u64, b: [u16; 3], c: Option<char> }
const fn mix(n: u64) -> u64 { let mut i = 0; let mut x = n; while i < 5 { x = x.wrapping_mul(6364136223846793005).rotate_left(7) ^ i; i += 1; } x }
const fn mk(n: u64) -> P { let mut p = P { a: n, b: [1, 2, 3], c: None }; let mut i = 0; while i < 3 { p.b[i] += n as u16; p.a = mix(p.a); i += 1; } if n > 3 { p.c = char::from_u32(65 + n as u32); } p }
const A: P = mk(4);
const B: P = mk(1);
const ARR: [P; 2] = [mk(5), mk(6)];
const N: NonZeroU64 = NonZeroU64::new(mix(3)).unwrap();
const SC: u64 = mix(9);
struct H { p: &'static P, s: &'static [P], f: fn(u32) -> u32 }
const H1: H = H { p: &mk(7), s: &[mk(8), mk(9)], f: |x| x * 2 };
fn a() -> &'static P { &A }
fn b() -> &'static P { &B }
fn arr() -> &'static [P] { &ARR }
fn arr2() -> &'static [P; 2] { &ARR }
fn one() -> &'static P { &ARR[1] }
fn field() -> &'static [u16; 3] { &A.b }
fn part() -> &'static [P] { &ARR[1..] }
fn n() -> &'static NonZeroU64 { &N }
fn sc() -> &'static u64 { &SC }
fn dy() -> &'static dyn Debug { &A }
fn h() -> &'static H { &H1 }
fn hv() -> H { H1 }
fn it() -> std::slice::Iter<'static, P> { ARR.iter() }
fn opt() -> Option<&'static P> { Some(&A) }
fn bl() -> &'static P { const { &mk(10) } }
struct G<T>(T);
trait K { const Q: P; const D: P = mk(20); }
impl K for u8 { const Q: P = mk(11); }
impl K for u16 { const Q: P = mk(12); const D: P = mk(21); }
impl<T: K> G<T> { const W: (P, u32) = (T::Q, 1); fn w() -> &'static (P, u32) { &Self::W } }
fn q<T: K>() -> (&'static P, &'static P) { (&T::Q, &T::D) }
#[inline(never)] fn clobber(n: u64) -> u64 { let a = [n; 400]; a.iter().sum() }
fn main() {
    let v = (a(), b(), arr(), arr2(), one(), field(), part());
    let w = (n(), sc(), dy(), h(), hv(), it(), opt(), bl());
    let g = (G::<u8>::w(), G::<u16>::w(), q::<u8>(), q::<u16>());
    println!("{}", clobber(7));
    println!("{:?}", v);
    println!("{:?} {:?} {:?}", w.0, w.1, w.2);
    println!("{:?} {:?} {}", w.3.p, w.3.s, (w.3.f)(4));
    println!("{:?} {:?} {}", w.4.p, w.4.s, (w.4.f)(4));
    println!("{:?} {:?} {:?}", w.5.collect::<Vec<_>>(), w.6, w.7);
    println!("{:?}", g);
}
