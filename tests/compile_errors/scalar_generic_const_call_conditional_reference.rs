const fn pick<T: Copy>(first: T, _: T) -> T { first }
struct Test<const N: u8>;
fn main() {
    let _ = Test::<{ pick::<u8>(1, if true { 2u8 } else { &3u8 }) }>;
}
