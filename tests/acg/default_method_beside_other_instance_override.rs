// A trait's default method on an instance whose impl does not override it, beside an impl for another instance of
// the same type that does (tokio's `Schedule::yield_now` on `Arc<current_thread::Handle>`, beside multi_thread's)
use std::sync::Arc;
mod task {
    pub(crate) trait Schedule: Sync + Sized + 'static {
        fn schedule(&self, n: u32);
        fn yield_now(&self, n: u32) { self.schedule(n + 100) }
    }
}
mod current_thread {
    use std::sync::Arc;
    pub(crate) struct Handle { pub(crate) id: u32 }
    impl crate::task::Schedule for Arc<Handle> {
        fn schedule(&self, n: u32) { println!("ct {} {}", self.id, n) }
    }
}
mod multi_thread {
    use std::sync::Arc;
    use crate::task;
    pub(crate) struct Handle { pub(crate) id: u32 }
    impl task::Schedule for Arc<Handle> {
        fn schedule(&self, n: u32) { println!("mt {} {}", self.id, n) }
        fn yield_now(&self, n: u32) { println!("mt yield {} {}", self.id, n) }
    }
}
use task::Schedule;
struct Core<S> { scheduler: S }
struct Harness<S: Schedule> { core: Core<S> }
impl<S: Schedule> Harness<S> {
    fn core(&self) -> &Core<S> { &self.core }
    fn poll(&self) { self.core().scheduler.yield_now(1); self.core().scheduler.schedule(2); }
}
fn main() {
    Harness { core: Core { scheduler: Arc::new(current_thread::Handle { id: 7 }) } }.poll();
    Harness { core: Core { scheduler: Arc::new(multi_thread::Handle { id: 8 }) } }.poll();
}
