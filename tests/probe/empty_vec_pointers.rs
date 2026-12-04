#![allow(useless_ptr_null_checks)]

use std::mem::ManuallyDrop;
use std::ptr::NonNull;

#[repr(align(64))]
struct Aligned;

fn main() {
    let mut empty: Vec<u64> = Vec::new();
    let pointer = empty.as_mut_ptr();
    assert!(!pointer.is_null());
    assert_eq!(pointer as usize % 8, 0);
    assert!(empty.as_ptr() == pointer);
    assert!(empty.as_slice().as_ptr() == pointer);
    assert!(empty.as_mut_slice().as_mut_ptr() == pointer);
    assert!(empty.iter().as_slice().as_ptr() == pointer);
    assert!(empty.split_at(0).0.as_ptr() == pointer);
    assert!(!empty.spare_capacity_mut().as_mut_ptr().is_null());

    let aligned: Vec<Aligned> = Vec::with_capacity(0);
    assert!(!aligned.as_ptr().is_null());
    assert_eq!(aligned.as_ptr() as usize % 64, 0);

    let mut allocated: Vec<u64> = Vec::with_capacity(4);
    let data = allocated.as_mut_ptr();
    allocated.push(19);
    assert!(allocated.as_ptr() == data);
    assert_eq!(allocated[0], 19);

    let string = String::new();
    assert!(!string.as_str().as_ptr().is_null());
    assert!(!string.as_bytes().as_ptr().is_null());
    let mut source = ManuallyDrop::new(Vec::<u8>::with_capacity(0));
    let raw = NonNull::new(source.as_mut_ptr()).unwrap();
    let mut restored = unsafe { Vec::from_raw_parts(raw.as_ptr(), 0, 0) };
    restored.push(7);
    assert_eq!(restored[0], 7);
}
