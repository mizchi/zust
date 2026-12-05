// `NonNull<T>` → `NonNull<dyn Trait>` (std's CoerceUnsized): also where a generic fn's argument is the coercion site,
// its type parameter from the result expected (anyhow's `Ref::from_raw(NonNull::new_unchecked(..))` for a `Ref<dyn StdError>`)
use std::fmt::Display;
use std::marker::PhantomData;
use std::ptr::NonNull;
struct Ref<'a, T: ?Sized> { ptr: NonNull<T>, _l: PhantomData<&'a T> }
impl<'a, T: ?Sized> Ref<'a, T> {
    fn from_raw(ptr: NonNull<T>) -> Self { Ref { ptr, _l: PhantomData } }
    fn deref(self) -> &'a T { unsafe { &*self.ptr.as_ptr() } }
}
struct W<E> { tag: u8, obj: E }
fn erase<E: Display + 'static>(w: &W<E>) -> Ref<'_, dyn Display> {
    Ref::from_raw(unsafe { NonNull::new_unchecked(std::ptr::addr_of!(w.obj).cast_mut()) })
}
fn main() {
    let w = W { tag: 1, obj: 42u32 };
    let r = erase(&w);
    println!("{} {}", w.tag, r.deref());
    let p: NonNull<dyn Display> = NonNull::from(&w.obj);
    println!("{}", unsafe { p.as_ref() });
    let x = 7u8;
    let q: NonNull<dyn Display> = unsafe { NonNull::new_unchecked(&x as *const u8 as *mut u8) };
    println!("{}", unsafe { q.as_ref() });
    let n = NonNull::from(&x);
    let s: NonNull<dyn Display> = n;
    println!("{}", unsafe { s.as_ref() });
    let a = [1u16, 2, 3];
    let sl: NonNull<[u16]> = NonNull::from(&a);
    println!("{}", unsafe { sl.as_ref() }.len());
}
