// Functions over a raw pointer and a length for NoCompiler's checker (formal/nocompiler/run.sh). Their contracts
// need no fields, so they are inside NoCompiler's AArch64 profile, unlike examples/slices.rs.

// checked: reads p[0..n]
#[unsafe(no_mangle)]
pub unsafe fn sum_raw(p: *const u64, n: usize) -> u64 {
    let mut s: u64 = 0;
    let mut i = 0;
    while i < n {
        s = s.wrapping_add(unsafe { *p.add(i) });
        i += 1;
    }
    s
}

// rejected: `<=` reads p[n], one past the end
#[unsafe(no_mangle)]
pub unsafe fn sum_raw_oob(p: *const u64, n: usize) -> u64 {
    let mut s: u64 = 0;
    let mut i = 0;
    while i <= n {
        s = s.wrapping_add(unsafe { *p.add(i) });
        i += 1;
    }
    s
}

fn main() {
    let v = vec![1u64, 2, 3];
    println!("{} {}", unsafe { sum_raw(v.as_ptr(), 3) }, unsafe { sum_raw_oob(v.as_ptr(), 2) });
}
