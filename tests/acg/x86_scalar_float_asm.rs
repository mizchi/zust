#[cfg(target_arch = "x86_64")]
unsafe fn square_root(mut value: f64) -> f64 {
    unsafe { core::arch::asm!("sqrtsd {x}, {x}", x = inout(xmm_reg) value, options(nostack, nomem, pure)); }
    value
}
#[cfg(target_arch = "x86_64")]
unsafe fn square_root_single(mut value: f32) -> f32 {
    unsafe { core::arch::asm!("sqrtss {0}, {0}", inout(xmm_reg) value, options(nostack, nomem, pure)); }
    value
}
#[cfg(target_arch = "x86_64")]
unsafe fn fused(mut x: f64, y: f64, z: f64) -> f64 {
    unsafe { core::arch::asm!("vfmadd213sd {x}, {y}, {z}", x = inout(xmm_reg) x, y = in(xmm_reg) y, z = in(xmm_reg) z, options(nostack, nomem, pure)); }
    x
}
#[cfg(target_arch = "x86_64")]
unsafe fn fused_single(mut x: f32, y: f32, z: f32) -> f32 {
    unsafe { core::arch::asm!("vfmadd213ss {x}, {y}, {z}", x = inout(xmm_reg) x, y = in(xmm_reg) y, z = in(xmm_reg) z, options(nostack, nomem, pure)); }
    x
}
#[cfg(target_arch = "x86_64")]
fn main() {
    let delta64 = 1.0f64 / 134_217_728.0;
    let delta32 = 1.0f32 / 8192.0;
    let a = 1.0f64 + delta64;
    let b = 1.0f64 - delta64;
    let c = 1.0f32 + delta32;
    let d = 1.0f32 - delta32;
    let (double, single) = if std::is_x86_feature_detected!("fma") {
        unsafe { (fused(a, b, -1.0), fused_single(c, d, -1.0)) }
    } else {
        (-delta64 * delta64, -delta32 * delta32)
    };
    unsafe { println!("{} {} {} {}", square_root(9.0), square_root_single(16.0), double.to_bits(), single.to_bits()); }
}
#[cfg(not(target_arch = "x86_64"))]
fn main() {}
