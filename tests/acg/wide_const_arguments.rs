struct Value<const N: u64>;

impl<const N: u64> Value<N> {
    fn get(&self) -> u64 {
        N
    }
}

fn get<const N: u64>() -> u64 {
    N
}

struct Limit<const N: u128>;

impl<const N: u128> Limit<N> {
    fn get(&self) -> u128 {
        N
    }
}

fn max_value(_: Limit<340282366920938463463374607431768211455>) -> u128 {
    Limit::<{ u128::MAX }>.get()
}

const WIDE: u64 = 0x2_0000_0001;

fn main() {
    let small = Value::<1>;
    let wide = Value::<0x1_0000_0001>;
    let largest = get::<18446744073709551615u64>();
    let expression = get::<{ (1 << 63) + 6 }>();
    let named = Value::<WIDE>;
    println!("{}", max_value(Limit::<{ u128::MAX }>));
    println!("{} {} {} {} {}", small.get(), wide.get(), largest, expression, named.get());
}
