// A Box of a closure is each Fn trait the closure is and no more (std's impls for `Box<F>`): one that only
// implements `FnMut` is no `Fn` behind a `&`, and one that gives a capture away is no `FnMut`
fn run_mut<F: FnMut()>(mut f: F) {
    f()
}
fn main() {
    let mut v = vec![1];
    let b = Box::new(|| v.push(1));
    run_mut(&b);
}
