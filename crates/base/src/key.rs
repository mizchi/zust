//! Cache keys (128-bit hashes). Used by cache.rs and program.rs.
//!
//! It used to use two SipHashes (std's DefaultHasher), but since every token of every item is hashed on every build,
//! this was visibly slow in a compiler compiled with zustc (which has no inline expansion).
//! It uses two 64-bit multiply-rotate mixes (with constants different from each other) and mixes at the end with murmur3's fmix64.
//! No cryptographic strength is needed (the input is our own source), but with 128 bits accidental collisions do not happen.

use std::hash::{Hash, Hasher};

pub type Key = u128;

/// Mixes bytes 8 at a time. Independent of how the calls are split (write("ab") and write("a"); write("b") are the same):
/// so that the value is the same even if the Hash impls of std and of zustc's prelude split their write calls differently
#[derive(Clone, Copy)]
pub struct KeyState {
    a: u64,
    b: u64,
    /// The bytes not yet mixed (from the low end) and their count, and the total length
    buf: u64,
    nb: u32,
    len: u64,
}

const K1: u64 = 0x9E37_79B9_7F4A_7C15;
const K2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const K3: u64 = 0x1656_67B1_9E37_79F9;

impl KeyState {
    #[inline]
    fn word(&mut self, w: u64) {
        self.a = (self.a ^ w).wrapping_mul(K1).rotate_left(29);
        self.b = (self.b.rotate_left(23) ^ w.wrapping_mul(K3)).wrapping_mul(K2);
    }
    /// The `n` (1..=8) low bytes of x, little-endian, as `write` of them adds them: in a word or two, not a byte at a
    /// time (the integers a key adds are most of its writes, and after a string's odd length every one of them fell
    /// to the byte loop: a key's hashing was most of a check's that reused its bodies' results)
    #[inline]
    fn put(&mut self, x: u64, n: u32) {
        self.len = self.len.wrapping_add(n as u64);
        let x = if n == 8 { x } else { x & ((1u64 << (8 * n)) - 1) };
        let nb = self.nb;
        self.buf |= x << (8 * nb);
        if nb + n >= 8 {
            let w = self.buf;
            self.word(w);
            // (the bytes of x past the word: none when it took all of them)
            let used = 8 - nb;
            self.buf = if used >= n { 0 } else { x >> (8 * used) };
            self.nb = nb + n - 8;
        } else {
            self.nb = nb + n;
        }
    }
    /// The state with the remaining bytes and the length mixed in
    fn done(&self) -> (u64, u64) {
        let mut s = *self;
        s.word(s.buf ^ (s.nb as u64) << 59);
        s.word(s.len);
        (s.a, s.b)
    }
}

fn fmix(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    k ^= k >> 33;
    k
}

impl Hasher for KeyState {
    fn write(&mut self, bytes: &[u8]) {
        self.len = self.len.wrapping_add(bytes.len() as u64);
        let mut i = 0;
        // (if there are leftover bytes, add 1 byte at a time to make 8 bytes)
        while self.nb != 0 && i < bytes.len() {
            self.buf |= (bytes[i] as u64) << (8 * self.nb);
            self.nb += 1;
            i += 1;
            if self.nb == 8 {
                let w = self.buf;
                self.word(w);
                self.buf = 0;
                self.nb = 0;
            }
        }
        while i + 8 <= bytes.len() {
            self.word(u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap()));
            i += 8;
        }
        while i < bytes.len() {
            self.buf |= (bytes[i] as u64) << (8 * self.nb);
            self.nb += 1;
            i += 1;
        }
    }
    fn finish(&self) -> u64 {
        let (a, b) = self.done();
        fmix(a ^ fmix(b))
    }
    // (the integers as `write` of their bytes (to_ne_bytes), by `put`: the same on a little-endian target, where the
    // bytes are little-endian. Elsewhere the defaults, which write the bytes)
    #[cfg(target_endian = "little")]
    #[inline]
    fn write_u8(&mut self, x: u8) {
        self.put(x as u64, 1);
    }
    #[cfg(target_endian = "little")]
    #[inline]
    fn write_u16(&mut self, x: u16) {
        self.put(x as u64, 2);
    }
    #[cfg(target_endian = "little")]
    #[inline]
    fn write_u32(&mut self, x: u32) {
        self.put(x as u64, 4);
    }
    #[cfg(target_endian = "little")]
    #[inline]
    fn write_u64(&mut self, x: u64) {
        self.put(x, 8);
    }
    #[cfg(target_endian = "little")]
    #[inline]
    fn write_u128(&mut self, x: u128) {
        self.put(x as u64, 8);
        self.put((x >> 64) as u64, 8);
    }
    #[cfg(target_endian = "little")]
    #[inline]
    fn write_usize(&mut self, x: usize) {
        self.put(x as u64, std::mem::size_of::<usize>() as u32);
    }
}

#[derive(Clone)]
pub struct KeyHasher(KeyState);

impl KeyHasher {
    pub fn new() -> Self {
        KeyHasher(KeyState { a: 0x243F_6A88_85A3_08D3, b: 0x1319_8A2E_0370_7344, buf: 0, nb: 0, len: 0 })
    }
    pub fn add<T: Hash + ?Sized>(&mut self, v: &T) {
        v.hash(&mut self.0);
    }
    pub fn finish(&self) -> Key {
        let (a, b) = self.0.done();
        let hi = fmix(a ^ fmix(b));
        let lo = fmix(b.wrapping_add(K1) ^ fmix(a.rotate_left(17)));
        ((hi as u128) << 64) | lo as u128
    }
}

/// The key of a large text or byte string: four independent multiply-rotate lanes of 8 bytes each (about half the
/// instructions of KeyHasher's two mixes per word), then the lanes, the tail and the length through KeyHasher. For
/// what is hashed whole and often (an object, a crate's source): not to be mixed with KeyHasher's of the same bytes
pub fn text_key(b: &[u8]) -> Key {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut h: [u64; 4] = [0x243F_6A88_85A3_08D3, 0x1319_8A2E_0370_7344, 0xA409_3822_299F_31D0, 0x082E_FA98_EC4E_6C89];
    // The block size proves that all four loads are in bounds. Keep
    // the original lane order and hash the partial block only once.
    let (blocks, tail) = b.as_chunks::<32>();
    for block in blocks {
        for (x, word) in h.iter_mut().zip(block.as_chunks::<8>().0) {
            *x = (*x ^ u64::from_le_bytes(*word)).wrapping_mul(K).rotate_left(31);
        }
    }
    let mut k = KeyHasher::new();
    k.add(&h);
    k.add(tail);
    k.add(&(b.len() as u64));
    k.finish()
}

/// Exact source comparison for cache validation. musl's scalar memcmp
/// otherwise visits every byte of an unchanged input at each stage.
#[inline]
pub fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    if !cfg!(target_env = "musl") {
        return a == b;
    }
    if a.len() != b.len() {
        return false;
    }
    let (left, tail_a) = a.as_chunks::<16>();
    let (right, tail_b) = b.as_chunks::<16>();
    for (x, y) in left.iter().zip(right) {
        if u128::from_ne_bytes(*x) != u128::from_ne_bytes(*y) {
            return false;
        }
    }
    tail_a == tail_b
}

/// The rest of a prepared source when the original text is still a prefix.
#[inline]
pub fn after_source<'a>(prepared: &'a str, source: &str) -> Option<&'a str> {
    if !cfg!(target_env = "musl") {
        return prepared.strip_prefix(source);
    }
    let (prefix, rest) = prepared.split_at_checked(source.len())?;
    same_bytes(prefix.as_bytes(), source.as_bytes()).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_comparisons_cover_blocks_tails_and_char_boundaries() {
        let left = [0x7c; 98];
        for len in 0..=96 {
            let a = &left[1..1 + len];
            let mut b = vec![0x7c; len];
            assert!(super::same_bytes(a, &b));
            assert!(!super::same_bytes(a, &left[..len + 1]));
            for i in 0..len {
                b[i] ^= 1;
                assert!(!super::same_bytes(a, &b));
                b[i] ^= 1;
            }
        }
        let text = "abcあいう";
        for prefix in ["", "abc", "abcd", "abcい", "abcあい", text, "abcあいうえ"] {
            assert_eq!(super::after_source(text, prefix), text.strip_prefix(prefix));
        }
    }

    #[test]
    fn text_keys_keep_the_same_lanes_and_tail() {
        const K: u64 = 0x9E37_79B9_7F4A_7C15;
        let input: Vec<u8> = (0..=1024).map(|i| (i * 73 + i / 2) as u8).collect();
        for offset in 0..8 {
            for len in (0..=129).chain([255, 256, 511, 512, 993]) {
                let b = &input[offset..offset + len];
                let mut h: [u64; 4] = [0x243F_6A88_85A3_08D3, 0x1319_8A2E_0370_7344, 0xA409_3822_299F_31D0, 0x082E_FA98_EC4E_6C89];
                for i in 0..len / 32 * 4 {
                    let w = u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
                    h[i % 4] = (h[i % 4] ^ w).wrapping_mul(K).rotate_left(31);
                }
                let mut k = KeyHasher::new();
                k.add(&h);
                k.add(&b[len / 32 * 32..]);
                k.add(&(len as u64));
                assert_eq!(text_key(b), k.finish(), "offset {offset}, len {len}");
            }
        }
    }

    /// The integers' writes give the state their bytes' write gives, at every offset into a word
    #[test]
    fn integer_writes_match_their_bytes() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for lead in 0..17usize {
            let pre: Vec<u8> = (0..lead).map(|i| i as u8 * 37 + 1).collect();
            for _ in 0..50 {
                let (x, kind) = (next(), next() % 6);
                let (mut a, mut b) = (KeyState { a: 1, b: 2, buf: 0, nb: 0, len: 0 }, KeyState { a: 1, b: 2, buf: 0, nb: 0, len: 0 });
                a.write(&pre);
                b.write(&pre);
                let bytes: Vec<u8> = match kind {
                    0 => { a.write_u8(x as u8); (x as u8).to_ne_bytes().to_vec() }
                    1 => { a.write_u16(x as u16); (x as u16).to_ne_bytes().to_vec() }
                    2 => { a.write_u32(x as u32); (x as u32).to_ne_bytes().to_vec() }
                    3 => { a.write_u64(x); x.to_ne_bytes().to_vec() }
                    4 => { let y = (x as u128) << 64 | next() as u128; a.write_u128(y); y.to_ne_bytes().to_vec() }
                    _ => { a.write_usize(x as usize); (x as usize).to_ne_bytes().to_vec() }
                };
                b.write(&bytes);
                // (and a write after it, of an odd length: the leftover bytes are the same)
                a.write(b"xyz");
                b.write(b"xyz");
                assert_eq!((a.a, a.b, a.buf, a.nb, a.len), (b.a, b.b, b.buf, b.nb, b.len), "lead {lead} kind {kind}");
                assert_eq!(a.finish(), b.finish());
            }
        }
    }
}
