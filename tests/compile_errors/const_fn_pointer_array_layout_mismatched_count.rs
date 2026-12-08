const fn storage_size<T, const N: usize>(_: fn([u8; N]) -> T) -> usize {
    ::core::mem::size_of::<[T; N]>()
}

fn result(_: [u8; 3]) -> u16 { 0 }
const SIZE: usize = storage_size::<_, 2>(result);
struct Pool([u8; SIZE]);

fn main() {}
