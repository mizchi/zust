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

fn needs_u16<F: Callable<u16>>(_: F) {}

fn byte(x: u8) -> u32 {
    x as u32
}

fn main() {
    needs_u16(byte);
}
