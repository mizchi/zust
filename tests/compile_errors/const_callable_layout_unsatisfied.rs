trait Marker {}
trait Callable<Args> {
    type Output;
}

impl<F, A, R> Callable<(A,)> for F
where
    F: FnOnce(A) -> R,
    (R,): Marker,
{
    type Output = R;
}

const fn layout<F, Args, R, const N: usize>(_: F) -> usize
where
    F: Callable<Args, Output = R> + Copy,
{
    ::core::mem::size_of::<[R; N]>()
}

fn callback(_: u8) -> u16 {
    0
}

const SIZE: usize = layout::<_, _, _, 2>(callback);
static STORAGE: [u8; SIZE] = [0; SIZE];

fn main() {
    println!("{}", STORAGE.len());
}
