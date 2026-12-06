use std::alloc::{GlobalAlloc, Layout, System};

struct Delegating;
unsafe impl GlobalAlloc for Delegating {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn verify(allocator: &impl GlobalAlloc, align: usize) {
    let layout = Layout::from_size_align(32, align).unwrap();
    unsafe {
        let p = allocator.alloc_zeroed(layout);
        assert!(!p.is_null());
        assert_eq!(p as usize % align, 0);
        assert_eq!(*p, 0);
        assert_eq!(*p.add(31), 0);
        *p.add(31) = 73;
        let p = allocator.realloc(p, layout, 64);
        assert!(!p.is_null());
        println!("{} {}", p as usize % align, *p.add(31));
        allocator.dealloc(p, Layout::from_size_align(64, align).unwrap());
    }
}

fn main() {
    verify(&System::default(), 8);
    verify(&System, 64);
    verify(&Delegating, 64);
}
