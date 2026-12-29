//! The bounds of the main thread's stack, found without reading `/proc/self/maps`.
//!
//! Rust's runtime asks `pthread_getattr_np` for them before `main` (to say "has overflowed its stack" rather than
//! only die by a signal). glibc's answer for the main thread reads `/proc/self/maps` line by line with `sscanf`: a
//! sixth of the instructions of a no-op build, and more for each mapping of the process. This definition, which the
//! linker takes before libc's, computes the same bounds from what the kernel handed to the process. Any other thread's
//! are asked from libc.
#![cfg(all(target_os = "linux", target_env = "gnu", target_pointer_width = "64", not(target_feature = "crt-static")))]

use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::sync::atomic::{AtomicPtr, Ordering};

/// (`pthread_attr_t`: only its address is passed on)
#[repr(C)]
struct Attr {
    _opaque: [u8; 0],
}

type GetAttr = unsafe extern "C" fn(c_ulong, *mut Attr) -> c_int;

unsafe extern "C" {
    fn pthread_self() -> c_ulong;
    fn pthread_attr_init(attr: *mut Attr) -> c_int;
    fn pthread_attr_setstack(attr: *mut Attr, low: *mut c_void, size: usize) -> c_int;
    fn getauxval(kind: c_ulong) -> c_ulong;
    fn getrlimit(resource: c_int, limit: *mut [u64; 2]) -> c_int;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const AT_PAGESZ: c_ulong = 6;
const AT_EXECFN: c_ulong = 31;
const RLIMIT_STACK: c_int = 3;
const RTLD_NEXT: *mut c_void = -1isize as *mut c_void;
const ENOSYS: c_int = 38;

/// The main thread's stack: its lowest address and the one past its end. The kernel puts the path of the executable
/// at the very end of the stack, with a null word after it.
fn main_stack() -> Option<(usize, usize)> {
    let (page, path) = unsafe { (getauxval(AT_PAGESZ) as usize, getauxval(AT_EXECFN) as *const c_char) };
    if !page.is_power_of_two() || path.is_null() {
        return None;
    }
    let end = path as usize + unsafe { CStr::from_ptr(path) }.count_bytes() + 1 + size_of::<usize>();
    let top = end.checked_next_multiple_of(page)?;
    let mut limit = [0u64; 2];
    if unsafe { getrlimit(RLIMIT_STACK, &mut limit) } != 0 {
        return None;
    }
    // (no limit: the stack ends at the next mapping below it, which only the kernel knows)
    let low = top.checked_sub(usize::try_from(limit[0]).ok()? & !(page - 1))?;
    (low > 0).then_some((low, top))
}

/// # Safety
/// As libc's: `attr` points to a `pthread_attr_t`.
#[unsafe(no_mangle)]
unsafe extern "C" fn pthread_getattr_np(thread: c_ulong, attr: *mut Attr) -> c_int {
    if thread == unsafe { pthread_self() }
        && let Some((low, top)) = main_stack()
        && (low..top).contains(&(&raw const thread as usize))
    {
        let init = unsafe { pthread_attr_init(attr) };
        return if init == 0 { unsafe { pthread_attr_setstack(attr, low as *mut c_void, top - low) } } else { init };
    }
    static LIBC: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    let mut libc = LIBC.load(Ordering::Relaxed);
    if libc.is_null() {
        libc = unsafe { dlsym(RTLD_NEXT, c"pthread_getattr_np".as_ptr()) };
        if libc.is_null() {
            return ENOSYS;
        }
        LIBC.store(libc, Ordering::Relaxed);
    }
    unsafe { std::mem::transmute::<*mut c_void, GetAttr>(libc)(thread, attr) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_main_stack_ends_where_the_kernel_says() {
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let line = maps.lines().find(|l| l.ends_with("[stack]")).unwrap();
        let end = line.split([' ', '-']).nth(1).unwrap();
        let (low, top) = super::main_stack().unwrap();
        assert_eq!(format!("{top:x}"), end.trim_start_matches('0'));
        assert!(low < top);
    }
}
