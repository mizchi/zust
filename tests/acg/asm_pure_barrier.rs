// constant_time_eq 0.6's optimizer_hide: an inline assembly that is only a comment and writes back the register it
// reads, under `options(pure, nomem, ..)`, leaves the value as it was
use core::arch::asm;

fn optimizer_hide(mut value: usize) -> usize {
    unsafe {
        asm!("/* {0} */", inlateout(reg) value, options(pure, nomem, preserves_flags, nostack));
    }
    value
}

fn hide_u32(mut value: u32) -> u32 {
    unsafe {
        asm!("/* {v} */", v = inout(reg) value, options(pure, nomem, nostack));
    }
    value
}

fn main() {
    let mut acc = 0usize;
    for i in 0..10 {
        acc = acc.wrapping_add(optimizer_hide(i * 3));
    }
    println!("{} {}", acc, hide_u32(0xdead_beef));
}
