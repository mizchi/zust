#[derive(Clone, Copy)]
struct Count {
    count: usize,
}

impl Count {
    const fn count(self) -> usize {
        let value = self.count;
        value
    }
}

const RECORD: Count = if true { Count { count: 3 } } else { Count { count: 7 } };
const COUNT: usize = RECORD.count();

fn consume(_: [u8; COUNT]) {}

fn main() {
    consume([0; 3]);
    assert_eq!(COUNT, 3);
}
