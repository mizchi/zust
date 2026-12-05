// A `Copy` field read through an overloaded deref the field access makes (`unerased._object.error.inner` with
// `error: ManuallyDrop<Error>`, anyhow's context_chain_drop_rest): the copy holds what the place holds, not the
// borrow `deref(&..)` takes of it, so the owner can be dropped while the copy is used
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

struct VT {
    n: u32,
}

static V: VT = VT { n: 9 };

struct ErrorImpl<E = ()> {
    vtable: &'static VT,
    _object: E,
}

struct Own<T: ?Sized> {
    ptr: NonNull<T>,
}

impl<T: ?Sized> Copy for Own<T> {}

impl<T: ?Sized> Clone for Own<T> {
    fn clone(&self) -> Self {
        *self
    }
}

struct Error {
    inner: Own<ErrorImpl>,
}

struct Ctx<C, E> {
    _context: C,
    error: E,
}

fn rest<C>(b: Box<ErrorImpl<Ctx<C, ManuallyDrop<Error>>>>) -> u32 {
    let unerased = b;
    let inner = unerased._object.error.inner;
    drop(unerased);
    unsafe { (*inner.ptr.as_ptr()).vtable.n }
}

#[derive(Clone, Copy)]
struct P<'a> {
    r: &'a u32,
}

struct E<'a> {
    p: P<'a>,
}

fn main() {
    let v = Box::leak(Box::new(ErrorImpl { vtable: &V, _object: () }));
    let b = Box::new(ErrorImpl { vtable: &V, _object: Ctx { _context: 1u8, error: ManuallyDrop::new(Error { inner: Own { ptr: NonNull::from(v) } }) } });
    println!("{}", rest(b));
    let x = 1;
    let b = Box::new(ManuallyDrop::new(E { p: P { r: &x } }));
    let c = b.p;
    drop(b);
    println!("{}", c.r);
}
