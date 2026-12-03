use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

fn main() {
    let m = Mutex::new(0u32);
    let cv = Condvar::new();
    let mut g = m.lock().unwrap();
    // (nobody notifies: the wait ends by its timeout; an early return, which std allows, waits out the rest)
    let deadline = Instant::now() + Duration::from_millis(5);
    let timed_out = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let (g2, r) = cv.wait_timeout(g, left).unwrap();
        g = g2;
        if r.timed_out() {
            break true;
        }
        if Instant::now() >= deadline + Duration::from_secs(5) {
            break false;
        }
    };
    println!("{} {}", *g, timed_out);
}
