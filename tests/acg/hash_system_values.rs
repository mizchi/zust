use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::thread;
use std::time::{Duration, Instant};

fn hash<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn main() {
    let duration = Duration::new(30, 4000);
    let mut fields = DefaultHasher::new();
    fields.write_u64(30);
    fields.write_u32(4000);
    assert_eq!(hash(&duration), fields.finish());

    let now = Instant::now();
    assert_eq!(hash(&now), hash(&(now + Duration::ZERO)));
    assert_ne!(hash(&now), hash(&(now + Duration::from_nanos(1))));

    let id = thread::current().id();
    assert_eq!(hash(&id), hash(&thread::current().id()));
    println!("ok");
}
