#[cfg(target_arch = "x86_64")]
use std::arch::asm;

fn main() {
    let mut a = 0x12u8;
    let mut b = 0x1234u16;
    let mut c = 0x12345678u32;
    let mut d = 0x123456789abcdef0u64;
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("lock not byte ptr [{0}]", in(reg) &mut a, options(nostack, preserves_flags));
        asm!("lock not word ptr [{ptr}]", ptr = in(reg) &mut b, options(nostack, preserves_flags));
        asm!("lock not dword ptr [{}]", in(reg) &mut c, options(nostack, preserves_flags));
        asm!("lock not qword ptr [{0}]", in(reg) &mut d, options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        a = !a;
        b = !b;
        c = !c;
        d = !d;
    }
    println!("{a:#x} {b:#x} {c:#x} {d:#x}");
    #[cfg(target_arch = "x86_64")]
    unsafe { asm!("lock not qword ptr [{0}]", in(reg) &mut d, options(nostack, preserves_flags)); }
    #[cfg(not(target_arch = "x86_64"))]
    { d = !d; }
    println!("{d:#x}");
}
