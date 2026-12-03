use std::sync::{Condvar, Mutex};
use std::time::Duration;

fn main() {
    let m = Mutex::new(0u32);
    let cv = Condvar::new();
    let g = m.lock().unwrap();
    // (nobody notifies: the wait ends by its timeout)
    let (g, r) = cv.wait_timeout(g, Duration::from_millis(5)).unwrap();
    println!("{} {}", *g, r.timed_out());
}
