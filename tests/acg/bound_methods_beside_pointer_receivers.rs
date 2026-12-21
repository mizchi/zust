// A method of a type parameter's bounds whose receiver is a pointer of Self (`self: Box<Self>`, `self: Rc<Self>`,
// `self: Arc<Self>`) beside a method of the same name of another bound, by value or by reference: rustc's probe
// steps of a `T`, `&T` or `&mut T` are never the pointer, so the call is the other bound's. And two traits of one
// method name, the parameter bound by one: the call is the bound's, on a field and through a reference too
use std::rc::Rc;
use std::sync::Arc;

trait Foo {
    fn m(self: Box<Self>) -> u8;
    fn k(self: Box<Self>) -> u8;
}
trait Bar {
    fn m(&self) -> u8;
}
trait Baz {
    fn k(&mut self) -> u8;
}
struct S(u8);
impl Foo for S {
    fn m(self: Box<Self>) -> u8 { self.0 }
    fn k(self: Box<Self>) -> u8 { self.0 + 1 }
}
impl Bar for S {
    fn m(&self) -> u8 { 100 + self.0 }
}
impl Baz for S {
    fn k(&mut self) -> u8 { 200 + self.0 }
}
fn by_value<T: Foo + Bar>(a: T) -> u8 { a.m() }
fn by_ref<T: Foo + Bar>(a: &T) -> u8 { a.m() }
fn by_mut<T: Foo + Baz>(a: &mut T) -> u8 { a.k() }
fn by_value_mut<T: Foo + Baz>(mut a: T) -> u8 { a.k() }
fn by_ref_ref<T: Foo + Bar>(a: &&T) -> u8 { a.m() }
fn boxed<T: Foo + Bar>(a: Box<T>) -> u8 { a.m() }
struct W<T>(T);
impl<T: Foo + Bar> W<T> {
    fn field(&self) -> u8 { self.0.m() }
}

// (a supertrait's `self: Rc<Self>` beside the subtrait's `&mut self`, and a generic trait's `self: Arc<Self>` beside
// another's `self`)
trait Base { fn m(self: Rc<Self>) -> u8; }
trait Sub: Base { fn m(&mut self) -> u8; }
trait G<X> { fn n(self: Arc<Self>) -> u8; }
trait H { fn n(self) -> u8; }
impl Base for S { fn m(self: Rc<Self>) -> u8 { self.0 } }
impl Sub for S { fn m(&mut self) -> u8 { self.0 + 50 } }
impl G<u8> for S { fn n(self: Arc<Self>) -> u8 { self.0 + 1 } }
impl H for S { fn n(self) -> u8 { self.0 + 2 } }
fn sub<T: Sub>(mut a: T) -> u8 { a.m() + Base::m(Rc::new(a)) }
fn generic<T: G<u8> + H>(a: T, b: T) -> u8 { G::n(Arc::new(b)) + a.n() }

// (two traits of one name, the field's parameter bound by one of them)
trait A1 { fn go(&self) -> u8; }
trait B1 { fn go(&self) -> u8; }
struct U;
impl A1 for U { fn go(&self) -> u8 { 1 } }
impl B1 for U { fn go(&self) -> u8 { 2 } }
struct V<T> { t: T }
impl<T: B1> V<T> { fn b(&self) -> u8 { self.t.go() } }
impl<T: B1> V<&T> { fn c(&self) -> u8 { self.t.go() + (*self.t).go() } }
struct X<T> { t: T, b: Box<T> }
impl<T: A1> X<T> { fn a(&self) -> u8 { self.t.go() + self.b.go() } }

fn main() {
    println!("{} {} {} {}", by_value(S(1)), by_ref(&S(2)), by_mut(&mut S(3)), by_value_mut(S(4)));
    println!("{} {} {}", by_ref_ref(&&S(5)), boxed(Box::new(S(6))), W(S(7)).field());
    println!("{} {} {}", sub(S(8)), generic(S(10), S(20)), Foo::k(Box::new(S(9))));
    println!("{} {} {}", V { t: U }.b(), V { t: &U }.c(), X { t: U, b: Box::new(U) }.a());
}
