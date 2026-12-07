const fn pick<T: Copy>(first: T, _: T) -> T { first }
struct Test<const N: u8>;
fn main() {
    let _ = Test::<{ pick::<u8>(1, 2u8 + 3f32) }>;
}
