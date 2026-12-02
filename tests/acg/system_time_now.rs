// SystemTime::now / elapsed: the realtime clock; the arithmetic on fixed times
use std::time::{SystemTime, UNIX_EPOCH, Duration};
fn main() {
    let now = SystemTime::now();
    let d = now.duration_since(UNIX_EPOCH).unwrap();
    println!("{}", d.as_secs() > 1_700_000_000);
    println!("{}", now.elapsed().is_ok());
    let later = SystemTime::now();
    println!("{}", later >= now);
    let t2 = std::time::SystemTime::now();
    println!("{}", t2.duration_since(now).is_ok());
    let a = UNIX_EPOCH + Duration::from_secs(100);
    let b = UNIX_EPOCH + Duration::from_millis(250_500);
    println!("{:?} {}", b.duration_since(a).unwrap(), a.duration_since(b).is_err());
    println!("{}", a.duration_since(UNIX_EPOCH).unwrap().as_secs());
}
