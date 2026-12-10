// A raw pointer's own method by the pointer type's path, `<*const T>::cast(next)` (a reference coerces to the
// pointer, as in ash's `push_next`), and `CStr::from_bytes_with_nul_unchecked` through `core::ffi`
use core::ffi;
use core::ffi::*;

trait Ext {
    fn tag(&self) -> u32;
}

#[repr(C)]
struct Node {
    tag: u32,
    next: *const Node,
}

impl Ext for Node {
    fn tag(&self) -> u32 {
        self.tag
    }
}

fn erase<T: Ext + ?Sized>(next: &mut T) -> *const u8 {
    <*const T>::cast(next)
}

fn main() {
    let mut a = Node { tag: 7, next: core::ptr::null() };
    let p = erase(&mut a);
    let back = unsafe { &*<*const u8>::cast::<Node>(p) };
    println!("{} {} {}", p.is_null(), back.tag(), <*const Node>::is_null(back.next));
    let q: *mut u32 = &mut a.tag;
    unsafe { <*mut u32>::write(q, 9) };
    println!("{}", a.tag);
    let n = unsafe { ffi::CStr::from_bytes_with_nul_unchecked(b"vkCreateInstance\0") };
    let m: &CStr = unsafe { CStr::from_bytes_with_nul_unchecked(b"ab\0") };
    println!("{:?} {} {:?}", n, m.to_bytes().len(), m.to_str());
}
