// Raw pointers as hashbrown and allocator-api2 use them: a `*mut T` where a `*const T` is taken (an argument of a fn,
// an associated fn and a method, a struct field, a return value), `cast_mut` / `cast_const`, `write_bytes`,
// `align_offset` (in elements: usize::MAX when no whole number of them reaches the alignment), and
// `ptr::slice_from_raw_parts(_mut)`
use std::mem::align_of;
use std::ptr;

// (a type of the program's with fns named as the builtins: called as its own)
struct Own;
impl Own {
    fn slice_from_raw_parts(a: usize, b: usize) -> usize {
        a * 10 + b
    }
    fn from_raw_parts(a: u8) -> u8 {
        a + 1
    }
}

#[derive(Clone, Copy)]
struct Tag(u8);
struct Group(u8);
impl Group {
    unsafe fn load(ptr: *const Tag) -> Self {
        unsafe { Group((*ptr).0) }
    }
}
struct Inner {
    ctrl: *mut u8,
}
impl Inner {
    unsafe fn ctrl(&self, index: usize) -> *mut Tag {
        unsafe { self.ctrl.add(index).cast() }
    }
    fn first(&self) -> *const u8 {
        self.ctrl
    }
    fn peek(&self, p: *const u8) -> u8 {
        unsafe { *p }
    }
}
struct Iter {
    p: *const u8,
}
fn takes(p: *const u8) -> u8 {
    unsafe { *p }
}

#[repr(align(16))]
struct Aligned([u8; 16]);

fn main() {
    let mut buf = [7u8, 8, 9, 10];
    let inner = Inner { ctrl: buf.as_mut_ptr() };
    let g = unsafe { Group::load(inner.ctrl(1)) };
    let m: *mut u8 = inner.ctrl;
    let it = Iter { p: m };
    println!("{} {} {} {} {}", g.0, takes(m), unsafe { *it.p }, unsafe { *inner.first() }, inner.peek(m));

    let a = Aligned([0; 16]);
    let base = a.0.as_ptr();
    println!("{} {} {}", base.align_offset(16), unsafe { base.add(1) }.align_offset(16), unsafe { base.add(3) }.align_offset(4));
    let w = [0u32; 4];
    let odd = unsafe { (w.as_ptr() as *const u8).add(1) }.cast::<u32>();
    println!("{} {}", w.as_ptr().align_offset(align_of::<u32>()), odd.align_offset(4));
    let unit: *const () = &();
    println!("{}", unit.align_offset(1));

    let mut bytes = [1u8; 8];
    unsafe { bytes.as_mut_ptr().add(2).write_bytes(0xab, 3) };
    println!("{:?}", bytes);
    let mut words = [1u16; 4];
    unsafe { words.as_mut_ptr().write_bytes(0xff, 2) };
    println!("{:?}", words);

    let c: *const u8 = bytes.as_mut_ptr().cast_const();
    let mm: *mut u8 = c.cast_mut();
    unsafe { *mm = 9 };
    println!("{} {}", takes(mm.cast_const()), bytes[0]);

    let mut v = [1u32, 2, 3, 4];
    let raw: *mut [u32] = ptr::slice_from_raw_parts_mut(v.as_mut_ptr(), 3);
    let shared: *const [u32] = ptr::slice_from_raw_parts(v.as_ptr().wrapping_add(1), 2);
    unsafe { (&mut *raw)[0] = 10 };
    let s: &[u32] = unsafe { &*shared };
    println!("{} {:?} {:?}", unsafe { (&*raw).len() }, s, v);
    println!("{} {}", Own::slice_from_raw_parts(1, 2), Own::from_raw_parts(4));
}
