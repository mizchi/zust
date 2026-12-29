// Results of `-> impl Trait` that an iterator's `into_iter` gives, methods on references to them through an impl for `&T`,
// and std's conversions into a Box, an Rc and an Arc asked by a bound (`impl Into<Box<S>>`)
use std::fmt::Debug;
use std::rc::Rc;
use std::sync::Arc;

fn range() -> impl Iterator<Item = u32> { (1..4).into_iter() }
fn back() -> impl Iterator<Item = u32> { (1..=4).into_iter().rev() }
fn mapped() -> impl Iterator<Item = u32> { (1..4).map(|x| x * 2).into_iter() }
fn bytes() -> impl Iterator<Item = u8> { "ab".bytes().into_iter() }
fn once() -> impl IntoIterator<Item = u8> { std::iter::once(1).into_iter() }
fn twice() -> impl Iterator<Item = u32> { let v = vec![1, 2]; v.into_iter().into_iter().skip(1) }
fn returned() -> impl Iterator<Item = u32> { return (1..5u32).into_iter(); }

trait Kind {
    fn kind(&self) -> String;
    fn own(self) -> u8;
}
impl<X: Debug> Kind for &X {
    fn kind(&self) -> String { format!("of {:?}", self) }
    fn own(self) -> u8 { 4 }
}
fn number() -> impl Debug { 1u8 }

#[derive(Debug)]
struct Raw(u8);
impl From<Raw> for (u8, u8) { fn from(x: Raw) -> (u8, u8) { (x.0, 2) } }
fn boxed(x: impl Into<Box<Raw>>) -> u8 { x.into().0 }
fn counted(x: impl Into<Rc<Raw>>) -> u8 { x.into().0 }
fn shared<X: Into<Arc<Raw>>>(x: X) -> u8 { let y: Arc<Raw> = x.into(); y.0 }
fn pair(x: impl Into<(u8, u8)>) -> u8 { x.into().0 }
fn unboxed(x: impl Into<Box<i32>>) -> i32 { *x.into() }

fn main() {
    println!("{} {:?} {}", range().sum::<u32>(), back().collect::<Vec<_>>(), mapped().sum::<u32>());
    println!("{} {} {:?} {}", bytes().count(), once().into_iter().count(), twice().next(), returned().sum::<u32>());
    let x = &number();
    println!("{} {}", x.kind(), x.own());
    println!("{} {}", (&number()).kind(), (&&number()).kind());
    for x in [number()].iter() {
        println!("{} {}", x.kind(), x.own());
    }
    println!("{} {}", boxed(Raw(1)), boxed(Box::new(Raw(2))));
    println!("{} {}", counted(Raw(3)), counted(Box::new(Raw(4))));
    println!("{} {}", shared(Box::new(Raw(5))), shared(Arc::new(Raw(6))));
    println!("{} {}", pair(Raw(7)), unboxed(8));
}
