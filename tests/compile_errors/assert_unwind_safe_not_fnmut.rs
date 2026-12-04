// `AssertUnwindSafe<F>` is `FnOnce()` where F is, and nothing else: no `FnMut`, and not of what is no closure
use std::panic::AssertUnwindSafe;
fn run_mut<F: FnMut()>(mut f: F) {
    f()
}
fn main() {
    let mut v = vec![1];
    run_mut(AssertUnwindSafe(|| v.push(1)));
}
