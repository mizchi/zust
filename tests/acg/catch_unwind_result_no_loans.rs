use std::panic::{self, AssertUnwindSafe};
struct B { boxed: u32 }
impl B {
    fn set(&mut self, v: u32) {
        let result = panic::catch_unwind(AssertUnwindSafe(|| { let _ = self.boxed; }));
        self.boxed = v;
        match result { Ok(()) => {} Err(p) => panic::resume_unwind(p) }
    }
}
fn send_if<F: FnOnce(&mut Vec<u8>) -> bool>(lock0: &mut Vec<u8>, modify: F) -> bool {
    let mut lock = std::mem::take(lock0);
    let result = panic::catch_unwind(AssertUnwindSafe(|| modify(&mut lock)));
    match result {
        Ok(m) => { if !m { return false; } }
        Err(p) => { drop(lock); panic::resume_unwind(p); }
    };
    *lock0 = lock;
    true
}
fn t() -> std::thread::Result<u8> { Ok(1) }
fn main() {
    let mut b = B { boxed: 1 };
    b.set(7);
    let mut v = vec![1];
    println!("{} {} {:?}", b.boxed, send_if(&mut v, |l| { l.push(2); true }), v);
    if let Err(p) = t() { panic::resume_unwind(p); }
}
