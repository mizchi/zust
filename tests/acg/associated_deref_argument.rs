use std::ops::Deref;
struct Js(i32);
struct Channel(Js);
impl Deref for Channel {
    type Target = Js;
    fn deref(&self) -> &Js {
        &self.0
    }
}
trait FnOne {
    type Arg;
}
impl<A, R> FnOne for fn(A) -> R {
    type Arg = A;
}
struct Func<F>(F);
impl<F> Func<F> {
    fn call<A>(&self, _v: &A) -> u32
    where
        F: FnOne<Arg = A>,
    {
        17
    }
}
fn call<F: FnOne<Arg = A>, A>(_: &Func<F>, _v: &A) -> u32 {
    19
}
fn fun(j: Js) -> i32 {
    j.0
}
fn main() {
    let f = Func(fun as fn(Js) -> i32);
    let x = Channel(Js(42));
    println!("{} {}", f.call(&x), call(&f, &x));
}
