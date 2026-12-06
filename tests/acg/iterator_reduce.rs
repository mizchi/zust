struct Counter {
    next_value: u8,
    stop: u8,
}

impl Iterator for Counter {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        if self.next_value == self.stop {
            return None;
        }
        let item = self.next_value;
        self.next_value += 1;
        Some(item)
    }

    fn fold<B, F: FnMut(B, u8) -> B>(self, mut first: B, mut f: F) -> B {
        let mut value = self.next_value;
        while value < self.stop {
            first = f(first, value + 10);
            value += 1;
        }
        first
    }
}

fn main() {
    let empty: [u8; 0] = [];
    let mut calls = 0;
    let nothing = empty.into_iter().reduce(|a, b| {
        calls += 1;
        a + b
    });
    let single = [7u8].into_iter().reduce(|a, b| {
        calls += 1;
        a + b
    });
    let bytes = [12u8, 5, 3];
    let bits = bytes.iter().copied().reduce(|a, b| a | b).unwrap();
    let custom = Counter {
        next_value: 1,
        stop: 4,
    }
    .reduce(|a, b| a + b)
    .unwrap();
    println!(
        "{} {} {} {} {}",
        nothing.is_none(),
        single.unwrap(),
        calls,
        bits,
        custom
    );
}
