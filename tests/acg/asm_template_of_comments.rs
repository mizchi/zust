use std::arch::asm;
use std::ptr;
struct Consts {
    a: u64,
    b: u64,
}
static CONSTS: Consts = Consts { a: 100_000_000, b: 7 };
fn barrier(value: u64) -> u64 {
    let mut c = ptr::addr_of!(CONSTS);
    let c = unsafe {
        asm!("/*{0}*/", inout(reg) c);
        &*c
    };
    let mut hm = c.a;
    unsafe {
        asm!("/*{0}*/", inout(reg) hm);
    }
    value / hm + c.b
}
fn two(xs: &[u32; 4]) -> u32 {
    let mut hi = xs.as_ptr();
    let mut lo = unsafe { hi.add(2) };
    unsafe {
        asm!("/*{0}{1}*/", inout(reg) hi, inout(reg) lo, options(nostack, preserves_flags));
        *hi + *lo
    }
}
fn main() {
    println!("{}", barrier(1_234_567_890_123));
    println!("{}", two(&[1, 2, 30, 4]));
}
