#[derive(Default, Debug)]
#[repr(i16)]
enum Mode {
    First = -3,
    #[default]
    Other = 41,
}

struct NoDefault;

#[derive(Default)]
enum Maybe<T> {
    Value(T),
    #[default]
    Empty,
}

#[derive(Default)]
struct Nested {
    modes: [[Mode; 2]; 1],
}

fn main() {
    let nested: Nested = Default::default();
    let empty: Maybe<NoDefault> = Maybe::default();
    println!("{:?} {:?} {}", Mode::default(), nested.modes[0], matches!(empty, Maybe::Empty));
}
