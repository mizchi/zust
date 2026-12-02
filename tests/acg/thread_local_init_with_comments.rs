// A `thread_local!` initializer with line comments in its block (regex-automata's THREAD_ID): the expansion is one
// line, which a `// ..` comment must not cut short
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
static COUNTER: AtomicUsize = AtomicUsize::new(3);
thread_local!(
    /// A thread local used to assign an ID to a thread.
    static THREAD_ID: usize = {
        let next = COUNTER.fetch_add(1, Ordering::Relaxed); // the next one
        // SAFETY: it isn't reused (the counter never wraps around, "they" say)
        if next == 0 {
            panic!("regex: thread ID allocation space exhausted // not a comment");
        }
        next
    };
);
thread_local! {
    static HITS: Cell<u32> = Cell::new(/* none yet */ 0);
}
fn main() {
    let a = THREAD_ID.with(|id| *id);
    HITS.with(|h| h.set(h.get() + a as u32));
    println!("{} {}", a, HITS.with(|h| h.get()));
}
