// A static initialized by the deprecated `std::sync::ONCE_INIT` named by its
// path (num_cpus' `static ONCE: Once = ::std::sync::ONCE_INIT;`).
#![allow(deprecated)]
use std::sync::Once;

static ONCE: Once = ::std::sync::ONCE_INIT;
static OTHER: Once = std::sync::ONCE_INIT;

fn main() {
    ONCE.call_once(|| println!("init"));
    ONCE.call_once(|| println!("again"));
    println!("{} {}", ONCE.is_completed(), OTHER.is_completed());
    OTHER.call_once(|| println!("other"));
    println!("{}", OTHER.is_completed());
}
