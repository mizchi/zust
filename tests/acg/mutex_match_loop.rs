use std::sync::{Arc, Mutex};
fn read(parent: &Arc<Mutex<u32>>, mut tries: u32) -> u32 {
    loop {
        let local = parent.clone();
        let guard = match local.try_lock() {
            Ok(guard) => guard,
            Err(_) => local.lock().unwrap(),
        };
        if tries == 0 { return *guard; }
        tries -= 1;
    }
}
fn main() { println!("{}", read(&Arc::new(Mutex::new(31)), 1)); }
