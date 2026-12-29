// A constant of an impl whose initializer reads a constant that the impl's own bound gives (`T::C` with `T: Tr<u8>`):
// it is the bound's, whatever bounds the fn that uses the constant has.

trait Tr<X> { const C: usize; const D: usize = Self::C * 10; }
trait One { const C: usize; }
trait Sub<Q>: Tr<Q> { const E: usize = Self::C + 100; }
trait Has<Y> { type A: Tr<Y>; type B; }
trait Un { const K: usize; const L: usize = Self::K + 1; }
trait Pa<Y> { const P: usize; const Q: usize = Self::P + 1; }

struct S;
struct Z;
impl Tr<u8> for S { const C: usize = 1; }
impl Tr<bool> for S { const C: usize = 2; }
impl Tr<bool> for Z { const C: usize = 4; }
impl Tr<u8> for Z { const C: usize = 3; }
impl One for S { const C: usize = 5; }
impl One for Z { const C: usize = 6; }
impl Sub<u8> for S {}
impl Sub<bool> for S {}
impl Sub<u8> for Z {}
impl Sub<bool> for Z {}
impl Has<bool> for S { type A = Z; type B = S; }
impl Has<bool> for Z { type A = S; type B = Z; }

struct Inline<T>(T);
impl<T: Tr<u8>> Un for Inline<T> { const K: usize = T::C; }
struct Where<T>(T);
impl<T> Pa<bool> for Where<T> where T: Tr<bool> { const P: usize = if T::C > 2 { T::D } else { <T>::C }; }
struct Super<T>(T);
impl<T: Sub<bool>> Un for Super<T> { const K: usize = T::C + T::E; }
struct Plain<T>(T);
impl<T: One> Un for Plain<T> { const K: usize = T::C; }
struct Proj<T>(T);
impl<T: Has<bool>> Un for Proj<T> { const K: usize = <T::A>::C; }
struct Pred<T>(T);
impl<T: Has<bool>> Un for Pred<T> where T::B: Tr<u8> { const K: usize = <T::B>::C * 7; }
struct Param<T, X>(T, X);
impl<X, T: Tr<X>> Param<T, X> { const K: usize = { let c = T::C; c + 1 }; }
impl<T: Tr<bool>> Un for &T { const K: usize = T::C; }
impl<T: Tr<bool>> Un for (T, u8) { const K: usize = T::D; }

// (a trait's default, by the bound of the trait's parameter and of its associated type)
trait Of<T: Tr<bool>> { const M: usize = T::C * 11; }
impl Of<S> for u8 {}
impl Of<Z> for u8 {}
trait Item { type A: Tr<bool>; const M: usize = <Self::A>::C * 11; }
impl Item for u8 { type A = Z; }
impl<T: Tr<bool>> Item for Inline<T> { type A = T; }
struct Uses<T>(T);
impl<T: Tr<bool>> Un for Uses<T> { const K: usize = <Inline<T> as Item>::M; }

fn wide<X, T: Tr<X> + Tr<u8> + Tr<bool>>() -> [usize; 4] {
    [<Inline<T> as Un>::K, Where::<T>::P, <&T as Un>::K, <(T, u8)>::L]
}

static IN_STATIC: [usize; 3] = [<Inline<Z> as Un>::K, <Super<Z>>::L, Param::<S, bool>::K];
fn promoted<T: Tr<bool>>() -> &'static usize where Inline<T>: Un { &<Inline<T> as Un>::K }

fn main() {
    println!("{:?} {:?}", wide::<u8, S>(), wide::<bool, Z>());
    println!("{} {}", <Where<S>>::Q, <Where<Z>>::Q);
    println!("{} {}", Super::<S>::K, Super::<Z>::K);
    println!("{} {}", Plain::<S>::K, Plain::<Z>::K);
    println!("{} {}", Proj::<S>::K, Proj::<Z>::L);
    println!("{} {}", Pred::<S>::K, Pred::<Z>::K);
    println!("{} {}", Param::<S, u8>::K, Param::<Z, bool>::K);
    println!("{} {}", <u8 as Of<S>>::M, <u8 as Of<Z>>::M);
    println!("{} {} {}", <u8 as Item>::M, <Inline<S>>::M, <Uses<S>>::L);
    println!("{:?} {} {}", IN_STATIC, promoted::<S>(), promoted::<Z>());
    println!("{} {}", [0u8; <Inline<Z> as Un>::K].len(), [0u8; <Uses<S>>::K].len());
}
