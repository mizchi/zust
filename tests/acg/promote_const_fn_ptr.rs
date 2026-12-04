// A constant that holds fn pointers, borrowed for 'static: `&VTABLE` is the constant's own static data (rustc promotes
// it), not a copy in the frame of the fn that writes it.
use std::sync::atomic::AtomicPtr;
use std::{ptr, slice};

struct V {
    f: fn(u32) -> u32,
    n: u32,
}
fn one(x: u32) -> u32 {
    x + 1
}
fn two(x: u32) -> u32 {
    x * 2
}
const VT: V = V { f: one, n: 3 };
fn get() -> &'static V {
    &VT
}
fn lit() -> &'static V {
    &V { f: two, n: 4 }
}

// (a table of fns and the text beside it: the data points to a fn and to other data)
struct Named {
    name: &'static str,
    ops: [fn(u32) -> u32; 2],
}
const NAMED: Named = Named { name: "ops", ops: [one, two] };
fn named() -> &'static Named {
    &NAMED
}
fn pair() -> &'static (fn(u32) -> u32, &'static [u8]) {
    &(two, b"xy")
}

// (bytes' `Bytes::from_static`: the vtable of a value is a promoted constant)
pub struct Bytes {
    ptr: *const u8,
    len: usize,
    data: AtomicPtr<()>,
    vtable: &'static Vtable,
}
struct Vtable {
    clone: unsafe fn(&AtomicPtr<()>, *const u8, usize) -> Bytes,
    is_unique: unsafe fn(&AtomicPtr<()>) -> bool,
    drop: unsafe fn(&mut AtomicPtr<()>, *const u8, usize),
}
impl Bytes {
    pub const fn from_static(bytes: &'static [u8]) -> Self {
        Bytes { ptr: bytes.as_ptr(), len: bytes.len(), data: AtomicPtr::new(ptr::null_mut()), vtable: &STATIC_VTABLE }
    }
}
impl Clone for Bytes {
    fn clone(&self) -> Bytes {
        unsafe { (self.vtable.clone)(&self.data, self.ptr, self.len) }
    }
}
impl Drop for Bytes {
    fn drop(&mut self) {
        unsafe { (self.vtable.drop)(&mut self.data, self.ptr, self.len) }
    }
}
const STATIC_VTABLE: Vtable = Vtable { clone: static_clone, is_unique: static_is_unique, drop: static_drop };
unsafe fn static_clone(_: &AtomicPtr<()>, ptr: *const u8, len: usize) -> Bytes {
    let slice = slice::from_raw_parts(ptr, len);
    Bytes::from_static(slice)
}
unsafe fn static_is_unique(_: &AtomicPtr<()>) -> bool {
    false
}
unsafe fn static_drop(_: &mut AtomicPtr<()>, _: *const u8, _: usize) {}

// (something that writes over the frames the fns above have left)
fn noise() -> u64 {
    let a = [7u64; 64];
    a.iter().sum()
}

fn main() {
    let (a, b, n, p) = (get(), lit(), named(), pair());
    let s = noise();
    println!("{} {} {} {} {}", (a.f)(1), a.n, (b.f)(5), b.n, s);
    println!("{} {} {}", n.name, (n.ops[0])(10), (n.ops[1])(10));
    println!("{} {:?}", (p.0)(21), p.1);
    // (the same constant from two fns is one address)
    println!("{}", std::ptr::eq(get(), get()));
    let bytes = Bytes::from_static(b"hello world");
    let c = bytes.clone();
    let _ = noise();
    println!("{} {}", c.len, unsafe { (c.vtable.is_unique)(&c.data) });
}
