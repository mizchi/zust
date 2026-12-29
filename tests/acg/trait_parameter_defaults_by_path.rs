// `Tw<u16>` of `trait Tw<A = u8, B = A>` is `Tw<u16, u16>`: an impl that leaves the parameters to
// their defaults is the one that a path or a bound names with them, and the other way round.
trait Tw<A = u8, B = A> {
    const C: usize;
    fn n(&self) -> usize;
    fn s() -> usize { 9 }
}
struct S;
struct W<T>(T);
impl Tw for S { const C: usize = 100; fn n(&self) -> usize { 1 } fn s() -> usize { 1 } }
impl Tw<u16> for S { const C: usize = 200; fn n(&self) -> usize { 2 } fn s() -> usize { 2 } }
impl Tw<u16, u8> for S { const C: usize = 300; fn n(&self) -> usize { 3 } }
impl<T> Tw for W<T> { const C: usize = 400; fn n(&self) -> usize { 4 } }
impl<T> Tw<u16> for W<T> { const C: usize = 500; fn n(&self) -> usize { 5 } fn s() -> usize { 5 } }
fn left<T: Tw<u16>>(t: &T) -> usize { t.n() + T::s() * 10 + T::C }
fn given<T: Tw<u16, u16>>(t: &T) -> usize { t.n() + T::s() * 10 + T::C }
fn first<T: Tw>(t: &T) -> usize { t.n() + T::s() * 10 + T::C }
fn other<T: Tw<u8, u8>>(t: &T) -> usize { t.n() + T::s() * 10 + T::C }

// (and `Self` as a default)
trait Near<R = Self> { fn near(&self, r: &R) -> usize; }
impl Near for S { fn near(&self, _: &S) -> usize { 6 } }
impl Near<u8> for S { fn near(&self, r: &u8) -> usize { *r as usize } }

// (the projection of a bound that a supertrait writes with other arguments)
trait Pool<T> { type Mem; fn take(&mut self) -> Self::Mem; fn free(&mut self, m: Self::Mem) -> usize; }
trait Pools: Pool<u8> + Pool<u16> {}
struct Heap;
impl Pool<u8> for Heap { type Mem = Vec<u8>; fn take(&mut self) -> Vec<u8> { Vec::new() } fn free(&mut self, m: Vec<u8>) -> usize { m.len() + 7 } }
impl Pool<u16> for Heap { type Mem = Vec<u16>; fn take(&mut self) -> Vec<u16> { Vec::new() } fn free(&mut self, m: Vec<u16>) -> usize { m.len() + 8 } }
impl Pools for Heap {}
fn cycle<P: Pools>(p: &mut P) -> usize {
    let a = <P as Pool<u8>>::take(p);
    let b = <P as Pool<u16>>::take(p);
    <P as Pool<u8>>::free(p, a) * 10 + <P as Pool<u16>>::free(p, b)
}

// (a fn's own parameter, which the uses of the result tell)
struct Entry<A, T>(A, T);
trait Items<A> { fn items<T>(x: &[u8]) -> (&[Entry<A, T>], &[u8]); }
impl Items<u8> for S { fn items<T>(x: &[u8]) -> (&[Entry<u8, T>], &[u8]) { (&[], x) } }
fn check<K: Items<u8>, N>(x: &[u8], mut cb: impl FnMut(&[Entry<u8, N>]) -> usize) -> usize {
    let (xs, ys) = <K as Items<u8>>::items(x);
    let (zs, _) = K::items(x);
    cb(xs) + cb(zs) + ys.len()
}

fn main() {
    let (s, w) = (S, W(1i64));
    println!("{} {} {}", <S as Tw<u16>>::n(&s), <S as Tw<u16, u16>>::n(&s), <S as Tw<u16, u8>>::n(&s));
    println!("{} {} {}", <S as Tw<u16>>::s(), <S as Tw<u16, u16>>::s(), <S as Tw<u16, u8>>::s());
    println!("{} {} {}", <S as Tw<u16, u16>>::C, <S as Tw>::C, <S as Tw<u8, u8>>::C);
    println!("{} {} {} {}", left(&s), given(&s), first(&s), other(&s));
    println!("{} {} {} {}", left(&w), given(&w), first(&w), other(&w));
    println!("{} {}", <W<i64> as Tw>::s(), <W<i64> as Tw<u16, u16>>::s());
    println!("{} {}", <S as Near>::near(&s, &s), <S as Near<u8>>::near(&s, &8));
    println!("{} {}", <S as Near<S>>::near(&s, &s), cycle(&mut Heap));
    println!("{}", check::<S, u32>(&[1, 2], |a| a.len() + 1));
}
