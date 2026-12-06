struct Value<const N: u64>;

impl<const N: u64> Value<N> {
    fn get(&self) -> u64 {
        N
    }
}

fn get<const N: u64>() -> u64 {
    N
}

const WIDE: u64 = 0x2_0000_0001;

fn main() {
    let small = Value::<1>;
    let wide = Value::<0x1_0000_0001>;
    let largest = get::<18446744073709551615u64>();
    let expression = get::<{ (1 << 63) + 6 }>();
    let named = Value::<WIDE>;
    println!("{} {} {} {} {}", small.get(), wide.get(), largest, expression, named.get());
}
