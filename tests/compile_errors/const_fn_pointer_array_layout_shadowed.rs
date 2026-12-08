const fn storage_size<T, const N: usize>(_: fn() -> T) -> usize {
    ::core::mem::size_of::<[T; N]>()
}

fn result() -> u16 { 0 }

const SIZE: usize = {
    let storage_size = 1;
    storage_size::<_, 2>(result)
};

static POOL: [u8; SIZE] = [0; SIZE];

fn main() { println!("{}", POOL.len()); }
