use std::marker::PhantomData;
trait Foreign: Sized {
    type Raw;
    unsafe fn wrap(x: *mut Self::Raw) -> Self;
}
trait Ext: Foreign {
    unsafe fn opt(x: *mut Self::Raw) -> Option<Self> {
        if x.is_null() {
            None
        } else {
            Some(unsafe { Self::wrap(x) })
        }
    }
}
impl<T: Foreign> Ext for T {}
struct Key<B>(*mut u8, PhantomData<B>);
impl<B> Foreign for Key<B> {
    type Raw = u8;
    unsafe fn wrap(x: *mut u8) -> Self {
        Key(x, PhantomData)
    }
}
struct Params {
    key: Option<Key<u32>>,
}
fn main() {
    let p = std::ptr::null_mut();
    let key = unsafe { Key::opt(p) };
    let r = Params { key };
    println!("{}", r.key.is_none());
}
