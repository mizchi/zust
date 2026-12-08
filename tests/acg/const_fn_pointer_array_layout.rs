const fn storage_size<T, const N: usize>(_: fn(u8) -> T) -> usize {
    ::core::mem::size_of::<[T; N]>()
}

const fn storage_align<const N: usize, T>(_: fn(u8) -> T) -> usize {
    ::core::mem::align_of::<[T; N]>()
}

fn result(_: u8) -> [u32; 3] {
    [0; 3]
}

const CAPACITY: usize = 2;
const SIZE: usize = storage_size::<_, CAPACITY>(result);
const ALIGN: usize = storage_align::<2, [u32; 3]>(result);

static POOL: ([u8; SIZE], [u8; ALIGN]) = ([0; SIZE], [0; ALIGN]);

fn main() {
    println!("{} {}", POOL.0.len(), POOL.1.len());
}
