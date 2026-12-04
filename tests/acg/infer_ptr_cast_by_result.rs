// A cast to a pointer with `_` pointee as the argument of a generic fn: the pointee is the one the expected result
// gives (bytes' `slice::from_raw_parts_mut(ptr as *mut _, len)` into a `&mut [MaybeUninit<u8>]`)
use std::mem::MaybeUninit;
unsafe fn view<'a, T>(p: *mut T, len: usize) -> &'a mut [T] {
    unsafe { std::slice::from_raw_parts_mut(p, len) }
}
unsafe fn first<'a, T>(p: *const T) -> &'a T {
    unsafe { &*p }
}
fn main() {
    let mut b = [1u8, 2, 3];
    let s: &mut [MaybeUninit<u8>] = unsafe { view(b.as_mut_ptr() as *mut _, 3) };
    s[1] = MaybeUninit::new(9);
    println!("{}", s.len());
    let t: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(s.as_mut_ptr() as *mut _, 2) };
    t[0] += 1;
    let i: &i8 = unsafe { first(b.as_ptr() as *const _) };
    println!("{} {:?}", i, b);
}
