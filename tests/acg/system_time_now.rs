// SystemTime::now / elapsed: the realtime clock
use std::time::{SystemTime, UNIX_EPOCH, Duration};
fn main() {
    let now = SystemTime::now();
    let d = now.duration_since(UNIX_EPOCH).unwrap();
    println!("{}", d.as_secs() > 1_700_000_000);
    let e = now.elapsed().unwrap();
    println!("{}", e < Duration::from_secs(5));
    let later = SystemTime::now();
    println!("{}", later >= now);
    let t2 = std::time::SystemTime::now();
    println!("{}", t2.duration_since(now).is_ok());
}
