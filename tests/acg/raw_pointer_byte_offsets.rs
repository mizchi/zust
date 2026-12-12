fn main() {
    let mut bytes = [10u8, 20, 30, 40];
    let base = bytes.as_mut_ptr();
    let sized = base.cast::<[u8; 4]>();
    unsafe {
        let third = <*mut [u8; 4]>::byte_add(sized, 2);
        assert_eq!(*third.cast::<u8>(), 30);
        assert_eq!(*third.byte_sub(1).cast::<u8>(), 20);
        assert_eq!(*third.byte_offset(-2).cast::<u8>(), 10);
    }

    let borrowed = &sized;
    let fourth = borrowed.wrapping_byte_add(3);
    unsafe {
        assert_eq!(*fourth.cast::<u8>(), 40);
        assert_eq!(*fourth.wrapping_byte_sub(2).cast::<u8>(), 20);
        assert_eq!(*fourth.wrapping_byte_offset(-1).cast::<u8>(), 30);
    }

    let slice = core::ptr::slice_from_raw_parts_mut(base, 2);
    unsafe {
        let shifted = &mut *slice.byte_add(1);
        assert_eq!(shifted.len(), 2);
        assert_eq!(shifted[0], 20);
        shifted[1] = 33;
        let shifted = &*slice.cast_const().wrapping_byte_add(2);
        assert_eq!(shifted.len(), 2);
        assert_eq!(shifted[0], 33);
        assert_eq!(shifted[1], 40);
    }
}
