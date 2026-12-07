#![no_std]
#![no_main]

use core::panic::PanicInfo;

mod custom_site;

unsafe extern "C" {
    fn putchar(value: i32) -> i32;
    fn printf(format: *const u8, ...) -> i32;
    fn exit(code: i32) -> !;
}

#[panic_handler]
fn handle(info: &PanicInfo<'_>) -> ! {
    if let Some(location) = info.location() {
        for &byte in location.file().as_bytes() {
            unsafe { putchar(byte as i32); }
        }
        unsafe { printf(b":%u:%u\n\0".as_ptr(), location.line(), location.column()); }
    }
    unsafe { exit(42) }
}

#[unsafe(no_mangle)]
pub extern "C" fn main(argc: i32) -> i32 {
    if argc > 2 {
        let erased: fn() -> ! = custom_site::forward;
        erased()
    }
    if argc > 1 {
        custom_site::forward()
    }
    custom_site::fail()
}
