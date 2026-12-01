// A SystemTime moved by a Duration (httpdate's `UNIX_EPOCH + Duration::from_secs(n)`): `+` / `-` / `+=` / `-=`
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn main() {
    let a = at(1475419451);
    let mut b = a;
    b += Duration::from_millis(1500);
    let c = b - Duration::from_secs(1);
    let mut d = c;
    d -= Duration::from_nanos(500_000_000);
    println!("{:?}", a.duration_since(UNIX_EPOCH).unwrap().as_secs());
    println!("{:?}", b.duration_since(a).unwrap());
    println!("{:?} {}", c.duration_since(a).unwrap(), d == a);
    println!("{} {}", SystemTime::UNIX_EPOCH + Duration::ZERO == UNIX_EPOCH, a > c - Duration::from_secs(10));

    let ns = Duration::from_nanos(1);
    let early = UNIX_EPOCH - ns;
    println!("{:?}", early);
    println!("{} {} {}", early < UNIX_EPOCH, early + ns == UNIX_EPOCH, early.duration_since(UNIX_EPOCH).unwrap_err().duration() == ns);
    let mut t = UNIX_EPOCH - Duration::from_secs(1);
    t -= ns;
    println!("{:?} {:?}", t, UNIX_EPOCH.duration_since(t).unwrap());
    t += Duration::new(2, 1);
    println!("{}", t == UNIX_EPOCH + Duration::from_secs(1));

    let min = UNIX_EPOCH.checked_sub(Duration::from_secs(1u64 << 63)).unwrap();
    let max = min.checked_add(Duration::MAX).unwrap();
    println!("{} {} {}", min.checked_sub(ns).is_none(), max.checked_add(ns).is_none(), max.duration_since(min).unwrap() == Duration::MAX);
}
