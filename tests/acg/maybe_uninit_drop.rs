use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPPED: AtomicUsize = AtomicUsize::new(0);

struct Value(String);

impl Drop for Value {
    fn drop(&mut self) {
        DROPPED.fetch_add(self.0.len(), Ordering::Relaxed);
    }
}

fn main() {
    let mut value = MaybeUninit::new(Value(String::from("test")));
    unsafe { value.assume_init_drop() };
    drop(value);
    drop(MaybeUninit::<Value>::uninit());
    println!("{}", DROPPED.load(Ordering::Relaxed));
}
