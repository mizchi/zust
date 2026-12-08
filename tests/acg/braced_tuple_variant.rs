enum Failure<T> {
    Value(T, u32),
}

impl From<u16> for Failure<u16> {
    fn from(source: u16) -> Self {
        Self::Value { 0: source, 1: 2 }
    }
}

fn main() {
    let Failure::Value(source, count) = Failure::from(40u16);
    println!("{}", u32::from(source) + count);
    let Failure::Value { 1: count, 0: source } = Failure::Value { 1: 7, 0: 3u16 };
    println!("{} {}", source, count);
}
