// Constants of one name and one initializer, whose values differ: static data each of its own
const fn add(n: u64) -> u64 { let mut i = 0; let mut s = n; while i < 5 { s = s.rotate_left(7) ^ i; i += 1; } s }
fn a() -> &'static [u64; 2] { const K: u64 = 1; const X: [u64; 2] = [add(K), K]; &X }
fn b() -> &'static [u64; 2] { const K: u64 = 2; const X: [u64; 2] = [add(K), K]; &X }
fn c(f: bool) -> std::slice::Iter<'static, u64> { if f { const K: u64 = 3; const X: [u64; 2] = [add(K), K]; X.iter() } else { const K: u64 = 4; const X: [u64; 2] = [add(K), K]; X.iter() } }
mod m { const K: u64 = 5; pub const X: [u64; 2] = [super::add(K), K]; pub fn f() -> &'static [u64; 2] { &X } }
mod n { const K: u64 = 6; pub const X: [u64; 2] = [super::add(K), K]; pub fn f() -> &'static [u64; 2] { &X } }
struct S1; struct S2;
impl S1 { const K: u64 = 7; const X: [u64; 2] = [add(Self::K), Self::K]; fn f() -> &'static [u64; 2] { &Self::X } }
impl S2 { const K: u64 = 8; const X: [u64; 2] = [add(Self::K), Self::K]; fn f() -> &'static [u64; 2] { &Self::X } }
trait T { const K: u64; const X: [u64; 2] = [add(Self::K), Self::K]; fn f() -> &'static [u64; 2] { &Self::X } fn g() -> &'static u64 { Self::X.last().unwrap() } }
impl T for u8 { const K: u64 = 9; } impl T for u16 { const K: u64 = 10; }
fn gg<Q: T>() -> (&'static [u64; 2], &'static u64) { (&Q::X, Q::X.first().unwrap()) }
fn h<const N: u64>() -> &'static [u64; 2] { const { &[add(N), N] } }
fn main() {
    let v = [a(), b(), m::f(), n::f(), S1::f(), S2::f(), <u8 as T>::f(), <u16 as T>::f(), h::<11>(), h::<12>()];
    let (x, y) = (c(true), c(false)); let (p, q) = (gg::<u8>(), gg::<u16>()); let (r, s) = (<u8 as T>::g(), <u16 as T>::g());
    println!("{v:?} {:?} {:?} {p:?} {q:?} {r} {s}", x.as_slice(), y.as_slice());
}
