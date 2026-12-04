// bytes' UninitSlice: `slice::from_raw_parts_mut(ptr as *mut _, len)` whose pointee the annotated result gives, and
// `.into()` to a `&mut U` through an `impl From<&mut [..]> for &mut U`
use std::mem::MaybeUninit;
struct U([MaybeUninit<u8>]);
impl U {
    fn uninit(s: &mut [MaybeUninit<u8>]) -> &mut U {
        unsafe { &mut *(s as *mut [MaybeUninit<u8>] as *mut U) }
    }
    unsafe fn from_raw<'a>(ptr: *mut u8, len: usize) -> &'a mut U {
        let maybe_init: &mut [MaybeUninit<u8>] = unsafe { core::slice::from_raw_parts_mut(ptr as *mut _, len) };
        Self::uninit(maybe_init)
    }
    fn len(&self) -> usize {
        self.0.len()
    }
}
impl<'a> From<&'a mut [MaybeUninit<u8>]> for &'a mut U {
    fn from(s: &'a mut [MaybeUninit<u8>]) -> Self {
        U::uninit(s)
    }
}
fn spare(v: &mut Vec<u8>) -> &mut U {
    v.spare_capacity_mut().into()
}
fn main() {
    let mut b = [1u8, 2, 3];
    let u = unsafe { U::from_raw(b.as_mut_ptr(), 3) };
    println!("{}", u.len());
    let mut v: Vec<u8> = Vec::with_capacity(8);
    println!("{}", spare(&mut v).len() >= 8);
}
