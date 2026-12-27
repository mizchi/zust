trait Callable<A> {
    type Output;
    fn call(&self, a: A) -> Self::Output;
}

impl<F, A, R> Callable<A> for F
where
    F: Fn(A) -> R,
{
    type Output = R;

    fn call(&self, a: A) -> R {
        self(a)
    }
}

fn main() {
    let _ = <fn(u8) -> u32 as Callable<u16>>::call as *const ();
}
