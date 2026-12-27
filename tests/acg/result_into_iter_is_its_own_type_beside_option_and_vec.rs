// `result::IntoIter` is a type of its own, apart from `option::IntoIter` and `vec::IntoIter`.
use core::result::IntoIter;
use std::option;
trait Name { fn name(&self) -> String; }
impl<A: std::fmt::Debug> Name for IntoIter<A> { fn name(&self) -> String { format!("result {:?}", self) } }
impl<A> Name for option::IntoIter<A> { fn name(&self) -> String { format!("option {}", self.len()) } }
impl<A: std::fmt::Debug> Name for std::vec::IntoIter<A> {
    fn name(&self) -> String { format!("vec {:?}", self.as_slice()) }
}
fn conv<A>(r: Result<A, ()>) -> IntoIter<A> { r.into_iter() }
fn main() {
    let r: Result<u8, ()> = Ok(3);
    let mut it = conv(r);
    println!("{} {:?} {}", it.name(), it.size_hint(), it.len());
    println!("{:?} {:?}", it.next(), it.next());
    println!("{}", Some(4).into_iter().name());
    println!("{}", vec![5, 6].into_iter().name());
    let f: fn(Result<u8, ()>) -> IntoIter<u8> = Result::into_iter;
    println!("{:?}", f(Err(())).collect::<Vec<_>>());
    let e: Result<u8, String> = Ok(9);
    let v: Vec<u8> = e.into_iter().rev().chain(Some(1)).collect();
    println!("{:?}", v);
    for x in Ok::<u8, ()>(7) { println!("for {}", x); }
}
