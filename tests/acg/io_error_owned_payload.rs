use std::fmt;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPS: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
struct Payload;

impl fmt::Display for Payload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("payload")
    }
}

impl std::error::Error for Payload {}

impl Drop for Payload {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::Relaxed);
    }
}

fn main() {
    let error = io::Error::new(io::ErrorKind::InvalidData, Payload);
    assert!(error.get_ref().unwrap().is::<Payload>());
    assert_eq!(format!("{error}"), "payload");
    assert_eq!(format!("{error:?}"), "Custom { kind: InvalidData, error: Payload }");
    let payload = error.into_inner().unwrap().downcast::<Payload>().unwrap();
    assert_eq!(DROPS.load(Ordering::Relaxed), 0);
    drop(payload);
    assert_eq!(DROPS.load(Ordering::Relaxed), 1);
    drop(io::Error::other(Payload));
    assert_eq!(DROPS.load(Ordering::Relaxed), 2);
    assert!(io::Error::from(io::ErrorKind::Interrupted).into_inner().is_none());
}
