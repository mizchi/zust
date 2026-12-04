use std::arch::asm;
fn main() {
    let mut x = 1u64;
    unsafe {
        asm!("nop", inout(reg) x);
    }
    println!("{x}");
}
