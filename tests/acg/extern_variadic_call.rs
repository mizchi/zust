// A C variadic fn called with arguments past its named ones (getrandom's `libc::syscall(SYS_futex, ..)`)
use std::ffi::{c_char, c_double, c_int, c_long};
unsafe extern "C" {
    fn syscall(num: c_long, ...) -> c_long;
    fn snprintf(buf: *mut c_char, n: usize, fmt: *const c_char, ...) -> c_int;
}
fn main() {
    // (SYS_getpid is 39 on x86-64 Linux: extra arguments are ignored)
    let a = unsafe { syscall(39) };
    let b = unsafe { syscall(39, 0usize, 1i32, 2i64) };
    println!("{}", a == b && a > 0);
    let mut buf = [0u8; 64];
    let n = unsafe {
        snprintf(buf.as_mut_ptr() as *mut c_char, buf.len(), c"%d %ld %.2f %s".as_ptr(), 7 as c_int, -3i64, 2.5 as c_double, c"ok".as_ptr())
    };
    println!("{} {:?}", n, std::str::from_utf8(&buf[..n as usize]).unwrap());
    let m = unsafe { snprintf(buf.as_mut_ptr() as *mut c_char, buf.len(), c"plain".as_ptr()) };
    println!("{} {:?}", m, std::str::from_utf8(&buf[..m as usize]).unwrap());
}
