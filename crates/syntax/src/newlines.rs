//! Newlines of a large text (a workspace crate's joined source is megabytes, of short lines): where the n-th one is,
//! and each one's offset, read 32 bytes at a time where the CPU has AVX2. memchr's iterator stops at each newline,
//! which costs as much as a search for each line

/// The offset just past b's n-th newline (n from 1): None when b has fewer than n, or n is 0
pub fn after_nth(b: &[u8], n: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2
        return unsafe { after_nth_avx2(b, n) };
    }
    memchr::memchr_iter(b'\n', b).nth(n - 1).map(|at| at + 1)
}

/// f of each newline's offset in b, in order
pub fn each(b: &[u8], mut f: impl FnMut(usize)) {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2
        unsafe { each_avx2(b, &mut f) };
        return;
    }
    for at in memchr::memchr_iter(b'\n', b) {
        f(at);
    }
}

/// Whether the editor needs to handle CRLF and standalone CR line breaks.
pub fn has_cr(b: &[u8]) -> bool {
    memchr::memchr(b'\r', b).is_some()
}

/// How many newlines b has
pub fn count(b: &[u8]) -> usize {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2
        return unsafe { count_avx2(b) };
    }
    memchr::memchr_iter(b'\n', b).count()
}

/// The bit of each newline among the 32 bytes of b at i
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn mask_at(b: &[u8], i: usize) -> u32 {
    use std::arch::x86_64::*;
    debug_assert!(i + 32 <= b.len());
    // SAFETY: i + 32 <= b.len(), and the load is unaligned
    let v = unsafe { _mm256_loadu_si256(b.as_ptr().add(i) as *const __m256i) };
    _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, _mm256_set1_epi8(b'\n' as i8))) as u32
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn after_nth_avx2(b: &[u8], mut n: usize) -> Option<usize> {
    let mut i = 0;
    while i + 32 <= b.len() {
        // SAFETY: i + 32 <= b.len()
        let mut m = unsafe { mask_at(b, i) };
        let c = m.count_ones() as usize;
        if c >= n {
            for _ in 1..n {
                m &= m - 1;
            }
            return Some(i + m.trailing_zeros() as usize + 1);
        }
        n -= c;
        i += 32;
    }
    memchr::memchr_iter(b'\n', &b[i..]).nth(n - 1).map(|at| i + at + 1)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn each_avx2(b: &[u8], f: &mut impl FnMut(usize)) {
    let mut i = 0;
    while i + 32 <= b.len() {
        // SAFETY: i + 32 <= b.len()
        let mut m = unsafe { mask_at(b, i) };
        while m != 0 {
            f(i + m.trailing_zeros() as usize);
            m &= m - 1;
        }
        i += 32;
    }
    for at in memchr::memchr_iter(b'\n', &b[i..]) {
        f(i + at);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn count_avx2(b: &[u8]) -> usize {
    let mut i = 0;
    let mut n = 0;
    while i + 32 <= b.len() {
        // SAFETY: i + 32 <= b.len()
        n += unsafe { mask_at(b, i) }.count_ones() as usize;
        i += 32;
    }
    n + memchr::memchr_iter(b'\n', &b[i..]).count()
}

#[cfg(test)]
mod tests {
    /// Each answer is memchr's, for texts of every length around the 32-byte blocks and newlines anywhere in them
    #[test]
    fn newlines_as_memchr_finds_them() {
        let mut seed = 7u32;
        for len in (0..200).chain([1000, 4097]) {
            for density in [1u32, 3, 9, 40] {
                let b: Vec<u8> = (0..len).map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    if (seed >> 16) % density == 0 { b'\n' } else { b'a' }
                }).collect();
                let want: Vec<usize> = memchr::memchr_iter(b'\n', &b).collect();
                let mut got = vec![];
                super::each(&b, |at| got.push(at));
                assert_eq!(got, want);
                assert_eq!(super::count(&b), want.len());
                assert_eq!(super::after_nth(&b, 0), None);
                for n in 1..=want.len() + 1 {
                    assert_eq!(super::after_nth(&b, n), want.get(n - 1).map(|at| at + 1), "len {len}, n {n}");
                }
            }
        }
    }
}
