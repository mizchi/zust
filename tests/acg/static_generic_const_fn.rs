// A static built by const fns generic over types whose bodies name none of them, through a trait's associated const
// read by its qualified path (parking_lot's `const_mutex`, `<RawMutex as lock_api::RawMutex>::INIT`, of tokio's
// `static ORPHAN_QUEUE`)
use std::marker::PhantomData;
mod lock_api {
    use std::cell::UnsafeCell;
    pub unsafe trait RawMutex { const INIT: Self; fn lock(&self); fn unlock(&self); }
    pub struct Mutex<R, T: ?Sized> { raw: R, data: UnsafeCell<T> }
    unsafe impl<R: RawMutex + Sync, T: ?Sized + Send> Sync for Mutex<R, T> {}
    impl<R: RawMutex, T> Mutex<R, T> {
        pub const fn const_new(raw_mutex: R, val: T) -> Mutex<R, T> { Mutex { raw: raw_mutex, data: UnsafeCell::new(val) } }
    }
    impl<R: RawMutex, T: ?Sized> Mutex<R, T> {
        pub fn with<U>(&self, f: impl FnOnce(&mut T) -> U) -> U { self.raw.lock(); let u = f(unsafe { &mut *self.data.get() }); self.raw.unlock(); u }
    }
}
mod parking_lot {
    use std::sync::atomic::{AtomicU8, Ordering};
    pub struct RawMutex { state: AtomicU8 }
    unsafe impl lock_api::RawMutex for RawMutex {
        const INIT: RawMutex = RawMutex { state: AtomicU8::new(0) };
        fn lock(&self) { self.state.store(1, Ordering::SeqCst) }
        fn unlock(&self) { self.state.store(0, Ordering::SeqCst) }
    }
    use super::lock_api;
    pub type Mutex<T> = lock_api::Mutex<RawMutex, T>;
    pub const fn const_mutex<T>(val: T) -> Mutex<T> { Mutex::const_new(<RawMutex as lock_api::RawMutex>::INIT, val) }
}
pub(crate) struct Mutex<T: ?Sized>(PhantomData<std::sync::Mutex<T>>, parking_lot::Mutex<T>);
impl<T> Mutex<T> {
    pub(crate) const fn const_new(t: T) -> Mutex<T> { Mutex(PhantomData, parking_lot::const_mutex(t)) }
}
struct Rx(u32);
pub(crate) struct OrphanQueueImpl<T> { sigchild: Mutex<Option<Rx>>, queue: Mutex<Vec<T>> }
impl<T> OrphanQueueImpl<T> {
    pub(crate) const fn new() -> Self { Self { sigchild: Mutex::const_new(None), queue: Mutex::const_new(Vec::new()) } }
}
static ORPHAN_QUEUE: OrphanQueueImpl<u64> = OrphanQueueImpl::new();
fn main() {
    ORPHAN_QUEUE.queue.1.with(|v| v.push(5));
    ORPHAN_QUEUE.sigchild.1.with(|n| *n = Some(Rx(3)));
    println!("{:?} {:?}", ORPHAN_QUEUE.queue.1.with(|v| v.clone()), ORPHAN_QUEUE.sigchild.1.with(|n| n.as_ref().map(|r| r.0)));
}
