// A `*const T` is no `*mut T`: only the other way is a coercion, also at a call through a closure's bound
fn with<T, R>(v: &T, f: impl FnOnce(*mut T) -> R) -> R {
    let p: *const T = v;
    f(p)
}
fn main() {
    let x = 5u8;
    println!("{}", with(&x, |ptr| unsafe { *ptr }));
}
