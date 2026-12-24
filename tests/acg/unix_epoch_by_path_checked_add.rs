use std::time::{Duration, SystemTime};
fn two() -> Result<SystemTime, String> {
    let b = std::time::UNIX_EPOCH.checked_add(Duration::from_secs(1));
    let e = b.and_then(|s| s.checked_add(Duration::from_secs(1)));
    e.ok_or("x".to_string())
}
fn three() -> Result<SystemTime, String> {
    let u = std::time::UNIX_EPOCH;
    let b = u.checked_add(Duration::from_secs(1));
    let e = b.and_then(|s| s.checked_add(Duration::from_secs(1)));
    e.ok_or("x".to_string())
}
fn main() {
    println!("{:?} {:?}", two().is_ok(), three().is_ok());
}
