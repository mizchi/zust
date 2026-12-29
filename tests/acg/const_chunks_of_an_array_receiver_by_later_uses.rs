// A const length of a slice trait method's result, called on an array or on an unsized field, which only a later
// use of the result gives (twox-hash's `bytes.bp_as_chunks()` and `self.0.first_chunk().unwrap()`)
use core::slice;

pub trait SliceBackport<T> {
    fn bp_as_chunks<const N: usize>(&self) -> (&[[T; N]], &[T]);
    fn bp_as_chunks_mut<const N: usize>(&mut self) -> (&mut [[T; N]], &mut [T]);
}

impl<T> SliceBackport<T> for [T] {
    fn bp_as_chunks<const N: usize>(&self) -> (&[[T; N]], &[T]) {
        assert_ne!(N, 0);
        let len = self.len() / N;
        let (head, tail) = self.split_at(len * N);
        let head = unsafe { slice::from_raw_parts(head.as_ptr().cast(), len) };
        (head, tail)
    }

    fn bp_as_chunks_mut<const N: usize>(&mut self) -> (&mut [[T; N]], &mut [T]) {
        assert_ne!(N, 0);
        let len = self.len() / N;
        let (head, tail) = self.split_at_mut(len * N);
        let head = unsafe { slice::from_raw_parts_mut(head.as_mut_ptr().cast(), len) };
        (head, tail)
    }
}

#[repr(transparent)]
pub struct Secret([u8]);

impl Secret {
    pub fn new(bytes: &[u8]) -> &Self {
        unsafe { &*(bytes as *const [u8] as *const Secret) }
    }

    pub fn minimum(&self) -> &[u8; 8] {
        self.0.first_chunk().unwrap()
    }

    pub fn tail(&self) -> &[u8; 4] {
        self.0.last_chunk().unwrap()
    }

    pub fn words(&self) -> &[[u8; 4]] {
        let (words, _) = self.minimum().bp_as_chunks();
        words
    }
}

fn to_u64s(bytes: &[u8; 16]) -> [u64; 2] {
    let (pair, _) = bytes.bp_as_chunks();
    [pair[0], pair[1]].map(u64::from_le_bytes)
}

fn derive(seed: u64, secret: &mut [u8; 32]) {
    let (words, _) = secret.bp_as_chunks_mut();
    let (pairs, _) = words.bp_as_chunks_mut();
    for [a_p, b_p] in pairs {
        let a = u64::from_le_bytes(*a_p);
        let b = u64::from_le_bytes(*b_p);
        *a_p = a.wrapping_add(seed).to_le_bytes();
        *b_p = b.wrapping_sub(seed).to_le_bytes();
    }
}

fn main() {
    let bytes: [u8; 16] = core::array::from_fn(|i| i as u8);
    println!("{:?}", to_u64s(&bytes));
    let mut secret = [7u8; 32];
    derive(3, &mut secret);
    println!("{:?}", &secret[..10]);
    let a = [9u8; 12];
    let (rows, rest) = a.bp_as_chunks();
    let row: [u8; 5] = rows[0];
    println!("{} {:?} {}", rows.len(), row, rest.len());
    let s = Secret::new(&bytes);
    println!("{:?} {:?} {:?}", s.minimum(), s.tail(), s.words());
}
