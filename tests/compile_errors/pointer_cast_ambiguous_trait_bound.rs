trait Accept<E> {}
impl<T> Accept<T> for *mut T {}
impl Accept<u16> for *mut u32 {}

fn accept<T: Accept<u16>>(_: T) {}

fn main() {
    accept(std::ptr::null_mut::<u8>().cast());
}
