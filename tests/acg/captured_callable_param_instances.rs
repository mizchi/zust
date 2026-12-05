// A callable given for a type parameter whose bound binds its inputs' regions (`F: FnOnce(&P) -> R`), called from a
// closure of the function with the closure's own parameter: `try_with(p, |inner| f(inner))` (tokio's
// `CURRENT_PARKER.try_with(|inner| f(inner))`). A fn item, a method, a fn pointer and a closure for `F`, in one
// program: the closure's body is one for all of them.
struct P(u32);
struct U(u32);
impl P {
    fn unpark(&self) -> U {
        U(self.0)
    }
}
fn free(p: &P) -> U {
    U(p.0 + 1)
}
fn both(a: &P, b: &P) -> U {
    U(a.0 + b.0)
}
fn try_with<T, R>(v: &T, f: impl FnOnce(&T) -> R) -> R {
    f(v)
}
fn with_current<F, R>(p: &P, f: F) -> R
where
    F: FnOnce(&P) -> R,
{
    try_with(p, |inner| f(inner))
}
fn inline_bound<F: FnOnce(&P) -> R, R>(p: &P, f: F) -> R {
    try_with(p, |inner| f(inner))
}
fn impl_bound<R>(p: &P, f: impl FnOnce(&P) -> R) -> R {
    try_with(p, |inner| f(inner))
}
// (held by reference: called twice)
fn shared<F: Fn(&P) -> U>(p: &P, f: F) -> u32 {
    try_with(p, |inner| f(inner).0 + f(inner).0)
}
fn mutable<F>(p: &P, mut f: F) -> u32
where
    F: FnMut(&P) -> U,
{
    try_with(p, |inner| f(inner).0) + try_with(p, |inner| f(inner).0)
}
// (two inputs, one of them a borrow of the closure's local)
fn two<F: FnOnce(&P, &P) -> U>(p: &P, f: F) -> U {
    try_with(p, |inner| {
        let q = P(inner.0 * 2);
        f(inner, &q)
    })
}
thread_local! {
    static CUR: P = P(50);
}
fn with_tls<F, R>(f: F) -> Result<R, std::thread::AccessError>
where
    F: FnOnce(&P) -> R,
{
    CUR.try_with(|inner| f(inner))
}
fn main() {
    let p = P(5);
    let fp: fn(&P) -> U = free;
    println!("{} {} {} {}", with_current(&p, P::unpark).0, with_current(&p, free).0, with_current(&p, |p| U(p.0 + 2)).0, with_current(&p, fp).0);
    println!("{} {} {}", inline_bound(&p, free).0, inline_bound(&p, |p| p.0 * 3), inline_bound(&p, fp).0);
    println!("{} {}", impl_bound(&p, |p| p.0 * 4), impl_bound(&p, P::unpark).0);
    let k = 100;
    println!("{} {} {}", shared(&p, free), shared(&p, |p| U(p.0 + k)), mutable(&p, free));
    let mut calls = 0;
    println!("{} {}", mutable(&p, |p| { calls += 1; U(p.0 + calls) }), two(&p, both).0);
    println!("{} {}", with_tls(P::unpark).unwrap().0, with_tls(|p| p.0 + 1).unwrap());
}
