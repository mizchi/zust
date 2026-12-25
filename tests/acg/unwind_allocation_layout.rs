use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Count;
#[global_allocator]
static HEAP: Count = Count;
static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if layout.align() == 64 && !p.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if layout.align() == 64 {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        unsafe { System.dealloc(p, layout) }
    }
}

#[repr(align(64))]
struct Item(u8);
impl Drop for Item {
    fn drop(&mut self) {
        println!("drop {}", self.0);
        if self.0 == 1 { panic!("drop"); }
    }
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    assert!(catch_unwind(|| drop(Box::new(Item(1)))).is_err());
    assert_eq!(LIVE.load(Ordering::Relaxed), 0);
    assert!(catch_unwind(|| {
        let v = vec![Item(0), Item(1), Item(2)];
        drop(v);
    }).is_err());
    assert_eq!(LIVE.load(Ordering::Relaxed), 0);
    assert!(catch_unwind(|| {
        let item: Box<dyn std::any::Any> = Box::new(Item(1));
        drop(item);
    }).is_err());
    assert_eq!(LIVE.load(Ordering::Relaxed), 0);
}
