// A module-scope glob of its own enum can bring a variant another enum shares.
mod queue {
    pub(super) use self::PopResult::*;

    pub(super) enum PopResult<T> {
        Data(T),
        Empty,
        Inconsistent,
    }

    pub(super) fn pop(value: u8) -> PopResult<u8> {
        match value {
            0 => Empty,
            1 => Inconsistent,
            _ => Data(value),
        }
    }

    pub(super) fn describe(value: u8) -> u8 {
        match pop(value) {
            Empty => 0,
            Inconsistent => 1,
            Data(value) => value,
        }
    }
}

enum TryRecvError {
    Empty,
}

fn main() {
    let _ = TryRecvError::Empty;
    println!("{} {} {}", queue::describe(0), queue::describe(1), queue::describe(42));
}
