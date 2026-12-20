fn take(p: *const std::ffi::c_void) -> bool {
    p.is_null()
}
fn main() {
    println!("{}", take(&[] as *const _));
    fn empty(p: *mut u16) -> bool {
        p.is_null()
    }
    println!("{}", empty(&mut [] as *mut _));
}
