use std::ffi::c_void;
use std::marker::PhantomData;
use std::ops::Deref;

pub struct Symbol<T> {
    pointer: *mut c_void,
    pd: PhantomData<T>,
}

impl<T> Deref for Symbol<T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe {
            // Additional reference level for a dereference on `deref` return value.
            &*(&self.pointer as *const *mut _ as *const T)
        }
    }
}

extern "C" fn twice(x: i32) -> i32 {
    x * 2
}

fn main() {
    let s: Symbol<Option<extern "C" fn(i32) -> i32>> = Symbol { pointer: twice as *mut c_void, pd: PhantomData };
    let f: Option<extern "C" fn(i32) -> i32> = *s;
    println!("{}", f.unwrap()(21));
    let t: Symbol<usize> = Symbol { pointer: 7 as *mut c_void, pd: PhantomData };
    println!("{}", *t);
}
