// The loan of a `&mut x` passed past a variadic fn's named parameters lasts until the call (E0499)
unsafe extern "C" {
    fn printf(f: *const u8, ...) -> i32;
}
fn main() {
    let mut x = 1i32;
    unsafe {
        printf(b"%p %p\n\0".as_ptr(), &mut x, &mut x);
    }
}
