// `AssertUnwindSafe<F>` is `FnOnce() -> R` where F is: `catch_unwind(AssertUnwindSafe(|| ..))`, also boxed
use std::panic::{self, AssertUnwindSafe};
struct Loud(&'static str);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn guarded<F: FnOnce() -> R, R>(f: F) -> Option<R> {
    panic::catch_unwind(AssertUnwindSafe(f)).ok()
}
fn run<F: FnOnce() -> R, R>(f: F) -> R {
    f()
}
fn main() {
    let mut n = 1;
    let r = panic::catch_unwind(AssertUnwindSafe(|| { n += 1; n * 2 }));
    println!("{:?} {n}", r.ok());
    let s = String::from("owned");
    println!("{:?}", guarded(move || s + "!"));
    // (the wrapper called itself, passed on as an `FnOnce`, boxed, and one never called)
    let w = AssertUnwindSafe(|| 5);
    println!("{}", w());
    let l = Loud("moved out");
    println!("{}", run(AssertUnwindSafe(move || { let l = l; l.0.len() })));
    let k = Loud("kept until the call ends");
    println!("{}", run(AssertUnwindSafe(move || { let n = (&k).0.len(); n })));
    let b = Loud("boxed");
    println!("{}", run(Box::new(AssertUnwindSafe(move || { let b = b; b.0.len() }))));
    let never = AssertUnwindSafe({ let l = Loud("never called"); move || { let l = l; l.0.len() } });
    drop(never);
    let unit: Result<(), _> = panic::catch_unwind(AssertUnwindSafe(|| println!("in")));
    println!("{}", unit.is_ok());
    // (called by name: the wrapper, a Box in it, and it in a Box)
    let a = Loud("a");
    let w = AssertUnwindSafe(move || { let a = a; a.0.len() });
    println!("{}", w());
    let b = Loud("b");
    let w = AssertUnwindSafe(Box::new(move || { let b = b; b.0.len() + 1 }));
    println!("{}", w());
    let c = Loud("c");
    let w = Box::new(AssertUnwindSafe(move || { let c = c; c.0.len() + 2 }));
    println!("{}", w());
    println!("end");
}
