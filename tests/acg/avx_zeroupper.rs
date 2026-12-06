#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
unsafe fn clear_upper() {
    use core::arch::x86_64::_mm256_zeroupper;
    unsafe {
        _mm256_zeroupper();
        core::arch::x86_64::_mm256_zeroupper();
    }
}

fn main() {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx") {
        unsafe { clear_upper(); }
    }
    println!("ok");
}
