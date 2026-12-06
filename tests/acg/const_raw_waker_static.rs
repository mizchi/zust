use std::task::{RawWaker, RawWakerVTable, Waker};

unsafe fn clone(_: *const ()) -> RawWaker {
    raw()
}

unsafe fn wake(_: *const ()) {
    println!("wake");
}

unsafe fn drop_waker(_: *const ()) {}

const VTABLE: RawWakerVTable = RawWakerVTable::new(clone, wake, wake, drop_waker);

const fn raw() -> RawWaker {
    RawWaker::new(std::ptr::null(), &VTABLE)
}

#[repr(transparent)]
struct SharedRawWaker(RawWaker);

unsafe impl Sync for SharedRawWaker {}

static RAW: SharedRawWaker = SharedRawWaker(raw());

fn main() {
    let waker = unsafe { &*(&RAW.0 as *const RawWaker as *const Waker) };
    waker.wake_by_ref();
}
