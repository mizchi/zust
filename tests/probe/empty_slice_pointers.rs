use std::ptr::NonNull;

fn main() {
    let mut empty: Box<[u64]> = Vec::new().into_boxed_slice();
    let data = empty.as_ptr();
    let mutable_data = empty.as_mut_ptr();
    assert!(NonNull::new(data as *mut u64).is_some());
    assert!(NonNull::new(mutable_data).is_some());
    assert_eq!(data as usize % 8, 0);
    assert_eq!(mutable_data as usize % 8, 0);
    let view: &[u64] = &empty;
    assert_eq!(view.as_ptr(), data);

    let values = vec![1u64, 2, 3].into_boxed_slice();
    let data = values.as_ptr();
    unsafe { assert_eq!(*data.add(1), 2); }

    let allocated = Vec::<u64>::with_capacity(8).into_boxed_slice();
    assert!(NonNull::new(allocated.as_ptr() as *mut u64).is_some());
}
