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
    let mut i = 0;
    while i + 32 <= b.len() {
        for (l, x) in h.iter_mut().enumerate() {
            let w = u64::from_le_bytes(b[i + 8 * l..i + 8 * l + 8].try_into().unwrap());
            *x = (*x ^ w).wrapping_mul(K).rotate_left(31);
        }
        i += 32;
    }
    let mut k = KeyHasher::new();
    k.add(&h);
    k.add(&b[i..]);
    k.add(&(b.len() as u64));
    k.finish()
}
