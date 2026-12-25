use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPS: AtomicUsize = AtomicUsize::new(0);

struct Item(String);

impl Drop for Item {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }
}

fn init<T>(b: Box<MaybeUninit<T>>, v: T) -> Box<T> {
    Box::write(b, v)
}

fn main() {
    let b = Box::<Item>::new_uninit();
    let before = b.as_ptr();
    let v = init(b, Item("live".to_string()));
    println!(
        "{} {} {}",
        before == &*v as *const Item,
        v.0,
        DROPS.load(Ordering::SeqCst)
    );
    drop(v);
    println!("{}", DROPS.load(Ordering::SeqCst));
    let b = Box::write(Box::new_uninit(), 42u32);
    println!("{}", *b);
    let mut slot = Box::<u32>::new_uninit();
    slot.write(17);
    let ready: Box<u32> = unsafe { slot.assume_init() };
    println!("{}", *ready);
    drop(Box::<u32>::new_uninit());
}
