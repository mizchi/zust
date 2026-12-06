use std::sync::Arc;
use std::task::{RawWaker, RawWakerVTable, Waker};
trait Wake { fn wake(self: Arc<Self>); }
struct W(std::sync::atomic::AtomicUsize);
impl Wake for W { fn wake(self: Arc<Self>) { self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst); } }
unsafe fn clone_arc_raw<T: Wake + Send + Sync + 'static>(p: *const ()) -> RawWaker { unsafe { Arc::increment_strong_count(p as *const T) }; RawWaker::new(p, waker_vtable::<T>()) }
unsafe fn wake_arc_raw<T: Wake + Send + Sync + 'static>(p: *const ()) { let a = unsafe { Arc::from_raw(p as *const T) }; a.wake(); }
unsafe fn wake_by_ref_arc_raw<T: Wake + Send + Sync + 'static>(p: *const ()) { let a = std::mem::ManuallyDrop::new(unsafe { Arc::from_raw(p as *const T) }); Arc::clone(&a).wake(); }
unsafe fn drop_arc_raw<T: Wake + Send + Sync + 'static>(p: *const ()) { drop(unsafe { Arc::from_raw(p as *const T) }); }
fn waker_vtable<T: Wake + Send + Sync + 'static>() -> &'static RawWakerVTable {
    &RawWakerVTable::new(clone_arc_raw::<T>, wake_arc_raw::<T>, wake_by_ref_arc_raw::<T>, drop_arc_raw::<T>)
}
fn main() {
    let w = Arc::new(W(Default::default()));
    let raw = RawWaker::new(Arc::into_raw(w.clone()) as *const (), waker_vtable::<W>());
    let wk = unsafe { Waker::from_raw(raw) };
    wk.wake_by_ref(); let w2 = wk.clone(); w2.wake(); drop(wk);
    println!("{} {}", w.0.load(std::sync::atomic::Ordering::SeqCst), Arc::strong_count(&w));
}
