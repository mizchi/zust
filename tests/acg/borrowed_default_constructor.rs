use std::marker::PhantomData;
trait Item {
    type Raw;
}
trait Ext: Item + Sized {
    unsafe fn opt<'a>(ptr: *const Self::Raw) -> Option<&'a Self> {
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &*(ptr as *const Self) })
        }
    }
}
impl<T: Item> Ext for T {}
#[repr(transparent)]
struct Wrapper<T>(u32, PhantomData<T>);
impl<T> Item for Wrapper<T> {
    type Raw = u32;
}
fn borrow(n: &u32) -> Option<&Wrapper<u8>> {
    unsafe { Wrapper::opt(n) }
}
fn main() {
    println!("{}", borrow(&3).unwrap().0);
}
