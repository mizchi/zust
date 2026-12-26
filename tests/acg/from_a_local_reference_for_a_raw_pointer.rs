// `impl<'a, T: TypeArray> From<&AutoElements<'a, T>> for *mut T` (jni's auto_elements.rs): From is std's and `*mut T`
// no type of the program's, but `&AutoElements`, a trait argument, is, so the impl is the program's to write (E0117
// before)
use std::marker::PhantomData;

pub trait TypeArray {}
impl TypeArray for i32 {}

pub struct AutoElements<'a, T: TypeArray> {
    ptr: *mut T,
    len: usize,
    _array: PhantomData<&'a ()>,
}

impl<'a, T: TypeArray> AutoElements<'a, T> {
    fn as_ptr(&self) -> *mut T {
        self.ptr
    }
}

impl<'a, T: TypeArray> From<&AutoElements<'a, T>> for *mut T {
    fn from(other: &AutoElements<'a, T>) -> *mut T {
        other.as_ptr()
    }
}

fn main() {
    let mut v = [1i32, 2, 3];
    let e = AutoElements { ptr: v.as_mut_ptr(), len: v.len(), _array: PhantomData };
    let p = e.as_ptr();
    unsafe {
        *p.add(1) = 20;
    }
    println!("{:?} {}", v, e.len);
}
