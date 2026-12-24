// #2140: a generic call whose result is a raw pointer to its type parameter (`*mut B`, `*const B`) or the parameter
// itself (`W`) takes it from the expected type, and its argument is then deref-coerced to it, as rustc does
// (zstd-safe's `ptr_mut(&mut output)` of an `OutBufferWrapper` that derefs to the `ZSTD_outBuffer` an FFI call wants).
// Where the argument does not reach the expected input by deref, its own type decides (a `Box<S>` for a `Box<dyn
// Show>`, coerced after the call)
use std::ops::{Deref, DerefMut};

struct Raw {
    pos: usize,
}
struct Wrapper {
    buf: Raw,
}
impl Deref for Wrapper {
    type Target = Raw;
    fn deref(&self) -> &Raw {
        &self.buf
    }
}
impl DerefMut for Wrapper {
    fn deref_mut(&mut self) -> &mut Raw {
        &mut self.buf
    }
}

fn ptr_mut<B>(ptr: &mut B) -> *mut B {
    ptr as *mut B
}
fn cptr<B>(b: &B) -> *const B {
    b as *const B
}
fn copy_out<W: Copy>(rk: &W) -> W {
    *rk
}
fn id<T>(x: T) -> T {
    x
}
fn advance(raw: *mut Raw) {
    unsafe { (*raw).pos += 3 }
}

trait Show {
    fn show(&self) -> String;
}
struct S(u8);
impl Show for S {
    fn show(&self) -> String {
        format!("S({})", self.0)
    }
}

fn main() {
    let mut w = Wrapper { buf: Raw { pos: 1 } };
    advance(ptr_mut(&mut w));
    println!("{}", w.pos);
    let p: *mut Raw = ptr_mut(&mut w);
    unsafe { (*p).pos += 1 }
    println!("{}", w.pos);
    let q: *const Raw = cptr(&w);
    println!("{}", unsafe { (*q).pos });
    let x: u8 = 4;
    let rk: &u8 = &x;
    let y: u8 = copy_out(&rk);
    println!("{}", y);
    let s = String::from("text");
    let t: &str = id(&s);
    println!("{}", t);
    let b: Box<dyn Show> = id(Box::new(S(9)));
    println!("{}", b.show());
    let n: u64 = id(7);
    println!("{}", n);
}
