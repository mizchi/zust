// Functions over `&[T]` for NoCompiler's RV64 checker (formal/nocompiler/run.sh). zustc passes a slice as the
// address of its (pointer, length) pair, so each contract borrows that pair with its two words as fields.

// checked: the loop reads xs[i] only after `i < xs.len()`
#[unsafe(no_mangle)]
pub fn sum(xs: &[u64]) -> u64 {
    let mut s: u64 = 0;
    let mut i = 0;
    while i < xs.len() {
        s = s.wrapping_add(xs[i]);
        i += 1;
    }
    s
}

// checked: a bounds-checked read
#[unsafe(no_mangle)]
pub fn read_at(xs: &[u8], i: usize) -> u8 {
    if i < xs.len() { xs[i] } else { 0 }
}

// rejected: no check before the read
#[unsafe(no_mangle)]
pub fn get_nocheck(xs: &[u8], i: usize) -> u8 {
    unsafe { *xs.as_ptr().add(i) }
}

// rejected: `<=` lets i be the length, one past the end
#[unsafe(no_mangle)]
pub fn get_off_by_one(xs: &[u8], i: usize) -> u8 {
    if i <= xs.len() { unsafe { *xs.as_ptr().add(i) } } else { 0 }
}

fn main() {
    let v = vec![1u64, 2, 3];
    let b = vec![1u8, 2];
    println!("{} {} {} {}", sum(&v), read_at(&b, 1), get_nocheck(&b, 1), get_off_by_one(&b, 1));
}
