const fn id<T>(value: T) -> T { value }
struct Value<const N: usize>;
fn main() {
    let _ = Value::<{ id::<usize>(7u64) }>;
}
