// std::backtrace (#254, anyhow's `backtrace!()`: `Some(std::backtrace::Backtrace::capture())`): zustc captures no stack,
// so a capture is std's without RUST_BACKTRACE, disabled (what a capture holds depends on the environment: only that it
// is a status of its kinds is compared)
use std::backtrace::{Backtrace, BacktraceStatus};

fn main() {
    let b = Backtrace::capture();
    println!("{}", matches!(b.status(), BacktraceStatus::Disabled | BacktraceStatus::Captured | BacktraceStatus::Unsupported));
    let d = Backtrace::disabled();
    println!("{} {:?} [{:?}]", d, d.status(), d);
    match d.status() {
        BacktraceStatus::Captured => println!("captured"),
        BacktraceStatus::Disabled => println!("disabled"),
        _ => println!("other"),
    }
}
