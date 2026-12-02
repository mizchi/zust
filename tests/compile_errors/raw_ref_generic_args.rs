fn main() {
    let p = core::ptr::null::<u8>();
    unsafe { let _ = p.as_ref::<u8>(); }
}
