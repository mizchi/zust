use std::arch::asm;
fn main() {
    let mut y = 1u64;
    unsafe {
        asm!("# {0}\ninc {0}", inout(reg) y);
    }
    println!("{y}");
}
