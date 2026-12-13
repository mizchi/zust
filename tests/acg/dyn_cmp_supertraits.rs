// std's comparison traits as supertraits with another right-hand side: `trait A: PartialEq<Foo> + PartialEq<Bar>`
// makes `*a == Foo` and `*a == Bar` of an `a: &dyn A` calls of each impl's `eq` through the object's table, `!=` its
// negation, `a == &Foo` the same through the references, and `a.eq(&Bar)` a method call picked by its argument type.
// `trait B: PartialOrd<Foo>` gives `*b < Foo` and the others by the impl's `partial_cmp` (None for neither), and
// `b.partial_cmp(&Foo)` the impl's value. A generic trait's object (`dyn G<Foo>` of `trait G<T>: PartialEq<T>`) and a
// box (`Box<dyn A>`) do the same. An impl of PartialEq for the object's type (`impl PartialEq for dyn Val`, and
// `PartialEq<u8>` beside it; of `dyn Val + 'static`) is the operator of `*a == *b`, `a == b`, `!=` and `*a == 1u8`.
// A type of std's (`impl Num for i32` with `trait Num: PartialEq<i32> + PartialOrd<i32>`, f64 with NaN) compares as
// its own values do, beside a type of the program's of the same trait (`impl Small for Aimpl`), and `assert_eq!(*b, 6)`
// of a `Box<dyn Num>` takes each side's type. std's impls with another right-hand side (`String: PartialEq<&str>` and
// `PartialEq<str>` together, `&str: PartialEq<String>`), derived ones (`trait En: PartialEq<E> + PartialOrd<E>` of a
// derived `enum E`) and a generic one of the program's (`impl<R> PartialEq<R> for Wide` under `trait W: PartialEq<i64>
// + PartialEq<i32>`) fill the same tables. The operators are std's traits' even where the object's trait has methods
// `eq` and `partial_cmp` of its own, a generic supertrait passes its argument on (`trait Root: Mid<Foo>` with `trait
// Mid<T>: PartialEq<T>`), and a literal's variable compared with an object is the supertrait's right-hand side, in
// `assert_eq!(*a, x)` too. A generic supertrait written twice (`trait Twice: Mid<u8> + Mid<i32>`) leaves a literal to
// its default, i32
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
trait Num: PartialEq<i32> + PartialOrd<i32> + std::fmt::Debug {}
impl Num for i32 {}
trait Fl: PartialOrd<f64> + PartialEq<f64> {}
impl Fl for f64 {}
trait Small: PartialEq<i32> {}
impl Small for i32 {}
impl PartialEq<i32> for Aimpl {
    fn eq(&self, o: &i32) -> bool {
        self.0 as i32 == *o
    }
}
impl Small for Aimpl {}
fn nums(n: &dyn Num, v: i32) -> (bool, bool, bool, bool, Option<Ordering>) {
    (*n == v, *n != v, *n < v, n.eq(&v), n.partial_cmp(&v))
}
fn floats(r: &dyn Fl, v: f64) -> (bool, bool, Option<Ordering>) {
    (*r == v, *r >= v, r.partial_cmp(&v))
}
fn smalls(s: &dyn Small) -> (bool, bool) {
    (*s == 1, *s == 2)
}
trait Named: PartialEq<&'static str> + PartialEq<str> + PartialOrd<String> {}
impl Named for String {}
trait Sl: PartialEq<String> {}
impl Sl for &'static str {}
#[derive(PartialEq, PartialOrd)]
enum E {
    X,
    Y,
}
trait En: PartialEq<E> + PartialOrd<E> {}
impl En for E {}
struct Wide;
impl<R> PartialEq<R> for Wide {
    fn eq(&self, _: &R) -> bool {
        std::mem::size_of::<R>() == 8
    }
}
trait W: PartialEq<i64> + PartialEq<i32> {}
impl W for Wide {}
fn named(n: &dyn Named) -> (bool, bool, bool, bool, Option<Ordering>) {
    (*n == "b", *n == *"c", n.eq("b"), *n < String::from("c"), n.partial_cmp(&String::from("a")))
}
fn strs(l: &dyn Sl) -> (bool, bool) {
    (*l == String::from("a"), *l != String::from("a"))
}
fn ens(e: &dyn En) -> (bool, bool, bool, Option<Ordering>) {
    (*e == E::X, *e == E::Y, *e < E::Y, e.partial_cmp(&E::X))
}
fn wides(w: &dyn W) -> (bool, bool) {
    (*w == 5i64, *w == 5i32)
}
trait Own: PartialEq<Foo> + PartialOrd<Foo> {
    fn eq(&self, _: &Foo) -> bool {
        false
    }
    fn partial_cmp(&self, _: &Foo) -> Option<Ordering> {
        None
    }
}
impl Own for Aimpl {}
fn owns(a: &dyn Own) -> (bool, bool, bool, bool, bool, Option<Ordering>) {
    (*a == Foo, *a != Foo, *a < Foo, a == &Foo, Own::eq(a, &Foo), Own::partial_cmp(a, &Foo))
}
trait Mid<T>: PartialEq<T> + PartialOrd<T> {}
trait Root: Mid<Foo> {}
impl Mid<Foo> for Aimpl {}
impl Root for Aimpl {}
fn roots(a: &dyn Root) -> (bool, bool, bool, Option<Ordering>) {
    (a.eq(&Foo), *a == Foo, *a < Foo, a.partial_cmp(&Foo))
}
trait Byte: PartialOrd<u8> + PartialEq<u8> {}
impl Byte for u8 {}
trait Half: PartialOrd<f32> {}
impl Half for f32 {}
fn literals(a: &dyn Byte, h: &dyn Half) -> (bool, bool, bool, bool, bool) {
    let x = 1;
    let y = 2;
    let z = 3;
    let f = 0.5;
    (*a < x, *a == y, a == &z, *a >= 1, *h > f)
}
trait Dbg: PartialEq<u8> + std::fmt::Debug {}
impl Dbg for u8 {}
fn asserts(a: &dyn Dbg) -> bool {
    let x = 3;
    assert_eq!(*a, x);
    let y = 4;
    assert_ne!(*a, y);
    true
}
trait Twice: Mid<u8> + Mid<i32> {}
struct Two;
impl PartialEq<u8> for Two {
    fn eq(&self, _: &u8) -> bool {
        true
    }
}
impl PartialEq<i32> for Two {
    fn eq(&self, _: &i32) -> bool {
        false
    }
}
impl PartialOrd<u8> for Two {
    fn partial_cmp(&self, _: &u8) -> Option<Ordering> {
        Some(Ordering::Less)
    }
}
impl PartialOrd<i32> for Two {
    fn partial_cmp(&self, _: &i32) -> Option<Ordering> {
        Some(Ordering::Greater)
    }
}
impl Mid<u8> for Two {}
impl Mid<i32> for Two {}
impl Twice for Two {}
fn twice(t: &dyn Twice) -> (bool, bool, bool, bool) {
    (*t == 1, *t == 1u8, *t < 1, *t < 1u8)
}
fn main() {
    println!("{:?} {:?}", vals(&1u8, &2u8), vals(&1u8, &1u8));
    for k in 0..3 {
        println!("{:?} {:?}", owns(&Aimpl(k)), roots(&Aimpl(k)));
    }
    println!("{:?} {:?}", literals(&0, &1.0f32), literals(&2, &0.25f32));
    println!("{} {:?}", asserts(&3), twice(&Two));
    let s = String::from("b");
    println!("{:?} {:?} {:?}", named(&s), strs(&"a"), strs(&"b"));
    println!("{:?} {:?} {:?}", ens(&E::X), ens(&E::Y), wides(&Wide));
    let x = 5;
    let bx: Box<dyn Num> = Box::new(6);
    println!("{:?} {:?} {:?}", nums(&x, 5), nums(&x, 6), nums(&*bx, 5));
    assert_eq!(*bx, 6);
    let (h, n) = (0.5f64, f64::NAN);
    println!("{:?} {:?} {:?}", floats(&h, 0.5), floats(&h, 1.0), floats(&n, 0.5));
    println!("{:?} {:?} {:?}", smalls(&1), smalls(&x), smalls(&Aimpl(2)));
    for k in 0..3 {
        let x = Aimpl(k);
        println!("{:?} {:?} {:?} {:?}", eqs(&x), refs(&x), methods(&x), ords(&x));
        let b: Box<dyn A> = Box::new(Aimpl(k));
        println!("{} {} {} {:?}", *b == Foo, *b == Bar, generic(&x), deref_cmp(&x));
    }
}
