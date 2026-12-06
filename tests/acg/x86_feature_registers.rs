#[cfg(target_arch = "x86_64")]
fn main() {
    use core::arch::x86_64 as arch;
    use core::arch::x86_64::{__cpuid, __cpuid_count, CpuidResult};

    let basic: CpuidResult = __cpuid(0);
    let counted = __cpuid_count(0, 0);
    let direct = core::arch::x86_64::__cpuid_count(0, 0);
    let features = __cpuid(1);
    let xsave = 3u32 << 26;
    let has_x87_state = if features.ecx & xsave == xsave {
        let xcr0 = unsafe { arch::_xgetbv(arch::_XCR_XFEATURE_ENABLED_MASK) };
        xcr0 & 1 == 1
    } else {
        true
    };
    println!("{} {}", basic == counted && counted == direct && basic.eax >= 1, has_x87_state);
}

#[cfg(not(target_arch = "x86_64"))]
fn main() {
    println!("true true");
}
