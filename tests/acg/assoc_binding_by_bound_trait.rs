// An associated binding in a bound is the bound's trait's: of an array (the one impl over any element), and of a
// where clause on another type, whose other arguments are still solved
fn take<I: IntoIterator<Item = u64>>(i: I) -> u64 { i.into_iter().sum() }
pub trait Array { type Item; }
impl<T, const N: usize> Array for [T; N] { type Item = T; }
fn first<A: Array<Item = u64>>(_a: A) -> usize { std::mem::size_of::<A>() }
pub trait Other { type Item; }
pub trait Wanted { type Item; fn get(&self) -> Self::Item; }
struct R<T>(T);
impl<'a> Other for &'a R<u8> { type Item = u16; }
impl<'a> Wanted for &'a R<u8> { type Item = u8; fn get(&self) -> u8 { self.0 } }
fn g<I, E: std::fmt::Debug>(a: I) -> String where for<'a> &'a I: Wanted<Item = E> { format!("{:?} {}", (&a).get(), std::mem::size_of::<E>()) }
pub trait Convert<T> { type Item; fn conv(&self) -> T; }
struct C;
impl Convert<u16> for C { type Item = u8; fn conv(&self) -> u16 { 300 } }
fn h<S2, T: std::fmt::Debug>(s: S2) -> String where for<'a> &'a S2: Sized, S2: Convert<T, Item = u8> { format!("{:?}", s.conv()) }
struct C2;
impl<'a> Convert<u16> for &'a C2 { type Item = u8; fn conv(&self) -> u16 { 301 } }
fn h2<S2, T: std::fmt::Debug>(s: S2) -> String where for<'a> &'a S2: Convert<T, Item = u8> { format!("{:?}", (&s).conv()) }
fn main() {
    println!("{} {} {}", take([1, 2]), take(vec![3, 4]), first([1, 2, 3]));
    println!("{}", g(R(9u8)));
    println!("{}", h(C));
    println!("{}", h2(C2));
}
