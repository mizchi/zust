// constant_time_eq 0.6's sse2 module: the SSE2 instructions it hides from the optimizer by inline assembly on xmm
// registers, in their SSE2 and AVX forms (`pcmpeqb {a}, {b}` with `a = inlateout(xmm_reg) a => c`, `vpcmpeqb {c}, {a},
// {b}`, `pand`, `pmovmskb {mask:e}, {a}`): what the intrinsic of the same instruction gives
use core::arch::asm;
use core::arch::x86_64::*;

fn optimizer_hide(mut value: usize) -> usize {
    unsafe {
        asm!("/* {0} */", inlateout(reg) value, options(pure, nomem, preserves_flags, nostack));
    }
    value
}

fn cmpeq_epi8(a: __m128i, b: __m128i, avx: bool) -> __m128i {
    let mut c;
    if avx {
        unsafe {
            asm!("vpcmpeqb {c}, {a}, {b}",
                c = lateout(xmm_reg) c,
                a = in(xmm_reg) a,
                b = in(xmm_reg) b,
                options(pure, nomem, preserves_flags, nostack));
        }
    } else {
        unsafe {
            asm!("pcmpeqb {a}, {b}",
                a = inlateout(xmm_reg) a => c,
                b = in(xmm_reg) b,
                options(pure, nomem, preserves_flags, nostack));
        }
    }
    c
}

fn and_si128(a: __m128i, b: __m128i) -> __m128i {
    let mut c;
    unsafe {
        asm!("pand {a}, {b}",
            a = inlateout(xmm_reg) a => c,
            b = in(xmm_reg) b,
            options(pure, nomem, preserves_flags, nostack));
    }
    c
}

fn movemask_epi8(a: __m128i, avx: bool) -> u32 {
    let mut mask;
    if avx {
        unsafe {
            asm!("vpmovmskb {mask:e}, {a}",
                mask = lateout(reg) mask,
                a = in(xmm_reg) a,
                options(pure, nomem, preserves_flags, nostack));
        }
    } else {
        unsafe {
            asm!("pmovmskb {mask:e}, {a}",
                mask = lateout(reg) mask,
                a = in(xmm_reg) a,
                options(pure, nomem, preserves_flags, nostack));
        }
    }
    mask
}

fn main() {
    println!("{}", optimizer_hide(42));
    let x: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let y: [u8; 16] = [1, 0, 3, 0, 5, 0, 7, 0, 9, 0, 11, 0, 200, 0, 15, 0];
    for avx in [false, true] {
        unsafe {
            let a = _mm_loadu_si128(x.as_ptr() as *const __m128i);
            let b = _mm_loadu_si128(y.as_ptr() as *const __m128i);
            let c = cmpeq_epi8(a, b, avx);
            println!("{:04x}", movemask_epi8(c, avx));
            let d = and_si128(c, _mm_set1_epi8(-128));
            println!("{:04x}", movemask_epi8(d, avx));
            println!("{:04x}", movemask_epi8(b, avx));
            let e = and_si128(a, b);
            println!("{:04x}", movemask_epi8(e, false));
        }
    }
}
