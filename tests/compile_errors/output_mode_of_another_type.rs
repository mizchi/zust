trait Mode {
    type Output<T>;
    fn bind<T>(f: impl FnOnce() -> T) -> Self::Output<T>;
}
struct Emit;
impl Mode for Emit {
    type Output<T> = T;
    fn bind<T>(f: impl FnOnce() -> T) -> T {
        f()
    }
}
fn number<M: Mode>(x: u8) -> M::Output<u32> {
    M::bind(|| x)
}
fn main() {
    println!("{}", number::<Emit>(3));
}
