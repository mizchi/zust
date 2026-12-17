use std::marker::PhantomPinned;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPS: AtomicUsize = AtomicUsize::new(0);

struct Body {
    _pin: PhantomPinned,
}

impl Drop for Body {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::Relaxed);
    }
}

fn main() {
    let mut body = Box::pin(Some(Body { _pin: PhantomPinned }));
    body.set(Some(Body { _pin: PhantomPinned }));
    assert_eq!(DROPS.load(Ordering::Relaxed), 1);
    body.set(None);
    assert_eq!(DROPS.load(Ordering::Relaxed), 2);
    drop(body);
    assert_eq!(DROPS.load(Ordering::Relaxed), 2);
}
