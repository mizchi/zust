// (#474 review, round 2) `T::N` of a `const N: u32` where the one impl is for u32: u32's own method, not the bound's;
// an impl header with a const argument's block beside a nested fn of a method's name; a drain receiver that is a
// place with an effect in it, evaluated once
trait H { const N: u32; fn checked_mul(self, rhs: Self) -> Option<Self> where Self: Sized; }
impl H for u32 { const N: u32 = 7; fn checked_mul(self, _rhs: Self) -> Option<Self> { Some(99) } }
fn h<T: H>() -> Option<u32> { let n = T::N; n.checked_mul(2) }
fn other() -> usize {
    fn len() -> usize { 3 }
    len()
}
fn next(i: &mut usize) -> usize { *i += 1; *i - 1 }
fn main() {
    println!("{:?}", h::<u32>());
    struct L<const N: usize>;
    impl L<{ 1 + 1 }> {
        fn len(&self) -> usize { 1 }
    }
    fn len() -> usize { 2 }
    let l: L<2> = L;
    println!("{} {} {}", l.len(), len(), other());
    let mut v = vec![String::from("ab"), String::from("cde")];
    let mut i = 0;
    let a: String = v[next(&mut i)].drain(..).collect();
    let b: String = v[next(&mut i)].drain(1..).collect();
    let mut vv = vec![vec![1u8, 2, 3]];
    let d: Vec<u8> = vv[0].drain(..2).collect();
    println!("{} {} {} {:?} {:?} {:?}", a, b, i, v, d, vv);
}
