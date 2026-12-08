trait Callable<Args> {
    type Output;
}

impl<F, A, R> Callable<(A,)> for F
where
    F: FnOnce(A) -> R,
{
    type Output = R;
}

const fn layout<F, Args, R>(_: F) -> usize
where
    F: Callable<Args, Output = R> + Copy,
{
    ::core::mem::size_of::<R>()
}

fn callback(_: u8) -> u16 {
    0
}

struct Buffer<const N: usize>([u8; 2]);

fn main() {
    let callback = 0u16;
    static STORAGE: Buffer<{ layout::<_, _, _>(callback) }> = Buffer([0; 2]);
    println!("{}", STORAGE.0.len());
}
