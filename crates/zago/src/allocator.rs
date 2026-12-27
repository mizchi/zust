//! mimalloc for the Linux GNU command-line tools that compile in process.
use libmimalloc_sys as mi;
use std::alloc::{GlobalAlloc, Layout};

pub struct Allocator;

#[inline]
fn ordinary(size: usize, align: usize) -> bool {
    // Only rely on natural alignment up to a machine word and when
    // the allocation is at least that large.
    align <= size && align <= align_of::<usize>()
}

// SAFETY: mi_malloc and mi_zalloc provide natural alignment. Use the
// aligned API for larger alignments, including when resizing. All these
// pointers can be freed with mi_free, even on a different thread.
unsafe impl GlobalAlloc for Allocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ordinary(layout.size(), layout.align()) {
            unsafe { mi::mi_malloc(layout.size()).cast() }
        } else {
            unsafe { mi::mi_malloc_aligned(layout.size(), layout.align()).cast() }
        }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if ordinary(layout.size(), layout.align()) {
            unsafe { mi::mi_zalloc(layout.size()).cast() }
        } else {
            unsafe { mi::mi_zalloc_aligned(layout.size(), layout.align()).cast() }
        }
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, _: Layout) {
        unsafe { mi::mi_free(ptr.cast()) }
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if ordinary(size.min(layout.size()), layout.align()) {
            unsafe { mi::mi_realloc(ptr.cast(), size).cast() }
        } else {
            unsafe { mi::mi_realloc_aligned(ptr.cast(), size, layout.align()).cast() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocation_and_resize_preserve_alignment_and_contents() {
        for align in [1, 2, 4, 8, 16, 32, 4096] {
            for size in [1, 3, 7, 8, 9, 16, 17, 128, 2048] {
                for zeroed in [false, true] {
                    let mut layout = Layout::from_size_align(size, align).unwrap();
                    // SAFETY: each allocation is checked before use. Every access is
                    // within the current layout and the last layout is used to free it.
                    unsafe {
                        let mut p = if zeroed {
                            Allocator.alloc_zeroed(layout)
                        } else {
                            Allocator.alloc(layout)
                        };
                        assert!(!p.is_null() && p.addr() % align == 0);
                        if zeroed {
                            assert!(std::slice::from_raw_parts(p, size).iter().all(|&b| b == 0));
                        }
                        for next in [size * 3 + 11, 1, size + 1] {
                            p.write_bytes(0x55, layout.size());
                            p = Allocator.realloc(p, layout, next);
                            assert!(!p.is_null() && p.addr() % align == 0);
                            let retained = std::slice::from_raw_parts(p, next.min(layout.size()));
                            assert!(retained.iter().all(|&b| b == 0x55));
                            layout = Layout::from_size_align(next, align).unwrap();
                        }
                        Allocator.dealloc(p, layout);
                    }
                }
            }
        }
    }

    #[test]
    fn free_after_allocating_thread_exits() {
        for align in [1, 8, 512] {
            let layout = Layout::from_size_align(96, align).unwrap();
            let addr = std::thread::spawn(move || {
                // SAFETY: non-empty layout, ownership passed to the joining thread.
                let p = unsafe { Allocator.alloc(layout) };
                assert!(!p.is_null());
                p.expose_provenance()
            })
            .join()
            .unwrap();
            // SAFETY: original allocation and layout, no other users.
            unsafe { Allocator.dealloc(std::ptr::with_exposed_provenance_mut(addr), layout) }
        }
    }
}
