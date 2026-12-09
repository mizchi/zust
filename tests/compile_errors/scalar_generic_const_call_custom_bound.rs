trait Required {}
impl Required for u32 {}
const fn field_width<T: Required>() -> usize {
    core::mem::size_of::<T>()
}
struct Header([u8; field_width::<u8>()]);
fn main() {}
