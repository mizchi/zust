use std::alloc::{AllocError, Allocator, Global, Layout};
use std::ptr::NonNull;

struct Pool;

unsafe impl Allocator for Pool {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        println!("alloc {}", layout.size());
        Global.allocate(layout)
    }

    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        println!("free {}", layout.size());
        unsafe { Global.deallocate(ptr, layout) }
    }
}

impl Drop for Pool {
    fn drop(&mut self) { println!("pool"); }
}

struct Label(i32);

impl Drop for Label {
    fn drop(&mut self) { println!("label {}", self.0); }
}

fn test(take: bool) {
    let b = Box::new_in(Label(8), Pool);
    println!("{}", (*b).0);
    if take {
        let item = *b;
        drop(item);
    } else {
        drop(b);
    }
    println!("after");
}

fn main() {
    test(true);
    test(false);
    let empty = Box::new_in((), Pool);
    drop(empty);
}
