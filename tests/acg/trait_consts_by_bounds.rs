// Which impl's constant a path without the trait's arguments is: a bound of the fn, of its where clause or of the
// associated type's declaration tells, or the one impl there is.
#![allow(dead_code)]

trait Tr<X = u8> {
    const C: usize;
    const D: usize = Self::C * 10;
}
trait Un {
    const K: usize;
    const L: usize = Self::K + 1;
}
trait Sub<X>: Tr<X> {
    const E: usize = <Self as Tr<X>>::C + 5;
}
trait HasA {
    type A: Tr<u8> + Un;
    type B;
}

struct S;
struct Z;
struct W<T>(T);

impl Tr<u8> for S {
    const C: usize = 1;
}
impl Tr<bool> for S {
    const C: usize = 2;
}
impl Tr<u8> for u16 {
    const C: usize = 3;
}
impl Un for S {
    const K: usize = 4;
}
impl Un for u16 {
    const K: usize = 5;
}
impl<T: Un> Un for W<T> {
    const K: usize = T::K * 100;
}
impl<X, T: Tr<X> + ?Sized> Tr<X> for &T {
    const C: usize = <T as Tr<X>>::C * 10000;
}
impl Sub<u8> for S {}
impl Sub<bool> for S {}
impl HasA for Z {
    type A = S;
    type B = u16;
}

fn by_bound<T: Tr<X>, X>() -> [usize; 3] {
    [T::C, <T as Tr<_>>::C, T::D]
}
fn by_super<T: Sub<X>, X>() -> [usize; 3] {
    [T::C, T::D, T::E]
}
fn by_where<X>() -> [usize; 2]
where
    S: Tr<X>,
{
    [S::C, <S>::D]
}
fn by_projection<H: HasA>() -> [usize; 6] {
    let k = <H::A>::K;
    [k * 2, <H::A>::L, <H::A>::C, <H::A>::D, <H::A as Un>::K, <<H as HasA>::A as Tr>::C]
}
fn by_projection_where<H: HasA>() -> [usize; 3]
where
    H::B: Un + Tr<u8>,
{
    [<H::B>::K, <H::B>::C, <H::B as Un>::L]
}
fn borrowed<H: HasA>() -> [&'static usize; 5] {
    [&<H::A>::K, &<H::A as Un>::K, &<<H as HasA>::A as Un>::L, &<H::A>::L, &<H::A>::D]
}
fn default_borrowed<T: Un>() -> [&'static usize; 3] {
    [&<T as Un>::L, &T::L, &<W<T> as Un>::K]
}

// (T of the impl is told by the signature of the fn F)
trait Of {
    const V: usize;
}
impl<F: FnOnce() -> T, T: Un> Of for F {
    const V: usize = T::K;
}
fn made() -> W<u16> {
    W(1)
}
fn of<F: Of>(_: F) -> usize {
    F::V
}

fn main() {
    println!("{:?} {:?} {:?}", by_bound::<S, u8>(), by_bound::<S, bool>(), by_bound::<&S, bool>());
    println!("{:?} {:?}", by_super::<S, u8>(), by_super::<S, bool>());
    println!("{:?} {:?}", by_where::<u8>(), by_where::<bool>());
    println!("{:?} {:?} {:?}", by_projection::<Z>(), by_projection_where::<Z>(), borrowed::<Z>());
    println!("{:?} {:?}", default_borrowed::<S>(), default_borrowed::<W<u16>>());
    println!("{} {} {}", <&u16>::C, <&&u16 as Tr<_>>::D, of(made));
}
