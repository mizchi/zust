// A program's trait methods on std's types beside the types' own methods of the name, and std's conversions and
// defaults the prelude lacked (zustc's part 253)
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

trait Size {
    fn n(&self) -> u8;
    fn len(&self) -> u8 { self.n() + 1 }
}
impl<T> Size for Vec<T> { fn n(&self) -> u8 { 7 } }
impl Size for String { fn n(&self) -> u8 { 9 } }

// (a trait's default method of a name Vec has, called through a bound: the trait's)
fn size_of<C: Size>(c: &C) -> u8 { c.len() }

trait Get { fn get(&self, _i: usize) -> Option<u32> { Some(7) } }
impl Get for [u32] {}
fn get_of<G: Get + ?Sized>(x: &G) -> Option<u32> { x.get(0) }

// (a method of a program's trait implemented for Vec, named as one of the slice's: before the slice's, which rustc's
// probe reaches only after Vec's own steps)
trait Has { fn contains(&self, _x: &i32) -> bool; }
impl Has for Vec<i32> { fn contains(&self, _x: &i32) -> bool { false } }
trait First { fn first(&self) -> i32 { -1 } }
impl First for Vec<i32> {}
trait Count { fn iter(&self) -> u8 { 3 } }
impl<T> Count for Vec<T> {}

struct W(u8);
impl W { fn len(&self) -> usize { self.0 as usize } }
impl Size for W { fn n(&self) -> u8 { 4 } }

#[derive(Default, Debug)]
struct Names { shared: Arc<str>, list: Rc<[u8]> }

fn main() {
    let v = vec![3, 4];
    let a: u8 = <Vec<i32> as Size>::len(&v);
    let b: u8 = Size::len(&v);
    println!("{a} {b} {} {}", size_of(&v), v.len());
    let s = String::from("ab");
    println!("{} {} {}", Size::len(&s), size_of(&s), s.len());
    let w = W(2);
    println!("{} {} {}", Size::len(&w), size_of(&w), w.len());

    let arr = [1u32, 2];
    println!("{:?} {:?}", get_of(&arr[..]), arr.get(0));

    let r = &v;
    println!("{} {} {} {}", v.contains(&3), r.contains(&3), v.first(), v.iter());
    println!("{:?} {}", v.as_slice().first(), v.as_slice().iter().count());
    // (`First` and `Has` are for `Vec<i32>` only: a `Vec<u8>`'s are the slice's)
    let bytes8: Vec<u8> = vec![5];
    println!("{:?} {}", bytes8.first(), bytes8.contains(&5));

    let mut text = String::from("xy");
    let c = String::from('c');
    let m = String::from(&mut text[..]);
    let bytes: Rc<[u8]> = Rc::from(&b"hi"[..]);
    println!("{c} {m} {:?}", bytes);

    let empty: Rc<str> = Default::default();
    let none: Arc<[i32]> = Default::default();
    println!("{:?} {:?} {:?}", empty, none, Names::default());

    let word: Cow<str> = "abc".chars().rev().collect();
    println!("{word}");
}
