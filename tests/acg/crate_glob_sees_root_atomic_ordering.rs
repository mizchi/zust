// A module's `use crate::*;` sees the crate root's imports, std's atomic `Ordering` among them (flume's select.rs:
// `self.2.store(true, Ordering::SeqCst)` with the root's `use std::sync::atomic::{AtomicBool, Ordering}`), and a module
// between it and the root, with `cmp::Ordering`, is not its scope.
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

mod select {
    use crate::*;

    pub struct Signal(pub AtomicBool, pub Arc<AtomicUsize>);

    impl Signal {
        pub fn fire(&self) -> bool {
            self.0.store(true, Ordering::SeqCst);
            self.1.fetch_add(1, Ordering::Relaxed);
            self.0.load(Ordering::Acquire)
        }
    }
}

mod sort {
    use std::cmp::Ordering;

    pub fn order(a: u8, b: u8) -> Ordering {
        a.cmp(&b)
    }

    pub mod count {
        use crate::*;

        pub fn bump(n: &AtomicUsize) -> usize {
            n.fetch_add(2, Ordering::SeqCst) + n.load(Ordering::SeqCst)
        }
    }
}

fn main() {
    let count = Arc::new(AtomicUsize::new(0));
    let s = select::Signal(AtomicBool::new(false), count.clone());
    println!("{} {}", s.fire(), count.load(Ordering::SeqCst));
    println!("{:?} {:?}", sort::order(1, 2), sort::order(3, 3));
    println!("{}", sort::count::bump(&count));
}
