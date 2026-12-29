use std::mem::size_of;
const WIDTH: usize = core::mem::size_of::<Wrapped>();
struct Early<T>(*const Buffer<u8>, T);

struct Wrapped(Buffer<u8>);
struct Width([u8; WIDTH - 8]);
#[repr(C)]
struct Buffer<T> {
    part: T,
    extra: [u8; 16],
}
fn main() {
    let _ = size_of::<Early<u8>>();
    println!("{} {}", size_of::<Wrapped>(), size_of::<Width>());
}
