// Constants whose value has a const fn's result cast
const fn add(n: u64) -> u64 { let mut i = 0; let mut s = n; while i < 5 { s = s.rotate_left(7) ^ i; i += 1; } s }
const AX: [u16; 3] = [add(1) as u16, 5, 6]; const TX: (u8, u16) = (add(3) as u8, 9);
const TAB: [(&str, [u32; 2]); 3] = [("k", [1, 2]), ("l", [3, add(8) as u32 & 15]), ("m", [5, 6])];
const EV: [(&str, [u32; 2]); 2] = [("k", [1, 2]), ("l", [3, 4])];
fn a() -> &'static [u16; 3] { &AX } fn b() -> std::slice::Iter<'static, u16> { AX.iter() } fn c() -> &'static u16 { &AX[1] } fn d() -> &'static (u8, u16) { &TX }
fn e() -> &'static [u32; 2] { &TAB[1].1 } fn f() -> std::slice::Iter<'static, u32> { TAB[1].1.iter() } fn g() -> Option<&'static (&'static str, [u32; 2])> { TAB.iter().find(|e| e.0 == "l") }
fn h() -> Option<&'static (&'static str, [u32; 2])> { EV.iter().find(|e| e.0 == "l") } fn i() -> Option<&'static [u32; 2]> { EV.iter().find(|e| e.0 == "l").map(|e| &e.1) }
fn j() -> &'static u16 { let [_, ref b, _] = AX; b } fn k() -> &'static u16 { if let (_, ref b) = TX { b } else { &0 } }
#[inline(never)] fn clobber(n: u64) -> u64 { let a = [n; 400]; a.iter().sum() }
macro_rules! sh { ($($e:expr),*) => { $({ let v = $e; clobber(9); println!("{} {:?}", stringify!($e), v); })* } }
fn main() { sh!(a(), b().as_slice(), c(), d(), e(), f().as_slice(), g(), h(), i(), j(), k()); }
