// std's comparison traits as supertraits with another right-hand side: `trait A: PartialEq<Foo> + PartialEq<Bar>`
// makes `*a == Foo` and `*a == Bar` of an `a: &dyn A` calls of each impl's `eq` through the object's table, `!=` its
// negation, `a == &Foo` the same through the references, and `a.eq(&Bar)` a method call picked by its argument type.
// `trait B: PartialOrd<Foo>` gives `*b < Foo` and the others by the impl's `partial_cmp` (None for neither), and
// `b.partial_cmp(&Foo)` the impl's value. A generic trait's object (`dyn G<Foo>` of `trait G<T>: PartialEq<T>`) and a
// box (`Box<dyn A>`) do the same. An impl of PartialEq for the object's type (`impl PartialEq for dyn Val`, and
// `PartialEq<u8>` beside it; of `dyn Val + 'static`) is the operator of `*a == *b`, `a == b`, `!=` and `*a == 1u8`
use std::cmp::Ordering;
trait A: PartialEq<Foo> + PartialEq<Bar> {
    fn hi(&self) -> u8 {
        7
    }
}
trait B: PartialOrd<Foo> {}
trait G<T>: PartialEq<T> {}
#[derive(Debug)]
struct Foo;
struct Bar;
struct Aimpl(u8);
impl PartialEq<Foo> for Aimpl {
    fn eq(&self, _rhs: &Foo) -> bool {
        self.0 == 1
    }
}
impl PartialEq<Bar> for Aimpl {
    fn eq(&self, _rhs: &Bar) -> bool {
        self.0 == 2
    }
}
impl PartialOrd<Foo> for Aimpl {
    fn partial_cmp(&self, _rhs: &Foo) -> Option<Ordering> {
        if self.0 == 0 { None } else { Some(self.0.cmp(&1)) }
    }
}
impl A for Aimpl {}
impl B for Aimpl {}
impl G<Foo> for Aimpl {}
fn eqs(a: &dyn A) -> (bool, bool, bool, bool) {
    (*a == Foo, *a != Foo, *a == Bar, *a != Bar)
}
fn refs(a: &dyn A) -> (bool, bool) {
    (a == &Foo, a != &Bar)
}
fn methods(a: &dyn A) -> (u8, bool, bool) {
    (a.hi(), a.eq(&Foo), a.eq(&Bar))
}
fn ords(b: &dyn B) -> (bool, bool, bool, bool, Option<Ordering>) {
    (*b < Foo, *b <= Foo, *b > Foo, *b >= Foo, b.partial_cmp(&Foo))
}
fn deref_cmp(b: &dyn B) -> Option<Ordering> {
    (*b).partial_cmp(&Foo)
}
fn generic(g: &dyn G<Foo>) -> bool {
    *g == Foo
}
trait Val {
    fn v(&self) -> u8;
}
impl Val for u8 {
    fn v(&self) -> u8 {
        *self
    }
}
impl PartialEq for dyn Val {
    fn eq(&self, o: &dyn Val) -> bool {
        self.v() == o.v()
    }
}
impl PartialEq<u8> for dyn Val {
    fn eq(&self, o: &u8) -> bool {
        self.v() == *o
    }
}
fn vals(a: &(dyn Val + 'static), b: &(dyn Val + 'static)) -> (bool, bool, bool, bool, bool) {
    (*a == *b, a == b, *a != *b, *a == 1u8, a.eq(b))
}
fn main() {
    println!("{:?} {:?}", vals(&1u8, &2u8), vals(&1u8, &1u8));
    for k in 0..3 {
        let x = Aimpl(k);
        println!("{:?} {:?} {:?} {:?}", eqs(&x), refs(&x), methods(&x), ords(&x));
        let b: Box<dyn A> = Box::new(Aimpl(k));
        println!("{} {} {} {:?}", *b == Foo, *b == Bar, generic(&x), deref_cmp(&x));
    }
}
