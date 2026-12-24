// An inline assembly's const operand naming a const of another module through a `use` (lzma-rust2's
// `shift_bits = const SHIFT_BITS`): the module's const, beside a block's own const item of another name
mod consts {
    pub const SHIFT: u32 = 3;
}
mod bits {
    use crate::consts::SHIFT;
    pub fn shifted(x: u32) -> u32 {
        const LOCAL: u32 = 1;
        let mut y = x;
        unsafe {
            core::arch::asm!("shl {y:e}, {k}", "add {y:e}, {one}", y = inout(reg) y, k = const SHIFT, one = const LOCAL,
                options(pure, nomem, nostack));
        }
        y + SHIFT
    }
}
fn main() {
    println!("{} {}", bits::shifted(5), bits::shifted(1));
}
