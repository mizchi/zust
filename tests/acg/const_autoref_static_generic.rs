// The same through generics, traits, casts, iterator chains and threads
trait Sh { fn sh(&self) -> &Self { self } fn one(&self) -> &[Self] where Self: Sized { std::slice::from_ref(self) } }
impl Sh for u64 {} impl Sh for (u8, u16) {} impl Sh for [u16; 3] {} impl Sh for &'static str {}
const fn add(n: u64) -> u64 { let mut i = 0; let mut s = n; while i < 5 { s = s.rotate_left(7) ^ i; i += 1; } s }
const N: u64 = 41; const M: u64 = add(9); const T: (u8, u16) = (1, 2); const TX: (u8, u16) = (add(3) as u8, 9);
const A: [u16; 3] = [1, 2, 3]; const AX: [u16; 3] = [add(1) as u16, 5, 6]; const S: &str = "abc";
struct G<const K: usize>; impl<const K: usize> G<K> { const V: [usize; 4] = [K, K + 1, K * 2, add(K as u64) as usize]; fn it() -> std::slice::Iter<'static, usize> { Self::V.iter() } fn f() -> &'static usize { Self::V.last().unwrap() } }
trait Q { const NAMES: [&'static str; 2]; fn names() -> Vec<&'static &'static str> { let mut v = vec![]; for n in &Self::NAMES { v.push(n) } v } fn it() -> impl Iterator<Item = &'static &'static str> { Self::NAMES.iter().rev() } }
struct Q1; struct Q2; impl Q for Q1 { const NAMES: [&'static str; 2] = ["a", "bb"]; } impl Q for Q2 { const NAMES: [&'static str; 2] = ["x", if add(1) > 3 { "yy" } else { "z" }]; }
const TAB: [(&str, [u32; 2]); 3] = [("k", [1, 2]), ("l", [3, add(8) as u32 & 15]), ("m", [5, 6])];
fn find(k: &str) -> Option<&'static [u32; 2]> { TAB.iter().find(|e| e.0 == k).map(|e| &e.1) }
fn strs() -> Vec<&'static str> { TAB.iter().map(|(n, _)| *n).collect() }
fn sub() -> std::slice::Iter<'static, u32> { TAB[1].1.iter() }
fn m1() -> &'static u64 { M.sh() } fn n1() -> &'static u64 { N.sh() } fn t1() -> &'static (u8, u16) { T.sh() } fn t2() -> &'static (u8, u16) { TX.sh() }
fn a1() -> &'static [u16; 3] { A.sh() } fn a2() -> &'static [u16; 3] { AX.sh() } fn s1() -> &'static &'static str { S.sh() } fn o1() -> &'static [u64] { M.one() }
fn w() -> std::slice::Windows<'static, u16> { AX.windows(2) } fn p() -> std::iter::Skip<std::slice::Iter<'static, u16>> { (&AX).into_iter().skip(1) }
fn r() -> &'static u16 { let [_, ref b, _] = AX; b } fn i() -> &'static u16 { if let (_, ref b) = TX { b } else { &0 } }
fn en() -> Vec<(usize, &'static u16)> { let mut v = vec![]; for (i, x) in AX.iter().enumerate() { v.push((i, x)); } v }
#[inline(never)] fn clobber(n: u64) -> u64 { let a = [n; 400]; a.iter().sum() }
macro_rules! sh { ($($e:expr),*) => { $({ let v = $e; clobber(9); println!("{:?}", v); })* } }
fn main() {
    sh!(m1(), n1(), t1(), t2(), a1(), a2(), s1(), o1(), find("l"), find("m"), strs(), sub().as_slice(), G::<3>::it().as_slice(), G::<5>::it().as_slice(), G::<3>::f(), G::<5>::f(), Q1::names(), Q2::names(), r(), i(), en());
    let (a, b, c, d) = (Q1::it(), Q2::it(), w(), p()); clobber(3); println!("{:?} {:?} {:?} {:?}", a.collect::<Vec<_>>(), b.collect::<Vec<_>>(), c.collect::<Vec<_>>(), d.collect::<Vec<_>>());
    let h: Vec<_> = (0..4).map(|_| std::thread::spawn(|| { let mut s = 0u64; for _ in 0..20000 { for x in AX.iter() { s += *x as u64; } s += *M.sh() % 7; } s })).collect();
    for t in h { println!("{}", t.join().unwrap()); }
}
