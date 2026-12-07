use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{RawWaker, RawWakerVTable, Waker};

static HITS: AtomicUsize = AtomicUsize::new(0);

const RAW: RawWaker = RawWaker::new(std::ptr::null(), &VTABLE);
const VTABLE: RawWakerVTable = RawWakerVTable::new(
    |_: *const ()| RAW,
    |_: *const ()| { HITS.fetch_add(2, Ordering::Relaxed); },
    |_: *const ()| { HITS.fetch_add(1, Ordering::Relaxed); },
    |_: *const ()| {},
);

const ADJUST: fn(u32) -> u32 = |value: u32| value + 4;

fn main() {
    let waker = unsafe { Waker::from_raw(RAW) };
    waker.wake_by_ref();
    waker.clone().wake();
    println!("{} {}", HITS.load(Ordering::Relaxed), ADJUST(5));
}
