use std::arch::asm;
fn main() {
    let mut s = String::new();
    unsafe {
        asm!("/*{0}*/", inout(reg) s);
    }
}
