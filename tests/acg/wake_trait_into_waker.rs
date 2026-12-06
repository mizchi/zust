// `std::task::Wake` and `Waker: From<Arc<W>>`: wake / wake_by_ref / clone / drop reach the Arc'd waker.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Wake, Waker};

struct Counter(AtomicUsize);

impl Wake for Counter {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(10, Ordering::SeqCst);
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

struct Plain;

impl Wake for Plain {
    fn wake(self: Arc<Self>) {
        println!("plain woke");
    }
}

fn main() {
    let c = Arc::new(Counter(AtomicUsize::new(0)));
    let w: Waker = c.clone().into();
    w.wake_by_ref();
    let w2 = w.clone();
    println!("count {}", Arc::strong_count(&c));
    w2.wake();
    drop(w);
    println!("{} {}", c.0.load(Ordering::SeqCst), Arc::strong_count(&c));
    let p = Waker::from(Arc::new(Plain));
    p.wake_by_ref();
    p.wake();
}
