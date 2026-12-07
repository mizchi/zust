use std::arch::asm;

fn main() {
    let mut word = 0u64;
    unsafe {
        asm!("lock not qword ptr [{0}+{0}]", in(reg) &mut word);
    }
}
