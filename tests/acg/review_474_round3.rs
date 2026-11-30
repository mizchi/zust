// (#474 review, round 3) `T::N` by the bound's own declaration: another trait's `const N: Self` and an inherent
// `S::N: bool` beside it; `Self::len()` / `L::len(&l)` of an impl's member beside nested fns `len`; String::drain
// from the end in a loop
trait H { const N: u32; fn checked_mul(self, rhs: Self) -> Option<Self> where Self: Sized; }
impl H for u32 { const N: u32 = 7; fn checked_mul(self, _rhs: Self) -> Option<Self> { Some(99) } }
trait Other { const N: Self; }
impl Other for u8 { const N: Self = 0; }
fn h<T: H>() -> Option<u32> { let n = T::N; n.checked_mul(2) }
trait G { const Z: Self; fn checked_mul(self, rhs: Self) -> Option<Self> where Self: Sized; }
impl G for u32 { const Z: Self = 3; fn checked_mul(self, _rhs: Self) -> Option<Self> { Some(77) } }
struct S;
impl S { const Z: bool = true; }
fn g<T: G>() -> Option<T> { let z = T::Z; z.checked_mul(T::Z) }
fn other() -> usize {
    fn len() -> usize { 3 }
    len()
}
fn main() {
    println!("{:?} {:?} {} {}", h::<u32>(), g::<u32>(), <u8 as Other>::N, S::Z);
    struct L;
    impl L {
        fn len(&self) -> usize { 1 }
        fn run() -> usize { Self::len(&L) + L::len(&L) }
    }
    fn len() -> usize { 2 }
    println!("{} {} {}", L::run(), len(), other());
    let mut s = String::from("abcdef");
    let mut out = String::new();
    while !s.is_empty() {
        let d: String = s.drain(s.len() - 1..).collect();
        out.push_str(&d);
    }
    println!("{} [{}]", out, s);
}
