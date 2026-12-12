use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static CLONES: AtomicUsize = AtomicUsize::new(0);

struct Payload(u32);

impl Clone for Payload {
    fn clone(&self) -> Self {
        CLONES.fetch_add(1, Ordering::SeqCst);
        Payload(self.0)
    }
}

fn main() {
    let mut value = Arc::new(Payload(11));
    let original = Arc::as_ptr(&value);
    Arc::make_mut(&mut value).0 += 1;
    assert!(Arc::as_ptr(&value) == original);

    let shared = value.clone();
    Arc::make_mut(&mut value).0 += 1;
    assert_eq!(shared.0, 12);
    assert_eq!(value.0, 13);

    let weak = Arc::downgrade(&value);
    Arc::make_mut(&mut value).0 += 1;
    assert!(weak.upgrade().is_none());
    assert_eq!(value.0, 14);
    assert_eq!(CLONES.load(Ordering::SeqCst), 1);
}
