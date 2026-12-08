const fn pick<T: Copy>(first: T, _: T) -> T { first }
struct Value<const N: u8>;
fn main() {
    let _ = Value::<{ pick::<u8>(1, { let x: u8 = 2u16; x }) }>;
}
