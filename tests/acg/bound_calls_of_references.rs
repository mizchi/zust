// A bound's method in an instance whose type parameter is a reference: rustc chooses the impl in the generic body, by
// the parameter, so `T = &u8` calls the reference's impl and not u8's, whatever form the receiver has.
use std::rc::Rc;

trait Nm {
    fn name(&self) -> u32;
    fn all(&self) -> u32 {
        self.name() + 100
    }
    fn take(self) -> u32
    where
        Self: Sized,
    {
        self.name() + 1000
    }
}
impl Nm for u8 {
    fn name(&self) -> u32 {
        5
    }
}
impl Nm for &str {
    fn name(&self) -> u32 {
        1
    }
}
impl<T: Nm + ?Sized> Nm for &T {
    fn name(&self) -> u32 {
        2 + (**self).name()
    }
}
impl<T: Nm> Nm for Box<T> {
    fn name(&self) -> u32 {
        20 + (**self).name()
    }
}

struct W<T>(T);
struct D<T>(T);
impl<T> std::ops::Deref for D<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

fn value<T: Nm>(t: T) -> u32 {
    t.name()
}
fn closure<T: Nm>(t: T) -> u32 {
    Some(t).map(|x| x.all()).unwrap()
}
fn pattern<T: Nm>(t: W<T>) -> u32 {
    match t {
        W(x) => x.take(),
    }
}
fn each<T: Nm>(ts: Vec<T>) -> u32 {
    let mut n = 0;
    for t in &ts {
        n += t.name();
    }
    for t in ts {
        n += t.take();
    }
    n
}
fn deref<T: Nm>(t: D<T>, r: Rc<T>) -> (u32, u32, u32) {
    (t.name(), (*t).all(), r.name())
}
fn path<T: Nm + Copy>(t: T) -> (u32, u32, u32) {
    (Nm::name(&t), Nm::take(t), <T as Nm>::all(&t))
}
fn of_ref<T>(t: T) -> u32
where
    for<'a> &'a T: Nm,
{
    (&t).name()
}
fn unsized_ref<T: Nm + ?Sized>(t: &T) -> u32 {
    t.name()
}

// (a trait with arguments: those of the bound)
trait Conv<X> {
    fn conv(&self, x: X) -> X;
    fn into_conv(self, x: X) -> X
    where
        Self: Sized;
}
impl Conv<u8> for u8 {
    fn conv(&self, x: u8) -> u8 {
        x + *self
    }
    fn into_conv(self, x: u8) -> u8 {
        x + 20
    }
}
impl Conv<u16> for u8 {
    fn conv(&self, x: u16) -> u16 {
        x + 1000
    }
    fn into_conv(self, x: u16) -> u16 {
        x + 2000
    }
}
impl<X: Copy, T: Conv<X>> Conv<X> for &T {
    fn conv(&self, x: X) -> X {
        (**self).conv(x);
        x
    }
    fn into_conv(self, x: X) -> X {
        self.conv((*self).conv(x))
    }
}
fn conv<T: Conv<u16>>(ts: &[T]) -> u16 {
    ts.iter().map(|t| t.conv(7)).sum()
}
fn into_conv<T: Conv<u16>>(ts: Vec<T>) -> u16 {
    ts.into_iter().map(|t| t.into_conv(7)).sum()
}
fn conv_of_ref<T: Conv<u16> + Copy>(t: &T) -> u16 {
    t.into_conv(7)
}

// (an impl for every type)
trait Sup: Nm {
    fn sup(&self) -> u32 {
        self.name() + 70
    }
}
impl<T: Nm> Sup for T {}
trait Size {
    fn size(&self) -> usize;
}
impl<T: Copy> Size for T {
    fn size(&self) -> usize {
        std::mem::size_of::<T>() / std::mem::size_of::<usize>()
    }
}
fn blanket<T: Sup + Size + Copy>(t: Option<T>) -> (u32, usize) {
    match &t {
        Some(x) => (x.sup(), x.size()),
        None => (0, 0),
    }
}

fn main() {
    println!("{} {} {} {}", value(5u8), value(&5u8), value(&&5u8), value(&"s"));
    println!("{} {} {} {}", value(Box::new(5u8)), value(&Box::new(5u8)), value(Box::new(&5u8)), value(Box::new(&&5u8)));
    println!("{} {} {} {}", closure(5u8), closure(&5u8), closure("s"), closure(&&"s"));
    println!("{} {} {} {}", pattern(W(5u8)), pattern(W(&5u8)), pattern(W("s")), pattern(W(&"s")));
    println!("{} {} {}", each(vec![5u8, 6]), each(vec![&5u8]), each(vec![&"s"]));
    println!("{:?} {:?} {:?}", deref(D(5u8), Rc::new(6)), deref(D(&5u8), Rc::new(&6)), deref(D(&"s"), Rc::new(&"t")));
    println!("{:?} {:?} {:?} {:?}", path(5u8), path(&5u8), path("s"), path(&"s"));
    println!("{} {} {}", of_ref(5u8), of_ref(&5u8), of_ref("s"));
    println!("{} {} {}", unsized_ref(&5u8 as &dyn Nm), unsized_ref(&&5u8 as &dyn Nm), unsized_ref(&&5u8));
    println!("{} {} {}", conv(&[5u8]), conv(&[&5u8]), conv(&[&&5u8]));
    println!("{} {} {}", into_conv(vec![5u8]), into_conv(vec![&5u8]), into_conv(vec![&&5u8]));
    println!("{} {} {}", conv_of_ref(&5u8), conv_of_ref(&&5u8), conv_of_ref(&&&5u8));
    println!("{:?} {:?} {:?} {:?}", blanket(Some(5u8)), blanket(Some(&5u8)), blanket(Some("s")), blanket(Some(&"s")));
}
