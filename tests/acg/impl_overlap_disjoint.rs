// Impls that rustc's coherence keeps apart, which zustc used to report as conflicting (E0119, #657)
use std::ops::BitAndAssign;

// The trait's arguments differ: `&Self` is `&S`, not `S` (fixedbitset, winnow)
struct S(u8);
impl BitAndAssign for S {
    fn bitand_assign(&mut self, o: Self) {
        self.0 &= o.0;
    }
}
impl BitAndAssign<&Self> for S {
    fn bitand_assign(&mut self, o: &Self) {
        self.0 &= o.0 | 0x10;
    }
}

// A blanket impl's T is Sized, so it is never `[T]` (crossbeam-epoch)
trait P {
    fn p(&self) -> u8;
}
impl<T> P for T {
    fn p(&self) -> u8 {
        1
    }
}
impl<T> P for [T] {
    fn p(&self) -> u8 {
        2
    }
}

// `B` and `&B` with the trait argument B: B is never &B (rand's SampleBorrow)
trait U {}
impl U for u8 {}
trait SB<B> {
    fn b(&self) -> u8;
}
impl<B: U> SB<B> for B {
    fn b(&self) -> u8 {
        1
    }
}
impl<B: U> SB<B> for &B {
    fn b(&self) -> u8 {
        2
    }
}

// A blanket impl bounded by a trait no Box implements, beside one for `Box<[Z]>` (zeroize)
trait DefaultIsZeroes: Copy + Default {}
impl DefaultIsZeroes for u8 {}
trait Zeroize {
    fn zeroize(&mut self) -> usize;
}
impl<Z> Zeroize for Z
where
    Z: DefaultIsZeroes,
{
    fn zeroize(&mut self) -> usize {
        *self = Z::default();
        1
    }
}
impl<Z> Zeroize for Box<[Z]>
where
    Z: Zeroize,
{
    fn zeroize(&mut self) -> usize {
        self.len()
    }
}

// The two trait arguments agree only if the shared parameter is str, but T requires Sized.
struct W<T: ?Sized>(*const T);
trait Linked<A: ?Sized> {}
impl<T> Linked<str> for W<T> {}
impl<U: ?Sized> Linked<U> for W<U> {}

fn main() {
    let mut a = S(7);
    a &= S(3);
    println!("{}", a.0);
    a &= &S(1);
    println!("{}", a.0);
    let v = [1u8, 2];
    println!("{} {}", 5u8.p(), v[..].p());
    let x = 1u8;
    println!("{} {}", <u8 as SB<u8>>::b(&x), <&u8 as SB<u8>>::b(&&x));
    let mut z = 9u8;
    let mut bz: Box<[u8]> = vec![1u8, 2, 3].into_boxed_slice();
    let n = Zeroize::zeroize(&mut z);
    println!("{} {} {}", n, z, Zeroize::zeroize(&mut bz));
}
