struct Owned<T>(T);
struct Table {
    size: fn() -> usize,
}
fn size<T>() -> usize {
    std::mem::size_of::<T>()
}
impl<T> Owned<T> {
    const VTABLE: Table = Table { size: size::<T> };
}
fn get<T>() -> &'static Table {
    &Owned::<T>::VTABLE
}
fn main() {
    let a = get::<u8>();
    let b = get::<u64>();
    println!("{} {}", (a.size)(), (b.size)());
}
