// A `self` taken by value whose result is of a lifetime of its own (anyhow's `Mut::extend<'b>(self) -> Mut<'b, T>`):
// what the receiver borrows does not reach the result, so the borrowed owner can be used while the result is
use std::marker::PhantomData;
use std::ptr::NonNull;

struct Mut<'a, T> {
    ptr: NonNull<T>,
    _m: PhantomData<&'a mut T>,
}

impl<'a, T> Mut<'a, T> {
    fn extend<'b>(self) -> Mut<'b, T> {
        Mut { ptr: self.ptr, _m: PhantomData }
    }
    fn keep(self) -> Mut<'a, T> {
        self
    }
}

struct Own {
    v: Box<u32>,
}

impl Own {
    fn by_mut(&mut self) -> Mut<'_, u32> {
        Mut { ptr: NonNull::from(&mut *self.v), _m: PhantomData }
    }
}

struct Holder<'h, T> {
    r: &'h T,
}

impl<'h, T> Holder<'h, T> {
    fn unbind<'z>(self) -> Holder<'z, u8> {
        Holder { r: &7 }
    }
}

fn down(mut o: Own) -> u32 {
    let inner = o.by_mut();
    let addr = inner.extend();
    let moved = std::mem::ManuallyDrop::new(o);
    let v = unsafe { *addr.ptr.as_ptr() };
    let _ = &moved;
    v
}

fn short(mut o: Own) -> u32 {
    let k = o.by_mut().keep();
    let v = unsafe { *k.ptr.as_ptr() };
    drop(o);
    v
}

fn main() {
    println!("{}", down(Own { v: Box::new(3) }));
    println!("{}", short(Own { v: Box::new(4) }));
    let mut x = 5u32;
    let h = Holder { r: &x };
    let u = h.unbind();
    x += 1;
    println!("{} {}", x, u.r);
}
