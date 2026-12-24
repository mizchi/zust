// A type's inherent fn named as a value (`map(Vec::as_slice)`) before a trait impl's fn of the name without
// `self` for the type (gimli's `impl<T> ArrayLike for Vec<T> { fn as_slice(storage: &Self::Storage) }`), as
// rustc resolves the path; the trait's fn by its qualified path.
use std::mem::MaybeUninit;
trait Sealed { type Storage; }
trait ArrayLike: Sealed {
    type Item;
    fn as_slice(storage: &Self::Storage) -> &[MaybeUninit<Self::Item>];
}
impl<T> Sealed for Vec<T> { type Storage = Box<[MaybeUninit<T>]>; }
impl<T> ArrayLike for Vec<T> {
    type Item = T;
    fn as_slice(storage: &Self::Storage) -> &[MaybeUninit<T>] { storage }
}
fn get(v: &[Vec<u8>], i: usize) -> &[u8] {
    v.get(i).map(Vec::as_slice).unwrap()
}
fn direct(v: &Vec<u8>) -> &[u8] { Vec::as_slice(v) }
fn main() {
    let v = vec![vec![1u8, 2], vec![3]];
    println!("{:?} {:?}", get(&v, 1), direct(&v[0]));
    let s: Box<[MaybeUninit<u8>]> = Box::new([MaybeUninit::new(7)]);
    println!("{}", <Vec<u8> as ArrayLike>::as_slice(&s).len());
}
