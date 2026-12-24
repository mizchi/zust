use core::arch::x86_64::*;

fn hex(v: __m128i) -> String {
    let mut b = [0u8; 16];
    unsafe { _mm_storeu_si128(b.as_mut_ptr().cast(), v) };
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn load(b: &[u8; 16]) -> __m128i {
    unsafe { _mm_loadu_si128(b.as_ptr().cast()) }
}

// (one step of AES-128's key expansion: the key's words xored together, then with keygenassist's fourth word)
#[target_feature(enable = "aes")]
unsafe fn expand(key: __m128i, assist: __m128i) -> __m128i {
    let assist = _mm_shuffle_epi32::<0xff>(assist);
    let mut key = key;
    key = _mm_xor_si128(key, _mm_slli_si128::<4>(key));
    key = _mm_xor_si128(key, _mm_slli_si128::<4>(key));
    key = _mm_xor_si128(key, _mm_slli_si128::<4>(key));
    _mm_xor_si128(key, assist)
}

#[target_feature(enable = "aes")]
unsafe fn schedule(key: __m128i) -> [__m128i; 11] {
    let mut k = [key; 11];
    k[1] = expand(k[0], _mm_aeskeygenassist_si128::<0x01>(k[0]));
    k[2] = expand(k[1], _mm_aeskeygenassist_si128::<0x02>(k[1]));
    k[3] = expand(k[2], _mm_aeskeygenassist_si128::<0x04>(k[2]));
    k[4] = expand(k[3], _mm_aeskeygenassist_si128::<0x08>(k[3]));
    k[5] = expand(k[4], _mm_aeskeygenassist_si128::<0x10>(k[4]));
    k[6] = expand(k[5], _mm_aeskeygenassist_si128::<0x20>(k[5]));
    k[7] = expand(k[6], _mm_aeskeygenassist_si128::<0x40>(k[6]));
    k[8] = expand(k[7], _mm_aeskeygenassist_si128::<0x80>(k[7]));
    k[9] = expand(k[8], _mm_aeskeygenassist_si128::<0x1b>(k[8]));
    k[10] = expand(k[9], _mm_aeskeygenassist_si128(k[9], 0x36));
    k
}

#[target_feature(enable = "aes")]
unsafe fn aes128() {
    // (FIPS-197's appendix C.1: 00112233.. under the key 00010203..)
    let key: [u8; 16] = core::array::from_fn(|i| i as u8);
    let plain: [u8; 16] = core::array::from_fn(|i| (i as u8) * 0x11);
    let k = schedule(load(&key));
    println!("last round key {}", hex(k[10]));
    let mut s = _mm_xor_si128(load(&plain), k[0]);
    for r in 1..10 {
        s = _mm_aesenc_si128(s, k[r]);
    }
    s = _mm_aesenclast_si128(s, k[10]);
    println!("cipher {}", hex(s));
    // (the equivalent inverse cipher: the middle round keys through InvMixColumns)
    let mut d = _mm_xor_si128(s, k[10]);
    for r in (1..10).rev() {
        d = _mm_aesdec_si128(d, _mm_aesimc_si128(k[r]));
    }
    d = _mm_aesdeclast_si128(d, k[0]);
    println!("plain {}", hex(d));
}

#[target_feature(enable = "aes")]
unsafe fn each_byte() {
    // (every byte value in some lane, so each S-box entry is read)
    let key = load(&core::array::from_fn(|i| (i as u8).wrapping_mul(37) ^ 0xa5));
    for row in 0..16 {
        let a = load(&core::array::from_fn(|i| (row * 16 + i) as u8));
        println!(
            "{} {} {} {} {}",
            hex(_mm_aesenc_si128(a, key)),
            hex(_mm_aesenclast_si128(a, key)),
            hex(_mm_aesdec_si128(a, key)),
            hex(_mm_aesdeclast_si128(a, key)),
            hex(_mm_aesimc_si128(a)),
        );
        println!(
            "{} {} {}",
            hex(_mm_aeskeygenassist_si128::<0x00>(a)),
            hex(_mm_aeskeygenassist_si128::<0x8d>(a)),
            hex(_mm_aeskeygenassist_si128::<0xff>(a)),
        );
    }
}

#[target_feature(enable = "aes,vaes,avx2,avx512f")]
unsafe fn wide() {
    let a: [u8; 64] = core::array::from_fn(|i| (i as u8).wrapping_mul(29).wrapping_add(3));
    let k: [u8; 64] = core::array::from_fn(|i| (i as u8).wrapping_mul(71) ^ 0x3c);
    let (a2, k2) = (_mm256_loadu_si256(a.as_ptr().cast()), _mm256_loadu_si256(k.as_ptr().cast()));
    for r in [_mm256_aesenc_epi128(a2, k2), _mm256_aesenclast_epi128(a2, k2), _mm256_aesdec_epi128(a2, k2), _mm256_aesdeclast_epi128(a2, k2)] {
        let mut out = [0u8; 32];
        _mm256_storeu_si256(out.as_mut_ptr().cast(), r);
        println!("{:02x?}", out);
    }
    let (a4, k4) = (_mm512_loadu_si512(a.as_ptr().cast()), _mm512_loadu_si512(k.as_ptr().cast()));
    // (one round key in each part, as aes's VAES backend broadcasts its keys)
    let k1 = _mm512_broadcast_i32x4(_mm_loadu_si128(k.as_ptr().cast()));
    for r in [_mm512_aesenc_epi128(a4, k4), _mm512_aesenclast_epi128(a4, k4), _mm512_aesdec_epi128(a4, k4), _mm512_aesdeclast_epi128(a4, k4), _mm512_aesenc_epi128(a4, k1)] {
        let mut out = [0u8; 64];
        _mm512_storeu_si512(out.as_mut_ptr().cast(), r);
        println!("{:02x?}", out);
    }
}

fn main() {
    unsafe {
        aes128();
        each_byte();
        wide();
    }
}
