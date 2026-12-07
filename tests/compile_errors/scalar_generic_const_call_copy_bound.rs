const fn width<T: Copy>() -> usize {
    core::mem::size_of::<T>()
}

struct Array([u8; width::<&mut u8>()]);
fn main() {}
