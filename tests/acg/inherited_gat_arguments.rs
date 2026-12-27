trait Read {
    type Target;
    fn read(&self) -> Self::Target;
}
impl Read for u32 {
    type Target = u64;
    fn read(&self) -> u64 {
        *self as u64
    }
}
trait Storage<T> {
    type Out<S>;
}
trait New<T: Read>: Storage<T::Target> {
    fn make(val: T) -> Self::Out<u8>;
}
struct Store;
impl<T> Storage<T> for Store {
    type Out<S> = (T, S);
}
impl<T: Read> New<T> for Store {
    fn make(v: T) -> Self::Out<u8> {
        (v.read(), 4)
    }
}
impl Read for u16 {
    type Target = u32;
    fn read(&self) -> u32 {
        *self as u32
    }
}
fn main() {
    let (a, b): (u64, u8) = Store::make(7u32);
    let (x, y): (u32, u8) = Store::make(9u16);
    println!("{a} {b} {x} {y}")
}
