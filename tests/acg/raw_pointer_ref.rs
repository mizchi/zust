// Raw pointer views keep the metadata of a non-null wide pointer.
unsafe fn shared<'a, T>(p: *const T) -> Option<&'a T> {
    unsafe { p.as_ref() }
}

fn is_missing(p: *const u8) -> bool {
    unsafe { p.as_ref() }.is_none()
}

fn main() {
    let mut number = 41u32;
    let raw = &mut number as *mut u32;
    assert_eq!(unsafe { (&raw).as_ref() }.copied(), Some(41));
    *unsafe { raw.as_mut() }.unwrap() += 1;
    assert_eq!(unsafe { shared(raw.cast_const()) }.copied(), Some(42));
    println!("{} {}", number, is_missing(core::ptr::null()));
    assert!(unsafe { core::ptr::null_mut::<u32>().as_mut() }.is_none());

    let mut values = [4u8, 5, 6];
    let slice: *mut [u8] = &mut values[..];
    let mutable = unsafe { slice.as_mut() }.unwrap();
    mutable[1] = 8;
    let shared = unsafe { slice.as_ref() }.unwrap();
    println!("{:?} {}", shared, shared.len());
    let null_slice = core::ptr::slice_from_raw_parts(core::ptr::null::<u8>(), 17);
    assert!(unsafe { null_slice.as_ref() }.is_none());
}
