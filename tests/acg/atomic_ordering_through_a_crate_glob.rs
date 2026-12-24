// A module's `use crate::*;` sees the root's `use std::sync::atomic::Ordering` (flume's select.rs), in a nested
// module too
mod sel {
    use crate::*;
    pub fn set(b: &AtomicBool) -> bool {
        b.swap(true, Ordering::SeqCst)
    }
}

mod outer {
    pub mod inner {
        use crate::*;
        pub fn bump(n: &AtomicUsize) -> usize {
            n.fetch_add(2, Ordering::Relaxed) + n.load(Ordering::Acquire)
        }
    }
}

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn main() {
    let b = AtomicBool::new(false);
    let was = sel::set(&b);
    let n = AtomicUsize::new(3);
    println!("{} {} {}", was, b.load(Ordering::SeqCst), outer::inner::bump(&n));
}
