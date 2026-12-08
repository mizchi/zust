const fn storage_size<T, const N: usize>(_: fn() -> T) -> usize {
    ::core::mem::size_of::<[T; N]>()
}

fn result() -> u16 { 0 }
const SIZE: usize = storage_size::<_, { &2usize }>(result);
struct Pool([u8; SIZE]);

fn main() {}
