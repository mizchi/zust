use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
static TOTAL: AtomicUsize = AtomicUsize::new(0);
static N: AtomicUsize = AtomicUsize::new(0);
struct Count;
#[global_allocator]
static HEAP: Count = Count;
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            TOTAL.fetch_add(layout.size() + layout.align(), Ordering::Relaxed);
            N.fetch_add(1, Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        TOTAL.fetch_sub(layout.size() + layout.align(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[repr(align(64))]
struct Word(u64);
fn main() {
    let before = TOTAL.load(Ordering::Relaxed);
    let count = N.load(Ordering::Relaxed);
    {
        let b = std::hint::black_box(Box::new(Word(17)));
        assert_eq!(b.0, 17);
        assert!(N.load(Ordering::Relaxed) > count);
    }
    assert_eq!(TOTAL.load(Ordering::Relaxed), before);
    unsafe {
        let layout = Layout::from_size_align(40, 8).unwrap();
        let p = std::hint::black_box(std::alloc::alloc_zeroed(layout));
        assert_eq!(TOTAL.load(Ordering::Relaxed), before + 48);
        let p = std::alloc::realloc(p, layout, 80);
        std::alloc::dealloc(p, Layout::from_size_align(80, 8).unwrap());
    }
    let mut v = Vec::<u16>::with_capacity(13);
    v.push(42);
    v.reserve(25);
    for x in v {
        assert_eq!(x, 42);
    }
    assert_eq!(TOTAL.load(Ordering::Relaxed), before);
    let mut s = Vec::<u32>::with_capacity(15);
    s.push(5);
    drop(s.into_boxed_slice());
    assert_eq!(TOTAL.load(Ordering::Relaxed), before);
    let x = String::from("ok").into_boxed_str();
    drop(x);
    assert_eq!(TOTAL.load(Ordering::Relaxed), before);
    for capacity in [0, 13] {
        let words = Some(Vec::<u32>::with_capacity(capacity).into_boxed_slice());
        let text = Some(String::with_capacity(capacity).into_boxed_str());
        assert!(words.is_some() && text.is_some());
        drop(words);
        drop(text);
        assert_eq!(TOTAL.load(Ordering::Relaxed), before);
    }
}
