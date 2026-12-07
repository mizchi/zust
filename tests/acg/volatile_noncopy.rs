use std::mem::MaybeUninit;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPPED: AtomicUsize = AtomicUsize::new(0);

struct Record(usize);

impl Drop for Record {
    fn drop(&mut self) {
        DROPPED.fetch_add(self.0, Ordering::Relaxed);
    }
}

fn main() {
    let mut slot = MaybeUninit::new(Record(3));
    let pointer = slot.as_mut_ptr();
    let record = unsafe {
        ptr::write_volatile(pointer, Record(5));
        ptr::read_volatile(pointer)
    };
    println!("{} {}", record.0, DROPPED.load(Ordering::Relaxed));
    drop(record);
    println!("{}", DROPPED.load(Ordering::Relaxed));
}
