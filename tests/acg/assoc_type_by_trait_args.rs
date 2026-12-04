// The associated type that the trait's arguments give, not the self type alone: `impl<R> Acc<R> for Z { type Output = R; }`
use std::marker::PhantomData;
pub trait Num { fn n() -> u64; }
pub struct Z;
pub struct S<T>(PhantomData<T>);
impl Num for Z { fn n() -> u64 { 0 } }
impl<T: Num> Num for S<T> { fn n() -> u64 { T::n() + 1 } }
pub struct Wrap<T>(PhantomData<T>);
pub trait Acc<Rhs> { type Output; }
pub type AccOut<A, Rhs> = <A as Acc<Rhs>>::Output;
impl<R> Acc<R> for Z { type Output = R; }
// (each layer of the receiver adds one to what was gathered)
impl<R, T: Acc<S<R>>> Acc<R> for Wrap<T> { type Output = AccOut<T, S<R>>; }
impl<R, T: Acc<S<S<R>>>> Acc<R> for S<T> { type Output = <T as Acc<S<S<R>>>>::Output; }
// (another trait's `Output` of the same types: never the one a qualified path of Acc means)
pub trait Start { type Output; }
impl Start for Z { type Output = Z; }
impl<T: Acc<S<Z>>> Start for Wrap<T> { type Output = <T as Acc<S<Z>>>::Output; }
fn main() {
    println!("{}", <<Z as Acc<S<Z>>>::Output as Num>::n());
    println!("{}", <<Wrap<Z> as Acc<Z>>::Output as Num>::n());
    println!("{}", <<Wrap<Wrap<Z>> as Acc<Z>>::Output as Num>::n());
    println!("{}", <AccOut<Wrap<Wrap<Z>>, S<Z>> as Num>::n());
    println!("{}", <<S<Wrap<Z>> as Acc<Z>>::Output as Num>::n());
    println!("{}", <<Z as Start>::Output as Num>::n());
    println!("{}", <<Wrap<Z> as Start>::Output as Num>::n());
    println!("{}", <<Wrap<Wrap<Z>> as Start>::Output as Num>::n());
}
