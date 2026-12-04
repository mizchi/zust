// A Box of a closure that gives a capture away is `FnOnce` only
fn run_mut<F: FnMut()>(mut f: F) {
    f()
}
fn main() {
    let s = String::new();
    run_mut(Box::new(move || drop(s)));
}
