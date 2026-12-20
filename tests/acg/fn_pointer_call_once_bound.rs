trait Invoke<A> {
    type Output;
    fn call_once(self, arg: A) -> Self::Output;
}
impl<T, A, R> Invoke<A> for T
where
    T: FnOnce(A) -> R,
{
    type Output = R;
    fn call_once(self, arg: A) -> R {
        self(arg)
    }
}
struct Wrap<F> {
    f: F,
}
impl<F: Invoke<u8, Output = u8>> Wrap<F> {
    fn run(self) -> u8 {
        let Wrap { f } = self;
        f.call_once(3)
    }
}
fn main() {
    let x = Wrap {
        f: (|x| x + 1) as fn(u8) -> u8,
    };
    println!("{}", x.run());
}
