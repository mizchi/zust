const fn pick<T: Copy>(first: T, _: T) -> T { first }
struct Value<const N: bool>;
fn main() {
    let _ = Value::<{ pick::<bool>(true, true || (2u8 == 3u16)) }>;
}
