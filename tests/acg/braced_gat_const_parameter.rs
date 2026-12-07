struct Number<const N: i128>;

impl<const N: i128> Number<N> {
    fn value(self) -> i128 { N }
}

trait Select {
    type Output<const N: i128>;
    fn select(self) -> Self::Output<{ -3 }>;
}

struct Selector;

impl Select for Selector {
    type Output<const N: i128> = Number<{ N }>;

    fn select(self) -> Self::Output<{ -3 }> {
        Number::<{ -3 }>
    }
}

fn main() {
    println!("{}", Selector.select().value());
}
