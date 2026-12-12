trait Consumer<T> {
    type Result;
}
struct Z;
impl<T> Consumer<T> for Z {
    type Result = T;
}
trait Loop<T>: Loop<(T, T)> {}
fn f<C: Loop<u8>>() -> C::Result {
    loop {}
}
fn main() {}
