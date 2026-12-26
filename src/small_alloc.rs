//! musl serializes frequent small allocations across compiler threads.
//! Reuse blocks on the freeing thread. At most 264 KiB of payload is
//! retained per live thread. Larger or over-aligned requests go to System.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr::null_mut;

const ALIGN: usize = 16;
const CLASSES: usize = 32;
const LIMIT: usize = 32;

struct Bin {
    len: Cell<usize>,
    slots: [Cell<*mut u8>; LIMIT],
}

impl Bin {
    const fn new() -> Self {
        Self {
            len: Cell::new(0),
            slots: [const { Cell::new(null_mut()) }; LIMIT],
        }
    }
    #[inline]
    fn take(&self) -> Option<*mut u8> {
        let i = self.len.get().checked_sub(1)?;
        let block = self.slots.get(i)?.get();
        self.len.set(i);
        Some(block)
    }
    #[inline]
    fn put(&self, ptr: *mut u8) -> Option<()> {
        let i = self.len.get();
        self.slots.get(i)?.set(ptr);
        self.len.set(i + 1);
        Some(())
    }
}

struct Local([Bin; CLASSES]);
thread_local! {
    static CACHE: Local = const { Local([const { Bin::new() }; CLASSES]) };
}

#[inline]
fn storage(index: usize) -> Layout {
    // SAFETY: indices are in 0..CLASSES, ALIGN is a power of two.
    unsafe { Layout::from_size_align_unchecked((index + 1) * ALIGN, ALIGN) }
}

#[inline]
fn class(layout: Layout) -> Option<usize> {
    if layout.align() <= ALIGN && (1..=CLASSES * ALIGN).contains(&layout.size()) {
        Some((layout.size() - 1) / ALIGN)
    } else {
        None
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        for (i, bin) in self.0.iter().enumerate() {
            while let Some(block) = bin.take() {
                // SAFETY: every cached block came from System with this class's layout.
                unsafe { System.dealloc(block, storage(i)) }
            }
        }
    }
}

struct Allocator;
#[cfg_attr(target_env = "musl", global_allocator)]
static ALLOCATOR: Allocator = Allocator;

// SAFETY: both paths use System with identical layouts on allocation
// and release, even when a block crosses threads or TLS is unavailable.
// A bin owns each block until it is handed out or returned to System.
unsafe impl GlobalAlloc for Allocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(i) = class(layout) else {
            return unsafe { System.alloc(layout) };
        };
        if let Ok(Some(p)) = CACHE.try_with(|cache| cache.0[i].take()) {
            return p;
        }
        unsafe { System.alloc(storage(i)) }
    }
    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let Some(i) = class(layout) else {
            return unsafe { System.dealloc(ptr, layout) };
        };
        if !matches!(CACHE.try_with(|cache| cache.0[i].put(ptr)), Ok(Some(()))) {
            unsafe { System.dealloc(ptr, storage(i)) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_boundaries_alignment_and_zeroing() {
        for size in [1, 7, 16, 17, 511, 512, 513, 2048] {
            for align in [1, 8, 16, 32, 4096] {
                let layout = Layout::from_size_align(size, align).unwrap();
                let mut live = Vec::new();
                // SAFETY: every allocation is non-empty. Check each pointer
                // before touching it and return it with the original layout.
                unsafe {
                    for _ in 0..LIMIT + 2 {
                        let p = ALLOCATOR.alloc(layout);
                        assert!(!p.is_null());
                        assert_eq!(p.addr() % align, 0);
                        assert!(!live.contains(&p));
                        p.write_bytes(13, size);
                        live.push(p);
                    }
                    for p in live {
                        ALLOCATOR.dealloc(p, layout);
                    }
                    let p = ALLOCATOR.alloc_zeroed(layout);
                    assert!(!p.is_null());
                    assert_eq!(p.addr() % align, 0);
                    assert!(std::slice::from_raw_parts(p, size).iter().all(|&c| c == 0));
                    let q = ALLOCATOR.realloc(p, layout, size + 32);
                    assert!(!q.is_null());
                    assert!(std::slice::from_raw_parts(q, size).iter().all(|&c| c == 0));
                    ALLOCATOR.dealloc(q, Layout::from_size_align(size + 32, align).unwrap());
                }
            }
        }
    }

    #[test]
    fn a_live_block_can_outlast_its_allocating_thread() {
        let layout = Layout::from_size_align(79, 8).unwrap();
        // SAFETY: move exclusive ownership across the join, preserving
        // provenance. The block is still live when the first cache drops.
        let address = std::thread::spawn(move || unsafe {
            let p = ALLOCATOR.alloc(layout);
            assert!(!p.is_null());
            p.write_bytes(44, layout.size());
            p.expose_provenance()
        })
        .join()
        .unwrap();
        std::thread::spawn(move || unsafe {
            let p = std::ptr::with_exposed_provenance_mut::<u8>(address);
            assert!(
                std::slice::from_raw_parts(p, layout.size())
                    .iter()
                    .all(|&c| c == 44)
            );
            ALLOCATOR.dealloc(p, layout);
        })
        .join()
        .unwrap();
    }
}
