// A method of a std trait a type parameter or an associated type is bounded by, called through the type's path:
// `T::clone(x)`, `<T>::clone(x)`, `Self::U::clone(x)`, `<Self::U>::clone(x)` are `<T as Clone>::clone(x)`
use std::cmp::Ordering;

fn a<T: Default>() -> T { T::default() }
fn b<T: From<u8>>(v: u8) -> T { T::from(v) }
fn c<T: Ord + Copy>(x: T, y: T) -> (Ordering, T) { (T::cmp(&x, &y), T::max(x, y)) }
fn d<T: PartialEq>(x: &T, y: &T) -> bool { T::eq(x, y) }
fn e<T: Clone + Copy>(x: &T) -> T { <T>::clone(x) }
fn f<T: ToString>(x: &T) -> String { T::to_string(x) }

trait X {
    type U: Clone;
    fn get(&self, x: &Self::U) -> Self::U { Self::U::clone(x) }
}
trait Y where Self::V: Clone {
    type V;
    fn get(&self, x: &Self::V) -> Self::V { <Self::V>::clone(x) }
}
impl X for i32 { type U = String; }
impl Y for i32 { type V = Vec<u8>; }

fn main() {
    let z: u32 = a();
    let w: u64 = b(9);
    println!("{} {} {:?} {} {} {}", z, w, c(3, 5), d(&1, &1), e(&7), f(&42));
    println!("{} {:?}", X::get(&1i32, &"x".to_string()), Y::get(&1i32, &vec![1, 2]));
}
