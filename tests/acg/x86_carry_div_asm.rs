// core::arch::x86_64's add with carry / subtract with borrow, and x86's `div` by inline assembly with the dividend in
// rdx:rax (num-bigint's adc, sbb and div_wide). Elsewhere the portable forms, which print the same.
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64 as arch;

#[cfg(target_arch = "x86_64")]
fn adc(carry: u8, a: u64, b: u64, out: &mut u64) -> u8 {
    unsafe { arch::_addcarry_u64(carry, a, b, out) }
}
#[cfg(target_arch = "x86_64")]
fn sbb(borrow: u8, a: u64, b: u64, out: &mut u64) -> u8 {
    unsafe { core::arch::x86_64::_subborrow_u64(borrow, a, b, out) }
}
#[cfg(target_arch = "x86_64")]
fn adc32(carry: u8, a: u32, b: u32, out: &mut u32) -> u8 {
    unsafe { std::arch::x86_64::_addcarry_u32(carry, a, b, out) }
}
#[cfg(target_arch = "x86_64")]
fn sbb32(borrow: u8, a: u32, b: u32, out: &mut u32) -> u8 {
    use std::arch::x86_64::_subborrow_u32;
    unsafe { _subborrow_u32(borrow, a, b, out) }
}

#[cfg(target_arch = "x86_64")]
fn div_wide(hi: u64, lo: u64, divisor: u64) -> (u64, u64) {
    let div: u64;
    let rem: u64;
    unsafe {
        // (the template from a macro, as num-bigint's cfg_digit! gives it)
        macro_rules! div {
            () => {
                "div {0:r}"
            };
        }
        core::arch::asm!(
            div!(),
            in(reg) divisor,
            inout("dx") hi => rem,
            inout("ax") lo => div,
            options(pure, nomem, nostack),
        );
    }
    (div, rem)
}
#[cfg(target_arch = "x86_64")]
fn div_wide32(hi: u32, lo: u32, divisor: u32) -> (u32, u32) {
    let div: u32;
    let rem: u32;
    unsafe {
        std::arch::asm!("div {0:e}", in(reg) divisor, inout("ax") lo => div, inout("dx") hi => rem);
    }
    (div, rem)
}

#[cfg(not(target_arch = "x86_64"))]
fn adc(carry: u8, a: u64, b: u64, out: &mut u64) -> u8 {
    let s = a as u128 + b as u128 + (carry != 0) as u128;
    *out = s as u64;
    (s >> 64) as u8
}
#[cfg(not(target_arch = "x86_64"))]
fn sbb(borrow: u8, a: u64, b: u64, out: &mut u64) -> u8 {
    let (d, b1) = a.overflowing_sub(b);
    let (d, b2) = d.overflowing_sub((borrow != 0) as u64);
    *out = d;
    (b1 | b2) as u8
}
#[cfg(not(target_arch = "x86_64"))]
fn adc32(carry: u8, a: u32, b: u32, out: &mut u32) -> u8 {
    let s = a as u64 + b as u64 + (carry != 0) as u64;
    *out = s as u32;
    (s >> 32) as u8
}
#[cfg(not(target_arch = "x86_64"))]
fn sbb32(borrow: u8, a: u32, b: u32, out: &mut u32) -> u8 {
    let (d, b1) = a.overflowing_sub(b);
    let (d, b2) = d.overflowing_sub((borrow != 0) as u32);
    *out = d;
    (b1 | b2) as u8
}
#[cfg(not(target_arch = "x86_64"))]
fn div_wide(hi: u64, lo: u64, divisor: u64) -> (u64, u64) {
    let n = ((hi as u128) << 64) | lo as u128;
    ((n / divisor as u128) as u64, (n % divisor as u128) as u64)
}
#[cfg(not(target_arch = "x86_64"))]
fn div_wide32(hi: u32, lo: u32, divisor: u32) -> (u32, u32) {
    let n = ((hi as u64) << 32) | lo as u64;
    ((n / divisor as u64) as u32, (n % divisor as u64) as u32)
}

fn main() {
    let mut o = 0u64;
    let c = adc(0, u64::MAX, 2, &mut o);
    println!("{} {}", c, o);
    let c = adc(1, 5, 6, &mut o);
    println!("{} {}", c, o);
    let c = adc(7, u64::MAX, 0, &mut o);
    println!("{} {}", c, o);
    let c = sbb(0, 1, 2, &mut o);
    println!("{} {}", c, o);
    let c = sbb(1, 5, 5, &mut o);
    println!("{} {}", c, o);
    let c = sbb(1, 7, 3, &mut o);
    println!("{} {}", c, o);
    let mut p = 0u32;
    let c = adc32(1, u32::MAX, u32::MAX, &mut p);
    println!("{} {}", c, p);
    let c = sbb32(1, 0, u32::MAX, &mut p);
    println!("{} {}", c, p);

    // (a two-digit sum and difference, carried and borrowed through)
    let (a, b) = ([u64::MAX, 1], [1u64, 2]);
    let (mut s, mut d) = ([0u64; 2], [0u64; 2]);
    let mut carry = 0;
    let mut borrow = 0;
    for i in 0..2 {
        carry = adc(carry, a[i], b[i], &mut s[i]);
        borrow = sbb(borrow, b[i], a[i], &mut d[i]);
    }
    println!("{:?} {} {:?} {}", s, carry, d, borrow);

    println!("{:?}", div_wide(0, 100, 7));
    println!("{:?}", div_wide(3, 12345, 10));
    println!("{:?}", div_wide(u64::MAX - 1, u64::MAX, u64::MAX));
    println!("{:?}", div_wide32(5, 7, 9));
    let mut acc = 0u64;
    for i in 1..20u64 {
        let (q, r) = div_wide(i, i * 31, i * 1000 + 7);
        acc = acc.wrapping_mul(31).wrapping_add(q ^ r);
    }
    println!("{acc}");
}
