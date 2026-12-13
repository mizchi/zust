use std::sync::atomic::{AtomicUsize, Ordering};

static ERRORS: AtomicUsize = AtomicUsize::new(0);

struct Discard(u8);
struct Number(u16);

impl From<Discard> for () {
    fn from(error: Discard) {
        ERRORS.fetch_add(error.0 as usize, Ordering::Relaxed);
    }
}

impl From<Number> for u16 {
    fn from(error: Number) -> Self {
        error.0
    }
}

fn unit(result: Result<u8, Discard>) -> Result<u8, ()> {
    Ok(result?)
}

fn primitive(result: Result<u8, Number>) -> Result<u8, u16> {
    Ok(result?)
}

fn main() {
    assert_eq!(unit(Ok(42)), Ok(42));
    assert_eq!(ERRORS.load(Ordering::Relaxed), 0);
    assert_eq!(unit(Err(Discard(7))), Err(()));
    assert_eq!(ERRORS.load(Ordering::Relaxed), 7);
    assert_eq!(primitive(Ok(12)), Ok(12));
    assert_eq!(primitive(Err(Number(257))), Err(257));
}
