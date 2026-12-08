const fn pick<T: Copy>(first: T, _: T) -> T { first }
struct Value<const N: usize>;
fn main() {
    let _ = Value::<{ pick::<usize>(1, 2usize + 3u64) }>;
}
