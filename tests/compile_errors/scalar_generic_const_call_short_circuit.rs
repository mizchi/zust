const fn pick<T: Copy>(first: T, _: T) -> T { first }
struct Value<const B: bool>;
fn main() {
    let _ = Value::<{ pick::<bool>(true, true || 1u8) }>;
}
