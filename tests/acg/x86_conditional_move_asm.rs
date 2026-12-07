#[cfg(target_arch = "x86_64")]
#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn choose32(mut previous: u32, next: u32, condition: u8) -> u32 {
    unsafe {
        std::arch::asm!(
            "test {0}, {0}",
            "cmovnz {1:e}, {2:e}",
            in(reg_byte) condition,
            inlateout(reg) previous,
            in(reg) next,
            options(pure, nomem, nostack),
        );
    }
    previous
}

#[cfg(target_arch = "x86_64")]
#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn if_equal64(left: u64, right: u64, mut previous: u16, next: u16) -> u16 {
    unsafe {
        std::arch::asm!(
            "xor {0:r}, {1:r}",
            "cmovz {2:r}, {3:r}",
            inout(reg) left => _,
            in(reg) right,
            inlateout(reg) previous,
            in(reg) next,
            options(pure, nomem, nostack),
        );
    }
    previous
}

#[cfg(target_arch = "x86_64")]
fn main() {
    println!("{} {}", choose32(7, 19, 0), choose32(7, 19, 128));
    println!("{} {}", if_equal64(1u64 << 55, 0, 373, 281), if_equal64(47, 47, 373, 281));
}

#[cfg(not(target_arch = "x86_64"))]
fn main() {}
