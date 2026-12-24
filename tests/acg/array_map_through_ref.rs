// An array's `map` through references (`keys.map(..)` of a `keys: &[T; N]`, aes 0.9's VAES backends'
// `keys.map(|key| _mm256_broadcastsi128_si256(key))`): rustc's autoderef copies the array out, `(*keys).map(..)`
fn widen<const N: usize>(keys: &[u32; N]) -> [u64; N] {
    keys.map(|k| k as u64 + 1)
}

fn scale(keys: &&[u8; 2]) -> [u16; 2] {
    keys.map(|k| k as u16 * 300)
}

fn halves(keys: &mut [i8; 3]) -> [i16; 3] {
    keys.map(|k| k as i16 * -2)
}

fn main() {
    let mut odd = [1, -2, 3];
    println!("{:?} {:?} {:?}", widen(&[1, 2, 3]), scale(&&[4, 5]), halves(&mut odd));
}
