use std::alloc::{alloc_zeroed, dealloc, realloc, Layout};

unsafe extern "C" {
    fn aligned_alloc(align: usize, size: usize) -> *mut u8;
    fn free(ptr: *mut u8);
    #[link_name = "realloc"]
    fn c_realloc(ptr: *mut u8, size: usize) -> *mut u8;
}

fn main() {
    unsafe {
        let layout = Layout::from_size_align(33, 256).unwrap();
        let ptr = alloc_zeroed(layout);
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 256, 0);
        for i in 0..33 {
            assert_eq!(*ptr.add(i), 0);
            *ptr.add(i) = i as u8;
        }
        let ptr = realloc(ptr, layout, 4097);
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 256, 0);
        for i in 0..33 {
            assert_eq!(*ptr.add(i), i as u8);
        }
        dealloc(ptr, Layout::from_size_align(4097, 256).unwrap());

        let ptr = aligned_alloc(4096, 4096);
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 4096, 0);
        *ptr.add(2047) = 42;
        assert_eq!(c_realloc(ptr, 2048), ptr);
        let moved = c_realloc(ptr, 32768);
        assert!(!moved.is_null());
        assert_ne!(moved, ptr);
        assert_eq!(*moved.add(2047), 42);
        free(moved);
        let reused = aligned_alloc(4096, 4096);
        assert_eq!(reused, ptr);
        free(reused);

        let small = aligned_alloc(8, 8);
        assert!(!small.is_null());
        assert_eq!(small as usize % 8, 0);
        free(small);
        assert!(aligned_alloc(0, 4096).is_null());
        assert!(aligned_alloc(24, 48).is_null());
        assert!(aligned_alloc(64, 63).is_null());
        assert!(aligned_alloc(64, usize::MAX).is_null());
        assert!(aligned_alloc(1 << 30, 1 << 30).is_null());
    }
}
