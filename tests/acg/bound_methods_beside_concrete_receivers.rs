// Two traits that declare a method of one name, both implemented for S, B's by value, and a generic fn whose type
// parameter is bound by A: a receiver of the struct itself in the generic body is not a T's, and its call is the one
// rustc's probe takes for an S, B's `go(self)` before A's `go(&self)`, whatever the instance's T. A receiver of a T is
// A's.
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

fn main() {
    println!("{} {} {} {} {}", local(S), named(S), direct(S), closure(vec![S, S]), items(&[S, S, S]));
}
