// Objects of std's comparison traits themselves: `*a == 1u8` and `a.eq(&3)` of an `a: &dyn PartialEq<u8>` call the
// impl's `eq` through the object's table (u8's own and a type of the program's), `*a < 2u8` and `a.partial_cmp(&0)` of
// a `&dyn PartialOrd<u8>` its `partial_cmp`, in a box (`Box<dyn PartialEq<i32>>` with a literal's variable) and of
// `&str` (`&dyn PartialEq<&str>` of a String). A method call through an object whose receiver an argument assigns
// (`b.f({ b = &c; 1 })`) takes the old object's table with its data, as rustc does; it took the new object's table with
// the old object's data. A trait's own `eq` beside its `PartialEq<Foo>` supertrait is reached by its path (`A::eq(a,
// &Foo)`), and `*a == Foo` is std's. A primitive with `impl PartialEq<Q> for u8` meets `trait Foo: PartialEq<Q> +
// PartialEq<u8>`. Associated consts of two traits of one type are read by qualified paths, and an inherent one by the
// type's path (`S::ID`)
use std::cmp::Ordering;

fn eq_u8(a: &dyn PartialEq<u8>) -> (bool, bool, bool, bool) {
    (*a == 1u8, *a != 2, a == &1u8, a.eq(&3))
}

fn ord_u8(a: &dyn PartialOrd<u8>) -> (bool, bool, Option<Ordering>) {
    (*a < 2u8, *a >= 1, a.partial_cmp(&0))
}

struct S8(u8);
impl PartialEq<u8> for S8 {
    fn eq(&self, o: &u8) -> bool {
        self.0 + 1 == *o
    }
}
impl PartialOrd<u8> for S8 {
    fn partial_cmp(&self, o: &u8) -> Option<Ordering> {
        (self.0 + 1).partial_cmp(o)
    }
}

fn strs<'a>(a: &'a (dyn PartialEq<&'a str> + 'a)) -> (bool, bool) {
    (*a == "x", a.eq(&"y"))
}

trait T {
    fn f(&self, x: i32) -> i32;
}
struct A(i32);
struct B(i32);
impl T for A {
    fn f(&self, x: i32) -> i32 {
        self.0 + x
    }
}
impl T for B {
    fn f(&self, x: i32) -> i32 {
        self.0 * 100 + x
    }
}

struct Foo;
trait P: PartialOrd<Foo> + PartialEq<Foo> {}
struct L;
struct G;
impl PartialEq<Foo> for L {
    fn eq(&self, _: &Foo) -> bool {
        true
    }
}
impl PartialOrd<Foo> for L {
    fn partial_cmp(&self, _: &Foo) -> Option<Ordering> {
        Some(Ordering::Less)
    }
}
impl PartialEq<Foo> for G {
    fn eq(&self, _: &Foo) -> bool {
        false
    }
}
impl PartialOrd<Foo> for G {
    fn partial_cmp(&self, _: &Foo) -> Option<Ordering> {
        Some(Ordering::Greater)
    }
}
impl P for L {}
impl P for G {}

struct H<'a> {
    t: &'a dyn T,
}

trait Own: PartialEq<Foo> {
    fn eq(&self, _: &Foo) -> bool {
        false
    }
}
struct X;
impl PartialEq<Foo> for X {
    fn eq(&self, _: &Foo) -> bool {
        true
    }
}
impl Own for X {}

struct Q;
impl PartialEq<Q> for u8 {
    fn eq(&self, _: &Q) -> bool {
        true
    }
}
trait Prim: PartialEq<Q> + PartialEq<u8> {}
impl Prim for u8 {}

trait Ka {
    const ID: i32;
}
trait Kb {
    const ID: i32;
}
impl Ka for i32 {
    const ID: i32 = 1;
}
impl Kb for i32 {
    const ID: i32 = 3;
}
impl Kb for u8 {
    const ID: i32 = 4;
}
struct K;
impl K {
    const ID: i32 = 9;
}
impl Ka for K {
    const ID: i32 = 5;
}
impl Kb for K {
    const ID: i32 = 7;
}

fn main() {
    println!("{:?} {:?} {:?}", eq_u8(&1u8), eq_u8(&2u8), eq_u8(&S8(0)));
    println!("{:?} {:?}", ord_u8(&1u8), ord_u8(&S8(1)));
    let s = String::from("b");
    let n: &dyn PartialEq<&str> = &s;
    println!("{} {} {:?}", *n == "b", n.eq(&"c"), strs(&"x"));
    let b: Box<dyn PartialEq<i32>> = Box::new(5);
    let x = 1;
    println!("{} {} {}", *b == 5, *b != 5, *b == x);

    let (a, c) = (A(2), B(3));
    let mut t: &dyn T = &a;
    let r = t.f({
        t = &c;
        1
    });
    println!("{} {}", r, t.f(0));
    let (l, g) = (L, G);
    let mut p: &dyn P = &l;
    let o = p.partial_cmp({
        p = &g;
        &Foo
    });
    println!("{:?} {}", o, p.eq(&Foo));
    let mut h = H { t: &a };
    let r2 = h.t.f({
        h.t = &c;
        5
    });
    println!("{} {}", r2, h.t.f(0));

    let w: &dyn Own = &X;
    println!("{} {} {}", *w == Foo, Own::eq(w, &Foo), PartialEq::eq(w, &Foo));
    let f: &dyn Prim = &3u8;
    println!("{} {} {}", *f == Q, *f == 3u8, *f != 4u8);
    println!(
        "{} {} {} {} {} {} {}",
        <i32 as Ka>::ID,
        <i32 as Kb>::ID,
        <K as Ka>::ID,
        <K as Kb>::ID,
        K::ID,
        <u8>::ID,
        u8::ID
    );
}
