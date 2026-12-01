fn address(n: usize) -> *const u8 {
    core::ptr::null::<u8>().wrapping_add(n)
}

fn address_mut<T>(n: usize) -> *mut T {
    let pointer = core::ptr::null_mut::<u8>().wrapping_add(n);
    pointer.cast::<T>()
}

fn add_elements() -> *const u16 {
    core::ptr::null::<u16>().wrapping_add(3)
}

mod local {
    pub mod ptr {
        pub fn null() -> usize {
            17
        }
    }
}

fn main() {
    let null = || 7usize;
    assert_eq!(null().wrapping_add(4), 11);
    assert_eq!(local::ptr::null().wrapping_add(1), 18);
    assert_eq!(add_elements() as usize, 6);
    println!("{} {}", address(79) as usize, address_mut::<u32>(41) as usize);
}
