// #2137: `Box::<str>::from(s)`, `<Box<str>>::from(s)` and `<Box<str> as From<&str>>::from(s)` are a Box of the type the
// path names, before the call is lowered, so an overloaded `S::from(..)` (two `From` impls) or a trait's `S::mk(..)`
// picks the impl that takes it (jiff-core's `SmallStr::from(Box::<str>::from(s))`); and `Box::<String>::from(s)` of a
// String is std's `From<T> for Box<T>`
extern crate alloc;
struct S(usize);
impl From<u8> for S {
    fn from(n: u8) -> S { S(n as usize) }
}
impl From<alloc::boxed::Box<str>> for S {
    fn from(s: alloc::boxed::Box<str>) -> S { S(s.len()) }
}
impl From<Box<[u8]>> for S {
    fn from(s: Box<[u8]>) -> S { S(s.len() * 10) }
}
trait Mk<T> { fn mk(t: T) -> Self; }
impl Mk<u8> for S { fn mk(t: u8) -> S { S(t as usize) } }
impl Mk<Box<str>> for S { fn mk(t: Box<str>) -> S { S(t.len() + 100) } }
fn main() {
    println!("{}", S::from(alloc::boxed::Box::<str>::from("hi")).0);
    println!("{}", S::from(<Box<str>>::from("hey")).0);
    println!("{}", S::from(<Box<str> as From<&str>>::from("four")).0);
    println!("{}", S::from(Box::<str>::from(String::from("fives"))).0);
    let b = Box::<str>::from("hi");
    println!("{}", S::from(b).0);
    println!("{}", S::mk(Box::<str>::from("hi")).0);
    let bs = Box::<String>::from(String::from("hi"));
    println!("{}", bs);
    let mut v = Vec::new();
    v.push(Box::<str>::from("hi"));
    println!("{:?}", v);
    println!("{}", S::from(Box::<[u8]>::from(&b"hi"[..])).0);
    println!("{}", S::from(3u8).0);
}
