use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPS: AtomicUsize = AtomicUsize::new(0);
static INHERENT_CLONES: AtomicUsize = AtomicUsize::new(0);

struct State;
struct NotClone(u8);
struct InherentClone;

impl InherentClone {
    fn clone(&self) -> Self {
        INHERENT_CLONES.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for State {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }
}

// futures-task's ArcWake clone callback keeps both raw Arc references alive.
unsafe fn increase_refcount<T>(data: *const ()) {
    let arc = ManuallyDrop::new(unsafe { Arc::<T>::from_raw(data.cast::<T>()) });
    let _arc_clone: ManuallyDrop<_> = arc.clone();
}

fn clone_borrowed<T>(wrapped: &ManuallyDrop<T>) {
    let _ = wrapped.clone();
}

fn clone_generic<T: Clone>(value: T) {
    let _ = value.clone();
}

fn main() {
    let arc = Arc::new(State);
    let data = Arc::into_raw(arc.clone()).cast::<()>();
    println!("{}", Arc::strong_count(&arc));
    unsafe { increase_refcount::<State>(data) };
    let count = Arc::strong_count(&arc);
    println!("{}", count);
    assert_eq!(count, 3);

    drop(unsafe { Arc::<State>::from_raw(data.cast::<State>()) });
    println!("{}", Arc::strong_count(&arc));
    drop(unsafe { Arc::<State>::from_raw(data.cast::<State>()) });
    println!("{}", Arc::strong_count(&arc));

    // The outer reference clones a shared reference even when the wrapper itself implements Clone.
    let owner = ManuallyDrop::new(arc.clone());
    let shared = &owner;
    let nested = &shared;
    let borrowed: &ManuallyDrop<Arc<State>> = nested.clone();
    println!("{}", Arc::strong_count(&**borrowed));
    clone_borrowed(shared);
    clone_generic(shared);
    let count = Arc::strong_count(&arc);
    println!("{}", count);
    assert_eq!(count, 2);
    drop(ManuallyDrop::into_inner(owner));
    drop(arc);
    println!("{}", DROPS.load(Ordering::SeqCst));

    let wrapped = ManuallyDrop::new(NotClone(7));
    let shared = &wrapped;
    let nested = &shared;
    let shallow: &ManuallyDrop<NotClone> = shared.clone();
    let inner: &ManuallyDrop<NotClone> = nested.clone();
    println!("{} {}", shallow.0, inner.0);

    let wrapped = ManuallyDrop::new(InherentClone);
    let shared = &wrapped;
    let _: &ManuallyDrop<InherentClone> = shared.clone();
    println!("{}", INHERENT_CLONES.load(Ordering::SeqCst));
}
