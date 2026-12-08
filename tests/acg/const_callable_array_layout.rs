trait Callable<Args> {
    type Output;
}

impl<F, A, R> Callable<(A,)> for F
where
    F: FnOnce(A) -> R,
{
    type Output = R;
}

const fn storage_size<F, Args, R, const N: usize>(_: F) -> usize
where
    F: Callable<Args, Output = R> + Copy,
{
    ::core::mem::size_of::<[R; N]>()
}

fn callback(_: u8) -> u16 {
    0
}

fn inspect<F, Args, R>(_: F) -> usize
where
    F: Callable<Args, Output = R> + Copy,
{
    ::core::mem::size_of::<(Args, R)>()
}

const SIZE: usize = storage_size::<_, _, _, 2>(callback);
static STORAGE: [u8; SIZE] = [0; SIZE];
struct Buffer<const N: usize>([u8; N]);
static INLINE: Buffer<{ storage_size::<_, _, _, 2>(callback) }> = Buffer([0; SIZE]);

fn main() {
    println!("{} {} {}", STORAGE.len(), INLINE.0.len(), inspect(callback));
}
