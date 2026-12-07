const fn id<T>(value: T) -> T { value }
struct Value<const B: bool>;
fn main() {
    let _ = Value::<{ id::<bool>(1) }>;
}
