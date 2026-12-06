trait Layout {
    fn item_size() -> usize;
}
impl<T> Layout for [T] {
    fn item_size() -> usize { std::mem::size_of::<T>() }
}
fn main() {
    println!("{} {}", <[u8]>::item_size(), <[u32] as Layout>::item_size());
}
