// std::backtrace (#254, anyhow's `backtrace!()`: `Some(std::backtrace::Backtrace::capture())`): zustc captures no stack,
// so a capture is std's without RUST_BACKTRACE, disabled
use std::backtrace::{Backtrace, BacktraceStatus};

fn main() {
    let b = Backtrace::capture();
    println!("{:?} {} [{:?}]", b.status() == BacktraceStatus::Disabled, b, b);
    let d = Backtrace::disabled();
    println!("{} {:?}", d, d.status());
    match b.status() {
        BacktraceStatus::Captured => println!("captured"),
        BacktraceStatus::Disabled => println!("disabled"),
        _ => println!("other"),
    }
}
