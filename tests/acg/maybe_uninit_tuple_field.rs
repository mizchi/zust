use std::mem::MaybeUninit;
trait Size { type Storage<T>; }
struct Two;
impl Size for Two { type Storage<T> = [T; 2]; }
struct Data<T, N: Size>(N::Storage<T>);
impl<T, N: Size> Data<MaybeUninit<T>, N> {
    const fn uninit() -> Self {
        Self(unsafe { MaybeUninit::uninit().assume_init() })
    }
}
fn main() {
    let mut data = Data::<MaybeUninit<u8>, Two>::uninit();
    data.0[0].write(7);
    data.0[1].write(8);
    println!("{} {}", unsafe { data.0[0].assume_init() }, unsafe { data.0[1].assume_init() });
}
