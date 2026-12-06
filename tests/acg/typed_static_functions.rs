use std::sync::{Mutex, RwLock};

fn identity<T>(value: T) -> T {
    value
}

static ID: fn(u32) -> u32 = identity;
static ITEMS: fn() -> RwLock<Vec<u32>> = Default::default;
static OTHER: fn() -> Mutex<Vec<u32>> = std::default::Default::default;

fn main() {
    let lock = ITEMS();
    let other = OTHER();
    lock.write().unwrap().push(ID(31));
    other.lock().unwrap().push(32);
    println!("{} {}", lock.read().unwrap()[0], other.lock().unwrap()[0]);
}
