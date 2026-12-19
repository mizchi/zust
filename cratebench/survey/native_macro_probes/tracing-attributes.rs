use std::sync::atomic::{AtomicBool, Ordering};

use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

static SAW_SPAN: AtomicBool = AtomicBool::new(false);

struct Capture;

impl Subscriber for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        assert_eq!(span.metadata().name(), "count");
        SAW_SPAN.store(true, Ordering::Relaxed);
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, _: &Event<'_>) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

#[tracing_attributes::instrument]
fn count(value: u8) -> u8 {
    value + 1
}

fn main() {
    tracing::subscriber::with_default(Capture, || assert_eq!(count(41), 42));
    assert!(SAW_SPAN.load(Ordering::Relaxed));
}
