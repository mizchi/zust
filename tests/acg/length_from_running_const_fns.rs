// An array's length and a const argument whose values only running their `const fn`s gives, as p256's
// `Array<u8, { PARAMS.modulus().as_ref().bits().div_ceil(8) as usize }>`
#[derive(Clone, Copy, Debug, PartialEq)]
struct Uint<const N: usize> {
    limbs: [u64; N],
}

impl<const N: usize> Uint<N> {
    const ZERO: Self = Uint { limbs: [0; N] };

    /// The number that hexadecimal digits write, the most significant first
    const fn from_hex(text: &str) -> Self {
        let digits = text.as_bytes();
        let mut out = Self::ZERO;
        let mut k = 0;
        while k < digits.len() {
            let digit = match digits[digits.len() - 1 - k] {
                d @ b'0'..=b'9' => d - b'0',
                d @ b'a'..=b'f' => d - b'a' + 10,
                _ => panic!("not a digit"),
            };
            out.limbs[k / 16] |= (digit as u64) << (4 * (k % 16));
            k += 1;
        }
        out
    }

    const fn bits(&self) -> u32 {
        let mut k = N;
        while k > 0 {
            k -= 1;
            if self.limbs[k] != 0 {
                return 64 * k as u32 + 64 - self.limbs[k].leading_zeros();
            }
        }
        0
    }
}

#[derive(Clone, Copy)]
struct Odd<T>(T);

impl<const N: usize> Odd<Uint<N>> {
    const fn new(value: Uint<N>) -> Option<Self> {
        if value.limbs[0] & 1 == 1 {
            Some(Odd(value))
        } else {
            None
        }
    }
}

impl<T> Odd<T> {
    const fn as_ref(&self) -> &T {
        &self.0
    }
}

struct Params<const N: usize> {
    modulus: Odd<Uint<N>>,
    shift: u32,
}

impl<const N: usize> Params<N> {
    const fn new(modulus: Odd<Uint<N>>) -> Self {
        let shift = 64 * N as u32 - modulus.as_ref().bits();
        Params { modulus, shift }
    }

    const fn modulus(&self) -> &Odd<Uint<N>> {
        &self.modulus
    }
}

const PARAMS: Params<4> = match Odd::new(Uint::from_hex(
    "1ffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141",
)) {
    Some(modulus) => Params::new(modulus),
    None => panic!("an even modulus"),
};
const LENGTH: usize = PARAMS.modulus().as_ref().bits().div_ceil(8) as usize;

struct Bytes<const N: usize>([u8; N]);

impl<const N: usize> Bytes<N> {
    const SIZE: usize = N;
}

type Repr = Bytes<{ PARAMS.modulus().as_ref().bits().div_ceil(8) as usize }>;

struct Element {
    bytes: [u8; LENGTH],
    extra: [u16; (PARAMS.shift as usize) + 1],
}

fn repr(x: &Uint<4>) -> Repr {
    let mut out = Bytes([0; Repr::SIZE]);
    for (k, byte) in out.0.iter_mut().enumerate() {
        *byte = (x.limbs[k / 8] >> (8 * (k % 8))) as u8;
    }
    out
}

fn main() {
    let r = repr(PARAMS.modulus().as_ref());
    println!("{} {} {:02x?}", Repr::SIZE, std::mem::size_of::<Repr>(), r.0);
    let e = Element {
        bytes: r.0,
        extra: [7; PARAMS.shift as usize + 1],
    };
    println!("{} {:?} {}", e.bytes.len(), e.extra, std::mem::size_of::<Element>());
}
