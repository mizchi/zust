const BELOW: i128 = -1;
const WIDE: u128 = (1u128 << 120) + 7;

trait Tag<const ID: i128> {
    fn code(&self) -> u8;
}

struct Value<const KEY: u128>;

impl Tag<{ BELOW }> for Value<{ WIDE }> {
    fn code(&self) -> u8 { 17 }
}

fn take<T: Tag<{ -1 }>>(v: T) -> u8 {
    v.code()
}

fn id<const N: i128>() -> i128 {
    N
}

struct SignedDefault<const N: i128 = { BELOW }>;

impl<const N: i128> SignedDefault<N> {
    fn value(self) -> i128 {
        N
    }
}

type SignedAlias<const N: i128 = { BELOW }> = SignedDefault<N>;

fn read_default(value: SignedAlias) -> i128 {
    value.value()
}

fn main() {
    println!("{} {} {}", take(Value::<{ WIDE }>), id::<{ BELOW }>(), read_default(SignedDefault));
}
