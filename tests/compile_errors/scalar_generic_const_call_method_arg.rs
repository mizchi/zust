const fn pick<T: Copy>(first: T, _: T) -> T { first }
struct Value<const N: u8>;
fn main() {
    let _ = Value::<{ pick::<u8>(1, 2u8.wrapping_add(3u16)) }>;
}
