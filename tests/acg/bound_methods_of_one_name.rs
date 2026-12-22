// Two traits that declare a method of one name, both implemented for S, and a type parameter bound by one of them:
// a call of the name on a T, however the receiver is reached, is the bound's trait's (rustc resolves it in the
// generic fn, where only the bound is known). By a where clause, a supertrait and an impl's bound; on a field, a
// local reference, an index, a method's result, a deref, an Rc's `as_ref`, a closure's parameter, a `for`, a `match`
// binding
use std::rc::Rc;

trait A { fn go(&self) -> u8; }
trait B { fn go(&self) -> u8; }
trait C: B {}
struct S;
impl A for S { fn go(&self) -> u8 { 1 } }
impl B for S { fn go(&self) -> u8 { 2 } }
impl C for S {}

struct V<T> { t: T, r: Rc<T>, v: Vec<T>, o: Option<T> }
impl<T: B> V<T> {
    fn get(&self) -> &T { &self.t }
    fn field(&self) -> u8 { self.t.go() }
    fn local(&self) -> u8 { let t = &self.t; t.go() }
    fn result(&self) -> u8 { self.get().go() + (*self.get()).go() }
    fn rc(&self) -> u8 { self.r.as_ref().go() + (*self.r).go() }
    fn closure(&self) -> u8 { let f = |x: &T| x.go(); f(&self.t) }
    fn looped(&self) -> u8 { let mut n = 0; for x in &self.v { n += x.go(); } n }
    fn matched(&self) -> u8 { match &self.o { Some(x) => x.go(), None => 0 } }
    fn folded(&self) -> u8 { self.v.iter().fold(0, |n, x| n + x.go()) }
}
struct R<T> { t: T }
impl<T> R<T> where T: B { fn b(&self) -> u8 { let r = &self.t; r.go() + self.t.go() } }
impl<T: B> R<&T> { fn c(&self) -> u8 { self.t.go() + (*self.t).go() } }
fn indexed<T: B>(v: &[T]) -> u8 { v[0].go() }
fn wherec<T>(v: &[T]) -> u8 where T: B { v[0].go() }
fn sup<T: C>(v: &[T]) -> u8 { v[0].go() + v.iter().map(|x| x.go()).sum::<u8>() }
fn other<T: A>(o: Option<&T>) -> u8 { o.map(|x| x.go()).unwrap_or(0) }

fn main() {
    let v = V { t: S, r: Rc::new(S), v: vec![S, S], o: Some(S) };
    println!("{} {} {} {} {}", v.field(), v.local(), v.result(), v.rc(), v.closure());
    println!("{} {} {}", v.looped(), v.matched(), v.folded());
    println!("{} {} {} {} {} {}", R { t: S }.b(), R { t: &S }.c(), indexed(&[S]), wherec(&[S]), sup(&[S, S]), other(Some(&S)));
}
