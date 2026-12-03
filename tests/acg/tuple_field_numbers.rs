struct Pair(u8, u16);

enum Choice {
    Pair(u8, u16),
    Empty,
}

enum Generic<T> {
    Value(T),
}

fn values(choice: Choice) -> (u8, u16) {
    match choice {
        Choice::Pair { 1: second, 0: first } => (first, second),
        Choice::Empty => (0, 0),
    }
}

fn main() {
    let value = Pair { 1: 402, 0: 11 };
    let Pair { 0: first, .. } = value;
    let choice = Choice::Pair { 1: value.1, 0: first };
    assert_eq!(values(choice), (11, 402));
    assert_eq!(values(Choice::Empty), (0, 0));
    let Generic::Value { 0: value } = Generic::<u8>::Value { 0: 255 };
    assert_eq!(std::mem::size_of_val(&value), 1);
}
