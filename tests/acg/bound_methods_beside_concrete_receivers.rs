// Two traits that declare a method of one name, both implemented for S, B's by value, and a generic fn whose type
// parameter is bound by A: a receiver of the struct itself in the generic body is not a T's, and its call is the one
// rustc's probe takes for an S, B's `go(self)` before A's `go(&self)`, whatever the instance's T. A receiver of a T is
// A's. So also for a generic struct and enum, W<U> and E<U>, where T is W<u8> or E<u8>: a literal, a constructor's
// call, a constant, a fn's result, an element or a field of one, and a `let` of one, also in a closure, are W's and E's
// own; a T, by an annotation, a Vec's element, an Option's or a reference, is A's.
trait A { fn go(&self) -> u8; }
trait B { fn go(self) -> u8; }
#[derive(Clone, Copy)]
struct S;
impl A for S { fn go(&self) -> u8 { 1 } }
impl B for S { fn go(self) -> u8 { 2 } }

fn make() -> S { S }
fn local<T: A>(_: T) -> u8 { let s = S; s.go() }
fn named<T: A>(t: T) -> u8 { let s = make(); let u = S {}; s.go() * 100 + u.go() * 10 + t.go() }
fn direct<T: A>(_: T) -> u8 { S.go() * 10 + S {}.go() }
fn closure<T: A>(v: Vec<T>) -> u8 { v.iter().map(|_| { let s = S; s.go() }).sum() }
fn items<T: A>(v: &[T]) -> u8 { v.iter().map(|x| x.go()).sum() }

#[derive(Clone, Copy, Default)]
struct W<U>(U);
impl<U> A for W<U> { fn go(&self) -> u8 { 3 } }
impl<U> B for W<U> { fn go(self) -> u8 { 4 } }
#[derive(Clone, Copy)]
enum E<U> { V(U) }
impl<U> A for E<U> { fn go(&self) -> u8 { 5 } }
impl<U> B for E<U> { fn go(self) -> u8 { 6 } }
const CW: W<u8> = W(7);
fn mk() -> W<u8> { W(0) }
fn wrapped<T: A>(_: T) -> u32 {
    let w = W(0u8);
    let k = CW;
    let c = |x: u8| { let s = W(x); s.go() };
    [W(0u8).go(), E::V(0u8).go(), Some(W(0u8)).unwrap().go(), mk().go(), [W(0u8)][0].go(), (W(0u8),).0.go(), w.go(), k.go(), c(1)]
        .iter().fold(0, |n, &d| n * 10 + d as u32)
}
fn wrapped_params<T: A + Copy + Default>(t: T) -> u32 {
    let d: T = Default::default();
    let mut v = Vec::new();
    v.push(t);
    let g = Some(t).unwrap();
    [d.go(), v[0].go(), g.go(), (&t).go()].iter().fold(0, |n, &x| n * 10 + x as u32)
}

fn main() {
    println!("{} {} {} {} {}", local(S), named(S), direct(S), closure(vec![S, S]), items(&[S, S, S]));
    println!("{} {} {}", wrapped(W(0u8)), wrapped(E::V(0u8)), wrapped_params(W(0u8)));
}
