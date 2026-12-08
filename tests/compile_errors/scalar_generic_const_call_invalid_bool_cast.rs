const fn id<T>(value: T) -> T { value }
struct Value<const N: bool>;
fn main() {
    let _ = Value::<{ id::<bool>({ 1u8 as bool }) }>;
}
