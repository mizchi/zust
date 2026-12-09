// A number's `from` where the program names NonZero: every `from` of the number is then one of the prelude's From
// impls, and the one indexed first is `impl From<NonZero<usize>> for usize`. Each of these is std's widening
// conversion of a number, as rustc takes it; before, each failed with "expected `NonZero<..>`, found `u8`":
// - an argument whose type the inference does not know yet: the output of a program's Index, a Vec's, and of a
//   generic Index whose Output is `<[T] as Index<I>>::Output` (block-buffer's `usize::from(buffer[0])` with
//   hybrid-array's Array)
// - `Self::from(block_size)` in an impl for a number (cipher's `impl SeekNum for i32`)
// - `T::from(byte)` in a generic fn with `T: From<u8>`, T a number (cmov's word_to_slice)
use std::num::NonZero;
use std::ops::{BitOrAssign, Index, Shl};
struct Arr<T>([T; 4]);
impl<T> Index<usize> for Arr<T> {
    type Output = T;
    fn index(&self, i: usize) -> &T { &self.0[i] }
}
fn get(a: &Arr<u8>) -> usize { usize::from(a[0]) }
fn get16(a: &Arr<u16>) -> u32 { u32::from(a[1]) }
pub struct Gen<T, const N: usize>([T; N]);
impl<T, I, const N: usize> Index<I> for Gen<T, N>
where
    [T]: Index<I>,
{
    type Output = <[T] as Index<I>>::Output;
    fn index(&self, i: I) -> &Self::Output { Index::index(self.as_slice(), i) }
}
impl<T, const N: usize> Gen<T, N> {
    fn as_slice(&self) -> &[T] { &self.0 }
}
struct Reader<const N: usize>;
impl<const N: usize> Reader<N> {
    fn pos(buffer: &Gen<u8, N>) -> usize {
        let pos = usize::from(buffer[0]);
        if pos == 0 || pos > N { 0 } else { pos }
    }
}
pub trait SeekNum: Sized {
    fn split(self, bs: u8) -> (Self, u8);
}
macro_rules! seek_num {
    ($($t:ty)*) => { $(
        impl SeekNum for $t {
            fn split(self, block_size: u8) -> (Self, u8) {
                let bs = Self::from(block_size);
                let byte = u8::try_from(self % bs).expect("fits");
                (self / bs, byte)
            }
        }
    )* };
}
seek_num! { i32 u32 u64 usize }
fn word_to_slice<T>(word: u64, out: &mut [T])
where
    T: BitOrAssign + Copy + From<u8> + Shl<usize, Output = T>,
{
    let bytes = word.to_le_bytes();
    for (o, chunk) in out.iter_mut().zip(bytes.chunks(size_of::<T>())) {
        *o = T::from(0u8);
        for (i, &byte) in chunk.iter().enumerate() {
            *o |= T::from(byte) << (i * 8);
        }
    }
}
fn main() {
    let n = NonZero::new(3usize).unwrap();
    let a = Arr([5u8, 0, 0, 0]);
    let b = Arr([1u16, 9, 0, 0]);
    println!("{} {} {}", get(&a), get16(&b), usize::from(n));
    let v = vec![7u8];
    println!("{}", usize::from(v[0]));
    let w: Vec<u16> = vec![40, 2];
    println!("{}", u64::from(w[0]) + u64::from(w[1]));
    let g = Gen([3u8, 0, 0, 0]);
    let h = Gen([9u8, 0, 0, 0]);
    println!("{} {}", Reader::<4>::pos(&g), Reader::<4>::pos(&h));
    println!("{:?} {:?} {:?} {:?}", 100i32.split(7), 100u32.split(8), 100u64.split(9), 10usize.split(3));
    let mut x = [0u16; 4];
    word_to_slice(0x0102_0304_0506_0708, &mut x);
    let mut y = [0u8; 8];
    word_to_slice(0x0102_0304_0506_0708, &mut y);
    println!("{:?} {:?}", x, y);
}
