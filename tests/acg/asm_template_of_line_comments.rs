// an `asm!` whose template is line comments (`#` or `//` to the end of the line): zeroize's barrier
use std::arch::asm;
fn barrier<T>(val: &T) {
    unsafe {
        asm!(
            "# {}",
            in(reg) core::ptr::from_ref::<T>(val).cast::<()>(),
            options(readonly, preserves_flags, nostack),
        );
    }
}
fn main() {
    let x = 5u32;
    barrier(&x);
    let mut y = 1u64;
    unsafe {
        asm!("// {0}", "# also", inout(reg) y);
    }
    println!("{x} {y}");
}
