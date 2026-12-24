#![allow(deprecated)]
fn main() {
    let start = std::time::Instant::now();
    std::thread::sleep_ms(15);
    assert!(start.elapsed().as_millis() >= 10);
    println!("awake");
}
