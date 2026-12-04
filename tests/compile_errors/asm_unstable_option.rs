use std::arch::asm;
fn main() {
    let mut x = 1u64;
    unsafe {
        asm!("/*{0}*/", inout(reg) x, options(may_unwind));
    }
    println!("{x}");
}
