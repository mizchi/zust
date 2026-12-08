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
    F: Callable<Args, Output = R>,
{
    ::core::mem::size_of::<R>()
}

fn callback(_: u8) -> u16 {
    0
}

const SIZE: usize = layout::<_, _, _>(callback);
static STORAGE: [u8; SIZE] = [0; SIZE];

fn main() {
    println!("{}", STORAGE.len());
}
